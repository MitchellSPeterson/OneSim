//! Liquid Glass backdrop effect (docs/protocol.md section F).
//!
//! A glass node (or metaball union of nodes) samples the pixels painted beneath it and renders:
//! convex squircle bevel Snell refraction (blending sharp & blurred backdrops) + RGB chromatic
//! dispersion + center magnification + luminance/color transform + tint + inner TIR bevel +
//! Fresnel specular rim + touch shimmer.
//! CPU-only, deterministic, no threads or SIMD (`wasm32-wasip1` safe).
//! Parameters are fitted per iOS release: 26.5 (`tests/fixtures/showcase-ios/README.md`) and 27.2
//! (`tests/fixtures/ios27/showcase-ios/README.md`).

pub use onesim_display::glass::*;
use crate::scene::{GlassUnion, Node, Rect};
use crate::Color;
use onesim_protocol::IosVersion;
use tiny_skia::{Mask, Pixmap};

fn clip_signature(nodes: &[Node], idx: usize) -> Vec<usize> {
    let mut chain = Vec::new();
    let mut cur = nodes[idx].parent;
    while let Some(p) = cur {
        if nodes[p].clip_radius.is_some() {
            chain.push(p);
        }
        cur = nodes[p].parent;
    }
    chain
}

fn rect_gap(a: Rect, b: Rect) -> f64 {
    let dx = (a.x - (b.x + b.w)).max(b.x - (a.x + a.w)).max(0.0);
    let dy = (a.y - (b.y + b.h)).max(b.y - (a.y + a.h)).max(0.0);
    dx.hypot(dy)
}

/// Group sibling glass nodes inside `GlassEffectContainer` or sharing `.glassEffectUnion`
/// into connected metaball components (`GlassUnion` attached to each component's paint-order leader).
/// Idempotent: clears prior grouping state first so animation & interaction passes can re-resolve safely.
pub fn resolve_glass_groups(nodes: &mut [Node]) {
    for n in nodes.iter_mut() {
        n.glass_union = None;
        n.glass_merged = false;
    }
    let eligible: Vec<usize> = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let g = n.glass.as_ref()?;
            if g.variant == GlassVariant::Identity || g.flat.is_some() || n.opacity <= 0.01 || n.bounds.w <= 0.0 || n.bounds.h <= 0.0 {
                return None;
            }
            let meta = n.glass_meta.as_ref()?;
            (meta.container.is_some() || meta.union_group.is_some()).then_some(i)
        })
        .collect();
    if eligible.len() < 2 {
        return;
    }

    let clips: Vec<Vec<usize>> = eligible.iter().map(|&i| clip_signature(nodes, i)).collect();
    let mut visited = vec![false; eligible.len()];
    let mut groups: Vec<(Vec<usize>, f32)> = Vec::new();

    for start in 0..eligible.len() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut stack = vec![start];
        let mut comp = vec![eligible[start]];
        let mut group_spacing: f32 = 0.0;

        while let Some(cur) = stack.pop() {
            let ci = eligible[cur];
            let Some(ma) = nodes[ci].glass_meta.as_ref() else { continue };
            for nxt in 0..eligible.len() {
                if visited[nxt] || clips[cur] != clips[nxt] {
                    continue;
                }
                let ni = eligible[nxt];
                let Some(mb) = nodes[ni].glass_meta.as_ref() else { continue };
                let pair_spacing = match (&ma.union_group, &mb.union_group) {
                    (Some(ua), Some(ub)) if ua == ub => {
                        Some(ma.container.as_ref().map(|c| c.1).or_else(|| mb.container.as_ref().map(|c| c.1)).unwrap_or(24.0).max(4.0))
                    }
                    (Some(_), _) | (_, Some(_)) => None,
                    (None, None) => match (&ma.container, &mb.container) {
                        (Some((ca, sa)), Some((cb, sb))) if ca == cb => {
                            let s = sa.min(*sb);
                            if s > 0.0 && rect_gap(nodes[ci].bounds, nodes[ni].bounds) <= f64::from(s) {
                                Some(s)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    },
                };
                if let Some(s) = pair_spacing {
                    visited[nxt] = true;
                    group_spacing = group_spacing.max(s);
                    stack.push(nxt);
                    comp.push(ni);
                }
            }
        }
        if comp.len() >= 2 {
            comp.sort_unstable();
            groups.push((comp, group_spacing));
        }
    }

    for (comp, spacing) in groups {
        let leader = comp[0];
        let leader_op = nodes[leader].opacity.max(1e-4);
        let max_lens = comp.iter().filter_map(|&i| nodes[i].glass.map(|g| g.lens)).fold(0.0f32, f32::max);
        let first_shimmer = comp.iter().find_map(|&i| nodes[i].glass.and_then(|g| g.shimmer));
        if let Some(lg) = nodes[leader].glass.as_mut() {
            lg.lens = lg.lens.max(max_lens);
            if lg.shimmer.is_none() {
                lg.shimmer = first_shimmer;
            }
        }
        let members: Vec<(Rect, f64, Option<Color>, f32, bool)> = comp[1..]
            .iter()
            .map(|&fi| {
                let fn_ = &mut nodes[fi];
                fn_.glass_merged = true;
                let g = fn_.glass.unwrap();
                (fn_.bounds, fn_.radius, g.tint, (fn_.opacity / leader_op).clamp(0.0, 4.0), g.ellipse)
            })
            .collect();
        nodes[leader].glass_union = Some(Box::new(GlassUnion { members, spacing }));
    }
}

