//! Procedural retro pixel-art textures + shared materials and meshes.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::math::Affine2;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use std::f32::consts::TAU;

use crate::level::CELL_SIZE;

pub const TEX_SIZE: u32 = 64;

/// Shared render handles created once at startup.
#[derive(Resource, Clone)]
pub struct GameAssets {
    // Materials
    pub wall: Handle<StandardMaterial>,
    pub wall_tall: Handle<StandardMaterial>,
    pub floor: Handle<StandardMaterial>,
    pub regolith: Handle<StandardMaterial>,
    pub catwalk: Handle<StandardMaterial>,
    pub ceiling: Handle<StandardMaterial>,
    pub lava: Handle<StandardMaterial>,
    pub jammer: Handle<StandardMaterial>,
    pub jammer_core: Handle<StandardMaterial>,
    pub tower_panel: Handle<StandardMaterial>,
    pub beacon: Handle<StandardMaterial>,
    pub lamp: Handle<StandardMaterial>,
    // Textures (kept for UI / Milestone 2 viewmodels)
    pub badge: Handle<StandardMaterial>,
    pub strip: Handle<StandardMaterial>,
    pub tex_wall: Handle<Image>,
    pub tex_jammer: Handle<Image>,
    pub tex_tower: Handle<Image>,
    // Meshes
    pub beacon_mesh: Handle<Mesh>,
    pub jammer_shell: Handle<Mesh>,
    pub jammer_core_mesh: Handle<Mesh>,
    /// Small reusable shapes for Milestone 2 (projectiles, gibs, pickups).
    pub sphere_small: Handle<Mesh>,
    pub cube_small: Handle<Mesh>,
    /// Per-sector static level materials, indexed by [`FloorTheme::index`].
    pub themes: [ThemeMaterials; 5],
    /// Pre-baked volatile server-coolant drum (one merged mesh per material,
    /// base at y = 0) shared by every barrel.
    pub barrel_model: Vec<(Handle<Mesh>, Handle<StandardMaterial>)>,
    /// Pre-baked jump pad base (plate, bevel, rim, vents), base at y = 0.
    pub pad_base_model: Vec<(Handle<Mesh>, Handle<StandardMaterial>)>,
    /// Glow ring + core disc of a jump pad (material swapped by power state).
    pub pad_glow_mesh: Handle<Mesh>,
    /// Shared jump pad glow materials: powered (cyan/acid-green) and dormant (dim crimson/amber).
    pub pad_powered: Handle<StandardMaterial>,
    pub pad_dormant: Handle<StandardMaterial>,
}

impl GameAssets {
    /// Static level materials of the sector theme for `floor`.
    pub fn theme_for_floor(&self, floor: u32) -> &ThemeMaterials {
        &self.themes[FloorTheme::for_floor(floor).index()]
    }
}

/// Static level materials of one sector theme.
#[derive(Clone)]
pub struct ThemeMaterials {
    pub theme: FloorTheme,
    pub wall: Handle<StandardMaterial>,
    pub wall_tall: Handle<StandardMaterial>,
    pub floor: Handle<StandardMaterial>,
    pub regolith: Handle<StandardMaterial>,
    pub catwalk: Handle<StandardMaterial>,
    pub ceiling: Handle<StandardMaterial>,
    pub lava: Handle<StandardMaterial>,
    pub lamp: Handle<StandardMaterial>,
    /// Dark gunmetal architectural trim (pilasters, skirting, trusses, racks).
    pub trim: Handle<StandardMaterial>,
    /// Theme-colored emissive accents (rack LEDs, emitter strips, slag grilles).
    pub accent_emissive: Handle<StandardMaterial>,
    /// Unanimated emissive of `lava` (the hazard pulse scales this).
    pub lava_emissive_base: LinearRgba,
    /// Unanimated emissive of `accent_emissive` (the LED pulse scales this).
    pub accent_emissive_base: LinearRgba,
}

// ---------------------------------------------------------------------------
// Floor 1-5 sector themes
// ---------------------------------------------------------------------------

/// Visual identity of a floor (Endless floors 6+ cycle through all five).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloorTheme {
    RustBunker,
    ToxicCoolant,
    CryoRelay,
    MagmaFoundry,
    ObsidianCore,
}

/// Palette + lighting of a sector theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloorThemeSpec {
    pub name: &'static str,
    /// Open-roof sky (camera clear color).
    pub sky_color: Color,
    pub fog_color: Color,
    /// Fog tint toward the directional light.
    pub fog_dir_color: Color,
    pub sun_color: Color,
    pub sun_illuminance: f32,
    /// Most ceiling lamps.
    pub lamp_warm: Color,
    /// Every third ceiling lamp.
    pub lamp_accent: Color,
    pub hazard_light_color: Color,
    /// Texture tints (sRGB multipliers) for the steel panels.
    pub wall_tint: [f32; 3],
    pub floor_tint: [f32; 3],
    pub regolith_tint: [f32; 3],
    /// Hazard stripe / trim accent on walls and catwalks (also the emissive
    /// accent color of racks and sector props).
    pub trim: [u8; 3],
    /// Dark gunmetal of architectural trim (pilasters, trusses, racks).
    pub gunmetal: Color,
    /// Hazard pit gradient: crust, mid glow, hottest.
    pub pit_ramp: [[u8; 3]; 3],
    /// Hazard pit emissive strength (linear).
    pub pit_emissive: [f32; 3],
}

impl FloorTheme {
    pub const ALL: [FloorTheme; 5] =
        [FloorTheme::RustBunker, FloorTheme::ToxicCoolant, FloorTheme::CryoRelay, FloorTheme::MagmaFoundry, FloorTheme::ObsidianCore];

    /// Theme of a floor: 1..=5 map in order, 6+ wrap around.
    pub fn for_floor(floor: u32) -> FloorTheme {
        FloorTheme::ALL[(floor.saturating_sub(1) as usize) % 5]
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        self.spec().name
    }

    pub fn sky_color(self) -> Color {
        self.spec().sky_color
    }

