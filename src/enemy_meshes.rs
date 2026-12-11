//! Synchronous binary 3D enemy mesh, mipmapped PNG/RGBA texture bank, and GPU
//! skeletal skinning loader (`SMH1` static / `SMH2` `SkinnedMesh`) for
//! Nano Banana -> Hunyuan3D-2 sculpted enemy models.
//!
//! Why `.smesh` + Bevy `SkinnedMesh` instead of runtime `bevy_gltf` / `bevy_animation`?
//! - Minimal pure-Rust footprint (keeps desktop, WebGL2/wasm32, and Android APK
//!   builds identical and lean).
//! - 100% synchronous inside [`crate::enemies::create_enemy_assets`]: works in
//!   headless ECS tests, Bestiary turntable (`src/compendium.rs`), and startup
//!   warmup with zero async races.
//! - Real GPU vertex skinning (`bevy::mesh::skinning::SkinnedMesh`) with
//!   per-archetype [`RigType`] dispatch, zero per-frame heap allocations, and
//!   live [`crate::meta::TextureQuality`] mipmap switching.
//!
//! Binary layouts (little-endian):
//! - `SMH1` (static):
//!   `[0..4] "SMH1"`, `n_verts: u32`, `n_idx: u32`, `flags: u32`,
//!   then `positions`, `normals`, `uvs`, `indices`.
//! - `SMH2` (GPU-skinned):
//!   `[0..4] "SMH2"`, `n_verts: u32`, `n_idx: u32`, `flags: u32`
//!   (bit 0 = linear filter, bits 8..15 = [`RigType`] id), `n_joints: u32`,
//!   `joints[n_joints]` (`parent: i32`, `bind_pos: [f32; 3]`),
//!   then `positions`, `normals`, `uvs`, `joint_indices ([u16; 4])`,
//!   `joint_weights ([f32; 4])`, `indices`.

use bevy::asset::RenderAssetUsages;
use bevy::image::{
    CompressedImageFormats, ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor, ImageType,
};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::enemies::{EnemyAnimInput, EnemyKind};
use crate::enemy_textures::enemy_slug;
use crate::meta::{live_settings, ProfileStore, TextureQuality};

/// Environment switch to force procedural meshes (`procedural` / `off` / `0`).
pub const ENEMY_MESH_MODE_ENV: &str = "SEGNALE_ENEMY_MESH";
/// Native dev override directory holding `<slug>.smesh` + `<slug>_albedo.{png,rgba}`.
pub const ENEMY_MESH_DIR_ENV: &str = "SEGNALE_ENEMY_MESH_DIR";

/// Maximum joints supported on the stack per enemy skeleton (zero heap allocs per frame).
pub const MAX_SKIN_BONES: usize = 20;

/// Cap emissive maps at 256 px (crisp under bloom, 75% less VRAM than 512).
pub const EMISSIVE_MAX_DIM: u32 = 256;

const MAGIC_V1: &[u8; 4] = b"SMH1";
const MAGIC_V2: &[u8; 4] = b"SMH2";
const FLAG_LINEAR_FILTER: u32 = 1;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

// Standard 14-bone humanoid demon skeleton indices (`RigType::Humanoid14`).
pub const BONE_PELVIS: usize = 0;
pub const BONE_SPINE: usize = 1;
pub const BONE_HEAD: usize = 2;
pub const BONE_JAW: usize = 3;
pub const BONE_ARM_L: usize = 4;
pub const BONE_FOREARM_L: usize = 5;
pub const BONE_ARM_R: usize = 6;
pub const BONE_FOREARM_R: usize = 7;
pub const BONE_THIGH_L: usize = 8;
pub const BONE_SHIN_L: usize = 9;
pub const BONE_THIGH_R: usize = 10;
pub const BONE_SHIN_R: usize = 11;
pub const BONE_CHEST_L: usize = 12;
pub const BONE_CHEST_R: usize = 13;

// Floating-orb skeleton indices (`RigType::FloatingOrb`, e.g. Cacodemon).
pub const ORB_ROOT: usize = 0;
pub const ORB_JAW: usize = 1;

/// Skeleton archetype stored in `SMH2` `flags` bits `8..15`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum RigType {
    /// 14-bone biped (Pelvis, Spine, Head, Jaw, Arms/Forearms, Thighs/Shins, ChestL/R).
    #[default]
    Humanoid14 = 0,
    /// Floating orb with root + big jaw + 0..N tendril bones (Cacodemon).
    FloatingOrb = 1,
    /// Mostly rigid sculpt with root + optional core/hover bones (Carrier Daemon).
    RigidSculpt = 2,
}

impl RigType {
    pub fn from_flags(flags: u32) -> Option<Self> {
        match ((flags >> 8) & 0xFF) as u8 {
            0 => Some(Self::Humanoid14),
            1 => Some(Self::FloatingOrb),
            2 => Some(Self::RigidSculpt),
            _ => None,
        }
    }

    pub fn to_flags_bits(self) -> u32 {
        (self as u32) << 8
    }

    /// Validate joint count for this rig archetype.
    pub fn valid_joint_count(self, n_joints: usize) -> bool {
        if n_joints == 0 || n_joints > MAX_SKIN_BONES {
            return false;
        }
        match self {
            Self::Humanoid14 => n_joints == 14,
            Self::FloatingOrb => n_joints >= 2,
            Self::RigidSculpt => n_joints >= 1,
        }
    }
}

/// Whether `kind` is a large heavy enemy that gets full 512 px albedo even at
/// [`TextureQuality::Medium`].
pub fn is_large_enemy(kind: EnemyKind) -> bool {
    matches!(kind, EnemyKind::HellBaron | EnemyKind::Cacodemon | EnemyKind::CarrierDaemon)
}

