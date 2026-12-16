//! Liquid Glass and scroll-edge backdrop parameters shared by CPU and GPU backends.

use crate::Color;
pub use onesim_protocol::GlassVariant;
use onesim_protocol::IosVersion;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassSpec {
    pub variant: GlassVariant,
    pub tint: Option<Color>,
    pub interactive: bool,
    /// Backdrop blur sigma (pt) overriding the variant's (alert cards blur more).
    pub blur: Option<f32>,
    /// Color transform (mul, add) replacing the variant's (floating sheets and popovers are lighter).
    pub mix: Option<(f32, f32)>,
    /// Outer shadow (alpha, sigma pt, dy pt) replacing the variant's, in light appearance.
    pub shadow: Option<(f32, f32, f32)>,
    /// A plain material (UIVisualEffectView blur) with this saturation: backdrop blur and colour transform only, no
    /// lens, rim or shadow, and the backdrop is the shape's own pixels mirrored at its edges.
    pub flat: Option<f32>,
    /// Active convex droplet lens intensity (0.0 = resting surface, 1.0 = inflated crystal-clear
    /// refractive lens used by active tab pill, toggle knob, slider thumb, segmented thumb, and press).
    pub lens: f32,
    /// Optional touch-point dynamic specular shimmer in scene points: `[tx_pt, ty_pt, intensity, radius_pt]`.
    pub shimmer: Option<[f32; 4]>,
    /// Use true ellipse SDF (`.glassEffect(in: .ellipse)` or non-square `.circle`).
    pub ellipse: bool,
}

impl Default for GlassSpec {
    fn default() -> Self {
        Self {
            variant: GlassVariant::Regular,
            tint: None,
            interactive: false,
            blur: None,
            mix: None,
            shadow: None,
            flat: None,
            lens: 0.0,
            shimmer: None,
            ellipse: false,
        }
    }
}

impl GlassSpec {
    pub const fn new(variant: GlassVariant) -> Self {
        Self {
            variant,
            tint: None,
            interactive: false,
            blur: None,
            mix: None,
            shadow: None,
            flat: None,
            lens: 0.0,
            shimmer: None,
            ellipse: false,
        }
    }
}

/// Fitted optical parameters. Lengths are points, colors/mixes are 0...1.
#[derive(Debug, Clone, Copy)]
pub struct Params {
    /// Backdrop blur sigma.
    pub sigma: f32,
    /// Maximum refractive lens pull distance (pt) along the bevel normal.
    pub lens_d: f32,
    /// Convex squircle bevel width inward from the rim (pt).
    pub bevel_w: f32,
    /// Index of refraction for Snell bevel bending (> 1.0).
    pub ior: f32,
    /// Per-channel RGB chromatic dispersion split around G (`R = 1 - d, G = 1, B = 1 + d`).
    pub dispersion: f32,
    /// Fraction of unblurred sharp backdrop blended in across the refractive rim (0..1).
    pub sharp_rim: f32,
    /// Convex center radial magnification factor (`0.0` at rest, `~0.14` on active droplet lens).
    pub magnify: f32,
    /// Subtle total-internal-reflection dark inner bevel contrast (`0.0` at rest, `> 0` on active droplet).
    pub inner_edge_a: f32,
    /// Color transform of the backdrop: saturation, then `c * mul + add`.
    pub sat: f32,
    pub mul: f32,
    pub add: f32,
    /// Opaque tint color is `tint + tint_shift`.
    pub tint_shift: f32,
    /// Specular rim: white mix at its brightest, width (pt) and how much it favours the directional axis.
    pub rim_a: f32,
    pub rim_w: f32,
    pub rim_dir: f32,
    /// Rim direction: false = top-left / bottom-right diagonals (iOS 26), true = top and bottom edges (iOS 27).
    pub rim_vertical: bool,
    /// Dark hairline just outside the outline: mix toward black at its strongest (on vertical edges;
    /// 30% of that on horizontal ones) and width (pt). iOS 27 only.
    pub outline_a: f32,
    pub outline_w: f32,
    /// Outer shadow: alpha, sigma (pt), dy (pt).
    pub sh_a: f32,
    pub sh_sigma: f32,
    pub sh_dy: f32,
    /// Backdrop limited to the shape, mirrored beyond its edges (flat materials).
    pub mirror: bool,
}

