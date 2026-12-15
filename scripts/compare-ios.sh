#!/usr/bin/env bash
# Render the example apps on OneSim in the same states as the iOS reference screenshots
# and build side-by-side comparisons (iOS | OneSim | diff) in target/compare/ios<version>/.
# Requires Python 3 with Pillow (dev-only).
# SIMCORE_FALLBACK=1 forces the bundled Inter + Phosphor fallbacks (inherited by every `onesim run`,
# whose host process does the rendering); the capabilities line below shows what is actually in use.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -q -p onesim-cli
printf '{"id":1,"method":"hello","params":{"protocol_version":1}}\n{"id":2,"method":"get_capabilities"}\n' | ./target/debug/onesim serve 2>/dev/null \
  | python3 -c 'import json,sys; c=json.loads(sys.stdin.readlines()[1])["result"]; print("fonts:", c["fonts"], "| symbols:", c["symbols"], "| SIMCORE_FALLBACK=" + "'"${SIMCORE_FALLBACK:-}"'")'
# SIMCORE_ONLY=swiftui|expo limits the run to one framework's states (scripts/ci-local.sh uses it).
only=${SIMCORE_ONLY:-all}
case $only in all|swiftui|expo) ;; *) echo "unknown SIMCORE_ONLY=$only (swiftui|expo)"; exit 2 ;; esac
want() { [ "$only" = all ] || [ "$only" = "$1" ]; }
# SIMCORE_SMOKE=1: a few representative states per framework (scripts/ci-local.sh fast level).
# Same fixtures and thresholds; the full run compares every state before merge.
smoke=${SIMCORE_SMOKE:-}
SMOKE_STATES=" home home-dark controls sheet todos-typed form controls-typed "
keep() { [ -z "$smoke" ] || [[ "$SMOKE_STATES" == *" $1 "* ]]; }
# Build each guest once. Every shot still starts a fresh process with its own device and appearance.
guests=$(mktemp -d)
metro=
stop_metro() {
  if [ -n "$metro" ]; then
    pkill -P "$metro" 2>/dev/null || true
    kill "$metro" 2>/dev/null || true
    metro=
  fi
}
cleanup() { stop_metro; rm -rf "$guests"; }
trap cleanup EXIT
app="$guests/showcase"
tabs="$guests/tabs"
pages="$guests/pages"
gest="$guests/gestures"
shp="$guests/shapes"
layout="$guests/layout"
typeapp="$guests/type"
linespacing="$guests/line-spacing"
controlstyling="$guests/control-styling"
listrows="$guests/list-rows"
safearea="$guests/safe-area"
anim="$guests/animation"
blurreplace="$guests/blur-replace"
controls="$guests/controls"
slider="$guests/slider"
effects="$guests/effects"
textinput="$guests/text-input"
keypads="$guests/keypads"
pickers="$guests/pickers"
navigation="$guests/navigation"
forms="$guests/forms"
refresh="$guests/refresh"
popovers="$guests/popovers"
if want swiftui; then
  scripts/build-swift-app.sh examples/swiftui-showcase "$app"
fi
if want swiftui && [ -z "$smoke" ]; then
  scripts/build-swift-app.sh examples/swiftui-tabs "$tabs"
  scripts/build-swift-app.sh examples/swiftui-pages "$pages"
  scripts/build-swift-app.sh examples/swiftui-gestures "$gest"
  scripts/build-swift-app.sh examples/swiftui-shapes "$shp"
  scripts/build-swift-app.sh examples/swiftui-layout "$layout"
  scripts/build-swift-app.sh examples/swiftui-type "$typeapp"
  scripts/build-swift-app.sh examples/swiftui-line-spacing "$linespacing"
  scripts/build-swift-app.sh examples/swiftui-control-styling "$controlstyling"
  scripts/build-swift-app.sh examples/swiftui-list-rows "$listrows"
  scripts/build-swift-app.sh examples/swiftui-safe-area "$safearea"
  scripts/build-swift-app.sh examples/swiftui-animation "$anim"
  scripts/build-swift-app.sh examples/swiftui-blur-replace "$blurreplace"
  scripts/build-swift-app.sh examples/swiftui-controls "$controls"
  scripts/build-swift-app.sh examples/swiftui-slider "$slider"
  scripts/build-swift-app.sh examples/swiftui-effects "$effects"
  scripts/build-swift-app.sh examples/swiftui-text-input "$textinput"
  scripts/build-swift-app.sh examples/swiftui-keypads "$keypads"
  scripts/build-swift-app.sh examples/swiftui-pickers "$pickers"
  scripts/build-swift-app.sh examples/swiftui-navigation "$navigation"
  scripts/build-swift-app.sh examples/swiftui-forms "$forms"
  scripts/build-swift-app.sh examples/swiftui-refresh "$refresh"
  scripts/build-swift-app.sh examples/swiftui-popovers "$popovers"
