use crate::state::{feed, input, page_framework, send_layout, set_env, set_err, submit, update_scene, with};
#[cfg(all(target_family = "wasm", not(feature = "js-guest")))]
use crate::state::__main_argc_argv;
#[cfg(all(target_family = "wasm", feature = "js-guest"))]
use crate::state::on_init;
use onesim_frame::{DragPhase, DragSample, EnvChange, FrameLoop, Input, OpReport, Source};
use onesim_protocol::{Appearance, DynamicTypeSize, IosVersion, KeyboardEvent, PointerEvent, PointerKind, ScenePhase, Viewport};
use onesim_render::{device, resolve_label, DEVICES};

/// Device list as JSON `[{name,width,height,scale,safeTop,safeBottom,android}]` in the scratch buffer (usable before init).
#[no_mangle]
pub extern "C" fn simcore_web_devices() -> i32 {
    let list: Vec<_> = DEVICES
        .iter()
        .map(|d| {
            serde_json::json!({
                "name": d.name,
                "width": d.viewport.width,
                "height": d.viewport.height,
                "scale": d.scale,
                "safeTop": d.safe_top,
                "safeBottom": d.safe_bottom,
                "android": d.android,
            })
        })
        .collect();
    with(|s| s.buf = serde_json::to_vec(&list).unwrap_or_default());
    0
}

/// Select the device whose name is the `len` UTF-8 bytes in the scratch buffer (chrome only; the
/// viewport and scale come from `simcore_web_init`). Call before init. 0 ok, 1 unknown name.
#[no_mangle]
pub extern "C" fn simcore_web_set_device(len: usize) -> i32 {
    let name = with(|s| String::from_utf8_lossy(&s.buf[..len.min(s.buf.len())]).into_owned());
    if device(&name).is_none() {
        return 1;
    }
    set_env(EnvChange { device: Some(name), ..Default::default() })
}

/// Submit a ViewNode JSON tree written into the scratch buffer (`simcore_web_buf`), for JS-hosted guests.
/// Returns 0 on success, 1 on error.
#[no_mangle]
pub extern "C" fn simcore_web_submit_tree(len: usize, version: f64) -> i32 {
    let buf = with(|s| std::mem::take(&mut s.buf));
    let res = submit(&buf[..len.min(buf.len())], version.max(0.0) as u64);
    with(|s| {
        if s.buf.is_empty() {
            s.buf = buf;
        }
    });
    match res {
        Ok(()) => 0,
        Err(e) => {
            set_err(e);
            1
        }
    }
}

/// The Kotlin guest can measure text during composition using the scratch buffer.
/// On success the request is replaced by the measured geometry.
#[no_mangle]
pub extern "C" fn simcore_web_measure_text(len: usize) -> *const u8 {
    with(|s| {
        let request = s.buf.get(..len).and_then(|input| serde_json::from_slice(input).ok());
        let result = request.and_then(|request| onesim_render::layout::compose::measure_text(request, s.fonts()));
        s.buf = result.unwrap_or_default().into_bytes();
        s.buf.as_ptr()
    })
}

/// Evaluate the app and render the first frame. Call once, after `_initialize`.
/// `width` x `height` = viewport in points; `scale` = device pixels per point.
#[no_mangle]
pub extern "C" fn simcore_web_init(width: f64, height: f64, scale: f64, dark: i32) -> i32 {
    let (w, h, safe_top, safe_bottom) = with(|s| {
        let w = width.max(1.0);
        let h = height.max(1.0);
        // The guest starts here: it reads this environment at launch, so nothing is sent for it.
        let env = onesim_frame::Environment {
            viewport: Viewport { width: w, height: h },
            scale: scale.clamp(1.0, 4.0),
            appearance: if dark != 0 { Appearance::Dark } else { Appearance::Light },
            ..s.env()
        };
        s.frame = FrameLoop::new(page_framework(), env);
        s.initialized = true;
        (w, h, env.device.safe_top, env.device.safe_bottom)
    });
    #[cfg(all(target_family = "wasm", feature = "js-guest"))]
    {
        unsafe { on_init(if dark != 0 { 1 } else { 0 }, w, h, safe_top, safe_bottom, scale.clamp(1.0, 4.0)) }
    }
    #[cfg(not(all(target_family = "wasm", feature = "js-guest")))]
    {
        let _ = (w, h, safe_top, safe_bottom);
        #[cfg(target_family = "wasm")]
        unsafe {
            __main_argc_argv(0, std::ptr::null());
        }
        // The Swift app registered its callbacks: it hears the screen it starts on.
        crate::state::deliver_environment()
    }
}

#[no_mangle]
pub extern "C" fn simcore_web_set_dark(dark: i32) -> i32 {
    set_env(EnvChange { appearance: Some(if dark != 0 { Appearance::Dark } else { Appearance::Light }), ..Default::default() })
}

