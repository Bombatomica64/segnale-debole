//! Runtime patches of Bevy's embedded PBR and tonemapping shaders.
//!
//! Segnale Debole's raster renderer uses a strict subset of Bevy's PBR feature
//! set: unshadowed zero-radius point lights and one directional light, linear
//! distance fog, no spot/rect lights, no clustered decals, no transmission, and
//! no normal/metallic-roughness/occlusion textures. Stock Bevy compiles all of
//! those branches into the forward fragment shader anyway, inflating GPU
//! register pressure (especially on tiled mobile GPUs) and executing redundant
//! work on every fragment.
//!
//! When ray tracing (Solari) is inactive, [`ShaderPatchPlugin`] patches five
//! embedded WESL modules once at startup (`pbr_lighting.wesl` plus the four
//! lean modules below; disable the lean four with `SEGNALE_NO_LEAN_PBR=1` on
//! native builds for A/B comparison):
//!
//! 1. `pbr.wesl`: skips `apply_decals(&pbr_input)` (zero clustered decals ->
//!    eliminates a redundant cluster lookup, 3rd normal normalize, and decal
//!    texture-array bindings on every fragment including unlit surfaces).
//! 2. `pbr_fragment.wesl`: caches `material_indices[slot].material` once,
//!    skips unused material fields and the 4×4 `transpose(world_from_local)`
//!    thickness transform, skips UV transforms on untextured materials, and
//!    drops dead metallic-roughness / occlusion texture branches.
//! 3. `pbr_functions.wesl`: replaces `apply_pbr_lighting` with a register-lean
//!    inlined equivalent (early-out on zero range attenuation and `NdotL <= 0`
//!    before `inverseSqrt`, hoisted `F0` / `f90` / multiscatter / `lambda_v` /
//!    `(1 - NdotV)^5`, exact `F_AB(1.0, NdotV)` ambient reuse with zero extra
//!    `exp2`, `cluster_dimensions.w > 1u` guard skipping `log(-view_z)` on the
//!    single-cluster viewmodel overlay camera, no dead shadow/spot/rect code);
//!    optimizes `apply_fog` (early-out within linear fog start distance, drops
//!    dead shadow cascade transforms, uses repeated squaring for exponent 20);
//!    and replaces the 6× `pow()` in `DEBAND_DITHER` with 3× `sqrt()`.
//! 4. `tonemapping.wesl`: skips `powsafe(vec3(2.0), exposure)` when exposure is
//!    zero (the default) and uses scalar `exp2` otherwise.
//!
//! Every patch checks a unique anchor in the upstream shader so a Bevy upgrade
//! that changes any anchor logs a warning and leaves that module untouched.

use bevy::prelude::*;
use bevy::shader::{Shader, Source};

/// Embedded asset path of Bevy's point / spot / directional lighting module.
pub const PBR_LIGHTING_PATH: &str = "embedded://bevy_pbr/render/pbr_lighting.wesl";
/// Embedded asset path of Bevy's forward PBR entry shader.
pub const PBR_PATH: &str = "embedded://bevy_pbr/render/pbr.wesl";
/// Embedded asset path of Bevy's StandardMaterial fragment input builder.
pub const PBR_FRAGMENT_PATH: &str = "embedded://bevy_pbr/render/pbr_fragment.wesl";
/// Embedded asset path of Bevy's PBR lighting, fog, and post-lighting module.
pub const PBR_FUNCTIONS_PATH: &str = "embedded://bevy_pbr/render/pbr_functions.wesl";
/// Embedded asset path of Bevy's tonemapping module.
pub const TONEMAPPING_PATH: &str = "embedded://bevy_core_pipeline/tonemapping.wesl";
/// Embedded asset path of Bevy's irradiance-volume ambient-cube module.
pub const IRRADIANCE_VOLUME_PATH: &str = "embedded://bevy_pbr/light_probe/irradiance_volume.wesl";

/// Native A/B switch: `SEGNALE_NO_LEAN_PBR=1` falls back to the v1.5.0
/// `point_light` early-out only.
pub const NO_LEAN_PBR_ENV: &str = "SEGNALE_NO_LEAN_PBR";

const ANCHOR: &str = "    let rangeAttenuation = getDistanceAttenuation(distance_square, (*light).color_inverse_square_range.w);\n";
const EARLY_OUT: &str = "    // segnale_debole: out of range, everything below is scaled by zero.\n    if rangeAttenuation == 0.0 {\n        return vec3<f32>(0.0);\n    }\n";

const PBR_DECALS_ANCHOR: &str = "    // clustered decals\n    apply_decals(&pbr_input);\n";
const PBR_DECALS_REPL: &str = "    // segnale_debole: no clustered decals in game; skip redundant cluster lookup.\n";

const FRAG_START_ANCHOR: &str = "fn pbr_input_from_standard_material(\n";
const FRAG_MARKER: &str = "// segnale_debole: lean pbr_input_from_standard_material";

