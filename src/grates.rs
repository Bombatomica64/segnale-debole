//! Single-use pressure grates. A sprint clears a tile before it opens.
//! Static pit geometry, pathfinding and the level-change signal stay intact.
use crate::{
    audio::{SfxEvent, SfxQueue},
    enemies::{Enemy, EnemyKind, damage_enemy},
    fx::{BurstColor, FxAssets, spawn_burst},
    level::{LevelEntity, LevelGrid, RoomFeature},
    player::Player,
    props::PropAssets,
    state::{GameSet, PlayerModifiers},
};
use bevy::prelude::*;

const DELAY: f32 = 0.85;
const RETRACT: f32 = 0.27;

#[derive(Resource)]
struct Art(Handle<Mesh>, Handle<Mesh>);

fn bake(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    let cube = Mesh::from(Cuboid::default());
    let mut grate = crate::mesh_batch::MeshBatch::new();
    let mut stripes = crate::mesh_batch::MeshBatch::new();
    for i in 0..15 {
        let x = (i as f32 - 7.) * 0.26;
        grate.append(
            &cube,
            &Transform::from_xyz(x, -0.09, 0.).with_scale(Vec3::new(0.17, 0.16, 1.9)),
        );
        if i % 2 == 0 {
            stripes.append(
                &cube,
                &Transform::from_xyz(x, 0.004, -0.77)
                    .with_rotation(Quat::from_rotation_y(0.55))
                    .with_scale(Vec3::new(0.21, 0.025, 0.33)),
            );
        }
    }
    for z in [-0.84, 0., 0.84] {
        grate.append(
            &cube,
            &Transform::from_xyz(0., -0.13, z).with_scale(Vec3::new(3.96, 0.2, 0.16)),
        );
    }
    commands.insert_resource(Art(
        meshes.add(grate.build().unwrap()),
        meshes.add(stripes.build().unwrap()),
    ));
}

#[derive(Component)]
struct Grate {
    cell: IVec2,
    elapsed: Option<f32>,
    doors: [Entity; 2],
    lights: [Entity; 2],
}