/// Dynamic Type size as an index into `DynamicTypeSize::ALL` (0 = xSmall, 3 = large, 11 = accessibility5).
#[no_mangle]
pub extern "C" fn simcore_web_set_dynamic_type(index: i32) -> i32 {
    // Before `init` there is no guest yet; the size is picked up by the first render.
    set_env(EnvChange { dynamic_type: Some(DynamicTypeSize::from_index(index.max(0) as usize)), ..Default::default() })
}

/// Scene phase: 0 active, 1 inactive, 2 background (e.g. the page became hidden or visible), for every framework.
/// Steps through `inactive` as iOS does, one `scene_phase` message per step; leaving active cancels the touches in
/// progress. Returns 0, or -1 for an unknown phase.
#[no_mangle]
pub extern "C" fn simcore_web_set_scene_phase(phase: i32) -> i32 {
    let Some(&phase) = usize::try_from(phase).ok().and_then(|i| ScenePhase::ALL.get(i)) else {
        set_err(format!("unknown scene phase {phase}"));
        return -1;
    };
    // Not gated on the phase and never refused once the phase is known.
    drop(input(Input::ScenePhase { phase }));
    0
}

/// The scene phase as `simcore_web_set_scene_phase` numbers it.
#[no_mangle]
pub extern "C" fn simcore_web_scene_phase() -> i32 {
    let p = with(|s| s.frame.view().scene_phase);
    ScenePhase::ALL.iter().position(|&q| q == p).unwrap_or(0) as i32
}

/// Simulated iOS release by index into `IosVersion::ALL` (0 = 26.5, 1 = 27.2); out of range = newest.
#[no_mangle]
pub extern "C" fn simcore_web_set_ios(index: i32) -> i32 {
    let ios = IosVersion::ALL.get(index.max(0) as usize).copied().unwrap_or_default();
    set_env(EnvChange { ios: Some(ios), ..Default::default() });
    0
}

#[no_mangle]
pub extern "C" fn simcore_web_set_viewport(width: f64, height: f64) -> i32 {
    set_env(EnvChange { viewport: Some(Viewport { width: width.max(1.0), height: height.max(1.0) }), ..Default::default() })
}

/// Re-render at another device pixel scale and update SwiftUI's display scale environment.
#[no_mangle]
pub extern "C" fn simcore_web_set_scale(scale: f64) {
    with(crate::state::invalidate_frame); // the same scene at another size is a new frame
    set_env(EnvChange { scale: Some(scale.clamp(1.0, 4.0)), ..Default::default() });
}

/// 1 if an operation acted or changed anything, 0 if not (a miss, or the app is not active), -1 if it was refused
/// (no tree yet, a value that is not finite; the reason is `simcore_last_error`).
fn changed(report: Option<OpReport>) -> i32 {
    match report {
        Some(r) => {
            if let Some(e) = &r.error {
                set_err(e.to_string());
            }
            i32::from(r.error.is_none() && (r.acted || r.changed))
        }
        None => -1,
    }
}

/// kind: 0 down, 1 up, 2 click, 3 double click, 4 long press (1 s), 5 hover, 6 cancel; anything else a click. x, y in
/// points. Returns 1 if the interaction changed anything, 0 if not, -1 if refused (see [`changed`]).
#[no_mangle]
pub extern "C" fn simcore_web_pointer(kind: i32, x: f64, y: f64) -> i32 {
    let kind = match kind {
        0 => PointerKind::Down,
        1 => PointerKind::Up,
        3 => PointerKind::DoubleClick,
        4 => PointerKind::LongPress,
        5 => PointerKind::Hover,
        6 => PointerKind::Cancel,
        _ => PointerKind::Click,
    };
    changed(input(Input::Pointer { event: PointerEvent::new(kind, x, y) }))
}

/// Scroll the scroller under (x, y) by (dx, dy) points; positive dy reveals later content. Returns as
/// `simcore_web_pointer`.
#[no_mangle]
pub extern "C" fn simcore_web_scroll(x: f64, y: f64, dx: f64, dy: f64) -> i32 {
    changed(input(Input::Pointer { event: PointerEvent::moved(PointerKind::Scroll, x, y, dx, dy) }))
}

/// A drag phase as the page numbers it: 0 begin (at the touch-down point), 1 move, 2 end (lift), 4 cancel (lost
/// pointer capture). 3 is a move too (it once marked a coalesced one; batches replace it).
fn drag_phase(phase: f64) -> Option<DragPhase> {
    if phase.fract() != 0.0 {
        return None; // not a whole number (NaN included)
    }
    Some(match phase as i64 {
        0 => DragPhase::Begin,
        1 | 3 => DragPhase::Move,
        2 => DragPhase::End,
        4 => DragPhase::Cancel,
        _ => return None,
    })
}

