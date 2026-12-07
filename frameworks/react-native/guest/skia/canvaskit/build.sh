#!/bin/bash
# Build OneSim's custom CanvasKit (stock bindings + onesim_bindings.cpp + Skia's SVG module).
#   SKIA_DIR  Skia checkout at 9f9e6beb751091ef69163d2b4fdcd1e711b594ac (m154, what react-native-skia 2.14
#             ships), with `git-sync-deps`, `bin/fetch-ninja` and `bin/activate-emsdk` already run.
#   OUT_DIR   where canvaskit.js + canvaskit.wasm land (default: ./out, gitignored).
# CPU-only build (no WebGL/Ganesh): the guest draws on software raster surfaces only.
# Idempotent: re-copies the binding, re-applies the BUILD.gn patch only once (marker), rebuilds incrementally.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
: "${SKIA_DIR:?set SKIA_DIR to a Skia checkout (see the header)}"
OUT_DIR="${OUT_DIR:-$HERE/out}"
CK="$SKIA_DIR/modules/canvaskit"
[ -f "$CK/compile.sh" ] || { echo "SKIA_DIR=$SKIA_DIR is not a Skia checkout" >&2; exit 1; }

# python's urllib on macOS (python.org builds) lacks a CA bundle; bin/fetch-gn needs one.
[ -z "${SSL_CERT_FILE:-}" ] && [ -f /etc/ssl/cert.pem ] && export SSL_CERT_FILE=/etc/ssl/cert.pem

cp "$HERE/onesim_bindings.cpp" "$CK/onesim_bindings.cpp"

# Patch BUILD.gn: add our source and the svg module dep (marker keeps it re-runnable).
python3 - "$CK/BUILD.gn" <<'PY'
import sys
p = sys.argv[1]
s = open(p).read()
if "# onesim" not in s:
    a = '    "canvaskit_bindings.cpp",\n  ]\n'
    assert a in s, "canvaskit sources anchor not found"
    s = s.replace(a, '    "canvaskit_bindings.cpp",\n    "onesim_bindings.cpp",  # onesim\n  ]\n', 1)
    b = 'skia_wasm_lib("canvaskit") {\n  deps = [ "../..:skia" ]\n'
    assert b in s, "canvaskit deps anchor not found"
    s = s.replace(b, 'skia_wasm_lib("canvaskit") {\n  deps = [ "../..:skia" ]\n'
                  '  deps += [  # onesim\n    "../../modules/skresources:skresources",\n    "../../modules/svg:svg",\n'
                  '    "../../modules/skshaper:skshaper",\n    "../../modules/skunicode:skunicode",\n  ]\n', 1)
    open(p, "w").write(s)
PY

# Speed build: wasm SIMD (Skia's SkVx/raster pipeline SIMD paths) and -O3 at link time (stock canvaskit links with -Oz).
# Patch gn/toolchain/wasm.gni (drop SKVX_DISABLE_SIMD) and modules/canvaskit/BUILD.gn (-Oz -> -O3); markers keep it re-runnable.
python3 - "$SKIA_DIR/gn/toolchain/wasm.gni" "$CK/BUILD.gn" <<'PY'
import sys
wasm, bg = sys.argv[1:3]
s = open(wasm).read()
if "# onesim: simd" not in s:
    a = '  "SKVX_DISABLE_SIMD",\n'
    assert a in s, "SKVX_DISABLE_SIMD anchor not found"
    open(wasm, "w").write(s.replace(a, '  # onesim: simd (SKVX_DISABLE_SIMD removed)\n', 1))
s = open(bg).read()
if "# onesim: O3" not in s:
    a = '      "-Oz",\n'
    assert a in s, "-Oz anchor not found"
    open(bg, "w").write(s.replace(a, '      "-O3",  # onesim: O3\n      "-msimd128",\n', 1))
PY

# compile.sh hardcodes skia_use_expat=false (SVG parsing needs expat, built from third_party/externals, not the system one);
# use a patched copy, same flags otherwise.
sed -e 's/^USE_EXPAT="false"/USE_EXPAT="true"/' \
    -e 's|^  is_canvaskit=true \\$|  is_canvaskit=true extra_cflags=[\\"-msimd128\\"] extra_ldflags=[\\"-msimd128\\"] \\|' \
    -e 's/^  skia_use_expat=\${USE_EXPAT} \\$/  skia_use_expat=${USE_EXPAT} skia_use_system_expat=false skia_enable_fontmgr_android=false \\/' \
    "$CK/compile.sh" > "$CK/compile_onesim.sh"
chmod +x "$CK/compile_onesim.sh"
grep -q 'skia_use_system_expat=false' "$CK/compile_onesim.sh" && grep -q 'msimd128' "$CK/compile_onesim.sh" && grep -q '^USE_EXPAT="true"' "$CK/compile_onesim.sh" || { echo "compile.sh patch failed" >&2; exit 1; }

source "$SKIA_DIR/third_party/externals/emsdk/emsdk_env.sh" >/dev/null 2>&1 || true
command -v emcc >/dev/null || { echo "emcc not found; run bin/activate-emsdk in SKIA_DIR" >&2; exit 1; }

# Release, CPU backend, speed-optimized (-O3 + wasm SIMD), everything else as in the stock full build (paragraph, skottie, pathops, rt shader, fonts, codecs).
( cd "$SKIA_DIR" && BUILD_DIR=out/canvaskit_wasm_onesim "$CK/compile_onesim.sh" cpu )

mkdir -p "$OUT_DIR"
cp "$SKIA_DIR/out/canvaskit_wasm_onesim/canvaskit.js" "$SKIA_DIR/out/canvaskit_wasm_onesim/canvaskit.wasm" "$OUT_DIR/"
ls -l "$OUT_DIR/canvaskit.js" "$OUT_DIR/canvaskit.wasm"
shasum -a 256 "$OUT_DIR/canvaskit.js" "$OUT_DIR/canvaskit.wasm"
