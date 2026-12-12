#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10,<3.14"
# dependencies = [
#   "pillow>=10.0",
#   "numpy>=1.26",
#   "scipy>=1.12",
#   "trimesh>=4.0",
#   "xatlas>=0.0.9",
# ]
# ///
"""Pack a Hunyuan3D-2 `.glb` mesh + Nano Banana turnaround views into Segnale Debole `.smesh` + `.rgba`.

Pipeline:
  1. Load raw `.glb` mesh (from Hunyuan3D-2mv on GPU)
  2. Orient to Segnale Debole coordinates: feet at y = 0, centered in X/Z, facing -Z,
     scaled to the target enemy height (e.g. 3.35 m for Hell Baron).
  3. Optional decimation (if pymeshlab is installed or pre-decimated on the GPU host)
  4. If the `.glb` lacks a baked UV texture (white mesh), unwrap with `xatlas` and bake
     a clean 512x512 / 1024x1024 hand-painted texture directly from the 4 orthographic
     Nano Banana views (Front, Back, Left, mirrored Right) using depth-tested visibility
     projection + normal-angle weighting + UV seam dilation.
  5. Optional OKLab palette harmonization + crisp molten/glow emissive map extraction.
  6. Export:
       - `<out_dir>/<slug>.smesh`         (SMH1 binary: positions, normals, UVs, u32 indices)
       - `<out_dir>/<slug>_albedo.rgba`   (+ `.png` review copy)
       - `<out_dir>/<slug>_emissive.rgba` (+ `.png` review copy, if glowing pixels found)
"""

from __future__ import annotations

import argparse
from pathlib import Path
import struct
import warnings

import numpy as np
from PIL import Image
from scipy.ndimage import distance_transform_edt, label
import trimesh

from palette import DEFAULT_PALETTE_PATH, load_palette, oklab_to_rgb, quantize, rgb_to_oklab
from postprocess import write_engine_rgba

MAGIC = b"SMH1"
FLAG_LINEAR_FILTER = 1


def cutout_rgba(path: Path) -> np.ndarray:
    """Cut out solid flat background via border flood-fill -> RGBA uint8 (H, W, 4)."""
    im = Image.open(path).convert("RGBA")
    arr = np.asarray(im, dtype=np.uint8)
    # If already has meaningful transparency, trust it.
    if (arr[..., 3] < 128).mean() > 0.05:
        return arr
    rgb = arr[..., :3].astype(np.int16)
    bg = np.median(rgb[:20, :20].reshape(-1, 3), axis=0)
    diff = np.max(np.abs(rgb - bg), axis=-1)
    lbl, _ = label(diff < 24)
    border = set(np.unique(np.concatenate([lbl[0, :], lbl[-1, :], lbl[:, 0], lbl[:, -1]])))
    border.discard(0)
    is_bg = np.isin(lbl, list(border))
    out = arr.copy()
    out[..., 3] = np.where(is_bg, 0, 255).astype(np.uint8)
    return out


def align_mesh_to_segnale(
    mesh: trimesh.Trimesh,
    target_height: float,
    yaw_deg: float = 0.0,
    base_y: float = 0.0,
    center_y: bool = False,
    weapon_length: float | None = None,
    weapon_z_center: float = -0.18,
    weapon_y_center: float = 0.0,
) -> trimesh.Trimesh:
    """Rotate, prune stray micro-debris, center, and scale to enemy height or weapon Z-length."""
    m = mesh.copy()
    # Drop tiny floating decimation debris (< 1% of faces) while keeping intentional large parts.
    comps = m.split(only_watertight=False)
    if len(comps) > 1:
        total_f = max(len(m.faces), 1)
        kept = [c for c in comps if len(c.faces) >= max(16, int(0.01 * total_f))]
        if kept and len(kept) < len(comps):
            dropped = len(comps) - len(kept)
            print(f"Pruned {dropped} stray micro-component(s) from mesh")
            m = trimesh.util.concatenate(kept) if len(kept) > 1 else kept[0]
    if abs(yaw_deg) > 1e-4:
        rot = trimesh.transformations.rotation_matrix(np.radians(yaw_deg), [0.0, 1.0, 0.0])
        m.apply_transform(rot)

    bounds = m.bounds  # [[minx, miny, minz], [maxx, maxy, maxz]]
    size = bounds[1] - bounds[0]
    cx = 0.5 * (bounds[0, 0] + bounds[1, 0])
    cy = 0.5 * (bounds[0, 1] + bounds[1, 1])
    cz = 0.5 * (bounds[0, 2] + bounds[1, 2])
    min_y = float(bounds[0, 1])

    verts = m.vertices.copy()
    if weapon_length is not None and weapon_length > 0.0:
        z_span = float(size[2])
        if z_span < 1e-5:
            raise ValueError("Degenerate weapon mesh with zero Z span")
        scale = weapon_length / z_span
        verts[:, 0] = (verts[:, 0] - cx) * scale
        verts[:, 1] = (verts[:, 1] - cy) * scale + weapon_y_center
        verts[:, 2] = (verts[:, 2] - cz) * scale + weapon_z_center
    else:
        height = float(size[1])
        if height < 1e-5:
            raise ValueError("Degenerate mesh with zero height")
        scale = target_height / height
        verts[:, 0] = (verts[:, 0] - cx) * scale
        if center_y:
            verts[:, 1] = (verts[:, 1] - cy) * scale + base_y
        else:
            verts[:, 1] = (verts[:, 1] - min_y) * scale + base_y
        verts[:, 2] = (verts[:, 2] - cz) * scale
    m.vertices = verts
    m.fix_normals()
    return m