fn drag(samples: Vec<DragSample>) -> i32 {
    changed(input(Input::Drag { samples }))
}

/// One touch drag (finger scrolling) sample: `phase` as [`drag_phase`], x, y in points, `t` the event time in ms.
/// Returns 1 if the frame changed, 0 if not, -1 if refused (an unknown phase too). After an end, call
/// `simcore_web_tick` every frame while it returns 1 (momentum, bounce).
#[no_mangle]
pub extern "C" fn simcore_web_drag(phase: i32, x: f64, y: f64, t: f64) -> i32 {
    match drag_phase(f64::from(phase)) {
        Some(phase) => drag(vec![DragSample { phase, x, y, t_ms: t }]),
        None => {
            set_err(format!("unknown drag phase {phase}"));
            -1
        }
    }
}

/// A batch of `n` drag samples (a frame's coalesced pointer events, in order) in the scratch buffer as little-endian
/// f64 quadruples `[phase, x, y, t]` (as `simcore_web_drag` takes them). Every sample reaches the interaction and the
/// guest; the scene is laid out once, after the batch. Returns as `simcore_web_drag`; -1 also for a buffer shorter than
/// `n` samples. An empty batch does nothing (0).
#[no_mangle]
pub extern "C" fn simcore_web_drag_batch(n: usize) -> i32 {
    let samples = with(|s| {
        let need = n.checked_mul(32).filter(|&need| need <= s.buf.len()).ok_or(format!("{n} drag samples need {} bytes", n.saturating_mul(32)))?;
        s.buf[..need]
            .as_chunks::<32>()
            .0
            .iter()
            .map(|c| {
                let f = |i: usize| f64::from_le_bytes(c[i * 8..i * 8 + 8].try_into().unwrap());
                let phase = drag_phase(f(0)).ok_or(format!("unknown drag phase {}", f(0)))?;
                Ok(DragSample { phase, x: f(1), y: f(2), t_ms: f(3) })
            })
            .collect::<Result<Vec<_>, String>>()
    });
    match samples {
        Ok(samples) => drag(samples),
        Err(e) => {
            set_err(e);
            -1
        }
    }
}

/// Dismiss the software keyboard: the focused field loses focus. Returns 1 if a field was focused, else 0.
#[no_mangle]
pub extern "C" fn simcore_web_hide_keyboard() -> i32 {
    changed(input(Input::HideKeyboard))
}

/// Advance the clock by `dt_ms` (the Frame Loop's `Tick`): a due SwiftUI guest tick, animations, scroll momentum, and a
/// finger held on a gesture view. Returns 1 while anything is still moving or the frame changed (the final settling
/// frame included, so the browser presents it); 0 = at rest, or a refused `dt_ms` (negative or not finite; see
/// `simcore_last_error`).
#[no_mangle]
pub extern "C" fn simcore_web_tick(dt_ms: f64) -> i32 {
    let before = with(|s| s.frame_version);
    match feed(Input::Tick { dt_ms }) {
        Ok(changed) => {
            if changed {
                send_layout();
            }
            // A tree the guest committed inside its tick callback redrew the frame too.
            (changed || with(|s| s.frame_version != before || s.frame.view().animating)) as i32
        }
        Err(e) => {
            set_err(e.to_string());
            0
        }
    }
}

/// Keyboard input for the focused field; the payload is `len` UTF-8 bytes in the scratch buffer.
/// kind 0: text to append as given (scripted, like native `--type`); kind 1: key name (`backspace`, `enter`, `back` for
/// Android system back, `copy`, `select_all`, and for Compose `tab`, `shift_tab`, `escape`, `space`); kind 2: text typed
/// by a person on a physical keyboard (letters typed while the software keyboard's shift is on are capitals, as when
/// tapping keys). Returns 1 if applied, 0 if ignored, -1 if no field is focused (or the app is not active, or there is
/// no tree yet), -2 for a key name this framework does not know.
#[no_mangle]
pub extern "C" fn simcore_web_key(kind: i32, len: usize) -> i32 {
    let payload = with(|s| String::from_utf8_lossy(&s.buf[..len.min(s.buf.len())]).into_owned());
    let (event, source) = match kind {
        0 => (KeyboardEvent::Text { text: payload }, Source::Scripted),
        2 => (KeyboardEvent::Text { text: payload }, Source::Human),
        1 => (KeyboardEvent::Key { key: payload }, Source::Scripted),
        _ => {
            set_err(format!("unknown key kind {kind}"));
            return -2;
        }
    };
    match input(Input::Key { event, source }) {
        Some(OpReport { error: Some(e), .. }) => {
            set_err(e.to_string());
            -1
        }
        Some(r) => i32::from(r.acted || r.changed),
        None if with(|s| s.frame.view().tree.is_none()) => -1,
        None => -2,
    }
}

