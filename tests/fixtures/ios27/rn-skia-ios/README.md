# react-native-skia on iOS 27.2

Captured in Expo Go 58.0.7 (react-native-skia 2.14.0) on iPhone 18 Pro with the pinned app in `examples/expo-skia`,
through the T3 device tools (agent-device), `screenshot --pixel-density 3 --normalize-status-bar`. Light shots are
retaken until the Dynamic Island shows. `scripts/compare-ios.sh` renders the same states (`rr_states_skia`).

To recapture, start Metro for `examples/expo-skia` (`npm ci`, `CI=1 npx expo start --port 8081`), open the simulator with
the T3 device tools and run `AGENT_DEVICE=<its agent-device command> capture.sh` (`STATES="shaders text"` for some).

| State | Action from launch | What the canvas draws |
|---|---|---|
| shapes | Open the app | Fill, Rect, RoundedRect, Circle, Oval, DiffRect, Line, Group opacity, Points (polygon, round points) |
| paths | Paths | SVG paths fill and stroke, PathBuilder cubic/quad/arc, trimmed stroke, even-odd rings |
| paint | Paint | miter/round/bevel joins and butt/round/square caps, DashPathEffect, multiply blend group, rotated group with opacity, rounded clip |
| text | Text | `matchFont` System bold 30, regular 17 and light 22, `useFont` Roboto 20, TextPath, Glyphs |
| canvas-dark | Open the app in dark appearance | The Shapes canvas with its dark colors |
| images | Images | `useImage` photo with `fit` fill, contain, cover and none, a rounded clip, `ImageShader` cover and repeat/mirror tiling with a transform |
| gradients | Gradients | Linear with positions, Radial, Sweep, TwoPointConical, a mirrored Linear with transparent stops |
| shaders | Shaders | SkSL runtime shader with uniforms, FractalNoise, Turbulence, multiply Blend of a gradient and noise |
| filters | Filters | Blur, ColorMatrix grayscale, outer and inner Shadow, BlurMask, Morphology, Offset, DisplacementMap, BackdropBlur, BackdropFilter |
| effects | Effects | `ImageFilter.MakeMerge`, `MakeTile`, `MakeDistantLitDiffuse`, `MakeMatrixConvolution`, Sum and Corner path effects, `Path.MakeFromText` |
| paragraph | Paragraph | system Paragraph with a bold red pushed style; `useFonts` Roboto, centred |
| svg | SVG | `Skia.SVG.MakeFromString` drawn by `ImageSVG` at several sizes |
| snapshot | Snapshot (wait 1.5 s) | `makeImageSnapshot` of part of a canvas (`useCanvasRef`), drawn into a second one contained and covered |
| timing | Timing (wait 2 s) | `withTiming` on a shared value, settled: derived `cx`/`r`, `interpolateColors`, transform, `end` trim, Blur, Group opacity, stroke width, `Text` |
| clock | Clock (wait 3 s) | `useClock` clamped at 1.2 s: `usePathInterpolation`, `useVectorInterpolation`, `usePathValue`, `usePointBuffer` (a no-op on the device: `Skia.Point` is read-only, every point stays at the origin), shader uniforms |
| gesture | Gesture, tap the canvas at (264, 96) | `GestureDetector` Pan and Tap over a Canvas: the circle moves to the tap with `withTiming` and turns pink; the line follows (`useDerivedValue` path) |
| textures | Textures (wait 3 s) | `useAnimatedImageValue` (a play-once GIF on its last frame, and paused on its second), `useImageAsTexture`, `usePictureAsTexture`, a derived `Picture` |
| atlas | Atlas (wait 3 s) | `Atlas` from an offscreen sprite sheet with `Skia.RSXform`, a photo atlas with `colors` and `colorBlendMode` modulate, and a `useRSXformBuffer` driven by `withTiming` (settled) |
| vertices | Vertices (wait 3 s) | `Vertices` triangles, triangle strip and indexed fan with per-vertex colours, a textured triangle (`ImageShader`), a coons `Patch` with corner colours |
| skottie | Skottie (wait 3 s) | `Skia.Skottie.Make` on `assets/shapes.json` (shape layers: rect, ellipse, fill, stroke, animated position, rotation, scale, opacity) at frames 0, 30 and 59, and one on `useClock` stopped on frame 59 |
| viewshot | ViewShot (wait 3 s) | `makeImageFromView` of a View (rounded background, Text, a View circle and a Skia Canvas) drawn 1:1 and rotated in grayscale |
