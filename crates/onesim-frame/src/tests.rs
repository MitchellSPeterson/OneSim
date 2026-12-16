//! Scripted exchanges: feed inputs, check what the loop sends and shows.

// Most steps here are read through `view()`; the Drivers are the ones that must use them.
#![allow(unused_must_use)]

use super::*;
use onesim_render::{DragPhase, Glyph, DEFAULT_ANDROID_DEVICE, DEFAULT_DEVICE};
use std::cell::RefCell;

pub(crate) fn fonts() -> Fonts {
    Fonts::with_fallback(true)
}

pub(crate) fn env() -> Environment {
    Environment::for_device(*device(DEFAULT_DEVICE).unwrap())
}

pub(crate) fn swiftui() -> FrameLoop {
    FrameLoop::new(Framework::SwiftUi, env())
}

pub(crate) fn tree(version: u64, root: &str) -> Input {
    let message = serde_json::from_str(&format!(r#"{{"type":"tree","version":{version},"root":{root}}}"#)).expect("tree JSON");
    Input::Guest { message }
}

pub(crate) const TEXT: &str = r#"{"kind":"text","id":"t","text":"Hello"}"#;

pub(crate) fn env_change(f: impl FnOnce(&mut EnvChange)) -> Input {
    let mut change = EnvChange::default();
    f(&mut change);
    Input::Env { change }
}

pub(crate) fn node<'a>(scene: &'a Scene, id: &str) -> &'a onesim_render::Node {
    scene.nodes.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no node {id}"))
}

#[test]
fn nothing_shows_before_the_first_tree() {
    let mut fl = swiftui();
    let mut f = fonts();
    assert!(fl.view().scene.is_none() && fl.view().tree.is_none());
    assert!(!fl.refresh(&mut f), "nothing to lay out");
    // The environment still changes, and the Guest still hears about it.
    let step = fl.handle(env_change(|c| c.appearance = Some(Appearance::Dark)), &mut f).unwrap();
    assert!(!step.scene_changed);
    assert!(matches!(step.send[..], [HostMessage::Environment { appearance: Appearance::Dark, .. }]));
}

#[test]
fn a_tree_is_laid_out_at_once() {
    let mut fl = swiftui();
    let step = fl.handle(tree(1, TEXT), &mut fonts()).unwrap();
    assert!(step.scene_changed && step.send.is_empty() && step.awaiting.is_none());
    let v = fl.view();
    assert_eq!((v.tree.unwrap().version, v.generation, v.dirty), (1, 1, Dirty::Clean));
    assert_eq!(node(v.scene.unwrap(), "t").kind, "text");
}

#[test]
fn a_tree_that_does_not_move_forward_is_refused_and_changes_nothing() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(5, TEXT), &mut f).unwrap();
    let before = fl.view().scene.cloned();
    for version in [5, 4, 0] {
        assert_eq!(fl.handle(tree(version, r#"{"kind":"text","id":"x","text":"Other"}"#), &mut f), Err(Refused::StaleTree { got: version, have: 5 }));
    }
    assert_eq!(fl.view().generation, 1);
    assert!(Arc::ptr_eq(fl.view().scene.unwrap(), before.as_ref().unwrap()), "the presented Scene is untouched");
    // Version numbers can be huge.
    fl.handle(tree(u64::MAX, TEXT), &mut f).unwrap();
    assert_eq!(fl.handle(tree(u64::MAX, TEXT), &mut f), Err(Refused::StaleTree { got: u64::MAX, have: u64::MAX }));
}

/// A box beside a clock label; `clock` changes like a TimelineView tick, leaving the box where it is.
fn animated_box(width: u32, animation_token: Option<u64>, clock: &str) -> String {
    let animation = animation_token
        .map(|token| format!(r#","modifiers":[{{"animation":{{"curve":"linear","duration":0.4,"token":{token}}}}}]"#))
        .unwrap_or_default();
    format!(
        r#"{{"kind":"vstack","id":"s"{animation},"children":[
            {{"kind":"rectangle","id":"b","modifiers":[{{"frame":{{"width":{width},"height":20}}}}]}},{{"kind":"text","id":"x","text":"{clock}"}}]}}"#
    )
}

#[test]
fn every_tree_reaches_the_animator_even_when_two_arrive_between_frames() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(1, &animated_box(50, None, "0")), &mut f).unwrap();
    // The animated change, then an unrelated commit before anyone looks.
    fl.handle(tree(2, &animated_box(150, Some(2), "0")), &mut f).unwrap();
    fl.handle(tree(3, &animated_box(150, None, "1")), &mut f).unwrap();
    assert!(fl.view().animating, "the animation from tree 2 is still running");
    let target_w = node(fl.view().target.unwrap(), "b").bounds.w;
    fl.parts().anim.tick(0.2);
    fl.invalidate(Dirty::Present);
    assert!(fl.refresh(&mut f));
    let mid = node(fl.view().scene.unwrap(), "b").bounds.w;
    assert!(mid < target_w - 1.0, "halfway, the box is narrower than its target: {mid} vs {target_w}");
    fl.parts().anim.tick(0.3);
    fl.invalidate(Dirty::Present);
    fl.refresh(&mut f);
    assert_eq!(node(fl.view().scene.unwrap(), "b").bounds.w, target_w, "settled on the target");
    assert!(!fl.view().animating);
}

#[test]
fn a_new_tree_retargets_a_running_animation() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(1, &animated_box(50, None, "0")), &mut f).unwrap();
    fl.handle(tree(2, &animated_box(150, Some(2), "0")), &mut f).unwrap();
    fl.parts().anim.tick(0.2);
    fl.handle(tree(3, &animated_box(250, Some(3), "0")), &mut f).unwrap();
    assert!(fl.view().animating);
    assert!(node(fl.view().target.unwrap(), "b").bounds.w > node(fl.view().scene.unwrap(), "b").bounds.w);
}

const REFRESHING: &str = r#"{"kind":"list","id":"list","style":"plain","sections":[{"rows":[{"kind":"text","id":"row","text":"Row"}]}],
    "modifiers":[{"scrollRefresh":{"action":7,"refreshing":true}}]}"#;

fn spinner_step(scene: &Scene) -> u8 {
    match node(scene, "list#refresh").glyph {
        Some((Glyph::SpinnerLarge { step, .. }, _)) => step,
        ref g => panic!("not a spinner: {g:?}"),
    }
}

#[test]
fn a_swiftui_refresh_spinner_turns_with_the_clock() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(1, REFRESHING), &mut f).unwrap();
    assert!(live_applies(Framework::SwiftUi, fl.view().target.unwrap()));
    assert!(fl.view().animating, "a spinning refresh control needs ticks");
    let first = spinner_step(fl.view().scene.unwrap());
    let step = fl.handle(tick(onesim_render::live::SPINNER_STEP_MS), &mut f).unwrap();
    assert!(step.scene_changed, "the clock moved the spinner without a layout");
    assert_ne!(spinner_step(fl.view().scene.unwrap()), first);
    assert!(!fl.refresh(&mut f), "same clock: nothing to redraw");
    // Refreshing ends: the live pass stops.
    fl.handle(tree(2, &REFRESHING.replace("\"refreshing\":true", "\"refreshing\":false")), &mut f).unwrap();
    assert!(!fl.view().animating);
}

pub(crate) const RN_TREE: &str = r#"{"kind":"rn","id":"1","component":"RootView","props":{},"children":[
    {"kind":"rn","id":"2","component":"RCTView","props":{"flex":1,"paddingTop":100},"children":[
      {"kind":"rn","id":"3","component":"RCTView","props":{"height":60,"backgroundColor":4278222079},"children":[]}]}]}"#;

/// The frames of the React Native `layout` message a step sent, if any.
fn rn_frames(step: &Step) -> Option<serde_json::Value> {
    step.send.iter().find(|m| matches!(m, HostMessage::Layout { .. })).map(|m| serde_json::to_value(m).unwrap()["frames"].clone())
}

#[test]
fn react_native_layout_frames_come_from_the_laid_out_scene_and_restart_with_the_guest() {
    let mut fl = FrameLoop::new(Framework::ReactNative, env());
    let mut f = fonts();
    let step = fl.handle(tree(7, RN_TREE), &mut f).unwrap();
    assert_eq!(rn_frames(&step).unwrap()["3"][3].as_f64(), Some(60.0), "sent as the tree is laid out");
    assert_eq!(step.awaiting, None, "no reply is waited for");
    let step = fl.handle(tree(8, RN_TREE), &mut f).unwrap();
    assert!(rn_frames(&step).is_none(), "nothing changed since");
    // Mid-animation, the guest still hears the final frame.
    let step = fl.handle(tree(9, &RN_TREE.replace("\"height\":60", "\"height\":90")), &mut f).unwrap();
    assert_eq!(rn_frames(&step).unwrap()["3"][3].as_f64(), Some(90.0));
    // A restarted guest knows no frames: all of them again.
    let step = fl.handle(Input::Guest { message: GuestMessage::Hello { protocol: 1 } }, &mut f).unwrap();
    assert!(matches!(step.unhandled[..], [GuestMessage::Hello { .. }]), "the Driver still sees hello");
    assert_eq!(rn_frames(&step).unwrap()["3"][3].as_f64(), Some(90.0));
    let step = fl.handle(Input::GuestRestarted, &mut f).unwrap();
    assert!(rn_frames(&step).is_some());
}

#[test]
fn react_native_drops_the_focus_of_a_field_that_left_the_tree() {
    let mut fl = FrameLoop::new(Framework::ReactNative, env());
    fl.parts().inter.focus = Some("77".into());
    fl.handle(tree(1, RN_TREE), &mut fonts()).unwrap();
    assert_eq!(fl.view().focus, None, "React Native's own rule, applied by the loop on every tree (not the SwiftUI focus rules)");
}

fn compose_field(present: bool) -> String {
    let field = if present { r#",{"kind":"compose","id":"f","component":"TextField","props":{"field":1,"text":"hi"}}"# } else { "" };
    format!(r#"{{"kind":"compose","id":"c","component":"Column","props":{{}},"children":[{{"kind":"compose","id":"l","component":"Text","props":{{"text":"Label"}}}}{field}]}}"#)
}

#[test]
fn compose_drops_focus_as_soon_as_the_focused_field_leaves_the_tree() {
    let device = *device(DEFAULT_ANDROID_DEVICE).unwrap();
    let mut fl = FrameLoop::new(Framework::Compose, Environment::for_device(device));
    let mut f = fonts();
    fl.handle(tree(1, &compose_field(true)), &mut f).unwrap();
    fl.parts().inter.focus = Some("f".into());
    fl.invalidate(Dirty::Layout);
    fl.refresh(&mut f);
    assert!(node(fl.view().scene.unwrap(), "f").focused);
    fl.handle(tree(2, &compose_field(true)), &mut f).unwrap();
    assert_eq!(fl.view().focus, Some("f"), "the field is still there");
    fl.handle(tree(3, &compose_field(false)), &mut f).unwrap();
    assert_eq!(fl.view().focus, None, "gone with the tree, not at the next input");
}

#[test]
fn a_swiftui_field_asking_for_focus_gets_it_in_the_same_layout() {
    let mut fl = swiftui();
    fl.handle(tree(1, r#"{"kind":"text_field","id":"name","field":1,"placeholder":"Name","focused":true}"#), &mut fonts()).unwrap();
    assert_eq!(fl.view().focus, Some("name"));
    assert!(node(fl.view().scene.unwrap(), "name").focused, "laid out again with the focus");
}

#[test]
fn an_environment_change_lays_out_again_and_tells_the_guest_once() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(1, TEXT), &mut f).unwrap();
    let narrow = Viewport { width: 320.0, height: 640.0 };
    let step = fl.handle(env_change(|c| c.viewport = Some(narrow)), &mut f).unwrap();
    assert!(step.scene_changed);
    assert_eq!(fl.view().scene.unwrap().size, (320.0, 640.0));
    assert_eq!(step.awaiting, Some(Awaiting::EnvironmentReply));
    let [HostMessage::Environment { viewport, display_scale, dynamic_type_size, .. }] = &step.send[..] else { panic!("{:?}", step.send) };
    assert_eq!((*viewport, *display_scale, *dynamic_type_size), (narrow, Some(3.0), None));
    // The same values again change nothing.
    let again = fl.handle(env_change(|c| c.viewport = Some(narrow)), &mut f).unwrap();
    assert!(again.send.is_empty() && !again.scene_changed);
}

#[test]
fn environment_messages_wait_for_the_reply_to_the_one_before() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(1, TEXT), &mut f).unwrap();
    let dark = fl.handle(env_change(|c| c.appearance = Some(Appearance::Dark)), &mut f).unwrap();
    assert_eq!(dark.send.len(), 1);
    let big = fl.handle(env_change(|c| c.dynamic_type = Some(DynamicTypeSize::Accessibility5)), &mut f).unwrap();
    assert!(big.send.is_empty(), "held behind the unanswered environment");
    assert!(big.scene_changed, "the host lays out right away");
    let small = fl.handle(env_change(|c| c.dynamic_type = Some(DynamicTypeSize::Small)), &mut f).unwrap();
    assert!(small.send.is_empty());
    // The guest re-renders: the next message goes, and waits in turn.
    let reply = fl.handle(tree(2, TEXT), &mut f).unwrap();
    let [HostMessage::Environment { dynamic_type_size, .. }] = &reply.send[..] else { panic!("{:?}", reply.send) };
    assert_eq!(*dynamic_type_size, Some(DynamicTypeSize::Accessibility5));
    assert_eq!(reply.awaiting, Some(Awaiting::EnvironmentReply));
    // The guest says nothing: the Driver gives up, and the last one goes.
    let given_up = fl.handle(Input::NoReply, &mut f).unwrap();
    let [HostMessage::Environment { dynamic_type_size, .. }] = &given_up.send[..] else { panic!("{:?}", given_up.send) };
    assert_eq!(*dynamic_type_size, Some(DynamicTypeSize::Small));
    let done = fl.handle(Input::NoReply, &mut f).unwrap();
    assert!(done.send.is_empty() && done.awaiting.is_none());
    assert!(fl.handle(Input::NoReply, &mut f).unwrap().send.is_empty(), "NoReply with nothing owed is harmless");
}

