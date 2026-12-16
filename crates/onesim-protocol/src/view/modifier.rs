use serde::{Deserialize, Serialize};

use crate::{ForegroundPalette, ShapePaint, VisualOp};
use super::accessibility::AccessibilityMod;
use super::animation::{AnimationSpec, ContentTransitionKind, MatchedGeometryMod, TransitionSpec};
use super::color::Color;
use super::{inf, is_false, is_true, yes};
use super::node::{Axis, ListRowMod, ViewNode};
use super::shape::ContainerShapeSpec;
use super::text::{
    Font, FontDesign, FontWidth, LineLimit, LineStyle, TextCase, TextScale, Truncation, Weight,
};

/// One enum covers stack and frame alignments (vstack: leading/center/trailing,
/// hstack: top/center/bottom, zstack/frame: all nine).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Alignment {
    #[default]
    Center,
    TopLeading,
    Top,
    TopTrailing,
    Leading,
    Trailing,
    BottomLeading,
    Bottom,
    BottomTrailing,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Edges {
    #[serde(default)]
    pub top: f64,
    #[serde(default)]
    pub leading: f64,
    #[serde(default)]
    pub bottom: f64,
    #[serde(default)]
    pub trailing: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Frame {
    #[serde(default, skip_serializing_if = "Option::is_none", with = "inf")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "inf")]
    pub height: Option<f64>,
    #[serde(default, rename = "minWidth", skip_serializing_if = "Option::is_none", with = "inf")]
    pub min_width: Option<f64>,
    #[serde(default, rename = "maxWidth", skip_serializing_if = "Option::is_none", with = "inf")]
    pub max_width: Option<f64>,
    #[serde(default, rename = "minHeight", skip_serializing_if = "Option::is_none", with = "inf")]
    pub min_height: Option<f64>,
    #[serde(default, rename = "maxHeight", skip_serializing_if = "Option::is_none", with = "inf")]
    pub max_height: Option<f64>,
    #[serde(default)]
    pub alignment: Alignment,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    #[serde(default = "default_shadow_color")]
    pub color: Color,
    #[serde(default = "default_shadow_radius")]
    pub radius: f64,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
}

fn default_shadow_color() -> Color {
    Color::Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.33, dark: None }
}
fn default_shadow_radius() -> f64 {
    3.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Overlay {
    pub view: Box<ViewNode>,
    #[serde(default)]
    pub alignment: Alignment,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Offset {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
}

/// `.gesture` / `.simultaneousGesture` / `.highPriorityGesture` (section L). `key` names the view's gestures in
/// touch messages; `pans` is true when any of them follows a moving finger (drag, magnify, rotate), so a
/// scroller under it does not take the touch. Gesture recognition and priority arbitration remain in the guest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GestureMod {
    pub key: String,
    #[serde(default)]
    pub pans: bool,
    /// The pan follows only this axis (a list row's swipe): a finger moving mostly along the other axis goes to the
    /// scroller under it instead (section T).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<Axis>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GlassVariant {
    #[default]
    Regular,
    Clear,
    Identity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GlassShapeKind {
    #[default]
    Capsule,
    Circle,
    Rect,
    RoundedRectangle,
    Ellipse,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct GlassShape {
    #[serde(default)]
    pub shape: GlassShapeKind,
    #[serde(default, rename = "cornerRadius", skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f64>,
}

/// `.glassEffect(_:in:)` (protocol section F).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GlassMod {
    #[serde(default)]
    pub variant: GlassVariant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<Color>,
    #[serde(default)]
    pub interactive: bool,
    #[serde(default)]
    pub shape: GlassShape,
}

/// Enclosing `GlassEffectContainer(spacing:)` stamped on flattened container children (section F).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlassContainerMod {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f64>,
}

/// `.glassEffectID(_:in:)` identity & namespace for Liquid Glass morph transitions (section F).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlassIdMod {
    pub id: String,
    pub namespace: String,
}

