//! Settle rounds: what the Guest must hear about the Scene it was laid out into before that Scene is right. Each time
//! the Scene is laid out a run starts; one round sends one correction and waits for the Guest's next tree
//! ([`Awaiting::SettleRound`]), and the run goes on when the tree comes, or when the Driver gives up on it (what was sent
//! is kept, so the run moves on to the next kind of correction). Every correction is sent once per value, so a run ends
//! by itself; the round caps only stop a Guest that keeps changing its answer.
//!
//! - SwiftUI, at most [`SWIFTUI_ROUNDS`]: `scroll_to_id` (the host moves the scroll view and lays out again without
//!   asking), geometry corrections, shape and visual-effect frames (`layout`), then `scroll_position` writeback.
//! - Compose, at most [`COMPOSE_ROUNDS`]: text-layout negotiation. The first 4 rounds always run; later ones only while
//!   an auto-sized text is still being negotiated.
//! - React Native, at most [`RN_ROUNDS`]: the `layout` frames that changed. It waits for the tree only when those
//!   frames resize a react-native-skia canvas the Guest has not drawn for that size yet (the Guest redraws it and
//!   always answers); otherwise it does not wait (focus and scroll requests are applied as they come).

use crate::{Awaiting, Dirty, FrameLoop, Framework, Step};
use onesim_protocol::{ComposeTextLayout, GeoBox, HostMessage};
use onesim_render::{scroll_anchor_offset, Fonts, Node, Scene};
use std::collections::BTreeMap;

/// The most rounds a SwiftUI settle run takes.
pub const SWIFTUI_ROUNDS: u32 = 4;
/// The most rounds Compose's text-layout negotiation takes.
pub const COMPOSE_ROUNDS: u32 = 64;
/// The most rounds a React Native settle run takes (canvases redrawn for a new size; a canvas whose drawing changes its
/// own size again, through `onSize` say, gives up there).
pub const RN_ROUNDS: u32 = 8;
/// Compose rounds that run even when no auto-sized text is negotiating.
const COMPOSE_FIRST_ROUNDS: u32 = 4;

/// What the loop has told the Guest about its Scene, and the run in progress.
#[derive(Debug, Default)]
pub(crate) struct Settle {
    /// The Scene was laid out, a reply came or a request arrived since the last round: another round is due.
    pub(crate) due: bool,
    run: Option<Run>,
    /// `scroll_to_id` requests and the tree generation each arrived at: one whose target is missing waits for the next
    /// tree (the Guest sends the request before the tree that shows the target), then is dropped.
    scroll_ids: Vec<(ScrollToId, u64)>,
    geometry: BTreeMap<String, GeoBox>,
    positions: BTreeMap<String, Option<String>>,
    /// Shape and visual-effect frames sent while they stay pending.
    shapes: BTreeMap<String, [f64; 4]>,
    text_layouts: Vec<ComposeTextLayout>,
}

#[derive(Debug, Default)]
struct Run {
    rounds: u32,
    /// Compose: an auto-sized text was still negotiating last round.
    negotiating: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct ScrollToId {
    scroll: String,
    target: String,
    anchor: Option<[f64; 2]>,
    animated: bool,
}

/// What one round does.
enum Round {
    /// Nothing more to tell: the run ends.
    Done,
    /// State changed without a message: run the next round now.
    Again,
    /// Host state the Scene shows changed: lay out again, then run the next round.
    Rebuild,
    /// Send a correction and wait for the Guest's tree.
    Send(HostMessage),
}

impl Settle {
    /// The Guest restarted: it was told nothing yet.
    pub(crate) fn restarted(&mut self) {
        *self = Self { due: true, ..Self::default() };
    }

    /// Rounds the current run has taken (0 with no run).
    pub(crate) fn rounds(&self) -> u32 {
        self.run.as_ref().map_or(0, |r| r.rounds)
    }
}

impl FrameLoop {
    /// A `scroll_to_id` from a SwiftUI Guest: applied in the next round.
    pub(crate) fn scroll_to_id(&mut self, scroll: String, target: String, anchor: Option<[f64; 2]>, animated: bool) {
        self.settle.scroll_ids.push((ScrollToId { scroll, target, anchor, animated }, self.generation));
        self.settle.due = true;
    }