def _view_bbox_norm(rgba: np.ndarray) -> tuple[int, int, int, int]:
    ys, xs = np.where(rgba[..., 3] > 127)
    return int(xs.min()), int(ys.min()), int(xs.max()) + 1, int(ys.max()) + 1


def _smoothstep(e0: float, e1: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - e0) / (e1 - e0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def _bilateral_lab(
    lab: np.ndarray,
    mask: np.ndarray,
    group: np.ndarray | None = None,
    radius: int = 2,
    sigma_s: float = 1.3,
    sigma_r: float = 0.05,
    passes: int = 1,
) -> np.ndarray:
    """Edge-preserving bilateral smoothing in OKLab over `mask` texels only.

    `group` (int map) restricts mixing to texels of the same UV chart, so unrelated
    atlas islands that sit next to each other never bleed into one another.
    Range distance weighs lightness double so dark plate outlines and bright bevels
    stay crisp while low-contrast mottling averages out.
    """
    h, w = mask.shape
    out = lab.copy()
    pad = radius
    for _ in range(passes):
        src = np.pad(out, ((pad, pad), (pad, pad), (0, 0)), mode="edge")
        msk = np.pad(mask, pad, mode="constant")
        grp = np.pad(group, pad, mode="edge") if group is not None else None
        acc = np.zeros_like(out)
        wsum = np.zeros((h, w), dtype=np.float32)
        for dy in range(-radius, radius + 1):
            for dx in range(-radius, radius + 1):
                ws = np.exp(-(dx * dx + dy * dy) / (2.0 * sigma_s * sigma_s))
                if ws < 0.02:
                    continue
                nb = src[pad + dy : pad + dy + h, pad + dx : pad + dx + w]
                d = nb - out
                dr2 = 4.0 * d[..., 0] ** 2 + d[..., 1] ** 2 + d[..., 2] ** 2
                wt = ws * np.exp(-dr2 / (2.0 * sigma_r * sigma_r))
                wt = wt * msk[pad + dy : pad + dy + h, pad + dx : pad + dx + w]
                if grp is not None:
                    wt = wt * (grp[pad + dy : pad + dy + h, pad + dx : pad + dx + w] == group)
                acc += nb * wt[..., None]
                wsum += wt
        sm = acc / np.maximum(wsum, 1e-8)[..., None]
        out = np.where(mask[..., None] & (wsum[..., None] > 1e-6), sm, out).astype(np.float32)
    return out


def _bilinear_sample(img: np.ndarray, x: np.ndarray, y: np.ndarray) -> np.ndarray:
    """Bilinearly sample float image (H, W, C) at continuous pixel coordinates."""
    h, w = img.shape[:2]
    x = np.clip(x, 0.0, w - 1.0001)
    y = np.clip(y, 0.0, h - 1.0001)
    x0 = np.floor(x).astype(np.int32)
    y0 = np.floor(y).astype(np.int32)
    fx = (x - x0)[..., None]
    fy = (y - y0)[..., None]
    a = img[y0, x0]
    b = img[y0, x0 + 1]
    c = img[y0 + 1, x0]
    d = img[y0 + 1, x0 + 1]
    return (a * (1 - fx) + b * fx) * (1 - fy) + (c * (1 - fx) + d * fx) * fy


def _prepare_view(path: Path, taper_px: float = 3.0, flip: bool = False) -> tuple[np.ndarray, tuple[int, int, int, int]]:
    """Cut out a view and return (H, W, 4) float32 [r, g, b, soft_alpha] + hard silhouette bbox.

    - Soft alpha tapers to 0 over the outermost ~`taper_px` px of the silhouette, so the
      anti-aliased light-grey matte fringe can never contribute colour, and views fade out
      smoothly near their own silhouette (where projection is least reliable).
    - RGB is de-fringed: edge-band and background pixels take the nearest interior colour,
      so bilinear taps straddling the silhouette never pull in background grey.
    - A light edge-preserving bilateral pass in OKLab removes painterly speckle before the
      art is projected (cleaner than smoothing after it is scattered across atlas islands).
    """
    rgba = cutout_rgba(path)
    if flip:
        rgba = np.ascontiguousarray(rgba[:, ::-1, :])
    bbox = _view_bbox_norm(rgba)
    hard = rgba[..., 3] > 127
    dist_in = distance_transform_edt(hard)
    alpha = np.clip((dist_in - 0.75) / taper_px, 0.0, 1.0).astype(np.float32)
    core = dist_in > taper_px + 0.75
    _, idx = distance_transform_edt(~core, return_indices=True)
    rgb = rgba[..., :3].astype(np.float32) / 255.0
    core_rgb = rgb[idx[0], idx[1]]
    a3 = alpha[..., None]
    rgb = rgb * a3 + core_rgb * (1.0 - a3)

    lab = rgb_to_oklab(rgb)
    lab = _bilateral_lab(lab, np.ones(hard.shape, bool), radius=2, sigma_s=1.2, sigma_r=0.045, passes=1)
    rgb = oklab_to_rgb(lab, as_uint8=False).astype(np.float32)
    return np.dstack([rgb, alpha]).astype(np.float32), bbox


def _render_depth_map(
    verts: np.ndarray,
    faces: np.ndarray,
    u_coord: np.ndarray,
    v_coord: np.ndarray,
    depth: np.ndarray,
    res: int = 1024,
) -> np.ndarray:
    """Vectorized-per-triangle orthographic z-buffer in [0, res) for visibility occlusion."""
    zbuf = np.full((res, res), np.inf, dtype=np.float32)
    tri_u = np.clip(u_coord[faces] * (res - 1), 0, res - 1)
    tri_v = np.clip(v_coord[faces] * (res - 1), 0, res - 1)
    tri_z = depth[faces]

    umin = np.floor(tri_u.min(axis=1)).astype(np.int32)
    umax = np.ceil(tri_u.max(axis=1)).astype(np.int32)
    vmin = np.floor(tri_v.min(axis=1)).astype(np.int32)
    vmax = np.ceil(tri_v.max(axis=1)).astype(np.int32)

    for i in range(len(faces)):
        x0, x1 = umin[i], umax[i]
        y0, y1 = vmin[i], vmax[i]
        ax, bx, cx = tri_u[i]
        ay, by, cy = tri_v[i]
        denom = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy)
        if abs(denom) < 1e-6:
            continue
        inv_d = 1.0 / denom
        xs = np.arange(x0, x1 + 1, dtype=np.float32)[None, :]
        ys = np.arange(y0, y1 + 1, dtype=np.float32)[:, None]
        w0 = ((by - cy) * (xs - cx) + (cx - bx) * (ys - cy)) * inv_d
        w1 = ((cy - ay) * (xs - cx) + (ax - cx) * (ys - cy)) * inv_d
        w2 = 1.0 - w0 - w1
        inside = (w0 >= -1e-3) & (w1 >= -1e-3) & (w2 >= -1e-3)
        if not np.any(inside):
            continue
        z = w0 * tri_z[i, 0] + w1 * tri_z[i, 1] + w2 * tri_z[i, 2]
        patch = zbuf[y0 : y1 + 1, x0 : x1 + 1]
        closer = inside & (z < patch)
        patch[closer] = z[closer]
    return zbuf


