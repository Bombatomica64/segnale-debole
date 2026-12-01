//! Onboarding aids from real playtests ("da telefono i mostri viola è
//! impossibile capire al volo come gestirli"):
//!
//! - **Tactical callouts**: the first time each Dead-Zone threat (violet
//!   Static-Enraged Imp, Phase Stalker, Jammer Fiend) or the Signal Tower shows
//!   up, a one-line [`HudFeed`] toast says how to handle it. Each fires once
//!   per session ([`TutorialHints`]), spaced by [`HINT_GAP_SECS`].
//! - **Field Briefing**: a non-blocking, auto-fading three-rule card on the
//!   first floor of a fresh profile (dismiss with a tap, `H` or controller `LT`
//!   Ping; it also fades on its own).
//!   The same rules live in the `CONTROLS [H]` overlay.
//! - **Cause-of-death tips** for the Game Over card ([`death_cause_tip`]).
//!
//! Everything here is HUD-side (registered by `HudPlugin`): the headless
//! gameplay tests and their toast assertions never see it.

use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

use crate::enemies::{Enemy, EnemyKind};
use crate::extraction::ExtractionState;
use crate::fx::HudFeed;
use crate::meta::ProfileStore;
use crate::player::Player;
use crate::signal::{SignalState, TOWER_RING_RADIUS};
use crate::state::{AppState, DeathCause, GameSet, RunMode, RunStats};
use crate::touch::UiPointer;
use crate::ui_kit::{ACID_GREEN, ASH_DIM, BONE_TEXT, HAZARD_YELLOW, INK_BLACK};

// ---------------------------------------------------------------------------
// Cause of death
// ---------------------------------------------------------------------------

/// Game Over diagnosis for `cause`: `(headline, tactical tip)`.
pub fn death_cause_tip(cause: DeathCause, _bars: u8) -> (&'static str, &'static str) {
    match cause {
        DeathCause::Enemy(EnemyKind::PhaseStalker) => {
            ("DOWNED BY PHASE STALKER", "DISPATCH: \"Pull it into 2+ bars or shoot after the purple flash.\"")
        }
        DeathCause::EnragedImp => {
            ("DOWNED BY ENRAGED IMP", "DISPATCH: \"0-bar static drives Imps feral. Smash Jammers first.\"")
        }
        DeathCause::Enemy(EnemyKind::Imp) => ("DOWNED BY IMP", "DISPATCH: \"Keep strafing - never hold still for a pack.\""),
        DeathCause::Enemy(EnemyKind::JammerFiend) => {
            ("DOWNED BY JAMMER FIEND", "DISPATCH: \"9.5m Dead Zone kills 5G Overclock. Burst it first.\"")
        }
        DeathCause::Enemy(EnemyKind::RelaySniper) => ("DOWNED BY RELAY SNIPER", "DISPATCH: \"Break line-of-sight on the red laser to cancel it.\""),
        DeathCause::Enemy(EnemyKind::Cacodemon) => ("DOWNED BY CACODEMON", "DISPATCH: \"Strafe wide - its plasma orbs lead slow targets.\""),
        DeathCause::Enemy(EnemyKind::HellBaron) => ("DOWNED BY HELL BARON", "DISPATCH: \"Keep range, circle pillars, feed it rockets.\""),
        DeathCause::Enemy(EnemyKind::CarrierDaemon) => ("DOWNED BY CARRIER DAEMON", "DISPATCH: \"Break both blue Shield Pylons to drop its shield.\""),
        DeathCause::HazardPit => ("DOWNED BY LAVA TRENCH", "DISPATCH: \"Dash clean across - air control catches the ledge.\""),
        DeathCause::SelfBlast => ("DOWNED BY OWN BLAST", "DISPATCH: \"Blast Thrusters halves self-damage. Watch your feet.\""),
        DeathCause::BarrelBlast => ("DOWNED BY BARREL BLAST", "DISPATCH: \"Watch red barrels - punch them away or shoot from range.\""),
        DeathCause::Unknown => ("SIGNAL LOST", "DISPATCH: \"Stay above 2 bars and keep moving. New pod ready.\""),
    }
}

// ---------------------------------------------------------------------------
// First-encounter tactical callouts
// ---------------------------------------------------------------------------

