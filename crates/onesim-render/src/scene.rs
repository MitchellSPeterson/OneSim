use crate::symbols::SymbolSpec;
use crate::text::{FontSpec, Span};
use onesim_protocol::{
    A11yAction, A11yAdjust, A11yCustom, A11yPair, A11yPoint, A11yRotor, A11yScroll, A11yZoom, Appearance, UiAccessibility, UiFrame, UiNode,
};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

pub use onesim_display::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    #[default]
    None,
    Button,
    Text,
    Image,
    Toggle,
    TextField,
    Stepper,
    Slider,
    /// Software keyboard key (chrome).
    Key,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::None => "none",
            Role::Button => "button",
            Role::Text => "text",
            Role::Image => "image",
            Role::Toggle => "toggle",
            Role::TextField => "textfield",
            Role::Stepper => "stepper",
            Role::Slider => "slider",
            Role::Key => "key",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    pub text: String,
    pub font: FontSpec,
    pub color: Color,
    pub strike: bool,
    /// Horizontal shift of the text inside its bounds (scrolled text fields).
    pub offset_x: f32,
    /// Styled runs of a concatenated or nested `Text` (then `text` is their concatenation); empty otherwise.
    pub spans: Vec<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub color: Color,
    pub radius: f64,
    pub dx: f64,
    pub dy: f64,
}

/// Hand-drawn vector glyphs (icons) painted inside a node's bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Chevron,
    BackChevron,
    Minus,
    Plus,
    Wifi,
    /// Android status-bar wifi (two stroked arcs over a dot), drawn in a 16x11.8 dp box.
    AndroidWifi,
    SignalDots,
    Battery,
    /// iOS 27 status bar icons: thicker wifi arcs, a solid battery with a round nub.
    Wifi27,
    Battery27,
    SignalDots27,
    /// iPhone Duo status column: battery as a green ring (open at the bottom, bolt in a gap at the top)
    /// and the four signal dots on an arc below it.
    BatteryRing,
    DotsArc,
    // Software keyboard icons, drawn by `chrome`.
    Shift,
    ShiftFilled,
    Backspace,
    Return,
    Search,
    Emoji,
    Mic,
    /// Popover arrow (filled triangle) pointing down / up.
    ArrowDown,
    ArrowUp,
    ArrowLeft,
    ArrowRight,
    /// Activity indicator: 8 spokes, the brightest at `step` eighths of a turn clockwise from the top-left one, the
    /// rest fading counter-clockwise behind it. `spins`: the live pass ([`crate::live`]) advances `step` with time.
    Spinner { step: u8, spins: bool },
    /// Large activity indicator / refresh control: thicker spokes.
    SpinnerLarge { step: u8, spins: bool },
    /// Android circular activity indicator in a settled frame.
    AndroidSpinner,
    /// Stroked arc with round caps, centred in the box and touching its edges: degrees clockwise from the top,
    /// stroke width in hundredths of a point (SwiftUI `Gauge`).
    Arc { from: i16, to: i16, width: u16 },
}

/// An SF Symbol painted as an alpha mask in `color`, `size` points, centred in the node's bounds
/// (cropped to them, for scaledToFill).
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolRun {
    pub spec: SymbolSpec,
    pub color: Color,
    pub size: (f64, f64),
}

/// A decoded bitmap drawn into `dest` (points, absolute), clipped to the node's bounds and corner radius.
#[derive(Debug, Clone)]
pub struct ImageRun {
    pub pixmap: std::sync::Arc<tiny_skia::Pixmap>,
    pub dest: Rect,
    /// Clockwise rotation in degrees about the centre of `dest`.
    pub rotation: f32,
    /// 0 nearest, 1 bilinear, 2 bicubic.
    pub filter: u8,
    /// Animated GIF / WebP playing in this view: the live pass ([`crate::live`]) swaps `pixmap` for the frame due.
    pub frames: Option<ImageFrames>,
}

/// The frames an animated [`ImageRun`] plays, and the template tint applied to each.
#[derive(Debug, Clone)]
pub struct ImageFrames {
    /// The file the frames come from: a view whose source changes starts the new animation from its first frame.
    pub source: std::sync::Arc<str>,
    pub animation: std::sync::Arc<crate::image::Animation>,
    pub tint: Option<Color>,
    /// `resizeMode="repeat"`: each frame tiled over this many device pixels.
    pub tile: Option<(u32, u32)>,
    /// Held on the frame it reached (expo-image `stopAnimating`; `autoplay={false}` holds the first).
    pub paused: bool,
}

/// Linear gradient fill over a node's bounds: CSS `angle` (0 = up, 90 = right), evenly spaced stops.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub angle: f32,
    pub stops: Vec<Color>,
    /// Start and end points `[x0, y0, x1, y1]` as fractions of the bounds (CAGradientLayer / expo-linear-gradient), replacing `angle`.
    pub points: Option<[f32; 4]>,
    /// Stop positions 0...1, one per stop (default: evenly spaced).
    pub locations: Option<Vec<f32>>,
}

/// A sheet the user can drag (`Node::sheet`).
#[derive(Debug, Clone, PartialEq)]
pub struct SheetInfo {
    /// Top edge (y, points) of each detent, ascending by detent height, so descending in y.
    pub tops: Vec<f64>,
    /// Index into `tops` the sheet rests at (or is dragged from).
    pub detent: usize,
    /// Current top edge, including a drag in progress.
    pub top: f64,
    /// Guest action that dismisses it; `None` = `interactiveDismissDisabled`.
    pub dismiss: Option<u64>,
    /// `presentationContentInteraction(.scrolls)`: scrollable content scrolls before the sheet resizes, at any detent.
    pub scrolls_first: bool,
}