#[test]
fn only_swiftui_hears_about_the_display_scale() {
    for (framework, told) in [(Framework::SwiftUi, true), (Framework::ReactNative, false), (Framework::Compose, false)] {
        let mut fl = FrameLoop::new(framework, env());
        let step = fl.handle(env_change(|c| c.scale = Some(2.0)), &mut fonts()).unwrap();
        assert_eq!(!step.send.is_empty(), told, "{framework:?}");
        assert_eq!(fl.view().env.scale, 2.0);
        let m = fl.environment_message();
        let HostMessage::Environment { display_scale, .. } = m else { unreachable!() };
        assert_eq!(display_scale.is_some(), told);
    }
}

#[test]
fn an_ios_release_change_redraws_without_telling_the_guest() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(env_change(|c| c.ios = Some(IosVersion::Ios26)), &mut f).unwrap();
    fl.handle(tree(1, TEXT), &mut f).unwrap();
    assert_eq!(fl.view().scene.unwrap().ios, IosVersion::Ios26);
    let step = fl.handle(env_change(|c| c.ios = Some(IosVersion::Ios27)), &mut f).unwrap();
    assert!(step.send.is_empty() && step.scene_changed);
    assert_eq!(fl.view().scene.unwrap().ios, IosVersion::Ios27);
}

#[test]
fn bad_environment_values_are_refused_whole() {
    let mut fl = swiftui();
    let mut f = fonts();
    let before = *fl.view().env;
    for vp in [(0.0, 100.0), (100.0, -1.0), (f64::NAN, 100.0), (f64::INFINITY, 100.0)] {
        let r = fl.handle(env_change(|c| {
            c.appearance = Some(Appearance::Dark);
            c.viewport = Some(Viewport { width: vp.0, height: vp.1 });
        }), &mut f);
        assert!(matches!(r, Err(Refused::Invalid { .. })), "{vp:?}");
    }
    for scale in [0.0, -2.0, f64::NAN] {
        assert!(fl.handle(env_change(|c| c.scale = Some(scale)), &mut f).is_err(), "{scale}");
    }
    assert!(fl.handle(env_change(|c| c.device = Some("no-such-phone".into())), &mut f).is_err());
    assert_eq!(*fl.view().env, before, "nothing applied, not even the valid parts");
    // A known device changes the chrome and the guest hears about it.
    let step = fl.handle(env_change(|c| c.device = Some(DEFAULT_ANDROID_DEVICE.into())), &mut f).unwrap();
    assert_eq!(fl.view().env.device.name, DEFAULT_ANDROID_DEVICE);
    assert_eq!(step.send.len(), 1);
}

#[test]
fn a_missing_symbol_is_reported_once_however_often_it_is_drawn() {
    let mut fl = swiftui();
    let mut f = fonts();
    let image = r#"{"kind":"image","id":"i","systemName":"no.such.symbol.xyz"}"#;
    let first = fl.handle(tree(1, image), &mut f).unwrap();
    assert_eq!(first.diagnostics, [Diagnostic::UnsupportedSymbol("no.such.symbol.xyz".into())]);
    assert!(first.diagnostics[0].message().contains("no system symbol \"no.such.symbol.xyz\""));
    assert!(fl.handle(tree(2, image), &mut f).unwrap().diagnostics.is_empty());
    fl.invalidate(Dirty::Layout);
    fl.refresh(&mut f);
    assert!(fl.take_diagnostics().is_empty());
}

#[test]
fn guest_messages_the_loop_does_not_act_on_go_back_to_the_driver() {
    let mut fl = swiftui();
    let message = GuestMessage::Event { name: "navigation.changed".into(), detail: serde_json::json!({"path": "/"}) };
    let step = fl.handle(Input::Guest { message: message.clone() }, &mut fonts()).unwrap();
    assert_eq!(step.unhandled, [message]);
    assert!(!step.scene_changed);
}

#[test]
fn large_and_right_to_left_trees_lay_out() {
    let mut fl = swiftui();
    let rows: Vec<String> = (0..1500).map(|i| format!(r#"{{"kind":"text","id":"r{i}","text":"שלום {i} مرحبا 👩🏾‍💻"}}"#)).collect();
    let root = format!(r#"{{"kind":"scroll","id":"sv","axis":"vertical","child":{{"kind":"vstack","id":"v","children":[{}]}}}}"#, rows.join(","));
    fl.handle(tree(1, &root), &mut fonts()).unwrap();
    let scene = fl.view().scene.unwrap();
    assert!(scene.nodes.iter().filter(|n| n.id.starts_with('r')).count() >= 1500);
}

#[test]
fn switching_framework_starts_over_but_keeps_the_screen() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(env_change(|c| c.appearance = Some(Appearance::Dark)), &mut f).unwrap();
    fl.handle(tree(1, TEXT), &mut f).unwrap();
    fl.set_framework(Framework::ReactNative);
    let v = fl.view();
    assert!(v.tree.is_none() && v.scene.is_none() && v.awaiting.is_none());
    assert_eq!((v.framework, v.env.appearance), (Framework::ReactNative, Appearance::Dark));
}

#[test]
fn inputs_and_steps_round_trip_as_json() {
    let inputs = [
        tree(3, TEXT),
        Input::NoReply,
        Input::GuestRestarted,
        env_change(|c| {
            c.viewport = Some(Viewport { width: 1.0, height: 2.0 });
            c.dynamic_type = Some(DynamicTypeSize::Accessibility5);
        }),
    ];
    for input in inputs {
        let json = serde_json::to_string(&input).unwrap();
        assert_eq!(serde_json::from_str::<Input>(&json).unwrap(), input, "{json}");
    }
    let mut fl = swiftui();
    let step = fl.handle(env_change(|c| c.appearance = Some(Appearance::Dark)), &mut fonts()).unwrap();
    let json = serde_json::to_string(&step).unwrap();
    assert_eq!(serde_json::from_str::<Step>(&json).unwrap(), step);
    assert_eq!(serde_json::to_value(Refused::StaleTree { got: 1, have: 2 }).unwrap()["refused"], "stale_tree");
}

/// A browser-like Driver: the loop in a `RefCell`, and a Guest that answers inside `deliver`.
pub(crate) struct Cell(pub(crate) RefCell<(FrameLoop, Fonts)>);

impl LoopCell for Cell {
    fn with_loop<R>(&self, f: impl FnOnce(&mut FrameLoop, &mut Fonts) -> R) -> R {
        let mut g = self.0.borrow_mut();
        let (fl, fonts) = &mut *g;
        f(fl, fonts)
    }
}

#[test]
fn pump_lets_an_inline_guest_answer_from_inside_delivery() {
    let cell = Cell(RefCell::new((swiftui(), fonts())));
    pump(&cell, Replies::Inline, tree(1, TEXT), |_| {}).unwrap();
    let mut version = 1;
    let mut delivered = Vec::new();
    let done = pump(&cell, Replies::Inline, env_change(|c| c.appearance = Some(Appearance::Dark)), |m| {
        delivered.push(m.clone());
        // The guest re-renders right away, re-entering the loop (this would panic if the borrow were held).
        version += 1;
        pump(&cell, Replies::Inline, tree(version, r#"{"kind":"text","id":"t","text":"Dark"}"#), |_| {}).unwrap();
    })
    .unwrap();
    assert_eq!(delivered.len(), 1);
    assert!(done.awaiting.is_none(), "answered");
    assert_eq!(cell.with_loop(|fl, _| fl.view().tree.unwrap().version), 2);
}

#[test]
fn pump_gives_up_on_a_silent_inline_guest_and_sends_what_waited() {
    let cell = Cell(RefCell::new((swiftui(), fonts())));
    pump(&cell, Replies::Inline, tree(1, TEXT), |_| {}).unwrap();
    // Two changes queued while the first is unanswered (as a Driver applying several settings in a row would).
    cell.with_loop(|fl, f| {
        fl.handle(env_change(|c| c.appearance = Some(Appearance::Dark)), f).unwrap();
        fl.handle(env_change(|c| c.dynamic_type = Some(DynamicTypeSize::Small)), f).unwrap();
    });
    let mut delivered = 0;
    let done = pump(&cell, Replies::Inline, env_change(|c| c.dynamic_type = Some(DynamicTypeSize::Large)), |_| delivered += 1).unwrap();
    assert_eq!(delivered, 2, "the two held messages went out once the silent guest was given up on");
    assert!(done.awaiting.is_none());
}

#[test]
fn pump_leaves_a_posted_reply_to_the_driver() {
    let cell = Cell(RefCell::new((FrameLoop::new(Framework::ReactNative, env()), fonts())));
    let done = pump(&cell, Replies::Posted, env_change(|c| c.appearance = Some(Appearance::Dark)), |_| {}).unwrap();
    assert_eq!(done.awaiting, Some(Awaiting::EnvironmentReply));
    let next = pump(&cell, Replies::Posted, Input::NoReply, |_| {}).unwrap();
    assert!(next.awaiting.is_none());
}

#[test]
fn pump_passes_a_refusal_through() {
    let cell = Cell(RefCell::new((swiftui(), fonts())));
    pump(&cell, Replies::Inline, tree(2, TEXT), |_| {}).unwrap();
    assert_eq!(pump(&cell, Replies::Inline, tree(1, TEXT), |_| panic!("nothing to deliver")), Err(Refused::StaleTree { got: 1, have: 2 }));
}

// ---- Ticks and the session clock ----

pub(crate) fn tick(dt_ms: f64) -> Input {
    Input::Tick { dt_ms }
}

pub(crate) fn schedule(after_ms: Option<f64>) -> Input {
    Input::Guest { message: GuestMessage::Schedule { after_ms } }
}

pub(crate) fn ticks_sent(step: &Step) -> Vec<f64> {
    step.send.iter().filter_map(|m| if let HostMessage::Tick { time } = m { Some(*time) } else { None }).collect()
}

#[test]
fn a_tick_moves_the_clock_and_a_bad_duration_is_refused() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(1, TEXT), &mut f).unwrap();
    fl.handle(tick(0.0), &mut f).unwrap();
    assert_eq!(fl.view().clock.clock_ms, 0.0);
    fl.handle(tick(16.5), &mut f).unwrap();
    assert_eq!(fl.view().clock.clock_ms, 16.5);
    for bad in [-1.0, -0.0001, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(fl.handle(tick(bad), &mut f), Err(Refused::Invalid { .. })), "{bad}");
    }
    assert_eq!(fl.view().clock.clock_ms, 16.5, "a refused tick moves nothing");
    // Before any tree, the clock still runs.
    let mut empty = swiftui();
    let step = empty.handle(tick(100.0), &mut f).unwrap();
    assert!(!step.scene_changed && step.send.is_empty());
    assert_eq!(empty.view().clock.clock_ms, 100.0);
}

#[test]
fn a_due_guest_tick_goes_out_once_and_waits_for_the_guests_schedule() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(1, &animated_box(50, None, "0")), &mut f).unwrap();
    fl.handle(schedule(Some(16.0)), &mut f).unwrap();
    assert_eq!(fl.view().clock.guest_due_ms, Some(16.0));
    assert!(fl.view().animating, "a due guest tick keeps the Driver ticking");
    assert!(fl.handle(tick(10.0), &mut f).unwrap().send.is_empty(), "not due yet");
    let step = fl.handle(tick(6.0), &mut f).unwrap();
    assert_eq!(ticks_sent(&step), [16.0]);
    assert_eq!(step.awaiting, Some(Awaiting::TickSchedule));
    assert_eq!(fl.view().clock.guest_clock_ms, 16.0);
    // The Guest re-renders on its tick: the tree is laid out, but the tick is answered only by the schedule.
    let step = fl.handle(tree(2, &animated_box(50, None, "1")), &mut f).unwrap();
    assert!(step.scene_changed);
    assert_eq!(step.awaiting, Some(Awaiting::TickSchedule));
    let step = fl.handle(schedule(None), &mut f).unwrap();
    assert_eq!(step.awaiting, None);
    assert_eq!(fl.view().clock.guest_due_ms, None);
    assert!(!fl.view().animating);
    assert!(fl.handle(tick(1000.0), &mut f).unwrap().send.is_empty(), "no tick asked for, none sent");
}

