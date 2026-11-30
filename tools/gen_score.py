#!/usr/bin/env python3
"""Erzeugt Testseiten MIT Lösung für die WMucon-Erkennung.

Ausgabe: <name>.svg und <name>.json (Lösung). Mit rsvg-convert wird daraus PNG/PDF.

Inhalt: Titel, Tempo-Text, Systeme mit Violin- oder Klaviersystem (Violin + Bass),
Tonart (0/1 Kreuz/1 Be), Taktart 3/4 oder 4/4, Noten (ganze, halbe, punktierte, Viertel,
Achtel mit Fähnchen oder Balken), Akkorde, Vorzeichen, Pausen, Hilfslinien, Liedtext.

Lösung pro System → Notenzeile → Takt → Ereignisse:
  {"t": "n", "steps": [s, ...], "dur": 1.0, "acc": [null|"sharp"|"flat"|"natural", ...]}
  {"t": "r", "dur": 1.0}
`steps` = Position in halben Linienabständen, 0 = unterste Linie, 8 = oberste Linie.
"""
import json
import random
import sys

# Silbenwörter je Sprache (für Liedtext unter den Noten)
WORDS = {
    "de": [["Grü", "ße"], ["schö", "ne"], ["Stra", "ße"], ["Mor", "gen"], ["Lied"], ["süß"], ["Wäl", "der"], ["Frö", "hlich"], ["und"], ["Herz"]],
    "en": [["Morn", "ing"], ["light"], ["sing"], ["hap", "py"], ["Lord"], ["shine"], ["mer", "ry"], ["the"], ["star"]],
    "fr": [["Où"], ["est"], ["fe", "nê", "tre"], ["ça"], ["très"], ["bien"], ["chan", "té"], ["cœur"], ["Noël"]],
    "pl": [["mi", "łość"], ["gęś"], ["jaźń"], ["Bo", "że"], ["żó", "łty"], ["noc"], ["ci", "cha"], ["śpiew"]],
}

IL = 6.0                     # Linienabstand in pt
W, H = 595, 842              # A4
LEFT, RIGHT = 60, W - 40
FONT = "DejaVu Serif, serif"
MUSIC = "Noto Music, Symbola, DejaVu Sans, serif"


def main(seed: int, name: str):
    rnd = random.Random(seed)
    o = []
    add = o.append
    add(f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}pt" height="{H}pt" viewBox="0 0 {W} {H}">'
        f'<rect width="100%" height="100%" fill="white"/>')
    title = rnd.choice(["Kleines Menuett", "Abendlied", "Marsch in G", "Lied ohne Worte"])
    add(f'<text x="{W/2}" y="58" font-size="22" text-anchor="middle" font-family="{FONT}">{title}</text>')
    add(f'<text x="{LEFT}" y="92" font-size="10" font-style="italic" font-family="{FONT}">Allegretto</text>')

    beats = rnd.choice([3, 4])
    key = rnd.choice([0, 1, -1])         # +1 = Fis, -1 = B
    lang = rnd.choice(sorted(WORDS))
    truth = {"title": title, "beats": beats, "key": key, "lang": lang, "systems": []}
    # jede Stimme (1./2. Notenzeile eines Systems) hat ihren eigenen, fortlaufenden Text
    lyr = [Lyrics(WORDS[lang], rnd), Lyrics(WORDS[lang], rnd)]

    y = 120
    sysno = 0
    while y < H - 120:
        kind = ["single", "grand", "choir"][sysno % 3]
        if kind == "grand":
            clefs, tops = ["treble", "bass"], [y, y + 13 * IL]
        elif kind == "choir":
            clefs, tops = ["treble", "treble"], [y, y + 15 * IL]
        else:
            clefs, tops = ["treble"], [y]
        if tops[-1] + 4 * IL > H - 60:
            break
        sys_truth = {"clefs": clefs, "staves": [[] for _ in clefs], "tops": tops, "kind": kind}
        draw_staves(add, tops, kind, clefs, key, beats, sysno == 0, rnd, sys_truth, lyr if kind != "grand" else None)
        truth["systems"].append(sys_truth)
        y = tops[-1] + 4 * IL + (110 if kind != "grand" else 90)
        sysno += 1
    add("</svg>")
    with open(name + ".svg", "w") as f:
        f.write("".join(o))
    with open(name + ".json", "w") as f:
        json.dump(truth, f, indent=1)


