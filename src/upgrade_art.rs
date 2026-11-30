//! Procedural 64x64 retro pixel-art illustrations for all 17 App Store
//! upgrades ([`UpgradeId`]).
//!
//! Each icon is authored in layers — dark industrial CRT backdrop with subtle
//! scanlines, themed radial glow, drop shadow, crisp 1-px ink outline, and a
//! detailed foreground pixel-art subject — so every upgrade reads cleanly both
//! at full card size in the App Store and at thumbnail size in the Loadout
//! catalog.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::assets_gen::hash_noise;
use crate::state::UpgradeId;

/// Authored pixel dimensions of every upgrade illustration.
pub const UPGRADE_ICON_SIZE: u32 = 64;

// ---------------------------------------------------------------------------
// Palette (matches ui_kit.rs industrial-punk Mars UAC colors)
// ---------------------------------------------------------------------------

const INK: [u8; 3] = [10, 9, 8];
const IRON_DARK: [u8; 3] = [22, 19, 17];
const IRON_MID: [u8; 3] = [44, 39, 36];
const STEEL_MID: [u8; 3] = [94, 86, 80];
const STEEL_HI: [u8; 3] = [166, 156, 145];
const BONE: [u8; 3] = [238, 226, 204];
const WHITE: [u8; 3] = [255, 252, 242];

const RED_DARK: [u8; 3] = [110, 18, 14];
const RED: [u8; 3] = [245, 44, 28];
const ORANGE: [u8; 3] = [255, 128, 26];
const AMBER: [u8; 3] = [248, 174, 20];
const GOLD_DARK: [u8; 3] = [152, 102, 18];
const GOLD: [u8; 3] = [255, 212, 66];
const COPPER_DARK: [u8; 3] = [138, 66, 30];
const COPPER: [u8; 3] = [226, 122, 62];
const COPPER_HI: [u8; 3] = [255, 188, 130];

const GREEN_DARK: [u8; 3] = [16, 86, 38];
const GREEN: [u8; 3] = [64, 255, 116];
const GREEN_HI: [u8; 3] = [176, 255, 200];

const CYAN_DARK: [u8; 3] = [14, 78, 104];
const CYAN: [u8; 3] = [52, 234, 255];
const CYAN_HI: [u8; 3] = [186, 248, 255];

const VIOLET: [u8; 3] = [188, 86, 255];

// ---------------------------------------------------------------------------
// 2D RGBA pixel canvas
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Canvas {
    w: i32,
    h: i32,
    data: Vec<u8>,
}

impl Canvas {
    fn new(w: u32, h: u32) -> Self {
        Self { w: w as i32, h: h as i32, data: vec![0; (w * h * 4) as usize] }
    }