#[test]
fn a_tick_of_zero_still_delivers_a_guest_tick_that_is_due_now() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(1, TEXT), &mut f).unwrap();
    // Negative and NaN delays mean "now"; an infinite one never comes due.
    for now in [Some(0.0), Some(-5.0), Some(f64::NAN)] {
        fl.handle(schedule(now), &mut f).unwrap();
        let step = fl.handle(tick(0.0), &mut f).unwrap();
        assert_eq!(ticks_sent(&step).len(), 1, "{now:?}");
        fl.handle(Input::NoReply, &mut f).unwrap();
    }
    fl.handle(schedule(Some(f64::INFINITY)), &mut f).unwrap();
    assert!(fl.handle(tick(3_600_000.0), &mut f).unwrap().send.is_empty());
}

#[test]
fn a_silent_guest_is_given_up_on_and_not_ticked_again_until_it_asks() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(1, TEXT), &mut f).unwrap();
    fl.handle(schedule(Some(16.0)), &mut f).unwrap();
    assert_eq!(ticks_sent(&fl.handle(tick(16.0), &mut f).unwrap()).len(), 1);
    let step = fl.handle(Input::NoReply, &mut f).unwrap();
    assert!(step.awaiting.is_none() && step.send.is_empty());
    for _ in 0..10 {
        let step = fl.handle(tick(16.0), &mut f).unwrap();
        assert!(step.send.is_empty() && step.awaiting.is_none());
    }
    // Its late schedule is still heard.
    fl.handle(schedule(Some(0.0)), &mut f).unwrap();
    assert_eq!(ticks_sent(&fl.handle(tick(16.0), &mut f).unwrap()).len(), 1);
}

#[test]
fn an_hour_long_tick_finishes_animations_and_ticks_the_guest_once() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(1, &animated_box(50, None, "0")), &mut f).unwrap();
    fl.handle(tree(2, &animated_box(150, Some(2), "0")), &mut f).unwrap();
    fl.handle(schedule(Some(16.0)), &mut f).unwrap();
    let step = fl.handle(tick(3_600_000.0), &mut f).unwrap();
    assert_eq!(ticks_sent(&step), [3_600_000.0], "one tick at the new time, not one per missed frame");
    let target = node(fl.view().target.unwrap(), "b").bounds;
    let shown = node(fl.view().scene.unwrap(), "b").bounds;
    assert_eq!((shown.x, shown.w), (target.x, target.w), "the animation ended on its target without overshooting");
    fl.handle(schedule(Some(16.0)), &mut f).unwrap();
    assert_eq!(fl.view().clock.guest_due_ms, Some(3_600_016.0), "the Guest's next deadline counts from the new time");
}

#[test]
fn a_tick_waits_behind_an_environment_reply_while_animations_move_on() {
    let mut fl = swiftui();
    let mut f = fonts();
    fl.handle(tree(1, &animated_box(50, None, "0")), &mut f).unwrap();
    fl.handle(tree(2, &animated_box(150, Some(2), "0")), &mut f).unwrap();
    fl.handle(schedule(Some(16.0)), &mut f).unwrap();
    let step = fl.handle(env_change(|c| c.appearance = Some(Appearance::Dark)), &mut f).unwrap();
    assert_eq!(step.awaiting, Some(Awaiting::EnvironmentReply));
    let before = node(fl.view().scene.unwrap(), "b").bounds.w;
    let step = fl.handle(tick(100.0), &mut f).unwrap();
    assert!(step.send.is_empty(), "the tick waits for the environment reply");
    assert!(step.scene_changed);
    assert_ne!(node(fl.view().scene.unwrap(), "b").bounds.w, before, "the animation did not wait");
    // The re-render answers the environment and lets the tick out, stamped with the time it came due.
    let step = fl.handle(tree(3, &animated_box(150, None, "0")), &mut f).unwrap();
    assert_eq!(ticks_sent(&step), [100.0]);
    assert_eq!(step.awaiting, Some(Awaiting::TickSchedule));
    // And the other way round: an environment change waits for the tick's schedule.
    let step = fl.handle(env_change(|c| c.appearance = Some(Appearance::Light)), &mut f).unwrap();
    assert!(step.send.is_empty());
    let step = fl.handle(schedule(None), &mut f).unwrap();
    assert!(matches!(step.send[..], [HostMessage::Environment { appearance: Appearance::Light, .. }]));
    assert_eq!(step.awaiting, Some(Awaiting::EnvironmentReply));
}

#[test]
fn sync_clock_brings_only_a_lagging_swiftui_guest_up_to_time() {
    let mut f = fonts();
    let mut fl = swiftui();
    fl.handle(tree(1, TEXT), &mut f).unwrap();
    assert!(fl.handle(Input::SyncClock, &mut f).unwrap().send.is_empty(), "already in step");
    fl.handle(tick(50.0), &mut f).unwrap();
    let step = fl.handle(Input::SyncClock, &mut f).unwrap();
    assert_eq!((ticks_sent(&step), step.awaiting), (vec![50.0], Some(Awaiting::TickSchedule)));
    fl.handle(schedule(None), &mut f).unwrap();
    assert!(fl.handle(Input::SyncClock, &mut f).unwrap().send.is_empty());

    // A Compose Guest keeps no clock of its own: no tick, no barrier, a `schedule` is not its.
    let android = Environment::for_device(*device(DEFAULT_ANDROID_DEVICE).unwrap());
    let mut fl = FrameLoop::new(Framework::Compose, android);
    let step = fl.handle(schedule(Some(0.0)), &mut f).unwrap();
    assert_eq!(step.unhandled.len(), 1);
    assert_eq!(fl.view().clock.guest_due_ms, None);
    for input in [tick(50.0), Input::SyncClock] {
        let step = fl.handle(input, &mut f).unwrap();
        assert!(step.send.is_empty() && step.awaiting.is_none());
    }
}

#[test]
fn a_react_native_guest_keeps_the_session_clock_and_hears_every_tick() {
    let mut f = fonts();
    let mut fl = FrameLoop::new(Framework::ReactNative, env());
    fl.handle(tree(1, RN_TREE), &mut f).unwrap();
    // A frame callback waits: the guest asks for a tick 16 ms out, which keeps a live viewer ticking.
    let step = fl.handle(schedule(Some(16.0)), &mut f).unwrap();
    assert!(step.unhandled.is_empty(), "the Frame Loop's, not the Driver's");
    assert_eq!(fl.view().clock.guest_due_ms, Some(16.0));
    assert!(fl.view().animating);
    // Every tick reaches it, due or not (a JS timer may start an animation between frames: its clock must not lag).
    let step = fl.handle(tick(10.0), &mut f).unwrap();
    assert_eq!((ticks_sent(&step), step.awaiting), (vec![10.0], Some(Awaiting::TickSchedule)));
    // Its frame's tree comes first, then the schedule answering the tick.
    let step = fl.handle(tree(2, &RN_TREE.replace("\"height\":60", "\"height\":61")), &mut f).unwrap();
    assert!(step.scene_changed);
    assert_eq!(step.awaiting, Some(Awaiting::TickSchedule), "a tree does not answer a tick");
    let step = fl.handle(schedule(Some(6.0)), &mut f).unwrap();
    assert_eq!(step.awaiting, None);
    assert_eq!(fl.view().clock.guest_due_ms, Some(16.0));
    let step = fl.handle(tick(6.0), &mut f).unwrap();
    assert_eq!(ticks_sent(&step), [16.0]);
    fl.handle(schedule(None), &mut f).unwrap();
    assert!(!fl.view().animating, "at rest: a live viewer stops ticking");
    assert_eq!(ticks_sent(&fl.handle(tick(0.0), &mut f).unwrap()), [16.0], "a zero tick too");
    fl.handle(schedule(None), &mut f).unwrap();
    // In step after every tick: an input needs no catching up.
    assert!(fl.handle(Input::SyncClock, &mut f).unwrap().send.is_empty());
    // A guest that gave no answer is caught up before the next input.
    fl.handle(tick(50.0), &mut f).unwrap();
    fl.handle(Input::NoReply, &mut f).unwrap();
    assert!(fl.handle(Input::SyncClock, &mut f).unwrap().send.is_empty(), "the tick went out: in step");
    // A guest that restarted (a reload) keeps the session clock: it is not ticked back to zero.
    fl.handle(Input::GuestRestarted, &mut f).unwrap();
    assert_eq!(fl.view().clock.clock_ms, 66.0);
}

pub(crate) const SCROLLER: &str = r#"{"kind":"scroll","id":"scroll","child":{"kind":"rectangle","id":"rect","modifiers":[{"frame":{"height":3000}}]}}"#;

/// A quick upward swipe on `id`, as a Driver would feed it, leaving the scroller to coast.
fn fling(fl: &mut FrameLoop, f: &mut Fonts, id: &str) {
    let b = node(fl.view().scene.unwrap(), id).bounds;
    let (x, y) = (b.x + b.w / 2.0, b.y + b.h * 0.8);
    for (phase, dy, t) in [(DragPhase::Begin, 0.0, 0.0), (DragPhase::Move, -100.0, 16.0), (DragPhase::Move, -200.0, 32.0), (DragPhase::End, -200.0, 40.0)] {
        let p = fl.parts();
        let scene = p.scene.unwrap();
        p.inter.drag(scene, phase, x, y + dy, t);
        fl.invalidate(Dirty::Layout);
        fl.refresh(f);
    }
}


/// Drift #20: the web ran scroll *instead of* the animator, and spinners only when nothing else moved. One tick moves
/// them all.
#[test]
fn one_tick_moves_the_animation_scroll_momentum_and_spinners_together() {
    let mut f = fonts();
    let mut fl = swiftui();
    let with = |w: u32, token: Option<u64>| {
        let animation = token.map(|t| format!(r#","modifiers":[{{"animation":{{"curve":"linear","duration":0.6,"token":{t}}}}}]"#)).unwrap_or_default();
        format!(
            r#"{{"kind":"vstack","id":"s"{animation},"children":[{{"kind":"rectangle","id":"b","modifiers":[{{"frame":{{"width":{w},"height":20}}}}]}},
            {{"kind":"vstack","id":"half","modifiers":[{{"frame":{{"height":300}}}}],"children":[{SCROLLER}]}},{REFRESHING}]}}"#
        )
    };
    fl.handle(tree(1, &with(50, None)), &mut f).unwrap();
    fl.handle(tree(2, &with(150, Some(2))), &mut f).unwrap();
    fling(&mut fl, &mut f, "scroll");
    assert!(fl.parts().inter.scrolling());
    let w0 = node(fl.view().scene.unwrap(), "b").bounds.w;
    let spin0 = spinner_step(fl.view().scene.unwrap());
    let y0 = fl.parts().inter.scroll.get("scroll").map_or(0.0, |o| o.1);
    let step = fl.handle(tick(onesim_render::live::SPINNER_STEP_MS), &mut f).unwrap();
    assert!(step.scene_changed);
    let target_w = node(fl.view().target.unwrap(), "b").bounds.w;
    let w1 = node(fl.view().scene.unwrap(), "b").bounds.w;
    assert!(w1 > w0 && w1 < target_w, "the animation moved: {w0} → {w1} (target {target_w})");
    assert!(fl.parts().inter.scroll["scroll"].1 > y0, "momentum carried the scroller on");
    assert_ne!(spinner_step(fl.view().scene.unwrap()), spin0, "the spinner turned in the same tick");
    // Ticking on, everything comes to rest except the spinner, which turns as long as the list refreshes.
    for _ in 0..600 {
        fl.handle(tick(16.0), &mut f).unwrap();
        if !fl.parts().inter.scrolling() && !fl.parts().anim.is_animating() {
            break;
        }
    }
    assert!(!fl.parts().inter.scrolling() && !fl.parts().anim.is_animating(), "momentum and the animation end");
    assert!(fl.view().animating, "the refresh spinner still needs ticks");
}

