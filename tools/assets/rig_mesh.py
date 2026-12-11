#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10,<3.14"
# dependencies = [
#   "pillow>=10.0",
#   "numpy>=1.26",
#   "scipy>=1.12",
# ]
# ///
"""Auto-rig a packed `.smesh` (`SMH1`) demon mesh into a GPU-skinned `.smesh` (`SMH2`).

Computes a 14-bone demon skeleton (Pelvis, Spine, Head, Jaw, ArmL/ForearmL,
ArmR/ForearmR, ThighL/ShinL, ThighR/ShinR, ChestL, ChestR) with smooth
geodesic + Laplacian-diffused skinning weights (top-4 influences per vertex)
so limbs, chest/pec muscles, neck/head, and the lower jaw / mouth deform
organically with zero seam cracks in Bevy's `SkinnedMesh`.
"""

from __future__ import annotations

import argparse
from pathlib import Path
import struct

import numpy as np
from PIL import Image, ImageDraw
from scipy.sparse import csr_matrix, diags
from scipy.sparse.csgraph import dijkstra

MAGIC_V1 = b"SMH1"
MAGIC_V2 = b"SMH2"

# Standard 14-bone bipedal demon rig (matches `src/enemy_meshes.rs::BONE_*`).
# Coordinates are normalized relative to total model height H (for Hell Baron H=3.45m,
# half-width W=1.116m; feet at y=0, facing -Z, +X = character right).
BONE_NAMES = [
    "Pelvis",    # 0
    "Spine",     # 1
    "Head",      # 2
    "Jaw",       # 3
    "ArmL",      # 4
    "ForearmL",  # 5
    "ArmR",      # 6
    "ForearmR",  # 7
    "ThighL",    # 8
    "ShinL",     # 9
    "ThighR",    # 10
    "ShinR",     # 11
    "ChestL",    # 12
    "ChestR",    # 13
]

BONE_PARENTS = [
    -1,  # 0 Pelvis
    0,   # 1 Spine
    1,   # 2 Head
    2,   # 3 Jaw
    1,   # 4 ArmL
    4,   # 5 ForearmL
    1,   # 6 ArmR
    6,   # 7 ForearmR
    0,   # 8 ThighL
    8,   # 9 ShinL
    0,   # 10 ThighR
    10,  # 11 ShinR
    1,   # 12 ChestL
    1,   # 13 ChestR
]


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


def hell_baron_bind_positions(pos: np.ndarray) -> np.ndarray:
    """Compute exact bind-pose joint coordinates for the Hell Baron (scaled to mesh height)."""
    h = float(pos[:, 1].max() - pos[:, 1].min())
    s = h / 3.45  # ruler-verified proportions at H = 3.45 m
    return np.array(
        [
            [0.00, 1.66, 0.02],   # 0  Pelvis
            [0.00, 2.08, 0.04],   # 1  Spine
            [0.00, 2.66, -0.06],  # 2  Head (neck pivot)
            [0.00, 2.79, -0.14],  # 3  Jaw (mouth hinge)
            [-0.52, 2.46, 0.05],  # 4  ArmL (shoulder)
            [-0.78, 2.02, 0.08],  # 5  ForearmL (elbow)
            [0.52, 2.46, 0.05],   # 6  ArmR (shoulder)
            [0.78, 2.02, 0.08],   # 7  ForearmR (elbow)
            [-0.32, 1.44, -0.04], # 8  ThighL (hip)
            [-0.34, 0.90, -0.10], # 9  ShinL (knee)
            [0.32, 1.44, -0.04],  # 10 ThighR (hip)
            [0.34, 0.90, -0.10],  # 11 ShinR (knee)
            [-0.22, 2.34, -0.18], # 12 ChestL (left pec/cuirass muscle flex)
            [0.22, 2.34, -0.18],  # 13 ChestR (right pec/cuirass muscle flex)
        ],
        dtype=np.float32,
    ) * s


def _weld_vertices(pos: np.ndarray, tol: float = 1e-4) -> tuple[np.ndarray, np.ndarray]:
    """Weld UV-seam duplicate vertices so geodesic diffusion crosses UV seams cleanly."""
    quant = np.round(pos / tol).astype(np.int64)
    _, unique_idx, inv = np.unique(quant, axis=0, return_index=True, return_inverse=True)
    return pos[unique_idx], inv