    fn idx(&self, x: i32, y: i32) -> Option<usize> {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            Some(((y * self.w + x) * 4) as usize)
        } else {
            None
        }
    }

    fn get(&self, x: i32, y: i32) -> [u8; 4] {
        self.idx(x, y)
            .map(|i| [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]])
            .unwrap_or([0, 0, 0, 0])
    }

    fn set_rgba(&mut self, x: i32, y: i32, c: [u8; 4]) {
        if let Some(i) = self.idx(x, y) {
            self.data[i..i + 4].copy_from_slice(&c);
        }
    }

    fn set(&mut self, x: i32, y: i32, rgb: [u8; 3]) {
        self.set_rgba(x, y, [rgb[0], rgb[1], rgb[2], 255]);
    }

    fn blend(&mut self, x: i32, y: i32, rgb: [u8; 3], alpha: f32) {
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.001 {
            return;
        }
        let Some(i) = self.idx(x, y) else { return };
        let dst_a = self.data[i + 3] as f32 / 255.0;
        let out_a = a + dst_a * (1.0 - a);
        if out_a <= 0.0001 {
            return;
        }
        for c in 0..3 {
            let src = rgb[c] as f32;
            let dst = self.data[i + c] as f32;
            let out = (src * a + dst * dst_a * (1.0 - a)) / out_a;
            self.data[i + c] = out.round().clamp(0.0, 255.0) as u8;
        }
        self.data[i + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: [u8; 3]) {
        for py in y..y + h {
            for px in x..x + w {
                self.set(px, py, rgb);
            }
        }
    }

    fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: [u8; 3]) {
        for px in x..x + w {
            self.set(px, y, rgb);
            self.set(px, y + h - 1, rgb);
        }
        for py in y..y + h {
            self.set(x, py, rgb);
            self.set(x + w - 1, py, rgb);
        }
    }

    fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, rgb: [u8; 3]) {
        let x0 = (cx - r - 1.0).floor() as i32;
        let x1 = (cx + r + 1.0).ceil() as i32;
        let y0 = (cy - r - 1.0).floor() as i32;
        let y1 = (cy + r + 1.0).ceil() as i32;
        let r2 = r * r;
        for py in y0..=y1 {
            for px in x0..=x1 {
                let dx = px as f32 + 0.5 - cx;
                let dy = py as f32 + 0.5 - cy;
                if dx * dx + dy * dy <= r2 {
                    self.set(px, py, rgb);
                }
            }
        }
    }

    fn fill_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, rgb: [u8; 3]) {
        let x0 = (cx - rx - 1.0).floor() as i32;
        let x1 = (cx + rx + 1.0).ceil() as i32;
        let y0 = (cy - ry - 1.0).floor() as i32;
        let y1 = (cy + ry + 1.0).ceil() as i32;
        for py in y0..=y1 {
            for px in x0..=x1 {
                let dx = (px as f32 + 0.5 - cx) / rx.max(0.5);
                let dy = (py as f32 + 0.5 - cy) / ry.max(0.5);
                if dx * dx + dy * dy <= 1.0 {
                    self.set(px, py, rgb);
                }
            }
        }
    }

    fn ring(&mut self, cx: f32, cy: f32, r_inner: f32, r_outer: f32, rgb: [u8; 3]) {
        let x0 = (cx - r_outer - 1.0).floor() as i32;
        let x1 = (cx + r_outer + 1.0).ceil() as i32;
        let y0 = (cy - r_outer - 1.0).floor() as i32;
        let y1 = (cy + r_outer + 1.0).ceil() as i32;
        let ri2 = r_inner * r_inner;
        let ro2 = r_outer * r_outer;
        for py in y0..=y1 {
            for px in x0..=x1 {
                let dx = px as f32 + 0.5 - cx;
                let dy = py as f32 + 0.5 - cy;
                let d2 = dx * dx + dy * dy;
                if d2 >= ri2 && d2 <= ro2 {
                    self.set(px, py, rgb);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn arc(&mut self, cx: f32, cy: f32, r_inner: f32, r_outer: f32, a0: f32, a1: f32, rgb: [u8; 3]) {
        let x0 = (cx - r_outer - 1.0).floor() as i32;
        let x1 = (cx + r_outer + 1.0).ceil() as i32;
        let y0 = (cy - r_outer - 1.0).floor() as i32;
        let y1 = (cy + r_outer + 1.0).ceil() as i32;
        let ri2 = r_inner * r_inner;
        let ro2 = r_outer * r_outer;
        for py in y0..=y1 {
            for px in x0..=x1 {
                let dx = px as f32 + 0.5 - cx;
                let dy = py as f32 + 0.5 - cy;
                let d2 = dx * dx + dy * dy;
                if d2 >= ri2 && d2 <= ro2 {
                    let mut ang = dy.atan2(dx);
                    while ang < a0 {
                        ang += std::f32::consts::TAU;
                    }
                    if ang <= a1 {
                        self.set(px, py, rgb);
                    }
                }
            }
        }
    }

    fn glow(&mut self, cx: f32, cy: f32, r: f32, rgb: [u8; 3], peak_alpha: f32) {
        let x0 = (cx - r).floor() as i32;
        let x1 = (cx + r).ceil() as i32;
        let y0 = (cy - r).floor() as i32;
        let y1 = (cy + r).ceil() as i32;
        for py in y0..=y1 {
            for px in x0..=x1 {
                let dx = px as f32 + 0.5 - cx;
                let dy = py as f32 + 0.5 - cy;
                let t = (1.0 - (dx * dx + dy * dy).sqrt() / r.max(0.5)).clamp(0.0, 1.0);
                if t > 0.0 {
                    self.blend(px, py, rgb, t * t * peak_alpha);
                }
            }
        }
    }

    fn thick_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32, rgb: [u8; 3]) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32 * 2;
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let x = x0 + dx * t;
            let y = y0 + dy * t;
            if radius <= 0.6 {
                self.set(x.round() as i32, y.round() as i32, rgb);
            } else {
                self.fill_circle(x, y, radius, rgb);
            }
        }
    }

    fn fill_tri(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32), rgb: [u8; 3]) {
        let min_x = a.0.min(b.0).min(c.0).floor() as i32;
        let max_x = a.0.max(b.0).max(c.0).ceil() as i32;
        let min_y = a.1.min(b.1).min(c.1).floor() as i32;
        let max_y = a.1.max(b.1).max(c.1).ceil() as i32;
        let edge = |p0: (f32, f32), p1: (f32, f32), p: (f32, f32)| (p.0 - p0.0) * (p1.1 - p0.1) - (p.1 - p0.1) * (p1.0 - p0.0);
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let p = (px as f32 + 0.5, py as f32 + 0.5);
                let e0 = edge(a, b, p);
                let e1 = edge(b, c, p);
                let e2 = edge(c, a, p);
                if (e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0) || (e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0) {
                    self.set(px, py, rgb);
                }
            }
        }
    }

    fn lightning(&mut self, pts: &[(f32, f32)], outer: [u8; 3], core: [u8; 3]) {
        for w in pts.windows(2) {
            self.thick_line(w[0].0, w[0].1, w[1].0, w[1].1, 1.8, outer);
        }
        for w in pts.windows(2) {
            self.thick_line(w[0].0, w[0].1, w[1].0, w[1].1, 0.7, core);
        }
    }

    fn into_image(self) -> Image {
        let mut img = Image::new(
            Extent3d { width: self.w as u32, height: self.h as u32, depth_or_array_layers: 1 },
            TextureDimension::D2,
            self.data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
        );
        img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::ClampToEdge,
            address_mode_v: ImageAddressMode::ClampToEdge,
            ..ImageSamplerDescriptor::nearest()
        });
        img
    }
}

fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

/// Accent color associated with each upgrade (used for backdrop glow and trim).
pub fn upgrade_accent_rgb(id: UpgradeId) -> [u8; 3] {
    match id {
        UpgradeId::DualSimBarrels => AMBER,
        UpgradeId::FiveGOverclock => GREEN,
        UpgradeId::CopperAntenna => COPPER,
        UpgradeId::SignalSiphon => GREEN,
        UpgradeId::FirewallDaemon => ORANGE,
        UpgradeId::PacketSniffer => CYAN,
        UpgradeId::EmpOvercharge => CYAN,
        UpgradeId::AirplaneModePhase => CYAN,
        UpgradeId::HighCapacityCell => AMBER,
        UpgradeId::SubGhzPenetration => CYAN,
        UpgradeId::DopplerOverdrive => CYAN,
        UpgradeId::BlastThrusters => RED,
        UpgradeId::StoreAndForward => GOLD,
        UpgradeId::EmergencyCallback => GOLD,
        UpgradeId::MissedCall => AMBER,
        UpgradeId::SignalSpoofer => CYAN,
        UpgradeId::JammerHijack => GREEN,
    }
}

/// Accent Bevy [`Color`] for card trim / badges.
pub fn upgrade_accent_color(id: UpgradeId) -> Color {
    let [r, g, b] = upgrade_accent_rgb(id);
    Color::srgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}

