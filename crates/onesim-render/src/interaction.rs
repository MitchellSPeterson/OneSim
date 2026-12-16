//! Transport-agnostic interaction state machine (docs/protocol.md section D/E).
//!
//! Owns scroll offsets, text focus, software-keyboard shift and the press target. Feed it pointer
//! and keyboard events together with the scene they hit; it returns what the transport must do:
//! the native host sends the effect over the guest wire, the browser calls the Swift callbacks.
use crate::scene::{Color, Rect, ScrollInfo, Scene};
use crate::text_links::{Link, TextLinks};
use crate::{autocap, chrome::Keypad, ChromeParams, Role, SheetPos};
use onesim_protocol::{
    Axis, BackEvent, BackPhase, GestureTarget, GestureTouch, KeyboardEvent, PointerEvent, PointerKind, SwipeEdge, TouchPhase,
};
use std::collections::HashMap;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Nothing changed.
    None,
    /// Deliver a button/toggle/link action to the guest.
    Action { id: u64, version: u64 },
    /// Deliver new text for a field to the guest.
    TextInput { field: u64, version: u64, text: String },
    /// Deliver a tap on Compose text at a UTF-16 offset.
    TextClick { id: u64, version: u64, offset: u32 },
    /// Deliver touches to SwiftUI gesture views, in order (protocol section L). Not version-gated.
    Gesture(Vec<GestureTouch>),
    /// Deliver Android system back events to the guest, in order (protocol section X). Not version-gated.
    Back(Vec<BackEvent>),
    /// Only interaction state changed (scroll, focus, shift): re-layout, no guest call.
    Redraw,
}

#[derive(Debug, Default)]
pub struct Interaction {
    /// Scroll offsets by node id; survive across trees.
    pub scroll: HashMap<String, (f64, f64)>,
    /// Detent and drag position of presented sheets by layer id; survive across trees while shown.
    pub sheets: HashMap<String, SheetPos>,
    /// Node id of the focused text field.
    pub focus: Option<String>,
    /// Software keyboard shift state. Key taps, focus and `keyboard` text/backspace update it (auto-capitalization).
    pub shift: bool,
    /// Current tree version; the transport sets it whenever a tree arrives. Stamped on effects.
    pub version: u64,
    /// Node id hit by the last `pointer` (the scroller for scroll events).
    pub hit: Option<String>,
    /// Whether the last `pointer` was an action (control fired or keyboard key tapped).
    pub acted: bool,
    text_selection: crate::text_selection::TextSelection,
    text_links: TextLinks,
    pressed: Option<String>,
    slider_drag: Option<(String, bool)>,
    /// Finger currently scrolling (or holding) a scroller.
    drag: Option<Drag>,
    /// Finger down inside a sheet, before it is clear whether it drags the sheet or scrolls its content.
    pending: Option<SheetDrag>,
    sheet_drag: Option<SheetDrag>,
    /// Scrollers in flight: node id -> (velocity along the axis in pt/s, optional spring target, spring omega).
    motion: HashMap<String, ScrollMotion>,
    /// Remaining scrollbar visibility time (s) per scroller id.
    indicator: HashMap<String, f64>,
    /// Sheet bounce / detent settle spring: layer id -> (velocity, target top, target detent).
    sheet_motion: HashMap<String, (f64, f64, usize)>,
    /// Active or pending interactive left-edge NavigationStack swipe-back.
    pending_nav_back: Option<NavBackDrag>,
    nav_back: Option<NavBackDrag>,
    nav_back_x: Option<(u64, f64)>,
    nav_back_motion: Option<(u64, f64, f64, f64)>,
    /// Liquid Glass press, shimmer, toggle/tab/slider/segmented drag physics.
    glass: crate::glass_interaction::GlassInteraction,
    /// Fingers on SwiftUI gesture views (section L).
    touch: Option<Touch>,
    /// A finger down on a control inside an axis-locked pan (a list row's swipe): the control keeps a tap, the pan
    /// takes the touch once the finger leaves the slop along its axis.
    armed: Option<Armed>,
    /// Time (ms) of the last synthesized touch (`pointer`), so whole gestures never overlap in time.
    clock: f64,
    focus_tree: Option<u64>,
    keypad: Option<Keypad>,
    phone_symbols: bool,
    /// A finger swiping back from a screen edge (Android, section X).
    back: Option<BackSwipe>,
}

/// See `Interaction::back`.
#[derive(Debug, Clone, Copy)]
struct BackSwipe {
    edge: SwipeEdge,
    start: f64,
    width: f64,
    last: (f64, f64, f64),
    /// Whether the guest got the `start` event. A swipe taken over from an app touch sends it with the first move.
    started: bool,
}

impl BackSwipe {
    /// `BackEventCompat.progress`: the distance swiped toward the opposite edge over the screen width (Android's
    /// `BackTouchTracker` with linear progress up to the display width).
    fn progress(&self, x: f64) -> f64 {
        let d = if self.edge == SwipeEdge::Left { x - self.start } else { self.start - x };
        (d / self.width.max(1.0)).clamp(0.0, 1.0)
    }

    fn event(&self, phase: BackPhase, x: f64, y: f64, time: f64) -> BackEvent {
        BackEvent { phase, progress: if phase == BackPhase::Start { 0.0 } else { self.progress(x) }, edge: self.edge, x, y, time }
    }

    /// Released past the trigger distance: the back commits (the system back arrow turned active); otherwise cancel.
    fn release(&self, x: f64, y: f64, time: f64) -> BackEvent {
        let d = self.progress(x) * self.width;
        self.event(if d >= BACK_TRIGGER { BackPhase::Commit } else { BackPhase::Cancel }, x, y, time)
    }
}

/// Width (dp) of the strips along the left and right screen edges where a swipe is the system back gesture
/// (gesture navigation's default back inset).
pub const BACK_EDGE: f64 = 24.0;
/// A back swipe commits when released at least this far (dp) from where it started.
pub const BACK_TRIGGER: f64 = 32.0;

/// A touch sequence owned by SwiftUI gesture views.
#[derive(Debug)]
struct Touch {
    targets: Vec<GestureTarget>,
    /// Whether any target follows a moving finger; if none does, a scroller under it takes a moving touch.
    pans: bool,
    /// The panning targets follow only this axis (a list row's swipe): a finger first moving mostly along the other
    /// axis goes to the scroller under it. Settled once the finger leaves the slop.
    axis: Option<onesim_protocol::Axis>,
    decided: bool,
    start: (f64, f64),
    points: Vec<[f64; 2]>,
    time: f64,
    /// Touch time last reported by `hold`.
    held: f64,
    /// First caller timestamp seen and the touch time it maps to: a touch begun by `pointer` (wall clock) and
    /// continued by `drag` (the transport's clock) keeps one time line.
    base: Option<(f64, f64)>,
}

/// See `Interaction::armed`.
#[derive(Debug)]
struct Armed {
    start: (f64, f64),
    time: f64,
    axis: onesim_protocol::Axis,
    /// The scroller under the finger and its offset at the down, restored if the pan takes over.
    scroll: Option<(String, Option<(f64, f64)>)>,
}

impl Touch {
    /// Move the touch to time `t` on the caller's clock (never backwards).
    fn at(&mut self, t: f64) {
        let (t0, time0) = *self.base.get_or_insert((t, self.time));
        self.time = self.time.max(time0 + (t - t0));
    }
}

/// Scene node kind marking an Android app's window: edge swipes and the back key are system back (section X).
pub const SYSTEM_BACK: &str = "system_back";

/// Time between the lift of the first tap of a synthesized double tap and the second touch (ms).
const DOUBLE_TAP_GAP_MS: f64 = 100.0;
/// A finger must move this far (pt) before a scroller takes a touch from a tap-only gesture view (UIScrollView's slop).
pub(crate) const PAN_SLOP: f64 = 10.0;
/// Finger travel beyond the top edge before pull-to-refresh accepts a release.
const REFRESH_PULL: f64 = 100.0;
/// Synthesized whole gestures (`drag`, `pinch`, `rotate`) move in this many steps, one per frame.
const GESTURE_STEPS: u32 = 8;
const FRAME_MS: f64 = 16.0;
/// A synthesized long press reports the held finger this often (ms).
const HOLD_MS: f64 = 100.0;
/// A resting live finger is reported at most this often (ms).
const LIVE_HOLD_MS: f64 = 50.0;
/// Synthesized two-finger gestures start with the fingers this far apart (pt), side by side.
const FINGER_GAP: f64 = 100.0;

/// Wall-clock milliseconds. ponytail: 0 on wasm32-unknown-unknown (no clock); only the GPU presenter builds there and it sends no input.
pub(crate) fn now_ms() -> f64 {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    return 0.0;
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

#[derive(Debug)]
struct Drag {
    id: String,
    /// Decide the scroll axis on the first move when a pager shares the touch with a vertical scroller.
    pager_start: Option<(f64, f64)>,
    /// Unrubbered offset along the axis: where the content would be without edge resistance.
    raw: f64,
    /// Last finger position along the axis (points).
    last: f64,
    /// A cancellation settles to rest without activating pull-to-refresh.
    may_refresh: bool,
    /// Recent (time ms, finger position) samples for the release velocity.
    samples: Vec<(f64, f64)>,
}

#[derive(Debug, Clone, Copy)]
struct ScrollMotion {
    v: f64,
    to: Option<f64>,
    omega: f64,
}

#[derive(Debug, Clone)]
struct NavBackDrag {
    action: u64,
    start: (f64, f64),
    last_x: f64,
    width: f64,
    samples: Vec<(f64, f64)>,
}

/// A finger gesture on a sheet card.
#[derive(Debug, Clone)]
struct SheetDrag {
    id: String,
    tops: Vec<f64>,
    detent: usize,
    top0: f64,
    dismiss: Option<u64>,
    scrolls_first: bool,
    start: (f64, f64),
    last: f64,
    samples: Vec<(f64, f64)>,
}

/// Dragging down past this fraction of the way from the smallest detent to the screen bottom dismisses.
const SHEET_DISMISS_FRAC: f64 = 0.25;
/// A release projects the sheet this far ahead along the finger's velocity (s).
const SHEET_PROJECT: f64 = 0.15;

/// Drag gesture phases (`Interaction::drag`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragPhase {
    Begin,
    Move,
    End,
}

// UIScrollView feel. ponytail: constants fitted by eye to iOS, the knobs to retune against recordings.
/// Edge resistance coefficient (UIScrollView's rubber band).
const RUBBER: f64 = 0.55;
/// Bounce spring angular frequency, rad/s (fitted to iOS 27.2 UIScrollView bounce captures).
const SPRING: f64 = 10.8;
/// Brisk spring angular frequency, rad/s, for sheet snap, nav back, and animated scrollTo.
const SNAP_OMEGA: f64 = 18.0;
/// Duration (s) scroll indicators linger after scroll ends before fading out.
const INDICATOR_LINGER: f64 = 0.6;
/// Sheet / switch / lock rubber-band characteristic dimension.
const SHEET_RUBBER_DIM: f64 = 200.0;
/// Tight upward sheet rubber-band dimension above `.large` so dragging up keeps the card below the status bar / Dynamic Island.
const SHEET_UP_RUBBER_DIM: f64 = 14.0;
/// Below this speed (pt/s) motion stops.
const MIN_V: f64 = 10.0;
/// Release velocity uses the finger samples of this window (ms); an older last sample means the
/// finger rested before lifting, so no fling.
const VELOCITY_WINDOW: f64 = 100.0;

/// Displayed overshoot for `x` points dragged past an edge of a `d`-point viewport.
pub fn rubber(x: f64, d: f64) -> f64 {
    if !x.is_finite() || !d.is_finite() || x <= 0.0 || d <= 0.0 {
        return 0.0;
    }
    (1.0 - 1.0 / (x * RUBBER / d + 1.0)) * d
}

/// Offset as shown for a raw (unresisted) offset within `[0, max]`.
fn shown(raw: f64, max: f64, d: f64) -> f64 {
    if raw < 0.0 {
        -rubber(-raw, d)
    } else if raw > max {
        max + rubber(raw - max, d)
    } else {
        raw
    }
}

/// Inverse of `shown`: picking up content mid-bounce keeps it under the finger.
fn unshown(o: f64, max: f64, d: f64) -> f64 {
    let un = |f: f64| f * d / (RUBBER * (d - f).max(1e-6));
    if o < 0.0 {
        -un(-o)
    } else if o > max {
        max + un(o - max)
    } else {
        o
    }
}

/// Advance one scroller by `dt` seconds: exponential momentum inside `[0, max]`, a critically
/// damped spring back to the edge outside it, or a spring to `to` when given. Returns the new
/// (offset, velocity); velocity 0 = at rest.
#[allow(dead_code)]
pub fn step(o: f64, v: f64, max: f64, dt: f64, to: Option<f64>) -> (f64, f64) {
    step_with(o, v, max, dt, to, 0.998, true, SPRING)
}

/// Configurable scroller physics step supporting `UIScrollView.DecelerationRate` (`0.998` normal,
/// `0.99` fast), `bounces`, and custom spring angular frequency `omega`.
#[allow(clippy::too_many_arguments)]
pub fn step_with(
    mut o: f64,
    mut v: f64,
    max: f64,
    dt: f64,
    to: Option<f64>,
    decel_rate: f64,
    bounce: bool,
    omega: f64,
) -> (f64, f64) {
    if !o.is_finite() {
        o = 0.0;
    }
    if !v.is_finite() {
        v = 0.0;
    }
    let max = if max.is_finite() { max.max(0.0) } else { 0.0 };
    let dt = if dt.is_finite() { dt.clamp(0.0, 60.0) } else { 0.0 };
    let decel_rate = if decel_rate.is_finite() { decel_rate } else { 0.998 };
    let decel = -(decel_rate.clamp(0.9, 0.9999).ln()) * 1000.0;
    let h = 0.001;
    let decay = (-decel * h).exp();
    let omega = if omega.is_finite() { omega.max(1.0) } else { SPRING };
    for _ in 0..(dt / h).round().max(1.0) as usize {
        if !bounce && to.is_none() {
            o = o.clamp(0.0, max);
            if (o <= 0.0 && v <= 0.0) || (o >= max && v >= 0.0) {
                return (o, 0.0);
            }
        }
        let edge = to.unwrap_or(o.clamp(0.0, max));
        if to.is_none() && (o - edge).abs() < 1e-9 {
            v *= decay;
            if v.abs() < MIN_V {
                return (o, 0.0);
            }
        } else {
            let x = o - edge;
            if x.abs() < 0.1 && v.abs() < MIN_V {
                return (edge, 0.0);
            }
            v += (-omega * omega * x - 2.0 * omega * v) * h;
        }
        o += v * h;
        if !bounce && to.is_none() {
            let clamped = o.clamp(0.0, max);
            if clamped != o {
                return (clamped, 0.0);
            }
        }
    }
    (o, v)
}

fn spring_step(mut x: f64, mut v: f64, target: f64, omega: f64, dt: f64) -> (f64, f64) {
    let h = 0.001;
    let omega = omega.max(1.0);
    for _ in 0..(dt / h).round().max(1.0) as usize {
        let d = x - target;
        if d.abs() < 0.15 && v.abs() < 8.0 {
            return (target, 0.0);
        }
        v += (-omega * omega * d - 2.0 * omega * v) * h;
        x += v * h;
    }
    (x, v)
}

fn can_bounce(info: &ScrollInfo) -> bool {
    if !info.bounces {
        return false;
    }
    if info.vertical {
        info.bounce_vertical && (info.max.1 > 0.0 || info.always_bounce_vertical)
    } else {
        info.bounce_horizontal && (info.max.0 > 0.0 || info.always_bounce_horizontal)
    }
}

fn release_velocity(samples: &[(f64, f64)], t: f64, last: f64, invert: bool) -> f64 {
    let fresh = samples.last().is_some_and(|s| t - s.0 <= VELOCITY_WINDOW);
    if !fresh {
        return 0.0;
    }
    let sign = if invert { -1.0 } else { 1.0 };
    let recent: Vec<(f64, f64)> = samples
        .iter()
        .copied()
        .filter(|s| t - s.0 <= VELOCITY_WINDOW)
        .collect();
    if recent.len() >= 2 {
        let mut num = 0.0;
        let mut den = 0.0;
        for (idx, w) in recent.windows(2).enumerate() {
            let dt = (w[1].0 - w[0].0) / 1000.0;
            if dt > 0.0005 {
                let weight = (idx + 1) as f64;
                num += weight * ((w[1].1 - w[0].1) / dt);
                den += weight;
            }
        }
        if den > 0.0 {
            return sign * (num / den);
        }
    }
    match samples.first() {
        Some(a) if t > a.0 => sign * (last - a.1) / ((t - a.0) / 1000.0),
        _ => 0.0,
    }
}

fn rubber_deriv(overshoot: f64, dim: f64) -> f64 {
    if !overshoot.is_finite() || overshoot <= 0.0 {
        return 1.0;
    }
    let d = if dim.is_finite() { dim.max(1.0) } else { 1.0 };
    let k = 1.0 + RUBBER * overshoot / d;
    RUBBER / (k * k)
}

/// Paging rest offsets: `0, page, 2*page, ...` up to `max`, plus `max` when it is not already a stop.
pub fn page_stops(page: f64, max: f64) -> Vec<f64> {
    if page <= 0.0 {
        return if max > 0.0 { vec![0.0, max] } else { vec![0.0] };
    }
    let mut stops = Vec::new();
    let mut x = 0.0;
    let mut guard = 0;
    while x <= max && guard < 100_000 {
        stops.push(x);
        x += page;
        guard += 1;
    }
    if stops.last().is_none_or(|s| (max - *s).abs() > 0.5) {
        stops.push(max);
    }
    stops
}

/// Closest stop. Ties go to the lower stop.
pub fn nearest_stop(offset: f64, stops: &[f64]) -> f64 {
    let Some(&first) = stops.first() else { return offset };
    let mut best = first;
    let mut best_d = (offset - best).abs();
    for &s in stops.iter().skip(1) {
        let d = (offset - s).abs();
        if d < best_d || ((d - best_d).abs() <= 1e-9 && s < best) {
            best = s;
            best_d = d;
        }
    }
    best
}

/// Offset that puts `content` (a target's position in the scrolled content) at the same anchor as the viewport.
pub fn scroll_anchor_offset(content: f64, viewport: f64, target: f64, anchor: f64, max: f64) -> f64 {
    (content - (viewport - target) * anchor).clamp(0.0, max)
}

