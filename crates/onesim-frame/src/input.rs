//! Input: pointer events, drag batches, keys, the software keyboard, Pencil and the scene phase. Each input is one
//! operation. Operations run in input order once nothing waits for a reply, against the Scene that follows it, and each
//! ends with exactly one [`OpReport`]. Interaction effects become Guest messages, and the replies they wait for, here
//! and nowhere else.

use crate::{awaits, Awaiting, Dirty, FrameLoop, Framework, Input, Refused, Step};
use onesim_protocol::{
    BackPhase, HostMessage, HoverTarget, KeyPhase, KeyboardEvent, PencilPhase, PencilPose, PointerEvent, PointerKind, ScenePhase,
    Source, SwiftInputEvent,
};
use onesim_render::rn_input::{focus_change, Out, RnCtx, Wait};
use onesim_render::{look, Effect, Fonts, Role, Scene};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A phase of a live finger drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DragPhase {
    /// The finger touched down.
    Begin,
    Move,
    /// The finger lifted.
    End,
    /// The touch was taken away (the browser lost the pointer): gesture views and JS hear a cancel, never an end, and a
    /// scroll settles at rest.
    Cancel,
}

impl From<onesim_render::DragPhase> for DragPhase {
    fn from(p: onesim_render::DragPhase) -> Self {
        match p {
            onesim_render::DragPhase::Begin => Self::Begin,
            onesim_render::DragPhase::Move => Self::Move,
            onesim_render::DragPhase::End => Self::End,
        }
    }
}

/// One sample of a live drag: the finger at (`x`, `y`) points at event time `t_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DragSample {
    pub phase: DragPhase,
    pub x: f64,
    pub y: f64,
    pub t_ms: f64,
}

/// What one input operation did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OpReport {
    /// The node a pointer landed on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit: Option<String>,
    /// The app acted on it: an action ran, a control changed, the SwiftUI app handled a Pencil event.
    #[serde(default)]
    pub acted: bool,
    /// Interaction state changed, or the Guest heard something.
    #[serde(default)]
    pub changed: bool,
    /// Why the input did not happen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<OpError>,
}

/// Why an input operation did not happen. Unlike a [`Refused`] input, it depends on the state the operation met when it
/// ran (an operation queued behind a reply runs later).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum OpError {
    /// The app is not active: it gets no input.
    Inactive { phase: ScenePhase },
    /// The interaction state turned it down (no focused field for a key, no system back…).
    Rejected { reason: String },
    /// The SwiftUI Guest never acknowledged a `swift_input`.
    Unanswered,
}

impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Inactive { phase } => write!(f, "the app is {} and gets no input; set the scene phase to active first", phase.as_str()),
            Self::Rejected { reason } => f.write_str(reason),
            Self::Unanswered => f.write_str("SwiftUI guest did not acknowledge input"),
        }
    }
}

impl std::error::Error for OpError {}

/// Whether `framework` knows the key name a `key` event carries (anything else is [`Refused::Unsupported`]).
pub fn key_allowed(framework: Framework, key: &str) -> bool {
    matches!(key, "backspace" | "enter" | "back" | "copy" | "select_all")
        || (framework == Framework::Compose && matches!(key, "tab" | "shift_tab" | "escape" | "space"))
}

/// Something waiting for the current reply: a message (and the reply it waits for in turn), or an operation.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Pending {
    Send(HostMessage, Option<Awaiting>),
    Op(Op),
}

/// An input operation, or one step of a composite one. Steps share the operation's `id`; the `last` one reports.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Op {
    kind: Kind,
    id: u64,
    last: bool,
    /// The SwiftUI Guest's clock was brought up to date for it.
    synced: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Pointer(PointerEvent),
    Drag(Vec<DragSample>),
    Key(KeyboardEvent, Source),
    HideKeyboard,
    Pencil { x: f64, y: f64, phase: PencilPhase, pose: Option<PencilPose> },
    ScenePhase(ScenePhase),
    /// One step of a scene phase change.
    PhaseStep(ScenePhase),
    /// After a `swift_input`: the Guest's answer. An unhandled key press edits text instead; a handled Pencil event acts.
    Answer { sequence: u64, press: Option<Press>, acts: bool },
}