    pub fn spec(self) -> FloorThemeSpec {
        match self {
            FloorTheme::RustBunker => FloorThemeSpec {
                name: "RUST BUNKER",
                sky_color: Color::srgb(0.32, 0.04, 0.03),
                fog_color: Color::srgb(0.12, 0.16, 0.215),
                fog_dir_color: Color::srgba(1.0, 0.5, 0.25, 0.28),
                sun_color: Color::srgb(1.0, 0.74, 0.57),
                sun_illuminance: 2550.0,
                lamp_warm: Color::srgb(1.0, 0.68, 0.41),
                lamp_accent: Color::srgb(0.26, 0.79, 1.0),
                hazard_light_color: Color::srgb(1.0, 0.3, 0.05),
                wall_tint: [1.0, 1.0, 1.0],
                floor_tint: [1.0, 1.0, 1.0],
                regolith_tint: [1.0, 1.0, 1.0],
                trim: [222, 170, 20],
                gunmetal: Color::srgb(0.21, 0.26, 0.29),
                pit_ramp: [[30, 8, 6], [255, 90, 10], [255, 240, 120]],
                pit_emissive: [6.0, 3.0, 1.0],
            },
            FloorTheme::ToxicCoolant => FloorThemeSpec {
                name: "TOXIC COOLANT",
                sky_color: Color::srgb(0.2, 0.1, 0.035),
                fog_color: Color::srgb(0.045, 0.085, 0.075),
                fog_dir_color: Color::srgba(0.45, 0.9, 0.55, 0.35),
                sun_color: Color::srgb(0.75, 0.95, 0.5),
                sun_illuminance: 1500.0,
                lamp_warm: Color::srgb(0.35, 1.0, 0.8),
                lamp_accent: Color::srgb(1.0, 0.7, 0.25),
                hazard_light_color: Color::srgb(0.4, 1.0, 0.15),
                wall_tint: [0.78, 0.88, 0.62],
                floor_tint: [0.8, 0.92, 0.72],
                regolith_tint: [0.62, 0.78, 0.5],
                trim: [120, 230, 40],
                gunmetal: Color::srgb(0.11, 0.14, 0.12),
                pit_ramp: [[8, 28, 6], [50, 190, 20], [200, 255, 100]],
                pit_emissive: [1.6, 6.0, 0.8],
            },
            FloorTheme::CryoRelay => FloorThemeSpec {
                name: "CRYO RELAY",
                sky_color: Color::srgb(0.15, 0.05, 0.17),
                fog_color: Color::srgb(0.05, 0.07, 0.12),
                fog_dir_color: Color::srgba(0.55, 0.75, 1.0, 0.35),
                sun_color: Color::srgb(0.65, 0.75, 1.0),
                sun_illuminance: 1700.0,
                lamp_warm: Color::srgb(0.78, 0.92, 1.0),
                lamp_accent: Color::srgb(0.3, 0.85, 1.0),
                hazard_light_color: Color::srgb(0.3, 0.7, 1.0),
                wall_tint: [0.72, 0.84, 1.08],
                floor_tint: [0.78, 0.88, 1.06],
                regolith_tint: [0.7, 0.78, 1.0],
                trim: [200, 235, 255],
                gunmetal: Color::srgb(0.17, 0.2, 0.24),
                pit_ramp: [[6, 14, 40], [30, 120, 230], [210, 245, 255]],
                pit_emissive: [1.0, 3.6, 7.0],
            },
            FloorTheme::MagmaFoundry => FloorThemeSpec {
                name: "MAGMA FOUNDRY",
                sky_color: Color::srgb(0.4, 0.11, 0.02),
                fog_color: Color::srgb(0.2, 0.065, 0.02),
                fog_dir_color: Color::srgba(1.0, 0.55, 0.15, 0.45),
                sun_color: Color::srgb(1.0, 0.55, 0.2),
                sun_illuminance: 2000.0,
                lamp_warm: Color::srgb(1.0, 0.72, 0.25),
                lamp_accent: Color::srgb(1.0, 0.42, 0.1),
                hazard_light_color: Color::srgb(1.0, 0.45, 0.08),
                wall_tint: [0.6, 0.54, 0.5],
                floor_tint: [0.66, 0.58, 0.54],
                regolith_tint: [0.55, 0.42, 0.38],
                trim: [255, 140, 20],
                gunmetal: Color::srgb(0.14, 0.1, 0.085),
                pit_ramp: [[40, 6, 2], [255, 80, 0], [255, 225, 90]],
                pit_emissive: [9.0, 3.6, 0.6],
            },
            FloorTheme::ObsidianCore => FloorThemeSpec {
                name: "OBSIDIAN CORE",
                sky_color: Color::srgb(0.13, 0.01, 0.035),
                fog_color: Color::srgb(0.07, 0.02, 0.09),
                fog_dir_color: Color::srgba(0.7, 0.25, 0.9, 0.4),
                sun_color: Color::srgb(0.75, 0.3, 0.85),
                sun_illuminance: 2250.0,
                lamp_warm: Color::srgb(1.0, 0.38, 0.32),
                lamp_accent: Color::srgb(0.55, 0.45, 1.0),
                hazard_light_color: Color::srgb(0.85, 0.2, 0.95),
                wall_tint: [0.4, 0.36, 0.46],
                floor_tint: [0.46, 0.42, 0.52],
                regolith_tint: [0.42, 0.3, 0.4],
                trim: [200, 30, 70],
                gunmetal: Color::srgb(0.15, 0.13, 0.21),
                pit_ramp: [[20, 4, 24], [170, 20, 100], [255, 130, 235]],
                pit_emissive: [5.0, 1.0, 6.0],
            },
        }
    }
}

pub struct AssetsGenPlugin;

impl Plugin for AssetsGenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreStartup, (create_game_assets, init_projectile_textures));
    }
}

// ---------------------------------------------------------------------------
// Pixel buffer helpers
// ---------------------------------------------------------------------------

/// Simple RGBA8 canvas.
pub struct Canvas {
    pub size: u32,
    pub data: Vec<u8>,
}

impl Canvas {
    pub fn new(size: u32) -> Self {
        Canvas { size, data: vec![0; (size * size * 4) as usize] }
    }

    pub fn set(&mut self, x: u32, y: u32, c: [u8; 3]) {
        let i = ((y % self.size) * self.size + (x % self.size)) as usize * 4;
        self.data[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
    }

    pub fn get(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y % self.size) * self.size + (x % self.size)) as usize * 4;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }

    pub fn fill_with(&mut self, mut f: impl FnMut(u32, u32) -> [u8; 3]) {
        for y in 0..self.size {
            for x in 0..self.size {
                let c = f(x, y);
                self.set(x, y, c);
            }
        }
    }

    pub fn rect(&mut self, x0: u32, y0: u32, w: u32, h: u32, c: [u8; 3]) {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                self.set(x, y, c);
            }
        }
    }

    pub fn into_image(self) -> Image {
        let mut img = Image::new(
            Extent3d { width: self.size, height: self.size, depth_or_array_layers: 1 },
            TextureDimension::D2,
            self.data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
        );
        // Nearest-neighbour filtering (crunchy pixels) + repeat for tiling UVs.
        img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            ..ImageSamplerDescriptor::nearest()
        });
        img
    }
}

/// Deterministic integer hash noise in `[0, 1)`.
pub fn hash_noise(x: u32, y: u32, salt: u32) -> f32 {
    let mut h = x.wrapping_mul(0x8DA6_B343) ^ y.wrapping_mul(0xD816_3841) ^ salt.wrapping_mul(0xCB1A_B31F);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5BD1_E995);
    h ^= h >> 15;
    (h & 0x00FF_FFFF) as f32 / 16_777_216.0
}

fn shade(c: [u8; 3], f: f32) -> [u8; 3] {
    c.map(|v| (v as f32 * f).clamp(0.0, 255.0) as u8)
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| (a[i] as f32 * (1.0 - t) + b[i] as f32 * t) as u8)
}

// ---------------------------------------------------------------------------
// Textures
// ---------------------------------------------------------------------------

/// Riveted bunker steel panels with a hazard stripe band and grime.
pub fn bunker_wall_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    let steel = [92, 88, 86];
    c.fill_with(|x, y| {
        let n = hash_noise(x, y, 1);
        let mut col = shade(steel, 0.8 + n * 0.3);
        // Panel seams every 32 px.
        if x % 32 == 0 || y % 32 == 0 {
            col = shade(steel, 0.45);
        } else if x % 32 == 1 || y % 32 == 1 {
            col = shade(steel, 1.25);
        }
        // Grime streaks dripping down.
        let streak = hash_noise(x, 0, 7);
        if streak > 0.82 && hash_noise(x, y / 6, 8) > 0.35 {
            col = mix(col, [60, 30, 20], 0.45);
        }
        col
    });
    // Hazard stripe band.
    for y in 44..52 {
        for x in 0..TEX_SIZE {
            let stripe = ((x + y) / 4) % 2 == 0;
            let base = if stripe { [222, 170, 20] } else { [24, 22, 20] };
            c.set(x, y, shade(base, 0.85 + hash_noise(x, y, 3) * 0.2));
        }
    }
    // Rivets at panel corners.
    for (rx, ry) in [(5, 5), (27, 5), (5, 27), (27, 27), (37, 5), (59, 5), (37, 27), (59, 27), (5, 37), (27, 37), (37, 37), (59, 37), (5, 59), (27, 59), (37, 59), (59, 59)] {
        c.set(rx, ry, [170, 168, 160]);
        c.set(rx + 1, ry, [120, 118, 112]);
        c.set(rx, ry + 1, [70, 68, 64]);
        c.set(rx + 1, ry + 1, [50, 48, 46]);
    }
    c
}

