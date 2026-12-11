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

import numpy as np
from PIL import Image
from scipy.ndimage import distance_transform_edt, label
import trimesh

from palette import DEFAULT_PALETTE_PATH, load_palette, quantize
from postprocess import extract_emissive, write_engine_rgba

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
) -> trimesh.Trimesh:
    """Rotate, center X/Z, place feet at y = 0, and scale height to `target_height`."""
    m = mesh.copy()
    if abs(yaw_deg) > 1e-4:
        rot = trimesh.transformations.rotation_matrix(np.radians(yaw_deg), [0.0, 1.0, 0.0])
        m.apply_transform(rot)

    bounds = m.bounds  # [[minx, miny, minz], [maxx, maxy, maxz]]
    size = bounds[1] - bounds[0]
    height = float(size[1])
    if height < 1e-5:
        raise ValueError("Degenerate mesh with zero height")
    scale = target_height / height
    cx = 0.5 * (bounds[0, 0] + bounds[1, 0])
    cz = 0.5 * (bounds[0, 2] + bounds[1, 2])
    min_y = float(bounds[0, 1])

    verts = m.vertices.copy()
    verts[:, 0] = (verts[:, 0] - cx) * scale
    verts[:, 1] = (verts[:, 1] - min_y) * scale
    verts[:, 2] = (verts[:, 2] - cz) * scale
    m.vertices = verts
    m.fix_normals()
    return m


def _view_bbox_norm(rgba: np.ndarray) -> tuple[int, int, int, int]:
    ys, xs = np.where(rgba[..., 3] > 127)
    return int(xs.min()), int(ys.min()), int(xs.max()) + 1, int(ys.max()) + 1


def _render_depth_map(
    verts: np.ndarray,
    faces: np.ndarray,
    u_coord: np.ndarray,
    v_coord: np.ndarray,
    depth: np.ndarray,
    res: int = 512,
) -> np.ndarray:
    """Fast vectorized orthographic z-buffer in [0, res) for visibility occlusion."""
    zbuf = np.full((res, res), np.inf, dtype=np.float32)
    tri_u = np.clip(u_coord[faces] * (res - 1), 0, res - 1)
    tri_v = np.clip(v_coord[faces] * (res - 1), 0, res - 1)
    tri_z = depth[faces]

    # Bounding boxes per triangle
    umin = np.floor(tri_u.min(axis=1)).astype(np.int32)
    umax = np.ceil(tri_u.max(axis=1)).astype(np.int32)
    vmin = np.floor(tri_v.min(axis=1)).astype(np.int32)
    vmax = np.ceil(tri_v.max(axis=1)).astype(np.int32)

    for i in range(len(faces)):
        x0, x1 = umin[i], umax[i]
        y0, y1 = vmin[i], vmax[i]
        if x1 < x0 or y1 < y0:
            continue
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
        inside = (w0 >= -1e-4) & (w1 >= -1e-4) & (w2 >= -1e-4)
        if not np.any(inside):
            continue
        z = w0 * tri_z[i, 0] + w1 * tri_z[i, 1] + w2 * tri_z[i, 2]
        patch = zbuf[y0 : y1 + 1, x0 : x1 + 1]
        closer = inside & (z < patch)
        patch[closer] = z[closer]
    return zbuf


