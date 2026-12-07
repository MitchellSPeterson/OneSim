[OneSim](../README.md) / [Documentation](README.md)

# JSON-RPC API v2

The API lets test runners, DemoKit, and other clients control a OneSim session over WebSocket. The [TypeScript SDK](../sdk/typescript/README.md) wraps this API. Both transports share the same host. For JSON lines over stdin and stdout, see the [v1 stdio API](protocol.md#a-external-api-client--host).

Start the WebSocket server from a checkout.

```sh
cargo run -p onesim-cli -- serve --listen 127.0.0.1:3030
```

Connect to `ws://127.0.0.1:3030/`. Each text frame carries one JSON-RPC 2.0 object. Clients share the host’s sessions, and the server sends events as JSON-RPC notifications.

> [!IMPORTANT]
> Keep the server bound to loopback. The API has no authentication.

## Handshake and versioning

First call on a connection MUST be `initialize`:

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2.0","client":{"name":"demokit","version":"1.0"}}}
→ {"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2.0","server":{"name":"onesim","version":"0.2.0"},
   "capabilities":{"frameworks":["swiftui","react-native"],"platforms":["ios"],"methods":[...],"events":[...],
                   "devices":[...names],"screenshotFormats":["png"],"fonts":"apple"|"fallback","symbols":"..."}}}
