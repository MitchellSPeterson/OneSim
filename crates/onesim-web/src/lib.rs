//! In-process twin of `onesim-runtime` for the browser (docs/web.md).
//!
//! Same C ABI (docs/protocol.md section C), but `submit_tree` updates an in-process scene
//! instead of writing JSON lines, and `run` returns at once: the browser is the event loop.
//! JS drives it through the `simcore_web_*` exports. Input, ticks and settle rounds go through the same Frame Loop as the
//! native host (`onesim-frame`); what it sends reaches the guest through its callbacks or imports.

mod abi;
mod render_out;
mod rn;
mod state;
mod web_exports;

pub use abi::*;
pub use render_out::*;
pub use rn::*;
pub use state::{ActionCb, EnvCb, GestureCb, LayoutCb, TextCb, WakeCb};
pub use web_exports::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{with, with_frame, STATE};
    use onesim_protocol::IosVersion;
    use std::cell::RefCell;
    use std::ffi::{c_char, c_void};

    const TREE: &str = r#"{"kind":"vstack","id":"0","spacing":16.0,"alignment":"center","children":[
        {"kind":"text","id":"0.0","text":"Count: 0"},
        {"kind":"button","id":"0.1","action":1,"label":{"kind":"text","id":"0.1.l","text":"Increment"}}]}"#;

    thread_local!(static HITS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) });
    unsafe extern "C" fn on_action(_: *mut c_void, id: u64) {
        HITS.with(|h| h.borrow_mut().push(id));
    }

    thread_local!(static ENV_LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) });
    unsafe extern "C" fn on_env(_: *mut c_void, _: *const c_char, _: f64, _: f64) {}
    unsafe extern "C" fn on_layout(_: *mut c_void, line: *const c_char) {
        ENV_LINES.with(|lines| lines.borrow_mut().push(std::ffi::CStr::from_ptr(line).to_string_lossy().into_owned()));
    }

    #[test]
    fn display_scale_and_dynamic_type_updates_reach_guest() {
        ENV_LINES.with(|lines| lines.borrow_mut().clear());
        simcore_runtime_set_callbacks(std::ptr::null_mut(), None, Some(on_env));
        simcore_runtime_set_layout_callback(Some(on_layout));
        assert_eq!(simcore_web_set_dynamic_type(11), 0);
        assert_eq!(simcore_web_set_dark(1), 0);
        assert_eq!(simcore_web_set_dynamic_type(3), 0);
        simcore_web_set_scale(2.0);
        ENV_LINES.with(|lines| {
            let updates: Vec<_> = lines.borrow().iter().map(|line| {
                let value: serde_json::Value = serde_json::from_str(line).unwrap();
                (value["dynamicTypeSize"].as_str().unwrap().to_owned(), value["displayScale"].as_f64().unwrap())
            }).collect();
            assert_eq!(updates, [("accessibility5".into(), 3.0), ("accessibility5".into(), 3.0), ("large".into(), 3.0), ("large".into(), 2.0)]);
        });
    }

    #[test]
    fn submit_renders_and_click_dispatches() {
        simcore_runtime_set_callbacks(std::ptr::null_mut(), Some(on_action), None);
        assert_eq!(unsafe { simcore_submit_tree(TREE.as_ptr(), TREE.len(), 1) }, 0);
        assert_eq!(unsafe { simcore_submit_tree(TREE.as_ptr(), TREE.len(), 1) }, 1, "version must increase");
        let version = simcore_web_frame_version();
        assert_eq!(simcore_web_inspect(), 0, "layout is already available");
        assert!(with(|s| s.fb.is_empty()), "inspection does not rasterize");
        assert_eq!((simcore_web_fb_width(), simcore_web_fb_height()), (1206, 2622));
        assert_eq!(simcore_web_fb_len(), 1206 * 2622 * 4);
        assert_eq!(simcore_web_frame_version(), version, "reading pixels does not invalidate the frame");
        assert_eq!(simcore_web_pointer(2, 1.0, 1.0), 0, "miss");
        let (x, y) = STATE.with(|s| {
            let s = s.borrow();
            let b = s.scene().unwrap().nodes.iter().find(|n| n.action == Some(1)).unwrap().bounds;
            (b.x + b.w / 2.0, b.y + b.h / 2.0)
        });
        assert_eq!(simcore_web_pointer(2, x, y), 1);
        assert_eq!(HITS.with(|h| h.borrow().clone()), vec![1]);
    }

    #[test]
    fn display_list_mode() {
        use onesim_render::display::DisplayList;
        let dl = || {
            let b = unsafe { std::slice::from_raw_parts(simcore_web_dl_ptr(), simcore_web_dl_len()) };
            DisplayList::decode(b).expect("decodes")
        };
        simcore_runtime_set_callbacks(std::ptr::null_mut(), Some(on_action), None);
        assert_eq!(unsafe { simcore_submit_tree(TREE.as_ptr(), TREE.len(), 1) }, 0);
        let cpu = with_frame(|s| s.fb.clone());
        assert!(!cpu.is_empty());
        assert_eq!(simcore_web_set_output(2), 1);
        assert_eq!(simcore_web_set_output(1), 0);
        assert_eq!(simcore_web_fb_len(), 0, "no pixels in display-list mode");
        let first = dl();
        assert_eq!((first.width, first.height), (1206, 2622));
        assert!(!first.ops.is_empty() && !first.added.is_empty(), "text sprites are sent");
        // A redraw (scale change back and forth) reuses the cached resources.
        simcore_web_set_scale(3.0);
        let again = dl();
        assert!(again.added.is_empty(), "resources are not re-sent: {}", again.added.len());
        // A size query can build a list without consuming it. Its resource changes must survive.
        simcore_web_set_scale(2.0);
        assert!(simcore_web_dl_len() > 0);
        simcore_web_set_scale(2.0); // the same frame again: nothing new by itself
        assert!(!dl().added.is_empty(), "the unread frame's resources are carried over");
        simcore_web_set_scale(3.0);
        let _ = dl();
        // Reset (new consumer): everything used is sent again.
        assert_eq!(simcore_web_set_output(1), 0);
        let reset = dl();
        assert_eq!(reset.added.len(), first.added.len());
        // Back to CPU: byte-identical pixels to before, and the list is gone.
        assert_eq!(simcore_web_set_output(0), 0);
        assert_eq!(simcore_web_dl_len(), 0);
        assert!(with(|s| s.fb == cpu), "CPU output unchanged");
    }

    /// Fixtures for the browser presenter test (`web/test/presenter.mjs`): for a few showcase trees, the same frame as
    /// a display list (`NAME.dl`) and as CPU pixels (`NAME.rgba`), plus `manifest.json`. Only runs when
    /// `SIMCORE_WEB_FIXTURE_DIR` is set (the test script does that).
    #[test]
    fn write_browser_fixtures() {
        let Ok(dir) = std::env::var("SIMCORE_WEB_FIXTURE_DIR") else { return };
        std::fs::create_dir_all(&dir).unwrap();
        const SHOWCASE: [(&str, &str); 2] = [
            ("home", include_str!("../../onesim-render/tests/data/home.json")),
            ("controls", include_str!("../../onesim-render/tests/data/controls.json")),
        ];
        let tabs = r#"[{"title":"Home","systemImage":"house","action":1},{"title":"Counter","action":2},{"title":"Settings","systemImage":"gearshape","badge":"3","action":3}]"#;
        let mut trees: Vec<(String, String)> = SHOWCASE.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
        trees.push(("home-tabbar".into(), format!(r#"{{"kind":"tabview","id":"tabs","selected":0,"tabs":{tabs},"content":{}}}"#, SHOWCASE[0].1)));
        trees.push(("home-compact".into(), SHOWCASE[0].1.into()));
        let mut manifest = vec![];
        for (version, (name, tree)) in trees.iter().enumerate() {
            if name == "home-compact" {
                simcore_web_set_viewport(320.0, 568.0);
                simcore_web_set_scale(2.0);
            }
            for out in [0, 1] {
                // The same tree again, as a newer version (it is drawn once per output).
                let v = version as u64 * 2 + out as u64 + 1;
                assert_eq!(unsafe { simcore_submit_tree(tree.as_ptr(), tree.len(), v) }, 0, "{name}");
                // Switching resets the builder and redraws: the list carries every resource it uses.
                assert_eq!(simcore_web_set_output(out), 0);
                let (ptr, len) = if out == 1 { (simcore_web_dl_ptr(), simcore_web_dl_len()) } else { (simcore_web_fb_ptr(), simcore_web_fb_len()) };
                let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
                std::fs::write(format!("{dir}/{name}.{}", if out == 1 { "dl" } else { "rgba" }), bytes).unwrap();
            }
            manifest.push(serde_json::json!({"name": name, "width": simcore_web_fb_width(), "height": simcore_web_fb_height()}));
        }
        std::fs::write(format!("{dir}/manifest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
    }

    #[test]
    fn find_inspect_and_scroll() {
        simcore_runtime_set_callbacks(std::ptr::null_mut(), Some(on_action), None);
        assert_eq!(unsafe { simcore_submit_tree(TREE.as_ptr(), TREE.len(), 1) }, 0);
        let buf = |t: &str| unsafe { std::slice::from_raw_parts_mut(simcore_web_buf(t.len()), t.len()) }.copy_from_slice(t.as_bytes());
        buf("Increment");
        assert_eq!(simcore_web_find(9), 0);
        let (x, y) = with(|s| (f64::from_le_bytes(s.buf[..8].try_into().unwrap()), f64::from_le_bytes(s.buf[8..16].try_into().unwrap())));
        assert_eq!(simcore_web_pointer(2, x, y), 1);
        buf("Nope");
        assert_eq!(simcore_web_find(4), 1);
        assert_eq!(simcore_web_inspect(), 0);
        assert!(with(|s| String::from_utf8_lossy(&s.buf).contains("Increment")));
        assert_eq!(simcore_web_scroll(200.0, 400.0, 0.0, 50.0), 0, "nothing scrollable");
        buf("hi");
        assert_eq!(simcore_web_key(0, 2), -1, "no focus");
        assert_eq!(simcore_web_key(2, 2), -1, "no focus for a person either");
        assert_eq!(simcore_web_key(9, 2), -2, "unknown kind");
        buf("tab");
        assert_eq!(simcore_web_key(1, 3), -2, "a Compose key on SwiftUI");
        assert_eq!(simcore_web_hide_keyboard(), 0, "no keyboard to hide");
    }

    #[test]
    fn react_native_mode_relays_trees_and_touches() {
        let buf = |t: &str| unsafe { std::slice::from_raw_parts_mut(simcore_web_buf(t.len()), t.len()) }.copy_from_slice(t.as_bytes());
        let outbox = || {
            let n = simcore_web_rn_outbox();
            let v: Vec<serde_json::Value> = with(|s| serde_json::from_slice(&s.buf).unwrap());
            assert_eq!(v.len() as i32, n);
            v
        };
        assert_eq!(simcore_web_rn_init(402.0, 874.0, 1.0, 0, 0), 0);
        let tree = r#"{"type":"tree","version":7,"root":{"kind":"rn","id":"1","component":"RootView","props":{},"children":[
            {"kind":"rn","id":"2","component":"RCTView","props":{"flex":1,"paddingTop":100},"children":[
              {"kind":"rn","id":"3","component":"RCTView","props":{"height":60,"backgroundColor":4278222079},"children":[]}]}]}}"#;
        let v0 = simcore_web_frame_version();
        buf(tree);
        assert_eq!(simcore_web_rn_receive(tree.len()), 1, "a tree draws");
        assert_eq!(simcore_web_frame_version(), v0.wrapping_add(1), "a single RN tree should only lay out once");
        assert_eq!(simcore_web_fb_width(), 402);
        let first = outbox();
        assert_eq!(first.len(), 1);
        assert_eq!((first[0]["type"].as_str(), first[0]["frames"]["3"][3].as_f64()), (Some("layout"), Some(60.0)));
        assert!(outbox().is_empty(), "drained");
        // A tap on the tagged view is a touch start + end for the guest, not a Swift callback.
        assert_eq!(simcore_web_pointer(2, 200.0, 130.0), 1);
        let touches: Vec<_> = outbox().iter().map(|m| (m["type"].clone(), m["phase"].clone(), m["tag"].clone())).collect();
        assert_eq!(touches, vec![("touch".into(), "start".into(), 3.into()), ("touch".into(), "end".into(), 3.into())]);
        // The same tree version again is stale; a bad message is reported.
        buf(tree);
        assert_eq!(simcore_web_rn_receive(tree.len()), -1);
        buf("{}");
        assert_eq!(simcore_web_rn_receive(2), -1);
        assert!(with(|s| String::from_utf8_lossy(&s.buf).contains("bad guest message")));
        // A restarted guest (hello) gets every frame again with its first tree.
        buf(r#"{"type":"hello","protocol":1}"#);
        assert_eq!(simcore_web_rn_receive(29), 0);
        let again = tree.replace(r#""version":7"#, r#""version":8"#);
        buf(&again);
        assert_eq!(simcore_web_rn_receive(again.len()), 1);
        assert_eq!(outbox()[0]["frames"]["3"][3].as_f64(), Some(60.0), "layout resent after a restart");
        // Environment changes go to the guest.
        assert_eq!(simcore_web_set_dark(1), 0);
        assert_eq!(outbox()[0]["type"], "environment");
    }

    #[test]
    fn a_swiftui_refresh_spinner_turns_with_the_browser_clock() {
        let list = r#"{"kind":"list","id":"list","style":"plain","sections":[{"rows":[{"kind":"text","id":"row","text":"Row"}]}],
            "modifiers":[{"scrollRefresh":{"action":7,"refreshing":true}}]}"#;
        assert_eq!(unsafe { simcore_submit_tree(list.as_ptr(), list.len(), 1) }, 0);
        let before = simcore_web_frame_version();
        assert_eq!(simcore_web_tick(onesim_render::live::SPINNER_STEP_MS), 1, "the spinner keeps the page ticking");
        assert_ne!(simcore_web_frame_version(), before, "and redraws without a new tree");
    }

    #[test]
    fn layout_diagnostics_reach_the_page_once() {
        let image = r#"{"kind":"image","id":"i","systemName":"no.such.symbol.xyz"}"#;
        for version in [1, 2] {
            assert_eq!(unsafe { simcore_submit_tree(image.as_ptr(), image.len(), version) }, 0);
        }
        assert_eq!(simcore_web_take_diagnostics(), 1);
        let lines: Vec<String> = with(|s| serde_json::from_slice(&s.buf).unwrap());
        assert!(lines[0].contains("no.such.symbol.xyz"), "{lines:?}");
        assert_eq!(simcore_web_take_diagnostics(), 0, "taken");
    }

    #[test]
    fn an_environment_change_before_any_guest_is_kept_for_the_launch() {
        assert_eq!(simcore_web_set_dynamic_type(11), 0, "no guest registered yet: nothing to tell, nothing held");
        assert_eq!(simcore_web_set_dark(1), 0);
        let env = with(|s| s.env());
        assert_eq!((env.dynamic_type, env.appearance), (onesim_protocol::DynamicTypeSize::Accessibility5, onesim_protocol::Appearance::Dark));
        assert!(with(|s| s.frame.view().awaiting.is_none()));
    }

    #[test]
    fn changing_ios_redraws_the_loaded_scene() {
        assert_eq!(simcore_web_set_ios(0), 0);
        assert_eq!(unsafe { simcore_submit_tree(TREE.as_ptr(), TREE.len(), 1) }, 0);
        let rendered_ios = || with(|s| s.scene().unwrap().ios);
        assert_eq!(rendered_ios(), IosVersion::Ios26);
        let before = with_frame(|s| s.fb.clone());
        let ptr = simcore_web_fb_ptr();

        assert_eq!(simcore_web_set_ios(1), 0);
        assert_eq!(rendered_ios(), IosVersion::Ios27);
        assert!(with_frame(|s| s.fb != before), "framebuffer should redraw with the new iOS look");
        assert_eq!(simcore_web_fb_ptr(), ptr, "same-size redraw reuses the framebuffer");
    }

    #[test]
    fn scratch_buffer_submit_and_android_device_metadata() {
        assert_eq!(simcore_web_devices(), 0);
        let devs: serde_json::Value = with(|s| serde_json::from_slice(&s.buf).unwrap());
        let pixel = devs.as_array().unwrap().iter().find(|d| d["name"] == "pixel-10a").unwrap();
        assert_eq!(pixel["android"], true);
        assert!(pixel["safeTop"].as_f64().unwrap() > 50.0);
        assert!(pixel["safeBottom"].as_f64().unwrap() > 20.0);
        assert_eq!(pixel["cornerRadius"], 34.0);
        let iphone = devs.as_array().unwrap().iter().find(|d| d["name"] == "iphone-18-pro").unwrap();
        assert_eq!(iphone["cornerRadius"], 62.0);

        let put = |t: &str| {
            let p = simcore_web_buf(t.len());
            unsafe { std::slice::from_raw_parts_mut(p, t.len()) }.copy_from_slice(t.as_bytes());
            t.len()
        };
        let name_len = put("pixel-10a");
        assert_eq!(simcore_web_set_device(name_len), 0);
        let tree = r#"{"kind":"compose","id":"root","component":"Box","props":{},"children":[{"kind":"compose","id":"root/0","component":"Text","props":{"text":"Hello Compose"}}]}"#;
        let len = put(tree);
        assert_eq!(simcore_web_submit_tree(len, 1.0), 0);
        assert_eq!(simcore_web_inspect(), 0);
        assert!(with(|s| String::from_utf8_lossy(&s.buf).contains("Hello Compose")));

        // Vertical scroll on a Compose scroll container updates the framebuffer.
        let scroll_tree = r#"{"kind":"compose","id":"root","component":"Column","props":{"modifier":[{"fillMaxWidth":1.0},{"fillMaxHeight":1.0},{"scroll":true}]},"children":[
            {"kind":"compose","id":"root/0","component":"Box","props":{"modifier":[{"fillMaxWidth":1.0},{"height":600},{"background":{"color":[1,0,0,1]}}]}},
            {"kind":"compose","id":"root/1","component":"Box","props":{"modifier":[{"fillMaxWidth":1.0},{"height":600},{"background":{"color":[0,0,1,1]}}]}}]}"#;
        let slen = put(scroll_tree);
        assert_eq!(simcore_web_submit_tree(slen, 2.0), 0);
        let before = with_frame(|s| s.fb.clone());
        assert_eq!(simcore_web_scroll(200.0, 400.0, 0.0, 200.0), 1);
        assert!(with_frame(|s| s.fb != before), "compose scroll should redraw scrolled pixels");
    }

    #[test]
    fn scrolling_reports_visual_effect_geometry_without_a_guest_submit() {
        thread_local! { static FRAMES: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) }; }
        unsafe extern "C" fn capture(_: *mut c_void, line: *const c_char) {
            let bytes = unsafe { std::ffi::CStr::from_ptr(line) }.to_bytes();
            let value: serde_json::Value = serde_json::from_slice(bytes).unwrap();
            if let Some(y) = value["frames"]["effect"][1].as_f64() {
                FRAMES.with(|frames| frames.borrow_mut().push(y));
            }
        }

        let _ = simcore_web_init(200.0, 300.0, 1.0, 0);
        simcore_runtime_set_layout_callback(Some(capture));
        let tree = r#"{"kind":"scroll","id":"scroll","child":{
            "kind":"visualEffect","id":"effect","frame":[0,0,200,600],
            "child":{"kind":"rectangle","id":"rect","modifiers":[{"frame":{"height":600}}]}}}"#;
        assert_eq!(unsafe { simcore_submit_tree(tree.as_ptr(), tree.len(), 1) }, 0);
        let initial = FRAMES.with(|frames| frames.borrow().last().copied().unwrap());
        assert_eq!(simcore_web_scroll(100.0, 150.0, 0.0, 30.0), 1);
        let scrolled = FRAMES.with(|frames| frames.borrow().last().copied().unwrap());
        assert_eq!(initial - scrolled, 30.0);
    }

    #[test]
    fn scene_phase_steps_reach_the_guest() {
        thread_local! { static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) }; }
        unsafe extern "C" fn capture(_: *mut c_void, line: *const c_char) {
            let s = unsafe { std::ffi::CStr::from_ptr(line) }.to_str().unwrap().to_string();
            LINES.with(|l| l.borrow_mut().push(s));
        }
        let take = || LINES.with(|l| std::mem::take(&mut *l.borrow_mut()));
        simcore_runtime_set_layout_callback(Some(capture));
        assert_eq!(simcore_web_set_scene_phase(2), 0);
        assert_eq!(take(), [r#"{"type":"scene_phase","phase":"inactive"}"#, r#"{"type":"scene_phase","phase":"background"}"#]);
        assert_eq!(simcore_web_scene_phase(), 2);
        assert_eq!(simcore_web_set_scene_phase(2), 0);
        assert!(take().is_empty(), "the same phase sends nothing");
        assert_eq!(simcore_web_set_scene_phase(0), 0);
        assert_eq!(take(), [r#"{"type":"scene_phase","phase":"inactive"}"#, r#"{"type":"scene_phase","phase":"active"}"#]);
        assert_eq!(simcore_web_set_scene_phase(1), 0);
        assert_eq!(take(), [r#"{"type":"scene_phase","phase":"inactive"}"#]);
        assert_eq!(simcore_web_set_scene_phase(3), -1);
        assert_eq!(simcore_web_set_scene_phase(-1), -1);
        assert!(take().is_empty());
        assert_eq!(simcore_web_scene_phase(), 1);
    }

    #[test]
    fn a_linked_guest_answers_its_tick_from_inside_the_callback() {
        thread_local! { static TICKS: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) }; }
        fn line(json: &str) {
            let c = std::ffi::CString::new(json).unwrap();
            unsafe { simcore_send_line(c.as_ptr()) };
        }
        // Like the Swift runtime: on a tick, commit a tree with the time on it, then ask for the next tick.
        unsafe extern "C" fn guest(_: *mut c_void, l: *const c_char) {
            let msg: serde_json::Value = serde_json::from_str(&std::ffi::CStr::from_ptr(l).to_string_lossy()).unwrap();
            if msg["type"] == "tick" {
                let time = msg["time"].as_f64().unwrap();
                let n = TICKS.with(|t| {
                    t.borrow_mut().push(time);
                    t.borrow().len() as u64
                });
                let tree = format!(r#"{{"kind":"text","id":"t","text":"at {time}"}}"#);
                assert_eq!(simcore_submit_tree(tree.as_ptr(), tree.len(), n + 1), 0);
                line(if n < 2 { r#"{"type":"schedule","afterMs":16}"# } else { r#"{"type":"schedule"}"# });
            }
        }
        let _ = simcore_web_init(200.0, 200.0, 1.0, 0);
        simcore_runtime_set_layout_callback(Some(guest));
        let tree = r#"{"kind":"text","id":"t","text":"start"}"#;
        assert_eq!(unsafe { simcore_submit_tree(tree.as_ptr(), tree.len(), 1) }, 0);
        line(r#"{"type":"schedule","afterMs":16}"#);
        assert_eq!(simcore_web_tick(10.0), 1, "a guest tick is coming: keep ticking");
        assert!(TICKS.with(|t| t.borrow().is_empty()));
        assert_eq!(simcore_web_tick(10.0), 1);
        assert_eq!(TICKS.with(|t| t.borrow().clone()), [20.0]);
        assert_eq!(with(|s| (s.frame.view().tree.unwrap().version, s.frame.view().clock.guest_due_ms)), (2, Some(36.0)));
        assert!(with(|s| s.frame.view().awaiting.is_none()), "answered inside the callback");
        assert_eq!(simcore_web_tick(16.0), 1, "the guest's tree from inside the tick is a new frame");
        assert_eq!(TICKS.with(|t| t.borrow().clone()), [20.0, 36.0]);
        // The guest asked for nothing more: at rest.
        assert_eq!(simcore_web_tick(16.0), 0);
        assert_eq!(with(|s| s.frame.view().clock.guest_due_ms), None);
        // Before an input, a guest that lags the clock hears the time first.
        simcore_web_pointer(2, 5.0, 5.0);
        assert_eq!(TICKS.with(|t| t.borrow().clone()), [20.0, 36.0, 52.0]);
        // A bad duration moves nothing.
        assert_eq!(simcore_web_tick(-1.0), 0);
        assert_eq!(simcore_web_tick(f64::NAN), 0);
        assert_eq!(with(|s| s.frame.view().clock.clock_ms), 52.0);
        simcore_runtime_set_layout_callback(None);
    }

    #[test]
    fn web_tick_redraws_final_settling_frame() {
        let _ = simcore_web_init(200.0, 200.0, 1.0, 0);
        let t1 = r#"{"kind":"rectangle","id":"r","modifiers":[{"frame":{"width":40.0,"height":40.0}}]}"#;
        let t2 = r#"{"kind":"rectangle","id":"r","modifiers":[{"frame":{"width":160.0,"height":40.0}},{"animation":{"curve":"linear","duration":0.2,"token":1}}]}"#;
        assert_eq!(unsafe { simcore_submit_tree(t1.as_ptr(), t1.len(), 1) }, 0);
        assert_eq!(unsafe { simcore_submit_tree(t2.as_ptr(), t2.len(), 2) }, 0);
        // Mid-flight at 100ms: moving, returns 1.
        assert_eq!(simcore_web_tick(100.0), 1);
        assert!(with(|s| s.fb.is_empty()), "ticking does not rasterize");
        let fb_mid = with_frame(|s| s.fb.clone());
        let mid_version = simcore_web_frame_version();
        // Final settling tick at +100ms (total 200ms): animation finishes, MUST redraw settled frame and return 1.
        assert_eq!(simcore_web_tick(100.0), 1);
        let end_version = simcore_web_frame_version();
        assert_ne!(mid_version, end_version);
        assert!(with(|s| s.fb == fb_mid), "settling rasterizes only when requested");
        let fb_end = with_frame(|s| s.fb.clone());
        assert!(fb_end != fb_mid, "final settling tick must redraw framebuffer to settled state");
        // Next tick at rest: nothing moves, returns 0.
        assert_eq!(simcore_web_tick(16.0), 0);
        assert_eq!(simcore_web_frame_version(), end_version);
    }

    #[test]
    fn lazy_tree_json_and_coalesced_drag() {
        let _ = simcore_web_init(200.0, 300.0, 1.0, 0);
        let tree = r#"{"kind":"scroll","id":"scroll","child":{"kind":"rectangle","id":"rect","modifiers":[{"frame":{"height":800}}]}}"#;
        assert_eq!(unsafe { simcore_submit_tree(tree.as_ptr(), tree.len(), 1) }, 0);
        assert!(with(|s| s.tree_json.is_empty()), "tree_json is lazy until queried");
        let len = simcore_web_tree_len();
        let ptr = simcore_web_tree_ptr();
        assert!(len > 0);
        let text = std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }).unwrap();
        assert!(text.contains("\"scroll\""));
    }

    /// Writes drag samples `[phase, x, y, t]` into the scratch buffer as `simcore_web_drag_batch` reads them.
    fn put_samples(samples: &[[f64; 4]]) -> usize {
        let bytes: Vec<u8> = samples.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        unsafe { std::slice::from_raw_parts_mut(simcore_web_buf(bytes.len()), bytes.len()) }.copy_from_slice(&bytes);
        samples.len()
    }

    #[test]
    fn a_drag_batch_reaches_the_guest_sample_by_sample_and_is_drawn_once() {
        thread_local! {
            static EVENTS: RefCell<Vec<(i32, f64)>> = const { RefCell::new(Vec::new()) };
            static NEXT_VER: RefCell<u64> = const { RefCell::new(2) };
        }
        const TREE: &str = r#"{"kind":"rectangle","id":"r","modifiers":[{"frame":{"width":200.0,"height":300.0}},{"gesture":{"key":"r#g0","pans":true}}]}"#;
        unsafe extern "C" fn on_gesture(_: *mut c_void, phase: i32, _: f64, pts: *const f64, n: usize, _: *const *const c_char, _: *const f64, _: usize) {
            let x = if n > 0 { unsafe { *pts } } else { 0.0 };
            EVENTS.with(|e| e.borrow_mut().push((phase, x)));
            // A Swift guest re-renders on every touch.
            let v = NEXT_VER.with(|nv| {
                let mut nv = nv.borrow_mut();
                *nv += 1;
                *nv - 1
            });
            assert_eq!(unsafe { simcore_submit_tree(TREE.as_ptr(), TREE.len(), v) }, 0);
        }
        let _ = simcore_web_init(200.0, 300.0, 1.0, 0);
        simcore_runtime_set_gesture_callback(Some(on_gesture));
        assert_eq!(unsafe { simcore_submit_tree(TREE.as_ptr(), TREE.len(), 1) }, 0);
        let (version, layouts) = (simcore_web_frame_version(), with(|s| s.frame.view().layouts));
        // 20 pt past the start and back within one frame: recognizers see every crossing.
        let n = put_samples(&[[0.0, 100.0, 150.0, 0.0], [1.0, 120.0, 150.0, 4.0], [3.0, 105.0, 150.0, 8.0]]);
        assert_eq!(simcore_web_drag_batch(n), 1);
        assert_eq!(EVENTS.with(|e| e.borrow().clone()), [(0, 100.0), (1, 120.0), (1, 105.0)]);
        assert_eq!(NEXT_VER.with(|v| *v.borrow()), 5, "the guest answered each sample");
        assert_eq!(with(|s| s.frame.view().tree.unwrap().version), 4, "the newest tree is shown");
        assert_eq!(with(|s| s.frame.view().layouts), layouts + 1, "laid out once for the batch");
        assert_eq!(simcore_web_frame_version(), version + 1, "drawn once");
        // Nothing, a short buffer and an unknown phase.
        assert_eq!(simcore_web_drag_batch(0), 0);
        put_samples(&[[1.0, 100.0, 150.0, 9.0]]);
        assert_eq!(simcore_web_drag_batch(2), -1, "two samples need 64 bytes");
        assert_eq!(simcore_web_drag_batch(usize::MAX), -1);
        put_samples(&[[7.0, 100.0, 150.0, 9.0]]);
        assert_eq!(simcore_web_drag_batch(1), -1);
        assert_eq!(simcore_web_drag(5, 100.0, 150.0, 9.0), -1);
        assert_eq!(EVENTS.with(|e| e.borrow().len()), 3, "refused samples reach nobody");
        // A refused batch changed nothing: the finger lifts where it is.
        assert_eq!(simcore_web_drag(2, 105.0, 150.0, 16.0), 1);
        assert_eq!(EVENTS.with(|e| e.borrow().last().copied()), Some((2, 105.0)));
        put_samples(&[[0.0, f64::NAN, 150.0, 0.0]]);
        assert_eq!(simcore_web_drag_batch(1), -1, "not a number");
        simcore_runtime_set_gesture_callback(None);
    }

    /// A Swift guest, linked in: re-renders when told shape sizes or geometry, never for a writeback; records the lines
    /// it hears and how deeply its callback was entered.
    mod linked {
        use super::*;
        thread_local! {
            pub static LINES: RefCell<Vec<serde_json::Value>> = const { RefCell::new(Vec::new()) };
            pub static DEPTH: RefCell<(u32, u32)> = const { RefCell::new((0, 0)) };
            pub static VERSION: RefCell<u64> = const { RefCell::new(1) };
            pub static ROWS: RefCell<usize> = const { RefCell::new(30) };
        }

        pub fn tree(evaluated: bool) -> String {
            let rows: Vec<String> = (0..ROWS.with(|r| *r.borrow()))
                .map(|i| format!(r#"{{"kind":"rectangle","id":"r{i}","modifiers":[{{"frame":{{"height":100}}}},{{"id":"row{i}"}}]}}"#))
                .collect();
            let proposal = if evaluated { r#""proposal":[100,50],"# } else { "" };
            format!(
                r#"{{"kind":"vstack","id":"v","spacing":0,"children":[
                {{"kind":"rectangle","id":"pad","modifiers":[{{"frame":{{"height":30}}}}]}},
                {{"kind":"geometry","id":"g","proposal":[200,300],"child":{{"kind":"rectangle","id":"gr","modifiers":[{{"frame":{{"height":20}}}}]}}}},
                {{"kind":"canvas","id":"c","children":[],{proposal}"modifiers":[{{"frame":{{"width":100,"height":50}}}}]}},
                {{"kind":"scroll","id":"s","modifiers":["scrollPosition",{{"frame":{{"height":200}}}}],"child":{{"kind":"vstack","id":"rows","spacing":0,"children":[{}]}}}}]}}"#,
                rows.join(",")
            )
        }

        pub fn submit(evaluated: bool) {
            let v = VERSION.with(|v| {
                let mut v = v.borrow_mut();
                *v += 1;
                *v
            });
            let t = tree(evaluated);
            assert_eq!(unsafe { simcore_submit_tree(t.as_ptr(), t.len(), v) }, 0);
        }

        pub unsafe extern "C" fn on_line(_: *mut c_void, line: *const c_char) {
            DEPTH.with(|d| {
                let mut d = d.borrow_mut();
                d.0 += 1;
                d.1 = d.1.max(d.0);
            });
            let value: serde_json::Value = serde_json::from_slice(unsafe { std::ffi::CStr::from_ptr(line) }.to_bytes()).unwrap();
            let kind = value["type"].as_str().unwrap_or_default().to_string();
            LINES.with(|l| l.borrow_mut().push(value));
            match kind.as_str() {
                "layout" => submit(true),
                "geometry" => submit(false),
                _ => {}
            }
            DEPTH.with(|d| d.borrow_mut().0 -= 1);
        }

        pub fn kinds() -> Vec<String> {
            LINES.with(|l| l.borrow_mut().drain(..).map(|v| v["type"].as_str().unwrap_or_default().to_string()).collect())
        }
    }

    #[test]
    fn every_settle_round_reaches_a_linked_swift_guest_within_one_call_without_nesting() {
        let _ = simcore_web_init(200.0, 300.0, 1.0, 0);
        simcore_runtime_set_layout_callback(Some(linked::on_line));
        let t = linked::tree(false);
        assert_eq!(unsafe { simcore_submit_tree(t.as_ptr(), t.len(), 1) }, 0);
        // Geometry (#7), then the canvas size the guest answers (#9), then the writeback (#8): all in that one call.
        assert_eq!(linked::kinds(), ["geometry", "layout", "scroll_position"]);
        assert_eq!(linked::DEPTH.with(|d| d.borrow().1), 1, "no guest callback ran inside another");
        assert_eq!(with(|s| s.frame.view().tree.unwrap().version), 3, "the guest's answers were laid out");
        assert!(with(|s| s.scene().unwrap().pending_shape_frames().is_empty()), "the canvas is drawn at its size");
        assert_eq!(with(|s| s.frame.view().awaiting), None);
        simcore_runtime_set_layout_callback(None);
    }

    #[test]
    fn scroll_to_id_moves_a_scroll_view_in_the_browser() {
        let _ = simcore_web_init(200.0, 300.0, 1.0, 0);
        simcore_runtime_set_layout_callback(Some(linked::on_line));
        let t = linked::tree(true);
        assert_eq!(unsafe { simcore_submit_tree(t.as_ptr(), t.len(), 1) }, 0);
        linked::kinds();
        // `ScrollViewProxy.scrollTo` inside an action: the request, then the re-rendered tree (#6).
        let line = std::ffi::CString::new(r#"{"type":"scroll_to_id","scroll":"s","target":"row12"}"#).unwrap();
        assert_eq!(unsafe { simcore_send_line(line.as_ptr()) }, 0);
        linked::submit(true);
        let offset = with(|s| s.scene().unwrap().nodes.iter().find(|n| n.id == "s").unwrap().scroll.as_ref().unwrap().offset.1);
        assert_eq!(offset, 1200.0);
        let lines = linked::LINES.with(|l| l.borrow().clone());
        assert!(lines.iter().any(|l| l["type"] == "scroll_position" && l["target"] == "row12"), "the writeback follows: {lines:?}");
        simcore_runtime_set_layout_callback(None);
    }
}
