# Expo media and files

[`examples/expo-media`](../../../examples/expo-media/App.js) runs in Expo Go 58.0.7 on the pinned iPhone 17 Pro and iOS 26.5 (23F77). PNGs are 1206 × 2622. We captured the actual app with Xcode `simctl io screenshot --mask=black` to include the Dynamic Island and normalized the status bar to 9:41 with Wi-Fi and a full charging battery.

Start Metro with `npm ci --prefix examples/expo-media`, then `npm start --prefix examples/expo-media -- --localhost --port 8253`. Open the project in Expo Go with onboarding and the Tools button disabled. Capture `home` in light appearance and `home-dark` in dark appearance before using the pickers.

The app-owned result cards use the Expo SDK modules. The OneSim media and document sheets use their own presentation. The guest and browser tests exercise opening, scrolling, filtering, cancelling, selecting, and reading the returned files.
