# SwiftUI control styling reference

`examples/swiftui-control-styling` has four pages, picked by the buttons at the top:

| state | page |
|---|---|
| `labels` | Label styles (automatic, `.titleAndIcon`, `.iconOnly`, `.titleOnly`, a custom `LabelStyle`, `.iconOnly` on a stack and a bordered button), a `Toggle` with `.labelsVisibility(.hidden)`, `.symbolVariant` (including nested variants, which add up), and resting `.symbolEffect`s (`.bounce`, `.disappear`, `.appear`, `.scale.up`, `.scale.down`) |
| `sizes` | Bordered and bordered-prominent buttons at every `ControlSize`, `.buttonBorderShape` (capsule, rounded rectangle, `roundedRectangle(radius: 4)`, circle), and standalone menu pickers with `.menuIndicator(.visible)` and `.hidden` |
| `redact` | `.redacted(reason: .placeholder)` with an `.unredacted()` child, and `.privacySensitive()` under `.redacted(reason: .privacy)` and without it |
| `dark` | `.preferredColorScheme(.dark)` on a nested view: the whole window turns dark |

These PNGs were captured on an iPhone 17 Pro with iOS 26.5. The [iOS 27.2 set](../ios27/swiftui-control-styling-ios/) uses an iPhone 18 Pro. Both use light appearance, Large Dynamic Type, and 1206 × 2622 PNGs. `scripts/compare-ios.sh` renders each state with `--click <page>`.

Build the sample with `scripts/build-ios-sim.sh examples/swiftui-control-styling target/ios/ControlStyling.app dev.onesim.control-styling`. Install and launch it through T3's `agent-device`, go to the home screen and back to the app (so the status bar shows no back-link to the launching app), press each page button, and capture with `screenshot <state>.png --pixel-density 3 --normalize-status-bar`. Retake light states until the Dynamic Island appears.