pub fn params(variant: GlassVariant, dark: bool, ios: IosVersion) -> Params {
    let mut p = Params {
        sigma: 3.0,
        lens_d: 26.0,
        bevel_w: 6.5,
        ior: 1.48,
        dispersion: 0.08,
        sharp_rim: 0.55,
        magnify: 0.0,
        inner_edge_a: 0.0,
        sat: 1.0,
        mul: 0.43,
        add: 0.575,
        tint_shift: -17.0 / 255.0,
        rim_a: 0.38,
        rim_w: 1.2,
        rim_dir: 0.4,
        sh_a: 0.13,
        sh_sigma: 12.0,
        sh_dy: 5.0,
        rim_vertical: false,
        outline_a: 0.0,
        outline_w: 0.0,
        mirror: false,
    };
    match (variant, dark) {
        (GlassVariant::Regular, true) => {
            p.mul = 0.57;
            p.add = 18.0 / 255.0;
            p.rim_a = 0.15;
            p.tint_shift = 8.0 / 255.0;
            p.sh_a = 0.0;
        }
        (GlassVariant::Clear, false) => {
            p.sigma = 1.0;
            p.bevel_w = 9.0;
            p.lens_d = 32.0;
            p.ior = 1.52;
            p.dispersion = 0.14;
            p.sharp_rim = 0.85;
            p.sat = 1.03;
            p.mul = 1.0;
            p.add = 0.09;
        }
        (GlassVariant::Clear, true) => {
            p.sigma = 1.0;
            p.bevel_w = 9.0;
            p.lens_d = 32.0;
            p.ior = 1.52;
            p.dispersion = 0.14;
            p.sharp_rim = 0.85;
            p.sat = 1.03;
            p.mul = 1.0;
            p.add = 0.09;
            p.tint_shift = 8.0 / 255.0;
            p.sh_a = 0.0;
        }
        _ => {}
    }
    if ios >= IosVersion::Ios27 {
        // No outer shadow; a dark hairline outside and highlights along the top and bottom instead.
        (p.rim_w, p.rim_dir, p.rim_vertical, p.sh_a) = (3.0, 1.0, true, 0.0);
        (p.outline_a, p.outline_w) = (0.4, 0.67);
        match (variant, dark) {
            // Least-squares fit (glass.png, back buttons): gray (242,242,247) -> (246,246,250), purple (203,48,224)
            // -> (255,133,255), pink (255,45,85) -> (255,131,169), blue (0,136,255) -> (84,204,255); the
            // red-tinted circle (255,56,60) -> (235,34,36).
            (GlassVariant::Regular, false) => {
                (p.sat, p.mul, p.add, p.tint_shift, p.rim_a) =
                    (1.85, 0.48, 0.51, -21.0 / 255.0, 0.24);
                p.bevel_w = 7.0;
                p.lens_d = 24.0;
                p.sharp_rim = 0.65;
            }
            // glass-dark.png, back buttons: black -> 32, purple (219,52,242) -> (245,61,255), pink (255,55,95)
            // -> (255,63,109), blue (0,145,255) -> (0,152,255).
            (GlassVariant::Regular, true) => {
                (p.sat, p.mul, p.add, p.rim_a) = (1.37, 0.804, 0.127, 0.15);
                p.bevel_w = 7.0;
                p.lens_d = 24.0;
                p.sharp_rim = 0.65;
            }
            // purple -> (237,73,255) light, (253,76,255) dark.
            (GlassVariant::Clear, _) => {
                (p.sat, p.add) = (1.06, 0.109);
                p.bevel_w = 10.0;
                p.lens_d = 32.0;
                p.sharp_rim = 0.88;
            }
            _ => {}
        }
    }
    p
}