fn setup(
    mut commands: Commands,
    mut grid: ResMut<LevelGrid>,
    art: Res<Art>,
    assets: Res<PropAssets>,
) {
    let pits: Vec<_> = grid
        .rooms
        .iter()
        .filter(|r| r.feature == RoomFeature::LavaPit)
        .map(|r| r.center())
        .filter(|&c| grid.cell(c) == crate::level::Cell::HazardPit)
        .collect();
    for &cell in &pits {
        let center = grid.cell_center(cell).with_y(0.);
        let root = commands
            .spawn((
                LevelEntity,
                Transform::from_translation(center),
                Visibility::Inherited,
            ))
            .id();
        let doors = [-1., 1.].map(|sign| {
            commands
                .spawn((
                    ChildOf(root),
                    Mesh3d(art.0.clone()),
                    MeshMaterial3d(assets.chassis_mat.clone()),
                    Transform::from_xyz(0., 0., sign).with_rotation(Quat::from_rotation_y(
                        if sign < 0. { std::f32::consts::PI } else { 0. },
                    )),
                ))
                .id()
        });
        let lights = doors.map(|door| {
            commands
                .spawn((
                    ChildOf(door),
                    Mesh3d(art.1.clone()),
                    MeshMaterial3d(assets.amber_mat.clone()),
                ))
                .id()
        });
        commands.entity(root).insert(Grate {
            cell,
            elapsed: None,
            doors,
            lights,
        });
    }
    // Bevy consumers interpret LevelGrid::is_changed as a new floor.
    grid.bypass_change_detection().covered_pits = pits;
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn tick(
    mut commands: Commands,
    time: Res<Time>,
    mut grid: ResMut<LevelGrid>,
    mut grates: Query<(Entity, &mut Grate)>,
    player: Query<(&Transform, &Player)>,
    mut enemies: Query<(&Transform, &mut Enemy)>,
    mut doors: Query<&mut Transform, (Without<Player>, Without<Enemy>)>,
    mut lights: Query<&mut MeshMaterial3d<StandardMaterial>>,
    assets: Res<PropAssets>,
    fx: Res<FxAssets>,
    mut audio: ResMut<SfxQueue>,
    mods: Res<PlayerModifiers>,
) {
    for (id, mut grate) in &mut grates {
        let cell = grate.cell;
        let pos = grid.cell_center(cell).with_y(0.);
        if grate.elapsed.is_none() {
            if !player
                .single()
                .is_ok_and(|(tf, p)| p.grounded && grid.world_to_cell(tf.translation) == cell)
            {
                continue;
            }
            audio.play_at(SfxEvent::UpsHiss, pos);
            grate.elapsed = Some(0.);
        }
        let before = grate.elapsed.unwrap();
        let t = before + time.delta_secs();
        grate.elapsed = Some(t);
        if t < DELAY {
            for light in grate.lights {
                if let Ok(mut mat) = lights.get_mut(light) {
                    mat.0 = if ((t * 12.) as u32).is_multiple_of(2) {
                        assets.red_mat.clone()
                    } else {
                        assets.charred_mat.clone()
                    };
                }
            }
            continue;
        }
        if before < DELAY {
            grid.bypass_change_detection()
                .covered_pits
                .retain(|c| *c != cell);
            audio.play_at(SfxEvent::Piston, pos);
            spawn_burst(&mut commands, &fx, pos, BurstColor::Fire, 26, 6., 0.13);
            for (tf, mut e) in &mut enemies {
                let delta = tf.translation - pos;
                if e.is_alive()
                    && e.kind != EnemyKind::CarrierDaemon
                    && delta.y.abs() < 2.
                    && delta.xz().length_squared() <= 9.
                {
                    damage_enemy(&mut e, 105., false, &mods);
                    e.style_source = crate::style::StyleSource::Prop;
                    e.stun_timer = e.stun_timer.max(1.);
                }
            }
        }
        let u = ((t - DELAY) / RETRACT).min(1.);
        for (door, sign) in grate.doors.into_iter().zip([-1., 1.]) {
            if let Ok(mut tf) = doors.get_mut(door) {
                tf.translation.z = sign * (1. + 2. * u);
                tf.translation.y = -0.12 * u;
            }
        }
        if u >= 1. {
            commands.entity(id).try_despawn();
        }
    }
}

pub(crate) fn install(app: &mut App) {
    app.add_systems(Startup, bake)
        .add_systems(
            Update,
            setup
                .in_set(GameSet::World)
                .run_if(resource_exists_and_changed::<LevelGrid>)
                .run_if(crate::trials::not_time_trial),
        )
        .add_systems(
            Update,
            tick.after(setup)
                .in_set(GameSet::World)
                .run_if(resource_exists::<LevelGrid>)
                .run_if(crate::trials::not_time_trial),
        );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    #[test]
    fn retracting_grate_removes_support_once_and_burns_pursuers() {
        let mut app = crate::build_headless_test_app();
        let world = app.world_mut();
        let mut grid = LevelGrid::from_ascii(&["...", ".~.", "..."]);
        grid.rooms.push(crate::level::Room {
            min: IVec2::ZERO,
            size: IVec2::splat(3),
            feature: RoomFeature::LavaPit,
        });
        world.insert_resource(grid);
        world.run_system_once(setup).unwrap();
        let pos = Vec3::new(6., 0., 6.);
        let height = |w: &World| {
            crate::physics::sample_floor_height(w.resource::<LevelGrid>(), 6., 6.).unwrap()
        };
        assert_eq!(height(world), 0.);
        world.spawn((
            Transform::from_translation(pos),
            Player {
                grounded: true,
                ..default()
            },
        ));
        let foe = world
            .spawn((
                Transform::from_translation(pos),
                Enemy::new(EnemyKind::Imp, 1),
            ))
            .id();
        world
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs_f32(0.5));
        world.run_system_once(tick).unwrap();
        assert_eq!(height(world), 0.);
        world.run_system_once(tick).unwrap();
        assert_eq!(height(world), crate::level::PIT_DEPTH);
        assert!(!world.get::<Enemy>(foe).unwrap().is_alive());
        world.run_system_once(tick).unwrap();
        assert_eq!(world.query::<&Grate>().iter(world).count(), 0);
    }
}
