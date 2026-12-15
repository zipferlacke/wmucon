#!/bin/sh
# Erkennungsmodell komplett erzeugen: Stücke → MuseScore → verschlechterte Notenzeilen → Training.
#   sh det_all.sh [arbeitsordner] [epochen]
# Läuft auf dem Mac (Apple-GPU), mit NVIDIA-GPU oder auf der CPU. Abgebrochene Schritte werden beim
# nächsten Aufruf übersprungen, sobald ihr Ergebnis da ist.
set -e
cd "$(dirname "$0")"
W="${1:-det_arbeit}"
EP="${2:-30}"
mkdir -p "$W"
# 1. Stücke: gemischte Notation (music21-Korpus) und Klaviersätze
[ -d "$W/xml" ] || python3 gen_pieces.py "$W/xml" 300 7
[ -d "$W/pxml" ] || python3 gen_piano.py "$W/pxml" 200 11
# 2. mit MuseScore rendern (Bild + Zeichen-Rahmen aus dem SVG)
python3 render.py "$W/xml" "$W/seiten"
python3 render.py "$W/pxml" "$W/pseiten"
# 3. Notenzeilen-Streifen, je Seite 3 bzw. 2 verschiedene Verschlechterungen (Scan, Foto, Kopie …)
[ -f "$W/det_a/labels.jsonl" ] || python3 det_strips.py "$W/seiten" labels.json "$W/det_a" 3 1
[ -f "$W/det_b/labels.jsonl" ] || python3 det_strips.py "$W/pseiten" labels.json "$W/det_b" 2 2
# 4. trainieren (weitertrainieren: viertes Argument = det.pt)
python3 train_det.py "$W/det_a,$W/det_b" "$W/det.onnx" "$EP"
echo
echo "Fertig: $W/det.onnx und $W/det.json – beide bitte zurückschicken."
