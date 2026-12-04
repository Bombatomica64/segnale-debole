//! Baked level lighting: lamp light with grid shadows and ambient occlusion,
//! computed on the CPU when a floor is generated and rendered through Bevy's
//! irradiance volume (an ambient-cube voxel texture).
//!
//! The level is a static 4 m grid, so its light can be precomputed once per
//! floor instead of evaluated per pixel every frame:
//! - **Lamps:** every corridor lamp and hazard-pit glow is traced to each 1 m
//!   voxel in range through an occupancy model of the grid (walls, slabs,
//!   ramps, closed ceilings, pillars). Light keeps Bevy's point-light falloff
//!   (inverse square with the range window), so a lit floor matches the
//!   raster look, but now with soft shadows behind walls and pillars.
//! - **Ambient occlusion:** the flat ambient term is scaled per voxel and per
//!   direction by how open the surroundings are, which darkens corners, wall
//!   bases and the space under catwalks.
//! - **Bounce:** one diffuse bounce of the lamp light, gathered from the lit
//!   surfaces each voxel sees, so ceilings, wall faces turned away from a lamp
//!   and the inside of doorways pick up the light the floor reflects.
//!
//! Each voxel stores six RGB values (the light reaching a surface facing
//! -X, +X, -Y, +Y, -Z, +Z), packed as RGB9E5 in the layout
//! `irradiance_volume.wesl` samples: note that the shader reads *negative*
//! faces from the upper half in `t` (`neg_offset = 0.5` when `N < 0`), the
//! opposite of the module docs' table. The lean forward PBR
//! (`shader_patch.rs`) uses the volume in place of the constant ambient color,
//! so lamps cost one 3-tap texture lookup per pixel instead of a clustered
//! point-light loop. Dynamic lights (muzzle flashes, projectiles, jammers,
//! pads, beacons) stay real-time.
//!
//! Values are in "ambient units": `A` such that the lean shader's ambient
//! formula `(diffuse * 0.4524 + specular) * A` reproduces the light.
//!
//! At runtime ([`BakedLightPlugin`]) every floor gets an unlit volume at once,
//! and the static lamps start as real-time point lights. The bake runs on the
//! async compute pool; when it lands the volume takes the baked image and the
//! lamps go dark. The *Baked lighting* setting (GRAPHICS) flips between the two
//! at any time, and since the volume is always there the lit pipelines never
//! change variant. Not available on the web build (Bevy disables irradiance
//! volumes on wasm) or under ray tracing; `SEGNALE_BAKED_LIGHT=off` removes the
//! volume entirely on native builds (the plain real-time path, for A/B runs).

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::light::IrradianceVolume;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::tasks::{block_on, AsyncComputeTaskPool, Task};

use crate::level::{CullableLight, LevelGrid, ATRIUM_WALL_HEIGHT, CEILING_HEIGHT, CELL_SIZE, PILLAR_RADIUS};

/// `SEGNALE_BAKED_LIGHT=off` (or `0`) removes the light volume: plain real-time lamps.
pub const BAKED_LIGHT_ENV: &str = "SEGNALE_BAKED_LIGHT";

/// Voxel edge (m). Four voxels per grid cell.
pub const VOXEL: f32 = 1.0;
/// World Y of the bottom of the volume: voxel centres land on 0.5 m, so a
/// floor sample taken half a voxel above the surface hits a centre exactly.
pub const Y_MIN: f32 = -2.0;
/// Vertical voxel count (covers up to the atrium wall tops).
pub const Y_LAYERS: u32 = 14;

/// Bevy's ambient BRDF at normal incidence for a rough dielectric
/// (`F_AB(1.0, NdotV)` diffuse term): `diffuse * 0.4524` is how the lean shader
/// turns an ambient color into diffuse light.
pub const AMBIENT_DIFFUSE_SCALE: f32 = 0.4524;

/// How many voxels the occlusion probes walk in each direction.
pub const AO_RADIUS: i32 = 3;
/// Share of the ambient term that occlusion may remove (1.0 = fully black corners).
pub const AO_STRENGTH: f32 = 0.9;
/// How many voxels a bounce probe walks looking for a lit surface.
pub const BOUNCE_RADIUS: i32 = 6;
/// Diffuse reflectance of the level's surfaces for the bounce (rust, concrete
/// and steel average out near 0.4).
pub const BOUNCE_ALBEDO: f32 = 0.4;

