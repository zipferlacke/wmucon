#!/usr/bin/env python3
"""Trainingsausschnitte für das Notenmodell (ein Ausschnitt je Notenkopf).

  python3 notes_crops.py seiten_ordner[,ordner2] labels.json ausgabe.npz [varianten_je_seite] [seed]

Zu jedem Notenkopf aus MuseScores SVG-Export werden die Antworten geometrisch bestimmt:
  Kopf    0 kein Kopf, 1 gefüllt, 2 halbe, 3 ganze, 4 Doppelganze
  Hals    0 keiner, 1 nach oben, 2 nach unten
  Fähnchen/Balken  0 … 3 (3 = 32stel und kürzer)
  Punkte  0 … 2
Der Ausschnitt ist 7 × 12 Linienabstände groß (8 px je Linienabstand → 56 × 96 px – fein genug,
um zwei Fähnchen bzw. Balken zu trennen); der Kopf sitzt waagrecht bei 2,75 Linienabständen,
senkrecht in der Mitte – so passen Hals, Balken,
Fähnchen und Punkte hinein. Dazu „kein Kopf“-Beispiele (Pausen, Vorzeichen, Punkte, Text,
leere Linien, knapp daneben).
"""
import json
import random
import re
import sys
import zlib
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

import augment

srcs, labels_path, out = [Path(p) for p in sys.argv[1].split(",")], sys.argv[2], sys.argv[3]
variants = int(sys.argv[4]) if len(sys.argv) > 4 else 2
rnd = random.Random(int(sys.argv[5]) if len(sys.argv) > 5 else 3)
nrng = np.random.default_rng(rnd.randrange(1 << 30))
labels = json.loads(Path(labels_path).read_text())
key2cls = labels["keys"]

W, H, PX = 56, 96, 8.0
OFF_X = 0.75  # Fenstermitte liegt 0,75 Linienabstände rechts vom Kopf
HEAD = {"head_filled": 1, "head_half": 2, "head_whole": 3, "head_breve": 4}
FLAG = {"flag8": 1, "flag16": 2, "flag32": 3}
SVG_SCALE = 0.5  # render.py: 180 dpi / 360 SVG-Einheiten


def crop(g, cx, cy, il):
    k = PX / il
    A = np.float32([[k, 0, W / 2 - (cx + OFF_X * il) * k], [0, k, H / 2 - cy * k]])
    c = cv2.warpAffine(g, A, (W, H), flags=cv2.INTER_AREA if k < 1 else cv2.INTER_LINEAR, borderValue=255)
    return augment.norm_crop(c)


def beams_of(svg):
    """Balken als Mittellinien (x0, y0, x1, y1) in Seitenpixeln."""
    res = []
    for d in re.findall(r'class="Beam"[^>]* d="([^"]*)"', svg):
        nums = [float(v) for v in re.findall(r"-?\d+(?:\.\d+)?", d)]
        if len(nums) < 8:
            continue
        (xa, ya), (xb, yb), (xc, yc), (xd, yd) = [(nums[i] * SVG_SCALE, nums[i + 1] * SVG_SCALE) for i in range(0, 8, 2)]
        # Polygon: a→b obere Kante, c→d untere (rückwärts)
        x0, x1 = min(xa, xb), max(xa, xb)
        top = (ya, yb) if xa <= xb else (yb, ya)
        bot = (yd, yc) if xa <= xb else (yc, yd)
        res.append((x0, (top[0] + bot[0]) / 2, x1, (top[1] + bot[1]) / 2))
    return res


def annotate(d, svg):
    """Köpfe mit Antworten: Liste (x, y, kopf, hals, fähnchen, punkte)."""
    il = d["il"]
    items = d["items"]
    heads, stems, hooks, dots = [], [], [], []
    for cls, key, x0, y0, x1, y1 in items:
        lab = key2cls.get(key)
        if cls == "Note" and lab in HEAD:
            heads.append([x0, y0, x1, y1, HEAD[lab]])
        elif cls == "Stem":
            stems.append(((x0 + x1) / 2, y0, y1))
        elif cls == "Hook" and lab in FLAG:
            hooks.append((x0, y0, x1, y1, FLAG[lab]))
        elif cls == "NoteDot":
            dots.append(((x0 + x1) / 2, (y0 + y1) / 2))
    beams = beams_of(svg)
    out = []
    for x0, y0, x1, y1, kind in heads:
        cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
        stem, flags = 0, 0
        if kind in (1, 2):
            cand = [s for s in stems if x0 - 0.25 * il <= s[0] <= x1 + 0.25 * il and s[1] - 0.7 * il <= cy <= s[2] + 0.7 * il]
            if cand:
                s = min(cand, key=lambda s: min(abs(s[0] - x0), abs(s[0] - x1)))
                up = (s[1] + s[2]) / 2 < cy
                stem = 1 if up else 2
                tip, dirn = (s[1], 1) if up else (s[2], -1)
                nh = sum(1 for h in hooks if abs(h[0] - s[0]) < 0.5 * il and h[1] - 0.6 * il <= tip <= h[3] + 0.6 * il)
                hk = max([h[4] for h in hooks if abs(h[0] - s[0]) < 0.5 * il and h[1] - 0.6 * il <= tip <= h[3] + 0.6 * il] or [0])
                nb = 0
                for bx0, by0, bx1, by1 in beams:
                    if bx0 - 0.15 * il <= s[0] <= bx1 + 0.15 * il:
                        t = 0 if bx1 == bx0 else (s[0] - bx0) / (bx1 - bx0)
                        by = by0 + t * (by1 - by0)
                        if -0.6 * il <= (by - tip) * dirn <= 2.4 * il:
                            nb += 1
                flags = min(3, max(hk if nh else 0, nb))
        nd = 0
        for dx, dy in dots:
            if 0.1 * il <= dx - x1 <= 2.3 * il and -0.85 * il <= dy - cy <= 0.45 * il:
                # nicht, wenn ein anderer Kopf näher davor liegt (Akkord in der anderen Stimme)
                closer = any(h is not None and h[2] < dx and h[2] > x1 + 0.2 * il and abs((h[1] + h[3]) / 2 - dy) < 0.6 * il for h in heads)
                if not closer:
                    nd += 1
        out.append((cx, cy, kind, stem, flags, min(nd, 2), x1 - x0))
    return out


