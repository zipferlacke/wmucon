#!/usr/bin/env python3
"""Trainingsstreifen aus echten Scans mit MusicXML-Lösung (halb automatisch beschriftet).

  STREIFEN=st noten bild… > st.jsonl        # Notenzeilen-Streifen und gelesene Takte
  python3 echte_streifen.py st.jsonl st ziel_ordner modell.pt[,modell2.pt]

Das vorhandene Modell schlägt Zeichen vor (auch unsichere), die Lösung entscheidet: Köpfe, Pausen,
Vorzeichen, Punkte, Fähnchen und Balkenzahlen werden taktweise den Noten der Lösung zugeordnet,
Falsches fliegt raus, Verpasstes kommt dazu. Takte, die nicht sicher zusammenpassen, bekommen kein
Gewicht (`skip`: x-Bereiche, die im Training nicht zählen). Nur Scans benutzen, deren Lizenz das
Training erlaubt (OLiMPiC: CC BY-SA), und nie Stücke aus der Prüfmenge.
"""
import json
import os
import re
import shutil
import sys
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path

import cv2
import numpy as np
import torch

from echte_scans import found, truth

ROOT = Path(__file__).resolve().parent
CLASSES = json.loads(Path(os.environ["DET_KLASSEN"]).read_text())["classes"] if os.environ.get("DET_KLASSEN") else json.loads((ROOT / "../../crates/omr-engine/models/det.json").read_text())["classes"]
ID = {c: i for i, c in enumerate(CLASSES)}
HEADS = ("head_filled", "head_half", "head_whole", "head_breve")
RESTS = ("rest_whole", "rest_half", "rest_quarter", "rest_8", "rest_16", "rest_32")
ACC = {"sharp": "sharp", "flat": "flat", "natural": "natural", "double-sharp": "double_sharp", "flat-flat": "double_flat"}
REST = {"whole": "rest_whole", "half": "rest_half", "quarter": "rest_quarter", "eighth": "rest_8", "16th": "rest_16", "32nd": "rest_32"}
HEAD = {"whole": "head_whole", "half": "head_half", "breve": "head_breve"}
TAIL = {"eighth": 1, "16th": 2, "32nd": 3}
CLEF = {"G": 2 * 7 + 4 + 14, "F": 3 + 21, "C": 28}  # diatonische Nummer (Oktave·7 + Stufe) des Schlüsseltons
STAFF_H, MID = 128, 64.0


def net(paths):
    src = (ROOT / "train_det.py").read_text()
    ns = {"torch": torch, "nn": torch.nn, "F": torch.nn.functional}
    exec(src[src.index("def cbr(") : src.index("def focal(")], ns)
    ms = []
    for p in paths:
        ck = torch.load(p, map_location="cpu")
        sd = ck.get("model", ck)
        m = ns["Det"](sd["heat.1.weight"].shape[0], "m16.0.a.0.weight" in sd)
        m.load_state_dict(sd)
        ms.append(m.eval())
    return ms


@torch.no_grad()
def candidates(ms, img, thr=0.06):
    """Vorschläge (klasse, p, x, y, b, h) in Streifenpixeln, Mittel mehrerer Modelle."""
    w = (img.shape[1] + 15) // 16 * 16
    x = np.full((STAFF_H, w), 255, np.uint8)
    x[:, : img.shape[1]] = img
    x = torch.from_numpy(x[None, None].astype(np.float32) / 255.0)
    outs = [m(x) for m in ms]
    heat = sum(torch.sigmoid(o[0]) for o in outs) / len(outs)
    size = sum(o[1] for o in outs) / len(outs)
    off = sum(torch.sigmoid(o[2]) for o in outs) / len(outs)
    hm = torch.nn.functional.max_pool2d(heat, 3, 1, 1)
    res = []
    for k, iy, ix in ((heat == hm) & (heat > thr))[0].nonzero().tolist():
        res.append([CLASSES[k], heat[0, k, iy, ix].item(), (ix + off[0, 0, iy, ix].item()) * 4, (iy + off[0, 1, iy, ix].item()) * 4,
                    max(size[0, 0, iy, ix].item(), 0.1) * 8, max(size[0, 1, iy, ix].item(), 0.1) * 8])
    return res


