//! Starglade enemy texture loader (cross-platform raw RGBA8 + native dev A/B override).
//!
//! See `docs/starglade-enemy-texture-pipeline.md` for how textures are generated
//! via fal.ai Nano Banana 3, locked in OKLab, tiled seamlessly, and packed into
//! `assets/enemies/<slug>_{albedo,emissive}.rgba`.
//!
//! Why raw RGBA8 instead of runtime PNG decoding?
//! `Cargo.toml` enables `bevy/png` only on desktop (for dev screenshots) and
//! omits it on `wasm32` and `android`. Raw RGBA8 textures decode identically on
//! every target with zero extra dependencies and zero runtime filesystem I/O
//! once promoted via `include_bytes!`.
//!
//! Native A/B testing environment switches:
//! - `SEGNALE_ENEMY_TEX=procedural` — force original procedural textures from
//!   [`crate::assets_gen`] (for clean "before" screenshots).
//! - `SEGNALE_ENEMY_TEX=starglade` — use Starglade overrides (default whenever
//!   an enemy has a shipped override or `SEGNALE_ENEMY_TEX_DIR` is set).
//! - `SEGNALE_ENEMY_TEX_DIR=<dir>` — load `<slug>_albedo.rgba` (and optional
//!   `<slug>_emissive.rgba`) directly from `<dir>` at startup on native builds.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::enemies::EnemyKind;

/// Environment switch selecting procedural vs Starglade enemy textures (native).
pub const ENEMY_TEX_MODE_ENV: &str = "SEGNALE_ENEMY_TEX";
/// Native dev override directory holding `<slug>_{albedo,emissive}.rgba` files.
pub const ENEMY_TEX_DIR_ENV: &str = "SEGNALE_ENEMY_TEX_DIR";
/// HDR emissive gain applied to `body[0]` when an enemy carries an emissive map.
pub const EMISSIVE_MAP_GAIN: LinearRgba = LinearRgba::rgb(2.2, 2.2, 2.2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnemyTextureMode {
    Procedural,
    Starglade,
}

/// Optional Starglade surface override for one [`EnemyKind`].
#[derive(Clone)]
pub struct EnemyTextureOverride {
    pub albedo: Handle<Image>,
    pub emissive: Option<Handle<Image>>,
}

/// Stable file slug for an enemy archetype (`assets/enemies/<slug>_albedo.rgba`).
pub fn enemy_slug(kind: EnemyKind) -> &'static str {
    match kind {
        EnemyKind::Imp => "imp",
        EnemyKind::Cacodemon => "cacodemon",
        EnemyKind::JammerFiend => "jammer_fiend",
        EnemyKind::HellBaron => "hell_baron",
        EnemyKind::PhaseStalker => "phase_stalker",
        EnemyKind::RelaySniper => "relay_sniper",
        EnemyKind::CarrierDaemon => "carrier_daemon",
    }
}

/// Resolve the active texture mode from `SEGNALE_ENEMY_TEX` (always `Starglade` on wasm/Android).
pub fn active_mode() -> EnemyTextureMode {
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    {
        if let Ok(val) = std::env::var(ENEMY_TEX_MODE_ENV) {
            return parse_mode(&val);
        }
    }
    EnemyTextureMode::Starglade
}

pub fn parse_mode(raw: &str) -> EnemyTextureMode {
    match raw.trim().to_ascii_lowercase().as_str() {
        "procedural" | "proc" | "off" | "0" => EnemyTextureMode::Procedural,
        _ => EnemyTextureMode::Starglade,
    }
}

