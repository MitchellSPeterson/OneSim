use onesim_frame::{pump, Diagnostic, Dirty, EnvChange, Environment, FrameLoop, Framework, Input, LoopCell, OpReport, Refused, Replies};
use onesim_protocol::{Appearance, GuestMessage, HostMessage, ViewNode, Viewport};
#[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
use onesim_protocol::TouchPhase;
use onesim_render::display::DisplayList;
use onesim_render::{device, render_reusing, Builder, Fonts, Scene, DEFAULT_DEVICE};
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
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
    /// The Swift guest's line callback: every host message without a callback of its own (`tick`, `environment`,
    /// `scene_phase`, `swift_input`, and the settle rounds' `layout`, `geometry` and `scroll_position`; sections M, N,
    /// O, V, Z, AA) and `pasteboard`.
    pub(crate) on_layout: LayoutCb,
    /// A `feed` is delivering: a guest answering inside a callback feeds its reply back in, and what that releases
    /// waits in `queued` for the outermost `feed`, so no guest callback runs inside another.
    pumping: bool,
    queued: VecDeque<HostMessage>,
    /// Tree, environment, interaction, animation and the scene caches (`onesim-frame`).
    pub(crate) frame: FrameLoop,
    pub(crate) fonts: Option<Fonts>,
    /// Items the app last put on the pasteboard (section W), until JS takes them (`simcore_web_take_pasteboard`).
    pub(crate) pasteboard_out: Option<Vec<String>>,
    /// The reports of the input operations that finished, in order (a Guest answering inside a callback finishes an
    /// operation in a nested `feed`). Each input export takes the last one.
    pub(crate) reports: Vec<OpReport>,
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
        ctx: 0, on_action: None, on_env: None, on_text: None, on_gesture: None, on_layout: None, pumping: false, queued: VecDeque::new(),
        frame: FrameLoop::new(page_framework(), default_env()), fonts: None, pasteboard_out: None, reports: Vec::new(), diagnostics: Vec::new(), initialized: false, tree_json: String::new(), fb: Vec::new(), fb_size: (0, 0), frame_version: 0, frame_dirty: false,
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
    /// One `text_layout` message (Compose text-layout negotiation) as JSON.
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

/// Feed `input` to the Frame Loop and deliver what it sends, settle rounds included. Every guest here counts as
/// answering inline: the Swift and Kotlin guests re-submit (and answer a tick with their `schedule`, a settle round
/// with their tree) inside the callback, and the Worker guest is not waited for (its replies arrive as later trees, and
/// React Native's settling waits for nothing). A reply fed in from inside a callback is handled at once, and what it
/// releases goes out after that callback returns, still within this call. Returns whether the presented Scene changed.
pub(crate) fn feed(input: Input) -> Result<bool, Refused> {
    if with(|s| s.pumping) {
        let step = Page.with_loop(|fl, fonts| fl.handle(input, fonts))?;
        let changed = step.scene_changed;
        with(|s| {
            s.queued.extend(step.send.iter().cloned());
            absorb(s, step);
        });
        return Ok(changed);
    }
    with(|s| s.pumping = true);
    let pumped = pump(&Page, Replies::Inline, input, |m| {
        deliver(m);
        while let Some(next) = with(|s| s.queued.pop_front()) {
            deliver(&next);
        }
    });
    with(|s| s.pumping = false);
    let step = pumped?;
    let changed = step.scene_changed;
    with(|s| absorb(s, step));
    Ok(changed)
}

/// Keep what a step reports for the page, and redraw when the Scene changed.
fn absorb(s: &mut State, step: onesim_frame::Step) {
    s.diagnostics.extend(step.diagnostics);
    s.reports.extend(step.done);
    if step.scene_changed {
        invalidate_frame(s);
    }
}

/// Apply an environment change; the guest hears about what it lays out for. 0 ok, 1 refused.
pub(crate) fn set_env(change: EnvChange) -> i32 {
    match feed(Input::Env { change }) {
        Ok(_) => 0,
        Err(e) => {
            set_err(e.to_string());
            1
        }
    }
}

