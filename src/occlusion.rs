//! Conservative 2D grid occlusion culling (PVS) for [`LevelGrid`].
//!
//! Segnale Debole's floors are 28×28 to 34×34 discrete 2D labyrinths (`CELL_SIZE = 4 m`)
//! of solid full-height `Cell::Wall` blocks (`>= 7.2 m` tall) under solid ceilings
//! (except the open-roof atrium). Frustum culling alone draws every corridor chunk,
//! 14-bone GPU-skinned demon, prop and outer crater behind solid walls — up to
//! ~250k triangles per frame on Floor 1.
//!
//! This module computes a **strictly conservative** per-cell Potentially Visible Set
//! ([`CellVis`]) lazily cached on the current [`LevelGrid`]:
//! - From the player's current cell `c0`, we cast conservative (permissive) 2D
//!   shadowcasting from 9 sample points covering `c0` (4 corners inset by 0.01 m,
//!   4 edge midpoints, center). A wall cell blocks a target cell only if the target's
//!   *entire* angular span is occluded from *all 9* sample points.
//! - Every wall cell 8-adjacent to any visible non-wall cell is also marked visible
//!   so corridor walls, pilasters, baseboards and wall props never pop.
//! - If the player eye ever rises near `CEILING_HEIGHT` (e.g. a high atrium jump),
//!   or under Solari ray tracing (which needs off-screen geometry for GI bounces),
//!   or with `SEGNALE_NO_OCCLUSION=1`, culling falls back to all-visible.
//!
//! Rollback / A/B switch: `SEGNALE_NO_OCCLUSION=1` disables occlusion culling at
//! runtime (desktop).

use bevy::prelude::*;

use crate::crater::CraterPart;
use crate::enemies::{Enemy, EnemyBody, PingMarked};
use crate::level::{DemonJammer, ExplosiveBarrel, JammerCore, JumpPad, LevelBatch, LevelGrid, CEILING_HEIGHT, CELL_SIZE};
use crate::player::{Player, PLAYER_EYE_HEIGHT};
use crate::props::{CrtMonitor, UpsRack};
use crate::state::{AppState, GameSet};
use crate::weapons::Pickup;

/// Desktop rollback / A/B switch: `SEGNALE_NO_OCCLUSION=1` disables 2D grid
/// occlusion culling (keeps all entities `Visibility::Inherited`).
pub const NO_OCCLUSION_ENV: &str = "SEGNALE_NO_OCCLUSION";

/// Whether occlusion culling is enabled for this process.
pub fn occlusion_enabled_by_env(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some(v) if v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("off"))
}

fn occlusion_enabled_in_process() -> bool {
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    {
        true
    }
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| {
            let on = occlusion_enabled_by_env(std::env::var(NO_OCCLUSION_ENV).ok().as_deref());
            if !on {
                info!("occlusion: disabled by {NO_OCCLUSION_ENV}");
            }
            on
        })
    }
}

/// Exact occupied grid cells of a static chunk mesh (e.g. a [`LevelBatch`] chunk),
/// computed from its world-space triangle vertex positions so empty bounding-box
/// corners never keep an occluded chunk visible.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct OcclusionFootprint {
    pub cells: Vec<IVec2>,
}

impl OcclusionFootprint {
    /// Compute the deduplicated occupied grid cells of `mesh` placed at `origin`.
    pub fn from_mesh(mesh: &Mesh, origin: Vec3, grid: &LevelGrid) -> Self {
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
            return Self::full_grid(grid);
        };
        if pos.is_empty() {
            return Self::full_grid(grid);
        }
        let max_c = IVec2::new(grid.width - 1, grid.depth - 1);
        let mut seen = vec![false; (grid.width * grid.depth) as usize];
        let mut cells = Vec::with_capacity(32);
        let mut mark = |wx: f32, wz: f32| {
            let c = IVec2::new((wx / CELL_SIZE).floor() as i32, (wz / CELL_SIZE).floor() as i32).clamp(IVec2::ZERO, max_c);
            let idx = (c.y * grid.width + c.x) as usize;
            if !seen[idx] {
                seen[idx] = true;
                cells.push(c);
            }
        };
        // Sample every vertex (and triangle midpoints for long merged trim runs).
        for p in pos {
            mark(origin.x + p[0], origin.z + p[2]);
        }
        if let Some(bevy::mesh::Indices::U32(idx)) = mesh.indices() {
            for tri in idx.as_chunks::<3>().0 {
                let a = pos[tri[0] as usize];
                let b = pos[tri[1] as usize];
                let c = pos[tri[2] as usize];
                let min_cx = ((origin.x + a[0].min(b[0]).min(c[0])) / CELL_SIZE).floor() as i32;
                let max_cx = ((origin.x + a[0].max(b[0]).max(c[0])) / CELL_SIZE).floor() as i32;
                let min_cz = ((origin.z + a[2].min(b[2]).min(c[2])) / CELL_SIZE).floor() as i32;
                let max_cz = ((origin.z + a[2].max(b[2]).max(c[2])) / CELL_SIZE).floor() as i32;
                if max_cx - min_cx > 1 || max_cz - min_cz > 1 {
                    for cz in min_cz.max(0)..=max_cz.min(grid.depth - 1) {
                        for cx in min_cx.max(0)..=max_cx.min(grid.width - 1) {
                            let i = (cz * grid.width + cx) as usize;
                            if !seen[i] {
                                seen[i] = true;
                                cells.push(IVec2::new(cx, cz));
                            }
                        }
                    }
                }
            }
        }
        Self { cells }
    }

    pub fn full_grid(grid: &LevelGrid) -> Self {
        let mut cells = Vec::with_capacity((grid.width * grid.depth) as usize);
        for z in 0..grid.depth {
            for x in 0..grid.width {
                cells.push(IVec2::new(x, z));
            }
        }
        Self { cells }
    }
}