/// Build the dark recessed CRT / UAC hardware backdrop for an upgrade icon.
fn build_backdrop(id: UpgradeId, accent: [u8; 3]) -> Canvas {
    let mut bg = Canvas::new(UPGRADE_ICON_SIZE, UPGRADE_ICON_SIZE);
    let salt = (id as u32 + 1) * 7919;
    let deep = mix_rgb(IRON_DARK, accent, 0.12);
    let mid = mix_rgb(IRON_DARK, accent, 0.24);
    for y in 0..64 {
        for x in 0..64 {
            let dx = (x as f32 - 31.5) / 32.0;
            let dy = (y as f32 - 31.5) / 32.0;
            let radial = (1.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            let mut c = mix_rgb(deep, mid, radial * radial);
            // Subtle CRT scanlines every 2 rows.
            if y % 2 == 0 {
                c = mix_rgb(c, INK, 0.22);
            }
            // Faint circuit grid every 8 px.
            if (x % 8 == 0 || y % 8 == 0) && x > 3 && x < 60 && y > 3 && y < 60 {
                c = mix_rgb(c, accent, 0.08);
            }
            // Subtle RF grit.
            let n = hash_noise(x as u32, y as u32, salt);
            if n > 0.90 {
                c = mix_rgb(c, accent, 0.12);
            }
            bg.set(x, y, c);
        }
    }
    // Central radial glow behind the subject.
    bg.glow(32.0, 32.0, 27.0, accent, 0.34);

    // Industrial bezel frame (signature apps wear a gold double trim).
    let sig = !id.is_core();
    bg.stroke_rect(0, 0, 64, 64, INK);
    bg.stroke_rect(1, 1, 62, 62, if sig { GOLD } else { mix_rgb(STEEL_MID, accent, 0.45) });
    bg.stroke_rect(2, 2, 60, 60, INK);
    if sig {
        bg.stroke_rect(3, 3, 58, 58, GOLD_DARK);
    }

    // Corner rivets.
    let rivet = if sig { GOLD } else { STEEL_HI };
    for (rx, ry) in [(4, 4), (58, 4), (4, 58), (58, 58)] {
        bg.fill_rect(rx, ry, 2, 2, rivet);
        bg.set(rx + 1, ry + 1, INK);
    }
    bg
}

/// Composite `fg` onto `bg` with a hard 2px drop shadow and 1px ink outline.
fn composite(mut bg: Canvas, fg: &Canvas, top_fx: Option<&Canvas>) -> Canvas {
    // 1. Hard offset drop shadow (+2, +2).
    for y in 0..64 {
        for x in 0..64 {
            if fg.get(x, y)[3] > 180 {
                bg.blend(x + 2, y + 2, INK, 0.72);
            }
        }
    }
    // 2. 1px ink outline around opaque foreground pixels.
    for y in 0..64 {
        for x in 0..64 {
            if fg.get(x, y)[3] <= 180 {
                let touches = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| fg.get(x + dx, y + dy)[3] > 180);
                if touches {
                    bg.set(x, y, INK);
                }
            }
        }
    }
    // 3. Foreground illustration.
    for y in 0..64 {
        for x in 0..64 {
            let p = fg.get(x, y);
            if p[3] > 0 {
                bg.blend(x, y, [p[0], p[1], p[2]], p[3] as f32 / 255.0);
            }
        }
    }
    // 4. Optional top-layer additive-like sparks/glints.
    if let Some(fx) = top_fx {
        for y in 0..64 {
            for x in 0..64 {
                let p = fx.get(x, y);
                if p[3] > 0 {
                    bg.blend(x, y, [p[0], p[1], p[2]], p[3] as f32 / 255.0);
                }
            }
        }
    }
    bg
}

// ---------------------------------------------------------------------------
// Individual 64x64 upgrade illustrations
// ---------------------------------------------------------------------------

/// 1. Dual-SIM Barrels: twin shotgun muzzles + two gold-contact SIM cards.
fn draw_dual_sim_barrels(fg: &mut Canvas, fx: &mut Canvas) {
    // Twin shotgun barrels seen from bold 3/4 front-angle.
    for cx in [22.0, 42.0] {
        // Outer barrel rim.
        fg.fill_circle(cx, 25.0, 11.0, STEEL_MID);
        fg.fill_circle(cx, 25.0, 9.5, STEEL_HI);
        fg.fill_circle(cx, 26.0, 8.5, IRON_MID);
        // Dark bore + inner rifling highlight.
        fg.fill_circle(cx, 25.0, 6.2, INK);
        fg.arc(cx, 25.0, 4.5, 6.0, -2.5, -0.7, STEEL_MID);
        // Specular glint on top rim.
        fg.fill_rect(cx as i32 - 4, 15, 5, 2, WHITE);
    }
    // Center rib & barrel bridge.
    fg.fill_rect(28, 18, 8, 16, IRON_MID);
    fg.fill_rect(30, 16, 4, 4, RED); // front bead sight

    // Two gold-contact SIM cards slotted below the barrels.
    for (sx, tilt) in [(13, 0), (35, 0)] {
        let sy = 37 + tilt;
        // Notched SIM card body.
        fg.fill_rect(sx, sy, 16, 19, AMBER);
        fg.fill_rect(sx + 1, sy + 1, 14, 17, GOLD);
        // Cut top-right corner notch.
        fg.fill_rect(sx + 12, sy, 4, 4, [0, 0, 0]);
        fg.set_rgba(sx + 12, sy, [0, 0, 0, 0]);
        fg.set_rgba(sx + 13, sy, [0, 0, 0, 0]);
        fg.set_rgba(sx + 14, sy, [0, 0, 0, 0]);
        fg.set_rgba(sx + 15, sy, [0, 0, 0, 0]);
        fg.set_rgba(sx + 13, sy + 1, [0, 0, 0, 0]);
        fg.set_rgba(sx + 14, sy + 1, [0, 0, 0, 0]);
        fg.set_rgba(sx + 15, sy + 1, [0, 0, 0, 0]);
        fg.set_rgba(sx + 14, sy + 2, [0, 0, 0, 0]);
        fg.set_rgba(sx + 15, sy + 2, [0, 0, 0, 0]);
        fg.set_rgba(sx + 15, sy + 3, [0, 0, 0, 0]);
        // Gold contact pad grid.
        fg.fill_rect(sx + 3, sy + 5, 10, 10, GOLD_DARK);
        fg.fill_rect(sx + 4, sy + 6, 8, 8, BONE);
        fg.fill_rect(sx + 7, sy + 6, 2, 8, GOLD_DARK);
        fg.fill_rect(sx + 4, sy + 9, 8, 2, GOLD_DARK);
    }

    // Pellet/muzzle sparks bursting upward.
    fx.glow(22.0, 25.0, 8.0, ORANGE, 0.45);
    fx.glow(42.0, 25.0, 8.0, ORANGE, 0.45);
    for (px, py) in [(16, 10), (26, 8), (38, 8), (48, 10), (32, 7)] {
        fx.fill_circle(px as f32, py as f32, 1.5, GOLD);
        fx.set(px, py, WHITE);
    }
}

