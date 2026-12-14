use crate::flow::{Flow, FlowStep};
use onesim_protocol::{Appearance, ScenePhase, UiNode};

#[derive(Debug, Clone)]
pub struct FlowMeta {
    pub app: Option<String>,
    pub framework: String,
    pub platform: String,
    pub root_view: Option<String>,
    pub device: String,
    pub appearance: Appearance,
}

#[derive(Debug, Default)]
pub struct Recorder {
    active: bool,
    steps: Vec<FlowStep>,
}

impl Recorder {
    pub fn start(&mut self) {
        self.active = true;
    }

    pub fn stop(&mut self) {
        self.active = false;
    }

    pub fn clear(&mut self) {
        self.steps.clear();
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn steps(&self) -> &[FlowStep] {
        &self.steps
    }

    pub fn record_click(&mut self, tree: Option<&UiNode>, x: f64, y: f64) {
        if !self.active {
            return;
        }
        let label = tree.and_then(|root| semantic_label_at(root, x, y));
        self.steps.push(FlowStep::Click {
            label,
            x: Some(round1(x)),
            y: Some(round1(y)),
        });
    }

    pub fn record_type(&mut self, text: &str) {
        if !self.active || text.is_empty() {
            return;
        }
        if let Some(FlowStep::Type { text: prev }) = self.steps.last_mut() {
            prev.push_str(text);
        } else {
            self.steps.push(FlowStep::Type { text: text.to_string() });
        }
    }

    pub fn record_key(&mut self, key: &str) {
        if !self.active || key.is_empty() {
            return;
        }
        self.steps.push(FlowStep::Key { key: key.to_string() });
    }

    pub fn record_scroll(&mut self, x: f64, y: f64, dx: f64, dy: f64) {
        if !self.active {
            return;
        }
        if let Some(FlowStep::Scroll { x: px, y: py, dx: pdx, dy: pdy }) = self.steps.last_mut() {
            if (*px - x).abs() <= 24.0 && (*py - y).abs() <= 24.0 {
                *pdx = round1(*pdx + dx);
                *pdy = round1(*pdy + dy);
                return;
            }
        }
        self.steps.push(FlowStep::Scroll {
            x: round1(x),
            y: round1(y),
            dx: round1(dx),
            dy: round1(dy),
        });
    }

    pub fn record_drag(&mut self, x: f64, y: f64, dx: f64, dy: f64) {
        if !self.active {
            return;
        }
        self.steps.push(FlowStep::Drag {
            x: round1(x),
            y: round1(y),
            dx: round1(dx),
            dy: round1(dy),
        });
    }

    pub fn record_appearance(&mut self, mode: Appearance) {
        if !self.active {
            return;
        }
        let s = match mode {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        };
        self.steps.push(FlowStep::Appearance { mode: s.into() });
    }

    pub fn record_open_url(&mut self, url: &str) {
        if !self.active || url.trim().is_empty() {
            return;
        }
        self.steps.push(FlowStep::OpenUrl { url: url.to_string() });
    }

    pub fn record_scene_phase(&mut self, phase: ScenePhase) {
        if !self.active {
            return;
        }
        self.steps.push(FlowStep::ScenePhase { phase: phase.as_str().into() });
    }

    pub fn record_assert_text(&mut self, contains: String) {
        if contains.trim().is_empty() {
            return;
        }
        self.steps.push(FlowStep::AssertText { contains });
    }

    pub fn build_flow(&self, meta: FlowMeta) -> Flow {
        Flow {
            version: 1,
            app: meta.app,
            framework: Some(meta.framework),
            platform: Some(meta.platform),
            root_view: meta.root_view,
            device: Some(meta.device),
            appearance: Some(match meta.appearance {
                Appearance::Light => "light".into(),
                Appearance::Dark => "dark".into(),
            }),
            allow_errors: false,
            steps: self.steps.clone(),
        }
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn contains_pt(n: &UiNode, x: f64, y: f64) -> bool {
    let f = n.frame;
    x >= f.x && x < f.x + f.width && y >= f.y && y < f.y + f.height
}

fn skipped(n: &UiNode) -> bool {
    n.accessibility.as_ref().is_some_and(|a| a.hidden == Some(true) || a.suppressed)
}

/// Find the deepest semantic label under `(x, y)` that resolves unambiguously back inside that node.
pub fn semantic_label_at(tree: &UiNode, x: f64, y: f64) -> Option<String> {
    fn walk<'a>(n: &'a UiNode, x: f64, y: f64, depth: usize, out: &mut Vec<(usize, bool, &'a UiNode, String)>) {
        if skipped(n) || !contains_pt(n, x, y) {
            return;
        }
        let interactive = n.action.is_some()
            || matches!(
                n.role.as_deref(),
                Some("button" | "toggle" | "textfield" | "stepper" | "slider" | "key")
            );
        if let Some(lbl) = n.label.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            out.push((depth, interactive, n, lbl.to_string()));
        } else if let Some(id) = n
            .accessibility
            .as_ref()
            .and_then(|a| a.identifier.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            out.push((depth, interactive, n, id.to_string()));
        }
        for c in &n.children {
            walk(c, x, y, depth + 1, out);
        }
    }

    let mut hits = Vec::new();
    walk(tree, x, y, 0, &mut hits);
    // Prefer interactive nodes first, then deeper nodes (reverse pre-order).
    hits.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));