/// Cached conservative visibility bitset for one viewer grid cell.
#[derive(Debug, Clone)]
pub struct CellVis {
    width: i32,
    depth: i32,
    bits: Vec<u64>,
    /// True if at least one `grid.is_roof_open(c)` cell is potentially visible.
    pub sees_open_roof: bool,
}

impl CellVis {
    fn new(width: i32, depth: i32) -> Self {
        let words = ((width * depth) as usize).div_ceil(64);
        Self { width, depth, bits: vec![0; words], sees_open_roof: false }
    }

    #[inline]
    fn idx(&self, x: i32, z: i32) -> usize {
        (z * self.width + x) as usize
    }

    #[inline]
    fn set(&mut self, x: i32, z: i32) {
        let i = self.idx(x, z);
        self.bits[i >> 6] |= 1u64 << (i & 63);
    }

    #[inline]
    pub fn is_visible(&self, x: i32, z: i32) -> bool {
        if x < 0 || z < 0 || x >= self.width || z >= self.depth {
            return false;
        }
        let i = self.idx(x, z);
        (self.bits[i >> 6] & (1u64 << (i & 63))) != 0
    }

    /// True if any cell in the inclusive rectangle `[min..=max]` is visible.
    #[inline]
    pub fn any_in_rect(&self, min: IVec2, max: IVec2) -> bool {
        let x0 = min.x.max(0);
        let z0 = min.y.max(0);
        let x1 = max.x.min(self.width - 1);
        let z1 = max.y.min(self.depth - 1);
        for z in z0..=z1 {
            for x in x0..=x1 {
                if self.is_visible(x, z) {
                    return true;
                }
            }
        }
        false
    }

    /// True if any cell within `radius_cells` (Chebyshev) of `c` is visible.
    #[inline]
    pub fn any_within(&self, c: IVec2, radius_cells: i32) -> bool {
        self.any_in_rect(c - IVec2::splat(radius_cells), c + IVec2::splat(radius_cells))
    }
}

