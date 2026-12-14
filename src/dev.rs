//! Developer hooks driven by environment variables (no effect when unset):
//! - `SEGNALE_AUTOSTART=1`: skip the main menu and start a run immediately.
//! - `SEGNALE_SHIELD_SHOTS=<dir>`: jump to the Carrier and capture its shield, charge and shifting cover.
//! - `SEGNALE_SHOTS=<dir>`: (implies autostart) capture `spawn.png`, then
//!   capture a zero-bar Ping (`trace.png`), teleport near the Signal Tower and capture `tower.png`, the Milestone 30
//!   wall-flush telecom props (`props.png`) and the Atrium relay dish crown
//!   (`atrium_dish.png`), then a jammer
//!   (`jammer.png`), SOS (`uplink.png`), Backfeed (`catch.png`, `backfeed.png`), a staged firefight with
//!   all four demons and the dual-wield viewmodels (`combat.png`), and finally
//!   the App Store (`upgrades.png`), sectors 2–4 (`sector-N.png`, `pad-N.png`) and the Floor 5
//!   boss arena for `boss.png` (shielded Carrier Daemon + 2 Shield Pylons, a
//!   Phase Stalker and a Relay Sniper, Signal-Mortar in hand, boss plate +
//!   held uplink), then releases AI for the first volley (`windup.png`). Used for headless
//!   visual checks (xvfb). The player is invulnerable during the tour.
//! - `SEGNALE_BOT_TEST=<dir>`: autonomous playtest bot (see `playtest_bot.rs`):
//!   plays menu -> Floor 1 -> SOS -> App Store -> Floor 2 through virtual input,
//!   saves a storyboard + `playtest_report.json` and exits 0 (pass) / 1 (fail).
//!   `SEGNALE_BOT_SEED` picks the run seed, `SEGNALE_BOT_DT` the fixed sim step
//!   per frame (default 1/30 s; `0` = real time).
//! - `SEGNALE_META_SHOTS=<dir>`: meta-progression screenshot tour on an
//!   in-memory showcase profile (jam demo on, Survey OS + 5G Chrome Gold, two
//!   signature apps drafted, ROAM + PRIO contracts, 3 feats, lifetime stats):
//!   `01_main_menu.png`, `02_loadout.png`, `03_contracts_feats.png`, `03b_settings.png`,
//!   `04_in_hand_gold.png` (live Floor 1 spawn), `04b_pause_menu.png`,
//!   `05_victory_unlocks.png` (a staged earned Floor 5 win) and
//!   `06_game_over.png` (a separate staged Floor 2 death with its own
//!   summary), then exits. Never touches the on-disk profile.

//! - `SEGNALE_MODEL_SHOTS=<dir>`: dedicated 3D model showcase (lit close-ups of
//!   all 3 right-hand guns, all 7 enemies + Shield Pylon, and Floor 5 Obsidian
//!   Core contrast check), then exits. Keeps `SEGNALE_SHOTS` untouched.
//! - `SEGNALE_TRIAL_SHOTS=<dir>`: Milestone 18 tour on an in-memory profile
//!   with PBs on record: `01_daily_hud.png` (split plate under 5 toasts),
//!   `02_daily_victory.png` (Daily badge + floor splits), `03_trial_hud.png`
//!   (Time Trial plate after CP 1), `04_trial_finish.png`, then exits.
//! - `SEGNALE_LEADERBOARD_SHOTS=<dir>`: Milestone 26 tour (networking off,
//!   staged boards): main menu with the account pill, Daily / Time Trial
//!   leaderboards, the callsign editor and the offline fallback, then exits.
//! - `SEGNALE_LAYOUT_SHOTS=<dir>`: Milestone 27 embed-layout tour (pair it
//!   with `SEGNALE_WINDOW_SIZE=960x540` etc.): main menu (mouse & keyboard
//!   and controller prompts), the full 25-entry leaderboard on all 3 pages as
//!   a native guest, the controller callsign editor, the App Store upgrade
//!   cards and the in-run HUD with controller prompts, then exits.
//! - `SEGNALE_M31_SHOTS=<dir>`: Milestone 31 tour on an in-memory profile:
//!   `01_style_6g_props.png` (the floating SS / 6G style emblem at rest + a
//!   CRT desk beside an explosive UPS rack in a wide hall),
//!   `01b_style_a_action_pulse.png` (A / 5G mid action pulse),
//!   `01c_style_hit_glitch.png` (the crimson take-hit glitch shake),
//!   `02_ups_chain_blast.png` (the rack detonating, SSS / 6G+ mid rank-up
//!   slam), `04_hud_feed_low_hp.png` (the frameless HUD under fire: killfeed
//!   callouts at every age, a kill pop, critical HP and a dry magazine),
//!   `05_hud_demon_rush.png` (the SOS uplink block and alert) and
//!   `03_trial_signal_ghost.png` (the PB Signal Ghost on the Time Trial with
//!   its live delta), then exits.
//! - `SEGNALE_TOUCH_SHOTS=<dir>`: Milestone 37 touch tour on an in-memory
//!   profile with `touch_mode = On` (pair it with `SEGNALE_WINDOW_SIZE=915x412`
//!   for a 20:9 phone): `01_main_menu_touch.png`, `02_settings_general.png`,
//!   `03_settings_touch.png`, `04_touch_hud_rest.png` (stick resting, plates
//!   idle), `05_touch_hud_action.png` (virtual fingers: stick on the bhop rim,
//!   FIRE held and dragging), `07_touch_hud_states.png` (rising cooldown
//!   fills on DASH / PUNCH / PING / FLASH, 5G READY glowing at 5 bars, the
//!   contextual SOS at the tower and the AUTO-BHOP pill latched ON by a
//!   virtual tap), `06_pause_touch.png` (the 2-column touch Pause) and
//!   `08_leaderboard_touch_editor.png` (the touch callsign editor strip),
//!   then exits.
//! - `SEGNALE_COMPENDIUM_SHOTS=<dir>`: Milestone 21 tour on the in-memory
//!   meta showcase profile: `01_main_menu_seed.png` (custom seed `MARS7`
//!   armed + the Bestiary button), `02_bestiary_boss.png` (3D Carrier Daemon
//!   on the turntable), `02b_bestiary_attack_preview.png` (Milestone 36: the
//!   `ATTACK` preview bar live, mid barrage telegraph) and
//!   `03_armory_mortar.png` (3D Signal-Mortar), then exits.
//! - `SEGNALE_POSE_SHOTS=<dir>`: Milestone 36 animation pose sheet: every
//!   demon frozen on the Bestiary turntable at idle, wind-up peak, release,
//!   melee / slash, stun slump and enraged stride, front 3/4 + side view
//!   (`<n>_<demon>_<pose>_<front|side>.png`), then exits.

use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};

use crate::apps::PhoneApps;
use crate::boss::{spawn_pylon, BossPhase, BossPylon, BossState, PHASE1_THRESHOLD};
use crate::fx::HudFeed;
use crate::meta::{
    start_run_with_loadout, CarrierContract, FeatId, HandsetSkin, LifetimeStats, PlayerProfile, ProfileStore, RunLoadout, StarterChip,
};
use crate::enemies::{spawn_enemy, Enemy, EnemyAssets, EnemyKind};
use crate::extraction::ExtractionState;
use crate::level::{yaw_facing, LevelGrid};
use crate::physics::sample_floor_height;
use crate::player::Player;
use crate::state::{complete_floor, AppState, GameSet, PlayerModifiers, RunStats, UpgradeId, FINAL_FLOOR};
use crate::weapons::{PhoneViewmodel, Weapon, WeaponState, WeaponViewmodel};

/// Screenshot staging only: freezes demon AI so a posed shot stays posed.
#[derive(Resource)]
pub struct DevFreezeAi;

#[derive(Resource)]
struct DevConfig {
    autostart: bool,
    shots: Option<String>,
    timer: f32,
    stage: u32,
}

pub struct DevPlugin;

impl Plugin for DevPlugin {
    fn build(&self, app: &mut App) {
        if let Ok(dir) = std::env::var("SEGNALE_BOT_TEST") {
            app.add_plugins(crate::playtest_bot::PlaytestBotPlugin::from_env(dir));
            return;
        }
        if let Ok(dir) = std::env::var("SEGNALE_MODEL_SHOTS") {
            app.insert_resource(ModelShots { dir, stage: 0, timer: 0.0 })
                .add_systems(Update, model_shots_autostart.run_if(in_state(AppState::MainMenu)))
                .add_systems(Update, model_shots_tour.after(GameSet::Ui).run_if(in_state(AppState::Playing)))
                .add_systems(Update, model_shots_resume_playing.run_if(in_state(AppState::UpgradeSelect)));
            return;
        }
        if let Ok(dir) = std::env::var("SEGNALE_TRIAL_SHOTS") {
            // PBs on record + near-threshold stats: the worst-case Daily victory
            // gets two rows of fresh feats on top of the splits line.
            let showcase = PlayerProfile {
                standard_pb_splits: vec![95.0, 205.0, 330.0, 455.0, 600.0],
                best_floor_segments: [Some(90.0), Some(105.0), Some(120.0), Some(118.0), Some(140.0)],
                time_trial_best_secs: Some(48.6),
                time_trial_best_splits: vec![9.8, 21.5, 36.0, 48.6],
                stats: LifetimeStats { total_jammers: 7, total_sos_completed: 2, ..default() },
                ..default()
            };
            match app.world_mut().get_resource_mut::<ProfileStore>() {
                Some(mut store) => {
                    store.path = None;
                    store.profile = showcase;
                }
                None => {
                    app.insert_resource(ProfileStore::in_memory(showcase));
                }
            }
            app.insert_resource(TrialShots { dir, stage: 0, timer: 0.0 }).add_systems(Update, trial_shots_tour.after(GameSet::Ui));
            return;
        }
        if let Ok(dir) = std::env::var("SEGNALE_LEADERBOARD_SHOTS") {
            let mut showcase = meta_showcase_profile();
            showcase.callsign = "BOMBA64".into();
            showcase.time_trial_best_secs = Some(48.62);
            showcase.time_trial_best_splits = vec![9.84, 21.5, 36.03, 48.62];
            match app.world_mut().get_resource_mut::<ProfileStore>() {
                Some(mut store) => {
                    store.path = None;
                    store.profile = showcase;
                }
                None => {
                    app.insert_resource(ProfileStore::in_memory(showcase));
                }
            }
            app.insert_resource(LeaderboardShots { dir, stage: 0, timer: 0.0 }).add_systems(Update, leaderboard_shots_tour);
            return;
        }
        if let Ok(dir) = std::env::var("SEGNALE_LAYOUT_SHOTS") {
            let mut showcase = meta_showcase_profile();
            showcase.callsign = "BOMBA64".into();
            match app.world_mut().get_resource_mut::<ProfileStore>() {
                Some(mut store) => {
                    store.path = None;
                    store.profile = showcase;
                }
                None => {
                    app.insert_resource(ProfileStore::in_memory(showcase));
                }
            }
            app.insert_resource(LayoutShots { dir, stage: 0, timer: 0.0 }).add_systems(Update, layout_shots_tour.after(GameSet::Ui));
            return;
        }
        if let Ok(dir) = std::env::var("SEGNALE_POSE_SHOTS") {
            if let Some(mut store) = app.world_mut().get_resource_mut::<ProfileStore>() {
                store.path = None;
            }
            app.insert_resource(PoseShots { dir, stage: 0, timer: 0.0 }).add_systems(Update, pose_shots_tour);
            return;
        }
        if let Ok(dir) = std::env::var("SEGNALE_TOUCH_SHOTS") {
            let mut profile = PlayerProfile::default();
            profile.settings.touch_mode = crate::meta::TouchMode::On;
            match app.world_mut().get_resource_mut::<ProfileStore>() {
                Some(mut store) => {
                    store.path = None;
                    store.web_storage = false;
                    store.profile = profile;
                }
                None => {
                    app.insert_resource(ProfileStore::in_memory(profile));
                }
            }
            app.insert_resource(TouchShots { dir, stage: 0, timer: 0.0 })
                .add_systems(Update, touch_shots_tour.after(GameSet::Ui))
                .add_systems(Update, touch_shots_force.after(GameSet::Signal).before(GameSet::Ui));
            return;
        }
        if let Ok(dir) = std::env::var("SEGNALE_TURNTABLE_FRAMES") {
            let showcase = meta_showcase_profile();
            match app.world_mut().get_resource_mut::<ProfileStore>() {
                Some(mut store) => {
                    store.path = None;
                    store.profile = showcase;
                }
                None => {
                    app.insert_resource(ProfileStore::in_memory(showcase));
                }
            }
            let total = std::env::var("SEGNALE_TURNTABLE_COUNT").ok().and_then(|s| s.parse::<u32>().ok()).unwrap_or(72).clamp(8, 360);
            app.insert_resource(TurntableFrames { dir, frame: 0, total, settle: 0, entered: false })
                .add_systems(Update, turntable_frames_tour);
            return;
        }
        if let Ok(dir) = std::env::var("SEGNALE_COMPENDIUM_SHOTS") {
            let showcase = meta_showcase_profile();
            match app.world_mut().get_resource_mut::<ProfileStore>() {
                Some(mut store) => {
                    store.path = None;
                    store.profile = showcase;
                }
                None => {
                    app.insert_resource(ProfileStore::in_memory(showcase));
                }
            }
            app.insert_resource(CompendiumShots { dir, stage: 0, timer: 0.0 }).add_systems(Update, compendium_shots_tour);
            return;
        }
        if let Ok(dir) = std::env::var("SEGNALE_M31_SHOTS") {
            match app.world_mut().get_resource_mut::<ProfileStore>() {
                Some(mut store) => {
                    store.path = None;
                    store.web_storage = false;
                    store.profile = PlayerProfile::default();
                }
                None => {
                    app.insert_resource(ProfileStore::in_memory(PlayerProfile::default()));
                }
            }
            app.insert_resource(M31Shots { dir, stage: 0, timer: 0.0, hold: None, hud: None }).add_systems(Update, m31_shots_tour.after(GameSet::Ui));
            return;
        }
        if let Ok(dir) = std::env::var("SEGNALE_META_SHOTS") {
            let showcase = meta_showcase_profile();
            match app.world_mut().get_resource_mut::<ProfileStore>() {
                Some(mut store) => {
                    store.path = None;
                    store.profile = showcase;
                }
                None => {
                    app.insert_resource(ProfileStore::in_memory(showcase));
                }
            }
            app.insert_resource(MetaShots { dir, stage: 0, timer: 0.0 }).add_systems(Update, meta_shots_tour.after(GameSet::Ui));
            return;
        }
        let shield = std::env::var("SEGNALE_SHIELD_SHOTS").ok();
        let stage = if shield.is_some() { 20 } else { 0 };
        let shots = shield.or_else(|| std::env::var("SEGNALE_SHOTS").ok());
        let autostart = shots.is_some() || std::env::var("SEGNALE_AUTOSTART").is_ok_and(|v| v == "1");
        if !autostart {
            return;
        }
        app.insert_resource(DevConfig { autostart, shots, timer: 0.0, stage })
            .add_systems(Update, autostart_run.run_if(in_state(AppState::MainMenu)))
            .add_systems(Update, screenshot_tour.after(GameSet::Ui).run_if(in_state(AppState::Playing)))
            .add_systems(Update, screenshot_store.run_if(in_state(AppState::UpgradeSelect)));
    }
}

