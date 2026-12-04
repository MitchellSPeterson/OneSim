# Expo SDK

Part of [Expo / React Native API coverage](README.md): status legend, summary and how to add a row.

| API | Package | Native | iOS | Android | Issue | Notes |
|---|---|---|---|---|---|---|
| Expo modules core | expo-modules-core | `ExpoModulesCore` | ✅ | ⬜ | | |
| Expo UI | @expo/ui | `ExpoUI` | 🟠 | 🟠 | [#158](https://github.com/MitchellSPeterson/OneSim/issues/158) | Host, Text, Column, Row, Button, Switch, TextInput, Slider, RNHostView and ScrollView. Basic modifiers and React callbacks. Android text fields use host keyboard events. |
| expo/fetch | expo | `ExpoFetchModule` | ✅ | ⬜ | | |
| Asset | expo-asset | `ExpoAsset` | ✅ | ⬜ | [#50](https://github.com/MitchellSPeterson/OneSim/issues/50) | `downloadAsync` downloads into Caches (`ExponentAsset-<md5>.<type>`, reused while the md5 matches); `file:` URIs pass through |
| Font | expo-font | `ExpoFontLoader` `ExpoFontUtils` | ✅ | ⬜ | [#50](https://github.com/MitchellSPeterson/OneSim/issues/50) | `loadAsync` (single files, `useFonts`) and font families (`loadFontFamilyAsync`, weight / style per face) register TTF / OTF / TTC files; `fontFamily` takes the alias, or a family or PostScript name in a loaded file, on `Text`, nested spans and text inputs (variable fonts follow `fontWeight`). `getLoadedFonts`. `renderToImageAsync` draws the string in the host (a loaded family by name, else the system font; `size`, `color`, `lineHeight`) into a PNG in the app's tmp dir |
| Keep awake | expo-keep-awake | `ExpoKeepAwake` | ✅ | ⬜ | | No-op |
| Splash screen | expo-splash-screen | `ExpoSplashScreen` | ✅ | ⬜ | | |
| System UI | expo-system-ui | `ExpoSystemUI` | ✅ | ⬜ | | Root background color |
| Status bar | expo-status-bar | `ExpoStatusBar` | 🟠 | 🟠 | [#159](https://github.com/MitchellSPeterson/OneSim/issues/159) | Runs over RN `StatusBar`. Expo queries the vertical edge and can switch between vertical and horizontal presentation on iPhone Duo. Duo's horizontal placement is estimated. |
| Device | expo-device | `ExpoDevice` | 🟡 | 🟡 | | Model and OS of the session's device profile and iOS release. Android simulates the Pixel 10a. |
| Constants | expo-constants | `ExponentConstants` | ✅ | ✅ | | |
| Linking | expo-linking | `ExpoLinking` | 🟡 | ⬜ | [#50](https://github.com/MitchellSPeterson/OneSim/issues/50) | `getLinkingURL` is the launch URL, then the last URL opened (`onURLReceived` / `useLinkingURL`, host `open_url`); `clearInitialURL`. Expo Router starts at the launch URL's route |
| Image | expo-image | `ExpoImage` | ✅ | ⬜ | [#50](https://github.com/MitchellSPeterson/OneSim/issues/50) | PNG, JPEG, GIF and WebP draw; animated GIF / WebP play (`autoplay={false}` holds the first frame; `startAnimating` / `stopAnimating` resume and hold in place). `blurhash:/` and `thumbhash:/` sources and `placeholder` (decoded by the host, as expo-image's loaders do), `cacheKey`; `Image.loadAsync` (`maxWidth` / `maxHeight`) gives an `ImageRef` usable as a source; `generateBlurhashAsync` (bit-identical to iOS) / `generateThumbhashAsync`; `prefetch` (with headers), `getCachePathAsync`, `writeToCacheAsync`, `readFromCacheAsync`, `clearMemoryCache`, `clearDiskCache`; `lockResourceAsync` / `unlockResourceAsync`, `reloadAsync`; `onLoad` reports `isAnimated` and `mediaType` |
| Symbols | expo-symbols | `SymbolModule` | ✅ | — | | SF Symbols; Phosphor in fallback mode |
| Glass effect | expo-glass-effect | `ExpoGlassEffect` | ✅ | — | | Liquid Glass |
| Clipboard | expo-clipboard | `ExpoClipboard` | 🟡 | ⬜ | | `modules.simulate clipboard` |
| Haptics | expo-haptics | `ExpoHaptics` | 🟡 | ⬜ | | Emits `module.called` |
| Location | expo-location | `ExpoLocation` | 🟡 | ⬜ | | Foreground only (default Apple Park); background, geocoding, geofencing, heading unsupported |
| Web browser | expo-web-browser | `ExpoWebBrowser` | ⛔ | ⬜ | [#55](https://github.com/MitchellSPeterson/OneSim/issues/55) | Blocks `expo-auth-session` |
| Camera | expo-camera | `ExpoCamera` | ⛔ | ⬜ | [#58](https://github.com/MitchellSPeterson/OneSim/issues/58) | |
| File system | expo-file-system | `FileSystem`, `ExponentFileSystem` | 🟠 | ⬜ | [#8](https://github.com/MitchellSPeterson/OneSim/issues/8), [#53](https://github.com/MitchellSPeterson/OneSim/issues/53) | Documents, Caches and an empty, read-only Bundle survive reloads. The Node guest supports modern and legacy HTTP(S) downloads and binary and multipart uploads, including progress, cancellation and download resume. Resume tokens are session-local and transfers run while the guest is alive. iOS background-session delivery, native resume tokens, pickers, preview and watchers are unavailable. |
| Secure store | expo-secure-store | `ExpoSecureStore` | 🟡 | ⬜ | [#9](https://github.com/MitchellSPeterson/OneSim/issues/9) | Per-session store, kept across reloads; `modules.simulate securestore` seeds keys (`null` deletes); no biometrics |
| SQLite | expo-sqlite | `ExpoSQLite` | 🟠 | ⬜ | [#53](https://github.com/MitchellSPeterson/OneSim/issues/53) | SQLite files live in the session sandbox and survive reloads. Supports memory databases, statements, transactions, serialization, asset import, async file backup, and changeset creation and application. Uses Node 24.10+ and requires 24.16+ for serialization and memory backup. Async queries run on the guest thread. Native extensions, change listeners, query interruption, sync file backup, and changeset inversion are unavailable. Sessions track all tables or selected tables. They cannot toggle tracking or expand from selected tables to all tables. SQL `ATTACH` accepts literal absolute sandbox paths and `:memory:`. |
| Notifications | expo-notifications | `ExpoNotificationScheduler`, `ExpoNotificationPermissionsModule`, `ExpoNotificationPresenter`, `ExpoNotificationsHandlerModule`, `ExpoNotificationsEmitter`, `ExpoBadgeModule`, `ExpoNotificationCategoriesModule`, `ExpoBackgroundNotificationTasksModule`, `NotificationsServerRegistrationModule`, `ExpoPushTokenManager` | 🟠 | ⬜ | [#54](https://github.com/MitchellSPeterson/OneSim/issues/54) | Local scheduling, settings, delivery and responses. OneSim draws its own permission dialog and expandable banner. APNs tokens, Focus, lock screen, attachment previews and the system Notification Center UI are unavailable. Push payloads use explicit simulation. |
| Image picker | expo-image-picker | | ⬜ | ⬜ | [#51](https://github.com/MitchellSPeterson/OneSim/issues/51) | |
| Document picker | expo-document-picker | | ⬜ | ⬜ | [#51](https://github.com/MitchellSPeterson/OneSim/issues/51) | |
| Media library | expo-media-library | | ⬜ | ⬜ | [#51](https://github.com/MitchellSPeterson/OneSim/issues/51) | |
| Audio | expo-audio | `ExpoAudio` | 🟠 | ⬜ | [#52](https://github.com/MitchellSPeterson/OneSim/issues/52) | Node iOS player, playlists, status and lifecycle, URI preload, permission-controlled tone/silence recording and PCM streams. macOS uses AVFoundation for sampling and optional audible output (SIMCORE_AUDIO_OUT=1). The non-macOS FFmpeg fallback plays silently, uses FFmpeg’s default PCM settings, and is unverified in the repository’s current CI. Recording supports WAV, CAF, AIFF and M4A from generated PCM. Other recording codecs, hardware routes, pitch quality, session mixing and lock-screen integration are unavailable. |
| Video | expo-video | `ExpoVideo` | 🟠 | ⬜ | [#52](https://github.com/MitchellSPeterson/OneSim/issues/52) | Node iOS finite local files and downloaded HTTP assets, decoded VideoView frames, tracks, thumbnails, seek/rate/loop, cache management, OneSim controls and fullscreen. macOS uses AVFoundation, other native hosts require ffprobe and ffmpeg. Adaptive/live streams, DRM, alternate audio/subtitle rendering, native frame analysis, PiP, system routes, timecodes and system fullscreen orientation are unavailable. Neither playback module is available in the browser guest. |
| Sensors | expo-sensors | | ⬜ | ⬜ | [#158](https://github.com/MitchellSPeterson/OneSim/issues/158) | |
| Blur | expo-blur | `ExpoBlur` | 🟠 | 🟠 | [#158](https://github.com/MitchellSPeterson/OneSim/issues/158) | Fitted to iOS 26.5 for `default`/`light`/`dark`/`systemMaterial`. Android draws the tint used by the default blur method. Target-based blur is pending. |
| Linear gradient | expo-linear-gradient | `ExpoLinearGradient` | ✅ | 🟠 | | `colors`, `locations`, `start`/`end`. Android supports uniform corner rounding. |
| Localization | expo-localization | `ExpoLocalization` | ✅ | ⬜ | | Fixed en-US / USD / US units / gregorian; time zone from the host `TZ` (else America/Los_Angeles); no change events |
| Crypto | expo-crypto | `ExpoCrypto` | ✅ | ⬜ | | Digest (SHA-1/256/384/512, MD5), random bytes, UUID |
| Crypto AES | expo-crypto/aes | `ExpoCryptoAES` | ⛔ | ⬜ | [#158](https://github.com/MitchellSPeterson/OneSim/issues/158) | The classes exist so `expo-crypto` imports; every call rejects as unsupported |
| Application | expo-application | `ExpoApplication` | 🟡 | ⬜ | | Name, id, version and build from the app config; installation time is session start; fixed vendor id |
| Network | expo-network | `ExpoNetwork` | 🟡 | ⬜ | | Always Wi-Fi, connected, 192.168.1.2, airplane mode off; no `simulate` key or change events yet |
| Battery | expo-battery | `ExpoBattery` | 🟡 | ⬜ | | Full at 100%; `simulate battery {level, state, lowPowerMode}` updates it and emits the change events |
| Brightness | expo-brightness | `ExpoBrightness` | 🟡 | ⬜ | | Value kept in session state (default 0.5); permission always granted; no effect on rendering |
| Screen orientation | expo-screen-orientation | `ExpoScreenOrientation` | 🟡 | ⬜ | | Portrait only: `DEFAULT`, `PORTRAIT`, `PORTRAIT_UP` locks resolve, any other lock rejects as unsupported; no orientation change events |
| Sharing | expo-sharing | | ⬜ | ⬜ | [#55](https://github.com/MitchellSPeterson/OneSim/issues/55) | |
| Auth session | expo-auth-session | | ⬜ | ⬜ | [#55](https://github.com/MitchellSPeterson/OneSim/issues/55) | Needs expo-web-browser |
| Local authentication | expo-local-authentication | `ExpoLocalAuthentication` | 🟡 | ⬜ | | Face ID enrolled; `simulate localauth {success, error?}` sets the next result; `authenticateAsync` emits `module.called` |
| Contacts | expo-contacts | | ⬜ | ⬜ | [#56](https://github.com/MitchellSPeterson/OneSim/issues/56) | |
| Calendar | expo-calendar | | ⬜ | ⬜ | [#56](https://github.com/MitchellSPeterson/OneSim/issues/56) | |
| Store review | expo-store-review | `ExpoStoreReview` | 🟡 | ⬜ | | Available; `requestReview` emits `module.called` and shows nothing |
| Tracking transparency | expo-tracking-transparency | `ExpoTrackingTransparency` | 🟡 | — | | iOS only. Permission key `tracking` (`simulate permissions {tracking}`); advertising id is the zero UUID (JS returns null) |
| Mail composer | expo-mail-composer | | ⬜ | ⬜ | [#56](https://github.com/MitchellSPeterson/OneSim/issues/56) | |
| SMS | expo-sms | | ⬜ | ⬜ | [#56](https://github.com/MitchellSPeterson/OneSim/issues/56) | |
| Speech | expo-speech | | ⬜ | ⬜ | [#56](https://github.com/MitchellSPeterson/OneSim/issues/56) | |
| Print | expo-print | | ⬜ | ⬜ | [#56](https://github.com/MitchellSPeterson/OneSim/issues/56) | |
| Maps | expo-maps | | ⬜ | ⬜ | [#58](https://github.com/MitchellSPeterson/OneSim/issues/58) | |
| Task manager / background task | expo-task-manager / expo-background-task | `ExpoTaskManager`, `ExpoBackgroundTask` | 🟠 | ⬜ | [#54](https://github.com/MitchellSPeterson/OneSim/issues/54) | Session-persistent iOS registrations and explicit background worker execution. Headless launches run in a fresh guest. Network, power and OS scheduling decisions use explicit triggers. The pinned iOS module emits no JS expiration callback. |
| Updates | expo-updates | | ⬜ | ⬜ | [#158](https://github.com/MitchellSPeterson/OneSim/issues/158) | |
