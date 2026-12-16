//! Interactive Liquid Glass physics: press bounce, touch-point shimmer, live drag scrubbing
//! (switch, tab bar, slider, segmented picker), and release settle springs.

use crate::glass::{GlassSpec, GlassVariant};
use crate::layout::common::KNOB;
use crate::scene::{Color, Node, Rect, Role, Scene};
use crate::{DragPhase, Effect};
use onesim_protocol::{PointerEvent, PointerKind};
use std::collections::HashMap;

const VELOCITY_WINDOW_MS: f64 = 100.0;
const SWITCH_DRAG_COMMIT_PT: f64 = 12.0;
const SWITCH_FLICK_VEL: f64 = 180.0;

#[derive(Debug, Clone)]
struct GlassPressState {
    scale: f64,
    scale_v: f64,
    dx: f64,
    dx_v: f64,
    dy: f64,
    dy_v: f64,
    shimmer: f64,
    shimmer_v: f64,
    shimmer_xy: [f32; 2],
    down_xy: (f64, f64),
    drag_target: (f64, f64),
    scale_target: f64,
    held: bool,
    settled_held: bool,
    ripple: f64,
}

#[derive(Debug, Clone)]
struct SwitchHoldState {
    lift: f64,
    lift_v: f64,
    shimmer_xy: [f32; 2],
    held: bool,
    settled_held: bool,
}

#[derive(Debug, Clone)]
struct SwitchDragState {
    id: String,
    action: Option<u64>,
    on: bool,
    start_x: f64,
    last_x: f64,
    bounds: Rect,
    frac: f64,
    lift: f64,
    lift_v: f64,
    vel_x: f64,
    shimmer_xy: [f32; 2],
    samples: Vec<(f64, f64)>,
    base_fill: Option<Color>,
}

#[derive(Debug, Clone)]
struct SwitchReleaseState {
    frac: f64,
    frac_v: f64,
    target_frac: f64,
    lift: f64,
    lift_v: f64,
    source_on: bool,
    override_frac: bool,
}

#[derive(Debug, Clone)]
struct LensHoldState {
    lift: f64,
    lift_v: f64,
    shimmer_xy: [f32; 2],
    held: bool,
    settled_held: bool,
}

#[derive(Debug, Clone)]
struct BarTabItem {
    id: String,
    bounds: Rect,
    action: Option<u64>,
    disabled: bool,
    selected: bool,
}

#[derive(Debug, Clone)]
struct LensDragState {
    bar_id: String,
    cur_x: f64,
    min_x: f64,
    max_x: f64,
    pill_w: f64,
    pill_h: f64,
    pill_y: f64,
    finger_off_x: f64,
    vel_x: f64,
    lift: f64,
    lift_v: f64,
    shimmer_xy: [f32; 2],
    items: Vec<BarTabItem>,
}

#[derive(Debug, Clone)]
struct LensReleaseState {
    cur_x: f64,
    x_v: f64,
    target_x: Option<f64>,
    source_pill_x: f64,
    pill_w: f64,
    pill_h: f64,
    pill_y: f64,
    lift: f64,
    lift_v: f64,
    shimmer_xy: [f32; 2],
    is_tab: bool,
    override_pos: bool,
}

#[derive(Debug, Clone)]
struct SliderLensState {
    held: bool,
    lift: f64,
    lift_v: f64,
    vel_x: f64,
    vel_v: f64,
    last_x: f64,
    shimmer_xy: [f32; 2],
    settled_held: bool,
}

#[derive(Debug, Default)]
pub(crate) struct GlassInteraction {
    presses: HashMap<String, GlassPressState>,
    switch_holds: HashMap<String, SwitchHoldState>,
    switch_drag: Option<SwitchDragState>,
    switch_releases: HashMap<String, SwitchReleaseState>,
    tab_holds: HashMap<String, LensHoldState>,
    tab_drag: Option<LensDragState>,
    tab_releases: HashMap<String, LensReleaseState>,
    segment_holds: HashMap<String, LensHoldState>,
    segment_drag: Option<LensDragState>,
    segment_releases: HashMap<String, LensReleaseState>,
    slider_lenses: HashMap<String, SliderLensState>,
    pending_drag_commits: Vec<(String, Rect)>,
    pending_drag_commit_fills: Vec<(String, Color)>,
    last_committed_tab: Option<String>,
    pub(crate) visual_gen: u64,
}

impl GlassInteraction {
    pub(crate) fn take_drag_commit_rects(&mut self) -> Vec<(String, Rect)> {
        std::mem::take(&mut self.pending_drag_commits)
    }

    pub(crate) fn take_drag_commit_fills(&mut self) -> Vec<(String, Color)> {
        std::mem::take(&mut self.pending_drag_commit_fills)
    }

    /// Active hold/release droplet lift values keyed by control child node id
    /// (`knob`, `tabpill`, `segment-thumb`), used to seed incoming `Animator` tracks seamlessly.
    pub(crate) fn active_control_lifts(&self, scene: &Scene) -> Vec<(String, f32)> {
        let mut out = Vec::new();
        let collect = |out: &mut Vec<(String, f32)>, parent_id: &str, child_kind: &str, lift: f64| {
            let l = lift.clamp(0.0, 1.0) as f32;
            if l <= 0.01 {
                return;
            }
            if let Some(pi) = scene.nodes.iter().position(|n| n.id == parent_id) {
                if let Some(ch) = scene.nodes.iter().find(|n| n.parent == Some(pi) && n.kind == child_kind) {
                    out.push((ch.id.clone(), l));
                }
            }
        };
        for (id, rel) in &self.switch_releases {
            collect(&mut out, id, "knob", rel.lift);
        }
        for (id, hold) in &self.switch_holds {
            collect(&mut out, id, "knob", hold.lift);
        }
        for (id, rel) in &self.tab_releases {
            collect(&mut out, id, "tabpill", rel.lift);
        }
        for (id, hold) in &self.tab_holds {
            collect(&mut out, id, "tabpill", hold.lift);
        }
        for (id, rel) in &self.segment_releases {
            collect(&mut out, id, "segment-thumb", rel.lift);
        }
        for (id, hold) in &self.segment_holds {
            collect(&mut out, id, "segment-thumb", hold.lift);
        }
        out
    }
    pub(crate) fn has_active_motion(&self) -> bool {
        self.presses.values().any(|s| !s.held || !s.settled_held)
            || self.switch_holds.values().any(|s| !s.held || !s.settled_held)
            || !self.switch_releases.is_empty()
            || self.tab_holds.values().any(|s| !s.held || !s.settled_held)
            || !self.tab_releases.is_empty()
            || self.segment_holds.values().any(|s| !s.held || !s.settled_held)
            || !self.segment_releases.is_empty()
            || self.slider_lenses.values().any(|s| !s.held || !s.settled_held)
    }

    pub(crate) fn has_drag(&self) -> bool {
        self.switch_drag.is_some() || self.tab_drag.is_some() || self.segment_drag.is_some()
    }

    pub(crate) fn last_committed_tab(&self) -> Option<&str> {
        self.last_committed_tab.as_deref()
    }

    pub(crate) fn has_tab_bar_at(scene: &Scene, x: f64, y: f64) -> bool {
        find_control_bar(scene, x, y, "tabbar").is_some()
    }

    pub(crate) fn owns_pressed_node(&self, nodes: &[Node], root: usize) -> bool {
        has_interactive_glass_ancestor(nodes, root)
            || find_ancestor_kind(nodes, root, "tabbar").is_some()
            || find_ancestor_kind(nodes, root, "segmented").is_some()
    }

