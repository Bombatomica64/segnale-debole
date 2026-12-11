#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10"
# dependencies = ["pillow>=10.0", "numpy>=1.26"]
# ///
"""Build Segnale Debole's Style Key (`art-src/style/style-key-segnale.png`).

Starglade rule #1: pass ONE style key image in every fal `/edit` request with
"match the style of image 1; do not copy its content".

For Segnale Debole, the style key MUST come from Segnale Debole's own art
(gritty retro-3D Mars industrial hell), NOT Starglade's pixel-art jungle.
This script composites:
  - Top half: cropped in-game 3D renders from `SEGNALE_MODEL_SHOTS` (when present)
  - Bottom half: deterministic reconstructions of Segnale Debole's own procedural
    enemy textures (`src/assets_gen.rs`) tinted with each demon's actual colors
    from `src/enemies.rs`, plus the shared OKLab palette bar.
"""

from __future__ import annotations

import argparse
import math
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

from palette import DEFAULT_PALETTE_PATH, build_segnale_palette, save_palette

ROOT = Path(__file__).resolve().parents[2]
STYLE_DIR = ROOT / "art-src" / "style"
DEFAULT_KEY_PATH = STYLE_DIR / "style-key-segnale.png"


def _hash_noise(x: int, y: int, salt: int) -> float:
    h = (x * 374761393 + y * 668265263 + salt * 1442695041) & 0xFFFFFFFF
    h = ((h ^ (h >> 13)) * 1274126177) & 0xFFFFFFFF
    h ^= h >> 16
    return (h & 0xFFFF) / 65536.0


def _tint_tile(tile: np.ndarray, tint: tuple[float, float, float]) -> np.ndarray:
    t = np.array(tint, dtype=np.float32)[None, None, :]
    return np.clip(np.round(tile.astype(np.float32) * t), 0, 255).astype(np.uint8)