def _build_mesh_graph(u_pos: np.ndarray, u_faces: np.ndarray) -> csr_matrix:
    """Weighted undirected adjacency matrix on welded vertices (edge weight = length)."""
    n = len(u_pos)
    e0 = u_faces[:, [0, 1]]
    e1 = u_faces[:, [1, 2]]
    e2 = u_faces[:, [2, 0]]
    edges = np.vstack([e0, e1, e2])
    edges = np.vstack([edges, edges[:, ::-1]])
    lens = np.linalg.norm(u_pos[edges[:, 0]] - u_pos[edges[:, 1]], axis=1).astype(np.float32)
    lens = np.maximum(lens, 1e-5)
    mat = csr_matrix((lens, (edges[:, 0], edges[:, 1])), shape=(n, n))
    # Keep shortest edge if duplicated.
    mat.eliminate_zeros()
    return mat


def _point_to_segment_dist(pts: np.ndarray, a: np.ndarray, b: np.ndarray) -> np.ndarray:
    ab = b - a
    ab_len2 = float(np.dot(ab, ab))
    if ab_len2 < 1e-10:
        return np.linalg.norm(pts - a, axis=1)
    t = np.clip(np.sum((pts - a) * ab, axis=1) / ab_len2, 0.0, 1.0)
    proj = a + t[:, None] * ab
    return np.linalg.norm(pts - proj, axis=1)