/// Exact 2D ray-vs-solid-walls check in grid-unit coordinates (`cell = floor(p)`).
/// Returns `true` if the open segment `(a, b)` misses the interior of every wall
/// cell (grazing a wall corner or edge counts as CLEAR / visible).
#[cfg(test)]
fn segment_clear_of_walls(grid: &LevelGrid, a: Vec2, b: Vec2) -> bool {
    let d = b - a;
    let dist_sq = d.length_squared();
    if dist_sq < 1e-10 {
        return true;
    }
    // Check wall cells along the bounding box using exact slab intersection
    // shrunk slightly inward (eps) so grazing an edge/corner never false-blocks.
    const INSET: f32 = 1e-3;
    let min_x = a.x.min(b.x).floor() as i32;
    let max_x = a.x.max(b.x).floor() as i32;
    let min_z = a.y.min(b.y).floor() as i32;
    let max_z = a.y.max(b.y).floor() as i32;

    // Fast DDA walk along the segment (visits only cells touched by the ray,
    // plus immediate corner neighbors when passing near a grid vertex).
    let mut cx = a.x.floor() as i32;
    let mut cz = a.y.floor() as i32;
    let end_x = b.x.floor() as i32;
    let end_z = b.y.floor() as i32;

    let inv_dx = if d.x.abs() > 1e-9 { 1.0 / d.x } else { f32::INFINITY };
    let inv_dz = if d.y.abs() > 1e-9 { 1.0 / d.y } else { f32::INFINITY };
    let step_x = if d.x > 0.0 { 1 } else if d.x < 0.0 { -1 } else { 0 };
    let step_z = if d.y > 0.0 { 1 } else if d.y < 0.0 { -1 } else { 0 };

    let mut t_max_x = if step_x > 0 {
        ((cx + 1) as f32 - a.x) * inv_dx
    } else if step_x < 0 {
        (cx as f32 - a.x) * inv_dx
    } else {
        f32::INFINITY
    };
    let mut t_max_z = if step_z > 0 {
        ((cz + 1) as f32 - a.y) * inv_dz
    } else if step_z < 0 {
        (cz as f32 - a.y) * inv_dz
    } else {
        f32::INFINITY
    };
    let t_delta_x = if step_x != 0 { inv_dx.abs() } else { f32::INFINITY };
    let t_delta_z = if step_z != 0 { inv_dz.abs() } else { f32::INFINITY };

    let hits_wall = |x: i32, z: i32| -> bool {
        if !grid.cell(IVec2::new(x, z)).is_wall() {
            return false;
        }
        // Slab test against [x + INSET, x + 1 - INSET] x [z + INSET, z + 1 - INSET].
        let (x0, x1) = (x as f32 + INSET, (x + 1) as f32 - INSET);
        let (z0, z1) = (z as f32 + INSET, (z + 1) as f32 - INSET);
        let (tx0, tx1) = if inv_dx.is_finite() {
            let t0 = (x0 - a.x) * inv_dx;
            let t1 = (x1 - a.x) * inv_dx;
            (t0.min(t1), t0.max(t1))
        } else if a.x > x0 && a.x < x1 {
            (f32::NEG_INFINITY, f32::INFINITY)
        } else {
            return false;
        };
        let (tz0, tz1) = if inv_dz.is_finite() {
            let t0 = (z0 - a.y) * inv_dz;
            let t1 = (z1 - a.y) * inv_dz;
            (t0.min(t1), t0.max(t1))
        } else if a.y > z0 && a.y < z1 {
            (f32::NEG_INFINITY, f32::INFINITY)
        } else {
            return false;
        };
        let t_enter = tx0.max(tz0).max(0.0);
        let t_exit = tx1.min(tz1).min(1.0);
        t_enter < t_exit
    };

    for _ in 0..(grid.width + grid.depth) * 2 {
        if hits_wall(cx, cz) {
            return false;
        }
        if cx == end_x && cz == end_z {
            break;
        }
        if (t_max_x - t_max_z).abs() < 1e-5 {
            // Crossing near a grid corner: advance both; neither wall is skipped.
            let nx = cx + step_x;
            let nz = cz + step_z;
            if hits_wall(nx, cz) || hits_wall(cx, nz) {
                return false;
            }
            cx = nx;
            cz = nz;
            t_max_x += t_delta_x;
            t_max_z += t_delta_z;
        } else if t_max_x < t_max_z {
            cx += step_x;
            t_max_x += t_delta_x;
        } else {
            cz += step_z;
            t_max_z += t_delta_z;
        }
        if cx < min_x - 1 || cx > max_x + 1 || cz < min_z - 1 || cz > max_z + 1 {
            break;
        }
    }
    true
}