/// Shared skeleton template baked once at startup for one [`EnemyKind`].
#[derive(Debug, Clone, PartialEq)]
pub struct SkeletonDef {
    pub rig_type: RigType,
    pub inverse_bindposes: Handle<SkinnedMeshInverseBindposes>,
    pub parents: Vec<i32>,
    pub rest_local: Vec<Vec3>,
}

/// Marker on every spawned GPU-skinning joint entity.
#[derive(Component)]
pub struct SkinnedJoint;

/// Live per-demon (or per-Bestiary-exhibit) joint hierarchy handles.
#[derive(Component, Clone)]
pub struct EnemySkeleton {
    pub rig_type: RigType,
    pub joints: Vec<Entity>,
    pub rest_local: Vec<Vec3>,
}

/// Decoded sculpted enemy mesh + baked UV textures (+ optional skeleton) ready
/// for [`crate::enemies::EnemyAssets`].
pub struct LoadedEnemyMesh {
    pub mesh: Handle<Mesh>,
    pub albedo: Handle<Image>,
    pub emissive: Option<Handle<Image>>,
    pub skeleton: Option<SkeletonDef>,
    pub bank_entry: SculptedTextureEntry,
}

/// Retained base-resolution RGBA albedo so [`TextureQuality`] switches in
/// `Settings -> Graphics` can rebuild mipmapped GPU textures live in place.
#[derive(Clone)]
pub struct SculptedTextureEntry {
    pub kind: EnemyKind,
    pub large_enemy: bool,
    pub linear: bool,
    pub src_side: u32,
    pub albedo_rgba: Vec<u8>,
    pub albedo_handle: Handle<Image>,
}

/// Live bank of loaded sculpted enemy textures synced to [`UserSettings::texture_quality`].
#[derive(Resource, Default)]
pub struct SculptedTextureBank {
    pub applied: TextureQuality,
    pub entries: Vec<SculptedTextureEntry>,
}

/// Decoded raw skeleton topology before inserting inverse bindposes into Bevy assets.
pub struct DecodedSkeleton {
    pub rig_type: RigType,
    pub parents: Vec<i32>,
    pub bind_pos: Vec<Vec3>,
    pub rest_local: Vec<Vec3>,
}

/// Decode a `SMH1` (static) or `SMH2` (skinned) binary mesh buffer into a Bevy
/// `TriangleList` [`Mesh`], linear-filter flag, and optional [`DecodedSkeleton`].
pub fn decode_smesh(bytes: &[u8]) -> Option<(Mesh, bool, Option<DecodedSkeleton>)> {
    if bytes.len() < 16 {
        return None;
    }
    let is_v2 = match &bytes[0..4] {
        m if m == MAGIC_V1 => false,
        m if m == MAGIC_V2 => true,
        _ => return None,
    };
    let read_u32 = |off: usize| -> u32 { u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) };
    let n_verts = read_u32(4) as usize;
    let n_idx = read_u32(8) as usize;
    let flags = read_u32(12);
    if n_verts < 3 || n_idx < 3 || !n_idx.is_multiple_of(3) || n_verts > 200_000 || n_idx > 600_000 {
        return None;
    }

    let mut off = 16usize;
    let skeleton = if is_v2 {
        let rig_type = RigType::from_flags(flags)?;
        if bytes.len() < 20 {
            return None;
        }
        let n_joints = read_u32(16) as usize;
        off = 20;
        if !rig_type.valid_joint_count(n_joints) {
            return None;
        }
        let joint_bytes = n_joints.checked_mul(16)?;
        if bytes.len() < off.checked_add(joint_bytes)? {
            return None;
        }
        let mut parents = Vec::with_capacity(n_joints);
        let mut bind_pos = Vec::with_capacity(n_joints);
        for j in 0..n_joints {
            let parent = i32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
            let x = f32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap());
            let y = f32::from_le_bytes(bytes[off + 8..off + 12].try_into().unwrap());
            let z = f32::from_le_bytes(bytes[off + 12..off + 16].try_into().unwrap());
            off += 16;
            if parent >= j as i32 || parent < -1 || !x.is_finite() || !y.is_finite() || !z.is_finite() {
                return None;
            }
            parents.push(parent);
            bind_pos.push(Vec3::new(x, y, z));
        }
        let rest_local = (0..n_joints)
            .map(|j| if parents[j] < 0 { bind_pos[j] } else { bind_pos[j] - bind_pos[parents[j] as usize] })
            .collect();
        Some(DecodedSkeleton { rig_type, parents, bind_pos, rest_local })
    } else {
        None
    };

    let skin_vert_stride = if is_v2 { 8 + 16 } else { 0 };
    let expected = off
        .checked_add(n_verts.checked_mul(12 + 12 + 8 + skin_vert_stride)?)?
        .checked_add(n_idx.checked_mul(4)?)?;
    if bytes.len() != expected {
        return None;
    }

    let read_f32 = |off: &mut usize| -> f32 {
        let v = f32::from_le_bytes(bytes[*off..*off + 4].try_into().unwrap());
        *off += 4;
        v
    };

    let mut positions = Vec::with_capacity(n_verts);
    for _ in 0..n_verts {
        let p = [read_f32(&mut off), read_f32(&mut off), read_f32(&mut off)];
        if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
            return None;
        }
        positions.push(p);
    }

    let mut normals = Vec::with_capacity(n_verts);
    for _ in 0..n_verts {
        let n = Vec3::new(read_f32(&mut off), read_f32(&mut off), read_f32(&mut off)).normalize_or(Vec3::Y);
        normals.push(n.to_array());
    }

    let mut uvs = Vec::with_capacity(n_verts);
    for _ in 0..n_verts {
        let uv = [read_f32(&mut off), read_f32(&mut off)];
        if !uv[0].is_finite() || !uv[1].is_finite() {
            return None;
        }
        uvs.push(uv);
    }

    let (joint_indices, joint_weights) = if let Some(ref skel) = skeleton {
        let n_joints = skel.parents.len() as u16;
        let mut j_idx = Vec::with_capacity(n_verts);
        for _ in 0..n_verts {
            let mut arr = [0u16; 4];
            for slot in &mut arr {
                let v = u16::from_le_bytes(bytes[off..off + 2].try_into().unwrap());
                off += 2;
                if v >= n_joints {
                    return None;
                }
                *slot = v;
            }
            j_idx.push(arr);
        }
        let mut j_w = Vec::with_capacity(n_verts);
        for _ in 0..n_verts {
            let w = [read_f32(&mut off), read_f32(&mut off), read_f32(&mut off), read_f32(&mut off)];
            if !w.iter().all(|v| v.is_finite() && *v >= 0.0) {
                return None;
            }
            j_w.push(w);
        }
        (Some(j_idx), Some(j_w))
    } else {
        (None, None)
    };

    let mut indices = Vec::with_capacity(n_idx);
    for _ in 0..n_idx {
        let idx = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
        off += 4;
        if idx as usize >= n_verts {
            return None;
        }
        indices.push(idx);
    }

    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_indices(Indices::U32(indices));

    if let (Some(ji), Some(jw)) = (joint_indices, joint_weights) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, VertexAttributeValues::Uint16x4(ji));
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, VertexAttributeValues::Float32x4(jw));
    }

    Some((mesh, (flags & FLAG_LINEAR_FILTER) != 0, skeleton))
}

