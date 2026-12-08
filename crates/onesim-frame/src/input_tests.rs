//! Scripted input: pointer, drag batches, keys, the keyboard, Pencil and the scene phase, on every framework.

#![allow(unused_must_use)]

use super::*;
use crate::tests::{env, env_change, fonts, gestures_sent, node, rn_list, schedule, swiftui, tick, tree, Cell, GESTURE, SCROLLER, TEXT};
use onesim_protocol::{PointerKind, ScrollPhase, SwiftInputEvent, TouchPhase};
use std::cell::RefCell;

const BUTTON: &str = r#"{"kind":"button","id":"b","action":4,"label":{"kind":"text","id":"bt","text":"Tap"}}"#;

fn field(secure: bool) -> String {
    let secure = if secure { r#","secure":true"# } else { "" };
    format!(r#"{{"kind":"vstack","id":"s","children":[{{"kind":"text_field","id":"f","field":1,"placeholder":"Name"{secure}}},{BUTTON}]}}"#)
}

fn center(fl: &FrameLoop, id: &str) -> (f64, f64) {
    node(fl.view().scene.expect("a scene"), id).bounds.center()
}

fn pointer(kind: PointerKind, (x, y): (f64, f64)) -> Input {
    Input::Pointer { event: PointerEvent::new(kind, x, y) }
}

fn click(fl: &mut FrameLoop, f: &mut Fonts, id: &str) -> Step {
    let at = center(fl, id);
    fl.handle(pointer(PointerKind::Click, at), f).unwrap()
}

fn text(t: &str, source: Source) -> Input {
    Input::Key { event: KeyboardEvent::Text { text: t.into() }, source }
}

fn key(k: &str) -> Input {
    Input::Key { event: KeyboardEvent::Key { key: k.into() }, source: Source::Scripted }
}

fn sample(phase: DragPhase, (x, y): (f64, f64), t_ms: f64) -> DragSample {
    DragSample { phase, x, y, t_ms }
}

fn drag(samples: Vec<DragSample>) -> Input {
    Input::Drag { samples }
}

fn phase(phase: ScenePhase) -> Input {
    Input::ScenePhase { phase }
}

fn actions(step: &Step) -> Vec<u64> {
    step.send.iter().filter_map(|m| if let HostMessage::Action { id, .. } = m { Some(*id) } else { None }).collect()
}

fn typed(step: &Step) -> Vec<String> {
    step.send.iter().filter_map(|m| if let HostMessage::TextInput { text, .. } = m { Some(text.clone()) } else { None }).collect()
}

fn phases(step: &Step) -> Vec<ScenePhase> {
    step.send.iter().filter_map(|m| if let HostMessage::ScenePhase { phase } = m { Some(*phase) } else { None }).collect()
}

fn touches(step: &Step) -> Vec<(TouchPhase, u64)> {
    step.send.iter().filter_map(|m| if let HostMessage::Touch { phase, tag, .. } = m { Some((*phase, *tag)) } else { None }).collect()
}

fn only(step: &Step) -> &OpReport {
    assert_eq!(step.done.len(), 1, "one report: {step:?}");
    &step.done[0]
}

fn loop_with(framework: Framework, root: &str) -> (FrameLoop, Fonts) {
    let env = if framework == Framework::Compose { Environment::for_device(*device(onesim_render::DEFAULT_ANDROID_DEVICE).unwrap()) } else { env() };
    let mut fl = FrameLoop::new(framework, env);
    let mut f = fonts();
    fl.handle(tree(1, root), &mut f).unwrap();
    (fl, f)
}

// ---- Reports and ordering ----

#[test]
fn a_click_reaches_the_guest_and_reports_once() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, BUTTON);
    let step = click(&mut fl, &mut f, "b");
    assert_eq!(actions(&step), [4]);
    assert_eq!(step.awaiting, Some(Awaiting::ActionReply), "the Guest answers an action with a tree");
    let r = only(&step);
    assert!(r.acted && r.changed && r.error.is_none());
    assert_eq!(r.hit.as_deref(), Some("b"));
    let step = fl.handle(tree(2, BUTTON), &mut f).unwrap();
    assert!(step.awaiting.is_none() && step.done.is_empty(), "the report came with the click, not with the answer");
}

#[test]
fn input_during_a_reply_is_held_and_keeps_its_order() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, BUTTON);
    let at = center(&fl, "b");
    // An environment change is waiting for the Guest to re-render.
    let step = fl.handle(env_change(|c| c.appearance = Some(Appearance::Dark)), &mut f).unwrap();
    assert_eq!(step.awaiting, Some(Awaiting::EnvironmentReply));
    let first = fl.handle(pointer(PointerKind::Click, at), &mut f).unwrap();
    let second = fl.handle(pointer(PointerKind::Click, (-50.0, -50.0)), &mut f).unwrap();
    assert!(first.send.is_empty() && first.done.is_empty() && second.done.is_empty(), "accepted, not run yet");
    // The reply releases the first click, which waits for its own reply; the second runs after that one.
    let step = fl.handle(tree(2, BUTTON), &mut f).unwrap();
    assert_eq!((actions(&step), step.done.len()), (vec![4], 1));
    assert!(step.done[0].acted);
    let step = fl.handle(tree(3, BUTTON), &mut f).unwrap();
    assert_eq!(step.done.len(), 1);
    assert!(step.send.is_empty() && !step.done[0].acted && step.done[0].hit.is_none(), "the second click missed, in its turn");
}