def _uv_charts(faces: np.ndarray, n_verts: int) -> np.ndarray:
    """Chart id per face: faces sharing an unwrapped vertex belong to the same UV island."""
    from scipy.sparse import coo_matrix
    from scipy.sparse.csgraph import connected_components

    nf = len(faces)
    rows = np.repeat(np.arange(nf), 3)
    inc = coo_matrix((np.ones(nf * 3, np.int8), (rows, faces.reshape(-1))), shape=(nf, n_verts)).tocsr()
    adj = inc @ inc.T
    _, lbl = connected_components(adj, directed=False)
    return lbl.astype(np.int32)


def _rasterize_uv(
    verts: np.ndarray,
    normals: np.ndarray,
    faces: np.ndarray,
    uvs: np.ndarray,
    face_chart: np.ndarray,
    res: int,
    gutter_px: float,
) -> tuple[np.ndarray, np.ndarray, np.ndarray, np.ndarray, np.ndarray]:
    """Rasterize the UV atlas -> position / normal / chart maps.

    Texels whose centre lies inside a triangle are `inside`; texels up to `gutter_px`
    outside an island are conservatively filled from the *nearest* triangle with clamped
    barycentrics, so gutters carry the true surface colour just across the seam (bilinear
    and mip taps at island borders then stay clean instead of smearing neighbour colours).
    """
    pos_map = np.zeros((res, res, 3), dtype=np.float32)
    nrm_map = np.zeros((res, res, 3), dtype=np.float32)
    chart_map = np.full((res, res), -1, dtype=np.int32)
    inside_map = np.zeros((res, res), dtype=bool)
    edge_d = np.full((res, res), np.inf, dtype=np.float32)

    # Texel centres sit at (i + 0.5) / res in UV.
    tri_u = uvs[faces, 0] * res - 0.5
    tri_v = (1.0 - uvs[faces, 1]) * res - 0.5
    g = int(np.ceil(gutter_px))
    umin = np.clip(np.floor(tri_u.min(axis=1)).astype(np.int32) - g, 0, res - 1)
    umax = np.clip(np.ceil(tri_u.max(axis=1)).astype(np.int32) + g, 0, res - 1)
    vmin = np.clip(np.floor(tri_v.min(axis=1)).astype(np.int32) - g, 0, res - 1)
    vmax = np.clip(np.ceil(tri_v.max(axis=1)).astype(np.int32) + g, 0, res - 1)

    for i in range(len(faces)):
        x0, x1 = umin[i], umax[i]
        y0, y1 = vmin[i], vmax[i]
        ax, bx, cx = tri_u[i]
        ay, by, cy = tri_v[i]
        denom = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy)
        if abs(denom) < 1e-9:
            continue
        inv_d = 1.0 / denom
        xs = np.arange(x0, x1 + 1, dtype=np.float32)[None, :]
        ys = np.arange(y0, y1 + 1, dtype=np.float32)[:, None]
        w0 = ((by - cy) * (xs - cx) + (cx - bx) * (ys - cy)) * inv_d
        w1 = ((cy - ay) * (xs - cx) + (ax - cx) * (ys - cy)) * inv_d
        w2 = 1.0 - w0 - w1
        # Barycentric -> signed texel distance to each edge (edge i is opposite vertex i).
        area2 = abs(denom)
        l0 = np.hypot(bx - cx, by - cy)
        l1 = np.hypot(cx - ax, cy - ay)
        l2 = np.hypot(ax - bx, ay - by)
        d0 = w0 * area2 / max(l0, 1e-9)
        d1 = w1 * area2 / max(l1, 1e-9)
        d2 = w2 * area2 / max(l2, 1e-9)
        out_d = np.maximum(0.0, -np.minimum(np.minimum(d0, d1), d2))
        inside = out_d <= 1e-4
        near = (out_d <= gutter_px) & ~inside

        p_inside = inside_map[y0 : y1 + 1, x0 : x1 + 1]
        e_patch = edge_d[y0 : y1 + 1, x0 : x1 + 1]
        take = inside | (near & ~p_inside & (out_d < e_patch))
        if not np.any(take):
            continue
        cw = np.stack([np.maximum(w0, 0), np.maximum(w1, 0), np.maximum(w2, 0)], axis=-1)
        cw /= np.maximum(cw.sum(axis=-1, keepdims=True), 1e-8)
        vp = verts[faces[i]]
        vn = normals[faces[i]]
        p = cw @ vp
        n = cw @ vn
        pos_map[y0 : y1 + 1, x0 : x1 + 1][take] = p[take]
        nrm_map[y0 : y1 + 1, x0 : x1 + 1][take] = n[take]
        chart_map[y0 : y1 + 1, x0 : x1 + 1][take] = face_chart[i]
        e_patch[take] = np.where(inside, 0.0, out_d)[take]
        p_inside |= inside

    nrm_map /= np.linalg.norm(nrm_map, axis=-1, keepdims=True) + 1e-8
    covered = chart_map >= 0
    return pos_map, nrm_map, chart_map, inside_map, covered


