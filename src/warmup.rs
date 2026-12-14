//! GPU pipeline warm-up: a "compiling shaders" screen at startup, then a
//! safety-net pass at every floor load.
//!
//! Startup ([`AppState::CompilingShaders`], render builds only): before the
//! main menu, a loading screen with a progress bar compiles every pipeline
//! gameplay can need, like the shader-compilation step of big PC / mobile
//! games. Bevy has no "compile everything" call (a pipeline is specialized
//! from mesh layout x material key x camera the first time it is drawn), so
//! the screen draws the whole [`WarmCatalog`] once, out of sight, through two
//! cameras that mirror the gameplay ones (the player camera and the weapon
//! overlay camera), and opens the menu when the [`PipelineCache`] has nothing
//! left to compile (or after [`BOOT_TIMEOUT_SECS`]). Driver shader caches make
//! later launches much shorter (a fresh Android install: ~1 s).
//!
//! Floor load:
//! Bevy specializes (and compiles) a render pipeline the first time a mesh
//! layout x material key x view combination is *drawn*. Without a warm-up the
//! first Ping Scan (additive beams / diamonds on the overlay camera), the first
//! shotgun volley (tracers, impacts, decals) and the Floor 5 boss content all
//! compile mid-fight: asynchronous on Linux / Windows (CPU contention on the
//! "Async Compute" thread and pop-in of short-lived effects), a full-frame
//! stall on wasm and macOS, where compilation is synchronous.
//!
//! Once a floor is built and the player camera exists, [`start_warmup`]
//! spawns a short-lived gallery under the player camera: one entity per
//! distinct pipeline signature (mesh vertex layout + topology, `StandardMaterial`
//! key + alpha mode, world or overlay layer) among
//! - every mesh entity already in the scene, hidden ones included (other guns,
//!   muzzle flashes, boss shield / tether, enrage halos), and
//! - the shared assets gameplay spawns later ([`WarmCatalog`]): FX shapes and
//!   every fade palette, enemy shots, weapon projectiles, decals, pickups,
//!   every demon kind with all its state / hit-flash looks, boss pylons, and
//!   the overlay-layer Ping Scan beams and diamonds.
//!
//! Every gallery entity is drawn but can never produce a fragment: the gallery
//! sits [`GALLERY_DEPTH`] behind the camera (both the world and the overlay
//! camera share that pose) at [`GALLERY_SCALE`], so the GPU clips every
//! triangle, and [`NoFrustumCulling`] keeps the CPU / GPU culling from dropping
//! it before specialization. It spawns no lights (shadow maps are disabled
//! game-wide). A render-world system publishes the [`PipelineCache`]'s
//! waiting count through [`PipelineProbe`]; [`finish_warmup`] despawns the
//! gallery once nothing is pending (after [`MIN_RENDER_FRAMES`]) or at
//! [`WARMUP_TIMEOUT_SECS`], and logs one `PIPELINE_WARMUP` line.
//!
//! `SEGNALE_NO_WARMUP=1` disables it on desktop (A/B runs); the browser and
//! Android builds have no process environment and always warm up. Skipped
//! under Solari ray tracing (every mesh entity there joins the RT scene).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::ecs::system::SystemParam;
use bevy::material::OpaqueRendererMethod;
use bevy::mesh::{BaseMeshPipelineKey, MeshVertexBufferLayout, MeshVertexBufferLayouts};
use bevy::pbr::StandardMaterialKey;
use bevy::prelude::*;
use bevy::render::render_resource::{IndexFormat, PipelineCache};
use bevy::render::{Render, RenderApp, RenderSystems};

use crate::decals::DecalAssets;
use crate::enemies::{EnemyAssets, EnemyKind, EnemyPart};
use crate::fx::{overlay_layer, FxAssets, OVERLAY_LAYER};
use crate::level::{LevelEntity, LevelGrid};
use crate::player::PlayerCamera;
use crate::state::AppState;
use crate::weapons::{BoltAssets, ParryAssets, PickupAssets, RocketAssets};

/// Desktop A/B switch: `SEGNALE_NO_WARMUP=1` disables the warm-up.
pub const NO_WARMUP_ENV: &str = "SEGNALE_NO_WARMUP";
/// Frames between the floor (and player camera) existing and the gallery
/// spawning: garrisons, bosses and viewmodels spawn on the following frames.
pub const ARM_FRAMES: u32 = 3;
/// Render frames the gallery stays up at least: extraction, specialization
/// and the pipeline queue each take a frame before the waiting count means
/// anything.
pub const MIN_RENDER_FRAMES: u32 = 3;
/// Hard cap on the gallery's lifetime.
pub const WARMUP_TIMEOUT_SECS: f32 = 3.0;
/// Hard cap on the startup compile screen (the menu opens anyway).
pub const BOOT_TIMEOUT_SECS: f32 = 60.0;
/// Camera-space depth of the gallery *behind* the camera (cameras look down
/// -Z): far past both near planes (0.05 world, 0.01 overlay).
pub const GALLERY_DEPTH: f32 = 1.0;
/// Uniform gallery scale: even a 1 km world-space batched mesh stays within
/// 0.1 m of [`GALLERY_DEPTH`], so every vertex is clipped.
pub const GALLERY_SCALE: f32 = 1e-4;

/// Safety cap on gallery entities (today's content dedups to a handful; only
/// meshes whose data left the main world get one signature each).
pub const MAX_GALLERY_ENTITIES: usize = 256;

/// `SEGNALE_NO_WARMUP` value -> disabled (`1` / `true`).
pub fn warmup_disabled_by_env(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some(v) if v == "1" || v.eq_ignore_ascii_case("true"))
}

/// Whether this process warms pipelines (desktop honours [`NO_WARMUP_ENV`];
/// wasm32 and Android have no process environment).
pub fn warmup_enabled_in_process() -> bool {
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    {
        true
    }
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    {
        !warmup_disabled_by_env(std::env::var(NO_WARMUP_ENV).ok().as_deref())
    }
}