#[test]
fn scroll_momentum_keeps_the_driver_ticking_until_it_settles() {
    let mut f = fonts();
    let mut fl = swiftui();
    fl.handle(tree(1, SCROLLER), &mut f).unwrap();
    assert!(!fl.view().animating);
    fling(&mut fl, &mut f, "scroll");
    assert!(fl.view().animating, "a fling needs ticks");
    let mut frames = 0;
    while fl.view().animating {
        let step = fl.handle(tick(16.0), &mut f).unwrap();
        assert!(step.scene_changed);
        frames += 1;
        assert!(frames < 600, "comes to rest");
    }
    let resting = fl.parts().inter.scroll["scroll"];
    assert!(!fl.handle(tick(16.0), &mut f).unwrap().scene_changed, "at rest: nothing to redraw");
    assert_eq!(fl.parts().inter.scroll["scroll"], resting);
}

pub(crate) const GESTURE: &str = r#"{"kind":"shape","id":"sq","shape":"rectangle","modifiers":[{"frame":{"width":100,"height":100}},{"gesture":{"key":"g","pans":true}}]}"#;

fn touch_down(fl: &mut FrameLoop, f: &mut Fonts, id: &str) {
    let b = node(fl.view().scene.unwrap(), id).bounds;
    let p = fl.parts();
    let scene = p.scene.unwrap();
    assert!(matches!(p.inter.drag(scene, DragPhase::Begin, b.x + b.w / 2.0, b.y + b.h / 2.0, 1000.0), onesim_render::Effect::Gesture(_)));
    fl.invalidate(Dirty::Layout);
    fl.refresh(f);
}

pub(crate) fn gestures_sent(step: &Step) -> Vec<onesim_protocol::TouchPhase> {
    step.send.iter().filter_map(|m| if let HostMessage::Gesture(t) = m { Some(t.phase) } else { None }).collect()
}

#[test]
fn a_finger_resting_on_a_gesture_view_is_reported_again_while_held() {
    let mut f = fonts();
    let mut fl = swiftui();
    fl.handle(tree(1, GESTURE), &mut f).unwrap();
    touch_down(&mut fl, &mut f, "sq");
    assert!(fl.view().animating, "a held finger needs ticks");
    assert!(gestures_sent(&fl.handle(tick(16.0), &mut f).unwrap()).is_empty(), "not every frame");
    let step = fl.handle(tick(40.0), &mut f).unwrap();
    assert_eq!(gestures_sent(&step), [onesim_protocol::TouchPhase::Move]);
    assert_eq!(step.awaiting, Some(Awaiting::ActionReply));
    let step = fl.handle(tree(2, GESTURE), &mut f).unwrap();
    assert!(step.awaiting.is_none(), "the Guest's tree answers the touch");
    // Lifted: no more reports, nothing left to tick.
    let p = fl.parts();
    let scene = p.scene.unwrap();
    p.inter.drag(scene, DragPhase::End, 0.0, 0.0, 2000.0);
    assert!(gestures_sent(&fl.handle(tick(1000.0), &mut f).unwrap()).is_empty());
    assert!(!fl.view().animating);
}

#[test]
fn a_held_finger_is_reported_after_the_guests_tick_is_answered() {
    let mut f = fonts();
    let mut fl = swiftui();
    fl.handle(tree(1, GESTURE), &mut f).unwrap();
    touch_down(&mut fl, &mut f, "sq");
    fl.handle(schedule(Some(0.0)), &mut f).unwrap();
    let step = fl.handle(tick(100.0), &mut f).unwrap();
    assert_eq!(ticks_sent(&step), [100.0]);
    assert!(gestures_sent(&step).is_empty(), "the touch waits for the tick's schedule");
    let step = fl.handle(schedule(None), &mut f).unwrap();
    assert_eq!(gestures_sent(&step), [onesim_protocol::TouchPhase::Move]);
    assert_eq!(step.awaiting, Some(Awaiting::ActionReply));
}

pub(crate) fn rn_list() -> String {
    let rows = (10..40).map(|i| format!(r#"{{"kind":"rn","id":"{i}","component":"RCTView","props":{{"height":44}},"children":[]}}"#)).collect::<Vec<_>>().join(",");
    format!(
        r#"{{"kind":"rn","id":"1","component":"RootView","props":{{}},"children":[
            {{"kind":"rn","id":"2","component":"RCTScrollView","props":{{"flex":1}},"children":[
              {{"kind":"rn","id":"3","component":"RCTScrollContentView","props":{{}},"children":[{rows}]}}]}}]}}"#
    )
}

#[test]
fn react_native_hears_where_a_tick_moved_its_scrollers() {
    let mut f = fonts();
    let mut fl = FrameLoop::new(Framework::ReactNative, env());
    fl.handle(tree(1, &rn_list()), &mut f).unwrap();
    let id = fl.view().scene.unwrap().nodes.iter().find(|n| n.tag == Some(2)).unwrap().id.clone();
    // A swipe through React Native input, as the Drivers send it; JS lets the scroller have it when asked.
    let b = node(fl.view().scene.unwrap(), &id).bounds;
    let (x, y) = (b.x + b.w / 2.0, b.y + b.h * 0.8);
    for i in 0..=11 {
        let (phase, t) = match i {
            0 => (DragPhase::Begin, 0.0),
            11 => (DragPhase::End, 160.0),
            i => (DragPhase::Move, 16.0 * f64::from(i)),
        };
        let dy = -200.0 * f64::from(i.min(10)) / 10.0;
        let p = fl.parts();
        let cx = onesim_render::rn_input::RnCtx { scene: p.scene.unwrap(), root: &p.tree.unwrap().root, keyboard: 0.0, clock_ms: t };
        let out = p.rn.drag(p.inter, &cx, phase, x, y + dy, t);
        let ask = out.iter().find_map(|o| match o {
            onesim_render::rn_input::Out::Send(HostMessage::TouchAsk { ask }, _) => Some(*ask),
            _ => None,
        });
        if let Some(ask) = ask {
            let reply = vec![GuestMessage::JsResponder { tag: None }, GuestMessage::TouchAnswer { ask, captured: false, simultaneous: false }];
            p.rn.apply_requests(p.inter, &cx, reply);
        }
        fl.invalidate(Dirty::Layout);
        fl.refresh(&mut f);
    }
    assert!(fl.view().animating, "the fling coasts");
    // The guest's tick goes first (its frame at the new time); where its scrollers went follows its answer.
    let step = fl.handle(tick(16.0), &mut f).unwrap();
    assert_eq!((ticks_sent(&step), step.awaiting), (vec![16.0], Some(Awaiting::TickSchedule)));
    let step = fl.handle(schedule(None), &mut f).unwrap();
    let scrolls: Vec<_> = step.send.iter().filter_map(|m| if let HostMessage::Scroll { tag, phase, y, .. } = m { Some((*tag, *phase, *y)) } else { None }).collect();
    assert!(matches!(scrolls[..], [(2, onesim_protocol::ScrollPhase::Scroll, y)] if y > 0.0), "{scrolls:?}");
    assert!(step.awaiting.is_none(), "scroll events need no answer");
    let mut ended = false;
    for _ in 0..600 {
        let mut step = fl.handle(tick(16.0), &mut f).unwrap();
        step.merge(fl.handle(schedule(None), &mut f).unwrap());
        ended |= step.send.iter().any(|m| matches!(m, HostMessage::Scroll { phase: onesim_protocol::ScrollPhase::MomentumEnd, .. }));
        if !fl.view().animating {
            break;
        }
    }
    assert!(ended, "the fling's end is reported once it stops");
}

#[test]
fn pump_lets_an_inline_guest_answer_its_tick_from_inside_delivery() {
    let cell = Cell(RefCell::new((swiftui(), fonts())));
    pump(&cell, Replies::Inline, tree(1, TEXT), |_| {}).unwrap();
    pump(&cell, Replies::Inline, schedule(Some(16.0)), |_| {}).unwrap();
    let mut delivered = Vec::new();
    let done = pump(&cell, Replies::Inline, tick(16.0), |m| {
        delivered.push(m.clone());
        // A linked Swift guest handles the tick at once: a tree, then its next schedule.
        pump(&cell, Replies::Inline, tree(2, TEXT), |_| {}).unwrap();
        pump(&cell, Replies::Inline, schedule(Some(16.0)), |_| {}).unwrap();
    })
    .unwrap();
    assert_eq!(delivered, [HostMessage::Tick { time: 16.0 }]);
    assert!(done.awaiting.is_none());
    assert_eq!(cell.with_loop(|fl, _| fl.view().clock.guest_due_ms), Some(32.0));
    // A guest that says nothing is given up on in the same call.
    let done = pump(&cell, Replies::Inline, tick(16.0), |_| {}).unwrap();
    assert!(done.awaiting.is_none());
    assert_eq!(cell.with_loop(|fl, _| fl.view().clock.guest_due_ms), None);
}

#[test]
fn tick_inputs_round_trip_as_json() {
    for input in [tick(16.5), Input::SyncClock] {
        let json = serde_json::to_string(&input).unwrap();
        assert_eq!(serde_json::from_str::<Input>(&json).unwrap(), input);
    }
    assert_eq!(serde_json::to_value(tick(1.0)).unwrap(), serde_json::json!({"input": "tick", "dt_ms": 1.0}));
    assert_eq!(serde_json::to_value(Awaiting::TickSchedule).unwrap(), "tick_schedule");
}

#[test]
fn visual_glass_spring_ticks_present_without_relayout() {
    let mut fl = swiftui();
    let mut f = fonts();
    let root = r#"{"kind":"button","id":"gb","label":{"kind":"text","id":"gt","text":"Boost"},"action":1,"modifiers":[{"glass":{"variant":"regular","shape":{"shape":"capsule"},"interactive":true}},{"frame":{"width":120,"height":44}}]}"#;
    fl.handle(tree(1, root), &mut f).unwrap();
    let layouts_before = fl.view().layouts;
    let b = node(fl.view().scene.unwrap(), "gb").bounds.center();

    let step = fl.handle(Input::Pointer { event: onesim_protocol::PointerEvent::new(onesim_protocol::PointerKind::Down, b.0, b.1) }, &mut f).unwrap();
    assert!(step.scene_changed && fl.view().layouts == layouts_before && fl.view().animating);
    let mut changed_frames = 0;
    for _ in 0..5 {
        let s = fl.handle(tick(16.0), &mut f).unwrap();
        if s.scene_changed {
            changed_frames += 1;
        }
    }
    assert!(changed_frames >= 3 && fl.view().layouts == layouts_before, "visual glass spring must present without relayout");
    for _ in 0..120 {
        fl.handle(tick(16.0), &mut f).unwrap();
        if !fl.has_finite_animations() {
            break;
        }
    }
    assert!(!fl.has_finite_animations(), "held interactive glass press must converge for --settle");
}

