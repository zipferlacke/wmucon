#!/usr/bin/env python3
"""Trainingsausschnitte aus gerenderten Seiten, mit Scan-/Foto-Verschlechterung.

  python3 crops.py seiten_ordner labels.json ausgabe.npz [varianten_je_seite] [seed]

Jede Seite wird mehrfach verschlechtert (Drehung, Perspektive, Auflösung, Papierton mit
Farbverlauf, Graustufen der Tinte, Rauschen, Flecken, Unschärfe, JPEG). Um jedes Zeichen wird ein
Fenster von 5 × 8 Linienabständen ausgeschnitten und auf 40 × 64 Pixel gebracht (8 px je
Linienabstand) – genau so schneidet die Engine später aus.
"""
import json
import random
import sys
import zlib
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

import augment

srcs, labels_path, out = [Path(p) for p in sys.argv[1].split(",")], sys.argv[2], sys.argv[3]
variants = int(sys.argv[4]) if len(sys.argv) > 4 else 2
rnd = random.Random(int(sys.argv[5]) if len(sys.argv) > 5 else 1)
nrng = np.random.default_rng(rnd.randrange(1 << 30))
labels = json.loads(Path(labels_path).read_text())
classes = labels["classes"]
key2cls = labels["keys"]  # Glyph-Schlüssel → Klassenname
cls_of_svgclass = labels.get("by_class", {})  # SVG-Klasse → Klassenname (z. B. Dynamic)
CI = {c: i for i, c in enumerate(classes)}
W, H, PX = 40, 64, 8.0  # Fenster in px, px je Linienabstand
# häufige Klassen ausdünnen
KEEP = labels.get("keep", {})
# als „anderes“ (Hintergrund mit Inhalt): Balken, Taktstriche, Hilfslinien, Bögen, Text …
OTHER_SVG = set(labels.get("other_svg", []))


def degrade(img):
    return augment.degrade(img, rnd, nrng)


norm_crop = augment.norm_crop


def crop(g, cx, cy, il):
    """Fenster um (cx, cy): 5 × 8 Linienabstände → 40 × 64 px."""
    k = PX / il
    A = np.float32([[k, 0, W / 2 - cx * k], [0, k, H / 2 - cy * k]])
    c = cv2.warpAffine(g, A, (W, H), flags=cv2.INTER_AREA if k < 1 else cv2.INTER_LINEAR, borderValue=255)
    return norm_crop(c)


X, Y, G = [], [], []
pages = sorted(p for src in srcs for p in src.glob("*-*.json"))
for pi, js in enumerate(pages):
    d = json.loads(js.read_text())
    png = js.with_suffix(".png")
    if not png.exists():
        continue
    im = Image.open(png)
    bg = Image.new("L", im.size, 255)
    bg.paste(im.convert("L"), mask=im.split()[-1] if im.mode == "RGBA" else None)
    img = np.asarray(bg)
    piece = js.stem.rsplit("-", 1)[0]
    group = zlib.crc32(piece.encode()) % 100  # für Trennung Training/Validierung nach Stück
    items = d["items"]
    for _v in range(variants):
        g, M, s = degrade(img)
        il = d["il"] * s
        samples = []
        boxes = []
        for cls, key, x0, y0, x1, y1 in items:
            boxes.append((x0, y0, x1, y1))
            lab = key2cls.get(key) or cls_of_svgclass.get(cls)
            if lab is None and cls in OTHER_SVG:
                lab = "other"
            if lab is None or lab == "skip":
                continue
            if rnd.random() > KEEP.get(lab, 1.0):
                continue
            samples.append((lab, (x0 + x1) / 2, (y0 + y1) / 2))
        # Hintergrund: zufällige Stellen nahe den Notenzeilen
        lines = d.get("lines", [])
        for _ in range(max(10, len(samples) // 6)):
            if not lines:
                break
            ly = rnd.choice(lines) + rnd.uniform(-3, 3) * d["il"]
            lx = rnd.uniform(0, img.shape[1])
            if any(b[0] - 3 < lx < b[2] + 3 and b[1] - 3 < ly < b[3] + 3 for b in boxes):
                continue
            samples.append(("background", lx, ly))
        for lab, x, y in samples:
            p = M @ np.array([x, y, 1.0])
            px, py = p[0] / p[2], p[1] / p[2]
            jil = il * rnd.uniform(0.9, 1.1)
            jx, jy = rnd.uniform(-0.3, 0.3) * il, rnd.uniform(-0.3, 0.3) * il
            X.append(crop(g, px + jx, py + jy, jil))
            Y.append(CI[lab])
            G.append(group)
    if pi % 20 == 0:
        print(f"{pi}/{len(pages)} Seiten, {len(X)} Ausschnitte", flush=True)
np.savez_compressed(out, x=np.stack(X), y=np.array(Y, dtype=np.int16), g=np.array(G, dtype=np.int16), classes=np.array(classes))
print("gespeichert", len(X))
