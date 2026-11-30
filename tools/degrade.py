#!/usr/bin/env python3
"""Macht aus einer sauberen Seite (PNG) einen „Scan“ und ein „Handyfoto“.

  python3 tools/degrade.py seite.png ausgabe-basis [seed]
→ ausgabe-basis-scan.jpg  (150 dpi, leicht schief, Rauschen, grauer Hintergrund)
→ ausgabe-basis-photo.jpg (perspektivisch, ungleichmäßiges Licht, Unschärfe)
Benötigt Pillow und numpy.
"""
import random
import sys

import numpy as np
from PIL import Image, ImageFilter

src, base = sys.argv[1], sys.argv[2]
rnd = random.Random(int(sys.argv[3]) if len(sys.argv) > 3 else 1)
img = Image.open(src).convert("L")

# Scan: halbe Auflösung, kleine Drehung, Papierton, Rauschen
scan = img.resize((img.width // 2, img.height // 2), Image.LANCZOS)
scan = scan.rotate(rnd.uniform(-1.2, 1.2), resample=Image.BICUBIC, fillcolor=255, expand=False)
a = np.asarray(scan, dtype=np.float32)
a = a * 0.86 + 22 + np.random.default_rng(rnd.randrange(1 << 30)).normal(0, 6, a.shape)
Image.fromarray(a.clip(0, 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(0.5)).save(
    f"{base}-scan.jpg", quality=80)

# Foto: Perspektive, Lichtverlauf, Unschärfe, Farbe
w, h = img.size
d = lambda: rnd.uniform(0.01, 0.05)
quad = (w * d(), h * d(), w * d(), h * (1 - d()), w * (1 - d()), h * (1 - d()), w * (1 - d()), h * d())
photo = img.transform((w, h), Image.QUAD, quad, resample=Image.BICUBIC, fillcolor=200)
a = np.asarray(photo, dtype=np.float32)
yy, xx = np.mgrid[0:h, 0:w]
light = 0.75 + 0.25 * np.cos((xx / w - rnd.random()) * 2.2) * np.cos((yy / h - rnd.random()) * 1.6)
a = a * light + np.random.default_rng(rnd.randrange(1 << 30)).normal(0, 4, a.shape)
g = Image.fromarray(a.clip(0, 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(0.9))
Image.merge("RGB", (g.point(lambda v: min(255, v + 8)), g, g.point(lambda v: v * 0.93))).save(
    f"{base}-photo.jpg", quality=85)