/// 2. 5G Overclock: overclocked silicon die + lightning surge + 5G signal arcs.
fn draw_five_g_overclock(fg: &mut Canvas, fx: &mut Canvas) {
    // Copper pins around the processor package.
    for i in 0..5 {
        let off = 19 + i * 6;
        fg.fill_rect(off, 14, 3, 5, GOLD);
        fg.fill_rect(off, 47, 3, 5, GOLD);
        fg.fill_rect(14, off, 5, 3, GOLD);
        fg.fill_rect(47, off, 5, 3, GOLD);
    }
    // Chip substrate + bevel.
    fg.fill_rect(18, 18, 30, 30, IRON_MID);
    fg.stroke_rect(18, 18, 30, 30, STEEL_HI);
    fg.fill_rect(21, 21, 24, 24, GREEN_DARK);
    fg.stroke_rect(21, 21, 24, 24, GREEN);

    // High-voltage lightning bolt slicing through the die.
    fg.fill_tri((35.0, 13.0), (24.0, 34.0), (33.0, 34.0), GREEN);
    fg.fill_tri((31.0, 31.0), (41.0, 31.0), (29.0, 52.0), GREEN);
    fg.fill_tri((34.0, 18.0), (27.0, 32.0), (33.0, 32.0), WHITE);
    fg.fill_tri((31.0, 33.0), (38.0, 33.0), (30.0, 47.0), WHITE);

    // Radiating 5G signal arcs on top-right.
    fg.arc(48.0, 16.0, 6.0, 8.0, -2.5, -0.6, CYAN);
    fg.arc(48.0, 16.0, 11.0, 13.0, -2.4, -0.7, GREEN_HI);
    fx.glow(33.0, 33.0, 16.0, GREEN, 0.35);
}

/// 3. External Copper Antenna: telescopic copper dipole + braided coil + signal rings.
fn draw_copper_antenna(fg: &mut Canvas, fx: &mut Canvas) {
    // Radio signal arcs radiating from the antenna tip.
    for (ri, ro, c) in [(7.0, 9.0, GREEN), (13.0, 15.0, CYAN), (19.0, 21.0, GREEN_HI)] {
        fg.arc(32.0, 14.0, ri, ro, -0.8, 0.8, c);
        fg.arc(32.0, 14.0, ri, ro, 2.34, 3.94, c);
    }
    // Heavy bolted mount base.
    fg.fill_rect(20, 49, 24, 7, STEEL_MID);
    fg.fill_rect(22, 50, 20, 3, STEEL_HI);
    fg.fill_rect(25, 43, 14, 7, COPPER_DARK);
    // Braided copper loading coil.
    for y in [34, 37, 40] {
        fg.fill_rect(26, y, 12, 3, COPPER);
        fg.fill_rect(28, y, 5, 1, COPPER_HI);
    }
    // Telescopic copper mast.
    fg.fill_rect(29, 23, 6, 12, COPPER);
    fg.fill_rect(30, 23, 2, 12, COPPER_HI);
    fg.fill_rect(30, 14, 4, 10, COPPER);
    fg.fill_rect(31, 14, 1, 10, WHITE);
    // Glowing beacon orb at tip.
    fg.fill_circle(32.0, 14.0, 4.2, COPPER);
    fg.fill_circle(32.0, 14.0, 2.6, GREEN_HI);
    fg.set(31, 13, WHITE);
    fx.glow(32.0, 14.0, 11.0, GREEN, 0.45);
}

/// 4. Signal Siphon: glowing medical cross + siphoned demon energy stream.
fn draw_signal_siphon(fg: &mut Canvas, fx: &mut Canvas) {
    // Left: faint crimson demon orb being drained.
    fg.fill_circle(16.0, 22.0, 8.0, RED_DARK);
    fg.fill_circle(16.0, 22.0, 5.5, RED);
    fg.fill_rect(12, 20, 3, 2, GOLD);
    fg.fill_rect(17, 20, 3, 2, GOLD);

    // Siphon energy stream curving from demon orb into med-cell.
    fg.thick_line(22.0, 23.0, 33.0, 29.0, 2.2, RED);
    fg.thick_line(29.0, 27.0, 40.0, 36.0, 2.2, GREEN);
    fg.thick_line(23.0, 23.0, 39.0, 36.0, 0.8, WHITE);

    // Right-bottom: armored UAC medical battery with bold '+' cross.
    fg.fill_rect(26, 29, 28, 26, STEEL_MID);
    fg.fill_rect(28, 31, 24, 22, IRON_DARK);
    fg.stroke_rect(26, 29, 28, 26, STEEL_HI);
    // Glowing green '+' cross.
    fg.fill_rect(37, 34, 6, 16, GREEN);
    fg.fill_rect(32, 39, 16, 6, GREEN);
    fg.fill_rect(38, 35, 3, 14, GREEN_HI);
    fg.fill_rect(33, 40, 14, 3, GREEN_HI);

    // Signal bars above the med-cell.
    for (i, h) in [4, 7, 10, 13].iter().enumerate() {
        let bx = 34 + (i as i32) * 5;
        fg.fill_rect(bx, 25 - h, 3, *h, GREEN);
    }
    fx.glow(40.0, 42.0, 14.0, GREEN, 0.35);
}

