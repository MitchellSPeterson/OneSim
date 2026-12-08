#!/usr/bin/env bash
# Compare the Expo showcase and the Skia example with Android 17 Pixel 10a references.
set -euo pipefail
cd "$(dirname "$0")/.."
fixtures=tests/fixtures/expo-android
out=target/compare/expo-android
app=examples/expo-showcase
metro_url=${EXPO_ANDROID_METRO_URL:-}

if [ ! -f "$fixtures/home.png" ]; then
  echo "Missing Android Expo references. See $fixtures/README.md." >&2
  exit 1
fi

mkdir -p "$out/onesim"
cargo build -q -p onesim-cli
metros=()
trap 'kill "${metros[@]}" 2>/dev/null || true' EXIT
# Serve `$1` with Metro and set metro_url, unless it is already given.
serve() {
  local app=$1 port
  if [ ! -d "$app/node_modules" ]; then
    echo "Run npm ci in $app before comparing Android Expo." >&2
    exit 1
  fi
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  metro_url=http://localhost:$port
  (cd "$app" && CI=1 EXPO_OFFLINE=1 EXPO_NO_TELEMETRY=1 exec node node_modules/expo/bin/cli start --port "$port") >"$out/metro-$(basename "$app").log" 2>&1 &
  metros+=($!)
  for _ in $(seq 60); do
    curl -fsS "$metro_url/status" >/dev/null 2>&1 && break
    sleep 1
  done
  curl -fsS "$metro_url/status" >/dev/null
}
[ -n "$metro_url" ] || serve "$app"

shot() {
  local name=$1
  shift
  test -f "$fixtures/$name.png" || { echo "Missing $fixtures/$name.png" >&2; return 1; }
  ./target/debug/onesim expo --platform android --url "$metro_url" "$@" --screenshot "$out/onesim/$name.png" >/dev/null
}

shot home
shot home-dark --dark
shot controls --click Controls
shot controls-changed --click Controls --click Increment --click Alpha
shot scroll-scrolled --click Scroll --click Jump
shot image --click Image
shot visuals --click Visuals
python3 scripts/compare_ios.py "$fixtures" "$out/onesim" "$out"

# react-native-skia (examples/expo-skia, issue #192): tests/fixtures/expo-skia-android. Needs
# npm ci --prefix frameworks/react-native/guest/skia and frameworks/react-native/guest/skia/canvaskit/fetch.sh.
fixtures=tests/fixtures/expo-skia-android
out=target/compare/expo-skia-android
mkdir -p "$out/onesim"
serve examples/expo-skia
shot shapes
shot paths       --click Paths
shot paint       --click Paint
shot text        --click Text --wait 500 # useFont loads its file first
shot images      --click Images --wait 500
shot gradients   --click Gradients
shot shaders     --click Shaders
shot filters     --click Filters --wait 500
shot effects     --click Effects
shot paragraph   --click Paragraph --wait 500
shot svg         --click SVG
shot snapshot    --click Snapshot --wait 1500 # makeImageSnapshot runs 1 s after mount
shot timing      --click Timing --wait 1000
shot clock       --click Clock --wait 1500
shot gesture     --click Gesture --click 292.57,396.19 --wait 500 # tap: the circle moves there and turns pink
shot textures    --click Textures --wait 1000 # the play-once GIF ends on its last frame
shot atlas       --click Atlas --wait 1000 # useImage, and the RSXform buffer's 600 ms timing
shot vertices    --click Vertices --wait 1000 # useImage decodes the texture first
shot skottie     --click Skottie --wait 2500 # the clock-driven Skottie frame stops at frame 59 (about 2 s)
shot viewshot    --click ViewShot --wait 1500 # makeImageFromView runs 1 s after mount
shot canvas-dark --dark
python3 scripts/compare_ios.py "$fixtures" "$out/onesim" "$out"
scripts/compare-expo-ui.sh android
