use crate::metro::MetroServer;
use crate::project::{self, DetectedProject};
use anyhow::{bail, Context, Result};
use onesim_host::Host;
use onesim_protocol::{
    Appearance, CreateSessionParams, KeyboardEvent, PointerEvent, PointerKind, ScenePhase, UiNode,
};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct Flow {
    pub version: u32,
    pub app: Option<String>,
    pub framework: Option<String>,
    pub platform: Option<String>,
    pub root_view: Option<String>,
    pub device: Option<String>,
    pub appearance: Option<String>,
    pub allow_errors: bool,
    pub steps: Vec<FlowStep>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FlowStep {
    Click {
        label: Option<String>,
        x: Option<f64>,
        y: Option<f64>,
    },
    DoubleClick {
        label: Option<String>,
        x: Option<f64>,
        y: Option<f64>,
    },
    LongPress {
        label: Option<String>,
        x: Option<f64>,
        y: Option<f64>,
    },
    Type {
        text: String,
    },
    Key {
        key: String,
    },
    Scroll {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
    },
    Drag {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
    },
    Wait {
        ms: f64,
    },
    Appearance {
        mode: String,
    },
    OpenUrl {
        url: String,
    },
    ScenePhase {
        phase: String,
    },
    AssertText {
        contains: String,
    },
    AssertAbsent {
        text: String,
    },
    Screenshot {
        path: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct FlowOverrides {
    pub app: Option<String>,
    pub url: Option<String>,
    pub platform: Option<String>,
    pub device: Option<String>,
    pub screenshot_dir: Option<PathBuf>,
    pub allow_errors: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FlowReport {
    pub steps_run: usize,
    pub screenshots: Vec<PathBuf>,
}

impl Flow {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path).with_context(|| format!("reading flow {}", path.display()))?;
        let val: Value = serde_json::from_str(&raw).with_context(|| format!("parsing flow {}", path.display()))?;
        let flow = Self::from_json(&val).with_context(|| format!("parsing flow {}", path.display()))?;
        flow.validate()?;
        Ok(flow)
    }

    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        let body = serde_json::to_string_pretty(&self.to_json())?;
        fs::write(path, format!("{body}\n")).with_context(|| format!("writing flow {}", path.display()))
    }

    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("version".into(), Value::from(self.version));
        insert_opt_str(&mut m, "app", self.app.as_deref());
        insert_opt_str(&mut m, "framework", self.framework.as_deref());
        insert_opt_str(&mut m, "platform", self.platform.as_deref());
        insert_opt_str(&mut m, "root_view", self.root_view.as_deref());
        insert_opt_str(&mut m, "device", self.device.as_deref());
        insert_opt_str(&mut m, "appearance", self.appearance.as_deref());
        if self.allow_errors {
            m.insert("allow_errors".into(), Value::Bool(true));
        }
        m.insert("steps".into(), Value::Array(self.steps.iter().map(FlowStep::to_json).collect()));
        Value::Object(m)
    }

    pub fn from_json(v: &Value) -> Result<Self> {
        let m = json_obj(v, "flow")?;
        let version = opt_u32(m, "version", 1, "flow")?;
        let steps_arr = m
            .get("steps")
            .and_then(Value::as_array)
            .context("flow: missing or non-array `steps`")?;
        let steps = steps_arr
            .iter()
            .enumerate()
            .map(|(i, item)| FlowStep::from_json(item).with_context(|| format!("step {}", i + 1)))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            version,
            app: opt_str(m, "app", "flow")?,
            framework: opt_str(m, "framework", "flow")?,
            platform: opt_str(m, "platform", "flow")?,
            root_view: opt_str(m, "root_view", "flow")?,
            device: opt_str(m, "device", "flow")?,
            appearance: opt_str(m, "appearance", "flow")?,
            allow_errors: opt_bool(m, "allow_errors", false, "flow")?,
            steps,
        })
    }

    pub fn validate(&self) -> Result<()> {
        if self.version != 1 {
            bail!("unsupported flow version {} (expected 1)", self.version);
        }
        if let Some(mode) = &self.appearance {
            parse_appearance(mode)?;
        }
        if self.steps.is_empty() {
            bail!("flow has no steps");
        }
        for (i, step) in self.steps.iter().enumerate() {
            let n = i + 1;
            match step {
                FlowStep::Click { label, x, y }
                | FlowStep::DoubleClick { label, x, y }
                | FlowStep::LongPress { label, x, y } => {
                    validate_target(n, label.as_deref(), *x, *y)?;
                }
                FlowStep::Wait { ms } => {
                    if !ms.is_finite() || *ms < 0.0 {
                        bail!("step {n}: wait ms must be finite and >= 0 (got {ms})");
                    }
                }
                FlowStep::Scroll { x, y, dx, dy } | FlowStep::Drag { x, y, dx, dy } => {
                    if ![x, y, dx, dy].iter().all(|v| v.is_finite()) {
                        bail!("step {n}: scroll/drag coordinates must be finite");
                    }
                }
                FlowStep::Appearance { mode } => {
                    parse_appearance(mode).with_context(|| format!("step {n}"))?;
                }
                FlowStep::ScenePhase { phase } => {
                    phase.parse::<ScenePhase>().map_err(anyhow::Error::msg).with_context(|| format!("step {n}"))?;
                }
                FlowStep::AssertText { contains } => {
                    if contains.is_empty() {
                        bail!("step {n}: assert_text `contains` must not be empty");
                    }
                }
                FlowStep::AssertAbsent { text } => {
                    if text.is_empty() {
                        bail!("step {n}: assert_absent `text` must not be empty");
                    }
                }
                FlowStep::Screenshot { path } => {
                    if path.trim().is_empty() {
                        bail!("step {n}: screenshot `path` must not be empty");
                    }
                }
                FlowStep::Key { key } if key.is_empty() => bail!("step {n}: key must not be empty"),
                FlowStep::OpenUrl { url } if url.trim().is_empty() => bail!("step {n}: open_url must not be empty"),
                FlowStep::Type { .. } | FlowStep::Key { .. } | FlowStep::OpenUrl { .. } => {}
            }
        }
        Ok(())
    }

    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn to_cli_command(&self, flow_path: &Path) -> String {
        let p = flow_path.to_string_lossy();
        if p.contains(char::is_whitespace) {
            format!("onesim test {p:?}")
        } else {
            format!("onesim test {p}")
        }
    }
}