fn autostart_run(
    cfg: Res<DevConfig>,
    mut run: ResMut<RunStats>,
    mut mods: ResMut<PlayerModifiers>,
    mut next: ResMut<NextState<AppState>>,
) {
    if cfg.autostart {
        crate::state::start_run(&mut run, &mut mods, &mut next, 1234);
        if cfg.stage == 20 {
            run.floor = FINAL_FLOOR;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn screenshot_tour(
    mut commands: Commands,
    time: Res<Time>,
    mut cfg: ResMut<DevConfig>,
    grid: Option<Res<LevelGrid>>,
    mut player: Query<(&mut Player, &mut Transform)>,
    (mut ext, mut ws, mut run, mut next): (ResMut<ExtractionState>, ResMut<WeaponState>, ResMut<RunStats>, ResMut<NextState<AppState>>),
    (ea, mut apps, mut feed): (Res<EnemyAssets>, ResMut<PhoneApps>, ResMut<HudFeed>),
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut bosses: Query<(Entity, &mut Enemy, &mut BossState)>,
    fx: Res<crate::fx::FxAssets>,
    mut jammers: Query<(&mut crate::level::DemonJammer, &Transform), Without<Player>>,
    mut pylons: Query<(&mut BossPylon, &Transform), Without<Player>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(dir) = cfg.shots.clone() else { return };
    let Some(grid) = grid else { return };
    cfg.timer += time.delta_secs();
    if let Ok((mut p, _)) = player.single_mut() {
        p.invuln_timer = 999.0;
        p.hp = p.max_hp;
    }
    let shot = |commands: &mut Commands, name: &str| {
        let path = format!("{dir}/{name}");
        info!("dev: screenshot -> {path}");
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    };
    let mut place_at = |pos: Vec3, look_at: Vec3| {
        if let Ok((mut p, mut tf)) = player.single_mut() {
            tf.translation = pos;
            let d = look_at - pos;
            p.yaw = yaw_facing(Vec2::new(d.x, d.z));
            let eye = crate::player::PLAYER_EYE_HEIGHT;
            p.pitch = (d.y - eye).atan2(Vec2::new(d.x, d.z).length()).clamp(-1.2, 1.2);
            p.velocity = Vec3::ZERO;
        }
    };
    let tower_view_cell = {
        // A walkable atrium cell two cells out from the pedestal edge.
        let candidates = [IVec2::new(0, 3), IVec2::new(3, 0), IVec2::new(0, -3), IVec2::new(-3, 0)];
        candidates.into_iter().map(|o| grid.tower + o).find(|c| !grid.cell(*c).is_wall()).unwrap_or(grid.spawn)
    };
    let grate = grid.rooms.iter().find(|r| r.feature == crate::level::RoomFeature::LavaPit)
        .map(|r| grid.cell_center(r.center()).with_y(0.));
    // Teleports and captures happen on separate frames so each shot shows the new view.
    match (cfg.stage, cfg.timer) {
        (0, t) if t > 4.0 => {
            shot(&mut commands, "spawn.png");
            commands.insert_resource(DevFreezeAi);
            apps.force_ping = true;
            cfg.stage = 90;
        }
        (90, t) if t > 4.65 => {
            shot(&mut commands, "trace.png");
            cfg.stage = 1;
        }
        (1, t) if t > 5.0 => {
            place_at(grid.cell_center(tower_view_cell), grid.tower_world() + Vec3::Y * 4.0);
            cfg.stage = 2;
        }
        (2, t) if t > 8.0 => {
            shot(&mut commands, "tower.png");
            cfg.stage = 100;
        }
        // Milestone 30: wall-flush telecom props down a wide lane, then the
        // Atrium relay dish crown (the tour clock rewinds afterwards so the
        // original stages keep their timing).
        (100, t) if t > 8.6 => {
            let props = crate::architecture::plan_telecom_props(&grid);
            let pick = props.iter().find(|p| p.kind == crate::architecture::TelecomKind::PcStation).or(props.first());
            if let Some(p) = pick {
                // ~3.5 m out from the prop, angled down the lane.
                let along = Vec3::new(p.face.perp().x as f32, 0.0, p.face.perp().y as f32);
                let at = p.face.anchor() + p.face.inward() * 0.3 + Vec3::Y * 1.0;
                let stand = p.face.anchor() + p.face.inward() * 3.0 - along * 2.2;
                let floor = sample_floor_height(&grid, stand.x, stand.z).unwrap_or(0.0);
                place_at(stand.with_y(floor), at);
            }
            cfg.stage = 101;
        }
        (101, t) if t > 10.6 => {
            shot(&mut commands, "props.png");
            cfg.stage = 102;
        }
        (102, t) if t > 11.2 => {
            place_at(grid.cell_center(tower_view_cell), grid.tower_world() + Vec3::Y * 13.0);
            cfg.stage = 103;
        }
        (103, t) if t > 13.2 => {
            shot(&mut commands, "atrium_dish.png");
            cfg.stage = 3;
            cfg.timer = 8.1;
        }
        (3, t) if t > 9.0 => {
            let j = grid.jammers[0];
            let near = [IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y]
                .into_iter()
                .flat_map(|o| [j + o * 2, j + o])
                .find(|c| matches!(grid.cell(*c), crate::level::Cell::Floor { .. }) && grid.is_reachable(*c, j))
                .unwrap_or(j);
            place_at(grid.cell_center(near), grid.cell_center(j) + Vec3::Y * 1.5);
            cfg.stage = 4;
        }
        (4, t) if t > 12.0 => {
            shot(&mut commands, "jammer.png");
            cfg.stage = 91;
        }
        (91, t) if t > 12.5 => {
            for (mut jammer, tf) in &mut jammers {
                if grid.world_to_cell(tf.translation) == grid.jammers[0] {
                    crate::weapons::damage_jammer(&mut jammer, 1000.0);
                }
            }
            cfg.stage = 5;
        }
        (5, t) if t > 13.0 => {
            let ring_cell = [IVec2::new(-1, 1), IVec2::new(2, 0), IVec2::new(0, -2), IVec2::new(-2, 0)]
                .into_iter()
                .map(|o| grid.tower + o)
                .find(|c| !grid.cell(*c).is_wall())
                .unwrap_or(tower_view_cell);
            place_at(grid.cell_center(ring_cell), grid.tower_world() + Vec3::Y * 3.0);
            *ext = ExtractionState::Uploading {
                progress: 0.42,
                duration: 28.0,
                in_ring: true,
                rate: crate::extraction::UPLINK_MAX_RATE,
                jammed: false,
                wave_timer: 0.5,
                baron_spawned: false,
                boss_hold: false,
            };
            cfg.stage = 6;
        }
        (6, t) if t > 16.5 => {
            shot(&mut commands, "uplink.png");
            cfg.stage = 92;
        }
        (92, t) if t > 16.9 => {
            // Exercise the real Backfeed cast with a small incoming volley.
            let start = grid.cell_center(grid.rooms[0].min);
            place_at(start, start + Vec3::Z * 9.0 + Vec3::Y * 1.5);
            for x in [-1.0, 0.25, 1.5] {
                crate::enemies::spawn_enemy_projectile(
                    &mut commands, &fx, start + Vec3::new(x, 1.5, 6.0), -Vec3::Z * 4.0, 8.0, 0.22, crate::fx::BurstColor::Fire,
                );
            }
            cfg.stage = 94;
        }
        (94, t) if t > 17.3 => {
            shot(&mut commands, "catch.png");
            apps.force_ping = true;
            cfg.stage = 93;
        }
        (93, _) => {
            shot(&mut commands, "backfeed.png");
            apps.ping_cooldown = 0.0;
            cfg.stage = 7;
        }
        (7, t) if t > 17.5 => {
            // Staged firefight along the atrium edge (clear of the tower pedestal):
            // one of each demon facing the player, AI frozen for a stable shot.
            *ext = ExtractionState::Searching { hold: 0.0 };
            commands.insert_resource(DevFreezeAi);
            let atrium = grid.rooms[0];
            let from = atrium.min;
            let start = grid.cell_center(from);
            let fwd = Vec3::Z;
            let side = Vec3::X;
            let floor = grid.floor;
            for (kind, dist, lat) in [
                (EnemyKind::Imp, 6.5, 0.8),
                (EnemyKind::Cacodemon, 10.0, 3.2),
                (EnemyKind::JammerFiend, 13.0, -0.6),
                (EnemyKind::HellBaron, 18.0, 2.4),
            ] {
                let mut pos = start + fwd * dist + side * lat;
                pos.y = sample_floor_height(&grid, pos.x, pos.z).unwrap_or(0.0) + 0.05;
                if kind == EnemyKind::Cacodemon {
                    pos.y += 2.4;
                }
                let e = spawn_enemy(&mut commands, &ea, &mut materials, kind, pos, floor, true);
                let to = start - pos;
                commands.entity(e).insert(Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw_facing(Vec2::new(to.x, to.z)))));
            }
            place_at(grid.cell_center(from), start + fwd * 12.0 + side * 1.2 + Vec3::Y * 1.4);
            ws.current = Weapon::Shotgun;
            cfg.stage = 8;
        }
        (8, t) if t > 18.0 => {
            apps.force_ping = true;
            cfg.stage = 9;
        }
        (9, t) if t > 19.6 => {
            ws.force_fire = true;
            ws.cooldown = 0.0;
            cfg.stage = 10;
        }
        (10, _) => {
            shot(&mut commands, "combat.png");
            cfg.stage = 11;
        }
        (11, t) if t > 21.0 => cfg.stage = 17,
        (13, t) if t > 3.0 && grid.floor == run.floor => {
            shot(&mut commands, &format!("sector-{}.png", grid.floor));
            cfg.stage = 15;
        }
        (15, t) if t > 3.5 => {
            *ext = ExtractionState::Uploading {
                progress: 0.31, duration: 36.0, in_ring: true, rate: 1.25, jammed: false,
                wave_timer: 999.0, baron_spawned: false, boss_hold: false,
            };
            let sites = crate::circuit::sites(&grid);
            if let Some(&pad) = sites.first() {
                place_at(pad + Vec3::Z * 5.5, pad + Vec3::Y * 0.8);
            }
            cfg.stage = 16;
        }
        (16, t) if t > 4.6 => {
            shot(&mut commands, &format!("pad-{}.png", grid.floor));
            cfg.stage = 14;
        }
        (14, t) if t > 5.2 => cfg.stage = 17,
        (17, _) => {
            let role = crate::wardens::Warden::for_floor(grid.floor).unwrap();
            let from = boss_arena_point(&grid, -1., -3.2);
            let mut pos = boss_arena_point(&grid, 6., -3.2);
            if role.kind().flying() { pos.y += 2.3; }
            let id = role.spawn(&mut commands, &ea, pos, grid.floor);
            commands.entity(id).insert(Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(std::f32::consts::PI)));
            place_at(from, pos + Vec3::Y * if role.kind().flying() { 0. } else { 1.65 });
            *ext = ExtractionState::Uploading {
                progress: 0.52, duration: 36.0, in_ring: true, rate: 1.25, jammed: false,
                wave_timer: 999.0, baron_spawned: true, boss_hold: false,
            };
            feed.alert(role.warning(), Color::srgb(1.0, 0.55, 0.1), 3.5);
            cfg.timer = 0.;
            cfg.stage = 18;
        }
        (18, t) if t > 1.85 => {
            shot(&mut commands, &format!("warden-{}.png", grid.floor));
            cfg.stage = 19;
        }
        (19, t) if t > 2.65 => {
            shot(&mut commands, &format!("volley-{}.png", grid.floor));
            cfg.stage = 60;
        }
        (60, t) if t > 3.2 => {
            if let Some(pos) = grate {
                *ext = ExtractionState::Searching { hold: 0. };
                place_at(pos + Vec3::Z * 4.6, pos);
                cfg.stage = 61;
            } else {
                cfg.stage = 65;
            }
        }
        (61, t) if t > 3.8 => {
            shot(&mut commands, &format!("grate-{}.png", grid.floor));
            cfg.stage = 62;
        }
        (62, t) if t > 4.1 => {
            let pos = grate.unwrap();
            place_at(pos, pos - Vec3::Z);
            cfg.timer = 0.;
            cfg.stage = 63;
        }
        (63, t) if t > 0.25 => {
            let pos = grate.unwrap();
            place_at(pos + Vec3::Z * 4.6, pos);
            cfg.stage = 64;
        }
        (64, t) if t > 1.18 => {
            shot(&mut commands, &format!("pit-{}.png", grid.floor));
            cfg.stage = 65;
        }
        (65, _) => {
            complete_floor(&mut run, &mut next);
            cfg.stage = 12;
        }
        // ---- Floor 5 boss arena (entered from `screenshot_store`) ----
        (20, t) if t > 2.5 && grid.floor == FINAL_FLOOR => {
            // Stand on the Signal Ring's west lane looking north across the
            // atrium: the boss dead ahead, the sniper perched on the pedestal.
            let floor = grid.floor;
            let start = boss_arena_point(&grid, 0.0, 0.0);
            for (kind, dist, lat) in [(EnemyKind::CarrierDaemon, 11.5, 0.6), (EnemyKind::PhaseStalker, 6.0, -1.3), (EnemyKind::RelaySniper, 9.5, 3.0)] {
                let pos = boss_arena_point(&grid, dist, lat) + Vec3::Y * 0.05;
                // The boss stays un-alerted so no barrage crosses the frame.
                let e = spawn_enemy(&mut commands, &ea, &mut materials, kind, pos, floor, kind != EnemyKind::CarrierDaemon);
                let to = start - pos;
                commands.entity(e).insert(Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw_facing(Vec2::new(to.x, to.z)))));
            }
            commands.insert_resource(DevFreezeAi);
            place_at(grid.cell_center(grid.world_to_cell(start)), boss_arena_point(&grid, 14.0, 1.0).with_y(3.2));
            if let Ok((mut p, _)) = player.single_mut() {
                p.ammo_rockets = p.max_rockets;
            }
            ws.current = Weapon::Rocket;
            ws.previous = Weapon::Rocket;
            ws.swap_timer = 0.0;
            *ext = ExtractionState::Uploading {
                progress: crate::extraction::BOSS_HOLD_PROGRESS,
                duration: 44.0,
                in_ring: true,
                rate: crate::extraction::UPLINK_MAX_RATE,
                jammed: false,
                wave_timer: 999.0,
                baron_spawned: true,
                boss_hold: true,
            };
            cfg.stage = 21;
        }
        (21, t) if t > 3.0 => {
            // Raise the first Signal Shield with both pylons flanking the boss.
            if let Ok((be, mut e, mut st)) = bosses.single_mut() {
                e.hp = e.max_hp * PHASE1_THRESHOLD;
                st.phase = BossPhase::Shielded1;
                st.raise_grace = 0.5;
                for (dist, lat) in [(5.0, -4.4), (9.8, 5.2)] {
                    spawn_pylon(&mut commands, &ea, boss_arena_point(&grid, dist, lat), be, grid.floor);
                }
                feed.alert("SIGNAL SHIELD UP", Color::srgb(0.55, 0.65, 1.0), 1.4);
            }
            cfg.stage = 22;
        }
        (22, t) if t > 5.0 => {
            shot(&mut commands, "boss.png");
            cfg.stage = 23;
        }
        (23, t) if t > 5.5 => {
            place_at(boss_arena_point(&grid, 1.1, -3.2), boss_arena_point(&grid, 5.0, -3.6).with_y(1.55));
            cfg.stage = 24;
        }
        (24, t) if t > 6.5 => {
            shot(&mut commands, "pylon.png");
            cfg.stage = 25;
        }
        (25, t) if t > 7.0 => {
            place_at(boss_arena_point(&grid, 0.0, 0.0), boss_arena_point(&grid, 14.0, 1.0).with_y(3.2));
            cfg.stage = 26;
        }
        (26, t) if t > 8.0 => {
            commands.remove_resource::<DevFreezeAi>();
            if let Ok((_, mut e, mut st)) = bosses.single_mut() {
                e.alerted = true;
                st.attack_timer = 0.0;
            }
            cfg.stage = 27;
        }
        (27, t) if t > 12.0 || bosses.single().is_ok_and(|(_, _, st)| (0.01..0.2).contains(&st.telegraph)) => {
            shot(&mut commands, "windup.png");
            cfg.timer = 0.0;
            cfg.stage = 28;
        }
        (28, t) if t > 1.5 || (t > 0.5 && bosses.single().is_ok_and(|(_, _, st)| st.telegraph <= 0.0)) => {
            commands.insert_resource(DevFreezeAi);
            place_at(boss_arena_point(&grid, 1.1, -3.2), boss_arena_point(&grid, 8.0, -2.0).with_y(2.0));
            if let Some((mut py, _)) = pylons.iter_mut().max_by(|a, b| a.1.translation.x.total_cmp(&b.1.translation.x)) {
                let hp = py.hp;
                crate::boss::damage_pylon(&mut py, hp);
            }
            cfg.stage = 29;
        }
        (29, t) if t > 2.0 => {
            shot(&mut commands, "last-pylon.png");
            cfg.stage = 30;
        }
        (30, t) if t > 2.6 => {
            if let Some(&pad) = crate::circuit::sites(&grid).first() {
                place_at(pad + Vec3::Z * 5.5, pad + Vec3::Y * 0.8);
            }
            cfg.stage = 32;
        }
        (32, t) if t > 3.6 => {
            shot(&mut commands, "refuge.png");
            cfg.stage = 33;
        }
        (33, t) if t > 4.6 => {
            for (mut py, _) in &mut pylons {
                let hp = py.hp;
                crate::boss::damage_pylon(&mut py, hp);
            }
            if let Some(&pad) = crate::circuit::sites(&grid).get(2) {
                place_at(pad - Vec3::X * 5.5, pad + Vec3::Y * 0.8);
            }
            cfg.stage = 34;
        }
        (34, t) if t > 6.8 => {
            shot(&mut commands, "phase-two.png");
            cfg.stage = 35;
        }
        (35, t) if t > 7.8 => {
            exit.write(AppExit::Success);
            cfg.stage = 31;
        }
        _ => {}
    }
}

