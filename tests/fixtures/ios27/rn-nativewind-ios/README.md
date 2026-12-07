# NativeWind on iOS 27

[`examples/expo-nativewind-v4`](../../../../examples/expo-nativewind-v4/App.js) (NativeWind 4.2.7, react-native-css-interop,
Tailwind 3) and [`examples/expo-nativewind-v5`](../../../../examples/expo-nativewind-v5/App.js) (NativeWind 5.0.0-rc.2,
react-native-css, Tailwind 4) in **Expo Go 58.0.7** on the iPhone 18 Pro simulator, captured 2026-12-07 with the T3 device
tools (`agent-device screenshot --pixel-density 3 --normalize-status-bar`). PNGs are 1206 x 2622. Both apps show the same
screen; files are prefixed `v4-` / `v5-`.

| state | how |
|---|---|
| `home` | light appearance, first screen |
| `home-dark` | dark appearance (`agent-device settings appearance dark`), first screen |
| `theme-dark` | light appearance, tap **Theme: light**: the app's own toggle (`toggleColorScheme` in v4, `Appearance.setColorScheme('dark')` in v5) restyles the whole window, status bar included |
| `transition` | light appearance, tap **Transition**, shot after the `transition-all duration-300` has settled (OneSim: `--wait 1000`) |

Start Metro with `npm ci --prefix examples/expo-nativewind-v4` and `npx expo start --port 8094` in the app folder (8095 for
v5), then open `exp://<LAN IP>:8094` in Expo Go (Tools button off). `scripts/compare-ios.sh` renders the same states.

Capture notes:
- **Simulator release.** The T3 device tools could not open the iOS 27.2 simulator on the capture host (it is not listed by
  `device_list`), so these were taken on an iPhone 18 Pro simulator running **iOS 27.0**. For React Native content the two are
  interchangeable: the same simulator reproduces `../rn-showcase-ios/home` (iOS 27.2) at 0.15% difference. Retake on 27.2 once
  the device tools can open it.
- **Dynamic Island:** light shots were retaken until it showed (pixel (603,100) black); dark ones cannot show it.
- **Motion** is not in the screenshots: `run-nativewind.mjs` checks it. On the device, v4's `transition-all` animates the
  background color and snaps the width (css-interop animates only what it knows); v5's (Reanimated CSS transitions) animates
  both over 300 ms, and `animate-spin` turns the amber square once a second.
