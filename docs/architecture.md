[OneSim](../README.md) / [Documentation](README.md)

# Architecture

OneSim separates app execution from rendering. Each native session runs app code in a guest process. The Rust host receives the guest’s view tree, lays it out, and sends input back to the guest.

## A SwiftUI session

```text
client (DemoKit, CI, agent)
   │  A: JSON-lines API (`onesim serve`)            docs/protocol.md §A
   ▼
onesim-host ── sessions, build, process supervision
   │  uses onesim-render: layout (SwiftUI semantics) → Scene → render, hit test, inspect
   │  B: JSON-lines guest wire over child stdin/stdout  §B
   ▼
app process (one per session)
   Swift app code  ──import SwiftUI──▶  frameworks/swiftui (our "SwiftUI" module)
                                          │ C: C ABI  §C
                                          ▼
                                       libonesim_runtime.a (Rust)
```

The Swift compiler resolves `import SwiftUI` to [OneSim’s SwiftUI module](compatibility/swiftui/guest.md). The module evaluates views with Swift’s own generics, closures, and property wrappers. It submits a normalized view tree to the host through the Rust guest runtime. The host lays out the tree, renders it with the selected backend, and routes actions back to Swift closures. See the [protocol reference](protocol.md) for the messages at each boundary.

## Framework guests

| Concern | Where | Why |
|---|---|---|
| Language semantics (generics, closures, property wrappers) | Swift module | Swift compiler already does this; Rust never interprets Swift. |
| State registry, view identity, action table | Swift module | State is tied to Swift values/closures. |
| Normalized view tree | Swift → JSON | Framework-specific but language-neutral. |
| Layout | `onesim-render::layout` | SwiftUI proposes sizes, React Native uses Yoga flexbox semantics via taffy, and Compose measures and places content under constraints. All three emit the same scene type. |
| Compose execution | [Compose guest](../frameworks/compose/README.md) (JVM) | The AndroidX Compose runtime composes the app. OneSim’s `ui`, `foundation`, and `material3` libraries reduce it to layout nodes and modifier chains. |
| React Native execution | [React Native guest](../frameworks/react-native/README.md) (Node.js) | The guest loads the Metro bundle unchanged and implements `nativeFabricUIManager` and TurboModules while Fabric reconciles the UI. |
| Per-session frame sequence (tree → Scene → animation and live pass, environment changes, the session clock and ticks, input and the scene phase, the messages the guest must hear and the replies they wait for) | [`onesim-frame`](../crates/onesim-frame) | The native host and the browser are both Drivers of one sans-IO Frame Loop, so they lay out, animate and talk to the guest the same way. Each Driver does its own waiting: the host blocks on its child process, the browser feeds a linked Swift guest's reply straight back ([ADR 0001](adr/0001-sans-io-frame-loop.md)). |
| Scene, rasterization, hit testing, and inspection | `onesim-render` | The renderer handles all three frameworks. It draws nodes in paint order so Liquid Glass can sample the pixels already drawn behind it. |
| Display-list building | `onesim_render::Builder` | Resolves paint order, clips, transforms, and device coordinates. CPU-rasterized sprites carry shaped text and symbols to the GPU. Resource IDs allow reuse across frames. |
| GPU execution | `onesim_render_gpu::Executor` | Vello handles vector and image drawing. wgpu compute passes composite Liquid Glass, its halo and scroll edges against the accumulated frame. |
| Presentation and recovery | `onesim-cli`, `onesim-web-gpu`, `web/renderer.js` | Own the swap chain or canvas, resize, scheduling and fallback. The host retains the session and scene when a presenter changes. |
| Sessions and the external API | `onesim-host` and `onesim-cli` | Each session has its own process. If a guest exits unexpectedly, the host marks that session `crashed`. |

## Design choices

- The CPU renderer uses tiny-skia and cosmic-text to produce deterministic screenshots for CI. Native windows and browser previews prefer GPU rendering when available. [Renderer behavior](rendering.md)
- Native guests communicate over JSON lines. The [browser build](web.md) links the SwiftUI app, guest runtime, and CPU renderer together and calls guest functions in-process. A second WebAssembly module runs the shared display list on WebGPU.
- The SwiftUI guest re-evaluates the root view after each state change.

## Repository layout

| Directory | Responsibility |
| --- | --- |
| [`onesim-cli`](../crates/onesim-cli) | The `onesim` command, including `run`, `expo`, `window`, and `serve`. |
| [`onesim-frame`](../crates/onesim-frame) | The Frame Loop: one session's tree, environment, clock, scene phase, interaction and animation state, shared by the host and the browser. Input operations (pointer, drag batches, keys, Pencil, scene phase) run here, one report each. |
| [`onesim-host`](../crates/onesim-host) | Sessions, guest builds, and process supervision. |
| [`onesim-render`](../crates/onesim-render) | Layout, rasterization, hit testing, and inspection. |
| [`onesim-render-gpu`](../crates/onesim-render-gpu) | wgpu and Vello executor, GPU captures, and native presentation. |
| [`onesim-protocol`](../crates/onesim-protocol) | Shared wire and API types. |
| [`onesim-runtime`](../crates/onesim-runtime) | Rust guest static library and C ABI. |
| [`onesim-web`](../crates/onesim-web) | In-process runtime and renderer for WebAssembly. |
| [`onesim-web-gpu`](../crates/onesim-web-gpu) | WebGPU canvas presenter. |
| [`frameworks`](../frameworks) | SwiftUI, React Native, and Compose guest implementations. |

## Fonts and symbols

On macOS, the renderer uses system SF Pro and SF Symbols. On other hosts, or when you set `SIMCORE_FALLBACK=1`, it uses bundled Inter and maps SF Symbol names to Phosphor Icons. The stdio API’s `get_capabilities` method reports the active `fonts` and `symbols` modes.

Inter and Roboto are licensed under the SIL Open Font License 1.1. Phosphor Icons are MIT-licensed. [Inter license](../assets/fonts/OFL.txt) · [Roboto license](../assets/fonts/Roboto-OFL.txt) · [Phosphor license](../assets/symbols/phosphor/LICENSE)