/// 5. Firewall Daemon: riveted UAC riot shield + digital circuit grid + flames.
fn draw_firewall_daemon(fg: &mut Canvas, fx: &mut Canvas) {
    // Blazing firewall flames crowning the shield.
    fg.fill_tri((16.0, 24.0), (21.0, 9.0), (28.0, 22.0), RED);
    fg.fill_tri((24.0, 22.0), (32.0, 7.0), (40.0, 22.0), ORANGE);
    fg.fill_tri((36.0, 22.0), (43.0, 9.0), (48.0, 24.0), RED);
    fg.fill_tri((27.0, 22.0), (32.0, 12.0), (37.0, 22.0), GOLD);

    // Heavy hexagonal armor shield.
    fg.fill_rect(16, 19, 32, 20, STEEL_MID);
    fg.fill_tri((16.0, 39.0), (48.0, 39.0), (32.0, 56.0), STEEL_MID);
    // Inner recessed plate.
    fg.fill_rect(20, 22, 24, 16, IRON_DARK);
    fg.fill_tri((20.0, 38.0), (44.0, 38.0), (32.0, 51.0), IRON_DARK);
    // Bright top rim.
    fg.fill_rect(17, 19, 30, 3, STEEL_HI);

    // Glowing phosphor circuit grid inside shield.
    fg.fill_rect(31, 24, 2, 23, GREEN);
    fg.fill_rect(22, 31, 20, 2, GREEN);
    fg.fill_rect(24, 26, 4, 4, GREEN_HI);
    fg.fill_rect(36, 26, 4, 4, GREEN_HI);
    fg.fill_circle(32.0, 32.0, 3.5, ORANGE);
    fg.fill_circle(32.0, 32.0, 1.8, GOLD);
    fx.glow(32.0, 17.0, 13.0, ORANGE, 0.42);
}

/// 6. Packet Sniffer: sonar targeting reticle locking onto a demon silhouette.
fn draw_packet_sniffer(fg: &mut Canvas, fx: &mut Canvas) {
    // Outer radar rings.
    fg.ring(32.0, 32.0, 20.5, 22.5, CYAN);
    fg.ring(32.0, 32.0, 12.0, 13.2, CYAN_DARK);

    // Crosshair ticks.
    fg.fill_rect(31, 7, 2, 9, CYAN_HI);
    fg.fill_rect(31, 48, 2, 9, CYAN_HI);
    fg.fill_rect(7, 31, 9, 2, CYAN_HI);
    fg.fill_rect(48, 31, 9, 2, CYAN_HI);

    // Corner lock-on brackets.
    for (x, y, dx, dy) in [(13, 13, 1, 1), (50, 13, -1, 1), (13, 50, 1, -1), (50, 50, -1, -1)] {
        fg.fill_rect(x.min(x + dx * 6), y, 7, 2, RED);
        fg.fill_rect(x, y.min(y + dy * 6), 2, 7, RED);
    }

    // Marked demon skull silhouette in center.
    fg.fill_circle(32.0, 31.0, 7.5, RED);
    fg.fill_tri((24.0, 27.0), (21.0, 19.0), (28.0, 24.0), RED);
    fg.fill_tri((40.0, 27.0), (43.0, 19.0), (36.0, 24.0), RED);
    fg.fill_rect(27, 29, 3, 3, GOLD);
    fg.fill_rect(34, 29, 3, 3, GOLD);
    fg.fill_rect(29, 35, 6, 2, INK);

    // Floating cyan packet bits.
    for (px, py) in [(17, 22), (45, 21), (46, 42)] {
        fg.fill_rect(px, py, 4, 3, CYAN_HI);
    }
    fx.glow(32.0, 32.0, 14.0, CYAN, 0.30);
}

/// 7. EMP Overcharge: Tesla core discharging forked chain lightning to 3 nodes.
fn draw_emp_overcharge(fg: &mut Canvas, fx: &mut Canvas) {
    // 3 chained target nodes around perimeter.
    let nodes = [(13.0, 16.0), (51.0, 16.0), (32.0, 53.0)];
    // Jagged chain lightning from center core to each node.
    fg.lightning(&[(32.0, 29.0), (25.0, 21.0), (20.0, 23.0), nodes[0]], CYAN, WHITE);
    fg.lightning(&[(32.0, 29.0), (40.0, 24.0), (44.0, 19.0), nodes[1]], CYAN, WHITE);
    fg.lightning(&[(32.0, 29.0), (28.0, 39.0), (36.0, 44.0), nodes[2]], CYAN, WHITE);

    // Central high-voltage EMP core.
    fg.ring(32.0, 29.0, 9.5, 11.5, CYAN);
    fg.fill_circle(32.0, 29.0, 7.5, CYAN_DARK);
    fg.fill_circle(32.0, 29.0, 5.2, CYAN_HI);
    fg.fill_circle(32.0, 29.0, 2.8, WHITE);

    // Chained nodes.
    for (nx, ny) in nodes {
        fg.fill_circle(nx, ny, 4.5, VIOLET);
        fg.fill_circle(nx, ny, 2.2, WHITE);
        fx.glow(nx, ny, 8.0, CYAN, 0.45);
    }
    fx.glow(32.0, 29.0, 15.0, CYAN, 0.48);
}

/// 8. Airplane Mode Phase: tactical jet phasing through static glitch afterimages.
fn draw_airplane_mode_phase(fg: &mut Canvas, fx: &mut Canvas) {
    // Ghostly phase-afterimage speed streaks on the left.
    for (y, x0, x1, c) in [
        (18, 7, 26, CYAN_DARK),
        (26, 9, 32, CYAN),
        (32, 6, 36, CYAN_HI),
        (38, 9, 32, CYAN),
        (46, 7, 26, CYAN_DARK),
    ] {
        fg.fill_rect(x0, y, x1 - x0, 2, c);
    }

    // Ghost outline shifted left (phase shift effect).
    fg.fill_tri((18.0, 32.0), (34.0, 26.0), (34.0, 38.0), CYAN_DARK);
    fg.fill_tri((22.0, 16.0), (32.0, 32.0), (26.0, 32.0), CYAN_DARK);
    fg.fill_tri((22.0, 48.0), (32.0, 32.0), (26.0, 32.0), CYAN_DARK);

    // Crisp tactical airplane-mode silhouette pointing right.
    // Fuselage.
    fg.fill_rect(22, 29, 28, 6, BONE);
    fg.fill_tri((49.0, 29.0), (57.0, 32.0), (49.0, 35.0), WHITE);
    // Swept main wings.
    fg.fill_tri((30.0, 30.0), (42.0, 30.0), (26.0, 12.0), CYAN_HI);
    fg.fill_tri((30.0, 34.0), (42.0, 34.0), (26.0, 52.0), CYAN_HI);
    // Tail stabilizers.
    fg.fill_tri((22.0, 30.0), (28.0, 30.0), (19.0, 21.0), STEEL_HI);
    fg.fill_tri((22.0, 34.0), (28.0, 34.0), (19.0, 43.0), STEEL_HI);
    // Cockpit visor.
    fg.fill_rect(43, 30, 5, 4, CYAN);
    fx.glow(42.0, 32.0, 14.0, CYAN, 0.35);
}