/// A static light baked into the volume.
#[derive(Clone, Copy, Debug)]
pub struct BakeLight {
    pub position: Vec3,
    /// Linear RGB.
    pub color: Vec3,
    /// Luminous power, as `PointLight::intensity`.
    pub lumens: f32,
    pub range: f32,
}

/// Whether floors get a light volume this session (native, not disabled by
/// `SEGNALE_BAKED_LIGHT`). Ray tracing is checked separately, as it is decided
/// later at startup.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BakedLighting(pub bool);

impl Default for BakedLighting {
    fn default() -> Self {
        BakedLighting(baked_env_enabled(std::env::var(BAKED_LIGHT_ENV).ok().as_deref()))
    }
}

/// `SEGNALE_BAKED_LIGHT` value -> enabled. Always off on the web build.
pub fn baked_env_enabled(value: Option<&str>) -> bool {
    if cfg!(target_arch = "wasm32") {
        return false;
    }
    !matches!(value.map(str::trim), Some(v) if v.eq_ignore_ascii_case("off") || v == "0" || v.eq_ignore_ascii_case("false"))
}

/// The floor's light volume: unlit (`intensity` 0) until its bake lands, and
/// whenever the setting is off.
#[derive(Component, Debug, Clone, Copy)]
pub struct LevelLightVolume;

/// A static lamp / pit light the bake replaces: real-time until the floor's
/// bake lands, and again whenever baked lighting is switched off.
#[derive(Component, Debug, Clone, Copy)]
pub struct BakedStaticLight {
    pub lumens: f32,
}

/// Identity of a floor's bake (floor, run seed, layout seed).
pub type BakeKey = (u32, u64, u64);

fn bake_key(g: &LevelGrid) -> BakeKey {
    (g.floor, g.run_seed, g.seed)
}

/// The running bake and the last finished one.
#[derive(Resource, Default)]
pub struct LightBakeJob {
    running: Option<(BakeKey, Task<Image>)>,
    done: Option<(BakeKey, Handle<Image>)>,
}

/// Start, collect and apply the floor's bake; switch the volume and the static
/// lamps between baked and real-time with the GRAPHICS setting.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn drive_light_bake(
    grid: Option<Res<LevelGrid>>,
    store: Option<Res<crate::meta::ProfileStore>>,
    ambient: Option<Res<GlobalAmbientLight>>,
    mut job: ResMut<LightBakeJob>,
    images: Option<ResMut<Assets<Image>>>,
    mut volumes: Query<&mut IrradianceVolume, With<LevelLightVolume>>,
    mut lamps: Query<(&BakedStaticLight, &mut CullableLight)>,
) {
    let Some(g) = grid else {
        *job = LightBakeJob::default();
        return;
    };
    let (Ok(mut volume), Some(mut images)) = (volumes.single_mut(), images) else { return };
    let key = bake_key(&g);
    let want = crate::meta::live_settings(store.as_deref()).baked_lighting;

    if job.running.as_ref().is_some_and(|(_, t)| t.is_finished()) {
        let (k, task) = job.running.take().expect("checked above");
        let image = block_on(task);
        if k == key {
            job.done = Some((k, images.add(image)));
        }
    }
    let ready = job.done.as_ref().filter(|(k, _)| *k == key).map(|(_, h)| h.clone());
    if want && ready.is_none() && job.running.as_ref().is_none_or(|(k, _)| *k != key) {
        let grid = g.clone();
        let lights = crate::level::static_lights(&grid);
        let ambient = ambient.map_or(Vec3::ZERO, |a| a.color.to_linear().to_vec3() * a.brightness);
        let task = AsyncComputeTaskPool::get().spawn(async move {
            let started = std::time::Instant::now();
            let bake = LightBake::bake(&grid, &lights, ambient, BOUNCE_ALBEDO);
            let image = bake.to_image();
            let r = bake.res;
            info!("baked lighting: floor {} {}x{}x{} voxels in {:.0} ms", grid.floor, r.x, r.y, r.z, started.elapsed().as_secs_f64() * 1e3);
            image
        });
        job.running = Some((key, task));
    }

    let active = want && ready.is_some();
    if let Some(image) = ready
        && volume.voxels != image
    {
        volume.voxels = image;
    }
    let intensity = if active { AMBIENT_DIFFUSE_SCALE } else { 0.0 };
    if volume.intensity != intensity {
        volume.intensity = intensity;
    }
    for (lamp, mut cull) in &mut lamps {
        cull.set_intensity(if active { 0.0 } else { lamp.lumens });
    }
}

