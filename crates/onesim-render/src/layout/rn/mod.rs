//! React Native layout: Fabric's flat props -> Yoga-style flexbox (via taffy) -> `Scene`.
//!
//! Node ids in the scene are the reactTags; every RN box has `tag = Some(tag)` so the scene's
//! hit test returns the deepest tag under a point (`action` stays for real native actions: nav back, tabs). Content starts at y=0 (RN handles safe areas).

use crate::effects::Composite;
use crate::layout::common::{ease_out_spec, spring_spec, switch_style, tinted, Embedded, ModalLayers, NavBack, Placement, SceneParams, TabBar, TabBarItem, KNOB, SWITCH, TAB_BAR_INSET};
use crate::layout::swiftui::{rn_nav_bar, rn_nav_height, rn_tab_bar};
use crate::scene::{Color, Glyph, ImageRun, Node, NodeAnim, Rect, Role, Scene, ScrollInfo, Shadow, SheetInfo, SnapAlignment, TextRun};
use crate::text::{FontSpec, Fonts, Span, TextAlign};
use serde_json::Value;
use onesim_protocol::{Appearance, IosVersion, TransitionEffect, TransitionSpec, ViewKind, ViewNode, VisualOp, EXPO_UI_HOST, EXPO_UI_RN_HOST, SKIA_PROP, SKIA_VIEW};
use std::collections::BTreeSet;
use taffy::prelude::*;
use taffy::compute_leaf_layout;

/// Text leaf: what the measure function and the painter need.
#[derive(Clone)]
struct Text {
    text: String,
    spec: FontSpec,
    color: Color,
    strike: bool,
    /// Text input: one line unless multiline, never shorter than a line.
    field: bool,
    single: bool,
    /// Intrinsic size of a control (`RCTSwitch`).
    fixed: Option<(f32, f32)>,
    spans: Vec<Span>,
    explicit_lh: bool,
    font_padding: (f32, f32),
}

#[allow(clippy::large_enum_variant)] // `Text` holds styled spans.
enum Leaf<'a> {
    Text(Text),
    ExpoHost { content: &'a ViewNode, width: bool, height: bool },
}

struct Item<'a> {
    node: &'a ViewNode,
    props: &'a Value,
    id: NodeId,
    kids: Vec<Item<'a>>,
    /// `RNSScreen` / `RNSModalScreen` with a visible header.
    header: Option<Header>,
    /// Native stack screen metadata (`nav_screen` transition & swipe-back under-screen).
    screen: Option<ScreenMeta<'a>>,
    /// Interactive swipe-back stack tag on `RNSScreenStack`.
    stack_back: Option<u64>,
    /// `RNSTabsHostIOS`.
    tabs: Option<Tabs>,
}

impl<'a> Item<'a> {
    fn new(node: &'a ViewNode, props: &'a Value, id: NodeId, kids: Vec<Item<'a>>) -> Self {
        Item { node, props, id, kids, header: None, screen: None, stack_back: None, tabs: None }
    }
}

struct ScreenMeta<'a> {
    stack: String,
    depth: usize,
    can_swipe: bool,
    under: Option<Box<Item<'a>>>,
}

struct StackHandover<'a> {
    id: String,
    prev_title: Option<String>,
    depth: usize,
    can_swipe: bool,
    prev_screen: Option<&'a ViewNode>,
}

/// Native stack header of a screen (`RNSScreenStackHeaderConfig`).
struct Header {
    stack: String,
    title: Option<String>,
    large: bool,
    back: Option<String>,
}

/// `RNSTabsHostIOS`: the shared tab bar, unless hidden.
struct Tabs {
    bar: TabBar,
    hidden: bool,
}

fn tabs_info(cx: &mut Cx, p: &Value, children: &[ViewNode]) -> Tabs {
    let screens = children.iter().filter(|c| rn_component(c) == "RNSTabsScreenIOS");
    let items: Vec<TabBarItem> = screens
        .filter_map(|c| match &c.kind {
            ViewKind::Rn { props, .. } => {
                let img = |k: &str| props.get(k).and_then(|i| i.get("path")).and_then(Value::as_str).map(str::to_owned);
                Some(TabBarItem {
                    key: prop_str(props, "screenKey").unwrap_or_default(),
                    title: prop_str(props, "title").unwrap_or_default(),
                    icon: img("__simcoreIconImage"),
                    selected_icon: img("__simcoreSelectedIconImage"),
                    symbol: prop_str(props, "iconResourceName").filter(|_| props.get("iconType").and_then(Value::as_str) == Some("sfSymbol")),
                    badge: None,
                    action: None,
                })
            }
            _ => None,
        })
        .collect();
    let want = p.get("navStateRequest").and_then(|n| n.get("selectedScreenKey")).and_then(Value::as_str);
    let selected = items.iter().position(|t| Some(t.key.as_str()) == want).unwrap_or(0);
    Tabs { bar: TabBar { items, selected, tint: cx.color(p.get("tabBarTintColor")) }, hidden: p.get("tabBarHidden").and_then(Value::as_bool) == Some(true) }
}

#[derive(Clone, Copy, PartialEq, Default)]
struct SpanStyle {
    color: Option<[u8; 3]>,
    weight: Option<u16>,
    size: Option<f32>,
    mono: bool,
    family: Option<&'static str>,
    italic: bool,
}

/// Cut `text` at every styled-range edge: one run per piece, styled by the (last) range covering it, else the paragraph's.
fn runs(text: &str, ranges: &[(usize, usize, SpanStyle)], spec: &FontSpec, base: Color) -> Vec<Span> {
    if ranges.is_empty() {
        return vec![];
    }
    let mut cuts: Vec<usize> = vec![0, text.len()];
    cuts.extend(ranges.iter().flat_map(|r| [r.0, r.1]).filter(|c| *c <= text.len() && text.is_char_boundary(*c)));
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .map(|w| {
            let st = ranges.iter().rfind(|r| r.0 <= w[0] && w[1] <= r.1).map(|r| r.2).unwrap_or_default();
            let color = st.color.map_or(base, |c| Color::rgba(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, base.a));
            Span { pt: st.size.unwrap_or(spec.pt), weight: st.weight.unwrap_or(spec.weight), color, mono: st.mono, family: st.family.or(spec.family), italic: st.italic, ..Span::basic(text[w[0]..w[1]].to_string(), 0.0, 0, color) }
        })
        .collect()
}

fn rn_component(n: &ViewNode) -> &str {
    match &n.kind {
        ViewKind::Rn { component, .. } => component,
        _ => "",
    }
}

/// Props of a screen's `RNSScreenStackHeaderConfig` child.
fn screen_header(screen: &ViewNode) -> Option<&Value> {
    let ViewKind::Rn { children, .. } = &screen.kind else { return None };
    children.iter().find(|c| rn_component(c) == "RNSScreenStackHeaderConfig").and_then(|c| match &c.kind {
        ViewKind::Rn { props, .. } => Some(props.as_ref()),
        _ => None,
    })
}

fn prop_str(p: &Value, k: &str) -> Option<String> {
    p.get(k).and_then(Value::as_str).map(str::to_owned)
}

/// Safe-area insets (top, bottom) the guest also derives from the viewport height.
fn insets(h: f64) -> (f64, f64) {
    match h as u32 {
        874 => (62.0, 34.0),
        852 => (59.0, 34.0),
        844 => (47.0, 34.0),
        812 => (44.0, 34.0),
        _ => (20.0, 0.0),
    }
}

fn viewport_insets(params: &SceneParams) -> (f64, f64) {
    if params.device.android {
        (params.device.safe_top, params.device.safe_bottom)
    } else {
        insets(params.viewport.1)
    }
}

/// CSS color strings (`#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, a few names).
mod controls;
mod layout_animation;
mod status_bar;
mod style;

use controls::{android_blur_tint, android_switch, blur_spec, image_dest, text_field, ANDROID_ACCENT, REFRESH_H, REFRESH_SPINNER, REFRESH_TINT};
use style::{corner_radius, css_color, num, style, weight, BORDER_COLOR_KEYS};
struct Cx<'a, 'f> {
    tree: TaffyTree<Leaf<'a>>,
    notes: BTreeSet<String>,
    scale: f64,
    dark: bool,
    android: bool,
    fonts: &'f mut Fonts,
    /// Visible `RCTModalHostView`s: laid out against the viewport and painted last.
    modals: Vec<Item<'a>>,
    embedded_modals: ModalLayers,
    viewport_insets: (f64, f64),
    /// Safe-area insets (top, bottom) from the viewport height.
    insets: (f64, f64),
    /// Top inset applied to auto-adjusting scroll views under a stack header.
    inset_top: f64,
    /// Accumulated `rotate`/`rotateZ` of ancestors that used `ImageRun.rotation`.
    rot: f32,
    /// Current interactive left-edge swipe-back position (if any).
    nav_back_x: Option<f64>,
    /// True while building an under-screen for interactive swipe-back parallax.
    in_under: bool,
    /// Current vertical scroll offset of enclosing scroll view (used by `PullToRefreshView`).
    pull_y: f64,
    /// Hand-over from a stack to its top screen.
    stack: Option<StackHandover<'a>>,
    /// The container being built lays its children out in a row.
    parent_row: bool,
    /// Tallest `lineHeight` of a nested span of the paragraph being collected.
    span_lh: f32,
    /// Core `SafeAreaView`s: padded by the part of the safe-area insets they overlap (after a first layout pass).
    safe: Vec<NodeId>,
    /// Fonts the app loaded (expo-font), from the root's `__simcoreFonts`: alias -> font file paths.
    loaded_fonts: Vec<(String, Vec<String>)>,
    /// Enclosing `ExpoGlassEffect_GlassContainer`: `(node_id, spacing_pt)`.
    glass_container: Option<(String, f32)>,
}

impl<'a, 'f> Cx<'a, 'f> {
    fn new(params: &SceneParams, fonts: &'f mut Fonts, insets: (f64, f64)) -> Self {
        let mut tree = TaffyTree::new();
        tree.disable_rounding();
        Self { tree, notes: BTreeSet::new(), scale: params.scale.max(1.0), dark: params.appearance == Appearance::Dark,
            android: params.device.android, fonts, modals: vec![], embedded_modals: ModalLayers::default(),
            viewport_insets: viewport_insets(params), insets, inset_top: 0.0, rot: 0.0,
            nav_back_x: params.chrome.nav_back_x, in_under: false, pull_y: 0.0, stack: None,
            parent_row: false, span_lh: 0.0, safe: vec![], loaded_fonts: vec![], glass_container: None }
    }

