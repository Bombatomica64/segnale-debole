//! Hard-surface 3D weapon viewmodel loader (`.smesh` + mipmapped PNG/RGBA)
//! synced live to [`crate::meta::TextureQuality::weapon_max_dim`].
//!
//! Unlike enemies (which use organic 14-bone GPU skinning), first-person
//! weapons are rigid hard-surface meshes (`SMH1`) with separate articulated
//! moving parts (pump forend, bolt carrier, flux slide, muzzle flash) driven
//! by [`crate::weapons`].

use bevy::prelude::*;

use crate::enemy_meshes::{decode_smesh, decode_texture_rgba, rgba_to_uv_image_mipmapped};
use crate::enemy_textures::EMISSIVE_MAP_GAIN;
use crate::meta::{live_settings, ProfileStore, TextureQuality};
use crate::weapons::Weapon;

/// Environment switch to force procedural weapons (`procedural` / `off` / `0`).
pub const WEAPON_MESH_MODE_ENV: &str = "SEGNALE_WEAPON_MESH";
/// Native dev override directory holding `<slug>.smesh` + `<slug>_albedo.png`.
pub const WEAPON_MESH_DIR_ENV: &str = "SEGNALE_WEAPON_MESH_DIR";

/// Cap weapon emissive textures at 512 px (crisp viewmodel accents, tiny PNG).
pub const WEAPON_EMISSIVE_MAX_DIM: u32 = 512;

/// Canonical asset slug for a [`Weapon`].
pub fn weapon_slug(w: Weapon) -> &'static str {
    match w {
        Weapon::Shotgun => "shotgun",
        Weapon::Plasma => "plasma",
        Weapon::Rocket => "rocket",
    }
}

/// Loaded hard-surface weapon override ready to spawn inside `GunModel`.
#[derive(Clone)]
pub struct LoadedWeaponMesh {
    pub mesh: Handle<Mesh>,
    pub material: Handle<StandardMaterial>,
}

/// Retained base-resolution weapon albedo so `Settings -> Graphics -> Texture Quality`
/// updates weapon viewmodel sharpness live in place (`512 / 1024 / 2048 px`).
#[derive(Clone)]
pub struct SculptedWeaponTextureEntry {
    pub weapon: Weapon,
    pub linear: bool,
    pub src_side: u32,
    pub albedo_rgba: Vec<u8>,
    pub albedo_handle: Handle<Image>,
}

/// Cached sculpted weapon models + live texture quality bank.
#[derive(Resource, Default)]
pub struct SculptedWeaponAssets {
    pub applied: TextureQuality,
    pub models: [Option<LoadedWeaponMesh>; 3],
    pub tex_entries: Vec<SculptedWeaponTextureEntry>,
}

impl SculptedWeaponAssets {
    pub fn get(&self, w: Weapon) -> Option<&LoadedWeaponMesh> {
        self.models[w.index()].as_ref()
    }
}

fn procedural_forced() -> bool {
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    if let Ok(val) = std::env::var(WEAPON_MESH_MODE_ENV) {
        return matches!(val.trim().to_ascii_lowercase().as_str(), "procedural" | "proc" | "off" | "0");
    }
    false
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
fn read_tex_file(dir: &std::path::Path, stem: &str) -> Option<Vec<u8>> {
    std::fs::read(dir.join(format!("{stem}.png")))
        .or_else(|_| std::fs::read(dir.join(format!("{stem}.rgba"))))
        .ok()
}

#[allow(clippy::too_many_arguments)]
fn build_weapon_mesh(
    w: Weapon,
    quality: TextureQuality,
    mesh_bytes: &[u8],
    albedo_bytes: &[u8],
    emissive_bytes: Option<&[u8]>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> Option<(LoadedWeaponMesh, SculptedWeaponTextureEntry)> {
    let (mesh, linear, _) = decode_smesh(mesh_bytes)?;
    let (src_side, albedo_rgba) = decode_texture_rgba(albedo_bytes)?;
    let cap = quality.weapon_max_dim();
    let albedo_img = rgba_to_uv_image_mipmapped(&albedo_rgba, src_side, cap, linear)?;
    let albedo_handle = images.add(albedo_img);

    let emissive_tex = emissive_bytes
        .and_then(decode_texture_rgba)
        .and_then(|(eside, ergba)| rgba_to_uv_image_mipmapped(&ergba, eside, WEAPON_EMISSIVE_MAX_DIM, linear))
        .map(|img| images.add(img));

    let mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        base_color_texture: Some(albedo_handle.clone()),
        emissive: if emissive_tex.is_some() { EMISSIVE_MAP_GAIN } else { LinearRgba::BLACK },
        emissive_texture: emissive_tex,
        perceptual_roughness: 0.42,
        metallic: 0.55,
        ..default()
    });
    let entry = SculptedWeaponTextureEntry {
        weapon: w,
        linear,
        src_side,
        albedo_rgba,
        albedo_handle,
    };
    Some((LoadedWeaponMesh { mesh: meshes.add(mesh), material: mat }, entry))
}