X, YH, YS, YF, YD, G = [], [], [], [], [], []
pages = sorted(p for src in srcs for p in src.glob("*-*.json"))
stats = np.zeros((5, 3, 4, 3), dtype=np.int64)
for pi, js in enumerate(pages):
    d = json.loads(js.read_text())
    png, svgf = js.with_suffix(".png"), js.with_suffix(".svg")
    if not png.exists() or not svgf.exists():
        continue
    ann = annotate(d, svgf.read_text())
    if not ann:
        continue
    im = Image.open(png)
    bg = Image.new("L", im.size, 255)
    bg.paste(im.convert("L"), mask=im.split()[-1] if im.mode == "RGBA" else None)
    img = np.asarray(bg)
    piece = js.stem.rsplit("-", 1)[0]
    group = zlib.crc32(piece.encode()) % 100
    il0 = d["il"]
    # „kein Kopf“: andere Zeichen und leere Stellen
    neg = []
    for cls, key, x0, y0, x1, y1 in d["items"]:
        if cls in ("Rest", "Accidental", "NoteDot", "Hook", "Lyrics", "Clef", "KeySig", "TimeSig", "Articulation",
                   "Dynamic", "Fermata", "Text", "StaffText", "Fingering") and rnd.random() < 0.5:
            neg.append(((x0 + x1) / 2, (y0 + y1) / 2))
    lines = d.get("lines", [])
    for _ in range(max(8, len(ann) // 5)):
        if not lines:
            break
        neg.append((rnd.uniform(0, img.shape[1]), rnd.choice(lines) + rnd.uniform(-2.5, 2.5) * il0))
    # knapp neben echten Köpfen (zwischen zwei Köpfen, auf dem Hals …)
    for cx, cy, *_ in rnd.sample(ann, min(len(ann), max(4, len(ann) // 8))):
        a = rnd.uniform(0, 6.28)
        r = rnd.uniform(0.9, 2.0) * il0
        neg.append((cx + r * np.cos(a), cy + r * np.sin(a)))
    heads_xy = [(a[0], a[1]) for a in ann]
    neg = [(x, y) for x, y in neg if all(abs(x - hx) > 0.7 * il0 or abs(y - hy) > 0.6 * il0 for hx, hy in heads_xy)]
    for _v in range(variants):
        g, M, s = augment.degrade(img, rnd, nrng)
        il = il0 * s
        samples = [(cx, cy, (kind, stem, fl, nd)) for cx, cy, kind, stem, fl, nd, _w in ann]
        samples += [(x, y, (0, 0, 0, 0)) for x, y in neg]
        for x, y, lab in samples:
            p = M @ np.array([x, y, 1.0])
            px, py = p[0] / p[2], p[1] / p[2]
            jil = il * rnd.uniform(0.9, 1.1)
            jx, jy = rnd.uniform(-0.25, 0.25) * il, rnd.uniform(-0.2, 0.2) * il
            X.append(crop(g, px + jx, py + jy, jil))
            YH.append(lab[0])
            YS.append(lab[1])
            YF.append(lab[2])
            YD.append(lab[3])
            G.append(group)
            stats[lab] += 1
    if pi % 20 == 0:
        print(f"{pi}/{len(pages)} Seiten, {len(X)} Ausschnitte", flush=True)
np.savez_compressed(out, x=np.stack(X), head=np.array(YH, np.int8), stem=np.array(YS, np.int8), flags=np.array(YF, np.int8),
                    dots=np.array(YD, np.int8), g=np.array(G, np.int16))
print("gespeichert", len(X))
for k, name in enumerate(["kein", "gefüllt", "halbe", "ganze", "doppelganze"]):
    t = stats[k]
    print(f"  {name:12s} {t.sum():7d}  Hals {t.sum(axis=(1, 2)).tolist()}  Fähnchen {t.sum(axis=(0, 2)).tolist()}  Punkte {t.sum(axis=(0, 1)).tolist()}")
