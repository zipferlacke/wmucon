#!/usr/bin/env python3
"""Trainingsausschnitte aus gerenderten Seiten, mit Scan-/Foto-Verschlechterung.

  python3 crops.py seiten_ordner labels.json ausgabe.npz [varianten_je_seite] [seed]

Jede Seite wird mehrfach verschlechtert (Drehung, Perspektive, Auflösung, Papierton mit
Farbverlauf, Graustufen der Tinte, Rauschen, Flecken, Unschärfe, JPEG). Um jedes Zeichen wird ein
Fenster von 5 × 8 Linienabständen ausgeschnitten und auf 40 × 64 Pixel gebracht (8 px je
Linienabstand) – genau so schneidet die Engine später aus.
"""
import io
import json
import random
import sys
import zlib
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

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


def norm_crop(c):
    """Kontrast je Ausschnitt angleichen (wie in der Engine): 2. bzw. 98. Perzentil → 0 / 255."""
    lo, hi = np.percentile(c, 2), np.percentile(c, 98)
    if hi - lo < 25:
        lo = min(lo, hi - 25)
    return np.clip((c.astype(np.float32) - lo) * 255.0 / max(hi - lo, 1), 0, 255).astype(np.uint8)


def degrade(img):
    """Seite verschlechtern; liefert Bild und 3×3-Abbildung für Koordinaten."""
    h, w = img.shape
    # Auflösung: Linienabstand zwischen ~5,5 und ~13 px
    s = rnd.uniform(0.45, 1.05)
    # andere Stichbilder: etwas breiter/schmaler, leicht geschert
    ax = rnd.uniform(0.88, 1.12)
    sh = rnd.uniform(-0.06, 0.06)
    M = np.array([[s * ax, s * sh, 0], [0, s, 0], [0, 0, 1]], dtype=np.float64)
    nw, nh = int(w * s * ax + abs(sh) * h * s), int(h * s)
    # Drehung + leichte Perspektive
    ang = np.deg2rad(rnd.uniform(-2.0, 2.0) if rnd.random() < 0.85 else rnd.uniform(-5, 5))
    cx, cy = nw / 2, nh / 2
    R = np.array([[np.cos(ang), -np.sin(ang), cx - cx * np.cos(ang) + cy * np.sin(ang)],
                  [np.sin(ang), np.cos(ang), cy - cx * np.sin(ang) - cy * np.cos(ang)], [0, 0, 1]])
    M = R @ M
    if rnd.random() < 0.5:
        d = lambda: rnd.uniform(-0.025, 0.025)
        srcq = np.float32([[0, 0], [nw, 0], [nw, nh], [0, nh]])
        dstq = np.float32([[nw * d(), nh * d()], [nw * (1 + d()), nh * d()], [nw * (1 + d()), nh * (1 + d())], [nw * d(), nh * (1 + d())]])
        P = cv2.getPerspectiveTransform(srcq, dstq)
        M = P @ M
    src_img = img
    # Strichstärke wie bei alten Drucken / Kopien: dicker oder dünner
    r = rnd.random()
    if r < 0.25:
        src_img = cv2.erode(img, np.ones((2, 2), np.uint8) if rnd.random() < 0.6 else np.ones((3, 3), np.uint8))
    elif r < 0.4:
        src_img = cv2.dilate(img, np.ones((2, 2), np.uint8))
    warped = cv2.warpPerspective(src_img, M, (nw, nh), flags=cv2.INTER_AREA if s < 0.8 else cv2.INTER_LINEAR, borderValue=255)
    a = warped.astype(np.float32) / 255.0  # 1 = Papier, 0 = Tinte
    # Tinte: nicht ganz schwarz, Papier: nicht ganz weiß, mit Farbverlauf / ungleichmäßigem Licht
    ink = rnd.uniform(0, 90)
    yy, xx = np.mgrid[0:nh, 0:nw].astype(np.float32)
    paper = rnd.uniform(185, 250) + rnd.uniform(-35, 15) * (
        np.cos((xx / nw - rnd.random()) * rnd.uniform(1, 3.5)) * np.cos((yy / nh - rnd.random()) * rnd.uniform(1, 3)))
    if rnd.random() < 0.3:  # Schatten am Rand (Buchfalz / Foto)
        paper -= rnd.uniform(20, 70) * np.exp(-(xx if rnd.random() < 0.5 else nw - xx) / (nw * rnd.uniform(0.03, 0.12)))
    g = ink + a * (paper - ink)
    # Papierstruktur + Rauschen
    g += nrng.normal(0, rnd.uniform(1.5, 12), g.shape)
    if rnd.random() < 0.5:
        lowf = cv2.resize(nrng.normal(0, 1, (max(nh // 40, 2), max(nw // 40, 2))).astype(np.float32), (nw, nh))
        g += lowf * rnd.uniform(2, 10)
    # Flecken / Staub
    for _ in range(int(rnd.uniform(0, 60) * (nw * nh) / 2e6)):
        r = rnd.uniform(0.5, 3.5)
        cv2.circle(g, (rnd.randrange(nw), rnd.randrange(nh)), int(r), float(rnd.uniform(ink, ink + 80)), -1)
    if rnd.random() < 0.6:
        g = cv2.GaussianBlur(g, (0, 0), rnd.uniform(0.3, 1.2))
    # Scanner mit Schwellwert (reines Schwarz-Weiß), manchmal
    if rnd.random() < 0.12:
        t = rnd.uniform(110, 170)
        g = np.where(g < t, rnd.uniform(0, 40), rnd.uniform(215, 255)).astype(np.float32)
    g = np.clip(g, 0, 255).astype(np.uint8)
    if rnd.random() < 0.7:
        buf = io.BytesIO()
        Image.fromarray(g).save(buf, "JPEG", quality=rnd.randint(35, 92))
        g = np.asarray(Image.open(io.BytesIO(buf.getvalue())).convert("L"))
    return g, M, s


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