/// Interaction state of one sheet layer (`Interaction::sheets`, keyed by layer id).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SheetPos {
    pub detent: usize,
    /// Top edge while a finger drags it.
    pub top: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnapAlignment {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScrollInfo {
    pub vertical: bool,
    pub offset: (f64, f64),
    pub max: (f64, f64),
    /// Vertical offset where a large navigation title has fully collapsed into the inline bar.
    /// Scrolling never comes to rest between 0 and this (iOS snaps to expanded or collapsed).
    pub snap: Option<f64>,
    /// Real content size when the layout knows it (React Native); else viewport + `max`.
    pub content: Option<(f64, f64)>,
    /// Page length on the main axis when `.scrollTargetBehavior(.paging)`.
    pub page: Option<f64>,
    /// `.scrollTargetBehavior(.viewAligned)`.
    pub aligned: bool,
    /// Whether overscroll rubber-banding is enabled (`UIScrollView.bounces` / SwiftUI `.scrollBounceBehavior`).
    pub bounces: bool,
    pub bounce_horizontal: bool,
    pub bounce_vertical: bool,
    pub always_bounce_horizontal: bool,
    pub always_bounce_vertical: bool,
    /// Deceleration rate per ms (`0.998` normal, `0.99` fast).
    pub deceleration_rate: f64,
    /// RN `snapToInterval` along main axis.
    pub snap_interval: Option<f64>,
    /// RN `snapToOffsets` explicit stops along main axis.
    pub snap_offsets: Vec<f64>,
    pub snap_alignment: SnapAlignment,
    pub shows_indicators: bool,
    pub clip_disabled: bool,
}

impl Default for ScrollInfo {
    fn default() -> Self {
        Self {
            vertical: true,
            offset: (0.0, 0.0),
            max: (0.0, 0.0),
            snap: None,
            content: None,
            page: None,
            aligned: false,
            bounces: true,
            bounce_horizontal: true,
            bounce_vertical: true,
            always_bounce_horizontal: false,
            always_bounce_vertical: false,
            deceleration_rate: 0.998,
            snap_interval: None,
            snap_offsets: Vec::new(),
            snap_alignment: SnapAlignment::Start,
            shows_indicators: true,
            clip_disabled: false,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Pager {
    pub selected: usize,
    pub actions: Vec<Option<u64>>,
}

/// SwiftUI animation / transition metadata attached to a scene node (protocol section P).
/// Boxed on `Node` so non-animated nodes pay only a null pointer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NodeAnim {
    pub animation: Option<onesim_protocol::AnimationSpec>,
    pub transition: Option<onesim_protocol::TransitionSpec>,
    pub matched: Option<onesim_protocol::MatchedGeometryMod>,
    pub content_transition: onesim_protocol::ContentTransitionKind,
    /// Normalized pivot `[0..1, 0..1]` for presentation insertion/removal scale transforms (popovers/menus).
    pub anchor: Option<[f64; 2]>,
    /// Smoothly materialize/dematerialize glass optical blur & lens during transition.
    pub glass_materialize: bool,
    /// React Native LayoutAnimation: `animation` animates this node's frame, `transition` is the commit's create /
    /// delete effect for every view it inserts or removes (not a per-view `.transition`); `transition.animation` is
    /// the create timing and `removal` the delete timing.
    pub layout: bool,
    pub removal: Option<onesim_protocol::AnimationSpec>,
}

/// Container / morphing metadata carried by a Liquid Glass node (protocol section F).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GlassMeta {
    pub container: Option<(String, f32)>,
    pub union_group: Option<(String, String)>,
    pub effect_id: Option<(String, String)>,
    pub transition: onesim_protocol::GlassTransitionKind,
}

/// Multi-shape metaball Liquid Glass group resolved onto the leader node in paint order.
#[derive(Debug, Clone, PartialEq)]
pub struct GlassUnion {
    /// Additional shapes merged into the leader (`(bounds_pt, radius_pt, tint, opacity, ellipse)`).
    pub members: Vec<(Rect, f64, Option<Color>, f32, bool)>,
    /// Smooth-minimum merge distance in scene points.
    pub spacing: f32,
}

/// Fill configuration for a [`VectorShape`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VectorFill {
    pub color: Color,
    pub eo_fill: bool,
    pub antialiased: bool,
}

/// Evaluation state of content the guest draws for a node's laid-out size: a custom SwiftUI `Shape` whose `path(in:)`
/// runs on the guest, a SwiftUI `Canvas`, or a react-native-skia canvas (kind `skia`, protocol section H). `Evaluated`
/// holds the size the guest drew for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CustomShapeEval {
    Pending,
    Evaluated([f64; 2]),
}

/// Stroke configuration for a [`VectorShape`].
#[derive(Debug, Clone, PartialEq)]
pub struct VectorStroke {
    pub color: Color,
    pub line_width: f64,
    pub line_cap: onesim_protocol::LineCap,
    pub line_join: onesim_protocol::LineJoin,
    pub miter_limit: f64,
    pub dash: Vec<f64>,
    pub dash_phase: f64,
    pub(crate) compose_effect: Option<(onesim_protocol::ComposePathEffect, f32)>,
    pub antialiased: bool,
    pub inset: f64,
}

/// Geometry of a [`VectorShape`], in the node's bounds.
#[derive(Debug, Clone, PartialEq)]
pub enum VectorGeom {
    Ellipse,
    RoundedRect {
        /// `[top_left, top_right, bottom_right, bottom_left]` each `(rx, ry)` in points.
        radii: [(f64, f64); 4],
        continuous: bool,
    },
    Path {
        ops: Vec<onesim_protocol::PathOp>,
        mirror_x: bool,
    },
    /// Resolved after layout flattening from the nearest ancestor's `container_shape`.
    ContainerRelative,
    /// Resolved after layout flattening from the nearest ancestor's `container_shape`.
    Concentric(onesim_protocol::ConcentricCorners),
}

/// Rich vector shape (ellipse, uneven/continuous rounded rect, custom path, styled fill/stroke).
#[derive(Debug, Clone, PartialEq)]
pub struct VectorShape {
    pub geom: VectorGeom,
    pub fill: Option<VectorFill>,
    pub stroke: Option<VectorStroke>,
}