def columns(xml):
    """Je Takt und Zeile: Spalten [Zeitpunkt, Noten/Pausen] mit Höhe im System, wie gedruckt."""
    out, base = [], 0
    for part in ET.parse(xml).getroot().findall("part"):
        nst, div, clef, shift = 1, 1.0, {}, {}
        for mi, m in enumerate(part.findall("measure")):
            while len(out) <= mi:
                out.append({})
            t = last = 0.0
            for e in m:
                if e.tag == "attributes":
                    div = float(e.findtext("divisions") or div)
                    nst = max(nst, int(e.findtext("staves") or 1))
                    for c in e.findall("clef"):
                        sign, line = c.findtext("sign"), int(c.findtext("line") or 2)
                        ref = {"G": 4 * 7 + 4, "F": 3 * 7 + 3, "C": 4 * 7}.get(sign, 32) + 7 * int(c.findtext("clef-octave-change") or 0)
                        clef.setdefault(int(c.get("number") or 1), []).append((mi, t, ref - 2 * (line - 3)))  # Ton der Mittellinie
                elif e.tag == "direction" and e.find("direction-type/octave-shift") is not None:
                    o = e.find("direction-type/octave-shift")
                    st = int(e.findtext("staff") or 1)
                    n = 14 if o.get("size") == "15" else 7
                    # „8va“ (type=down): gedruckt eine Oktave tiefer als klingend
                    shift.setdefault(st, []).append(((mi, t), {"down": -n, "up": n}.get(o.get("type"), 0)))
                elif e.tag == "backup":
                    t -= float(e.findtext("duration")) / div
                elif e.tag == "forward":
                    t += float(e.findtext("duration")) / div
                elif e.tag == "note":
                    grace = e.find("grace") is not None or e.find("cue") is not None
                    d = 0.0 if e.find("grace") is not None else float(e.findtext("duration") or 0) / div
                    chord = e.find("chord") is not None
                    on = last if chord else t
                    if not chord:
                        last, t = t, t + d
                    if e.get("print-object") == "no":
                        continue
                    st = int(e.findtext("staff") or 1)
                    p, ty = e.find("pitch"), e.findtext("type") or ""
                    n = {"on": round(on - (0.01 if grace else 0), 3), "type": ty, "dots": len(e.findall("dot")), "grace": grace,
                         "acc": ACC.get(e.findtext("accidental") or ""), "beam": e.find("beam") is not None, "stem": e.findtext("stem")}
                    if p is None:
                        if e.find("rest") is None:
                            continue
                        n["rest"] = REST.get(ty, "rest_whole")
                        if e.find("rest").get("measure") == "yes":
                            n["rest"] = "rest_whole"
                    else:
                        dia = int(p.findtext("octave")) * 7 + "CDEFGAB".index(p.findtext("step"))
                        n["dia"] = dia
                    n["st"] = st
                    n["mt"] = (mi, on)
                    out[mi].setdefault(base + st - 1, []).append(n)
            for st in range(1, nst + 1):
                out[mi].setdefault(base + st - 1, [])
        for mi, mm in enumerate(out):
            for k, ns in mm.items():
                if base <= k < base + nst:
                    cl = sorted(clef.get(k - base + 1, [(0, 0, 34)]), key=lambda c: c[:2])
                    sh = sorted(shift.get(k - base + 1, []), key=lambda c: (c[0], c[1] != 0))
                    for n in ns:
                        if "dia" in n and "pos" not in n:
                            n["dia"] += ([c[1] for c in sh if c[0] <= n["mt"]] or [0])[-1]
                            n["pos"] = n["dia"] - ([c[2] for c in cl if c[:2] <= n["mt"]] or [cl[0][2]])[-1]
        base += nst
    return out


def pairs(T, F):
    """Taktzuordnung (dynamische Programmierung), nur Paare mit genug gemeinsamen Noten."""
    a, b = [Counter(n[:2] for n in m) for m in T], [Counter(n[:2] for n in m) for m in F]
    s = [[2 * sum((x & y).values()) - 0.3 * abs(sum(x.values()) - sum(y.values())) + 0.2 for y in b] for x in a]
    dp = np.zeros((len(a) + 1, len(b) + 1))
    for i in range(len(a)):
        for j in range(len(b)):
            dp[i + 1, j + 1] = max(dp[i, j] + s[i][j], dp[i, j + 1], dp[i + 1, j])
    i, j, res = len(a), len(b), []
    while i and j:
        if dp[i, j] == dp[i - 1, j - 1] + s[i - 1][j - 1]:
            res.append((i - 1, j - 1))
            i, j = i - 1, j - 1
        elif dp[i, j] == dp[i - 1, j]:
            i -= 1
        else:
            j -= 1
    return res


