// Per-pixel Liquid Glass / scroll-edge composite (mirrors onesim_render::glass::draw_group / draw_edge
// and the halo / own shadows of raster::paint_backdrop). Works on premultiplied 0..255 values.

struct C {
    i0: vec4<i32>,   // dispatch region x0, y0, w, h (page px)
    i1: vec4<i32>,   // flags (1 halo, 2 glass, 4 own shadow, 8 edge, 16 skip_blur, 32 leader_ellipse), clip count, snap w, snap h
    i2: vec4<i32>,   // snapshot x0, y0, edge rows, edge f
    i3: vec4<i32>,   // halo grid gx0, gy0, gw, gh
    i4: vec4<i32>,   // own shadow grid gx0, gy0, gw, gh
    i5: vec4<i32>,   // halo f, own f, edge bw, edge bh
    i6: vec4<i32>,   // union member count, unused...
    f0: vec4<f32>,   // shape x, y, w, h
    f1: vec4<f32>,   // shape r, lens_d (px), lens_w unused, rim_w (px)
    f2: vec4<f32>,   // sat, mul, add (0..255), rim_a
    f3: vec4<f32>,   // rim_dir, opacity, tint alpha (0 = none), vertical rim flag
    f4: vec4<f32>,   // tint rgb (0..255), outline alpha
    f5: vec4<f32>,   // halo rgb (0..255), alpha
    f6: vec4<f32>,   // own shadow rgb (0..255), alpha
    f7: vec4<f32>,   // edge colour rgb (0..255), glass outline width (px)
    f8: vec4<f32>,   // bevel_w (px), ior, dispersion, sharp_rim
    f9: vec4<f32>,   // magnify, inner_edge_a, merge_k (px), is_dark
    f10: vec4<f32>,  // shimmer_x (px), shimmer_y (px), shimmer_intensity, shimmer_radius (px)
};

@group(0) @binding(0) var<uniform> c: C;
@group(0) @binding(1) var acc: texture_2d<f32>;
@group(0) @binding(2) var blurred: texture_2d<f32>;
@group(0) @binding(3) var halo: texture_2d<f32>;
@group(0) @binding(4) var own: texture_2d<f32>;
// Layout in `params`: [clips: 2*vec4 per clip] [members: 3*vec4 per member] [edge rows: vec4 per row].
@group(0) @binding(5) var<storage, read> params: array<vec4<f32>>;
@group(0) @binding(6) var out: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(7) var linear_sampler: sampler;

struct Sd { d: f32, n: vec2<f32> };

fn shape_sdf(p: vec2<f32>, x: f32, y: f32, w: f32, h: f32, r0: f32, is_ellipse: bool) -> Sd {
    let center = vec2<f32>(x + w * 0.5, y + h * 0.5);
    let d = p - center;
    if (w <= 0.0 || h <= 0.0) {
        let len = length(d);
        if (len > 1e-4) {
            return Sd(len, d / len);
        }
        return Sd(0.0, vec2<f32>(0.0, -1.0));
    }
    if (is_ellipse) {
        let ab = max(vec2<f32>(w * 0.5, h * 0.5), vec2<f32>(1e-3));
        let u = d / ab;
        let k0 = length(u);
        let g = u / ab;
        let k1 = length(g);
        if (k1 <= 1e-6) {
            return Sd(-min(ab.x, ab.y), vec2<f32>(0.0, -1.0));
        }
        return Sd(k0 * (k0 - 1.0) / k1, g / k1);
    }
    let r = max(min(r0, min(w * 0.5, h * 0.5)), 0.0);
    let q = abs(d) - vec2<f32>(w * 0.5 - r, h * 0.5 - r);
    let s = vec2<f32>(select(-1.0, 1.0, d.x >= 0.0), select(-1.0, 1.0, d.y >= 0.0));
    let m = max(q, vec2<f32>(0.0));
    let ml = length(m);
    var n: vec2<f32>;
    if (ml > 1e-4) {
        n = s * m / ml;
    } else if (q.x > q.y) {
        n = vec2<f32>(s.x, 0.0);
    } else {
        n = vec2<f32>(0.0, s.y);
    }
    return Sd(ml + min(max(q.x, q.y), 0.0) - r, n);
}

