#!/usr/bin/env python3
"""Macht aus einer Web-Ausgabe eine Fassung, die sich selbst aktualisiert.

    tools/web-stamp.py <ausgabe-ordner>

Schreibt sw-files.json (Prüfwert je Datei) und sw.js (aus tools/web-sw.js). Nach jeder Änderung an
den Dateien neu ausführen; tools/build-web.sh erledigt das.
"""
import hashlib
import json
import sys
from pathlib import Path

root = Path(__file__).resolve().parent.parent
out = Path(sys.argv[1])

# aus wuefl-libs braucht die App nur diese Teile; der Rest kommt bei Bedarf aus dem Netz
LIBS = ("libs/wuefl-libs/css/", "libs/wuefl-libs/banner/")
SKIP = {"sw.js", "sw-files.json"}


def wanted(f: str) -> bool:
    if f in SKIP or any(part.startswith(".") for part in f.split("/")):
        return False
    if f.startswith("libs/wuefl-libs/") and not f.startswith(LIBS):
        return False
    return not f.endswith((".md", ".d.ts", "demo.html", "test.html"))


files, models = {}, {}
for p in sorted(out.rglob("*")):
    f = p.relative_to(out).as_posix()
    if p.is_file() and wanted(f):
        (models if f.startswith("models/") else files)[f] = hashlib.sha256(p.read_bytes()).hexdigest()[:16]
for need in ("index.html", "pkg/omr_web_bg.wasm", "libs/wuefl-libs/css/import.css"):
    if need not in files:
        sys.exit(f"{out}: {need} fehlt")

version = json.loads((root / "package.json").read_text())["version"]
# die Einstellungen zeigen diese Nummer neben den Neuerungen – beides muss zusammenpassen
newest = (json.loads((root / "appdata/messages.json").read_text()).get("changelog") or [{}])[0].get("version")
if newest and newest != version:
    print(f"Warnung: package.json sagt {version}, die neuesten Neuerungen sind {newest}", file=sys.stderr)
template = (root / "tools/web-sw.js").read_text()
build = hashlib.sha256(json.dumps([version, files, models, template]).encode()).hexdigest()[:10]
(out / "sw-files.json").write_text(json.dumps({"version": version, "build": build, "files": files, "models": models}, indent=1))
(out / "sw.js").write_text(template.replace("__VERSION__", version).replace("__BUILD__", build))
print(f"Service Worker {version}-{build}: {len(files)} Dateien, {len(models)} Modelle")