    /// Run the rounds that are due, until one waits for the Guest or the run ends. Nothing runs while a reply or an
    /// input operation is pending (they come first) or while a drag batch is being delivered.
    pub(crate) fn settle(&mut self, fonts: &mut Fonts, step: &mut Step) {
        loop {
            if !self.settle.due || self.awaiting.is_some() || !self.pending.is_empty() || self.coalescing || self.tree.is_none() {
                return;
            }
            if self.unlaid || self.dirty == Dirty::Layout {
                step.scene_changed |= self.refresh(fonts);
            }
            self.settle.due = false;
            let cap = match self.framework {
                Framework::SwiftUi => SWIFTUI_ROUNDS,
                Framework::Compose => COMPOSE_ROUNDS,
                Framework::ReactNative => RN_ROUNDS,
            };
            let run = self.settle.run.get_or_insert_with(Run::default);
            if run.rounds >= cap {
                // The reply to the last round is in: the run is over until the Scene changes for another reason.
                self.settle.run = None;
                return;
            }
            run.rounds += 1;
            let round = match self.framework {
                Framework::SwiftUi => self.swiftui_round(),
                Framework::Compose => self.compose_round(),
                Framework::ReactNative => {
                    let Some(target) = self.target.as_ref() else {
                        self.settle.run = None;
                        return;
                    };
                    let pending = target.pending_shape_frames();
                    let Some(m) = self.rn.layout(target) else {
                        self.settle.run = None;
                        return;
                    };
                    let redraws = matches!(&m, HostMessage::Layout { frames } if frames.keys().any(|id| pending.contains_key(id)));
                    if redraws {
                        self.queue_with(m, Some(Awaiting::SettleRound), step);
                    } else {
                        self.settle.run = None;
                        self.queue(m, step);
                    }
                    return;
                }
            };
            match round {
                Round::Done => {
                    self.settle.run = None;
                    return;
                }
                Round::Again => self.settle.due = true,
                Round::Rebuild => {
                    self.invalidate(Dirty::Layout);
                    step.scene_changed |= self.refresh(fonts); // laying out makes the next round due
                }
                Round::Send(m) => {
                    self.queue_with(m, Some(Awaiting::SettleRound), step);
                    return;
                }
            }
        }
    }

    fn swiftui_round(&mut self) -> Round {
        let Some(scene) = self.presented.clone() else { return Round::Done };
        // `scroll_to_id` moves host scroll state: lay out again before anything is measured.
        let mut moved = false;
        for (r, at) in std::mem::take(&mut self.settle.scroll_ids) {
            match scroll_to_offset(&scene, &r.scroll, &r.target, r.anchor) {
                Some(offset) => {
                    let now = scene.nodes.iter().find(|n| n.id == r.scroll).and_then(|n| n.scroll.as_ref()).map(|info| info.offset);
                    moved |= now.is_none_or(|now| now != offset);
                    if r.animated {
                        let cur = self.inter.scroll.get(&r.scroll).copied().or(now).unwrap_or((0.0, 0.0));
                        let vertical = scene
                            .nodes
                            .iter()
                            .find(|n| n.id == r.scroll)
                            .and_then(|n| n.scroll.as_ref())
                            .is_none_or(|i| i.vertical);
                        self.inter.scroll_to_animated(r.scroll, cur, offset, vertical);
                    } else {
                        self.inter.scroll.insert(r.scroll, offset);
                    }
                }
                // No target yet: wait for the tree after the request; once that came, the request goes nowhere.
                None if at == self.generation => self.settle.scroll_ids.push((r, at)),
                None => {}
            }
        }
        if moved {
            return Round::Rebuild;
        }
        let device = self.env.device;
        let frames = geometry_changes(&scene, device.safe_top, device.safe_bottom, &self.settle.geometry);
        if !frames.is_empty() {
            self.settle.geometry.extend(frames.clone());
            return Round::Send(HostMessage::Geometry { frames });
        }
        let pending = scene.pending_shape_frames();
        self.settle.shapes.retain(|id, _| pending.contains_key(id));
        let frames: BTreeMap<_, _> = pending.into_iter().filter(|(id, f)| self.settle.shapes.get(id) != Some(f)).collect();
        if !frames.is_empty() {
            self.settle.shapes.extend(frames.clone());
            return Round::Send(HostMessage::Layout { frames });
        }
        if let Some((scroll, target)) = next_scroll_position(&scene, &self.settle.positions) {
            self.settle.positions.insert(scroll.clone(), target.clone());
            return Round::Send(HostMessage::ScrollPosition { scroll, target });
        }
        Round::Done
    }