#[test]
fn toggle_drag_commit_continues_from_release_position() {
    let mut fl = swiftui();
    let mut f = fonts();
    let toggle_json = |on: bool| {
        format!(r#"{{"kind":"toggle","id":"tg","isOn":{on},"action":1,"label":{{"kind":"text","id":"tl","text":"G"}}}}"#)
    };
    fl.handle(tree(1, &toggle_json(false)), &mut f).unwrap();
    let sw = fl.view().scene.unwrap().nodes.iter().find(|n| n.kind == "switch").unwrap().bounds;
    let cy = sw.y + sw.h * 0.5;
    let start_x = sw.x + 12.0;
    let end_x = sw.x + 26.0; // +14pt past commit threshold (frac ~ 0.64)

    let step = fl.handle(
        Input::Drag {
            samples: vec![
                DragSample { phase: crate::DragPhase::Begin, x: start_x, y: cy, t_ms: 0.0 },
                DragSample { phase: crate::DragPhase::Move, x: end_x, y: cy, t_ms: 32.0 },
                DragSample { phase: crate::DragPhase::End, x: end_x, y: cy, t_ms: 64.0 },
            ],
        },
        &mut f,
    ).unwrap();
    assert!(matches!(step.send.as_slice(), [HostMessage::Action { id: 1, .. }]));

    // Guest flips the toggle ON.
    fl.handle(tree(2, &toggle_json(true)), &mut f).unwrap();
    let frame0 = fl.view().scene.unwrap();
    let k0 = frame0.nodes.iter().find(|n| n.kind == "knob").unwrap();
    let min_cx = sw.x + 2.0 + 37.0 * 0.5;
    let max_cx = sw.x + sw.w - 2.0 - 37.0 * 0.5;
    let frac0 = ((k0.bounds.x + k0.bounds.w * 0.5) - min_cx) / (max_cx - min_cx);
    assert!(frac0 >= 0.55, "committed switch drag must continue from release position, not reset to 0: frac0={frac0}");
    let sw0_fill = frame0.nodes.iter().find(|n| n.kind == "switch").unwrap().fill.unwrap();
    assert!(
        sw0_fill.a >= 0.85 && sw0_fill.g >= 0.65,
        "committed OFF->ON drag must preserve blended green track color on frame 0: {sw0_fill:?}"
    );

    for _ in 0..40 {
        fl.handle(tick(16.0), &mut f).unwrap();
    }
    let settled = fl.view().scene.unwrap().nodes.iter().find(|n| n.kind == "knob").unwrap();
    let frac_end = ((settled.bounds.x + settled.bounds.w * 0.5) - min_cx) / (max_cx - min_cx);
    assert!((frac_end - 1.0).abs() < 0.02, "drag-committed toggle must settle at 1.0: frac_end={frac_end}");

    // Now test committed ON->OFF drag and verify live blended gray track color carries across End without flashing green.
    let drag_start_on = sw.x + sw.w - 12.0;
    let drag_move_off = sw.x + sw.w - 30.0;
    deliver(
        &mut fl,
        Input::Drag {
            samples: vec![
                DragSample { phase: crate::DragPhase::Begin, x: drag_start_on, y: cy, t_ms: 700.0 },
                DragSample { phase: crate::DragPhase::Move, x: drag_move_off, y: cy, t_ms: 732.0 },
            ],
        },
        &mut f,
    );
    let live_move_fill = fl.view().scene.unwrap().nodes.iter().find(|n| n.kind == "switch").unwrap().fill.unwrap();
    assert!(live_move_fill.a < 0.25, "mid-drag ON->OFF switch track should have blended toward off gray: {live_move_fill:?}");

    let end_step = deliver(
        &mut fl,
        Input::Drag {
            samples: vec![DragSample { phase: crate::DragPhase::End, x: drag_move_off, y: cy, t_ms: 764.0 }],
        },
        &mut f,
    );
    assert!(matches!(end_step.send.as_slice(), [HostMessage::Action { id: 1, .. }]));

    fl.handle(tree(3, &toggle_json(false)), &mut f).unwrap();
    let frame0_off = fl.view().scene.unwrap();
    let sw0_off_fill = frame0_off.nodes.iter().find(|n| n.kind == "switch").unwrap().fill.unwrap();
    assert!(
        sw0_off_fill.a < 0.25
            && (sw0_off_fill.r - live_move_fill.r).abs() <= 0.02
            && (sw0_off_fill.g - live_move_fill.g).abs() <= 0.02
            && (sw0_off_fill.b - live_move_fill.b).abs() <= 0.02
            && (sw0_off_fill.a - live_move_fill.a).abs() <= 0.02,
        "committed ON->OFF drag must continue from live blended gray fill instead of flashing green: live={live_move_fill:?}, frame0={sw0_off_fill:?}"
    );

    for _ in 0..40 {
        fl.handle(tick(16.0), &mut f).unwrap();
    }
    let settled_off = fl.view().scene.unwrap().nodes.iter().find(|n| n.kind == "knob").unwrap();
    let frac_end_off = ((settled_off.bounds.x + settled_off.bounds.w * 0.5) - min_cx) / (max_cx - min_cx);
    assert!(frac_end_off.abs() < 0.02, "drag-committed ON->OFF toggle must settle at 0.0: frac_end_off={frac_end_off}");
}

fn toggle_with_sibling(on: bool, sib_w: f64) -> String {
    format!(
        r#"{{"kind":"vstack","id":"root","spacing":12,"children":[{{"kind":"toggle","id":"tg","isOn":{on},"action":1,"label":{{"kind":"text","id":"tl","text":"Badge"}}}},{{"kind":"rectangle","id":"sib","modifiers":[{{"frame":{{"width":{sib_w},"height":20}}}}]}}]}}"#
    )
}

fn tabbar_with_sibling(selected: usize, sib_w: f64) -> String {
    format!(
        r#"{{"kind":"tabview","id":"tv","selected":{selected},"tabs":[{{"title":"Home","systemImage":"house","action":1}},{{"title":"Sparks","systemImage":"bolt.fill","action":2}},{{"title":"Lab","systemImage":"slider.horizontal.3","action":3}}],"content":{{"kind":"rectangle","id":"sib","modifiers":[{{"frame":{{"width":{sib_w},"height":40}}}}]}}}}"#
    )
}

fn segmented_with_sibling(selected: usize, sib_w: f64) -> String {
    format!(
        r#"{{"kind":"vstack","id":"root","spacing":12,"children":[{{"kind":"picker","id":"seg","label":{{"kind":"text","id":"pl","text":"Mode"}},"style":"segmented","options":[{{"text":"Wave","action":1}},{{"text":"Orbit","action":2}},{{"text":"Pulse","action":3}}],"selected":{selected},"modifiers":[{{"frame":{{"width":300}}}}]}},{{"kind":"rectangle","id":"sib","modifiers":[{{"frame":{{"width":{sib_w},"height":20}}}}]}}]}}"#
    )
}

fn slider_with_sibling(value: f64, sib_w: f64) -> String {
    format!(
        r#"{{"kind":"vstack","id":"root","spacing":12,"children":[{{"kind":"slider","id":"sl","value":{value},"min":0.0,"max":100.0,"field":1,"modifiers":[{{"frame":{{"width":260}}}}]}},{{"kind":"rectangle","id":"sib","modifiers":[{{"frame":{{"width":{sib_w},"height":20}}}}]}}]}}"#
    )
}

fn glass_button_with_sibling(sib_w: f64) -> String {
    format!(
        r#"{{"kind":"vstack","id":"root","spacing":12,"children":[{{"kind":"button","id":"gb","label":{{"kind":"text","id":"gt","text":"Boost"}},"action":1,"modifiers":[{{"frame":{{"width":120,"height":44}}}},{{"glass":{{"variant":"regular","shape":{{"shape":"capsule"}},"interactive":true}}}}]}},{{"kind":"rectangle","id":"sib","modifiers":[{{"frame":{{"width":{sib_w},"height":20}}}}]}}]}}"#
    )
}

fn deliver(fl: &mut FrameLoop, input: Input, f: &mut Fonts) -> Step {
    let mut step = fl.handle(input, f).unwrap();
    while step.awaiting == Some(Awaiting::TickSchedule) {
        step = fl.handle(schedule(None), f).unwrap();
    }
    step
}

fn pointer_ev(kind: onesim_protocol::PointerKind, x: f64, y: f64) -> Input {
    Input::Pointer { event: onesim_protocol::PointerEvent::new(kind, x, y) }
}

fn node_by_kind<'a>(scene: &'a Scene, kind: &str) -> &'a onesim_render::Node {
    scene.nodes.iter().find(|n| n.kind == kind).unwrap_or_else(|| panic!("no node of kind {kind}"))
}

fn opt_node_by_kind<'a>(scene: &'a Scene, kind: &str) -> Option<&'a onesim_render::Node> {
    scene.nodes.iter().find(|n| n.kind == kind)
}

fn settle_loop(fl: &mut FrameLoop, f: &mut Fonts, max_ticks: usize) -> usize {
    for i in 0..max_ticks {
        if !fl.view().animating {
            return i;
        }
        fl.handle(tick(16.0), f).unwrap();
    }
    max_ticks
}

fn cold_scene(ios: IosVersion, appearance: Appearance, tree_json: &str, f: &mut Fonts) -> Scene {
    let mut fl = FrameLoop::new(
        Framework::SwiftUi,
        Environment { appearance, ios, ..env() },
    );
    fl.handle(tree(1, tree_json), f).unwrap();
    fl.view().scene.unwrap().as_ref().clone()
}

fn assert_single_peak_lift(lifts: &[f32], min_peak: f32, label: &str) {
    let peak = lifts.iter().copied().fold(0.0_f32, f32::max);
    assert!(peak >= min_peak, "{label}: expected peak >= {min_peak}, got {lifts:?}");
    assert!(lifts.last().copied().unwrap_or(0.0) <= 0.01, "{label}: failed to return to rest: {lifts:?}");
    let mut peaked = false;
    let mut max_seen = 0.0_f32;
    let mut valley = 1.0_f32;
    for (i, &v) in lifts.iter().enumerate() {
        max_seen = max_seen.max(v);
        if !peaked && v < max_seen - 0.015 {
            peaked = true;
            valley = v;
        } else if peaked {
            valley = valley.min(v);
            assert!(v <= valley + 0.015, "{label}: multi-peak lift flicker at frame {i} (valley={valley:.3}, cur={v:.3}): {lifts:?}");
        }
    }
}

fn assert_node_matches_cold(actual: &onesim_render::Node, cold: &onesim_render::Node, label: &str) {
    let (a, b) = (actual.bounds, cold.bounds);
    assert!(
        (a.x - b.x).abs() < 0.1 && (a.y - b.y).abs() < 0.1 && (a.w - b.w).abs() < 0.1 && (a.h - b.h).abs() < 0.1,
        "{label}: bounds mismatch actual={a:?} cold={b:?}"
    );
    assert!((actual.opacity - cold.opacity).abs() < 1e-3, "{label}: opacity mismatch {} vs {}", actual.opacity, cold.opacity);
    match (actual.fill, cold.fill) {
        (Some(af), Some(bf)) => assert!(
            (af.r - bf.r).abs() < 5e-3 && (af.g - bf.g).abs() < 5e-3 && (af.b - bf.b).abs() < 5e-3 && (af.a - bf.a).abs() < 5e-3,
            "{label}: fill mismatch {af:?} vs {bf:?}"
        ),
        (None, None) => {}
        _ => panic!("{label}: fill presence mismatch {:?} vs {:?}", actual.fill, cold.fill),
    }
    match (actual.shadow, cold.shadow) {
        (Some(ash), Some(bsh)) => assert!((ash.color.a - bsh.color.a).abs() < 5e-3, "{label}: shadow alpha mismatch {:?} vs {:?}", ash, bsh),
        (None, None) => {}
        _ => panic!("{label}: shadow presence mismatch {:?} vs {:?}", actual.shadow, cold.shadow),
    }
    assert_eq!(actual.glass, cold.glass, "{label}: glass state leaked vs cold rest");
}

fn render_crop_rgba(scene: &Scene, f: &mut Fonts, box_pt: onesim_render::Rect, pad_pt: f64, scale: f64) -> (u32, u32, Vec<u8>) {
    let px = onesim_render::render(scene, f, scale);
    let pw = px.width() as i32;
    let ph = px.height() as i32;
    let x0 = ((box_pt.x - pad_pt) * scale).floor().clamp(0.0, (pw - 1) as f64) as i32;
    let y0 = ((box_pt.y - pad_pt) * scale).floor().clamp(0.0, (ph - 1) as f64) as i32;
    let x1 = ((box_pt.x + box_pt.w + pad_pt) * scale).ceil().clamp((x0 + 1) as f64, pw as f64) as i32;
    let y1 = ((box_pt.y + box_pt.h + pad_pt) * scale).ceil().clamp((y0 + 1) as f64, ph as f64) as i32;
    let cw = (x1 - x0) as u32;
    let ch = (y1 - y0) as u32;
    let data = px.data();
    let stride = (pw as usize) * 4;
    let mut out = Vec::with_capacity((cw * ch * 4) as usize);
    for y in y0..y1 {
        let row = &data[(y as usize) * stride + (x0 as usize) * 4..(y as usize) * stride + (x1 as usize) * 4];
        out.extend_from_slice(row);
    }
    (cw, ch, out)
}

fn crop_diff_stats(a: &[u8], b: &[u8], thr: u8) -> (f64, f64) {
    assert_eq!(a.len(), b.len());
    let mut over = 0usize;
    let mut sum = 0u64;
    let total = a.len() / 4;
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        // Weighted luma diff matching Pillow ImageChops.difference(...).convert("L").
        let dr = pa[0].abs_diff(pb[0]) as u32;
        let dg = pa[1].abs_diff(pb[1]) as u32;
        let db = pa[2].abs_diff(pb[2]) as u32;
        let luma = (299 * dr + 587 * dg + 114 * db + 500) / 1000;
        sum += u64::from(luma);
        if luma >= u32::from(thr) {
            over += 1;
        }
    }
    (over as f64 / total as f64 * 100.0, sum as f64 / total as f64)
}