#[test]
fn a_silent_guest_is_given_up_on_and_held_input_runs() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, BUTTON);
    let at = center(&fl, "b");
    click(&mut fl, &mut f, "b");
    fl.handle(pointer(PointerKind::Click, at), &mut f).unwrap();
    let step = fl.handle(Input::NoReply, &mut f).unwrap();
    assert_eq!((actions(&step), step.done.len()), (vec![4], 1));
}

#[test]
fn input_before_the_first_tree_is_refused() {
    let mut fl = swiftui();
    let mut f = fonts();
    assert_eq!(fl.handle(pointer(PointerKind::Click, (10.0, 10.0)), &mut f), Err(Refused::NoTree));
    assert_eq!(fl.handle(text("x", Source::Human), &mut f), Err(Refused::NoTree));
    assert_eq!(fl.handle(drag(vec![sample(DragPhase::Begin, (1.0, 1.0), 0.0)]), &mut f), Err(Refused::NoTree));
    // Nothing to do needs no tree: an empty batch, hiding a keyboard nobody shows, the scene phase.
    assert!(only(&fl.handle(drag(vec![]), &mut f).unwrap()).error.is_none());
    assert!(!only(&fl.handle(Input::HideKeyboard, &mut f).unwrap()).changed);
    let step = fl.handle(phase(ScenePhase::Inactive), &mut f).unwrap();
    assert_eq!(phases(&step), [ScenePhase::Inactive]);
}

#[test]
fn input_that_is_not_a_number_is_refused_and_changes_nothing() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, BUTTON);
    for (x, y) in [(f64::NAN, 1.0), (1.0, f64::INFINITY)] {
        assert!(matches!(fl.handle(pointer(PointerKind::Click, (x, y)), &mut f), Err(Refused::Invalid { .. })));
        assert!(matches!(fl.handle(drag(vec![sample(DragPhase::Begin, (x, y), 0.0)]), &mut f), Err(Refused::Invalid { .. })));
    }
    let bad_time = drag(vec![sample(DragPhase::Begin, (1.0, 1.0), f64::NAN)]);
    assert!(matches!(fl.handle(bad_time, &mut f), Err(Refused::Invalid { .. })));
    let bad_pinch = Input::Pointer { event: PointerEvent { scale: Some(f64::NAN), ..PointerEvent::new(PointerKind::Pinch, 1.0, 1.0) } };
    assert!(matches!(fl.handle(bad_pinch, &mut f), Err(Refused::Invalid { .. })));
    assert!(fl.view().awaiting.is_none());
}

#[test]
fn a_pointer_outside_the_viewport_lands_nowhere() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, BUTTON);
    for at in [(-1.0, -1.0), (1e9, 1e9), (f64::MAX, 0.0)] {
        let step = fl.handle(pointer(PointerKind::Click, at), &mut f).unwrap();
        let r = only(&step);
        assert!(r.hit.is_none() && !r.acted && r.error.is_none() && step.send.is_empty(), "{at:?}");
    }
    let (mut rn, mut f) = loop_with(Framework::ReactNative, &rn_list());
    let step = rn.handle(pointer(PointerKind::Click, (-1.0, -1.0)), &mut f).unwrap();
    assert!(only(&step).hit.is_none() && step.send.is_empty());
}

#[test]
fn inputs_and_reports_round_trip_as_json() {
    let inputs = [
        pointer(PointerKind::DoubleClick, (1.0, 2.0)),
        drag(vec![sample(DragPhase::Begin, (1.0, 2.0), 3.0), sample(DragPhase::Cancel, (1.0, 2.0), 4.0)]),
        text("héllo", Source::Human),
        key("enter"),
        Input::Key { event: KeyboardEvent::Press { key: "a".into(), characters: "a".into(), modifiers: 0, phase: onesim_protocol::KeyPhase::Down }, source: Source::Scripted },
        Input::HideKeyboard,
        Input::Pencil { x: 1.0, y: 2.0, phase: PencilPhase::DoubleTap, pose: None },
        phase(ScenePhase::Background),
    ];
    for input in inputs {
        let json = serde_json::to_string(&input).unwrap();
        assert_eq!(serde_json::from_str::<Input>(&json).unwrap(), input, "{json}");
    }
    assert_eq!(serde_json::to_value(key("enter")).unwrap(), serde_json::json!({"input": "key", "event": {"kind": "key", "key": "enter"}}));
    let report = OpReport { hit: Some("b".into()), acted: true, changed: true, error: Some(OpError::Inactive { phase: ScenePhase::Background }) };
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["error"], serde_json::json!({"error": "inactive", "phase": "background"}));
    assert_eq!(serde_json::from_value::<OpReport>(json).unwrap(), report);
    assert_eq!(serde_json::to_value(Refused::NoTree).unwrap()["refused"], "no_tree");
}

// ---- Drift #11: the Guest clock catches up before every input ----

