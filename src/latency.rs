//! Just-In-Time (JIT) low-latency frame pacing for Bevy's pipelined renderer.
//!
//! # Why this matters for input lag
//!
//! With Bevy's default `PipelinedRenderingPlugin`, Frame N+1 starts its `winit`
//! input poll + `Main` simulation immediately after Frame N is extracted to the
//! render thread. When rendering takes longer than simulation (e.g. `T_render =
//! 20 ms`, `T_sim = 1.5 ms`), Frame N+1 finishes simulation in `1.5 ms` and then
//! **blocks inside `renderer_extract` for `18.5 ms`** waiting for Frame N to
//! finish rendering:
//! - While blocked, `winit` cannot drain new OS mouse/keyboard input.
//! - Frame N+1's simulated camera pose and shots sit `18.5 ms` stale before they
//!   are even extracted to the renderer.
//! - Total software input-to-render-complete latency is `2 * T_render` instead
//!   of `~T_render + T_sim`.
//!
//! # How JIT pacing fixes it (without losing FPS or stalling main-thread tasks)
//!
//! Bevy's [`RenderExtractApp`] schedule runs on the main thread right *after*
//! Frame N is dispatched to the render thread and right *before* `winit` polls
//! OS input for Frame N+1. By waiting in `RenderExtractApp` for
//! `max(0, render_p25 - main_est - safety_margin)`:
//! 1. We pump Bevy's [`MainThreadExecutor`] during the wait so any main-thread
//!    task submitted by the render thread (e.g. X11 swapchain acquire/present or
//!    screenshot readback) executes immediately without stalling.
//! 2. We wake up *instantly* via a [`Condvar`] if Frame N finishes early on the
//!    render thread.
//! 3. Using the rolling minimum of the last 6 render durations prevents a
//!    single slow spike from causing over-sleeping on the next frame (preserving
//!    both average FPS and 1% lows).
//!
//! Rollback / A/B switch: `SEGNALE_NO_LOW_LATENCY=1` disables JIT pacing.

#![cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use bevy::ecs::schedule::{MainThreadExecutor, ScheduleLabel, SingleThreadedExecutor};
use bevy::prelude::*;
use bevy::render::pipelined_rendering::RenderExtractApp;
use bevy::render::{ExtractSchedule, Render, RenderApp, RenderSystems};

use crate::state::AppState;

/// Desktop rollback / A/B switch: `SEGNALE_NO_LOW_LATENCY=1` restores Bevy's
/// default eager simulation-before-wait pipelining.
pub const NO_LOW_LATENCY_ENV: &str = "SEGNALE_NO_LOW_LATENCY";

/// Target safety cushion (microseconds) before the predicted end of the in-flight
/// render frame so simulation finishes just before `renderer_extract` without
/// starving the render thread.
const SAFETY_MARGIN_US: f64 = 800.0;
/// Never delay more than 250 ms even after a one-off hitch.
const MAX_WAIT_US: f64 = 250_000.0;
/// Minimum render duration (us) before pacing activates (skip pacing at >500 FPS).
const MIN_RENDER_FOR_PACING_US: f64 = 2_000.0;
/// Max sleep slice while pumping [`MainThreadExecutor`] tasks (500 us).
const PUMP_SLICE: Duration = Duration::from_micros(500);
/// Rolling window size for lower-envelope render duration estimation.
const RENDER_HIST_LEN: usize = 6;

/// Parse `SEGNALE_NO_LOW_LATENCY` env var (`true` = pacing enabled).
pub fn low_latency_enabled_by_env(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some(v) if v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("off"))
}

fn low_latency_enabled_in_process() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        let on = low_latency_enabled_by_env(std::env::var(NO_LOW_LATENCY_ENV).ok().as_deref());
        if !on {
            info!("latency: JIT low-latency pacing disabled by {NO_LOW_LATENCY_ENV}");
        }
        on
    })
}

/// Pure wait-budget calculation (unit-tested).
///
/// Given conservative render duration `render_us`, smoothed main-world duration
/// `main_us`, and `safety_us`, returns how many microseconds to wait after
/// dispatch before polling OS input and running the next main frame.
pub fn compute_pacing_wait_us(render_us: f64, main_us: f64, safety_us: f64) -> f64 {
    if !render_us.is_finite() || !main_us.is_finite() || render_us < MIN_RENDER_FOR_PACING_US {
        return 0.0;
    }
    (render_us - main_us.max(0.0) - safety_us.max(0.0)).clamp(0.0, MAX_WAIT_US)
}