/// Resolved accessibility semantics for one node (protocol section U).
#[derive(Debug, Clone, Default)]
pub struct A11y {
    pub label: Option<String>,
    pub explicit_label: bool,
    pub value: Option<String>,
    pub hint: Option<String>,
    pub identifier: Option<String>,
    pub hidden: Option<bool>,
    pub traits: Vec<String>,
    pub sort: Option<f64>,
    pub heading: Option<u8>,
    pub input_labels: Vec<String>,
    pub children: Option<String>,
    pub actions: Vec<A11yAction>,
    pub custom: Vec<A11yCustom>,
    pub activation: Option<A11yPoint>,
    pub adjustable: Option<A11yAdjust>,
    pub scroll: Option<A11yScroll>,
    pub zoom: Option<A11yZoom>,
    pub focused: bool,
    pub elements: Vec<String>,
    pub pair: Option<A11yPair>,
    pub linked: Option<String>,
    pub direct_touch: bool,
    pub direct_touch_options: Vec<String>,
    pub drag: Option<A11yPoint>,
    pub drop: Option<A11yPoint>,
    pub large_content: bool,
    pub large_label: Option<String>,
    pub scroll_status: Option<String>,
    pub text_content: Option<String>,
    pub ignores_invert: bool,
    pub responds: Option<bool>,
    pub chart: bool,
    pub rotors: Vec<A11yRotor>,
    pub rotor_entry: Option<String>,
    pub technologies: Vec<String>,
    pub default_focus: bool,
    pub suppressed: bool,
}

impl A11y {
    /// Inspection object. `None` when label and value are the only semantics (those stay on `UiNode`).
    pub fn ui(&self) -> Option<UiAccessibility> {
        let extra = self.hint.is_some()
            || self.identifier.is_some()
            || self.hidden.is_some()
            || self.suppressed
            || !self.traits.is_empty()
            || self.sort.is_some()
            || self.heading.is_some()
            || !self.input_labels.is_empty()
            || self.children.is_some()
            || !self.actions.is_empty()
            || !self.custom.is_empty()
            || self.activation.is_some()
            || self.adjustable.is_some()
            || self.scroll.is_some()
            || self.zoom.is_some()
            || self.focused
            || !self.elements.is_empty()
            || self.pair.is_some()
            || self.linked.is_some()
            || self.direct_touch
            || !self.direct_touch_options.is_empty()
            || self.drag.is_some()
            || self.drop.is_some()
            || self.large_content
            || self.large_label.is_some()
            || self.scroll_status.is_some()
            || self.text_content.is_some()
            || self.ignores_invert
            || self.responds.is_some()
            || self.chart
            || !self.rotors.is_empty()
            || self.rotor_entry.is_some()
            || !self.technologies.is_empty()
            || self.default_focus;
        if !extra {
            return None;
        }
        Some(UiAccessibility {
            hint: self.hint.clone(),
            identifier: self.identifier.clone(),
            hidden: self.hidden,
            suppressed: self.suppressed,
            traits: self.traits.clone(),
            sort_priority: self.sort,
            heading: self.heading,
            input_labels: self.input_labels.clone(),
            children: self.children.clone(),
            actions: self.actions.clone(),
            custom: self.custom.clone(),
            elements: self.elements.clone(),
            focused: self.focused,
            text_content_type: self.text_content.clone(),
            scroll_status: self.scroll_status.clone(),
            rotors: self.rotors.clone(),
            chart: self.chart,
            ignores_invert_colors: self.ignores_invert,
            responds: self.responds,
            direct_touch: self.direct_touch,
            direct_touch_options: self.direct_touch_options.clone(),
            linked: self.linked.clone(),
            pair: self.pair.clone(),
            large_content: self.large_content,
            large_label: self.large_label.clone(),
            activation: self.activation.clone(),
            adjustable: self.adjustable.clone(),
            scroll: self.scroll.clone(),
            zoom: self.zoom.clone(),
            rotor_entry: self.rotor_entry.clone(),
            technologies: self.technologies.clone(),
            drag: self.drag.clone(),
            drop: self.drop.clone(),
            default_focus: self.default_focus,
        })
    }
}