fn crop_dark_stats(rgba: &[u8]) -> (f64, f64, u8) {
    let mut lt45 = 0usize;
    let mut lt80 = 0usize;
    let mut min_luma = 255u8;
    let total = rgba.len() / 4;
    for p in rgba.as_chunks::<4>().0 {
        let luma = ((299 * u32::from(p[0]) + 587 * u32::from(p[1]) + 114 * u32::from(p[2]) + 500) / 1000).min(255) as u8;
        min_luma = min_luma.min(luma);
        if luma < 45 {
            lt45 += 1;
        }
        if luma < 80 {
            lt80 += 1;
        }
    }
    (lt45 as f64 / total as f64 * 100.0, lt80 as f64 / total as f64 * 100.0, min_luma)
}

#[test]
fn toggle_full_pointer_lifecycles_and_rest_parity() {
    use crate::DragPhase;
    use onesim_protocol::PointerKind;
    let mut f = fonts();
    let cold_off = cold_scene(IosVersion::Ios27, Appearance::Light, &toggle_with_sibling(false, 20.0), &mut f);
    let cold_on = cold_scene(IosVersion::Ios27, Appearance::Light, &toggle_with_sibling(true, 20.0), &mut f);

    let mut fl = swiftui();
    fl.handle(tree(1, &toggle_with_sibling(false, 20.0)), &mut f).unwrap();
    let mut ver = 1u64;
    let mut cur_on = false;

    // 1. Real Down -> hold 80ms -> Up (both OFF->ON and ON->OFF) + Down -> 3pt jitter -> Up.
    for (hold_ticks, jitter) in [(5usize, 0.0_f64), (2usize, 3.0_f64), (5usize, 0.0_f64)] {
        let sw = node_by_kind(fl.view().scene.unwrap(), "switch").bounds;
        let (cx, cy) = sw.center();
        deliver(&mut fl, pointer_ev(PointerKind::Down, cx, cy), &mut f);
        let mut lifts = Vec::new();
        for _ in 0..hold_ticks {
            fl.handle(tick(16.0), &mut f).unwrap();
            let k = node_by_kind(fl.view().scene.unwrap(), "knob");
            lifts.push(k.glass.map_or(0.0, |g| g.lens));
        }
        if hold_ticks >= 4 {
            assert!(*lifts.last().unwrap() > 0.5, "hold should inflate switch droplet: {lifts:?}");
        }
        let step = deliver(&mut fl, pointer_ev(PointerKind::Up, cx + jitter, cy + (jitter * 0.3).min(2.0)), &mut f);
        assert!(matches!(step.send.as_slice(), [HostMessage::Action { id: 1, .. }]), "Up with jitter={jitter} must fire Action");
        cur_on = !cur_on;
        ver += 1;
        fl.handle(tree(ver, &toggle_with_sibling(cur_on, 20.0)), &mut f).unwrap();
        let mut post_lifts = vec![node_by_kind(fl.view().scene.unwrap(), "knob").glass.map_or(0.0, |g| g.lens)];
        assert!(post_lifts[0] >= *lifts.last().unwrap() - 0.05, "Up bridged droplet lift backwards: hold={lifts:?}, post={}", post_lifts[0]);
        for _ in 0..45 {
            fl.handle(tick(16.0), &mut f).unwrap();
            let k = node_by_kind(fl.view().scene.unwrap(), "knob");
            assert!(k.bounds.w < 50.0, "switch knob double-inflated: {:?}", k.bounds);
            post_lifts.push(k.glass.map_or(0.0, |g| g.lens));
            if !fl.view().animating {
                break;
            }
        }
        assert!(!fl.view().animating, "toggle failed to settle");
        assert_single_peak_lift(&post_lifts, 0.80, "toggle Down->hold->Up");
        let cold = if cur_on { &cold_on } else { &cold_off };
        assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "knob"), node_by_kind(cold, "knob"), "toggle knob settled");
        assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "switch"), node_by_kind(cold, "switch"), "toggle switch settled");
    }

    // 2. Full drag commits (ON -> OFF and OFF -> ON) preceded by PointerKind::Down.
    for dx in [-18.0_f64, 18.0_f64] {
        let sw = node_by_kind(fl.view().scene.unwrap(), "switch").bounds;
        let (cx, cy) = sw.center();
        deliver(&mut fl, pointer_ev(PointerKind::Down, cx, cy), &mut f);
        fl.handle(tick(16.0), &mut f).unwrap();
        let step = deliver(
            &mut fl,
            Input::Drag {
                samples: vec![
                    DragSample { phase: DragPhase::Begin, x: cx, y: cy, t_ms: 100.0 },
                    DragSample { phase: DragPhase::Move, x: cx + dx * 0.5, y: cy, t_ms: 116.0 },
                    DragSample { phase: DragPhase::Move, x: cx + dx, y: cy, t_ms: 132.0 },
                    DragSample { phase: DragPhase::End, x: cx + dx, y: cy, t_ms: 148.0 },
                ],
            },
            &mut f,
        );
        assert!(matches!(step.send.as_slice(), [HostMessage::Action { id: 1, .. }]), "drag dx={dx} must commit");
        cur_on = !cur_on;
        ver += 1;
        fl.handle(tree(ver, &toggle_with_sibling(cur_on, 20.0)), &mut f).unwrap();
        settle_loop(&mut fl, &mut f, 60);
        assert!(!fl.view().animating);
        let cold = if cur_on { &cold_on } else { &cold_off };
        assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "knob"), node_by_kind(cold, "knob"), "toggle drag commit settled");
    }

    // 3. Below-threshold drag -> End and DragPhase::Cancel both snap back without firing Action.
    for cancel in [false, true] {
        let sw = node_by_kind(fl.view().scene.unwrap(), "switch").bounds;
        let (sx, cy) = (sw.x + 12.0, sw.y + sw.h * 0.5);
        deliver(&mut fl, pointer_ev(PointerKind::Down, sx, cy), &mut f);
        fl.handle(tick(16.0), &mut f).unwrap();
        let end_phase = if cancel { DragPhase::Cancel } else { DragPhase::End };
        let dx = if cancel { 16.0 } else { 4.0 };
        let step = deliver(
            &mut fl,
            Input::Drag {
                samples: vec![
                    DragSample { phase: DragPhase::Begin, x: sx, y: cy, t_ms: 300.0 },
                    DragSample { phase: DragPhase::Move, x: sx + dx, y: cy, t_ms: 316.0 },
                    DragSample { phase: end_phase, x: sx + dx, y: cy, t_ms: 420.0 },
                ],
            },
            &mut f,
        );
        assert!(step.send.is_empty(), "sub-threshold/cancelled toggle drag must not fire Action");
        settle_loop(&mut fl, &mut f, 60);
        assert!(!fl.view().animating);
        let cold = if cur_on { &cold_on } else { &cold_off };
        assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "knob"), node_by_kind(cold, "knob"), "toggle drag cancel settled");
    }
}

#[test]
fn tabbar_and_segmented_full_pointer_lifecycles_and_rest_parity() {
    use crate::DragPhase;
    use onesim_protocol::PointerKind;
    let mut f = fonts();

    // ---- TabBar ----
    let cold_t0 = cold_scene(IosVersion::Ios27, Appearance::Light, &tabbar_with_sibling(0, 40.0), &mut f);
    let cold_t1 = cold_scene(IosVersion::Ios27, Appearance::Light, &tabbar_with_sibling(1, 40.0), &mut f);
    let cold_t2 = cold_scene(IosVersion::Ios27, Appearance::Light, &tabbar_with_sibling(2, 40.0), &mut f);

    let mut fl = swiftui();
    fl.handle(tree(1, &tabbar_with_sibling(0, 40.0)), &mut f).unwrap();
    let tab_pt = |scene: &Scene, idx: usize| {
        let id = format!("tv#tab-{idx}");
        node(scene, &id).bounds.center()
    };

    // Hold 80ms -> Up (Tab 0 -> Tab 1), then Down -> 3pt jitter -> Up (Tab 1 -> Tab 2).
    let mut ver = 1u64;
    for (next_tab, hold_ticks, jitter) in [(1usize, 5usize, 0.0_f64), (2usize, 2usize, 3.0_f64)] {
        let (x, y) = tab_pt(fl.view().scene.unwrap(), next_tab);
        deliver(&mut fl, pointer_ev(PointerKind::Down, x, y), &mut f);
        let mut hold_lifts = Vec::new();
        for _ in 0..hold_ticks {
            fl.handle(tick(16.0), &mut f).unwrap();
            hold_lifts.push(opt_node_by_kind(fl.view().scene.unwrap(), "tablens").and_then(|n| n.glass).map_or(0.0, |g| g.lens));
        }
        let step = deliver(&mut fl, pointer_ev(PointerKind::Up, x + jitter, y), &mut f);
        let want_action = (next_tab as u64) + 1;
        assert!(matches!(step.send.as_slice(), [HostMessage::Action { id, .. }] if *id == want_action));
        ver += 1;
        fl.handle(tree(ver, &tabbar_with_sibling(next_tab, 40.0)), &mut f).unwrap();
        let mut post_lifts = vec![opt_node_by_kind(fl.view().scene.unwrap(), "tablens").and_then(|n| n.glass).map_or(0.0, |g| g.lens)];
        for _ in 0..45 {
            fl.handle(tick(16.0), &mut f).unwrap();
            post_lifts.push(opt_node_by_kind(fl.view().scene.unwrap(), "tablens").and_then(|n| n.glass).map_or(0.0, |g| g.lens));
            if !fl.view().animating {
                break;
            }
        }
        assert!(!fl.view().animating);
        assert_single_peak_lift(&post_lifts, 0.80, "tabbar Down->hold->Up");
        assert!(opt_node_by_kind(fl.view().scene.unwrap(), "tablens").is_none());
        let cold = if next_tab == 1 { &cold_t1 } else { &cold_t2 };
        assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "tabpill"), node_by_kind(cold, "tabpill"), "tabpill settled");
    }

    // TabBar drag scrub Tab 2 -> Tab 0 (commit), then short drag -> End and DragPhase::Cancel.
    let (p2x, p2y) = tab_pt(fl.view().scene.unwrap(), 2);
    let (p0x, _) = tab_pt(fl.view().scene.unwrap(), 0);
    deliver(&mut fl, pointer_ev(PointerKind::Down, p2x, p2y), &mut f);
    fl.handle(tick(16.0), &mut f).unwrap();
    let mid_x = (p2x + p0x) * 0.5;
    let step = deliver(
        &mut fl,
        Input::Drag {
            samples: vec![
                DragSample { phase: DragPhase::Begin, x: p2x, y: p2y, t_ms: 400.0 },
                DragSample { phase: DragPhase::Move, x: mid_x, y: p2y, t_ms: 416.0 },
                DragSample { phase: DragPhase::Move, x: p0x, y: p2y, t_ms: 432.0 },
                DragSample { phase: DragPhase::End, x: p0x, y: p2y, t_ms: 448.0 },
            ],
        },
        &mut f,
    );
    assert!(matches!(step.send.as_slice(), [HostMessage::Action { id: 1, .. }]));
    ver += 1;
    fl.handle(tree(ver, &tabbar_with_sibling(0, 40.0)), &mut f).unwrap();
    let release_pill_x = node_by_kind(fl.view().scene.unwrap(), "tabpill").bounds.x;
    let target_pill_x = node_by_kind(&cold_t0, "tabpill").bounds.x;
    assert!((release_pill_x - target_pill_x).abs() < 20.0, "drag-committed tabpill must continue near release x: {release_pill_x} vs {target_pill_x}");
    settle_loop(&mut fl, &mut f, 60);
    assert!(!fl.view().animating);
    assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "tabpill"), node_by_kind(&cold_t0, "tabpill"), "tabbar drag settled");

    for cancel in [false, true] {
        let end_phase = if cancel { DragPhase::Cancel } else { DragPhase::End };
        let to_x = if cancel { mid_x } else { p0x + 8.0 };
        deliver(&mut fl, pointer_ev(PointerKind::Down, p0x, p2y), &mut f);
        fl.handle(tick(16.0), &mut f).unwrap();
        let step = deliver(
            &mut fl,
            Input::Drag {
                samples: vec![
                    DragSample { phase: DragPhase::Begin, x: p0x, y: p2y, t_ms: 700.0 },
                    DragSample { phase: DragPhase::Move, x: to_x, y: p2y, t_ms: 716.0 },
                    DragSample { phase: end_phase, x: to_x, y: p2y, t_ms: 760.0 },
                ],
            },
            &mut f,
        );
        assert!(step.send.is_empty());
        settle_loop(&mut fl, &mut f, 60);
        assert!(!fl.view().animating && opt_node_by_kind(fl.view().scene.unwrap(), "tablens").is_none());
        assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "tabpill"), node_by_kind(&cold_t0, "tabpill"), "tabbar snap-back settled");
    }

    // ---- Segmented Picker ----
    let cold_s0 = cold_scene(IosVersion::Ios27, Appearance::Light, &segmented_with_sibling(0, 20.0), &mut f);
    let cold_s1 = cold_scene(IosVersion::Ios27, Appearance::Light, &segmented_with_sibling(1, 20.0), &mut f);
    let cold_s2 = cold_scene(IosVersion::Ios27, Appearance::Light, &segmented_with_sibling(2, 20.0), &mut f);

    let mut fl = swiftui();
    fl.handle(tree(1, &segmented_with_sibling(0, 20.0)), &mut f).unwrap();
    let seg_pt = |scene: &Scene, idx: usize| {
        let id = format!("seg#seg{idx}");
        node(scene, &id).bounds.center()
    };
    let mut ver = 1u64;
    for (next_idx, hold_ticks, jitter) in [(1usize, 5usize, 0.0_f64), (2usize, 2usize, 3.0_f64)] {
        let (x, y) = seg_pt(fl.view().scene.unwrap(), next_idx);
        deliver(&mut fl, pointer_ev(PointerKind::Down, x, y), &mut f);
        for _ in 0..hold_ticks {
            fl.handle(tick(16.0), &mut f).unwrap();
        }
        let step = deliver(&mut fl, pointer_ev(PointerKind::Up, x + jitter, y), &mut f);
        let want_action = (next_idx as u64) + 1;
        assert!(matches!(step.send.as_slice(), [HostMessage::Action { id, .. }] if *id == want_action));
        ver += 1;
        fl.handle(tree(ver, &segmented_with_sibling(next_idx, 20.0)), &mut f).unwrap();
        let mut lifts = Vec::new();
        for _ in 0..45 {
            lifts.push(opt_node_by_kind(fl.view().scene.unwrap(), "segment-lens").and_then(|n| n.glass).map_or(0.0, |g| g.lens));
            fl.handle(tick(16.0), &mut f).unwrap();
            if !fl.view().animating {
                lifts.push(opt_node_by_kind(fl.view().scene.unwrap(), "segment-lens").and_then(|n| n.glass).map_or(0.0, |g| g.lens));
                break;
            }
        }
        assert!(!fl.view().animating && opt_node_by_kind(fl.view().scene.unwrap(), "segment-lens").is_none());
        assert_single_peak_lift(&lifts, 0.80, "segmented Down->hold->Up");
        let cold = if next_idx == 1 { &cold_s1 } else { &cold_s2 };
        assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "segment-thumb"), node_by_kind(cold, "segment-thumb"), "segment-thumb settled");
    }
    let (s2x, s2y) = seg_pt(fl.view().scene.unwrap(), 2);
    let (s0x, _) = seg_pt(fl.view().scene.unwrap(), 0);
    let step = deliver(
        &mut fl,
        Input::Drag {
            samples: vec![
                DragSample { phase: DragPhase::Begin, x: s2x, y: s2y, t_ms: 100.0 },
                DragSample { phase: DragPhase::Move, x: s0x, y: s2y, t_ms: 132.0 },
                DragSample { phase: DragPhase::End, x: s0x, y: s2y, t_ms: 148.0 },
            ],
        },
        &mut f,
    );
    assert!(matches!(step.send.as_slice(), [HostMessage::Action { id: 1, .. }]));
    ver += 1;
    fl.handle(tree(ver, &segmented_with_sibling(0, 20.0)), &mut f).unwrap();
    settle_loop(&mut fl, &mut f, 60);
    assert!(!fl.view().animating && opt_node_by_kind(fl.view().scene.unwrap(), "segment-lens").is_none());
    assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "segment-thumb"), node_by_kind(&cold_s0, "segment-thumb"), "segmented drag settled");
}