/// Permissive (conservative) 8-octant shadowcasting from continuous point `origin`
/// (in grid-cell units) marking every non-wall cell whose angular span is not
/// *completely* covered by wall cells.
///
/// Using permissive intervals (`min_slope` of a wall shrinks the shadow, `max_slope`
/// of a target widens the test) guarantees zero false occlusions from `origin`.
fn shadowcast_from_point(grid: &LevelGrid, origin: Vec2, out: &mut CellVis) {
    // We use exact 2D angular interval shadowcasting in 4 quadrants around `origin`.
    // Each cell `(cx, cz)` has corners in `[cx, cx+1] x [cz, cz+1]`; relative to
    // `origin`, a cell's angular interval in a quadrant is `[lo_angle, hi_angle]`.
    // Sorting cells by Chebyshev distance from `origin` (BFS / ring order) and
    // maintaining a merged list of strictly-blocked angular intervals (from solid
    // walls only!) is exact, branch-simple, and runs in ~15 microseconds on 28×28.
    let ox = origin.x.floor() as i32;
    let oz = origin.y.floor() as i32;
    if grid.in_bounds(IVec2::new(ox, oz)) {
        out.set(ox, oz);
    }

    // 4 axis-aligned cones (N, S, E, W) + exact diagonal overlap, parameterized by
    // slope = perp / depth in [-1, 1] (extended slightly to cover the full 360 deg).
    // Even simpler and 100% exact without seam bugs: work in raw angle `atan2` on
    // `[-PI, PI]` split into merged blocked intervals!
    // Wait: sorting by Manhattan/Chebyshev rings of cells around `(ox, oz)` guarantees
    // every wall closer than cell `T` is processed before `T`!
    // One subtle case: a wall at ring `r` can block a cell at ring `r` diagonally behind
    // it if we only process ring-by-ring, UNLESS we add wall shadows AFTER testing all
    // cells at ring `r` — wait: adding wall shadows AFTER testing ring `r` is STRICTLY
    // MORE CONSERVATIVE (a cell at ring `r` is never blocked by another cell at ring `r`),
    // while walls at rings `1..r-1` still block everything behind them!
    let mut blocked: Vec<(f32, f32)> = Vec::with_capacity(32);
    let mut pending_walls: Vec<(f32, f32)> = Vec::with_capacity(16);

    let max_ring = grid.width.max(grid.depth);
    let insert_interval = |intervals: &mut Vec<(f32, f32)>, lo: f32, hi: f32| {
        if hi <= lo {
            return;
        }
        intervals.push((lo, hi));
        intervals.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut w = 0usize;
        for i in 0..intervals.len() {
            let (s, e) = intervals[i];
            if w > 0 && s <= intervals[w - 1].1 + 1e-5 {
                intervals[w - 1].1 = intervals[w - 1].1.max(e);
            } else {
                intervals[w] = (s, e);
                w += 1;
            }
        }
        intervals.truncate(w);
    };

    let is_covered = |intervals: &[(f32, f32)], lo: f32, hi: f32| -> bool {
        // Strictly covered iff some merged interval `[s, e]` satisfies `s <= lo && hi <= e`.
        for &(s, e) in intervals {
            if s <= lo + 1e-4 && e >= hi - 1e-4 {
                return true;
            }
            if s > lo + 1e-4 {
                break;
            }
        }
        false
    };

    // Map cell `[x, x+1] x [z, z+1]` to angular span around `origin` in `[0, TAU)`
    // (returning 1 or 2 intervals if crossing the 0/TAU seam).
    // `shrink > 0` shrinks wall blocker spans inward (conservative);
    // `shrink < 0` widens target test spans outward (conservative).
    let cell_angles = |x: i32, z: i32, shrink: f32| -> [(f32, f32); 2] {
        let x0 = x as f32 + shrink;
        let x1 = (x + 1) as f32 - shrink;
        let z0 = z as f32 + shrink;
        let z1 = (z + 1) as f32 - shrink;
        let corners = [
            Vec2::new(x0, z0) - origin,
            Vec2::new(x1, z0) - origin,
            Vec2::new(x0, z1) - origin,
            Vec2::new(x1, z1) - origin,
        ];
        let mut angs = [0.0f32; 4];
        for (i, v) in corners.iter().enumerate() {
            let mut a = v.y.atan2(v.x);
            if a < 0.0 {
                a += std::f32::consts::TAU;
            }
            angs[i] = a;
        }
        angs.sort_unstable_by(f32::total_cmp);
        // Find the largest gap between consecutive angles (cyclically); the cell's
        // true angular span is the complement of that largest gap.
        let mut best_gap = -1.0f32;
        let mut best_idx = 0usize;
        for i in 0..4 {
            let next = (i + 1) & 3;
            let gap = if next == 0 {
                std::f32::consts::TAU - angs[3] + angs[0]
            } else {
                angs[next] - angs[i]
            };
            if gap > best_gap {
                best_gap = gap;
                best_idx = i;
            }
        }
        let lo = angs[(best_idx + 1) & 3];
        let hi = angs[best_idx];
        if lo <= hi {
            [(lo, hi), (0.0, 0.0)]
        } else {
            // Wraps across 0 / TAU.
            [(lo, std::f32::consts::TAU), (0.0, hi)]
        }
    };

    for r in 1..max_ring {
        if blocked.len() == 1 && blocked[0].0 <= 1e-4 && blocked[0].1 >= std::f32::consts::TAU - 1e-4 {
            break;
        }
        pending_walls.clear();
        let x_lo = (ox - r).max(0);
        let x_hi = (ox + r).min(grid.width - 1);

        let mut visit = |x: i32, z: i32, blocked: &[(f32, f32)], pending: &mut Vec<(f32, f32)>| {
            let is_wall = grid.cell(IVec2::new(x, z)).is_wall();
            if is_wall {
                // Shrink wall span slightly so grazing rays stay unblocked (conservative).
                for (lo, hi) in cell_angles(x, z, 0.004) {
                    if hi > lo {
                        pending.push((lo, hi));
                    }
                }
            } else {
                // Widen target test span slightly so even a sliver of a cell counts visible.
                let spans = cell_angles(x, z, -0.004);
                let visible = spans.iter().any(|&(lo, hi)| hi > lo && !is_covered(blocked, lo, hi));
                if visible {
                    out.set(x, z);
                }
            }
        };

        // Top & bottom edges of Chebyshev ring `r`.
        if oz - r >= 0 {
            for x in x_lo..=x_hi {
                visit(x, oz - r, &blocked, &mut pending_walls);
            }
        }
        if oz + r < grid.depth {
            for x in x_lo..=x_hi {
                visit(x, oz + r, &blocked, &mut pending_walls);
            }
        }
        // Left & right edges (excluding corners already visited).
        let zi_lo = (oz - r + 1).max(0);
        let zi_hi = (oz + r - 1).min(grid.depth - 1);
        if ox - r >= 0 {
            for z in zi_lo..=zi_hi {
                visit(ox - r, z, &blocked, &mut pending_walls);
            }
        }
        if ox + r < grid.width {
            for z in zi_lo..=zi_hi {
                visit(ox + r, z, &blocked, &mut pending_walls);
            }
        }

        for &(lo, hi) in &pending_walls {
            insert_interval(&mut blocked, lo, hi);
        }
    }
}