/// Rest stops for a paging, snap-to-offsets/interval, or view-aligned scroller. Empty when it has none.
fn scroll_rest_stops(scene: &Scene, index: usize) -> Vec<f64> {
    let n = &scene.nodes[index];
    let Some(info) = n.scroll.as_ref() else { return vec![] };
    let (_, max, dim, ..) = axis(n, info.offset, 0.0, 0.0);
    if let Some(page) = info.page {
        return page_stops(page, max);
    }
    if !info.snap_offsets.is_empty() {
        return info.snap_offsets.iter().map(|s| s.clamp(0.0, max)).collect();
    }
    if let Some(interval) = info.snap_interval.filter(|&x| x > 0.5) {
        let align_shift = match info.snap_alignment {
            crate::scene::SnapAlignment::Start => 0.0,
            crate::scene::SnapAlignment::Center => -((dim - interval) * 0.5).max(0.0),
            crate::scene::SnapAlignment::End => -(dim - interval).max(0.0),
        };
        return page_stops(interval, max)
            .into_iter()
            .map(|s| (s + align_shift).clamp(0.0, max))
            .collect();
    }
    if !info.aligned {
        return vec![];
    }
    let mut stops = vec![0.0];
    let base = if info.vertical { n.bounds.y } else { n.bounds.x };
    let off = if info.vertical { info.offset.1 } else { info.offset.0 };
    for (j, t) in scene.nodes.iter().enumerate() {
        if j == index || !t.scroll_target || !under(scene, j, index) {
            continue;
        }
        let main = if info.vertical { t.bounds.y } else { t.bounds.x };
        stops.push((main - base + off).clamp(0.0, max));
    }
    stops
}

fn under(scene: &Scene, mut i: usize, ancestor: usize) -> bool {
    while let Some(p) = scene.nodes[i].parent {
        if p == ancestor {
            return true;
        }
        i = p;
    }
    false
}

impl Interaction {
    /// Whether the scroller `id` is still moving on its own (momentum or a bounce).
    pub fn moving(&self, id: &str) -> bool {
        self.motion.contains_key(id)
    }

    /// Whether any scroller is still moving on its own (momentum or a bounce): `tick` has more to do.
    pub fn scrolling(&self) -> bool {
        !self.motion.is_empty()
    }

    /// Whether any physics animation, detent snap, nav swipe settle, indicator fade, or glass spring is still running.
    pub fn has_active_motion(&self) -> bool {
        !self.motion.is_empty()
            || !self.sheet_motion.is_empty()
            || self.nav_back_motion.is_some()
            || !self.indicator.is_empty()
            || self.glass.has_active_motion()
    }

    pub fn visual_gen(&self) -> u64 {
        self.glass.visual_gen
    }

    pub fn take_drag_commit_rects(&mut self) -> Vec<(String, Rect)> {
        self.glass.take_drag_commit_rects()
    }

    pub fn take_drag_commit_fills(&mut self) -> Vec<(String, Color)> {
        self.glass.take_drag_commit_fills()
    }

    pub fn active_control_lifts(&self, scene: &Scene) -> Vec<(String, f32)> {
        self.glass.active_control_lifts(scene)
    }

    pub(crate) fn note_glass_pointer(&mut self, scene: &Scene, ev: &PointerEvent) {
        self.glass.note_pointer(scene, ev);
    }

    pub(crate) fn note_glass_drag(&mut self, scene: &Scene, phase: DragPhase, x: f64, y: f64) {
        self.glass.note_press_drag(scene, phase, x, y);
    }

    pub(crate) fn cancel_glass(&mut self, scene: &Scene) {
        self.glass.cancel_all(scene);
    }

    pub(crate) fn has_tab_drag(scene: &Scene, x: f64, y: f64) -> bool {
        crate::glass_interaction::GlassInteraction::has_tab_bar_at(scene, x, y)
    }

    pub(crate) fn last_committed_tab(&self) -> Option<&str> {
        self.glass.last_committed_tab()
    }

    pub fn pressed_id(&self) -> Option<&str> {
        self.pressed.as_deref()
    }

    /// Apply interactive glass press/drag lenses and dim non-glass pressed buttons/keys during live pointer hold.
    pub fn apply_pressed(&self, scene: &mut Scene) {
        self.glass.apply(scene);
        let Some(id) = self.pressed.as_deref() else { return };
        let Some(root) = scene.nodes.iter().position(|n| n.id == id && matches!(n.role, Role::Button | Role::Key)) else {
            return;
        };
        if self.glass.owns_pressed_node(&scene.nodes, root) {
            return;
        }
        let mut sub = vec![false; scene.nodes.len()];
        sub[root] = true;
        scene.nodes[root].opacity *= 0.65;
        for i in (root + 1)..scene.nodes.len() {
            if scene.nodes[i].parent.is_some_and(|p| sub[p]) {
                sub[i] = true;
                scene.nodes[i].opacity *= 0.65;
            }
        }
    }

    /// Append transient auto-fading UIScrollView scrollbars for scrollers with recent activity.
    pub fn apply_scroll_indicators(&self, scene: &mut Scene) {
        if self.indicator.is_empty() {
            return;
        }
        let dark = scene.appearance == onesim_protocol::Appearance::Dark;
        let color = if dark {
            Color::rgba(1.0, 1.0, 1.0, 0.38)
        } else {
            Color::rgba(0.0, 0.0, 0.0, 0.35)
        };
        let mut inserts: Vec<(usize, usize, crate::Node)> = Vec::new();
        for (idx, n) in scene.nodes.iter().enumerate() {
            let Some(info) = n.scroll.as_ref() else { continue };
            if !info.shows_indicators {
                continue;
            }
            let Some(&rem) = self.indicator.get(&n.id) else { continue };
            let active = self.drag.as_ref().is_some_and(|d| d.id == n.id) || self.motion.contains_key(&n.id);
            let fade = if active { 1.0 } else { (rem / 0.35).clamp(0.0, 1.0) };
            if fade <= 0.01 {
                continue;
            }
            let (max_axis, dim, offset) = if info.vertical {
                (info.max.1, n.bounds.h, info.offset.1)
            } else {
                (info.max.0, n.bounds.w, info.offset.0)
            };
            if max_axis <= 0.5 || dim <= 12.0 {
                continue;
            }
            let ratio = (dim / (dim + max_axis)).clamp(0.0, 1.0);
            let min_thumb = 30.0_f64.min(dim * 0.4);
            let base_thumb = (dim * ratio).max(min_thumb).min(dim - 6.0);
            let over = if offset < 0.0 { -offset } else if offset > max_axis { offset - max_axis } else { 0.0 };
            let thumb_len = (base_thumb - over).max(16.0).min(dim - 6.0);
            let travel = (dim - 6.0 - thumb_len).max(0.0);
            let frac = (offset / max_axis).clamp(0.0, 1.0);
            let pos = 3.0 + frac * travel;
            let bounds = if info.vertical {
                Rect { x: n.bounds.x + n.bounds.w - 6.0, y: n.bounds.y + pos, w: 3.0, h: thumb_len }
            } else {
                Rect { x: n.bounds.x + pos, y: n.bounds.y + n.bounds.h - 6.0, w: thumb_len, h: 3.0 }
            };
            let mut bar = crate::Node::new(format!("{}#scrollbar", n.id), "scrollbar");
            bar.bounds = bounds;
            bar.radius = 1.5;
            bar.fill = Some(Color { a: color.a * fade as f32, ..color });
            bar.inspect = false;
            let mut set = vec![false; scene.nodes.len()];
            set[idx] = true;
            let mut end = idx + 1;
            for j in (idx + 1)..scene.nodes.len() {
                if scene.nodes[j].parent.is_some_and(|p| set[p]) {
                    set[j] = true;
                    end = j + 1;
                }
            }
            inserts.push((end, idx, bar));
        }
        if inserts.is_empty() {
            return;
        }
        inserts.sort_by_key(|x| x.0);
        let orig = std::mem::take(&mut scene.nodes);
        let mut remap = Vec::with_capacity(orig.len());
        let mut ins_it = inserts.into_iter().peekable();
        for (i, node) in orig.into_iter().map(Some).chain(std::iter::once(None)).enumerate() {
            while let Some((_, parent, mut bar)) = ins_it.next_if(|&(at, _, _)| at == i) {
                bar.parent = remap.get(parent).copied();
                scene.nodes.push(bar);
            }
            let Some(mut node) = node else { break };
            node.parent = node.parent.map(|p| remap[p]);
            remap.push(scene.nodes.len());
            scene.nodes.push(node);
        }
    }

    /// Animate a programmatic `scrollTo` smoothly toward `target` using iOS spring dynamics.
    pub fn scroll_to_animated(&mut self, id: String, cur: (f64, f64), target: (f64, f64), vertical: bool) {
        self.drag = None;
        self.scroll.insert(id.clone(), cur);
        let to = if vertical { target.1 } else { target.0 };
        self.motion.insert(id.clone(), ScrollMotion { v: 0.0, to: Some(to), omega: SNAP_OMEGA });
        self.indicator.insert(id, INDICATOR_LINGER);
    }

    pub fn has_drag_target(&self) -> bool {
        self.slider_drag.is_some() || self.drag.is_some() || self.nav_back.is_some() || self.glass.has_drag()
    }
    /// A finger is on a scroller or one is still moving: layout should show overscroll
    /// (`SceneParams::overscroll`).
    pub fn live(&self) -> bool {
        self.drag.is_some() || !self.motion.is_empty()
    }

    /// Chrome parameters for the next layout (pair with `focus.as_deref()`).
    pub fn chrome(&self) -> ChromeParams {
        ChromeParams {
            keyboard: self.focus.is_some(),
            shift: self.shift,
            keypad: self.keypad.is_some(),
            phone_symbols: self.phone_symbols,
            nav_back_x: self.nav_back_x.map(|(_, x)| x),
        }
    }

    /// Apply guest focus requests once per tree. Unbound inputs keep host-owned focus.
    pub fn sync_text_focus(&mut self, scene: &Scene, version: u64) -> bool {
        if self.focus_tree == Some(version) {
            return false;
        }
        self.focus_tree = Some(version);
        let inputs = || scene.nodes.iter().filter(|n| n.field.is_some() && !n.disabled && n.kind == "text_field");
        let requested = || inputs().filter(|n| n.input.as_ref().and_then(|i| i.focused) == Some(true));
        let next = requested().find(|n| self.focus.as_ref() == Some(&n.id))
            .or_else(|| requested().next())
            .or_else(|| inputs().find(|n| self.focus.as_ref() == Some(&n.id) && n.input.as_ref().and_then(|i| i.focused).is_none()));
        self.set_text_focus(next)
    }

    fn set_text_focus(&mut self, node: Option<&crate::Node>) -> bool {
        let focus = node.map(|n| n.id.clone());
        let keypad = node.and_then(|n| Keypad::for_input(n.input.as_deref()?));
        if self.focus == focus && self.keypad == keypad {
            return false;
        }
        self.focus = focus;
        self.keypad = keypad;
        self.phone_symbols = false;
        self.shift = node.is_some_and(|n| input_shift(n, n.value.as_deref().unwrap_or_default()));
        true
    }

    /// `click` = down + up. A hit on a text field focuses it; any other click unfocuses. `scroll`
    /// hits the scroller and never reaches the guest.
    pub fn pointer(&mut self, scene: &Scene, ev: PointerEvent) -> Effect {
        self.forget_gone(scene);
        self.hit = None;
        self.acted = false;
        if ev.kind == PointerKind::Hover {
            let hovered = Link::at(scene, ev.x, ev.y);
            let changed = hovered != self.text_links.hovered;
            self.text_links.hovered = hovered;
            return if changed { Effect::Redraw } else { Effect::None };
        }
        if ev.kind == PointerKind::Cancel {
            return self.cancel_touches(scene);
        }
        let link = Link::at(scene, ev.x, ev.y);
        let (link_release, link_changed) = match ev.kind {
            PointerKind::Down => {
                let changed = self.text_links.pressed != link;
                self.text_links.pressed = link.clone();
                (true, changed)
            }
            PointerKind::Up => {
                let pressed = self.text_links.pressed.take();
                (link.is_none() || pressed == link, pressed.is_some())
            }
            _ => (true, false),
        };
        let link_blurred = matches!(ev.kind, PointerKind::Click | PointerKind::Down)
            && self.text_links.focused.as_ref().is_some_and(|focused| Some(focused) != link.as_ref())
            && self.text_links.focused.take().is_some();
        if ev.kind == PointerKind::Drag {
            if let Some(mut swipe) = Self::back_swipe_at(scene, ev.x) {
                // A whole back swipe: start, one progress per frame, then commit or cancel where the finger lifts.
                self.text_selection.cancel_press();
                self.pressed = None;
                let t0 = now_ms().max(self.clock);
                let mut out = vec![swipe.event(BackPhase::Start, ev.x, ev.y, t0)];
                let mut t = t0;
                for i in 1..=GESTURE_STEPS {
                    let f = f64::from(i) / f64::from(GESTURE_STEPS);
                    t += FRAME_MS;
                    out.push(swipe.event(BackPhase::Progress, ev.x + ev.dx * f, ev.y + ev.dy * f, t));
                }
                t += FRAME_MS;
                swipe.last = (ev.x + ev.dx, ev.y + ev.dy, t);
                out.push(swipe.release(ev.x + ev.dx, ev.y + ev.dy, t));
                self.clock = t;
                self.acted = true;
                return Effect::Back(out);
            }
        }
        if !matches!(ev.kind, PointerKind::Scroll | PointerKind::Drag | PointerKind::Hover | PointerKind::Cancel) {
            self.glass.note_pointer(scene, &ev);
        }
        if let Some(e) = self.gesture_pointer(scene, &ev) {
            return e;
        }
        if let Some(id) = self.text_selection.pointer_control(scene, ev) {
            self.hit = Some(id);
            self.acted = matches!(ev.kind, PointerKind::Click | PointerKind::Up);
            return Effect::Redraw;
        }
        let selected = match ev.kind {
            PointerKind::Down => {
                self.text_selection.down(scene, ev.x, ev.y, now_ms());
                None
            }
            PointerKind::LongPress if ev.duration.unwrap_or(1.0) >= 0.5 => self.text_selection.word(scene, ev.x, ev.y),
            PointerKind::Up => self.text_selection.release(scene, ev.x, ev.y, now_ms()),
            _ => None,
        };
        if let Some(id) = selected {
            self.pressed = None;
            self.hit = Some(id);
            return Effect::Redraw;
        }
        let cleared_selection = matches!(ev.kind, PointerKind::Click | PointerKind::Up) && self.text_selection.clear();
        if let Some(e) = self.slide(scene, &ev) {
            return e;
        }
        if ev.kind == PointerKind::Drag {
            // One whole gesture; the end time is long after the last move, so there is no fling.
            let (ex, ey) = (ev.x + ev.dx, ev.y + ev.dy);
            self.drag(scene, DragPhase::Begin, ev.x, ev.y, 0.0);
            self.drag(scene, DragPhase::Move, ex, ey, 16.0);
            let e = self.drag(scene, DragPhase::End, ex, ey, 1000.0);
            self.pressed = None;
            return if matches!(e, Effect::Action { .. }) { self.acted = true; e } else if self.hit.is_some() { Effect::Redraw } else { Effect::None };
        }
        if ev.kind == PointerKind::Scroll {
            let Some(i) = scene.scroll_target_where(ev.x, ev.y, |n| n.pager.is_none()) else { return Effect::None };
            let n = &scene.nodes[i];
            let info = n.scroll.as_ref().expect("scroll_target has scroll");
            if n.scroll_disabled {
                return Effect::None;
            }
            let (ox, oy) = info.offset;
            let raw = ((ox + ev.dx).clamp(0.0, info.max.0), (oy + ev.dy).clamp(0.0, info.max.1));
            self.motion.remove(&n.id);
            self.hit = Some(n.id.clone());
            self.scroll.insert(n.id.clone(), raw);
            if raw != info.offset && info.shows_indicators {
                self.indicator.insert(n.id.clone(), INDICATOR_LINGER);
            }
            return if raw == info.offset { Effect::None } else { Effect::Redraw };
        }
        // A touch on moving content stops it (and is not a tap); lifting releases it.
        if ev.kind == PointerKind::Down {
            if let Some(n) = scene.scroll_target(ev.x, ev.y).map(|i| &scene.nodes[i]) {
                if self.motion.remove(&n.id).is_some() {
                    self.glass.cancel_held_presses();
                    self.catch(n, ev.x, ev.y);
                    return Effect::Redraw;
                }
            }
        }
        if ev.kind == PointerKind::Up {
            if let Some(d) = self.drag.take() {
                if scene.nodes.iter().any(|n| n.id == d.id && n.pager.is_some()) {
                    self.scroll.remove(&d.id);
                }
                return Effect::Redraw;
            }
        }
        let hit = scene.hit_test(ev.x, ev.y).map(|i| &scene.nodes[i]);
        self.hit = hit.map(|n| n.id.clone());
        let on_keyboard = scene.nodes.iter().any(|n| n.kind == "keyboard" && n.bounds.contains(ev.x, ev.y));
        let key = hit.filter(|n| n.role == Role::Key).and_then(|n| n.label.clone());
        let shifted = scene.nodes.iter().any(|n| n.kind == "keyboard" && n.value.as_deref() == Some("shift"));
        let released = match ev.kind {
            PointerKind::Down => {
                self.pressed = self.hit.clone();
                false
            }
            PointerKind::Up => self.pressed.take().is_some_and(|p| Some(&p) == self.hit.as_ref()),
            _ => true,
        };
        let fire = if released { hit.and_then(|n| n.action) } else { None };
        if let Some(label) = key.filter(|_| released) {
            self.acted = true;
            return self.press_key(&label, shifted, scene);
        }
        let before = (self.focus.clone(), self.shift);
        let previous = self.focused_field(scene);
        let mut focus_action = None;
        if ev.kind != PointerKind::Down && !on_keyboard {
            let next = hit.filter(|n| n.field.is_some() && !n.disabled);
            // A control can move or clear a bound focus explicitly in its action.
            let retain = fire.is_some() && previous.is_some_and(|n| n.input.as_ref().is_some_and(|i| i.focused.is_some()));
            if !retain && self.set_text_focus(next) {
                focus_action = next.and_then(|n| n.input.as_ref()?.focus_action)
                    .or_else(|| previous.and_then(|n| n.input.as_ref()?.blur_action));
            }
        }
        if let Some(id) = fire.or(focus_action) {
            self.acted = fire.is_some();
            return Effect::Action { id, version: self.version };
        }
        if released && link_release && matches!(ev.kind, PointerKind::Click | PointerKind::Up) {
            if let Some((id, offset)) = hit.and_then(|n| {
                let layout = n.compose_text.as_ref()?;
                let text = &n.text.as_ref()?.text;
                let offset = layout.click_offset(text, ev.x - n.bounds.x, ev.y - n.bounds.y)?;
                Some((layout.action?, offset as u32))
            }) {
                self.acted = true;
                return Effect::TextClick { id, version: self.version, offset };
            }
        }
        if link_changed || link_blurred || cleared_selection || before != (self.focus.clone(), self.shift) {
            Effect::Redraw
        } else {
            Effect::None
        }
    }

    pub fn compose_link_focused(&self, scene: &Scene) -> bool {
        self.text_links.focused_in(scene).is_some()
    }

