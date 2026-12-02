//! Control, label and text styling (issue #146): label styles, control sizes, border shapes, menu indicators,
//! redaction, symbol variants and effects, and the preferred color scheme.

use super::modifiers::variant_symbol_name;
use super::*;

fn params<'a>(dev: &'a Device, scroll: &'a HashMap<String, (f64, f64)>, sheets: &'a HashMap<String, crate::SheetPos>, ios: IosVersion) -> SceneParams<'a> {
    SceneParams { viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: DynamicTypeSize::Large,
        ios, scroll, focus: None, sheets, overscroll: false, status_bar: false, chrome: Default::default() }
}

fn scene_on(json: &str, ios: IosVersion) -> Scene {
    let v: ViewNode = serde_json::from_str(json).unwrap();
    let dev = Device { island: None, ..*crate::device::device("iphone-18-pro").unwrap() };
    let (scroll, sheets) = (HashMap::new(), HashMap::new());
    layout(&v, &params(&dev, &scroll, &sheets, ios), &mut Fonts::new())
}

fn scene(json: &str) -> Scene {
    scene_on(json, IosVersion::Ios27)
}

fn node<'a>(s: &'a Scene, id: &str) -> &'a Node {
    s.nodes.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no node {id}"))
}

fn has(s: &Scene, id: &str) -> bool {
    s.nodes.iter().any(|n| n.id == id)
}

