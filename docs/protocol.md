# OneSim Protocol (v1)

Three boundaries. All JSON is UTF-8; "JSON lines" = one JSON object per `\n`-terminated line.

```
client ──(A: external API, JSON lines over `onesim serve` stdin/stdout)──▶ onesim host
host   ──(B: guest wire, JSON lines over child process pipes)──▶ app process (guest)
guest  ──(C: C ABI, libonesim_runtime.a)──▶ Swift compatibility module
```

The host owns layout, rendering, hit testing, screenshots and UI inspection.
The guest (one OS process per session) owns app code execution and state.

The `SIMCORE_*` environment variables, guest property names, and C ABI symbols retain their original names for compatibility.

---

## A. External API (client ↔ host)

Request: `{"id": <u64>, "method": "<name>", "params": {...}}`
Response: `{"id": <u64>, "ok": true, "result": {...}}` or
`{"id": <u64>, "ok": false, "error": {"code": "<code>", "message": "..."}}`

Error codes: `bad_request`, `not_found` (unknown session), `invalid_state`,
`unsupported` (capability error), `build_failed`, `runtime_error`, `timeout`,
`protocol_version`.

First request MUST be `hello`: params `{"protocol_version": 1}` → result
`{"protocol_version": 1, "server": "onesim", "version": "<crate version>"}`.
Mismatched major version → `protocol_version` error.

| method | params | result |
|---|---|---|
| `get_capabilities` | – | `{"frameworks":["swiftui"],"platforms":["ios"],"commands":[...],"headless":true}` |
| `create_session` | `{"framework":"swiftui","platform":"ios","app_path":"<file or dir>","root_view":"CounterView"?,"viewport":{"width":393,"height":852}?,"scale":2.0?,"appearance":"light"\|"dark"?,"dynamic_type_size":"large"?,"device":"iphone-18-pro"?,"os_version":"27.2"?,"launch_url":"app://x"?}` | `{"session_id":"s1"}` (`launch_url`: SwiftUI, section V, and iOS React Native, section H Linking) |
| `start_session` | `{"session_id"}` | `{"state":"running"}` (blocks until first tree or failure) |
| `stop_session` | `{"session_id"}` | `{"state":"stopped"}` |
| `get_session_status` | `{"session_id"}` | `{"session_id","state","framework","platform","app_path","viewport","scale","appearance","tree_version","scene_phase"}` |
| `set_viewport` | `{"session_id","width","height"}` | `{}` |
| `set_appearance` | `{"session_id","mode":"light"\|"dark"}` | `{}` |
| `set_scene_phase` | `{"session_id","phase":"active"\|"inactive"\|"background"}` | `{"scene_phase"}` (every framework, section V; SwiftUI scenes; React Native: AppState, section H) |
| `open_url` | `{"session_id","url"}` | `{"scene_phase"}` (SwiftUI, section V; iOS React Native: Linking, section H) |
| `continue_user_activity` | `{"session_id","activityType","attributes"?:{...}}` | `{"scene_phase"}` (SwiftUI, section Y) |
| `send_pointer_event` | `{"session_id","event":{"kind":"down"\|"up"\|"click","x","y"}}` | `{"hit": <node id or null>, "action": <bool>}` |
| `send_drag_phase` | `{"session_id","phase":"begin"\|"move"\|"end","x","y","time_ms"?:f64}` | `{"changed": <bool>}` (incremental finger drag; `time_ms` defaults to `clock_ms`) |
| `send_keyboard_event` | `{"session_id","event":{...,"source"?:"human"\|"scripted"}}` | `{}` (text editing in section D and SwiftUI physical keys in section Z) |
| `send_pencil_event` | `{"session_id","x","y","phase","pose"?}` | `{"handled":bool}` (SwiftUI, section Z) |
| `tick` | `{"session_id","dt_ms":f64}` | `{"clock_ms":f64,"animating":bool}` (advance deterministic clock by one step) |
| `wait` | `{"session_id","ms":f64}` | `{"clock_ms":f64,"animating":bool}` (advance clock in 1000/60 ms 60 Hz frames) |
| `capture_screenshot` | `{"session_id","path":"out.png"?,"scale"?:f64}` | `{"width","height","path"}` or `{"width","height","png_base64"}` |
| `inspect_ui_tree` | `{"session_id"}` | `{"tree_version", "root": UiNode}` |
| `get_errors` | `{"session_id"}` | `{"errors":[{"message","source"}]}` |
| `shutdown` | – | `{}` then host stops all sessions and exits |

Coordinates are in points (logical). Screenshots are `viewport * scale` pixels.

Session states: `created → starting → running → stopping → stopped`, plus
`failed` (build/launch error) and `crashed` (guest exited unexpectedly).
`click` = down+up at the same point. After an action, `send_pointer_event`
returns only once the guest has submitted the next tree (or 2 s timeout), so
a following `capture_screenshot` reflects the update.

`UiNode`: `{"id","kind","frame":{"x","y","width","height"},"opacity"?,"text"?,"role"?,"label"?,"action"?,"accessibility"?,"children":[...]}`
(`role`: `"button"`, `"text"`, `"image"`, `"none"`; `opacity` omitted when `1.0`). `accessibility` is section U.

---

## B. Guest wire (host ↔ app process)

Host launches the app executable with env:
`SIMCORE_SESSION_ID`, `SIMCORE_VIEWPORT=393x852`, `SIMCORE_APPEARANCE=light|dark`.

The guest runtime (Rust staticlib) on start `dup()`s fd 1 for the protocol and
then `dup2(2, 1)`, so app `print()` output goes to stderr and never corrupts the
wire. Host reads guest stderr into the session's log/errors.

Guest → host:
- `{"type":"hello","protocol":1}` — React Native: sent again each time the guest restarts (reload); the host then
  resends every `layout` frame and forgets the touch in progress
- `{"type":"tree","version":<u64>,"root":<ViewNode>}`
- `{"type":"error","message":"..."}`
- `{"type":"event","name":"module.called","detail":{"module":"OpenURLAction","method":"openURL","args":["<url>"]}}` — SwiftUI `openURL` handed to the system (nothing opens). The host forwards it to the client event stream.

Host → guest (guest stdin):
- `{"type":"action","id":<u64>,"version":<u64>}` — `version` = tree version the
  action id came from. Guest ignores actions whose version is not current.
- `{"type":"environment","appearance":"light"|"dark","viewport":{"width","height"},"dynamicTypeSize"?:"large","displayScale"?:number}` — guest re-evaluates and sends a new tree. An omitted `dynamicTypeSize` means `large`, including on updates. An omitted `displayScale` keeps the previous scale. The SwiftUI guest exposes these as `@Environment(\.dynamicTypeSize)` and `@Environment(\.displayScale)` and reads `SIMCORE_DYNAMIC_TYPE` and `SIMCORE_SCALE` at native launch.
- `{"type":"scene_phase","phase":"active"|"inactive"|"background"}` and `{"type":"open_url","url"}` — app lifecycle
  (SwiftUI: section V; React Native: AppState and Linking, section H); the guest answers each with a tree.
- `{"type":"continue_user_activity","activityType","attributes"?:{...}}` sends a simulated activity to SwiftUI (section Y). The guest answers with a tree.
- `{"type":"shutdown"}` — guest exits 0.

### ViewNode (normalized view tree, produced by Swift, consumed by Rust)

Every node: `{"kind": "...", "id": "<stable structural path>", "modifiers": [Modifier...]?, ...kind fields}`

| kind | fields |
|---|---|
| `text` | `"text": "Count: 1"` |
| `vstack` | `"spacing": f64?` (null = default 8), `"alignment": "leading"\|"center"\|"trailing"`, `"children": [...]` |
| `hstack` | `"spacing": f64?`, `"alignment": "top"\|"center"\|"bottom"`, `"children": [...]` |
| `zstack` | `"alignment": "center"\|"topLeading"\|"top"\|"topTrailing"\|"leading"\|"trailing"\|"bottomLeading"\|"bottom"\|"bottomTrailing"`, `"children"` |
| `spacer` | `"minLength": f64?` |
| `button` | `"action": <u64>`, `"label": <ViewNode>` |
| `color` | `"color": Color` (greedy fill) |
| `rectangle` | – (greedy, filled with current foreground color, default primary) |
| `empty` | – (EmptyView, zero size) |

Color: `{"r":0..1,"g":0..1,"b":0..1,"a":0..1}` or `{"semantic":"primary"|"secondary"|"accent"|"background","a"?:number}`.
For a semantic color, the host resolves the color for the current appearance and multiplies its alpha by `a` (default 1).

Modifiers are applied in array order, innermost first (same as Swift source order):

| modifier | shape |
|---|---|
| padding | `{"padding":{"top","leading","bottom","trailing"}}` (Swift default edges = 16) |
| frame | `{"frame":{"width"?,"height"?,"minWidth"?,"maxWidth"?,"minHeight"?,"maxHeight"?,"alignment":"center"...}}` (`maxWidth: .infinity` → `1e308`... use JSON `"inf"` string) |
| foregroundColor | `{"foregroundColor": Color}` (inherited by descendants) |
| background | `{"background": ViewNode}` (sized to the modified view) |
| cornerRadius | `{"cornerRadius": f64}` (clips) |
| opacity | `{"opacity": f64}` |

Infinite values are encoded as the string `"inf"`.

Default style (host): system font 17pt, primary = black/white, accent = #007AFF
(light) / #0A84FF (dark), background = white / black. Default button style
renders its label in accent color. Root view is proposed the full viewport and
centered in it.

---

## C. C ABI (`crates/onesim-runtime`, header `simcore_runtime.h`)

```c
#include <stdint.h>
#include <stddef.h>

// Called on the thread that calls run or handle_line.
typedef void (*simcore_action_cb)(void *ctx, uint64_t action_id);
typedef void (*simcore_env_cb)(void *ctx, const char *appearance, double width, double height);

// Must be called once, first. Sets up the protocol fd and sends hello.
// Returns 0 on success, nonzero on failure (see simcore_last_error).
int32_t simcore_runtime_init(void);

// Register callbacks. ctx is passed back verbatim; it must stay valid until run returns.
void simcore_runtime_set_callbacks(void *ctx, simcore_action_cb on_action, simcore_env_cb on_env);

// Send a view tree. Rust copies `json` before returning; caller keeps ownership.
// `version` must increase monotonically. Returns 0 on success.
int32_t simcore_submit_tree(const uint8_t *json, size_t len, uint64_t version);

// Report a non-fatal error to the host. Rust copies `msg`.
void simcore_report_error(const char *msg);

// Blocking event loop: reads host messages, invokes callbacks on this thread,
// returns 0 after `shutdown` or stdin EOF.
int32_t simcore_runtime_run(void);

// Process one host line in a guest-owned event loop. Returns 0 on shutdown, 1 otherwise.
int32_t simcore_runtime_handle_line(const char *line);

// Thread-local last error; pointer valid until the next simcore_* call on this thread. Do not free.
const char *simcore_last_error(void);
```

All Swift values cross as bytes/C strings; no Swift objects or pointers to
temporaries are retained by Rust. Single-threaded: all calls from one thread.
`simcore_runtime_set_wake` registers the read end of a pipe. `simcore_runtime_run` polls it with stdin
and runs the callback on that same thread. The native Swift guest uses its main run loop and
`simcore_runtime_handle_line` so Swift concurrency and Dispatch completions can run between host messages.

---

## D. v1 additions: showcase API surface (additive, protocol version stays 1)

Hosts ignore unknown modifier keys. Guests never send kinds a host doesn't list in `get_capabilities`.

### New ViewNode kinds

| kind | fields |
|---|---|
| `shape` | `"shape": "rectangle"\|"circle"\|"capsule"\|"roundedRectangle"`, `"cornerRadius"?`, `"fill"?: Color`, `"stroke"?: {"color": Color, "lineWidth"}`. Greedy like `rectangle`. Neither fill nor stroke means fill with the current foreground style. Section R extends both paint fields. (`rectangle` kind stays accepted.) |
| `divider` | – (hairline, 1px at device scale, separator color; spans the cross axis of the enclosing stack) |
| `scroll` | `"axis": "vertical"\|"horizontal"`, `"child": ViewNode`. Child is proposed unbounded on the axis. Host keeps the scroll offset per node id across trees; it changes via `scroll` pointer events. Clips. |
| `list` | `"style": "insetGrouped"\|"grouped"\|"plain"\|"inset"\|"sidebar"`, `"sections": [{"header": String?, "footer": String?, "rows": [ViewNode]}]` (view headers, collapsible sections and row state: section T). Rows outside any `Section` form their own headerless section. `ForEach`/`if` inside lists are already flattened into rows by the guest. Scrolls like `scroll` (vertical). |
| `navigation` | `"title": String?`, `"displayMode": "large"\|"inline"`, `"back": {"action": u64, "label": String}?`, `"depth"?: usize`, `"screenId"?: String`, `"backSwipe"?: u64`, `"under"?: ViewNode`, `"content": ViewNode`. Optional `"chrome"` carries the active screen’s toolbar and search configuration. `"depth"`, `"screenId"`, `"backSwipe"`, and `"under"` carry the stack depth, push/pop transition key, interactive left-edge swipe action, and previous screen subtree for parallax/swipe-back. |
| `toggle` | `"isOn": bool`, `"action": u64` (flips it), `"label": ViewNode`, `"disabled"?: bool` |
| `stepper` | `"label": ViewNode`, `"decrement": u64?`, `"increment": u64?` (null = at bound, rendered disabled) |
| `text_field` | `"placeholder": String`, `"text": String`, `"field": u64` |

Navigation `chrome` has an optional `items` array of `{region, content}` records. The `region` is
`leading`, `principal`, `trailing`, or `bottom` and `content` is a ViewNode. The optional
`navigationBarVisibility`, `bottomBarVisibility`, `navigationBarBackgroundVisibility`, and
`bottomBarBackgroundVisibility` fields accept `automatic`, `visible`, or `hidden`.
`navigationBarBackground` and `bottomBarBackground` accept shape paint. `titleMenu` is an
optional ViewNode. Optional `search` contains a text-field ViewNode in `field` and a `cancel` ViewNode during
presentation. The guest sends `placement` as `drawer`, `always`, `toolbar`, or `principal`. The host
currently uses the drawer for each placement. Search focus and edits use the text input wire actions. A text field with `"search_field": true` has a search key that enables when the query is nonempty.

### `button` additions

`"style": "automatic"|"plain"|"bordered"|"borderedProminent"|"navigationLink"` (default automatic) and `"disabled": bool`. A `navigationLink` button is a row with a trailing chevron. Its label is primary-colored, not accent.

### New modifiers

| modifier | shape | notes |
|---|---|---|
| font | `{"font": {"style": "largeTitle"\|"title"\|"title2"\|"title3"\|"headline"\|"subheadline"\|"body"\|"callout"\|"footnote"\|"caption"\|"caption2"}}` or `{"font": {"size": f64, "weight": Weight}}` | inherited |
| fontWeight | `{"fontWeight": Weight}` (`bold()` → `"bold"`) | inherited; Weight = `ultraLight`…`black` |
| strikethrough | `{"strikethrough": bool}` | inherited |
| multilineTextAlignment | `{"multilineTextAlignment": "leading"\|"center"\|"trailing"}` | inherited |
| foregroundColor | also used for `foregroundStyle` | Semantic adds `"tertiary"`, `"separator"`, `"groupedBackground"`, `"secondaryGroupedBackground"` |
| overlay | `{"overlay": {"view": ViewNode, "alignment": Alignment}}` | proposed the modified view's size, drawn above |
| shadow | `{"shadow": {"color": Color, "radius", "x", "y"}}` | SwiftUI default color is black at 0.33 opacity |
| navigationTitle | `{"navigationTitle": String}` | informational; the guest also lifts it into `navigation.title` |

Text styles and weights follow Apple's iOS Dynamic Type "Large" defaults (body 17, largeTitle 34, title 28, title2 22, title3 20, headline 17 semibold, subheadline 15, callout 16, footnote 13, caption 12, caption2 11).

### Input additions

- Pointer event kind `"scroll"`: `{"kind":"scroll","x","y","dx","dy"}` in points. Scrolls the innermost scroll or list under the point, clamped.
- Tapping a `text_field` focuses it. The host tracks focus by node ID. A SwiftUI field with a `FocusState` binding publishes `"focused": bool` and versioned `"focus_action"` and `"blur_action"` callback IDs. On a new tree the host applies the focused field, if any. A tap that moves focus invokes the destination's focus action or the previous field's blur action. The destination's action also clears the other bindings.
- `send_keyboard_event` is now supported: `{"kind":"text","text":"abc"}` inserts at the end, and `{"kind":"key","key":"backspace"|"enter"}` deletes the last grapheme or performs the Return behavior below. It returns `unsupported` only for unknown keys, and `invalid_state` when nothing is focused.
- An event may carry `"source"` beside `kind`: `"scripted"` (the default, left out when serialized) inserts the text exactly as given; `"human"` types it as a person tapping the software keyboard does: a letter typed while Shift is on (the start of a sentence or line, per the field's auto-capitalization; never in a secure field) comes out a capital. Either way Shift then follows the field's auto-capitalization for what comes next. The CLI window sends `human`; `onesim run --type` and the API default to `scripted`.
- Guest wire, host → guest: `{"type":"text_input","field": u64, "version": u64, "text": "<full new text>"}`. The guest sets the bound String, re-evaluates, and sends a tree. It is version-gated like `action`.

SwiftUI text fields accept optional flat keys on `text_field`. `input_style` is
`automatic`, `plain`, `bordered`, or `rounded_border`. The optional
`input_border_shape` is `automatic`, `capsule`, or `rounded_rectangle`. A `prompt`
is a Text node and supersedes the placeholder visually. `axis: "vertical"`
enables multiline editing, and `editor: true` selects the flexible-height
TextEditor layout. `keyboard_type`, `autocapitalization`, `submit_label`, and
`content_type` are strings. `autocorrection_disabled` is a boolean. All fields
are optional and the legacy wire format still works. Secure input is passed to
the guest's binding as typed and is masked in the inspection tree and on screen.

### Device profile and platform chrome (host)

`create_session` accepts a `"device"` profile name (default `"iphone-18-pro"`: viewport 402×874 pt, scale 3, safe area top 62 / bottom 34). Every iPhone of the iOS 26.5 and 27.2 Simulators is a profile (iOS 27 status bar and keyboard height per profile where measured, `Device::ios27`) (`iphone-16`, `iphone-air`, `iphone-13-mini`, `iphone-se-3`, ...; the full list is `DEVICES` / `get_capabilities` `devices`); notch models have no `island`, the SE has a home button (classic status bar, no bottom inset, bottom-row keyboard icons). Lists, cards and titles use a 20 pt side margin on screens 414 pt or wider, else 16. Content is laid out inside the safe area. The screen background, a `navigation` bar background and a `list` background extend to the screen edges. The host draws an iOS status bar (time "9:41", battery) in the top inset. `viewport` and `scale` params still override. Profiles (geometry, safe area, island, status bar, keyboard height) live in `DEVICES` in `crates/onesim-render/src/device.rs`, shared with the Wasm build, and are listed by `get_capabilities` `devices`.

The guest reads `SIMCORE_APPEARANCE` at launch for `@Environment(\.colorScheme)`.

---

## E. v1 additions: SF Symbols, keyboard, Dynamic Island, shadows (additive)

### New ViewNode kinds

| kind | fields |
|---|---|
| `image` | `"systemName": String`, `"resizable": bool`, `"contentMode"?: "fit"\|"fill"`, `"scale"?: "small"\|"medium"\|"large"` (imageScale). A non-resizable image sizes from the inherited font (point size and weight) and its scale, like a glyph. A resizable image is greedy, or keeps its aspect ratio when `contentMode` is set. It is tinted with the inherited foreground color. |
| `label` | `"title": ViewNode`, `"icon": ViewNode`. iOS `Label`: icon then title. In a `list` row the icon sits in a fixed-width leading column and is tinted with the accent color unless a foregroundColor is set. The title stays primary. |

New modifier: `{"imageScale": "small"|"medium"|"large"}` (inherited). `Font` also supports `.weight(_:)` on text styles, emitted as `{"font": {"style": "footnote", "weight": "semibold"}}`.

Symbol rendering is a **host native-API capability**. On macOS hosts, symbols are rasterized from the system's SF Symbols, and nothing Apple-licensed is shipped in the repo. `get_capabilities` lists `"symbols": "system"|"bundled"|"placeholder"` and `"fonts": "system"|"bundled"`.

**Fallback chain (open-licensed; nothing Apple-licensed is bundled).** When Apple's resources are unavailable (non-macOS host) or `SIMCORE_FALLBACK=1` is set in the host process's environment (so macOS CI can test this path), the host uses:
- Fonts `"bundled"`: **Inter** (`assets/fonts/InterVariable.ttf`, SIL OFL 1.1, `assets/fonts/OFL.txt`), embedded in `onesim-render`, variable `wght` axis, with per-size letter-spacing (`inter_tracking_em`) fitted to the iOS/SF widths in `tests/fixtures/showcase-ios`. The SF path (`/System/Library/Fonts/SFNS.ttf`) is unchanged.
- Symbols `"bundled"`: **Phosphor Icons** (`assets/symbols/phosphor/{regular,bold,fill}`, MIT, `LICENSE`), rendered with resvg into the same alpha-mask pipeline as AppKit symbols. `crates/onesim-render/src/symbols_map.rs` maps SF Symbol name to Phosphor icon (~270 names). A `.fill` suffix selects the fill style, weight semibold or heavier the bold style, otherwise regular; `.circle` variants map to Phosphor's `*-circle` icons where they exist. The layout box approximates AppKit's (ink = icon units x 1.25 x pt / 256 x imageScale, plus a margin), so it differs from AppKit per glyph by a few percent.
- A name missing from the table (or any name when `"symbols"` is `"placeholder"`) draws the placeholder below and reports `unsupported_symbol`.

`Color` rgba gains an optional `"dark": [r, g, b]` (0..1): in dark appearance the host uses it instead of `r,g,b` (alpha unchanged), so adaptive system colors (`.red`, `.pink`, `.green`, `.blue`, ...) follow iOS 26 in dark mode.

Symbol sizing (matches iOS 26 frames, `tests/fixtures/showcase-ios/symbols.json`): the layout box of a non-resizable image is the symbol's
natural size at (inherited font size, weight, imageScale), i.e. AppKit's `NSImage.size` for `NSImage.SymbolConfiguration(pointSize:weight:scale:)`
(17pt regular star.fill = 22x20 box; iOS reports the 18x17.6 ink inside it). imageScale small/medium/large changes the glyph (~0.78/1.0/1.29x),
not the font. A resizable image takes the proposal; with `contentMode` it keeps the symbol's box aspect ratio (`fit` shrinks to fit,
`fill` occupies the whole proposal and crops). The glyph is rasterized at device scale into an alpha mask, tinted with the foreground color
and cached by (name, size, weight, scale, device scale, target size). In a list row, `label` puts the icon (imageScale large) centered in a
24pt leading column and starts the title 16pt later (title at row content x + 40); the row separator aligns with the title.
The default is a monochrome alpha mask tinted with the foreground. Hierarchical, palette, multicolor and gradient modes are section O. For a name with no mapping the
host draws a rounded-square outline placeholder and records one `get_errors` entry per name, `{"source":"host","message":"unsupported_symbol: ..."}`.

