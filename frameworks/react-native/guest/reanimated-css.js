'use strict';
// Reanimated 4 CSS animations and transitions: the native half, for the OneSim guest.
//
// A port of the loop path of Reanimated's C++ CSS engine (Common/cpp/reanimated/CSS, 4.7.1): IOS_CSS_CORE_ANIMATION and
// ANDROID_CSS_PLATFORM_TRANSITIONS are off, so every CSS animation and transition is ticked by the OperationsLoop and
// written into an updates registry. Values, interpolators, progress providers, lifecycles, registries and pseudo
// selectors keep the C++ semantics (and error messages); see the "Deviations" comments for the few places that differ.
//
// Layers (lowest first, as UpdatesRegistryManager orders them): CSS transitions < animated style < CSS animations.
// The host merges them over the committed props when it emits the tree (worklets.js `overlay`).
//
// SVG: OneSim has no react-native-svg, so the SVG interpolator tables (RNSVG*) are not ported; every component uses the
// React Native style table, which is also what the C++ registry falls back to for unknown component names.

// ---------------------------------------------------------------------------------------------------------------------
// Easing (easing/*.cpp)

const EPS = 1e-6;
function firstSmallerOrEqual(x, arr) { // upper_bound - 1, clamped to 0
  let lo = 0, hi = arr.length;
  while (lo < hi) { const m = (lo + hi) >> 1; if (x < arr[m]) hi = m; else lo = m + 1; }
  return lo === 0 ? 0 : lo - 1;
}
function curve(p1, p2) { const c = 3 * p1, b = 3 * (p2 - p1) - c, a = 1 - c - b; return { a, b, c }; }
const sample = (k, t) => ((k.a * t + k.b) * t + k.c) * t;
const sampleD = (k, t) => (3 * k.a * t + 2 * k.b) * t + k.c;
function solveCurve(x, k) { // WebKit UnitBezier: Newton, then bisection to full precision
  let t = x;
  for (let i = 0; i < 8; i++) {
    const d = sample(k, t) - x;
    if (d === 0) { if (t >= 0 && t <= 1) return t; break; }
    const s = sampleD(k, t);
    if (Math.abs(s) < EPS) break;
    const step = d / s;
    t -= step;
    if (Math.abs(d) < EPS && Math.abs(step) < EPS) { if (t >= 0 && t <= 1) return t; break; }
  }
  let lo = 0, hi = 1;
  for (let i = 0; i < 60; i++) { const m = (lo + hi) / 2; if (sample(k, m) < x) lo = m; else hi = m; }
  return (lo + hi) / 2;
}
function cubicBezier(x1, y1, x2, y2) { const kx = curve(x1, x2), ky = curve(y1, y2); return (x) => sample(ky, solveCurve(x, kx)); }
function linearEasing(xs, ys) {
  return (x) => {
    const l = firstSmallerOrEqual(x, xs);
    if (l === xs.length - 1) return ys[l];
    return ys[l] + ((ys[l + 1] - ys[l]) / (xs[l + 1] - xs[l])) * (x - xs[l]);
  };
}
const stepsEasing = (xs, ys) => (x) => ys[firstSmallerOrEqual(x, xs)];
const PRESETS = {
  linear: (x) => x,
  ease: cubicBezier(0.25, 0.1, 0.25, 1), 'ease-in': cubicBezier(0.42, 0, 1, 1), 'ease-out': cubicBezier(0, 0, 0.58, 1),
  'ease-in-out': cubicBezier(0.42, 0, 0.58, 1), 'step-start': stepsEasing([0], [1]), 'step-end': stepsEasing([0, 1], [0, 1]),
};
const num = (v, what) => { if (typeof v !== 'number') throw new TypeError(`[Reanimated] ${what}: expected a number, got ${show(v)}`); return v; };
const str = (v, what) => { if (typeof v !== 'string') throw new TypeError(`[Reanimated] ${what}: expected a string, got ${show(v)}`); return v; };
function show(v) { try { return v === undefined ? 'undefined' : typeof v === 'number' && !Number.isFinite(v) ? String(v) : JSON.stringify(v); } catch (_) { return String(v); } }
function easing(cfg) {
  if (typeof cfg === 'string') {
    const f = PRESETS[cfg];
    if (!f) throw new Error(`[Reanimated] Easing function with name '${cfg}' is not defined.`);
    return f;
  }
  if (cfg && typeof cfg === 'object') {
    const name = str(cfg.name, 'easing name');
    if (name === 'cubicBezier') return cubicBezier(num(cfg.x1, 'x1'), num(cfg.y1, 'y1'), num(cfg.x2, 'x2'), num(cfg.y2, 'y2'));
    if (!Array.isArray(cfg.points)) throw new TypeError(`[Reanimated] easing ${name}: points must be an array`);
    const xs = cfg.points.map((p) => num(p.x, 'easing point x')), ys = cfg.points.map((p) => num(p.y, 'easing point y'));
    if (name === 'linear') return linearEasing(xs, ys);
    if (name === 'steps') return stepsEasing(xs, ys);
    throw new Error(`[Reanimated] Parametrized easing function with name '${name}' is not defined.`);
  }
  throw new Error('[Reanimated] Invalid easing function');
}

// ---------------------------------------------------------------------------------------------------------------------
// CSS values (common/values). A value is {t: type, ...}; a type knows can/make/emit/eq/lerp.

const isObj = (v) => v !== null && typeof v === 'object';
const lerpN = (a, b, p) => a + (b - a) * p;
const DOUBLE = {
  name: 'double', can: (v) => typeof v === 'number', make: (v) => ({ t: DOUBLE, v: num(v, 'CSSDouble') }),
  emit: (x) => x.v, eq: (a, b) => a.v === b.v, lerp: (a, b, p) => ({ t: DOUBLE, v: lerpN(a.v, b.v, p) }),
};
const TEXT_EPS = Math.fround(0.005); // facebook::react::kDefaultEpsilon
const TEXT_DOUBLE = {
  name: 'textDouble', can: DOUBLE.can, make: (v) => ({ t: TEXT_DOUBLE, v: num(v, 'CSSTextDouble') }), emit: DOUBLE.emit, eq: DOUBLE.eq,
  lerp: (a, b, p) => { const v = lerpN(a.v, b.v, p); return Math.abs(b.v - v) < TEXT_EPS ? b : { t: TEXT_DOUBLE, v }; },
};
const INTEGER = {
  name: 'integer', can: DOUBLE.can, make: (v) => ({ t: INTEGER, v: Math.trunc(num(v, 'CSSInteger')) }), emit: DOUBLE.emit, eq: DOUBLE.eq,
  lerp: (a, b, p) => ({ t: INTEGER, v: Math.round(lerpN(a.v, b.v, p)) }),
};
const INDEX = { // discrete interpolation, but not a "discrete property" (is_discrete_value is not set)
  name: 'index', can: DOUBLE.can, make: (v) => ({ t: INDEX, v: Math.trunc(num(v, 'CSSIndex')) }), emit: DOUBLE.emit, eq: DOUBLE.eq,
  lerp: (a, b, p) => (p < 0.5 ? a : b),
};
const KEYWORD = {
  name: 'keyword', discrete: true, can: (v) => typeof v === 'string', make: (v) => ({ t: KEYWORD, v: str(v, 'CSSKeyword') }),
  emit: (x) => x.v, eq: (a, b) => a.v === b.v, lerp: (a, b, p) => (p < 0.5 ? a : b),
};
const DISPLAY = {
  name: 'display', discrete: true, can: KEYWORD.can, make: (v) => ({ t: DISPLAY, v: str(v, 'CSSDisplay') }), emit: KEYWORD.emit, eq: KEYWORD.eq,
  lerp: (a, b, p) => {
    if (a.v === 'none' && p > 0) return b;
    if (b.v === 'none' && p < 1) return a;
    return p < 0.5 ? a : b;
  },
};
const BOOLEAN = {
  name: 'boolean', can: (v) => typeof v === 'boolean', make: (v) => ({ t: BOOLEAN, v: !!v }),
  emit: (x) => x.v, eq: (a, b) => a.v === b.v, lerp: (a, b, p) => (p < 0.5 ? a : b),
};
const ANGLE_NUM = /^[-+]?\d*\.?\d+$/;
function parseAngle(s) {
  let pos = 0;
  while (pos < s.length && '0123456789.-+'.includes(s[pos])) pos++;
  if (pos === s.length) throw new Error(`[Reanimated] CSSAngle: Invalid angle value: ${s}`);
  const n = s.slice(0, pos), unit = s.slice(pos);
  if (!ANGLE_NUM.test(n)) throw new Error(`[Reanimated] CSSAngle: Invalid angle value: ${s}`);
  const f = unit === 'rad' ? 1 : unit === 'deg' ? Math.PI / 180 : null;
  if (f === null) throw new Error(`[Reanimated] CSSAngle: Invalid angle unit: ${unit}`);
  return parseFloat(n) * f;
}
const ANGLE = {
  name: 'angle', can: (v) => typeof v === 'string' || typeof v === 'number', // canConstruct takes numbers, the constructor does not
  make: (v) => ({ t: ANGLE, v: parseAngle(str(v, 'CSSAngle')) }), rad: (v) => ({ t: ANGLE, v }),
  emit: (x) => `${x.v.toFixed(4)}rad`, eq: (a, b) => a.v === b.v, lerp: (a, b, p) => ({ t: ANGLE, v: lerpN(a.v, b.v, p) }),
};
const RGBA = 0, TRANSPARENT = 1;
const COLOR = {
  name: 'color', can: (v) => typeof v === 'number' || typeof v === 'boolean',
  make(v) {
    if (typeof v === 'boolean') return COLOR.transparent();
    const n = Math.trunc(num(v, 'CSSColor')) >>> 0; // int64 -> the low 32 bits, ARGB
    return { t: COLOR, type: RGBA, ch: [(n >>> 16) & 255, (n >>> 8) & 255, n & 255, (n >>> 24) & 255] };
  },
  rgba: (r, g, b, a) => ({ t: COLOR, type: RGBA, ch: [r, g, b, a] }),
  transparent: () => ({ t: COLOR, type: TRANSPARENT, ch: [0, 0, 0, 0] }),
  emit: (x) => (x.type === RGBA ? ((x.ch[3] << 24) | (x.ch[0] << 16) | (x.ch[1] << 8) | x.ch[2]) >>> 0 : 0),
  eq: (a, b) => a.type === b.type && a.ch.every((c, i) => c === b.ch[i]),
  lerp(a, b, p) {
    let f = a.ch, t = b.ch;
    if (a.type === TRANSPARENT) f = [t[0], t[1], t[2], 0];
    else if (b.type === TRANSPARENT) t = [f[0], f[1], f[2], 0];
    return { t: COLOR, type: RGBA, ch: f.map((c, i) => Math.round(Math.min(255, Math.max(0, (t[i] - c) * p + c)))) };
  },
};
// Complex values: every present field must be constructible; missing fields keep the type's defaults.
function canFields(v, fields) {
  if (!isObj(v) || Array.isArray(v)) return false;
  for (const [k, ty] of Object.entries(fields)) if (Object.prototype.hasOwnProperty.call(v, k) && !ty.can(v[k])) return false;
  return true;
}
const SHADOW_FIELDS = { offsetX: DOUBLE, offsetY: DOUBLE, blurRadius: DOUBLE, spreadDistance: DOUBLE, color: COLOR, inset: BOOLEAN };
const BOX_SHADOW = {
  name: 'boxShadow', can: (v) => canFields(v, SHADOW_FIELDS),
  def: () => ({ t: BOX_SHADOW, offsetX: DOUBLE.make(0), offsetY: DOUBLE.make(0), blurRadius: DOUBLE.make(0), spreadDistance: DOUBLE.make(0), color: COLOR.transparent(), inset: null }),
  make(v) {
    if (!isObj(v)) throw new TypeError(`[Reanimated] CSSBoxShadow: expected an object, got ${show(v)}`);
    const r = BOX_SHADOW.def();
    for (const k of ['offsetX', 'offsetY', 'blurRadius', 'spreadDistance', 'color']) if (k in v) r[k] = SHADOW_FIELDS[k].make(v[k]);
    r.inset = BOOLEAN.make('inset' in v ? v.inset : false);
    return r;
  },
  emit(x) {
    const o = { offsetX: x.offsetX.v, offsetY: x.offsetY.v, blurRadius: x.blurRadius.v, spreadDistance: x.spreadDistance.v, color: COLOR.emit(x.color) };
    if (x.inset) o.inset = x.inset.v;
    return o;
  },
  eq: (a, b) => ['offsetX', 'offsetY', 'blurRadius', 'spreadDistance'].every((k) => a[k].v === b[k].v) && COLOR.eq(a.color, b.color) &&
    (a.inset === null ? b.inset === null : b.inset !== null && a.inset.v === b.inset.v),
  canTo: (a, b) => a.inset === null || b.inset === null || a.inset.v === b.inset.v,
  lerp(a, b, p) {
    const fi = a.inset ?? b.inset ?? BOOLEAN.make(false), ti = b.inset ?? a.inset ?? BOOLEAN.make(false);
    return { t: BOX_SHADOW, offsetX: DOUBLE.lerp(a.offsetX, b.offsetX, p), offsetY: DOUBLE.lerp(a.offsetY, b.offsetY, p),
      blurRadius: DOUBLE.lerp(a.blurRadius, b.blurRadius, p), spreadDistance: DOUBLE.lerp(a.spreadDistance, b.spreadDistance, p),
      color: COLOR.lerp(a.color, b.color, p), inset: BOOLEAN.lerp(fi, ti, p) };
  },
};
const DROP_FIELDS = { offsetX: DOUBLE, offsetY: DOUBLE, standardDeviation: DOUBLE, color: COLOR };
const DROP_SHADOW = {
  name: 'dropShadow', can: (v) => canFields(v, DROP_FIELDS),
  def: () => ({ t: DROP_SHADOW, offsetX: DOUBLE.make(0), offsetY: DOUBLE.make(0), standardDeviation: DOUBLE.make(0), color: COLOR.transparent() }),
  make(v) {
    if (!isObj(v)) throw new TypeError(`[Reanimated] CSSDropShadow: expected an object, got ${show(v)}`);
    const r = DROP_SHADOW.def();
    for (const k of Object.keys(DROP_FIELDS)) if (k in v) r[k] = DROP_FIELDS[k].make(v[k]);
    return r;
  },
  emit: (x) => ({ offsetX: x.offsetX.v, offsetY: x.offsetY.v, standardDeviation: x.standardDeviation.v, color: COLOR.emit(x.color) }),
  eq: (a, b) => ['offsetX', 'offsetY', 'standardDeviation'].every((k) => a[k].v === b[k].v) && COLOR.eq(a.color, b.color),
  lerp: (a, b, p) => ({ t: DROP_SHADOW, offsetX: DOUBLE.lerp(a.offsetX, b.offsetX, p), offsetY: DOUBLE.lerp(a.offsetY, b.offsetY, p),
    standardDeviation: DOUBLE.lerp(a.standardDeviation, b.standardDeviation, p), color: COLOR.lerp(a.color, b.color, p) }),
};
const KEYWORD_ARRAY = { // CSSDiscreteArray<CSSKeyword>
  name: 'discreteArray', discrete: true, can: Array.isArray,
  make: (v) => { if (!Array.isArray(v)) throw new TypeError(`[Reanimated] CSSDiscreteArray: expected an array, got ${show(v)}`); return { t: KEYWORD_ARRAY, v: v.map((e) => KEYWORD.make(e)) }; },
  emit: (x) => x.v.map(KEYWORD.emit), eq: (a, b) => a.v.length === b.v.length && a.v.every((e, i) => e.v === b.v[i].v),
  lerp: (a, b, p) => (p < 0.5 ? a : b),
};
// CSSLength: a number, or a percentage relative to a layout metric of the view or its parent.
function lengthFromString(s) {
  if (!(s.length > 0 && s[s.length - 1] === '%')) throw new Error(`[Reanimated] CSSLength: Invalid value: ${s}`);
  const n = parseFloat(s.slice(0, -1));
  if (Number.isNaN(n)) throw new Error(`[Reanimated] CSSLength: Invalid value: ${s}`);
  return { t: LENGTH, v: n / 100, rel: true };
}
const LENGTH = {
  name: 'length', resolvable: true,
  can: (v) => typeof v === 'number' || (typeof v === 'string' && v.length > 0 && v[v.length - 1] === '%'),
  make: (v) => (typeof v === 'number' ? { t: LENGTH, v, rel: false } : lengthFromString(str(v, 'CSSLength'))),
  emit: (x) => (x.rel ? `${(x.v * 100).toFixed(6)}%` : x.v), // std::to_string
  str: (x) => (x.rel ? `${(x.v * 100).toFixed(6)}%` : x.v.toFixed(6)),
  eq: (a, b) => (a.rel === b.rel ? a.v === b.v : a.v === 0 && b.v === 0),
  resolve(x, ctx) {
    if (!x.rel) return x.v;
    const r = ctx.relTo === 'self' ? ctx.repo.getNodeProp(ctx.tag, ctx.relProp) : ctx.repo.getParentNodeProp(ctx.tag, ctx.relProp);
    return typeof r === 'number' ? x.v * r : null;
  },
  lerp(a, b, p, ctx) {
    if (a.rel === b.rel || (a.rel && b.v === 0) || (b.rel && a.v === 0)) return { t: LENGTH, v: lerpN(a.v, b.v, p), rel: a.rel || b.rel };
    const f = LENGTH.resolve(a, ctx), t = LENGTH.resolve(b, ctx);
    if (f === null || t === null) return p < 0.5 ? a : b;
    return { t: LENGTH, v: lerpN(f, t, p), rel: false };
  },
};