impl Kind {
    /// Gated on the scene phase (the app gets no input unless active) and preceded by a SwiftUI clock sync.
    fn is_input(&self) -> bool {
        matches!(self, Kind::Pointer(_) | Kind::Drag(_) | Kind::Key(..) | Kind::Pencil { .. })
    }
}

/// A SwiftUI key press, kept until the Guest says whether a view handled it.
#[derive(Debug, Clone, PartialEq)]
struct Press {
    key: String,
    characters: String,
    modifiers: u32,
    phase: KeyPhase,
    source: Source,
}

/// What an operation leaves to do, in order: messages, then further steps of the same operation.
enum Next {
    Send(HostMessage, Option<Awaiting>),
    Then(Kind),
}

type Messages = Vec<(HostMessage, Option<Awaiting>)>;

fn sends(messages: Messages) -> Vec<Next> {
    messages.into_iter().map(|(m, a)| Next::Send(m, a)).collect()
}

/// A finite number (coordinates, times).
fn finite(values: &[f64]) -> bool {
    values.iter().all(|v| v.is_finite())
}

fn unsupported(reason: impl Into<String>) -> Refused {
    Refused::Unsupported { reason: reason.into() }
}

impl FrameLoop {
    /// Check an input operation before it is queued: what can never work is refused now, whatever runs before it.
    pub(crate) fn accept(&mut self, input: Input) -> Result<Op, Refused> {
        let invalid = |what: &str| Refused::Invalid { reason: format!("{what} must be finite numbers") };
        let kind = match input {
            Input::Pointer { event: e } => {
                let extra = [e.duration, e.scale, e.degrees].into_iter().flatten().collect::<Vec<_>>();
                if !finite(&[e.x, e.y, e.dx, e.dy]) || !finite(&extra) {
                    return Err(invalid("pointer coordinates"));
                }
                Kind::Pointer(e)
            }
            Input::Drag { samples } => {
                if !samples.iter().all(|s| finite(&[s.x, s.y, s.t_ms])) {
                    return Err(invalid("drag samples"));
                }
                Kind::Drag(samples)
            }
            Input::Key { event, source } => {
                match &event {
                    KeyboardEvent::Press { .. } if self.framework != Framework::SwiftUi => {
                        return Err(unsupported("key presses require a SwiftUI session"));
                    }
                    KeyboardEvent::Key { key } if !key_allowed(self.framework, key) => return Err(unsupported(format!("unknown key {key:?}"))),
                    _ => {}
                }
                Kind::Key(event, source)
            }
            Input::HideKeyboard => Kind::HideKeyboard,
            Input::Pencil { x, y, phase, pose } => {
                if self.framework != Framework::SwiftUi {
                    return Err(unsupported("Pencil events require a SwiftUI session"));
                }
                if !finite(&[x, y]) {
                    return Err(invalid("Pencil coordinates"));
                }
                Kind::Pencil { x, y, phase, pose }
            }
            Input::ScenePhase { phase } => Kind::ScenePhase(phase),
            other => unreachable!("{other:?} is not an input operation"),
        };
        let empty = matches!(&kind, Kind::Drag(samples) if samples.is_empty());
        if kind.is_input() && !empty && self.tree.is_none() {
            return Err(Refused::NoTree);
        }
        self.next_op += 1;
        Ok(Op { kind, id: self.next_op, last: true, synced: false })
    }