/// One message for the guest, through whichever channel it listens on: React Native's outbox; the Swift guest's action,
/// text and gesture callbacks and its layout line; the Kotlin guest's imports.
fn deliver(m: &HostMessage) {
    if with(|s| s.rn.as_mut().map(|rn| rn.outbox.push(m.clone())).is_some()) {
        return;
    }
    #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
    let (ctx, on_action, on_text, on_layout) = with(|s| (s.ctx as *mut c_void, s.on_action, s.on_text, s.on_layout));
    match m {
        HostMessage::Environment { .. } => drop(deliver_environment()),
        HostMessage::Gesture(t) => deliver_touches(std::slice::from_ref(t)),
        #[cfg(all(target_family = "wasm", feature = "js-guest"))]
        HostMessage::Action { id, .. } => unsafe { on_action(*id as f64) },
        #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
        HostMessage::Action { id, .. } => {
            if let Some(cb) = on_action {
                unsafe { cb(ctx, *id) };
            }
        }
        #[cfg(all(target_family = "wasm", feature = "js-guest"))]
        HostMessage::TextInput { field, text, .. } => unsafe { on_text(*field as f64, text.as_ptr(), text.len()) },
        #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
        HostMessage::TextInput { field, text, .. } => {
            if let (Some(cb), Ok(t)) = (on_text, CString::new(text.replace('\0', ""))) {
                unsafe { cb(ctx, *field, t.as_ptr()) };
            }
        }
        #[cfg(all(target_family = "wasm", feature = "js-guest"))]
        m @ HostMessage::TextLayout { .. } => {
            if let Ok(json) = serde_json::to_vec(m) {
                unsafe { on_text_layouts(json.as_ptr(), json.len()) };
            }
        }
        // Text links (Compose `LinkAnnotation`) are the Kotlin guest's alone. Android system back (section X) and the
        // scene phase share its gesture channel (the `type` tells; it ignores the scene phase, as on the JVM).
        #[cfg(all(target_family = "wasm", feature = "js-guest"))]
        HostMessage::TextClick { id, offset, .. } => unsafe { on_text_click(*id as f64, *offset) },
        #[cfg(all(target_family = "wasm", feature = "js-guest"))]
        typed @ (HostMessage::Back(_) | HostMessage::ScenePhase { .. }) => {
            if let Ok(json) = serde_json::to_string(typed) {
                unsafe { on_gesture(json.as_ptr(), json.len()) };
            }
        }
        #[cfg(all(target_family = "wasm", feature = "js-guest"))]
        _ => {}
        #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
        HostMessage::TextClick { .. } | HostMessage::Back(_) => {}
        // Ticks, scene phases, `swift_input`… as one JSON line.
        #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
        other => {
            if let (Some(cb), Ok(line)) = (on_layout, CString::new(serde_json::to_string(other).unwrap_or_default())) {
                unsafe { cb(ctx, line.as_ptr()) };
            }
        }
    }
}

/// Feed an input operation and return its report (`None` if it was refused: the reason is `simcore_last_error`). What
/// the app copied or asked to read aloud goes to the Kotlin guest's page.
pub(crate) fn input(input: Input) -> Option<OpReport> {
    with(|s| s.reports.clear());
    let fed = feed(input);
    #[cfg(all(target_family = "wasm", feature = "js-guest"))]
    if let Some(output) = with(|s| s.frame.parts().inter.take_selection_output()) {
        let (kind, text) = match output {
            onesim_render::SelectionOutput::Copy(text) => (0, text),
            onesim_render::SelectionOutput::ReadAloud(text) => (1, text),
        };
        unsafe { on_selection_output(kind, text.as_ptr(), text.len()) };
    }
    match fed {
        Ok(_) => with(|s| s.reports.pop()),
        Err(e) => {
            set_err(e.to_string());
            None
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

/// Lay out again after host state the Scene shows changed outside the Frame Loop (an image or font arrived), and run
/// the settle rounds that follow.
pub(crate) fn relayout() {
    with(|s| s.frame.invalidate(Dirty::Layout));
    if let Err(e) = feed(Input::Settle) {
        set_err(e.to_string());
    }
}

pub(crate) fn invalidate_frame(s: &mut State) {
    s.frame_version = s.frame_version.wrapping_add(1);
    s.frame_dirty = true;
}

pub(crate) fn render_frame() {
    // Lay out or interpolate what is due first (with its settle rounds).
    if with(|s| s.frame.view().dirty != Dirty::Clean) {
        if let Err(e) = feed(Input::Settle) {
            set_err(e.to_string());
        }
    }
    with(|s| {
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

pub(crate) fn submit(json: &[u8], version: u64) -> Result<(), String> {
    let text = std::str::from_utf8(json).map_err(|e| format!("tree is not UTF-8: {e}"))?;
    let root: ViewNode = serde_json::from_str(text).map_err(|e| format!("tree is not valid ViewNode JSON: {e}"))?;
    feed(Input::Guest { message: GuestMessage::Tree { version, root: Box::new(root) } }).map_err(|e| e.to_string())?;
    with(|s| s.tree_json.clear());
    Ok(())
}

/// Replace the guest's pasteboard (`{"type":"pasteboard","items"}` through the layout callback); the guest
/// re-submits its tree when that changes what it shows. 0 ok, 1 no SwiftUI guest.
pub(crate) fn send_pasteboard(items: &[String]) -> i32 {
    let Some((cb, ctx)) = with(|s| s.on_layout.map(|cb| (cb, s.ctx))) else { return 1 };
    let line = CString::new(serde_json::json!({"type": "pasteboard", "items": items}).to_string()).unwrap_or_default();
    unsafe { cb(ctx as *mut c_void, line.as_ptr()) };
    0
}

/// Touches for gesture views (protocol section L): the Swift guest's gesture callback, or the Kotlin guest's.
fn deliver_touches(touches: &[onesim_protocol::GestureTouch]) {
    #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
    if let Some((cb, ctx)) = with(|s| s.on_gesture.map(|cb| (cb, s.ctx))) {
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
        if let Ok(json) = serde_json::to_string(&HostMessage::Gesture(t.clone())) {
            unsafe { on_gesture(json.as_ptr(), json.len()) };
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