impl FlowStep {
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        match self {
            Self::Click { label, x, y } => insert_target(&mut m, "click", label.as_deref(), *x, *y),
            Self::DoubleClick { label, x, y } => insert_target(&mut m, "double_click", label.as_deref(), *x, *y),
            Self::LongPress { label, x, y } => insert_target(&mut m, "long_press", label.as_deref(), *x, *y),
            Self::Type { text } => insert_kv_str(&mut m, "type", "text", text),
            Self::Key { key } => insert_kv_str(&mut m, "key", "key", key),
            Self::Scroll { x, y, dx, dy } => insert_motion(&mut m, "scroll", *x, *y, *dx, *dy),
            Self::Drag { x, y, dx, dy } => insert_motion(&mut m, "drag", *x, *y, *dx, *dy),
            Self::Wait { ms } => {
                m.insert("op".into(), Value::from("wait"));
                m.insert("ms".into(), Value::from(*ms));
            }
            Self::Appearance { mode } => insert_kv_str(&mut m, "appearance", "mode", mode),
            Self::OpenUrl { url } => insert_kv_str(&mut m, "open_url", "url", url),
            Self::ScenePhase { phase } => insert_kv_str(&mut m, "scene_phase", "phase", phase),
            Self::AssertText { contains } => insert_kv_str(&mut m, "assert_text", "contains", contains),
            Self::AssertAbsent { text } => insert_kv_str(&mut m, "assert_absent", "text", text),
            Self::Screenshot { path } => insert_kv_str(&mut m, "screenshot", "path", path),
        }
        Value::Object(m)
    }

    pub fn from_json(v: &Value) -> Result<Self> {
        let m = json_obj(v, "step")?;
        let op = req_str(m, "op", "step")?;
        let ctx = format!("op {op:?}");
        Ok(match op.as_str() {
            "click" => {
                let (label, x, y) = parse_target_fields(m, &ctx)?;
                Self::Click { label, x, y }
            }
            "double_click" => {
                let (label, x, y) = parse_target_fields(m, &ctx)?;
                Self::DoubleClick { label, x, y }
            }
            "long_press" => {
                let (label, x, y) = parse_target_fields(m, &ctx)?;
                Self::LongPress { label, x, y }
            }
            "type" => Self::Type { text: req_str(m, "text", &ctx)? },
            "key" => Self::Key { key: req_str(m, "key", &ctx)? },
            "scroll" => {
                let (x, y, dx, dy) = parse_motion_fields(m, &ctx)?;
                Self::Scroll { x, y, dx, dy }
            }
            "drag" => {
                let (x, y, dx, dy) = parse_motion_fields(m, &ctx)?;
                Self::Drag { x, y, dx, dy }
            }
            "wait" => Self::Wait { ms: req_f64(m, "ms", &ctx)? },
            "appearance" => Self::Appearance { mode: req_str(m, "mode", &ctx)? },
            "open_url" => Self::OpenUrl { url: req_str(m, "url", &ctx)? },
            "scene_phase" => Self::ScenePhase { phase: req_str(m, "phase", &ctx)? },
            "assert_text" => Self::AssertText { contains: req_str(m, "contains", &ctx)? },
            "assert_absent" => Self::AssertAbsent { text: req_str(m, "text", &ctx)? },
            "screenshot" => Self::Screenshot { path: req_str(m, "path", &ctx)? },
            _ => bail!("unknown step op {op:?}"),
        })
    }
}

