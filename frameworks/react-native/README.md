# React Native / Expo (v0.2, Milestone 0)

OneSim runs a real, unmodified Expo app's JavaScript from Metro. React and React Native's
own Fabric renderer (bundled in the app) do reconciliation; OneSim implements the *native*
side that RN's JavaScript expects with the new architecture (bridgeless). The host defaults
to iOS. Pass `--platform android` for the Pixel 10a preview.

```
Metro ──bundle──▶ guest/host.js (Node worker)
                    RN JS + ReactFabric ──▶ nativeFabricUIManager (shim) ──▶ tree JSON ──▶ onesim-host
                    TurboModules / expo.modules (shims)                       ◀── touch / layout / environment
```

Run it:

```
cd examples/expo-counter && npm install && CI=1 npx expo start --port 8081 &
onesim expo --url http://localhost:8081 --screenshot out.png
onesim expo --platform android --url http://localhost:8081 --screenshot android.png
node frameworks/react-native/guest/run-standalone.mjs   # guest-only check: tap increments the counter
node frameworks/react-native/guest/run-components.mjs   # core components (TextInput, scroll, Image, fetch, Switch, Modal) against examples/expo-components
SIMCORE_PLATFORM=android node frameworks/react-native/guest/run-components.mjs
```

The Android preview loads Metro's Android bundle and renders edge-to-edge with Roboto,
Pixel 10a insets, and Android system bars. Text fields accept host keyboard input and
report focus, editing, and submit events. The on-screen Android keyboard and native
dialogs remain open. The default Expo Router template requires the Android
`ExpoRouter` native module, which is still pending.

## Expo UI

`examples/expo-ui` runs the same `@expo/ui` screen through SwiftUI on iOS and
Compose on Android. It covers intrinsic host sizing, layouts, buttons, switches,
text editing, sliders and a React Native button inside a native scroll view.
The example runs in Expo Go or with `onesim expo`. After installing its npm
dependencies, run `scripts/compare-expo-ui.sh 27.2`, `26.5` or `android` to
check the screenshots and React state changes.

## Decisions

- **Engine: Node (V8) in a separate process, not Hermes yet.** PRD §4.3 allows an external
  process. Node is already on every dev machine running Metro, needs no native build, and
  runs Metro's dev bundles unchanged. Hermes stays the target for parity (bytecode, engine
  quirks); swapping it in only replaces the process behind wire B. QuickJS: no advantage
  over Node here and a weaker debugger story.
- **Fabric host interface, not the legacy bridge.** `nativeFabricUIManager` is a small,
  stable surface (create/clone/append/completeRoot/registerEventHandler/measure). React owns
  identity and lifecycle; the guest forwards host nodes keyed by `reactTag`.
- **Layout in Rust (`onesim-render/src/layout/rn.rs`, taffy)**, with Yoga defaults set per
  node, so headless, native and WASM render paths share it.
- **The bundle runs in a plain worker global**, not `node:vm`: RN's lazy global polyfills
  break inside a vm context. Reload = new worker.
- **Unsupported native modules fail loudly**: `OneSim: <Module> is not supported (method: m)`
  on stderr plus one `error` message per module. Nothing reports fake success.

Wire contract: `docs/protocol.md` §H.

## Native-module registry

All native modules (TurboModules and `expo.modules`) come from one table in
`guest/modules.js`: name, package, status (`implemented` / `simulated` / `unsupported`),
constants, methods, events, permissions. Simulated: clipboard (`expo-clipboard`, RN Clipboard),
haptics (`expo-haptics`, emits `module.called`), location (`expo-location`, default Apple Park,
`modules.simulate location`), permissions (undetermined → granted on request, or forced via
`modules.simulate permissions`), device info, dimensions, appearance, safe areas. Unsupported
calls print the PRD diagnostic and reject/throw (never fake success). Check:
`node frameworks/react-native/guest/run-modules.mjs`.
Per-API status (iOS and Android) and coverage %: `docs/compatibility/expo/`; `node scripts/api-coverage.mjs --check` keeps it in sync with this table.

The iOS image and document pickers open OneSim sheets. Photo Library assets and albums persist in the session, and both Expo media-library entry points share the same permissions and change events. Media fixtures, file names and permissions can be supplied with [modules.simulate](../../docs/api.md).

## Shimmed native surface