def bake_multiview_uv_texture(
    mesh: trimesh.Trimesh,
    front_path: Path,
    side_path: Path,
    back_path: Path,
    tex_size: int = 512,
    supersample: int = 2,
    face_tame: float = 0.5,
) -> tuple[trimesh.Trimesh, Image.Image]:
    """Unwrap `mesh` with xatlas and bake a clean, smooth 4-view orthographic texture.

    Assumes `mesh` is already aligned in Segnale Debole coordinates:
      - Front faces -Z (viewer at -Z looking toward +Z: screen-right = -X, up = +Y)
      - Back faces +Z  (viewer at +Z looking toward -Z: screen-right = +X, up = +Y)
      - Left view (`side_path`, character facing left of image): viewer at +X looking -X
        (screen-right = +Z, up = +Y) -> character's nose at -Z appears on image LEFT!
      - Right view (horizontal flip of `side_path`): viewer at -X looking +X
        (screen-right = -Z, up = +Y) -> character's nose at -Z appears on image RIGHT!

    Smoothing strategy (stylized, hand-painted look without projection noise):
      1. Views are de-fringed, alpha-tapered and bilateral-smoothed before projection.
      2. Each texel samples every view *bilinearly*; view weights are continuous
         (smoothstep facing ramp x soft depth-visibility ramp x soft silhouette alpha), so
         Front/Side/Back cross-fade over diagonal surfaces instead of switching per texel.
      3. The atlas is baked at `supersample`x resolution, bilateral-smoothed in OKLab inside
         each UV chart only, then box-downsampled (anti-aliased, no cross-island bleed).
      4. Gutters are conservatively rasterized from the nearest triangle, then any
         remaining empty texels are dilated from the closest baked texel.
    """
    import xatlas

    v_raw = np.asarray(mesh.vertices, dtype=np.float32)
    f_raw = np.asarray(mesh.faces, dtype=np.uint32)
    n_raw = np.asarray(mesh.vertex_normals, dtype=np.float32)

    # Pack charts for the final texture size with real gutters (bilinear + mip safe).
    atlas = xatlas.Atlas()
    atlas.add_mesh(v_raw, f_raw, n_raw)
    pack = xatlas.PackOptions()
    pack.resolution = tex_size
    pack.padding = 8 if tex_size >= 1024 else (4 if tex_size >= 512 else 2)
    pack.bilinear = True
    pack.rotate_charts = True
    atlas.generate(pack_options=pack)
    vmapping, indices, uvs = atlas.get_mesh(0)
    verts = v_raw[vmapping]
    normals = n_raw[vmapping]
    faces = indices.astype(np.uint32)
    uvs = uvs.astype(np.float32)

    out_mesh = trimesh.Trimesh(vertices=verts, faces=faces, vertex_normals=normals, process=False)
    out_mesh.visual = trimesh.visual.TextureVisuals(uv=uvs)

    bake = tex_size * supersample
    face_chart = _uv_charts(faces.astype(np.int64), len(verts))
    pos_map, nrm_map, chart_map, inside_map, covered = _rasterize_uv(
        verts, normals, faces, uvs, face_chart, bake, gutter_px=2.0 * supersample + 0.5
    )

    views_src = [
        _prepare_view(front_path),
        _prepare_view(back_path),
        _prepare_view(side_path),
        _prepare_view(side_path, flip=True),
    ]

    bounds = out_mesh.bounds
    min_x, min_y, min_z = bounds[0]
    max_x, max_y, max_z = bounds[1]
    span_x = max(float(max_x - min_x), 1e-5)
    span_y = max(float(max_y - min_y), 1e-5)
    span_z = max(float(max_z - min_z), 1e-5)

    # (cam_dir_toward_viewer, horiz_fn(pos)->0..1, depth_fn(pos)->smaller_is_closer)
    cams = [
        (np.array([0.0, 0.0, -1.0], np.float32), lambda p: (max_x - p[..., 0]) / span_x, lambda p: (p[..., 2] - min_z) / span_z),
        (np.array([0.0, 0.0, 1.0], np.float32), lambda p: (p[..., 0] - min_x) / span_x, lambda p: (max_z - p[..., 2]) / span_z),
        (np.array([1.0, 0.0, 0.0], np.float32), lambda p: (p[..., 2] - min_z) / span_z, lambda p: (max_x - p[..., 0]) / span_x),
        (np.array([-1.0, 0.0, 0.0], np.float32), lambda p: (max_z - p[..., 2]) / span_z, lambda p: (p[..., 0] - min_x) / span_x),
    ]

    accum = np.zeros((bake, bake, 3), dtype=np.float32)
    accum_w = np.zeros((bake, bake), dtype=np.float32)
    fb_accum = np.zeros((bake, bake, 3), dtype=np.float32)
    fb_w = np.zeros((bake, bake), dtype=np.float32)
    z_res = 1024
    pv = (max_y - pos_map[..., 1]) / span_y

    for (img, (bx0, by0, bx1, by1)), (cam_dir, u_fn, z_fn) in zip(views_src, cams):
        bw = max(bx1 - bx0 - 1, 1)
        bh = max(by1 - by0 - 1, 1)

        vu = u_fn(verts)
        vv = (max_y - verts[:, 1]) / span_y
        zbuf = _render_depth_map(verts, faces, vu, vv, z_fn(verts), res=z_res)
        zfin = np.where(np.isfinite(zbuf), zbuf, np.nan)
        pu = u_fn(pos_map)
        pz = z_fn(pos_map)
        # Conservative 2x2 depth lookup: nearest surface among the bilinear footprint.
        gx = np.clip(pu * (z_res - 1), 0, z_res - 1.0001)
        gy = np.clip(pv * (z_res - 1), 0, z_res - 1.0001)
        gx0 = np.floor(gx).astype(np.int32)
        gy0 = np.floor(gy).astype(np.int32)
        zs = np.stack([zfin[gy0, gx0], zfin[gy0, gx0 + 1], zfin[gy0 + 1, gx0], zfin[gy0 + 1, gx0 + 1]])
        with warnings.catch_warnings(), np.errstate(all="ignore"):
            warnings.simplefilter("ignore", RuntimeWarning)  # all-NaN footprints = background
            zmax = np.nanmax(zs, axis=0)
            zmin = np.nanmin(zs, axis=0)
        # Within the footprint, accept the texel if it is near ANY of the sampled depths
        # (prevents silhouette self-occlusion) via a smooth ramp instead of a hard cut.
        dz = np.where(np.isfinite(zmin), np.minimum(np.abs(pz - zmin), np.abs(pz - zmax)), 0.0)
        dz = np.where(pz <= np.nan_to_num(zmin, nan=np.inf), 0.0, dz)
        visible = 1.0 - _smoothstep(0.02, 0.07, dz)

        dot = np.sum(nrm_map * cam_dir[None, None, :], axis=-1)
        facing = _smoothstep(0.04, 0.42, dot) * np.clip(dot, 0.0, 1.0) ** 3

        sampled = _bilinear_sample(img, bx0 + pu * bw, by0 + pv * bh)
        col = sampled[..., :3]
        alpha = sampled[..., 3]

        w = np.where(covered, facing * visible * alpha, 0.0).astype(np.float32)
        accum += col * w[..., None]
        accum_w += w

        # Fallback (recessed creases / armpits): ignore visibility, keep alpha soft.
        fw = np.where(covered, (np.clip(dot, 0.0, 1.0) + 0.05) ** 2 * np.maximum(alpha, 0.02), 0.0).astype(np.float32)
        fb_accum += col * fw[..., None]
        fb_w += fw

    # Blend the fallback in smoothly where primary coverage is weak (no hard switch).
    fb_mix = 1.0 - _smoothstep(0.0, 0.02, accum_w)
    prim = accum / np.maximum(accum_w, 1e-8)[..., None]
    fb = fb_accum / np.maximum(fb_w, 1e-8)[..., None]
    rgb = prim * (1.0 - fb_mix[..., None]) + fb * fb_mix[..., None]
    has_col = covered & ((accum_w > 1e-6) | (fb_w > 1e-6))

    # --- Edge-preserving smoothing in OKLab, per UV chart ---------------------------------
    lab = rgb_to_oklab(np.clip(rgb, 0.0, 1.0))
    lab = _bilateral_lab(lab, has_col, group=chart_map, radius=2, sigma_s=1.4, sigma_r=0.055, passes=2)

    # --- Tame pale glare on the face/snout (reddish, mid-chroma, bright, head region) -----
    if face_tame > 0.0:
        rel_y = (pos_map[..., 1] - min_y) / span_y
        head = _smoothstep(0.80, 0.86, rel_y) * _smoothstep(0.0, 0.08, (0.5 * (min_z + max_z) - pos_map[..., 2]) / span_z + 0.15)
        L = lab[..., 0]
        C = np.hypot(lab[..., 1], lab[..., 2])
        hue = np.degrees(np.arctan2(lab[..., 2], lab[..., 1]))
        skin = _smoothstep(70.0, 50.0, hue) * _smoothstep(-25.0, -5.0, hue) * _smoothstep(0.03, 0.06, C) * (1.0 - _smoothstep(0.13, 0.16, C))
        knee = 0.56
        excess = np.maximum(L - knee, 0.0)
        amt = face_tame * head * skin * has_col
        lab[..., 0] = L - excess * 0.55 * amt
        # Pull washed-out highlights back toward the saturated demon-red they glare off.
        lab[..., 1:] *= (1.0 + 0.25 * amt * _smoothstep(0.0, 0.12, excess))[..., None]

    rgb = oklab_to_rgb(lab, as_uint8=False).astype(np.float32)

    # --- Box-downsample supersampled bake (validity-weighted) -----------------------------
    s = supersample
    if s > 1:
        wv = has_col.astype(np.float32)
        num = (rgb * wv[..., None]).reshape(tex_size, s, tex_size, s, 3).sum(axis=(1, 3))
        den = wv.reshape(tex_size, s, tex_size, s).sum(axis=(1, 3))
        rgb = num / np.maximum(den, 1e-8)[..., None]
        has_col = den > 0
    tex = np.clip(np.round(rgb * 255.0), 0, 255).astype(np.uint8)
    tex[~has_col] = 0

    # Dilate remaining gutter texels from the nearest baked texel (mip/bilinear safe).
    if np.any(has_col) and not np.all(has_col):
        _, idx = distance_transform_edt(~has_col, return_indices=True)
        tex[~has_col] = tex[idx[0][~has_col], idx[1][~has_col]]

    return out_mesh, Image.fromarray(tex, mode="RGB")


