//! Synchronous binary 3D enemy mesh loader (`.smesh` + `.rgba`) for
//! Nano Banana -> Hunyuan3D-2 sculpted enemy models.
//!
//! Why `.smesh` instead of runtime `bevy_gltf`?
//! - Zero new Cargo dependencies (keeps desktop, WebGL2/wasm32, and Android APK
//!   builds identical and lean).
//! - 100% synchronous inside [`crate::enemies::create_enemy_assets`]: works in
//!   headless ECS tests, Bestiary turntable (`src/compendium.rs`), Bevy Solari
//!   raytracing (`u32` indices), and startup warmup with zero async races.
//! - Plugs directly into `EnemyPart { role: PartRole::Body }`, so hit-flash,
//!   Dead-Zone enrage, Ping marks, stun, stagger, and stride lean work out of
//!   the box.
//!
//! Binary layout (`SMH1`, little-endian):
//! - `[0..4]`   magic `b"SMH1"`
//! - `[4..8]`   `n_verts: u32`
//! - `[8..12]`  `n_idx: u32` (multiple of 3)
//! - `[12..16]` `flags: u32` (`bit 0`: 1 = linear texture filtering, 0 = nearest)
//! - `n_verts * 12` bytes: `positions` (`[f32; 3]`, feet at `y = 0`, facing `-Z`)
//! - `n_verts * 12` bytes: `normals` (`[f32; 3]`, unit length)
//! - `n_verts * 8`  bytes: `uvs` (`[f32; 2]`, in `[0, 1]`)
//! - `n_idx   * 4`  bytes: `indices` (`u32`, CCW outward triangles)

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::enemies::EnemyKind;
use crate::enemy_textures::enemy_slug;

/// Environment switch to force procedural meshes (`procedural` / `off` / `0`).
pub const ENEMY_MESH_MODE_ENV: &str = "SEGNALE_ENEMY_MESH";
/// Native dev override directory holding `<slug>.smesh` + `<slug>_albedo.rgba`.
pub const ENEMY_MESH_DIR_ENV: &str = "SEGNALE_ENEMY_MESH_DIR";

const MAGIC: &[u8; 4] = b"SMH1";
const FLAG_LINEAR_FILTER: u32 = 1;

/// Decoded sculpted enemy mesh + baked UV textures ready for [`crate::enemies::EnemyAssets`].
pub struct LoadedEnemyMesh {
    pub mesh: Handle<Mesh>,
    pub albedo: Handle<Image>,
    pub emissive: Option<Handle<Image>>,
}

/// Decode a `SMH1` binary mesh buffer into a Bevy `TriangleList` [`Mesh`] plus
/// whether its UV textures should use linear filtering (`flags & 1`).
pub fn decode_smesh(bytes: &[u8]) -> Option<(Mesh, bool)> {
    if bytes.len() < 16 || &bytes[0..4] != MAGIC {
        return None;
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    let n_verts = read_u32(4) as usize;
    let n_idx = read_u32(8) as usize;
    let flags = read_u32(12);
    if n_verts < 3 || n_idx < 3 || !n_idx.is_multiple_of(3) || n_verts > 200_000 || n_idx > 600_000 {
        return None;
    }
    let expected = 16usize
        .checked_add(n_verts.checked_mul(12 + 12 + 8)?)?
        .checked_add(n_idx.checked_mul(4)?)?;
    if bytes.len() != expected {
        return None;
    }

    let mut off = 16;
    let mut read_f32 = || -> f32 {
        let v = f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
        off += 4;
        v
    };

    let mut positions = Vec::with_capacity(n_verts);
    for _ in 0..n_verts {
        let p = [read_f32(), read_f32(), read_f32()];
        if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
            return None;
        }
        positions.push(p);
    }

    let mut normals = Vec::with_capacity(n_verts);
    for _ in 0..n_verts {
        let n = Vec3::new(read_f32(), read_f32(), read_f32()).normalize_or(Vec3::Y);
        normals.push(n.to_array());
    }

    let mut uvs = Vec::with_capacity(n_verts);
    for _ in 0..n_verts {
        let uv = [read_f32(), read_f32()];
        if !uv[0].is_finite() || !uv[1].is_finite() {
            return None;
        }
        uvs.push(uv);
    }

    let mut indices = Vec::with_capacity(n_idx);
    for _ in 0..n_idx {
        let idx = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
        off += 4;
        if idx as usize >= n_verts {
            return None;
        }
        indices.push(idx);
    }

    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_indices(Indices::U32(indices));
    Some((mesh, (flags & FLAG_LINEAR_FILTER) != 0))
}