    pub(crate) fn note_pointer(&mut self, scene: &Scene, ev: &PointerEvent) {
        match ev.kind {
            PointerKind::Down => {
                self.last_committed_tab = None;
                let Some(hit) = scene.hit_test(ev.x, ev.y) else { return };
                let n = &scene.nodes[hit];
                if n.role == Role::Toggle && !n.disabled && matches!(n.value.as_deref(), Some("on" | "off")) {
                    let s = self.switch_holds.entry(n.id.clone()).or_insert_with(|| SwitchHoldState {
                        lift: 0.0,
                        lift_v: 0.0,
                        shimmer_xy: norm_xy(n.bounds, ev.x, ev.y),
                        held: true,
                        settled_held: false,
                    });
                    s.held = true;
                    s.settled_held = false;
                    s.shimmer_xy = norm_xy(n.bounds, ev.x, ev.y);
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                    return;
                }
                if n.role == Role::Slider && !n.disabled {
                    let s = self.slider_lenses.entry(n.id.clone()).or_insert_with(|| SliderLensState {
                        held: true,
                        lift: 0.0,
                        lift_v: 0.0,
                        vel_x: 0.0,
                        vel_v: 0.0,
                        last_x: ev.x,
                        shimmer_xy: norm_xy(n.bounds, ev.x, ev.y),
                        settled_held: false,
                    });
                    s.held = true;
                    s.settled_held = false;
                    s.last_x = ev.x;
                    s.shimmer_xy = norm_xy(n.bounds, ev.x, ev.y);
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                    return;
                }
                if let Some(bar_i) = find_ancestor_kind(&scene.nodes, hit, "tabbar") {
                    let bar = &scene.nodes[bar_i];
                    let s = self.tab_holds.entry(bar.id.clone()).or_insert_with(|| LensHoldState {
                        lift: 0.0,
                        lift_v: 0.0,
                        shimmer_xy: norm_xy(bar.bounds, ev.x, ev.y),
                        held: true,
                        settled_held: false,
                    });
                    s.held = true;
                    s.settled_held = false;
                    s.shimmer_xy = norm_xy(bar.bounds, ev.x, ev.y);
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                    return;
                }
                if let Some(seg_i) = find_ancestor_kind(&scene.nodes, hit, "segmented") {
                    let seg = &scene.nodes[seg_i];
                    let s = self.segment_holds.entry(seg.id.clone()).or_insert_with(|| LensHoldState {
                        lift: 0.0,
                        lift_v: 0.0,
                        shimmer_xy: norm_xy(seg.bounds, ev.x, ev.y),
                        held: true,
                        settled_held: false,
                    });
                    s.held = true;
                    s.settled_held = false;
                    s.shimmer_xy = norm_xy(seg.bounds, ev.x, ev.y);
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                    return;
                }
                if let Some(gi) = find_interactive_glass(scene, hit) {
                    self.start_press(&scene.nodes[gi], ev.x, ev.y);
                }
            }
            PointerKind::Up => self.release_pointer(scene, false),
            PointerKind::Cancel => self.release_pointer(scene, true),
            PointerKind::Click => {
                self.last_committed_tab = None;
                let Some(hit) = scene.hit_test(ev.x, ev.y) else { return };
                if let Some(gi) = find_interactive_glass(scene, hit) {
                    let gn = &scene.nodes[gi];
                    let st = self.presses.entry(gn.id.clone()).or_insert_with(|| GlassPressState {
                        scale: 1.0,
                        scale_v: 0.0,
                        dx: 0.0,
                        dx_v: 0.0,
                        dy: 0.0,
                        dy_v: 0.0,
                        shimmer: 0.0,
                        shimmer_v: 0.0,
                        shimmer_xy: norm_xy(gn.bounds, ev.x, ev.y),
                        down_xy: (ev.x, ev.y),
                        drag_target: (0.0, 0.0),
                        scale_target: 1.0,
                        held: false,
                        settled_held: false,
                        ripple: 0.05,
                    });
                    st.held = false;
                    st.settled_held = false;
                    st.scale_target = 1.0;
                    st.scale_v = st.scale_v.max(1.8);
                    st.shimmer = st.shimmer.max(0.85);
                    st.shimmer_xy = norm_xy(gn.bounds, ev.x, ev.y);
                    st.ripple = 0.05;
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                } else if scene.nodes[hit].role == Role::Slider && !scene.nodes[hit].disabled {
                    let n = &scene.nodes[hit];
                    let s = self.slider_lenses.entry(n.id.clone()).or_insert_with(|| SliderLensState {
                        held: false,
                        lift: 0.0,
                        lift_v: 5.5,
                        vel_x: 0.0,
                        vel_v: 0.0,
                        last_x: ev.x,
                        shimmer_xy: norm_xy(n.bounds, ev.x, ev.y),
                        settled_held: false,
                    });
                    s.held = false;
                    s.settled_held = false;
                    s.lift_v = s.lift_v.max(5.5);
                    s.shimmer_xy = norm_xy(n.bounds, ev.x, ev.y);
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn note_press_drag(&mut self, scene: &Scene, phase: DragPhase, x: f64, y: f64) {
        match phase {
            DragPhase::Begin => {
                if let Some(hit) = scene.hit_test(x, y) {
                    if let Some(gi) = find_interactive_glass(scene, hit) {
                        if !self.presses.get(&scene.nodes[gi].id).is_some_and(|p| p.held) {
                            self.start_press(&scene.nodes[gi], x, y);
                        }
                    }
                }
            }
            DragPhase::Move => {
                let mut changed = false;
                for (id, st) in &mut self.presses {
                    if st.held {
                        st.drag_target = (((x - st.down_xy.0) * 0.14).clamp(-4.0, 4.0), ((y - st.down_xy.1) * 0.14).clamp(-4.0, 4.0));
                        if let Some(b) = scene.nodes.iter().find(|n| &n.id == id).map(|n| n.bounds) {
                            st.shimmer_xy = norm_xy(b, x, y);
                        }
                        st.settled_held = false;
                        changed = true;
                    }
                }
                if changed {
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                }
            }
            DragPhase::End => self.release_pointer(scene, false),
        }
    }

    pub(crate) fn cancel_held_presses(&mut self) {
        let mut changed = false;
        for st in self.presses.values_mut() {
            if st.held {
                st.held = false;
                st.settled_held = false;
                st.scale_target = 1.0;
                st.drag_target = (0.0, 0.0);
                changed = true;
            }
        }
        if changed {
            self.visual_gen = self.visual_gen.wrapping_add(1);
        }
    }

    pub(crate) fn note_slider_drag(&mut self, scene: &Scene, phase: DragPhase, id: &str, x: f64, y: f64) {
        let Some(b) = scene.nodes.iter().find(|n| n.id == id).map(|n| n.bounds) else { return };
        match phase {
            DragPhase::Begin => {
                let s = self.slider_lenses.entry(id.to_owned()).or_insert_with(|| SliderLensState {
                    held: true,
                    lift: 0.0,
                    lift_v: 0.0,
                    vel_x: 0.0,
                    vel_v: 0.0,
                    last_x: x,
                    shimmer_xy: norm_xy(b, x, y),
                    settled_held: false,
                });
                s.held = true;
                s.settled_held = false;
                s.last_x = x;
                s.shimmer_xy = norm_xy(b, x, y);
                self.visual_gen = self.visual_gen.wrapping_add(1);
            }
            DragPhase::Move => {
                if let Some(s) = self.slider_lenses.get_mut(id) {
                    let dx = x - s.last_x;
                    s.last_x = x;
                    s.vel_x = (s.vel_x * 0.5 + dx * 0.5).clamp(-20.0, 20.0);
                    s.shimmer_xy = norm_xy(b, x, y);
                    s.settled_held = false;
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                }
            }
            DragPhase::End => {
                if let Some(s) = self.slider_lenses.get_mut(id) {
                    s.held = false;
                    s.settled_held = false;
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                }
            }
        }
    }

    pub(crate) fn switch_gesture(&mut self, scene: &Scene, phase: DragPhase, (x, y): (f64, f64), t_ms: f64, version: u64) -> Option<Effect> {
        match phase {
            DragPhase::Begin => {
                let n = scene.hit_test(x, y).map(|i| &scene.nodes[i]).filter(|n| {
                    n.role == Role::Toggle && !n.disabled && n.action.is_some() && matches!(n.value.as_deref(), Some("on" | "off"))
                })?;
                let on = n.value.as_deref() == Some("on");
                let hold = self.switch_holds.remove(&n.id);
                self.switch_releases.remove(&n.id);
                self.switch_drag = Some(SwitchDragState {
                    id: n.id.clone(),
                    action: n.action,
                    on,
                    start_x: x,
                    last_x: x,
                    bounds: n.bounds,
                    frac: if on { 1.0 } else { 0.0 },
                    lift: hold.as_ref().map_or(0.35, |h| h.lift),
                    lift_v: hold.as_ref().map_or(0.0, |h| h.lift_v),
                    vel_x: 0.0,
                    shimmer_xy: norm_xy(n.bounds, x, y),
                    samples: vec![(t_ms, x)],
                    base_fill: n.fill,
                });
                self.visual_gen = self.visual_gen.wrapping_add(1);
                None
            }
            DragPhase::Move => {
                let sd = self.switch_drag.as_mut()?;
                let travel = (sd.bounds.w - KNOB.0 - 4.0).max(18.0);
                let delta = (x - sd.start_x) / travel;
                let base = if sd.on { 1.0 + delta } else { delta };
                sd.frac = soft_clamp(base, 0.0, 1.0, 0.08);
                sd.vel_x = (sd.vel_x * 0.5 + (x - sd.last_x) * 0.5).clamp(-20.0, 20.0);
                sd.last_x = x;
                sd.shimmer_xy = norm_xy(sd.bounds, x, y);
                sd.samples.push((t_ms, x));
                sd.samples.retain(|s| t_ms - s.0 <= VELOCITY_WINDOW_MS);
                self.visual_gen = self.visual_gen.wrapping_add(1);
                Some(Effect::None)
            }
            DragPhase::End => {
                let sd = self.switch_drag.take()?;
                let vel = release_vel(&sd.samples, t_ms, sd.last_x);
                let dx = x - sd.start_x;
                let commit = if sd.on {
                    sd.frac < 0.5 || dx <= -SWITCH_DRAG_COMMIT_PT || vel < -SWITCH_FLICK_VEL
                } else {
                    sd.frac > 0.5 || dx >= SWITCH_DRAG_COMMIT_PT || vel > SWITCH_FLICK_VEL
                };
                if commit {
                    let clamped_frac = sd.frac.clamp(0.0, 1.0);
                    if let Some(sw_i) = scene.nodes.iter().position(|n| n.id == sd.id) {
                        let sw_b = scene.nodes[sw_i].bounds;
                        if let Some(knob) = scene.nodes.iter().find(|n| n.parent == Some(sw_i) && n.kind == "knob") {
                            let min_x = sw_b.x + 2.0;
                            let max_x = sw_b.x + sw_b.w - 2.0 - KNOB.0;
                            let rect = Rect {
                                x: min_x + clamped_frac * (max_x - min_x),
                                y: sw_b.y + (sw_b.h - KNOB.1) * 0.5,
                                w: KNOB.0,
                                h: KNOB.1,
                            };
                            self.pending_drag_commits.retain(|(id, _)| id != &knob.id);
                            self.pending_drag_commits.push((knob.id.clone(), rect));
                        }
                        let t_fill = smoothstep(((clamped_frac - 0.35) / 0.30).clamp(0.0, 1.0)) as f32;
                        let fill = switch_drag_track_fill(sd.base_fill, sd.on, t_fill);
                        self.pending_drag_commit_fills.retain(|(id, _)| id != &sd.id);
                        self.pending_drag_commit_fills.push((sd.id.clone(), fill));
                    }
                    self.switch_releases.insert(
                        sd.id,
                        SwitchReleaseState {
                            frac: clamped_frac,
                            frac_v: (vel / (sd.bounds.w - KNOB.0 - 4.0).max(18.0)).clamp(-12.0, 12.0),
                            target_frac: if sd.on { 0.0 } else { 1.0 },
                            lift: sd.lift,
                            lift_v: sd.lift_v,
                            source_on: sd.on,
                            override_frac: true,
                        },
                    );
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                    Some(sd.action.map_or(Effect::Redraw, |id| Effect::Action { id, version }))
                } else {
                    self.switch_releases.insert(
                        sd.id,
                        SwitchReleaseState {
                            frac: sd.frac,
                            frac_v: 0.0,
                            target_frac: if sd.on { 1.0 } else { 0.0 },
                            lift: sd.lift,
                            lift_v: sd.lift_v,
                            source_on: sd.on,
                            override_frac: true,
                        },
                    );
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                    Some(Effect::None)
                }
            }
        }
    }

    pub(crate) fn tab_drag(&mut self, scene: &Scene, phase: DragPhase, pos: (f64, f64), version: u64) -> Option<Effect> {
        self.bar_lens_drag(true, scene, phase, pos, version)
    }

    pub(crate) fn segment_drag(&mut self, scene: &Scene, phase: DragPhase, pos: (f64, f64), version: u64) -> Option<Effect> {
        self.bar_lens_drag(false, scene, phase, pos, version)
    }

    fn bar_lens_drag(&mut self, is_tab: bool, scene: &Scene, phase: DragPhase, (x, y): (f64, f64), version: u64) -> Option<Effect> {
        let (bar_kind, thumb_kind, item_prefix) = if is_tab {
            ("tabbar", "tabpill", "#tab-")
        } else {
            ("segmented", "segment-thumb", "#seg")
        };
        match phase {
            DragPhase::Begin => {
                let bar_idx = find_control_bar(scene, x, y, bar_kind)?;
                let bar = &scene.nodes[bar_idx];
                let thumb = scene.nodes.iter().find(|n| n.parent == Some(bar_idx) && n.kind == thumb_kind)?;
                let mut items: Vec<BarTabItem> = scene
                    .nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.parent == Some(bar_idx) && n.role == Role::Button && n.id.contains(item_prefix))
                    .map(|(_, n)| BarTabItem {
                        id: n.id.clone(),
                        bounds: n.bounds,
                        action: n.action,
                        disabled: n.disabled,
                        selected: (n.bounds.center().0 - thumb.bounds.center().0).abs() <= n.bounds.w * 0.45,
                    })
                    .collect();
                if items.is_empty() {
                    return None;
                }
                items.sort_by(|a, b| a.bounds.x.total_cmp(&b.bounds.x));
                let first_x = items.first().unwrap().bounds.center().0 - thumb.bounds.w * 0.5;
                let last_x = items.last().unwrap().bounds.center().0 - thumb.bounds.w * 0.5;
                let hold = if is_tab { self.tab_holds.remove(&bar.id) } else { self.segment_holds.remove(&bar.id) };
                if is_tab {
                    self.tab_releases.remove(&bar.id);
                } else {
                    self.segment_releases.remove(&bar.id);
                }
                let start_pos = thumb.bounds.x;
                let finger_off_x = if (x - thumb.bounds.center().0).abs() <= thumb.bounds.w * 0.6 {
                    x - start_pos
                } else {
                    thumb.bounds.w * 0.5
                };
                let state = LensDragState {
                    bar_id: bar.id.clone(),
                    cur_x: (x - finger_off_x).clamp(first_x.min(last_x) - 6.0, first_x.max(last_x) + 6.0),
                    min_x: first_x.min(last_x),
                    max_x: first_x.max(last_x),
                    pill_w: thumb.bounds.w,
                    pill_h: thumb.bounds.h,
                    pill_y: thumb.bounds.y,
                    finger_off_x,
                    vel_x: 0.0,
                    lift: hold.as_ref().map_or(0.35, |h| h.lift),
                    lift_v: hold.as_ref().map_or(0.0, |h| h.lift_v),
                    shimmer_xy: norm_xy(bar.bounds, x, y),
                    items,
                };
                if is_tab {
                    self.tab_drag = Some(state);
                } else {
                    self.segment_drag = Some(state);
                }
                self.visual_gen = self.visual_gen.wrapping_add(1);
                Some(Effect::None)
            }
            DragPhase::Move => {
                let st = if is_tab { self.tab_drag.as_mut() } else { self.segment_drag.as_mut() }?;
                let raw = x - st.finger_off_x;
                let next_x = soft_clamp(raw, st.min_x, st.max_x, 6.0);
                st.vel_x = (st.vel_x * 0.5 + (next_x - st.cur_x) * 0.5).clamp(-24.0, 24.0);
                st.cur_x = next_x;
                if let Some(bar) = scene.nodes.iter().find(|n| n.id == st.bar_id) {
                    st.shimmer_xy = norm_xy(bar.bounds, x, y);
                }
                self.visual_gen = self.visual_gen.wrapping_add(1);
                Some(Effect::None)
            }
            DragPhase::End => {
                let st = if is_tab { self.tab_drag.take() } else { self.segment_drag.take() }?;
                let live_thumb = scene
                    .nodes
                    .iter()
                    .position(|n| n.id == st.bar_id)
                    .and_then(|bar_i| scene.nodes.iter().find(|n| n.parent == Some(bar_i) && n.kind == thumb_kind));
                let source_pill_x = live_thumb.map_or(st.cur_x, |t| t.bounds.x);
                let center_x = st.cur_x + st.pill_w * 0.5;
                let picked = st
                    .items
                    .iter()
                    .min_by(|a, b| (a.bounds.center().0 - center_x).abs().total_cmp(&(b.bounds.center().0 - center_x).abs()));
                if let Some(item) = picked.filter(|i| !i.disabled && !i.selected && i.action.is_some()) {
                    if is_tab {
                        self.last_committed_tab = Some(item.id.clone());
                    }
                    if let Some(th) = live_thumb {
                        let rect = Rect { x: st.cur_x, y: st.pill_y, w: st.pill_w, h: st.pill_h };
                        self.pending_drag_commits.retain(|(id, _)| id != &th.id);
                        self.pending_drag_commits.push((th.id.clone(), rect));
                    }
                    let target_x = item.bounds.center().0 - st.pill_w * 0.5;
                    let rel = LensReleaseState {
                        cur_x: st.cur_x,
                        x_v: 0.0,
                        target_x: Some(target_x),
                        source_pill_x,
                        pill_w: st.pill_w,
                        pill_h: st.pill_h,
                        pill_y: st.pill_y,
                        lift: st.lift,
                        lift_v: st.lift_v,
                        shimmer_xy: st.shimmer_xy,
                        is_tab,
                        override_pos: true,
                    };
                    if is_tab {
                        self.tab_releases.insert(st.bar_id, rel);
                    } else {
                        self.segment_releases.insert(st.bar_id, rel);
                    }
                    self.visual_gen = self.visual_gen.wrapping_add(1);
                    return item.action.map(|id| Effect::Action { id, version });
                }
                let selected_x = st
                    .items
                    .iter()
                    .find(|i| i.selected)
                    .map(|i| i.bounds.center().0 - st.pill_w * 0.5);
                let rel = LensReleaseState {
                    cur_x: st.cur_x,
                    x_v: 0.0,
                    target_x: selected_x,
                    source_pill_x,
                    pill_w: st.pill_w,
                    pill_h: st.pill_h,
                    pill_y: st.pill_y,
                    lift: st.lift,
                    lift_v: st.lift_v,
                    shimmer_xy: st.shimmer_xy,
                    is_tab,
                    override_pos: true,
                };
                if is_tab {
                    self.tab_releases.insert(st.bar_id, rel);
                } else {
                    self.segment_releases.insert(st.bar_id, rel);
                }
                self.visual_gen = self.visual_gen.wrapping_add(1);
                Some(Effect::None)
            }
        }
    }

    pub(crate) fn forget_gone(&mut self, scene: &Scene) {
        if self.presses.is_empty()
            && self.switch_holds.is_empty()
            && self.switch_drag.is_none()
            && self.switch_releases.is_empty()
            && self.tab_holds.is_empty()
            && self.tab_drag.is_none()
            && self.tab_releases.is_empty()
            && self.segment_holds.is_empty()
            && self.segment_drag.is_none()
            && self.segment_releases.is_empty()
            && self.slider_lenses.is_empty()
        {
            return;
        }
        let has = |id: &str| scene.nodes.iter().any(|n| n.id == id);
        self.presses.retain(|id, _| has(id));
        self.switch_holds.retain(|id, _| has(id));
        self.switch_releases.retain(|id, _| has(id));
        if self.switch_drag.as_ref().is_some_and(|sd| !has(&sd.id)) {
            self.switch_drag = None;
        }
        self.tab_holds.retain(|id, _| has(id));
        self.tab_releases.retain(|id, _| has(id));
        if self.tab_drag.as_ref().is_some_and(|d| !has(&d.bar_id)) {
            self.tab_drag = None;
        }
        self.segment_holds.retain(|id, _| has(id));
        self.segment_releases.retain(|id, _| has(id));
        if self.segment_drag.as_ref().is_some_and(|d| !has(&d.bar_id)) {
            self.segment_drag = None;
        }
        self.slider_lenses.retain(|id, _| has(id));
    }

    pub(crate) fn cancel_all(&mut self, scene: &Scene) {
        let had = self.has_active_motion() || self.has_drag();
        self.switch_drag = None;
        self.tab_drag = None;
        self.segment_drag = None;
        self.pending_drag_commits.clear();
        self.pending_drag_commit_fills.clear();
        self.release_pointer(scene, true);
        if had {
            self.visual_gen = self.visual_gen.wrapping_add(1);
        }
    }

    pub(crate) fn tick(&mut self, dt: f64) {
        let dt = dt.clamp(0.0, 0.25);
        if dt <= 0.0 {
            return;
        }
        let mut stepped = false;

        self.presses.retain(|_, st| {
            let s_tgt = if st.held { st.scale_target } else { 1.0 };
            let (dx_t, dy_t) = if st.held { st.drag_target } else { (0.0, 0.0) };
            let sh_t = if st.held { 0.85 } else { 0.0 };
            let was_active = !st.held || !st.settled_held;
            if was_active {
                let (ns, nsv, cs) = spring_step_scaled((st.scale, st.scale_v), s_tgt, 24.0, 0.62, (1e-3, 1e-2), dt);
                let (nx, nxv, cx) = spring_step_scaled((st.dx, st.dx_v), dx_t, 22.0, 0.72, (2e-2, 0.2), dt);
                let (ny, nyv, cy) = spring_step_scaled((st.dy, st.dy_v), dy_t, 22.0, 0.72, (2e-2, 0.2), dt);
                let (nh, nhv, ch) = spring_step_scaled((st.shimmer, st.shimmer_v), sh_t, 16.0, 0.85, (5e-3, 2e-2), dt);
                st.scale = ns;
                st.scale_v = nsv;
                st.dx = nx;
                st.dx_v = nxv;
                st.dy = ny;
                st.dy_v = nyv;
                st.shimmer = nh;
                st.shimmer_v = nhv;
                if !st.held && st.ripple > 0.0 {
                    st.ripple = (st.ripple + dt * 4.0).min(1.0);
                }
                stepped = true;
                let conv = cs && cx && cy && ch;
                if st.held {
                    if conv {
                        st.settled_held = true;
                    }
                    true
                } else {
                    !(conv && st.shimmer < 0.01)
                }
            } else {
                true
            }
        });

        self.switch_holds.step_all(dt, &mut stepped);
        self.tab_holds.step_all(dt, &mut stepped);
        self.segment_holds.step_all(dt, &mut stepped);

        if let Some(sd) = &mut self.switch_drag {
            let (nl, nlv, _) = spring_step_scaled((sd.lift, sd.lift_v), 1.0, 26.0, 0.76, (5e-3, 2e-2), dt);
            sd.lift = nl;
            sd.lift_v = nlv;
            sd.vel_x *= (-dt * 12.0).exp();
            stepped = true;
        }
        self.switch_releases.retain(|_, rel| {
            let cf = if rel.override_frac {
                let (nf, nfv, conv) = spring_step_scaled((rel.frac, rel.frac_v), rel.target_frac, 24.0, 0.78, (2e-3, 2e-2), dt);
                rel.frac = nf;
                rel.frac_v = nfv;
                conv
            } else {
                true
            };
            let (nl, nlv, cl) = spring_step_scaled((rel.lift, rel.lift_v), 0.0, 28.0, 1.0, (5e-3, 2e-2), dt);
            rel.lift = nl.max(0.0);
            rel.lift_v = nlv;
            stepped = true;
            !(cf && cl && rel.lift < 0.01)
        });

        step_lens_drag(&mut self.tab_drag, dt, &mut stepped);
        step_lens_drag(&mut self.segment_drag, dt, &mut stepped);
        step_lens_releases(&mut self.tab_releases, dt, &mut stepped);
        step_lens_releases(&mut self.segment_releases, dt, &mut stepped);

        self.slider_lenses.retain(|_, s| {
            let tgt = if s.held { 1.0 } else { 0.0 };
            let was_active = !s.held || !s.settled_held;
            if was_active {
                let (nl, nlv, cl) = spring_step_scaled((s.lift, s.lift_v), tgt, 26.0, 0.76, (5e-3, 2e-2), dt);
                let (nv, nvv, cv) = spring_step_scaled((s.vel_x, s.vel_v), 0.0, 18.0, 0.90, (5e-2, 0.2), dt);
                s.lift = nl;
                s.lift_v = nlv;
                s.vel_x = nv;
                s.vel_v = nvv;
                stepped = true;
                if s.held {
                    if cl && cv {
                        s.settled_held = true;
                    }
                    true
                } else {
                    !(cl && s.lift < 0.01)
                }
            } else {
                true
            }
        });

        if stepped {
            self.visual_gen = self.visual_gen.wrapping_add(1);
        }
    }

    pub(crate) fn apply(&self, scene: &mut Scene) {
        // 1. Interactive glass presses & touch-point shimmer.
        for (id, st) in &self.presses {
            let Some(root) = scene.nodes.iter().position(|n| n.id == *id) else { continue };
            let active_geom = (st.scale - 1.0).abs() > 1e-4 || st.dx.abs() > 0.01 || st.dy.abs() > 0.01;
            if active_geom {
                transform_subtree(&mut scene.nodes, root, st.dx, st.dy, st.scale);
            }
            let rb = scene.nodes[root].bounds;
            if let Some(g) = scene.nodes[root].glass.as_mut() {
                let boost = ((st.scale - 1.0) / 0.08).clamp(0.0, 1.0) as f32;
                g.lens = g.lens.max(boost * 0.35);
                if st.shimmer > 0.01 {
                    let sx = rb.x + rb.w * f64::from(st.shimmer_xy[0]);
                    let sy = rb.y + rb.h * f64::from(st.shimmer_xy[1]);
                    let rad = rb.w.max(rb.h).max(24.0) * (0.65 + 0.60 * st.ripple);
                    g.shimmer = Some([sx as f32, sy as f32, st.shimmer.clamp(0.0, 1.0) as f32, rad as f32]);
                }
            }
        }

        // 2. Toggle switches: live press hold, scrub drag, and release settle.
        for (id, hold) in &self.switch_holds {
            if let Some(sw_i) = scene.nodes.iter().position(|n| n.id == *id) {
                apply_switch_droplet(&mut scene.nodes, sw_i, hold.lift as f32, 0.0, Some(hold.shimmer_xy), None, None);
            }
        }
        if let Some(sd) = &self.switch_drag {
            if let Some(sw_i) = scene.nodes.iter().position(|n| n.id == sd.id) {
                let t_fill = smoothstep(((sd.frac - 0.35) / 0.30).clamp(0.0, 1.0)) as f32;
                let stretch = (sd.vel_x.abs() * 0.008).clamp(0.0, 0.10);
                apply_switch_droplet(
                    &mut scene.nodes,
                    sw_i,
                    sd.lift as f32,
                    stretch,
                    Some(sd.shimmer_xy),
                    Some(sd.frac),
                    Some((sd.on, t_fill)),
                );
            }
        }
        for (id, rel) in &self.switch_releases {
            if let Some(sw_i) = scene.nodes.iter().position(|n| n.id == *id) {
                let live_on = scene.nodes[sw_i].value.as_deref() == Some("on");
                let flipped = live_on != rel.source_on;
                let lift = rel.lift.clamp(0.0, 1.0) as f32;
                let already_glass = scene
                    .nodes
                    .iter()
                    .any(|n| n.parent == Some(sw_i) && n.kind == "knob" && n.glass.is_some());
                if flipped {
                    // State has already flipped; Animator owns knob position & track color.
                    // Never override knob frac — only bridge droplet lift cleanly on early frames.
                    if already_glass {
                        bridge_switch_droplet_lift(&mut scene.nodes, sw_i, lift);
                    } else {
                        apply_switch_droplet(&mut scene.nodes, sw_i, lift, 0.0, None, None, None);
                    }
                } else if already_glass {
                    bridge_switch_droplet_lift(&mut scene.nodes, sw_i, lift);
                } else if rel.override_frac {
                    let stretch = (rel.frac_v.abs() * 0.015).clamp(0.0, 0.08);
                    let t_fill = smoothstep(((rel.frac - 0.35) / 0.30).clamp(0.0, 1.0)) as f32;
                    apply_switch_droplet(
                        &mut scene.nodes,
                        sw_i,
                        lift,
                        stretch,
                        None,
                        Some(rel.frac),
                        Some((rel.source_on, t_fill)),
                    );
                } else {
                    apply_switch_droplet(&mut scene.nodes, sw_i, lift, 0.0, None, None, None);
                }
            }
        }

        // 3. Sliders: inflated crystal-clear droplet thumb.
        for (id, s) in &self.slider_lenses {
            if s.lift <= 0.01 {
                continue;
            }
            let Some(sl_i) = scene.nodes.iter().position(|n| n.id == *id) else { continue };
            let Some(th) = scene.nodes.iter_mut().find(|n| n.parent == Some(sl_i) && n.kind == "slider-thumb") else {
                continue;
            };
            let lift = s.lift.clamp(0.0, 1.0) as f32;
            let stretch = (s.vel_x.abs() * 0.008).clamp(0.0, 0.10);
            let sl_b = th.bounds;
            th.bounds = inflate_rect(sl_b, 12.0 * f64::from(lift), 8.0 * f64::from(lift), 1.0 + stretch, 1.0 - stretch * 0.45);
            if let Some(f) = th.fill.as_mut() {
                f.a *= 1.0 - 0.90 * lift;
            }
            let sb = th.bounds;
            th.glass = Some(GlassSpec {
                variant: GlassVariant::Clear,
                lens: lift,
                blur: Some(0.25),
                shimmer: Some([
                    (sb.x + sb.w * f64::from(s.shimmer_xy[0])) as f32,
                    (sb.y + sb.h * f64::from(s.shimmer_xy[1])) as f32,
                    lift * 0.85,
                    sb.w.max(28.0) as f32,
                ]),
                ..GlassSpec::new(GlassVariant::Clear)
            });
            if let Some(sh) = th.shadow.as_mut() {
                sh.color.a *= (1.0 - lift).clamp(0.0, 1.0);
            }
        }

        // 4. TabBar and Segmented Picker holds, scrubs, and releases.
        let mut inserts: Vec<(usize, usize, Node)> = Vec::new();
        apply_bar_lenses(
            scene,
            true,
            &self.tab_holds,
            self.tab_drag.as_ref(),
            &self.tab_releases,
            &mut inserts,
        );
        apply_bar_lenses(
            scene,
            false,
            &self.segment_holds,
            self.segment_drag.as_ref(),
            &self.segment_releases,
            &mut inserts,
        );
        if !inserts.is_empty() {
            splice_nodes(scene, inserts);
        }
    }

    fn start_press(&mut self, node: &Node, x: f64, y: f64) {
        let scale_target = press_target_scale(node.bounds);
        let xy = norm_xy(node.bounds, x, y);
        let st = self.presses.entry(node.id.clone()).or_insert_with(|| GlassPressState {
            scale: 1.0,
            scale_v: 0.0,
            dx: 0.0,
            dx_v: 0.0,
            dy: 0.0,
            dy_v: 0.0,
            shimmer: 0.0,
            shimmer_v: 0.0,
            shimmer_xy: xy,
            down_xy: (x, y),
            drag_target: (0.0, 0.0),
            scale_target,
            held: true,
            settled_held: false,
            ripple: 0.0,
        });
        st.held = true;
        st.settled_held = false;
        st.down_xy = (x, y);
        st.drag_target = (0.0, 0.0);
        st.scale_target = scale_target;
        st.shimmer_xy = xy;
        st.ripple = 0.0;
        self.visual_gen = self.visual_gen.wrapping_add(1);
    }

    fn release_pointer(&mut self, scene: &Scene, cancel: bool) {
        let mut changed = false;
        for st in self.presses.values_mut() {
            if st.held {
                st.held = false;
                st.settled_held = false;
                st.scale_target = 1.0;
                st.drag_target = (0.0, 0.0);
                if cancel {
                    st.ripple = 0.0;
                } else {
                    st.ripple = 0.01;
                    st.shimmer = st.shimmer.max(0.70);
                }
                changed = true;
            }
        }
        for (id, hold) in self.switch_holds.drain() {
            if !cancel && hold.lift > 0.02 {
                if let Some(n) = scene.nodes.iter().find(|n| n.id == id) {
                    let on = n.value.as_deref() == Some("on");
                    let target_frac = if on { 1.0 } else { 0.0 };
                    self.switch_releases.insert(
                        id,
                        SwitchReleaseState {
                            frac: target_frac,
                            frac_v: 0.0,
                            target_frac,
                            lift: hold.lift,
                            lift_v: hold.lift_v,
                            source_on: on,
                            override_frac: false,
                        },
                    );
                }
            }
            changed = true;
        }
        drain_bar_holds(true, &mut self.tab_holds, &mut self.tab_releases, scene, cancel, &mut changed);
        drain_bar_holds(false, &mut self.segment_holds, &mut self.segment_releases, scene, cancel, &mut changed);
        for s in self.slider_lenses.values_mut() {
            if s.held {
                s.held = false;
                s.settled_held = false;
                changed = true;
            }
        }
        if changed {
            self.visual_gen = self.visual_gen.wrapping_add(1);
        }
    }
}

fn drain_bar_holds(
    is_tab: bool,
    holds: &mut HashMap<String, LensHoldState>,
    releases: &mut HashMap<String, LensReleaseState>,
    scene: &Scene,
    cancel: bool,
    changed: &mut bool,
) {
    let thumb_kind = if is_tab { "tabpill" } else { "segment-thumb" };
    for (bar_id, hold) in holds.drain() {
        *changed = true;
        if cancel || hold.lift <= 0.02 {
            continue;
        }
        if let Some(bar_i) = scene.nodes.iter().position(|n| n.id == bar_id) {
            if let Some(th) = scene.nodes.iter().find(|n| n.parent == Some(bar_i) && n.kind == thumb_kind) {
                releases.insert(
                    bar_id,
                    LensReleaseState {
                        cur_x: th.bounds.x,
                        x_v: 0.0,
                        target_x: None,
                        source_pill_x: th.bounds.x,
                        pill_w: th.bounds.w,
                        pill_h: th.bounds.h,
                        pill_y: th.bounds.y,
                        lift: hold.lift,
                        lift_v: hold.lift_v,
                        shimmer_xy: hold.shimmer_xy,
                        is_tab,
                        override_pos: false,
                    },
                );
            }
        }
    }
}

fn step_holds(holds: &mut HashMap<String, LensHoldState>, dt: f64, stepped: &mut bool) {
    holds.retain(|_, h| {
        if h.held && h.settled_held {
            return true;
        }
        let tgt = if h.held { 1.0 } else { 0.0 };
        let (nl, nlv, conv) = spring_step_scaled((h.lift, h.lift_v), tgt, 26.0, 0.76, (5e-3, 2e-2), dt);
        h.lift = nl;
        h.lift_v = nlv;
        *stepped = true;
        if h.held {
            if conv {
                h.settled_held = true;
            }
            true
        } else {
            !(conv && h.lift < 0.01)
        }
    });
}

impl SwitchHoldState {
    fn step(&mut self, dt: f64) -> (bool, bool) {
        let tgt = if self.held { 1.0 } else { 0.0 };
        let (nl, nlv, conv) = spring_step_scaled((self.lift, self.lift_v), tgt, 26.0, 0.76, (5e-3, 2e-2), dt);
        self.lift = nl;
        self.lift_v = nlv;
        if self.held && conv {
            self.settled_held = true;
        }
        (conv, !self.held && conv && self.lift < 0.01)
    }
}

fn step_switch_holds_helper(holds: &mut HashMap<String, SwitchHoldState>, dt: f64, stepped: &mut bool) {
    holds.retain(|_, h| {
        if h.held && h.settled_held {
            return true;
        }
        *stepped = true;
        !h.step(dt).1
    });
}

// Overload shim via distinct helper calls in tick().
trait HoldStepMap {
    fn step_all(&mut self, dt: f64, stepped: &mut bool);
}
impl HoldStepMap for HashMap<String, SwitchHoldState> {
    fn step_all(&mut self, dt: f64, stepped: &mut bool) {
        step_switch_holds_helper(self, dt, stepped);
    }
}
impl HoldStepMap for HashMap<String, LensHoldState> {
    fn step_all(&mut self, dt: f64, stepped: &mut bool) {
        step_holds(self, dt, stepped);
    }
}

fn step_lens_drag(drag: &mut Option<LensDragState>, dt: f64, stepped: &mut bool) {
    if let Some(d) = drag {
        let (nl, nlv, _) = spring_step_scaled((d.lift, d.lift_v), 1.0, 26.0, 0.76, (5e-3, 2e-2), dt);
        d.lift = nl;
        d.lift_v = nlv;
        d.vel_x *= (-dt * 12.0).exp();
        *stepped = true;
    }
}

fn step_lens_releases(releases: &mut HashMap<String, LensReleaseState>, dt: f64, stepped: &mut bool) {
    releases.retain(|_, rel| {
        let cx = if let Some(tx) = rel.target_x.filter(|_| rel.override_pos) {
            let (nx, nxv, cf) = spring_step_scaled((rel.cur_x, rel.x_v), tx, 24.0, 0.78, (0.25, 2.0), dt);
            rel.cur_x = nx;
            rel.x_v = nxv;
            cf
        } else {
            true
        };
        let (nl, nlv, cl) = spring_step_scaled((rel.lift, rel.lift_v), 0.0, 28.0, 1.0, (5e-3, 2e-2), dt);
        rel.lift = nl.max(0.0);
        rel.lift_v = nlv;
        *stepped = true;
        !(cx && cl && rel.lift < 0.01)
    });
}

/// Bridge an already-inflated switch knob droplet from a lower `Animator` lift to `new_lift`
/// cleanly in place without double-inflating bounds or disturbing position.
fn bridge_switch_droplet_lift(nodes: &mut [Node], sw_i: usize, new_lift: f32) {
    let Some(knob) = nodes.iter_mut().find(|n| n.parent == Some(sw_i) && n.kind == "knob") else { return };
    let Some(old_l) = knob.glass.as_ref().map(|g| g.lens.clamp(0.0, 1.0)) else { return };
    if new_lift <= old_l + 0.005 || old_l >= 0.95 {
        return;
    }
    let cx = knob.bounds.x + knob.bounds.w * 0.5;
    let cy = knob.bounds.y + knob.bounds.h * 0.5;
    let sx = (knob.bounds.w / (KNOB.0 + 8.5 * f64::from(old_l))).clamp(0.85, 1.15);
    let sy = (knob.bounds.h / (KNOB.1 + 9.5 * f64::from(old_l))).clamp(0.85, 1.15);
    let w = (KNOB.0 + 8.5 * f64::from(new_lift)) * sx;
    let h = (KNOB.1 + 9.5 * f64::from(new_lift)) * sy;
    knob.bounds = Rect { x: cx - w * 0.5, y: cy - h * 0.5, w, h };
    if let Some(f) = knob.fill.as_mut() {
        let base_a = (f.a / (1.0 - 0.90 * old_l).max(0.05)).clamp(0.0, 1.0);
        f.a = base_a * (1.0 - 0.90 * new_lift);
    }
    if let Some(sh) = knob.shadow.as_mut() {
        let base_a = (sh.color.a / (1.0 - old_l).max(0.05)).clamp(0.0, 1.0);
        sh.color.a = base_a * (1.0 - new_lift).clamp(0.0, 1.0);
    }
    if let Some(g) = knob.glass.as_mut() {
        g.lens = new_lift;
    }
}

/// Compute the live blended track color for a switch mid-drag or at drag commit.
fn switch_drag_track_fill(base_fill: Option<Color>, was_on: bool, t_on: f32) -> Color {
    let dark = base_fill.is_some_and(|c| c.r < 0.2 && c.g < 0.2 && c.b < 0.2);
    let green = Color::rgba(52.0 / 255.0, 199.0 / 255.0, 89.0 / 255.0, 1.0);
    let off = Color::rgba(120.0 / 255.0, 120.0 / 255.0, 128.0 / 255.0, if dark { 0.36 } else { 0.16 });
    let on_c = if was_on { base_fill.unwrap_or(green) } else { green };
    let off_c = if !was_on { base_fill.unwrap_or(off) } else { off };
    lerp_col(off_c, on_c, t_on)
}

fn apply_switch_droplet(
    nodes: &mut [Node],
    sw_i: usize,
    lift: f32,
    stretch: f64,
    shimmer_xy: Option<[f32; 2]>,
    frac: Option<f64>,
    track_blend: Option<(bool, f32)>,
) {
    let sw_b = nodes[sw_i].bounds;
    if let Some((was_on, t_on)) = track_blend {
        nodes[sw_i].fill = Some(switch_drag_track_fill(nodes[sw_i].fill, was_on, t_on));
    }
    let Some(knob) = nodes.iter_mut().find(|n| n.parent == Some(sw_i) && n.kind == "knob") else { return };
    if let Some(f) = frac {
        let min_x = sw_b.x + 2.0;
        let max_x = sw_b.x + sw_b.w - 2.0 - KNOB.0;
        knob.bounds.x = min_x + f * (max_x - min_x);
        knob.bounds.y = sw_b.y + (sw_b.h - KNOB.1) * 0.5;
        knob.bounds.w = KNOB.0;
        knob.bounds.h = KNOB.1;
    }
    let lift = lift.clamp(0.0, 1.0);
    if lift <= 0.01 {
        return;
    }
    knob.bounds = inflate_rect(knob.bounds, 8.5 * f64::from(lift), 9.5 * f64::from(lift), 1.0 + stretch, 1.0 - stretch * 0.45);
    if let Some(f) = knob.fill.as_mut() {
        f.a *= 1.0 - 0.90 * lift;
    }
    let shimmer = shimmer_xy.map(|xy| {
        [
            (sw_b.x + sw_b.w * f64::from(xy[0])) as f32,
            (sw_b.y + sw_b.h * f64::from(xy[1])) as f32,
            lift * 0.85,
            32.0,
        ]
    });
    knob.glass = Some(GlassSpec {
        variant: GlassVariant::Clear,
        lens: lift,
        blur: Some(0.25),
        shimmer,
        ..GlassSpec::new(GlassVariant::Clear)
    });
    if let Some(sh) = knob.shadow.as_mut() {
        sh.color.a *= (1.0 - lift).clamp(0.0, 1.0);
    }
}

fn apply_bar_lenses(
    scene: &mut Scene,
    is_tab: bool,
    holds: &HashMap<String, LensHoldState>,
    drag: Option<&LensDragState>,
    releases: &HashMap<String, LensReleaseState>,
    inserts: &mut Vec<(usize, usize, Node)>,
) {
    let (thumb_kind, lens_kind, add_w, add_h, base_blur, dim_k) = if is_tab {
        ("tabpill", "tablens", 12.0, 8.0, 0.45_f32, 0.88_f32)
    } else {
        ("segment-thumb", "segment-lens", 8.0, 6.0, 0.40_f32, 0.85_f32)
    };

    // Priority per bar_id: active drag > release > hold.
    let mut active_bars: Vec<(String, Rect, f32, f64, [f32; 2])> = Vec::new();
    if let Some(d) = drag {
        let lift = d.lift.clamp(0.0, 1.0) as f32;
        if lift > 0.02 {
            let stretch = (d.vel_x.abs() * 0.010).clamp(0.0, 0.14);
            let rect = Rect { x: d.cur_x, y: d.pill_y, w: d.pill_w, h: d.pill_h };
            active_bars.push((d.bar_id.clone(), rect, lift, stretch, d.shimmer_xy));
        }
    }
    for (id, rel) in releases {
        if rel.is_tab != is_tab || drag.is_some_and(|d| d.bar_id == *id) {
            continue;
        }
        let lift = rel.lift.clamp(0.0, 1.0) as f32;
        if lift > 0.02 {
            let live_rect = scene
                .nodes
                .iter()
                .position(|n| n.id == *id)
                .and_then(|bar_i| scene.nodes.iter().find(|n| n.parent == Some(bar_i) && n.kind == thumb_kind))
                .map(|th| th.bounds);
            let same_selection = live_rect.is_some_and(|r| (r.x - rel.source_pill_x).abs() <= 2.0);
            if rel.override_pos && same_selection {
                let stretch = (rel.x_v.abs() * 0.025).clamp(0.0, 0.14);
                let rect = Rect { x: rel.cur_x, y: rel.pill_y, w: rel.pill_w, h: rel.pill_h };
                active_bars.push((id.clone(), rect, lift, stretch, rel.shimmer_xy));
            } else if let Some(rect) = live_rect {
                active_bars.push((id.clone(), rect, lift, 0.0, rel.shimmer_xy));
            }
        }
    }
    for (id, hold) in holds {
        if drag.is_some_and(|d| d.bar_id == *id) || releases.contains_key(id) {
            continue;
        }
        let lift = hold.lift.clamp(0.0, 1.0) as f32;
        if lift > 0.02 {
            if let Some(bar_i) = scene.nodes.iter().position(|n| n.id == *id) {
                if let Some(th) = scene.nodes.iter().find(|n| n.parent == Some(bar_i) && n.kind == thumb_kind) {
                    active_bars.push((id.clone(), th.bounds, lift, 0.0, hold.shimmer_xy));
                }
            }
        }
    }

    for (bar_id, rect, lift, stretch, shimmer_xy) in active_bars {
        let Some(bar_i) = scene.nodes.iter().position(|n| n.id == bar_id) else { continue };
        let bar_b = scene.nodes[bar_i].bounds;
        let lens_id = format!("{bar_id}#lens");
        let shimmer = Some([
            (bar_b.x + bar_b.w * f64::from(shimmer_xy[0])) as f32,
            (bar_b.y + bar_b.h * f64::from(shimmer_xy[1])) as f32,
            lift * 0.85,
            rect.w.max(36.0) as f32,
        ]);
        // If Animator already created this #lens node, boost/bridge its lens & shimmer in place.
        if let Some(existing) = scene.nodes.iter_mut().find(|n| n.id == lens_id) {
            if let Some(g) = existing.glass.as_mut() {
                if lift > g.lens + 0.005 {
                    let old_l = f64::from(g.lens.clamp(0.0, 1.0));
                    let sx = (existing.bounds.w / (rect.w + add_w * old_l).max(1.0)).clamp(0.8, 1.3);
                    let sy = (existing.bounds.h / (rect.h + add_h * old_l).max(1.0)).clamp(0.8, 1.3);
                    let cx = existing.bounds.x + existing.bounds.w * 0.5;
                    let cy = existing.bounds.y + existing.bounds.h * 0.5;
                    let w = (rect.w + add_w * f64::from(lift)) * sx;
                    let h = (rect.h + add_h * f64::from(lift)) * sy;
                    existing.bounds = Rect { x: cx - w * 0.5, y: cy - h * 0.5, w, h };
                    g.lens = lift;
                }
                if g.shimmer.is_none() {
                    g.shimmer = shimmer;
                }
            }
            continue;
        }
        let bar_op = scene.nodes[bar_i].opacity;
        if let Some(th) = scene.nodes.iter_mut().find(|n| n.parent == Some(bar_i) && n.kind == thumb_kind) {
            if let Some(f) = th.fill.as_mut() {
                f.a *= 1.0 - dim_k * lift;
            }
        }
        let end = subtree_end(&scene.nodes, bar_i);
        let mut lens = Node::new(lens_id, lens_kind);
        lens.bounds = inflate_rect(rect, add_w * f64::from(lift), add_h * f64::from(lift), 1.0 + stretch, 1.0 - stretch * 0.45);
        lens.radius = 1e6;
        lens.inspect = false;
        lens.opacity = bar_op;
        lens.glass = Some(GlassSpec {
            variant: GlassVariant::Clear,
            lens: lift,
            blur: Some(base_blur),
            shimmer,
            ..GlassSpec::new(GlassVariant::Clear)
        });
        inserts.push((end, bar_i, lens));
    }
}

fn splice_nodes(scene: &mut Scene, mut inserts: Vec<(usize, usize, Node)>) {
    inserts.sort_by_key(|x| x.0);
    let orig = std::mem::take(&mut scene.nodes);
    let mut remap = Vec::with_capacity(orig.len());
    let mut it = inserts.into_iter().peekable();
    for (i, node) in orig.into_iter().map(Some).chain(std::iter::once(None)).enumerate() {
        while let Some((_, parent, mut n)) = it.next_if(|&(at, _, _)| at == i) {
            n.parent = remap.get(parent).copied();
            scene.nodes.push(n);
        }
        let Some(mut node) = node else { break };
        node.parent = node.parent.map(|p| remap[p]);
        remap.push(scene.nodes.len());
        scene.nodes.push(node);
    }
}

fn find_control_bar(scene: &Scene, x: f64, y: f64, kind: &str) -> Option<usize> {
    if let Some(hit) = scene.hit_test(x, y) {
        if let Some(idx) = find_ancestor_kind(&scene.nodes, hit, kind) {
            return (!scene.nodes[idx].disabled).then_some(idx);
        }
    }
    let modal = scene.nodes.iter().rposition(|n| n.kind == "scrim");
    scene
        .nodes
        .iter()
        .enumerate()
        .rev()
        .find(|&(i, n)| {
            modal.is_none_or(|m| i > m) && n.kind == kind && !n.disabled && !n.hit_off && n.bounds.contains(x, y)
        })
        .map(|(i, _)| i)
}

fn find_ancestor_kind(nodes: &[Node], start: usize, kind: &str) -> Option<usize> {
    let mut cur = Some(start);
    while let Some(i) = cur {
        if nodes[i].kind == kind {
            return Some(i);
        }
        cur = nodes[i].parent;
    }
    None
}

fn find_interactive_glass(scene: &Scene, start: usize) -> Option<usize> {
    let mut cur = Some(start);
    while let Some(i) = cur {
        let n = &scene.nodes[i];
        if n.glass.as_ref().is_some_and(|g| g.interactive)
            && !matches!(n.kind, "switch" | "knob" | "slider-thumb" | "tabpill" | "segment-thumb")
        {
            return Some(i);
        }
        cur = n.parent;
    }
    None
}

fn has_interactive_glass_ancestor(nodes: &[Node], start: usize) -> bool {
    let mut cur = Some(start);
    while let Some(i) = cur {
        if nodes[i].glass.as_ref().is_some_and(|g| g.interactive) {
            return true;
        }
        cur = nodes[i].parent;
    }
    false
}

fn subtree_end(nodes: &[Node], root: usize) -> usize {
    let mut sub = vec![false; nodes.len()];
    sub[root] = true;
    let mut last = root;
    for i in (root + 1)..nodes.len() {
        if nodes[i].parent.is_some_and(|p| sub[p]) {
            sub[i] = true;
            last = i;
        }
    }
    last + 1
}

fn transform_subtree(nodes: &mut [Node], root: usize, dx: f64, dy: f64, s: f64) {
    let b = nodes[root].bounds;
    let (ax, ay) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
    let mut sub = vec![false; nodes.len()];
    sub[root] = true;
    for i in root..nodes.len() {
        if i != root && !nodes[i].parent.is_some_and(|p| sub[p]) {
            continue;
        }
        sub[i] = true;
        let n = &mut nodes[i];
        n.bounds.x = ax + (n.bounds.x - ax) * s + dx;
        n.bounds.y = ay + (n.bounds.y - ay) * s + dy;
        n.bounds.w *= s;
        n.bounds.h *= s;
        if n.radius < 1e4 {
            n.radius *= s;
        }
        if let Some((_, w)) = n.stroke.as_mut() {
            *w *= s;
        }
        if let Some(r) = n.clip_radius.as_mut().filter(|r| **r < 1e4) {
            *r *= s;
        }
        if let Some(t) = n.text.as_mut() {
            t.font.size *= s as f32;
            for sp in &mut t.spans {
                sp.pt *= s as f32;
            }
        }
        if let Some(sym) = n.symbol.as_mut() {
            sym.size.0 *= s;
            sym.size.1 *= s;
        }
        if let Some(im) = n.image.as_mut() {
            im.dest.x = ax + (im.dest.x - ax) * s + dx;
            im.dest.y = ay + (im.dest.y - ay) * s + dy;
            im.dest.w *= s;
            im.dest.h *= s;
        }
    }
}

fn spring_step_scaled((mut x, mut v): (f64, f64), target: f64, omega: f64, zeta: f64, (eps_x, eps_v): (f64, f64), dt: f64) -> (f64, f64, bool) {
    let h = 0.001;
    let steps = (dt / h).round().clamp(1.0, 2000.0) as usize;
    let step_dt = dt / steps as f64;
    for _ in 0..steps {
        let d = x - target;
        if d.abs() < eps_x && v.abs() < eps_v {
            return (target, 0.0, true);
        }
        v += (-omega * omega * d - 2.0 * zeta * omega * v) * step_dt;
        x += v * step_dt;
    }
    let conv = (x - target).abs() < eps_x && v.abs() < eps_v;
    if conv {
        (target, 0.0, true)
    } else {
        (x, v, false)
    }
}

fn release_vel(samples: &[(f64, f64)], t: f64, last: f64) -> f64 {
    if !samples.last().is_some_and(|s| t - s.0 <= VELOCITY_WINDOW_MS) {
        return 0.0;
    }
    let recent: Vec<(f64, f64)> = samples.iter().copied().filter(|s| t - s.0 <= VELOCITY_WINDOW_MS).collect();
    if recent.len() >= 2 {
        let (mut num, mut den) = (0.0, 0.0);
        for (i, w) in recent.windows(2).enumerate() {
            let dt = (w[1].0 - w[0].0) / 1000.0;
            if dt > 0.0005 {
                let wt = (i + 1) as f64;
                num += wt * ((w[1].1 - w[0].1) / dt);
                den += wt;
            }
        }
        if den > 0.0 {
            return num / den;
        }
    }
    match samples.first() {
        Some(a) if t > a.0 => (last - a.1) / ((t - a.0) / 1000.0),
        _ => 0.0,
    }
}

fn soft_clamp(v: f64, lo: f64, hi: f64, rubber: f64) -> f64 {
    if v < lo {
        lo - rubber * (1.0 - (-((lo - v) / rubber.max(1e-4))).exp())
    } else if v > hi {
        hi + rubber * (1.0 - (-((v - hi) / rubber.max(1e-4))).exp())
    } else {
        v
    }
}

fn inflate_rect(r: Rect, add_w: f64, add_h: f64, sx: f64, sy: f64) -> Rect {
    let cx = r.x + r.w * 0.5;
    let cy = r.y + r.h * 0.5;
    let w = ((r.w + add_w) * sx).max(0.0);
    let h = ((r.h + add_h) * sy).max(0.0);
    Rect { x: cx - w * 0.5, y: cy - h * 0.5, w, h }
}

fn press_target_scale(b: Rect) -> f64 {
    1.0 + (0.08 - (b.w.max(b.h) / 500.0).clamp(0.0, 0.045))
}

fn norm_xy(b: Rect, x: f64, y: f64) -> [f32; 2] {
    [
        ((x - b.x) / b.w.max(1.0)).clamp(0.0, 1.0) as f32,
        ((y - b.y) / b.h.max(1.0)).clamp(0.0, 1.0) as f32,
    ]
}

fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp_col(a: Color, b: Color, t: f32) -> Color {
    let u = 1.0 - t;
    Color { r: a.r * u + b.r * t, g: a.g * u + b.g * t, b: a.b * u + b.b * t, a: a.a * u + b.a * t }
}
