# SwiftUI line spacing reference

`examples/swiftui-line-spacing` renders three multiline text views. The first uses default spacing, the second sets 12 pt through `.lineSpacing`, and the third sets 6 pt through the environment.

`line-spacing.png` was captured on an iPhone 17 Pro with iOS 26.5. The [iOS 27.2 capture](../ios27/swiftui-line-spacing-ios/line-spacing.png) uses an iPhone 18 Pro. Both use light appearance, Large Dynamic Type, and a 1206 × 2622 PNG. `scripts/compare-ios.sh` renders both from launch.

Build the sample with `scripts/build-ios-sim.sh examples/swiftui-line-spacing target/ios/LineSpacing.app dev.onesim.line-spacing`. Install and launch it through T3's `agent-device`. Capture with `screenshot line-spacing.png --pixel-density 3 --normalize-status-bar` and retake until the Dynamic Island appears.
