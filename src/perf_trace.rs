//! Opt-in frame-time, stage-breakdown, GPU-pass, and input-latency profiler.
//!
//! Completely inert (zero systems, zero overhead) unless `SEGNALE_PERF_TRACE`
//! is set to an output JSON path on native desktop builds. When enabled, it
//! instruments every `Playing` frame across both the main world and render
//! world, collects Bevy `RenderDiagnosticsPlugin` pass timings, and writes a
//! summary JSON on exit (or drop).

#![cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bevy::diagnostic::DiagnosticsStore;
use bevy::prelude::*;
use bevy::render::diagnostic::RenderDiagnosticsPlugin;
use bevy::render::{ExtractSchedule, Render, RenderApp, RenderSystems};

use crate::state::{AppState, GameSet};

/// Env var enabling the profiler and selecting the JSON output file.
pub const PERF_TRACE_ENV: &str = "SEGNALE_PERF_TRACE";
/// Optional opt-in (`SEGNALE_PERF_GPU_DIAG=1`) enabling Bevy's Vulkan
/// timestamp and pipeline-statistics queries alongside CPU frame tracing.
/// Off by default so GPU query overhead does not skew frame-time benchmarks.
pub const PERF_GPU_DIAG_ENV: &str = "SEGNALE_PERF_GPU_DIAG";

#[derive(Default, Clone)]
struct FrameRecord {
    playing: bool,
    frame_ms: f64,
    pre_update_us: f64,
    input_us: f64,
    movement_us: f64,
    world_us: f64,
    signal_us: f64,
    combat_us: f64,
    ui_us: f64,
    post_update_us: f64,
    main_total_us: f64,
    input_to_look_us: f64,
    input_to_move_us: f64,
    input_to_combat_us: f64,
    // Filled when RenderApp processes this frame:
    sim_to_extract_wait_us: f64,
    extract_us: f64,
    input_to_extract_us: f64,
    render_queue_prep_us: f64,
    render_execute_us: f64,
    render_total_us: f64,
    input_to_render_done_us: f64,
    has_render: bool,
}

#[derive(Default)]
struct InFlightFrame {
    t_first: Option<Instant>,
    t_pre_end: Option<Instant>,
    t_input_end: Option<Instant>,
    t_move_end: Option<Instant>,
    t_world_end: Option<Instant>,
    t_signal_end: Option<Instant>,
    t_combat_end: Option<Instant>,
    t_ui_end: Option<Instant>,
    t_last: Option<Instant>,
    playing: bool,
}

struct TraceShared {
    out_path: PathBuf,
    prev_first: Option<Instant>,
    current: InFlightFrame,
    /// Snapshot handed off from MainWorld::Last to RenderApp::Extract.
    pending_for_extract: Option<(usize, Instant, Instant)>, // (record_idx, t_first, t_last)
    /// Snapshot handed off from Extract to Render schedule.
    active_render: Option<(usize, Instant, Instant, Instant)>, // (record_idx, t_first, t_render_start, t_before_render)
    records: Vec<FrameRecord>,
    /// Per-diagnostic-path samples captured during `Playing`.
    diag_samples: BTreeMap<String, Vec<f64>>,
    flushed: bool,
}

