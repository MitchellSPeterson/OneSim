#!/usr/bin/env bash
# Usage: build-swift-app.sh <app_path> <out_exe> [root_view]
# Builds a SwiftUI app against OneSim's own `SwiftUI` module (not Apple's).
set -euo pipefail
[ $# -ge 2 ] || { echo "usage: $0 <app_path> <out_exe> [root_view]" >&2; exit 2; }
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$1"; OUT="$2"; ROOT_VIEW="${3:-}"
FW="$ROOT/frameworks/swiftui/Sources"
# System libraries the Rust staticlib needs (`cargo rustc -- --print native-static-libs`); macOS needs none extra.
case "$(uname -s)" in
  Linux) LIB_NAME="libonesim_runtime.a"; SYS=(-lgcc_s -lutil -lrt -lpthread -lm -ldl) ;;
  MINGW*|MSYS*|CYGWIN*) LIB_NAME="onesim_runtime.lib"; SYS=(-llegacy_stdio_definitions -lkernel32 -lntdll -luserenv -lws2_32 -ldbghelp) ;;
  *) LIB_NAME="libonesim_runtime.a"; SYS=() ;;
esac
LOG="$(mktemp)"; GEN=""; trap 'rm -f "$LOG"; [ -z "$GEN" ] || rm -rf "$GEN"' EXIT
fail() { echo "build failed:" >&2; cat "$LOG" >&2; exit 1; }
run() { "$@" >>"$LOG" 2>&1 || fail; }

if [ -f "$ROOT/Cargo.toml" ]; then
  TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
  CACHE="$TARGET/swiftui-cache"
  LIB="$TARGET/release/$LIB_NAME"
  mkdir -p "$CACHE"
  # 1. Rust runtime (cargo no-ops when up to date).
  run cargo build -p onesim-runtime --release --manifest-path "$ROOT/Cargo.toml"
else
  CACHE="${SIMCORE_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/onesim}/swiftui-cache"
  LIB="$ROOT/lib/$LIB_NAME"
  mkdir -p "$CACHE"
  [ -f "$LIB" ] || { echo "onesim runtime library missing at $LIB" >&2; exit 1; }
fi

# 2. SwiftUI module (rebuilt when any input is newer than the object).
if [ ! -f "$CACHE/SwiftUI.o" ] || [ -n "$(find "$FW" "$ROOT/crates/onesim-runtime/include" -type f -newer "$CACHE/SwiftUI.o" | head -1)" ]; then
  run swiftc -swift-version 5 -parse-as-library -module-name SwiftUI -O -wmo \
    -emit-module -emit-module-path "$CACHE/SwiftUI.swiftmodule" -emit-object -o "$CACHE/SwiftUI.o" \
    -I "$FW/OneSimBridge" "$FW"/SwiftUI/*.swift
fi

# 3. App sources.
SRCS=()
if [ -d "$APP" ]; then
  while IFS= read -r f; do SRCS+=("$f"); done < <(
    find "$APP" -type f -name '*.swift' \
      -not -path '*/.build/*' \
      -not -path '*/DerivedData/*' \
      -not -path '*/.git/*' \
      -not -path '*/node_modules/*' \
      -not -path '*/Tests/*' \
      -not -path '*/target/*' | LC_ALL=C sort
  )
else
  SRCS=("$APP")
fi
[ ${#SRCS[@]} -gt 0 ] && [ -e "${SRCS[0]}" ] || { echo "no .swift sources in $APP" >&2; exit 1; }
EXTRA=(); PAL=()
if ! grep -qs '^[[:space:]]*@main' "${SRCS[@]}" && ! printf '%s\n' "${SRCS[@]}" | grep -Eq '(^|/)main\.swift$'; then
  [ -n "$ROOT_VIEW" ] || { echo "no @main in sources and no root_view given" >&2; exit 1; }
  GEN="$CACHE/gen-$$"; mkdir -p "$GEN"
  printf 'import SwiftUI\n_onesimRun(%s())\n' "$ROOT_VIEW" > "$GEN/main.swift"
  EXTRA=("$GEN/main.swift")
elif grep -qs '^[[:space:]]*@main' "${SRCS[@]}"; then PAL=(-parse-as-library); fi
mkdir -p "$(dirname "$OUT")"
# `-I $CACHE` is searched before the SDK's frameworks, so `import SwiftUI` resolves to ours.
run swiftc -swift-version 5 -O ${PAL[@]+"${PAL[@]}"} -module-name OneSimApp -I "$CACHE" -I "$FW/OneSimBridge" \
  "${SRCS[@]}" ${EXTRA[@]+"${EXTRA[@]}"} "$CACHE/SwiftUI.o" "$LIB" ${SYS[@]+"${SYS[@]}"} -o "$OUT"
[ -z "${GEN:-}" ] || rm -rf "$GEN"