    pub fn styled_compose_tree<'a>(&self, root: &'a onesim_protocol::ViewNode) -> std::borrow::Cow<'a, onesim_protocol::ViewNode> {
        self.text_links.styled_tree(root)
    }

    /// Apply host-side selection highlights to a freshly laid out scene.
    pub fn apply_text_selection(&self, scene: &mut Scene) {
        self.text_selection.apply(scene);
    }

    pub fn take_selection_output(&mut self) -> Option<crate::SelectionOutput> {
        self.text_selection.take_output()
    }

    /// A tap (click / up) or a drag starting on a slider sets its value where the finger ends.
    fn slide(&mut self, scene: &Scene, ev: &PointerEvent) -> Option<Effect> {
        if !matches!(ev.kind, PointerKind::Click | PointerKind::Up | PointerKind::Drag) {
            return None;
        }
        let n = scene.hit_test(ev.x, ev.y).map(|i| &scene.nodes[i]).filter(|n| n.role == Role::Slider)?;
        if ev.kind == PointerKind::Click && n.slider_drag_only {
            return None;
        }
        self.slide_to(n, if ev.kind == PointerKind::Drag { ev.x + ev.dx } else { ev.x }, "")
    }

    fn slide_to(&mut self, n: &crate::Node, x: f64, phase: &str) -> Option<Effect> {
        let ((lo, hi, thumb), field) = (n.range?, n.field?);
        let frac = ((x - n.bounds.x - thumb / 2.0) / (n.bounds.w - thumb).max(1.0)).clamp(0.0, 1.0);
        let frac = if n.slider_rtl { 1.0 - frac } else { frac };
        let value = if n.slider_editing { lo * (1.0 - frac) + hi * frac } else { lo + frac * (hi - lo) };
        self.pressed = None;
        self.hit = Some(n.id.clone());
        self.acted = true;
        Some(Effect::TextInput { field, version: self.version, text: format!("{phase}{value}") })
    }

    /// Drop scroll state of scrollers that left the screen. Node ids are positional, so the next
    /// screen pushed at the same depth reuses them; like the guest's `@State`, a popped screen's
    /// offsets must not carry over (iOS starts every pushed view at the top).
    fn forget_gone(&mut self, scene: &Scene) {
        self.glass.forget_gone(scene);
        let has_scroll = !self.scroll.is_empty() || !self.motion.is_empty() || self.drag.is_some() || !self.indicator.is_empty();
        let has_sheet = !self.sheets.is_empty() || self.pending.is_some() || self.sheet_drag.is_some() || !self.sheet_motion.is_empty();
        let has_nav = self.pending_nav_back.is_some() || self.nav_back.is_some() || self.nav_back_x.is_some() || self.nav_back_motion.is_some();
        if !has_scroll && !has_sheet && !has_nav {
            return;
        }
        if has_scroll {
            let live: std::collections::HashSet<&str> = scene.nodes.iter().filter(|n| n.scroll.is_some()).map(|n| n.id.as_str()).collect();
            self.scroll.retain(|id, _| live.contains(id.as_str()));
            self.motion.retain(|id, _| live.contains(id.as_str()));
            self.indicator.retain(|id, _| live.contains(id.as_str()));
            if self.drag.as_ref().is_some_and(|d| !live.contains(d.id.as_str())) {
                self.drag = None;
            }
        }
        if has_sheet {
            let sheets: std::collections::HashSet<&str> = scene.nodes.iter().filter(|n| n.sheet.is_some()).map(|n| n.id.as_str()).collect();
            self.sheets.retain(|id, _| sheets.contains(id.as_str()));
            self.sheet_motion.retain(|id, _| sheets.contains(id.as_str()));
            if self.pending.as_ref().or(self.sheet_drag.as_ref()).is_some_and(|d| !sheets.contains(d.id.as_str())) {
                self.pending = None;
                self.sheet_drag = None;
            }
        }
        if has_nav {
            let act_exists = |a: u64| scene.nodes.iter().any(|n| n.nav_back == Some(a));
            if self.pending_nav_back.as_ref().is_some_and(|b| !act_exists(b.action)) {
                self.pending_nav_back = None;
            }
            if self.nav_back.as_ref().is_some_and(|b| !act_exists(b.action)) {
                self.nav_back = None;
            }
            if self.nav_back_x.is_some_and(|(a, _)| !act_exists(a)) {
                self.nav_back_x = None;
            }
            if self.nav_back_motion.is_some_and(|(a, ..)| !act_exists(a)) {
                self.nav_back_motion = None;
            }
        }
    }

    fn catch(&mut self, n: &crate::Node, x: f64, y: f64) {
        let info = n.scroll.as_ref().expect("scroller");
        let (o, max, d, f) = axis(n, info.offset, x, y);
        self.drag = Some(Drag { id: n.id.clone(), pager_start: None, raw: unshown(o, max, d), last: f, may_refresh: true, samples: vec![] });
    }

    /// A finger drag (touch scrolling). `Begin` at the touch-down point, `Move` as it moves, `End`
    /// when it lifts; `t` is the event time in ms. The content follows the finger, rubber-banding
    /// past the edges; on release it carries on with the finger's velocity (see `tick`).
    pub fn drag(&mut self, scene: &Scene, phase: DragPhase, x: f64, y: f64, t: f64) -> Effect {
        self.forget_gone(scene);
        let link_cancelled = self.text_links.pressed.take().is_some();
        let effect = self.drag_inner(scene, phase, x, y, t);
        if link_cancelled && effect == Effect::None { Effect::Redraw } else { effect }
    }

    pub(crate) fn has_nav_back(scene: &Scene, x: f64, y: f64) -> bool {
        Self::nav_back_at(scene, x, y).is_some()
    }

    fn nav_back_at(scene: &Scene, x: f64, y: f64) -> Option<NavBackDrag> {
        if x > BACK_EDGE || scene.has_system_back() {
            return None;
        }
        let modal = scene
            .nodes
            .iter()
            .rposition(|n| matches!(n.kind, "scrim" | "sheet" | "cover" | "alert" | "popover" | "menu"));
        let (idx, n) = scene
            .nodes
            .iter()
            .enumerate()
            .rev()
            .find(|(_, n)| n.nav_back.is_some() && n.bounds.contains(x, y))?;
        if modal.is_some_and(|m| m > idx) {
            return None;
        }
        Some(NavBackDrag {
            action: n.nav_back?,
            start: (x, y),
            last_x: x,
            width: n.bounds.w.max(1.0),
            samples: vec![],
        })
    }

    fn nav_back_drag(&mut self, scene: &Scene, phase: DragPhase, x: f64, y: f64, t: f64) -> Option<Effect> {
        match phase {
            DragPhase::Begin => {
                self.nav_back_motion = None;
                self.pending_nav_back = Self::nav_back_at(scene, x, y);
                if let Some(p) = &mut self.pending_nav_back {
                    p.samples.push((t, x));
                }
                None
            }
            DragPhase::Move => {
                if let Some(mut p) = self.pending_nav_back.take() {
                    let dx = x - p.start.0;
                    let dy = (y - p.start.1).abs();
                    if dx > 4.0 && dx >= dy {
                        if let Some(touch) = self.touch.take() {
                            self.armed = None;
                            p.samples.push((t, x));
                            p.last_x = x;
                            self.drag = None;
                            self.nav_back_x = Some((p.action, dx.clamp(0.0, p.width)));
                            self.nav_back = Some(p);
                            return Some(Effect::Gesture(vec![Self::touch_event(&touch, TouchPhase::Cancel)]));
                        }
                        self.drag = None;
                        self.pressed = None;
                        self.glass.cancel_all(scene);
                        p.last_x = x;
                        p.samples.push((t, x));
                        self.nav_back_x = Some((p.action, dx.clamp(0.0, p.width)));
                        self.nav_back = Some(p);
                        return Some(Effect::Redraw);
                    } else if dy <= 4.0 && dx >= -4.0 {
                        p.samples.push((t, x));
                        self.pending_nav_back = Some(p);
                    }
                    return None;
                }
                let b = self.nav_back.as_mut()?;
                b.last_x = x;
                b.samples.push((t, x));
                b.samples.retain(|s| t - s.0 <= VELOCITY_WINDOW);
                let dx = (x - b.start.0).clamp(0.0, b.width);
                self.nav_back_x = Some((b.action, dx));
                Some(Effect::Redraw)
            }
            DragPhase::End => {
                self.pending_nav_back = None;
                let b = self.nav_back.take()?;
                let v = release_velocity(&b.samples, t, b.last_x, false);
                let dx = (x - b.start.0).clamp(0.0, b.width);
                if dx + v * 0.25 > b.width * 0.5 {
                    self.nav_back_x = None;
                    self.nav_back_motion = None;
                    self.acted = true;
                    return Some(Effect::Action { id: b.action, version: self.version });
                }
                self.nav_back_x = Some((b.action, dx));
                self.nav_back_motion = Some((b.action, dx, v, 0.0));
                Some(Effect::Redraw)
            }
        }
    }

    fn drag_inner(&mut self, scene: &Scene, phase: DragPhase, x: f64, y: f64, t: f64) -> Effect {
        self.glass.note_press_drag(scene, phase, x, y);
        if let Some(e) = self.back_drag(scene, phase, x, y, t) {
            return e;
        }
        if let Some(e) = self.nav_back_drag(scene, phase, x, y, t) {
            return e;
        }
        if let Some(e) = self
            .glass
            .switch_gesture(scene, phase, (x, y), t, self.version)
            .or_else(|| self.glass.tab_drag(scene, phase, (x, y), self.version))
            .or_else(|| self.glass.segment_drag(scene, phase, (x, y), self.version))
        {
            if phase == DragPhase::End {
                self.pressed = None;
                if matches!(e, Effect::Action { .. }) {
                    self.acted = true;
                }
            }
            return e;
        }
        if let Some(e) = self.touch_drag(scene, phase, x, y, t) {
            return e;
        }
        let text_hit = match phase {
            DragPhase::Begin => self.text_selection.begin_drag(scene, x, y),
            DragPhase::Move | DragPhase::End => self.text_selection.drag(scene, x, y, phase == DragPhase::End),
        };
        if let Some(id) = text_hit {
            self.pressed = None;
            self.hit = Some(id);
            return Effect::Redraw;
        }
        if phase == DragPhase::Begin {
            self.slider_drag = scene
                .hit_test(x, y)
                .map(|i| &scene.nodes[i])
                .filter(|n| n.role == Role::Slider && n.range.is_some() && n.field.is_some())
                .map(|n| (n.id.clone(), false));
            if let Some((ref id, _)) = self.slider_drag {
                self.glass.note_slider_drag(scene, DragPhase::Begin, id, x, y);
                self.drag = None;
                self.pending = None;
                self.sheet_drag = None;
                return Effect::None;
            }
        } else if let Some((id, moved)) = self.slider_drag.take() {
            self.glass.note_slider_drag(scene, phase, &id, x, y);
            let target = scene.nodes.iter().find(|n| n.id == id && n.role == Role::Slider && n.field.is_some());
            if let Some(n) = target {
                if n.slider_drag_only && !moved && phase == DragPhase::End {
                    return Effect::None;
                }
                let prefix = match (n.slider_editing, phase, moved) {
                    (true, DragPhase::Move, false) => "start:",
                    (true, DragPhase::Move, true) => "move:",
                    (true, DragPhase::End, true) => "end:",
                    _ => "",
                };
                if phase == DragPhase::Move {
                    self.slider_drag = Some((id, true));
                }
                return self.slide_to(n, x, prefix).unwrap_or(Effect::None);
            }
            return Effect::None;
        }
        if let Some(e) = self.sheet_gesture(scene, phase, x, y, t) {
            return e;
        }
        if phase == DragPhase::Move && self.drag.is_some() {
            self.glass.cancel_held_presses();
        }
        match phase {
            DragPhase::Begin => self.scroll_begin(scene, x, y, t),
            DragPhase::Move => {
                if let Some((sx, sy)) = self.drag.as_mut().and_then(|d| d.pager_start.take()) {
                    if (x - sx).hypot(y - sy) < PAN_SLOP {
                        self.drag.as_mut().expect("drag exists").pager_start = Some((sx, sy));
                        return Effect::None;
                    }
                    let vertical = (y - sy).abs() > (x - sx).abs();
                    let target = scene.scroll_target_where(sx, sy, |n| n.scroll.as_ref().is_some_and(|s| s.vertical == vertical));
                    let start = self.drag.take().and_then(|d| d.samples.first().copied()).map_or(t, |(time, _)| time);
                    if let Some(i) = target {
                        self.catch(&scene.nodes[i], sx, sy);
                        let d = self.drag.as_mut().expect("caught");
                        d.samples.push((start, d.last));
                    }
                }
                let Some(d) = self.drag.as_mut() else { return Effect::None };
                let Some(n) = scene.nodes.iter().find(|n| n.id == d.id) else { return Effect::None };
                let info = n.scroll.as_ref().expect("scroller");
                let (_, max, dim, f) = axis(n, info.offset, x, y);
                let bounce = can_bounce(info);
                d.raw += d.last - f;
                if !bounce {
                    d.raw = d.raw.clamp(0.0, max);
                }
                d.last = f;
                d.samples.push((t, f));
                d.samples.retain(|s| t - s.0 <= VELOCITY_WINDOW);
                let o = if bounce { shown(d.raw, max, dim) } else { d.raw.clamp(0.0, max) };
                let new = if info.vertical { (info.offset.0, o) } else { (o, info.offset.1) };
                self.hit = Some(d.id.clone());
                self.scroll.insert(d.id.clone(), new);
                if info.shows_indicators {
                    self.indicator.insert(d.id.clone(), INDICATOR_LINGER);
                }
                if new == info.offset { Effect::None } else { Effect::Redraw }
            }
            DragPhase::End => {
                let Some(d) = self.drag.take() else { return Effect::None };
                let mut v = release_velocity(&d.samples, t, d.last, true);
                let id = d.id;
                if let Some((idx, n)) = scene.nodes.iter().enumerate().find(|(_, n)| n.id == id) {
                    let info = n.scroll.as_ref().expect("scroller");
                    let bounce = can_bounce(info);
                    let dim = if info.vertical { n.bounds.h } else { n.bounds.w };
                    if info.shows_indicators {
                        self.indicator.insert(id.clone(), INDICATOR_LINGER);
                    }
                    if let Some(action) = n.scroll_refresh
                        .filter(|r| !r.refreshing && d.may_refresh && info.vertical && d.raw + d.last - y <= -REFRESH_PULL)
                        .and_then(|r| r.action)
                    {
                        self.scroll.insert(id, (0.0, 0.0));
                        self.motion.remove(&n.id);
                        self.acted = true;
                        return Effect::Action { id: action, version: self.version };
                    }
                    if let Some(pager) = &n.pager {
                        let idle = pager.selected as f64 * n.bounds.w;
                        let projected = d.raw + d.last - x + v * 0.18 - idle;
                        let next = if projected > n.bounds.w / 2.0 { (pager.selected + 1).min(pager.actions.len().saturating_sub(1)) }
                            else if projected < -n.bounds.w / 2.0 { pager.selected.saturating_sub(1) } else { pager.selected };
                        let cur_o = if bounce { shown(d.raw, info.max.0, n.bounds.w) } else { d.raw.clamp(0.0, info.max.0) };
                        let target_o = next as f64 * n.bounds.w;
                        if (cur_o - target_o).abs() > 0.5 || v.abs() >= MIN_V {
                            self.scroll.insert(id.clone(), (cur_o, 0.0));
                            self.motion.insert(id, ScrollMotion { v, to: Some(target_o), omega: SNAP_OMEGA });
                        } else {
                            self.scroll.remove(&id);
                        }
                        if let Some(action) = pager.actions.get(next).copied().flatten().filter(|_| next != pager.selected) {
                            self.acted = true;
                            return Effect::Action { id: action, version: self.version };
                        }
                        return if (cur_o - target_o).abs() > 0.5 || v.abs() >= MIN_V { Effect::Redraw } else { Effect::None };
                    }
                    let (o, max, ..) = axis(n, info.offset, x, y);
                    let in_title = info.snap.is_some_and(|s| info.vertical && o > 0.0 && o < s);
                    let outside = !(0.0..=max).contains(&o);
                    if outside && bounce {
                        let over = if d.raw < 0.0 { -d.raw } else { (d.raw - max).max(0.0) };
                        v *= rubber_deriv(over, dim);
                    }
                    let stops = scroll_rest_stops(scene, idx);
                    let off_stop = !stops.is_empty() && stops.iter().all(|s| (o - *s).abs() > 0.5);
                    if outside && !bounce {
                        self.scroll.insert(id, if info.vertical { (info.offset.0, o.clamp(0.0, max)) } else { (o.clamp(0.0, max), info.offset.1) });
                        return Effect::Redraw;
                    }
                    if in_title || (outside && !off_stop) {
                        self.motion.insert(id, ScrollMotion { v, to: None, omega: SPRING });
                    } else if !stops.is_empty() && (v.abs() >= MIN_V || off_stop) {
                        let decel = -(info.deceleration_rate.clamp(0.9, 0.9999).ln()) * 1000.0;
                        let target = nearest_stop(o + v / decel, &stops);
                        self.motion.insert(id, ScrollMotion { v: v * 0.5, to: Some(target), omega: SNAP_OMEGA });
                    } else if v.abs() >= MIN_V || outside {
                        self.motion.insert(id, ScrollMotion { v, to: None, omega: SPRING });
                    }
                }
                Effect::None
            }
        }
    }

    /// The gesture views a finger landing at (x, y) belongs to, innermost first, or `None` when there are none or a
    /// control (button, field, slider, key) above the innermost one takes the touch, as a `Button` inside a view with
    /// gestures does on iOS. Sets `hit` to the innermost gesture view.
    fn touch_at(&mut self, scene: &Scene, x: f64, y: f64, time: f64) -> Option<Touch> {
        self.touch_through(scene, x, y, time, false)
    }

    /// `touch_at`, optionally past a control above the gesture views (an armed pan taking over).
    fn touch_through(&mut self, scene: &Scene, x: f64, y: f64, time: f64, over_controls: bool) -> Option<Touch> {
        let targets = scene.gesture_targets(x, y);
        let &inner = targets.first()?;
        if !over_controls && scene.hit_test(x, y).is_some_and(|c| c > inner) {
            return None;
        }
        self.hit = Some(scene.nodes[inner].id.clone());
        let nodes = targets.iter().map(|&i| &scene.nodes[i]);
        let panning: Vec<_> = nodes.clone().filter_map(|n| n.gesture.as_ref().filter(|g| g.pans)).collect();
        let axis = panning.first().and_then(|g| g.axis).filter(|a| panning.iter().all(|g| g.axis == Some(*a)));
        Some(Touch {
            axis,
            decided: false,
            pans: !panning.is_empty(),
            targets: nodes
                .map(|n| GestureTarget { key: n.gesture.as_ref().map(|g| g.key.clone()).unwrap_or_default(), frame: [n.bounds.x, n.bounds.y, n.bounds.w, n.bounds.h] })
                .collect(),
            start: (x, y),
            points: vec![[x, y]],
            time,
            held: time,
            base: Some((time, time)),
        })
    }

    /// Arm the pan under a control at (x, y) when every panning gesture view there follows one axis.
    fn arm(&self, scene: &Scene, x: f64, y: f64, time: f64) -> Option<Armed> {
        let targets = scene.gesture_targets(x, y);
        let &inner = targets.first()?;
        scene.hit_test(x, y).filter(|&c| c > inner)?;
        let mut panning = targets.iter().filter_map(|&i| scene.nodes[i].gesture.as_ref().filter(|g| g.pans));
        let axis = panning.next()?.axis?;
        if !panning.all(|g| g.axis == Some(axis)) {
            return None;
        }
        let scroll = scene.scroll_target(x, y).map(|i| {
            let id = scene.nodes[i].id.clone();
            let offset = self.scroll.get(&id).copied();
            (id, offset)
        });
        Some(Armed { start: (x, y), time, axis, scroll })
    }

    /// An armed pan whose finger moved to (x, y): past the slop along its axis it takes the touch from the control
    /// and the scroller (which go back to how they were at the down); across the axis it disarms.
    fn take_armed(&mut self, scene: &Scene, x: f64, y: f64, t: f64) -> Option<Effect> {
        let a = self.armed.as_ref()?;
        let (sx, sy) = a.start;
        if (x - sx).hypot(y - sy) <= PAN_SLOP {
            return None;
        }
        let along = match a.axis {
            onesim_protocol::Axis::Horizontal => (x - sx).abs() >= (y - sy).abs(),
            onesim_protocol::Axis::Vertical => (y - sy).abs() >= (x - sx).abs(),
        };
        let a = self.armed.take()?;
        if !along {
            return None;
        }
        let mut touch = self.touch_through(scene, sx, sy, a.time, true)?;
        touch.decided = true;
        self.pressed = None;
        self.drag = None;
        if let Some((id, offset)) = a.scroll {
            self.motion.remove(&id);
            match offset {
                Some(o) => self.scroll.insert(id, o),
                None => self.scroll.remove(&id),
            };
        }
        let start = Self::touch_event(&touch, TouchPhase::Start);
        touch.points = vec![[x, y]];
        touch.at(t);
        let moved = Self::touch_event(&touch, TouchPhase::Move);
        self.touch = Some(touch);
        Some(Effect::Gesture(vec![start, moved]))
    }

    fn touch_event(t: &Touch, phase: TouchPhase) -> GestureTouch {
        GestureTouch { phase, time: t.time, points: t.points.clone(), targets: t.targets.clone() }
    }

    /// Live fingers on gesture views. Returns `None` when the touch is not (or no longer) the gesture views'.
    fn touch_drag(&mut self, scene: &Scene, phase: DragPhase, x: f64, y: f64, t: f64) -> Option<Effect> {
        match phase {
            DragPhase::Begin => {
                // A touch already down here (a `pointer` down, then the finger moved): it carries on.
                if let Some(touch) = self.touch.as_mut().filter(|tc| tc.start == (x, y)) {
                    touch.base = None;
                    touch.at(t);
                    return Some(Effect::None);
                }
                self.touch = None;
                self.armed = None;
                let Some(touch) = self.touch_at(scene, x, y, t) else {
                    self.armed = self.arm(scene, x, y, t);
                    return None;
                };
                self.pressed = None;
                self.drag = None;
                self.pending = None;
                self.sheet_drag = None;
                self.slider_drag = None;
                let e = Self::touch_event(&touch, TouchPhase::Start);
                self.touch = Some(touch);
                Some(Effect::Gesture(vec![e]))
            }
            DragPhase::Move => {
                if self.touch.is_none() {
                    return self.take_armed(scene, x, y, t);
                }
                let touch = self.touch.as_mut()?;
                let (sx, sy) = touch.start;
                let out = (x - sx).hypot(y - sy) > PAN_SLOP;
                // An axis-locked pan gives a finger moving mostly across its axis to the scroller.
                let crosses = !touch.decided && out && touch.axis.is_some_and(|a| match a {
                    onesim_protocol::Axis::Horizontal => (y - sy).abs() > (x - sx).abs(),
                    onesim_protocol::Axis::Vertical => (x - sx).abs() > (y - sy).abs(),
                });
                touch.decided |= out;
                if (!touch.pans || crosses) && scene.scroll_target(sx, sy).is_some() && out {
                    // The scroller takes over from where the finger came down; the gesture views see a cancel.
                    let mut touch = self.touch.take()?;
                    touch.at(t);
                    self.scroll_begin(scene, sx, sy, t);
                    self.drag(scene, DragPhase::Move, x, y, t);
                    return Some(Effect::Gesture(vec![Self::touch_event(&touch, TouchPhase::Cancel)]));
                }
                touch.points = vec![[x, y]];
                touch.at(t);
                Some(Effect::Gesture(vec![Self::touch_event(touch, TouchPhase::Move)]))
            }
            DragPhase::End => {
                self.armed = None;
                let mut touch = self.touch.take()?;
                touch.points = vec![[x, y]];
                touch.at(t);
                Some(Effect::Gesture(vec![Self::touch_event(&touch, TouchPhase::End)]))
            }
        }
    }

    /// While a finger rests on a gesture view, report it again `dt` seconds later (no movement), so a long press can
    /// fire before the finger lifts. Live transports call this every frame; `Effect::None` without a finger.
    pub fn hold(&mut self, dt: f64) -> Effect {
        let Some(touch) = self.touch.as_mut() else { return Effect::None };
        touch.time += dt * 1000.0;
        touch.base = None; // the next caller timestamp continues from here
        // Every frame would re-evaluate the guest for nothing; a long press needs far less.
        if touch.time - touch.held < LIVE_HOLD_MS {
            return Effect::None;
        }
        touch.held = touch.time;
        Effect::Gesture(vec![Self::touch_event(touch, TouchPhase::Move)])
    }

    /// The app left the foreground or lost pointer capture. A gesture touch or active SwiftUI slider
    /// receives a cancellation, and a scroll or sheet drag settles as if the finger lifted at rest.
    pub fn cancel_touches(&mut self, scene: &Scene) -> Effect {
        self.armed = None;
        self.pressed = None;
        self.glass.cancel_all(scene);
        self.pending_nav_back = None;
        let slider = self.slider_drag.take();
        self.pending = None;
        self.text_selection.cancel_press();
        let link_released = self.text_links.pressed.take().is_some();
        if let Some(b) = self.nav_back.take() {
            let dx = (b.last_x - b.start.0).clamp(0.0, b.width);
            if dx > 0.0 {
                self.nav_back_x = Some((b.action, dx));
                self.nav_back_motion = Some((b.action, dx, 0.0, 0.0));
                return Effect::Redraw;
            }
            self.nav_back_x = None;
        }
        if self.back.is_some() {
            return self.cancel_back();
        }
        if let Some(touch) = self.touch.take() {
            return Effect::Gesture(vec![Self::touch_event(&touch, TouchPhase::Cancel)]);
        }
        if let Some((id, true)) = slider {
            if let Some(field) = scene.nodes.iter().find(|n| n.id == id && n.slider_editing).and_then(|n| n.field) {
                return Effect::TextInput { field, version: self.version, text: "cancel".into() };
            }
        }
        // Past the velocity window of the last sample, so the release carries no speed.
        let last = |s: &[(f64, f64)]| s.last().map_or(0.0, |p| p.0);
        let t = match (&self.drag, &self.sheet_drag) {
            (Some(d), _) => last(&d.samples),
            (None, Some(d)) => last(&d.samples),
            (None, None) => return if link_released { Effect::Redraw } else { Effect::None },
        } + VELOCITY_WINDOW + 1.0;
        if let Some(d) = &mut self.drag { d.may_refresh = false; }
        self.drag(scene, DragPhase::End, 0.0, 0.0, t)
    }

    /// Whether a finger is down on a gesture view or waiting for a text long press.
    pub fn holding(&self) -> bool {
        self.touch.is_some() || self.text_selection.waiting()
    }

    /// Whole pointer gestures on gesture views. Times are wall-clock ms, never before the previous gesture's end.
    fn gesture_pointer(&mut self, scene: &Scene, ev: &PointerEvent) -> Option<Effect> {
        let t0 = now_ms().max(self.clock);
        let (x, y) = (ev.x, ev.y);
        let mut out = vec![];
        match ev.kind {
            PointerKind::Down => return self.touch_drag(scene, DragPhase::Begin, x, y, t0),
            PointerKind::Up => {
                self.armed = None;
                let touch = self.touch.as_mut()?;
                touch.base = Some((t0, t0)); // wall clock again, as at the down
                let e = self.touch_drag(scene, DragPhase::End, x, y, t0);
                self.acted = true;
                return e;
            }
            PointerKind::Click => {
                let mut touch = self.touch_at(scene, x, y, t0)?;
                out.push(Self::touch_event(&touch, TouchPhase::Start));
                touch.time += FRAME_MS * 3.0;
                out.push(Self::touch_event(&touch, TouchPhase::End));
            }
            PointerKind::DoubleClick => {
                let mut touch = self.touch_at(scene, x, y, t0)?;
                for _ in 0..2 {
                    out.push(Self::touch_event(&touch, TouchPhase::Start));
                    touch.time += FRAME_MS * 3.0;
                    out.push(Self::touch_event(&touch, TouchPhase::End));
                    touch.time += DOUBLE_TAP_GAP_MS;
                }
            }
            PointerKind::LongPress => {
                let mut touch = self.touch_at(scene, x, y, t0)?;
                let end = t0 + ev.duration.unwrap_or(1.0) * 1000.0;
                out.push(Self::touch_event(&touch, TouchPhase::Start));
                while touch.time + HOLD_MS < end {
                    touch.time += HOLD_MS;
                    out.push(Self::touch_event(&touch, TouchPhase::Move));
                }
                touch.time = end;
                out.push(Self::touch_event(&touch, TouchPhase::End));
            }
            PointerKind::Pinch | PointerKind::Rotate => {
                let mut touch = self.touch_at(scene, x, y, t0)?;
                let (scale, deg) = (ev.scale.unwrap_or(1.0), ev.degrees.unwrap_or(0.0));
                for i in 0..=GESTURE_STEPS {
                    let f = f64::from(i) / f64::from(GESTURE_STEPS);
                    let (half, a) = (FINGER_GAP / 2.0 * (1.0 + (scale - 1.0) * f), (deg * f).to_radians());
                    let (dx, dy) = (half * a.cos(), half * a.sin());
                    touch.points = vec![[x - dx, y - dy], [x + dx, y + dy]];
                    touch.time = t0 + FRAME_MS * f64::from(i);
                    out.push(Self::touch_event(&touch, if i == 0 { TouchPhase::Start } else { TouchPhase::Move }));
                }
                touch.time += FRAME_MS;
                out.push(Self::touch_event(&touch, TouchPhase::End));
            }
            PointerKind::Drag => {
                match self.touch_drag(scene, DragPhase::Begin, x, y, t0) {
                    Some(Effect::Gesture(start)) => out.extend(start),
                    // A control over an axis-locked pan: the scroller starts as usual; the pan may take over.
                    _ if self.armed.is_some() => {
                        self.drag(scene, DragPhase::Begin, x, y, t0);
                    }
                    _ => return None,
                }
                let mut t = t0;
                for i in 1..=GESTURE_STEPS {
                    let f = f64::from(i) / f64::from(GESTURE_STEPS);
                    t += FRAME_MS;
                    if let Effect::Gesture(e) = self.drag(scene, DragPhase::Move, x + ev.dx * f, y + ev.dy * f, t) {
                        out.extend(e);
                    }
                }
                t += FRAME_MS;
                // Handed to a scroller: release it like a resting finger (no fling). ponytail: a whole `drag` never flings.
                let e = self.drag(scene, DragPhase::End, x + ev.dx, y + ev.dy, if self.touch.is_some() { t } else { t + 1000.0 });
                match e {
                    Effect::Gesture(e) => out.extend(e),
                    // This synthesized touch was handed to a pager. The guest has not seen its start.
                    Effect::Action { .. } => return Some(e),
                    _ => {}
                }
                if out.is_empty() {
                    // An armed pan that stayed with the scroller: an ordinary scroll drag.
                    self.pressed = None;
                    return Some(if self.hit.is_some() { Effect::Redraw } else { Effect::None });
                }
            }
            PointerKind::Scroll | PointerKind::Hover | PointerKind::Cancel => return None,
        }
        self.clock = out.last().map_or(t0, |e| e.time);
        self.acted = true;
        Some(Effect::Gesture(out))
    }

    /// A back swipe starting at `x`, when the scene is an Android app's and `x` is in an edge strip.
    fn back_swipe_at(scene: &Scene, x: f64) -> Option<BackSwipe> {
        if !scene.has_system_back() {
            return None;
        }
        let w = scene.size.0;
        let edge = if x <= BACK_EDGE {
            SwipeEdge::Left
        } else if x >= w - BACK_EDGE {
            SwipeEdge::Right
        } else {
            return None;
        };
        Some(BackSwipe { edge, start: x, width: w, last: (x, 0.0, 0.0), started: true })
    }

    /// Live drags: a finger going down in an edge strip of an Android app swipes back instead of touching the app.
    fn back_drag(&mut self, scene: &Scene, phase: DragPhase, x: f64, y: f64, t: f64) -> Option<Effect> {
        match phase {
            DragPhase::Begin => {
                if self.drag.is_some() {
                    return None;
                }
                // Another finger the app already owns keeps it.
                if self.touch.as_ref().is_some_and(|tc| tc.start != (x, y)) {
                    return None;
                }
                let mut swipe = Self::back_swipe_at(scene, x)?;
                self.text_selection.cancel_press();
                self.pressed = None;
                let time = t.max(self.clock);
                swipe.last = (x, y, time);
                if let Some(mut touch) = self.touch.take() {
                    // This finger went down here as an app touch (the browser sends `pointer down`, then `drag begin`
                    // once it moves): the system takes the edge swipe from the app, which sees a cancel (Android's
                    // edge back handler pilfers the pointers). The back `start` goes with the next move.
                    self.armed = None;
                    touch.at(t);
                    swipe.started = false;
                    self.back = Some(swipe);
                    return Some(Effect::Gesture(vec![Self::touch_event(&touch, TouchPhase::Cancel)]));
                }
                self.back = Some(swipe);
                Some(Effect::Back(vec![swipe.event(BackPhase::Start, x, y, time)]))
            }
            DragPhase::Move => {
                let swipe = self.back.as_mut()?;
                let mut out = Self::back_start(swipe);
                let time = t.max(swipe.last.2);
                swipe.last = (x, y, time);
                out.push(swipe.event(BackPhase::Progress, x, y, time));
                Some(Effect::Back(out))
            }
            DragPhase::End => {
                let mut swipe = self.back.take()?;
                let mut out = Self::back_start(&mut swipe);
                let time = t.max(swipe.last.2);
                self.clock = self.clock.max(time);
                out.push(swipe.release(x, y, time));
                Some(Effect::Back(out))
            }
        }
    }

    /// The `start` event of a swipe taken over from an app touch, the first time it is needed.
    fn back_start(swipe: &mut BackSwipe) -> Vec<BackEvent> {
        if swipe.started {
            return vec![];
        }
        swipe.started = true;
        let (x, y, time) = swipe.last;
        vec![swipe.event(BackPhase::Start, x, y, time)]
    }

    /// Cancel a back swipe in progress (the app left the foreground or the touch was taken away).
    pub fn cancel_back(&mut self) -> Effect {
        match self.back.take() {
            // The guest never saw it start: nothing to cancel.
            Some(s) if !s.started => Effect::None,
            Some(s) => Effect::Back(vec![s.event(BackPhase::Cancel, s.last.0, s.last.1, s.last.2)]),
            None => Effect::None,
        }
    }

    fn scroll_begin(&mut self, scene: &Scene, x: f64, y: f64, t: f64) -> Effect {
        let Some(i) = scene.scroll_target(x, y) else { return Effect::None };
        self.begin_scroll(scene, i, x, y, t)
    }

    /// A finger at (x, y) starts dragging the scroller `scene.nodes[i]` (an outer one when the drag's direction is not
    /// the innermost's). Follow with `drag` moves and an end.
    pub fn begin_scroll(&mut self, scene: &Scene, i: usize, x: f64, y: f64, t: f64) -> Effect {
        self.forget_gone(scene);
        let n = &scene.nodes[i];
        self.pressed = None;
        self.motion.remove(&n.id);
        if self.drag.as_ref().is_none_or(|d| d.id != n.id) {
            self.catch(n, x, y);
        }
        let d = self.drag.as_mut().expect("caught");
        d.pager_start = scene.scroll_target_where(x, y, |n| n.pager.is_some()).map(|_| (x, y));
        d.samples = vec![(t, d.last)];
        Effect::None
    }

    /// Sheet swipes. A finger down inside the topmost sheet card is held back until it moves: the
    /// sheet follows it unless the sheet is at its largest detent over content that can still
    /// scroll that way, in which case the content scrolls (UIKit's rule). Returns `None` when the
    /// gesture is the scroll engine's.
    fn sheet_gesture(&mut self, scene: &Scene, phase: DragPhase, x: f64, y: f64, t: f64) -> Option<Effect> {
        match phase {
            DragPhase::Begin => {
                self.pending = None;
                self.sheet_drag = None;
                let scrim = scene.nodes.iter().rposition(|n| n.kind == "scrim");
                let i = scene.nodes.iter().rposition(|n| n.sheet.is_some() && n.bounds.contains(x, y))?;
                if scrim.is_some_and(|s| s > i) {
                    return None; // a layer above (alert, another sheet) owns the touch
                }
                let (n, info) = (&scene.nodes[i], scene.nodes[i].sheet.as_ref()?);
                self.pressed = None;
                self.pending = Some(SheetDrag {
                    id: n.id.clone(),
                    tops: info.tops.clone(),
                    detent: info.detent,
                    top0: info.top,
                    dismiss: info.dismiss,
                    scrolls_first: info.scrolls_first,
                    start: (x, y),
                    last: y,
                    samples: vec![(t, y)],
                });
                self.sheet_motion.remove(&n.id);
                Some(Effect::None)
            }
            DragPhase::Move => {
                if let Some(p) = self.pending.take() {
                    let dy = y - p.start.1;
                    let dx = (x - p.start.0).abs();
                    if dx > dy.abs().max(PAN_SLOP) && scene.scroll_target_where(p.start.0, p.start.1, |n| n.pager.is_some()).is_some() {
                        self.scroll_begin(scene, p.start.0, p.start.1, t);
                        return None;
                    }
                    if dy.abs() < 2.0 {
                        self.pending = Some(p);
                        return Some(Effect::None);
                    }
                    let at_largest = p.detent + 1 >= p.tops.len() || p.scrolls_first;
                    let content = scene.scroll_target(p.start.0, p.start.1).map(|i| &scene.nodes[i]);
                    let scrolls = at_largest && content.is_some_and(|n| {
                        n.scroll.as_ref().is_some_and(|s| dy < 0.0 || s.offset.1 > 0.0)
                            || n.scroll_refresh.is_some_and(|r| r.action.is_some())
                    });
                    if scrolls {
                        // Hand the touch to the scroller, from where it started.
                        self.sheet_drag = None;
                        self.scroll_begin(scene, p.start.0, p.start.1, t);
                        return None;
                    }
                    self.sheet_drag = Some(p);
                }
                let d = self.sheet_drag.as_mut()?;
                d.last = y;
                d.samples.push((t, y));
                d.samples.retain(|s| t - s.0 <= VELOCITY_WINDOW);
                let largest = *d.tops.last().unwrap_or(&0.0);
                let low = d.tops.first().copied().unwrap_or(0.0);
                let raw_top = d.top0 + (y - d.start.1);
                let top = if raw_top < largest {
                    largest - rubber(largest - raw_top, SHEET_UP_RUBBER_DIM)
                } else if d.dismiss.is_none() && raw_top > low {
                    low + rubber(raw_top - low, SHEET_RUBBER_DIM)
                } else {
                    raw_top.min(scene.size.1)
                };
                self.hit = Some(d.id.clone());
                let pos = self.sheets.entry(d.id.clone()).or_default();
                let changed = pos.top != Some(top);
                *pos = SheetPos { detent: d.detent, top: Some(top) };
                Some(if changed { Effect::Redraw } else { Effect::None })
            }
            DragPhase::End => {
                if self.pending.take().is_some() {
                    return Some(Effect::None);
                }
                let d = self.sheet_drag.take()?;
                self.hit = Some(d.id.clone());
                let mut v = release_velocity(&d.samples, t, d.last, false);
                let largest = *d.tops.last().unwrap_or(&0.0);
                let low = d.tops.first().copied().unwrap_or(0.0);
                let raw_top = d.top0 + (d.last - d.start.1);
                let released_top = if raw_top < largest {
                    v *= rubber_deriv(largest - raw_top, SHEET_UP_RUBBER_DIM);
                    largest - rubber(largest - raw_top, SHEET_UP_RUBBER_DIM)
                } else if d.dismiss.is_none() && raw_top > low {
                    v *= rubber_deriv(raw_top - low, SHEET_RUBBER_DIM);
                    low + rubber(raw_top - low, SHEET_RUBBER_DIM)
                } else {
                    raw_top.min(scene.size.1)
                };
                let top = (released_top + v * SHEET_PROJECT).clamp((largest - 16.0).max(0.0), scene.size.1);
                let line = low + SHEET_DISMISS_FRAC * (scene.size.1 - low);
                if top > line {
                    if let Some(id) = d.dismiss {
                        self.sheet_motion.remove(&d.id);
                        self.sheets.insert(d.id, SheetPos { detent: d.detent, top: Some(released_top) });
                        return Some(Effect::Action { id, version: self.version });
                    }
                }
                let near = (0..d.tops.len()).min_by(|&a, &b| (d.tops[a] - top).abs().total_cmp(&(d.tops[b] - top).abs())).unwrap_or(0);
                let target_top = d.tops[near];
                self.sheets.insert(d.id.clone(), SheetPos { detent: near, top: Some(released_top) });
                self.sheet_motion.insert(d.id, (v, target_top, near));
                Some(Effect::Redraw)
            }
        }
    }

    /// Advance text selection, scroll momentum and bounces by `dt` seconds.
    /// Returns true when the scene needs to be laid out again.
    pub fn tick(&mut self, scene: &Scene, dt: f64) -> bool {
        self.glass.tick(dt);
        let mut moving = self.text_selection.tick(scene, dt);
        if self.motion.is_empty()
            && self.sheet_motion.is_empty()
            && self.nav_back_motion.is_none()
            && self.indicator.is_empty()
            && self.scroll.is_empty()
        {
            return moving;
        }
        self.forget_gone(scene);
        if let Some((action, cur_x, cur_v, target)) = self.nav_back_motion.take() {
            let (nx, nv) = spring_step(cur_x, cur_v, target, SNAP_OMEGA, dt);
            moving = true;
            if nv == 0.0 {
                self.nav_back_x = None;
            } else {
                self.nav_back_x = Some((action, nx));
                self.nav_back_motion = Some((action, nx, nv, target));
            }
        }
        for (id, (v, target_top, detent)) in std::mem::take(&mut self.sheet_motion) {
            let cur = self.sheets.get(&id).and_then(|s| s.top).unwrap_or(target_top);
            let (top, nv) = spring_step(cur, v, target_top, SNAP_OMEGA, dt);
            moving = true;
            if nv == 0.0 {
                self.sheets.insert(id, SheetPos { detent, top: None });
            } else {
                self.sheets.insert(id.clone(), SheetPos { detent, top: Some(top) });
                self.sheet_motion.insert(id, (nv, target_top, detent));
            }
        }
        let held = self.drag.as_ref().map(|d| d.id.clone());
        for (i, n) in scene.nodes.iter().enumerate() {
            let Some(info) = n.scroll.as_ref() else { continue };
            if held.as_ref() == Some(&n.id) {
                continue;
            }
            let bounce = can_bounce(info);
            let (o, max, ..) = axis(n, info.offset, 0.0, 0.0);
            let (o, v, to, omega) = match self.motion.get(&n.id).copied() {
                Some(m) => {
                    let (o, v) = step_with(o, m.v, max, dt, m.to, info.deceleration_rate, bounce, m.omega);
                    (o, v, m.to, m.omega)
                }
                None if (0.0..=max).contains(&o) => continue,
                None => (o.clamp(0.0, max), 0.0, None, SPRING),
            };
            let snap = info.snap.filter(|&s| info.vertical && to.is_none() && o > 0.0 && o < s);
            if let (0.0, Some(s)) = (v, snap) {
                self.motion.insert(n.id.clone(), ScrollMotion { v: 0.0, to: Some(if o < s / 2.0 { 0.0 } else { s }), omega: SPRING });
                moving = true;
            } else if v == 0.0 && to.is_none() {
                let stops = scroll_rest_stops(scene, i);
                if !stops.is_empty() && stops.iter().all(|s| (o - *s).abs() > 0.5) {
                    self.motion.insert(n.id.clone(), ScrollMotion { v: 0.0, to: Some(nearest_stop(o, &stops)), omega: SNAP_OMEGA });
                    moving = true;
                } else {
                    self.motion.remove(&n.id);
                }
            } else if v == 0.0 {
                self.motion.remove(&n.id);
            } else {
                self.motion.insert(n.id.clone(), ScrollMotion { v, to, omega });
                moving = true;
            }
            if info.shows_indicators && v != 0.0 {
                self.indicator.insert(n.id.clone(), INDICATOR_LINGER);
            }
            if let Some(pager) = n.pager.as_ref().filter(|_| v == 0.0) {
                self.scroll.remove(&n.id);
                moving |= !self.motion.contains_key(&n.id) && (info.offset.0 - pager.selected as f64 * n.bounds.w).abs() > 0.5;
            } else {
                let new = if info.vertical { (info.offset.0, o) } else { (o, info.offset.1) };
                self.scroll.insert(n.id.clone(), new);
                moving |= new != info.offset;
            }
        }
        self.indicator.retain(|id, rem| {
            if held.as_deref() == Some(id.as_str()) || self.motion.contains_key(id) {
                true
            } else {
                *rem -= dt;
                moving = true;
                *rem > 0.0
            }
        });
        moving
    }

    /// Dismiss the keyboard and clear a SwiftUI focus binding, if present.
    pub fn blur_text(&mut self, scene: &Scene) -> Effect {
        let action = self.focused_field(scene).and_then(|n| n.input.as_ref()?.blur_action);
        self.set_text_focus(None);
        action.map_or(Effect::Redraw, |id| Effect::Action { id, version: self.version })
    }

    /// `text` as a person typing it on the software keyboard enters it: a letter typed while shift is on comes out
    /// capitalized, and shift then follows the field's auto-capitalization (sentence starts, newlines, the field's
    /// `autocapitalization`; never in a secure field), as tapping the keys does. Unchanged without a focused field.
    pub fn typed_by_hand(&self, scene: &Scene, text: &str) -> String {
        let Some(node) = self.focused_field(scene) else { return text.to_string() };
        let mut value = node.value.clone().unwrap_or_default();
        let mut shift = self.shift;
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            let start = out.len();
            if shift && c.is_alphabetic() {
                out.extend(c.to_uppercase());
            } else {
                out.push(c);
            }
            value.push_str(&out[start..]);
            shift = input_shift(node, &value);
        }
        out
    }

    fn focused_field<'a>(&self, scene: &'a Scene) -> Option<&'a crate::Node> {
        self.focus.as_ref().and_then(|f| scene.nodes.iter().find(|n| &n.id == f && n.field.is_some() && !n.disabled))
    }

    /// A tap on a software-keyboard key (`label` as exposed by the inspection tree).
    fn press_key(&mut self, label: &str, shifted: bool, scene: &Scene) -> Effect {
        let Some(node) = self.focused_field(scene) else { return Effect::None };
        match label {
            "shift" => {
                self.shift = !shifted;
                Effect::Redraw
            }
            "+*#" | "123" if self.keypad == Some(Keypad::Phone) => {
                self.phone_symbols = !self.phone_symbols;
                Effect::Redraw
            }
            "return" => self.enter(node),
            "delete" => self.backspace(node),
            "space" => self.append(node, " "),
            "pause" if self.phone_symbols => self.append(node, ","),
            "wait" if self.phone_symbols => self.append(node, ";"),
            l if l.chars().count() == 1 => {
                let text = if shifted { l.to_uppercase() } else { l.to_string() };
                self.append(node, &text)
            }
            _ => Effect::None,
        }
    }

    fn enter(&mut self, node: &crate::Node) -> Effect {
        if let Some(input) = &node.input {
            if let Some(id) = input.submit_action {
                return Effect::Action { id, version: self.version };
            }
            if input.editor || input.axis == Some(Axis::Vertical) {
                return self.append(node, "\n");
            }
            if input.focused.is_some() {
                return Effect::None;
            }
        }
        self.set_text_focus(None);
        Effect::Redraw
    }

    fn append(&mut self, node: &crate::Node, suffix: &str) -> Effect {
        let mut text = node.value.clone().unwrap_or_default();
        text.push_str(suffix);
        self.edit(node, text)
    }

    fn backspace(&mut self, node: &crate::Node) -> Effect {
        let mut text = node.value.clone().unwrap_or_default();
        if let Some((start, _)) = text.grapheme_indices(true).next_back() {
            text.truncate(start);
        }
        self.edit(node, text)
    }

    fn edit(&mut self, node: &crate::Node, text: String) -> Effect {
        if node.input.as_ref().is_some_and(|input| input.editor || input.axis == Some(Axis::Vertical)) {
            self.scroll.remove(&node.id);
            self.motion.remove(&node.id);
        }
        self.shift = input_shift(node, &text);
        Effect::TextInput { field: node.field.expect("focused field"), version: self.version, text }
    }

    /// Keyboard input for the focused text field.
    pub fn keyboard(&mut self, scene: &Scene, ev: KeyboardEvent) -> Result<Effect, &'static str> {
        self.forget_gone(scene);
        if let KeyboardEvent::Key { key } = &ev {
            if matches!(key.as_str(), "tab" | "shift_tab") {
                if let Some(focused) = self.text_links.traverse(scene, key == "shift_tab") {
                    if focused { self.focus = None; }
                    return Ok(Effect::Redraw);
                }
            }
            if let Some(link) = self.text_links.focused_in(scene) {
                if matches!(key.as_str(), "enter" | "space") {
                    return Ok(Effect::TextClick { id: link.action, version: self.version, offset: link.range[0] as u32 });
                }
                if key == "escape" {
                    self.text_links.focused = None;
                    return Ok(Effect::Redraw);
                }
            }
            if matches!(key.as_str(), "copy" | "select_all") {
                return Ok(if self.text_selection.shortcut(scene, key) { Effect::Redraw } else { Effect::None });
            }
        }
        if let Some(link) = self.text_links.focused_in(scene) {
            if matches!(&ev, KeyboardEvent::Text { text } if text == " ") {
                return Ok(Effect::TextClick { id: link.action, version: self.version, offset: link.range[0] as u32 });
            }
        }
        if matches!(&ev, KeyboardEvent::Key { key } if key == "back") {
            // The back key: a lone commit (`OnBackPressedDispatcher.onBackPressed`), at the centre of the screen.
            if !scene.has_system_back() {
                return Err("the back key needs an Android app");
            }
            let (x, y) = (scene.size.0 / 2.0, scene.size.1 / 2.0);
            let time = now_ms().max(self.clock);
            self.clock = time;
            return Ok(Effect::Back(vec![BackEvent { phase: BackPhase::Commit, progress: 0.0, edge: SwipeEdge::None, x, y, time }]));
        }
        let node = self.focused_field(scene).ok_or("no focused text field (click a text field first)")?;
        match ev {
            KeyboardEvent::Press { .. } => Ok(Effect::None),
            KeyboardEvent::Text { text } => Ok(self.append(node, &text)),
            KeyboardEvent::Key { key } if key == "backspace" => Ok(self.backspace(node)),
            KeyboardEvent::Key { .. } => Ok(self.enter(node)),
        }
    }

}

