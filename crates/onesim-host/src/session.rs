//! One guest OS process and everything we know about it.

use crate::events::EventLog;
use crate::process::{build_app, is_prebuilt, onesim_home, signal, SIGCONT, SIGSTOP};
use onesim_frame::{Awaiting, Diagnostic, Dirty, EnvChange, Environment, FrameLoop, Framework, Input, OpReport, Refused, Step};
use onesim_protocol::{ApiError, Appearance, CreateSessionParams, ErrorCode, GuestMessage, HostMessage, SessionError};
pub use onesim_render::{device, Device, DEFAULT_DEVICE, DEVICES};
use onesim_render::Fonts;
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const LAUNCH_TIMEOUT: Duration = Duration::from_secs(30);
pub const BUILD_TIMEOUT: Duration = Duration::from_secs(300);
pub const ACTION_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a React Native settle round waits for the guest to redraw its Skia canvases (protocol section H). The
/// guest rasterizes on the CPU and always answers, so a heavy canvas (filters over a large layer) may take seconds.
pub const SKIA_DRAW_TIMEOUT: Duration = Duration::from_secs(20);
const SETTLE_TAIL: Duration = Duration::from_millis(800);
const MAX_ERRORS: usize = 1000;
/// Guest stderr lines kept (oldest evicted), separate from `errors` so a chatty guest can't starve real errors.
const MAX_LOG_LINES: usize = 500;
/// Trees kept for the Frame Loop between API calls. Each reaches the animator; past this many (nobody is looking,
/// and the guest keeps committing) the oldest are dropped, so an idle session's memory stays bounded.
const MAX_PENDING_TREES: usize = 64;

/// Guest messages waiting for the Frame Loop, in arrival order: trees, `schedule`s, `swift_input_answer`s,
/// `scroll_to_id`s, `hello`s and React Native requests. A tree arriving after a tick and before the Guest's `schedule`
/// must reach the loop before the `schedule` that answers the tick; a `focus_request` must meet the tree it was sent
/// after, and a `scroll_to_id` the tree it was sent before.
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
    /// React Native native-module inventory (`modules` message), once the guest has sent it.
    modules: Option<Value>,
    /// The next tree is the first after load/reload: it raises `runtime.ready`.
    ready_pending: bool,
    /// The host is stopping the guest on purpose (its exit is not a crash).
    stopping: bool,
    stopped_emitted: bool,
    /// Bumped on every `schedule` message: a wait for the answer to a `tick` ends on it.
    schedule_gen: u64,
    /// Bumped on every `swift_input_answer` and `touch_answer`: a wait for either ends on it.
    answer_gen: u64,
    /// `view.snapshot` guest requests (`id`, `params`) waiting for the API thread, which has the presented scene.
    view_snapshots: Vec<(u64, Value)>,
    /// Identifies the active child process so old reader threads ignore late EOF/lines after respawn.
    spawn_id: u64,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            inbox: Inbox::default(),
            view_snapshots: Vec::new(),
            tree_version: None,
            generation: 0,
            errors: Vec::new(),
            reported: HashSet::new(),
            logs: VecDeque::new(),
            state: State::Created,
            exited: false,
            last_event: None,
            modules: None,
            ready_pending: true,
            stopping: false,
            stopped_emitted: false,
            schedule_gen: 0,
            answer_gen: 0,
            spawn_id: 0,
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
    /// Tree, environment, interaction, animation and the scene caches (`onesim-frame`).
    pub frame: FrameLoop,
    /// `false` (live viewers, set per call by the v2 API) skips the waits that are only for a still picture: React
    /// Native inputs return once sent and snapshots take one layout pass, and settle rounds go on without waiting for
    /// the guest's tree; later trees come as `render.updated`.
    pub settle: bool,
    /// When the host last wrote to the guest: its reaction (new trees) is due within the quiet window.
    last_sent: Instant,
    /// Messages written to the guest so far (settling goes on while the Frame Loop has more to say).
    sends: u64,
    /// React Native requests handed to the Frame Loop since `take_rn_requests` (settling goes on while they come).
    rn_requests: u64,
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