def _demon_hide_64() -> np.ndarray:
    out = np.zeros((64, 64, 3), dtype=np.uint8)
    for y in range(64):
        fy = y / 64.0 * math.tau
        for x in range(64):
            fx = x / 64.0 * math.tau
            striation = math.sin(fy * 5.0 + math.sin(fx * 2.0) * 1.4) * 0.5 + 0.5
            scale_pat = (math.sin(fx * 4.0) * math.cos(fy * 4.0)) * 0.5 + 0.5
            n = _hash_noise(x // 2, y // 2, 71)
            fine = _hash_noise(x, y, 72)
            v = min(max(0.54 + striation * 0.22 + scale_pat * 0.14 + n * 0.14 + fine * 0.06, 0.42), 1.0)
            lum = int(v * 245.0)
            if striation < 0.12:
                lum = int(lum * 0.62)
            out[y, x] = (lum, int(lum * 0.94), int(lum * 0.92))
    return out


def _gunmetal_plate_64() -> np.ndarray:
    out = np.zeros((64, 64, 3), dtype=np.uint8)
    for y in range(64):
        for x in range(64):
            brush = _hash_noise(x // 4, y, 81) * 0.16 + _hash_noise(x, y, 82) * 0.08
            lum = min(max(196.0 + brush * 55.0, 150.0), 250.0)
            if x % 32 == 0 or y % 32 == 0:
                lum = 95.0
            elif x % 32 == 1 or y % 32 == 1:
                lum = 248.0
            v = int(lum)
            out[y, x] = (v, v, min(255, int(v * 1.02)))
    for rx, ry in [
        (4, 4), (28, 4), (4, 28), (28, 28),
        (36, 4), (60, 4), (36, 28), (60, 28),
        (4, 36), (28, 36), (36, 36), (60, 36),
        (4, 60), (28, 60), (36, 60), (60, 60),
    ]:
        out[ry, rx] = (245, 246, 250)
        out[(ry + 1) % 64, (rx + 1) % 64] = (92, 94, 98)
    return out


def _obsidian_tech_64() -> np.ndarray:
    out = np.zeros((64, 64, 3), dtype=np.uint8)
    for y in range(64):
        for x in range(64):
            n = _hash_noise(x // 2, y // 2, 111)
            diag = ((x + y) % 16 == 0) or ((x + 64 - y) % 32 == 0)
            lum = 188.0 + n * 38.0
            if diag:
                lum = 112.0
            elif (x + y) % 16 == 1:
                lum = 242.0
            v = int(min(max(lum, 90.0), 255.0))
            out[y, x] = (v, int(v * 0.96), v)
    return out


def _hazard_stripe_64() -> np.ndarray:
    out = np.zeros((64, 64, 3), dtype=np.uint8)
    for y in range(64):
        for x in range(64):
            stripe = ((x + y) // 8) % 2 == 0
            n = _hash_noise(x, y, 101)
            base = (238, 152, 18) if stripe else (28, 26, 28)
            f = 0.85 + n * 0.22
            col = tuple(min(255, int(c * f)) for c in base)
            if y == 0 or y == 63:
                col = (72, 70, 74)
            out[y, x] = col
    return out


def _engraved_gold_64() -> np.ndarray:
    out = np.zeros((64, 64, 3), dtype=np.uint8)
    for y in range(64):
        band = (y % 32 < 3) or (y % 32 > 29)
        for x in range(64):
            n = _hash_noise(x, y, 121)
            ridge = abs((x % 16) - 8) / 8.0
            t = min(max(ridge * 0.75 + n * 0.25, 0.0), 1.0)
            c = [int(a + (b - a) * t) for a, b in zip((175, 118, 24), (252, 206, 78))]
            if band:
                c = [int(v * 0.65) for v in c]
            out[y, x] = tuple(c)
    return out


def _crop_enemy_band(img: Image.Image, target_w: int, target_h: int) -> Image.Image:
    """Crop the HUD-free central enemy/bunker band so zero UI text enters the style key."""
    w, h = img.size
    # Trim top HUD / dispatch card (top 34%) and bottom vitals bar (bottom 22%).
    band = img.crop((int(w * 0.22), int(h * 0.34), int(w * 0.78), int(h * 0.78)))
    src_ratio = band.width / band.height
    dst_ratio = target_w / target_h
    if src_ratio > dst_ratio:
        new_w = int(round(band.height * dst_ratio))
        x0 = (band.width - new_w) // 2
        cropped = band.crop((x0, 0, x0 + new_w, band.height))
    else:
        new_h = int(round(band.width / dst_ratio))
        y0 = (band.height - new_h) // 2
        cropped = band.crop((0, y0, band.width, y0 + new_h))
    return cropped.resize((target_w, target_h), Image.Resampling.LANCZOS)


def build_style_key(shots_dir: Path | None = None, out_path: Path = DEFAULT_KEY_PATH) -> tuple[Path, Path]:
    """Generate the 1024x1024 Segnale Debole style key + master OKLab palette."""
    palette = build_segnale_palette()
    pal_json, _ = save_palette(palette, DEFAULT_PALETTE_PATH)

    hide = _demon_hide_64()
    gunmetal = _gunmetal_plate_64()
    obsidian = _obsidian_tech_64()
    hazard = _hazard_stripe_64()
    gold = _engraved_gold_64()

    # Exact material swatches matching src/enemies.rs.
    swatches = [
        _tint_tile(hide, (0.48, 0.18, 0.11)),      # Static Imp umber hide (lifted slightly for reference visibility)
        _tint_tile(hide, (0.82, 0.12, 0.18)),      # Cacodemon crimson carapace
        _tint_tile(hide, (0.72, 0.20, 0.11)),      # Hell Baron crimson-mahogany
        _tint_tile(obsidian, (0.34, 0.37, 0.39)),  # Jammer Fiend dark steel-chitin
        _tint_tile(obsidian, (0.28, 0.14, 0.42)),  # Phase Stalker obsidian-violet
        _tint_tile(gunmetal, (0.64, 0.68, 0.74)),  # Relay Sniper brushed titanium
        _tint_tile(obsidian, (0.34, 0.20, 0.20)),  # Carrier Daemon dread-iron
        gold,                                       # Baron / Boss engraved gold
    ]

    canvas = Image.new("RGB", (1024, 1024), (16, 12, 14))
    shot_files = []
    if shots_dir is not None and shots_dir.exists():
        for name in ("04_enemies_classic.png", "05_enemies_advanced_pylon.png", "06_boss_closeup.png", "07_floor5_obsidian_contrast.png"):
            p = shots_dir / name
            if p.exists():
                shot_files.append(p)

    # Top 512px: HUD-free crops of real in-game 3D renders (if available) or 2x2 tiled material heroes.
    if shot_files:
        n = min(len(shot_files), 3)
        panel_w = 1024 // n
        for i in range(n):
            with Image.open(shot_files[i]) as raw_im:
                fitted = _crop_enemy_band(raw_im.convert("RGB"), panel_w - 6, 496)
            canvas.paste(fitted, (i * panel_w + 3, 8))
    else:
        hero_tiles = [swatches[0], swatches[2], swatches[5], hazard]
        for i, arr in enumerate(hero_tiles):
            tile = Image.fromarray(arr).resize((244, 244), Image.Resampling.NEAREST)
            tiled = Image.new("RGB", (488, 488))
            for ry in range(2):
                for rx in range(2):
                    tiled.paste(tile, (rx * 244, ry * 244))
            x = (i % 2) * 504 + 12
            y = (i // 2) * 244 + 12
            canvas.paste(tiled.resize((492, 236), Image.Resampling.NEAREST), (x, y))

    # Middle 448px: crisp 4x2 grid of Segnale Debole enemy material tiles (nearest-neighbor!).
    cell_w, cell_h = 248, 212
    for i, arr in enumerate(swatches):
        r, c = divmod(i, 4)
        tile_2x = np.tile(arr, (2, 2, 1))
        im = Image.fromarray(tile_2x).resize((cell_w, cell_h), Image.Resampling.NEAREST)
        canvas.paste(im, (16 + c * 250, 520 + r * 220))

    # Bottom 56px: Segnale Debole shared OKLab palette strip (anchors color cohesion).
    draw = ImageDraw.Draw(canvas)
    sw_w = 1024.0 / len(palette)
    for i, rgb in enumerate(palette):
        x0 = int(round(i * sw_w))
        x1 = int(round((i + 1) * sw_w))
        draw.rectangle([x0, 968, x1, 1018], fill=tuple(int(v) for v in rgb))

    out_path.parent.mkdir(parents=True, exist_ok=True)
    canvas.save(out_path)
    return out_path, pal_json


def main() -> None:
    ap = argparse.ArgumentParser(description="Build Segnale Debole's style key and OKLab palette.")
    ap.add_argument("--shots", type=Path, default=None, help="Directory with SEGNALE_MODEL_SHOTS PNGs.")
    ap.add_argument("--out", type=Path, default=DEFAULT_KEY_PATH, help="Output style key PNG path.")
    args = ap.parse_args()
    key_path, pal_path = build_style_key(args.shots, args.out)
    print(f"Style key written: {key_path}")
    print(f"Master palette:    {pal_path}")


if __name__ == "__main__":
    main()
