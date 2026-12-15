//! Layout, safe-area and hit-testing modifiers (protocol section AA): `.fixedSize`, `.hidden`, `.zIndex`,
//! `.position`, `.aspectRatio`, `.ignoresSafeArea`, `.safeAreaInset`, `.safeAreaPadding`, `.contentShape`,
//! `.allowsHitTesting` and `.coordinateSpace`.
//!
//! The safe area is a set of nested regions (the root screen, navigation content, a `.safeAreaInset` or
//! `.safeAreaPadding` view), each a frame with insets. A view that ignores the safe area is laid out as usual; once
//! every view is placed, `resolve_safe_area` grows it over each inset its frame touches, through every enclosing
//! region whose inset it then touches, and lays it out again at that size, as SwiftUI does at placement.

use super::*;
use onesim_protocol::{
    AspectRatio, ContentShapeMod, FixedSize, IgnoresSafeArea, InsetEdge, SafeAreaInset, EDGE_BOTTOM, EDGE_LEADING, EDGE_TOP,
    EDGE_TRAILING, REGION_CONTAINER, REGION_KEYBOARD,
};

/// Default `spacing` of `.safeAreaInset` (measured on iOS 26.5 and 27.2).
pub(super) const SAFE_AREA_INSET_SPACING: f64 = 8.0;
const EPS: f64 = 0.5;

/// Insets of a safe-area region from its frame. `keyboard` is the bottom inset while the keyboard is up (it
/// replaces `bottom`, the container inset, for views that respect the keyboard).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct SafeRegion {
    pub(super) top: f64,
    pub(super) leading: f64,
    pub(super) bottom: f64,
    pub(super) trailing: f64,
    pub(super) keyboard: Option<f64>,
}

/// A view laid out with `.ignoresSafeArea`: what `resolve_safe_area` needs to lay it out again.
#[derive(Clone)]
pub(super) struct IgnoreSafe {
    view: Arc<ViewNode>,
    /// Modifiers inside `.ignoresSafeArea` (`view.modifiers[..depth]`).
    depth: usize,
    env: Env,
    regions: u8,
    edges: u8,
}

#[derive(Clone, Copy)]
struct Placed {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    r: SafeRegion,
}

/// Whether a view with these remaining modifiers is a scroller that takes safe-area insets as content insets.
fn is_scroller_target(v: &ViewNode, rest: &[Modifier]) -> bool {
    matches!(v.kind, ViewKind::Scroll { .. } | ViewKind::List { .. })
        && !rest.iter().any(|m| matches!(m,
            Modifier::Padding(_) | Modifier::Frame(_) | Modifier::FixedSize(_) | Modifier::AspectRatio(_) | Modifier::Position(_)))
}

fn fin(x: Option<f64>) -> Option<f64> {
    x.filter(|x| x.is_finite())
}

