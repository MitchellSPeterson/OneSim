//! The **Frame Loop** (see `GLOSSARY.md` and `docs/adr/0001-sans-io-frame-loop.md`): the part of a Session that turns
//! Guest trees and user input into Scenes and into messages for the Guest, without ever waiting on the Guest itself.
//!
//! Both Drivers use it: the native host (a child process it blocks on) and the browser (a linked Swift guest that answers
//! re-entrantly, or a JS guest that answers later). A Driver feeds [`Input`]s to [`FrameLoop::handle`], delivers the
//! [`Step::send`] messages, and decides how long to wait when [`Step::awaiting`] says a reply is owed.
//!
//! The loop owns the tree, the environment, interaction and animation state, and the scene caches. It never owns a
//! transport, a log, presentation or fonts: fonts come in with every call.

mod build;
mod pump;
mod tick;

pub use build::live_applies;
pub use pump::{pump, LoopCell, Pumped, Replies};

use onesim_protocol::{Appearance, DynamicTypeSize, GuestMessage, HostMessage, IosVersion, ViewNode, Viewport};
use onesim_render::rn_input::RnInput;
use onesim_render::{device, Animator, Device, Fonts, Interaction, Live, Scene, SwiftUiLayoutCache};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

/// The UI framework a Session's Guest is written in. Chosen once; the loop branches on it inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Framework {
    SwiftUi,
    ReactNative,
    Compose,
}

impl Framework {
    /// The protocol's framework name (`swiftui`, `react-native`, `compose`).
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "swiftui" => Some(Self::SwiftUi),
            "react-native" => Some(Self::ReactNative),
            "compose" => Some(Self::Compose),
            _ => None,
        }
    }
}

/// What the Scene is laid out for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Environment {
    /// Chrome source (safe areas, island, status bar, keyboard).
    pub device: Device,
    pub viewport: Viewport,
    /// Device pixels per point.
    pub scale: f64,
    pub appearance: Appearance,
    pub dynamic_type: DynamicTypeSize,
    /// Simulated iOS release (version-specific look).
    pub ios: IosVersion,
}

impl Environment {
    /// `device`'s own viewport and scale, light, default Dynamic Type, the newest iOS.
    pub fn for_device(device: Device) -> Self {
        Self {
            device,
            viewport: device.viewport,
            scale: device.scale,
            appearance: Appearance::Light,
            dynamic_type: DynamicTypeSize::default(),
            ios: IosVersion::default(),
        }
    }
}

/// A change to the [`Environment`]; unset fields stay as they are. A device sets only the chrome source: pass its
/// viewport and scale too when the screen should follow it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EnvChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<Viewport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<Appearance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic_type: Option<DynamicTypeSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ios: Option<IosVersion>,
}

/// Everything a Driver can tell the Frame Loop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "input", rename_all = "snake_case")]
pub enum Input {
    /// A message from the Guest. Trees are laid out at once; messages the loop does not act on come back in
    /// [`Step::unhandled`].
    Guest { message: GuestMessage },
    /// The Driver stopped waiting for the reply [`Step::awaiting`] named: messages held behind it go out.
    NoReply,
    /// The Guest relaunched or reloaded: it knows nothing it was sent before.
    GuestRestarted,
    /// The environment changed. Messages the Guest must hear about come back in [`Step::send`].
    Env { change: EnvChange },
    /// `dt_ms` milliseconds passed: the clock, a due Guest tick, animations, scroll momentum and a held finger move on,
    /// in that order. A negative or non-finite `dt_ms` is refused.
    Tick { dt_ms: f64 },
    /// An input is about to reach the Guest: bring a SwiftUI Guest's clock up to the session clock first (a `tick`,
    /// answered by its `schedule`), so what the input starts runs on the right time. Nothing for the other frameworks.
    SyncClock,
}

/// Why the loop wants the Guest's next tree before it can go on. The Driver picks how long to wait for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Awaiting {
    /// The Guest re-renders for a new environment.
    EnvironmentReply,
    /// A SwiftUI Guest handles a `tick` and answers with its next `schedule` (a tree on the way does not answer it).
    TickSchedule,
    /// The Guest answers a touch with a tree.
    ActionReply,
}

/// Something the Driver should report once (deduplicated per Session).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum Diagnostic {
    /// A symbol name with no system symbol on this host: a placeholder was drawn.
    UnsupportedSymbol(String),
    /// A layout note (an unsupported modifier, a clamped value…).
    LayoutNote(String),
}