fn smin_union(a: Sd, b: Sd, k: f32) -> vec4<f32> {
    // Returns (sd, nx, ny, h)
    if (k <= 1e-4) {
        if (a.d <= b.d) {
            return vec4<f32>(a.d, a.n.x, a.n.y, 1.0);
        }
        return vec4<f32>(b.d, b.n.x, b.n.y, 0.0);
    }
    let h = clamp(0.5 + 0.5 * (b.d - a.d) / k, 0.0, 1.0);
    let sd = mix(b.d, a.d, h) - k * h * (1.0 - h);
    let n = mix(b.n, a.n, h);
    let len = length(n);
    if (len > 1e-4) {
        return vec4<f32>(sd, n.x / len, n.y / len, h);
    }
    return vec4<f32>(sd, a.n.x, a.n.y, h);
}

fn bevel_refract(d: f32, bevel_w: f32, ior: f32) -> vec2<f32> {
    if (bevel_w <= 1e-4 || d >= bevel_w || ior <= 1.001) {
        return vec2<f32>(0.0, 1.0);
    }
    let u = clamp(d / bevel_w, 0.0, 1.0);
    let t = 1.0 - u;
    let t2 = t * t;
    let t4 = t2 * t2;
    let slope = (t2 * t) / sqrt(max(1.0 - t4, 0.035));
    let inv_len = 1.0 / sqrt(1.0 + slope * slope);
    let sin_i = slope * inv_len;
    let cos_i = inv_len;
    let sin_r = clamp(sin_i / max(ior, 1.01), 0.0, 0.995);
    let cos_r = sqrt(max(1.0 - sin_r * sin_r, 0.005));
    let ratio = max((sin_i * cos_r - cos_i * sin_r) / max(cos_i * cos_r + sin_i * sin_r, 1e-4), 0.0);
    return vec2<f32>(ratio, cos_i);
}

fn bilinear(t: texture_2d<f32>, w: i32, h: i32, px: f32, py: f32) -> vec3<f32> {
    let x = clamp(px, 0.0, f32(w) - 1.0);
    let y = clamp(py, 0.0, f32(h) - 1.0);
    let uv = (vec2<f32>(x, y) + 0.5) / vec2<f32>(textureDimensions(t));
    return textureSampleLevel(t, linear_sampler, uv, 0.0).rgb;
}

// Exact bilinear lookup of straight 0..255 RGB in `acc` (matches CPU `bilinear(&sharp)`).
fn sample_acc_bilinear(px: f32, py: f32) -> vec3<f32> {
    let dims = vec2<i32>(textureDimensions(acc));
    let x = clamp(px, 0.0, f32(dims.x) - 1.0);
    let y = clamp(py, 0.0, f32(dims.y) - 1.0);
    let xi = i32(floor(x));
    let yi = i32(floor(y));
    let xj = min(xi + 1, dims.x - 1);
    let yj = min(yi + 1, dims.y - 1);
    let fx = x - f32(xi);
    let fy = y - f32(yi);
    let c00 = textureLoad(acc, vec2<i32>(xi, yi), 0).rgb;
    let c10 = textureLoad(acc, vec2<i32>(xj, yi), 0).rgb;
    let c01 = textureLoad(acc, vec2<i32>(xi, yj), 0).rgb;
    let c11 = textureLoad(acc, vec2<i32>(xj, yj), 0).rgb;
    let top = mix(c00, c10, fx);
    let bot = mix(c01, c11, fx);
    return mix(top, bot, fy) * 255.0;
}

