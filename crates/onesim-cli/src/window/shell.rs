use onesim_protocol::{Appearance, DynamicTypeSize, IosVersion, ScenePhase, UiFrame, UiNode};
use onesim_render::{Color, FontSpec, Fonts, Node, Rect, Scene, TextAlign, TextRun};
use std::time::{Duration, Instant};

pub const PANEL_WIDTH: f64 = 280.0;
const MAX_ERRORS: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub enum PanelAction {
    TogglePanel,
    SwitchPlatform(String),
    PrevDevice,
    NextDevice,
    ToggleIosVersion,
    ToggleAppearance,
    DecDynamicType,
    IncDynamicType,
    SetScenePhase(ScenePhase),
    Reload,
    ToggleWatch,
    Screenshot,
    ToggleRenderer,
    AndroidBack,
    HideKeyboard,
    FocusUrlInput,
    SubmitUrl,
    SimLocation(&'static str, f64, f64),
    ToggleSimPermissions,
    ToggleInspect,
    ToggleRecord,
    ReplayFlow,
    SaveFlow,
    AssertInspectedText,
    ShowRedbox,
    DismissRedbox,
    ClearErrors,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorEntry {
    pub source: String,
    pub message: String,
    pub fatal: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InspectedNode {
    pub id: String,
    pub role: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub frame: UiFrame,
}

pub const SIM_LOCATIONS: [(&str, &str, f64, f64); 4] = [
    ("AP", "Apple Park", 37.3346, -122.0090),
    ("SF", "San Francisco", 37.7749, -122.4194),
    ("NY", "New York", 40.7128, -74.0060),
    ("TYO", "Tokyo", 35.6762, 139.6503),
];

pub struct ShellState {
    pub panel_open: bool,
    pub framework: String,
    pub platform: String,
    pub device: String,
    pub ios_version: IosVersion,
    pub dark: bool,
    pub dynamic_type: DynamicTypeSize,
    pub scene_phase: ScenePhase,
    pub backend: String,
    pub watch_enabled: bool,
    pub status_badge: String,
    pub toast: Option<(String, Instant)>,
    pub url_input: String,
    pub url_focused: bool,
    pub sim_location: &'static str,
    pub sim_perms_granted: bool,
    pub inspect_mode: bool,
    pub hovered_node: Option<InspectedNode>,
    pub pinned_node: Option<InspectedNode>,
    pub recording: bool,
    pub recorded_steps: usize,
    pub errors: Vec<ErrorEntry>,
    pub redbox_open: bool,
    hit_rects: Vec<(Rect, PanelAction)>,
}

impl ShellState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        panel_open: bool,
        framework: String,
        platform: String,
        device: String,
        ios_version: IosVersion,
        dark: bool,
        dynamic_type: DynamicTypeSize,
        watch_enabled: bool,
    ) -> Self {
        Self {
            panel_open,
            framework,
            platform,
            device,
            ios_version,
            dark,
            dynamic_type,
            scene_phase: ScenePhase::Active,
            backend: "gpu".into(),
            watch_enabled,
            status_badge: "Ready".into(),
            toast: None,
            url_input: String::new(),
            url_focused: false,
            sim_location: "Apple Park",
            sim_perms_granted: true,
            inspect_mode: false,
            hovered_node: None,
            pinned_node: None,
            recording: false,
            recorded_steps: 0,
            errors: Vec::new(),
            redbox_open: false,
            hit_rects: Vec::new(),
        }
    }

    pub fn panel_width(&self) -> f64 {
        if self.panel_open { PANEL_WIDTH } else { 0.0 }
    }

    pub fn is_rn(&self) -> bool {
        self.framework == "react-native"
    }

    pub fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now() + Duration::from_secs(3)));
    }

    pub fn expire_toast(&mut self, now: Instant) -> Option<Instant> {
        if let Some((_, until)) = &self.toast {
            if now >= *until {
                self.toast = None;
                return None;
            }
            return Some(*until);
        }
        None
    }

    pub fn push_error(&mut self, source: String, message: String, fatal: bool) {
        if self.errors.iter().any(|e| e.source == source && e.message == message) {
            if fatal {
                self.redbox_open = true;
            }
            return;
        }
        if self.errors.len() >= MAX_ERRORS {
            self.errors.remove(0);
        }
        self.errors.push(ErrorEntry { source, message, fatal });
        if fatal {
            self.redbox_open = true;
        }
    }

    pub fn clear_build_errors(&mut self) {
        self.errors.retain(|e| e.source != "build");
        if self.errors.is_empty() {
            self.redbox_open = false;
        }
    }

    pub fn clear_errors(&mut self) {
        self.errors.clear();
        self.redbox_open = false;
    }

    pub fn active_inspected(&self) -> Option<&InspectedNode> {
        self.pinned_node.as_ref().or(self.hovered_node.as_ref())
    }

    pub fn hit_test(&self, x: f64, y: f64) -> Option<PanelAction> {
        self.hit_rects
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, a)| a.clone())
    }

    pub fn handles_phone_click(&self, x: f64, y: f64) -> bool {
        self.redbox_open || self.hit_test(x, y).is_some()
    }

    pub fn empty_scene(&self, vp: (f64, f64)) -> Scene {
        let bg = if self.dark { Color::rgba(0.08, 0.08, 0.10, 1.0) } else { Color::rgba(0.95, 0.95, 0.97, 1.0) };
        let mut root = Node::new("shell.empty", "color");
        root.bounds = Rect { x: 0.0, y: 0.0, w: vp.0, h: vp.1 };
        root.fill = Some(bg);
        root.inspect = false;
        Scene {
            size: vp,
            appearance: if self.dark { Appearance::Dark } else { Appearance::Light },
            ios: self.ios_version,
            nodes: vec![root],
            unsupported_symbols: Vec::new(),
            notes: Vec::new(),
        }
    }

    pub fn compose(&mut self, scene: &mut Scene, fonts: &mut Fonts, vp: (f64, f64)) {
        self.hit_rects.clear();

        if self.panel_open {
            scene.size.0 = vp.0 + PANEL_WIDTH;
            if let Some(root) = scene.nodes.first_mut() {
                if root.bounds.w <= vp.0 + 0.5 && root.clip_radius.is_none() {
                    root.clip_radius = Some(0.0);
                }
            }
        }

        if self.inspect_mode {
            if let Some(insp) = self.active_inspected().cloned() {
                self.compose_inspector(scene, fonts, vp, &insp);
            }
        }

        if self.redbox_open && !self.errors.is_empty() {
            self.compose_redbox(scene, fonts, vp);
        } else if !self.errors.is_empty() {
            self.compose_error_pill(scene, fonts, vp);
        }

        if self.panel_open {
            self.compose_panel(scene, fonts, vp);
        }
    }

    fn compose_inspector(&self, scene: &mut Scene, fonts: &mut Fonts, vp: (f64, f64), insp: &InspectedNode) {
        let fx = insp.frame.x.clamp(0.0, vp.0);
        let fy = insp.frame.y.clamp(0.0, vp.1);
        let fw = insp.frame.width.max(2.0).min((vp.0 - fx).max(2.0));
        let fh = insp.frame.height.max(2.0).min((vp.1 - fy).max(2.0));

        let mut box_node = Node::new("shell.inspect.box", "rect");
        box_node.bounds = Rect { x: fx, y: fy, w: fw, h: fh };
        box_node.fill = Some(Color::rgba(0.23, 0.51, 0.96, 0.16));
        box_node.stroke = Some((Color::rgba(0.23, 0.51, 0.96, 0.95), 1.5));
        box_node.radius = 3.0;
        box_node.inspect = false;
        scene.nodes.push(box_node);

        let desc = match insp.label.as_deref().filter(|s| !s.is_empty()) {
            Some(l) => format!("{} \"{}\" {:.0}x{:.0}", insp.role, truncate_chars(l, 20), insp.frame.width, insp.frame.height),
            None => format!("{} {:.0}x{:.0}", insp.role, insp.frame.width, insp.frame.height),
        };
        let mut spec = FontSpec::new(10.5, 13.0, 600, TextAlign::Center);
        spec.mono = true;
        let (tw, _) = fonts.measure(&desc, &spec, None, &[]);
        let pw = (tw + 12.0).min(vp.0 - 16.0).max(60.0);
        let ph = 18.0;
        let px = fx.clamp(8.0, (vp.0 - pw - 8.0).max(8.0));
        let py = if fy >= ph + 6.0 { fy - ph - 4.0 } else { (fy + fh + 4.0).min(vp.1 - ph - 8.0) };

        let mut tag = Node::new("shell.inspect.tag", "rect");
        tag.bounds = Rect { x: px, y: py, w: pw, h: ph };
        tag.fill = Some(Color::rgba(0.09, 0.12, 0.18, 0.94));
        tag.stroke = Some((Color::rgba(0.23, 0.51, 0.96, 0.95), 1.0));
        tag.radius = 4.0;
        tag.inspect = false;
        let tag_idx = scene.nodes.len();
        scene.nodes.push(tag);

        push_text(scene, Some(tag_idx), Rect { x: px + 4.0, y: py + 2.5, w: pw - 8.0, h: 13.0 }, desc, spec, Color::rgba(0.95, 0.97, 1.0, 1.0));
    }

    fn compose_error_pill(&mut self, scene: &mut Scene, fonts: &mut Fonts, vp: (f64, f64)) {
        let h = 28.0;
        let w = (vp.0 - 32.0).max(120.0);
        let x = (vp.0 - w) / 2.0;
        let y = (vp.1 - 54.0).max(16.0);
        let rect = Rect { x, y, w, h };

        let mut pill = Node::new("shell.err_pill", "rect");
        pill.bounds = rect;
        pill.fill = Some(Color::rgba(0.55, 0.10, 0.12, 0.95));
        pill.stroke = Some((Color::rgba(0.94, 0.36, 0.36, 0.95), 1.0));
        pill.radius = 14.0;
        pill.inspect = false;
        let idx = scene.nodes.len();
        scene.nodes.push(pill);

        let label = format!("! {} error(s): click to view", self.errors.len());
        let spec = FontSpec::new(11.5, 14.0, 600, TextAlign::Center);
        let (_, th) = fonts.measure(&label, &spec, Some((w - 16.0) as f32), &[]);
        push_text(
            scene,
            Some(idx),
            Rect { x: x + 8.0, y: y + (h - th).max(0.0) / 2.0, w: w - 16.0, h: th.max(14.0) },
            label,
            spec,
            Color::rgba(1.0, 0.96, 0.96, 1.0),
        );
        self.hit_rects.push((rect, PanelAction::ShowRedbox));
    }

    fn compose_redbox(&mut self, scene: &mut Scene, fonts: &mut Fonts, vp: (f64, f64)) {
        let mut scrim = Node::new("shell.redbox.scrim", "rect");
        scrim.bounds = Rect { x: 0.0, y: 0.0, w: vp.0, h: vp.1 };
        scrim.fill = Some(Color::rgba(0.0, 0.0, 0.0, 0.45));
        scrim.inspect = false;
        scene.nodes.push(scrim);

        let x = 12.0;
        let w = (vp.0 - 24.0).max(160.0);
        let y = (vp.1 * 0.12).clamp(48.0, 110.0);
        let h = (vp.1 * 0.66).clamp(220.0, (vp.1 - y - 24.0).max(220.0));
        let card_rect = Rect { x, y, w, h };

        let mut card = Node::new("shell.redbox.card", "rect");
        card.bounds = card_rect;
        card.fill = Some(Color::rgba(0.11, 0.04, 0.05, 0.97));
        card.stroke = Some((Color::rgba(0.94, 0.27, 0.27, 0.95), 1.5));
        card.radius = 12.0;
        card.clip_radius = Some(12.0);
        card.inspect = false;
        let card_idx = scene.nodes.len();
        scene.nodes.push(card);

        let latest = self.errors.last();
        let title = match latest.map(|e| e.source.as_str()) {
            Some("build") => format!("Build Error ({})", self.errors.len()),
            _ => format!("Runtime Error ({})", self.errors.len()),
        };
        let title_spec = FontSpec::new(14.0, 18.0, 700, TextAlign::Leading);
        push_text(
            scene,
            Some(card_idx),
            Rect { x: x + 14.0, y: y + 12.0, w: w - 28.0, h: 18.0 },
            title,
            title_spec,
            Color::rgba(0.99, 0.65, 0.65, 1.0),
        );

        let body: String = self
            .errors
            .iter()
            .rev()
            .take(3)
            .map(|e| format!("[{}] {}", e.source, truncate_chars(&e.message, 600)))
            .collect::<Vec<_>>()
            .join("\n\n");
        let mut body_spec = FontSpec::new(11.0, 14.5, 400, TextAlign::Leading);
        body_spec.mono = true;
        body_spec.lines = Some(((h - 94.0) / 15.0).max(4.0) as usize);
        let body_h = (h - 92.0).max(60.0);
        push_text(
            scene,
            Some(card_idx),
            Rect { x: x + 14.0, y: y + 38.0, w: w - 28.0, h: body_h },
            body,
            body_spec,
            Color::rgba(0.97, 0.92, 0.92, 1.0),
        );

        let btn_y = y + h - 42.0;
        let btn_w = ((w - 38.0) / 2.0).max(60.0);
        self.add_button(
            scene,
            fonts,
            Some(card_idx),
            Rect { x: x + 14.0, y: btn_y, w: btn_w, h: 28.0 },
            "Reload",
            true,
            false,
            PanelAction::Reload,
        );
        self.add_button(
            scene,
            fonts,
            Some(card_idx),
            Rect { x: x + 24.0 + btn_w, y: btn_y, w: btn_w, h: 28.0 },
            "Dismiss",
            false,
            false,
            PanelAction::DismissRedbox,
        );
    }

    fn compose_panel(&mut self, scene: &mut Scene, fonts: &mut Fonts, vp: (f64, f64)) {
        let px = vp.0;
        let pw = PANEL_WIDTH;
        let pad = 12.0;
        let inner_w = pw - pad * 2.0;

        let mut bg = Node::new("shell.panel", "rect");
        bg.bounds = Rect { x: px, y: 0.0, w: pw, h: vp.1 };
        bg.fill = Some(Color::rgba(0.08, 0.09, 0.11, 1.0));
        bg.clip_radius = Some(0.0);
        bg.inspect = false;
        let panel_idx = scene.nodes.len();
        scene.nodes.push(bg);

        let mut border = Node::new("shell.panel.border", "rect");
        border.parent = Some(panel_idx);
        border.bounds = Rect { x: px, y: 0.0, w: 1.0, h: vp.1 };
        border.fill = Some(Color::rgba(0.18, 0.21, 0.26, 1.0));
        border.inspect = false;
        scene.nodes.push(border);

        let mut y = 12.0;

        // 1. Header
        let header_spec = FontSpec::new(14.0, 17.0, 700, TextAlign::Leading);
        push_text(
            scene,
            Some(panel_idx),
            Rect { x: px + pad, y: y + 2.0, w: 72.0, h: 18.0 },
            "OneSim".into(),
            header_spec,
            Color::rgba(0.95, 0.96, 0.98, 1.0),
        );
        let status_color = if self.status_badge == "Crashed" {
            Color::rgba(0.96, 0.45, 0.45, 1.0)
        } else if self.recording {
            Color::rgba(0.98, 0.50, 0.45, 1.0)
        } else {
            Color::rgba(0.55, 0.80, 0.65, 1.0)
        };
        let badge = format!("{} | {}", framework_label(&self.framework), self.status_badge);
        let badge_spec = FontSpec::new(10.5, 14.0, 500, TextAlign::Leading);
        push_text(
            scene,
            Some(panel_idx),
            Rect { x: px + pad + 64.0, y: y + 4.0, w: inner_w - 92.0, h: 15.0 },
            truncate_chars(&badge, 24),
            badge_spec,
            status_color,
        );
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pw - pad - 24.0, y, w: 24.0, h: 22.0 },
            "X",
            false,
            false,
            PanelAction::TogglePanel,
        );
        y += 30.0;

        // 2. Device & Display
        y = self.section_label(scene, panel_idx, px + pad, y, inner_w, "DEVICE & DISPLAY");
        if self.is_rn() {
            let bw = (inner_w - 6.0) / 2.0;
            self.add_button(
                scene,
                fonts,
                Some(panel_idx),
                Rect { x: px + pad, y, w: bw, h: 24.0 },
                "iOS",
                self.platform == "ios",
                false,
                PanelAction::SwitchPlatform("ios".into()),
            );
            self.add_button(
                scene,
                fonts,
                Some(panel_idx),
                Rect { x: px + pad + bw + 6.0, y, w: bw, h: 24.0 },
                "Android",
                self.platform == "android",
                false,
                PanelAction::SwitchPlatform("android".into()),
            );
            y += 28.0;
        }

        // Device stepper
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pad, y, w: 26.0, h: 24.0 },
            "<",
            false,
            false,
            PanelAction::PrevDevice,
        );
        let dev_rect = Rect { x: px + pad + 30.0, y, w: inner_w - 60.0, h: 24.0 };
        self.draw_pill(scene, fonts, panel_idx, dev_rect, truncate_chars(&self.device, 22));
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pw - pad - 26.0, y, w: 26.0, h: 24.0 },
            ">",
            false,
            false,
            PanelAction::NextDevice,
        );
        y += 28.0;

        // Theme + iOS version
        if self.platform != "android" {
            let w_theme = (inner_w - 10.0) * 0.56;
            let w_ios = inner_w - w_theme - 6.0;
            self.add_button(
                scene,
                fonts,
                Some(panel_idx),
                Rect { x: px + pad, y, w: w_theme, h: 24.0 },
                if self.dark { "Theme: Dark" } else { "Theme: Light" },
                self.dark,
                false,
                PanelAction::ToggleAppearance,
            );
            self.add_button(
                scene,
                fonts,
                Some(panel_idx),
                Rect { x: px + pad + w_theme + 6.0, y, w: w_ios, h: 24.0 },
                &format!("iOS {}", self.ios_version.name()),
                false,
                false,
                PanelAction::ToggleIosVersion,
            );
        } else {
            self.add_button(
                scene,
                fonts,
                Some(panel_idx),
                Rect { x: px + pad, y, w: inner_w, h: 24.0 },
                if self.dark { "Theme: Dark" } else { "Theme: Light" },
                self.dark,
                false,
                PanelAction::ToggleAppearance,
            );
        }
        y += 28.0;

        // Dynamic Type stepper
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pad, y, w: 28.0, h: 24.0 },
            "A-",
            false,
            false,
            PanelAction::DecDynamicType,
        );
        self.draw_pill(
            scene,
            fonts,
            panel_idx,
            Rect { x: px + pad + 32.0, y, w: inner_w - 64.0, h: 24.0 },
            format!("Text: {}", self.dynamic_type.name()),
        );
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pw - pad - 28.0, y, w: 28.0, h: 24.0 },
            "A+",
            false,
            false,
            PanelAction::IncDynamicType,
        );
        y += 28.0;

        // Scene phase row
        let pw3 = (inner_w - 12.0) / 3.0;
        for (idx, (lbl, ph)) in [
            ("Active", ScenePhase::Active),
            ("Inact", ScenePhase::Inactive),
            ("Bg", ScenePhase::Background),
        ]
        .into_iter()
        .enumerate()
        {
            self.add_button(
                scene,
                fonts,
                Some(panel_idx),
                Rect { x: px + pad + (pw3 + 6.0) * idx as f64, y, w: pw3, h: 22.0 },
                lbl,
                self.scene_phase == ph,
                false,
                PanelAction::SetScenePhase(ph),
            );
        }
        y += 30.0;

        // 3. Runtime
        y = self.section_label(scene, panel_idx, px + pad, y, inner_w, "RUNTIME");
        let bw3 = (inner_w - 12.0) / 3.0;
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pad, y, w: bw3, h: 24.0 },
            "Reload",
            false,
            false,
            PanelAction::Reload,
        );
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pad + bw3 + 6.0, y, w: bw3, h: 24.0 },
            "Shot",
            false,
            false,
            PanelAction::Screenshot,
        );
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pad + (bw3 + 6.0) * 2.0, y, w: bw3, h: 24.0 },
            if self.backend == "gpu" { "GPU" } else { "CPU" },
            self.backend == "gpu",
            false,
            PanelAction::ToggleRenderer,
        );
        y += 28.0;

        if !self.is_rn() {
            let bw2 = (inner_w - 6.0) / 2.0;
            self.add_button(
                scene,
                fonts,
                Some(panel_idx),
                Rect { x: px + pad, y, w: bw2, h: 24.0 },
                if self.watch_enabled { "Watch: On" } else { "Watch: Off" },
                self.watch_enabled,
                false,
                PanelAction::ToggleWatch,
            );
            if self.framework == "compose" {
                let q = (bw2 - 4.0) / 2.0;
                self.add_button(
                    scene,
                    fonts,
                    Some(panel_idx),
                    Rect { x: px + pad + bw2 + 6.0, y, w: q, h: 24.0 },
                    "Back",
                    false,
                    false,
                    PanelAction::AndroidBack,
                );
                self.add_button(
                    scene,
                    fonts,
                    Some(panel_idx),
                    Rect { x: px + pad + bw2 + 10.0 + q, y, w: q, h: 24.0 },
                    "KB",
                    false,
                    false,
                    PanelAction::HideKeyboard,
                );
            } else {
                self.add_button(
                    scene,
                    fonts,
                    Some(panel_idx),
                    Rect { x: px + pad + bw2 + 6.0, y, w: bw2, h: 24.0 },
                    "Hide KB",
                    false,
                    false,
                    PanelAction::HideKeyboard,
                );
            }
            y += 30.0;
        } else {
            let bw2 = (inner_w - 6.0) / 2.0;
            self.add_button(
                scene,
                fonts,
                Some(panel_idx),
                Rect { x: px + pad, y, w: bw2, h: 24.0 },
                "Hide KB",
                false,
                false,
                PanelAction::HideKeyboard,
            );
            if self.platform == "android" {
                self.add_button(
                    scene,
                    fonts,
                    Some(panel_idx),
                    Rect { x: px + pad + bw2 + 6.0, y, w: bw2, h: 24.0 },
                    "Back",
                    false,
                    false,
                    PanelAction::AndroidBack,
                );
            }
            y += 30.0;
        }

        // 4. Simulate
        y = self.section_label(scene, panel_idx, px + pad, y, inner_w, "SIMULATE");
        let open_w = 50.0;
        let url_w = inner_w - open_w - 6.0;
        let url_rect = Rect { x: px + pad, y, w: url_w, h: 24.0 };
        self.draw_input_box(scene, fonts, panel_idx, url_rect, "app://deep-link");
        self.hit_rects.push((url_rect, PanelAction::FocusUrlInput));
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pad + url_w + 6.0, y, w: open_w, h: 24.0 },
            "Open",
            false,
            false,
            PanelAction::SubmitUrl,
        );
        y += 28.0;

        if self.is_rn() {
            let loc_w = (inner_w - 18.0) / 4.0;
            for (idx, (short, name, lat, lon)) in SIM_LOCATIONS.into_iter().enumerate() {
                self.add_button(
                    scene,
                    fonts,
                    Some(panel_idx),
                    Rect { x: px + pad + (loc_w + 6.0) * idx as f64, y, w: loc_w, h: 22.0 },
                    short,
                    self.sim_location == name,
                    false,
                    PanelAction::SimLocation(name, lat, lon),
                );
            }
            y += 26.0;
            self.add_button(
                scene,
                fonts,
                Some(panel_idx),
                Rect { x: px + pad, y, w: inner_w, h: 22.0 },
                if self.sim_perms_granted {
                    "Permissions: Granted"
                } else {
                    "Permissions: Denied"
                },
                self.sim_perms_granted,
                false,
                PanelAction::ToggleSimPermissions,
            );
            y += 28.0;
        } else {
            y += 4.0;
        }

        // 5. Inspect & Test
        y = self.section_label(scene, panel_idx, px + pad, y, inner_w, "INSPECT & TEST");
        let bw2 = (inner_w - 6.0) / 2.0;
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pad, y, w: bw2, h: 24.0 },
            if self.inspect_mode { "Inspect: On" } else { "Inspect" },
            self.inspect_mode,
            false,
            PanelAction::ToggleInspect,
        );
        let rec_label = if self.recording {
            format!("Stop ({})", self.recorded_steps)
        } else if self.recorded_steps > 0 {
            format!("Rec ({})", self.recorded_steps)
        } else {
            "Record".into()
        };
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pad + bw2 + 6.0, y, w: bw2, h: 24.0 },
            &rec_label,
            false,
            self.recording,
            PanelAction::ToggleRecord,
        );
        y += 28.0;

        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pad, y, w: bw2, h: 24.0 },
            "Replay",
            false,
            false,
            PanelAction::ReplayFlow,
        );
        self.add_button(
            scene,
            fonts,
            Some(panel_idx),
            Rect { x: px + pad + bw2 + 6.0, y, w: bw2, h: 24.0 },
            "Save Flow",
            false,
            false,
            PanelAction::SaveFlow,
        );
        y += 28.0;

        if self.inspect_mode {
            let summary = match self.active_inspected() {
                Some(n) => {
                    let lbl = n.label.as_deref().or(n.value.as_deref()).unwrap_or("");
                    format!("{} {} ({:.0}x{:.0})", n.role, truncate_chars(lbl, 18), n.frame.width, n.frame.height)
                }
                None => "Hover/click phone to inspect".into(),
            };
            let box_h = if self.active_inspected().is_some() { 44.0 } else { 24.0 };
            let mut info = Node::new("shell.inspect.card", "rect");
            info.parent = Some(panel_idx);
            info.bounds = Rect { x: px + pad, y, w: inner_w, h: box_h };
            info.fill = Some(Color::rgba(0.12, 0.14, 0.18, 1.0));
            info.stroke = Some((Color::rgba(0.23, 0.51, 0.96, 0.6), 1.0));
            info.radius = 6.0;
            info.inspect = false;
            let info_idx = scene.nodes.len();
            scene.nodes.push(info);
            push_text(
                scene,
                Some(info_idx),
                Rect { x: px + pad + 8.0, y: y + 5.0, w: inner_w - 16.0, h: 14.0 },
                summary,
                FontSpec::new(10.5, 13.0, 500, TextAlign::Leading),
                Color::rgba(0.84, 0.89, 0.96, 1.0),
            );
            if self.active_inspected().is_some() {
                self.add_button(
                    scene,
                    fonts,
                    Some(info_idx),
                    Rect { x: px + pad + 8.0, y: y + 21.0, w: inner_w - 16.0, h: 19.0 },
                    "+ Assert Text",
                    false,
                    false,
                    PanelAction::AssertInspectedText,
                );
            }
            y += box_h + 6.0;
        }

        // 6. Errors
        let err_hdr = format!("ERRORS ({})", self.errors.len());
        let _ = self.section_label(scene, panel_idx, px + pad, y, inner_w - 92.0, &err_hdr);
        if !self.errors.is_empty() {
            self.add_button(
                scene,
                fonts,
                Some(panel_idx),
                Rect { x: px + pw - pad - 92.0, y: y - 3.0, w: 48.0, h: 18.0 },
                "View",
                self.redbox_open,
                false,
                PanelAction::ShowRedbox,
            );
            self.add_button(
                scene,
                fonts,
                Some(panel_idx),
                Rect { x: px + pw - pad - 40.0, y: y - 3.0, w: 40.0, h: 18.0 },
                "Clear",
                false,
                false,
                PanelAction::ClearErrors,
            );
        }
        y += 18.0;

        let max_err_y = vp.1 - 36.0;
        for err in self.errors.iter().rev().take(3) {
            if y + 14.0 > max_err_y {
                break;
            }
            let line = format!("[{}] {}", err.source, truncate_chars(&err.message, 34));
            let mut es = FontSpec::new(10.5, 13.5, 400, TextAlign::Leading);
            es.mono = true;
            push_text(
                scene,
                Some(panel_idx),
                Rect { x: px + pad, y, w: inner_w, h: 14.0 },
                line,
                es,
                Color::rgba(0.95, 0.56, 0.56, 1.0),
            );
            y += 15.0;
        }

        // 7. Toast
        if let Some((msg, _)) = &self.toast {
            let ty = (vp.1 - 30.0).max(y + 4.0);
            let toast_rect = Rect { x: px + pad, y: ty, w: inner_w, h: 22.0 };
            let mut t = Node::new("shell.toast", "rect");
            t.parent = Some(panel_idx);
            t.bounds = toast_rect;
            t.fill = Some(Color::rgba(0.14, 0.25, 0.18, 1.0));
            t.stroke = Some((Color::rgba(0.30, 0.72, 0.45, 0.8), 1.0));
            t.radius = 6.0;
            t.inspect = false;
            let tidx = scene.nodes.len();
            scene.nodes.push(t);
            push_text(
                scene,
                Some(tidx),
                Rect { x: px + pad + 6.0, y: ty + 4.0, w: inner_w - 12.0, h: 14.0 },
                truncate_chars(msg, 36),
                FontSpec::new(10.5, 13.0, 500, TextAlign::Center),
                Color::rgba(0.88, 0.98, 0.91, 1.0),
            );
        }
    }

    fn section_label(&self, scene: &mut Scene, parent: usize, x: f64, y: f64, w: f64, title: &str) -> f64 {
        push_text(
            scene,
            Some(parent),
            Rect { x, y, w, h: 13.0 },
            title.to_string(),
            FontSpec::new(10.0, 12.0, 700, TextAlign::Leading),
            Color::rgba(0.55, 0.60, 0.68, 1.0),
        );
        y + 16.0
    }

    fn draw_pill(&self, scene: &mut Scene, fonts: &mut Fonts, parent: usize, rect: Rect, text: String) {
        let mut bg = Node::new("shell.pill", "rect");
        bg.parent = Some(parent);
        bg.bounds = rect;
        bg.fill = Some(Color::rgba(0.13, 0.15, 0.19, 1.0));
        bg.stroke = Some((Color::rgba(0.22, 0.25, 0.31, 1.0), 1.0));
        bg.radius = 6.0;
        bg.inspect = false;
        let idx = scene.nodes.len();
        scene.nodes.push(bg);

        let spec = FontSpec::new(11.0, 14.0, 500, TextAlign::Center);
        let (_, th) = fonts.measure(&text, &spec, Some((rect.w - 8.0) as f32), &[]);
        push_text(
            scene,
            Some(idx),
            Rect {
                x: rect.x + 4.0,
                y: rect.y + (rect.h - th).max(0.0) / 2.0,
                w: (rect.w - 8.0).max(1.0),
                h: th.max(14.0),
            },
            text,
            spec,
            Color::rgba(0.88, 0.90, 0.94, 1.0),
        );
    }

    fn draw_input_box(&self, scene: &mut Scene, fonts: &mut Fonts, parent: usize, rect: Rect, placeholder: &str) {
        let is_empty = self.url_input.is_empty();
        let focused = self.url_focused;
        let text = if is_empty { placeholder } else { &self.url_input };
        let mut bg = Node::new("shell.input", "rect");
        bg.parent = Some(parent);
        bg.bounds = rect;
        bg.fill = Some(Color::rgba(0.06, 0.07, 0.09, 1.0));
        bg.stroke = Some((
            if focused {
                Color::rgba(0.28, 0.58, 0.98, 1.0)
            } else {
                Color::rgba(0.24, 0.27, 0.34, 1.0)
            },
            if focused { 1.5 } else { 1.0 },
        ));
        bg.radius = 6.0;
        bg.inspect = false;
        let idx = scene.nodes.len();
        scene.nodes.push(bg);

        let shown = if focused && !is_empty {
            format!("{}|", truncate_chars(text, 24))
        } else if focused {
            "|".into()
        } else {
            truncate_chars(text, 25)
        };
        let mut spec = FontSpec::new(11.0, 14.0, 400, TextAlign::Leading);
        spec.mono = true;
        let (_, th) = fonts.measure(&shown, &spec, Some((rect.w - 10.0) as f32), &[]);
        let col = if is_empty && !focused {
            Color::rgba(0.45, 0.49, 0.56, 1.0)
        } else {
            Color::rgba(0.92, 0.94, 0.97, 1.0)
        };
        push_text(
            scene,
            Some(idx),
            Rect {
                x: rect.x + 6.0,
                y: rect.y + (rect.h - th).max(0.0) / 2.0,
                w: (rect.w - 12.0).max(1.0),
                h: th.max(14.0),
            },
            shown,
            spec,
            col,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn add_button(
        &mut self,
        scene: &mut Scene,
        fonts: &mut Fonts,
        parent: Option<usize>,
        rect: Rect,
        label: &str,
        active: bool,
        danger: bool,
        action: PanelAction,
    ) {
        let (fill, border, fg) = if danger {
            (
                Color::rgba(0.68, 0.16, 0.18, 1.0),
                Color::rgba(0.92, 0.35, 0.35, 1.0),
                Color::rgba(1.0, 0.96, 0.96, 1.0),
            )
        } else if active {
            (
                Color::rgba(0.18, 0.39, 0.72, 1.0),
                Color::rgba(0.36, 0.62, 0.98, 1.0),
                Color::rgba(0.97, 0.98, 1.0, 1.0),
            )
        } else {
            (
                Color::rgba(0.15, 0.17, 0.22, 1.0),
                Color::rgba(0.25, 0.28, 0.35, 1.0),
                Color::rgba(0.90, 0.92, 0.96, 1.0),
            )
        };

        let mut btn = Node::new("shell.btn", "rect");
        btn.parent = parent;
        btn.bounds = rect;
        btn.fill = Some(fill);
        btn.stroke = Some((border, 1.0));
        btn.radius = 6.0;
        btn.inspect = false;
        let idx = scene.nodes.len();
        scene.nodes.push(btn);

        let spec = FontSpec::new(11.0, 14.0, 600, TextAlign::Center);
        let (_, th) = fonts.measure(label, &spec, Some((rect.w - 6.0).max(1.0) as f32), &[]);
        push_text(
            scene,
            Some(idx),
            Rect {
                x: rect.x + 3.0,
                y: rect.y + (rect.h - th).max(0.0) / 2.0,
                w: (rect.w - 6.0).max(1.0),
                h: th.max(14.0),
            },
            label.to_string(),
            spec,
            fg,
        );
        self.hit_rects.push((rect, action));
    }
}

fn push_text(scene: &mut Scene, parent: Option<usize>, bounds: Rect, text: String, font: FontSpec, color: Color) {
    let mut n = Node::new("shell.text", "text");
    n.parent = parent;
    n.bounds = bounds;
    n.text = Some(TextRun {
        text,
        font,
        color,
        strike: false,
        offset_x: 0.0,
        spans: Vec::new(),
    });
    n.inspect = false;
    scene.nodes.push(n);
}

fn framework_label(fw: &str) -> &str {
    match fw {
        "react-native" => "Expo",
        "swiftui" => "SwiftUI",
        "compose" => "Compose",
        other => other,
    }
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let mut out: String = s.chars().take(keep).collect();
    out.push_str("...");
    out
}

pub fn deepest_ui_node(tree: &UiNode, x: f64, y: f64) -> Option<InspectedNode> {
    fn walk<'a>(n: &'a UiNode, x: f64, y: f64, out: &mut Option<&'a UiNode>) {
        if n.accessibility.as_ref().is_some_and(|a| a.hidden == Some(true) || a.suppressed) {
            return;
        }
        let f = n.frame;
        if !(x >= f.x && x < f.x + f.width && y >= f.y && y < f.y + f.height) {
            return;
        }
        if n.id != "0" || n.label.is_some() || n.text.is_some() || n.role.is_some() {
            *out = Some(n);
        }
        for c in &n.children {
            walk(c, x, y, out);
        }
    }

    let mut hit = None;
    walk(tree, x, y, &mut hit);
    hit.map(|n| InspectedNode {
        id: n.id.clone(),
        role: n.role.clone().unwrap_or_else(|| n.kind.clone()),
        label: n.label.clone().or_else(|| n.text.clone()),
        value: n.value.clone(),
        frame: n.frame,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_shell(panel_open: bool, fw: &str, platform: &str) -> ShellState {
        ShellState::new(
            panel_open,
            fw.into(),
            platform.into(),
            if platform == "android" { "pixel-10a" } else { "iphone-18-pro" }.into(),
            IosVersion::Ios27,
            false,
            DynamicTypeSize::Large,
            true,
        )
    }

    #[test]
    fn compose_expands_scene_only_when_panel_open_and_renders_cleanly() {
        let mut fonts = Fonts::new();
        let vp = (402.0, 874.0);

        let mut closed = sample_shell(false, "react-native", "ios");
        let mut s_closed = closed.empty_scene(vp);
        closed.compose(&mut s_closed, &mut fonts, vp);
        assert_eq!(s_closed.size, vp);

        let mut open = sample_shell(true, "react-native", "ios");
        open.push_error("guest".into(), "TypeError: boom with emoji 🚀 and unicode".into(), false);
        open.inspect_mode = true;
        open.pinned_node = Some(InspectedNode {
            id: "btn1".into(),
            role: "button".into(),
            label: Some("Increment".into()),
            value: None,
            frame: UiFrame { x: 100.0, y: 200.0, width: 120.0, height: 44.0 },
        });
        open.set_toast("Saved onesim-flow.json");
        let mut s_open = open.empty_scene(vp);
        open.compose(&mut s_open, &mut fonts, vp);
        assert_eq!(s_open.size, (vp.0 + PANEL_WIDTH, vp.1));

        let pm = onesim_render::render(&s_open, &mut fonts, 1.0);
        assert_eq!((pm.width(), pm.height()), ((vp.0 + PANEL_WIDTH) as u32, vp.1 as u32));
        assert!(pm.data().iter().any(|&b| b != 0));
    }

    #[test]
    fn hit_test_covers_panel_buttons_and_redbox_blocks_phone() {
        let mut fonts = Fonts::new();
        let vp = (402.0, 874.0);
        let mut shell = sample_shell(true, "react-native", "ios");
        shell.push_error("guest".into(), String::new(), true);
        let mut scene = shell.empty_scene(vp);
        shell.compose(&mut scene, &mut fonts, vp);

        assert!(shell.redbox_open);
        assert!(shell.handles_phone_click(50.0, 50.0), "open redbox swallows clicks on phone");

        // Every registered hit rect resolves back to its own action at its center.
        for (rect, expected) in shell.hit_rects.clone() {
            let (cx, cy) = rect.center();
            assert_eq!(shell.hit_test(cx, cy), Some(expected));
        }

        // Verify Android switch button, Reload, SaveFlow, and Redbox Dismiss all exist.
        let has_action = |pred: &dyn Fn(&PanelAction) -> bool| shell.hit_rects.iter().any(|(_, a)| pred(a));
        assert!(has_action(&|a| matches!(a, PanelAction::SwitchPlatform(p) if p == "android")));
        assert!(has_action(&|a| matches!(a, PanelAction::Reload)));
        assert!(has_action(&|a| matches!(a, PanelAction::SaveFlow)));
        assert!(has_action(&|a| matches!(a, PanelAction::DismissRedbox)));
    }
}
