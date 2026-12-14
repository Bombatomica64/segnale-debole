//! SOS Extraction: `Searching -> Uploading -> Extracting -> Complete`.
//!
//! Trigger the uplink at the Signal Tower (`E` inside the Signal Ring, or stand
//! by the mast for 1.5s). While uploading, a Demon Rush converges, a sector warden
//! drops in at 50%, progress runs at 100% inside the ring, 20% outside and 0%
//! while a Jammer Fiend stands in the ring. At 100% an orbital beam vaporizes
//! every demon and the floor is completed.
//!
//! Boss floors (Floor 5, Endless 10 / 15 / 20...) replace the warden with
//! THE CARRIER DAEMON ([`crate::boss`]), which lands the moment the uplink
//! starts: the upload holds at [`BOSS_HOLD_PROGRESS`] until it dies.

use bevy::prelude::*;
use rand::Rng;
use rand::seq::IndexedRandom;

use crate::audio::{SfxEvent, SfxQueue};
use crate::bot_input::{take_flag, BotControl};
use crate::boss::{carrier_spawn_cell, BOSS_ARRIVAL_TEXT, BOSS_HOLD_TEXT};
use crate::enemies::{spawn_enemy, spawn_pos_for, Enemy, EnemyAssets, EnemyKind, EnemyProjectile};
use crate::fx::{additive_glow, beam_glows, spawn_beam, spawn_burst, spawn_flash_light, BurstColor, FxAssets, HudFeed};
use crate::level::{Cell, CullableLight, LevelEntity, LevelGrid, TowerBeacon};
use crate::physics::has_line_of_sight;
use crate::player::{Player, PLAYER_EYE_HEIGHT};
use crate::signal::{SignalState, TOWER_RING_RADIUS};
use crate::state::{complete_floor, is_boss_floor, AppState, GameSet, PlayerModifiers, RunStats, FINAL_FLOOR};
use crate::weapons::{spawn_pickup, CombatDamage, PickupAssets, PickupKind};

pub const UPLINK_HOLD_RADIUS: f32 = 4.5;
pub const UPLINK_HOLD_SECS: f32 = 1.5;
/// Upload rate at the far end of the proximity curve. Kept as the historic
/// name for the free-roam floor (it used to be a flat out-of-ring penalty).
pub const OUTSIDE_RING_RATE: f32 = UPLINK_MIN_RATE;
/// Milestone 32: SOS OVERDRIVE rate while inside the Signal Ring.
pub const UPLINK_MAX_RATE: f32 = 1.25;
/// Milestone 32: free-roam floor rate anywhere in the bunker (>= [`UPLINK_FALLOFF_DIST`]).
pub const UPLINK_MIN_RATE: f32 = 0.45;
/// Flat distance from the tower (m) where the uplink bottoms out at [`UPLINK_MIN_RATE`].
pub const UPLINK_FALLOFF_DIST: f32 = 42.0;
/// HUD threshold: at or above this rate the player is in the Signal Ring (OVERDRIVE).
pub const UPLINK_OVERDRIVE_RATE: f32 = UPLINK_MAX_RATE - 0.005;
/// HUD threshold: at or above this rate the player is "near" the tower.
pub const UPLINK_NEAR_RATE: f32 = 0.80;
pub const EXTRACT_SECS: f32 = 1.6;
/// Floor 1 (Rust Bunker) sky; every floor uses its theme's sky (see [`sky_for_floor`]).
pub const SKY_COLOR: Color = Color::srgb(0.32, 0.04, 0.03);

/// Baseline sky (camera clear color) of a floor's sector theme.
pub fn sky_for_floor(floor: u32) -> Color {
    crate::assets_gen::FloorTheme::for_floor(floor).sky_color()
}

/// Sky during the SOS upload: pulses from the theme sky toward crimson alarm.
pub fn alarm_sky(base: Color, uploading: bool, pulse: f32) -> Color {
    if uploading { base.mix(&Color::srgb(0.6, 0.02, 0.02), pulse * 0.7) } else { base }
}

#[derive(Resource, Debug, Clone, PartialEq)]
pub enum ExtractionState {
    Searching {
        /// Seconds spent standing by the mast (auto-trigger at 1.5s).
        hold: f32,
    },
    Uploading {
        progress: f32,
        duration: f32,
        in_ring: bool,
        /// Live upload speed multiplier from [`proximity_upload_rate`]
        /// (`0.0` jammed, `UPLINK_MIN_RATE..=UPLINK_MAX_RATE` otherwise).
        rate: f32,
        jammed: bool,
        wave_timer: f32,
        baron_spawned: bool,
        /// Boss floor: upload parked at 99% while the Carrier Daemon lives.
        boss_hold: bool,
    },
    Extracting {
        timer: f32,
    },
    Complete,
}

impl Default for ExtractionState {
    fn default() -> Self {
        ExtractionState::Searching { hold: 0.0 }
    }
}

/// Seconds of uplink at 100% rate for a floor.
pub fn upload_duration(floor: u32) -> f32 {
    // Endless floors stop lengthening the uplink at Floor 10 (69 s).
    24.0 + (floor.clamp(1, 10) - 1) as f32 * 5.0
}

/// Living-demon ceiling of the Demon Rush (keeps deep Endless floors at 90-120 FPS).
pub const MAX_RUSH_CAP: usize = 18;

/// Endless Boss Rematch floors (10, 15, 20, ...): the Carrier Daemon returns.
pub fn is_endless_rematch(floor: u32) -> bool {
    floor > FINAL_FLOOR && is_boss_floor(floor)
}

/// Upload progress the SOS holds at while a Carrier Daemon lives.
pub const BOSS_HOLD_PROGRESS: f32 = 0.99;

/// Demon Rush cap while the Carrier Daemon is alive: lighter so the boss
/// fight stays readable (and high-FPS).
pub fn boss_rush_cap(floor: u32) -> usize {
    rush_cap(floor) * 2 / 3
}

/// Largest Demon Rush wave: deep Endless waves stay punchy, not a flood.
pub const MAX_RUSH_WAVE: usize = 5;

/// Demons in one Demon Rush wave (one fewer while the boss is alive).
pub fn rush_wave_size(floor: u32, boss_alive: bool) -> usize {
    let n = (2 + floor as usize / 2).min(MAX_RUSH_WAVE);
    if boss_alive { n.saturating_sub(1).max(1) } else { n }
}

/// Demon Rush roster pick from a uniform `roll` (Floor 1 is unchanged:
/// Imps and Cacodemons only). Phase Stalkers join from Floor 2, Relay
/// Snipers occasionally from Floor 3.
pub fn rush_kind(floor: u32, roll: f32) -> EnemyKind {
    if roll < 0.62 {
        if floor >= 2 && roll < 0.2 { EnemyKind::PhaseStalker } else { EnemyKind::Imp }
    } else if floor >= 3 && roll >= 0.92 {
        EnemyKind::RelaySniper
    } else {
        EnemyKind::Cacodemon
    }
}

