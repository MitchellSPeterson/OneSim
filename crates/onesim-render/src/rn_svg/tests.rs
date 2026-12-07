//! react-native-svg on the host: the SVG written for usvg, the iOS hit rules, the `RNSVGRenderableModule` queries,
//! paint-server emulation and the edges (empty, degenerate, huge, malformed, deep, unicode).
use super::*;

const RED: u64 = 0xFFFF_3B30;
const BLUE: u64 = 0xFF00_7AFF;

/// A view as the guest sends it (`kind: rn`).
fn v(id: u64, component: &str, props: Value, children: Vec<Value>) -> Value {
    json!({ "kind": "rn", "id": id.to_string(), "component": component, "props": props, "children": children })
}
fn fill(argb: u64) -> Value {
    json!({ "type": 0, "payload": argb })
}
/// An Svg view `w` x `h` with one root group (as `<Svg>` renders) holding `children`.
fn svg(w: f64, h: f64, extra: Value, children: Vec<Value>) -> ViewNode {
    let mut props = json!({ "bbWidth": w, "bbHeight": h, "width": w, "height": h });
    if let (Some(p), Some(e)) = (props.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    serde_json::from_value(v(1, "RNSVGSvgView", props, vec![v(2, "RNSVGGroup", json!({ "fill": fill(0xFF00_0000) }), children)])).unwrap()
}
fn fonts() -> Fonts {
    Fonts::new()
}
fn shapes_of(tree: &ViewNode, w: f64, h: f64) -> Arc<Shapes> {
    let mut f = fonts();
    let mut env = Env { fonts: &mut f, loaded: &[], foreign: None };
    shapes(tree, w, h, &mut env).expect("hit document parses")
}
fn render_xml(tree: &ViewNode, w: f64, h: f64) -> String {
    let s = shapes_of(tree, w, h);
    let vb = xml::write(tree, w, h, xml::Mode::Hit, None).viewbox;
    let geom = |t: u64| s.geom(t, vb);
    xml::write(tree, w, h, xml::Mode::Render, Some(&geom)).xml
}
fn query(tree: &ViewNode, w: f64, h: f64, tag: u64, method: &str, options: Value) -> Value {
    let mut f = fonts();
    super::query(&mut f, &json!({ "tree": serde_json::to_value(tree).unwrap(), "width": w, "height": h, "tag": tag, "method": method, "options": options })).unwrap()
}
fn pixel(pm: &Pixmap, x: u32, y: u32) -> [u8; 4] {
    let c = pm.pixel(x, y).unwrap().demultiply();
    [c.red(), c.green(), c.blue(), c.alpha()]
}
fn drawn(tree: &ViewNode, w: f64, h: f64, scale: f64) -> Drawn {
    let mut f = fonts();
    let mut env = Env { fonts: &mut f, loaded: &[], foreign: None };
    draw(tree, w, h, scale, &mut env).expect("drawn")
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.01, "{a} != {b}");
}
fn rect_eq(r: &Value, x: f64, y: f64, w: f64, h: f64) {
    near(r["x"].as_f64().unwrap(), x);
    near(r["y"].as_f64().unwrap(), y);
    near(r["width"].as_f64().unwrap(), w);
    near(r["height"].as_f64().unwrap(), h);
}

#[test]
fn draws_shapes_at_the_device_scale() {
    let tree = svg(100.0, 50.0, json!({}), vec![v(3, "RNSVGRect", json!({ "fill": fill(RED), "propList": ["fill"], "x": 10, "y": 10, "width": 30, "height": 30 }), vec![])]);
    let d = drawn(&tree, 100.0, 50.0, 3.0);
    let pm = d.pixmap.unwrap();
    assert_eq!((pm.width(), pm.height()), (300, 150));
    assert_eq!(pixel(&pm, 75, 75), [0xFF, 0x3B, 0x30, 255]);
    assert_eq!(pixel(&pm, 150, 75)[3], 0, "outside the rect: transparent");
}

