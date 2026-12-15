//! Settle rounds, scripted: what the loop tells the Guest about each Scene, and when it stops.

#![allow(unused_must_use)]

use super::*;
use crate::tests::{env, fonts, tree};

fn swiftui_with(root: &str) -> (FrameLoop, Fonts, Step) {
    let mut fl = FrameLoop::new(Framework::SwiftUi, env());
    let mut f = fonts();
    let step = fl.handle(tree(1, root), &mut f).unwrap();
    (fl, f, step)
}

fn compose_with(root: &str) -> (FrameLoop, Fonts, Step) {
    let android = Environment::for_device(*device(onesim_render::DEFAULT_ANDROID_DEVICE).unwrap());
    let mut fl = FrameLoop::new(Framework::Compose, android);
    let mut f = fonts();
    let step = fl.handle(tree(1, root), &mut f).unwrap();
    (fl, f, step)
}

fn geometry(step: &Step) -> Vec<BTreeMapKeys> {
    step.send
        .iter()
        .filter_map(|m| match m {
            HostMessage::Geometry { frames } => Some(frames.keys().cloned().collect()),
            _ => None,
        })
        .collect()
}
type BTreeMapKeys = Vec<String>;

fn kinds(step: &Step) -> Vec<&'static str> {
    step.send
        .iter()
        .map(|m| match m {
            HostMessage::Geometry { .. } => "geometry",
            HostMessage::Layout { .. } => "layout",
            HostMessage::ScrollPosition { .. } => "scroll_position",
            HostMessage::TextLayout { .. } => "text_layout",
            HostMessage::Action { .. } => "action",
            _ => "other",
        })
        .collect()
}

/// A `GeometryReader` `top` points below the top of a stack (so the Guest's guess, the origin, is wrong).
fn reader_below(top: f64) -> String {
    format!(
        r#"{{"kind":"vstack","id":"v","spacing":0,"children":[{{"kind":"rectangle","id":"pad","modifiers":[{{"frame":{{"height":{top}}}}}]}},
        {{"kind":"geometry","id":"g","proposal":[402,874],"child":{{"kind":"rectangle","id":"r","modifiers":[{{"frame":{{"height":40}}}}]}}}}]}}"#
    )
}

const ROWS: usize = 30;

/// A `.scrollPosition` scroll `s` of `rows` 100-point rows `row0`… with `.id`s (and a reader `g` above it, if asked).
fn scroller(rows: usize, with_reader: bool) -> String {
    let rows: Vec<String> = (0..rows).map(|i| format!(r#"{{"kind":"rectangle","id":"r{i}","modifiers":[{{"frame":{{"height":100}}}},{{"id":"row{i}"}}]}}"#)).collect();
    let reader = if with_reader { r#"{"kind":"geometry","id":"g","proposal":[402,874],"child":{"kind":"rectangle","id":"gr","modifiers":[{"frame":{"height":40}}]}},"# } else { "" };
    format!(
        r#"{{"kind":"vstack","id":"v","spacing":0,"children":[{{"kind":"rectangle","id":"pad","modifiers":[{{"frame":{{"height":30}}}}]}},{reader}
        {{"kind":"scroll","id":"s","modifiers":["scrollPosition"],"child":{{"kind":"vstack","id":"c","spacing":0,"children":[{}]}}}}]}}"#,
        rows.join(",")
    )
}

fn scroll_to_id(scroll: &str, target: &str) -> Input {
    Input::Guest { message: GuestMessage::ScrollToId { scroll: scroll.into(), target: target.into(), anchor: None, animated: false } }
}

fn offset(fl: &FrameLoop, scroll: &str) -> f64 {
    fl.view().scene.unwrap().nodes.iter().find(|n| n.id == scroll).and_then(|n| n.scroll.as_ref()).map_or(f64::NAN, |s| s.offset.1)
}

// ---- SwiftUI ----