// ---------------------------------------------------------------------------
// Pipeline signatures
// ---------------------------------------------------------------------------

/// Camera a gallery entity is drawn by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WarmLayer {
    /// The player camera (render layer 0).
    World,
    /// The viewmodel overlay camera ([`OVERLAY_LAYER`]).
    Overlay,
}

impl WarmLayer {
    /// Cameras that draw an entity on `layers` (`None` = layer 0).
    pub fn for_render_layers(layers: Option<&RenderLayers>) -> impl Iterator<Item = WarmLayer> {
        let (world, overlay) = match layers {
            Some(l) => (l.intersects(&RenderLayers::layer(0)), l.intersects(&RenderLayers::layer(OVERLAY_LAYER))),
            None => (true, false),
        };
        [(world, WarmLayer::World), (overlay, WarmLayer::Overlay)].into_iter().filter(|(on, _)| *on).map(|(_, l)| l)
    }
}

/// One (mesh, material, camera) combination gameplay can draw.
#[derive(Debug, Clone, PartialEq)]
pub struct WarmCombo {
    pub mesh: Handle<Mesh>,
    pub material: Handle<StandardMaterial>,
    pub layer: WarmLayer,
    /// When `Some`, the warmup gallery spawns a real [`SkinnedMesh`] hierarchy
    /// so `SKINNED` vertex/prepass shaders compile ahead of time.
    pub skeleton: Option<crate::enemy_meshes::SkeletonDef>,
}

/// The mesh half of a pipeline key: vertex buffer layout + topology / strip
/// index / morph bits (what `RenderMesh` feeds `specialize`). Meshes whose
/// data already left the main world get a per-asset signature.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MeshSig {
    Layout { layout: MeshVertexBufferLayout, key_bits: u64 },
    Unique(AssetId<Mesh>),
}

/// The material half of a pipeline key: [`StandardMaterialKey`] (cull mode,
/// depth bias, normal / relief / transmission features) + alpha mode class +
/// opaque render method. Colours, textures, `unlit` and `double_sided` are
/// uniforms and never fork a pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MaterialSig {
    key: u64,
    alpha: u8,
    method: u8,
}

pub fn mesh_sig(id: AssetId<Mesh>, mesh: &Mesh, layouts: &mut MeshVertexBufferLayouts) -> MeshSig {
    let (Ok(_), Ok(indices), Ok(morph)) = (mesh.try_attributes(), mesh.try_indices_option(), mesh.try_has_morph_targets()) else {
        return MeshSig::Unique(id);
    };
    let mut bits = BaseMeshPipelineKey::from_primitive_topology_and_strip_index(mesh.primitive_topology(), indices.map(IndexFormat::from));
    if morph {
        bits |= BaseMeshPipelineKey::MORPH_TARGETS;
    }
    MeshSig::Layout { layout: (*mesh.get_mesh_vertex_buffer_layout(layouts).0).clone(), key_bits: bits.bits() }
}

pub fn material_sig(m: &StandardMaterial) -> MaterialSig {
    let alpha = match m.alpha_mode {
        AlphaMode::Opaque => 0,
        AlphaMode::Mask(_) => 1,
        AlphaMode::Blend => 2,
        AlphaMode::Premultiplied => 3,
        AlphaMode::AlphaToCoverage => 4,
        AlphaMode::Add => 5,
        AlphaMode::Multiply => 6,
    };
    let method = match m.opaque_render_method {
        OpaqueRendererMethod::Forward => 0,
        OpaqueRendererMethod::Deferred => 1,
        OpaqueRendererMethod::Auto => 2,
    };
    MaterialSig { key: StandardMaterialKey::from(m).bits(), alpha, method }
}

/// First combo of every distinct `(mesh sig, material sig, layer)`; combos
/// whose assets are missing are dropped.
pub fn dedup_combos(combos: &[WarmCombo], meshes: &Assets<Mesh>, materials: &Assets<StandardMaterial>) -> Vec<WarmCombo> {
    let mut layouts = MeshVertexBufferLayouts::default();
    let mut mesh_ids: HashMap<MeshSig, usize> = HashMap::new();
    let mut by_mesh: HashMap<AssetId<Mesh>, Option<usize>> = HashMap::new();
    let mut by_mat: HashMap<AssetId<StandardMaterial>, Option<MaterialSig>> = HashMap::new();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for c in combos {
        let mesh = *by_mesh.entry(c.mesh.id()).or_insert_with(|| {
            let sig = mesh_sig(c.mesh.id(), meshes.get(&c.mesh)?, &mut layouts);
            let next = mesh_ids.len();
            Some(*mesh_ids.entry(sig).or_insert(next))
        });
        let mat = *by_mat.entry(c.material.id()).or_insert_with(|| materials.get(&c.material).map(material_sig));
        if let (Some(mesh), Some(mat)) = (mesh, mat)
            && seen.insert((mesh, mat, c.layer))
        {
            out.push(c.clone());
        }
    }
    out
}

// ---------------------------------------------------------------------------
// What gameplay can show later
// ---------------------------------------------------------------------------

/// Shared gameplay assets whose combinations may first appear mid-floor.
#[derive(Default, Clone, Copy)]
pub struct WarmCatalog<'a> {
    pub fx: Option<&'a FxAssets>,
    pub enemies: Option<&'a EnemyAssets>,
    pub decals: Option<&'a DecalAssets>,
    pub bolts: Option<&'a BoltAssets>,
    pub parry: Option<&'a ParryAssets>,
    pub rockets: Option<&'a RocketAssets>,
    pub pickups: Option<&'a PickupAssets>,
}

fn cross(out: &mut Vec<WarmCombo>, layer: WarmLayer, meshes: &[Handle<Mesh>], materials: &[Handle<StandardMaterial>]) {
    for mesh in meshes {
        for material in materials {
            out.push(WarmCombo { mesh: mesh.clone(), material: material.clone(), layer, skeleton: None });
        }
    }
}