    /// The loaded font a `fontFamily` names, as iOS resolves it once expo-font registered the files: an alias (its
    /// face nearest the asked weight and style), or a family or PostScript name inside any loaded file. `None`: the
    /// system font.
    fn custom_family(&mut self, p: &Value) -> Option<&'static str> {
        let name = p.get("fontFamily").and_then(Value::as_str)?;
        let italic = p.get("fontStyle").and_then(Value::as_str) == Some("italic");
        resolve_family(self.fonts, &self.loaded_fonts, name, weight(p), italic)
    }
    /// `RNCSafeAreaView` / `RNSSafeAreaView` `edges` set to `additive` (or `true`) add the inset to the padding.
    fn safe_padding(&self, p: &Value, st: &mut Style) {
        let on = |side: &str| p.get("edges").and_then(|e| e.get(side)).is_some_and(|v| v.as_bool() == Some(true) || v.as_str() == Some("additive"));
        let pad = |side: &str, extra: f64| {
            let base = num(p, &format!("padding{side}")).or(num(p, if matches!(side, "Top" | "Bottom") { "paddingVertical" } else { "paddingHorizontal" })).or(num(p, "padding")).unwrap_or(0.0);
            length((base + extra) as f32)
        };
        if on("top") {
            st.padding.top = pad("Top", self.insets.0);
        }
        if on("bottom") {
            st.padding.bottom = pad("Bottom", self.insets.1);
        }
    }

    fn note(&mut self, m: impl Into<String>) {
        self.notes.insert(m.into());
    }

    /// RN colors are 0xAARRGGBB numbers (`processColor`); anything else is ignored and reported once.
    fn color(&mut self, v: Option<&Value>) -> Option<Color> {
        let v = v.filter(|v| !v.is_null())?;
        let Some(n) = v.as_u64().or(v.as_i64().map(|i| i as u32 as u64)).filter(|n| *n <= u32::MAX as u64) else {
            self.note("unsupported_color: non-numeric color (PlatformColor/DynamicColorIOS?) ignored");
            return None;
        };
        let c = |shift: u32| ((n >> shift) & 0xff) as f32 / 255.0;
        Some(Color::rgba(c(16), c(8), c(0), c(24)))
    }

    fn line_h(&self, size: f32) -> f32 {
        let s = self.scale as f32;
        let ratio = if self.android { 2400.0 / 2048.0 } else { 1.1934 };
        (size * ratio * s).ceil() / s
    }

    /// Text of a paragraph subtree; `RCTVirtualText` spans that restyle color, weight, size or family become spans
    /// (inherited by nested spans).
    // ponytail: per-span letterSpacing and underline are ignored; `numberOfLines` always ellipsizes at the tail.
    fn collect(&mut self, n: &ViewNode, out: &mut String, spans: &mut Vec<(usize, usize, SpanStyle)>, inherit: SpanStyle, transform: Option<&str>) {
        let ViewKind::Rn { component, props, children } = &n.kind else { return };
        let mut inh = inherit;
        let transform = props.get("textTransform").and_then(Value::as_str).or(transform);
        if component == "RCTVirtualText" {
            if let Some(c) = self.color(props.get("color")) {
                inh.color = Some([(c.r * 255.0).round() as u8, (c.g * 255.0).round() as u8, (c.b * 255.0).round() as u8]);
            }
            if props.get("fontWeight").is_some_and(|w| !w.is_null()) {
                inh.weight = Some(weight(props));
            }
            if let Some(sz) = num(props, "fontSize") {
                inh.size = Some(sz as f32);
            }
            self.span_lh = self.span_lh.max(num(props, "lineHeight").unwrap_or(0.0) as f32);
            if props.get("fontFamily").and_then(Value::as_str).is_some_and(|f| f.contains("mono")) {
                inh.mono = true;
            }
            if let Some(f) = self.custom_family(props) {
                inh.family = Some(f);
            }
            match props.get("fontStyle").and_then(Value::as_str) {
                Some("italic") => inh.italic = true,
                Some("normal") => inh.italic = false,
                _ => {}
            }
        }
        if component == "RCTRawText" {
            let t = props.get("text").and_then(Value::as_str).unwrap_or("");
            let t = match transform {
                Some("uppercase") => t.to_uppercase(),
                Some("lowercase") => t.to_lowercase(),
                _ => t.to_string(),
            };
            if inh != SpanStyle::default() {
                spans.push((out.len(), out.len() + t.len(), inh));
            }
            out.push_str(&t);
        }
        for c in children {
            self.collect(c, out, spans, inh, transform);
        }
    }


    fn text(&mut self, node: &ViewNode, p: &Value) -> Text {
        let mut text = String::new();
        let mut spans = vec![];
        self.span_lh = 0.0;
        // A paragraph's fontStyle is inherited like a span's, so a nested `fontStyle: 'normal'` span can undo it.
        let italic = p.get("fontStyle").and_then(Value::as_str) == Some("italic");
        self.collect(node, &mut text, &mut spans, SpanStyle { italic, ..SpanStyle::default() }, None);
        let lines = num(p, "numberOfLines").filter(|n| *n >= 1.0).map(|n| n as usize);
        let size = num(p, "fontSize").unwrap_or(14.0) as f32;
        let align = match p.get("textAlign").and_then(Value::as_str) {
            Some("center") => TextAlign::Center,
            Some("right") => TextAlign::Trailing,
            _ => TextAlign::Leading,
        };
        let density = self.scale as f32;
        // React Native's Android TextAttributes rounds the effective font size up in pixels.
        let glyph_size = if self.android { (size * density).ceil() / density } else { size };
        let mut spec = FontSpec::new(glyph_size, self.line_h(glyph_size), weight(p), align);
        let mut font_padding = (0.0, 0.0);
        if self.android {
            spec.android = true;
            spec.tracking = num(p, "letterSpacing").map_or(0.0, |spacing| spacing as f32 / size);
            // Roboto's Android 17 font extents, rounded per edge like FontMetricsInt.
            // The extra top placement also accounts for the bundled renderer's baseline.
            if p.get("includeFontPadding").and_then(Value::as_bool) != Some(false) {
                let px = glyph_size * density;
                let height = (px * (2163.0 / 2048.0)).ceil() + (px * (555.0 / 2048.0)).ceil();
                let extra = (height - (spec.line_height * density).round()).max(0.0);
                let top = (px * 0.15).round().min(extra);
                font_padding = (top / density, (extra - top) / density);
            }
        }
        spec.mono = p.get("fontFamily").and_then(Value::as_str).is_some_and(|f| f.contains("mono"));
        spec.family = self.custom_family(p);
        spec.pitch = spec.line_height; // RN lines are one font line height apart (SwiftUI's 22/17 leading does not apply)
        // A nested span's lineHeight replaces the paragraph's for the lines it sits on; applied to the whole paragraph (ponytail).
        if let Some(lh) = Some(self.span_lh as f64).filter(|l| *l > 0.0).or(num(p, "lineHeight").filter(|l| *l > 0.0)) {
            (spec.line_height, spec.pitch) = (lh as f32, lh as f32);
        }
        spec.lines = lines;
        spec.fixed_pitch = self.span_lh > 0.0 || num(p, "lineHeight").is_some_and(|l| l > 0.0);
        let color = self.color(p.get("color")).unwrap_or(Color::rgba(0.0, 0.0, 0.0, 1.0));
        let spans = runs(&text, &spans, &spec, color);
        let strike = p.get("textDecorationLine").and_then(Value::as_str).is_some_and(|d| d.contains("line-through"));
        Text { text, spec, color, strike, field: false, single: false, fixed: None, spans, explicit_lh: !self.android && num(p, "lineHeight").is_some(), font_padding }
    }

    fn build(&mut self, node: &'a ViewNode) -> Option<Item<'a>> {
        let ViewKind::Rn { component, props, children } = &node.kind else { return None };
        let modal = component == "RCTModalHostView";
        if modal && props.get("visible").and_then(Value::as_bool) == Some(false) {
            return None;
        }
        let modal_index = self.modals.len();
        let input = is_text_input(component);
        match component.as_str() {
            "RCTRawText" | "RCTVirtualText" => return None,
            "RootView" | "RCTView" | "RCTScrollView" | "RCTScrollContentView" | "RCTImageView" | "RCTText" | "RCTSwitch"
            | "RCTModalHostView" | "RNSScreenStack" | "RNSScreen" | "RNSModalScreen" | "RNSScreenContentWrapper" | "RNSTabsHostIOS"
            | "RNSTabsScreenIOS" | "RNCSafeAreaProvider" | "RNCSafeAreaView" | "RNSSafeAreaView"
            | "ViewManagerAdapter_ExpoVideo_VideoAirPlayButtonView" | "ViewManagerAdapter_ExpoVideo_VideoView"
            | "ViewManagerAdapter_ExpoImage" | "ViewManagerAdapter_SymbolModule" | "RNGestureHandlerButton" | "RNGestureHandlerRootView"
            | "ActivityIndicatorView" | "PullToRefreshView" | "SafeAreaView" | "ViewManagerAdapter_ExpoLinearGradient" | "ViewManagerAdapter_ExpoBlur_ExpoBlurView"
            | "AndroidSwitch" | "AndroidProgressBar" | "AndroidHorizontalScrollView" | "AndroidHorizontalScrollContentView" | "AndroidSwipeRefreshLayout"
            | SKIA_VIEW => {}
            EXPO_UI_HOST | EXPO_UI_RN_HOST => {}
            // Drawn by the host from the screen's header props.
            "RNSScreenStackHeaderConfig" | "RNSScreenStackHeaderSubview" => return None,
            c if c.starts_with("ViewManagerAdapter_ExpoGlassEffect_") => {}
            c if crate::rn_svg::is_svg_view(c) => {}
            // Elements outside an Svg draw nothing (react-native-svg needs the Svg's context).
            c if crate::rn_svg::is_svg_component(c) => return None,
            _ if input => {}
            other => self.note(format!("unsupported_component: {other}")),
        }
        let mut st = style(props);
        // Yoga measures a row item's flex basis at most as wide as the container, taffy at max-content (which would
        // overflow wrapping text): a growing item without a size starts from 0 instead.
        if self.parent_row && st.flex_grow > 0.0 && props.get("width").is_none() && props.get("flexBasis").is_none() && props.get("flex").is_none() {
            st.flex_basis = length(0.0);
        }
        let row = matches!(st.flex_direction, FlexDirection::Row | FlexDirection::RowReverse);
        if component == "RCTScrollContentView" && props.get("width").is_none() {
            // Yoga sizes a vertical scroll view's content to the scroll view's width.
            st.size.width = percent(1.0);
        }
        if component == "AndroidTextInput" {
            for (side, specific) in [(&mut st.padding.top, "paddingTop"), (&mut st.padding.bottom, "paddingBottom")] {
                if props.get(specific).or_else(|| props.get("paddingVertical")).or_else(|| props.get("padding")).is_none() {
                    *side = length(8.0);
                }
            }
        }
        if matches!(component.as_str(), "RNCSafeAreaView" | "RNSSafeAreaView") {
            self.safe_padding(props, &mut st);
        }
        // iOS puts the refresh control above the content (drawn by the scroll view), outside the content flow.
        if component == "PullToRefreshView" {
            st.position = Position::Absolute;
            st.size = taffy::Size { width: percent(1.0), height: length(0.0) };
        }
        if component == EXPO_UI_HOST {
            let content = children.first()?;
            let width = props.get("matchContentsHorizontal").and_then(Value::as_bool).unwrap_or(false);
            let height = props.get("matchContentsVertical").and_then(Value::as_bool).unwrap_or(false);
            let id = self.tree.new_leaf_with_context(st, Leaf::ExpoHost { content, width, height }).ok()?;
            return Some(Item::new(node, props, id, vec![]));
        }
        if crate::rn_svg::is_svg_view(component) {
            // The host draws the whole Svg (its RNSVG* children are not views of the layout).
            let id = self.tree.new_leaf(st).ok()?;
            return Some(Item::new(node, props, id, vec![]));
        }
        if component == "RCTText" {
            let t = self.text(node, props);
            let id = self.tree.new_leaf_with_context(st, Leaf::Text(t)).ok()?;
            return Some(Item::new(node, props, id, vec![]));
        }
        if input {
            let mut t = self.text(node, props);
            let value = props.get("__simcoreText").and_then(Value::as_str).unwrap_or("");
            t.text = if value.is_empty() {
                props.get("placeholder").and_then(Value::as_str).unwrap_or("").to_string()
            } else if props.get("secureTextEntry").and_then(Value::as_bool) == Some(true) {
                "\u{2022}".repeat(value.chars().count())
            } else {
                value.to_string()
            };
            (t.field, t.single) = (true, component != "RCTMultilineTextInputView" && props.get("multiline").and_then(Value::as_bool) != Some(true));
            let id = self.tree.new_leaf_with_context(st, Leaf::Text(t)).ok()?;
            return Some(Item::new(node, props, id, vec![]));
        }
        if matches!(component.as_str(), "RCTSwitch" | "AndroidSwitch") {
            let t = Text {
                text: String::new(),
                spec: FontSpec::new(14.0, 17.0, 400, TextAlign::Leading),
                color: Color::rgba(0.0, 0.0, 0.0, 1.0),
                strike: false,
                field: false,
                single: false,
                fixed: Some(if component == "AndroidSwitch" { (38.0, 24.0) } else { (SWITCH.0 as f32, SWITCH.1 as f32) }),
                spans: vec![],
                explicit_lh: false,
                font_padding: (0.0, 0.0),
            };
            let id = self.tree.new_leaf_with_context(st, Leaf::Text(t)).ok()?;
            return Some(Item::new(node, props, id, vec![]));
        }
        // Native containers draw one child: a stack its top screen, a tab host the selected tab.
        let mut tabs = None;
        let mut stack_back = None;
        let mut picked: Vec<&'a ViewNode> = children.iter().collect();
        if component == "RNSScreenStack" {
            let screens: Vec<&ViewNode> = children.iter().filter(|c| matches!(rn_component(c), "RNSScreen" | "RNSModalScreen")).collect();
            let depth = screens.len();
            let prev_node = depth.checked_sub(2).and_then(|i| screens.get(i)).copied();
            let prev_title = prev_node.and_then(screen_header).and_then(|h| prop_str(h, "title"));
            let top_props = screens.last().and_then(|s| match &s.kind { ViewKind::Rn { props, .. } => Some(props.as_ref()), _ => None });
            let is_modal_pres = top_props.and_then(|p| p.get("stackPresentation")).and_then(Value::as_str).is_some_and(|s| matches!(s, "modal" | "transparentModal" | "fullScreenModal" | "formSheet"))
                || screens.last().is_some_and(|s| rn_component(s) == "RNSModalScreen");
            let can_swipe = depth > 1
                && !is_modal_pres
                && top_props.and_then(|p| p.get("gestureEnabled")).and_then(Value::as_bool) != Some(false)
                && top_props.and_then(|p| p.get("preventNativeDismiss")).and_then(Value::as_bool) != Some(true);
            if can_swipe {
                stack_back = node.id.parse().ok();
            }
            self.stack = Some(StackHandover {
                id: node.id.clone(),
                prev_title: prev_title.filter(|_| depth > 1),
                depth,
                can_swipe,
                prev_screen: prev_node.filter(|_| !self.in_under && self.nav_back_x.is_some() && can_swipe),
            });
            picked = screens.last().copied().into_iter().collect();
        } else if component == "RNSTabsHostIOS" {
            let t = tabs_info(self, props, children);
            picked = children.iter().filter(|c| rn_component(c) == "RNSTabsScreenIOS").skip(t.bar.selected).take(1).collect();
            tabs = Some(t);
        }
        let mut header = None;
        let mut screen_meta = None;
        if matches!(component.as_str(), "RNSScreen" | "RNSModalScreen") {
            if let Some(handover) = self.stack.take() {
                if let Some(hp) = screen_header(node) {
                    let flag = |k: &str| hp.get(k).and_then(Value::as_bool) == Some(true);
                    if !flag("hidden") {
                        let back = if flag("hideBackButton") { None } else { prop_str(hp, "backTitle").filter(|t| !t.is_empty()).or(handover.prev_title) };
                        header = Some(Header { stack: handover.id.clone(), title: prop_str(hp, "title"), large: flag("largeTitle"), back });
                    }
                }
                if !self.in_under && handover.depth > 0 {
                    let under = handover.prev_screen.and_then(|u| {
                        let prev_in = std::mem::replace(&mut self.in_under, true);
                        self.stack = Some(StackHandover {
                            id: handover.id.clone(),
                            prev_title: None,
                            depth: 0,
                            can_swipe: false,
                            prev_screen: None,
                        });
                        let built = self.build(u);
                        self.stack = None;
                        self.in_under = prev_in;
                        built.map(Box::new)
                    });
                    screen_meta = Some(ScreenMeta {
                        stack: handover.id,
                        depth: handover.depth,
                        can_swipe: handover.can_swipe,
                        under,
                    });
                }
            }
        }
        // The tab bar (83 pt with its safe area) is the bottom safe-area inset of the tab's content.
        let saved_insets = self.insets;
        let is_sheet_modal = modal && !self.android && matches!(props.get("presentationStyle").and_then(Value::as_str), Some("pageSheet" | "formSheet"));
        if is_sheet_modal {
            self.insets = (0.0, self.viewport_insets.1);
        } else if modal {
            self.insets = self.viewport_insets;
        } else if tabs.as_ref().is_some_and(|t| !t.hidden) {
            self.insets.1 = TAB_BAR_INSET;
        }
        let saved_row = std::mem::replace(&mut self.parent_row, row);
        let kids: Vec<Item> = picked.into_iter().filter_map(|c| self.build(c)).collect();
        (self.insets, self.parent_row) = (saved_insets, saved_row);
        let ids: Vec<NodeId> = kids.iter().map(|k| k.id).collect();
        let id = self.tree.new_with_children(st, &ids).ok()?;
        if component == "SafeAreaView" {
            self.safe.push(id);
        }
        let mut item = Item::new(node, props, id, kids);
        (item.header, item.screen, item.stack_back, item.tabs) = (header, screen_meta, stack_back, tabs);
        if modal {
            self.modals.insert(modal_index, item);
            return None;
        }
        Some(item)
    }

    /// Lay out the subtree at `id` as a root of `w` x `h` points. Core `SafeAreaView`s then get the part of the
    /// insets they overlap as padding (replacing their own, like RN's SafeAreaView shadow node) and it is laid out again.
    fn compute(&mut self, id: NodeId, w: f64, h: f64, params: &SceneParams) {
        self.compute_pass(id, w, h, params);
        let mut again = false;
        for s in self.safe.clone() {
            let (mut y, mut n) = (0.0, s);
            loop {
                y += self.tree.layout(n).map_or(0.0, |l| l.location.y as f64);
                match self.tree.parent(n) {
                    Some(p) => n = p,
                    None => break,
                }
            }
            if n != id {
                continue;
            }
            // ponytail: ancestors' scroll offsets are ignored (a SafeAreaView inside a scrolled ScrollView pads as if unscrolled).
            let sh = self.tree.layout(s).map_or(0.0, |l| l.size.height as f64);
            let (top, bottom) = ((self.insets.0 - y).clamp(0.0, self.insets.0), (y + sh - (h - self.insets.1)).clamp(0.0, self.insets.1));
            let mut st = self.tree.style(s).cloned().unwrap_or_default();
            st.padding = taffy::Rect { left: length(0.0), right: length(0.0), top: length(top as f32), bottom: length(bottom as f32) };
            let _ = self.tree.set_style(s, st);
            again = true;
        }
        if again {
            self.compute_pass(id, w, h, params);
        }
    }

    fn paint_modals(&mut self, params: &SceneParams, out: &mut Vec<Node>) {
        let (w, h) = params.viewport;
        let bg = if self.dark { 0.0 } else { 1.0 };
        let saved_insets = std::mem::replace(&mut self.insets, self.viewport_insets);
        self.embedded_modals.paint(out);
        for modal in std::mem::take(&mut self.modals) {
            let transparent = modal.props.get("transparent").and_then(Value::as_bool) == Some(true);
            let anim_type = modal.props.get("animationType").and_then(Value::as_str);
            let pres_style = modal.props.get("presentationStyle").and_then(Value::as_str);
            let is_sheet = !self.android && matches!(pres_style, Some("pageSheet" | "formSheet"));
            if is_sheet {
                let top = (self.viewport_insets.0 + 10.0).min((h * 0.5).max(0.0));
                let pos = params.sheets.get(&modal.node.id).copied().unwrap_or_default();
                let cur_top = pos.top.unwrap_or(top);
                let sheet_h = (h - top).max(1.0);
                let mut scrim = Node::new(format!("{}#scrim", modal.node.id), "scrim");
                scrim.bounds = Rect { x: 0.0, y: 0.0, w, h };
                scrim.parent = Some(0);
                scrim.inspect = false;
                scrim.hit_block = true;
                scrim.fill = Some(Color::rgba(0.0, 0.0, 0.0, 0.20));
                if anim_type != Some("none") {
                    let fade = TransitionEffect { opacity: Some(0.0), ..Default::default() };
                    scrim.anim = Some(Box::new(NodeAnim {
                        transition: Some(TransitionSpec { insertion: fade.clone(), removal: fade, animation: Some(ease_out_spec(0.25)) }),
                        ..Default::default()
                    }));
                }
                out.push(scrim);
                self.compute(modal.id, w, sheet_h, params);
                let first = out.len();
                paint(self, &modal, (0.0, cur_top), 0, 1.0, params, out);
                if let Some(root) = out.get_mut(first) {
                    if !transparent {
                        root.fill = Some(Color::rgba(bg, bg, bg, 1.0));
                    }
                    root.radius = 40.0;
                    root.clip_radius = Some(40.0);
                    root.hit_block = true;
                    root.sheet = Some(SheetInfo { tops: vec![top], detent: 0, top: cur_top, dismiss: None, scrolls_first: true });
                    if pos.top.is_none() {
                        if let Some(tr) = modal_transition(anim_type, true, sheet_h) {
                            root.anim = Some(Box::new(NodeAnim { transition: Some(tr), ..Default::default() }));
                        }
                    }
                }
            } else {
                self.compute(modal.id, w, h, params);
                let first = out.len();
                paint(self, &modal, (0.0, 0.0), 0, 1.0, params, out);
                if let Some(root) = out.get_mut(first) {
                    if !transparent {
                        root.fill = Some(Color::rgba(bg, bg, bg, 1.0));
                    }
                    if let Some(tr) = modal_transition(anim_type, false, h) {
                        root.anim = Some(Box::new(NodeAnim { transition: Some(tr), ..Default::default() }));
                    }
                }
            }
            self.embedded_modals.paint(out);
        }
        self.insets = saved_insets;
    }

    fn compute_pass(&mut self, id: NodeId, w: f64, h: f64, params: &SceneParams) {
        let mut st = self.tree.style(id).cloned().unwrap_or_default();
        st.size = taffy::Size { width: length(w as f32), height: length(h as f32) };
        st.position = Position::Relative;
        let _ = self.tree.set_style(id, st);
        self.measure(id, (Some(w), Some(h)), params);
    }

    fn measure(&mut self, id: NodeId, available: (Option<f64>, Option<f64>), params: &SceneParams) {
        let (w, h) = (available.0.unwrap_or(params.viewport.0), available.1.unwrap_or(params.viewport.1));
        let scale = self.scale as f32;
        let fonts = &mut *self.fonts;
        let space = |value: Option<f64>| value.map_or(AvailableSpace::MaxContent, |size| AvailableSpace::Definite(size as f32));
        let _ = self.tree.compute_layout_with_measure(
            id,
            taffy::Size { width: space(available.0), height: space(available.1) },
            |inp, _, t, style| {
                compute_leaf_layout(inp, style, |_, _| 0.0, |known, avail| {
                    let t = match t {
                        None => return taffy::Size::ZERO,
                        Some(Leaf::Text(t)) => t,
                        Some(Leaf::ExpoHost { content, width, height }) => {
                            let limit = |known: Option<f32>, avail, max| {
                                known.map(f64::from).or(match avail {
                                    AvailableSpace::Definite(size) => Some(f64::from(size)),
                                    _ => Some(max),
                                })
                            };
                            let bounded = (limit(known.width, avail.width, w), limit(known.height, avail.height, h));
                            let (nw, nh) = expo_embed(content, bounded, params, fonts, None);
                            return taffy::Size {
                                width: known.width.unwrap_or(if *width { nw as f32 } else { 0.0 }),
                                height: known.height.unwrap_or(if *height { nh as f32 } else { 0.0 }),
                            };
                        }
                    };
                    if let Some((fw, fh)) = t.fixed {
                        return taffy::Size { width: known.width.unwrap_or(fw), height: known.height.unwrap_or(fh) };
                    }
                    let wrap = known.width.or(match avail.width {
                        AvailableSpace::Definite(w) => Some(w),
                        AvailableSpace::MinContent => Some(0.0),
                        // Yoga measures flex bases at most as wide as the container; the screen bounds any container.
                        AvailableSpace::MaxContent => Some(w as f32),
                    });
                    let (mw, mh) = fonts.measure(&t.text, &t.spec, if t.single { None } else { wrap }, &t.spans);
                    let mh = if t.field { mh.max(t.spec.line_height as f64) } else { mh };
                    // Yoga rounds text sizes up to the pixel grid.
                    let up = |x: f64| (x as f32 * scale).ceil() / scale;
                    // iOS paragraphs with an explicit lineHeight measure floor(h) + 1 device pixel: one pixel taller than
                    // h on the pixel grid (iOS 26.5, integer lineHeights), but only rounded up when h falls between
                    // pixels (iOS 27, NativeWind's rem-14 sizes: lineHeight 31.5 -> 31.67 pt at 3x, not 32).
                    let height = if t.explicit_lh {
                        ((mh as f32 * scale + 1e-3).floor() + 1.0) / scale
                    } else {
                        up(mh) + t.font_padding.0 + t.font_padding.1
                    };
                    taffy::Size { width: known.width.unwrap_or(up(mw)), height: known.height.unwrap_or(height) }
                })
            },
        );
    }
}

/// Modal layers use viewport coordinates and a virtual screen parent at index 0.
pub(super) fn embedded(
    root: &ViewNode,
    available: (Option<f64>, Option<f64>),
    params: &SceneParams,
    fonts: &mut Fonts,
) -> Embedded {
    let mut cx = Cx::new(params, fonts, (0.0, 0.0));
    let mut result = Embedded { size: (0.0, 0.0), nodes: vec![], modals: vec![] };
    let Some(item) = cx.build(root) else { return result };
    let mut style = cx.tree.style(item.id).cloned().unwrap_or_default();
    let size = |prop, limit: Option<f64>| {
        limit.filter(|_| item.props.get(prop).and_then(Value::as_bool) != Some(true)).map_or(auto(), |x| length(x as f32))
    };
    style.size.width = size("matchContentsHorizontal", available.0);
    style.size.height = size("matchContentsVertical", available.1);
    style.max_size.width = available.0.map_or(auto(), |x| length(x as f32));
    style.max_size.height = available.1.map_or(auto(), |y| length(y as f32));
    let _ = cx.tree.set_style(item.id, style);
    cx.measure(item.id, available, params);
    if let Ok(layout) = cx.tree.layout(item.id) {
        result.size = (f64::from(layout.size.width), f64::from(layout.size.height));
    }
    // The painter takes a parent index. Use a temporary parent and discard it before returning.
    result.nodes.push(Node::new("embedded", "layout"));
    paint(&mut cx, &item, (0.0, 0.0), 0, 1.0, params, &mut result.nodes);
    result.nodes.remove(0);
    if !cx.modals.is_empty() || !cx.embedded_modals.0.is_empty() {
        result.modals.push(Node::new("embedded", "layout"));
        cx.paint_modals(params, &mut result.modals);
        result.modals.remove(0);
    }
    result
}

