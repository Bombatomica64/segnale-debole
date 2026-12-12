# /// script
# requires-python = ">=3.10"
# dependencies = ["pillow>=10", "numpy>=1.26"]
# ///
"""Bake the Station 07 sky. uv run tools/assets/horizon.py, CPU only.

Longitude zero is north. The lower edge falls six degrees below the horizon.
The planet, corona, ash bands and stars all occupy the same angular space.
"""
from pathlib import Path

import numpy as np
from PIL import Image

rng = np.random.default_rng(706)
W, H = 3072, 832
lon = np.linspace(-np.pi, np.pi, W, endpoint=False, dtype=np.float32)[None, :]
lat = np.linspace(np.pi / 2, -0.105, H, dtype=np.float32)[:, None]


def noise(w, h):
    # Periodic longitude, with a gutter for the bicubic kernel.
    a = rng.standard_normal((h, w), dtype=np.float32)
    a = np.pad(a, ((0, 0), (2, 2)), mode="wrap")
    image = Image.fromarray(a)
    return np.asarray(image.resize((W, H), Image.Resampling.BICUBIC, box=(2, 0, w + 2, h)))


def clouds(w, h):
    return sum(noise(w << i, h << i) * 0.61**i for i in range(6))


def sat(t):
    return np.clip(t, 0, 1)


def paint(rgb, weight):
    return np.array(rgb, dtype=np.float32) * weight[..., None]


def disk(azimuth, elevation):
    c = np.sin(lat) * np.sin(elevation) + np.cos(lat) * np.cos(elevation) * np.cos(lon - azimuth)
    return np.arccos(np.clip(c, -1, 1))


# A warm horizon behind a dark, thin atmosphere. Work in display values
# since the sampled texture will be converted to linear by the renderer.
y = lat + 0.045 * np.sin(3 * lon)
sky = paint([10, 15, 32], np.ones_like(y))
sky += paint([124, 26, 19], np.exp(-((y - 0.29) / 0.38) ** 2))
sky += paint([130, 77, 20], np.exp(-((y - 0.26) / 0.17) ** 2))
sky += paint([40, 23, 45], np.exp(-((y - 0.77) / 0.28) ** 2))
stars = rng.random((H, W), dtype=np.float32)
sky += paint([204, 207, 220], sat((stars - 0.9988) * 780) ** 2 * np.cos(lat) * sat(2 * lat))
vapor = clouds(19, 22)
ash = clouds(9, 54)
sky += paint([20, 13, 12], vapor * sat(1.6 - lat * 1.4))

# Eclipsed sun, with a granular rim and a single bright breaking edge.
d = disk(-0.57, 0.64)
r = d - 0.228
flash = disk(-0.344, 0.52)
sky += paint([232, 139, 43], np.exp(-np.abs(r) * 14) * (1 + vapor * 0.19))
sky += paint([98, 67, 45], np.exp(-d * 2.4))
rock = paint([23, 15, 28], np.ones_like(r)) + paint([7, 4, 5], vapor)
rock += paint([68, 23, 12], np.exp(-np.abs(r) * 25))
sky = np.where((r < 0)[..., None], rock, sky)
sky += paint([255, 193, 91], np.exp(-np.abs(r) * 195))
sky += paint([255, 222, 128], np.exp(-flash * 17))
sky += paint([162, 85, 50], np.exp(-np.abs(lat - 0.52) * 300 - flash * 3.8))

# Far, partially lit satellite over the opposite rim of the crater.
moon = disk(2.61, 0.53)
shadow = disk(2.52, 0.58)
sky += paint([83, 82, 71], sat((0.113 - moon) * 600) * sat((shadow - 0.134) * 33) * (1 + 0.13 * vapor))
sky += paint([40, 26, 12], np.exp(-np.abs(moon - 0.112) * 175))

# Wind cuts through the corona in the foreground.
wind = y + vapor * 0.019 + 0.02 * np.sin(lon * 11)
cover = sat(ash * 0.42 + 0.12 + np.sin(wind * 48) * 0.27) * sat((0.8 - wind) * 4)
sky = sky * (1 - 0.54 * cover[..., None]) + paint([47, 19, 32], cover)
sky += paint([58, 24, 9], sat(0.6 - np.abs(ash)) * cover)
sky += paint([1, 1, 1], rng.uniform(-1.5, 1.5, (H, W)).astype(np.float32))
sky = np.clip(sky, 0, 255).astype(np.uint8)
sky[:, -1] = sky[:, 0]
sky[0] = sky[0].mean(axis=0)
Image.fromarray(sky).save(Path(__file__).resolve().parents[2] / "assets/eclipse.png")