/// Compute the conservative Potentially Visible Set for viewer cell `c0`.
///
/// Casts conservative shadowcasting from 9 sample points covering cell `c0`
/// (4 corners, 4 edge midpoints, center), then dilates into adjacent wall cells
/// so every wall face bordering a visible corridor is included.
pub fn compute_cell_visibility(grid: &LevelGrid, c0: IVec2) -> CellVis {
    let mut vis = CellVis::new(grid.width, grid.depth);
    if !grid.in_bounds(c0) || grid.cell(c0).is_wall() {
        // Fallback: everything visible if viewer is out-of-bounds or inside a wall.
        for z in 0..grid.depth {
            for x in 0..grid.width {
                vis.set(x, z);
            }
        }
        vis.sees_open_roof = true;
        return vis;
    }

    let x0 = c0.x as f32;
    let z0 = c0.y as f32;
    const E: f32 = 0.01;
    let samples = [
        Vec2::new(x0 + 0.5, z0 + 0.5),
        Vec2::new(x0 + E, z0 + E),
        Vec2::new(x0 + 1.0 - E, z0 + E),
        Vec2::new(x0 + E, z0 + 1.0 - E),
        Vec2::new(x0 + 1.0 - E, z0 + 1.0 - E),
        Vec2::new(x0 + 0.5, z0 + E),
        Vec2::new(x0 + 0.5, z0 + 1.0 - E),
        Vec2::new(x0 + E, z0 + 0.5),
        Vec2::new(x0 + 1.0 - E, z0 + 0.5),
    ];
    for p in samples {
        shadowcast_from_point(grid, p, &mut vis);
    }

    // Track whether any open-roof cell is visible before wall dilation.
    let mut sees_open = false;
    // Collect visible non-wall cells, then mark all 8-neighbor wall cells visible
    // so walls, pilasters, baseboards, wall props and atrium parapets bordering any
    // visible space are always drawn.
    let raw_bits = vis.bits.clone();
    let is_raw = |x: i32, z: i32| -> bool {
        let i = (z * grid.width + x) as usize;
        (raw_bits[i >> 6] & (1u64 << (i & 63))) != 0
    };
    for z in 0..grid.depth {
        for x in 0..grid.width {
            if !is_raw(x, z) {
                continue;
            }
            let c = IVec2::new(x, z);
            if grid.is_roof_open(c) {
                sees_open = true;
            }
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let nx = x + dx;
                    let nz = z + dz;
                    if nx >= 0 && nz >= 0 && nx < grid.width && nz < grid.depth && grid.cell(IVec2::new(nx, nz)).is_wall() {
                        vis.set(nx, nz);
                    }
                }
            }
        }
    }
    vis.sees_open_roof = sees_open;
    vis
}

/// Live cached 2D occlusion state for the active [`LevelGrid`].
#[derive(Resource, Default)]
pub struct GridOcclusion {
    floor: u32,
    seed: u64,
    width: i32,
    depth: i32,
    cache: Vec<Option<CellVis>>,
    /// Cell whose [`CellVis`] is currently active (`None` = disabled / all visible).
    active_cell: Option<IVec2>,
    /// True when culling is actively filtering this frame.
    pub active: bool,
    /// True when the outer crater is potentially visible this frame.
    pub sees_open_roof: bool,
}

