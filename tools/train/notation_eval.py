#!/usr/bin/env python3
"""Vergleicht Notationszeichen (Artikulation, Verzierungen, Fermaten, Dynamik, Vorzeichen,
Pausen) zwischen Vorlage-MusicXML und erkannter MusicXML – als Zählvergleich je Zeichenart.

  python3 notation_eval.py vorlage.musicxml erkannt.musicxml [...]  (Paare)
"""
import collections
import re
import sys

TAGS = ["staccato", "staccatissimo", "tenuto", "accent", "strong-accent", "fermata", "trill-mark", "mordent",
        "inverted-mordent", "turn", "breath-mark", "rest"]
DYN = ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff", "sf", "sfz", "fp", "rfz", "sfp"]


def count(path):
    t = open(path, encoding="utf-8").read()
    c = collections.Counter()
    for tag in TAGS:
        c[tag] = len(re.findall(rf"<{tag}[\s/>]", t))
    for d in re.findall(r"<dynamics[^>]*>\s*<([a-z]+)\s*/>", t):
        c["dyn:" + d] += 1
    for a in re.findall(r"<alter>(-?\d+)</alter>", t):
        c["alter" + ("±2" if abs(int(a)) == 2 else "±1")] += 1
    return c


tot_src, tot_hit, tot_out = collections.Counter(), collections.Counter(), collections.Counter()
args = sys.argv[1:]
for src, out in zip(args[0::2], args[1::2]):
    a, b = count(src), count(out)
    for k in set(a) | set(b):
        tot_src[k] += a[k]
        tot_out[k] += b[k]
        tot_hit[k] += min(a[k], b[k])
print(f"{'Zeichen':16s} {'Vorlage':>8s} {'erkannt':>8s} {'Treffer %':>9s}")
for k in sorted(tot_src, key=lambda k: -tot_src[k]):
    if tot_src[k] or tot_out[k]:
        r = 100 * tot_hit[k] / tot_src[k] if tot_src[k] else 0
        print(f"{k:16s} {tot_src[k]:8d} {tot_out[k]:8d} {r:8.1f}")