/// One positioned element. `bounds` are absolute, in points.
#[derive(Debug, Clone)]
pub struct Node {
    pub id: String,
    pub kind: &'static str,
    pub parent: Option<usize>,
    pub bounds: Rect,
    pub fill: Option<Color>,
    /// Corner radius of `fill`/`stroke`/`shadow` (capsule/circle: a huge value, clamped on draw).
    pub radius: f64,
    /// Stroke centred on the node's outline.
    pub stroke: Option<(Color, f64)>,
    /// Rich vector shape (boxed to keep `Node` small on the stack during layout recursion).
    pub vector: Option<Box<VectorShape>>,
    pub(crate) vector_brush: Option<onesim_protocol::ComposeBrush>,
    /// `.containerShape(_:)` carried by a layout-only container node for descendant relative/concentric shapes.
    pub container_shape: Option<Box<onesim_protocol::ContainerShapeSpec>>,
    pub swift_input: Option<Box<onesim_protocol::SwiftInputTarget>>,
    /// Content the guest draws for this node's laid-out size ([`CustomShapeEval`]).
    pub custom_shape: Option<CustomShapeEval>,
    pub shadow: Option<Shadow>,
    /// Liquid Glass backdrop effect painted before this node's own fill and content.
    pub glass: Option<crate::glass::GlassSpec>,
    /// Container, union group, effect ID and transition metadata (protocol section F).
    pub glass_meta: Option<Box<GlassMeta>>,
    /// Extra glass shapes fused into this leader node's liquid surface via smooth minimum (`smin`).
    pub glass_union: Option<Box<GlassUnion>>,
    /// True when this node's glass backdrop is already drawn as part of an earlier `glass_union` leader.
    pub glass_merged: bool,
    /// iOS 26 scroll-edge effect over `bounds` (progressive blur + fade of content scrolled under bars).
    pub edge: Option<crate::glass::ScrollEdge>,
    pub glyph: Option<(Glyph, Color)>,
    pub text: Option<TextRun>,
    pub(crate) compose_text: Option<Box<crate::compose_text::ComposeText>>,
    pub(crate) selection_container: bool,
    pub(crate) selection_control: Option<crate::text_selection::SelectionControl>,
    pub symbol: Option<SymbolRun>,
    pub image: Option<ImageRun>,
    /// Painted over `fill`, inside the corner radius.
    pub gradient: Option<Gradient>,
    pub(crate) fill_paint: Option<std::sync::Arc<crate::paint::Gradient>>,
    pub(crate) stroke_paint: Option<std::sync::Arc<crate::paint::Gradient>>,
    pub(crate) content_paint: Option<std::sync::Arc<crate::paint::Gradient>>,
    pub(crate) composite: Option<Box<crate::effects::Composite>>,
    pub(crate) decoration: bool,
    pub(crate) visual_frame: Option<[f64; 4]>,
    /// Clips all descendants to `bounds` with this corner radius.
    pub clip_radius: Option<f64>,
    /// Effective opacity (already multiplied by ancestors).
    pub opacity: f32,
    pub role: Role,
    pub label: Option<String>,
    pub action: Option<u64>,
    /// React Native reactTag (the node is a hit-test target and a layout-frame source); SwiftUI nodes have none.
    pub tag: Option<u64>,
    /// Text field id: tapping focuses the node.
    pub field: Option<u64>,
    pub input: Option<Box<onesim_protocol::TextInputOptions>>,
    pub secure: bool,
    pub value: Option<String>,
    /// Slider: (min, max, thumb width); a tap or drag at x sets the value through `field`.
    pub range: Option<(f64, f64, f64)>,
    pub(crate) slider_editing: bool,
    pub(crate) slider_drag_only: bool,
    pub(crate) slider_rtl: bool,
    pub focused: bool,
    pub disabled: bool,
    /// Caret x offset inside bounds (focused text field).
    pub caret: Option<f64>,
    pub scroll: Option<ScrollInfo>,
    pub(crate) scroll_refresh: Option<onesim_protocol::ScrollRefresh>,
    pub(crate) pager: Option<Box<Pager>>,
    pub sheet: Option<SheetInfo>,
    /// SwiftUI gestures on this view (protocol section L). Boxed: nodes live on the stack in deep layout recursion.
    pub gesture: Option<Box<onesim_protocol::GestureMod>>,
    /// `.id` value, used by `scrollTo`.
    pub anchor: Option<String>,
    /// Size a `GeometryReader` built its child with, `[w, h]`.
    pub proposal: Option<[f64; 2]>,
    /// `"header"` when this view is a pinned section header.
    pub pinned: Option<String>,
    /// Direct child of `.scrollTargetLayout()`.
    pub scroll_target: bool,
    /// A scroller the user cannot scroll (React Native `scrollEnabled={false}`): `scroll_target` skips it, so drags
    /// and the wheel go to the content or an outer scroller; programmatic offsets still apply.
    pub scroll_disabled: bool,
    /// Animation / transition / matchedGeometryEffect metadata (protocol section P).
    pub anim: Option<Box<NodeAnim>>,
    /// Accessibility semantics (protocol section U). Boxed: nodes live on the stack during layout.
    pub a11y: Option<Box<A11y>>,
    /// False for layout-only helper nodes (clip/opacity layers); hidden from inspection.
    pub inspect: bool,
    /// Vertical scale of `text` about the bounds' centre (rows of a date picker's wheel, section S); 1 = none.
    pub text_squash: f32,
    /// `.allowsHitTesting(false)` (or `.hidden()`) on this node or an ancestor: touches pass through (section AA).
    pub hit_off: bool,
    /// Visible SwiftUI content (color, shape, text, image) or a content shape: it takes a touch inside its bounds
    /// for its nearest interactive ancestor, and hides whatever lies under it (section AA).
    pub hit_block: bool,
    /// A gesture or plain-button node hit only through its content (no own-bounds hit), as SwiftUI does (section AA).
    pub hit_content: bool,
    /// `.contentShape`: `Some(eo_fill)` when this node's geometry is the hit region of its subtree (section AA).
    pub hit_shape: Option<bool>,
    /// `.coordinateSpace`: the key the host reports this node's frame under in `geometry` (section AA).
    pub space: Option<String>,
    /// A react-native-svg element (protocol section H): hit where its Svg's hit test answers with it, not by bounds.
    pub svg_hit: Option<std::sync::Arc<crate::rn_svg::SvgHit>>,
    /// SwiftUI interactive left-edge navigation pop action id (`NavigationStack`).
    pub nav_back: Option<u64>,
    /// Active stack depth for `nav_screen` push/pop transition direction and parallax.
    pub nav_depth: Option<usize>,
}

impl Node {
    pub fn new(id: impl Into<String>, kind: &'static str) -> Self {
        Self {
            id: id.into(),
            kind,
            parent: None,
            bounds: Rect::default(),
            fill: None,
            radius: 0.0,
            stroke: None,
            vector: None,
            vector_brush: None,
            container_shape: None,
            swift_input: None,
            custom_shape: None,
            shadow: None,
            glass: None,
            glass_meta: None,
            glass_union: None,
            glass_merged: false,
            edge: None,
            glyph: None,
            text: None,
            compose_text: None,
            selection_container: false,
            selection_control: None,
            symbol: None,
            image: None,
            gradient: None,
            fill_paint: None,
            stroke_paint: None,
            content_paint: None,
            composite: None,
            decoration: false,
            visual_frame: None,
            clip_radius: None,
            opacity: 1.0,
            role: Role::None,
            label: None,
            action: None,
            tag: None,
            field: None,
            input: None,
            secure: false,
            value: None,
            range: None,
            slider_editing: false,
            slider_drag_only: false,
            slider_rtl: false,
            focused: false,
            disabled: false,
            caret: None,
            scroll: None,
            scroll_refresh: None,
            pager: None,
            sheet: None,
            gesture: None,
            anchor: None,
            proposal: None,
            pinned: None,
            scroll_target: false,
            scroll_disabled: false,
            anim: None,
            a11y: None,
            inspect: true,
            text_squash: 1.0,
            hit_off: false,
            hit_block: false,
            hit_content: false,
            hit_shape: None,
            space: None,
            svg_hit: None,
            nav_back: None,
            nav_depth: None,
        }
    }