const FNS_LIGHTING_START: &str = "@if(!PREPASS_FRAGMENT)\nfn apply_pbr_lighting(\n";
const FNS_LIGHTING_END: &str = "\n@if(DISTANCE_FOG)\nfn apply_fog(";
const FNS_FOG_ANCHOR: &str = "    let distance = length(view_to_world);\n\n    // Calculate view_z for shadow cascade selection\n    let view_pos = view_transformations::position_world_to_view(fragment_world_position);\n    let view_z = view_pos.z;\n\n    // Approximate surface normal using view direction for shadow sampling\n    let view_direction_normal = normalize(-view_to_world);\n    let fragment_world_position_vec4 = vec4<f32>(fragment_world_position, 1.0);\n\n    var scattering = vec3<f32>(0.0);\n    if fog_params.directional_light_color.a > 0.0 {\n        let view_to_world_normalized = view_to_world / distance;\n        let n_directional_lights = view_bindings::lights.n_directional_lights;\n        for (var i: u32 = 0u; i < n_directional_lights; i = i + 1u) {\n            let light = view_bindings::lights.directional_lights[i];\n            let scattering_contribution = pow(\n                max(\n                    dot(view_to_world_normalized, light.direction_to_light),\n                    0.0\n                ),\n                fog_params.directional_light_exponent\n            ) * light.color.rgb * view_bindings::view.exposure;\n\n            // Sample shadow map to attenuate inscattering in shadowed areas\n            var shadow: f32 = 1.0;\n            if ((light.flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u) {\n                shadow = shadows::fetch_directional_shadow(i, fragment_world_position_vec4, view_direction_normal, view_z, frag_coord_xy);\n            }\n            scattering += scattering_contribution * shadow;\n        }\n    }\n";
const FNS_DEBAND_ANCHOR: &str = "    var output_rgb = output_color.rgb;\n    output_rgb = powsafe(output_rgb, 1.0 / 2.2);\n    output_rgb += screen_space_dither(pbr_input.frag_coord.xy);\n    // This conversion back to linear space is required because our output texture format is\n    // SRGB; the GPU will assume our output is linear and will apply an SRGB conversion.\n    output_rgb = powsafe(output_rgb, 2.2);\n    output_color = vec4(output_rgb, output_color.a);\n";

const TONEMAP_EXPOSURE_ANCHOR: &str = "    color = color * powsafe(vec3(2.0), color_grading.exposure);\n";
const TONEMAP_EXPOSURE_REPL: &str = "    if color_grading.exposure != 0.0 {\n        color = color * exp2(color_grading.exposure);\n    }\n";

const IRRADIANCE_ANCHOR: &str = "        let atlas_resolution = vec3<f32>(textureDimensions(irradiance_volume_texture));\n        let resolution = vec3<f32>(textureDimensions(irradiance_volume_texture) / vec3(1u, 2u, 3u));\n\n        // Make sure to clamp to the edges to avoid texture bleed.\n        var unit_pos = (query_result.light_from_world * vec4(world_position, 1.0f)).xyz;\n        let stp = clamp((unit_pos + 0.5) * resolution, vec3(0.5f), resolution - vec3(0.5f));\n        let uvw = stp / atlas_resolution;\n\n        // The bottom half of each cube slice is the negative part, so choose it if applicable on each\n        // slice.\n        let neg_offset = select(vec3(0.0f), vec3(0.5f), N < vec3(0.0f));\n\n        let uvw_x = uvw + vec3(0.0f, neg_offset.x, 0.0f);\n        let uvw_y = uvw + vec3(0.0f, neg_offset.y, 1.0f / 3.0f);\n        let uvw_z = uvw + vec3(0.0f, neg_offset.z, 2.0f / 3.0f);\n\n        let rgb_x = textureSampleLevel(irradiance_volume_texture, irradiance_volume_sampler, uvw_x, 0.0).rgb;\n        let rgb_y = textureSampleLevel(irradiance_volume_texture, irradiance_volume_sampler, uvw_y, 0.0).rgb;\n        let rgb_z = textureSampleLevel(irradiance_volume_texture, irradiance_volume_sampler, uvw_z, 0.0).rgb;\n\n        // Use Valve's formula to sample.\n        let NN = N * N;\n        total_irradiance += (rgb_x * NN.x + rgb_y * NN.y + rgb_z * NN.z) * query_result.intensity *\n            query_result.weight;\n";
const IRRADIANCE_REPL: &str = "        // segnale_debole: hoist textureDimensions and skip zero-weight axes (~66% fewer 3D texture fetches on axis-aligned level geometry).\n        let dims = textureDimensions(irradiance_volume_texture);\n        let atlas_resolution = vec3<f32>(dims);\n        let resolution = vec3<f32>(dims / vec3(1u, 2u, 3u));\n\n        var unit_pos = (query_result.light_from_world * vec4(world_position, 1.0f)).xyz;\n        let stp = clamp((unit_pos + 0.5) * resolution, vec3(0.5f), resolution - vec3(0.5f));\n        let uvw = stp / atlas_resolution;\n\n        let neg_offset = select(vec3(0.0f), vec3(0.5f), N < vec3(0.0f));\n        let NN = N * N;\n        var sample_rgb = vec3<f32>(0.0);\n        if NN.x > 1e-4 {\n            let uvw_x = uvw + vec3(0.0f, neg_offset.x, 0.0f);\n            sample_rgb += textureSampleLevel(irradiance_volume_texture, irradiance_volume_sampler, uvw_x, 0.0).rgb * NN.x;\n        }\n        if NN.y > 1e-4 {\n            let uvw_y = uvw + vec3(0.0f, neg_offset.y, 1.0f / 3.0f);\n            sample_rgb += textureSampleLevel(irradiance_volume_texture, irradiance_volume_sampler, uvw_y, 0.0).rgb * NN.y;\n        }\n        if NN.z > 1e-4 {\n            let uvw_z = uvw + vec3(0.0f, neg_offset.z, 2.0f / 3.0f);\n            sample_rgb += textureSampleLevel(irradiance_volume_texture, irradiance_volume_sampler, uvw_z, 0.0).rgb * NN.z;\n        }\n        total_irradiance += sample_rgb * query_result.intensity * query_result.weight;\n";

