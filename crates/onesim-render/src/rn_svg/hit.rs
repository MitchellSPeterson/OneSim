//! Geometry of a parsed hit document ([`super::xml::Mode::Hit`]): which element a touch lands on and the answers of
//! `RNSVGRenderableModule` (iOS `RNSVGRenderable` / `RNSVGGroup` / `RNSVGPathMeasure`).
//!
//! iOS hit areas are geometric: a shape's fill path (whether or not it is filled), its stroke outline without dashes,
//! and its markers, inside its clip path; masks, filters and opacity play no part, `pointerEvents="none"` opts out.

use super::xml::{Info, OWNER};
use resvg::usvg::{self, Group, Node};
use tiny_skia::{Path, PathSegment, Point, Transform};

/// What an id of the hit document says about the element it wraps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Element(u64),
    /// A `Use`: everything inside is the Use.
    Use(u64),
    /// `pointerEvents="none"`: not hit (still measured).
    Off(u64),
    /// A shape's markers.
    Markers(u64),
    /// The marker-carrying copy of a shape (no geometry of its own).
    Copy,
}

fn owner(id: &str) -> Option<Owner> {
    let rest = id.strip_prefix(OWNER)?;
    let (kind, tag) = rest.split_at(1);
    let tag = tag.parse().ok();
    Some(match kind {
        "h" => Owner::Element(tag?),
        "u" => Owner::Use(tag?),
        "n" => Owner::Off(tag?),
        "m" => Owner::Markers(tag?),
        "c" => Owner::Copy,
        _ => return None,
    })
}

pub(crate) struct Shapes {
    pub tree: usvg::Tree,
    pub info: Info,
    /// Text content elements by fill code (see [`super::xml::Output::codes`]).
    pub codes: Vec<u64>,
    /// The last [`Shapes::target`] asked (each responsible element's scene node asks for the same point).
    pub last: std::sync::Mutex<Option<(u64, u64, Option<u64>)>>,
}

/// An axis-aligned box (left, top, right, bottom).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bounds(pub f64, pub f64, pub f64, pub f64);

impl Bounds {
    fn union(a: Option<Bounds>, b: Option<Bounds>) -> Option<Bounds> {
        match (a, b) {
            (Some(a), Some(b)) => Some(Bounds(a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
            (a, b) => a.or(b),
        }
    }
    fn of(p: &Path) -> Option<Bounds> {
        p.compute_tight_bounds().map(|r| Bounds(r.left() as f64, r.top() as f64, r.right() as f64, r.bottom() as f64))
    }
    pub fn xywh(self) -> [f64; 4] {
        [self.0, self.1, self.2 - self.0, self.3 - self.1]
    }
    fn transform(self, m: Transform) -> Bounds {
        let mut pts = [Point::from_xy(self.0 as f32, self.1 as f32), Point::from_xy(self.2 as f32, self.1 as f32), Point::from_xy(self.0 as f32, self.3 as f32), Point::from_xy(self.2 as f32, self.3 as f32)];
        m.map_points(&mut pts);
        let xs = pts.iter().map(|p| p.x as f64);
        let ys = pts.iter().map(|p| p.y as f64);
        Bounds(xs.clone().fold(f64::MAX, f64::min), ys.clone().fold(f64::MAX, f64::min), xs.fold(f64::MIN, f64::max), ys.fold(f64::MIN, f64::max))
    }
}

/// A drawn path under an element, in the element's coordinates.
struct Leaf<'t> {
    path: &'t usvg::Path,
    ts: Transform,
    marker: bool,
    /// Text content element (by fill code).
    text: Option<u64>,
}

impl Leaf<'_> {
    fn fill(&self) -> Option<Path> {
        self.path.data().clone().transform(self.ts)
    }
    /// The stroke outline (`CGPathCreateCopyByStrokingPath`: width, caps, joins, miter; no dashes).
    fn stroke(&self) -> Option<Path> {
        let s = self.path.stroke()?;
        let mut st = s.to_tiny_skia();
        st.dash = None;
        let (sx, sy) = self.ts.get_scale();
        self.path.data().stroke(&st, sx.max(sy).max(1.0))?.transform(self.ts)
    }
    fn evenodd(&self) -> bool {
        self.path.fill().is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd)
    }
}

