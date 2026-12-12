//! Optional relay stations on the flat lanes surrounding the SOS mast.
use crate::{
    apps::PhoneApps,
    assets_gen::FloorTheme,
    audio::{SfxEvent, SfxQueue},
    boss::{BossHud, BossPhase},
    enemies::{Enemy, EnemyAssets, EnemyKind},
    extraction::ExtractionState,
    fx::{BurstColor, FxAssets, HudFeed, spawn_burst},
    level::{Cell, LevelEntity, LevelGrid},
    player::Player,
};
use bevy::prelude::*;

const RADIUS: f32 = 2.15;
const TOUCH: f32 = 1.6;

#[derive(Resource, Default)]
pub(crate) struct Circuit {
    sites: Vec<Vec3>,
    next: usize,
    cooldown: f32,
    shields: Vec<Vec3>,
    pub hint: &'static str,
}

impl Circuit {
    // Intersect the actual segment up to the nearest solid surface. An orb
    // fired from inside the refuge can still hit a player sharing it.
    pub fn intercept(&self, from: Vec3, to: Vec3) -> Option<Vec3> {
        if self.shields.is_empty() {
            return None;
        }
        let step = to - from;
        let len = step.length();
        let dir = step.try_normalize()?;
        for &origin in &self.shields {
            let offset = from - origin;
            let b = offset.dot(dir);
            let c = offset.length_squared() - RADIUS * RADIUS;
            let d = b * b - c;
            if c >= 0. && b < 0. && d >= 0. {
                let t = -b - d.sqrt();
                if t <= len {
                    return Some(from + dir * t);
                }
            }
        }
        None
    }
}

#[derive(Component)]
pub(crate) struct Station(usize);

pub(crate) fn sites(grid: &LevelGrid) -> Vec<Vec3> {
    // The four cardinal cells hold two ramps, a jump pad and a supply drop.
    // Offset each station clockwise one tile onto the flat apron instead.
    [
        IVec2::new(-2, 1),
        IVec2::new(2, -1),
        IVec2::new(-1, -2),
        IVec2::new(1, 2),
    ]
    .into_iter()
    .map(|offset| grid.tower + offset)
    .filter(|&c| matches!(grid.cell(c), Cell::AtriumFloor))
    .map(|c| grid.cell_center(c))
    .collect()
}

#[derive(Resource)]
pub(crate) struct CircuitArt {
    pads: [Handle<Mesh>; 4],
    refuge: Handle<Mesh>,
}

pub(crate) fn bake(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    let mut field = crate::shield::field(false);
    // Give friendly cover a mint tint, distinct from the Carrier's blue field.
    if let Some(bevy::mesh::VertexAttributeValues::Float32x4(colors)) =
        field.attribute_mut(Mesh::ATTRIBUTE_COLOR)
    {
        for c in colors {
            c[1] = c[2];
            c[2] *= 0.46;
        }
    }
    commands.insert_resource(CircuitArt {
        pads: std::array::from_fn(|i| meshes.add(dial(FloorTheme::ALL[i]))),
        refuge: meshes.add(field),
    });
}

fn dial(theme: FloorTheme) -> Mesh {
    let mut batch = crate::mesh_batch::MeshBatch::new();
    let cube = Mesh::from(Cuboid::default());
    for k in 0..12 {
        let yaw = Quat::from_rotation_y(k as f32 * std::f32::consts::TAU / 12.);
        batch.append(
            &cube,
            &Transform::from_translation(yaw * Vec3::new(0., 0.055, 1.14))
                .with_rotation(yaw)
                .with_scale(Vec3::new(0.11, 0.07, 0.25)),
        );
    }
    let glyph: &[(f32, f32, f32, f32)] = match theme {
        FloorTheme::RustBunker => &[(0., 0., 0.83, 0.), (0., 0., 0.83, 90.)],
        FloorTheme::ToxicCoolant => &[
            (-0.19, 0.03, 0.54, 0.),
            (0.19, 0.03, 0.54, 0.),
            (0., -0.25, 0.50, 90.),
            (0., 0.06, 0.43, 90.),
        ],
        FloorTheme::CryoRelay => &[
            (0., 0., 0.89, 0.),
            (0., 0., 0.89, 60.),
            (0., 0., 0.89, -60.),
        ],
        FloorTheme::MagmaFoundry => &[
            (-0.06, 0.18, 0.54, -35.),
            (0., 0., 0.44, 90.),
            (0.06, -0.18, 0.54, -35.),
        ],
        FloorTheme::ObsidianCore => unreachable!(),
    };

    for &(x, y, h, angle) in glyph {
        batch.append(
            &cube,
            &Transform::from_xyz(x, 1.05 + y, 0.)
                .with_scale(Vec3::new(0.09, h, 0.09))
                .with_rotation(Quat::from_rotation_z(angle.to_radians())),
        );
    }
    batch.build().expect("relay dial")
}

