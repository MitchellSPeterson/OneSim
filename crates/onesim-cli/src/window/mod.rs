//! `onesim open` / `onesim window` / `onesim expo --window`: a native window on a live session (docs/rendering.md, "Window").
//!
//! The host owns the frame scheduler ([`scheduler`]): rendering is on demand, so a static screen costs nothing.
//! Input goes through the same `Host` calls the headless steps use; only presentation differs ([`present`]).

mod clipboard;
mod gesture;
mod present;
mod recorder;
mod scheduler;
mod script;
mod shell;
mod stats;
mod watch;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use onesim_host::{Host, HostEvent, DEVICES};
use onesim_protocol::{
    Appearance, DynamicTypeSize, IosVersion, KeyPhase, KeyboardEvent, PointerEvent, PointerKind, ScenePhase, UiNode,
};
use onesim_render::{BackendPref, DragPhase, RenderError};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyLocation, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

use crate::flow::{collect_ui_texts, parse_appearance, FlowStep};
use gesture::{Gesture, Out};
use present::Presenter;
use recorder::{FlowMeta, Recorder};
use scheduler::{Poll, Reason, Scheduler};
use script::Step;
use shell::{deepest_ui_node, PanelAction, ShellState};
use stats::{Frame, Stats};
use watch::Watcher;

/// Points scrolled per mouse-wheel line (trackpads report pixels and are used as they come).
const LINE_POINTS: f64 = 24.0;
/// A guest that fails this many frames in a row on the GPU swap chain moves to the CPU presenter.
const SURFACE_RETRIES: u32 = 3;
/// How often a hidden window is probed for becoming visible again (the OS does not always say).
const HIDDEN_POLL: Duration = Duration::from_millis(250);

pub struct Config {
    pub pref: BackendPref,
    pub framework: String,
    pub platform: String,
    pub device: String,
    pub ios: IosVersion,
    pub dynamic_type: DynamicTypeSize,
    pub app_path: Option<PathBuf>,
    pub root_view: Option<String>,
    /// React Native: the guest owns gesture physics and commits asynchronously.
    pub rn: bool,
    pub compose: bool,
    pub title: String,
    pub stats: bool,
    /// Start in dark appearance (the session was created with it).
    pub dark: bool,
    /// Keep a SwiftUI app's pasteboard in step with the host clipboard (both ways).
    pub clipboard: bool,
    pub panel_open: bool,
    pub watch: bool,
}

enum UserEvent {
    Tree(u64),
    Stopped(String),
    /// The app put these on its pasteboard (`pasteboard.changed`).
    Pasteboard(Vec<String>),
    Error {
        source: String,
        message: String,
        fatal: bool,
    },
    Refreshed,
    SourceChanged,
    ReloadBuilt(Result<PathBuf, String>),
}

pub fn run(mut host: Host, id: String, cfg: Config) -> Result<()> {
    let status = host.status(&id)?;
    let vp = (
        status["viewport"]["width"].as_f64().unwrap_or(402.0),
        status["viewport"]["height"].as_f64().unwrap_or(874.0),
    );
    if cfg.rn {
        host.set_settle(&id, false); // live: never wait for the guest after the first layout
    }
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    forward_events(&mut host, &id, proxy.clone())?;

    let existing_errors = host.errors(&id).unwrap_or_default();
    let mut app = App::new(host, id, cfg, vp, proxy);
    app.dark = app.cfg.dark;
    for err in existing_errors {
        if err.source != "stderr" {
            let fatal = is_fatal_error(&err.source, &err.message);
            app.shell.push_error(err.source, err.message, fatal);
        }
    }
    if app.cfg.watch {
        app.start_watcher();
    }
    if let Some(src) = std::env::var_os("SIMCORE_WINDOW_SCRIPT") {
        app.script = script::parse(&src.to_string_lossy())
            .map_err(|e| anyhow!("SIMCORE_WINDOW_SCRIPT: {e}"))?
            .into();
    }
    let result = event_loop.run_app(&mut app);
    app.watcher = None;
    app.host.shutdown();
    result?;
    app.fatal.map_or(Ok(()), Err)
}

fn is_fatal_error(source: &str, message: &str) -> bool {
    if source == "module.unsupported" {
        return false;
    }
    if source == "host"
        && (message.starts_with("unsupported_")
            || message.contains("unsupported modifier")
            || message.contains("clamped"))
    {
        return false;
    }
    matches!(source, "guest" | "build" | "bundle.error" | "host")
}

