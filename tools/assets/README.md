# Segnale Debole — Starglade Enemy Texture Tooling

Python pipeline (run via `uv run`, no global packages required) implementing the
[Starglade asset pipeline](../../docs/starglade-enemy-texture-pipeline.md) for
Segnale Debole's 3D enemy textures.

## Files

- `fal_client.py` — fal.ai queue client (`google/nano-banana-3`, `/edit`,
  `/dense-perception`, `/segment`), local upload helper, audit log
  (`art-src/enemies/fal-log.jsonl`), concurrency cap (6), and hard spend guard
  (`--max-calls`, default 10). Never prints or logs `FAL_KEY`.
- `palette.py` — sRGB ↔ OKLab conversion, Segnale Debole's 96-color Mars-hell
  master palette (`art-src/style/palette-segnale.json`), and coherent OKLab
  quantization with chroma guard.
- `style_key.py` — builds `art-src/style/style-key-segnale.png` from Segnale
  Debole's in-game renders (`SEGNALE_MODEL_SHOTS`) and procedural material
  swatches.
- `postprocess.py` — toroidal seamless tiling, retro-3D downsampling,
  `/dense-perception` normal decode + cavity micro-AO bake, emissive mask
  extraction, and engine `.rgba` + `manifest.json` packing.
- `generate_enemy_textures.py` — end-to-end CLI for dry-run inspection,
  small-test runs (`--preset small-test`), post-processing existing masters, and
  full-roster runs.
- `pack_mesh.py` — unwraps a decimated 3D `.glb` with `xatlas`, projects 4
  orthographic views with smooth bilinear/OKLab blending + hysteresis emissive
  extraction, and packs `SMH1` `.smesh` + `_albedo.rgba` + `_emissive.rgba`.
- `rig_mesh.py` — upgrades `SMH1` `.smesh` files to `SMH2` with a 14-bone
  geodesic-weighted demon skeleton (including `Jaw`, `ChestL`/`ChestR` pec
  muscles, arms/forearms, and digitigrade legs) for Bevy GPU skinning.
- `test_pipeline.py` — offline unit tests (`uv run tools/assets/test_pipeline.py`).

## Quick Start

```bash
# 1. Build style key + OKLab master palette (offline, 0 fal calls)
uv run tools/assets/style_key.py --shots art-src/review/before

# 2. Preview prompts, endpoints, and cost estimate (offline, 0 fal calls)
uv run tools/assets/generate_enemy_textures.py --preset small-test --dry-run

# 3. Run unit tests (offline, 0 fal calls)
uv run tools/assets/test_pipeline.py

# 4. Run the small 2-enemy test on fal (requires FAL_KEY in env; <= 10 calls)
uv run tools/assets/generate_enemy_textures.py --preset small-test --with-normals
```
