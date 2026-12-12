#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10"
# dependencies = ["pillow>=10.0", "numpy>=1.26"]
# ///
"""Post-processing for Segnale Debole 3D enemy textures.

Turns raw 2K Nano Banana 3 outputs into engine-ready textures:
  1. Edge-artifact trim + toroidal seamless tiling blend + seam RMS check
  2. Retro-3D downsample (128x128 default or 64x64) with crisp detail preservation
  3. Optional /dense-perception normal map decode (`n = (-v.x, v.y, v.z)`) and
     direction-neutral cavity micro-AO bake for Segnale Debole's lean PBR shader
  4. OKLab palette lock against `art-src/style/palette-segnale.json`
  5. Crisp emissive mask extraction (no wide soft glow halos)
  6. Raw RGBA8 `.rgba` + review `.png` + 2x2 tile preview export
"""

from __future__ import annotations

import math
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

from palette import load_palette, quantize, rgb_to_oklab


def measure_seam_rms(arr: np.ndarray) -> float:
    """Measure average RMS RGB discontinuity (0..255) across wrapped H/V edges."""
    rgb = np.asarray(arr, dtype=np.float32)[..., :3]
    h_diff = rgb[0, :, :] - rgb[-1, :, :]
    v_diff = rgb[:, 0, :] - rgb[:, -1, :]
    h_rms = float(np.sqrt(np.mean(h_diff * h_diff)))
    v_rms = float(np.sqrt(np.mean(v_diff * v_diff)))
    return round(0.5 * (h_rms + v_rms), 2)