/// Firewall Daemon armor regen runs whenever the SOS is actually advancing
/// (not jammed). Milestone 32: the uplink is free-roam, so kiting the Demon
/// Rush away from the tower no longer switches regen off; the regen is scaled
/// by [`firewall_regen_scale`] instead.
pub fn firewall_regen_active(_in_ring: bool, jammed: bool) -> bool {
    !jammed
}

/// Firewall Daemon regen multiplier for an upload `rate`: full speed from
/// 1.0x upward (near the tower), gently reduced far away, never punishing.
pub fn firewall_regen_scale(rate: f32) -> f32 {
    if rate.is_finite() { rate.clamp(0.0, 1.0) } else { 0.0 }
}

/// Milestone 32 free-roam SOS uplink: upload speed by flat distance (m) to the
/// Signal Tower. `UPLINK_MAX_RATE` inside the Signal Ring, then a smooth
/// ease-out down to the `UPLINK_MIN_RATE` free-roam floor at
/// `UPLINK_FALLOFF_DIST`; `0.0` while a Jammer Fiend jams the ring.
/// Negative distances count as inside the ring; NaN counts as far away.
pub fn proximity_upload_rate(dist: f32, jammed: bool) -> f32 {
    if jammed {
        return 0.0;
    }
    if dist.is_nan() {
        return UPLINK_MIN_RATE;
    }
    if dist <= TOWER_RING_RADIUS {
        return UPLINK_MAX_RATE;
    }
    let t = ((dist - TOWER_RING_RADIUS) / (UPLINK_FALLOFF_DIST - TOWER_RING_RADIUS)).clamp(0.0, 1.0);
    UPLINK_MAX_RATE - (UPLINK_MAX_RATE - UPLINK_MIN_RATE) * (t * (2.0 - t))
}

/// Legacy two-state upload speed (ring / anywhere else): delegates to
/// [`proximity_upload_rate`] at the ring (`UPLINK_MAX_RATE`) and at the far
/// end of the falloff (`UPLINK_MIN_RATE`). Live gameplay uses the distance.
pub fn upload_rate(in_ring: bool, jammed: bool) -> f32 {
    proximity_upload_rate(if in_ring { 0.0 } else { UPLINK_FALLOFF_DIST }, jammed)
}

/// A living Jammer Fiend inside the Signal Ring jams the uplink.
pub fn fiend_jams_uplink(fiends: &[Vec3], tower: Vec3) -> bool {
    fiends.iter().any(|f| Vec2::new(f.x - tower.x, f.z - tower.z).length() <= TOWER_RING_RADIUS)
}

/// Max living demons during the rush (FPS + fairness cap): 8 on Floor 1,
/// 14 on Floor 5 (~25% below the old `9 + 2f`).
pub fn rush_cap(floor: u32) -> usize {
    (7 + 3 * floor.max(1) as usize / 2).min(MAX_RUSH_CAP)
}

/// Seconds between Demon Rush waves: 5.0..6.5s on Floor 1, tighter deeper down.
pub fn wave_interval(floor: u32) -> std::ops::Range<f32> {
    let tighten = (floor.max(1) - 1).min(4) as f32 * 0.25;
    (5.0 - tighten)..(6.5 - tighten)
}

/// [`wave_interval`] scaled by the Overtime Uplink contract (< 1 = faster waves).
pub fn scaled_wave_interval(floor: u32, mult: f32) -> std::ops::Range<f32> {
    let r = wave_interval(floor);
    let m = mult.max(0.05);
    (r.start * m)..(r.end * m)
}

/// Jammer Fiend odds in a Demon Rush wave: `(max living fiends, roll chance)`.
/// Priority Jamming raises both.
pub fn rush_fiend_odds(priority_jamming: bool) -> (usize, f32) {
    if priority_jamming { (3, 0.45) } else { (2, 0.3) }
}

/// Seconds between X-ray beacons on a jamming Jammer Fiend.
pub const FIEND_BEACON_SECS: f32 = 1.1;

/// Walkable atrium cells (and pedestal ramps) just inside the Signal Ring perimeter (supply drops),
/// spread around the tower: ordered so consecutive picks sit far apart.
pub fn ring_supply_cells(grid: &LevelGrid) -> Vec<IVec2> {
    let tower = grid.tower_world();
    let r = ring_radius_at(0.0, tower.y);
    let mut cells: Vec<(IVec2, f32)> = (0..grid.depth)
        .flat_map(|z| (0..grid.width).map(move |x| IVec2::new(x, z)))
        // Twin pedestal ramps count too (their slope midpoint is in the ring);
        // keep supply drops off jump pads so players aren't launched away from loot.
        .filter(|&c| {
            c != grid.tower
                && !grid.jump_pads.iter().any(|p| p.cell == c)
                && matches!(grid.cell(c), Cell::AtriumFloor | Cell::Floor { height: 0.0 } | Cell::Ramp { .. })
        })
        .filter_map(|c| {
            let p = grid.cell_center(c);
            let d = Vec2::new(p.x - tower.x, p.z - tower.z);
            (d.length() > 3.5 && d.length() <= r - 0.5).then_some((c, d.y.atan2(d.x)))
        })
        .collect();
    cells.sort_by(|a, b| a.1.total_cmp(&b.1));
    // Interleave halves: angle-sorted ring -> opposite sides alternate.
    let half = cells.len().div_ceil(2);
    let (a, b) = cells.split_at(half);
    a.iter().zip(b.iter().map(Some).chain(std::iter::repeat(None))).flat_map(|(x, y)| std::iter::once(x.0).chain(y.map(|y| y.0))).collect()
}

impl ExtractionState {
    pub fn start_upload(floor: u32) -> Self {
        Self::start_upload_scaled(floor, 1.0)
    }

    /// Start the uplink with its duration scaled (Overtime Uplink contract).
    pub fn start_upload_scaled(floor: u32, duration_mult: f32) -> Self {
        ExtractionState::Uploading {
            progress: 0.0,
            duration: upload_duration(floor) * duration_mult.max(0.05),
            in_ring: true,
            rate: UPLINK_MAX_RATE,
            jammed: false,
            wave_timer: 2.5,
            baron_spawned: false,
            boss_hold: false,
        }
    }

    /// Upload progress 0..1 (`None` unless uploading).
    pub fn progress(&self) -> Option<f32> {
        match self {
            ExtractionState::Uploading { progress, .. } => Some(*progress),
            _ => None,
        }
    }

