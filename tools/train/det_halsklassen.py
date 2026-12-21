#!/usr/bin/env python3
"""Hälse mit Balken-/Fähnchenzahl: macht aus einem Datenordner von det_data.py einen neuen, in dem
jeder Hals nach der Zahl seiner Balken bzw. Fähnchen eingeteilt ist (`stem` = keine,
`stem_b1` … `stem_b3`). Die Bilder werden nicht kopiert, nur verlinkt; die Lösungen kommen aus den
vorhandenen Kästen (Balken, die den Hals kreuzen; Fähnchen am Halsende).

  python3 det_halsklassen.py daten/stuecke daten_v2/stuecke

Danach mit train_det.py trainieren; ein älteres det.pt mit weniger Klassen dient als Start
(die neuen Klassen beginnen wie „stem“), z. B. DET_LR=8e-4 python3 train_det.py … 8 det.pt
"""
import json
import os
import sys

src, dst = sys.argv[1], sys.argv[2]
cls = json.load(open(os.path.join(src, "classes.json")))
if "stem_b1" in cls:
    sys.exit(f"{src} hat die Halsklassen schon")
new = cls + ["stem_b1", "stem_b2", "stem_b3"]
ci = {c: i for i, c in enumerate(cls)}
os.makedirs(dst, exist_ok=True)
link = os.path.join(dst, "streifen")
if not os.path.exists(link):
    os.symlink(os.path.abspath(os.path.join(src, "streifen")), link)
json.dump(new, open(os.path.join(dst, "classes.json"), "w"))
counts = [0, 0, 0, 0]
with open(os.path.join(dst, "labels.jsonl"), "w") as f:
    for line in open(os.path.join(src, "labels.jsonl")):
        r = json.loads(line)
        beams = [b for b in r["boxes"] if b[0] == ci["beam"]]
        flags = [b for b in r["boxes"] if cls[b[0]].startswith("flag")]
        out = []
        for b in r["boxes"]:
            if b[0] == ci["stem"]:
                sx = (b[1] + b[3]) / 2
                nb = sum(1 for be in beams if be[1] - 1.5 <= sx <= be[3] + 1.5 and be[2] < b[4] + 1 and be[4] > b[2] - 1)
                fl = [x for x in flags if x[1] - 3 <= sx <= x[1] + 6 and x[2] < b[4] + 2 and x[4] > b[2] - 2]
                nf = {"flag8": 1, "flag16": 2, "flag32": 3}[cls[fl[0][0]]] if fl else 0
                n = min(3, max(nb, nf))
                counts[n] += 1
                if n:
                    b = [len(cls) + n - 1] + b[1:]
            out.append(b)
        r["boxes"] = out
        f.write(json.dumps(r) + "\n")
print(f"{dst}: Hälse ohne/1/2/3 Balken: {counts}")
