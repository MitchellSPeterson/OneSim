# react-native-svg on iOS 27

[`examples/expo-svg`](../../../../examples/expo-svg/App.js) (react-native-svg 15.16.0, lucide-react-native 1.88.0,
react-native-svg-transformer 1.5.3) in **Expo Go 58.0.7** on the iPhone 18 Pro simulator, captured 2026-12-07 with the
T3 device tools (`agent-device screenshot --pixel-density 3 --normalize-status-bar`). PNGs are 1206 x 2622. `capture.sh` retakes them
(light shots are retaken until the Dynamic Island shows). `scripts/compare-ios.sh` renders the same states
(`rr_states_svg`).

| state | how | what it shows |
|---|---|---|
| `shapes` | first screen | Rect (rounded, stroked), Circle, Ellipse with opacity, Line, Polyline, Polygon, Path (cubic, smooth, quadratic, arc, relative commands), percentage lengths, fill/stroke opacity |
| `stroke` | Stroke | joins, caps, miter limit, dash arrays and offsets, round dots, even-odd and nonzero fill rules, fill / stroke opacity, `vectorEffect="non-scaling-stroke"` |
| `viewbox` | ViewBox | `preserveAspectRatio` alignments with meet and slice, `none`, a negative-origin viewBox, `currentColor` from the Svg's `color`, a scaled-down viewBox with text |
| `transform` | Transform | rotate about a point, the `rotation` / `scale` / `translate` / `origin` props, skew, matrix, an RN transform array, nested groups with opacity and inherited fill, group `x` / `y` / `scaleX` / `skewX` |
| `gradient` | Gradient | linear gradients in bounding-box and user-space units, `gradientTransform`, stop opacity, a radial gradient with a focal point, a user-space ring, an elliptical one (`rx` / `ry`), gradients on a stroke and on text |
| `clip` | Clip | clip paths (a circle on a group, even-odd `clipRule`, text), a mask with a gradient, patterns in user space, in bounding-box content units with `patternTransform`, and with a viewBox |
| `text` | Text | font weights and style, anchors, TSpan with dx / dy, letter spacing, per-glyph rotate, outlined text, multi-line tspans, TextPath, stroked text with opacity |
| `defs` | Defs | Use of a group and of a Symbol (with width/height), markers (`orient` auto and fixed) on a polyline and a curve |
| `filter` | Filter | `FeGaussianBlur` on a shape and a stroke, a drop shadow (`FeOffset`, `FeFlood`, `FeComposite`, `FeMerge`) on a shape and on text, `FeColorMatrix` saturate / hueRotate / matrix, `FeFlood` + `FeBlend` multiply |
| `xml` | XML | `SvgXml` (with `color`, resized, without a size), `SvgCss` (a `<style>` block), `SvgUri` (a Metro asset URL), `.svg` imports through react-native-svg-transformer at two sizes |
| `icons` | Icons | lucide-react-native icons (color, size, stroke width, `absoluteStrokeWidth`, fill) and a `.svg` import |
| `icons-dark` | Icons in dark appearance | the same with dark colors |
| `touch` | Touch | the touch screen before any tap |
| `touch-pressed` | Touch, then tap the circle (114, 267), the square (274, 267) and the group (114, 407) | each `onPress` toggled once; the pointerEvents="none" rect lets touches through |

- **Simulator release.** The set is compared as iOS 27.2 (`scripts/compare-ios.sh --ios 27.2`), but the T3 device tools
  could not open the iOS 27.2 simulator on the capture host, so these were taken on the iPhone 18 Pro running
  **iOS 27.0** (24A434), as `../rn-nativewind-ios` was (its README measures the two releases as interchangeable for React
  Native content). Retake on 27.2 once the device tools list it.

`SvgImage` and `ForeignObject` have no state here: they did not draw in Expo Go when these were taken. The element
methods, `toDataURL`, `onLayout` and `onLoad` have no visible result: `frameworks/react-native/guest/run-svg.mjs` and
the `rn_svg` unit tests check them.