#[test]
fn every_input_waits_for_a_lagging_swiftui_clock_first_scroll_included() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, SCROLLER);
    let at = center(&fl, "scroll");
    fl.handle(tick(40.0), &mut f).unwrap();
    let scroll = Input::Pointer { event: PointerEvent::moved(PointerKind::Scroll, at.0, at.1, 0.0, 100.0) };
    let step = fl.handle(scroll, &mut f).unwrap();
    assert_eq!(step.send, [HostMessage::Tick { time: 40.0 }]);
    assert!(step.done.is_empty(), "the scroll waits for the Guest's schedule");
    let step = fl.handle(schedule(None), &mut f).unwrap();
    assert!(only(&step).changed, "then scrolls");
    assert!(fl.parts().inter.scroll["scroll"].1 > 0.0);
    // In step: no tick the next time.
    let step = fl.handle(pointer(PointerKind::Click, at), &mut f).unwrap();
    assert!(step.send.iter().all(|m| !matches!(m, HostMessage::Tick { .. })) && step.done.len() == 1);
    // React Native keeps the session clock too, and hears every tick: in step before its press.
    let (mut rn, mut f) = loop_with(Framework::ReactNative, &rn_list());
    let step = rn.handle(tick(40.0), &mut f).unwrap();
    assert_eq!(step.send, [HostMessage::Tick { time: 40.0 }]);
    rn.handle(schedule(None), &mut f).unwrap();
    let step = rn.handle(pointer(PointerKind::Click, (5.0, 300.0)), &mut f).unwrap();
    assert!(step.send.iter().all(|m| !matches!(m, HostMessage::Tick { .. })) && step.done.len() == 1);
    // Compose runs its frame clock in real time: no tick.
    let (mut compose, mut f) = loop_with(Framework::Compose, SCROLLER);
    compose.handle(tick(40.0), &mut f).unwrap();
    let at = center(&compose, "scroll");
    let step = compose.handle(pointer(PointerKind::Click, at), &mut f).unwrap();
    assert!(step.send.iter().all(|m| !matches!(m, HostMessage::Tick { .. })));
}

#[test]
fn an_input_released_by_a_reply_or_by_giving_up_leaves_the_scene_laid_out() {
    for give_up in [false, true] {
        let (mut fl, mut f) = loop_with(Framework::SwiftUi, SCROLLER);
        let at = center(&fl, "scroll");
        fl.handle(tick(40.0), &mut f).unwrap();
        let scroll = Input::Pointer { event: PointerEvent::moved(PointerKind::Scroll, at.0, at.1, 0.0, 100.0) };
        assert!(fl.handle(scroll, &mut f).unwrap().done.is_empty(), "held behind the clock sync");
        let step = fl.handle(if give_up { Input::NoReply } else { schedule(None) }, &mut f).unwrap();
        assert!(only(&step).changed && step.scene_changed, "the scroll ran and was laid out");
        assert_eq!(fl.view().dirty, Dirty::Clean);
    }
}

#[test]
fn a_pointer_that_changes_nothing_lays_nothing_out() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, SCROLLER);
    let at = center(&fl, "scroll");
    let layouts = fl.view().layouts;
    for event in [PointerEvent::moved(PointerKind::Scroll, at.0, at.1, 0.0, 0.0), PointerEvent::new(PointerKind::Hover, at.0, at.1)] {
        let step = fl.handle(Input::Pointer { event }, &mut f).unwrap();
        assert!(!only(&step).changed && !step.scene_changed, "{event:?}");
    }
    assert_eq!(fl.view().layouts, layouts);
    let step = fl.handle(Input::Pointer { event: PointerEvent::moved(PointerKind::Scroll, at.0, at.1, 0.0, 40.0) }, &mut f).unwrap();
    assert!(only(&step).changed && step.scene_changed && fl.view().layouts == layouts + 1);
}

// ---- Drift #12: a double click off a gesture view is two clicks, on every Driver ----

#[test]
fn a_double_click_off_a_gesture_view_is_two_clicks_each_after_the_reply_to_the_one_before() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, BUTTON);
    let at = center(&fl, "b");
    let step = fl.handle(pointer(PointerKind::DoubleClick, at), &mut f).unwrap();
    assert_eq!(actions(&step), [4], "the second click waits for the first one's tree");
    assert!(step.done.is_empty(), "one report, at the end");
    let step = fl.handle(tree(2, BUTTON), &mut f).unwrap();
    assert_eq!(actions(&step), [4]);
    let r = only(&step);
    assert!(r.acted && r.hit.as_deref() == Some("b"));
    // On a gesture view the double tap is one gesture (its touches).
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, GESTURE);
    let step = fl.handle(pointer(PointerKind::DoubleClick, center(&fl, "sq")), &mut f).unwrap();
    assert!(gestures_sent(&step).len() > 2, "{:?}", gestures_sent(&step));
    assert_eq!(step.awaiting, Some(Awaiting::Quiet), "a whole gesture waits until the Guest's trees stop");
    assert_eq!(step.done.len(), 1);
}

#[test]
fn react_native_double_taps_anywhere_are_two_taps() {
    let (mut rn, mut f) = loop_with(Framework::ReactNative, RN_FIELDS);
    let at = center(&rn, "3");
    let step = rn.handle(pointer(PointerKind::DoubleClick, at), &mut f).unwrap();
    assert_eq!(touches(&step)[..2], [(TouchPhase::Start, 3), (TouchPhase::End, 3)]);
    assert_eq!(step.awaiting, Some(Awaiting::Quiet), "a press settles");
    let step = rn.handle(Input::NoReply, &mut f).unwrap();
    assert_eq!(touches(&step), [(TouchPhase::Start, 3), (TouchPhase::End, 3)]);
    assert!(only(&step).acted, "one report, as the second tap goes out");
}

// ---- Drift #13: one key allowlist per framework ----