// Blurred coverage of a shadow grid at pixel centre (x, y).
fn grid_at(t: texture_2d<f32>, g: vec4<i32>, f: i32, x: i32, y: i32) -> f32 {
    let u = (f32(x) + 0.5 - f32(g.x)) / f32(f) - 0.5;
    let v = (f32(y) + 0.5 - f32(g.y)) / f32(f) - 0.5;
    return bilinear(t, g.z, g.w, u, v).r;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (i32(gid.x) >= c.i0.z || i32(gid.y) >= c.i0.w) { return; }
    let x = c.i0.x + i32(gid.x);
    let y = c.i0.y + i32(gid.y);
    let flags = c.i1.x;
    let px = vec2<f32>(f32(x) + 0.5, f32(y) + 0.5);
    let old = textureLoad(acc, vec2<i32>(x, y), 0);
    var a = old.a;
    var col = old.rgb * 255.0 * a;

    // Clip coverage of the ancestors.
    var m = 1.0;
    for (var k = 0; k < c.i1.y; k++) {
        let cl = params[2 * k];
        let radius = params[2 * k + 1].x;
        m *= clamp(0.5 - shape_sdf(px, cl.x, cl.y, cl.z, cl.w, radius, false).d, 0.0, 1.0);
    }

    // Glass halo (soft outer shadow), source-over.
    if ((flags & 1) != 0) {
        let gx = x - c.i3.x;
        let gy = y - c.i3.y;
        let f = c.i5.x;
        if (gx >= 0 && gy >= 0 && gx < c.i3.z * f && gy < c.i3.w * f) {
            let sa = grid_at(halo, c.i3, f, x, y) * c.f5.w;
            col = c.f5.rgb * sa * m + col * (1.0 - sa * m);
            a = sa * m + a * (1.0 - sa * m);
        }
    }

    // Glass (single shape or multi-shape smin metaball union).
    if ((flags & 2) != 0) {
        let leader_ellipse = (flags & 32) != 0;
        let skip_blur = (flags & 16) != 0;
        var sh = shape_sdf(px, c.f0.x, c.f0.y, c.f0.z, c.f0.w, c.f1.x, leader_ellipse);
        var m_op = 1.0;
        var tint_a = c.f3.z;
        var tint_pre = c.f4.rgb * tint_a;
        var center = vec2<f32>(c.f0.x + c.f0.z * 0.5, c.f0.y + c.f0.w * 0.5);
        var min_half = max(min(c.f0.z * 0.5, c.f0.w * 0.5), 1.0);

        let member_count = c.i6.x;
        let member_base = 2 * c.i1.y;
        let merge_k = c.f9.z;
        for (var mi = 0; mi < member_count; mi++) {
            let m0 = params[member_base + 3 * mi];
            let m1 = params[member_base + 3 * mi + 1];
            let m2 = params[member_base + 3 * mi + 2];
            let sm = shape_sdf(px, m0.x, m0.y, m0.z, m0.w, m1.x, m1.z != 0.0);
            let k_cap = max(min(min(c.f0.z, c.f0.w), min(m0.z, m0.w)), 4.0);
            let eff_k = clamp(merge_k, 0.0, k_cap);
            let u = smin_union(sh, sm, eff_k);
            sh = Sd(u.x, vec2<f32>(u.y, u.z));
            let hw = u.w;
            let wm = 1.0 - hw;
            m_op = mix(m1.y, m_op, hw);
            tint_pre = mix(m2.rgb * m2.w, tint_pre, hw);
            tint_a = mix(m2.w, tint_a, hw);
            let mc = vec2<f32>(m0.x + m0.z * 0.5, m0.y + m0.w * 0.5);
            let m_min_h = max(min(m0.z * 0.5, m0.w * 0.5), 1.0);
            center = mix(mc, center, hw);
            min_half = max(min_half, m_min_h * max(wm, 0.0) + min_half * hw);
        }

        let eff_op = c.f3.y * m_op;
        let outline = c.f7.w + 0.5;
        if (c.f4.w > 0.0 && sh.d > -0.5 && sh.d < outline) {
            let k = clamp(sh.d + 0.5, 0.0, 1.0) * clamp(outline - sh.d, 0.0, 1.0)
                * c.f4.w * (0.3 + 0.7 * abs(sh.n.x)) * eff_op * m;
            col = round(col * (1.0 - k));
        }

        let cov = clamp(0.5 - sh.d, 0.0, 1.0) * eff_op * m;
        if (cov > 0.0) {
            let d = max(-sh.d, 0.0);
            let bevel_w = max(min(c.f8.x, min_half * 0.85), 1.0);
            let br = bevel_refract(d, bevel_w, c.f8.y);
            let refract_ratio = br.x;
            let cos_i = br.y;
            let bevel_t = 1.0 - clamp(d / bevel_w, 0.0, 1.0);
            let disp = c.f1.y * refract_ratio;

            var mag = vec2<f32>(0.0);
            if (c.f9.x > 0.0) {
                let mk = c.f9.x * (1.0 - 0.35 * bevel_t * bevel_t);
                mag = (px - center) * mk;
            }

            let sharp_w = select(clamp(c.f8.w * bevel_t * bevel_t, 0.0, 1.0), 1.0, skip_blur);
            let dispersion = c.f8.z;
            let snap_off = vec2<f32>(f32(c.i2.x), f32(c.i2.y)) + 0.5;
            var v = vec3<f32>(0.0);
            for (var ch = 0; ch < 3; ch++) {
                let ch_scale = 1.0 + dispersion * (f32(ch) - 1.0);
                let sample_pt = px - mag - sh.n * (disp * ch_scale);
                let sv = sample_acc_bilinear(sample_pt.x - 0.5, sample_pt.y - 0.5)[ch];
                if (skip_blur) {
                    v[ch] = sv;
                } else {
                    let l = sample_pt - snap_off;
                    let bv = bilinear(blurred, c.i1.z, c.i1.w, l.x, l.y)[ch] * 255.0;
                    v[ch] = mix(bv, sv, sharp_w);
                }
            }

            let lum = 0.2126 * v.r + 0.7152 * v.g + 0.0722 * v.b;
            v = clamp((vec3<f32>(lum) + (v - vec3<f32>(lum)) * c.f2.x) * c.f2.y + vec3<f32>(c.f2.z), vec3<f32>(0.0), vec3<f32>(255.0));
            if (tint_a > 1e-4) {
                v = mix(v, clamp(tint_pre / tint_a, vec3<f32>(0.0), vec3<f32>(255.0)), tint_a);
            }

            if (c.f9.y > 0.0 && bevel_t > 0.0) {
                let u = clamp(d / bevel_w, 0.0, 1.0);
                let z = (u - 0.14) / 0.10;
                let band = exp(-z * z) * c.f9.y;
                v = mix(v, vec3<f32>(0.0), band);
            }

            let fresnel = pow(clamp(1.0 - cos_i, 0.0, 1.0), 2.5);
            let rim_w = c.f1.w;
            let dir = select((sh.n.x + sh.n.y) * -0.70710678, sh.n.y, c.f3.w != 0.0);
            let dir_w = 1.0 - c.f3.x + c.f3.x * abs(dir);
            if (d < rim_w + 1.0 || fresnel > 1e-3) {
                let rim_edge = select(0.0, clamp(1.0 - d / rim_w, 0.0, 1.0), d < rim_w + 1.0);
                let k = clamp((rim_edge + fresnel * 0.40 * bevel_t) * c.f2.w * dir_w, 0.0, 1.0);
                v = mix(v, vec3<f32>(255.0), k);
            }

            if (c.f10.z > 1e-4) {
                let r_px = max(c.f10.w, 1.0);
                let dn = length(px - c.f10.xy) / r_px;
                let glow = exp(-2.0 * dn * dn) * c.f10.z;
                let lum_boost = glow * select(0.28, 0.34, c.f9.w != 0.0);
                let rim_boost = glow * fresnel * 0.65 * dir_w;
                let boost = clamp(lum_boost + rim_boost, 0.0, 0.85);
                v = mix(v, vec3<f32>(255.0), boost);
            }

            col = mix(col, v, cov);
            a = 1.0;
        }
    }

    // The node's own shadow, source-over.
    if ((flags & 4) != 0) {
        let gx = x - c.i4.x;
        let gy = y - c.i4.y;
        let f = c.i5.y;
        if (gx >= 0 && gy >= 0 && gx < c.i4.z * f && gy < c.i4.w * f) {
            let sa = grid_at(own, c.i4, f, x, y) * c.f6.w;
            col = c.f6.rgb * sa * m + col * (1.0 - sa * m);
            a = sa * m + a * (1.0 - sa * m);
        }
    }

    // Scroll edge: veil toward the background colour with a progressive blur.
    if ((flags & 8) != 0 && y < c.i2.z) {
        let row = params[2 * c.i1.y + 3 * c.i6.x + y];
        let f = c.i2.w;
        var d = col;
        if (row.y > 0.0) {
            let u = (f32(x) + 0.5) / f32(f) - 0.5;
            let v = (f32(y) + 0.5) / f32(f) - 0.5;
            d = mix(d, bilinear(blurred, c.i5.z, c.i5.w, u, v) * 255.0, row.y);
        }
        let v = clamp(mix(d, c.f7.rgb, row.x) - vec3<f32>(row.z * 255.0), vec3<f32>(0.0), vec3<f32>(255.0));
        col = mix(d, v, m);
        col = mix(col, vec3<f32>(select(0.0, 255.0, row.w > 0.0)), abs(row.w) * m);
    }

    var rgb = vec3<f32>(0.0);
    if (a > 0.0) { rgb = col / a; }
    textureStore(out, vec2<i32>(x, y), vec4<f32>(rgb / 255.0, a));
}