/// Diamond-grated dark metal floor.
pub fn grated_floor_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let n = hash_noise(x, y, 11);
        let gx = (x % 8) as i32 - 4;
        let gy = (y % 8) as i32 - 4;
        let bar = (gx.abs() + gy.abs()) >= 4;
        let base = if bar { [78, 74, 70] } else { [22, 18, 18] };
        let mut col = shade(base, 0.8 + n * 0.35);
        if x % 32 == 0 || y % 32 == 0 {
            col = [40, 36, 34];
        }
        // Rust spots.
        if hash_noise(x / 3, y / 3, 12) > 0.9 {
            col = mix(col, [120, 50, 22], 0.6);
        }
        col
    });
    c
}

/// Martian rock / regolith: ochre-red speckled dirt with pebbles.
pub fn regolith_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let n1 = hash_noise(x, y, 21);
        let n2 = hash_noise(x / 4, y / 4, 22);
        let n3 = hash_noise(x / 8, y / 8, 23);
        let v = n1 * 0.25 + n2 * 0.4 + n3 * 0.35;
        let mut col = mix([92, 34, 20], [168, 78, 42], v);
        if n1 > 0.96 {
            col = [200, 120, 80];
        } else if n1 < 0.04 {
            col = [50, 18, 12];
        }
        col
    });
    c
}

/// Raised catwalk plate: tread plate with yellow edge trim.
pub fn catwalk_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let n = hash_noise(x, y, 31);
        let mut col = shade([110, 106, 98], 0.75 + n * 0.3);
        // Tread bumps (diagonal pairs).
        let (cx, cy) = (x % 10, y % 10);
        if (cx == 2 && cy < 4 && cy > 0) || (cx > 5 && cx < 9 && cy == 7) {
            col = [160, 156, 146];
        }
        if !(3..=60).contains(&x) || !(3..=60).contains(&y) {
            col = if ((x + y) / 3) % 2 == 0 { [210, 160, 24] } else { [30, 28, 24] };
        }
        col
    });
    c
}

/// Demonic flesh-wire: veiny meat with embedded black cables and glowing nodes.
pub fn flesh_wire_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let n = hash_noise(x / 2, y / 2, 41);
        let vein = ((x as f32 * 0.35 + (y as f32 * 0.21).sin() * 3.0).sin() * 0.5 + 0.5) > 0.88;
        let mut col = mix([96, 14, 22], [176, 52, 58], n);
        if vein {
            col = [220, 40, 50];
        }
        // Black cables running vertically with a wobble.
        let wob = ((y as f32 * 0.3).sin() * 2.0) as i32;
        let cx = (x as i32 + wob).rem_euclid(16);
        if cx == 0 || cx == 1 {
            col = [18, 12, 14];
        }
        if hash_noise(x / 4, y / 4, 42) > 0.94 {
            col = [255, 120, 40];
        }
        col
    });
    c
}

/// Molten lava / plasma: bright orange cells with dark cooled crust.
pub fn lava_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let fx = x as f32 / 64.0 * std::f32::consts::TAU;
        let fy = y as f32 / 64.0 * std::f32::consts::TAU;
        let w = ((fx * 2.0).sin() + (fy * 3.0 + fx).sin() + (fy * 2.0 - fx * 3.0).cos()) / 3.0;
        let n = hash_noise(x, y, 51) * 0.2;
        let v = (w * 0.5 + 0.5 + n).clamp(0.0, 1.0);
        if v > 0.62 {
            mix([255, 140, 20], [255, 240, 120], (v - 0.62) * 2.5)
        } else if v > 0.4 {
            mix([150, 20, 6], [255, 90, 10], (v - 0.4) * 4.5)
        } else {
            mix([30, 8, 6], [80, 14, 8], v * 2.5)
        }
    });
    c
}

/// Signal tower emissive panel: dark glass with glowing green signal bars and grid.
pub fn signal_panel_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let n = hash_noise(x, y, 61);
        let mut col = shade([10, 30, 28], 0.8 + n * 0.4);
        if x % 8 == 0 || y % 8 == 0 {
            col = [20, 70, 60];
        }
        col
    });
    // Five ascending bars.
    for i in 0..5u32 {
        let h = 10 + i * 9;
        let x0 = 6 + i * 11;
        c.rect(x0, 58 - h, 8, h, [60, 255, 170]);
        c.rect(x0, 58 - h, 8, 1, [200, 255, 230]);
    }
    c
}

/// Darker steel ceiling plates.
pub fn ceiling_texture() -> Canvas {
    let mut c = bunker_wall_texture();
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let p = c.get(x, y);
            c.set(x, y, shade(mix(p, [40, 30, 30], 0.3), 0.55));
        }
    }
    c
}

/// Neutral striated demonic hide / organic carapace texture (meant to be tinted
/// via `StandardMaterial::base_color` so each demon archetype keeps its signature hue).
pub fn demon_hide_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let fx = x as f32 / 64.0 * std::f32::consts::TAU;
        let fy = y as f32 / 64.0 * std::f32::consts::TAU;
        let striation = (fy * 5.0 + (fx * 2.0).sin() * 1.4).sin() * 0.5 + 0.5;
        let scale_pat = ((fx * 4.0).sin() * (fy * 4.0).cos()) * 0.5 + 0.5;
        let n = hash_noise(x / 2, y / 2, 71);
        let fine = hash_noise(x, y, 72);
        let v = (0.54 + striation * 0.22 + scale_pat * 0.14 + n * 0.14 + fine * 0.06).clamp(0.42, 1.0);
        // Dark organic crevices along sine ridges.
        let mut lum = (v * 245.0) as u8;
        if striation < 0.12 {
            lum = (lum as f32 * 0.62) as u8;
        }
        [lum, (lum as f32 * 0.94) as u8, (lum as f32 * 0.92) as u8]
    });
    c
}

/// Brushed & riveted industrial gunmetal / cyber-armor plate texture (neutral greyscale
/// for clean `base_color` tinting on guns, Relay Sniper, Jammer Fiend, and Boss armor).
pub fn gunmetal_plate_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        // Horizontal brushed steel grain.
        let brush = hash_noise(x / 4, y, 81) * 0.16 + hash_noise(x, y, 82) * 0.08;
        let mut lum = (196.0 + brush * 55.0).clamp(150.0, 250.0);
        // Crisp machined panel seam + specular bevel lip.
        if x % 32 == 0 || y % 32 == 0 {
            lum = 95.0;
        } else if x % 32 == 1 || y % 32 == 1 {
            lum = 248.0;
        }
        let v = lum as u8;
        [v, v, (v as f32 * 1.02).min(255.0) as u8]
    });
    // Subtle corner rivets.
    for (rx, ry) in [(4, 4), (28, 4), (4, 28), (28, 28), (36, 4), (60, 4), (36, 28), (60, 28), (4, 36), (28, 36), (36, 36), (60, 36), (4, 60), (28, 60), (36, 60), (60, 60)] {
        c.set(rx, ry, [245, 246, 250]);
        c.set(rx + 1, ry + 1, [92, 94, 98]);
    }
    c
}

/// Rich dark walnut / tactical rifle wood grain texture for the Mars Combat Pump Shotgun.
pub fn wood_grain_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let fx = x as f32 / 64.0 * std::f32::consts::TAU;
        let fy = y as f32 / 64.0 * std::f32::consts::TAU;
        let ring = (fy * 6.0 + (fx * 2.0).sin() * 1.8 + hash_noise(x / 3, y / 2, 91) * 0.7).sin() * 0.5 + 0.5;
        let grain = hash_noise(x / 4, y, 92);
        let t = (ring * 0.7 + grain * 0.3).clamp(0.0, 1.0);
        mix([68, 30, 14], [148, 76, 36], t)
    });
    c
}