/// Decode tightly packed square power-of-two RGBA8 bytes into a nearest-neighbor
/// tiling Bevy [`Image`] matching [`crate::assets_gen::Canvas::into_image`].
pub fn rgba_to_tiled_image(bytes: &[u8]) -> Option<Image> {
    if bytes.len() < 16 * 16 * 4 || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let pixels = bytes.len() / 4;
    let side = (pixels as f64).sqrt().round() as usize;
    if side * side != pixels || !side.is_power_of_two() || !(16..=1024).contains(&side) {
        return None;
    }
    let mut img = Image::new(
        Extent3d { width: side as u32, height: side as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        bytes.to_vec(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::nearest()
    });
    Some(img)
}

/// Compiled-in Starglade textures (promoted via `include_bytes!` once approved).
/// Returns `(albedo_rgba, optional_emissive_rgba)` when shipped for `kind`.
fn embedded_bytes(_kind: EnemyKind) -> Option<(&'static [u8], Option<&'static [u8]>)> {
    // Promoted enemy textures land here after visual review of the small test:
    //   EnemyKind::Imp => Some((include_bytes!("../assets/enemies/imp_albedo.rgba"), ...)),
    None
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
fn load_from_dir(dir: &std::path::Path, kind: EnemyKind, images: &mut Assets<Image>) -> Option<EnemyTextureOverride> {
    let slug = enemy_slug(kind);
    let albedo_path = dir.join(format!("{slug}_albedo.rgba"));
    let albedo_bytes = std::fs::read(&albedo_path).ok()?;
    let albedo_img = rgba_to_tiled_image(&albedo_bytes)?;
    let albedo = images.add(albedo_img);

    let emissive_path = dir.join(format!("{slug}_emissive.rgba"));
    let emissive = std::fs::read(&emissive_path)
        .ok()
        .and_then(|b| rgba_to_tiled_image(&b))
        .map(|img| images.add(img));

    info!("enemy_textures: loaded Starglade override for {slug} from {}", albedo_path.display());
    Some(EnemyTextureOverride { albedo, emissive })
}

/// Load a Starglade texture override for `kind`, or `None` to fall back cleanly
/// to the procedural texture in [`crate::assets_gen`].
pub fn load_override(kind: EnemyKind, images: &mut Assets<Image>) -> Option<EnemyTextureOverride> {
    if active_mode() == EnemyTextureMode::Procedural {
        return None;
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    if let Ok(dir) = std::env::var(ENEMY_TEX_DIR_ENV) {
        let dir = dir.trim();
        if !dir.is_empty()
            && let Some(ov) = load_from_dir(std::path::Path::new(dir), kind, images)
        {
            return Some(ov);
        }
    }

    if let Some((albedo_raw, emissive_raw)) = embedded_bytes(kind)
        && let Some(albedo_img) = rgba_to_tiled_image(albedo_raw)
    {
        let albedo = images.add(albedo_img);
        let emissive = emissive_raw.and_then(rgba_to_tiled_image).map(|img| images.add(img));
        return Some(EnemyTextureOverride { albedo, emissive });
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_enemy_kind_has_unique_slug() {
        let mut slugs = std::collections::HashSet::new();
        for kind in EnemyKind::ALL {
            assert!(slugs.insert(enemy_slug(kind)), "duplicate slug for {kind:?}");
        }
        assert_eq!(slugs.len(), crate::enemies::KIND_COUNT);
    }

    #[test]
    fn parse_mode_handles_procedural_and_starglade() {
        assert_eq!(parse_mode("procedural"), EnemyTextureMode::Procedural);
        assert_eq!(parse_mode("OFF"), EnemyTextureMode::Procedural);
        assert_eq!(parse_mode("0"), EnemyTextureMode::Procedural);
        assert_eq!(parse_mode("starglade"), EnemyTextureMode::Starglade);
        assert_eq!(parse_mode(""), EnemyTextureMode::Starglade);
    }

    #[test]
    fn rgba_decoder_accepts_power_of_two_and_rejects_bad_sizes() {
        assert!(rgba_to_tiled_image(&[]).is_none());
        assert!(rgba_to_tiled_image(&vec![255; 10 * 10 * 4]).is_none());
        assert!(rgba_to_tiled_image(&vec![255; 64 * 64 * 4 - 1]).is_none());

        let img = rgba_to_tiled_image(&vec![180; 128 * 128 * 4]).expect("128x128 valid");
        assert_eq!((img.width(), img.height()), (128, 128));
        let ImageSampler::Descriptor(desc) = &img.sampler else { panic!("expected descriptor sampler") };
        assert_eq!(desc.mag_filter, bevy::image::ImageFilterMode::Nearest);
        assert_eq!(desc.address_mode_u, ImageAddressMode::Repeat);
        assert_eq!(desc.address_mode_v, ImageAddressMode::Repeat);
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    #[test]
    fn load_from_dir_reads_albedo_and_optional_emissive() {
        let dir = std::env::temp_dir().join(format!("segnale-tex-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("imp_albedo.rgba"), vec![120u8; 64 * 64 * 4]).unwrap();
        std::fs::write(dir.join("imp_emissive.rgba"), vec![255u8; 64 * 64 * 4]).unwrap();

        let mut images = Assets::<Image>::default();
        let ov = load_from_dir(&dir, EnemyKind::Imp, &mut images).expect("imp override loaded");
        assert!(images.get(&ov.albedo).is_some());
        assert!(ov.emissive.is_some());
        assert!(load_from_dir(&dir, EnemyKind::HellBaron, &mut images).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