def compute_skin_weights(
    pos: np.ndarray,
    idx: np.ndarray,
    bind_pos: np.ndarray,
) -> tuple[np.ndarray, np.ndarray]:
    """Compute smooth, crack-free top-4 bone indices & weights via mesh geodesic + Laplacian smoothing."""
    faces = idx.reshape(-1, 3)
    u_pos, inv = _weld_vertices(pos)
    u_faces = inv[faces]
    n_u = len(u_pos)
    n_bones = len(bind_pos)
    s = float(u_pos[:, 1].max() - u_pos[:, 1].min()) / 3.45

    graph = _build_mesh_graph(u_pos, u_faces)

    # Unweighted normalized adjacency for Laplacian smoothing across mesh topology.
    adj_bin = (graph > 0).astype(np.float32)
    deg = np.asarray(adj_bin.sum(axis=1)).reshape(-1)
    inv_deg = np.where(deg > 0, 1.0 / np.maximum(deg, 1.0), 0.0)
    lap_step = diags(inv_deg) @ adj_bin

    # Define bone segments (start -> end) in bind space for anatomical region assignment.
    segments = [
        (bind_pos[0], np.array([0.00, 1.90, 0.02]) * s),        # 0  Pelvis
        (bind_pos[1], np.array([0.00, 2.55, 0.02]) * s),        # 1  Spine
        (bind_pos[2], np.array([0.00, 3.18, -0.08]) * s),       # 2  Head (skull + horns)
        (bind_pos[3], np.array([0.00, 2.67, -0.34]) * s),       # 3  Jaw (handled with crisp anatomical region below)
        (bind_pos[4], bind_pos[5]),                             # 4  ArmL (shoulder -> elbow)
        (bind_pos[5], np.array([-0.96, 1.32, -0.08]) * s),      # 5  ForearmL (elbow -> hand)
        (bind_pos[6], bind_pos[7]),                             # 6  ArmR (shoulder -> elbow)
        (bind_pos[7], np.array([0.96, 1.32, -0.08]) * s),       # 7  ForearmR (elbow -> hand)
        (bind_pos[8], bind_pos[9]),                             # 8  ThighL (hip -> knee)
        (bind_pos[9], np.array([-0.40, 0.02, -0.02]) * s),      # 9  ShinL (knee -> hoof)
        (bind_pos[10], bind_pos[11]),                           # 10 ThighR (hip -> knee)
        (bind_pos[11], np.array([0.40, 0.02, -0.02]) * s),      # 11 ShinR (knee -> hoof)
        (bind_pos[12], np.array([-0.30, 2.30, -0.32]) * s),     # 12 ChestL
        (bind_pos[13], np.array([0.30, 2.30, -0.32]) * s),      # 13 ChestR
    ]

    # Geodesic distance from each bone's core seed vertices along the mesh topology!
    # This prevents hands hanging near thighs from EVER catching leg weights.
    x, y, z = u_pos[:, 0], u_pos[:, 1], u_pos[:, 2]
    geo_d = np.full((n_u, n_bones), 99.0, dtype=np.float32)

    # Helper: pick seed vertices close to a bone segment within a safe anatomical filter.
    seed_filters = {
        0: (np.abs(x) < 0.45 * s) & (y >= 1.46 * s) & (y <= 1.92 * s),
        1: (np.abs(x) < 0.48 * s) & (y >= 1.92 * s) & (y <= 2.62 * s),
        2: (y >= 2.66 * s) & ((np.abs(x) < 0.56 * s) | (y >= 2.86 * s)),
        3: None,  # Jaw computed explicitly from head vertices below
        4: (x < -0.44 * s) & (y >= 2.04 * s) & (y <= 2.80 * s),
        5: (x < -0.64 * s) & (y < 2.06 * s) & (y >= 1.12 * s),
        6: (x > 0.44 * s) & (y >= 2.04 * s) & (y <= 2.80 * s),
        7: (x > 0.64 * s) & (y < 2.06 * s) & (y >= 1.12 * s),
        8: (x < -0.04 * s) & (x > -0.60 * s) & (y >= 0.92 * s) & (y <= 1.48 * s),
        9: (x < -0.04 * s) & (x > -0.62 * s) & (y < 0.92 * s),
        10: (x > 0.04 * s) & (x < 0.60 * s) & (y >= 0.92 * s) & (y <= 1.48 * s),
        11: (x > 0.04 * s) & (x < 0.62 * s) & (y < 0.92 * s),
        12: (x < -0.04 * s) & (x > -0.44 * s) & (y >= 2.18 * s) & (y <= 2.52 * s) & (z < -0.12 * s),
        13: (x > 0.04 * s) & (x < 0.44 * s) & (y >= 2.18 * s) & (y <= 2.52 * s) & (z < -0.12 * s),
    }

    for b in range(n_bones):
        filt = seed_filters[b]
        if filt is None:
            continue
        a, c = segments[b]
        euclid = _point_to_segment_dist(u_pos, a, c)
        cand = np.where(filt)[0]
        if len(cand) == 0:
            cand = np.argsort(euclid)[:16]
        else:
            # Take vertices inside the anatomical region closest to the bone capsule
            rad = 0.24 * s if b in (4, 5, 6, 7, 8, 9, 10, 11) else 0.28 * s
            near = cand[euclid[cand] < rad]
            if len(near) < 8:
                near = cand[np.argsort(euclid[cand])[: min(24, len(cand))]]
            cand = near
        d_geo = dijkstra(graph, directed=False, indices=cand, min_only=True)
        # Replace unreachable (disconnected island) with Euclidean fallback
        inf_m = ~np.isfinite(d_geo)
        if np.any(inf_m):
            d_geo = np.where(inf_m, euclid + 2.0 * s, d_geo)
        geo_d[:, b] = d_geo.astype(np.float32)

    # Convert geodesic distances into smooth initial bone affinities (excluding Jaw for now).
    sigma = 0.16 * s
    weights = np.zeros((n_u, n_bones), dtype=np.float32)
    body_bones = [b for b in range(n_bones) if b != 3]
    d_sub = geo_d[:, body_bones]
    # Softmin over geodesic distance with sharp falloff so each limb stays pure.
    d_min = d_sub.min(axis=1, keepdims=True)
    aff = np.exp(-((d_sub - d_min) / sigma) ** 1.35)
    # Hard side separation for left/right limbs so legs never pull each other across the crotch.
    for b_idx, b in enumerate(body_bones):
        if b in (4, 5, 8, 9, 12):  # Left (-X)
            aff[x > 0.04 * s, b_idx] = 0.0
        elif b in (6, 7, 10, 11, 13):  # Right (+X)
            aff[x < -0.04 * s, b_idx] = 0.0
    aff_sum = aff.sum(axis=1, keepdims=True)
    # Fallback to Pelvis/Spine if zeroed out
    zero_m = (aff_sum[:, 0] < 1e-8)
    if np.any(zero_m):
        aff[zero_m, 0] = 1.0
        aff_sum = aff.sum(axis=1, keepdims=True)
    weights[:, body_bones] = aff / aff_sum

    # Laplacian diffusion smoothing (24 passes) -> buttery organic joint bends!
    for _ in range(24):
        weights = 0.65 * weights + 0.35 * (lap_step @ weights)

    # Clean, surgical Jaw weight transfer ONLY on the lower jaw / chin of the Head!
    # Above y = 2.81m (upper lip / nose / eyes): 0% jaw.
    # Below y = 2.60m (neck collar): 0% jaw.
    # Inside lower jaw & chin (y in 2.63..2.79, |x| < 0.21, z < -0.15): smooth up to 100% jaw!
    def _smoothstep(edge0: float, edge1: float, val: np.ndarray) -> np.ndarray:
        t = np.clip((val - edge0) / (edge1 - edge0), 0.0, 1.0)
        return t * t * (3.0 - 2.0 * t)

    jaw_y = _smoothstep(2.60 * s, 2.67 * s, y) * (1.0 - _smoothstep(2.77 * s, 2.83 * s, y))
    jaw_x = 1.0 - _smoothstep(0.11 * s, 0.22 * s, np.abs(x))
    jaw_z = 1.0 - _smoothstep(-0.24 * s, -0.11 * s, z)
    jaw_mask = (jaw_y * jaw_x * jaw_z).astype(np.float32)
    # Smooth the jaw boundary slightly along mesh edges (3 passes) so cheeks stretch cleanly!
    for _ in range(3):
        jaw_mask = 0.6 * jaw_mask + 0.4 * (lap_step @ jaw_mask)
    # Keep jaw strictly on vertices that belong mostly to Head/Spine (never chest collar).
    head_gate = np.clip((weights[:, 2] + 0.4 * weights[:, 1]) * 1.4, 0.0, 1.0)
    jaw_w = np.clip(jaw_mask * head_gate, 0.0, 1.0)
    # Transfer weight cleanly from Head/other bones into Jaw so row sum stays 1.0.
    weights *= (1.0 - jaw_w)[:, None]
    weights[:, 3] = jaw_w

    # Keep top-4 bone weights per vertex and renormalize.
    top4_idx = np.argpartition(weights, -4, axis=1)[:, -4:]
    top4_w = np.take_along_axis(weights, top4_idx, axis=1)
    order = np.argsort(-top4_w, axis=1)
    top4_idx = np.take_along_axis(top4_idx, order, axis=1).astype(np.uint16)
    top4_w = np.take_along_axis(top4_w, order, axis=1).astype(np.float32)
    top4_w = np.where(top4_w < 0.01, 0.0, top4_w)
    w_sum = top4_w.sum(axis=1, keepdims=True)
    bad = w_sum[:, 0] < 1e-6
    if np.any(bad):
        top4_idx[bad, 0] = 0
        top4_w[bad] = [1.0, 0.0, 0.0, 0.0]
        w_sum = top4_w.sum(axis=1, keepdims=True)
    top4_w /= w_sum

    # Un-weld back to full UV-split vertices!
    return top4_idx[inv], top4_w[inv]