fn pairs<'a>(out: &mut Vec<WarmCombo>, layer: WarmLayer, parts: impl IntoIterator<Item = (&'a Handle<Mesh>, &'a Handle<StandardMaterial>)>) {
    out.extend(parts.into_iter().map(|(m, mat)| WarmCombo { mesh: m.clone(), material: mat.clone(), layer, skeleton: None }));
}

/// Every material of every fade palette built so far (all steps).
pub fn fade_palette_materials(fx: &FxAssets) -> Vec<Handle<StandardMaterial>> {
    let cache = fx.fades.lock().unwrap_or_else(|e| e.into_inner());
    cache.palettes().flat_map(|p| p.iter().cloned()).collect()
}

fn fx_combos(out: &mut Vec<WarmCombo>, fx: &FxAssets) {
    let meshes = [
        &fx.cube,
        &fx.shard,
        &fx.sphere,
        &fx.beam,
        &fx.ring,
        &fx.shell_cyl,
        &fx.proj_orb_mesh,
        &fx.proj_needle_mesh,
        &fx.proj_needle_sheath,
        &fx.mortar_sleeve,
        &fx.gib_chunk,
        &fx.gib_horn,
        &fx.gib_plate,
        &fx.gib_shard,
    ]
    .map(Clone::clone);
    let mut mats = vec![
        fx.tracer.clone(),
        fx.tracer_core.clone(),
        fx.cyan_core.clone(),
        fx.shell_red.clone(),
        fx.shell_brass.clone(),
        fx.decoy_body.clone(),
        fx.decoy_screen_amber.clone(),
        fx.decoy_screen_cyan.clone(),
        fx.decoy_ring.clone(),
    ];
    mats.extend(fx.gib_mats.iter().cloned());
    for c in crate::fx::BurstColor::ALL {
        mats.push(fx.mat(c));
        let look = fx.shot_look(c);
        mats.extend([look.core.clone(), look.halo.clone(), look.ring.clone()]);
    }
    let fades = fade_palette_materials(fx);
    mats.extend(fades.iter().cloned());
    cross(out, WarmLayer::World, &meshes, &mats);
    // Ping Scan x-ray beacons: fade-palette beams on the overlay camera.
    cross(out, WarmLayer::Overlay, std::slice::from_ref(&fx.beam), &fades);
}

fn part_handles<'a>(parts: impl IntoIterator<Item = &'a EnemyPart>) -> (Vec<Handle<Mesh>>, Vec<Handle<StandardMaterial>>) {
    parts.into_iter().map(|p| (p.mesh.clone(), p.material.clone())).unzip()
}

fn enemy_combos(out: &mut Vec<WarmCombo>, ea: &EnemyAssets) {
    let prims = [&ea.cube, &ea.sphere, &ea.capsule, &ea.cone, &ea.cylinder, &ea.ring, &ea.boss_shield_mesh].map(Clone::clone);
    let named = [
        &ea.bone,
        &ea.horn,
        &ea.dark,
        &ea.metal_plate,
        &ea.imp_dark,
        &ea.caco_iris,
        &ea.caco_maw,
        &ea.fiend_green,
        &ea.baron_gold,
        &ea.baron_hellfire,
        &ea.hazard,
        &ea.obsidian,
        &ea.sniper_ti,
        &ea.ping_ring,
        &ea.enrage_halo,
        &ea.fiend_ring,
        &ea.phase_obsidian,
        &ea.phase_core,
        &ea.sniper_lens,
        &ea.sniper_liner,
        &ea.sniper_laser,
        &ea.carrier_core,
        &ea.boss_shield,
        &ea.boss_tether,
        &ea.pylon_core,
    ]
    .map(Clone::clone);
    cross(out, WarmLayer::World, &prims, &named);
    // Every demon kind (the floor's garrison may not include it yet: escorts,
    // the Floor 5 boss) with every state / hit-flash look on its baked parts.
    for kind in EnemyKind::ALL {
        let i = kind.index();
        let (body_meshes, mut body_mats) = part_handles(ea.models[i].iter());
        let (rig_meshes, rig_mats) = part_handles(ea.rigs[i].iter().flat_map(|r| r.parts.iter()));
        let look = ea.look(kind);
        body_mats.extend(look.body.iter().cloned());
        body_mats.extend(look.flash.iter().flatten().cloned());
        body_mats.extend([look.eye.clone(), look.eye_enraged.clone()]);
        if let Some(skel) = &ea.skeletons[i] {
            for mesh in &body_meshes {
                for material in &body_mats {
                    out.push(WarmCombo {
                        mesh: mesh.clone(),
                        material: material.clone(),
                        layer: WarmLayer::World,
                        skeleton: Some(skel.clone()),
                    });
                }
            }
            if !rig_meshes.is_empty() {
                let mut all_rig_mats = rig_mats;
                all_rig_mats.extend(body_mats.iter().cloned());
                cross(out, WarmLayer::World, &rig_meshes, &all_rig_mats);
            }
        } else {
            let mut all_meshes = body_meshes;
            all_meshes.extend(rig_meshes);
            body_mats.extend(rig_mats);
            cross(out, WarmLayer::World, &all_meshes, &body_mats);
        }
    }
    pairs(out, WarmLayer::World, ea.pylon_model.iter().chain(&ea.pylon_ring.parts).map(|p| (&p.mesh, &p.material)));
    // Ping Scan x-ray diamonds over marked demons.
    cross(out, WarmLayer::Overlay, std::slice::from_ref(&ea.cube), std::slice::from_ref(&ea.ping_ring));
}

