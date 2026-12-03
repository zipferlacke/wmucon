#!/usr/bin/env python3
"""Ausschnitte für das Notenmodell aus einer echten, von Hand geprüften Seite (z. B. einem Scan aus
dem eigenen Gesangbuch) – zum Nachtrainieren auf eine bestimmte Notenausgabe.

  python3 page_crops.py seite.png koepfe.json ausgabe.npz [kopien_je_kopf]

koepfe.json: Liste von Köpfen {"x", "y", "il", "head", "stem", "flags", "dots"} in Pixeln der Seite
(il = Linienabstand der Notenzeile; Werte wie in notes_crops.py, head 0 = kein Kopf). Jeder Kopf
wird mehrfach mit kleinen Verschiebungen, Größen-, Strich- und Rauschänderungen ausgeschnitten.

Danach mit synthetischen Ausschnitten gemischt weitertrainieren, damit nichts verlernt wird:
  OMR_LR=6e-4 python3 train_notes.py seite.npz,seite.npz,noten_klavier.npz notes.onnx 2 notes.pt
"""
import json
import random
import sys

import cv2
import numpy as np
from PIL import Image

import augment

W, H, PX, OFF_X = 56, 96, 8.0, 0.75
page, labels, out = sys.argv[1], sys.argv[2], sys.argv[3]
copies = int(sys.argv[4]) if len(sys.argv) > 4 else 24
rnd = random.Random(1)
nrng = np.random.default_rng(1)
im = np.asarray(Image.open(page).convert("L"))
rows = json.loads(open(labels).read())
X, YH, YS, YF, YD = [], [], [], [], []
for r in rows:
    il = r["il"]
    for _ in range(copies):
        jil = il * rnd.uniform(0.92, 1.08)
        cx = r["x"] + rnd.uniform(-0.2, 0.2) * il + OFF_X * jil
        cy = r["y"] + rnd.uniform(-0.15, 0.15) * il
        k = PX / jil
        A = np.float32([[k, 0, W / 2 - cx * k], [0, k, H / 2 - cy * k]])
        c = cv2.warpAffine(im, A, (W, H), flags=cv2.INTER_AREA if k < 1 else cv2.INTER_LINEAR, borderValue=255)
        q = rnd.random()
        if q < 0.2:
            c = cv2.erode(c, np.ones((2, 2), np.uint8))
        elif q < 0.35:
            c = cv2.dilate(c, np.ones((2, 2), np.uint8))
        if rnd.random() < 0.4:
            c = cv2.GaussianBlur(c, (0, 0), rnd.uniform(0.3, 0.9))
        c = np.clip(c.astype(np.float32) + nrng.normal(0, rnd.uniform(0, 10), c.shape), 0, 255).astype(np.uint8)
        X.append(augment.norm_crop(c))
        h = r["head"]
        YH.append(h)
        YS.append(r["stem"] if h else 0)
        YF.append(r["flags"] if h else 0)
        YD.append(r["dots"] if h else 0)
n = len(X)
np.savez_compressed(out, x=np.stack(X), head=np.array(YH, np.int8), stem=np.array(YS, np.int8), flags=np.array(YF, np.int8),
                    dots=np.array(YD, np.int8), g=np.full(n, 50, np.int16))
print("gespeichert", n)