def line_y(top, s):
    """y einer Stufe s (0 = unterste Linie)"""
    return top + 4 * IL - s * IL / 2


class Lyrics:
    """Liefert Silben der Reihe nach (Wort für Wort) samt MusicXML-syllabic."""

    def __init__(self, words, rnd):
        self.words, self.rnd, self.queue = words, rnd, []

    def next(self):
        if not self.queue:
            w = self.rnd.choice(self.words)
            if len(w) == 1:
                self.queue = [(w[0], "single")]
            else:
                self.queue = [(syl, "begin" if i == 0 else "end" if i == len(w) - 1 else "middle") for i, syl in enumerate(w)]
        return self.queue.pop(0)


def draw_staves(add, tops, kind, clefs, key, beats, first, rnd, truth, lyr):
    grand = kind == "grand"
    bot = tops[-1] + 4 * IL
    for top in tops:
        for l in range(5):
            add(f'<line x1="{LEFT}" y1="{top + l*IL}" x2="{RIGHT}" y2="{top + l*IL}" stroke="black" stroke-width="0.55"/>')
    if grand:
        # geschweifte Klammer links + durchgehender Anfangsstrich
        add(f'<line x1="{LEFT}" y1="{tops[0]}" x2="{LEFT}" y2="{bot}" stroke="black" stroke-width="0.9"/>')
        m = (tops[0] + bot) / 2
        add(f'<path d="M {LEFT-3} {tops[0]} C {LEFT-12} {tops[0]+15} {LEFT-2} {m-12} {LEFT-10} {m} C {LEFT-2} {m+12} {LEFT-12} {bot-15} {LEFT-3} {bot} '
            f'C {LEFT-9} {bot-15} {LEFT+1} {m+12} {LEFT-7} {m} C {LEFT+1} {m-12} {LEFT-9} {tops[0]+15} {LEFT-3} {tops[0]} z" fill="black"/>')
    elif kind == "choir":
        # nur eckige Klammer – KEIN durchgehender Anfangs- oder Taktstrich
        bx = LEFT - 7
        add(f'<rect x="{bx}" y="{tops[0]-2}" width="{IL*0.55}" height="{bot - tops[0] + 4}" fill="black"/>')
        add(f'<path d="M {bx} {tops[0]-2} h {IL*0.55} q {IL*0.8} {-IL*0.2} {IL*1.3} {-IL*1.2} q {-IL*0.2} {IL*1.2} {-IL*1.3} {IL*1.6} z" fill="black"/>')
        add(f'<path d="M {bx} {bot+2} h {IL*0.55} q {IL*0.8} {IL*0.2} {IL*1.3} {IL*1.2} q {-IL*0.2} {-IL*1.2} {-IL*1.3} {-IL*1.6} z" fill="black"/>')
    x0 = LEFT + 6
    for top, clef in zip(tops, clefs):
        if clef == "treble":
            add(f'<text x="{x0}" y="{top + 3*IL + 1}" font-size="{IL*6.3}" font-family="{MUSIC}">𝄞</text>')
        else:
            add(f'<text x="{x0}" y="{top + 2.2*IL}" font-size="{IL*4}" font-family="{MUSIC}">𝄢</text>')
        kx = x0 + 6 * IL / 2 + 12
        if key == 1:
            s = 8 if clef == "treble" else 6   # Fis
            add(f'<text x="{kx}" y="{line_y(top, s) + IL*1.05}" font-size="{IL*3.2}" font-family="{FONT}">♯</text>')
        elif key == -1:
            s = 4 if clef == "treble" else 2   # B
            add(f'<text x="{kx}" y="{line_y(top, s) + IL*0.6}" font-size="{IL*3.2}" font-family="{FONT}">♭</text>')
        if first:
            tx = kx + (IL * 2.4 if key else 0)
            add(f'<text x="{tx}" y="{top + 2*IL - 0.5}" font-size="{IL*2.6}" font-weight="bold" font-family="{FONT}">{beats}</text>')
            add(f'<text x="{tx}" y="{top + 4*IL - 0.5}" font-size="{IL*2.6}" font-weight="bold" font-family="{FONT}">4</text>')
    start = x0 + IL * 6.5 + (IL * 2.4 if key else 0) + (IL * 3 if first else 0)
    # mit Liedtext weiter setzen (wie im echten Notensatz: Platz für die Silben)
    n_meas = 2 if lyr is not None else 4
    mw = (RIGHT - start) / n_meas
    for m in range(n_meas):
        mx = start + m * mw
        bx = mx + mw
        if grand:
            add(f'<line x1="{bx}" y1="{tops[0]}" x2="{bx}" y2="{bot}" stroke="black" stroke-width="0.9"/>')
        else:
            for top in tops:
                add(f'<line x1="{bx}" y1="{top}" x2="{bx}" y2="{top+4*IL}" stroke="black" stroke-width="0.9"/>')
        for k, (top, clef) in enumerate(zip(tops, clefs)):
            events = draw_measure(add, top, mx + IL * 1.8, mw - IL * 2.6, beats, rnd, key, clef, lyr[k] if lyr else None)
            truth["staves"][k].append(events)


