#!/usr/bin/env bash
# Package a portable OneSim release archive (bin/onesim + share/onesim runtime assets).
#
# Usage: scripts/package-release.sh [--skip-build] [--verify] [--target TRIPLE] [--out-dir DIR]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

SKIP_BUILD=0
VERIFY=0
TARGET=""
OUT_DIR=""

while [ $# -gt 0 ]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1 ;;
    --verify) VERIFY=1 ;;
    --target) TARGET="${2:?--target requires a value}"; shift ;;
    --out-dir) OUT_DIR="${2:?--out-dir requires a value}"; shift ;;
    -h|--help)
      sed -n '2,5p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

OS_RAW="$(uname -s)"
ARCH_RAW="$(uname -m)"
EXE=""
LIB_NAME="libonesim_runtime.a"
ARCHIVE_EXT="tar.gz"

case "$OS_RAW" in
  Darwin)
    case "$ARCH_RAW" in
      arm64|aarch64) DEFAULT_SLUG="darwin-arm64" ;;
      x86_64|amd64) DEFAULT_SLUG="darwin-x64" ;;
      *) DEFAULT_SLUG="darwin-$ARCH_RAW" ;;
    esac
    ;;
  Linux)
    case "$ARCH_RAW" in
      arm64|aarch64) DEFAULT_SLUG="linux-arm64" ;;
      x86_64|amd64) DEFAULT_SLUG="linux-x64" ;;
      *) DEFAULT_SLUG="linux-$ARCH_RAW" ;;
    esac
    ;;
  MINGW*|MSYS*|CYGWIN*)
    EXE=".exe"
    LIB_NAME="onesim_runtime.lib"
    ARCHIVE_EXT="zip"
    DEFAULT_SLUG="windows-x64"
    ;;
  *)
    echo "unsupported OS: $OS_RAW" >&2
    exit 1
    ;;
esac

SLUG="${TARGET:-$DEFAULT_SLUG}"
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
TARGET_TRIPLE="${CARGO_TARGET:-}"
REL_DIR="$CARGO_TARGET_DIR/${TARGET_TRIPLE:+$TARGET_TRIPLE/}release"
VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
VERSION="${VERSION:-0.1.0}"
OUT_DIR="${OUT_DIR:-$CARGO_TARGET_DIR/release-dist}"

if [ "$SKIP_BUILD" -eq 0 ]; then
  CARGO_ARGS=(--release)
  [ -z "$TARGET_TRIPLE" ] || CARGO_ARGS+=(--target "$TARGET_TRIPLE")
  echo "==> building onesim-cli and onesim-runtime (${CARGO_ARGS[*]})" >&2
  cargo build -p onesim-cli -p onesim-runtime "${CARGO_ARGS[@]}"
fi

BIN_SRC="$REL_DIR/onesim$EXE"
LIB_SRC="$REL_DIR/$LIB_NAME"
[ -f "$BIN_SRC" ] || { echo "missing binary: $BIN_SRC" >&2; exit 1; }
[ -f "$LIB_SRC" ] || { echo "missing runtime staticlib: $LIB_SRC" >&2; exit 1; }

PKG_NAME="onesim-$VERSION-$SLUG"
STAGE_ROOT="$(mktemp -d)"
trap 'rm -rf "$STAGE_ROOT"' EXIT
STAGE="$STAGE_ROOT/$PKG_NAME"
SHARE="$STAGE/share/onesim"

mkdir -p \
  "$STAGE/bin" \
  "$SHARE/frameworks/react-native/guest" \
  "$SHARE/frameworks/swiftui/Sources" \
  "$SHARE/frameworks/compose" \
  "$SHARE/scripts" \
  "$SHARE/crates/onesim-runtime/include" \
  "$SHARE/lib"

cp "$BIN_SRC" "$STAGE/bin/onesim$EXE"
[ -n "$EXE" ] || chmod +x "$STAGE/bin/onesim$EXE"
cp "$LIB_SRC" "$SHARE/lib/$LIB_NAME"
cp "$ROOT/README.md" "$ROOT/LICENSE" "$STAGE/"
cp "$ROOT/scripts/build-swift-app.sh" "$SHARE/scripts/build-swift-app.sh"
chmod +x "$SHARE/scripts/build-swift-app.sh"
cp -R "$ROOT/crates/onesim-runtime/include/." "$SHARE/crates/onesim-runtime/include/"
cp -R "$ROOT/frameworks/swiftui/Sources/." "$SHARE/frameworks/swiftui/Sources/"
for sub in src jvm scripts; do
  mkdir -p "$SHARE/frameworks/compose/$sub"
  cp -R "$ROOT/frameworks/compose/$sub/." "$SHARE/frameworks/compose/$sub/"
done

(
  cd "$ROOT/frameworks/react-native/guest"
  tar --exclude='node_modules' --exclude='canvaskit/out' -cf - .
) | (
  cd "$SHARE/frameworks/react-native/guest"
  tar -xf -
)

if [ "$VERIFY" -eq 1 ]; then
  echo "==> verifying staged layout ($PKG_NAME)" >&2
  (cd "$STAGE_ROOT" && ONESIM_HOME="" SIMCORE_HOME="" "$STAGE/bin/onesim$EXE" --version) >&2
  for req in \
    "frameworks/react-native/guest/host.js" \
    "frameworks/swiftui/Sources/SwiftUI/Core.swift" \
    "frameworks/compose/scripts/build-app.sh" \
    "scripts/build-swift-app.sh" \
    "crates/onesim-runtime/include/simcore_runtime.h" \
    "lib/$LIB_NAME"; do
    [ -f "$SHARE/$req" ] || { echo "verification failed: missing $SHARE/$req" >&2; exit 1; }
  done
fi

mkdir -p "$OUT_DIR"
ARCHIVE="$OUT_DIR/$PKG_NAME.$ARCHIVE_EXT"
rm -f "$ARCHIVE" "$ARCHIVE.sha256"
if [ "$ARCHIVE_EXT" = "zip" ]; then
  (cd "$STAGE_ROOT" && python3 -c '
import os, sys, zipfile
root, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as zf:
    for dirpath, _, filenames in os.walk(root):
        for fn in sorted(filenames):
            full = os.path.join(dirpath, fn)
            zf.write(full, os.path.relpath(full, os.path.dirname(root)))
' "$STAGE" "$ARCHIVE")
else
  tar -C "$STAGE_ROOT" -czf "$ARCHIVE" "$PKG_NAME"
fi

if command -v sha256sum >/dev/null 2>&1; then
  (cd "$OUT_DIR" && sha256sum "$(basename "$ARCHIVE")" > "$(basename "$ARCHIVE").sha256")
else
  (cd "$OUT_DIR" && shasum -a 256 "$(basename "$ARCHIVE")" > "$(basename "$ARCHIVE").sha256")
fi

echo "packaged $ARCHIVE" >&2
echo "$ARCHIVE"