impl Ctx<'_> {
    #[inline(never)]
    pub(super) fn fixed_size(&mut self, v: &ViewNode, rest: &[Modifier], f: FixedSize, p: Prop, env: Env) -> Lay {
        // A fixed axis is proposed nothing: the view takes its ideal size there.
        let prop = Prop { w: if f.horizontal { None } else { p.w }, h: if f.vertical { None } else { p.h } };
        self.mods(v, rest, prop, env)
    }

    #[inline(never)]
    pub(super) fn hidden(&mut self, v: &ViewNode, rest: &[Modifier], p: Prop, env: Env) -> Lay {
        let inner = self.mods(v, rest, p, env);
        // Keeps its space; not drawn, hit-tested or read by accessibility.
        layer(format!("{}#hidden{}", v.id, rest.len()), "hidden", inner, |n| {
            n.opacity = 0.0;
            n.decoration = true;
            n.hit_off = true;
        })
    }

    #[inline(never)]
    pub(super) fn position(&mut self, v: &ViewNode, rest: &[Modifier], x: f64, y: f64, p: Prop, env: Env) -> Lay {
        // Fills the proposal (10 pt on an unspecified axis) and centers the view at (x, y).
        let inner = self.mods(v, rest, p, env);
        let size = Size { w: fin(p.w).unwrap_or(10.0), h: fin(p.h).unwrap_or(10.0) };
        Lay::new(size, None, vec![(x - inner.size.w / 2.0, y - inner.size.h / 2.0, inner)])
    }

    #[inline(never)]
    pub(super) fn aspect_ratio(&mut self, v: &ViewNode, rest: &[Modifier], a: AspectRatio, p: Prop, env: Env) -> Lay {
        let ratio = a.ratio.filter(|r| r.is_finite() && *r > 0.0).or_else(|| {
            let ideal = self.mods(v, rest, Prop { w: None, h: None }, env).size;
            (ideal.w > 0.0 && ideal.h > 0.0 && ideal.w.is_finite() && ideal.h.is_finite()).then(|| ideal.w / ideal.h)
        });
        let Some(r) = ratio else { return self.mods(v, rest, p, env) };
        let target = match (fin(p.w), fin(p.h)) {
            (Some(w), Some(h)) => {
                let by_w = (w, w / r);
                let by_h = (h * r, h);
                match a.content_mode {
                    ContentMode::Fit => if by_w.1 <= h { by_w } else { by_h },
                    ContentMode::Fill => if by_w.1 >= h { by_w } else { by_h },
                }
            }
            (Some(w), None) => (w, w / r),
            (None, Some(h)) => (h * r, h),
            (None, None) => {
                // The ideal size reshaped to the ratio, keeping its width.
                let ideal = self.mods(v, rest, Prop { w: None, h: None }, env).size;
                (ideal.w, ideal.w / r)
            }
        };
        self.mods(v, rest, Prop { w: Some(target.0), h: Some(target.1) }, env)
    }

    #[inline(never)]
    pub(super) fn allows_hit_testing(&mut self, v: &ViewNode, rest: &[Modifier], on: bool, p: Prop, env: Env) -> Lay {
        let inner = self.mods(v, rest, p, env);
        if on {
            return inner;
        }
        layer(format!("{}#nohit{}", v.id, rest.len()), "no_hit", inner, |n| n.hit_off = true)
    }

    #[inline(never)]
    pub(super) fn coordinate_space(&mut self, v: &ViewNode, rest: &[Modifier], name: &str, p: Prop, env: Env) -> Lay {
        let inner = self.mods(v, rest, p, env);
        let key = format!("{}#space:{name}", v.id);
        layer(format!("{}#space{}", v.id, rest.len()), "space", inner, |n| n.space = Some(key))
    }

    #[inline(never)]
    pub(super) fn content_shape(&mut self, v: &ViewNode, rest: &[Modifier], cs: &ContentShapeMod, p: Prop, env: Env) -> Lay {
        let inner = self.mods(v, rest, p, env);
        if !cs.interaction {
            // Preview, hover, focus and accessibility shapes do not change hit testing.
            return inner;
        }
        let shape = self.view(&cs.view, Prop { w: Some(inner.size.w), h: Some(inner.size.h) }, Env { axis: None, ..env });
        let (dx, dy) = ((inner.size.w - shape.size.w) / 2.0, (inner.size.h - shape.size.h) / 2.0);
        let mut n = shape.node.map(|n| *n).unwrap_or_else(|| Node::new(format!("{}#cshape{}", v.id, rest.len()), "content_shape"));
        // Geometry only: the shape is the hit region, never painted.
        n.fill = None;
        n.stroke = None;
        n.fill_paint = None;
        n.stroke_paint = None;
        if let Some(vs) = n.vector.as_mut() {
            vs.fill = None;
            vs.stroke = None;
        }
        n.role = Role::None;
        n.inspect = false;
        n.hit_block = false;
        n.hit_shape = Some(cs.eo_fill);
        let size = inner.size;
        let shaped = Lay::new(shape.size, Some(n), vec![(-dx, -dy, inner)]);
        Lay::new(size, None, vec![(dx, dy, shaped)])
    }

    #[inline(never)]
    pub(super) fn ignores_safe_area(&mut self, v: &ViewNode, rest: &[Modifier], ig: IgnoresSafeArea, p: Prop, env: Env) -> Lay {
        let mut env = env;
        // A scroller that ignores the safe area keeps no content insets on those edges.
        if ig.regions & REGION_CONTAINER != 0 {
            if ig.edges & EDGE_TOP != 0 {
                env.safe_top = 0.0;
            }
            if ig.edges & EDGE_BOTTOM != 0 {
                env.bottom_inset = 0.0;
            }
            if ig.edges & EDGE_LEADING != 0 {
                env.safe_leading = 0.0;
            }
            if ig.edges & EDGE_TRAILING != 0 {
                env.safe_trailing = 0.0;
            }
        }
        let inner = self.mods(v, rest, p, env);
        if ig.edges == 0 || ig.regions & (REGION_CONTAINER | REGION_KEYBOARD) == 0 {
            return inner;
        }
        self.has_safe_ignores = true;
        let view = Arc::new(v.clone());
        self.keep.push(Arc::clone(&view));
        let mut out = Lay::new(inner.size, None, vec![(0.0, 0.0, inner)]);
        out.ignore = Some(Box::new(IgnoreSafe { view, depth: rest.len(), env, regions: ig.regions, edges: ig.edges }));
        out
    }

    #[inline(never)]
    pub(super) fn safe_area_padding(&mut self, v: &ViewNode, rest: &[Modifier], e: Edges, p: Prop, env: Env) -> Lay {
        if is_scroller_target(v, rest) {
            // A scroller fills its frame and insets its content (which scrolls through the padding).
            return self.mods(v, rest, p, Env {
                safe_top: env.safe_top + e.top,
                bottom_inset: env.bottom_inset + e.bottom,
                safe_leading: env.safe_leading + e.leading,
                safe_trailing: env.safe_trailing + e.trailing,
                ..env
            });
        }
        let (ph, pv) = (e.leading + e.trailing, e.top + e.bottom);
        let inner = self.mods(v, rest, Prop { w: p.w.map(|w| (w - ph).max(0.0)), h: p.h.map(|h| (h - pv).max(0.0)) }, env);
        let mut out = Lay::new(Size { w: inner.size.w + ph, h: inner.size.h + pv }, None, vec![(e.leading, e.top, inner)]);
        out.safe = Some(SafeRegion { top: e.top, leading: e.leading, bottom: e.bottom, trailing: e.trailing, keyboard: None });
        out
    }

    #[inline(never)]
    pub(super) fn safe_area_inset(&mut self, v: &ViewNode, rest: &[Modifier], s: &SafeAreaInset, p: Prop, env: Env) -> Lay {
        let horizontal = matches!(s.edge, InsetEdge::Leading | InsetEdge::Trailing);
        let scroller = is_scroller_target(v, rest);
        let (sl, st, sb, sr) = if scroller { (env.safe_leading, env.safe_top, env.bottom_inset, env.safe_trailing) } else { (0.0, 0.0, 0.0, 0.0) };
        let bar_env = Env { axis: None, safe_top: 0.0, bottom_inset: 0.0, safe_leading: 0.0, safe_trailing: 0.0, ..env };
        let bar = if horizontal {
            self.view(&s.view, Prop { w: None, h: p.h.map(|h| (h - st - sb).max(0.0)) }, bar_env)
        } else {
            self.view(&s.view, Prop { w: p.w.map(|w| (w - sl - sr).max(0.0)), h: None }, bar_env)
        };
        let spacing = s.spacing.unwrap_or(SAFE_AREA_INSET_SPACING);
        let ext = if horizontal { bar.size.w } else { bar.size.h } + spacing;
        if scroller {
            let mut cenv = env;
            match s.edge {
                InsetEdge::Top => cenv.safe_top += ext,
                InsetEdge::Bottom => cenv.bottom_inset += ext,
                InsetEdge::Leading => cenv.safe_leading += ext,
                InsetEdge::Trailing => cenv.safe_trailing += ext,
            }
            let inner = self.mods(v, rest, p, cenv);
            let (w, h) = (inner.size.w, inner.size.h);
            let (aw, ah) = ((w - sl - sr).max(0.0), (h - st - sb).max(0.0));
            let (bx, by) = match s.edge {
                InsetEdge::Top => (sl + (aw - bar.size.w) * h_frac(s.alignment), st),
                InsetEdge::Bottom => (sl + (aw - bar.size.w) * h_frac(s.alignment), h - sb - bar.size.h),
                InsetEdge::Leading => (sl, st + (ah - bar.size.h) * v_frac(s.alignment)),
                InsetEdge::Trailing => (w - sr - bar.size.w, st + (ah - bar.size.h) * v_frac(s.alignment)),
            };
            return with_content(Lay::new(inner.size, None, vec![(0.0, 0.0, inner), (bx, by, bar)]), 0);
        }
        // The view is laid out in what is left; the inset view sits on the edge of the whole frame.
        let prop = if horizontal {
            Prop { w: p.w.map(|w| (w - ext).max(0.0)), h: p.h }
        } else {
            Prop { w: p.w, h: p.h.map(|h| (h - ext).max(0.0)) }
        };
        let inner = self.mods(v, rest, prop, env);
        let (size, inner_at, bar_at, region) = if horizontal {
            let h = inner.size.h.max(bar.size.h);
            let w = inner.size.w + ext;
            let iy = (h - inner.size.h) / 2.0;
            let by = (h - bar.size.h) * v_frac(s.alignment);
            if s.edge == InsetEdge::Leading {
                (Size { w, h }, (ext, iy), (0.0, by), SafeRegion { leading: ext, ..SafeRegion::default() })
            } else {
                (Size { w, h }, (0.0, iy), (inner.size.w + spacing, by), SafeRegion { trailing: ext, ..SafeRegion::default() })
            }
        } else {
            let w = inner.size.w.max(bar.size.w);
            let h = inner.size.h + ext;
            let ix = (w - inner.size.w) / 2.0;
            let bx = (w - bar.size.w) * h_frac(s.alignment);
            if s.edge == InsetEdge::Top {
                (Size { w, h }, (ix, ext), (bx, 0.0), SafeRegion { top: ext, ..SafeRegion::default() })
            } else {
                (Size { w, h }, (ix, 0.0), (bx, inner.size.h + spacing), SafeRegion { bottom: ext, ..SafeRegion::default() })
            }
        };
        let mut out = with_content(Lay::new(size, None, vec![(inner_at.0, inner_at.1, inner), (bar_at.0, bar_at.1, bar)]), 0);
        out.safe = Some(region);
        out
    }

    /// After placement: grow each view that ignores the safe area over the insets it touches (see the module docs).
    pub(super) fn resolve_safe_area(&mut self, lay: &mut Lay) {
        if !self.has_safe_ignores {
            return;
        }
        let mut stack = vec![];
        self.safe_walk(lay, 0.0, 0.0, &mut stack);
    }

    fn safe_walk(&mut self, lay: &mut Lay, x: f64, y: f64, stack: &mut Vec<Placed>) {
        // A scroller reaches into the safe-area insets it touches (its content stays inset), so content that ignores
        // the safe area shows there too.
        if lay.node.as_ref().is_some_and(|n| n.scroll.is_some()) {
            let (l, t, r, b) = grow((REGION_CONTAINER, EDGE_TOP | EDGE_LEADING | EDGE_BOTTOM | EDGE_TRAILING), (x, y, lay.size.w, lay.size.h), stack);
            lay.infl = (lay.infl.0.max(l), lay.infl.1.max(t), lay.infl.2.max(r), lay.infl.3.max(b));
        }
        let pushed = lay.safe.map(|r| stack.push(Placed { x, y, w: lay.size.w, h: lay.size.h, r })).is_some();
        for (dx, dy, k) in lay.kids.iter_mut() {
            let (kx, ky) = (x + *dx, y + *dy);
            if let Some(ig) = k.ignore.take() {
                let (l, t, r, b) = grow((ig.regions, ig.edges), (kx, ky, k.size.w, k.size.h), stack);
                if l > 0.0 || t > 0.0 || r > 0.0 || b > 0.0 {
                    let (w, h) = (k.size.w + l + r, k.size.h + t + b);
                    let inner = self.mods(&ig.view, &ig.view.modifiers[..ig.depth], Prop { w: Some(w), h: Some(h) }, ig.env);
                    let (ox, oy) = ((w - inner.size.w) / 2.0, (h - inner.size.h) / 2.0);
                    let mut grown = Lay::new(Size { w, h }, None, vec![(ox, oy, inner)]);
                    grown.z = k.z;
                    *k = grown;
                    *dx -= l;
                    *dy -= t;
                }
            }
            self.safe_walk(k, x + *dx, y + *dy, stack);
        }
        if pushed {
            stack.pop();
        }
    }
}

