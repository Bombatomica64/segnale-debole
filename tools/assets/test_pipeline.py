#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10"
# dependencies = ["pillow>=10.0", "numpy>=1.26"]
# ///
"""Offline unit tests for Segnale Debole's Starglade enemy texture pipeline."""

from __future__ import annotations

import os
from pathlib import Path
import tempfile
import unittest

import numpy as np
from PIL import Image

from fal_client import BudgetGuard, FalBudgetExceeded, FalError, run
from generate_enemy_textures import ENEMY_SPECS, PRESETS, build_prompt, plan_jobs
from palette import build_segnale_palette, oklab_to_rgb, quantize, rgb_to_oklab
from postprocess import (
    bake_cavity_ao,
    decode_dense_normals,
    extract_emissive,
    make_seamless,
    measure_seam_rms,
    process_enemy_texture,
)
from style_key import build_style_key


class TestStargladePipeline(unittest.TestCase):
    def test_oklab_roundtrip_accuracy(self) -> None:
        rng = np.random.default_rng(7)
        rgb = rng.integers(0, 256, size=(64, 3), dtype=np.uint8)
        rt = oklab_to_rgb(rgb_to_oklab(rgb), as_uint8=True)
        max_err = int(np.max(np.abs(rgb.astype(np.int32) - rt.astype(np.int32))))
        self.assertLessEqual(max_err, 1, f"OKLab roundtrip error too large: {max_err}")

    def test_segnale_palette_unique_and_quantizes(self) -> None:
        pal = build_segnale_palette()
        self.assertGreaterEqual(len(pal), 64)
        self.assertEqual(pal.shape[1], 3)
        # Hard snap (strength=1.0) should produce only colors in the palette.
        rng = np.random.default_rng(11)
        img = Image.fromarray(rng.integers(0, 256, size=(32, 32, 3), dtype=np.uint8), mode="RGB")
        out, delta = quantize(img, pal, strength=1.0, coherent=0.0)
        self.assertGreater(delta, 0.0)
        pal_set = {tuple(int(v) for v in c) for c in pal}
        out_arr = np.asarray(out).reshape(-1, 3)
        for px in out_arr:
            self.assertIn(tuple(int(v) for v in px), pal_set)

    def test_seamless_reduces_edge_discontinuity(self) -> None:
        # Linear ramp has huge discontinuity between edge 0 and edge W-1.
        grad = np.linspace(20, 235, 128, dtype=np.uint8)
        arr = np.stack([np.tile(grad, (128, 1)), np.tile(grad[:, None], (1, 128)), np.full((128, 128), 90, np.uint8)], axis=-1)
        before = measure_seam_rms(arr)
        seamless = make_seamless(arr, blend_frac=0.18)
        after = measure_seam_rms(seamless)
        self.assertGreater(before, 100.0)
        self.assertLess(after, 12.0)

    def test_dense_normal_decode_flips_x_and_normalizes(self) -> None:
        # Pure +X in dense-perception RGB (255, 128, 128) decodes to (-1, 0, 0).
        px = np.array([[[255, 128, 128], [128, 128, 255]]], dtype=np.uint8)
        n = decode_dense_normals(px)
        self.assertLess(n[0, 0, 0], -0.98)
        self.assertGreater(n[0, 1, 2], 0.98)
        norms = np.linalg.norm(n, axis=-1)
        np.testing.assert_allclose(norms, 1.0, atol=1e-4)

    def test_cavity_ao_and_emissive_extract(self) -> None:
        # Neutral grey image with a sharp orange ember crack.
        arr = np.full((64, 64, 3), (70, 28, 22), dtype=np.uint8)
        arr[30:34, 16:48] = (252, 124, 18)
        img = Image.fromarray(arr, mode="RGB")
        em = extract_emissive(img, target_rgb=(250, 118, 14))
        em_arr = np.asarray(em)
        self.assertTrue(np.all(em_arr[0, 0] == 0))
        self.assertTrue(np.any(em_arr[32, 32] > 0))

        # Cavity AO preserves dimensions & stays bounded.
        normals = np.zeros((64, 64, 3), dtype=np.float32)
        normals[..., 2] = 1.0
        normals[20:40, 20:40, 0] = 0.6
        baked = bake_cavity_ao(img, normals, strength=0.2)
        self.assertEqual(baked.size, (64, 64))

    def test_budget_guard_and_missing_key(self) -> None:
        guard = BudgetGuard(max_calls=3)
        guard.reserve(2, "test1")
        self.assertEqual(guard.remaining, 1)
        with self.assertRaises(FalBudgetExceeded):
            guard.reserve(2, "test2")

        prev = os.environ.pop("FAL_KEY", None)
        try:
            with self.assertRaises(FalError):
                run("google/nano-banana-3/edit", {"prompt": "x"}, budget=BudgetGuard(max_calls=1))
        finally:
            if prev is not None:
                os.environ["FAL_KEY"] = prev

    def test_end_to_end_offline_postprocess_and_style_key(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td)
            key_path, pal_path = build_style_key(shots_dir=None, out_path=tmp / "style-key.png")
            self.assertTrue(key_path.exists())
            with Image.open(key_path) as im:
                self.assertEqual(im.size, (1024, 1024))

            # Synthetic 256x256 raw albedo + normal map.
            raw_a = tmp / "raw_albedo.png"
            raw_n = tmp / "raw_normal.png"
            rng = np.random.default_rng(42)
            base = rng.integers(30, 160, size=(256, 256, 3), dtype=np.uint8)
            base[120:130, 60:190] = (250, 120, 16)
            Image.fromarray(base, mode="RGB").save(raw_a)
            Image.fromarray(np.full((256, 256, 3), (128, 128, 255), dtype=np.uint8), mode="RGB").save(raw_n)

            info = process_enemy_texture(
                raw_albedo_path=raw_a,
                out_dir=tmp / "out",
                review_dir=tmp / "review",
                enemy_id="imp",
                size=128,
                palette_path=pal_path,
                raw_normal_path=raw_n,
                emissive_target_rgb=(250, 118, 14),
            )
            self.assertEqual(info["albedo_bytes"], 128 * 128 * 4)
            self.assertTrue((tmp / "out" / "imp_albedo.rgba").exists())
            self.assertTrue((tmp / "out" / "imp_albedo.png").exists())
            self.assertIsNotNone(info["normal_archive"])

    def test_small_test_plan_respects_10_call_cap(self) -> None:
        jobs = plan_jobs(PRESETS["small-test"], Path("art-src/style/style-key-segnale.png"), candidates=2, with_normals=True, seed=1)
        total_units = sum(j["units"] for j in jobs)
        self.assertLessEqual(total_units, 10)
        self.assertEqual(len(ENEMY_SPECS), 7)
        for spec in ENEMY_SPECS.values():
            p = build_prompt(spec)
            self.assertIn("image 1", p)
            self.assertIn("do not copy", p)


if __name__ == "__main__":
    unittest.main()