def match(cols, cl):
    """Spalten der Lösung ↔ Kopf-/Pausengruppen im Bild; je Spalte Liste (Note, Vorschlag|None)."""
    def fit(col, g):
        used, r, val = set(), [], 0.0
        for n in sorted(col, key=lambda n: "rest" in n):
            best = None
            for i, c in enumerate(g):
                if i in used:
                    continue
                if "rest" in n:
                    q = (1.0 if c[0] == n["rest"] else 0.4) if c[0] in RESTS else -1
                else:
                    q = 1 - abs(c[3] - (MID - 4 * n["pos"])) / 3.2 if c[0] in HEADS else -1
                if q > 0 and (best is None or q + c[1] > best[0]):
                    best = (q + c[1], i)
            if best:
                used.add(best[1])
                r.append((n, g[best[1]]))
                val += 0.5 + best[0]
            else:
                r.append((n, None))
                val -= 0.8
        return val, r
    n, k = len(cols), len(cl)
    dp = np.full((n + 1, k + 1), -1e9)
    dp[0] = 0
    bt = {}
    skip = [sum(max(0.0, c[1] - 0.25) for c in g) for g in cl]
    for j in range(k):
        dp[0, j + 1] = dp[0, j] - skip[j]
    for i in range(n):
        dp[i + 1, 0] = dp[i, 0] - 0.8 * len(cols[i])
        bt[i + 1, 0] = ("i", None)
        for j in range(k):
            v, r = fit(cols[i], cl[j])
            opts = [(dp[i, j] + v, "m", r), (dp[i + 1, j] - skip[j], "j", None), (dp[i, j + 1] - 0.8 * len(cols[i]), "i", None)]
            o = max(opts, key=lambda o: o[0])
            dp[i + 1, j + 1], bt[i + 1, j + 1] = o[0], o[1:]
    i, j, res = n, k, {}
    while i > 0:
        kind, r = bt[i, j]
        if kind == "m":
            res[i - 1] = (j - 1, r)
            i, j = i - 1, j - 1
        elif kind == "i":
            i -= 1
        else:
            j -= 1
    return res