pub(crate) fn setup(
    mut commands: Commands,
    grid: Res<LevelGrid>,
    fx: Res<FxAssets>,
    ea: Res<EnemyAssets>,
    art: Res<CircuitArt>,
    mut state: ResMut<Circuit>,
) {
    *state = Circuit {
        sites: sites(&grid),
        ..default()
    };
    let theme = FloorTheme::for_floor(grid.floor);
    let boss = theme == FloorTheme::ObsidianCore;
    for (i, &p) in state.sites.iter().enumerate() {
        let mut root = commands.spawn((
            Station(i),
            LevelEntity,
            Transform::from_translation(p),
            Visibility::Hidden,
        ));
        root.with_children(|parent| {
            let r = if boss { RADIUS } else { TOUCH };
            for radius in [r, r * 0.83] {
                parent.spawn((
                    Mesh3d(fx.ring.clone()),
                    MeshMaterial3d(fx.green.clone()),
                    Transform::from_xyz(0., 0.06, 0.).with_scale(Vec3::new(radius, 0.64, radius)),
                ));
            }
            if boss {
                parent.spawn((
                    Mesh3d(art.refuge.clone()),
                    MeshMaterial3d(ea.boss_shield.clone()),
                    Transform::from_scale(Vec3::splat(RADIUS)),
                ));
            } else {
                parent.spawn((
                    Mesh3d(art.pads[theme.index()].clone()),
                    MeshMaterial3d(fx.green.clone()),
                ));
            }
        });
    }
}