    /// Strip interactive and inspection metadata (used for decoration layers and animation ghosts).
    pub fn strip_interactive(&mut self) {
        self.inspect = false;
        self.action = None;
        self.field = None;
        self.tag = None;
        self.gesture = None;
        self.scroll = None;
        self.sheet = None;
        self.role = Role::None;
        self.a11y = None;
        self.hit_block = false;
        self.hit_shape = None;
        self.svg_hit = None;
        self.nav_back = None;
    }

    /// Whether (x, y) lies inside this node's drawn geometry: its rounded rect, ellipse or path (section AA).
    pub fn shape_contains(&self, x: f64, y: f64) -> bool {
        let b = self.bounds;
        if !b.contains(x, y) {
            return false;
        }
        let (lx, ly) = (x - b.x, y - b.y);
        match self.vector.as_deref().map(|v| &v.geom) {
            Some(VectorGeom::Ellipse) => ellipse_contains(lx, ly, b.w, b.h),
            Some(VectorGeom::RoundedRect { radii, .. }) => rounded_contains(lx, ly, b.w, b.h, *radii),
            Some(VectorGeom::Path { ops, mirror_x }) => {
                let lx = if *mirror_x { b.w - lx } else { lx };
                path_contains(ops, lx, ly, self.hit_shape.unwrap_or(false))
            }
            Some(VectorGeom::ContainerRelative | VectorGeom::Concentric(_)) => true,
            None => {
                let r = self.radius.max(0.0);
                rounded_contains(lx, ly, b.w, b.h, [(r, r); 4])
            }
        }
    }
}

fn ellipse_contains(x: f64, y: f64, w: f64, h: f64) -> bool {
    if w <= 0.0 || h <= 0.0 {
        return false;
    }
    let (dx, dy) = ((x - w / 2.0) / (w / 2.0), (y - h / 2.0) / (h / 2.0));
    dx * dx + dy * dy <= 1.0
}

/// Corners `[top_left, top_right, bottom_right, bottom_left]` as `(rx, ry)`, clamped like the renderer.
fn rounded_contains(x: f64, y: f64, w: f64, h: f64, radii: [(f64, f64); 4]) -> bool {
    if x < 0.0 || y < 0.0 || x > w || y > h {
        return false;
    }
    let corners = [(0.0, 0.0, 1.0, 1.0), (w, 0.0, -1.0, 1.0), (w, h, -1.0, -1.0), (0.0, h, 1.0, -1.0)];
    for ((cx, cy, sx, sy), (rx, ry)) in corners.into_iter().zip(radii) {
        let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
        if rx <= 0.0 || ry <= 0.0 {
            continue;
        }
        let (ox, oy) = (cx + sx * rx, cy + sy * ry);
        let inside_corner_box = (x - ox) * sx < 0.0 && (y - oy) * sy < 0.0;
        if inside_corner_box {
            let (dx, dy) = ((x - ox) / rx, (y - oy) / ry);
            if dx * dx + dy * dy > 1.0 {
                return false;
            }
        }
    }
    true
}

/// Point-in-path for a `.contentShape` path: curves are flattened, then nonzero or even-odd winding.
fn path_contains(ops: &[onesim_protocol::PathOp], x: f64, y: f64, eo_fill: bool) -> bool {
    use onesim_protocol::PathOp;
    let mut poly: Vec<Vec<(f64, f64)>> = vec![];
    let mut cur = (0.0, 0.0);
    let mut start = (0.0, 0.0);
    for op in ops {
        match *op {
            PathOp::M([px, py]) => {
                poly.push(vec![(px, py)]);
                cur = (px, py);
                start = cur;
            }
            PathOp::L([px, py]) => {
                if poly.is_empty() {
                    poly.push(vec![cur]);
                }
                poly.last_mut().unwrap().push((px, py));
                cur = (px, py);
            }
            PathOp::Q([cx, cy, px, py]) => {
                if poly.is_empty() {
                    poly.push(vec![cur]);
                }
                let p0 = cur;
                for i in 1..=12 {
                    let t = i as f64 / 12.0;
                    let u = 1.0 - t;
                    poly.last_mut().unwrap().push((u * u * p0.0 + 2.0 * u * t * cx + t * t * px, u * u * p0.1 + 2.0 * u * t * cy + t * t * py));
                }
                cur = (px, py);
            }
            PathOp::C([c1x, c1y, c2x, c2y, px, py]) => {
                if poly.is_empty() {
                    poly.push(vec![cur]);
                }
                let p0 = cur;
                for i in 1..=16 {
                    let t = i as f64 / 16.0;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    poly.last_mut().unwrap().push((a * p0.0 + b * c1x + c * c2x + d * px, a * p0.1 + b * c1y + c * c2y + d * py));
                }
                cur = (px, py);
            }
            PathOp::Z => {
                cur = start;
            }
        }
    }
    let mut winding = 0i32;
    let mut crossings = 0u32;
    for ring in &poly {
        let n = ring.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            if (a.1 <= y) != (b.1 <= y) {
                let t = (y - a.1) / (b.1 - a.1);
                if x < a.0 + t * (b.0 - a.0) {
                    crossings += 1;
                    winding += if b.1 > a.1 { 1 } else { -1 };
                }
            }
        }
    }
    if eo_fill { crossings % 2 == 1 } else { winding != 0 }
}