fn json_obj<'a>(v: &'a Value, ctx: &str) -> Result<&'a Map<String, Value>> {
    v.as_object().with_context(|| format!("{ctx}: expected JSON object"))
}

fn req_str(m: &Map<String, Value>, key: &str, ctx: &str) -> Result<String> {
    m.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .with_context(|| format!("{ctx}: missing or non-string field `{key}`"))
}

fn opt_str(m: &Map<String, Value>, key: &str, ctx: &str) -> Result<Option<String>> {
    match m.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_string()))
            .with_context(|| format!("{ctx}: field `{key}` must be a string")),
    }
}

fn req_f64(m: &Map<String, Value>, key: &str, ctx: &str) -> Result<f64> {
    m.get(key)
        .and_then(Value::as_f64)
        .with_context(|| format!("{ctx}: missing or non-numeric field `{key}`"))
}

fn opt_f64(m: &Map<String, Value>, key: &str, ctx: &str) -> Result<Option<f64>> {
    match m.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .map(Some)
            .with_context(|| format!("{ctx}: field `{key}` must be a number")),
    }
}

fn opt_bool(m: &Map<String, Value>, key: &str, default: bool, ctx: &str) -> Result<bool> {
    match m.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_bool().with_context(|| format!("{ctx}: field `{key}` must be a boolean")),
    }
}

fn opt_u32(m: &Map<String, Value>, key: &str, default: u32, ctx: &str) -> Result<u32> {
    match m.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .with_context(|| format!("{ctx}: field `{key}` must be a non-negative integer")),
    }
}

fn insert_opt_str(m: &mut Map<String, Value>, key: &str, val: Option<&str>) {
    if let Some(s) = val {
        m.insert(key.into(), Value::from(s));
    }
}

fn insert_kv_str(m: &mut Map<String, Value>, op: &str, key: &str, val: &str) {
    m.insert("op".into(), Value::from(op));
    m.insert(key.into(), Value::from(val));
}

fn insert_target(m: &mut Map<String, Value>, op: &str, label: Option<&str>, x: Option<f64>, y: Option<f64>) {
    m.insert("op".into(), Value::from(op));
    insert_opt_str(m, "label", label);
    if let Some(xv) = x {
        m.insert("x".into(), Value::from(xv));
    }
    if let Some(yv) = y {
        m.insert("y".into(), Value::from(yv));
    }
}

fn insert_motion(m: &mut Map<String, Value>, op: &str, x: f64, y: f64, dx: f64, dy: f64) {
    m.insert("op".into(), Value::from(op));
    m.insert("x".into(), Value::from(x));
    m.insert("y".into(), Value::from(y));
    m.insert("dx".into(), Value::from(dx));
    m.insert("dy".into(), Value::from(dy));
}