#[test]
fn each_framework_has_one_key_list_and_an_unknown_key_is_unsupported() {
    for framework in [Framework::SwiftUi, Framework::ReactNative, Framework::Compose] {
        let (mut fl, mut f) = loop_with(framework, TEXT);
        for k in ["backspace", "enter", "back", "copy", "select_all"] {
            assert!(key_allowed(framework, k), "{framework:?} {k}");
        }
        let compose_only = ["tab", "shift_tab", "escape", "space"];
        for k in compose_only {
            assert_eq!(key_allowed(framework, k), framework == Framework::Compose, "{framework:?} {k}");
        }
        for k in ["f13", "", "ENTER", "tab "] {
            assert!(matches!(fl.handle(key(k), &mut f), Err(Refused::Unsupported { .. })), "{framework:?} {k:?}");
        }
        let press = Input::Key { event: KeyboardEvent::Press { key: "a".into(), characters: "a".into(), modifiers: 0, phase: onesim_protocol::KeyPhase::Down }, source: Source::Human };
        assert_eq!(fl.handle(press, &mut f).is_ok(), framework == Framework::SwiftUi, "{framework:?}: presses are SwiftUI's");
        let pencil = Input::Pencil { x: 1.0, y: 1.0, phase: PencilPhase::DoubleTap, pose: None };
        assert_eq!(fl.handle(pencil, &mut f).is_ok(), framework == Framework::SwiftUi);
    }
}

#[test]
fn a_key_with_no_focused_field_is_turned_down_and_reported() {
    for framework in [Framework::SwiftUi, Framework::ReactNative, Framework::Compose] {
        let (mut fl, mut f) = loop_with(framework, TEXT);
        let step = fl.handle(text("x", Source::Scripted), &mut f).unwrap();
        assert!(matches!(only(&step).error, Some(OpError::Rejected { .. })), "{framework:?}: {step:?}");
        assert!(step.send.is_empty());
    }
}

// ---- Drift #14: a person's typing gets autocap everywhere, a script's never ----

fn focused_swiftui(secure: bool) -> (FrameLoop, Fonts) {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, &field(secure));
    click(&mut fl, &mut f, "f");
    fl.handle(Input::NoReply, &mut f);
    assert_eq!(fl.view().focus, Some("f"));
    (fl, f)
}