def label(cands, meas, x0, x1, stat):
    """Zeichen eines Takts x0..x1 nach der Lösung `meas`; None, wenn es nicht sicher passt."""
    inside = [c for c in cands if x0 <= c[2] < x1]
    hr = sorted((c for c in inside if c[0] in HEADS or c[0] in RESTS), key=lambda c: -c[1])
    keep = []
    for c in hr:  # gleiche Stelle nur einmal (Klasse entscheidet die Lösung)
        if not any(abs(c[2] - d[2]) < 5 and abs(c[3] - d[3]) < 2.6 for d in keep if (d[0] in HEADS) == (c[0] in HEADS)):
            keep.append(c)
    keep.sort(key=lambda c: c[2])
    groups = []
    for c in keep:
        # Sekunde im Akkord: der zweite Kopf sitzt auf der anderen Seite des Halses, also eine Kopfbreite daneben
        near = groups and c[0] in HEADS and c[2] - groups[-1][0][2] < 14.5 and any(g[0] in HEADS and 2.0 < abs(g[3] - c[3]) < 6.5 and c[2] - g[2] > 7 for g in groups[-1])
        if groups and c[2] - groups[-1][0][2] < 9 or near:
            groups[-1].append(c)
        else:
            groups.append([c])
    byon = {}
    for n in meas:
        byon.setdefault(n["on"], []).append(n)
    cols = [byon[o] for o in sorted(byon)]
    if not cols:
        return None
    # doppelte Noten zweier Stimmen auf derselben Höhe: ein Kopf
    for c in cols:
        seen = {}
        for n in list(c):
            key = n.get("pos", "r" + n.get("rest", ""))
            if key in seen and "rest" not in n and n["type"] in ("half", "whole") == (seen[key]["type"] in ("half", "whole")):
                c.remove(n)
            seen[key] = n
    m = match(cols, groups)
    got = [(n, c) for _, r in m.values() for n, c in r if c]
    total = sum(map(len, cols))
    stat["noten"] += total
    # Vorschlagsnoten übersieht das Modell oft: sie zählen hier nicht, ihre Stelle bleibt ohne Gewicht
    ng = sum(1 for c in cols for n in c if n["grace"])
    if sum(1 for n, _ in got if not n["grace"]) < max(0.75 * (total - ng), total - ng - 3):
        return None
    lost = [n for i, c in enumerate(cols) for n in c if not any(n is g for g, _ in got)]
    out, xs, holes = [], [], []
    for n in lost:
        if n["grace"]:
            stat["vorschlag fehlt"] += 1
            after = [c[2] for z, c in got if z["on"] > n["on"]]
            if not after:
                return None
            holes.append((min(after) - 34, min(after) - 5.5))
            continue
        # verpasster Kopf eines Akkords: Ort aus den Nachbarn der Spalte
        mates = [c for i, c0 in enumerate(cols) if any(n is z for z in c0) and i in m for z, c in m[i][1] if c and "pos" in z]
        if "pos" in n and mates and abs(n["pos"]) <= 14:
            x = float(np.median([c[2] for c in mates]))
            if any("pos" in z and abs(z["pos"] - n["pos"]) == 1 and c in mates for z, c in got):
                # Sekunde: sitzt links oder rechts vom Hals, die Stelle ist nicht sicher
                holes.append((x - 17, x + 17))
                stat["sekunde offen"] += 1
                continue
            y = MID - 4 * n["pos"] + float(np.median([c[3] - (MID - 4 * z["pos"]) for z, c in got if "pos" in z and c in mates]))
            got.append((n, ["head_filled", 0.0, x, y, 10.8, 8.4]))
            stat["ergänzt"] += 1
        else:
            return None
    others = [c for c in inside if c[0] not in HEADS and c[0] not in RESTS]
    taken = set()

    def take(cls, ok, thr=0.06, cost=lambda c: 0.0):
        q = [(c[1] - cost(c), i) for i, c in enumerate(others) if i not in taken and c[0] in cls and c[1] > thr and ok(c)]
        if not q:
            return None
        i = max(q)[1]
        taken.add(i)
        return others[i]

    for n, c in got:
        cls = n["rest"] if "rest" in n else HEAD.get(n["type"], "head_filled")
        stat["klasse geändert"] += c[0] != cls
        stat["köpfe/pausen"] += 1
        stat["unsicher"] += c[1] < 0.3
        stat["vorschlag"] += n["grace"]
        out.append([cls, *c[2:]])
        xs.append(c[2])
        if n.get("acc"):
            a = take(tuple(ACC.values()), lambda d: 4 < c[2] - d[2] < 40 and abs(d[3] - c[3]) < 4.5, cost=lambda d: abs(d[3] - c[3]) * 0.1 + (c[2] - d[2]) * 0.01)
            if a is None:
                stat["vorzeichen fehlt"] += 1
                return None
            stat["vorzeichen"] += 1
            stat["vorzeichen neu"] += a[1] < 0.3 or a[0] != n["acc"]
            out.append([n["acc"], *a[2:]])
    dots = {}
    for n, c in got:
        for i in range(n["dots"]):
            y = c[3] - (4 if "pos" in n and n["pos"] % 2 == 0 else 0)
            d = take(("dot", "staccato"), lambda d: 5 < d[2] - c[2] < 26 and abs(d[3] - y) < 7, cost=lambda d: abs(d[3] - y) * 0.05)
            if d is not None:
                stat["punkte"] += 1
                stat["punkte neu"] += d[1] < 0.3 or d[0] != "dot"
                out.append(["dot", *d[2:]])
            elif not any(abs(o[1] - c[2] - 13) < 13 and abs(o[2] - y) < 9 for o in out if o[0] == "dot"):
                stat["punkt fehlt"] += 1
                return None
    # Hälse: Balkenzahl und Fähnchen nach der Lösung des angeschlossenen Kopfs
    stems = sorted((c for c in others if c[0].startswith("stem")), key=lambda c: -c[1])
    done = []
    for s in stems:
        if any(abs(s[2] - d[2]) < 3 and abs(s[3] - d[3]) < (s[5] + d[5]) / 2 for d in done):
            continue
        touch = [(n, c) for n, c in got if "pos" in n and abs(abs(s[2] - c[2]) - 5) < 4 and s[3] - s[5] / 2 - 5 < c[3] < s[3] + s[5] / 2 + 5 and n["type"] not in ("whole", "breve")]
        total_p = sum(d[1] for d in stems if abs(s[2] - d[2]) < 3 and abs(s[3] - d[3]) < 8)
        if not touch or total_p < 0.2:
            if not touch and total_p > 0.5 and abs(s[3] - MID) > 36:  # Nachbarzeile
                done.append(s)
                out.append([s[0], *s[2:]])
            continue
        done.append(s)
        n = touch[0][0]
        b = TAIL.get(n["type"], 0)
        out.append([f"stem_b{b}" if n["beam"] and b else "stem", *s[2:]])
        stat["hälse"] += 1
        stat["hals geändert"] += out[-1][0] != s[0]
    for i, c in enumerate(others):
        if i in taken or c[0].startswith("stem"):
            continue
        if c[0].startswith("flag"):
            near = [n for n, h in got if "pos" in n and not n["beam"] and n["type"] in TAIL and -8 < c[2] - h[2] < 16]
            if near and c[1] > 0.15:
                cls = {1: "flag8", 2: "flag16", 3: "flag32"}[TAIL[near[0]["type"]]]
                if not any(o[0] == cls and abs(o[1] - c[2]) < 6 and abs(o[2] - c[3]) < 12 for o in out):
                    out.append([cls, *c[2:]])
            continue
        if c[0] == "dot" and c[1] < 0.75:
            stat["punkt weg"] += c[1] > 0.3
            continue
        if c[0] in ACC.values() and min(xs) - 6 < c[2]:  # Vorzeichen, das die Lösung nicht kennt
            stat["vorzeichen weg"] += c[1] > 0.3
            if c[1] > 0.6:
                return None
            continue
        if c[0] == "barline" and (min(abs(c[2] - x0), abs(c[2] - x1)) > 14 or c[5] < 29):  # meist Arpeggio
            continue
        if c[1] > 0.35:
            out.append([c[0], *c[2:]])
    for c in keep:
        if c[1] <= 0.3 or any(c is g for _, g in got):
            continue
        if abs(c[3] - MID) > 36 and not any(abs(c[2] - o[1]) < 5 and abs(c[3] - o[2]) < 3 for o in out):
            out.append([c[0], *c[2:]])  # gehört zur Nachbarzeile
        elif c[1] > 0.7:
            stat["sicherer Fund ohne Lösung"] += 1
            return None
        else:
            stat["köpfe/pausen weg"] += 1
    # Antworten je Kopf fürs Notenmodell (notes_crops.py): x, y, Kopf, Hals, Fähnchen/Balken, Punkte
    notes = [[round(c[2], 1), round(c[3], 1), HEADS.index(HEAD.get(n["type"], "head_filled")) + 1,
              {"up": 1, "down": 2}.get(n["stem"], 0) if n["type"] not in ("whole", "breve") else 0,
              min(TAIL.get(n["type"], 0), 3), min(n["dots"], 2)] for n, c in got if "pos" in n and not n["grace"] and (n["stem"] or n["type"] in ("whole", "breve"))]
    notes += [[round(o[1], 1), round(o[2], 1), 0, 0, 0, 0] for o in out if o[0].startswith(("rest", "flat", "sharp", "natural", "dot", "dyn", "flag"))]
    return out, notes, holes