// CSSValueVariant: the first allowed type that can construct the value wins; different alternatives (or values that
// cannot interpolate to each other) switch at the fallback threshold.
function makeVariant(types, raw) {
  for (const t of types) if (t.can(raw)) return t.make(raw);
  throw new Error(`[Reanimated] No compatible type found for construction from: ${show(raw)}`);
}
function lerpVariant(a, b, p, ctx) {
  if (a.t !== b.t || (a.t.canTo && !a.t.canTo(a, b))) return p < ctx.threshold ? a : b;
  return a.t.lerp(a, b, p, ctx);
}
const eqValue = (a, b) => a.t === b.t && a.t.eq(a, b);

// ---------------------------------------------------------------------------------------------------------------------
// Transform matrices (common/transforms). {d: 3|4, m: number[]} row-major like the C++ arrays.

const ident = (d) => { const m = new Array(d * d).fill(0); for (let i = 0; i < d; i++) m[i * (d + 1)] = 1; return { d, m }; };
function mul(a, b) { // a * b
  const D = a.d, r = new Array(D * D).fill(0);
  for (let i = 0; i < D; i++) for (let k = 0; k < D; k++) { const t = a.m[i * D + k]; for (let j = 0; j < D; j++) r[i * D + j] += t * b.m[k * D + j]; }
  return { d: D, m: r };
}
const OPS2D = {
  rotate: (v) => [Math.cos(v), Math.sin(v), 0, -Math.sin(v), Math.cos(v), 0, 0, 0, 1],
  scale: (v) => [v, 0, 0, 0, v, 0, 0, 0, 1], scaleX: (v) => [v, 0, 0, 0, 1, 0, 0, 0, 1], scaleY: (v) => [1, 0, 0, 0, v, 0, 0, 0, 1],
  translateX: (v) => [1, 0, 0, 0, 1, 0, v, 0, 1], translateY: (v) => [1, 0, 0, 0, 1, 0, 0, v, 1],
  skewX: (v) => [1, 0, 0, Math.tan(v), 1, 0, 0, 0, 1], skewY: (v) => [1, Math.tan(v), 0, 0, 1, 0, 0, 0, 1],
};
// Deviation: C++ has no 2D create<RotateZ> (it throws "Cannot create TransformMatrix2D from: rotateZ" when a 2D matrix
// path meets rotateZ); a z rotation is a 2D rotation, so it is built like rotate.
OPS2D.rotateZ = OPS2D.rotate;
const OPS3D = {
  perspective: (v) => (v === 0 ? null : [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, -1 / v, 0, 0, 0, 1]),
  rotateX: (v) => { const c = Math.cos(v), s = Math.sin(v); return [1, 0, 0, 0, 0, c, s, 0, 0, -s, c, 0, 0, 0, 0, 1]; },
  rotateY: (v) => { const c = Math.cos(v), s = Math.sin(v); return [c, 0, -s, 0, 0, 1, 0, 0, s, 0, c, 0, 0, 0, 0, 1]; },
  rotateZ: (v) => { const c = Math.cos(v), s = Math.sin(v); return [c, s, 0, 0, -s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]; },
  scale: (v) => [v, 0, 0, 0, 0, v, 0, 0, 0, 0, v, 0, 0, 0, 0, 1], scaleX: (v) => [v, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1],
  scaleY: (v) => [1, 0, 0, 0, 0, v, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1],
  translateX: (v) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, v, 0, 0, 1], translateY: (v) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, v, 0, 1],
  skewX: (v) => [1, 0, 0, 0, Math.tan(v), 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1], skewY: (v) => [1, Math.tan(v), 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1],
};
OPS3D.rotate = OPS3D.rotateZ;
function create(type, v, d) {
  const f = (d === 4 ? OPS3D : OPS2D)[type];
  if (!f) throw new Error(`[Reanimated] Cannot create TransformMatrix${d === 4 ? '3D' : '2D'} from: ${type}`);
  const m = f(v);
  return m ? { d, m } : ident(d);
}
const from2D = (a) => { const m = a.m; return { d: 4, m: [m[0], m[1], 0, m[2], m[3], m[4], 0, m[5], 0, 0, 1, 0, m[6], m[7], 0, m[8]] }; };
function normalize(a) {
  const n = a.m.length, last = a.m[n - 1];
  if (last === 0) return null;
  if (last === 1) return { d: a.d, m: a.m.slice() };
  return { d: a.d, m: a.m.map((x) => x / last) };
}
const len2 = (v) => Math.hypot(v[0], v[1]);
const len3 = (v) => Math.hypot(v[0], v[1], v[2]);
const scaleTo = (v, L, len) => { const c = len(v); if (c !== 0) { const f = L / c; for (let i = 0; i < v.length; i++) v[i] *= f; } };
const dot = (a, b) => a.reduce((s, x, i) => s + x * b[i], 0);
const addScaled = (a, b, s) => a.map((x, i) => x + s * b[i]);
const cross3 = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const vlerp = (a, b, p) => a.map((x, i) => x + p * (b[i] - x));
function decompose2D(a) {
  const n = normalize(a);
  if (!n) return null;
  const m = n.m, translation = [m[6], m[7]];
  const rows = [[m[0], m[1]], [m[3], m[4]]];
  const scale = [len2(rows[0]), 0];
  scaleTo(rows[0], 1, len2);
  let skew = dot(rows[0], rows[1]);
  rows[1] = addScaled(rows[1], rows[0], -skew);
  scale[1] = len2(rows[1]);
  scaleTo(rows[1], 1, len2);
  skew /= scale[1];
  if (rows[0][0] * rows[1][1] - rows[0][1] * rows[1][0] < 0) {
    scale[0] *= -1; scale[1] *= -1;
    for (const r of rows) { r[0] *= -1; r[1] *= -1; }
  }
  return { scale, skew, rotation: Math.atan2(rows[0][1], rows[0][0]), translation };
}
const ieeeRemainder = (x, y) => x - y * roundHalfEven(x / y);
function roundHalfEven(x) { const r = Math.round(x); return Math.abs(x % 1) === 0.5 && r % 2 !== 0 ? r - 1 : r; }
function interp2D(a, b, p) {
  const delta = ieeeRemainder(b.rotation - a.rotation, 2 * Math.PI);
  return { scale: vlerp(a.scale, b.scale, p), skew: a.skew + (b.skew - a.skew) * p, rotation: a.rotation + p * delta, translation: vlerp(a.translation, b.translation, p) };
}
function recompose2D(d) {
  let r = ident(3);
  for (let i = 0; i < 3; i++) r.m[6 + i] += d.translation[0] * r.m[i] + d.translation[1] * r.m[3 + i];
  if (d.rotation !== 0) r = mul(create('rotate', d.rotation, 3), r);
  if (d.skew !== 0) { const t = ident(3); t.m[3] = d.skew; r = mul(t, r); }
  for (let i = 0; i < 3; i++) { r.m[i] *= d.scale[0]; r.m[3 + i] *= d.scale[1]; }
  return r;
}
const det3 = (a, b, c, d, e, f, g, h, i) => a * e * i + b * f * g + c * d * h - c * e * g - b * d * i - a * f * h;
function det4(M) {
  const [a1, b1, c1, d1, a2, b2, c2, d2, a3, b3, c3, d3, a4, b4, c4, d4] = M;
  return a1 * det3(b2, b3, b4, c2, c3, c4, d2, d3, d4) - b1 * det3(a2, a3, a4, c2, c3, c4, d2, d3, d4) +
    c1 * det3(a2, a3, a4, b2, b3, b4, d2, d3, d4) - d1 * det3(a2, a3, a4, b2, b3, b4, c2, c3, c4);
}
function adjugate4(M) {
  const [a1, b1, c1, d1, a2, b2, c2, d2, a3, b3, c3, d3, a4, b4, c4, d4] = M, r = new Array(16);
  r[0] = det3(b2, b3, b4, c2, c3, c4, d2, d3, d4); r[4] = -det3(a2, a3, a4, c2, c3, c4, d2, d3, d4);
  r[8] = det3(a2, a3, a4, b2, b3, b4, d2, d3, d4); r[12] = -det3(a2, a3, a4, b2, b3, b4, c2, c3, c4);
  r[1] = -det3(b1, b3, b4, c1, c3, c4, d1, d3, d4); r[5] = det3(a1, a3, a4, c1, c3, c4, d1, d3, d4);
  r[9] = -det3(a1, a3, a4, b1, b3, b4, d1, d3, d4); r[13] = det3(a1, a3, a4, b1, b3, b4, c1, c3, c4);
  r[2] = det3(b1, b2, b4, c1, c2, c4, d1, d2, d4); r[6] = -det3(a1, a2, a4, c1, c2, c4, d1, d2, d4);
  r[10] = det3(a1, a2, a4, b1, b2, b4, d1, d2, d4); r[14] = -det3(a1, a2, a4, b1, b2, b4, c1, c2, c4);
  r[3] = -det3(b1, b2, b3, c1, c2, c3, d1, d2, d3); r[7] = det3(a1, a2, a3, c1, c2, c3, d1, d2, d3);
  r[11] = -det3(a1, a2, a3, b1, b2, b3, d1, d2, d3); r[15] = det3(a1, a2, a3, b1, b2, b3, c1, c2, c3);
  return r;
}
const isNormal = (x) => Number.isFinite(x) && x !== 0 && Math.abs(x) >= 2.2250738585072014e-308;
function perspectiveOf(m) {
  const p = m.slice();
  p[3] = 0; p[7] = 0; p[11] = 0; p[15] = 1;
  if (det4(p) === 0) return null;
  if (m[3] === 0 && m[7] === 0 && m[11] === 0) return [0, 0, 0, 1];
  const det = det4(p);
  if (!isNormal(det)) return null;
  let inv = adjugate4(p).map((x) => x / det);
  const t = inv.slice(); // transpose
  for (let i = 0; i < 4; i++) for (let j = 0; j < 4; j++) t[i * 4 + j] = inv[j * 4 + i];
  inv = t;
  const rhs = [m[3], m[7], m[11], m[15]], r = [0, 0, 0, 0];
  for (let i = 0; i < 4; i++) for (let j = 0; j < 4; j++) r[i] += rhs[j] * inv[j * 4 + i];
  return r;
}
function quaternionOf(rows) {
  const [[m00, m01, m02], [m10, m11, m12], [m20, m21, m22]] = rows, q = { x: 0, y: 0, z: 0, w: 0 };
  const trace = m00 + m11 + m22;
  if (trace > 0) {
    const s = 0.5 / Math.sqrt(trace + 1);
    q.w = 0.25 / s; q.x = (m21 - m12) * s; q.y = (m02 - m20) * s; q.z = (m10 - m01) * s;
  } else if (m00 > m11 && m00 > m22) {
    const s = 2 * Math.sqrt(1 + m00 - m11 - m22);
    q.w = (m21 - m12) / s; q.x = 0.25 * s; q.y = (m01 + m10) / s; q.z = (m02 + m20) / s;
  } else if (m11 > m22) {
    const s = 2 * Math.sqrt(1 + m11 - m00 - m22);
    q.w = (m02 - m20) / s; q.x = (m01 + m10) / s; q.y = 0.25 * s; q.z = (m12 + m21) / s;
  } else {
    const s = 2 * Math.sqrt(1 + m22 - m00 - m11);
    q.w = (m10 - m01) / s; q.x = (m02 + m20) / s; q.y = (m12 + m21) / s; q.z = 0.25 * s;
  }
  return q;
}
function decompose3D(a) {
  const n = normalize(a);
  if (!n) return null;
  const m = n.m, perspective = perspectiveOf(m);
  if (!perspective) return null;
  const translation = [m[12], m[13], m[14]];
  const rows = [0, 1, 2].map((i) => [m[i * 4], m[i * 4 + 1], m[i * 4 + 2]]);
  const scale = [0, 0, 0], skew = [0, 0, 0];
  scale[0] = len3(rows[0]); scaleTo(rows[0], 1, len3);
  skew[0] = dot(rows[0], rows[1]); rows[1] = addScaled(rows[1], rows[0], -skew[0]);
  scale[1] = len3(rows[1]); scaleTo(rows[1], 1, len3);
  skew[0] /= scale[1];
  skew[1] = dot(rows[0], rows[2]); rows[2] = addScaled(rows[2], rows[0], -skew[1]);
  skew[2] = dot(rows[1], rows[2]); rows[2] = addScaled(rows[2], rows[1], -skew[2]);
  scale[2] = len3(rows[2]); scaleTo(rows[2], 1, len3);
  skew[1] /= scale[2]; skew[2] /= scale[2];
  if (dot(rows[0], cross3(rows[1], rows[2])) < 0) {
    for (let i = 0; i < 3; i++) scale[i] *= -1;
    for (const r of rows) for (let i = 0; i < 3; i++) r[i] *= -1;
  }
  return { scale, skew, quaternion: quaternionOf(rows), translation, perspective };
}
function slerp(a, b, t) {
  const c = { ...a };
  let cos = c.x * b.x + c.y * b.y + c.z * b.z + c.w * b.w;
  if (cos < 0) { c.x = -c.x; c.y = -c.y; c.z = -c.z; c.w = -c.w; cos = -cos; }
  if (cos > 1) cos = 1;
  const sin = Math.sqrt(1 - cos * cos);
  if (sin < 1e-5) return a;
  const half = Math.acos(cos), s = Math.sin((1 - t) * half) / sin, inv = Math.sin(t * half) / sin;
  return { x: c.x * s + b.x * inv, y: c.y * s + b.y * inv, z: c.z * s + b.z * inv, w: c.w * s + b.w * inv };
}
const interp3D = (a, b, p) => ({ scale: vlerp(a.scale, b.scale, p), skew: vlerp(a.skew, b.skew, p), quaternion: slerp(a.quaternion, b.quaternion, p),
  translation: vlerp(a.translation, b.translation, p), perspective: vlerp(a.perspective, b.perspective, p) });