def bake_multiview_uv_texture(
    mesh: trimesh.Trimesh,
    front_path: Path,
    side_path: Path,
    back_path: Path,
    tex_size: int = 512,
) -> tuple[trimesh.Trimesh, Image.Image]:
    """Unwrap `mesh` with xatlas and bake a clean 4-view orthographic texture.

    Assumes `mesh` is already aligned in Segnale Debole coordinates:
      - Front faces -Z (viewer at -Z looking toward +Z: screen-right = -X, up = +Y)
      - Back faces +Z  (viewer at +Z looking toward -Z: screen-right = +X, up = +Y)
      - Left view (`side_path`, character facing left of image): viewer at +X looking -X
        (screen-right = +Z, up = +Y) -> character's nose at -Z appears on image LEFT!
      - Right view (horizontal flip of `side_path`): viewer at -X looking +X
        (screen-right = -Z, up = +Y) -> character's nose at -Z appears on image RIGHT!
    """
    import xatlas

    v_raw = np.asarray(mesh.vertices, dtype=np.float32)
    f_raw = np.asarray(mesh.faces, dtype=np.uint32)
    n_raw = np.asarray(mesh.vertex_normals, dtype=np.float32)

    vmapping, indices, uvs = xatlas.parametrize(v_raw, f_raw)
    verts = v_raw[vmapping]
    normals = n_raw[vmapping]
    faces = indices.astype(np.uint32)
    uvs = uvs.astype(np.float32)

    # Build unwrapped trimesh
    out_mesh = trimesh.Trimesh(vertices=verts, faces=faces, vertex_normals=normals, process=False)
    out_mesh.visual = trimesh.visual.TextureVisuals(uv=uvs)

    # Rasterize UV atlas -> (pos_map, nrm_map, valid_mask)
    pos_map = np.zeros((tex_size, tex_size, 3), dtype=np.float32)
    nrm_map = np.zeros((tex_size, tex_size, 3), dtype=np.float32)
    valid = np.zeros((tex_size, tex_size), dtype=bool)

    tri_u = np.clip(uvs[faces, 0] * (tex_size - 1), 0, tex_size - 1)
    tri_v = np.clip((1.0 - uvs[faces, 1]) * (tex_size - 1), 0, tex_size - 1)
    umin = np.floor(tri_u.min(axis=1)).astype(np.int32)
    umax = np.ceil(tri_u.max(axis=1)).astype(np.int32)
    vmin = np.floor(tri_v.min(axis=1)).astype(np.int32)
    vmax = np.ceil(tri_v.max(axis=1)).astype(np.int32)

    for i in range(len(faces)):
        x0, x1 = umin[i], umax[i]
        y0, y1 = vmin[i], vmax[i]
        if x1 < x0 or y1 < y0:
            continue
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
        vp = verts[faces[i]]  # (3, 3)
        vn = normals[faces[i]]
        p = w0[..., None] * vp[0] + w1[..., None] * vp[1] + w2[..., None] * vp[2]
        n = w0[..., None] * vn[0] + w1[..., None] * vn[1] + w2[..., None] * vn[2]
        p_patch = pos_map[y0 : y1 + 1, x0 : x1 + 1]
        n_patch = nrm_map[y0 : y1 + 1, x0 : x1 + 1]
        v_patch = valid[y0 : y1 + 1, x0 : x1 + 1]
        p_patch[inside] = p[inside]
        n_patch[inside] = n[inside]
        v_patch[inside] = True

    nrm_len = np.linalg.norm(nrm_map, axis=-1, keepdims=True) + 1e-8
    nrm_map /= nrm_len

    # Load 4 orthographic views (front, back, left, right=flipped left)
    front_rgba = cutout_rgba(front_path)
    side_rgba = cutout_rgba(side_path)
    back_rgba = cutout_rgba(back_path)
    right_rgba = np.ascontiguousarray(side_rgba[:, ::-1, :])

    bounds = out_mesh.bounds
    min_x, min_y, min_z = bounds[0]
    max_x, max_y, max_z = bounds[1]
    span_x = max(float(max_x - min_x), 1e-5)
    span_y = max(float(max_y - min_y), 1e-5)
    span_z = max(float(max_z - min_z), 1e-5)

    # Define projection cameras in Segnale Debole space (front faces -Z, up = +Y):
    # Each entry: (rgba, cam_dir_toward_viewer, horiz_fn(pos)->0..1, depth_fn(pos)->smaller_is_closer)
    views = [
        # Front: camera at -Z looking +Z -> image left is +X (character's right), image right is -X
        (front_rgba, np.array([0.0, 0.0, -1.0], np.float32), lambda p: (max_x - p[..., 0]) / span_x, lambda p: (p[..., 2] - min_z) / span_z),
        # Back: camera at +Z looking -Z -> image left is -X, image right is +X
        (back_rgba, np.array([0.0, 0.0, 1.0], np.float32), lambda p: (p[..., 0] - min_x) / span_x, lambda p: (max_z - p[..., 2]) / span_z),
        # Left (facing left of image): camera at +X looking -X -> image left is -Z (nose), image right is +Z (back)
        (side_rgba, np.array([1.0, 0.0, 0.0], np.float32), lambda p: (p[..., 2] - min_z) / span_z, lambda p: (max_x - p[..., 0]) / span_x),
        # Right (facing right of image): camera at -X looking +X -> image left is +Z (back), image right is -Z (nose)
        (right_rgba, np.array([-1.0, 0.0, 0.0], np.float32), lambda p: (max_z - p[..., 2]) / span_z, lambda p: (p[..., 0] - min_x) / span_x),
    ]

    accum_rgb = np.zeros((tex_size, tex_size, 3), dtype=np.float32)
    accum_w = np.zeros((tex_size, tex_size), dtype=np.float32)
    z_res = 512

    for rgba, cam_dir, u_fn, z_fn in views:
        # Tight silhouette bounding box of the artwork in this view
        bx0, by0, bx1, by1 = _view_bbox_norm(rgba)
        bw = max(bx1 - bx0 - 1, 1)
        bh = max(by1 - by0 - 1, 1)

        # Build depth map for visibility testing
        vu = u_fn(verts)
        vv = (max_y - verts[:, 1]) / span_y
        vz = z_fn(verts)
        zbuf = _render_depth_map(verts, faces, vu, vv, vz, res=z_res)

        # Evaluate at valid UV texels
        pu = u_fn(pos_map)
        pv = (max_y - pos_map[..., 1]) / span_y
        pz = z_fn(pos_map)

        zi = np.clip(np.round(pv * (z_res - 1)).astype(np.int32), 0, z_res - 1)
        zj = np.clip(np.round(pu * (z_res - 1)).astype(np.int32), 0, z_res - 1)
        visible = pz <= (zbuf[zi, zj] + 0.045)

        dot = np.clip(np.sum(nrm_map * cam_dir[None, None, :], axis=-1), 0.0, 1.0)
        # Sample view image inside its tight silhouette bbox
        sx = np.clip(np.round(bx0 + pu * bw).astype(np.int32), 0, rgba.shape[1] - 1)
        sy = np.clip(np.round(by0 + pv * bh).astype(np.int32), 0, rgba.shape[0] - 1)
        sampled = rgba[sy, sx]
        opaque = sampled[..., 3] > 127

        # Weight heavily toward surfaces facing this camera & not occluded.
        w = np.where(valid & visible & opaque & (dot > 0.08), dot**3.5, 0.0)
        accum_rgb += sampled[..., :3].astype(np.float32) * w[..., None]
        accum_w += w

    # Secondary fallback pass without strict visibility (handles recessed creases/armpits)
    need_fill = valid & (accum_w < 1e-4)
    if np.any(need_fill):
        for rgba, cam_dir, u_fn, _ in views:
            bx0, by0, bx1, by1 = _view_bbox_norm(rgba)
            bw = max(bx1 - bx0 - 1, 1)
            bh = max(by1 - by0 - 1, 1)
            pu = u_fn(pos_map)
            pv = (max_y - pos_map[..., 1]) / span_y
            dot = np.clip(np.sum(nrm_map * cam_dir[None, None, :], axis=-1), 0.0, 1.0) + 0.05
            sx = np.clip(np.round(bx0 + pu * bw).astype(np.int32), 0, rgba.shape[1] - 1)
            sy = np.clip(np.round(by0 + pv * bh).astype(np.int32), 0, rgba.shape[0] - 1)
            sampled = rgba[sy, sx]
            opaque = sampled[..., 3] > 127
            w = np.where(need_fill & opaque, dot**2.0, 0.0)
            accum_rgb += sampled[..., :3].astype(np.float32) * w[..., None]
            accum_w += w

    has_col = accum_w > 1e-5
    tex = np.zeros((tex_size, tex_size, 3), dtype=np.uint8)
    tex[has_col] = np.clip(np.round(accum_rgb[has_col] / accum_w[has_col, None]), 0, 255).astype(np.uint8)

    # Dilate valid texels across UV island gutters (eliminates mip/bilinear edge seams!)
    if np.any(has_col) and not np.all(has_col):
        _, idx = distance_transform_edt(~has_col, return_indices=True)
        tex[~has_col] = tex[idx[0][~has_col], idx[1][~has_col]]

    return out_mesh, Image.fromarray(tex, mode="RGB")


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
    ap.add_argument("--yaw-deg", type=float, default=180.0, help="Yaw rotation to make character face -Z.")
    ap.add_argument("--front", type=Path, default=None, help="Front view PNG for orthographic UV bake.")
    ap.add_argument("--side", type=Path, default=None, help="Left-facing side view PNG.")
    ap.add_argument("--back", type=Path, default=None, help="Back view PNG.")
    ap.add_argument("--tex-size", type=int, default=512, choices=(256, 512, 1024))
    ap.add_argument("--palette-strength", type=float, default=0.35, help="Subtle OKLab palette harmonization (0..1).")
    ap.add_argument("--emissive-rgb", default="250,118,14", help="Target RGB for emissive extraction, or 'none'.")
    ap.add_argument("--nearest", action="store_true", help="Use nearest-neighbor texel filtering.")
    ap.add_argument("--out-dir", type=Path, default=Path("assets/enemies"), help="Output directory.")
    args = ap.parse_args()

    loaded = trimesh.load(args.glb, force="mesh")
    if isinstance(loaded, trimesh.Scene):
        loaded = trimesh.util.concatenate(list(loaded.geometry.values()))
    mesh = align_mesh_to_segnale(loaded, target_height=args.height, yaw_deg=args.yaw_deg)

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
    albedo_rgba = args.out_dir / f"{args.slug}_albedo.rgba"

    smesh_bytes = write_smesh(mesh, smesh_path, linear_filter=not args.nearest)
    albedo_img.save(albedo_png)
    rgba_bytes = write_engine_rgba(albedo_img, albedo_rgba)
    print(f"Wrote {smesh_path} ({smesh_bytes} B, verts={len(mesh.vertices)}, tris={len(mesh.faces)})")
    print(f"Wrote {albedo_rgba} ({rgba_bytes} B) + {albedo_png}")

    if args.emissive_rgb.lower() != "none":
        rgb = tuple(int(x) for x in args.emissive_rgb.split(","))
        em = extract_emissive(albedo_img, target_rgb=rgb, chroma_min=0.14, lum_min=0.52, hue_tol_deg=38.0)
        em_lit = float(np.mean(np.any(np.asarray(em) > 0, axis=-1)))
        if em_lit > 0.0005:
            em_png = args.out_dir / f"{args.slug}_emissive.png"
            em_rgba = args.out_dir / f"{args.slug}_emissive.rgba"
            em.save(em_png)
            write_engine_rgba(em, em_rgba)
            print(f"Wrote {em_rgba} (lit={em_lit:.2%})")


if __name__ == "__main__":
    main()