/// A field holding `text` (the Guest's answer to typing).
fn field_with(secure: bool, text: &str) -> String {
    field(secure).replace(r#""placeholder":"Name""#, &format!(r#""placeholder":"Name","text":{}"#, serde_json::to_string(text).unwrap()))
}

#[test]
fn a_persons_letters_are_capitalized_at_sentence_starts_and_after_newlines() {
    let (mut fl, mut f) = focused_swiftui(false);
    let mut so_far = String::new();
    let cases = [("hello", "Hello"), (". world", ". World"), (" and more", " and more"), ("!\nnext", "!\nNext"), ("? 1 éa", "? 1 éa"), (" ébc", " ébc")];
    for (i, (t, expect)) in cases.into_iter().enumerate() {
        let step = fl.handle(text(t, Source::Human), &mut f).unwrap();
        so_far.push_str(expect);
        assert_eq!(typed(&step), [so_far.clone()], "typing {t:?}");
        fl.handle(tree(10 + i as u64, &field_with(false, &so_far)), &mut f).unwrap();
    }
    // Shift follows the text either way; a sentence end raises it, for the next letter typed.
    fl.handle(text(" Done. ", Source::Scripted), &mut f).unwrap();
    assert!(fl.parts().inter.shift);
    assert!(typed(&fl.handle(Input::NoReply, &mut f).unwrap()).is_empty());
}

#[test]
fn a_scripts_text_goes_in_exactly_as_given_on_every_framework() {
    let (mut fl, mut f) = focused_swiftui(false);
    assert!(fl.parts().inter.shift, "an empty field starts a sentence");
    let step = fl.handle(text("hello. world\n", Source::Scripted), &mut f).unwrap();
    assert_eq!(typed(&step), ["hello. world\n"]);
    assert!(fl.parts().inter.shift, "after a newline, shift is up again");
    // React Native and Compose type the same way.
    let (mut rn, mut f) = loop_with(Framework::ReactNative, RN_FIELDS);
    click(&mut rn, &mut f, "4");
    rn.handle(Input::NoReply, &mut f);
    assert_eq!(typed(&rn.handle(text("hello", Source::Scripted), &mut f).unwrap()), ["hello"]);
    rn.handle(Input::NoReply, &mut f);
    let (mut rn, mut f) = loop_with(Framework::ReactNative, RN_FIELDS);
    click(&mut rn, &mut f, "4");
    rn.handle(Input::NoReply, &mut f);
    assert_eq!(typed(&rn.handle(text("hello", Source::Human), &mut f).unwrap()), ["Hello"], "a person on React Native");
    let (mut compose, mut f) = loop_with(Framework::Compose, &field(false));
    click(&mut compose, &mut f, "f");
    compose.handle(Input::NoReply, &mut f);
    assert_eq!(typed(&compose.handle(text("hi", Source::Human), &mut f).unwrap()), ["Hi"], "a person on Compose");
    compose.handle(Input::NoReply, &mut f);
    let (mut compose, mut f) = loop_with(Framework::Compose, &field(false));
    click(&mut compose, &mut f, "f");
    compose.handle(Input::NoReply, &mut f);
    assert_eq!(typed(&compose.handle(text("hi", Source::Scripted), &mut f).unwrap()), ["hi"]);
}

#[test]
fn a_person_typing_into_a_secure_field_gets_no_capitals() {
    let (mut fl, mut f) = focused_swiftui(true);
    assert_eq!(typed(&fl.handle(text("hunter2. pw", Source::Human), &mut f).unwrap()), ["hunter2. pw"]);
    assert!(!fl.parts().inter.shift);
}

#[test]
fn unicode_emoji_and_right_to_left_text_and_secure_fields_take_input_as_typed() {
    for secure in [false, true] {
        let (mut fl, mut f) = focused_swiftui(secure);
        let mut so_far = String::new();
        for (i, t) in ["héllo ", "👩‍👩‍👧‍👦🇸🇪", " שלום עולם", " مرحبا", " 漢字", "\u{200f}"].into_iter().enumerate() {
            so_far.push_str(t);
            let step = fl.handle(text(t, Source::Scripted), &mut f).unwrap();
            assert_eq!(typed(&step), [so_far.clone()], "secure {secure}");
            fl.handle(tree(10 + i as u64, &field_with(secure, &so_far)), &mut f).unwrap();
        }
        // Backspace removes a whole grapheme (the family emoji is one).
        let step = fl.handle(key("backspace"), &mut f).unwrap();
        assert_eq!(typed(&step), [so_far.trim_end_matches('\u{200f}').to_string()]);
    }
}

// ---- Drift #15/#16: a cancelled drag is a cancel on every framework ----

#[test]
fn a_drag_cancelled_mid_gesture_cancels_on_every_framework() {
    // SwiftUI gesture view: the Guest hears the touch cancelled, never ended.
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, GESTURE);
    let (x, y) = center(&fl, "sq");
    fl.handle(drag(vec![sample(DragPhase::Begin, (x, y), 0.0)]), &mut f);
    fl.handle(Input::NoReply, &mut f);
    fl.handle(drag(vec![sample(DragPhase::Move, (x + 20.0, y), 16.0)]), &mut f);
    fl.handle(Input::NoReply, &mut f);
    let step = fl.handle(drag(vec![sample(DragPhase::Cancel, (x + 20.0, y), 32.0)]), &mut f).unwrap();
    assert_eq!(gestures_sent(&step), [TouchPhase::Cancel]);
    assert!(!fl.parts().inter.holding());
    // Compose (and SwiftUI) scroll: settles at rest, no fling.
    let (mut fl, mut f) = loop_with(Framework::Compose, SCROLLER);
    let (x, y) = center(&fl, "scroll");
    fl.handle(drag(vec![sample(DragPhase::Begin, (x, y), 0.0), sample(DragPhase::Move, (x, y - 200.0), 16.0)]), &mut f);
    assert!(fl.parts().inter.scroll["scroll"].1 > 0.0);
    let step = fl.handle(drag(vec![sample(DragPhase::Cancel, (x, y - 200.0), 20.0)]), &mut f).unwrap();
    assert!(step.send.is_empty() && only(&step).error.is_none());
    assert!(!fl.parts().inter.scrolling(), "no momentum after a cancel");
    // React Native: JS hears `cancel`, so no press fires (the web used to send `end`).
    let (mut rn, mut f) = loop_with(Framework::ReactNative, RN_FIELDS);
    let (x, y) = center(&rn, "3");
    let step = rn.handle(drag(vec![sample(DragPhase::Begin, (x, y), 0.0), sample(DragPhase::Move, (x + 3.0, y), 16.0)]), &mut f).unwrap();
    assert_eq!(touches(&step), [(TouchPhase::Start, 3), (TouchPhase::Move, 3)]);
    let step = rn.handle(drag(vec![sample(DragPhase::Cancel, (x + 3.0, y), 32.0)]), &mut f).unwrap();
    assert_eq!(touches(&step), [(TouchPhase::Cancel, 3)]);
    let step = rn.handle(drag(vec![sample(DragPhase::End, (x + 3.0, y), 48.0)]), &mut f).unwrap();
    assert!(touches(&step).is_empty(), "a lift after the cancel ends nothing");
    // A pointer cancel after a pointer down is a cancel too.
    rn.handle(pointer(PointerKind::Down, (x, y)), &mut f);
    let step = rn.handle(pointer(PointerKind::Cancel, (x, y)), &mut f).unwrap();
    assert_eq!(touches(&step), [(TouchPhase::Cancel, 3)]);
}

// ---- Drag batches ----

#[test]
fn an_empty_drag_batch_does_nothing() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, SCROLLER);
    let layouts = fl.view().layouts;
    fl.handle(tick(40.0), &mut f).unwrap();
    let step = fl.handle(drag(vec![]), &mut f).unwrap();
    assert!(step.send.is_empty() && !step.scene_changed && step.awaiting.is_none(), "not even a clock sync");
    assert_eq!(only(&step), &OpReport::default());
    assert_eq!(fl.view().layouts, layouts);
}

fn swipe(at: (f64, f64), n: usize) -> Vec<DragSample> {
    let mut samples = vec![sample(DragPhase::Begin, at, 0.0)];
    samples.extend((1..n).map(|i| sample(DragPhase::Move, (at.0, at.1 - i as f64 * 0.5), i as f64)));
    samples
}

#[test]
fn a_thousand_sample_batch_is_laid_out_once() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, SCROLLER);
    let at = center(&fl, "scroll");
    let layouts = fl.view().layouts;
    let step = fl.handle(drag(swipe(at, 1000)), &mut f).unwrap();
    assert!(step.scene_changed && only(&step).changed);
    assert_eq!(fl.view().layouts, layouts + 1);
    assert!(fl.parts().inter.scroll["scroll"].1 > 400.0, "every sample moved the content");
}