#[inline]
fn srgb_u8_to_linear(c: u8) -> f32 {
    let s = c as f32 / 255.0;
    if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
}

#[inline]
fn linear_to_srgb_u8(l: f32) -> u8 {
    let c = l.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// Halve a square power-of-two sRGB RGBA8 buffer using linear-light 2x2 box filtering.
fn downsample_half_srgb(src: &[u8], side: u32) -> Vec<u8> {
    let dst_side = (side / 2).max(1) as usize;
    let s = side as usize;
    let mut dst = vec![0u8; dst_side * dst_side * 4];
    for y in 0..dst_side {
        let sy = y * 2;
        for x in 0..dst_side {
            let sx = x * 2;
            let p00 = (sy * s + sx) * 4;
            let p10 = (sy * s + (sx + 1).min(s - 1)) * 4;
            let p01 = ((sy + 1).min(s - 1) * s + sx) * 4;
            let p11 = ((sy + 1).min(s - 1) * s + (sx + 1).min(s - 1)) * 4;
            let di = (y * dst_side + x) * 4;
            for ch in 0..3 {
                let avg = 0.25
                    * (srgb_u8_to_linear(src[p00 + ch])
                        + srgb_u8_to_linear(src[p10 + ch])
                        + srgb_u8_to_linear(src[p01 + ch])
                        + srgb_u8_to_linear(src[p11 + ch]));
                dst[di + ch] = linear_to_srgb_u8(avg);
            }
            let a = (src[p00 + 3] as u32 + src[p10 + 3] as u32 + src[p01 + 3] as u32 + src[p11 + 3] as u32 + 2) >> 2;
            dst[di + 3] = a as u8;
        }
    }
    dst
}

/// Decode a square power-of-two texture from either PNG or raw RGBA8 bytes.
pub fn decode_texture_rgba(bytes: &[u8]) -> Option<(u32, Vec<u8>)> {
    if bytes.len() >= 8 && &bytes[0..8] == PNG_SIGNATURE {
        let img = Image::from_buffer(
            bytes,
            ImageType::Extension("png"),
            CompressedImageFormats::NONE,
            true,
            ImageSampler::Default,
            RenderAssetUsages::MAIN_WORLD,
        )
        .ok()?;
        let rgba = if img.texture_descriptor.format == TextureFormat::Rgba8UnormSrgb {
            img
        } else {
            img.convert(TextureFormat::Rgba8UnormSrgb)?
        };
        let w = rgba.texture_descriptor.size.width;
        let h = rgba.texture_descriptor.size.height;
        if w != h || !w.is_power_of_two() || !(16..=2048).contains(&w) {
            return None;
        }
        return Some((w, rgba.data?));
    }

    if bytes.len() < 16 * 16 * 4 || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let pixels = bytes.len() / 4;
    let side = (pixels as f64).sqrt().round() as u32;
    if (side as usize) * (side as usize) != pixels || !side.is_power_of_two() || !(16..=2048).contains(&side) {
        return None;
    }
    Some((side, bytes.to_vec()))
}

/// Build a GPU [`Image`] with a full linear-light mipmap chain (`side -> ... -> 1`),
/// optionally capped to `max_dim` for [`TextureQuality`] tiers.
pub fn rgba_to_uv_image_mipmapped(rgba: &[u8], src_side: u32, max_dim: u32, linear: bool) -> Option<Image> {
    if !src_side.is_power_of_two() || !(16..=2048).contains(&src_side) || rgba.len() != (src_side as usize) * (src_side as usize) * 4 {
        return None;
    }
    let cap = max_dim.max(16);
    let mut cur_side = src_side;
    let mut level = rgba.to_vec();
    while cur_side > cap && cur_side > 16 {
        level = downsample_half_srgb(&level, cur_side);
        cur_side /= 2;
    }

    let base_side = cur_side;
    let mip_count = base_side.trailing_zeros() + 1;
    let total_bytes = ((base_side as usize) * (base_side as usize) * 4 * 4) / 3 + 16;
    let mut mip_data = Vec::with_capacity(total_bytes);
    mip_data.extend_from_slice(&level);
    while cur_side > 1 {
        level = downsample_half_srgb(&level, cur_side);
        cur_side /= 2;
        mip_data.extend_from_slice(&level);
    }

    let mut img = Image::new_uninit(
        Extent3d { width: base_side, height: base_side, depth_or_array_layers: 1 },
        TextureDimension::D2,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    );
    img.texture_descriptor.mip_level_count = mip_count;
    img.data = Some(mip_data);
    let base = if linear { ImageSamplerDescriptor::linear() } else { ImageSamplerDescriptor::nearest() };
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mipmap_filter: ImageFilterMode::Linear,
        ..base
    });
    Some(img)
}