impl WarmCatalog<'_> {
    pub fn from_world(world: &World) -> WarmCatalog<'_> {
        WarmCatalog {
            fx: world.get_resource(),
            enemies: world.get_resource(),
            decals: world.get_resource(),
            bolts: world.get_resource(),
            parry: world.get_resource(),
            rockets: world.get_resource(),
            pickups: world.get_resource(),
        }
    }

    /// Every combination gameplay can spawn from the shared assets (before
    /// signature dedup).
    pub fn combos(&self) -> Vec<WarmCombo> {
        let mut out = Vec::new();
        if let Some(fx) = self.fx {
            fx_combos(&mut out, fx);
        }
        if let Some(ea) = self.enemies {
            enemy_combos(&mut out, ea);
        }
        if let Some(d) = self.decals {
            cross(&mut out, WarmLayer::World, std::slice::from_ref(&d.quad), &d.materials);
        }
        if let Some(b) = self.bolts {
            cross(&mut out, WarmLayer::World, &[b.core_mesh.clone(), b.halo_mesh.clone()], &[b.core_mat.clone(), b.halo_mat.clone()]);
        }
        if let Some(p) = self.parry {
            let meshes = [p.core_mesh.clone(), p.halo_mesh.clone(), p.ring_mesh.clone()];
            cross(&mut out, WarmLayer::World, &meshes, &[p.core_mat.clone(), p.halo_mat.clone(), p.ring_mat.clone()]);
        }
        if let Some(r) = self.rockets {
            pairs(&mut out, WarmLayer::World, r.models.iter().map(|(m, mat)| (m, mat)));
        }
        if let Some(p) = self.pickups {
            pairs(&mut out, WarmLayer::World, p.models.iter().flatten().map(|(m, mat)| (m, mat)));
        }
        out
    }
}

#[derive(SystemParam)]
pub struct WarmCatalogParam<'w> {
    fx: Option<Res<'w, FxAssets>>,
    enemies: Option<Res<'w, EnemyAssets>>,
    decals: Option<Res<'w, DecalAssets>>,
    bolts: Option<Res<'w, BoltAssets>>,
    parry: Option<Res<'w, ParryAssets>>,
    rockets: Option<Res<'w, RocketAssets>>,
    pickups: Option<Res<'w, PickupAssets>>,
}

impl WarmCatalogParam<'_> {
    fn catalog(&self) -> WarmCatalog<'_> {
        WarmCatalog {
            fx: self.fx.as_deref(),
            enemies: self.enemies.as_deref(),
            decals: self.decals.as_deref(),
            bolts: self.bolts.as_deref(),
            parry: self.parry.as_deref(),
            rockets: self.rockets.as_deref(),
            pickups: self.pickups.as_deref(),
        }
    }
}

// ---------------------------------------------------------------------------
// Gallery
// ---------------------------------------------------------------------------

/// Root of a warm-up gallery (child of the player camera).
#[derive(Component)]
pub struct WarmupGallery;

/// One drawn-but-invisible gallery entity.
#[derive(Component)]
pub struct WarmupPiece;

/// Camera-local pose of the gallery: behind the camera, shrunk to a point.
pub fn gallery_transform() -> Transform {
    Transform::from_xyz(0.0, 0.0, GALLERY_DEPTH).with_scale(Vec3::splat(GALLERY_SCALE))
}

/// Spawn one gallery piece per combo under `camera`; returns the root.
pub fn spawn_gallery(commands: &mut Commands, camera: Entity, combos: &[WarmCombo]) -> Entity {
    let root = commands.spawn((WarmupGallery, LevelEntity, ChildOf(camera), gallery_transform(), Visibility::Inherited)).id();
    for c in combos {
        let piece = {
            let mut e = commands.spawn((
                WarmupPiece,
                ChildOf(root),
                Mesh3d(c.mesh.clone()),
                MeshMaterial3d(c.material.clone()),
                Transform::IDENTITY,
                Visibility::Inherited,
                NoFrustumCulling,
            ));
            if c.layer == WarmLayer::Overlay {
                e.insert(overlay_layer());
            }
            e.id()
        };
        if let Some(skel) = &c.skeleton {
            crate::enemy_meshes::spawn_skeleton(commands, root, piece, skel);
        }
    }
    root
}

/// Why a warm-up ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarmupEnd {
    /// No pipeline left waiting after [`MIN_RENDER_FRAMES`].
    Compiled,
    /// [`WARMUP_TIMEOUT_SECS`] elapsed first.
    TimedOut,
}

/// Whether a gallery alive for `render_frames` render frames and
/// `elapsed_secs`, with `pending` pipelines still compiling, can go.
pub fn warmup_end(render_frames: u32, pending: usize, elapsed_secs: f32, timeout_secs: f32) -> Option<WarmupEnd> {
    if render_frames >= MIN_RENDER_FRAMES && pending == 0 {
        Some(WarmupEnd::Compiled)
    } else if elapsed_secs >= timeout_secs {
        Some(WarmupEnd::TimedOut)
    } else {
        None
    }
}

/// Render world -> main world: pipelines still waiting in the
/// [`PipelineCache`] after this frame's queue processing, and a count of
/// render frames seen.
#[derive(Resource, Clone, Default)]
pub struct PipelineProbe(Arc<ProbeCounters>);

#[derive(Default)]
struct ProbeCounters {
    pending: AtomicUsize,
    frames: AtomicU32,
}

impl PipelineProbe {
    pub fn pending(&self) -> usize {
        self.0.pending.load(Ordering::Relaxed)
    }

    pub fn frames(&self) -> u32 {
        self.0.frames.load(Ordering::Relaxed)
    }

    fn publish(&self, pending: usize) {
        self.0.pending.store(pending, Ordering::Relaxed);
        self.0.frames.fetch_add(1, Ordering::Relaxed);
    }
}

/// Runs in [`RenderSystems::Cleanup`], after `PipelineCache::process_queue`.
fn probe_pipeline_cache(cache: Option<Res<PipelineCache>>, probe: Res<PipelineProbe>) {
    if let Some(cache) = cache {
        probe.publish(cache.waiting_pipelines().count());
    }
}

type FloorKey = (u32, u64, u64);

struct RunningWarmup {
    root: Entity,
    floor: u32,
    entities: usize,
    started_secs: f64,
    start_frame: u32,
    /// Most pipelines seen compiling at once during the run.
    peak_pending: usize,
}

#[derive(Default)]
enum WarmupPhase {
    #[default]
    Idle,
    Arming {
        key: FloorKey,
        frames: u32,
    },
    Running(RunningWarmup),
}