/// Elements under `g` (in its coordinates `ts`): paths, with the content of text and markers.
fn leaves<'t>(g: &'t Group, ts: Transform, marker: bool, codes: &[u64], text: bool, out: &mut Vec<Leaf<'t>>) {
    for c in g.children() {
        match c {
            Node::Group(g) => {
                let o = owner(g.id());
                if o == Some(Owner::Copy) {
                    continue;
                }
                leaves(g, ts.pre_concat(g.transform()), marker || matches!(o, Some(Owner::Markers(_))), codes, text, out);
            }
            Node::Path(p) => {
                if owner(p.id()) == Some(Owner::Copy) {
                    continue;
                }
                let code = text.then(|| text_code(p, codes)).flatten();
                out.push(Leaf { path: p, ts, marker, text: code });
            }
            Node::Text(t) => {
                let f = t.flattened();
                leaves(f, ts.pre_concat(f.transform()), marker, codes, true, out);
            }
            Node::Image(_) => {}
        }
    }
}

fn text_code(p: &usvg::Path, codes: &[u64]) -> Option<u64> {
    let usvg::Paint::Color(c) = p.fill()?.paint() else { return None };
    let i = (u32::from(c.red) << 16 | u32::from(c.green) << 8 | u32::from(c.blue)) as usize;
    codes.get(i.checked_sub(1)?).copied()
}

/// Whether `p` (in the path's coordinates) is inside `path`: nonzero or even-odd winding over its flattened outline.
fn contains(path: &Path, p: Point, evenodd: bool) -> bool {
    let b = path.bounds();
    if p.x < b.left() || p.x > b.right() || p.y < b.top() || p.y > b.bottom() {
        return false;
    }
    let mut winding = 0i32;
    let mut edge = |a: Point, b: Point| {
        if (a.y <= p.y) != (b.y <= p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if x > p.x {
                winding += if b.y > a.y { 1 } else { -1 };
            }
        }
    };
    flatten(path, 0.05, &mut |a, b, _| edge(a, b));
    if evenodd {
        winding % 2 != 0
    } else {
        winding != 0
    }
}

/// Every segment of `path` as lines (curves subdivided to `tolerance`), closing each contour; `f(a, b, closing)`.
fn flatten(path: &Path, tolerance: f32, f: &mut dyn FnMut(Point, Point, bool)) {
    let (mut start, mut last) = (Point::zero(), Point::zero());
    let mut open = false;
    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                if open && last != start {
                    f(last, start, true);
                }
                (start, last, open) = (p, p, true);
            }
            PathSegment::LineTo(p) => {
                f(last, p, false);
                last = p;
            }
            PathSegment::QuadTo(c, p) => {
                let n = steps(last.distance(c) + c.distance(p), tolerance);
                let a = last;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let mt = 1.0 - t;
                    let q = Point::from_xy(mt * mt * a.x + 2.0 * mt * t * c.x + t * t * p.x, mt * mt * a.y + 2.0 * mt * t * c.y + t * t * p.y);
                    f(last, q, false);
                    last = q;
                }
            }
            PathSegment::CubicTo(c1, c2, p) => {
                let n = steps(last.distance(c1) + c1.distance(c2) + c2.distance(p), tolerance);
                let a = last;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let mt = 1.0 - t;
                    let (w0, w1, w2, w3) = (mt * mt * mt, 3.0 * mt * mt * t, 3.0 * mt * t * t, t * t * t);
                    let q = Point::from_xy(w0 * a.x + w1 * c1.x + w2 * c2.x + w3 * p.x, w0 * a.y + w1 * c1.y + w2 * c2.y + w3 * p.y);
                    f(last, q, false);
                    last = q;
                }
            }
            PathSegment::Close => {
                if last != start {
                    f(last, start, true);
                }
                last = start;
                open = false;
            }
        }
    }
    if open && last != start {
        f(last, start, true);
    }
}