    fn compose_round(&mut self) -> Round {
        let (Some(scene), Some(version)) = (self.presented.clone(), self.tree.as_ref().map(|t| t.version)) else { return Round::Done };
        let Some(run) = self.settle.run.as_mut() else { return Round::Done };
        let pending = scene.pending_compose_auto_size();
        if run.rounds > COMPOSE_FIRST_ROUNDS && !pending && !run.negotiating {
            return Round::Done;
        }
        run.negotiating = pending;
        let layouts = scene.compose_text_layouts();
        if layouts == self.settle.text_layouts {
            return Round::Done;
        }
        let changed: Vec<_> = layouts.iter().filter(|l| !self.settle.text_layouts.contains(l)).cloned().collect();
        self.settle.text_layouts = layouts;
        if changed.is_empty() {
            // Only fields that went away: the new set is kept, and one more round finds nothing to say.
            return Round::Again;
        }
        Round::Send(HostMessage::TextLayout { version, layouts: changed })
    }
}

/// `index` is a descendant of `ancestor` by walking `Node::parent`.
fn is_descendant(nodes: &[Node], mut index: usize, ancestor: usize) -> bool {
    for _ in 0..nodes.len() {
        let Some(parent) = nodes.get(index).and_then(|n| n.parent) else { return false };
        if parent == ancestor {
            return true;
        }
        index = parent;
    }
    false
}

/// Scroll offset for `scroll_to_id`, or `None` when the scroll or the anchored descendant is missing.
pub(crate) fn scroll_to_offset(scene: &Scene, scroll_id: &str, target: &str, anchor: Option<[f64; 2]>) -> Option<(f64, f64)> {
    let scroll_idx = scene.nodes.iter().position(|n| n.id == scroll_id && n.scroll.is_some())?;
    let target_idx = (0..scene.nodes.len()).find(|&i| scene.nodes[i].anchor.as_deref() == Some(target) && is_descendant(&scene.nodes, i, scroll_idx))?;
    let sb = scene.nodes[scroll_idx].bounds;
    let info = scene.nodes[scroll_idx].scroll.as_ref()?;
    let tb = scene.nodes[target_idx].bounds;
    let a = anchor.unwrap_or([0.0, 0.0]);
    let x = scroll_anchor_offset(tb.x - sb.x + info.offset.0, sb.w, tb.w, a[0], info.max.0);
    let y = scroll_anchor_offset(tb.y - sb.y + info.offset.1, sb.h, tb.h, a[1], info.max.1);
    Some((x, y))
}

/// Anchored id whose content position on the scroll's main axis is the greatest still `<= offset + 1`.
pub(crate) fn current_anchor(scene: &Scene, scroll_id: &str) -> Option<String> {
    let idx = scene.nodes.iter().position(|n| n.id == scroll_id && n.scroll.is_some())?;
    let (vertical, origin, offset) = {
        let n = &scene.nodes[idx];
        let info = n.scroll.as_ref()?;
        if info.vertical { (true, n.bounds.y, info.offset.1) } else { (false, n.bounds.x, info.offset.0) }
    };
    let mut best: Option<(f64, String)> = None;
    for i in 0..scene.nodes.len() {
        let Some(anchor) = scene.nodes[i].anchor.clone() else { continue };
        if !is_descendant(&scene.nodes, i, idx) {
            continue;
        }
        let main = if vertical { scene.nodes[i].bounds.y } else { scene.nodes[i].bounds.x };
        let content = main - origin + offset;
        if content <= offset + 1.0 && best.as_ref().is_none_or(|(b, _)| content > *b) {
            best = Some((content, anchor));
        }
    }
    best.map(|(_, id)| id)
}

fn needs_geometry(n: &Node) -> bool {
    // The guest's first frame is the viewport at the origin. A matching size at a
    // different origin still needs one correction so `frame(in: .global)` is the screen frame.
    n.proposal.is_some_and(|[w, h]| {
        (n.bounds.w - w).abs() > 0.5 || (n.bounds.h - h).abs() > 0.5 || n.bounds.x.abs() > 0.5 || n.bounds.y.abs() > 0.5
    })
}

/// The geometry frames the Guest has not heard: readers whose bounds differ from what it assumed or was last sent, and
/// `.coordinateSpace` views (under their space key) whose frame changed.
pub(crate) fn geometry_changes(scene: &Scene, safe_top: f64, safe_bottom: f64, sent: &BTreeMap<String, GeoBox>) -> BTreeMap<String, GeoBox> {
    let mut frames = BTreeMap::new();
    for n in &scene.nodes {
        // A `.coordinateSpace` view reports its frame under its space key (section AA).
        let id = match (&n.space, n.proposal) {
            (Some(key), _) => key,
            (None, Some(_)) => &n.id,
            (None, None) => continue,
        };
        let geo = GeoBox { width: n.bounds.w, height: n.bounds.h, x: n.bounds.x, y: n.bounds.y, safe_top, safe_bottom, safe_leading: 0.0, safe_trailing: 0.0 };
        if n.space.is_some() {
            if sent.get(id) != Some(&geo) {
                frames.insert(id.clone(), geo);
            }
            continue;
        }
        if let Some(prev) = sent.get(&n.id) {
            // A reader that returns to the origin still differs from the frame already sent.
            if prev != &geo {
                frames.insert(n.id.clone(), geo);
            }
            continue;
        }
        if needs_geometry(n) {
            frames.insert(n.id.clone(), geo);
        }
    }
    frames
}

/// First `.scrollPosition` scroll whose anchored target differs from the last writeback.
pub(crate) fn next_scroll_position(scene: &Scene, sent: &BTreeMap<String, Option<String>>) -> Option<(String, Option<String>)> {
    scene.nodes.iter().find_map(|n| {
        if n.value.as_deref() != Some("position") || n.scroll.is_none() {
            return None;
        }
        let target = current_anchor(scene, &n.id);
        match sent.get(&n.id) {
            Some(prev) if prev == &target => None,
            _ => Some((n.id.clone(), target)),
        }
    })
}

#[cfg(test)]
mod helper_tests {
    use super::{current_anchor, geometry_changes, needs_geometry, scroll_to_offset};
    use onesim_protocol::{Appearance, GeoBox, IosVersion};
    use onesim_render::{Node, Rect, Scene, ScrollInfo};
    use std::collections::BTreeMap;

