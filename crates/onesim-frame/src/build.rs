//! Laying out the tree and presenting the result: interpolation toward the laid-out Scene, then spinners and animated
//! images at the session clock.

use crate::{Environment, FrameLoop, Framework, Tree};
use onesim_render::{build_scene_reusing_layout, Fonts, Glyph, Interaction, Live, Scene, SceneParams, SwiftUiLayoutCache};
use std::sync::Arc;

fn lay_out_once(tree: &Tree, env: &Environment, inter: &Interaction, cache: &mut SwiftUiLayoutCache, fonts: &mut Fonts) -> Scene {
    let params = SceneParams {
        viewport: (env.viewport.width, env.viewport.height),
        device: &env.device,
        scale: env.scale,
        appearance: env.appearance,
        dynamic_type: env.dynamic_type,
        ios: env.ios,
        scroll: &inter.scroll,
        sheets: &inter.sheets,
        focus: inter.focus.as_deref(),
        overscroll: inter.live(),
        status_bar: true,
        chrome: inter.chrome(),
    };
    let root = inter.styled_compose_tree(&tree.root);
    let mut scene = build_scene_reusing_layout(&root, &params, fonts, cache);
    inter.apply_text_selection(&mut scene);
    scene
}

/// The pass that runs spinners and animated images on the clock applies to every React Native Scene (activity
/// indicators, GIFs) and to any Scene showing a spinning refresh control (SwiftUI `.refreshable`).
pub fn live_applies(framework: Framework, scene: &Scene) -> bool {
    framework == Framework::ReactNative
        || scene.nodes.iter().any(|n| {
            matches!(n.glyph, Some((Glyph::Spinner { spins: true, .. } | Glyph::SpinnerLarge { spins: true, .. }, _)))
        })
}

impl FrameLoop {
    /// Lay out the current tree into `target`. A text field that appeared or went away moves focus, which lays out
    /// once more (React Native keeps its own focus rules).
    pub(crate) fn lay_out(&mut self, fonts: &mut Fonts) {
        let Some(tree) = &self.tree else {
            self.target = None;
            return;
        };
        self.layouts += 1;
        self.settle.due = true; // a new layout may need settling
        let mut scene = lay_out_once(tree, &self.env, &self.inter, &mut self.layout_cache, fonts);
        if self.framework != Framework::ReactNative && self.inter.sync_text_focus(&scene, tree.version) {
            scene = lay_out_once(tree, &self.env, &self.inter, &mut self.layout_cache, fonts);
        }
        self.report(&scene);
        self.target = Some(scene);
    }

    /// Interpolate toward `target` and run the live pass.
    pub(crate) fn present(&mut self) {
        let Some(target) = &self.target else {
            self.presented = None;
            self.live_base = None;
            return;
        };
        let mut scene = self.anim.render_scene(target);
        self.inter.apply_scroll_indicators(&mut scene);
        self.inter.apply_pressed(&mut scene);
        onesim_render::glass::resolve_glass_groups(&mut scene.nodes);
        if live_applies(self.framework, &scene) {
            self.live_base = Some((scene.clone(), self.clock.clock_ms));
            self.live_moving = self.live.apply(&mut scene, self.clock.clock_ms);
        } else {
            self.live_base = None;
            if self.live_moving {
                self.live = Live::new();
                self.live_moving = false;
            }
        }
        self.presented = Some(Arc::new(scene));
    }

    /// Move spinners and animated images on to the clock without laying out. Returns whether anything moved.
    pub(crate) fn advance_live(&mut self) -> bool {
        let clock = self.clock.clock_ms;
        let Some((base, at)) = self.live_base.as_mut().filter(|(_, at)| self.live_moving && *at != clock) else { return false };
        let mut scene = base.clone();
        *at = clock;
        self.live_moving = self.live.apply(&mut scene, clock);
        self.presented = Some(Arc::new(scene));
        true
    }
}