/// One glass shape member for CPU drawing (`draw_group`).
#[derive(Clone, Copy)]
pub struct GroupShape {
    pub shape: Shape,
    pub tint: Option<Color>,
    pub opacity: f32,
}

/// Backdrop copy (RGB, f32 0..255) taken before the node's own shadow is painted.
pub struct Snapshot {
    x0: i32,
    y0: i32,
    w: usize,
    h: usize,
    rgb: [Vec<f32>; 3],
}

/// Copy the pixels around `shape` (padded by the blur radius, lens reach, and dispersion).
pub fn snapshot(pm: &Pixmap, shape: Shape, scale: f32, p: &Params) -> Snapshot {
    snapshot_region(pm, (shape.x, shape.y, shape.x + shape.w, shape.y + shape.h), 0.0, scale, p)
}

/// Copy the pixels around a bounding box `(x0, y0, x1, y1)` in device pixels.
pub fn snapshot_region(pm: &Pixmap, bounds: (f32, f32, f32, f32), bridge_pad: f32, scale: f32, p: &Params) -> Snapshot {
    let (x0, y0, w, h) = snapshot_rect_bounds(bounds.0, bounds.1, bounds.2, bounds.3, bridge_pad, scale, p, pm.width(), pm.height());
    let mut rgb = [vec![0f32; w * h], vec![0f32; w * h], vec![0f32; w * h]];
    // Mirror a page coordinate into [lo, hi) (flat materials see only their own backdrop).
    let fold = |v: i32, lo: f32, hi: f32| {
        let (lo, hi) = (lo.round() as i32, (hi.round() as i32).max(lo.round() as i32 + 1));
        if !p.mirror {
            return v;
        }
        let n = hi - lo;
        let m = (v - lo).rem_euclid(2 * n);
        lo + if m < n { m } else { 2 * n - 1 - m }
    };
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (fold(x0 + x as i32, bounds.0, bounds.2), fold(y0 + y as i32, bounds.1, bounds.3));
            if let Some(px) = pm.pixel(px as u32, py as u32) {
                let c = px.demultiply();
                rgb[0][y * w + x] = c.red() as f32;
                rgb[1][y * w + x] = c.green() as f32;
                rgb[2][y * w + x] = c.blue() as f32;
            }
        }
    }
    Snapshot { x0, y0, w, h, rgb }
}

/// Gaussian blur approximated by three box blurs (Kovesi's widths), edges replicated. Constant cost
/// per pixel whatever the sigma; within a few levels of the exact kernel on backdrops, far below
/// what the pixel-diff rule counts (24/255).
fn box_blur3(plane: &mut [f32], w: usize, h: usize, sigma: f32) {
    let mut tmp = vec![0f32; plane.len()];
    for r in box_radii(sigma) {
        for (src, dst) in plane.chunks_exact(w).zip(tmp.chunks_exact_mut(w)) {
            box_line(src, dst, r);
        }
        box_columns(&tmp, plane, w, h, r);
    }
}

