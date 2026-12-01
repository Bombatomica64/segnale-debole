//! Game Over diagnosis: the lethal hit's source reaches `RunStats::death_cause`
//! (headless gameplay app, real projectile / hazard systems).

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;

use segnale_debole::build_headless_test_app;
use segnale_debole::enemies::{Enemy, EnemyKind, EnemyProjectile, ShotSource};
use segnale_debole::fx::BurstColor;
use segnale_debole::level::LevelEntity;
use segnale_debole::onboarding::death_cause_tip;
use segnale_debole::player::Player;
use segnale_debole::state::{start_run, AppState, DeathCause, PlayerModifiers, RunStats};

fn step(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

fn with_player(app: &mut App, f: impl FnOnce(&mut Player, &mut Transform)) {
    let mut q = app.world_mut().query::<(&mut Player, &mut Transform)>();
    let (mut p, mut tf) = q.single_mut(app.world_mut()).expect("exactly one player");
    f(&mut p, &mut tf);
}

fn feet(app: &mut App) -> Vec3 {
    let mut q = app.world_mut().query_filtered::<&Transform, With<Player>>();
    q.single(app.world()).unwrap().translation
}

fn state(app: &App) -> AppState {
    *app.world().resource::<State<AppState>>().get()
}

/// A fresh run with no demons, the player invulnerable until a test drops it.
fn arena(seed: u64) -> App {
    let mut app = build_headless_test_app();
    app.world_mut()
        .run_system_once(move |mut run: ResMut<RunStats>, mut mods: ResMut<PlayerModifiers>, mut next: ResMut<NextState<AppState>>| {
            start_run(&mut run, &mut mods, &mut next, seed);
        })
        .unwrap();
    step(&mut app, 3);
    assert_eq!(state(&app), AppState::Playing);
    with_player(&mut app, |p, _| p.invuln_timer = 1.0e6);
    let demons: Vec<Entity> = app.world_mut().query_filtered::<Entity, With<Enemy>>().iter(app.world()).collect();
    for e in demons {
        app.world_mut().despawn(e);
    }
    step(&mut app, 2);
    app
}

#[test]
fn lethal_phase_stalker_bolt_is_the_recorded_cause_of_death() {
    let mut app = arena(0xD1A6);
    assert_eq!(app.world().resource::<RunStats>().death_cause, DeathCause::Unknown);
    with_player(&mut app, |p, _| {
        p.invuln_timer = 0.0;
        p.hp = 1.0;
        p.armor = 0.0;
        p.last_hit = None;
    });
    let at = feet(&mut app) + Vec3::Y * 0.9;
    app.world_mut().spawn((
        LevelEntity,
        EnemyProjectile { vel: Vec3::new(0.0, -0.5, 0.0), damage: 40.0, radius: 0.3, life: 2.0, color: BurstColor::Gore },
        ShotSource(EnemyKind::PhaseStalker, false),
        Transform::from_translation(at),
    ));
    for _ in 0..20 {
        step(&mut app, 1);
        if state(&app) == AppState::GameOver {
            break;
        }
    }
    assert_eq!(state(&app), AppState::GameOver);
    let run = app.world().resource::<RunStats>().clone();
    assert_eq!(run.death_cause, DeathCause::Enemy(EnemyKind::PhaseStalker));
    assert_eq!(death_cause_tip(run.death_cause, run.death_bars).0, "DOWNED BY PHASE STALKER");
}

#[test]
fn invulnerable_hits_never_overwrite_the_last_real_hit() {
    let mut p = Player { last_hit: Some(DeathCause::HazardPit), ..default() };
    p.invuln_timer = 1.0;
    assert_eq!(p.apply_damage_from(30.0, DeathCause::SelfBlast), 0.0);
    assert_eq!(p.last_hit, Some(DeathCause::HazardPit), "a dodged hit is not a cause");
    p.invuln_timer = 0.0;
    p.apply_damage_from(30.0, DeathCause::SelfBlast);
    assert_eq!(p.last_hit, Some(DeathCause::SelfBlast));
    // Rocket jumps tag their own blast.
    let jump = segnale_debole::weapons::RocketJump { self_damage: 10.0, impulse: Vec3::Y, falloff: 1.0 };
    p.last_hit = None;
    segnale_debole::weapons::apply_rocket_jump(&mut p, &jump);
    assert_eq!(p.last_hit, Some(DeathCause::SelfBlast));
}
