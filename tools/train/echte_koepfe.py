#!/usr/bin/env python3
"""Ausschnitte fürs Notenmodell aus echten Scans (labels.jsonl von echte_streifen.py).

  python3 echte_koepfe.py streifen_ordner ausgabe.npz [varianten]
"""
import json
import random
import sys
from pathlib import Path

import cv2
import numpy as np

import augment

W, H, OFF = 56, 96, 6.0  # wie notes_crops.py: 8 px je Linienabstand, Kopf bei 2,75 Linienabständen
src, out, variants = Path(sys.argv[1]), sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 2
rnd = random.Random(1)
X, Y = [], []
for line in open(src / "labels.jsonl"):
    r = json.loads(line)
    img = cv2.imread(str(src / "streifen" / r["img"]), 0)
    real = [n for n in r["notes"] if n[2]]
    neg = [n for n in r["notes"] if not n[2] and all(abs(n[0] - h[0]) > 6 or abs(n[1] - h[1]) > 5 for h in real)]
    # knapp daneben und eine Stufe höher/tiefer liegt kein Kopf (mehr)
    for n in rnd.sample(real, min(len(real), 4)):
        q = [n[0] + rnd.choice([-1, 0, 0, 1]) * rnd.uniform(8, 14), n[1] + rnd.choice([-1, 1]) * rnd.uniform(5.5, 12), 0, 0, 0, 0]
        if all(abs(q[0] - h[0]) > 6 or abs(q[1] - h[1]) > 5 for h in real):
            neg.append(q)
    for n in real + rnd.sample(neg, min(len(neg), len(real) // 3 + 1)):
        # der Ausschnitt soll (fast) ganz im 128 px hohen Streifen liegen
        if abs(n[1] - 64) > 30:
            continue
        for _ in range(variants):
            k = 1 / rnd.uniform(0.9, 1.1)
            cx, cy = n[0] + OFF + rnd.uniform(-2, 2), n[1] + rnd.uniform(-1.6, 1.6)
            A = np.float32([[k, 0, W / 2 - cx * k], [0, k, H / 2 - cy * k]])
            X.append(augment.norm_crop(cv2.warpAffine(img, A, (W, H), flags=cv2.INTER_LINEAR, borderValue=255)))
            Y.append(n[2:])
Y = np.array(Y, np.int8)
np.savez_compressed(out, x=np.stack(X), head=Y[:, 0], stem=Y[:, 1], flags=Y[:, 2], dots=Y[:, 3], g=np.full(len(X), 50, np.int16))
print(len(X), "Ausschnitte; Kopf", np.bincount(Y[:, 0], minlength=5), "Fähnchen", np.bincount(Y[:, 2]), "Punkte", np.bincount(Y[:, 3]))