/// Vertical box blur of radius `r`: a running sum over whole rows (vectorizes; no transpose).
fn box_columns(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    let row = |y: isize| &src[y.clamp(0, h as isize - 1) as usize * w..][..w];
    let (r, inv) = (r as isize, 1.0 / (2 * r + 1) as f32);
    let mut acc = vec![0f32; w];
    for y in -r..=r {
        acc.iter_mut().zip(row(y)).for_each(|(a, v)| *a += v);
    }
    for (y, out) in dst.chunks_exact_mut(w).enumerate() {
        out.iter_mut().zip(&acc).for_each(|(o, a)| *o = a * inv);
        let (add, sub) = (row(y as isize + r + 1), row(y as isize - r));
        acc.iter_mut().zip(add.iter().zip(sub)).for_each(|(a, (p, m))| *a += p - m);
    }
}

/// Mean over `[i - r, i + r]` (edge samples repeated), as a running sum.
fn box_line(src: &[f32], dst: &mut [f32], r: usize) {
    let n = src.len() as isize;
    let at = |i: isize| src[i.clamp(0, n - 1) as usize];
    let (r, inv) = (r as isize, 1.0 / (2 * r + 1) as f32);
    let mut acc: f32 = (-r..=r).map(at).sum();
    for (i, d) in dst.iter_mut().enumerate() {
        *d = acc * inv;
        acc += at(i as isize + r + 1) - at(i as isize - r);
    }
}

