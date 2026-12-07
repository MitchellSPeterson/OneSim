//! One guest OS process and everything we know about it.

use crate::events::EventLog;
use crate::process::{build_app, is_prebuilt, onesim_home, signal, SIGCONT, SIGSTOP};
use onesim_frame::{Awaiting, Diagnostic, Dirty, EnvChange, Environment, FrameLoop, Framework, Input, Step};
use onesim_protocol::{
    ApiError, Appearance, CreateSessionParams, ErrorCode, GeoBox, GuestMessage, HostMessage, ScenePhase, SessionError, ViewNode,
};
use onesim_render::rn_input::{focus_change, Out, Wait};
pub use onesim_render::{device, Device, DEFAULT_DEVICE, DEVICES};
use onesim_render::{Effect, Fonts};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const LAUNCH_TIMEOUT: Duration = Duration::from_secs(30);
pub const BUILD_TIMEOUT: Duration = Duration::from_secs(300);
pub const ACTION_TIMEOUT: Duration = Duration::from_secs(2);
const SETTLE_TAIL: Duration = Duration::from_millis(800);
const MAX_ERRORS: usize = 1000;
/// Guest stderr lines kept (oldest evicted), separate from `errors` so a chatty guest can't starve real errors.
const MAX_LOG_LINES: usize = 500;
/// Trees kept for the Frame Loop between API calls. Each reaches the animator; past this many (nobody is looking,
/// and the guest keeps committing) the oldest are dropped, so an idle session's memory stays bounded.
const MAX_PENDING_TREES: usize = 64;

/// Guest messages waiting for the Frame Loop, in arrival order: trees and `schedule`s. A tree arriving after a tick and
/// before the Guest's `schedule` must reach the loop before the `schedule` that answers the tick.
#[derive(Default)]
struct Inbox(VecDeque<GuestMessage>);

impl Inbox {
    fn push(&mut self, m: GuestMessage) {
        let q = &mut self.0;
        match m {
            // Only the newest of `schedule`s in a row matters (each one replaces the deadline before it).
            GuestMessage::Schedule { .. } if matches!(q.back(), Some(GuestMessage::Schedule { .. })) => *q.back_mut().unwrap() = m,
            GuestMessage::Tree { .. } if q.iter().filter(|m| matches!(m, GuestMessage::Tree { .. })).count() >= MAX_PENDING_TREES => {
                let oldest = q.iter().position(|m| matches!(m, GuestMessage::Tree { .. })).expect("full of trees");
                q.remove(oldest);
                q.push_back(m);
            }
            m => q.push_back(m),
        }
    }

    fn take(&mut self) -> VecDeque<GuestMessage> {
        std::mem::take(&mut self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Created,
    Starting,
    Running,
    Paused,
    Stopping,
    Stopped,
    Failed,
    Crashed,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Created => "created",
            State::Starting => "starting",
            State::Running => "running",
            State::Paused => "paused",
            State::Stopping => "stopping",
            State::Stopped => "stopped",
            State::Failed => "failed",
            State::Crashed => "crashed",
        }
    }
}

/// State shared with the guest reader threads.
struct Inner {
    /// Trees and `schedule`s received but not yet handed to the Frame Loop.
    inbox: Inbox,
    /// Version of the newest tree received.
    tree_version: Option<u64>,
    /// Number of trees received; lets waiters detect "a new tree arrived".
    generation: u64,
    errors: Vec<SessionError>,
    /// Deduplication set for `report_once` `(origin, message)` pairs.
    reported: HashSet<(String, String)>,
    /// Last `MAX_LOG_LINES` guest stderr lines (reported by `get_errors` with source `stderr`).
    logs: VecDeque<SessionError>,
    state: State,
    exited: bool,
    /// When the last tree or guest request arrived (settling).
    last_event: Option<Instant>,
    /// React Native `focus_request` / `scroll_to` messages not yet applied by the host.
    requests: Vec<GuestMessage>,
    /// React Native: the guest (re)started (`hello`); the next layout pass resends every frame.
    restarted: bool,
    /// React Native native-module inventory (`modules` message), once the guest has sent it.
    modules: Option<Value>,
    /// The next tree is the first after load/reload: it raises `runtime.ready`.
    ready_pending: bool,
    /// The host is stopping the guest on purpose (its exit is not a crash).
    stopping: bool,
    stopped_emitted: bool,
    /// Bumped on every `schedule` message: a wait for the answer to a `tick` ends on it.
    schedule_gen: u64,
    swift_input_answer: Option<(u64, bool)>,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            inbox: Inbox::default(),
            tree_version: None,
            generation: 0,
            errors: Vec::new(),
            reported: HashSet::new(),
            logs: VecDeque::new(),
            state: State::Created,
            exited: false,
            last_event: None,
            requests: Vec::new(),
            restarted: false,
            modules: None,
            ready_pending: true,
            stopping: false,
            stopped_emitted: false,
            schedule_gen: 0,
            swift_input_answer: None,
        }
    }
}

