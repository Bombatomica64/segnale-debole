#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10,<3.14"
# dependencies = [
#   "pillow>=10.0",
#   "numpy>=1.26",
#   "scipy>=1.12",
# ]
# ///
"""Auto-rig a packed `.smesh` (`SMH1`) enemy mesh into a GPU-skinned `.smesh` (`SMH2`).

Loads a per-enemy JSON rig preset (e.g. `art-src/enemies/hell_baron/rig_preset.json`),
computes mesh-topology geodesic skinning weights with edge-length-weighted Laplacian
smoothing, optional rigid armor cap snapping (e.g. pauldrons), and surgical jaw/mask
regions, validates every bone & mesh component loudly, and writes `SMH2` with the
`rig_type` ID encoded in header `flags` bits 8..15.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import struct

import numpy as np
from PIL import Image, ImageDraw
from scipy.sparse import csr_matrix, diags
from scipy.sparse.csgraph import connected_components, dijkstra

MAGIC_V1 = b"SMH1"
MAGIC_V2 = b"SMH2"

RIG_TYPE_IDS = {
    "humanoid14": 0,
    "floating_orb": 1,
    "rigid_sculpt": 2,
}


def read_smesh_v1_or_v2(path: Path) -> tuple[np.ndarray, np.ndarray, np.ndarray, np.ndarray, int]:
    """Read geometry from either SMH1 or SMH2 so re-rigging is idempotent."""
    data = path.read_bytes()
    magic = data[:4]
    if magic == MAGIC_V1:
        nv, ni, flags = struct.unpack_from("<III", data, 4)
        off = 16
        pos = np.frombuffer(data, dtype="<f4", count=nv * 3, offset=off).reshape(nv, 3).copy()
        off += nv * 12
        nrm = np.frombuffer(data, dtype="<f4", count=nv * 3, offset=off).reshape(nv, 3).copy()
        off += nv * 12
        uvs = np.frombuffer(data, dtype="<f4", count=nv * 2, offset=off).reshape(nv, 2).copy()
        off += nv * 8
        idx = np.frombuffer(data, dtype="<u4", count=ni, offset=off).copy()
        return pos, nrm, uvs, idx, flags
    if magic == MAGIC_V2:
        nv, ni, flags, nj = struct.unpack_from("<IIII", data, 4)
        off = 20 + nj * 16
        pos = np.frombuffer(data, dtype="<f4", count=nv * 3, offset=off).reshape(nv, 3).copy()
        off += nv * 12
        nrm = np.frombuffer(data, dtype="<f4", count=nv * 3, offset=off).reshape(nv, 3).copy()
        off += nv * 12
        uvs = np.frombuffer(data, dtype="<f4", count=nv * 2, offset=off).reshape(nv, 2).copy()
        off += nv * 8
        off += nv * 8 + nv * 16  # skip old joint indices + weights
        idx = np.frombuffer(data, dtype="<u4", count=ni, offset=off).copy()
        return pos, nrm, uvs, idx, flags
    raise ValueError(f"Unsupported smesh magic: {magic!r}")


def _weld_vertices(pos: np.ndarray, tol: float = 1e-4) -> tuple[np.ndarray, np.ndarray]:
    """Weld UV-seam duplicate vertices so geodesic diffusion crosses UV seams cleanly."""
    quant = np.round(pos / tol).astype(np.int64)
    _, unique_idx, inv = np.unique(quant, axis=0, return_index=True, return_inverse=True)
    return pos[unique_idx], inv


def _build_mesh_graph(u_pos: np.ndarray, u_faces: np.ndarray) -> tuple[csr_matrix, csr_matrix, float]:
    """Return (geodesic length graph, inverse-length weighted Laplacian step, median edge length)."""
    n = len(u_pos)
    e0 = u_faces[:, [0, 1]]
    e1 = u_faces[:, [1, 2]]
    e2 = u_faces[:, [2, 0]]
    edges = np.vstack([e0, e1, e2])
    edges = np.vstack([edges, edges[:, ::-1]])
    # Deduplicate directed edges so csr_matrix doesn't sum parallel lengths!
    edge_keys = edges[:, 0].astype(np.int64) * n + edges[:, 1].astype(np.int64)
    _, uniq_e = np.unique(edge_keys, return_index=True)
    edges = edges[uniq_e]

    lens = np.linalg.norm(u_pos[edges[:, 0]] - u_pos[edges[:, 1]], axis=1).astype(np.float32)
    lens = np.maximum(lens, 1e-5)
    median_edge = float(np.median(lens))

    geo_graph = csr_matrix((lens, (edges[:, 0], edges[:, 1])), shape=(n, n))
    # Inverse-edge-length weights make Laplacian diffusion invariant to vertex density!
    inv_len = 1.0 / np.maximum(lens, 0.25 * median_edge)
    w_adj = csr_matrix((inv_len, (edges[:, 0], edges[:, 1])), shape=(n, n))
    row_sum = np.asarray(w_adj.sum(axis=1)).reshape(-1)
    inv_row = np.where(row_sum > 0, 1.0 / np.maximum(row_sum, 1e-8), 0.0)
    lap_step = diags(inv_row) @ w_adj
    return geo_graph, lap_step, median_edge


def _point_to_segment_dist(pts: np.ndarray, a: np.ndarray, b: np.ndarray) -> np.ndarray:
    ab = b - a
    ab_len2 = float(np.dot(ab, ab))
    if ab_len2 < 1e-10:
        return np.linalg.norm(pts - a, axis=1)
    t = np.clip(np.sum((pts - a) * ab, axis=1) / ab_len2, 0.0, 1.0)
    proj = a + t[:, None] * ab
    return np.linalg.norm(pts - proj, axis=1)


def _smoothstep(edge0: float, edge1: float, val: np.ndarray) -> np.ndarray:
    t = np.clip((val - edge0) / (edge1 - edge0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def _box_mask(u_pos: np.ndarray, box: dict, s: float) -> np.ndarray:
    m = np.ones(len(u_pos), dtype=bool)
    for axis, key in enumerate(("x", "y", "z")):
        if key in box:
            lo, hi = box[key]
            m &= (u_pos[:, axis] >= lo * s) & (u_pos[:, axis] <= hi * s)
    return m


def compute_skin_weights(
    pos: np.ndarray,
    idx: np.ndarray,
    preset: dict,
    allow_disconnected: bool = False,
) -> tuple[np.ndarray, list[int], np.ndarray, np.ndarray]:
    """Compute crack-free top-4 bone indices & weights from a JSON rig preset."""
    faces = idx.reshape(-1, 3)
    u_pos, inv = _weld_vertices(pos)
    u_faces = inv[faces]
    n_u = len(u_pos)

    y_min = float(u_pos[:, 1].min())
    y_max = float(u_pos[:, 1].max())
    h = y_max - y_min
    ref_h = float(preset.get("ref_height", h))
    s = h / ref_h
    y_origin_mode = preset.get("y_origin", "zero")
    y0 = 0.0 if y_origin_mode == "zero" else (y_min if y_origin_mode == "min" else 0.5 * (y_min + y_max))
    # Work in preset-origin Y space (y_rel = y - y0) while storing real mesh bind_pos (+y0).
    u_rel = u_pos.copy()
    u_rel[:, 1] -= y0

    bones = preset["bones"]
    n_bones = len(bones)
    parents = [int(b["parent"]) for b in bones]
    bind_rel = np.array([b["bind_pos"] for b in bones], dtype=np.float32) * s
    bind_pos = bind_rel.copy()
    bind_pos[:, 1] += y0

    graph, lap_step, median_edge = _build_mesh_graph(u_pos, u_faces)

    # Check mesh connectivity loudly so floating stray shells never fail silently!
    n_comp, comp_labels = connected_components(graph, directed=False)
    if n_comp > 1:
        counts = np.bincount(comp_labels)
        main_comp = int(np.argmax(counts))
        stray_verts = int(n_u - counts[main_comp])
        if stray_verts > 0 and not allow_disconnected:
            raise RuntimeError(
                f"Mesh has {n_comp} disconnected components ({stray_verts} stray vertices outside main shell). "
                "Clean floating geometry first, or pass --allow-disconnected if intentional (e.g. separate rings)."
            )

    x = u_pos[:, 0]
    geo_d = np.full((n_u, n_bones), np.inf, dtype=np.float32)
    mask_bones = []
    body_bones = []

    for b_idx, b in enumerate(bones):
        if b.get("mask_bone", False):
            mask_bones.append(b_idx)
            continue
        body_bones.append(b_idx)
        a = bind_rel[b_idx]
        c = np.array(b["seg_end"], dtype=np.float32) * s
        euclid = _point_to_segment_dist(u_rel, a, c)
        filt = _box_mask(u_rel, b.get("seed_box", {}), s)
        cand = np.where(filt)[0]
        if len(cand) == 0:
            raise RuntimeError(
                f"Bone {b_idx} ({b['name']!r}) matched 0 seed vertices inside seed_box={b.get('seed_box')}! "
                "Adjust the preset bounds for this enemy's proportions."
            )
        rad = float(b.get("seed_radius", 0.26)) * s
        near = cand[euclid[cand] < rad]
        if len(near) < 8:
            near = cand[np.argsort(euclid[cand])[: min(24, len(cand))]]
        d_geo = dijkstra(graph, directed=False, indices=near, min_only=True)
        if allow_disconnected:
            inf_m = ~np.isfinite(d_geo)
            if np.any(inf_m):
                d_geo = np.where(inf_m, euclid + 2.0 * s, d_geo)
        geo_d[:, b_idx] = d_geo.astype(np.float32)

    if np.any(~np.isfinite(geo_d[:, body_bones])):
        bad_v = int(np.sum(np.any(~np.isfinite(geo_d[:, body_bones]), axis=1)))
        raise RuntimeError(f"{bad_v} vertices are unreachable from skeleton bones on the mesh graph.")

    sigma = float(preset.get("sigma", 0.16)) * s
    weights = np.zeros((n_u, n_bones), dtype=np.float32)
    d_sub = geo_d[:, body_bones]
    d_min = d_sub.min(axis=1, keepdims=True)
    aff = np.exp(-((d_sub - d_min) / sigma) ** 1.35)

    # Hard left/right side separation so limbs never pull across the center plane.
    for col_i, b_idx in enumerate(body_bones):
        side = int(bones[b_idx].get("side", 0))
        if side < 0:
            aff[x > 0.04 * s, col_i] = 0.0
        elif side > 0:
            aff[x < -0.04 * s, col_i] = 0.0

    aff_sum = aff.sum(axis=1, keepdims=True)
    zero_m = aff_sum[:, 0] < 1e-8
    if np.any(zero_m):
        aff[zero_m, 0] = 1.0
        aff_sum = aff.sum(axis=1, keepdims=True)
    weights[:, body_bones] = aff / aff_sum

    # Edge-length-invariant Laplacian diffusion: choose iteration count from physical smooth_radius / median_edge!
    smooth_radius = float(preset.get("smooth_radius", 0.08)) * s
    n_passes = int(np.clip(round((smooth_radius / max(median_edge, 1e-4)) ** 2 * 3.0), 8, 48))
    for _ in range(n_passes):
        weights = 0.65 * weights + 0.35 * (lap_step @ weights)

    # Rigid armor/pauldron cap snapping: keep shoulder plates crisp instead of rubbery!
    for b_idx, b in enumerate(bones):
        cap_box = b.get("rigid_cap_box")
        if not cap_box:
            continue
        cap = _box_mask(u_rel, cap_box, s) & (weights[:, b_idx] > 0.35)
        if np.any(cap):
            # Sharpen dominant arm ownership smoothly on outer armor plates.
            boost = np.clip((weights[cap, b_idx] - 0.35) / 0.35, 0.0, 1.0) * 0.72
            weights[cap] *= (1.0 - boost)[:, None]
            weights[cap, b_idx] += boost

    # Apply explicit mask bones (e.g. Jaw/mouth region) cleanly on top.
    for b_idx in mask_bones:
        b = bones[b_idx]
        jm = b.get("jaw_mask")
        if not jm:
            raise RuntimeError(f"Mask bone {b_idx} ({b['name']!r}) is missing 'jaw_mask' in preset.")
        y, z = u_rel[:, 1], u_rel[:, 2]
        jy = _smoothstep(jm["y_lo"][0] * s, jm["y_lo"][1] * s, y) * (
            1.0 - _smoothstep(jm["y_hi"][0] * s, jm["y_hi"][1] * s, y)
        )
        jx = 1.0 - _smoothstep(jm["x_abs"][0] * s, jm["x_abs"][1] * s, np.abs(x))
        jz = 1.0 - _smoothstep(jm["z_front"][0] * s, jm["z_front"][1] * s, z)
        jmask = (jy * jx * jz).astype(np.float32)
        for _ in range(3):
            jmask = 0.6 * jmask + 0.4 * (lap_step @ jmask)
        gate_bones = b.get("mask_gate_bones", [b["parent"]])
        gate_sum = np.zeros(n_u, dtype=np.float32)
        for gi, gb in enumerate(gate_bones):
            gate_sum += weights[:, int(gb)] * (1.0 if gi == 0 else 0.4)
        gate = np.clip(gate_sum * 1.4, 0.0, 1.0)
        jw = np.clip(jmask * gate, 0.0, 1.0)
        if int(np.sum(jw > 0.2)) == 0:
            raise RuntimeError(
                f"Mask bone {b_idx} ({b['name']!r}) captured 0 vertices (>0.2 weight)! Check jaw_mask bounds."
            )
        weights *= (1.0 - jw)[:, None]
        weights[:, b_idx] = jw

    # Keep top-4 bone weights per vertex and renormalize.
    k = min(4, n_bones)
    top_idx = np.zeros((n_u, 4), dtype=np.uint16)
    top_w = np.zeros((n_u, 4), dtype=np.float32)
    order = np.argsort(-weights, axis=1)[:, :k]
    top_idx[:, :k] = order.astype(np.uint16)
    top_w[:, :k] = np.take_along_axis(weights, order, axis=1).astype(np.float32)
    top_w = np.where(top_w < 0.01, 0.0, top_w)
    w_sum = top_w.sum(axis=1, keepdims=True)
    bad = w_sum[:, 0] < 1e-6
    if np.any(bad):
        raise RuntimeError(f"{int(np.sum(bad))} vertices ended up with zero total skin weight.")
    top_w /= w_sum

    return bind_pos, parents, top_idx[inv], top_w[inv]


def write_smesh_v2(
    path: Path,
    pos: np.ndarray,
    nrm: np.ndarray,
    uvs: np.ndarray,
    idx: np.ndarray,
    flags: int,
    rig_type_id: int,
    bind_pos: np.ndarray,
    parents: list[int],
    joint_idx: np.ndarray,
    joint_w: np.ndarray,
) -> int:
    nv = len(pos)
    ni = len(idx)
    nj = len(bind_pos)
    encoded_flags = (flags & 0xFF) | ((rig_type_id & 0xFF) << 8)
    header = struct.pack("<4sIIII", MAGIC_V2, nv, ni, encoded_flags, nj)
    joints_blob = b"".join(
        struct.pack("<ifff", int(parents[j]), float(bind_pos[j, 0]), float(bind_pos[j, 1]), float(bind_pos[j, 2]))
        for j in range(nj)
    )
    payload = (
        header
        + joints_blob
        + np.asarray(pos, dtype="<f4").tobytes()
        + np.asarray(nrm, dtype="<f4").tobytes()
        + np.asarray(uvs, dtype="<f4").tobytes()
        + np.asarray(joint_idx, dtype="<u2").tobytes()
        + np.asarray(joint_w, dtype="<f4").tobytes()
        + np.asarray(idx, dtype="<u4").tobytes()
    )
    path.write_bytes(payload)
    return len(payload)


def render_weight_preview(
    pos: np.ndarray,
    joint_idx: np.ndarray,
    joint_w: np.ndarray,
    bind_pos: np.ndarray,
    out_path: Path,
) -> None:
    """Render front & side diagnostic color maps of dominant bone per vertex + joint dots."""
    palette = np.array(
        [
            [180, 120, 40],
            [200, 60, 60],
            [240, 210, 60],
            [255, 40, 220],
            [60, 160, 255],
            [40, 230, 230],
            [80, 220, 90],
            [180, 255, 80],
            [140, 90, 230],
            [200, 140, 255],
            [255, 130, 60],
            [255, 190, 110],
            [255, 90, 130],
            [255, 150, 170],
            [110, 220, 190],
            [240, 120, 210],
            [200, 200, 200],
            [120, 200, 255],
            [255, 220, 140],
            [180, 255, 180],
        ],
        dtype=np.float32,
    )
    cols = np.clip(np.einsum("vk,vkc->vc", joint_w, palette[joint_idx % len(palette)]), 0, 255).astype(np.uint8)
    h_img, w_img = 600, 900
    im = Image.new("RGB", (w_img, h_img), (20, 20, 26))
    d = ImageDraw.Draw(im)

    h_mesh = float(pos[:, 1].max() - pos[:, 1].min())
    scale = 500.0 / max(h_mesh, 1e-4)

    order_f = np.argsort(-pos[:, 2])
    for i in order_f:
        px = int(225 - pos[i, 0] * scale)
        py = int(555 - pos[i, 1] * scale)
        if 0 <= px < 450 and 0 <= py < h_img:
            c = tuple(int(v) for v in cols[i])
            d.rectangle([px - 1, py - 1, px + 1, py + 1], fill=c)

    order_s = np.argsort(pos[:, 0])
    for i in order_s:
        px = int(675 + pos[i, 2] * scale)
        py = int(555 - pos[i, 1] * scale)
        if 450 <= px < w_img and 0 <= py < h_img:
            c = tuple(int(v) for v in cols[i])
            d.rectangle([px - 1, py - 1, px + 1, py + 1], fill=c)

    for bp in bind_pos:
        fx, fy = int(225 - bp[0] * scale), int(555 - bp[1] * scale)
        sx, sy = int(675 + bp[2] * scale), int(555 - bp[1] * scale)
        for px, py in ((fx, fy), (sx, sy)):
            d.ellipse([px - 4, py - 4, px + 4, py + 4], fill=(255, 255, 255), outline=(0, 0, 0))
    d.text((16, 12), "FRONT bone weights (magenta = Jaw, pink = ChestL/R)", fill=(230, 230, 230))
    d.text((466, 12), "SIDE bone weights (-Z front on left)", fill=(230, 230, 230))
    out_path.parent.mkdir(parents=True, exist_ok=True)
    im.save(out_path)


def main() -> None:
    ap = argparse.ArgumentParser(description="Auto-rig an SMH1 .smesh into an SMH2 GPU-skinned .smesh.")
    ap.add_argument("--smesh", type=Path, required=True, help="Path to input/output .smesh file.")
    ap.add_argument("--preset", type=Path, required=True, help="Path to per-enemy rig_preset.json.")
    ap.add_argument("--preview", type=Path, default=None, help="Optional PNG preview of bone weights.")
    ap.add_argument("--allow-disconnected", action="store_true", help="Allow disconnected mesh shells.")
    args = ap.parse_args()

    preset = json.loads(args.preset.read_text(encoding="utf-8"))
    rig_type_name = preset.get("rig_type", "humanoid14")
    if rig_type_name not in RIG_TYPE_IDS:
        raise SystemExit(f"Unknown rig_type {rig_type_name!r}; expected one of {sorted(RIG_TYPE_IDS)}")
    rig_type_id = RIG_TYPE_IDS[rig_type_name]

    pos, nrm, uvs, idx, flags = read_smesh_v1_or_v2(args.smesh)
    bind_pos, parents, j_idx, j_w = compute_skin_weights(
        pos, idx, preset, allow_disconnected=args.allow_disconnected
    )
    size_bytes = write_smesh_v2(
        args.smesh, pos, nrm, uvs, idx, flags, rig_type_id, bind_pos, parents, j_idx, j_w
    )

    counts = {
        b["name"]: int(np.sum((j_idx == i) & (j_w > 0.2)))
        for i, b in enumerate(preset["bones"])
    }
    print(
        f"Rigged {args.smesh} -> SMH2 (rig_type={rig_type_name}, {size_bytes} B, {len(bind_pos)} joints) "
        + ", ".join(f"{k}={v}" for k, v in counts.items())
    )
    if args.preview:
        render_weight_preview(pos, j_idx, j_w, bind_pos, args.preview)
        print(f"Saved weight preview: {args.preview}")


if __name__ == "__main__":
    main()