### Software keyboard (host chrome)

When a `text_field` is focused, the host draws the iOS keyboard for the device profile (light or dark). The keyboard rises from the bottom, so the bottom safe-area inset becomes the keyboard height (keyboard avoidance), and focused content stays above it. Key taps are ordinary pointer clicks on the keyboard:
- Letter, space and backspace keys edit the text through `text_input`.
- Return is `enter`: it sends the versioned `"submit_action"` (when present) so the guest can submit or move focus. Without a submit action a multiline field inserts a newline, a bound single-line field keeps focus, and a legacy unbound single-line field dismisses the keyboard.
- Shift toggles case. Auto-capitalization turns shift on at the start of the text and after ". ".

`send_keyboard_event` keeps working and bypasses the keys. `inspect_ui_tree` includes the keyboard as `kind: "keyboard"` with a child per key (`role: "key"`, `label`). The CLI `--click q` matches a key label when the keyboard is up.

### Dynamic Island and shadows

- Device profiles have `"island": {"x","y","width","height"}` (pt); the iPhone 17 and 18 Pro have one (the 18 Pro's is 95 pt wide). The host draws it as a black capsule above everything, matching the iOS Simulator screenshots.
- `shadow` is a true Gaussian blur, matching CALayer shadow rendering for SwiftUI's `shadow(radius:)` (radius → blur). It is computed offscreen per node and cached.

---

## F. v1 additions: Liquid Glass and Dynamic Type (additive)

### Dynamic Type

`create_session` accepts `"os_version"` (alias `osVersion`): the simulated iOS release, `"27.2"` (default) or `"26.5"` (`"27"` / `"26"` also parse). It selects the release's look in the host (list row padding, keyboard, Liquid Glass, status bar, scroll edge, alert colors: `crates/onesim-render/src/look.rs` and per-release branches beside the code) and is passed to guests as `SIMCORE_OS_VERSION` / `SIMCORE_OS_BUILD` (React Native reports it as `Platform.Version`, `expo-device` `osVersion`), with the profile slug as `SIMCORE_DEVICE`. `status` reports `os_version`. CLI: `onesim run|expo --ios 26.5`; web: `simcore_web_set_ios(index)` (0 = 26.5, 1 = 27.2). Each release is pinned to the Simulator runtime its references were captured on (`docs/compatibility/versions.json`).

`create_session` accepts `"dynamic_type_size"` (alias `dynamicTypeSize`): `xSmall|small|medium|large|xLarge|xxLarge|xxxLarge|accessibility1..accessibility5` (default `large`). CLI: `onesim run --dynamic-type SIZE`; web: `?dynamicType=SIZE` / `sim.init({dynamicType})` / `sim.setDynamicType(size)`.
- The host resolves the point size of every text *style* (`.largeTitle` ... `.caption2`, and unstyled text = `.body`) from Apple's Dynamic Type table (iOS, 12 sizes x 11 styles; `TextStyle::size_at`). `.system(size:)` is fixed. Nav bar titles, list headers, symbols and control sizes do not scale in v1.
- Above 34pt the host uses leading `1.12 x size + 2.6` (measured: 53pt body -> 62pt lines) and per-size tracking fitted to the fixtures.
- Verified against `typography-scrolled.json`: that fixture was captured at `accessibility-extra-extra-extra-large`, which is `accessibility5` (60/58/53/43pt for large title / title / body / caption), not accessibility3.

### Modifier

`{"glass": {"variant": "regular"|"clear"|"identity", "tint"?: Color, "interactive"?: bool, "shape": GlassShape}}` comes from `.glassEffect(_ glass: Glass = .regular, in shape: some Shape = .capsule, isEnabled: Bool = true)` (when `isEnabled` is `false`, `variant` is `"identity"`).
- `GlassShape` is `{"shape": "capsule"|"circle"|"rect"|"roundedRectangle"|"ellipse", "cornerRadius"?: f64}`. The default is capsule. `.rect(cornerRadius:)` / `RoundedRectangle` emit `rect`; `capsule` renders as a full-radius pill; `ellipse` (and non-square `circle`) renders a smooth ellipse SDF; square `circle` renders a circular pill.
- The glass is drawn behind the modified view's content and sized to it. `identity` draws nothing.
- `interactive` enables iOS interactive Liquid Glass feedback: live spring bounce on press/release, damped drag follow, and a touch-point-centered radial specular shimmer.
- `GlassEffectContainer(spacing:content:)` flattens its children and stamps `{"glassContainer": {"id": String, "spacing"?: f64}}` (default spacing 24 pt). Sibling glass views inside the same container and clip region whose gap is within `spacing` merge via polynomial smooth-minimum SDF (`smin`) into one continuous liquid surface with bridged refraction, blended tint, and unified Fresnel rim.
- `.glassEffectID(_:in:)` emits `{"glassEffectID": {"id": String, "namespace": String}}` for cross-frame Liquid Glass morphing transitions (pairing disappeared and appeared glass shapes across transitions while keeping container metaball bridging active during flight).
- `.glassEffectUnion(id:namespace:)` emits `{"glassEffectUnion": {"id": String, "namespace": String}}` to explicitly fuse glass views sharing `(id, namespace)` into a single continuous liquid shape.
- `.glassEffectTransition(_:)` emits `{"glassEffectTransition": "matchedGeometry"|"materialize"|"identity"}` controlling whether `.glassEffectID` / conditional glass appearances morph geometry, materialize in place with an optical clarity ramp, or swap immediately.

### Button styles

`button.style` adds `"glass"` and `"glassProminent"`.
- glass: capsule-shaped regular glass (12/7 pt padding like bordered), label in primary, interactive press physics enabled.
- glassProminent: capsule regular glass tinted with the accent color, label in white, interactive press physics enabled.

### Rendering (host)

Liquid Glass is a **backdrop effect**: a glass node (or `smin` metaball union leader) samples the pixels already rendered beneath it (scene nodes are in paint order), inside its shape. In order, the host:
1. captures the unblurred sharp backdrop around the shape/union bounds, and computes a Kovesi 3-pass Gaussian blur (`sigma` 3pt `regular`, 1pt `clear`, edge replicated; skipped for flat/low-sigma clear lenses);
2. computes a convex squircle bevel Snell refraction profile (blending the sharp unblurred rim into the blurred interior, adding subtle RGB chromatic dispersion in grazing bevel angles, and optional convex center magnification for active control droplet lenses);
3. transforms color saturation/contrast/brightness per variant and iOS release look (`26.5` / `27.2`);
4. mixes in the tint (premux-blended smoothly across merged members in a union);
5. adds Fresnel specular rim highlights, optional inner TIR bevel contrast on droplet lenses, touch-point dynamic specular shimmer when interactive, and outer dark hairline (iOS 27 resting) or soft shadow (iOS 26 / floating droplets).

System controls use the same optical lens during live interaction and animated transitions:
- `TabView` / RN tab bars lift the selected pill into an elevated crystal-clear refractive `#tablens` above tab icons/labels during tap transitions and finger drag-scrubbing, with velocity-coupled squash/stretch, settling back to the resting pill.
- `Toggle` / RN `Switch` knobs inflate into a clear refractive droplet bulging beyond the track during press, drag, and toggle springs, then solidify back to the resting white pill.
- `Slider` thumbs and segmented picker indicators exhibit the same transient refractive lens lift and velocity stretch while dragging or switching.

| variant | light | dark |
|---|---|---|
| regular | `0.43 * raw + 0.575 * 255` | `0.57 * raw + 17` |
| clear | `raw + 24` (sat 1.03) | `raw + 24` |

Everything is deterministic CPU code (no threads or SIMD), so it also runs in the Wasm build. The snapshot is taken before the node's own shadow is painted.

System chrome uses the same effect:
- The navigation back button is a regular glass circle (44pt).
- **Scroll-edge effect.** Scrollers under a navigation bar span the whole screen with the bar as a top inset, so content scrolls under the bar and status bar. Once scrolled (offset > 0) the host veils content toward the background color: alpha 0.42 down to the bar's bottom edge, then 0.27@+4pt, 0.16@+6, 0.095@+12, 0.04@+20, 0.016@+28, 0@+32 (piecewise linear), plus a 3/255 darkening (light only) fading out by bar+12. There is no blur. Content under the bars is not tappable; scrolling over the status bar does nothing.
- The keyboard panel is not glass in the fixtures and is unchanged.

---

## G. v1 additions: Text runs, button roles, presentation layers (additive)

- `text` may carry `"runs"` (from `Text + Text`, or a lone `Text` whose styling is not a modifier). `"text"` is the plain concatenation (labels, inspection). Unset fields inherit the environment. Runs lay out and wrap as one paragraph; line metrics come from the largest run. Italic is the font's oblique (synthesized when the face has none). Underline and strikethrough are rules under or through the glyphs, in the run's color unless a line color is set (section O). A lone styled `Text` whose only styles are modifiers still uses those modifiers.
- `button` gains `"role"?: "cancel"|"destructive"`.
- New kind `presentation`: `{"kind":"presentation","id","content": ViewNode, "layers": [Layer]}`. The guest emits it as the root only while something is presented (otherwise the tree is unchanged); `content` is the normal tree and `layers` run bottom to top. A layer presented from inside another layer's content comes after it. `Layer` is one of:

| layer | fields |
|---|---|
| `sheet` | `"content"`, `"detents"?: [Detent]`, `"dragIndicator"?: bool`, `"dismiss"?: u64` |
| `notificationPermission` | `"content": ViewNode`. A modal OneSim panel with guest-owned permission decision buttons. |
| `banner` | `"content": ViewNode`, `"action": u64`. A non-modal notification card below the safe area. The card uses section L gestures keyed by `notification#<action>` for tap, expansion and swipe dismissal. |
| `cover` | `"content"` (`.fullScreenCover`) |
| `alert` | `"title"`, `"message"?: ViewNode`, `"actions": [button ViewNode]` |
| `dialog` | `"title"`, `"titleVisible"`, `"message"?`, `"actions"`, `"anchor"?: node id`, `"dismiss"?: u64`, `"appearance"?: "light"\|"dark"` (`.confirmationDialog`; React Native `ActionSheetIOS`, section H) |

  `Detent` is `{"kind":"medium"|"large"}`, `{"kind":"fraction","value"}` (of the large detent's height) or `{"kind":"height","value"}` (points); any order, the host sorts by height and starts at the smallest. Empty = large only. `dismiss` is a guest action that clears the binding (the guest then runs `onDismiss`); a sheet without it is `interactiveDismissDisabled`. `presentationDetents` / `presentationDragIndicator` / `interactiveDismissDisabled` are lifted off the sheet content's top node by the guest and never appear as modifiers. `actions` are buttons in source order; the host orders them. A dialog gets a Cancel button appended when the app gave none; its `dismiss` is that button's action id (tapping outside the popover cancels), and `anchor` is the id of the view the `.confirmationDialog` modifier is attached to. Tapping any alert/dialog button runs its action id and the guest clears the binding. The guest evaluates presented content under `<path>/sheet`, `<path>/cover` and `<path>/alert`, so its `@State` lives only while shown; `onDismiss` fires through the lifecycle machinery when the layer stops being evaluated (dismiss(), a swipe, or app code clearing the binding). A host that receives `presentation` nested below the root ignores the layer.
The iOS React Native guest also uses `cover` and `sheet` for OneSim browser and sign-in panels. Button action IDs and sheet dismissal use the normal presentation protocol. The pending session, URL and redirect matching belong to the guest. Layer text contains only the browser host.

- Layer ids are `layer<i>` (index in `layers`). The host keeps a detent and a drag position per sheet layer id, like scroll offsets, in `Interaction::sheets`, and passes them to layout as `SceneParams::sheets`.
- Pointer event kind `"drag"`: `{"kind":"drag","x","y","dx","dy"}` is one whole finger gesture from (x, y) by (dx, dy) points (CLI `--drag X,Y,DX,DY`; the web test harness too). A touch UI uses `Interaction::drag` (begin/move/end) directly. A drag inside a sheet card moves the sheet unless the sheet is at its largest detent over content that can still scroll that way (then the content scrolls). On release the sheet settles at the nearest detent (after projecting 0.15 s of finger velocity), or, dragged below the dismiss line (25% of the way from the smallest detent to the screen bottom), runs its `dismiss` action. Sheets cannot be dragged above their largest detent. No animation: settled states only.
- Host rendering (`SHEET_*`, `ALERT_*`, `POPOVER_*` constants at the top of `crates/onesim-render/src/layout/swiftui.rs`, all measured on the iOS 26.5 simulator):
  - A black scrim (0.20 light / 0.46 dark) dims `content`; a `scrim` node marks the modal boundary: only nodes of the topmost layer can be tapped or scrolled. Prominent tints in what lies under a layer desaturate to gray.
  - **Sheet**: at its largest detent a full-width card from the top safe inset (62pt; 10pt lower per sheet under it, which also share a single dim) to the bottom, top radius 40, grouped background (elevated in dark). Below its largest detent it floats: inset 8pt at the sides and bottom, top radius 36, Liquid Glass fill, list backgrounds transparent over it. Its content is the large-sheet layout (402 wide) scaled by 0.96 about the card's top center (rows 355 x 49.9, text 0.96x), as the simulator reports. A sheet up over a screen flattens that screen's back-button glass to a barely visible disc; alerts keep it. The optional drag indicator is 34.7x5 at 4.67pt below the top.
  - **Cover**: opaque system background edge to edge (no scrim), content placed like the root.
  - **Alert**: centered glass card (320 wide), left-aligned title and message, capsule buttons (two side by side with cancel first; more stacked with cancel last).
  - **Dialog**: popover card 240 wide pointing at the anchor's label (the notch tip touches the label's end; the card starts 12.5pt later): to its right when there is room, else above, else below. No dim; capsule buttons stacked; no Cancel button shown.
- `PROTOCOL_VERSION` stays 1.

---

## H. v1 additions: React Native / Expo (additive)

An Expo UI host is an RN node with component `ViewManagerAdapter_ExpoUI_HostView`
and one child, a SwiftUI or Compose subtree. The host measures the subtree
within Fabric's constraints and uses its size on axes selected by
`matchContentsHorizontal` and `matchContentsVertical`. The layout message
includes the measured content frame at `<host tag>#content` for
`onLayoutContent`. Native control actions use their Fabric tags as action IDs.
The embedded subtree may itself contain an RN node with component
`ViewManagerAdapter_ExpoUI_RNHostView`. That node retains its Fabric children,
including their tags and layout frames. Native text fields and sliders use their
Fabric tags with `text_input`. Slider positions are sent as decimal strings.

Guest: `node frameworks/react-native/guest/host.js` (see `frameworks/react-native/README.md`).
It loads the app bundle from Metro and runs React Native's own Fabric renderer; no build step.

### API

- `create_session` accepts `"framework": "react-native"` (alias `"expo"`), `"platform": "ios"`
  (default) or `"android"`, and `"metro_url"` (alias `metroUrl`, default `http://localhost:8081`).
  The guest loads its app from Metro. Android defaults to the `pixel-10a` profile and reports
  `os_version: "17"`. Devices must match the platform selected at session creation.
- `get_capabilities.frameworks` includes `"react-native"`.
- `send_pointer_event` on an RN session: `down` → touch `start` on the deepest node at the
  point, `up` → touch `end` on the same target, `click` = both. After `end` the call waits for
  the next tree (2 s); a tap that changes nothing is not an error. `drag` → touch `start` at
  (x, y), 8 `move`s along (dx, dy) (timestamps 16 ms apart), `end`, all on the start's target.
- CLI: `onesim expo [--platform ios|android] [--url URL] [--device NAME] [--headless] [--appearance light|dark] [--screenshot out.png] [--click X,Y ...]`.

### Guest launch env

`SIMCORE_METRO_URL`, `SIMCORE_PLATFORM` (`ios` or `android`), `SIMCORE_VIEWPORT`, `SIMCORE_APPEARANCE`,
`SIMCORE_SESSION_ID`, `SIMCORE_SCALE`, and `SIMCORE_INSETS=top,bottom` (Android system bars and iOS status bar height).
`SIMCORE_CORNER_RADIUS`: the device profile's display corner radius in points (dp on Android; 0 = square screen),
the radius the web phone frame rounds the screen with (`expo-screen-corner-radius`).
`SIMCORE_LAUNCH_URL`: the URL the app was launched to open (`create_session` `launch_url`, iOS only; see Linking).
Optional: `SIMCORE_HMR=1` (connect Metro `/hot`), `SIMCORE_DEBUG=1`.
`SIMCORE_BUNDLE_URL` loads that prebuilt bundle instead (`npx expo export --platform <p> --no-bytecode`, minified or
`--no-minify`, the `_expo/static/js/<p>/*.js` file): no manifest, no HMR.
The guest loads `launchAsset.url` from the Expo manifest at `GET <metro>/` with `expo-platform` set
to the session platform. Plain Metro uses `/index.bundle?platform=<platform>&dev=true&minify=false`.

### ViewNode kind `rn`

`{"kind":"rn","id":"<reactTag>","component":"<Fabric viewName>","props":{...},"children":[...]}`

- The root is synthetic: `component: "RootView"`, `id: "1"` (surface rootTag 1), fills the viewport.
- Status bar root props: `__simcoreStatusBarStyle` is `"default"`, `"light-content"` or `"dark-content"`.
  `__simcoreStatusBarHidden` is a boolean. iOS can send `__simcoreStatusBarFrame` during a transition,
  with `opacity` (0–1), `slide` (0 to -1 bar heights), and `light` and `automatic` (tint weights, 0–1).
  iOS 27.2 on iPhone Duo draws the vertical bar until `__simcoreStatusBarVerticalDisabled` is true.
- `__simcoreUserInterfaceStyle` (`"light"` or `"dark"`, iOS and Android) is the app's `Appearance.setColorScheme`
  override (`UIWindow.overrideUserInterfaceStyle`, Android night mode). The host lays out the whole window, status bar
  and chrome included, in that appearance. Absent, the session's appearance applies. The guest's `Appearance` reports
  the override over the session's appearance and emits `appearanceChanged` when the effective scheme changes.
- `props` is Fabric's flat attribute payload merged across clones: style keys are top level,
  colors are `processColor` numbers (`0xAARRGGBB`), functions are dropped, event handlers
  appear as `true` flags (`onClick`, `onStartShouldSetResponder`, ...).
- Components: `RCTView`, `RCTText` (paragraph; text = concatenated `RCTRawText.props.text`),
  `RCTVirtualText` (nested span), `RCTRawText`, `RCTScrollView` (`horizontal` prop),
  `RCTImageView` (`source: [{uri,width,height,scale}]`, placeholder for now). Other names are
  laid out as a View and reported once as `unsupported_component: <name>`.
- Layout follows Yoga (column, `flexShrink: 0`, `alignContent: flex-start`, border-box);
  default text: system 14pt, black. Scene node ids are reactTags, so hit tests return tags.

Android uses density-independent pixels and Roboto. Its Fabric names include `AndroidTextInput`,
`AndroidSwitch` (`on`, `enabled`, `trackTintColor`, `thumbTintColor`), `AndroidProgressBar`,
`AndroidHorizontalScrollView` with `AndroidHorizontalScrollContentView`, and
`AndroidSwipeRefreshLayout` wrapping a scroller. The guest responds to existing focus, text input,
scroll, and touch messages for these nodes. A switch tap dispatches `topChange` with `value`.
The Android status bar and navigation handle are drawn over the edge-to-edge surface.
`__simcoreStatusBarStyle` (`default`, `dark-content`, or `light-content`) and
`__simcoreStatusBarHidden` (boolean) are optional Android `RootView` props from `StatusBarManager`.
Android dispatches `keyboardDidShow` and `keyboardDidHide` as simulated focus notifications.

### Host → guest (additions)

- `{"type":"touch","phase":"start"|"move"|"end"|"cancel","tag":u64,"x","y","lx","ly","timestamp"}`
  — page coords (pt), `lx/ly` relative to the target. Guest dispatches
  `topTouchStart/Move/End/Cancel`; RN's responder system bubbles from the target.
- `{"type":"layout","frames":{"<tag>":[x,y,w,h]}}` — page frames after each layout. Answers
  `measure*` and fires `onLayout`. Optional: guest works without it (zeros).
- `{"type":"reload"}` — full reload (fresh JS global).
- `environment` → Appearance `appearanceChanged` (unless an app override hides the change), Dimensions `didUpdateDimensions`.

Unsupported native modules: stderr `OneSim: <Module> is not supported (method: <m>)` plus one
`{"type":"error"}` per module (surfaced by `get_errors`). Nothing reports fake success.

### Milestone 1 additions (TextInput, ScrollView, Image, Switch, Modal)

**TextInput** (`RCTSinglelineTextInputView`, `RCTMultilineTextInputView`). The guest owns the
current text per tag and emits it as `props.__simcoreText` (string; empty when none), next to
`placeholder`, `placeholderTextColor`, `editable`, `secureTextEntry`, `multiline`. The host
treats these nodes as text fields (`field` = tag, value = `__simcoreText`) and drives them with
its existing focus + software-keyboard machinery.
- Host → guest `{"type":"focus","tag"}` / `{"type":"blur","tag"}` when host focus changes
  → `topFocus` / `topBlur` (+ `topEndEditing` on blur).
- Host → guest `text_input` with `field` = tag and the full new `text` → guest updates its text,
  dispatches `topChange` `{text, eventCount, target}` (and `topSelectionChange` at the end of
  the text), and emits a new tree.
- Host → guest `{"type":"keyboard","height":<pt>}` when the software keyboard appears (height =
  the device keyboard as drawn, `kb_base_h + safe_bottom`) or hides (`0`). Sent after `focus` / `blur`
  only when visibility changes (moving focus between fields keeps it up), including `hide_keyboard`
  and return. Guest emits `KeyboardObserver` events `keyboardWillChangeFrame`, `keyboardWill{Show,Hide}`,
  `keyboardDidChangeFrame`, `keyboardDid{Show,Hide}` with `{startCoordinates, endCoordinates:
  {screenX, screenY, width, height}, duration: 0, easing: "keyboard", isEventFromThisApp: true}`
  (window coordinates; hidden frame = `screenY` at the window bottom). `duration: 0` because the
  host renders settled states (`KeyboardAvoidingView` skips LayoutAnimation).
- Host → guest `{"type":"submit","tag"}` on return → `topSubmitEditing` `{text}`.
  `submitBehavior: "submit"` retains focus and `"blurAndSubmit"` blurs. With no explicit behavior,
  single-line inputs blur and multiline inputs retain focus.
- Guest → host `{"type":"focus_request","tag":<u64>|null}` when JS calls the `focus` / `blur`
  commands (null = blur); host focuses/unfocuses that field and shows/hides the keyboard.
  `setTextAndSelection` / `setNativeProps({text})` update the guest's text and re-emit.

**ScrollView** (`RCTScrollView`). Host keeps the offset.
- Host → guest `{"type":"scroll","tag","phase":"begin"|"scroll"|"end"|"release"|"momentum_end","x","y","contentWidth","contentHeight","width","height"}`
  (x/y = content offset) → `topScrollBeginDrag` / `topScroll` / `topScrollEndDrag` + `topMomentumScrollEnd` /
  `topScrollEndDrag` + `topMomentumScrollBegin` / `topMomentumScrollEnd`, nativeEvent
  `{contentOffset,contentSize,layoutMeasurement,contentInset:{0,0,0,0},zoomScale:1}`.
  One `--scroll` gesture = begin, scroll, end. A finger drag on a scroll view first goes to JS as touches. Once it
  has moved 10 pt along the axis of a scroll view under it (the innermost one scrolling that way, so a vertical drag on
  a horizontal carousel scrolls the list around it; a drag across every scroll view's axis stays JS's), the host
  sends `{"type":"touch_ask","ask":n}` after that touch `move`, keeps sending JS the moves, and waits for the guest's
  `{"type":"touch_answer","ask":n,"captured":bool,"simultaneous"?:bool}`, sent once it has dispatched every touch before the ask.
  `captured`: a react-native-gesture-handler recognizer activated (a pan, a long press already held). When `"simultaneous": true`, JS and the scroll view track concurrently without cancelling JS touches. Otherwise JS keeps the
  touch when `captured`, or when a JS responder that blocks native ones contains the scroll view: guest → host
  `{"type":"js_responder","tag"}` on `setIsJSResponder(node, true, blockNativeResponder: true)` (a PanResponder's
  grant), `"tag": null` when released, like RCTScrollView's `_shouldDisableScrollInteraction` (a responder inside the
  scroll view, such as a pressable row, does not stop it). Otherwise the scroll view takes the pan: JS gets `cancel`,
  and the content follows from where the finger passed the slop, reporting begin, scroll…, then `end`, or `release`,
  the momentum's `scroll`s and `momentum_end` when the content carries on after the finger lifts. An answer for an
  older ask is ignored; with no answer after 250 ms of finger time the scroll view takes the pan anyway; a finger
  lifted before the answer ends the JS touch. The CLI's whole `--drag` runs as these live phases (moves at 5 pt and
  11 pt, then 8 steps), settling between them (so the answer is always in), and lifts at rest.
  A vertical scroll pulling down past the top (offset already 0) is reported like iOS rubber-banding:
  begin at 0, `scroll` with the negative overscroll `y`, end at 0. Pulled 100 pt or more, the guest fires
  `topRefresh` on the scroll view's `PullToRefreshView` child (RN `RefreshControl`) unless it is already refreshing.