fn expo_embed(
    content: &ViewNode,
    available: (Option<f64>, Option<f64>),
    params: &SceneParams,
    fonts: &mut Fonts,
    place: Option<Placement<'_>>,
) -> (f64, f64) {
    match content.kind {
        ViewKind::Compose { .. } => crate::layout::compose::embedded(content, available, params, fonts, place),
        _ => crate::layout::swiftui::embedded(content, available, params, fonts, place),
    }
}

/// `__simcoreFonts` on the root: `{alias: [path, ...]}` for every font the app loaded (protocol section H).
pub(crate) fn loaded_fonts(root_props: &Value) -> Vec<(String, Vec<String>)> {
    let Some(m) = root_props.get("__simcoreFonts").and_then(Value::as_object) else { return vec![] };
    m.iter().map(|(alias, paths)| (alias.clone(), paths.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect())).collect()
}

/// The loaded font a `fontFamily` names, as iOS resolves it once expo-font registered the files: an alias (its face
/// nearest the asked weight and style), or a family or PostScript name inside any loaded file. `None`: not a loaded
/// font (the system font, or a family the font database knows).
pub(crate) fn resolve_family(fonts: &mut Fonts, loaded: &[(String, Vec<String>)], name: &str, weight: u16, italic: bool) -> Option<&'static str> {
    if loaded.is_empty() {
        return None;
    }
    let w = i32::from(weight);
    if let Some((_, paths)) = loaded.iter().find(|(alias, _)| alias == name) {
        let found = paths
            .iter()
            .flat_map(|path| fonts.custom_faces(path).to_vec())
            .min_by_key(|f| (i32::from(f.weight) - w).abs() + if f.italic == italic { 0 } else { 1000 })
            .map(|f| f.family);
        if found.is_some() {
            return found;
        }
    }
    loaded.iter().flat_map(|(_, paths)| paths).find_map(|path| fonts.custom_faces(path).iter().find(|f| f.family == name || f.postscript == name).map(|f| f.family))
}

/// A react-native-svg `ForeignObject`'s React Native children laid out in `width` x `height` points and drawn at
/// `scale` (transparent where they draw nothing).
pub(crate) fn foreign_raster(children: &[ViewNode], width: f64, height: f64, scale: f64, appearance: Appearance, fonts: &mut Fonts, loaded: &[(String, Vec<String>)]) -> Option<tiny_skia::Pixmap> {
    let device = crate::device(crate::DEFAULT_DEVICE)?;
    let empty = Default::default();
    let sheets = Default::default();
    let params = SceneParams {
        viewport: (width, height),
        device,
        scale,
        appearance,
        dynamic_type: Default::default(),
        ios: Default::default(),
        scroll: &empty,
        sheets: &sheets,
        focus: None,
        overscroll: false,
        status_bar: false,
        chrome: Default::default(),
    };
    let mut cx = Cx::new(&params, fonts, (0.0, 0.0));
    cx.insets = (0.0, 0.0);
    cx.loaded_fonts = loaded.to_vec();
    let mut root = Node::new("foreign", "view");
    root.bounds = Rect { x: 0.0, y: 0.0, w: width, h: height };
    let mut nodes = vec![root];
    let items: Vec<Item> = children.iter().filter_map(|c| cx.build(c)).collect();
    let ids: Vec<NodeId> = items.iter().map(|i| i.id).collect();
    let id = cx.tree.new_with_children(Style::default(), &ids).ok()?;
    cx.compute(id, width, height, &params);
    for it in &items {
        paint(&mut cx, it, (0.0, 0.0), 0, 1.0, &params, &mut nodes);
    }
    let scene = Scene { size: (width, height), appearance, ios: Default::default(), nodes, unsupported_symbols: vec![], notes: vec![] };
    Some(crate::raster::render(&scene, cx.fonts, scale))
}

/// A react-native-svg `<Svg>`: its picture on the view's node, and a node per element that takes touches
/// (`responsible`) or reports its layout (`onSvgLayout`), framed by its client rect and hit by the Svg's hit test.
fn svg_view(cx: &mut Cx, svg: &ViewNode, (x, y, w, h): (f64, f64, f64, f64), rotation: f32, me: usize, n: &mut Node, params: &SceneParams) -> Vec<Node> {
    let loaded = std::mem::take(&mut cx.loaded_fonts);
    let appearance = if cx.dark { Appearance::Dark } else { Appearance::Light };
    let mut draw_foreign = |fonts: &mut Fonts, children: &[ViewNode], fw: f64, fh: f64, k: f64| foreign_raster(children, fw, fh, k, appearance, fonts, &loaded);
    let mut env = crate::rn_svg::Env { fonts: cx.fonts, loaded: &loaded, foreign: Some(&mut draw_foreign) };
    let drawn = crate::rn_svg::draw(svg, w, h, params.scale.max(1.0), &mut env);
    cx.loaded_fonts = loaded;
    let Some(drawn) = drawn else {
        cx.note("svg_failed: react-native-svg view could not be drawn");
        return vec![];
    };
    if let Some(pixmap) = drawn.pixmap {
        n.image = Some(ImageRun { pixmap, dest: Rect { x, y, w, h }, rotation, filter: 0, frames: None });
    }
    let mut wanted = vec![];
    fn walk(n: &ViewNode, out: &mut Vec<(u64, bool)>) {
        let ViewKind::Rn { props, children, .. } = &n.kind else { return };
        let responsible = props.get("responsible").and_then(Value::as_bool) == Some(true);
        if responsible || props.get("onSvgLayout").and_then(Value::as_bool) == Some(true) {
            if let Ok(t) = n.id.parse() {
                out.push((t, responsible));
            }
        }
        for c in children {
            walk(c, out);
        }
    }
    if let ViewKind::Rn { children, .. } = &svg.kind {
        for c in children {
            walk(c, &mut wanted);
        }
    }
    let shapes = drawn.shapes;
    wanted
        .into_iter()
        .map(|(tag, responsible)| {
            let mut e = Node::new(tag.to_string(), "svg_element");
            let r = shapes.client_rect(tag).unwrap_or([0.0, 0.0, 0.0, 0.0]);
            e.bounds = Rect { x: x + r[0], y: y + r[1], w: r[2].max(0.0), h: r[3].max(0.0) };
            e.parent = Some(me);
            e.tag = Some(tag);
            e.opacity = n.opacity;
            e.hit_off = !responsible;
            e.inspect = false;
            e.svg_hit = Some(std::sync::Arc::new(crate::rn_svg::SvgHit { shapes: shapes.clone(), origin: (x, y), tag }));
            e
        })
        .collect()
}

fn is_text_input(component: &str) -> bool {
    matches!(component, "RCTSinglelineTextInputView" | "RCTMultilineTextInputView" | "AndroidTextInput")
}

pub fn layout(root: &ViewNode, params: &SceneParams, fonts: &mut Fonts) -> Scene {
    match user_interface_style(root) {
        Some(appearance) if appearance != params.appearance => layout_in(root, &SceneParams { appearance, ..*params }, fonts),
        _ => layout_in(root, params, fonts),
    }
}

/// `Appearance.setColorScheme` (UIWindow.overrideUserInterfaceStyle, Android night mode): the guest puts the app's
/// override on the root as `__simcoreUserInterfaceStyle`, and the whole window, status bar and chrome included, takes it.
fn user_interface_style(root: &ViewNode) -> Option<Appearance> {
    let content = match &root.kind {
        ViewKind::Presentation { content, .. } => content,
        _ => root,
    };
    let ViewKind::Rn { props, .. } = &content.kind else { return None };
    match props.get("__simcoreUserInterfaceStyle").and_then(Value::as_str)? {
        "dark" => Some(Appearance::Dark),
        "light" => Some(Appearance::Light),
        _ => None,
    }
}

fn layout_in(root: &ViewNode, params: &SceneParams, fonts: &mut Fonts) -> Scene {
    let (layers, root): (&[onesim_protocol::Layer], &ViewNode) = match &root.kind {
        ViewKind::Presentation { content, layers } => (layers, content),
        _ => (&[], root),
    };
    let (w, h) = params.viewport;
    let dark = params.appearance == Appearance::Dark;
    let android = params.device.android;
    let root_props = match &root.kind { ViewKind::Rn { props, .. } => props, _ => &Value::Null };
    let mut cx = Cx::new(params, fonts, viewport_insets(params));
    cx.loaded_fonts = loaded_fonts(root_props);
    let bg = if dark { 0.0 } else { 1.0 };
    let mut screen = Node::new("root", "screen");
    screen.bounds = Rect { x: 0.0, y: 0.0, w, h };
    screen.fill = Some(Color::rgba(bg, bg, bg, 1.0));
    let mut nodes = vec![screen];
    if let Some(item) = cx.build(root) {
        // The surface root fills the viewport.
        cx.compute(item.id, w, h, params);
        paint(&mut cx, &item, (0.0, 0.0), 0, 1.0, params, &mut nodes);
    }
    cx.paint_modals(params, &mut nodes);
    // LayoutAnimation configured for this commit: every view of the app animates with it (not alerts or chrome).
    if let Some(a) = layout_animation::node_anim(root_props) {
        let a = Box::new(a);
        for n in nodes.iter_mut().skip(1).filter(|n| n.anim.is_none()) {
            n.anim = Some(a.clone());
        }
    }
    crate::glass::resolve_glass_groups(&mut nodes);
    crate::layout::swiftui::rn_alerts(params, cx.fonts, layers, &mut nodes);
    if android {
        if let ViewKind::Rn { props, .. } = &root.kind {
            if params.status_bar && props.get("__simcoreStatusBarHidden").and_then(Value::as_bool) != Some(true) {
                let light_icons = match props.get("__simcoreStatusBarStyle").and_then(Value::as_str) {
                    Some("light-content") => true,
                    Some("dark-content") => false,
                    _ => dark,
                };
                crate::chrome::android_status_bar(&mut nodes, params, cx.fonts, light_icons);
            }
        }
        crate::chrome::android_nav_handle(&mut nodes, params, dark);
    // With no KeyboardAvoidingView, the iOS keyboard covers the screen's bottom.
    } else if params.chrome.keyboard && nodes.iter().any(|n| n.field.is_some() && Some(n.id.as_str()) == params.focus) {
        let kb_h = crate::look::keyboard_height(params.device, params.ios);
        crate::chrome::keyboard(&mut nodes, w, h, kb_h, dark, params.chrome.shift, false, params.device,
            crate::look::look(params.ios));
    } else if params.device.safe_bottom > 0.0 && !dark
        && params.ios < IosVersion::Ios27 && !nodes.iter().any(|n| n.kind == "tabbar") {
        // Home indicator (measured on iOS 26.5: 144 x 4.7 pt, 13 pt above the bottom edge). ponytail: light only,
        // the dark references show none; it also dims/hides on iOS, which is not modelled. The iOS 27.2 references
        // (Expo Go 58) show none at all.
        let mut bar = Node::new("home_indicator", "home_indicator");
        bar.bounds = Rect { x: (w - 144.0) / 2.0, y: h - 13.0, w: 144.0, h: 4.7 };
        bar.parent = Some(0);
        bar.radius = 3.0;
        bar.fill = Some(Color::rgba(0.0, 0.0, 0.0, 0.61));
        bar.inspect = false;
        nodes.push(bar);
    }
    if !android {
        status_bar::draw(&mut nodes, params, cx.fonts, root_props);
        if let Some(island) = params.device.island {
            crate::chrome::island(&mut nodes, island);
        }
    }
    Scene {
        size: params.viewport,
        appearance: params.appearance,
        ios: params.ios,
        nodes,
        unsupported_symbols: vec![],
        notes: cx.notes.into_iter().collect(),
    }
}

/// A React Native transform angle in degrees: `"45deg"` or `"0.785rad"` (what Reanimated's CSS engine emits).
fn angle_deg(a: &str) -> Option<f32> {
    let a = a.trim();
    a.strip_suffix("deg").and_then(|v| v.trim().parse::<f32>().ok()).or_else(|| a.strip_suffix("rad").and_then(|v| v.trim().parse::<f32>().ok()).map(f32::to_degrees))
}

fn modal_transition(anim_type: Option<&str>, default_slide: bool, h: f64) -> Option<TransitionSpec> {
    let mode = anim_type.unwrap_or(if default_slide { "slide" } else { "none" });
    match mode {
        "slide" => {
            let eff = TransitionEffect { offset: Some([0.0, h]), ..Default::default() };
            Some(TransitionSpec { insertion: eff.clone(), removal: eff, animation: Some(spring_spec(0.35, 0.0)) })
        }
        "fade" => {
            let eff = TransitionEffect { opacity: Some(0.0), ..Default::default() };
            Some(TransitionSpec { insertion: eff.clone(), removal: eff, animation: Some(ease_out_spec(0.25)) })
        }
        _ => None,
    }
}

fn screen_transition(p: &Value, component: &str, w: f64, h: f64) -> (&'static str, Option<Box<NodeAnim>>, bool) {
    let stack_anim = p.get("stackAnimation").and_then(Value::as_str);
    let stack_pres = p.get("stackPresentation").and_then(Value::as_str);
    let transparent = stack_pres == Some("transparentModal");
    let is_modal_pres = matches!(stack_pres, Some("modal" | "transparentModal" | "fullScreenModal" | "formSheet")) || component == "RNSModalScreen";
    let custom_vertical = stack_anim == Some("slide_from_bottom")
        || (is_modal_pres && !matches!(stack_anim, Some("none" | "fade" | "fade_from_bottom")));
    let custom_fade = matches!(stack_anim, Some("fade" | "fade_from_bottom"));
    if stack_anim == Some("none") {
        let kind = if custom_vertical || custom_fade { "nav_modal_screen" } else { "nav_screen" };
        return (kind, None, transparent);
    }
    if custom_vertical {
        let eff = TransitionEffect { offset: Some([0.0, h]), ..Default::default() };
        let anim = Box::new(NodeAnim {
            transition: Some(TransitionSpec { insertion: eff.clone(), removal: eff, animation: Some(spring_spec(0.35, 0.0)) }),
            ..Default::default()
        });
        return ("nav_modal_screen", Some(anim), transparent);
    }
    if custom_fade {
        let off = (stack_anim == Some("fade_from_bottom")).then_some([0.0, 32.0]);
        let eff = TransitionEffect { opacity: Some(0.0), offset: off, ..Default::default() };
        let anim = Box::new(NodeAnim {
            transition: Some(TransitionSpec { insertion: eff.clone(), removal: eff, animation: Some(ease_out_spec(0.25)) }),
            ..Default::default()
        });
        return ("nav_modal_screen", Some(anim), transparent);
    }
    let eff = TransitionEffect { offset: Some([w, 0.0]), ..Default::default() };
    let anim = Box::new(NodeAnim {
        transition: Some(TransitionSpec { insertion: eff.clone(), removal: eff, animation: Some(spring_spec(0.35, 0.0)) }),
        ..Default::default()
    });
    ("nav_screen", Some(anim), transparent)
}

fn mul4(a: &[[f64; 4]; 4], b: &[[f64; 4]; 4]) -> [[f64; 4]; 4] {
    let mut r = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            r[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j] + a[i][3] * b[3][j];
        }
    }
    r
}

fn parse_origin(v: Option<&Value>, w: f64, h: f64) -> ([f64; 2], f64) {
    let axis = |val: &Value, len: f64, is_x: bool| -> Option<f64> {
        if let Some(n) = val.as_f64().filter(|n| n.is_finite()) {
            return Some(if len > 0.0 { n / len } else { 0.5 });
        }
        let s = val.as_str()?.trim();
        if let Some(pct) = s.strip_suffix('%').and_then(|x| x.trim().parse::<f64>().ok()) {
            return Some(pct / 100.0);
        }
        match (s, is_x) {
            ("left", true) | ("top", false) => Some(0.0),
            ("right", true) | ("bottom", false) => Some(1.0),
            ("center", _) => Some(0.5),
            _ => s.strip_suffix("px").unwrap_or(s).parse::<f64>().ok().map(|n| if len > 0.0 { n / len } else { 0.5 }),
        }
    };
    let Some(v) = v else { return ([0.5, 0.5], 0.0) };
    if let Some(a) = v.as_array() {
        let u = a.first().and_then(|x| axis(x, w, true)).unwrap_or(0.5);
        let vv = a.get(1).and_then(|x| axis(x, h, false)).unwrap_or(0.5);
        let z = a.get(2).and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.0);
        return ([u, vv], z);
    }
    if let Some(s) = v.as_str() {
        let parts: Vec<&str> = s.split_whitespace().collect();
        let u = parts.first().and_then(|p| axis(&Value::String((*p).into()), w, true)).unwrap_or(0.5);
        let vv = parts.get(1).and_then(|p| axis(&Value::String((*p).into()), h, false)).unwrap_or(0.5);
        let z = parts.get(2).and_then(|p| p.parse::<f64>().ok()).filter(|n| n.is_finite()).unwrap_or(0.0);
        return ([u, vv], z);
    }
    ([0.5, 0.5], 0.0)
}

struct ParsedTransform {
    tx: f64,
    ty: f64,
    spin: f32,
    composite: Option<Composite>,
}