/// `boss.png` staging: a ground point `dist` metres north and `lat` metres
/// east of the camera cell (west lane of the Signal Ring, beside the pedestal).
fn boss_arena_point(grid: &LevelGrid, dist: f32, lat: f32) -> Vec3 {
    let mut p = grid.cell_center(grid.tower + IVec2::new(-2, 1)) + Vec3::NEG_Z * dist + Vec3::X * lat;
    p.y = sample_floor_height(grid, p.x, p.z).unwrap_or(0.0);
    p
}

/// Capture the first store, then continue the sector tour through the Carrier.
fn screenshot_store(
    mut commands: Commands,
    time: Res<Time>,
    mut cfg: ResMut<DevConfig>,
    mut t: Local<f32>,
    mut run: ResMut<RunStats>,
    mut mods: ResMut<PlayerModifiers>,
    mut players: Query<&mut Player>,
    choices: Res<crate::upgrades::UpgradeChoices>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(dir) = cfg.shots.clone() else { return };
    let before = *t;
    *t += time.delta_secs();
    if before < 1.5 && *t >= 1.5 {
        let name = if run.floor == 2 { "upgrades".to_string() } else { format!("links-{}", run.floor) };
        let path = format!("{dir}/{name}.png");
        info!("dev: screenshot -> {path}");
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    }
    if *t > 3.0 && cfg.stage < 20 {
        *t = 0.0;
        if let (Ok(mut player), Some(&id)) = (players.single_mut(), choices.0.first()) {
            crate::upgrades::apply_upgrade(id, &mut mods, &mut player, &mut run);
        }
        cfg.stage = if run.floor == FINAL_FLOOR { 20 } else { 13 };
        cfg.timer = 0.0;
        next.set(AppState::Playing);
    }
}

// ---------------------------------------------------------------------------
// SEGNALE_META_SHOTS
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct MetaShots {
    dir: String,
    stage: u32,
    /// Seconds since the current stage began.
    timer: f32,
}

/// The showcase profile: jam demo on, Survey OS + 5G Chrome Gold equipped,
/// Signal Spoofer + Jammer Hijack drafted into the 12-card catalog, ROAM +
/// PRIO contracts signed, 3 earned feats and populated lifetime stats.
pub fn meta_showcase_profile() -> PlayerProfile {
    let mut p = PlayerProfile::default();
    p.unlocked_feats.extend([FeatId::FirstExtraction, FeatId::SignalScout, FeatId::JammerHunter]);
    p.set_jam_demo_unlock_all(true);
    p.equip_chip(StarterChip::SurveyOs);
    p.equip_skin(HandsetSkin::ChromeGold);
    for id in [UpgradeId::CopperAntenna, UpgradeId::HighCapacityCell, UpgradeId::SignalSpoofer, UpgradeId::JammerHijack] {
        p.toggle_catalog_app(id);
    }
    p.toggle_contract(CarrierContract::RoamingCharges);
    p.toggle_contract(CarrierContract::PriorityJamming);
    p.stats = LifetimeStats {
        runs_played: 11,
        victories: 0,
        best_floor: 4,
        total_kills: 486,
        total_jammers: 23,
        total_fiends: 3,
        total_blackout_kills: 7,
        total_sos_completed: 2,
        fastest_victory_secs: None,
        max_contracts_cleared: 0,
        best_speed: 27.4,
        best_bhop_chain: 6,
        best_endless_floor: 0,
        // Sums to `total_kills` (Imp, Caco, Fiend, Baron, Stalker, Sniper, Carrier).
        enemy_kills: [312, 71, 3, 9, 53, 38, 0],
    };
    p
}

