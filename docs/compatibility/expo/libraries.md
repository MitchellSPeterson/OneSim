# Navigation, animation and community libraries

Part of [Expo / React Native API coverage](README.md): status legend, summary and how to add a row.

| API | Package | Native | iOS | Android | Issue | Notes |
|---|---|---|---|---|---|---|
| Expo Router (Stack, NativeTabs) | expo-router | | ✅ | ⬜ | | `navigation.changed` events |
| Native stack | react-native-screens | `RNSModule` `RNSScreenStack` `RNSScreen` `RNSScreenStackHeaderConfig` `RNSScreenStackHeaderSubview` `RNSScreenContentWrapper` | 🟠 | ⬜ | [#159](https://github.com/MitchellSPeterson/OneSim/issues/159) | Top screen only; no push/pop transition animation |
| Native tabs | react-native-screens | `RNSTabsHostIOS` `RNSTabsScreenIOS` | ✅ | ⬜ | | Floating Liquid Glass tab bar |
| Safe area | react-native-safe-area-context | `RNCSafeAreaContext` `RNCSafeAreaProvider` `RNCSafeAreaView` | 🟡 | ⬜ | | Insets from the device profile |
| Reanimated / worklets | react-native-reanimated, react-native-worklets | `ReanimatedModule` `WorkletsModule` | 🟠 | ⬜ | [#57](https://github.com/MitchellSPeterson/OneSim/issues/57) | CSS animations, transitions and pseudo-selector styles (`:active`, `:hover`, `:focus`) run (SVG components use the view property table); worker runtimes, sensors, exiting/layout/shared-element animations unsupported |
| Gesture handler | react-native-gesture-handler | `RNGestureHandlerModule` `RNGestureHandlerDetector` `RNGestureHandlerButton` | 🟠 | ⬜ | [#10](https://github.com/MitchellSPeterson/OneSim/issues/10) | Tap, Pan, LongPress, native buttons (`GestureDetector`, hooks, legacy handlers, `RectButton`, `Pressable`, `ReanimatedSwipeable`), JS + worklet callbacks; one finger, no `waitFor`/`blocksHandlers`, `onTouches*`, Fling/Pinch/Rotation/Hover/Manual |
| SVG | react-native-svg | | ⬜ | ⬜ | [#57](https://github.com/MitchellSPeterson/OneSim/issues/57) | |
| Async storage | @react-native-async-storage/async-storage | `RNCAsyncStorage` | ✅ | ⬜ | | JSON file in the session data dir (survives reloads); get/set/remove/merge (deep)/getAllKeys/clear |
| React Navigation (JS stack, bottom tabs) | @react-navigation/* | | ⬜ | ⬜ | [#57](https://github.com/MitchellSPeterson/OneSim/issues/57) | Untested |
| Skia | @shopify/react-native-skia | | ⬜ | ⬜ | [#192](https://github.com/MitchellSPeterson/OneSim/issues/192) | |
| NativeWind (Tailwind `className`) | nativewind, react-native-css-interop, react-native-css | | 🟠 | ⬜ | [#193](https://github.com/MitchellSPeterson/OneSim/issues/193) | v4 (css-interop, Tailwind 3) and v5 (react-native-css, Tailwind 4): `className` on core components, `dark:` from the system and from `Appearance.setColorScheme` / `toggleColorScheme`, CSS variables and `vars()`, opacity modifiers, `cssInterop` / `remapProps` / `styled` prop mapping, `placeholder:` / `active:` variants, `transition-*` and `animate-*` (v5 through Reanimated CSS). Rotate / scale / skew transforms on views (`animate-spin`, `rotate-*`, `scale-*`) reach the tree but are not drawn; no SVG (`fill-*` / `stroke-*` on react-native-svg) |
| Screen corner radius | expo-screen-corner-radius | | ⬜ | ⬜ | [#194](https://github.com/MitchellSPeterson/OneSim/issues/194) | |
