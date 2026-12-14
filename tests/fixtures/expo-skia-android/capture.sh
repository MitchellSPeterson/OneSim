#!/usr/bin/env bash
# Use the agent-device command pinned to the Android 17 Pixel 10a (see README.md).
set -euo pipefail
cd "$(dirname "$0")/../../.."
: "${AGENT_DEVICE:?set AGENT_DEVICE to the agent-device command returned by device_open}"
url=${EXPO_ANDROID_LAUNCH_URL:-exp://127.0.0.1:8081?__expo_disable_fab=1&__expo_disable_auto_launch=1&__expo_disable_onboarding=1}
out=tests/fixtures/expo-skia-android

tap() {
  local target
  for _ in $(seq 40); do
    target=$("$AGENT_DEVICE" snapshot -i | awk -v label="\"$1\"" 'index($0, label) && !found { print $1; found = 1 }')
    [ -n "$target" ] && break
    sleep 0.5
  done
  [ -n "$target" ] || { echo "Could not find $1 on the emulator" >&2; return 1; }
  "$AGENT_DEVICE" press "$target" --settle >/dev/null
}
shot() { sleep "${2:-1}"; "$AGENT_DEVICE" screenshot "$out/$1.png" >/dev/null; echo "captured $1"; }

"$AGENT_DEVICE" settings appearance light >/dev/null
trap '"$AGENT_DEVICE" settings appearance light >/dev/null' EXIT
"$AGENT_DEVICE" open host.exp.exponent "$url" --relaunch >/dev/null
tap Shapes
shot shapes
for screen in Paths Paint Text Images Gradients Shaders Filters Effects Paragraph SVG Snapshot; do
  tap "$screen"
  case $screen in Text | Images | Filters | Paragraph) shot "$(echo "$screen" | tr A-Z a-z)" 3 ;; *) shot "$(echo "$screen" | tr A-Z a-z)" ;; esac
done
# Reanimated-driven values, settled
tap Timing; shot timing 2
tap Clock; shot clock 3 # the clock-driven values stop at 1.2 s
# Gesture: tap the canvas at (264, 96) dp (768, 930 px): the circle moves there and turns pink
tap Gesture; sleep 1
"$AGENT_DEVICE" press 768 1040 >/dev/null
shot gesture 2
tap Textures; shot textures 3 # the play-once GIF ends on its last frame
tap Atlas; shot atlas 3 # the RSXform buffer animates for 600 ms
tap Vertices; shot vertices 3 # the textured triangle waits for useImage
tap Skottie; shot skottie 3 # the clock-driven animation stops on its last frame (2 s)
tap ViewShot; shot viewshot 3 # makeImageFromView runs 1 s after mount
tap Shapes
"$AGENT_DEVICE" settings appearance dark >/dev/null
shot canvas-dark 2
