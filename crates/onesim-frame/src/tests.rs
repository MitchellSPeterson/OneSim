//! Scripted exchanges: feed inputs, check what the loop sends and shows.

// Most steps here are read through `view()`; the Drivers are the ones that must use them.
#![allow(unused_must_use)]

use super::*;
use onesim_render::{Glyph, DEFAULT_ANDROID_DEVICE, DEFAULT_DEVICE};
use std::cell::RefCell;

fn fonts() -> Fonts {
    Fonts::with_fallback(true)
}

fn env() -> Environment {
    Environment::for_device(*device(DEFAULT_DEVICE).unwrap())
}

fn swiftui() -> FrameLoop {
    FrameLoop::new(Framework::SwiftUi, env())
}

fn tree(version: u64, root: &str) -> Input {
    let message = serde_json::from_str(&format!(r#"{{"type":"tree","version":{version},"root":{root}}}"#)).expect("tree JSON");
    Input::Guest { message }
}

const TEXT: &str = r#"{"kind":"text","id":"t","text":"Hello"}"#;

fn env_change(f: impl FnOnce(&mut EnvChange)) -> Input {
    let mut change = EnvChange::default();
    f(&mut change);
    Input::Env { change }
}

fn node<'a>(scene: &'a Scene, id: &str) -> &'a onesim_render::Node {
    scene.nodes.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no node {id}"))
}

#[test]
fn nothing_shows_before_the_first_tree() {
    let mut fl = swiftui();
    let mut f = fonts();
    assert!(fl.view().scene.is_none() && fl.view().tree.is_none());
    assert!(!fl.refresh(&mut f), "nothing to lay out");
    assert!(fl.rn_layout().is_none());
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
    fl.parts().clock.clock_ms += onesim_render::live::SPINNER_STEP_MS;
    assert!(fl.refresh(&mut f), "the clock moved the spinner without a layout");
    assert_ne!(spinner_step(fl.view().scene.unwrap()), first);
    assert!(!fl.refresh(&mut f), "same clock: nothing to redraw");
    // Refreshing ends: the live pass stops.
    fl.handle(tree(2, &REFRESHING.replace("\"refreshing\":true", "\"refreshing\":false")), &mut f).unwrap();
    assert!(!fl.view().animating);
}

const RN_TREE: &str = r#"{"kind":"rn","id":"1","component":"RootView","props":{},"children":[
    {"kind":"rn","id":"2","component":"RCTView","props":{"flex":1,"paddingTop":100},"children":[
      {"kind":"rn","id":"3","component":"RCTView","props":{"height":60,"backgroundColor":4278222079},"children":[]}]}]}"#;

fn rn_frames(m: HostMessage) -> serde_json::Value {
    serde_json::to_value(m).unwrap()["frames"].clone()
}

#[test]
fn react_native_layout_frames_come_from_the_laid_out_scene_and_restart_with_the_guest() {
    let mut fl = FrameLoop::new(Framework::ReactNative, env());
    let mut f = fonts();
    fl.handle(tree(7, RN_TREE), &mut f).unwrap();
    assert_eq!(rn_frames(fl.rn_layout().unwrap())["3"][3].as_f64(), Some(60.0));
    assert!(fl.rn_layout().is_none(), "nothing changed since");
    // Mid-animation, the guest still hears the final frame.
    fl.handle(tree(8, &RN_TREE.replace("\"height\":60", "\"height\":90")), &mut f).unwrap();
    assert_eq!(rn_frames(fl.rn_layout().unwrap())["3"][3].as_f64(), Some(90.0));
    // A restarted guest knows no frames: all of them again.
    let step = fl.handle(Input::Guest { message: GuestMessage::Hello { protocol: 1 } }, &mut f).unwrap();
    assert!(matches!(step.unhandled[..], [GuestMessage::Hello { .. }]), "the Driver still sees hello");
    assert_eq!(rn_frames(fl.rn_layout().unwrap())["3"][3].as_f64(), Some(90.0));
    fl.handle(Input::GuestRestarted, &mut f).unwrap();
    assert!(fl.rn_layout().is_some());
}

#[test]
fn react_native_always_runs_the_live_pass_and_ignores_text_focus_rules() {
    let mut fl = FrameLoop::new(Framework::ReactNative, env());
    fl.parts().inter.focus = Some("gone".into());
    fl.handle(tree(1, RN_TREE), &mut fonts()).unwrap();
    assert_eq!(fl.view().focus, Some("gone"), "React Native moves focus with its own requests");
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
struct Cell(RefCell<(FrameLoop, Fonts)>);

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