#[derive(Resource, Default)]
pub struct WarmupState {
    /// Floor the last gallery was spawned for.
    last: Option<FloorKey>,
    phase: WarmupPhase,
}

/// Idle -> Arming once a new floor and the player camera exist, then spawn
/// the gallery [`ARM_FRAMES`] later.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn start_warmup(
    mut commands: Commands,
    mut st: ResMut<WarmupState>,
    app_state: Res<State<AppState>>,
    grid: Option<Res<LevelGrid>>,
    cameras: Query<Entity, With<PlayerCamera>>,
    scene: Query<
        (&Mesh3d, &MeshMaterial3d<StandardMaterial>, Option<&RenderLayers>),
        (Without<WarmupPiece>, Without<bevy::mesh::skinning::SkinnedMesh>),
    >,
    catalog: WarmCatalogParam,
    (meshes, materials): (Res<Assets<Mesh>>, Res<Assets<StandardMaterial>>),
    (probe, time): (Res<PipelineProbe>, Res<Time<Real>>),
) {
    let Some(grid) = grid else {
        st.last = None;
        if matches!(st.phase, WarmupPhase::Arming { .. }) {
            st.phase = WarmupPhase::Idle;
        }
        return;
    };
    let key = (grid.floor, grid.seed, grid.run_seed);
    let camera = cameras.iter().next();
    match &mut st.phase {
        WarmupPhase::Running(_) => {}
        WarmupPhase::Idle => {
            if st.last != Some(key) && *app_state.get() == AppState::Playing && camera.is_some() {
                st.phase = WarmupPhase::Arming { key, frames: ARM_FRAMES };
            }
        }
        WarmupPhase::Arming { key: armed, frames } => {
            if *armed != key || camera.is_none() {
                st.phase = WarmupPhase::Idle;
            } else if *frames > 0 {
                *frames -= 1;
            } else if let Some(camera) = camera {
                let mut combos = catalog.catalog().combos();
                for (mesh, material, layers) in &scene {
                    for layer in WarmLayer::for_render_layers(layers) {
                        combos.push(WarmCombo { mesh: mesh.0.clone(), material: material.0.clone(), layer, skeleton: None });
                    }
                }
                let mut gallery = dedup_combos(&combos, &meshes, &materials);
                gallery.truncate(MAX_GALLERY_ENTITIES);
                let root = spawn_gallery(&mut commands, camera, &gallery);
                st.last = Some(key);
                st.phase = WarmupPhase::Running(RunningWarmup {
                    root,
                    floor: grid.floor,
                    entities: gallery.len(),
                    started_secs: time.elapsed_secs_f64(),
                    start_frame: probe.frames(),
                    peak_pending: 0,
                });
            }
        }
    }
}

/// Despawn the gallery once its pipelines compiled (or on timeout / if the
/// player camera went away) and log the A/B line.
fn finish_warmup(
    mut commands: Commands,
    mut st: ResMut<WarmupState>,
    probe: Res<PipelineProbe>,
    time: Res<Time<Real>>,
    galleries: Query<(), With<WarmupGallery>>,
) {
    let WarmupPhase::Running(run) = &mut st.phase else {
        return;
    };
    let elapsed = time.elapsed_secs_f64() - run.started_secs;
    let pending = probe.pending();
    run.peak_pending = run.peak_pending.max(pending);
    let gone = !galleries.contains(run.root);
    if !gone && warmup_end(probe.frames().wrapping_sub(run.start_frame), pending, elapsed as f32, WARMUP_TIMEOUT_SECS).is_none() {
        return;
    }
    commands.entity(run.root).try_despawn();
    info!(
        "PIPELINE_WARMUP floor={} entities={} ms={:.0} peak_pending={} pending_at_end={}",
        run.floor, run.entities, elapsed * 1000.0, run.peak_pending, pending
    );
    st.phase = WarmupPhase::Idle;
}

// ---------------------------------------------------------------------------
// Startup compile screen
// ---------------------------------------------------------------------------

#[derive(Component)]
struct BootProgressBar;

#[derive(Component)]
struct BootProgressLabel;

/// Startup compile screen state.
#[derive(Resource)]
struct BootCompile {
    /// Mirrors the player camera; the gallery hangs under it.
    world_camera: Entity,
    arm_frames: u32,
    run: Option<RunningWarmup>,
    /// Most pipelines seen waiting at once (the progress bar's 100%).
    peak_pending: usize,
    shown: f32,
}

/// Progress of the compile screen in `[0, 1]`: never goes backwards, even when
/// late specializations raise the waiting count.
pub fn boot_progress(shown: f32, peak_pending: usize, pending: usize) -> f32 {
    let now = if peak_pending == 0 { 0.0 } else { 1.0 - pending.min(peak_pending) as f32 / peak_pending as f32 };
    shown.max(now).clamp(0.0, 1.0)
}