fn steps(len: f32, tolerance: f32) -> usize {
    ((len / tolerance).sqrt().ceil() as usize).clamp(1, 512)
}

fn in_clip(clip: &usvg::ClipPath, ts: Transform, p: Point) -> bool {
    if let Some(c) = clip.clip_path() {
        if !in_clip(c, ts, p) {
            return false;
        }
    }
    any_fill(clip.root(), ts.pre_concat(clip.transform()), p)
}

/// Whether `p` is inside any fill of `g` (clip path content).
fn any_fill(g: &Group, ts: Transform, p: Point) -> bool {
    g.children().iter().any(|c| match c {
        Node::Group(g) => {
            let ts = ts.pre_concat(g.transform());
            g.clip_path().is_none_or(|clip| in_clip(clip, ts, p)) && any_fill(g, ts, p)
        }
        Node::Path(path) => local(ts, p).is_some_and(|lp| contains(path.data(), lp, path.fill().is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd))),
        Node::Text(t) => {
            let f = t.flattened();
            any_fill(f, ts.pre_concat(f.transform()), p)
        }
        Node::Image(_) => false,
    })
}

fn local(ts: Transform, p: Point) -> Option<Point> {
    let mut q = p;
    ts.invert()?.map_point(&mut q);
    Some(q)
}

impl Shapes {
    /// The element hit at `(x, y)` (Svg view points): the shape (or text content element, Use, nested Svg) whose
    /// hit area contains the point, topmost first. `None`: none (the Svg view itself takes the touch).
    pub fn hit(&self, x: f64, y: f64) -> Option<u64> {
        hit_group(self.tree.root(), Transform::identity(), Point::from_xy(x as f32, y as f32), None, &self.codes, false)
    }

    /// The view that takes a touch at `(x, y)`: the deepest `responsible` element of the one hit (itself or an
    /// ancestor), else the Svg view (`None`).
    pub fn target(&self, x: f64, y: f64) -> Option<u64> {
        let mut at = self.hit(x, y)?;
        loop {
            if self.info.responsible.contains(&at) {
                return Some(at);
            }
            at = *self.info.parent.get(&at)?;
        }
    }

    /// [`Shapes::target`], remembering the last point.
    pub fn target_cached(&self, x: f64, y: f64) -> Option<u64> {
        let key = (x.to_bits(), y.to_bits());
        if let Some((kx, ky, t)) = *self.last.lock().unwrap_or_else(|e| e.into_inner()) {
            if (kx, ky) == key {
                return t;
            }
        }
        let t = self.target(x, y);
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some((key.0, key.1, t));
        t
    }

    /// The wrapper group of element `tag` (shapes, groups, text, images, Uses, nested Svgs outside definitions).
    fn wrapper(&self, tag: u64) -> Option<&Group> {
        ['h', 'u', 'n'].iter().find_map(|k| match self.tree.node_by_id(&format!("{OWNER}{k}{tag}")) {
            Some(Node::Group(g)) => Some(g.as_ref()),
            _ => None,
        })
    }

    /// The paths of element `tag` in its own coordinates (its transform excluded), and its wrapper.
    fn element(&self, tag: u64) -> Option<(&Group, Vec<Leaf<'_>>)> {
        if let Some(g) = self.wrapper(tag) {
            let mut out = vec![];
            leaves(g, Transform::identity(), false, &self.codes, false, &mut out);
            return Some((g, out));
        }
        // Text content: the glyphs with its code, in the text's coordinates.
        let text = *self.info.text_of.get(&tag)?;
        let g = self.wrapper(text)?;
        let mut out = vec![];
        leaves(g, Transform::identity(), false, &self.codes, false, &mut out);
        let mine = |t: u64| {
            let mut at = t;
            loop {
                if at == tag {
                    return true;
                }
                match self.info.parent.get(&at) {
                    Some(&p) if p != text => at = p,
                    _ => return false,
                }
            }
        };
        out.retain(|l| l.text.is_some_and(mine));
        Some((g, out))
    }