/// Parameters of one glass node: the variant's, with the spec's overrides and active lens blending.
pub fn spec_params(spec: &GlassSpec, dark: bool, ios: IosVersion) -> Params {
    let mut p = params(spec.variant, dark, ios);
    let has_presentation_override = spec.blur.is_some() || spec.mix.is_some();
    p.sigma = spec.blur.unwrap_or(p.sigma);
    if let Some((mul, add)) = spec.mix {
        (p.mul, p.add) = (mul, add);
    }
    if has_presentation_override {
        p.bevel_w = 4.5;
        p.lens_d = 12.0;
        p.dispersion = 0.03;
        p.sharp_rim = 0.18;
    }
    if let (Some((a, sg, dy)), false) = (spec.shadow, dark) {
        (p.sh_a, p.sh_sigma, p.sh_dy) = (a, sg, dy);
    }
    if let Some(sat) = spec.flat {
        p.lens_d = 0.0;
        p.bevel_w = 0.0;
        p.dispersion = 0.0;
        p.sharp_rim = 0.0;
        p.magnify = 0.0;
        p.inner_edge_a = 0.0;
        p.rim_a = 0.0;
        p.sh_a = 0.0;
        p.sat = sat;
        p.tint_shift = 0.0;
        p.mirror = true;
        p.outline_a = 0.0;
        return p;
    }
    let l = spec.lens.clamp(0.0, 1.0);
    if l > 0.0 {
        if spec.variant == GlassVariant::Clear && spec.blur.is_some() {
            // Transient control droplet (switch knob, slider thumb, tab/segment lens):
            // scale smoothly from optical identity at l=0 to full droplet at l=1 so
            // emergence/settling never flashes an iOS 27 dark outline or rim pop.
            p.sigma = spec.blur.unwrap_or(0.25) * l;
            p.bevel_w = 10.5 * l.sqrt();
            p.lens_d = 38.0 * l;
            p.ior = mix(1.0, 1.56, l);
            p.dispersion = 0.22 * l;
            p.sharp_rim = 1.0;
            p.magnify = 0.15 * l;
            p.inner_edge_a = (if dark { 0.20 } else { 0.13 }) * l;
            p.sat = mix(1.0, 1.18, l);
            p.mul = mix(1.0, 0.96, l);
            p.add = (if dark { 0.075 } else { 0.105 }) * l;
            p.rim_a = (if dark { 0.50 } else { 0.72 }) * l;
            p.rim_w = 3.8;
            p.rim_dir = 0.55;
            p.outline_a = 0.0;
            p.sh_a = (if dark { 0.22 } else { 0.14 }) * l;
            p.sh_sigma = 8.0;
            p.sh_dy = 3.0;
        } else {
            // Active Liquid Glass droplet profile: crystal-clear interior with strong Snell bevel
            // refraction, radial center magnification, RGB dispersion, and bright Fresnel rim.
            p.sigma = mix(p.sigma, 0.25, l);
            p.bevel_w = mix(p.bevel_w, 10.5, l);
            p.lens_d = mix(p.lens_d, 38.0, l);
            p.ior = mix(p.ior, 1.56, l);
            p.dispersion = mix(p.dispersion, 0.22, l);
            p.sharp_rim = mix(p.sharp_rim, 1.0, l);
            p.magnify = mix(p.magnify, 0.15, l);
            p.inner_edge_a = mix(p.inner_edge_a, if dark { 0.20 } else { 0.13 }, l);
            p.sat = mix(p.sat, 1.18, l);
            p.mul = mix(p.mul, 0.96, l);
            p.add = mix(p.add, if dark { 0.075 } else { 0.105 }, l);
            p.rim_a = mix(p.rim_a, if dark { 0.50 } else { 0.72 }, l);
            p.rim_w = mix(p.rim_w, 3.8, l);
            p.rim_dir = mix(p.rim_dir, 0.55, l);
            p.outline_a *= 1.0 - l;
            let droplet_sh = if dark { 0.22 } else { 0.14 } * l;
            if droplet_sh > p.sh_a {
                p.sh_a = droplet_sh;
                p.sh_sigma = mix(p.sh_sigma.max(1.0), 8.0, l);
                p.sh_dy = mix(p.sh_dy, 3.0, l);
            }
        }
    }
    p
}

