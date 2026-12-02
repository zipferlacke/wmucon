#!/usr/bin/env python3
"""Kontaktbogen: alle Glyph-Formen je SVG-Klasse mit Schlüssel, zum einmaligen Benennen.

  python3 sheet.py seiten_ordner ausgabe.png [klassen,…]
"""
import collections
import json
import sys
from pathlib import Path

from PIL import Image, ImageDraw

src, out = Path(sys.argv[1]), sys.argv[2]
want = set(sys.argv[3].split(",")) if len(sys.argv) > 3 else None
SKIP = {"BarLine", "Beam", "Stem", "LedgerLine", "SlurSegment", "TieSegment", "Text", "Lyrics", "InstrumentName",
        "MeasureNumber", "Tempo", "Bracket", "StaffText", "Harmony", "Fingering", "TupletNumber", "Tuplet",
        "HairpinSegment", "VoltaSegment", "TextLineSegment", "OttavaSegment", "PedalSegment", "TrillSegment",
        "GlissandoSegment", "LyricsLine", "LyricsLineSegment", "Box", "VBox", "HBox", "SystemText", "RehearsalMark"}
ex = collections.defaultdict(list)
for js in sorted(src.glob("*-*.json")):
    d = json.loads(js.read_text())
    for cls, key, x0, y0, x1, y1 in d["items"]:
        if cls in SKIP or (want and cls not in want) or key.endswith(":line"):
            continue
        if len(ex[key]) < 3:
            ex[key].append((js.with_suffix(".png"), (x0, y0, x1, y1), d["il"]))
keys = sorted(ex)
CW, CH = 240, 90
sheet = Image.new("RGB", (CW * 4, CH * ((len(keys) + 3) // 4)), "white")
dr = ImageDraw.Draw(sheet)
cache = {}
for i, k in enumerate(keys):
    gx, gy = (i % 4) * CW, (i // 4) * CH
    dr.rectangle([gx, gy, gx + CW - 1, gy + CH - 1], outline=(200, 200, 200))
    dr.text((gx + 3, gy + 2), k, fill=(200, 0, 0))
    for j, (png, (x0, y0, x1, y1), il) in enumerate(ex[k]):
        if png not in cache:
            im = Image.open(png)
            bg = Image.new("RGB", im.size, "white")
            bg.paste(im, mask=im.split()[-1] if im.mode == "RGBA" else None)
            cache[png] = bg
        im = cache[png]
        pad = il
        c = im.crop((int(x0 - pad), int(y0 - pad), int(x1 + pad), int(y1 + pad)))
        c.thumbnail((75, 70))
        sheet.paste(c, (gx + 3 + j * 78, gy + 16))
sheet.save(out)
print(len(keys), "Formen")
