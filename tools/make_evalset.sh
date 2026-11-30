#!/usr/bin/env bash
# Erzeugt einen Testsatz mit Lösungen und misst die Trefferquote der Erkennung.
#
#   tools/make_evalset.sh [ordner] [start-seed] [anzahl]
#
# Benötigt: python3 (Pillow, numpy), rsvg-convert (librsvg), DejaVu-Schriften.
# Mit Liedtexterkennung: WMUCON_MODELS=/pfad/zu/den/onnx-modellen tools/make_evalset.sh
set -euo pipefail
out=${1:-evalset}
seed=${2:-11}
count=${3:-6}
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$out"
args=()
for ((i = seed; i < seed + count; i++)); do
  b="$out/s$i"
  python3 "$root/tools/gen_score.py" "$i" "$b"
  rsvg-convert -f pdf "$b.svg" -o "$b.pdf"
  rsvg-convert -d 300 -p 300 "$b.svg" -o "$b-clean.png"
  python3 "$root/tools/degrade.py" "$b-clean.png" "$b" "$i"
  args+=("$b.pdf" "$b.json" "$b-scan.jpg" "$b.json" "$b-photo.jpg" "$b.json")
done
cd "$root"
for kind in pdf scan photo; do
  sel=()
  for ((j = 0; j < ${#args[@]}; j += 2)); do
    case "${args[j]}" in *"$kind"*|*".$kind") sel+=("${args[j]}" "${args[j+1]}") ;; esac
  done
  echo "== $kind =="
  cargo run -q --release -p omr-engine --example eval -- "${sel[@]}"
done