/// How far (left, top, right, bottom) a view placed at `frame` grows: on each ignored edge, past every inset whose
/// boundary it touches, innermost region first.
fn grow((regions, edges): (u8, u8), (x, y, w, h): (f64, f64, f64, f64), stack: &[Placed]) -> (f64, f64, f64, f64) {
    let container = regions & REGION_CONTAINER != 0;
    let keyboard = regions & REGION_KEYBOARD != 0;
    // Near edges (top, leading): the safe boundary is `outer + inset`, and growing moves to `outer`.
    let near = |edge: u8, start: f64, inset: fn(&Placed) -> (f64, f64)| -> f64 {
        if edges & edge == 0 || !container {
            return 0.0;
        }
        let mut cur = start;
        for p in stack.iter().rev() {
            let (outer, ins) = inset(p);
            if (cur - (outer + ins)).abs() < EPS || (cur - outer).abs() < EPS {
                cur = outer;
            } else {
                break;
            }
        }
        start - cur
    };
    let t = near(EDGE_TOP, y, |p| (p.y, p.r.top));
    let l = near(EDGE_LEADING, x, |p| (p.x, p.r.leading));
    // Far edges (trailing, bottom): the boundary is `outer - inset`.
    let r = if edges & EDGE_TRAILING != 0 && container {
        let mut cur = x + w;
        for p in stack.iter().rev() {
            let outer = p.x + p.w;
            if (cur - (outer - p.r.trailing)).abs() < EPS || (cur - outer).abs() < EPS {
                cur = outer;
            } else {
                break;
            }
        }
        cur - (x + w)
    } else {
        0.0
    };
    let b = if edges & EDGE_BOTTOM != 0 {
        let mut cur = y + h;
        for p in stack.iter().rev() {
            let outer = p.y + p.h;
            let container_edge = outer - p.r.bottom;
            if let Some(kb) = p.r.keyboard {
                // The keyboard's inset comes first; past it lies the container inset.
                if (cur - (outer - kb)).abs() < EPS {
                    if !keyboard {
                        break;
                    }
                    cur = container_edge;
                }
            }
            if (cur - container_edge).abs() < EPS && container {
                cur = outer;
            } else if (cur - outer).abs() >= EPS {
                break;
            }
        }
        cur - (y + h)
    } else {
        0.0
    };
    (l, t, r, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Scene;

    const W: f64 = 402.0;
    const H: f64 = 874.0;
    const TOP: f64 = 62.0;
    const BOTTOM: f64 = 34.0;

    fn scene_kb(json: &str, keyboard: bool) -> Scene {
        let v: ViewNode = serde_json::from_str(json).unwrap();
        let dev = Device { safe_top: TOP, safe_bottom: BOTTOM, island: None, ..*crate::device::device("iphone-17-pro").unwrap() };
        let scroll = HashMap::new();
        let sheets = HashMap::new();
        let params = SceneParams {
            viewport: (W, H), device: &dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: DynamicTypeSize::Large,
            ios: IosVersion::Ios26, scroll: &scroll, focus: keyboard.then_some("f"), sheets: &sheets, overscroll: false,
            status_bar: true, chrome: crate::chrome::ChromeParams { keyboard, ..Default::default() },
        };
        layout(&v, &params, &mut Fonts::new())
    }

    fn phone(json: &str) -> Scene {
        scene_kb(json, false)
    }

    fn node<'a>(s: &'a Scene, id: &str) -> &'a Node {
        s.nodes.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no node {id}"))
    }

    fn rect(s: &Scene, id: &str) -> (f64, f64, f64, f64) {
        let b = node(s, id).bounds;
        (b.x, b.y, b.w, b.h)
    }

    fn near(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) {
        let d = [(a.0 - b.0).abs(), (a.1 - b.1).abs(), (a.2 - b.2).abs(), (a.3 - b.3).abs()];
        assert!(d.iter().all(|d| *d < 0.2), "{a:?} != {b:?}");
    }

    fn hit(s: &Scene, x: f64, y: f64) -> Option<&str> {
        s.hit_test(x, y).map(|i| s.nodes[i].id.as_str())
    }

    fn color(id: &str, mods: &str) -> String {
        format!(r#"{{"kind":"color","id":"{id}","color":{{"r":1,"g":0,"b":0,"a":1}},"modifiers":[{mods}]}}"#)
    }

    #[test]
    fn ignores_safe_area_grows_over_the_insets_it_touches() {
        let all = phone(&color("c", r#"{"ignoresSafeArea":{}}"#));
        near(rect(&all, "c"), (0.0, 0.0, W, H));
        // Only the top edge (bits: top 1, leading 2, bottom 4, trailing 8).
        let top = phone(&color("c", r#"{"ignoresSafeArea":{"edges":1}}"#));
        near(rect(&top, "c"), (0.0, 0.0, W, H - BOTTOM));
        let bottom = phone(&color("c", r#"{"ignoresSafeArea":{"regions":1,"edges":4}}"#));
        near(rect(&bottom, "c"), (0.0, TOP, W, H - TOP));
        // No edges, or no regions: nothing to ignore.
        near(rect(&phone(&color("c", r#"{"ignoresSafeArea":{"edges":0}}"#)), "c"), (0.0, TOP, W, H - TOP - BOTTOM));
        near(rect(&phone(&color("c", r#"{"ignoresSafeArea":{"regions":0}}"#)), "c"), (0.0, TOP, W, H - TOP - BOTTOM));
        // The keyboard region alone does nothing without a keyboard.
        near(rect(&phone(&color("c", r#"{"ignoresSafeArea":{"regions":2}}"#)), "c"), (0.0, TOP, W, H - TOP - BOTTOM));
    }

    #[test]
    fn ignores_safe_area_only_where_the_frame_reaches_the_edge() {
        // A view centered in the safe area does not touch it, so it keeps its frame.
        let s = phone(&color("c", r#"{"frame":{"width":100,"height":100}},{"ignoresSafeArea":{}}"#));
        let (_, y, w, h) = rect(&s, "c");
        assert_eq!((w, h), (100.0, 100.0));
        assert!((y - (TOP + (H - TOP - BOTTOM - 100.0) / 2.0)).abs() < 0.2);
        // A background at the top of a full-height stack grows up to the screen edge; its content stays.
        let s = phone(&format!(r#"{{"kind":"vstack","id":"v","spacing":0,"children":[
            {{"kind":"text","id":"t","text":"Top","modifiers":[{{"frame":{{"maxWidth":"inf"}}}},{{"background":{}}}]}},
            {{"kind":"spacer","id":"s"}}]}}"#, color("bg", r#"{"ignoresSafeArea":{"edges":1}}"#)));
        let (_, ty, tw, th) = rect(&s, "t");
        assert!((ty - TOP).abs() < 0.2, "{ty}");
        near(rect(&s, "bg"), (0.0, 0.0, W, th + TOP));
        assert!(tw < W);
    }

    #[test]
    fn keyboard_and_container_regions_are_separate() {
        let kb = crate::look::keyboard_height(&Device { safe_top: TOP, safe_bottom: BOTTOM, island: None, ..*crate::device::device("iphone-17-pro").unwrap() }, IosVersion::Ios26);
        let stack = |regions: u8| format!(r#"{{"kind":"vstack","id":"v","spacing":0,"children":[
            {{"kind":"text_field","id":"tf","placeholder":"f","text":"","field":1}},
            {{"kind":"spacer","id":"s"}},
            {}]}}"#, color("c", &format!(r#"{{"ignoresSafeArea":{{"regions":{regions},"edges":4}}}},{{"frame":{{"height":40}}}}"#)));
        let bottom = |regions: u8| {
            let (_, y, _, h) = rect(&scene_kb(&stack(regions), true), "c");
            y + h
        };
        // Respects the keyboard: stays on it.
        assert!((bottom(REGION_CONTAINER) - (H - kb)).abs() < 0.2, "{}", bottom(REGION_CONTAINER));
        // Ignores the keyboard only: down to the container's safe area.
        assert!((bottom(REGION_KEYBOARD) - (H - BOTTOM)).abs() < 0.2, "{}", bottom(REGION_KEYBOARD));
        // Ignores both: the screen edge.
        assert!((bottom(REGION_CONTAINER | REGION_KEYBOARD) - H).abs() < 0.2);
        // Without the keyboard, `.container` alone reaches the screen edge.
        let (_, y, _, h) = rect(&scene_kb(&stack(REGION_CONTAINER), false), "c");
        assert!((y + h - H).abs() < 0.2);
    }

    #[test]
    fn safe_area_inset_shrinks_the_view_and_sits_on_its_edge() {
        let s = phone(&format!(r#"{{"kind":"color","id":"c","color":{{"r":0,"g":0,"b":1,"a":1}},"modifiers":[
            {{"safeAreaInset":{{"edge":"bottom","alignment":"trailing","spacing":10,"view":{}}}}},
            {{"safeAreaInset":{{"edge":"leading","view":{}}}}}]}}"#,
            color("bar", r#"{"frame":{"width":80,"height":30}}"#), color("side", r#"{"frame":{"width":40}}"#)));
        let safe_h = H - TOP - BOTTOM;
        // The outer (leading) inset is 40 wide with the default spacing; the inner bottom bar sits in what is left.
        near(rect(&s, "side"), (0.0, TOP, 40.0, safe_h));
        near(rect(&s, "bar"), (W - 80.0, TOP + safe_h - 30.0, 80.0, 30.0));
        near(rect(&s, "c"), (40.0 + SAFE_AREA_INSET_SPACING, TOP, W - 40.0 - SAFE_AREA_INSET_SPACING, safe_h - 40.0));
    }

    #[test]
    fn safe_area_inset_on_a_scroller_insets_its_content() {
        let s = phone(&format!(r#"{{"kind":"scroll","id":"sc","axis":"vertical","child":{{"kind":"vstack","id":"v","children":[{}]}},
            "modifiers":[{{"safeAreaInset":{{"edge":"top","alignment":"leading","spacing":8,"view":{}}}}}]}}"#,
            color("row", r#"{"frame":{"height":50}}"#), color("bar", r#"{"frame":{"width":100,"height":30}}"#)));
        near(rect(&s, "sc"), (0.0, 0.0, W, H));
        near(rect(&s, "bar"), (0.0, TOP, 100.0, 30.0));
        assert!((rect(&s, "row").1 - (TOP + 38.0)).abs() < 0.2, "{:?}", rect(&s, "row"));
        // A view inside the bar that ignores the safe area grows down through the home indicator inset.
        let bg = color("bg", r#"{"ignoresSafeArea":{"edges":4}}"#);
        let s = phone(&format!(r#"{{"kind":"scroll","id":"sc","axis":"vertical","child":{{"kind":"vstack","id":"v","children":[]}},
            "modifiers":[{{"safeAreaInset":{{"edge":"bottom","view":{{"kind":"vstack","id":"bar","children":[],
            "modifiers":[{{"frame":{{"maxWidth":"inf","height":30}}}},{{"background":{bg}}}]}}}}}}]}}"#));
        near(rect(&s, "bg"), (0.0, H - BOTTOM - 30.0, W, 30.0 + BOTTOM));
    }

    #[test]
    fn safe_area_padding_pads_views_and_insets_scrollers() {
        let s = phone(&color("c", r#"{"safeAreaPadding":{"top":4,"leading":30,"bottom":12,"trailing":8}}"#));
        near(rect(&s, "c"), (30.0, TOP + 4.0, W - 38.0, H - TOP - BOTTOM - 16.0));
        // A view that ignores the safe area grows into the padding (and on through the screen's insets).
        let s = phone(&color("c", r#"{"ignoresSafeArea":{}},{"safeAreaPadding":{"top":20,"leading":20,"bottom":20,"trailing":20}}"#));
        near(rect(&s, "c"), (0.0, 0.0, W, H));
        // A scroller keeps its frame and insets its content.
        let s = phone(&format!(r#"{{"kind":"scroll","id":"sc","axis":"horizontal","child":{{"kind":"hstack","id":"h","children":[{}]}},
            "modifiers":[{{"safeAreaPadding":{{"leading":40,"trailing":40}}}},{{"frame":{{"height":100}}}}]}}"#,
            color("card", r#"{"frame":{"width":500,"height":80}}"#)));
        assert!((rect(&s, "card").0 - 40.0).abs() < 0.2, "{:?}", rect(&s, "card"));
        let info = node(&s, "sc").scroll.as_ref().unwrap();
        assert!((info.max.0 - (500.0 + 80.0 - W)).abs() < 0.2, "{:?}", info.max);
    }

    #[test]
    fn navigation_content_grows_under_the_bar() {
        let s = phone(&format!(r#"{{"kind":"navigation","id":"n","title":"T","displayMode":"inline","content":{}}}"#,
            color("c", r#"{"ignoresSafeArea":{"edges":1}}"#)));
        let (_, y, _, h) = rect(&s, "c");
        assert!(y.abs() < 0.2, "{y}");
        assert!((y + h - (H - BOTTOM)).abs() < 0.2);
    }

    #[test]
    fn fixed_size_proposes_the_ideal_size() {
        let text = |mods: &str| format!(r#"{{"kind":"text","id":"t","text":"A long label that never wraps","modifiers":[{mods}]}}"#);
        let wrapped = phone(&text(r#"{"frame":{"width":80}}"#));
        let fixed = phone(&text(r#"{"fixedSize":{}},{"frame":{"width":80}}"#));
        let (_, _, ww, wh) = rect(&wrapped, "t");
        let (_, _, fw, fh) = rect(&fixed, "t");
        assert!(ww <= 80.0 && wh > fh && fw > 80.0, "{ww}x{wh} vs {fw}x{fh}");
        // Vertical only: still wraps at the width, takes every line in a short frame.
        let v = phone(&text(r#"{"fixedSize":{"horizontal":false}},{"frame":{"width":80,"height":10}}"#));
        let (_, _, vw, vh) = rect(&v, "t");
        assert!(vw <= 80.0 && (vh - wh).abs() < 0.2, "{vw}x{vh}");
        // A greedy view takes its 10 pt ideal size.
        let c = phone(&color("c", r#"{"fixedSize":{}}"#));
        assert_eq!((rect(&c, "c").2, rect(&c, "c").3), (10.0, 10.0));
    }

    #[test]
    fn hidden_keeps_its_space_but_is_not_drawn_or_hit() {
        let s = phone(r#"{"kind":"hstack","id":"h","spacing":0,"children":[
            {"kind":"button","id":"b","action":4,"label":{"kind":"text","id":"bt","text":"Tap"},"modifiers":[{"hidden":null}]},
            {"kind":"text","id":"e","text":"End"}]}"#);
        let b = node(&s, "b");
        assert_eq!(b.opacity, 0.0);
        assert!(b.bounds.w > 10.0 && rect(&s, "e").0 >= b.bounds.x + b.bounds.w - 0.2);
        let (cx, cy) = b.bounds.center();
        assert_eq!(hit(&s, cx, cy), None);
        fn ids(n: &onesim_protocol::UiNode, out: &mut Vec<String>) {
            out.push(n.id.clone());
            n.children.iter().for_each(|c| ids(c, out));
        }
        let mut all = vec![];
        ids(&s.ui_tree(), &mut all);
        assert!(!all.iter().any(|i| i == "b" || i == "bt"), "{all:?}");
        assert!(all.iter().any(|i| i == "e"));
    }

    #[test]
    fn z_index_orders_siblings_for_paint_and_hits() {
        let s = phone(r#"{"kind":"zstack","id":"z","children":[
            {"kind":"button","id":"a","action":1,"label":{"kind":"color","id":"ac","color":{"r":1,"g":0,"b":0,"a":1}},"modifiers":[{"frame":{"width":100,"height":100}},{"zIndex":1}]},
            {"kind":"button","id":"b","action":2,"label":{"kind":"color","id":"bc","color":{"r":0,"g":0,"b":1,"a":1}},"modifiers":[{"frame":{"width":100,"height":100}}]},
            {"kind":"button","id":"c","action":3,"label":{"kind":"color","id":"cc","color":{"r":0,"g":1,"b":0,"a":1}},"modifiers":[{"zIndex":-1},{"frame":{"width":100,"height":100}},{"zIndex":0.5}]}]}"#);
        let order: Vec<&str> = s.nodes.iter().filter(|n| ["a", "b", "c"].contains(&n.id.as_str())).map(|n| n.id.as_str()).collect();
        // Outermost zIndex wins (c is 0.5); equal ones keep declaration order.
        assert_eq!(order, ["b", "c", "a"]);
        let (x, y) = node(&s, "a").bounds.center();
        assert_eq!(hit(&s, x, y), Some("a"));
        // Without zIndex the last sibling is on top.
        let plain = s.nodes.iter().position(|n| n.id == "a").unwrap() > s.nodes.iter().position(|n| n.id == "b").unwrap();
        assert!(plain);
    }

    #[test]
    fn position_centers_the_view_in_a_frame_that_fills_the_proposal() {
        let s = phone(&format!(r#"{{"kind":"vstack","id":"v","children":[{}]}}"#,
            color("c", r#"{"frame":{"width":20,"height":10}},{"position":{"x":80,"y":20}},{"frame":{"height":40}}"#)));
        let top = TOP + (H - TOP - BOTTOM - 40.0) / 2.0;
        near(rect(&s, "c"), (70.0, top + 15.0, 20.0, 10.0));
        // Negative and far positions are not clamped.
        let s = phone(&format!(r#"{{"kind":"vstack","id":"v","children":[{}]}}"#,
            color("c", r#"{"frame":{"width":20,"height":10}},{"position":{"x":-30,"y":5000}},{"frame":{"height":40}}"#)));
        near(rect(&s, "c"), (-40.0, top + 4995.0, 20.0, 10.0));
    }

    #[test]
    fn aspect_ratio_fits_and_fills_any_view() {
        let ar = |mods: &str| rect(&phone(&color("c", mods)), "c");
        let (_, _, w, h) = ar(r#"{"aspectRatio":{"ratio":2,"contentMode":"fit"}},{"frame":{"width":100,"height":100}}"#);
        assert_eq!((w, h), (100.0, 50.0));
        let (_, _, w, h) = ar(r#"{"aspectRatio":{"ratio":1,"contentMode":"fill"}},{"frame":{"width":80,"height":40}}"#);
        assert_eq!((w, h), (80.0, 80.0));
        let (_, _, w, h) = ar(r#"{"aspectRatio":{"ratio":0.5,"contentMode":"fit"}},{"frame":{"height":60}}"#);
        assert_eq!((w, h), (30.0, 60.0));
        // No (or an invalid) ratio uses the ideal size: a color's is square.
        let (_, _, w, h) = ar(r#"{"aspectRatio":{"contentMode":"fit"}},{"frame":{"width":100,"height":60}}"#);
        assert_eq!((w, h), (60.0, 60.0));
        let (_, _, w, h) = ar(r#"{"aspectRatio":{"ratio":-1,"contentMode":"fit"}},{"frame":{"width":100,"height":60}}"#);
        assert_eq!((w, h), (60.0, 60.0));
    }

    #[test]
    fn allows_hit_testing_false_passes_touches_through() {
        let json = |on: bool| format!(r#"{{"kind":"zstack","id":"z","children":[
            {{"kind":"button","id":"under","action":1,"label":{{"kind":"color","id":"ut","color":{{"r":0,"g":0,"b":1,"a":1}},"modifiers":[{{"frame":{{"width":200,"height":200}}}}]}}}},
            {}]}}"#, color("over", &format!(r#"{{"frame":{{"width":200,"height":200}}}},{{"allowsHitTesting":{on}}}"#)));
        let (x, y) = (W / 2.0, H / 2.0 - 50.0);
        // Visible content on top hides the button under it, unless it does not take touches.
        assert_eq!(hit(&phone(&json(true)), x, y), None);
        assert_eq!(hit(&phone(&json(false)), x, y), Some("under"));
        // A button that does not take touches cannot be tapped.
        let s = phone(r#"{"kind":"button","id":"b","action":1,"label":{"kind":"text","id":"t","text":"Off"},"modifiers":[{"allowsHitTesting":false}]}"#);
        let (x, y) = node(&s, "b").bounds.center();
        assert_eq!(hit(&s, x, y), None);
        // A clear color takes no touches.
        let clear = r#"{"kind":"zstack","id":"z","children":[
            {"kind":"button","id":"under","action":1,"label":{"kind":"color","id":"ut","color":{"r":0,"g":0,"b":1,"a":1},"modifiers":[{"frame":{"width":200,"height":200}}]}},
            {"kind":"color","id":"over","color":{"r":0,"g":0,"b":0,"a":0}}]}"#;
        assert_eq!(hit(&phone(clear), W / 2.0, H / 2.0), Some("under"));
    }

    #[test]
    fn content_shape_defines_where_a_gesture_view_is_hit() {
        let gesture = r#"{"gesture":{"key":"g","pans":false}}"#;
        // An HStack with a gap: only its content takes touches, as on iOS.
        let row = |mods: &str| format!(r#"{{"kind":"hstack","id":"h","spacing":0,"children":[
            {},{{"kind":"spacer","id":"s"}},{}],"modifiers":[{{"frame":{{"height":40}}}}{mods}]}}"#,
            color("l", r#"{"frame":{"width":40,"height":40}}"#), color("r", r#"{"frame":{"width":40,"height":40}}"#));
        let plain = phone(&row(&format!(",{gesture}")));
        let y = node(&plain, "l").bounds.center().1;
        assert_eq!(plain.gesture_targets(20.0, y).len(), 1);
        assert!(plain.gesture_targets(W / 2.0, y).is_empty(), "the gap is not hit");
        let shaped = phone(&row(&format!(r#",{{"contentShape":{{"view":{{"kind":"shape","id":"cs","shape":"rectangle"}}}}}},{gesture}"#)));
        assert_eq!(shaped.gesture_targets(W / 2.0, y).len(), 1, "a rectangle content shape fills the gap");
        // A circle limits a square to the circle.
        let circle = phone(&color("c", &format!(r#"{{"frame":{{"width":100,"height":100}}}},{{"contentShape":{{"view":{{"kind":"shape","id":"cs","shape":"circle"}}}}}},{gesture}"#)));
        let b = node(&circle, "c").bounds;
        assert_eq!(circle.gesture_targets(b.x + 50.0, b.y + 50.0).len(), 1);
        assert!(circle.gesture_targets(b.x + 3.0, b.y + 3.0).is_empty(), "outside the circle");
        // A non-interaction kind leaves hit testing alone.
        let preview = phone(&color("c", &format!(r#"{{"frame":{{"width":100,"height":100}}}},{{"contentShape":{{"interaction":false,"view":{{"kind":"shape","id":"cs","shape":"circle"}}}}}},{gesture}"#)));
        let b = node(&preview, "c").bounds;
        assert_eq!(preview.gesture_targets(b.x + 3.0, b.y + 3.0).len(), 1);
        // Even-odd paths leave the inner square out.
        let ring = r#"[{"m":[0,0]},{"l":[100,0]},{"l":[100,100]},{"l":[0,100]},"z",{"m":[25,25]},{"l":[75,25]},{"l":[75,75]},{"l":[25,75]},"z"]"#;
        let path = |eo: bool| phone(&color("c", &format!(r#"{{"frame":{{"width":100,"height":100}}}},{{"contentShape":{{"eoFill":{eo},"view":{{"kind":"shape","id":"cs","shape":"path","path":{ring},"pathSize":[100,100]}}}}}},{gesture}"#)));
        let (eo, nz) = (path(true), path(false));
        let b = node(&eo, "c").bounds;
        assert!(eo.gesture_targets(b.x + 50.0, b.y + 50.0).is_empty());
        assert_eq!(eo.gesture_targets(b.x + 10.0, b.y + 50.0).len(), 1);
        assert_eq!(nz.gesture_targets(b.x + 50.0, b.y + 50.0).len(), 1);
    }

    #[test]
    fn coordinate_space_reports_its_frame_key() {
        let s = phone(&color("c", r#"{"frame":{"width":50,"height":50}},{"coordinateSpace":"card"}"#));
        let n = s.nodes.iter().find(|n| n.space.is_some()).unwrap();
        assert_eq!(n.space.as_deref(), Some("c#space:card"));
        assert_eq!((n.bounds.w, n.bounds.h), (50.0, 50.0));
    }
}