    /// Advance the uplink with the legacy two-state rate (ring / far away).
    /// Returns true on the frame it completes (now `Extracting`).
    pub fn advance_upload(&mut self, dt: f32, ring: bool, jam: bool) -> bool {
        self.advance_upload_gated(dt, ring, jam, false)
    }

    /// [`Self::advance_upload`] on a boss floor: while `boss_alive` the upload
    /// stops at [`BOSS_HOLD_PROGRESS`]; the frame the boss dies while held,
    /// extraction locks immediately.
    pub fn advance_upload_gated(&mut self, dt: f32, ring: bool, jam: bool, boss_alive: bool) -> bool {
        self.advance_upload_with_rate(dt, ring, jam, upload_rate(ring, jam), boss_alive)
    }

    /// Advance the uplink at the player's live proximity distance (m, flat to
    /// the tower): [`proximity_upload_rate`] with ring / jam / boss gating.
    pub fn advance_upload_at(&mut self, dt: f32, dist: f32, jam: bool, boss_alive: bool) -> bool {
        let ring = dist.is_finite() && dist <= TOWER_RING_RADIUS;
        self.advance_upload_with_rate(dt, ring, jam, proximity_upload_rate(dist, jam), boss_alive)
    }

    /// Core uplink step at an explicit `rate` (jammed always forces `0.0`).
    pub fn advance_upload_with_rate(&mut self, dt: f32, ring: bool, jam: bool, rate: f32, boss_alive: bool) -> bool {
        if let ExtractionState::Uploading { progress, duration, in_ring, jammed, boss_hold, rate: live, .. } = self {
            *in_ring = ring;
            *jammed = jam;
            let r = if jam || !rate.is_finite() { 0.0 } else { rate.clamp(0.0, UPLINK_MAX_RATE) };
            *live = r;
            *progress = (*progress + dt.max(0.0) / *duration * r).min(1.0);
            if boss_alive {
                *progress = progress.min(BOSS_HOLD_PROGRESS);
                *boss_hold = *progress >= BOSS_HOLD_PROGRESS;
            } else {
                if *boss_hold && !jam {
                    *progress = 1.0;
                }
                *boss_hold = false;
            }
            if *progress >= 1.0 {
                *self = ExtractionState::Extracting { timer: EXTRACT_SECS };
                return true;
            }
        }
        false
    }
}

/// Pulsing floor ring marking `TOWER_RING_RADIUS`.
#[derive(Component)]
pub struct SignalRingFx {
    pub material: Handle<StandardMaterial>,
}

/// The one shared (startup-allocated) material of every Signal Ring,
/// re-tinted once per frame by [`alarm_atmosphere`].
#[derive(Resource, Clone)]
pub struct SignalRingMaterial(pub Handle<StandardMaterial>);

fn create_ring_material(mut commands: Commands, fx: Res<FxAssets>, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(SignalRingMaterial(materials.add(additive_glow(Color::srgb(0.2, 1.0, 0.85), 0.7))));
    // Every beam the SOS spawns: palettes built up front.
    let mut glows = Vec::new();
    for c in [SUPPLY_BEAM, FIEND_BEAM_GREEN, FIEND_BEAM_RED, EXTRACT_BEAM_OUTER, EXTRACT_BEAM_CORE] {
        glows.extend(beam_glows(c));
    }
    fx.prewarm_fades(&mut materials, &glows);
}

const SUPPLY_BEAM: Color = Color::srgb(0.3, 1.0, 0.5);
const FIEND_BEAM_GREEN: Color = Color::srgb(0.35, 1.0, 0.25);
const FIEND_BEAM_RED: Color = Color::srgb(1.0, 0.12, 0.2);
const EXTRACT_BEAM_OUTER: Color = Color::srgb(0.4, 1.0, 1.0);
const EXTRACT_BEAM_CORE: Color = Color::srgb(0.9, 1.0, 1.0);

#[derive(Component)]
pub struct AlarmLight {
    pub phase: f32,
}

/// Cells the Demon Rush may spawn from (computed at uplink start).
#[derive(Resource, Debug, Default, Clone)]
pub struct RushSpawns(pub Vec<IVec2>);

/// Horizontal radius of the (spherical) signal ring at a floor height.
pub fn ring_radius_at(floor_y: f32, tower_floor_y: f32) -> f32 {
    let dy = (floor_y + PLAYER_EYE_HEIGHT) - (tower_floor_y + 1.5);
    (TOWER_RING_RADIUS * TOWER_RING_RADIUS - dy * dy).max(1.0).sqrt()
}

fn reset_extraction(
    mut commands: Commands,
    grid: Res<LevelGrid>,
    mut state: ResMut<ExtractionState>,
    mut rush: ResMut<RushSpawns>,
    mut clear: ResMut<ClearColor>,
    mut meshes: ResMut<Assets<Mesh>>,
    ring_mat: Res<SignalRingMaterial>,
) {
    *state = ExtractionState::default();
    rush.0.clear();
    clear.0 = sky_for_floor(grid.floor);
    let tower = grid.tower_world();
    commands.spawn((
        LevelEntity,
        SignalRingFx { material: ring_mat.0.clone() },
        Mesh3d(meshes.add(ground_ring(&grid))),
        MeshMaterial3d(ring_mat.0.clone()),
        Transform::from_translation(tower.with_y(0.0)),
    ));
}

/// Follow the intersection of the spherical signal boundary and the ground,
/// including the two approach ramps. No duplicate floating hoop at eye height.
fn ground_ring(g: &LevelGrid) -> Mesh {
    let tower = g.tower_world();
    let mut batch = crate::mesh_batch::MeshBatch::new();
    let segment = Mesh::from(Cuboid::default());
    for k in 0..144 {
        let angle = k as f32 * std::f32::consts::TAU / 144.0;
        let dir = Vec3::new(angle.sin(), 0.0, angle.cos());
        let mut r = ring_radius_at(0.0, tower.y);
        let mut y = 0.0;
        for _ in 0..4 {
            let at = tower + dir * r;
            y = crate::physics::sample_floor_height(g, at.x, at.z).unwrap_or(0.0);
            r = ring_radius_at(y, tower.y);
        }
        let tick = k % 6 == 0;
        let width = if tick { 0.32 } else { 0.095 };
        let at = dir * (r - width * 0.5) + Vec3::Y * (y + 0.044);
        let tf = Transform::from_translation(at)
            .with_rotation(Quat::from_rotation_y(angle))
            .with_scale(Vec3::new(if tick { 0.14 } else { 0.34 }, 0.035, width));
        batch.append(&segment, &tf);
    }
    batch.build().expect("signal boundary")
}

