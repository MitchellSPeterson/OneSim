# shellcheck shell=bash
# Sourced by the web parity scripts (compare-web*.sh).
# prepare_compare OUT: build the CLI and recreate OUT/{native,web}.
prepare_compare() {
  cargo build -q -p onesim-cli
  rm -rf "$1"
  mkdir -p "$1/native" "$1/web"
}
# diff_compare OUT: native is the reference; every state must stay under 2% (never loosen it).
diff_compare() {
  SIMCORE_MAX_DIFF=2.0 python3 scripts/compare_ios.py "$1/native" "$1/web" "$1"
}