    /// Run one operation (or step) now: nothing is waiting for a reply.
    pub(crate) fn run(&mut self, op: Op, fonts: &mut Fonts, step: &mut Step) {
        self.ran = true;
        let empty = matches!(&op.kind, Kind::Drag(samples) if samples.is_empty());
        if op.kind.is_input() && !empty && self.scene_phase != ScenePhase::Active {
            let error = OpError::Inactive { phase: self.scene_phase };
            return self.finish(op.id, true, OpReport { error: Some(error), ..OpReport::default() }, step);
        }
        // A SwiftUI Guest's clock catches up first; the operation then runs against the Scene that follows.
        if !op.synced && !empty && matches!(op.kind, Kind::Pointer(_) | Kind::Drag(_) | Kind::Key(..) | Kind::Pencil { .. } | Kind::HideKeyboard) {
            if let Some(tick) = self.lagging_tick() {
                let then = Op { synced: true, ..op };
                return self.front(vec![Pending::Send(tick, Some(Awaiting::TickSchedule)), Pending::Op(then)], step);
            }
        }
        // An operation sees the newest tree, even one kept back while a batch was delivered.
        if self.unlaid {
            self.lay_out_tree(fonts);
            step.scene_changed = true;
        }
        step.scene_changed |= self.refresh(fonts);
        let mut report = OpReport::default();
        let next = match op.kind {
            Kind::Pointer(event) => self.pointer(event, &mut report),
            Kind::Drag(samples) => Ok(self.drag(samples, &mut report)),
            Kind::Key(KeyboardEvent::Press { key, characters, modifiers, phase }, source) => {
                self.press(Press { key, characters, modifiers, phase, source }, &mut report)
            }
            Kind::Key(event, source) => self.edit(event, source, &mut report),
            Kind::HideKeyboard => Ok(self.hide_keyboard(&mut report)),
            Kind::Pencil { x, y, phase, pose } => Ok(self.pencil(x, y, phase, pose)),
            Kind::ScenePhase(to) => Ok(self.scene_phase(to, &mut report)),
            Kind::PhaseStep(phase) => Ok(self.phase_step(phase, &mut report)),
            Kind::Answer { sequence, press, acts } => self.answer(sequence, press, acts, &mut report),
        };
        let next = match next {
            Ok(next) => next,
            Err(error) => return self.finish(op.id, true, OpReport { error: Some(error), ..report }, step),
        };
        // Further steps carry the report on; the last of them finishes it.
        let mut items: Vec<Pending> = next
            .into_iter()
            .map(|n| match n {
                Next::Send(m, a) => Pending::Send(m, a),
                Next::Then(kind) => Pending::Op(Op { kind, id: op.id, last: false, synced: true }),
            })
            .collect();
        let continues = match items.iter_mut().rev().find_map(|p| if let Pending::Op(o) = p { Some(o) } else { None }) {
            Some(o) => {
                o.last = op.last;
                true
            }
            None => false,
        };
        self.merge_report(op.id, report);
        if !continues && op.last {
            self.finish(op.id, false, OpReport::default(), step);
        }
        self.front(items, step);
    }

    /// Fold `report` into the operation's running report: a later hit wins, the rest accumulate.
    fn merge_report(&mut self, id: u64, report: OpReport) {
        match self.open.iter_mut().find(|(i, _)| *i == id) {
            Some((_, r)) => {
                r.hit = report.hit.or(r.hit.take());
                r.acted |= report.acted;
                r.changed |= report.changed;
                r.error = r.error.take().or(report.error);
            }
            None => self.open.push((id, report)),
        }
    }

    /// The operation is over (`failed`: with `report`'s error, dropping its remaining steps): report it.
    fn finish(&mut self, id: u64, failed: bool, report: OpReport, step: &mut Step) {
        self.merge_report(id, report);
        if failed {
            self.pending.retain(|p| !matches!(p, Pending::Op(o) if o.id == id));
        }
        if let Some(i) = self.open.iter().position(|(i, _)| *i == id) {
            step.done.push(self.open.remove(i).1);
        }
    }

    /// Send what can go now, ahead of anything held: an operation's own messages and steps come before later input.
    pub(crate) fn front(&mut self, items: Vec<Pending>, step: &mut Step) {
        let mut rest = Vec::new();
        for p in items {
            match p {
                Pending::Send(m, awaiting) if self.awaiting.is_none() && rest.is_empty() => {
                    self.awaiting = awaiting;
                    step.send.push(m);
                }
                p => rest.push(p),
            }
        }
        for p in rest.into_iter().rev() {
            self.pending.push_front(p);
        }
    }