/// Geometry of a single glass shape in device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
    pub ellipse: bool,
}

impl Shape {
    /// Signed distance (negative inside) and outward unit normal at `(px, py)`.
    pub fn sdf(&self, px: f32, py: f32) -> (f32, f32, f32) {
        if self.w <= 0.0 || self.h <= 0.0 {
            let (cx, cy) = (self.x + self.w * 0.5, self.y + self.h * 0.5);
            let (dx, dy) = (px - cx, py - cy);
            let len = dx.hypot(dy);
            if len > 1e-4 {
                return (len, dx / len, dy / len);
            }
            return (0.0, 0.0, -1.0);
        }
        let (cx, cy) = (self.x + self.w * 0.5, self.y + self.h * 0.5);
        let (dx, dy) = (px - cx, py - cy);
        if self.ellipse {
            let (a, b) = ((self.w * 0.5).max(1e-3), (self.h * 0.5).max(1e-3));
            let (ux, uy) = (dx / a, dy / b);
            let k0 = ux.hypot(uy);
            let (gx, gy) = (ux / a, uy / b);
            let k1 = gx.hypot(gy);
            if k1 <= 1e-6 {
                return (-a.min(b), 0.0, -1.0);
            }
            return (k0 * (k0 - 1.0) / k1, gx / k1, gy / k1);
        }
        let r = self.r.min(self.w * 0.5).min(self.h * 0.5).max(0.0);
        let (qx, qy) = (dx.abs() - (self.w * 0.5 - r), dy.abs() - (self.h * 0.5 - r));
        let (sx, sy) = (if dx >= 0.0 { 1.0 } else { -1.0 }, if dy >= 0.0 { 1.0 } else { -1.0 });
        let (mx, my) = (qx.max(0.0), qy.max(0.0));
        let ml = mx.hypot(my);
        let sd = ml + qx.max(qy).min(0.0) - r;
        let (nx, ny) = if ml > 1e-4 {
            (sx * mx / ml, sy * my / ml)
        } else if qx > qy {
            (sx, 0.0)
        } else {
            (0.0, sy)
        };
        (sd, nx, ny)
    }
}

/// Polynomial smooth minimum for two signed-distance evaluations `(sd, nx, ny)`.
/// Returns `(blended_sd, nx, ny, h)` where `h in [0, 1]` weights `a` vs `b` (`0` = pure `b`, `1` = pure `a`).
#[inline]
pub fn smin_union(a: (f32, f32, f32), b: (f32, f32, f32), k: f32) -> (f32, f32, f32, f32) {
    if k <= 1e-4 {
        return if a.0 <= b.0 { (a.0, a.1, a.2, 1.0) } else { (b.0, b.1, b.2, 0.0) };
    }
    let h = (0.5 + 0.5 * (b.0 - a.0) / k).clamp(0.0, 1.0);
    let sd = mix(b.0, a.0, h) - k * h * (1.0 - h);
    let nx = mix(b.1, a.1, h);
    let ny = mix(b.2, a.2, h);
    let len = nx.hypot(ny);
    if len > 1e-4 {
        (sd, nx / len, ny / len, h)
    } else {
        (sd, a.1, a.2, h)
    }
}