function fromQuaternion(q) {
  const xx = q.x * q.x, yy = q.y * q.y, zz = q.z * q.z, xz = q.x * q.z, xy = q.x * q.y, yz = q.y * q.z, xw = q.w * q.x, yw = q.w * q.y, zw = q.w * q.z;
  return { d: 4, m: [1 - 2 * (yy + zz), 2 * (xy - zw), 2 * (xz + yw), 0, 2 * (xy + zw), 1 - 2 * (xx + zz), 2 * (yz - xw), 0,
    2 * (xz - yw), 2 * (yz + xw), 1 - 2 * (xx + yy), 0, 0, 0, 0, 1] };
}
function recompose3D(d) {
  let r = ident(4);
  for (let i = 0; i < 4; i++) r.m[3 + i * 4] = d.perspective[i];
  for (let i = 0; i < 4; i++) r.m[12 + i] += d.translation[0] * r.m[i] + d.translation[1] * r.m[4 + i] + d.translation[2] * r.m[8 + i];
  r = mul(fromQuaternion(d.quaternion), r);
  const [xy, xz, yz] = d.skew;
  if (yz !== 0 || xz !== 0 || xy !== 0) {
    const t = ident(4); // reused cumulatively, as in the C++
    if (yz !== 0) { t.m[9] = yz; r = mul(t, r); }
    if (xz !== 0) { t.m[8] = xz; r = mul(t, r); }
    if (xy !== 0) { t.m[4] = xy; r = mul(t, r); }
  }
  for (let i = 0; i < 4; i++) { r.m[i] *= d.scale[0]; r.m[4 + i] *= d.scale[1]; r.m[8 + i] *= d.scale[2]; }
  return r;
}
function interpMatrix(p, a, b) { // TransformOperationInterpolator<MatrixOperation>::interpolateMatrix
  const is3 = a.d === 4, da = is3 ? decompose3D(a) : decompose2D(a), db = is3 ? decompose3D(b) : decompose2D(b);
  if (!da || !db) return p < 0.5 ? a : b;
  return is3 ? recompose3D(interp3D(da, db, p)) : recompose2D(interp2D(da, db, p));
}
const matEq = (a, b) => a.d === b.d && a.m.every((x, i) => x === b.m[i]);
function matrixValue(v) { // MatrixOperation(value): 9 values, or 16 in 2D-compatible form, are a 2D matrix
  if (!Array.isArray(v)) throw new TypeError(`[Reanimated] matrix: expected an array, got ${show(v)}`);
  const n = v.length, at = (i) => num(v[i], 'matrix');
  if (n === 9) return { d: 3, m: v.map((_, i) => at(i)) };
  if (n === 16 && at(2) === 0 && at(6) === 0 && at(10) === 1 && at(11) === 0 && at(14) === 0 && at(15) === 1) {
    return { d: 3, m: [0, 1, 3, 4, 5, 7, 12, 13, 15].map(at) };
  }
  if (n !== 16) throw new Error(`[Reanimated] TransformMatrix3D: Invalid matrix size: ${n}`);
  return { d: 4, m: v.map((_, i) => at(i)) };
}

// ---------------------------------------------------------------------------------------------------------------------
// Style operations (transform and filter lists).

const T_ORDER = ['perspective', 'rotate', 'rotateX', 'rotateY', 'rotateZ', 'scale', 'scaleX', 'scaleY', 'translateX', 'translateY', 'skewX', 'skewY', 'matrix'];
const T_ANGLE = new Set(['rotate', 'rotateX', 'rotateY', 'rotateZ', 'skewX', 'skewY']);
const T_SCALE = new Set(['scale', 'scaleX', 'scaleY']);
const sanitizePerspective = (v) => (v < 0 ? Math.min(v, -1) : Math.max(v, 1));
const tOp = (type, v) => ({ type, v });
const matOp = (mat) => ({ type: 'matrix', mat, is3D: mat.d === 4 });
function opIs3D(op) {
  if (op.type === 'perspective' || op.type === 'rotateX' || op.type === 'rotateY') return true;
  return op.type === 'matrix' ? op.is3D : false;
}
const shouldResolve = (op) => (op.type === 'translateX' || op.type === 'translateY') && op.v.rel;
function opToMatrix(op, force3D) {
  if (op.type === 'matrix') {
    if (!op.mat) throw new Error('[Reanimated] Cannot convert unprocessed transform operations to the matrix.');
    return force3D && op.mat.d === 3 ? from2D(op.mat) : op.mat;
  }
  if (shouldResolve(op)) throw new Error(`[Reanimated] Cannot convert unresolved relative translate value to matrix: ${LENGTH.str(op.v)}`);
  if (op.type === 'perspective' || op.type === 'rotateX' || op.type === 'rotateY') return create(op.type, op.v.v, 4);
  return create(op.type, op.v.v, opIs3D(op) || force3D ? 4 : 3);
}
function transformFrom(raw) { // TransformOperation::fromJSIValue / fromDynamic
  if (!isObj(raw)) throw new Error('[Reanimated] TransformOperation must be an object.');
  const keys = Object.keys(raw);
  if (keys.length !== 1) throw new Error('[Reanimated] TransformOperation must have exactly one property.');
  const type = keys[0], v = raw[type];
  if (!T_ORDER.includes(type)) throw new Error(`[Reanimated] Unknown transform operation: ${type}`);
  if (type === 'perspective') return tOp(type, DOUBLE.make(sanitizePerspective(num(v, 'perspective'))));
  if (T_ANGLE.has(type)) return tOp(type, ANGLE.make(str(v, type)));
  if (T_SCALE.has(type)) return tOp(type, DOUBLE.make(num(v, type)));
  if (type === 'translateX' || type === 'translateY') return tOp(type, typeof v === 'number' ? LENGTH.make(v) : lengthFromString(str(v, type)));
  return matOp(matrixValue(v));
}
function emitOp(op) {
  if (op.type === 'matrix') return { matrix: opToMatrix(op, false).m.slice() };
  if (op.type === 'perspective') return { perspective: Number.isFinite(op.v.v) ? op.v.v : null };
  return { [op.type]: op.v.t.emit(op.v) };
}
function opEq(a, b) {
  if (a.type !== b.type) return false;
  if (a.type === 'matrix') {
    if (!!a.mat !== !!b.mat) return false;
    return a.mat ? matEq(a.mat, b.mat) : a.ops.length === b.ops.length && a.ops.every((o, i) => o === b.ops[i]); // shared_ptr identity
  }
  return eqValue(a.v, b.v);
}
// MatrixOperation(TransformOperations): flatten nested op lists, multiply runs of matrix-convertible operations and
// keep relative translates (resolved against the layout when interpolated).
function simplifyOps(ops) {
  const queue = ops.slice(), flat = [];
  let is3D = false;
  while (queue.length) {
    const op = queue.shift();
    if (op.type === 'matrix' && op.ops) { queue.unshift(...op.ops); continue; }
    if (opIs3D(op)) is3D = true;
    flat.push(op);
  }
  const fromOps = (list) => { let r = ident(is3D ? 4 : 3); for (let i = list.length - 1; i >= 0; i--) r = mul(r, opToMatrix(list[i], is3D)); return r; };
  const result = [];
  let run = [];
  for (const op of flat) {
    if (shouldResolve(op)) { if (run.length) { result.push(matOp(fromOps(run))); run = []; } result.push(op); } else run.push(op);
  }
  if (!result.length) return { type: 'matrix', mat: fromOps(run), is3D };
  result.push(matOp(fromOps(run)));
  return { type: 'matrix', ops: result, is3D };
}
const TRANSFORM_DEFAULTS = {
  perspective: tOp('perspective', DOUBLE.make(Infinity)), rotate: tOp('rotate', ANGLE.rad(0)), rotateX: tOp('rotateX', ANGLE.rad(0)),
  rotateY: tOp('rotateY', ANGLE.rad(0)), rotateZ: tOp('rotateZ', ANGLE.rad(0)), scale: tOp('scale', DOUBLE.make(1)),
  scaleX: tOp('scaleX', DOUBLE.make(1)), scaleY: tOp('scaleY', DOUBLE.make(1)), translateX: tOp('translateX', LENGTH.make(0)),
  translateY: tOp('translateY', LENGTH.make(0)), skewX: tOp('skewX', ANGLE.rad(0)), skewY: tOp('skewY', ANGLE.rad(0)), matrix: matOp(ident(3)),
};
const TRANSLATE_REL = { translateX: ['self', 'width'], translateY: ['self', 'height'] };
const relCtx = (ctx, type) => ({ ...ctx, relTo: TRANSLATE_REL[type][0], relProp: TRANSLATE_REL[type][1] });
function resolveOp(op, ctx) {
  const v = LENGTH.resolve(op.v, relCtx(ctx, op.type));
  if (v === null) throw new Error(`[Reanimated] Cannot resolve resolvable operation: ${op.type} for node with tag: ${ctx.tag}`);
  return tOp(op.type, LENGTH.make(v));
}
function matrixOfOp(op, is3D, ctx) {
  if (op.mat) return is3D && !op.is3D ? from2D(op.mat) : op.mat;
  const ops = op.ops.map((o) => (shouldResolve(o) ? resolveOp(o, ctx) : o));
  let r = ident(is3D ? 4 : 3);
  for (let i = ops.length - 1; i >= 0; i--) r = mul(r, opToMatrix(ops[i], is3D));
  return r;
}
function lerpTransformOp(a, b, p, ctx) {
  switch (a.type) {
    case 'perspective': {
      if (!Number.isFinite(a.v.v) || !Number.isFinite(b.v.v)) {
        const fr = 1 / a.v.v, tr = 1 / b.v.v, r = fr + p * (tr - fr);
        return tOp('perspective', DOUBLE.make(r === 0 ? Infinity : sanitizePerspective(1 / r)));
      }
      return tOp('perspective', DOUBLE.lerp(a.v, b.v, p));
    }
    case 'matrix': {
      const is3D = opIs3D(a) || opIs3D(b);
      const r = interpMatrix(p, matrixOfOp(a, is3D, ctx), matrixOfOp(b, is3D, ctx));
      return matOp(is3D ? r : from2D(r));
    }
    case 'translateX': case 'translateY': return tOp(a.type, LENGTH.lerp(a.v, b.v, p, relCtx(ctx, a.type)));
    default: return tOp(a.type, a.v.t.lerp(a.v, b.v, p));
  }
}
const canConvert = (op, to) => (op.type === 'rotateZ' && to === 'rotate') || (op.type === 'scale' && (to === 'scaleX' || to === 'scaleY'));
function convertOp(op, to) {
  if (op.type === 'rotateZ') return [tOp('rotate', op.v)];
  return to === 'scaleX' ? [tOp('scaleX', op.v), tOp('scaleY', op.v)] : [tOp('scaleY', op.v), tOp('scaleX', op.v)];
}
function transformPair(from, to) { // TransformsStyleInterpolator::createInterpolationPair
  const fr = [], tr = [], lastFrom = new Map(), lastTo = new Map();
  let i = 0, j = 0, matrices = false;
  for (let k = 0; k < from.length; k++) { if (from[k].type === 'matrix') { matrices = true; break; } lastFrom.set(from[k].type, k); }
  for (let k = 0; k < to.length && !matrices; k++) { if (to[k].type === 'matrix') { matrices = true; break; } lastTo.set(to[k].type, k); }
  const addConverted = (src, tgt, srcOut, tgtOut) => {
    const conv = convertOp(src, tgt.type);
    tgtOut.push(tgt);
    conv.forEach((c, k) => { srcOut.push(c); if (k > 0) tgtOut.push(TRANSFORM_DEFAULTS[c.type]); });
  };
  while (!matrices && i < from.length && j < to.length) {
    const f = from[i], t = to[j];
    if (f.type === t.type) { fr.push(f); tr.push(t); i++; j++; } else if (canConvert(f, t.type)) { addConverted(f, t, fr, tr); i++; j++; } else if (canConvert(t, f.type)) { addConverted(t, f, tr, fr); i++; j++; } else {
      if (f.type === 'perspective' || t.type === 'perspective') { matrices = true; break; }
      const toLater = lastFrom.has(t.type) && lastFrom.get(t.type) > i, fromLater = lastTo.has(f.type) && lastTo.get(f.type) > j;
      if (toLater === fromLater) { matrices = true; break; }
      if (!fromLater) { fr.push(f); tr.push(TRANSFORM_DEFAULTS[f.type]); i++; } else { fr.push(TRANSFORM_DEFAULTS[t.type]); tr.push(t); j++; }
    }
  }
  if (matrices) return [[simplifyOps(from)], [simplifyOps(to)]];
  for (; i < from.length; i++) { fr.push(from[i]); tr.push(TRANSFORM_DEFAULTS[from[i].type]); }
  for (; j < to.length; j++) { fr.push(TRANSFORM_DEFAULTS[to[j].type]); tr.push(to[j]); }
  return [fr, tr];
}
const F_ORDER = ['blur', 'brightness', 'contrast', 'dropShadow', 'grayscale', 'hueRotate', 'invert', 'opacity', 'saturate', 'sepia'];
function filterFrom(raw) {
  if (!isObj(raw)) throw new Error('[Reanimated] FilterOperation must be an object.');
  const keys = Object.keys(raw);
  if (keys.length !== 1) throw new Error('[Reanimated] FilterOperation must have exactly one property.');
  const type = keys[0];
  if (!F_ORDER.includes(type)) throw new Error(`[Reanimated] Unknown filter operation: ${type}`);
  return tOp(type, type === 'dropShadow' ? DROP_SHADOW.make(raw[type]) : DOUBLE.make(num(raw[type], type)));
}
const FILTER_DEFAULTS = {
  blur: 0, brightness: 1, contrast: 1, grayscale: 0, hueRotate: 0, invert: 0, opacity: 1, saturate: 1, sepia: 0,
};
const filterDefault = (type) => tOp(type, type === 'dropShadow' ? DROP_SHADOW.def() : DOUBLE.make(FILTER_DEFAULTS[type]));
function filterPair(from, to) {
  const fr = [], tr = [];
  let i = 0;
  for (; i < Math.min(from.length, to.length); i++) { if (from[i].type !== to[i].type) return null; fr.push(from[i]); tr.push(to[i]); }
  for (; i < from.length; i++) { fr.push(from[i]); tr.push(filterDefault(from[i].type)); }
  for (; i < to.length; i++) { fr.push(filterDefault(to[i].type)); tr.push(to[i]); }
  return [fr, tr];
}
const TRANSFORM = {
  parse: transformFrom, pair: transformPair, emit: emitOp, lerp: lerpTransformOp,
  defaultDynamic: () => [{ matrix: ident(4).m }],
};
const FILTER = {
  parse: filterFrom, pair: filterPair, emit: (op) => ({ [op.type]: op.v.t.emit(op.v) }), lerp: (a, b, p) => tOp(a.type, a.v.t.lerp(a.v, b.v, p)),
  defaultDynamic: () => [],
};

