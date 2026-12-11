//! Synchronous binary 3D enemy mesh & GPU skeletal skinning loader
//! (`SMH1` static / `SMH2` 14-bone `SkinnedMesh` + `.rgba`) for Nano Banana ->
//! Hunyuan3D-2 sculpted enemy models.
//!
//! Why `.smesh` + Bevy `SkinnedMesh` instead of runtime `bevy_gltf` / `bevy_animation`?
//! - Zero new Cargo dependencies (keeps desktop, WebGL2/wasm32, and Android APK
//!   builds identical and lean).
//! - 100% synchronous inside [`crate::enemies::create_enemy_assets`]: works in
//!   headless ECS tests, Bestiary turntable (`src/compendium.rs`), and startup
//!   warmup with zero async races.
//! - Real GPU vertex skinning (`bevy::mesh::skinning::SkinnedMesh`) drives 14
//!   smoothly weighted joints (Pelvis, Spine, Head, Jaw/Mouth, Arms, Forearms,
//!   Thighs, Shins, and Chest/Pec muscles) with zero mesh cracks directly from
//!   [`crate::enemies::EnemyAnimInput`].
//!
//! Binary layouts (little-endian):
//! - `SMH1` (static):
//!   `[0..4] "SMH1"`, `n_verts: u32`, `n_idx: u32`, `flags: u32`,
//!   then `positions`, `normals`, `uvs`, `indices`.
//! - `SMH2` (GPU-skinned):
//!   `[0..4] "SMH2"`, `n_verts: u32`, `n_idx: u32`, `flags: u32`, `n_joints: u32`,
//!   `joints[n_joints]` (`parent: i32`, `bind_pos: [f32; 3]`),
//!   then `positions`, `normals`, `uvs`, `joint_indices ([u16; 4])`,
//!   `joint_weights ([f32; 4])`, `indices`.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::enemies::{EnemyAnimInput, EnemyKind};
use crate::enemy_textures::enemy_slug;

/// Environment switch to force procedural meshes (`procedural` / `off` / `0`).
pub const ENEMY_MESH_MODE_ENV: &str = "SEGNALE_ENEMY_MESH";
/// Native dev override directory holding `<slug>.smesh` + `<slug>_albedo.rgba`.
pub const ENEMY_MESH_DIR_ENV: &str = "SEGNALE_ENEMY_MESH_DIR";

const MAGIC_V1: &[u8; 4] = b"SMH1";
const MAGIC_V2: &[u8; 4] = b"SMH2";
const FLAG_LINEAR_FILTER: u32 = 1;

// Standard 14-bone demon skeleton indices (matches `tools/assets/rig_mesh.py`).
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

/// Shared skeleton template baked once at startup for one [`EnemyKind`].
#[derive(Clone)]
pub struct SkeletonDef {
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
}

