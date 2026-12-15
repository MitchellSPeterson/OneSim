use onesim_host::{Host, State};
use onesim_protocol::*;

const GUEST: &str = env!("CARGO_BIN_EXE_onesim-fake-guest");

/// `GUEST` under another name (the fake guest picks its behaviour from it): a symlink, or a copy on Windows.
fn alias(path: std::path::PathBuf) -> std::path::PathBuf {
    let path = path.with_extension(std::env::consts::EXE_EXTENSION);
    let _ = std::fs::remove_file(&path);
    #[cfg(unix)]
    std::os::unix::fs::symlink(GUEST, &path).unwrap();
    #[cfg(not(unix))]
    std::fs::copy(GUEST, &path).unwrap();
    path
}

fn params(path: &str) -> CreateSessionParams {
    serde_json::from_value(serde_json::json!({"framework": "swiftui", "app_path": path})).unwrap()
}

fn find<'a>(n: &'a UiNode, pred: &dyn Fn(&UiNode) -> bool) -> Option<&'a UiNode> {
    if pred(n) {
        return Some(n);
    }
    n.children.iter().find_map(|c| find(c, pred))
}

#[test]
fn counter_flow() {
    let mut host = Host::new();
    let id = host.create_session(params(GUEST)).unwrap();
    assert_eq!(host.state(&id).unwrap(), State::Created);
    host.start_session(&id).unwrap();
    assert_eq!(host.state(&id).unwrap(), State::Running);

    let (w, h, png) = host.screenshot(&id).unwrap();
    assert_eq!((w, h), (1206, 2622)); // iphone-17-pro: 402x874 @3x
    assert_eq!(&png[1..4], b"PNG");

    let (v1, root) = host.inspect(&id).unwrap();
    assert!(find(&root, &|n| n.text.as_deref() == Some("Count: 0")).is_some());
    let button = find(&root, &|n| n.role.as_deref() == Some("button")).unwrap();
    assert_eq!(button.label.as_deref(), Some("Increment"));
    let f = button.frame;

    let (hit, acted) = host
        .pointer(&id, PointerEvent::new(PointerKind::Click, f.x + f.width / 2.0, f.y + f.height / 2.0))
        .unwrap();
    assert_eq!(hit.as_deref(), Some("0.1"));
    assert!(acted);
    let (v2, root) = host.inspect(&id).unwrap();
    assert!(v2 > v1);
    assert!(find(&root, &|n| n.text.as_deref() == Some("Count: 1")).is_some());

    // click on empty space: no hit
    assert_eq!(host.pointer(&id, PointerEvent::new(PointerKind::Click, 1.0, 1.0)).unwrap(), (None, false));

    host.set_appearance(&id, Appearance::Dark).unwrap();
    assert!(host.inspect(&id).unwrap().0 > v2);
    assert!(host.errors(&id).unwrap().iter().any(|e| e.source == "stderr" && e.message.contains("fake guest started")));

    host.stop_session(&id).unwrap();
    assert_eq!(host.state(&id).unwrap(), State::Stopped);
    assert_eq!(host.pointer(&id, PointerEvent::new(PointerKind::Click, 1.0, 1.0)).unwrap_err().code, ErrorCode::InvalidState);
    assert_eq!(host.start_session("nope").unwrap_err().code, ErrorCode::NotFound);
}

#[test]
fn pasteboard_reaches_the_guest_and_back() {
    use onesim_host::HostEvent;
    let next_pasteboard = |rx: &std::sync::mpsc::Receiver<HostEvent>| loop {
        match rx.recv_timeout(std::time::Duration::from_secs(5)).expect("pasteboard.changed") {
            HostEvent::Other { name, data } if name == "pasteboard.changed" => return data["items"].clone(),
            _ => {}
        }
    };
    let mut host = Host::new();
    let mut p = params(GUEST);
    p.pasteboard = Some("seed".into());
    let id = host.create_session(p).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    host.events(&id).unwrap().subscribe_typed(tx);
    host.start_session(&id).unwrap();
    // SIMCORE_PASTEBOARD seeds the guest (it echoes it back as an app copy).
    assert_eq!(next_pasteboard(&rx), serde_json::json!(["launch:seed"]));
    // set_pasteboard sends {"type":"pasteboard","items"} to the guest.
    host.set_pasteboard(&id, vec!["a".into(), "b".into()]).unwrap();
    assert_eq!(next_pasteboard(&rx), serde_json::json!(["a", "b"]));
    host.stop_session(&id).unwrap();
    // Not running: kept for the next launch, no error.
    host.set_pasteboard(&id, vec!["later".into()]).unwrap();
    // Only SwiftUI apps have one.
    let rn: CreateSessionParams = serde_json::from_value(serde_json::json!({"framework": "react-native", "app_path": GUEST})).unwrap();
    let rid = host.create_session(rn).unwrap();
    assert_eq!(host.set_pasteboard(&rid, vec![]).unwrap_err().code, ErrorCode::Unsupported);
}

