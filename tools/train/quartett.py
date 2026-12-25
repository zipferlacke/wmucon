#!/usr/bin/env python3
"""Ganze Partiturseiten (OSSQ-OMR: IMSLP-Scans von Streichquartetten) mit der Lösung verbinden.

  STREIFEN=st noten seiten/*.png > q.jsonl
  python3 quartett.py q.jsonl ossq-omr/scores systeme_ordner > systeme.jsonl

Die MusicXML-Dateien des Datensatzes (https://github.com/MALerLab/ossq-omr, CC0) haben dieselben
Zeilenumbrüche wie der Scan. Je gelesenem System wird das passende System der Lösung über die
gemeinsamen Töne gesucht, als kleine MusicXML abgelegt und mit den gelesenen Takten und Streifen als
eigener Eintrag ausgegeben – so wie ein Bild aus OLiMPiC. Weiter mit echte_streifen.py/echte_scans.py.
Seitenbilder heißen <Nummer>_<Seite>.png.
"""
import copy
import json
import sys
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path

from echte_scans import found, truth

src, scores, out = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
out.mkdir(parents=True, exist_ok=True)
pages = {}
for line in open(src):
    r = json.loads(line)
    if r.get("notes"):
        pages.setdefault(Path(r["img"]).name.split("_")[0], []).append(r)
files = {p.stem[2:]: p for p in scores.glob("*/*/sq*.musicxml") if "_cleaned" not in p.stem}
stat = Counter()
for sq, rs in pages.items():
    if sq not in files:
        continue
    root = ET.parse(files[sq]).getroot()
    parts = root.findall("part")
    T, _ = truth(files[sq])
    M = [p.findall("measure") for p in parts]
    br = [i for i, m in enumerate(M[0]) if i == 0 or any(q.get("new-system") == "yes" or q.get("new-page") == "yes" for q in m.findall("print"))] + [len(M[0])]
    wins = [(a, b, sum((Counter(n[:2] for n in t) for t in T[a:b]), Counter())) for a, b in zip(br, br[1:])]
    # Angaben, die am Anfang jedes Ausschnitts gelten
    state = []
    for ms in M:
        cur, st = {}, []
        for m in ms:
            st.append(dict(cur))
            first = True
            for e in m:
                if e.tag == "attributes":
                    for a in e:
                        cur[a.tag + (a.get("number") or "")] = a
                    if first:
                        st[-1] = dict(cur)
                elif e.tag == "note":
                    first = False
        state.append(st)
    for r in rs:
        F, _ = found(r)
        for sid in sorted({m["systemId"] for m in r["measures"]}):
            ms = [m for m in r["measures"] if m["systemId"] == sid]
            stat["systeme"] += 1
            have = sum((Counter(n[:2] for n in F[m["index"]]) for m in ms), Counter())
            if not wins or sum(have.values()) < 8:
                continue
            sim, a, b = max((2 * sum((have & w).values()) / max(1, sum(have.values()) + sum(w.values())), a, b) for a, b, w in wins)
            ks = [n["staff"] for n in r["notes"] if n["measure"] in {m["index"] for m in ms}]
            ks = list(range(min(ks), max(ks) + 1))
            if sim < 0.45 or len(ks) != len(parts):
                stat["unklar"] += 1
                continue
            stat["zugeordnet"] += 1
            name = out / f"{Path(r['img']).stem}_s{sid}"
            new = ET.Element("score-partwise")
            for p, part in enumerate(parts):
                q = ET.SubElement(new, "part", id=part.get("id"))
                for i in range(a, b):
                    m = copy.copy(M[p][i])
                    if i == a:
                        m = copy.deepcopy(m)
                        for e in m.findall("attributes")[:1]:
                            m.remove(e)
                        at = ET.Element("attributes")
                        for tag in ("divisions", "key", "time", "staves", "clef"):
                            at.extend(v for k, v in sorted(state[p][i].items()) if k.rstrip("0123456789") == tag)
                        m.insert(0, at)
                    q.append(m)
            ET.ElementTree(new).write(f"{name}.musicxml")
            idx = {m["index"]: j for j, m in enumerate(ms)}
            print(json.dumps({"img": f"{name}.png", "sek": r.get("sek", 0), "sim": round(sim, 3), "measures": [{**m, "index": idx[m["index"]]} for m in ms],
                              "notes": [{**n, "measure": idx[n["measure"]]} for n in r["notes"] if n["measure"] in idx], "keys": r["keys"],
                              "streifen": [r["streifen"][k] for k in ks] if r.get("streifen") else None}))
print(dict(stat), file=sys.stderr)