/// Crisp industrial diagonal black-and-amber hazard stripe texture for Signal-Mortar & cyber-armor.
pub fn hazard_stripe_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let stripe = ((x + y) / 8) % 2 == 0;
        let n = hash_noise(x, y, 101);
        let base = if stripe { [238, 152, 18] } else { [28, 26, 28] };
        let mut col = shade(base, 0.85 + n * 0.22);
        if y == 0 || y == 63 {
            col = [72, 70, 74];
        }
        col
    });
    c
}

/// Angular obsidian-tech chitin texture with subtle engraved circuit channels
/// (neutral-bright for clean `base_color` tinting on Phase Stalker / Carrier Daemon / Pylons).
pub fn obsidian_tech_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let n = hash_noise(x / 2, y / 2, 111);
        let diag = ((x + y) % 16 == 0) || ((x + 64 - y) % 32 == 0);
        let mut lum = 188.0 + n * 38.0;
        if diag {
            lum = 112.0;
        } else if (x + y) % 16 == 1 {
            lum = 242.0;
        }
        let v = lum.clamp(90.0, 255.0) as u8;
        [v, (v as f32 * 0.96) as u8, v]
    });
    c
}

/// Fluted molten-gold / engraved bronze filigree texture for Hell Baron & Carrier Daemon trim.
pub fn engraved_gold_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let n = hash_noise(x, y, 121);
        let ridge = ((x % 16) as i32 - 8).abs() as f32 / 8.0;
        let band = y % 32 < 3 || y % 32 > 29;
        let mut col = mix([175, 118, 24], [252, 206, 78], (ridge * 0.75 + n * 0.25).clamp(0.0, 1.0));
        if band {
            col = shade(col, 0.65);
        }
        col
    });
    c
}

// ---------------------------------------------------------------------------
// Projectile textures (Milestone 34)
// ---------------------------------------------------------------------------

/// Piecewise-linear colour ramp through `stops` for `t` in `[0, 1]`.
fn ramp(stops: &[[u8; 3]], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0) * (stops.len() - 1) as f32;
    let i = (t.floor() as usize).min(stops.len() - 2);
    mix(stops[i], stops[i + 1], t - i as f32)
}

/// Tileable Worley (cellular) noise on a `cell`-pixel grid wrapping at
/// [`TEX_SIZE`]: `(f1, f2, cell id)` with distances in pixels.
fn worley(x: u32, y: u32, cell: u32, salt: u32) -> (f32, f32, u32) {
    let n = (TEX_SIZE / cell) as i32;
    let (cx, cy) = ((x / cell) as i32, (y / cell) as i32);
    let (mut f1, mut f2, mut id) = (f32::MAX, f32::MAX, 0);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (gx, gy) = (cx + dx, cy + dy);
            let (wx, wy) = (gx.rem_euclid(n) as u32, gy.rem_euclid(n) as u32);
            let px = gx as f32 * cell as f32 + hash_noise(wx, wy, salt) * cell as f32;
            let py = gy as f32 * cell as f32 + hash_noise(wx, wy, salt + 1) * cell as f32;
            let d = ((px - x as f32 - 0.5).powi(2) + (py - y as f32 - 0.5).powi(2)).sqrt();
            if d < f1 {
                f2 = f1;
                f1 = d;
                id = wy * n as u32 + wx;
            } else if d < f2 {
                f2 = d;
            }
        }
    }
    (f1, f2, id)
}

/// Braided arc-cyan / white-hot plasma helix with crackling electric veins
/// (Plasma Repeater bolts; `U` wraps the bolt, `V` runs along its flight).
pub fn plasma_bolt_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let (u, v) = (x as f32 / 64.0, y as f32 / 64.0);
        let n = hash_noise(x, y, 131);
        let a = ((u + v * 2.0) * TAU).sin();
        let b = ((u - v * 2.0 + 0.5) * TAU).sin();
        let strand = a.max(b);
        if strand > 0.86 {
            mix([200, 250, 255], [255, 255, 255], n)
        } else if strand > 0.62 {
            mix([90, 225, 255], [170, 245, 255], n)
        } else if hash_noise(x / 2, y / 3, 132) > 0.9 || (x * 3 + y * 5) % 32 == 0 {
            [130, 240, 255]
        } else {
            mix([8, 54, 96], [36, 150, 205], (strand * 0.5 + 0.5) * 0.75 + n * 0.25)
        }
    });
    c
}

/// First row of the red / amber warhead band of [`rocket_body_texture`]
/// (rows run tail -> nose along the casing cylinder's `V`).
pub const ROCKET_WARHEAD_ROW: u32 = 48;

/// Signal-Mortar rocket casing, tail (row 0) to nose (row 63): scorched
/// nozzle collar, black-and-amber hazard band, riveted brushed steel with
/// panel seams and a stencil block, then the red / amber chevron warhead band
/// from [`ROCKET_WARHEAD_ROW`] (also sampled alone by the glowing warhead).
pub fn rocket_body_texture() -> Canvas {
    const SEAM: [u8; 3] = [26, 26, 30];
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let n = hash_noise(x, y, 142);
        match y {
            // Heat-blued nozzle collar.
            0..=2 => shade([58, 60, 74], 0.8 + n * 0.4),
            3 | 14 | 46 => SEAM,
            // Hazard band: 8 px diagonals, four full periods around the casing.
            4..=13 => shade(if ((x + y) / 8) % 2 == 0 { [246, 166, 18] } else { [20, 18, 20] }, 0.86 + n * 0.2),
            15 | 47 => [208, 212, 220],
            16..=45 => {
                let brush = hash_noise(x, y / 16, 141);
                let (px, ry) = (x % 32, y - 16);
                if px == 0 {
                    SEAM
                } else if px == 1 {
                    [198, 202, 210]
                } else if x % 8 == 4 && (ry == 2 || ry == 27) {
                    [236, 238, 242]
                } else if x % 8 == 4 && (ry == 3 || ry == 28) {
                    [44, 44, 50]
                } else if (9..=15).contains(&ry) && (38..58).contains(&x) && x % 4 != 1 && hash_noise(x / 2, ry / 2, 143) > 0.3 {
                    // Stencilled lot number.
                    [30, 28, 28]
                } else if (9..=14).contains(&ry) && (8..24).contains(&x) && (x - 8) % 4 < 2 && ry + (x - 8) / 4 >= 13 {
                    // Signal-bars pictogram.
                    [226, 60, 30]
                } else {
                    shade([146, 150, 158], 0.72 + brush * 0.26 + n * 0.08)
                }
            }
            // Warhead: red field, amber chevrons pointing at the nose, hot tip.
            _ => {
                let dx = (x % 16).abs_diff(8);
                if y >= 61 {
                    mix([255, 196, 70], [255, 240, 180], (y - 61) as f32 / 2.0)
                } else if y == 48 || y == 60 {
                    SEAM
                } else if (y + 16 - dx) % 6 < 2 {
                    shade([255, 178, 30], 0.9 + n * 0.14)
                } else {
                    shade([198, 34, 20], 0.84 + n * 0.22)
                }
            }
        }
    });
    c
}

/// Jagged retro exhaust streaks: white-gold core -> orange -> deep ember
/// along `V` (rocket thruster plume, drawn with `AlphaMode::Add`).
pub fn rocket_flame_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let v = y as f32 / 63.0;
        let jag = hash_noise(x / 2, 0, 151);
        let flick = hash_noise(x / 2, y / 4, 152);
        let heat = 1.0 - v * (0.75 + jag * 0.5) + (flick - 0.5) * 0.3;
        if heat < 0.12 {
            [42, 8, 2]
        } else {
            ramp(&[[110, 14, 4], [232, 70, 10], [255, 150, 24], [255, 222, 110], [255, 250, 228]], heat)
        }
    });
    c
}