def write_smesh_v2(
    path: Path,
    pos: np.ndarray,
    nrm: np.ndarray,
    uvs: np.ndarray,
    idx: np.ndarray,
    flags: int,
    bind_pos: np.ndarray,
    parents: list[int],
    joint_idx: np.ndarray,
    joint_w: np.ndarray,
) -> int:
    nv = len(pos)
    ni = len(idx)
    nj = len(bind_pos)
    header = struct.pack("<4sIIII", MAGIC_V2, nv, ni, flags, nj)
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


def render_weight_preview(pos: np.ndarray, joint_idx: np.ndarray, joint_w: np.ndarray, bind_pos: np.ndarray, out_path: Path) -> None:
    """Render front & side diagnostic color maps of dominant bone per vertex + joint dots."""
    palette = np.array(
        [
            [180, 120, 40],   # 0 Pelvis
            [200, 60, 60],    # 1 Spine
            [240, 210, 60],   # 2 Head
            [255, 40, 220],   # 3 Jaw (bright magenta!)
            [60, 160, 255],   # 4 ArmL
            [40, 230, 230],   # 5 ForearmL
            [80, 220, 90],    # 6 ArmR
            [180, 255, 80],   # 7 ForearmR
            [140, 90, 230],   # 8 ThighL
            [200, 140, 255],  # 9 ShinL
            [255, 130, 60],   # 10 ThighR
            [255, 190, 110],  # 11 ShinR
            [255, 90, 130],   # 12 ChestL
            [255, 150, 170],  # 13 ChestR
        ],
        dtype=np.float32,
    )
    cols = np.clip(np.einsum("vk,vkc->vc", joint_w, palette[joint_idx]), 0, 255).astype(np.uint8)
    h_img, w_img = 600, 900
    im = Image.new("RGB", (w_img, h_img), (20, 20, 26))
    d = ImageDraw.Draw(im)

    h_mesh = float(pos[:, 1].max() - pos[:, 1].min())
    scale = 500.0 / h_mesh

    # Front view (left half: -X to +X, sorted back-to-front by Z desc so -Z front draws on top)
    order_f = np.argsort(-pos[:, 2])
    for i in order_f:
        px = int(225 - pos[i, 0] * scale)
        py = int(555 - pos[i, 1] * scale)
        if 0 <= px < 450 and 0 <= py < h_img:
            c = tuple(int(v) for v in cols[i])
            d.rectangle([px - 1, py - 1, px + 1, py + 1], fill=c)

    # Side view (right half: -Z front on left, +Z back on right)
    order_s = np.argsort(pos[:, 0])
    for i in order_s:
        px = int(675 + pos[i, 2] * scale)
        py = int(555 - pos[i, 1] * scale)
        if 450 <= px < w_img and 0 <= py < h_img:
            c = tuple(int(v) for v in cols[i])
            d.rectangle([px - 1, py - 1, px + 1, py + 1], fill=c)

    # Draw bone joints as crisp white dots with black outline
    for j, bp in enumerate(bind_pos):
        fx, fy = int(225 - bp[0] * scale), int(555 - bp[1] * scale)
        sx, sy = int(675 + bp[2] * scale), int(555 - bp[1] * scale)
        for px, py in ((fx, fy), (sx, sy)):
            d.ellipse([px - 4, py - 4, px + 4, py + 4], fill=(255, 255, 255), outline=(0, 0, 0))
    d.text((16, 12), "FRONT bone weights (magenta = Jaw, pink = ChestL/R)", fill=(230, 230, 230))
    d.text((466, 12), "SIDE bone weights (-Z nose on left)", fill=(230, 230, 230))
    out_path.parent.mkdir(parents=True, exist_ok=True)
    im.save(out_path)