fn meta_shot(commands: &mut Commands, dir: &str, name: &str) {
    let path = format!("{dir}/{name}");
    info!("dev: meta screenshot -> {path}");
    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
}

/// Main menu -> Controls overlay -> Loadout -> Contracts & Feats -> Settings -> live Floor 1 -> Pause ->
/// Victory -> a separate Floor 2 Game Over.
#[allow(clippy::too_many_arguments)]
fn meta_shots_tour(
    mut commands: Commands,
    time: Res<Time>,
    mut cfg: ResMut<MetaShots>,
    state: Res<State<AppState>>,
    store: Res<ProfileStore>,
    (mut run, mut mods, mut loadout): (ResMut<RunStats>, ResMut<PlayerModifiers>, ResMut<RunLoadout>),
    mut players: Query<&mut Player>,
    mut next: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
    mut controls: ResMut<crate::hud::ControlsOverlayOpen>,
) {
    cfg.timer += time.delta_secs();
    for mut p in &mut players {
        p.invuln_timer = 999.0;
        p.hp = p.max_hp;
    }
    let dir = cfg.dir.clone();
    let st = *state.get();
    let t = cfg.timer;
    let advance = match (cfg.stage, st) {
        (0, AppState::MainMenu) if t > 1.5 => {
            meta_shot(&mut commands, &dir, "01_main_menu.png");
            true
        }
        (1, AppState::MainMenu) if t > 0.5 => {
            // Milestone 35: the FIELD MANUAL // CONTROLS overlay (H).
            controls.0 = true;
            true
        }
        (2, AppState::MainMenu) if t > 1.0 => {
            meta_shot(&mut commands, &dir, "01b_controls_overlay.png");
            true
        }
        (3, AppState::MainMenu) if t > 0.7 => {
            next.set(AppState::Loadout);
            true
        }
        (4, AppState::Loadout) if t > 1.5 => {
            meta_shot(&mut commands, &dir, "02_loadout.png");
            true
        }
        (5, AppState::Loadout) if t > 0.7 => {
            next.set(AppState::ContractsFeats);
            true
        }
        (6, AppState::ContractsFeats) if t > 1.5 => {
            meta_shot(&mut commands, &dir, "03_contracts_feats.png");
            true
        }
        (7, AppState::ContractsFeats) if t > 0.7 => {
            // Settings opened from the menus (`SettingsReturn` stays MainMenu).
            next.set(AppState::Settings);
            true
        }
        (8, AppState::Settings) if t > 1.5 => {
            meta_shot(&mut commands, &dir, "03b_settings.png");
            true
        }
        (9, AppState::Settings) if t > 0.7 => {
            commands.insert_resource(DevFreezeAi);
            start_run_with_loadout(&mut run, &mut mods, &mut loadout, store.profile.build_loadout(), &mut next, 1234);
            true
        }
        (10, AppState::Playing) if t > 4.0 => {
            meta_shot(&mut commands, &dir, "04_in_hand_gold.png");
            true
        }
        (11, AppState::Playing) if t > 0.8 => {
            next.set(AppState::Paused);
            true
        }
        (12, AppState::Paused) if t > 1.2 => {
            meta_shot(&mut commands, &dir, "04b_pause_menu.png");
            true
        }
        (13, AppState::Paused) if t > 0.7 => {
            // Stage a fast earned contract victory (non-demo) so the Victory
            // screenshot showcases real newly-unlocked feats and rewards.
            loadout.jam_demo = false;
            run.floor = FINAL_FLOOR;
            run.floors_cleared = FINAL_FLOOR - 1;
            run.kills = 97;
            run.jammers_destroyed = 6;
            run.fiends_killed = 2;
            run.blackout_kills = 3;
            run.sos_completed = 5;
            run.time_elapsed = 512.0;
            run.upgrades = vec![UpgradeId::FiveGOverclock, UpgradeId::SignalSpoofer, UpgradeId::JammerHijack, UpgradeId::EmpOvercharge];
            complete_floor(&mut run, &mut next);
            true
        }
        (14, AppState::Victory) if t > 2.0 => {
            meta_shot(&mut commands, &dir, "05_victory_unlocks.png");
            true
        }
        (15, AppState::Victory) if t > 1.0 => {
            // A separate, genuinely lost run (not the victory replayed): died on
            // Floor 2 after one uplink, with a single app installed. It is
            // recorded like any real death, so NO SERVICE shows its own
            // summary and its own (empty) unlock list.
            *run = RunStats {
                floor: 2,
                floors_cleared: 1,
                kills: 23,
                jammers_destroyed: 2,
                blackout_kills: 1,
                sos_completed: 1,
                time_elapsed: 191.0,
                upgrades: vec![UpgradeId::PacketSniffer],
                run_seed: 1234,
                ..default()
            };
            loadout.jam_demo = false;
            next.set(AppState::GameOver);
            true
        }
        (16, AppState::GameOver) if t > 1.5 => {
            meta_shot(&mut commands, &dir, "06_game_over.png");
            true
        }
        (17, AppState::GameOver) if t > 1.5 => {
            exit.write(AppExit::Success);
            true
        }
        _ => false,
    };
    if advance {
        cfg.stage += 1;
        cfg.timer = 0.0;
    }
}

// ---------------------------------------------------------------------------
// SEGNALE_TRIAL_SHOTS (Milestone 18)
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct TrialShots {
    dir: String,
    stage: u32,
    timer: f32,
}

/// Daily HUD -> staged Daily victory -> Time Trial HUD -> Time Trial finish.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn trial_shots_tour(
    mut commands: Commands,
    time: Res<Time>,
    mut cfg: ResMut<TrialShots>,
    state: Res<State<AppState>>,
    grid: Option<Res<LevelGrid>>,
    (mut run, mut mods, mut loadout, mut trial): (ResMut<RunStats>, ResMut<PlayerModifiers>, ResMut<RunLoadout>, ResMut<crate::trials::TimeTrialState>),
    mut feed: ResMut<HudFeed>,
    mut players: Query<(&mut Player, &mut Transform)>,
    mut next: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
) {
    cfg.timer += time.delta_secs();
    for (mut p, _) in &mut players {
        p.invuln_timer = 999.0;
        p.hp = p.max_hp;
    }
    let dir = cfg.dir.clone();
    let t = cfg.timer;
    let goto_gate = |i: usize, players: &mut Query<(&mut Player, &mut Transform)>| {
        let (Some(g), Ok((mut p, mut tf))) = (grid.as_deref(), players.single_mut()) else { return };
        let gate = &crate::trials::time_trial_gates()[i];
        crate::trials::place_player(g, &mut p, &mut tf, gate.cells[0], gate.respawn_yaw);
    };
    let advance = match (cfg.stage, *state.get()) {
        (0, AppState::MainMenu) if t > 1.0 => {
            commands.insert_resource(DevFreezeAi);
            let date = crate::trials::DailyDate::today_utc();
            crate::trials::start_daily_run(&mut run, &mut mods, &mut loadout, &mut next, date, HandsetSkin::UacOrange);
            true
        }
        (1, AppState::Playing) if t > 3.0 => {
            run.time_elapsed = 61.4;
            for line in ["JAMMER DESTROYED", "+8 HP SIGNAL SIPHON", "IMP DOWN", "5G OVERCLOCK ONLINE", "PING: 3 DEMONS MARKED"] {
                feed.toast(line, crate::ui_kit::BONE_TEXT);
            }
            true
        }
        (2, AppState::Playing) if t > 0.5 => {
            meta_shot(&mut commands, &dir, "01_daily_hud.png");
            true
        }
        (3, AppState::Playing) if t > 0.7 => {
            run.floor = FINAL_FLOOR;
            run.floors_cleared = FINAL_FLOOR - 1;
            run.floor_splits = vec![88.2, 210.4, 318.9, 450.1];
            run.time_elapsed = 571.3;
            run.kills = 84;
            run.jammers_destroyed = 6;
            run.sos_completed = 4;
            run.peak_speed = 27.4;
            run.max_bhop_chain = 6;
            complete_floor(&mut run, &mut next);
            true
        }
        (4, AppState::Victory) if t > 2.0 => {
            meta_shot(&mut commands, &dir, "02_daily_victory.png");
            true
        }
        (5, AppState::Victory) if t > 0.7 => {
            next.set(AppState::MainMenu);
            true
        }
        (6, AppState::MainMenu) if t > 1.0 => {
            crate::trials::start_time_trial(&mut run, &mut mods, &mut loadout, &mut trial, &mut next, HandsetSkin::UacOrange);
            true
        }
        (7, AppState::Playing) if t > 3.0 => {
            trial.elapsed = 9.1;
            goto_gate(0, &mut players);
            true
        }
        (8, AppState::Playing) if t > 1.2 => {
            meta_shot(&mut commands, &dir, "03_trial_hud.png");
            true
        }
        (9, AppState::Playing) if t > 0.5 && trial.next_gate < crate::trials::TRIAL_CHECKPOINTS + 1 => {
            trial.elapsed = trial.elapsed.max(12.0 * trial.next_gate as f32) + 0.4;
            goto_gate(trial.next_gate, &mut players);
            cfg.timer = 0.0;
            false
        }
        (9, AppState::Victory) if t > 2.0 => {
            meta_shot(&mut commands, &dir, "04_trial_finish.png");
            true
        }
        (10, AppState::Victory) if t > 1.5 => {
            exit.write(AppExit::Success);
            true
        }
        _ => false,
    };
    if advance {
        cfg.stage += 1;
        cfg.timer = 0.0;
    }
}

// ---------------------------------------------------------------------------
// SEGNALE_LEADERBOARD_SHOTS (Milestone 26)
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct LeaderboardShots {
    dir: String,
    stage: u32,
    timer: f32,
}

const SHOWCASE_CALLSIGNS: [&str; 25] = [
    "ZERO_BARS", "BOMBA64", "DOOMSCROLL", "5G-REAPER", "IMP_SLAYER", "DEADZONE", "ROAMER", "STATIC-9", "HELLPING", "NULLCARRIER",
    "BHOP_GOD", "UPLINK", "TOWERHUNT", "MARINE", "SIGNAL_LOST", "CACO-KING", "JAMMERX", "PACKETLOSS", "DIALTONE", "OVERCLOCK",
    "VOIDCALL", "AIRPLANE", "LOWBATT", "ROGUE_SIM", "LASTBAR",
];

/// Staged Daily board: 25 rows, mixed victories / deaths, verified entries.
pub fn showcase_daily_board() -> Vec<crate::leaderboard::DailyEntry> {
    SHOWCASE_CALLSIGNS
        .iter()
        .enumerate()
        .map(|(i, cs)| {
            let victory = i < 9;
            let floor = if victory { 5 + (8 - i as u32).min(3) / 2 } else { 4 - (i as u32 / 6).min(3) };
            crate::leaderboard::DailyEntry {
                rank: i as u32 + 1,
                callsign: cs.to_string(),
                verified: i % 3 != 2,
                victory,
                floor,
                time_secs: 380.0 + i as f64 * 37.3,
                peak_speed: 41.7 - i as f64 * 0.9,
                max_bhop_chain: 24u32.saturating_sub(i as u32),
                score: crate::leaderboard::daily_score(victory, floor, 120 - i as u32 * 3, 380.0 + i as f32 * 37.3),
            }
        })
        .collect()
}

/// Staged Time Trial board.
pub fn showcase_trial_board() -> Vec<crate::leaderboard::TrialEntry> {
    SHOWCASE_CALLSIGNS
        .iter()
        .enumerate()
        .map(|(i, cs)| {
            let t = 41.2 + i as f64 * 1.37;
            crate::leaderboard::TrialEntry {
                rank: i as u32 + 1,
                callsign: cs.to_string(),
                verified: i % 4 != 3,
                time_secs: t,
                splits: vec![t * 0.2, t * 0.44, t * 0.74, t],
                peak_speed: 52.4 - i as f64 * 0.8,
                max_bhop_chain: 31u32.saturating_sub(i as u32),
            }
        })
        .collect()
}