    for (_, _, node, candidate) in hits.into_iter().rev() {
        if let Ok((rx, ry)) = onesim_render::resolve_label(tree, &candidate) {
            let f = node.frame;
            if rx >= f.x - 1.0 && rx <= f.x + f.width + 1.0 && ry >= f.y - 1.0 && ry <= f.y + f.height + 1.0 {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use onesim_protocol::UiFrame;

    fn node(id: &str, role: Option<&str>, label: Option<&str>, frame: UiFrame, children: Vec<UiNode>) -> UiNode {
        UiNode {
            id: id.into(),
            kind: role.unwrap_or("vstack").into(),
            frame,
            opacity: 1.0,
            text: label.map(str::to_string),
            role: role.map(str::to_string),
            label: label.map(str::to_string),
            action: role.is_some_and(|r| r == "button").then_some(1),
            value: None,
            focused: false,
            disabled: false,
            accessibility: None,
            children,
        }
    }

    #[test]
    fn records_unique_label_and_falls_back_to_coords_when_ambiguous() {
        let tree = node(
            "root",
            None,
            None,
            UiFrame { x: 0.0, y: 0.0, width: 400.0, height: 800.0 },
            vec![
                node("b1", Some("button"), Some("Increment"), UiFrame { x: 20.0, y: 40.0, width: 120.0, height: 40.0 }, vec![]),
                node("b2", Some("button"), Some("Edit"), UiFrame { x: 20.0, y: 100.0, width: 120.0, height: 40.0 }, vec![]),
                node("b3", Some("button"), Some("Edit"), UiFrame { x: 20.0, y: 180.0, width: 120.0, height: 40.0 }, vec![]),
            ],
        );

        let mut rec = Recorder::default();
        rec.start();
        rec.record_click(Some(&tree), 50.0, 55.0);
        // Clicking the second "Edit" resolves `resolve_label("Edit")` to b2 (y=100..140), NOT b3 -> must fall back to coords.
        rec.record_click(Some(&tree), 50.0, 195.0);

        assert_eq!(
            rec.steps(),
            &[
                FlowStep::Click { label: Some("Increment".into()), x: Some(50.0), y: Some(55.0) },
                FlowStep::Click { label: None, x: Some(50.0), y: Some(195.0) },
            ]
        );
    }

    #[test]
    fn coalesces_typing_and_nearby_scrolls_and_builds_flow() {
        let mut rec = Recorder::default();
        rec.record_type("ignored while stopped");
        assert!(rec.steps().is_empty());

        rec.start();
        rec.record_type("hel");
        rec.record_type("lo");
        rec.record_key("backspace");
        rec.record_type("!");
        rec.record_scroll(100.0, 200.0, 0.0, 20.0);
        rec.record_scroll(105.0, 210.0, 0.0, 30.0);
        rec.record_scroll(200.0, 500.0, 0.0, 10.0);
        rec.record_appearance(Appearance::Dark);
        rec.record_open_url("app://home");
        rec.record_scene_phase(ScenePhase::Background);
        rec.record_assert_text("Count: 1".into());

        let flow = rec.build_flow(FlowMeta {
            app: Some("examples/swiftui-counter".into()),
            framework: "swiftui".into(),
            platform: "ios".into(),
            root_view: Some("CounterView".into()),
            device: "iphone-18-pro".into(),
            appearance: Appearance::Dark,
        });
        assert_eq!(flow.steps.len(), 9);
        assert_eq!(flow.steps[0], FlowStep::Type { text: "hello".into() });
        assert_eq!(flow.steps[1], FlowStep::Key { key: "backspace".into() });
        assert_eq!(flow.steps[2], FlowStep::Type { text: "!".into() });
        assert_eq!(flow.steps[3], FlowStep::Scroll { x: 100.0, y: 200.0, dx: 0.0, dy: 50.0 });
        assert_eq!(flow.steps[4], FlowStep::Scroll { x: 200.0, y: 500.0, dx: 0.0, dy: 10.0 });
        assert_eq!(flow.appearance.as_deref(), Some("dark"));
    }
}