Real behavior: `RN$Bridgeless`, `RN$registerCallableModule`, Fabric UIManager core, timers /
rAF / microtasks, PlatformConstants (iOS 26.5), DeviceInfo/Dimensions (from the session
viewport), Appearance, StatusBarManager, SourceCode, I18nManager, AppState, SettingsManager, ExceptionsManager
(→ `error`), AccessibilityInfo (all off), NativeDOMCxx (from host frames), WebSocketModule,
`expo` JSI classes (EventEmitter, SharedObject, SharedRef, NativeModule), ExponentConstants
(the Metro manifest).

Stubs: KeyboardObserver, DevSettings, DevMenu, LogBox, RedBox, Timing,
RNCSafeAreaContext (iPhone 17 Pro insets 62/34), ExpoKeepAwake.

Also real (Milestone 1): Networking (`fetch`, XMLHttpRequest, `expo/fetch`; HTTP runs on the
guest main thread because RN's polyfills break Node `fetch` inside the worker), minimal
BlobModule / FileReaderModule, ImageLoader (shared download cache), TextInput, ScrollView and
Switch events, Modal `onShow`.

Unsupported (diagnostic): `Alert.prompt`, Android Share (`ShareModule`), expo-camera, push notifications,
cookies (`clearCookies` returns false).

The iOS browser, OAuth and sharing example uses stock Expo and RN wrappers. Install its lockfile with `npm ci --prefix examples/expo-web-share` and run `node frameworks/react-native/guest/run-web-share.mjs` for the local discovery, PKCE and sharing flow.

Issue #50: `LayoutAnimation` (played by the host), `ActionSheetIOS` (action sheet and share sheet layers), GIF / WebP
images (animated ones play, `resizeMode="repeat"`), expo-image (image refs, blurhash / thumbhash sources and generation,
cache API, view functions), spinning `ActivityIndicator`, Linking (launch URL `--launch-url`, `--open-url`, own-scheme
round trips, system hand-off with an AppState round trip), AppState from host scene phases and expo-font (`loadAsync`,
font families, `renderToImageAsync`; expo-asset downloads into Caches). Image hashes and text rendering run in the host
(`request` / `response`; guest tests answer them with `onesim guest-request`, so build the CLI first). Check:
`node frameworks/react-native/guest/run-apis.mjs` (examples/expo-apis); screenshots: `rn-apis-ios` fixtures.

Prebuilt bundles (`SIMCORE_BUNDLE_URL`, minified `expo export` output as `scripts/serve-web.sh` builds it): the guest
patches RN's `Animated.flushQueue` so a missing `NativeAnimatedModule` (we ship no native driver, `useNativeDriver`
falls back to JS) returns early instead of throwing, in dev and minified shapes alike (`guest/bundle-patches.js`, issue
#129). Checks: `node --test frameworks/react-native/guest/bundle-patches.test.mjs` (shapes, no deps) and
`node frameworks/react-native/guest/run-export.mjs` (exports examples/expo-prism for iOS and Android and boots it).

The iOS Node guest stores Expo SQLite databases and downloaded files in the session sandbox. The files survive
guest reloads and the session supervisor removes them when the session ends. Check the public Expo APIs with
`npm ci --prefix examples/expo-modules` and `node frameworks/react-native/guest/run-storage-transfer.mjs`.
Use Node 24.10 or later for SQLite. See the [Expo SDK compatibility table](../../docs/compatibility/expo/expo-sdk.md)
for feature-specific runtime requirements and gaps.

Milestone 3 (Expo Router): react-native-screens (`RNSScreenStack`/`RNSScreen`/header config, `RNSTabsHostIOS`/`RNSTabsScreenIOS`)
and safe-area-context views are known native views; the guest fires their lifecycle events after each committed tree
(push/pop, tab selection, insets; `SIMCORE_NAV_MS` sets the 350 ms transition time) and takes `native_back` / `select_tab`
from the host. Expo module views register their props/events through `expo.getViewConfig` (expo-image, expo-symbols,
expo-glass-effect). `worklets.js` is react-native-worklets + react-native-reanimated's native side: the UI runtime is a second
`vm` realm on the same thread (own globals, frame loop on timers), animated props are an overlay merged into the emitted
tree, `entering` animations start when their view is first committed. `reanimated-css.js` is Reanimated's CSS engine
(animations, transitions, pseudo-selector styles; a port of its C++ loop). Unsupported (diagnosed): worker runtimes, sensors,
exiting/layout/shared-element animations. Checks: `node frameworks/react-native/guest/run-router.mjs`,
`node frameworks/react-native/guest/run-nativewind.mjs` (NativeWind v4 and v5).

react-native-skia (issue #192): `skia.js` runs the package's own CanvasKit backend (`JsiSkApi(CanvasKit)`) as
`global.SkiaApi`. Each `<Canvas>` is drawn for the frame the host laid it out at, times the device scale, and sent as a PNG
in `__simcoreSkia`; the host waits for that drawing (a settle round, protocol section H). Reanimated-driven values redraw in the guest (Skia objects reach worklets by reference). `makeImageFromView` asks the host to draw the view (`view.snapshot`). System fonts (`matchFont`,
`FontMgr.System()`) come from the host as static TrueType instances (`font.match`). The pinned Skia lives outside the app:
run `npm ci --prefix frameworks/react-native/guest/skia` and `frameworks/react-native/guest/skia/canvaskit/fetch.sh` once,
otherwise `RNSkiaModule` reports itself unsupported with the command to run. `fetch.sh` downloads OneSim's CanvasKit
build (Skia m154 plus `onesim_bindings.cpp`: image filters, `RuntimeShaderBuilder`, SVG, Paragraph paths…), checked by
sha256; `build.sh` builds it from a Skia checkout (`SKIA_DIR`) with emsdk, and after editing either file, rebuild,
publish `out/canvaskit.{js,wasm}` as the release the new `TAG` names and repin `fetch.sh` (see its header). Checks:
`node frameworks/react-native/guest/skia/canvaskit/smoke.mjs`, `node --test frameworks/react-native/guest/skia.test.mjs`
and, after `npm ci --prefix examples/expo-skia`, `node frameworks/react-native/guest/run-skia.mjs`. The browser worker does not draw
Skia yet: its host has no synchronous request path for fonts.

react-native-svg (issue #57): the host draws it. Every `RNSVG*` view goes to the host in the tree; the host writes each
`<Svg>` out as SVG and renders it with resvg, emulating iOS's paint servers, text and hit testing (protocol section H).
`svg.js` does the rest: it loads `SvgImage` sources, marks and fires `onLayout` (`topSvgLayout`), and answers the element
methods (`getBBox`, `isPointInFill`, `getCTM`, ...) and `toDataURL` with host requests (`svg.query`, synchronous like
the iOS methods, and `svg.render`). Check: after `npm ci --prefix examples/expo-svg`,
`node frameworks/react-native/guest/run-svg.mjs`.

## Known gaps (next milestones)

- **Keyboard avoidance**: no `keyboardWillShow` events, so KeyboardAvoidingView does not move.
  Tapping outside a TextInput does not blur it (same as RN without `Keyboard.dismiss`).
- **Fast Refresh** works (Metro `/hot` + React Refresh, on by default, `SIMCORE_HMR=0` off;
  check: `node frameworks/react-native/guest/run-refresh.mjs`). No redbox UI: errors go to
  `get_errors`. A render error unmounts the root, so recovery remounts with fresh state.
  A dropped `/hot` socket is not retried.
- **Animations**: NativeAnimated absent → JS-driven, one tree per frame (the guest patches RN's `flushQueue`/warning so an absent module is silent). Reanimated animations also emit one tree per frame.
- Trees are sent whole on every commit; incremental mutations are a later wire change.

### iOS notifications and background tasks

Run `npm ci` in `examples/expo-notifications`, then `node frameworks/react-native/guest/run-notifications.mjs` from the repository root. Dispatch exercises the pinned Expo wrappers, permission decisions, calendar scheduling, foreground banners, task registration and cold launches.

Notifications, category definitions and task registrations persist for the session. Hold a banner for category actions, tap to open, or swipe it up to leave its delivered record in place. Background processing tasks require the Expo background-task plugin or the iOS processing background mode. Remote notification tasks require the corresponding notification plugin option or background mode. Prebuilt bundles without manifest configuration cannot register background modes. The simulated device runs processing tasks on explicit triggers. While a worker is stopped, overdue notifications reconcile at its next launch. [Simulation commands](../../docs/api.md#expo-notification-and-task-simulation-on-ios)

### Communication modules (iOS)

`examples/expo-communication` runs the pinned mail, SMS, contacts, calendar, speech and print packages.
Use `npm ci --prefix examples/expo-communication`, build `onesim-cli`, then run
`node frameworks/react-native/guest/run-communication.mjs` for the Metro wire test.
The example creates and deletes its own synthetic contact and calendar event. Its Oracle action logs
native permission records, capabilities, speech voices and API outcomes. Mail and SMS use the
unavailable iOS Simulator profile by default. See the [simulation controls](../../docs/api.md#expo-communication-simulation-on-ios).