    /// The guest messages an interaction effect stands for, and the reply each waits for: the Guest answers an action or
    /// a single touch with a tree; a whole synthesized gesture, a back swipe that ends and React Native text animate
    /// through several trees, so the last message waits until they stop.
    pub(crate) fn effect_messages(&self, e: Effect) -> Messages {
        let rn = self.framework == Framework::ReactNative;
        let last_of = |n: usize, ends: bool| if n > 1 || ends { Awaiting::Quiet } else { Awaiting::ActionReply };
        match e {
            Effect::Action { id, version } => vec![(HostMessage::Action { id, version }, Some(Awaiting::ActionReply))],
            Effect::TextInput { field, version, text } => {
                vec![(HostMessage::TextInput { field, version, text }, Some(if rn { Awaiting::Quiet } else { Awaiting::ActionReply }))]
            }
            Effect::TextClick { id, version, offset } => vec![(HostMessage::TextClick { id, version, offset }, Some(Awaiting::ActionReply))],
            Effect::Gesture(touches) => {
                let n = touches.len();
                touches.into_iter().enumerate().map(|(i, t)| (HostMessage::Gesture(t), (i + 1 == n).then(|| last_of(n, false)))).collect()
            }
            Effect::Back(events) => {
                let n = events.len();
                events
                    .into_iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let ends = matches!(e.phase, BackPhase::Commit | BackPhase::Cancel);
                        (HostMessage::Back(e), (i + 1 == n).then(|| last_of(n, ends)))
                    })
                    .collect()
            }
            Effect::None | Effect::Redraw => vec![],
        }
    }

    /// React Native input output as messages: a press waits until the Guest's trees stop, a `touch_ask` for its answer.
    pub(crate) fn rn_messages(&self, out: Vec<Out>) -> Messages {
        let mut messages = Vec::new();
        for o in out {
            match o {
                Out::Send(m, Wait::None) => {
                    let awaiting = awaits(&m);
                    messages.push((m, awaiting));
                }
                Out::Send(m, Wait::Settle) => messages.push((m, Some(Awaiting::Quiet))),
                Out::Effect(e) => messages.extend(self.effect_messages(e)),
            }
        }
        messages
    }

    /// The software keyboard's height on this device and release.
    fn keyboard_height(&self) -> f64 {
        look::keyboard_height(&self.env.device, self.env.ios)
    }

    /// The presented Scene and the tree, shared so the interaction state can change while they are read.
    fn scene_and_root(&self) -> Option<(Arc<Scene>, Arc<onesim_protocol::ViewNode>)> {
        Some((self.presented.clone()?, self.tree.as_ref()?.root.clone()))
    }

    /// The guest's React Native requests (`focus_request`, `scroll_to`, `js_responder`, `touch_answer`), or none to drop
    /// the focus of a field that went away. Their messages go out ahead of held input.
    pub(crate) fn rn_requests(&mut self, requests: Vec<onesim_protocol::GuestMessage>, fonts: &mut Fonts, step: &mut Step) {
        let Some((scene, root)) = self.scene_and_root() else { return };
        let cx = RnCtx { scene: &scene, root: &root, keyboard: self.keyboard_height(), clock_ms: self.clock.clock_ms };
        let (changed, out) = self.rn.apply_requests(&mut self.inter, &cx, requests);
        if changed {
            self.invalidate(Dirty::Layout);
            step.scene_changed |= self.refresh(fonts);
        }
        let items = self.rn_messages(out).into_iter().map(|(m, a)| Pending::Send(m, a)).collect();
        self.front(items, step);
    }

    fn pointer(&mut self, ev: PointerEvent, r: &mut OpReport) -> Result<Vec<Next>, OpError> {
        let Some((scene, root)) = self.scene_and_root() else { return Ok(vec![]) };
        let rn = self.framework == Framework::ReactNative;
        // A double tap off gesture views is two clicks.
        if ev.kind == PointerKind::DoubleClick && !rn && !scene.gesture_touch_at(ev.x, ev.y) {
            let click = PointerEvent { kind: PointerKind::Click, ..ev };
            return Ok(vec![Next::Then(Kind::Pointer(click)), Next::Then(Kind::Pointer(click))]);
        }
        if rn {
            if ev.kind == PointerKind::Drag && scene.scroll_target(ev.x, ev.y).is_some_and(|i| scene.nodes[i].tag.is_some()) {
                return Ok(self.rn_whole_drag(&scene, ev, r));
            }
            if ev.kind == PointerKind::Hover {
                return Ok(vec![]);
            }
            let cx = RnCtx { scene: &scene, root: &root, keyboard: self.keyboard_height(), clock_ms: self.clock.clock_ms };
            let out = if ev.kind == PointerKind::Cancel {
                self.rn.cancel(&mut self.inter, &cx, ev.x, ev.y, None)
            } else {
                let (hit, acted, out) = self.rn.pointer(&mut self.inter, &cx, ev);
                (r.hit, r.acted) = (hit, acted);
                out
            };
            r.changed = !out.is_empty();
            self.invalidate(Dirty::Layout);
            return Ok(sends(self.rn_messages(out)));
        }
        let input = (self.framework == Framework::SwiftUi).then(|| swift_pointer(&scene, ev)).flatten();
        let pressed_before = self.inter.pressed_id().map(str::to_owned);
        let vis_before = self.inter.visual_gen();
        let effect = self.inter.pointer(&scene, ev);
        (r.hit, r.acted, r.changed) = (self.inter.hit.clone(), self.inter.acted, effect != Effect::None);
        // Lay out again only when the interaction says something changed: a hover per mouse move or a scroll that goes
        // nowhere presents no new frame.
        if r.changed {
            self.invalidate(Dirty::Layout);
        } else if self.inter.pressed_id() != pressed_before.as_deref() || self.inter.visual_gen() != vis_before {
            self.invalidate(Dirty::Present);
        }
        let mut next = sends(self.effect_messages(effect));
        if let Some(event) = input {
            next.extend(self.swift_input(event, None, false));
        }
        Ok(next)
    }

    /// A whole `drag` on a React Native scroll view, run as live phases, each against the Scene the one before left:
    /// JS gets the touch and a move inside the slop (so a PanResponder around the list can claim it) before the scroll
    /// view takes it at the slop, after the Guest answers its `touch_ask`. Lifted at rest (no fling); the content lags
    /// the finger by the slop, as on iOS.
    fn rn_whole_drag(&mut self, scene: &Scene, ev: PointerEvent, r: &mut OpReport) -> Vec<Next> {
        r.hit = scene.hit_test(ev.x, ev.y).map(|i| scene.nodes[i].id.clone());
        let (x, y, len) = (ev.x, ev.y, ev.dx.hypot(ev.dy));
        let mut t = self.clock.clock_ms;
        let sample = |phase, f: f64, t_ms| DragSample { phase, x: x + ev.dx * f, y: y + ev.dy * f, t_ms };
        let mut samples = vec![sample(DragPhase::Begin, 0.0, t)];
        // Inside the slop, just past it, then on to the end in 16 ms steps.
        let mut stops = vec![5.0, 11.0];
        stops.extend((1..=8).map(|i| len * f64::from(i) / 8.0));
        for d in stops.into_iter().filter(|&d| len > 0.0 && d <= len) {
            t += 16.0;
            samples.push(sample(DragPhase::Move, d / len, t));
        }
        samples.push(sample(DragPhase::End, 1.0, t + 1000.0));
        samples.into_iter().map(|s| Next::Then(Kind::Drag(vec![s]))).collect()
    }

    /// A batch of live drag samples. Every sample reaches the interaction (and the Guest, so recognizers see each
    /// threshold crossing), the Scene is laid out once afterwards, and only the batch's last message waits, for the last
    /// reply any sample asked for.
    fn drag(&mut self, samples: Vec<DragSample>, r: &mut OpReport) -> Vec<Next> {
        let Some((scene, root)) = self.scene_and_root() else { return vec![] };
        let rn = self.framework == Framework::ReactNative;
        let vis_before = self.inter.visual_gen();
        let mut messages = Messages::new();
        for s in samples {
            let render_phase = match s.phase {
                DragPhase::Begin => Some(onesim_render::DragPhase::Begin),
                DragPhase::Move => Some(onesim_render::DragPhase::Move),
                DragPhase::End => Some(onesim_render::DragPhase::End),
                DragPhase::Cancel => None,
            };
            if rn {
                let cx = RnCtx { scene: &scene, root: &root, keyboard: self.keyboard_height(), clock_ms: self.clock.clock_ms };
                let out = match render_phase {
                    Some(phase) => self.rn.drag(&mut self.inter, &cx, phase, s.x, s.y, s.t_ms),
                    None => self.rn.cancel(&mut self.inter, &cx, s.x, s.y, Some(s.t_ms)),
                };
                r.changed |= out.iter().any(|o| matches!(o, Out::Effect(e) if *e != Effect::None));
                messages.extend(self.rn_messages(out));
            } else {
                let effect = match render_phase {
                    Some(phase) => self.inter.drag(&scene, phase, s.x, s.y, s.t_ms),
                    None => self.inter.cancel_touches(&scene),
                };
                r.changed |= effect != Effect::None;
                messages.extend(self.effect_messages(effect));
            }
        }
        // React Native touches, scroll offsets and focus are host state the Scene shows.
        if r.changed || rn {
            self.invalidate(Dirty::Layout);
        } else if self.inter.visual_gen() != vis_before {
            self.invalidate(Dirty::Present);
        }
        let barrier = messages.iter().rev().find_map(|m| m.1);
        for m in &mut messages {
            m.1 = None;
        }
        if let Some(last) = messages.last_mut() {
            last.1 = barrier;
        }
        sends(messages)
    }

    /// A SwiftUI hardware key press: views taking key presses (`onKeyPress`, focusable views) hear it first, above the
    /// topmost sheet's scrim; one that is not handled edits the focused text field.
    fn press(&mut self, p: Press, r: &mut OpReport) -> Result<Vec<Next>, OpError> {
        let Some((scene, _)) = self.scene_and_root() else { return Ok(vec![]) };
        let start = scene.nodes.iter().rposition(|n| n.kind == "scrim").unwrap_or(0);
        let hooks = || scene.nodes[start..].iter().filter_map(|n| n.swift_input.as_ref());
        let targets: Vec<_> = hooks().filter(|t| t.keyboard).map(|t| t.id.clone()).collect();
        let focusable: Vec<_> = hooks().filter(|t| t.focus).map(|t| t.id.clone()).collect();
        if targets.is_empty() && focusable.is_empty() {
            return self.unhandled_press(p, r);
        }
        let event = SwiftInputEvent::Key {
            key: p.key.clone(),
            characters: p.characters.clone(),
            modifiers: p.modifiers,
            phase: p.phase,
            text_focus: self.inter.focus.clone(),
            targets,
            focusable,
        };
        Ok(self.swift_input(event, Some(p), false))
    }

    /// A key press no view handled: the text editing it stands for, if any.
    fn unhandled_press(&mut self, p: Press, r: &mut OpReport) -> Result<Vec<Next>, OpError> {
        if p.phase == KeyPhase::Up {
            return Ok(vec![]);
        }
        const CONTROL_OR_COMMAND: u32 = (1 << 2) | (1 << 4);
        let editing = match p.key.as_str() {
            "\u{8}" | "\u{7f}" => Some("backspace"),
            "\r" => Some("enter"),
            "a" | "A" if p.modifiers & CONTROL_OR_COMMAND != 0 => Some("select_all"),
            "c" | "C" if p.modifiers & CONTROL_OR_COMMAND != 0 => Some("copy"),
            _ => None,
        };
        let event = if let Some(key) = editing {
            KeyboardEvent::Key { key: key.into() }
        } else if p.modifiers & CONTROL_OR_COMMAND == 0 && !p.characters.is_empty() && !p.characters.chars().any(char::is_control) {
            KeyboardEvent::Text { text: p.characters }
        } else {
            return Ok(vec![]);
        };
        self.edit(event, p.source, r)
    }

    /// Text or a named key for the focused field. A person's letters typed while shift is on come out capitalized, as on
    /// the software keyboard; a script's text goes in as given. Either way shift then follows the field's
    /// auto-capitalization.
    fn edit(&mut self, event: KeyboardEvent, source: Source, r: &mut OpReport) -> Result<Vec<Next>, OpError> {
        let Some((scene, root)) = self.scene_and_root() else { return Ok(vec![]) };
        let rejected = |reason: &str| OpError::Rejected { reason: reason.to_string() };
        let event = match event {
            KeyboardEvent::Text { text } if source == Source::Human => KeyboardEvent::Text { text: self.inter.typed_by_hand(&scene, &text) },
            event => event,
        };
        let messages = if self.framework == Framework::ReactNative {
            let cx = RnCtx { scene: &scene, root: &root, keyboard: self.keyboard_height(), clock_ms: self.clock.clock_ms };
            let out = self.rn.keyboard(&mut self.inter, &cx, event).map_err(rejected)?;
            self.rn_messages(out)
        } else {
            let effect = self.inter.keyboard(&scene, event).map_err(rejected)?;
            self.effect_messages(effect)
        };
        r.changed = true;
        self.invalidate(Dirty::Layout);
        Ok(sends(messages))
    }

    /// Dismiss the software keyboard: the focused field loses focus (React Native hears `blur` and the keyboard's
    /// height). Nothing happens without a focused field.
    fn hide_keyboard(&mut self, r: &mut OpReport) -> Vec<Next> {
        if self.framework == Framework::SwiftUi {
            let Some(scene) = self.presented.clone() else { return vec![] };
            r.changed = self.inter.focus.is_some();
            let effect = self.inter.blur_text(&scene);
            self.invalidate(Dirty::Layout);
            return sends(self.effect_messages(effect));
        }
        let before = self.inter.focus.take();
        r.changed = before.is_some();
        self.invalidate(Dirty::Layout);
        if self.framework == Framework::ReactNative {
            return sends(self.rn_messages(focus_change(&self.inter, before, self.keyboard_height())));
        }
        vec![]
    }

    fn pencil(&mut self, x: f64, y: f64, phase: PencilPhase, pose: Option<PencilPose>) -> Vec<Next> {
        let Some(scene) = self.presented.clone() else { return vec![] };
        let wants = |t: &onesim_protocol::SwiftInputTarget| if phase == PencilPhase::DoubleTap { t.pencil_tap } else { t.pencil_squeeze };
        let hit = scene.hit_where(x, y, |n| n.swift_input.as_deref().is_some_and(wants));
        let Some(target) = hit.and_then(|i| scene.nodes[i].swift_input.as_ref()) else { return vec![] };
        self.swift_input(SwiftInputEvent::Pencil { target: target.id.clone(), phase, pose }, None, true)
    }

    /// A `swift_input`, then a step that reads the Guest's answer.
    fn swift_input(&mut self, event: SwiftInputEvent, press: Option<Press>, acts: bool) -> Vec<Next> {
        self.swift_sequence += 1;
        let sequence = self.swift_sequence;
        vec![
            Next::Send(HostMessage::SwiftInput { sequence, event }, Some(Awaiting::InputAnswer)),
            Next::Then(Kind::Answer { sequence, press, acts }),
        ]
    }

    fn answer(&mut self, sequence: u64, press: Option<Press>, acts: bool, r: &mut OpReport) -> Result<Vec<Next>, OpError> {
        match self.swift_answer {
            Some((answered, handled)) if answered == sequence => {
                if handled {
                    r.acted |= acts;
                    return Ok(vec![]);
                }
                match press {
                    Some(p) => self.unhandled_press(p, r),
                    None => Ok(vec![]),
                }
            }
            _ => Err(OpError::Unanswered),
        }
    }

    /// Leaving `active` cancels the touches in progress, as iOS does when an app resigns (React Native's Guest cancels
    /// its own: the host only forgets them). Then one step per phase on the way.
    fn scene_phase(&mut self, to: ScenePhase, r: &mut OpReport) -> Vec<Next> {
        let mut next = Vec::new();
        if self.scene_phase == ScenePhase::Active && to != ScenePhase::Active {
            if let Some(scene) = self.presented.clone() {
                let messages = if self.framework == Framework::ReactNative {
                    let out = self.rn.forget_touches(&mut self.inter, &scene);
                    self.rn_messages(out)
                } else {
                    let effect = self.inter.cancel_touches(&scene);
                    r.changed = effect != Effect::None;
                    self.effect_messages(effect)
                };
                self.invalidate(Dirty::Layout);
                next.extend(sends(messages));
            }
        }
        next.extend(self.scene_phase.steps_to(to).into_iter().map(|p| Next::Then(Kind::PhaseStep(p))));
        next
    }

    /// One scene phase step. SwiftUI and React Native Guests answer it with a tree; a Compose Guest does not.
    fn phase_step(&mut self, phase: ScenePhase, r: &mut OpReport) -> Vec<Next> {
        self.scene_phase = phase;
        r.changed = true;
        let awaiting = (self.framework != Framework::Compose).then_some(Awaiting::ActionReply);
        vec![Next::Send(HostMessage::ScenePhase { phase }, awaiting)]
    }
}