/// 9. High-Capacity Cell: oversized industrial dual-cell battery with glowing charge bars.
fn draw_high_capacity_cell(fg: &mut Canvas, fx: &mut Canvas) {
    // Battery terminal caps on top.
    fg.fill_rect(20, 10, 9, 5, COPPER);
    fg.fill_rect(35, 10, 9, 5, COPPER);
    fg.fill_rect(22, 11, 5, 2, COPPER_HI);
    fg.fill_rect(37, 11, 5, 2, COPPER_HI);

    // Heavy armored battery casing.
    fg.fill_rect(14, 15, 36, 40, STEEL_MID);
    fg.stroke_rect(14, 15, 36, 40, STEEL_HI);
    fg.fill_rect(18, 19, 28, 32, IRON_DARK);

    // Hazard stripe header band.
    fg.fill_rect(15, 16, 34, 4, AMBER);
    for x in (16..46).step_by(6) {
        fg.fill_rect(x, 16, 3, 4, INK);
    }

    // Four brimming charge bars inside the window.
    for (i, c) in [GREEN_HI, GREEN, GREEN, AMBER].iter().enumerate() {
        let y = 23 + i as i32 * 7;
        fg.fill_rect(20, y, 24, 5, *c);
        fg.fill_rect(21, y, 22, 1, WHITE);
    }

    // Center '+' overcharge badge.
    fg.fill_circle(47.0, 47.0, 7.5, AMBER);
    fg.fill_rect(46, 43, 2, 8, INK);
    fg.fill_rect(43, 46, 8, 2, INK);
    fx.glow(32.0, 35.0, 14.0, GREEN, 0.28);
}

/// 10. Sub-GHz Penetration: steel bunker wall pierced by low-frequency cyan waves.
fn draw_sub_ghz_penetration(fg: &mut Canvas, fx: &mut Canvas) {
    // Vertical bunker wall cross-section in the center.
    fg.fill_rect(26, 9, 12, 46, STEEL_MID);
    fg.stroke_rect(26, 9, 12, 46, STEEL_HI);
    // Wall brick/rivet seams.
    for y in [18, 27, 36, 45] {
        fg.fill_rect(27, y, 10, 2, IRON_DARK);
    }

    // Three low-frequency sine waves punching straight through the wall.
    for (base_y, amp, col) in [(21.0, 3.5, CYAN), (32.0, 5.0, CYAN_HI), (43.0, 3.5, CYAN)] {
        let mut prev: Option<(f32, f32)> = None;
        for px in 8..=54 {
            let t = (px as f32 - 8.0) * 0.24;
            let py = base_y + t.sin() * amp;
            if let Some((x0, y0)) = prev {
                fg.thick_line(x0, y0, px as f32, py, 1.3, col);
            }
            prev = Some((px as f32, py));
        }
    }
    // Glowing breach points on wall faces + route arrow on right.
    fg.fill_tri((48.0, 25.0), (57.0, 32.0), (48.0, 39.0), GREEN);
    fg.fill_tri((50.0, 28.0), (55.0, 32.0), (50.0, 36.0), WHITE);
    fx.glow(32.0, 32.0, 14.0, CYAN, 0.42);
}

/// 11. Doppler Overdrive: blue-shifted Mach shock cone + red-shifted wake.
fn draw_doppler_overdrive(fg: &mut Canvas, fx: &mut Canvas) {
    // Red-shifted trailing waves on the left.
    fg.arc(28.0, 32.0, 15.0, 17.5, 2.2, 4.1, RED);
    fg.arc(28.0, 32.0, 9.0, 11.5, 2.1, 4.2, ORANGE);

    // Blue-shifted compressed Mach cone on the right.
    fg.thick_line(54.0, 32.0, 24.0, 11.0, 2.2, CYAN);
    fg.thick_line(54.0, 32.0, 24.0, 53.0, 2.2, CYAN);
    fg.thick_line(47.0, 32.0, 26.0, 17.0, 1.6, CYAN_HI);
    fg.thick_line(47.0, 32.0, 26.0, 47.0, 1.6, CYAN_HI);

    // High-speed kinetic projectile / sonic core.
    fg.fill_tri((24.0, 26.0), (53.0, 32.0), (24.0, 38.0), WHITE);
    fg.fill_tri((27.0, 29.0), (48.0, 32.0), (27.0, 35.0), CYAN_HI);
    // Double chevron speed arrows.
    fg.thick_line(14.0, 26.0, 20.0, 32.0, 1.5, GOLD);
    fg.thick_line(20.0, 32.0, 14.0, 38.0, 1.5, GOLD);
    fx.glow(46.0, 32.0, 12.0, CYAN, 0.45);
}

/// 12. Blast Thrusters: rocket warhead + blazing thruster exhaust plumes.
fn draw_blast_thrusters(fg: &mut Canvas, fx: &mut Canvas) {
    // Blazing blast plumes erupting downward.
    fg.fill_tri((18.0, 38.0), (32.0, 38.0), (14.0, 57.0), RED);
    fg.fill_tri((32.0, 38.0), (46.0, 38.0), (50.0, 57.0), RED);
    fg.fill_tri((22.0, 38.0), (42.0, 38.0), (32.0, 58.0), ORANGE);
    fg.fill_tri((26.0, 39.0), (38.0, 39.0), (32.0, 52.0), GOLD);
    fg.fill_tri((29.0, 39.0), (35.0, 39.0), (32.0, 46.0), WHITE);

    // Chunky UAC rocket warhead body.
    fg.fill_tri((32.0, 7.0), (21.0, 22.0), (43.0, 22.0), RED);
    fg.fill_tri((32.0, 10.0), (27.0, 20.0), (34.0, 20.0), ORANGE);
    fg.fill_rect(21, 22, 22, 16, STEEL_MID);
    fg.fill_rect(23, 22, 6, 16, STEEL_HI);
    // Hazard band on fuselage.
    fg.fill_rect(21, 27, 22, 4, AMBER);
    // Side stabilizer fins.
    fg.fill_tri((21.0, 28.0), (12.0, 40.0), (21.0, 38.0), RED_DARK);
    fg.fill_tri((43.0, 28.0), (52.0, 40.0), (43.0, 38.0), RED_DARK);
    // Thruster nozzle bell.
    fg.fill_rect(24, 38, 16, 4, IRON_MID);
    fx.glow(32.0, 46.0, 15.0, ORANGE, 0.50);
}