impl TraceShared {
    fn flush(&mut self) {
        if self.flushed {
            return;
        }
        self.flushed = true;
        // Filter to steady Playing frames (skip first 15 frames of Playing to
        // exclude floor-load/warmup transients, while also reporting all Playing).
        let playing: Vec<&FrameRecord> = self.records.iter().filter(|r| r.playing && r.frame_ms > 0.0).collect();
        let steady: Vec<&FrameRecord> = if playing.len() > 20 { playing[15..].to_vec() } else { playing.clone() };

        let summarize = |vals: Vec<f64>| -> serde_json::Value {
            if vals.is_empty() {
                return serde_json::json!({"n": 0});
            }
            let mut s = vals;
            s.sort_by(|a, b| a.total_cmp(b));
            let n = s.len();
            let sum: f64 = s.iter().sum();
            let avg = sum / n as f64;
            let pct = |p: f64| -> f64 {
                let idx = (((n as f64 - 1.0) * p).round() as usize).min(n - 1);
                s[idx]
            };
            let worst_1pct_n = (n / 100).max(1);
            let worst_1pct_avg = s[n - worst_1pct_n..].iter().sum::<f64>() / worst_1pct_n as f64;
            serde_json::json!({
                "n": n,
                "avg": avg,
                "min": s[0],
                "p50": pct(0.50),
                "p95": pct(0.95),
                "p99": pct(0.99),
                "worst_1pct": worst_1pct_avg,
                "max": s[n - 1],
            })
        };

        let make_section = |recs: &[&FrameRecord]| -> serde_json::Value {
            let fms: Vec<f64> = recs.iter().map(|r| r.frame_ms).collect();
            let avg_ms = if fms.is_empty() { 0.0 } else { fms.iter().sum::<f64>() / fms.len() as f64 };
            let fstats = summarize(fms);
            let worst_1pct_ms = fstats.get("worst_1pct").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let render_recs: Vec<&FrameRecord> = recs.iter().copied().filter(|r| r.has_render).collect();
            serde_json::json!({
                "frames": recs.len(),
                "fps_avg": if avg_ms > 0.0 { 1000.0 / avg_ms } else { 0.0 },
                "fps_1pct_low": if worst_1pct_ms > 0.0 { 1000.0 / worst_1pct_ms } else { 0.0 },
                "frame_ms": fstats,
                "main_total_us": summarize(recs.iter().map(|r| r.main_total_us).collect()),
                "pre_update_us": summarize(recs.iter().map(|r| r.pre_update_us).collect()),
                "input_us": summarize(recs.iter().map(|r| r.input_us).collect()),
                "movement_us": summarize(recs.iter().map(|r| r.movement_us).collect()),
                "world_us": summarize(recs.iter().map(|r| r.world_us).collect()),
                "signal_us": summarize(recs.iter().map(|r| r.signal_us).collect()),
                "combat_us": summarize(recs.iter().map(|r| r.combat_us).collect()),
                "ui_us": summarize(recs.iter().map(|r| r.ui_us).collect()),
                "post_update_us": summarize(recs.iter().map(|r| r.post_update_us).collect()),
                "input_to_look_us": summarize(recs.iter().map(|r| r.input_to_look_us).collect()),
                "input_to_move_us": summarize(recs.iter().map(|r| r.input_to_move_us).collect()),
                "input_to_combat_us": summarize(recs.iter().map(|r| r.input_to_combat_us).collect()),
                "sim_to_extract_wait_us": summarize(render_recs.iter().map(|r| r.sim_to_extract_wait_us).collect()),
                "extract_us": summarize(render_recs.iter().map(|r| r.extract_us).collect()),
                "input_to_extract_us": summarize(render_recs.iter().map(|r| r.input_to_extract_us).collect()),
                "render_queue_prep_us": summarize(render_recs.iter().map(|r| r.render_queue_prep_us).collect()),
                "render_execute_us": summarize(render_recs.iter().map(|r| r.render_execute_us).collect()),
                "render_total_us": summarize(render_recs.iter().map(|r| r.render_total_us).collect()),
                "input_to_render_done_us": summarize(render_recs.iter().map(|r| r.input_to_render_done_us).collect()),
            })
        };

        let mut diags = serde_json::Map::new();
        for (k, v) in &self.diag_samples {
            diags.insert(k.clone(), summarize(v.clone()));
        }

        let out = serde_json::json!({
            "total_frames_recorded": self.records.len(),
            "all_playing": make_section(&playing),
            "steady_playing": make_section(&steady),
            "render_diagnostics": diags,
        });
        if let Some(parent) = self.out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match serde_json::to_string_pretty(&out) {
            Ok(s) => {
                if let Err(e) = std::fs::write(&self.out_path, s) {
                    warn!("perf_trace: failed to write {}: {e}", self.out_path.display());
                } else {
                    info!("perf_trace: wrote {} ({} playing frames)", self.out_path.display(), playing.len());
                }
            }
            Err(e) => warn!("perf_trace: serialize failed: {e}"),
        }
    }
}

#[derive(Resource, Clone)]
struct PerfTraceHandle(Arc<Mutex<TraceShared>>);

impl Drop for PerfTraceHandle {
    fn drop(&mut self) {
        if let Ok(mut g) = self.0.lock() {
            g.flush();
        }
    }
}

pub struct PerfTracePlugin;

