# react-native-skia on Android 17

Captured in Expo Go 58.0.5 (react-native-skia 2.14.0) on the Android 17 (API 37) Pixel 10a emulator at 1080 × 2424 pixels
with the pinned app in `examples/expo-skia`. [Issue #192](https://github.com/MitchellSPeterson/OneSim/issues/192)

Start Metro for `examples/expo-skia` with `npm ci` and `CI=1 npx expo start --port 8081`, expose it with
`adb reverse tcp:8081 tcp:8081`, open the emulator with the T3 device tools and pass its `agent-device` command as
`AGENT_DEVICE` to `capture.sh`. `scripts/compare-expo-android.sh` renders the same states at the 2% threshold.

The states are the iOS ones (`tests/fixtures/ios27/rn-skia-ios/README.md`). On Android the Text, Filters and Effects
screens match `sans-serif` and `sans-serif-light`: Android's Skia font manager has no `System` family, so `matchFont()` with its
default family draws nothing there (OneSim does the same, see protocol section H).

`capture.sh` captures all 21 states in one pass. The Gesture tap is (768, 1040) px, canvas point (264, 96) dp.
