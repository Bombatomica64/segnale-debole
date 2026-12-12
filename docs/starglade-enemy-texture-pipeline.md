# Starglade Asset Pipeline for Segnale Debole (3D Enemy Textures)

This document distills Kevin Ngo's **Starglade** asset pipeline ([`kevintngo/starglade`](https://github.com/kevintngo/starglade))—built around **Nano Banana 3 on fal**—and adapts its method to **Segnale Debole**'s 3D sculpted retro-shooter enemies while preserving Segnale Debole's own Mars-hell industrial visual style.

> **Goal:** adopt the **method** (style-key locking, deterministic OKLab palette cohesion, structured `/edit` & `/dense-perception` passes, reproducible Python post-processing, and tight engine asset contracts)—**not** Starglade's 2D twilight-jungle pixel-art look.

---

## 1. Starglade Method → Segnale Debole 3D Adaptation

Segnale Debole's 7 enemies (`src/enemies.rs`, `src/sculpt.rs`) are **multi-part sculpted 3D meshes** with articulated rigs (Milestones 15 & 36), rendered in Bevy `0.20.1` with a lean forward PBR shader (`src/shader_patch.rs`) and `ImageFilterMode::Nearest` + `ImageAddressMode::Repeat` textures tiled at `2×` over procedural UVs. Today, all 7 enemies share only five 64×64 procedural noise textures (`demon_hide`, `gunmetal_plate`, `obsidian_tech`, `hazard_stripe`, `engraved_gold`) tinted by `StandardMaterial::base_color`.

| # | Starglade Principle (2D Sprites) | Segnale Debole Adaptation (3D Enemy Textures) |
|---|---|---|
| **1. Single Style Key** | Pass one style key image in every call (`"match the style of image 1; do not copy its content"`). | Build **`art-src/style/style-key-segnale.png`** from Segnale Debole's own in-game enemy renders (`SEGNALE_MODEL_SHOTS`) + existing procedural material swatches. Pass it as `image_urls[0]` in every `/edit` call so Nano Banana 3 locks onto Segnale Debole's charred-Mars industrial-hell grit and texel density—never generic glossy sci-fi or 16-bit fantasy pixel art. |
| **2. Endpoints & Native 2K** | `google/nano-banana-3`, `/edit`, `/segment`, `/dense-perception`. Generate at native `2K` (`output_format: "png"`), ~40 s and ~$0.06/image. | Use `google/nano-banana-3/edit` (`resolution: "2K"`, `aspect_ratio: "1:1"`, `thinking_level: "high"`, `output_format: "png"`) for seamless enemy surface/material tiles, and `google/nano-banana-3/dense-perception` (`task: "surface_normals"`) for relief extraction. Use `background: "transparent"` + `/segment` only for isolated 2D decals/emblems/UI portraits (enemy surface tiles are opaque). |
| **3. Generate Large, Lock Palette in OKLab** | Model follows reference image density, ignoring density stated in text; snap down to a shared OKLab palette via script. | Generate at `2K`, downsample to crisp retro-3D texels (**`128×128`** default, or `64×64` for classic `TEX_SIZE` parity), and snap in **OKLab** to Segnale Debole's shared Mars-hell master palette (`art-src/style/palette-segnale.json`) using chroma-guarded coherent quantization so all 7 enemies read cohesively across all 5 floor themes (*Rust Bunker* → *Obsidian Core*). |
| **4. Seamless Tiling & UV Safety** | Sprites sit on a 2D pixel grid; flat decals must blend into ground. | 3D enemy parts tile textures via `ImageAddressMode::Repeat` (`uv_transform = 2×`). Prompt strictly for **orthographic, flat-lit, edge-to-edge tileable material textures** (no perspective, no directional cast shadows, no borders/text), then run an automated **toroidal wrap-seam blend + edge-delta check** in `tools/assets/postprocess.py`. |
| **5. Approved Sheet & Consistency** | One approved design sheet per unit + size chart for scale. | Define one **material spec & reference sheet per enemy** (see §2). Keep texel scale uniform across the roster (1 tile ≈ 0.5 m on demon skin/armor) and store every approved master in `art-src/enemies/<enemy>/` before packing to `assets/enemies/`. |
| **6. Cut-Outs & Engine Glows** | Use `/segment` for cut-outs; never bake wide soft glow halos (they posterize/drop alpha). Drive glows from engine lighting + emissive maps. | Never paint bloom halos into albedo. Extract crisp self-lit veins/vents/circuits into a dedicated **`_emissive`** map (pure black elsewhere) and let Bevy's HDR `emissive` + dynamic point lights / Solari emitters supply the glow. Keep **hit-flash / enrage / stun** states free of `emissive_texture` so full-body damage flashes stay readable (see §5). |
| **7. Normals (`/dense-perception`)** | Run `/dense-perception` (`surface_normals`), decode `n = (-v.x, v.y, v.z)`, pack `atlas_n.png`. | Segnale Debole's v1.6 lean PBR shader (`src/shader_patch.rs`) intentionally strips `normal_map_texture` (and `Cargo.toml` omits `bevy_mikktspace`, so `sculpt.rs` meshes carry no `ATTRIBUTE_TANGENT`). By default, we decode `/dense-perception` normals, archive `_normal.png` in `art-src/`, and bake subtle **direction-neutral curvature/cavity micro-AO** into the albedo (zero runtime shader cost!). §5 documents how to opt in to live tangent-space normals later if ever desired. |
| **8. Multi-Frame / Atlas Packing** | Magenta-background N-frame `/edit` strips + JSON atlas with anchors. | Enemy locomotion is already 3D-rigged (`RigPivot` limbs/jaws/dishes/cannons, Milestone 36), so enemies do **not** need sprite strips. Instead, pack enemy textures into a deterministic **`assets/enemies/manifest.json`** + raw `.rgba` binaries (`include_bytes!`). Reserve Starglade's N-frame magenta strip `/edit` + JSON atlas workflow for future 2D HUD icons, Bestiary cards, phone UI decals, or animated emissive flipbooks. |