fn label(style: Option<&str>) -> String {
    let mods = style.map_or(String::new(), |s| format!(r#","modifiers":[{{"labelStyle":"{s}"}}]"#));
    format!(r#"{{"kind":"label","id":"l","title":{{"kind":"text","id":"l/t","text":"Inbox"}},"icon":{{"kind":"image","id":"l/i","systemName":"tray"}}{mods}}}"#)
}

#[test]
fn label_styles_pick_their_parts() {
    let both = scene(&label(None));
    let icon_only = scene(&label(Some("iconOnly")));
    let title_only = scene(&label(Some("titleOnly")));
    let title_and_icon = scene(&label(Some("titleAndIcon")));
    assert!(has(&both, "l/i") && has(&both, "l/t"));
    assert!(has(&icon_only, "l/i") && !has(&icon_only, "l/t"));
    assert!(!has(&title_only, "l/i") && has(&title_only, "l/t"));
    // The title still names the label for accessibility.
    assert_eq!(node(&icon_only, "l").label.as_deref(), Some("Inbox"));
    assert!((node(&icon_only, "l").bounds.w - node(&icon_only, "l/i").bounds.w).abs() < 0.01);
    assert!(node(&title_only, "l").bounds.w < node(&both, "l").bounds.w);
    assert_eq!(node(&title_and_icon, "l").bounds, node(&both, "l").bounds);
}

#[test]
fn toolbar_label_style_title_only_keeps_the_title() {
    // A toolbar button shows a Label's icon, unless `.titleOnly` asks for the title.
    let bar = |mods: &str| scene(&format!(r#"{{"kind":"navigation","id":"n","title":"T","content":{{"kind":"text","id":"c","text":"x"}},
        "chrome":{{"items":[{{"region":"trailing","content":{{"kind":"button","id":"b","action":1,"style":"automatic","label":{}{mods}}}}}]}}}}"#, label(None)));
    let plain = bar("");
    let titled = bar(r#","modifiers":[{"labelStyle":"titleOnly"}]"#);
    let both = bar(r#","modifiers":[{"labelStyle":"titleAndIcon"}]"#);
    assert!(has(&plain, "b") && !has(&plain, "l/t") && has(&plain, "l/i"));
    assert!(has(&titled, "l/t") && !has(&titled, "l/i"));
    assert!(has(&both, "l/t") && has(&both, "l/i"));
}

fn bordered(size: &str, shape: &str, label: &str) -> Scene {
    scene(&format!(r#"{{"kind":"button","id":"b","action":1,"style":"bordered","label":{label},
        "modifiers":[{{"controlSize":"{size}"}},{{"buttonBorderShape":{shape}}}]}}"#))
}

const TEXT: &str = r#"{"kind":"text","id":"t","text":"Bordered"}"#;
const PLUS: &str = r#"{"kind":"image","id":"i","systemName":"plus"}"#;

#[test]
fn control_size_sets_bordered_button_metrics() {
    let h = |size| node(&bordered(size, r#"{"shape":"automatic"}"#, TEXT), "b").bounds.h;
    // iOS 27.2: mini and small 28, regular 34.33, large and extraLarge 50.33.
    assert!((h("mini") - 28.0).abs() < 0.5, "{}", h("mini"));
    assert_eq!(h("mini"), h("small"));
    assert!((h("regular") - 34.33).abs() < 0.5, "{}", h("regular"));
    assert!((h("large") - 50.33).abs() < 0.5, "{}", h("large"));
    assert_eq!(h("large"), h("extraLarge"));
    // Small uses the subheadline size: the label is narrower.
    let w = |size| node(&bordered(size, r#"{"shape":"automatic"}"#, TEXT), "t").bounds.w;
    assert!(w("small") < w("regular"));
    assert_eq!(w("large"), w("regular"));
}

#[test]
fn border_shapes() {
    let b = |shape| node(&bordered("regular", shape, TEXT), "b").clone();
    assert_eq!(b(r#"{"shape":"automatic"}"#).radius, PILL);
    assert_eq!(b(r#"{"shape":"capsule"}"#).radius, PILL);
    assert_eq!(b(r#"{"shape":"roundedRectangle"}"#).radius, BUTTON_REGULAR.3);
    assert_eq!(b(r#"{"shape":"roundedRectangle","radius":4}"#).radius, 4.0);
    assert_eq!(b(r#"{"shape":"roundedRectangle","radius":-3}"#).radius, 0.0);
    let large = node(&bordered("large", r#"{"shape":"roundedRectangle"}"#, TEXT), "b").radius;
    assert_eq!(large, BUTTON_LARGE.3);
    for ios in [IosVersion::Ios26, IosVersion::Ios27] {
        let s = scene_on(&format!(r#"{{"kind":"button","id":"b","action":1,"style":"bordered","label":{PLUS},
            "modifiers":[{{"buttonBorderShape":{{"shape":"circle"}}}}]}}"#), ios);
        let c = node(&s, "b");
        assert!((c.bounds.w - c.bounds.h).abs() < 0.01 && c.radius == PILL, "{ios:?} {:?}", c.bounds);
    }
}

#[test]
fn menu_indicator_hides_picker_chevrons() {
    let picker = |mods: &str| scene(&format!(r#"{{"kind":"picker","id":"p","style":"menu","label":{{"kind":"text","id":"p/l","text":"Flavor"}},
        "options":[{{"text":"Vanilla","action":1}},{{"text":"Mint","action":2}}],"selected":0,"open":3,"modifiers":[{mods}]}}"#));
    let shown = picker(r#"{"menuIndicator":"visible"}"#);
    let auto = picker("");
    let hidden = picker(r#"{"menuIndicator":"hidden"}"#);
    assert!(has(&shown, "p#chevron") && has(&auto, "p#chevron") && !has(&hidden, "p#chevron"));
    assert!(node(&hidden, "p").bounds.w < node(&shown, "p").bounds.w);
    // Standalone, the picker is the value and chevrons alone (no label).
    assert!(!has(&shown, "p/l"));
    assert_eq!(node(&hidden, "p").action, Some(3));
}

#[test]
fn redaction_draws_bars_and_blocks() {
    let doc = |redacted: &str, inner: &str| scene(&format!(r#"{{"kind":"vstack","id":"v","spacing":8,"alignment":"leading","children":[
        {{"kind":"text","id":"a","text":"A redacted paragraph that wraps onto a second line of text."}},
        {{"kind":"text","id":"u","text":"Unredacted","modifiers":[{inner}]}},
        {{"kind":"image","id":"i","systemName":"star.fill"}}],
        "modifiers":[{{"padding":{{"top":0,"leading":24,"bottom":0,"trailing":24}}}},{{"frame":{{"width":402,"alignment":"leading"}}}}{redacted}]}}"#));
    let plain = doc("", "");
    let red = doc(r#",{"redacted":"placeholder"}"#, r#"{"redacted":null}"#);
    let privacy = doc(r#",{"redacted":"privacy"}"#, "");
    assert!(node(&plain, "a").text.is_some());
    // Placeholder: no glyphs, one bar per line; wrapped lines span the offered width.
    assert!(node(&red, "a").text.is_none());
    assert_eq!(node(&red, "a").bounds, node(&plain, "a").bounds);
    let (b0, b1) = (node(&red, "a#redacted0").bounds, node(&red, "a#redacted1").bounds);
    assert!((b0.w - 354.0).abs() < 0.5 && b1.w < b0.w && b1.y > b0.y, "{b0:?} {b1:?}");
    assert!((b0.h - 12.0).abs() < 0.01);
    assert!(!has(&red, "a#redacted2"));
    // `.unredacted()` inside restores the text.
    assert!(node(&red, "u").text.is_some());
    // A symbol becomes a point-size block.
    assert!(node(&red, "i").symbol.is_none() && node(&red, "i#redacted").bounds.w == 17.0);
    // Privacy redaction: a bar inset from both ends.
    let (p, t) = (node(&privacy, "u#redacted0").bounds, node(&plain, "u").bounds);
    assert!((p.x - t.x - REDACTION_PRIVACY_INSET.0).abs() < 0.01 && p.x + p.w < t.x + t.w);
    // Bars take the content color at 16%.
    assert!((node(&red, "a#redacted0").fill.unwrap().a - REDACTION_ALPHA).abs() < 1e-6);
}

#[test]
fn symbol_variants_compose_and_fall_back() {
    let known = |n: &str| ["heart", "heart.fill", "heart.circle", "heart.circle.fill", "bell", "bell.slash", "bell.slash.fill", "pencil"].contains(&n);
    assert_eq!(variant_symbol_name("heart", 0, known), "heart");
    assert_eq!(variant_symbol_name("heart", 8, known), "heart.fill");
    assert_eq!(variant_symbol_name("heart", 1 | 8, known), "heart.circle.fill");
    assert_eq!(variant_symbol_name("bell", 16 | 8, known), "bell.slash.fill");
    // Missing variants drop to the nearest existing symbol.
    assert_eq!(variant_symbol_name("pencil", 8, known), "pencil");
    assert_eq!(variant_symbol_name("heart", 2 | 8, known), "heart.fill");
    assert_eq!(variant_symbol_name("bell", 16 | 1, known), "bell.slash");
    // Already-suffixed names are not doubled.
    assert_eq!(variant_symbol_name("heart.fill", 8, known), "heart.fill");
    assert_eq!(variant_symbol_name("", 8, known), "");
    // In a scene, the image draws the variant (SF Symbols or the Phosphor fallback both know heart.fill).
    let s = scene(r#"{"kind":"image","id":"i","systemName":"heart","modifiers":[{"symbolVariant":["fill"]}]}"#);
    let drawn = node(&s, "i").symbol.as_ref().map(|r| r.spec.name.clone());
    assert!(matches!(drawn.as_deref(), Some("heart.fill" | "heart")), "{drawn:?}");
}

#[test]
fn symbol_effects_rest_state() {
    let img = |effect: &str| scene(&format!(r#"{{"kind":"image","id":"i","systemName":"mic","modifiers":[{{"symbolEffect":{effect}}}]}}"#));
    let plain = scene(r#"{"kind":"image","id":"i","systemName":"mic"}"#);
    let hidden = img(r#"{"effect":"disappear","active":true}"#);
    let appear = img(r#"{"effect":"appear","active":false}"#);
    let up = img(r#"{"effect":"scale","direction":"up","active":true}"#);
    let down = img(r#"{"effect":"scale","direction":"down","active":true}"#);
    let off = img(r#"{"effect":"scale","direction":"up","active":false}"#);
    let bounce = img(r#"{"effect":"bounce","active":false}"#);
    let frame = node(&plain, "i").bounds;
    assert!(node(&hidden, "i").symbol.is_none() && node(&hidden, "i").bounds == frame);
    for s in [&appear, &off, &bounce] {
        assert!(node(s, "i").symbol.is_some() && !has(s, "i#effect"));
    }
    let (u, d) = (node(&up, "i#effect").bounds, node(&down, "i#effect").bounds);
    assert_eq!(node(&up, "i").bounds, frame);
    assert!(u.w > frame.w && d.w < frame.w);
    assert!((u.x + u.w / 2.0 - (frame.x + frame.w / 2.0)).abs() < 0.01, "scaled around the centre");
}

#[test]
fn preferred_color_scheme_on_the_root_sets_the_window_appearance() {
    let dev = Device { island: None, ..*crate::device::device("iphone-18-pro").unwrap() };
    let (scroll, sheets) = (HashMap::new(), HashMap::new());
    let p = params(&dev, &scroll, &sheets, IosVersion::Ios27);
    let mut fonts = Fonts::new();
    let tree = |m: &str| -> ViewNode { serde_json::from_str(&format!(r#"{{"kind":"text","id":"t","text":"x","modifiers":[{m}]}}"#)).unwrap() };
    assert_eq!(crate::build_scene(&tree(""), &p, &mut fonts).appearance, Appearance::Light);
    let dark = crate::build_scene(&tree(r#"{"preferredColorScheme":"dark"}"#), &p, &mut fonts);
    assert_eq!(dark.appearance, Appearance::Dark);
    // Primary text follows: white in dark.
    assert!(node(&dark, "t").text.as_ref().unwrap().color.r > 0.9);
    let light = crate::build_scene(&tree(r#"{"preferredColorScheme":"light"}"#), &SceneParams { appearance: Appearance::Dark, ..p.reborrow() }, &mut fonts);
    assert_eq!(light.appearance, Appearance::Light);
}