fn parse_target_fields(m: &Map<String, Value>, ctx: &str) -> Result<(Option<String>, Option<f64>, Option<f64>)> {
    Ok((opt_str(m, "label", ctx)?, opt_f64(m, "x", ctx)?, opt_f64(m, "y", ctx)?))
}

fn parse_motion_fields(m: &Map<String, Value>, ctx: &str) -> Result<(f64, f64, f64, f64)> {
    Ok((
        req_f64(m, "x", ctx)?,
        req_f64(m, "y", ctx)?,
        req_f64(m, "dx", ctx)?,
        req_f64(m, "dy", ctx)?,
    ))
}

fn validate_target(step_num: usize, label: Option<&str>, x: Option<f64>, y: Option<f64>) -> Result<()> {
    let has_label = label.is_some_and(|l| !l.is_empty());
    let has_coords = match (x, y) {
        (Some(a), Some(b)) => {
            if !a.is_finite() || !b.is_finite() {
                bail!("step {step_num}: coordinates must be finite");
            }
            true
        }
        (None, None) => false,
        _ => bail!("step {step_num}: both x and y are required when specifying coordinates"),
    };
    if !has_label && !has_coords {
        bail!("step {step_num}: target needs `label` or `x`/`y` coordinates");
    }
    Ok(())
}

pub fn parse_appearance(mode: &str) -> Result<Appearance> {
    match mode.to_ascii_lowercase().as_str() {
        "light" => Ok(Appearance::Light),
        "dark" => Ok(Appearance::Dark),
        _ => bail!("unknown appearance {mode:?} (expected \"light\" or \"dark\")"),
    }
}

/// Collect visible non-empty text, labels, values, and accessibility identifiers in tree order.
pub fn collect_ui_texts(node: &UiNode) -> Vec<String> {
    fn walk(n: &UiNode, seen: &mut BTreeSet<String>, out: &mut Vec<String>) {
        let mut push = |s: &str| {
            let trimmed = s.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                out.push(trimmed.to_string());
            }
        };
        if let Some(t) = &n.text {
            push(t);
        }
        if let Some(l) = &n.label {
            push(l);
        }
        if let Some(v) = &n.value {
            push(v);
        }
        if let Some(id) = n.accessibility.as_ref().and_then(|a| a.identifier.as_deref()) {
            push(id);
        }
        for c in &n.children {
            walk(c, seen, out);
        }
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    walk(node, &mut seen, &mut out);
    out
}

pub fn run_flow(flow: &Flow, flow_dir: &Path, overrides: FlowOverrides) -> Result<FlowReport> {
    flow.validate()?;

    let target = resolve_app_target(flow, flow_dir, &overrides)?;
    let detected = project::detect(&target, flow.framework.as_deref())?;

    let mut _metro: Option<MetroServer> = None;
    let mut params = CreateSessionParams {
        framework: String::new(),
        platform: overrides.platform.clone().or_else(|| flow.platform.clone()).unwrap_or_else(|| "ios".into()),
        app_path: String::new(),
        root_view: flow.root_view.clone(),
        viewport: None,
        scale: None,
        appearance: flow.appearance.as_deref().map(parse_appearance).transpose()?,
        dynamic_type_size: None,
        device: overrides.device.clone().or_else(|| flow.device.clone()),
        os_version: None,
        prebuilt: false,
        metro_url: None,
        pasteboard: None,
        launch_url: None,
    };

    match detected {
        DetectedProject::MetroUrl(u) => {
            params.framework = "react-native".into();
            params.metro_url = Some(overrides.url.clone().unwrap_or(u));
        }
        DetectedProject::Expo { dir, kind } => {
            params.framework = "react-native".into();
            if let Some(u) = overrides.url.clone() {
                params.metro_url = Some(u);
            } else {
                let server = MetroServer::start(&dir, kind, None, Duration::from_secs(30))?;
                params.metro_url = Some(server.url().to_string());
                _metro = Some(server);
            }
        }
        DetectedProject::SwiftUi { path, inferred_root_view, candidate_views } => {
            params.framework = "swiftui".into();
            params.app_path = path.to_string_lossy().into_owned();
            if params.root_view.is_none() {
                params.root_view = inferred_root_view;
            }
            if params.root_view.is_none() && !candidate_views.is_empty() {
                bail!(
                    "SwiftUI app {} has no @main and multiple views ({}); set `root_view` in the flow",
                    path.display(),
                    candidate_views.join(", ")
                );
            }
        }
        DetectedProject::Compose { path } => {
            params.framework = "compose".into();
            params.platform = "android".into();
            params.app_path = path.to_string_lossy().into_owned();
        }
        DetectedProject::Prebuilt { path } => {
            let fw = flow.framework.as_deref().unwrap_or("swiftui");
            params.framework = if fw == "expo" { "react-native".into() } else { fw.into() };
            params.app_path = path.to_string_lossy().into_owned();
            params.prebuilt = true;
            if params.framework == "react-native" {
                params.metro_url = Some(overrides.url.clone().unwrap_or_else(|| "http://localhost:1".into()));
            }
        }
    }

    let mut host = Host::new();
    let id = host.create_session(params)?;
    let res = execute_steps(&mut host, &id, flow, flow_dir, &overrides);
    if res.is_err() {
        for e in host.errors(&id).unwrap_or_default().into_iter().filter(|e| e.source != "stderr") {
            eprintln!("[{}] {}", e.source, e.message);
        }
    }
    host.shutdown();
    drop(_metro);
    res
}

