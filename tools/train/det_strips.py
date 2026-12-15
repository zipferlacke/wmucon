#!/usr/bin/env python3
"""Trainingsdaten für das Erkennungsmodell: Notenzeilen-Streifen mit allen Zeichen als Rahmen.

  python3 det_strips.py seiten_ordner[,weitere] labels.json ausgabe_ordner [varianten_je_seite] [seed]

Jede gerenderte Seite (render.py: PNG + JSON mit Zeichen und Notenlinien) wird mehrfach
verschlechtert (augment.degrade: Auflösung, Perspektive, Strichstärke, Papier, Rauschen, Flecken,
Unschärfe, JPEG). Aus dem verschlechterten Bild wird jede Notenzeile so ausgeschnitten, wie es die
Engine tut: gerade gerichtet, 8 px je Linienabstand, 16 Linienabstände hoch (128 px), Zeilenmitte
bei y = 64; dazu eine kleine Restschräge wie nach einer echten Schräglagen-Korrektur.

Ausgabe: ausgabe_ordner/streifen/NNNNNN.png und ausgabe_ordner/labels.jsonl mit je Zeile
{"img": "...png", "page": Seite, "group": 0..99 (Stück, für die Trennung Training/Prüfung),
 "boxes": [[klasse, x0, y0, x1, y1], …]} in Streifen-Pixeln; Klassen in ausgabe_ordner/classes.json.

Wird nach jeder Seite gespeichert; ein erneuter Aufruf überspringt fertige Seiten (abgebrochene
Läufe gehen dort weiter, neue Seiten im Eingabeordner kommen dazu).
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

PX = 8.0  # px je Linienabstand
H = 128  # Streifenhöhe (16 Linienabstände)
MID = H / 2

srcs = [Path(p) for p in sys.argv[1].split(",")]
labels = json.loads(Path(sys.argv[2]).read_text())
out = Path(sys.argv[3])
variants = int(sys.argv[4]) if len(sys.argv) > 4 else 2
rnd = random.Random(int(sys.argv[5]) if len(sys.argv) > 5 else 1)
nrng = np.random.default_rng(rnd.randrange(1 << 30))

# Erkennungsklassen: alle Zeichenklassen außer Hintergrund/„anderes“, dazu die Striche, damit das
# Modell selbst entscheidet, ob ein senkrechter Strich ein Hals, ein Taktstrich oder Teil eines ♭/♯ ist
EXTRA = {"Stem": "stem", "Beam": "beam", "BarLine": "barline"}
CLASSES = [c for c in labels["classes"] if c not in ("background", "other")] + list(EXTRA.values())
CI = {c: i for i, c in enumerate(CLASSES)}
key2cls = labels["keys"]
by_class = labels.get("by_class", {})

(out / "streifen").mkdir(parents=True, exist_ok=True)
(out / "classes.json").write_text(json.dumps(CLASSES))


def staves_of(lines, il):
    """Notenlinien (y) zu Notenzeilen mit je 5 Linien gruppieren → Mitte (y der 3. Linie)."""
    lines = sorted(lines)
    groups, cur = [], []
    for y in lines:
        if cur and y - cur[-1] > 1.6 * il:
            groups.append(cur)
            cur = []
        cur.append(y)
    if cur:
        groups.append(cur)
    return [g[2] for g in groups if len(g) == 5]


def label_of(cls, key):
    if cls in EXTRA:
        return EXTRA[cls]
    lab = key2cls.get(key) or by_class.get(cls)
    return None if lab in (None, "skip", "other", "background") else lab


# schon Fertiges übernehmen: Seiten überspringen, Nummern danach weiterzählen
labels_file = out / "labels.jsonl"
done = set()
n = 0
if labels_file.exists():
    for line in labels_file.read_text().splitlines():
        try:
            r = json.loads(line)
        except json.JSONDecodeError:
            continue  # halb geschriebene letzte Zeile
        done.add(r.get("page"))
        n = max(n, int(r["img"].split(".")[0]) + 1)
labels_out = open(labels_file, "a")
pages = sorted(p for src in srcs for p in src.glob("*-*.json"))
todo = [p for p in pages if str(p.resolve()) not in done]
if done:
    print(f"{len(pages) - len(todo)} Seiten schon fertig, {len(todo)} übrig", flush=True)
for pi, js in enumerate(todo):
    d = json.loads(js.read_text())
    png = js.with_suffix(".png")
    if not png.exists():
        continue
    im = Image.open(png)
    bg = Image.new("L", im.size, 255)
    bg.paste(im.convert("L"), mask=im.split()[-1] if im.mode == "RGBA" else None)
    img = np.asarray(bg)
    il0 = d["il"]
    centers = staves_of(d.get("lines", []), il0)
    if not centers:
        continue
    piece = js.stem.rsplit("-", 1)[0]
    group = zlib.crc32(piece.encode()) % 100
    items = [(label_of(c, k), x0, y0, x1, y1) for c, k, x0, y0, x1, y1 in d["items"]]
    items = [it for it in items if it[0] is not None]
    width = int(img.shape[1] * PX / il0)
    rows = []
    for _v in range(variants):
        g, M, _s = augment.degrade(img, rnd, nrng)
        for yc in centers:
            # Streifenpixel (u, v) → Originalseite (x, y) → verschlechtertes Bild (über M)
            tilt = np.deg2rad(rnd.uniform(-0.4, 0.4))  # Rest nach Schräglagen-Korrektur
            dy = rnd.uniform(-0.25, 0.25) * PX  # Zeile nicht immer genau mittig
            u, v = np.meshgrid(np.arange(width, dtype=np.float32), np.arange(H, dtype=np.float32))
            x = u * il0 / PX
            y = yc + (v - MID + dy) * il0 / PX + (x - img.shape[1] / 2) * np.tan(tilt)
            q = M @ np.stack([x.ravel(), y.ravel(), np.ones(x.size, np.float32)])
            mx = (q[0] / q[2]).reshape(H, width).astype(np.float32)
            my = (q[1] / q[2]).reshape(H, width).astype(np.float32)
            strip = cv2.remap(g, mx, my, cv2.INTER_AREA if il0 * M[1, 1] > PX else cv2.INTER_LINEAR, borderValue=255)
            strip = augment.norm_crop(strip)
            boxes = []
            for lab, x0, y0, x1, y1 in items:
                cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
                # gleiche Abbildung rückwärts (Schräge/Versatz), Rahmen in Streifenpixeln
                off = (cx - img.shape[1] / 2) * np.tan(tilt)
                v0 = (y0 - yc - off) * PX / il0 + MID - dy
                v1 = (y1 - yc - off) * PX / il0 + MID - dy
                if lab == "barline":
                    # Taktstriche gehen oft über mehrere Zeilen: auf den Streifen kürzen, wenn sie
                    # diese Zeile kreuzen
                    v0, v1 = max(v0, 0.0), min(v1, H - 0.5)
                    if not (v0 < MID + 2 * PX and v1 > MID - 2 * PX):
                        continue
                vc = (v0 + v1) / 2
                if vc < 0 or vc >= H:
                    continue
                boxes.append([CI[lab], round(x0 * PX / il0, 1), round(v0, 1), round(x1 * PX / il0, 1), round(v1, 1)])
            name = f"{n:06d}.png"
            cv2.imwrite(str(out / "streifen" / name), strip)
            rows.append({"img": name, "page": str(js.resolve()), "group": group, "boxes": boxes})
            n += 1
    # Seite fertig: auf einmal anhängen (bei Abbruch fehlt höchstens diese Seite)
    labels_out.write("".join(json.dumps(r) + "\n" for r in rows))
    labels_out.flush()
    if pi % 20 == 0:
        print(f"{pi}/{len(todo)} Seiten, {n} Streifen", flush=True)
labels_out.close()
print("fertig:", n, "Streifen,", len(CLASSES), "Klassen")