def headers(xml):
    """Schlüssel und Tonart je Zeile am Anfang des Systems."""
    out = []
    for part in ET.parse(xml).getroot().findall("part"):
        m = part.find("measure")
        nst = max([int(a.findtext("staves") or 1) for a in m.findall("attributes")] or [1])
        clef, key = {}, 0
        a = m.find("attributes")
        if a is not None:
            key = int(a.findtext("key/fifths") or 0)
            for c in a.findall("clef"):
                clef.setdefault(int(c.get("number") or 1), c.findtext("sign"))
        out += [(clef.get(i + 1), key) for i in range(nst)]
    return out


def label_header(cands, x1, clef, key, stat):
    """Zeichen vor dem ersten Takt: Schlüssel und Tonart müssen zur Lösung passen, sonst None."""
    inside = [c for c in cands if c[2] < x1 and abs(c[3] - MID) < 40]
    want = {"G": "clef_g", "F": "clef_f", "C": "clef_c"}.get(clef)
    cl = [c for c in inside if c[0].startswith("clef_") and c[0] != "clef_8" and c[1] > 0.1]
    if not want or not cl:
        return None
    c = max(cl, key=lambda c: c[1] + (0.3 if c[0] == want else 0))
    if any(abs(o[2] - c[2]) > 12 and o[1] > 0.4 for o in cl):
        return None
    out = [[want, *c[2:]]]
    acc = sorted((a for a in inside if a[0] in ("sharp", "flat", "natural") and a[2] > c[2] + 6), key=lambda a: -a[1])
    keep = []
    for a in acc:
        if a[1] > 0.12 and not any(abs(a[2] - b[2]) < 3.5 for b in keep):
            keep.append(a)
    keep = keep[: abs(key)] if len(keep) >= abs(key) and all(a[1] < 0.4 for a in keep[abs(key) :]) else keep
    if len(keep) != abs(key):
        return None
    off = {"clef_g": 0, "clef_f": -2, "clef_c": -1}[want]
    order = [4, 7, 3, 6, 2, 5, 1] if key < 0 else [8, 5, 9, 6, 3, 7, 4]
    for a, st in zip(sorted(keep, key=lambda a: a[2]), order):
        y = a[3] + (0.22 * a[5] if key < 0 else 0)
        if abs(y - (MID + 16 - 4 * (st + off))) > 5:
            return None
        out.append(["flat" if key < 0 else "sharp", *a[2:]])
    out += [[a[0], *a[2:]] for a in inside if a[0].startswith("time_") and a[1] > 0.35 and a[2] > c[2] + 6]
    stat["kopf gut"] += 1
    return out


