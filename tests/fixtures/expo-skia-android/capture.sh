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
tap Shapes
"$AGENT_DEVICE" settings appearance dark >/dev/null
shot canvas-dark 2