// ---------------------------------------------------------------------------------------------------------------------
// Interpolator factories (InterpolatorRegistry.cpp, STYLE_INTERPOLATORS).

const val = (types, def, rel) => ({ kind: 'value', types, def, rel, discrete: !rel && types.every((t) => t.discrete) });
const BLACK = () => COLOR.rgba(0, 0, 0, 255), CLEAR = () => COLOR.rgba(0, 0, 0, 0); // channel-array defaults are Rgba
const kw = (d) => val([KEYWORD], KEYWORD.make(d));
const dbl = (d) => val([DOUBLE], DOUBLE.make(d));
const color = (d) => val([COLOR], d());
const lenKw = (d, to, prop) => val([LENGTH, KEYWORD], makeVariant([LENGTH, KEYWORD], d), { to, prop });
const len = (d, to, prop) => val([LENGTH], LENGTH.make(d), { to, prop });
const record = (f) => ({ kind: 'record', f });
const array = (f) => ({ kind: 'array', f });
const STYLE_INTERPOLATORS = {
  alignContent: kw('flex-start'), alignItems: kw('stretch'), alignSelf: kw('auto'),
  aspectRatio: val([DOUBLE, KEYWORD], KEYWORD.make('auto')),
  borderBottomWidth: dbl(0), borderEndWidth: dbl(0), borderLeftWidth: dbl(0), borderRightWidth: dbl(0), borderStartWidth: dbl(0),
  borderTopWidth: dbl(0), borderWidth: dbl(0),
  bottom: lenKw('auto', 'parent', 'height'), boxSizing: kw('border-box'), display: val([DISPLAY], DISPLAY.make('flex')),
  end: lenKw('auto', 'parent', 'width'), flex: dbl(0), flexBasis: lenKw('auto', 'parent', 'width'), flexDirection: kw('column'),
  rowGap: len(0, 'self', 'height'), columnGap: len(0, 'self', 'width'), flexGrow: dbl(0), flexShrink: dbl(0), flexWrap: kw('no-wrap'),
  height: lenKw('auto', 'parent', 'height'), justifyContent: kw('flex-start'), left: lenKw('auto', 'parent', 'width'),
  margin: lenKw(0, 'parent', 'width'), marginBottom: lenKw(0, 'parent', 'width'), marginEnd: lenKw(0, 'parent', 'width'),
  marginHorizontal: lenKw(0, 'parent', 'width'), marginLeft: lenKw(0, 'parent', 'width'), marginRight: lenKw(0, 'parent', 'width'),
  marginStart: lenKw(0, 'parent', 'width'), marginTop: lenKw(0, 'parent', 'width'), marginVertical: lenKw(0, 'parent', 'width'),
  maxHeight: lenKw('auto', 'parent', 'height'), maxWidth: lenKw('auto', 'parent', 'width'), minHeight: lenKw('auto', 'parent', 'height'),
  minWidth: lenKw('auto', 'parent', 'width'), overflow: kw('visible'),
  padding: lenKw(0, 'parent', 'width'), paddingBottom: lenKw(0, 'parent', 'width'), paddingEnd: lenKw(0, 'parent', 'width'),
  paddingHorizontal: lenKw(0, 'parent', 'width'), paddingLeft: lenKw(0, 'parent', 'width'), paddingRight: lenKw(0, 'parent', 'width'),
  paddingStart: lenKw(0, 'parent', 'width'), paddingTop: lenKw(0, 'parent', 'width'), paddingVertical: lenKw(0, 'parent', 'width'),
  position: kw('relative'), right: lenKw('auto', 'parent', 'width'), start: lenKw('auto', 'parent', 'width'), top: lenKw('auto', 'parent', 'height'),
  width: lenKw('auto', 'parent', 'width'), zIndex: val([INTEGER], INTEGER.make(0)), direction: kw('inherit'),
  shadowColor: color(BLACK), shadowOffset: record({ width: dbl(0), height: dbl(0) }), shadowRadius: dbl(0), shadowOpacity: dbl(1),
  transformOrigin: array([len('50%', 'self', 'width'), len('50%', 'self', 'height'), dbl(0)]),
  transform: { kind: 'ops', spec: TRANSFORM },
  filter: { kind: 'ops', spec: FILTER },
  backfaceVisibility: kw('visible'), backgroundColor: color(CLEAR),
  borderBlockColor: color(BLACK), borderBlockEndColor: color(BLACK), borderBlockStartColor: color(BLACK), borderBottomColor: color(BLACK),
  borderBottomEndRadius: len(0, 'self', 'width'), borderBottomLeftRadius: len(0, 'self', 'width'), borderBottomRightRadius: len(0, 'self', 'width'),
  borderBottomStartRadius: len(0, 'self', 'width'), borderColor: color(BLACK), borderCurve: kw('circular'), borderEndColor: color(BLACK),
  borderEndEndRadius: len(0, 'self', 'width'), borderEndStartRadius: len(0, 'self', 'width'), borderLeftColor: color(BLACK),
  borderRadius: len(0, 'self', 'width'), borderRightColor: color(BLACK), borderStartColor: color(BLACK),
  borderStartEndRadius: len(0, 'self', 'width'), borderStartStartRadius: len(0, 'self', 'width'), borderStyle: kw('solid'),
  borderTopColor: color(BLACK), borderTopEndRadius: len(0, 'self', 'width'), borderTopLeftRadius: len(0, 'self', 'width'),
  borderTopRightRadius: len(0, 'self', 'width'), borderTopStartRadius: len(0, 'self', 'width'),
  outlineColor: color(BLACK), outlineOffset: dbl(0), outlineStyle: kw('solid'), outlineWidth: dbl(0), opacity: dbl(1), elevation: dbl(0),
  pointerEvents: kw('auto'), isolation: kw('auto'), cursor: kw('auto'), boxShadow: array([val([BOX_SHADOW], BOX_SHADOW.def())]),
  mixBlendMode: kw('normal'),
  color: color(BLACK), fontFamily: kw('inherit'), fontSize: val([TEXT_DOUBLE], TEXT_DOUBLE.make(14)), fontStyle: kw('normal'),
  fontWeight: kw('normal'), letterSpacing: val([TEXT_DOUBLE], TEXT_DOUBLE.make(0)), lineHeight: val([TEXT_DOUBLE], TEXT_DOUBLE.make(14)),
  textAlign: kw('auto'), textDecorationLine: kw('none'), textShadowColor: color(BLACK),
  textShadowOffset: record({ width: dbl(0), height: dbl(0) }), textShadowRadius: dbl(0), textTransform: kw('none'), userSelect: kw('auto'),
  fontVariant: val([KEYWORD_ARRAY], KEYWORD_ARRAY.make([])), textDecorationColor: color(BLACK), textDecorationStyle: kw('solid'),
  writingDirection: kw('auto'), textAlignVertical: kw('auto'), verticalAlign: kw('auto'), includeFontPadding: val([BOOLEAN], BOOLEAN.make(false)),
  resizeMode: kw('cover'), overlayColor: color(BLACK), tintColor: color(BLACK),
};
// getComponentInterpolators: SVG components (RNSVG*) would get their own tables; OneSim has no react-native-svg, so every
// component uses the style table (the C++ fallback for unknown names).
const componentInterpolators = (/* componentName */) => STYLE_INTERPOLATORS;
const isDiscreteProperty = (name, component) => { const f = componentInterpolators(component)[name]; return !!(f && f.kind === 'value' && f.discrete); };
const has = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
function createInterpolator(key, path, factories, repo) {
  const f = typeof key === 'number' ? factories[key % factories.length] : has(factories, key) ? factories[key] : null;
  if (!f) throw new Error(`[Reanimated] No interpolator factory found for property: ${key}`);
  const p = path.concat([key]);
  switch (f.kind) {
    case 'value': return new ValueInterpolator(p, f, repo);
    case 'record': return new RecordInterpolator(p, f.f, repo);
    case 'array': return new ArrayInterpolator(p, f.f, repo);
    default: return new OpsInterpolator(p, f.spec, repo);
  }
}
const pathString = (path) => path.reduce((s, seg) => (typeof seg === 'number' ? `${s}[${seg}]` : s ? `${s}.${seg}` : seg), '');
function parseKeyframes(path, kfs) { // PropertyInterpolator::parseJSIKeyframes
  if (!Array.isArray(kfs) || kfs.length === 0) {
    throw new Error(`[Reanimated] Received invalid keyframes object for property: ${pathString(path)}.\n\nExpected an array of objects with 'offset' and 'value' properties, got: ${show(kfs)}`);
  }
  const off = (k) => num(k && k.offset, 'keyframe offset');
  const out = [];
  if (off(kfs[0]) !== 0) out.push({ offset: 0, value: undefined });
  for (const k of kfs) out.push({ offset: off(k), value: k.value });
  if (off(kfs[kfs.length - 1]) !== 1) out.push({ offset: 1, value: undefined });
  return out;
}

