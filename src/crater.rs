//! Beyond the roof. A single textured hemisphere, two ridges of split basalt
//! and a line of repeater towers. No sky shader or additional light sources.
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::assets_gen::{FloorTheme, hash_noise};
use crate::level::LevelEntity;
use crate::mesh_batch::{MaterialBatches, MeshBatch};
use crate::sculpt;

/// Marker on spawned outer-crater geometry (sky dome, basalt cliffs, distant towers)
/// so 2D grid occlusion culling can hide it when no open-roof cell is visible.
#[derive(Component)]
pub(crate) struct CraterPart;

#[derive(Resource)]
pub(crate) struct Crater {
    /// `(local_origin, mesh, material)` split into 8 angular octant sectors so
    /// Bevy's frustum culler drops ~65–75% of the crater behind the camera.
    parts: Vec<(Vec3, Handle<Mesh>, Handle<StandardMaterial>)>,
    sky: Handle<StandardMaterial>,
}

impl Crater {
    pub fn spawn(&self, commands: &mut Commands, center: Vec3) {
        for (offset, mesh, mat) in &self.parts {
            commands.spawn((
                LevelEntity,
                CraterPart,
                Mesh3d(mesh.clone()),
                MeshMaterial3d(mat.clone()),
                Transform::from_translation(center + *offset),
                Visibility::default(),
            ));
        }
    }

    pub fn tint(&self, mats: &mut Assets<StandardMaterial>, floor: u32, alert: f32) {
        let [r, g, b] = match FloorTheme::for_floor(floor) {
            FloorTheme::RustBunker => [1.32, 1.22, 1.20],
            FloorTheme::ToxicCoolant => [0.76, 1.65, 1.2],
            FloorTheme::CryoRelay => [0.59, 1.40, 2.50],
            FloorTheme::MagmaFoundry => [1.65, 1.02, 0.65],
            FloorTheme::ObsidianCore => [0.85, 0.54, 1.56],
        };
        let tint = Color::linear_rgb(r + alert * 0.36, g * (1.0 - alert * 0.26), b * (1.0 - alert * 0.13));
        if mats.get(&self.sky).is_some_and(|m| m.base_color != tint)
            && let Some(mut m) = mats.get_mut(&self.sky)
        {
            m.base_color = tint;
        }
    }
}

fn strut(b: &mut MeshBatch, block: &Mesh, a: Vec3, end: Vec3, w: f32) {
    let delta = end - a;
    b.append(
        block,
        &Transform::from_translation(a.lerp(end, 0.5))
            .with_rotation(Quat::from_rotation_arc(Vec3::Y, delta.normalize()))
            .with_scale(Vec3::new(w, delta.length(), w)),
    );
}

