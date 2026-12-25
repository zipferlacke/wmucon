#!/usr/bin/env python3
"""MusicXML → Seitenbilder (PNG) + Symbol-Boxen aus MuseScores SVG-Export.

  python3 render.py xml_ordner ausgabe_ordner [stil.mss]

Für jede Seite: <name>-<n>.png und <name>-<n>.json mit
  {"il": Linienabstand_px, "items": [[klasse, glyph_schlüssel, x0, y0, x1, y1], …]}
Der Glyph-Schlüssel (Klasse + Hash der Pfadform) unterscheidet z. B. ♯ von ♭; welche Form was ist,
steht in labels.json (einmalig per Kontaktbogen zugeordnet, siehe sheet.py).
"""
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
from pathlib import Path

from svgelements import SVG, Path as SPath, Polyline, Shape

src, dst = Path(sys.argv[1]), Path(sys.argv[2])
style = ["-S", sys.argv[3]] if len(sys.argv) > 3 else []  # MuseScore-Stildatei (Seitenformat, Abstände)
dst.mkdir(parents=True, exist_ok=True)
DPI = 180
SVG_DPI = 360  # MuseScore 3: SVG-Einheiten



def find_mscore():
    """MuseScore suchen: OMR_MSCORE, dann übliche Namen/Orte (Linux, macOS, Flatpak, Asahi)."""
    env = os.environ.get("OMR_MSCORE")
    if env:
        return env.split()
    for name in ("mscore3", "musescore3", "mscore", "MuseScore3", "mscore4portable", "musescore"):
        p = shutil.which(name)
        if p:
            return [p]
    for app in ("/Applications/MuseScore 3.app/Contents/MacOS/mscore", "/Applications/MuseScore 4.app/Contents/MacOS/mscore"):
        if Path(app).exists():
            return [app]
    # Flatpak (auch unter Asahi Linux auf Apple Silicon verfügbar)
    if shutil.which("flatpak"):
        for fid in ("org.musescore.MuseScore", "org.musescore.MuseScore3"):
            if subprocess.run(["flatpak", "info", fid], capture_output=True).returncode == 0:
                return ["flatpak", "run", "--filesystem=host", fid]
    sys.exit("MuseScore nicht gefunden – Pfad mit OMR_MSCORE=/pfad/zu/mscore angeben")


MSCORE = find_mscore()
RUN_ENV = dict(os.environ)
if platform.system() == "Linux":
    RUN_ENV["QT_QPA_PLATFORM"] = "offscreen"  # ohne Bildschirm rendern
files = sorted(src.glob("*.musicxml"))
todo = [f for f in files if not (dst / f"{f.stem}-1.json").exists()]
# Stil (z. B. andere Notenschrift): beim MusicXML-Import ignoriert MuseScore „-S“, also erst nach
# .mscx wandeln und den Stil dort eintragen
style_xml = ""
if style:
    m = re.search(r"<Style>(.*)</Style>", Path(style[1]).read_text(), re.S)
    style_xml = m.group(1).strip() if m else ""


def with_style(batch):
    if not style_xml:
        return [(f, f) for f in batch]
    tmp = dst / "mscx"
    tmp.mkdir(exist_ok=True)
    jf = dst / "job.json"
    jf.write_text(json.dumps([{"in": str(f), "out": str(tmp / f"{f.stem}.mscx")} for f in batch]))
    subprocess.run([*MSCORE, "-j", str(jf)], env=RUN_ENV, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=1800)
    out = []
    for f in batch:
        m = tmp / f"{f.stem}.mscx"
        if not m.exists():
            continue
        t = m.read_text()
        # eigene Einträge vorn, damit sie gelten (spätere gleichnamige werden entfernt)
        for tag in re.findall(r"<(\w+)>", style_xml):
            t = re.sub(rf"\s*<{tag}>.*?</{tag}>", "", t)
        m.write_text(t.replace("<Style>", "<Style>\n      " + style_xml, 1))
        out.append((m, f))
    return out


# MuseScore im Stapel (ein Start für viele Dateien)
for chunk in range(0, len(todo), 10):
    job = []
    for m, f in with_style(todo[chunk : chunk + 10]):
        job.append({"in": str(m), "out": [str(dst / f"{f.stem}.svg"), str(dst / f"{f.stem}.png")]})
    jf = dst / "job.json"
    jf.write_text(json.dumps(job))
    subprocess.run([*MSCORE, "-r", str(DPI), "-j", str(jf)], env=RUN_ENV,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=1800)
    print("gerendert", chunk + len(job), "/", len(todo), flush=True)

scale = DPI / SVG_DPI


def shape_hash(d):
    """Form-Schlüssel unabhängig von der Lage: Koordinaten relativ zum ersten Punkt, gerundet."""
    nums = [float(v) for v in re.findall(r"-?\d+(?:\.\d+)?(?:e-?\d+)?", d)]
    if len(nums) < 2:
        return hashlib.md5(d.encode()).hexdigest()[:10]
    x0, y0 = nums[0], nums[1]
    rel = [round(v - (x0 if i % 2 == 0 else y0)) for i, v in enumerate(nums)]
    cmds = "".join(re.findall(r"[A-Za-z]", d))
    return hashlib.md5((cmds + str(rel)).encode()).hexdigest()[:10]
for svgf in sorted(dst.glob("*-*.svg")):
    out = svgf.with_suffix(".json")
    if out.exists():
        continue
    text = svgf.read_text()
    items = []
    lines = []
    # Elemente zeilenweise lesen (MuseScore schreibt ein Element pro Zeile)
    for line in text.splitlines():
        m = re.search(r'class="([A-Za-z]+)"', line)
        if not m:
            continue
        cls = m.group(1)
        try:
            el = SVG.parse(__import__("io").StringIO(
                '<svg xmlns="http://www.w3.org/2000/svg">' + line + "</svg>"), reify=True)
            shapes = [e for e in el.elements() if isinstance(e, Shape)]
            if not shapes:
                continue
            bb = shapes[0].bbox(transformed=True)
        except Exception:  # noqa: BLE001
            continue
        if bb is None:
            continue
        x0, y0, x1, y1 = (v * scale for v in bb)
        if cls == "StaffLines":
            lines.append((y0 + y1) / 2)
            continue
        d = re.search(r' d="([^"]*)"', line)
        if cls == "Dynamic" and d:
            # Textpfade: Koordinaten schwanken, die Befehlsfolge ist je Zeichenkette eindeutig
            key = "Dynamic:" + hashlib.md5("".join(re.findall(r"[A-Za-z]", d.group(1))).encode()).hexdigest()[:8]
        else:
            key = cls + ":" + (shape_hash(d.group(1)) if d else "line")
        items.append([cls, key, round(x0, 1), round(y0, 1), round(x1, 1), round(y1, 1)])
    lines.sort()
    gaps = [b - a for a, b in zip(lines, lines[1:]) if 0 < b - a < 40]
    il = sorted(gaps)[len(gaps) // 2] if gaps else 12.4
    out.write_text(json.dumps({"il": il, "lines": lines, "items": items}))
print("fertig")
