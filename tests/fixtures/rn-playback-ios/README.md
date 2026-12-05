# Expo playback on iOS 26.5

Captured on the iPhone 17 Pro simulator in Expo Go. Install the dependencies with
`npm ci --prefix examples/expo-playback`, then run `npx expo start` from that example.
The example includes its four-second PCM WAV and H.264 motion study. Open the Metro
project in light appearance with the Expo Go tools button hidden. Keep playback paused.

| PNG | Action from launch | Settled readout |
| --- | --- | --- |
| audio-loaded | Wait for the tone to load | Ready · 0.0 / 4.0 s |
| audio-seeked | Tap Seek 1 s | Ready · 1.0 / 4.0 s |
| video-first-frame | Tap Video | Frame ready · contain |
| video-seek-2s | Tap Video and then Seek 2 s | Frame ready · contain, white marker farther right |
| video-cover | Tap Video and then Cover | Frame ready · cover |
| video-fill | Tap Video and then Fill | Frame ready · fill |
| video-dark | Switch to dark appearance and tap Video | Frame ready · contain |

The matching OneSim capture steps are in `rr_states_playback` in `scripts/compare-ios.sh`.
Run `SIMCORE_ONLY=expo SIMCORE_IOS="26.5 27.2" scripts/compare-ios.sh` and repeat with
`SIMCORE_FALLBACK=1`. Each capture starts a fresh app. Verify that the Dynamic Island is visible.

OneSim uses its own video toolbar, fullscreen controls, and playback route button. The guest tests check their tree, layout, and interaction.