impl GridOcclusion {
    fn reset_for(&mut self, g: &LevelGrid) {
        self.floor = g.floor;
        self.seed = g.seed;
        self.width = g.width;
        self.depth = g.depth;
        self.cache.clear();
        self.cache.resize((g.width * g.depth) as usize, None);
        self.active_cell = None;
        self.active = false;
        self.sees_open_roof = true;
    }

    /// Active visibility bitset (`None` means everything is visible).
    #[inline]
    pub fn current(&self) -> Option<&CellVis> {
        if !self.active {
            return None;
        }
        let c = self.active_cell?;
        let idx = (c.y * self.width + c.x) as usize;
        self.cache.get(idx)?.as_ref()
    }

    /// True if world point `p` (with Chebyshev cell margin `margin`) is potentially visible.
    #[inline]
    pub fn is_world_visible(&self, p: Vec3, margin_cells: i32) -> bool {
        let Some(vis) = self.current() else { return true };
        let c = IVec2::new((p.x / CELL_SIZE).floor() as i32, (p.z / CELL_SIZE).floor() as i32);
        vis.any_within(c, margin_cells)
    }

    /// True if a `PointLight` at `p` with range `range` could illuminate any visible cell.
    #[inline]
    pub fn is_light_visible(&self, p: Vec3, range: f32) -> bool {
        let Some(vis) = self.current() else { return true };
        let r = (range / CELL_SIZE).ceil() as i32;
        let c = IVec2::new((p.x / CELL_SIZE).floor() as i32, (p.z / CELL_SIZE).floor() as i32);
        vis.any_within(c, r)
    }
}

pub struct OcclusionPlugin;

impl Plugin for OcclusionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GridOcclusion>()
            .add_systems(
                Update,
                (update_grid_occlusion, apply_static_occlusion, apply_dynamic_occlusion)
                    .chain()
                    .after(GameSet::Movement)
                    .before(GameSet::Combat)
                    .run_if(in_state(AppState::Playing))
                    .run_if(resource_exists::<LevelGrid>),
            );
    }
}

#[inline]
fn set_vis(v: &mut Mut<Visibility>, visible: bool) {
    let want = if visible { Visibility::Inherited } else { Visibility::Hidden };
    if **v != want {
        **v = want;
    }
}

fn update_grid_occlusion(
    grid: Res<LevelGrid>,
    rt: Option<Res<crate::raytracing::RaytracingActive>>,
    players: Query<&Transform, With<Player>>,
    mut occ: ResMut<GridOcclusion>,
) {
    if occ.floor != grid.floor || occ.seed != grid.seed || occ.width != grid.width || occ.depth != grid.depth {
        occ.reset_for(&grid);
    }
    if !occlusion_enabled_in_process() || rt.is_some_and(|r| r.0) {
        occ.active = false;
        occ.sees_open_roof = true;
        return;
    }
    let Ok(ptf) = players.single() else {
        occ.active = false;
        occ.sees_open_roof = true;
        return;
    };
    let eye_y = ptf.translation.y + PLAYER_EYE_HEIGHT;
    if eye_y >= CEILING_HEIGHT - 0.5 {
        // High enough to potentially see over corridor roofs: fall back to all-visible.
        occ.active = false;
        occ.sees_open_roof = true;
        return;
    }
    let c = grid.world_to_cell(ptf.translation);
    if !grid.in_bounds(c) || grid.cell(c).is_wall() {
        occ.active = false;
        occ.sees_open_roof = true;
        return;
    }
    let idx = (c.y * grid.width + c.x) as usize;
    if occ.cache[idx].is_none() {
        occ.cache[idx] = Some(compute_cell_visibility(&grid, c));
    }
    let sees_open = occ.cache[idx].as_ref().is_some_and(|v| v.sees_open_roof);
    occ.active_cell = Some(c);
    occ.active = true;
    occ.sees_open_roof = sees_open;
}

