#!/usr/bin/env bash
# Holt das neueste GitHub-Release von wuefl-libs.
#
#   tools/fetch-wuefl-libs.sh [ziel-ordner]      (Standard: src/libs/wuefl-libs)
#
# WUEFL_LIBS_TAG=v2.11.0 nimmt stattdessen eine feste Fassung.
# Ein Symlink oder eine eigene Git-Arbeitskopie am Ziel bleibt unangetastet.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
dest=${1:-$root/src/libs/wuefl-libs}
repo=https://github.com/zipferlacke/wuefl-libs

if [ -L "$dest" ] || [ -e "$dest/.git" ]; then
  echo "wuefl-libs: $dest ist ein Symlink oder eine Git-Arbeitskopie und bleibt, wie es ist."
  exit 0
fi

# /releases/latest leitet auf /releases/tag/<tag> um (ohne API, daher ohne deren Abruflimit)
tag=${WUEFL_LIBS_TAG:-}
if [ -z "$tag" ]; then
  url=$(curl -fsSL --retry 3 -o /dev/null -w '%{url_effective}' "$repo/releases/latest")
  case "$url" in
    */releases/tag/*) tag=${url##*/} ;;
    *) echo "wuefl-libs: kein Release gefunden ($url)" >&2; exit 1 ;;
  esac
fi

# erst vollständig laden, dann austauschen
mkdir -p "$(dirname "$dest")"
tmp=$(mktemp -d "$(dirname "$dest")/.wuefl-libs.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
git -c advice.detachedHead=false clone -q --depth 1 --branch "$tag" "$repo.git" "$tmp/libs"
rm -rf "$tmp/libs/.git"
test -f "$tmp/libs/css/import.css" || { echo "wuefl-libs $tag: css/import.css fehlt" >&2; exit 1; }
rm -rf "$dest"
mv "$tmp/libs" "$dest"
echo "wuefl-libs $tag → $dest"