/// Cameras and loading UI of [`AppState::CompilingShaders`].
fn enter_boot(
    mut commands: Commands,
    msaa: Option<Res<crate::perf::RenderMsaa>>,
    render_prepass: Option<Res<crate::perf::RenderDepthPrepass>>,
    raytracing: Option<Res<crate::raytracing::RaytracingActive>>,
    tex: Option<Res<crate::ui_kit::UiKitTextures>>,
    baked: Option<Res<crate::baked_light::BakedLighting>>,
    images: Option<ResMut<Assets<Image>>>,
) {
    use crate::ui_kit::{ACID_DARK, ACID_GREEN, INK_BLACK};
    let msaa = msaa.map(|m| m.0).unwrap_or_default();
    let rt = raytracing.is_some_and(|r| r.0);
    let depth_prepass = render_prepass.map_or_else(|| crate::player::world_depth_prepass_in_process(rt), |p| p.0);
    let scope = DespawnOnExit(AppState::CompilingShaders);
    // Same view keys as `player::spawn_player`'s PlayerCamera (Camera3d, MSAA,
    // perspective, optional early-Z depth prepass) and `weapons::spawn_viewmodels`' OverlayCamera.
    let mut world_cam = commands.spawn((
        scope.clone(),
        Camera3d::default(),
        Camera { order: -1, clear_color: ClearColorConfig::Custom(INK_BLACK), ..default() },
        msaa,
        Projection::Perspective(PerspectiveProjection { near: 0.05, far: 400.0, ..default() }),
        Transform::default(),
    ));
    if depth_prepass {
        world_cam.insert((bevy::core_pipeline::prepass::DepthPrepass, bevy::pbr::NoDepthPrepassCopy));
    }
    let world_camera = world_cam.id();
    commands.spawn((
        scope.clone(),
        Camera3d::default(),
        Camera { order: 1, clear_color: ClearColorConfig::None, ..default() },
        msaa,
        Projection::Perspective(PerspectiveProjection { near: 0.01, far: 400.0, ..default() }),
        overlay_layer(),
        bevy::light::cluster::ClusterConfig::Single,
        Transform::default(),
    ));
    // UI on top, drawing no 3D layer.
    commands.spawn((
        scope.clone(),
        Camera3d::default(),
        Camera { order: 2, clear_color: ClearColorConfig::None, ..default() },
        msaa,
        RenderLayers::none(),
        IsDefaultUiCamera,
    ));
    // Levels carry a baked irradiance volume, which changes every lit
    // pipeline's view key: a placeholder volume around both cameras compiles
    // those variants here instead of at the first floor load.
    if let Some(mut images) = images.filter(|_| baked.is_some_and(|b| b.0) && !rt) {
        commands.spawn((
            scope.clone(),
            bevy::light::IrradianceVolume { voxels: images.add(crate::baked_light::placeholder_volume_image()), intensity: 0.0, affects_lightmapped_meshes: true },
            Transform::from_scale(Vec3::splat(10_000.0)),
        ));
    }
    let root = crate::ui_kit::punk_screen_root(&mut commands, AppState::CompilingShaders, tex.as_deref(), INK_BLACK, 0.35);
    let column = commands
        .spawn((
            ChildOf(root),
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(14.0),
                ..default()
            },
        ))
        .id();
    commands.spawn((ChildOf(column), crate::hud::text("SEGNALE DEBOLE", 44.0, Color::WHITE)));
    commands.spawn((ChildOf(column), crate::hud::text("COMPILING SHADERS", 18.0, ACID_GREEN)));
    let track = commands
        .spawn((
            ChildOf(column),
            Node { width: Val::Percent(42.0), height: Val::Px(10.0), ..default() },
            BackgroundColor(ACID_DARK),
        ))
        .id();
    commands.spawn((
        ChildOf(track),
        BootProgressBar,
        Node { width: Val::Percent(0.0), height: Val::Percent(100.0), ..default() },
        BackgroundColor(ACID_GREEN),
    ));
    commands.spawn((ChildOf(column), BootProgressLabel, crate::hud::text("0%", 14.0, ACID_GREEN)));
    commands.insert_resource(BootCompile { world_camera, arm_frames: ARM_FRAMES, run: None, peak_pending: 0, shown: 0.0 });
}

/// Draws the catalog once, tracks the compile and opens the menu when done.
#[allow(clippy::too_many_arguments)]
fn run_boot(
    mut commands: Commands,
    boot: Option<ResMut<BootCompile>>,
    patches: Option<Res<crate::shader_patch::ShaderPatchesReady>>,
    catalog: WarmCatalogParam,
    (meshes, materials): (Res<Assets<Mesh>>, Res<Assets<StandardMaterial>>),
    (probe, time): (Res<PipelineProbe>, Res<Time<Real>>),
    mut next: ResMut<NextState<AppState>>,
    mut bars: Query<&mut Node, With<BootProgressBar>>,
    mut labels: Query<&mut Text, With<BootProgressLabel>>,
) {
    let Some(mut boot) = boot else { return };
    if patches.is_some_and(|p| !p.0) {
        return;
    }
    if boot.arm_frames > 0 {
        boot.arm_frames -= 1;
        return;
    }
    let Some(run) = &boot.run else {
        let mut gallery = dedup_combos(&catalog.catalog().combos(), &meshes, &materials);
        gallery.truncate(MAX_GALLERY_ENTITIES);
        let root = spawn_gallery(&mut commands, boot.world_camera, &gallery);
        boot.run = Some(RunningWarmup {
            root,
            floor: 0,
            entities: gallery.len(),
            started_secs: time.elapsed_secs_f64(),
            start_frame: probe.frames(),
            peak_pending: 0,
        });
        return;
    };
    let (entities, started, start_frame) = (run.entities, run.started_secs, run.start_frame);
    let pending = probe.pending();
    boot.peak_pending = boot.peak_pending.max(pending);
    let frames = probe.frames().wrapping_sub(start_frame);
    let progress = if frames >= MIN_RENDER_FRAMES { boot_progress(boot.shown, boot.peak_pending, pending) } else { 0.0 };
    boot.shown = progress;
    for mut node in &mut bars {
        node.width = Val::Percent(100.0 * progress);
    }
    for mut text in &mut labels {
        text.0 = format!("{:.0}%", 100.0 * progress);
    }
    let elapsed = time.elapsed_secs_f64() - started;
    if let Some(end) = warmup_end(frames, pending, elapsed as f32, BOOT_TIMEOUT_SECS) {
        info!(
            "PIPELINE_WARMUP floor=boot entities={entities} ms={:.0} peak_pending={} pending_at_end={pending} end={end:?}",
            elapsed * 1000.0,
            boot.peak_pending
        );
        commands.remove_resource::<BootCompile>();
        next.set(AppState::MainMenu);
    }
}

/// Ray tracing (Solari) skips the compile screen, like the floor warm-up.
fn skip_boot(mut next: ResMut<NextState<AppState>>) {
    next.set(AppState::MainMenu);
}

/// Render-side probe + main-world gallery driver (render builds only).
pub struct PipelineWarmupPlugin;