fn protected(phase: BossPhase, i: usize) -> bool {
    match phase {
        BossPhase::Phase1 => false,
        BossPhase::Shielded1 => i < 2,
        BossPhase::Phase2 => i >= 2,
        BossPhase::Shielded2 => i == 0 || i == 3,
        BossPhase::Overdrive => i == 1,
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn update(
    mut commands: Commands,
    time: Res<Time>,
    grid: Res<LevelGrid>,
    ext: Res<ExtractionState>,
    boss: Res<BossHud>,
    mut state: ResMut<Circuit>,
    mut stations: Query<
        (&Station, &mut Visibility, &mut Transform),
        (Without<Player>, Without<Enemy>),
    >,
    mut player: Query<(&Transform, &mut Player)>,
    mut enemies: Query<(&Transform, &mut Enemy)>,
    mut apps: ResMut<PhoneApps>,
    fx: Res<FxAssets>,
    mut feed: ResMut<HudFeed>,
    mut audio: ResMut<SfxQueue>,
) {
    let Ok((tf, mut p)) = player.single_mut() else {
        return;
    };
    let active = matches!(*ext, ExtractionState::Uploading { .. });
    let theme = FloorTheme::for_floor(grid.floor);
    state.cooldown = (state.cooldown - time.delta_secs()).max(0.);
    state.hint = "";
    state.shields.clear();
    let mut touched = None;
    for (station, mut vis, mut transform) in &mut stations {
        let i = station.0;
        let Some(&pos) = state.sites.get(i) else {
            continue;
        };
        let show = if !active {
            false
        } else if theme == FloorTheme::ObsidianCore {
            let on = boss.active && protected(boss.phase, i);
            if on {
                state.shields.push(pos);
                state.hint = "GREEN DOMES   BLOCK INCOMING SHOTS";
            }
            on
        } else if i == state.next && state.cooldown == 0. {
            let toward = tf.translation - pos;
            transform.rotation = Quat::from_rotation_y(toward.x.atan2(toward.z));
            state.hint = match theme {
                FloorTheme::RustBunker => "GREEN PAD   +12 ARMOR",
                FloorTheme::ToxicCoolant => "COOLANT   RESET PING / EMP / SPOOF",
                FloorTheme::CryoRelay => "GREEN PAD   FREEZE NEARBY DEMONS",
                FloorTheme::MagmaFoundry => "GREEN PAD   2s INVULNERABLE",
                _ => unreachable!(),
            };
            if tf.translation.distance_squared(pos) <= TOUCH * TOUCH {
                touched = Some((pos, i))
            }
            true
        } else {
            false
        };
        if show && *vis == Visibility::Hidden {
            spawn_burst(
                &mut commands,
                &fx,
                pos + Vec3::Y * 0.25,
                BurstColor::Green,
                12,
                3.,
                0.09,
            );
        }
        vis.set_if_neq(if show {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
    let Some((pos, i)) = touched else { return };
    let message = match theme {
        FloorTheme::RustBunker => {
            if p.armor >= p.max_armor {
                return;
            }
            p.armor = (p.armor + 12.).min(p.max_armor);
            "ARMOR REPAIRED"
        }
        FloorTheme::ToxicCoolant => {
            if apps.ping_cooldown <= 0. && apps.overload_cooldown <= 0. && apps.spoof_cooldown <= 0.
            {
                return;
            }
            apps.ping_cooldown = 0.;
            apps.overload_cooldown = 0.;
            apps.spoof_cooldown = 0.;
            "COOLANT   /   APPS READY"
        }
        FloorTheme::CryoRelay => {
            let mut found = false;
            for (et, mut e) in &mut enemies {
                if e.is_alive()
                    && e.kind != EnemyKind::CarrierDaemon
                    && et.translation.distance_squared(pos) <= 12. * 12.
                {
                    e.stun_timer = e.stun_timer.max(2.5);
                    spawn_burst(
                        &mut commands,
                        &fx,
                        et.translation + Vec3::Y,
                        BurstColor::Cyan,
                        6,
                        3.,
                        0.14,
                    );
                    found = true;
                }
            }
            if !found {
                return;
            }
            "CRYO   /   DEMONS FROZEN"
        }
        FloorTheme::MagmaFoundry => {
            p.invuln_timer = p.invuln_timer.max(2.);
            p.dash_cooldown = 0.;
            "TEMPERED   /   DASH READY"
        }
        FloorTheme::ObsidianCore => return,
    };
    state.hint = "";
    state.cooldown = 7.;
    state.next = (i + 1) % state.sites.len();
    spawn_burst(
        &mut commands,
        &fx,
        pos + Vec3::Y * 0.42,
        BurstColor::Green,
        18,
        4.,
        0.11,
    );
    feed.toast(message, Color::srgb(0.25, 1., 0.65));
    audio.play(SfxEvent::Pickup);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stations_fit_on_four_separate_reachable_lanes() {
        for floor in 1..=5 {
            for seed in [42, 1234, 177, 88, 90210] {
                let grid = crate::level::generate_level(floor, seed);
                let pads = sites(&grid);
                assert_eq!(pads.len(), 4, "{floor} {seed} {pads:?}");
                for p in pads {
                    assert!(grid.is_reachable(grid.spawn, grid.world_to_cell(p)));
                }
            }
        }
    }

    #[test]
    fn phase_changes_switch_lanes_then_leave_one_refuge() {
        use BossPhase::*;
        for (phase, expected) in [
            (Phase1, 0),
            (Shielded1, 3),
            (Phase2, 12),
            (Shielded2, 9),
            (Overdrive, 2),
        ] {
            let mask = (0..4)
                .filter(|&i| protected(phase, i))
                .fold(0, |bits, i| bits | (1 << i));
            assert_eq!(mask, expected);
        }
    }

    #[test]
    fn refuge_stops_crossing_shots_but_not_close_combat() {
        let c = Circuit {
            shields: vec![Vec3::ZERO],
            ..default()
        };
        let outside = Vec3::X * 4.;
        assert!(
            c.intercept(outside, -outside)
                .unwrap()
                .distance(Vec3::X * RADIUS)
                < 0.001
        );
        assert!(c.intercept(outside, outside * 0.9).is_none());
        assert!(c.intercept(outside, outside).is_none());
        assert!(c.intercept(Vec3::X, Vec3::ZERO).is_none());
        assert!(c.intercept(Vec3::ZERO, outside).is_none());
    }
}

#[cfg(test)]
mod encounters {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn upload_enables_one_use_then_cools_down_across_all_lanes() {
        for floor in 1..=4 {
            let mut app = crate::build_headless_test_app();
            let world = app.world_mut();
            world.insert_resource(crate::level::generate_level(floor, 42));
            world.run_system_once(setup).unwrap();
            let pad = world.resource::<Circuit>().sites[0];
            let player = world
                .spawn((
                    Player {
                        armor: 0.,
                        dash_cooldown: 1.,
                        invuln_timer: 0.,
                        ..default()
                    },
                    Transform::from_translation(pad),
                ))
                .id();
            let target = world
                .spawn((
                    Enemy::new(EnemyKind::Imp, floor),
                    Transform::from_translation(pad + Vec3::Z * 5.),
                ))
                .id();
            world.resource_mut::<PhoneApps>().overload_cooldown = 5.;
            world.run_system_once(update).unwrap();
            assert_eq!(world.resource::<Circuit>().cooldown, 0.);
            world.insert_resource(ExtractionState::start_upload(floor));
            world.run_system_once(update).unwrap();
            let p = world.get::<Player>(player).unwrap();
            match floor {
                1 => assert_eq!(p.armor, 12.),
                2 => assert_eq!(world.resource::<PhoneApps>().overload_cooldown, 0.),
                3 => assert_eq!(world.get::<Enemy>(target).unwrap().stun_timer, 2.5),
                4 => {
                    assert_eq!(p.invuln_timer, 2.);
                    assert_eq!(p.dash_cooldown, 0.)
                }
                _ => unreachable!(),
            }
            let state = world.resource::<Circuit>();
            assert_eq!(state.cooldown, 7.);
            let opposite = state.sites[1];
            world.get_mut::<Transform>(player).unwrap().translation = opposite;
            world.run_system_once(update).unwrap();
            assert_eq!(world.resource::<Circuit>().next, 1);
        }
    }
}