    fn scene(nodes: Vec<Node>) -> Scene {
        Scene { size: (200.0, 400.0), appearance: Appearance::Light, ios: IosVersion::default(), nodes, unsupported_symbols: vec![], notes: vec![] }
    }

    fn scroll_node(offset_y: f64) -> Node {
        let mut n = Node::new("s", "scroll");
        n.bounds = Rect { x: 0.0, y: 10.0, w: 0.0, h: 100.0 };
        n.scroll = Some(ScrollInfo { vertical: true, offset: (0.0, offset_y), max: (0.0, 500.0), ..ScrollInfo::default() });
        n
    }

    /// Content position is `bounds.y - 10 + offset_y`.
    fn anchored(id: &str, anchor: &str, parent: usize, content_y: f64, offset_y: f64) -> Node {
        let mut n = Node::new(id, "row");
        n.parent = Some(parent);
        n.anchor = Some(anchor.into());
        n.bounds.y = content_y - offset_y + 10.0;
        n.bounds.h = 20.0;
        n
    }

    #[test]
    fn scroll_to_id_offset_aligns_anchor() {
        let mut mid = Node::new("mid", "box");
        mid.parent = Some(0);
        let mut row = Node::new("row", "row");
        row.parent = Some(1);
        row.anchor = Some("there".into());
        row.bounds.y = 210.0;
        row.bounds.h = 20.0;
        let scene = scene(vec![scroll_node(40.0), mid, row]);
        assert_eq!(scroll_to_offset(&scene, "s", "there", None), Some((0.0, 240.0)));
        assert_eq!(scroll_to_offset(&scene, "s", "there", Some([0.0, 0.5])), Some((0.0, 200.0)));
    }