/// 13. Store & Forward (Signature): 3 queued packet crystals discharging lightning.
fn draw_store_and_forward(fg: &mut Canvas, fx: &mut Canvas) {
    // 3 glowing queued packet crystals along the top.
    for (i, cx) in [18, 32, 46].iter().enumerate() {
        let c = if i == 1 { GOLD } else { CYAN_HI };
        fg.fill_tri((*cx as f32, 11.0), (*cx as f32 - 6.0, 19.0), (*cx as f32 + 6.0, 19.0), c);
        fg.fill_tri((*cx as f32, 27.0), (*cx as f32 - 6.0, 19.0), (*cx as f32 + 6.0, 19.0), if i == 1 { AMBER } else { CYAN });
        fg.fill_rect(*cx - 1, 16, 2, 4, WHITE);
    }

    // Converging discharge bolts into a massive ground strike.
    fg.lightning(&[(18.0, 26.0), (25.0, 35.0), (32.0, 37.0)], CYAN, WHITE);
    fg.lightning(&[(46.0, 26.0), (39.0, 35.0), (32.0, 37.0)], CYAN, WHITE);
    fg.lightning(&[(32.0, 26.0), (30.0, 36.0), (35.0, 43.0), (28.0, 54.0)], GOLD, WHITE);

    // Impact ring at bottom.
    fg.fill_ellipse(28.0, 54.0, 12.0, 3.5, GOLD);
    fg.fill_ellipse(28.0, 54.0, 6.0, 1.8, WHITE);
    fx.glow(32.0, 30.0, 16.0, GOLD, 0.38);
}

/// 14. Emergency Callback (Signature): ringing gold tactical handset + EMP shock ring.
fn draw_emergency_callback(fg: &mut Canvas, fx: &mut Canvas) {
    // Expanding gold EMP callback rings.
    fg.ring(32.0, 32.0, 20.5, 22.5, GOLD);
    fg.ring(32.0, 32.0, 15.0, 16.5, RED);

    // Classic angled tactical handset silhouette.
    fg.thick_line(19.0, 43.0, 43.0, 19.0, 4.5, GOLD);
    fg.fill_circle(19.0, 43.0, 6.2, AMBER);
    fg.fill_circle(43.0, 19.0, 6.2, AMBER);
    fg.fill_circle(19.0, 43.0, 3.2, GOLD);
    fg.fill_circle(43.0, 19.0, 3.2, GOLD);
    // Highlight spine.
    fg.thick_line(22.0, 40.0, 40.0, 22.0, 1.2, WHITE);

    // Emergency '!' lightning flash in upper-left.
    fg.fill_rect(14, 12, 4, 11, RED);
    fg.fill_rect(14, 25, 4, 4, RED);
    fg.fill_rect(15, 13, 2, 9, WHITE);
    fx.glow(32.0, 32.0, 15.0, GOLD, 0.36);
}

/// 15. Missed Call (Signature): vibrating decoy smartphone + amber alert ripples.
fn draw_missed_call(fg: &mut Canvas, fx: &mut Canvas) {
    // Concentric lure ripples radiating around the handset.
    fg.arc(32.0, 33.0, 17.0, 19.0, -0.7, 0.7, AMBER);
    fg.arc(32.0, 33.0, 17.0, 19.0, 2.44, 3.84, AMBER);
    fg.arc(32.0, 33.0, 22.0, 24.0, -0.6, 0.6, RED);
    fg.arc(32.0, 33.0, 22.0, 24.0, 2.54, 3.74, RED);

    // Rugged smartphone chassis.
    fg.fill_rect(21, 13, 22, 38, STEEL_MID);
    fg.stroke_rect(21, 13, 22, 38, STEEL_HI);
    // Glowing amber/red missed-call OLED screen.
    fg.fill_rect(24, 17, 16, 28, RED_DARK);
    fg.stroke_rect(24, 17, 16, 28, AMBER);

    // Big bold '!' alert on screen.
    fg.fill_rect(30, 20, 4, 13, GOLD);
    fg.fill_rect(30, 36, 4, 4, GOLD);
    fg.fill_rect(31, 21, 2, 11, WHITE);
    // Home bar + speaker slit.
    fg.fill_rect(29, 15, 6, 1, INK);
    fg.fill_rect(29, 47, 6, 2, AMBER);
    fx.glow(32.0, 31.0, 14.0, AMBER, 0.40);
}

/// 16. Signal Spoofer (Signature): holographic 4-bar cyan signal over red dead-zone X.
fn draw_signal_spoofer(fg: &mut Canvas, fx: &mut Canvas) {
    // Red dead-zone 'X' crossed behind/underneath.
    fg.thick_line(13.0, 15.0, 31.0, 33.0, 2.2, RED);
    fg.thick_line(31.0, 15.0, 13.0, 33.0, 2.2, RED);

    // Holographic projector base with dash streaks.
    fg.fill_rect(12, 48, 40, 5, STEEL_MID);
    fg.fill_rect(14, 49, 36, 2, CYAN_HI);

    // 4 glowing spoofed cyan signal bars rising with glitch slices.
    for (i, h) in [10, 17, 24, 31].iter().enumerate() {
        let bx = 17 + i as i32 * 9;
        let by = 46 - h;
        fg.fill_rect(bx, by, 6, *h, CYAN);
        fg.fill_rect(bx + 1, by + 1, 2, *h - 2, CYAN_HI);
        // Horizontal glitch offset slice.
        if i % 2 == 1 {
            fg.fill_rect(bx + 2, by + h / 2, 6, 2, WHITE);
        }
    }
    fx.glow(36.0, 32.0, 15.0, CYAN, 0.42);
}