pub(crate) fn build(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let img = Image::from_buffer(
        include_bytes!("../assets/eclipse.png"),
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::linear(),
        RenderAssetUsages::RENDER_WORLD,
    )
    .expect("baked sky");
    let flat = |base_color| StandardMaterial {
        base_color,
        unlit: true,
        fog_enabled: false,
        ..default()
    };
    let sky = materials.add(StandardMaterial {
        base_color_texture: Some(images.add(img)),
        ..flat(Color::WHITE)
    });
    let mut sectors: [MaterialBatches; 8] = std::array::from_fn(|_| MaterialBatches::new());
    // Split the 96x28 sky dome into 8 azimuthal octants (12 columns each) for frustum culling.
    for (oct, sector) in sectors.iter_mut().enumerate() {
        let (cols, rows) = (96usize, 28usize);
        let c0 = oct * (cols / 8);
        let c1 = (oct + 1) * (cols / 8);
        let span = c1 - c0;
        let mut positions = Vec::with_capacity((span + 1) * (rows + 1));
        let mut normals = Vec::with_capacity((span + 1) * (rows + 1));
        let mut uv = Vec::with_capacity((span + 1) * (rows + 1));
        let mut indices = Vec::with_capacity(span * rows * 6);
        for j in 0..=rows {
            let v = j as f32 / rows as f32;
            let (sy, cy) = (FRAC_PI_2 - v * (FRAC_PI_2 + 0.105)).sin_cos();
            for i in c0..=c1 {
                let u = i as f32 / cols as f32;
                let (sx, cx) = (u * TAU - PI).sin_cos();
                let n = Vec3::new(sx * cy, sy, -cx * cy);
                positions.push((n * 230.).to_array());
                normals.push((-n).to_array());
                uv.push([u, v]);
                if i < c1 && j < rows {
                    let k = (j * (span + 1) + (i - c0)) as u32;
                    let next = k + (span + 1) as u32;
                    if j != 0 {
                        indices.extend([k, next, k + 1]);
                    }
                    indices.extend([k + 1, next, next + 1]);
                }
            }
        }
        let sector_dome = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
            .with_inserted_indices(Indices::U32(indices));
        sector.add(&sector_dome, &sky, Transform::IDENTITY);
    }
    let rock = sculpt::tapered_prism(5, 1.0, 0.52, 1.0, true);
    let octant_of = |a: f32| -> usize {
        ((a.rem_euclid(TAU) / TAU * 8.0).floor() as usize).min(7)
    };
    for (layer, radius) in [165., 122.].into_iter().enumerate() {
        let cliff = materials.add(flat(if layer == 0 {
            Color::srgb_u8(134, 53, 49)
        } else {
            Color::srgb_u8(75, 34, 41)
        }));
        let shadow = materials.add(flat(if layer == 0 {
            Color::srgb_u8(112, 43, 43)
        } else {
            Color::srgb_u8(62, 30, 40)
        }));
        for k in 0..256 {
            let a = TAU * k as f32 / 256.;
            let noise = |s| hash_noise(k, layer as u32, s);
            let dir = Vec3::new(a.sin(), 0., -a.cos());
            let h = radius * (0.25 + 0.046 * (a * 7.).sin() + 0.041 * (a * 13.).cos() + noise(1) * 0.065 - layer as f32 * 0.08);
            let scale = Vec3::new(9. + noise(4) * 9., h, 8. + noise(3) * 6.);
            let tf = Transform::from_translation(dir * (radius + noise(0) * 12.) + Vec3::Y * h * 0.45)
                .with_rotation(Quat::from_rotation_y(-a) * Quat::from_rotation_z(noise(5) * 0.42 - 0.21))
                .with_scale(scale);
            // Bottom cap of every cliff is buried underground (y < 0); skip it.
            sectors[octant_of(a)]
                .batch(if k % 4 == 0 { &shadow } else { &cliff })
                .append_filtered(&rock, &tf, |n| n.y > -0.5);
        }
    }
    let iron = materials.add(flat(Color::srgb_u8(37, 23, 36)));
    let red = materials.add(flat(Color::linear_rgb(3.0, 0.11, 0.015)));
    let block = Mesh::from(Cuboid::default());
    for k in 0..13 {
        let a = TAU * (k as f32 + 0.46) / 13.;
        let oct = octant_of(a);
        let dir = Vec3::new(a.sin(), 0., -a.cos());
        let lateral = Vec3::Y.cross(dir);
        // The largest floor is 136 m square. Keep even the widest foot
        // outside its 96.2 m circumradius.
        let origin = dir * (106. + hash_noise(k, 0, 9) * 13.);
        let h = 42. + hash_noise(k, 0, 3) * 27.;
        let at = |side: f32, t: f32| origin + Vec3::Y * (h * t) + lateral * side * (3.4 - 2.85 * t);
        let mut towers = MeshBatch::new();
        for side in [-1., 1.] {
            strut(&mut towers, &block, at(side, 0.), at(side, 1.), 0.47);
            for j in 0..8 {
                let t = j as f32 * 0.125;
                strut(&mut towers, &block, at(side, t), at(-side, t + 0.125), 0.22);
            }
        }
        let top = at(0., 1.);
        for t in [0.75, 0.9, 1.] {
            let p = at(0., t);
            strut(&mut towers, &block, p - lateral * 3.2, p + lateral * 3.2, 0.65);
        }
        strut(&mut towers, &block, at(0., 0.74), top + Vec3::Y * 5., 0.34);
        sectors[oct].merge(&iron, towers);
        sectors[oct].add(
            &block,
            &red,
            Transform::from_translation(top + Vec3::Y * 5.).with_scale(Vec3::splat(0.85)),
        );
    }
    let mut parts = Vec::new();
    for sector in sectors {
        for (mesh_h, mat) in sector.finish(&mut meshes) {
            // Re-center each sector mesh around its AABB centroid for tight frustum spheres.
            let mut offset = Vec3::ZERO;
            if let Some(mut m) = meshes.get_mut(&mesh_h)
                && let Some(bevy::mesh::VertexAttributeValues::Float32x3(pos)) = m.attribute_mut(Mesh::ATTRIBUTE_POSITION)
                && !pos.is_empty()
            {
                let mut lo = Vec3::splat(f32::INFINITY);
                let mut hi = Vec3::splat(f32::NEG_INFINITY);
                for p in pos.iter() {
                    let v = Vec3::from(*p);
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
                offset = (lo + hi) * 0.5;
                for p in pos.iter_mut() {
                    p[0] -= offset.x;
                    p[1] -= offset.y;
                    p[2] -= offset.z;
                }
            }
            parts.push((offset, mesh_h, mat));
        }
    }
    commands.insert_resource(Crater { parts, sky });
}