def main() -> None:
    ap = argparse.ArgumentParser(description="Auto-rig an SMH1 .smesh into an SMH2 GPU-skinned .smesh.")
    ap.add_argument("--smesh", type=Path, required=True, help="Path to input/output .smesh file.")
    ap.add_argument("--preview", type=Path, default=None, help="Optional PNG preview of bone weights.")
    args = ap.parse_args()

    pos, nrm, uvs, idx, flags = read_smesh_v1_or_v2(args.smesh)
    bind_pos = hell_baron_bind_positions(pos)
    j_idx, j_w = compute_skin_weights(pos, idx, bind_pos)
    size_bytes = write_smesh_v2(args.smesh, pos, nrm, uvs, idx, flags, bind_pos, BONE_PARENTS, j_idx, j_w)

    jaw_verts = int(np.sum((j_idx == 3) & (j_w > 0.2)))
    chest_verts = int(np.sum(((j_idx == 12) | (j_idx == 13)) & (j_w > 0.2)))
    print(f"Rigged {args.smesh} -> SMH2 ({size_bytes} B, {len(bind_pos)} joints, jaw_verts={jaw_verts}, chest_verts={chest_verts})")
    if args.preview:
        render_weight_preview(pos, j_idx, j_w, bind_pos, args.preview)
        print(f"Saved weight preview: {args.preview}")


if __name__ == "__main__":
    main()
