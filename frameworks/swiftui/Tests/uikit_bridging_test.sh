#!/usr/bin/env bash
set -euo pipefail
TESTS="$(cd "$(dirname "$0")" && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
"$TESTS/../../../scripts/build-swift-app.sh" "$TESTS/UIKitBridgingLab.swift" "$OUT/bridge" UIKitBridgingLab
/usr/bin/python3 -I "$TESTS/uikit_bridging_test.py" "$OUT/bridge"
