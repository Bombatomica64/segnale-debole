#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10"
# dependencies = ["pillow>=10.0", "numpy>=1.26"]
# ///
"""Segnale Debole — Starglade Enemy Texture Generator CLI.

Calls fal.ai Nano Banana 3 (`/edit` + optional `/dense-perception`) locked to
Segnale Debole's own style key, then post-processes into seamless OKLab-locked
engine textures (`assets/enemies/<enemy>_albedo.{png,rgba}` + optional emissive).

Examples:
  # Dry run (0 fal calls): inspect prompts, endpoints, and USD cost estimate
  uv run tools/assets/generate_enemy_textures.py --preset small-test --dry-run

  # Live small test (2 enemies, <= 6 calls, requires FAL_KEY in env)
  uv run tools/assets/generate_enemy_textures.py --preset small-test --with-normals

  # Post-process existing raw PNGs offline (0 fal calls)
  uv run tools/assets/generate_enemy_textures.py --enemies imp,hell_baron --postprocess-only
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
from pathlib import Path
import sys

from fal_client import BudgetGuard, ESTIMATED_COST_USD_PER_2K, FalError, has_fal_key, run
from palette import DEFAULT_PALETTE_PATH
from postprocess import process_enemy_texture
from style_key import DEFAULT_KEY_PATH, build_style_key

ROOT = Path(__file__).resolve().parents[2]
ART_DIR = ROOT / "art-src" / "enemies"
OUT_DIR = ROOT / "assets" / "enemies"


@dataclass(frozen=True)
class EnemySpec:
    enemy_id: str
    display_name: str
    material_prompt: str
    emissive_target_rgb: tuple[int, int, int] | None = None
    palette_strength: float = 0.85
    seam_blend: float = 0.14


ENEMY_SPECS: dict[str, EnemySpec] = {
    "imp": EnemySpec(
        enemy_id="imp",
        display_name="Static Imp",
        material_prompt=(
            "charred volcanic umber-crimson demon hide with taut striated muscle ridges, "
            "weathered battle scars, soot-darkened organic crevices, and very subtle dry "
            "ember-orange heat fissures deep inside the darkest cracks (no wide glow halos)"
        ),
        emissive_target_rgb=(250, 118, 14),
    ),
    "cacodemon": EnemySpec(
        enemy_id="cacodemon",
        display_name="Dead-Zone Cacodemon",
        material_prompt=(
            "ridged crimson-scarlet demonic carapace plates and tough overlapping organic "
            "scales with bruised maroon sutures, deep dark pores, and hard specular shell ridges"
        ),
        emissive_target_rgb=None,
    ),
    "jammer_fiend": EnemySpec(
        enemy_id="jammer_fiend",
        display_name="Jammer Fiend",
        material_prompt=(
            "heavy weathered dark gunmetal cyber-armor plating fused with dark slate chitin, "
            "bolted industrial panel seams, scratched paint wear, recessed cable ducts, and "
            "tiny crisp acid-green diagnostic vent slits"
        ),
        emissive_target_rgb=(76, 206, 28),
    ),
    "hell_baron": EnemySpec(
        enemy_id="hell_baron",
        display_name="Hell Baron",
        material_prompt=(
            "thick muscular crimson-mahogany demon armor hide with heavy scarred ridge bands, "
            "ash-darkened creases, bronze-tinged calloused plates, and faint crisp molten-orange "
            "subdermal fissure lines in deep seams (no soft glow halos)"
        ),
        emissive_target_rgb=(245, 110, 16),
    ),
    "phase_stalker": EnemySpec(
        enemy_id="phase_stalker",
        display_name="Phase Stalker",
        material_prompt=(
            "razor-faceted deep obsidian-violet cyber-chitin armor with angular beveled plates, "
            "machined diagonal seam grooves, matte dark carbon recesses, and thin crisp "
            "electric-violet phase-circuit traces"
        ),
        emissive_target_rgb=(196, 56, 232),
    ),
    "relay_sniper": EnemySpec(
        enemy_id="relay_sniper",
        display_name="Relay Sniper",
        material_prompt=(
            "bright brushed aerospace titanium industrial armor panels with crisp machined seams, "
            "hex micro-rivets, subtle dark oil streaks, beveled panel lips, and weathered Mars dust "
            "in corners (bright metallic value so it pops against dark walls)"
        ),
        emissive_target_rgb=None,
    ),
    "carrier_daemon": EnemySpec(
        enemy_id="carrier_daemon",
        display_name="The Carrier Daemon",
        material_prompt=(
            "colossal blackened forged dread-iron war-chassis plating with heavy riveted armor ribs, "
            "heat-blued weld seams, soot-scarred industrial vents, and crisp thin crimson-magenta "
            "furnace slits recessed between plates"
        ),
        emissive_target_rgb=(220, 44, 148),
    ),
}

PRESETS: dict[str, list[str]] = {
    "small-test": ["imp", "hell_baron"],
    "classic": ["imp", "cacodemon", "jammer_fiend", "hell_baron"],
    "all": list(ENEMY_SPECS.keys()),
}


def build_prompt(spec: EnemySpec) -> str:
    return (
        "Match the gritty retro-3D industrial sci-fi horror rendering style, contrast, surface wear, "
        "and tactile texel detail density of image 1; do not copy its layout, characters, or composition.\n\n"
        "Generate a seamless, flat-lit, orthographic top-down tileable 3D surface texture (edge-to-edge, "
        "filling the entire square frame with zero border, frame, or margin) of: "
        f"{spec.material_prompt}.\n\n"
        "Craft rules:\n"
        "- Completely flat, even ambient lighting with NO directional sunlight, NO cast shadows, "
        "NO vignette, and NO perspective distortion so all four edges wrap cleanly when tiled 2x2.\n"
        "- Rich dark crevices, deliberate tactile surface grain, strong value separation; never pale, "
        "never pastel, never blurry, never glossy plastic.\n"
        "- Crisp hard-edged markings; NO wide soft glow halos or airbrushed bloom (glow comes from engine lighting).\n"
        "- Original industrial-hell design only: NO text, NO letters, NO numbers, NO logos, NO symbols."
    )


def plan_jobs(
    enemy_ids: list[str],
    style_key: Path,
    candidates: int,
    with_normals: bool,
    seed: int | None,
) -> list[dict]:
    jobs: list[dict] = []
    for idx, eid in enumerate(enemy_ids):
        spec = ENEMY_SPECS[eid]
        enemy_art = ART_DIR / eid
        inp: dict = {
            "prompt": build_prompt(spec),
            "image_urls": [str(style_key)],
            "resolution": "2K",
            "aspect_ratio": "1:1",
            "output_format": "png",
            "thinking_level": "high",
            "num_images": candidates,
        }
        if seed is not None:
            inp["seed"] = seed + idx * 101
        jobs.append(
            {
                "kind": "albedo",
                "enemy": eid,
                "endpoint": "google/nano-banana-3/edit",
                "input": inp,
                "out": str(enemy_art / "raw_albedo.png"),
                "tag": f"enemy:{eid} albedo",
                "units": candidates,
            }
        )
        if with_normals:
            jobs.append(
                {
                    "kind": "normal",
                    "enemy": eid,
                    "endpoint": "google/nano-banana-3/dense-perception",
                    "input": {
                        "image_url": str(enemy_art / ("raw_albedo_0.png" if candidates > 1 else "raw_albedo.png")),
                        "task": "surface_normals",
                        "resolution": "2K",
                        "aspect_ratio": "1:1",
                        "thinking_level": "high",
                    },
                    "out": str(enemy_art / "raw_normal.png"),
                    "tag": f"enemy:{eid} normals",
                    "units": 1,
                }
            )
    return jobs


def parse_enemy_list(preset: str | None, enemies_csv: str | None) -> list[str]:
    if enemies_csv:
        ids = [e.strip().lower() for e in enemies_csv.split(",") if e.strip()]
    elif preset:
        ids = list(PRESETS[preset])
    else:
        ids = list(PRESETS["small-test"])
    unknown = [e for e in ids if e not in ENEMY_SPECS]
    if unknown:
        raise SystemExit(f"Unknown enemy id(s): {unknown}. Valid: {list(ENEMY_SPECS)}")
    return ids


def main() -> int:
    ap = argparse.ArgumentParser(description="Generate & post-process Segnale Debole enemy textures via fal Nano Banana 3.")
    ap.add_argument("--preset", choices=list(PRESETS), default=None, help="Enemy subset preset (default: small-test).")
    ap.add_argument("--enemies", default=None, help="Comma-separated enemy ids (overrides --preset).")
    ap.add_argument("--style-key", type=Path, default=DEFAULT_KEY_PATH, help="Style key image passed as image_urls[0].")
    ap.add_argument("--palette", type=Path, default=DEFAULT_PALETTE_PATH, help="OKLab palette JSON.")
    ap.add_argument("--size", type=int, default=128, choices=(64, 128, 256), help="Output engine texture size (default: 128).")
    ap.add_argument("--candidates", type=int, default=1, choices=(1, 2, 3, 4), help="Candidates per enemy albedo call.")
    ap.add_argument("--with-normals", action="store_true", help="Run /dense-perception surface_normals and bake subtle cavity AO.")
    ap.add_argument("--max-calls", type=int, default=10, help="Hard cap on fal image generations (default: 10).")
    ap.add_argument("--seed", type=int, default=4201, help="Base seed for reproducibility.")
    ap.add_argument("--dry-run", action="store_true", help="Print plan, prompts, and cost estimate without calling fal.")
    ap.add_argument("--postprocess-only", action="store_true", help="Skip fal; post-process existing art-src/enemies/<id>/raw_albedo*.png.")
    ap.add_argument("--out-dir", type=Path, default=OUT_DIR, help="Output directory for engine .rgba/.png + manifest.json.")
    args = ap.parse_args()

    enemy_ids = parse_enemy_list(args.preset, args.enemies)

    if not args.style_key.exists():
        print(f"Style key not found at {args.style_key}; building from procedural swatches...")
        build_style_key(shots_dir=None, out_path=args.style_key)

    jobs = plan_jobs(enemy_ids, args.style_key, args.candidates, args.with_normals, args.seed)
    total_units = sum(j["units"] for j in jobs)
    est_usd = total_units * ESTIMATED_COST_USD_PER_2K

    print(f"Enemies:       {', '.join(enemy_ids)} ({len(enemy_ids)} total)")
    print(f"Style key:     {args.style_key}")
    print(f"Output size:   {args.size}x{args.size} (nearest-neighbor, seamless RGBA8)")
    print(f"Planned calls: {total_units} generation(s) (budget cap: {args.max_calls}) -> est. ${est_usd:.2f} USD")
    print(f"FAL_KEY set:   {'yes' if has_fal_key() else 'NO'}")

    if args.dry_run:
        print("\n--- DRY RUN PLAN (0 fal calls made) ---")
        for j in jobs:
            print(f"\n[{j['tag']}] endpoint={j['endpoint']} units={j['units']} out={j['out']}")
            if "prompt" in j["input"]:
                print("  prompt:", j["input"]["prompt"].replace("\n", " "))
            if "image_urls" in j["input"]:
                print("  image_urls:", j["input"]["image_urls"])
            if "image_url" in j["input"]:
                print("  image_url:", j["input"]["image_url"])
        return 0

    if not args.postprocess_only:
        if not has_fal_key():
            print(
                "\nERROR: FAL_KEY is not configured in the environment. "
                "Stopping before making any fal calls.",
                file=sys.stderr,
            )
            return 2
        if total_units > args.max_calls:
            print(
                f"\nERROR: Planned run needs {total_units} generations, exceeding --max-calls={args.max_calls}. "
                "Get explicit approval before increasing --max-calls.",
                file=sys.stderr,
            )
            return 3

        budget = BudgetGuard(max_calls=args.max_calls)
        try:
            for j in jobs:
                if j["kind"] == "albedo":
                    print(f"-> Running {j['tag']} ({j['endpoint']})...")
                    run(j["endpoint"], j["input"], out=j["out"], tag=j["tag"], budget=budget)
                elif j["kind"] == "normal":
                    src = Path(j["input"]["image_url"])
                    if not src.exists():
                        alt = src.with_name("raw_albedo.png")
                        if alt.exists():
                            j["input"]["image_url"] = str(alt)
                    print(f"-> Running {j['tag']} ({j['endpoint']})...")
                    run(j["endpoint"], j["input"], out=j["out"], tag=j["tag"], budget=budget, timeout=900)
        except FalError as e:
            print(f"ERROR during fal run: {e}", file=sys.stderr)
            return 4
        print(f"fal run complete: {budget.used} generation(s), est. ${budget.estimated_cost_usd:.2f} USD")

    # Post-process every requested enemy that has a raw albedo on disk.
    manifest_path = args.out_dir / "manifest.json"
    manifest: dict = {"version": 1, "size": args.size, "palette": str(args.palette.relative_to(ROOT)), "enemies": {}}
    if manifest_path.exists():
        try:
            prev = json.loads(manifest_path.read_text(encoding="utf-8"))
            if isinstance(prev.get("enemies"), dict):
                manifest["enemies"].update(prev["enemies"])
        except Exception:
            pass

    processed = 0
    for eid in enemy_ids:
        spec = ENEMY_SPECS[eid]
        enemy_art = ART_DIR / eid
        raw_albedo = enemy_art / "raw_albedo.png"
        if not raw_albedo.exists():
            raw_albedo = enemy_art / "raw_albedo_0.png"
        if not raw_albedo.exists():
            print(f"SKIP {eid}: no raw albedo found in {enemy_art}")
            continue
        raw_normal = enemy_art / "raw_normal.png"
        info = process_enemy_texture(
            raw_albedo_path=raw_albedo,
            out_dir=args.out_dir,
            review_dir=enemy_art / "review",
            enemy_id=eid,
            size=args.size,
            palette_path=args.palette,
            palette_strength=spec.palette_strength,
            seam_blend=spec.seam_blend,
            raw_normal_path=raw_normal if raw_normal.exists() else None,
            emissive_target_rgb=spec.emissive_target_rgb,
        )
        manifest["enemies"][eid] = info
        processed += 1
        print(
            f"Processed {eid}: {info['albedo_rgba']} ({info['albedo_bytes']} B), "
            f"seam RMS {info['seam_rms_before']} -> {info['seam_rms_after']}, "
            f"OKLab delta {info['mean_oklab_delta']}"
        )

    if processed > 0:
        args.out_dir.mkdir(parents=True, exist_ok=True)
        manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        print(f"Manifest updated: {manifest_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