#[test]
fn view_box_and_preserve_aspect_ratio() {
    // viewBox 0 0 10 10 into 100 x 50: meet scales by 5 and centres horizontally (xMidYMid).
    let rect = || v(3, "RNSVGRect", json!({ "fill": fill(RED), "propList": ["fill"], "x": 0, "y": 0, "width": 10, "height": 10 }), vec![]);
    let vb = |align: &str, slice: i64| json!({ "minX": 0, "minY": 0, "vbWidth": 10, "vbHeight": 10, "align": align, "meetOrSlice": slice });
    let meet = svg(100.0, 50.0, vb("xMidYMid", 0), vec![rect()]);
    rect_eq(&query(&meet, 100.0, 50.0, 3, "getBBox", json!({ "fill": true })), 0.0, 0.0, 10.0, 10.0);
    let ctm = query(&meet, 100.0, 50.0, 3, "getCTM", Value::Null);
    near(ctm["a"].as_f64().unwrap(), 5.0);
    near(ctm["e"].as_f64().unwrap(), 25.0);
    // xMinYMin slice: scale 10 from the top left.
    let slice = svg(100.0, 50.0, vb("xMinYMin", 1), vec![rect()]);
    let ctm = query(&slice, 100.0, 50.0, 3, "getCTM", Value::Null);
    near(ctm["a"].as_f64().unwrap(), 10.0);
    near(ctm["e"].as_f64().unwrap(), 0.0);
    // none: stretched.
    let none = svg(100.0, 50.0, vb("none", 0), vec![rect()]);
    let ctm = query(&none, 100.0, 50.0, 3, "getCTM", Value::Null);
    near(ctm["a"].as_f64().unwrap(), 10.0);
    near(ctm["d"].as_f64().unwrap(), 5.0);
}

#[test]
fn hit_testing_follows_ios() {
    let responder = |extra: Value| {
        let mut p = json!({ "responsible": true, "onStartShouldSetResponder": true });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        p
    };
    let tree = svg(
        200.0,
        200.0,
        json!({}),
        vec![
            // A filled circle that responds.
            v(3, "RNSVGCircle", responder(json!({ "fill": fill(BLUE), "propList": ["fill"], "cx": 40, "cy": 40, "r": 30 })), vec![]),
            // A group that responds for its children.
            v(4, "RNSVGGroup", responder(json!({})), vec![v(5, "RNSVGRect", json!({ "fill": fill(RED), "propList": ["fill"], "x": 100, "y": 10, "width": 40, "height": 40 }), vec![])]),
            // An unfilled ring: its fill area still hits (iOS hits the fill path whatever the fill), as does its stroke.
            v(6, "RNSVGCircle", responder(json!({ "fill": null, "stroke": fill(RED), "strokeWidth": 10, "propList": ["fill", "stroke", "strokeWidth"], "cx": 40, "cy": 140, "r": 30 })), vec![]),
            // pointerEvents none: transparent to touches, the circle under it takes them.
            v(7, "RNSVGCircle", responder(json!({ "fill": fill(BLUE), "propList": ["fill"], "cx": 140, "cy": 140, "r": 30 })), vec![]),
            v(8, "RNSVGRect", json!({ "pointerEvents": "none", "fill": fill(RED), "propList": ["fill"], "x": 110, "y": 110, "width": 60, "height": 60 }), vec![]),
        ],
    );
    let s = shapes_of(&tree, 200.0, 200.0);
    assert_eq!(s.target(40.0, 40.0), Some(3));
    assert_eq!(s.target(120.0, 30.0), Some(4), "a child of a responding group: the group");
    assert_eq!(s.hit(120.0, 30.0), Some(5));
    assert_eq!(s.target(40.0, 140.0), Some(6), "the unfilled ring's centre");
    assert_eq!(s.target(40.0, 106.0), Some(6), "on the stroke, outside the fill path");
    assert_eq!(s.target(140.0, 140.0), Some(7), "through the pointerEvents=none rect");
    assert_eq!(s.target(115.0, 115.0), None, "the pointerEvents=none rect alone: the Svg view");
    assert_eq!(s.target(190.0, 10.0), None, "empty space: the Svg view");
    assert_eq!(s.target(-5.0, -5.0), None);
    // Through the scene's hook.
    let h = SvgHit { shapes: s.clone(), origin: (10.0, 20.0), tag: 3 };
    assert!(h.contains(50.0, 60.0));
    assert!(!h.contains(200.0, 200.0));
    assert!(!h.contains(40.0, 40.0) || s.target(30.0, 20.0) == Some(3));
}