    #[test]
    fn scroll_position_anchor_is_greatest_at_or_above_the_top() {
        let mut mid = Node::new("mid", "box");
        mid.parent = Some(0);
        let two = scene(vec![scroll_node(100.0), mid.clone(), anchored("row0", "0", 1, 0.0, 100.0), anchored("row180", "180", 0, 180.0, 100.0)]);
        assert_eq!(current_anchor(&two, "s").as_deref(), Some("0"));
        let three = scene(vec![
            scroll_node(100.0),
            mid,
            anchored("row0", "0", 1, 0.0, 100.0),
            anchored("row180", "180", 0, 180.0, 100.0),
            anchored("row150", "150", 0, 150.0, 100.0),
        ]);
        assert_eq!(current_anchor(&three, "s").as_deref(), Some("0"));
        assert_ne!(current_anchor(&three, "s").as_deref(), Some("150"));
        let greatest = scene(vec![
            scroll_node(200.0),
            anchored("low", "low", 0, 40.0, 200.0),
            anchored("high", "high", 0, 180.0, 200.0),
        ]);
        assert_eq!(current_anchor(&greatest, "s").as_deref(), Some("high"));
        let none = scene(vec![scroll_node(0.0), anchored("row50", "50", 0, 50.0, 0.0)]);
        assert_eq!(current_anchor(&none, "s"), None);
    }

    #[test]
    fn geometry_correction_when_bounds_differ_from_proposal() {
        let mut needs = Node::new("needs", "geometry");
        needs.proposal = Some([10.0, 10.0]);
        needs.bounds = Rect { x: 1.0, y: 2.0, w: 120.0, h: 80.0 };
        let mut close = Node::new("close", "geometry");
        close.proposal = Some([120.0, 80.0]);
        close.bounds = Rect { x: 0.0, y: 0.0, w: 120.5, h: 80.5 };
        let mut open = Node::new("open", "geometry");
        open.proposal = None;
        open.bounds = Rect { x: 0.0, y: 0.0, w: 120.0, h: 80.0 };
        let mut placed = Node::new("placed", "geometry");
        placed.proposal = Some([40.0, 20.0]);
        placed.bounds = Rect { x: 4.0, y: 8.0, w: 40.0, h: 20.0 };
        let all = scene(vec![needs, close, open, placed.clone()]);
        let needing: Vec<_> = all.nodes.iter().filter(|n| needs_geometry(n)).map(|n| n.id.as_str()).collect();
        assert_eq!(needing, ["needs", "placed"]);
        let placed_scene = scene(vec![placed]);
        let first = geometry_changes(&placed_scene, 62.0, 34.0, &BTreeMap::new());
        assert_eq!((first["placed"].x, first["placed"].y), (4.0, 8.0));
        assert!(geometry_changes(&placed_scene, 62.0, 34.0, &first).is_empty());
        let mut home = Node::new("home", "geometry");
        home.proposal = Some([40.0, 20.0]);
        home.bounds = Rect { x: 0.0, y: 0.0, w: 40.0, h: 20.0 };
        let mut sent = BTreeMap::new();
        sent.insert(
            "home".to_string(),
            GeoBox { width: 40.0, height: 20.0, x: 4.0, y: 8.0, safe_top: 62.0, safe_bottom: 34.0, safe_leading: 0.0, safe_trailing: 0.0 },
        );
        let back = geometry_changes(&scene(vec![home]), 62.0, 34.0, &sent);
        assert_eq!((back["home"].x, back["home"].y), (0.0, 0.0));
    }

    #[test]
    fn coordinate_spaces_report_their_frames_once_and_on_change() {
        // Section Z: a `.coordinateSpace` view's frame goes out under its space key, even at the origin.
        let mut space = Node::new("box#space0", "space");
        space.space = Some("box#space:card".into());
        space.bounds = Rect { x: 0.0, y: 0.0, w: 300.0, h: 200.0 };
        let first = geometry_changes(&scene(vec![space.clone()]), 62.0, 34.0, &BTreeMap::new());
        assert_eq!(first.keys().collect::<Vec<_>>(), ["box#space:card"]);
        assert_eq!((first["box#space:card"].width, first["box#space:card"].height), (300.0, 200.0));
        assert!(geometry_changes(&scene(vec![space.clone()]), 62.0, 34.0, &first).is_empty());
        space.bounds.y = 40.0;
        let moved = geometry_changes(&scene(vec![space]), 62.0, 34.0, &first);
        assert_eq!(moved["box#space:card"].y, 40.0);
    }
}
