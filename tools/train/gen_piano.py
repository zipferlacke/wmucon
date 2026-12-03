#!/usr/bin/env python3
"""Trainingsstücke für das Notenmodell: Choräle als Klaviersatz mit zwei Stimmen je System.

Wie in Gesangbüchern: Sopran + Alt im Violinschlüssel (Hälse nach oben bzw. unten), Tenor + Bass
im Bassschlüssel; manchmal als Akkord an einem Hals. Die Rhythmen werden zufällig abgewandelt
(Achtel, Sechzehntel, punktierte Werte, Halbe, ganze Noten), damit alle Notenwerte mit und ohne
Punkt, Fähnchen und Balken in beiden Halsrichtungen vorkommen. Dazu Instrumentalstimmen mit
schnelleren Figuren (wie „Instrumentum I/II“).

  python3 gen_piano.py ausgabeordner [anzahl] [seed]
"""
import random
import sys
import traceback
from pathlib import Path

from music21 import chord, clef, corpus, key, meter, note, stream

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
count = int(sys.argv[2]) if len(sys.argv) > 2 else 120
rnd = random.Random(int(sys.argv[3]) if len(sys.argv) > 3 else 11)

chorales = sorted(p for p in corpus.getComposer("bach") if "bwv" in p.name.lower())
rnd.shuffle(chorales)


def split(ql):
    """Notenwert zufällig aufteilen (Summe bleibt gleich)."""
    r = rnd.random()
    if ql == 1.0:
        if r < 0.22:
            return [0.5, 0.5]
        if r < 0.32:
            return [0.75, 0.25]
        if r < 0.38:
            return [0.25] * 4
        if r < 0.45:
            return [0.5, 0.25, 0.25]
        if r < 0.50:
            return [0.25, 0.25, 0.5]
    if ql == 2.0:
        if r < 0.15:
            return [1.5, 0.5]
        if r < 0.22:
            return [1.0, 0.5, 0.5]
    if ql == 0.5 and r < 0.2:
        return [0.25, 0.25]
    return [ql]


def merge(evts):
    """Zwei gleich lange Viertel/Halbe auf Schlag zu einer längeren Note zusammenfassen."""
    res, i, pos = [], 0, 0.0
    while i < len(evts):
        p, ql = evts[i]
        if i + 1 < len(evts) and ql in (1.0, 2.0) and evts[i + 1][1] == ql and p is not None and pos % (2 * ql) == 0 and rnd.random() < 0.18:
            res.append((p, 2 * ql))
            pos += 2 * ql
            i += 2
            continue
        if i + 2 < len(evts) and ql == 1.0 and evts[i + 1][1] == 1.0 and evts[i + 2][1] == 1.0 and p is not None and rnd.random() < 0.07:
            res.append((p, 3.0))  # punktierte Halbe
            pos += 3.0
            i += 3
            continue
        res.append((p, ql))
        pos += ql
        i += 1
    return res


SCALE = None  # Tonleiter des aktuellen Stücks (Nachbartöne leitereigen)


def neighbour(p):
    if p is None:
        return None
    try:
        q = p
        for _ in range(rnd.choice([1, 1, 1, 2])):
            q = SCALE.nextPitch(q, direction=rnd.choice([1, -1]) if q is p else 1) or q
        return q
    except Exception:  # noqa: BLE001
        return p


def voice_events(part):
    """Je Takt: Liste (Tonhöhe oder None für Pause, Dauer)."""
    meas = []
    for m in part.getElementsByClass("Measure"):
        evts = []
        for n in m.notesAndRests:
            if n.duration.quarterLength <= 0:
                continue
            p = n.pitch if isinstance(n, note.Note) else None
            evts.append((p, float(n.duration.quarterLength)))
        evts = merge(evts)
        new = []
        for p, ql in evts:
            parts = split(ql) if p is not None else [ql]
            for j, d in enumerate(parts):
                new.append((p if j == 0 else neighbour(p), d))
        meas.append(new)
    return meas


def build(src, name):
    parts = list(src.parts)
    if len(parts) < 4:
        return None
    global SCALE
    ks0 = src.recurse().getElementsByClass(key.KeySignature)
    SCALE = (ks0[0].asKey() if ks0 else key.Key("C")).getScale()
    S, A, T, B = [voice_events(p) for p in parts[:4]]
    n = min(len(S), len(A), len(T), len(B))
    ks = src.recurse().getElementsByClass(key.KeySignature)
    ksig = ks[0].sharps if ks else 0
    ts = src.recurse().getElementsByClass(meter.TimeSignature)
    tsig = ts[0].ratioString if ts else "4/4"
    cut = tsig == "4/4" and rnd.random() < 0.4
    score = stream.Score()
    # Instrumentalstimmen über dem Satz (manchmal)
    extra = rnd.random() < 0.45
    staves = []
    if extra:
        staves += [("instr", S), ("instr", A)]
    staves += [("treble", (S, A)), ("bass", (T, B))]
    for kind, data in staves:
        part = stream.Part()
        for i in range(n):
            m = stream.Measure(number=i + 1)
            if i == 0:
                m.insert(0, clef.BassClef() if kind == "bass" else clef.TrebleClef())
                m.insert(0, key.KeySignature(ksig))
                tsx = meter.TimeSignature("2/2" if cut else tsig)
                if cut:
                    tsx.symbol = "cut"
                elif tsig in ("4/4", "2/2") and rnd.random() < 0.3:
                    tsx.symbol = "common" if tsig == "4/4" else "cut"
                m.insert(0, tsx)
            if kind == "instr":
                v = stream.Voice()
                for p, ql in data[i]:
                    # Instrument: höher, schnellere Figuren
                    for j, d in enumerate(split(ql) if p is not None else [ql]):
                        q = p if j == 0 else neighbour(p)
                        e = note.Rest(quarterLength=d) if q is None else note.Note(q.transpose("P8") if q.octave < 4 else q, quarterLength=d)
                        v.append(e)
                m.insert(0, v)
            else:
                up, down = data[0][i], data[1][i]
                same = [d for _, d in up] == [d for _, d in down]
                if same and rnd.random() < 0.3:
                    # Akkord an einem Hals
                    v = stream.Voice()
                    for (p1, d), (p2, _) in zip(up, down):
                        ps = [p for p in (p1, p2) if p is not None]
                        v.append(note.Rest(quarterLength=d) if not ps else chord.Chord(ps, quarterLength=d))
                    m.insert(0, v)
                else:
                    for evts, stem in ((up, "up"), (down, "down")):
                        v = stream.Voice()
                        for p, d in evts:
                            e = note.Rest(quarterLength=d) if p is None else note.Note(p, quarterLength=d)
                            if p is not None:
                                e.stemDirection = stem
                            v.append(e)
                        m.insert(0, v)
            part.append(m)
        score.append(part)
    return score


ok = 0
for p in chorales:
    if ok >= count:
        break
    name = f"p{ok:03d}_{p.stem}"[:50]
    try:
        src = corpus.parse(p)
        if rnd.random() < 0.5:
            src = src.transpose(rnd.choice(["M2", "-M2", "m3", "-m3", "P4", "-P4"]))
        s = build(src, name)
        if s is None:
            continue
        s.write("musicxml", fp=str(out / f"{name}.musicxml"))
        ok += 1
        print("ok", name, flush=True)
    except Exception as e:  # noqa: BLE001
        print("FEHLER", name, e, flush=True)
        traceback.print_exc(limit=1)
print(f"{ok} Stücke geschrieben")