/// Incandescent streaked tracer ribbon: white-gold core streaks fading to
/// glowing amber-orange along `V` (shotgun pellet tracers).
pub fn shotgun_tracer_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let streak = hash_noise(x / 2, 0, 161);
        let seg = hash_noise(x / 2, y / 6, 162);
        let n = hash_noise(x, y, 163);
        let t = streak * 0.55 + seg * 0.35 + n * 0.1;
        ramp(&[[150, 46, 8], [222, 104, 18], [255, 190, 70], [255, 244, 206]], t)
    });
    c
}

/// Blazing gold / white overdrive weave with radiant diamond & chevron bursts
/// (parried bolts).
pub fn parry_bolt_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let n = hash_noise(x, y, 171);
        let dx = (x % 16) as i32 - 8;
        let dy = (y % 16) as i32 - 8;
        let d = dx.abs() + dy.abs();
        let chevron = (y + dx.unsigned_abs()) % 16 < 3;
        if d == 7 || d == 8 || d <= 1 {
            [255, 255, 236]
        } else if chevron {
            mix([255, 214, 90], [255, 236, 150], n)
        } else {
            let weave = (x / 4 + y / 4) % 2 == 0;
            shade(if weave { [226, 150, 28] } else { [178, 96, 14] }, 0.85 + n * 0.25)
        }
    });
    c
}

/// Swirling hellfire: glowing yellow-orange fire cells split by dark volcanic
/// slag fissures, with floating slag crusts (Imp / Baron / Carrier fireballs).
pub fn hellfire_orb_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let (f1, f2, id) = worley(x, y, 8, 181);
        let n = hash_noise(x, y, 183);
        if f2 - f1 < 1.3 {
            return shade([46, 16, 8], 0.8 + n * 0.4);
        }
        if hash_noise(id, 0, 184) > 0.88 {
            // Floating slag crust with ember speckles.
            return if n > 0.86 { [255, 120, 20] } else { shade([62, 26, 12], 0.8 + n * 0.3) };
        }
        let heat = 1.0 - (f1 / 7.0).clamp(0.0, 1.0) * 0.85 + (n - 0.5) * 0.15;
        ramp(&[[150, 22, 4], [236, 86, 10], [255, 168, 30], [255, 236, 130]], heat)
    });
    c
}

/// Crackling cyan / violet bio-plasma cells with bright electric arcs and
/// glowing nodes (Cacodemon twin orbs, boss EMP orbs).
pub fn bio_plasma_orb_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let (f1, f2, _) = worley(x, y, 16, 191);
        let n = hash_noise(x, y, 193);
        if f1 < 1.6 {
            [244, 255, 255]
        } else if f2 - f1 < 1.2 {
            mix([150, 248, 255], [230, 255, 255], n)
        } else {
            let t = (f1 / 10.0).clamp(0.0, 1.0);
            let col = ramp(&[[60, 210, 255], [70, 110, 220], [96, 26, 150], [44, 8, 82]], t);
            shade(col, 0.88 + n * 0.22)
        }
    });
    c
}

/// Bubbling toxic acid-green / dark-emerald cellular core (`BurstColor::Green`).
pub fn acid_orb_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let (f1, f2, id) = worley(x, y, 8, 201);
        let n = hash_noise(x, y, 203);
        let r = 2.0 + hash_noise(id, 1, 204) * 2.5;
        if f2 - f1 < 1.0 {
            [6, 34, 16]
        } else if (f1 - r).abs() < 0.7 {
            [200, 255, 120]
        } else if f1 < r {
            mix([120, 240, 50], [170, 255, 90], n)
        } else {
            mix([12, 70, 34], [40, 140, 40], (1.0 - f1 / 8.0) * 0.6 + n * 0.4)
        }
    });
    c
}

/// High-voltage gold-white warning chevrons with a crackling electric arc
/// (Relay Sniper rail lances; `V` runs along the flight axis).
pub fn sniper_rail_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let v = y as f32 / 64.0;
        let n = hash_noise(x, y, 211);
        let arc_x = 32.0 + 9.0 * (v * TAU * 3.0).sin() + 4.0 * (v * TAU * 7.0).sin() + (hash_noise(0, y / 2, 212) - 0.5) * 3.0;
        let dx = ((x % 16) as i32 - 8).unsigned_abs();
        if (x as f32 - arc_x).abs() < 1.3 {
            [255, 255, 255]
        } else if y % 32 < 2 {
            [70, 44, 10]
        } else if (y + dx) % 16 < 4 {
            mix([255, 240, 170], [255, 252, 228], n)
        } else {
            shade([214, 150, 30], 0.8 + n * 0.3)
        }
    });
    c
}

/// Jagged high-contrast energy band (near-neutral so per-archetype
/// `base_color` tints it): bright core band with ragged ember edges.
pub fn energy_ring_texture() -> Canvas {
    let mut c = Canvas::new(TEX_SIZE);
    c.fill_with(|x, y| {
        let n = hash_noise(x, y, 221);
        let half = 6.0 + hash_noise(x / 2, 0, 222) * 14.0;
        let d = (y as f32 - 31.5).abs();
        if d < half * 0.35 {
            [255, 255, 250]
        } else if d < half {
            shade([224, 218, 206], 0.7 + n * 0.3)
        } else if n > 0.93 {
            [200, 196, 186]
        } else {
            [24, 22, 22]
        }
    });
    c
}

/// A named procedural texture builder.
pub type TextureBuilder = (&'static str, fn() -> Canvas);

/// Every projectile texture builder by name (tests, tools).
pub const PROJECTILE_TEXTURES: [TextureBuilder; 10] = [
    ("plasma_bolt", plasma_bolt_texture),
    ("rocket_body", rocket_body_texture),
    ("rocket_flame", rocket_flame_texture),
    ("shotgun_tracer", shotgun_tracer_texture),
    ("parry_bolt", parry_bolt_texture),
    ("hellfire_orb", hellfire_orb_texture),
    ("bio_plasma_orb", bio_plasma_orb_texture),
    ("acid_orb", acid_orb_texture),
    ("sniper_rail", sniper_rail_texture),
    ("energy_ring", energy_ring_texture),
];

/// Shared 64x64 nearest-neighbour projectile textures, built once at
/// `PreStartup` (before `FxAssets` / weapon projectile assets consume them).
#[derive(Resource, Clone)]
pub struct ProjectileTextures {
    pub plasma_bolt: Handle<Image>,
    pub rocket_body: Handle<Image>,
    pub rocket_flame: Handle<Image>,
    pub shotgun_tracer: Handle<Image>,
    pub parry_bolt: Handle<Image>,
    pub hellfire_orb: Handle<Image>,
    pub bio_plasma_orb: Handle<Image>,
    pub acid_orb: Handle<Image>,
    pub sniper_rail: Handle<Image>,
    pub energy_ring: Handle<Image>,
}

impl ProjectileTextures {
    pub fn build(images: &mut Assets<Image>) -> Self {
        let [plasma_bolt, rocket_body, rocket_flame, shotgun_tracer, parry_bolt, hellfire_orb, bio_plasma_orb, acid_orb, sniper_rail, energy_ring] =
            PROJECTILE_TEXTURES.map(|(_, make)| images.add(make().into_image()));
        ProjectileTextures { plasma_bolt, rocket_body, rocket_flame, shotgun_tracer, parry_bolt, hellfire_orb, bio_plasma_orb, acid_orb, sniper_rail, energy_ring }
    }
}

/// `PreStartup`: build [`ProjectileTextures`] (consumers order `.after` this).
pub fn init_projectile_textures(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    commands.insert_resource(ProjectileTextures::build(&mut images));
}

/// Multiply every pixel by an sRGB tint.
pub fn tint_canvas(mut c: Canvas, tint: [f32; 3]) -> Canvas {
    for y in 0..c.size {
        for x in 0..c.size {
            let p = c.get(x, y);
            c.set(x, y, [0, 1, 2].map(|i| (p[i] as f32 * tint[i]).clamp(0.0, 255.0) as u8));
        }
    }
    c
}

/// Themed bunker wall: tinted steel with the theme's trim stripe band and
/// (Obsidian Core) glowing circuitry traces.
pub fn themed_wall_texture(spec: &FloorThemeSpec) -> Canvas {
    let mut c = tint_canvas(bunker_wall_texture(), spec.wall_tint);
    let dark = shade(spec.trim, 0.12);
    for y in 44..52 {
        for x in 0..TEX_SIZE {
            let stripe = ((x + y) / 4) % 2 == 0;
            let base = if stripe { spec.trim } else { dark };
            c.set(x, y, shade(base, 0.85 + hash_noise(x, y, 3) * 0.2));
        }
    }
    if spec.wall_tint[0] < 0.5 {
        // Circuitry trim: thin glowing traces with nodes.
        for x in 8..56 {
            c.set(x, 18, shade(spec.trim, 0.9));
        }
        for y in 8..18 {
            c.set(8, y, shade(spec.trim, 0.9));
            c.set(55, y + 4, shade(spec.trim, 0.9));
        }
        c.rect(7, 7, 3, 3, [255, 200, 230]);
        c.rect(54, 21, 3, 3, [180, 160, 255]);
    }
    c
}

/// Themed catwalk: tinted tread plate with the theme's trim edge.
pub fn themed_catwalk_texture(spec: &FloorThemeSpec) -> Canvas {
    let mut c = tint_canvas(catwalk_texture(), spec.floor_tint);
    let dark = shade(spec.trim, 0.12);
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            if !(3..=60).contains(&x) || !(3..=60).contains(&y) {
                c.set(x, y, if ((x + y) / 3) % 2 == 0 { spec.trim } else { dark });
            }
        }
    }
    c
}

