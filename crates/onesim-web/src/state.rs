use onesim_frame::{pump, Diagnostic, Dirty, EnvChange, Environment, FrameLoop, Framework, Input, LoopCell, Refused, Replies};
use onesim_protocol::{Appearance, GuestMessage, HostMessage, ScenePhase, ViewNode, Viewport};
#[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
use onesim_protocol::TouchPhase;
use onesim_render::display::DisplayList;
use onesim_render::rn_input::effect_messages;
use onesim_render::{device, render_reusing, Builder, Effect, Fonts, Scene, DEFAULT_DEVICE};
use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi::{c_char, c_void, CString};

pub type ActionCb = Option<unsafe extern "C" fn(*mut c_void, u64)>;
pub type TextCb = Option<unsafe extern "C" fn(*mut c_void, u64, *const c_char)>;
pub type EnvCb = Option<unsafe extern "C" fn(*mut c_void, *const c_char, f64, f64)>;
pub type GestureCb = Option<
    unsafe extern "C" fn(
        *mut c_void,
        i32,
        f64,
        *const f64,
        usize,
        *const *const c_char,
        *const f64,
        usize,
    ),
>;
pub type LayoutCb = Option<unsafe extern "C" fn(*mut c_void, *const c_char)>;
pub type WakeCb = Option<unsafe extern "C" fn(*mut c_void)>;

pub(crate) struct State {
    pub(crate) ctx: usize,
    pub(crate) on_action: ActionCb,
    pub(crate) on_env: EnvCb,
    pub(crate) on_text: TextCb,
    pub(crate) on_gesture: GestureCb,
    /// Section M/N/O layout & tick callback (`layout` / `tick` / `environment` / `scene_phase`).
    pub(crate) on_layout: LayoutCb,
    /// Guards against infinite re-entry when a layout callback submits a new tree.
    pub(crate) in_layout: bool,
    #[cfg(all(target_family = "wasm", feature = "js-guest"))]
    sent_text_layouts: Vec<onesim_protocol::ComposeTextLayout>,
    /// Tree, environment, interaction, animation and the scene caches (`onesim-frame`).
    pub(crate) frame: FrameLoop,
    pub(crate) fonts: Option<Fonts>,
    /// Items the app last put on the pasteboard (section W), until JS takes them (`simcore_web_take_pasteboard`).
    pub(crate) pasteboard_out: Option<Vec<String>>,
    /// SwiftUI scene phase (`simcore_web_set_scene_phase`).
    pub(crate) scene_phase: ScenePhase,
    /// When true (during coalesced drag samples), guest submits keep the newest tree in `deferred_tree` without laying
    /// it out until the frame's final move or render.
    pub(crate) defer_scene: bool,
    pub(crate) deferred_tree: Option<GuestMessage>,
    /// Layout notes and missing symbols, until JS takes them (`simcore_web_take_diagnostics`).
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) initialized: bool,
    pub(crate) tree_json: String,
    pub(crate) fb: Vec<u8>,
    pub(crate) fb_size: (u32, u32),
    pub(crate) frame_version: u32,
    pub(crate) frame_dirty: bool,
    /// 0: rasterize into `fb` (CPU); 1: lower the scene to an encoded display list in `dl`.
    pub(crate) output: i32,
    /// Persistent so successive display lists only carry new resources; reset whenever the consumer changes.
    pub(crate) builder: Builder,
    pub(crate) dl: Vec<u8>,
    /// The latest display list until JS reads it (`simcore_web_dl_ptr`): a newer frame drawn first carries its
    /// resource changes on, since the builder sends each resource once.
    pub(crate) unread: Option<DisplayList>,
    /// Scratch buffer shared with JS (inputs: label/key text; outputs: inspect JSON, find result).
    pub(crate) buf: Vec<u8>,
    /// React Native mode (`simcore_web_rn_init`): no Swift callbacks; the page relays messages to the guest Worker.
    pub(crate) rn: Option<Rn>,
}