- Guest → host `{"type":"scroll_to","tag","x","y","animated"?:bool}` for the `scrollTo` / `scrollToEnd` commands
  (`scrollToEnd`: `x`/`y` = `"end"`); host sets or springs (`animated: true`) the offset, re-renders and replies
  with a `scroll` message (phase `end`).
- `contentOffset` prop sets the initial offset.
- `scrollEnabled={false}`: the user cannot scroll it. Drags and the wheel skip it (the touch stays JS's, or an outer
  scroll view takes a drag its way); `scrollTo` and `contentOffset` still apply.

**Image** (`RCTImageView`). The guest downloads `source[0].uri` (http(s), `data:`, Metro
assets) with Node `fetch` into `$TMPDIR/onesim-images/<sha1(uri)>-<sha1(bytes)>.<ext>` (new bytes, new
file: the host caches decodes by path) and adds
`props.__simcoreImage = {"path","width","height"}` (pixels) to the node, dispatching
`topLoadStart`, `topLoad` `{source:{uri,width,height}}`, `topLoadEnd` (or `topError`
`{error}`). Host decodes PNG, JPEG, GIF and WebP from `path` and draws with `resizeMode`
`cover` (default) / `contain` / `stretch` / `center` / `repeat` (tiled from the top-left at one bitmap pixel per device
pixel), clipped to `borderRadius`; until
`__simcoreImage` exists it draws only the background. `ImageLoader.getSize`/`prefetch` use the
same cache. An animated GIF or WebP plays on the session clock from when its node first appears (each frame composited
onto the canvas the earlier ones left; a delay under 20 ms shows for 100 ms; its loop count of plays, forever for 0 /
no limit, then the last frame stays); expo-image's `autoplay: false` shows the first frame. While one plays the
session is animating (`--wait` steps it; live viewers tick).

**Switch** (`RCTSwitch`, props `value`, `onTintColor`, `thumbTintColor`, `disabled`). Host draws
the iOS 26 switch (same look and size as SwiftUI `Toggle`: 63×28, knob 37×24). The guest handles the tap: a touch `end`
whose target is an `RCTSwitch` (not disabled) dispatches `topChange` `{value: !value, target}`.

**Modal** (`RCTModalHostView`; RN's Fabric name `ModalHostView` is renamed by the guest; props `visible`, `animationType`, `transparent`,
`presentationStyle`). Its children are laid out against the full viewport and painted above
everything else (transparent → no backdrop; otherwise background color of the app default).
`visible: false` or absent node → nothing. Guest dispatches `topShow` after first emit with it
visible; `topRequestClose` is not generated (no hardware back on iOS).

**ActivityIndicator** (`ActivityIndicatorView`, props `animating`, `hidesWhenStopped`, `color`, `size`; size from style:
20×20 small, 36×36 large). Host draws the iOS spinner's 8 spokes, the brightest leading clockwise and the rest fading behind
it; while `animating` it steps one spoke every 125 ms of session clock from when the node appears (the session is animating
meanwhile); stopped + `hidesWhenStopped` → nothing, stopped otherwise → the resting frame. The refresh control's spinner turns
the same way.

**RefreshControl** (`PullToRefreshView`, iOS: first child of its `RCTScrollView`; props `refreshing`, `tintColor`).
Outside the content flow. While `refreshing` the scroll view opens a band above the content (extra top inset) with a spinner
centred in it. Pull-to-refresh: see ScrollView overscroll.

**SafeAreaView** (core, `SafeAreaView`). After a first layout pass its padding becomes the part of the safe-area insets its
frame overlaps (replacing its own padding), then the tree is laid out again.

**expo-linear-gradient** (`ViewManagerAdapter_ExpoLinearGradient`, props `colors` (processed ints), `locations`,
`startPoint` / `endPoint` `[x, y]` in the unit box, default top centre → bottom centre). Drawn like CAGradientLayer.

**expo-blur** (`ViewManagerAdapter_ExpoBlur_ExpoBlurView`, props `tint`, `intensity` 0...100). A flat material: backdrop
blur plus a colour transform per tint, scaled by intensity (no Liquid Glass lens/rim).

### Milestone 2 additions (Fast Refresh, reload)

- API `reload_session` `{"session_id"}` → `{"state"}`: full JS reload (fresh JS global, React
  state lost); returns after the reloaded app's first tree (30 s timeout → `timeout`).
- The guest connects Metro's `/hot` socket by default (`SIMCORE_HMR=0` disables). Edits are
  applied by Metro HMR + React Refresh inside the guest; the host just receives new trees.
  Updates that React Refresh cannot apply trigger a full reload in the guest.
- Guest → host `{"type":"event","name":"bundle.loaded"|"bundle.reloaded"|"bundle.error"|"refresh.applied","detail":{...}}`.
  The host currently only logs these (client event stream: Milestone 4). Bundle and runtime
  errors are also sent as `error` (→ `get_errors`).

### Milestone 3 additions (Expo Router: native stack, native tabs, safe area)

Native components (react-native-screens, safe-area-context, expo views) arrive as ordinary `rn`
nodes; the host draws the platform chrome.