impl Plugin for PerfTracePlugin {
    fn build(&self, app: &mut App) {
        let Ok(path) = std::env::var(PERF_TRACE_ENV) else { return };
        let path = path.trim();
        if path.is_empty() {
            return;
        }
        let shared = Arc::new(Mutex::new(TraceShared {
            out_path: PathBuf::from(path),
            prev_first: None,
            current: InFlightFrame::default(),
            pending_for_extract: None,
            active_render: None,
            records: Vec::with_capacity(4096),
            diag_samples: BTreeMap::new(),
            flushed: false,
        }));
        let handle = PerfTraceHandle(shared.clone());

        let enable_gpu_diag = matches!(
            std::env::var(PERF_GPU_DIAG_ENV).ok().as_deref().map(str::trim),
            Some("1") | Some("true") | Some("TRUE")
        );
        if enable_gpu_diag && app.get_sub_app(RenderApp).is_some() {
            app.add_plugins(RenderDiagnosticsPlugin::default());
        }

        app.insert_resource(handle.clone())
            .add_systems(First, mark_first)
            .add_systems(PreUpdate, mark_pre_end.after(bevy::input::InputSystems))
            .add_systems(
                Update,
                (
                    mark_input_end.after(GameSet::Input).before(GameSet::Movement),
                    mark_move_end.after(GameSet::Movement).before(GameSet::World),
                    mark_world_end.after(GameSet::World).before(GameSet::Signal),
                    mark_signal_end.after(GameSet::Signal).before(GameSet::Combat),
                    mark_combat_end.after(GameSet::Combat).before(GameSet::Ui),
                    mark_ui_end.after(GameSet::Ui),
                )
                    .run_if(in_state(AppState::Playing)),
            )
            .add_systems(Last, mark_last_and_sample_diags);

        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .insert_resource(handle)
                .add_systems(ExtractSchedule, mark_extract_start)
                .add_systems(Render, mark_render_start.before(RenderSystems::ExtractCommands))
                .add_systems(Render, mark_before_render_graph.after(RenderSystems::PrepareBindGroups).before(RenderSystems::Render))
                .add_systems(Render, mark_render_end.after(RenderSystems::PostCleanup));
        }
    }
}

fn mark_first(h: Res<PerfTraceHandle>, state: Option<Res<State<AppState>>>) {
    let now = Instant::now();
    let playing = state.is_some_and(|s| *s.get() == AppState::Playing);
    if let Ok(mut g) = h.0.lock() {
        g.current = InFlightFrame { t_first: Some(now), playing, ..Default::default() };
    }
}

fn mark_pre_end(h: Res<PerfTraceHandle>) {
    let now = Instant::now();
    if let Ok(mut g) = h.0.lock() {
        g.current.t_pre_end = Some(now);
    }
}

fn mark_input_end(h: Res<PerfTraceHandle>) {
    let now = Instant::now();
    if let Ok(mut g) = h.0.lock() {
        g.current.t_input_end = Some(now);
    }
}

fn mark_move_end(h: Res<PerfTraceHandle>) {
    let now = Instant::now();
    if let Ok(mut g) = h.0.lock() {
        g.current.t_move_end = Some(now);
    }
}

fn mark_world_end(h: Res<PerfTraceHandle>) {
    let now = Instant::now();
    if let Ok(mut g) = h.0.lock() {
        g.current.t_world_end = Some(now);
    }
}

fn mark_signal_end(h: Res<PerfTraceHandle>) {
    let now = Instant::now();
    if let Ok(mut g) = h.0.lock() {
        g.current.t_signal_end = Some(now);
    }
}

fn mark_combat_end(h: Res<PerfTraceHandle>) {
    let now = Instant::now();
    if let Ok(mut g) = h.0.lock() {
        g.current.t_combat_end = Some(now);
    }
}

fn mark_ui_end(h: Res<PerfTraceHandle>) {
    let now = Instant::now();
    if let Ok(mut g) = h.0.lock() {
        g.current.t_ui_end = Some(now);
    }
}

fn us_between(a: Option<Instant>, b: Option<Instant>) -> f64 {
    match (a, b) {
        (Some(a), Some(b)) if b >= a => b.duration_since(a).as_secs_f64() * 1_000_000.0,
        _ => 0.0,
    }
}