#[test]
fn slider_and_interactive_glass_button_full_pointer_lifecycles() {
    use crate::DragPhase;
    use onesim_protocol::PointerKind;
    let mut f = fonts();

    // ---- Slider ----
    let cold_sl = cold_scene(IosVersion::Ios27, Appearance::Light, &slider_with_sibling(50.0, 20.0), &mut f);
    let mut fl = swiftui();
    fl.handle(tree(1, &slider_with_sibling(50.0, 20.0)), &mut f).unwrap();
    let sl = node_by_kind(fl.view().scene.unwrap(), "slider").bounds;
    let cy = sl.y + sl.h * 0.5;
    fl.handle(pointer_ev(PointerKind::Down, sl.x + sl.w * 0.5, cy), &mut f).unwrap();
    for _ in 0..5 {
        fl.handle(tick(16.0), &mut f).unwrap();
    }
    assert!(node_by_kind(fl.view().scene.unwrap(), "slider-thumb").glass.is_some_and(|g| g.lens > 0.5));
    let step = deliver(&mut fl, pointer_ev(PointerKind::Up, sl.x + sl.w * 0.7, cy), &mut f);
    assert!(matches!(step.send.as_slice(), [HostMessage::TextInput { field: 1, .. }]));
    let cold_sl_70 = cold_scene(IosVersion::Ios27, Appearance::Light, &slider_with_sibling(70.0, 20.0), &mut f);
    fl.handle(tree(2, &slider_with_sibling(70.0, 20.0)), &mut f).unwrap();
    settle_loop(&mut fl, &mut f, 60);
    assert!(!fl.view().animating);
    assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "slider-thumb"), node_by_kind(&cold_sl_70, "slider-thumb"), "slider hold->up settled");

    // Drag + Cancel returns thumb to exact cold rest without TextInput on cancel.
    deliver(&mut fl, pointer_ev(PointerKind::Down, sl.x + sl.w * 0.7, cy), &mut f);
    deliver(
        &mut fl,
        Input::Drag {
            samples: vec![
                DragSample { phase: DragPhase::Begin, x: sl.x + sl.w * 0.7, y: cy, t_ms: 200.0 },
                DragSample { phase: DragPhase::Move, x: sl.x + sl.w * 0.5, y: cy, t_ms: 232.0 },
                DragSample { phase: DragPhase::Cancel, x: sl.x + sl.w * 0.5, y: cy, t_ms: 264.0 },
            ],
        },
        &mut f,
    );
    settle_loop(&mut fl, &mut f, 60);
    assert!(!fl.view().animating);
    assert_eq!(node_by_kind(fl.view().scene.unwrap(), "slider-thumb").glass, node_by_kind(&cold_sl, "slider-thumb").glass);

    // ---- Interactive .glassEffect Button ----
    let cold_btn = cold_scene(IosVersion::Ios27, Appearance::Light, &glass_button_with_sibling(20.0), &mut f);
    let mut fl = swiftui();
    fl.handle(tree(1, &glass_button_with_sibling(20.0)), &mut f).unwrap();
    let (bx, by) = node(fl.view().scene.unwrap(), "gb").bounds.center();

    // Hold 80ms -> 2pt jitter -> Up fires Action and settles back to cold rest.
    deliver(&mut fl, pointer_ev(PointerKind::Down, bx, by), &mut f);
    for _ in 0..5 {
        fl.handle(tick(16.0), &mut f).unwrap();
    }
    assert!(node(fl.view().scene.unwrap(), "gb#glass1").bounds.w > node(&cold_btn, "gb#glass1").bounds.w + 2.0);
    let step = deliver(&mut fl, pointer_ev(PointerKind::Up, bx + 2.0, by + 1.0), &mut f);
    assert!(matches!(step.send.as_slice(), [HostMessage::Action { id: 1, .. }]));
    settle_loop(&mut fl, &mut f, 80);
    assert!(!fl.view().animating);
    assert_node_matches_cold(node(fl.view().scene.unwrap(), "gb"), node(&cold_btn, "gb"), "glass button Up settled");
    assert_node_matches_cold(node(fl.view().scene.unwrap(), "gb#glass1"), node(&cold_btn, "gb#glass1"), "glass button wrapper Up settled");

    // Down -> drag away -> PointerKind::Cancel does not fire Action and settles cleanly.
    deliver(&mut fl, pointer_ev(PointerKind::Down, bx, by), &mut f);
    fl.handle(tick(32.0), &mut f).unwrap();
    let cancel_step = deliver(&mut fl, pointer_ev(PointerKind::Cancel, bx, by), &mut f);
    assert!(cancel_step.send.is_empty());
    settle_loop(&mut fl, &mut f, 80);
    assert!(!fl.view().animating);
    assert_node_matches_cold(node(fl.view().scene.unwrap(), "gb"), node(&cold_btn, "gb"), "glass button Cancel settled");
    assert_node_matches_cold(node(fl.view().scene.unwrap(), "gb#glass1"), node(&cold_btn, "gb#glass1"), "glass button wrapper Cancel settled");
}

#[test]
fn concurrent_token_zero_sibling_updates_do_not_restart_control_springs() {
    use onesim_protocol::PointerKind;
    type TreeBuilder = fn(bool, f64) -> String;
    let mut f = fonts();
    let cases: [(&str, TreeBuilder, &str); 3] = [
        ("toggle", |s, w| toggle_with_sibling(s, w), "knob"),
        ("tabbar", |s, w| tabbar_with_sibling(usize::from(s), w), "tabpill"),
        ("segmented", |s, w| segmented_with_sibling(usize::from(s), w), "segment-thumb"),
    ];
    for (name, build_fn, ctrl_kind) in cases {
        let mut fl = swiftui();
        fl.handle(tree(1, &build_fn(false, 20.0)), &mut f).unwrap();
        fl.handle(tree(2, &build_fn(true, 20.0)), &mut f).unwrap();
        let mut lifts = Vec::new();
        let mut ver = 2u64;
        for step_idx in 0..40 {
            let lens_node = match name {
                "tabbar" => opt_node_by_kind(fl.view().scene.unwrap(), "tablens"),
                "segmented" => opt_node_by_kind(fl.view().scene.unwrap(), "segment-lens"),
                _ => Some(node_by_kind(fl.view().scene.unwrap(), ctrl_kind)),
            };
            lifts.push(lens_node.and_then(|n| n.glass).map_or(0.0, |g| g.lens));
            fl.handle(tick(16.0), &mut f).unwrap();
            // Inject concurrent unrelated sibling update every frame (token == 0) simulating PhaseAnimator.
            ver += 1;
            fl.handle(tree(ver, &build_fn(true, 20.0 + ((step_idx % 8) as f64) * 3.0)), &mut f).unwrap();
        }
        assert_single_peak_lift(&lifts, 0.75, &format!("{name} with sibling ticks"));
        assert!(!fl.view().animating, "{name} should finish within 40 ticks despite sibling updates");
    }

    // Slider & interactive glass button under concurrent sibling updates during hold->release.
    for is_slider in [true, false] {
        let mut fl = swiftui();
        let json_for = |w: f64| if is_slider { slider_with_sibling(50.0, w) } else { glass_button_with_sibling(w) };
        fl.handle(tree(1, &json_for(20.0)), &mut f).unwrap();
        let pt = if is_slider {
            node_by_kind(fl.view().scene.unwrap(), "slider").bounds.center()
        } else {
            node(fl.view().scene.unwrap(), "gb").bounds.center()
        };
        fl.handle(pointer_ev(PointerKind::Down, pt.0, pt.1), &mut f).unwrap();
        let mut ver = 1u64;
        for step_idx in 0..6 {
            fl.handle(tick(16.0), &mut f).unwrap();
            ver += 1;
            fl.handle(tree(ver, &json_for(24.0 + f64::from(step_idx) * 2.0)), &mut f).unwrap();
        }
        deliver(&mut fl, pointer_ev(PointerKind::Up, pt.0, pt.1), &mut f);
        for step_idx in 0..60 {
            fl.handle(tick(16.0), &mut f).unwrap();
            ver += 1;
            fl.handle(tree(ver, &json_for(40.0 + f64::from(step_idx % 5) * 2.0)), &mut f).unwrap();
            if !fl.view().animating {
                break;
            }
        }
        assert!(!fl.view().animating, "visual spring (slider={is_slider}) must settle despite sibling updates");
    }
}

