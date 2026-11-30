#!/usr/bin/env bash
# End-to-end synthesized pointer and guest timer regression. Argument: built onesim CLI.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
CLI="${1:?pass the built onesim CLI path}"
OUT="$(mktemp -d)"; trap 'rm -rf "$OUT"' EXIT
"$ROOT/scripts/build-swift-app.sh" "$ROOT/frameworks/swiftui/Tests/GestureCLI.swift" "$OUT/guest" GestureCLI
for label in A B C D; do
  for mode in double separate single; do
    case "$mode" in
      double) args=(--double-click "$label"); expected="${label}d" ;;
      separate) args=(--click "$label" --click "$label"); expected="${label}d" ;;
      single) args=(--click "$label" --wait 400); expected="${label}s" ;;
    esac
    "$CLI" run "$OUT/guest" "${args[@]}" --inspect > "$OUT/tree.json"
    /usr/bin/python3 - "$OUT/tree.json" "$expected" <<'PY'
import json, sys

def walk(node):
    yield node
    for child in node.get('children', []):
        yield from walk(child)

root = json.load(open(sys.argv[1]))
assert any(n.get('text') == sys.argv[2] for n in walk(root)), root
PY
  done
done