/// Main menu (signed in) -> Daily board -> Time Trial board -> callsign
/// editor -> offline fallback.
fn leaderboard_shots_tour(
    mut commands: Commands,
    time: Res<Time>,
    mut cfg: ResMut<LeaderboardShots>,
    state: Res<State<AppState>>,
    mut lb: ResMut<crate::leaderboard::LeaderboardState>,
    mut next: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
) {
    use crate::leaderboard::{Account, Board, LbTab};
    cfg.timer += time.delta_secs();
    let dir = cfg.dir.clone();
    let t = cfg.timer;
    let advance = match (cfg.stage, *state.get()) {
        (0, AppState::MainMenu) if t > 0.8 => {
            lb.account = Account::SignedIn { username: "bombatomica64".into() };
            true
        }
        (1, AppState::MainMenu) if t > 1.0 => {
            meta_shot(&mut commands, &dir, "01_main_menu.png");
            true
        }
        (2, AppState::MainMenu) if t > 0.7 => {
            next.set(AppState::Leaderboard);
            true
        }
        (3, AppState::Leaderboard) if t > 0.5 => {
            lb.daily = Board::Loaded(showcase_daily_board());
            lb.trial = Board::Loaded(showcase_trial_board());
            true
        }
        (4, AppState::Leaderboard) if t > 1.2 => {
            meta_shot(&mut commands, &dir, "02_leaderboard_daily.png");
            true
        }
        (5, AppState::Leaderboard) if t > 0.5 => {
            lb.tab = LbTab::TimeTrial;
            true
        }
        (6, AppState::Leaderboard) if t > 1.0 => {
            meta_shot(&mut commands, &dir, "03_leaderboard_trial.png");
            true
        }
        (7, AppState::Leaderboard) if t > 0.5 => {
            lb.editing = Some("BOMBA6".into());
            lb.notice = None;
            true
        }
        (8, AppState::Leaderboard) if t > 1.0 => {
            meta_shot(&mut commands, &dir, "04_callsign_edit.png");
            true
        }
        (9, AppState::Leaderboard) if t > 0.5 => {
            lb.editing = None;
            lb.notice = None;
            lb.tab = LbTab::Daily;
            lb.daily = Board::Offline;
            lb.account = Account::Offline;
            true
        }
        (10, AppState::Leaderboard) if t > 1.0 => {
            meta_shot(&mut commands, &dir, "05_leaderboard_offline.png");
            true
        }
        (11, AppState::Leaderboard) if t > 1.5 => {
            exit.write(AppExit::Success);
            true
        }
        _ => false,
    };
    if advance {
        cfg.stage += 1;
        cfg.timer = 0.0;
    }
}

// ---------------------------------------------------------------------------
// SEGNALE_LAYOUT_SHOTS (Milestone 27)
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct LayoutShots {
    dir: String,
    stage: u32,
    timer: f32,
}

/// Main menu (M&K, then pad prompts) -> leaderboard pages 1-3 (native
/// guest) -> pad callsign editor -> App Store -> HUD (pad prompts).
#[allow(clippy::too_many_arguments)]
fn layout_shots_tour(
    mut commands: Commands,
    time: Res<Time>,
    mut cfg: ResMut<LayoutShots>,
    state: Res<State<AppState>>,
    mut lb: ResMut<crate::leaderboard::LeaderboardState>,
    mut pad: ResMut<crate::gamepad::GamepadInput>,
    (mut run, mut mods): (ResMut<RunStats>, ResMut<PlayerModifiers>),
    mut players: Query<&mut Player>,
    mut next: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
) {
    use crate::leaderboard::{Account, Board};
    cfg.timer += time.delta_secs();
    for mut p in &mut players {
        p.invuln_timer = 999.0;
        p.hp = p.max_hp;
    }
    let dir = cfg.dir.clone();
    let t = cfg.timer;
    // No real pad is plugged in: `active` stays as staged (see `update_gamepad_input`).
    let mut set_pad = |on: bool| {
        if pad.active != on {
            pad.active = on;
        }
    };
    let advance = match (cfg.stage, *state.get()) {
        (0, AppState::MainMenu) if t > 1.5 => {
            meta_shot(&mut commands, &dir, "01_main_menu.png");
            true
        }
        (1, AppState::MainMenu) if t > 0.5 => {
            set_pad(true);
            true
        }
        (2, AppState::MainMenu) if t > 0.8 => {
            meta_shot(&mut commands, &dir, "02_main_menu_pad.png");
            true
        }
        (3, AppState::MainMenu) if t > 0.5 => {
            set_pad(false);
            next.set(AppState::Leaderboard);
            true
        }
        (4, AppState::Leaderboard) if t > 0.5 => {
            lb.account = Account::Guest { auth_enabled: true };
            lb.daily = Board::Loaded(showcase_daily_board());
            lb.trial = Board::Loaded(showcase_trial_board());
            true
        }
        (5, AppState::Leaderboard) if t > 1.0 => {
            meta_shot(&mut commands, &dir, "03_leaderboard_p1.png");
            true
        }
        (6, AppState::Leaderboard) if t > 0.4 => {
            lb.turn_page(1);
            true
        }
        (7, AppState::Leaderboard) if t > 0.8 => {
            meta_shot(&mut commands, &dir, "04_leaderboard_p2.png");
            true
        }
        (8, AppState::Leaderboard) if t > 0.4 => {
            lb.turn_page(1);
            true
        }
        (9, AppState::Leaderboard) if t > 0.8 => {
            meta_shot(&mut commands, &dir, "05_leaderboard_p3.png");
            true
        }
        (10, AppState::Leaderboard) if t > 0.4 => {
            set_pad(true);
            lb.page = 0;
            lb.editing = Some("BOMBA6".into());
            true
        }
        (11, AppState::Leaderboard) if t > 0.8 => {
            meta_shot(&mut commands, &dir, "06_leaderboard_pad_callsign.png");
            true
        }
        (12, AppState::Leaderboard) if t > 0.4 => {
            set_pad(false);
            lb.editing = None;
            crate::state::start_run(&mut run, &mut mods, &mut next, 0x5EED_0027);
            true
        }
        (13, AppState::Playing) if t > 2.0 => {
            complete_floor(&mut run, &mut next);
            true
        }
        (14, AppState::UpgradeSelect) if t > 1.2 => {
            meta_shot(&mut commands, &dir, "07_upgrades.png");
            true
        }
        (15, AppState::UpgradeSelect) if t > 0.4 => {
            set_pad(true);
            true
        }
        (16, AppState::UpgradeSelect) if t > 0.8 => {
            meta_shot(&mut commands, &dir, "08_upgrades_pad.png");
            true
        }
        (17, AppState::UpgradeSelect) if t > 0.3 => {
            next.set(AppState::Playing);
            true
        }
        (18, AppState::Playing) if t > 1.5 => {
            meta_shot(&mut commands, &dir, "09_hud_pad.png");
            true
        }
        (19, AppState::Playing) if t > 1.5 => {
            exit.write(AppExit::Success);
            true
        }
        _ => false,
    };
    if advance {
        cfg.stage += 1;
        cfg.timer = 0.0;
    }
}

// ---------------------------------------------------------------------------
// SEGNALE_TOUCH_SHOTS (Milestone 37)
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct TouchShots {
    dir: String,
    stage: u32,
    timer: f32,
}

/// Main menu -> Settings (both pages) -> a run with the touch HUD at rest,
/// then with virtual fingers (real `TouchInput` messages through the whole
/// router) -> Pause.
#[allow(clippy::too_many_arguments)]
fn touch_shots_tour(
    mut commands: Commands,
    time: Res<Time>,
    mut cfg: ResMut<TouchShots>,
    state: Res<State<AppState>>,
    (mut run, mut mods, mut tab): (ResMut<RunStats>, ResMut<PlayerModifiers>, ResMut<crate::meta_ui::SettingsTab>),
    touch: Res<crate::touch::TouchInput>,
    windows: Query<Entity, With<bevy::window::PrimaryWindow>>,
    mut fingers: MessageWriter<bevy::input::touch::TouchInput>,
    mut players: Query<&mut Player>,
    mut next: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
    mut lb: ResMut<crate::leaderboard::LeaderboardState>,
) {
    use crate::hud::MenuAction;
    use bevy::input::touch::{TouchInput as Finger, TouchPhase};
    cfg.timer += time.delta_secs();
    for mut p in &mut players {
        p.invuln_timer = 999.0;
        p.hp = p.max_hp;
    }
    let dir = cfg.dir.clone();
    let t = cfg.timer;
    let window = windows.single().unwrap_or(Entity::PLACEHOLDER);
    let mut finger = |id: u64, phase: TouchPhase, position: Vec2| {
        fingers.write(Finger { phase, position, window, force: None, id });
    };
    let layout = &touch.layout;
    let fire = layout.button(crate::touch::TouchButton::Fire).map_or(Vec2::ZERO, |b| b.center);
    let advance = match (cfg.stage, *state.get()) {
        (0, AppState::MainMenu) if t > 1.5 => {
            meta_shot(&mut commands, &dir, "01_main_menu_touch.png");
            true
        }
        (1, AppState::MainMenu) if t > 0.5 => {
            next.set(AppState::Settings);
            true
        }
        (2, AppState::Settings) if t > 1.2 => {
            meta_shot(&mut commands, &dir, "02_settings_general.png");
            true
        }
        (3, AppState::Settings) if t > 0.5 => {
            *tab = crate::meta_ui::SettingsTab::Touch;
            true
        }
        (4, AppState::Settings) if t > 0.8 => {
            meta_shot(&mut commands, &dir, "03_settings_touch.png");
            true
        }
        (5, AppState::Settings) if t > 0.5 => {
            next.set(AppState::MainMenu);
            true
        }
        (6, AppState::MainMenu) if t > 0.5 => {
            crate::state::start_run(&mut run, &mut mods, &mut next, 1234);
            true
        }
        (7, AppState::Playing) if t > 2.5 => {
            meta_shot(&mut commands, &dir, "04_touch_hud_rest.png");
            true
        }
        (8, AppState::Playing) if t > 0.5 => {
            let stick = layout.stick_rest + Vec2::new(10.0, -10.0);
            finger(1, TouchPhase::Started, stick);
            finger(2, TouchPhase::Started, fire);
            true
        }
        (9, AppState::Playing) if t > 0.1 => {
            let stick = layout.stick_rest + Vec2::new(10.0, -10.0) + Vec2::new(0.62, -0.78) * layout.stick_radius * 0.95;
            finger(1, TouchPhase::Moved, stick);
            finger(2, TouchPhase::Moved, fire + Vec2::new(-14.0, -6.0));
            true
        }
        (10, AppState::Playing) if t > 0.12 => {
            meta_shot(&mut commands, &dir, "05_touch_hud_action.png");
            true
        }
        (11, AppState::Playing) if t > 0.3 => {
            finger(1, TouchPhase::Ended, layout.stick_rest);
            finger(2, TouchPhase::Ended, fire);
            true
        }
        // States frame: `touch_shots_force` holds the cooldowns / bars / tower
        // through stages 12-13; a one-frame virtual tap latches AUTO-BHOP.
        (12, AppState::Playing) if t > 0.3 => {
            if let Some(pill) = layout.button(crate::touch::TouchButton::AutoBhop) {
                finger(3, TouchPhase::Started, pill.center);
                finger(3, TouchPhase::Ended, pill.center);
            }
            true
        }
        (13, AppState::Playing) if t > 0.6 => {
            meta_shot(&mut commands, &dir, "07_touch_hud_states.png");
            true
        }
        (14, AppState::Playing) if t > 0.3 => {
            next.set(AppState::Paused);
            true
        }
        (15, AppState::Paused) if t > 1.0 => {
            meta_shot(&mut commands, &dir, "06_pause_touch.png");
            true
        }
        (16, AppState::Paused) if t > 0.4 => {
            next.set(AppState::Leaderboard);
            true
        }
        (17, AppState::Leaderboard) if t > 0.8 => {
            // Open the callsign editor and grow the callsign by one character
            // (the strip's NEXT / `>` switches, as a tap would).
            lb.pending.push(MenuAction::LbCallsign);
            true
        }
        (18, AppState::Leaderboard) if t > 0.3 => {
            lb.pending.push(MenuAction::LbEdit(crate::leaderboard::CallsignEdit::Add));
            lb.pending.push(MenuAction::LbEdit(crate::leaderboard::CallsignEdit::Next));
            true
        }
        (19, AppState::Leaderboard) if t > 0.8 => {
            meta_shot(&mut commands, &dir, "08_leaderboard_touch_editor.png");
            true
        }
        (20, _) if t > 1.0 => {
            exit.write(AppExit::Success);
            true
        }
        _ => false,
    };
    if advance {
        cfg.stage += 1;
        cfg.timer = 0.0;
    }
}