/// Themed hazard pit: the lava pattern re-ramped through the theme gradient.
pub fn themed_pit_texture(spec: &FloorThemeSpec) -> Canvas {
    let base = lava_texture();
    let mut c = Canvas::new(TEX_SIZE);
    let [lo, mid, hi] = spec.pit_ramp;
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let p = base.get(x, y);
            let l = (p[0] as f32 * 0.5 + p[1] as f32 * 0.4 + p[2] as f32 * 0.1) / 255.0;
            let col = if l < 0.45 { mix(lo, mid, l / 0.45) } else { mix(mid, hi, (l - 0.45) / 0.55) };
            c.set(x, y, col);
        }
    }
    c
}

/// Darkened themed ceiling plates.
pub fn themed_ceiling_texture(spec: &FloorThemeSpec) -> Canvas {
    let mut c = themed_wall_texture(spec);
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let p = c.get(x, y);
            c.set(x, y, shade(mix(p, [40, 30, 30], 0.3), 0.55));
        }
    }
    c
}

fn linear_scaled(c: Color, k: f32) -> LinearRgba {
    let l = c.to_linear();
    LinearRgba::rgb(l.red * k, l.green * k, l.blue * k)
}

fn build_theme_materials(theme: FloorTheme, surfaces: &crate::station::Surfaces, images: &mut Assets<Image>, materials: &mut Assets<StandardMaterial>) -> ThemeMaterials {
    let spec = theme.spec();
    let tex_wall = surfaces.bulkhead.clone();
    let tex_floor = surfaces.deck.clone();
    let mut regolith = textured(surfaces.basalt.clone(), 0.95, 0.0);
    let [r, g, b] = spec.regolith_tint;
    regolith.base_color = Color::srgb(r, g, b);
    let tex_catwalk = images.add(themed_catwalk_texture(&spec).into_image());
    let tex_pit = images.add(themed_pit_texture(&spec).into_image());
    let tex_ceiling = images.add(themed_ceiling_texture(&spec).into_image());

    // Wall blocks are unit-height cuboids scaled on Y; tile the texture so a
    // 4m-wide face shows one panel per 4m of height from the 2x2 sheet.
    let wall_block_h = crate::level::CEILING_HEIGHT - crate::level::SLAB_BOTTOM;
    let tall_block_h = crate::level::ATRIUM_WALL_HEIGHT - crate::level::SLAB_BOTTOM;
    // Darker themes get a touch more metal sheen so silhouettes still read.
    let (rough, metal) = if spec.wall_tint[0] < 0.5 { (0.45, 0.7) } else { (0.75, 0.35) };
    let mut wall = textured(tex_wall.clone(), rough, metal);
    wall.uv_transform = Affine2::from_scale(Vec2::new(0.5, 0.5 * wall_block_h / CELL_SIZE));
    let mut wall_tall = textured(tex_wall, rough, metal);
    wall_tall.uv_transform = Affine2::from_scale(Vec2::new(0.5, 0.5 * tall_block_h / CELL_SIZE));
    let tint = |rgb: [f32; 3]| {
        let [r, g, b] = rgb.map(|c| 0.36 + 0.64 * c);
        Color::srgb(r, g, b)
    };
    wall.base_color = tint(spec.wall_tint);
    wall_tall.base_color = wall.base_color;
    let mut deck = textured(tex_floor, 0.54, 0.26);
    deck.base_color = tint(spec.floor_tint);
    let [er, eg, eb] = spec.pit_emissive;
    let lava = StandardMaterial {
        base_color_texture: Some(tex_pit.clone()),
        emissive_texture: Some(tex_pit),
        emissive: LinearRgba::rgb(er, eg, eb),
        perceptual_roughness: 0.9,
        ..default()
    };
    let lamp = StandardMaterial {
        base_color: spec.lamp_warm,
        emissive: linear_scaled(spec.lamp_warm, 12.0),
        unlit: true,
        ..default()
    };
    let lava_emissive_base = lava.emissive;
    let [tr, tg, tb] = spec.trim;
    let accent_color = Color::srgb_u8(tr, tg, tb);
    let accent_emissive_base = linear_scaled(accent_color, 5.0);
    let accent = StandardMaterial {
        base_color: accent_color,
        emissive: accent_emissive_base,
        perceptual_roughness: 0.35,
        ..default()
    };
    let trim = StandardMaterial {
        base_color: spec.gunmetal,
        metallic: 0.82,
        perceptual_roughness: 0.42,
        reflectance: 0.45,
        ..default()
    };
    ThemeMaterials {
        theme,
        wall: materials.add(wall),
        wall_tall: materials.add(wall_tall),
        floor: materials.add(deck),
        regolith: materials.add(regolith),
        catwalk: materials.add(textured(tex_catwalk, 0.6, 0.6)),
        ceiling: materials.add(textured(tex_ceiling, 0.9, 0.2)),
        lava: materials.add(lava),
        lamp: materials.add(lamp),
        trim: materials.add(trim),
        accent_emissive: materials.add(accent),
        lava_emissive_base,
        accent_emissive_base,
    }
}

// ---------------------------------------------------------------------------
// Prop models (barrels, jump pads)
// ---------------------------------------------------------------------------