/// Conservative rolling minimum of recent render durations (ignores transient
/// spikes so JIT pacing never starves the render thread or hurts 1% lows).
pub fn render_lower_envelope_us(samples: &[f64]) -> f64 {
    samples
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > 0.0)
        .reduce(f64::min)
        .unwrap_or(0.0)
}

struct PacingState {
    /// True only while `AppState::Playing` (menus / shader warmup skip pacing).
    playing: bool,
    /// Monotonic counter incremented when a frame is extracted and dispatched.
    dispatched_gen: u64,
    /// Monotonic counter incremented when the render thread finishes a frame.
    completed_gen: u64,
    /// Timestamp when the current frame started `Main::First`.
    main_start: Option<Instant>,
    /// Timestamp when the in-flight frame was handed off in `ExtractSchedule`.
    extract_at: Option<Instant>,
    /// Timestamp when the render thread began `Render` schedule.
    render_start: Option<Instant>,
    /// Smoothed main-world duration (us), biased upward for safety.
    main_est_us: f64,
    /// Ring buffer of recent render-world durations (us).
    render_hist: [f64; RENDER_HIST_LEN],
    render_hist_len: usize,
    render_hist_head: usize,
}

impl Default for PacingState {
    fn default() -> Self {
        Self {
            playing: false,
            dispatched_gen: 0,
            completed_gen: 0,
            main_start: None,
            extract_at: None,
            render_start: None,
            main_est_us: 2_000.0,
            render_hist: [0.0; RENDER_HIST_LEN],
            render_hist_len: 0,
            render_hist_head: 0,
        }
    }
}

#[derive(Resource, Clone)]
struct PacingHandle(Arc<(Mutex<PacingState>, Condvar)>);

/// Installs Just-In-Time low-latency frame pacing when Bevy's pipelined
/// renderer (`RenderExtractApp`) is active.
pub struct LowLatencyPacingPlugin;

impl Plugin for LowLatencyPacingPlugin {
    fn build(&self, app: &mut App) {
        if !low_latency_enabled_in_process() {
            return;
        }
        if app.get_sub_app(RenderExtractApp).is_none() || app.get_sub_app(RenderApp).is_none() {
            return;
        }
        let handle = PacingHandle(Arc::new((Mutex::new(PacingState::default()), Condvar::new())));
        app.insert_resource(handle.clone())
            .add_systems(First, record_main_start)
            .add_systems(Last, record_main_end);

        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .insert_resource(handle.clone())
                .add_systems(ExtractSchedule, record_extract_dispatch)
                .add_systems(Render, record_render_start.before(RenderSystems::ExtractCommands))
                .add_systems(Render, record_render_complete.after(RenderSystems::PostCleanup));
        }

        if let Some(extract_app) = app.get_sub_app_mut(RenderExtractApp) {
            extract_app.update_schedule = Some(Main.intern());
            // Run on the actual main thread so `MainThreadExecutor::ticker()`
            // returns `Some` and render-thread main-thread tasks (X11 swapchain
            // acquire/present, screenshot readback) are pumped during the wait.
            extract_app.edit_schedule(Main, |s| {
                s.set_executor(SingleThreadedExecutor::new());
            });
            extract_app
                .insert_resource(handle)
                .add_systems(Main, pace_before_input_poll);
        }
    }

    fn finish(&self, app: &mut App) {
        // Share the main world's `MainThreadExecutor` with `RenderExtractApp` so
        // `pace_before_input_poll` can pump render-thread main-thread tasks while
        // waiting (prevents stalling X11 swapchain / screenshot tasks).
        if let Some(executor) = app.world().get_resource::<MainThreadExecutor>().cloned()
            && let Some(extract_app) = app.get_sub_app_mut(RenderExtractApp)
        {
            extract_app.insert_resource(executor);
        }
    }
}

fn record_main_start(h: Res<PacingHandle>, state: Option<Res<State<AppState>>>) {
    let now = Instant::now();
    let playing = state.is_some_and(|s| *s.get() == AppState::Playing);
    if let Ok(mut s) = h.0.0.lock() {
        s.playing = playing;
        s.main_start = Some(now);
    }
}

fn record_main_end(h: Res<PacingHandle>) {
    let now = Instant::now();
    if let Ok(mut s) = h.0.0.lock()
        && let Some(start) = s.main_start.take()
    {
        let dur_us = now.saturating_duration_since(start).as_secs_f64() * 1_000_000.0;
        let alpha = if dur_us > s.main_est_us { 0.20 } else { 0.10 };
        s.main_est_us = s.main_est_us * (1.0 - alpha) + dur_us.min(25_000.0) * alpha;
    }
}