/// Spawns nothing itself: [`crate::level`] adds the per-floor volume and tags
/// the static lamps; this drives the bake.
pub struct BakedLightPlugin;

impl Plugin for BakedLightPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BakedLighting>().init_resource::<LightBakeJob>().add_systems(
            Update,
            drive_light_bake.in_set(crate::state::GameSet::Ui).before(crate::level::cull_world_lights),
        );
    }
}

/// Solid / open model of the level grid for light visibility.
pub struct Occupancy<'a> {
    g: &'a LevelGrid,
    /// Per cell: wall top (walls) or `f32::NAN` (open cells).
    wall_top: Vec<f32>,
    /// Per cell: pillars (centre, radius) overlapping it.
    pillars: Vec<Vec<(Vec2, f32)>>,
}

impl<'a> Occupancy<'a> {
    pub fn new(g: &'a LevelGrid) -> Self {
        let n = (g.width * g.depth) as usize;
        let mut wall_top = vec![f32::NAN; n];
        let mut pillars = vec![Vec::new(); n];
        for z in 0..g.depth {
            for x in 0..g.width {
                let c = IVec2::new(x, z);
                if g.cell(c).is_wall() {
                    wall_top[(z * g.width + x) as usize] =
                        crate::level::spawned_wall_top(g, c).unwrap_or(ATRIUM_WALL_HEIGHT);
                }
            }
        }
        // Pillar 0 is the tower mast; the rest are room columns.
        for (p, r) in g.pillars.iter().zip(&g.pillar_radii) {
            let r = r.max(PILLAR_RADIUS * 0.5);
            let lo = g.world_to_cell(Vec3::new(p.x - r, 0.0, p.y - r));
            let hi = g.world_to_cell(Vec3::new(p.x + r, 0.0, p.y + r));
            for z in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    if g.in_bounds(IVec2::new(x, z)) {
                        pillars[(z * g.width + x) as usize].push((*p, r));
                    }
                }
            }
        }
        Occupancy { g, wall_top, pillars }
    }

    /// Whether world point `p` is inside level geometry (or outside the grid).
    pub fn solid(&self, p: Vec3) -> bool {
        let g = self.g;
        let c = g.world_to_cell(p);
        if !g.in_bounds(c) {
            return true;
        }
        let i = (c.y * g.width + c.x) as usize;
        let top = self.wall_top[i];
        if !top.is_nan() {
            return p.y < top;
        }
        let cell = g.cell(c);
        let frac = Vec2::new(p.x / CELL_SIZE - c.x as f32, p.z / CELL_SIZE - c.y as f32);
        if p.y < cell.floor_height_at_frac(frac).unwrap_or(0.0) {
            return true;
        }
        if p.y > CEILING_HEIGHT && !g.is_roof_open(c) {
            return true;
        }
        let xz = Vec2::new(p.x, p.z);
        self.pillars[i].iter().any(|(q, r)| xz.distance_squared(*q) < r * r)
    }

    /// Whether the segment `a -> b` is free of geometry (sampled every 0.25 m,
    /// ignoring the last 0.3 m so a light hung near a surface still counts).
    pub fn visible(&self, a: Vec3, b: Vec3) -> bool {
        let d = b - a;
        let len = d.length();
        if len < 1e-4 {
            return true;
        }
        let end = (len - 0.3).max(0.0);
        let steps = (end / 0.25).ceil() as i32;
        (1..=steps).all(|s| !self.solid(a + d * ((s as f32 * 0.25).min(end) / len)))
    }
}

/// The baked volume: six RGB ambient-cube faces per voxel.
pub struct LightBake {
    pub res: UVec3,
    pub origin: Vec3,
    /// `faces[voxel * 6 + face]`, face order -X, +X, -Y, +Y, -Z, +Z.
    pub faces: Vec<Vec3>,
}

/// Bevy's point-light attenuation: inverse square times the range window.
pub fn point_attenuation(distance_sq: f32, range: f32) -> f32 {
    let factor = distance_sq / (range * range);
    let smooth = (1.0 - factor * factor).clamp(0.0, 1.0);
    smooth * smooth / distance_sq.max(1e-4)
}