/// Touch tour states frame (stages 12-13): mid-cooldown DASH / PUNCH / PING /
/// FLASH, 5 bars (5G READY), and the tower in reach (SOS), held every frame
/// after the signal systems so the touch HUD draws them.
fn touch_shots_force(
    cfg: Res<TouchShots>,
    mods: Res<PlayerModifiers>,
    mut signal: ResMut<crate::signal::SignalState>,
    mut apps: ResMut<PhoneApps>,
    mut players: Query<&mut Player>,
) {
    if !(12..=13).contains(&cfg.stage) {
        return;
    }
    signal.bars = 5;
    signal.near_tower = true;
    apps.overload_cooldown = 0.0;
    apps.ping_cooldown = crate::apps::ping_cooldown(&mods) * 0.7;
    apps.flash_cooldown = crate::phone_combat::flash_cooldown(&mods) * 0.35;
    apps.punch_cooldown = crate::phone_combat::PUNCH_COOLDOWN * 0.55;
    for mut p in &mut players {
        p.dash_cooldown = crate::player::DASH_COOLDOWN * mods.dash_cooldown_mult * 0.45;
    }
}

// ---------------------------------------------------------------------------
// SEGNALE_COMPENDIUM_SHOTS (Milestone 21)
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct CompendiumShots {
    dir: String,
    stage: u32,
    timer: f32,
}

/// Main menu with `MARS7` armed -> Bestiary (Carrier Daemon, idle + attack preview) -> Armory (Mortar).
#[allow(clippy::too_many_arguments)]
fn compendium_shots_tour(
    mut commands: Commands,
    time: Res<Time>,
    mut cfg: ResMut<CompendiumShots>,
    state: Res<State<AppState>>,
    mut seed: ResMut<crate::compendium::CustomSeedState>,
    mut comp: ResMut<crate::compendium::CompendiumState>,
    mut next: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
) {
    use crate::compendium::ExhibitId;
    cfg.timer += time.delta_secs();
    let dir = cfg.dir.clone();
    let t = cfg.timer;
    let advance = match (cfg.stage, *state.get()) {
        (0, AppState::MainMenu) if t > 1.0 => {
            seed.code = "MARS7".into();
            seed.lock();
            true
        }
        (1, AppState::MainMenu) if t > 1.0 => {
            meta_shot(&mut commands, &dir, "01_main_menu_seed.png");
            true
        }
        (2, AppState::MainMenu) if t > 0.7 => {
            comp.select(ExhibitId::CarrierDaemon);
            next.set(AppState::Compendium);
            true
        }
        (3, AppState::Compendium) if t > 2.5 => {
            comp.yaw = 0.35;
            true
        }
        (4, AppState::Compendium) if t > 0.15 => {
            meta_shot(&mut commands, &dir, "02_bestiary_boss.png");
            true
        }
        (5, AppState::Compendium) if t > 0.5 => {
            // Milestone 36: the live attack-preview bar mid barrage telegraph.
            comp.yaw = 0.35;
            comp.request_attack_preview();
            true
        }
        (6, AppState::Compendium) if t > 0.4 => {
            meta_shot(&mut commands, &dir, "02b_bestiary_attack_preview.png");
            true
        }
        (7, AppState::Compendium) if t > 1.6 => {
            comp.select(ExhibitId::Mortar);
            true
        }
        (8, AppState::Compendium) if t > 2.0 => {
            comp.yaw = 1.2;
            true
        }
        (9, AppState::Compendium) if t > 0.15 => {
            meta_shot(&mut commands, &dir, "03_armory_mortar.png");
            true
        }
        (10, _) if t > 1.5 => {
            exit.write(AppExit::Success);
            true
        }
        _ => false,
    };
    if advance {
        cfg.stage += 1;
        cfg.timer = 0.0;
    }
}

// ---------------------------------------------------------------------------
// SEGNALE_POSE_SHOTS (Milestone 36): Bestiary animation pose sheet
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct PoseShots {
    dir: String,
    stage: u32,
    timer: f32,
}

/// The held poses of one demon on the pose sheet: `(file tag, animation input)`.
pub fn pose_sheet(kind: EnemyKind) -> Vec<(&'static str, crate::enemies::EnemyAnimInput)> {
    use crate::enemies::{apply_attack_preview, attack_preview_lead, EnemyAnimInput, ATTACK_ANIM_SECS};
    let lead = attack_preview_lead(kind);
    let at = |t: f32| {
        let mut a = EnemyAnimInput::default();
        apply_attack_preview(kind, t, &mut a);
        a
    };
    let mut poses = vec![("idle", EnemyAnimInput::default()), ("windup", at(lead * 0.98))];
    if kind == EnemyKind::PhaseStalker {
        // Blink coil (above), then the ranged wind-up and both halves of the slash.
        poses.push(("ranged_windup", EnemyAnimInput { windup: 1.0, ..default() }));
        poses.push(("slash_raise", at(lead + ATTACK_ANIM_SECS * 0.2)));
        poses.push(("slash_sweep", at(lead + ATTACK_ANIM_SECS * 0.45)));
    } else {
        poses.push(("release", at(lead + ATTACK_ANIM_SECS * 0.14)));
    }
    if matches!(kind, EnemyKind::Imp | EnemyKind::HellBaron) {
        poses.push(("melee_raise", EnemyAnimInput { attack_anim: 0.8, attack_lunge: true, ..default() }));
        poses.push(("melee_sweep", EnemyAnimInput { attack_anim: 0.55, attack_lunge: true, ..default() }));
    }
    poses.push(("stun", EnemyAnimInput { stunned: true, ..default() }));
    poses.push(("stride", EnemyAnimInput { speed_ratio: 1.0, stride_phase: std::f32::consts::FRAC_PI_2, enraged: true, ..default() }));
    poses
}

/// Every demon on the Bestiary turntable, frozen at each pose of
/// [`pose_sheet`] from a front 3/4 and a side view:
/// `<n>_<demon>_<pose>_<front|side>.png`, then exits.
#[allow(clippy::too_many_arguments)]
fn pose_shots_tour(
    mut commands: Commands,
    time: Res<Time>,
    mut cfg: ResMut<PoseShots>,
    state: Res<State<AppState>>,
    mut comp: ResMut<crate::compendium::CompendiumState>,
    mut next: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
) {
    use crate::compendium::{ExhibitId, ExhibitPoseOverride};
    cfg.timer += time.delta_secs();
    if *state.get() != AppState::Compendium {
        if cfg.timer > 1.0 {
            comp.select(ExhibitId::Imp);
            next.set(AppState::Compendium);
            cfg.timer = 0.0;
        }
        return;
    }
    // Flat shot list: demon x pose x view.
    let mut n = cfg.stage as usize;
    for id in ExhibitId::BESTIARY {
        let Some(kind) = id.enemy_kind() else { continue };
        let poses = pose_sheet(kind);
        if n >= poses.len() * 2 {
            n -= poses.len() * 2;
            continue;
        }
        let (tag, input) = poses[n / 2];
        let (view, yaw) = if n.is_multiple_of(2) { ("front", 0.3) } else { ("side", 1.25) };
        if comp.current() != id {
            comp.select(id);
        }
        comp.yaw = yaw;
        commands.insert_resource(ExhibitPoseOverride(input));
        if cfg.timer > 0.9 {
            let name = format!("{}_{}_{tag}_{view}.png", kind.index() + 1, id.short().to_lowercase());
            meta_shot(&mut commands, &cfg.dir, &name);
            cfg.stage += 1;
            cfg.timer = 0.0;
        }
        return;
    }
    if cfg.timer > 1.5 {
        exit.write(AppExit::Success);
    }
}

// ---------------------------------------------------------------------------
// SEGNALE_TURNTABLE_FRAMES — 360° Bestiary turntable sequence for video export
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct TurntableFrames {
    dir: String,
    frame: u32,
    total: u32,
    settle: u32,
    entered: bool,
}

#[allow(clippy::too_many_arguments)]
fn turntable_frames_tour(
    mut commands: Commands,
    mut cfg: ResMut<TurntableFrames>,
    state: Res<State<AppState>>,
    mut comp: ResMut<crate::compendium::CompendiumState>,
    mut next: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
) {
    use crate::compendium::ExhibitId;
    if *state.get() != AppState::Compendium {
        if !cfg.entered && *state.get() == AppState::MainMenu {
            comp.select(ExhibitId::HellBaron);
            comp.yaw = 0.0;
            next.set(AppState::Compendium);
            cfg.entered = true;
            cfg.settle = 0;
        }
        return;
    }
    if comp.current() != ExhibitId::HellBaron {
        comp.select(ExhibitId::HellBaron);
    }
    if cfg.frame >= cfg.total {
        cfg.settle += 1;
        if cfg.settle > 6 {
            exit.write(AppExit::Success);
        }
        return;
    }
    let frac = cfg.frame as f32 / cfg.total as f32;
    let animate = std::env::var("SEGNALE_TURNTABLE_ANIMATE").is_ok_and(|v| v == "1");
    let yaw = if animate {
        // Choreographed 5-second showcase:
        // 0..36%: slow front 3/4 sweep (idle breathing + pec flex + jaw snarl)
        // 36..64%: hold front 3/4 (roar wind-up with gaping mouth + arms raised -> hellfire slam)
        // 64..100%: full spin showing side & back (walking stride + glowing molten spine)
        if frac < 0.36 {
            let u = frac / 0.36;
            -0.30 + 0.80 * u
        } else if frac < 0.64 {
            let u = (frac - 0.36) / 0.28;
            0.50 - 0.35 * u
        } else {
            let u = (frac - 0.64) / 0.36;
            0.15 + (std::f32::consts::TAU - 0.45) * u
        }
    } else {
        frac * std::f32::consts::TAU
    };
    comp.yaw = yaw;
    if animate {
        let sim_t = cfg.frame as f32 / 24.0;
        let mut input = crate::enemies::EnemyAnimInput { time: sim_t, ..default() };
        if (0.36..0.54).contains(&frac) {
            input.windup = ((frac - 0.36) / 0.18).clamp(0.0, 1.0);
        } else if (0.54..0.64).contains(&frac) {
            input.attack_anim = (1.0 - (frac - 0.54) / 0.10).clamp(0.0, 1.0);
        } else if frac >= 0.64 {
            let u = (frac - 0.64) / 0.36;
            input.speed_ratio = (u * 4.0).min(1.0);
            input.stride_phase = u * std::f32::consts::TAU * 2.5;
        }
        commands.insert_resource(crate::compendium::ExhibitPoseOverride(input));
    }
    cfg.settle += 1;
    // Let the turntable render the updated yaw before capturing (extra settle on frame 0).
    let wait = if cfg.frame == 0 { 8 } else { 3 };
    if cfg.settle >= wait {
        let name = format!("frame_{:03}.png", cfg.frame);
        meta_shot(&mut commands, &cfg.dir, &name);
        cfg.frame += 1;
        cfg.settle = 0;
    }
}

// ---------------------------------------------------------------------------
// SEGNALE_MODEL_SHOTS — dedicated 3D models showcase (guns + 7 enemies + pylon)
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct ModelShots {
    dir: String,
    stage: u32,
    timer: f32,
}

#[derive(Component)]
struct ModelShowcaseProp;

fn model_shots_autostart(
    mut run: ResMut<RunStats>,
    mut mods: ResMut<PlayerModifiers>,
    mut next: ResMut<NextState<AppState>>,
) {
    crate::state::start_run(&mut run, &mut mods, &mut next, 1234);
}