impl Plugin for PipelineWarmupPlugin {
    fn build(&self, app: &mut App) {
        if !warmup_enabled_in_process() {
            info!("PIPELINE_WARMUP disabled by {NO_WARMUP_ENV}");
            return;
        }
        let probe = PipelineProbe::default();
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return; // headless: nothing to compile
        };
        render_app.insert_resource(probe.clone()).add_systems(Render, probe_pipeline_cache.in_set(RenderSystems::Cleanup));
        // Finish before start: a gallery is never judged on the frame it spawns.
        app.insert_resource(probe)
            .init_resource::<WarmupState>()
            // Render builds open on the compile screen instead of the menu.
            .insert_state(AppState::CompilingShaders)
            .add_systems(OnEnter(AppState::CompilingShaders), enter_boot)
            .add_systems(
                Update,
                (
                    run_boot.run_if(not(crate::raytracing::rt_active)),
                    skip_boot.run_if(crate::raytracing::rt_active),
                )
                    .run_if(in_state(AppState::CompilingShaders)),
            )
            .add_systems(Update, (finish_warmup, start_warmup).chain().run_if(not(crate::raytracing::rt_active)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decals::DecalKind;
    use crate::fx::BurstColor;

    fn has(combos: &[WarmCombo], layer: WarmLayer, mat: &Handle<StandardMaterial>) -> bool {
        combos.iter().any(|c| c.layer == layer && c.material == *mat)
    }

    #[test]
    fn env_toggle_parses_only_explicit_opt_out() {
        assert!(warmup_disabled_by_env(Some("1")));
        assert!(warmup_disabled_by_env(Some(" TRUE ")));
        assert!(!warmup_disabled_by_env(None));
        assert!(!warmup_disabled_by_env(Some("0")));
        assert!(!warmup_disabled_by_env(Some("")));
    }

    #[test]
    fn warmup_waits_for_render_frames_then_pending_zero_with_hard_timeout() {
        // Too early: the pipelines were not even queued yet.
        assert_eq!(warmup_end(0, 0, 0.0, WARMUP_TIMEOUT_SECS), None);
        assert_eq!(warmup_end(MIN_RENDER_FRAMES - 1, 0, 0.5, WARMUP_TIMEOUT_SECS), None);
        // Still compiling.
        assert_eq!(warmup_end(MIN_RENDER_FRAMES + 5, 4, 1.0, WARMUP_TIMEOUT_SECS), None);
        assert_eq!(warmup_end(MIN_RENDER_FRAMES, 0, 0.1, WARMUP_TIMEOUT_SECS), Some(WarmupEnd::Compiled));
        assert_eq!(warmup_end(MIN_RENDER_FRAMES + 5, 4, WARMUP_TIMEOUT_SECS, WARMUP_TIMEOUT_SECS), Some(WarmupEnd::TimedOut));
        // A stalled renderer (no render frames) still times out.
        assert_eq!(warmup_end(0, 0, WARMUP_TIMEOUT_SECS + 1.0, WARMUP_TIMEOUT_SECS), Some(WarmupEnd::TimedOut));
        // The startup screen has its own, longer budget.
        assert_eq!(warmup_end(MIN_RENDER_FRAMES + 5, 4, WARMUP_TIMEOUT_SECS + 1.0, BOOT_TIMEOUT_SECS), None);
    }

    #[test]
    fn boot_progress_fills_and_never_goes_backwards() {
        assert_eq!(boot_progress(0.0, 0, 0), 0.0);
        assert_eq!(boot_progress(0.0, 10, 10), 0.0);
        assert!((boot_progress(0.0, 10, 5) - 0.5).abs() < 1e-6);
        assert_eq!(boot_progress(0.0, 10, 0), 1.0);
        // A late burst of specializations does not rewind the bar.
        assert!((boot_progress(0.7, 20, 15) - 0.7).abs() < 1e-6);
    }

    #[test]
    fn catalog_covers_every_palette_projectile_decal_and_demon_look() {
        let app = crate::build_headless_test_app();
        let world = app.world();
        let catalog = WarmCatalog::from_world(world);
        let combos = catalog.combos();
        let fx = catalog.fx.expect("FxAssets");
        for c in BurstColor::ALL {
            assert!(has(&combos, WarmLayer::World, &fx.mat(c)), "burst {c:?}");
            let look = fx.shot_look(c);
            for m in [&look.core, &look.halo, &look.ring] {
                assert!(has(&combos, WarmLayer::World, m), "enemy shot {c:?}");
            }
        }
        for m in [&fx.tracer, &fx.tracer_core, &fx.smoke] {
            assert!(has(&combos, WarmLayer::World, m));
        }
        // Every prewarmed fade palette (all steps), in the world and on the
        // overlay (Ping Scan x-ray beams).
        let fades = fade_palette_materials(fx);
        assert!(fades.len() >= 10 * crate::fx::FADE_STEPS, "startup prewarms palettes: {}", fades.len());
        for m in &fades {
            assert!(has(&combos, WarmLayer::World, m) && has(&combos, WarmLayer::Overlay, m));
        }
        let decals = catalog.decals.expect("DecalAssets");
        for k in DecalKind::ALL {
            assert!(has(&combos, WarmLayer::World, &decals.material(k)), "decal {k:?}");
        }
        let ea = catalog.enemies.expect("EnemyAssets");
        for kind in EnemyKind::ALL {
            let look = ea.look(kind);
            for m in look.body.iter().chain(look.flash.iter().flatten()).chain([&look.eye, &look.eye_enraged]) {
                assert!(has(&combos, WarmLayer::World, m), "{kind:?} look");
            }
            for p in &ea.models[kind.index()] {
                assert!(combos.iter().any(|c| c.mesh == p.mesh && c.material == p.material), "{kind:?} part");
            }
        }
        for m in [&ea.boss_shield, &ea.boss_tether, &ea.pylon_core, &ea.sniper_laser, &ea.enrage_halo] {
            assert!(has(&combos, WarmLayer::World, m));
        }
        for p in ea.pylon_model.iter().chain(&ea.pylon_ring.parts) {
            assert!(combos.iter().any(|c| c.mesh == p.mesh && c.material == p.material), "pylon part");
        }
        assert!(combos.iter().any(|c| c.layer == WarmLayer::Overlay && c.mesh == ea.cube && c.material == ea.ping_ring));
        let bolts = catalog.bolts.expect("BoltAssets");
        let parry = catalog.parry.expect("ParryAssets");
        for m in [&bolts.core_mat, &bolts.halo_mat, &parry.core_mat, &parry.halo_mat, &parry.ring_mat] {
            assert!(has(&combos, WarmLayer::World, m));
        }
        for (_, m) in &catalog.rockets.expect("RocketAssets").models {
            assert!(has(&combos, WarmLayer::World, m));
        }
        let gallery = dedup_combos(&combos, world.resource::<Assets<Mesh>>(), world.resource::<Assets<StandardMaterial>>());
        // Thousands of combos share a handful of pipelines: the gallery stays tiny.
        assert!(gallery.len() <= 32 && combos.len() > 50 * gallery.len(), "{} combos -> {}", combos.len(), gallery.len());
        let overlay_mats: Vec<_> = gallery.iter().filter(|c| c.layer == WarmLayer::Overlay).map(|c| &c.material).collect();
        let additive = |h: &Handle<StandardMaterial>| world.resource::<Assets<StandardMaterial>>().get(h).is_some_and(|m| m.alpha_mode == AlphaMode::Add);
        assert!(overlay_mats.into_iter().any(additive), "overlay camera gets its additive pipeline");
    }

    #[test]
    fn dedup_keeps_one_combo_per_pipeline_signature() {
        let mut meshes = Assets::<Mesh>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let cube = meshes.add(Cuboid::default());
        let sphere = meshes.add(Sphere::new(1.0).mesh().ico(1).unwrap());
        let mut colored = Mesh::from(Cuboid::default());
        let n = colored.count_vertices();
        colored.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32; 4]; n]);
        let colored = meshes.add(colored);
        let add_a = materials.add(crate::fx::additive_glow(Color::srgb(1.0, 0.0, 0.0), 0.5));
        let add_b = materials.add(crate::fx::additive_glow(Color::srgb(0.0, 1.0, 0.0), 0.9));
        let opaque = materials.add(StandardMaterial { unlit: true, ..default() });
        let opaque_lit = materials.add(StandardMaterial::default());
        let biased = materials.add(StandardMaterial { alpha_mode: AlphaMode::Blend, depth_bias: 4.0, ..default() });
        let blend = materials.add(StandardMaterial { alpha_mode: AlphaMode::Blend, ..default() });
        let missing = Handle::<StandardMaterial>::default();