- `RNSScreenStack` > `RNSScreen`* (last child = top) > `RNSScreenContentWrapper` (content) +
  `RNSScreenStackHeaderConfig` (header props: `title`, `hidden`, `largeTitle`, `hideBackButton`,
  `backTitle` (absent → previous screen's title), `backTitleVisible`, `color`, `backgroundColor`,
  `titleColor`, `titleFontSize`, `titleFontWeight`, `translucent`; children
  `RNSScreenStackHeaderSubview` `type` left/right/center/title/back/searchBar). Host draws the
  top screen and an iOS 26 navigation bar (same look as SwiftUI `NavigationStack`).
- `RNSTabsHostIOS` (`navStateRequest.selectedScreenKey`, `tabBarHidden`, `tabBarTintColor`) >
  `RNSTabsScreenIOS` (`screenKey`, `title`, `badgeValue`, `iconType` image/sfSymbol/xcasset,
  `iconResourceName`, guest-added `__simcoreIconImage` / `__simcoreSelectedIconImage`
  `{path,width,height}`). Host draws the selected tab's content and the iOS 26 floating Liquid
  Glass tab bar.
- `RNCSafeAreaProvider`, `RNCSafeAreaView` (`edges` `{top,left,bottom,right}`: `additive`|`off`
  → add the safe-area inset as padding), `RNSSafeAreaView`.
- `ViewManagerAdapter_ExpoImage` (`source`, `contentFit`, `tintColor`, guest-added
  `__simcoreImage`), `ViewManagerAdapter_SymbolModule` (`name`, `weight`, `scale`, `tintColor` as
  CSS string, size from style), `ViewManagerAdapter_ExpoGlassEffect_GlassView`
  (`glassEffectStyle`, `tintColor`, `isInteractive`, radii), `…_GlassContainer` (`spacing`).
- Root `props.backgroundColor`: `expo-system-ui` background.
- Safe-area insets come from the viewport height (874 → 62/34, 852 → 59/34, 844 → 47/34,
  812 → 44/34, else 20/0); the guest sends them to `RNCSafeAreaProvider` (`topInsetsChange`).

Host → guest:
- `{"type":"select_tab","tag":<RNSTabsHostIOS tag>,"key":"<screenKey>"}` (or `"index":n`) when a
  tab bar item is tapped. The guest fires `topTabSelected`; JS then updates
  `navStateRequest.selectedScreenKey`, which the host follows.
- `{"type":"native_back","tag":<RNSScreenStack tag>}` when the header back button is tapped. The
  guest fires the iOS pop events (`topDismissed` …); JS removes the screen on its next commit.

JS-driven push/pop needs no message. The guest spaces appear events by 350 ms
(`SIMCORE_NAV_MS`, 0 = instant); the host does not animate transitions yet.

### Milestone 4 additions (modules, simulation, v2 API)

- On iOS, `simulate` with module `documents` replaces the session file browser's `files` array. A slash-separated `name` creates browser folders. Each item has a `name` and `text`, `base64`, or a local fixture `path`. Optional `mimeType` and `modified` (milliseconds) override inferred values.
- Module `medialibrary` accepts `reset`, `add`, `remove` and `limited`. Added items accept a fixture path or base64, filename, MIME type, dimensions, creation/modification times in milliseconds, duration in seconds, subtypes, favorite, EXIF, location, orientation and an optional `pairedVideo` fixture. Remove and limited lists take asset identifiers. `imagepicker.camera` supplies a fixture for camera capture. Library and document mutations survive worker reloads.
- The `permissions` simulator recognizes `camera`, `mediaLibrary` and `mediaLibraryWriteOnly`; `mediaLibrary` also accepts `limited`. Image and Document pickers present a `sheet` or `cover` with action buttons. Choosing a file resolves the app's pending call.
- Guest → host `{"type":"modules","modules":[{name,package,status,methods,events,permissions}]}`
  after every (re)load; host → guest `{"type":"simulate","module","state"}`. Event lines add
  `navigation.changed` (`{route,params,stack}`, Expo Router pathnames), `module.unsupported`,
  `module.called`.
- The v2 JSON-RPC/WebSocket API (`onesim serve --listen ADDR`) is specified in `docs/api.md`.

### `Alert.alert` (AlertManager)

- While alerts are up the guest emits the root as a section G `presentation`: `content` is the normal `rn` root and
  `layers` holds one `alert` layer per open alert (oldest first): `title`, `message` (a `text` node, when given) and one
  `button` per RN button (`role` `cancel` / `destructive` from the button `style`; no buttons = one "OK"). The host lays
  out `content` as RN and draws the layers exactly as SwiftUI's `.alert` (scrim, card, button order).
- A tap on an alert button is sent as `{"type":"action","id","version"}` (as for SwiftUI). The guest drops that alert,
  re-emits the tree and calls the `alertWithArgs` callback with the button key (Alert.js runs that button's `onPress`).
- `Alert.prompt` (`type` other than `default`) is unsupported (diagnostic).

### `ActionSheetIOS` (ActionSheetManager, issue #50)

- `showActionSheetWithOptions` adds a section G `dialog` layer (with the alerts, in order): `title` / `titleVisible`,
  `message`, one `button` per option in option order (`role` `cancel` for `cancelButtonIndex`, `destructive` for
  `destructiveButtonIndex(es)`, `disabled` for `disabledButtonIndices`, a `foregroundColor` modifier on the label for
  `tintColor` / `cancelButtonTintColor`), `dismiss` (only with a cancel button), `anchor` (the `anchor` view's tag) and
  `appearance` (`userInterfaceStyle`). Over React Native the host draws a `dialog` without `anchor` as the iOS 26+ iPhone
  action sheet: the alert's dim and centred 320 pt card, Liquid Glass with the popover's shadow, buttons stacked with the
  cancel button last, every label regular weight and plain ones in the label color; a tap on the dim runs `dismiss`.
  iPhone ignores `anchor` (iPad would point a popover at it). `appearance` draws that layer alone light or dark.
- `showShareActionSheetWithOptions` adds a section W `share` layer (`items`: `message`, then `url`; `url` when the URL is
  the only item; `activities` without the `excludedActivityTypes`, whose cells the host leaves out; `appearance`). Over
  React Native a link item is drawn as iOS shows a link it has no page preview for: its host name by a white tile with a
  gray compass (the guest fetches no preview).
- A button's `action` (or `dismiss`) drops the layer and calls back: the option index; for the share sheet
  `(completed, activityType)` (Copy puts the URL or message on the simulated clipboard; dismissing is `false, null`).
  `dismissActionSheet` drops the topmost sheet without a callback.

### `LayoutAnimation` (issue #50)

- `nativeFabricUIManager.configureNextLayoutAnimation(config, onEnd, onFail)` applies to the next `completeRoot`: the
  tree emitted for that commit carries `__simcoreLayoutAnimation` on the root's props, `{...config, token}` (`token`
  increases per configured commit; later trees omit it). `onEnd` runs once the longest of `create` / `update` / `delete`
  (`duration` + `delay`, default the config's `duration`) of session clock has passed (section P).
- The host gives every node of that commit's scene a section P animation: `update` animates frames (bounds) of nodes
  that stay; `create` / `delete` are the insertion / removal transition of inserted / removed nodes (`property` `opacity`
  → opacity 0, `scaleXY` → scale 0, `scaleX` / `scaleY` → that axis 0; nothing configured → immediate). Curves: `linear`,
  `easeIn`, `easeOut`, `easeInEaseOut`, `keyboard` (UIKit's keyboard curve), `spring` (Fabric's spring interpolation,
  `springDamping`, sampled). A removal in a later, unconfigured commit is immediate.

### Notifications and task delivery (iOS, issue #54)

The React Native guest accepts `simulate` for `notifications`, `backgroundtask` and the `notifications` permission. App-owned requests, delivered notifications, badge, categories and task registrations live in the session sandbox. Delivery uses wall-clock timers. Explicit launch commands restart the guest and dispatch the pending notification response or task to the new bundle. The guest mounts a background-launched app when it enters the foreground. The host forwards `notification.presented` and `task.finished` through its event stream. [Simulation state objects](api.md#expo-notification-and-task-simulation-on-ios)

### Linking (iOS, issue #50)

- `LinkingManager.getInitialURL` is `SIMCORE_LAUNCH_URL` (null without one); expo-linking's `getLinkingURL` is that, then
  the last URL received (`clearInitialURL` clears it).
- Host → guest `{"type":"open_url","url"}` (API `open_url`, CLI `--open-url`) delivers a URL: RN's `url` event and
  expo-linking's `onURLReceived`. `create_session` `launch_url` / `--launch-url` starts the app with one.
- `openURL` of the app's own scheme (`expo.scheme`, the iOS bundle id; `exp` / `exps` with a manifest) comes back the
  same way. System schemes (`http(s)`, `tel`, `sms`, `mailto`, FaceTime, Maps, App Store, `app-settings` from
  `openSettings`, ...) belong to the simulated phone's Apple apps: they resolve `true`, emit `module.called`
  `{"module":"Linking","method":"openURL","args":[url]}`, and the app goes to that app and comes back: AppState
  `inactive`, `background`, `inactive`, `active`. No other app is installed: any other scheme rejects (`canOpenURL`
  false, whether or not the app declares it), as does a string that is not a URL.
- AppState follows host `scene_phase` (`set_scene_phase`; `open_url` brings a backgrounded app forward first, as for
  SwiftUI): `appStateDidChange` `{app_state}`; a touch in progress is cancelled as the app resigns active (its later
  moves are dropped until the next finger).

### Expo playback on iOS (issue #52)

The Node guest sends a `ViewManagerAdapter_ExpoVideo_VideoView` RN node with the numeric player shared-object ID,
`contentFit` (contain, cover or fill), an optional `contentPosition` in points (`dx`, `dy`), and the decoded
frame in the existing `__simcoreImage` payload. Frames and app state travel independently of audio output.
Controls use existing RN children and touch messages. The fullscreen view retains its Fabric tag.
`scene_phase` applies the player's background policy. `simulate permissions` accepts the `microphone` key,
and `simulate audio` accepts `{"input":"tone"}`, `{"input":"silence"}` or `{"input":{"path":"/absolute/input.wav"}}`
for the simulated recorder and stream. A host PCM WAV loops and is resampled to the requested rate.

### Guest requests (issue #50)

Guest → host `{"type":"request","id","method","params"}`, host → guest `{"type":"response","id","result"?,"error"?}`
(the guest rejects with `error`): work that needs the host's decoders or fonts. The native host answers on its guest
reader (it may be waiting for a tree meanwhile), the browser host through its outbox; `onesim guest-request` answers
one request from stdin (guest tests without a host).
- `image.blurhash` `{path, x, y}` → the blurhash string (expo-image `generateBlurhashAsync`; components 1...9; the
  full-size premultiplied bitmap, as expo-image's Swift encoder: the same string as iOS).
- `image.thumbhash` `{path}` → base64 ThumbHash (`generateThumbhashAsync`; the image drawn into at most 100 x 100 first,
  bilinear where iOS uses Core Graphics, so the bytes can differ slightly).
- `image.encode` accepts `{data, format, quality?, crop?}`. The host decodes base64 image bytes and returns `{data, width, height}` with JPEG or PNG bytes. Set `crop` to `true` for a centered square, or to `{x, y, side}` for a square in source pixels measured from the upper left. The host rejects non-integer, empty and out-of-bounds rectangles. A bitmap Image may present the same rectangle in `bitmap.crop` for a live preview. JPEG quality ranges from 0 to 1.
- `image.decode_hash` `{uri, width?, height?}` → `{png, width, height}` (base64 PNG): a `blurhash:/` source at
  `width` x `height` (default 16) or a `thumbhash:/` source at its own size.
- `text.render` `{text, family?, fonts?: [path], size, color: 0xAARRGGBB, lineHeight?, scale}` →
  `{png, width, height, scale}` (expo-font `renderToImageAsync`): the string at its size in points, `family` a family name
  among the loaded `fonts`, else the system font; `lineHeight` fixes each line's height.

- `print.pdf` takes `{html, pageSize:{width,height}, printableRect:{x,y,width,height}, useMarkupFormatter?:boolean}`.
  Geometry uses points. The response contains `{base64, numberOfPages}`. The guest writes the decoded
  PDF to its session cache and includes base64 in the Expo result when requested.

### Communication modules on iOS (issue #56)

Mail and SMS collect user edits in guest-owned sheets. A simulated Send emits `module.called` with the
native module, method and final arguments. The guest resolves the same status object as the pinned
wrapper. Contact and calendar permission decisions and synthetic records live in the session data
directory across reloads. Their forms, pickers and print options also use guest-owned sheets.

### expo-image (issue #50)

- A `source` (and `placeholder`) may be an image ref's shared-object id (`Image.loadAsync`, `readFromCacheAsync`), a
  `blurhash:/` or `thumbhash:/` URI (decoded with `image.decode_hash`), or carry a `cacheKey` (the cache's key instead
  of the URI). Until the source is in (or when it fails), the placeholder is drawn with `placeholderContentFit`.
- Guest-added `__simcoreAnimating` (boolean): the view functions `startAnimating` / `stopAnimating` ran. Without it an
  animation plays unless `autoplay` is false. A held animation keeps the frame it reached (the first when it never
  played); resuming carries on from there.
- `lockResourceAsync` keeps the loaded image when the source changes; `reloadAsync` loads the source again with its
  events.

### expo-font / expo-asset (issue #50)

- `ExpoAsset.downloadAsync(url, md5, type)` downloads into the session's Caches as `ExponentAsset-<md5>.<type>` and
  returns its `file:` URL (a cached file is reused while its md5 matches).
- `ExpoFontLoader.loadAsync(alias, localUri)` / `loadFontFamilyAsync(alias, faces)` check the files are TrueType /
  OpenType and set the root's `__simcoreFonts` `{alias: [path, ...]}`. The host loads those files into its font database
  (the browser host: from the guest's file writes) and resolves a `fontFamily` on text, spans and text inputs: an alias
  takes its face nearest `fontWeight` / `fontStyle`; otherwise a family or PostScript name inside a loaded file; otherwise
  the system font.
- `ExpoFontUtils.renderToImageAsync(glyphs, {fontFamily, size, color, lineHeight})` asks the host for `text.render` and
  writes the PNG to the session's `tmp/<UUID>.png`: `{uri, width, height, scale}` (points; `scale` is the device's).

### react-native-gesture-handler (issue #10)

- No wire change: the guest recognizes Tap / Pan / LongPress / native-button gestures itself from
  `touch` start/move/end/cancel (one finger, RNGH thresholds: pan `minDist` 10 pt or its
  `activeOffset*`/`failOffset*`, tap `maxDuration` 500 ms, long press `minDuration` 500 ms). When a
  gesture activates, RN's responder gets `topTouchCancel` and the rest of that touch skips RN.
- `RNGestureHandlerButton` is laid out as a View; `RNGestureHandlerDetector` (`display: contents`)
  is not emitted: its children are emitted in its place (any `display: contents` view is).

### react-native-skia (issue #192)

Skia runs in the guest: `RNSkiaModule.install()` sets `global.SkiaApi` to the package's CanvasKit backend
(`JsiSkApi(CanvasKit)`, pinned in `frameworks/react-native/guest/skia/package.json`) and `global.SkiaViewApi` to the
guest's view registry. The host only places finished bitmaps. The CanvasKit is OneSim's own build of the Skia milestone
the package ships (m154), with bindings for what stock CanvasKit lacks (every image filter with its crop rect,
`RuntimeShaderBuilder`, `PathEffect.MakeSum`/`MakeCompose`, `Path.MakeFromText`, `Paragraph.getPath`/`extendedVisit`,
`Skia.SVG`); `frameworks/react-native/guest/skia/canvaskit/fetch.sh` downloads it, pinned by tag and sha256, and
`build.sh` builds it from source.
- Colour space: an iOS canvas with `colorSpace="p3"` (the `<Canvas>` default) is drawn on a Display P3 surface, as the
  native Metal layer is, so runtime shaders, noise and blends work in P3; the bitmap is converted to sRGB. `"srgb"`, `""`
  or no value draw in sRGB, any other value keeps the last setting. Android ignores the prop. `makeImageSnapshot` draws
  on an sRGB surface on both platforms.
- `SkiaPictureView` (`<Canvas>`) is a ViewNode with guest-added `__simcoreSkia` (`onesim_protocol::SkiaBitmap`):
  `{path?, width, height, scale}`. `width` x `height` is the size in points it was drawn for (the frame of the last
  `layout`, 0 x 0 before one), `scale` the device scale, `path` a PNG of `width·scale` x `height·scale` pixels (none when
  there is nothing to draw). The host draws the PNG over the node's frame (pixel for pixel when the sizes match, scaled
  otherwise), with a black backing when `opaque`; without `path` it draws nothing.
- Reanimated-driven values (shared values as props, `useClock`, `useDerivedValue` paths and pictures, buffers, animated
  images, textures) run in the guest's UI realm: a change redraws the canvas there and the next tree carries the new
  bitmap, the host only places it. Skia objects reach worklets by reference, as JSI host objects do natively.
- Settle round: after a `layout` whose frame for a Skia node differs from the node's drawn size, the host waits for the
  guest's next tree (Frame Loop `Awaiting::SettleRound`, at most 8 rounds); the guest draws every canvas whose frame
  changed and always answers. A frame equal to the drawn size sends nothing back. In a React Native session the host
  waits up to 20 s for it (`SKIA_DRAW_TIMEOUT`): a CPU-drawn convolution or lighting filter over a full-screen layer
  takes seconds in wasm.
- Guest requests (synchronous, see below): `font.families` `{platform}` → the system family names (sorted, `System`
  first; on Android the device's 34 `fonts.xml` names in its order); `font.match` `{family, weight, italic, platform}` →
  `{data, family}` (base64 static TrueType, variable fonts instanced at `wght` / `ital`, on iOS also at `opsz` 12, the
  optical size Skia's 12 pt CoreText fonts keep at every text size) or null. On iOS `System`,
  `sans-serif` and `.AppleSystemUIFont` are the UI font (SF Pro, Inter in fallback), `serif` / `monospace` Times New
  Roman / Courier New, `Helvetica` is Helvetica or the UI font when the host lacks it, and `""` or an unknown name is
  null, which the guest turns into an empty typeface (`matchFamilyStyle` never returns null natively). A Paragraph with
  no font provider resolves raw CoreText names as iOS does: no family, `System`, `sans-serif` or an unknown name is
  Helvetica, `.AppleSystemUIFont` the UI font; SVG text through the system font manager follows the same rules.
  `Skia.Font(null)` / `Skia.Font(undefined)` throws on both platforms. On Android only those family names match, in any
  case (`sans-serif`, `helvetica`, `sans-serif-medium`, `serif`, `monospace`…; the sans-serif ones are Roboto, a
  `-thin`/`-light`/`-medium`/`-black` name pins the weight); `System`, `Roboto` and any other name are null, which the
  guest turns into an empty typeface that draws nothing, as on the device.
- `install()` cannot wait for the host, so these requests block the guest's JS thread: the Node guest's worker sends
  the request with a `SharedArrayBuffer` flag and waits on it (`Atomics.wait`, 60 s) until the main thread has the
  response. The request on the wire is an ordinary guest request.
- `makeImageFromView` (`Image.MakeImageFromViewTag`) is the guest request `view.snapshot` `{tag}` → `{png, width,
  height}` (base64 PNG, in pixels): the host draws view `tag` and its descendants from the presented scene at the device
  scale, cropped to the view's bounds (to the screen where it sticks out), without its ancestors or the views over it, as
  the native view snapshot does. Skia canvases inside it are drawn from their bitmaps. It needs the scene, so the native
  host answers it on the API thread at its next drain (a tick, wait, input or screenshot); an unknown tag, or a view entirely off screen, is an error, which rejects the promise.
- Not supported (an error naming the method): `Skia.Video` and `getNativeDevice` (WebGPU). Without the pinned package installed, `install()` reports
  `RNSkiaModule` unsupported with the `npm ci` command to run; without the OneSim CanvasKit (or with a stock one), it
  names `fetch.sh`.

### react-native-svg (issue #57)

The host draws react-native-svg (15.16.0, Expo SDK 58). Its native views reach the host in the tree with the props
the package's JS sends (`RNSVGSvgView` and every `RNSVG*` element under it: shapes, `Text`/`TSpan`/`TextPath`, `Image`,
`Use`, `Symbol`, `Defs`, `ClipPath`, `Mask`, `Pattern`, gradients, `Marker`, `ForeignObject`, `Filter` and its `Fe*`
primitives). An `RNSVGSvgView` (`RNSVGSvgViewAndroid` on Android) is a layout leaf: the host writes its subtree out as
SVG, renders it with resvg at the device scale and draws it over the view's frame. The props follow the iOS
implementation (`apple/` in the package): presentation attributes apply only when listed in `propList`, paints are
`{type, payload | brushRef}` (`currentColor` is the Svg's `color`), gradients and patterns are emulated as
`RNSVGPainter` draws them (bounding-box values, `gradientTransform`, elliptical radial gradients; pattern cells
anchored to the Svg, unrotated, at whole device pixels, with `patternTransform` applied to the content), text uses the
system font at its optical size with Core Text's `trak` tracking (Inter with the renderer's fallback tracking).
- Guest-added props: `onSvgLayout: true` on an element with an `onLayout` handler; `__simcoreImage`
  `{path, width, height}` on an `RNSVGImage` whose `src` the guest loaded (pixel size, used when `width`/`height` is 0).
  Without it the image draws nothing.
- Touch: the Svg's elements that respond (`responsible`) or have `onSvgLayout` become child nodes of the Svg node
  with their element tag; their frame is the element's client rect (iOS's UIView frame for an SVG element). A touch is
  hit-tested like iOS: the fill path whatever the fill, the stroke outline, marker shapes, within the clip;
  `pointerEvents="none"` is transparent; the touch goes to the deepest responding element at or above the one hit (a
  `Use` stands for what it draws), else to the Svg view. The guest's `layout` frames for element tags are those client
  rects; the guest fires `topSvgLayout` `{layout: {x, y, width, height}}` (Svg view points, truncated) when one changes,
  and `topLoad` `{source: {width, height, uri}}` when an image has loaded.
- Guest requests (synchronous like `font.match`, since the iOS methods return values): `svg.query` `{tree, width,
  height, tag, method, options, __simcoreFonts?}`, where `tree` is the Svg view as last sent and `width` x `height`
  its laid-out size. `method` is an `RNSVGRenderableModule` method: `isPointInFill` (`options {x, y}` in the element's
  parent coordinates) → bool, `isPointInStroke` (element coordinates) → bool, `getTotalLength` → number,
  `getPointAtLength` (`options {length}`) → `{x, y, angle}` (radians, clamped to the ends), `getBBox` (`options {fill,
  stroke, markers, clipped}`) → `{x, y, width, height}` in the element's coordinates, `getCTM` / `getScreenCTM` →
  `{a, b, c, d, e, f}` to the Svg view's points; or `layout` (`tags`) → `{tag: [x, y, w, h]}` client rects. An unknown
  tag answers the empty value (false, 0, a zero rect, identity).
- `svg.render` `{tree, width, height, scale, appearance, __simcoreFonts?}` (asynchronous, `RNSVGSvgViewModule.toDataURL`)
  → base64 PNG of the Svg drawn into `width` x `height` points (the viewBox fitted to it) at `scale`.
- `RNSVGRenderableModule.getRawResource` never settles, as on iOS (where it is a no-op); `RNSVGSoundModule.playTouchSound`
  does nothing.
- Limits: a `ForeignObject`'s content is rasterized with the RN renderer and placed as an image (it takes no
  touches); `vectorEffect="non-scaling-stroke"` is not emulated inside `Defs` or a `Use`; a character the chosen font
  has no glyph for is not drawn (no font fallback). `SvgImage` and `ForeignObject` have no iOS reference state (they did
  not draw in Expo Go when the references were captured); the wire test and unit tests cover them.

## I. v1 additions: form controls (additive, protocol version stays 1)

- `text_field` gains `"secure"?: bool` (`SecureField`): the host draws one bullet per character; `text` is still the real value.
- New kind `picker`: `{"kind":"picker","id","label": ViewNode,"style":"menu"|"segmented","options":[{"text","action"}],"selected": index|null,"open"?: u64,"disabled"}`. `options` come from the content children carrying `.tag(_:)` (their first text); `selected` indexes the option whose tag equals the selection (null when none does). Running an option's `action` selects it. Menu style (also `.automatic`) is a row: label leading, selected text and `chevron.up.chevron.down` trailing, accent tinted; `open` toggles the menu. Segmented style is a capsule segmented control spanning the proposed width.
- New layer `menu` (in `presentation.layers`, section G): `{"kind":"menu","anchor": picker id,"items":[{"text","action","checked"?: bool}],"dismiss": u64}`, present while a menu picker is open. The host draws a glass card at the anchor; an item's action selects and closes, `dismiss` (tap outside) only closes.
- New kind `slider`: `{"kind":"slider","id","value","min","max","step"?,"field"?:u64,"disabled"}`. The host sends `text_input` (section B) to `field` with a decimal value. The guest clamps and snaps it. The thumb centre travels between half a thumb width from each end. Disabled sliders omit `field`. See section Q for phased editing and tick metadata.
- New kind `progress`: `{"kind":"progress","id","value": fraction 0...1 | null,"label"?: ViewNode}` (`ProgressView`). With a value: a linear capsule bar (label above it). Null: the activity indicator, drawn as a static frame (label below it).
- `LabeledContent` and `Form` add no wire kinds: they are an `hstack` (label, spacer, content with `foregroundColor` secondary) and an inset-grouped `list` (a columns form: section T).
- Inspection: the picker row is a `button` labelled with the picker label (its `value` is the selected text), segments and menu items are `button`s labelled with their text, a slider has role `slider` and its value as `value`.

## J. v1 additions: tab views (additive, protocol version stays 1)

- New kind `tabview` (`TabView`): `{"kind":"tabview","id","selected": index,"tabs":[{"title","systemImage"?: SF symbol,"badge"?: string,"action": u64}],"content": ViewNode}`. Only the selected tab's content is sent. Running a tab's ordinary `action` (section B) selects it. Action `0` disables selection. Guest paths are rooted at `<tabview>/t`, with `ForEach` children keyed by element ID. The guest keeps hidden tabs' state alive, so `@State` and a `NavigationStack`'s path persist across switches.
- Host: the content is placed like a root view with a bottom safe-area inset of 83 pt (scrollers and navigation stacks run under the bar, other content is centred above it), then the iOS 26 floating Liquid Glass tab bar shared with Expo Router native tabs (section H, milestone 3): a capsule 20 pt above the bottom, 94 x 54 pt items at an 86 pt pitch, the selected one on a gray capsule with an accent `<symbol>.fill`, `badge` as a red 18 pt capsule at the icon's top right. Items are buttons `<tabview>#tab-<i>` labelled with the title.
- Default, tab-bar-only and sidebar-adaptable styles use the same `tabview` kind on iPhone.
- Page style uses `{"kind":"pagetabview","id","selected": index,"pages":[{"content": ViewNode,"action"?: u64}],"indexDisplay"?: "automatic"|"always"|"never","indexBackground"?: "automatic"|"always"|"never"|"interactive"}`. Both modes default to `"automatic"`. The guest sends every page and keeps its state alive. The host clips pages to the proposed viewport and uses the current tree's `selected` as the page at rest. A horizontal drag reveals the adjacent page and dispatches its ordinary `action` on release if the page was selected. A dot tap dispatches the same action. A missing action disables selection of that page. A programmatic binding change updates `selected` in the next tree. The index shows automatically for two or more pages, and `"always"` also shows it for one page.

## K. v1 additions: Jetpack Compose on Android (additive, protocol version stays 1)

Compose `TextField` and `Slider` nodes may carry a numeric `props.field`.
The guest registers that field with the current tree version and receives
`text_input` with the new string or a decimal slider value. A `scroll`
modifier takes a boolean axis (`true` is vertical).

Guest: a JVM process running the app's Kotlin code compiled with the Kotlin Compose compiler plugin against the
**real** `androidx.compose.runtime` (composition, snapshots, recomposition) and OneSim's own reimplementation of
`androidx.compose.ui` / `foundation` / `material3` / `activity-compose` (`frameworks/compose`). Material components
are built in Kotlin out of the ui primitives below, as in AndroidX, so the wire only carries **layout primitives
plus a modifier chain**; the host lays them out with Compose's constraint-based measure/place model
(`onesim-render::layout::compose`).

### API

- `create_session` accepts `"framework": "compose"` with `"platform": "android"` (default for compose), `app_path`
  = a `.kt` file or a directory of them. `root_view` names a top-level `@Composable` function with no parameters;
  without it the guest launches the app's `ComponentActivity` subclass (`onCreate` → `setContent { … }`).
- Default device for compose sessions: `pixel-10a` (Android).
- CLI: `onesim run <dir with .kt files> [--root-view Name]` picks compose automatically.

### Guest launch env

Section B env plus `SIMCORE_PLATFORM=android`, `SIMCORE_SCALE` (density), `SIMCORE_INSETS=top,bottom` (dp; status
bar and gesture navigation bar, which an edge-to-edge app draws under).

### ViewNode kind `compose`

`{"kind":"compose","id":"<slot path>","component":"Column"|"Row"|"Box"|"Text","props":{...},"children":[...]}`

Units: dp (= scene points), sp = dp (font scale 1). Colors: `[r,g,b,a]` floats 0...1 (resolved by the guest, so the
Material color scheme and dark theme are guest-side). Shapes: `{"corners":[tl,tr,br,bl]}` in dp, or
`{"percent":[tl,tr,br,bl]}` of the shorter side (`CircleShape` = 50%); absent = rectangle.

| component | props |
|---|---|
| `Box` | `contentAlignment`: `[h, v]` biases -1...1 (default `[-1,-1]` TopStart), `propagateMinConstraints`: bool |
| `Column` | `arrangement`: Arrangement, `alignment`: horizontal bias -1...1 (Start = -1) |
| `Row` | `arrangement`: Arrangement, `alignment`: vertical bias -1...1 (Top = -1) |
| `Text` | `text`, `color`, `fontSize`, `fontFamily`, `lineHeight` (sp), `fontWeight` (100...900), `letterSpacing` (sp), `textAlign`: `start`\|`center`\|`end`, `maxLines`, `minLines`, `softWrap`, `textOverflow`, `italic`, `decoration`, `fontFeatureSettings`, `spans`, `textClick`, `textLayout`, `autoSize`, `linkRanges`, `linkStyles`, `speechRanges`, `selectionColor`, `selectionHandleColor` |
| `TabRow` | Material's tab rows. Children: the tabs, then a divider slot and an indicator slot (both `Box`). Fixed rows (no `scrollable`) split the width into equal whole-pixel tabs as tall as the tallest one, with the divider and indicator at the bottom. `scrollable: true` gives each tab its own width (at least `minTabWidth`, default 90 dp) between `edgePadding`s (default 52 dp) in a horizontal scroller under the divider; `selected` is the tab the host centres. `scroll`: `{"seq": n, "from"?: index, "progress"?: f}`: each new `seq` is a new scroll position (its node id is `<id>@<seq>`), animated from where tab `from` was centred by `progress` |

An optional `Text.spans` array carries `{start,end,color?,fontSize?,fontWeight?,italic?,decoration?,background?,letterSpacing?,letterSpacingEm?,fontFamily?,baselineShift?}` objects.
The half-open offsets count UTF-16 code units in `Text.text`. Later spans override individual specified properties on
overlap. `decoration` is a bitmask (1 underline, 2 strikethrough). Spans also support `fontSizeEm`, `fontFeatureSettings`, `textLocale`, `textTransform: [scaleX,skewX]`
and text foreground effects. `brush` carries `kind` (solid, linear, radial, or sweep), RGBA
`stops` as `[position,color]` pairs, `positions` in device pixels, and a numerical `tile` mode
(0 clamp, 1 repeat, 2 mirror, 3 decal). Null positions use the corresponding paint bounds.
For `kind: "image"`, `image` contains `width`, `height`, `tileX`, `tileY`, and `rgba`
(base64-encoded unpremultiplied sRGB bytes, row-major). Both tile modes use the same numerical values.
`paintAlpha` multiplies the foreground alpha. `textShadow` is `[color,dx,dy,blurRadius]` in
device pixels. `textStroke` has `width`, `miter`, `cap`, `join`, and an optional `pathEffect`.
Effects are `{kind:"dash",intervals,phase}`, `{kind:"corner",radius}`, `{kind:"chain",outer,inner}`,
or `{kind:"stamp",shape,advance,phase,style}`. Stamps use `shape: {path,eoFill?}` (section N)
and `style` of `translate`, `rotate`, or `morph`. Chains apply their inner effect first.
Lengths and stamp coordinates are in device pixels. Stroke objects also accept legacy root-level
`dash` and `phase`. `textFill: true`
clears an inherited stroke. These effects can be supplied on a Text node or overridden on a span.

Text nodes and paragraph spans also accept `lineBreak: [strategy,strictness,wordBreak]` and
`autoHyphens`. Strategy values are 1 greedy, 2 high quality, 3 balanced. Strictness values
are 1 default, 2 loose, 3 normal, 4 strict. Word break values are 1 default, 2 phrase.
`textLocale` is a BCP 47 language tag and chooses the hyphenation dictionary. Discretionary
hyphens produce glyphs with a zero-length source range and are omitted from copy.

Additional paragraph properties include `paragraphAlign`, `paragraphHeight` (sp), `paragraphHeightEm`, and `paragraphIndent`.
Text `textAlign` and span `paragraphAlign` accept physical `left` and `right` and relative
`start` and `end`, alongside `center` and `justify`. Text `textDirection` and span
`paragraphDirection` accept 1 for LTR, 2 for RTL, 4 for content with an LTR fallback,
and 5 for content with an RTL fallback. The guest resolves `Content` using its environment
before sending the request. Direction controls the paragraph base level while glyph runs
retain their own bidi levels and source offsets.
`paragraph` numbers identify paragraph boundaries. `paragraphIndent` is a pair of first-line and
continuation-line units. A unit is `[value,isEm]` with sp used when `isEm` is false.
A `bullet` annotation carries `width`, `height`, and `padding` units plus optional
`shape`, RGBA `color`, `brush`, `alpha`, and `strokeStyle` (the same object as
`textStroke`). Legacy `stroke` sets an unadorned width in device pixels. The marker is drawn in the
paragraph's leading margin. It does not occupy a character offset. Custom marker shapes use the
section N `path` commands and optional `eoFill`, or `roundedOutline` bounds with four
elliptical `cornerRadii`. Shape coordinates are relative to the marker in dp.
`textOverflow` accepts `visible`, `ellipsis`, `startEllipsis`, and `middleEllipsis`. The default is clipping.
For compatibility, an older guest's `clipText: false` requests end ellipsis.

An inline content slot is U+FFFC in `Text.text` and has a corresponding child in source order. `sourceText`
holds the original annotated string, including alternate text. `inlineObjects` entries contain
`[displayOffset,sourceStart,sourceEnd,width,height,verticalAlignment]`. The width and height are sp.
Two optional flags after the alignment indicate which dimensions scale with the chosen base font size.

A `Box` with `selectionContainer: true` groups text selection. A descendant `Text` joins its nearest group if
it carries a `selectionColor` RGBA array. `selectionHandleColor` sets the touch handles. Selection is host-local.
The desktop and browser drivers handle copy and read-aloud requests. `speechRanges` gives optional
`[start,end,verbatim]` substitutions for speech.

A `Text` with a numeric `textClick` callback ID
receives `{"type":"text_click","id":<textClick>,"version":<tree version>,"offset":<UTF-16 caret offset>}`
for a tap. If `linkRanges` contains `[start,end]` pairs, taps outside those glyphs fall through to ancestor
controls and the offset is the hit glyph's first UTF-16 code unit. Keyboard activation sends the
first offset of the focused link. `linkStyles` is an array parallel to `linkRanges` with
`[focused,hovered,pressed]` span objects or null for each variant. When active, the host applies the
variants in that order. The Compose pointer API accepts `hover` and `cancel` events.
Keyboard events `tab` and `shift_tab` traverse the visible links. `enter` and `space` activate
the focused link, and `escape` drops focus. Callback IDs are scoped to a tree version.

The root Compose node can carry `fontResources`, a map from a registered family name to an
array of faces with `data` (base64 font bytes), `weight`, `italic`, and optional TTC `index` fields. The host registers
these faces before measuring text that refers to the family name.

`autoSize` is a triple of minimum, maximum and step units. The host measures candidates and
selects the largest step that fits. A custom strategy sends a `customAutoSize: true` text
node while it evaluates and may append a hidden Text probe after its inline children.
The probe carries `probeConstraints: [minWidth,maxWidth,minHeight,maxHeight]` in device
pixels and has a distinct `textLayout` callback ID. Probes produce measurement records
only. Once the strategy returns a font size, the guest sends the resolved `fontSize`
and `customAutoSize: false`.

A `Text` with a numeric `textLayout` callback ID receives a record in
`{"type":"text_layout","version":<tree version>,"layouts":[{"id":<textLayout>,"geometry":"..."}]}`
on first layout and when its measurement changes. Each record set is one settle round of the Frame Loop, on the native
host and in the browser alike: up to 64 rounds, but from the fifth round on only while a `customAutoSize` text
is negotiating its font size (or was in the round before). Only records that changed are sent; when the only change
is records that went away, nothing is sent and the run ends. The geometry string is semicolon-delimited. The header
contains `width,height,scale,minWidth,maxWidth,minHeight,maxHeight,autoFontSize` (sp, or -1 when unused), followed by an opaque fingerprint
and four coordinates per inline placeholder. Negative-width or negative-height rectangles mark clipped placeholders.
Each line contains `start,end,visibleEnd,left,right,top,bottom,baseline,rtl` followed by five fields per
glyph cluster `start,end,left,right,rtl`. The final record is an overflow bitmask (1 height, 2 width, 4 line cap, 8 ellipsis).
An optional `w` record before the overflow bitmask lists the UTF-16 boundaries of words in
source order, including 0 and the source text length.
Positions and dimensions are device pixels. Offsets count UTF-16 code units, and direction flags are 0 or 1.

For synchronous offscreen text, the guest sends `{"type":"measure_text","id":n,"request":{...}}`
even before its first tree. The request carries `density`, the four pixel `constraints` in the same
order, Text `props`, and optional `fonts` in the same format as `fontResources`.
The host replies on the same channel with `{"type":"text_measurement","id":n,"result":"..."}`.
The result uses the layout string above. An optional `intrinsic` of -1 or 1 requests a single pixel
width (minimum or maximum). An optional `paint` instead requests premultiplied RGBA bytes in base64.
`paint` carries integer `width` and `height` plus `origin: [x,y]` and `clip: [left,top,right,bottom]`
in pixels. A null result means the host rejected the request. The browser uses the same request object
and result encoding through its synchronous guest bridge.

Arrangement: `{"type":"start"|"end"|"center"|"spaceBetween"|"spaceAround"|"spaceEvenly"}` or
`{"type":"spacedBy","space":dp,"align":bias}` (main axis; Column `start` = Top).

`props.modifier` is the Modifier chain in source order (first = outermost):

| entry | meaning (Compose) |
|---|---|
| `{"padding":[start,top,end,bottom]}` | `padding` |
| `{"width":dp}` / `{"height":dp}` | `width` / `height` (`size` = both), coerced into the incoming constraints |
| `{"widthIn":[min,max]}` / `{"heightIn":[min,max]}` | `widthIn` / `heightIn` (`null` = unspecified) |
| `{"requiredWidth":dp}` / `{"requiredHeight":dp}` | `requiredWidth` / `requiredHeight` |
| `{"defaultMinSize":[w,h]}` | `defaultMinSize` (`null` = unspecified) |
| `{"fillMaxWidth":f}` / `{"fillMaxHeight":f}` | `fillMaxWidth` / `fillMaxHeight` (`fillMaxSize` = both) |
| `{"wrapContent":[h,v]}` | `wrapContentSize(align)` (biases) |
| `{"minInteractive":dp}` | `minimumInteractiveComponentSize` (at least dp per side, content centred, may exceed the constraints) |
| `{"align":[h,v]}` / `{"align":bias}` | `BoxScope.align` / `RowScope`/`ColumnScope.align` (parent data) |
| `{"weight":w,"fill":bool}` | `RowScope`/`ColumnScope.weight` (parent data, not a layer) |
| `{"offset":[x,y]}` | `offset` |
| `{"background":{"color","shape"?}}` | `background` |
| `{"border":{"width","color","shape"?}}` | `border` |
| `{"clip":shape}` | `clip` |
| `{"shadow":{"elevation","shape"?}}` | `shadow` (Material tonal shadow, drawn as a soft drop shadow) |
| `{"alpha":f}` | `alpha` |
| `{"clickable":{"action":u64,"enabled":bool,"role"?:"button"\|"switch"\|"checkbox"\|"radio"\|"tab","label"?,"key"?:String}}` | `clickable` / `combinedClickable` / `toggleable` / `selectable`; `key` (enabled only) makes the layer a section L gesture view |
| `{"gesture":{"key":String,"pans":true,"axis"?:"horizontal"\|"vertical"}}` | `pointerInput`, `draggable`, `draggable2D`, `scrollable`: a section L gesture view the size of the wrapped content (`axis` for one-axis drags) |
| `{"ripple":{"color":[r,g,b,a],"bounded":bool,"radius"?:dp,"layer":f,"ripples":[{"origin":[x,y]\|null,"radius":f,"center":f,"alpha":f}]}}` | an indication drawn over the wrapped content (below) |
| `{"tabIndicator":{"index":i,"match":"tab"\|"content","from"?:[a,b,p],"progress"?:f}}` | `tabIndicatorOffset` inside a `TabRow`'s indicator slot: the wrapped content takes tab `index`'s width (`content`: its content's width, centred under it, at least 24 dp; the content width is the tab's natural width less 2 x 16 dp) at its place in the row. While sliding, it is `progress` of the way from a place `p` of the way between tabs `a` and `b`. The layer is as wide as the row |

Host → guest: the section B `action`, section L `gesture` touches (keys `<node id>#m<modifier index>`), `environment`
(appearance → `isSystemInDarkTheme()`), `shutdown`. The guest re-composes and sends a new `tree` after each, once the
Recomposer is idle; it answers every `gesture` message with a tree.

Pointer input (guest): touches become `PointerEvent`s in pixels (`SIMCORE_SCALE`), local to each target's `frame`,
dispatched to the targets in AndroidX's three passes (Initial outer → inner, Main inner → outer, Final outer → inner)
with consumption shared along the path; a `cancel` reaches handlers as lifted, consumed pointers. `withTimeout` in an
`AwaitPointerEventScope` expires by event `time` (a later event) or by the wall clock, so a held finger long-presses
without further events. Material's clickables draw `ripple()`: the guest sends each ripple's progress and the host
derives the geometry from the layer's bounds (Material `RippleAnimation`): radius from 30% of the larger side to
`radius` (or half the diagonal, + 10 dp when bounded), centre from `origin` (the press point; `null` = middle) to the
middle, opacity `alpha`; `layer` is the state layer (drag, focus, hover) over the whole layer (bounded) or a `radius`
circle. Bounded ripples are clipped to the layer. Frame-driven animations (ripples, flings) run on the guest's wall
clock at 60 frames per second and send a tree per frame; `--wait MS` lets that much real time pass for Compose
sessions.

### Android chrome (host)

The host draws the Android status bar (clock "9:41" left, wifi and battery right, as in the emulator's demo mode) over
the top inset and the gesture navigation handle centred in the bottom inset; app content is laid out full screen
(edge-to-edge). Layout is in whole device pixels like Compose (`roundToPx` for dp values, text sizes rounded up), and
text is drawn at a whole-pixel font size (Android floors `sp × density`). Elevation draws Android's ambient + spot
shadow pair (the spot shadow shifts down with distance from the top of the screen).

## L. v1 additions: SwiftUI gestures (additive, protocol version stays 1)

- Modifier `{"gesture": {"key": String, "pans": bool}}`: the view carries SwiftUI gestures (`.gesture`, `.simultaneousGesture`, `.highPriorityGesture`, `onLongPressGesture`, `onTapGesture(count: 2+)`, `onTapGesture(coordinateSpace:perform:)`). Each attachment has its own key (`<path>#g<n>`; `.gesture(a).gesture(b)` gives `a` the inner one). `pans` is true when one of the gestures follows a moving finger (drag, magnify, rotate). The host wraps the modified view in a layout-only node (`<id>#gesture<n>`, hidden from inspection) whose frame is where the view is drawn (moved by `.offset`).
- Modifier `{"offset": {"x", "y"}}` (`.offset`): the view is drawn and hit-tested moved by (x, y) points; layout keeps its original place.
- Host → guest `{"type":"gesture","phase":"start"|"move"|"end"|"cancel","time": ms,"points":[[x,y],...],"targets":[{"key","frame":[x,y,w,h]}]}`: one touch event on gesture views, in screen points. `targets` are the gesture views under the finger where the touch began, innermost first (the topmost one with gestures, then its ancestors with gestures), fixed for the whole sequence. Not version-gated: keys are structural paths. The guest answers every `gesture` message with a tree. C ABI: `simcore_runtime_set_gesture_callback` (header `simcore_runtime.h`); the web build calls the same callback.
- Who gets a touch: a control (button, toggle, field, slider, key) above the innermost gesture view takes it, as a `Button` inside a view with gestures does; otherwise the gesture views do, and the touch never scrolls, swipes a sheet or presses a control. When no target `pans` and the touch began in a scroller, moving it more than 10 pt hands it to the scroller: the gesture views get `cancel`.
- Input: `click` = `start` + `end` (48 ms apart), `double_click` = two clicks, the second 100 ms after the first lifts (off gesture views: two clicks), `down`/`up` = `start`/`end`, `drag` = `start`, 8 `move`s 16 ms apart, `end`. New pointer kinds `{"kind":"long_press","x","y","duration"?: s}` (default 1 s; the resting finger is reported every 100 ms), `{"kind":"pinch","x","y","scale"}` and `{"kind":"rotate","x","y","degrees"}` (two fingers centred on (x, y), 100 pt apart side by side, spread to `scale` times that or turned clockwise, in 8 steps). Live transports (native window, web) send `start`/`move`/`end` as the finger moves, and report a resting finger every 50 ms (`Interaction::hold`) so a long press fires while held. Synthesized gestures never overlap in time. CLI: `--drag LABEL,DX,DY`, `--long-press LABEL_OR_X,Y`, `--double-click LABEL_OR_X,Y`, `--down LABEL_OR_X,Y` / `--up LABEL_OR_X,Y` (a finger held down in between), `--pinch LABEL_OR_X,Y,SCALE`, `--rotate LABEL_OR_X,Y,DEGREES`; a label may also name any text (views with gestures have no control role).
- Guest semantics (`frameworks/swiftui/Sources/SwiftUI/Gestures.swift`): each sequence builds recognizers from the gestures registered by the latest evaluation. `TapGesture`/`SpatialTapGesture` fail past 10 pt of movement, count taps within 350 ms and 45 pt; `LongPressGesture` reports `true` at touch down and succeeds after `minimumDuration` within `maximumDistance`; `DragGesture` activates at `minimumDistance` (translation from the touch-down point, velocity over the last 100 ms, predicted end using UIKit normal deceleration (0.998 per ms)); `MagnifyGesture`/`RotateGesture` need two fingers and activate past their minimum delta. Exclusive candidates (normal and high-priority gestures) are ranked high-priority ones outermost first, then the rest innermost first: the first to commit (active or ended) wins unless a higher-priority gesture remains possible, in which case its callbacks wait for that gesture to fail. Normal candidates otherwise use commit order. `ExclusiveGesture` similarly waits for its first branch to fail within a touch sequence. Competing multi-taps retain the touch session across sequences and request a guest tick for the 350 ms timeout. Spatial events expose point order, locations and cancellation as touch events. The protocol does not provide device kind, modifiers or poses. Simultaneous gestures always run. Losers and failures reset their `@GestureState`.

## M. v1 additions: SwiftUI grids, lazy stacks, geometry (additive, protocol version stays 1)

Existing `vstack`, `hstack`, and `scroll` documents parse unchanged. New fields are omitted when absent.

### Kinds

| kind | fields |
|---|---|
| `grid` | `"alignment"` (default `"center"`), `"horizontalSpacing"?`, `"verticalSpacing"?`, `"rows": [{"alignment"?, "cells": [ViewNode]}]`. Spacing defaults to 8 on the host. Columns are sized from the cells; the grid does not stretch to the proposed width. A cell's `gridCellColumns` modifier is its column span (default 1). |
| `lazyGrid` | `"axis": "vertical"\|"horizontal"` (`LazyVGrid` is vertical), `"alignment"`, `"spacing"?` (gap between lines; default 8), `"tracks": [GridTrack]`, `"children": [ViewNode]`. `GridTrack` is `{"size": "fixed"\|"flexible"\|"adaptive", "value"?, "min"?, "max"?, "spacing"?, "alignment"?}`. `min`/`max`/`value` use the `"inf"` float. One adaptive track repeats to fill the cross axis. Children are built eagerly. |
| `geometry` | `"proposal": [w, h]` (the size the guest built the child with), `"child": ViewNode`. The host lays the child out in the parent's finite proposal and, when that differs from `proposal` by more than half a point, sends a `geometry` message. |
| `viewThatFits` | `"axes": "both"\|"horizontal"\|"vertical"` (default `"both"`), `"children": [ViewNode]`. The host shows the first child that fits on those axes, else the last. An unbounded axis always fits. |

`vstack` / `hstack` gain `"pinned": "headers"\|"footers"\|"both"` when a lazy stack asks for pinned section views. The host pins a descendant marked with the `pin` modifier; section footers are not pinned. `scroll` accepts `"axis": "vertical"\|"horizontal"\|"both"` and `"indicators": "automatic"\|"hidden"`. Indicators are not drawn either way.

### Modifiers

| JSON | SwiftUI |
|---|---|
| `{"id": String}` | `.id(_:)`. Names the view for `scrollTo`. Does not reset `@State`. |
| `{"pin": "header"}` | Section header inside a lazy stack with `pinnedViews: .sectionHeaders`. |
| `{"gridCellColumns": u32}` | `.gridCellColumns(_:)`. Read by `grid`; no effect elsewhere. |
| `{"contentMargins": Edges}` | `.contentMargins`. The length is already resolved onto the edges. Honored on `ScrollView` only. `ContentMarginPlacement.scrollIndicators` uses the same insets. |
| `{"scrollIndicators": {"horizontal"?, "vertical"?}}` | `.scrollIndicators(_:axes:)`. Values `"automatic"`, `"visible"`, `"hidden"`. |
| `{"scrollBounceBehavior": "automatic"\|"always"\|"basedOnSize"}` | `.scrollBounceBehavior(_:axes:)`. |
| `{"scrollDisabled": bool}` | `.scrollDisabled(_:)`. |
| `{"scrollClipDisabled": bool}` | `.scrollClipDisabled(_:)`. |
| `{"rotation3d": {"angle", "axis": [x, y, z], "anchor"?: [x, y], "anchorZ"?: f64, "perspective"?: f64}}` | `.rotation3DEffect(_:axis:anchor:anchorZ:perspective:)`. Projected onto `VisualOp::Projection` around the laid-out bounds and anchor. |
| `{"scrollTargetBehavior": "paging"\|"viewAligned"}` | `.scrollTargetBehavior`. A custom `ScrollTargetBehavior.updateTarget` is not called. |
| `{"scrollTargetLayout": bool}` | `.scrollTargetLayout(isEnabled:)`. Direct children are scroll-target stops for `.viewAligned`. |
| `{"scrollPosition": null}` | `.scrollPosition(id:)`. The id binding is `String` or `Int`. |

### Messages

Guest → host, not version-gated (ids are structural paths):

```json
{"type":"scroll_to_id","scroll":"<scroll node id>","target":"<id>","anchor":[x,y],"animated"?:bool}
```

`anchor` is a unit point and is omitted for the top-leading default. The host applies it on the next settle round without waiting for another tree. A target or scroll the current tree lacks waits for the next tree, then the request is dropped. C ABI: `simcore_send_line` (NUL-terminated JSON line).

Host → guest:

```json
{"type":"geometry","frames":{"<geometry id>":{"width":0,"height":0,"x":0,"y":0,"safeTop":0,"safeBottom":0,"safeLeading":0,"safeTrailing":0}}}
```

```json
{"type":"scroll_position","scroll":"<scroll id>","target":"<id>"}
```

`target` is null when no anchored view is at the top of the scroll. The guest answers with a new tree. C ABI: `simcore_runtime_set_layout_callback` receives the whole line. The web build exports both symbols and runs the same rounds.

### Settle rounds

After every layout the Frame Loop (`onesim-frame`) runs settle rounds until a round has nothing to send. Each round sends
at most one message and waits for the tree it causes: in order, a due `scroll_to_id` (applied in place, no message),
`geometry` for readers whose frame changed, the `layout` sizes of shapes and visual effects still waiting for one, and
the `scroll_position` writeback. A run stops after 4 rounds; the next tree starts a new one. Every correction is sent
once per value: a guest that does not answer (the round gives up after 2 s on the native host, at once in a live
viewer with `settle: false`) keeps what it was told and the run moves on to the next kind. A restarted guest is told
everything again. Input that arrives between rounds waits for the round's tree. The browser runs the same rounds;
its linked guest answers inside the callback, so a whole run finishes within the call that caused it.

### Host layout notes

- `GeometryReader` is greedy on each finite axis. A missing axis uses the guest's proposal so an unbounded scroll axis does not expand forever. `safeAreaInsets` are the device insets from `SIMCORE_INSETS`, not the unconsumed proposal. `frame(in: .local)` is origin zero; `.global` and `.named` are the screen frame from the host. One correction pass converges for a reader whose proposal does not depend on its child's ideal size.
- `.paging` stops on multiples of the scroll view's main-axis size, including the max offset. `.viewAligned` stops on the content origin of each `scrollTargetLayout` child. A finger that lifts at rest springs to the nearest stop. A coast springs there when its velocity hits zero. A resting CLI `--scroll` does not snap. A large-title collapse snap still wins inside its band.
- `scrollTo` aligns the target's anchor with the same anchor of the scroll viewport: `offset = content - (viewport - targetSize) * anchor`, clamped to the max offset. `content` is the target's position in the scrolled content.
- `.scrollPosition` writeback sends the anchored id whose content position is the greatest that is still at or above the top edge (within 1 pt). Setting the binding to a new id sends `scroll_to_id`. A writeback of the same id does not.

## N. v1 additions: SwiftUI shapes and paths (additive, protocol version stays 1)

- `shape` kind gains new `shape` values: `"ellipse"`, `"unevenRoundedRectangle"`, `"containerRelative"`, `"concentricRectangle"`, and `"path"`, alongside existing `"rectangle"`, `"circle"`, `"capsule"`, `"roundedRectangle"`.
- Additional optional `shape` fields:
  - `"cornerSize"?: [w, h]` (for `RoundedRectangle(cornerSize:)`)
  - `"cornerRadii"?: [topLeading, topTrailing, bottomTrailing, bottomLeading]` (for `UnevenRoundedRectangle`)
  - `"cornerStyle"?: "continuous"|"circular"` (default `"circular"` when omitted for fast-path compatibility; SwiftUI emits `"continuous"` for `.continuous` shapes)
  - `"concentric"?: {"corners": [{"fixed": r}|{"concentric": min?}, ...4], "uniform"?: "all"|"top"|"bottom"|"leading"|"trailing"|"topAndBottom"|"leadingAndTrailing"}` (for `ConcentricRectangle`)
  - `"path"?: [PathOp]` where `PathOp` is `{"m":[x,y]}`, `{"l":[x,y]}`, `{"q":[cx,cy,x,y]}`, `{"c":[c1x,c1y,c2x,c2y,x,y]}`, or `"z"`
  - `"pathSize"?: [w, h]` and `"custom"?: bool`: when `custom` is true, the guest evaluates `Shape.path(in:)` in Swift for the shape's laid-out bounds. When a custom shape's laid-out `(w, h)` differs from `pathSize` (or `pathSize` is absent), the host sends a `layout` message (`{"type":"layout","frames":{"<id>":[x,y,w,h]}}`) and waits for the guest's updated tree. C ABI: `simcore_runtime_set_layout_callback` (header `simcore_runtime.h`); the callback receives the whole JSON line, including in the web build.
  - `"sizeHint"?: "square"|{"fixed":[w,h]}|{"aspect":ratio}|{"ideal":[w,h]}` (from custom `Shape.sizeThatFits(_:)`)
  - `"mirrorRtl"?: bool` (from `Shape.layoutDirectionBehavior`)
  - `"fillStyle"?: {"eoFill"?: bool, "antialiased"?: bool}` (`FillStyle`)
- `stroke` object allows optional `"color"` (omitted means inherit current foreground color, matching `ForegroundStyle`) and gains optional `StrokeStyle` fields: `"lineCap"?: "butt"|"round"|"square"`, `"lineJoin"?: "miter"|"round"|"bevel"`, `"miterLimit"?: f64` (default 10), `"dash"?: [f64]`, `"dashPhase"?: f64`, `"antialiased"?: bool` (default true), `"inset"?: f64` (`InsettableShape.strokeBorder`).
- New modifier `{"containerShape": {"shape": "...", ...}}` (`.containerShape(_:)`): records the enclosing container shape and its laid-out frame so descendant `ContainerRelativeShape` and `ConcentricRectangle` nodes resolve their corner geometry concentrically against the container's corners and edge insets.

## O. v1 additions: text and image styling (additive, protocol version stays 1)

Existing `text` and `image` documents parse unchanged. New fields are omitted when absent. `Font` system fonts gain an optional `"design"` (`"default"`, `"serif"`, `"rounded"`, `"monospaced"`).

### Run fields

A run may also carry `kerning`, `tracking`, `baselineOffset` (points), `fontDesign`, `fontWidth`, `monospaced`, `monospacedDigit`, `textScale` (`"default"` or `"secondary"`), `underlinePattern`, `underlineColor`, `strikethroughPattern`, `strikethroughColor`. `underline` and `strikethrough` stay booleans. Pattern and color are separate keys so a lone run can still emit underline as a modifier.

### Modifiers

| JSON | SwiftUI |
|---|---|
| `{"kerning": points}` | `.kerning(_:)`. Added to the font's fitted tracking. |
| `{"tracking": points}` | `.tracking(_:)`. Added the same way. Kerning and tracking add when both are set. |
| `{"baselineOffset": points}` | `.baselineOffset(_:)`. Positive lengthens the line downward and leaves the glyphs at the top, so a center-aligned sibling sits lower by half the offset. Negative moves the glyphs down and lengthens the line by the same amount. |
| `{"fontDesign": FontDesign or null}` | `.fontDesign(_:)`. `null` restores the default design. |
| `{"fontWidth": FontWidth or null}` | `.fontWidth(_:)`. `compressed`, `condensed`, `standard`, `expanded`. `null` is standard. |
| `{"monospaced": bool}` | `.monospaced(_:)`. |
| `{"monospacedDigit": bool}` | `.monospacedDigit()`. OpenType `tnum`. |
| `{"textScale": "default"\|"secondary"}` | `.textScale(_:isEnabled:)`. Secondary glyphs are 0.86 of the current size. The line box stays the unscaled size. |
| `{"truncationMode": "head"\|"tail"\|"middle"}` | `.truncationMode(_:)`. The ellipsis is `…`. Default is tail. |
| `{"lineLimit": null}` or `{"lineLimit": {"min"?, "max"?, "reserves"?}}` | `.lineLimit`. `max` truncates. `min` reserves that many lines of height. `reserves: true` reserves `max` when set, otherwise `min`. `null` clears both. |
| `{"underline": {"active", "pattern"?, "color"?}}` | `.underline(_:pattern:color:)`. |
| `{"italic": bool}` | `.italic(_:)`. |
| `{"textCase": "uppercase"\|"lowercase" or null}` | `.textCase(_:)`. The stored label is the folded string. `null` restores the original case. |
| `{"allowsTightening": bool}` | `.allowsTightening(_:)`. Pulls tracking by up to 5% of the point size when a line overflows, then scales. |
| `{"minimumScaleFactor": factor}` | `.minimumScaleFactor(_:)`. Scales the type down to `factor` before truncation. |
| `{"lineSpacing": points}` | `.lineSpacing(_:)`. Adds points between text lines. |
| `{"symbolRenderingMode": SymbolMode or null}` | `.symbolRenderingMode(_:)`. `monochrome`, `hierarchical`, `palette`, `multicolor`. `null` is monochrome. |
| `{"symbolVariableValueMode": "color"\|"draw" or null}` | `.symbolVariableValueMode(_:)`. There is no variable value on the wire, so the mode selects the AppKit configuration only. |
| `{"symbolColorRenderingMode": "flat"\|"gradient" or null}` | `.symbolColorRenderingMode(_:)`. |
| `{"allowedDynamicRange": "standard"\|"constrainedHigh"\|"high" or null}` | `.allowedDynamicRange(_:)`. Parsed. Drawing stays standard range. |
| `{"strikethroughStyle": LineStyle}` | `.strikethrough(_:pattern:color:)`. The bool overload stays `{"strikethrough": bool}`. |

`LineStyle.pattern` is `solid` (default), `dot`, `dash`, `dashDot`, or `dashDotDot`.

### Image fields

`image` gains optional `renderingMode` (`"template"` or `"original"`), `symbolRenderingMode`, `interpolation` (`"none"`, `"low"`, `"medium"`, `"high"`), `antialiased`, `symbolColorRenderingMode`, `symbolVariableValueMode`, `dynamicRange`, and `bitmap`.

`template` forces a monochrome symbol. `original` uses multicolor when no symbol mode is set. Interpolation `none` is nearest, `low` is bilinear, `medium` and `high` are bicubic (the default). `antialiased: false` forces nearest. `bitmap` is `{"path", "width", "height", "scale"}`: a file the guest already loaded (an `AsyncImage` file URL). `width` and `height` are points (pixels divided by `scale`; `scale` of `0` means 1). When they are `0`, the host uses the file's pixel size divided by `scale`. The destination is local to the image node.

### Host notes

- Serif uses `.New York` when that family is installed, otherwise a generic serif. Rounded uses `.SF NS Rounded` when installed, otherwise SF Pro. Monospaced uses `.SF NS Mono` when installed. Optical tracking stays on the default SF sans and is dropped for serif, rounded, and mono. The `wdth` axis is not driven: condensed is 0.80 of the standard face's advance, compressed is 0.70, and expanded stays the standard face. A missing face is a gap, not a protocol change.
- Colored symbols (hierarchical, palette, multicolor, gradient, or a non-automatic variable mode) are an AppKit RGBA bitmap on macOS when the pixels have chroma. Palette is the foreground at full, 0.6 and 0.3 alpha. The Phosphor fallback stays an alpha mask. The default monochrome path is unchanged.
- `textCase` is folded before measure. Tightening runs before `minimumScaleFactor`, and truncation runs on the scaled text. The probe that decides to scale counts wrapped lines against the line cap, so a one-line limit scales a sentence that would otherwise wrap. Shaping uses the visual width divided by the font-width scale, and truncation keeps each surviving run's original index.

### Control, label and text styling

These modifiers are inherited by the subtree, like the text modifiers above. The guest resolves the SwiftUI environment and sends the result.

| Modifier | Meaning |
|---|---|
| `{"labelStyle": "automatic"\|"titleAndIcon"\|"iconOnly"\|"titleOnly"}` | Built-in `.labelStyle(_:)`. `iconOnly` and `titleOnly` lay out one part of each `label` below, still named by the title. A toolbar button shows a label's icon unless the style is `titleOnly` (title) or `titleAndIcon` (both). The guest evaluates a custom `LabelStyle`'s `makeBody` itself and sends `automatic` on its result. |
| `{"controlSize": "mini"\|"small"\|"regular"\|"large"\|"extraLarge"}` | `.controlSize(_:)` and `\.controlSize`. Bordered, bordered-prominent and glass buttons: mini and small are 28 pt tall with the subheadline size (10 pt side padding), regular 34.33 (12), large and extraLarge 50.33 (20). |
| `{"buttonBorderShape": {"shape": "automatic"\|"capsule"\|"roundedRectangle"\|"circle", "radius"?: points}}` | `.buttonBorderShape(_:)` for bordered and glass buttons. Automatic is a capsule. A rounded rectangle without a radius uses 6 pt (mini, small), 7 (regular) or 8.5 (large). A circle is as tall as it is wide (`look.rs` `circle_button`). |
| `{"menuIndicator": "automatic"\|"visible"\|"hidden"}` | `.menuIndicator(_:)` and `\.menuIndicatorVisibility`. `hidden` drops a menu picker's chevrons. |
| `{"redacted": "placeholder"\|"privacy" or null}` | The resolved redaction: `.redacted(reason:)` with `.placeholder`, `.privacySensitive()` under `.privacy` (`privacy`), `.unredacted()` (`null`). Text lines become rounded bars of the content color at 16% (0.7 × the point size tall, wrapped lines as wide as the offered width, the last line 4 pt shorter than its text; privacy bars are inset 8 pt leading and 6.33 trailing). Symbols become a point-size square. |
| `{"symbolVariant": ["slash"\|"circle"\|"square"\|"rectangle"\|"fill", ...]}` | The resolved `\.symbolVariants` (`.symbolVariant(_:)` adds to the inherited set; `[]` is none). Symbol names gain `.slash`, the shape, then `.fill`. When that symbol does not exist the host drops the slash, then the shape, then the fill. |
| `{"symbolEffect": {"effect", "direction"?, "active"}}` | `.symbolEffect(_:options:isActive:)` and `(_:options:value:)`. The symbol draws at rest: an active `scale` `up` is 1.28 times and `down` 0.53 times its size around its centre in an unchanged frame, and an active `disappear` hides it. Animated effects are not played. |
| `{"preferredColorScheme": "light"\|"dark"}` | Root node only. The guest puts the first `.preferredColorScheme(_:)` of the evaluation on the root (and evaluates again so `\.colorScheme` reads it). The host lays out the whole scene, status bar included, in that appearance. |

- `.sensoryFeedback` sends `{"type":"event","name":"module.called","detail":{"module":"SensoryFeedback","method":"perform","args":[{"type", "weight"?, "flexibility"?, "intensity"?}]}}` when its trigger changes and its condition or closure allows it. `type` is the feedback name (`success`, `impact`, ...).
- `.help(_:)` sets the accessibility hint (section U).
- `.textSelection(.enabled)` adds a long press with a context menu (section W) holding Copy. Copy puts the text of the region on the pasteboard.

## P. v1 additions: SwiftUI animation and transitions (additive, protocol version stays 1)

Existing view trees parse unchanged. New modifiers are omitted when absent.

### Modifiers

| JSON | SwiftUI |
|---|---|
| `{"animation": AnimationSpec \| null}` | `withAnimation` (on root), `.animation(_:value:)`, `.animation(_:)`, `.transaction`. `null` disables animation for the subtree. `AnimationSpec` is `{"curve", "duration", "delay", "speed", "repeat"?: u32 \| "forever", "autoreverses", "token"}`. `curve` is `"linear"`, `"easeIn"`, `"easeOut"`, `"easeInOut"`, `{"bezier": [x1, y1, x2, y2]}`, `{"spring": {"mass", "stiffness", "damping", "initialVelocity", "settling"}}`, or `{"samples": [f64...]}` (for `CustomAnimation`). `token > 0` fires once when bumped; `token == 0` animates any property change. |
| `{"transition": {"insertion": Effect, "removal": Effect, "animation"?: AnimationSpec}}` | `.transition(_:)`. `Effect` holds optional `opacity`, `scale`, `blur` (Gaussian radius in points), `scaleX` / `scaleY` (one axis; React Native LayoutAnimation), `anchor`, `offset` (`[x, y]`), and `edge` (`"top"\|"bottom"\|"leading"\|"trailing"`). |
| `{"matchedGeometry": {"id", "namespace", "properties": "frame"\|"position"\|"size", "anchor": [x, y], "isSource": bool}}` | `.matchedGeometryEffect(id:in:properties:anchor:isSource:)` with `@Namespace`. |
| `{"contentTransition": "identity"\|"interpolate"\|"opacity"\|"numericTextUp"\|"numericTextDown"\|"symbolEffect"}` | `.contentTransition(_:)`. Inherited by `text` and `image` descendants. |

### Messages

Guest → host (not version-gated, sent via `simcore_send_line`):

```json
{"type":"schedule","afterMs":16.0}
```

Requests a `tick` in `afterMs` ms (omitted/`null` cancels pending ticks). Used by `TimelineView`, `PhaseAnimator`, `KeyframeAnimator`, and `withAnimation` completion callbacks (SwiftUI), and by frame callbacks and session timers (React Native, below).

Host → guest (delivered to `simcore_runtime_set_layout_callback`):

```json
{"type":"tick","time":16.0}
```

Advances the guest's monotonic animation clock (`time` in ms; starts at 0). On normal renders (`action`, launch, `environment`), any changed `schedule` line is emitted before `tree`; in response to `tick`, the guest emits any new `tree` first and always terminates with a `schedule` line so the host observes both atomically. The guest optionally reads `SIMCORE_TIME` (Unix epoch seconds as a decimal float) at launch to anchor `TimelineView` / `Date` deterministically in tests.

### Session clock: React Native guests

A React Native guest (`frameworks/react-native/guest/clock.js`) keeps its animation time on the session clock too, with the same two messages:

- **Every `tick` is one display frame at `time`.** The host sends a React Native guest every tick, due or not (unlike a SwiftUI guest, which gets only the ticks it asks for), so work it starts between frames (a JS timer, a commit) never reads a lagging clock. The guest moves its clock to `time` (never backwards), runs the session timers due by then (earliest first), then every frame callback requested before the tick, each with `time` as its timestamp. Callbacks requested meanwhile wait for the next tick. Once the JS work the frame set off has run (a `runOnJS` → React commit → an effect that starts another animation), its new tree (if anything changed) goes out, then the `schedule` that answers the tick; every `tick` gets a `schedule`, also when nothing ran. Messages the host queued behind the tick (scroll positions after momentum) follow its answer.
- **`schedule`**: `afterMs` is the time to the next frame while frame callbacks wait (frames fall on multiples of 1000/60 ms (60 Hz) of session time, so how a span is split into waits does not move them), else the time to the next session timer, else omitted. Outside a tick the guest sends one only when it needs a tick sooner than it last said (an animation starts while idle). A new guest instance (first start or reload) sends one at once, and carries on from the last `tick` time its predecessor heard.
- **Between ticks time stands still**, but a frame requested from outside any frame (an event, a JS timer, a commit, UI-realm work that may have dirtied Reanimated mappers) still runs soon as a zero-time frame at the current time, as the next vsync would: a gesture-driven `useAnimatedStyle` or an animation's first frame shows without a tick, while running animations hold their values. Zero-time frames run only what was requested from outside a frame, at most once per 1000/60 ms (one frame) of real time (at once after a tick), so nothing spins. Reanimated's UI-runtime display link (which react-native-worklets re-requests after every frame) runs only when its queue has work or mappers may be dirty, so an app at rest lets the host stop ticking.
- **On the session clock:** `requestAnimationFrame` / `cancelAnimationFrame` of the React Native realm and Reanimated's UI realm (so `useFrameCallback`'s `FrameInfo.timestamp` / `timeSinceFirstFrame`, `useAnimatedStyle` mappers and every `withTiming` / `withSpring` / `withDecay` / `withRepeat` / `withSequence` / `withDelay`); `_getAnimationTimestamp`; the UI realm's `performance.now`; event timestamps of `useEvent` handlers; React Native Animated's animation time (`AnimationTimingUtils`' default provider, patched in the bundle, so `Animated.timing` / `spring` / `decay` with the JS driver); the Reanimated CSS engine's frames, delays and durations (a session timer at most a frame long runs on the next frame); and `LayoutAnimation`'s `onEnd`.
- **On the wall clock:** JS timers (`setTimeout`, `setInterval`, `setImmediate`, `queueMicrotask`), `Date.now`, the React Native realm's `performance.now` (React's scheduler), native navigation transition events (`SIMCORE_NAV_MS`), notification delivery, media playback and network. This mirrors a SwiftUI guest, whose session clock drives animations and timelines while Foundation timers and dispatch queues run in real time: timers are not animation time, and React's scheduler and app logic must keep running between ticks (a live viewer stops ticking once nothing animates).
- **`--wait MS`** (CLI, `Host::wait`): the session clock moves `MS` in 60 Hz frames (`1000/60` ms, or to the guest's next due tick when sooner), and each frame waits until as much real time has passed, so JS timers and loads (fonts, images, fetches) started before or during the wait run too; then the host waits for the guest to go quiet. So `--wait N` advances every animation above by exactly `N` ms: a 600 ms linear `withTiming` started by a click is at 50% after `--click X --wait 300`, and so is one after `--wait 150 --wait 150`. `--wait 0` moves nothing. An endless animation (`withRepeat(..., -1)`) keeps asking for frames, and the wait still returns after `MS`. A screenshot without `--wait` shows the frame at the current session time (an animation a click started is at its first frame). Animations that integrate frame by frame (Reanimated's `withDecay` compounds its velocity on every frame) depend on where the frames fall, as on a device: the same waits give the same values, but the extra frame at the end of a split wait moves them slightly.
- Inputs: before a pointer, drag or key input, a guest whose clock lags the session clock gets a `tick` first (as for SwiftUI), so what the input starts begins at the right time.

### Host animation semantics

- `onesim_render::Animator` diffs each new target `Scene` against the previously displayed `Scene` (by `(node.id, node.anchor)`), interpolating `bounds`, `opacity`, `fill`, `stroke`, `radius`, `text.color`, `symbol.color`, and `glyph.color` with the node's `AnimationSpec` (retaining spring velocity on interruption).
- Inserted/removed subtrees under an animated update play their `.transition` (defaulting to `.opacity` when no explicit transition is attached); removed subtrees render as non-interactive ghosts until settled.
- Same-frame `.matchedGeometryEffect(isSource: false)` aligns the non-source subtree to its matching `isSource: true` frame during layout; cross-frame pairs morph bounds and cross-fade between exiting and entering nodes.
- `.contentTransition` cross-fades (`.opacity` / `.symbolEffect`) or rolls (`.numericText`) text and symbol changes.
- CLI: `--wait MS` steps the session clock deterministically in frame slices; `--settle` advances until all finite animations, scroll/sheet/back springs, and indicator fades settle. Live viewers (`onesim window`, `onesim-web`) advance animations via `tick(dt)` while `is_animating` is true and go idle once settled.

## Q. v1 additions: SwiftUI controls (additive, protocol version stays 1)

Menu, Link, control styles and Gauge (`frameworks/swiftui/Sources/SwiftUI/Styles.swift`). Custom styles (`ButtonStyle`, `ToggleStyle`, `ProgressViewStyle`, `GaugeStyle`, `MenuStyle`) add nothing to the wire: the guest evaluates their `makeBody` in place of the control.

- `button` gains `"selected"?: bool` (`.toggleStyle(.button)`): the toggle's state. The host draws the label in accent with bordered-button padding, inside an accent capsule at 16% alpha while selected; inspection role `toggle`, value `on` / `off`.
- `picker` `style` gains `"wheel"`: the options on a drum, the selected one centred in a gray highlight band, three rows each side squashed and dimmed. Each visible unselected row is a `button` running that option's action. `.palette` is sent as `segmented`; `.inline` inside a list and `.navigationLink` are built by the guest from `button` rows (`value: "checked"` on the selected row, an accent `checkmark` image) and a `navigationLink`-style button that pushes them as a screen.
- `NavigationLink` outside a `List` / `Form` is sent with the enclosing button style (default `automatic`) instead of `navigationLink`.
- Layer `menu` (section I) gains `"centered"?: bool` and item fields `"systemImage"?: string`, `"destructive"?: bool`, `"divider"?: bool`, `"disabled"?: bool` (dimmed, no action). A `Menu` sends a `button` (its label, the enclosing button style) whose action toggles the layer, and while open a layer `{"kind":"menu","anchor": menu id,"centered": true,"items": [...],"dismiss"}`. A centred card is centred on the anchor, its top 10.5 pt above the anchor's centre; items with icons draw the symbol in a leading column; destructive items are red; a `divider` item has a 21 pt gap with a separator above it. Running an item's action runs the button's action and closes the menu. Toggles in a menu are checked items; a picker's options are inline checked items between separators.
- `progress` gains `"currentValueLabel"?: ViewNode`, drawn under a linear bar (caption, secondary). `.circular` is sent with `value: null` (the spinner).
- New kind `gauge`: `{"kind":"gauge","id","style": "automatic"|"linearCapacity"|"accessoryLinear"|"accessoryLinearCapacity"|"accessoryCircular"|"accessoryCircularCapacity","value": fraction 0...1,"label"?,"currentValueLabel"?,"minimumValueLabel"?,"maximumValueLabel"?}` (labels are ViewNodes; `EmptyView` ones are omitted). `automatic` and `linearCapacity`: label centred above a 16 pt accent capacity bar, min/max labels beside it, the current value centred below. `accessoryLinearCapacity`: label leading above a 4 pt bar. `accessoryLinear`: an 8 pt primary bar with a dot at the value, no label. `accessoryCircularCapacity`: a 58 pt ring filled clockwise from the top, the current value inside. `accessoryCircular`: a 58 pt arc open at the bottom with a dot at the value, the current value inside and the label in the opening. Inspection value: the fraction.
- Slider endpoints use an `hstack` with the minimum label, the `slider` (id `<id>/s`) and the maximum label. Optional slider fields are `modern`, `rtl`, `label`, `currentValueLabel` (a view), `neutralValue`, `enabledBounds` (`[lower, upper]`), and `ticks` (objects with `value` and optional `label`). A stepped modern slider derives its marks from the range and step.
- A slider advertising `editing: true` accepts `start:<value>`, `move:<value>`, `end:<value>`, or `cancel` over `text_input`. It calls `onEditingChanged` once at the first movement and once when editing ends. A plain decimal is an atomic value change and brackets the change with both callbacks.

## R. v1 additions: SwiftUI gradients, Canvas and effects

The host lists `canvas`, `canvasItem` and `visualEffect` in `get_capabilities.views`.
A shape's `fill` and `stroke.color` accept a paint. Existing `Color` objects still work.
A paint may also be `{"style":"foreground" | "background" | "tint" | ...}` for an inherited or
semantic style, or `{"gradient": GradientPaint}`. The `foregroundPaint`, `backgroundPaint`
and optional `tint` modifiers set the inherited styles. `foregroundPalette` carries a
`primary`, `secondary`, and optional `tertiary` paint for the respective hierarchical levels.
`alignedBackground` uses the same
`{view, alignment}` representation as `overlay`. A `background` without alignment centers
its view. A semantic color with `hierarchical: true` first resolves against the inherited
foreground style. With the field omitted, semantic colors keep their original meaning.

A `GradientPaint` uses these fields:

| `kind` | Geometry |
| --- | --- |
| `linear` | `start`, `end`, each a two-element point |
| `radial` | `center`, optional `startCenter`, `startRadius`, `endRadius`, optional `elliptical` |
| `angular` | `center`, `startAngle`, `endAngle` in radians |
| `mesh` | `width`, `height`, row-major `points` and `colors`, `background`, and `smoothsColors` |

The first three kinds carry `stops: [{location, color}]`. A point is relative to the painted
bounds unless `absolute` is true, which uses Canvas coordinates in points. Circular radii are
in points. Elliptical radii are fractions of each axis. `options` is a bitset with repeat (2)
and mirror (4). `colorSpace` defaults to `device` and also accepts `perceptual` and `linear`.
Each mesh point has `position` and optional `controls` ordered leading, top, trailing, bottom.
An invalid mesh grid draws its background. Duplicate stop locations create a hard stop.

`canvas` carries `children` in draw order and an optional `proposal: [width,height]` from the
last draw. The host places commands at the Canvas origin and clips the isolated layer to the
Canvas bounds. `opaque` uses an opaque backing. `canvasItem` places its `child` at a local
`origin: [x,y]` relative to an `anchor: [u,v]`. An optional `size: [width,height]` proposes a
rectangle in which the host centers the child. Canvas commands and mask content are
decorative and do not contribute actions, gestures, or inspection nodes.

`visualEffect` carries `child`, `frame: [x,y,width,height]` and an ordered `effects` array.
The host sends Canvas size changes and visual-effect frame changes in the existing `layout`
message. Canvas uses the returned size for its renderer. The visual-effect closure uses the
returned origin and size with `GeometryProxy`. The child determines the view's layout size.

The `effect` modifier takes one effect object. The same objects can appear in the
`visualEffect` array.

| `kind` | Fields |
| --- | --- |
| `affine` | `matrix: [a,b,c,d,tx,ty]`, `anchor: [x,y]` in unit coordinates |
| `projection` | Row-major 3 × 3 `matrix` with translation in the last row |
| `blur` | `radius` in points and `opaque` |
| `blend` | `mode`, the lower camel case blend mode |
| `colorMultiply` | `color` |
| `alphaThreshold` | `min`, `max`, `color` |
| `brightness`, `contrast`, `grayscale`, `saturation`, `opacity`, `colorInvert` | `amount` (optional for `colorInvert`, defaults to 1) |
| `hueRotation` | `radians` |
| `luminanceToAlpha` | None |
| `group` | `opaque` |

`mask` and `invertedMask` take `{view, alignment}` and multiply the rendered content by the
mask's alpha or its complement. Canvas source-domain blend modes use the clip and path
coverage when compositing, including when the drawing paint is transparent.
Effects preserve layout size. The host resolves these
layers with the CPU rasterizer and submits the resulting RGBA frame to GPU clients.

## S. v1 additions for SwiftUI date and color pickers

The guest owns date selection, calendar navigation, formatting and color bindings. It emits standard buttons,
text, shapes and sheets for most of the interface. This section adds three wire elements.

- `wheel` draws multiple drums in one selection band. Optional `width` and `height` default to the proposed
  width and 216 pt. `columns` is an array of objects with `options` (picker options in display order), `selected`
  (zero-based index), `width` (points), and optional `align` (`leading`, `center`, or `trailing`, default `center`).
  Optional `inset` and `selectedInset` set the regular and selected text offsets for edge-aligned columns.
  The host draws the selected row and its nearest neighbours. A tap on an enabled, unselected row runs its
  action. `disabled` disables the wheel. `popover` chooses the band fill for a wheel over glass.
- A root presentation layer with `kind: "popover"` contains `content`, optional `anchor` (view id), and
  optional `dismiss` (guest action). The host positions the card beside the anchor and sends `dismiss` for a
  tap outside. The underlying view stays visible.
- A `rowMinHeight` modifier holds a number in points. A list or form uses it as the minimum height of that
  row alongside its content height and padding. Color picker rows use 58 pt.

## T. v1 additions for SwiftUI forms and containers

The guest builds `GroupBox`, `DisclosureGroup`, `LabeledContent`, `ControlGroup`, `ContentUnavailableView`,
`OutlineGroup`, `Table` (a plain list of its first column, as on every iPhone) and the columns `Form` (a
`viewThatFits` of a centred `grid` and a scrolling one) from existing kinds, and owns edit mode, swipe state and
disclosure state. This section extends `list`, its sections and rows.

- `list` `style` is one of `insetGrouped` (default; also `.automatic` and every grouped `Form`), `grouped`
  (full-width white sections with hairlines on the grouped background), `plain` and `inset` (rows on the plain
  background, a separator under each row, 22 pt between sections; a `plain` footer is drawn as one more row) and
  `sidebar` (inset grouped, with collapsible section headers).
- A section may carry `headerView` / `footerView` (any `ViewNode`, drawn in the header / footer style) in place of
  the text `header` / `footer`. `expanded` (Bool) makes it collapsible: the header is a button running `toggle`
  (guest action) with a chevron, and the guest sends no rows while it is collapsed.
- A row's `listRow` modifier holds its state:
  - `swipe`: `leading` / `trailing` actions (`{label, action, tint?, role?}`, outermost first), `open`
    (`"leading"` / `"trailing"`: that edge's actions show at rest), `offset` (the finger's movement on top, points)
    and `full` (past the full-swipe point: the outermost action stretches across the row). The host draws the
    moved row as a clipped, highlighted cell over the list background with the actions as pills beside it.
  - `gesture`: a gesture (section L) on the whole row, the swipe pan.
  - `reorder`: a gesture on a strip at the row's trailing edge, as tall as the row (edit mode's reorder handle).
  - `lift`: points a row being reordered is drawn below its place, above the other rows.
  - `background`: a `ViewNode` drawn across the whole row in place of the cell's fill (`.listRowBackground`); the
    list background shows around a smaller view, and a card clips it to its corners.
  - `insets`: `{top?, leading?, bottom?, trailing?}` content insets in points (`.listRowInsets`); a missing edge keeps
    the style's. The row is at least the minimum row height and at least its content plus the top and bottom insets;
    content inset by hand fills that height (a `Color`).
  - `separator`: `{top?, bottom?}`, each `"visible"` or `"hidden"` (missing: automatic). The line between two rows
    takes the upper row's `bottom`, else the lower row's `top`.
  - `separatorTint`: `{top?, bottom?}` colors, resolved the same way. A section's edge lines keep the default color.
- A section may carry `separator` (`{top?, bottom?}`, as above: the line above its first row and below its last; the
  first row's `top` and the last row's `bottom` take precedence), `spacing` (`"default"`, `"compact"` or points: the
  gap to a neighbouring section is the larger of the two, compact 6, default 17.7) and `prominence` (`"increased"`:
  the header in bold primary title text).
- A `listLayout` modifier on the `list` holds `rowSpacing` (points between rows; grouped styles then draw each row
  as its own card, without separators) and `minRowHeight` (`\.defaultMinListRowHeight` when it is not the default:
  the least row height; below the default, rows show their natural 15 pt vertical padding).
- The guest resolves the rest: row traits apply to every row a `ForEach`, `Group` or `Section` flattens to and the
  innermost modifier wins; `.deleteDisabled` and `.moveDisabled` drop the row's delete control, swipe-to-delete and
  reorder handle; `.sectionActions` content is sent as more rows at the end of the section.
- A gesture's optional `axis` (`"horizontal"` / `"vertical"`) locks its pan to that axis: a finger that first leaves
  the touch slop mostly along the other axis is handed to the scroller under it (the gesture sees `cancel`).

## U. v1 additions for SwiftUI accessibility

`PROTOCOL_VERSION` stays 1. Each `.accessibility*` call adds one `accessibility` modifier. The fields are partial.
The host merges them outermost-last: a later label, value, hint, identifier, trait edit or flag replaces the earlier
one; actions, custom content and rotors append. `isEnabled: false` emits no modifier.

The spoken label overwrites `UiNode.label`. The spoken value overwrites `UiNode.value` and leaves the scene node's
editable text alone, so a later keystroke still appends to the control. Visible `text` stays the drawn string.
A modifier after a layout-only wrapper (opacity, clip, shadow, gesture, transition) or a background, overlay, or
mask attaches to the inspectable content. Any other semantics are an `accessibility` object on the inspection node.
That object is omitted when label and value are the only semantics. Inspect children are sorted by `sortPriority`
descending (default 0, stable). Paint order is unchanged.

`accessibility` fields: `hint`, `identifier`, `hidden`, `suppressed`, `traits`, `sortPriority`, `heading`,
`inputLabels`, `children` (`ignore`, `contain`, `combine`), `actions` (`{name, action, category?}`),
`custom` (`{key, value?, id?, importance?}`),
`elements`, `focused`, `textContentType`, `scrollStatus`, `rotors` (`{name, entries: [{label, id?}]}`), `chart`, `ignoresInvertColors`, `responds`,
`directTouch`, `directTouchOptions`, `linked`, `pair` (`{role, id}`), `largeContent`, `largeLabel`, `activation`
(`{x, y, unit?, description?}`), `adjustable` (`{increment, decrement}`), `scroll` (`top`, `bottom`, `leading`,
`trailing`), `zoom` (`in`, `out`), `rotorEntry`, `technologies`, `drag`, `drop`, `defaultFocus`.

`ignore` and `combine`, and a node with `elements`, suppress strict descendants. `combine` without an explicit label
joins descendant labels with `", "`. A labeled pair speaks the content as `"label, content"` and suppresses the
label node. Hidden propagates to descendants. `resolve_label` skips hidden and suppressed nodes, then matches an
accessibility label or identifier, and returns the activation point when one is set (unit point or absolute offset
from the frame origin). A finger tap does not run the default accessibility action.

These fields are stored and do not change hit testing or pixels: direct touch, drag and drop points, invert colors,
large content, chart, linked group, rotor entries, and `responds`. Zoom is two actions. The guest calls the handler
with a synthetic `AccessibilityZoomGestureAction` at location `.center` and point `.zero`. Rotor `prepare` is not
called. A text-range rotor entry with no text uses `String(describing:)` of the range as its label. Text, when the entry has it, stays the label. `AccessibilityFocusState` technologies
are stored and not filtered.

## V. v1 additions for SwiftUI scenes and the app lifecycle

The guest evaluates the `App` every pass: its `@State`, `@StateObject` and `@Environment` live under `app`, scene
state under `app/body/...`, and the first scene with a window (`WindowGroup`) is the root, its views at `0` as
before. Scene modifiers set the environment of the window's views; window-only ones (sizes, commands, toolbar
label style) build and change nothing on iPhone.

- Host → guest `{"type":"scene_phase","phase":"active"|"inactive"|"background"}`: the app moved to that phase. The
  guest updates `scenePhase` (and `UIApplication.applicationState`), posts the `UIApplication` notification for
  the step (`willResignActive`, `didEnterBackground`, `willEnterForeground`, `didBecomeActive`), runs the
  `onChange` handlers that see it, and answers a tree. An unknown phase is reported with `error` and answered with
  the unchanged tree. The host sends one step at a time: `active` and `background` always pass through `inactive`.
- Host → guest `{"type":"open_url","url"}`: every `.onOpenURL` handler of the current window runs, in view order,
  with `URL(string: url)`; then the guest answers a tree. A string `URL(string:)` rejects is reported with `error`.
  The web build has no Foundation `URL`, so nothing receives it there.
- C ABI: both lines reach the guest through `simcore_runtime_set_layout_callback`, like `tick`.
- Launch: `App.main` makes the app (and its `@UIApplicationDelegateAdaptor` delegate), calls the delegate's
  `application(_:willFinishLaunchingWithOptions:)` and `application(_:didFinishLaunchingWithOptions:)` (no launch
  options) while `inactive`, evaluates the window once while still `inactive` (state, `onChange(initial: true)`), then
  becomes `active` (posting `didFinishLaunching` then `didBecomeActive`) and sends the first tree, in which
  `onChange(of: scenePhase)` sees `inactive -> active` (on the web build this happens at the first render, when the
  page pushes the environment; a phase or URL line before then connects the scene first). `UIApplication.shared.delegate` is a SwiftUI-owned delegate
  that forwards to the adaptor's instance, as on iOS.
  On `shutdown` or stdin EOF it calls `applicationWillTerminate(_:)` and posts `willTerminate`, unless the app is in
  the `background` (iOS suspends a backgrounded app without telling it).
- Host: the session keeps the phase (`active` from launch; `get_session_status` `scene_phase`, v2 `scenePhase`).
  `set_scene_phase` steps through the phases; the same phase sends nothing. `open_url` on an app that is not
  `active` first brings it forward: from `background` it sends `inactive`, then `open_url`, then `active`, as iOS
  delivers a URL to a foregrounding scene. A `launch_url` is sent as `open_url` right after the first tree. A URL
  must have a scheme (`letter (letter | digit | + - .)* :`), no surrounding whitespace and no control characters,
  else `bad_request`. Leaving `active` cancels the touches in progress (a gesture gets `cancel`, a scroll or sheet
  drag settles as if lifted; React Native's guest cancels its own JS touches, the host forgets them). Pointer, drag,
  keyboard and Pencil input on an app that is not `active` is `invalid_state`; hiding the keyboard and phase changes
  are not. Every framework keeps the phase: React Native hears each step (AppState, section H); the Compose guest is
  sent the steps without waiting for an answer (it ignores the type) and gets no input while not `active`.
- CLI: `--scene-phase active|inactive|background` and `--open-url URL` are ordered steps like `--click`;
  `--launch-url URL` launches the app to open it.
- Web: `simcore_web_set_scene_phase(0 active | 1 inactive | 2 background)` steps the same way (the Swift guest hears
  each step through the layout callback, React Native through the outbox), and `simcore_web_scene_phase()` reads it;
  the page maps a hidden tab to `background` for every framework.

## W. v1 additions for SwiftUI popovers, context menus, sharing and the pasteboard

Additive; `PROTOCOL_VERSION` stays 1. Extends the presentation layers of section G.

- **Presentation modifiers** (`presentationDetents`, `presentationDragIndicator`, `interactiveDismissDisabled`,
  `presentationBackground`, `presentationCornerRadius`, `presentationBackgroundInteraction`,
  `presentationContentInteraction`, `presentationCompactAdaptation`, `presentationSizing`, `presentationPlacement`)
  are lifted by the guest from any node of the presented content (the outermost wins, as with SwiftUI preferences)
  and never appear as modifiers. Sizing and placement only apply in regular width, so they reach no layer.
- `sheet` layer gains:

  | field | |
  |---|---|
  | `"background"?: ViewNode` | `presentationBackground`: laid out at the card's size behind the content, replacing the system fill or glass (a `ShapeStyle` arrives as a filled `rectangle`) |
  | `"cornerRadius"?: number` | `presentationCornerRadius`; absent keeps the system radius |
  | `"backgroundInteraction"?` | `{"kind":"automatic"\|"disabled"}` or `{"kind":"enabled","upThrough"?: Detent}`: while the sheet rests at or below `upThrough` (every detent when absent) the host draws no dim and no `scrim`, so the screen below stays live |
  | `"contentInteraction"?` | `"automatic"\|"resizes"\|"scrolls"`: `scrolls` lets a drag on scrollable content scroll it at any detent before the sheet resizes (`SheetInfo::scrolls_first`) |

- `.popover` is a `sheet` layer on iPhone unless its content sets `presentationCompactAdaptation` (horizontal):
  `.popover` / `.none` give a `popover` layer, `.fullScreenCover` a `cover`, `.sheet` a sheet. The guest evaluates
  it under `<path>/popover`. A `.popover` `popover` layer adds `"arrow": true`, `"attachment"?:
  {"rect":[x,y,w,h]}|{"point":[ux,uy]}` (in the anchor's space; absent = its bounds), `"arrowEdge"?: "top"|"leading"|"bottom"|"trailing"`
  (the bubble edge with the arrow; `top` puts the bubble below) and `"background"?`. The host draws a glass bubble the
  content's width and 7.83 pt taller above and below, radius 26, the arrow's tip 0.33 pt past the attachment, below
  when it fits, else above; no dim; a tap outside runs `dismiss`. Without `arrow` it is the compact `DatePicker` card.
- New layer `contextMenu`: `{"kind":"contextMenu","anchor","items":[PickerOption],"preview"?: ViewNode,"dismiss"}`.
  `items` are menu items as for `menu` (section Q). The guest opens it on a 0.5 s long press of the view
  (`.simultaneousGesture`, so a `Button` still taps) and closes it when an item runs or `dismiss` runs; an empty menu
  never opens. The host dims the screen (0.20 light / 0.46 dark; prominent tints keep their color), draws a copy of the
  anchor's laid-out nodes grown 1.15× about its centre (the original is hidden while lifted; the copy takes no taps),
  or the `preview` on a system-background platter (radius 28) centred on the anchor, and the menu card 16 pt under
  that, centred (above when there is no room). `contextMenu(forSelectionType:)` wraps each `ForEach` row below it
  whose id is of the selection type: its long press opens the menu built for `[id]`, its tap runs `primaryAction`.
- New layer `share` (`ShareLink`): `{"kind":"share","anchor","items":[String],"title"?,"subject"?,"message"?,"image"?:
  ViewNode,"icon"?: ViewNode,"url"?: bool,"dismiss","copy","activities":{name: u64},"appearance"?}`. `items` are the items' text
  (each item's first transfer representation that has one); `title`, `image` and `icon` come from the `SharePreview`
  (the image and icon as their `image` view); `url` is set when every item is a `URL`. The host draws the Simulator's
  share sheet: a floating glass card (9 pt from the sides and bottom) with a header tile and title, an app row and an
  action row. Text items get Reminders, More / Copy, Save to Files; links get the release's link activities
  (`look::ShareLook`: iOS 27.2 Reminders, Safari, More / Copy, Open in Safari, Add to Reading List; iOS 26.5
  Reminders, More / Copy, Add to Reading List). The tile shows a text glyph for text, and for links or previews a
  blank tile, or the preview's bitmap when it has one (a symbol image draws nothing, as on device). A preview
  title is primary and semibold; an item's own text secondary. Copy runs `copy` (the guest puts the items on the
  pasteboard and closes the sheet); every other cell runs its `activities` action: the guest reports
  `module.called` `{"module":"ShareSheet","method":<activity>,"args":[]}`. More opens the app list and Done returns to the same share. An optional string `subtitle` displays file details beneath the title. A guest that sends `activities` gets cells only for those (and Copy only with `copy`);
the rest close up. A tap outside and a swipe down run `dismiss`. `subject` and `message` are not
  shown, as on device (Mail and Messages use them).
- `button` `style` `"pasteButton"` (`PasteButton`): a white `Label("Paste", systemImage: "doc.on.clipboard")` on an
  accent rounded rect (radius 5, 13.33 pt side padding, 34.67 tall; gray 133 / 140 under a presented layer). iOS draws
  it enabled whatever the pasteboard holds; its action pastes the items that convert to the payload type, or does
  nothing.
- **Pasteboard.** The session pasteboard is a list of strings in the guest. The host seeds it at launch with
  `SIMCORE_PASTEBOARD` (`create_session` `"pasteboard"`, CLI `--pasteboard TEXT`); host → guest
  `{"type":"pasteboard","items":[String]}` replaces it (C ABI: the layout callback; API `device.pasteboard`;
  web `sim.setPasteboard(items)`). When the app replaces it (the share sheet's Copy) the guest sends the same line
  to the host, which emits `pasteboard.changed` `{"items"}` on the client event stream (web: `sim.takePasteboard()`).
  The native window keeps it in step with the host clipboard (read when the window gains focus, written on
  `pasteboard.changed`) unless `--pasteboard` fixed it; the web page does the same with the browser clipboard as far
  as the browser allows. Text converts through the payload type's transfer representations: `String` as is, `URL`
  when it has a scheme and no spaces, `Data` as UTF-8, a `CodableRepresentation` as JSON, a `ProxyRepresentation`
  through its proxy.

## X. v1 additions: Android system back (additive, protocol version stays 1)

- Host → guest `{"type":"back","phase":"start"|"progress"|"cancel"|"commit","progress":f,"edge":"left"|"right"|"none","x","y","time":ms}`: Android system back for Compose sessions, in screen points. A predictive back gesture is `start`, `progress`... then `commit` or `cancel`; the back key is a lone `commit` with edge `none`. Not version-gated; the guest answers each message with a tree. The web build passes it to the Kotlin/Wasm guest on the gesture callback (the `type` tells them apart).
- Host: the Compose layout adds a scene node of kind `system_back` (the app's window; not drawn, not hit). With it, a drag starting within 24 dp of the left or right screen edge is a back swipe (gesture navigation) instead of a touch on the app: `progress` is the distance swiped toward the other edge over the screen width (0...1), and the swipe commits when released at least 32 dp from where it started, else cancels. A whole `drag` sends start, 8 progress events 16 ms apart and the release; live drags send each phase as the finger moves. Moving the app out of the foreground cancels a swipe in progress.
- Input: key `back` (`input.key`, CLI `--key back`, web `sim.key("back")`). The web viewer maps Escape to `back` unless a Compose text link has focus. The `back` key fails for apps without a `system_back` node.
- Guest: back goes to the activity's `OnBackPressedDispatcher`: the most recently added enabled `OnBackPressedCallback` handles a gesture from start to end (`handleOnBackStarted` / `Progressed` / `Pressed` / `Cancelled`, `BackEventCompat` in window pixels, `swipeEdge` 0 left, 1 right, 2 none). With none enabled, the activity finishes: the guest sends `{"type":"event","name":"activity.finished","detail":{}}` and keeps its last frame.

## Y. SwiftUI refresh and user activities

- A vertical SwiftUI `scroll` or `list` can carry the modifier `{"scrollRefresh":{"action"?:u64,"refreshing":bool}}`. The action is absent when disabled. A finger drag released at least 100 points past the unresisted top edge invokes the action with the current tree version. A cancelled drag or release during a refresh only settles the scroll. When `refreshing` is true, the scroll content moves down by a 60⅓-point band containing a spinner. Guest code can also call the action from `@Environment(\.refresh)`.
- `continue_user_activity` (v2 `app.continueUserActivity` with `sessionId`) brings a SwiftUI session forward the same way as `open_url`. The host sends it to the guest between `inactive` and `active` when foregrounding. The activity type must be a nonempty string. The guest passes the message through its layout callback to every currently visible matching handler in view order.
- The native Darwin guest constructs a Foundation `NSUserActivity` from `attributes`. Recognized fields are `title`, `userInfo` (JSON object), `webpageURL`, `referrerURL`, `targetContentIdentifier`, `persistentIdentifier`, `requiredUserInfoKeys` (array of strings), `eligibleForHandoff`, `eligibleForSearch`, `eligibleForPublicIndexing`, and `needsSave` (Booleans).
- The guest reports changes to advertised activities as `{"type":"event","name":"user_activity.changed","detail":{"id","activityType","active","attributes"?}}`. The host forwards them on the v2 event stream. `id` identifies the visible modifier within the session. `attributes` is present when active. Handoff, Spotlight indexing, and continuation streams need an OS activity provider.

## Z. SwiftUI focus, hover, physical keys and Pencil

SwiftUI views register input targets with a `swiftInput` modifier in the view tree.
The modifier contains a structural `id` and boolean `hover`, `focus`, `keyboard`,
`pencil_tap` and `pencil_squeeze` flags (omitted flags default to false).
The renderer positions the target around the modified view, respecting clipping and
presentation layers. It does not add an inspection node.

The native host sends `{"type":"swift_input","sequence":1,"event":{...}}` over
the guest wire. Event kinds are:

- `hover` with screen `x`, `y` and `targets` (innermost first), each with `id`
  and local `x`, `y`. An empty array exits the previous targets.
- `focus` with `target`, a focusable ID or null to clear stand-alone view focus.
- `key` with a grapheme `key`, the typed `characters` (which may be empty),
  `modifiers` bit mask, `phase` (`down`, `repeat`, or `up`), `text_focus`
  (focused field ID or null), `targets` (keyboard marker IDs in tree order)
  and `focusable` (available stand-alone focusable IDs in tree order).
- `pencil` with `target`, `phase` (`double_tap`, `active`, `ended`, or
  `failed`), and optional `pose`. A pose contains `location` and `anchor` pairs,
  `z_distance`, and `altitude`, `azimuth` and `roll` in radians.

The guest sends any updated tree first, then responds with
`{"type":"swift_input_answer","sequence":1,"handled":true}`. This lets ignored
physical-key events fall through to text editing even if the guest also changed
state. Key press release events never edit text.

The `send_keyboard_event` RPC accepts `{"kind":"press","key":"q","phase":"down",
"characters":"q","modifiers":16}` for a SwiftUI session. `characters` defaults
to empty and `modifiers` to zero. The seven low bits represent caps lock, shift,
control, option, command, numeric pad and function, in that order. Use
`send_pointer_event` with kind `hover` for pointer motion, and coordinates outside
the viewport to leave. `send_pencil_event` accepts `session_id`, `x`, `y`, `phase`
and optional `pose`. It hit-tests the screen coordinates for that phase and
returns `{"handled":true}` when a callback ran. Pose locations are local to
the target. This RPC provides synthetic Pencil events for clients and tests.

## AA. v1 additions: SwiftUI layout, safe-area and hit-testing modifiers (additive, protocol version stays 1)

### Modifiers

| JSON | SwiftUI |
|---|---|
| `{"fixedSize": {"horizontal": bool, "vertical": bool}}` | `.fixedSize()`, `.fixedSize(horizontal:vertical:)`. A fixed axis is proposed nothing, so the view takes its ideal size there (a greedy view 10 pt). Both default to `true`. |
| `{"hidden": null}` | `.hidden()`. Laid out as usual; not drawn, hit-tested or inspected. |
| `{"zIndex": f64}` | `.zIndex(_:)`. Siblings paint and hit-test in ascending order, equal values in declaration order. The outermost `zIndex` of a view wins. |
| `{"position": {"x", "y"}}` | `.position(_:)`, `.position(x:y:)`. The view's frame fills the proposal (10 pt on an unspecified axis); the content is centered at (x, y) in it. |
| `{"aspectRatio": {"ratio"?: f64, "contentMode": "fit"\|"fill"}}` | `.aspectRatio(_:contentMode:)` (both overloads), `.scaledToFit()`, `.scaledToFill()` on any view. Proposes the largest (`fit`) or smallest (`fill`) size of that ratio for the proposal; an unspecified axis follows the other one. A missing or non-positive ratio uses the view's ideal size. A resizable `image` without a ratio keeps the image node's `contentMode` instead. |
| `{"ignoresSafeArea": {"regions": u8, "edges": u8}}` | `.ignoresSafeArea(_:edges:)`, `.edgesIgnoringSafeArea(_:)`. `regions` are `SafeAreaRegions` bits (container 1, keyboard 2), `edges` are `Edge.Set` bits (top 1, leading 2, bottom 4, trailing 8). Both default to all. |
| `{"safeAreaInset": {"edge": "top"\|"bottom"\|"leading"\|"trailing", "alignment", "spacing"?: f64, "view": ViewNode}}` | `.safeAreaInset(edge:alignment:spacing:content:)` for `VerticalEdge` and `HorizontalEdge`. `alignment` is the cross-axis alignment; a missing `spacing` is 8 (measured on iOS 26.5 and 27.2). |
| `{"safeAreaPadding": Edges}` | `.safeAreaPadding(_:)` (all overloads); lengths resolved onto each edge (the default length is 16). |
| `{"contentShape": {"view": ViewNode, "eoFill"?: bool, "interaction"?: bool}}` | `.contentShape(_:eoFill:)`, `.contentShape(_:_:eoFill:)`. `view` is the shape, laid out in the view's frame. `interaction` is false when the `ContentShapeKinds` leave out `.interaction`; such a shape changes nothing. |
| `{"allowsHitTesting": bool}` | `.allowsHitTesting(_:)`. With `false` the view and its subtree take no touches, scrolls or gestures; touches reach what lies under it. |
| `{"coordinateSpace": String}` | `.coordinateSpace(_:)`, `.coordinateSpace(name:)`. The host reports the view's frame in `geometry` under `"<view id>#space:<name>"`, once and whenever it changes. A `scroll` carries `{"coordinateSpace": "#scroll:vertical"\|"#scroll:horizontal"}` after something reads `CoordinateSpace.scrollView`. |

`.border(_:width:)` is an `overlay` of a rectangle stroked inside its bounds (`strokeBorder`); it adds no modifier.

### Safe area

The safe area is a set of nested regions, each a frame with insets: the screen (the status bar and home indicator; while the keyboard is up, its height replaces the bottom inset), navigation content (the bars), a `.safeAreaInset` view (the inset view plus spacing) and a `.safeAreaPadding` view. A view that ignores the safe area is laid out as usual. After placement, on each ignored edge whose frame lies on a region's safe boundary, it grows to that region's edge, then on through each enclosing region whose boundary it now touches, and is laid out again at the grown size, centered. The container region covers every inset except the keyboard's. The keyboard region covers the keyboard's inset only, so a view that ignores just the keyboard reaches the home-indicator inset and stops. Scrolled content has no safe area of its own. A scroller that ignores a container edge gets no content inset there.

`.safeAreaInset` and `.safeAreaPadding` on a `scroll` or `list` (with no layout modifier in between) keep its frame and add to its content insets (`scroll` also on the leading and trailing edges). The inset view sits on the scroller's safe edge, drawn above the content. On any other view, `.safeAreaPadding` pads it, and `.safeAreaInset` lays the view out in what remains and puts the inset view on that edge of the whole frame.

### Hit testing

- A touch goes to the topmost node under it that takes touches by its own bounds (a control) or is visible SwiftUI content (`color` with alpha above 0, `rectangle`, `shape`, `text`, `image`, `canvas`) or a content shape. Content hands the touch to its nearest ancestor that takes it (a `button` around a label) and hides whatever lies under it, so an opaque overlay blocks a button underneath.
- A gesture view (section L) is hit only through its content or a content shape, never by its own frame: a gap between a stack's children does not start its gesture. Built-in guest controls that attach gestures add a rectangular content shape.
- A content shape is the hit region of its subtree: nothing in it is hit outside the shape. Rounded rectangles, circles, capsules and ellipses are exact; paths are flattened and tested with nonzero or even-odd winding.

### Guest coordinate spaces

`GeometryProxy.frame(in:)` and gesture locations in `.named(name)` are relative to the nearest enclosing view (or the view itself) that declares `name`, else to the screen. `bounds(of:)` returns that view's frame in local coordinates, or `nil`. `CoordinateSpace.scrollView` and `NamedCoordinateSpace.scrollView(axis:)` are the nearest enclosing `ScrollView` (of that axis). Names are compared as strings (`String(describing:)` for non-strings).