/// Convex squircle bevel Snell refraction profile at inward distance `d` across width `bevel_w`.
/// Returns `(refract_ratio, cos_i)` where `refract_ratio in [0, ~1]` scales normal displacement
/// and `cos_i in (0, 1]` drives grazing Fresnel reflections.
#[inline]
pub fn bevel_refract(d: f32, bevel_w: f32, ior: f32) -> (f32, f32) {
    if bevel_w <= 1e-4 || d >= bevel_w || ior <= 1.001 {
        return (0.0, 1.0);
    }
    let u = (d / bevel_w).clamp(0.0, 1.0);
    let t = 1.0 - u;
    let t2 = t * t;
    let t4 = t2 * t2;
    let slope = (t2 * t) / (1.0 - t4).max(0.035).sqrt();
    let inv_len = 1.0 / (1.0 + slope * slope).sqrt();
    let sin_i = slope * inv_len;
    let cos_i = inv_len;
    let sin_r = (sin_i / ior.max(1.01)).clamp(0.0, 0.995);
    let cos_r = (1.0 - sin_r * sin_r).max(0.005).sqrt();
    let ratio = ((sin_i * cos_r - cos_i * sin_r) / (cos_i * cos_r + sin_i * sin_r).max(1e-4)).max(0.0);
    (ratio, cos_i)
}

/// Page rectangle `(x, y, w, h)` (device px) that a backdrop snapshot copies for `shape` on a `pw` x `ph` canvas:
/// the shape padded by the blur radius and lens/dispersion reach, clipped to the canvas.
pub fn snapshot_rect(shape: Shape, scale: f32, p: &Params, pw: u32, ph: u32) -> (i32, i32, usize, usize) {
    snapshot_rect_bounds(shape.x, shape.y, shape.x + shape.w, shape.y + shape.h, 0.0, scale, p, pw, ph)
}

/// Page rectangle `(x, y, w, h)` (device px) for a union bounding box `(x0, y0, x1, y1)` with extra bridge pad.
#[allow(clippy::too_many_arguments)]
pub fn snapshot_rect_bounds(x0: f32, y0: f32, x1: f32, y1: f32, bridge_pad: f32, scale: f32, p: &Params, pw: u32, ph: u32) -> (i32, i32, usize, usize) {
    let pad = (p.sigma * scale * 3.0 + p.lens_d * scale * (1.0 + p.dispersion) + bridge_pad + 4.0).ceil() as i32;
    let rx0 = ((x0.floor() as i32) - pad).max(0);
    let ry0 = ((y0.floor() as i32) - pad).max(0);
    let rx1 = ((x1.ceil() as i32) + pad).min(pw as i32);
    let ry1 = ((y1.ceil() as i32) + pad).min(ph as i32);
    (rx0, ry0, (rx1 - rx0).max(1) as usize, (ry1 - ry0).max(1) as usize)
}

/// Radii of the three box blurs (Kovesi's widths) that approximate a gaussian of `sigma` pixels.
pub fn box_radii(sigma: f32) -> [usize; 3] {
    let wi = (12.0 * sigma * sigma / 3.0 + 1.0).sqrt();
    let wl = (wi.floor() as usize).max(1);
    let wl = if wl.is_multiple_of(2) { wl - 1 } else { wl };
    let m = ((12.0 * sigma * sigma - 3.0 * (wl * wl) as f32 - 12.0 * wl as f32 - 9.0) / (-4.0 * wl as f32 - 4.0)).round() as usize;
    std::array::from_fn(|i| if i < m { wl / 2 } else { wl / 2 + 1 })
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Scroll-edge effect: content under the bars is veiled toward the background color. `bar` is the
/// bottom of the navigation bar (pt); the veil is ~0.42 up there and decays below it (fitted).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollEdge {
    pub bar: f32,
    pub color: Color,
    /// Light bars tint the background slightly (252 vs 255) from the top down to ~`bar` + 12.
    pub tint: f32,
}