fn record_extract_dispatch(h: Res<PacingHandle>) {
    let now = Instant::now();
    if let Ok(mut s) = h.0.0.lock() {
        s.dispatched_gen = s.dispatched_gen.wrapping_add(1);
        s.extract_at = Some(now);
    }
}

fn record_render_start(h: Res<PacingHandle>) {
    let now = Instant::now();
    if let Ok(mut s) = h.0.0.lock() {
        s.render_start = Some(now);
    }
}

fn record_render_complete(h: Res<PacingHandle>) {
    let now = Instant::now();
    let (lock, cvar) = &*h.0;
    if let Ok(mut s) = lock.lock() {
        if let Some(start) = s.render_start.take() {
            let dur_us = now.saturating_duration_since(start).as_secs_f64() * 1_000_000.0;
            let head = s.render_hist_head;
            s.render_hist[head] = dur_us;
            s.render_hist_head = (head + 1) % RENDER_HIST_LEN;
            s.render_hist_len = (s.render_hist_len + 1).min(RENDER_HIST_LEN);
        }
        s.completed_gen = s.dispatched_gen;
        cvar.notify_one();
    }
}

/// Runs in `RenderExtractApp::Main` right after `Extract` dispatches Frame N
/// and right before `winit` polls OS input for Frame N+1.
fn pace_before_input_poll(h: Res<PacingHandle>, executor: Option<Res<MainThreadExecutor>>) {
    let ticker = executor.as_ref().and_then(|e| e.0.ticker());
    let pump = || {
        if let Some(t) = &ticker {
            while t.try_tick() {}
        }
    };
    pump();

    let (lock, cvar) = &*h.0;
    let Ok(mut s) = lock.lock() else { return };
    if !s.playing || s.render_hist_len < 3 {
        return;
    }
    let target_gen = s.dispatched_gen;
    if target_gen == 0 || s.completed_gen >= target_gen {
        return;
    }
    let render_env = render_lower_envelope_us(&s.render_hist[..s.render_hist_len]);
    let wait_us = compute_pacing_wait_us(render_env, s.main_est_us, SAFETY_MARGIN_US);
    if wait_us < 300.0 {
        return;
    }
    let base = s.extract_at.unwrap_or_else(Instant::now);
    let deadline = base + Duration::from_secs_f64(wait_us / 1_000_000.0);
    loop {
        if s.completed_gen >= target_gen {
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let rem = deadline.saturating_duration_since(now).min(PUMP_SLICE);
        let Ok((guard, _)) = cvar.wait_timeout(s, rem) else {
            return;
        };
        s = guard;
        if s.completed_gen >= target_gen {
            break;
        }
        // Release the mutex before pumping main-thread tasks so the render
        // thread never contends with `pump()`.
        drop(s);
        pump();
        let Ok(guard) = lock.lock() else { return };
        s = guard;
    }
    drop(s);
    pump();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_and_wait_budget_behave_safely() {
        assert!(low_latency_enabled_by_env(None));
        assert!(low_latency_enabled_by_env(Some("0")));
        assert!(!low_latency_enabled_by_env(Some("1")));
        assert!(!low_latency_enabled_by_env(Some("true")));
        assert!(!low_latency_enabled_by_env(Some("off")));

        // Fast render (< 2 ms) -> no wait.
        assert_eq!(compute_pacing_wait_us(1_500.0, 400.0, 1_000.0), 0.0);
        // Normal render: 16 ms render, 1.2 ms main, 1.0 ms safety -> 13.8 ms wait.
        let w = compute_pacing_wait_us(16_000.0, 1_200.0, 1_000.0);
        assert!((w - 13_800.0).abs() < 1e-3);
        // CPU-bound frame (main > render) -> 0 wait (never adds lag).
        assert_eq!(compute_pacing_wait_us(5_000.0, 7_000.0, 1_000.0), 0.0);
        // Extreme hitch is clamped to MAX_WAIT_US.
        assert_eq!(compute_pacing_wait_us(1_000_000.0, 1_000.0, 1_000.0), MAX_WAIT_US);
        // Non-finite inputs never panic or wait.
        assert_eq!(compute_pacing_wait_us(f64::NAN, 1_000.0, 1_000.0), 0.0);
        // Lower-envelope tracks rolling minimum and ignores single-frame spikes.
        assert_eq!(render_lower_envelope_us(&[32.0, 34.0, 35.0, 90.0, 33.0, 34.0]), 32.0);
        assert_eq!(render_lower_envelope_us(&[]), 0.0);
    }
}