    /// `fillBounds`, `strokeBounds`, `markerBounds` (element coordinates).
    pub fn bounds(&self, tag: u64) -> Option<(Option<Bounds>, Option<Bounds>, Option<Bounds>)> {
        let (_, leaves) = self.element(tag)?;
        let (mut fill, mut stroke, mut markers) = (None, None, None);
        for l in &leaves {
            let f = l.fill().as_ref().and_then(Bounds::of);
            let s = l.stroke().as_ref().and_then(Bounds::of);
            if l.marker {
                markers = Bounds::union(markers, Bounds::union(f, s));
            } else {
                fill = Bounds::union(fill, f);
                stroke = Bounds::union(stroke, s);
            }
        }
        Some((fill, stroke, markers))
    }

    /// The element's fill-and-stroke bounds and its transform to the Svg's user space (for paint servers).
    pub fn geom(&self, tag: u64, viewbox: [f64; 6]) -> Option<super::xml::Geom> {
        let (fill, stroke, _) = self.bounds(tag)?;
        let b = Bounds::union(fill, stroke)?;
        let ctm = self.ctm(tag)?;
        let to_user = super::xml::mul(super::xml::invert(viewbox)?, ctm);
        Some(super::xml::Geom { bounds: b.xywh(), to_user })
    }

