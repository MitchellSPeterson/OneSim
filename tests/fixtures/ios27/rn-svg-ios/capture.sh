#!/usr/bin/env bash
# Capture the react-native-svg references on the iPhone 18 Pro in Expo Go (see README.md).
#   AGENT_DEVICE  the agent-device command from the T3 device tools' device_open
#   EXPO_URL      the Metro URL Expo Go opens (default exp://127.0.0.1:8081)
#   STATES        the states to capture (default: all)
# Light shots are retaken until the Dynamic Island shows (status-bar normalization drops it in most shots).
set -euo pipefail
cd "$(dirname "$0")/../../../.."
: "${AGENT_DEVICE:?set AGENT_DEVICE to the agent-device command returned by device_open}"
url=${EXPO_URL:-exp://127.0.0.1:8081}
out=tests/fixtures/ios27/rn-svg-ios
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"; "$AGENT_DEVICE" settings appearance light >/dev/null' EXIT

island() { python3 -c 'import sys; from PIL import Image; im = Image.open(sys.argv[1]).convert("RGB"); sys.exit(0 if im.getpixel((603, 100)) == (0, 0, 0) and im.getpixel((301, 100)) != (0, 0, 0) else 1)' "$1"; }
tap() {
  local target=
  for _ in $(seq 40); do
    target=$("$AGENT_DEVICE" snapshot -i | awk -v label="\"$1\"" 'index($0, label) && !found { print $1; found = 1 }')
    [ -n "$target" ] && break
    sleep 0.5
  done
  [ -n "$target" ] || { echo "Could not find $1" >&2; return 1; }
  "$AGENT_DEVICE" press "$target" --settle >/dev/null
}
shot() { # shot <name> <settle seconds> [dark]
  sleep "$2"
  for i in $(seq 200); do
    "$AGENT_DEVICE" screenshot "$tmp/s.png" --pixel-density 3 --normalize-status-bar >/dev/null
    if [ "${3:-}" = dark ] || island "$tmp/s.png"; then cp "$tmp/s.png" "$out/$1.png"; echo "captured $1 (try $i)"; return; fi
  done
  echo "no Dynamic Island after 200 tries: $1" >&2
  return 1
}

"$AGENT_DEVICE" settings appearance light >/dev/null
"$AGENT_DEVICE" open host.exp.Exponent "$url" --relaunch >/dev/null
tap Shapes
for state in ${STATES:-shapes stroke viewbox transform gradient clip text defs filter xml icons touch touch-pressed icons-dark}; do
  case $state in
    shapes) tap Shapes; shot shapes 1 ;;
    stroke) tap Stroke; shot stroke 1 ;;
    viewbox) tap ViewBox; shot viewbox 1 ;;
    transform) tap Transform; shot transform 1 ;;
    gradient) tap Gradient; shot gradient 1 ;;
    clip) tap Clip; shot clip 1 ;;
    text) tap Text; shot text 1 ;;
    defs) tap Defs; shot defs 1 ;;
    filter) tap Filter; shot filter 1 ;;
    xml) tap XML; shot xml 3 ;; # SvgUri fetches its file first
    icons) tap Icons; shot icons 1 ;;
    touch) tap Shapes; tap Touch; shot touch 1 ;;
    # Circle, square and group each tapped once (points: the Svg's origin is at 24, 177).
    touch-pressed) tap Shapes; tap Touch; for p in "114 267" "274 267" "114 407"; do "$AGENT_DEVICE" press $p >/dev/null; sleep 0.5; done; shot touch-pressed 1 ;;
    icons-dark) tap Icons; "$AGENT_DEVICE" settings appearance dark >/dev/null; shot icons-dark 2 dark ;;
  esac
done