/// Drop a glowing supply pickup on the next ring-perimeter cell.
#[allow(clippy::too_many_arguments)]
fn drop_supply(
    commands: &mut Commands,
    grid: &LevelGrid,
    cells: &[IVec2],
    pickups: Option<&PickupAssets>,
    fx: &FxAssets,
    materials: &mut Assets<StandardMaterial>,
    kind: PickupKind,
    idx: &mut usize,
) {
    let Some(a) = pickups.filter(|_| !cells.is_empty()) else { return };
    let c = cells[*idx % cells.len()];
    *idx += 1;
    let pos = grid.cell_center(c);
    spawn_pickup(commands, a, kind, pos, true);
    spawn_beam(commands, fx, materials, pos, 6.0, 0.35, 1.6, SUPPLY_BEAM, false);
}

fn rush_cells(grid: &LevelGrid) -> Vec<IVec2> {
    let d = grid.walk_distances(grid.tower);
    (0..grid.depth)
        .flat_map(|z| (0..grid.width).map(move |x| IVec2::new(x, z)))
        .filter(|&c| matches!(grid.cell(c), Cell::Floor { .. } | Cell::AtriumFloor))
        .filter(|&c| d[(c.y * grid.width + c.x) as usize].is_some_and(|v| (4..=12).contains(&v)))
        .collect()
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_extraction(
    mut commands: Commands,
    time: Res<Time>,
    (keys, pad): (Res<ButtonInput<KeyCode>>, Option<Res<crate::gamepad::GamepadInput>>),
    grid: Res<LevelGrid>,
    signal: Res<SignalState>,
    mods: Res<PlayerModifiers>,
    (mut run, mut next): (ResMut<RunStats>, ResMut<NextState<AppState>>),
    mut state: ResMut<ExtractionState>,
    mut rush: ResMut<RushSpawns>,
    (ea, fx): (Res<EnemyAssets>, Res<FxAssets>),
    mut materials: ResMut<Assets<StandardMaterial>>,
    (mut sfx, mut feed): (ResMut<SfxQueue>, ResMut<HudFeed>),
    mut players: Query<(&Transform, &mut Player)>,
    mut enemies: Query<(&mut Enemy, &GlobalTransform)>,
    projectiles: Query<Entity, With<EnemyProjectile>>,
    (mut bot, pickups, mut beacon_timer, mut supply_idx, mut second_wind, mut supply_cells, mut fiends): (
        Option<ResMut<BotControl>>,
        Option<Res<PickupAssets>>,
        Local<f32>,
        Local<usize>,
        Local<bool>,
        Local<Option<Vec<IVec2>>>,
        Local<Vec<Vec3>>,
    ),
) {
    // Ring supply cells are a pure function of the current LevelGrid: refresh
    // before any early return so a grid replacement is never missed while no
    // player is spawned.
    if grid.is_changed() || supply_cells.is_none() {
        *supply_cells = Some(ring_supply_cells(&grid));
    }
    let dt = time.delta_secs();
    let Ok((ptf, mut player)) = players.single_mut() else { return };
    let pickups = pickups.as_deref();
    let tower = grid.tower_world();
    let ppos = ptf.translation;
    let mut rng = rand::rng();
    let ring_cells = supply_cells.as_deref().unwrap_or(&[]);

    match &mut *state {
        ExtractionState::Searching { hold } => {
            let flat = Vec2::new(ppos.x - tower.x, ppos.z - tower.z).length();
            let by_mast = flat <= UPLINK_HOLD_RADIUS && (ppos.y - tower.y).abs() < 2.0;
            *hold = if by_mast { *hold + dt } else { 0.0 };
            let pressed = (keys.just_pressed(KeyCode::KeyE) || pad.as_ref().is_some_and(|g| g.interact) || take_flag(&mut bot, |b| &mut b.interact)) && signal.near_tower;
            if pressed || *hold >= UPLINK_HOLD_SECS {
                *state = ExtractionState::start_upload_scaled(run.floor, mods.upload_duration_mult);
                rush.0 = rush_cells(&grid);
                // Boss floor: THE CARRIER DAEMON lands in the Signal Atrium
                // right away (it replaces the mid-upload Hell Baron).
                if is_boss_floor(run.floor) {
                    if let ExtractionState::Uploading { baron_spawned, .. } = &mut *state {
                        *baron_spawned = true;
                    }
                    if let Some(c) = carrier_spawn_cell(&grid, ppos) {
                        let pos = spawn_pos_for(EnemyKind::CarrierDaemon, &grid, c);
                        spawn_enemy(&mut commands, &ea, &mut materials, EnemyKind::CarrierDaemon, pos, run.floor, true);
                        spawn_burst(&mut commands, &fx, pos + Vec3::Y * 2.2, BurstColor::Gold, 40, 10.0, 0.3);
                        spawn_burst(&mut commands, &fx, pos + Vec3::Y * 1.2, BurstColor::Gore, 28, 8.0, 0.24);
                        spawn_flash_light(&mut commands, pos + Vec3::Y * 3.0, Color::srgb(1.0, 0.45, 0.25), 8_000_000.0, 36.0, 0.9);
                        sfx.play_at(SfxEvent::BaronAlert, pos + Vec3::Y * 2.2);
                        feed.alert(BOSS_ARRIVAL_TEXT, Color::srgb(1.0, 0.45, 0.2), 4.0);
                    }
                }
                // Priority Jamming: a Jammer Fiend crashes the uplink immediately.
                if mods.priority_jamming {
                    let far: Vec<IVec2> = rush.0.iter().copied().filter(|c| grid.cell_center(*c).distance(ppos) > 11.0).collect();
                    let pool = if far.is_empty() { &rush.0 } else { &far };
                    if let Some(&c) = pool.choose(&mut rng) {
                        let pos = spawn_pos_for(EnemyKind::JammerFiend, &grid, c);
                        spawn_enemy(&mut commands, &ea, &mut materials, EnemyKind::JammerFiend, pos, run.floor, true);
                        spawn_burst(&mut commands, &fx, pos + Vec3::Y, BurstColor::Green, 12, 5.0, 0.15);
                        feed.toast("PRIORITY JAMMING: JAMMER FIEND INBOUND", Color::srgb(0.4, 1.0, 0.25));
                    }
                }
                sfx.play(SfxEvent::UplinkStart);
                if !is_boss_floor(run.floor) {
                    feed.alert("SOS UPLINK ONLINE - ROAM FREE, CLOSER = FASTER", Color::srgb(0.3, 1.0, 0.85), 3.0);
                }
                // Tactical supply drops on the ring perimeter: kiting the tower pays.
                *supply_idx = 0;
                *second_wind = false;
                *beacon_timer = 0.0;
                drop_supply(&mut commands, &grid, ring_cells, pickups, &fx, &mut materials, PickupKind::Health, &mut supply_idx);
                drop_supply(&mut commands, &grid, ring_cells, pickups, &fx, &mut materials, if run.floor <= 1 { PickupKind::Armor } else { PickupKind::Shells }, &mut supply_idx);
                for (mut e, _) in &mut enemies {
                    e.alerted = true;
                }
                // Alarm beacons around the atrium.
                if let Some(atrium) = grid.rooms.first() {
                    let lo = atrium.min;
                    let hi = atrium.min + atrium.size - IVec2::ONE;
                    for (i, c) in [lo, IVec2::new(hi.x, lo.y), hi, IVec2::new(lo.x, hi.y)].into_iter().enumerate() {
                        let p = grid.cell_center(c) + Vec3::Y * 4.5;
                        commands.spawn((
                            LevelEntity,
                            AlarmLight { phase: i as f32 * 1.3 },
                            CullableLight::for_range(22.0),
                            PointLight { color: Color::srgb(1.0, 0.1, 0.05), intensity: 0.0, range: 22.0, shadow_maps_enabled: false, ..default() },
                            Transform::from_translation(p),
                        ));
                    }
                }
            }
        }
        ExtractionState::Uploading { in_ring, wave_timer, baron_spawned, progress, jammed, boss_hold, .. } => {
            let was_jammed = *jammed;
            let was_held = *boss_hold;
            let boss_alive = enemies.iter().any(|(e, _)| e.kind == EnemyKind::CarrierDaemon && e.is_alive());
            let ring = signal.near_tower;
            fiends.clear();
            fiends.extend(enemies.iter().filter(|(e, _)| e.kind == EnemyKind::JammerFiend && e.is_alive()).map(|(_, g)| g.translation()));
            let jam = fiend_jams_uplink(&fiends, tower);
            if jam && !was_jammed {
                feed.alert("UPLINK JAMMED - KILL THE JAMMER FIEND!", Color::srgb(1.0, 0.2, 0.15), 2.5);
                sfx.play(SfxEvent::Denied);
                *beacon_timer = 0.0;
            }
            if jam {
                *beacon_timer -= dt;
                if *beacon_timer <= 0.0 {
                    *beacon_timer = FIEND_BEACON_SECS;
                    for f in fiends.iter().filter(|f| Vec2::new(f.x - tower.x, f.z - tower.z).length() <= TOWER_RING_RADIUS) {
                        let base = f.with_y(f.y.min(tower.y.max(0.0)));
                        spawn_beam(&mut commands, &fx, &mut materials, base, 40.0, 0.6, FIEND_BEACON_SECS + 0.15, FIEND_BEAM_GREEN, true);
                        spawn_beam(&mut commands, &fx, &mut materials, base, 40.0, 0.25, FIEND_BEACON_SECS + 0.15, FIEND_BEAM_RED, true);
                    }
                }
            }
            // Milestone 32 free-roam uplink: speed scales with flat distance to
            // the tower (the ring itself is OVERDRIVE).
            let flat = Vec2::new(ppos.x - tower.x, ppos.z - tower.z).length();
            let dist = if ring { flat.min(TOWER_RING_RADIUS) } else { flat.max(TOWER_RING_RADIUS + 1e-3) };
            let rate = proximity_upload_rate(dist, jam);
            // Firewall Daemon: while the SOS actually advances (not jammed, not
            // stalled at 99% waiting on a spared boss), gently scaled by speed.
            if firewall_regen_active(ring, jam) && !*boss_hold && mods.armor_regen_while_uploading > 0.0 {
                player.armor = (player.armor + mods.armor_regen_while_uploading * firewall_regen_scale(rate) * dt).min(player.max_armor);
            }
            let _ = in_ring;
            // Demon Rush waves.
            *wave_timer -= dt;
            let alive = enemies.iter().filter(|(e, _)| e.is_alive()).count();
            let want_baron = *progress >= 0.5 && !*baron_spawned;
            if want_baron {
                *baron_spawned = true;
            }
            let spawn_wave = *wave_timer <= 0.0;
            if spawn_wave {
                *wave_timer = rng.random_range(scaled_wave_interval(run.floor, mods.wave_interval_mult));
            }
            let floor = run.floor;
            let p_eye = ppos + Vec3::Y * PLAYER_EYE_HEIGHT;
            let pick_cell = |rng: &mut rand::rngs::ThreadRng| -> Option<IVec2> {
                // Prefer cells away from the player and out of view.
                for _ in 0..12 {
                    let c = *rush.0.choose(rng)?;
                    let p = grid.cell_center(c);
                    if p.distance(ppos) > 11.0 && !has_line_of_sight(&grid, p + Vec3::Y * 1.5, p_eye) {
                        return Some(c);
                    }
                }
                rush.0.choose(rng).copied()
            };
            let cap = if boss_alive { boss_rush_cap(floor) } else { rush_cap(floor) };
            if spawn_wave && alive < cap {
                let living_fiends = fiends.len();
                let (fiend_cap, fiend_chance) = rush_fiend_odds(mods.priority_jamming);
                let n = rush_wave_size(floor, boss_alive).min(cap - alive);
                for i in 0..n {
                    let roll: f32 = rng.random();
                    let kind = if i == 0 && living_fiends < fiend_cap && roll < fiend_chance {
                        EnemyKind::JammerFiend
                    } else {
                        rush_kind(floor, roll)
                    };
                    if let Some(c) = pick_cell(&mut rng) {
                        let pos = spawn_pos_for(kind, &grid, c);
                        spawn_enemy(&mut commands, &ea, &mut materials, kind, pos, floor, true);
                        spawn_burst(&mut commands, &fx, pos + Vec3::Y, BurstColor::Fire, 8, 4.0, 0.15);
                    }
                }
            }
            // Floor 1 second wind: medkit + armor on the ring edge for the final push.
            if run.floor <= 1 && *progress >= 0.75 && !*second_wind {
                *second_wind = true;
                drop_supply(&mut commands, &grid, ring_cells, pickups, &fx, &mut materials, PickupKind::Health, &mut supply_idx);
                drop_supply(&mut commands, &grid, ring_cells, pickups, &fx, &mut materials, PickupKind::Armor, &mut supply_idx);
                feed.toast("SUPPLY DROP ON THE RING", Color::srgb(0.3, 1.0, 0.5));
            }
            if want_baron && let Some(role) = crate::wardens::Warden::for_floor(floor)
                && let Some(c) = carrier_spawn_cell(&grid, ppos).or_else(|| pick_cell(&mut rng)) {
                let pos = spawn_pos_for(role.kind(), &grid, c);
                role.spawn(&mut commands, &ea, pos, floor);
                spawn_burst(&mut commands, &fx, pos + Vec3::Y * 1.5, BurstColor::Gold, 24, 6.0, 0.2);
                sfx.play_at(SfxEvent::BaronAlert, pos + Vec3::Y * 1.5);
                feed.alert(role.warning(), Color::srgb(1.0, 0.55, 0.1), 3.5);
                // Emergency medkit on the ring edge.
                drop_supply(&mut commands, &grid, ring_cells, pickups, &fx, &mut materials, PickupKind::Health, &mut supply_idx);
            }
            let advanced = state.advance_upload_with_rate(dt, ring, jam, rate, boss_alive);
            if let ExtractionState::Uploading { boss_hold: true, .. } = *state
                && !was_held
            {
                feed.alert(BOSS_HOLD_TEXT, Color::srgb(1.0, 0.35, 0.2), 3.0);
                sfx.play(SfxEvent::Denied);
            }
            if advanced {
                // Orbital extraction: beam + vaporize.
                sfx.play(SfxEvent::Extract);
                feed.alert("ORBITAL EXTRACTION LOCKED", Color::srgb(0.3, 1.0, 1.0), 2.0);
                spawn_beam(&mut commands, &fx, &mut materials, tower, 90.0, 2.8, EXTRACT_SECS + 0.6, EXTRACT_BEAM_OUTER, false);
                spawn_beam(&mut commands, &fx, &mut materials, tower, 90.0, 1.0, EXTRACT_SECS + 0.6, EXTRACT_BEAM_CORE, false);
                spawn_flash_light(&mut commands, tower + Vec3::Y * 3.0, Color::srgb(0.4, 1.0, 1.0), 40_000_000.0, 60.0, EXTRACT_SECS);
                player.invuln_timer = player.invuln_timer.max(EXTRACT_SECS + 1.0);
                for (mut e, _) in &mut enemies {
                    if e.is_alive() {
                        e.hp = 0.0;
                        e.vaporized = true;
                    }
                }
                for p in &projectiles {
                    commands.entity(p).try_despawn();
                }
            }
        }
        ExtractionState::Extracting { timer } => {
            *timer -= dt;
            if *timer <= 0.0 {
                *state = ExtractionState::Complete;
                run.sos_completed += 1;
                complete_floor(&mut run, &mut next);
            }
        }
        ExtractionState::Complete => {}
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn alarm_atmosphere(
    time: Res<Time>,
    state: Res<ExtractionState>,
    grid: Option<Res<LevelGrid>>,
    mut clear: ResMut<ClearColor>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    ring_mat: Option<Res<SignalRingMaterial>>,
    rings: Query<(), With<SignalRingFx>>,
    crater: Option<Res<crate::crater::Crater>>,
    mut beacons: Query<&mut PointLight, (With<TowerBeacon>, Without<AlarmLight>)>,
    mut alarms: Query<(&AlarmLight, &mut CullableLight), Without<TowerBeacon>>,
) {
    let t = time.elapsed_secs();
    let uploading = matches!(*state, ExtractionState::Uploading { .. });
    let jammed = matches!(*state, ExtractionState::Uploading { jammed: true, .. });
    let pulse = 0.5 + 0.5 * (t * 6.0).sin();
    let floor = grid.map_or(1, |g| g.floor);
    let sky = alarm_sky(sky_for_floor(floor), uploading, pulse);
    if clear.0 != sky {
        clear.0 = sky;
    }
    for mut l in &mut beacons {
        if uploading {
            l.color = if (t * 2.0) as i32 % 2 == 0 { Color::srgb(1.0, 0.1, 0.05) } else { Color::srgb(1.0, 0.6, 0.1) };
            l.intensity = 3_000_000.0 + 4_000_000.0 * pulse;
        } else {
            l.color = Color::srgb(0.3, 1.0, 0.75);
        }
    }
    for (a, mut cull) in &mut alarms {
        let k = (0.5 + 0.5 * (t * 7.0 + a.phase).sin()).powi(2);
        cull.set_intensity(if uploading { 2_500_000.0 * k } else { 0.0 });
    }
    if let Some(crater) = crater {
        crater.tint(&mut materials, floor, if uploading { pulse } else { 0.0 });
    }
    if !rings.is_empty()
        && let Some(ring_mat) = ring_mat
        && let Some(mut m) = materials.get_mut(&ring_mat.0)
    {
        let c = match *state {
            _ if jammed => LinearRgba::rgb(4.0, 0.2, 0.2),
            ExtractionState::Uploading { in_ring: false, .. } => LinearRgba::rgb(4.0, 2.4, 0.2),
            ExtractionState::Uploading { .. } => LinearRgba::rgb(0.4, 5.0, 4.0),
            _ => LinearRgba::rgb(0.3, 2.5, 2.0),
        };
        m.emissive = c * (0.6 + 0.6 * pulse);
    }
}

pub struct ExtractionPlugin;

impl Plugin for ExtractionPlugin {
    fn build(&self, app: &mut App) {
        crate::wardens::install(app);
        app.init_resource::<ExtractionState>()
            .init_resource::<crate::circuit::Circuit>()
            .add_systems(Update, crate::circuit::setup.run_if(resource_exists_and_changed::<LevelGrid>).in_set(GameSet::World))
            .add_systems(Update, crate::circuit::update.in_set(GameSet::World).after(crate::circuit::setup).run_if(resource_exists::<LevelGrid>).run_if(crate::trials::not_time_trial))
            .add_systems(Startup, (create_ring_material, crate::circuit::bake))
            .init_resource::<RushSpawns>()
            .add_systems(Update, reset_extraction.run_if(resource_exists_and_changed::<LevelGrid>).in_set(GameSet::World))
            .add_systems(
                Update,
                (update_extraction, alarm_atmosphere)
                    .chain()
                    .in_set(GameSet::Combat)
                    .after(CombatDamage)
                    .run_if(resource_exists::<LevelGrid>)
                    .run_if(crate::trials::not_time_trial),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_rates() {
        assert_eq!(upload_duration(1), 24.0);
        assert_eq!(upload_duration(5), 44.0);
        assert_eq!(upload_rate(true, false), UPLINK_MAX_RATE);
        assert_eq!(upload_rate(false, false), UPLINK_MIN_RATE);
        assert_eq!(OUTSIDE_RING_RATE, UPLINK_MIN_RATE);
        assert_eq!(upload_rate(true, true), 0.0);
        assert_eq!(upload_rate(false, true), 0.0);
    }

    #[test]
    fn overtime_uplink_and_priority_jamming_scale_the_sos() {
        let s = ExtractionState::start_upload_scaled(1, 1.35);
        assert!(matches!(s, ExtractionState::Uploading { duration, .. } if (duration - 32.4).abs() < 1e-4));
        assert_eq!(ExtractionState::start_upload_scaled(3, 1.0), ExtractionState::start_upload(3));
        let fast = scaled_wave_interval(1, 0.8);
        assert!((fast.start - 4.0).abs() < 1e-5 && (fast.end - 5.2).abs() < 1e-5);
        assert_eq!(scaled_wave_interval(2, 1.0), wave_interval(2));
        assert_eq!(rush_fiend_odds(false), (2, 0.3));
        assert_eq!(rush_fiend_odds(true), (3, 0.45));
        // Overtime: the same in-ring time covers less of the uplink.
        let mut a = ExtractionState::start_upload(1);
        let mut b = ExtractionState::start_upload_scaled(1, 1.35);
        a.advance_upload(12.0, true, false);
        b.advance_upload(12.0, true, false);
        assert!(b.progress().unwrap() < a.progress().unwrap());
    }

    #[test]
    fn firewall_regen_runs_while_the_sos_advances_anywhere() {
        assert!(firewall_regen_active(true, false));
        assert!(!firewall_regen_active(true, true), "a living Jammer Fiend is not an armor farm");
        assert!(firewall_regen_active(false, false), "kiting away from the tower keeps the regen");
        assert!(!firewall_regen_active(false, true));
        // Gently scaled by speed: full at 1.0x and above, never zero while uploading.
        assert_eq!(firewall_regen_scale(UPLINK_MAX_RATE), 1.0);
        assert_eq!(firewall_regen_scale(1.0), 1.0);
        assert_eq!(firewall_regen_scale(UPLINK_MIN_RATE), UPLINK_MIN_RATE);
        assert_eq!(firewall_regen_scale(f32::NAN), 0.0);
        assert_eq!(firewall_regen_scale(-1.0), 0.0);
    }

    #[test]
    fn proximity_rate_is_overdrive_in_ring_and_eases_out_to_the_free_roam_floor() {
        assert_eq!(proximity_upload_rate(0.0, false), 1.25);
        assert_eq!(proximity_upload_rate(TOWER_RING_RADIUS, false), 1.25);
        assert_eq!(proximity_upload_rate(-5.0, false), UPLINK_MAX_RATE, "negative distance counts as in ring");
        assert_eq!(proximity_upload_rate(UPLINK_FALLOFF_DIST, false), 0.45);
        assert_eq!(proximity_upload_rate(500.0, false), 0.45);
        assert_eq!(proximity_upload_rate(f32::INFINITY, false), 0.45);
        assert_eq!(proximity_upload_rate(f32::NAN, false), UPLINK_MIN_RATE, "NaN never stalls or speeds the uplink");
        for d in [f32::NAN, -3.0, 0.0, 9.0, 20.0, 42.0, 1e9] {
            assert_eq!(proximity_upload_rate(d, true), 0.0, "jammed at {d}");
        }
        // Reference points of the curve (outer atrium, adjacent halls, mid, far).
        for (d, want) in [(14.0f32, 1.03f32), (20.0, 0.81), (28.0, 0.60)] {
            let r = proximity_upload_rate(d, false);
            assert!((r - want).abs() < 0.02, "{d} m -> {r} (want ~{want})");
        }
        // Smooth + monotonic: never increases with distance, no jumps.
        let mut prev = proximity_upload_rate(0.0, false);
        for k in 1..=600 {
            let d = k as f32 * 0.1;
            let r = proximity_upload_rate(d, false);
            assert!(r <= prev + 1e-6, "monotonic at {d} m");
            assert!(prev - r < 0.01, "smooth at {d} m");
            assert!((UPLINK_MIN_RATE..=UPLINK_MAX_RATE).contains(&r));
            prev = r;
        }
    }

    #[test]
    fn free_roam_upload_completes_outside_the_ring_and_faster_when_close() {
        let dur = upload_duration(1);
        let finish_secs = |dist: f32| {
            let mut s = ExtractionState::start_upload(1);
            let mut t = 0.0;
            while !s.advance_upload_at(0.1, dist, false, false) {
                t += 0.1;
                assert!(t < 1000.0, "upload stalls at {dist} m");
                if let ExtractionState::Uploading { rate, in_ring, .. } = s {
                    assert!((rate - proximity_upload_rate(dist, false)).abs() < 1e-6);
                    assert_eq!(in_ring, dist <= TOWER_RING_RADIUS);
                }
            }
            t
        };
        let (ring, near, far) = (finish_secs(4.0), finish_secs(20.0), finish_secs(60.0));
        assert!(ring < near && near < far, "closer = faster: {ring} < {near} < {far}");
        assert!((ring - dur / UPLINK_MAX_RATE).abs() < 0.3, "{ring}");
        assert!((far - dur / UPLINK_MIN_RATE).abs() < 0.3, "roaming the far side still extracts: {far}");
        // Jammed anywhere: frozen, rate reads 0.
        let mut s = ExtractionState::start_upload(1);
        assert!(!s.advance_upload_at(30.0, 30.0, true, false));
        assert_eq!(s.progress(), Some(0.0));
        assert!(matches!(s, ExtractionState::Uploading { rate: 0.0, jammed: true, .. }));
        // Bogus rates are sanitized.
        let mut s = ExtractionState::start_upload(1);
        s.advance_upload_with_rate(1.0, false, false, f32::NAN, false);
        s.advance_upload_with_rate(1.0, false, false, 50.0, false);
        assert!((s.progress().unwrap() - UPLINK_MAX_RATE / dur).abs() < 1e-5);
    }

    #[test]
    fn upload_progresses_to_extraction() {
        let mut s = ExtractionState::start_upload(1);
        assert_eq!(s.progress(), Some(0.0));
        // 40% of the duration inside the ring = 50% (OVERDRIVE 1.25x).
        assert!(!s.advance_upload(upload_duration(1) * 0.4, true, false));
        assert!((s.progress().unwrap() - 0.5).abs() < 1e-5);
        // Jammed: no progress.
        assert!(!s.advance_upload(10.0, true, true));
        assert!((s.progress().unwrap() - 0.5).abs() < 1e-5);
        assert!(matches!(s, ExtractionState::Uploading { jammed: true, .. }));
        // Far outside the ring: the 0.45x free-roam floor.
        s.advance_upload(10.0, false, false);
        assert!((s.progress().unwrap() - (0.5 + 4.5 / upload_duration(1))).abs() < 1e-5);
        assert!(matches!(s, ExtractionState::Uploading { in_ring: false, .. }));
        // Finish.
        assert!(s.advance_upload(100.0, true, false));
        assert_eq!(s, ExtractionState::Extracting { timer: EXTRACT_SECS });
        assert_eq!(s.progress(), None);
        assert!(!s.advance_upload(1.0, true, false));
    }

    #[test]
    fn fiend_in_ring_jams() {
        let tower = Vec3::new(50.0, 2.4, 50.0);
        assert!(fiend_jams_uplink(&[Vec3::new(55.0, 0.0, 50.0)], tower));
        assert!(!fiend_jams_uplink(&[Vec3::new(70.0, 0.0, 50.0)], tower));
        assert!(!fiend_jams_uplink(&[], tower));
    }

    #[test]
    fn ring_radius_shrinks_off_level() {
        let on = ring_radius_at(2.4, 2.4);
        let below = ring_radius_at(0.0, 2.4);
        assert!(on <= TOWER_RING_RADIUS && on > 8.0);
        assert!(below < on);
    }

    #[test]
    fn rush_cells_exist_around_tower() {
        let g = crate::level::generate_level(1, 5);
        let cells = rush_cells(&g);
        assert!(cells.len() > 10);
        assert!(rush_cap(5) > rush_cap(1));
        assert_eq!((1..=5).map(rush_cap).collect::<Vec<_>>(), vec![8, 10, 11, 13, 14]);
        assert!(rush_cap(30) <= MAX_RUSH_CAP && rush_cap(500) == MAX_RUSH_CAP);
        assert_eq!(upload_duration(5), 44.0);
        assert_eq!(upload_duration(40), upload_duration(10));
        assert!(!is_endless_rematch(5) && !is_endless_rematch(9) && is_endless_rematch(10) && is_endless_rematch(15));
    }

    #[test]
    fn rush_is_thinner_and_endless_waves_stay_bounded() {
        for f in 1..=5u32 {
            let old = 9 + 2 * f as usize;
            let cut = 1.0 - rush_cap(f) as f32 / old as f32;
            assert!((0.2..=0.3).contains(&cut), "floor {f}: {cut}");
        }
        assert_eq!(rush_cap(8), MAX_RUSH_CAP);
        assert_eq!(MAX_RUSH_CAP, 18);
        assert_eq!(rush_wave_size(1, false), 2);
        assert_eq!(rush_wave_size(5, false), 4);
        for f in 1..=200u32 {
            assert!(rush_wave_size(f, false) <= MAX_RUSH_WAVE && rush_wave_size(f, true) < MAX_RUSH_WAVE);
            assert!(rush_wave_size(f, false) <= rush_cap(f));
        }
        // Endless F10 waves: worst-case HP per wave stays well under the old
        // 250-400 HP/s floods (5 Cacodemons at the softened HP curve).
        let wave_hp = rush_wave_size(10, false) as f32 * EnemyKind::Cacodemon.stats(10).hp;
        assert!(wave_hp <= 1000.0, "{wave_hp}");
    }

    #[test]
    fn boss_holds_upload_at_99_until_killed_then_locks_immediately() {
        let mut s = ExtractionState::start_upload(5);
        // The boss alive: upload parks at 99% (never Extracting).
        for _ in 0..200 {
            assert!(!s.advance_upload_gated(1.0, true, false, true));
        }
        assert_eq!(s.progress(), Some(BOSS_HOLD_PROGRESS));
        assert!(matches!(s, ExtractionState::Uploading { boss_hold: true, .. }));
        // Jammed while held: still held; even if the boss dies while jammed,
        // the Jammer Fiend must still be cleared before extraction locks.
        assert!(!s.advance_upload_gated(1.0, true, true, true));
        assert!(!s.advance_upload_gated(0.0, false, true, false));
        assert!(matches!(s, ExtractionState::Uploading { jammed: true, .. }));
        // Unjammed boss death while held: extraction locks on that very frame (even outside ring).
        let mut s = ExtractionState::start_upload(5);
        for _ in 0..200 {
            assert!(!s.advance_upload_gated(1.0, true, false, true));
        }
        assert!(s.advance_upload_gated(0.0, false, false, false));
        assert_eq!(s, ExtractionState::Extracting { timer: EXTRACT_SECS });
        // Boss killed early (before 99%): the upload simply finishes normally.
        let mut s = ExtractionState::start_upload(5);
        assert!(!s.advance_upload_gated(10.0, true, false, true));
        assert!(!s.advance_upload_gated(1.0, true, false, false));
        assert!(matches!(s, ExtractionState::Uploading { boss_hold: false, .. }));
        assert!(s.progress().unwrap() < 0.99);
        assert!(s.advance_upload_gated(100.0, true, false, false));
    }

    #[test]
    fn rush_is_lighter_during_the_boss_and_rosters_scale_by_floor() {
        for floor in [5u32, 10, 15] {
            assert!(boss_rush_cap(floor) < rush_cap(floor));
            assert!(rush_wave_size(floor, true) < rush_wave_size(floor, false));
            assert!(rush_wave_size(floor, true) >= 1);
        }
        // Floor 1: Imps / Cacodemons only, exactly as before.
        for k in 0..100 {
            let roll = k as f32 / 100.0;
            let kind = rush_kind(1, roll);
            assert_eq!(kind, if roll < 0.62 { EnemyKind::Imp } else { EnemyKind::Cacodemon });
            assert_ne!(rush_kind(2, roll), EnemyKind::RelaySniper, "snipers join SOS waves from Floor 3");
        }
        assert_eq!(rush_kind(2, 0.1), EnemyKind::PhaseStalker);
        assert_eq!(rush_kind(3, 0.95), EnemyKind::RelaySniper);
    }

    #[test]
    fn floor1_wave_cadence_is_gentler() {
        assert_eq!(wave_interval(1), 5.0..6.5);
        let deep = wave_interval(5);
        assert!(deep.start < 5.0 && deep.end < 6.5 && deep.start < deep.end);
    }

    #[test]
    fn supply_cells_ring_the_tower() {
        for floor in 1..=5 {
            let g = crate::level::generate_level(floor, 11 + floor as u64);
            let cells = ring_supply_cells(&g);
            assert!(cells.len() >= 3, "floor {floor}: {} supply cells", cells.len());
            let t = g.tower_world();
            for c in &cells {
                let p = g.cell_center(*c);
                assert!(Vec2::new(p.x - t.x, p.z - t.z).length() <= TOWER_RING_RADIUS && g.is_reachable(g.spawn, *c));
            }
            // First two drops on different sides of the tower.
            let (a, b) = (g.cell_center(cells[0]) - t, g.cell_center(cells[1]) - t);
            assert!(a.with_y(0.0).normalize().dot(b.with_y(0.0).normalize()) < 0.2);
        }
    }

    #[test]
    fn sky_follows_floor_theme_and_alarm_pulses_from_it() {
        assert_eq!(sky_for_floor(1), SKY_COLOR);
        for floor in 1..=5 {
            let base = sky_for_floor(floor);
            assert_eq!(alarm_sky(base, false, 1.0), base);
            let pulsed = alarm_sky(base, true, 1.0).to_srgba();
            let b = base.to_srgba();
            assert!(pulsed.red > b.red, "floor {floor} pulses toward crimson");
            assert_eq!(alarm_sky(base, true, 0.0), base);
        }
        assert_ne!(sky_for_floor(2), sky_for_floor(3));
        assert_eq!(sky_for_floor(7), sky_for_floor(2));
    }
}