/// Ambient units per lumen at unit attenuation and full cosine: the lean
/// shader's direct diffuse is `diffuse * (lumens / 4 pi) / pi * atten * NdotL`.
pub fn lumens_to_ambient_units(lumens: f32) -> f32 {
    lumens / (4.0 * std::f32::consts::PI * std::f32::consts::PI * AMBIENT_DIFFUSE_SCALE)
}

const FACE_AXES: [Vec3; 6] = [Vec3::NEG_X, Vec3::X, Vec3::NEG_Y, Vec3::Y, Vec3::NEG_Z, Vec3::Z];

impl LightBake {
    pub fn voxel_center(&self, v: UVec3) -> Vec3 {
        self.origin + (v.as_vec3() + 0.5) * VOXEL
    }

    fn index(&self, v: UVec3) -> usize {
        ((v.z * self.res.y + v.y) * self.res.x + v.x) as usize
    }

    /// Bake `lights` and occlusion-scaled `ambient` (linear RGB, as
    /// `GlobalAmbientLight::color * brightness`) for grid `g`. Z-planes are
    /// independent, so they are split across the CPU's threads; the result
    /// does not depend on the thread count.
    pub fn bake(g: &LevelGrid, lights: &[BakeLight], ambient: Vec3, bounce_albedo: f32) -> Self {
        let (res, origin) = Self::extent(g);
        let plane = (res.x * res.y) as usize;
        let occ = Occupancy::new(g);
        let center = |x: u32, y: u32, z: u32| origin + (UVec3::new(x, y, z).as_vec3() + 0.5) * VOXEL;

        let mut air = vec![false; plane * res.z as usize];
        par_planes(&mut air, plane, |z, out| {
            for y in 0..res.y {
                for x in 0..res.x {
                    out[(y * res.x + x) as usize] = !occ.solid(center(x, y, z));
                }
            }
        });

        // Pass 1: direct lamp light.
        let air_ref = &air;
        let mut direct = vec![Vec3::ZERO; plane * res.z as usize * 6];
        par_planes(&mut direct, plane * 6, |z, out| {
            for y in 0..res.y {
                for x in 0..res.x {
                    if !voxel_air(air_ref, res, IVec3::new(x as i32, y as i32, z as i32)) {
                        continue;
                    }
                    let o = (y * res.x + x) as usize * 6;
                    let c = center(x, y, z);
                    for light in lights {
                        add_light(&occ, light, c, &mut out[o..o + 6]);
                    }
                }
            }
        });

        // Pass 2: occluded ambient + direct + one bounce of the direct light.
        let mut faces = vec![Vec3::ZERO; direct.len()];
        let probe = HemisphereProbe::new();
        let direct_ref = &direct;
        par_planes(&mut faces, plane * 6, |z, out| {
            for y in 0..res.y {
                for x in 0..res.x {
                    let p = IVec3::new(x as i32, y as i32, z as i32);
                    if !voxel_air(air_ref, res, p) {
                        continue;
                    }
                    let o = (y * res.x + x) as usize * 6;
                    probe.write(air_ref, direct_ref, res, p, ambient, bounce_albedo, &mut out[o..o + 6]);
                }
            }
        });

        let mut bake = LightBake { res, origin, faces };
        bake.dilate_into_solids(&air);
        bake
    }

    /// Voxel resolution and world origin of `g`'s volume.
    pub fn extent(g: &LevelGrid) -> (UVec3, Vec3) {
        let res = UVec3::new(
            (g.width as f32 * CELL_SIZE / VOXEL) as u32,
            Y_LAYERS,
            (g.depth as f32 * CELL_SIZE / VOXEL) as u32,
        );
        (res, Vec3::new(0.0, Y_MIN, 0.0))
    }

    /// Transform placing Bevy's unit light-probe cube over `g`'s volume.
    pub fn volume_transform(g: &LevelGrid) -> Transform {
        let (res, origin) = Self::extent(g);
        let size = res.as_vec3() * VOXEL;
        Transform::from_translation(origin + size * 0.5).with_scale(size)
    }