/// A refused Frame Loop input as the API reports it.
pub(crate) fn refused(e: Refused) -> ApiError {
    let code = match &e {
        Refused::StaleTree { .. } | Refused::Invalid { .. } => ErrorCode::BadRequest,
        Refused::Unsupported { .. } => ErrorCode::Unsupported,
        Refused::NoTree => ErrorCode::InvalidState,
    };
    err(code, e.to_string())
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
            frame: FrameLoop::new(framework, env),
            settle: true,
            last_sent: Instant::now(),
            sends: 0,
            rn_requests: 0,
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

    /// Hand what the guest sent since the last call (trees, `schedule`s, answers, React Native requests) to the Frame
    /// Loop in arrival order, and deliver what that released.
    pub fn drain(&mut self) -> Result<(), ApiError> {
        let step = self.feed_inbox();
        self.deliver(step)?;
        self.answer_view_snapshots()
    }

    /// Answer the guest's `view.snapshot` requests from the presented scene: `{png, width, height}` (base64 PNG of the
    /// view `tag` and its descendants at the device scale, in pixels), or an error when no view has that tag.
    fn answer_view_snapshots(&mut self) -> Result<(), ApiError> {
        let pending = std::mem::take(&mut self.shared.lock().view_snapshots);
        for (id, params) in pending {
            let scale = self.env().scale;
            let answer = {
                let mut g = self.fonts.lock().unwrap_or_else(|e| e.into_inner());
                onesim_render::guest_request::view_snapshot(self.frame.view().scene.map(|s| &**s), g.get_or_insert_with(Fonts::new), &params, scale)
            };
            let (result, error) = match answer { Ok(v) => (Some(v), None), Err(e) => (None, Some(e)) };
            let mut line = serde_json::to_string(&HostMessage::Response { id, result, error }).expect("serialize");
            line.push('\n');
            write_line(&self.stdin, &line)?;
        }
        Ok(())
    }

    fn feed_inbox(&mut self) -> Step {
        let inbox = self.shared.lock().inbox.take();
        let mut step = Step::default();
        for message in inbox {
            if matches!(message, GuestMessage::FocusRequest { .. } | GuestMessage::ScrollTo { .. } | GuestMessage::JsResponder { .. } | GuestMessage::TouchAnswer { .. }) {
                self.rn_requests += 1;
            }
            match self.feed(Input::Guest { message }) {
                Ok(s) => step.merge(s),
                Err(e) => self.report_once("host", e.to_string()),
            }
        }
        step
    }

    /// Whether React Native requests reached the Frame Loop since the last call.
    pub fn take_rn_requests(&mut self) -> bool {
        std::mem::take(&mut self.rn_requests) > 0
    }

    /// Feed `input` and deliver what it produced, waiting for the replies it asks for. Returns the reports of the input
    /// operations that finished. A refusal is the caller's error.
    pub fn apply(&mut self, input: Input) -> Result<Vec<OpReport>, ApiError> {
        self.drain()?;
        let step = self.feed(input).map_err(refused)?;
        self.deliver(step)
    }

    /// Bring the presented scene up to date: new trees, then whatever layout, animation frame or settle round is due.
    pub fn refresh(&mut self) -> Result<(), ApiError> {
        self.drain()?;
        let step = self.feed(Input::Settle).expect("Settle is never refused");
        self.deliver(step).map(drop)
    }

    /// Mark the scene out of date after an interaction change.
    pub fn invalidate_scene(&mut self) {
        self.frame.invalidate(Dirty::Layout);
    }

    /// Change the environment; a running guest hears about it and gets `ACTION_TIMEOUT` to re-render.
    pub fn set_env(&mut self, change: EnvChange) -> Result<(), ApiError> {
        self.apply(Input::Env { change }).map(drop)
    }

    /// Send a Frame Loop step's messages and wait for each reply it asks for, giving up after `ACTION_TIMEOUT`: a tree
    /// for most, the guest's `schedule` for a tick, its answer for a `swift_input` or a `touch_ask`, and for a quiet wait
    /// a first tree, then until trees stop. A paused guest (stopped by a signal) gets its messages when it resumes and is
    /// not waited for; a guest that is not there hears nothing (it reads the environment when it launches). Live viewers
    /// (`settle` off) never wait for React Native. Returns the reports of the input operations that finished.
    pub fn deliver(&mut self, mut step: Step) -> Result<Vec<OpReport>, ApiError> {
        let mut done = Vec::new();
        loop {
            self.report(&step.diagnostics);
            done.append(&mut step.done);
            let state = self.state();
            let (generation, schedules, answers) = {
                let g = self.shared.lock();
                (g.generation, g.schedule_gen, g.answer_gen)
            };
            if matches!(state, State::Running | State::Paused) {
                for m in &step.send {
                    self.send(m)?;
                }
            }
            let Some(awaiting) = step.awaiting else { return Ok(done) };
            let replies = self.frame.view().replies;
            let live = !self.settle;
            if state == State::Running {
                let g = self.shared.lock();
                drop(match awaiting {
                    Awaiting::TickSchedule => self.shared.wait_while(g, ACTION_TIMEOUT, |i| i.schedule_gen == schedules),
                    Awaiting::ActionReply if live && self.is_rn() => g,
                    Awaiting::EnvironmentReply | Awaiting::ActionReply => self.shared.wait_generation(g, generation, ACTION_TIMEOUT),
                    Awaiting::TouchAnswer if live => g,
                    Awaiting::InputAnswer | Awaiting::TouchAnswer => self.shared.wait_while(g, ACTION_TIMEOUT, |i| i.answer_gen == answers),
                    Awaiting::Quiet if live => g,
                    // A live viewer gives up at once: the run goes on, and a late tree starts another.
                    Awaiting::SettleRound if live => g,
                    Awaiting::SettleRound if self.is_rn() => self.shared.wait_generation(g, generation, SKIA_DRAW_TIMEOUT),
                    Awaiting::SettleRound => self.shared.wait_generation(g, generation, ACTION_TIMEOUT),
                    Awaiting::Quiet => {
                        drop(g);
                        self.wait_settled(generation);
                        self.shared.lock()
                    }
                });
            }
            let mut next = self.feed_inbox();
            // Give up only on the reply waited for: an answer may have released a message that waits in turn.
            if self.frame.view().replies == replies {
                next.merge(self.feed(Input::NoReply).expect("NoReply is never refused"));
            }
            next.awaiting = self.frame.view().awaiting;
            step = next;
        }
    }

    /// A quiet wait: the guest's first tree after `generation` (up to `ACTION_TIMEOUT`), then more while they keep coming
    /// (quiet for 200 ms, the tail capped at `SETTLE_TAIL`). React Native commits a press in several trees: the state
    /// update, then Pressability's delayed `pressOut` (130 ms minimum press duration); a whole gesture animates.
    fn wait_settled(&self, generation: u64) {
        let g = self.shared.wait_generation(self.shared.lock(), generation, ACTION_TIMEOUT);
        if g.generation == generation {
            return;
        }
        let deadline = Instant::now() + SETTLE_TAIL;
        let mut g = g;
        loop {
            let seen = g.generation;
            let left = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(200));
            if left.is_zero() || g.exited {
                return;
            }
            g = self.shared.wait_generation(g, seen, left);
            if g.generation == seen {
                return;
            }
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

    pub fn clear_errors(&self) {
        let mut g = self.shared.lock();
        g.errors.clear();
        g.reported.clear();
        g.logs.clear();
    }

    pub(crate) fn push_error(&self, source: &str, message: String) {
        self.shared.push_error(source, message);
    }

    pub fn require_running(&self) -> Result<(), ApiError> {
        match self.state() {
            State::Running => Ok(()),
            s => Err(err(ErrorCode::InvalidState, format!("session {} is {}", self.id, s.as_str()))),
        }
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

    pub(crate) fn rn_command(&self) -> Command {
        // No build step: node runs the Expo/Metro bundle (frameworks/react-native/guest/host.js).
        let mut c = Command::new("node");
        c.arg(onesim_home().join("frameworks/react-native/guest/host.js"))
            .env("SIMCORE_METRO_URL", self.params.metro_url.as_deref().unwrap_or("http://localhost:8081"));
        match &self.params.launch_url {
            Some(u) => c.env("SIMCORE_LAUNCH_URL", u),
            None => c.env_remove("SIMCORE_LAUNCH_URL"),
        };
        c
    }

    fn wait_first_tree(&mut self) -> Result<(), ApiError> {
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
        Ok(())
    }

    pub(crate) fn restart_with_cmd(&mut self, cmd: Command, framework: Framework, env: Environment) -> Result<(), ApiError> {
        self.kill();
        {
            let mut g = self.shared.lock();
            g.spawn_id += 1;
            g.inbox.take();
            g.view_snapshots.clear();
            g.tree_version = None;
            g.generation = 0;
            g.last_event = None;
            g.modules = None;
            g.ready_pending = true;
            g.stopping = false;
            g.stopped_emitted = false;
            g.schedule_gen = 0;
            g.answer_gen = 0;
            g.exited = false;
            g.state = State::Starting;
            g.errors.retain(|e| e.source != "build");
            g.reported.retain(|(origin, _)| origin != "build");
        }
        self.frame = FrameLoop::new(framework, env);
        self.last_sent = Instant::now();
        self.sends = 0;
        self.rn_requests = 0;
        self.spawn(cmd).map_err(|e| self.fail(e))?;
        self.wait_first_tree()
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
        let cmd = if self.is_rn() && !self.params.prebuilt {
            self.rn_command()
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
        self.wait_first_tree()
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
            .env("SIMCORE_CORNER_RADIUS", env.device.corner_radius.to_string())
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
        let my_spawn = sh.lock().spawn_id;
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sh.lock().spawn_id != my_spawn {
                    return;
                }
                match serde_json::from_str::<GuestMessage>(&line) {
                    Ok(m @ GuestMessage::Tree { version, .. }) => {
                        let mut g = sh.lock();
                        if g.spawn_id != my_spawn {
                            return;
                        }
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
                    // The Frame Loop's, in arrival order with the trees.
                    Ok(m @ (GuestMessage::ScrollToId { .. } | GuestMessage::FocusRequest { .. } | GuestMessage::ScrollTo { .. } | GuestMessage::JsResponder { .. })) => {
                        let mut g = sh.lock();
                        if g.spawn_id != my_spawn {
                            return;
                        }
                        g.inbox.push(m);
                        g.last_event = Some(Instant::now());
                        sh.cv.notify_all();
                    }
                    Ok(m @ (GuestMessage::TouchAnswer { .. } | GuestMessage::SwiftInputAnswer { .. })) => {
                        let mut g = sh.lock();
                        if g.spawn_id != my_spawn {
                            return;
                        }
                        g.inbox.push(m);
                        g.answer_gen += 1;
                        g.last_event = Some(Instant::now());
                        sh.cv.notify_all();
                    }
                    Ok(m @ GuestMessage::Schedule { .. }) => {
                        let mut g = sh.lock();
                        if g.spawn_id != my_spawn {
                            return;
                        }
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
                        if sh.lock().spawn_id != my_spawn {
                            return;
                        }
                        let mut line = serde_json::to_string(&HostMessage::TextMeasurement { id, result }).expect("serialize");
                        line.push('\n');
                        if let Err(e) = write_line(&stdin, &line) {
                            sh.push_error("host", e.message);
                        }
                    }
                    Ok(GuestMessage::Hello { protocol }) if protocol != onesim_protocol::PROTOCOL_VERSION => {
                        sh.push_error("guest", format!("unexpected guest protocol version {protocol}"))
                    }
                    // A new guest instance: the Frame Loop tells it everything again.
                    Ok(m @ GuestMessage::Hello { .. }) => {
                        let mut g = sh.lock();
                        if g.spawn_id != my_spawn {
                            return;
                        }
                        g.inbox.push(m);
                    }
                    Ok(GuestMessage::Modules { modules }) => {
                        let mut g = sh.lock();
                        if g.spawn_id != my_spawn {
                            return;
                        }
                        g.modules = Some(modules);
                    }
                    // Answered here, off the API thread: the guest awaits it while the host may be waiting for a tree.
                    // A view snapshot needs the scene: the API thread answers it on its next drain.
                    Ok(GuestMessage::Request { id, method, params }) if method == "view.snapshot" => {
                        let mut g = sh.lock();
                        if g.spawn_id != my_spawn {
                            return;
                        }
                        g.view_snapshots.push((id, params));
                        g.last_event = Some(Instant::now());
                        sh.cv.notify_all();
                    }
                    Ok(GuestMessage::Request { id, method, params }) => {
                        let answer = {
                            let mut g = fonts.lock().unwrap_or_else(|e| e.into_inner());
                            onesim_render::guest_request::handle(g.get_or_insert_with(onesim_render::Fonts::new), &method, &params)
                        };
                        if sh.lock().spawn_id != my_spawn {
                            return;
                        }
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
            if g.spawn_id != my_spawn {
                return;
            }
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
                if sh.lock().spawn_id != my_spawn {
                    return;
                }
                log::debug!("[{id}] guest stderr: {line}");
                sh.push_error("stderr", line);
            }
        });
        Ok(())
    }

    pub fn send(&mut self, msg: &HostMessage) -> Result<(), ApiError> {
        self.last_sent = Instant::now();
        self.sends += 1;
        let mut line = serde_json::to_string(msg).expect("serialize");
        line.push('\n');
        write_line(&self.stdin, &line)
    }

    /// Messages written to the guest so far.
    pub fn sends(&self) -> u64 {
        self.sends
    }

    pub fn generation(&self) -> u64 {
        self.shared.lock().generation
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
        let before = self.shared.lock().generation;
        self.send(msg)?;
        if self.settle {
            // Trees may keep coming (an endless animation): the tail after the first tree is bounded, long enough for a
            // 350 ms navigation transition and Pressability's delayed `pressOut`.
            self.wait_settled(before);
        }
        Ok(self.shared.lock().generation != before)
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