fn input_shift(node: &crate::Node, text: &str) -> bool {
    match node.input.as_ref().and_then(|i| i.autocapitalization.as_deref()) {
        Some("never") => false,
        Some("characters") => true,
        Some("words") => text.chars().next_back().is_none_or(char::is_whitespace),
        _ if node.secure => false,
        _ => autocap(text),
    }
}

/// Point (points) to click for a label in the inspection tree. Syntax: `Label` (button / toggle
/// switch / text field placeholder / keyboard key), `Label#increment` or `Label#decrement`
/// (stepper whose label is `Label`).
pub fn resolve_label(tree: &onesim_protocol::UiNode, spec: &str) -> Result<(f64, f64), String> {
    use onesim_protocol::UiNode;
    fn find<'a>(n: &'a UiNode, pred: &dyn Fn(&UiNode) -> bool) -> Option<&'a UiNode> {
        if pred(n) {
            return Some(n);
        }
        n.children.iter().find_map(|c| find(c, pred))
    }
    let skipped = |n: &UiNode| n.accessibility.as_ref().is_some_and(|a| a.hidden == Some(true) || a.suppressed);
    let center = |n: &UiNode| (n.frame.x + n.frame.width / 2.0, n.frame.y + n.frame.height / 2.0);
    let point = |n: &UiNode| {
        if let Some(p) = n.accessibility.as_ref().and_then(|a| a.activation.as_ref()) {
            if p.unit {
                return (n.frame.x + p.x * n.frame.width, n.frame.y + p.y * n.frame.height);
            }
            return (n.frame.x + p.x, n.frame.y + p.y);
        }
        center(n)
    };
    if let Some((label, part)) = spec.rsplit_once('#') {
        if matches!(part, "increment" | "decrement") {
            let st = find(tree, &|n| !skipped(n) && n.role.as_deref() == Some("stepper") && n.label.as_deref() == Some(label))
                .ok_or_else(|| format!("no stepper labelled {label:?}"))?;
            let b = find(st, &|n| n.id.ends_with(&format!("#{part}"))).ok_or("stepper half not found")?;
            return Ok(center(b));
        }
    }
    // Software keyboard keys (`h`, `space`, `delete`, `shift`, `return`, `123`) win when it is up.
    let key = find(tree, &|n| !skipped(n) && n.role.as_deref() == Some("key") && n.label.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(spec)));
    let n = match key {
        Some(k) => k,
        None => find(tree, &|n| {
            !skipped(n) && matches!(n.role.as_deref(), Some("button" | "toggle" | "textfield")) && n.label.as_deref() == Some(spec)
        })
        // A native stack header's back pill is labelled with the previous title; `Back` always finds it.
        .or_else(|| find(tree, &|n| !skipped(n) && spec.eq_ignore_ascii_case("back") && n.id.ends_with("#back")))
        // Any other view by its text (views with gestures have no control role).
        .or_else(|| find(tree, &|n| !skipped(n) && n.role.as_deref() == Some("text") && n.label.as_deref() == Some(spec)))
        // A combined container has role `none`. Its accessibility label is still a click target.
        .or_else(|| find(tree, &|n| !skipped(n) && n.accessibility.is_some() && n.label.as_deref() == Some(spec)))
        .or_else(|| find(tree, &|n| !skipped(n) && n.accessibility.as_ref().and_then(|a| a.identifier.as_deref()) == Some(spec)))
        .ok_or_else(|| format!("no button, toggle, text field, key or text labelled {spec:?}"))?,
    };
    Ok(point(n))
}

