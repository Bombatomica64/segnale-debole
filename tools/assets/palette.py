#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10"
# dependencies = ["pillow>=10.0", "numpy>=1.26"]
# ///
"""OKLab palette management & coherent quantization for Segnale Debole.

Adapted from Starglade's tools/lib/palette.py (pure NumPy, zero SciPy needed)
and anchored to Segnale Debole's actual Mars-hell enemy & industrial colors.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
STYLE_DIR = ROOT / "art-src" / "style"
DEFAULT_PALETTE_PATH = STYLE_DIR / "palette-segnale.json"

# Björn Ottosson's OKLab matrices (identical to Starglade's tools/lib/palette.py).
_M1 = np.array(
    [
        [0.4122214708, 0.5363325363, 0.0514459929],
        [0.2119034982, 0.6806995451, 0.1073969566],
        [0.0883024619, 0.2817188376, 0.6299787005],
    ],
    dtype=np.float32,
)
_M2 = np.array(
    [
        [0.2104542553, 0.7936177850, -0.0040720468],
        [1.9779984951, -2.4285922050, 0.4505937099],
        [0.0259040371, 0.7827717662, -0.8086757660],
    ],
    dtype=np.float32,
)
_M1_INV = np.linalg.inv(_M1.astype(np.float64)).astype(np.float32)
_M2_INV = np.linalg.inv(_M2.astype(np.float64)).astype(np.float32)


def srgb_to_linear(c: np.ndarray) -> np.ndarray:
    c = np.asarray(c, dtype=np.float32)
    return np.where(c <= 0.04045, c / 12.92, np.power((c + 0.055) / 1.055, 2.4))


def linear_to_srgb(c: np.ndarray) -> np.ndarray:
    c = np.clip(c, 0.0, 1.0)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * np.power(c, 1.0 / 2.4) - 0.055)


def rgb_to_oklab(rgb: np.ndarray) -> np.ndarray:
    arr = np.asarray(rgb)
    if arr.dtype == np.uint8:
        arr = arr.astype(np.float32) / 255.0
    else:
        arr = arr.astype(np.float32)
    lin = srgb_to_linear(arr)
    lms = lin @ _M1.T
    lms = np.cbrt(np.maximum(lms, 0.0))
    return (lms @ _M2.T).astype(np.float32)


def oklab_to_rgb(lab: np.ndarray, as_uint8: bool = True) -> np.ndarray:
    lms = np.asarray(lab, dtype=np.float32) @ _M2_INV.T
    lin = (lms**3) @ _M1_INV.T
    srgb = linear_to_srgb(lin)
    if as_uint8:
        return np.clip(np.round(srgb * 255.0), 0, 255).astype(np.uint8)
    return srgb


def _ramp_oklab(stops_rgb: list[tuple[int, int, int]], count: int) -> np.ndarray:
    """Interpolate `count` perceptually uniform swatches in OKLab across stops."""
    stops = rgb_to_oklab(np.array(stops_rgb, dtype=np.uint8))
    ts = np.linspace(0.0, len(stops) - 1, count, dtype=np.float32)
    out = np.zeros((count, 3), dtype=np.float32)
    for i, t in enumerate(ts):
        lo = min(int(np.floor(t)), len(stops) - 2)
        f = t - lo
        out[i] = stops[lo] * (1.0 - f) + stops[lo + 1] * f
    return oklab_to_rgb(out, as_uint8=True)


def build_segnale_palette() -> np.ndarray:
    """Construct Segnale Debole's 96-color Mars-hell enemy & industrial palette.

    Anchored directly to `src/enemies.rs` and `src/assets_gen.rs` color specs so
    all 7 enemies stay cohesive across Rust Bunker, Toxic Coolant, Cryo Relay,
    Magma Foundry, and Obsidian Core lighting.
    """
    ramps = [
        # 1. Charred Imp umber-crimson hide (10)
        _ramp_oklab([(14, 6, 5), (42, 16, 10), (74, 28, 17), (118, 48, 28), (168, 78, 46)], 10),
        # 2. Cacodemon & Hell Baron crimson-mahogany carapace/flesh (12)
        _ramp_oklab([(24, 5, 8), (78, 13, 18), (148, 22, 26), (198, 42, 34), (234, 96, 62)], 12),
        # 3. Deep obsidian-violet chitin (Phase Stalker & Floor 5 Boss) (10)
        _ramp_oklab([(10, 5, 16), (28, 12, 42), (56, 28, 78), (94, 58, 124), (146, 104, 176)], 10),
        # 4. Industrial gunmetal & Relay Sniper brushed titanium (12)
        _ramp_oklab([(16, 18, 22), (44, 48, 56), (86, 94, 106), (138, 148, 162), (192, 202, 214), (232, 238, 244)], 12),
        # 5. Blackened dread-iron & charred horn (Carrier Daemon / Fiend chassis) (10)
        _ramp_oklab([(9, 7, 8), (28, 20, 21), (56, 40, 42), (92, 68, 70), (132, 104, 104)], 10),
        # 6. Engraved molten gold & hazard amber (Baron / Boss filigree / stripes) (10)
        _ramp_oklab([(46, 26, 6), (112, 68, 14), (186, 124, 24), (236, 176, 42), (254, 222, 118)], 10),
        # 7. Bone ivory, teeth & scarred sinew highlights (8)
        _ramp_oklab([(52, 42, 32), (112, 94, 72), (176, 156, 122), (226, 210, 178)], 8),
        # 8. Ember / hellfire accents (Imp eyes, Baron gauntlets, Magma cracks) (8)
        _ramp_oklab([(88, 16, 4), (186, 46, 8), (250, 118, 14), (255, 214, 92)], 8),
        # 9. Toxic coolant green (Jammer Fiend optics / vents) (8)
        _ramp_oklab([(10, 36, 8), (28, 112, 16), (76, 206, 28), (182, 255, 116)], 8),
        # 10. Signal cyan & phase magenta accents (Sniper/Boss/Stalker cores) (8)
        _ramp_oklab([(14, 52, 96), (38, 162, 218), (146, 236, 252)], 4),
        _ramp_oklab([(78, 8, 92), (168, 24, 188), (242, 96, 238)], 4),
    ]
    merged = np.vstack(ramps).astype(np.uint8)
    # Deduplicate while preserving ramp order.
    _, idx = np.unique(merged, axis=0, return_index=True)
    return merged[np.sort(idx)]


def hexes(palette: np.ndarray) -> list[str]:
    return [f"#{int(r):02x}{int(g):02x}{int(b):02x}" for r, g, b in np.asarray(palette, dtype=np.uint8)]


def from_hex(lst: list[str]) -> np.ndarray:
    return np.array([[int(h[1:3], 16), int(h[3:5], 16), int(h[5:7], 16)] for h in lst], dtype=np.uint8)


def swatch_image(palette: np.ndarray, cols: int = 16, cell: int = 24) -> Image.Image:
    p = np.asarray(palette, dtype=np.uint8)
    rows = (len(p) + cols - 1) // cols
    img = np.full((rows * cell, cols * cell, 3), 16, dtype=np.uint8)
    for i, c in enumerate(p):
        r, q = divmod(i, cols)
        img[r * cell : (r + 1) * cell, q * cell : (q + 1) * cell] = c
    return Image.fromarray(img, mode="RGB")


def save_palette(palette: np.ndarray, stem: Path | str = DEFAULT_PALETTE_PATH, meta: dict | None = None) -> tuple[Path, Path]:
    p = Path(stem)
    json_path = p.with_suffix(".json")
    png_path = p.with_suffix(".png")
    json_path.parent.mkdir(parents=True, exist_ok=True)
    payload: dict[str, object] = {
        "name": "segnale-debole-enemies",
        "space": "OKLab",
        "count": int(len(palette)),
        "colors": hexes(palette),
    }
    if meta:
        payload.update(meta)
    json_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    swatch_image(palette).save(png_path)
    return json_path, png_path


def load_palette(path: Path | str | None = None) -> np.ndarray:
    p = Path(path) if path else DEFAULT_PALETTE_PATH
    if not p.exists():
        pal = build_segnale_palette()
        save_palette(pal, p)
        return pal
    if p.suffix.lower() == ".png":
        a = np.asarray(Image.open(p).convert("RGB")).reshape(-1, 3)
        _, idx = np.unique(a, axis=0, return_index=True)
        return a[np.sort(idx)]
    data = json.loads(p.read_text(encoding="utf-8"))
    colors = data["colors"] if isinstance(data, dict) else data
    return from_hex(colors)


def quantize(
    img: Image.Image | np.ndarray,
    palette: np.ndarray,
    strength: float = 0.85,
    coherent: float = 0.006,
    chroma_guard: float = 0.55,
) -> tuple[Image.Image, float]:
    """Snap an image to `palette` in OKLab with optional coherent smoothing.

    Returns `(quantized_pil_image, mean_oklab_delta)`.
    """
    pil_in = Image.fromarray(img) if isinstance(img, np.ndarray) else img
    has_alpha = pil_in.mode == "RGBA"
    arr = np.asarray(pil_in.convert("RGBA" if has_alpha else "RGB"))
    rgb = arr[..., :3]
    h, w = rgb.shape[:2]

    lab = rgb_to_oklab(rgb)  # (H, W, 3)
    p_lab = rgb_to_oklab(palette)  # (N, 3)

    # Squared OKLab distance matrix computed in chunks to keep memory tiny.
    flat = lab.reshape(-1, 3)
    n_px = flat.shape[0]
    k = min(4, len(palette))
    cand = np.empty((n_px, k), dtype=np.int32)
    dist = np.empty((n_px, k), dtype=np.float32)

    p_chroma = np.hypot(p_lab[:, 1], p_lab[:, 2])
    chunk = 8192
    for start in range(0, n_px, chunk):
        sub = flat[start : start + chunk]  # (B, 3)
        diff = sub[:, None, :] - p_lab[None, :, :]  # (B, N, 3)
        d = np.sqrt(np.sum(diff * diff, axis=-1))  # (B, N)
        # Chroma guard penalizes desaturating vivid accents into grey.
        sub_c = np.hypot(sub[:, 1], sub[:, 2])[:, None]
        d_guarded = d + chroma_guard * np.maximum(sub_c - p_chroma[None, :], 0.0)
        top = np.argpartition(d_guarded, k - 1, axis=1)[:, :k]
        top_d = np.take_along_axis(d_guarded, top, axis=1)
        order = np.argsort(top_d, axis=1)
        cand[start : start + chunk] = np.take_along_axis(top, order, axis=1)
        dist[start : start + chunk] = np.take_along_axis(top_d, order, axis=1)

    cand = cand.reshape(h, w, k)
    dist = dist.reshape(h, w, k)
    idx = cand[..., 0].copy()

    # Coherent Potts smoothing (adapted from Starglade) prevents single-pixel speckle.
    if coherent > 0.0 and k > 1:
        slack = 0.025
        allowed = dist <= dist[..., :1] + slack
        for _ in range(3):
            up = np.roll(idx, 1, axis=0)
            dn = np.roll(idx, -1, axis=0)
            lt = np.roll(idx, 1, axis=1)
            rt = np.roll(idx, -1, axis=1)
            best_cost = np.full((h, w), np.inf, dtype=np.float32)
            best_idx = idx.copy()
            for j in range(k):
                cj = cand[..., j]
                same = (
                    (up == cj).astype(np.float32)
                    + (dn == cj).astype(np.float32)
                    + (lt == cj).astype(np.float32)
                    + (rt == cj).astype(np.float32)
                )
                cost = dist[..., j] - coherent * same
                cost = np.where(allowed[..., j], cost, np.inf)
                better = cost < best_cost
                best_cost = np.where(better, cost, best_cost)
                best_idx = np.where(better, cj, best_idx)
            idx = best_idx

    snapped_lab = p_lab[idx]
    strength = float(np.clip(strength, 0.0, 1.0))
    if strength < 1.0:
        blended_lab = lab * (1.0 - strength) + snapped_lab * strength
        out_rgb = oklab_to_rgb(blended_lab, as_uint8=True)
    else:
        out_rgb = palette[idx]

    mean_delta = float(np.mean(np.linalg.norm(lab - snapped_lab, axis=-1)))
    if has_alpha:
        out_arr = np.dstack([out_rgb, arr[..., 3]])
        return Image.fromarray(out_arr, mode="RGBA"), mean_delta
    return Image.fromarray(out_rgb, mode="RGB"), mean_delta


def main() -> None:
    ap = argparse.ArgumentParser(description="Build or inspect Segnale Debole's OKLab enemy palette.")
    ap.add_argument("--out", default=str(DEFAULT_PALETTE_PATH), help="Output JSON path (swatch PNG written beside it).")
    args = ap.parse_args()
    pal = build_segnale_palette()
    jp, pp = save_palette(pal, args.out)
    print(f"Wrote {len(pal)}-color OKLab palette: {jp} and {pp}")


if __name__ == "__main__":
    main()