/// A first-encounter callout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TacticalHint {
    EnragedImp,
    PhaseStalker,
    JammerFiend,
    SignalTower,
}

/// Violet of the Dead-Zone threats' callouts.
pub const HINT_VIOLET: Color = Color::srgb(0.78, 0.42, 1.0);

impl TacticalHint {
    /// Priority order when several show up on the same frame.
    pub const ALL: [TacticalHint; 4] = [TacticalHint::JammerFiend, TacticalHint::PhaseStalker, TacticalHint::EnragedImp, TacticalHint::SignalTower];

    pub fn text(self) -> &'static str {
        match self {
            TacticalHint::EnragedImp => "DISPATCH: \"0 bars! Static enrages Imps - get to 2+ bars!\"",
            TacticalHint::PhaseStalker => "DISPATCH: \"Purple Stalker blinks in dead zones - shoot flash.\"",
            TacticalHint::JammerFiend => "DISPATCH: \"Jammer Fiend eating your carrier! Kill it first.\"",
            TacticalHint::SignalTower => "DISPATCH: \"Tower ahead! Touch mast (or E in ring) for SOS.\"",
        }
    }

    pub fn color(self) -> Color {
        match self {
            TacticalHint::EnragedImp | TacticalHint::PhaseStalker => HINT_VIOLET,
            TacticalHint::JammerFiend => HAZARD_YELLOW,
            TacticalHint::SignalTower => ACID_GREEN,
        }
    }

    fn bit(self) -> u8 {
        1 << (self as u8)
    }

    /// The callout an alerted demon of `kind` (enraged or not) within
    /// `dist` metres earns, if any.
    pub fn for_enemy(kind: EnemyKind, enraged: bool, alerted: bool, dist: f32) -> Option<TacticalHint> {
        if !alerted || dist.is_nan() || dist > HINT_SIGHT_RANGE {
            return None;
        }
        match kind {
            EnemyKind::Imp if enraged => Some(TacticalHint::EnragedImp),
            EnemyKind::PhaseStalker => Some(TacticalHint::PhaseStalker),
            EnemyKind::JammerFiend => Some(TacticalHint::JammerFiend),
            _ => None,
        }
    }
}

/// Alerted demons further than this never trigger a callout.
pub const HINT_SIGHT_RANGE: f32 = 32.0;
/// The tower callout fires inside this flat distance while still `Searching`.
pub const TOWER_HINT_RANGE: f32 = TOWER_RING_RADIUS + 10.0;
/// Minimum gap between two callouts, so they never stack into a wall of text.
pub const HINT_GAP_SECS: f32 = 4.0;

/// Which callouts already fired this session (never reset: once learned,
/// the toasts stay quiet across runs).
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub struct TutorialHints {
    fired: u8,
    /// Seconds until another callout may fire.
    pub gap: f32,
}

impl TutorialHints {
    pub fn has_fired(&self, hint: TacticalHint) -> bool {
        self.fired & hint.bit() != 0
    }

    /// Fire the highest-priority unfired hint among `seen` (if the gap
    /// allows): marks it and re-arms the gap.
    pub fn take(&mut self, seen: &[TacticalHint]) -> Option<TacticalHint> {
        if self.gap > 0.0 {
            return None;
        }
        let hint = TacticalHint::ALL.into_iter().find(|h| seen.contains(h) && !self.has_fired(*h))?;
        self.fired |= hint.bit();
        self.gap = HINT_GAP_SECS;
        Some(hint)
    }