#[test]
fn clip_paths_limit_hits_and_bounds() {
    let tree = svg(
        200.0,
        100.0,
        json!({}),
        vec![
            v(3, "RNSVGDefs", json!({}), vec![v(4, "RNSVGClipPath", json!({ "name": "half" }), vec![v(5, "RNSVGRect", json!({ "x": 0, "y": 0, "width": 50, "height": 100 }), vec![])])]),
            v(6, "RNSVGRect", json!({ "responsible": true, "clipPath": "half", "fill": fill(RED), "propList": ["fill"], "x": 0, "y": 0, "width": 100, "height": 100 }), vec![]),
        ],
    );
    let s = shapes_of(&tree, 200.0, 100.0);
    assert_eq!(s.target(25.0, 50.0), Some(6));
    assert_eq!(s.target(75.0, 50.0), None, "clipped away");
    rect_eq(&query(&tree, 200.0, 100.0, 6, "getBBox", json!({ "fill": true })), 0.0, 0.0, 100.0, 100.0);
    rect_eq(&query(&tree, 200.0, 100.0, 6, "getBBox", json!({ "fill": true, "clipped": true })), 0.0, 0.0, 50.0, 100.0);
}

#[test]
fn bounding_boxes_by_option() {
    let tree = svg(
        200.0,
        100.0,
        json!({}),
        vec![v(3, "RNSVGCircle", json!({ "fill": null, "stroke": fill(RED), "strokeWidth": 10, "propList": ["fill", "stroke", "strokeWidth"], "cx": 50, "cy": 50, "r": 20 }), vec![])],
    );
    rect_eq(&query(&tree, 200.0, 100.0, 3, "getBBox", json!({ "fill": true })), 30.0, 30.0, 40.0, 40.0);
    rect_eq(&query(&tree, 200.0, 100.0, 3, "getBBox", json!({ "fill": true, "stroke": true })), 25.0, 25.0, 50.0, 50.0);
    rect_eq(&query(&tree, 200.0, 100.0, 3, "getBBox", json!({})), 0.0, 0.0, 0.0, 0.0);
    // Unknown tag: an empty box, not an error.
    rect_eq(&query(&tree, 200.0, 100.0, 999, "getBBox", json!({ "fill": true })), 0.0, 0.0, 0.0, 0.0);
}