/// Nodes are in paint order (parents before children, backgrounds before content).
#[derive(Debug, Clone)]
pub struct Scene {
    pub size: (f64, f64),
    pub appearance: Appearance,
    /// iOS release whose look the rasterizer draws (glass).
    pub ios: onesim_protocol::IosVersion,
    pub nodes: Vec<Node>,
    /// Symbol names the host could not render (placeholders were drawn), sorted, deduplicated.
    pub unsupported_symbols: Vec<String>,
    /// Full host-side diagnostics (e.g. `unsupported_component: X`), sorted, deduplicated.
    pub notes: Vec<String>,
}

impl Scene {
    /// The same scene settings with no nodes.
    pub fn clone_empty(&self) -> Scene {
        Scene {
            size: self.size,
            appearance: self.appearance,
            ios: self.ios,
            nodes: Vec::new(),
            unsupported_symbols: Vec::new(),
            notes: Vec::new(),
        }
    }
}

/// Inspection value. A spoken accessibility value replaces it. The scene node's `value` stays the
/// editable string (`append` and `backspace` send that back to the guest). A secure field with no
/// spoken value is bullet-masked; the spoken value is a description and is not.
fn inspection_value(n: &Node) -> Option<String> {
    if let Some(spoken) = n.a11y.as_ref().and_then(|a| a.value.clone()) {
        return Some(spoken);
    }
    let value = n.value.as_ref()?;
    Some(if n.secure {
        "\u{2022}".repeat(unicode_segmentation::UnicodeSegmentation::graphemes(value.as_str(), true).count())
    } else {
        value.clone()
    })
}

impl Scene {
    pub fn compose_text_layouts(&self) -> Vec<onesim_protocol::ComposeTextLayout> {
        self.nodes.iter().filter_map(|node| Some((node.compose_text.as_ref()?, node.text.as_ref()?, node.bounds)))
            .flat_map(|(layout, run, bounds)| layout.layout_data(run, bounds).into_iter().chain(layout.probe_layouts.iter().cloned()))
            .collect()
    }
    pub fn pending_compose_auto_size(&self) -> bool {
        self.nodes.iter().any(|node| node.compose_text.as_ref().is_some_and(|layout| layout.pending_auto_size))
    }

    /// Topmost node with an action (or RN tag) under the point (points, respecting clips).
    /// Whether this is an Android app's window: edge swipes and the back key are system back (protocol section X).
    pub fn has_system_back(&self) -> bool {
        self.nodes.iter().any(|n| n.kind == crate::interaction::SYSTEM_BACK)
    }

    pub fn hit_test(&self, x: f64, y: f64) -> Option<usize> {
        self.hit_where(x, y, |n| n.action.is_some() || n.tag.is_some() || n.field.is_some() || n.role == Role::Key
            || n.compose_text.as_ref().zip(n.text.as_ref()).is_some_and(|(layout, text)| {
                layout.click_offset(&text.text, x - n.bounds.x, y - n.bounds.y).is_some()
            }))
    }

    pub(crate) fn selectable_text_at(&self, x: f64, y: f64) -> Option<usize> {
        self.hit_where(x, y, |n| n.inspect && n.compose_text.as_ref().is_some_and(|t| t.selection_color.is_some()))
    }

    pub(crate) fn selection_group(&self, mut i: usize) -> Option<usize> {
        while let Some(parent) = self.nodes[i].parent {
            if self.nodes[parent].selection_container {
                return Some(parent);
            }
            i = parent;
        }
        None
    }

    pub fn hit_where(&self, x: f64, y: f64, accepts: impl Fn(&Node) -> bool) -> Option<usize> {
        // Content scrolled under the navigation bar / status bar is not tappable there.
        // Under an alert or sheet only the presentation layer (and chrome drawn after it) is reachable.
        let modal = self.nodes.iter().rposition(|n| n.kind == "scrim");
        let popover = modal.and_then(|i| self.nodes.get(i + 1)).filter(|n| n.kind == "popover");
        let inside_popover = popover.is_some_and(|card| card.bounds.contains(x, y));
        let bar = self.nodes.iter().position(|n| n.kind == "navbar");
        let bar_bottom = bar.map_or(0.0, |b| self.nodes[b].bounds.y + self.nodes[b].bounds.h);
        let under_bar = |mut i: usize| {
            while let Some(p) = self.nodes[i].parent {
                if Some(p) == bar {
                    return false;
                }
                i = p;
            }
            true
        };
        // The topmost node that takes the touch: one hit by its own bounds, or visible SwiftUI content, which hands
        // the touch to its nearest accepting ancestor and hides whatever lies under it (section AA).
        let leaf = (0..self.nodes.len()).rev().find(|&i| {
            let n = &self.nodes[i];
            // The scrim catches taps outside the card. Empty or disabled content inside is inert.
            if modal.is_some_and(|m| i < m || (i == m && inside_popover)) {
                return false;
            }
            if y < bar_bottom && modal.is_none() && under_bar(i) && n.kind != "keyboard" && n.role != Role::Key {
                return false;
            }
            let own = accepts(n) && !n.hit_content;
            let block = self.blocks(n);
            if !(own || block) || n.hit_off {
                return false;
            }
            let Some((lx, ly)) = self.local_point_clipped(i, x, y) else {
                return false;
            };
            let inside = match &n.svg_hit {
                Some(svg) => svg.contains(lx, ly),
                None => n.bounds.contains(lx, ly),
            };
            inside && (!block || own || n.shape_contains(lx, ly))
        })?;
        let mut at = Some(leaf);
        while let Some(i) = at {
            if accepts(&self.nodes[i]) && !self.nodes[i].hit_off {
                return Some(i);
            }
            at = self.nodes[i].parent;
        }
        None
    }

