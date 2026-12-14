//! Mid-upload wardens. They inherit the sector's demon rig and movement.
//! A contracting crown signals a volley aimed at a point fixed at windup.
use crate::{
    audio::{SfxEvent, SfxQueue},
    enemies::{
        Enemy, EnemyAssets, EnemyKind, ShotSource, spawn_configured, spawn_enemy_projectile,
    },
    extraction::ExtractionState,
    fx::{BurstColor, FxAssets, spawn_burst},
    level::LevelGrid,
    physics::has_line_of_sight,
    player::Player,
};
use bevy::prelude::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Warden {
    Foreman,
    Sump,
    Prism,
    Cinder,
}

impl Warden {
    pub fn for_floor(floor: u32) -> Option<Self> {
        match floor % 5 {
            1 => Some(Self::Foreman),
            2 => Some(Self::Sump),
            3 => Some(Self::Prism),
            4 => Some(Self::Cinder),
            _ => None,
        }
    }

    pub fn kind(self) -> EnemyKind {
        match self {
            Self::Foreman => EnemyKind::HellBaron,
            Self::Sump => EnemyKind::Cacodemon,
            Self::Prism => EnemyKind::RelaySniper,
            Self::Cinder => EnemyKind::PhaseStalker,
        }
    }

    pub fn warning(self) -> &'static str {
        match self {
            Self::Foreman => "THE FOREMAN   /   DODGE THE FAN",
            Self::Sump => "SUMP QUEEN   /   SLIP BETWEEN SPOKES",
            Self::Prism => "PRISM   /   HOLD THE CENTER GAP",
            Self::Cinder => "CINDER   /   KEEP MOVING",
        }
    }

    fn color(self) -> BurstColor {
        match self {
            Self::Foreman => BurstColor::Gold,
            Self::Sump => BurstColor::Green,
            Self::Prism => BurstColor::Cyan,
            Self::Cinder => BurstColor::Fire,
        }
    }

    // Yaw offsets in degrees. The Prism's safe gap stays on the locked line.
    fn lanes(self) -> &'static [f32] {
        match self {
            Self::Foreman => &[-28., -14., 0., 14., 28.],
            Self::Sump => &[0., 36., 72., 108., 144., 180., 216., 252., 288., 324.],
            Self::Prism => &[-18., -8., 8., 18.],
            Self::Cinder => &[0.],
        }
    }

    // Give the player a clear first look at the crown. Leave room for a
    // dodge even if the player is already on the apron when the wave starts.
    pub fn landing(self, grid: &LevelGrid, player: Vec3) -> Option<IVec2> {
        let eye = player + Vec3::Y * crate::player::PLAYER_EYE_HEIGHT;
        let kind = self.kind();
        let stats = kind.stats(grid.floor);
        let mut cells = crate::boss::atrium_cells(grid, stats.radius);
        let center = |c| crate::enemies::spawn_pos_for(kind, grid, c) + Vec3::Y * stats.eye_height;
        cells.sort_by_key(|&c| (center(c).distance(eye) - 13.).abs().to_bits());
        cells
            .iter()
            .copied()
            .find(|&c| {
                let from = center(c);
                from.distance(eye) >= 9. && has_line_of_sight(grid, from, eye)
            })
            .or_else(|| cells.first().copied())
    }

    pub fn spawn(self, commands: &mut Commands, ea: &EnemyAssets, pos: Vec3, floor: u32) -> Entity {
        let mut enemy = Enemy::new(self.kind(), floor);
        enemy.alerted = true;
        enemy.max_hp = EnemyKind::HellBaron.stats(floor).hp * [1., 0.88, 0.78, 0.85][self as usize];
        enemy.hp = enemy.max_hp;
        enemy.stats.fire_cooldown *= 1.35;
        let entity = spawn_configured(commands, ea, pos, enemy);
        commands.entity(entity).insert(Guard {
            role: self,
            timer: 1.35,
            aim: None,
            burst: 0,
        });
        entity
    }
}

#[derive(Component)]
struct Guard {
    role: Warden,
    timer: f32,
    aim: Option<Vec3>,
    burst: u8,
}

#[derive(Component)]
struct Crown(Entity);

#[derive(Resource)]
struct Crowns([Handle<Mesh>; 4]);

fn bake(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    let cube = Mesh::from(Cuboid::default());
    commands.insert_resource(Crowns(std::array::from_fn(|i| {
        let mut batch = crate::mesh_batch::MeshBatch::new();
        let count = [5, 10, 4, 3][i];
        for j in 0..count {
            let rot = Quat::from_rotation_y(std::f32::consts::TAU * j as f32 / count as f32);
            for sign in [-1., 1.] {
                let t = Transform::from_translation(rot * Vec3::new(sign * 0.095, 0., 0.93))
                    .with_rotation(rot * Quat::from_rotation_z(sign * 0.61))
                    .with_scale(Vec3::new(0.074, 0.36, 0.095));
                batch.append(&cube, &t);
            }
            batch.append(
                &cube,
                &Transform::from_translation(rot * Vec3::new(0., -0.18, 0.93))
                    .with_rotation(rot)
                    .with_scale(Vec3::new(1.6 / count as f32, 0.045, 0.15)),
            );
        }
        meshes.add(batch.build().expect("warden crown"))
    })));
}