class ValueInterpolator {
  constructor(path, f, repo) { this.path = path; this.f = f; this.repo = repo; this.kfs = []; this.rev = null; }
  make(raw) { return makeVariant(this.f.types, raw); }
  styleValue(tag) { return this.repo.getStyleProp(tag, this.path); }
  fallback(tag) { const s = this.styleValue(tag); return s == null ? this.f.def : this.make(s); }
  setKeyframes(kfs) { this.kfs = parseKeyframes(this.path, kfs).map(({ offset, value }) => ({ offset, value: value === undefined ? null : this.make(value) })); }
  // Transition endpoints: a missing value (undefined, or null in the dynamic form) is the property default.
  update(from, to) {
    const f = from == null ? this.f.def : this.make(from), t = to == null ? this.f.def : this.make(to);
    const reversed = !!this.rev && eqValue(t, this.rev);
    this.rev = reversed && this.kfs.length ? this.kfs[1].value : f;
    this.kfs = [{ offset: 0, value: f }, { offset: 1, value: t }];
    return reversed;
  }
  interpolate(tag, pp, threshold) {
    const g = pp.globalProgress();
    let ti = this.kfs.findIndex((k) => g < k.offset);
    if (ti === -1) ti = this.kfs.length - 1;
    if (ti === 0) ti = 1; // progress is never below the first offset (0)
    const fk = this.kfs[ti - 1], tk = this.kfs[ti];
    const fv = fk.value ?? this.fallback(tag), tv = tk.value ?? this.fallback(tag);
    const kp = pp.keyframeProgress(fk.offset, tk.offset);
    if (kp === 1) return tv.t.emit(tv);
    if (kp === 0) return fv.t.emit(fv);
    const r = lerpVariant(fv, tv, kp, { tag, threshold, repo: this.repo, relTo: this.f.rel && this.f.rel.to, relProp: this.f.rel && this.f.rel.prop });
    return r.t.emit(r);
  }
  resetStyle(tag) { const s = this.styleValue(tag); return s == null ? this.f.def.t.emit(this.f.def) : s; }
  first() { const v = this.kfs[0].value; return v ? v.t.emit(v) : null; }
  last() { const v = this.kfs[this.kfs.length - 1].value; return v ? v.t.emit(v) : null; }
}
class RecordInterpolator {
  constructor(path, factories, repo) { this.path = path; this.factories = factories; this.repo = repo; this.children = new Map(); }
  child(k) { if (!this.children.has(k)) this.children.set(k, createInterpolator(k, this.path, this.factories, this.repo)); return this.children.get(k); }
  setKeyframes(obj) {
    if (!isObj(obj)) throw new TypeError(`[Reanimated] Expected keyframes record for ${pathString(this.path)}, got ${show(obj)}`);
    for (const k of Object.keys(obj)) this.child(k).setKeyframes(obj[k]);
  }
  update(from, to) {
    const f = isObj(from) ? from : {}, t = isObj(to) ? to : {};
    let reversed = true;
    for (const k of new Set([...Object.keys(f), ...Object.keys(t)])) reversed = this.child(k).update(f[k], t[k]) && reversed;
    return reversed;
  }
  map(cb) { const r = {}; for (const [k, c] of this.children) { const v = cb(c); if (v != null) r[k] = v; } return r; }
  styleValue(tag) { return this.map((c) => c.styleValue(tag)); }
  interpolate(tag, pp, th) { return this.map((c) => c.interpolate(tag, pp, th)); }
  resetStyle(tag) { return this.map((c) => c.resetStyle(tag)); }
  first() { return this.map((c) => c.first()); }
  last() { return this.map((c) => c.last()); }
}
class ArrayInterpolator {
  constructor(path, factories, repo) { this.path = path; this.factories = factories; this.repo = repo; this.children = []; }
  resize(n) {
    if (this.children.length > n) this.children.length = n;
    while (this.children.length < n) this.children.push(createInterpolator(this.children.length, this.path, this.factories, this.repo));
  }
  setKeyframes(arr) {
    if (!Array.isArray(arr)) throw new TypeError(`[Reanimated] Expected an array of keyframes for ${pathString(this.path)}, got ${show(arr)}`);
    this.resize(arr.length);
    arr.forEach((k, i) => this.children[i].setKeyframes(k));
  }
  update(from, to) {
    const f = Array.isArray(from) ? from : [], t = Array.isArray(to) ? to : [];
    this.resize(Math.max(f.length, t.length));
    let reversed = true;
    this.children.forEach((c, i) => { reversed = c.update(f[i], t[i]) && reversed; });
    return reversed;
  }
  map(cb) { return this.children.map((c) => { const v = cb(c); return v === undefined ? null : v; }); }
  styleValue(tag) { return this.map((c) => c.styleValue(tag)); }
  interpolate(tag, pp, th) { return this.map((c) => c.interpolate(tag, pp, th)); }
  resetStyle(tag) { return this.map((c) => c.resetStyle(tag)); }
  first() { return this.map((c) => c.first()); }
  last() { return this.map((c) => c.last()); }
}
const opsEqual = (a, b) => (a === null || b === null ? a === b : a.length === b.length && a.every((o, i) => opEq(o, b[i])));
class OpsInterpolator { // OperationsStyleInterpolator (transform, filter)
  constructor(path, spec, repo) { this.path = path; this.spec = spec; this.repo = repo; this.kfs = []; this.rev = null; }
  // jsi form (config values): undefined is "no value", [] is an empty list. dynamic form (style values, last
  // updates, pseudo diffs): null, undefined and [] are all "no value".
  parse(v, dynamic) {
    if (v === undefined || (dynamic && (v === null || (Array.isArray(v) && v.length === 0)))) return null;
    if (!Array.isArray(v)) throw new TypeError(`[Reanimated] Expected an array of operations for ${pathString(this.path)}, got ${show(v)}`);
    return v.map((o) => this.spec.parse(o));
  }
  keyframe(fromOffset, toOffset, from, to) {
    if (from && to) {
      const pair = this.spec.pair(from, to);
      if (pair) return { fromOffset, toOffset, from: pair[0], to: pair[1], discrete: false };
      return { fromOffset, toOffset, from, to, discrete: true };
    }
    return { fromOffset, toOffset, from, to, discrete: false };
  }
  styleValue(tag) { return this.repo.getStyleProp(tag, this.path); }
  setKeyframes(kfs) {
    const ops = parseKeyframes(this.path, kfs).map(({ offset, value }) => [offset, this.parse(value, false)]);
    this.kfs = [];
    for (let i = 0; i + 1 < ops.length; i++) this.kfs.push(this.keyframe(ops[i][0], ops[i + 1][0], ops[i][1], ops[i + 1][1]));
  }
  update(from, to, dynamic) {
    const f = this.parse(from, dynamic), t = this.parse(to, dynamic);
    const reversed = opsEqual(t, this.rev);
    this.rev = this.kfs.length ? this.kfs[0].to : f;
    this.kfs = [this.keyframe(0, 1, f, t)];
    return reversed;
  }
  interpolate(tag, pp, threshold) {
    const g = pp.globalProgress();
    let i = this.kfs.findIndex((k) => !(k.toOffset < g));
    if (i === -1) i = this.kfs.length - 1;
    let k = this.kfs[i];
    if (!k.from || !k.to) {
      const fb = this.parse(this.styleValue(tag), true) || [];
      k = this.keyframe(k.fromOffset, k.toOffset, k.from || fb, k.to || fb);
    }
    const p = pp.keyframeProgress(k.fromOffset, k.toOffset);
    if (k.discrete) return (p < threshold ? k.from : k.to).map(this.spec.emit);
    const ctx = { tag, threshold, repo: this.repo };
    return k.from.map((op, n) => this.spec.emit(this.spec.lerp(op, k.to[n], p, ctx)));
  }
  resetStyle(tag) { const s = this.styleValue(tag); return Array.isArray(s) ? s : this.spec.defaultDynamic(); }
  first() { const o = this.kfs[0].from; return o ? o.map(this.spec.emit) : this.spec.defaultDynamic(); }
  last() { const o = this.kfs[this.kfs.length - 1].to; return o ? o.map(this.spec.emit) : this.spec.defaultDynamic(); }
}

// ---------------------------------------------------------------------------------------------------------------------
// Progress (progress/*.cpp)