/// (pt relative to the bar's bottom edge, veil alpha), piecewise linear; measured on the scrolled
/// Typography fixtures (alpha = 1 - content ink ratio along a glyph stem).
const VEIL: [(f32, f32); 9] =
    [(-1e9, 0.42), (-8.0, 0.41), (-4.0, 0.31), (0.0, 0.24), (4.0, 0.17), (8.0, 0.13), (12.0, 0.095), (20.0, 0.04), (28.0, 0.012)];

fn veil(rel: f32) -> f32 {
    if rel >= 32.0 {
        return 0.0;
    }
    if rel >= VEIL[8].0 {
        return mix(VEIL[8].1, 0.0, (rel - VEIL[8].0) / (32.0 - VEIL[8].0));
    }
    for w in VEIL.windows(2) {
        if rel < w[1].0 {
            return mix(w[0].1, w[1].1, ((rel - w[0].0) / (w[1].0 - w[0].0)).clamp(0.0, 1.0));
        }
    }
    0.0
}

// Scroll-edge effect above the bar, fitted to iOS 26.5 captures (typography-scrolled at 40pt,
// Typography at 337pt, home at AX5 206pt): the veil keeps its measured ramp up to EDGE_KNEE above the
// bar's bottom, then rises to EDGE_TOP_ALPHA at the top of the screen; a blur (EDGE_SIGMA) is mixed in
// at EDGE_BLUR_TOP at the top, EDGE_BLUR_BAR at the bar's bottom, fading out EDGE_BLUR_TAIL below it.
const EDGE_TOP_ALPHA: f32 = 0.95;
const EDGE_KNEE: f32 = 8.0;
pub const EDGE_SIGMA: f32 = 1.5;
const EDGE_BLUR_TOP: f32 = 1.0;
const EDGE_BLUR_BAR: f32 = 0.55;
const EDGE_BLUR_TAIL: f32 = 7.75;

/// Veil alpha at `pt` (screen y, points) for a bar ending at `bar`: the measured ramp around the
/// bar's bottom edge, rising toward the top of the screen above it.
fn veil_at(pt: f32, bar: f32) -> f32 {
    let (rel, knee, top) = (pt - bar, -EDGE_KNEE, EDGE_TOP_ALPHA);
    if rel >= knee {
        veil(rel)
    } else {
        mix(veil(knee), top, ((knee - rel) / (knee + bar)).clamp(0.0, 1.0))
    }
}

/// iOS 27: the content under the bar is veiled almost opaquely right down to the bar's bottom edge
/// and not at all below it (typography-scrolled(-dark).png, ios27: glyph stems at ~0.88 just above the edge).
const EDGE27_ALPHA: f32 = 0.88;

fn veil_at_27(pt: f32, bar: f32, scale: f32) -> f32 {
    let below = ((pt - bar) * scale + 0.5).clamp(0.0, 1.0);
    mix(mix(EDGE27_ALPHA, EDGE_TOP_ALPHA, ((bar - pt) / bar).clamp(0.0, 1.0)), 0.0, below)
}

/// Weight of the blurred backdrop at `pt`: strongest at the top, fading out below the bar.
fn blur_at(pt: f32, bar: f32) -> f32 {
    let (rel, top, at_bar, tail) = (pt - bar, EDGE_BLUR_TOP, EDGE_BLUR_BAR, EDGE_BLUR_TAIL);
    if rel >= tail {
        0.0
    } else if rel >= 0.0 {
        mix(at_bar, 0.0, rel / tail)
    } else {
        mix(at_bar, top, (-rel / bar).clamp(0.0, 1.0))
    }
}

/// Rows (from the top of the canvas) the scroll edge touches on a `ph`-tall canvas.
pub fn edge_rows(e: &ScrollEdge, scale: f32, ph: usize) -> usize {
    (((e.bar + 32.0) * scale).ceil() as usize).min(ph)
}