fn mark_last_and_sample_diags(
    h: Res<PerfTraceHandle>,
    diags: Option<Res<DiagnosticsStore>>,
    mut exit: MessageReader<AppExit>,
) {
    let now = Instant::now();
    let exiting = exit.read().next().is_some();
    if let Ok(mut g) = h.0.lock() {
        g.current.t_last = Some(now);
        let c = std::mem::take(&mut g.current);
        let frame_ms = match (g.prev_first, c.t_first) {
            (Some(p), Some(t)) if t >= p => t.duration_since(p).as_secs_f64() * 1000.0,
            _ => 0.0,
        };
        if let Some(t) = c.t_first {
            g.prev_first = Some(t);
        }
        let rec = FrameRecord {
            playing: c.playing,
            frame_ms,
            pre_update_us: us_between(c.t_first, c.t_pre_end),
            input_us: us_between(c.t_pre_end, c.t_input_end),
            movement_us: us_between(c.t_input_end, c.t_move_end),
            world_us: us_between(c.t_move_end, c.t_world_end),
            signal_us: us_between(c.t_world_end, c.t_signal_end),
            combat_us: us_between(c.t_signal_end, c.t_combat_end),
            ui_us: us_between(c.t_combat_end, c.t_ui_end),
            post_update_us: us_between(c.t_ui_end.or(c.t_pre_end), c.t_last),
            main_total_us: us_between(c.t_first, c.t_last),
            input_to_look_us: us_between(c.t_first, c.t_input_end),
            input_to_move_us: us_between(c.t_first, c.t_move_end),
            input_to_combat_us: us_between(c.t_first, c.t_combat_end),
            ..Default::default()
        };
        let is_playing = rec.playing;
        let idx = g.records.len();
        let t_first = c.t_first;
        g.records.push(rec);
        if let Some(tf) = t_first {
            g.pending_for_extract = Some((idx, tf, now));
        }
        if is_playing && let Some(diags) = diags {
            for d in diags.iter() {
                if let Some(v) = d.value() && v.is_finite() {
                    g.diag_samples.entry(d.path().as_str().to_string()).or_default().push(v);
                }
            }
        }
        if exiting {
            g.flush();
        }
    }
}

fn mark_extract_start(h: Res<PerfTraceHandle>) {
    let now = Instant::now();
    if let Ok(mut g) = h.0.lock()
        && let Some((idx, t_first, t_last)) = g.pending_for_extract.take()
        && let Some(rec) = g.records.get_mut(idx)
    {
        rec.sim_to_extract_wait_us = now.saturating_duration_since(t_last).as_secs_f64() * 1_000_000.0;
        g.active_render = Some((idx, t_first, now, now));
    }
}

fn mark_render_start(h: Res<PerfTraceHandle>) {
    let now = Instant::now();
    if let Ok(mut g) = h.0.lock()
        && let Some((idx, t_first, t_extract_start, _)) = g.active_render
        && let Some(rec) = g.records.get_mut(idx)
    {
        rec.extract_us = now.saturating_duration_since(t_extract_start).as_secs_f64() * 1_000_000.0;
        rec.input_to_extract_us = now.saturating_duration_since(t_first).as_secs_f64() * 1_000_000.0;
        g.active_render = Some((idx, t_first, now, now));
    }
}

fn mark_before_render_graph(h: Res<PerfTraceHandle>) {
    let now = Instant::now();
    if let Ok(mut g) = h.0.lock()
        && let Some((idx, t_first, t_render_start, _)) = g.active_render
        && let Some(rec) = g.records.get_mut(idx)
    {
        rec.render_queue_prep_us = now.saturating_duration_since(t_render_start).as_secs_f64() * 1_000_000.0;
        g.active_render = Some((idx, t_first, t_render_start, now));
    }
}

fn mark_render_end(h: Res<PerfTraceHandle>) {
    let now = Instant::now();
    if let Ok(mut g) = h.0.lock()
        && let Some((idx, t_first, t_render_start, t_before_render)) = g.active_render.take()
        && let Some(rec) = g.records.get_mut(idx)
    {
        rec.render_execute_us = now.saturating_duration_since(t_before_render).as_secs_f64() * 1_000_000.0;
        rec.render_total_us = now.saturating_duration_since(t_render_start).as_secs_f64() * 1_000_000.0;
        rec.input_to_render_done_us = now.saturating_duration_since(t_first).as_secs_f64() * 1_000_000.0;
        rec.has_render = true;
    }
}