/// Volatile server-coolant drum: red hazard-striped canister, glowing molten
/// core band and top vents. Base at y = 0, ~1.25 m tall, ~0.5 m radius.
fn bake_barrel_model(materials: &mut Assets<StandardMaterial>, meshes: &mut Assets<Mesh>) -> Vec<(Handle<Mesh>, Handle<StandardMaterial>)> {
    let shell = materials.add(StandardMaterial { base_color: Color::srgb(0.62, 0.08, 0.05), metallic: 0.55, perceptual_roughness: 0.45, ..default() });
    let stripe = materials.add(StandardMaterial {
        base_color: Color::srgb(0.95, 0.72, 0.08),
        emissive: LinearRgba::rgb(0.35, 0.22, 0.0),
        metallic: 0.3,
        perceptual_roughness: 0.5,
        ..default()
    });
    let steel = materials.add(StandardMaterial { base_color: Color::srgb(0.18, 0.18, 0.2), metallic: 0.85, perceptual_roughness: 0.35, ..default() });
    let core = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.6, 0.15),
        emissive: LinearRgba::rgb(14.0, 5.0, 0.6),
        unlit: true,
        ..default()
    });
    let cyl = Mesh::from(Cylinder::new(1.0, 1.0));
    let cube = Mesh::from(Cuboid::new(1.0, 1.0, 1.0));
    let mut b = crate::mesh_batch::MaterialBatches::new();
    let t = |y: f32, r: f32, h: f32| Transform::from_xyz(0.0, y, 0.0).with_scale(Vec3::new(r, h, r));
    // Canister body + rolled rims (skip hidden buried caps).
    b.batch(&shell).append_filtered(&cyl, &t(0.6, 0.48, 1.1), |n| n.y.abs() < 0.5);
    b.batch(&steel).append_filtered(&cyl, &t(0.06, 0.515, 0.08), |n| n.y > -0.5);
    b.add(&cyl, &steel, t(1.14, 0.515, 0.08));
    // Hazard stripe bands (alternating segments) above and below the core.
    for (k, y) in [0.28f32, 0.92].into_iter().enumerate() {
        for seg in 0..8 {
            let a = seg as f32 * std::f32::consts::TAU / 8.0 + k as f32 * 0.4;
            let mat = if seg % 2 == 0 { &stripe } else { &steel };
            let inward = Vec3::new(-a.cos(), 0.0, -a.sin());
            b.batch(mat).append_filtered(
                &cube,
                &Transform::from_xyz(a.cos() * 0.49, y, a.sin() * 0.49)
                    .with_rotation(Quat::from_rotation_y(-a))
                    .with_scale(Vec3::new(0.06, 0.14, 0.39)),
                |n| n.dot(inward) < 0.5,
            );
        }
    }
    // Molten coolant core band (caps are buried inside the barrel shell).
    b.batch(&core).append_filtered(&cyl, &t(0.6, 0.5, 0.16), |n| n.y.abs() < 0.5);
    // Top cap + vents + valve (bottom faces rest flush on top of barrel).
    b.batch(&steel).append_filtered(&cyl, &t(1.2, 0.42, 0.06), |n| n.y > -0.5);
    for k in 0..3 {
        b.batch(&steel).append_filtered(
            &cube,
            &Transform::from_xyz(-0.18 + k as f32 * 0.18, 1.25, 0.12).with_scale(Vec3::new(0.08, 0.05, 0.22)),
            |n| n.y > -0.5,
        );
    }
    b.batch(&core).append_filtered(&cyl, &t(1.27, 0.07, 0.06), |n| n.y > -0.5);
    b.finish(meshes)
}

/// Jump pad base: beveled circular plate with a steel rim and vents.
fn bake_pad_base(materials: &mut Assets<StandardMaterial>, meshes: &mut Assets<Mesh>) -> Vec<(Handle<Mesh>, Handle<StandardMaterial>)> {
    let plate = materials.add(StandardMaterial { base_color: Color::srgb(0.16, 0.17, 0.19), metallic: 0.8, perceptual_roughness: 0.4, ..default() });
    let trim = materials.add(StandardMaterial { base_color: Color::srgb(0.85, 0.65, 0.1), metallic: 0.5, perceptual_roughness: 0.5, ..default() });
    let bevel = Mesh::from(ConicalFrustum { radius_top: 1.05, radius_bottom: 1.3, height: 0.16 });
    let cyl = Mesh::from(Cylinder::new(1.0, 1.0));
    let cube = Mesh::from(Cuboid::new(1.0, 1.0, 1.0));
    let mut b = crate::mesh_batch::MaterialBatches::new();
    b.add(&bevel, &plate, Transform::from_xyz(0.0, 0.08, 0.0));
    b.add(&cyl, &plate, Transform::from_xyz(0.0, 0.17, 0.0).with_scale(Vec3::new(0.95, 0.04, 0.95)));
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::TAU / 8.0;
        b.add(
            &cube,
            &trim,
            Transform::from_xyz(a.cos() * 1.12, 0.17, a.sin() * 1.12).with_rotation(Quat::from_rotation_y(-a)).with_scale(Vec3::new(0.12, 0.03, 0.3)),
        );
    }
    b.finish(meshes)
}

/// Jump pad glow: emissive ring + core disc + chevron, one mesh.
fn bake_pad_glow() -> Mesh {
    let mut m = crate::mesh_batch::MeshBatch::new();
    m.append(&Mesh::from(Torus::new(0.72, 0.86)), &Transform::from_xyz(0.0, 0.2, 0.0));
    m.append(&Mesh::from(Cylinder::new(0.42, 0.03)), &Transform::from_xyz(0.0, 0.2, 0.0));
    m.build().expect("pad glow mesh")
}

// ---------------------------------------------------------------------------
// Startup
// ---------------------------------------------------------------------------

fn textured(img: Handle<Image>, roughness: f32, metallic: f32) -> StandardMaterial {
    StandardMaterial {
        base_color_texture: Some(img),
        perceptual_roughness: roughness,
        metallic,
        reflectance: 0.3,
        ..default()
    }
}