def make_seamless(arr: np.ndarray, blend_frac: float = 0.14) -> np.ndarray:
    """Make an RGB/RGBA image tile seamlessly in U and V via toroidal cross-fade.

    Shifts the image by half a tile (exposing the original edges in the center),
    then blends the central cross with a smooth cosine feather from the
    unshifted interior so opposite borders match continuously.
    """
    blend_frac = float(np.clip(blend_frac, 0.0, 0.45))
    if blend_frac <= 0.0:
        return np.asarray(arr, dtype=np.uint8).copy()

    src = np.asarray(arr, dtype=np.float32)
    h, w = src.shape[:2]
    shifted = np.roll(np.roll(src, h // 2, axis=0), w // 2, axis=1)

    # Distance from the centered seam (0 at center, 1 at border).
    yy = np.abs(np.linspace(-1.0, 1.0, h, dtype=np.float32))[:, None]
    xx = np.abs(np.linspace(-1.0, 1.0, w, dtype=np.float32))[None, :]

    # Cosine mask: 1 near the centered seam (where we pull clean interior pixels
    # from `src`), smoothly falling to 0 away from the seam.
    def _seam_weight(dist: np.ndarray) -> np.ndarray:
        t = np.clip(dist / max(blend_frac, 1e-4), 0.0, 1.0)
        return 0.5 * (1.0 + np.cos(math.pi * t))

    mask = np.maximum(_seam_weight(yy), _seam_weight(xx))
    if src.ndim == 3:
        mask = mask[..., None]

    blended_shifted = shifted * (1.0 - mask) + src * mask
    # Shift back so composition stays centered like the original.
    out = np.roll(np.roll(blended_shifted, -(h // 2), axis=0), -(w // 2), axis=1)
    return np.clip(np.round(out), 0, 255).astype(np.uint8)


def crop_square_safe(img: Image.Image, margin_frac: float = 0.015) -> Image.Image:
    """Center-crop to a square and trim tiny outer-edge generation fringes."""
    w, h = img.size
    side = min(w, h)
    x0 = (w - side) // 2
    y0 = (h - side) // 2
    sq = img.crop((x0, y0, x0 + side, y0 + side))
    m = int(round(side * float(np.clip(margin_frac, 0.0, 0.1))))
    if m > 0 and side - 2 * m >= 16:
        sq = sq.crop((m, m, side - m, side - m))
    return sq


def downsample_retro(img: Image.Image, size: int = 128, sharpen: float = 0.35) -> Image.Image:
    """Downsample a 2K surface texture to crisp retro-3D texels."""
    rgb = img.convert("RGB")
    resized = rgb.resize((size, size), Image.Resampling.BOX if rgb.width >= size * 2 else Image.Resampling.LANCZOS)
    if sharpen > 0.0:
        pct = int(round(120 * float(np.clip(sharpen, 0.0, 1.5))))
        resized = resized.filter(ImageFilter.UnsharpMask(radius=1.0, percent=pct, threshold=3))
    return resized


def decode_dense_normals(img: Image.Image | np.ndarray) -> np.ndarray:
    """Decode Nano Banana 3 /dense-perception surface_normals to (+x right, +y up, +z viewer).

    Verified in Starglade (BRIEF.md §7 & tools/lib/normals.py):
      v = normalize(rgb / 255 * 2 - 1)
      n = (-v.x, v.y, v.z)
    """
    arr = np.asarray(img.convert("RGB") if isinstance(img, Image.Image) else img, dtype=np.float32)[..., :3]
    v = arr / 255.0 * 2.0 - 1.0
    norm = np.linalg.norm(v, axis=-1, keepdims=True) + 1e-8
    v = v / norm
    return np.stack([-v[..., 0], v[..., 1], v[..., 2]], axis=-1)


def encode_normals(n: np.ndarray) -> Image.Image:
    norm = np.linalg.norm(n, axis=-1, keepdims=True) + 1e-8
    u = n / norm
    rgb = np.clip(np.round((u * 0.5 + 0.5) * 255.0), 0, 255).astype(np.uint8)
    return Image.fromarray(rgb, mode="RGB")


def bake_cavity_ao(albedo: Image.Image, normals: np.ndarray, strength: float = 0.18) -> Image.Image:
    """Bake direction-neutral curvature/cavity micro-AO from normals into albedo.

    Because Segnale Debole's lean forward PBR shader intentionally omits
    `normal_map_texture`, subtle divergence-based cavity darkening & edge pop
    adds tactile depth at zero runtime GPU cost while staying lighting-agnostic.
    """
    strength = float(np.clip(strength, 0.0, 0.5))
    if strength <= 0.0:
        return albedo.convert("RGB")

    rgb = np.asarray(albedo.convert("RGB"), dtype=np.float32)
    h, w = rgb.shape[:2]
    if normals.shape[:2] != (h, w):
        n_img = encode_normals(normals).resize((w, h), Image.Resampling.BILINEAR)
        n = np.asarray(n_img, dtype=np.float32) / 255.0 * 2.0 - 1.0
        n /= np.linalg.norm(n, axis=-1, keepdims=True) + 1e-8
    else:
        n = normals

    # Toroidal finite-difference divergence of (nx, ny) -> positive on convex ridges, negative in crevices.
    dnx = 0.5 * (np.roll(n[..., 0], -1, axis=1) - np.roll(n[..., 0], 1, axis=1))
    dny = 0.5 * (np.roll(n[..., 1], 1, axis=0) - np.roll(n[..., 1], -1, axis=0))
    curv = np.clip(dnx + dny, -1.0, 1.0)
    # Also slightly darken steep grazing crevices (low nz).
    steep_ao = np.clip(n[..., 2], 0.35, 1.0)
    factor = (1.0 + curv * strength) * (1.0 - (1.0 - steep_ao) * strength * 0.6)
    out = np.clip(rgb * factor[..., None], 0.0, 255.0).astype(np.uint8)
    return Image.fromarray(out, mode="RGB")


def extract_emissive(
    albedo: Image.Image,
    target_rgb: tuple[int, int, int],
    chroma_min: float = 0.11,
    lum_min: float = 0.48,
    hue_tol_deg: float = 48.0,
) -> Image.Image:
    """Extract crisp self-lit emissive cracks/vents in OKLab; pure black elsewhere.

    Avoids wide soft glow halos so engine HDR emissive + dynamic lights own the glow.
    """
    rgb = np.asarray(albedo.convert("RGB"), dtype=np.uint8)
    lab = rgb_to_oklab(rgb)
    t_lab = rgb_to_oklab(np.array([[target_rgb]], dtype=np.uint8))[0, 0]

    chroma = np.hypot(lab[..., 1], lab[..., 2])
    lum = lab[..., 0]
    hue = np.degrees(np.arctan2(lab[..., 2], lab[..., 1]))
    t_hue = float(np.degrees(np.arctan2(t_lab[2], t_lab[1])))
    dh = np.abs((hue - t_hue + 180.0) % 360.0 - 180.0)

    mask = (chroma >= chroma_min) & (lum >= lum_min) & (dh <= hue_tol_deg)
    # Keep emissive strictly localized (never let >18% of a body tile glow).
    if mask.mean() > 0.18:
        score = np.where(mask, chroma * 1.4 + lum, -1.0)
        thresh = float(np.quantile(score, 0.86))
        mask = mask & (score >= thresh)

    out = np.zeros_like(rgb)
    out[mask] = rgb[mask]
    return Image.fromarray(out, mode="RGB")


def make_tile_preview(img: Image.Image, reps: int = 2, scale: int = 2) -> Image.Image:
    """Create a 2x2 nearest-neighbor tiling preview to inspect seams visually."""
    w, h = img.size
    tiled = Image.new("RGB", (w * reps, h * reps))
    rgb = img.convert("RGB")
    for ry in range(reps):
        for rx in range(reps):
            tiled.paste(rgb, (rx * w, ry * h))
    if scale > 1:
        tiled = tiled.resize((tiled.width * scale, tiled.height * scale), Image.Resampling.NEAREST)
    return tiled


def write_engine_rgba(img: Image.Image, rgba_path: Path) -> int:
    """Write tightly packed RGBA8 bytes (`W * H * 4`, alpha=255) for Bevy `Image::new`."""
    rgba = img.convert("RGBA")
    arr = np.asarray(rgba, dtype=np.uint8).copy()
    arr[..., 3] = 255
    raw = arr.tobytes()
    rgba_path.parent.mkdir(parents=True, exist_ok=True)
    rgba_path.write_bytes(raw)
    return len(raw)


def process_enemy_texture(
    raw_albedo_path: Path,
    out_dir: Path,
    review_dir: Path,
    enemy_id: str,
    size: int = 128,
    palette_path: Path | None = None,
    palette_strength: float = 0.85,
    seam_blend: float = 0.14,
    raw_normal_path: Path | None = None,
    cavity_ao: float = 0.18,
    emissive_target_rgb: tuple[int, int, int] | None = None,
) -> dict:
    """Run the full post-processing pipeline on one enemy texture."""
    raw_img = Image.open(raw_albedo_path).convert("RGB")
    sq = crop_square_safe(raw_img)

    # Seamless blend at working resolution (4x target) before final retro downsample.
    work_size = min(sq.width, max(size * 4, 512))
    work = sq.resize((work_size, work_size), Image.Resampling.LANCZOS)
    seam_before = measure_seam_rms(np.asarray(work))
    work_seamless = Image.fromarray(make_seamless(np.asarray(work), blend_frac=seam_blend), mode="RGB")

    albedo = downsample_retro(work_seamless, size=size)

    normal_saved: str | None = None
    if raw_normal_path is not None and raw_normal_path.exists():
        n_raw = crop_square_safe(Image.open(raw_normal_path).convert("RGB"))
        n_dec = decode_dense_normals(n_raw.resize((work_size, work_size), Image.Resampling.BILINEAR))
        # Blend normal map seamlessly too so cavity AO has zero edge seams.
        n_enc = np.asarray(encode_normals(n_dec))
        n_seamless = decode_dense_normals(Image.fromarray(make_seamless(n_enc, blend_frac=seam_blend)))
        # Note: decode_dense_normals flips X once; revert that second flip for already-decoded normals.
        n_seamless[..., 0] = -n_seamless[..., 0]
        albedo = bake_cavity_ao(albedo, n_seamless, strength=cavity_ao)
        n_small = encode_normals(n_seamless).resize((size, size), Image.Resampling.BILINEAR)
        n_out = review_dir / f"{enemy_id}_normal.png"
        n_out.parent.mkdir(parents=True, exist_ok=True)
        n_small.save(n_out)
        normal_saved = str(n_out)

    pal = load_palette(palette_path)
    albedo_locked, mean_oklab_delta = quantize(albedo, pal, strength=palette_strength)
    seam_after = measure_seam_rms(np.asarray(albedo_locked))

    out_dir.mkdir(parents=True, exist_ok=True)
    review_dir.mkdir(parents=True, exist_ok=True)

    albedo_png = out_dir / f"{enemy_id}_albedo.png"
    albedo_rgba = out_dir / f"{enemy_id}_albedo.rgba"
    albedo_locked.save(albedo_png)
    albedo_bytes = write_engine_rgba(albedo_locked, albedo_rgba)

    preview_path = review_dir / f"{enemy_id}_tile_2x2.png"
    make_tile_preview(albedo_locked, reps=2, scale=2).save(preview_path)

    emissive_info: dict | None = None
    if emissive_target_rgb is not None:
        em = extract_emissive(albedo_locked, emissive_target_rgb)
        em_arr = np.asarray(em)
        lit_frac = float(np.mean(np.any(em_arr > 0, axis=-1)))
        if lit_frac > 0.001:
            em_png = out_dir / f"{enemy_id}_emissive.png"
            em_rgba = out_dir / f"{enemy_id}_emissive.rgba"
            em.save(em_png)
            em_bytes = write_engine_rgba(em, em_rgba)
            emissive_info = {
                "png": em_png.name,
                "rgba": em_rgba.name,
                "bytes": em_bytes,
                "lit_fraction": round(lit_frac, 4),
            }

    return {
        "enemy": enemy_id,
        "size": size,
        "albedo_png": albedo_png.name,
        "albedo_rgba": albedo_rgba.name,
        "albedo_bytes": albedo_bytes,
        "emissive": emissive_info,
        "normal_archive": normal_saved,
        "tile_preview": str(preview_path),
        "seam_rms_before": seam_before,
        "seam_rms_after": seam_after,
        "mean_oklab_delta": round(mean_oklab_delta, 4),
    }
