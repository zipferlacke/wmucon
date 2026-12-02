#!/usr/bin/env python3
"""Trainingsstücke für den Zeichen-Klassifikator.

Nimmt Stücke aus dem music21-Korpus (Bach, Mozart, Beethoven, Haydn, …), reichert sie zufällig mit
weiterer Notation an (Artikulation, Dynamik, Verzierungen, Fermaten, Atemzeichen, Schlüssel-
wechsel, Transposition in entlegene Tonarten → Doppelkreuze/-bes) und schreibt MusicXML.

  python3 gen_pieces.py ausgabeordner [anzahl] [seed]
"""
import random
import sys
import traceback
from pathlib import Path

from music21 import articulations as A
from music21 import clef as C
from music21 import corpus
from music21 import dynamics as D
from music21 import expressions as E

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
count = int(sys.argv[2]) if len(sys.argv) > 2 else 140
rnd = random.Random(int(sys.argv[3]) if len(sys.argv) > 3 else 7)

QUOTA = {
    "bach": 45, "beethoven": 14, "mozart": 12, "haydn": 8, "schumann_robert": 6, "schumann_clara": 4,
    "monteverdi": 10, "palestrina": 8, "chopin": 1, "joplin": 1, "schubert": 1, "handel": 1,
    "corelli": 1, "verdi": 1, "weber": 1, "beach": 1, "cpebach": 1, "airdsAirs": 3, "trecento": 4,
    "demos": 4, "leadSheet": 2, "liliuokalani": 1, "johnson_j_r": 1, "josquin": 3, "webern": 1,
}
paths = [p for p in corpus.getPaths() if p.suffix in (".mxl", ".xml", ".musicxml", ".krn", ".abc")]
by = {}
for p in paths:
    by.setdefault(str(p).split("/corpus/")[1].split("/")[0], []).append(p)
chosen = []
for k, n in QUOTA.items():
    lst = sorted(by.get(k, []))
    rnd.shuffle(lst)
    chosen += lst[:n]
chosen = chosen[:count]

DYN = ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff", "sf", "sfz", "fp", "rfz", "sfp"]
TRANS = ["A1", "-A1", "M2", "-M2", "m3", "-m3", "A4", "-d5", "P5", "-P4", "M6", "-m6"]


def enrich(s):
    if rnd.random() < 0.55:
        s = s.transpose(rnd.choice(TRANS))
    density = rnd.uniform(0.3, 1.5)
    for n in s.recurse().notes:
        r = rnd.random() / density
        if r < 0.05:
            n.articulations.append(A.Staccato())
        elif r < 0.08:
            n.articulations.append(A.Accent())
        elif r < 0.10:
            n.articulations.append(A.Tenuto())
        elif r < 0.115:
            n.articulations.append(A.StrongAccent())
        elif r < 0.125:
            n.articulations.append(A.Staccatissimo())
        elif r < 0.135:
            n.expressions.append(E.Fermata())
        elif r < 0.145:
            n.expressions.append(E.Trill())
        elif r < 0.152:
            n.expressions.append(E.Mordent())
        elif r < 0.159:
            n.expressions.append(E.InvertedMordent())
        elif r < 0.166:
            n.expressions.append(E.Turn())
        elif r < 0.171:
            n.articulations.append(A.BreathMark())
    for part in s.parts:
        for i, m in enumerate(part.getElementsByClass("Measure")):
            if rnd.random() < 0.12 * density:
                m.insert(rnd.choice([0, m.duration.quarterLength / 2]), D.Dynamic(rnd.choice(DYN)))
            if i > 2 and rnd.random() < 0.015:
                m.insert(0, rnd.choice([C.AltoClef(), C.TenorClef(), C.BassClef(), C.TrebleClef(), C.Treble8vbClef()]))
    return s


ok = 0
for i, p in enumerate(chosen):
    name = f"{i:03d}_{p.parent.name}_{p.stem}"[:60]
    try:
        s = corpus.parse(p)
        if hasattr(s, "scores"):  # Opus
            s = s.scores[0]
        # nicht zu lang (Rendern dauert sonst)
        if len(s.parts) and len(s.parts[0].getElementsByClass("Measure")) > 120:
            s = s.measures(1, 120)
        s = enrich(s)
        s.write("musicxml", fp=str(out / f"{name}.musicxml"))
        ok += 1
        print("ok", name, flush=True)
    except Exception as e:  # noqa: BLE001
        print("FEHLER", name, e, flush=True)
        traceback.print_exc(limit=1)
print(f"{ok} Stücke geschrieben")