/// Replace the pasteboard with the JSON array of strings in the scratch buffer (`len` bytes). Returns 1 if the
/// guest took it (it re-renders if that changes anything), 0 for bad JSON or a guest without a pasteboard.
#[no_mangle]
pub extern "C" fn simcore_web_set_pasteboard(len: usize) -> i32 {
    let items: Option<Vec<String>> = with(|s| serde_json::from_slice(&s.buf[..len.min(s.buf.len())]).ok());
    match items {
        Some(items) if crate::state::send_pasteboard(&items) == 0 => 1,
        _ => 0,
    }
}

/// The items the app put on the pasteboard since the last call, as a JSON array in the scratch buffer.
/// Returns its length, or 0 when nothing changed.
#[no_mangle]
pub extern "C" fn simcore_web_take_pasteboard() -> usize {
    with(|s| match s.pasteboard_out.take() {
        Some(items) => {
            s.buf = serde_json::to_vec(&items).unwrap_or_default();
            s.buf.len()
        }
        None => 0,
    })
}

/// 1 while a Compose link is focused.
#[no_mangle]
pub extern "C" fn simcore_web_link_focused() -> i32 {
    i32::from(with(|s| {
        let p = s.frame.parts();
        p.scene.is_some_and(|scene| p.inter.compose_link_focused(scene))
    }))
}

/// 1 while a text field is focused (the software keyboard is showing).
#[no_mangle]
pub extern "C" fn simcore_web_focused() -> i32 {
    with(|s| s.frame.view().focus.is_some() as i32)
}

/// Scratch buffer shared with JS: resized to `len`, returns its address.
#[no_mangle]
pub extern "C" fn simcore_web_buf(len: usize) -> *mut u8 {
    with(|s| {
        s.buf.resize(len, 0);
        s.buf.as_mut_ptr()
    })
}

#[no_mangle]
pub extern "C" fn simcore_web_buf_len() -> usize {
    with(|s| s.buf.len())
}

/// Inspection tree (protocol `UiNode`, as `inspect_ui_tree`) as JSON in the scratch buffer.
#[no_mangle]
pub extern "C" fn simcore_web_inspect() -> i32 {
    with(|s| {
        let Some(tree) = s.scene().map(|sc| sc.ui_tree()) else { return 1 };
        s.buf = serde_json::to_vec(&tree).unwrap_or_default();
        0
    })
}

/// Resolve the label in the scratch buffer (`onesim_render::resolve_label` syntax, the CLI's
/// `--click LABEL`). 0: two little-endian f64 (x, y in points) are in the buffer; 1: error text.
#[no_mangle]
pub extern "C" fn simcore_web_find(len: usize) -> i32 {
    with(|s| {
        let label = String::from_utf8_lossy(&s.buf[..len.min(s.buf.len())]).into_owned();
        let found = match s.scene() {
            Some(sc) => resolve_label(&sc.ui_tree(), &label),
            None => Err("no scene".to_string()),
        };
        match found {
            Ok((x, y)) => {
                s.buf = [x.to_le_bytes(), y.to_le_bytes()].concat();
                0
            }
            Err(m) => {
                s.buf = m.into_bytes();
                1
            }
        }
    })
}

/// An image or font file the guest wrote (React Native `Image` sources and expo-font / expo-asset downloads are cached
/// as files): the scratch buffer holds the path, a NUL byte, then the file's bytes (`len` in all). Redraws so it shows.
/// 1 if it decoded as an image (PNG, JPEG, GIF, WebP) or a font, else 0.
#[no_mangle]
pub extern "C" fn simcore_web_put_image(len: usize) -> i32 {
    let ok = with(|s| {
        let b = &s.buf[..len.min(s.buf.len())];
        let Some(nul) = b.iter().position(|&c| c == 0) else { return false };
        let path = String::from_utf8_lossy(&b[..nul]);
        onesim_render::put_image(&path, &b[nul + 1..]) || onesim_render::put_font(&path, &b[nul + 1..])
    });
    if ok {
        with(update_scene);
    }
    i32::from(ok)
}

/// Layout notes and symbols with no system image (each once per session) since the last call, as a JSON array of
/// strings in the scratch buffer. Returns how many.
#[no_mangle]
pub extern "C" fn simcore_web_take_diagnostics() -> i32 {
    with(|s| {
        let lines: Vec<String> = std::mem::take(&mut s.diagnostics).iter().map(|d| d.message()).collect();
        s.buf = serde_json::to_vec(&lines).unwrap_or_default();
        lines.len() as i32
    })
}