def main():
    torch.set_num_threads(1)
    src, st, ziel, models = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3]), net(sys.argv[4].split(","))
    (ziel / "streifen").mkdir(parents=True, exist_ok=True)
    (ziel / "classes.json").write_text(json.dumps(CLASSES))
    stat, rows = Counter(), 0
    with open(ziel / "labels.jsonl", "w") as f:
        for line in open(src):
            r = json.loads(line)
            xml = re.sub(r"\.\w+$", ".musicxml", r["img"])
            T, np_ = truth(xml)
            F, nf = found(r)
            if not r.get("streifen") or not np_:
                continue
            best = max(range(max(1, nf - np_ + 1)), key=lambda o: sum(sum((Counter(n[:2] for n in a) & Counter((n[0] - o, n[1]) for n in b)).values()) for a, b in [(sum(T, []), sum(F, []))]))
            pr = pairs(T, [[(n[0] - best, *n[1:]) for n in m] for m in F])
            text = Path(xml).read_text()
            oct_, tri_ = "octave-shift" in text, "<time-modification>" in text
            H = headers(xml)
            C, ms = columns(xml), {m["index"]: m for m in r["measures"]}
            for k in range(np_):
                if best + k >= len(r["streifen"]):
                    continue
                s = r["streifen"][best + k]
                img = cv2.imread(str(st / s["img"]), 0)
                if img is None:
                    continue
                cands = candidates(models, img)
                boxes, ok, notes, holes = [], [], [], []
                for i, j in pr:
                    if j not in ms or i >= len(C):
                        continue
                    x0, x1 = ((ms[j]["x"] - s["x0"]) / s["k"], (ms[j]["x"] + ms[j]["w"] - s["x0"]) / s["k"])
                    stat["takte"] += 1
                    lab = label(cands, C[i].get(k, []), x0 - 1, x1 - 1, stat)
                    if lab is None:
                        continue
                    stat["takte gut"] += 1
                    ok.append((x0, x1))
                    boxes += lab[0]
                    notes += lab[1]
                    holes += lab[2]
                if ms:
                    x0 = (min(m["x"] for m in ms.values()) - s["x0"]) / s["k"]
                    hd = label_header(cands, x0, *H[k], stat) if k < len(H) and pr and min(pr)[0] == 0 else None
                    stat["köpfe"] += 1
                    if hd:
                        ok.append((0.0, x0))
                        boxes += hd
                if not ok:
                    continue
                # Lücken ohne gesicherten Takt
                skip, at = [], 0.0
                for a, b in sorted(ok):
                    if a - at > 6:
                        skip.append([round(at, 1), round(a, 1)])
                    at = max(at, b)
                if img.shape[1] - at > 6:
                    skip.append([round(at, 1), img.shape[1]])
                skip += [[round(a, 1), round(b, 1)] for a, b in holes]
                shutil.copy(st / s["img"], ziel / "streifen" / s["img"])
                rows += 1
                b = [[ID[c], round(x - w / 2, 1), round(y - h / 2, 1), round(x + w / 2, 1), round(y + h / 2, 1)] for c, x, y, w, h in boxes]
                f.write(json.dumps({"img": s["img"], "group": 100, "unsicher": [ID[c] for c, there in (("ottava", oct_), ("tuplet", tri_)) if there and c in ID], "boxes": b, "skip": skip, "notes": notes}) + "\n")
    print(rows, "Streifen", dict(stat))


if __name__ == "__main__":
    main()