/// A scroller along its axis: (offset, max offset, viewport length, finger coordinate).
fn axis(n: &crate::Node, off: (f64, f64), x: f64, y: f64) -> (f64, f64, f64, f64) {
    let info = n.scroll.as_ref().expect("scroller");
    if info.vertical {
        (off.1, info.max.1, n.bounds.h, y)
    } else {
        (off.0, info.max.0, n.bounds.w, x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(mut o: f64, mut v: f64, max: f64) -> (f64, f64, f64) {
        let mut peak = o;
        for frame in 0..600 {
            (o, v) = step(o, v, max, 1.0 / 60.0, None);
            peak = peak.max(o);
            if v == 0.0 {
                return (o, peak, frame as f64 / 60.0);
            }
        }
        panic!("still moving after 10 s: o={o} v={v}");
    }

    #[test]
    fn swiftui_input_return_distinguishes_submit_from_newline() {
        let mut node = crate::Node::new("entry", "text_field");
        node.field = Some(1);
        node.value = Some("👩🏾‍💻".into());
        node.input = Some(Box::new(onesim_protocol::TextInputOptions {
            focused: Some(true),
            submit_action: Some(2),
            ..Default::default()
        }));
        let mut scene = Scene {
            size: (402.0, 874.0),
            appearance: onesim_protocol::Appearance::Light,
            ios: onesim_protocol::IosVersion::Ios27,
            nodes: vec![node],
            unsupported_symbols: vec![],
            notes: vec![],
        };
        let mut inter = Interaction { focus: Some("entry".into()), version: 3, ..Default::default() };
        let enter = KeyboardEvent::Key { key: "enter".into() };
        assert_eq!(inter.keyboard(&scene, enter.clone()), Ok(Effect::Action { id: 2, version: 3 }));
        assert_eq!(inter.focus.as_deref(), Some("entry"));
        let input = scene.nodes[0].input.as_mut().unwrap();
        input.editor = true;
        input.submit_action = None;
        assert_eq!(inter.keyboard(&scene, enter), Ok(Effect::TextInput { field: 1, version: 3, text: "👩🏾‍💻\n".into() }));
        let delete = KeyboardEvent::Key { key: "backspace".into() };
        assert_eq!(inter.keyboard(&scene, delete), Ok(Effect::TextInput { field: 1, version: 3, text: String::new() }));

        let mut second = scene.nodes[0].clone();
        second.id = "second".into();
        second.input.as_mut().unwrap().blur_action = Some(4);
        scene.nodes.push(second);
        inter.focus = None;
        assert!(inter.sync_text_focus(&scene, 4));
        assert_eq!(inter.focus.as_deref(), Some("entry"));
        inter.focus = Some("second".into());
        assert!(!inter.sync_text_focus(&scene, 5));
        assert_eq!(inter.focus.as_deref(), Some("second"));
        assert_eq!(inter.blur_text(&scene), Effect::Action { id: 4, version: 3 });
        assert!(inter.focus.is_none());
        scene.nodes.iter_mut().for_each(|n| n.input.as_mut().unwrap().focused = Some(false));
        assert!(!inter.sync_text_focus(&scene, 6));
        assert!(inter.focus.is_none());
    }

    #[test]
    fn editing_a_scrolled_vertical_field_brings_the_caret_back_into_view() {
        let device = crate::device(crate::DEFAULT_DEVICE).unwrap();
        let mut input: onesim_protocol::ViewNode = serde_json::from_str(
            r#"{"kind":"text_field","id":"entry","field":1,"axis":"vertical",
                "text":"First\nSecond\nThird","modifiers":[{"lineLimit":{"max":2}}]}"#,
        ).unwrap();
        let mut fonts = crate::Fonts::with_fallback(true);
        let mut interaction = Interaction { focus: Some("entry".into()), ..Default::default() };
        let mut layout = |root: &onesim_protocol::ViewNode, state: &Interaction| {
            crate::build_scene(root, &crate::SceneParams {
                viewport: (120.0, 200.0),
                device,
                scale: 1.0,
                appearance: onesim_protocol::Appearance::Light,
                dynamic_type: Default::default(),
                ios: Default::default(),
                scroll: &state.scroll,
                sheets: &state.sheets,
                focus: state.focus.as_deref(),
                overscroll: false,
                status_bar: false,
                chrome: ChromeParams::default(),
            }, &mut fonts)
        };
        let caret_visible = |scene: &Scene| {
            let field = scene.nodes.iter().find(|n| n.id == "entry").unwrap().bounds;
            let caret = scene.nodes.iter().find(|n| n.id == "entry#caret").unwrap().bounds;
            field.contains(caret.x, caret.y)
        };
        let initial = layout(&input, &interaction);
        let field = initial.nodes.iter().find(|n| n.id == "entry").unwrap().bounds;
        let up = PointerEvent::moved(PointerKind::Scroll, field.x + 5.0, field.y + 5.0, 0.0, -100.0);
        assert_eq!(interaction.pointer(&initial, up), Effect::Redraw);
        let scrolled = layout(&input, &interaction);
        assert!(!caret_visible(&scrolled));

        let effect = interaction.keyboard(&scrolled, KeyboardEvent::Text { text: " line".into() }).unwrap();
        let Effect::TextInput { text, .. } = effect else { panic!("expected text update, got {effect:?}") };
        let onesim_protocol::ViewKind::TextField { text: value, .. } = &mut input.kind else { unreachable!() };
        *value = text;
        assert!(caret_visible(&layout(&input, &interaction)));
    }

    fn android_scene(back: bool) -> Scene {
        use crate::scene::{Node, Rect};
        let mut root = Node::new("root", "screen");
        root.bounds = Rect { x: 0.0, y: 0.0, w: 400.0, h: 800.0 };
        let mut nodes = vec![root];
        if back {
            let mut b = Node::new("system_back", SYSTEM_BACK);
            b.parent = Some(0);
            b.bounds = Rect { x: 0.0, y: 0.0, w: 400.0, h: 800.0 };
            nodes.push(b);
        }
        Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes, unsupported_symbols: vec![], notes: vec![] }
    }

    fn back_events(e: Effect) -> Vec<BackEvent> {
        match e {
            Effect::Back(b) => b,
            other => panic!("expected back events, got {other:?}"),
        }
    }

    #[test]
    fn edge_drags_are_android_back_swipes() {
        let scene = android_scene(true);
        let mut it = Interaction::default();
        let mut drag = PointerEvent::new(PointerKind::Drag, 5.0, 300.0);
        drag.dx = 200.0;
        let b = back_events(it.pointer(&scene, drag));
        assert_eq!(b.len(), 10);
        assert_eq!(b[0].phase, BackPhase::Start);
        assert!(b[1..9].iter().all(|e| e.phase == BackPhase::Progress && e.edge == SwipeEdge::Left));
        assert_eq!(b[9].phase, BackPhase::Commit);
        assert_eq!(b[0].progress, 0.0);
        assert!((b[8].progress - 0.5).abs() < 1e-9, "progress = distance / screen width");
        assert!(b.windows(2).all(|w| w[1].time > w[0].time) && b[1].progress < b[2].progress);
        assert!(it.acted);
        // Released before the trigger distance: cancelled. From the right edge: swipe edge right.
        let mut short = PointerEvent::new(PointerKind::Drag, 2.0, 300.0);
        short.dx = BACK_TRIGGER - 1.0;
        assert_eq!(back_events(it.pointer(&scene, short)).last().map(|e| e.phase), Some(BackPhase::Cancel));
        let mut right = PointerEvent::new(PointerKind::Drag, 399.0, 300.0);
        right.dx = -100.0;
        let b = back_events(it.pointer(&scene, right));
        assert!(b.iter().all(|e| e.edge == SwipeEdge::Right));
        assert_eq!(b.last().map(|e| e.phase), Some(BackPhase::Commit));
        assert!((b.last().unwrap().progress - 0.25).abs() < 1e-9);
        // Moving back toward the edge it started from never gives negative progress.
        let mut wrong = PointerEvent::new(PointerKind::Drag, 390.0, 300.0);
        wrong.dx = 9.0;
        let b = back_events(it.pointer(&scene, wrong));
        assert!(b.iter().all(|e| e.progress == 0.0) && b.last().unwrap().phase == BackPhase::Cancel);
    }

    #[test]
    fn drags_away_from_the_edges_or_outside_android_are_not_back() {
        let mut it = Interaction::default();
        let mut drag = PointerEvent::new(PointerKind::Drag, BACK_EDGE + 1.0, 300.0);
        drag.dx = 200.0;
        assert!(!matches!(it.pointer(&android_scene(true), drag), Effect::Back(_)));
        let mut edge = PointerEvent::new(PointerKind::Drag, 5.0, 300.0);
        edge.dx = 200.0;
        assert!(!matches!(it.pointer(&android_scene(false), edge), Effect::Back(_)), "iOS and Expo scenes have no system back");
    }

    #[test]
    fn browser_edge_swipe_over_an_app_touch_becomes_back() {
        use crate::scene::{Node, Rect};
        let mut scene = android_scene(true);
        let mut tap = Node::new("tap", "clickable");
        tap.parent = Some(0);
        tap.action = Some(1);
        tap.bounds = Rect { x: 0.0, y: 200.0, w: 400.0, h: 200.0 };
        tap.gesture = Some(Box::new(onesim_protocol::GestureMod { key: "tap#m0".into(), pans: false, axis: None }));
        scene.nodes.push(tap);
        let mut it = Interaction::default();
        // The browser: pointer down (an app touch), then drag begin at the same point once the finger moves.
        let Effect::Gesture(g) = it.pointer(&scene, PointerEvent::new(PointerKind::Down, 4.0, 300.0)) else { panic!("app touch") };
        assert_eq!(g[0].phase, TouchPhase::Start);
        let Effect::Gesture(g) = it.drag(&scene, DragPhase::Begin, 4.0, 300.0, 1000.0) else { panic!("cancel") };
        assert_eq!(g.iter().map(|e| e.phase).collect::<Vec<_>>(), [TouchPhase::Cancel], "the system takes the touch");
        assert!(!it.holding());
        let b = back_events(it.drag(&scene, DragPhase::Move, 104.0, 300.0, 1016.0));
        assert_eq!(b.iter().map(|e| e.phase).collect::<Vec<_>>(), [BackPhase::Start, BackPhase::Progress]);
        assert_eq!((b[0].x, b[0].edge), (4.0, SwipeEdge::Left));
        assert!((b[1].progress - 0.25).abs() < 1e-9 && b[1].time > b[0].time);
        let b = back_events(it.drag(&scene, DragPhase::End, 204.0, 300.0, 1032.0));
        assert_eq!(b.iter().map(|e| e.phase).collect::<Vec<_>>(), [BackPhase::Commit]);
        // Taken over and released without moving: start and release together.
        it.pointer(&scene, PointerEvent::new(PointerKind::Down, 396.0, 300.0));
        assert!(matches!(it.drag(&scene, DragPhase::Begin, 396.0, 300.0, 2000.0), Effect::Gesture(_)));
        let b = back_events(it.drag(&scene, DragPhase::End, 396.0, 300.0, 2016.0));
        assert_eq!(b.iter().map(|e| e.phase).collect::<Vec<_>>(), [BackPhase::Start, BackPhase::Cancel]);
        // Taken over, then the app goes to the background before any move: the guest saw no start, so no cancel.
        it.pointer(&scene, PointerEvent::new(PointerKind::Down, 4.0, 300.0));
        it.drag(&scene, DragPhase::Begin, 4.0, 300.0, 3000.0);
        assert_eq!(it.cancel_touches(&scene), Effect::None);
        // An ordinary tap at the edge stays the app's.
        it.pointer(&scene, PointerEvent::new(PointerKind::Down, 4.0, 300.0));
        let Effect::Gesture(g) = it.pointer(&scene, PointerEvent::new(PointerKind::Up, 4.0, 300.0)) else { panic!("tap") };
        assert_eq!(g[0].phase, TouchPhase::End);
        // A drag that began away from the edge is not taken (the app's finger, a different start).
        it.pointer(&scene, PointerEvent::new(PointerKind::Down, 200.0, 300.0));
        assert!(!matches!(it.drag(&scene, DragPhase::Begin, 4.0, 300.0, 4000.0), Effect::Back(_)));
    }

    #[test]
    fn back_key_is_a_lone_commit() {
        let mut it = Interaction::default();
        let key = KeyboardEvent::Key { key: "back".into() };
        let b = back_events(it.keyboard(&android_scene(true), key.clone()).unwrap());
        assert_eq!(b.len(), 1);
        assert_eq!((b[0].phase, b[0].edge, b[0].progress), (BackPhase::Commit, SwipeEdge::None, 0.0));
        assert!(it.keyboard(&android_scene(false), key).is_err());
    }

    #[test]
    fn live_back_swipe_follows_the_finger_and_can_be_cancelled() {
        let scene = android_scene(true);
        let mut it = Interaction::default();
        let start = back_events(it.drag(&scene, DragPhase::Begin, 3.0, 400.0, 1000.0));
        assert_eq!(start[0].phase, BackPhase::Start);
        let mv = back_events(it.drag(&scene, DragPhase::Move, 103.0, 410.0, 1016.0));
        assert_eq!((mv[0].phase, mv[0].x, mv[0].y), (BackPhase::Progress, 103.0, 410.0));
        assert!((mv[0].progress - 0.25).abs() < 1e-9);
        // The app goes to the background mid-swipe: the back is cancelled where the finger was.
        let c = back_events(it.cancel_touches(&scene));
        assert_eq!((c[0].phase, c[0].x), (BackPhase::Cancel, 103.0));
        assert_eq!(it.drag(&scene, DragPhase::End, 200.0, 410.0, 1100.0), Effect::None, "the swipe is over");
        // A new live swipe that ends past the trigger commits.
        it.drag(&scene, DragPhase::Begin, 397.0, 400.0, 2000.0);
        let end = back_events(it.drag(&scene, DragPhase::End, 300.0, 400.0, 2100.0));
        assert_eq!((end[0].phase, end[0].edge), (BackPhase::Commit, SwipeEdge::Right));
    }

    #[test]
    fn double_click_is_two_taps_on_gesture_views() {
        use crate::scene::{Node, Rect};
        let mut root = Node::new("root", "screen");
        root.bounds = Rect { x: 0.0, y: 0.0, w: 400.0, h: 800.0 };
        let mut tap = Node::new("tap", "clickable");
        tap.parent = Some(0);
        tap.action = Some(1);
        tap.bounds = Rect { x: 10.0, y: 10.0, w: 100.0, h: 40.0 };
        tap.gesture = Some(Box::new(onesim_protocol::GestureMod { key: "tap#m0".into(), pans: false, axis: None }));
        let scene = Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(),
            nodes: vec![root, tap], unsupported_symbols: vec![], notes: vec![] };
        assert!(scene.gesture_touch_at(20.0, 20.0), "a keyed clickable takes its own touches as a gesture view");
        assert!(!scene.gesture_touch_at(200.0, 200.0));
        let mut it = Interaction::default();
        let Effect::Gesture(g) = it.pointer(&scene, PointerEvent::new(PointerKind::DoubleClick, 20.0, 20.0)) else { panic!("gesture") };
        assert_eq!(g.iter().map(|t| t.phase).collect::<Vec<_>>(), [TouchPhase::Start, TouchPhase::End, TouchPhase::Start, TouchPhase::End]);
        let t: Vec<f64> = g.iter().map(|e| e.time - g[0].time).collect();
        // Each finger down 48 ms, the second one 100 ms after the first lifts: inside Android's 40...300 ms window.
        assert_eq!(t, [0.0, 48.0, 148.0, 196.0]);
        assert!(g.iter().all(|e| e.targets.len() == 1 && e.targets[0].key == "tap#m0"));
        assert!(it.acted);
    }

    #[test]
    fn leaving_the_foreground_cancels_touches() {
        use crate::scene::{Node, Rect, ScrollInfo};
        let mut list = Node::new("list", "list");
        list.bounds = Rect { x: 0.0, y: 0.0, w: 400.0, h: 800.0 };
        list.scroll = Some(ScrollInfo { vertical: true, offset: (0.0, 0.0), max: (0.0, 500.0), ..ScrollInfo::default() });
        let mut held = Node::new("held", "held");
        held.parent = Some(0);
        held.bounds = Rect { x: 16.0, y: 100.0, w: 370.0, h: 52.0 };
        held.gesture = Some(Box::new(onesim_protocol::GestureMod { key: "held#press".into(), pans: false, axis: None }));
        let scene = Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(),
            nodes: vec![list, held], unsupported_symbols: vec![], notes: vec![] };

        // A finger resting on a long-press view: the gesture gets `cancel`, and holding reports nothing after.
        let mut it = Interaction::default();
        it.drag(&scene, DragPhase::Begin, 200.0, 126.0, 0.0);
        assert!(it.holding());
        match it.cancel_touches(&scene) {
            Effect::Gesture(g) => assert_eq!(g.iter().map(|t| t.phase).collect::<Vec<_>>(), vec![TouchPhase::Cancel]),
            other => panic!("{other:?}"),
        }
        assert!(!it.holding());
        assert!(matches!(it.hold(1.0), Effect::None));
        assert!(matches!(it.cancel_touches(&scene), Effect::None), "nothing left to cancel");

        // A scroll drag past the top edge settles at rest instead of staying stranded under a lifted finger.
        let mut it = Interaction::default();
        it.drag(&scene, DragPhase::Begin, 200.0, 400.0, 0.0);
        it.drag(&scene, DragPhase::Move, 200.0, 500.0, 16.0);
        it.drag(&scene, DragPhase::Move, 200.0, 600.0, 32.0);
        assert!(it.has_drag_target());
        let pulled = it.scroll["list"].1;
        assert!(pulled < -50.0, "pulled past the top: {pulled}");
        let mut laid_out = scene.clone();
        laid_out.nodes[0].scroll.as_mut().unwrap().offset = (0.0, pulled);   // the host lays out the drag
        it.cancel_touches(&laid_out);
        assert!(!it.has_drag_target());
        assert!(it.moving("list"), "a settle back to the edge is queued");
    }

    #[test]
    fn axis_locked_pan_hands_cross_axis_drags_to_the_scroller() {
        use crate::scene::{Node, Rect, ScrollInfo};
        // A list (vertical scroller) holding a row whose swipe follows only horizontal movement.
        let mut list = Node::new("list", "list");
        list.bounds = Rect { x: 0.0, y: 0.0, w: 400.0, h: 800.0 };
        list.scroll = Some(ScrollInfo { vertical: true, offset: (0.0, 0.0), max: (0.0, 500.0), ..ScrollInfo::default() });
        let mut row = Node::new("row", "row");
        row.parent = Some(0);
        row.bounds = Rect { x: 16.0, y: 100.0, w: 370.0, h: 52.0 };
        row.gesture = Some(Box::new(onesim_protocol::GestureMod { key: "row#swipe".into(), pans: true, axis: Some(onesim_protocol::Axis::Horizontal) }));
        let scene = Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(),
            nodes: vec![list, row], unsupported_symbols: vec![], notes: vec![] };
        let phases = |e: Effect| match e { Effect::Gesture(g) => g.into_iter().map(|t| t.phase).collect::<Vec<_>>(), other => panic!("{other:?}") };

        // Vertical: the row sees a cancel and the list scrolls.
        let mut it = Interaction::default();
        assert_eq!(phases(it.drag(&scene, DragPhase::Begin, 200.0, 126.0, 0.0)), vec![TouchPhase::Start]);
        assert_eq!(phases(it.drag(&scene, DragPhase::Move, 202.0, 96.0, 16.0)), vec![TouchPhase::Cancel]);
        it.drag(&scene, DragPhase::Move, 202.0, 66.0, 32.0);
        assert!(it.scroll.get("list").is_some_and(|o| o.1 > 30.0), "list scrolled: {:?}", it.scroll);

        // Horizontal: the row keeps the touch.
        let mut it = Interaction::default();
        it.drag(&scene, DragPhase::Begin, 200.0, 126.0, 0.0);
        assert_eq!(phases(it.drag(&scene, DragPhase::Move, 170.0, 128.0, 16.0)), vec![TouchPhase::Move]);
        assert_eq!(phases(it.drag(&scene, DragPhase::Move, 120.0, 160.0, 32.0)), vec![TouchPhase::Move], "decided once");
        assert_eq!(phases(it.drag(&scene, DragPhase::End, 120.0, 160.0, 48.0)), vec![TouchPhase::End]);
        assert!(it.scroll.get("list").is_none_or(|o| o.1 == 0.0));

        // Within the slop nothing is decided yet.
        let mut it = Interaction::default();
        it.drag(&scene, DragPhase::Begin, 200.0, 126.0, 0.0);
        assert_eq!(phases(it.drag(&scene, DragPhase::Move, 201.0, 129.0, 16.0)), vec![TouchPhase::Move]);
    }

    #[test]
    fn row_swipe_takes_horizontal_drags_from_a_button_in_the_row() {
        use crate::scene::{Node, Rect, ScrollInfo};
        // A list row (NavigationLink / Button) whose button spans the row, under the row's horizontal swipe.
        let mut list = Node::new("list", "list");
        list.bounds = Rect { x: 0.0, y: 0.0, w: 400.0, h: 800.0 };
        list.scroll = Some(ScrollInfo { vertical: true, offset: (0.0, 0.0), max: (0.0, 500.0), ..ScrollInfo::default() });
        let mut row = Node::new("row", "row");
        row.parent = Some(0);
        row.bounds = Rect { x: 16.0, y: 100.0, w: 370.0, h: 52.0 };
        row.gesture = Some(Box::new(onesim_protocol::GestureMod { key: "row#swipe".into(), pans: true, axis: Some(onesim_protocol::Axis::Horizontal) }));
        let mut button = Node::new("button", "link");
        button.parent = Some(1);
        button.bounds = row.bounds;
        button.action = Some(7);
        let scene = Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(),
            nodes: vec![list, row, button], unsupported_symbols: vec![], notes: vec![] };
        let phases = |e: Effect| match e { Effect::Gesture(g) => g.into_iter().map(|t| t.phase).collect::<Vec<_>>(), other => panic!("{other:?}") };
        let down = |kind| PointerEvent::new(kind, 300.0, 126.0);

        // A tap still fires the button.
        let mut it = Interaction::default();
        assert!(matches!(it.pointer(&scene, down(PointerKind::Click)), Effect::Action { id: 7, .. }));

        // A live horizontal drag: the press is dropped and the swipe sees the whole touch from where it came down.
        let mut it = Interaction::default();
        assert!(matches!(it.pointer(&scene, down(PointerKind::Down)), Effect::None));
        assert!(!matches!(it.drag(&scene, DragPhase::Begin, 300.0, 126.0, 0.0), Effect::Gesture(_)));
        assert!(!matches!(it.drag(&scene, DragPhase::Move, 296.0, 127.0, 8.0), Effect::Gesture(_)), "within the slop");
        assert_eq!(phases(it.drag(&scene, DragPhase::Move, 260.0, 128.0, 16.0)), vec![TouchPhase::Start, TouchPhase::Move]);
        assert!(it.scroll.get("list").is_none_or(|o| o.1 == 0.0), "the list stays put: {:?}", it.scroll);
        assert_eq!(phases(it.drag(&scene, DragPhase::Move, 200.0, 160.0, 32.0)), vec![TouchPhase::Move]);
        assert_eq!(phases(it.drag(&scene, DragPhase::End, 200.0, 160.0, 48.0)), vec![TouchPhase::End]);
        assert!(!matches!(it.pointer(&scene, PointerEvent::new(PointerKind::Up, 200.0, 160.0)), Effect::Action { .. }));

        // A vertical drag on the button scrolls the list and never reaches the swipe.
        let mut it = Interaction::default();
        it.drag(&scene, DragPhase::Begin, 300.0, 126.0, 0.0);
        assert!(!matches!(it.drag(&scene, DragPhase::Move, 302.0, 96.0, 16.0), Effect::Gesture(_)));
        assert!(!matches!(it.drag(&scene, DragPhase::Move, 260.0, 66.0, 32.0), Effect::Gesture(_)), "decided once");
        assert!(it.scroll.get("list").is_some_and(|o| o.1 > 30.0), "list scrolled: {:?}", it.scroll);

        // A whole synthesized drag swipes the row too.
        let mut it = Interaction::default();
        let e = it.pointer(&scene, PointerEvent::moved(PointerKind::Drag, 300.0, 126.0, -120.0, 0.0));
        let p = phases(e);
        assert_eq!((p.first(), p.last()), (Some(&TouchPhase::Start), Some(&TouchPhase::End)), "{p:?}");
    }

    #[test]
    fn rubber_band_resists_and_round_trips() {
        assert_eq!(rubber(0.0, 800.0), 0.0);
        assert!((rubber(100.0, 800.0) - 51.46).abs() < 0.01, "{}", rubber(100.0, 800.0));
        assert!(rubber(1e9, 800.0) < 800.0, "never past the viewport");
        for o in [-120.0, -3.0, 0.0, 500.0, 1000.0, 1090.0] {
            assert!((shown(unshown(o, 1000.0, 800.0), 1000.0, 800.0) - o).abs() < 1e-6);
        }
    }

    #[test]
    fn flick_decelerates_like_uiscrollview() {
        // v0 / ln(1/0.998 per ms): a 1000 pt/s flick travels ~500 pt.
        let (o, _, t) = settle(0.0, 1000.0, 1e6);
        assert!((o - 495.0).abs() < 10.0, "travelled {o}");
        assert!((1.5..2.5).contains(&t), "took {t}s");
    }

    #[test]
    fn flick_into_edge_bounces_back() {
        let (o, peak, t) = settle(900.0, 3000.0, 1000.0);
        assert_eq!(o, 1000.0, "rests at the edge");
        assert!((1050.0..1300.0).contains(&peak), "overshoot peak {peak}");
        assert!(t < 1.5, "settles in {t}s");
    }

    #[test]
    fn released_overscroll_springs_back() {
        let (o, _, t) = settle(-80.0, 0.0, 1000.0);
        assert_eq!(o, 0.0);
        assert!((0.3..0.9).contains(&t), "bounce back took {t}s");
    }

    #[test]
    fn popped_screen_offsets_do_not_carry_over() {
        use crate::scene::{Node, Rect, ScrollInfo};
        let screen = |with_scroller: bool| {
            let mut n = Node::new("0/s1", "scroll");
            n.bounds = Rect { x: 0.0, y: 0.0, w: 400.0, h: 800.0 };
            n.scroll = Some(ScrollInfo { vertical: true, offset: (0.0, 0.0), max: (0.0, 500.0), ..ScrollInfo::default() });
            let nodes = if with_scroller { vec![n] } else { vec![] };
            Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light,
                ios: Default::default(), nodes, unsupported_symbols: vec![], notes: vec![] }
        };
        let mut it = Interaction::default();
        let ev = |kind, dy| PointerEvent::moved(kind, 100.0, 100.0, 0.0, dy);
        assert_eq!(it.pointer(&screen(true), ev(PointerKind::Scroll, 120.0)), Effect::Redraw);
        assert_eq!(it.scroll.get("0/s1"), Some(&(0.0, 120.0)));
        // Back to a screen without it (the pop), then a new screen reusing the id starts at the top.
        it.pointer(&screen(false), ev(PointerKind::Click, 0.0));
        assert!(it.scroll.is_empty() && !it.live());
    }

    #[test]
    fn slider_tracks_the_finger_even_outside_its_bounds() {
        let mut n = crate::Node::new("slider", "slider");
        n.bounds = crate::Rect { x: 10.0, y: 10.0, w: 100.0, h: 20.0 };
        n.role = Role::Slider;
        n.range = Some((0.0, 10.0, 20.0));
        n.field = Some(4);
        let scene = Scene { size: (120.0, 100.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes: vec![n], unsupported_symbols: vec![], notes: vec![] };
        let mut it = Interaction { version: 3, ..Default::default() };
        assert_eq!(it.drag(&scene, DragPhase::Begin, 40.0, 20.0, 0.0), Effect::None);
        assert_eq!(it.drag(&scene, DragPhase::Move, 60.0, 50.0, 16.0), Effect::TextInput { field: 4, version: 3, text: "5".into() });
        it.version = 4;
        assert_eq!(it.drag(&scene, DragPhase::End, 130.0, 50.0, 32.0), Effect::TextInput { field: 4, version: 4, text: "10".into() });
        assert!(it.slider_drag.is_none() && it.scroll.is_empty());
    }

    #[test]
    fn large_title_never_rests_half_collapsed() {
        use crate::scene::{Node, Rect, ScrollInfo};
        let scene = |off: f64| {
            let mut n = Node::new("l", "list");
            n.bounds = Rect { x: 0.0, y: 0.0, w: 400.0, h: 800.0 };
            n.scroll = Some(ScrollInfo { vertical: true, offset: (0.0, off), max: (0.0, 500.0), snap: Some(52.0), ..ScrollInfo::default() });
            Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light,
                ios: Default::default(), nodes: vec![n], unsupported_symbols: vec![], notes: vec![] }
        };
        for (start, want) in [(20.0, 0.0), (40.0, 52.0)] {
            let mut it = Interaction::default();
            // A slow drag to `start`, released without a fling.
            it.drag(&scene(0.0), DragPhase::Begin, 200.0, 400.0, 0.0);
            it.drag(&scene(0.0), DragPhase::Move, 200.0, 400.0 - start, 500.0);
            it.drag(&scene(start), DragPhase::End, 200.0, 400.0 - start, 900.0);
            let mut off = start;
            for _ in 0..120 {
                if !it.tick(&scene(off), 1.0 / 60.0) {
                    break;
                }
                off = it.scroll["l"].1;
            }
            assert!((off - want).abs() < 1e-9, "released at {start}: rests at {off}, want {want}");
            assert!(!it.live());
        }
    }

    #[test]
    fn page_stops_include_the_max_offset() {
        assert_eq!(page_stops(100.0, 250.0), vec![0.0, 100.0, 200.0, 250.0]);
        assert_eq!(page_stops(100.0, 200.0), vec![0.0, 100.0, 200.0]);
    }

    #[test]
    fn nearest_stop_prefers_the_lower_on_a_tie() {
        let stops = [0.0, 100.0, 200.0, 250.0];
        assert_eq!(nearest_stop(140.0, &stops), 100.0);
        assert_eq!(nearest_stop(160.0, &stops), 200.0);
        assert_eq!(nearest_stop(150.0, &stops), 100.0);
    }

    #[test]
    fn scroll_anchor_offset_aligns_and_clamps() {
        assert_eq!(scroll_anchor_offset(500.0, 200.0, 40.0, 0.0, 800.0), 500.0);
        assert_eq!(scroll_anchor_offset(500.0, 200.0, 40.0, 0.5, 800.0), 420.0);
        assert_eq!(scroll_anchor_offset(900.0, 100.0, 20.0, 0.0, 800.0), 800.0);
    }

    fn paging_scene(off: f64, snap: Option<f64>) -> Scene {
        use crate::scene::{Node, Rect, ScrollInfo};
        let mut n = Node::new("s", "scroll");
        n.bounds = Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0 };
        n.scroll = Some(ScrollInfo { vertical: true, offset: (0.0, off), max: (0.0, 300.0), snap, page: Some(100.0), ..ScrollInfo::default() });
        Scene { size: (100.0, 100.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes: vec![n], unsupported_symbols: vec![], notes: vec![] }
    }

    #[test]
    fn view_aligned_stops_clamp_to_the_max_offset() {
        use crate::scene::{Node, Rect, ScrollInfo};
        let mut scroll = Node::new("s", "scroll");
        scroll.bounds = Rect { x: 0.0, y: 0.0, w: 370.0, h: 72.0 };
        scroll.scroll = Some(ScrollInfo {
            vertical: false,
            offset: (500.0, 0.0),
            max: (590.0, 0.0),
            aligned: true,
            ..ScrollInfo::default()
        });
        let page = |id, content: f64| {
            let mut n = Node::new(id, "page");
            n.bounds = Rect { x: content - 500.0, y: 0.0, w: 320.0, h: 72.0 };
            n.parent = Some(0);
            n.scroll_target = true;
            n
        };
        let scene = Scene {
            size: (370.0, 72.0),
            appearance: onesim_protocol::Appearance::Light,
            ios: Default::default(),
            nodes: vec![scroll, page("a", 0.0), page("b", 320.0), page("c", 640.0)],
            unsupported_symbols: vec![],
            notes: vec![],
        };
        let stops = scroll_rest_stops(&scene, 0);
        assert!(stops.iter().all(|s| *s <= 590.0), "stops {stops:?} pass the max offset");
        assert_eq!(nearest_stop(560.0, &stops), 590.0);
    }

    #[test]
    fn parked_paging_offset_does_not_snap() {
        let scene = paging_scene(40.0, None);
        let mut it = Interaction::default();
        assert!(!it.tick(&scene, 1.0));
        assert_eq!(it.scroll.get("s").copied().unwrap_or((0.0, 40.0)).1, 40.0);
    }

    #[test]
    fn paging_drag_at_rest_springs_to_the_nearest_stop() {
        let scene = |off: f64| paging_scene(off, None);
        let mut it = Interaction::default();
        it.drag(&scene(40.0), DragPhase::Begin, 10.0, 10.0, 0.0);
        it.drag(&scene(40.0), DragPhase::End, 10.0, 10.0, 0.0);
        let mut off = 40.0;
        for _ in 0..4 {
            if !it.tick(&scene(off), 1.0) {
                break;
            }
            off = it.scroll["s"].1;
        }
        assert!((off - 0.0).abs() < 1e-6, "rests at {off}");
    }

    #[test]
    fn title_snap_beats_paging_in_the_collapse_band() {
        let scene = |off: f64| paging_scene(off, Some(52.0));
        for (start, want) in [(20.0, 0.0), (40.0, 52.0)] {
            let mut it = Interaction::default();
            it.drag(&scene(0.0), DragPhase::Begin, 50.0, 80.0, 0.0);
            it.drag(&scene(0.0), DragPhase::Move, 50.0, 80.0 - start, 500.0);
            it.drag(&scene(start), DragPhase::End, 50.0, 80.0 - start, 900.0);
            let mut off = start;
            for _ in 0..120 {
                if !it.tick(&scene(off), 1.0 / 60.0) {
                    break;
                }
                off = it.scroll["s"].1;
            }
            assert!((off - want).abs() < 1e-9, "released at {start}: rests at {off}, want {want}");
        }
    }

    #[test]
    fn rubber_and_scroll_momentum_handle_zero_and_negative_bounds() {
        for (x, d) in [(0.0, 0.0), (100.0, 0.0), (-50.0, 400.0), (10.0, -5.0), (f64::NAN, 400.0), (10.0, f64::NAN)] {
            let r = rubber(x, d);
            let rd = rubber_deriv(x, d);
            assert!(r.is_finite() && rd.is_finite() && r >= 0.0, "({x},{d}) -> ({r},{rd})");
        }
        let (o1, v1) = step_with(0.0, -500.0, -20.0, 0.016, None, f64::NAN, false, SPRING);
        assert!(o1.is_finite() && v1.is_finite() && o1 == 0.0 && v1 == 0.0);
        let (o2, v2) = step_with(f64::NAN, f64::INFINITY, 0.0, 0.016, None, -1.0, true, f64::NAN);
        assert!(o2.is_finite() && v2.is_finite());
    }

    #[test]
    fn mid_fling_catch_stops_momentum_and_redrags_smoothly() {
        use crate::scene::{Node, Rect, ScrollInfo};
        let scene_at = |off: f64| {
            let mut n = Node::new("s", "scroll");
            n.bounds = Rect { x: 0.0, y: 0.0, w: 402.0, h: 800.0 };
            n.scroll = Some(ScrollInfo { vertical: true, offset: (0.0, off), max: (0.0, 2000.0), ..ScrollInfo::default() });
            Scene { size: (402.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes: vec![n], unsupported_symbols: vec![], notes: vec![] }
        };
        let mut it = Interaction::default();
        it.drag(&scene_at(0.0), DragPhase::Begin, 200.0, 600.0, 0.0);
        it.drag(&scene_at(0.0), DragPhase::Move, 200.0, 520.0, 16.0);
        it.drag(&scene_at(80.0), DragPhase::End, 200.0, 440.0, 32.0);
        assert!(it.has_active_motion(), "fling coasts after release");
        let mut off = it.scroll["s"].1;
        for _ in 0..5 {
            assert!(it.tick(&scene_at(off), 1.0 / 60.0));
            off = it.scroll["s"].1;
        }
        assert!(off > 170.0, "coasted further: {off}");
        // Catch mid-fling with DragPhase::Begin -> momentum clears and re-drag tracks 1:1 from caught offset.
        it.drag(&scene_at(off), DragPhase::Begin, 200.0, 400.0, 200.0);
        assert!(!it.scrolling(), "catching a fling stops active coasting");
        it.drag(&scene_at(off), DragPhase::Move, 200.0, 430.0, 216.0);
        let caught = it.scroll["s"].1;
        assert!((caught - (off - 30.0)).abs() < 1e-6, "redrag from {off}: got {caught}");
    }

    #[test]
    fn sheet_upward_stretch_bounded_and_locked_sheet_resists_dismiss() {
        use crate::scene::{Node, Rect};
        let sheet_scene = |top: f64, detent: usize, dismiss: Option<u64>| {
            let mut sh = Node::new("sheet0", "sheet");
            sh.bounds = Rect { x: 0.0, y: top, w: 402.0, h: 874.0 - top };
            sh.sheet = Some(crate::SheetInfo { tops: vec![415.0, 62.0], detent, top, dismiss, scrolls_first: false });
            Scene { size: (402.0, 874.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes: vec![sh], unsupported_symbols: vec![], notes: vec![] }
        };
        // Large sheet dragged up by -250pt stays bounded >= 62 - 16 (below status bar / Dynamic Island).
        let mut it = Interaction::default();
        let s = sheet_scene(62.0, 1, Some(7));
        it.drag(&s, DragPhase::Begin, 200.0, 300.0, 0.0);
        it.drag(&s, DragPhase::Move, 200.0, 50.0, 32.0);
        let dragged_top = it.sheets["sheet0"].top.unwrap();
        assert!((62.0 - 16.0..62.0).contains(&dragged_top), "upward stretch {dragged_top} must stay clear of status bar");
        it.drag(&sheet_scene(dragged_top, 1, Some(7)), DragPhase::End, 200.0, 50.0, 200.0);
        assert!(it.has_active_motion());
        for _ in 0..120 {
            let t = it.sheets.get("sheet0").and_then(|p| p.top).unwrap_or(62.0);
            if !it.tick(&sheet_scene(t, 1, Some(7)), 1.0 / 60.0) {
                break;
            }
        }
        assert!(it.sheets["sheet0"].top.is_none());

        // Locked medium sheet resists downward drag with SHEET_RUBBER_DIM and springs back without dismissing.
        let mut it2 = Interaction::default();
        let s2 = sheet_scene(415.0, 0, None);
        it2.drag(&s2, DragPhase::Begin, 200.0, 500.0, 0.0);
        it2.drag(&s2, DragPhase::Move, 200.0, 750.0, 32.0);
        let pull_top = it2.sheets["sheet0"].top.unwrap();
        assert!(pull_top > 415.0 && pull_top < 550.0, "locked sheet rubber-bands: {pull_top}");
        let end_eff = it2.drag(&sheet_scene(pull_top, 0, None), DragPhase::End, 200.0, 750.0, 200.0);
        assert_eq!(end_eff, Effect::Redraw, "locked sheet must not fire dismiss action");
    }

    #[test]
    fn nav_back_drag_cancel_and_fast_flick_commit() {
        use crate::scene::{Node, Rect};
        let mut nav = Node::new("nav", "navigation");
        nav.bounds = Rect { x: 0.0, y: 0.0, w: 402.0, h: 874.0 };
        nav.nav_back = Some(42);
        let scene = Scene { size: (402.0, 874.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes: vec![nav], unsupported_symbols: vec![], notes: vec![] };

        // Slow drag < 50% (100pt / 402pt) cancels and springs back to 0.
        let mut it = Interaction::default();
        it.drag(&scene, DragPhase::Begin, 4.0, 400.0, 0.0);
        assert_eq!(it.drag(&scene, DragPhase::Move, 100.0, 400.0, 500.0), Effect::Redraw);
        let cancel = it.drag(&scene, DragPhase::End, 100.0, 400.0, 700.0);
        assert_eq!(cancel, Effect::Redraw, "slow <50% drag must cancel rather than commit");
        assert!(it.has_active_motion());
        while it.tick(&scene, 1.0 / 60.0) {}
        assert!(it.nav_back_x.is_none());

        // Fast rightward flick from left edge (60pt over 32ms) commits via velocity projection!
        let mut it2 = Interaction::default();
        it2.drag(&scene, DragPhase::Begin, 4.0, 400.0, 0.0);
        it2.drag(&scene, DragPhase::Move, 34.0, 400.0, 16.0);
        let commit = it2.drag(&scene, DragPhase::End, 64.0, 400.0, 32.0);
        assert!(matches!(commit, Effect::Action { id: 42, .. }), "fast flick must commit: {commit:?}");
    }

    #[test]
    fn toggle_drag_scrub_cancel_commit_and_hold_droplet() {
        use crate::scene::{Node, Rect};
        let mut sw = Node::new("t#switch", "switch");
        sw.role = Role::Toggle;
        sw.action = Some(11);
        sw.value = Some("off".into());
        sw.fill = Some(Color::rgba(0.47, 0.47, 0.5, 0.16));
        sw.bounds = Rect { x: 100.0, y: 200.0, w: 63.0, h: 28.0 };
        let mut knob = Node::new("t#knob", "knob");
        knob.parent = Some(0);
        knob.bounds = Rect { x: 102.0, y: 202.0, w: 39.0, h: 24.0 };
        knob.fill = Some(Color::rgba(1.0, 1.0, 1.0, 1.0));
        let scene = Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes: vec![sw, knob], unsupported_symbols: vec![], notes: vec![] };

        // 1. Down hold inflates clear glass droplet and settles while held so --settle terminates.
        let mut it = Interaction::default();
        assert_eq!(it.pointer(&scene, PointerEvent::new(PointerKind::Down, 120.0, 214.0)), Effect::None);
        for _ in 0..5 {
            it.tick(&scene, 1.0 / 60.0);
        }
        let mut sc_hold = scene.clone();
        it.apply_pressed(&mut sc_hold);
        assert_eq!(sc_hold.nodes[1].glass.as_ref().map(|g| g.variant), Some(crate::glass::GlassVariant::Clear));
        assert!(sc_hold.nodes[1].glass.unwrap().lens > 0.3 && sc_hold.nodes[1].bounds.h > 26.0);
        for _ in 0..120 {
            it.tick(&scene, 1.0 / 60.0);
        }
        assert!(!it.has_active_motion(), "held switch droplet must report settled to prevent infinite --settle loop");
        assert_eq!(it.pointer(&scene, PointerEvent::new(PointerKind::Up, 120.0, 214.0)), Effect::Action { id: 11, version: 0 });

        // 2. Short scrub (+7pt < midpoint & < 12pt) blends live position/color and cancels smoothly without firing.
        let mut it2 = Interaction::default();
        assert_eq!(it2.drag(&scene, DragPhase::Begin, 112.0, 214.0, 0.0), Effect::None);
        assert!(it2.has_drag_target());
        assert_eq!(it2.drag(&scene, DragPhase::Move, 119.0, 214.0, 32.0), Effect::None);
        let mut sc_mid = scene.clone();
        it2.apply_pressed(&mut sc_mid);
        assert!(sc_mid.nodes[1].bounds.x > 103.0);
        assert_eq!(it2.drag(&scene, DragPhase::End, 119.0, 214.0, 1000.0), Effect::None);
        assert!(it2.has_active_motion());
        for _ in 0..120 {
            it2.tick(&scene, 1.0 / 60.0);
        }
        assert!(!it2.has_active_motion());

        // 3. Past-midpoint / >= 12pt drag commits on End.
        let mut it3 = Interaction::default();
        it3.drag(&scene, DragPhase::Begin, 112.0, 214.0, 0.0);
        it3.drag(&scene, DragPhase::Move, 128.0, 214.0, 16.0);
        assert_eq!(it3.drag(&scene, DragPhase::End, 128.0, 214.0, 1000.0), Effect::Action { id: 11, version: 0 });

        // 4. Fast flick (< 12pt distance over 8ms) commits via velocity.
        let mut it4 = Interaction::default();
        it4.drag(&scene, DragPhase::Begin, 112.0, 214.0, 0.0);
        it4.drag(&scene, DragPhase::Move, 119.0, 214.0, 16.0);
        assert_eq!(it4.drag(&scene, DragPhase::End, 119.0, 214.0, 24.0), Effect::Action { id: 11, version: 0 });
    }

    #[test]
    fn tabbar_and_segmented_scrub_commit_and_cancel() {
        use crate::scene::{Node, Rect};
        let make_bar = |kind, thumb_kind, pfx| {
            let mut bar = Node::new(format!("0#{kind}"), kind);
            bar.bounds = Rect { x: 20.0, y: 740.0, w: 200.0, h: 61.0 };
            let mut pill = Node::new(format!("0#{thumb_kind}"), thumb_kind);
            pill.parent = Some(0);
            pill.bounds = Rect { x: 24.0, y: 744.0, w: 94.0, h: 54.0 };
            pill.fill = Some(Color::rgba(0.9, 0.9, 0.9, 1.0));
            let mut b0 = Node::new(format!("0#{pfx}0"), "button");
            b0.parent = Some(0);
            b0.role = Role::Button;
            b0.action = Some(1);
            b0.bounds = Rect { x: 24.0, y: 744.0, w: 94.0, h: 54.0 };
            let mut b1 = Node::new(format!("0#{pfx}1"), "button");
            b1.parent = Some(0);
            b1.role = Role::Button;
            b1.action = Some(2);
            b1.bounds = Rect { x: 118.0, y: 744.0, w: 94.0, h: 54.0 };
            Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes: vec![bar, pill, b0, b1], unsupported_symbols: vec![], notes: vec![] }
        };

        for (kind, thumb, pfx, lens_kind) in [
            ("tabbar", "tabpill", "tab-", "tablens"),
            ("segmented", "segment-thumb", "seg", "segment-lens"),
        ] {
            let scene = make_bar(kind, thumb, pfx);
            let mut it = Interaction::default();
            assert_eq!(it.drag(&scene, DragPhase::Begin, 70.0, 770.0, 0.0), Effect::None);
            assert!(it.has_drag_target());
            assert_eq!(it.drag(&scene, DragPhase::Move, 100.0, 770.0, 32.0), Effect::None);
            it.tick(&scene, 0.08);
            let mut sc_drag = scene.clone();
            it.apply_pressed(&mut sc_drag);
            let lens = sc_drag.nodes.iter().find(|n| n.kind == lens_kind).expect("lens active during scrub");
            assert_eq!(lens.glass.as_ref().map(|g| g.variant), Some(crate::glass::GlassVariant::Clear));
            // Drag to second item and commit.
            it.drag(&scene, DragPhase::Move, 165.0, 770.0, 64.0);
            assert_eq!(it.drag(&scene, DragPhase::End, 165.0, 770.0, 120.0), Effect::Action { id: 2, version: 0 });

            // Drag partially and release over same first item -> cancels without firing.
            let mut it_cancel = Interaction::default();
            it_cancel.drag(&scene, DragPhase::Begin, 70.0, 770.0, 0.0);
            it_cancel.drag(&scene, DragPhase::Move, 90.0, 770.0, 32.0);
            assert_eq!(it_cancel.drag(&scene, DragPhase::End, 80.0, 770.0, 120.0), Effect::None);
            assert!(it_cancel.has_active_motion());
        }
    }

    #[test]
    fn slider_ltr_and_rtl_clear_droplet_preserves_editing_contracts() {
        use crate::scene::{Node, Rect};
        for rtl in [false, true] {
            let mut sl = Node::new("s", "slider");
            sl.role = Role::Slider;
            sl.range = Some((0.0, 100.0, 38.0));
            sl.field = Some(5);
            sl.slider_editing = true;
            sl.slider_drag_only = true;
            sl.slider_rtl = rtl;
            sl.bounds = Rect { x: 20.0, y: 300.0, w: 238.0, h: 32.0 };
            let mut th = Node::new("s#thumb", "slider-thumb");
            th.parent = Some(0);
            th.bounds = Rect { x: 120.0, y: 304.0, w: 38.0, h: 24.0 };
            th.fill = Some(Color::rgba(1.0, 1.0, 1.0, 1.0));
            let scene = Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes: vec![sl, th], unsupported_symbols: vec![], notes: vec![] };

            let mut it = Interaction::default();
            assert_eq!(it.drag(&scene, DragPhase::Begin, 139.0, 316.0, 0.0), Effect::None);
            let e = it.drag(&scene, DragPhase::Move, 239.0, 316.0, 32.0);
            let expected = if rtl { "start:0" } else { "start:100" };
            assert_eq!(e, Effect::TextInput { field: 5, version: 0, text: expected.into() });
            for _ in 0..5 {
                it.tick(&scene, 1.0 / 60.0);
            }
            let mut sc = scene.clone();
            it.apply_pressed(&mut sc);
            let dg = sc.nodes[1].glass.expect("slider thumb inflates into clear glass droplet");
            assert_eq!(dg.variant, crate::glass::GlassVariant::Clear);
            assert!(dg.shimmer.is_some() && sc.nodes[1].bounds.h > 26.0);
            assert_eq!(it.drag(&scene, DragPhase::End, 239.0, 316.0, 64.0), Effect::TextInput { field: 5, version: 0, text: expected.replace("start:", "end:") });
        }
    }

    #[test]
    fn interactive_glass_press_bounces_shimmers_no_dim_and_settles_while_held() {
        use crate::scene::{Node, Rect};
        let mut gbtn = Node::new("gbtn", "button");
        gbtn.role = Role::Button;
        gbtn.action = Some(1);
        gbtn.bounds = Rect { x: 50.0, y: 100.0, w: 120.0, h: 44.0 };
        gbtn.glass = Some(crate::glass::GlassSpec { interactive: true, ..crate::glass::GlassSpec::new(crate::glass::GlassVariant::Regular) });

        let mut pbtn = Node::new("pbtn", "button");
        pbtn.role = Role::Button;
        pbtn.action = Some(2);
        pbtn.bounds = Rect { x: 50.0, y: 200.0, w: 120.0, h: 44.0 };
        let scene = Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes: vec![gbtn, pbtn], unsupported_symbols: vec![], notes: vec![] };

        // Regular non-glass button still receives 0.65 opacity dim on Down.
        let mut it_plain = Interaction::default();
        it_plain.pointer(&scene, PointerEvent::new(PointerKind::Down, 100.0, 220.0));
        let mut sc_plain = scene.clone();
        it_plain.apply_pressed(&mut sc_plain);
        assert!((sc_plain.nodes[1].opacity - 0.65).abs() < 1e-4);

        // Interactive glass button keeps opacity == 1.0, scales up, carries touch shimmer, and settles while held.
        let mut it = Interaction::default();
        it.pointer(&scene, PointerEvent::new(PointerKind::Down, 80.0, 122.0));
        assert!(it.has_active_motion());
        for _ in 0..4 {
            it.tick(&scene, 1.0 / 60.0);
        }
        let mut sc = scene.clone();
        it.apply_pressed(&mut sc);
        assert!((sc.nodes[0].opacity - 1.0).abs() < 1e-4, "interactive glass must not dim to 0.65");
        assert!(sc.nodes[0].bounds.w > 121.0, "interactive glass bounces larger: {:?}", sc.nodes[0].bounds);
        assert!(sc.nodes[0].glass.unwrap().shimmer.is_some(), "touch-point shimmer active");

        for _ in 0..120 {
            it.tick(&scene, 1.0 / 60.0);
        }
        assert!(!it.has_active_motion(), "stationary held glass press must converge so --settle stops");

        assert_eq!(it.pointer(&scene, PointerEvent::new(PointerKind::Up, 80.0, 122.0)), Effect::Action { id: 1, version: 0 });
        assert!(it.has_active_motion(), "release triggers spring rebound + expanding shimmer");
        for _ in 0..120 {
            it.tick(&scene, 1.0 / 60.0);
        }
        assert!(!it.has_active_motion());
    }

    #[test]
    fn toggle_down_up_turn_on_and_off_never_teleports_knob() {
        use crate::scene::{Node, NodeAnim, Rect, Shadow};
        use crate::Animator;
        let switch_anim = crate::layout::common::spring_spec(0.32, 0.22);
        let make = |on: bool| {
            let mut sw = Node::new("t#switch", "switch");
            sw.role = Role::Toggle;
            sw.action = Some(11);
            sw.value = Some(if on { "on" } else { "off" }.into());
            sw.fill = Some(if on { Color::rgba(0.2, 0.8, 0.35, 1.0) } else { Color::rgba(0.47, 0.47, 0.5, 0.16) });
            sw.bounds = Rect { x: 100.0, y: 200.0, w: 63.0, h: 28.0 };
            sw.anim = Some(Box::new(NodeAnim { animation: Some(switch_anim.clone()), ..Default::default() }));
            let mut knob = Node::new("t#knob", "knob");
            knob.parent = Some(0);
            knob.bounds = Rect { x: 100.0 + if on { 24.0 } else { 2.0 }, y: 202.0, w: 37.0, h: 24.0 };
            knob.fill = Some(Color::rgba(1.0, 1.0, 1.0, 1.0));
            knob.shadow = Some(Shadow { color: Color::rgba(0.0, 0.0, 0.0, 0.18), radius: 1.0, dx: 0.0, dy: 1.0 });
            knob.anim = Some(Box::new(NodeAnim { animation: Some(switch_anim.clone()), ..Default::default() }));
            Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes: vec![sw, knob], unsupported_symbols: vec![], notes: vec![] }
        };

        let mut it = Interaction::default();
        let mut anim = Animator::new();
        let off_sc = make(false);
        let on_sc = make(true);
        anim.update(&off_sc);

        // 1. Browser-style Down -> 83ms hold -> Up turning OFF -> ON.
        assert_eq!(it.pointer(&off_sc, PointerEvent::new(PointerKind::Down, 120.0, 214.0)), Effect::None);
        for _ in 0..5 {
            it.tick(&off_sc, 1.0 / 60.0);
        }
        assert_eq!(it.pointer(&off_sc, PointerEvent::new(PointerKind::Up, 120.0, 214.0)), Effect::Action { id: 11, version: 0 });
        anim.update(&on_sc);

        let mut centers = Vec::new();
        let mut lifts = Vec::new();
        for f in 0..45 {
            let mut frame = anim.render_scene(&on_sc);
            it.apply_pressed(&mut frame);
            let k = &frame.nodes[1];
            let cx = k.bounds.x + k.bounds.w * 0.5;
            centers.push(cx);
            lifts.push(k.glass.map_or(0.0, |g| g.lens));
            if f > 8 {
                assert!(cx > 128.0, "frame {f}: OFF->ON knob teleported back toward OFF! cx={cx} centers={centers:?}");
            }
            if let Some(sh) = k.shadow {
                let lift = k.glass.map_or(0.0, |g| g.lens);
                assert!(sh.color.a <= 0.18 * (1.0 - lift) + 0.01, "frame {f}: muddy knob shadow inside droplet: {sh:?} lift={lift}");
            }
            anim.tick(1.0 / 60.0);
            it.tick(&frame, 1.0 / 60.0);
        }
        assert!(*lifts.first().unwrap() > 0.5, "Up frame preserves held droplet lift: {lifts:?}");

        // 2. Now Down -> 83ms hold -> Up turning ON -> OFF.
        assert_eq!(it.pointer(&on_sc, PointerEvent::new(PointerKind::Down, 140.0, 214.0)), Effect::None);
        for _ in 0..5 {
            it.tick(&on_sc, 1.0 / 60.0);
        }
        assert_eq!(it.pointer(&on_sc, PointerEvent::new(PointerKind::Up, 140.0, 214.0)), Effect::Action { id: 11, version: 0 });
        anim.update(&off_sc);
        for f in 0..45 {
            let mut frame = anim.render_scene(&off_sc);
            it.apply_pressed(&mut frame);
            let cx = frame.nodes[1].bounds.x + frame.nodes[1].bounds.w * 0.5;
            if f > 8 {
                assert!(cx < 134.0, "frame {f}: ON->OFF knob teleported back toward ON! cx={cx}");
            }
            anim.tick(1.0 / 60.0);
            it.tick(&frame, 1.0 / 60.0);
        }
    }

    #[test]
    fn tabbar_and_segmented_down_up_never_teleport_lens_back_to_old_item() {
        use crate::scene::{Node, NodeAnim, Rect};
        use crate::Animator;
        for (kind, thumb_kind, lens_kind, pfx) in [
            ("tabbar", "tabpill", "tablens", "tab-"),
            ("segmented", "segment-thumb", "segment-lens", "seg"),
        ] {
            let anim_spec = crate::layout::common::spring_spec(0.32, 0.22);
            let make = |sel: usize| {
                let mut bar = Node::new(format!("0#{kind}"), kind);
                bar.bounds = Rect { x: 20.0, y: 740.0, w: 200.0, h: 61.0 };
                let mut pill = Node::new(format!("0#{thumb_kind}"), thumb_kind);
                pill.parent = Some(0);
                pill.bounds = Rect { x: 24.0 + sel as f64 * 94.0, y: 744.0, w: 94.0, h: 54.0 };
                pill.fill = Some(Color::rgba(0.9, 0.9, 0.9, 1.0));
                pill.anim = Some(Box::new(NodeAnim { animation: Some(anim_spec.clone()), ..Default::default() }));
                let mut b0 = Node::new(format!("0#{pfx}0"), "button");
                b0.parent = Some(0);
                b0.role = Role::Button;
                b0.action = Some(1);
                b0.bounds = Rect { x: 24.0, y: 744.0, w: 94.0, h: 54.0 };
                let mut b1 = Node::new(format!("0#{pfx}1"), "button");
                b1.parent = Some(0);
                b1.role = Role::Button;
                b1.action = Some(2);
                b1.bounds = Rect { x: 118.0, y: 744.0, w: 94.0, h: 54.0 };
                Scene { size: (400.0, 800.0), appearance: onesim_protocol::Appearance::Light, ios: Default::default(), nodes: vec![bar, pill, b0, b1], unsupported_symbols: vec![], notes: vec![] }
            };

            let s0 = make(0);
            let s1 = make(1);
            let mut it = Interaction::default();
            let mut anim = Animator::new();
            anim.update(&s0);

            it.pointer(&s0, PointerEvent::new(PointerKind::Down, 165.0, 770.0));
            for _ in 0..5 {
                it.tick(&s0, 1.0 / 60.0);
            }
            assert_eq!(it.pointer(&s0, PointerEvent::new(PointerKind::Up, 165.0, 770.0)), Effect::Action { id: 2, version: 0 });
            anim.update(&s1);

            for f in 0..35 {
                let mut frame = anim.render_scene(&s1);
                it.apply_pressed(&mut frame);
                if let Some(lens) = frame.nodes.iter().find(|n| n.kind == lens_kind) {
                    let cx = lens.bounds.x + lens.bounds.w * 0.5;
                    if f > 8 {
                        assert!(cx > 120.0, "{kind} frame {f}: lens teleported back to old item! cx={cx}");
                    }
                }
                anim.tick(1.0 / 60.0);
                it.tick(&frame, 1.0 / 60.0);
            }
        }
    }
}