#[test]
fn mid_flight_interruption_continuity_at_32_80_144ms() {
    use crate::DragPhase;
    use onesim_protocol::PointerKind;
    let mut f = fonts();
    let cold_off = cold_scene(IosVersion::Ios27, Appearance::Light, &toggle_with_sibling(false, 20.0), &mut f);
    let cold_t1 = cold_scene(IosVersion::Ios27, Appearance::Light, &tabbar_with_sibling(1, 40.0), &mut f);
    let cold_s1 = cold_scene(IosVersion::Ios27, Appearance::Light, &segmented_with_sibling(1, 20.0), &mut f);
    let cold_sl = cold_scene(IosVersion::Ios27, Appearance::Light, &slider_with_sibling(80.0, 20.0), &mut f);
    let cold_btn = cold_scene(IosVersion::Ios27, Appearance::Light, &glass_button_with_sibling(20.0), &mut f);

    for &t_int_ms in &[32.0_f64, 80.0_f64, 144.0_f64] {
        // 1. Toggle OFF -> ON -> OFF at t_int_ms.
        let mut fl = swiftui();
        fl.handle(tree(1, &toggle_with_sibling(false, 20.0)), &mut f).unwrap();
        fl.handle(tree(2, &toggle_with_sibling(true, 20.0)), &mut f).unwrap();
        fl.handle(tick(t_int_ms), &mut f).unwrap();
        let before = node_by_kind(fl.view().scene.unwrap(), "knob").bounds;
        let lift_before = node_by_kind(fl.view().scene.unwrap(), "knob").glass.map_or(0.0, |g| g.lens);
        fl.handle(tree(3, &toggle_with_sibling(false, 20.0)), &mut f).unwrap();
        let at_rev = node_by_kind(fl.view().scene.unwrap(), "knob").bounds;
        let lift_after = node_by_kind(fl.view().scene.unwrap(), "knob").glass.map_or(0.0, |g| g.lens);
        assert!((at_rev.center().0 - before.center().0).abs() < 6.0, "toggle t={t_int_ms}: cx jumped {:?} -> {:?}", before, at_rev);
        assert!(at_rev.w < 50.0, "toggle t={t_int_ms}: double-inflated {:?}", at_rev);
        assert!(lift_after >= lift_before - 0.05, "toggle t={t_int_ms}: lift dipped {lift_before} -> {lift_after}");
        settle_loop(&mut fl, &mut f, 60);
        assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "knob"), node_by_kind(&cold_off, "knob"), "toggle interrupted");

        // 2. TabBar Tab 0 -> Tab 2 redirected at t_int_ms to Tab 1.
        let mut fl = swiftui();
        fl.handle(tree(1, &tabbar_with_sibling(0, 40.0)), &mut f).unwrap();
        fl.handle(tree(2, &tabbar_with_sibling(2, 40.0)), &mut f).unwrap();
        fl.handle(tick(t_int_ms), &mut f).unwrap();
        let before = node_by_kind(fl.view().scene.unwrap(), "tabpill").bounds;
        fl.handle(tree(3, &tabbar_with_sibling(1, 40.0)), &mut f).unwrap();
        let after = node_by_kind(fl.view().scene.unwrap(), "tabpill").bounds;
        assert!((after.center().0 - before.center().0).abs() < 12.0, "tabbar t={t_int_ms}: jumped");
        if let Some(lens) = opt_node_by_kind(fl.view().scene.unwrap(), "tablens") {
            let max_single_w = (before.w + 12.0) * 1.14 + 1.0;
            assert!(lens.bounds.w < max_single_w, "tablens double-inflated ({} >= {max_single_w}): {:?}", lens.bounds.w, lens.bounds);
        }
        settle_loop(&mut fl, &mut f, 60);
        assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "tabpill"), node_by_kind(&cold_t1, "tabpill"), "tabbar interrupted");

        // 3. Segmented Wave -> Pulse redirected at t_int_ms to Orbit.
        let mut fl = swiftui();
        fl.handle(tree(1, &segmented_with_sibling(0, 20.0)), &mut f).unwrap();
        fl.handle(tree(2, &segmented_with_sibling(2, 20.0)), &mut f).unwrap();
        fl.handle(tick(t_int_ms), &mut f).unwrap();
        let before = node_by_kind(fl.view().scene.unwrap(), "segment-thumb").bounds;
        fl.handle(tree(3, &segmented_with_sibling(1, 20.0)), &mut f).unwrap();
        let after = node_by_kind(fl.view().scene.unwrap(), "segment-thumb").bounds;
        assert!((after.center().0 - before.center().0).abs() < 12.0, "segmented t={t_int_ms}: jumped");
        settle_loop(&mut fl, &mut f, 60);
        assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "segment-thumb"), node_by_kind(&cold_s1, "segment-thumb"), "segmented interrupted");

        // 4. Interactive glass button double-tap mid-flight at t_int_ms.
        let mut fl = swiftui();
        fl.handle(tree(1, &glass_button_with_sibling(20.0)), &mut f).unwrap();
        let (bx, by) = node(fl.view().scene.unwrap(), "gb").bounds.center();
        fl.handle(pointer_ev(PointerKind::Click, bx, by), &mut f).unwrap();
        fl.handle(tick(t_int_ms), &mut f).unwrap();
        deliver(&mut fl, pointer_ev(PointerKind::Down, bx, by), &mut f);
        fl.handle(tick(32.0), &mut f).unwrap();
        let peak_w = node(fl.view().scene.unwrap(), "gb").bounds.w;
        assert!(peak_w <= cold_btn.nodes.iter().find(|n| n.id == "gb").unwrap().bounds.w * 1.15, "glass btn compounded: {peak_w}");
        deliver(&mut fl, pointer_ev(PointerKind::Up, bx, by), &mut f);
        settle_loop(&mut fl, &mut f, 80);
        assert_node_matches_cold(node(fl.view().scene.unwrap(), "gb"), node(&cold_btn, "gb"), "glass btn interrupted");

        // 5. Slider rapid drag re-grab at t_int_ms after first release.
        let mut fl = swiftui();
        fl.handle(tree(1, &slider_with_sibling(20.0, 20.0)), &mut f).unwrap();
        let sl = node_by_kind(fl.view().scene.unwrap(), "slider").bounds;
        let cy = sl.y + sl.h * 0.5;
        fl.handle(
            Input::Drag {
                samples: vec![
                    DragSample { phase: DragPhase::Begin, x: sl.x + sl.w * 0.2, y: cy, t_ms: 0.0 },
                    DragSample { phase: DragPhase::Move, x: sl.x + sl.w * 0.6, y: cy, t_ms: 16.0 },
                    DragSample { phase: DragPhase::End, x: sl.x + sl.w * 0.6, y: cy, t_ms: 32.0 },
                ],
            },
            &mut f,
        ).unwrap();
        fl.handle(tree(2, &slider_with_sibling(60.0, 20.0)), &mut f).unwrap();
        fl.handle(tick(t_int_ms), &mut f).unwrap();
        deliver(
            &mut fl,
            Input::Drag {
                samples: vec![
                    DragSample { phase: DragPhase::Begin, x: sl.x + sl.w * 0.6, y: cy, t_ms: 200.0 },
                    DragSample { phase: DragPhase::Move, x: sl.x + sl.w * 0.8, y: cy, t_ms: 232.0 },
                ],
            },
            &mut f,
        );
        fl.handle(tree(3, &slider_with_sibling(80.0, 20.0)), &mut f).unwrap();
        fl.handle(tick(16.0), &mut f).unwrap();
        let thumb_w = node_by_kind(fl.view().scene.unwrap(), "slider-thumb").bounds.w;
        assert!(thumb_w < 56.0, "slider t={t_int_ms}: double-inflated {thumb_w}");
        deliver(
            &mut fl,
            Input::Drag { samples: vec![DragSample { phase: DragPhase::End, x: sl.x + sl.w * 0.8, y: cy, t_ms: 264.0 }] },
            &mut f,
        );
        fl.handle(tree(4, &slider_with_sibling(80.0, 20.0)), &mut f).unwrap();
        settle_loop(&mut fl, &mut f, 60);
        assert!(!fl.view().animating);
        assert_node_matches_cold(node_by_kind(fl.view().scene.unwrap(), "slider-thumb"), node_by_kind(&cold_sl, "slider-thumb"), "slider re-grab settled");
    }
}

#[test]
fn rendered_control_transitions_have_no_dark_halo_or_pop_glitches() {
    use onesim_protocol::PointerKind;
    type TreeBuilder = fn(bool, f64) -> String;
    let mut f = fonts();
    let cases: [(&str, TreeBuilder, &str, bool); 4] = [
        ("toggle-light-on", |s, w| toggle_with_sibling(s, w), "switch", false),
        ("toggle-dark-off", |s, w| toggle_with_sibling(!s, w), "switch", true),
        ("tabbar-light", |s, w| tabbar_with_sibling(usize::from(s), w), "tabbar", false),
        ("segmented-light", |s, w| segmented_with_sibling(usize::from(s), w), "segmented", false),
    ];

    for (name, build_fn, box_kind, dark) in cases {
        let app = if dark { Appearance::Dark } else { Appearance::Light };
        let cold0 = cold_scene(IosVersion::Ios27, app, &build_fn(false, 20.0), &mut f);
        let cold1 = cold_scene(IosVersion::Ios27, app, &build_fn(true, 20.0), &mut f);
        let crop_box = node_by_kind(&cold0, box_kind).bounds;

        let (_, _, ref0) = render_crop_rgba(&cold0, &mut f, crop_box, 12.0, 2.0);
        let (_, _, ref1) = render_crop_rgba(&cold1, &mut f, crop_box, 12.0, 2.0);
        let (r0_d45, _, r0_min) = crop_dark_stats(&ref0);
        let (r1_d45, _, r1_min) = crop_dark_stats(&ref1);
        let max_rest_d45 = r0_d45.max(r1_d45);
        let min_rest_luma = r0_min.min(r1_min);

        let mut fl = FrameLoop::new(Framework::SwiftUi, Environment { appearance: app, ios: IosVersion::Ios27, ..env() });
        fl.handle(tree(1, &build_fn(false, 20.0)), &mut f).unwrap();
        let target_pt = match box_kind {
            "tabbar" => node(fl.view().scene.unwrap(), "tv#tab-1").bounds.center(),
            "segmented" => node(fl.view().scene.unwrap(), "seg#seg1").bounds.center(),
            _ => crop_box.center(),
        };
        fl.handle(pointer_ev(PointerKind::Down, target_pt.0, target_pt.1), &mut f).unwrap();
        for _ in 0..3 {
            fl.handle(tick(16.0), &mut f).unwrap();
        }
        deliver(&mut fl, pointer_ev(PointerKind::Up, target_pt.0, target_pt.1), &mut f);
        fl.handle(tree(2, &build_fn(true, 20.0)), &mut f).unwrap();

        let mut frames = Vec::with_capacity(26);
        frames.push(render_crop_rgba(fl.view().scene.unwrap(), &mut f, crop_box, 12.0, 2.0).2);
        for _ in 0..24 {
            fl.handle(tick(16.0), &mut f).unwrap();
            frames.push(render_crop_rgba(fl.view().scene.unwrap(), &mut f, crop_box, 12.0, 2.0).2);
        }
        settle_loop(&mut fl, &mut f, 40);
        frames.push(render_crop_rgba(fl.view().scene.unwrap(), &mut f, crop_box, 12.0, 2.0).2);

        // Dark halo invariant on Light mode controls.
        if !dark {
            for (fi, fr) in frames.iter().enumerate() {
                let (d45, d80, min_l) = crop_dark_stats(fr);
                assert!(
                    d45 <= max_rest_d45 + 1.0,
                    "{name} frame {fi}: dark<45% spiked to {d45:.2}% (rest max {max_rest_d45:.2}%)"
                );
                if min_rest_luma >= 100 {
                    assert!(min_l >= min_rest_luma - 35, "{name} frame {fi}: min_luma dropped to {min_l} (rest {min_rest_luma})");
                    assert!(d80 <= 1.5, "{name} frame {fi}: dark<80%={d80:.2}%");
                }
            }
        }

        // Late-tail single-frame pop invariant.
        let diffs: Vec<(f64, f64)> = frames.windows(2).map(|w| crop_diff_stats(&w[0], &w[1], 16)).collect();
        let peak_i = diffs.iter().enumerate().max_by(|a, b| a.1 .1.total_cmp(&b.1 .1)).unwrap().0;
        let mut quiet_run = 0usize;
        for i in (peak_i + 1)..diffs.len() {
            if diffs[i - 1].0 < 1.2 {
                quiet_run += 1;
            } else {
                quiet_run = 0;
            }
            if quiet_run >= 2 {
                let ceiling = 1.8_f64.max(3.0 * diffs[i - 1].0.max(diffs[i - 2].0).max(0.2));
                assert!(diffs[i].0 <= ceiling, "{name}: late-tail pop at diff[{i}]={:.2}% > {ceiling:.2}%: {diffs:?}", diffs[i].0);
            }
        }

        // Cold rest pixel parity.
        let (rest_pct, _) = crop_diff_stats(frames.last().unwrap(), &ref1, 8);
        assert!(rest_pct <= 0.1, "{name}: settled crop diverges from cold rest by {rest_pct:.3}%");
    }
}