/// Per-row scroll-edge terms: veil alpha, blur weight, tint, and signed hairline alpha.
/// A positive hairline alpha mixes toward white and a negative one toward black.
pub fn edge_row(e: &ScrollEdge, y: usize, scale: f32, ios: IosVersion) -> [f32; 4] {
    let pt = (y as f32 + 0.5) / scale;
    if ios == IosVersion::Ios26 {
        return [veil_at(pt, e.bar), blur_at(pt, e.bar), e.tint * ((e.bar + 12.0 - pt) / 44.0).clamp(0.0, 1.0), 0.0];
    }
    let dark = e.color.r < 0.5;
    let blur = if pt < e.bar { blur_at(pt, e.bar) } else { 0.0 };
    let tint = if dark && pt < e.bar { -8.0 / 255.0 } else { 0.0 };
    let hair = if y + 1 != (e.bar * scale).round() as usize { 0.0 } else if dark { 0.13 } else { -0.1 };
    [veil_at_27(pt, e.bar, scale), blur, tint, hair]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_edge_veil_ramp() {
        assert!((veil(-20.0) - 0.41).abs() < 1e-3 && (veil(0.0) - 0.24).abs() < 1e-6);
        assert!(veil(12.0) > veil(20.0) && veil(32.0) == 0.0 && veil(100.0) == 0.0);
    }

    #[test]
    fn bevel_refract_and_ellipse_sdf_handle_boundaries() {
        let (r0, c0) = bevel_refract(0.0, 8.0, 1.5);
        let (rm, cm) = bevel_refract(4.0, 8.0, 1.5);
        let (re, ce) = bevel_refract(8.0, 8.0, 1.5);
        assert!(r0.is_finite() && r0 > rm && rm >= re && re == 0.0);
        assert!(c0 < cm && cm <= ce && (ce - 1.0).abs() < 1e-6);
        assert_eq!(bevel_refract(1.0, 0.0, 1.5), (0.0, 1.0));
        assert_eq!(bevel_refract(1.0, 8.0, 0.8), (0.0, 1.0));

        // Square ellipse matches circle SDF and non-square ellipse has smooth finite normal.
        let circ = Shape { x: 10.0, y: 20.0, w: 40.0, h: 40.0, r: 20.0, ellipse: true };
        let rr = Shape { x: 10.0, y: 20.0, w: 40.0, h: 40.0, r: 20.0, ellipse: false };
        for (px, py) in [(30.0, 20.0), (50.0, 40.0), (15.0, 25.0), (35.0, 45.0)] {
            let a = circ.sdf(px, py);
            let b = rr.sdf(px, py);
            assert!((a.0 - b.0).abs() < 1e-3);
            assert!((a.1 - b.1).abs() < 1e-3 && (a.2 - b.2).abs() < 1e-3);
        }
        let ell = Shape { x: 0.0, y: 0.0, w: 100.0, h: 50.0, r: 50.0, ellipse: true };
        let (sd_in, nx, ny) = ell.sdf(50.0, 25.0);
        assert!(sd_in < -24.0 && nx.is_finite() && ny.is_finite());
        let deg = Shape { x: 0.0, y: 0.0, w: 0.0, h: 0.0, r: 0.0, ellipse: true };
        let (ds, _, _) = deg.sdf(3.0, 4.0);
        assert!((ds - 5.0).abs() < 1e-4);
    }

    #[test]
    fn smin_union_bridges_close_shapes_and_preserves_far_edges() {
        let a = Shape { x: 0.0, y: 0.0, w: 40.0, h: 40.0, r: 20.0, ellipse: false };
        let b = Shape { x: 46.0, y: 0.0, w: 40.0, h: 40.0, r: 20.0, ellipse: false };
        // Midpoint between x=40 and x=46 is 43 (3px outside each, should bridge when k=18).
        let (sd, _, _, h) = smin_union(a.sdf(43.0, 20.0), b.sdf(43.0, 20.0), 18.0);
        assert!(sd < 0.0, "expected liquid bridge at gap midpoint, got {sd}");
        assert!((h - 0.5).abs() < 1e-4);
        // k = 0 reduces to sharp min.
        let (sd0, _, _, _) = smin_union(a.sdf(43.0, 20.0), b.sdf(43.0, 20.0), 0.0);
        assert!((sd0 - 3.0).abs() < 1e-4);
    }

    #[test]
    fn droplet_spec_params_is_continuous_at_zero_lens() {
        let sweep = [1e-6_f32, 1e-4, 0.01, 0.05, 0.25, 0.5, 1.0];
        for ios in [IosVersion::Ios26, IosVersion::Ios27] {
            for dark in [false, true] {
                if ios >= IosVersion::Ios27 {
                    let resting = spec_params(&GlassSpec::new(GlassVariant::Clear), dark, ios);
                    assert!(resting.outline_a > 0.3, "resting iOS 27 Clear glass keeps its hairline outline");
                }

                let tiny = spec_params(
                    &GlassSpec { variant: GlassVariant::Clear, blur: Some(0.25), lens: 1e-4, ..GlassSpec::new(GlassVariant::Clear) },
                    dark,
                    ios,
                );
                assert_eq!(tiny.outline_a, 0.0, "transient control droplet must never flash dark outline");
                assert!(tiny.sigma < 1e-3 && tiny.lens_d < 0.01 && tiny.rim_a < 1e-3 && tiny.sh_a < 1e-3 && tiny.add < 1e-3);
                assert!(tiny.magnify < 1e-4 && tiny.inner_edge_a < 1e-4 && tiny.ior < 1.001);

                let full = spec_params(
                    &GlassSpec { variant: GlassVariant::Clear, blur: Some(0.25), lens: 1.0, ..GlassSpec::new(GlassVariant::Clear) },
                    dark,
                    ios,
                );
                assert_eq!(full.outline_a, 0.0);
                assert!((full.lens_d - 38.0).abs() < 1e-4 && (full.ior - 1.56).abs() < 1e-4);
                assert!(full.rim_a >= 0.5 && full.sh_a >= 0.14 && full.magnify > 0.14);

                let mut prev: Option<Params> = None;
                for &l in &sweep {
                    let cur = spec_params(
                        &GlassSpec { variant: GlassVariant::Clear, blur: Some(0.45), lens: l, ..GlassSpec::new(GlassVariant::Clear) },
                        dark,
                        ios,
                    );
                    assert_eq!(cur.outline_a, 0.0);
                    for v in [
                        cur.sigma, cur.bevel_w, cur.lens_d, cur.ior, cur.dispersion, cur.magnify,
                        cur.inner_edge_a, cur.add, cur.rim_a, cur.sh_a,
                    ] {
                        assert!(v.is_finite(), "non-finite param at lens={l} ({ios:?}, dark={dark})");
                    }
                    if let Some(p) = prev {
                        assert!(cur.sigma + 1e-6 >= p.sigma);
                        assert!(cur.bevel_w + 1e-6 >= p.bevel_w);
                        assert!(cur.lens_d + 1e-6 >= p.lens_d);
                        assert!(cur.ior + 1e-6 >= p.ior);
                        assert!(cur.dispersion + 1e-6 >= p.dispersion);
                        assert!(cur.magnify + 1e-6 >= p.magnify);
                        assert!(cur.inner_edge_a + 1e-6 >= p.inner_edge_a);
                        assert!(cur.add + 1e-6 >= p.add);
                        assert!(cur.rim_a + 1e-6 >= p.rim_a);
                        assert!(cur.sh_a + 1e-6 >= p.sh_a);
                    }
                    prev = Some(cur);
                }
            }
        }
    }
}