/// Apply conservative occlusion culling to static [`LevelBatch`] chunks,
/// [`CraterPart`]s, and [`JumpPad`] meshes (leaving jump-pad `PointLight`s
/// range-culled). Runs only when the viewer's active cell changes or new
/// static geometry spawns.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_static_occlusion(
    occ: Res<GridOcclusion>,
    mut last_state: Local<Option<(u32, u64, bool, Option<IVec2>)>>,
    mut batches: Query<(&OcclusionFootprint, &mut Visibility), (With<LevelBatch>, Without<CraterPart>, Without<JumpPad>)>,
    mut crater: Query<&mut Visibility, (With<CraterPart>, Without<LevelBatch>, Without<JumpPad>)>,
    jump_pads: Query<(&Transform, &Children), With<JumpPad>>,
    mut pad_meshes: Query<&mut Visibility, (With<Mesh3d>, Without<LevelBatch>, Without<CraterPart>, Without<JumpPad>, Without<PointLight>)>,
    added_batches: Query<(), Added<OcclusionFootprint>>,
    added_crater: Query<(), Added<CraterPart>>,
    added_pads: Query<(), Added<JumpPad>>,
) {
    let cur_state = (occ.floor, occ.seed, occ.active, occ.active_cell);
    if *last_state == Some(cur_state) && added_batches.is_empty() && added_crater.is_empty() && added_pads.is_empty() {
        return;
    }
    *last_state = Some(cur_state);

    let vis = occ.current();
    for (fp, mut v) in &mut batches {
        let show = match vis {
            Some(cv) => fp.cells.iter().any(|c| cv.is_visible(c.x, c.y)),
            None => true,
        };
        set_vis(&mut v, show);
    }
    let show_crater = vis.is_none_or(|cv| cv.sees_open_roof);
    for mut v in &mut crater {
        set_vis(&mut v, show_crater);
    }
    for (tf, children) in &jump_pads {
        let show = vis.is_none_or(|cv| {
            let c = IVec2::new((tf.translation.x / CELL_SIZE).floor() as i32, (tf.translation.z / CELL_SIZE).floor() as i32);
            cv.any_within(c, 0)
        });
        for c in children.iter() {
            if let Ok(mut mv) = pad_meshes.get_mut(c) {
                set_vis(&mut mv, show);
            }
        }
    }
}