    pub fn tick(&mut self, dt: f32) {
        self.gap = (self.gap - dt).max(0.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn tactical_callouts(
    time: Res<Time>,
    run: Res<RunStats>,
    mut hints: ResMut<TutorialHints>,
    mut feed: ResMut<HudFeed>,
    signal: Res<SignalState>,
    extraction: Option<Res<ExtractionState>>,
    players: Query<&Transform, With<Player>>,
    enemies: Query<(&Enemy, &Transform)>,
) {
    hints.tick(time.delta_secs());
    if hints.gap > 0.0 || run.mode == RunMode::TimeTrial {
        return;
    }
    let Ok(ptf) = players.single() else { return };
    let mut seen = Vec::new();
    for (e, tf) in &enemies {
        if let Some(h) = TacticalHint::for_enemy(e.kind, e.enraged, e.alerted, tf.translation.distance(ptf.translation))
            && !seen.contains(&h)
        {
            seen.push(h);
        }
    }
    if matches!(extraction.as_deref(), Some(ExtractionState::Searching { .. })) && signal.tower_distance <= TOWER_HINT_RANGE {
        seen.push(TacticalHint::SignalTower);
    }
    if let Some(h) = hints.take(&seen) {
        feed.toast(h.text(), h.color());
    }
}

// ---------------------------------------------------------------------------
// First-run Field Briefing
// ---------------------------------------------------------------------------

/// The three rules of the bunker (short orbital-dispatch radio lines).
pub const BRIEFING_RULES: [&str; 3] = [
    "1. Follow the bars to the Signal Tower.",
    "2. Kill Jammers & purple Dead-Zone demons.",
    "3. Touch Tower mast (or E), survive, extract.",
];
/// Seconds the briefing card stays up (it never blocks input).
pub const BRIEFING_SECS: f32 = 12.0;
/// Fade-out tail of the card.
const BRIEFING_FADE_SECS: f32 = 1.2;

/// Field Briefing card state (the card itself is respawned on every
/// `OnEnter(Playing)` while time remains, e.g. after a pause).
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub struct FieldBriefing {
    /// Seconds left on screen.
    pub remaining: f32,
    /// Shown once this session already.
    pub shown: bool,
}

/// First floor of a fresh profile's first standard / daily run, once per session.
pub fn should_brief(runs_played: u32, run: &RunStats, already_shown: bool) -> bool {
    !already_shown && runs_played == 0 && run.floor == 1 && run.floors_cleared == 0 && run.mode != RunMode::TimeTrial
}

/// Card alpha with `remaining` seconds left.
pub fn briefing_alpha(remaining: f32) -> f32 {
    if !remaining.is_finite() { 0.0 } else { (remaining / BRIEFING_FADE_SECS).clamp(0.0, 1.0) }
}

#[derive(Component)]
struct BriefingCard;

fn clear_briefing(mut brief: ResMut<FieldBriefing>) {
    brief.remaining = 0.0;
}

fn arm_and_spawn_briefing(
    mut commands: Commands,
    store: Option<Res<ProfileStore>>,
    run: Res<RunStats>,
    ui_scale: Option<Res<UiScale>>,
    mut brief: ResMut<FieldBriefing>,
) {
    if run.mode == RunMode::TimeTrial {
        brief.remaining = 0.0;
        return;
    }
    let runs = store.map_or(1, |s| s.profile.stats.runs_played);
    if should_brief(runs, &run, brief.shown) {
        brief.shown = true;
        brief.remaining = BRIEFING_SECS;
    }
    if brief.remaining <= 0.0 {
        return;
    }
    let boost = crate::hud::portrait_text_boost(ui_scale.map_or(1.0, |s| s.0));
    let w = (560.0 * boost).min(1160.0);
    let card = commands
        .spawn((
            DespawnOnExit(AppState::Playing),
            BriefingCard,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(96.0),
                left: Val::Percent(50.0),
                width: Val::Px(w),
                margin: UiRect::left(Val::Px(-w * 0.5)),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(5.0 * boost),
                padding: UiRect::axes(Val::Px(16.0), Val::Px(10.0)),
                border: UiRect { left: Val::Px(4.0), ..UiRect::all(Val::Px(1.0)) },
                ..default()
            },
            BorderColor::all(HAZARD_YELLOW),
            BackgroundColor(INK_BLACK.with_alpha(0.86)),
        ))
        .id();
    commands.spawn((ChildOf(card), crate::hud::text("ORBITAL DISPATCH // RESCUE-07", 13.0 * boost, HAZARD_YELLOW)));
    for rule in BRIEFING_RULES {
        commands.spawn((ChildOf(card), crate::hud::text(rule, 17.0 * boost, BONE_TEXT)));
    }
    commands.spawn((ChildOf(card), crate::hud::text("TAP OR [H] TO DISMISS  //  AUTO-HIDES", 11.0 * boost, ASH_DIM)));
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn tick_briefing(
    mut commands: Commands,
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    ptr: Option<Res<UiPointer>>,
    mut brief: ResMut<FieldBriefing>,
    cards: Query<(Entity, &ComputedNode, &UiGlobalTransform, Option<&Children>), With<BriefingCard>>,
    mut colors: Query<(Option<&mut TextColor>, Option<&mut BackgroundColor>, Option<&mut BorderColor>)>,
) {
    if brief.remaining <= 0.0 {
        return;
    }
    let tapped = ptr.as_deref().is_some_and(|p| p.nearest_click(cards.iter().map(|(e, n, tf, _)| (e, n, tf)), None).is_some());
    let dismiss = keys.just_pressed(KeyCode::KeyH) || tapped;
    // Leave only the fade tail on a dismiss.
    brief.remaining = if dismiss { brief.remaining.min(0.25) } else { brief.remaining } - time.delta_secs();
    let alpha = briefing_alpha(brief.remaining);
    for (e, _, _, children) in &cards {
        if brief.remaining <= 0.0 {
            commands.entity(e).despawn();
            continue;
        }
        if alpha >= 1.0 {
            continue;
        }
        for target in std::iter::once(e).chain(children.into_iter().flatten().copied()) {
            if let Ok((t, bg, border)) = colors.get_mut(target) {
                if let Some(mut t) = t {
                    t.0 = t.0.with_alpha(alpha);
                }
                if let Some(mut bg) = bg {
                    bg.0 = INK_BLACK.with_alpha(0.86 * alpha);
                }
                if let Some(mut b) = border {
                    *b = BorderColor::all(HAZARD_YELLOW.with_alpha(alpha));
                }
            }
        }
    }
}

/// HUD-side onboarding (callouts + briefing). Added by `HudPlugin`.
pub struct OnboardingPlugin;

impl Plugin for OnboardingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TutorialHints>()
            .init_resource::<FieldBriefing>()
            .add_systems(OnEnter(AppState::MainMenu), clear_briefing)
            .add_systems(OnEnter(AppState::GameOver), clear_briefing)
            .add_systems(OnEnter(AppState::Victory), clear_briefing)
            .add_systems(OnEnter(AppState::Playing), arm_and_spawn_briefing)
            .add_systems(Update, (tactical_callouts, tick_briefing).in_set(GameSet::Ui));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_death_cause_has_a_headline_and_tip() {
        let mut causes: Vec<DeathCause> = EnemyKind::ALL.into_iter().map(DeathCause::Enemy).collect();
        causes.extend([DeathCause::EnragedImp, DeathCause::HazardPit, DeathCause::SelfBlast, DeathCause::BarrelBlast, DeathCause::Unknown]);
        for c in causes {
            for bars in [0, 1, 3, 5] {
                let (head, tip) = death_cause_tip(c, bars);
                assert!(!head.is_empty() && tip.len() > 20, "{c:?}");
                assert_eq!(head, head.to_ascii_uppercase(), "{c:?}");
                assert!(tip.is_ascii(), "the default font has no em dash: {tip}");
            }
        }
        assert_eq!(DeathCause::from_enemy(EnemyKind::Imp, true), DeathCause::EnragedImp);
        assert_eq!(DeathCause::from_enemy(EnemyKind::Imp, false), DeathCause::Enemy(EnemyKind::Imp));
        assert_eq!(death_cause_tip(DeathCause::Enemy(EnemyKind::PhaseStalker), 3).0, "DOWNED BY PHASE STALKER");
        assert_eq!(death_cause_tip(DeathCause::EnragedImp, 4).0, "DOWNED BY ENRAGED IMP");
        assert_eq!(death_cause_tip(DeathCause::Enemy(EnemyKind::Imp), 0).0, "DOWNED BY IMP");
        assert!(death_cause_tip(DeathCause::Enemy(EnemyKind::JammerFiend), 0).1.contains("9.5m Dead Zone"));
        assert!(death_cause_tip(DeathCause::Enemy(EnemyKind::RelaySniper), 2).1.contains("line-of-sight"));
        assert!(death_cause_tip(DeathCause::Enemy(EnemyKind::CarrierDaemon), 2).1.contains("Shield Pylons"));
        assert_eq!(death_cause_tip(DeathCause::Enemy(EnemyKind::Cacodemon), 2).0, "DOWNED BY CACODEMON");
        assert_eq!(death_cause_tip(DeathCause::Enemy(EnemyKind::HellBaron), 2).0, "DOWNED BY HELL BARON");
        assert_eq!(death_cause_tip(DeathCause::HazardPit, 2).0, "DOWNED BY LAVA TRENCH");
        assert!(death_cause_tip(DeathCause::SelfBlast, 2).1.contains("Blast Thrusters"));
        assert_eq!(death_cause_tip(DeathCause::BarrelBlast, 2).0, "DOWNED BY BARREL BLAST");
    }

    #[test]
    fn enemy_sightings_map_to_callouts() {
        use EnemyKind::*;
        assert_eq!(TacticalHint::for_enemy(Imp, true, true, 10.0), Some(TacticalHint::EnragedImp));
        assert_eq!(TacticalHint::for_enemy(Imp, false, true, 10.0), None, "a calm Imp needs no lesson");
        assert_eq!(TacticalHint::for_enemy(PhaseStalker, false, true, 10.0), Some(TacticalHint::PhaseStalker));
        assert_eq!(TacticalHint::for_enemy(JammerFiend, false, true, 10.0), Some(TacticalHint::JammerFiend));
        assert_eq!(TacticalHint::for_enemy(JammerFiend, false, false, 10.0), None, "unalerted demons stay quiet");
        assert_eq!(TacticalHint::for_enemy(PhaseStalker, false, true, HINT_SIGHT_RANGE + 1.0), None);
        assert_eq!(TacticalHint::for_enemy(PhaseStalker, false, true, f32::NAN), None);
        for k in [Cacodemon, HellBaron, RelaySniper, CarrierDaemon] {
            assert_eq!(TacticalHint::for_enemy(k, true, true, 1.0), None, "{k:?}");
        }
        for h in TacticalHint::ALL {
            assert!(h.text().is_ascii() && h.text().len() <= 64, "{h:?} fits one phone line");
        }
    }

    #[test]
    fn callouts_fire_once_each_and_never_stack() {
        let mut hints = TutorialHints::default();
        let all = [TacticalHint::EnragedImp, TacticalHint::SignalTower, TacticalHint::PhaseStalker, TacticalHint::JammerFiend];
        // Priority: the Fiend first, then the gap holds everything else back.
        assert_eq!(hints.take(&all), Some(TacticalHint::JammerFiend));
        assert_eq!(hints.take(&all), None, "gap");
        hints.tick(HINT_GAP_SECS * 0.5);
        assert_eq!(hints.take(&all), None, "gap still running");
        let mut fired = vec![TacticalHint::JammerFiend];
        for _ in 0..10 {
            hints.tick(HINT_GAP_SECS);
            if let Some(h) = hints.take(&all) {
                assert!(!fired.contains(&h), "{h:?} fired twice");
                fired.push(h);
            }
        }
        assert_eq!(fired, TacticalHint::ALL.to_vec());
        assert!(TacticalHint::ALL.iter().all(|h| hints.has_fired(*h)));
        hints.tick(100.0);
        assert_eq!(hints.take(&all), None, "every callout is spent for the session");
        let mut fresh = TutorialHints::default();
        assert_eq!(fresh.take(&[]), None);
        assert_eq!(fresh.gap, 0.0, "nothing seen keeps the gap open");
    }

    #[test]
    fn briefing_only_on_a_fresh_profiles_first_floor() {
        let run = RunStats::default();
        assert!(should_brief(0, &run, false));
        assert!(!should_brief(0, &run, true), "once per session");
        assert!(!should_brief(1, &run, false), "veterans skip it");
        assert!(!should_brief(0, &RunStats { floor: 2, floors_cleared: 1, ..default() }, false));
        assert!(!should_brief(0, &RunStats { mode: RunMode::TimeTrial, ..default() }, false));
        assert_eq!(briefing_alpha(BRIEFING_SECS), 1.0);
        assert!(briefing_alpha(BRIEFING_FADE_SECS * 0.5) < 1.0);
        assert_eq!(briefing_alpha(-1.0), 0.0);
        assert_eq!(briefing_alpha(f32::NAN), 0.0);
        for r in BRIEFING_RULES {
            assert!(r.is_ascii() && r.len() <= 48, "{r}");
        }
    }
}