fn model_shots_resume_playing(mut next: ResMut<NextState<AppState>>) {
    next.set(AppState::Playing);
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn model_shots_tour(
    mut commands: Commands,
    time: Res<Time>,
    mut cfg: ResMut<ModelShots>,
    grid: Option<Res<LevelGrid>>,
    mut player: Query<(&mut Player, &mut Transform)>,
    (mut ws, mut run, mut next): (ResMut<WeaponState>, ResMut<RunStats>, ResMut<NextState<AppState>>),
    ea: Res<EnemyAssets>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    existing_enemies: Query<Entity, With<Enemy>>,
    existing_pylons: Query<Entity, With<BossPylon>>,
    showcase_props: Query<Entity, With<ModelShowcaseProp>>,
    mut bosses: Query<(Entity, &mut Enemy, &mut BossState)>,
    mut vms: Query<&mut Visibility, Or<(With<WeaponViewmodel>, With<PhoneViewmodel>)>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(grid) = grid else { return };
    cfg.timer += time.delta_secs();
    if let Ok((mut p, _)) = player.single_mut() {
        p.invuln_timer = 999.0;
        p.hp = p.max_hp;
        p.ammo_shells = p.max_shells;
        p.ammo_plasma = p.max_plasma;
        p.ammo_rockets = p.max_rockets;
    }
    let dir = cfg.dir.clone();
    let snap = |commands: &mut Commands, name: &str| {
        let path = format!("{dir}/{name}");
        info!("dev: model showcase -> {path}");
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    };
    let mut place_world = |pos: Vec3, look_at: Vec3| {
        if let Ok((mut p, mut tf)) = player.single_mut() {
            tf.translation = pos;
            let d = look_at - pos;
            p.yaw = yaw_facing(Vec2::new(d.x, d.z));
            let eye = crate::player::PLAYER_EYE_HEIGHT;
            p.pitch = (d.y - eye).atan2(Vec2::new(d.x, d.z).length()).clamp(-1.2, 1.2);
            p.velocity = Vec3::ZERO;
        }
    };
    let clear_stage = |commands: &mut Commands| {
        for e in &existing_enemies {
            commands.entity(e).try_despawn();
        }
        for e in &existing_pylons {
            commands.entity(e).try_despawn();
        }
        for e in &showcase_props {
            commands.entity(e).try_despawn();
        }
    };
    let atrium_anchor = || {
        // Use the open west edge of the Signal Atrium (same clear corridor as
        // `combat.png`, unobstructed by atrium pillars or the tower pedestal).
        let from = grid.rooms[0].min;
        let mut start = grid.cell_center(from);
        start.y = sample_floor_height(&grid, start.x, start.z).unwrap_or(0.0);
        start
    };
    let t = cfg.timer;
    let advance = match cfg.stage {
        // Stage 0: settle in lit atrium with Shotgun equipped.
        0 if t > 2.5 => {
            commands.insert_resource(DevFreezeAi);
            clear_stage(&mut commands);
            let start = atrium_anchor();
            place_world(start, start + Vec3::new(0.0, 1.5, 10.0));
            ws.current = Weapon::Shotgun;
            ws.previous = Weapon::Shotgun;
            ws.swap_timer = 0.0;
            true
        }
        1 if t > 1.2 => {
            snap(&mut commands, "01_gun_shotgun.png");
            true
        }
        2 if t > 0.6 => {
            ws.current = Weapon::Plasma;
            ws.previous = Weapon::Plasma;
            ws.swap_timer = 0.0;
            true
        }
        3 if t > 1.0 => {
            snap(&mut commands, "02_gun_plasma.png");
            true
        }
        4 if t > 0.6 => {
            ws.current = Weapon::Rocket;
            ws.previous = Weapon::Rocket;
            ws.swap_timer = 0.0;
            true
        }
        5 if t > 1.0 => {
            snap(&mut commands, "03_gun_rocket.png");
            true
        }
        // Stage 6: Close-up lit gallery of Classic 4 Enemies (Imp, Cacodemon, Jammer Fiend, Hell Baron).
        6 if t > 0.6 => {
            clear_stage(&mut commands);
            for mut v in &mut vms {
                *v = Visibility::Hidden;
            }
            let start = atrium_anchor();
            let fwd = Vec3::Z;
            let side = Vec3::X;
            let floor = grid.floor;
            for (kind, dist, lat, y_off) in [
                (EnemyKind::Imp, 4.7, -0.75, 0.0),
                (EnemyKind::Cacodemon, 5.2, 0.35, 2.35),
                (EnemyKind::JammerFiend, 5.3, 0.85, 0.0),
                (EnemyKind::HellBaron, 6.2, 2.55, 0.0),
            ] {
                let mut pos = start + fwd * dist + side * lat;
                pos.y = sample_floor_height(&grid, pos.x, pos.z).unwrap_or(0.0) + 0.05 + y_off;
                let e = spawn_enemy(&mut commands, &ea, &mut materials, kind, pos, floor, true);
                let to = start - pos;
                commands.entity(e).insert(Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw_facing(Vec2::new(to.x, to.z)))));
            }
            // Neutral showcase fill light so geometry & materials read crisply.
            commands.spawn((
                ModelShowcaseProp,
                PointLight { color: Color::srgb(1.0, 0.96, 0.92), intensity: 1_200_000.0, range: 18.0, shadow_maps_enabled: false, ..default() },
                Transform::from_translation(start + fwd * 2.4 + side * 1.5 + Vec3::Y * 3.8),
            ));
            place_world(start, start + fwd * 5.6 + side * 1.7 + Vec3::Y * 1.55);
            true
        }
        7 if t > 1.2 => {
            snap(&mut commands, "04_enemies_classic.png");
            true
        }
        // Stage 8: Close-up lit gallery of Phase Stalker, Relay Sniper, and Shield Pylon.
        8 if t > 0.6 => {
            clear_stage(&mut commands);
            let start = atrium_anchor();
            let fwd = Vec3::Z;
            let side = Vec3::X;
            let floor = grid.floor;
            for (kind, dist, lat) in [
                (EnemyKind::PhaseStalker, 4.5, -0.35),
                (EnemyKind::RelaySniper, 5.1, 1.35),
            ] {
                let mut pos = start + fwd * dist + side * lat;
                pos.y = sample_floor_height(&grid, pos.x, pos.z).unwrap_or(0.0) + 0.05;
                let e = spawn_enemy(&mut commands, &ea, &mut materials, kind, pos, floor, true);
                let to = start - pos;
                commands.entity(e).insert(Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw_facing(Vec2::new(to.x, to.z)))));
            }
            // Spawn a Boss off to the far right (out of frame) as tether anchor, and a Shield Pylon up close.
            let boss_pos = start + fwd * 6.0 + side * 14.0;
            let be = spawn_enemy(&mut commands, &ea, &mut materials, EnemyKind::CarrierDaemon, boss_pos, FINAL_FLOOR, false);
            let mut pylon_pos = start + fwd * 5.0 + side * 3.2;
            pylon_pos.y = sample_floor_height(&grid, pylon_pos.x, pylon_pos.z).unwrap_or(0.0);
            spawn_pylon(&mut commands, &ea, pylon_pos, be, FINAL_FLOOR);
            commands.spawn((
                ModelShowcaseProp,
                PointLight { color: Color::srgb(0.95, 0.96, 1.0), intensity: 1_200_000.0, range: 18.0, shadow_maps_enabled: false, ..default() },
                Transform::from_translation(start + fwd * 2.2 + side * 1.4 + Vec3::Y * 3.6),
            ));
            place_world(start, start + fwd * 4.9 + side * 1.35 + Vec3::Y * 1.45);
            true
        }
        9 if t > 1.2 => {
            snap(&mut commands, "05_enemies_advanced_pylon.png");
            true
        }
        // Stage 10: Close-up hero shot of The Carrier Daemon Boss (unshielded) in neutral light.
        10 if t > 0.6 => {
            clear_stage(&mut commands);
            let start = atrium_anchor();
            let fwd = Vec3::Z;
            let side = Vec3::X;
            let mut pos = start + fwd * 6.8 + side * 1.2;
            pos.y = sample_floor_height(&grid, pos.x, pos.z).unwrap_or(0.0) + 0.05;
            let e = spawn_enemy(&mut commands, &ea, &mut materials, EnemyKind::CarrierDaemon, pos, FINAL_FLOOR, false);
            let to = start - pos;
            commands.entity(e).insert(Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw_facing(Vec2::new(to.x, to.z)))));
            commands.spawn((
                ModelShowcaseProp,
                PointLight { color: Color::srgb(1.0, 0.94, 0.9), intensity: 1_800_000.0, range: 20.0, shadow_maps_enabled: false, ..default() },
                Transform::from_translation(start + fwd * 3.0 + side * 0.8 + Vec3::Y * 4.5),
            ));
            place_world(start, pos + Vec3::Y * 2.35);
            true
        }
        11 if t > 1.2 => {
            snap(&mut commands, "06_boss_closeup.png");
            true
        }
        // Stage 12: Jump to Floor 5 Obsidian Core (real lighting!) to check Boss Shield + Pylons + Sniper + Stalker + Signal-Mortar contrast.
        12 if t > 0.6 => {
            run.floor = FINAL_FLOOR;
            next.set(AppState::UpgradeSelect);
            true
        }
        _ if cfg.stage == 13 && grid.floor != FINAL_FLOOR => {
            next.set(AppState::Playing);
            false
        }
        13 if t > 2.0 && grid.floor == FINAL_FLOOR => {
            clear_stage(&mut commands);
            for mut v in &mut vms {
                *v = Visibility::Inherited;
            }
            let start = boss_arena_point(&grid, 0.0, 0.0);
            for (kind, dist, lat) in [
                (EnemyKind::CarrierDaemon, 10.5, 0.4),
                (EnemyKind::PhaseStalker, 5.5, -1.5),
                (EnemyKind::RelaySniper, 8.2, 2.7),
            ] {
                let pos = boss_arena_point(&grid, dist, lat) + Vec3::Y * 0.05;
                let e = spawn_enemy(&mut commands, &ea, &mut materials, kind, pos, FINAL_FLOOR, kind != EnemyKind::CarrierDaemon);
                let to = start - pos;
                commands.entity(e).insert(Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw_facing(Vec2::new(to.x, to.z)))));
            }
            place_world(start, boss_arena_point(&grid, 11.0, 0.8).with_y(2.8));
            ws.current = Weapon::Rocket;
            ws.previous = Weapon::Rocket;
            ws.swap_timer = 0.0;
            true
        }
        14 if t > 0.8 => {
            if let Ok((be, mut e, mut st)) = bosses.single_mut() {
                e.hp = e.max_hp * PHASE1_THRESHOLD;
                st.phase = BossPhase::Shielded1;
                st.raise_grace = 0.5;
                for (dist, lat) in [(6.2, -3.2), (8.8, 4.8)] {
                    spawn_pylon(&mut commands, &ea, boss_arena_point(&grid, dist, lat), be, FINAL_FLOOR);
                }
            }
            true
        }
        15 if t > 1.5 => {
            snap(&mut commands, "07_floor5_obsidian_contrast.png");
            true
        }
        16 if t > 1.0 => {
            exit.write(AppExit::Success);
            true
        }
        _ => false,
    };
    if advance {
        cfg.stage += 1;
        cfg.timer = 0.0;
    }
}

// ---------------------------------------------------------------------------
// SEGNALE_M31_SHOTS (Milestone 31)
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct M31Shots {
    dir: String,
    stage: u32,
    timer: f32,
    /// Style HUD pose re-staged every frame until the next shot is taken.
    hold: Option<StyleStage>,
    /// Frameless HUD moment re-staged every frame (envelopes and toast
    /// timers would otherwise run out before the shot).
    hud: Option<HudStage>,
}

/// A frozen frameless-HUD moment for a screenshot.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HudStage {
    /// Callouts at every age, a kill pop, critical HP, a dry magazine.
    FeedLowHp,
    /// SOS uplink running: alert hairlines, uplink gauge, center alert.
    DemonRush,
}

