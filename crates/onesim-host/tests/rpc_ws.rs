//! v2 API (docs/api.md) over a real WebSocket against the fake guest.

use base64::Engine;
use serde_json::{json, Value};
use onesim_host::{serve_ws, Server};
use std::net::TcpStream;
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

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

struct Client {
    ws: WebSocket<TcpStream>,
    next: u64,
    notes: Vec<Value>,
}

impl Client {
    fn connect(addr: &str) -> Self {
        let stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let (ws, _) = tungstenite::client(format!("ws://{addr}/"), stream).unwrap();
        Self { ws, next: 1, notes: vec![] }
    }

    fn read(&mut self) -> Value {
        loop {
            if let Message::Text(t) = self.ws.read().expect("socket read") {
                return serde_json::from_str(t.as_str()).unwrap();
            }
        }
    }

    /// Result, or the whole error object. Notifications that arrive meanwhile are kept.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        let id = self.next;
        self.next += 1;
        self.ws.send(Message::text(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string())).unwrap();
        loop {
            let m = self.read();
            if m["id"] == id {
                return m.get("result").cloned().ok_or(m["error"].clone());
            }
            self.notes.push(m);
        }
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params).unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    fn code(&mut self, method: &str, params: Value) -> String {
        self.call(method, params).unwrap_err()["data"]["code"].as_str().unwrap().to_string()
    }

    /// The next notification named `name` satisfying `pred` (looking at those already received first).
    fn event(&mut self, name: &str, pred: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(i) = self.notes.iter().position(|n| n["params"]["name"] == name && pred(&n["params"]["data"])) {
                return self.notes.remove(i)["params"].take();
            }
            assert!(Instant::now() < end, "no {name} event; got {:?}", self.notes);
            let m = self.read();
            self.notes.push(m);
        }
    }
}

fn start() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || serve_ws(listener, Server::new()));
    addr
}

fn init(c: &mut Client) -> Value {
    c.ok("initialize", json!({"protocolVersion": "2.0", "client": {"name": "test"}}))
}

fn find(n: &Value, text: &str) -> bool {
    n["text"] == text || n["children"].as_array().is_some_and(|k| k.iter().any(|c| find(c, text)))
}

fn button(n: &Value) -> Option<&Value> {
    if n["role"] == "button" {
        return Some(n);
    }
    n["children"].as_array()?.iter().find_map(button)
}

#[test]
fn android_expo_session_uses_the_android_profile() {
    let mut c = Client::connect(&start());
    init(&mut c);
    let r = c.ok("session.create", json!({"framework": "expo", "platform": "android"}));
    let id = &r["sessionId"];
    let info = c.ok("session.get", json!({"sessionId": id}));
    assert_eq!(info["framework"], "react-native");
    assert_eq!(info["platform"], "android");
    assert_eq!(info["osVersion"], "17");
    assert_eq!(c.code("app.continueUserActivity", json!({"sessionId": id, "activityType": "app.message"})), "unsupported");
    assert_eq!(info["device"], "Pixel 10a");
    assert_eq!(info["scale"], 2.625);
    assert_eq!(c.code("device.set", json!({"sessionId": id, "device": "iPhone 18 Pro"})), "unsupported");
    assert_eq!(c.ok("session.get", json!({"sessionId": id}))["device"], "Pixel 10a");
}