impl State {
    pub(crate) fn fonts(&mut self) -> &mut Fonts {
        self.fonts.get_or_insert_with(|| Fonts::with_fallback(true)) // browsers: bundled Inter only
    }

    /// The presented scene.
    pub(crate) fn scene(&self) -> Option<&Scene> {
        self.frame.view().scene.map(|s| &**s)
    }

    pub(crate) fn env(&self) -> Environment {
        *self.frame.view().env
    }
}

/// React Native mode: the host messages (docs/protocol.md section H) waiting for the page to post them to the guest
/// (`simcore_web_rn_outbox`).
#[derive(Default)]
pub(crate) struct Rn {
    pub(crate) outbox: Vec<HostMessage>,
}

/// The framework a page without React Native runs: the Kotlin/Wasm Compose guest in a JS-guest build, else Swift.
pub(crate) fn page_framework() -> Framework {
    if cfg!(feature = "js-guest") { Framework::Compose } else { Framework::SwiftUi }
}

pub(crate) fn default_env() -> Environment {
    Environment {
        viewport: Viewport { width: 402.0, height: 874.0 },
        scale: 3.0,
        ..Environment::for_device(*device(DEFAULT_DEVICE).unwrap())
    }
}

thread_local! {
    // ponytail: thread-local state; protocol says single-threaded.
    pub(crate) static STATE: RefCell<State> = RefCell::new(State {
        ctx: 0, on_action: None, on_env: None, on_text: None, on_gesture: None, on_layout: None, in_layout: false,
        frame: FrameLoop::new(page_framework(), default_env()), fonts: None, pasteboard_out: None, scene_phase: ScenePhase::Active,
        defer_scene: false, deferred_tree: None, diagnostics: Vec::new(), initialized: false, tree_json: String::new(), fb: Vec::new(), fb_size: (0, 0), frame_version: 0, frame_dirty: false,
        #[cfg(all(target_family = "wasm", feature = "js-guest"))]
        sent_text_layouts: Vec::new(),
        output: 0, builder: Builder::new(), dl: Vec::new(), unread: None, buf: Vec::new(), rn: None,
    });
    pub(crate) static LAST_ERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

#[cfg(all(target_family = "wasm", not(feature = "js-guest")))]
extern "C" {
    /// The Swift program's entry (top-level code or `@main`; clang/Swift name `main(argc, argv)` this on Wasm): registers the app, no event loop.
    pub(crate) fn __main_argc_argv(argc: i32, argv: *const *const c_char) -> i32;
}

#[cfg(all(target_family = "wasm", feature = "js-guest"))]
#[link(wasm_import_module = "onesim_guest")]
extern "C" {
    pub(crate) fn on_init(dark: i32, width: f64, height: f64, safe_top: f64, safe_bottom: f64, scale: f64) -> i32;
    pub(crate) fn on_env(dark: i32, width: f64, height: f64, safe_top: f64, safe_bottom: f64) -> i32;
    pub(crate) fn on_action(id: f64);
    pub(crate) fn on_text(field: f64, ptr: *const u8, len: usize);
    fn on_text_click(id: f64, offset: u32);
    fn on_text_layouts(ptr: *const u8, len: usize);
    fn on_selection_output(kind: u32, ptr: *const u8, len: usize);
    /// One `gesture` message (protocol section L) as JSON.
    pub(crate) fn on_gesture(ptr: *const u8, len: usize);
}

pub(crate) fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

pub(crate) fn set_err(msg: impl Into<String>) {
    let s = msg.into().replace('\0', " ");
    LAST_ERROR.with(|e| *e.borrow_mut() = CString::new(s).ok());
}

/// The page's Frame Loop, borrowed only for the length of each call (guest callbacks re-enter it).
pub(crate) struct Page;

impl LoopCell for Page {
    fn with_loop<R>(&self, f: impl FnOnce(&mut FrameLoop, &mut Fonts) -> R) -> R {
        with(|s| {
            let fonts = s.fonts.get_or_insert_with(|| Fonts::with_fallback(true));
            f(&mut s.frame, fonts)
        })
    }
}

/// Feed `input` to the Frame Loop and deliver what it sends. Every guest here counts as answering inline: a Swift guest
/// re-submits inside the callback, and the Worker and Kotlin guests are not waited for (their replies arrive as later
/// trees).
pub(crate) fn feed(input: Input) -> Result<(), Refused> {
    let step = pump(&Page, Replies::Inline, input, deliver)?;
    with(|s| {
        s.diagnostics.extend(step.diagnostics);
        if step.scene_changed {
            after_layout(s);
        }
    });
    Ok(())
}

/// Apply an environment change; the guest hears about what it lays out for. 0 ok, 1 refused.
pub(crate) fn set_env(change: EnvChange) -> i32 {
    match feed(Input::Env { change }) {
        Ok(()) => {
            send_layout();
            0
        }
        Err(e) => {
            set_err(e.to_string());
            1
        }
    }
}

/// One message for the guest, through whichever channel it listens on.
fn deliver(m: &HostMessage) {
    if with(|s| s.rn.as_mut().map(|rn| rn.outbox.push(m.clone())).is_some()) {
        return;
    }
    match m {
        HostMessage::Environment { .. } => drop(deliver_environment()),
        other => {
            let (cb, ctx) = with(|s| (s.on_layout, s.ctx));
            if let (Some(cb), Ok(line)) = (cb, CString::new(serde_json::to_string(other).unwrap_or_default())) {
                unsafe { cb(ctx as *mut c_void, line.as_ptr()) };
            }
        }
    }
}

/// The environment, as the Swift guest (an `environment` line plus `on_env`) or the Kotlin guest (`on_env`) takes it.
/// Returns the guest's answer (0 when there is no guest yet).
pub(crate) fn deliver_environment() -> i32 {
    let env = with(|s| s.env());
    let dark = env.appearance == Appearance::Dark;
    #[cfg(all(target_family = "wasm", feature = "js-guest"))]
    {
        if !with(|s| s.initialized) {
            return 0;
        }
        unsafe { on_env(dark as i32, env.viewport.width, env.viewport.height, env.device.safe_top, env.device.safe_bottom) }
    }
    #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
    {
        let (ctx, cb, layout) = with(|s| (s.ctx, s.on_env, s.on_layout));
        let Some(cb) = cb else { return 0 };
        let a = CString::new(if dark { "dark" } else { "light" }).unwrap_or_default();
        if let Some(layout) = layout {
            let line = serde_json::json!({"type": "environment", "dynamicTypeSize": env.dynamic_type.name(), "displayScale": env.scale});
            let line = CString::new(line.to_string()).unwrap_or_default();
            unsafe { layout(ctx as *mut c_void, line.as_ptr()) };
        }
        unsafe { cb(ctx as *mut c_void, a.as_ptr(), env.viewport.width, env.viewport.height) };
        0
    }
}

/// After a new layout: React Native hears the frames that changed, and the frame redraws.
fn after_layout(s: &mut State) {
    if let Some(rn) = s.rn.as_mut() {
        rn.outbox.extend(s.frame.rn_layout());
    }
    invalidate_frame(s);
}

/// Lay out again after an interaction change.
pub(crate) fn update_scene(s: &mut State) {
    s.frame.invalidate(Dirty::Layout);
    refresh(s);
    after_layout(s);
}

/// Present the next animation frame (no layout).
pub(crate) fn update_animation_frame(s: &mut State) {
    s.frame.invalidate(Dirty::Present);
    refresh(s);
    invalidate_frame(s);
}

/// Move spinners and animated images on to the clock (no layout). True if redrawn.
pub(crate) fn update_live_frame(s: &mut State) -> bool {
    let moved = refresh(s);
    if moved {
        invalidate_frame(s);
    }
    moved
}

fn refresh(s: &mut State) -> bool {
    let fonts = s.fonts.get_or_insert_with(|| Fonts::with_fallback(true));
    let moved = s.frame.refresh(fonts);
    let found = s.frame.take_diagnostics();
    s.diagnostics.extend(found);
    moved
}

pub(crate) fn invalidate_frame(s: &mut State) {
    s.frame_version = s.frame_version.wrapping_add(1);
    s.frame_dirty = true;
}

/// Lay out a tree that arrived during coalesced drag samples. Returns whether there was one.
pub(crate) fn flush_deferred() -> bool {
    let Some(message) = with(|s| s.deferred_tree.take()) else { return false };
    if let Err(e) = feed(Input::Guest { message }) {
        set_err(e.to_string());
    }
    true
}

pub(crate) fn render_frame() {
    if flush_deferred() {
        send_layout();
    }
    with(|s| {
        if s.frame.view().dirty != Dirty::Clean {
            refresh(s);
            invalidate_frame(s);
        }
        if !s.frame_dirty {
            return;
        }
        let Some(scene) = s.frame.view().scene.cloned() else { return };
        s.frame_dirty = false;
        let scale = s.env().scale;
        let fonts = s.fonts.get_or_insert_with(|| Fonts::with_fallback(true));
        if s.output == 1 {
            let mut list = s.builder.build(&scene, fonts, scale);
            if let Some(old) = s.unread.take() {
                // The executor frees `dropped`, then adds `added`: keep what the old list added unless this one drops it.
                let added_ids: HashSet<u64> = old.added.iter().map(|r| r.id).collect();
                let dropped_ids: HashSet<u64> = list.dropped.iter().copied().collect();
                let mut added: Vec<_> = old.added.into_iter().filter(|r| !dropped_ids.contains(&r.id)).collect();
                list.dropped.retain(|id| !added_ids.contains(id));
                list.dropped.extend(old.dropped);
                added.append(&mut list.added);
                list.added = added;
            }
            s.fb_size = (list.width, list.height);
            list.encode_into(&mut s.dl);
            s.unread = Some(list);
        } else {
            let pm = render_reusing(&scene, fonts, scale, std::mem::take(&mut s.fb));
            s.fb_size = (pm.width(), pm.height());
            s.fb = pm.take(); // opaque full-screen scene: premultiplied == straight RGBA
        }
    });
}

pub(crate) fn with_frame<T>(f: impl FnOnce(&mut State) -> T) -> T {
    render_frame();
    with(f)
}

/// The newest tree version the page has seen (laid out or deferred).
fn known_version(s: &State) -> Option<u64> {
    let deferred = match &s.deferred_tree {
        Some(GuestMessage::Tree { version, .. }) => Some(*version),
        _ => None,
    };
    deferred.or(s.frame.view().tree.map(|t| t.version))
}

pub(crate) fn submit(json: &[u8], version: u64) -> Result<(), String> {
    let text = std::str::from_utf8(json).map_err(|e| format!("tree is not UTF-8: {e}"))?;
    let root: ViewNode = serde_json::from_str(text).map_err(|e| format!("tree is not valid ViewNode JSON: {e}"))?;
    let message = GuestMessage::Tree { version, root: Box::new(root) };
    let deferred = with(|s| {
        s.tree_json.clear();
        if let Some(have) = known_version(s).filter(|&have| version <= have) {
            return Err(Refused::StaleTree { got: version, have }.to_string());
        }
        if s.defer_scene {
            s.deferred_tree = Some(message.clone());
            return Ok(true);
        }
        Ok(false)
    })?;
    if !deferred {
        feed(Input::Guest { message }).map_err(|e| e.to_string())?;
        send_layout();
    }
    Ok(())
}

fn sync_text_layouts() {
    #[cfg(all(target_family = "wasm", feature = "js-guest"))]
    {
        if with(|s| s.in_layout) {
            return;
        }
        let mut negotiating = false;
        for round in 0..64 {
            let message = with(|s| {
                let version = s.frame.view().tree?.version;
                let scene = s.scene()?;
                let pending = scene.pending_compose_auto_size();
                if round >= 4 && !pending && !negotiating { return None; }
                negotiating = pending;
                let layouts = scene.compose_text_layouts();
                if layouts == s.sent_text_layouts {
                    return None;
                }
                let changed = layouts.iter().filter(|layout| !s.sent_text_layouts.contains(layout)).cloned().collect::<Vec<_>>();
                s.sent_text_layouts = layouts;
                if changed.is_empty() {
                    return None;
                }
                let message = serde_json::to_vec(&HostMessage::TextLayout { version, layouts: changed }).ok()?;
                s.in_layout = true;
                Some(message)
            });
            let Some(message) = message else { break };
            unsafe { on_text_layouts(message.as_ptr(), message.len()); }
            with(|s| s.in_layout = false);
        }
    }
}

/// Supply size-dependent drawing and effect closures after guest and host layout changes.
pub(crate) fn send_layout() {
    sync_text_layouts();
    let pending = with(|s| {
        if s.in_layout {
            return None;
        }
        let cb = s.on_layout?;
        let frames = s.scene()?.pending_shape_frames();
        if frames.is_empty() {
            return None;
        }
        s.in_layout = true;
        Some((cb, s.ctx, frames))
    });
    if let Some((cb, ctx, frames)) = pending {
        let line = CString::new(serde_json::json!({"type": "layout", "frames": frames}).to_string()).unwrap_or_default();
        unsafe { cb(ctx as *mut c_void, line.as_ptr()) };
        with(|s| s.in_layout = false);
    }
}

/// Replace the guest's pasteboard (`{"type":"pasteboard","items"}` through the layout callback); the guest
/// re-submits its tree when that changes what it shows. 0 ok, 1 no SwiftUI guest.
pub(crate) fn send_pasteboard(items: &[String]) -> i32 {
    let Some((cb, ctx)) = with(|s| s.on_layout.map(|cb| (cb, s.ctx))) else { return 1 };
    let line = CString::new(serde_json::json!({"type": "pasteboard", "items": items}).to_string()).unwrap_or_default();
    unsafe { cb(ctx as *mut c_void, line.as_ptr()) };
    0
}

/// Apply an interaction effect: guest callbacks for actions/text, a redraw otherwise.
/// Returns 1 if anything happened.
pub(crate) fn dispatch(e: Effect) -> i32 {
    #[cfg(all(target_family = "wasm", feature = "js-guest"))]
    if let Some(output) = with(|s| s.frame.parts().inter.take_selection_output()) {
        let (kind, text) = match output {
            onesim_render::SelectionOutput::Copy(text) => (0, text),
            onesim_render::SelectionOutput::ReadAloud(text) => (1, text),
        };
        unsafe { on_selection_output(kind, text.as_ptr(), text.len()); }
    }
    #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
    let (ctx, on_action, on_text) = with(|s| (s.ctx, s.on_action, s.on_text));
    if !matches!(e, Effect::None | Effect::Redraw) && with(|s| s.rn.is_some()) {
        return with(|s| {
            if let Some(rn) = s.rn.as_mut() {
                rn.outbox.extend(effect_messages(e));
            }
            update_scene(s); // focus/press state may have changed; the guest's answer arrives as a new tree
            1
        });
    }
    // Focus, shift or press state may change with the effect: lay out again unless the guest answers with a tree.
    let stale = || with(|s| s.frame.invalidate(Dirty::Layout));
    match e {
        Effect::None => return 0,
        Effect::Redraw => with(update_scene),
        Effect::Action { id, .. } => {
            stale();
            #[cfg(all(target_family = "wasm", feature = "js-guest"))]
            unsafe {
                on_action(id as f64);
            }
            #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
            if let Some(cb) = on_action {
                unsafe { cb(ctx as *mut c_void, id) };
            }
        }
        Effect::TextInput { field, text, .. } => {
            stale();
            #[cfg(all(target_family = "wasm", feature = "js-guest"))]
            unsafe {
                on_text(field as f64, text.as_ptr(), text.len());
            }
            #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
            if let (Some(cb), Ok(t)) = (on_text, CString::new(text.replace('\0', ""))) {
                unsafe { cb(ctx as *mut c_void, field, t.as_ptr()) };
            }
        }
        Effect::TextClick { id, offset, .. } => {
            stale();
            #[cfg(all(target_family = "wasm", feature = "js-guest"))]
            unsafe {
                on_text_click(id as f64, offset);
            }
            #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
            let _ = (id, offset);
        }
        Effect::Gesture(touches) => {
            stale();
            #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
            if let Some(cb) = with(|s| s.on_gesture) {
                for t in touches {
                    let phase = match t.phase {
                        TouchPhase::Start => 0,
                        TouchPhase::Move => 1,
                        TouchPhase::End => 2,
                        TouchPhase::Cancel => 3,
                    };
                    let pts: Vec<f64> = t.points.iter().flatten().copied().collect();
                    let keys: Vec<CString> = t.targets.iter().map(|g| CString::new(g.key.replace('\0', "")).unwrap_or_default()).collect();
                    let ptrs: Vec<*const c_char> = keys.iter().map(|k| k.as_ptr()).collect();
                    let frames: Vec<f64> = t.targets.iter().flat_map(|g| g.frame).collect();
                    unsafe { cb(ctx as *mut c_void, phase, t.time, pts.as_ptr(), t.points.len(), ptrs.as_ptr(), frames.as_ptr(), keys.len()) };
                }
            }
            #[cfg(all(target_family = "wasm", feature = "js-guest"))]
            for t in touches {
                if let Ok(json) = serde_json::to_string(&HostMessage::Gesture(t)) {
                    unsafe { on_gesture(json.as_ptr(), json.len()) };
                }
            }
        }
        // Android system back (section X): the Kotlin/Wasm guest takes it on the gesture channel (its `type` tells).
        Effect::Back(events) => {
            stale();
            #[cfg(all(target_family = "wasm", feature = "js-guest"))]
            for e in events {
                if let Ok(json) = serde_json::to_string(&HostMessage::Back(e)) {
                    unsafe { on_gesture(json.as_ptr(), json.len()) };
                }
            }
            #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
            drop(events);
        }
    }
    // The callback re-submits only if the guest state changed; focus/shift may have.
    if !with(|s| s.defer_scene) {
        with(|s| {
            if s.frame.view().dirty != Dirty::Clean {
                update_scene(s);
            }
        });
        send_layout();
    }
    1
}

/// Synchronize the SwiftUI guest's clock with `clock_ms` before an input starts new timers.
pub(crate) fn sync_guest_clock() {
    let sync = with(|s| {
        let clock = s.frame.parts().clock;
        if s.rn.is_none() && (clock.clock_ms - clock.guest_clock_ms).abs() > 1e-6 {
            clock.guest_clock_ms = clock.clock_ms;
            let time = clock.clock_ms;
            s.on_layout.map(|cb| (s.ctx, cb, time))
        } else {
            None
        }
    });
    if let Some((ctx, cb, time)) = sync {
        if let Ok(msg) = CString::new(format!(r#"{{"type":"tick","time":{time}}}"#)) {
            unsafe { cb(ctx as *mut c_void, msg.as_ptr()) };
        }
    }
}

pub(crate) fn ensure_tree_json(s: &mut State) {
    if s.tree_json.is_empty() {
        if let Some(tree) = s.frame.view().tree {
            s.tree_json = serde_json::to_string(&*tree.root).unwrap_or_default();
        }
    }
}