const PH = { Idle: 0, Before: 1, Active: 2, After: 3 };
// Milestones: Created, Started, Ended, Repeated, Aborted; times: IntervalStart, IntervalEnd, IterationStart, IterationEnd, ActiveTime.
class RunLifecycle {
  constructor() { this.phase = PH.Idle; this.iteration = 1; this.endReported = false; this.aborted = false; this.reporter = null; }
  reachPhase(phase, iteration = 1) {
    if (this.aborted) return;
    if (phase === this.phase) {
      if (this.phase !== PH.Active || iteration === this.iteration) return;
      const time = iteration < this.iteration ? 'IterationEnd' : 'IterationStart';
      this.iteration = iteration;
      this.report('Repeated', time);
      return;
    }
    const from = this.phase;
    this.phase = phase;
    this.iteration = iteration;
    if (from === PH.After) {
      this.report('Started', 'IntervalEnd');
      if (phase === PH.Before) this.report('Ended', 'IntervalStart');
      return;
    }
    if (from === PH.Active) { this.report('Ended', phase === PH.After ? 'IntervalEnd' : 'IntervalStart'); return; }
    if (from === PH.Idle) this.report('Created', 'IntervalStart');
    if (phase === PH.Before) return;
    this.report('Started', 'IntervalStart');
    if (phase === PH.After) this.report('Ended', 'IntervalEnd');
  }
  abort() {
    if (this.aborted || this.endReported) return;
    if (this.phase === PH.Idle) { this.reachPhase(PH.Before); if (this.aborted) return; }
    this.aborted = true;
    this.report('Aborted', 'ActiveTime');
  }
  hasStarted() { return this.phase === PH.Active || this.phase === PH.After; }
  hasEnded() { return this.phase === PH.After; }
  report(milestone, time) {
    if (this.aborted && milestone !== 'Aborted') return;
    if (milestone === 'Ended') this.endReported = true;
    else if (milestone === 'Started') this.endReported = false;
    if (this.reporter) this.reporter(milestone, time);
  }
}
class TimeProgress {
  constructor(ts, duration, delay) { this.duration = duration; this.delay = delay; this.creation = ts; this.raw = null; }
  resetProgress() { this.raw = null; }
  update(ts) {
    if (ts - this.creation < this.delay) { this.raw = null; return; }
    const r = this.calcRaw(ts);
    this.raw = r === null || r < 0 ? null : r >= 1 ? 1 : r;
  }
}
const DIRECTIONS = new Set(['normal', 'reverse', 'alternate', 'alternate-reverse']);
class AnimationProgress extends TimeProgress {
  constructor(ts, s, keyframeEasings) {
    super(ts, s.duration, s.delay);
    this.iterationCount = s.iterationCount; this.direction = s.direction; this.easing = easing(s.timingFunction);
    this.keyframeEasings = keyframeEasings; this.lifecycle = new RunLifecycle();
    this.cur = 1; this.prevIterDur = 0; this.pauseTs = 0; this.totalPaused = 0; this.cancelTs = 0;
  }
  globalProgress() {
    const p = this.raw ?? 0;
    switch (this.direction) {
      case 'reverse': return 1 - p;
      case 'alternate': return this.cur % 2 === 0 ? 1 - p : p;
      case 'alternate-reverse': return this.cur % 2 === 0 ? p : 1 - p;
      default: return p;
    }
  }
  keyframeProgress(from, to) {
    if (from === to) return 1;
    const kp = (this.globalProgress() - from) / (to - from);
    const e = this.keyframeEasings.get(from);
    return e ? e(kp) : this.easing(kp);
  }
  state() {
    if (this.lifecycle.hasEnded()) return 'Finished';
    if (this.pauseTs > 0) return 'Paused';
    return this.lifecycle.hasStarted() ? 'Running' : 'Pending';
  }
  totalPausedAt(ts) { return this.pauseTs > 0 ? this.totalPaused + (ts - this.pauseTs) : this.totalPaused; }
  startTs(ts) { return this.creation + this.delay + this.totalPausedAt(ts); }
  elapsedTimeAt(time) {
    const ic = this.iterationCount, d = this.duration;
    switch (time) {
      case 'IntervalStart': { const e = Math.max(0, -this.delay); return ic < 0 ? e : Math.min(e, d * ic); }
      case 'IntervalEnd': return ic < 0 ? Infinity : d * ic;
      case 'IterationStart': return (this.cur - 1) * d;
      case 'IterationEnd': return this.cur * d;
      default: return Math.max(0, this.cancelTs - this.startTs(this.cancelTs));
    }
  }
  pause(ts) { this.pauseTs = ts; }
  play(ts) { if (this.pauseTs > 0) this.totalPaused += ts - this.pauseTs; this.pauseTs = 0; }
  abort(ts) { this.cancelTs = ts; this.lifecycle.abort(); }
  update(ts) { super.update(ts); this.lifecycle.reachPhase(this.phase(ts), this.cur); }
  resetProgress() { super.resetProgress(); this.cur = 1; this.prevIterDur = 0; }
  calcRaw(ts) {
    const elapsed = ts - (this.startTs(ts) + this.prevIterDur);
    if (elapsed < 0) return null;
    const iterProgress = this.iterationProgress(elapsed);
    if (this.shouldFinish(ts)) { const ip = Math.floor(this.iterationCount); return ip === this.iterationCount ? 1 : this.iterationCount - ip; }
    return iterProgress;
  }
  shouldFinish(ts) {
    if (this.iterationCount === -1) return false;
    const e = ts - this.startTs(ts);
    if (e < 0) return false;
    if (this.iterationCount === 0) return true;
    return e >= this.duration * this.iterationCount;
  }
  phase(ts) {
    if (this.shouldFinish(ts)) return PH.After;
    if (ts < this.startTs(ts) || this.raw === null) return PH.Before;
    return PH.Active;
  }
  iterationProgress(elapsed) {
    if (this.duration === 0) return 1;
    const p = elapsed / this.duration, delta = Math.floor(p);
    if (delta > 0) {
      this.cur += delta;
      const last = Math.max(1, Math.ceil(this.iterationCount));
      if (this.iterationCount >= 0 && this.cur > last) this.cur = last;
      this.prevIterDur = (this.cur - 1) * this.duration;
    }
    return p - delta;
  }
}
const DEFAULT_TRANSITION_SETTINGS = { duration: 0, timingFunction: 'linear', easing: PRESETS.linear, delay: 0, allowDiscrete: false };
class PropertyProgress extends TimeProgress { // TransitionPropertyProgressProvider
  constructor(ts, duration, delay, s, factor = 1) {
    super(ts, duration, delay);
    this.timingFunction = s.timingFunction; this.easing = s.easing; this.factor = factor;
    this.lifecycle = new RunLifecycle(); this.cancelTs = 0;
  }
  globalProgress() { return this.raw ?? 0; }
  keyframeProgress(from, to) { return from === to ? 1 : this.easing(this.globalProgress()); }
  remainingDelay(ts) { return this.delay - (ts - this.creation); }
  timing() { return { factor: this.factor, start: this.creation + this.delay, duration: this.duration, easing: this.easing }; }
  setReporter(r) { this.lifecycle.reporter = r; this.lifecycle.reachPhase(this.phase()); }
  abort(ts) { this.update(ts); this.cancelTs = ts; this.lifecycle.abort(); }
  update(ts) { super.update(ts); this.lifecycle.reachPhase(this.phase()); }
  phase() { const s = this.state(); return s === 'Pending' ? PH.Before : s === 'Running' ? PH.Active : PH.After; }
  state() { return this.raw === null ? 'Pending' : this.raw >= 1 ? 'Idle' : 'Running'; }
  calcRaw(ts) { return this.duration === 0 ? 1 : (ts - (this.creation + this.delay)) / this.duration; }
  elapsedTimeAt(time) {
    switch (time) {
      case 'IntervalStart': return Math.min(Math.max(0, -this.delay), this.duration);
      case 'IntervalEnd': return this.duration;
      case 'ActiveTime': return Math.max(0, this.cancelTs - (this.creation + this.delay));
      default: return 0;
    }
  }
}
function easedProgressAt(timing, ts) {
  const e = ts - timing.start;
  if (e < 0) return 0;
  return timing.easing(timing.duration > 0 ? Math.min(e / timing.duration, 1) : 1);
}
class TransitionProgress { // TransitionProgressProvider
  constructor() { this.providers = new Map(); this.settings = new Map(); this.removed = new Set(); this.reporter = null; }
  // Deviation: C++ returns the state of the first non-idle provider in unordered_map order, so with both running and
  // delayed properties the loop either keeps ticking or parks until the next delay ends depending on hashing. Running
  // wins here (deterministically keeps the running properties animating; the delayed ones are updated each frame too).
  state() {
    let pending = false;
    for (const p of this.providers.values()) { const s = p.state(); if (s === 'Running') return 'Running'; if (s === 'Pending') pending = true; }
    return pending ? 'Pending' : 'Idle';
  }
  minDelay(ts) { let m = Infinity; for (const p of this.providers.values()) m = Math.min(m, p.remainingDelay(ts)); return this.providers.size ? m : 0; }
  setReporter(r) { this.reporter = r; for (const [name, p] of this.providers) this.observe(name, p); }
  observe(name, p) { const r = this.reporter; p.setReporter(r ? (m, time) => r(m, name, p.elapsedTimeAt(time)) : null); }
  propertySettings(name) { return this.settings.get(name) || DEFAULT_TRANSITION_SETTINGS; }
  setPropertySettings(map) { for (const [k, s] of map) this.settings.set(k, s); }
  run(name, reversed, ts) {
    const s = this.propertySettings(name), old = this.providers.get(name);
    let p = null;
    if (old) {
      old.update(ts);
      if (reversed && old.state() !== 'Idle') { // https://drafts.csswg.org/css-transitions/#reversing
        const prev = old.timing();
        const factor = Math.min(1, Math.max(0, Math.abs(easedProgressAt(prev, ts) * prev.factor + (1 - prev.factor))));
        p = new PropertyProgress(ts, s.duration * factor, s.delay < 0 ? s.delay * factor : s.delay, s, factor);
      }
      old.abort(ts);
    }
    if (!p) p = new PropertyProgress(ts, s.duration, s.delay, s);
    this.providers.set(name, p);
    this.observe(name, p);
  }
  removeProperty(name, ts) { const p = this.providers.get(name); if (!p) return; p.abort(ts); this.providers.delete(name); }
  abort(ts) { for (const p of this.providers.values()) p.abort(ts); }
  discardFinished() { for (const [k, p] of this.providers) if (p.state() === 'Idle') this.providers.delete(k); }
  update(ts) {
    this.removed.clear();
    for (const [k, p] of this.providers) { p.update(ts); if (p.state() === 'Idle') this.removed.add(k); }
  }
}

// ---------------------------------------------------------------------------------------------------------------------
// Settings parsing (configs/*.cpp)

function parseSettings(s) {
  if (!isObj(s)) throw new TypeError(`[Reanimated] Invalid CSS animation settings: ${show(s)}`);
  const r = { duration: num(s.duration, 'duration'), timingFunction: s.timingFunction, delay: num(s.delay, 'delay'),
    iterationCount: num(s.iterationCount, 'iterationCount'), direction: s.direction, fillMode: s.fillMode, playState: s.playState };
  easing(r.timingFunction);
  checkDirection(r.direction); checkFill(r.fillMode); checkPlay(r.playState);
  return r;
}
function checkDirection(d) { if (!DIRECTIONS.has(d)) throw new Error(`[Reanimated] Invalid animationDirection: ${d}`); }
function checkFill(f) { if (!['none', 'forwards', 'backwards', 'both'].includes(f)) throw new Error(`[Reanimated] Invalid animationFillMode: ${f}`); }
function checkPlay(p) { if (p !== 'running' && p !== 'paused') throw new Error(`[Reanimated] Invalid animationPlayState: ${p}`); }
function parsePartialSettings(s) {
  if (!isObj(s)) throw new TypeError(`[Reanimated] Invalid CSS animation settings update: ${show(s)}`);
  const r = {};
  if (has(s, 'duration')) r.duration = num(s.duration, 'duration');
  if (has(s, 'timingFunction')) { easing(s.timingFunction); r.timingFunction = s.timingFunction; }
  if (has(s, 'delay')) r.delay = num(s.delay, 'delay');
  if (has(s, 'iterationCount')) r.iterationCount = num(s.iterationCount, 'iterationCount');
  if (has(s, 'direction')) { checkDirection(s.direction); r.direction = s.direction; }
  if (has(s, 'fillMode')) { checkFill(s.fillMode); r.fillMode = s.fillMode; }
  if (has(s, 'playState')) { checkPlay(s.playState); r.playState = s.playState; }
  return r;
}
function parseTransitionConfig(config, component) { // parseCSSTransitionConfig
  if (!isObj(config)) throw new TypeError(`[Reanimated] Invalid CSS transition config: ${show(config)}`);
  const r = { settings: new Map(), changed: new Map(), removed: [] };
  for (const name of Object.keys(config)) {
    const p = config[name];
    if (p == null) { r.removed.push(name); continue; }
    if (!isObj(p)) throw new TypeError(`[Reanimated] Invalid transition settings for ${name}: ${show(p)}`);
    if (typeof p.allowDiscrete !== 'boolean') throw new TypeError(`[Reanimated] allowDiscrete: expected a boolean, got ${show(p.allowDiscrete)}`);
    if (!p.allowDiscrete && isDiscreteProperty(name, component)) { r.removed.push(name); continue; }
    if (!Array.isArray(p.value)) throw new TypeError(`[Reanimated] Transition value of ${name}: expected [old, new], got ${show(p.value)}`);
    r.settings.set(name, { duration: num(p.duration, 'duration'), timingFunction: p.timingFunction, easing: easing(p.timingFunction),
      delay: num(p.delay, 'delay'), allowDiscrete: p.allowDiscrete });
    r.changed.set(name, [p.value[0], p.value[1]]);
  }
  return r;
}

// ---------------------------------------------------------------------------------------------------------------------

const SELECTORS = { ':focus-within': 0, ':focus': 1, ':hover': 2, ':active': 3, ':active-deepest': 4 };
const EVENT_BITS = ['animationStart', 'animationEnd', 'animationIteration', 'animationCancel', 'transitionRun', 'transitionStart', 'transitionEnd', 'transitionCancel'];
const FRAME_MS = 1000 / 60;
const TAP_SLOP = 10; // pt the finger may move before a press (and a sticky hover) is dismissed