---

## 2. Segnale Debole Enemy Roster & Visual Style Contract

All 7 enemies must preserve their immediate combat-silhouette readability against dark Mars bunker walls and all 5 sector lighting themes (`src/assets_gen.rs::FloorTheme`):

| Enemy (`EnemyKind`) | Current Procedural Base | Target Material Identity | Emissive Map? | Notes |
|---|---|---|---|---|
| **Static Imp** (`imp`) | `demon_hide` × `(0.24, 0.085, 0.05)` | Charred volcanic-umber striated demon hide with sinewy scar tissue and faint ember fissures in deep crevices | Optional subtle ember cracks | Must separate cleanly from red Floor 1 Rust Bunker walls (`srgb(0.32, 0.04, 0.03)` sky). |
| **Dead-Zone Cacodemon** (`cacodemon`) | `demon_hide` × `(0.72, 0.06, 0.13)` | Ridged glossy crimson-magenta chitinous carapace scales with dark bruised sutures | Optional faint bio-veins | High contrast with emerald/cyan cyclops eye and dark crimson maw. |
| **Jammer Fiend** (`jammer_fiend`) | `obsidian_tech` × `(0.24, 0.27, 0.28)` | Weathered dark industrial steel-chitin armor plates, recessed cable channels, scratched grime, bolted seams | Optional toxic-green vent slits | Pairs with `metal_plate`, `hazard_stripe`, and glowing green router backpack. |
| **Hell Baron** (`hell_baron`) | `demon_hide` × `(0.60, 0.13, 0.07)` | Heavy bruised crimson-mahogany armored hide, scarred muscular plating, scorched ash creases | Optional molten sub-dermal cracks | Pairs with `engraved_gold` pauldrons and hellfire gauntlets. |
| **Phase Stalker** (`phase_stalker`) | `obsidian_tech` × `(0.11, 0.03, 0.18)` | Razor-faceted obsidian-violet cyber-chitin with subtle violet micro-circuitry channels | Yes — thin violet phase traces | Needs crisp specular/value edge contrast against dark Floor 5 Obsidian Core. |
| **Relay Sniper** (`relay_sniper`) | `gunmetal_plate` × `(0.58, 0.62, 0.68)` | Bright brushed aerospace titanium plating, machined panel seams, micro-rivets, subtle oil streaks | No (crimson optic & rail coils handle glow) | High luminance so it pops cleanly on dark catwalks and Floor 5 walls. |
| **Carrier Daemon** (`carrier_daemon`) | `obsidian_tech` × `(0.20, 0.11, 0.11)` | Blackened forged dread-iron chassis with weathered weld lines, heat-blued seams, and recessed runic vents | Yes — magenta-crimson furnace slits | Floor 5 boss; pairs with `engraved_gold` ribcage/halo and crimson Signal Core. |