/// 17. Jammer Hijack (Signature): shattered demon jammer rewired into a 5-bar green hotspot.
fn draw_jammer_hijack(fg: &mut Canvas, fx: &mut Canvas) {
    // Emerald hotspot halo rings.
    fg.ring(32.0, 24.0, 16.5, 18.5, GREEN);
    fg.ring(32.0, 24.0, 11.0, 12.5, GREEN_HI);

    // Rewired demonic router base (cracked crimson/iron core turned emerald).
    fg.fill_rect(18, 41, 28, 13, IRON_MID);
    fg.stroke_rect(18, 41, 28, 13, GREEN);
    // Glowing emerald status LEDs on the hijacked router.
    for x in [22, 28, 34, 40] {
        fg.fill_rect(x, 46, 3, 4, GREEN_HI);
    }

    // Twin hijacked antenna prongs with glowing green arcs.
    fg.thick_line(24.0, 41.0, 18.0, 21.0, 2.0, STEEL_HI);
    fg.thick_line(40.0, 41.0, 46.0, 21.0, 2.0, STEEL_HI);
    fg.fill_rect(30, 22, 4, 19, STEEL_MID);
    // Hijacked emitter orb.
    fg.fill_circle(32.0, 22.0, 5.5, GREEN);
    fg.fill_circle(32.0, 22.0, 2.8, WHITE);
    // Rewire lightning bridging the prongs.
    fg.lightning(&[(18.0, 21.0), (25.0, 24.0), (32.0, 22.0), (39.0, 24.0), (46.0, 21.0)], GREEN, WHITE);
    fx.glow(32.0, 23.0, 15.0, GREEN, 0.46);
}

/// Render a 64x64 procedural pixel-art [`Image`] for one [`UpgradeId`].
pub fn gen_upgrade_icon(id: UpgradeId) -> Image {
    let accent = upgrade_accent_rgb(id);
    let bg = build_backdrop(id, accent);
    let mut fg = Canvas::new(UPGRADE_ICON_SIZE, UPGRADE_ICON_SIZE);
    let mut fx = Canvas::new(UPGRADE_ICON_SIZE, UPGRADE_ICON_SIZE);

    match id {
        UpgradeId::DualSimBarrels => draw_dual_sim_barrels(&mut fg, &mut fx),
        UpgradeId::FiveGOverclock => draw_five_g_overclock(&mut fg, &mut fx),
        UpgradeId::CopperAntenna => draw_copper_antenna(&mut fg, &mut fx),
        UpgradeId::SignalSiphon => draw_signal_siphon(&mut fg, &mut fx),
        UpgradeId::FirewallDaemon => draw_firewall_daemon(&mut fg, &mut fx),
        UpgradeId::PacketSniffer => draw_packet_sniffer(&mut fg, &mut fx),
        UpgradeId::EmpOvercharge => draw_emp_overcharge(&mut fg, &mut fx),
        UpgradeId::AirplaneModePhase => draw_airplane_mode_phase(&mut fg, &mut fx),
        UpgradeId::HighCapacityCell => draw_high_capacity_cell(&mut fg, &mut fx),
        UpgradeId::SubGhzPenetration => draw_sub_ghz_penetration(&mut fg, &mut fx),
        UpgradeId::DopplerOverdrive => draw_doppler_overdrive(&mut fg, &mut fx),
        UpgradeId::BlastThrusters => draw_blast_thrusters(&mut fg, &mut fx),
        UpgradeId::StoreAndForward => draw_store_and_forward(&mut fg, &mut fx),
        UpgradeId::EmergencyCallback => draw_emergency_callback(&mut fg, &mut fx),
        UpgradeId::MissedCall => draw_missed_call(&mut fg, &mut fx),
        UpgradeId::SignalSpoofer => draw_signal_spoofer(&mut fg, &mut fx),
        UpgradeId::JammerHijack => draw_jammer_hijack(&mut fg, &mut fx),
    }

    composite(bg, &fg, Some(&fx)).into_image()
}

/// Generate all 17 upgrade icons in [`UpgradeId::ALL`] order.
pub fn create_upgrade_icons(images: &mut Assets<Image>) -> [Handle<Image>; UpgradeId::ALL.len()] {
    UpgradeId::ALL.map(|id| images.add(gen_upgrade_icon(id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_upgrade_icons_are_64x64_opaque_and_distinct() {
        let mut raw: Vec<(UpgradeId, Vec<u8>)> = Vec::with_capacity(UpgradeId::ALL.len());
        for id in UpgradeId::ALL {
            let img = gen_upgrade_icon(id);
            assert_eq!(img.width(), UPGRADE_ICON_SIZE);
            assert_eq!(img.height(), UPGRADE_ICON_SIZE);
            let data = img.data.expect("upgrade icon has pixel bytes");
            assert_eq!(data.len(), (UPGRADE_ICON_SIZE * UPGRADE_ICON_SIZE * 4) as usize);
            assert!(data.as_chunks::<4>().0.iter().all(|px| px[3] == 255), "{id:?} must be fully opaque");
            // Check bright foreground contrast exists (not a blank dark tile).
            let bright_px = data.as_chunks::<4>().0.iter().filter(|px| px[0].max(px[1]).max(px[2]) > 180).count();
            assert!(bright_px >= 80, "{id:?} has too few bright pixels ({bright_px})");
            raw.push((id, data));
        }
        // Every pair of upgrade icons must be visually distinct.
        for i in 0..raw.len() {
            for j in (i + 1)..raw.len() {
                let diff = raw[i]
                    .1
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(raw[j].1.as_chunks::<4>().0.iter())
                    .filter(|(a, b)| a != b)
                    .count();
                assert!(diff >= 300, "{:?} and {:?} are too similar ({diff} diff px)", raw[i].0, raw[j].0);
            }
        }
    }
}