    /// Solid voxels take the average of their open neighbours (two rings), so
    /// trilinear filtering next to a surface does not blend in darkness.
    fn dilate_into_solids(&mut self, air: &[bool]) {
        let res = self.res.as_ivec3();
        let mut filled: Vec<bool> = air.to_vec();
        for _ in 0..2 {
            let snapshot = self.faces.clone();
            let was_filled = filled.clone();
            for z in 0..res.z {
                for y in 0..res.y {
                    for x in 0..res.x {
                        let p = IVec3::new(x, y, z);
                        let i = self.index(p.as_uvec3());
                        if was_filled[i] {
                            continue;
                        }
                        let mut sum = [Vec3::ZERO; 6];
                        let mut count = 0;
                        for d in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
                            let q = p + d;
                            if q.cmplt(IVec3::ZERO).any() || q.cmpge(res).any() {
                                continue;
                            }
                            let j = self.index(q.as_uvec3());
                            if was_filled[j] {
                                for (f, s) in sum.iter_mut().enumerate() {
                                    *s += snapshot[j * 6 + f];
                                }
                                count += 1;
                            }
                        }
                        if count > 0 {
                            for (f, s) in sum.iter().enumerate() {
                                self.faces[i * 6 + f] = *s / count as f32;
                            }
                            filled[i] = true;
                        }
                    }
                }
            }
        }
    }

    /// Face values at voxel `v` (for tests and tools).
    pub fn face(&self, v: UVec3, face: usize) -> Vec3 {
        self.faces[self.index(v) * 6 + face]
    }

    /// RGB9E5 3D texture `(Rx, 2Ry, 3Rz)` in the layout Bevy's shader samples:
    /// `s = x`, `t = y` (+ `Ry` for negative faces), `p = z + axis * Rz`.
    pub fn to_image(&self) -> Image {
        let (rx, ry, rz) = (self.res.x, self.res.y, self.res.z);
        let (w, h, d) = (rx, 2 * ry, 3 * rz);
        let mut data = vec![0u8; (w * h * d * 4) as usize];
        for z in 0..rz {
            for y in 0..ry {
                for x in 0..rx {
                    let i = self.index(UVec3::new(x, y, z));
                    for f in 0..6u32 {
                        let (axis, positive) = (f / 2, f % 2 == 1);
                        let t = y + if positive { 0 } else { ry };
                        let p = z + axis * rz;
                        let o = (((p * h + t) * w + x) * 4) as usize;
                        data[o..o + 4].copy_from_slice(&pack_rgb9e5(self.faces[i * 6 + f as usize]).to_le_bytes());
                    }
                }
            }
        }
        let mut image = Image::new(
            Extent3d { width: w, height: h, depth_or_array_layers: d },
            TextureDimension::D3,
            data,
            TextureFormat::Rgb9e5Ufloat,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.sampler = ImageSampler::linear();
        image
    }

}

/// Run `f(z, plane)` over consecutive `plane_len` chunks of `data` on all CPU threads.
fn par_planes<T: Send>(data: &mut [T], plane_len: usize, f: impl Fn(u32, &mut [T]) + Sync) {
    let planes = data.len() / plane_len.max(1);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 16);
    let per = planes.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (i, chunk) in data.chunks_mut(per * plane_len).enumerate() {
            let f = &f;
            scope.spawn(move || {
                for (j, plane) in chunk.chunks_mut(plane_len).enumerate() {
                    f((i * per + j) as u32, plane);
                }
            });
        }
    });
}

fn voxel_air(air: &[bool], res: UVec3, p: IVec3) -> bool {
    let r = res.as_ivec3();
    p.cmpge(IVec3::ZERO).all() && p.cmplt(r).all() && air[((p.z * r.y + p.y) * r.x + p.x) as usize]
}

fn voxel_in_bounds(res: UVec3, p: IVec3) -> bool {
    p.cmpge(IVec3::ZERO).all() && p.cmplt(res.as_ivec3()).all()
}

/// Ambient cube `faces` (-X, +X, -Y, +Y, -Z, +Z) evaluated for normal `n`
/// (Valve's formula, as `irradiance_volume.wesl`).
fn eval_cube(faces: &[Vec3], n: Vec3) -> Vec3 {
    let pick = |axis: usize, v: f32| faces[axis * 2 + usize::from(v >= 0.0)] * (v * v);
    pick(0, n.x) + pick(1, n.y) + pick(2, n.z)
}

/// The 26 neighbour directions and, per ambient-cube face, their cosine weights.
struct HemisphereProbe {
    dirs: Vec<IVec3>,
    weights: [Vec<f32>; 6],
}