#[test]
fn a_batch_on_a_gesture_view_sends_every_sample_but_waits_once_and_lays_out_the_newest_tree_once() {
    let cell = Cell(RefCell::new((swiftui(), fonts())));
    pump(&cell, Replies::Inline, tree(1, GESTURE), |_| {}).unwrap();
    let at = cell.with_loop(|fl, _| center(fl, "sq"));
    let layouts = cell.with_loop(|fl, _| fl.view().layouts);
    let mut version = 1;
    let mut delivered = Vec::new();
    let done = pump(&cell, Replies::Inline, drag(swipe(at, 200)), |m| {
        delivered.push(m.clone());
        // A linked Swift guest answers every touch with a tree, inside the callback.
        version += 1;
        pump(&cell, Replies::Inline, tree(version, GESTURE), |_| {}).unwrap();
    })
    .unwrap();
    let touches = delivered.iter().filter(|m| matches!(m, HostMessage::Gesture(_))).count();
    assert!(touches >= 199, "every sample reached the guest ({touches})");
    assert!(done.awaiting.is_none() && done.done.len() == 1 && done.scene_changed);
    let (laid, tree_version) = cell.with_loop(|fl, _| (fl.view().layouts - layouts, fl.view().tree.unwrap().version));
    assert_eq!(laid, 1, "one layout for the batch and the trees it brought");
    assert_eq!(tree_version, version, "the newest tree is the one shown");
    // One sample alone waits for its answer as before.
    let step = cell.with_loop(|fl, f| fl.handle(drag(vec![sample(DragPhase::Move, (at.0 + 1.0, at.1), 500.0)]), f).unwrap());
    assert_eq!(step.awaiting, Some(Awaiting::ActionReply));
}

// ---- Drift #16/#17/#18: the scene phase ----

#[test]
fn leaving_the_foreground_cancels_a_held_touch_and_input_waits_until_active() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, GESTURE);
    let at = center(&fl, "sq");
    fl.handle(pointer(PointerKind::Down, at), &mut f);
    fl.handle(Input::NoReply, &mut f);
    assert!(fl.parts().inter.holding());
    let step = fl.handle(phase(ScenePhase::Background), &mut f).unwrap();
    assert_eq!(gestures_sent(&step), [TouchPhase::Cancel], "iOS cancels the app's touches as it resigns");
    assert!(phases(&step).is_empty(), "each step waits for the reply to the one before");
    let step = fl.handle(Input::NoReply, &mut f).unwrap();
    assert_eq!(phases(&step), [ScenePhase::Inactive]);
    let step = fl.handle(tree(2, GESTURE), &mut f).unwrap();
    assert_eq!(phases(&step), [ScenePhase::Background]);
    assert_eq!(step.done.len(), 1, "reported as its last step goes out");
    let step = fl.handle(tree(3, GESTURE), &mut f).unwrap();
    assert!(step.done.is_empty());
    assert_eq!(fl.view().scene_phase, ScenePhase::Background);
    assert!(!fl.parts().inter.holding() && !fl.view().animating);
    // No input while in the background, and a lift ends nothing.
    for input in [pointer(PointerKind::Up, at), drag(vec![sample(DragPhase::End, at, 1.0)]), text("x", Source::Human)] {
        let step = fl.handle(input, &mut f).unwrap();
        assert_eq!(only(&step).error, Some(OpError::Inactive { phase: ScenePhase::Background }));
        assert!(step.send.is_empty());
    }
    let step = fl.handle(phase(ScenePhase::Active), &mut f).unwrap();
    assert_eq!(phases(&step), [ScenePhase::Inactive]);
    fl.handle(Input::NoReply, &mut f);
    fl.handle(Input::NoReply, &mut f);
    assert_eq!(fl.view().scene_phase, ScenePhase::Active);
    let step = fl.handle(pointer(PointerKind::Click, at), &mut f).unwrap();
    assert!(only(&step).error.is_none());
    fl.handle(Input::NoReply, &mut f);
    // The same phase again does nothing.
    let step = fl.handle(phase(ScenePhase::Active), &mut f).unwrap();
    assert!(step.send.is_empty() && only(&step).error.is_none());
}

#[test]
fn compose_hears_the_scene_phase_and_has_its_touches_cancelled() {
    let (mut fl, mut f) = loop_with(Framework::Compose, SCROLLER);
    let (x, y) = center(&fl, "scroll");
    fl.handle(drag(vec![sample(DragPhase::Begin, (x, y), 0.0), sample(DragPhase::Move, (x, y - 100.0), 16.0)]), &mut f);
    let step = fl.handle(phase(ScenePhase::Background), &mut f).unwrap();
    assert_eq!(phases(&step), [ScenePhase::Inactive, ScenePhase::Background], "a Compose Guest does not answer each step");
    assert!(!fl.parts().inter.scrolling(), "the scroll drag settled at rest");
    assert!(step.awaiting.is_none() && step.done.len() == 1);
}

#[test]
fn react_native_hears_the_scene_phase_and_forgets_the_touch_its_guest_cancels() {
    let (mut rn, mut f) = loop_with(Framework::ReactNative, RN_FIELDS);
    let at = center(&rn, "3");
    rn.handle(pointer(PointerKind::Down, at), &mut f);
    let step = rn.handle(phase(ScenePhase::Inactive), &mut f).unwrap();
    assert!(touches(&step).is_empty(), "the Guest cancels its own touches");
    assert_eq!(phases(&step), [ScenePhase::Inactive]);
    assert_eq!(step.awaiting, Some(Awaiting::ActionReply));
    rn.handle(Input::NoReply, &mut f);
    rn.handle(phase(ScenePhase::Active), &mut f);
    rn.handle(Input::NoReply, &mut f);
    let step = rn.handle(pointer(PointerKind::Up, at), &mut f).unwrap();
    assert!(!touches(&step).contains(&(TouchPhase::End, 3)) || touches(&step) == [(TouchPhase::End, 3)]);
    assert!(touches(&step).iter().all(|t| t.0 != TouchPhase::Start), "{:?}", touches(&step));
}

