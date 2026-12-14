//! Grounding for dynamic actors on the baked-light path. A single shared,
//! soft footprint per actor, pitched to the same plane as the route arrows.
use crate::assets_gen::Canvas;
use crate::enemies::Enemy;
use crate::level::{DemonJammer, LevelGrid};
use crate::physics::sample_floor_height;
use crate::state::{AppState, GameSet};
use bevy::prelude::*;

pub(crate) struct ContactPlugin;
impl Plugin for ContactPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, prepare).add_systems(
            Update,
            (attach, project)
                .chain()
                .after(GameSet::Combat)
                .run_if(in_state(AppState::Playing))
                .run_if(resource_exists::<LevelGrid>),
        );
    }
}

#[derive(Resource)]
struct Pool {
    quad: Handle<Mesh>,
    dark: Handle<StandardMaterial>,
    faint: Handle<StandardMaterial>,
}

#[derive(Component)]
struct Footprint(f32);

fn prepare(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let mut stamp = Canvas::new(64);
    for (i, px) in stamp.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let p = (Vec2::new((i % 64) as f32, (i / 64) as f32) - Vec2::splat(31.5)) / 32.;
        let falloff = (1. - p.length_squared()).max(0.).powi(3);
        px.copy_from_slice(&[9, 6, 14, (falloff * 239.) as u8]);
    }
    let tex = images.add(stamp.into_image());
    let mut material = |opacity| {
        mats.add(StandardMaterial {
            base_color_texture: Some(tex.clone()),
            base_color: Color::WHITE.with_alpha(opacity),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            ..default()
        })
    };
    commands.insert_resource(Pool {
        quad: meshes.add(Rectangle::default()),
        dark: material(0.94),
        faint: material(0.55),
    });
}

fn attach(
    mut commands: Commands,
    pool: Res<Pool>,
    actors: Query<(Entity, &Enemy), Added<Enemy>>,
    jammers: Query<Entity, Added<DemonJammer>>,
) {
    let mut add = |id, size, airy| {
        let mat = if airy { &pool.faint } else { &pool.dark };
        commands.spawn((
            ChildOf(id),
            Footprint(size),
            Mesh3d(pool.quad.clone()),
            MeshMaterial3d(mat.clone()),
            Transform::default(),
        ));
    };
    for (id, actor) in &actors {
        add(id, actor.stats.radius * 5., actor.kind.flying());
    }
    for id in &jammers {
        add(id, 4.2, false);
    }
}

fn project(
    grid: Res<LevelGrid>,
    occ: Option<Res<crate::occlusion::GridOcclusion>>,
    roots: Query<Ref<Transform>, Without<Footprint>>,
    mut stamps: Query<(&ChildOf, &Footprint, &mut Transform, &mut Visibility)>,
) {
    for (parent, size, mut tf, mut vis) in &mut stamps {
        let Ok(root) = roots.get(parent.parent()) else { continue };
        let p = root.translation;
        let show = occ.as_deref().is_none_or(|o| o.is_world_visible(p, 1));
        let want_vis = if show { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want_vis {
            *vis = want_vis;
        }
        if !show || (!root.is_changed() && !tf.is_added()) {
            continue;
        }
        let Some(y) = sample_floor_height(&grid, p.x, p.z) else {
            if tf.scale != Vec3::ZERO {
                tf.scale = Vec3::ZERO;
            }
            continue;
        };
        let height = (p.y - y).max(0.);
        let width = size.0 * (1. - height * 0.1).max(0.);
        let up = grid.cell(grid.world_to_cell(p)).surface_normal();
        let orient = Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        let local = Transform::from_xyz(0., y - p.y + 0.027, 0.)
            .with_rotation(root.rotation.inverse() * orient)
            .with_scale(Vec3::new(width, width * 0.8, 1.));
        if *tf != local {
            *tf = local;
        }
    }
}
