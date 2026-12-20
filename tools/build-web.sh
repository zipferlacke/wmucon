#!/usr/bin/env bash
# Baut die Browser-Version von WMucon: dieselbe Oberfläche wie die App (src/), die Erkennung
# als WebAssembly (crates/omr-web) und die Modelle für die Texterkennung.
#
#   tools/build-web.sh [ausgabe-ordner]          (Standard: dist-web, dazu wmucon-web.zip)
#
# Ergebnis einfach auf einen Webspace entpacken – statisches Hosting reicht. Der Server muss
# .wasm als application/wasm ausliefern (bei Apache erledigt das die mitgelieferte .htaccess).
#
# Benötigt: Rust mit Ziel wasm32-unknown-unknown, wasm-pack, curl, sha256sum, zip, python3.
# SKIP_MODELS=1 lässt die Texterkennungs-Modelle weg (Noten werden trotzdem erkannt).
# wuefl-libs: immer das neueste GitHub-Release (tools/fetch-wuefl-libs.sh).
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=$(realpath -m "${1:-$root/dist-web}")
rm -rf "$out"
mkdir -p "$out"

# 1. Oberfläche (genau die der App)
cp -rL "$root/src/." "$out/"
# Versionshinweise für das Info-Fenster
mkdir -p "$out/appdata" && cp "$root/appdata/messages.json" "$out/appdata/"
rm -rf "$out/libs/wuefl-libs"
"$root/tools/fetch-wuefl-libs.sh" "$out/libs/wuefl-libs"

# 2. Erkennung als WebAssembly (SIMD für die Texterkennung)
RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+simd128" \
  wasm-pack build "$root/crates/omr-web" --release --target web --out-dir "$out/pkg" 2>&1 | grep -v "^\[INFO\]" || true
test -f "$out/pkg/omr_web_bg.wasm" || { echo "WebAssembly-Bau fehlgeschlagen" >&2; exit 1; }
# zweite Fassung mit Relaxed-SIMD für die KI-Worker (js/ai-pool.js); die JS-Hülle muss dieselbe sein
RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+simd128,+relaxed-simd" CARGO_TARGET_DIR="$root/target/relaxed" \
  wasm-pack build "$root/crates/omr-web" --release --target web --out-dir "$out/pkg-relaxed" 2>&1 | grep -v "^\[INFO\]" || true
if cmp -s "$out/pkg/omr_web.js" "$out/pkg-relaxed/omr_web.js"; then
  mv "$out/pkg-relaxed/omr_web_bg.wasm" "$out/pkg/omr_web_relaxed_bg.wasm"
else
  echo "Warnung: Relaxed-SIMD-Fassung fehlt oder passt nicht, KI läuft mit normalem SIMD" >&2
fi
rm -rf "$out/pkg-relaxed"
rm -f "$out/pkg/.gitignore" "$out/pkg/package.json" "$out/pkg/README.md"

# 3. Modelle für Texterkennung und KI-Notenerkennung (mit Prüfsumme)
if [ -z "${SKIP_MODELS:-}" ]; then
  mkdir -p "$out/models"
  base=https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0
  get() { # datei url sha256|-
    curl -fsSL --retry 3 -o "$out/models/$1" "$2"
    if [ "$3" != "-" ]; then echo "$3  $out/models/$1" | sha256sum -c --quiet; fi
  }
  get PP-OCRv6_det_small.onnx "$base/onnx/PP-OCRv6/det/PP-OCRv6_det_small.onnx" 090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f
  get PP-OCRv6_rec_small.onnx "$base/onnx/PP-OCRv6/rec/PP-OCRv6_rec_small.onnx" 6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884
  get eslav_PP-OCRv5_rec_mobile.onnx "$base/onnx/PP-OCRv5/rec/eslav_PP-OCRv5_rec_mobile.onnx" 08705d6721849b1347d26187f15a5e362c431963a2a62bfff4feac578c489aab
  get oemer_seg_net.onnx https://github.com/BreezeWhite/oemer/releases/download/checkpoints/2nd_model.onnx ed2e1a86ea75712ee6cdc740e96f7a36753543cf9bb980227c071c9256d9d82e
  get ppocrv5_eslav_dict.txt "$base/paddle/PP-OCRv5/rec/eslav_PP-OCRv5_rec_mobile/ppocrv5_eslav_dict.txt" -
fi

# 4. Server-Einstellungen für Apache (MIME-Typ, Zwischenspeicher)
cat > "$out/.htaccess" <<'HT'
AddType application/wasm .wasm
AddType application/octet-stream .onnx
<IfModule mod_expires.c>
  ExpiresActive On
  ExpiresByType application/octet-stream "access plus 30 days"
</IfModule>
# alles andere vor dem Benutzen kurz nachfragen (Unverändertes kommt weiter aus dem Cache)
<IfModule mod_headers.c>
  <FilesMatch "\.(html|js|mjs|css|json|wasm|svg|woff2)$">
    Header set Cache-Control "no-cache"
  </FilesMatch>
</IfModule>
HT

# 5. Service Worker: neue Fassungen kommen von selbst bei den Besuchern an
python3 "$root/tools/web-stamp.py" "$out"

(cd "$out" && rm -f ../wmucon-web.zip && zip -qr ../wmucon-web.zip . && echo "Fertig: $out und $(dirname "$out")/wmucon-web.zip")