/// `.glassEffectUnion(id:namespace:)` explicit metaball group key (section F).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlassUnionMod {
    pub id: String,
    pub namespace: String,
}

/// `.glassEffectTransition(_:)` transition behavior (section F).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GlassTransitionKind {
    #[default]
    MatchedGeometry,
    Materialize,
    Identity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImageScale {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContentMode {
    Fit,
    Fill,
}

/// Built-in `LabelStyle`s (`.labelStyle(_:)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LabelStyleKind {
    #[default]
    Automatic,
    TitleAndIcon,
    IconOnly,
    TitleOnly,
}

/// `ControlSize`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ControlSize {
    Mini,
    Small,
    #[default]
    Regular,
    Large,
    ExtraLarge,
}

/// `ButtonBorderShape`: `radius` is set for `roundedRectangle(radius:)`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ButtonBorderShape {
    pub shape: BorderShapeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BorderShapeKind {
    #[default]
    Automatic,
    Capsule,
    RoundedRectangle,
    Circle,
}

/// SwiftUI `Visibility` for indicators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IndicatorVisibility {
    #[default]
    Automatic,
    Visible,
    Hidden,
}

/// How a redacted subtree draws: `placeholder` bars, or `privacy` (a `.privacySensitive()` view under the
/// `.privacy` reason).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RedactionStyle {
    Placeholder,
    Privacy,
}

/// One `SymbolVariants` component. The host appends them to symbol names as `.slash`, the shape, then `.fill`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SymbolVariantPart {
    Circle,
    Square,
    Rectangle,
    Fill,
    Slash,
}

/// A symbol effect: `effect` is the effect's name (`bounce`, `pulse`, `variableColor`, `scale`, `appear`,
/// `disappear`, `replace`, `wiggle`, `rotate`, `breathe`, `drawOn`, `drawOff`), `direction` its variant (`up`,
/// `down`, ...), `active` whether an indefinite effect is on. `scale` and `disappear` change the resting symbol.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SymbolEffectMod {
    pub effect: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(default)]
    pub active: bool,
}

/// `SymbolRenderingMode` (section O).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SymbolMode {
    Monochrome,
    Hierarchical,
    Palette,
    Multicolor,
}

/// `Image.TemplateRenderingMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TemplateMode {
    Template,
    Original,
}

/// `Image.Interpolation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Interpolation {
    None,
    Low,
    Medium,
    High,
}

/// `Image.DynamicRange`. Drawing stays standard range (no HDR).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DynamicRange {
    Standard,
    ConstrainedHigh,
    High,
}

/// `SymbolVariableValueMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SymbolVariable {
    Color,
    Draw,
}

/// `SymbolColorRenderingMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SymbolColorMode {
    Flat,
    Gradient,
}

/// Built-in scroll target behaviors (section M).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScrollSnap {
    Paging,
    ViewAligned,
}

/// `.scrollIndicators` per axis: `"automatic"`, `"visible"`, or `"hidden"`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ScrollIndicators {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizontal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical: Option<String>,
}

/// Refresh control owned by a vertical SwiftUI scroll container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScrollRefresh {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<u64>,
    pub refreshing: bool,
}

/// `.fixedSize(horizontal:vertical:)`: the view gets its ideal size on each fixed axis (section AA).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixedSize {
    #[serde(default = "yes")]
    pub horizontal: bool,
    #[serde(default = "yes")]
    pub vertical: bool,
}

/// `Edge.Set` bits, as Swift's raw values: top 1, leading 2, bottom 4, trailing 8.
pub const EDGE_TOP: u8 = 1;
pub const EDGE_LEADING: u8 = 2;
pub const EDGE_BOTTOM: u8 = 4;
pub const EDGE_TRAILING: u8 = 8;
/// `SafeAreaRegions` bits, as Swift's raw values: container 1, keyboard 2.
pub const REGION_CONTAINER: u8 = 1;
pub const REGION_KEYBOARD: u8 = 2;