fn replace_once(src: &str, target: &str, replacement: &str) -> Option<String> {
    if src.matches(target).count() != 1 || src.contains(replacement) {
        return None;
    }
    Some(src.replacen(target, replacement, 1))
}

/// `source` with the early return inserted after the range attenuation of
/// `point_light`, or `None` if the anchor is missing or not unique.
pub fn patch_point_light(source: &str) -> Option<String> {
    if source.matches(ANCHOR).count() != 1 || source.contains(EARLY_OUT) {
        return None;
    }
    Some(source.replacen(ANCHOR, &format!("{ANCHOR}{EARLY_OUT}"), 1))
}

/// `pbr.wesl` without the unused `apply_decals(&pbr_input)` call.
pub fn patch_pbr_lean(source: &str) -> Option<String> {
    replace_once(source, PBR_DECALS_ANCHOR, PBR_DECALS_REPL)
}

/// `pbr_fragment.wesl` with single-indirection bindless material loads and
/// unused material / texture branches removed.
pub fn patch_pbr_fragment_lean(source: &str) -> Option<String> {
    if source.matches(FRAG_START_ANCHOR).count() != 1 || source.contains(FRAG_MARKER) {
        return None;
    }
    let i = source.find(FRAG_START_ANCHOR)?;
    let prefix = &source[..i];
    let body = r#"// segnale_debole: lean pbr_input_from_standard_material
fn pbr_input_from_standard_material(
    in: VertexOutput,
    is_front: bool,
) -> pbr_types::PbrInput {
@if(MESHLET_MESH_MATERIAL_PASS)
    let slot = in.material_bind_group_slot;
@else
    let slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
@if(BINDLESS)
    let mat_idx = material_indices[slot].material;
@if(BINDLESS)
    let flags = pbr_bindings::material_array[mat_idx].flags;
@else
    let flags = pbr_bindings::material.flags;
@if(BINDLESS)
    let base_color = pbr_bindings::material_array[mat_idx].base_color;
@else
    let base_color = pbr_bindings::material.base_color;

    let double_sided = (flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
    var pbr_input: pbr_types::PbrInput = pbr_input_from_vertex_output(in, is_front, double_sided);
    pbr_input.material.flags = flags;
    pbr_input.material.base_color *= base_color;

@if(VERTEX_UVS && VERTEX_UVS_A) {
    let has_base_tex = (flags & pbr_types::STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT) != 0u;
    let has_emissive_tex = (flags & pbr_types::STANDARD_MATERIAL_FLAGS_EMISSIVE_TEXTURE_BIT) != 0u;
    if has_base_tex || has_emissive_tex {
@if(BINDLESS)
        let uv_transform = pbr_bindings::material_array[mat_idx].uv_transform;
@else
        let uv_transform = pbr_bindings::material.uv_transform;
        let uv = (uv_transform * vec3(in.uv, 1.0)).xy;
        if has_base_tex {
@if(BINDLESS)
            let texture = bindless_textures_2d[material_indices[slot].base_color_texture];
@else
            let texture = pbr_bindings::base_color_texture;
@if(BINDLESS)
            let sampler_ = bindless_samplers_filtering[material_indices[slot].base_color_sampler];
@else
            let sampler_ = pbr_bindings::base_color_sampler;
            pbr_input.material.base_color *= textureSampleBias(texture, sampler_, uv, view.mip_bias);
        }
        if ((flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u) {
@if(BINDLESS)
            var emissive = pbr_bindings::material_array[mat_idx].emissive;
@else
            var emissive = pbr_bindings::material.emissive;
            if has_emissive_tex {
@if(BINDLESS)
                let texture = bindless_textures_2d[material_indices[slot].emissive_texture];
@else
                let texture = pbr_bindings::emissive_texture;
@if(BINDLESS)
                let sampler_ = bindless_samplers_filtering[material_indices[slot].emissive_sampler];
@else
                let sampler_ = pbr_bindings::emissive_sampler;
                emissive = vec4<f32>(emissive.rgb * textureSampleBias(texture, sampler_, uv, view.mip_bias).rgb, emissive.a);
            }
            pbr_input.material.emissive = emissive;
        }
    } else if ((flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u) {
@if(BINDLESS)
        pbr_input.material.emissive = pbr_bindings::material_array[mat_idx].emissive;
@else
        pbr_input.material.emissive = pbr_bindings::material.emissive;
    }
}
@else {
    if ((flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u) {
@if(BINDLESS)
        pbr_input.material.emissive = pbr_bindings::material_array[mat_idx].emissive;
@else
        pbr_input.material.emissive = pbr_bindings::material.emissive;
    }
}

    if ((flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u) {
@if(BINDLESS) {
        pbr_input.material.reflectance = pbr_bindings::material_array[mat_idx].reflectance;
        pbr_input.material.metallic = pbr_bindings::material_array[mat_idx].metallic;
        pbr_input.material.perceptual_roughness = pbr_bindings::material_array[mat_idx].perceptual_roughness;
}
@else {
        pbr_input.material.reflectance = pbr_bindings::material.reflectance;
        pbr_input.material.metallic = pbr_bindings::material.metallic;
        pbr_input.material.perceptual_roughness = pbr_bindings::material.perceptual_roughness;
}
    }
    return pbr_input;
}
"#;
    Some(format!("{prefix}{body}"))
}

/// `pbr_functions.wesl` with register-minimal inlined forward PBR, fast linear
/// fog, and 3× `sqrt` debanding (replacing 6× `pow`).
pub fn patch_pbr_functions_lean(source: &str) -> Option<String> {
    if source.matches(FNS_LIGHTING_START).count() != 1 || source.matches(FNS_LIGHTING_END).count() != 1 {
        return None;
    }
    let i = source.find(FNS_LIGHTING_START)?;
    let j = source.find(FNS_LIGHTING_END)?;
    if j <= i {
        return None;
    }
    let lean_lighting = r#"@if(!PREPASS_FRAGMENT)
fn apply_pbr_lighting(
    in: pbr_types::PbrInput,
) -> vec4<f32> {
    let base_color = in.material.base_color;
    let metallic = in.material.metallic;
    let perceptual_roughness = in.material.perceptual_roughness;
    let N = in.N;
    let V = in.V;
    let P = in.world_position.xyz;
    let NdotV = max(dot(N, V), 0.0001);

    let diffuse_color = base_color.rgb * (1.0 - metallic);
    let F0_dielectric = calculate_F0_dielectric(in.material.reflectance);
    let F0 = mix(F0_dielectric, base_color.rgb, metallic);
    let f90 = saturate(dot(F0, vec3<f32>(50.0 * 0.33)));
    let F_ab = lighting::F_AB(perceptual_roughness, NdotV);

    var cluster_index: u32 = 0u;
    if view_bindings::lights.cluster_dimensions.w > 1u {
        let view_z = dot(vec4<f32>(
            view_bindings::view.view_from_world[0].z,
            view_bindings::view.view_from_world[1].z,
            view_bindings::view.view_from_world[2].z,
            view_bindings::view.view_from_world[3].z
        ), in.world_position);
        cluster_index = clustering::view_fragment_cluster_index(in.frag_coord.xy, view_z, in.is_orthographic);
    }
    var clusterable_object_index_ranges =
        clustering::unpack_clusterable_object_index_ranges(cluster_index);

    var direct_diffuse = vec3<f32>(0.0);
    var direct_specular = vec3<f32>(0.0);
    let pt_start = clusterable_object_index_ranges.first_point_light_index_offset;
    let pt_end = clusterable_object_index_ranges.first_spot_light_index_offset;
    let n_directional_lights = view_bindings::lights.n_directional_lights;

    // Defer roughness / sqrt(lambda_v) / nv5 / multiscatter until a direct light can hit.
    var has_dir_hit = false;
    for (var i: u32 = 0u; i < n_directional_lights; i = i + 1u) {
        if dot(N, view_bindings::lights.directional_lights[i].direction_to_light.xyz) > 0.0 {
            has_dir_hit = true;
            break;
        }
    }

    if pt_start < pt_end || has_dir_hit {
        let roughness = lighting::perceptualRoughnessToRoughness(perceptual_roughness);
        let a2 = roughness * roughness;
        let lambda_v_term = sqrt((NdotV - a2 * NdotV) * NdotV + a2);
        let one_minus_nv = 1.0 - NdotV;
        let nv2 = one_minus_nv * one_minus_nv;
        let nv5 = nv2 * nv2 * one_minus_nv;

        // Point lights (direct, unshadowed, zero-radius)
        for (var i: u32 = pt_start; i < pt_end; i = i + 1u) {
            let light_id = clustering::get_clusterable_object_id(i);
            let light = &view_bindings::clustered_lights.data[light_id];
            let light_to_frag = (*light).position_radius.xyz - P;
            let distance_square = dot(light_to_frag, light_to_frag);
            let rangeAttenuation = lighting::getDistanceAttenuation(distance_square, (*light).color_inverse_square_range.w);
            if rangeAttenuation == 0.0 {
                continue;
            }
            let inv_dist = inverseSqrt(max(distance_square, 1e-12));
            let L = light_to_frag * inv_dist;
            let NdotL = dot(N, L);
            if NdotL <= 0.0 {
                continue;
            }
            let H = normalize(L + V);
            let NdotH = saturate(dot(N, H));
            let LdotH = saturate(dot(L, H));
            let light_energy = (*light).color_inverse_square_range.rgb * (rangeAttenuation * NdotL);

            let one_m_nh2 = 1.0 - NdotH * NdotH;
            let a_nh = NdotH * roughness;
            let k = roughness / (one_m_nh2 + a_nh * a_nh);
            let D = k * k * (1.0 / 3.14159265359);
            let lambdaV = NdotL * lambda_v_term;
            let lambdaL = NdotV * sqrt((NdotL - a2 * NdotL) * NdotL + a2);
            let Vis = 0.5 / (lambdaV + lambdaL);
            let olh = 1.0 - LdotH;
            let olh2 = olh * olh;
            let F = F0 + (f90 - F0) * (olh2 * olh2 * olh);
            direct_specular += (D * Vis) * F * light_energy;

            let b_f90 = 0.5 + 2.0 * roughness * LdotH * LdotH;
            let onl = 1.0 - NdotL;
            let onl2 = onl * onl;
            let lightScatter = 1.0 + (b_f90 - 1.0) * (onl2 * onl2 * onl);
            let viewScatter = 1.0 + (b_f90 - 1.0) * nv5;
            direct_diffuse += (lightScatter * viewScatter * (1.0 / 3.14159265359)) * light_energy;
        }

        // Directional lights (direct, unshadowed)
        if has_dir_hit {
            for (var i: u32 = 0u; i < n_directional_lights; i = i + 1u) {
                let light = &view_bindings::lights.directional_lights[i];
                let L = (*light).direction_to_light.xyz;
                let NdotL = dot(N, L);
                if NdotL <= 0.0 {
                    continue;
                }
                let H = normalize(L + V);
                let NdotH = saturate(dot(N, H));
                let LdotH = saturate(dot(L, H));
                let light_energy = (*light).color.rgb * NdotL;

                let one_m_nh2 = 1.0 - NdotH * NdotH;
                let a_nh = NdotH * roughness;
                let k = roughness / (one_m_nh2 + a_nh * a_nh);
                let D = k * k * (1.0 / 3.14159265359);
                let lambdaV = NdotL * lambda_v_term;
                let lambdaL = NdotV * sqrt((NdotL - a2 * NdotL) * NdotL + a2);
                let Vis = 0.5 / (lambdaV + lambdaL);
                let olh = 1.0 - LdotH;
                let olh2 = olh * olh;
                let F = F0 + (f90 - F0) * (olh2 * olh2 * olh);
                direct_specular += (D * Vis) * F * light_energy;

                let b_f90 = 0.5 + 2.0 * roughness * LdotH * LdotH;
                let onl = 1.0 - NdotL;
                let onl2 = onl * onl;
                let lightScatter = 1.0 + (b_f90 - 1.0) * (onl2 * onl2 * onl);
                let viewScatter = 1.0 + (b_f90 - 1.0) * nv5;
                direct_diffuse += (lightScatter * viewScatter * (1.0 / 3.14159265359)) * light_energy;
            }
        }
    }

    var direct_light = vec3<f32>(0.0);
    if dot(direct_diffuse + direct_specular, vec3<f32>(1.0)) > 0.0 {
        let multiscatter = 1.0 + F0 * (1.0 / (F_ab.x + F_ab.y) - 1.0);
        direct_light = diffuse_color * direct_diffuse + multiscatter * direct_specular;
    }

    // Exact reuse of F_ab and compile-time F_AB(1.0, NdotV) = (0.4524, 0.00005).
    let diffuse_ambient = diffuse_color * 0.4524 + vec3<f32>(0.00005);
    let specular_ambient = F0 * F_ab.x + F_ab.y;
    var ambient_color = view_bindings::lights.ambient_color.rgb;
    // Baked level light (`baked_light.rs`): lamp light with shadows plus
    // occluded ambient, in ambient-color units (the volume's intensity is the
    // 0.4524 diffuse scale, divided back out here). Sampled half a voxel off
    // the surface so the voxels behind it never darken it. Outside the
    // volume (zero) the flat ambient color stays.
@if(IRRADIANCE_VOLUME) {
    if view_bindings::lights.cluster_dimensions.w > 1u {
        let baked = irradiance_volume::irradiance_volume_light(P + N * 0.5, N, &clusterable_object_index_ranges);
        if dot(baked, vec3<f32>(1.0)) > 0.0 {
            ambient_color = baked * (1.0 / 0.4524);
        }
    }
}
    let indirect_light = (diffuse_ambient + specular_ambient * f90) * ambient_color;

    let emissive = in.material.emissive;
    let emissive_light = emissive.rgb * base_color.a * mix(1.0, view_bindings::view.exposure, emissive.a);

    return vec4<f32>(
        view_bindings::view.exposure * (direct_light + indirect_light) + emissive_light,
        base_color.a
    );
}
"#;
    let fog_repl = r#"    let dist_sq = dot(view_to_world, view_to_world);
    if fog_params.mode == mesh_view_types::FOG_MODE_LINEAR {
        let start = fog_params.be.x;
        if dist_sq <= start * start {
            return input_color;
        }
    }
    let distance = sqrt(dist_sq);

    var scattering = vec3<f32>(0.0);
    if fog_params.directional_light_color.a > 0.0 {
        let view_to_world_normalized = view_to_world / distance;
        let n_directional_lights = view_bindings::lights.n_directional_lights;
        for (var i: u32 = 0u; i < n_directional_lights; i = i + 1u) {
            let light = view_bindings::lights.directional_lights[i];
            let cos_a = max(dot(view_to_world_normalized, light.direction_to_light), 0.0);
            var scatter_pow: f32;
            if fog_params.directional_light_exponent == 20.0 {
                let c2 = cos_a * cos_a;
                let c4 = c2 * c2;
                let c8 = c4 * c4;
                scatter_pow = c8 * c8 * c4;
            } else {
                scatter_pow = pow(cos_a, fog_params.directional_light_exponent);
            }
            scattering += scatter_pow * light.color.rgb * view_bindings::view.exposure;
        }
    }
"#;
    // Uses gamma 2.0 (`sqrt(x)^2 == x`) instead of stock 2.2: preserves the
    // non-negative base color and shifts only the sub-LSB dither curve
    // (measured 4K RMSE ~5e-4).
    let deband_repl = r#"    let g = sqrt(max(output_color.rgb, vec3<f32>(0.0)));
    let gd = max(g + screen_space_dither(pbr_input.frag_coord.xy), vec3<f32>(0.0));
    output_color = vec4(gd * gd, output_color.a);
"#;
    let s = format!("{}{lean_lighting}{}", &source[..i], &source[j..]);
    let s = replace_once(&s, FNS_FOG_ANCHOR, fog_repl)?;
    replace_once(&s, FNS_DEBAND_ANCHOR, deband_repl)
}

/// `tonemapping.wesl` without `powsafe(vec3(2.0), exposure)` when exposure is 0.
pub fn patch_tonemapping_lean(source: &str) -> Option<String> {
    replace_once(source, TONEMAP_EXPOSURE_ANCHOR, TONEMAP_EXPOSURE_REPL)
}

/// `irradiance_volume.wesl` skipping zero-weight ambient-cube 3D texture fetches.
pub fn patch_irradiance_volume_lean(source: &str) -> Option<String> {
    replace_once(source, IRRADIANCE_ANCHOR, IRRADIANCE_REPL)
}

/// `SEGNALE_NO_LEAN_PBR` value -> disabled (`1` / `true`).
pub fn lean_pbr_disabled_by_env(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some(v) if v == "1" || v.eq_ignore_ascii_case("true"))
}

fn lean_pbr_enabled_in_process() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        true
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        !lean_pbr_disabled_by_env(std::env::var(NO_LEAN_PBR_ENV).ok().as_deref())
    }
}

/// Maximum `Update` ticks [`ShaderPatchPlugin`] waits for an embedded shader
/// handle to load before warning and releasing [`ShaderPatchesReady`].
pub const MAX_PATCH_WAIT_FRAMES: u32 = 60;

/// Signals that [`ShaderPatchPlugin`] has finished patching (or timed out
/// waiting for) all expected embedded shaders, so boot pipeline warm-up never
/// compiles pipelines twice against unpatched then patched WESL.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShaderPatchesReady(pub bool);

struct ShaderSlot {
    handle: Handle<Shader>,
    path: &'static str,
    patch: fn(&str) -> Option<String>,
    lean_only: bool,
    done: bool,
    applied: bool,
}

#[derive(Resource)]
struct ShaderPatchState {
    slots: [ShaderSlot; 6],
    wait_frames: u32,
    done: bool,
}

/// Patches Bevy's embedded PBR and tonemapping shaders once loaded.
pub struct ShaderPatchPlugin;

impl Plugin for ShaderPatchPlugin {
    fn build(&self, app: &mut App) {
        let Some(server) = app.world().get_resource::<AssetServer>() else { return };
        let state = ShaderPatchState {
            slots: [
                ShaderSlot { handle: server.load(PBR_LIGHTING_PATH), path: PBR_LIGHTING_PATH, patch: patch_point_light, lean_only: false, done: false, applied: false },
                ShaderSlot { handle: server.load(PBR_PATH), path: PBR_PATH, patch: patch_pbr_lean, lean_only: true, done: false, applied: false },
                ShaderSlot { handle: server.load(PBR_FRAGMENT_PATH), path: PBR_FRAGMENT_PATH, patch: patch_pbr_fragment_lean, lean_only: true, done: false, applied: false },
                ShaderSlot { handle: server.load(PBR_FUNCTIONS_PATH), path: PBR_FUNCTIONS_PATH, patch: patch_pbr_functions_lean, lean_only: true, done: false, applied: false },
                ShaderSlot { handle: server.load(TONEMAPPING_PATH), path: TONEMAPPING_PATH, patch: patch_tonemapping_lean, lean_only: true, done: false, applied: false },
                ShaderSlot { handle: server.load(IRRADIANCE_VOLUME_PATH), path: IRRADIANCE_VOLUME_PATH, patch: patch_irradiance_volume_lean, lean_only: true, done: false, applied: false },
            ],
            wait_frames: 0,
            done: false,
        };
        app.insert_resource(ShaderPatchesReady(false))
            .insert_resource(state)
            .add_systems(Update, apply_patch.run_if(|s: Res<ShaderPatchState>| !s.done));
    }
}

fn patch_one(shaders: &mut Assets<Shader>, handle: &Handle<Shader>, patch: fn(&str) -> Option<String>, path: &str) -> bool {
    let Some(shader) = shaders.get(handle).cloned() else { return false };
    let patched = match &shader.source {
        Source::Wesl(src) => patch(src),
        _ => None,
    };
    let Some(patched) = patched else {
        warn!("shader_patch: anchor not found in {path}; left unpatched");
        return false;
    };
    let mut updated = shader;
    updated.source = Source::Wesl(patched.into());
    shaders.insert(handle.id(), updated).is_ok()
}

fn apply_patch(
    mut state: ResMut<ShaderPatchState>,
    mut ready: ResMut<ShaderPatchesReady>,
    shaders: Option<ResMut<Assets<Shader>>>,
    raytracing: Option<Res<crate::raytracing::RaytracingActive>>,
) {
    let Some(mut shaders) = shaders else {
        state.done = true;
        ready.0 = true;
        return;
    };
    let use_lean = lean_pbr_enabled_in_process() && !raytracing.is_some_and(|r| r.0);
    let mut pending = 0usize;
    for slot in &mut state.slots {
        if slot.done || (slot.lean_only && !use_lean) {
            slot.done = true;
            continue;
        }
        if shaders.get(&slot.handle).is_none() {
            pending += 1;
            continue;
        }
        slot.done = true;
        slot.applied = patch_one(&mut shaders, &slot.handle, slot.patch, slot.path);
        if !slot.lean_only && slot.applied {
            info!("shader_patch: point_light skips out-of-range lights");
        }
    }
    if pending > 0 {
        state.wait_frames += 1;
        if state.wait_frames < MAX_PATCH_WAIT_FRAMES {
            return;
        }
        let missing: Vec<&str> = state.slots.iter().filter(|s| !s.done).map(|s| s.path).collect();
        warn!("shader_patch: timed out after {} frames waiting for {missing:?}", state.wait_frames);
    }
    state.done = true;
    ready.0 = true;
    if use_lean && state.slots.iter().filter(|s| s.lean_only).all(|s| s.applied) {
        info!("shader_patch: lean forward PBR + fast fog/deband active");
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
        assert_eq!(patch_pbr_lean("fn fragment() {}"), None);
        assert_eq!(patch_pbr_fragment_lean("fn other() {}"), None);
        assert_eq!(patch_pbr_functions_lean("fn other() {}"), None);
        assert_eq!(patch_tonemapping_lean("fn tone_mapping() {}"), None);
        assert_eq!(patch_irradiance_volume_lean("fn irradiance_volume_light() {}"), None);
    }

    #[test]
    fn env_toggle_parses_disable_values() {
        assert!(!lean_pbr_disabled_by_env(None));
        assert!(!lean_pbr_disabled_by_env(Some("0")));
        assert!(lean_pbr_disabled_by_env(Some("1")));
        assert!(lean_pbr_disabled_by_env(Some("true")));
        assert!(lean_pbr_disabled_by_env(Some(" TRUE ")));
    }

    fn read_registry_shader(crate_name: &str, rel_path: &str) -> String {
        let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.lock")).expect("Cargo.lock");
        let needle = format!("name = \"{crate_name}\"");
        let version = lock
            .split("[[package]]")
            .find(|p| p.contains(&needle))
            .and_then(|p| p.lines().find_map(|l| l.strip_prefix("version = \"")))
            .map(|v| v.trim_end_matches('"').to_owned())
            .unwrap_or_else(|| panic!("{crate_name} in Cargo.lock"));
        let home = std::env::var_os("CARGO_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".cargo")))
            .expect("CARGO_HOME or HOME");
        let registries = std::fs::read_dir(home.join("registry/src")).expect("cargo registry sources");
        registries
            .filter_map(Result::ok)
            .find_map(|r| std::fs::read_to_string(r.path().join(format!("{crate_name}-{version}/{rel_path}"))).ok())
            .unwrap_or_else(|| panic!("{crate_name} {version} {rel_path} in cargo registry"))
    }

    fn read_bevy_pbr_shader(rel_path: &str) -> String {
        let vendored = format!("{}/vendor/bevy_pbr/{rel_path}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&vendored).unwrap_or_else(|_| read_registry_shader("bevy_pbr", rel_path))
    }

    /// Every anchor must match the locked `bevy_pbr` and `bevy_core_pipeline`
    /// shaders, or a Bevy upgrade would silently drop the optimization.
    #[test]
    fn anchors_match_locked_bevy_shaders() {
        let lighting = read_bevy_pbr_shader("src/render/pbr_lighting.wesl");
        assert!(patch_point_light(&lighting).is_some(), "pbr_lighting.wesl anchor changed");

        let pbr = read_bevy_pbr_shader("src/render/pbr.wesl");
        let pbr_patched = patch_pbr_lean(&pbr).expect("pbr.wesl anchor changed");
        assert!(patch_pbr_lean(&pbr_patched).is_none(), "pbr.wesl patch must be idempotent");

        let frag = read_bevy_pbr_shader("src/render/pbr_fragment.wesl");
        let frag_patched = patch_pbr_fragment_lean(&frag).expect("pbr_fragment.wesl anchor changed");
        assert!(patch_pbr_fragment_lean(&frag_patched).is_none(), "pbr_fragment.wesl patch must be idempotent");

        let fns = read_bevy_pbr_shader("src/render/pbr_functions.wesl");
        let fns_patched = patch_pbr_functions_lean(&fns).expect("pbr_functions.wesl anchor changed");
        assert!(patch_pbr_functions_lean(&fns_patched).is_none(), "pbr_functions.wesl patch must be idempotent");

        let tm = read_registry_shader("bevy_core_pipeline", "src/tonemapping.wesl");
        let tm_patched = patch_tonemapping_lean(&tm).expect("tonemapping.wesl anchor changed");
        assert!(patch_tonemapping_lean(&tm_patched).is_none(), "tonemapping.wesl patch must be idempotent");

        let irr = read_bevy_pbr_shader("src/light_probe/irradiance_volume.wesl");
        let irr_patched = patch_irradiance_volume_lean(&irr).expect("irradiance_volume.wesl anchor changed");
        assert!(patch_irradiance_volume_lean(&irr_patched).is_none(), "irradiance_volume.wesl patch must be idempotent");
    }

    #[test]
    fn independent_patching_and_missing_handle_timeout() {
        let mut app = App::new();
        app.init_resource::<Assets<Shader>>();
        let lighting_h = app.world_mut().resource_mut::<Assets<Shader>>().add(Shader {
            source: Source::Wesl(SAMPLE.into()),
            ..Shader::from_wgsl("", PBR_LIGHTING_PATH)
        });
        let missing = Handle::<Shader>::default();
        app.insert_resource(ShaderPatchesReady(false))
            .insert_resource(ShaderPatchState {
                slots: [
                    ShaderSlot { handle: lighting_h.clone(), path: PBR_LIGHTING_PATH, patch: patch_point_light, lean_only: false, done: false, applied: false },
                    ShaderSlot { handle: missing.clone(), path: PBR_PATH, patch: patch_pbr_lean, lean_only: true, done: false, applied: false },
                    ShaderSlot { handle: missing.clone(), path: PBR_FRAGMENT_PATH, patch: patch_pbr_fragment_lean, lean_only: true, done: false, applied: false },
                    ShaderSlot { handle: missing.clone(), path: PBR_FUNCTIONS_PATH, patch: patch_pbr_functions_lean, lean_only: true, done: false, applied: false },
                    ShaderSlot { handle: missing.clone(), path: TONEMAPPING_PATH, patch: patch_tonemapping_lean, lean_only: true, done: false, applied: false },
                    ShaderSlot { handle: missing, path: IRRADIANCE_VOLUME_PATH, patch: patch_irradiance_volume_lean, lean_only: true, done: false, applied: false },
                ],
                wait_frames: 0,
                done: false,
            })
            .add_systems(Update, apply_patch.run_if(|s: Res<ShaderPatchState>| !s.done));

        // First update patches `lighting_h` immediately even while the other handles never load.
        app.update();
        let patched_src = match &app.world().resource::<Assets<Shader>>().get(&lighting_h).unwrap().source {
            Source::Wesl(s) => s.as_ref(),
            _ => panic!("expected Wesl"),
        };
        assert!(patched_src.contains(EARLY_OUT), "loaded handle must patch without waiting on missing handles");
        assert!(!app.world().resource::<ShaderPatchesReady>().0);

        for _ in 1..MAX_PATCH_WAIT_FRAMES {
            app.update();
        }
        assert!(app.world().resource::<ShaderPatchesReady>().0, "must release ready after timeout");
        assert!(app.world().resource::<ShaderPatchState>().done);
    }
}
