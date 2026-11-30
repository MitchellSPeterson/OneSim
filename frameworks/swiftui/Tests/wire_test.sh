#!/usr/bin/env bash
# Builds the examples and drives them over guest wire B. Exit 0 = pass.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
OUT="$(mktemp -d)"; trap 'rm -rf "$OUT"' EXIT
# name|source|root view; this order is the python argv order
APPS=(
  "counter|$ROOT/examples/swiftui-counter/CounterView.swift|CounterView"
  "entry|$ROOT/examples/swiftui-app-entry|"
  "showcase|$ROOT/examples/swiftui-showcase|"
  "dataflow|$ROOT/examples/swiftui-dataflow|"
  "presentation|$ROOT/examples/swiftui-presentation|"
  "tabs|$ROOT/examples/swiftui-tabs|"
  "tabsmodern|$HERE/TabsModern.swift|TabsModern"
  "gesturelab|$HERE/GestureLab.swift|GestureLab"
  "layoutlab|$HERE/LayoutLab.swift|LayoutLab"
  "shapelab|$HERE/ShapeLab.swift|ShapeLab"
  "typelab|$HERE/TypeLab.swift|"
  "animlab|$HERE/AnimationLab.swift|AnimationLab"
  "statelab|$HERE/StateLab.swift|StateLab"
  "controllab|$HERE/ControlLab.swift|ControlLab"
  "pages|$ROOT/examples/swiftui-pages|"
  "effectslab|$HERE/EffectsLab.swift|EffectsLab"
  "textinputlab|$HERE/TextInputLab.swift|TextInputLab"
  "pickers|$ROOT/examples/swiftui-pickers|"
  "pickerlab|$HERE/PickerLab.swift|PickerLab"
  "navigation|$ROOT/examples/swiftui-navigation|"
  "navigationlab|$HERE/NavigationLab.swift|NavigationLab"
  "formlab|$HERE/FormLab.swift|FormLab"
  "forms|$ROOT/examples/swiftui-forms|"
  "accessibilitylab|$HERE/AccessibilityLab.swift|AccessibilityLab"
  "scenelab|$HERE/SceneLab.swift|"
  "scenedatalab|$HERE/SceneDataLab.swift|"
  "sceneoptlab|$HERE/SceneOptLab.swift|"
  "presentationlab|$HERE/PresentationLab.swift|PresentationLab"
)
"$ROOT/scripts/build-swift-app.sh" "$HERE/EnvironmentLab.swift" "$OUT/environmentlab" EnvironmentLab
/usr/bin/python3 -I "$HERE/environment_test.py" "$OUT/environmentlab"
"$ROOT/scripts/build-swift-app.sh" "$HERE/EnvironmentPresentationLab.swift" "$OUT/environmentpresentationlab" EnvironmentPresentationLab
/usr/bin/python3 -I "$HERE/environment_presentation_test.py" "$OUT/environmentpresentationlab"
"$ROOT/scripts/build-swift-app.sh" "$HERE/AsyncLifecycleLab.swift" "$OUT/asynclifecyclelab" AsyncLifecycleLab
/usr/bin/python3 -I "$HERE/async_lifecycle_test.py" "$OUT/asynclifecyclelab"
for a in "${APPS[@]}"; do
  IFS='|' read -r exe src rv <<<"$a"
  "$ROOT/scripts/build-swift-app.sh" "$src" "$OUT/$exe" ${rv:+"$rv"}
done
for a in "${APPS[@]}"; do
  exe="${a%%|*}"
  if otool -L "$OUT/$exe" | grep -q 'SwiftUI.framework'; then echo "FAIL: $exe links Apple SwiftUI" >&2; exit 1; fi
done
ARGV=(); for a in "${APPS[@]}"; do ARGV+=("$OUT/${a%%|*}"); done
/usr/bin/python3 -I "$HERE/wire_test.py" "${ARGV[@]}"
