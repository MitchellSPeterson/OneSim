#!/usr/bin/env bash
# Builds the examples and drives them over guest wire B. Exit 0 = pass.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
OUT="$(mktemp -d)"; trap 'rm -rf "$OUT"' EXIT
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/LayoutModifierLab.swift" "$OUT/layoutmodifierlab" LayoutModifierLab
/usr/bin/python3 -I "$(dirname "$0")/layout_modifier_test.py" "$OUT/layoutmodifierlab"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/GlassLab.swift" "$OUT/glasslab" GlassLab
/usr/bin/python3 -I "$(dirname "$0")/glass_test.py" "$OUT/glasslab"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/EnvironmentLab.swift" "$OUT/environmentlab" EnvironmentLab
/usr/bin/python3 -I "$(dirname "$0")/environment_test.py" "$OUT/environmentlab"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/EnvironmentPresentationLab.swift" "$OUT/environmentpresentationlab" EnvironmentPresentationLab
/usr/bin/python3 -I "$(dirname "$0")/environment_presentation_test.py" "$OUT/environmentpresentationlab"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/ControlStylingLab.swift" "$OUT/controlstylinglab" ControlStylingLab
/usr/bin/python3 -I "$(dirname "$0")/control_styling_test.py" "$OUT/controlstylinglab"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/ListRowLab.swift" "$OUT/listrowlab" ListRowLab
/usr/bin/python3 -I "$(dirname "$0")/list_rows_test.py" "$OUT/listrowlab"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/AsyncLifecycleLab.swift" "$OUT/asynclifecyclelab" AsyncLifecycleLab
/usr/bin/python3 -I "$(dirname "$0")/async_lifecycle_test.py" "$OUT/asynclifecyclelab"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/SwiftInputLab.swift" "$OUT/swiftinputlab" SwiftInputLab
/usr/bin/python3 -I "$(dirname "$0")/swift_input_test.py" "$OUT/swiftinputlab"
"$ROOT/scripts/build-swift-app.sh" "$ROOT/examples/swiftui-counter/CounterView.swift" "$OUT/counter" CounterView
"$ROOT/scripts/build-swift-app.sh" "$ROOT/examples/swiftui-app-entry" "$OUT/entry"
"$ROOT/scripts/build-swift-app.sh" "$ROOT/examples/swiftui-showcase" "$OUT/showcase"
"$ROOT/scripts/build-swift-app.sh" "$ROOT/examples/swiftui-dataflow" "$OUT/dataflow"
"$ROOT/scripts/build-swift-app.sh" "$ROOT/examples/swiftui-presentation" "$OUT/presentation"
"$ROOT/scripts/build-swift-app.sh" "$ROOT/examples/swiftui-tabs" "$OUT/tabs"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/TabsModern.swift" "$OUT/tabsmodern" TabsModern
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/GestureLab.swift" "$OUT/gesturelab" GestureLab
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/ShapeLab.swift" "$OUT/shapelab" ShapeLab
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/LayoutLab.swift" "$OUT/layoutlab" LayoutLab
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/StateLab.swift" "$OUT/statelab" StateLab
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/TypeLab.swift" "$OUT/typelab"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/AnimationLab.swift" "$OUT/animlab" AnimationLab
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/ControlLab.swift" "$OUT/controllab" ControlLab
"$ROOT/scripts/build-swift-app.sh" "$ROOT/examples/swiftui-pages" "$OUT/pages"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/EffectsLab.swift" "$OUT/effectslab" EffectsLab
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/TextInputLab.swift" "$OUT/textinputlab" TextInputLab
"$ROOT/scripts/build-swift-app.sh" "$ROOT/examples/swiftui-pickers" "$OUT/pickers"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/PickerLab.swift" "$OUT/pickerlab" PickerLab
"$ROOT/scripts/build-swift-app.sh" "$ROOT/examples/swiftui-navigation" "$OUT/navigation"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/NavigationLab.swift" "$OUT/navigationlab" NavigationLab
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/FormLab.swift" "$OUT/formlab" FormLab
"$ROOT/scripts/build-swift-app.sh" "$ROOT/examples/swiftui-forms" "$OUT/forms"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/AccessibilityLab.swift" "$OUT/accessibilitylab" AccessibilityLab
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/SceneLab.swift" "$OUT/scenelab"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/SceneDataLab.swift" "$OUT/scenedatalab"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/SceneOptLab.swift" "$OUT/sceneoptlab"
"$ROOT/scripts/build-swift-app.sh" "$(dirname "$0")/PresentationLab.swift" "$OUT/presentationlab" PresentationLab
for exe in counter entry showcase dataflow presentation tabs tabsmodern gesturelab layoutlab shapelab typelab animlab statelab controllab pages effectslab textinputlab pickers pickerlab navigation navigationlab formlab forms accessibilitylab scenelab scenedatalab sceneoptlab presentationlab; do
  if otool -L "$OUT/$exe" | grep -q 'SwiftUI.framework'; then echo "FAIL: $exe links Apple SwiftUI" >&2; exit 1; fi
done
/usr/bin/python3 -I "$(dirname "$0")/wire_test.py" "$OUT/counter" "$OUT/entry" "$OUT/showcase" "$OUT/dataflow" "$OUT/presentation" "$OUT/tabs" "$OUT/tabsmodern" "$OUT/gesturelab" "$OUT/layoutlab" "$OUT/shapelab" "$OUT/typelab" "$OUT/animlab" "$OUT/statelab" "$OUT/controllab" "$OUT/pages" "$OUT/effectslab" "$OUT/textinputlab" "$OUT/pickers" "$OUT/pickerlab" "$OUT/navigation" "$OUT/navigationlab" "$OUT/formlab" "$OUT/forms" "$OUT/accessibilitylab" "$OUT/scenelab" "$OUT/scenedatalab" "$OUT/sceneoptlab" "$OUT/presentationlab"
"$(dirname "$0")/uikit_bridging_test.sh"
