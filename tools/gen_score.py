#!/usr/bin/env python3
"""Erzeugt Testseiten MIT Lösung für die WMucon-Erkennung.

Ausgabe: <name>.svg und <name>.json (Lösung). Mit rsvg-convert wird daraus PNG/PDF.

Inhalt: Titel, Tempo-Text, Systeme mit Violin- oder Klaviersystem (Violin + Bass),
Tonart (0/1 Kreuz/1 Be), Taktart 3/4 oder 4/4, Noten (ganze, halbe, punktierte, Viertel,
Achtel und Sechzehntel mit Fähnchen oder Balken), Akkorde, Vorzeichen, Pausen (bis Sechzehntel),
Hilfslinien, Liedtext, Wiederholungen, Volten (1./2. Klammer), Segno/Coda, D.C./D.S./Fine/To Coda,
Faulenzer (Takt wiederholen).

Lösung pro System → Notenzeile → Takt → Ereignisse:
  {"t": "n", "steps": [s, ...], "dur": 1.0, "acc": [null|"sharp"|"flat"|"natural", ...]}
  {"t": "r", "dur": 1.0}
`steps` = Position in halben Linienabständen, 0 = unterste Linie, 8 = oberste Linie.
Pro System zusätzlich "marks": [[takt, "rep_start"|"rep_end"|"ending1"|"ending2"|"segno"|"coda"|
"fine"|"dc"|"ds"|"tocoda"|"simile"], ...] (Takt = Index im System).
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

    # Form der Seite: Wiederholung, Volten, Da capo oder Dal segno
    form = rnd.choice(["repeat", "volta", "dc", "ds"])
    truth["form"] = form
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
        sys_truth = {"clefs": clefs, "staves": [[] for _ in clefs], "tops": tops, "kind": kind, "marks": []}
        truth["systems"].append((tops, kind, clefs, sys_truth))
        y = tops[-1] + 4 * IL + (120 if kind != "grand" else 100)
        sysno += 1
    systems = truth["systems"]
    truth["systems"] = []
    for si, (tops, kind, clefs, sys_truth) in enumerate(systems):
        n_meas = 2 if kind != "grand" else 4
        plan = plan_marks(form, si, len(systems), n_meas, rnd, kind)
        draw_staves(add, tops, kind, clefs, key, beats, si == 0, rnd, sys_truth, lyr if kind != "grand" else None, plan)
        truth["systems"].append(sys_truth)
    add("</svg>")
    with open(name + ".svg", "w") as f:
        f.write("".join(o))
    with open(name + ".json", "w") as f:
        json.dump(truth, f, indent=1)


def plan_marks(form, si, n_sys, n_meas, rnd, kind):
    """Zeichen je Takt: {takt: set(...)} – passend zur Form der Seite."""
    plan = {m: set() for m in range(n_meas)}
    last = n_sys - 1
    if form in ("repeat", "volta") and si < 2:
        a = rnd.choice([0, 1]) if n_meas > 2 else 0
        plan[a].add("rep_start")
        if form == "volta" and n_meas - a >= 3:
            plan[n_meas - 2] |= {"ending1", "rep_end"}
            plan[n_meas - 1].add("ending2")
        else:
            plan[n_meas - 1].add("rep_end")
    if form == "dc":
        if si == min(1, last):
            plan[n_meas - 1].add("fine")
        if si == last:
            plan[n_meas - 1].add("dc")
    if form == "ds":
        if si == 0:
            plan[min(1, n_meas - 1)].add("segno")
        if si == min(1, last) and si != last:
            plan[0].add("tocoda")
        if si == last:
            if n_meas >= 2:
                plan[n_meas - 2].add("ds")
                plan[n_meas - 1].add("coda")
            else:
                plan[0].add("ds")
    # Faulenzer: Takt wie der vorige (nur im Klaviersystem ohne Liedtext)
    if kind == "grand" and rnd.random() < 0.5:
        free = [m for m in range(1, n_meas) if not plan[m] and not plan[m - 1] & {"rep_end"}]
        if free:
            plan[rnd.choice(free)].add("simile")
    return plan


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


def draw_staves(add, tops, kind, clefs, key, beats, first, rnd, truth, lyr, plan=None):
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
    plan = plan or {}
    # Rhythmen vorab, Taktbreite nach Notenmenge (wie im echten Notensatz)
    rhythms = [[rhythm(beats, rnd) for _ in tops] for _ in range(n_meas)]
    weight = [max(sum(WIDTH_OF.get(g[0], 1) for g in r) for r in rm) + 2.5 for rm in rhythms]
    for m in range(n_meas):
        if "simile" in plan.get(m, set()):
            weight[m] = 4
    lefts = [start]
    for wgt in weight:
        lefts.append(lefts[-1] + (RIGHT - start) * wgt / sum(weight))

    def bar(bx, style):
        """Taktstrich: thin, final (dünn+dick), rep_end, rep_start, rep_both"""
        spans = [(tops[0], bot)] if grand else [(t, t + 4 * IL) for t in tops]
        for y1, y2 in spans:
            def thin(x):
                add(f'<line x1="{x}" y1="{y1}" x2="{x}" y2="{y2}" stroke="black" stroke-width="0.9"/>')

            def thick(x):
                add(f'<rect x="{x - IL*0.25}" y="{y1}" width="{IL*0.5}" height="{y2 - y1}" fill="black"/>')
            if style == "thin":
                thin(bx)
            elif style in ("final", "rep_end"):
                thick(bx - IL * 0.25)
                thin(bx - IL * 1.1)
            elif style == "rep_start":
                thick(bx + IL * 0.25)
                thin(bx + IL * 1.1)
        for t in tops:
            for dy in (1.5, 2.5):
                if style == "rep_end":
                    add(f'<circle cx="{bx - IL*1.9}" cy="{t + dy*IL}" r="{IL*0.3}"/>')
                if style == "rep_start":
                    add(f'<circle cx="{bx + IL*1.9}" cy="{t + dy*IL}" r="{IL*0.3}"/>')

    vy = tops[0] - IL * 6.0      # Volten und Zeichen über der Zeile
    for m in range(n_meas):
        mx = lefts[m]
        mw = lefts[m + 1] - mx
        bx = mx + mw
        p = plan.get(m, set())
        for mk in sorted(p):
            truth["marks"].append([m, mk])
        lpad, rpad = 1.8, 2.6
        if "rep_start" in p:
            # am Zeilenanfang direkt hinter dem Kopf, sonst statt des vorigen Taktstrichs
            bar(mx + (IL * 0.4 if m == 0 else 0), "rep_start")
            lpad += 2.2
        if "rep_end" in p:
            bar(bx, "rep_end")
            rpad += 2.0
        elif m == n_meas - 1 and ("dc" in p or "coda" in p):
            bar(bx, "final")
            rpad += 1.0
        elif not ("rep_start" in plan.get(m + 1, set())):
            bar(bx, "thin")
        if "ending1" in p or "ending2" in p:
            num = "1." if "ending1" in p else "2."
            x1 = bx - IL * 0.6 if "ending1" in p else bx - IL * 1.5
            add(f'<path d="M {mx + IL*0.5} {vy + IL*1.6} V {vy} H {x1}' + (f' V {vy + IL*1.6}' if "ending1" in p else '') +
                f'" fill="none" stroke="black" stroke-width="{IL*0.14}"/>')
            add(f'<text x="{mx + IL*1.0}" y="{vy + IL*1.5}" font-size="{IL*1.5}" font-family="{FONT}">{num}</text>')
        if "segno" in p:
            draw_segno(add, mx + IL * 1.6, vy + IL * 0.6)
        if "coda" in p:
            draw_coda(add, mx + IL * 1.6, vy + IL * 0.6)
        for mk, word in (("fine", "Fine"), ("dc", "D.C. al Fine"), ("ds", "D.S. al Coda"), ("tocoda", "To Coda")):
            if mk in p:
                wy = vy + IL * 1.6 if lyr is not None else bot + IL * 3.2
                add(f'<text x="{bx - IL*0.3}" y="{wy}" font-size="{IL*1.6}" font-style="italic" font-weight="bold" '
                    f'text-anchor="end" font-family="{FONT}">{word}</text>')
        if "simile" in p:
            import copy
            for k, top in enumerate(tops):
                cx, s1, s2 = mx + mw / 2, line_y(top, 1), line_y(top, 7)
                d = IL * 0.25
                add(f'<polygon points="{cx - 0.8*IL - d},{s1} {cx - 0.8*IL + d},{s1} {cx + 0.8*IL + d},{s2} {cx + 0.8*IL - d},{s2}" fill="black"/>')
                add(f'<circle cx="{cx - 0.9*IL}" cy="{line_y(top, 5)}" r="{IL*0.3}"/>')
                add(f'<circle cx="{cx + 0.9*IL}" cy="{line_y(top, 3)}" r="{IL*0.3}"/>')
                truth["staves"][k].append(copy.deepcopy(truth["staves"][k][-1]))
            continue
        for k, (top, clef) in enumerate(zip(tops, clefs)):
            events = draw_measure(add, top, mx + IL * lpad, mw - IL * (lpad + rpad - 1.8), rhythms[m][k], rnd, key, clef, lyr[k] if lyr else None)
            truth["staves"][k].append(events)


def draw_segno(add, cx, cy):
    """Segno: S mit Schrägstrich und zwei Punkten (Mitte cx, cy)"""
    s = IL
    add(f'<path d="M {cx + 0.7*s} {cy - 0.9*s} C {cx + 0.4*s} {cy - 1.4*s} {cx - 0.9*s} {cy - 1.3*s} {cx - 0.7*s} {cy - 0.5*s} '
        f'C {cx - 0.5*s} {cy + 0.1*s} {cx + 0.8*s} {cy - 0.1*s} {cx + 0.7*s} {cy + 0.7*s} '
        f'C {cx + 0.6*s} {cy + 1.4*s} {cx - 0.5*s} {cy + 1.4*s} {cx - 0.8*s} {cy + 0.8*s}" '
        f'fill="none" stroke="black" stroke-width="{0.32*s}"/>')
    add(f'<line x1="{cx - 1.0*s}" y1="{cy + 1.3*s}" x2="{cx + 1.0*s}" y2="{cy - 1.3*s}" stroke="black" stroke-width="{0.16*s}"/>')
    add(f'<circle cx="{cx - 1.3*s}" cy="{cy - 0.35*s}" r="{0.26*s}"/>')
    add(f'<circle cx="{cx + 1.3*s}" cy="{cy + 0.35*s}" r="{0.26*s}"/>')


def draw_coda(add, cx, cy):
    """Coda: Kreis mit Kreuz"""
    s = IL
    add(f'<ellipse cx="{cx}" cy="{cy}" rx="{0.8*s}" ry="{1.0*s}" fill="none" stroke="black" stroke-width="{0.28*s}"/>')
    add(f'<line x1="{cx - 1.3*s}" y1="{cy}" x2="{cx + 1.3*s}" y2="{cy}" stroke="black" stroke-width="{0.16*s}"/>')
    add(f'<line x1="{cx}" y1="{cy - 1.5*s}" x2="{cx}" y2="{cy + 1.5*s}" stroke="black" stroke-width="{0.16*s}"/>')


def rhythm(beats, rnd):
    """Liste von Gruppen: ('n', dur) / ('r', dur) / ('beam', [0.5, 0.5]) – füllt den Takt exakt."""
    left = float(beats)
    out = []
    while left > 0:
        opts = [("n", 1.0), ("n", 1.0), ("beam", 1.0), ("r", 1.0),
                ("b16", 1.0), ("b8_16", 1.0), ("dot8", 1.0), ("r8n", 1.0), ("r16", 1.0)]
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


WIDTH_OF = {"beam": 2, "dotq": 2, "b16": 4, "b8_16": 3, "dot8": 2, "r8n": 2, "r16": 3}


def draw_measure(add, top, x, width, groups, rnd, key, clef, lyr=None):
    slots = sum(WIDTH_OF.get(g[0], 1) for g in groups)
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
            # Vorzeichen nur mit Platz davor (Notensatz rückt sonst auseinander)
            if rnd.random() < 0.12 and step_x >= 3.4 * IL:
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
            d = 1 if up else -1
            for fi in range(flag):
                fy = y2 + fi * IL * 0.9 * d
                add(f'<path d="M {sx} {fy} q {IL*0.2} {IL*1.6*d} {IL*1.3} {IL*2.6*d} q {IL*-0.2} {IL*-1.2*d} {IL*-1.3} {IL*-1.9*d} z" fill="black"/>')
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

    def short_rest(nx, n):
        """Achtel- (n=1) oder Sechzehntelpause (n=2): Schrägstrich mit n Köpfchen"""
        ytop = line_y(top, 5.6)
        ybot = line_y(top, 5.6 - 2 * (n + 1))
        sx_top, sx_bot = nx + IL * 0.55, nx + IL * 0.55 - (ybot - ytop) * 0.25
        add(f'<line x1="{sx_top}" y1="{ytop}" x2="{sx_bot}" y2="{ybot}" stroke="black" stroke-width="{IL*0.24}" stroke-linecap="round"/>')
        for j in range(n):
            hy = line_y(top, 5 - 2 * j)
            sx = sx_top - (hy - ytop) * 0.25
            hx = sx - IL * 0.85
            add(f'<circle cx="{hx}" cy="{hy}" r="{IL*0.3}"/>')
            add(f'<path d="M {hx} {hy} Q {hx + IL*0.4} {hy + IL*0.35} {sx} {hy - IL*0.35}" fill="none" stroke="black" stroke-width="{IL*0.2}"/>')

    def beam_group(xs, ss, durs):
        """Noten mit Balken; durs 0.5 = Achtel, 0.25 = Sechzehntel, 0.75 = punktierte Achtel"""
        up = min(ss) < 3          # Balken unten nur, wenn alle Noten hoch liegen (sonst in den Text)
        ys = [line_y(top, q) for q in ss]
        yb = (min(ys) - IL * 3.6) if up else (max(ys) + IL * 3.6)
        sxs = [xx + (IL * 0.55 if up else -IL * 0.55) for xx in xs]
        t = IL * 0.5 * (1 if up else -1)
        evs = []
        for xx, q, du in zip(xs, ss, durs):
            a = note(xx, [q], du, stem_dir=up, stem_to=yb)
            if du == 0.75:
                dy = line_y(top, q) - (IL / 2 if q % 2 == 0 else 0)
                add(f'<circle cx="{xx + IL*1.2}" cy="{dy}" r="{IL*0.2}"/>')
            evs.append({"t": "n", "steps": [q], "dur": du, "acc": a})
        add(f'<polygon points="{sxs[0]},{yb} {sxs[-1]},{yb} {sxs[-1]},{yb+t} {sxs[0]},{yb+t}" fill="black"/>')
        # zweiter Balken für Sechzehntel (über benachbarte, sonst als Stummel)
        y2 = yb + t * 1.6
        for j, du in enumerate(durs):
            if du != 0.25:
                continue
            if j + 1 < len(durs) and durs[j + 1] == 0.25:
                a, b = sxs[j], sxs[j + 1]
            elif j > 0 and durs[j - 1] == 0.25:
                continue
            elif j > 0:
                a, b = sxs[j] - IL * 1.1, sxs[j]
            else:
                a, b = sxs[j], sxs[j] + IL * 1.1
            add(f'<polygon points="{a},{y2} {b},{y2} {b},{y2+t} {a},{y2+t}" fill="black"/>')
        for xx, e in zip(xs, evs):
            sing(xx, e)
        return evs

    i = 0
    for kind, d in groups:
        nx = x + step_x * (i + 0.5)
        lo_s, hi_s = (-3, 10) if clef == "treble" else (-2, 9)
        rand_s = lambda: rnd.randint(0, 8)   # Balkengruppen/kurze Werte: in der Zeile (Balken nicht in den Text)
        if kind == "b16":
            events += beam_group([nx + step_x * j for j in range(4)], [rand_s() for _ in range(4)], [0.25] * 4)
            i += 4
            continue
        if kind == "b8_16":
            events += beam_group([nx + step_x * j for j in range(3)], [rand_s() for _ in range(3)], [0.5, 0.25, 0.25])
            i += 3
            continue
        if kind == "dot8":
            events += beam_group([nx, nx + step_x], [rand_s(), rand_s()], [0.75, 0.25])
            i += 2
            continue
        if kind == "r8n":
            short_rest(nx, 1)
            events.append({"t": "r", "dur": 0.5})
            q = rand_s()
            e = {"t": "n", "steps": [q], "dur": 0.5, "acc": note(nx + step_x, [q], 0.5, flag=1)}
            sing(nx + step_x, e)
            events.append(e)
            i += 2
            continue
        if kind == "r16":
            short_rest(nx, 2)
            events.append({"t": "r", "dur": 0.25})
            q1, q2 = rand_s(), rand_s()
            e1 = {"t": "n", "steps": [q1], "dur": 0.25, "acc": note(nx + step_x, [q1], 0.25, flag=2)}
            sing(nx + step_x, e1)
            e2 = {"t": "n", "steps": [q2], "dur": 0.5, "acc": note(nx + 2 * step_x, [q2], 0.5, flag=1)}
            sing(nx + 2 * step_x, e2)
            events += [e1, e2]
            i += 3
            continue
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