/// A frozen style meter moment for a screenshot.
#[derive(Clone, Copy)]
struct StyleStage {
    points: f32,
    pop: f32,
    action_pop: f32,
    hit_shake: f32,
    feed: [Option<(&'static str, f32)>; crate::style::FEED_LINES],
}

impl StyleStage {
    fn at(points: f32, feed: [(&'static str, f32); 2]) -> Self {
        StyleStage { points, pop: 0.0, action_pop: 0.0, hit_shake: 0.0, feed: [Some(feed[0]), Some(feed[1]), None] }
    }

    /// Pin the meter to this moment (the envelopes would otherwise decay away).
    fn apply(&self, meter: &mut crate::style::StyleMeter) {
        meter.points = self.points;
        meter.idle = 0.0;
        meter.pop = self.pop;
        meter.action_pop = self.action_pop;
        meter.hit_shake = self.hit_shake;
        meter.feed = self.feed;
        meter.peak = meter.rank();
    }
}

/// Milestone 31 tour: `01_style_6g_props.png` (the floating SS / 6G emblem at
/// rest + a CRT desk beside a UPS rack in a wide hall),
/// `01b_style_a_action_pulse.png` (A / 5G mid action pulse),
/// `01c_style_hit_glitch.png` (the take-hit glitch shake),
/// `02_ups_chain_blast.png` (the rack detonating, the CRT shattered, SSS / 6G+
/// mid rank-up slam), `04_hud_feed_low_hp.png` / `05_hud_demon_rush.png` (the
/// frameless HUD under fire and during the SOS uplink),
/// `03_trial_signal_ghost.png` (the PB Signal Ghost running ahead on the Time
/// Trial with its delta).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn m31_shots_tour(
    mut commands: Commands,
    time: Res<Time>,
    mut cfg: ResMut<M31Shots>,
    state: Res<State<AppState>>,
    grid: Option<Res<LevelGrid>>,
    (mut run, mut mods, mut loadout, mut trial): (ResMut<RunStats>, ResMut<PlayerModifiers>, ResMut<RunLoadout>, ResMut<crate::trials::TimeTrialState>),
    (mut meter, mut ghost, props): (ResMut<crate::style::StyleMeter>, ResMut<crate::trials::TrialGhostStore>, Option<Res<crate::props::PropAssets>>),
    (mut feed, mut pulse, mut ext): (ResMut<crate::fx::HudFeed>, ResMut<crate::hud_fx::HudPulse>, ResMut<crate::extraction::ExtractionState>),
    mut players: Query<(&mut Player, &mut Transform)>,
    mut racks: Query<&mut crate::props::UpsRack>,
    mut next: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
    mut store: Option<ResMut<ProfileStore>>,
) {
    cfg.timer += time.delta_secs();
    for (mut p, _) in &mut players {
        p.invuln_timer = 999.0;
        p.hp = p.max_hp;
    }
    let dir = cfg.dir.clone();
    let t = cfg.timer;
    if let Some(hold) = cfg.hold {
        hold.apply(&mut meter);
    }
    match cfg.hud {
        Some(HudStage::FeedLowHp) => {
            use crate::fx::{Toast, TOAST_SECONDS};
            // Newest last: one snapping in, two holding, one fading out.
            let toast = |text: &str, color: Color, age: f32| Toast { text: text.to_string(), color, timer: TOAST_SECONDS - age };
            feed.toasts = vec![
                toast("FATALITY // STATIC IMP", Color::srgb(1.0, 0.3, 0.25), TOAST_SECONDS - 0.3),
                toast("SMS // CARRIER: YOUR PLAN EXPIRES TODAY", Color::srgb(0.3, 0.95, 1.0), 1.9),
                toast("UPS DETONATION // EMP BURST", Color::srgb(1.0, 0.3, 0.25), 0.9),
                toast("+ STATIC IMP DOWN", Color::srgb(1.0, 0.55, 0.35), 0.11),
            ];
            run.kills = 7;
            pulse.stats[0] = 0.85;
            for (mut p, _) in &mut players {
                p.hp = 18.0;
                p.ammo_shells = 0;
            }
        }
        Some(HudStage::DemonRush) => {
            // Milestone 32 free-roam uplink: the live proximity rate at the
            // player's spot (the staged hall sits away from the tower).
            let dist = match (grid.as_deref(), players.iter().next()) {
                (Some(g), Some((_, tf))) => {
                    let tw = g.tower_world();
                    Vec2::new(tf.translation.x - tw.x, tf.translation.z - tw.z).length()
                }
                _ => 20.0,
            };
            let rate = crate::extraction::proximity_upload_rate(dist, false);
            let in_ring = dist <= crate::signal::TOWER_RING_RADIUS;
            *ext = crate::extraction::ExtractionState::Uploading { progress: 0.42, duration: 30.0, in_ring, rate, jammed: false, wave_timer: 99.0, baron_spawned: true, boss_hold: false };
            feed.alert("WARNING: HELL BARON INBOUND!", Color::srgb(1.0, 0.55, 0.1), 3.5);
            feed.toasts.clear();
            for (mut p, _) in &mut players {
                p.ammo_shells = 32;
            }
        }
        None => {}
    }
    let rest = StyleStage::at(1000.0, [("UPS CHAIN BLAST", 0.2), ("WEAPON SWITCH", 0.7)]);
    let advance = match (cfg.stage, *state.get()) {
        (0, AppState::MainMenu) if t > 1.0 => {
            commands.insert_resource(DevFreezeAi);
            crate::state::start_run(&mut run, &mut mods, &mut next, 31);
            true
        }
        (1, AppState::Playing) if t > 2.5 => {
            // Face a UPS rack from the hall, with a CRT desk staged one cell along the wall.
            let Some(g) = grid.as_deref() else { return };
            let plan = crate::architecture::plan_interactive_props(g);
            let Some(ups) = plan.iter().find(|p| p.kind == crate::architecture::InteractiveKind::Ups) else {
                warn!("dev: no UPS rack on this floor");
                exit.write(AppExit::error());
                return;
            };
            let f = ups.face;
            // CRT desk one cell along the wall (whichever side is a clean slot).
            let side = [f.perp(), -f.perp()].into_iter().find(|o| g.cell(f.cell + *o + f.side).is_wall() && !g.cell(f.cell + *o).is_wall()).unwrap_or(f.perp());
            if let Some(a) = props.as_deref() {
                crate::props::spawn_crt(&mut commands, a, crate::architecture::WallFace { cell: f.cell + side, side: f.side });
            }
            if let Ok((mut p, mut tf)) = players.single_mut() {
                let along = Vec3::new(side.x as f32, 0.0, side.y as f32);
                let feet = g.cell_center(f.cell) + f.inward() * 2.6 + along * 2.0;
                let look = f.anchor() + Vec3::Y * 1.15 + along * 2.0;
                tf.translation = feet;
                p.velocity = Vec3::ZERO;
                p.prev_pos = Some(feet);
                let d = look - (feet + Vec3::Y * crate::player::PLAYER_EYE_HEIGHT);
                p.yaw = crate::level::yaw_facing(Vec2::new(d.x, d.z));
                p.prev_yaw = p.yaw;
                p.pitch = d.y.atan2(Vec2::new(d.x, d.z).length());
                tf.rotation = Quat::from_rotation_y(p.yaw);
            }
            cfg.hold = Some(rest);
            true
        }
        (2, AppState::Playing) if t > 1.2 => {
            meta_shot(&mut commands, &dir, "01_style_6g_props.png");
            true
        }
        (3, AppState::Playing) if t > 0.3 => {
            cfg.hold = Some(StyleStage { action_pop: 0.85, ..StyleStage::at(540.0, [("AIRBORNE KILL", 0.0), ("WEAPON SWITCH", 0.6)]) });
            true
        }
        (4, AppState::Playing) if t > 0.3 => {
            meta_shot(&mut commands, &dir, "01b_style_a_action_pulse.png");
            true
        }
        (5, AppState::Playing) if t > 0.3 => {
            cfg.hold = Some(StyleStage { hit_shake: 0.8, ..StyleStage::at(crate::style::StyleRank::S.threshold(), [("SIGNAL LOST", 0.0), ("AIRBORNE KILL", 0.9)]) });
            true
        }
        (6, AppState::Playing) if t > 0.3 => {
            meta_shot(&mut commands, &dir, "01c_style_hit_glitch.png");
            true
        }
        (7, AppState::Playing) if t > 0.3 => {
            // Blow the rack: EMP + blast shatters the staged CRT.
            for mut r in &mut racks {
                if let Ok((_, tf)) = players.single()
                    && r.bounds.center().distance(tf.translation) < 14.0
                {
                    r.damage(100.0, false);
                }
            }
            cfg.hold = Some(StyleStage { pop: 0.9, action_pop: 0.6, ..StyleStage::at(1400.0, [("CHAIN REACTION", 0.0), ("UPS CHAIN BLAST", 0.3)]) });
            true
        }
        (8, AppState::Playing) if t > 0.07 => {
            meta_shot(&mut commands, &dir, "02_ups_chain_blast.png");
            true
        }
        (9, AppState::Playing) if t > 0.8 => {
            cfg.hold = Some(rest);
            cfg.hud = Some(HudStage::FeedLowHp);
            true
        }
        (10, AppState::Playing) if t > 0.6 => {
            meta_shot(&mut commands, &dir, "04_hud_feed_low_hp.png");
            true
        }
        (11, AppState::Playing) if t > 0.3 => {
            cfg.hud = Some(HudStage::DemonRush);
            true
        }
        (12, AppState::Playing) if t > 0.6 => {
            meta_shot(&mut commands, &dir, "05_hud_demon_rush.png");
            true
        }
        (13, AppState::Playing) if t > 0.4 => {
            cfg.hold = None;
            cfg.hud = None;
            *ext = crate::extraction::ExtractionState::default();
            feed.alert = None;
            next.set(AppState::MainMenu);
            true
        }
        (14, AppState::MainMenu) if t > 1.0 => {
            // A synthetic PB trace along the course: spawn -> CP1 -> CP2 -> CP3 -> finish.
            let g = crate::trials::build_time_trial_grid();
            let mut pts: Vec<(Vec3, f32)> = vec![(g.cell_center(g.spawn), g.spawn_yaw)];
            pts.extend(crate::trials::time_trial_gates().iter().map(|gate| (g.cell_center(gate.cells[0]), gate.respawn_yaw)));
            let mut samples = Vec::new();
            let seg = 6.0;
            for (i, w) in pts.windows(2).enumerate() {
                for k in 0..60 {
                    let s = k as f32 / 60.0;
                    let pos = w[0].0.lerp(w[1].0, s);
                    let d = w[1].0 - w[0].0;
                    let yaw = crate::level::yaw_facing(Vec2::new(d.x, d.z));
                    samples.push(crate::trials::GhostSample { t: (i as f32 + s) * seg, pos: pos.to_array(), yaw });
                }
            }
            let last = pts.last().unwrap();
            samples.push(crate::trials::GhostSample { t: (pts.len() - 1) as f32 * seg, pos: last.0.to_array(), yaw: last.1 });
            let time = samples.last().unwrap().t;
            ghost.backend = crate::trials::GhostBackend::Memory;
            ghost.loaded = true;
            ghost.pb = Some(crate::trials::GhostTrace { version: crate::trials::GHOST_VERSION, time, samples });
            crate::trials::start_time_trial(&mut run, &mut mods, &mut loadout, &mut trial, &mut next, HandsetSkin::UacOrange);
            true
        }
        (15, AppState::Playing) if t > 2.5 => {
            // Trail the ghost a few metres behind on the first leg.
            trial.elapsed = 3.4;
            let Some(pb) = ghost.pb.clone() else { return };
            if let Some(s) = store.as_deref_mut() {
                s.profile.time_trial_best_secs = Some(pb.time);
                s.profile.time_trial_best_splits = vec![6.0, 12.0, 18.0, pb.time];
            }
            if let (Some(_), Ok((mut p, mut tf))) = (grid.as_deref(), players.single_mut()) {
                let (gpos, _) = pb.sample_at(trial.elapsed).unwrap_or_default();
                let (feet, _) = pb.sample_at(trial.elapsed - 1.1).unwrap_or_default();
                tf.translation = feet;
                p.velocity = Vec3::ZERO;
                p.prev_pos = Some(feet);
                let d = gpos + Vec3::Y * 1.2 - (feet + Vec3::Y * crate::player::PLAYER_EYE_HEIGHT);
                p.yaw = crate::level::yaw_facing(Vec2::new(d.x, d.z));
                p.prev_yaw = p.yaw;
                p.pitch = d.y.atan2(Vec2::new(d.x, d.z).length()).clamp(-0.3, 0.3);
                tf.rotation = Quat::from_rotation_y(p.yaw);
            }
            true
        }
        (16, AppState::Playing) if t > 0.5 => {
            meta_shot(&mut commands, &dir, "03_trial_signal_ghost.png");
            true
        }
        (17, AppState::Playing) if t > 1.2 => {
            exit.write(AppExit::Success);
            true
        }
        _ => false,
    };
    if advance {
        cfg.stage += 1;
        cfg.timer = 0.0;
    }
}
