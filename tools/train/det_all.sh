#!/bin/sh
# Erkennungsmodell komplett: Trainingsdaten erzeugen (Fertiges wird übersprungen), dann trainieren.
#   sh det_all.sh [arbeitsordner] [epochen]
# Liegt im Arbeitsordner schon ein det.pt (abgebrochener Lauf, auch von einem anderen Rechner),
# geht das Training dort weiter. Läuft auf dem Mac (Apple-GPU), mit NVIDIA-GPU oder auf der CPU.
set -e
cd "$(dirname "$0")"
W="${1:-det_arbeit}"
EP="${2:-30}"
mkdir -p "$W"
# 1. Daten: gemischte Notation und Klaviersätze
python3 det_data.py "$W/stuecke" --stuecke 300 --varianten 3 --seed 1
python3 det_data.py "$W/klavier" --klavier 200 --varianten 2 --seed 2
# 2. Training (neu oder fortsetzen)
if [ -f "$W/det.pt" ]; then
  python3 train_det.py "$W/stuecke,$W/klavier" "$W/det.onnx" "$EP" "$W/det.pt"
else
  python3 train_det.py "$W/stuecke,$W/klavier" "$W/det.onnx" "$EP"
fi
echo
echo "Fertig: $W/det.onnx und $W/det.json."
echo "Für die App: cp $W/det.onnx $W/det.json ../../crates/omr-engine/models/"