def extract_emissive_hysteresis(
    albedo: Image.Image,
    target_rgb: tuple[int, int, int],
    seed_chroma: float = 0.12,
    seed_lum: float = 0.58,
    grow_chroma: float = 0.095,
    grow_lum: float = 0.50,
    hue_tol_deg: float = 24.0,
) -> Image.Image:
    """Molten crack / eye / vent emissive mask with hysteresis thresholding in OKLab.

    Strongly saturated hot-orange texels seed the mask; it then grows only into
    *connected* slightly weaker texels of the same hue, so the full length of each crack
    (softened by bake smoothing) lights up without picking up the dull red skin, whose
    chroma overlaps the weak band but is never connected to a seed.
    """
    rgb = np.asarray(albedo.convert("RGB"), dtype=np.uint8)
    lab = rgb_to_oklab(rgb)
    t_lab = rgb_to_oklab(np.array([[target_rgb]], dtype=np.uint8))[0, 0]
    chroma = np.hypot(lab[..., 1], lab[..., 2])
    lum = lab[..., 0]
    hue = np.degrees(np.arctan2(lab[..., 2], lab[..., 1]))
    t_hue = float(np.degrees(np.arctan2(t_lab[2], t_lab[1])))
    dh = np.abs((hue - t_hue + 180.0) % 360.0 - 180.0)

    hue_ok = dh <= hue_tol_deg
    seed = hue_ok & (chroma >= seed_chroma) & (lum >= seed_lum)
    weak = hue_ok & (chroma >= grow_chroma) & (lum >= grow_lum)
    lbl, n = label(weak | seed, structure=np.ones((3, 3), bool))
    keep = np.zeros(n + 1, bool)
    keep[np.unique(lbl[seed])] = True
    keep[0] = False
    mask = keep[lbl]

    out = np.zeros_like(rgb)
    out[mask] = rgb[mask]
    return Image.fromarray(out, mode="RGB")