/// Decode square power-of-two RGBA8 bytes for a UV-unwrapped sculpted model.
pub fn rgba_to_uv_image(bytes: &[u8], linear: bool) -> Option<Image> {
    if bytes.len() < 16 * 16 * 4 || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let pixels = bytes.len() / 4;
    let side = (pixels as f64).sqrt().round() as usize;
    if side * side != pixels || !side.is_power_of_two() || !(16..=2048).contains(&side) {
        return None;
    }
    let mut img = Image::new(
        Extent3d { width: side as u32, height: side as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        bytes.to_vec(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    );
    let base = if linear { ImageSamplerDescriptor::linear() } else { ImageSamplerDescriptor::nearest() };
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        ..base
    });
    Some(img)
}

fn procedural_forced() -> bool {
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    if let Ok(val) = std::env::var(ENEMY_MESH_MODE_ENV) {
        return matches!(val.trim().to_ascii_lowercase().as_str(), "procedural" | "proc" | "off" | "0");
    }
    false
}

/// `(smesh_bytes, albedo_rgba_bytes, optional_emissive_rgba_bytes)`.
type EmbeddedMeshBytes = (&'static [u8], &'static [u8], Option<&'static [u8]>);

/// Compiled-in sculpted meshes (promoted via `include_bytes!` once approved).
fn embedded_mesh_bytes(_kind: EnemyKind) -> Option<EmbeddedMeshBytes> {
    None
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
fn load_from_dir(
    dir: &std::path::Path,
    kind: EnemyKind,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
) -> Option<LoadedEnemyMesh> {
    let slug = enemy_slug(kind);
    let mesh_path = dir.join(format!("{slug}.smesh"));
    let albedo_path = dir.join(format!("{slug}_albedo.rgba"));
    let mesh_bytes = std::fs::read(&mesh_path).ok()?;
    let albedo_bytes = std::fs::read(&albedo_path).ok()?;
    let (mesh, linear) = decode_smesh(&mesh_bytes)?;
    let albedo_img = rgba_to_uv_image(&albedo_bytes, linear)?;
    let emissive = std::fs::read(dir.join(format!("{slug}_emissive.rgba")))
        .ok()
        .and_then(|b| rgba_to_uv_image(&b, linear))
        .map(|img| images.add(img));
    info!("enemy_meshes: loaded sculpted mesh for {slug} from {}", mesh_path.display());
    Some(LoadedEnemyMesh { mesh: meshes.add(mesh), albedo: images.add(albedo_img), emissive })
}

/// Load a sculpted 3D mesh override for `kind`, or `None` to keep the procedural sculpt.
pub fn load_enemy_mesh(
    kind: EnemyKind,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
) -> Option<LoadedEnemyMesh> {
    if procedural_forced() {
        return None;
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    if let Ok(dir) = std::env::var(ENEMY_MESH_DIR_ENV) {
        let dir = dir.trim();
        if !dir.is_empty()
            && let Some(loaded) = load_from_dir(std::path::Path::new(dir), kind, meshes, images)
        {
            return Some(loaded);
        }
    }

    if let Some((mesh_raw, albedo_raw, emissive_raw)) = embedded_mesh_bytes(kind)
        && let Some((mesh, linear)) = decode_smesh(mesh_raw)
        && let Some(albedo_img) = rgba_to_uv_image(albedo_raw, linear)
    {
        let emissive = emissive_raw.and_then(|b| rgba_to_uv_image(b, linear)).map(|img| images.add(img));
        return Some(LoadedEnemyMesh { mesh: meshes.add(mesh), albedo: images.add(albedo_img), emissive });
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_test_triangle(flags: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        for p in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for c in p {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
        for _ in 0..3 {
            for c in [0.0f32, 0.0, 1.0] {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
        for uv in [[0.0f32, 0.0], [1.0, 0.0], [0.0, 1.0]] {
            for c in uv {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
        for i in [0u32, 1, 2] {
            out.extend_from_slice(&i.to_le_bytes());
        }
        out
    }

    #[test]
    fn decode_smesh_roundtrips_valid_mesh_and_rejects_corrupt() {
        assert!(decode_smesh(b"BAD!").is_none());
        let bytes = pack_test_triangle(FLAG_LINEAR_FILTER);
        let (mesh, linear) = decode_smesh(&bytes).expect("valid triangle");
        assert!(linear);
        assert_eq!(mesh.count_vertices(), 3);
        assert!(decode_smesh(&bytes[..bytes.len() - 4]).is_none());
    }

    #[test]
    fn rgba_uv_image_respects_filter_flag() {
        let img = rgba_to_uv_image(&vec![200u8; 64 * 64 * 4], true).expect("64x64 linear");
        let ImageSampler::Descriptor(d) = &img.sampler else { panic!("descriptor sampler") };
        assert_eq!(d.mag_filter, bevy::image::ImageFilterMode::Linear);
        assert_eq!(d.address_mode_u, ImageAddressMode::ClampToEdge);
    }
}