impl Diagnostic {
    /// The line a Driver logs.
    pub fn message(&self) -> String {
        match self {
            Self::UnsupportedSymbol(name) => format!("unsupported_symbol: no system symbol {name:?} on this host; drew a placeholder"),
            Self::LayoutNote(note) => note.clone(),
        }
    }
}

/// What one [`FrameLoop::handle`] call produced.
#[must_use = "deliver `send` in order and report `diagnostics`"]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Messages for the Guest, in order. Messages queued behind an unanswered reply wait in the loop.
    pub send: Vec<HostMessage>,
    /// Set while the Guest owes a reply.
    pub awaiting: Option<Awaiting>,
    /// The presented Scene changed.
    pub scene_changed: bool,
    pub diagnostics: Vec<Diagnostic>,
    /// Guest messages that are the Driver's business (events, requests, errors…).
    pub unhandled: Vec<GuestMessage>,
}

impl Step {
    /// Fold a later step into this one (messages and diagnostics in order, the latest wait).
    pub fn merge(&mut self, later: Step) {
        self.send.extend(later.send);
        self.awaiting = later.awaiting;
        self.scene_changed |= later.scene_changed;
        self.diagnostics.extend(later.diagnostics);
        self.unhandled.extend(later.unhandled);
    }
}

/// Why an input was refused. A refused input changed nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "refused", rename_all = "snake_case")]
pub enum Refused {
    /// A tree whose version does not increase.
    StaleTree { got: u64, have: u64 },
    /// An out-of-range value (a non-positive viewport, an unknown device…).
    Invalid { reason: String },
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StaleTree { got, have } => write!(f, "tree version must increase monotonically (got {got}, have {have})"),
            Self::Invalid { reason } => f.write_str(reason),
        }
    }
}

impl std::error::Error for Refused {}

/// The session clock in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Clock {
    /// Monotonic animation clock (starts at 0).
    pub clock_ms: f64,
    /// Last `clock_ms` delivered to a SwiftUI guest as a `tick`.
    pub guest_clock_ms: f64,
    /// When a SwiftUI guest next needs a `tick`.
    pub guest_due_ms: Option<f64>,
}

/// How much of the presented Scene is out of date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dirty {
    Clean,
    /// Animation progressed: interpolate the laid-out Scene again.
    Present,
    /// Interaction or environment changed: lay out again.
    Layout,
}

/// The current tree.
#[derive(Debug, Clone)]
pub struct Tree {
    pub version: u64,
    pub root: Arc<ViewNode>,
}

/// A read-only look at the loop.
pub struct View<'a> {
    /// What to draw (interpolated, with spinners and animated images at the clock). `None` before the first tree.
    pub scene: Option<&'a Arc<Scene>>,
    /// The laid-out Scene the presentation animates toward.
    pub target: Option<&'a Scene>,
    pub tree: Option<&'a Tree>,
    /// Trees received.
    pub generation: u64,
    pub env: &'a Environment,
    pub clock: &'a Clock,
    pub framework: Framework,
    pub focus: Option<&'a str>,
    /// Something moves without new input, so the Driver should keep ticking: an animation, a spinner or animated image,
    /// scroll momentum, a finger held on a gesture view, or a Guest tick that is due.
    pub animating: bool,
    pub awaiting: Option<Awaiting>,
    /// The presented Scene is older than the last change (call [`FrameLoop::refresh`]).
    pub dirty: Dirty,
}

/// Split mutable access to the interaction state a Driver still runs itself until input moves into the loop.
/// After changing anything, call [`FrameLoop::invalidate`].
pub struct Parts<'a> {
    pub inter: &'a mut Interaction,
    pub rn: &'a mut RnInput,
    pub anim: &'a mut Animator,
    /// The presented Scene (what input is hit-tested against).
    pub scene: Option<&'a Scene>,
    pub tree: Option<&'a Tree>,
    pub env: &'a Environment,
}

pub struct FrameLoop {
    framework: Framework,
    env: Environment,
    tree: Option<Tree>,
    generation: u64,
    inter: Interaction,
    rn: RnInput,
    anim: Animator,
    live: Live,
    live_moving: bool,
    layout_cache: SwiftUiLayoutCache,
    target: Option<Scene>,
    presented: Option<Arc<Scene>>,
    /// The presentation before the live pass, and the clock that pass ran at.
    live_base: Option<(Scene, f64)>,
    dirty: Dirty,
    clock: Clock,
    awaiting: Option<Awaiting>,
    /// Messages waiting for the current reply.
    held: VecDeque<HostMessage>,
    reported: HashSet<Diagnostic>,
    diagnostics: Vec<Diagnostic>,
}