#[test]
fn session_lifecycle_over_websocket() {
    let mut c = Client::connect(&start());
    assert_eq!(c.code("session.list", json!({})), "invalid_state"); // initialize first
    assert_eq!(c.code("initialize", json!({"protocolVersion": "3.0"})), "protocol_version");
    let caps = init(&mut c);
    assert_eq!(caps["protocolVersion"], "2.0");
    assert!(caps["capabilities"]["methods"].as_array().unwrap().contains(&json!("input.tap")));
    assert_eq!(c.code("nope.nothing", json!({})), "method_not_found");

    let r = c.ok("session.create", json!({"framework": "swiftui", "device": "iPhone 17 Pro", "appPath": GUEST, "load": true}));
    assert_eq!((r["sessionId"].as_str(), r["status"].as_str()), (Some("s1"), Some("running")));
    assert_eq!(c.ok("session.get", json!({"sessionId": "s1"}))["device"], "iPhone 17 Pro");
    assert_eq!(c.code("session.create", json!({"framework": "swiftui", "device": "Nokia 3310", "appPath": GUEST})), "unsupported");

    let sub = c.ok("events.subscribe", json!({"sessionId": "s1", "since": 0}));
    assert!(sub["subscribed"].as_bool().unwrap());
    c.event("runtime.ready", |_| true);
    c.event("bundle.loaded", |d| d["url"] == "http://fake");
    let v1 = c.ok("render.tree", json!({"sessionId": "s1"}))["treeVersion"].as_u64().unwrap();

    let tap = c.ok("input.tap", json!({"sessionId": "s1", "label": "Increment"}));
    assert!(!tap["hit"].is_null());
    c.event("render.updated", |d| d["treeVersion"].as_u64().unwrap() > v1);
    let tree = c.ok("render.tree", json!({"sessionId": "s1"}));
    assert!(tree["treeVersion"].as_u64().unwrap() > v1);
    assert!(find(&tree["root"], "Count: 1"));
    let btn = button(&tree["root"]).expect("a button");
    let (x, y) = (btn["frame"]["x"].as_f64().unwrap() + 1.0, btn["frame"]["y"].as_f64().unwrap() + 1.0);
    let inspected = c.ok("render.inspect", json!({"sessionId": "s1", "x": x, "y": y}));
    assert!(inspected["path"].as_array().unwrap().len() >= 2);

    let shot = c.ok("render.screenshot", json!({"sessionId": "s1", "width": 201}));
    let png = base64::engine::general_purpose::STANDARD.decode(shot["data"].as_str().unwrap()).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(shot["width"], 201);

    assert_eq!(c.ok("runtime.pause", json!({"sessionId": "s1"}))["status"], "paused");
    c.event("runtime.paused", |_| true);
    assert_eq!(c.code("input.tap", json!({"sessionId": "s1", "label": "Increment"})), "invalid_state");
    assert_eq!(c.code("runtime.reload", json!({"sessionId": "s1"})), "unsupported"); // swiftui
    assert!(c.ok("render.screenshot", json!({"sessionId": "s1"}))["data"].is_string()); // last frame
    assert_eq!(c.ok("runtime.resume", json!({"sessionId": "s1"}))["status"], "running");
    assert!(!c.ok("input.tap", json!({"sessionId": "s1", "element": btn["id"]}))["hit"].is_null());
    assert_eq!(c.code("modules.list", json!({"sessionId": "s1"})), "unsupported");

    c.ok("session.destroy", json!({"sessionId": "s1"}));
    assert_eq!(c.event("runtime.stopped", |_| true)["data"]["reason"], "stopped");
    assert_eq!(c.code("session.get", json!({"sessionId": "s1"})), "not_found");
    assert!(c.ok("session.list", json!({}))["sessions"].as_array().unwrap().is_empty());
}

#[test]
fn reconnect_replays_since_and_modules() {
    let addr = start();
    let rn = alias(std::env::temp_dir().join(format!("onesim-rn-ws-{}", std::process::id()))); // the guest serves a React Native tree when named "*rn*"

    let mut a = Client::connect(&addr);
    init(&mut a);
    a.ok("session.create", json!({"framework": "expo", "appPath": rn, "prebuilt": true, "load": true}));
    a.ok("events.subscribe", json!({"sessionId": "s1", "since": 0}));
    a.event("runtime.ready", |_| true);
    let seen = a.event("bundle.loaded", |_| true)["seq"].as_u64().unwrap();
    let mods = a.ok("modules.list", json!({"sessionId": "s1"}));
    assert_eq!(mods["modules"][0]["name"], "clipboard");
    a.ok("modules.simulate", json!({"sessionId": "s1", "module": "clipboard", "state": {"text": "hi"}}));
    a.ok("input.tap", json!({"sessionId": "s1", "x": 200, "y": 300}));
    drop(a); // connection lost

    let mut b = Client::connect(&addr);
    init(&mut b);
    let sub = b.ok("events.subscribe", json!({"sessionId": "s1", "since": seen, "names": ["render.updated"]}));
    assert!(sub["lastSeq"].as_u64().unwrap() >= seen);
    let first = b.event("render.updated", |_| true);
    assert!(first["seq"].as_u64().unwrap() > seen); // nothing at or before `since` is replayed again
    assert!(b.notes.iter().all(|n| n["params"]["name"] == "render.updated"));
    b.ok("session.destroy", json!({"sessionId": "s1"}));
    let _ = std::fs::remove_file(rn);
}

#[test]
fn scene_phase_and_open_url_over_websocket() {
    let mut c = Client::connect(&start());
    let caps = init(&mut c);
    let methods = caps["capabilities"]["methods"].as_array().unwrap();
    assert!(methods.contains(&json!("app.setScenePhase")) && methods.contains(&json!("app.openURL")));

    let r = c.ok("session.create", json!({"framework": "swiftui", "appPath": GUEST, "launchURL": "app://cold", "load": true}));
    let sid = r["sessionId"].clone();
    assert!(find(&c.ok("render.tree", json!({"sessionId": sid}))["root"], "Lifecycle: url:app://cold"));
    assert_eq!(c.ok("session.get", json!({"sessionId": sid}))["scenePhase"], "active");

    assert_eq!(c.ok("app.setScenePhase", json!({"sessionId": sid, "phase": "background"}))["phase"], "background");
    assert_eq!(c.ok("session.get", json!({"sessionId": sid}))["scenePhase"], "background");
    assert_eq!(c.code("input.tap", json!({"sessionId": sid, "label": "Increment"})), "invalid_state");
    assert_eq!(c.ok("app.openURL", json!({"sessionId": sid, "url": "app://warm"}))["phase"], "active");
    let tree = c.ok("render.tree", json!({"sessionId": sid}));
    assert!(find(&tree["root"], "Lifecycle: url:app://cold,inactive,background,inactive,url:app://warm,active"), "{tree}");
    assert_eq!(c.ok("session.get", json!({"sessionId": sid}))["scenePhase"], "active");

    assert_eq!(c.code("app.setScenePhase", json!({"sessionId": sid, "phase": "asleep"})), "bad_request");
    assert_eq!(c.code("app.setScenePhase", json!({"sessionId": sid})), "bad_request");
    assert_eq!(c.code("app.openURL", json!({"sessionId": sid})), "bad_request");
    assert_eq!(c.code("app.openURL", json!({"sessionId": sid, "url": "nope"})), "bad_request");
    assert_eq!(c.code("app.openURL", json!({"sessionId": "s99", "url": "app://x"})), "not_found");
    assert_eq!(c.code("session.create", json!({"framework": "swiftui", "appPath": GUEST, "launchURL": "x"})), "bad_request");
    // React Native takes a launch URL on iOS only (Linking.getInitialURL).
    assert_eq!(c.code("session.create", json!({"framework": "expo", "platform": "android", "launchURL": "app://x"})), "unsupported");
}

