#!/usr/bin/env python3
"""Erkennung an echten Scans mit MusicXML-Lösung messen (OLiMPiC, polish-scores …).

  cargo build --release -p omr-engine --example noten
  python3 echte_scans.py liste.txt [ausgabe.jsonl]

`liste.txt`: je Zeile ein Bild; die Lösung liegt daneben (gleicher Name, .musicxml). Takte werden
über die beste Zuordnung verglichen, je Takt zählen die Noten (System-Zeile, Tonhöhe[, Dauer[,
Zeitpunkt]]). Ausgegeben wird F1 (Treffer gegen Soll und Gefundenes).
"""
import json
import os
import re
import subprocess
import sys
import xml.etree.ElementTree as ET
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BIN = os.environ.get("NOTEN", str(ROOT / "target/release/examples/noten"))
STEP = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11, "H": 11}
TYPES = {"breve": 8, "whole": 4, "half": 2, "quarter": 1, "eighth": .5, "16th": .25, "sixteenth": .25, "32nd": .125, "64th": .0625}


def pitch(n):
    m = re.match(r"([A-H])([♯♭𝄪𝄫♮x#b]*)(-?\d+)", n)
    alt = sum({"♯": 1, "#": 1, "♭": -1, "b": -1, "𝄪": 2, "x": 2, "𝄫": -2}.get(c, 0) for c in m[2])
    return int(m[3]) * 12 + STEP[m[1]] + alt


def truth(xml):
    """Takte als Listen (Zeile, Tonhöhe, Dauer, Zeitpunkt)."""
    root = ET.parse(xml).getroot()
    parts = root.findall("part")
    out, base = [], 0
    for part in parts:
        div, nst = 1.0, 1
        for mi, m in enumerate(part.findall("measure")):
            if len(out) <= mi:
                out.append([])
            t = last = 0.0
            for e in m:
                if e.tag == "attributes":
                    div = float(e.findtext("divisions") or div)
                    nst = max(nst, int(e.findtext("staves") or 1))
                elif e.tag == "backup":
                    t -= float(e.findtext("duration")) / div
                elif e.tag == "forward":
                    t += float(e.findtext("duration")) / div
                elif e.tag == "note":
                    if e.find("grace") is not None or e.find("cue") is not None:
                        continue
                    d = float(e.findtext("duration") or 0) / div
                    chord = e.find("chord") is not None
                    on = last if chord else t
                    if not chord:
                        last, t = t, t + d
                    p = e.find("pitch")
                    if p is None or e.get("print-object") == "no":
                        continue
                    v = TYPES.get(e.findtext("type") or "", d) * (2 - .5 ** len(e.findall("dot")))
                    midi = int(p.findtext("octave")) * 12 + STEP[p.findtext("step")] + int(float(p.findtext("alter") or 0))
                    out[mi].append((base + int(e.findtext("staff") or 1) - 1, midi, v, round(on, 2)))
        base += nst
    return out, base


def found(r):
    notes = [n for n in (r["notes"] or []) if not n["rest"] and not n.get("grace")]
    sysof = {m["index"]: m["systemId"] for m in r["measures"] or []}
    staves = defaultdict(set)
    for n in r["notes"] or []:
        staves[sysof.get(n["measure"], 0)].add(n["staff"])
    # Zeilen je System aus den Schlüsseln: eine leere Zeile (nur Pausen oder nichts gelesen) zählt mit
    first, sizes = 0, [len(k[0]) for k in r.get("keys") or []]
    ids = sorted(set(sysof.values()))
    if len(sizes) == len(ids):
        for s, n in zip(ids, sizes):
            staves[s] = set(range(first, first + n))
            first += n
    rank = {(s, k): i for s, ks in staves.items() for i, k in enumerate(range(min(ks), max(ks) + 1))}
    nm = max(sysof, default=-1) + 1
    out = [[] for _ in range(nm)]
    for n in notes:
        v = TYPES.get(n["base"], n["dur"]) * (2 - .5 ** n["dots"])
        for name in n["names"]:
            out[n["measure"]].append((rank[(sysof.get(n["measure"], 0), n["staff"])], pitch(name), v, round(n["onset"], 2)))
    return out, max((len(k) for k in staves.values()), default=0)


def align(T, F, f):
    """Beste Zuordnung der Takte: Summe gemeinsamer Noten (dynamische Programmierung)."""
    a, b = [Counter(map(f, m)) for m in T], [Counter(map(f, m)) for m in F]
    dp = [[0] * (len(b) + 1) for _ in range(len(a) + 1)]
    for i, x in enumerate(a):
        for j, y in enumerate(b):
            dp[i + 1][j + 1] = max(dp[i][j] + sum((x & y).values()), dp[i][j + 1], dp[i + 1][j])
    return dp[-1][-1]


KINDS = {"Tonhöhe": lambda n: n[:2], "+Dauer": lambda n: n[:3], "+Zeitpunkt": lambda n: n[:4]}


def score(r):
    T, np_ = truth(re.sub(r"\.\w+$", ".musicxml", r["img"]))
    F, nf = found(r)
    nt = sum(map(len, T))
    best = None
    for off in range(0, max(1, nf - np_ + 1)):  # angeschnittene fremde Zeilen im Ausschnitt überspringen
        G = [[(n[0] - off, *n[1:]) for n in m if 0 <= n[0] - off < np_] for m in F]
        hits = [align(T, G, f) for f in KINDS.values()]
        if best is None or hits[1] > best[0][1]:
            best = (hits, sum(map(len, G)))
    return {"img": r["img"], "soll": nt, "ist": best[1], "treffer": best[0], "sek": r["sek"], "takte": (len(T), len(F))}


def main():
    imgs = [l.strip() for l in open(sys.argv[1]) if l.strip()]
    nj = int(os.environ.get("JOBS", "2"))

    def run(chunk):
        p = subprocess.run([BIN, *chunk], capture_output=True, text=True)
        return [json.loads(l) for l in p.stdout.splitlines()]

    chunks = [imgs[i : i + 5] for i in range(0, len(imgs), 5)]
    with ThreadPoolExecutor(nj) as ex:
        raw = [r for rs in ex.map(run, chunks) for r in rs]
    if len(sys.argv) > 2:
        Path(sys.argv[2]).write_text("".join(json.dumps(r) + "\n" for r in raw))
    rows = [score(r) for r in raw]
    s, i = sum(r["soll"] for r in rows), sum(r["ist"] for r in rows)
    res = {k: 200 * sum(r["treffer"][j] for r in rows) / max(s + i, 1) for j, k in enumerate(KINDS)}
    if os.environ.get("EINZELN"):
        for r in sorted(rows, key=lambda r: r["treffer"][1] * 2 / max(r["soll"] + r["ist"], 1)):
            print(f"{200 * r['treffer'][1] / max(r['soll'] + r['ist'], 1):5.1f} % (Tonhöhe {200 * r['treffer'][0] / max(r['soll'] + r['ist'], 1):5.1f}) soll {r['soll']:4d} ist {r['ist']:4d} Takte {r['takte']} {r['img'][-34:]}")
    print(f"{len(rows)}/{len(imgs)} Bilder, soll {s} ist {i} | F1 " + " | ".join(f"{k} {v:.1f} %" for k, v in res.items()) + f" | {sum(r['sek'] for r in rows) / len(rows):.1f} s/Bild")


if __name__ == "__main__":
    main()