    /// Visible SwiftUI content (or a content shape) that takes touches inside its geometry (section AA).
    fn blocks(&self, n: &Node) -> bool {
        (n.hit_block && n.opacity > 0.0) || n.hit_shape.is_some()
    }

    /// Map screen coordinates `(x, y)` through ancestor `VisualOp::Affine` transforms down into node `i`'s
    /// local layout coordinate space while checking every ancestor `hit_shape` and `clip_radius`.
    fn local_point_clipped(&self, i: usize, x: f64, y: f64) -> Option<(f64, f64)> {
        let mut chain = Vec::with_capacity(8);
        let mut cur = Some(i);
        while let Some(k) = cur {
            chain.push(k);
            if chain.len() >= self.nodes.len() {
                break;
            }
            cur = self.nodes[k].parent;
        }
        let (mut lx, mut ly) = (x, y);
        for &idx in chain.iter().rev() {
            let n = &self.nodes[idx];
            if let Some(crate::effects::Composite::Effect(
                onesim_protocol::VisualOp::Affine { matrix: [a, b, c, d, e, f], anchor: [u, v] },
                _,
            )) = n.composite.as_deref()
            {
                let det = a * d - b * c;
                if det.abs() < 1e-9 || !det.is_finite() {
                    return None;
                }
                let ox = n.bounds.x + u * n.bounds.w;
                let oy = n.bounds.y + v * n.bounds.h;
                let tx = e + ox - a * ox - c * oy;
                let ty = f + oy - b * ox - d * oy;
                let ux = lx - tx;
                let uy = ly - ty;
                lx = (d * ux - c * uy) / det;
                ly = (-b * ux + a * uy) / det;
            }
            if idx != i {
                if n.hit_shape.is_some() && !n.shape_contains(lx, ly) {
                    return None;
                }
                if let Some(r) = n.clip_radius {
                    let b = n.bounds;
                    if !b.contains(lx, ly) {
                        return None;
                    }
                    let r = r.min(b.w / 2.0).min(b.h / 2.0);
                    let cx = lx.clamp(b.x + r, b.x + b.w - r);
                    let cy = ly.clamp(b.y + r, b.y + b.h - r);
                    if (lx - cx).powi(2) + (ly - cy).powi(2) > r * r {
                        return None;
                    }
                }
            }
        }
        Some((lx, ly))
    }

    /// Innermost scroll container under the point.
    pub fn scroll_target(&self, x: f64, y: f64) -> Option<usize> {
        self.scroll_target_where(x, y, |_| true)
    }

    pub(crate) fn scroll_target_where(&self, x: f64, y: f64, matches: impl Fn(&Node) -> bool) -> Option<usize> {
        // Scrollers span the screen (content scrolls under the bars), but the status bar is inert.
        if self.nodes.iter().any(|n| n.kind == "navbar" && y < n.bounds.y) {
            return None;
        }
        let modal = self.nodes.iter().rposition(|n| n.kind == "scrim");
        (0..self.nodes.len()).rev().find(|&i| {
            let n = &self.nodes[i];
            modal.is_none_or(|m| i > m)
                && n.scroll.is_some()
                && !n.scroll_disabled
                && !n.hit_off
                && matches(n)
                && self.local_point_clipped(i, x, y).is_some_and(|(lx, ly)| n.bounds.contains(lx, ly))
        })
    }

    /// SwiftUI gesture views under a finger at (x, y), innermost first (protocol section L): the topmost one
    /// containing the point, then every ancestor with gestures (a parent's gesture covers its moved children too).
    /// Under an alert or sheet only the presentation layer is reachable.
    pub fn gesture_targets(&self, x: f64, y: f64) -> Vec<usize> {
        let modal = self.nodes.iter().rposition(|n| n.kind == "scrim");
        // The topmost view under the finger: a gesture view hit by its own bounds, or visible content (a gesture
        // view without its own bounds is reached only through its content, as in SwiftUI; section AA).
        let Some(top) = (0..self.nodes.len()).rev().find(|&i| {
            let n = &self.nodes[i];
            let own = n.gesture.is_some() && !n.hit_content;
            let block = self.blocks(n) || n.action.is_some() || n.field.is_some();
            if !(modal.is_none_or(|m| i > m) && (own || block) && !n.hit_off) {
                return false;
            }
            self.local_point_clipped(i, x, y)
                .is_some_and(|(lx, ly)| n.bounds.contains(lx, ly) && (!self.blocks(n) || own || n.shape_contains(lx, ly)))
        }) else {
            return vec![];
        };
        let mut out = vec![];
        let mut p = Some(top);
        while let Some(i) = p {
            if self.nodes[i].gesture.is_some() && !self.nodes[i].hit_off {
                out.push(i);
            }
            p = self.nodes[i].parent;
        }
        out
    }

    /// Whether a finger landing at (x, y) goes to gesture views (no control above the innermost one takes it).
    pub fn gesture_touch_at(&self, x: f64, y: f64) -> bool {
        self.gesture_targets(x, y).first().is_some_and(|&inner| self.hit_test(x, y).is_none_or(|c| c <= inner))
    }

    /// Custom SwiftUI shape nodes whose laid-out size differs from the size the guest last evaluated `path(in:)` for.
    pub fn pending_shape_frames(&self) -> std::collections::BTreeMap<String, [f64; 4]> {
        let mut out = std::collections::BTreeMap::new();
        for n in &self.nodes {
            if let Some(previous) = n.visual_frame {
                let actual = [n.bounds.x, n.bounds.y, n.bounds.w, n.bounds.h];
                if previous.into_iter().zip(actual).any(|(a, b)| (a - b).abs() >= 0.01) {
                    out.insert(n.id.clone(), actual);
                }
            }
            if let Some(eval) = n.custom_shape {
                let (w, h) = (n.bounds.w, n.bounds.h);
                let matches = matches!(eval, CustomShapeEval::Evaluated([ew, eh]) if (ew - w).abs() < 0.01 && (eh - h).abs() < 0.01);
                if !matches && ((w > 0.0 && h > 0.0) || n.kind == "canvas" || n.kind == "skia") {
                    out.insert(n.id.clone(), [n.bounds.x, n.bounds.y, w, h]);
                }
            }
        }
        out
    }