impl HemisphereProbe {
    fn new() -> Self {
        let dirs: Vec<IVec3> = (-1..=1)
            .flat_map(|z| (-1..=1).flat_map(move |y| (-1..=1).map(move |x| IVec3::new(x, y, z))))
            .filter(|d| *d != IVec3::ZERO)
            .collect();
        let weights = FACE_AXES.map(|axis| dirs.iter().map(|d| axis.dot(d.as_vec3().normalize()).max(0.0)).collect());
        HemisphereProbe { dirs, weights }
    }

    /// Final faces of air voxel `p`: ambient scaled by the openness of each
    /// face's hemisphere, its direct light, and `albedo` times the cosine-
    /// weighted direct light on the surfaces it sees (a Lambertian surface lit
    /// by `E` sends `albedo * E` of irradiance into a hemisphere it fills).
    #[allow(clippy::too_many_arguments)]
    fn write(&self, air: &[bool], direct: &[Vec3], res: UVec3, p: IVec3, ambient: Vec3, albedo: f32, out: &mut [Vec3]) {
        let index = |q: IVec3| ((q.z as u32 * res.y + q.y as u32) * res.x + q.x as u32) as usize;
        let mut open = [0.0f32; 26];
        let mut seen = [Vec3::ZERO; 26];
        for (j, d) in self.dirs.iter().enumerate() {
            let mut last = p;
            let mut steps = 0;
            while steps < BOUNCE_RADIUS && voxel_air(air, res, last + *d) {
                last += *d;
                steps += 1;
            }
            open[j] = steps.min(AO_RADIUS) as f32 / AO_RADIUS as f32;
            // A surface within reach (never the volume's edge): the light on
            // its side facing back at `p`, read from the last open voxel.
            if albedo > 0.0 && steps < BOUNCE_RADIUS && voxel_in_bounds(res, last + *d) {
                let i = index(last) * 6;
                seen[j] = eval_cube(&direct[i..i + 6], -d.as_vec3().normalize());
            }
        }
        let own = index(p) * 6;
        for (f, (face, w)) in out.iter_mut().zip(&self.weights).enumerate() {
            let (mut o, mut b, mut total) = (0.0, Vec3::ZERO, 0.0);
            for j in 0..26 {
                o += open[j] * w[j];
                b += seen[j] * w[j];
                total += w[j];
            }
            let (openness, bounce) = if total > 0.0 { (o / total, b / total) } else { (1.0, Vec3::ZERO) };
            *face = ambient * (1.0 - AO_STRENGTH * (1.0 - openness)) + direct[own + f] + bounce * albedo;
        }
    }
}

/// Add `light`'s contribution at voxel centre `c` (if in range and visible).
fn add_light(occ: &Occupancy, light: &BakeLight, c: Vec3, out: &mut [Vec3]) {
    let to_light = light.position - c;
    let d2 = to_light.length_squared();
    if d2 >= light.range * light.range {
        return;
    }
    let atten = point_attenuation(d2, light.range);
    if atten <= 0.0 || !occ.visible(c, light.position) {
        return;
    }
    let l = to_light / d2.sqrt().max(1e-4);
    let e = light.color * (lumens_to_ambient_units(light.lumens) * atten);
    for (face, axis) in out.iter_mut().zip(FACE_AXES) {
        let cos = axis.dot(l);
        if cos > 0.0 {
            *face += e * cos;
        }
    }
}