fn resolve_app_target(flow: &Flow, flow_dir: &Path, overrides: &FlowOverrides) -> Result<String> {
    if let Some(u) = &overrides.url {
        if overrides.app.is_none() && flow.app.is_none() {
            return Ok(u.clone());
        }
    }
    let raw = overrides
        .app
        .as_deref()
        .or(flow.app.as_deref())
        .context("flow has no `app`; pass `--app PATH` or set `app` in the flow JSON")?;
    if raw.starts_with("http://") || raw.starts_with("https://") {
        return Ok(raw.to_string());
    }
    let p = Path::new(raw);
    if p.is_relative() {
        let rel_to_flow = flow_dir.join(p);
        if rel_to_flow.exists() {
            return Ok(rel_to_flow.to_string_lossy().into_owned());
        }
    }
    Ok(raw.to_string())
}

fn resolve_step_point(
    host: &mut Host,
    id: &str,
    step_num: usize,
    label: Option<&str>,
    x: Option<f64>,
    y: Option<f64>,
) -> Result<(f64, f64)> {
    if let Some(lbl) = label.filter(|s| !s.is_empty()) {
        let (_, tree) = host.inspect(id)?;
        return onesim_render::resolve_label(&tree, lbl)
            .map_err(|e| anyhow::anyhow!("step {step_num}: label {lbl:?}: {e}"));
    }
    Ok((
        x.with_context(|| format!("step {step_num}: missing x coordinate"))?,
        y.with_context(|| format!("step {step_num}: missing y coordinate"))?,
    ))
}