    /// Inspection tree (protocol `UiNode`), skipping layout-only nodes.
    pub fn ui_tree(&self) -> UiNode {
        let mut kids: Vec<Vec<usize>> = vec![vec![]; self.nodes.len()];
        for (i, n) in self.nodes.iter().enumerate().skip(1) {
            let mut p = n.parent;
            while let Some(pi) = p {
                if self.nodes[pi].inspect {
                    break;
                }
                p = self.nodes[pi].parent;
            }
            if n.inspect {
                kids[p.unwrap_or(0)].push(i);
            }
        }
        self.ui_node(0, &kids)
    }

    fn ui_node(&self, i: usize, kids: &[Vec<usize>]) -> UiNode {
        let n = &self.nodes[i];
        let mut order = kids[i].clone();
        order.sort_by(|&a, &b| {
            let pa = self.nodes[a].a11y.as_ref().and_then(|x| x.sort).unwrap_or(0.0);
            let pb = self.nodes[b].a11y.as_ref().and_then(|x| x.sort).unwrap_or(0.0);
            pb.partial_cmp(&pa).unwrap_or(std::cmp::Ordering::Equal)
        });
        UiNode {
            id: n.id.clone(),
            kind: n.kind.to_string(),
            frame: UiFrame { x: n.bounds.x, y: n.bounds.y, width: n.bounds.w, height: n.bounds.h },
            opacity: n.opacity,
            text: n.compose_text.as_ref().and_then(|t| t.original_text.clone()).or_else(|| n.text.as_ref().map(|t| t.text.clone())),
            role: Some(n.role.as_str().to_string()),
            label: n.label.clone(),
            action: n.action,
            value: inspection_value(n),
            focused: n.focused,
            disabled: n.disabled,
            accessibility: n.a11y.as_ref().and_then(|a| a.ui()),
            children: order.iter().map(|&k| self.ui_node(k, kids)).collect(),
        }
    }
}

#[cfg(test)]
mod hit_tests {
    use super::*;
    use crate::effects::Composite;
    use onesim_protocol::{Appearance, GestureMod, IosVersion, VisualOp};

    fn make_scene(nodes: Vec<Node>) -> Scene {
        let mut all = vec![Node::new("root", "screen")];
        all[0].bounds = Rect { x: 0.0, y: 0.0, w: 400.0, h: 800.0 };
        all.extend(nodes);
        Scene { size: (400.0, 800.0), appearance: Appearance::Light, ios: IosVersion::default(), nodes: all, unsupported_symbols: vec![], notes: vec![] }
    }

    #[test]
    fn affine_hit_testing_scales_rotates_translates_and_handles_singular() {
        // Scaled 2x around center (150, 150) + translated +40, -10 on a (100,100,100,100) container:
        // original corners (100..200) expand to (50..250) shifted by (40, -10) -> (90..290, 40..240).
        let mut parent = Node::new("p", "box");
        parent.parent = Some(0);
        parent.bounds = Rect { x: 100.0, y: 100.0, w: 100.0, h: 100.0 };
        parent.clip_radius = Some(0.0);
        parent.composite = Some(Box::new(Composite::Effect(
            VisualOp::Affine { matrix: [2.0, 0.0, 0.0, 2.0, 40.0, -10.0], anchor: [0.5, 0.5] },
            None,
        )));

        let mut btn = Node::new("b", "button");
        btn.parent = Some(1);
        btn.bounds = Rect { x: 100.0, y: 100.0, w: 100.0, h: 100.0 };
        btn.action = Some(42);
        btn.gesture = Some(Box::new(GestureMod { key: "g".into(), pans: false, axis: None }));

        let sc = make_scene(vec![parent, btn]);
        assert_eq!(sc.hit_where(270.0, 220.0, |n| n.action.is_some()), Some(2));
        assert_eq!(sc.gesture_targets(270.0, 220.0), vec![2]);
        assert_eq!(sc.hit_where(295.0, 220.0, |n| n.action.is_some()), None);

        // 45-degree rotation about center (150, 150) on a 100x20 bar: (150+40, 150) rotates to ~(178, 178).
        let mut rot = Node::new("r", "button");
        rot.parent = Some(0);
        rot.bounds = Rect { x: 100.0, y: 140.0, w: 100.0, h: 20.0 };
        rot.action = Some(7);
        let c = std::f64::consts::FRAC_1_SQRT_2;
        rot.composite = Some(Box::new(Composite::Effect(
            VisualOp::Affine { matrix: [c, c, -c, c, 0.0, 0.0], anchor: [0.5, 0.5] },
            None,
        )));
        let sc_rot = make_scene(vec![rot]);
        assert_eq!(sc_rot.hit_where(178.0, 178.0, |n| n.action.is_some()), Some(1));
        assert_eq!(sc_rot.hit_where(195.0, 150.0, |n| n.action.is_some()), None);

        // Singular matrix (scale = 0) never matches and never panics.
        let mut zero = Node::new("z", "button");
        zero.parent = Some(0);
        zero.bounds = Rect { x: 100.0, y: 100.0, w: 100.0, h: 100.0 };
        zero.action = Some(9);
        zero.composite = Some(Box::new(Composite::Effect(
            VisualOp::Affine { matrix: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0], anchor: [0.5, 0.5] },
            None,
        )));
        let sc_zero = make_scene(vec![zero]);
        assert_eq!(sc_zero.hit_where(150.0, 150.0, |n| n.action.is_some()), None);
    }
}
