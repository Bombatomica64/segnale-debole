//! Runtime patch of Bevy's PBR lighting shader.
//!
//! Every lit fragment loops all point lights assigned to its cluster. Cluster
//! assignment is conservative, so many of those lights are past their range at
//! the fragment: their range falloff is exactly zero and Bevy still evaluates
//! the full BRDF before multiplying it by that zero. The patch returns early in
//! `point_light` once the attenuation is zero, which skips the work without
//! changing the result (spot lights reuse `point_light` and multiply it).
//!
//! The patch is applied to the loaded `Shader` asset, so pipelines pick it up
//! through the normal shader-change path. If a Bevy upgrade changes the anchor
//! line, the shader is left untouched and a warning is logged.

use bevy::prelude::*;
use bevy::shader::{Shader, Source};

/// Embedded asset path of Bevy's point / spot / directional lighting module.
pub const PBR_LIGHTING_PATH: &str = "embedded://bevy_pbr/render/pbr_lighting.wesl";

const ANCHOR: &str = "    let rangeAttenuation = getDistanceAttenuation(distance_square, (*light).color_inverse_square_range.w);\n";
const EARLY_OUT: &str = "    // segnale_debole: out of range, everything below is scaled by zero.\n    if rangeAttenuation == 0.0 {\n        return vec3<f32>(0.0);\n    }\n";

/// `source` with the early return inserted after the range attenuation of
/// `point_light`, or `None` if the anchor is missing or not unique.
pub fn patch_point_light(source: &str) -> Option<String> {
    if source.matches(ANCHOR).count() != 1 || source.contains(EARLY_OUT) {
        return None;
    }
    Some(source.replacen(ANCHOR, &format!("{ANCHOR}{EARLY_OUT}"), 1))
}

#[derive(Resource)]
struct PbrLightingShader {
    handle: Handle<Shader>,
    done: bool,
}

/// Patches [`PBR_LIGHTING_PATH`] once it is loaded.
pub struct ShaderPatchPlugin;

impl Plugin for ShaderPatchPlugin {
    fn build(&self, app: &mut App) {
        let Some(server) = app.world().get_resource::<AssetServer>() else { return };
        let handle = server.load(PBR_LIGHTING_PATH);
        app.insert_resource(PbrLightingShader { handle, done: false })
            .add_systems(Update, apply_patch.run_if(|s: Res<PbrLightingShader>| !s.done));
    }
}

fn apply_patch(mut state: ResMut<PbrLightingShader>, shaders: Option<ResMut<Assets<Shader>>>) {
    let Some(mut shaders) = shaders else {
        state.done = true;
        return;
    };
    let Some(shader) = shaders.get(&state.handle) else { return };
    state.done = true;
    let patched = match &shader.source {
        Source::Wesl(src) => patch_point_light(src),
        _ => None,
    };
    let Some(patched) = patched else {
        warn!("shader_patch: point_light anchor not found in {PBR_LIGHTING_PATH}; lighting left unpatched");
        return;
    };
    let mut shader = shader.clone();
    shader.source = Source::Wesl(patched.into());
    let id = state.handle.id();
    if shaders.insert(id, shader).is_ok() {
        info!("shader_patch: point_light skips out-of-range lights");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "fn point_light() -> vec3<f32> {\n    let distance = sqrt(distance_square);\n    let rangeAttenuation = getDistanceAttenuation(distance_square, (*light).color_inverse_square_range.w);\n\n    // Base layer\n    return x * rangeAttenuation;\n}\n";

    #[test]
    fn inserts_early_return_after_attenuation() {
        let patched = patch_point_light(SAMPLE).expect("anchor present");
        let at = patched.find(ANCHOR).unwrap() + ANCHOR.len();
        assert!(patched[at..].starts_with(EARLY_OUT));
        assert_eq!(patched.len(), SAMPLE.len() + EARLY_OUT.len());
    }

    #[test]
    fn leaves_unknown_or_patched_sources_alone() {
        assert_eq!(patch_point_light("fn point_light() {}"), None);
        let twice = format!("{SAMPLE}{SAMPLE}");
        assert_eq!(patch_point_light(&twice), None);
        assert_eq!(patch_point_light(&patch_point_light(SAMPLE).unwrap()), None);
    }

    /// The anchor must match the `bevy_pbr` this crate is locked to, or the
    /// patch silently stops applying after a Bevy upgrade.
    #[test]
    fn anchor_matches_locked_bevy_pbr() {
        // Patched in from `vendor/` (`[patch.crates-io]`): cargo never fetches the registry copy.
        let vendored = concat!(env!("CARGO_MANIFEST_DIR"), "/vendor/bevy_pbr/src/render/pbr_lighting.wesl");
        if let Ok(source) = std::fs::read_to_string(vendored) {
            assert!(patch_point_light(&source).is_some(), "vendored bevy_pbr: point_light anchor changed");
            return;
        }
        let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.lock")).expect("Cargo.lock");
        let version = lock
            .split("[[package]]")
            .find(|p| p.contains("name = \"bevy_pbr\""))
            .and_then(|p| p.lines().find_map(|l| l.strip_prefix("version = \"")))
            .map(|v| v.trim_end_matches('"').to_owned())
            .expect("bevy_pbr in Cargo.lock");
        let home = std::env::var_os("CARGO_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".cargo")))
            .expect("CARGO_HOME or HOME");
        let registries = std::fs::read_dir(home.join("registry/src")).expect("cargo registry sources");
        let source = registries
            .filter_map(Result::ok)
            .find_map(|r| std::fs::read_to_string(r.path().join(format!("bevy_pbr-{version}/src/render/pbr_lighting.wesl"))).ok())
            .expect("bevy_pbr sources in the cargo registry");
        assert!(patch_point_light(&source).is_some(), "bevy_pbr {version}: point_light anchor changed");
    }
}