struct Shared {
    inner: Mutex<Inner>,
    cv: Condvar,
    log: Arc<EventLog>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn new(log: Arc<EventLog>) -> Self {
        Self { inner: Mutex::new(Inner::default()), cv: Condvar::new(), log }
    }

    /// Wait on the condvar for one wakeup or `timeout`.
    fn wait<'a>(&self, g: MutexGuard<'a, Inner>, timeout: Duration) -> MutexGuard<'a, Inner> {
        self.cv.wait_timeout(g, timeout).unwrap_or_else(|e| e.into_inner()).0
    }

    /// Wait until `generation` moves past `before` (a new tree), the guest exits, or `timeout`.
    /// Returns the guard; callers compare `g.generation` to `before`.
    fn wait_generation<'a>(&self, g: MutexGuard<'a, Inner>, before: u64, timeout: Duration) -> MutexGuard<'a, Inner> {
        self.wait_while(g, timeout, |i| i.generation == before)
    }

    /// Wait while `pending` holds, until the guest exits or `timeout`.
    fn wait_while<'a>(&self, g: MutexGuard<'a, Inner>, timeout: Duration, pending: impl Fn(&Inner) -> bool) -> MutexGuard<'a, Inner> {
        self.cv.wait_timeout_while(g, timeout, |i| pending(i) && !i.exited).unwrap_or_else(|e| e.into_inner()).0
    }

    fn push_error(&self, source: &str, message: String) {
        let mut g = self.lock();
        if source == "stderr" {
            if g.logs.len() == MAX_LOG_LINES {
                g.logs.pop_front();
            }
            g.logs.push_back(SessionError { message, source: source.into() });
        } else if g.errors.len() < MAX_ERRORS {
            g.errors.push(SessionError { message: message.clone(), source: source.into() });
            drop(g);
            self.log.emit("runtime.error", json!({"message": message, "source": source}));
        }
    }

    /// `runtime.stopped`, at most once per session.
    fn stopped(&self, reason: &str) {
        let mut g = self.lock();
        if !std::mem::replace(&mut g.stopped_emitted, true) {
            drop(g);
            self.log.emit("runtime.stopped", json!({"reason": reason}));
        }
    }
}