#[test]
fn a_geometry_reader_hears_its_frame_once_and_an_identical_tree_ends_the_run() {
    let (mut fl, mut f, step) = swiftui_with(&reader_below(100.0));
    assert_eq!(geometry(&step), [vec!["g".to_string()]]);
    let HostMessage::Geometry { frames } = &step.send[0] else { unreachable!() };
    assert_eq!(frames["g"].y, fl.view().scene.unwrap().nodes.iter().find(|n| n.id == "g").unwrap().bounds.y);
    assert_eq!((step.awaiting, fl.view().settle_rounds), (Some(Awaiting::SettleRound), 1), "the run waits for the Guest's tree");
    // The Guest answers with the same tree: nothing is left to tell.
    let step = fl.handle(tree(2, &reader_below(100.0)), &mut f).unwrap();
    assert!(step.send.is_empty() && step.awaiting.is_none());
    assert_eq!(fl.view().settle_rounds, 0, "the run is over");
    // Moved: the new frame goes out.
    let step = fl.handle(tree(3, &reader_below(150.0)), &mut f).unwrap();
    assert_eq!(geometry(&step).len(), 1);
}

#[test]
fn a_silent_guest_keeps_what_was_sent_and_the_run_moves_on() {
    let (mut fl, mut f, step) = swiftui_with(&scroller(ROWS, true));
    assert_eq!(kinds(&step), ["geometry"]);
    // No tree: the frame stays sent, and the next correction goes out.
    let step = fl.handle(Input::NoReply, &mut f).unwrap();
    assert_eq!(kinds(&step), ["scroll_position"]);
    assert!(matches!(&step.send[0], HostMessage::ScrollPosition { scroll, target: Some(t) } if scroll == "s" && t == "row0"), "the row at the top edge");
    let step = fl.handle(Input::NoReply, &mut f).unwrap();
    assert!(step.send.is_empty() && step.awaiting.is_none(), "nothing is sent twice");
    let step = fl.handle(tree(2, &scroller(ROWS, true)), &mut f).unwrap();
    assert!(step.send.is_empty(), "a later identical tree has nothing new to hear");
}

#[test]
fn a_swiftui_run_stops_after_four_rounds_and_the_next_change_starts_another() {
    // A Guest that answers every correction with a tree that moves its reader again.
    let (mut fl, mut f, step) = swiftui_with(&reader_below(10.0));
    let mut sent = geometry(&step).len();
    for version in 2..=5 {
        let step = fl.handle(tree(version, &reader_below(10.0 * version as f64)), &mut f).unwrap();
        sent += geometry(&step).len();
        assert!(fl.view().settle_rounds <= SWIFTUI_ROUNDS);
    }
    assert_eq!(sent, SWIFTUI_ROUNDS as usize, "one correction per round, and the reply to the last ends the run");
    assert_eq!((fl.view().awaiting, fl.view().settle_rounds), (None, 0));
    let step = fl.handle(tree(6, &reader_below(7.0)), &mut f).unwrap();
    assert_eq!(geometry(&step).len(), 1, "a new tree starts a new run");
}