        let mut combos = Vec::new();
        cross(&mut combos, WarmLayer::World, &[cube.clone(), sphere.clone(), colored.clone()], &[
            add_a.clone(),
            add_b.clone(),
            opaque.clone(),
            opaque_lit.clone(),
            biased.clone(),
            blend.clone(),
            missing,
        ]);
        cross(&mut combos, WarmLayer::Overlay, std::slice::from_ref(&sphere), &[add_a.clone(), add_b.clone()]);
        let out = dedup_combos(&combos, &meshes, &materials);
        // Layouts: {cube, sphere} share one, the vertex-coloured cube another.
        // Material sigs: additive (colour / alpha are uniforms), opaque
        // (`unlit` is a uniform flag), blend, depth-biased blend.
        assert_eq!(out.iter().filter(|c| c.layer == WarmLayer::World).count(), 2 * 4);
        assert_eq!(out.iter().filter(|c| c.layer == WarmLayer::Overlay).count(), 1);
        assert!(out.iter().any(|c| c.mesh == colored && c.material == biased));
        assert!(out.iter().all(|c| c.material != add_b && c.material != opaque_lit));
        assert!(out.iter().filter(|c| c.layer == WarmLayer::World).all(|c| c.mesh != sphere));
    }

    #[test]
    fn gallery_is_drawn_behind_the_camera_and_never_culled() {
        let mut world = World::new();
        let camera = world.spawn(Transform::default()).id();
        let mut meshes = Assets::<Mesh>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mesh = meshes.add(Cuboid::default());
        let combos = [
            WarmCombo { mesh: mesh.clone(), material: materials.add(StandardMaterial::default()), layer: WarmLayer::World, skeleton: None },
            WarmCombo { mesh, material: materials.add(crate::fx::additive_glow(Color::WHITE, 0.5)), layer: WarmLayer::Overlay, skeleton: None },
        ];
        let root = spawn_gallery(&mut world.commands(), camera, &combos);
        world.flush();
        let tf = *world.get::<Transform>(root).unwrap();
        // Cameras look down -Z: the gallery is behind both near planes, and a
        // 1 km mesh shrinks to 0.1 m around it.
        assert!(tf.translation.z - 1000.0 * tf.scale.max_element() > 0.5, "{tf:?}");
        assert_eq!(world.get::<ChildOf>(root).map(|c| c.parent()), Some(camera));
        let mut q = world.query_filtered::<(Option<&RenderLayers>, &Visibility, Has<NoFrustumCulling>, &ChildOf), With<WarmupPiece>>();
        let pieces: Vec<_> = q.iter(&world).map(|(l, v, nfc, p)| (l.cloned(), *v, nfc, p.parent())).collect();
        assert_eq!(pieces.len(), 2);
        assert!(pieces.iter().all(|(_, v, nfc, p)| *v != Visibility::Hidden && *nfc && *p == root));
        let layers: Vec<Vec<WarmLayer>> = pieces.iter().map(|(l, ..)| WarmLayer::for_render_layers(l.as_ref()).collect()).collect();
        assert!(layers.contains(&vec![WarmLayer::World]) && layers.contains(&vec![WarmLayer::Overlay]));
        assert_eq!(world.query::<&PointLight>().iter(&world).count(), 0);
    }
}