module.exports = function createCSS({ rt, node, unsupported, animatedProps = () => undefined, now, setTimer, clearTimer }) {
  now ??= () => node.performance.now();
  setTimer ??= (fn, ms) => node.setTimeout(rt.guard(fn), ms);
  clearTimer ??= (t) => node.clearTimeout(t);
  const later = (fn) => (node && node.setImmediate ? node.setImmediate(rt.guard(fn)) : setTimer(fn, 0));
  const tagOf = (w) => (typeof w === 'number' ? w : w && w.reactTag);
  const componentOf = (tag) => { const n = rt.nodes.get(tag); return n ? n.viewName : 'View'; };

  // ---- registries ----
  const staticProps = new Map(); // StaticPropsRegistry (setViewStyle)
  const transitionsReg = new Map(); // tag -> props (CSSTransitionsRegistry's updates registry)
  const animationsReg = new Map(); // tag -> props (CSSAnimationsRegistry's updates registry)
  const removable = new Set(), seenLive = new Set();

  // ---- ViewStylesRepository ----
  function propertyValue(value, path) {
    let cur = value;
    for (const seg of path) {
      if (typeof seg === 'number') { if (!Array.isArray(cur) || seg >= cur.length) return null; cur = cur[seg]; continue; }
      if (!isObj(cur) || Array.isArray(cur)) return null;
      if (seg === 'transform') return Array.isArray(cur.transform) ? cur.transform : null;
      if (!has(cur, seg)) return null;
      cur = cur[seg];
    }
    return cur === undefined ? null : cur;
  }
  const repo = {
    getStyleProp(tag, path) {
      const a = propertyValue(animatedProps(tag), path);
      return a != null ? a : propertyValue(staticProps.get(tag), path);
    },
    getNodeProp(tag, prop) {
      const n = rt.nodes.get(tag);
      if (prop === 'width' || prop === 'height' || prop === 'top' || prop === 'left') {
        const f = rt.frames[tag];
        if (!f) return 0; // LayoutMetrics{} until the host laid the view out
        if (prop === 'width') return f[2];
        if (prop === 'height') return f[3];
        const pf = rt.frames[rt.parents.get(tag)] || [0, 0]; // frames are page coordinates; layout origins are parent-relative
        return prop === 'top' ? f[1] - pf[1] : f[0] - pf[0];
      }
      if (!n) return undefined;
      if (prop === 'opacity') return n.props.opacity ?? 1;
      if (prop === 'zIndex') return n.props.zIndex ?? 0;
      if (prop === 'backgroundColor') return (n.props.backgroundColor ?? 0) | 0;
      throw new Error(`[Reanimated] Unsupported property: ${prop}`);
    },
    getParentNodeProp(tag, prop) {
      const p = rt.parents.get(tag);
      return p == null ? undefined : repo.getNodeProp(p, prop);
    },
  };

  // ---- events (CSSEventsEmitter) ----
  let eventHandler = null, pendingEvents = [];
  function emitEvent(tag, typeBit, name, elapsedMs) {
    if (!eventHandler) return;
    pendingEvents.push({ tag, type: EVENT_BITS[typeBit], name, elapsedTime: elapsedMs / 1000 });
    later(() => {
      const events = pendingEvents; pendingEvents = [];
      if (events.length && eventHandler) eventHandler(events);
    });
  }
  const listens = (mask, bit) => (mask & (1 << bit)) !== 0;

  // ---- OperationsLoop ----
  const queue = [], active = new Set(), delayed = new Map(); // op -> activateAt
  let cachedTs = 0, timer = null, timerAt = Infinity;
  function requestFrame(at) {
    if (timer !== null && timerAt <= at) return;
    if (timer !== null) clearTimer(timer);
    timerAt = at;
    timer = setTimer(frame, Math.max(0, at - now()));
  }
  const maybeScheduleFrame = () => requestFrame(now() + FRAME_MS);
  const loop = {
    resolveTimestamp() {
      if (cachedTs > 0) return cachedTs;
      cachedTs = now();
      maybeScheduleFrame();
      return cachedTs;
    },
    schedule(op, at) { queue.push([op, at]); maybeScheduleFrame(); },
    remove(op) { queue.push([op, null]); maybeScheduleFrame(); },
  };
  function frame() {
    timer = null; timerAt = Infinity;
    const ts = now(), ops = queue.splice(0);
    cachedTs = ts;
    for (const [op, at] of ops) {
      active.delete(op); delayed.delete(op);
      if (at === null) continue;
      if (at <= ts) active.add(op); else delayed.set(op, at);
    }
    for (const [op, at] of delayed) if (at <= ts) { delayed.delete(op); active.add(op); }
    for (const op of [...active]) if (!op.update(ts)) active.delete(op);
    // performOperations: CSS transitions, then CSS animations (animated style flushes on its own in worklets.js).
    transitions.flushUpdates();
    animations.flushUpdates();
    cachedTs = 0;
    if (active.size) maybeScheduleFrame();
    else if (delayed.size) requestFrame(Math.max(now() + FRAME_MS, Math.min(...delayed.values()))); // sleep through delays
    if (queue.length) maybeScheduleFrame();
    rt.scheduleEmit();
  }

  // ---- transitions (CSSLoopTransition, CSSTransition, CSSTransitionsRegistry) ----
  class LoopTransition {
    constructor(tag, component, onUpdate) {
      this.tag = tag; this.component = component; this.onUpdate = onUpdate;
      this.interps = new Map(); this.allowDiscrete = new Set(); this.progress = new TransitionProgress();
    }
    update(ts) {
      this.progress.update(ts);
      this.onUpdate(this.tag);
      if (this.progress.state() === 'Pending') loop.schedule(this, ts + this.progress.minDelay(ts));
      return this.progress.state() === 'Running';
    }
    run(diffs, last, ts, dynamic) {
      for (const [name, [from, to]] of diffs) {
        const allow = this.progress.propertySettings(name).allowDiscrete;
        if (!allow && isDiscreteProperty(name, this.component)) { this.removeProperty(name, ts); continue; }
        if (!this.interps.has(name)) this.interps.set(name, createInterpolator(name, [], componentInterpolators(this.component), repo));
        const interp = this.interps.get(name);
        const reversed = interp.update(last && has(last, name) ? last[name] : from, to, dynamic || (last && has(last, name)));
        if (allow) this.allowDiscrete.add(name); else this.allowDiscrete.delete(name);
        this.progress.run(name, reversed, ts);
      }
      this.progress.update(ts);
      return this.currentStyle();
    }
    currentStyle() {
      const r = {};
      for (const [name, pp] of this.progress.providers) r[name] = this.interps.get(name).interpolate(this.tag, pp, this.allowDiscrete.has(name) ? 0.5 : 0);
      for (const name of this.progress.removed) { this.interps.delete(name); this.allowDiscrete.delete(name); }
      this.progress.discardFinished();
      return r;
    }
    updateSettings(settings, removed, ts) { this.removeProperties(removed, ts); this.progress.setPropertySettings(settings); }
    removeProperties(names, ts) { for (const n of names) { this.interps.delete(n); this.allowDiscrete.delete(n); this.progress.removeProperty(n, ts); } }
    removeProperty(n, ts) { this.interps.delete(n); this.progress.removeProperty(n, ts); }
  }
  class Transition {
    constructor(tag) { this.tag = tag; this.loopProps = new Set(); this.locked = new Set(); this.pending = {}; this.mask = 0; this.lt = null; }
    ensureLoop() {
      if (!this.lt) { this.lt = new LoopTransition(this.tag, componentOf(this.tag), (t) => transitions.updated.add(t)); this.observe(); }
      return this.lt;
    }
    run(config, last) {
      const ts = loop.resolveTimestamp();
      for (const p of this.locked) { config.settings.delete(p); config.changed.delete(p); config.removed = config.removed.filter((x) => x !== p); }
      // CSSPlatformTransitionProxy::processConfig with no platform backend: everything routes to the loop.
      const settings = new Map(), changed = new Map(), removed = [];
      for (const [name, s] of config.settings) {
        this.loopProps.add(name);
        if (config.changed.has(name)) changed.set(name, config.changed.get(name));
        settings.set(name, s);
      }
      for (const name of config.removed) if (this.loopProps.delete(name)) removed.push(name);
      if (settings.size || changed.size || removed.length) {
        for (const n of removed) delete this.pending[n];
        this.ensureLoop().updateSettings(settings, removed, ts);
      }
      if (!changed.size) return {};
      const initial = this.ensureLoop().run(changed, last, ts, false);
      this.scheduleLoop(ts);
      Object.assign(this.pending, initial);
      return initial;
    }
    runDiffs(diffs, last) {
      const ts = loop.resolveTimestamp();
      if (!diffs.size && !this.lt) return {};
      const initial = this.ensureLoop().run(diffs, last, ts, true);
      this.scheduleLoop(ts);
      Object.assign(this.pending, initial);
      return initial;
    }
    scheduleLoop(ts) { loop.schedule(this.lt, ts + this.lt.progress.minDelay(ts)); }
    takeUpdates() { const u = this.pending; this.pending = {}; if (this.lt) Object.assign(u, this.lt.currentStyle()); return u; }
    setEventMask(mask) { if (mask === this.mask) return; this.mask = mask; if (this.lt) this.observe(); }
    observe() {
      if (this.mask === 0) { this.lt.progress.setReporter(null); return; }
      this.lt.progress.setReporter((m, name, elapsed) => {
        const bit = { Created: 4, Started: 5, Ended: 6, Aborted: 7 }[m];
        if (bit !== undefined && listens(this.mask, bit)) emitEvent(this.tag, bit, name, elapsed);
      });
    }
    cancel() {
      this.pending = {};
      if (this.lt) { this.lt.progress.abort(loop.resolveTimestamp()); loop.remove(this.lt); }
    }
    removeProperties(names, ts) {
      for (const n of names) { delete this.pending[n]; this.loopProps.delete(n); }
      if (this.lt) this.lt.removeProperties(names, ts);
    }
  }
  const transitions = {
    map: new Map(), updated: new Set(),
    get(tag) { if (!this.map.has(tag)) this.map.set(tag, new Transition(tag)); return this.map.get(tag); },
    record(t, initial) { // recordInitialUpdate -> updateInUpdatesRegistry
      const last = transitionsReg.get(t.tag) || {};
      if (!Object.keys(initial).length && !Object.keys(last).length) return;
      const filtered = {};
      for (const p of t.loopProps) if (has(last, p)) filtered[p] = last[p];
      Object.assign(filtered, initial);
      if (Object.keys(filtered).length) transitionsReg.set(t.tag, filtered); else transitionsReg.delete(t.tag);
      if (Object.keys(initial).length) this.updated.add(t.tag);
    },
    updateConfigOrRun(tag, config) { const t = this.get(tag); this.record(t, t.run(config, transitionsReg.get(tag))); },
    run(tag, diffs) { const t = this.get(tag); this.record(t, t.runDiffs(diffs, transitionsReg.get(tag))); },
    setLocked(tag, props) { const t = this.map.get(tag); if (t) t.locked = props; },
    reconcile(tag, defaults, prevDefaults, locked) { // reconcilePseudoStyledProperties
      const t = this.map.get(tag);
      if (!t) return;
      const updates = Object.assign({}, transitionsReg.get(tag));
      if (!Object.keys(updates).length) return;
      const corrections = new Map(), evicted = [];
      for (const [k, fresh] of Object.entries(defaults || {})) {
        if (locked.has(k) || !has(updates, k)) continue;
        if (fresh == null) { delete updates[k]; evicted.push(k); } else if (!deepEqual(updates[k], fresh)) corrections.set(k, [updates[k], fresh]);
      }
      if (isObj(prevDefaults)) {
        for (const k of Object.keys(prevDefaults)) {
          if (has(defaults || {}, k) || locked.has(k) || !has(updates, k)) continue;
          delete updates[k]; evicted.push(k);
        }
      }
      if (evicted.length) { t.removeProperties(evicted, loop.resolveTimestamp()); transitionsReg.set(tag, updates); }
      if (corrections.size) this.run(tag, corrections);
    },
    flushUpdates() {
      const tags = [...this.updated];
      this.updated.clear();
      for (const tag of tags) {
        const t = this.map.get(tag);
        if (!t) continue;
        const u = t.takeUpdates();
        if (Object.keys(u).length) transitionsReg.set(tag, Object.assign({}, transitionsReg.get(tag), u));
      }
    },
    removeTag(tag) { const t = this.map.get(tag); if (t) t.cancel(); transitionsReg.delete(tag); this.map.delete(tag); },
  };

  // ---- animations (CSSKeyframesRegistry, CSSLoopAnimation, CSSAnimation, CSSAnimationsGroup, CSSAnimationsRegistry) ----
  const keyframes = new Map(); // name -> Map(compound -> config)
  function parseKeyframesConfig(cfg, compound) {
    if (!isObj(cfg) || !isObj(cfg.propKeyframes)) throw new TypeError(`[Reanimated] Invalid CSS keyframes config: ${show(cfg)}`);
    const factories = componentInterpolators(compound.split('$')[0]);
    const interps = new Map();
    for (const name of Object.keys(cfg.propKeyframes)) {
      const it = createInterpolator(name, [], factories, repo);
      it.setKeyframes(cfg.propKeyframes[name]);
      interps.set(name, it);
    }
    const easings = new Map();
    for (const [off, e] of Object.entries(cfg.keyframeTimingFunctions || {})) easings.set(parseFloat(off), easing(e));
    return { interps, easings };
  }
  class Animation {
    constructor(tag, name, kf, settings, ts) {
      this.tag = tag; this.name = name; this.kf = kf; this.settings = settings; this.mask = 0;
      this.pp = new AnimationProgress(ts, settings, kf.easings);
      if (settings.playState === 'paused') this.pp.pause(ts);
    }
    state() { return this.pp.state(); }
    forwards() { return this.settings.fillMode === 'forwards' || this.settings.fillMode === 'both'; }
    backwards() { return this.settings.fillMode === 'backwards' || this.settings.fillMode === 'both'; }
    reversed() { return this.settings.direction === 'reverse' || this.settings.direction === 'alternate-reverse'; }
    setEventMask(mask) {
      if (mask === this.mask) return;
      this.mask = mask;
      this.pp.lifecycle.reporter = mask === 0 ? null : (m, time) => {
        const bit = { Started: 0, Ended: 1, Repeated: 2, Aborted: 3 }[m]; // Created: animations have no creation event
        if (bit !== undefined && listens(this.mask, bit)) emitEvent(this.tag, bit, this.name, this.pp.elapsedTimeAt(time));
      };
    }
    update(ts) {
      this.pp.update(ts);
      animations.updated.add(this.tag);
      if (this.pp.state() === 'Finished' && !this.forwards()) animations.pendingRevert.add(this.tag);
      return this.pp.state() === 'Running';
    }
    schedule() {
      const ts = loop.resolveTimestamp();
      if (this.pp.state() === 'Paused') { this.pp.update(ts); return; } // positions a paused run's lifecycle once
      loop.schedule(this, this.pp.startTs(ts));
    }
    unschedule() { loop.remove(this); }
    updateSettings(u, ts) {
      const pp = this.pp, s = this.settings;
      pp.resetProgress();
      if (has(u, 'duration')) { s.duration = u.duration; pp.duration = u.duration; }
      if (has(u, 'timingFunction')) { s.timingFunction = u.timingFunction; pp.easing = easing(u.timingFunction); }
      if (has(u, 'delay')) { s.delay = u.delay; pp.delay = u.delay; }
      if (has(u, 'iterationCount')) { s.iterationCount = u.iterationCount; pp.iterationCount = u.iterationCount; }
      if (has(u, 'direction')) { s.direction = u.direction; pp.direction = u.direction; }
      if (has(u, 'fillMode')) s.fillMode = u.fillMode;
      if (has(u, 'playState')) { s.playState = u.playState; if (u.playState === 'paused') pp.pause(ts); else pp.play(ts); }
      pp.update(ts);
    }
    style() { const r = {}; for (const [k, it] of this.kf.interps) { const v = it.interpolate(this.tag, this.pp, 0.5); if (v != null) r[k] = v; } return r; }
    backwardsStyle() { const r = {}; for (const [k, it] of this.kf.interps) { const v = this.reversed() ? it.last() : it.first(); if (v != null) r[k] = v; } return r; }
    resetStyle() { const r = {}; for (const [k, it] of this.kf.interps) r[k] = it.resetStyle(this.tag); return r; }
  }
  function groupStyle(list, includeReset) {
    const style = {};
    for (const a of list) {
      const s = a.state();
      if (s === 'Running' || s === 'Paused' || (s === 'Finished' && a.forwards())) Object.assign(style, a.style());
      else if (s === 'Pending' && a.backwards()) Object.assign(style, a.backwardsStyle());
      else if (s === 'Finished' && includeReset) for (const [k, v] of Object.entries(a.resetStyle())) if (!has(style, k)) style[k] = v;
    }
    return style;
  }
  const animations = {
    groups: new Map(), updated: new Set(), pendingRevert: new Set(),
    apply(tag, compound, u) {
      if (!isObj(u)) throw new TypeError(`[Reanimated] Invalid CSS animation updates: ${show(u)}`);
      const names = u.animationNames;
      if (names !== undefined) {
        if (!Array.isArray(names)) throw new TypeError(`[Reanimated] animationNames: expected an array, got ${show(names)}`);
        const fresh = new Map(Object.entries(u.newAnimationSettings || {}).map(([i, s]) => [+i, parseSettings(s)]));
        const ts = loop.resolveTimestamp(), old = this.groups.get(tag), byName = new Map();
        if (old) for (let i = old.length - 1; i >= 0; i--) { const a = old[i]; if (!byName.has(a.name)) byName.set(a.name, []); byName.get(a.name).push(a); }
        const list = names.map((name, i) => {
          name = str(name, 'animation name');
          if (fresh.has(i)) {
            const kf = keyframes.get(name)?.get(compound);
            if (!kf) throw new Error(`[Reanimated] No keyframes with name \`${name}\` were registered for component \`${compound.includes('$') ? compound.slice(compound.indexOf('$') + 1) : ''}\` (${componentOf(tag)})`);
            return new Animation(tag, name, kf, fresh.get(i), ts);
          }
          const olds = byName.get(name);
          if (!olds) throw new Error(`[Reanimated] There is no animation with name ${name} available to use at index ${i}`);
          const a = olds.pop();
          if (!olds.length) byName.delete(name);
          return a;
        });
        for (const left of byName.values()) for (const a of left) a.pp.abort(ts);
        if (old) for (const a of old) a.unschedule();
        if (!list.length) { this.removeTag(tag); return; }
        this.groups.set(tag, list);
      }
      const list = this.groups.get(tag);
      if (!list) return;
      const mask = u.eventMask === undefined ? 0 : num(u.eventMask, 'eventMask');
      for (const a of list) a.setEventMask(mask);
      const ts = loop.resolveTimestamp();
      for (const [i, s] of Object.entries(u.settingsUpdates || {})) if (list[+i]) list[+i].updateSettings(parsePartialSettings(s), ts);
      for (const a of list) a.schedule();
      animationsReg.set(tag, groupStyle(list, false));
      this.updated.add(tag);
    },
    flushUpdates() {
      const tags = [...this.updated];
      this.updated.clear();
      for (const tag of tags) {
        const list = this.groups.get(tag);
        if (!list) continue;
        const u = groupStyle(list, true);
        if (Object.keys(u).length) animationsReg.set(tag, Object.assign({}, animationsReg.get(tag), u));
      }
      const reverts = [...this.pendingRevert];
      this.pendingRevert.clear();
      for (const tag of reverts) { const list = this.groups.get(tag); if (list) animationsReg.set(tag, groupStyle(list, false)); }
    },
    removeTag(tag) {
      const list = this.groups.get(tag);
      if (list) { for (const a of list) a.unschedule(); const ts = loop.resolveTimestamp(); for (const a of list) a.pp.abort(ts); this.groups.delete(tag); }
      animationsReg.delete(tag);
    },
  };

  // ---- pseudo styles (PseudoStylesRegistry + the iOS selector observers) ----
  const pseudo = new Map(); // tag -> {defaults, selectors: Map(sel -> style), mask, styles[32]}
  const observers = new Map(); // `${tag}:${sel}` -> {tag, sel, cb}
  function recompute(e) {
    const styles = [];
    const sels = [...e.selectors.keys()].sort((a, b) => a - b);
    for (let mask = 0; mask < 32; mask++) {
      const s = Object.assign({}, e.defaults);
      for (const sel of sels) if (mask & (1 << sel)) Object.assign(s, e.selectors.get(sel));
      styles.push(s);
    }
    return styles;
  }
  function lockedOf(e) {
    const r = new Set();
    for (const [sel, style] of e.selectors) if (e.mask & (1 << sel)) for (const [k, v] of Object.entries(style)) if (v != null) r.add(k);
    return r;
  }
  const diffsBetween = (from, to) => new Map(Object.keys(to).map((k) => [k, [has(from, k) ? from[k] : to[k], to[k]]]));
  function onSelectorStateChanged(tag, sel, isActive) {
    const e = pseudo.get(tag);
    if (!e) return;
    const old = e.mask;
    e.mask = isActive ? old | (1 << sel) : old & ~(1 << sel);
    transitions.setLocked(tag, lockedOf(e));
    transitions.run(tag, diffsBetween(e.styles[old], e.styles[e.mask]));
    rt.scheduleEmit();
  }
  function attach(tag, sel) { observers.set(`${tag}:${sel}`, { tag, sel, cb: (on) => onSelectorStateChanged(tag, sel, on) }); }
  function detach(tag, sel) {
    const o = observers.get(`${tag}:${sel}`);
    if (!o) return;
    observers.delete(`${tag}:${sel}`);
    if (sel === SELECTORS[':hover']) hovered.delete(o); // REATouchHoverCoordinator unregister unhovers (entry is gone with it)
    presses.delete(o);
  }
  function removePseudo(tag, runDiffs) {
    const e = pseudo.get(tag);
    if (!e) return;
    pseudo.delete(tag);
    if (runDiffs && e.mask !== 0) {
      transitions.setLocked(tag, new Set());
      transitions.run(tag, diffsBetween(e.styles[e.mask], e.styles[0]));
    }
    for (const sel of e.selectors.keys()) detach(tag, sel);
  }

  // Selector triggers, the OneSim counterparts of the iOS observers (REAPressSelectorObserver, REATouchHoverCoordinator,
  // the text-input focus observers): a primary touch presses (`:active`, `:active-deepest`) every observed view on the
  // hit view's branch until it ends, is cancelled or moves farther than TAP_SLOP; hover is sticky on touch devices.
  const presses = new Set(), hovered = new Set();
  let touch = null; // {x, y, hit}
  const isInSubtree = (hit, tag) => { for (let t = hit; t != null; t = rt.parents.get(t)) if (t === tag) return true; return false; };
  function hasPressObserver(tag) { return observers.has(`${tag}:${SELECTORS[':active']}`) || observers.has(`${tag}:${SELECTORS[':active-deepest']}`); }
  function deepestPressed(hit, tag) { for (let t = hit; t != null && t !== tag; t = rt.parents.get(t)) if (hasPressObserver(t)) return false; return true; }
  function hitTest(x, y) { // the deepest live view whose frame contains the point (later siblings are on top)
    let best = null;
    const visit = (n) => {
      const f = rt.frames[n.reactTag];
      if (f && !(x >= f[0] && x <= f[0] + f[2] && y >= f[1] && y <= f[1] + f[3])) return false;
      for (let i = n.children.length - 1; i >= 0; i--) if (visit(n.children[i])) return true;
      if (f) { best = n.reactTag; return true; }
      return false;
    };
    for (let i = (rt.rootChildren || []).length - 1; i >= 0; i--) if (visit(rt.rootChildren[i])) break;
    return best;
  }
  function setHover(hit) {
    for (const o of observers.values()) {
      if (o.sel !== SELECTORS[':hover']) continue;
      const on = hit != null && isInSubtree(hit, o.tag);
      if (on && !hovered.has(o)) { hovered.add(o); o.cb(true); } else if (!on && hovered.has(o)) { hovered.delete(o); o.cb(false); }
    }
  }
  function onTouch(m) {
    if (m.phase === 'start') {
      if (touch) return; // a single primary touch
      touch = { x: m.x, y: m.y, hit: m.tag };
      setHover(m.tag);
      for (const o of observers.values()) {
        if (o.sel !== SELECTORS[':active'] && o.sel !== SELECTORS[':active-deepest']) continue;
        if (!isInSubtree(m.tag, o.tag)) continue;
        if (o.sel === SELECTORS[':active-deepest'] && !deepestPressed(m.tag, o.tag)) continue;
        o.dismissed = false;
        presses.add(o);
        o.cb(true);
      }
      return;
    }
    if (!touch) return;
    const far = Math.hypot(m.x - touch.x, m.y - touch.y) > TAP_SLOP;
    if (m.phase === 'move') {
      if (far) for (const o of presses) if (!o.dismissed) { o.dismissed = true; o.cb(false); }
      return;
    }
    if (m.phase !== 'end' && m.phase !== 'cancel') return;
    for (const o of presses) if (!o.dismissed) o.cb(false);
    presses.clear();
    if (m.phase === 'end' && far) setHover(hitTest(m.x, m.y)); // a tap keeps the hover; a drag moves it to the release point
    touch = null;
  }
  function onFocus(tag, focused) {
    for (const o of [...observers.values()]) {
      if (o.sel === SELECTORS[':focus'] && o.tag === tag) o.cb(focused);
      else if (o.sel === SELECTORS[':focus-within'] && isInSubtree(tag, o.tag)) o.cb(focused);
    }
  }

  // ---- node removal (UpdatesRegistryManager::handleNodeRemovals) ----
  function removeTag(tag) {
    transitions.removeTag(tag);
    animations.removeTag(tag);
    staticProps.delete(tag);
    removePseudo(tag, false);
    removable.delete(tag);
    seenLive.delete(tag);
  }
  function prune(live) {
    const tags = new Set([...transitions.map.keys(), ...animations.groups.keys(), ...staticProps.keys(), ...pseudo.keys(), ...removable,
      ...transitionsReg.keys(), ...animationsReg.keys()]);
    let removed = [];
    for (const tag of tags) {
      if (live.has(tag)) { seenLive.add(tag); continue; }
      if (removable.has(tag) || seenLive.has(tag)) { removeTag(tag); removed.push(tag); }
    }
    return removed;
  }

  // ---- the module proxy methods ----
  const api = {
    setViewStyle(tag, style) { if (style == null) staticProps.delete(tag); else staticProps.set(tag, style); },
    setCSSEventHandler(handler) { eventHandler = typeof handler === 'function' ? handler : null; },
    markNodeAsRemovable(w) { const t = tagOf(w); if (t != null) removable.add(t); },
    unmarkNodeAsRemovable(tag) { removable.delete(tag); },
    registerCSSKeyframes(name, compound, cfg) {
      name = str(name, 'animation name'); compound = str(compound, 'component name');
      const parsed = parseKeyframesConfig(cfg, compound);
      if (!keyframes.has(name)) keyframes.set(name, new Map());
      keyframes.get(name).set(compound, parsed);
    },
    unregisterCSSKeyframes(name, compound) {
      const m = keyframes.get(name);
      if (!m) return;
      m.delete(compound);
      if (!m.size) keyframes.delete(name);
    },
    applyCSSAnimations(w, compound, updates) { animations.apply(tagOf(w), str(compound, 'component name'), updates); rt.scheduleEmit(); },
    unregisterCSSAnimations(tag) { animations.removeTag(tag); rt.scheduleEmit(); },
    runCSSTransition(w, config, eventMask) {
      const tag = tagOf(w), parsed = parseTransitionConfig(config, componentOf(tag));
      transitions.get(tag).setEventMask(num(eventMask ?? 0, 'eventMask'));
      transitions.updateConfigOrRun(tag, parsed);
      rt.scheduleEmit();
    },
    unregisterCSSTransition(tag) { transitions.removeTag(tag); rt.scheduleEmit(); },
    registerPseudoStyles(w, config) {
      const tag = tagOf(w);
      if (!isObj(config) || !Array.isArray(config.selectors)) throw new TypeError(`[Reanimated] Invalid pseudo styles config: ${show(config)}`);
      const regs = [];
      for (const entry of config.selectors) {
        const sel = SELECTORS[entry && entry.selector];
        if (sel === undefined) continue;
        const parsed = parseTransitionConfig(entry.transition, componentOf(tag));
        parsed.changed.clear();
        transitions.updateConfigOrRun(tag, parsed);
        regs.push([sel, entry.selectorStyle || {}]);
      }
      let e = pseudo.get(tag);
      if (!e) { e = { defaults: null, selectors: new Map(), mask: 0, styles: [] }; pseudo.set(tag, e); }
      const prevDefaults = e.defaults;
      e.defaults = config.defaultStyle || {};
      const fresh = [];
      for (const [sel, style] of regs) { if (!e.selectors.has(sel)) fresh.push(sel); e.selectors.set(sel, style); }
      e.styles = recompute(e);
      const locked = lockedOf(e);
      transitions.setLocked(tag, locked);
      transitions.reconcile(tag, e.defaults, prevDefaults, locked);
      for (const sel of fresh) attach(tag, sel);
      rt.scheduleEmit();
    },
    unregisterPseudoStyles(tag) { removePseudo(tag, true); rt.scheduleEmit(); },
  };
  for (const k of Object.keys(api)) { // diagnose loudly: a bad call is reported, then thrown to the caller like a JSI error
    const f = api[k];
    api[k] = (...a) => { try { return f(...a); } catch (e) { unsupported?.('Reanimated CSS', `${k}: ${e && e.message}`); throw e; } };
  }

  return {
    api,
    transitionStyle: (tag) => transitionsReg.get(tag),
    animationStyle: (tag) => animationsReg.get(tag),
    prune, removeTag, onTouch, onFocus,
    // for tests and diagnostics
    _internal: { repo, loop, frame: () => { if (timer !== null) { clearTimer(timer); } frame(); }, hasPendingFrame: () => timer !== null, timerAt: () => timerAt },
  };
};

function deepEqual(a, b) {
  if (a === b) return true;
  if (!isObj(a) || !isObj(b) || Array.isArray(a) !== Array.isArray(b)) return false;
  const ka = Object.keys(a), kb = Object.keys(b);
  return ka.length === kb.length && ka.every((k) => has(b, k) && deepEqual(a[k], b[k]));
}

module.exports.internals = { easing, makeVariant, STYLE_INTERPOLATORS, transformPair, simplifyOps, decompose2D, decompose3D, interpMatrix };
