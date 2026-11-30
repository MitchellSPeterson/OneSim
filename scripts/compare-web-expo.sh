#!/usr/bin/env bash
# Pixel parity gate, Expo in the browser vs native: render examples/expo-showcase states through the browser build
# (target/web-expo: the guest in a Web Worker, CPU renderer, bundled Inter + Phosphor) and through native
# `SIMCORE_FALLBACK=1 onesim expo`, then require every state < 2% differing pixels (compare_ios.py metric).
# Needs: scripts/build-web.sh --expo, npm ci --prefix examples/expo-showcase, Chrome (CHROME=), Python 3 with Pillow.
# EXPO_SHOWCASE_METRO_URL reuses a running Metro. Output: target/compare-web-expo/{native,web}/*.png + sheets.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib/metro.sh
. scripts/lib/compare.sh
[ -f target/web-expo/app.wasm ] || { echo "error: target/web-expo/app.wasm missing; run scripts/build-web.sh --expo" >&2; exit 2; }
app=examples/expo-showcase
out=target/compare-web-expo
prepare_compare "$out"
url=${EXPO_SHOWCASE_METRO_URL:-}
if [ -z "$url" ]; then
  test -d "$app/node_modules" || { echo "error: run npm ci --prefix $app first" >&2; exit 1; }
  start_metro "$app" "$out"
  url=$METRO_URL
fi
# Same device, release and scale on both sides (native defaults: iPhone 18 Pro, iOS 27.2, 3x).
device=(--device iphone-18-pro --ios 27.2)
shot() {
  local name=$1; shift
  SIMCORE_FALLBACK=1 ./target/debug/onesim expo --url "$url" "${device[@]}" "$@" --screenshot "$out/native/$name.png" >/dev/null 2>&1
  node web/test/expo.mjs --metro "$url" "${device[@]}" --scale 3 --renderer "${renderer:-cpu}" "$@" --screenshot "$out/web/$name.png" >/dev/null
}
shot home
shot controls       --click Controls
shot controls-count --click Controls --click Increment
shot typed          --click Controls --click "Type here" --type "Hello web"
shot scroll         --click Scroll
shot scrolled       --click Scroll --scroll 200,500,0,400
shot text           --click Text
shot layout         --click Layout
shot image          --click Image
shot visuals        --click Visuals
shot home-dark      --dark
# The WebGPU presenter must match too (headless Chrome has an adapter on macOS; EXPO_WEB_GPU=0 skips it elsewhere).
[ "${EXPO_WEB_GPU:-1}" = 0 ] || renderer=gpu shot image-gpu --click Image
# native is the reference; both sides use the fallback fonts, so the 2% rule applies (never loosen it)
diff_compare "$out"