fn all_edges() -> u8 {
    EDGE_TOP | EDGE_LEADING | EDGE_BOTTOM | EDGE_TRAILING
}
fn all_regions() -> u8 {
    REGION_CONTAINER | REGION_KEYBOARD
}

/// `.ignoresSafeArea(_:edges:)` / `.edgesIgnoringSafeArea(_:)` (section AA).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IgnoresSafeArea {
    /// `SafeAreaRegions` bits (container 1, keyboard 2).
    #[serde(default = "all_regions")]
    pub regions: u8,
    /// `Edge.Set` bits (top 1, leading 2, bottom 4, trailing 8).
    #[serde(default = "all_edges")]
    pub edges: u8,
}

/// Edge a `.safeAreaInset` view is placed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InsetEdge {
    Top,
    Bottom,
    Leading,
    Trailing,
}

/// `.safeAreaInset(edge:alignment:spacing:content:)` (section AA).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafeAreaInset {
    pub edge: InsetEdge,
    /// Cross-axis alignment of the inset view (`leading`/`center`/`trailing` or `top`/`center`/`bottom`).
    #[serde(default)]
    pub alignment: Alignment,
    /// `null` uses the default spacing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f64>,
    pub view: Box<ViewNode>,
}

/// `.contentShape(_:_:eoFill:)` (section AA): `view` is the shape, laid out in the modified view's frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContentShapeMod {
    pub view: Box<ViewNode>,
    #[serde(default, rename = "eoFill", skip_serializing_if = "is_false")]
    pub eo_fill: bool,
    /// `ContentShapeKinds` includes `.interaction` (the hit-test region).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub interaction: bool,
}

/// `.aspectRatio(_:contentMode:)` on any view (section AA). `null` ratio uses the view's ideal size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AspectRatio {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
    #[serde(rename = "contentMode")]
    pub content_mode: ContentMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rotation3dMod {
    pub angle: f64,
    pub axis: [f64; 3],
    #[serde(default = "center_anchor")]
    pub anchor: [f64; 2],
    #[serde(default, rename = "anchorZ")]
    pub anchor_z: f64,
    #[serde(default = "default_perspective")]
    pub perspective: f64,
}

