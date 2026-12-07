#!/bin/bash
# Fetch OneSim's custom CanvasKit (build.sh's output) into ./out, checked against pinned sha256s.
# The release tag names the sources it was built from: canvaskit-m154-<first 12 hex of sha256 of
# onesim_bindings.cpp + build.sh>. Changing either without rebuilding and republishing fails here.
# Republish: ./build.sh, then `gh release create <tag> out/canvaskit.js out/canvaskit.wasm` and update the pins.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT_DIR="${OUT_DIR:-$HERE/out}"
REPO=MitchellSPeterson/OneSim
TAG=canvaskit-m154-070f86f9ab6e
JS_SHA=25fd781e640544a966ad5d668fcb41f2fbb825fc9a39ea7184fed9556121975e
WASM_SHA=a49ab07ce9f02c773263546af4963bca58a9568079f7041e6c76e648e98f452b

sha() { shasum -a 256 "$@" | cut -d' ' -f1; }
src=$(cat "$HERE/onesim_bindings.cpp" "$HERE/build.sh" | sha | cut -c1-12)
if [ "canvaskit-m154-$src" != "$TAG" ]; then
  echo "error: onesim_bindings.cpp / build.sh changed (sources canvaskit-m154-$src, pinned $TAG)." >&2
  echo "Rebuild with ./build.sh, publish the release and update TAG and the sha256s in fetch.sh." >&2
  exit 1
fi
ok() { [ -f "$OUT_DIR/canvaskit.js" ] && [ -f "$OUT_DIR/canvaskit.wasm" ] &&
  [ "$(sha "$OUT_DIR/canvaskit.js")" = "$JS_SHA" ] && [ "$(sha "$OUT_DIR/canvaskit.wasm")" = "$WASM_SHA" ]; }
ok && exit 0
mkdir -p "$OUT_DIR"
for f in canvaskit.js canvaskit.wasm; do
  curl -fsSL --retry 3 -o "$OUT_DIR/$f.part" "https://github.com/$REPO/releases/download/$TAG/$f"
  mv "$OUT_DIR/$f.part" "$OUT_DIR/$f"
done
ok || { echo "error: downloaded CanvasKit does not match the pinned sha256s" >&2; rm -f "$OUT_DIR"/canvaskit.*; exit 1; }
echo "CanvasKit $TAG in $OUT_DIR"