### Shared Palette Strategy (`art-src/style/palette-segnale.json`)

Instead of letting each fal generation drift into mismatched hues or washed-out mid-tones, `tools/assets/palette.py` builds a **96-color OKLab master palette** anchored directly to Segnale Debole's existing color constants:
- **Charred & crimson demon hides** (Imp umber, Cacodemon crimson, Baron mahogany, bone ivory, charred horn).
- **Industrial metals & obsidian** (UAC gunmetal, Relay Sniper brushed titanium, Jammer dark iron, Phase obsidian-violet, Carrier dread-iron).
- **Hazard & filigree accents** (Mars amber hazard stripes, Baron/Boss engraved molten gold).
- **Sector-compatible dark crevices & crisp highlight ramps** so nothing looks chalky or pastel under TonyMcMapface tonemapping (`Cargo.toml`).

Every generated albedo is locked to this palette in OKLab (with configurable blend strength `--palette-strength`, default `0.85` for smooth-yet-unified 3D textures or `1.0` for hard retro quantization).

---

## 3. Prompt Engineering & Style-Locking Rules

Every texture generation call uses `google/nano-banana-3/edit` with `image_urls = [style_key_path]` (plus an optional `image_urls[1]` approved enemy reference if generating a secondary trim/emissive variant):

### Core Prompt Template
```text
Match the gritty retro-3D industrial sci-fi horror rendering style, contrast, surface wear,
and texel detail density of image 1; do not copy its layout, characters, or composition.

Generate a seamless, flat-lit, orthographic top-down tileable 3D surface texture (edge-to-edge,
fills the entire square frame with zero border, margin, or frame) of:
<ENEMY_MATERIAL_DESCRIPTION>.

Lighting and craft rules:
- Completely flat, even ambient lighting with NO directional sunlight, NO drop shadows,
  NO vignette, and NO perspective distortion so all four edges wrap cleanly when tiled 2x2.
- Rich dark crevices, deliberate tactile surface detail, high value separation, never pale,
  never blurry, never glossy plastic.
- Crisp hard-edged surface markings; NO wide soft glow halos or bloom (glow comes from engine lighting).
- Original sci-fi industrial-hell design only: NO text, NO letters, NO numbers, NO logos, NO symbols.
```

### Guardrails Verified by Starglade
1. **Density comes from the image, not text**: Nano Banana 3 ignores texel-size numbers in text prompts and mirrors the reference image's density. Keep `art-src/style/style-key-segnale.png` crisp, high-contrast, and representative of Segnale Debole's actual art.
2. **Never bake soft glow halos**: Soft radial glows band into ugly rings after OKLab quantization and fight dynamic lighting. Paint self-lit cracks/vents with crisp saturated cores so the emissive extractor isolates them cleanly.
3. **Never resubmit `HTTP 422` blindly**: On fal, `422` means generation refusal/failure; adjust the prompt or seed rather than retrying identically.
4. **Hard spend guard**: Keep at most 6 concurrent fal calls, log every call to `art-src/enemies/fal-log.jsonl`, and enforce `--max-calls 10` by default unless explicitly approved.

---

## 4. Post-Processing Pipeline (`tools/assets/`)