fn adorn(
    mut commands: Commands,
    guards: Query<(Entity, &Guard, &Enemy), Added<Guard>>,
    art: Res<Crowns>,
    fx: Res<FxAssets>,
) {
    for (id, g, e) in &guards {
        let mat = match g.role {
            Warden::Foreman => &fx.gold,
            Warden::Sump => &fx.green,
            Warden::Prism => &fx.cyan,
            Warden::Cinder => &fx.fire,
        };
        let height = if e.kind.flying() {
            1.38
        } else {
            e.stats.height + 0.38
        };
        commands.spawn((
            Crown(id),
            ChildOf(id),
            Mesh3d(art.0[g.role as usize].clone()),
            MeshMaterial3d(mat.clone()),
            Transform::from_xyz(0., height, 0.),
        ));
    }
}

fn animate(time: Res<Time>, mut crowns: Query<(&Crown, &mut Transform)>, guards: Query<&Guard>) {
    for (c, mut tf) in &mut crowns {
        let Ok(g) = guards.get(c.0) else { continue };
        let charge = if g.aim.is_some() {
            1. - g.timer.clamp(0., 1.)
        } else {
            0.
        };
        tf.rotate_y(time.delta_secs() * (1.4 + charge * 9.));
        tf.scale = Vec3::new(1. - charge * 0.52, 1. + charge * 2., 1. - charge * 0.52);
    }
}

#[allow(clippy::too_many_arguments)]
fn volley(
    mut commands: Commands,
    time: Res<Time>,
    grid: Res<LevelGrid>,
    ext: Res<ExtractionState>,
    fx: Res<FxAssets>,
    mut audio: ResMut<SfxQueue>,
    player: Query<&Transform, With<Player>>,
    mut guards: Query<(&Transform, &mut Enemy, &mut Guard)>,
) {
    if !matches!(*ext, ExtractionState::Uploading { .. }) {
        return;
    }
    let Ok(player) = player.single() else { return };
    for (tf, mut e, mut g) in &mut guards {
        if !e.is_alive() {
            continue;
        }
        if e.stun_timer > 0. {
            g.aim = None;
            g.burst = 0;
            g.timer = 1.;
            continue;
        }
        g.timer -= time.delta_secs();
        if g.timer > 0. {
            continue;
        }
        let origin = e.center(tf.translation);
        let target = player.translation + Vec3::Y;
        let role = g.role;
        if let Some(locked) = g.aim.take() {
            let dir = (locked - origin).normalize_or_zero();
            if dir == Vec3::ZERO {
                continue;
            }
            let speed = match role {
                Warden::Foreman => 12.,
                Warden::Sump => 9.,
                Warden::Prism => 22.,
                Warden::Cinder => 16.,
            };
            for yaw in role.lanes() {
                let velocity = Quat::from_rotation_y(yaw.to_radians()) * dir * speed;
                let id = spawn_enemy_projectile(
                    &mut commands,
                    &fx,
                    origin,
                    velocity,
                    7.,
                    0.22,
                    role.color(),
                );
                commands.entity(id).insert(ShotSource(e.kind, false));
            }
            e.trigger_attack_anim(false);
            audio.play_at(SfxEvent::EnemyFire, origin);
            if g.burst > 0 {
                g.burst -= 1;
                g.aim = Some(target);
                g.timer = 0.32;
            } else {
                g.timer = if e.hp < e.max_hp * 0.5 { 2.1 } else { 3.4 };
            }
        } else if (5.0..32.0).contains(&origin.distance(target))
            && has_line_of_sight(&grid, origin, target)
        {
            g.aim = Some(target);
            g.timer = 1.;
            g.burst = if role == Warden::Cinder { 2 } else { 0 };
            e.attack_timer = e.attack_timer.max(1.5);
            spawn_burst(&mut commands, &fx, origin, role.color(), 14, 3., 0.13);
            audio.play_at(SfxEvent::SniperLock, origin);
        } else {
            g.timer = 0.25;
        }
    }
}

pub(crate) fn install(app: &mut App) {
    app.add_systems(Startup, bake).add_systems(
        Update,
        (adorn, volley, animate)
            .chain()
            .in_set(crate::state::GameSet::Combat)
            .after(crate::weapons::CombatDamage)
            .run_if(resource_exists::<LevelGrid>)
            .run_if(crate::trials::not_time_trial),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wardens_land_in_clear_view_of_the_mast() {
        for floor in 1..=4 {
            let grid = crate::level::generate_level(floor, 42);
            let role = Warden::for_floor(floor).unwrap();
            let player = grid.tower_world();
            let c = role.landing(&grid, player).unwrap();
            let from = crate::enemies::spawn_pos_for(role.kind(), &grid, c)
                + Vec3::Y * role.kind().stats(floor).eye_height;
            let eye = player + Vec3::Y * crate::player::PLAYER_EYE_HEIGHT;
            assert!(from.distance(eye) >= 9. && has_line_of_sight(&grid, from, eye));
        }
    }

    #[test]
    fn carrier_keeps_every_fifth_floor_and_prism_leaves_a_gap() {
        for n in 1..=15 {
            assert_eq!(Warden::for_floor(n).is_none(), n % 5 == 0);
            assert_eq!(Warden::for_floor(n), Warden::for_floor(n + 5));
        }
        assert!(Warden::Prism.lanes().iter().all(|y| y.abs() >= 8.));
        assert_eq!(Warden::Sump.lanes().len(), 10);
    }
}
