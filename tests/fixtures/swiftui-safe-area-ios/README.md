# SwiftUI safe area and layout modifiers reference

`examples/swiftui-safe-area` opens one page per menu button. Each state is captured after tapping that button from launch:

| state | button | covers |
|---|---|---|
| `safe-ignore` | Ignore | `ignoresSafeArea()` on a full-screen color, `.ignoresSafeArea(edges: .top)` and `.edgesIgnoringSafeArea(.bottom)` on backgrounds, `.ignoresSafeArea(.container, edges: .horizontal)` and `.ignoresSafeArea(.keyboard)` without effect |
| `safe-insets` | Insets | `safeAreaInset` at the top (leading, 8 pt spacing) and bottom (0 pt) of a `ScrollView` |
| `safe-inset-sides` | Inset sides | `safeAreaInset` on the leading, trailing (default spacing) and bottom edges of a color |
| `safe-padding` | Padding | `safeAreaPadding` on a horizontal and a vertical `ScrollView` and on colors (length and `EdgeInsets`) |
| `safe-layout` | Layout | `fixedSize` (both overloads), `hidden`, `zIndex` in an `HStack` and a `ZStack`, `aspectRatio` (ratio, `CGSize`, fill) and `scaledToFit` on colors and shapes, `position`, `border` with a color and a gradient |
| `safe-spaces` | Spaces | `GeometryProxy.frame(in:)` in a named space, a legacy `coordinateSpace(name:)`, local, global, and `bounds(of:)` |

The PNGs here were captured on an iPhone 17 Pro with iOS 26.5; the [iOS 27.2 set](../ios27/swiftui-safe-area-ios) uses an iPhone 18 Pro. Both use light appearance, Large Dynamic Type, and 1206 × 2622 PNGs. `scripts/compare-ios.sh` renders each state with `--click <button>`.

Build the sample with `scripts/build-ios-sim.sh examples/swiftui-safe-area target/ios/SafeArea.app dev.onesim.safe-area`. Install and launch it through T3's `agent-device`, press the button, then capture with `screenshot <state>.png --pixel-density 3 --normalize-status-bar` and retake until the Dynamic Island appears.