All steps run locally via Python (`uv run tools/assets/...`, using Pillow + NumPy, zero external runtime services beyond fal's REST queue):

1. **Style Key & Palette Generation (`style_key.py`, `palette.py`)**
   - Builds `art-src/style/style-key-segnale.png` from Segnale Debole's actual in-game enemy renders (`04_enemies_classic.png`, `05_enemies_advanced_pylon.png`, `06_boss_closeup.png`) plus crisp 4× tiles of the 5 existing procedural materials.
   - Builds `art-src/style/palette-segnale.json` and swatch preview `art-src/style/palette-segnale.png`.
2. **Generation (`fal_client.py`, `generate_enemy_textures.py`)**
   - Calls `google/nano-banana-3/edit` (`2K`, `1:1`, `png`, `thinking_level: "high"`) with `style-key-segnale.png` as `image_urls[0]`.
   - Optionally calls `google/nano-banana-3/dense-perception` (`task: "surface_normals"`, `2K`, `thinking_level: "high"`) on the generated albedo.
   - Records every call (timestamp, endpoint, duration, estimated USD, output path, never `FAL_KEY`) in `art-src/enemies/fal-log.jsonl`.
3. **Cleanup, Seamless Tiling & Downsample (`postprocess.py`)**
   - Crops any stray 1–2% edge artifacts, then applies a **toroidal half-shift seam blend** (configurable `--seam-blend`, default `0.14`) and measures the wrapped boundary error (`seam_rms`) so `2×` UV tiling on 3D meshes shows zero hard edge lines.
   - Downsamples from 2K to **`128×128`** (or `--size 64`) using area-averaging + subtle unsharp detail preservation, keeping texels crisp under `ImageFilterMode::Nearest`.
   - If a `/dense-perception` normal map was generated, decodes `n = (-v.x, v.y, v.z)`, archives `art-src/enemies/<id>/normal.png`, and optionally bakes subtle curvature/cavity micro-AO into the albedo (`--cavity-ao 0.18`) for extra punch under Segnale Debole's lean PBR shader.
4. **OKLab Palette Lock (`palette.py`)**
   - Converts RGB → OKLab and snaps pixels to `palette-segnale.json` with coherent neighborhood regularization + chroma guard (preserving saturated accents).
5. **Emissive Map Extraction (`postprocess.py`)**
   - For enemies configured with emissive details, extracts high-chroma/high-luminance self-lit pixels (matching each enemy's target glow hue) into `<id>_emissive.png` / `<id>_emissive.rgba` (pure black `#000000` elsewhere), and clamps those pixels cleanly in albedo.
6. **Engine Packing & Review Sheets (`postprocess.py`)**
   - Writes review PNGs (`assets/enemies/<id>_albedo.png`, optional `_emissive.png`), a `2×2` tiling verification preview (`art-src/enemies/<id>/tile_preview.png`), and compact raw RGBA8 files (`assets/enemies/<id>_albedo.rgba`, `assets/enemies/<id>_emissive.rgba`) + `assets/enemies/manifest.json`.

---

## 5. Engine Integration (`src/enemy_textures.rs` & `src/enemies.rs`)

### Cross-Platform Compatibility (Desktop, WebGL2/WASM, Android)
In `Cargo.toml`, Bevy's `png` decoder is enabled **only** on native desktop (for dev screenshots), never on `wasm32` or `android`. Therefore:
- Shipped enemy textures are packed as raw `RGBA8` (`assets/enemies/<id>_albedo.rgba`, 64 KiB at `128×128` or 16 KiB at `64×64`), loaded into `bevy::image::Image` (`TextureFormat::Rgba8UnormSrgb`, `ImageFilterMode::Nearest`, `ImageAddressMode::Repeat`) via `include_bytes!` when promoted into the game—**zero new Cargo crates, zero runtime file I/O on web/Android**.
- Any enemy without a shipped Starglade texture seamlessly falls back to the existing procedural texture in `src/assets_gen.rs`.
- **Native A/B testing switch** (no rebuild required for fast iteration!):
  - `SEGNALE_ENEMY_TEX=procedural` — forces original procedural textures ("before" screenshots).
  - `SEGNALE_ENEMY_TEX=starglade` — uses compiled-in Starglade textures (or loads from `assets/enemies/` on disk in dev).
  - `SEGNALE_ENEMY_TEX_DIR=<path>` — loads `<enemy>_albedo.rgba` (and optional `<enemy>_emissive.rgba`) directly from `<path>` at startup for instant before/after `SEGNALE_MODEL_SHOTS` comparisons!

### Emissive Texture & Hit-Flash Interaction
Segnale Debole's lean PBR fragment shader (`src/shader_patch.rs`, lines 152–162) **already supports `emissive_texture`** and computes:
```wgsl
emissive = vec4<f32>(emissive.rgb * textureSampleBias(emissive_tex, sampler_, uv, view.mip_bias).rgb, emissive.a);
```
Because `src/enemies.rs` drives **hit-flash, Dead-Zone enrage, Ping marks, and stun** by modulating `StandardMaterial::emissive` across `EnemyLookMaterials::body[1..8]` and `flash[*][*]`, attaching a mostly-black `emissive_texture` to flashed states would mask out the hit-flash!
- **Rule:** attach `emissive_texture` **only** to `body[0]` (the calm base state, with `emissive` set to the enemy's HDR glow color). All non-zero combat states (`body[1..8]`) and `flash[*][*]` explicitly set `emissive_texture: None` so full-body hit-flashes, purple Static-Enrage pulses, cyan Ping marks, and stun pulses work identically to before.
- Similarly, when an enemy uses a pre-colored Starglade albedo texture, its `StandardMaterial::base_color` is set to `Color::WHITE` (neutral) so the OKLab-locked colors are not double-darkened by the procedural greyscale tint multipliers!

### Normal Maps & `shader_patch.rs` (Future Optional Phase)
`src/shader_patch.rs` deliberately strips `normal_map_texture` (and `sculpt.rs` does not emit `ATTRIBUTE_TANGENT`) to keep mobile/WebGL2 fragment register pressure low. If full tangent-space normal maps are ever wanted later:
1. Compute orthogonal vertex tangents in `src/sculpt.rs::Builder::finish()` (no `bevy_mikktspace` crate needed for cylindrical/planar sculpts).
2. Add the `STANDARD_MATERIAL_FLAGS_NORMAL_MAP_TEXTURE_BIT` branch back to `patch_pbr_fragment_lean()` in `src/shader_patch.rs`.
3. Pack the already-archived `art-src/enemies/<id>/normal.png` files into `<id>_normal.rgba` (`TextureFormat::Rgba8Unorm`).

Until then, baking subtle cavity/bevel micro-AO from `/dense-perception` normals into the albedo gives crisp relief at **0% GPU cost**.

---

## 6. Reproducible Commands

```bash
# 0. Capture clean "before" in-game screenshots (desktop, headless xvfb)
cargo build
xvfb-run -a -s "-screen 0 1280x720x24" \
  env SEGNALE_ENEMY_TEX=procedural SEGNALE_MODEL_SHOTS=art-src/review/before \
  ./target/debug/segnale_debole

# 1. Build the Segnale Debole style key + master OKLab palette from in-game renders
uv run tools/assets/style_key.py --shots art-src/review/before

# 2. Dry-run the small 2-enemy test (0 fal calls, prints prompts & cost estimate)
uv run tools/assets/generate_enemy_textures.py --preset small-test --dry-run

# 3. Run the small 2-enemy test on fal (requires FAL_KEY in env; hard-capped at <= 10 calls)
export FAL_KEY="..."   # never commit or print
uv run tools/assets/generate_enemy_textures.py --preset small-test --with-normals

# 4. Capture "after" in-game screenshots using the generated textures
xvfb-run -a -s "-screen 0 1280x720x24" \
  env SEGNALE_ENEMY_TEX_DIR=assets/enemies SEGNALE_MODEL_SHOTS=art-src/review/after \
  ./target/debug/segnale_debole
```

---

## 7. Test Plan & Cost Estimate (fal Nano Banana 3)

Pricing benchmark from Starglade's verified runs: **~$0.06 per 2K image** (~40 s/call for `/edit`; ~140–210 s for `/dense-perception` at `thinking_level: "high"`).

| Scope | Enemies | Calls per Enemy | Total fal Calls | Est. Cost (USD) | Est. Wall Time (≤6 parallel) |
|---|---|---|---|---|---|
| **Small Proof Test** (`--preset small-test`) | Static Imp + Hell Baron (2) | 2× albedo candidates + 1× `/dense-perception` normal map | **6 calls** (≤10 cap) | **~$0.36** | ~3–5 min |
| **Full Roster (lean)** | All 7 enemies | 1× albedo + 1× `/dense-perception` normal map | **14 calls** | **~$0.84** | ~5–8 min |
| **Full Roster (with 2 candidates + reroll buffer)** | All 7 enemies + 3 shared trims (`baron_gold`, `gunmetal`, `hazard`) | 2× albedo candidates + 1× normal map (selected winner) | **~30 calls** | **~$1.80** | ~10–15 min |

> **Spend Rule:** Never exceed the small test (~10 calls max) without Lorenzo's explicit approval after inspecting the before/after in-game screenshots.

---

## 8. Full 3D Sculpted Mesh Extension (Local GPU, $0 API Cost)

Beyond re-texturing the existing procedural `sculpt.rs` primitives, the same Starglade style-key method can replace the enemy 3D models themselves with zero external API spend:

1. **Multi-view turnaround (Nano Banana):** Generate a flat-lit 16:9 orthographic Front / Side / Back turnaround sheet in a neutral A-pose (using the approved stylized Hell Baron turnaround as the single style key for all 7 enemies so proportions, line weight, and shading planes stay unified).
2. **Multi-view Image-to-3D (`Hunyuan3D-2mv` on local 8 GB NVIDIA GPU):** Run `tencent/Hunyuan3D-2mv` (`hunyuan3d-dit-v2-mv`, `fp16`, ~5.8–7.6 GB VRAM) on the 3 cropped views (`front`, `left`, `back`) to reconstruct a watertight sculpted mesh (~370k raw tris), then decimate cleanly via PyMeshLab Quadric Edge Collapse to **~6,500 triangles** (~115 KB `.glb`).
3. **4-View UV Bake & `.smesh` Packing (`tools/assets/pack_mesh.py`):**
   - Unwraps the decimated mesh with `xatlas` sized to the target atlas (`512×512` or `256×256`), bakes at 2× supersampling with inward alpha fringe taper, bilinear sampling, OKLab bilateral pre-smoothing, 1024 z-buffer smooth visibility blending, in-island edge-preserving OKLab smoothing, face glare toning, and hysteresis emissive extraction (`_emissive.rgba`).
   - Writes a compact `SMH1` binary mesh (`assets/enemies/<slug>.smesh`) plus `<slug>_albedo.rgba` and `<slug>_emissive.rgba`.
4. **14-Bone Auto-Rigging (`tools/assets/rig_mesh.py`, `SMH1` → `SMH2`):**
   - Upgrades any `SMH1` mesh in-place into `SMH2` with a 14-bone anatomical demon skeleton:
     `Pelvis`, `Spine`, `Head`, `Jaw`, `ArmL`, `ForearmL`, `ArmR`, `ForearmR`, `ThighL`, `ShinL`, `ThighR`, `ShinR`, `ChestL`, `ChestR`.
   - Computes weights via welded-vertex **mesh-topology Dijkstra geodesic distance** + 24 Laplacian diffusion passes (preventing hand-to-thigh or leg-to-leg bleed) plus a surgical lower-jaw/chin mask for mouth opening and paired pectoral bones (`ChestL`/`ChestR`) for visible muscle breathing flex.
5. **Synchronous Bevy Loader & GPU Skinning (`src/enemy_meshes.rs`):**
   - Decodes both `SMH1` (static) and `SMH2` (GPU-skinned via Bevy's built-in `SkinnedMesh` + `SkinnedMeshInverseBindposes`, zero new Cargo crates, identical on Desktop, WebGL2/WASM, and Android).
   - Drives jaw panting/roar gape, chest/spine muscle breathing swell, head roar/stun tilt, arm/forearm menace/stride/slam, and digitigrade leg stride/crouch in both live combat (`src/enemies.rs`) and the Bestiary (`src/compendium.rs`).
   - Toggle at runtime on native via `SEGNALE_ENEMY_MESH_DIR=<dir>` or `SEGNALE_ENEMY_MESH=procedural`. Capture animated Bestiary reels via `SEGNALE_TURNTABLE_FRAMES=<dir> SEGNALE_TURNTABLE_COUNT=120 SEGNALE_TURNTABLE_ANIMATE=1`.