fn bilinear(pl: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let (x, y) = (x.clamp(0.0, w as f32 - 1.0), y.clamp(0.0, h as f32 - 1.0));
    let (xi, yi) = (x.floor() as usize, y.floor() as usize);
    let (xj, yj) = ((xi + 1).min(w - 1), (yi + 1).min(h - 1));
    let (fx, fy) = (x - xi as f32, y - yi as f32);
    let top = pl[yi * w + xi] * (1.0 - fx) + pl[yi * w + xj] * fx;
    let bot = pl[yj * w + xi] * (1.0 - fx) + pl[yj * w + xj] * fx;
    top * (1.0 - fy) + bot * fy
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Cap smooth-minimum `k` against a pair's smaller dimension so huge container `spacing`
/// cannot bloat the outer boundary away from the neighbor.
#[inline]
pub fn effective_merge_k(a: Shape, b: Shape, merge_k: f32) -> f32 {
    let cap = a.w.min(a.h).min(b.w.min(b.h)).max(4.0);
    merge_k.clamp(0.0, cap)
}

fn shift_tint(t: Option<Color>, p: &Params) -> ([f32; 3], f32) {
    match t {
        Some(t) => {
            let sh = p.tint_shift * 255.0;
            ([(t.r * 255.0 + sh).clamp(0.0, 255.0), (t.g * 255.0 + sh).clamp(0.0, 255.0), (t.b * 255.0 + sh).clamp(0.0, 255.0)], t.a)
        }
        None => ([0.0; 3], 0.0),
    }
}

/// Paint the glass for `spec` over `shape`. `snap` must come from [`snapshot`] with the same `shape`.
#[allow(clippy::too_many_arguments)]
pub fn draw(pm: &mut Pixmap, snap: Snapshot, shape: Shape, spec: &GlassSpec, scale: f32, dark: bool, ios: IosVersion, opacity: f32, mask: Option<&Mask>) {
    let leader = GroupShape { shape, tint: spec.tint, opacity: 1.0 };
    draw_group(pm, snap, leader, &[], 0.0, spec, scale, dark, ios, opacity, mask);
}

/// Paint a single glass shape or a metaball union of `leader` + `members` fused via polynomial `smin`.
#[allow(clippy::too_many_arguments)]
pub fn draw_group(
    pm: &mut Pixmap,
    snap: Snapshot,
    leader: GroupShape,
    members: &[GroupShape],
    merge_k: f32,
    spec: &GlassSpec,
    scale: f32,
    dark: bool,
    ios: IosVersion,
    opacity: f32,
    mask: Option<&Mask>,
) {
    let p = spec_params(spec, dark, ios);
    if spec.variant == GlassVariant::Identity {
        return;
    }
    let Snapshot { x0, y0, w, h, rgb: sharp } = snap;
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let blur_sigma = p.sigma * scale;
    let use_blur = blur_sigma > 0.35;
    let blurred = if use_blur {
        let mut b = [sharp[0].clone(), sharp[1].clone(), sharp[2].clone()];
        for pl in b.iter_mut() {
            box_blur3(pl, w, h, blur_sigma);
        }
        Some(b)
    } else {
        None
    };

    // Union bounding box + bridge expansion for loop bounds.
    let mut bx0 = leader.shape.x;
    let mut by0 = leader.shape.y;
    let mut bx1 = leader.shape.x + leader.shape.w;
    let mut by1 = leader.shape.y + leader.shape.h;
    for m in members {
        bx0 = bx0.min(m.shape.x);
        by0 = by0.min(m.shape.y);
        bx1 = bx1.max(m.shape.x + m.shape.w);
        by1 = by1.max(m.shape.y + m.shape.h);
    }
    let ow = p.outline_w * scale;
    let bridge_pad = if members.is_empty() { 0.0 } else { (merge_k * 0.35).ceil() };
    let grow = 1 + ow.ceil() as i32 + bridge_pad as i32;
    let (sx0, sy0) = (bx0.floor() as i32 - grow, by0.floor() as i32 - grow);
    let (sx1, sy1) = (bx1.ceil() as i32 + grow, by1.ceil() as i32 + grow);

    let leader_tint = shift_tint(leader.tint, &p);
    let member_tints: Vec<([f32; 3], f32)> = members.iter().map(|m| shift_tint(m.tint, &p)).collect();
    let leader_c = (leader.shape.x + leader.shape.w * 0.5, leader.shape.y + leader.shape.h * 0.5);
    let leader_min_h = (leader.shape.w * 0.5).min(leader.shape.h * 0.5).max(1.0);
    let rim_w = (p.rim_w * scale).max(1.0);
    let lens_d = p.lens_d * scale;
    let mask_data = mask.map(|m| m.data());
    let data = pm.data_mut();

    for y in sy0.max(0)..sy1.min(ph) {
        for x in sx0.max(0)..sx1.min(pw) {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let (mut sd, mut nx, mut ny) = leader.shape.sdf(fx, fy);
            let mut m_op = leader.opacity;
            let mut tint_pre = [leader_tint.0[0] * leader_tint.1, leader_tint.0[1] * leader_tint.1, leader_tint.0[2] * leader_tint.1];
            let mut tint_a = leader_tint.1;
            let (mut cx, mut cy, mut min_half) = (leader_c.0, leader_c.1, leader_min_h);

            if !members.is_empty() {
                for (m, mt) in members.iter().zip(&member_tints) {
                    let s_m = m.shape.sdf(fx, fy);
                    let eff_k = effective_merge_k(leader.shape, m.shape, merge_k);
                    let (nsd, nnx, nny, hw) = smin_union((sd, nx, ny), s_m, eff_k);
                    sd = nsd;
                    nx = nnx;
                    ny = nny;
                    // hw weights previous accumulated shape vs member m.
                    let wm = 1.0 - hw;
                    m_op = mix(m.opacity, m_op, hw);
                    for (tp, mtc) in tint_pre.iter_mut().zip(mt.0) {
                        *tp = mix(mtc * mt.1, *tp, hw);
                    }
                    tint_a = mix(mt.1, tint_a, hw);
                    let (mcx, mcy) = (m.shape.x + m.shape.w * 0.5, m.shape.y + m.shape.h * 0.5);
                    let m_min_h = (m.shape.w * 0.5).min(m.shape.h * 0.5).max(1.0);
                    cx = mix(mcx, cx, hw);
                    cy = mix(mcy, cy, hw);
                    min_half = min_half.max(m_min_h * wm.max(0.0) + min_half * hw);
                }
            }

            let mask_val = mask_data.map_or(1.0, |m| m[(y * pw + x) as usize] as f32 / 255.0);
            let eff_op = opacity * m_op;

            // Dark hairline outside the outline (over whatever is painted there).
            if p.outline_a > 0.0 && sd > -0.5 && sd < ow + 0.5 {
                let k = (sd + 0.5).clamp(0.0, 1.0)
                    * (ow + 0.5 - sd).clamp(0.0, 1.0)
                    * p.outline_a
                    * (0.3 + 0.7 * nx.abs())
                    * eff_op
                    * mask_val;
                let i = ((y * pw + x) * 4) as usize;
                for ch in 0..3 {
                    data[i + ch] = mix(data[i + ch] as f32, 0.0, k).round() as u8;
                }
            }

            let cov = (0.5 - sd).clamp(0.0, 1.0) * eff_op * mask_val;
            if cov <= 0.0 {
                continue;
            }

            let d = (-sd).max(0.0);
            let bevel_w = (p.bevel_w * scale).min(min_half * 0.85).max(1.0);
            let (refract_ratio, cos_i) = bevel_refract(d, bevel_w, p.ior);
            let bevel_t = 1.0 - (d / bevel_w).clamp(0.0, 1.0);
            let disp = lens_d * refract_ratio;

            // Radial convex center magnification (active droplet lens).
            let (mag_x, mag_y) = if p.magnify > 0.0 {
                let mk = p.magnify * (1.0 - 0.35 * bevel_t * bevel_t);
                ((fx - cx) * mk, (fy - cy) * mk)
            } else {
                (0.0, 0.0)
            };

            let sharp_w = if use_blur { (p.sharp_rim * bevel_t * bevel_t).clamp(0.0, 1.0) } else { 1.0 };
            let mut c = [0.0f32; 3];
            for ch in 0..3 {
                let ch_scale = 1.0 + p.dispersion * (ch as f32 - 1.0);
                let lx = fx - mag_x - nx * disp * ch_scale - x0 as f32 - 0.5;
                let ly = fy - mag_y - ny * disp * ch_scale - y0 as f32 - 0.5;
                let sv = bilinear(&sharp[ch], w, h, lx, ly);
                c[ch] = if let Some(bl) = &blurred {
                    let bv = bilinear(&bl[ch], w, h, lx, ly);
                    mix(bv, sv, sharp_w)
                } else {
                    sv
                };
            }

            let lum = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            for v in c.iter_mut() {
                *v = ((lum + (*v - lum) * p.sat) * p.mul + p.add * 255.0).clamp(0.0, 255.0);
            }
            if tint_a > 1e-4 {
                let inv_a = 1.0 / tint_a;
                for ch in 0..3 {
                    c[ch] = mix(c[ch], (tint_pre[ch] * inv_a).clamp(0.0, 255.0), tint_a);
                }
            }

            // Inner total-internal-reflection dark bevel band (subtle depth on active droplets).
            if p.inner_edge_a > 0.0 && bevel_t > 0.0 {
                let u = (d / bevel_w).clamp(0.0, 1.0);
                let z = (u - 0.14) / 0.10;
                let band = (-z * z).exp() * p.inner_edge_a;
                for v in c.iter_mut() {
                    *v = mix(*v, 0.0, band);
                }
            }

            // Fresnel specular rim reflection.
            let fresnel = (1.0 - cos_i).clamp(0.0, 1.0).powf(2.5);
            let dir = if p.rim_vertical { ny } else { (nx + ny) * -std::f32::consts::FRAC_1_SQRT_2 };
            let dir_w = 1.0 - p.rim_dir + p.rim_dir * dir.abs();
            if d < rim_w + 1.0 || fresnel > 1e-3 {
                let rim_edge = if d < rim_w + 1.0 { (1.0 - d / rim_w).clamp(0.0, 1.0) } else { 0.0 };
                let k = ((rim_edge + fresnel * 0.40 * bevel_t) * p.rim_a * dir_w).clamp(0.0, 1.0);
                for v in c.iter_mut() {
                    *v = mix(*v, 255.0, k);
                }
            }

            // Touch-point dynamic specular shimmer & caustic rim boost.
            if let Some([tx, ty, intensity, radius]) = spec.shimmer {
                if intensity > 1e-4 {
                    let r_px = (radius * scale).max(1.0);
                    let dn = (fx - tx * scale).hypot(fy - ty * scale) / r_px;
                    let glow = (-2.0 * dn * dn).exp() * intensity;
                    let lum_boost = glow * if dark { 0.34 } else { 0.28 };
                    let rim_boost = glow * fresnel * 0.65 * dir_w;
                    let boost = (lum_boost + rim_boost).clamp(0.0, 0.85);
                    for v in c.iter_mut() {
                        *v = mix(*v, 255.0, boost);
                    }
                }
            }

            let i = ((y * pw + x) * 4) as usize;
            for (ch, v) in c.iter().enumerate() {
                let old = data[i + ch] as f32;
                data[i + ch] = mix(old, *v, cov).round().clamp(0.0, 255.0) as u8;
            }
            data[i + 3] = 255;
        }
    }
}

pub fn draw_edge(pm: &mut Pixmap, e: &ScrollEdge, scale: f32, ios: IosVersion, mask: Option<&Mask>) {
    let (pw, ph) = (pm.width() as usize, pm.height() as usize);
    let rows = edge_rows(e, scale, ph);
    let col = [e.color.r * 255.0, e.color.g * 255.0, e.color.b * 255.0];
    // Blurred copy of the band, computed at ~1 px per point (it is soft anyway) and sampled back up.
    let f = (scale.round() as usize).max(1);
    let (bw, bh) = (pw.div_ceil(f), rows.div_ceil(f));
    let mut planes = [vec![0f32; bw * bh], vec![0f32; bw * bh], vec![0f32; bw * bh]];
    {
        let data = pm.data();
        for by in 0..bh {
            for bx in 0..bw {
                let (mut acc, mut n) = ([0f32; 3], 0f32);
                for y in by * f..((by + 1) * f).min(rows) {
                    for x in bx * f..((bx + 1) * f).min(pw) {
                        let i = (y * pw + x) * 4;
                        (0..3).for_each(|c| acc[c] += data[i + c] as f32);
                        n += 1.0;
                    }
                }
                (0..3).for_each(|c| planes[c][by * bw + bx] = acc[c] / n.max(1.0));
            }
        }
    }
    let sigma = EDGE_SIGMA * scale / f as f32;
    for pl in planes.iter_mut() {
        box_blur3(pl, bw, bh, sigma);
    }
    // Bilinear upsampling, separated: one horizontal mapping for all rows, one vertical lerp per row.
    let xmap: Vec<(usize, usize, f32)> = (0..pw)
        .map(|x| {
            let sx = ((x as f32 + 0.5) / f as f32 - 0.5).clamp(0.0, bw as f32 - 1.0);
            let xi = sx.floor() as usize;
            (xi, (xi + 1).min(bw - 1), sx - xi as f32)
        })
        .collect();
    let mut row = [vec![0f32; bw], vec![0f32; bw], vec![0f32; bw]];
    let mask_data = mask.map(|m| m.data());
    let data = pm.data_mut();
    for y in 0..rows {
        let [a, bwt, t, hair] = edge_row(e, y, scale, ios);
        if bwt > 0.0 {
            let sy = ((y as f32 + 0.5) / f as f32 - 0.5).clamp(0.0, bh as f32 - 1.0);
            let (yi, fy) = (sy.floor() as usize, sy - sy.floor());
            let yj = (yi + 1).min(bh - 1);
            for (r, pl) in row.iter_mut().zip(&planes) {
                for (bx, v) in r.iter_mut().enumerate() {
                    *v = pl[yi * bw + bx] * (1.0 - fy) + pl[yj * bw + bx] * fy;
                }
            }
        }
        let px = |d: f32, c: usize, m: f32| {
            let v = mix(d, col[c], a) - t * 255.0;
            let v = mix(d, v.clamp(0.0, 255.0), m);
            mix(v, if hair > 0.0 { 255.0 } else { 0.0 }, hair.abs() * m)
        };
        // The veil is constant along the row: unmasked pixels come from a table.
        let lut: [[u8; 256]; 3] = std::array::from_fn(|c| std::array::from_fn(|d| px(d as f32, c, 1.0).round() as u8));
        for (x, &(xi, xj, fx)) in xmap.iter().enumerate() {
            let mb = mask_data.map_or(255, |m| m[y * pw + x]);
            let i = (y * pw + x) * 4;
            for c in 0..3 {
                let d = data[i + c] as f32;
                let d = if bwt > 0.0 { mix(d, row[c][xi] * (1.0 - fx) + row[c][xj] * fx, bwt) } else { d };
                data[i + c] = if mb == 255 { lut[c][d.round() as usize] } else { px(d, c, mb as f32 / 255.0).round() as u8 };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::render;
    use crate::scene::{GlassUnion, Node, Rect};
    use crate::text::Fonts;
    use onesim_protocol::Appearance;

    fn scene(dark: bool, variant: GlassVariant, tint: Option<Color>) -> crate::Scene {
        let mut bg = Node::new("bg", "screen");
        bg.bounds = Rect { x: 0.0, y: 0.0, w: 200.0, h: 200.0 };
        bg.fill = Some(Color::rgba(203.0 / 255.0, 48.0 / 255.0, 224.0 / 255.0, 1.0));
        let mut g = Node::new("g", "glass");
        g.bounds = Rect { x: 50.0, y: 50.0, w: 100.0, h: 100.0 };
        g.radius = 20.0;
        g.glass = Some(GlassSpec { variant, tint, ..GlassSpec::new(variant) });
        let appearance = if dark { Appearance::Dark } else { Appearance::Light };
        crate::Scene {
            size: (200.0, 200.0),
            appearance,
            ios: IosVersion::Ios26,
            nodes: vec![bg, g],
            unsupported_symbols: vec![],
            notes: vec![],
        }
    }

    fn center(s: &crate::Scene) -> [u8; 3] {
        let pm = render(s, &mut Fonts::new(), 3.0);
        let p = pm.pixel(300, 300).unwrap();
        [p.red(), p.green(), p.blue()]
    }

    #[test]
    fn interior_matches_fitted_transforms() {
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= 2);
        // fixtures: purple (203,48,224) -> light (234,168,243); dark is 0.57 * raw + 17
        assert!(near(center(&scene(false, GlassVariant::Regular, None)), [234, 168, 243]));
        assert!(near(center(&scene(true, GlassVariant::Regular, None)), [133, 44, 145]));
        // clear adds ~24/255; identity paints nothing
        assert!(near(center(&scene(false, GlassVariant::Clear, None)), [229, 69, 250]));
        assert!(near(center(&scene(false, GlassVariant::Identity, None)), [203, 48, 224]));
        // an opaque tint hides the backdrop: red (255,56,60) -> (239,38,41)
        let red = Color::rgba(1.0, 56.0 / 255.0, 60.0 / 255.0, 1.0);
        assert!(near(center(&scene(false, GlassVariant::Regular, Some(red))), [239, 39, 43]));
    }

    #[test]
    fn ios27_interior_and_outline() {
        let near = |a: [u8; 3], b: [u8; 3]| {
            a.iter()
                .zip(b)
                .all(|(x, y)| (*x as i32 - y as i32).abs() <= 3)
        };
        let mut s = scene(false, GlassVariant::Regular, None);
        s.ios = IosVersion::Ios27;
        // fixtures (ios27 glass.png): purple (203,48,224) -> (255,133,255)
        assert!(near(center(&s), [255, 133, 255]), "{:?}", center(&s));
        let pm = render(&s, &mut Fonts::new(), 3.0);
        let edge = pm.pixel(149, 300).unwrap(); // just left of the shape (x = 50pt = 150px)
        assert!(edge.green() < 40, "outline {edge:?}");
    }

    #[test]
    fn optical_refraction_dispersion_shimmer_and_metaball_union() {
        // High-contrast vertical split (red left of x=100, blue right of x=100) behind a clear droplet lens.
        let mut left = Node::new("l", "fill");
        left.bounds = Rect { x: 0.0, y: 0.0, w: 100.0, h: 200.0 };
        left.fill = Some(Color::rgba(1.0, 0.0, 0.0, 1.0));
        let mut right = Node::new("r", "fill");
        right.bounds = Rect { x: 100.0, y: 0.0, w: 100.0, h: 200.0 };
        right.fill = Some(Color::rgba(0.0, 0.2, 1.0, 1.0));

        let mut lens_node = Node::new("lens", "glass");
        lens_node.bounds = Rect { x: 50.0, y: 60.0, w: 80.0, h: 80.0 };
        lens_node.radius = 40.0;
        lens_node.glass = Some(GlassSpec {
            lens: 1.0,
            shimmer: Some([70.0, 100.0, 0.8, 25.0]),
            ..GlassSpec::new(GlassVariant::Clear)
        });
        let s = crate::Scene {
            size: (200.0, 200.0),
            appearance: Appearance::Light,
            ios: IosVersion::Ios27,
            nodes: vec![left.clone(), right.clone(), lens_node],
            unsupported_symbols: vec![],
            notes: vec![],
        };
        let pm = render(&s, &mut Fonts::new(), 1.0);
        // Near bevel crossing x=100 (e.g. y=63, x=99..101), chromatic dispersion splits R and B!
        let p_disp = pm.pixel(99, 64).unwrap();
        assert!(p_disp.red() > 30 && p_disp.blue() > 30, "expected chromatic edge bend, got {p_disp:?}");
        // Shimmer at (70, 100) brightens pure red toward white more than an unshimmered point at (90, 100).
        let p_shim = pm.pixel(70, 100).unwrap();
        let p_far = pm.pixel(88, 100).unwrap();
        assert!(p_shim.green() > p_far.green() + 20, "shimmer {p_shim:?} vs far {p_far:?}");

        // Metaball union of two separated circles bridges the gap AND huge spacing does not bloat outer edge.
        let mut c1 = Node::new("c1", "glass");
        c1.bounds = Rect { x: 20.0, y: 60.0, w: 50.0, h: 50.0 };
        c1.radius = 25.0;
        c1.glass = Some(GlassSpec { tint: Some(Color::rgba(1.0, 0.0, 0.0, 0.4)), ..GlassSpec::new(GlassVariant::Regular) });
        c1.glass_union = Some(Box::new(GlassUnion {
            members: vec![(Rect { x: 76.0, y: 60.0, w: 50.0, h: 50.0 }, 25.0, Some(Color::rgba(0.0, 0.0, 1.0, 0.4)), 1.0, false)],
            spacing: 10000.0, // stress-test huge spacing
        }));
        let su = crate::Scene {
            size: (200.0, 200.0),
            appearance: Appearance::Light,
            ios: IosVersion::Ios27,
            nodes: vec![left, right, c1],
            unsupported_symbols: vec![],
            notes: vec![],
        };
        let pu = render(&su, &mut Fonts::new(), 1.0);
        // Gap midpoint (x=73, y=85) is glass-bridged: pastel green + blue from neighbor tint cross the neck!
        let mid = pu.pixel(73, 85).unwrap();
        assert!(mid.green() > 40 && mid.blue() > 80, "expected bridged liquid neck at midpoint, got {mid:?}");
        // Outer far left (x=10, y=85) must stay untouched pure red background (no bloat from spacing=10000).
        let outer = pu.pixel(10, 85).unwrap();
        assert_eq!((outer.red(), outer.green(), outer.blue()), (255, 0, 0));
    }

    #[test]
    fn resolve_glass_groups_handles_proximity_union_clips_and_zero_spacing() {
        use crate::scene::GlassMeta;
        let meta = |cid: &str, spacing: f32, union: Option<&str>| {
            Some(Box::new(GlassMeta {
                container: Some((cid.into(), spacing)),
                union_group: union.map(|u| (u.into(), "ns".into())),
                effect_id: None,
                transition: Default::default(),
            }))
        };
        let mut g1 = Node::new("g1", "glass");
        g1.bounds = Rect { x: 10.0, y: 10.0, w: 40.0, h: 40.0 };
        g1.radius = 20.0;
        g1.glass = Some(GlassSpec::new(GlassVariant::Regular));
        g1.glass_meta = meta("c1", 16.0, None);

        let mut g2 = g1.clone();
        g2.id = "g2".into();
        g2.bounds.x = 60.0; // gap = 10 <= 16
        g2.glass_meta = meta("c1", 16.0, None);

        let mut g_far = g1.clone();
        g_far.id = "gfar".into();
        g_far.bounds.x = 140.0; // gap = 40 > 16
        g_far.glass_meta = meta("c1", 16.0, None);

        let mut nodes = vec![g1, g2, g_far];
        resolve_glass_groups(&mut nodes);
        assert!(nodes[0].glass_union.is_some());
        assert_eq!(nodes[0].glass_union.as_ref().unwrap().members.len(), 1);
        assert!(nodes[1].glass_merged);
        assert!(!nodes[2].glass_merged);
        assert!(nodes[2].glass_union.is_none());

        // Zero spacing does not merge separated shapes.
        nodes[0].glass_meta = meta("c1", 0.0, None);
        nodes[1].glass_meta = meta("c1", 0.0, None);
        resolve_glass_groups(&mut nodes);
        assert!(nodes[0].glass_union.is_none() && !nodes[1].glass_merged);

        // Explicit `.glassEffectUnion` merges even across wide gap when same union id.
        nodes[0].glass_meta = meta("c1", 0.0, Some("pill"));
        nodes[2].glass_meta = meta("c1", 0.0, Some("pill"));
        resolve_glass_groups(&mut nodes);
        assert!(nodes[0].glass_union.is_some() && nodes[2].glass_merged);

        // Different ancestor clip chains never merge.
        let mut clip = Node::new("clip", "clip");
        clip.bounds = Rect { x: 0.0, y: 0.0, w: 300.0, h: 300.0 };
        clip.clip_radius = Some(8.0);
        let c0 = nodes[0].clone();
        let mut c2 = nodes[2].clone();
        c2.parent = Some(0);
        let mut clipped = vec![clip, c0, c2];
        clipped[1].parent = None;
        resolve_glass_groups(&mut clipped);
        assert!(clipped[1].glass_union.is_none() && !clipped[2].glass_merged);
    }
}
