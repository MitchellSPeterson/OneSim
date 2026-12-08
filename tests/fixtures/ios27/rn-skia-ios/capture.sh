#!/usr/bin/env bash
# Capture the react-native-skia references on the iOS 27.2 iPhone 18 Pro in Expo Go (see README.md).
#   AGENT_DEVICE  the agent-device command from the T3 device tools' device_open
#   EXPO_URL      the Metro URL Expo Go opens (default exp://127.0.0.1:8081)
#   STATES        the states to capture (default: all)
# Light shots are retaken until the Dynamic Island shows (status-bar normalization drops it in most shots).
set -euo pipefail
cd "$(dirname "$0")/../../../.."
: "${AGENT_DEVICE:?set AGENT_DEVICE to the agent-device command returned by device_open}"
url=${EXPO_URL:-exp://127.0.0.1:8081}
out=tests/fixtures/ios27/rn-skia-ios
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"; "$AGENT_DEVICE" settings appearance light >/dev/null' EXIT

island() { python3 -c 'import sys; from PIL import Image; im = Image.open(sys.argv[1]).convert("RGB"); sys.exit(0 if im.getpixel((im.width // 2, 70)) == (0, 0, 0) else 1)' "$1"; }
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
shot() { # shot <name> <settle seconds>
  sleep "$2"
  for i in $(seq 200); do
    "$AGENT_DEVICE" screenshot "$tmp/s.png" --pixel-density 3 --normalize-status-bar >/dev/null
    if island "$tmp/s.png"; then cp "$tmp/s.png" "$out/$1.png"; echo "captured $1 (try $i)"; return; fi
  done
  echo "no Dynamic Island after 200 tries: $1" >&2
  return 1
}

"$AGENT_DEVICE" settings appearance light >/dev/null
"$AGENT_DEVICE" open host.exp.Exponent "$url" --relaunch >/dev/null
tap Shapes
for state in ${STATES:-shapes paths paint text images gradients shaders filters effects paragraph svg snapshot canvas-dark timing clock gesture textures atlas vertices skottie viewshot}; do
  case $state in
    shapes) tap Shapes; shot shapes 1 ;;
    paths) tap Paths; shot paths 1 ;;
    paint) tap Paint; shot paint 1 ;;
    text) tap Text; shot text 3 ;; # useFont loads its file first
    images) tap Images; shot images 3 ;; # useImage decodes the asset first
    gradients) tap Gradients; shot gradients 1 ;;
    shaders) tap Shaders; shot shaders 1 ;;
    filters) tap Filters; shot filters 3 ;;
    effects) tap Effects; shot effects 1 ;;
    paragraph) tap Paragraph; shot paragraph 3 ;; # useFonts loads its file first
    svg) tap SVG; shot svg 1 ;;
    snapshot) tap Snapshot; shot snapshot 3 ;; # the snapshot is taken 1 s after mount
    canvas-dark) tap Shapes; "$AGENT_DEVICE" settings appearance dark >/dev/null; shot canvas-dark 2; "$AGENT_DEVICE" settings appearance light >/dev/null ;;
    timing) tap Timing; shot timing 2 ;;
    clock) tap Clock; shot clock 3 ;; # the clock-driven values stop at 1.2 s
    gesture) # tap the canvas at (264, 96): the circle moves there and turns pink
      tap Gesture; sleep 1
      "$AGENT_DEVICE" press 288 386 >/dev/null
      shot gesture 2 ;;
    textures) tap Textures; shot textures 3 ;; # the play-once GIF ends on its last frame
    atlas) tap Atlas; shot atlas 3 ;; # the RSXform buffer animates for 600 ms
    vertices) tap Vertices; shot vertices 3 ;; # the textured triangle waits for useImage
    skottie) tap Skottie; shot skottie 3 ;; # the clock-driven animation stops on its last frame (2 s)
    viewshot) tap ViewShot; shot viewshot 3 ;; # makeImageFromView runs 1 s after mount
  esac
done