fn center_anchor() -> [f64; 2] {
    [0.5, 0.5]
}
fn default_perspective() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwiftInputTarget {
    pub id: String,
    #[serde(default)]
    pub hover: bool,
    #[serde(default)]
    pub focus: bool,
    #[serde(default)]
    pub keyboard: bool,
    #[serde(default)]
    pub pencil_tap: bool,
    #[serde(default)]
    pub pencil_squeeze: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Modifier {
    Padding(Edges),
    Frame(Box<Frame>),
    ForegroundColor(Color),
    ForegroundPaint(Box<ShapePaint>),
    ForegroundPalette(Box<ForegroundPalette>),
    BackgroundPaint(Box<ShapePaint>),
    Tint(Option<Box<ShapePaint>>),
    Effect(Box<VisualOp>),
    Mask(Overlay),
    InvertedMask(Overlay),
    AlignedBackground(Overlay),
    Background(Box<ViewNode>),
    CornerRadius(f64),
    Opacity(f64),
    Font(Font),
    FontWeight(Weight),
    Strikethrough(bool),
    MultilineTextAlignment(Alignment),
    Overlay(Overlay),
    Shadow(Box<Shadow>),
    NavigationTitle(String),
    ImageScale(ImageScale),
    Glass(Box<GlassMod>),
    /// Enclosing `GlassEffectContainer(spacing:)` (section F).
    GlassContainer(GlassContainerMod),
    /// `.glassEffectID(_:in:)` (section F).
    #[serde(rename = "glassEffectID")]
    GlassEffectId(GlassIdMod),
    /// `.glassEffectUnion(id:namespace:)` (section F).
    GlassEffectUnion(GlassUnionMod),
    /// `.glassEffectTransition(_:)` (section F).
    GlassEffectTransition(GlassTransitionKind),
    /// `.offset(x:y:)`: draws (and hit-tests) the view moved by (x, y) points without changing its layout.
    Offset(Offset),
    /// The view carries SwiftUI gestures (section L).
    Gesture(GestureMod),
    SwiftInput(SwiftInputTarget),
    /// `.containerShape(_:)`: records the container shape for descendant `ContainerRelativeShape` and `ConcentricRectangle` (section N).
    ContainerShape(Box<ContainerShapeSpec>),
    /// `.id(_:)`: names the view for `ScrollViewProxy.scrollTo` (section M).
    #[serde(rename = "id")]
    Identity(String),
    /// Pinned section header or footer inside a lazy stack (`"header"` / `"footer"`).
    Pin(String),
    /// `.gridCellColumns(_:)`.
    GridCellColumns(u32),
    /// Minimum height of the list row this view is (section S: a `ColorPicker` row is 58 pt). Read by `list`.
    RowMinHeight(f64),
    /// List row state (section T): swipe actions. Read by `list`.
    ListRow(Box<ListRowMod>),
    /// List-wide row spacing and minimum row height (section T). Read by `list`.
    ListLayout(Box<super::ListLayoutMod>),
    /// `.contentMargins`: the inset already resolved onto each edge.
    ContentMargins(Edges),
    /// `.scrollIndicators(_:axes:)`.
    ScrollIndicators(ScrollIndicators),
    /// `.scrollBounceBehavior(_:axes:)`: `"automatic"`, `"always"`, or `"basedOnSize"`.
    ScrollBounceBehavior(String),
    /// `.scrollDisabled(_:)`.
    ScrollDisabled(bool),
    /// `.scrollClipDisabled(_:)`.
    ScrollClipDisabled(bool),
    /// `.scrollTargetBehavior` (`.paging` or `.viewAligned`).
    ScrollTargetBehavior(ScrollSnap),
    /// `.scrollTargetLayout(isEnabled:)`.
    ScrollTargetLayout(bool),
    /// `.scrollPosition(id:)` is attached to this scroll view.
    ScrollPosition,
    /// `.refreshable`: starts the handler on release and keeps its indicator open until it finishes.
    ScrollRefresh(ScrollRefresh),
    /// `.kerning(_:)` in points, added to the font's fitted tracking.
    Kerning(f64),
    /// `.tracking(_:)` in points, added to the font's fitted tracking.
    Tracking(f64),
    /// `.baselineOffset(_:)` in points. Positive lengthens the line downward. Glyphs stay at the top.
    BaselineOffset(f64),
    /// `.fontDesign(_:)`. `null` restores the default design.
    FontDesign(Option<FontDesign>),
    /// `.fontWidth(_:)`. `null` restores the standard width.
    FontWidth(Option<FontWidth>),
    /// `.monospaced(_:)`.
    Monospaced(bool),
    /// `.monospacedDigit()`.
    MonospacedDigit(bool),
    /// `.textScale(_:isEnabled:)`.
    TextScale(TextScale),
    /// `.truncationMode(_:)`.
    TruncationMode(Truncation),
    /// `.lineLimit`. `null` removes the limit.
    LineLimit(Option<LineLimit>),
    /// `.underline(isActive:pattern:color:)`.
    Underline(Box<LineStyle>),
    /// `.italic(_:)`.
    Italic(bool),
    /// `.textCase(_:)`. `null` restores the original case.
    TextCase(Option<TextCase>),
    /// `.allowsTightening(_:)`.
    AllowsTightening(bool),
    /// `.minimumScaleFactor(_:)`.
    MinimumScaleFactor(f64),
    /// Additional spacing between text lines, in points.
    LineSpacing(f64),
    /// `.labelStyle(_:)` with a built-in style, inherited by `label` descendants. Custom styles are evaluated by the guest.
    LabelStyle(LabelStyleKind),
    /// `.controlSize(_:)` / `\.controlSize`, inherited by controls below.
    ControlSize(ControlSize),
    /// `.buttonBorderShape(_:)`, inherited by bordered buttons below.
    ButtonBorderShape(ButtonBorderShape),
    /// `.menuIndicator(_:)` / `\.menuIndicatorVisibility`, inherited by menu pickers below.
    MenuIndicator(IndicatorVisibility),
    /// The resolved redaction of this subtree: `.redacted(reason:)`, `.privacySensitive()` under `.privacy`, and
    /// `.unredacted()` (`null`).
    Redacted(Option<RedactionStyle>),
    /// The resolved `\.symbolVariants` (`.symbolVariant(_:)` adds to the inherited set). Empty means none.
    SymbolVariant(Vec<SymbolVariantPart>),
    /// `.symbolEffect(_:options:isActive:)` / `(_:options:value:)`: the effect's resting state.
    SymbolEffect(SymbolEffectMod),
    /// `.preferredColorScheme(_:)`. The guest puts the resolved preference on the root node; the host renders the
    /// whole window in it.
    PreferredColorScheme(crate::Appearance),
    /// `.symbolRenderingMode(_:)`.
    SymbolRenderingMode(Option<SymbolMode>),
    /// `.symbolVariableValueMode(_:)`.
    SymbolVariableValueMode(Option<SymbolVariable>),
    /// `.symbolColorRenderingMode(_:)`.
    SymbolColorRenderingMode(Option<SymbolColorMode>),
    /// `.allowedDynamicRange(_:)`.
    AllowedDynamicRange(Option<DynamicRange>),
    /// `.strikethrough(_:pattern:color:)`. The bool overload stays `strikethrough`.
    StrikethroughStyle(Box<LineStyle>),
    /// `.animation` / `withAnimation` (section P). `None` disables animation for this subtree.
    Animation(Option<Box<AnimationSpec>>),
    /// `.transition` (section P): insertion and removal effects.
    Transition(Box<TransitionSpec>),
    /// `.matchedGeometryEffect` (section P).
    MatchedGeometry(Box<MatchedGeometryMod>),
    /// `.contentTransition` (section P), inherited by `text` and `image` descendants.
    ContentTransition(ContentTransitionKind),
    /// Accessibility semantics (section U). One partial record per call; the host merges them.
    Accessibility(Box<AccessibilityMod>),
    /// `.fixedSize` (section AA).
    FixedSize(FixedSize),
    /// `.hidden()`: laid out, not drawn, not hit-tested, hidden from accessibility (section AA).
    Hidden,
    /// `.zIndex(_:)`: front-to-back order among siblings (section AA).
    ZIndex(f64),
    /// `.position(x:y:)`: centers the view at (x, y) in a frame that fills the proposal (section AA).
    Position(Offset),
    /// `.ignoresSafeArea` / `.edgesIgnoringSafeArea` (section AA).
    IgnoresSafeArea(IgnoresSafeArea),
    /// `.safeAreaInset` (section AA).
    SafeAreaInset(Box<SafeAreaInset>),
    /// `.safeAreaPadding`: lengths resolved onto each edge (section AA).
    SafeAreaPadding(Edges),
    /// `.contentShape` (section AA).
    ContentShape(Box<ContentShapeMod>),
    /// `.allowsHitTesting(_:)` (section AA).
    AllowsHitTesting(bool),
    /// `.rotation3DEffect(_:axis:anchor:anchorZ:perspective:)`.
    Rotation3d(Box<Rotation3dMod>),
    /// `.aspectRatio(_:contentMode:)` on any view (section AA).
    AspectRatio(AspectRatio),
    /// `.coordinateSpace(_:)`: names this view's frame for `frame(in: .named(_))` and gestures (section AA).
    CoordinateSpace(String),
}