/// Backward-compatible square RGBA8 helper (full mipmap chain, uncapped).
pub fn rgba_to_uv_image(bytes: &[u8], linear: bool) -> Option<Image> {
    let (side, rgba) = decode_texture_rgba(bytes)?;
    rgba_to_uv_image_mipmapped(&rgba, side, side, linear)
}

/// Live system: whenever [`UserSettings::texture_quality`] changes in Settings,
/// rebuild every loaded sculpted enemy texture in-place at its new resolution tier.
pub fn sync_sculpted_texture_quality(
    profile: Option<Res<ProfileStore>>,
    mut bank: ResMut<SculptedTextureBank>,
    mut images: ResMut<Assets<Image>>,
) {
    if bank.entries.is_empty() {
        return;
    }
    let want = live_settings(profile.as_deref()).texture_quality;
    if want == bank.applied {
        return;
    }
    for entry in &bank.entries {
        let cap = want.enemy_max_dim(entry.large_enemy);
        if let Some(new_img) = rgba_to_uv_image_mipmapped(&entry.albedo_rgba, entry.src_side, cap, entry.linear)
            && let Some(mut slot) = images.get_mut(&entry.albedo_handle)
        {
            *slot = new_img;
        }
    }
    bank.applied = want;
}

fn build_skeleton_def(
    decoded: Option<DecodedSkeleton>,
    inv_binds: &mut Option<ResMut<Assets<SkinnedMeshInverseBindposes>>>,
) -> Option<SkeletonDef> {
    let skel = decoded?;
    let binds = inv_binds.as_mut()?;
    let mats: Vec<Mat4> = skel.bind_pos.iter().map(|p| Mat4::from_translation(-*p)).collect();
    let handle = binds.add(SkinnedMeshInverseBindposes::from(mats));
    Some(SkeletonDef {
        rig_type: skel.rig_type,
        inverse_bindposes: handle,
        parents: skel.parents,
        rest_local: skel.rest_local,
    })
}

/// Spawn a demon's joint hierarchy under `body_pivot` and bind `SkinnedMesh`
/// onto `mesh_entity`.
pub fn spawn_skeleton(
    commands: &mut Commands,
    body_pivot: Entity,
    mesh_entity: Entity,
    skel: &SkeletonDef,
) -> EnemySkeleton {
    let mut joints = Vec::with_capacity(skel.parents.len());
    for (j, (&parent, &rest)) in skel.parents.iter().zip(&skel.rest_local).enumerate() {
        let parent_entity = if parent < 0 { body_pivot } else { joints[parent as usize] };
        let je = commands
            .spawn((
                ChildOf(parent_entity),
                SkinnedJoint,
                Transform::from_translation(rest),
                Visibility::default(),
            ))
            .id();
        debug_assert_eq!(joints.len(), j);
        joints.push(je);
    }
    commands.entity(mesh_entity).insert(SkinnedMesh {
        inverse_bindposes: skel.inverse_bindposes.clone(),
        joints: joints.clone(),
    });
    EnemySkeleton { rig_type: skel.rig_type, joints, rest_local: skel.rest_local.clone() }
}