pub struct Session {
    pub id: String,
    pub params: CreateSessionParams,
    /// SwiftUI scene phase (`Host::set_scene_phase`); `active` from launch.
    pub scene_phase: ScenePhase,
    /// Tree, environment, interaction, animation and the scene caches (`onesim-frame`).
    pub frame: FrameLoop,
    /// SwiftUI: last `scroll_position` target sent per scroll-node id.
    pub sent_positions: BTreeMap<String, Option<String>>,
    /// SwiftUI: last `geometry` box sent per reader id, so a stable frame is not sent again.
    pub sent_geometry: BTreeMap<String, GeoBox>,
    /// Compose measurement callbacks already delivered to this guest.
    pub sent_text_layouts: Vec<onesim_protocol::ComposeTextLayout>,
    /// React Native: `false` (live viewers, set per call by the v2 API) skips every wait for the guest:
    /// inputs return once sent and snapshots take one layout pass; later trees come as `render.updated`.
    pub settle: bool,
    /// When the host last wrote to the guest: its reaction (new trees) is due within the quiet window.
    last_sent: Instant,
    swift_input_sequence: u64,
    child: Option<Child>,
    /// Shared with the stdout reader, which answers the guest's `request`s.
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    /// The host's fonts (answering `text.render`).
    fonts: Arc<Mutex<Option<onesim_render::Fonts>>>,
    shared: Arc<Shared>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(c) = &mut self.child {
            signal(c, SIGCONT);
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// One line to the guest's stdin (shared by the API thread and the stdout reader).
fn write_line(stdin: &Mutex<Option<ChildStdin>>, line: &str) -> Result<(), ApiError> {
    let mut g = stdin.lock().unwrap_or_else(|e| e.into_inner());
    let w = g.as_mut().ok_or_else(|| err(ErrorCode::InvalidState, "guest not running"))?;
    w.write_all(line.as_bytes()).and_then(|_| w.flush()).map_err(|e| err(ErrorCode::RuntimeError, format!("guest pipe closed: {e}")))
}

fn err(code: ErrorCode, msg: impl Into<String>) -> ApiError {
    ApiError::new(code, msg)
}

impl Session {
    pub fn new(id: String, p: CreateSessionParams, log: Arc<EventLog>, fonts: Arc<Mutex<Option<onesim_render::Fonts>>>) -> Self {
        let dev = *device(p.device.as_deref().unwrap_or(DEFAULT_DEVICE)).expect("device validated by create_session");
        let env = Environment {
            device: dev,
            viewport: p.viewport.unwrap_or(dev.viewport),
            scale: p.scale.unwrap_or(dev.scale),
            appearance: p.appearance.unwrap_or(Appearance::Light),
            dynamic_type: p.dynamic_type_size.unwrap_or_default(),
            ios: p.os_version.unwrap_or_default(),
        };
        let framework = Framework::from_name(&p.framework).expect("framework validated by create_session");
        Self {
            id,
            scene_phase: ScenePhase::Active,
            frame: FrameLoop::new(framework, env),
            sent_positions: BTreeMap::new(),
            sent_geometry: BTreeMap::new(),
            sent_text_layouts: Vec::new(),
            settle: true,
            last_sent: Instant::now(),
            swift_input_sequence: 0,
            params: p,
            child: None,
            stdin: Arc::new(Mutex::new(None)),
            fonts,
            shared: Arc::new(Shared::new(log)),
        }
    }

    /// What the scene is laid out for.
    pub fn env(&self) -> &Environment {
        self.frame.view().env
    }

    /// Apply `input` to the Frame Loop with the host's fonts (held only for the call).
    pub fn feed(&mut self, input: Input) -> Result<Step, onesim_frame::Refused> {
        let mut g = self.fonts.lock().unwrap_or_else(|e| e.into_inner());
        self.frame.handle(input, g.get_or_insert_with(Fonts::new))
    }

    /// Hand what the guest sent since the last call (trees, `schedule`s) to the Frame Loop in arrival order, and deliver
    /// what that released.
    pub fn drain(&mut self) -> Result<(), ApiError> {
        let step = self.feed_inbox();
        self.deliver(step)
    }

    fn feed_inbox(&mut self) -> Step {
        let inbox = self.shared.lock().inbox.take();
        let mut step = Step::default();
        for message in inbox {
            match self.feed(Input::Guest { message }) {
                Ok(s) => step.merge(s),
                Err(e) => self.report_once("host", e.to_string()),
            }
        }
        step
    }

    /// Feed `input` and deliver what it produced. A refusal is the caller's bad request.
    pub fn apply(&mut self, input: Input) -> Result<(), ApiError> {
        self.drain()?;
        let step = self.feed(input).map_err(|e| err(ErrorCode::BadRequest, e.to_string()))?;
        self.deliver(step)
    }

    /// Bring the presented scene up to date: new trees, then whatever layout or animation frame is due.
    pub fn refresh(&mut self) -> Result<(), ApiError> {
        self.drain()?;
        let diagnostics = {
            let mut g = self.fonts.lock().unwrap_or_else(|e| e.into_inner());
            self.frame.refresh(g.get_or_insert_with(Fonts::new));
            self.frame.take_diagnostics()
        };
        self.report(&diagnostics);
        Ok(())
    }

    /// Mark the scene out of date after an interaction change.
    pub fn invalidate_scene(&mut self) {
        self.frame.invalidate(Dirty::Layout);
    }

    /// Change the environment; a running guest hears about it and gets `ACTION_TIMEOUT` to re-render.
    pub fn set_env(&mut self, change: EnvChange) -> Result<(), ApiError> {
        self.apply(Input::Env { change })
    }

    /// Send a Frame Loop step's messages and wait for each reply it asks for, giving up after `ACTION_TIMEOUT`: a tree
    /// for most, the guest's `schedule` for a tick. A paused guest (stopped by a signal) gets its messages when it resumes
    /// and is not waited for; a guest that is not there hears nothing (it reads the environment when it launches).
    pub fn deliver(&mut self, mut step: Step) -> Result<(), ApiError> {
        loop {
            self.report(&step.diagnostics);
            let state = self.state();
            let (generation, schedules) = {
                let g = self.shared.lock();
                (g.generation, g.schedule_gen)
            };
            if matches!(state, State::Running | State::Paused) {
                for m in &step.send {
                    self.send(m)?;
                }
            }
            let Some(awaiting) = step.awaiting else { return Ok(()) };
            if state == State::Running {
                let g = self.shared.lock();
                drop(match awaiting {
                    Awaiting::TickSchedule => self.shared.wait_while(g, ACTION_TIMEOUT, |i| i.schedule_gen == schedules),
                    Awaiting::EnvironmentReply | Awaiting::ActionReply => self.shared.wait_generation(g, generation, ACTION_TIMEOUT),
                });
            }
            let mut next = self.feed_inbox();
            if self.frame.view().awaiting.is_some() {
                next.merge(self.feed(Input::NoReply).expect("NoReply is never refused"));
            }
            step = next;
        }
    }

    fn report(&self, diagnostics: &[Diagnostic]) {
        for d in diagnostics {
            self.report_once("host", d.message());
        }
    }

    pub fn is_rn(&self) -> bool {
        self.params.framework == "react-native"
    }

    pub fn is_swiftui(&self) -> bool {
        self.params.framework == "swiftui"
    }

    pub fn os_version(&self) -> &'static str {
        let env = self.env();
        if env.device.android { "17" } else { env.ios.name() }
    }

    /// Jetpack Compose on Android (protocol section K).
    pub fn is_compose(&self) -> bool {
        self.params.framework == "compose"
    }

    /// Current state (single source of truth in `Inner`).
    pub fn state(&self) -> State {
        self.shared.lock().state
    }

    pub fn log(&self) -> Arc<EventLog> {
        self.shared.log.clone()
    }

    /// Version of the newest tree the guest sent.
    pub fn tree_version(&self) -> Option<u64> {
        self.shared.lock().tree_version
    }

    pub fn modules(&self) -> Option<Value> {
        self.shared.lock().modules.clone()
    }

    /// The tree the Frame Loop laid out last (call `refresh` first for the newest).
    pub fn tree(&self) -> Option<(u64, Arc<ViewNode>)> {
        self.frame.view().tree.map(|t| (t.version, t.root.clone()))
    }

    /// Record a host-side error once per distinct `(origin, message)` atomically.
    pub fn report_once(&self, origin: &str, message: String) {
        let mut g = self.shared.lock();
        if g.errors.len() < MAX_ERRORS && g.reported.insert((origin.to_string(), message.clone())) {
            g.errors.push(SessionError { message: message.clone(), source: origin.into() });
            drop(g);
            self.shared.log.emit("runtime.error", json!({"message": message, "source": origin}));
        }
    }

    pub fn errors(&self) -> Vec<SessionError> {
        let g = self.shared.lock();
        g.errors.iter().chain(&g.logs).cloned().collect()
    }

    pub fn require_running(&self) -> Result<(), ApiError> {
        match self.state() {
            State::Running => Ok(()),
            s => Err(err(ErrorCode::InvalidState, format!("session {} is {}", self.id, s.as_str()))),
        }
    }

    /// Touches and keys reach only an app in front: running and, for SwiftUI, in the `active` scene phase.
    pub fn require_input(&self) -> Result<(), ApiError> {
        self.require_running()?;
        if self.scene_phase != ScenePhase::Active {
            return Err(err(ErrorCode::InvalidState, format!("the app is {} and gets no input; set the scene phase to active first", self.scene_phase.as_str())));
        }
        Ok(())
    }

    fn fail(&mut self, e: ApiError) -> ApiError {
        self.shared.push_error("host", e.message.clone());
        self.shared.lock().state = State::Failed;
        self.kill();
        self.shared.stopped("failed");
        e
    }

    fn kill(&mut self) {
        self.shared.lock().stopping = true;
        *self.stdin.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(mut c) = self.child.take() {
            signal(&c, SIGCONT);
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    /// Build (unless prebuilt), spawn the guest and block until its first tree.
    pub fn start(&mut self) -> Result<(), ApiError> {
        {
            let mut g = self.shared.lock();
            if g.state != State::Created {
                return Err(err(ErrorCode::InvalidState, format!("session {} is {}", self.id, g.state.as_str())));
            }
            g.state = State::Starting;
        }
        self.scene_phase = ScenePhase::Active;
        let cmd = if self.is_rn() && !self.params.prebuilt {
            // No build step: node runs the Expo/Metro bundle (frameworks/react-native/guest/host.js).
            let mut c = Command::new("node");
            c.arg(onesim_home().join("frameworks/react-native/guest/host.js"))
                .env("SIMCORE_METRO_URL", self.params.metro_url.as_deref().unwrap_or("http://localhost:8081"));
            match &self.params.launch_url {
                Some(u) => c.env("SIMCORE_LAUNCH_URL", u),
                None => c.env_remove("SIMCORE_LAUNCH_URL"),
            };
            c
        } else if is_prebuilt(&self.params) {
            Command::new(&self.params.app_path)
        } else {
            let sh = self.shared.clone();
            let bin = build_app(&self.id, &self.params, self.is_compose(), BUILD_TIMEOUT, |log| {
                sh.push_error("build", log);
            })
            .map_err(|e| self.fail(e))?;
            Command::new(bin)
        };
        self.spawn(cmd).map_err(|e| self.fail(e))?;
        let deadline = Instant::now() + LAUNCH_TIMEOUT;
        let mut g = self.shared.lock();
        while g.tree_version.is_none() && !g.exited {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                drop(g);
                return Err(self.fail(err(ErrorCode::Timeout, "guest produced no tree within 30s")));
            }
            g = self.shared.wait(g, left);
        }
        if g.tree_version.is_none() {
            let tail = g.errors.iter().chain(&g.logs).rev().take(5).map(|e| e.message.as_str()).collect::<Vec<_>>().join("\n");
            drop(g);
            return Err(self.fail(err(ErrorCode::RuntimeError, format!("guest exited before first tree\n{tail}"))));
        }
        g.state = if g.exited { State::Crashed } else { State::Running };
        drop(g);
        Ok(())
    }

    fn spawn(&mut self, mut cmd: Command) -> Result<(), ApiError> {
        let what = cmd.get_program().to_string_lossy().into_owned();
        let env = *self.env();
        if env.device.android {
            cmd.env_remove("SIMCORE_OS_BUILD");
        } else {
            cmd.env("SIMCORE_OS_BUILD", env.ios.build());
        }
        match &self.params.pasteboard {
            Some(pb) => cmd.env("SIMCORE_PASTEBOARD", pb),
            None => cmd.env_remove("SIMCORE_PASTEBOARD"),
        };
        let mut child = cmd
            .env("SIMCORE_SESSION_ID", &self.id)
            .env("SIMCORE_VIEWPORT", format!("{}x{}", env.viewport.width, env.viewport.height))
            .env("SIMCORE_DYNAMIC_TYPE", env.dynamic_type.name())
            .env("SIMCORE_OS_VERSION", self.os_version())
            .env("SIMCORE_DEVICE", env.device.name)
            .env("SIMCORE_APPEARANCE", if env.appearance == Appearance::Dark { "dark" } else { "light" })
            .env("SIMCORE_PLATFORM", &self.params.platform)
            .env("SIMCORE_SCALE", env.scale.to_string())
            .env("SIMCORE_INSETS", format!("{},{}", env.device.safe_top, env.device.safe_bottom))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| err(ErrorCode::RuntimeError, format!("cannot launch {what}: {e}")))?;
        *self.stdin.lock().unwrap_or_else(|e| e.into_inner()) = child.stdin.take();
        let (stdout, stderr) = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
        self.child = Some(child);

        let sh = self.shared.clone();
        let (fonts, stdin) = (self.fonts.clone(), self.stdin.clone());
        let compose = self.is_compose();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                match serde_json::from_str::<GuestMessage>(&line) {
                    Ok(m @ GuestMessage::Tree { version, .. }) => {
                        let mut g = sh.lock();
                        g.inbox.push(m);
                        g.tree_version = Some(version);
                        g.generation += 1;
                        g.last_event = Some(Instant::now());
                        let first = std::mem::replace(&mut g.ready_pending, false);
                        sh.cv.notify_all();
                        drop(g);
                        if first {
                            sh.log.emit("runtime.ready", json!({"treeVersion": version}));
                        }
                        sh.log.render_updated(version);
                    }
                    Ok(m @ (GuestMessage::FocusRequest { .. } | GuestMessage::ScrollTo { .. } | GuestMessage::ScrollToId { .. } | GuestMessage::JsResponder { .. } | GuestMessage::TouchAnswer { .. })) => {
                        let mut g = sh.lock();
                        g.requests.push(m);
                        g.last_event = Some(Instant::now());
                        sh.cv.notify_all();
                    }
                    Ok(GuestMessage::SwiftInputAnswer { sequence, handled }) => {
                        sh.lock().swift_input_answer = Some((sequence, handled));
                        sh.cv.notify_all();
                    }
                    Ok(m @ GuestMessage::Schedule { .. }) => {
                        let mut g = sh.lock();
                        g.inbox.push(m);
                        g.schedule_gen += 1;
                        g.last_event = Some(Instant::now());
                        sh.cv.notify_all();
                    }
                    Ok(GuestMessage::Error { message }) => sh.push_error("guest", message),
                    Ok(GuestMessage::MeasureText { id, request }) => {
                        if !compose {
                            sh.push_error("host", "measure_text requires a Compose guest".into());
                            continue;
                        }
                        let result = {
                            let mut fonts = fonts.lock().unwrap_or_else(|e| e.into_inner());
                            onesim_render::layout::compose::measure_text(
                                *request, fonts.get_or_insert_with(onesim_render::Fonts::new),
                            )
                        };
                        let mut line = serde_json::to_string(&HostMessage::TextMeasurement { id, result }).expect("serialize");
                        line.push('\n');
                        if let Err(e) = write_line(&stdin, &line) {
                            sh.push_error("host", e.message);
                        }
                    }
                    Ok(GuestMessage::Hello { protocol }) if protocol != onesim_protocol::PROTOCOL_VERSION => {
                        sh.push_error("guest", format!("unexpected guest protocol version {protocol}"))
                    }
                    Ok(GuestMessage::Hello { .. }) => sh.lock().restarted = true,
                    Ok(GuestMessage::Modules { modules }) => sh.lock().modules = Some(modules),
                    // Answered here, off the API thread: the guest awaits it while the host may be waiting for a tree.
                    Ok(GuestMessage::Request { id, method, params }) => {
                        let answer = {
                            let mut g = fonts.lock().unwrap_or_else(|e| e.into_inner());
                            onesim_render::guest_request::handle(g.get_or_insert_with(onesim_render::Fonts::new), &method, &params)
                        };
                        let (result, error) = match answer { Ok(v) => (Some(v), None), Err(e) => (None, Some(e)) };
                        let mut line = serde_json::to_string(&HostMessage::Response { id, result, error }).expect("serialize");
                        line.push('\n');
                        if let Err(e) = write_line(&stdin, &line) {
                            log::debug!("response {id}: {}", e.message);
                        }
                    }
                    Ok(GuestMessage::Pasteboard { items }) => sh.log.emit("pasteboard.changed", json!({"items": items})),
                    Ok(GuestMessage::Event { name, detail }) => match name.as_str() {
                        "bundle.loaded" | "bundle.reloaded" | "bundle.error" | "refresh.applied" | "navigation.changed" | "user_activity.changed"
                        | "module.unsupported" | "module.called" => sh.log.emit(&name, detail),
                        _ => log::debug!("guest event {name}: {detail}"),
                    },
                    Err(e) => sh.push_error("host", format!("bad guest message ({e}): {line}")),
                }
            }
            let mut g = sh.lock();
            g.exited = true;
            let crashed = !g.stopping && g.tree_version.is_some(); // no tree yet: `start` reports it as failed
            if crashed && g.state == State::Running {
                g.state = State::Crashed;
            }
            sh.cv.notify_all();
            drop(g);
            if crashed {
                sh.stopped("crashed");
            }
        });
        let sh = self.shared.clone();
        let id = self.id.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                log::debug!("[{id}] guest stderr: {line}");
                sh.push_error("stderr", line);
            }
        });
        Ok(())
    }

    pub fn send(&mut self, msg: &HostMessage) -> Result<(), ApiError> {
        self.last_sent = Instant::now();
        let mut line = serde_json::to_string(msg).expect("serialize");
        line.push('\n');
        write_line(&self.stdin, &line)
    }

    /// React Native: send the frames that changed since the last `layout` message (final frames, never
    /// mid-animation ones). Returns whether a `layout` message went out.
    pub fn sync_layout(&mut self) -> bool {
        if self.state() != State::Running {
            return false;
        }
        if std::mem::take(&mut self.shared.lock().restarted) {
            let _ = self.feed(Input::GuestRestarted);
        }
        self.frame.rn_layout().is_some_and(|m| self.send(&m).is_ok())
    }

    pub fn generation(&self) -> u64 {
        self.shared.lock().generation
    }

    /// Guest `focus_request` / `scroll_to` messages since the last call.
    pub fn take_requests(&self) -> Vec<GuestMessage> {
        std::mem::take(&mut self.shared.lock().requests)
    }

    pub fn send_swift_input(&mut self, event: onesim_protocol::SwiftInputEvent) -> Result<bool, ApiError> {
        self.swift_input_sequence += 1;
        let sequence = self.swift_input_sequence;
        self.send(&HostMessage::SwiftInput { sequence, event })?;
        let g = self.shared.cv.wait_timeout_while(self.shared.lock(), ACTION_TIMEOUT, |i| {
            !i.exited && i.swift_input_answer.is_none_or(|(answer, _)| answer != sequence)
        }).unwrap_or_else(|e| e.into_inner()).0;
        match g.swift_input_answer {
            Some((answer, handled)) if answer == sequence => Ok(handled),
            _ => Err(err(ErrorCode::RuntimeError, "SwiftUI guest did not acknowledge input")),
        }
    }

    /// Block until nothing has arrived from (or been sent to) the guest for `quiet`, at most `max`.
    /// React Native commits UI in several trees (state updates, FlatList batches, onLayout reactions),
    /// so a snapshot is only meaningful once they stop.
    pub fn wait_quiet(&self, quiet: Duration, max: Duration) {
        let limit = Instant::now() + max;
        let mut g = self.shared.lock();
        loop {
            let last = g.last_event.map_or(self.last_sent, |t| t.max(self.last_sent));
            let now = Instant::now();
            let left = (last + quiet).saturating_duration_since(now).min(limit.saturating_duration_since(now));
            if left.is_zero() || g.exited {
                return;
            }
            g = self.shared.wait(g, left);
        }
    }

    /// React Native: tell the guest the focused text input changed from `before` to the current focus.
    pub fn sync_focus(&mut self, before: Option<String>) -> Result<(), ApiError> {
        let keyboard = self.keyboard_height();
        let out = focus_change(self.frame.parts().inter, before, keyboard);
        self.send_out(out)
    }

    /// React Native: height of the software keyboard while shown.
    pub fn keyboard_height(&self) -> f64 {
        let env = self.env();
        onesim_render::look::keyboard_height(&env.device, env.ios)
    }

    /// React Native: deliver messages from `onesim_render::rn_input` in order, waiting as each says.
    pub fn send_out(&mut self, out: Vec<Out>) -> Result<(), ApiError> {
        for o in out {
            match o {
                Out::Send(m, Wait::None) => self.send(&m)?,
                Out::Send(m, Wait::Settle) => drop(self.send_and_settle(&m)?),
                Out::Effect(e) => self.send_effect(e)?,
            }
        }
        Ok(())
    }

    /// Deliver an interaction effect to the guest (no-op for `None`/`Redraw`).
    pub fn send_effect(&mut self, e: Effect) -> Result<(), ApiError> {
        match e {
            Effect::Action { id, version } => {
                let m = HostMessage::Action { id, version };
                if self.is_rn() && !self.settle { self.send(&m) } else { self.send_and_wait_tree(&m).map(drop) }
            }
            Effect::TextInput { field, version, text } => {
                let m = HostMessage::TextInput { field, version, text };
                if self.is_rn() { self.send_and_settle(&m).map(drop) } else { self.send_and_wait_tree(&m).map(drop) }
            }
            Effect::TextClick { id, version, offset } => {
                self.send_and_wait_tree(&HostMessage::TextClick { id, version, offset }).map(drop)
            }
            // The guest answers every touch event with a tree. A whole synthesized gesture waits for the trees to stop.
            Effect::Gesture(touches) => {
                let n = touches.len();
                for (i, t) in touches.into_iter().enumerate() {
                    let m = HostMessage::Gesture(t);
                    if i + 1 < n {
                        self.send(&m)?;
                    } else if n > 1 {
                        self.send_and_settle(&m)?;
                    } else {
                        self.send_and_wait_tree(&m)?;
                    }
                }
                Ok(())
            }
            // Each back event is answered with a tree; a whole swipe waits for the trees to stop (the guest animates).
            Effect::Back(events) => {
                let n = events.len();
                for (i, e) in events.into_iter().enumerate() {
                    let ends = matches!(e.phase, onesim_protocol::BackPhase::Commit | onesim_protocol::BackPhase::Cancel);
                    let m = HostMessage::Back(e);
                    if i + 1 < n {
                        self.send(&m)?;
                    } else if n > 1 || ends {
                        self.send_and_settle(&m)?;
                    } else {
                        self.send_and_wait_tree(&m)?;
                    }
                }
                Ok(())
            }
            Effect::None | Effect::Redraw => Ok(()),
        }
    }

    /// Send `msg`, then wait up to `ACTION_TIMEOUT` for the guest's next tree.
    /// Returns whether a new tree arrived.
    pub fn send_and_wait_tree(&mut self, msg: &HostMessage) -> Result<bool, ApiError> {
        let before = self.shared.lock().generation;
        self.send(msg)?;
        let g = self.shared.wait_generation(self.shared.lock(), before, ACTION_TIMEOUT);
        Ok(g.generation != before)
    }

    /// Like `send_and_wait_tree`, then keeps waiting while trees keep coming (quiet for 200 ms, capped
    /// at `ACTION_TIMEOUT`). React Native commits a press in several trees: the state update, then
    /// Pressability's delayed `pressOut` (130 ms minimum press duration), so the first tree is not final.
    pub fn send_and_settle(&mut self, msg: &HostMessage) -> Result<bool, ApiError> {
        if !self.settle {
            self.send(msg)?;
            return Ok(false);
        }
        let changed = self.send_and_wait_tree(msg)?;
        // Trees may keep coming (an endless animation): the tail after the first tree is bounded, long
        // enough for a 350 ms navigation transition and Pressability's delayed `pressOut`.
        let deadline = Instant::now() + SETTLE_TAIL;
        let mut g = self.shared.lock();
        loop {
            let seen = g.generation;
            let left = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(200));
            if left.is_zero() || g.exited {
                break;
            }
            g = self.shared.wait_generation(g, seen, left);
            if g.generation == seen {
                break;
            }
        }
        Ok(changed)
    }

    /// Full JS reload (React Native): returns once the reloaded app submits its first tree.
    pub fn reload(&mut self) -> Result<(), ApiError> {
        self.require_running()?;
        let before = {
            let mut g = self.shared.lock();
            g.ready_pending = true;
            g.generation
        };
        self.send(&HostMessage::Reload)?;
        let g = self.shared.wait_generation(self.shared.lock(), before, LAUNCH_TIMEOUT);
        if g.generation == before {
            return Err(err(ErrorCode::Timeout, "no tree after reload"));
        }
        Ok(())
    }

    /// Suspend the guest process (SIGSTOP, or NtSuspendProcess on Windows). Input and reload are refused until `resume`.
    pub fn pause(&mut self) -> Result<(), ApiError> {
        self.require_running()?;
        let c = self.child.as_ref().ok_or_else(|| err(ErrorCode::InvalidState, "guest not running"))?;
        if !signal(c, SIGSTOP) {
            return Err(err(ErrorCode::RuntimeError, "cannot suspend the guest process"));
        }
        self.shared.lock().state = State::Paused;
        self.shared.log.emit("runtime.paused", json!({}));
        Ok(())
    }

    pub fn resume(&mut self) -> Result<(), ApiError> {
        let state = self.state();
        if state != State::Paused {
            return Err(err(ErrorCode::InvalidState, format!("session {} is {}", self.id, state.as_str())));
        }
        if let Some(c) = &self.child {
            signal(c, SIGCONT);
        }
        self.shared.lock().state = State::Running;
        self.shared.log.emit("runtime.resumed", json!({}));
        Ok(())
    }

    pub fn stop(&mut self) {
        {
            let mut g = self.shared.lock();
            if g.state == State::Stopped {
                return;
            }
            g.stopping = true;
            g.state = State::Stopping;
        }
        if let Some(c) = &self.child {
            signal(c, SIGCONT); // a suspended guest could not read the shutdown message
        }
        let _ = self.send(&HostMessage::Shutdown);
        *self.stdin.lock().unwrap_or_else(|e| e.into_inner()) = None; // EOF also makes the guest exit
        if let Some(mut c) = self.child.take() {
            let deadline = Instant::now() + Duration::from_secs(2);
            while matches!(c.try_wait(), Ok(None)) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if matches!(c.try_wait(), Ok(None)) {
                let _ = c.kill();
            }
            let _ = c.wait();
        }
        self.shared.lock().state = State::Stopped;
        self.shared.stopped("stopped");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stderr_flood_does_not_evict_errors() {
        let sh = Shared::new(EventLog::new("t"));
        sh.push_error("guest", "real".into());
        for i in 0..MAX_ERRORS + 10 {
            sh.push_error("stderr", format!("log {i}"));
        }
        let g = sh.lock();
        assert_eq!(g.errors.len(), 1);
        assert_eq!(g.logs.len(), MAX_LOG_LINES);
        assert_eq!(g.logs.back().unwrap().message, format!("log {}", MAX_ERRORS + 9));
    }

    fn tree(version: u64) -> GuestMessage {
        serde_json::from_value(json!({"type": "tree", "version": version, "root": {"kind": "text", "id": "t", "text": "x"}})).unwrap()
    }

    fn schedule(after_ms: Option<f64>) -> GuestMessage {
        GuestMessage::Schedule { after_ms }
    }

    #[test]
    fn the_inbox_keeps_arrival_order_and_only_the_newest_of_schedules_in_a_row() {
        let mut inbox = Inbox::default();
        for m in [tree(1), schedule(Some(16.0)), schedule(None), tree(2), schedule(Some(5.0))] {
            inbox.push(m);
        }
        assert_eq!(Vec::from(inbox.take()), [tree(1), schedule(None), tree(2), schedule(Some(5.0))]);
        assert!(inbox.take().is_empty());
    }

    #[test]
    fn a_full_inbox_drops_its_oldest_tree_but_keeps_schedules() {
        let mut inbox = Inbox::default();
        inbox.push(schedule(Some(1.0)));
        for v in 1..=MAX_PENDING_TREES as u64 + 10 {
            inbox.push(tree(v));
        }
        let kept = Vec::from(inbox.take());
        assert_eq!(kept.len(), MAX_PENDING_TREES + 1);
        assert_eq!(kept[0], schedule(Some(1.0)), "the schedule answering a tick is never dropped");
        assert_eq!(kept[1], tree(11));
        assert_eq!(kept.last(), Some(&tree(MAX_PENDING_TREES as u64 + 10)));
    }
}