```

The server accepts any `2.x` and answers with its own version; another major → error `protocol_version`.
Any other method before `initialize` → error `invalid_state`.

## Errors

JSON-RPC errors use `code` -32602 (invalid params), -32601 (method not found), -32700 (parse),
-32600 (invalid request), or -32000 (OneSim error). `error.data.code` always carries the
OneSim code: `bad_request`, `not_found`, `invalid_state`, `unsupported`, `build_failed`,
`runtime_error`, `timeout`, `protocol_version`, `method_not_found`. `error.data` may add
`sessionId` and `details`.

## Sessions

A session is one running app: its own guest process, device configuration, state, and event
stream. Ids are strings (`"s1"`).

| method | params | result |
|---|---|---|
| `session.create` | `{"framework":"expo"\|"react-native"\|"swiftui"\|"compose","platform"?:"ios"\|"android","device"?,"osVersion"?:"27.2"\|"26.5","appearance"?,"dynamicTypeSize"?,"metroUrl"?,"appPath"?,"rootView"?,"viewport"?:{width,height},"scale"?,"launchURL"?,"load"?:false}` | `{"sessionId","status":"created"}`; with `"load": true` it also loads (like `runtime.load`) and returns `"status":"running"` |
| `session.list` | – | `{"sessions":[SessionInfo]}` |
| `session.get` | `{"sessionId"}` | `SessionInfo` |
| `session.destroy` | `{"sessionId"}` | `{}` (stops if running, frees the id) |

`SessionInfo`: `{"sessionId","framework","platform","device","viewport":{width,height},"scale","appearance","status","treeVersion","metroUrl"?,"appPath"?,"scenePhase"?}` (`scenePhase` for SwiftUI and React Native).
`launchURL` (SwiftUI, and React Native on iOS) launches the app to open that URL: SwiftUI's `onOpenURL` gets it after the first frame; React Native reads it as `Linking.getInitialURL` (Expo Router starts at its route).
Expo uses iOS by default. Pass `"platform": "android"` for Expo on Android. SwiftUI targets iOS and Compose targets Android.
Device names accept a display name or profile slug. The defaults are `iphone-18-pro` on iOS and `pixel-10a` on Android.
`osVersion` selects iOS `"27.2"` or `"26.5"`, with `"27.2"` as the default. For Android, `session.get` reports `"17"`.

## Runtime lifecycle

Status values: `created`, `starting`, `running`, `paused`, `stopping`, `stopped`, `failed`, `crashed`.

| method | params | result |
|---|---|---|
| `runtime.load` | `{"sessionId","metroUrl"?,"appPath"?}` (overrides the create params) | `{"status":"running"}` after the first rendered tree |
| `runtime.reload` | `{"sessionId"}` | `{"status":"running"}` (React Native: full JS reload; SwiftUI: `unsupported`) |
| `runtime.pause` | `{"sessionId"}` | `{"status":"paused"}`: the guest process is suspended; input and reload fail with `invalid_state` until resumed; screenshots show the last frame |
| `runtime.resume` | `{"sessionId"}` | `{"status":"running"}` |
| `runtime.stop` | `{"sessionId"}` | `{"status":"stopped"}` |
| `runtime.status` | `{"sessionId"}` | `{"status","treeVersion","errors":[{"message","source"}]}` |
| `runtime.tick` | `{"sessionId","dtMs":number}` | `{"clockMs":number,"animating":bool}` (advance the deterministic animation clock by one step) |
| `runtime.wait` | `{"sessionId","ms":number}` | `{"clockMs":number,"animating":bool}` (step the deterministic animation clock in 16 ms frames) |

## Input

Targets are points `{"x","y"}` or a semantic selector `{"element": "<UiNode id>"}` /
`{"label": "<accessibility label>"}` (same resolution as the CLI `--click LABEL`). Every input
call returns after the app has settled (same rule as v1 `send_pointer_event`).

Live viewers: `input.tap`, `input.press`, `input.scroll`, `render.screenshot` and `render.frame` accept
`"settle": false`. React Native then skips every wait for the guest (the next tree, the quiet window:
150 ms to 2 s per call): touches return once sent, snapshots take one layout pass. Trees the guest
commits afterwards arrive as `render.updated`; fetch another frame then.
SwiftUI and Compose still send their settle rounds (geometry, shape sizes, `scroll_position`, text layouts) but do not wait for the answers. Keep the default for deterministic screenshots.

| method | params | result |
|---|---|---|
| `input.tap` | target | `{"hit": <id or null>}` |
| `input.press` | target + `"durationMs"?` (default 500) | `{"hit"}` (down, wait, up) |
| `input.type` | `{"sessionId","text","source"?:"scripted"\|"human"}` (focused text field; `scripted`, the default, inserts the text as given, `human` types it as a person on the software keyboard: a letter typed while Shift is on is a capital) | `{}` |
| `input.key` | `{"sessionId","key":"enter"\|"backspace"}` | `{}` |
| `input.scroll` | target + `{"dx","dy"}` points (positive dy reveals later content) | `{}` |
| `input.swipe` | `{"sessionId","from":{x,y},"to":{x,y},"durationMs"?}` | `{}` (v0.2: delivered as a scroll of `from - to` at `from`) |
| `input.drag` | `{"sessionId","phase":"begin"\|"move"\|"end","x","y","timeMs"?}` | `{"changed":bool}` (incremental finger drag; `timeMs` defaults to the session's `clockMs`) |

All input params also carry `"sessionId"`.

## Rendering

| method | params | result |
|---|---|---|
| `render.screenshot` | `{"sessionId","format"?:"png","scale"?:number,"width"?,"height"?}` | `{"format":"png","width","height","data":"<base64>"}`; `width`/`height` resize the image (aspect kept if only one), `scale` overrides device pixels per point |
| `render.frame` | `{"sessionId"}` | `{"treeVersion","width","height","data"}` (screenshot + tree version, for streaming) |
| `render.backend` | `{"sessionId","renderer"?:"auto"\|"gpu"\|"cpu"}` | `{"backend":"cpu"\|"gpu","adapter","limitations":[...],"fallbackReason":string\|null,"frames","lastFrameMs":{"encode","gpu","readback"}}`; `renderer` switches this session's screenshot backend first (`auto` = try GPU, else CPU). See [rendering.md](rendering.md) |
| `render.tree` | `{"sessionId"}` | `{"treeVersion","root": UiNode}` |
| `render.inspect` | `{"sessionId"}` + `{"element"}` or `{"x","y"}` | `{"node": UiNode (with children), "path":[ids root→node]}` |

`UiNode`: `{"id","kind","role","label"?,"text"?,"value"?,"frame":{x,y,width,height},"action"?,"focused"?,"disabled"?,"accessibility"?,"children":[...]}`. `accessibility` is the extra semantics from [protocol section U](protocol.md).
`id` is stable for the life of the element (React Native: the reactTag; SwiftUI: the structural path).

## Device

| method | params | result |
|---|---|---|
| `device.list` | – | `{"devices":[{"name","displayName","viewport","scale","safeArea":{top,bottom}}]}` |
| `device.set` | `{"sessionId","device"}` | `SessionInfo` (viewport, scale and chrome change; the app gets a dimensions change) |
| `device.rotate` | `{"sessionId","orientation":"portrait"\|"landscape"}` | `unsupported` in v0.2 for anything but `portrait` |
| `device.appearance` | `{"sessionId","mode":"light"\|"dark"}` | `{}` |
| `device.pasteboard` | `{"sessionId","items":["text"]}` | `{}` (SwiftUI: replaces the app's pasteboard, what `PasteButton` pastes; also seeds relaunches; `unsupported` for other frameworks) |
| `device.keyboard` | `{"sessionId","visible":false}` | `{}` (hide = blur the focused field; `true` without a focused field → `invalid_state`) |

## App lifecycle (SwiftUI)

| method | params | result |
|---|---|---|
| `app.setScenePhase` | `{"sessionId","phase":"active"\|"inactive"\|"background"}` | `{"phase"}` once the app is there: `active` and `background` pass through `inactive`, one tree per step, as on iOS (React Native: AppState) |
| `app.openURL` | `{"sessionId","url"}` | `{"phase"}` after every `onOpenURL` ran; an app not in front comes forward first (it gets the URL while `inactive`, then becomes `active`). React Native (iOS): `Linking`'s `url` event and expo-linking's `onURLReceived` |
| `app.continueUserActivity` | `{"sessionId","activityType","attributes"?:{...}}` | `{"phase"}` after the SwiftUI guest receives the activity. A backgrounded app receives it while `inactive`, then becomes `active`. |

A URL needs a scheme (`app:...`, `https://...`), else `bad_request`. While the app is not `active`, `input.*`
calls fail with `invalid_state`, as a backgrounded app gets no touches. Other frameworks answer `unsupported`.
The guest side (scenePhase, `UIApplication` notifications, the delegate adaptor) is in
[protocol.md section V](protocol.md#v-v1-additions-for-swiftui-scenes-and-the-app-lifecycle).
User activities require a nonempty activity type. The Darwin guest accepts JSON attributes and delivers the activity to visible matching handlers. [Guest wire and attributes](protocol.md#y-swiftui-refresh-and-user-activities)

## Native modules (React Native)

| method | params | result |
|---|---|---|
| `modules.list` | `{"sessionId"}` | `{"modules":[{"name","package"?,"status":"implemented"\|"simulated"\|"unsupported","methods":[...],"events":[...],"permissions"?:[...]}]}` |
| `modules.simulate` | `{"sessionId","module","state":{...}}` | `{}`: set simulated platform state, e.g. `{"module":"location","state":{"latitude":37.33,"longitude":-122.03}}`, `{"module":"clipboard","state":{"text":"hi"}}`, `{"module":"permissions","state":{"location":"granted"\|"denied"\|"undetermined"}}`, `{"module":"securestore","state":{"token":"abc"}}` (seeds expo-secure-store; `null` deletes a key; not re-applied on reload) |

On iOS, `modules.simulate` can replace document fixtures with `{"module":"documents","state":{"files":[{"name":"notes.txt","text":"Field notes"}]}}`. Seed media with `{"module":"medialibrary","state":{"reset":true,"add":[{"filename":"sample.png","base64":"…"}]}}`. Set a camera fixture with `{"module":"imagepicker","state":{"camera":{"filename":"sample.png","base64":"…"}}}`. Permissions, selection and change events use the same session library across all three Expo packages. See [the guest protocol](protocol.md) for metadata and limited access.

Unsupported calls print a diagnostic on the guest's stderr, e.g.

```
OneSim: ExpoCamera is not supported.

Module: expo-camera
Method: requestCameraPermissionsAsync
```

and reject (async) / throw (sync) with the first line as the message; one `runtime.error` and one
`module.unsupported` event per module + method. Simulated `simulate` state survives reloads.

Notes: `session.create` with `load: true` that fails keeps the session (`error.data.sessionId`).
`render.screenshot` with both `width` and `height` fits inside both, keeping the aspect ratio;
images over 8192 px are rejected (`bad_request`). `treeVersion` is 0 before the first tree.

## Events

Clients subscribe per session; the server pushes JSON-RPC notifications:

```json
{"jsonrpc":"2.0","method":"event","params":{"sessionId":"s1","seq":12,"name":"render.updated","time":1731900000123,"data":{"treeVersion":7}}}
```

| method | params | result |
|---|---|---|
| `events.subscribe` | `{"sessionId","names"?:[...],"since"?:<seq>}` | `{"subscribed":true,"lastSeq"}`; with `since`, buffered events with `seq > since` are replayed first, in order (buffer: last 1000 per session) |
| `events.unsubscribe` | `{"sessionId"}` | `{}` |

`seq` increases by 1 per event within a session; delivery order is `seq` order. A client that
reconnects calls `events.subscribe` with the last `seq` it saw.

| event | data |
|---|---|
| `runtime.ready` | `{"treeVersion"}` first tree after load or reload |
| `runtime.error` | `{"message","source"}` guest/host error (guest stderr logging is not an event; it stays in `runtime.status.errors`) |
| `runtime.stopped` | `{"reason":"stopped"\|"crashed"\|"failed"}` (`failed` = exited before its first tree) |
| `runtime.paused` / `runtime.resumed` | `{}` |
| `bundle.loaded` / `bundle.reloaded` | `{"url"?}` |
| `bundle.error` | `{"message"}` |
| `refresh.applied` | `{}` Fast Refresh update applied |
| `render.updated` | `{"treeVersion"}` coalesced: at most one per 16 ms |
| `navigation.changed` | `{"route","params"?,"stack"?:[routes]}` React Navigation / Expo Router focused route |
| `user_activity.changed` | `{"id","activityType","active","attributes"?}` A visible SwiftUI view changed its advertised activity. `attributes` is present when the activity is active. |
| `module.unsupported` | `{"module","method","package"?}` once per module+method |
| `pasteboard.changed` | `{"items"}` the SwiftUI app replaced the pasteboard (the share sheet's Copy) |
| `module.called` | `{"module","method","args"}` simulated modules with observable side effects (haptics, clipboard writes, SwiftUI `openURL` with `module` `OpenURLAction`, React Native `Linking.openURL` of another app's URL with `module` `Linking`, share-sheet activities with `module` `ShareSheet`); `module` is the native module name (`ExpoHaptics`) |

## Guest wire additions (host ↔ React Native guest)

- Guest → host `{"type":"modules","modules":[...]}` once after boot (same shape as `modules.list`).
- Guest → host `{"type":"event","name":"navigation.changed"|"module.unsupported"|"module.called",...,"detail":{...}}` (existing event line).
- Host → guest `{"type":"simulate","module":"...","state":{...}}`.

### Browser, authentication and sharing on iOS

Use `modules.simulate` with module `webbrowser` and state `{"navigate":"webshare://return?code=fixture"}` to navigate an open session. A matching auth callback resolves the pending promise. Simulated HTTP(S) redirects match the configured endpoint to avoid accepting an intermediate login page. Replay after reload ignores navigation. The browser and share activity events carry empty argument arrays so shared content, callback parameters, cookies and authorization headers stay private.

Set `{"follow":true}` before opening a session to follow a loopback OAuth fixture on the Node host. Follow mode handles up to 20 redirects. Headers and cookies are confined to the initial origin and dropped after an origin change. Normal sessions reuse an origin-scoped cookie store. Ephemeral sessions discard it after dismissal. Remote destinations can be driven with `navigate`.

Module `sharing` accepts `{"payloads":[{"shareType":"text","value":"Hello","mimeType":"text/plain"}]}` or `{"payloads":null}`. Apps with the sharing extension enabled can read or clear these simulated incoming items across reloads.

### Expo communication simulation on iOS

| Module | Example state | Effect |
|---|---|---|
| `mail` | `{"available":true,"clients":["message://","ms-outlook://"]}` | Enable the draft editor and set installed client schemes. The default matches simulator availability. Client queries also respect the app's declared schemes. |
| `sms` | `{"available":true}` | Enable the text message editor. Both composers emit a local `module.called` event when the user chooses Send. Set `result:"failed"` on either service to reject Send or `result:null` to restore success. |
| `permissions` | `{"contacts":"limited","calendar":"granted"}` | Set `contacts`, `calendar`, `calendarWriteOnly` or `reminders` to `granted`, `denied` or `undetermined`. Contacts additionally accepts `limited`. Calendar access uses the app's Info.plist or config plugin. |
| `contacts` | `{"add":[{"id":"atlas","givenName":"Atlas"}],"allowed":["atlas"]}` | Change the session address book. Other operations are `update`, `remove` and `reset:true`. Limited access exposes allowed contacts. |
| `calendar` | `{"add":[{"id":"external-visit","title":"Visit","startDate":"2030-01-02T12:00:00.000Z","endDate":"2030-01-02T13:00:00.000Z","attendees":[{"name":"Example","isCurrentUser":true,"status":"pending"}]}]}` | Apply an atomic batch to the local event store. Use `update` with event record patches, `remove` with event IDs, or `reset:true` to clear events before applying the batch. Add events to the default calendar or supply an existing `calendarId`. Imported IDs are scoped to events. IDs of the form `event-123` are reserved for guest-created events. |
| `speech` | `{"instant":true}` | Drain the utterance queue with accelerated timing. Supply `voices` to replace the available voice records. |
| `print` | `{"printers":[{"name":"Office","url":"ipp://office"}],"result":"completed"}` | Configure the simulated printers and job result. Other results are `cancelled`, `failed` and `null` for interactive selection. |

### Expo notification and task simulation on iOS

Pass these module names and state objects to `modules.simulate`. Each action runs once, including across a guest reload.

| Module | State | Effect |
|---|---|---|
| `permissions` | `{"notifications":"granted"}` | Set the general permission. Also accepts `denied` and `undetermined`. |
| `notifications` | `{"authorization":"provisional","settings":{"allowsPreviews":2}}` | Set authorization and individual iOS notification settings. Other authorization values are `notDetermined`, `denied`, `authorized` and `ephemeral`. |
| `notifications` | `{"fire":"next"}` | Deliver the earliest pending notification immediately. An identifier selects that request instead. |
| `notifications` | `{"respond":{"id":"edition","action":"reply","userText":"Thanks"}}` | Respond to a presented notification. Omit the action for a normal tap. Set `launch:true` inside `respond` to start a fresh guest with that response. |
| `notifications` | `{"dismiss":"edition"}` | Remove the banner and delivered record. |
| `notifications` | `{"push":{"aps":{"content-available":1},"body":{"edition":1}},"launch":"background"}` | Inject an APNs-shaped payload. A background launch starts a fresh worker for registered notification tasks. Omit `launch` to use the current app state. |
| `backgroundtask` | `{"run":"now","launch":"background"}` | Execute registered processing tasks in a fresh background worker. Use `run:"due"` to honor the requested interval. Omit `launch` to use the current worker. |
| `backgroundtask` | `{"expire":true}` or `{"status":"restricted"}` | Expire an active worker or simulate the restricted iOS Simulator. The default simulated device is available. |

`task.finished` reports the event ID, task name and result (`newData`, `noData` or `failed`). A simulated notification sound produces `notification.presented` with its identifier and sound type.