    /// `getCTM` / `getScreenCTM` (both answer the CTM on iOS): element coordinates to Svg view points.
    pub fn ctm(&self, tag: u64) -> Option<[f64; 6]> {
        let g = self.wrapper(tag).or_else(|| self.wrapper(*self.info.text_of.get(&tag)?))?;
        let t = g.abs_transform();
        Some([t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(f64::from))
    }

    /// `onSvgLayout`'s client rect: the fill-and-stroke bounds in Svg view points.
    pub fn client_rect(&self, tag: u64) -> Option<[f64; 4]> {
        let (fill, stroke, _) = self.bounds(tag)?;
        let b = Bounds::union(fill, stroke)?;
        let m = self.ctm(tag)?;
        Some(b.transform(Transform::from_row(m[0] as f32, m[1] as f32, m[2] as f32, m[3] as f32, m[4] as f32, m[5] as f32)).xywh())
    }

    /// The clip path's bounds (element coordinates), for `getBBox({clipped})`.
    pub fn clip_bounds(&self, tag: u64) -> Option<Bounds> {
        let g = self.wrapper(tag)?;
        let clip = g.children().iter().find_map(|c| match c {
            Node::Group(g) => g.clip_path().map(|clip| (g.transform(), clip)),
            _ => None,
        });
        let (ts, clip) = clip?;
        let mut out = vec![];
        leaves(clip.root(), ts.pre_concat(clip.transform()), false, &[], false, &mut out);
        out.iter().fold(None, |acc, l| Bounds::union(acc, l.fill().as_ref().and_then(Bounds::of)))
    }

    /// `isPointInFill`: the element's own hit test with `(x, y)` in its parent's coordinates.
    pub fn point_in_fill(&self, tag: u64, x: f64, y: f64) -> bool {
        let p = Point::from_xy(x as f32, y as f32);
        if let Some(g) = self.wrapper(tag) {
            return hit_group_one(g, Transform::identity(), p, &self.codes).is_some();
        }
        // Text content: its glyphs.
        let Some((_, leaves)) = self.element(tag) else { return false };
        leaves.iter().any(|l| leaf_hit(l, p))
    }

    /// `isPointInStroke`: `(x, y)` (element coordinates) inside the stroke outline.
    pub fn point_in_stroke(&self, tag: u64, x: f64, y: f64) -> bool {
        let Some((_, leaves)) = self.element(tag) else { return false };
        let p = Point::from_xy(x as f32, y as f32);
        leaves.iter().filter(|l| !l.marker).any(|l| l.stroke().is_some_and(|s| contains(&s, p, false)))
    }

    /// The element's path (`getPath`): its shapes in its coordinates, markers excluded.
    pub fn path(&self, tag: u64) -> Vec<Path> {
        let Some((_, leaves)) = self.element(tag) else { return vec![] };
        leaves.iter().filter(|l| !l.marker).filter_map(|l| l.fill()).collect()
    }
}

/// Hit test `g` itself (its transform applies): the element (tag) hit, not resolved to a responsible one.
fn hit_group_one(g: &Group, ts: Transform, p: Point, codes: &[u64]) -> Option<u64> {
    let o = owner(g.id());
    if matches!(o, Some(Owner::Off(_))) {
        return None;
    }
    let ts = ts.pre_concat(g.transform());
    if let Some(clip) = g.clip_path() {
        if !in_clip(clip, ts, p) {
            return None;
        }
    }
    let me = match o {
        Some(Owner::Element(t) | Owner::Use(t) | Owner::Markers(t)) => Some(t),
        _ => None,
    };
    hit_children(g, ts, p, me.map(|t| (t, matches!(o, Some(Owner::Use(_))))), codes, false)
}

fn hit_group(g: &Group, ts: Transform, p: Point, current: Option<(u64, bool)>, codes: &[u64], text: bool) -> Option<u64> {
    let o = owner(g.id());
    if matches!(o, Some(Owner::Off(_) | Owner::Copy)) {
        return None;
    }
    let ts = ts.pre_concat(g.transform());
    if let Some(clip) = g.clip_path() {
        if !in_clip(clip, ts, p) {
            return None;
        }
    }
    // Inside a Use everything is the Use.
    let current = match (current, o) {
        (Some((t, true)), _) => Some((t, true)),
        (_, Some(Owner::Use(t))) => Some((t, true)),
        (_, Some(Owner::Element(t) | Owner::Markers(t))) => Some((t, false)),
        (c, _) => c,
    };
    hit_children(g, ts, p, current, codes, text)
}

fn hit_children(g: &Group, ts: Transform, p: Point, current: Option<(u64, bool)>, codes: &[u64], text: bool) -> Option<u64> {
    for c in g.children().iter().rev() {
        let hit = match c {
            Node::Group(g) => hit_group(g, ts, p, current, codes, text),
            Node::Path(path) => {
                if owner(path.id()) == Some(Owner::Copy) {
                    continue;
                }
                let leaf = Leaf { path, ts, marker: false, text: None };
                if !leaf_hit(&leaf, p) {
                    continue;
                }
                let code = if text && !current.is_some_and(|c| c.1) { text_code(path, codes) } else { None };
                code.or(current.map(|c| c.0))
            }
            Node::Text(t) => {
                let f = t.flattened();
                hit_group(f, ts, p, current, codes, true)
            }
            Node::Image(img) => {
                let size = img.size();
                let inside = local(ts, p).is_some_and(|q| q.x >= 0.0 && q.y >= 0.0 && q.x <= size.width() && q.y <= size.height());
                if inside {
                    current.map(|c| c.0)
                } else {
                    None
                }
            }
        };
        if hit.is_some() {
            return hit;
        }
    }
    None
}

fn leaf_hit(l: &Leaf, p: Point) -> bool {
    let Some(lp) = local(l.ts, p) else { return false };
    if contains(l.path.data(), lp, l.evenodd()) {
        return true;
    }
    let Some(s) = l.path.stroke() else { return false };
    let mut st = s.to_tiny_skia();
    st.dash = None;
    let (sx, sy) = l.ts.get_scale();
    l.path.data().stroke(&st, sx.max(sy).max(1.0)).is_some_and(|o| contains(&o, lp, false))
}

/// `RNSVGPathMeasure`: the path as line segments (curves split until the control polygon is within 0.01 of the
/// chord; quadratics treated as cubics with both controls at the quadratic's), and their running lengths.
pub(crate) struct Measure {
    lines: Vec<(Point, Point)>,
    lengths: Vec<f64>,
}

impl Measure {
    pub fn new(paths: &[Path]) -> Measure {
        let mut m = Measure { lines: vec![], lengths: vec![] };
        let mut total = 0.0f64;
        let mut add = |m: &mut Measure, a: Point, b: Point| {
            total += f64::from(a.distance(b));
            m.lines.push((a, b));
            m.lengths.push(total);
        };
        for path in paths {
            let (mut origin, mut last) = (Point::zero(), Point::zero());
            for seg in path.segments() {
                match seg {
                    PathSegment::MoveTo(p) => (origin, last) = (p, p),
                    PathSegment::LineTo(p) => {
                        add(&mut m, last, p);
                        last = p;
                    }
                    PathSegment::QuadTo(c, p) | PathSegment::CubicTo(c, _, p) => {
                        let c2 = match seg {
                            PathSegment::CubicTo(_, c2, _) => c2,
                            _ => c,
                        };
                        let mut stack = vec![[last, c, c2, p]];
                        while let Some(b) = stack.pop() {
                            let poly = b[0].distance(b[1]) + b[1].distance(b[2]) + b[2].distance(b[3]);
                            let chord = b[0].distance(b[3]);
                            if poly - chord <= 0.01 || stack.len() > 64 {
                                add(&mut m, last, b[3]);
                                last = b[3];
                            } else {
                                let (l, r) = split(b);
                                stack.push(r);
                                stack.push(l);
                            }
                        }
                    }
                    PathSegment::Close => {
                        add(&mut m, last, origin);
                        last = origin;
                    }
                }
            }
        }
        m
    }