/// Decoded raw skeleton topology before inserting inverse bindposes into Bevy assets.
pub struct DecodedSkeleton {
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
        if bytes.len() < 20 {
            return None;
        }
        let n_joints = read_u32(16) as usize;
        off = 20;
        if n_joints == 0 || n_joints > 64 {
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
        Some(DecodedSkeleton { parents, bind_pos, rest_local })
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

fn build_skeleton_def(
    decoded: Option<DecodedSkeleton>,
    inv_binds: &mut Option<ResMut<Assets<SkinnedMeshInverseBindposes>>>,
) -> Option<SkeletonDef> {
    let skel = decoded?;
    let binds = inv_binds.as_mut()?;
    let mats: Vec<Mat4> = skel.bind_pos.iter().map(|p| Mat4::from_translation(-*p)).collect();
    let handle = binds.add(SkinnedMeshInverseBindposes::from(mats));
    Some(SkeletonDef {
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
    EnemySkeleton { joints, rest_local: skel.rest_local.clone() }
}

/// Compute local joint transforms for our 14-bone demon skeleton from `EnemyAnimInput`.
///
/// Drives:
/// - **Mouth / Jaw (`BONE_JAW`)**: panting breathing snarl + wide roaring gape on attack wind-up.
/// - **Muscles / Chest (`BONE_SPINE`, `BONE_CHEST_L/R`)**: deep chest expansion, shoulder heave, and roar arch.
/// - **Head (`BONE_HEAD`)**: alert idle glance, roar tilt-back on wind-up, heavy droop when stunned.
/// - **Arms & Forearms**: menacing idle sway/bicep flex, stride swing, overhead wind-up raise, and forward slam/cast.
/// - **Thighs & Shins**: anti-phase digitigrade stride + wind-up crouch keeping hooves planted.
pub fn compute_joint_transforms(_kind: EnemyKind, a: &EnemyAnimInput, rest_local: &[Vec3]) -> Vec<Transform> {
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let t = finite(a.time);
    let phase = finite(a.phase);
    let speed = finite(a.speed_ratio).clamp(0.0, 1.3);
    let stride = finite(a.stride_phase);
    let windup = finite(a.windup).clamp(0.0, 1.0);
    let attack = finite(a.attack_anim).clamp(0.0, 1.0);
    let stunned = a.stunned;

    let mut out: Vec<Transform> = rest_local.iter().copied().map(Transform::from_translation).collect();
    if out.len() < 14 {
        return out;
    }

    // Smooth envelopes for wind-up (0->1) and attack release (1->0).
    let w_ease = windup * windup * (3.0 - 2.0 * windup);
    let release = if attack > 0.0 {
        let p = 1.0 - attack; // 0 at release -> 1 at end
        (p / 0.18).min(1.0) * (1.0 - p).powf(0.8)
    } else {
        0.0
    };

    // Breathing & menacing muscle pulse (faster and heavier when enraged).
    let breath_rate = if a.enraged { 4.2 } else { 2.3 };
    let breath = (t * breath_rate + phase).sin();
    let breath01 = 0.5 + 0.5 * breath;
    let growl = ((t * 5.2 + phase).sin() * 0.5 + 0.5).powf(2.0);
    let sway = (t * 1.15 + phase).sin();
    let s_sin = stride.sin() * speed.min(1.0);
    let s_cos = stride.cos() * speed.min(1.0);

    // 0: Pelvis — weight shift, breath bob, stride bounce, wind-up crouch.
    let crouch = if stunned { 0.14 } else { 0.14 * w_ease };
    let bob = 0.025 * breath + 0.06 * s_cos.abs() * speed.min(1.0);
    out[BONE_PELVIS].translation = rest_local[BONE_PELVIS] + Vec3::new(0.03 * sway + 0.04 * s_sin, bob - crouch, -0.08 * release);
    out[BONE_PELVIS].rotation = Quat::from_euler(
        EulerRot::YXZ,
        0.06 * sway + 0.12 * s_sin + if a.attack_lunge { 0.25 * release } else { 0.0 },
        if stunned { -0.18 } else { 0.06 * w_ease - 0.14 * release },
        0.03 * sway + 0.05 * s_sin,
    );

    // 1: Spine — breathes, expands chest muscles, arches back during wind-up roar, crunches forward on release.
    let spine_pitch = if stunned {
        -0.28 + 0.04 * breath
    } else {
        0.045 * breath + 0.22 * w_ease - 0.26 * release - 0.08 * speed
    };
    let spine_yaw = 0.08 * sway - 0.14 * s_sin + if a.attack_lunge { -0.45 * release } else { 0.0 };
    let flex = 0.045 * breath01 + 0.06 * w_ease;
    out[BONE_SPINE].rotation = Quat::from_euler(EulerRot::YXZ, spine_yaw, spine_pitch, -0.04 * sway);
    out[BONE_SPINE].scale = Vec3::new(1.0 + flex * 0.85, 1.0 + flex * 0.35, 1.0 + flex * 1.1);

    // 12 & 13: ChestL / ChestR — pectoral & upper cuirass muscle heave with breathing & arm tension!
    let pec_swell = 0.055 * breath01 + 0.085 * w_ease + 0.04 * release;
    for (bone, side) in [(BONE_CHEST_L, -1.0f32), (BONE_CHEST_R, 1.0f32)] {
        out[bone].translation = rest_local[bone] + Vec3::new(side * 0.018 * pec_swell * 10.0, 0.028 * breath01 + 0.035 * w_ease, -0.025 * pec_swell * 8.0);
        out[bone].scale = Vec3::new(1.0 + pec_swell, 1.0 + pec_swell * 0.7, 1.0 + pec_swell * 1.3);
    }

    // 2: Head — menacing scan during idle, tilts back roaring during wind-up, droops when stunned.
    let head_yaw = if stunned {
        (t * 9.0).sin() * 0.14
    } else {
        0.16 * (t * 0.9 + phase).sin() * (1.0 - w_ease * 0.7)
    };
    let head_pitch = if stunned {
        -0.36
    } else {
        -0.03 + 0.05 * breath + 0.24 * w_ease - 0.14 * release
    };
    out[BONE_HEAD].rotation = Quat::from_euler(EulerRot::YXZ, head_yaw, head_pitch, 0.05 * sway);

    // 3: Jaw / Mouth — negative X pitch drops the lower jaw DOWN, opening the mouth!
    let jaw_open = if stunned {
        0.28 + 0.05 * breath01
    } else {
        // Constant menacing panting snarl + HUGE roaring gape on wind-up!
        let idle_snarl = 0.08 + 0.14 * breath01 + 0.07 * growl;
        let roar_gape = 0.44 * w_ease + 0.22 * release;
        (idle_snarl.max(roar_gape)).clamp(0.0, 0.50)
    };
    out[BONE_JAW].rotation = Quat::from_rotation_x(-jaw_open);
    // Slight downward translation enhances visible mouth separation cleanly without tearing.
    out[BONE_JAW].translation = rest_local[BONE_JAW] + Vec3::new(0.0, -0.032 * jaw_open, -0.012 * jaw_open);

    // 4..7: Arms & Forearms — heavy idle menace, stride swing, double overhead roar + forward slam!
    for (arm_b, fore_b, side) in [(BONE_ARM_L, BONE_FOREARM_L, -1.0f32), (BONE_ARM_R, BONE_FOREARM_R, 1.0f32)] {
        let phase_arm = if side > 0.0 { -s_sin } else { s_sin };
        let idle_heave = 0.08 * breath + 0.05 * sway * side;
        let (arm_pitch, arm_roll, fore_pitch) = if stunned {
            (0.12, side * 0.18, 0.25)
        } else if a.attack_lunge && side > 0.0 {
            // Heavy right-arm melee overhead smash!
            let p = 0.15 + 1.15 * w_ease + 0.75 * release + 0.45 * phase_arm;
            let r = side * (0.12 + 0.32 * w_ease - 0.22 * release);
            let fp = 0.24 + 0.45 * w_ease + 0.18 * release;
            (p, r, fp)
        } else {
            // Double-arm hellfire roar wind-up -> twin forward thrust!
            let p = 0.14 + idle_heave + 0.48 * phase_arm + 0.95 * w_ease + 0.80 * release;
            let r = side * (0.08 + 0.05 * breath01 + 0.34 * w_ease - 0.12 * release);
            let fp = 0.24 + 0.14 * breath01 + 0.25 * phase_arm.max(0.0) + 0.46 * w_ease + 0.15 * release;
            (p, r, fp)
        };
        out[arm_b].rotation = Quat::from_euler(EulerRot::YXZ, side * 0.08 * w_ease, arm_pitch, arm_roll);
        // Subtle bicep/gauntlet flex scale on wind-up.
        let flex_arm = 0.04 * breath01 + 0.07 * w_ease;
        out[arm_b].scale = Vec3::new(1.0 + flex_arm, 1.0, 1.0 + flex_arm);
        out[fore_b].rotation = Quat::from_rotation_x(fore_pitch);
    }

    // 8..11: Thighs & Shins — digitigrade stride + wind-up crouch.
    for (thigh_b, shin_b, side) in [(BONE_THIGH_L, BONE_SHIN_L, -1.0f32), (BONE_THIGH_R, BONE_SHIN_R, 1.0f32)] {
        let leg_s = if side > 0.0 { s_sin } else { -s_sin };
        let knee_lift = leg_s.max(0.0);
        let crouch_thigh = 0.20 * w_ease + if stunned { 0.18 } else { 0.0 };
        let crouch_shin = -0.34 * w_ease - if stunned { 0.30 } else { 0.0 };
        let thigh_pitch = 0.44 * leg_s + crouch_thigh - 0.04 * breath;
        let shin_pitch = -0.48 * knee_lift + crouch_shin + 0.06 * breath;
        out[thigh_b].rotation = Quat::from_euler(EulerRot::YXZ, 0.0, thigh_pitch, side * (0.03 * w_ease));
        out[shin_b].rotation = Quat::from_rotation_x(shin_pitch);
    }

    out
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
    inv_binds: &mut Option<ResMut<Assets<SkinnedMeshInverseBindposes>>>,
) -> Option<LoadedEnemyMesh> {
    let slug = enemy_slug(kind);
    let mesh_path = dir.join(format!("{slug}.smesh"));
    let albedo_path = dir.join(format!("{slug}_albedo.rgba"));
    let mesh_bytes = std::fs::read(&mesh_path).ok()?;
    let albedo_bytes = std::fs::read(&albedo_path).ok()?;
    let (mesh, linear, decoded_skel) = decode_smesh(&mesh_bytes)?;
    let albedo_img = rgba_to_uv_image(&albedo_bytes, linear)?;
    let emissive = std::fs::read(dir.join(format!("{slug}_emissive.rgba")))
        .ok()
        .and_then(|b| rgba_to_uv_image(&b, linear))
        .map(|img| images.add(img));
    let skeleton = build_skeleton_def(decoded_skel, inv_binds);
    info!(
        "enemy_meshes: loaded sculpted mesh for {slug} from {} (skinned={})",
        mesh_path.display(),
        skeleton.is_some()
    );
    Some(LoadedEnemyMesh { mesh: meshes.add(mesh), albedo: images.add(albedo_img), emissive, skeleton })
}

/// Load a sculpted 3D mesh override for `kind`, or `None` to keep the procedural sculpt.
pub fn load_enemy_mesh(
    kind: EnemyKind,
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
            && let Some(loaded) = load_from_dir(std::path::Path::new(dir), kind, meshes, images, inv_binds)
        {
            return Some(loaded);
        }
    }

    if let Some((mesh_raw, albedo_raw, emissive_raw)) = embedded_mesh_bytes(kind)
        && let Some((mesh, linear, decoded_skel)) = decode_smesh(mesh_raw)
        && let Some(albedo_img) = rgba_to_uv_image(albedo_raw, linear)
    {
        let emissive = emissive_raw.and_then(|b| rgba_to_uv_image(b, linear)).map(|img| images.add(img));
        let skeleton = build_skeleton_def(decoded_skel, inv_binds);
        return Some(LoadedEnemyMesh { mesh: meshes.add(mesh), albedo: images.add(albedo_img), emissive, skeleton });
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

    fn pack_test_triangle_v2() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC_V2);
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&FLAG_LINEAR_FILTER.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes()); // 2 joints
        // Joint 0 (root) at (0, 1, 0), Joint 1 (child of 0) at (0, 2, 0)
        for (parent, bp) in [(-1i32, [0.0f32, 1.0, 0.0]), (0i32, [0.0f32, 2.0, 0.0])] {
            out.extend_from_slice(&parent.to_le_bytes());
            for c in bp {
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
            for j in [0u16, 1, 0, 0] {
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

        let v2 = pack_test_triangle_v2();
        let (m2, lin2, sk2) = decode_smesh(&v2).expect("valid v2");
        assert!(lin2);
        let sk2 = sk2.expect("has skeleton");
        assert_eq!(sk2.parents, vec![-1, 0]);
        assert_eq!(sk2.rest_local, vec![Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 0.0)]);
        assert!(m2.attribute(Mesh::ATTRIBUTE_JOINT_INDEX).is_some());
        assert!(m2.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).is_some());
    }

    #[test]
    fn skeleton_pose_opens_jaw_and_stays_finite() {
        let rest = vec![Vec3::ZERO; 14];
        let idle = EnemyAnimInput { time: 0.7, ..default() };
        let roar = EnemyAnimInput { time: 0.7, windup: 1.0, ..default() };
        let p_idle = compute_joint_transforms(EnemyKind::HellBaron, &idle, &rest);
        let p_roar = compute_joint_transforms(EnemyKind::HellBaron, &roar, &rest);
        assert_eq!(p_roar.len(), 14);
        assert!(p_roar.iter().all(|tf| tf.translation.is_finite() && tf.rotation.is_finite() && tf.scale.is_finite()));
        // Jaw opens wider on roar wind-up than at idle!
        assert!(p_roar[BONE_JAW].translation.y < p_idle[BONE_JAW].translation.y);
        assert!(p_roar[BONE_CHEST_L].scale.z > p_idle[BONE_CHEST_L].scale.z);
    }

    #[test]
    fn rgba_uv_image_respects_filter_flag() {
        let img = rgba_to_uv_image(&vec![200u8; 64 * 64 * 4], true).expect("64x64 linear");
        let ImageSampler::Descriptor(d) = &img.sampler else { panic!("descriptor sampler") };
        assert_eq!(d.mag_filter, bevy::image::ImageFilterMode::Linear);
        assert_eq!(d.address_mode_u, ImageAddressMode::ClampToEdge);
    }
}