/// Compute local joint transforms into a stack buffer with zero heap allocations.
///
/// Dispatches by [`RigType`] and [`EnemyKind`]. Never applies non-uniform scale
/// to non-leaf hierarchy bones (`BONE_SPINE`), so child joints (head, horns,
/// arms) never experience shear under rotation.
pub fn compute_joint_transforms_into(
    kind: EnemyKind,
    rig_type: RigType,
    a: &EnemyAnimInput,
    rest_local: &[Vec3],
    out: &mut [Transform; MAX_SKIN_BONES],
) -> usize {
    let n = rest_local.len().min(MAX_SKIN_BONES);
    for (dst, &rest) in out[..n].iter_mut().zip(&rest_local[..n]) {
        *dst = Transform::from_translation(rest);
    }

    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let t = finite(a.time);
    let phase = finite(a.phase);
    let speed = finite(a.speed_ratio).clamp(0.0, 1.3);
    let stride = finite(a.stride_phase);
    let windup = finite(a.windup).clamp(0.0, 1.0);
    let attack = finite(a.attack_anim).clamp(0.0, 1.0);
    let stunned = a.stunned;

    // Smooth envelopes for wind-up (0->1) and attack release (1->0).
    // Carry peak wind-up seamlessly across the windup->attack_anim handoff (p=0)
    // so there is zero 1-frame snap before plunging into the forward slam!
    let p_rel = (1.0 - attack).clamp(0.0, 1.0);
    let carry = if attack > 0.0 { (1.0 - p_rel / 0.25).clamp(0.0, 1.0) } else { 0.0 };
    let carry_ease = carry * carry * (3.0 - 2.0 * carry);
    let w_ease = (windup * windup * (3.0 - 2.0 * windup)).max(carry_ease);
    let release = if attack > 0.0 {
        (p_rel / 0.22).min(1.0) * (1.0 - p_rel).powf(0.65)
    } else {
        0.0
    };

    let breath_rate = if a.enraged { 4.2 } else { 2.3 };
    let breath = (t * breath_rate + phase).sin();
    let breath01 = 0.5 + 0.5 * breath;
    let growl = ((t * 5.2 + phase).sin() * 0.5 + 0.5).powf(2.0);
    let sway = (t * 1.15 + phase).sin();

    match rig_type {
        RigType::Humanoid14 if n >= 14 => {
            let s_sin = stride.sin() * speed.min(1.0);
            let s_cos = stride.cos() * speed.min(1.0);

            // Distinct per-archetype combat-ready stance so NO demon ever stands in a neutral A/T-pose!
            // (crouch_y, spine_hunch, spine_twist, head_counter, arm_tuck, arm_fwd, elbow_bend, knee_bend, stance_split)
            let (base_crouch, base_hunch, base_twist, base_head, arm_tuck, arm_fwd, elbow_bend, knee_bend, stance_split) = match kind {
                EnemyKind::Imp => (0.14, -0.26, 0.08, 0.24, 0.24, 0.48, 0.72, 0.24, 0.14),
                EnemyKind::PhaseStalker => (0.15, -0.24, 0.20, 0.22, 0.26, 0.42, 0.82, 0.26, 0.22),
                EnemyKind::JammerFiend => (0.09, -0.12, -0.06, 0.10, 0.22, 0.36, 0.62, 0.16, 0.10),
                EnemyKind::RelaySniper => (0.05, -0.06, -0.16, 0.08, 0.28, 0.32, 0.58, 0.10, 0.14),
                _ => (0.06, -0.08, 0.05, 0.06, 0.20, 0.30, 0.54, 0.12, 0.08), // HellBaron
            };

            // 0: Pelvis — combat crouch, weight shift, breath bob, stride bounce, wind-up crouch.
            let crouch = base_crouch + if stunned { 0.14 } else { 0.12 * w_ease };
            let bob = 0.025 * breath + 0.06 * s_cos.abs() * speed.min(1.0);
            out[BONE_PELVIS].translation =
                rest_local[BONE_PELVIS] + Vec3::new(0.03 * sway + 0.04 * s_sin, bob - crouch, -0.08 * release);
            out[BONE_PELVIS].rotation = Quat::from_euler(
                EulerRot::YXZ,
                -base_twist * 0.4 + 0.06 * sway + 0.12 * s_sin + if a.attack_lunge { 0.25 * release } else { 0.0 },
                if stunned { -0.18 } else { 0.06 * w_ease - 0.14 * release },
                0.03 * sway + 0.05 * s_sin,
            );

            // 1: Spine — rotation only (NO non-uniform scale on Spine so child Head/Horns/Arms never shear!).
            let spine_pitch = if stunned {
                -0.28 + 0.04 * breath
            } else {
                base_hunch + 0.045 * breath + 0.26 * w_ease - 0.26 * release - 0.08 * speed
            };
            let spine_yaw = base_twist + 0.08 * sway - 0.14 * s_sin + if a.attack_lunge { -0.45 * release } else { 0.0 };
            out[BONE_SPINE].rotation = Quat::from_euler(EulerRot::YXZ, spine_yaw, spine_pitch, -0.04 * sway);

            // 12 & 13: ChestL / ChestR (leaf bones) — pectoral & torso muscle breathing heave!
            let pec_swell = 0.065 * breath01 + 0.10 * w_ease + 0.045 * release;
            for (bone, side) in [(BONE_CHEST_L, -1.0f32), (BONE_CHEST_R, 1.0f32)] {
                out[bone].translation = rest_local[bone]
                    + Vec3::new(side * 0.02 * pec_swell * 8.0, 0.03 * breath01 + 0.04 * w_ease, -0.028 * pec_swell * 7.0);
                out[bone].scale = Vec3::new(1.0 + pec_swell, 1.0 + pec_swell * 0.65, 1.0 + pec_swell * 1.25);
            }

            // 2: Head — counter-pitches out of hunch so eyes lock onto player; tilts back roaring on wind-up.
            let head_yaw = if stunned {
                (t * 9.0).sin() * 0.14
            } else {
                -base_twist * 0.6 + 0.16 * (t * 0.9 + phase).sin() * (1.0 - w_ease * 0.7)
            };
            let head_pitch = if stunned {
                -0.36
            } else {
                base_head + 0.05 * breath + 0.20 * w_ease - 0.14 * release
            };
            out[BONE_HEAD].rotation = Quat::from_euler(EulerRot::YXZ, head_yaw, head_pitch, 0.05 * sway);

            // 3: Jaw / Mouth — negative X pitch drops lower jaw DOWN.
            let jaw_open = if stunned {
                0.28 + 0.05 * breath01
            } else {
                let idle_snarl = 0.08 + 0.14 * breath01 + 0.07 * growl;
                let roar_gape = 0.48 * w_ease + 0.24 * release;
                (idle_snarl.max(roar_gape)).clamp(0.0, 0.55)
            };
            out[BONE_JAW].rotation = Quat::from_rotation_x(-jaw_open);
            out[BONE_JAW].translation = rest_local[BONE_JAW] + Vec3::new(0.0, -0.036 * jaw_open, -0.014 * jaw_open);

            // 4..7: Arms & Forearms — tucked in cleanly out of A-pose into combat guard, spreading wide on roar!
            // Right-hand rule about +Z: -side * tuck pulls hanging arms INWARD toward the torso; +side spreads OUTWARD.
            for (arm_b, fore_b, side) in [(BONE_ARM_L, BONE_FOREARM_L, -1.0f32), (BONE_ARM_R, BONE_FOREARM_R, 1.0f32)] {
                let phase_arm = if side > 0.0 { -s_sin } else { s_sin };
                let idle_heave = 0.07 * breath + 0.05 * sway * side;
                let asym_fwd = if side > 0.0 { 0.10 } else { -0.06 } * (1.0 - w_ease);
                let (arm_pitch, arm_roll, fore_pitch) = if stunned {
                    (0.14, -side * 0.14, 0.30)
                } else if a.attack_lunge && side > 0.0 {
                    let p = arm_fwd + 1.05 * w_ease + 0.75 * release + 0.45 * phase_arm;
                    let r = side * (-arm_tuck + 0.36 * w_ease - 0.18 * release);
                    let fp = elbow_bend + 0.35 * w_ease + 0.18 * release;
                    (p, r, fp)
                } else {
                    let p = arm_fwd + asym_fwd + idle_heave + 0.48 * phase_arm + 0.90 * w_ease + 0.75 * release;
                    let r = side * (-arm_tuck + 0.04 * breath01 + 0.38 * w_ease - 0.10 * release);
                    let fp = elbow_bend + 0.12 * breath01 + 0.25 * phase_arm.max(0.0) + 0.36 * w_ease + 0.14 * release;
                    (p, r, fp)
                };
                // Slight inward shoulder yaw pulls forearms naturally toward the combat centerline.
                let arm_yaw = -side * (0.14 * (1.0 - w_ease)) + side * 0.08 * w_ease;
                out[arm_b].rotation = Quat::from_euler(EulerRot::YXZ, arm_yaw, arm_pitch, arm_roll);
                out[fore_b].rotation = Quat::from_rotation_x(fore_pitch);
            }

            // 8..11: Thighs & Shins — staggered combat stance + digitigrade stride + wind-up crouch.
            for (thigh_b, shin_b, side) in [(BONE_THIGH_L, BONE_SHIN_L, -1.0f32), (BONE_THIGH_R, BONE_SHIN_R, 1.0f32)] {
                let leg_s = if side > 0.0 { s_sin } else { -s_sin };
                let knee_lift = leg_s.max(0.0);
                let idle_split = side * stance_split * (1.0 - speed.min(1.0));
                let crouch_thigh = knee_bend + 0.18 * w_ease + if stunned { 0.18 } else { 0.0 };
                let crouch_shin = -knee_bend * 1.55 - 0.30 * w_ease - if stunned { 0.30 } else { 0.0 };
                let thigh_pitch = idle_split + 0.44 * leg_s + crouch_thigh - 0.04 * breath;
                let shin_pitch = -0.48 * knee_lift + crouch_shin + 0.06 * breath;
                out[thigh_b].rotation = Quat::from_euler(EulerRot::YXZ, 0.0, thigh_pitch, side * (0.03 * w_ease));
                out[shin_b].rotation = Quat::from_rotation_x(shin_pitch);
            }
        }
        RigType::FloatingOrb if n >= 2 => {
            // Root hover bob + puff on wind-up, wide roaring maw on ORB_JAW, undulating tendrils on 2..n.
            out[ORB_ROOT].translation = rest_local[ORB_ROOT] + Vec3::new(0.04 * sway, 0.06 * breath, -0.10 * release);
            out[ORB_ROOT].rotation = Quat::from_euler(EulerRot::YXZ, 0.08 * sway, 0.18 * w_ease - 0.20 * release, 0.06 * sway);
            let jaw_open = (0.10 + 0.12 * breath01 + 0.55 * w_ease + 0.25 * release).clamp(0.0, 0.65);
            out[ORB_JAW].rotation = Quat::from_rotation_x(-jaw_open);
            out[ORB_JAW].translation = rest_local[ORB_JAW] + Vec3::new(0.0, -0.05 * jaw_open, -0.02 * jaw_open);
            for (idx, tf) in out[2..n].iter_mut().enumerate() {
                let f = idx as f32 * 1.1;
                let wave = (t * 3.4 + phase + f).sin();
                tf.rotation = Quat::from_euler(EulerRot::YXZ, 0.15 * wave, 0.22 * (wave + w_ease), 0.18 * (t * 2.7 + f).cos());
            }
        }
        RigType::RigidSculpt if n >= 1 => {
            // Heavy floating/armored sculpt (Carrier Daemon): hover sway + bone 1 jaw roar + bone 2+ furnace core pulse.
            out[0].translation = rest_local[0] + Vec3::new(0.03 * sway, 0.05 * breath, -0.08 * release);
            out[0].rotation = Quat::from_euler(EulerRot::YXZ, 0.05 * sway, 0.12 * w_ease - 0.14 * release, 0.04 * sway);
            if n >= 2 {
                let jaw_open = (0.06 + 0.10 * breath01 + 0.42 * w_ease + 0.18 * release).clamp(0.0, 0.50);
                out[1].rotation = Quat::from_rotation_x(-jaw_open);
                out[1].translation = rest_local[1] + Vec3::new(0.0, -0.04 * jaw_open, -0.015 * jaw_open);
            }
            for (idx, tf) in out[2..n].iter_mut().enumerate() {
                let s = 1.0 + 0.06 * breath01 + 0.10 * w_ease;
                tf.scale = Vec3::new(s, 1.0 + 0.04 * breath01, s * 1.03);
                tf.rotation = Quat::from_rotation_y(0.04 * (t * 2.1 + idx as f32).sin());
            }
        }
        _ => {}
    }

    n
}

