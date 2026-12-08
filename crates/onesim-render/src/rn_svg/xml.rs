//! react-native-svg's native views (`RNSVG*`, protocol section H) written out as an SVG document for usvg.
//!
//! The props are react-native-svg's native ones (what its JS `extract*` functions produce), so this follows the iOS
//! renderer (`apple/` in the package) where it differs from SVG:
//! - Presentation attributes are inherited only when an ancestor listed them in `propList`; a listed one without a
//!   value is `none`.
//! - Gradients and patterns are painted per shape with the shape's fill-and-stroke bounds (`RNSVGPainter`): their
//!   transform applies in user space, a radial gradient with `rx != ry` is scaled vertically, and a pattern's tiles
//!   are anchored to the Svg's user space and ignore `patternTransform`. Each shape that uses one gets its own copy,
//!   resolved with the geometry of a first pass ([`Geom`]).
//! - `vectorEffect="non-scaling-stroke"` strokes in the Svg view's coordinates.
//!
//! [`Mode::Hit`] writes the same geometry for hit testing and the geometry queries (`RNSVGRenderableModule`): each
//! element outside definitions is wrapped in a `<g>` whose id names its tag, carries its transform, and effects
//! (opacity, masks, filters) are left out.

use onesim_protocol::{ViewKind, ViewNode};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

/// Prefix of the hit document's ids: `h` an element, `u` a `Use` (its content is the Use), `n` an element with
/// `pointerEvents="none"`, `m` the markers of a shape, `c` the marker-carrying copy of a shape (not geometry).
pub(crate) const OWNER: &str = "__rnsvg_";
/// `href` of the image of `RNSVGImage` number `i` / `RNSVGForeignObject` number `i`.
pub(crate) const IMAGE_HREF: &str = "onesim-svg-image:";
pub(crate) const FOREIGN_HREF: &str = "onesim-svg-foreign:";
/// Family name of font [`Output::fonts`] number `i`.
pub(crate) const FONT_FAMILY: &str = "__rnsvg_font_";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Render,
    Hit,
}

/// A static font instance one text element needs: Core Text's pick for the family, weight, style and size.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct FontKey {
    /// `fontFamily` (`None`: the system font).
    pub family: Option<String>,
    pub weight: u16,
    pub italic: bool,
    /// Point size in quarter points (SF's optical size follows it).
    pub size_q: u32,
}

/// A `ForeignObject`: React Native views drawn into the SVG as an image of `width` x `height` user units.
pub(crate) struct Foreign<'a> {
    pub children: &'a [ViewNode],
    pub width: f64,
    pub height: f64,
}

/// What the first ([`Mode::Hit`]) pass knows about an element: its fill-and-stroke bounds in its own coordinates and
/// the transform from them to the Svg's user space (viewBox excluded).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Geom {
    pub bounds: [f64; 4],
    pub to_user: [f64; 6],
}

/// The element tree of one Svg view, as the hit test and the queries need it.
#[derive(Debug, Default, Clone)]
pub(crate) struct Info {
    pub parent: HashMap<u64, u64>,
    pub component: HashMap<u64, String>,
    /// Elements that take touches themselves (`responsible`, set by react-native-svg for shapes with responder
    /// handlers), and nested Svg views (their hit test answers with themselves).
    pub responsible: HashSet<u64>,
    /// Text element of each text content element (`TSpan`, `TextPath`), for their geometry.
    pub text_of: HashMap<u64, u64>,
}

pub(crate) struct Output<'a> {
    pub xml: String,
    pub fonts: Vec<FontKey>,
    /// Local file of each `RNSVGImage` (from the guest's image loader).
    pub images: Vec<String>,
    pub foreign: Vec<Foreign<'a>>,
    /// Hit mode: text content elements by fill colour (`#000001` is `codes[0]`).
    pub codes: Vec<u64>,
    pub info: Info,
    /// Svg user space to view points (the viewBox transform).
    pub viewbox: [f64; 6],
}

pub(crate) fn props(n: &ViewNode) -> Option<(&str, &Value, &[ViewNode])> {
    match &n.kind {
        ViewKind::Rn { component, props, children } => Some((component.as_str(), props.as_ref(), children.as_slice())),
        _ => None,
    }
}

pub(crate) fn tag(n: &ViewNode) -> u64 {
    n.id.parse().unwrap_or(0)
}

/// Whether `component` is one of react-native-svg's native views.
pub(crate) fn is_svg_component(component: &str) -> bool {
    component.starts_with("RNSVG")
}

/// The root view of an `<Svg>` (iOS and the Android view manager's name).
pub(crate) fn is_svg_view(component: &str) -> bool {
    matches!(component, "RNSVGSvgView" | "RNSVGSvgViewAndroid")
}

// ---- values ----

