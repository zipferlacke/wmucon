#!/usr/bin/env python3
"""Trainingsdaten für das Erkennungsmodell erzeugen – alles Fertige wird übersprungen.

  python3 det_data.py ordner --stuecke 300 [--varianten 3] [--seed 1]
  python3 det_data.py ordner --klavier 200 [--varianten 2]
  python3 det_data.py ordner --seiten gerenderte_seiten[,weitere] [--varianten 3]

--stuecke   gemischte Notation aus dem music21-Korpus (gen_pieces.py)
--klavier   Choräle als Klaviersatz mit abgewandelten Rhythmen (gen_piano.py)
--seiten    schon mit render.py gerenderte Seiten (PNG + JSON) verwenden

Schritte: Stücke erzeugen → mit MuseScore rendern → Notenzeilen-Streifen mit Rahmen
(det_strips.py). Liegen Stücke, gerenderte Seiten oder Streifen schon vor, werden sie
übernommen; nur Fehlendes wird erzeugt (auch nach einem Abbruch mitten im Schritt).
Ergebnis in ordner/: streifen/, labels.jsonl, classes.json – Eingabe für train_det.py.
"""
import argparse
import subprocess
import sys
from pathlib import Path

here = Path(__file__).resolve().parent
ap = argparse.ArgumentParser()
ap.add_argument("ordner")
src = ap.add_mutually_exclusive_group(required=True)
src.add_argument("--stuecke", type=int, metavar="ANZAHL")
src.add_argument("--klavier", type=int, metavar="ANZAHL")
src.add_argument("--seiten", metavar="ORDNER")
ap.add_argument("--varianten", type=int, default=3, help="Verschlechterungen je Seite")
ap.add_argument("--seed", type=int, default=1)
a = ap.parse_args()
out = Path(a.ordner)
out.mkdir(parents=True, exist_ok=True)


def run(*args):
    print("→", " ".join(str(x) for x in args), flush=True)
    subprocess.run([sys.executable, *[str(x) for x in args]], cwd=here, check=True)


if a.seiten:
    pages = a.seiten
else:
    xml = out / "xml"
    have = len(list(xml.glob("*.musicxml"))) if xml.exists() else 0
    want = a.stuecke or a.klavier
    if have < want:
        # gleicher Zufallsstart → dieselben Stücke; schon geschriebene werden einfach neu geschrieben
        run("gen_pieces.py" if a.stuecke else "gen_piano.py", xml.resolve(), want, 7 if a.stuecke else 11)
    else:
        print(f"Stücke: {have} vorhanden – übersprungen", flush=True)
    # render.py überspringt schon gerenderte Stücke selbst
    run("render.py", xml.resolve(), (out / "seiten").resolve())
    pages = str((out / "seiten").resolve())

# det_strips.py überspringt fertige Seiten selbst
run("det_strips.py", pages, here / "labels.json", out.resolve(), a.varianten, a.seed)
print("Daten fertig:", out, flush=True)