fi
# Every supported iOS release has its own reference set, captured on its pinned runtime and device
# (docs/compatibility/versions.json): 27.2 on the iPhone 18 Pro in tests/fixtures/ios27/, 26.5 on the iPhone 17 Pro
# in tests/fixtures/. Only 27.2 is gated for now (the default); SIMCORE_IOS="26.5 27.2" also checks 26.5.
rc=0
for ios in ${SIMCORE_IOS:-27.2}; do
  case $ios in
    # ll: scroll offset of the long-list-scrolled reference (a fling on 26.5, an exact drag on 27.2).
    26.5) fx=tests/fixtures dev=iphone-17-pro ll=775.66 ;;
    27.2) fx=tests/fixtures/ios27 dev=iphone-18-pro ll=687.67 ;;
    *) echo "unknown iOS $ios"; exit 2 ;;
  esac
  base=(--ios "$ios" --device "$dev")
  out=target/compare/ios$ios${smoke:+-smoke}; [ -z "$smoke" ] || rm -rf "$out"; mkdir -p "$out/onesim"
  echo "==== iOS $ios ($dev, $fx)"
  export SIMCORE_COMPARE_IOS=$ios
  if want swiftui; then
    shot() { local name=$1; shift; keep "$name" || return 0; ./target/debug/onesim run "$app" "${base[@]}" --settle "$@" --screenshot "$out/onesim/$name.png" >/dev/null; }
    shot home
    shot typography       --click Typography
    shot shapes           --click Shapes
    shot todos            --click Todos
    shot todos-toggled    --click Todos --click "Ship the SwiftUI subset"
    shot todos-typed      --click Todos --click "Ship the SwiftUI subset" --click "New todo" --type "Buy milk"
    shot controls         --click Controls
    shot controls-changed --click Controls --click Notifications --click More --click More
    shot alert            --click Controls --click "Show alert"
    shot alert-dark       --dark --click Controls --click "Show alert"
    shot sheet            --click Controls --click "Show sheet"
    shot sheet-dark       --dark --click Controls --click "Show sheet"
    shot sheet-medium      --click Controls --click "Show half sheet"
    shot sheet-medium-dark --dark --click Controls --click "Show half sheet"
    shot sheet-nested      --click Controls --click "Show half sheet" --click "Open another"
    shot sheet-nested-dark --dark --click Controls --click "Show half sheet" --click "Open another"
    shot dialog            --click Controls --click "Show dialog"
    shot dialog-dark       --dark --click Controls --click "Show dialog"
    shot cover             --click Controls --click "Show cover"
    shot cover-dark        --dark --click Controls --click "Show cover"
    shot home-dark        --dark
    shot symbols          --click Symbols
    shot symbols-dark     --click Symbols --dark
    shot keyboard-shift   --click Todos --click "New todo"
    shot keyboard-dark    --dark --click Todos --click "New todo" --type "Buy milk"
    shot glass            --click Glass
    shot glass-dark       --dark --click Glass
    shot glass-pressed    --click Glass --click "Glass 0"
    shot typography-scrolled      --dynamic-type accessibility5 --click Typography --scroll 200,500,0,40
    shot typography-scrolled-dark --dynamic-type accessibility5 --dark --click Typography --scroll 200,500,0,40
    shot long-list           --click "Long list"
    shot long-list-collapsed --click "Long list" --scroll 200,500,0,52
    shot long-list-scrolled  --click "Long list" --scroll 200,500,0,$ll
    shot form         --click Form
    shot form-dark    --dark --click Form
    shot form-menu    --click Form --click Flavor
    shot form-changed --click Form --click Flavor --click Chocolate --click Large --drag 170,552,300,0
    python3 scripts/compare_ios.py $fx/showcase-ios "$out/onesim" "$out" || rc=1
  fi
  if want swiftui && [ -z "$smoke" ]; then
    # SwiftUI TabView: tests/fixtures/swiftui-tabs-ios (see its README). Tab items by point: Home 115,822, Counter 201,822, Settings 287,822.
    tout=$out/swiftui-tabs; mkdir -p "$tout/onesim"
    tshot() { local name=$1; shift; ./target/debug/onesim run "$tabs" "${base[@]}" --settle "$@" --screenshot "$tout/onesim/$name.png" >/dev/null; }
    tshot tabs-home
    tshot tabs-home-dark     --dark
    tshot tabs-second        --click 201,822 --click Increment
    tshot tabs-pushed        --click Apple
    tshot tabs-settings-dark --dark --click 287,822
    echo "== SwiftUI TabView (swiftui-tabs, iOS $ios)"
    python3 scripts/compare_ios.py $fx/swiftui-tabs-ios "$tout/onesim" "$tout" || rc=1

    pout=$out/swiftui-pages; mkdir -p "$pout/onesim"
    pfx=$fx/swiftui-pages-ios
    pshot() {
      local name=$1; shift
      ./target/debug/onesim run "$pages" "${base[@]}" --settle "$@" --screenshot "$pout/onesim/$name.png" >/dev/null
      if [ ! -f "$pfx/$name.png" ]; then echo "Missing iOS reference: $pfx/$name.png" >&2; rc=1; fi
    }
    pshot pages-first
    pshot pages-programmatic --click Next
    pshot pages-swiped       --click Next --drag 315,430,-250,0
    pshot pages-inbox        --click Inbox
    echo "== SwiftUI page TabView (swiftui-pages, iOS $ios)"
    python3 scripts/compare_ios.py "$pfx" "$pout/onesim" "$pout" || rc=1
    # SwiftUI gestures: tests/fixtures/swiftui-gestures-ios (see its README). Targets by label.
    gout=$out/swiftui-gestures; mkdir -p "$gout/onesim"
    gshot() { local name=$1; shift; ./target/debug/onesim run "$gest" "${base[@]}" --settle "$@" --screenshot "$gout/onesim/$name.png" >/dev/null; }
    gshot gestures
    gshot gestures-dark          --dark
    gshot gestures-dragged       --drag "Drag me,100,0"
    gshot gestures-long-pressed  --long-press Hold
    gshot gestures-double-tapped --double-click Double-tap
    gshot gestures-pinched       --pinch "Pinch or rotate,1.5"
    echo "== SwiftUI gestures (swiftui-gestures, iOS $ios)"
    python3 scripts/compare_ios.py $fx/swiftui-gestures-ios "$gout/onesim" "$gout" || rc=1
    # SwiftUI shapes & paths: tests/fixtures/swiftui-shapes-ios (see its README).
    sout=$out/swiftui-shapes; mkdir -p "$sout/onesim"
    sshot() { local name=$1; shift; ./target/debug/onesim run "$shp" "${base[@]}" --settle "$@" --screenshot "$sout/onesim/$name.png" >/dev/null; }
    sshot shapes
    sshot shapes-dark --dark
    echo "== SwiftUI shapes (swiftui-shapes, iOS $ios)"
    python3 scripts/compare_ios.py $fx/swiftui-shapes-ios "$sout/onesim" "$sout" || rc=1
    # SwiftUI layout: tests/fixtures/swiftui-layout-ios (see its README). Pages are 320pt; --scroll does not tick.
    lout=$out/swiftui-layout; mkdir -p "$lout/onesim"
    lshot() { local name=$1; shift; ./target/debug/onesim run "$layout" "${base[@]}" --settle "$@" --screenshot "$lout/onesim/$name.png" >/dev/null; }
    lshot layout
    lshot layout-dark --dark
    lshot layout-paged --scroll 201,658,320,0
    echo "== SwiftUI layout (swiftui-layout, iOS $ios)"
    python3 scripts/compare_ios.py $fx/swiftui-layout-ios "$lout/onesim" "$lout" || rc=1
    # SwiftUI type: tests/fixtures/swiftui-type-ios (see its README).
    yout=$out/swiftui-type; mkdir -p "$yout/onesim"
    yshot() { local name=$1; shift; ./target/debug/onesim run "$typeapp" "${base[@]}" --settle "$@" --screenshot "$yout/onesim/$name.png" >/dev/null; }
    yshot type
    yshot type-dark --dark
    echo "== SwiftUI type (swiftui-type, iOS $ios)"
    python3 scripts/compare_ios.py $fx/swiftui-type-ios "$yout/onesim" "$yout" || rc=1
    # SwiftUI line spacing: the default, modifier, and environment override share one reference.
    lsout=$out/swiftui-line-spacing; mkdir -p "$lsout/onesim"
    lsshot() { local name=$1; ./target/debug/onesim run "$linespacing" "${base[@]}" --settle --screenshot "$lsout/onesim/$name.png" >/dev/null; }
    lsshot line-spacing
    echo "== SwiftUI line spacing (iOS $ios)"
    python3 scripts/compare_ios.py "$fx/swiftui-line-spacing-ios" "$lsout/onesim" "$lsout" || rc=1
    # SwiftUI control styling: tests/fixtures/swiftui-control-styling-ios (see its README). One page per state.
    csout=$out/swiftui-control-styling; mkdir -p "$csout/onesim"
    csshot() { local name=$1; shift; ./target/debug/onesim run "$controlstyling" "${base[@]}" --settle "$@" --screenshot "$csout/onesim/$name.png" >/dev/null; }
    csshot labels
    csshot sizes  --click Sizes
    csshot redact --click Redact
    csshot dark   --click Dark
    echo "== SwiftUI control styling (iOS $ios)"
    python3 scripts/compare_ios.py "$fx/swiftui-control-styling-ios" "$csout/onesim" "$csout" || rc=1
    # SwiftUI list row and section modifiers (tests/fixtures/ios27/swiftui-list-rows-ios/README.md).
    lrout=$out/swiftui-list-rows; mkdir -p "$lrout/onesim"
    lrshot() { local name=$1; shift; ./target/debug/onesim run "$listrows" "${base[@]}" --settle "$@" --screenshot "$lrout/onesim/$name.png" >/dev/null; }
    if [ ! -d "$fx/swiftui-list-rows-ios" ]; then
      echo "Missing iOS $ios list-rows references: $fx/swiftui-list-rows-ios" >&2
      rc=1
    else
      lrshot rows        --click Rows
      lrshot separators  --click Separators
      lrshot plain       --click Plain
      lrshot spacing     --click Spacing
      lrshot tall        --click Tall
      lrshot short       --click Short
      lrshot edit-active --click Edit --click Edit --wait 1000
      echo "== SwiftUI list rows (iOS $ios)"
      python3 scripts/compare_ios.py "$fx/swiftui-list-rows-ios" "$lrout/onesim" "$lrout" || rc=1
    fi
    # SwiftUI safe area, layout and hit-testing modifiers: tests/fixtures/swiftui-safe-area-ios (see its README).
    saout=$out/swiftui-safe-area; mkdir -p "$saout/onesim"
    sashot() { local name=$1; shift; ./target/debug/onesim run "$safearea" "${base[@]}" --settle "$@" --screenshot "$saout/onesim/$name.png" >/dev/null; }
    sashot safe-ignore      --click Ignore
    sashot safe-insets      --click Insets
    sashot safe-inset-sides --click "Inset sides"
    sashot safe-padding     --click Padding
    sashot safe-layout      --click Layout
    sashot safe-spaces      --click Spaces
    echo "== SwiftUI safe area and layout modifiers (iOS $ios)"
    python3 scripts/compare_ios.py "$fx/swiftui-safe-area-ios" "$saout/onesim" "$saout" || rc=1
    # SwiftUI animation: tests/fixtures/swiftui-animation-ios (see its README). --wait 600 settles all spring/ease animations.
    aout=$out/swiftui-animation; mkdir -p "$aout/onesim"
    ashot() { local name=$1; shift; ./target/debug/onesim run "$anim" "${base[@]}" "$@" --screenshot "$aout/onesim/$name.png" >/dev/null; }
    ashot animation
    ashot animation-dark   --dark
    ashot animation-active --click Beta --click "Toggle Card" --click Increment --wait 600
    echo "== SwiftUI animation (swiftui-animation, iOS $ios)"
    python3 scripts/compare_ios.py $fx/swiftui-animation-ios "$aout/onesim" "$aout" || rc=1
    if [[ $ios == 27.2 ]]; then
      bout=$out/swiftui-blur-replace; mkdir -p "$bout/onesim"
      bshot() { local name=$1; shift; ./target/debug/onesim run "$blurreplace" "${base[@]}" "$@" --screenshot "$bout/onesim/$name.png" >/dev/null; }
      bshot blur-replace --dark --click "Replace cards" --wait 4600
      echo "== SwiftUI blur replacement (iOS $ios)"
      python3 scripts/compare_ios.py "$fx/swiftui-blur-replace-ios" "$bout/onesim" "$bout" || rc=1
      sout=$out/swiftui-slider; mkdir -p "$sout/onesim"
      slshot() { local name=$1; shift; ./target/debug/onesim run "$slider" "${base[@]}" "$@" --screenshot "$sout/onesim/$name.png" >/dev/null; }
      slshot slider
      slshot slider-dark --dark
      echo "== SwiftUI slider (iOS $ios)"
      python3 scripts/compare_ios.py "$fx/swiftui-slider-ios" "$sout/onesim" "$sout" || rc=1
    fi
    # SwiftUI controls: tests/fixtures/swiftui-controls-ios (see its README). Targets by label, picker rows by point.
    cout=$out/swiftui-controls; mkdir -p "$cout/onesim"
    cshot() { local name=$1; shift; ./target/debug/onesim run "$controls" "${base[@]}" --settle "$@" --screenshot "$cout/onesim/$name.png" >/dev/null; }
    cshot controls
    cshot controls-dark     --dark
    cshot controls-menu     --long-press Actions
    if [[ $ios == 27.2 ]]; then
      cshot controls-menu-primary --click Actions
    fi
    cshot controls-changed  --click Bold --click "I agree" --click "Pill 0"
    cshot pickers           --click Pickers
    cshot pickers-dark      --dark --click Pickers
    cshot pickers-pushed    --click Pickers --click Size
    cshot pickers-changed   --click Pickers --click Green --click Star --click 10:00
    cshot indicators        --click Indicators
    cshot indicators-dark   --dark --click Indicators
    echo "== SwiftUI controls (swiftui-controls, iOS $ios)"
    python3 scripts/compare_ios.py $fx/swiftui-controls-ios "$cout/onesim" "$cout" || rc=1
    eout=$out/swiftui-effects; mkdir -p "$eout/onesim"
    eshot() {
      local name=$1; shift
      ./target/debug/onesim run "$effects" "${base[@]}" "$@" --screenshot "$eout/onesim/$name.png" >/dev/null
      if [ ! -f "$fx/swiftui-effects-ios/$name.png" ]; then echo "Missing iOS reference: $fx/swiftui-effects-ios/$name.png" >&2; rc=1; fi
    }
    eshot effects
    eshot effects-dark --dark
    echo "== SwiftUI gradients, Canvas and visual effects (iOS $ios)"
    python3 scripts/compare_ios.py "$fx/swiftui-effects-ios" "$eout/onesim" "$eout" || rc=1

    iout=$out/swiftui-text-input; mkdir -p "$iout/onesim"
    ishot() {
      local guest=$1 name=$2; shift 2
      ./target/debug/onesim run "$guest" "${base[@]}" --settle "$@" --screenshot "$iout/onesim/$name.png" >/dev/null
      if [ ! -f "$fx/swiftui-text-input-ios/$name.png" ]; then echo "Missing iOS reference: $fx/swiftui-text-input-ios/$name.png" >&2; rc=1; fi
    }
    ishot "$textinput" text-input
    ishot "$textinput" text-input-focused --click "Full name"
    ishot "$keypads" keypad-number --click Number
    ishot "$keypads" keypad-decimal --click Decimal
    ishot "$keypads" keypad-phone --click Phone
    ishot "$keypads" keypad-phone-symbols --click Phone --click '+*#'
    echo "== SwiftUI text input (iOS $ios)"
    python3 scripts/compare_ios.py "$fx/swiftui-text-input-ios" "$iout/onesim" "$iout" || rc=1
    # Date and color pickers. Each recipe must have an Apple SwiftUI reference.
    pkout=$out/swiftui-pickers
    pkfx=$fx/swiftui-pickers-ios
    mkdir -p "$pkout/onesim"
    pshot() {
      local name=$1
      shift
      if [ ! -f "$pkfx/$name.png" ]; then
        echo "Missing iOS $ios picker reference: $pkfx/$name.png" >&2
        rc=1
        return
      fi
      ./target/debug/onesim run "$pickers" "${base[@]}" --settle "$@" --screenshot "$pkout/onesim/$name.png" >/dev/null
    }
    pshot pickers
    pshot pickers-date --click 213,241
    pshot pickers-time --click 322,241
    pshot graphical    --click Graphical
    pshot wheel        --click Wheel
    pshot multi        --click Multiple
    pshot colors       --click 352,492
    echo "== SwiftUI date and color pickers (iOS $ios)"
    python3 scripts/compare_ios.py "$pkfx" "$pkout/onesim" "$pkout" || rc=1
    nout=$out/swiftui-navigation
    nfx=$fx/swiftui-navigation-ios
    mkdir -p "$nout/onesim"
    nshot() {
      local name=$1
      shift
      if [ ! -f "$nfx/$name.png" ]; then
        echo "Missing iOS $ios navigation reference: $nfx/$name.png" >&2
        rc=1
        return
      fi
      ./target/debug/onesim run "$navigation" "${base[@]}" --settle "$@" --screenshot "$nout/onesim/$name.png" >/dev/null
    }
    nshot library
    nshot detail --click About
    nshot detail-menu --click About --click 188,84
    nshot legacy --click Legacy
    nshot search --click Search
    nshot search-active --click Search --click 100,138
    echo "== SwiftUI navigation (iOS $ios)"
    python3 scripts/compare_ios.py "$nfx" "$nout/onesim" "$nout" || rc=1
    # Popovers, context menus, presentation styling, ShareLink and PasteButton (tests/fixtures/ios27/swiftui-popovers-ios/README.md).
    pvout=$out/swiftui-popovers
    pvfx=$fx/swiftui-popovers-ios
    mkdir -p "$pvout/onesim"
    pvshot() {
      local name=$1
      shift
      if [ ! -f "$pvfx/$name.png" ]; then
        echo "Missing iOS $ios popovers reference: $pvfx/$name.png" >&2
        rc=1
        return
      fi
      ./target/debug/onesim run "$popovers" "${base[@]}" --settle "$@" --screenshot "$pvout/onesim/$name.png" >/dev/null
    }
    pvshot popovers
    pvshot popovers-dark       --dark
    pvshot popover-sheet       --click "Popover as sheet"
    pvshot popover-bubble      --click "Popover bubble"
    pvshot popover-bubble-dark --dark --click "Popover bubble"
    pvshot styled-sheet        --click "Styled sheet"
    pvshot context-menu        --long-press "Hold for menu"
    pvshot context-menu-dark   --dark --long-press "Hold for menu"
    pvshot context-preview     --long-press "Hold for preview"
    pvshot share               --click "Share…"
    pvshot share-link          --click "Share link"
    pvshot pasted              --pasteboard "Copied text" --click Paste
    echo "== SwiftUI popovers (iOS $ios)"
    python3 scripts/compare_ios.py "$pvfx" "$pvout/onesim" "$pvout" || rc=1
    # Forms and containers (tests/fixtures/ios27/swiftui-forms-ios/README.md). Screens below the fold are reached
    # after a scroll; toggles and swipes animate, so those states wait for them to settle.
    fmout=$out/swiftui-forms
    fmfx=$fx/swiftui-forms-ios
    mkdir -p "$fmout/onesim"
    fshot() {
      local name=$1
      shift
      if [ ! -f "$fmfx/$name.png" ]; then
        echo "Missing iOS $ios forms reference: $fmfx/$name.png" >&2
        rc=1
        return
      fi
      ./target/debug/onesim run "$forms" "${base[@]}" --settle "$@" --screenshot "$fmout/onesim/$name.png" >/dev/null
    }
    down=(--scroll 200,500,0,400)
    fshot forms
    fshot forms-dark       --dark
    fshot forms-expanded   --click Advanced --wait 1000
    fshot grouped          --click Grouped
    fshot plain            --click Plain
    fshot inset            --click Inset
    fshot sidebar          --click Sidebar
    fshot sidebar-dark     --dark --click Sidebar
    fshot sidebar-expanded --click Sidebar --click 200,298 --wait 1000
    fshot boxes            --click Boxes
    fshot boxes-dark       --dark --click Boxes
    fshot columns          "${down[@]}" --click Columns
    fshot empty            "${down[@]}" --click Empty
    fshot empty-search     "${down[@]}" --click Empty --click Search
    fshot outline          "${down[@]}" --click Outline
    fshot outline-expanded "${down[@]}" --click Outline --click Documents --wait 1000
    fshot edit             "${down[@]}" --click Edit
    fshot edit-active      "${down[@]}" --click Edit --click Edit --wait 1000
    fshot edit-delete      "${down[@]}" --click Edit --click Edit --wait 1000 --click 47,177 --wait 1000
    fshot swipe-trailing   "${down[@]}" --click Swipe --drag 300,177,-150,0
    fshot swipe-leading    "${down[@]}" --click Swipe --drag 100,177,100,0
    fshot table            "${down[@]}" --click Table
    echo "== SwiftUI forms and containers (iOS $ios)"
    python3 scripts/compare_ios.py "$fmfx" "$fmout/onesim" "$fmout" || rc=1

    refreshout=$out/swiftui-refresh
    refreshfx=$fx/swiftui-refresh-ios
    mkdir -p "$refreshout/onesim"
    refreshshot() {
      local name=$1
      shift
      if [ ! -f "$refreshfx/$name.png" ]; then
        echo "Missing iOS $ios refresh reference: $refreshfx/$name.png" >&2
        rc=1
        return
      fi
      ./target/debug/onesim run "$refresh" "${base[@]}" --settle "$@" --screenshot "$refreshout/onesim/$name.png" >/dev/null
    }
    refreshshot idle
    refreshshot refreshing --drag 201,130,0,690
    echo "== SwiftUI pull to refresh (iOS $ios)"
    python3 scripts/compare_ios.py "$refreshfx" "$refreshout/onesim" "$refreshout" || rc=1
  fi
  # React Native / Expo showcase: tests/fixtures/rn-showcase-ios (see its README). Needs node + `npm install` in the example.
  if want expo; then
    rn=examples/expo-showcase
    if [ -d "$rn/node_modules" ] && command -v npx >/dev/null; then
      rnout=$out/rn; mkdir -p "$rnout/onesim"
      port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
      (cd "$rn" && CI=1 exec npx expo start --port "$port" >"../../$rnout/metro.log" 2>&1) &
      metro=$!
      for _ in $(seq 60); do curl -sf "http://localhost:$port/status" >/dev/null 2>&1 && break; sleep 1; done
      rnshot() { local name=$1; shift; keep "$name" || return 0; ./target/debug/onesim expo --url "http://localhost:$port" "${base[@]}" --settle "$@" --screenshot "$rnout/onesim/$name.png" >/dev/null || echo "onesim expo failed: $name"; }
      rnshot home
      rnshot layout           --click Layout
      rnshot text             --click Text
      rnshot controls         --click Controls
      rnshot controls-changed --click Controls --click Increment --click Increment --click Alpha
      rnshot controls-typed   --click Controls --click "Type here" --type Hello
      rnshot scroll           --click Scroll
      rnshot scroll-scrolled  --click Scroll --click Jump
      rnshot image            --click Image
      rnshot home-dark        --dark
      rnshot alert            --click Controls --click Count
      rnshot alert-dark       --dark --click Controls --click Count
      rnshot keyboard-avoiding      --click Showcase --click Message --type Hello
      rnshot keyboard-avoiding-dark --dark --click Showcase --click Message --type Hello
      rnshot visuals             --click Visuals
      rnshot visuals-dark        --dark --click Visuals
      if [[ $ios == 27.2 ]]; then
        rnshot status-bar-dark-content  --click Visuals --click "Status Bar"
        rnshot status-bar-light-content --click Visuals --click "Status Bar" --click "Light Content"
        rnshot status-bar-hidden        --click Visuals --click "Status Bar" --click Hidden
      fi
      rnshot refresh-pulled      --click Refresh --scroll 200,300,0,-150
      rnshot refresh-pulled-dark --dark --click Refresh --scroll 200,300,0,-150
      echo "== React Native (expo-showcase, iOS $ios)"
      python3 scripts/compare_ios.py $fx/rn-showcase-ios "$rnout/onesim" "$rnout" || rc=1
      stop_metro
    else
      echo "== skipping React Native comparison (run npm install in $rn, needs node)"
    fi
    # Expo Router: tests/fixtures/rn-router-ios (see its README). One Metro per app; each group compares only the states it rendered.
    rr_group() { # app-dir label states-fn [fixtures]; states are produced by the rr_states_* function named by $3
      local app=$1 label=$2 o=$out/$2 fixtures=${4:-rn-router-ios}
      if ! { [ -d "$app/node_modules" ] && command -v npx >/dev/null; }; then echo "== skipping $label comparison (run npm install in $app, needs node)"; return; fi
      rm -rf "$o"; mkdir -p "$o/onesim"
      local pt; pt=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
      (cd "$app" && CI=1 exec npx expo start --port "$pt" >"../../$o/metro.log" 2>&1) &
      local m=$!
      for _ in $(seq 60); do curl -sf "http://localhost:$pt/status" >/dev/null 2>&1 && break; sleep 1; done
      rrshot() { local n=$1; shift; ./target/debug/onesim expo --url "http://localhost:$pt" "${base[@]}" "$@" --screenshot "$o/onesim/$n.png" >/dev/null || echo "onesim expo failed: $n"; }
      "$3"
      pkill -P $m 2>/dev/null; kill $m 2>/dev/null
      echo "== Expo ($label, iOS $ios)"
      python3 scripts/compare_ios.py "$fx/$fixtures" "$o/onesim" "$o" || rc=1
    }
    rr_states_tabs() {
      rrshot tabs-home             --wait 700 # AnimatedIcon + AnimatedSplashOverlay finish their 600 ms launch entering Keyframes
      rrshot tabs-explore          --settle --click 244,822
      rrshot tabs-explore-expanded --click 244,822 --click 100,389 --wait 300 # the reference shows the settled 200 ms FadeIn; without --wait a shot shows its first frame (session clock, as SwiftUI)
      rrshot tabs-home-dark        --wait 700 --dark
      rrshot tabs-explore-dark     --settle --dark --click 244,822
    }
    rr_states_stack() {
      rrshot stack-list        --settle
      rrshot stack-detail      --settle --click 200,192
      rrshot stack-back        --settle --click 200,192 --click 64,84
      rrshot stack-detail-dark --settle --dark --click 200,192
    }
    # examples/expo-apis: tests/fixtures/rn-apis-ios (see its README). LayoutAnimation is shown settled (--wait).
    rr_states_apis() {
      rrshot home               --settle
      rrshot home-dark          --settle --dark
      rrshot layout-expanded    --click Layout --click Toggle --wait 1000
      rrshot actionsheet        --settle --click Sheet --click "Show sheet"
      rrshot actionsheet-dark   --settle --dark --click Sheet --click Share --click 200,400 --click "Show sheet"
      rrshot actionsheet-picked --settle --click Sheet --click "Show sheet" --click "Save to Files"
      rrshot actionsheet-anchored --settle --click Sheet --click "Show sheet" --click "Save to Files" --click Anchored
      rrshot share              --settle --click Sheet --click "Show sheet" --click Cancel --click Share
      rrshot share-dark         --settle --dark --click Sheet --click Share
      rrshot images             --settle --click Images
      rrshot images-dark        --settle --dark --click Images
      rrshot fonts              --settle --click Fonts
      rrshot fonts-dark         --settle --dark --click Fonts
    }
    rr_states_media() {
      rrshot home
      rrshot home-dark       --dark
      if [ "$ios" = 27.2 ]; then
        rrshot favorite-videos --click "Find favorite videos" --wait 600
      fi
    }
    [ -z "$smoke" ] || continue
    rr_states_communication() {
      rrshot home
      rrshot home-dark --dark
      rrshot mail-unavailable --click Mail --click Availability
      rrshot sms-unavailable --click SMS --click Availability
      rrshot contacts-record --click Contacts --click Request --click Continue --click "Allow Full Access" --click "Test contact"
      rrshot calendar-event --click Calendar --click Request --click Allow --click "Test event"
      rrshot speech-done --click Speech --click Speak --wait 3000
      rrshot print-file --click Print --click "To file" --wait 500
    }
    rr_group examples/expo-communication communication rr_states_communication rn-communication-ios
    # examples/expo-skia: tests/fixtures/ios27/rn-skia-ios (see its README). Needs npm ci --prefix frameworks/react-native/guest/skia
    # and frameworks/react-native/guest/skia/canvaskit/fetch.sh.
    rr_states_skia() {
      rrshot shapes
      rrshot paths       --click Paths
      rrshot paint       --click Paint
      rrshot text        --click Text --wait 500 # useFont loads its file first
      rrshot images      --click Images --wait 500 # useImage decodes the asset first
      rrshot gradients   --click Gradients
      rrshot shaders     --click Shaders
      rrshot filters     --click Filters --wait 500
      rrshot effects     --click Effects
      rrshot paragraph   --click Paragraph --wait 500 # useFonts loads its file first
      rrshot svg         --click SVG
      rrshot snapshot    --click Snapshot --wait 1500 # makeImageSnapshot runs 1 s after mount (after the host laid the canvas out)
      rrshot canvas-dark --dark
      # Reanimated-driven values, settled (OneSim's frames on the way: skia.test.mjs / run-skia.mjs)
      rrshot timing      --click Timing --wait 1000
      rrshot clock       --click Clock --wait 1500
      rrshot gesture     --click Gesture --click 288,386 --wait 500 # tap: the circle moves there and turns pink
      rrshot textures    --click Textures --wait 1000 # the play-once GIF ends on its last frame
      rrshot atlas       --click Atlas --wait 1000 # useImage, and the RSXform buffer's 600 ms timing
      rrshot vertices    --click Vertices --wait 1000 # useImage decodes the texture first
      rrshot skottie     --click Skottie --wait 2500 # the clock-driven Skottie frame stops at frame 59 (about 2 s)
      rrshot viewshot    --click ViewShot --wait 1500 # makeImageFromView runs 1 s after mount
    }
    [ ! -d "$fx/rn-skia-ios" ] || rr_group examples/expo-skia skia rr_states_skia rn-skia-ios # iOS 27.2 only so far
    # examples/expo-svg: tests/fixtures/ios27/rn-svg-ios (see its README). XML waits for SvgUri's fetch.
    rr_states_svg() {
      rrshot shapes
      rrshot stroke        --click Stroke
      rrshot viewbox       --click ViewBox
      rrshot transform     --click Transform
      rrshot gradient      --click Gradient
      rrshot clip          --click Clip
      rrshot text          --click Text
      rrshot defs          --click Defs
      rrshot filter        --click Filter
      rrshot xml           --click XML --wait 1500
      rrshot icons         --click Icons
      rrshot icons-dark    --dark --click Icons
      rrshot touch         --click Touch
      rrshot touch-pressed --click Touch --click 114,267 --click 274,267 --click 114,407
    }
    [ ! -d "$fx/rn-svg-ios" ] || rr_group examples/expo-svg svg rr_states_svg rn-svg-ios # iOS 27.2 only so far
    # NativeWind v4 (react-native-css-interop) and v5 (react-native-css): tests/fixtures/ios27/rn-nativewind-ios (see its README).
    # Light, dark, the app's own Appearance.setColorScheme toggle and a settled transition-all, per major version.
    nw_states() {
      rrshot "$1-home"
      rrshot "$1-home-dark" --dark
      rrshot "$1-theme-dark" --click "Theme: light"
      rrshot "$1-transition" --click Transition --wait 1000
    }
    rr_states_nativewind_v4() { nw_states v4; }
    rr_states_nativewind_v5() { nw_states v5; }
    if [ "$ios" = 27.2 ]; then
      rr_group examples/expo-nativewind-v4 nativewind-v4 rr_states_nativewind_v4 rn-nativewind-ios
      rr_group examples/expo-nativewind-v5 nativewind-v5 rr_states_nativewind_v5 rn-nativewind-ios
    fi
    rr_states_notifications() {
      rrshot home
      rrshot scheduled --click Request --click Allow --click Schedule --wait 300
      rrshot category --click Category --wait 300
    }
    rr_states_web_share() {
      rrshot home --settle
      rrshot browser-cancel --settle --click 'Open browser' --click Done
      rrshot auth-cancel --settle --click 'Sign in' --wait 300 --click Cancel
      rrshot file-share --settle --click 'Share file'
      rrshot file-closed --settle --click 'Share file' --click 200,120
      rrshot message-copied --settle --click 'Share message' --click Copy
    }
    rr_group examples/expo-web-share web-share rr_states_web_share rn-web-share-ios
    rr_group examples/expo-notifications notifications rr_states_notifications rn-notifications-ios
    rr_states_playback() {
      playback_shot() {
        local state=$1; shift
        python3 frameworks/react-native/guest/capture-playback.py "http://localhost:$pt" "$ios" "$dev" \
          "$o/onesim/$state.png" "$@" || rc=1
      }
      playback_shot audio-loaded Audio contain light initial
      playback_shot audio-seeked Audio contain light seek
      playback_shot video-first-frame Video contain light initial
      playback_shot video-seek-2s Video contain light seek
      playback_shot video-cover Video cover light initial
      playback_shot video-fill Video fill light initial
      playback_shot video-dark Video contain dark initial
      for state in audio-loaded audio-seeked video-first-frame video-seek-2s video-cover video-fill video-dark; do
        if ! [[ -s "$o/onesim/$state.png" && -s "$fx/$fixtures/$state.png" ]]; then echo "missing playback state $state"; rc=1; fi
      done
    }
    rr_group examples/expo-playback playback rr_states_playback rn-playback-ios
    rr_group examples/expo-apis apis rr_states_apis rn-apis-ios
    rr_group examples/expo-media media rr_states_media rn-media-ios
    rr_group examples/expo-default tabs rr_states_tabs
    rr_group examples/expo-router-stack stack rr_states_stack
    if [ -d examples/expo-ui/node_modules ]; then
      scripts/compare-expo-ui.sh "$ios" || rc=1
    fi
  fi
  # Per-device chrome: tests/fixtures/devices/<slug>/{home,keyboard-shift}.png (see its README).
  for d in $fx/devices/*/; do
    { [ -d "$d" ] && want swiftui && [ -z "$smoke" ]; } || continue
    slug=$(basename "$d"); dd="$out/devices/$slug"; mkdir -p "$dd/onesim"
    ./target/debug/onesim run "$app" --ios "$ios" --device "$slug" --screenshot "$dd/onesim/home.png" >/dev/null
    ./target/debug/onesim run "$app" --ios "$ios" --device "$slug" --settle --click Todos --click "New todo" --screenshot "$dd/onesim/keyboard-shift.png" >/dev/null
    echo "== $slug (iOS $ios)"; python3 scripts/compare_ios.py "$d" "$dd/onesim" "$dd" || rc=1
  done
done
exit $rc