#[test]
fn a_scene_phase_change_in_the_middle_of_a_drag_ends_it_and_later_samples_are_turned_away() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, SCROLLER);
    let (x, y) = center(&fl, "scroll");
    fl.handle(drag(vec![sample(DragPhase::Begin, (x, y), 0.0), sample(DragPhase::Move, (x, y - 80.0), 16.0)]), &mut f);
    let offset = fl.parts().inter.scroll["scroll"].1;
    fl.handle(phase(ScenePhase::Inactive), &mut f);
    fl.handle(Input::NoReply, &mut f);
    let step = fl.handle(drag(vec![sample(DragPhase::Move, (x, y - 300.0), 32.0)]), &mut f).unwrap();
    assert_eq!(only(&step).error, Some(OpError::Inactive { phase: ScenePhase::Inactive }));
    assert_eq!(fl.parts().inter.scroll["scroll"].1, offset, "the content stayed where the finger left it");
    fl.handle(phase(ScenePhase::Active), &mut f);
    fl.handle(Input::NoReply, &mut f);
    // The drag is over: the lift that finally comes changes nothing.
    let step = fl.handle(drag(vec![sample(DragPhase::End, (x, y - 300.0), 48.0)]), &mut f).unwrap();
    assert!(only(&step).error.is_none());
    assert_eq!(fl.parts().inter.scroll["scroll"].1, offset);
}

// ---- The software keyboard ----

#[test]
fn hiding_the_keyboard_with_no_focus_does_nothing_on_every_framework() {
    for framework in [Framework::SwiftUi, Framework::ReactNative, Framework::Compose] {
        let (mut fl, mut f) = loop_with(framework, TEXT);
        let step = fl.handle(Input::HideKeyboard, &mut f).unwrap();
        assert!(step.send.is_empty() && !only(&step).changed, "{framework:?}");
    }
}

#[test]
fn hiding_the_keyboard_blurs_the_focused_field() {
    let (mut fl, mut f) = focused_swiftui(false);
    let step = fl.handle(Input::HideKeyboard, &mut f).unwrap();
    assert!(only(&step).changed);
    assert_eq!(fl.view().focus, None);
    let (mut rn, mut f) = loop_with(Framework::ReactNative, RN_FIELDS);
    click(&mut rn, &mut f, "4");
    rn.handle(Input::NoReply, &mut f);
    assert_eq!(rn.view().focus, Some("4"));
    let step = rn.handle(Input::HideKeyboard, &mut f).unwrap();
    assert_eq!(step.send, [HostMessage::Blur { tag: 4 }, HostMessage::Keyboard { height: 0.0 }]);
    assert_eq!(rn.view().focus, None);
}

// ---- SwiftUI key presses and Pencil ----

const KEYS: &str = r#"{"kind":"vstack","id":"s","modifiers":[{"swiftInput":{"id":"k","keyboard":true}}],"children":[{"kind":"text_field","id":"f","field":1,"placeholder":"Name"}]}"#;

fn press(k: &str, characters: &str) -> Input {
    Input::Key { event: KeyboardEvent::Press { key: k.into(), characters: characters.into(), modifiers: 0, phase: onesim_protocol::KeyPhase::Down }, source: Source::Human }
}

fn answer(sequence: u64, handled: bool) -> Input {
    Input::Guest { message: onesim_protocol::GuestMessage::SwiftInputAnswer { sequence, handled } }
}

#[test]
fn a_key_press_goes_to_the_views_taking_it_and_edits_text_when_none_handles_it() {
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, KEYS);
    click(&mut fl, &mut f, "f");
    fl.handle(Input::NoReply, &mut f);
    let step = fl.handle(press("a", "a"), &mut f).unwrap();
    let sequence = match &step.send[..] {
        [HostMessage::SwiftInput { sequence, event: SwiftInputEvent::Key { targets, text_focus, .. } }] => {
            assert_eq!((targets.as_slice(), text_focus.as_deref()), (&["k".to_string()][..], Some("f")));
            *sequence
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(step.awaiting, Some(Awaiting::InputAnswer));
    // A tree on the way does not answer it; an old answer does not either.
    assert!(fl.handle(tree(5, KEYS), &mut f).unwrap().done.is_empty());
    assert!(fl.handle(answer(sequence - 1, false), &mut f).unwrap().done.is_empty());
    let step = fl.handle(answer(sequence, false), &mut f).unwrap();
    assert_eq!(typed(&step), ["A"], "unhandled: a person's key types (a capital, at the start)");
    assert_eq!(step.done.len(), 1);
    fl.handle(Input::NoReply, &mut f);
    let step = fl.handle(press("b", "b"), &mut f).unwrap();
    let HostMessage::SwiftInput { sequence, .. } = step.send[0] else { panic!() };
    let step = fl.handle(answer(sequence, true), &mut f).unwrap();
    assert!(typed(&step).is_empty() && step.done.len() == 1, "handled: nothing typed");
    // A Guest that never answers: the press is reported unacknowledged.
    fl.handle(press("c", "c"), &mut f);
    let step = fl.handle(Input::NoReply, &mut f).unwrap();
    assert_eq!(only(&step).error, Some(OpError::Unanswered));
}

#[test]
fn a_key_press_with_no_view_taking_keys_edits_the_focused_field_at_once() {
    let (mut fl, mut f) = focused_swiftui(false);
    let step = fl.handle(press("\r", "\r"), &mut f).unwrap();
    assert!(step.send.iter().all(|m| !matches!(m, HostMessage::SwiftInput { .. })));
    assert_eq!(step.done.len(), 1);
    let up = Input::Key { event: KeyboardEvent::Press { key: "x".into(), characters: "x".into(), modifiers: 0, phase: onesim_protocol::KeyPhase::Up }, source: Source::Human };
    let step = fl.handle(up, &mut f).unwrap();
    assert!(step.send.is_empty() && only(&step).error.is_none(), "a key going up types nothing");
}

#[test]
fn a_pencil_event_reaches_the_view_taking_it_and_acts_when_handled() {
    const PENCIL: &str = r#"{"kind":"rectangle","id":"p","modifiers":[{"frame":{"width":200,"height":200}},{"swiftInput":{"id":"pen","pencil_tap":true}}]}"#;
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, PENCIL);
    let (x, y) = center(&fl, "p");
    let step = fl.handle(Input::Pencil { x, y, phase: PencilPhase::DoubleTap, pose: None }, &mut f).unwrap();
    let HostMessage::SwiftInput { sequence, event: SwiftInputEvent::Pencil { ref target, .. } } = step.send[0] else { panic!("{step:?}") };
    assert_eq!(target, "pen");
    assert!(only(&fl.handle(answer(sequence, true), &mut f).unwrap()).acted);
    // Elsewhere, or a squeeze nobody takes: nothing.
    for (x, y, phase) in [(-10.0, -10.0, PencilPhase::DoubleTap), (x, y, PencilPhase::Active)] {
        let step = fl.handle(Input::Pencil { x, y, phase, pose: None }, &mut f).unwrap();
        assert!(step.send.is_empty() && !only(&step).acted);
    }
}

