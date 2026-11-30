#!/usr/bin/env bash
# Compare the Expo showcase with Android 17 Pixel 10a references.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib/metro.sh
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
if [ -z "$metro_url" ]; then
  if [ ! -d "$app/node_modules" ]; then
    echo "Run npm ci in $app before comparing Android Expo." >&2
    exit 1
  fi
  start_metro "$app" "$out"
  metro_url=$METRO_URL
fi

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
scripts/compare-expo-ui.sh android