impl FrameLoop {
    pub fn new(framework: Framework, env: Environment) -> Self {
        Self {
            framework,
            env,
            tree: None,
            generation: 0,
            inter: Interaction::default(),
            rn: RnInput::default(),
            anim: Animator::new(),
            live: Live::new(),
            live_moving: false,
            layout_cache: SwiftUiLayoutCache::default(),
            target: None,
            presented: None,
            live_base: None,
            dirty: Dirty::Clean,
            clock: Clock::default(),
            awaiting: None,
            held: VecDeque::new(),
            reported: HashSet::new(),
            diagnostics: Vec::new(),
        }
    }

    /// Apply one input. `Err` means the input was refused and nothing changed.
    pub fn handle(&mut self, input: Input, fonts: &mut Fonts) -> Result<Step, Refused> {
        let mut step = Step::default();
        match input {
            Input::Guest { message } => self.guest(message, fonts, &mut step)?,
            Input::NoReply => self.answered(&mut step),
            Input::GuestRestarted => self.restarted(),
            Input::Env { change } => self.env(change, fonts, &mut step)?,
            Input::Tick { dt_ms } => self.tick(dt_ms, fonts, &mut step)?,
            Input::SyncClock => self.sync_clock(&mut step),
        }
        step.awaiting = self.awaiting;
        step.diagnostics = std::mem::take(&mut self.diagnostics);
        Ok(step)
    }

    fn guest(&mut self, message: GuestMessage, fonts: &mut Fonts, step: &mut Step) -> Result<(), Refused> {
        match message {
            GuestMessage::Tree { version, root } => {
                if let Some(have) = self.tree.as_ref().map(|t| t.version).filter(|&have| version <= have) {
                    return Err(Refused::StaleTree { got: version, have });
                }
                self.tree = Some(Tree { version, root: Arc::from(root) });
                self.generation += 1;
                self.inter.version = version;
                self.layout_cache.clear();
                self.lay_out(fonts);
                if let Some(target) = &self.target {
                    // Every tree reaches the animator: each commit may carry its own animation.
                    self.anim.update(target);
                }
                self.present();
                self.dirty = Dirty::Clean;
                step.scene_changed = true;
                // A tree answers anything but a tick: that one ends with the Guest's `schedule`.
                if self.awaiting != Some(Awaiting::TickSchedule) {
                    self.answered(step);
                }
            }
            GuestMessage::Schedule { after_ms } if self.framework == Framework::SwiftUi => {
                self.schedule(after_ms);
                if self.awaiting == Some(Awaiting::TickSchedule) {
                    self.answered(step);
                }
            }
            GuestMessage::Hello { .. } => {
                self.restarted();
                step.unhandled.push(message);
            }
            other => step.unhandled.push(other),
        }
        Ok(())
    }

    /// The reply arrived, or the Driver gave up on it: release what waited behind it.
    fn answered(&mut self, step: &mut Step) {
        self.awaiting = None;
        while self.awaiting.is_none() {
            let Some(m) = self.held.pop_front() else { break };
            self.awaiting = awaits(&m);
            step.send.push(m);
        }
    }

    fn restarted(&mut self) {
        self.rn = RnInput::default();
    }

    fn env(&mut self, change: EnvChange, fonts: &mut Fonts, step: &mut Step) -> Result<(), Refused> {
        let mut env = self.env;
        if let Some(name) = &change.device {
            env.device = *device(name).ok_or_else(|| Refused::Invalid { reason: format!("unknown device {name:?}") })?;
        }
        if let Some(vp) = change.viewport {
            if !(vp.width > 0.0 && vp.height > 0.0 && vp.width.is_finite() && vp.height.is_finite()) {
                return Err(Refused::Invalid { reason: "width and height must be positive".into() });
            }
            env.viewport = vp;
        }
        if let Some(scale) = change.scale {
            if !(scale > 0.0 && scale.is_finite()) {
                return Err(Refused::Invalid { reason: "scale must be positive".into() });
            }
            env.scale = scale;
        }
        env.appearance = change.appearance.unwrap_or(env.appearance);
        env.dynamic_type = change.dynamic_type.unwrap_or(env.dynamic_type);
        env.ios = change.ios.unwrap_or(env.ios);
        if env == self.env {
            return Ok(());
        }
        let before = std::mem::replace(&mut self.env, env);
        self.invalidate(Dirty::Layout);
        let changed = self.refresh(fonts);
        step.scene_changed |= changed;
        // The Guest lays out for its own screen: tell it what it sees (SwiftUI also reads the display scale).
        let guest_sees = before.viewport != env.viewport
            || before.appearance != env.appearance
            || before.dynamic_type != env.dynamic_type
            || before.device.name != env.device.name
            || (before.scale != env.scale && self.framework == Framework::SwiftUi);
        if guest_sees {
            self.queue(self.environment_message(), step);
        }
        Ok(())
    }