fn parse_transform(p: &Value, w: f64, h: f64, component: &str) -> ParsedTransform {
    let mut out = ParsedTransform { tx: 0.0, ty: 0.0, spin: 0.0, composite: None };
    let Some(arr) = p.get("transform").and_then(Value::as_array) else { return out };
    if arr.is_empty() {
        return out;
    }
    let (origin, origin_z) = parse_origin(p.get("transformOrigin"), w, h);
    let default_origin = (origin[0] - 0.5).abs() < 1e-6 && (origin[1] - 0.5).abs() < 1e-6 && origin_z.abs() < 1e-6;
    let (mut tx, mut ty, mut rot_deg) = (0.0, 0.0, 0.0f32);
    let (mut only_translate, mut only_rotate_z_and_translate) = (true, true);
    for t in arr {
        let Some(obj) = t.as_object() else { continue };
        for (k, v) in obj {
            match k.as_str() {
                "translateX" => tx += v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0),
                "translateY" => ty += v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0),
                "rotate" | "rotateZ" => {
                    only_translate = false;
                    rot_deg += v.as_str().and_then(angle_deg).unwrap_or(0.0);
                }
                _ => {
                    only_translate = false;
                    only_rotate_z_and_translate = false;
                }
            }
        }
    }
    if only_translate {
        out.tx = tx;
        out.ty = ty;
        return out;
    }
    let is_chevron = component == "ViewManagerAdapter_SymbolModule"
        && p.get("name").and_then(Value::as_str).is_some_and(|n| n.starts_with("chevron."));
    let quarter_turn = ((rot_deg / 90.0).round() * 90.0 - rot_deg).abs() < 0.01;
    let is_media = matches!(component, SKIA_VIEW | "RCTImageView" | "ViewManagerAdapter_ExpoImage" | "ViewManagerAdapter_ExpoVideo_VideoView")
        || crate::rn_svg::is_svg_view(component);
    if only_rotate_z_and_translate && default_origin && ((is_chevron && quarter_turn) || is_media) {
        out.tx = tx;
        out.ty = ty;
        out.spin = rot_deg;
        return out;
    }
    let mut m = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let mut used_3d = origin_z.abs() > 1e-6;
    let ang = |v: &Value| v.as_str().and_then(angle_deg).map(|d| (d as f64).to_radians()).unwrap_or(0.0);
    for t in arr.iter().rev() {
        let Some(obj) = t.as_object() else { continue };
        for (k, v) in obj {
            let elem = match k.as_str() {
                "translateX" => {
                    let v = v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0);
                    [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [v, 0.0, 0.0, 1.0]]
                }
                "translateY" => {
                    let v = v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0);
                    [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, v, 0.0, 1.0]]
                }
                "translateZ" => {
                    let v = v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0);
                    used_3d |= v != 0.0;
                    [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, v, 1.0]]
                }
                "scale" => {
                    let s = v.as_f64().filter(|n| n.is_finite()).unwrap_or(1.0);
                    [[s, 0.0, 0.0, 0.0], [0.0, s, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
                }
                "scaleX" => {
                    let s = v.as_f64().filter(|n| n.is_finite()).unwrap_or(1.0);
                    [[s, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
                }
                "scaleY" => {
                    let s = v.as_f64().filter(|n| n.is_finite()).unwrap_or(1.0);
                    [[1.0, 0.0, 0.0, 0.0], [0.0, s, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
                }
                "rotate" | "rotateZ" => {
                    let (s, c) = ang(v).sin_cos();
                    [[c, s, 0.0, 0.0], [-s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
                }
                "rotateX" => {
                    let (s, c) = ang(v).sin_cos();
                    used_3d |= s.abs() > 1e-9;
                    [[1.0, 0.0, 0.0, 0.0], [0.0, c, s, 0.0], [0.0, -s, c, 0.0], [0.0, 0.0, 0.0, 1.0]]
                }
                "rotateY" => {
                    let (s, c) = ang(v).sin_cos();
                    used_3d |= s.abs() > 1e-9;
                    [[c, 0.0, -s, 0.0], [0.0, 1.0, 0.0, 0.0], [s, 0.0, c, 0.0], [0.0, 0.0, 0.0, 1.0]]
                }
                "skewX" => {
                    let t = ang(v).tan();
                    [[1.0, 0.0, 0.0, 0.0], [t, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
                }
                "skewY" => {
                    let t = ang(v).tan();
                    [[1.0, t, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
                }
                "perspective" => {
                    let d = v.as_f64().filter(|d| d.is_finite() && *d > 0.0).unwrap_or(0.0);
                    used_3d |= d > 0.0;
                    let k = if d > 0.0 { -1.0 / d } else { 0.0 };
                    [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, k], [0.0, 0.0, 0.0, 1.0]]
                }
                "matrix" => {
                    let Some(a) = v.as_array().filter(|a| a.len() == 16) else { continue };
                    let vals: Option<Vec<f64>> = a.iter().map(|x| x.as_f64().filter(|n| n.is_finite())).collect();
                    let Some(a) = vals else { continue };
                    let mat = [[a[0], a[1], a[2], a[3]], [a[4], a[5], a[6], a[7]], [a[8], a[9], a[10], a[11]], [a[12], a[13], a[14], a[15]]];
                    let planar = [a[2], a[3], a[6], a[7], a[8], a[9], a[11], a[14]].iter().all(|v| v.abs() < 1e-9)
                        && (a[10] - 1.0).abs() < 1e-9
                        && (a[15] - 1.0).abs() < 1e-9;
                    used_3d |= !planar;
                    mat
                }
                _ => continue,
            };
            m = mul4(&m, &elem);
        }
    }
    if !m.iter().flatten().all(|v| v.is_finite()) {
        return out;
    }
    let op = if !used_3d && m[0][3].abs() < 1e-9 && m[1][3].abs() < 1e-9 && (m[3][3] - 1.0).abs() < 1e-6 {
        let aff = [m[0][0], m[0][1], m[1][0], m[1][1], m[3][0], m[3][1]];
        if (aff[0] - 1.0).abs() < 1e-4 && aff[1].abs() < 1e-4 && aff[2].abs() < 1e-4 && (aff[3] - 1.0).abs() < 1e-4 && aff[4].abs() < 1e-4 && aff[5].abs() < 1e-4 {
            return out;
        }
        VisualOp::Affine {
            matrix: aff,
            anchor: origin,
        }
    } else {
        let (ax, ay, az) = (origin[0] * w, origin[1] * h, origin_z);
        let mut p = m;
        for j in 0..4 {
            p[3][j] -= ax * m[0][j] + ay * m[1][j] + az * m[2][j];
        }
        for row in &mut p {
            let pw = row[3];
            row[0] += ax * pw;
            row[1] += ay * pw;
            row[2] += az * pw;
        }
        let proj = [p[0][0], p[0][1], p[0][3], p[1][0], p[1][1], p[1][3], p[3][0], p[3][1], p[3][3]];
        const ID: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        if (0..9).all(|i| (proj[i] - ID[i]).abs() < 1e-4) {
            return out;
        }
        VisualOp::Projection {
            matrix: proj,
        }
    };
    out.composite = Some(Composite::Effect(op, None));
    out
}

/// `origin`: page position of the parent's content origin (scroll offset already subtracted).
fn paint(cx: &mut Cx, it: &Item, origin: (f64, f64), parent: usize, parent_opacity: f32, params: &SceneParams, out: &mut Vec<Node>) {
    let Ok(&l) = cx.tree.layout(it.id) else { return };
    let p = it.props;
    if cx.tree.style(it.id).is_ok_and(|s| s.display == Display::None) {
        return;
    }
    let ViewKind::Rn { component, .. } = &it.node.kind else { return };
    let (w, h) = (l.size.width as f64, l.size.height as f64);
    let tr = parse_transform(p, w, h, component);
    let (mut x, y) = (origin.0 + l.location.x as f64 + tr.tx, origin.1 + l.location.y as f64 + tr.ty);
    let mut node_parent = parent;
    if let Some(sm) = &it.screen {
        let swipe_x = cx.nav_back_x.filter(|&sx| sx > 0.0 && sm.can_swipe).map(|sx| sx.min(w));
        if let (Some(sx), Some(under)) = (swipe_x, sm.under.as_deref()) {
            let prev_nb = cx.nav_back_x.take();
            cx.compute(under.id, w, h, params);
            paint(cx, under, (origin.0 - 0.30 * (w - sx).max(0.0), origin.1), parent, parent_opacity, params, out);
            cx.nav_back_x = prev_nb;
            let mut dim = Node::new(format!("{}#nav-dim", sm.stack), "dim");
            dim.bounds = Rect { x: origin.0, y: origin.1, w, h };
            dim.parent = Some(parent);
            dim.inspect = false;
            let frac = (1.0 - (sx / w.max(1.0)).clamp(0.0, 1.0)) as f32;
            dim.fill = Some(Color::rgba(0.0, 0.0, 0.0, 0.10 * frac));
            out.push(dim);
        }
        let bg = if cx.dark { 0.0 } else { 1.0 };
        let (kind, anim, transparent) = screen_transition(p, component, w, h);
        let mut wrap = Node::new(format!("{}#nav-screen-{}", sm.stack, it.node.id), kind);
        wrap.bounds = Rect { x: origin.0 + swipe_x.unwrap_or(0.0), y: origin.1, w, h };
        wrap.parent = Some(parent);
        wrap.inspect = false;
        wrap.nav_depth = Some(sm.depth);
        if !transparent {
            wrap.fill = Some(Color::rgba(bg, bg, bg, 1.0));
        }
        wrap.shadow = swipe_x.map(|_| Shadow { color: Color::rgba(0.0, 0.0, 0.0, 0.18), radius: 14.0, dx: -4.0, dy: 0.0 });
        wrap.anim = anim;
        node_parent = out.len();
        out.push(wrap);
        x += swipe_x.unwrap_or(0.0);
    }
    let spin = tr.spin;
    if let Some(comp) = tr.composite {
        let mut wrap = Node::new(format!("{}#xform", it.node.id), "visual_op");
        wrap.bounds = Rect { x, y, w, h };
        wrap.parent = Some(node_parent);
        wrap.inspect = false;
        wrap.composite = Some(Box::new(comp));
        node_parent = out.len();
        out.push(wrap);
    }
    let mut n = Node::new(&it.node.id, "view");
    n.bounds = Rect { x, y, w, h };
    n.parent = Some(node_parent);
    n.tag = it.node.id.parse().ok();
    n.nav_back = it.stack_back;
    n.opacity = (num(p, "opacity").unwrap_or(1.0) as f32).clamp(0.0, 1.0) * parent_opacity;
    n.fill = cx.color(p.get("backgroundColor"));
    let black = Color::rgba(0.0, 0.0, 0.0, 1.0);
    let all = cx.color(p.get("borderColor")).unwrap_or(black);
    let side = BORDER_COLOR_KEYS.map(|k| cx.color(p.get(k)).unwrap_or(all));
    n.radius = corner_radius(p);
    let scroll_view = matches!(component.as_str(), "RCTScrollView" | "AndroidHorizontalScrollView");
    if matches!(p.get("overflow").and_then(Value::as_str), Some("hidden" | "scroll")) || scroll_view {
        n.clip_radius = Some(n.radius);
    }
    let (mut ox, mut oy) = (x, y);
    let mut next_pull_y = 0.0;
    if scroll_view {
        n.kind = "scroll";
        n.scroll_disabled = p.get("scrollEnabled").and_then(Value::as_bool) == Some(false);
        let vertical = component != "AndroidHorizontalScrollView" && p.get("horizontal").and_then(Value::as_bool) != Some(true);
        let content = it.kids.iter().find(|k| rn_component(k.node) != "PullToRefreshView").and_then(|k| cx.tree.layout(k.id).ok()).map_or((0.0, 0.0), |c| (c.size.width as f64, c.size.height as f64));
        // A refreshing `RefreshControl` keeps its band open above the content (UIRefreshControl's extra top inset).
        let refreshing = it.kids.iter().any(|k| rn_component(k.node) == "PullToRefreshView" && k.props.get("refreshing").and_then(Value::as_bool) == Some(true));
        // Content inset: an explicit `contentInset`, or the header/status area for `automatic` adjustment under a stack header.
        let ci = |k: &str| p.get("contentInset").and_then(|i| num(i, k));
        let auto = p.get("contentInsetAdjustmentBehavior").and_then(Value::as_str) == Some("automatic") && p.get("contentInset").is_none();
        let (it_top, it_bottom) = (ci("top").unwrap_or(if auto { cx.inset_top } else { 0.0 }) + if refreshing { REFRESH_H } else { 0.0 }, ci("bottom").unwrap_or(0.0));
        let max = if vertical { (0.0, (content.1 + it_top + it_bottom - h).max(0.0)) } else { ((content.0 - w).max(0.0), 0.0) };
        // `contentOffset` is only the initial offset: any host scroll state wins.
        let initial = p.get("contentOffset").map_or((0.0, 0.0), |o| (num(o, "x").unwrap_or(0.0), num(o, "y").unwrap_or(0.0)));
        let off = params.scroll.get(&it.node.id).copied().unwrap_or(initial);
        let off = if params.overscroll {
            if vertical { (off.0.clamp(0.0, max.0), off.1) } else { (off.0, off.1.clamp(0.0, max.1)) }
        } else {
            (off.0.clamp(0.0, max.0), off.1.clamp(0.0, max.1))
        };
        let bounces = p.get("bounces").and_then(Value::as_bool).unwrap_or(true);
        let deceleration_rate = match p.get("decelerationRate") {
            Some(Value::String(s)) if s == "fast" => 0.99,
            Some(Value::Number(v)) => v.as_f64().filter(|d| d.is_finite() && *d > 0.0 && *d < 1.0).unwrap_or(0.998),
            _ => 0.998,
        };
        let snap_offsets = p.get("snapToOffsets").and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_f64).filter(|v| v.is_finite()).collect())
            .unwrap_or_default();
        let snap_alignment = match p.get("snapToAlignment").and_then(Value::as_str) {
            Some("center") => SnapAlignment::Center,
            Some("end") => SnapAlignment::End,
            _ => SnapAlignment::Start,
        };
        let shows_indicators = if vertical {
            p.get("showsVerticalScrollIndicator").and_then(Value::as_bool).unwrap_or(true)
        } else {
            p.get("showsHorizontalScrollIndicator").and_then(Value::as_bool).unwrap_or(true)
        };
        n.scroll = Some(ScrollInfo {
            vertical,
            offset: off,
            max,
            content: Some(content),
            page: (p.get("pagingEnabled").and_then(Value::as_bool) == Some(true)).then_some(if vertical { h } else { w }),
            bounces,
            bounce_horizontal: !vertical && bounces,
            bounce_vertical: vertical && bounces,
            always_bounce_horizontal: p.get("alwaysBounceHorizontal").and_then(Value::as_bool).unwrap_or(false),
            always_bounce_vertical: p.get("alwaysBounceVertical").and_then(Value::as_bool).unwrap_or(false),
            deceleration_rate,
            snap_interval: num(p, "snapToInterval").filter(|v| *v > 0.0),
            snap_offsets,
            snap_alignment,
            shows_indicators,
            ..ScrollInfo::default()
        });
        if vertical && !refreshing && off.1 < 0.0 {
            next_pull_y = off.1;
        }
        (ox, oy) = (x - off.0, y - off.1 + it_top);
    }
    if let Some(g) = p.get("experimental_backgroundImage").and_then(Value::as_array).and_then(|a| a.first()) {
        if g.get("type").and_then(Value::as_str) == Some("linear-gradient") {
            let stops: Vec<Color> = g.get("colorStops").and_then(Value::as_array).into_iter().flatten().filter_map(|c| cx.color(c.get("color"))).collect();
            let angle = g.get("direction").and_then(|d| num(d, "value")).unwrap_or(180.0) as f32;
            if stops.len() >= 2 {
                n.gradient = Some(crate::scene::Gradient { angle, stops, points: None, locations: None });
            }
        }
    }
    let me = out.len();
    let mut extras: Vec<Node> = vec![];
    let ctx = cx.tree.get_node_context(it.id).and_then(|leaf| match leaf {
        Leaf::Text(text) => Some(text.clone()),
        _ => None,
    });
    let a11y = p.get("accessibilityLabel").and_then(Value::as_str).map(str::to_owned);
    match component.as_str() {
        "ViewManagerAdapter_SymbolModule" => {
            n.kind = "image";
            n.role = Role::Image;
            let mut name = prop_str(p, "name").unwrap_or_default();
            // ponytail: only quarter turns of chevrons are supported (the symbol renderer has no rotation).
            let turn = p.get("transform").and_then(Value::as_array).into_iter().flatten().find_map(|t| t.get("rotate").and_then(Value::as_str)).and_then(angle_deg).unwrap_or(0.0);
            if let (Some(dir), true) = (name.strip_prefix("chevron."), turn != 0.0) {
                let dirs = ["up", "right", "down", "left"];
                if let Some(i) = dirs.iter().position(|d| *d == dir) {
                    name = format!("chevron.{}", dirs[(i as i32 + (turn / 90.0).round() as i32).rem_euclid(4) as usize]);
                }
            }
            let weight = match p.get("weight").and_then(Value::as_str) {
                Some("ultraLight") => 100,
                Some("thin") => 200,
                Some("light") => 300,
                Some("medium") => 500,
                Some("semibold") => 600,
                Some("bold") => 700,
                Some("heavy") => 800,
                Some("black") => 900,
                _ => 400,
            };
            let color = p.get("tintColor").and_then(Value::as_str).and_then(css_color).unwrap_or(Color::rgba(0.0, 0.0, 0.0, 1.0));
            let scale = match p.get("scale").and_then(Value::as_str) {
                Some("small") => onesim_protocol::ImageScale::Small,
                Some("large") => onesim_protocol::ImageScale::Large,
                _ => onesim_protocol::ImageScale::Medium,
            };
            // Point size such that the symbol's natural box fits the view.
            let unit = crate::SymbolSpec { name: name.clone(), point_size: 100.0, weight, scale, ..Default::default() };
            if let Some(m) = crate::symbols::metrics(&unit) {
                let k = (w / m.w).min(h / m.h) * 100.0 / 100.0;
                let spec = crate::SymbolSpec { point_size: k * 100.0, ..unit };
                n.symbol = Some(crate::SymbolRun { spec, color, size: (m.w * k, m.h * k) });
            } else {
                cx.note(format!("unsupported_symbol: {name}"));
            }
            n.label = Some(name);
        }
        c if c.starts_with("ViewManagerAdapter_ExpoGlassEffect_GlassView") => {
            let variant = if p.get("glassEffectStyle").and_then(Value::as_str) == Some("clear") { onesim_protocol::GlassVariant::Clear } else { onesim_protocol::GlassVariant::Regular };
            let tint = p.get("tintColor").and_then(|t| t.as_str().and_then(css_color).or_else(|| cx.color(Some(t))));
            n.glass = Some(crate::glass::GlassSpec {
                tint,
                interactive: p.get("isInteractive").and_then(Value::as_bool) == Some(true),
                ..crate::glass::GlassSpec::new(variant)
            });
            if cx.glass_container.is_some() {
                n.glass_meta = Some(Box::new(crate::scene::GlassMeta {
                    container: cx.glass_container.clone(),
                    ..Default::default()
                }));
            }
            if n.radius == 0.0 {
                n.radius = h.min(w) / 2.0;
            }
        }
        "AndroidProgressBar" => {
            if p.get("animating").and_then(Value::as_bool) != Some(false) {
                n.glyph = Some((Glyph::AndroidSpinner, cx.color(p.get("color")).unwrap_or(ANDROID_ACCENT)));
            }
            n.kind = "spinner";
        }
        "ActivityIndicatorView" => {
            // `hidesWhenStopped` (default on): a stopped indicator draws nothing. ponytail: a static frame (spokes at rest).
            let stopped = p.get("animating").and_then(Value::as_bool) == Some(false);
            if !(stopped && p.get("hidesWhenStopped").and_then(Value::as_bool) != Some(false)) {
                let c = cx.color(p.get("color")).unwrap_or(Color::rgba(0.6, 0.6, 0.6, 1.0));
                n.glyph = Some((Glyph::Spinner { step: 0, spins: !stopped }, c));
                if prop_str(p, "size").as_deref() == Some("large") {
                    // UIKit's large indicator is 33 pt, pinned to the top-left of RN's 36 pt frame (measured on iOS 26.5).
                    n.glyph = Some((Glyph::SpinnerLarge { step: 0, spins: !stopped }, c));
                    n.bounds = Rect { x, y, w: 33.0, h: 33.0 };
                }
            }
            n.kind = "spinner";
        }
        "PullToRefreshView" => {
            // The spinner sits centred in the open band above the content (`origin` is the content's, shifted by the band).
            let c = cx.color(p.get("tintColor")).unwrap_or(if cx.dark { REFRESH_TINT.1 } else { REFRESH_TINT.0 });
            if p.get("refreshing").and_then(Value::as_bool) == Some(true) {
                n.bounds = Rect { x: x + (w - REFRESH_SPINNER) / 2.0, y: y - (REFRESH_H + REFRESH_SPINNER) / 2.0, w: REFRESH_SPINNER, h: REFRESH_SPINNER };
                n.glyph = Some((Glyph::SpinnerLarge { step: 0, spins: true }, c));
            } else if cx.pull_y < 0.0 {
                let pull = (-cx.pull_y).min(REFRESH_H);
                let progress = (pull / REFRESH_H).clamp(0.0, 1.0);
                if progress > 0.05 {
                    let step = (progress * 11.0).round().clamp(0.0, 11.0) as u8;
                    n.bounds = Rect { x: x + (w - REFRESH_SPINNER) / 2.0, y: y - (pull + REFRESH_SPINNER) / 2.0, w: REFRESH_SPINNER, h: REFRESH_SPINNER };
                    n.opacity *= progress as f32;
                    n.glyph = Some((Glyph::SpinnerLarge { step, spins: false }, c));
                }
            }
            n.kind = "refresh";
        }
        "ViewManagerAdapter_ExpoLinearGradient" => {
            if let Some(radii) = p.get("borderRadii").and_then(Value::as_array).filter(|_| cx.android) {
                n.radius = radii.iter().filter_map(Value::as_f64).fold(n.radius, f64::max);
            }
            let stops: Vec<Color> = p.get("colors").and_then(Value::as_array).into_iter().flatten().filter_map(|c| cx.color(Some(c))).collect();
            let pt = |k: &str, d: [f32; 2]| p.get(k).and_then(Value::as_array).filter(|a| a.len() == 2).map_or(d, |a| [a[0].as_f64().unwrap_or(0.0) as f32, a[1].as_f64().unwrap_or(0.0) as f32]);
            let (a, b) = (pt("startPoint", [0.5, 0.0]), pt("endPoint", [0.5, 1.0]));
            let locations = p.get("locations").and_then(Value::as_array).map(|l| l.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect::<Vec<_>>()).filter(|l| l.len() == stops.len());
            if !stops.is_empty() {
                n.gradient = Some(crate::scene::Gradient { angle: 0.0, stops, points: Some([a[0], a[1], b[0], b[1]]), locations });
            }
        }
        "ViewManagerAdapter_ExpoBlur_ExpoBlurView" => {
            let tint = p.get("tint").and_then(Value::as_str).unwrap_or("default");
            let intensity = num(p, "intensity").unwrap_or(50.0);
            if cx.android {
                n.fill = Some(android_blur_tint(tint, intensity));
            } else {
                n.glass = Some(blur_spec(tint, intensity, cx.dark));
            }
        }
        SKIA_VIEW => {
            // The guest draws the canvas with Skia for the size it last heard in `layout` and sends the bitmap; until
            // that size is this frame, the settle round waits for it (protocol section H, react-native-skia).
            n.kind = "skia";
            n.label = a11y.clone();
            let skia = p.get(SKIA_PROP).and_then(|s| serde_json::from_value::<onesim_protocol::SkiaBitmap>(s.clone()).ok());
            let drawn = skia.as_ref().map(|s| [s.width, s.height]);
            // Without the prop the guest has no Skia (it said so): there is nothing to wait for.
            n.custom_shape = drawn.map(crate::scene::CustomShapeEval::Evaluated);
            if p.get("opaque").and_then(Value::as_bool) == Some(true) {
                n.fill = Some(Color::rgba(0.0, 0.0, 0.0, 1.0));
            }
            if let Some(path) = skia.as_ref().and_then(|s| s.path.as_deref()) {
                match crate::image::load(path) {
                    Some(pixmap) => {
                        // Drawn for an older size: stretched over the frame until the new bitmap comes, as a resized
                        // native view shows its last frame.
                        let [dw, dh] = drawn.unwrap_or([w, h]);
                        let exact = (dw - w).abs() < 0.01 && (dh - h).abs() < 0.01;
                        n.image = Some(ImageRun { pixmap, dest: Rect { x, y, w, h }, rotation: cx.rot + spin, filter: if exact { 0 } else { 1 }, frames: None });
                    }
                    None => cx.note(format!("image_decode_failed: {path}")),
                }
            }
        }
        c if crate::rn_svg::is_svg_view(c) => {
            n.kind = "svg";
            n.label = a11y.clone();
            extras = svg_view(cx, it.node, (x, y, w, h), cx.rot + spin, me, &mut n, params);
        }
        "RCTImageView" | "ViewManagerAdapter_ExpoVideo_VideoView" | "ViewManagerAdapter_ExpoImage" => {
            n.kind = "image";
            n.role = Role::Image;
            n.label = a11y.clone();
            if let Some(img) = p.get("__simcoreImage") {
                let path = img.get("path").and_then(Value::as_str).unwrap_or("");
                match crate::image::load(path) {
                    Some(pixmap) => {
                        let mut dest = image_dest(p, (w, h), (pixmap.width() as f64, pixmap.height() as f64), params.scale);
                        if component == "ViewManagerAdapter_ExpoVideo_VideoView" {
                            if let Some(offset) = p.get("contentPosition") {
                                dest.x += num(offset, "dx").unwrap_or(0.0);
                                dest.y += num(offset, "dy").unwrap_or(0.0);
                            }
                        }
                        // Template images (`tintColor`) draw their alpha in the tint color.
                        let tint = p.get("tintColor").and_then(|t| t.as_str().and_then(css_color).or_else(|| cx.color(Some(t))));
                        let pixmap = tint.and_then(|c| tinted(&pixmap, c)).unwrap_or(pixmap);
                        // `repeat`: tiles at the bitmap's natural size (device pixels) over the whole box.
                        let tile = (component == "RCTImageView" && p.get("resizeMode").and_then(Value::as_str) == Some("repeat"))
                            .then(|| ((w * params.scale).round() as u32, (h * params.scale).round() as u32));
                        let pixmap = tile.and_then(|(tw, th)| crate::layout::common::tiled(&pixmap, tw, th)).unwrap_or(pixmap);
                        // Animated GIF / WebP play from when the view appears; expo-image holds them with `autoplay={false}`
                        // until `startAnimating`, and `stopAnimating` holds them (`__simcoreAnimating` from the guest).
                        let autoplay = component != "ViewManagerAdapter_ExpoImage" || p.get("autoplay").and_then(Value::as_bool) != Some(false);
                        let paused = !p.get("__simcoreAnimating").and_then(Value::as_bool).unwrap_or(autoplay);
                        let frames = crate::image::animation(path).map(|animation| crate::scene::ImageFrames { source: std::sync::Arc::from(path), animation, tint, tile, paused });
                        n.image = Some(ImageRun { pixmap, dest: Rect { x: x + dest.x, y: y + dest.y, ..dest }, rotation: cx.rot + spin, filter: 2, frames });
                    }
                    None => cx.note(format!("image_decode_failed: {path}")),
                }
            }
        }
        "RCTSwitch" => {
            let on = p.get("value").and_then(Value::as_bool) == Some(true);
            let disabled = p.get("disabled").and_then(Value::as_bool) == Some(true);
            // RN's off track is `tintColor`; unset it is a darker gray than SwiftUI's (measured on iOS 26.5).
            let fill = if on {
                cx.color(p.get("onTintColor"))
            } else {
                cx.color(p.get("tintColor")).or(Some(Color::rgba(120.0 / 255.0, 120.0 / 255.0, 128.0 / 255.0, if cx.dark { 0.36 } else { 0.43 })))
            };
            let thumb = cx.color(p.get("thumbTintColor"));
            let base = n.opacity;
            let mut knob = switch_style(&mut n, &it.node.id, cx.dark, on, disabled, fill, thumb);
            n.kind = "switch";
            n.label = a11y;
            n.bounds = Rect { x, y, w: SWITCH.0, h: SWITCH.1 };
            n.opacity = base * if disabled { 0.5 } else { 1.0 };
            knob.bounds = Rect { x: x + if on { SWITCH.0 - 2.0 - KNOB.0 } else { 2.0 }, y: y + (SWITCH.1 - KNOB.1) / 2.0, w: KNOB.0, h: KNOB.1 };
            knob.parent = Some(me);
            knob.opacity = n.opacity;
            extras.push(knob);
        }
        "AndroidSwitch" => {
            extras = android_switch(cx, &mut n, p, a11y, me);
        }
        c if is_text_input(c) => {
            extras = text_field(cx, &mut n, it, me, &l, params);
            if c == "AndroidTextInput" && p.get("underlineColorAndroid").and_then(Value::as_i64) != Some(0) {
                let mut line = Node::new(format!("{}#underline", it.node.id), "border");
                line.bounds = Rect { x, y: y + h - 3.0, w, h: if n.focused { 2.0 } else { 1.0 } };
                line.fill = cx.color(p.get("underlineColorAndroid")).or(Some(if n.focused { ANDROID_ACCENT } else { Color::rgba(0.5, 0.5, 0.5, 1.0) }));
                line.parent = Some(me);
                line.inspect = false;
                line.opacity = n.opacity;
                extras.push(line);
            }
        }
        _ => {}
    }
    if let Some(t) = ctx.filter(|_| component == "RCTText") {
        n.kind = "text";
        n.role = Role::Text;
        n.label = Some(t.text.clone());
        let mut run = TextRun { text: t.text, font: t.spec, color: t.color, strike: t.strike, offset_x: 0.0, spans: t.spans };
        let (b, pd) = (l.border, l.padding);
        // A lineHeight below the font's own line height puts the glyphs higher in the line box than centering
        // (UIKit's maximumLineHeight drops the surplus ascent; fitted to the iOS 26.5 "Welcome to Expo" title: 0.55 x surplus).
        let nat = cx.line_h(t.spec.size) as f64;
        let lift = if !cx.android && num(p, "lineHeight").is_some_and(|l| l > 0.0 && l < nat) { -(nat - t.spec.line_height as f64) * 0.55 } else { 0.0 };
        let (ix, iy) = ((b.left + pd.left) as f64, (b.top + pd.top + t.font_padding.0) as f64 + lift);
        let (iw, ih) = (w - ix - (b.right + pd.right) as f64, h - iy - (b.bottom + pd.bottom + t.font_padding.1) as f64);
        // Yoga measures paragraphs in points. Match those advances for line caps, soft wrapping in
        // plain fixed-pitch paragraphs, and rich text with its natural pitch.
        let font = &mut run.font;
        font.inter_point_tracking = !cx.android && (font.lines.is_some()
            || if font.fixed_pitch {
                let hard_lines = run.text.matches('\n').count() + 1;
                run.spans.is_empty() && ih >= f64::from(font.line_height) + f64::from(font.pitch) * hard_lines as f64
            } else {
                run.spans.len() > 1
            });
        if (ix, iy, iw, ih) == (0.0, 0.0, w, h) {
            n.text = Some(run);
            out.push(n);
        } else {
            out.push(n);
            let mut c = Node::new(format!("{}#text", it.node.id), "text");
            c.bounds = Rect { x: x + ix, y: y + iy, w: iw, h: ih };
            c.parent = Some(me);
            c.opacity = out[me].opacity;
            c.inspect = false;
            c.text = Some(run);
            out.push(c);
        }
    } else {
        out.push(n);
    }
    out.extend(extras);
    // Borders: uniform = one stroked outline, otherwise one filled strip per side (square corners).
    let b = [l.border.top, l.border.right, l.border.bottom, l.border.left].map(f64::from);
    let eff = out[me].opacity;
    let child = |id: &str, r: Rect| {
        let mut c = Node::new(format!("{}#{id}", it.node.id), "border");
        c.bounds = r;
        c.parent = Some(me);
        c.opacity = eff;
        c.inspect = false;
        c
    };
    if b[0] > 0.0 && b.iter().all(|v| *v == b[0]) && side.iter().all(|c| *c == side[0]) {
        let bw = b[0];
        let mut c = child("border", Rect { x: x + bw / 2.0, y: y + bw / 2.0, w: w - bw, h: h - bw });
        c.radius = (out[me].radius - bw / 2.0).max(0.0);
        c.stroke = Some((side[0], bw));
        out.push(c);
    } else {
        let strips = [
            Rect { x, y, w, h: b[0] },
            Rect { x: x + w - b[1], y, w: b[1], h },
            Rect { x, y: y + h - b[2], w, h: b[2] },
            Rect { x, y, w: b[3], h },
        ];
        for (i, r) in strips.into_iter().enumerate().filter(|(i, _)| b[*i] > 0.0) {
            let mut c = child(&format!("edge{i}"), r);
            c.fill = Some(side[i]);
            out.push(c);
        }
    }
    let (saved_inset, saved_rot, saved_pull, saved_glass) = (cx.inset_top, cx.rot, cx.pull_y, cx.glass_container.clone());
    if component.starts_with("ViewManagerAdapter_ExpoGlassEffect_GlassContainer") {
        let sp = num(p, "spacing").filter(|s| s.is_finite()).map_or(24.0, |s| s.max(0.0) as f32);
        cx.glass_container = Some((it.node.id.clone(), sp));
    }
    cx.rot += spin;
    if scroll_view {
        cx.pull_y = next_pull_y;
    }
    let bar_h = it.header.as_ref().map(|hd| rn_nav_height(params, cx.fonts, params.viewport.0, hd.title.as_deref(), hd.large));
    if let Some(bh) = bar_h {
        cx.inset_top = cx.insets.0 + bh;
    }
    if let Some(Leaf::ExpoHost { content, .. }) = cx.tree.get_node_context(it.id) {
        let bounds = Rect {
            x: x + f64::from(l.padding.left + l.border.left),
            y: y + f64::from(l.padding.top + l.border.top),
            w: (w - f64::from(l.padding.left + l.padding.right + l.border.left + l.border.right)).max(0.0),
            h: (h - f64::from(l.padding.top + l.padding.bottom + l.border.top + l.border.bottom)).max(0.0),
        };
        let mut node = Node::new(format!("{}#content", it.node.id), "expo_ui_content");
        node.parent = Some(me);
        node.inspect = false;
        let idx = out.len();
        out.push(node);
        let place = Placement { bounds, parent: idx, opacity: eff, nodes: out, modals: &mut cx.embedded_modals };
        let (w, h) = expo_embed(content, (Some(bounds.w), Some(bounds.h)), params, cx.fonts, Some(place));
        out[idx].bounds = Rect { w, h, ..bounds };
    }
    for k in &it.kids {
        paint(cx, k, (ox, oy), me, eff, params, out);
    }
    if component == "AndroidSwipeRefreshLayout" && p.get("refreshing").and_then(Value::as_bool) == Some(true) {
        let mut spinner = Node::new(format!("{}#progress", it.node.id), "spinner");
        let spinner_y = y + 24.0 + num(p, "progressViewOffset").unwrap_or(0.0);
        spinner.bounds = Rect { x: x + (w - 40.0) / 2.0, y: spinner_y, w: 40.0, h: 40.0 };
        spinner.parent = Some(me);
        spinner.inspect = false;
        spinner.radius = 20.0;
        spinner.opacity = eff;
        spinner.fill = cx.color(p.get("progressBackgroundColor")).or(Some(Color::rgba(1.0, 1.0, 1.0, 1.0)));
        out.push(spinner);
        let mut arc = Node::new(format!("{}#arc", it.node.id), "refresh_arc");
        arc.bounds = Rect { x: x + (w - 24.0) / 2.0, y: spinner_y + 8.0, w: 24.0, h: 24.0 };
        arc.parent = Some(me);
        arc.inspect = false;
        arc.opacity = eff;
        arc.glyph = Some((Glyph::AndroidSpinner, cx.color(p.get("colors").and_then(|colors| colors.get(0))).unwrap_or(ANDROID_ACCENT)));
        out.push(arc);
    }
    (cx.inset_top, cx.rot, cx.pull_y, cx.glass_container) = (saved_inset, saved_rot, saved_pull, saved_glass);
    if let Some(hd) = &it.header {
        let back = hd.back.clone().map(|label| NavBack { action: hd.stack.parse().ok(), label, pill: true });
        let nav_start = out.len();
        rn_nav_bar(params, cx.fonts, &hd.stack, cx.insets.0, hd.title.as_deref(), hd.large, back, me, out);
        let shift_x = out[me].bounds.x - origin.0;
        if shift_x != 0.0 {
            for node in &mut out[nav_start..] {
                node.bounds.x += shift_x;
            }
        }
    }
    if let Some(t) = it.tabs.as_ref().filter(|t| !t.hidden) {
        rn_tab_bar(params, cx.fonts, &t.bar, &it.node.id, me, eff, out);
    }
    // Touchables (Pressable/Touchable*/Button set these flags) are buttons for inspection and `--click LABEL`:
    // label = accessibilityLabel, else their text, like iOS VoiceOver.
    let touchable = ["onClick", "onStartShouldSetResponder"].iter().any(|k| p.get(*k) == Some(&Value::Bool(true)))
        || p.get("accessibilityRole").and_then(Value::as_str) == Some("button");
    if touchable && !matches!(out[me].role, Role::Text | Role::TextField | Role::Toggle) {
        out[me].role = Role::Button;
        out[me].label = p.get("accessibilityLabel").and_then(Value::as_str).map(str::to_owned).or_else(|| {
            let t: Vec<_> = out[me + 1..].iter().filter(|c| c.role == Role::Text).filter_map(|c| c.label.clone()).collect();
            (!t.is_empty()).then(|| t.join(" "))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_scene, device, DEFAULT_DEVICE};
    use serde_json::json;
    use std::collections::HashMap;

    fn raw(id: &str, text: &str) -> Value {
        json!({"kind":"rn","id":id,"component":"RCTRawText","props":{"text":text},"children":[]})
    }

    #[test]
    fn centered_text_and_padded_pressable() {
        let tree: ViewNode = serde_json::from_value(json!({
            "kind":"rn","id":"1","component":"RootView","props":{},"children":[
              {"kind":"rn","id":"2","component":"RCTView",
               "props":{"flex":1,"alignItems":"center","justifyContent":"center","backgroundColor":0xFFFFFFFFu64},
               "children":[
                 {"kind":"rn","id":"3","component":"RCTText","props":{"fontSize":20},"children":[raw("4","Count: 0")]},
                 {"kind":"rn","id":"5","component":"RCTView",
                  "props":{"padding":12,"borderRadius":8,"backgroundColor":0xFF0080FFu64,"marginTop":10},
                  "children":[{"kind":"rn","id":"6","component":"RCTText","props":{"color":0xFFFFFFFFu64},"children":[raw("7","Press")]}]}]}]
        }))
        .unwrap();
        let dev = device(DEFAULT_DEVICE).unwrap();
        let scroll = HashMap::new();
        let params = SceneParams {
            viewport: (402.0, 874.0),
            device: dev,
            scale: 3.0,
            appearance: Appearance::Light,
            dynamic_type: Default::default(),
            ios: Default::default(),
            scroll: &scroll,
            focus: None,
            overscroll: false,
            status_bar: true,
            chrome: Default::default(),
            sheets: &HashMap::new(),
        };
        let scene = build_scene(&tree, &params, &mut Fonts::new());
        assert!(scene.notes.is_empty(), "{:?}", scene.notes);
        let f = |id: &str| scene.nodes.iter().find(|n| n.id == id).unwrap().bounds;
        let (root, col, count, btn, label) = (f("1"), f("2"), f("3"), f("5"), f("6"));
        assert_eq!((root.x, root.y, root.w, root.h), (0.0, 0.0, 402.0, 874.0));
        assert_eq!((col.w, col.h), (402.0, 874.0));
        // Text is content sized and centered on both axes together with the button below it.
        let (tw, th) = (count.w, count.h);
        assert!(tw > 50.0 && th > 15.0 && th < 30.0, "{tw}x{th}");
        assert!((count.x + tw / 2.0 - 201.0).abs() < 0.01, "text centered horizontally");
        assert!((btn.x + btn.w / 2.0 - 201.0).abs() < 0.01, "button centered horizontally");
        let block_h = th + 10.0 + btn.h;
        assert!((count.y - (874.0 - block_h) / 2.0).abs() < 0.01, "block centered vertically");
        assert!((btn.y - (count.y + th + 10.0)).abs() < 0.01, "marginTop respected");
        // Padding 12 around the label; the label hugs its content.
        assert!((label.x - (btn.x + 12.0)).abs() < 0.01 && (label.y - (btn.y + 12.0)).abs() < 0.01);
        assert!((btn.w - (label.w + 24.0)).abs() < 0.01 && (btn.h - (label.h + 24.0)).abs() < 0.01);
        let b = scene.nodes.iter().find(|n| n.id == "5").unwrap();
        assert_eq!((b.radius, b.fill.map(|c| (c.r, c.g, c.b, c.a))), (8.0, Some((0.0, 0.5019608, 1.0, 1.0))));
        // Hit testing returns the deepest tag.
        let (cx, cy) = label.center();
        assert_eq!(scene.hit_test(cx, cy).map(|i| scene.nodes[i].id.as_str()), Some("6"));
        assert_eq!(scene.hit_test(1.0, 400.0).map(|i| scene.nodes[i].id.as_str()), Some("2"));
    }

    #[test]
    fn font_style_italic_on_paragraphs_and_nested_spans() {
        let text = |id: &str, props: Value, children: Vec<Value>| json!({"kind":"rn","id":id,"component":"RCTText","props":props,"children":children});
        let span = |id: &str, props: Value, t: &str| json!({"kind":"rn","id":id,"component":"RCTVirtualText","props":props,"children":[raw(&format!("{id}r"), t)]});
        let tree: ViewNode = serde_json::from_value(json!({
            "kind":"rn","id":"1","component":"RootView","props":{},"children":[
              text("2", json!({"fontStyle":"italic"}), vec![raw("3", "all italic")]),
              text("4", json!({"fontStyle":"italic"}), vec![raw("5", "slanted "), span("6", json!({"fontStyle":"normal"}), "upright")]),
              text("7", json!({}), vec![raw("8", "plain "), span("9", json!({"fontStyle":"italic"}), "slanted")]),
              text("10", json!({"fontStyle":"normal"}), vec![raw("11", "plain")])]
        }))
        .unwrap();
        let dev = device(DEFAULT_DEVICE).unwrap();
        let params = SceneParams {
            viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: Default::default(),
            ios: Default::default(), scroll: &HashMap::new(), focus: None, overscroll: false, status_bar: false,
            chrome: Default::default(), sheets: &HashMap::new(),
        };
        let scene = build_scene(&tree, &params, &mut Fonts::new());
        let runs = |id: &str| {
            let t = scene.nodes.iter().find(|n| n.id == id).and_then(|n| n.text.as_ref()).unwrap();
            if t.spans.is_empty() { vec![(t.text.clone(), t.font.italic)] } else { t.spans.iter().map(|s| (s.text.clone(), s.italic || t.font.italic)).collect() }
        };
        assert_eq!(runs("2"), [("all italic".to_string(), true)]);
        assert_eq!(runs("4"), [("slanted ".to_string(), true), ("upright".to_string(), false)]);
        assert_eq!(runs("7"), [("plain ".to_string(), false), ("slanted".to_string(), true)]);
        assert_eq!(runs("10"), [("plain".to_string(), false)]);
    }

    #[test]
    fn explicit_line_height_measures_floor_plus_one_device_pixel() {
        // NativeWind sizes on a 14 pt rem: lineHeight 31.5 / 24.5 / 17.5 fall between 3x pixels, 21 and 20 land on one.
        let t = |id: &str, lh: f64| json!({"kind":"rn","id":id,"component":"RCTText","props":{"fontSize":14,"lineHeight":lh},"children":[raw(&format!("{id}r"), "Line")]});
        let tree: ViewNode = serde_json::from_value(json!({"kind":"rn","id":"1","component":"RootView","props":{},"children":[
            t("2", 31.5), t("3", 24.5), t("4", 17.5), t("5", 21.0), t("6", 20.0), t("7", 0.0)]}))
        .unwrap();
        let params = SceneParams {
            viewport: (402.0, 874.0), device: device(DEFAULT_DEVICE).unwrap(), scale: 3.0, appearance: Appearance::Light,
            dynamic_type: Default::default(), ios: Default::default(), scroll: &HashMap::new(), focus: None, overscroll: false,
            status_bar: false, chrome: Default::default(), sheets: &HashMap::new(),
        };
        let scene = build_scene(&tree, &params, &mut Fonts::new());
        let h = |id: &str| (scene.nodes.iter().find(|n| n.id == id).unwrap().bounds.h * 3.0).round();
        // Between pixels: rounded up (94.5 -> 95 px). On a pixel: one more (63 -> 64 px, as measured on iOS 26.5).
        assert_eq!([h("2"), h("3"), h("4"), h("5"), h("6")], [95.0, 74.0, 53.0, 64.0, 61.0]);
        // lineHeight 0 is no explicit line height: the font's own (14 pt SF: 16.71 pt, 51 px with no extra pixel).
        assert!(h("7") < 53.0, "{}", h("7"));
    }

    #[test]
    fn transform_angles_in_degrees_and_radians() {
        assert_eq!(angle_deg("90deg"), Some(90.0));
        assert_eq!(angle_deg("-45deg"), Some(-45.0));
        assert!((angle_deg("3.14159265rad").unwrap() - 180.0).abs() < 1e-3);
        assert_eq!(angle_deg("0rad"), Some(0.0));
        assert_eq!(angle_deg(" 1.5deg "), Some(1.5));
        assert_eq!(angle_deg("90"), None);
        assert_eq!(angle_deg("0.25turn"), None);
        assert_eq!(angle_deg(""), None);
    }

    #[test]
    fn text_input_switch_image_and_modal() {
        let png = std::env::temp_dir().join(format!("onesim-rn-img-{}.png", std::process::id()));
        let mut pm = tiny_skia::Pixmap::new(4, 2).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        pm.save_png(&png).unwrap();
        let v = |id: &str, comp: &str, props: Value, kids: Vec<Value>| json!({"kind":"rn","id":id,"component":comp,"props":props,"children":kids});
        let tree: ViewNode = serde_json::from_value(v("1", "RootView", json!({}), vec![
            v("2", "RCTSinglelineTextInputView", json!({"fontSize":17,"placeholder":"Name","__simcoreText":""}), vec![]),
            v("3", "RCTSwitch", json!({"value":true,"onTintColor":0xFFFF0000u64,"accessibilityLabel":"Notify"}), vec![]),
            v("4", "RCTImageView", json!({"width":100,"height":50,"resizeMode":"contain","borderRadius":10,
                "__simcoreImage":{"path":png.to_str().unwrap(),"width":4,"height":2}}), vec![]),
            v("5", "RCTModalHostView", json!({"visible":true}), vec![v("6", "RCTView", json!({"flex":1,"backgroundColor":0xFF00FF00u64}), vec![])]),
        ])).unwrap();
        let dev = device(DEFAULT_DEVICE).unwrap();
        let scroll = HashMap::new();
        let params = SceneParams {
            viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: Default::default(),
            ios: Default::default(),
            scroll: &scroll, focus: Some("2"), overscroll: false, status_bar: true, chrome: crate::ChromeParams { keyboard: true, shift: false, ..Default::default() }, sheets: &HashMap::new(),
        };
        let scene = build_scene(&tree, &params, &mut Fonts::new());
        assert!(scene.notes.is_empty(), "{:?}", scene.notes);
        let n = |id: &str| scene.nodes.iter().position(|n| n.id == id).unwrap();
        let field = &scene.nodes[n("2")];
        assert_eq!((field.role, field.field, field.label.as_deref(), field.focused), (Role::TextField, Some(2), Some("Name"), true));
        assert_eq!(field.bounds.w, 402.0, "stretched, no intrinsic padding");
        assert!(field.bounds.h > 17.0 && field.bounds.h < 24.0, "line height, got {}", field.bounds.h);
        assert!(scene.nodes.iter().any(|c| c.id == "2#caret"), "focused field draws a caret");
        assert!(scene.nodes.iter().any(|c| c.kind == "keyboard"), "focus shows the software keyboard");
        let sw = &scene.nodes[n("3")];
        assert_eq!((sw.bounds.w, sw.bounds.h, sw.role, sw.label.as_deref(), sw.value.as_deref()), (63.0, 28.0, Role::Toggle, Some("Notify"), Some("on")));
        assert_eq!(sw.fill.map(|c| (c.r, c.g, c.b)), Some((1.0, 0.0, 0.0)));
        let img = &scene.nodes[n("4")];
        let dest = img.image.as_ref().expect("decoded").dest;
        assert_eq!((img.bounds.w, img.bounds.h, dest.w, dest.h), (100.0, 50.0, 100.0, 50.0));
        // The modal covers the viewport above the page and takes the hit.
        assert_eq!(scene.nodes[n("5")].bounds.w, 402.0);
        assert!(n("5") > n("4"));
        assert_eq!(scene.hit_test(200.0, 300.0).map(|i| scene.nodes[i].id.as_str()), Some("6"));
        let _ = std::fs::remove_file(png);
    }

    #[test]
    fn skia_canvas_draws_the_guest_bitmap_and_waits_for_its_size() {
        let png = std::env::temp_dir().join(format!("onesim-rn-skia-{}.png", std::process::id()));
        let mut pm = tiny_skia::Pixmap::new(300, 150).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
        pm.save_png(&png).unwrap();
        let path = png.to_str().unwrap();
        let scene_for = |skia: Option<Value>, opaque: bool| {
            let mut props = json!({"width":100,"height":50,"nativeID":"7","accessibilityLabel":"Chart"});
            if let Some(s) = skia { props["__simcoreSkia"] = s; }
            if opaque { props["opaque"] = json!(true); }
            let tree: ViewNode = serde_json::from_value(json!({"kind":"rn","id":"1","component":"RootView","props":{},"children":[
                {"kind":"rn","id":"2","component":"SkiaPictureView","props":props,"children":[]}]})).unwrap();
            let dev = device(DEFAULT_DEVICE).unwrap();
            let params = SceneParams {
                viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: Default::default(),
                ios: Default::default(), scroll: &HashMap::new(), focus: None, overscroll: false, status_bar: false,
                chrome: Default::default(), sheets: &HashMap::new(),
            };
            build_scene(&tree, &params, &mut Fonts::new())
        };
        let node = |s: &crate::scene::Scene| s.nodes.iter().find(|n| n.id == "2").unwrap().clone();

        // Drawn for this frame: placed pixel for pixel, nothing pending.
        let s = scene_for(Some(json!({"path":path,"width":100,"height":50,"scale":3})), false);
        assert!(s.notes.is_empty(), "{:?}", s.notes);
        let n = node(&s);
        assert_eq!((n.kind, n.label.as_deref(), n.fill.is_none()), ("skia", Some("Chart"), true));
        let img = n.image.as_ref().expect("bitmap");
        assert_eq!((img.dest.w, img.dest.h, img.filter, img.pixmap.width()), (100.0, 50.0, 0, 300));
        assert!(s.pending_shape_frames().is_empty());

        // Drawn for another size: stretched (smoothed) until the guest draws again, and the frame is pending.
        let s = scene_for(Some(json!({"path":path,"width":200,"height":80,"scale":3})), false);
        let n = node(&s);
        assert_eq!((n.image.as_ref().unwrap().dest.w, n.image.as_ref().unwrap().filter), (100.0, 1));
        assert_eq!(s.pending_shape_frames().get("2").map(|f| (f[2], f[3])), Some((100.0, 50.0)));

        // Before the first layout (0 x 0, no bitmap): nothing drawn, pending; opaque gives the black backing.
        let s = scene_for(Some(json!({"width":0,"height":0,"scale":3})), true);
        let n = node(&s);
        assert!(n.image.is_none());
        assert_eq!(n.fill.map(|c| (c.r, c.g, c.b, c.a)), Some((0.0, 0.0, 0.0, 1.0)));
        assert!(s.pending_shape_frames().contains_key("2"));

        // No prop (the guest has no Skia): nothing to wait for. A bad file is a note, not a crash.
        let s = scene_for(None, false);
        assert!(node(&s).image.is_none() && s.pending_shape_frames().is_empty() && s.notes.is_empty());
        let s = scene_for(Some(json!({"path":"/nonexistent/skia.png","width":100,"height":50})), false);
        assert!(node(&s).image.is_none());
        assert!(s.notes.iter().any(|n| n.starts_with("image_decode_failed")), "{:?}", s.notes);
        // A malformed prop is ignored like a missing one.
        let s = scene_for(Some(json!({"path":7})), false);
        assert!(node(&s).image.is_none() && s.pending_shape_frames().is_empty());
        let _ = std::fs::remove_file(png);
    }

    #[test]
    fn embedded_modal_uses_the_viewport_above_both_native_layouts() {
        let rn = |id: &str, component: &str, props: Value, children: Vec<Value>|
            json!({"kind":"rn","id":id,"component":component,"props":props,"children":children});
        for platform in [DEFAULT_DEVICE, crate::DEFAULT_ANDROID_DEVICE] {
            let dev = device(platform).unwrap();
            let params = SceneParams {
                viewport: (402.0, 874.0), device: dev, scale: dev.scale, appearance: Appearance::Light,
                dynamic_type: Default::default(), ios: Default::default(), scroll: &HashMap::new(),
                sheets: &HashMap::new(), focus: None, overscroll: false, status_bar: false,
                chrome: Default::default(),
            };
            for visible in [true, false] {
                let control = rn("6", "RCTView", json!({
                    "position":"absolute", "left":230, "top":430, "width":65, "height":40,
                    "onClick":true, "accessibilityLabel":"Close modal",
                }), vec![]);
                let modal = rn("5", "RCTModalHostView", json!({"visible":visible}), vec![control]);
                let host = rn("4", EXPO_UI_RN_HOST, json!({}), vec![modal]);
                let clipped = if dev.android {
                    json!({"kind":"compose","component":"Column","id":"native","children":[host],
                           "props":{"modifier":[{"width":80},{"height":70},{"scroll":true}]}})
                } else {
                    json!({"kind":"scroll","id":"native","child":host,
                           "modifiers":[{"frame":{"width":80,"height":70}}]})
                };
                let tree: ViewNode = serde_json::from_value(rn("1", "RootView", json!({}), vec![
                    rn("2", EXPO_UI_HOST, json!({
                        "marginLeft":30,"marginTop":150,"width":80,"height":70,"opacity":0.4,
                    }), vec![clipped]),
                    rn("7", "RCTView", json!({
                        "position":"absolute","left":0,"top":0,"width":402,"height":874,
                    }), vec![]),
                ])).unwrap();
                let scene = build_scene(&tree, &params, &mut Fonts::new());
                let index = |id| scene.nodes.iter().position(|n| n.id == id);
                let hit = scene.hit_test(250.0, 450.0).map(|i| scene.nodes[i].id.as_str());
                if visible {
                    let i = index("5").unwrap();
                    let modal = &scene.nodes[i];
                    let b = modal.bounds;
                    assert_eq!((b.x, b.y, b.w, b.h), (0.0, 0.0, 402.0, 874.0));
                    assert_eq!((modal.parent, modal.opacity), (Some(0), 1.0));
                    assert!(i > index("7").unwrap());
                    assert_eq!(scene.nodes[index("6").unwrap()].parent, Some(i));
                    assert_eq!(hit, Some("6"));
                } else {
                    assert!(index("5").is_none() && index("6").is_none());
                    assert_eq!(hit, Some("7"));
                }
            }
        }
    }

    #[test]
    fn spinner_refresh_safe_area_gradient_blur() {
        let v = |id: &str, comp: &str, props: Value, kids: Vec<Value>| json!({"kind":"rn","id":id,"component":comp,"props":props,"children":kids});
        let tree: ViewNode = serde_json::from_value(v("1", "RootView", json!({}), vec![
            v("2", "SafeAreaView", json!({"flex":1}), vec![
                v("3", "ActivityIndicatorView", json!({"width":20,"height":20}), vec![]),
                v("4", "ActivityIndicatorView", json!({"width":36,"height":36,"animating":false}), vec![]),
                v("5", "ViewManagerAdapter_ExpoLinearGradient", json!({"height":50,"colors":[0xFFFF0000u64, 0xFF0000FFu64],"locations":[0.0, 0.3],"startPoint":[0.0, 0.0],"endPoint":[1.0, 1.0]}), vec![]),
                v("6", "ViewManagerAdapter_ExpoBlur_ExpoBlurView", json!({"height":50,"tint":"dark","intensity":100}), vec![]),
                v("7", "RCTScrollView", json!({"flex":1}), vec![
                    v("8", "PullToRefreshView", json!({"refreshing":true}), vec![]),
                    v("9", "RCTScrollContentView", json!({}), vec![v("10", "RCTView", json!({"height":44}), vec![])])])])])).unwrap();
        let dev = device(DEFAULT_DEVICE).unwrap();
        let scroll = HashMap::new();
        let params = SceneParams {
            viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: Default::default(),
            ios: Default::default(),
            scroll: &scroll, focus: None, overscroll: false, status_bar: true, chrome: crate::ChromeParams { keyboard: false, shift: false, ..Default::default() }, sheets: &HashMap::new(),
        };
        let scene = build_scene(&tree, &params, &mut Fonts::new());
        assert!(scene.notes.is_empty(), "{:?}", scene.notes);
        let n = |id: &str| &scene.nodes[scene.nodes.iter().position(|n| n.id == id).unwrap()];
        // SafeAreaView at the screen top pads by the full insets.
        assert_eq!(n("3").bounds.y, 62.0);
        assert!(n("3").glyph.is_some() && n("4").glyph.is_none(), "stopped indicator hides");
        let g = n("5").gradient.as_ref().unwrap();
        assert_eq!((g.points, g.locations.clone()), (Some([0.0, 0.0, 1.0, 1.0]), Some(vec![0.0, 0.3])));
        assert!(n("6").glass.is_some_and(|g| g.flat.is_some()));
        // Refreshing: the content opens a band; the spinner is centred in it.
        assert!((n("10").bounds.y - n("7").bounds.y - REFRESH_H).abs() < 1e-3);
        assert!(n("8").glyph.is_some());
        assert!((n("8").bounds.y + REFRESH_SPINNER / 2.0 - n("7").bounds.y - REFRESH_H / 2.0).abs() < 1e-3);
        assert_eq!(n("7").bounds.y + n("7").bounds.h, 874.0 - 34.0, "bottom inset");
    }

    #[test]
    fn native_stack_and_tabs() {
        let v = |id: &str, comp: &str, props: Value, kids: Vec<Value>| json!({"kind":"rn","id":id,"component":comp,"props":props,"children":kids});
        let screen = |id: &str, title: &str, body: Value| {
            v(id, "RNSScreen", json!({}), vec![
                v(&format!("{id}c"), "RNSScreenContentWrapper", json!({"flex":1}), vec![body]),
                v(&format!("{id}h"), "RNSScreenStackHeaderConfig", json!({"title":title,"largeTitle":false}), vec![])])
        };
        let tab = |id: &str, key: &str, title: &str, body: Value| v(id, "RNSTabsScreenIOS", json!({"screenKey":key,"title":title}), vec![body]);
        let tree: ViewNode = serde_json::from_value(v("1", "RootView", json!({}), vec![
            v("2", "RNSScreenStack", json!({"flex":1}), vec![
                screen("10", "Fruits", v("11", "RCTView", json!({"flex":1}), vec![])),
                screen("20", "Apple", v("21", "RCTView", json!({"flex":1}), vec![]))]),
            v("3", "RNSTabsHostIOS", json!({"navStateRequest":{"selectedScreenKey":"b"}}), vec![
                tab("30", "a", "Home", v("31", "RCTView", json!({"flex":1}), vec![])),
                tab("40", "b", "Explore", v("41", "RCTView", json!({"flex":1}), vec![]))]),
        ])).unwrap();
        let dev = device(DEFAULT_DEVICE).unwrap();
        let scroll = HashMap::new();
        let params = SceneParams {
            viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: Default::default(),
            ios: Default::default(),
            scroll: &scroll, focus: None, overscroll: false, status_bar: true, chrome: Default::default(), sheets: &HashMap::new(),
        };
        let scene = build_scene(&tree, &params, &mut Fonts::new());
        assert!(scene.notes.is_empty(), "{:?}", scene.notes);
        let has = |id: &str| scene.nodes.iter().any(|n| n.id == id);
        // Only the top screen and the selected tab are drawn.
        assert!(has("21") && !has("11") && has("41") && !has("31"));
        let back = scene.nodes.iter().find(|n| n.id == "2#back").expect("back pill");
        assert_eq!((back.role, back.label.as_deref()), (Role::Button, Some("Fruits")));
        let tabs: Vec<_> = scene.nodes.iter().filter(|n| n.id.starts_with("3#tab-") && n.role == Role::Button).collect();
        assert_eq!(tabs.iter().map(|n| n.label.as_deref().unwrap()).collect::<Vec<_>>(), ["Home", "Explore"]);
        let pill = scene.nodes.iter().find(|n| n.id == "3#tabpill").expect("floating tab pill");
        assert!(pill.fill.is_some() && pill.bounds.x == tabs[1].bounds.x, "selected tab owns the sliding capsule");
        assert!(tabs.iter().all(|n| n.fill.is_none()), "tab items stay transparent behind the sliding capsule");
        assert!(tabs.iter().all(|n| n.action == Some(3)), "items are hit-testable (the host maps them to SelectTab)");
    }

    /// RN `LayoutAnimation`: the configured commit animates frames (update), fades the inserted view in (create) and
    /// the removed one out (delete); the next, unconfigured commit snaps.
    #[test]
    fn layout_animation_drives_the_animator() {
        let dev = device(DEFAULT_DEVICE).unwrap();
        let scroll = HashMap::new();
        let sheets = HashMap::new();
        let params = SceneParams {
            viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: Default::default(),
            ios: Default::default(), scroll: &scroll, focus: None, overscroll: false, status_bar: true, chrome: Default::default(), sheets: &sheets,
        };
        let tree = |top: f64, extra: Option<&str>, anim: Option<Value>| -> ViewNode {
            let mut kids = vec![json!({"kind":"rn","id":"3","component":"RCTView","props":{"marginTop":top,"width":100,"height":50,"backgroundColor":0xFFFF0000u64},"children":[]})];
            if let Some(id) = extra {
                kids.push(json!({"kind":"rn","id":id,"component":"RCTView","props":{"width":40,"height":40,"backgroundColor":0xFF00FF00u64},"children":[]}));
            }
            let mut props = json!({});
            if let Some(a) = anim { props["__simcoreLayoutAnimation"] = a; }
            serde_json::from_value(json!({"kind":"rn","id":"1","component":"RootView","props":props,"children":[
                {"kind":"rn","id":"2","component":"RCTView","props":{"flex":1},"children":kids}]})).unwrap()
        };
        let cfg = |token| json!({"duration": 400, "token": token, "create": {"type": "linear", "property": "opacity"},
            "update": {"type": "linear"}, "delete": {"type": "linear", "property": "opacity"}});
        let mut fonts = Fonts::new();
        let mut anim = crate::Animator::new();
        let find = |s: &Scene, id: &str| s.nodes.iter().find(|n| n.id == id).cloned();
        anim.update(&build_scene(&tree(0.0, Some("old"), None), &params, &mut fonts));
        let moved = build_scene(&tree(100.0, Some("new"), Some(cfg(1))), &params, &mut fonts);
        anim.update(&moved);
        assert!(anim.is_animating());
        anim.tick(0.2);
        let mid = anim.render_scene(&moved);
        let b = find(&mid, "3").unwrap().bounds;
        assert!((b.y - (find(&moved, "3").unwrap().bounds.y - 50.0)).abs() < 0.5, "halfway down: {b:?}");
        let new = find(&mid, "new").unwrap();
        assert!((new.opacity - 0.5).abs() < 0.05, "fading in: {}", new.opacity);
        let old = find(&mid, "old").expect("removed view still drawn while it fades out");
        assert!((old.opacity - 0.5).abs() < 0.05, "fading out: {}", old.opacity);
        anim.tick(0.25);
        assert!(!anim.is_animating());
        let end = anim.render_scene(&moved);
        assert_eq!(find(&end, "3").unwrap().bounds, find(&moved, "3").unwrap().bounds);
        assert!(find(&end, "old").is_none());
        // An unconfigured commit jumps, and removes at once.
        let back = build_scene(&tree(0.0, None, None), &params, &mut fonts);
        anim.update(&back);
        assert!(!anim.is_animating(), "no LayoutAnimation for this commit");
        // The same token again (a later tree of the same commit) does not restart it.
        let again = build_scene(&tree(100.0, None, Some(cfg(2))), &params, &mut fonts);
        anim.update(&again);
        assert!(anim.is_animating());
        anim.tick(0.5);
        anim.update(&build_scene(&tree(100.0, None, Some(cfg(2))), &params, &mut fonts));
        assert!(!anim.is_animating());
    }

    #[test]
    fn layout_animation_without_delete_removes_at_once_and_scales_in() {
        let dev = device(DEFAULT_DEVICE).unwrap();
        let (scroll, sheets) = (HashMap::new(), HashMap::new());
        let params = SceneParams {
            viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: Default::default(),
            ios: Default::default(), scroll: &scroll, focus: None, overscroll: false, status_bar: true, chrome: Default::default(), sheets: &sheets,
        };
        let tree = |id: &str, anim: Value| -> ViewNode {
            serde_json::from_value(json!({"kind":"rn","id":"1","component":"RootView","props":{"__simcoreLayoutAnimation": anim},"children":[
                {"kind":"rn","id":id,"component":"RCTView","props":{"width":100,"height":100,"backgroundColor":0xFF0000FFu64},"children":[]}]})).unwrap()
        };
        let mut fonts = Fonts::new();
        let mut anim = crate::Animator::new();
        anim.update(&build_scene(&tree("a", json!(null)), &params, &mut fonts));
        let next = build_scene(&tree("b", json!({"duration": 300, "token": 7, "create": {"type": "linear", "property": "scaleXY"}})), &params, &mut fonts);
        anim.update(&next);
        anim.tick(0.15);
        let mid = anim.render_scene(&next);
        assert!(mid.nodes.iter().all(|n| n.id != "a"), "no delete configured");
        let b = mid.nodes.iter().find(|n| n.id == "b").unwrap().bounds;
        assert!((b.w - 50.0).abs() < 0.5 && (b.x - 25.0).abs() < 0.5, "half size about its centre: {b:?}");
    }


    fn presented(layers: Value) -> Scene {
        let dev = device(DEFAULT_DEVICE).unwrap();
        let (scroll, sheets) = (HashMap::new(), HashMap::new());
        let params = SceneParams {
            viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: Default::default(),
            ios: IosVersion::Ios27, scroll: &scroll, focus: None, overscroll: false, status_bar: true, chrome: Default::default(), sheets: &sheets,
        };
        let tree: ViewNode = serde_json::from_value(json!({"kind":"presentation","id":"presentation","layers":layers,
            "content":{"kind":"rn","id":"1","component":"RootView","props":{},"children":[
                {"kind":"rn","id":"5","component":"RCTView","props":{"position":"absolute","top":700,"left":20,"width":80,"height":40},"children":[]}]}})).unwrap();
        build_scene(&tree, &params, &mut Fonts::new())
    }

    #[test]
    fn expo_picker_sheet_handles_selection_and_swipe_dismissal() {
        let scene = presented(json!([{"kind":"sheet","dragIndicator":true,"dismiss":91,"content":{
            "kind":"button","id":"choose","action":92,"label":{"kind":"text","id":"name","text":"Choose file"}
        }}]));
        let sheet = scene.nodes.iter().find(|n| n.id == "layer0" && n.sheet.is_some()).unwrap();
        let button = scene.nodes.iter().find(|n| n.action == Some(92)).unwrap();
        assert!(button.bounds.y >= sheet.bounds.y);
        let target = scene.hit_test(button.bounds.x + button.bounds.w / 2.0, button.bounds.y + button.bounds.h / 2.0).unwrap();
        assert_eq!(scene.nodes[target].action, Some(92));

        let mut state = crate::Interaction::default();
        let (x, y) = (201.0, sheet.bounds.y + 4.0);
        state.drag(&scene, crate::DragPhase::Begin, x, y, 0.0);
        state.drag(&scene, crate::DragPhase::Move, x, y + 480.0, 25.0);
        assert!(matches!(state.drag(&scene, crate::DragPhase::End, x, y + 480.0, 30.0), crate::Effect::Action { id: 91, .. }));
    }

    #[test]
    fn expo_picker_cover_fills_the_screen_and_keeps_its_action() {
        let scene = presented(json!([{"kind":"cover","content":{
            "kind":"button","id":"cancel","action":93,"label":{"kind":"text","id":"label","text":"Cancel"}
        }}]));
        let cover = scene.nodes.iter().find(|n| n.id == "cover").unwrap();
        assert_eq!((cover.bounds.x, cover.bounds.y, cover.bounds.w, cover.bounds.h), (0.0, 0.0, 402.0, 874.0));
        let button = scene.nodes.iter().find(|n| n.action == Some(93)).unwrap();
        let target = scene.hit_test(button.bounds.x + button.bounds.w / 2.0, button.bounds.y + button.bounds.h / 2.0).unwrap();
        assert_eq!(scene.nodes[target].action, Some(93));
    }

    #[test]
    fn notification_banners_stack_below_safe_area_and_leave_the_app_interactive() {
        let banner = |action, text| json!({"kind":"banner","action":action,"content":{
            "kind":"text","id":format!("body{action}"),"text":text,"modifiers":[{"lineLimit":{"max":2}}]}});
        let scene = presented(json!([banner(42, "مساء الخير 🌙"), banner(43, "Second")]));
        let first = scene.nodes.iter().find(|n| n.action == Some(42)).unwrap();
        let second = scene.nodes.iter().find(|n| n.action == Some(43)).unwrap();
        assert!(first.bounds.y >= 59.0 && second.bounds.y >= first.bounds.y + first.bounds.h);
        assert!(scene.gesture_targets(first.bounds.x + 3.0, first.bounds.y + 3.0).iter()
            .any(|i| scene.nodes[*i].action == Some(42)));
        assert!(scene.gesture_targets(30.0, 715.0).is_empty());
        assert!(!scene.nodes.iter().any(|n| n.kind == "scrim"));
    }

    fn sheet_layer(extra: Value) -> Value {
        let b = |i: u64, t: &str, role: Option<&str>| {
            let mut v = json!({"kind":"button","id":format!("s#{i}"),"action":1000 + i,"label":{"kind":"text","id":format!("s#{i}#l"),"text":t}});
            if let Some(r) = role { v["role"] = json!(r); }
            v
        };
        let mut l = json!({"kind":"dialog","title":"Photo","titleVisible":true,"message":{"kind":"text","id":"m","text":"Choose"},
            "actions":[b(0, "Cancel", Some("cancel")), b(1, "Delete", Some("destructive")), b(2, "Save", None)],"dismiss":1999});
        for (k, v) in extra.as_object().unwrap() { l[k] = v.clone(); }
        json!([l])
    }

    /// `ActionSheetIOS` without an anchor: the alert-sized card in the middle, buttons stacked with cancel last,
    /// a dim whose tap is the cancel.
    #[test]
    fn action_sheet_is_a_centred_card_with_cancel_last() {
        let s = presented(sheet_layer(json!({})));
        let card = s.nodes.iter().find(|n| n.kind == "sheet" && n.id == "dialog").expect("card");
        assert!((card.bounds.w - 320.0).abs() < 0.01 && (card.bounds.x - 41.0).abs() < 0.01, "{:?}", card.bounds);
        assert!((card.bounds.y + card.bounds.h / 2.0 - (437.0 + 14.0)).abs() < 0.5, "centred 14 pt low: {:?}", card.bounds);
        let ys: Vec<(String, f64)> = s.nodes.iter().filter(|n| n.action.is_some_and(|a| (1000..1003).contains(&a))).map(|n| (n.label.clone().unwrap_or_default(), n.bounds.y)).collect();
        assert_eq!(ys.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["Delete", "Save", "Cancel"]);
        assert!(ys.windows(2).all(|w| (w[1].1 - w[0].1 - 56.0).abs() < 0.01), "stacked 48 + 8: {ys:?}");
        let save = s.nodes.iter().find(|n| n.text.as_ref().is_some_and(|t| t.text == "Save")).unwrap().text.as_ref().unwrap();
        assert_eq!(save.font.weight, 400, "regular weight");
        assert_eq!((save.color.r, save.color.g, save.color.b), (0.0, 0.0, 0.0), "plain buttons in the label color");
        assert!(s.nodes.iter().any(|n| n.id == "dialog#scrim" && n.action == Some(1999)));
    }

    #[test]
    fn action_sheet_style_and_anchor() {
        let dark = presented(sheet_layer(json!({"appearance": "dark"})));
        let save = dark.nodes.iter().find(|n| n.text.as_ref().is_some_and(|t| t.text == "Save")).unwrap().text.as_ref().unwrap();
        assert!(save.color.r > 0.9, "userInterfaceStyle dark: white labels on a light screen");
        let root = dark.nodes.iter().find(|n| n.id == "root").unwrap();
        assert_eq!(root.fill.map(|c| c.r), Some(1.0), "the screen stays light");
        // iPhone ignores the anchor (iOS 27.2: the same centred card).
        let anchored = presented(sheet_layer(json!({"anchor": "5"})));
        let card = anchored.nodes.iter().find(|n| n.id == "dialog").unwrap();
        assert_eq!((card.kind, card.bounds.x), ("sheet", 41.0));
        assert!(!anchored.nodes.iter().any(|n| n.kind == "arrow"));
    }

    #[test]
    fn share_sheet_leaves_out_excluded_activities() {
        let share = |acts: Value| presented(json!([{"kind":"share","items":["https://expo.dev"],"url":true,"dismiss":9,"copy":8,"activities":acts}]));
        let labels = |s: &Scene| s.nodes.iter().filter(|n| n.id.starts_with("layer0#cell") && n.kind == "button").filter_map(|n| n.label.clone()).collect::<Vec<_>>();
        let all = share(json!({"Reminders":1,"Safari":2,"More":3,"Save to Files":4,"Open in Safari":5,"Add to Reading List":6}));
        assert_eq!(labels(&all), ["Reminders", "Safari", "More", "Copy", "Open in Safari", "Add to Reading List"]);
        let some = share(json!({"Safari":2,"More":3,"Save to Files":4,"Add to Reading List":6}));
        assert_eq!(labels(&some), ["Safari", "More", "Copy", "Add to Reading List"]);
        let first = some.nodes.iter().find(|n| n.label.as_deref() == Some("Safari") && n.kind == "button").unwrap().bounds.x;
        let was = all.nodes.iter().find(|n| n.label.as_deref() == Some("Reminders") && n.kind == "button").unwrap().bounds.x;
        assert!((first - was).abs() < 0.01, "cells close up");
    }


    #[test]
    fn browser_presentations_expose_actions_and_file_subtitles() {
        let content = json!({"kind":"button","id":"close","action":123,"label":{"kind":"text","id":"label","text":"Close"}});
        for kind in ["sheet", "cover"] {
            let s = presented(json!([{"kind":kind,"content":content,"dismiss":124}]));
            assert!(s.nodes.iter().any(|n| n.action == Some(123)));
            if kind == "sheet" {
                assert!(s.nodes.iter().any(|n| n.sheet.as_ref().is_some_and(|sheet| sheet.dismiss == Some(124))));
            }
        }
        let s = presented(json!([{"kind":"share","title":"example","subtitle":"Text Document · 22 bytes"}]));
        assert!(s.nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text == "Text Document · 22 bytes")));
    }

    #[test]
    fn share_sheet_for_an_unpreviewed_link_shows_its_host() {
        let s = presented(json!([{"kind":"share","items":["https://user@onesim.invalid:8443/share?x=1"],"url":true,"dismiss":9,"copy":8,"activities":{"Safari":2}}]));
        assert!(s.nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text == "onesim.invalid")), "host as the title");
        let text = presented(json!([{"kind":"share","items":["hello"],"dismiss":9,"copy":8,"activities":{"More":3}}]));
        assert!(text.nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text == "hello")), "text items keep their text");
    }


    /// `resizeMode="repeat"`: the bitmap tiles from the top-left at one pixel per device pixel over the whole box.
    #[test]
    fn image_repeat_tiles_at_natural_size() {
        let png = std::env::temp_dir().join(format!("onesim-rn-tile-{}.png", std::process::id()));
        let mut pm = tiny_skia::Pixmap::new(2, 1).unwrap();
        pm.pixels_mut()[0] = tiny_skia::PremultipliedColorU8::from_rgba(255, 0, 0, 255).unwrap();
        pm.pixels_mut()[1] = tiny_skia::PremultipliedColorU8::from_rgba(0, 0, 255, 255).unwrap();
        pm.save_png(&png).unwrap();
        let s = presented_tree(json!({"kind":"rn","id":"1","component":"RootView","props":{},"children":[
            {"kind":"rn","id":"4","component":"RCTImageView","props":{"position":"absolute","top":100,"left":10,"width":10,"height":5,"resizeMode":"repeat",
                "__simcoreImage":{"path":png.to_str().unwrap(),"width":2,"height":1}},"children":[]}]}));
        let img = s.nodes.iter().find(|n| n.id == "4").unwrap().image.as_ref().unwrap();
        assert_eq!((img.dest.x, img.dest.y, img.dest.w, img.dest.h), (10.0, 100.0, 10.0, 5.0), "fills the box");
        assert_eq!((img.pixmap.width(), img.pixmap.height()), (30, 15), "device pixels of the box");
        let px = |x, y| { let p = img.pixmap.pixel(x, y).unwrap(); (p.red(), p.blue()) };
        assert_eq!([px(0, 0), px(1, 0), px(2, 0), px(29, 14)], [(255, 0), (0, 255), (255, 0), (0, 255)]);
        let cover = presented_tree(json!({"kind":"rn","id":"1","component":"RootView","props":{},"children":[
            {"kind":"rn","id":"4","component":"RCTImageView","props":{"width":10,"height":5,
                "__simcoreImage":{"path":png.to_str().unwrap(),"width":2,"height":1}},"children":[]}]}));
        assert_eq!(cover.nodes.iter().find(|n| n.id == "4").unwrap().image.as_ref().unwrap().pixmap.width(), 2, "other modes keep the bitmap");
    }

    #[test]
    fn video_frame_fits_and_offsets_in_points() {
        let png = std::env::temp_dir().join(format!("onesim-video-layout-{}.png", std::process::id()));
        tiny_skia::Pixmap::new(4, 2).unwrap().save_png(&png).unwrap();
        for (fit, expected) in [("contain", (12.0, 22.0, 100.0, 50.0)), ("cover", (-38.0, -3.0, 200.0, 100.0)), ("fill", (12.0, -3.0, 100.0, 100.0))] {
            let scene = presented_tree(json!({"kind":"rn","id":"1","component":"RootView","props":{},"children":[
                {"kind":"rn","id":"4","component":"ViewManagerAdapter_ExpoVideo_VideoView","props":{"width":100,"height":100,
                "contentFit":fit,"contentPosition":{"dx":12,"dy":-3},"__simcoreImage":{"path":png,"width":4,"height":2}},"children":[]}]}));
            let view = scene.nodes.iter().find(|node| node.id == "4").unwrap();
            let dest = view.image.as_ref().unwrap().dest;
            assert_eq!((dest.x - view.bounds.x, dest.y - view.bounds.y, dest.w, dest.h), expected, "{fit}");
        }
        std::fs::remove_file(png).unwrap();
    }

    fn presented_tree(root: Value) -> Scene {
        let dev = device(DEFAULT_DEVICE).unwrap();
        let (scroll, sheets) = (HashMap::new(), HashMap::new());
        let params = SceneParams {
            viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: Default::default(),
            ios: IosVersion::Ios27, scroll: &scroll, focus: None, overscroll: false, status_bar: true, chrome: Default::default(), sheets: &sheets,
        };
        build_scene(&serde_json::from_value(root).unwrap(), &params, &mut Fonts::new())
    }

    #[test]
    fn transforms_2d_3d_and_origin_map_to_composite() {
        let tree = json!({"kind":"rn","id":"1","component":"RootView","props":{},"children":[
            {"kind":"rn","id":"2","component":"RCTView","props":{"width":100,"height":40,"backgroundColor":0xffff0000u32,"transform":[{"translateX":12},{"scale":1.5},{"rotate":"45deg"}],"transformOrigin":["0%","50%",0]},"children":[]},
            {"kind":"rn","id":"3","component":"RCTView","props":{"width":100,"height":40,"transform":[{"perspective":600},{"rotateY":"30deg"}]},"children":[]},
            {"kind":"rn","id":"4","component":"RCTView","props":{"width":50,"height":20,"transform":[{"translateX":8},{"translateY":-3}]},"children":[]},
            {"kind":"rn","id":"5","component":"ViewManagerAdapter_SymbolModule","props":{"width":20,"height":20,"name":"chevron.right","transform":[{"rotate":"90deg"}]},"children":[]},
            {"kind":"rn","id":"6","component":"RCTView","props":{"width":40,"height":20,"transform":[{"scale":1},{"rotateZ":"0deg"}]},"children":[]},
            {"kind":"rn","id":"7","component":"RCTView","props":{"width":40,"height":20,"transform":[{"perspective":600},{"rotateY":"0deg"}]},"children":[]}
        ]});
        let s = presented_tree(tree);
        let idx = |id: &str| s.nodes.iter().position(|n| n.id == id);
        let find = |id: &str| s.nodes.iter().find(|n| n.id == id).unwrap();
        assert!(matches!(find("2#xform").composite.as_deref(), Some(Composite::Effect(VisualOp::Affine { anchor, .. }, None)) if (*anchor == [0.0, 0.5])));
        assert_eq!(find("2").parent, idx("2#xform"));
        assert!(find("2").composite.is_none());
        assert!(matches!(find("3#xform").composite.as_deref(), Some(Composite::Effect(VisualOp::Projection { .. }, None))));
        assert_eq!(find("3").parent, idx("3#xform"));
        assert!(find("3").composite.is_none());
        // Pure translate, quarter-turn chevron, and identity transforms emit no #xform wrapper.
        assert!(find("4").composite.is_none());
        assert!(idx("4#xform").is_none());
        assert_eq!((find("4").bounds.x, find("4").bounds.y), (8.0, 77.0));
        assert!(find("5").composite.is_none());
        assert_eq!(find("5").label.as_deref(), Some("chevron.down"));
        assert!(idx("6#xform").is_none() && find("6").composite.is_none());
        assert!(idx("7#xform").is_none() && find("7").composite.is_none());

        // Leaf RCTView with transform must still rasterize its fill (not blank white).
        let leaf_tree: ViewNode = serde_json::from_value(json!({
            "kind":"rn","id":"1","component":"RootView","props":{},"children":[
                {"kind":"rn","id":"2","component":"RCTView","props":{"width":60,"height":60,"backgroundColor":0xffff0000u32,"transform":[{"scale":1.5}]},"children":[]}
            ]
        })).unwrap();
        let dev = device(DEFAULT_DEVICE).unwrap();
        let (scroll, sheets) = (HashMap::new(), HashMap::new());
        let params = SceneParams {
            viewport: (200.0, 200.0), device: dev, scale: 1.0, appearance: Appearance::Light, dynamic_type: Default::default(),
            ios: IosVersion::Ios27, scroll: &scroll, focus: None, overscroll: false, status_bar: false, chrome: Default::default(), sheets: &sheets,
        };
        let mut fonts = Fonts::new();
        let leaf_scene = build_scene(&leaf_tree, &params, &mut fonts);
        let pm = crate::render(&leaf_scene, &mut fonts, 1.0);
        let red_pixels = pm.pixels().iter().filter(|p| p.red() > 200 && p.green() < 20 && p.blue() < 20).count();
        assert!(red_pixels > 3000, "transformed leaf must paint red fill pixels, got {red_pixels}");
    }

    #[test]
    fn scroll_props_overscroll_and_pull_to_refresh() {
        let tree: ViewNode = serde_json::from_value(json!({
            "kind":"rn","id":"1","component":"RootView","props":{},"children":[
                {"kind":"rn","id":"7","component":"RCTScrollView","props":{
                    "height":400,"bounces":true,"alwaysBounceVertical":true,"decelerationRate":"fast",
                    "pagingEnabled":false,"snapToInterval":80,"snapToOffsets":[0,80,160],"snapToAlignment":"center",
                    "showsVerticalScrollIndicator":false
                },"children":[
                    {"kind":"rn","id":"8","component":"PullToRefreshView","props":{"refreshing":false},"children":[]},
                    {"kind":"rn","id":"9","component":"RCTScrollContentView","props":{},"children":[
                        {"kind":"rn","id":"10","component":"RCTView","props":{"height":900},"children":[]}
                    ]}
                ]}
            ]
        })).unwrap();
        let dev = device(DEFAULT_DEVICE).unwrap();
        let mut scroll = HashMap::new();
        scroll.insert("7".to_string(), (0.0, -30.0));
        let params = SceneParams {
            viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: Default::default(),
            ios: IosVersion::Ios27, scroll: &scroll, focus: None, overscroll: true, status_bar: false, chrome: Default::default(), sheets: &HashMap::new(),
        };
        let scene = build_scene(&tree, &params, &mut Fonts::new());
        let sv = scene.nodes.iter().find(|n| n.id == "7").unwrap();
        let info = sv.scroll.as_ref().unwrap();
        assert_eq!(info.offset.1, -30.0);
        assert!(info.bounces && info.always_bounce_vertical);
        assert_eq!(info.deceleration_rate, 0.99);
        assert_eq!(info.snap_interval, Some(80.0));
        assert_eq!(info.snap_offsets, vec![0.0, 80.0, 160.0]);
        assert_eq!(info.snap_alignment, SnapAlignment::Center);
        assert!(!info.shows_indicators);
        let ptr = scene.nodes.iter().find(|n| n.id == "8").unwrap();
        assert!(matches!(ptr.glyph, Some((Glyph::SpinnerLarge { spins: false, .. }, _))));
        assert!(ptr.opacity > 0.1 && ptr.opacity < 1.0);
    }

    #[test]
    fn modal_animation_and_page_sheet() {
        let tree = json!({"kind":"rn","id":"1","component":"RootView","props":{},"children":[
            {"kind":"rn","id":"2","component":"RCTModalHostView","props":{"visible":true,"animationType":"slide","presentationStyle":"pageSheet"},"children":[
                {"kind":"rn","id":"3","component":"RCTView","props":{"flex":1},"children":[]}
            ]},
            {"kind":"rn","id":"4","component":"RCTModalHostView","props":{"visible":true,"animationType":"fade","transparent":true},"children":[
                {"kind":"rn","id":"5","component":"RCTView","props":{"flex":1},"children":[]}
            ]}
        ]});
        let s = presented_tree(tree);
        assert!(s.nodes.iter().any(|n| n.id == "2#scrim" && n.hit_block));
        let card = s.nodes.iter().find(|n| n.id == "2").unwrap();
        assert!(card.bounds.y >= 62.0 && card.radius == 40.0 && card.sheet.is_some());
        let tr = card.anim.as_ref().and_then(|a| a.transition.as_ref()).unwrap();
        assert!(tr.insertion.offset.is_some());
        let fade_modal = s.nodes.iter().find(|n| n.id == "4").unwrap();
        let ftr = fade_modal.anim.as_ref().and_then(|a| a.transition.as_ref()).unwrap();
        assert_eq!(ftr.insertion.opacity, Some(0.0));
    }

    #[test]
    fn native_stack_nav_screen_and_swipe_back() {
        let screen = |id: &str, title: &str, body: Value| {
            json!({"kind":"rn","id":id,"component":"RNSScreen","props":{},"children":[
                {"kind":"rn","id":format!("{id}c"),"component":"RNSScreenContentWrapper","props":{"flex":1},"children":[body]},
                {"kind":"rn","id":format!("{id}h"),"component":"RNSScreenStackHeaderConfig","props":{"title":title},"children":[]}
            ]})
        };
        let tree: ViewNode = serde_json::from_value(json!({"kind":"rn","id":"1","component":"RootView","props":{},"children":[
            {"kind":"rn","id":"2","component":"RNSScreenStack","props":{"flex":1},"children":[
                screen("10", "Root", json!({"kind":"rn","id":"11","component":"RCTView","props":{"flex":1},"children":[]})),
                screen("20", "Detail", json!({"kind":"rn","id":"21","component":"RCTView","props":{"flex":1},"children":[]}))
            ]}
        ]})).unwrap();
        let dev = device(DEFAULT_DEVICE).unwrap();
        let chrome = crate::ChromeParams { nav_back_x: Some(100.0), ..Default::default() };
        let params = SceneParams {
            viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: Default::default(),
            ios: IosVersion::Ios27, scroll: &HashMap::new(), focus: None, overscroll: false, status_bar: true, chrome, sheets: &HashMap::new(),
        };
        let s = build_scene(&tree, &params, &mut Fonts::new());
        let stack = s.nodes.iter().find(|n| n.id == "2").unwrap();
        assert_eq!(stack.nav_back, Some(2));
        // Under-screen renders with -0.30 parallax during interactive swipe-back.
        let under = s.nodes.iter().find(|n| n.id == "11").unwrap();
        assert!((under.bounds.x - (-0.30 * (402.0 - 100.0))).abs() < 0.01);
        let nav_wrap = s.nodes.iter().find(|n| n.kind == "nav_screen").unwrap();
        assert_eq!((nav_wrap.nav_depth, nav_wrap.bounds.x), (Some(2), 100.0));
        let top = s.nodes.iter().find(|n| n.id == "21").unwrap();
        assert_eq!(top.bounds.x, 100.0);
        let back = s.nodes.iter().find(|n| n.id == "2#back").unwrap();
        assert_eq!(back.bounds.x, 116.0);
    }

    #[test]
    fn malformed_transforms_zero_origin_and_edge_deceleration_rates() {
        let tree = json!({"kind":"rn","id":"1","component":"RootView","props":{},"children":[
            {"kind":"rn","id":"2","component":"RCTView","props":{"width":0,"height":0,"transform":[],"transformOrigin":[10,10,0]},"children":[]},
            {"kind":"rn","id":"3","component":"RCTView","props":{"width":50,"height":30,"transform":[{"scale":null},{"rotate":"invalid"},42],"transformOrigin":["50%","50%",0]},"children":[]},
            {"kind":"rn","id":"4","component":"RCTView","props":{"width":50,"height":30,"transform":[{"translateX":0},{"rotateZ":"0deg"}]},"children":[]},
            {"kind":"rn","id":"5","component":"RCTScrollView","props":{"height":200,"decelerationRate":-0.5},"children":[
                {"kind":"rn","id":"6","component":"RCTScrollContentView","props":{},"children":[
                    {"kind":"rn","id":"7","component":"RCTView","props":{"height":600},"children":[]}
                ]}
            ]},
            {"kind":"rn","id":"8","component":"RCTScrollView","props":{"height":200,"decelerationRate":999.0},"children":[
                {"kind":"rn","id":"9","component":"RCTScrollContentView","props":{},"children":[
                    {"kind":"rn","id":"10","component":"RCTView","props":{"height":600},"children":[]}
                ]}
            ]},
            {"kind":"rn","id":"11","component":"RCTScrollView","props":{"height":200,"decelerationRate":"bad"},"children":[
                {"kind":"rn","id":"12","component":"RCTScrollContentView","props":{},"children":[
                    {"kind":"rn","id":"13","component":"RCTView","props":{"height":600},"children":[]}
                ]}
            ]}
        ]});
        let s = presented_tree(tree);
        for id in ["2", "3", "4"] {
            let n = s.nodes.iter().find(|n| n.id == id).unwrap();
            assert!(n.bounds.x.is_finite() && n.bounds.y.is_finite() && n.composite.is_none());
            assert!(!s.nodes.iter().any(|n| n.id == format!("{id}#xform")));
        }
        for id in ["5", "8", "11"] {
            let rate = s.nodes.iter().find(|n| n.id == id).unwrap().scroll.as_ref().unwrap().deceleration_rate;
            assert!(rate.is_finite(), "scroll {id} rate={rate}");
        }
    }

    #[test]
    fn deep_nested_screens_and_unicode_rtl_nav_titles() {
        let screen = |id: &str, title: &str, back_title: Option<&str>| {
            let mut hprops = serde_json::Map::new();
            hprops.insert("title".into(), json!(title));
            if let Some(bt) = back_title {
                hprops.insert("backTitle".into(), json!(bt));
            }
            json!({"kind":"rn","id":id,"component":"RNSScreen","props":{},"children":[
                {"kind":"rn","id":format!("{id}c"),"component":"RNSScreenContentWrapper","props":{"flex":1},"children":[
                    {"kind":"rn","id":format!("{id}b"),"component":"RCTView","props":{"flex":1},"children":[]}
                ]},
                {"kind":"rn","id":format!("{id}h"),"component":"RNSScreenStackHeaderConfig","props":hprops,"children":[]}
            ]})
        };
        let s = presented_tree(json!({"kind":"rn","id":"1","component":"RootView","props":{},"children":[
            {"kind":"rn","id":"2","component":"RNSScreenStack","props":{"flex":1},"children":[
                screen("10", "Root", None),
                screen("20", "Level 2", Some("Root")),
                screen("30", "Level 3", Some("Level 2")),
                screen("40", "الإعدادات ⚙️", Some("رجوع"))
            ]}
        ]}));
        let stack = s.nodes.iter().find(|n| n.id == "2").unwrap();
        assert_eq!(stack.nav_back, Some(2));
        let nav_wrap = s.nodes.iter().find(|n| n.kind == "nav_screen").unwrap();
        assert_eq!(nav_wrap.nav_depth, Some(4));
        assert!(s.nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.contains("الإعدادات ⚙️"))));
        assert!(s.nodes.iter().all(|n| n.bounds.x.is_finite() && n.bounds.y.is_finite()));
    }

}