fn execute_steps(
    host: &mut Host,
    id: &str,
    flow: &Flow,
    flow_dir: &Path,
    overrides: &FlowOverrides,
) -> Result<FlowReport> {
    host.start_session(id).context("start_session")?;
    let total = flow.steps.len();
    let mut report = FlowReport::default();

    for (idx, step) in flow.steps.iter().enumerate() {
        let n = idx + 1;
        match step {
            FlowStep::Click { label, x, y } => {
                let (px, py) = resolve_step_point(host, id, n, label.as_deref(), *x, *y)?;
                let (hit, _) = host.pointer(id, PointerEvent::new(PointerKind::Click, px, py))?;
                if hit.is_none() {
                    bail!("step {n}/{total}: click at ({px:.1}, {py:.1}) hit no actionable node");
                }
                eprintln!("[{n}/{total}] click {} ... ok", label.as_deref().unwrap_or("coords"));
            }
            FlowStep::DoubleClick { label, x, y } => {
                let (px, py) = resolve_step_point(host, id, n, label.as_deref(), *x, *y)?;
                let (hit, _) = host.pointer(id, PointerEvent::new(PointerKind::DoubleClick, px, py))?;
                if hit.is_none() {
                    bail!("step {n}/{total}: double_click at ({px:.1}, {py:.1}) hit no actionable node");
                }
                eprintln!("[{n}/{total}] double_click ... ok");
            }
            FlowStep::LongPress { label, x, y } => {
                let (px, py) = resolve_step_point(host, id, n, label.as_deref(), *x, *y)?;
                let (hit, _) = host.pointer(id, PointerEvent::new(PointerKind::LongPress, px, py))?;
                if hit.is_none() {
                    bail!("step {n}/{total}: long_press at ({px:.1}, {py:.1}) hit no actionable node");
                }
                eprintln!("[{n}/{total}] long_press ... ok");
            }
            FlowStep::Type { text } => {
                host.keyboard(id, KeyboardEvent::Text { text: text.clone() })
                    .with_context(|| format!("step {n}/{total}: type"))?;
                eprintln!("[{n}/{total}] type {:?} ... ok", text);
            }
            FlowStep::Key { key } => {
                host.keyboard(id, KeyboardEvent::Key { key: key.clone() })
                    .with_context(|| format!("step {n}/{total}: key {key:?}"))?;
                eprintln!("[{n}/{total}] key {key:?} ... ok");
            }
            FlowStep::Scroll { x, y, dx, dy } => {
                let (hit, _) = host.pointer(id, PointerEvent::moved(PointerKind::Scroll, *x, *y, *dx, *dy))?;
                if hit.is_none() {
                    bail!("step {n}/{total}: nothing scrollable at ({x:.1}, {y:.1})");
                }
                eprintln!("[{n}/{total}] scroll ({dx:.0}, {dy:.0}) ... ok");
            }
            FlowStep::Drag { x, y, dx, dy } => {
                let (hit, acted) = host.pointer(id, PointerEvent::moved(PointerKind::Drag, *x, *y, *dx, *dy))?;
                if hit.is_none() && !acted {
                    bail!("step {n}/{total}: nothing to drag at ({x:.1}, {y:.1})");
                }
                eprintln!("[{n}/{total}] drag ({dx:.0}, {dy:.0}) ... ok");
            }
            FlowStep::Wait { ms } => {
                host.wait(id, *ms).with_context(|| format!("step {n}/{total}: wait {ms}ms"))?;
                eprintln!("[{n}/{total}] wait {ms}ms ... ok");
            }
            FlowStep::Appearance { mode } => {
                host.set_appearance(id, parse_appearance(mode)?)
                    .with_context(|| format!("step {n}/{total}: appearance {mode}"))?;
                eprintln!("[{n}/{total}] appearance {mode} ... ok");
            }
            FlowStep::OpenUrl { url } => {
                host.open_url(id, url).with_context(|| format!("step {n}/{total}: open_url {url}"))?;
                eprintln!("[{n}/{total}] open_url {url} ... ok");
            }
            FlowStep::ScenePhase { phase } => {
                let ph: ScenePhase = phase.parse().map_err(anyhow::Error::msg)?;
                host.set_scene_phase(id, ph).with_context(|| format!("step {n}/{total}: scene_phase {phase}"))?;
                eprintln!("[{n}/{total}] scene_phase {phase} ... ok");
            }
            FlowStep::AssertText { contains } => {
                let (_, tree) = host.inspect(id)?;
                let texts = collect_ui_texts(&tree);
                if !texts.iter().any(|t| t.contains(contains.as_str())) {
                    bail!(
                        "step {n}/{total}: assert_text {contains:?} failed; visible text: {}",
                        if texts.is_empty() { "<none>".into() } else { format!("{texts:?}") }
                    );
                }
                eprintln!("[{n}/{total}] assert_text {:?} ... ok", contains);
            }
            FlowStep::AssertAbsent { text } => {
                let (_, tree) = host.inspect(id)?;
                let texts = collect_ui_texts(&tree);
                if let Some(found) = texts.iter().find(|t| t.contains(text.as_str())) {
                    bail!("step {n}/{total}: assert_absent {text:?} failed; matched {found:?}");
                }
                eprintln!("[{n}/{total}] assert_absent {:?} ... ok", text);
            }
            FlowStep::Screenshot { path } => {
                let p = Path::new(path);
                let out = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    overrides.screenshot_dir.as_deref().unwrap_or(flow_dir).join(p)
                };
                if let Some(parent) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
                    fs::create_dir_all(parent)?;
                }
                let (_, _, png) = host.screenshot(id)?;
                fs::write(&out, png).with_context(|| format!("step {n}/{total}: writing {}", out.display()))?;
                eprintln!("[{n}/{total}] screenshot {} ... ok", out.display());
                report.screenshots.push(out);
            }
        }
        report.steps_run += 1;
    }

    if !(flow.allow_errors || overrides.allow_errors) {
        let errs: Vec<_> = host
            .errors(id)?
            .into_iter()
            .filter(|e| e.source != "stderr")
            .map(|e| format!("[{}] {}", e.source, e.message))
            .collect();
        if !errs.is_empty() {
            bail!("runtime errors occurred during flow:\n{}", errs.join("\n"));
        }
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use onesim_protocol::{UiAccessibility, UiFrame};

    fn sample_flow() -> Flow {
        Flow {
            version: 1,
            app: Some("examples/swiftui-counter".into()),
            framework: Some("swiftui".into()),
            platform: Some("ios".into()),
            root_view: Some("CounterView".into()),
            device: Some("iphone-18-pro".into()),
            appearance: Some("light".into()),
            allow_errors: true,
            steps: vec![
                FlowStep::Click { label: Some("Increment".into()), x: Some(200.0), y: Some(460.0) },
                FlowStep::DoubleClick { label: Some("Card".into()), x: None, y: None },
                FlowStep::LongPress { label: None, x: Some(120.0), y: Some(300.0) },
                FlowStep::Type { text: "hello".into() },
                FlowStep::Key { key: "enter".into() },
                FlowStep::Scroll { x: 100.0, y: 200.0, dx: 0.0, dy: 40.0 },
                FlowStep::Drag { x: 50.0, y: 80.0, dx: 120.0, dy: -10.0 },
                FlowStep::Wait { ms: 16.0 },
                FlowStep::Appearance { mode: "dark".into() },
                FlowStep::OpenUrl { url: "myapp://item/42".into() },
                FlowStep::ScenePhase { phase: "background".into() },
                FlowStep::AssertText { contains: "Count: 1".into() },
                FlowStep::AssertAbsent { text: "Count: 99".into() },
                FlowStep::Screenshot { path: "out.png".into() },
            ],
        }
    }

    #[test]
    fn json_round_trip_and_validation() {
        let f = sample_flow();
        let json = serde_json::to_string_pretty(&f.to_json()).unwrap();
        let val: Value = serde_json::from_str(&json).unwrap();
        let back = Flow::from_json(&val).unwrap();
        assert_eq!(back, f);
        assert!(back.validate().is_ok());

        let minimal: Value = serde_json::json!({
            "steps": [{"op": "wait", "ms": 10}]
        });
        let parsed_min = Flow::from_json(&minimal).unwrap();
        assert_eq!(parsed_min.version, 1);
        assert!(!parsed_min.allow_errors);

        assert!(Flow::from_json(&serde_json::json!({"steps": [{"op": "bogus"}]})).is_err());
        assert!(Flow::from_json(&serde_json::json!({"steps": [{"op": "wait"}]})).is_err());

        let mut empty = f.clone();
        empty.steps.clear();
        assert!(empty.validate().is_err());

        let mut neg_wait = f.clone();
        neg_wait.steps = vec![FlowStep::Wait { ms: -1.0 }];
        assert!(neg_wait.validate().is_err());

        let mut missing_target = f.clone();
        missing_target.steps = vec![FlowStep::Click { label: None, x: Some(10.0), y: None }];
        assert!(missing_target.validate().is_err());

        let mut empty_target = f;
        empty_target.steps = vec![FlowStep::Click { label: Some(String::new()), x: None, y: None }];
        assert!(empty_target.validate().is_err());
    }

    #[test]
    fn save_load_and_cli_command_round_trip() {
        let mut f = sample_flow();
        f.allow_errors = false;
        let tmp = std::env::temp_dir().join(format!("onesim-flow-save-{}.json", std::process::id()));
        f.save(&tmp).unwrap();
        let loaded = Flow::load(&tmp).unwrap();
        assert_eq!(loaded, f);
        assert_eq!(f.to_cli_command(Path::new("flows/login.json")), "onesim test flows/login.json");
        assert_eq!(f.to_cli_command(Path::new("my flows/login.json")), "onesim test \"my flows/login.json\"");
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn collect_ui_texts_gathers_text_label_value_and_identifier() {
        let tree = UiNode {
            id: "root".into(),
            kind: "vstack".into(),
            frame: UiFrame { x: 0.0, y: 0.0, width: 0.0, height: 0.0 },
            opacity: 1.0,
            text: None,
            role: None,
            label: None,
            action: None,
            value: None,
            focused: false,
            disabled: false,
            accessibility: None,
            children: vec![
                UiNode {
                    id: "t".into(),
                    kind: "text".into(),
                    frame: UiFrame { x: 0.0, y: 0.0, width: 0.0, height: 0.0 },
                    opacity: 1.0,
                    text: Some("Count: 1".into()),
                    role: Some("text".into()),
                    label: Some("Count: 1".into()),
                    action: None,
                    value: None,
                    focused: false,
                    disabled: false,
                    accessibility: None,
                    children: vec![],
                },
                UiNode {
                    id: "f".into(),
                    kind: "textfield".into(),
                    frame: UiFrame { x: 0.0, y: 0.0, width: 0.0, height: 0.0 },
                    opacity: 1.0,
                    text: None,
                    role: Some("textfield".into()),
                    label: Some("Email".into()),
                    action: None,
                    value: Some("a@b.com".into()),
                    focused: false,
                    disabled: false,
                    accessibility: Some(UiAccessibility {
                        identifier: Some("email_input".into()),
                        ..Default::default()
                    }),
                    children: vec![],
                },
            ],
        };
        assert_eq!(collect_ui_texts(&tree), vec!["Count: 1", "Email", "a@b.com", "email_input"]);
    }

    #[test]
    fn run_flow_executes_against_prebuilt_fake_guest() {
        let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join("debug")
            .join(format!("onesim-fake-guest{}", std::env::consts::EXE_SUFFIX));
        // Locate onesim-fake-guest next to the current test executable (`target/debug/deps/...`).
        let exe = std::env::current_exe().unwrap();
        let target_debug = exe.parent().unwrap().parent().unwrap();
        let guest_bin = target_debug.join(format!("onesim-fake-guest{}", std::env::consts::EXE_SUFFIX));
        let guest = if guest_bin.exists() {
            guest_bin
        } else if fake.exists() {
            fake
        } else {
            // Build onesim-fake-guest on demand when running onesim-cli tests standalone.
            let status = std::process::Command::new("cargo")
                .args(["build", "-q", "-p", "onesim-host", "--bin", "onesim-fake-guest"])
                .current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
                .status()
                .unwrap();
            assert!(status.success());
            guest_bin
        };
        if !guest.exists() {
            return;
        }

        let tmp = std::env::temp_dir().join(format!("onesim-flow-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let flow = Flow {
            version: 1,
            app: Some(guest.to_string_lossy().into_owned()),
            framework: Some("swiftui".into()),
            platform: None,
            root_view: None,
            device: None,
            appearance: None,
            allow_errors: false,
            steps: vec![
                FlowStep::AssertText { contains: "Count: 0".into() },
                FlowStep::Click { label: Some("Increment".into()), x: None, y: None },
                FlowStep::AssertText { contains: "Count: 1".into() },
                FlowStep::AssertAbsent { text: "Count: 2".into() },
                FlowStep::Screenshot { path: "after.png".into() },
            ],
        };

        let report = run_flow(&flow, &tmp, FlowOverrides::default()).unwrap();
        assert_eq!(report.steps_run, 5);
        assert!(tmp.join("after.png").is_file());

        let bad_flow = Flow {
            steps: vec![FlowStep::AssertText { contains: "Missing text".into() }],
            ..flow
        };
        let err = run_flow(&bad_flow, &tmp, FlowOverrides::default()).unwrap_err().to_string();
        assert!(err.contains("Count: 0"), "failure should show visible text: {err}");

        let _ = fs::remove_dir_all(&tmp);
    }
}