/// Load any available sculpted weapon overrides once at `Startup`.
pub fn load_weapon_assets(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    profile: Option<Res<ProfileStore>>,
    render: Option<Res<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>>,
) {
    let quality = live_settings(profile.as_deref()).texture_quality;
    let mut bank = SculptedWeaponAssets { applied: quality, ..default() };
    if procedural_forced() {
        commands.insert_resource(bank);
        return;
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    if let Ok(dir_str) = std::env::var(WEAPON_MESH_DIR_ENV) {
        let dir_str = dir_str.trim();
        if !dir_str.is_empty() {
            let dir = std::path::Path::new(dir_str);
            for w in Weapon::ALL {
                let slug = weapon_slug(w);
                let mesh_path = dir.join(format!("{slug}.smesh"));
                if let Ok(mesh_bytes) = std::fs::read(&mesh_path)
                    && let Some(albedo_bytes) = read_tex_file(dir, &format!("{slug}_albedo"))
                {
                    let em_bytes = read_tex_file(dir, &format!("{slug}_emissive"));
                    if let Some((loaded, entry)) = build_weapon_mesh(
                        w,
                        quality,
                        &mesh_bytes,
                        &albedo_bytes,
                        em_bytes.as_deref(),
                        &mut meshes,
                        &mut materials,
                        &mut images,
                    ) {
                        info!(
                            "weapon_meshes: loaded sculpted {slug} from {} (quality={:?}, cap={}px)",
                            mesh_path.display(),
                            quality,
                            quality.weapon_max_dim()
                        );
                        bank.models[w.index()] = Some(loaded);
                        bank.tex_entries.push(entry);
                    }
                }
            }
        }
    }

    // The headless simulation has no render assets and uses the procedural rig.
    if render.is_some() {
        for w in Weapon::ALL {
            if bank.get(w).is_some() {
                continue;
            }
            let (mesh, albedo, glow) = crate::embedded::viewmodel(w);
            if let Some((model, entry)) = build_weapon_mesh(
                w, quality, mesh, albedo, Some(glow), &mut meshes, &mut materials, &mut images,
            ) {
                bank.models[w.index()] = Some(model);
                bank.tex_entries.push(entry);
            }
        }
    }
    commands.insert_resource(bank);
}

/// Live system: rebuild sculpted weapon viewmodel textures in-place when
/// [`UserSettings::texture_quality`] changes in `Settings -> Graphics`.
pub fn sync_weapon_texture_quality(
    profile: Option<Res<ProfileStore>>,
    mut bank: ResMut<SculptedWeaponAssets>,
    mut images: ResMut<Assets<Image>>,
) {
    if bank.tex_entries.is_empty() {
        return;
    }
    let want = live_settings(profile.as_deref()).texture_quality;
    if want == bank.applied {
        return;
    }
    let cap = want.weapon_max_dim();
    for entry in &bank.tex_entries {
        if let Some(new_img) = rgba_to_uv_image_mipmapped(&entry.albedo_rgba, entry.src_side, cap, entry.linear)
            && let Some(mut slot) = images.get_mut(&entry.albedo_handle)
        {
            *slot = new_img;
        }
    }
    bank.applied = want;
}
