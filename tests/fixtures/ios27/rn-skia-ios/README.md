# react-native-skia on iOS 27.2

Captured in Expo Go 58.0.7 (react-native-skia 2.14.0) on iPhone 18 Pro with the pinned app in `examples/expo-skia`,
through the T3 device tools (agent-device), `screenshot --pixel-density 3 --normalize-status-bar`. Light shots are
retaken until the Dynamic Island shows. `scripts/compare-ios.sh` renders the same states (`rr_states_skia`).

| State | Action from launch | What the canvas draws |
|---|---|---|
| shapes | Open the app | Fill, Rect, RoundedRect, Circle, Oval, DiffRect, Line, Group opacity, Points (polygon, round points) |
| paths | Paths | SVG paths fill and stroke, PathBuilder cubic/quad/arc, trimmed stroke, even-odd rings |
| paint | Paint | miter/round/bevel joins and butt/round/square caps, DashPathEffect, multiply blend group, rotated group with opacity, rounded clip |
| text | Text | `matchFont` System bold 30, regular 17 and light 22, `useFont` Roboto 20, TextPath, Glyphs |
| canvas-dark | Open the app in dark appearance | The Shapes canvas with its dark colors |