#[test]
fn points_in_fill_and_stroke() {
    let tree = svg(
        200.0,
        200.0,
        json!({}),
        vec![v(3, "RNSVGGroup", json!({ "matrix": [2, 0, 0, 2, 100, 100] }), vec![v(4, "RNSVGRect", json!({ "fill": fill(RED), "stroke": fill(BLUE), "strokeWidth": 4, "propList": ["fill", "stroke", "strokeWidth"], "x": 0, "y": 0, "width": 10, "height": 10 }), vec![])])],
    );
    // The point is in the element's parent coordinates (the group's), as iOS's hitTest: takes it.
    assert_eq!(query(&tree, 200.0, 200.0, 4, "isPointInFill", json!({ "x": 5, "y": 5 })), json!(true));
    assert_eq!(query(&tree, 200.0, 200.0, 4, "isPointInFill", json!({ "x": 105, "y": 105 })), json!(false));
    assert_eq!(query(&tree, 200.0, 200.0, 4, "isPointInFill", json!({ "x": "a" })), json!(false), "no point");
    // The stroke: in the element's coordinates, the outline of width 4 around the rect.
    assert_eq!(query(&tree, 200.0, 200.0, 4, "isPointInStroke", json!({ "x": 0, "y": 5 })), json!(true));
    assert_eq!(query(&tree, 200.0, 200.0, 4, "isPointInStroke", json!({ "x": 5, "y": 5 })), json!(false));
    assert_eq!(query(&tree, 200.0, 200.0, 4, "isPointInStroke", json!({ "x": 11.5, "y": 5 })), json!(true));
    assert_eq!(query(&tree, 200.0, 200.0, 4, "isPointInStroke", json!({ "x": 13, "y": 5 })), json!(false));
    // CTM: the group's matrix; client rect: the rect through it, with its stroke.
    let m = query(&tree, 200.0, 200.0, 4, "getScreenCTM", Value::Null);
    assert_eq!([m["a"].as_f64(), m["d"].as_f64(), m["e"].as_f64(), m["f"].as_f64()], [Some(2.0), Some(2.0), Some(100.0), Some(100.0)]);
    let l = query(&tree, 200.0, 200.0, 0, "layout", json!(null));
    assert!(l.as_object().unwrap().is_empty(), "no tags asked");
    let mut f = fonts();
    let laid = super::query(&mut f, &json!({ "tree": serde_json::to_value(&tree).unwrap(), "width": 200, "height": 200, "method": "layout", "tags": [4, 77] })).unwrap();
    let r: Vec<f64> = laid["4"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    for (a, b) in r.iter().zip([96.0, 96.0, 28.0, 28.0]) {
        near(*a, b);
    }
    assert!(laid.get("77").is_none(), "an unknown tag has no rect");
}

#[test]
fn path_measure() {
    let line = |d: &str| svg(200.0, 200.0, json!({}), vec![v(3, "RNSVGPath", json!({ "d": d }), vec![])]);
    let l = line("M10 100 h100 v50");
    near(query(&l, 200.0, 200.0, 3, "getTotalLength", Value::Null).as_f64().unwrap(), 150.0);
    let at = |len: f64| query(&l, 200.0, 200.0, 3, "getPointAtLength", json!({ "length": len }));
    let p = at(50.0);
    near(p["x"].as_f64().unwrap(), 60.0);
    near(p["y"].as_f64().unwrap(), 100.0);
    near(p["angle"].as_f64().unwrap(), 0.0);
    let p = at(125.0);
    near(p["x"].as_f64().unwrap(), 110.0);
    near(p["y"].as_f64().unwrap(), 125.0);
    near(p["angle"].as_f64().unwrap(), std::f64::consts::FRAC_PI_2);
    // Past either end: clamped to the ends.
    near(at(-10.0)["x"].as_f64().unwrap(), 10.0);
    near(at(1e9)["y"].as_f64().unwrap(), 150.0);
    // A quarter circle of radius 100 (arc), within flattening error.
    let arc = line("M0 100 A100 100 0 0 1 100 0");
    let len = query(&arc, 200.0, 200.0, 3, "getTotalLength", Value::Null).as_f64().unwrap();
    assert!((len - std::f64::consts::PI * 50.0).abs() < 0.5, "{len}");
    // Empty and malformed data: no length, a point at the origin.
    for d in ["", "M", "Z Z", "M10 10"] {
        near(query(&line(d), 200.0, 200.0, 3, "getTotalLength", Value::Null).as_f64().unwrap(), 0.0);
    }
}

#[test]
fn gradients_in_bounding_box_units_become_user_space() {
    let tree = svg(
        200.0,
        100.0,
        json!({}),
        vec![
            v(3, "RNSVGDefs", json!({}), vec![v(4, "RNSVGLinearGradient", json!({ "name": "g", "x1": 0, "y1": 0, "x2": 1, "y2": 0, "gradient": [0, RED, 1, BLUE], "gradientUnits": 0 }), vec![])]),
            v(5, "RNSVGRect", json!({ "fill": { "type": 1, "brushRef": "g" }, "propList": ["fill"], "x": 20, "y": 10, "width": 100, "height": 50 }), vec![]),
        ],
    );
    let xml = render_xml(&tree, 200.0, 100.0);
    assert!(xml.contains(r#"<linearGradient id="__rnsvg_p5f" gradientUnits="userSpaceOnUse" x1="20" y1="10" x2="120" y2="10""#), "{xml}");
    let pm = drawn(&tree, 200.0, 100.0, 1.0).pixmap.unwrap();
    let (l, r) = (pixel(&pm, 22, 30), pixel(&pm, 118, 30));
    assert!(l[0] > 200 && l[2] < 100, "red at the left: {l:?}");
    assert!(r[2] > 200 && r[0] < 60, "blue at the right: {r:?}");
}

#[test]
fn patterns_draw_their_content_through_pattern_transform_in_unrotated_tiles() {
    let tree = svg(
        200.0,
        200.0,
        json!({}),
        vec![
            v(3, "RNSVGDefs", json!({}), vec![v(4, "RNSVGPattern", json!({ "name": "p", "x": "0%", "y": "0%", "width": 0.25, "height": 0.25, "patternUnits": 0, "patternContentUnits": 0, "matrix": [0.866, 0.5, -0.5, 0.866, 0, 0] }), vec![v(5, "RNSVGRect", json!({ "fill": fill(RED), "propList": ["fill"], "x": 0, "y": 0, "width": 0.125, "height": 0.25 }), vec![])])]),
            v(6, "RNSVGRect", json!({ "fill": { "type": 1, "brushRef": "p" }, "propList": ["fill"], "x": 0, "y": 0, "width": 102, "height": 102 }), vec![]),
        ],
    );
    let xml = render_xml(&tree, 200.0, 200.0);
    // Cells of a quarter of the box (25.5, snapped), not rotated; the rotation is in the content.
    assert!(xml.contains(r#"x="0" y="0" width="25.5" height="25.5" patternTransform="matrix(1 0 0 1 0 0)""#), "{xml}");
    assert!(xml.contains("<g transform=\"matrix(88.332"), "{xml}");
}

#[test]
fn current_color_and_inherited_paint() {
    // `currentColor` (fill type 2) paints with the Svg's `color`; a child without fill inherits the group's.
    let tree = svg(
        100.0,
        50.0,
        json!({ "color": BLUE }),
        vec![
            v(3, "RNSVGRect", json!({ "fill": { "type": 2 }, "propList": ["fill"], "x": 0, "y": 0, "width": 50, "height": 50 }), vec![]),
            v(4, "RNSVGGroup", json!({ "fill": fill(RED), "propList": ["fill"] }), vec![v(5, "RNSVGRect", json!({ "x": 50, "y": 0, "width": 50, "height": 50 }), vec![])]),
        ],
    );
    let pm = drawn(&tree, 100.0, 50.0, 1.0).pixmap.unwrap();
    assert_eq!(pixel(&pm, 25, 25), [0x00, 0x7A, 0xFF, 255]);
    assert_eq!(pixel(&pm, 75, 25), [0xFF, 0x3B, 0x30, 255]);
}

#[test]
fn markers_and_use() {
    let tree = svg(
        200.0,
        100.0,
        json!({}),
        vec![
            v(3, "RNSVGDefs", json!({}), vec![
                v(4, "RNSVGMarker", json!({ "name": "dot", "refX": 5, "refY": 5, "markerUnits": "userSpaceOnUse", "orient": "0", "markerWidth": 10, "markerHeight": 10, "minX": 0, "minY": 0, "vbWidth": 10, "vbHeight": 10, "align": "xMidYMid", "meetOrSlice": 0 }), vec![v(5, "RNSVGCircle", json!({ "fill": fill(RED), "propList": ["fill"], "cx": 5, "cy": 5, "r": 5 }), vec![])]),
                v(6, "RNSVGGroup", json!({ "name": "pair" }), vec![v(7, "RNSVGRect", json!({ "fill": fill(BLUE), "propList": ["fill"], "x": 0, "y": 0, "width": 10, "height": 10 }), vec![])]),
            ]),
            v(8, "RNSVGPath", json!({ "responsible": true, "fill": null, "stroke": fill(BLUE), "strokeWidth": 1, "propList": ["fill", "stroke", "strokeWidth"], "markerStart": "dot", "markerEnd": "dot", "d": "M20 50 L120 50" }), vec![]),
            v(9, "RNSVGUse", json!({ "responsible": true, "href": "pair", "x": 150, "y": 10, "width": 0, "height": 0 }), vec![]),
            v(10, "RNSVGUse", json!({ "href": "missing", "x": 0, "y": 0 }), vec![]),
        ],
    );
    let s = shapes_of(&tree, 200.0, 100.0);
    assert_eq!(s.target(20.0, 46.0), Some(8), "the start marker hits for its path");
    assert_eq!(s.target(155.0, 15.0), Some(9), "a Use answers for what it draws");
    rect_eq(&query(&tree, 200.0, 100.0, 8, "getBBox", json!({ "markers": true })), 15.0, 45.0, 110.0, 10.0);
    let pm = drawn(&tree, 200.0, 100.0, 1.0).pixmap.unwrap();
    assert_eq!(pixel(&pm, 120, 47), [0xFF, 0x3B, 0x30, 255], "end marker drawn");
    assert_eq!(pixel(&pm, 155, 15), [0x00, 0x7A, 0xFF, 255], "the used group drawn");
}

#[test]
fn text_glyphs_hit_their_span() {
    let span = |tag: u64, content: &str, extra: Value| {
        let mut p = json!({ "content": content, "font": {}, "x": [], "y": [], "dx": [], "dy": [], "rotate": [] });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v(tag, "RNSVGTSpan", p, vec![])
    };
    let tree = svg(
        300.0,
        100.0,
        json!({}),
        vec![v(3, "RNSVGText", json!({ "responsible": true, "fill": fill(RED), "propList": ["fill"], "font": { "fontSize": 40 }, "x": [10], "y": [60], "dx": [], "dy": [], "rotate": [] }), vec![
            span(4, "MMM", json!({})),
            span(5, "MMM", json!({ "responsible": true })),
        ])],
    );
    let s = shapes_of(&tree, 300.0, 100.0);
    let b4 = query(&tree, 300.0, 100.0, 4, "getBBox", json!({ "fill": true }));
    let b5 = query(&tree, 300.0, 100.0, 5, "getBBox", json!({ "fill": true }));
    let (x4, x5) = (b4["x"].as_f64().unwrap(), b5["x"].as_f64().unwrap());
    assert!(b4["width"].as_f64().unwrap() > 20.0 && x5 > x4, "{b4} {b5}");
    // Every point on a glyph of a span: the deepest responding element of that span.
    let targets = |b: &Value| {
        let (x, y, w, h) = (b["x"].as_f64().unwrap(), b["y"].as_f64().unwrap(), b["width"].as_f64().unwrap(), b["height"].as_f64().unwrap());
        let mut out = std::collections::HashSet::new();
        for i in 0..40 {
            for j in 0..20 {
                if s.hit(x + w * i as f64 / 40.0, y + h * j as f64 / 20.0).is_some() {
                    out.insert(s.target(x + w * i as f64 / 40.0, y + h * j as f64 / 20.0));
                }
            }
        }
        out
    };
    assert_eq!(targets(&b4), [Some(3)].into(), "a plain span: the text responds");
    assert_eq!(targets(&b5), [Some(5)].into(), "a responding span: itself");
    assert_eq!(s.target(5.0, 95.0), None, "off the glyphs");
}

#[test]
fn unicode_rtl_and_empty_text_draw() {
    for content in ["", "שלום עולם", "مرحبا", "日本語テキスト", "👍🏽 emoji", "a\u{0301}\u{0301}", &"x".repeat(5000)] {
        let tree = svg(200.0, 50.0, json!({}), vec![v(3, "RNSVGText", json!({ "fill": fill(RED), "propList": ["fill"], "font": { "fontSize": 16 }, "x": [0], "y": [30], "dx": [], "dy": [], "rotate": [] }), vec![v(4, "RNSVGTSpan", json!({ "content": content, "font": {}, "x": [], "y": [], "dx": [], "dy": [], "rotate": [] }), vec![])])]);
        assert!(drawn(&tree, 200.0, 50.0, 2.0).pixmap.is_some(), "{content:?}");
    }
}

#[test]
fn sizes_at_the_edges() {
    let one = || vec![v(3, "RNSVGRect", json!({ "fill": fill(RED), "propList": ["fill"], "x": 0, "y": 0, "width": 10, "height": 10 }), vec![])];
    // Zero size: nothing to draw, still queryable.
    let zero = svg(0.0, 0.0, json!({}), one());
    assert!(drawn(&zero, 0.0, 0.0, 3.0).pixmap.is_none());
    // Larger than the pixel cap: not drawn, hit testing still works.
    let huge = svg(100_000.0, 100_000.0, json!({}), one());
    let d = drawn(&huge, 100_000.0, 100_000.0, 3.0);
    assert!(d.pixmap.is_none());
    assert_eq!(d.shapes.hit(5.0, 5.0), Some(3));
    // An empty Svg.
    let empty = svg(50.0, 50.0, json!({}), vec![]);
    assert_eq!(drawn(&empty, 50.0, 50.0, 1.0).shapes.hit(5.0, 5.0), None);
    // A zero-size viewBox draws nothing (as iOS) rather than failing.
    let zero_vb = svg(50.0, 50.0, json!({ "minX": 0, "minY": 0, "vbWidth": 0, "vbHeight": 0, "align": "xMidYMid", "meetOrSlice": 0 }), one());
    assert!(drawn(&zero_vb, 50.0, 50.0, 1.0).pixmap.is_some());
}

#[test]
fn malformed_props_do_not_break_the_document() {
    let weird = vec![
        v(3, "RNSVGRect", json!({ "fill": fill(RED), "propList": ["fill"], "x": "abc", "y": null, "width": -10, "height": "50%" }), vec![]),
        v(4, "RNSVGCircle", json!({ "fill": { "type": 9 }, "propList": ["fill", "stroke"], "cx": 1e308, "cy": f64::MAX, "r": -1 }), vec![]),
        v(5, "RNSVGPath", json!({ "d": "M 0 0 L <>&\"' 10", "strokeDasharray": ["x", -1], "strokeWidth": "wide" }), vec![]),
        v(6, "RNSVGText", json!({ "font": { "fontSize": "huge", "fontFamily": "<script>" }, "x": ["1", null], "y": "nope" }), vec![v(7, "RNSVGTSpan", json!({ "content": "<&>\"'" }), vec![])]),
        v(8, "RNSVGUse", json!({ "href": "\"><bad" }), vec![]),
        v(9, "RNSVGGroup", json!({ "matrix": [1, 2], "opacity": "x", "clipPath": "no such" }), vec![]),
        v(10, "RNSVGLinearGradient", json!({ "name": "g\"", "gradient": [0, "red", 2] }), vec![]),
        v(11, "RNSVGFeGaussianBlur", json!({}), vec![]),
        v(12, "RNSVGMystery", json!({}), vec![]),
    ];
    let tree = svg(100.0, 100.0, json!({}), weird);
    // Both documents parse (an unparsable one would blank the whole Svg).
    let d = drawn(&tree, 100.0, 100.0, 1.0);
    assert!(d.pixmap.is_some());
}

#[test]
fn deep_nesting() {
    // Debug frames are large, and a `ViewNode` tree this deep overflows the test thread's 2 MB stack on its own (its
    // drop recurses): run on 8 MB like the SwiftUI deep-nesting test. The check is that every level is kept.
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let mut node = v(1000, "RNSVGRect", json!({ "responsible": true, "fill": fill(RED), "propList": ["fill"], "x": 0, "y": 0, "width": 10, "height": 10 }), vec![]);
            for i in 0..200 {
                node = v(3 + i, "RNSVGGroup", json!({ "matrix": [1, 0, 0, 1, 0.1, 0] }), vec![node]);
            }
            let tree = svg(100.0, 100.0, json!({}), vec![node]);
            let s = shapes_of(&tree, 100.0, 100.0);
            assert_eq!(s.target(25.0, 5.0), Some(1000), "200 groups of 0.1 move it 20 right");
            assert_eq!(s.target(5.0, 5.0), None);
            assert!(drawn(&tree, 100.0, 100.0, 1.0).pixmap.is_some());
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn many_elements() {
    let kids: Vec<Value> = (0..2000).map(|i| v(10 + i, "RNSVGRect", json!({ "fill": fill(RED), "propList": ["fill"], "x": (i % 100) as f64, "y": (i / 100) as f64, "width": 1, "height": 1 }), vec![])).collect();
    let tree = svg(100.0, 100.0, json!({}), kids);
    let s = shapes_of(&tree, 100.0, 100.0);
    assert_eq!(s.hit(50.5, 10.5), Some(10 + 1050));
}

#[test]
fn to_data_url_draws_into_the_asked_size() {
    let tree = svg(100.0, 50.0, json!({ "minX": 0, "minY": 0, "vbWidth": 100, "vbHeight": 50, "align": "xMidYMid", "meetOrSlice": 0 }), vec![v(3, "RNSVGRect", json!({ "fill": fill(RED), "propList": ["fill"], "x": 0, "y": 0, "width": 100, "height": 50 }), vec![])]);
    let mut f = fonts();
    let b64 = data_url(&mut f, &json!({ "tree": serde_json::to_value(&tree).unwrap(), "width": 40, "height": 20, "scale": 2 })).unwrap();
    use base64::Engine as _;
    let png = base64::engine::general_purpose::STANDARD.decode(b64.as_str().unwrap()).unwrap();
    let pm = Pixmap::decode_png(&png).unwrap();
    assert_eq!((pm.width(), pm.height()), (80, 40));
    assert_eq!(pixel(&pm, 40, 20), [0xFF, 0x3B, 0x30, 255], "the viewBox fitted to the asked size");
    // A size of zero still answers with an image.
    let b64 = data_url(&mut f, &json!({ "tree": serde_json::to_value(&tree).unwrap(), "width": 0, "height": 0 })).unwrap();
    assert!(!b64.as_str().unwrap().is_empty());
    // No tree: an error, not a panic.
    assert!(data_url(&mut f, &json!({})).is_err());
}

#[test]
fn unknown_query_is_an_error() {
    let tree = svg(10.0, 10.0, json!({}), vec![]);
    let mut f = fonts();
    assert!(super::query(&mut f, &json!({ "tree": serde_json::to_value(&tree).unwrap(), "width": 10, "height": 10, "method": "nope" })).is_err());
}

#[test]
fn hit_document_ids_are_unique() {
    let tree = svg(
        100.0,
        100.0,
        json!({}),
        vec![
            v(3, "RNSVGRect", json!({ "fill": fill(RED), "propList": ["fill"], "x": 0, "y": 0, "width": 10, "height": 10 }), vec![]),
            v(4, "RNSVGGroup", json!({}), vec![v(5, "RNSVGCircle", json!({ "cx": 5, "cy": 5, "r": 5 }), vec![])]),
        ],
    );
    let s = shapes_of(&tree, 100.0, 100.0);
    let mut ids = std::collections::HashMap::new();
    hit::ids(s.tree.root(), &mut ids);
    for (id, n) in ids {
        assert!(id.is_empty() || n == 1, "{id} x{n}");
    }
}