#[test]
fn shape_frames_go_out_while_pending_once_per_value() {
    let canvas = |proposal: &str| format!(r#"{{"kind":"canvas","id":"c","children":[],{proposal}"modifiers":[{{"frame":{{"width":100,"height":50}}}}]}}"#);
    let (mut fl, mut f, step) = swiftui_with(&canvas(""));
    let [HostMessage::Layout { frames }] = &step.send[..] else { panic!("{:?}", step.send) };
    assert_eq!(frames["c"][2..], [100.0, 50.0]);
    let step = fl.handle(Input::NoReply, &mut f).unwrap();
    assert!(step.send.is_empty(), "the Guest has it: not again");
    // Evaluated for that size, then pending again (a Guest that forgot it): sent again.
    let step = fl.handle(tree(2, &canvas(r#""proposal":[100,50],"#)), &mut f).unwrap();
    assert!(step.send.is_empty());
    let step = fl.handle(tree(3, &canvas("")), &mut f).unwrap();
    assert_eq!(kinds(&step), ["layout"]);
}

#[test]
fn scroll_to_id_waits_for_the_tree_that_shows_its_target_and_moves_without_asking() {
    let (mut fl, mut f, _) = swiftui_with(&scroller(5, false));
    fl.handle(Input::NoReply, &mut f); // the `scroll_position` writeback
    // The Guest asks before it sends the tree with the row.
    let step = fl.handle(scroll_to_id("s", "row20"), &mut f).unwrap();
    assert!(step.send.is_empty() && offset(&fl, "s") == 0.0, "no row20 yet: kept");
    let step = fl.handle(tree(2, &scroller(ROWS, false)), &mut f).unwrap();
    assert_eq!(offset(&fl, "s"), 2000.0, "row20 at the top");
    assert!(step.scene_changed);
    assert!(matches!(&step.send[..], [HostMessage::ScrollPosition { target: Some(t), .. }] if t == "row20"), "then the writeback");
}

#[test]
fn scroll_to_id_for_a_missing_scroll_view_or_anchor_does_nothing() {
    let (mut fl, mut f, _) = swiftui_with(&scroller(ROWS, false));
    fl.handle(Input::NoReply, &mut f);
    for (scroll, target) in [("nope", "row3"), ("s", "nope")] {
        let step = fl.handle(scroll_to_id(scroll, target), &mut f).unwrap();
        assert!(step.send.is_empty());
    }
    let step = fl.handle(tree(2, &scroller(ROWS, false)), &mut f).unwrap();
    assert!(step.send.is_empty() && offset(&fl, "s") == 0.0, "dropped once the next tree has no target either");
    let step = fl.handle(tree(3, &scroller(ROWS + 10, false)), &mut f).unwrap();
    assert!(step.send.is_empty() && offset(&fl, "s") == 0.0, "and gone for good");
}

#[test]
fn scroll_to_id_reaches_into_deeply_nested_scroll_views() {
    // 12 scroll views, each in the one before, the last holding the rows.
    let mut root = format!(r#"{{"kind":"vstack","id":"rows","spacing":0,"children":[{}]}}"#, (0..ROWS).map(|i| format!(r#"{{"kind":"rectangle","id":"r{i}","modifiers":[{{"frame":{{"height":100}}}},{{"id":"row{i}"}}]}}"#)).collect::<Vec<_>>().join(","));
    for depth in (0..12).rev() {
        root = format!(r#"{{"kind":"scroll","id":"s{depth}","child":{root}}}"#);
    }
    // Debug layout frames are large: 12 nested scrolls overflow the 2 MB test thread on macOS, so this runs on a
    // main-thread-sized stack, where the Drivers lay out (as onesim-render's `deep_nesting_is_fast` does).
    let run = move || {
        let (mut fl, mut f, _) = swiftui_with(&root);
        let y = |fl: &FrameLoop, id: &str| fl.view().scene.unwrap().nodes.iter().find(|n| n.id == id).unwrap().bounds.y;
        let content = y(&fl, "r9") - y(&fl, "s0");
        fl.handle(scroll_to_id("s0", "row9"), &mut f).unwrap();
        let step = fl.handle(tree(2, &root), &mut f).unwrap();
        assert_eq!(offset(&fl, "s0"), content, "row9 at the top of the outermost scroll view");
        assert_eq!(y(&fl, "r9"), y(&fl, "s0"));
        assert!(step.send.is_empty());
    };
    std::thread::Builder::new().stack_size(8 * 1024 * 1024).spawn(run).unwrap().join().unwrap();
}

#[test]
fn five_hundred_geometry_readers_are_told_in_one_message_once() {
    let readers: Vec<String> = (0..500).map(|i| format!(r#"{{"kind":"geometry","id":"g{i}","proposal":[402,874],"child":{{"kind":"rectangle","id":"r{i}","modifiers":[{{"frame":{{"height":4}}}}]}}}}"#)).collect();
    let root = format!(r#"{{"kind":"vstack","id":"v","spacing":0,"children":[{}]}}"#, readers.join(","));
    let (mut fl, mut f, step) = swiftui_with(&root);
    let [HostMessage::Geometry { frames }] = &step.send[..] else { panic!() };
    assert_eq!(frames.len(), 500, "every reader is below the safe area, not where the Guest guessed");
    let step = fl.handle(tree(2, &root), &mut f).unwrap();
    assert!(step.send.is_empty());
}

#[test]
fn input_between_rounds_waits_its_turn() {
    let root = format!(
        r#"{{"kind":"vstack","id":"v","spacing":0,"children":[{},{{"kind":"button","id":"b","action":4,"label":{{"kind":"text","id":"bt","text":"Tap"}}}}]}}"#,
        reader_below(100.0)
    );
    let (mut fl, mut f, step) = swiftui_with(&root);
    assert_eq!(kinds(&step), ["geometry"]);
    let b = fl.view().scene.unwrap().nodes.iter().find(|n| n.id == "b").unwrap().bounds.center();
    let step = fl.handle(Input::Pointer { event: onesim_protocol::PointerEvent::new(onesim_protocol::PointerKind::Click, b.0, b.1) }, &mut f).unwrap();
    assert!(step.send.is_empty() && step.done.is_empty(), "held behind the round's reply");
    let step = fl.handle(tree(2, &root), &mut f).unwrap();
    assert_eq!(kinds(&step), ["action"], "the click runs once the round is answered");
    assert!(step.done.len() == 1 && step.done[0].acted);
}

#[test]
fn a_restarted_guest_is_told_everything_again() {
    let (mut fl, mut f, _) = swiftui_with(&scroller(ROWS, true));
    // Mid-run: the reader's frame is out, the writeback not yet.
    fl.handle(Input::GuestRestarted, &mut f).unwrap();
    let step = fl.handle(Input::NoReply, &mut f).unwrap();
    assert_eq!(kinds(&step), ["geometry"], "the new Guest never heard the frame");
    fl.handle(Input::NoReply, &mut f);
    fl.handle(Input::NoReply, &mut f);
    assert!(fl.view().awaiting.is_none());
    let step = fl.handle(Input::Guest { message: GuestMessage::Hello { protocol: 1 } }, &mut f).unwrap();
    assert_eq!(kinds(&step), ["geometry"], "a `hello` starts over too");
}

#[test]
fn settle_rounds_wait_for_an_environment_reply_and_for_a_drag_batch() {
    let (mut fl, mut f, _) = swiftui_with(TEXT_ONLY);
    // An environment change waits for the Guest's re-render before anything is measured.
    let step = fl.handle(crate::tests::env_change(|c| c.appearance = Some(onesim_protocol::Appearance::Dark)), &mut f).unwrap();
    assert_eq!(step.awaiting, Some(Awaiting::EnvironmentReply));
    let step = fl.handle(tree(2, &reader_below(80.0)), &mut f).unwrap();
    assert_eq!(kinds(&step), ["geometry"], "then the new tree settles");
    fl.handle(tree(3, &reader_below(80.0)), &mut f);
    // While a drag batch is delivered, trees are kept, and the newest settles once the batch is laid out.
    fl.coalesce_trees(true, &mut f, &mut Step::default());
    let step = fl.handle(tree(4, &reader_below(120.0)), &mut f).unwrap();
    assert!(step.send.is_empty());
    let mut last = Step::default();
    fl.coalesce_trees(false, &mut f, &mut last);
    assert_eq!(kinds(&last), ["geometry"]);
}

const TEXT_ONLY: &str = r#"{"kind":"text","id":"t","text":"Hi"}"#;

// ---- Compose ----

fn texts(n: usize, label: &str, auto_size: bool) -> String {
    let texts: Vec<String> = (1..=n)
        .map(|i| format!(r#"{{"kind":"compose","id":"t{i}","component":"Text","props":{{"text":"{label} {i}","textLayout":{i},"customAutoSize":{auto_size}}}}}"#))
        .collect();
    format!(r#"{{"kind":"compose","id":"col","component":"Column","props":{{}},"children":[{}]}}"#, texts.join(","))
}

fn text_layouts(step: &Step) -> usize {
    step.send.iter().filter(|m| matches!(m, HostMessage::TextLayout { .. })).count()
}

#[test]
fn compose_hears_its_text_layouts_once_and_fields_that_went_away_end_the_run() {
    let (mut fl, mut f, step) = compose_with(&texts(2, "Hi", false));
    let [HostMessage::TextLayout { version: 1, layouts }] = &step.send[..] else { panic!("{:?}", step.send) };
    assert_eq!(layouts.len(), 2);
    let step = fl.handle(tree(2, &texts(2, "Hi", false)), &mut f).unwrap();
    assert!(step.send.is_empty() && fl.view().settle_rounds == 0, "same layouts: done");
    // Only a field removed: the new set is kept, nothing is sent.
    let step = fl.handle(tree(3, &texts(1, "Hi", false)), &mut f).unwrap();
    assert!(step.send.is_empty() && step.awaiting.is_none() && fl.view().settle_rounds == 0);
    let step = fl.handle(tree(4, &texts(2, "Hi", false)), &mut f).unwrap();
    assert_eq!(text_layouts(&step), 1, "the field back: told again");
}

/// A Guest that answers every `text_layout` with a tree whose texts lay out differently.
fn negotiate(auto_size: bool) -> usize {
    let (mut fl, mut f, step) = compose_with(&texts(1, "v0", auto_size));
    let mut sent = text_layouts(&step);
    for version in 2..200 {
        if fl.view().awaiting.is_none() {
            break;
        }
        let label = "w".repeat(version as usize % 40 + 1);
        sent += text_layouts(&fl.handle(tree(version, &texts(1, &label, auto_size)), &mut f).unwrap());
    }
    assert_eq!(fl.view().settle_rounds, 0);
    sent
}

#[test]
fn compose_negotiates_four_rounds_then_only_while_an_auto_sized_text_is_pending() {
    assert_eq!(negotiate(false), 4, "the first four rounds always run");
    assert_eq!(negotiate(true), COMPOSE_ROUNDS as usize, "an auto-sized text negotiates up to the cap, and no further");
}

// ---- Helpers ----

#[test]
fn input_settle_runs_what_a_driver_refresh_left_due() {
    let (mut fl, mut f, _) = swiftui_with(&scroller(ROWS, false));
    fl.handle(Input::NoReply, &mut f); // row0 written back
    // A Driver that moved interaction state and refreshed the Scene itself: the writeback waits for `Settle`.
    fl.parts().inter.scroll.insert("s".into(), (0.0, 500.0));
    fl.invalidate(Dirty::Layout);
    assert!(fl.refresh(&mut f));
    let step = fl.handle(Input::Settle, &mut f).unwrap();
    assert!(matches!(&step.send[..], [HostMessage::ScrollPosition { target: Some(t), .. }] if t == "row5"), "{:?}", step.send);
    let step = fl.handle(Input::Settle, &mut f).unwrap();
    assert!(step.send.is_empty(), "nothing moved since");
}

/// An RN root holding a react-native-skia canvas `w` points wide, which the Guest last drew for `drawn` (none: never).
fn skia_tree(w: f64, drawn: Option<[f64; 2]>) -> String {
    let skia = drawn.map_or(String::new(), |[dw, dh]| format!(r#","__simcoreSkia":{{"width":{dw},"height":{dh}}}"#));
    format!(
        r#"{{"kind":"rn","id":"1","component":"RootView","props":{{}},"children":[{{"kind":"rn","id":"2","component":"SkiaPictureView","props":{{"width":{w},"height":100{skia}}},"children":[]}}]}}"#
    )
}

fn rn_with(root: &str) -> (FrameLoop, Fonts, Step) {
    let mut fl = FrameLoop::new(Framework::ReactNative, env());
    let mut f = fonts();
    let step = fl.handle(tree(1, root), &mut f).unwrap();
    (fl, f, step)
}

#[test]
fn a_skia_canvas_waits_for_the_drawing_of_its_size() {
    // First tree: the canvas has not been drawn (the Guest says 0 x 0). Its frame goes out and the loop waits for the redrawn tree.
    let (mut fl, mut f, step) = rn_with(&skia_tree(200.0, Some([0.0, 0.0])));
    assert_eq!(kinds(&step), ["layout"]);
    assert_eq!(step.awaiting, Some(Awaiting::SettleRound));
    // Drawn for that size: nothing more to tell, the run ends.
    let step = fl.handle(tree(2, &skia_tree(200.0, Some([200.0, 100.0]))), &mut f).unwrap();
    assert!(step.send.is_empty() && step.awaiting.is_none());
    assert_eq!(fl.view().settle_rounds, 0);
    // The app resizes the canvas: the new frame goes out and the loop waits again.
    let step = fl.handle(tree(3, &skia_tree(300.0, Some([200.0, 100.0]))), &mut f).unwrap();
    assert_eq!((kinds(&step), step.awaiting), (vec!["layout"], Some(Awaiting::SettleRound)));
    let step = fl.handle(tree(4, &skia_tree(300.0, Some([300.0, 100.0]))), &mut f).unwrap();
    assert!(step.send.is_empty() && step.awaiting.is_none());
}

#[test]
fn rn_layout_without_a_pending_canvas_does_not_wait() {
    // A drawn canvas whose frame the Guest has not heard (a restart, say): the frame goes out without waiting.
    let (_, _, step) = rn_with(&skia_tree(200.0, Some([200.0, 100.0])));
    assert_eq!((kinds(&step), step.awaiting), (vec!["layout"], None));
    // A canvas without the prop (the Guest has no Skia) has nothing to wait for.
    let (_, _, step) = rn_with(&skia_tree(200.0, None));
    assert_eq!((kinds(&step), step.awaiting), (vec!["layout"], None));
    // Plain views never wait.
    let (_, _, step) = rn_with(r#"{"kind":"rn","id":"1","component":"RootView","props":{},"children":[{"kind":"rn","id":"2","component":"RCTView","props":{"height":10},"children":[]}]}"#);
    assert_eq!((kinds(&step), step.awaiting), (vec!["layout"], None));
}

#[test]
fn a_silent_or_stubborn_guest_ends_the_rn_run() {
    // No reply: the loop gives up on the round and the run ends (the frame stays sent).
    let (mut fl, mut f, _) = rn_with(&skia_tree(200.0, Some([0.0, 0.0])));
    let step = fl.handle(Input::NoReply, &mut f).unwrap();
    assert!(step.send.is_empty() && step.awaiting.is_none());
    // A canvas that resizes itself every time it is drawn stops after RN_ROUNDS rounds.
    let (mut fl, mut f, _) = rn_with(&skia_tree(100.0, Some([0.0, 0.0])));
    let mut rounds = 1;
    for v in 2..40u64 {
        let w = 100.0 + v as f64;
        let step = fl.handle(tree(v, &skia_tree(w, Some([w - 1.0, 100.0]))), &mut f).unwrap();
        if step.awaiting.is_none() {
            break;
        }
        rounds += 1;
    }
    assert_eq!(rounds, RN_ROUNDS);
}