/// Wake the event loop when the guest commits a tree, errors, refreshes, or stops.
fn forward_events(host: &mut Host, id: &str, proxy: EventLoopProxy<UserEvent>) -> Result<()> {
    let (tx, rx) = std::sync::mpsc::channel::<HostEvent>();
    host.events(id)?.subscribe_typed(tx);
    std::thread::spawn(move || {
        for ev in rx {
            let ev = match ev {
                HostEvent::RenderUpdated { tree_version } => UserEvent::Tree(tree_version),
                HostEvent::RuntimeStopped { reason } => UserEvent::Stopped(reason),
                HostEvent::Other { name, data } if name == "pasteboard.changed" => UserEvent::Pasteboard(
                    data["items"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                        .unwrap_or_default(),
                ),
                HostEvent::Other { name, data } if name == "runtime.error" => {
                    let source = data["source"].as_str().unwrap_or("host").to_string();
                    let message = data["message"].as_str().unwrap_or("unknown error").to_string();
                    let fatal = is_fatal_error(&source, &message);
                    UserEvent::Error { source, message, fatal }
                }
                HostEvent::Other { name, data } if name == "bundle.error" => UserEvent::Error {
                    source: "bundle.error".into(),
                    message: data["message"].as_str().unwrap_or_else(|| data.as_str().unwrap_or("bundle error")).to_string(),
                    fatal: true,
                },
                HostEvent::Other { name, data } if name == "module.unsupported" => {
                    let mod_name = data["module"].as_str().unwrap_or("module");
                    let method = data["method"].as_str().unwrap_or("");
                    let message = if method.is_empty() {
                        format!("{mod_name} is not supported")
                    } else {
                        format!("{mod_name}.{method} is not supported")
                    };
                    UserEvent::Error { source: "module.unsupported".into(), message, fatal: false }
                }
                HostEvent::Other { name, .. } if matches!(name.as_str(), "refresh.applied" | "bundle.reloaded" | "runtime.ready") => {
                    UserEvent::Refreshed
                }
                HostEvent::Other { .. } => continue,
            };
            if proxy.send_event(ev).is_err() {
                break;
            }
        }
    });
    Ok(())
}

struct App {
    host: Host,
    id: String,
    cfg: Config,
    /// Device viewport in points; the phone renders in `0..vp.0` (the panel extends to `vp.0 + panel_width`).
    vp: (f64, f64),
    proxy: EventLoopProxy<UserEvent>,
    window: Option<Arc<Window>>,
    presenter: Option<Presenter>,
    /// Why the GPU is not in use, when it was wanted.
    fallback: Option<String>,
    surface_failures: u32,
    sched: Scheduler,
    stats: Stats,
    next_stats: Instant,
    started: Instant,
    gesture: Gesture,
    drag_origin: Option<(f64, f64)>,
    mods: ModifiersState,
    left_down: bool,
    /// The host clipboard text last exchanged with the app's pasteboard (unchanged text is not resent).
    clipboard: Option<String>,
    /// Cursor in physical pixels.
    cursor: PhysicalPosition<f64>,
    /// Wheel deltas (points) and the finger drag position since the last frame: applied once per draw.
    pending_scroll: Option<(f64, f64)>,
    pending_drag: Option<(f64, f64)>,
    /// Time spent in host calls (guest round trips) since the last frame.
    guest: Duration,
    last_tick: Instant,
    occluded: bool,
    /// The OS reports the window hidden: next time to try again (a slow poll, no frames meanwhile).
    hidden: Option<Instant>,
    drew: bool,
    script: VecDeque<Step>,
    script_wait: Option<Instant>,
    replay_active: bool,
    dark: bool,
    stopped: bool,
    fatal: Option<anyhow::Error>,
    selection_clipboard: Option<arboard::Clipboard>,
    shell: ShellState,
    recorder: Recorder,
    watcher: Option<Watcher>,
    reloading: bool,
    reload_queued: bool,
    cached_tree: Option<(u64, UiNode)>,
}

impl App {
    fn new(host: Host, id: String, cfg: Config, vp: (f64, f64), proxy: EventLoopProxy<UserEvent>) -> Self {
        let now = Instant::now();
        let shell = ShellState::new(
            cfg.panel_open,
            cfg.framework.clone(),
            cfg.platform.clone(),
            cfg.device.clone(),
            cfg.ios,
            cfg.dark,
            cfg.dynamic_type,
            cfg.watch,
        );
        Self {
            host,
            id,
            cfg,
            vp,
            proxy,
            window: None,
            presenter: None,
            fallback: None,
            surface_failures: 0,
            sched: Scheduler::new(Duration::from_micros(16_667)),
            stats: Stats::default(),
            next_stats: now + Duration::from_secs(1),
            started: now,
            gesture: Gesture::default(),
            drag_origin: None,
            mods: ModifiersState::default(),
            left_down: false,
            clipboard: None,
            cursor: PhysicalPosition::new(0.0, 0.0),
            pending_scroll: None,
            pending_drag: None,
            guest: Duration::ZERO,
            last_tick: now,
            occluded: false,
            hidden: None,
            drew: false,
            script: VecDeque::new(),
            script_wait: None,
            replay_active: false,
            dark: false,
            stopped: false,
            fatal: None,
            selection_clipboard: None,
            shell,
            recorder: Recorder::default(),
            watcher: None,
            reloading: false,
            reload_queued: false,
            cached_tree: None,
        }
    }

    fn total_width(&self) -> f64 {
        self.vp.0 + self.shell.panel_width()
    }

    /// Render scale: device pixels per point, from the window's actual size.
    fn scale(&self) -> f64 {
        self.window
            .as_ref()
            .map_or(1.0, |w| f64::from(w.inner_size().width.max(1)) / self.total_width())
    }

    fn points(&self) -> (f64, f64) {
        let s = self.scale();
        (self.cursor.x / s, self.cursor.y / s)
    }

    fn now_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    fn title(&self) -> String {
        let Some(p) = &self.presenter else { return self.cfg.title.clone() };
        match &self.fallback {
            Some(r) => format!("{} - cpu (fallback: {r})", self.cfg.title),
            None => format!("{} - {} ({})", self.cfg.title, p.name(), p.adapter()),
        }
    }

    fn report_backend(&self) {
        if let Some(p) = &self.presenter {
            match &self.fallback {
                Some(r) => eprintln!("renderer: cpu (fallback: {r}); {}", p.describe()),
                None => eprintln!("renderer: {} ({})", p.name(), p.describe()),
            }
        }
        if let Some(w) = &self.window {
            w.set_title(&self.title());
        }
    }

    fn start_watcher(&mut self) {
        if self.cfg.rn {
            return;
        }
        let Some(path) = self.cfg.app_path.clone() else { return };
        let proxy = self.proxy.clone();
        let compose = self.cfg.compose;
        self.watcher = Some(watch::Watcher::start(path, compose, move || {
            let _ = proxy.send_event(UserEvent::SourceChanged);
        }));
    }

    fn window_zoom(&self, mon: Option<winit::monitor::MonitorHandle>) -> f64 {
        mon.map(|m| {
            let s = m.size().to_logical::<f64>(m.scale_factor());
            let hz = (s.height - 140.0) / self.vp.1;
            let wz = (s.width - 80.0) / self.total_width();
            hz.min(wz).clamp(0.25, 1.0)
        })
        .unwrap_or(1.0)
    }

    fn resize_window_for_layout(&self) {
        let Some(win) = &self.window else { return };
        let zoom = self.window_zoom(win.current_monitor().or_else(|| win.primary_monitor()));
        let new_size = LogicalSize::new((self.total_width() * zoom).round(), (self.vp.1 * zoom).round());
        let _ = win.request_inner_size(new_size);
    }

    /// Replace the presenter (dropping the old one first: two swap chains cannot share a window).
    fn install(&mut self, want_gpu: bool, reason: Option<String>) {
        let Some(win) = self.window.clone() else { return };
        self.presenter = None;
        self.surface_failures = 0;
        let made = if want_gpu { Presenter::gpu(&win) } else { Presenter::cpu(&win) };
        match made {
            Ok(p) => {
                self.fallback = reason;
                self.shell.backend = p.name().into();
                self.presenter = Some(p);
            }
            Err(e) if want_gpu => {
                let why = format!("GPU renderer unavailable: {e}");
                log::warn!("{why}");
                match Presenter::cpu(&win) {
                    Ok(p) => {
                        self.fallback = Some(reason.map_or(why.clone(), |r| format!("{r}; {why}")));
                        self.shell.backend = p.name().into();
                        self.presenter = Some(p);
                    }
                    Err(e) => self.fail(anyhow!("no presenter: {why}; CPU presenter: {e}")),
                }
            }
            Err(e) => self.fail(anyhow!("CPU presenter: {e}")),
        }
        self.report_backend();
        self.sched.invalidate(Reason::Renderer);
    }

    fn fail(&mut self, e: anyhow::Error) {
        self.fatal = Some(e);
    }

    /// Cmd+R / F5: GPU to CPU and back, same session and scene.
    fn toggle_renderer(&mut self) {
        let on_gpu = self.presenter.as_ref().is_some_and(|p| p.name() == "gpu");
        eprintln!("switching renderer to {}", if on_gpu { "cpu" } else { "gpu" });
        self.install(!on_gpu, None);
    }

    /// The GPU presenter failed for good: keep the session, draw on the CPU, remember why.
    fn fall_back(&mut self, reason: String) {
        eprintln!("GPU presenter failed: {reason}; falling back to the CPU presenter");
        let Some(win) = self.window.clone() else { return };
        self.presenter = None;
        match Presenter::cpu(&win) {
            Ok(p) => {
                self.fallback = Some(reason);
                self.shell.backend = p.name().into();
                self.presenter = Some(p);
                self.report_backend();
                self.sched.invalidate(Reason::Renderer);
            }
            Err(e) => self.fail(anyhow!("GPU failed ({reason}) and the CPU presenter failed: {e}")),
        }
    }

    // --- input -----------------------------------------------------------------------------------------------

    fn timed<R>(&mut self, f: impl FnOnce(&mut Host, &str) -> R) -> R {
        let t = Instant::now();
        let r = f(&mut self.host, &self.id);
        self.guest += t.elapsed();
        r
    }

    fn inspect_cached(&mut self) -> Option<UiNode> {
        let Ok((ver, tree)) = self.host.inspect(&self.id) else {
            return None;
        };
        if self.cached_tree.as_ref().is_none_or(|(v, _)| *v != ver) {
            self.cached_tree = Some((ver, tree));
        }
        self.cached_tree.as_ref().map(|(_, t)| t.clone())
    }

    fn pointer(&mut self, ev: PointerEvent) -> bool {
        let ok = match self.timed(|h, id| h.pointer(id, ev)) {
            Ok(_) => true,
            Err(e) => {
                log::debug!("pointer {ev:?}: {e}");
                false
            }
        };
        self.selection_output();
        self.sched.invalidate(Reason::Input);
        if self.host.is_animating(&self.id) {
            self.sched.set_animating(true);
            self.last_tick = Instant::now();
        }
        ok
    }

    fn drag(&mut self, phase: DragPhase, p: (f64, f64)) {
        let t = self.now_ms();
        self.drag_at(phase, p, t);
    }

    fn drag_at(&mut self, phase: DragPhase, p: (f64, f64), t: f64) {
        match self.timed(|h, id| h.drag(id, phase, p.0, p.1, t)) {
            Ok(_) => {
                self.sched.invalidate(Reason::Input);
                if phase == DragPhase::End {
                    self.sched.set_animating(true);
                    self.last_tick = Instant::now();
                }
            }
            Err(e) => log::debug!("drag: {e}"),
        }
    }

    /// Apply input that was only recorded (wheel, finger moves): once per frame, not per OS event.
    fn flush_input(&mut self) {
        if let Some(p) = self.pending_drag.take() {
            self.drag(DragPhase::Move, p);
        }
        if let Some((dx, dy)) = self.pending_scroll.take() {
            let (x, y) = self.points();
            if x < self.vp.0 && self.pointer(PointerEvent::moved(PointerKind::Scroll, x, y, dx, dy)) && self.recorder.is_active() {
                self.recorder.record_scroll(x, y, dx, dy);
                self.shell.recorded_steps = self.recorder.steps().len();
            }
        }
    }

    fn record_click_at(&mut self, x: f64, y: f64) {
        if !self.recorder.is_active() {
            return;
        }
        let tree = self.inspect_cached();
        self.recorder.record_click(tree.as_ref(), x, y);
        self.shell.recorded_steps = self.recorder.steps().len();
    }

    fn mouse(&mut self, state: ElementState) {
        let p = self.points();
        match state {
            ElementState::Pressed => {
                if self.shell.url_focused && !matches!(self.shell.hit_test(p.0, p.1), Some(PanelAction::FocusUrlInput)) {
                    self.shell.url_focused = false;
                    self.sched.invalidate(Reason::Input);
                }
                if p.0 >= self.vp.0 {
                    if let Some(action) = self.shell.hit_test(p.0, p.1) {
                        self.handle_panel_action(action);
                    }
                    return;
                }
                if let Some(action) = self.shell.hit_test(p.0, p.1) {
                    self.handle_panel_action(action);
                    return;
                }
                if self.shell.handles_phone_click(p.0, p.1) {
                    return;
                }
                if self.shell.inspect_mode {
                    if let Some(tree) = self.inspect_cached() {
                        let clicked = deepest_ui_node(&tree, p.0, p.1);
                        if self.shell.pinned_node == clicked {
                            self.shell.pinned_node = None;
                        } else {
                            self.shell.pinned_node = clicked;
                        }
                        self.sched.invalidate(Reason::Input);
                    }
                    return;
                }
                self.left_down = true;
                self.drag_origin = None;
                self.gesture.press(p);
                if !self.cfg.rn {
                    self.pointer(PointerEvent::new(PointerKind::Down, p.0, p.1));
                }
            }
            ElementState::Released => {
                if !self.left_down {
                    return;
                }
                self.left_down = false;
                self.flush_input();
                let clamped = (p.0.clamp(0.0, (self.vp.0 - 0.1).max(0.0)), p.1);
                match self.gesture.release(clamped) {
                    Out::Click(x, y) if !self.cfg.rn => {
                        self.record_click_at(x, y);
                        self.pointer(PointerEvent::new(PointerKind::Up, x, y));
                    }
                    Out::Click(x, y) => {
                        self.record_click_at(x, y);
                        self.pointer(PointerEvent::new(PointerKind::Click, x, y));
                    }
                    Out::DragEnd(x, y) => {
                        if let Some((sx, sy)) = self.drag_origin.take() {
                            self.recorder.record_drag(sx, sy, x - sx, y - sy);
                            self.shell.recorded_steps = self.recorder.steps().len();
                        }
                        self.drag(DragPhase::End, (x, y));
                    }
                    _ => {
                        self.drag_origin = None;
                    }
                }
            }
        }
    }

    fn cursor_moved(&mut self, pos: PhysicalPosition<f64>) {
        self.cursor = pos;
        let p = self.points();
        if !self.left_down {
            if p.0 >= self.vp.0 || self.shell.redbox_open {
                return;
            }
            if self.shell.inspect_mode {
                let hovered = self.inspect_cached().and_then(|t| deepest_ui_node(&t, p.0, p.1));
                if self.shell.hovered_node != hovered {
                    self.shell.hovered_node = hovered;
                    self.sched.invalidate(Reason::Input);
                }
                return;
            }
            if !self.cfg.rn {
                self.pointer(PointerEvent::new(PointerKind::Hover, p.0, p.1));
            }
            return;
        }
        let clamped = (p.0.clamp(0.0, (self.vp.0 - 0.1).max(0.0)), p.1);
        match self.gesture.moved(clamped) {
            Out::DragStart { from, to } => {
                self.drag_origin = Some(from);
                self.drag(DragPhase::Begin, from);
                self.pending_drag = Some(to);
                self.sched.invalidate(Reason::Input);
            }
            Out::DragMove(x, y) => {
                self.pending_drag = Some((x, y));
                self.sched.invalidate(Reason::Input);
            }
            _ => {}
        }
    }

    fn wheel(&mut self, delta: MouseScrollDelta) {
        let p = self.points();
        if p.0 >= self.vp.0 || self.shell.redbox_open || self.shell.inspect_mode {
            return;
        }
        let s = self.scale();
        // winit: positive y = scrolled up (content moves down); the host's positive dy reveals later content.
        let (dx, dy) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (-f64::from(x) * LINE_POINTS, -f64::from(y) * LINE_POINTS),
            MouseScrollDelta::PixelDelta(px) => (-px.x / s, -px.y / s),
        };
        let (ax, ay) = self.pending_scroll.unwrap_or_default();
        self.pending_scroll = Some((ax + dx, ay + dy));
        self.sched.invalidate(Reason::Input);
    }

    fn key(&mut self, event: &winit::event::KeyEvent) {
        let cmd = self.mods.super_key();
        let shift = self.mods.shift_key();

        if self.shell.url_focused {
            if event.state != ElementState::Pressed {
                return;
            }
            match &event.logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.shell.url_focused = false;
                }
                Key::Named(NamedKey::Enter) => {
                    self.submit_url();
                    return;
                }
                Key::Named(NamedKey::Backspace) => {
                    self.shell.url_input.pop();
                }
                Key::Character(c) if (cmd || self.mods.control_key()) && c.eq_ignore_ascii_case("v") => {
                    if let Some(text) = clipboard::read() {
                        self.shell.url_input.push_str(text.trim());
                    }
                }
                _ => {
                    if let Some(t) = event.text.as_deref().filter(|t| !t.is_empty() && !t.chars().any(char::is_control)) {
                        self.shell.url_input.push_str(t);
                    }
                }
            }
            self.sched.invalidate(Reason::Input);
            return;
        }

        match &event.logical_key {
            Key::Named(NamedKey::F12) => {
                if event.state == ElementState::Pressed {
                    self.toggle_panel();
                }
                return;
            }
            Key::Character(c) if cmd && c == "/" => {
                if event.state == ElementState::Pressed {
                    self.toggle_panel();
                }
                return;
            }
            Key::Named(NamedKey::F5) => {
                if event.state == ElementState::Pressed {
                    self.toggle_renderer();
                }
                return;
            }
            Key::Character(c) if cmd && shift && c.eq_ignore_ascii_case("r") => {
                if event.state == ElementState::Pressed {
                    self.trigger_reload();
                }
                return;
            }
            Key::Character(c) if cmd && !shift && c.eq_ignore_ascii_case("r") => {
                if event.state == ElementState::Pressed {
                    self.toggle_renderer();
                }
                return;
            }
            Key::Character(c) if cmd && !shift && !self.mods.alt_key() && c.eq_ignore_ascii_case("i") => {
                if event.state == ElementState::Pressed {
                    self.toggle_inspect();
                }
                return;
            }
            Key::Character(c) if cmd && shift && c.eq_ignore_ascii_case("t") => {
                if event.state == ElementState::Pressed {
                    self.toggle_record();
                }
                return;
            }
            Key::Character(c) if cmd && !shift && c.eq_ignore_ascii_case("d") => {
                if event.state == ElementState::Pressed {
                    self.toggle_appearance();
                }
                return;
            }
            Key::Character(c) if cmd && !shift && c.eq_ignore_ascii_case("s") => {
                if event.state == ElementState::Pressed {
                    self.take_clean_snapshot();
                }
                return;
            }
            Key::Named(NamedKey::Escape) if event.state == ElementState::Pressed => {
                if self.shell.redbox_open {
                    self.shell.redbox_open = false;
                    self.sched.invalidate(Reason::Input);
                    return;
                }
                if self.shell.pinned_node.is_some() {
                    self.shell.pinned_node = None;
                    self.sched.invalidate(Reason::Input);
                    return;
                }
            }
            _ => {}
        }

        if !self.cfg.rn && !self.cfg.compose {
            let key = match &event.logical_key {
                Key::Named(NamedKey::ArrowUp) => "\u{f700}",
                Key::Named(NamedKey::ArrowDown) => "\u{f701}",
                Key::Named(NamedKey::ArrowLeft) => "\u{f702}",
                Key::Named(NamedKey::ArrowRight) => "\u{f703}",
                Key::Named(NamedKey::Escape) => "\u{1b}",
                Key::Named(NamedKey::Backspace) => "\u{8}",
                Key::Named(NamedKey::Delete) => "\u{f728}",
                Key::Named(NamedKey::Home) => "\u{f729}",
                Key::Named(NamedKey::End) => "\u{f72b}",
                Key::Named(NamedKey::PageUp) => "\u{f72c}",
                Key::Named(NamedKey::PageDown) => "\u{f72d}",
                Key::Named(NamedKey::Clear) => "\u{f739}",
                Key::Named(NamedKey::Enter) => "\r",
                Key::Named(NamedKey::Tab) => "\t",
                Key::Named(NamedKey::Space) => " ",
                Key::Character(c) => c,
                _ => return,
            };
            let modifiers = (u32::from(shift) << 1)
                | (u32::from(self.mods.control_key()) << 2)
                | (u32::from(self.mods.alt_key()) << 3)
                | (u32::from(cmd) << 4)
                | (u32::from(event.location == KeyLocation::Numpad) << 5);
            let phase = match (event.state, event.repeat) {
                (ElementState::Released, _) => KeyPhase::Up,
                (ElementState::Pressed, true) => KeyPhase::Repeat,
                (ElementState::Pressed, false) => KeyPhase::Down,
            };
            let fallback = if matches!(event.logical_key, Key::Character(_) | Key::Named(NamedKey::Space)) {
                key
            } else {
                ""
            };
            let chars = event.text.as_deref().unwrap_or(fallback).to_string();
            let accepted = self.key_event(KeyboardEvent::Press {
                key: key.into(),
                characters: chars.clone(),
                modifiers,
                phase,
            });
            if accepted && self.recorder.is_active() && event.state == ElementState::Pressed {
                match &event.logical_key {
                    Key::Named(NamedKey::Backspace) => self.recorder.record_key("backspace"),
                    Key::Named(NamedKey::Enter) => self.recorder.record_key("enter"),
                    Key::Named(NamedKey::Tab) => self.recorder.record_key("tab"),
                    _ if !chars.is_empty() && !chars.chars().any(char::is_control) => {
                        self.recorder.record_type(&chars);
                    }
                    _ => {}
                }
                self.shell.recorded_steps = self.recorder.steps().len();
            }
            return;
        }

        if event.state != ElementState::Pressed {
            return;
        }
        if cmd || self.mods.control_key() {
            if let Key::Character(letter) = &event.logical_key {
                let key = match letter.to_ascii_lowercase().as_str() {
                    "a" => "select_all",
                    "c" => "copy",
                    _ => return,
                };
                self.key_event(KeyboardEvent::Key { key: key.to_owned() });
            }
            return;
        }
        let ev = match &event.logical_key {
            Key::Named(NamedKey::Tab) if self.cfg.compose => KeyboardEvent::Key {
                key: if shift { "shift_tab" } else { "tab" }.into(),
            },
            Key::Named(NamedKey::Escape) if self.cfg.compose => KeyboardEvent::Key { key: "escape".into() },
            Key::Named(NamedKey::Backspace) => KeyboardEvent::Key { key: "backspace".into() },
            Key::Named(NamedKey::Enter) => KeyboardEvent::Key { key: "enter".into() },
            _ => match event.text.as_deref().filter(|t| !t.is_empty() && !t.chars().any(char::is_control)) {
                Some(t) => KeyboardEvent::Text { text: t.to_string() },
                None => return,
            },
        };
        let rec_ev = ev.clone();
        if self.key_event(ev) && self.recorder.is_active() {
            match rec_ev {
                KeyboardEvent::Text { text } => self.recorder.record_type(&text),
                KeyboardEvent::Key { key } => self.recorder.record_key(&key),
                KeyboardEvent::Press { .. } => {}
            }
            self.shell.recorded_steps = self.recorder.steps().len();
        }
    }

    /// A key from the person at the window: typed as on the software keyboard (capitals at sentence starts).
    fn key_event(&mut self, ev: KeyboardEvent) -> bool {
        let ok = match self.timed(|h, id| h.keyboard_from(id, ev, onesim_protocol::Source::Human)) {
            Ok(()) => {
                self.sched.invalidate(Reason::Input);
                true
            }
            Err(e) => {
                log::debug!("keyboard: {e}"); // no focused field
                false
            }
        };
        self.selection_output();
        ok
    }

    fn selection_output(&mut self) {
        use onesim_render::SelectionOutput;
        match self.host.take_selection_output(&self.id) {
            Ok(Some(SelectionOutput::Copy(text))) => {
                if self.selection_clipboard.is_none() {
                    match arboard::Clipboard::new() {
                        Ok(clipboard) => self.selection_clipboard = Some(clipboard),
                        Err(e) => log::warn!("clipboard: {e}"),
                    }
                }
                if let Some(clipboard) = &mut self.selection_clipboard {
                    if let Err(e) = clipboard.set_text(text) {
                        log::warn!("clipboard: {e}");
                    }
                }
            }
            Ok(Some(SelectionOutput::ReadAloud(text))) => {
                std::thread::spawn(move || {
                    #[cfg(target_os = "macos")]
                    let result = std::process::Command::new("say").arg("--").arg(text).status();
                    #[cfg(target_os = "linux")]
                    let result = std::process::Command::new("spd-say").arg("--").arg(text).status();
                    #[cfg(target_os = "windows")]
                    let result = std::process::Command::new("powershell.exe")
                        .args(["-NoProfile", "-NonInteractive", "-Command", "Add-Type -AssemblyName System.Speech; (New-Object System.Speech.Synthesis.SpeechSynthesizer).Speak($env:ONESIM_SPEECH_TEXT)"])
                        .env("ONESIM_SPEECH_TEXT", text).status();
                    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
                    let result: std::io::Result<std::process::ExitStatus> = Err(std::io::Error::other(format!("speech unavailable for {} bytes", text.len())));
                    if let Err(e) = result {
                        log::warn!("read aloud: {e}");
                    }
                });
            }
            _ => {}
        }
    }

    fn toggle_panel(&mut self) {
        self.shell.panel_open = !self.shell.panel_open;
        self.resize_window_for_layout();
        self.sched.invalidate(Reason::Resize);
    }

    fn toggle_inspect(&mut self) {
        self.shell.inspect_mode = !self.shell.inspect_mode;
        if !self.shell.inspect_mode {
            self.shell.hovered_node = None;
            self.shell.pinned_node = None;
        }
        self.sched.invalidate(Reason::Input);
    }

    fn toggle_record(&mut self) {
        if self.recorder.is_active() {
            self.recorder.stop();
            self.shell.recording = false;
            self.shell.set_toast(format!("Recorded {} step(s)", self.recorder.steps().len()));
        } else {
            self.recorder.clear();
            self.recorder.start();
            self.shell.recording = true;
            self.shell.recorded_steps = 0;
            self.shell.set_toast("Recording started");
        }
        self.sched.invalidate(Reason::Input);
    }

    fn toggle_appearance(&mut self) {
        self.dark = !self.dark;
        self.shell.dark = self.dark;
        let mode = if self.dark { Appearance::Dark } else { Appearance::Light };
        if let Err(e) = self.timed(|h, id| h.set_appearance(id, mode)) {
            eprintln!("appearance: {e}");
        }
        self.recorder.record_appearance(mode);
        self.shell.recorded_steps = self.recorder.steps().len();
        self.sched.invalidate(Reason::Appearance);
    }

    fn take_clean_snapshot(&mut self) {
        if let Err(e) = self.snapshot(Path::new("onesim-window.png")) {
            eprintln!("snapshot: {e:#}");
            self.shell.set_toast(format!("Shot failed: {e}"));
        } else {
            self.shell.set_toast("Saved onesim-window.png");
        }
        self.sched.invalidate(Reason::Input);
    }

    fn submit_url(&mut self) {
        self.shell.url_focused = false;
        let url = self.shell.url_input.trim().to_string();
        if url.is_empty() {
            self.shell.set_toast("Enter a deep-link URL");
            self.sched.invalidate(Reason::Input);
            return;
        }
        match self.timed(|h, id| h.open_url(id, &url)) {
            Ok(()) => {
                self.shell.scene_phase = ScenePhase::Active;
                self.recorder.record_open_url(&url);
                self.shell.recorded_steps = self.recorder.steps().len();
                self.shell.set_toast(format!("Opened {}", shell::truncate_chars(&url, 22)));
            }
            Err(e) => {
                self.shell.push_error("url".into(), e.message, false);
            }
        }
        self.sched.invalidate(Reason::Input);
    }

    fn trigger_reload(&mut self) {
        if self.cfg.rn {
            self.shell.status_badge = "Reloading...".into();
            match self.timed(|h, id| h.reload_session(id)) {
                Ok(()) => {
                    self.shell.clear_build_errors();
                    self.shell.redbox_open = false;
                    self.shell.status_badge = "Reloaded".into();
                    self.cached_tree = None;
                }
                Err(e) => {
                    self.shell.push_error("reload".into(), e.message, true);
                    self.shell.status_badge = "Error".into();
                }
            }
            self.sched.invalidate(Reason::Input);
            return;
        }
        if self.reloading {
            self.reload_queued = true;
            return;
        }
        match self.host.prepare_reload(&self.id) {
            Ok(plan) => {
                self.reloading = true;
                self.shell.status_badge = "Building...".into();
                self.sched.invalidate(Reason::Input);
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let res = plan.build().map_err(|e| e.message);
                    let _ = proxy.send_event(UserEvent::ReloadBuilt(res));
                });
            }
            Err(e) => {
                self.shell.push_error("reload".into(), e.message, true);
                self.sched.invalidate(Reason::Input);
            }
        }
    }

    fn step_device(&mut self, delta: isize) {
        let want_android = self.shell.platform == "android";
        let choices: Vec<&'static str> = DEVICES.iter().filter(|d| d.android == want_android).map(|d| d.name).collect();
        if choices.is_empty() {
            return;
        }
        let cur = choices.iter().position(|&n| n == self.shell.device).unwrap_or(0) as isize;
        let next_idx = (cur + delta).rem_euclid(choices.len() as isize) as usize;
        let next_name = choices[next_idx];
        if let Err(e) = self.timed(|h, id| h.set_device(id, next_name)) {
            self.shell.set_toast(e.message);
            return;
        }
        if let Some(dev) = onesim_host::device(next_name) {
            self.vp = (dev.viewport.width, dev.viewport.height);
            self.shell.device = next_name.into();
            self.resize_window_for_layout();
        }
        self.cached_tree = None;
        self.sched.invalidate(Reason::Resize);
    }

    fn handle_panel_action(&mut self, action: PanelAction) {
        match action {
            PanelAction::TogglePanel => self.toggle_panel(),
            PanelAction::SwitchPlatform(target) => {
                if !self.cfg.rn || self.shell.platform == target {
                    return;
                }
                self.shell.status_badge = "Switching...".into();
                match self.timed(|h, id| h.switch_platform(id, &target)) {
                    Ok(()) => {
                        self.cfg.platform = target.clone();
                        self.shell.platform = target;
                        if let Ok(st) = self.host.status(&self.id) {
                            self.vp = (
                                st["viewport"]["width"].as_f64().unwrap_or(self.vp.0),
                                st["viewport"]["height"].as_f64().unwrap_or(self.vp.1),
                            );
                            if let Some(d) = st["device"].as_str() {
                                self.shell.device = d.into();
                            }
                        }
                        self.shell.clear_errors();
                        self.shell.status_badge = "Ready".into();
                        self.cached_tree = None;
                        self.resize_window_for_layout();
                    }
                    Err(e) => {
                        self.shell.push_error("platform".into(), e.message, true);
                        self.shell.status_badge = "Error".into();
                    }
                }
            }
            PanelAction::PrevDevice => self.step_device(-1),
            PanelAction::NextDevice => self.step_device(1),
            PanelAction::ToggleIosVersion => {
                if self.shell.platform == "android" {
                    return;
                }
                let next = match self.shell.ios_version {
                    IosVersion::Ios27 => IosVersion::Ios26,
                    IosVersion::Ios26 => IosVersion::Ios27,
                };
                if let Err(e) = self.timed(|h, id| h.set_os_version(id, next)) {
                    self.shell.set_toast(e.message);
                } else {
                    self.shell.ios_version = next;
                }
            }
            PanelAction::ToggleAppearance => self.toggle_appearance(),
            PanelAction::DecDynamicType | PanelAction::IncDynamicType => {
                let idx = self.shell.dynamic_type.index();
                let next_idx = if matches!(action, PanelAction::DecDynamicType) {
                    idx.saturating_sub(1)
                } else {
                    (idx + 1).min(DynamicTypeSize::ALL.len() - 1)
                };
                let next = DynamicTypeSize::from_index(next_idx);
                if let Err(e) = self.timed(|h, id| h.set_dynamic_type(id, next)) {
                    self.shell.set_toast(e.message);
                } else {
                    self.shell.dynamic_type = next;
                }
            }
            PanelAction::SetScenePhase(phase) => {
                if let Err(e) = self.timed(|h, id| h.set_scene_phase(id, phase)) {
                    self.shell.set_toast(e.message);
                } else {
                    self.shell.scene_phase = phase;
                    self.recorder.record_scene_phase(phase);
                    self.shell.recorded_steps = self.recorder.steps().len();
                }
            }
            PanelAction::Reload => self.trigger_reload(),
            PanelAction::ToggleWatch => {
                self.shell.watch_enabled = !self.shell.watch_enabled;
                if self.shell.watch_enabled {
                    self.start_watcher();
                } else {
                    self.watcher = None;
                }
            }
            PanelAction::Screenshot => self.take_clean_snapshot(),
            PanelAction::ToggleRenderer => self.toggle_renderer(),
            PanelAction::AndroidBack => {
                if self.key_event(KeyboardEvent::Key { key: "back".into() }) && self.recorder.is_active() {
                    self.recorder.record_key("back");
                    self.shell.recorded_steps = self.recorder.steps().len();
                }
            }
            PanelAction::HideKeyboard => {
                let _ = self.timed(|h, id| h.hide_keyboard(id));
            }
            PanelAction::FocusUrlInput => {
                self.shell.url_focused = true;
            }
            PanelAction::SubmitUrl => self.submit_url(),
            PanelAction::SimLocation(name, lat, lon) => {
                self.shell.sim_location = name;
                if self.cfg.rn {
                    let _ = self.host.simulate(&self.id, "location".into(), serde_json::json!({"latitude": lat, "longitude": lon}));
                }
                self.shell.set_toast(format!("Location: {name}"));
            }
            PanelAction::ToggleSimPermissions => {
                self.shell.sim_perms_granted = !self.shell.sim_perms_granted;
                let status = if self.shell.sim_perms_granted { "granted" } else { "denied" };
                if self.cfg.rn {
                    let _ = self.host.simulate(
                        &self.id,
                        "permissions".into(),
                        serde_json::json!({"status": status, "location": status, "camera": status, "photos": status, "notifications": status}),
                    );
                }
                self.shell.set_toast(format!("Permissions: {status}"));
            }
            PanelAction::ToggleInspect => self.toggle_inspect(),
            PanelAction::ToggleRecord => self.toggle_record(),
            PanelAction::ReplayFlow => self.start_replay(),
            PanelAction::SaveFlow => self.save_flow(),
            PanelAction::AssertInspectedText => {
                if let Some(node) = self.shell.active_inspected().cloned() {
                    if let Some(text) = node.label.or(node.value).filter(|s| !s.trim().is_empty()) {
                        let preview = shell::truncate_chars(&text, 18);
                        self.recorder.record_assert_text(text);
                        self.shell.recorded_steps = self.recorder.steps().len();
                        self.shell.set_toast(format!("+ Assert: {preview}"));
                    }
                }
            }
            PanelAction::ShowRedbox => {
                self.shell.redbox_open = !self.shell.errors.is_empty();
            }
            PanelAction::DismissRedbox => {
                self.shell.redbox_open = false;
            }
            PanelAction::ClearErrors => {
                let _ = self.host.clear_errors(&self.id);
                self.shell.clear_errors();
            }
        }
        self.sched.invalidate(Reason::Input);
    }

    fn start_replay(&mut self) {
        if self.recorder.steps().is_empty() {
            self.shell.set_toast("Record steps first");
            return;
        }
        if self.recorder.is_active() {
            self.recorder.stop();
            self.shell.recording = false;
        }
        self.script.clear();
        for step in self.recorder.steps() {
            let s = match step {
                FlowStep::Click { label: Some(l), x, y } => Step::ClickLabel {
                    label: l.clone(),
                    fallback: x.zip(*y),
                },
                FlowStep::Click { label: None, x: Some(x), y: Some(y) } => Step::Click(*x, *y),
                FlowStep::Click { .. } => continue,
                FlowStep::DoubleClick { label, x, y } => Step::DoubleClick {
                    label: label.clone(),
                    x: *x,
                    y: *y,
                },
                FlowStep::LongPress { label, x, y } => Step::LongPress {
                    label: label.clone(),
                    x: *x,
                    y: *y,
                },
                FlowStep::Type { text } => Step::Type(text.clone()),
                FlowStep::Key { key } => Step::Key(key.clone()),
                FlowStep::Scroll { x, y, dx, dy } => Step::Scroll(*x, *y, *dx, *dy),
                FlowStep::Drag { x, y, dx, dy } => Step::Drag(*x, *y, *dx, *dy),
                FlowStep::Wait { ms } => Step::Wait(Duration::from_secs_f64((*ms / 1000.0).max(0.0))),
                FlowStep::Appearance { mode } => match parse_appearance(mode) {
                    Ok(a) => Step::SetAppearance(a),
                    Err(_) => continue,
                },
                FlowStep::OpenUrl { url } => Step::OpenUrl(url.clone()),
                FlowStep::ScenePhase { phase } => match phase.parse::<ScenePhase>() {
                    Ok(ph) => Step::SetScenePhase(ph),
                    Err(_) => continue,
                },
                FlowStep::AssertText { contains } => Step::AssertText(contains.clone()),
                FlowStep::AssertAbsent { text } => Step::AssertAbsent(text.clone()),
                FlowStep::Screenshot { path } => Step::Snap(path.into()),
            };
            self.script.push_back(s);
            self.script.push_back(Step::Wait(Duration::from_millis(120)));
        }
        self.replay_active = true;
        self.shell.status_badge = "Replaying...".into();
        self.sched.invalidate(Reason::Input);
    }

    fn save_flow(&mut self) {
        if self.recorder.steps().is_empty() {
            self.shell.set_toast("Record steps first");
            return;
        }
        if self.recorder.is_active() {
            self.recorder.stop();
            self.shell.recording = false;
        }
        let app_str = self
            .cfg
            .app_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| self.host.status(&self.id).ok().and_then(|s| s["app_path"].as_str().filter(|a| !a.is_empty()).map(str::to_string)));
        let flow = self.recorder.build_flow(FlowMeta {
            app: app_str,
            framework: self.cfg.framework.clone(),
            platform: self.shell.platform.clone(),
            root_view: self.cfg.root_view.clone(),
            device: self.shell.device.clone(),
            appearance: if self.dark { Appearance::Dark } else { Appearance::Light },
        });
        let path = next_flow_path();
        match flow.save(&path) {
            Ok(()) => {
                let cmd = flow.to_cli_command(&path);
                eprintln!("saved flow to {}; run with: {cmd}", path.display());
                let _ = clipboard::write(&cmd);
                self.shell.set_toast(format!("Saved {}", path.display()));
            }
            Err(e) => {
                self.shell.set_toast(format!("Save failed: {e}"));
            }
        }
    }

    // --- snapshots and scripted input -------------------------------------------------------------------------

    /// Write a PNG of the clean phone scene (without the Dev Panel).
    fn snapshot(&mut self, path: &Path) -> Result<()> {
        let size = self.window.as_ref().ok_or_else(|| anyhow!("no window"))?.inner_size();
        let scale = f64::from(size.width.max(1)) / self.total_width();
        let presenter = self.presenter.as_mut().ok_or_else(|| anyhow!("no presenter"))?;
        let frame = self
            .host
            .with_frame(&self.id, |scene, fonts, _| presenter.snapshot(scene, fonts, scale))?
            .map_err(anyhow::Error::msg)?;
        std::fs::write(path, frame.encode_png().map_err(anyhow::Error::msg)?)?;
        eprintln!(
            "wrote {} ({}x{}, {})",
            path.display(),
            frame.width,
            frame.height,
            self.presenter.as_ref().map_or("none", Presenter::name)
        );
        Ok(())
    }

    fn resolve_target(&mut self, label: Option<&str>, x: Option<f64>, y: Option<f64>) -> Result<(f64, f64)> {
        if let Some(lbl) = label.filter(|s| !s.is_empty()) {
            let (_, tree) = self.host.inspect(&self.id)?;
            return onesim_render::resolve_label(&tree, lbl).map_err(|e| anyhow!("label {lbl:?}: {e}"));
        }
        match (x, y) {
            (Some(px), Some(py)) => Ok((px, py)),
            _ => bail!("missing target coordinates"),
        }
    }

    /// Run the next scripted step once the window is quiet. Returns when to wake for a pending `wait`.
    fn run_script(&mut self, el: &ActiveEventLoop, now: Instant) -> Option<Instant> {
        while self.drew && !self.sched.wants_frame() && self.presenter.is_some() {
            if let Some(t) = self.script_wait {
                if now < t {
                    return Some(t);
                }
                self.script_wait = None;
            }
            let Some(step) = self.script.pop_front() else {
                if std::mem::take(&mut self.replay_active) {
                    self.shell.status_badge = "Ready".into();
                    self.shell.set_toast("Replay passed");
                    self.sched.invalidate(Reason::Input);
                }
                return None;
            };
            if !self.replay_active {
                eprintln!("script: {step:?}");
            }
            let res: Result<()> = match step {
                Step::Wait(d) => {
                    self.script_wait = Some(now + d);
                    Ok(())
                }
                Step::Click(x, y) => {
                    self.pointer(PointerEvent::new(PointerKind::Click, x, y));
                    Ok(())
                }
                Step::ClickLabel { label, fallback } => {
                    let pt = self
                        .resolve_target(Some(&label), fallback.map(|p| p.0), fallback.map(|p| p.1))
                        .or_else(|e| fallback.ok_or(e));
                    match pt {
                        Ok((x, y)) => {
                            self.pointer(PointerEvent::new(PointerKind::Click, x, y));
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
                Step::DoubleClick { label, x, y } => self.resolve_target(label.as_deref(), x, y).map(|(px, py)| {
                    self.pointer(PointerEvent::new(PointerKind::DoubleClick, px, py));
                }),
                Step::LongPress { label, x, y } => self.resolve_target(label.as_deref(), x, y).map(|(px, py)| {
                    self.pointer(PointerEvent::new(PointerKind::LongPress, px, py));
                }),
                Step::Scroll(x, y, dx, dy) => {
                    self.pointer(PointerEvent::moved(PointerKind::Scroll, x, y, dx, dy));
                    Ok(())
                }
                Step::Drag(x, y, dx, dy) => {
                    let t0 = self.now_ms();
                    self.drag_at(DragPhase::Begin, (x, y), t0);
                    for i in 1..=6 {
                        let f = f64::from(i) / 6.0;
                        self.drag_at(DragPhase::Move, (x + dx * f, y + dy * f), t0 + 16.0 * f64::from(i));
                    }
                    self.drag_at(DragPhase::End, (x + dx, y + dy), t0 + 16.0 * 7.0);
                    Ok(())
                }
                Step::DragPhase(phase, x, y) => {
                    self.drag(phase, (x, y));
                    Ok(())
                }
                Step::Type(t) => {
                    self.key_event(KeyboardEvent::Text { text: t });
                    Ok(())
                }
                Step::Key(k) => {
                    self.key_event(KeyboardEvent::Key { key: k });
                    Ok(())
                }
                Step::Toggle => {
                    self.toggle_renderer();
                    Ok(())
                }
                Step::Dark => {
                    self.toggle_appearance();
                    Ok(())
                }
                Step::SetAppearance(a) => {
                    if self.dark != (a == Appearance::Dark) {
                        self.toggle_appearance();
                    }
                    Ok(())
                }
                Step::OpenUrl(url) => self.timed(|h, id| h.open_url(id, &url)).map_err(Into::into),
                Step::SetScenePhase(ph) => {
                    let r = self.timed(|h, id| h.set_scene_phase(id, ph)).map_err(Into::into);
                    if r.is_ok() {
                        self.shell.scene_phase = ph;
                    }
                    r
                }
                Step::AssertText(contains) => match self.host.inspect(&self.id) {
                    Ok((_, tree)) => {
                        let texts = collect_ui_texts(&tree);
                        if texts.iter().any(|t| t.contains(&contains)) {
                            Ok(())
                        } else {
                            Err(anyhow!("assert_text {contains:?} failed (visible: {texts:?})"))
                        }
                    }
                    Err(e) => Err(e.into()),
                },
                Step::AssertAbsent(text) => match self.host.inspect(&self.id) {
                    Ok((_, tree)) => {
                        let texts = collect_ui_texts(&tree);
                        if texts.iter().any(|t| t.contains(&text)) {
                            Err(anyhow!("assert_absent {text:?} failed"))
                        } else {
                            Ok(())
                        }
                    }
                    Err(e) => Err(e.into()),
                },
                Step::Panel => {
                    self.toggle_panel();
                    Ok(())
                }
                Step::Snap(p) => self.snapshot(&p),
                Step::Quit => {
                    el.exit();
                    Ok(())
                }
            };
            if let Err(e) = res {
                if self.replay_active {
                    self.script.clear();
                    self.replay_active = false;
                    self.shell.status_badge = "Test failed".into();
                    self.shell.push_error("replay".into(), e.to_string(), true);
                    self.sched.invalidate(Reason::Input);
                } else {
                    eprintln!("script step failed: {e:#}");
                }
            }
        }
        None
    }

    // --- drawing -----------------------------------------------------------------------------------------------

    fn redraw(&mut self) {
        let Some(win) = self.window.clone() else { return };
        let started = Instant::now();
        if self.hidden.is_some_and(|until| started < until) {
            return;
        }
        let os_initiated = !self.sched.wants_frame();
        self.flush_input();
        if self.sched.animating() {
            let dt = started.saturating_duration_since(self.last_tick).as_secs_f64().min(0.1);
            self.last_tick = started;
            match self.timed(|h, id| h.tick(id, dt)) {
                Ok(moving) => self.sched.set_animating(moving),
                Err(e) => {
                    log::debug!("tick: {e}");
                    self.sched.set_animating(false);
                }
            }
        }
        let size = win.inner_size();
        let scale = f64::from(size.width.max(1)) / self.total_width();
        let Some(presenter) = self.presenter.as_mut() else { return };
        let call = Instant::now();
        let need_overlay = self.shell.panel_open
            || self.shell.inspect_mode
            || !self.shell.errors.is_empty()
            || self.shell.redbox_open;
        let mut out = self.host.with_frame(&self.id, |scene, fonts, version| {
            let laid_out = call.elapsed();
            if need_overlay {
                let mut composed = scene.clone();
                self.shell.compose(&mut composed, fonts, self.vp);
                (laid_out, version, presenter.draw(&composed, fonts, scale, (size.width, size.height)))
            } else {
                (laid_out, version, presenter.draw(scene, fonts, scale, (size.width, size.height)))
            }
        });
        if out.is_err() && need_overlay {
            let fallback = self.host.with_fonts(|fonts| {
                let mut composed = self.shell.empty_scene(self.vp);
                self.shell.compose(&mut composed, fonts, self.vp);
                (call.elapsed(), 0u64, presenter.draw(&composed, fonts, scale, (size.width, size.height)))
            });
            out = Ok(fallback);
        }
        let (scene_t, version, result) = match out {
            Ok(v) => v,
            Err(e) => {
                // No tree (the guest died, or has not drawn yet): nothing to show; wait for the next one.
                log::debug!("frame: {e}");
                self.sched.drawn(started, 0);
                return;
            }
        };
        match result {
            Ok(d) => {
                self.surface_failures = 0;
                self.drew = true;
                if d.shown {
                    self.hidden = None;
                    self.sched.drawn(started, version);
                    if !self.sched.animating() && self.host.is_animating(&self.id) {
                        self.sched.set_animating(true);
                        self.last_tick = Instant::now();
                    }
                    let guest = std::mem::take(&mut self.guest);
                    self.stats.frame(
                        Frame { guest, scene: scene_t, list: d.list, exec: d.exec, present: d.present },
                        os_initiated,
                    );
                } else {
                    self.stats.skip();
                    self.sched.drawn(started, 0);
                    if d.occluded {
                        self.hidden = Some(Instant::now() + HIDDEN_POLL);
                    } else {
                        self.sched.invalidate(Reason::Renderer);
                    }
                }
            }
            Err(RenderError::SurfaceLost(m)) => {
                self.surface_failures += 1;
                if self.surface_failures >= SURFACE_RETRIES {
                    self.fall_back(format!("surface lost: {m}"));
                } else {
                    self.sched.invalidate(Reason::Renderer);
                }
            }
            Err(e) if presenter_is_gpu(&self.presenter) => self.fall_back(e.to_string()),
            Err(e) => {
                self.sched.drawn(started, version);
                eprintln!("render error: {e}");
            }
        }
    }
}

fn next_flow_path() -> PathBuf {
    let first = PathBuf::from("onesim-flow.json");
    if !first.exists() {
        return first;
    }
    for i in 1..1000 {
        let cand = PathBuf::from(format!("onesim-flow-{i}.json"));
        if !cand.exists() {
            return cand;
        }
    }
    first
}

/// `flow`, woken no later than `t`.
fn earlier(flow: ControlFlow, t: Instant) -> ControlFlow {
    match flow {
        ControlFlow::WaitUntil(f) => ControlFlow::WaitUntil(f.min(t)),
        _ => ControlFlow::WaitUntil(t),
    }
}

fn presenter_is_gpu(p: &Option<Presenter>) -> bool {
    p.as_ref().is_some_and(|p| p.name() == "gpu")
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let zoom = self.window_zoom(el.primary_monitor());
        let attrs = Window::default_attributes()
            .with_title(self.cfg.title.clone())
            .with_inner_size(LogicalSize::new(
                (self.total_width() * zoom).round(),
                (self.vp.1 * zoom).round(),
            ))
            .with_resizable(false);
        let win = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.fail(anyhow!("create window: {e}"));
                return el.exit();
            }
        };
        if let Some(hz) = win.current_monitor().and_then(|m| m.refresh_rate_millihertz()).filter(|h| *h > 0) {
            self.sched.set_interval(Duration::from_secs_f64(1000.0 / f64::from(hz)));
        }
        self.window = Some(win);
        self.install(self.cfg.pref != BackendPref::Cpu, None);
        if self.cfg.pref == BackendPref::Gpu {
            if let Some(r) = self.fallback.take() {
                self.fail(anyhow!("{r}"));
                el.exit();
            }
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, c: winit::event::StartCause) {
        let _ = c;
        self.stats.wake();
    }

    fn user_event(&mut self, _: &ActiveEventLoop, ev: UserEvent) {
        match ev {
            UserEvent::Tree(v) => {
                self.cached_tree = None;
                self.sched.invalidate(Reason::Tree(v));
            }
            UserEvent::Pasteboard(items) => {
                let text = items.join("\n");
                if self.cfg.clipboard && !text.is_empty() && clipboard::write(&text) {
                    self.clipboard = Some(text);
                }
            }
            UserEvent::Stopped(reason) => {
                if !std::mem::replace(&mut self.stopped, true) {
                    self.shell.status_badge = "Crashed".into();
                    if self.shell.errors.is_empty() {
                        self.shell.push_error("runtime".into(), format!("session stopped ({reason})"), true);
                    } else {
                        self.shell.redbox_open = true;
                    }
                    self.sched.invalidate(Reason::Input);
                    eprintln!("session stopped ({reason}); the window shows the last frame");
                }
            }
            UserEvent::Error { source, message, fatal } => {
                self.shell.push_error(source, message, fatal);
                self.sched.invalidate(Reason::Input);
            }
            UserEvent::Refreshed => {
                self.cached_tree = None;
                self.shell.clear_build_errors();
                self.shell.status_badge = "Ready".into();
                self.stopped = false;
                self.sched.invalidate(Reason::Input);
            }
            UserEvent::SourceChanged => {
                if self.shell.watch_enabled {
                    self.trigger_reload();
                }
            }
            UserEvent::ReloadBuilt(res) => {
                self.reloading = false;
                match res {
                    Ok(bin) => match self.timed(|h, id| h.apply_reload(id, bin)) {
                        Ok(()) => {
                            self.stopped = false;
                            self.cached_tree = None;
                            self.shell.clear_build_errors();
                            self.shell.redbox_open = false;
                            self.shell.status_badge = "Reloaded".into();
                        }
                        Err(e) => {
                            self.shell.push_error("reload".into(), e.message, true);
                            self.shell.status_badge = "Crashed".into();
                        }
                    },
                    Err(msg) => {
                        let _ = self.host.record_error(&self.id, "build", msg.clone());
                        self.shell.push_error("build".into(), msg, true);
                        self.shell.status_badge = "Build err".into();
                    }
                }
                self.sched.invalidate(Reason::Input);
                if std::mem::take(&mut self.reload_queued) && self.shell.watch_enabled {
                    self.trigger_reload();
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Focused(true) => self.sync_clipboard_in(),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Resized(s) => {
                if let Some(p) = &mut self.presenter {
                    p.resize(s.width, s.height);
                }
                self.sched.invalidate(Reason::Resize);
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(hz) = self
                    .window
                    .as_ref()
                    .and_then(|w| w.current_monitor())
                    .and_then(|m| m.refresh_rate_millihertz())
                    .filter(|h| *h > 0)
                {
                    self.sched.set_interval(Duration::from_secs_f64(1000.0 / f64::from(hz)));
                }
                self.sched.invalidate(Reason::Resize);
            }
            WindowEvent::Occluded(o) => {
                self.occluded = o;
                if !o {
                    self.hidden = None;
                    self.sched.invalidate(Reason::Resize);
                }
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => self.cursor_moved(position),
            WindowEvent::CursorLeft { .. } => {
                if self.shell.inspect_mode && self.shell.hovered_node.take().is_some() {
                    self.sched.invalidate(Reason::Input);
                }
                if !self.cfg.rn {
                    self.pointer(PointerEvent::new(PointerKind::Hover, -1.0, -1.0));
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => self.mouse(state),
            WindowEvent::MouseWheel { delta, .. } => self.wheel(delta),
            WindowEvent::KeyboardInput { event, .. } => self.key(&event),
            _ => {}
        }
        if self.fatal.is_some() {
            el.exit();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let mut flow = ControlFlow::Wait;
        let had_toast = self.shell.toast.is_some();
        if let Some(t) = self.shell.expire_toast(now) {
            flow = earlier(flow, t);
        } else if had_toast {
            self.sched.invalidate(Reason::Input);
        }
        if let Some(t) = self.hidden {
            if now >= t {
                self.hidden = None;
                self.sched.invalidate(Reason::Renderer);
            } else {
                flow = earlier(flow, t);
            }
        }
        if let Some(t) = self.run_script(el, now) {
            flow = earlier(flow, t);
        }
        if !self.occluded && self.hidden.is_none() && self.presenter.is_some() {
            match self.sched.poll(now) {
                Poll::Draw => {
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
                Poll::WaitUntil(t) => flow = earlier(flow, t),
                Poll::Idle => {}
            }
        }
        if self.cfg.stats {
            if now >= self.next_stats {
                let backend = self.presenter.as_ref().map_or("none", Presenter::name);
                eprintln!("{}", self.stats.report(backend));
                self.next_stats = now + Duration::from_secs(1);
            }
            flow = earlier(flow, self.next_stats);
        }
        el.set_control_flow(flow);
    }
}

impl App {
    /// Hands the host clipboard's text to a SwiftUI app's pasteboard when it changed (other frameworks: no-op).
    fn sync_clipboard_in(&mut self) {
        if !self.cfg.clipboard {
            return;
        }
        let Some(text) = clipboard::read() else { return };
        if self.clipboard.as_deref() != Some(text.as_str())
            && self.host.set_pasteboard(&self.id, vec![text.clone()]).is_ok()
        {
            self.clipboard = Some(text);
        }
    }
}