/// Apply conservative occlusion culling to dynamic entities (enemies' visual body,
/// barrels, props, pickups, jammer shells/cores).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_dynamic_occlusion(
    occ: Res<GridOcclusion>,
    players: Query<&Transform, With<Player>>,
    enemies: Query<(&Transform, &Enemy, Option<&PingMarked>, &Children)>,
    mut bodies: Query<&mut Visibility, With<EnemyBody>>,
    mut barrels: Query<(&Transform, &mut Visibility), (With<ExplosiveBarrel>, Without<EnemyBody>, Without<CrtMonitor>, Without<UpsRack>, Without<Pickup>, Without<DemonJammer>)>,
    mut props: Query<(&Transform, &mut Visibility), (Or<(With<CrtMonitor>, With<UpsRack>)>, Without<EnemyBody>, Without<ExplosiveBarrel>, Without<Pickup>, Without<DemonJammer>)>,
    mut pickups: Query<(&Transform, &mut Visibility), (With<Pickup>, Without<EnemyBody>, Without<ExplosiveBarrel>, Without<CrtMonitor>, Without<UpsRack>, Without<DemonJammer>)>,
    jammers: Query<(&Transform, &Children), With<DemonJammer>>,
    mut jammer_parts: Query<&mut Visibility, (Without<EnemyBody>, Without<ExplosiveBarrel>, Without<CrtMonitor>, Without<UpsRack>, Without<Pickup>, Without<DemonJammer>, Without<PointLight>, Without<LevelBatch>, Without<CraterPart>)>,
    jammer_cores: Query<(), With<JammerCore>>,
) {
    let vis = occ.current();
    let p_pos = players.single().map(|t| t.translation).unwrap_or(Vec3::ZERO);

    for (etf, e, marked, children) in &enemies {
        let show = match vis {
            None => true,
            Some(cv) => {
                if marked.is_some() || etf.translation.distance_squared(p_pos) <= 6.5 * 6.5 {
                    true
                } else {
                    let r = e.stats.radius + 0.6;
                    let p = etf.translation;
                    let c0 = IVec2::new(((p.x - r) / CELL_SIZE).floor() as i32, ((p.z - r) / CELL_SIZE).floor() as i32);
                    let c1 = IVec2::new(((p.x + r) / CELL_SIZE).floor() as i32, ((p.z + r) / CELL_SIZE).floor() as i32);
                    cv.any_in_rect(c0, c1)
                }
            }
        };
        for c in children.iter() {
            if let Ok(mut bv) = bodies.get_mut(c) {
                set_vis(&mut bv, show);
            }
        }
    }

    for (tf, mut v) in &mut barrels {
        let show = vis.is_none_or(|cv| {
            let c = IVec2::new((tf.translation.x / CELL_SIZE).floor() as i32, (tf.translation.z / CELL_SIZE).floor() as i32);
            cv.any_within(c, 0)
        });
        set_vis(&mut v, show);
    }

    for (tf, mut v) in &mut props {
        let show = vis.is_none_or(|cv| {
            let c = IVec2::new((tf.translation.x / CELL_SIZE).floor() as i32, (tf.translation.z / CELL_SIZE).floor() as i32);
            cv.any_within(c, 1)
        });
        set_vis(&mut v, show);
    }

    for (tf, mut v) in &mut pickups {
        let show = vis.is_none_or(|cv| {
            let c = IVec2::new((tf.translation.x / CELL_SIZE).floor() as i32, (tf.translation.z / CELL_SIZE).floor() as i32);
            cv.any_within(c, 0)
        });
        set_vis(&mut v, show);
    }

    for (tf, children) in &jammers {
        let show = vis.is_none_or(|cv| {
            let c = IVec2::new((tf.translation.x / CELL_SIZE).floor() as i32, (tf.translation.z / CELL_SIZE).floor() as i32);
            cv.any_within(c, 1)
        });
        for c in children.iter() {
            if (jammer_cores.contains(c) || jammer_parts.contains(c))
                && let Ok(mut pv) = jammer_parts.get_mut(c)
            {
                set_vis(&mut pv, show);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::generate_level;
    use rand::{rngs::StdRng, Rng, SeedableRng};

    #[test]
    fn env_switch_parses_cleanly() {
        assert!(occlusion_enabled_by_env(None));
        assert!(occlusion_enabled_by_env(Some("0")));
        assert!(!occlusion_enabled_by_env(Some("1")));
        assert!(!occlusion_enabled_by_env(Some(" true ")));
        assert!(!occlusion_enabled_by_env(Some("off")));
    }

    #[test]
    fn conservative_pvs_has_zero_false_occlusions_across_floors() {
        // Randomized brute-force proof: for 5 real generated floors, sample
        // viewer cells and cast thousands of continuous rays to random points in
        // non-wall cells. Any cell reachable by an unobstructed 2D ray MUST be
        // marked visible by `compute_cell_visibility`.
        let mut rng = StdRng::seed_from_u64(0x5E6A_1E00);
        let mut total_rays = 0usize;
        let mut total_occluded_cells = 0usize;
        let mut total_nonwall_cells = 0usize;

        for floor in 1..=5 {
            let g = generate_level(floor, 0x1234_u64.wrapping_add(floor as u64 * 997));
            let walkable: Vec<IVec2> = (0..g.depth)
                .flat_map(|z| (0..g.width).map(move |x| IVec2::new(x, z)))
                .filter(|&c| !g.cell(c).is_wall())
                .collect();
            assert!(!walkable.is_empty());

            // Test 12 diverse viewer cells per floor (including spawn & tower).
            let mut viewers = vec![g.spawn, g.tower];
            for _ in 0..10 {
                viewers.push(walkable[rng.random_range(0..walkable.len())]);
            }

            for c0 in viewers {
                let vis = compute_cell_visibility(&g, c0);
                let mut vis_nonwall = 0usize;
                for &t in &walkable {
                    if vis.is_visible(t.x, t.y) {
                        vis_nonwall += 1;
                    }
                }
                total_nonwall_cells += walkable.len();
                total_occluded_cells += walkable.len() - vis_nonwall;

                // Test 600 random continuous point-to-point rays from inside `c0`
                // to inside random OCCLUDED cells (where a false occlusion would hide).
                let occluded: Vec<IVec2> = walkable.iter().copied().filter(|t| !vis.is_visible(t.x, t.y)).collect();
                if occluded.is_empty() {
                    continue;
                }
                for _ in 0..600 {
                    let t = occluded[rng.random_range(0..occluded.len())];
                    let a = Vec2::new(c0.x as f32 + rng.random_range(0.02..0.98), c0.y as f32 + rng.random_range(0.02..0.98));
                    let b = Vec2::new(t.x as f32 + rng.random_range(0.02..0.98), t.y as f32 + rng.random_range(0.02..0.98));
                    total_rays += 1;
                    assert!(
                        !segment_clear_of_walls(&g, a, b),
                        "FALSE OCCLUSION on floor {floor}: viewer cell {c0:?} point {a:?} -> target cell {t:?} point {b:?} has clear LoS!"
                    );
                }
            }
        }
        assert!(total_rays > 10_000);
        let cull_ratio = total_occluded_cells as f64 / total_nonwall_cells as f64;
        assert!(
            cull_ratio > 0.45,
            "expected >45% of non-wall cells occluded on average, got {:.1}%",
            cull_ratio * 100.0
        );
    }
}