    /// Send `m` now, or hold it until the reply the loop is waiting for.
    fn queue(&mut self, m: HostMessage, step: &mut Step) {
        if self.awaiting.is_some() {
            self.held.push_back(m);
        } else {
            self.awaiting = awaits(&m);
            step.send.push(m);
        }
    }

    /// The `environment` message describing the current environment (what a Guest is told at launch).
    pub fn environment_message(&self) -> HostMessage {
        let e = &self.env;
        HostMessage::Environment {
            appearance: e.appearance,
            viewport: e.viewport,
            display_scale: (self.framework == Framework::SwiftUi).then_some(e.scale),
            dynamic_type_size: (e.dynamic_type != DynamicTypeSize::Large).then_some(e.dynamic_type),
        }
    }

    pub fn view(&self) -> View<'_> {
        View {
            scene: self.presented.as_ref(),
            target: self.target.as_ref(),
            tree: self.tree.as_ref(),
            generation: self.generation,
            env: &self.env,
            clock: &self.clock,
            framework: self.framework,
            focus: self.inter.focus.as_deref(),
            animating: self.anim.is_animating()
                || self.live_moving
                || self.inter.scrolling()
                || self.inter.holding()
                || self.clock.guest_due_ms.is_some(),
            awaiting: self.awaiting,
            dirty: self.dirty,
        }
    }

    /// Mark the presented Scene out of date (after changing [`Parts`], or as the clock moves an animation).
    pub fn invalidate(&mut self, d: Dirty) {
        self.dirty = self.dirty.max(d);
    }

    /// Bring the presented Scene up to date: lay out or interpolate again as [`FrameLoop::invalidate`] asked, and move
    /// spinners and animated images to the clock. Returns whether the presented Scene changed.
    pub fn refresh(&mut self, fonts: &mut Fonts) -> bool {
        let changed = match self.dirty {
            Dirty::Layout => {
                self.lay_out(fonts);
                self.present();
                self.presented.is_some()
            }
            Dirty::Present => {
                self.present();
                self.presented.is_some()
            }
            Dirty::Clean => self.advance_live(),
        };
        self.dirty = Dirty::Clean;
        changed
    }

    /// Diagnostics found by [`FrameLoop::refresh`] since the last [`FrameLoop::handle`] or call to this.
    pub fn take_diagnostics(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.diagnostics)
    }

    /// React Native: the `layout` message carrying the frames that changed since the Guest last heard, measured on the
    /// laid-out Scene (the frames `onLayout` reports are final ones, never mid-animation).
    pub fn rn_layout(&mut self) -> Option<HostMessage> {
        let target = self.target.as_ref()?;
        self.rn.layout(target)
    }

    /// Mutable interaction state for the input paths the Drivers still run themselves.
    pub fn parts(&mut self) -> Parts<'_> {
        Parts {
            inter: &mut self.inter,
            rn: &mut self.rn,
            anim: &mut self.anim,
            scene: self.presented.as_deref(),
            tree: self.tree.as_ref(),
            env: &self.env,
        }
    }

    /// Switch framework (a browser page that turns into a React Native host): everything framework-specific starts over.
    pub fn set_framework(&mut self, framework: Framework) {
        if framework != self.framework {
            *self = Self { clock: self.clock, ..Self::new(framework, self.env) };
        }
    }

    fn report(&mut self, scene: &Scene) {
        let found = scene.unsupported_symbols.iter().cloned().map(Diagnostic::UnsupportedSymbol).chain(scene.notes.iter().cloned().map(Diagnostic::LayoutNote));
        for d in found {
            if self.reported.insert(d.clone()) {
                self.diagnostics.push(d);
            }
        }
    }
}

/// Which reply a message makes the loop wait for.
fn awaits(m: &HostMessage) -> Option<Awaiting> {
    match m {
        HostMessage::Environment { .. } => Some(Awaiting::EnvironmentReply),
        HostMessage::Tick { .. } => Some(Awaiting::TickSchedule),
        HostMessage::Gesture(_) => Some(Awaiting::ActionReply),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