/// Convenience wrapper returning a `Vec<Transform>` (used in unit tests).
pub fn compute_joint_transforms(kind: EnemyKind, rig_type: RigType, a: &EnemyAnimInput, rest_local: &[Vec3]) -> Vec<Transform> {
    let mut buf = [Transform::IDENTITY; MAX_SKIN_BONES];
    let n = compute_joint_transforms_into(kind, rig_type, a, rest_local, &mut buf);
    buf[..n].to_vec()
}

fn procedural_forced() -> bool {
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    if let Ok(val) = std::env::var(ENEMY_MESH_MODE_ENV) {
        return matches!(val.trim().to_ascii_lowercase().as_str(), "procedural" | "proc" | "off" | "0");
    }
    false
}

/// `(smesh_bytes, albedo_png_or_rgba_bytes, optional_emissive_png_or_rgba_bytes)`.
type EmbeddedMeshBytes = (&'static [u8], &'static [u8], Option<&'static [u8]>);

/// Compiled-in sculpted meshes (promoted via `include_bytes!` once approved).
fn embedded_mesh_bytes(_kind: EnemyKind) -> Option<EmbeddedMeshBytes> {
    None
}

#[allow(clippy::too_many_arguments)]
fn build_loaded_enemy_mesh(
    kind: EnemyKind,
    quality: TextureQuality,
    mesh_bytes: &[u8],
    albedo_bytes: &[u8],
    emissive_bytes: Option<&[u8]>,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    inv_binds: &mut Option<ResMut<Assets<SkinnedMeshInverseBindposes>>>,
) -> Option<LoadedEnemyMesh> {
    let (mesh, linear, decoded_skel) = decode_smesh(mesh_bytes)?;
    let (src_side, albedo_rgba) = decode_texture_rgba(albedo_bytes)?;
    let large_enemy = is_large_enemy(kind);
    let cap = quality.enemy_max_dim(large_enemy);
    let albedo_img = rgba_to_uv_image_mipmapped(&albedo_rgba, src_side, cap, linear)?;
    let albedo_handle = images.add(albedo_img);

    let emissive = emissive_bytes
        .and_then(decode_texture_rgba)
        .and_then(|(eside, ergba)| rgba_to_uv_image_mipmapped(&ergba, eside, EMISSIVE_MAX_DIM, linear))
        .map(|img| images.add(img));

    let skeleton = build_skeleton_def(decoded_skel, inv_binds);
    let bank_entry = SculptedTextureEntry {
        kind,
        large_enemy,
        linear,
        src_side,
        albedo_rgba,
        albedo_handle: albedo_handle.clone(),
    };
    Some(LoadedEnemyMesh { mesh: meshes.add(mesh), albedo: albedo_handle, emissive, skeleton, bank_entry })
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
fn read_tex_file(dir: &std::path::Path, stem: &str) -> Option<Vec<u8>> {
    // Prefer compact PNG; fall back to legacy raw .rgba.
    std::fs::read(dir.join(format!("{stem}.png")))
        .or_else(|_| std::fs::read(dir.join(format!("{stem}.rgba"))))
        .ok()
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
fn load_from_dir(
    dir: &std::path::Path,
    kind: EnemyKind,
    quality: TextureQuality,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    inv_binds: &mut Option<ResMut<Assets<SkinnedMeshInverseBindposes>>>,
) -> Option<LoadedEnemyMesh> {
    let slug = enemy_slug(kind);
    let mesh_path = dir.join(format!("{slug}.smesh"));
    let mesh_bytes = std::fs::read(&mesh_path).ok()?;
    let albedo_bytes = read_tex_file(dir, &format!("{slug}_albedo"))?;
    let emissive_bytes = read_tex_file(dir, &format!("{slug}_emissive"));
    let loaded = build_loaded_enemy_mesh(
        kind,
        quality,
        &mesh_bytes,
        &albedo_bytes,
        emissive_bytes.as_deref(),
        meshes,
        images,
        inv_binds,
    )?;
    info!(
        "enemy_meshes: loaded sculpted mesh for {slug} from {} (skinned={}, quality={:?}, cap={}px)",
        mesh_path.display(),
        loaded.skeleton.is_some(),
        quality,
        quality.enemy_max_dim(loaded.bank_entry.large_enemy),
    );
    Some(loaded)
}

/// Load a sculpted 3D mesh override for `kind`, or `None` to keep the procedural sculpt.
pub fn load_enemy_mesh(
    kind: EnemyKind,
    quality: TextureQuality,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    inv_binds: &mut Option<ResMut<Assets<SkinnedMeshInverseBindposes>>>,
) -> Option<LoadedEnemyMesh> {
    if procedural_forced() {
        return None;
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    if let Ok(dir) = std::env::var(ENEMY_MESH_DIR_ENV) {
        let dir = dir.trim();
        if !dir.is_empty()
            && let Some(loaded) = load_from_dir(std::path::Path::new(dir), kind, quality, meshes, images, inv_binds)
        {
            return Some(loaded);
        }
    }

    if let Some((mesh_raw, albedo_raw, emissive_raw)) = embedded_mesh_bytes(kind) {
        return build_loaded_enemy_mesh(kind, quality, mesh_raw, albedo_raw, emissive_raw, meshes, images, inv_binds);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_test_triangle_v1(flags: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC_V1);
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

    fn pack_test_triangle_v2(rig_type: RigType, n_joints: usize) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC_V2);
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        let flags = FLAG_LINEAR_FILTER | rig_type.to_flags_bits();
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&(n_joints as u32).to_le_bytes());
        for j in 0..n_joints {
            let parent = if j == 0 { -1i32 } else { 0i32 };
            out.extend_from_slice(&parent.to_le_bytes());
            for c in [0.0f32, 1.0 + j as f32 * 0.2, 0.0] {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
        for p in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.0]] {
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
        for _ in 0..3 {
            for j in [0u16, (n_joints.saturating_sub(1)) as u16, 0, 0] {
                out.extend_from_slice(&j.to_le_bytes());
            }
        }
        for _ in 0..3 {
            for w in [0.7f32, 0.3, 0.0, 0.0] {
                out.extend_from_slice(&w.to_le_bytes());
            }
        }
        for i in [0u32, 1, 2] {
            out.extend_from_slice(&i.to_le_bytes());
        }
        out
    }

    #[test]
    fn decode_smesh_v1_and_v2_roundtrip_and_reject_corrupt() {
        assert!(decode_smesh(b"BAD!").is_none());
        let v1 = pack_test_triangle_v1(FLAG_LINEAR_FILTER);
        let (m1, lin1, sk1) = decode_smesh(&v1).expect("valid v1");
        assert!(lin1 && sk1.is_none());
        assert_eq!(m1.count_vertices(), 3);
        assert!(decode_smesh(&v1[..v1.len() - 4]).is_none());

        // Humanoid14 rejects wrong joint count (2 != 14).
        let bad_h = pack_test_triangle_v2(RigType::Humanoid14, 2);
        assert!(decode_smesh(&bad_h).is_none());

        // FloatingOrb accepts 2 joints (root + jaw).
        let v2 = pack_test_triangle_v2(RigType::FloatingOrb, 2);
        let (m2, lin2, sk2) = decode_smesh(&v2).expect("valid v2 orb");
        assert!(lin2);
        let sk2 = sk2.expect("has skeleton");
        assert_eq!(sk2.rig_type, RigType::FloatingOrb);
        assert_eq!(sk2.parents, vec![-1, 0]);
        assert!(m2.attribute(Mesh::ATTRIBUTE_JOINT_INDEX).is_some());
        assert!(m2.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).is_some());
    }

    #[test]
    fn skeleton_pose_opens_jaw_without_shearing_spine() {
        let rest = vec![Vec3::ZERO; 14];
        let idle = EnemyAnimInput { time: 0.7, ..default() };
        let roar = EnemyAnimInput { time: 0.7, windup: 1.0, ..default() };
        let p_idle = compute_joint_transforms(EnemyKind::HellBaron, RigType::Humanoid14, &idle, &rest);
        let p_roar = compute_joint_transforms(EnemyKind::HellBaron, RigType::Humanoid14, &roar, &rest);
        assert_eq!(p_roar.len(), 14);
        assert!(p_roar.iter().all(|tf| tf.translation.is_finite() && tf.rotation.is_finite() && tf.scale.is_finite()));
        // Spine must stay unit scale so child head/horns/arms never shear.
        assert_eq!(p_roar[BONE_SPINE].scale, Vec3::ONE);
        assert_eq!(p_roar[BONE_ARM_L].scale, Vec3::ONE);
        // Jaw drops wider and leaf chest muscles expand on roar wind-up.
        assert!(p_roar[BONE_JAW].translation.y < p_idle[BONE_JAW].translation.y);
        assert!(p_roar[BONE_CHEST_L].scale.z > p_idle[BONE_CHEST_L].scale.z);
    }

    #[test]
    fn mipmapped_uv_image_builds_full_chain_and_caps_quality() {
        let rgba = vec![180u8; 64 * 64 * 4];
        let full = rgba_to_uv_image_mipmapped(&rgba, 64, 64, true).expect("64x64 mipmapped");
        assert_eq!(full.texture_descriptor.size.width, 64);
        assert_eq!(full.texture_descriptor.mip_level_count, 7); // 64,32,16,8,4,2,1
        let ImageSampler::Descriptor(d) = &full.sampler else { panic!("descriptor sampler") };
        assert_eq!(d.mag_filter, ImageFilterMode::Linear);
        assert_eq!(d.mipmap_filter, ImageFilterMode::Linear);
        assert_eq!(d.address_mode_u, ImageAddressMode::ClampToEdge);

        let capped = rgba_to_uv_image_mipmapped(&rgba, 64, 32, true).expect("capped to 32");
        assert_eq!(capped.texture_descriptor.size.width, 32);
        assert_eq!(capped.texture_descriptor.mip_level_count, 6); // 32,16,8,4,2,1
        // Verify C1 continuity between peak windup (1.0, 0.0) and first frame of release (0.0, 1.0).
        let rest = vec![Vec3::ZERO; 14];
        let end_w = compute_joint_transforms(EnemyKind::HellBaron, RigType::Humanoid14, &EnemyAnimInput { time: 1.0, windup: 1.0, ..default() }, &rest);
        let start_r = compute_joint_transforms(EnemyKind::HellBaron, RigType::Humanoid14, &EnemyAnimInput { time: 1.0, attack_anim: 1.0, ..default() }, &rest);
        assert!((end_w[BONE_ARM_L].rotation.dot(start_r[BONE_ARM_L].rotation)).abs() > 0.999);
    }
}