#[test]
fn crash_is_isolated() {
    let dir = std::env::temp_dir().join(format!("onesim-crash-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let crasher = alias(dir.join("fake-crash-guest"));

    let mut host = Host::new();
    let bad = host.create_session(params(crasher.to_str().unwrap())).unwrap();
    let good = host.create_session(params(GUEST)).unwrap();
    host.start_session(&bad).unwrap();
    host.start_session(&good).unwrap();

    // Any action makes the crash guest exit(3).
    let f = find(&host.inspect(&bad).unwrap().1, &|n| n.role.as_deref() == Some("button")).unwrap().frame;
    let click = PointerEvent::new(PointerKind::Click, f.x + 5.0, f.y + 5.0);
    let _ = host.pointer(&bad, click);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(host.state(&bad).unwrap(), State::Crashed);
    assert_eq!(host.pointer(&bad, click).unwrap_err().code, ErrorCode::InvalidState);

    assert_eq!(host.state(&good).unwrap(), State::Running);
    assert!(host.pointer(&good, click).unwrap().1);
    host.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn json_api_basics() {
    let mut host = Host::new();
    let mut out = Vec::new();
    let guest = serde_json::Value::from(GUEST); // JSON-escaped: Windows paths have backslashes
    let input = format!(
        r#"{{"id":1,"method":"get_capabilities"}}
{{"id":2,"method":"hello","params":{{"protocol_version":2}}}}
{{"id":3,"method":"hello","params":{{"protocol_version":1}}}}
{{"id":4,"method":"create_session","params":{{"framework":"swiftui","app_path":{guest}}}}}
{{"id":5,"method":"send_keyboard_event","params":{{"session_id":"s1","event":{{}}}}}}
{{"id":6,"method":"shutdown"}}
"#
    );
    host.serve(input.as_bytes(), &mut out).unwrap();
    let lines: Vec<serde_json::Value> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines[0]["error"]["code"], "bad_request"); // hello required first
    assert_eq!(lines[1]["error"]["code"], "protocol_version");
    assert_eq!(lines[2]["result"]["protocol_version"], 1);
    assert_eq!(lines[3]["result"]["session_id"], "s1");
    assert_eq!(lines[4]["error"]["code"], "bad_request"); // malformed keyboard event
    assert_eq!(lines.len(), 6);
}

fn nav_guest() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("onesim-nav-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(&dir).unwrap();
    alias(dir.join("fake-nav-guest"))
}

fn center(n: &UiNode) -> (f64, f64) {
    (n.frame.x + n.frame.width / 2.0, n.frame.y + n.frame.height / 2.0)
}

fn click(host: &mut Host, id: &str, label_pred: &dyn Fn(&UiNode) -> bool) -> (Option<String>, bool) {
    let root = host.inspect(id).unwrap().1;
    let n = find(&root, label_pred).expect("node to click");
    let (x, y) = center(n);
    host.pointer(id, PointerEvent::new(PointerKind::Click, x, y)).unwrap()
}

fn labelled<'a>(role: &'a str, label: &'a str) -> impl Fn(&UiNode) -> bool + 'a {
    move |n| n.role.as_deref() == Some(role) && n.label.as_deref() == Some(label)
}

fn start_nav(host: &mut Host) -> String {
    let g = nav_guest();
    let id = host.create_session(params(g.to_str().unwrap())).unwrap();
    host.start_session(&id).unwrap();
    id
}

#[test]
fn navigation_list_flow() {
    let mut host = Host::new();
    let id = start_nav(&mut host);
    // Home: whole 52pt row is the hit target of a navigation link, 16pt card margins.
    let root = host.inspect(&id).unwrap().1;
    let row = find(&root, &labelled("button", "Typography")).unwrap();
    assert_eq!((row.frame.x, row.frame.width, row.frame.height), (16.0, 370.0, 52.0));
    assert!((row.frame.y - 208.3).abs() < 0.5, "first row y {}", row.frame.y);
    // Click far right of the row (on the chevron), not on the label.
    let (hit, acted) = host.pointer(&id, PointerEvent::new(PointerKind::Click, 380.0, row.frame.y + 26.0)).unwrap();
    assert!(acted && hit.is_some());
    let root = host.inspect(&id).unwrap().1;
    assert!(find(&root, &|n| n.kind == "navbar" && n.label.as_deref() == Some("Typography")).is_some());
    // back button: 44x44 at (16, 62) in the glass circle
    let back = find(&root, &|n| n.id == "n#back").unwrap();
    assert_eq!((back.frame.x, back.frame.y, back.frame.width, back.frame.height), (16.0, 62.0, 44.0, 44.0));
    let (x, y) = center(back);
    assert!(host.pointer(&id, PointerEvent::new(PointerKind::Click, x, y)).unwrap().1);
    let root = host.inspect(&id).unwrap().1;
    assert!(find(&root, &|n| n.text.as_deref() == Some("Open todos")).is_some());
    host.shutdown();
}

#[test]
fn scroll_offsets_persist_across_trees() {
    let mut host = Host::new();
    let id = start_nav(&mut host);
    assert!(click(&mut host, &id, &labelled("button", "Typography")).1);
    let y_of = |host: &mut Host, id: &str| find(&host.inspect(id).unwrap().1, &|n| n.text.as_deref() == Some("Line 10")).unwrap().frame.y;
    let y0 = y_of(&mut host, &id);
    let (hit, acted) =
        host.pointer(&id, PointerEvent::moved(PointerKind::Scroll, 200.0, 400.0, 0.0, 100.0)).unwrap();
    assert_eq!((hit.as_deref(), acted), (Some("sc"), false));
    assert_eq!(y_of(&mut host, &id), y0 - 100.0);
    // a new tree (environment change) keeps the offset
    host.set_appearance(&id, Appearance::Dark).unwrap();
    assert_eq!(y_of(&mut host, &id), y0 - 100.0);
    // clamped at both ends
    host.pointer(&id, PointerEvent::moved(PointerKind::Scroll, 200.0, 400.0, 0.0, 1.0e6)).unwrap();
    let last = find(&host.inspect(&id).unwrap().1, &|n| n.text.as_deref() == Some("Line 39")).unwrap().frame;
    assert!(last.y + last.height <= 874.0 - 34.0 + 0.5 && last.y + last.height > 874.0 - 34.0 - 40.0, "last line {last:?}");
    host.pointer(&id, PointerEvent::moved(PointerKind::Scroll, 200.0, 400.0, 0.0, -1.0e6)).unwrap();
    assert_eq!(y_of(&mut host, &id), y0);
    // scrolling over the status bar finds nothing
    assert_eq!(host.pointer(&id, PointerEvent::moved(PointerKind::Scroll, 200.0, 20.0, 0.0, 50.0)).unwrap().0, None);
    host.shutdown();
}

#[test]
fn text_field_focus_and_typing() {
    let mut host = Host::new();
    let id = start_nav(&mut host);
    assert_eq!(host.keyboard(&id, KeyboardEvent::Text { text: "x".into() }).unwrap_err().code, ErrorCode::InvalidState);
    assert!(click(&mut host, &id, &labelled("button", "Todos")).1);
    let field = |host: &mut Host| find(&host.inspect(&id).unwrap().1, &|n| n.role.as_deref() == Some("textfield")).unwrap().clone();
    assert!(!field(&mut host).focused);
    assert_eq!(field(&mut host).value.as_deref(), Some(""));
    // Add is disabled while the draft is empty
    let add = find(&host.inspect(&id).unwrap().1, &labelled("button", "Add")).unwrap().clone();
    assert!(add.disabled && add.action.is_none());

    let (hit, acted) = click(&mut host, &id, &labelled("textfield", "New todo"));
    assert!(hit.is_some() && !acted);
    assert!(field(&mut host).focused);
    host.keyboard(&id, KeyboardEvent::Text { text: "Buy".into() }).unwrap();
    host.keyboard(&id, KeyboardEvent::Text { text: " milk!".into() }).unwrap();
    host.keyboard(&id, KeyboardEvent::Key { key: "backspace".into() }).unwrap();
    assert_eq!(field(&mut host).value.as_deref(), Some("Buy milk"));
    assert!(field(&mut host).focused, "focus survives the new tree");
    assert_eq!(host.keyboard(&id, KeyboardEvent::Key { key: "tab".into() }).unwrap_err().code, ErrorCode::Unsupported);
    // caret node exists while focused; the screenshot renders
    assert!(host.screenshot(&id).unwrap().2.len() > 1000);

    // Add (now enabled) appends a row; tapping elsewhere unfocused the field
    let (_, acted) = click(&mut host, &id, &labelled("button", "Add"));
    assert!(acted);
    let root = host.inspect(&id).unwrap().1;
    assert!(find(&root, &|n| n.text.as_deref() == Some("Buy milk")).is_some());
    assert!(!field(&mut host).focused);
    assert_eq!(field(&mut host).value.as_deref(), Some(""));

    // enter ends editing
    click(&mut host, &id, &labelled("textfield", "New todo"));
    assert!(field(&mut host).focused);
    host.keyboard(&id, KeyboardEvent::Key { key: "enter".into() }).unwrap();
    assert!(!field(&mut host).focused);
    host.shutdown();
}

#[test]
fn software_keyboard_keys_edit_text() {
    let mut host = Host::new();
    let id = start_nav(&mut host);
    assert!(click(&mut host, &id, &labelled("button", "Todos")).1);
    let tree = |host: &mut Host| host.inspect(&id).unwrap().1;
    let field = |host: &mut Host| find(&tree(host), &|n| n.role.as_deref() == Some("textfield")).unwrap().clone();
    let key = |host: &mut Host, l: &str| {
        click(host, &id, &labelled("key", l));
    };
    // no keyboard until a field is focused
    assert!(find(&tree(&mut host), &|n| n.kind == "keyboard").is_none());
    click(&mut host, &id, &labelled("textfield", "New todo"));
    assert!(host.is_animating(&id), "software keyboard slides in smoothly");
    host.settle_animations(&id, 1000.0).unwrap();
    let kb = find(&tree(&mut host), &|n| n.kind == "keyboard").expect("keyboard when focused").clone();
    // Default session: iPhone 18 Pro on iOS 27.2 (keyboard 7pt shorter than iOS 26's 335).
    assert_eq!((kb.frame.y, kb.frame.height), (546.0, 328.0));
    assert!(kb.children.iter().filter(|k| k.role.as_deref() == Some("key")).count() >= 30);
    // keyboard avoidance: the screenshot with keyboard renders and field stays above it
    assert!(field(&mut host).frame.y + field(&mut host).frame.height < 546.0);
    assert_eq!(kb.value.as_deref(), Some("shift"), "empty field starts shifted");

    key(&mut host, "h");
    key(&mut host, "i");
    assert_eq!(field(&mut host).value.as_deref(), Some("Hi"), "auto-capitalized first letter");
    assert_eq!(find(&tree(&mut host), &|n| n.kind == "keyboard").unwrap().value.as_deref(), Some("lower"));
    key(&mut host, "space");
    key(&mut host, "delete");
    key(&mut host, "delete");
    assert_eq!(field(&mut host).value.as_deref(), Some("H"));
    key(&mut host, "shift");
    key(&mut host, "x");
    assert_eq!(field(&mut host).value.as_deref(), Some("HX"));
    // send_keyboard_event leaves shift alone
    host.keyboard(&id, KeyboardEvent::Text { text: "y".into() }).unwrap();
    assert_eq!(field(&mut host).value.as_deref(), Some("HXy"));
    // tapping the panel (not a key) keeps focus; return hides the keyboard
    host.pointer(&id, PointerEvent::new(PointerKind::Click, 201.0, 560.0)).unwrap();
    assert!(field(&mut host).focused);
    key(&mut host, "return");
    assert!(!field(&mut host).focused);
    assert!(find(&tree(&mut host), &|n| n.kind == "keyboard").is_none());
    host.shutdown();
}

#[test]
fn toggle_and_stepper_by_label() {
    let mut host = Host::new();
    let id = start_nav(&mut host);
    assert!(click(&mut host, &id, &labelled("button", "Controls")).1);
    let sw = |host: &mut Host| find(&host.inspect(&id).unwrap().1, &labelled("toggle", "Notifications")).unwrap().clone();
    let s = sw(&mut host);
    assert_eq!((s.frame.width, s.frame.height, s.value.as_deref()), (63.0, 28.0, Some("on")));
    assert!(click(&mut host, &id, &labelled("toggle", "Notifications")).1);
    assert_eq!(sw(&mut host).value.as_deref(), Some("off"));

    let stepper = find(&host.inspect(&id).unwrap().1, &labelled("stepper", "Volume: 3")).unwrap().clone();
    let inc = find(&stepper, &|n| n.id.ends_with("#increment")).unwrap();
    assert_eq!((inc.frame.width, inc.frame.height), (47.0, 32.0));
    let (x, y) = center(inc);
    assert!(host.pointer(&id, PointerEvent::new(PointerKind::Click, x, y)).unwrap().1);
    assert!(find(&host.inspect(&id).unwrap().1, &labelled("stepper", "Volume: 4")).is_some());
    host.shutdown();
}

#[test]
fn unknown_device_is_unsupported() {
    let mut host = Host::new();
    let mut p = params(GUEST);
    p.device = Some("nokia-3310".into());
    assert_eq!(host.create_session(p).unwrap_err().code, ErrorCode::Unsupported);
}

/// React Native: touch -> tree round trip, layout message, tap that changes nothing, expo alias.
#[test]
fn react_native_touch_round_trip() {
    let dir = std::env::temp_dir().join(format!("onesim-rn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rn = alias(dir.join("fake-rn-guest"));

    let mut host = Host::new();
    let p = serde_json::json!({"framework": "expo", "app_path": rn, "prebuilt": true, "metroUrl": "http://localhost:1"});
    let id = host.create_session(serde_json::from_value(p).unwrap()).unwrap();
    host.start_session(&id).unwrap();
    rn_text_input_flow(&mut host, &id);
    let text = |host: &mut Host| {
        let root = host.inspect(&id).unwrap().1;
        find(&root, &|n| n.text.as_deref().is_some_and(|t| t.starts_with("Count"))).unwrap().text.clone().unwrap()
    };
    assert!(text(&mut host).starts_with("Count: 0"));
    let root = host.inspect(&id).unwrap().1;
    let f = find(&root, &|n| n.id == "5").unwrap().frame;

    // Down/up on the padding of the pressable (tag 5; its label, tag 6, would be the deepest hit in the middle).
    assert_eq!(host.pointer(&id, PointerEvent::new(PointerKind::Down, f.x + 1.0, f.y + 1.0)).unwrap().0.as_deref(), Some("5"));
    assert_eq!(host.pointer(&id, PointerEvent::new(PointerKind::Up, f.x + 1.0, f.y + 1.0)).unwrap(), (Some("5".into()), true));
    let t = text(&mut host);
    assert!(t.starts_with("Count: 1") && !t.contains("frames:0"), "{t}");
    // Tap on the empty column: no new tree arrives, and that is not an error.
    assert_eq!(host.pointer(&id, PointerEvent::new(PointerKind::Click, 5.0, 300.0)).unwrap().0.as_deref(), Some("2"));
    assert!(text(&mut host).starts_with("Count: 1"));
    host.pointer(&id, PointerEvent::new(PointerKind::Click, f.x + 1.0, f.y + 1.0)).unwrap();
    assert!(text(&mut host).starts_with("Count: 2"));
    // A drag is start, 8 moves along (dx, dy), end, all on the start's target.
    let drag = PointerEvent { dx: 30.0, ..PointerEvent::new(PointerKind::Drag, f.x + 1.0, f.y + 1.0) };
    assert_eq!(host.pointer(&id, drag).unwrap(), (Some("5".into()), true));
    let root = host.inspect(&id).unwrap().1;
    let log = find(&root, &|n| n.text.as_deref().is_some_and(|t| t.starts_with("Log:"))).unwrap().text.clone().unwrap();
    assert!(log.contains(" D8:") && text(&mut host).starts_with("Count: 3"), "{log}");
    host.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn android_multiline_submit_retains_focus() {
    let dir = std::env::temp_dir().join(format!("onesim-android-rn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rn = alias(dir.join("fake-rn-guest"));

    let p = serde_json::json!({"framework": "expo", "platform": "android", "app_path": rn, "prebuilt": true});
    let mut host = Host::new();
    let id = host.create_session(serde_json::from_value(p).unwrap()).unwrap();
    host.start_session(&id).unwrap();
    let root = host.inspect(&id).unwrap().1;
    let (x, y) = center(find(&root, &|n| n.id == "8").unwrap());
    host.pointer(&id, PointerEvent::new(PointerKind::Click, x, y)).unwrap();
    host.keyboard(&id, KeyboardEvent::Text { text: "Ann".into() }).unwrap();
    host.keyboard(&id, KeyboardEvent::Key { key: "enter".into() }).unwrap();
    assert_eq!(host.status(&id).unwrap()["focus"], "8");
    host.keyboard(&id, KeyboardEvent::Text { text: " Lee".into() }).unwrap();
    let root = host.inspect(&id).unwrap().1;
    assert_eq!(find(&root, &|n| n.id == "8").unwrap().value.as_deref(), Some("Ann Lee"));
    let log = find(&root, &|n| n.id == "10").unwrap().label.as_deref().unwrap();
    assert!(log.ends_with("T:Ann S T:Ann Lee"), "{log}");
    host.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

/// Tap the field by its placeholder (focus + keyboard), type, press return: guest sees focus, text_input, submit, blur.
fn rn_text_input_flow(host: &mut Host, id: &str) {
    let log = |host: &mut Host| {
        let root = host.inspect(id).unwrap().1;
        find(&root, &|n| n.text.as_deref().is_some_and(|t| t.starts_with("Log:"))).unwrap().text.clone().unwrap()
    };
    let root = host.inspect(id).unwrap().1;
    let field = find(&root, &|n| n.role.as_deref() == Some("textfield") && n.label.as_deref() == Some("Name")).unwrap();
    let (x, y) = center(field);
    host.pointer(id, PointerEvent::new(PointerKind::Click, x, y)).unwrap();
    assert_eq!(log(host), "Log: F K328.0");
    let root = host.inspect(id).unwrap().1;
    assert!(find(&root, &|n| n.kind == "keyboard").is_some(), "focus shows the keyboard");
    assert_eq!(host.status(id).unwrap()["focus"], "8");
    host.keyboard(id, KeyboardEvent::Text { text: "Ann".into() }).unwrap();
    assert_eq!(log(host), "Log: F K328.0 T:Ann");
    host.keyboard(id, KeyboardEvent::Key { key: "enter".into() }).unwrap();
    assert_eq!(log(host), "Log: F K328.0 T:Ann S B K0.0");
    let root = host.inspect(id).unwrap().1;
    assert!(find(&root, &|n| n.kind == "keyboard").is_none(), "return blurs a single-line input");
    assert_eq!(find(&root, &|n| n.id == "8").unwrap().value.as_deref(), Some("Ann"));
}

#[test]
fn animation_and_schedule_flow() {
    let dir = std::env::temp_dir().join(format!("onesim-anim-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let anim = alias(dir.join("fake-anim-guest"));

    let mut host = Host::new();
    let id = host.create_session(params(anim.to_str().unwrap())).unwrap();
    host.start_session(&id).unwrap();

    let root = host.inspect(&id).unwrap().1;
    let w0 = find(&root, &|n| n.id == "a.box").unwrap().frame.width;
    assert!((w0 - 40.0).abs() < 0.5, "initial width {w0}");
    assert!(find(&root, &|n| n.text.as_deref() == Some("Tick: 0")).is_some());
    assert!(!host.is_animating(&id));

    // Toggle starts a 400ms linear width animation (40 -> 200) and schedules a guest tick at +100ms.
    let (_, acted) = click(&mut host, &id, &labelled("button", "Toggle"));
    assert!(acted);
    let _ = host.inspect(&id).unwrap();
    assert!(host.is_animating(&id), "animation + schedule should be active");

    // Advance 200ms: guest tick fires at +100ms and box width is halfway (~120pt).
    host.wait(&id, 200.0).unwrap();
    let root = host.inspect(&id).unwrap().1;
    let w_mid = find(&root, &|n| n.id == "a.box").unwrap().frame.width;
    assert!(w_mid > 60.0 && w_mid < 180.0, "mid-flight width should interpolate, got {w_mid}");
    assert!(find(&root, &|n| n.text.as_deref() == Some("Tick: 1")).is_some(), "scheduled tick should have fired");
    assert!(host.is_animating(&id), "400ms animation should still be active at 200ms");

    // Advance another 300ms (total 500ms > 400ms): animation settles at 200pt.
    host.wait(&id, 300.0).unwrap();
    let root = host.inspect(&id).unwrap().1;
    let w_end = find(&root, &|n| n.id == "a.box").unwrap().frame.width;
    assert!((w_end - 200.0).abs() < 0.5, "settled width {w_end}");
    assert!(!host.is_animating(&id), "animation and schedule should have settled");

    // Waiting 1000ms while idle advances host clock to 1500ms; the next input must sync guest clock first.
    host.wait(&id, 1000.0).unwrap();
    let (_, acted) = click(&mut host, &id, &labelled("button", "Toggle"));
    assert!(acted);
    let root = host.inspect(&id).unwrap().1;
    assert!(find(&root, &|n| n.text.as_deref() == Some("Clock: 1500")).is_some(), "guest clock should sync to 1500ms before action");

    host.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

fn lifecycle_text(host: &mut Host, id: &str) -> String {
    let (_, root) = host.inspect(id).unwrap();
    find(&root, &|n| n.text.as_deref().is_some_and(|t| t.starts_with("Lifecycle:")))
        .and_then(|n| n.text.clone())
        .unwrap_or_default()
}

#[test]
fn scene_phase_steps_and_open_url_foregrounds() {
    let mut host = Host::new();
    let id = host.create_session(params(GUEST)).unwrap();
    // Not running yet: nothing to move.
    assert_eq!(host.set_scene_phase(&id, ScenePhase::Background).unwrap_err().code, ErrorCode::InvalidState);
    host.start_session(&id).unwrap();
    assert_eq!(host.scene_phase(&id).unwrap(), ScenePhase::Active);
    assert_eq!(host.status(&id).unwrap()["scene_phase"], "active");

    // active -> background goes through inactive, one message (and tree) per step.
    host.set_scene_phase(&id, ScenePhase::Background).unwrap();
    assert_eq!(lifecycle_text(&mut host, &id), "Lifecycle: inactive,background");
    assert_eq!(host.scene_phase(&id).unwrap(), ScenePhase::Background);
    assert_eq!(host.status(&id).unwrap()["scene_phase"], "background");

    // A backgrounded app gets no touches or keys.
    let e = host.pointer(&id, PointerEvent::new(PointerKind::Click, 200.0, 400.0)).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidState);
    assert!(e.message.contains("background"), "{}", e.message);
    let e = host.keyboard(&id, KeyboardEvent::Text { text: "x".into() }).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidState);

    // Opening a URL brings the app to the front: it gets the URL while inactive, then becomes active.
    host.open_url(&id, "app://item/7?q=ü").unwrap();
    assert_eq!(lifecycle_text(&mut host, &id), "Lifecycle: inactive,background,inactive,url:app://item/7?q=ü,active");
    assert_eq!(host.scene_phase(&id).unwrap(), ScenePhase::Active);

    // While active the URL arrives directly; the same phase again sends nothing.
    host.open_url(&id, "other:x").unwrap();
    host.set_scene_phase(&id, ScenePhase::Active).unwrap();
    assert_eq!(lifecycle_text(&mut host, &id), "Lifecycle: inactive,background,inactive,url:app://item/7?q=ü,active,url:other:x");

    // Inactive (e.g. Control Center down) also blocks input; a URL then just activates.
    host.set_scene_phase(&id, ScenePhase::Inactive).unwrap();
    assert_eq!(host.pointer(&id, PointerEvent::new(PointerKind::Click, 1.0, 1.0)).unwrap_err().code, ErrorCode::InvalidState);
    host.open_url(&id, "app://z").unwrap();
    assert!(lifecycle_text(&mut host, &id).ends_with(",inactive,url:app://z,active"));
    assert!(host.pointer(&id, PointerEvent::new(PointerKind::Click, 1.0, 1.0)).is_ok());

    // Not a URL (no scheme): rejected before reaching the guest.
    for bad in ["", "no-scheme", "://x", "1app:x", " app://x"] {
        assert_eq!(host.open_url(&id, bad).unwrap_err().code, ErrorCode::BadRequest, "{bad:?}");
    }
    // A long URL goes through intact.
    let long = format!("app://x/{}", "a".repeat(20_000));
    host.open_url(&id, &long).unwrap();
    assert!(lifecycle_text(&mut host, &id).ends_with(&format!("url:{long}")));
    host.stop_session(&id).unwrap();
}

#[test]
fn launch_url_arrives_after_the_first_tree() {
    let mut host = Host::new();
    let mut p = params(GUEST);
    p.launch_url = Some("app://cold".into());
    let id = host.create_session(p).unwrap();
    host.start_session(&id).unwrap();
    assert_eq!(lifecycle_text(&mut host, &id), "Lifecycle: url:app://cold");
    assert_eq!(host.scene_phase(&id).unwrap(), ScenePhase::Active);

    let mut bad = params(GUEST);
    bad.launch_url = Some("nope".into());
    assert_eq!(host.create_session(bad).unwrap_err().code, ErrorCode::BadRequest);
}

#[test]
fn react_native_takes_scene_phases_and_urls() {
    let dir = std::env::temp_dir().join(format!("onesim-rn-phase-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rn = alias(dir.join("fake-rn-guest"));
    let mut host = Host::new();
    let p = serde_json::json!({"framework": "expo", "app_path": rn, "prebuilt": true, "metroUrl": "http://localhost:1"});
    let id = host.create_session(serde_json::from_value(p).unwrap()).unwrap();
    host.start_session(&id).unwrap();
    // React Native: AppState follows the scene phase (through inactive, as iOS does).
    host.set_scene_phase(&id, ScenePhase::Background).unwrap();
    assert_eq!(host.scene_phase(&id).unwrap(), ScenePhase::Background);
    // A URL brings it forward first.
    host.open_url(&id, "app://y").unwrap();
    assert_eq!(host.scene_phase(&id).unwrap(), ScenePhase::Active);
    // React Native (iOS) takes URLs through Linking: the guest gets `open_url`; a non-URL is refused before it.
    host.open_url(&id, "app://x").unwrap();
    assert_eq!(host.open_url(&id, "nope").unwrap_err().code, ErrorCode::BadRequest);
    host.stop_session(&id).unwrap();
}

#[test]
fn launch_url_is_for_swiftui_and_ios_react_native() {
    let mut host = Host::new();
    let rn = |platform: &str| serde_json::from_value::<CreateSessionParams>(serde_json::json!({"framework": "expo", "platform": platform,
        "app_path": "x", "prebuilt": true, "metroUrl": "http://localhost:1", "launch_url": "app://deep/link"})).unwrap();
    assert!(host.create_session(rn("ios")).is_ok());
    assert_eq!(host.create_session(rn("android")).unwrap_err().code, ErrorCode::Unsupported);
    let mut compose = params(GUEST);
    compose.framework = "compose".into();
    compose.launch_url = Some("app://x".into());
    assert_eq!(host.create_session(compose).unwrap_err().code, ErrorCode::Unsupported);
}

#[test]
fn json_api_scene_phase_and_open_url() {
    let mut host = Host::new();
    let mut out = Vec::new();
    let guest = serde_json::Value::from(GUEST);
    let input = format!(
        r#"{{"id":1,"method":"hello","params":{{"protocol_version":1}}}}
{{"id":2,"method":"create_session","params":{{"framework":"swiftui","app_path":{guest}}}}}
{{"id":3,"method":"start_session","params":{{"session_id":"s1"}}}}
{{"id":4,"method":"set_scene_phase","params":{{"session_id":"s1","phase":"background"}}}}
{{"id":5,"method":"open_url","params":{{"session_id":"s1","url":"app://v1"}}}}
{{"id":6,"method":"set_scene_phase","params":{{"session_id":"s1","phase":"sleeping"}}}}
{{"id":7,"method":"get_session_status","params":{{"session_id":"s1"}}}}
{{"id":8,"method":"shutdown"}}
"#
    );
    host.serve(input.as_bytes(), &mut out).unwrap();
    let lines: Vec<serde_json::Value> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines[3]["result"]["scene_phase"], "background", "{}", lines[3]);
    assert_eq!(lines[4]["result"]["scene_phase"], "active", "{}", lines[4]);
    assert_eq!(lines[5]["error"]["code"], "bad_request");
    assert_eq!(lines[6]["result"]["scene_phase"], "active");
}

#[test]
fn leaving_the_foreground_cancels_a_held_touch() {
    let mut host = Host::new();
    let id = host.create_session(params(GUEST)).unwrap();
    host.start_session(&id).unwrap();
    let (_, root) = host.inspect(&id).unwrap();
    let f = find(&root, &|n| n.text.as_deref() == Some("Hold")).unwrap().frame;
    let (x, y) = (f.x + f.width / 2.0, f.y + f.height / 2.0);
    host.pointer(&id, PointerEvent::new(PointerKind::Down, x, y)).unwrap();
    assert_eq!(lifecycle_text(&mut host, &id), "Lifecycle: gesture:start");
    // iOS cancels the touch as the app resigns active; nothing is left for later ticks to report.
    host.set_scene_phase(&id, ScenePhase::Background).unwrap();
    assert_eq!(lifecycle_text(&mut host, &id), "Lifecycle: gesture:start,gesture:cancel,inactive,background");
    host.wait(&id, 2000.0).unwrap();
    assert_eq!(lifecycle_text(&mut host, &id), "Lifecycle: gesture:start,gesture:cancel,inactive,background");
    // Back in front, the lifted finger finds no touch to end.
    host.set_scene_phase(&id, ScenePhase::Active).unwrap();
    host.pointer(&id, PointerEvent::new(PointerKind::Up, x, y)).unwrap();
    assert!(!lifecycle_text(&mut host, &id).contains("gesture:end"));
    host.stop_session(&id).unwrap();
}

#[test]
fn interactive_controls_and_reload_reset_guest_cleanly() {
    use onesim_host::HostEvent;
    let mut host = Host::new();
    let id = host.create_session(params(GUEST)).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    host.events(&id).unwrap().subscribe_typed(tx);
    host.start_session(&id).unwrap();

    // Dynamic Type and iOS version updates succeed and keep running.
    host.set_dynamic_type(&id, DynamicTypeSize::Accessibility2).unwrap();
    host.set_os_version(&id, IosVersion::Ios26).unwrap();
    assert_eq!(host.status(&id).unwrap()["os_version"], "26.5");

    // Increment counter so tree version advances past 1.
    let (_, root) = host.inspect(&id).unwrap();
    let f = find(&root, &|n| n.role.as_deref() == Some("button")).unwrap().frame;
    host.pointer(&id, PointerEvent::new(PointerKind::Click, f.x + f.width / 2.0, f.y + f.height / 2.0)).unwrap();
    let (v_before, root) = host.inspect(&id).unwrap();
    assert!(v_before > 1);
    assert!(find(&root, &|n| n.text.as_deref() == Some("Count: 1")).is_some());

    // Record and clear errors.
    host.record_error(&id, "build", "compile oops".into()).unwrap();
    assert!(host.errors(&id).unwrap().iter().any(|e| e.source == "build" && e.message == "compile oops"));
    host.clear_errors(&id).unwrap();
    assert!(host.errors(&id).unwrap().is_empty());

    // Reload via prepare_reload + apply_reload: restarts process, accepts tree v1 again, clears build errors, no spurious crash.
    host.record_error(&id, "build", "stale error".into()).unwrap();
    let plan = host.prepare_reload(&id).unwrap();
    let bin = plan.build().unwrap();
    host.apply_reload(&id, bin).unwrap();
    assert_eq!(host.state(&id).unwrap(), State::Running);
    let (_, root) = host.inspect(&id).unwrap();
    assert!(find(&root, &|n| n.text.as_deref() == Some("Count: 0")).is_some());
    assert!(!host.errors(&id).unwrap().iter().any(|e| e.source == "build"));

    // Also test synchronous reload_session.
    host.pointer(&id, PointerEvent::new(PointerKind::Click, f.x + f.width / 2.0, f.y + f.height / 2.0)).unwrap();
    host.reload_session(&id).unwrap();
    let (_, root) = host.inspect(&id).unwrap();
    assert!(find(&root, &|n| n.text.as_deref() == Some("Count: 0")).is_some());

    // Drain events and ensure no spurious "crashed" stopped event was emitted across reloads.
    while let Ok(ev) = rx.try_recv() {
        if let HostEvent::RuntimeStopped { reason } = ev {
            assert_ne!(reason, "crashed", "reload must not emit a crashed stop event");
        }
    }
    host.stop_session(&id).unwrap();
}

#[test]
fn switch_platform_updates_device_and_rejects_invalid() {
    let dir = std::env::temp_dir().join(format!("onesim-rn-switch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rn = alias(dir.join("fake-rn-switch"));
    let mut host = Host::new();

    // Non-RN session rejects switch_platform; Android session rejects set_os_version.
    let sid = host.create_session(params(GUEST)).unwrap();
    assert_eq!(host.switch_platform(&sid, "android").unwrap_err().code, ErrorCode::Unsupported);

    let p = serde_json::json!({"framework": "expo", "app_path": rn, "prebuilt": true, "metroUrl": "http://localhost:1"});
    let id = host.create_session(serde_json::from_value(p).unwrap()).unwrap();
    assert_eq!(host.switch_platform(&id, "web").unwrap_err().code, ErrorCode::BadRequest);
    host.start_session(&id).unwrap();
    assert_eq!(host.status(&id).unwrap()["platform"], "ios");

    host.switch_platform(&id, "android").unwrap();
    let st = host.status(&id).unwrap();
    assert_eq!(st["platform"], "android");
    assert_eq!(st["device"], "pixel-10a");
    assert_eq!(host.state(&id).unwrap(), State::Running);
    assert_eq!(host.set_os_version(&id, IosVersion::Ios27).unwrap_err().code, ErrorCode::Unsupported);

    host.switch_platform(&id, "ios").unwrap();
    let st = host.status(&id).unwrap();
    assert_eq!(st["platform"], "ios");
    assert_eq!(st["device"], "iphone-18-pro");

    host.stop_session(&id).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