/// A one-voxel, unlit volume (texture 1x2x3) for pipeline warm-up.
pub fn placeholder_volume_image() -> Image {
    Image::new(
        Extent3d { width: 1, height: 2, depth_or_array_layers: 3 },
        TextureDimension::D3,
        vec![0; 6 * 4],
        TextureFormat::Rgb9e5Ufloat,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// Pack linear RGB (non-negative) into the shared-exponent RGB9E5 format.
pub fn pack_rgb9e5(c: Vec3) -> u32 {
    const MANTISSA_BITS: i32 = 9;
    const BIAS: i32 = 15;
    const MAX_EXP: i32 = 31;
    let max_value = ((1 << MANTISSA_BITS) - 1) as f32 / (1 << MANTISSA_BITS) as f32 * 2f32.powi(MAX_EXP - BIAS);
    let clamp = |v: f32| if v.is_finite() { v.clamp(0.0, max_value) } else { 0.0 };
    let (r, g, b) = (clamp(c.x), clamp(c.y), clamp(c.z));
    let max_c = r.max(g).max(b);
    if max_c <= 0.0 {
        return 0;
    }
    let mut exp = (max_c.log2().floor() as i32).max(-BIAS - 1) + 1 + BIAS;
    let mut scale = 2f32.powi(exp - BIAS - MANTISSA_BITS);
    if (max_c / scale + 0.5).floor() as i32 == 1 << MANTISSA_BITS {
        scale *= 2.0;
        exp += 1;
    }
    let m = |v: f32| ((v / scale + 0.5).floor() as u32).min((1 << MANTISSA_BITS) - 1);
    m(r) | (m(g) << 9) | (m(b) << 18) | ((exp as u32) << 27)
}

/// Inverse of [`pack_rgb9e5`].
pub fn unpack_rgb9e5(v: u32) -> Vec3 {
    let scale = 2f32.powi((v >> 27) as i32 - 15 - 9);
    Vec3::new((v & 0x1ff) as f32, ((v >> 9) & 0x1ff) as f32, ((v >> 18) & 0x1ff) as f32) * scale
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(at: Vec3) -> BakeLight {
        BakeLight { position: at, color: Vec3::ONE, lumens: 620_000.0, range: 19.0 }
    }

    /// Voxel containing world point `p`.
    fn voxel_at(b: &LightBake, p: Vec3) -> UVec3 {
        ((p - b.origin) / VOXEL).floor().as_uvec3()
    }

    const UP: usize = 3;

    #[test]
    fn rgb9e5_roundtrip() {
        for c in [Vec3::ZERO, Vec3::new(0.09, 0.05, 0.045), Vec3::new(12.0, 3.5, 0.25), Vec3::splat(4000.0)] {
            let back = unpack_rgb9e5(pack_rgb9e5(c));
            assert!((back - c).abs().max_element() <= c.max_element() / 256.0 + 1e-6, "{c} -> {back}");
        }
        assert_eq!(pack_rgb9e5(Vec3::new(-1.0, f32::NAN, 0.0)), 0);
    }

    #[test]
    fn lamp_matches_raster_point_light_on_open_floor() {
        let g = LevelGrid::from_ascii(&["#####", "#...#", "#...#", "#...#", "#####"]);
        let light = lamp(Vec3::new(10.0, CEILING_HEIGHT - 0.6, 10.0));
        let bake = LightBake::bake(&g, &[light], Vec3::ZERO, 0.0);
        let floor = Vec3::new(10.5, 0.5, 10.5);
        let got = bake.face(voxel_at(&bake, floor), UP).x;
        let to = light.position - floor;
        let want = lumens_to_ambient_units(light.lumens) * point_attenuation(to.length_squared(), light.range) * (to.y / to.length());
        assert!((got / want - 1.0).abs() < 1e-3, "{got} vs {want}");
        // Raster: diffuse * lumens / (4 pi^2) * atten * cos == diffuse * 0.4524 * A.
        let raster = light.lumens / (4.0 * std::f32::consts::PI.powi(2)) * point_attenuation(to.length_squared(), light.range) * (to.y / to.length());
        assert!((got * AMBIENT_DIFFUSE_SCALE / raster - 1.0).abs() < 1e-3);
    }

    #[test]
    fn walls_cast_shadows() {
        // Lamp in the left room; the right room is behind a wall with no door.
        let g = LevelGrid::from_ascii(&["#######", "#..#..#", "#..#..#", "#######"]);
        let light = lamp(Vec3::new(6.0, CEILING_HEIGHT - 0.6, 6.0));
        let bake = LightBake::bake(&g, &[light], Vec3::ZERO, 0.0);
        let lit = bake.face(voxel_at(&bake, Vec3::new(6.5, 0.5, 6.5)), UP).x;
        let shadowed = bake.face(voxel_at(&bake, Vec3::new(18.5, 0.5, 6.5)), UP).x;
        assert!(lit > 0.0);
        assert_eq!(shadowed, 0.0);
    }

    #[test]
    fn corners_get_less_ambient_than_open_floor() {
        let g = LevelGrid::from_ascii(&["#######", "#.....#", "#.....#", "#.....#", "#.....#", "#.....#", "#######"]);
        let bake = LightBake::bake(&g, &[], Vec3::ONE, 0.0);
        let open = bake.face(voxel_at(&bake, Vec3::new(14.5, 0.5, 14.5)), UP).x;
        let corner = bake.face(voxel_at(&bake, Vec3::new(4.5, 0.5, 4.5)), UP).x;
        assert!(open > corner + 0.05, "open {open} corner {corner}");
        assert!(corner >= 1.0 - AO_STRENGTH);
    }

    #[test]
    fn image_has_bevy_ambient_cube_layout() {
        let g = LevelGrid::from_ascii(&["###", "#.#", "###"]);
        let bake = LightBake::bake(&g, &[], Vec3::ONE, 0.0);
        let img = bake.to_image();
        let size = img.texture_descriptor.size;
        assert_eq!((size.width, size.height, size.depth_or_array_layers), (bake.res.x, 2 * bake.res.y, 3 * bake.res.z));
        assert_eq!(img.data.as_ref().map(Vec::len), Some((size.width * size.height * size.depth_or_array_layers * 4) as usize));
    }

    /// Mirrors `irradiance_volume.wesl`: `uvw + (0, select(0, 0.5, N < 0), axis / 3)`.
    #[test]
    fn faces_land_where_the_shader_reads_them() {
        let g = LevelGrid::from_ascii(&["#####", "#...#", "#...#", "#...#", "#####"]);
        let light = lamp(Vec3::new(10.0, CEILING_HEIGHT - 0.6, 10.0));
        let bake = LightBake::bake(&g, &[light], Vec3::ZERO, 0.0);
        let img = bake.to_image();
        let (w, h) = (img.texture_descriptor.size.width, img.texture_descriptor.size.height);
        let data = img.data.as_ref().unwrap();
        let texel = |x: u32, t: u32, p: u32| {
            let o = (((p * h + t) * w + x) * 4) as usize;
            unpack_rgb9e5(u32::from_le_bytes(data[o..o + 4].try_into().unwrap()))
        };
        let v = voxel_at(&bake, Vec3::new(10.5, 0.5, 10.5));
        let (ry, rz) = (bake.res.y, bake.res.z);
        // A floor (N = +Y) reads the upper half of the Y slice: lit from above.
        let up = texel(v.x, v.y, v.z + rz);
        let down = texel(v.x, v.y + ry, v.z + rz);
        assert!(up.x > 100.0, "{up}");
        assert_eq!(down, Vec3::ZERO);
        assert!((up.x / bake.face(v, UP).x - 1.0).abs() < 0.01);
    }

    #[test]
    fn solid_voxels_borrow_neighbour_light() {
        let g = LevelGrid::from_ascii(&["#####", "#...#", "#...#", "#...#", "#####"]);
        let bake = LightBake::bake(&g, &[], Vec3::ONE, 0.0);
        // Just below the floor surface (inside the slab).
        let below = bake.face(voxel_at(&bake, Vec3::new(10.5, -0.5, 10.5)), UP);
        assert!(below.x > 0.0);
    }

    #[test]
    fn bounce_lights_faces_no_lamp_reaches() {
        // A lamp near the ceiling: the down-facing side of a voxel just above
        // the floor sees no lamp, only the lit floor below it.
        let g = LevelGrid::from_ascii(&["#####", "#...#", "#...#", "#...#", "#####"]);
        let light = lamp(Vec3::new(10.0, CEILING_HEIGHT - 0.6, 10.0));
        let v = |b: &LightBake| voxel_at(b, Vec3::new(10.5, 1.5, 10.5));
        let flat = LightBake::bake(&g, &[light], Vec3::ZERO, 0.0);
        let bounced = LightBake::bake(&g, &[light], Vec3::ZERO, BOUNCE_ALBEDO);
        const DOWN: usize = 2;
        assert_eq!(flat.face(v(&flat), DOWN), Vec3::ZERO);
        let down = bounced.face(v(&bounced), DOWN).x;
        let up = bounced.face(v(&bounced), UP).x;
        assert!(down > 0.0 && down < BOUNCE_ALBEDO * up, "down {down} up {up}");
        // The lit side only gains (bounce adds, never replaces).
        assert!(up >= flat.face(v(&flat), UP).x);
    }

    #[test]
    fn eval_cube_matches_the_shader_weights() {
        let faces = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0].map(Vec3::splat);
        assert_eq!(eval_cube(&faces, Vec3::NEG_X), Vec3::splat(1.0));
        assert_eq!(eval_cube(&faces, Vec3::Y), Vec3::splat(4.0));
        let n = Vec3::new(0.0, -1.0, 1.0).normalize();
        assert!((eval_cube(&faces, n) - Vec3::splat(0.5 * 3.0 + 0.5 * 6.0)).length() < 1e-5);
    }
}