pub(crate) fn fmt(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let r = (v * 1e6).round() / 1e6;
    if r == r.trunc() && r.abs() < 1e15 {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

/// A NumberProp (`5`, `"5"`, `"50%"`, `"2em"`) as an SVG length.
fn length(v: &Value) -> Option<String> {
    match v {
        Value::Number(n) => n.as_f64().map(fmt),
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

/// A NumberProp against `reference` (percentages) and `font` (`em`); react-native-svg's `PropHelper.fromRelative`.
pub(crate) fn resolve(v: &Value, reference: f64, font: f64) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let s = s.trim();
            let units: [(&str, f64); 9] = [
                ("%", reference / 100.0),
                ("px", 1.0),
                ("pt", 1.25),
                ("pc", 15.0),
                ("mm", 3.543307),
                ("cm", 35.43307),
                ("in", 90.0),
                ("em", font),
                ("ex", font / 2.0),
            ];
            for (unit, k) in units {
                if let Some(n) = s.strip_suffix(unit) {
                    return n.trim().parse::<f64>().ok().map(|n| n * k);
                }
            }
            s.parse().ok()
        }
        _ => None,
    }
}

fn number(p: &Value, k: &str) -> Option<f64> {
    p.get(k).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
}

/// `[a, b, c, d, e, f]`.
fn matrix(v: Option<&Value>) -> Option<[f64; 6]> {
    let a = v?.as_array()?;
    if a.len() != 6 {
        return None;
    }
    let mut m = [0.0; 6];
    for (i, x) in a.iter().enumerate() {
        m[i] = x.as_f64()?;
    }
    Some(m)
}

pub(crate) const IDENTITY: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `a` then `b` (points go through `b` first): `a x b`.
pub(crate) fn mul(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

pub(crate) fn invert(m: [f64; 6]) -> Option<[f64; 6]> {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 || !det.is_finite() {
        return None;
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    Some([a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])])
}

fn matrix_attr(m: [f64; 6]) -> String {
    format!("matrix({} {} {} {} {} {})", fmt(m[0]), fmt(m[1]), fmt(m[2]), fmt(m[3]), fmt(m[4]), fmt(m[5]))
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            // XML 1.0 has no other control characters.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

/// 0xAARRGGBB (a `processColor` number, signed or not) as `rgb()` plus alpha.
fn argb(v: &Value) -> Option<(String, f64)> {
    let n = v.as_u64().map(|n| n as u32).or_else(|| v.as_i64().map(|n| n as u32)).or_else(|| v.as_f64().map(|f| f as i64 as u32))?;
    let a = f64::from((n >> 24) & 0xff) / 255.0;
    Some((format!("#{:06x}", n & 0xff_ffff), a))
}

/// react-native-svg's brush (`extractBrush`): `{type: 0, payload}` a colour, `1` a paint server (`brushRef`),
/// `2` currentColor, `3` context-fill, `4` context-stroke.
#[derive(Debug, Clone, PartialEq)]
enum Paint {
    None,
    Color(String, f64),
    Current,
    Server(String),
    ContextFill,
    ContextStroke,
}

fn paint(v: Option<&Value>) -> Paint {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Paint::None };
    if v.is_number() {
        return argb(v).map_or(Paint::None, |(c, a)| Paint::Color(c, a));
    }
    match v.get("type").and_then(Value::as_i64) {
        Some(0) => v.get("payload").and_then(argb).map_or(Paint::None, |(c, a)| Paint::Color(c, a)),
        Some(1) => v.get("brushRef").and_then(Value::as_str).map_or(Paint::None, |r| Paint::Server(r.to_string())),
        Some(2) => Paint::Current,
        Some(3) => Paint::ContextFill,
        Some(4) => Paint::ContextStroke,
        _ => Paint::None,
    }
}

fn paint_attr(p: &Paint) -> String {
    match p {
        Paint::None => "none".into(),
        Paint::Color(c, a) if *a >= 1.0 => c.clone(),
        Paint::Color(c, a) => {
            let n = u32::from_str_radix(&c[1..], 16).unwrap_or(0);
            format!("rgba({},{},{},{})", n >> 16, (n >> 8) & 0xff, n & 0xff, fmt(*a))
        }
        Paint::Current => "currentColor".into(),
        Paint::Server(id) => format!("url(#{})", esc(id)),
        Paint::ContextFill => "context-fill".into(),
        Paint::ContextStroke => "context-stroke".into(),
    }
}

/// `align` + `meetOrSlice` as `preserveAspectRatio`.
fn aspect(p: &Value) -> String {
    let align = p.get("align").and_then(Value::as_str).unwrap_or("xMidYMid");
    if align == "none" {
        return "none".into();
    }
    let slice = p.get("meetOrSlice").and_then(Value::as_i64) == Some(1);
    format!("{align} {}", if slice { "slice" } else { "meet" })
}

fn viewbox(p: &Value) -> Option<[f64; 4]> {
    let (w, h) = (number(p, "vbWidth")?, number(p, "vbHeight")?);
    (w > 0.0 && h > 0.0).then(|| [number(p, "minX").unwrap_or(0.0), number(p, "minY").unwrap_or(0.0), w, h])
}

/// `RNSVGViewBox getTransform`: the viewBox `vb` into the rect `(x, y, w, h)`.
pub(crate) fn viewbox_transform(vb: [f64; 4], e: [f64; 4], align: &str, slice: bool) -> [f64; 6] {
    let (sx, sy) = (e[2] / vb[2], e[3] / vb[3]);
    if align == "none" {
        return [sx, 0.0, 0.0, sy, e[0] - vb[0] * sx, e[1] - vb[1] * sy];
    }
    let s = if slice { sx.max(sy) } else { sx.min(sy) };
    let mut tx = e[0] - vb[0] * s;
    let mut ty = e[1] - vb[1] * s;
    if align.contains("xMid") {
        tx += (e[2] - vb[2] * s) / 2.0;
    } else if align.contains("xMax") {
        tx += e[2] - vb[2] * s;
    }
    if align.contains("YMid") {
        ty += (e[3] - vb[3] * s) / 2.0;
    } else if align.contains("YMax") {
        ty += e[3] - vb[3] * s;
    }
    [s, 0.0, 0.0, s, tx, ty]
}

// ---- fonts ----

/// The inherited font state of react-native-svg's glyph context (`RNSVGFontData`).
#[derive(Debug, Clone, PartialEq)]
struct Font {
    size: f64,
    weight: u16,
    italic: bool,
    family: Option<String>,
}

impl Default for Font {
    fn default() -> Self {
        Font { size: 12.0, weight: 400, italic: false, family: None }
    }
}

fn weight_of(v: &Value, parent: u16) -> Option<u16> {
    let s = match v {
        Value::Number(n) => return n.as_f64().map(|w| w.clamp(1.0, 1000.0) as u16),
        Value::String(s) => s.trim(),
        _ => return None,
    };
    Some(match s {
        "normal" => 400,
        "bold" => 700,
        // CSS Fonts 4, relative weights.
        "bolder" => match parent {
            0..350 => 400,
            350..550 => 700,
            _ => 900,
        },
        "lighter" => match parent {
            0..100 => parent,
            100..550 => 100,
            550..750 => 400,
            _ => 700,
        },
        s => s.parse::<f64>().ok()?.clamp(1.0, 1000.0) as u16,
    })
}

impl Font {
    /// The font after an element's `font` object and its own `fontSize` / `fontWeight`.
    fn with(&self, p: &Value) -> Font {
        let mut f = self.clone();
        let font = p.get("font").filter(|f| f.is_object());
        let get = |k: &str| p.get(k).filter(|v| !v.is_null()).or_else(|| font.and_then(|f| f.get(k)).filter(|v| !v.is_null()));
        if let Some(size) = get("fontSize").and_then(|v| resolve(v, self.size, self.size)) {
            f.size = size.max(0.0);
        }
        if let Some(w) = get("fontWeight").and_then(|v| weight_of(v, self.weight)) {
            f.weight = w;
        }
        if let Some(s) = get("fontStyle").and_then(Value::as_str) {
            f.italic = matches!(s, "italic" | "oblique");
        }
        if let Some(fam) = get("fontFamily").and_then(Value::as_str) {
            // `extractSingleFontFamily`: the first of a list, unquoted.
            let first = fam.split(',').next().unwrap_or("").trim().trim_matches(|c| c == '\'' || c == '"').to_string();
            f.family = (!first.is_empty()).then_some(first);
        }
        f
    }
}

// ---- the writer ----

#[derive(Clone)]
struct Ctx {
    /// Inside definitions (Defs, ClipPath, Mask, Pattern, Marker, Symbol): no hit wrappers, no element geometry.
    defs: bool,
    /// Inside a `ClipPath`: groups are flattened into their children (SVG clip paths take shapes only), with this
    /// accumulated transform.
    clip: Option<[f64; 6]>,
    font: Font,
    /// The inherited fill / stroke (`None`: never listed, SVG's default).
    fill: Option<Paint>,
    stroke: Option<Paint>,
    /// Transform to the Svg view's points (for non-scaling strokes); unknown inside definitions.
    ctm: Option<[f64; 6]>,
    /// Viewport size in user units (percentages).
    viewport: (f64, f64),
}

struct Writer<'a, 'g> {
    mode: Mode,
    out: String,
    /// Paint servers copied per shape, written at the end.
    servers: String,
    fonts: Vec<FontKey>,
    images: Vec<String>,
    foreign: Vec<Foreign<'a>>,
    codes: Vec<u64>,
    info: Info,
    /// Gradient and pattern definitions by name.
    defs: HashMap<String, &'a ViewNode>,
    geom: Option<&'g dyn Fn(u64) -> Option<Geom>>,
    user_size: (f64, f64),
    /// Copies already written (`id`).
    copied: HashSet<String>,
}

/// Write the Svg view `root` (an `RNSVGSvgView`) of `width` x `height` points. `geom` gives the first pass's
/// element geometry ([`Mode::Render`] only; without it paint servers keep SVG's semantics).
pub(crate) fn write<'a>(root: &'a ViewNode, width: f64, height: f64, mode: Mode, geom: Option<&dyn Fn(u64) -> Option<Geom>>) -> Output<'a> {
    let (_, p, children) = props(root).unwrap_or(("", &Value::Null, &[]));
    let empty = !(width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite());
    let vb = viewbox(p);
    let align = p.get("align").and_then(Value::as_str).unwrap_or("xMidYMid");
    let slice = p.get("meetOrSlice").and_then(Value::as_i64) == Some(1);
    let vbt = vb.filter(|_| !empty).map_or(IDENTITY, |vb| viewbox_transform(vb, [0.0, 0.0, width, height], align, slice));
    // `getContextBounds`: the view's bounds in user units.
    let user_size = (width / vbt[0].abs().max(1e-9), height / vbt[3].abs().max(1e-9));
    let mut w = Writer {
        mode,
        out: String::new(),
        servers: String::new(),
        fonts: vec![],
        images: vec![],
        foreign: vec![],
        codes: vec![],
        info: Info::default(),
        defs: HashMap::new(),
        geom,
        user_size,
        copied: HashSet::new(),
    };
    w.collect_defs(children);
    let _ = write!(
        w.out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" xml:space="preserve" width="{}" height="{}""#,
        fmt(if empty { 1.0 } else { width }),
        fmt(if empty { 1.0 } else { height })
    );
    // An empty view (no size) draws nothing; its elements still answer queries, in their own units (usvg needs a
    // size: 1 x 1 without the viewBox, where iOS's transform would scale them to nothing).
    if let Some(vb) = vb.filter(|_| !empty) {
        let _ = write!(w.out, r#" viewBox="{} {} {} {}" preserveAspectRatio="{}""#, fmt(vb[0]), fmt(vb[1]), fmt(vb[2]), fmt(vb[3]), aspect(p));
    }
    if let Some((c, a)) = p.get("color").and_then(argb) {
        let _ = write!(w.out, r#" color="{}""#, paint_attr(&Paint::Color(c, a)));
    }
    w.out.push('>');
    let viewport = vb.filter(|_| !empty).map_or((width.max(0.0), height.max(0.0)), |vb| (vb[2], vb[3]));
    let cx = Ctx { defs: false, clip: None, font: Font::default(), fill: None, stroke: None, ctm: Some(vbt), viewport };
    let root_tag = tag(root);
    for c in children {
        w.node(c, root_tag, &cx);
    }
    if !w.servers.is_empty() {
        w.out.push_str("<defs>");
        let servers = std::mem::take(&mut w.servers);
        w.out.push_str(&servers);
        w.out.push_str("</defs>");
    }
    w.out.push_str("</svg>");
    Output { xml: w.out, fonts: w.fonts, images: w.images, foreign: w.foreign, codes: w.codes, info: w.info, viewbox: vbt }
}

impl<'a> Writer<'a, '_> {
    fn collect_defs(&mut self, children: &'a [ViewNode]) {
        for c in children {
            let Some((comp, p, kids)) = props(c) else { continue };
            if matches!(comp, "RNSVGLinearGradient" | "RNSVGRadialGradient" | "RNSVGPattern") {
                if let Some(name) = p.get("name").and_then(Value::as_str) {
                    self.defs.entry(name.to_string()).or_insert(c);
                }
            }
            self.collect_defs(kids);
        }
    }

    // The writer recurses once per nesting level through `node` and a container method: those frames hold little
    // (the work is in `#[inline(never)]` helpers), so deep trees fit the stack in debug builds too.
    fn node(&mut self, n: &'a ViewNode, parent: u64, cx: &Ctx) {
        let Some((comp, p, kids)) = props(n) else { return };
        self.record(n, comp, p, parent);
        let t = tag(n);
        match comp {
            "RNSVGGroup" => self.group(n, p, kids, cx),
            "RNSVGPath" | "RNSVGRect" | "RNSVGCircle" | "RNSVGEllipse" | "RNSVGLine" => self.shape(n, comp, p, cx),
            "RNSVGText" => self.text(n, p, kids, cx),
            // Text content outside a Text draws nothing on iOS (no glyph context).
            "RNSVGTSpan" | "RNSVGTextPath" => {}
            "RNSVGImage" => self.image(n, p, cx),
            "RNSVGUse" => self.use_(n, p, cx),
            "RNSVGDefs" => self.defs(t, kids, cx),
            "RNSVGSymbol" => self.container(n, "symbol", p, kids, cx, &["viewBox"]),
            "RNSVGClipPath" => self.clip_path(n, p, kids, cx),
            "RNSVGMask" => self.container(n, "mask", p, kids, cx, &["x", "y", "width", "height", "maskUnits", "maskContentUnits", "maskType"]),
            "RNSVGPattern" => self.container(n, "pattern", p, kids, cx, &["x", "y", "width", "height", "patternUnits", "patternContentUnits", "patternTransform", "viewBox"]),
            "RNSVGMarker" => self.container(n, "marker", p, kids, cx, &["refX", "refY", "markerUnits", "orient", "markerWidth", "markerHeight", "viewBox"]),
            "RNSVGLinearGradient" | "RNSVGRadialGradient" => self.gradient(n, comp, p),
            "RNSVGFilter" => self.filter(p, kids),
            "RNSVGForeignObject" => self.foreign_object(n, p, kids, cx),
            c if is_svg_view(c) => self.nested_svg(n, p, kids, cx),
            _ => {}
        }
    }

    #[inline(never)]
    fn record(&mut self, n: &ViewNode, comp: &str, p: &Value, parent: u64) {
        let t = tag(n);
        self.info.parent.insert(t, parent);
        self.info.component.insert(t, comp.to_string());
        if p.get("responsible").and_then(Value::as_bool) == Some(true) {
            self.info.responsible.insert(t);
        }
    }

    fn defs(&mut self, t: u64, kids: &'a [ViewNode], cx: &Ctx) {
        let dcx = Ctx { defs: true, ctm: None, ..cx.clone() };
        self.out.push_str("<defs>");
        for k in kids {
            self.node(k, t, &dcx);
        }
        self.out.push_str("</defs>");
    }

    fn hit(&self, cx: &Ctx) -> bool {
        self.mode == Mode::Hit && !cx.defs
    }

    /// Hit mode: open the element's wrapper (id and transform). Returns whether one was opened.
    fn open_owner(&mut self, n: &ViewNode, p: &Value, cx: &Ctx, kind: char) -> bool {
        if !self.hit(cx) {
            return false;
        }
        let kind = if p.get("pointerEvents").and_then(Value::as_str) == Some("none") { 'n' } else { kind };
        let _ = write!(self.out, r#"<g id="{OWNER}{kind}{}""#, tag(n));
        if let Some(m) = matrix(p.get("matrix")) {
            let _ = write!(self.out, r#" transform="{}""#, matrix_attr(m));
        }
        self.out.push('>');
        true
    }

    /// The element's own transform inside a clip path (accumulated) or elsewhere (as given).
    fn transform(&self, p: &Value, cx: &Ctx, wrapped: bool) -> Option<[f64; 6]> {
        if wrapped {
            return None;
        }
        let m = matrix(p.get("matrix"));
        match cx.clip {
            Some(acc) => Some(mul(acc, m.unwrap_or(IDENTITY))),
            None => m,
        }
    }

    /// Attributes every element takes: id, transform, opacity, clipping, masking, filtering, display, color.
    fn common(&mut self, p: &Value, cx: &Ctx, wrapped: bool) -> String {
        let mut a = String::new();
        if let Some(name) = p.get("name").and_then(Value::as_str) {
            let _ = write!(a, r#" id="{}""#, esc(name));
        }
        if let Some(m) = self.transform(p, cx, wrapped) {
            let _ = write!(a, r#" transform="{}""#, matrix_attr(m));
        }
        let effects = self.mode == Mode::Render && cx.clip.is_none();
        if effects {
            if let Some(o) = number(p, "opacity").filter(|o| *o < 1.0) {
                let _ = write!(a, r#" opacity="{}""#, fmt(o.max(0.0)));
            }
            for (k, attr) in [("mask", "mask"), ("filter", "filter")] {
                if let Some(id) = p.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    let _ = write!(a, r#" {attr}="url(#{})""#, esc(id));
                }
            }
        }
        if let Some(id) = p.get("clipPath").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            let _ = write!(a, r#" clip-path="url(#{})""#, esc(id));
        }
        if let Some(r) = p.get("clipRule").and_then(Value::as_i64) {
            let _ = write!(a, r#" clip-rule="{}""#, if r == 0 { "evenodd" } else { "nonzero" });
        }
        if p.get("display").and_then(Value::as_str) == Some("none") {
            a.push_str(r#" display="none""#);
        }
        if let Some((c, al)) = p.get("color").and_then(argb) {
            let _ = write!(a, r#" color="{}""#, paint_attr(&Paint::Color(c, al)));
        }
        a
    }

    /// Fill and stroke attributes listed in `propList`; `leaf` elements also resolve the paint servers they paint
    /// with (their own or inherited) to per-element copies. Updates `cx`'s inherited paints.
    fn presentation(&mut self, t: u64, p: &Value, cx: &mut Ctx, leaf: bool) -> String {
        let list: Vec<&str> = p.get("propList").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let listed = |k: &str| list.contains(&k);
        let mut a = String::new();
        if listed("fill") {
            cx.fill = Some(paint(p.get("fill")));
        }
        if listed("stroke") {
            cx.stroke = Some(paint(p.get("stroke")));
        }
        for (key, slot) in [("fill", 0), ("stroke", 1)] {
            let current = if slot == 0 { cx.fill.clone() } else { cx.stroke.clone() };
            let server = matches!(current, Some(Paint::Server(_)));
            if server && leaf {
                let Some(Paint::Server(id)) = &current else { unreachable!() };
                let id = self.server_copy(t, id, key, cx).unwrap_or_else(|| id.clone());
                let _ = write!(a, r#" {key}="url(#{})""#, esc(&id));
            } else if listed(key) && !server {
                let _ = write!(a, r#" {key}="{}""#, paint_attr(current.as_ref().unwrap_or(&Paint::None)));
            }
        }
        for (key, attr) in [
            ("fillOpacity", "fill-opacity"),
            ("strokeOpacity", "stroke-opacity"),
            ("strokeWidth", "stroke-width"),
            ("strokeDashoffset", "stroke-dashoffset"),
            ("strokeMiterlimit", "stroke-miterlimit"),
        ] {
            if listed(key) {
                if let Some(v) = p.get(key).and_then(length) {
                    let _ = write!(a, r#" {attr}="{}""#, esc(&v));
                }
            }
        }
        if listed("fillRule") {
            let r = p.get("fillRule").and_then(Value::as_i64).unwrap_or(1);
            let _ = write!(a, r#" fill-rule="{}""#, if r == 0 { "evenodd" } else { "nonzero" });
        }
        if listed("strokeLinecap") {
            let v = ["butt", "round", "square"].get(p.get("strokeLinecap").and_then(Value::as_i64).unwrap_or(0) as usize).copied().unwrap_or("butt");
            let _ = write!(a, r#" stroke-linecap="{v}""#);
        }
        if listed("strokeLinejoin") {
            let v = ["miter", "round", "bevel"].get(p.get("strokeLinejoin").and_then(Value::as_i64).unwrap_or(0) as usize).copied().unwrap_or("miter");
            let _ = write!(a, r#" stroke-linejoin="{v}""#);
        }
        if listed("strokeDasharray") {
            let dashes: Vec<String> = match p.get("strokeDasharray") {
                Some(Value::Array(d)) => d.iter().filter_map(length).collect(),
                Some(v) => length(v).into_iter().collect(),
                None => vec![],
            };
            let v = if dashes.is_empty() { "none".to_string() } else { dashes.join(",") };
            let _ = write!(a, r#" stroke-dasharray="{}""#, esc(&v));
        }
        a
    }

    fn markers(p: &Value) -> String {
        let mut a = String::new();
        for (k, attr) in [("markerStart", "marker-start"), ("markerMid", "marker-mid"), ("markerEnd", "marker-end")] {
            if let Some(id) = p.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                let _ = write!(a, r#" {attr}="url(#{})""#, esc(id));
            }
        }
        a
    }

    fn group(&mut self, n: &'a ViewNode, p: &Value, kids: &'a [ViewNode], cx: &Ctx) {
        let t = tag(n);
        let (cx, closing) = self.group_open(n, p, cx);
        for k in kids {
            self.node(k, t, &cx);
        }
        self.out.push_str(closing);
    }

    /// A group's opening (its wrapper, attributes and context for its children) and closing tags.
    #[inline(never)]
    fn group_open(&mut self, n: &ViewNode, p: &Value, cx: &Ctx) -> (Ctx, &'static str) {
        let t = tag(n);
        let mut cx = cx.clone();
        cx.font = cx.font.with(p);
        if let Some(acc) = cx.clip {
            // SVG clip paths take no groups: flatten.
            cx.clip = Some(mul(acc, matrix(p.get("matrix")).unwrap_or(IDENTITY)));
            let _ = self.presentation(t, p, &mut cx, false);
            return (cx, "");
        }
        let wrapped = self.open_owner(n, p, &cx, 'h');
        let common = self.common(p, &cx, wrapped);
        let pres = self.presentation(t, p, &mut cx, false);
        let font = text_style(p);
        let _ = write!(self.out, "<g{common}{pres}{font}>");
        if let (Some(ctm), Some(m)) = (cx.ctm, matrix(p.get("matrix"))) {
            cx.ctm = Some(mul(ctm, m));
        }
        (cx, if wrapped { "</g></g>" } else { "</g>" })
    }

    /// The geometry attributes of a basic shape.
    fn geometry(comp: &str, p: &Value) -> (&'static str, String) {
        let keys: &[&str] = match comp {
            "RNSVGRect" => &["x", "y", "width", "height", "rx", "ry"],
            "RNSVGCircle" => &["cx", "cy", "r"],
            "RNSVGEllipse" => &["cx", "cy", "rx", "ry"],
            "RNSVGLine" => &["x1", "y1", "x2", "y2"],
            _ => &[],
        };
        let mut a = String::new();
        for k in keys {
            if let Some(v) = p.get(*k).and_then(length) {
                // A zero rx / ry on iOS is "not rounded" on that axis only when both are zero; SVG takes the other.
                let _ = write!(a, r#" {k}="{}""#, esc(&v));
            }
        }
        let name = match comp {
            "RNSVGRect" => "rect",
            "RNSVGCircle" => "circle",
            "RNSVGEllipse" => "ellipse",
            "RNSVGLine" => "line",
            _ => {
                let d = p.get("d").and_then(Value::as_str).unwrap_or("");
                let _ = write!(a, r#" d="{}""#, esc(d));
                "path"
            }
        };
        (name, a)
    }

    fn shape(&mut self, n: &'a ViewNode, comp: &str, p: &Value, cx: &Ctx) {
        let t = tag(n);
        let mut cx = cx.clone();
        let wrapped = self.open_owner(n, p, &cx, 'h');
        let common = self.common(p, &cx, wrapped);
        let pres = self.presentation(t, p, &mut cx, true);
        let (name, geom) = Self::geometry(comp, p);
        let markers = if cx.clip.is_some() { String::new() } else { Self::markers(p) };
        let non_scaling = p.get("vectorEffect").and_then(Value::as_i64).is_some_and(|v| v == 1 || v == 2) && self.mode == Mode::Render && cx.clip.is_none();
        let emulated = non_scaling && self.non_scaling(p, &cx, name, &geom, &common, &pres, &markers);
        if !emulated {
            let markers = if wrapped { "" } else { markers.as_str() };
            let _ = write!(self.out, "<{name}{common}{pres}{markers}{geom}/>");
        }
        if wrapped {
            if !markers.is_empty() {
                // The markers' geometry, on its own (the copy itself is skipped by its id).
                let clip = p.get("clipPath").and_then(Value::as_str).filter(|s| !s.is_empty()).map(|id| format!(r#" clip-path="url(#{})""#, esc(id))).unwrap_or_default();
                // Painted nothing itself (stroke-width stays: markerUnits="strokeWidth" scales by it).
                let bare = strip_attr(&strip_attr(&pres, "fill"), "stroke");
                let _ = write!(self.out, r#"<g id="{OWNER}m{t}"{clip}><{name} id="{OWNER}c{t}"{bare} fill="none" stroke="none"{markers}{geom}/></g>"#);
            }
            self.out.push_str("</g>");
        }
    }

    /// `vectorEffect="non-scaling-stroke"`: the path in the view's coordinates (`RNSVGRenderable` transforms it by
    /// the CTM and strokes there). False when the CTM is unknown (inside definitions) or singular.
    #[allow(clippy::too_many_arguments)]
    fn non_scaling(&mut self, p: &Value, cx: &Ctx, name: &str, geom: &str, common: &str, pres: &str, markers: &str) -> bool {
        let Some(parent) = cx.ctm else { return false };
        let m = matrix(p.get("matrix")).unwrap_or(IDENTITY);
        let ctm = mul(parent, m);
        let (Some(inv_m), Some(inv_p)) = (invert(m), invert(parent)) else { return false };
        // The local geometry, through usvg (percentages against the same viewport).
        let doc = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}"><{name}{geom} fill="#000"/></svg>"##,
            fmt(cx.viewport.0),
            fmt(cx.viewport.1)
        );
        let Ok(tree) = resvg::usvg::Tree::from_str(&doc, &resvg::usvg::Options::default()) else { return false };
        let Some(resvg::usvg::Node::Path(path)) = tree.root().children().first() else { return false };
        let ts = tiny_skia::Transform::from_row(ctm[0] as f32, ctm[1] as f32, ctm[2] as f32, ctm[3] as f32, ctm[4] as f32, ctm[5] as f32);
        let Some(client) = path.data().clone().transform(ts) else { return false };
        let back = mul(inv_m, inv_p);
        // Effects, clipping and the transform stay on a group in the element's space; the path draws in view space.
        let _ = write!(self.out, "<g{common}><path{pres}{markers} transform=\"{}\" d=\"{}\"/></g>", matrix_attr(back), path_data(&client));
        true
    }

    fn text(&mut self, n: &'a ViewNode, p: &Value, kids: &'a [ViewNode], cx: &Ctx) {
        let t = tag(n);
        let mut cx = cx.clone();
        let wrapped = if cx.clip.is_none() { self.open_owner(n, p, &cx, 'h') } else { false };
        let common = self.common(p, &cx, wrapped);
        cx.font = cx.font.with(p);
        let content = self.text_attrs(t, t, p, &mut cx);
        let _ = write!(self.out, "<text{common}{content}>");
        for k in kids {
            self.text_child(k, t, t, &cx);
        }
        self.out.push_str("</text>");
        if wrapped {
            self.out.push_str("</g>");
        }
    }

    /// Positions, font and paint of a text element (`Text`, `TSpan`, `TextPath`).
    fn text_attrs(&mut self, t: u64, text: u64, p: &Value, cx: &mut Ctx) -> String {
        let mut a = String::new();
        for k in ["x", "y", "dx", "dy", "rotate"] {
            let list: Vec<String> = match p.get(k) {
                Some(Value::Array(v)) => v.iter().filter_map(length).collect(),
                Some(v) => length(v).into_iter().collect(),
                None => vec![],
            };
            if !list.is_empty() {
                let _ = write!(a, r#" {k}="{}""#, esc(&list.join(" ")));
            }
        }
        for (k, attr) in [("inlineSize", "inline-size"), ("textLength", "textLength"), ("baselineShift", "baseline-shift")] {
            if let Some(v) = p.get(k).and_then(length) {
                let _ = write!(a, r#" {attr}="{}""#, esc(&v));
            }
        }
        for (k, attr) in [("lengthAdjust", "lengthAdjust"), ("alignmentBaseline", "alignment-baseline")] {
            if let Some(v) = p.get(k).and_then(Value::as_str).filter(|v| !v.is_empty()) {
                let _ = write!(a, r#" {attr}="{}""#, esc(v));
            }
        }
        let key = FontKey { family: cx.font.family.clone(), weight: cx.font.weight, italic: cx.font.italic, size_q: (cx.font.size * 4.0).round() as u32 };
        let i = match self.fonts.iter().position(|k| *k == key) {
            Some(i) => i,
            None => {
                self.fonts.push(key);
                self.fonts.len() - 1
            }
        };
        let _ = write!(a, r#" font-family="{FONT_FAMILY}{i}" font-size="{}" font-weight="normal" font-style="normal""#, fmt(cx.font.size));
        a.push_str(&text_style(p));
        let pres = self.presentation(t, p, cx, true);
        if self.mode == Mode::Hit {
            // Each text element's glyphs carry its code (the fill is not drawn).
            self.codes.push(t);
            let code = self.codes.len() as u32;
            let pres = strip_attr(&pres, "fill");
            let _ = write!(a, r##"{pres} fill="#{code:06x}""##);
            if t != text {
                self.info.text_of.insert(t, text);
            }
        } else {
            a.push_str(&pres);
        }
        a
    }

    fn text_child(&mut self, n: &'a ViewNode, parent: u64, text: u64, cx: &Ctx) {
        let Some((comp, p, kids)) = props(n) else { return };
        let t = tag(n);
        self.info.parent.insert(t, parent);
        self.info.component.insert(t, comp.to_string());
        if p.get("responsible").and_then(Value::as_bool) == Some(true) {
            self.info.responsible.insert(t);
        }
        let mut cx = cx.clone();
        cx.font = cx.font.with(p);
        let name = match comp {
            "RNSVGTSpan" => "tspan",
            "RNSVGTextPath" => "textPath",
            // Text inside text, or a group: its content continues the text.
            "RNSVGText" | "RNSVGGroup" => "tspan",
            _ => return,
        };
        let mut a = String::new();
        if let Some(id) = p.get("name").and_then(Value::as_str) {
            let _ = write!(a, r#" id="{}""#, esc(id));
        }
        if comp == "RNSVGTextPath" {
            if let Some(href) = p.get("href").and_then(Value::as_str) {
                let _ = write!(a, r##" href="#{}""##, esc(href));
            }
            if let Some(v) = p.get("startOffset").and_then(length) {
                let _ = write!(a, r#" startOffset="{}""#, esc(&v));
            }
            for k in ["side", "method", "spacing"] {
                if let Some(v) = p.get(k).and_then(Value::as_str).filter(|v| !v.is_empty()) {
                    let _ = write!(a, r#" {k}="{}""#, esc(v));
                }
            }
        }
        let attrs = self.text_attrs(t, text, p, &mut cx);
        let _ = write!(self.out, "<{name}{a}{attrs}>");
        if let Some(content) = p.get("content").and_then(Value::as_str) {
            self.out.push_str(&esc(content));
        }
        for k in kids {
            self.text_child(k, t, text, &cx);
        }
        let _ = write!(self.out, "</{name}>");
    }

    fn image(&mut self, n: &'a ViewNode, p: &Value, cx: &Ctx) {
        // `RNSVGImage` draws (and hits) nothing until its image is in; an unset or zero size is the image's pixel size.
        let Some(img) = p.get("__simcoreImage") else { return };
        let Some(path) = img.get("path").and_then(Value::as_str) else { return };
        let wrapped = self.open_owner(n, p, cx, 'h');
        let common = self.common(p, cx, wrapped);
        let mut a = String::new();
        for k in ["x", "y"] {
            if let Some(v) = p.get(k).and_then(length) {
                let _ = write!(a, r#" {k}="{}""#, esc(&v));
            }
        }
        for k in ["width", "height"] {
            let natural = number(img, k);
            let v = p.get(k).filter(|v| resolve(v, 1.0, 1.0).is_some_and(|x| x != 0.0)).and_then(length).or(natural.map(fmt));
            if let Some(v) = v {
                let _ = write!(a, r#" {k}="{}""#, esc(&v));
            }
        }
        if self.mode == Mode::Hit {
            let _ = write!(self.out, r#"<rect{common}{a} fill="none"/>"#);
        } else {
            self.images.push(path.to_string());
            let _ = write!(self.out, r#"<image{common}{a} preserveAspectRatio="{}" href="{IMAGE_HREF}{}"/>"#, aspect(p), self.images.len() - 1);
        }
        if wrapped {
            self.out.push_str("</g>");
        }
    }

    fn use_(&mut self, n: &'a ViewNode, p: &Value, cx: &Ctx) {
        let t = tag(n);
        let mut cx = cx.clone();
        let wrapped = self.open_owner(n, p, &cx, 'u');
        let common = self.common(p, &cx, wrapped);
        let pres = self.presentation(t, p, &mut cx, false);
        let mut a = String::new();
        if let Some(href) = p.get("href").and_then(Value::as_str) {
            let _ = write!(a, r##" href="#{}""##, esc(href));
        }
        for k in ["x", "y", "width", "height"] {
            if let Some(v) = p.get(k).filter(|v| !(matches!(k, "width" | "height") && resolve(v, 1.0, 1.0) == Some(0.0))).and_then(length) {
                let _ = write!(a, r#" {k}="{}""#, esc(&v));
            }
        }
        let _ = write!(self.out, "<use{common}{pres}{a}/>");
        if wrapped {
            self.out.push_str("</g>");
        }
    }

    /// Symbol, Mask, Pattern, Marker: definitions with their own attributes and children.
    fn container(&mut self, n: &'a ViewNode, name: &str, p: &Value, kids: &'a [ViewNode], cx: &Ctx, keys: &[&str]) {
        let t = tag(n);
        let mut a = String::new();
        if let Some(id) = p.get("name").and_then(Value::as_str) {
            let _ = write!(a, r#" id="{}""#, esc(id));
        }
        for k in keys {
            match *k {
                "viewBox" => {
                    if let Some(vb) = viewbox(p) {
                        let _ = write!(a, r#" viewBox="{} {} {} {}" preserveAspectRatio="{}""#, fmt(vb[0]), fmt(vb[1]), fmt(vb[2]), fmt(vb[3]), aspect(p));
                    }
                }
                "maskUnits" | "maskContentUnits" | "patternUnits" | "patternContentUnits" => {
                    if let Some(u) = p.get(*k).and_then(Value::as_i64) {
                        let _ = write!(a, r#" {k}="{}""#, if u == 1 { "userSpaceOnUse" } else { "objectBoundingBox" });
                    }
                }
                "maskType" => {
                    let alpha = p.get(*k).and_then(Value::as_i64) == Some(1);
                    let _ = write!(a, r#" mask-type="{}""#, if alpha { "alpha" } else { "luminance" });
                }
                "patternTransform" => {
                    if let Some(m) = matrix(p.get(*k)) {
                        let _ = write!(a, r#" patternTransform="{}""#, matrix_attr(m));
                    }
                }
                _ => {
                    if let Some(v) = p.get(*k).and_then(length) {
                        let _ = write!(a, r#" {k}="{}""#, esc(&v));
                    }
                }
            }
        }
        let mut dcx = Ctx { defs: true, clip: None, ctm: None, ..cx.clone() };
        dcx.font = dcx.font.with(p);
        let pres = self.presentation(t, p, &mut dcx, false);
        let _ = write!(self.out, "<{name}{a}{pres}>");
        for k in kids {
            self.node(k, t, &dcx);
        }
        let _ = write!(self.out, "</{name}>");
    }

    fn clip_path(&mut self, n: &'a ViewNode, p: &Value, kids: &'a [ViewNode], cx: &Ctx) {
        let t = tag(n);
        let mut a = String::new();
        if let Some(id) = p.get("name").and_then(Value::as_str) {
            let _ = write!(a, r#" id="{}""#, esc(id));
        }
        // `RNSVGClipPath` clips with its own rule (its children's inherit it).
        if let Some(r) = p.get("clipRule").and_then(Value::as_i64) {
            let _ = write!(a, r#" clip-rule="{}""#, if r == 0 { "evenodd" } else { "nonzero" });
        }
        if let Some(id) = p.get("clipPath").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            let _ = write!(a, r#" clip-path="url(#{})""#, esc(id));
        }
        let mut dcx = Ctx { defs: true, clip: Some(IDENTITY), ctm: None, ..cx.clone() };
        dcx.font = dcx.font.with(p);
        let _ = write!(self.out, "<clipPath{a}>");
        for k in kids {
            self.node(k, t, &dcx);
        }
        self.out.push_str("</clipPath>");
    }

    fn stops(p: &Value) -> String {
        let mut s = String::new();
        let g = p.get("gradient").and_then(Value::as_array).cloned().unwrap_or_default();
        for pair in g.chunks(2) {
            let (Some(offset), Some((c, a))) = (pair.first().and_then(Value::as_f64), pair.get(1).and_then(argb)) else { continue };
            let _ = write!(s, r#"<stop offset="{}" stop-color="{c}" stop-opacity="{}"/>"#, fmt(offset.clamp(0.0, 1.0)), fmt(a));
        }
        s
    }

    /// The definition as SVG has it (used where no per-element copy is made: definitions, clip paths, markers).
    fn gradient(&mut self, n: &'a ViewNode, comp: &str, p: &Value) {
        let _ = n;
        let Some(id) = p.get("name").and_then(Value::as_str) else { return };
        let units = if p.get("gradientUnits").and_then(Value::as_i64) == Some(1) { "userSpaceOnUse" } else { "objectBoundingBox" };
        let mut a = format!(r#" id="{}" gradientUnits="{units}""#, esc(id));
        let radial = comp == "RNSVGRadialGradient";
        let keys: &[&str] = if radial { &["cx", "cy", "fx", "fy"] } else { &["x1", "y1", "x2", "y2"] };
        for k in keys {
            if let Some(v) = p.get(*k).and_then(length) {
                let _ = write!(a, r#" {k}="{}""#, esc(&v));
            }
        }
        if radial {
            if let Some(v) = p.get("rx").and_then(length) {
                let _ = write!(a, r#" r="{}""#, esc(&v));
            }
        }
        if let Some(m) = matrix(p.get("gradientTransform")) {
            let _ = write!(a, r#" gradientTransform="{}""#, matrix_attr(m));
        }
        let tag = if radial { "radialGradient" } else { "linearGradient" };
        let _ = write!(self.out, "<{tag}{a}>{}</{tag}>", Self::stops(p));
    }

    /// A copy of paint server `id` for element `t`'s `key` (fill / stroke), painted as `RNSVGPainter` does with the
    /// element's bounds. `None`: no geometry for it (definitions, first pass) or no such server.
    fn server_copy(&mut self, t: u64, id: &str, key: &str, cx: &Ctx) -> Option<String> {
        if self.mode != Mode::Render || cx.defs {
            return None;
        }
        let def = *self.defs.get(id)?;
        let g = (self.geom?)(t)?;
        let (comp, p, kids) = props(def)?;
        let copy = format!("{OWNER}p{t}{}", &key[..1]);
        if !self.copied.insert(copy.clone()) {
            return Some(copy);
        }
        let bbox_units = |k: &str| p.get(k).and_then(Value::as_i64) != Some(1);
        let [bx, by, bw, bh] = g.bounds;
        let (uw, uh) = self.user_size;
        // `getVal`: in objectBoundingBox units a plain number is a fraction of the box.
        let val = |k: &str, rel: f64, bbox: bool| -> f64 {
            let Some(v) = p.get(k) else { return 0.0 };
            let x = resolve(v, rel, cx.font.size).unwrap_or(0.0);
            let plain = v.is_number() || v.as_str().is_some_and(|s| s.trim().parse::<f64>().is_ok());
            if bbox && plain { x * rel } else { x }
        };
        let mut s = String::new();
        match comp {
            "RNSVGLinearGradient" => {
                let bbox = bbox_units("gradientUnits");
                let (w, h, ox, oy) = if bbox { (bw, bh, bx, by) } else { (uw, uh, 0.0, 0.0) };
                let t = matrix(p.get("gradientTransform")).unwrap_or(IDENTITY);
                let _ = write!(
                    s,
                    r#"<linearGradient id="{copy}" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}" gradientTransform="{}">{}</linearGradient>"#,
                    fmt(val("x1", w, bbox) + ox),
                    fmt(val("y1", h, bbox) + oy),
                    fmt(val("x2", w, bbox) + ox),
                    fmt(val("y2", h, bbox) + oy),
                    matrix_attr(t),
                    Self::stops(p)
                );
            }
            "RNSVGRadialGradient" => {
                let bbox = bbox_units("gradientUnits");
                let (w, h, ox, oy) = if bbox { (bw, bh, bx, by) } else { (uw, uh, 0.0, 0.0) };
                let (mut rx, mut ry) = (val("rx", w, bbox), val("ry", h, bbox));
                let mut stops = Self::stops(p);
                if rx <= 0.0 || ry <= 0.0 {
                    // A zero radius paints the last stop's colour.
                    (rx, ry) = (w, h);
                    let g = p.get("gradient").and_then(Value::as_array).cloned().unwrap_or_default();
                    if let Some((c, a)) = g.last().and_then(argb) {
                        stops = format!(r#"<stop offset="0" stop-color="{c}" stop-opacity="{0}"/><stop offset="1" stop-color="{c}" stop-opacity="{0}"/>"#, fmt(a));
                    }
                }
                if rx <= 0.0 || ry <= 0.0 {
                    return None;
                }
                let ratio = ry / rx;
                let t = matrix(p.get("gradientTransform")).unwrap_or(IDENTITY);
                let m = mul([1.0, 0.0, 0.0, ratio, 0.0, 0.0], t);
                let _ = write!(
                    s,
                    r#"<radialGradient id="{copy}" gradientUnits="userSpaceOnUse" cx="{}" cy="{}" fx="{}" fy="{}" r="{}" gradientTransform="{}">{stops}</radialGradient>"#,
                    fmt(val("cx", w, bbox) + ox),
                    fmt((val("cy", h, bbox) + oy) / ratio),
                    fmt(val("fx", w, bbox) + ox),
                    fmt((val("fy", h, bbox) + oy) / ratio),
                    fmt(rx),
                    matrix_attr(m),
                );
            }
            "RNSVGPattern" => {
                let bbox = bbox_units("patternUnits");
                let (w, h) = if bbox { (bw, bh) } else { (uw, uh) };
                let (x, y, pw, ph) = (val("x", w, bbox), val("y", h, bbox), val("width", w, bbox), val("height", h, bbox));
                // The cell is drawn at whole device pixels, its size rounded (CGPattern's constant spacing; resvg
                // rounds too): drop the bounding box's float noise so a size of exactly half a pixel rounds up.
                let snap = |v: f64| (v * 1000.0).round() / 1000.0;
                let (pw, ph) = (snap(pw), snap(ph));
                if pw <= 0.0 || ph <= 0.0 {
                    return None;
                }
                // Tiles anchored to the Svg's user space (CGPattern's matrix is the viewBox transform), unrotated.
                let to_element = invert(g.to_user)?;
                // Content: the pattern's viewBox into the tile, then objectBoundingBox content units; SVG offsets
                // content by the tile origin, CGPattern does not.
                let mut content = [1.0, 0.0, 0.0, 1.0, -x, -y];
                if let Some(vb) = viewbox(p) {
                    let align = p.get("align").and_then(Value::as_str).unwrap_or("xMidYMid");
                    let slice = p.get("meetOrSlice").and_then(Value::as_i64) == Some(1);
                    content = mul(content, viewbox_transform(vb, [x, y, pw, ph], align, slice));
                }
                if bbox_units("patternContentUnits") && p.get("patternContentUnits").is_some() {
                    content = mul(content, [bw, 0.0, 0.0, bh, 0.0, 0.0]);
                }
                // `patternTransform` does not move the tiles: the pattern draws its content through it, as any group
                // draws through its `matrix` (`RNSVGRenderable renderTo:`), clipped to each tile.
                if let Some(m) = matrix(p.get("matrix")).or_else(|| matrix(p.get("patternTransform"))) {
                    content = mul(content, m);
                }
                let _ = write!(
                    s,
                    r#"<pattern id="{copy}" patternUnits="userSpaceOnUse" patternContentUnits="userSpaceOnUse" x="{}" y="{}" width="{}" height="{}" patternTransform="{}"><g transform="{}">"#,
                    fmt(x),
                    fmt(y),
                    fmt(pw),
                    fmt(ph),
                    matrix_attr(to_element),
                    matrix_attr(content)
                );
                let saved = std::mem::take(&mut self.out);
                let dcx = Ctx { defs: true, clip: None, ctm: None, fill: None, stroke: None, ..cx.clone() };
                let pt = tag(def);
                for k in kids {
                    self.node(k, pt, &dcx);
                }
                let body = std::mem::replace(&mut self.out, saved);
                s.push_str(&body);
                s.push_str("</g></pattern>");
            }
            _ => return None,
        }
        self.servers.push_str(&s);
        Some(copy)
    }

    fn filter(&mut self, p: &Value, kids: &'a [ViewNode]) {
        let Some(id) = p.get("name").and_then(Value::as_str) else { return };
        let mut a = format!(r#" id="{}""#, esc(id));
        for k in ["x", "y", "width", "height"] {
            if let Some(v) = p.get(k).and_then(length) {
                let _ = write!(a, r#" {k}="{}""#, esc(&v));
            }
        }
        for k in ["filterUnits", "primitiveUnits"] {
            let v = match p.get(k) {
                Some(Value::String(s)) => Some(s.clone()),
                Some(Value::Number(n)) => Some(if n.as_i64() == Some(1) { "userSpaceOnUse" } else { "objectBoundingBox" }.to_string()),
                _ => None,
            };
            if let Some(v) = v {
                let _ = write!(a, r#" {k}="{}""#, esc(&v));
            }
        }
        let _ = write!(self.out, "<filter{a}>");
        for k in kids {
            self.primitive(k);
        }
        self.out.push_str("</filter>");
    }

    fn primitive(&mut self, n: &ViewNode) {
        let Some((comp, p, _)) = props(n) else { return };
        let mut a = String::new();
        for k in ["x", "y", "width", "height"] {
            if let Some(v) = p.get(k).and_then(length) {
                let _ = write!(a, r#" {k}="{}""#, esc(&v));
            }
        }
        let mut s = |k: &str, attr: &str| {
            if let Some(v) = p.get(k).and_then(|v| v.as_str().map(str::to_owned).or_else(|| length(v))).filter(|v| !v.is_empty()) {
                let _ = write!(a, r#" {attr}="{}""#, esc(&v));
            }
        };
        s("result", "result");
        s("in1", "in");
        s("in2", "in2");
        let name = match comp {
            "RNSVGFeGaussianBlur" => {
                let (x, y) = (number(p, "stdDeviationX").unwrap_or(0.0), number(p, "stdDeviationY"));
                let _ = write!(a, r#" stdDeviation="{} {}""#, fmt(x), fmt(y.unwrap_or(x)));
                if let Some(e) = p.get("edgeMode").and_then(Value::as_str) {
                    let _ = write!(a, r#" edgeMode="{}""#, esc(e));
                }
                "feGaussianBlur"
            }
            "RNSVGFeOffset" => {
                for k in ["dx", "dy"] {
                    if let Some(v) = p.get(k).and_then(length) {
                        let _ = write!(a, r#" {k}="{}""#, esc(&v));
                    }
                }
                "feOffset"
            }
            "RNSVGFeFlood" => {
                match paint(p.get("floodColor")) {
                    Paint::Color(c, al) => {
                        let o = number(p, "floodOpacity").unwrap_or(1.0) * al;
                        let _ = write!(a, r#" flood-color="{c}" flood-opacity="{}""#, fmt(o));
                    }
                    Paint::Current => {
                        let _ = write!(a, r#" flood-color="currentColor" flood-opacity="{}""#, fmt(number(p, "floodOpacity").unwrap_or(1.0)));
                    }
                    _ => {
                        let _ = write!(a, r#" flood-opacity="{}""#, fmt(number(p, "floodOpacity").unwrap_or(1.0)));
                    }
                }
                "feFlood"
            }
            "RNSVGFeComposite" => {
                if let Some(op) = p.get("operator1").and_then(Value::as_str) {
                    let _ = write!(a, r#" operator="{}""#, esc(op));
                }
                for k in ["k1", "k2", "k3", "k4"] {
                    if let Some(v) = number(p, k) {
                        let _ = write!(a, r#" {k}="{}""#, fmt(v));
                    }
                }
                "feComposite"
            }
            "RNSVGFeColorMatrix" => {
                if let Some(t) = p.get("type").and_then(Value::as_str) {
                    let _ = write!(a, r#" type="{}""#, esc(t));
                }
                let values: Vec<String> = p.get("values").and_then(Value::as_array).map(|v| v.iter().filter_map(length).collect()).unwrap_or_default();
                if !values.is_empty() {
                    let _ = write!(a, r#" values="{}""#, esc(&values.join(" ")));
                }
                "feColorMatrix"
            }
            "RNSVGFeBlend" => {
                if let Some(m) = p.get("mode").and_then(Value::as_str) {
                    let _ = write!(a, r#" mode="{}""#, esc(m));
                }
                "feBlend"
            }
            "RNSVGFeMerge" => {
                let _ = write!(self.out, "<feMerge{a}>");
                for node in p.get("nodes").and_then(Value::as_array).into_iter().flatten() {
                    match node.as_str().filter(|s| !s.is_empty()) {
                        Some(i) => {
                            let _ = write!(self.out, r#"<feMergeNode in="{}"/>"#, esc(i));
                        }
                        None => self.out.push_str("<feMergeNode/>"),
                    }
                }
                self.out.push_str("</feMerge>");
                return;
            }
            _ => return,
        };
        let _ = write!(self.out, "<{name}{a}/>");
    }

    fn foreign_object(&mut self, n: &'a ViewNode, p: &Value, kids: &'a [ViewNode], cx: &Ctx) {
        if self.mode == Mode::Hit || cx.clip.is_some() {
            // ponytail: touches inside a ForeignObject reach the Svg, not its React Native children.
            return;
        }
        let (vw, vh) = cx.viewport;
        let w = p.get("width").and_then(|v| resolve(v, vw, cx.font.size)).unwrap_or(0.0);
        let h = p.get("height").and_then(|v| resolve(v, vh, cx.font.size)).unwrap_or(0.0);
        let common = self.common(p, cx, false);
        let (x, y) = (p.get("x").and_then(|v| resolve(v, vw, cx.font.size)).unwrap_or(0.0), p.get("y").and_then(|v| resolve(v, vh, cx.font.size)).unwrap_or(0.0));
        let _ = n;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        self.foreign.push(Foreign { children: kids, width: w, height: h });
        let _ = write!(
            self.out,
            r#"<g{common}><image x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="none" href="{FOREIGN_HREF}{}"/></g>"#,
            fmt(x),
            fmt(y),
            fmt(w),
            fmt(h),
            self.foreign.len() - 1
        );
    }

    /// An `<Svg>` inside an `<Svg>`: its own viewport at the origin, `bbWidth` x `bbHeight`.
    fn nested_svg(&mut self, n: &'a ViewNode, p: &Value, kids: &'a [ViewNode], cx: &Ctx) {
        let t = tag(n);
        self.info.responsible.insert(t);
        let (vw, vh) = cx.viewport;
        let w = p.get("bbWidth").and_then(|v| resolve(v, vw, cx.font.size)).or_else(|| number(p, "width")).unwrap_or(vw);
        let h = p.get("bbHeight").and_then(|v| resolve(v, vh, cx.font.size)).or_else(|| number(p, "height")).unwrap_or(vh);
        let wrapped = self.open_owner(n, p, cx, 'h');
        let vb = viewbox(p);
        let mut a = format!(r#" width="{}" height="{}""#, fmt(w), fmt(h));
        if let Some(vb) = vb {
            let _ = write!(a, r#" viewBox="{} {} {} {}" preserveAspectRatio="{}""#, fmt(vb[0]), fmt(vb[1]), fmt(vb[2]), fmt(vb[3]), aspect(p));
        }
        if let Some((c, al)) = p.get("color").and_then(argb) {
            let _ = write!(a, r#" color="{}""#, paint_attr(&Paint::Color(c, al)));
        }
        let _ = write!(self.out, "<svg{a}>");
        if wrapped {
            // The nested view answers touches anywhere in its bounds.
            let _ = write!(self.out, r#"<rect width="{}" height="{}" fill="none"/>"#, fmt(vb.map_or(w, |v| v[2])), fmt(vb.map_or(h, |v| v[3])));
        }
        let mut ncx = cx.clone();
        ncx.viewport = vb.map_or((w, h), |v| (v[2], v[3]));
        if let (Some(ctm), Some(vb)) = (cx.ctm, vb) {
            let align = p.get("align").and_then(Value::as_str).unwrap_or("xMidYMid");
            ncx.ctm = Some(mul(ctm, viewbox_transform(vb, [0.0, 0.0, w, h], align, p.get("meetOrSlice").and_then(Value::as_i64) == Some(1))));
        }
        for k in kids {
            self.node(k, t, &ncx);
        }
        self.out.push_str("</svg>");
        if wrapped {
            self.out.push_str("</g>");
        }
    }
}

/// Font properties SVG inherits on its own (`font` object keys besides the ones baked into the instance).
fn text_style(p: &Value) -> String {
    let Some(f) = p.get("font").filter(|f| f.is_object()) else { return String::new() };
    let mut a = String::new();
    for (k, attr) in [
        ("textAnchor", "text-anchor"),
        ("letterSpacing", "letter-spacing"),
        ("wordSpacing", "word-spacing"),
        ("textDecoration", "text-decoration"),
        ("kerning", "kerning"),
        ("fontFeatureSettings", "font-feature-settings"),
        ("fontVariantLigatures", "font-variant-ligatures"),
        ("fontVariant", "font-variant"),
    ] {
        if let Some(v) = f.get(k).and_then(length) {
            // `kerning="0"` turns kerning off, as `font-kerning: none`.
            if k == "kerning" {
                if resolve(&Value::String(v.clone()), 1.0, 1.0) == Some(0.0) {
                    a.push_str(r#" font-kerning="none""#);
                }
                continue;
            }
            let _ = write!(a, r#" {attr}="{}""#, esc(&v));
        }
    }
    a
}

/// `attrs` without attribute `name` (one `name="…"` occurrence).
fn strip_attr(attrs: &str, name: &str) -> String {
    let needle = format!(" {name}=\"");
    match attrs.find(&needle) {
        Some(i) => {
            let rest = &attrs[i + needle.len()..];
            let end = rest.find('"').map_or(attrs.len(), |e| i + needle.len() + e + 1);
            format!("{}{}", &attrs[..i], &attrs[end..])
        }
        None => attrs.to_string(),
    }
}

/// A tiny-skia path as SVG path data.
pub(crate) fn path_data(p: &tiny_skia::Path) -> String {
    let mut d = String::new();
    for seg in p.segments() {
        use tiny_skia::PathSegment as S;
        let _ = match seg {
            S::MoveTo(a) => write!(d, "M{} {}", fmt(a.x as f64), fmt(a.y as f64)),
            S::LineTo(a) => write!(d, "L{} {}", fmt(a.x as f64), fmt(a.y as f64)),
            S::QuadTo(a, b) => write!(d, "Q{} {} {} {}", fmt(a.x as f64), fmt(a.y as f64), fmt(b.x as f64), fmt(b.y as f64)),
            S::CubicTo(a, b, c) => write!(d, "C{} {} {} {} {} {}", fmt(a.x as f64), fmt(a.y as f64), fmt(b.x as f64), fmt(b.y as f64), fmt(c.x as f64), fmt(c.y as f64)),
            S::Close => write!(d, "Z"),
        };
    }
    d
}