def write_smesh(mesh: trimesh.Trimesh, path: Path, linear_filter: bool = True) -> int:
    verts = np.asarray(mesh.vertices, dtype="<f4")
    norms = np.asarray(mesh.vertex_normals, dtype="<f4")
    uvs = np.asarray(mesh.visual.uv, dtype="<f4")
    # Bevy uses top-left V=0; standard glTF/xatlas V=0 is bottom-left -> flip V.
    uvs_bevy = np.column_stack([uvs[:, 0], 1.0 - uvs[:, 1]]).astype("<f4")
    indices = np.asarray(mesh.faces, dtype="<u4").reshape(-1)
    flags = FLAG_LINEAR_FILTER if linear_filter else 0

    header = struct.pack("<4sIII", MAGIC, len(verts), len(indices), flags)
    payload = header + verts.tobytes() + norms.tobytes() + uvs_bevy.tobytes() + indices.tobytes()
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(payload)
    return len(payload)


def main() -> None:
    ap = argparse.ArgumentParser(description="Pack a sculpted GLB + Nano Banana views into .smesh + .rgba.")
    ap.add_argument("--glb", type=Path, required=True, help="Input .glb mesh from Hunyuan3D-2mv.")
    ap.add_argument("--slug", required=True, help="Enemy slug (e.g. hell_baron).")
    ap.add_argument("--height", type=float, default=3.35, help="Target model height in meters (feet to top).")
    ap.add_argument("--weapon-length", type=float, default=None, help="Scale weapon by total Z length instead of Y height.")
    ap.add_argument("--weapon-z-center", type=float, default=-0.18, help="Weapon Z center in viewmodel space.")
    ap.add_argument("--weapon-y-center", type=float, default=0.0, help="Weapon Y center in viewmodel space.")
    ap.add_argument("--base-y", type=float, default=0.0, help="Vertical offset for mesh bottom (or center if --center-y).")
    ap.add_argument("--center-y", action="store_true", help="Center mesh vertically around --base-y (e.g. Cacodemon).")
    ap.add_argument("--yaw-deg", type=float, default=180.0, help="Yaw rotation to make character face -Z.")
    ap.add_argument("--front", type=Path, default=None, help="Front view PNG for orthographic UV bake.")
    ap.add_argument("--side", type=Path, default=None, help="Left-facing side view PNG.")
    ap.add_argument("--back", type=Path, default=None, help="Back view PNG.")
    ap.add_argument("--tex-size", type=int, default=512, choices=(256, 512, 1024))
    ap.add_argument("--palette-strength", type=float, default=0.2, help="Gentle OKLab palette harmonization (0..1).")
    ap.add_argument("--emissive-rgb", default="250,118,14", help="Target RGB for emissive extraction, or 'none'.")
    ap.add_argument("--nearest", action="store_true", help="Use nearest-neighbor texel filtering.")
    ap.add_argument("--write-rgba", action="store_true", help="Also emit legacy raw .rgba files alongside PNGs.")
    ap.add_argument("--out-dir", type=Path, default=Path("assets/enemies"), help="Output directory.")
    args = ap.parse_args()

    loaded = trimesh.load(args.glb, force="mesh")
    if isinstance(loaded, trimesh.Scene):
        loaded = trimesh.util.concatenate(list(loaded.geometry.values()))
    mesh = align_mesh_to_segnale(
        loaded,
        target_height=args.height,
        yaw_deg=args.yaw_deg,
        base_y=args.base_y,
        center_y=args.center_y,
        weapon_length=args.weapon_length,
        weapon_z_center=args.weapon_z_center,
        weapon_y_center=args.weapon_y_center,
    )

    # Use existing baked texture if present, otherwise bake from our 3 Nano Banana views.
    albedo_img: Image.Image | None = None
    if hasattr(mesh.visual, "material") and getattr(mesh.visual.material, "baseColorTexture", None) is not None:
        albedo_img = mesh.visual.material.baseColorTexture.convert("RGB").resize((args.tex_size, args.tex_size), Image.Resampling.LANCZOS)
    elif args.front and args.side and args.back:
        print(f"Unwrapping & baking {args.tex_size}x{args.tex_size} 4-view texture from Nano Banana views...")
        mesh, albedo_img = bake_multiview_uv_texture(mesh, args.front, args.side, args.back, tex_size=args.tex_size)
    else:
        raise SystemExit("GLB has no texture and --front/--side/--back were not provided.")

    if args.palette_strength > 0.0:
        pal = load_palette(DEFAULT_PALETTE_PATH)
        albedo_img, delta = quantize(albedo_img, pal, strength=args.palette_strength, coherent=0.0)
        print(f"OKLab harmonized (strength={args.palette_strength}): mean delta={delta:.4f}")

    args.out_dir.mkdir(parents=True, exist_ok=True)
    smesh_path = args.out_dir / f"{args.slug}.smesh"
    albedo_png = args.out_dir / f"{args.slug}_albedo.png"

    smesh_bytes = write_smesh(mesh, smesh_path, linear_filter=not args.nearest)
    albedo_img.save(albedo_png, optimize=True)
    print(f"Wrote {smesh_path} ({smesh_bytes} B, verts={len(mesh.vertices)}, tris={len(mesh.faces)})")
    print(f"Wrote {albedo_png} ({albedo_png.stat().st_size} B)")
    if args.write_rgba:
        albedo_rgba = args.out_dir / f"{args.slug}_albedo.rgba"
        rgba_bytes = write_engine_rgba(albedo_img, albedo_rgba)
        print(f"Wrote {albedo_rgba} ({rgba_bytes} B)")

    if args.emissive_rgb.lower() != "none":
        rgb = tuple(int(x) for x in args.emissive_rgb.split(","))
        em = extract_emissive_hysteresis(albedo_img, target_rgb=rgb)
        em_lit = float(np.mean(np.any(np.asarray(em) > 0, axis=-1)))
        if em_lit > 0.0005:
            em_png = args.out_dir / f"{args.slug}_emissive.png"
            # Cap emissive at 512px for weapons, 256px for enemies (tiny compressed PNG).
            em_cap = 512 if args.weapon_length is not None else 256
            if em.width > em_cap:
                em = em.resize((em_cap, em_cap), Image.Resampling.LANCZOS)
            em.save(em_png, optimize=True)
            print(f"Wrote {em_png} ({em_png.stat().st_size} B, lit={em_lit:.2%})")
            if args.write_rgba:
                em_rgba = args.out_dir / f"{args.slug}_emissive.rgba"
                write_engine_rgba(em, em_rgba)


if __name__ == "__main__":
    main()
