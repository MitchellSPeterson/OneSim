//! List row and section traits (protocol section T; measured on iOS 27.2, tests/fixtures/ios27/swiftui-list-rows-ios).

use super::*;
use crate::scene::Scene;

fn scene(json: &str) -> Scene {
    let v: ViewNode = serde_json::from_str(json).unwrap();
    let dev = crate::device::device("iphone-18-pro").unwrap();
    let params = SceneParams { viewport: (402.0, 874.0), device: dev, scale: 3.0, appearance: Appearance::Light, dynamic_type: DynamicTypeSize::Large,
        ios: IosVersion::Ios27, scroll: &HashMap::new(), focus: None, sheets: &HashMap::new(), overscroll: false, status_bar: false, chrome: Default::default() };
    layout(&v, &params, &mut Fonts::new())
}

fn by_id<'a>(s: &'a Scene, id: &str) -> &'a Node {
    s.nodes.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no node {id}"))
}

fn has(s: &Scene, id: &str) -> bool {
    s.nodes.iter().any(|n| n.id == id)
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.2, "{a} != {b}");
}

fn list(sections: &str, modifiers: &str) -> String {
    format!(r#"{{"kind":"list","id":"l","modifiers":[{modifiers}],"sections":[{sections}]}}"#)
}

fn text_row(id: &str, row: &str) -> String {
    format!(r#"{{"kind":"text","id":"{id}","text":"{id}","modifiers":[{{"listRow":{row}}}]}}"#)
}

#[test]
fn default_min_row_height_sets_the_least_row_height() {
    let rows = r#"{"rows":[{"kind":"text","id":"a","text":"Row"},{"kind":"text","id":"b","text":"Two\nlines"}]}"#;
    let tall = scene(&list(rows, r#"{"listLayout":{"minRowHeight":80}}"#));
    near(by_id(&tall, "l#s0#r0").bounds.h, 80.0);
    near(by_id(&tall, "l#s0#r1").bounds.h, 80.0);
    // Below the default, rows shrink to their content and its natural 15pt padding (50.33 / 72.33 on iOS).
    let short = scene(&list(rows, r#"{"listLayout":{"minRowHeight":20}}"#));
    near(by_id(&short, "l#s0#r0").bounds.h, by_id(&short, "a").bounds.h + 2.0 * ROW_VPAD_BORDERED);
    assert!(by_id(&short, "l#s0#r0").bounds.h < ROW_MIN_H);
    near(by_id(&short, "l#s0#r1").bounds.h, by_id(&short, "b").bounds.h + 2.0 * ROW_VPAD_BORDERED);
    let default = scene(&list(rows, ""));
    near(by_id(&default, "l#s0#r0").bounds.h, ROW_MIN_H);
}

#[test]
fn row_spacing_makes_each_row_its_own_card() {
    let rows = r#"{"rows":[{"kind":"text","id":"a","text":"A"},{"kind":"text","id":"b","text":"B"}]}"#;
    let s = scene(&list(rows, r#"{"listLayout":{"rowSpacing":8}}"#));
    let (a, b) = (by_id(&s, "l#s0#r0"), by_id(&s, "l#s0#r1"));
    near(b.bounds.y - (a.bounds.y + a.bounds.h), 8.0);
    assert!(a.fill.is_some() && a.radius > 0.0 && by_id(&s, "l#s0").fill.is_none(), "rows are the cards");
    assert!(!has(&s, "l#s0#r0#sep"), "no separator between spaced rows");
}

#[test]
fn row_separators_follow_edges_and_tints() {
    let red = r#"{"r":1,"g":0,"b":0,"a":1}"#;
    let green = r#"{"r":0,"g":1,"b":0,"a":1}"#;
    let rows = [
        text_row("a", r#"{"separator":{"bottom":"hidden"}}"#),
        text_row("b", "{}"),
        text_row("c", &format!(r#"{{"separatorTint":{{"top":{red},"bottom":{red}}}}}"#)),
        text_row("d", &format!(r#"{{"separatorTint":{{"top":{green}}}}}"#)),
        text_row("e", r#"{"separator":{"top":"hidden"}}"#),
        text_row("f", "{}"),
    ]
    .join(",");
    let s = scene(&list(&format!(r#"{{"rows":[{rows}]}}"#), ""));
    assert!(!has(&s, "l#s0#r0#sep"), "a's bottom hidden");
    // b / c: the lower row's top tint colors the line; c / d: the upper row's bottom tint wins.
    assert_eq!(by_id(&s, "l#s0#r1#sep").fill, Some(Color::rgba(1.0, 0.0, 0.0, 1.0)));
    assert_eq!(by_id(&s, "l#s0#r2#sep").fill, Some(Color::rgba(1.0, 0.0, 0.0, 1.0)));
    assert!(!has(&s, "l#s0#r3#sep"), "e's top hidden");
    assert!(has(&s, "l#s0#r4#sep"));
    assert!(!has(&s, "l#s0#r5#sep") && !has(&s, "l#s0#top"), "a card's edges have no lines by default");
}

#[test]
fn section_separators_in_cards_and_plain_lists() {
    let sec = r#"{"separator":{"top":"visible","bottom":"visible"},"rows":[{"kind":"text","id":"a","text":"One"},{"kind":"text","id":"b","text":"Two"}]}"#;
    let s = scene(&list(sec, ""));
    let card = by_id(&s, "l#s0").bounds;
    let top = by_id(&s, "l#s0#top").bounds;
    near(top.x, card.x);
    near(top.w, card.w);
    near(top.y, card.y);
    let bottom = by_id(&s, "l#s0#r1#sep").bounds;
    near(bottom.x + bottom.w, card.x + card.w);
    // Plain: lines under every row (the last too) unless hidden; a first row's visible top draws above it.
    let plain = r#"{"kind":"list","id":"l","style":"plain","sections":[{"header":"H","separator":{"bottom":"hidden"},"rows":[
        {"kind":"text","id":"a","text":"One","modifiers":[{"listRow":{"separator":{"top":"visible"}}}]},{"kind":"text","id":"b","text":"Two"}]}]}"#;
    let p = scene(plain);
    near(by_id(&p, "l#s0#top").bounds.y, by_id(&p, "l#s0#r0").bounds.y);
    assert!(has(&p, "l#s0#r0#sep") && !has(&p, "l#s0#r1#sep"));
    // A last row's own bottom setting wins over its section's.
    let mixed = plain.replace(r#"{"kind":"text","id":"b","text":"Two"}"#, &text_row("b", r#"{"separator":{"bottom":"visible"}}"#));
    assert!(has(&scene(&mixed), "l#s0#r1#sep"));
}

#[test]
fn row_background_replaces_the_cell_and_is_clipped_by_the_card() {
    let rows = [text_row("a", r#"{"background":{"kind":"color","id":"bg","color":{"r":1,"g":0.8,"b":0,"a":1}}}"#), text_row("b", "{}")].join(",");
    let s = scene(&list(&format!(r#"{{"rows":[{rows}]}}"#), ""));
    let row = by_id(&s, "l#s0#r0").bounds;
    let bg = by_id(&s, "bg").bounds;
    near(bg.w, row.w);
    near(bg.h, row.h);
    assert!(by_id(&s, "l#s0#r0#under").fill.is_some(), "the list background shows around a smaller view");
    assert_eq!(by_id(&s, "l#s0").clip_radius, Some(CARD_RADIUS));
    // The separator over it is translucent.
    assert!(by_id(&s, "l#s0#r0#sep").fill.is_some_and(|c| c.a < 1.0));
}

#[test]
fn row_insets_place_and_size_the_content() {
    let rows = [
        text_row("a", r#"{"insets":{"top":0,"leading":60,"bottom":0,"trailing":0}}"#),
        text_row("b", r#"{"insets":{"top":24,"bottom":24}}"#),
        r#"{"kind":"color","id":"c","color":{"r":1,"g":0.5,"b":0,"a":1},"modifiers":[{"listRow":{"insets":{"top":0,"leading":0,"bottom":0,"trailing":0}}}]}"#.to_string(),
        text_row("d", r#"{"insets":{"leading":0}}"#),
    ]
    .join(",");
    let s = scene(&list(&format!(r#"{{"rows":[{rows}]}}"#), ""));
    let card = by_id(&s, "l#s0").bounds;
    near(by_id(&s, "a").bounds.x, card.x + 60.0);
    near(by_id(&s, "l#s0#r0#sep").bounds.x, card.x + 60.0);
    near(by_id(&s, "l#s0#r0").bounds.h, ROW_MIN_H);
    near(by_id(&s, "l#s0#r1").bounds.h, by_id(&s, "b").bounds.h + 48.0);
    near(by_id(&s, "b").bounds.y - by_id(&s, "l#s0#r1").bounds.y, 24.0);
    let c = by_id(&s, "c").bounds;
    near(c.x, card.x);
    near(c.w, card.w);
    near(c.h, ROW_MIN_H);
    near(by_id(&s, "d").bounds.x, card.x);
}

#[test]
fn section_spacing_takes_the_larger_neighbour() {
    let sec = |id: &str, spacing: &str| format!(r#"{{"header":"{id}","spacing":{spacing},"rows":[{{"kind":"text","id":"{id}","text":"{id}"}}]}}"#);
    let secs = [sec("a", r#""compact""#), sec("b", r#""compact""#), sec("c", "40"), sec("d", r#""compact""#), sec("e", r#""default""#)].join(",");
    let s = scene(&list(&secs, ""));
    let gap = |i: usize| {
        let upper = by_id(&s, &format!("l#s{i}")).bounds;
        let lower = by_id(&s, &format!("l#s{}", i + 1)).bounds;
        let header = by_id(&s, &format!("l#s{}#header", i + 1)).bounds.h + HEADER_PAD;
        lower.y - (upper.y + upper.h) - header
    };
    near(gap(0), COMPACT_SECTION_GAP);
    near(gap(1), 40.0);
    near(gap(2), 40.0);
    near(gap(3), SECTION_GAP);
    assert_eq!(section_gap(None, None), SECTION_GAP);
    assert_eq!(section_gap(Some(onesim_protocol::SectionSpacing::Points(0.0)), Some(onesim_protocol::SectionSpacing::Compact)), COMPACT_SECTION_GAP);
}

#[test]
fn increased_header_prominence_draws_bold_primary_title_text() {
    let s = scene(&list(r#"{"header":"Big","prominence":"increased","rows":[{"kind":"text","id":"a","text":"A"}]},{"header":"Small","rows":[{"kind":"text","id":"b","text":"B"}]}"#, ""));
    let (big, small) = (by_id(&s, "l#s0#header"), by_id(&s, "l#s1#header"));
    assert!(big.bounds.h > small.bounds.h, "title 3 is taller than the headline");
    assert_ne!(big.fill.or(big.text.as_ref().map(|t| t.color)), small.fill.or(small.text.as_ref().map(|t| t.color)));
}