    pub fn length(&self) -> f64 {
        self.lengths.last().copied().unwrap_or(0.0)
    }

    /// `getPosAndTan` at `at` (clamped to the path): x, y and the segment's angle in radians.
    pub fn point_at(&self, at: f64) -> (f64, f64, f64) {
        if self.lines.is_empty() {
            return (0.0, 0.0, 0.0);
        }
        let at = at.clamp(0.0, self.length());
        let i = self.lengths.iter().position(|l| at <= *l).unwrap_or(self.lines.len() - 1);
        let prev = if i == 0 { 0.0 } else { self.lengths[i - 1] };
        let len = self.lengths[i] - prev;
        let k = if len > 0.0 { (at - prev) / len } else { 0.0 };
        let (a, b) = self.lines[i];
        let (dx, dy) = (f64::from(b.x - a.x), f64::from(b.y - a.y));
        (f64::from(a.x) + dx * k, f64::from(a.y) + dy * k, dy.atan2(dx))
    }
}

fn split(b: [Point; 4]) -> ([Point; 4], [Point; 4]) {
    let mid = |a: Point, b: Point| Point::from_xy((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    let (p01, p12, p23) = (mid(b[0], b[1]), mid(b[1], b[2]), mid(b[2], b[3]));
    let (p012, p123) = (mid(p01, p12), mid(p12, p23));
    let m = mid(p012, p123);
    ([b[0], p01, p012, m], [m, p123, p23, b[3]])
}

/// For tests: the hit document's ids.
#[cfg(test)]
pub(crate) fn ids(g: &Group, out: &mut std::collections::HashMap<String, usize>) {
    for c in g.children() {
        *out.entry(c.id().to_string()).or_default() += 1;
        if let Node::Group(g) = c {
            ids(g, out);
        }
    }
}