/// The SwiftUI `swift_input` a pointer event also is: hover over views tracking it (innermost first), or a click that
/// moves `@FocusState` (to the focusable view under it, or away). Keys of the software keyboard are not focus changes.
fn swift_pointer(scene: &Scene, ev: PointerEvent) -> Option<SwiftInputEvent> {
    if ev.kind == PointerKind::Hover && scene.nodes.iter().any(|n| n.swift_input.as_ref().is_some_and(|t| t.hover)) {
        let mut targets = Vec::new();
        let mut hit = scene.hit_where(ev.x, ev.y, |n| n.swift_input.as_ref().is_some_and(|t| t.hover) || n.field.is_some() || n.action.is_some());
        while let Some(i) = hit {
            let node = &scene.nodes[i];
            if let Some(target) = node.swift_input.as_ref().filter(|t| t.hover) {
                targets.push(HoverTarget { id: target.id.clone(), x: ev.x - node.bounds.x, y: ev.y - node.bounds.y });
            }
            hit = node.parent;
        }
        return Some(SwiftInputEvent::Hover { x: ev.x, y: ev.y, targets });
    }
    if !matches!(ev.kind, PointerKind::Click | PointerKind::Up) || !scene.nodes.iter().any(|n| n.swift_input.as_ref().is_some_and(|t| t.focus)) {
        return None;
    }
    let mut hit = scene.hit_where(ev.x, ev.y, |n| {
        n.swift_input.as_ref().is_some_and(|t| t.focus) || n.field.is_some() || n.action.is_some() || n.kind == "keyboard" || n.role == Role::Key
    });
    while let Some(i) = hit {
        let node = &scene.nodes[i];
        if node.role == Role::Key || node.kind == "keyboard" {
            return None;
        }
        if node.field.is_some() {
            break;
        }
        if let Some(target) = node.swift_input.as_ref().filter(|t| t.focus) {
            return Some(SwiftInputEvent::Focus { target: Some(target.id.clone()) });
        }
        hit = node.parent;
    }
    Some(SwiftInputEvent::Focus { target: None })
}