#[test]
fn user_activity_over_websocket() {
    let mut c = Client::connect(&start());
    let caps = init(&mut c);
    assert!(caps["capabilities"]["methods"].as_array().unwrap().contains(&json!("app.continueUserActivity")));
    assert!(caps["capabilities"]["events"].as_array().unwrap().contains(&json!("user_activity.changed")));

    let session = c.ok("session.create", json!({"framework": "swiftui", "appPath": GUEST, "load": true}));
    let sid = &session["sessionId"];
    c.ok("events.subscribe", json!({"sessionId": sid, "names": ["user_activity.changed"]}));
    c.ok("app.setScenePhase", json!({"sessionId": sid, "phase": "background"}));
    let attrs = json!({"title": "Résumé", "userInfo": {"message": [null, {"text": "مرحبا"}]}});
    let method = "app.continueUserActivity";
    assert_eq!(c.ok(method, json!({"sessionId": sid, "activityType": "app.試", "attributes": attrs}))["phase"], "active");
    let root = c.ok("render.tree", json!({"sessionId": sid}));
    assert!(find(&root["root"], "Lifecycle: inactive,background,inactive,activity:app.試,active"), "{root}");
    let event = c.event("user_activity.changed", |d| d["activityType"] == "app.試");
    assert_eq!(event["data"], json!({"id": "activity", "activityType": "app.試", "active": true, "attributes": attrs}));

    assert_eq!(c.ok(method, json!({"sessionId": sid, "activityType": "app.noAttributes"}))["phase"], "active");
    let event = c.event("user_activity.changed", |d| d["activityType"] == "app.noAttributes");
    assert_eq!(event["data"]["attributes"], json!({}));
    assert_eq!(c.code(method, json!({"sessionId": sid, "activityType": ""})), "bad_request");
    assert_eq!(c.code(method, json!({"sessionId": sid})), "bad_request");
    assert_eq!(c.code(method, json!({"sessionId": sid, "activityType": "app.message", "attributes": []})), "bad_request");
    assert_eq!(c.code(method, json!({"sessionId": "s99", "activityType": "app.message"})), "not_found");
    c.ok("session.destroy", json!({"sessionId": sid}));
}

#[test]
fn a_paused_guest_gets_its_tick_when_it_resumes() {
    let dir = std::env::temp_dir().join(format!("onesim-ws-anim-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let anim = alias(dir.join("fake-anim-guest"));
    let mut c = Client::connect(&start());
    init(&mut c);
    c.ok("session.create", json!({"framework": "swiftui", "appPath": anim, "load": true}));
    let tree = c.ok("render.tree", json!({"sessionId": "s1"}));
    assert!(find(&tree["root"], "Tick: 0"));
    // Toggle asks for a guest tick 100 ms on.
    c.ok("input.tap", json!({"sessionId": "s1", "label": "Toggle"}));
    assert_eq!(c.ok("runtime.pause", json!({"sessionId": "s1"}))["status"], "paused");
    // The tick comes due while the guest is stopped: it is written to the guest, and nobody waits for the answer.
    let started = Instant::now();
    let r = c.ok("runtime.tick", json!({"sessionId": "s1", "dtMs": 200}));
    assert!(started.elapsed() < Duration::from_secs(1), "a stopped guest is not waited for");
    assert_eq!(r["clockMs"], 200.0);
    assert!(find(&c.ok("render.tree", json!({"sessionId": "s1"}))["root"], "Tick: 0"));
    // Resumed, it handles the tick it missed.
    c.ok("runtime.resume", json!({"sessionId": "s1"}));
    let end = Instant::now() + Duration::from_secs(5);
    while !find(&c.ok("render.tree", json!({"sessionId": "s1"}))["root"], "Tick: 1") {
        assert!(Instant::now() < end, "the missed tick never reached the guest");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(find(&c.ok("render.tree", json!({"sessionId": "s1"}))["root"], "Clock: 200"));
}