pub fn create_game_assets(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let tex_wall = images.add(bunker_wall_texture().into_image());
    let tex_jammer = images.add(flesh_wire_texture().into_image());
    let tex_tower = images.add(signal_panel_texture().into_image());

    let surfaces = crate::station::Surfaces::new(&mut images);
    let themes = FloorTheme::ALL.map(|t| build_theme_materials(t, &surfaces, &mut images, &mut materials));
    let rust = themes[0].clone();

    let jammer_core = StandardMaterial {
        base_color_texture: Some(tex_jammer.clone()),
        emissive_texture: Some(tex_jammer.clone()),
        emissive: LinearRgba::rgb(8.0, 0.8, 1.0),
        ..default()
    };
    let tower_panel = StandardMaterial {
        base_color_texture: Some(tex_tower.clone()),
        emissive_texture: Some(tex_tower.clone()),
        emissive: LinearRgba::rgb(3.0, 8.0, 6.0),
        ..default()
    };
    let beacon = StandardMaterial {
        base_color: Color::srgb(0.6, 1.0, 0.85),
        emissive: LinearRgba::rgb(10.0, 40.0, 30.0),
        unlit: true,
        ..default()
    };
    let pad_powered = StandardMaterial {
        base_color: Color::srgb(0.4, 1.0, 0.85),
        emissive: LinearRgba::rgb(2.0, 14.0, 10.0),
        unlit: true,
        ..default()
    };
    let pad_dormant = StandardMaterial {
        base_color: Color::srgb(0.45, 0.1, 0.06),
        emissive: LinearRgba::rgb(1.4, 0.3, 0.08),
        unlit: true,
        ..default()
    };

    let barrel_model = bake_barrel_model(&mut materials, &mut meshes);
    let pad_base_model = bake_pad_base(&mut materials, &mut meshes);
    let assets = GameAssets {
        badge: materials.add(crate::station::sign_material(&mut images)),
        strip: materials.add(StandardMaterial {
            base_color: Color::srgb(0.64, 0.94, 1.0),
            emissive: LinearRgba::rgb(1.6, 4.0, 5.2),
            ..default()
        }),
        wall: rust.wall,
        wall_tall: rust.wall_tall,
        floor: rust.floor,
        regolith: rust.regolith,
        catwalk: rust.catwalk,
        ceiling: rust.ceiling,
        lava: rust.lava,
        jammer: materials.add(textured(tex_jammer.clone(), 0.5, 0.0)),
        jammer_core: materials.add(jammer_core),
        tower_panel: materials.add(tower_panel),
        beacon: materials.add(beacon),
        lamp: rust.lamp,
        tex_wall,
        tex_jammer,
        tex_tower,
        beacon_mesh: meshes.add(Sphere::new(0.55)),
        jammer_shell: meshes.add(crate::relay::infection()),
        jammer_core_mesh: meshes.add(crate::sculpt::ridged_sphere(Vec3::splat(0.62), 14, 24, 0.075, 7.0, false)),
        sphere_small: meshes.add(Sphere::new(0.2)),
        cube_small: meshes.add(Cuboid::new(0.3, 0.3, 0.3)),
        themes,
        barrel_model,
        pad_base_model,
        pad_glow_mesh: meshes.add(bake_pad_glow()),
        pad_powered: materials.add(pad_powered),
        pad_dormant: materials.add(pad_dormant),
    };
    commands.insert_resource(assets);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textures_are_64x64_opaque_and_deterministic() {
        for make in [bunker_wall_texture, grated_floor_texture, regolith_texture, catwalk_texture, flesh_wire_texture, lava_texture, signal_panel_texture, ceiling_texture] {
            let a = make();
            let b = make();
            assert_eq!(a.data.len(), 64 * 64 * 4);
            assert_eq!(a.data, b.data);
            assert!(a.data.chunks(4).all(|p| p[3] == 255));
        }
    }

    #[test]
    fn projectile_textures_are_64x64_deterministic_varied_and_distinct() {
        let built: Vec<(&str, Canvas)> = PROJECTILE_TEXTURES.iter().map(|(n, make)| (*n, make())).collect();
        for (name, a) in &built {
            assert_eq!(a.size, 64, "{name}");
            assert_eq!(a.data.len(), 64 * 64 * 4, "{name}");
            assert_eq!(a.data, PROJECTILE_TEXTURES.iter().find(|(n, _)| n == name).unwrap().1().data, "{name} deterministic");
            assert!(a.data.chunks(4).all(|p| p[3] == 255), "{name} opaque");
            let colors: std::collections::HashSet<[u8; 3]> = a.data.chunks(4).map(|p| [p[0], p[1], p[2]]).collect();
            assert!(colors.len() >= 24, "{name} has only {} colours", colors.len());
            let lum: Vec<f32> = a.data.chunks(4).map(|p| p[0] as f32 * 0.3 + p[1] as f32 * 0.59 + p[2] as f32 * 0.11).collect();
            let mean = lum.iter().sum::<f32>() / lum.len() as f32;
            let sd = (lum.iter().map(|l| (l - mean).powi(2)).sum::<f32>() / lum.len() as f32).sqrt();
            assert!(sd > 18.0, "{name} luminance stddev {sd} too flat");
        }
        for (i, (na, a)) in built.iter().enumerate() {
            for (nb, b) in built.iter().skip(i + 1) {
                assert_ne!(a.data, b.data, "{na} vs {nb}");
            }
        }
    }

    #[test]
    fn projectile_textures_resource_holds_ten_unique_nearest_images() {
        let mut images = Assets::<Image>::default();
        let t = ProjectileTextures::build(&mut images);
        let all = [&t.plasma_bolt, &t.rocket_body, &t.rocket_flame, &t.shotgun_tracer, &t.parry_bolt, &t.hellfire_orb, &t.bio_plasma_orb, &t.acid_orb, &t.sniper_rail, &t.energy_ring];
        let ids: std::collections::HashSet<_> = all.iter().map(|h| h.id()).collect();
        assert_eq!(ids.len(), 10);
        for h in all {
            let img = images.get(h).unwrap();
            assert_eq!((img.width(), img.height()), (64, 64));
            let ImageSampler::Descriptor(d) = &img.sampler else { panic!("explicit sampler") };
            assert_eq!(d.mag_filter, bevy::image::ImageFilterMode::Nearest);
        }
    }

    #[test]
    fn five_floor_themes_are_distinct_and_endless_floors_wrap() {
        let names: Vec<&str> = FloorTheme::ALL.iter().map(|t| t.name()).collect();
        assert_eq!(names, ["RUST BUNKER", "TOXIC COOLANT", "CRYO RELAY", "MAGMA FOUNDRY", "OBSIDIAN CORE"]);
        for (i, a) in FloorTheme::ALL.iter().enumerate() {
            assert_eq!(a.index(), i);
            assert_eq!(FloorTheme::for_floor(i as u32 + 1), *a);
            assert_eq!(FloorTheme::for_floor(i as u32 + 6), *a, "floor {} wraps", i + 6);
            for b in FloorTheme::ALL.iter().skip(i + 1) {
                let (sa, sb) = (a.spec(), b.spec());
                assert_ne!(sa.sky_color, sb.sky_color);
                assert_ne!(sa.fog_color, sb.fog_color);
                assert_ne!(sa.lamp_warm, sb.lamp_warm);
                assert_ne!(sa.hazard_light_color, sb.hazard_light_color);
                assert_ne!(sa.pit_ramp, sb.pit_ramp);
                assert_ne!(themed_wall_texture(&sa).data, themed_wall_texture(&sb).data);
                assert_ne!(themed_pit_texture(&sa).data, themed_pit_texture(&sb).data);
            }
        }
        assert_eq!(FloorTheme::for_floor(0), FloorTheme::RustBunker);
        assert_eq!(FloorTheme::RustBunker.sky_color(), Color::srgb(0.32, 0.04, 0.03));
    }

    #[test]
    fn every_theme_has_distinct_trim_and_accent_materials() {
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let surfaces = crate::station::Surfaces::new(&mut images);
        let themes = FloorTheme::ALL.map(|t| build_theme_materials(t, &surfaces, &mut images, &mut materials));
        let mut ids = std::collections::HashSet::new();
        for (i, a) in themes.iter().enumerate() {
            assert!(ids.insert(a.trim.id()) && ids.insert(a.accent_emissive.id()), "unique handles");
            let trim = materials.get(&a.trim).unwrap();
            let accent = materials.get(&a.accent_emissive).unwrap();
            let lava = materials.get(&a.lava).unwrap();
            assert_eq!(lava.emissive, a.lava_emissive_base);
            assert_eq!(accent.emissive, a.accent_emissive_base);
            assert_ne!(accent.emissive, LinearRgba::BLACK, "accent glows (Solari emitter)");
            assert!(!accent.unlit, "accent stays lit so Solari treats it as an emissive surface");
            assert_eq!(trim.emissive, LinearRgba::BLACK);
            assert!(trim.metallic > 0.5);
            let g = trim.base_color.to_srgba();
            assert!(g.red.max(g.green).max(g.blue) < 0.3, "{:?} trim is dark gunmetal", a.theme);
            for b in themes.iter().skip(i + 1) {
                assert_ne!(trim.base_color, materials.get(&b.trim).unwrap().base_color, "{:?} vs {:?} trim", a.theme, b.theme);
                assert_ne!(accent.emissive, materials.get(&b.accent_emissive).unwrap().emissive, "{:?} vs {:?} accent", a.theme, b.theme);
            }
        }
    }

    #[test]
    fn themed_textures_are_opaque_deterministic_and_fog_stays_dark() {
        for t in FloorTheme::ALL {
            let spec = t.spec();
            for make in [themed_wall_texture, themed_catwalk_texture, themed_pit_texture, themed_ceiling_texture] {
                let a = make(&spec);
                assert_eq!(a.data.len(), 64 * 64 * 4);
                assert_eq!(a.data, make(&spec).data);
                assert!(a.data.chunks(4).all(|p| p[3] == 255));
            }
            // Dark, moody fog/sky keep enemy silhouettes and projectiles readable.
            let fog = spec.fog_color.to_srgba();
            assert!(fog.red.max(fog.green).max(fog.blue) < 0.25, "{t:?} fog too bright");
            let sky = spec.sky_color.to_srgba();
            assert!(sky.red.max(sky.green).max(sky.blue) < 0.45, "{t:?} sky too bright");
        }
    }
}