def rhythm(beats, rnd):
    """Liste von Gruppen: ('n', dur) / ('r', dur) / ('beam', [0.5, 0.5]) – füllt den Takt exakt."""
    left = float(beats)
    out = []
    while left > 0:
        opts = [("n", 1.0), ("n", 1.0), ("beam", 1.0), ("r", 1.0)]
        if left >= 2: opts += [("n", 2.0), ("n", 2.0)]
        if left >= 3: opts += [("n", 3.0)]
        if left >= 4: opts += [("n", 4.0), ("r", 4.0)]
        if left >= 1.5: opts += [("dotq", 1.5)]
        if left >= 2 and beats >= 2: opts += [("r", 2.0)]
        kind, d = rnd.choice(opts)
        if kind == "r" and d == 4.0 and beats != 4:
            continue
        out.append((kind, d))
        left -= d
    return out


def draw_measure(add, top, x, width, beats, rnd, key, clef, lyr=None):
    groups = rhythm(beats, rnd)
    slots = sum(2 if g[0] in ("beam", "dotq") else 1 for g in groups)
    step_x = width / max(slots, 1)
    events = []
    measure_acc = {}

    def note(nx, steps, dur, flag=0, stem_dir=None, stem_to=None):
        filled = dur < 2
        stem = dur < 4
        accs = []
        up = stem_dir if stem_dir is not None else (sum(steps) / len(steps) < 4)
        for s in steps:
            ny = line_y(top, s)
            # Hilfslinien
            for ls in range(-2, s - 1, -2) if s <= -2 else []:
                add(f'<line x1="{nx-IL*1.0}" y1="{line_y(top, ls)}" x2="{nx+IL*1.0}" y2="{line_y(top, ls)}" stroke="black" stroke-width="0.55"/>')
            for ls in range(10, s + 1, 2) if s >= 10 else []:
                add(f'<line x1="{nx-IL*1.0}" y1="{line_y(top, ls)}" x2="{nx+IL*1.0}" y2="{line_y(top, ls)}" stroke="black" stroke-width="0.55"/>')
            if filled:
                add(f'<ellipse cx="{nx}" cy="{ny}" rx="{IL*0.62}" ry="{IL*0.44}" transform="rotate(-20 {nx} {ny})"/>')
            else:
                add(f'<ellipse cx="{nx}" cy="{ny}" rx="{IL*0.58}" ry="{IL*0.38}" transform="rotate(-20 {nx} {ny})" fill="white" stroke="black" stroke-width="{IL*0.16}"/>')
            acc = None
            if rnd.random() < 0.12:
                acc = rnd.choice(["sharp", "flat", "natural"])
                glyph = {"sharp": "♯", "flat": "♭", "natural": "♮"}[acc]
                dy = IL * (0.6 if acc == "flat" else 1.05)
                add(f'<text x="{nx - IL*2.4}" y="{ny + dy}" font-size="{IL*3.2}" font-family="{FONT}">{glyph}</text>')
            accs.append(acc)
        if stem:
            sx = nx + IL * 0.55 if up else nx - IL * 0.55
            lo = min(line_y(top, s) for s in steps)
            hi = max(line_y(top, s) for s in steps)
            if stem_to is not None:
                y1, y2 = (hi, stem_to) if up else (lo, stem_to)
            else:
                y1, y2 = (hi, lo - IL * 3.4) if up else (lo, hi + IL * 3.4)
            add(f'<line x1="{sx}" y1="{y1}" x2="{sx}" y2="{y2}" stroke="black" stroke-width="0.7"/>')
            if flag:
                d = 1 if up else -1
                add(f'<path d="M {sx} {y2} q {IL*0.2} {IL*1.6*d} {IL*1.3} {IL*2.6*d} q {IL*-0.2} {IL*-1.2*d} {IL*-1.3} {IL*-1.9*d} z" fill="black"/>')
        return accs

    def sing(nx, ev):
        if lyr is None:
            return
        text, syl = lyr.next()
        ly = top + 4 * IL + IL * 3.6
        add(f'<text x="{nx}" y="{ly}" font-size="{IL*1.55}" text-anchor="middle" font-family="{FONT}">{text}</text>')
        if syl in ("begin", "middle"):
            add(f'<text x="{nx + step_x/2}" y="{ly}" font-size="{IL*1.55}" text-anchor="middle" font-family="{FONT}">-</text>')
        ev["lyric"] = {"text": text, "syl": syl}

    i = 0
    for kind, d in groups:
        nx = x + step_x * (i + 0.5)
        lo_s, hi_s = (-3, 10) if clef == "treble" else (-2, 9)
        if kind == "r":
            ry = line_y(top, 4)
            if d == 1.0:
                add(f'<text x="{nx - IL*0.6}" y="{top + 3*IL}" font-size="{IL*4}" font-family="{MUSIC}">𝄽</text>')
            elif d == 2.0:
                add(f'<rect x="{nx - IL*0.6}" y="{line_y(top, 4) - IL*0.5}" width="{IL*1.2}" height="{IL*0.5}" fill="black"/>')
            else:
                add(f'<rect x="{nx - IL*0.6}" y="{line_y(top, 6)}" width="{IL*1.2}" height="{IL*0.5}" fill="black"/>')
            events.append({"t": "r", "dur": d})
            i += 1
        elif kind == "beam":
            s1, s2 = rnd.randint(lo_s, hi_s), rnd.randint(lo_s, hi_s)
            up = (s1 + s2) / 2 < 4
            x2 = nx + step_x
            yb = (min(line_y(top, s1), line_y(top, s2)) - IL * 3.4) if up else (max(line_y(top, s1), line_y(top, s2)) + IL * 3.4)
            a1 = note(nx, [s1], 0.5, stem_dir=up, stem_to=yb)
            a2 = note(x2, [s2], 0.5, stem_dir=up, stem_to=yb)
            sx1 = nx + (IL * 0.55 if up else -IL * 0.55)
            sx2 = x2 + (IL * 0.55 if up else -IL * 0.55)
            t = IL * 0.5 * (1 if up else -1)
            add(f'<polygon points="{sx1},{yb} {sx2},{yb} {sx2},{yb+t} {sx1},{yb+t}" fill="black"/>')
            e1 = {"t": "n", "steps": [s1], "dur": 0.5, "acc": a1}
            e2 = {"t": "n", "steps": [s2], "dur": 0.5, "acc": a2}
            sing(nx, e1)
            sing(x2, e2)
            events += [e1, e2]
            i += 2
        elif kind == "dotq":
            s1 = rnd.randint(lo_s, hi_s)
            a1 = note(nx, [s1], 1.5)
            dy = line_y(top, s1) - (IL / 2 if s1 % 2 == 0 else 0)
            add(f'<circle cx="{nx + IL*1.2}" cy="{dy}" r="{IL*0.2}"/>')
            s2 = rnd.randint(lo_s, hi_s)
            a2 = note(nx + step_x, [s2], 0.5, flag=1)
            e1 = {"t": "n", "steps": [s1], "dur": 1.5, "acc": a1}
            e2 = {"t": "n", "steps": [s2], "dur": 0.5, "acc": a2}
            sing(nx, e1)
            sing(nx + step_x, e2)
            events += [e1, e2]
            i += 2
        else:
            s = rnd.randint(lo_s, hi_s - 2)
            steps = [s, s + 2] if rnd.random() < 0.2 and d < 4 else [s]
            acc = note(nx, steps, d)
            if d == 3.0:
                dy = line_y(top, max(steps)) - (IL / 2 if max(steps) % 2 == 0 else 0)
                add(f'<circle cx="{nx + IL*1.2}" cy="{dy}" r="{IL*0.2}"/>')
            ev = {"t": "n", "steps": steps, "dur": d, "acc": acc}
            sing(nx, ev)
            events.append(ev)
            i += 1
    return events


if __name__ == "__main__":
    main(int(sys.argv[1]), sys.argv[2])