// ---- React Native ----

pub(crate) const RN_FIELDS: &str = r#"{"kind":"rn","id":"1","component":"RootView","props":{},"children":[
    {"kind":"rn","id":"2","component":"RCTView","props":{"flex":1,"paddingTop":100},"children":[
      {"kind":"rn","id":"3","component":"RCTView","props":{"height":60},"children":[]},
      {"kind":"rn","id":"4","component":"RCTSinglelineTextInputView","props":{"height":40,"placeholder":"Name","__simcoreText":""},"children":[]}]}]}"#;

#[test]
fn react_native_requests_are_applied_by_the_loop() {
    let (mut rn, mut f) = loop_with(Framework::ReactNative, RN_FIELDS);
    let focus = |tag| Input::Guest { message: onesim_protocol::GuestMessage::FocusRequest { tag } };
    let step = rn.handle(focus(Some(4)), &mut f).unwrap();
    assert_eq!(step.send, [HostMessage::Focus { tag: 4 }, HostMessage::Keyboard { height: onesim_render::look::keyboard_height(&env().device, env().ios) }]);
    assert!(step.scene_changed, "the keyboard shows");
    assert_eq!(rn.view().focus, Some("4"));
    // The field goes away: focus drops with the tree.
    rn.handle(tree(2, RN_TREE_NO_FIELD), &mut f).unwrap();
    assert_eq!(rn.view().focus, None);
    // Other frameworks leave them to the Driver.
    let (mut fl, mut f) = loop_with(Framework::SwiftUi, TEXT);
    assert_eq!(fl.handle(focus(Some(4)), &mut f).unwrap().unhandled.len(), 1);
}

const RN_TREE_NO_FIELD: &str = r#"{"kind":"rn","id":"1","component":"RootView","props":{},"children":[]}"#;

#[test]
fn a_whole_react_native_drag_on_a_list_waits_for_the_guests_answer_before_the_list_takes_it() {
    let (mut rn, mut f) = loop_with(Framework::ReactNative, &rn_list());
    let list = rn.view().scene.unwrap().nodes.iter().find(|n| n.tag == Some(2)).unwrap().bounds;
    let (x, y) = (list.x + list.w / 2.0, list.y + list.h * 0.8);
    let step = rn.handle(Input::Pointer { event: PointerEvent::moved(PointerKind::Drag, x, y, 0.0, -300.0) }, &mut f).unwrap();
    let ask = step.send.iter().find_map(|m| if let HostMessage::TouchAsk { ask } = m { Some(*ask) } else { None }).expect("asked");
    assert_eq!(step.awaiting, Some(Awaiting::TouchAnswer), "the rest of the drag waits for JS");
    assert!(step.done.is_empty());
    let answer = Input::Guest { message: onesim_protocol::GuestMessage::TouchAnswer { ask, captured: false } };
    let step = rn.handle(answer, &mut f).unwrap();
    assert!(touches(&step).contains(&(TouchPhase::Cancel, 2)) || touches(&step).iter().any(|t| t.0 == TouchPhase::Cancel), "JS lets go: {step:?}");
    assert!(step.send.iter().any(|m| matches!(m, HostMessage::Scroll { phase: ScrollPhase::Begin, .. })));
    let r = only(&step);
    assert!(!r.acted && r.error.is_none());
    assert!(rn.parts().inter.scroll.values().any(|o| o.1 > 200.0), "the list moved");
    // A drag of no length is a touch and a lift.
    let step = rn.handle(Input::Pointer { event: PointerEvent::moved(PointerKind::Drag, x, y, 0.0, 0.0) }, &mut f).unwrap();
    assert!(step.send.iter().all(|m| !matches!(m, HostMessage::TouchAsk { .. })), "{step:?}");
    assert_eq!(step.done.len(), 1);
}
