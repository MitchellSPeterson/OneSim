// node --test frameworks/react-native/guest/reanimated-css.test.mjs
// The Reanimated CSS engine port, against a fake runtime and an injected clock.
import { test, describe } from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const createCSS = require('./reanimated-css.js');
const { easing, makeVariant, STYLE_INTERPOLATORS, decompose2D, interpMatrix } = createCSS.internals;
const FRAME = 1000 / 60;

// A fake host: tags 1..n under a root view, frames in page coordinates, a manual clock and timers.
function setup({ frames = {}, parents = {}, viewName = 'View' } = {}) {
  let t = 1000;
  const timers = [], immediates = [], unsupported = [], events = [];
  const nodes = new Map(), parentMap = new Map();
  for (let tag = 1; tag <= 20; tag++) nodes.set(tag, { reactTag: tag, viewName, props: {}, children: [] });
  for (const [c, p] of Object.entries(parents)) parentMap.set(+c, p);
  const rt = { nodes, frames, parents: parentMap, rootChildren: [], emits: 0, scheduleEmit() { this.emits++; }, guard: (f) => f };
  const css = createCSS({
    rt, node: { setImmediate: (f) => immediates.push(f) }, unsupported: (a, b) => unsupported.push(b),
    animatedProps: (tag) => animated.get(tag),
    now: () => t,
    setTimer: (fn, ms) => { const x = { at: t + ms, fn }; timers.push(x); return x; },
    clearTimer: (x) => { const i = timers.indexOf(x); if (i >= 0) timers.splice(i, 1); },
  });
  const animated = new Map();
  css.api.setCSSEventHandler((batch) => events.push(...batch));
  const h = {
    css, api: css.api, rt, timers, unsupported, events, animated,
    get now() { return t; },
    // runs every timer due within ms (in order), then moves the clock to the end
    advance(ms) {
      const end = t + ms;
      for (;;) {
        timers.sort((a, b) => a.at - b.at);
        if (!timers.length || timers[0].at > end + 1e-9) break;
        const x = timers.shift();
        t = Math.max(t, x.at);
        x.fn();
      }
      t = end;
    },
    flushEvents() { while (immediates.length) immediates.shift()(); return events.splice(0); },
    tr: (tag = 1) => css.transitionStyle(tag),
    an: (tag = 1) => css.animationStyle(tag),
  };
  return h;
}
const settings = (o = {}) => ({ duration: 1000, timingFunction: 'linear', delay: 0, iterationCount: 1, direction: 'normal', fillMode: 'none', playState: 'running', ...o });
const tp = (value, o = {}) => ({ value, duration: 1000, timingFunction: 'linear', delay: 0, allowDiscrete: false, ...o });
const kf = (...pairs) => pairs.map(([offset, value]) => ({ offset, value }));
const close = (a, b, eps = 1e-6, msg) => assert.ok(Math.abs(a - b) <= eps, `${msg ?? ''} expected ${b}, got ${a}`);
const argb = (a, r, g, b) => (((a << 24) | (r << 16) | (g << 8) | b) >>> 0);
// Starts a one-property animation and returns the harness.
function animate(props, s = {}, extra = {}) {
  const h = setup(extra.setup);
  h.api.registerCSSKeyframes('k', 'View', { propKeyframes: props, keyframeTimingFunctions: extra.easings || {} });
  h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { animationNames: ['k'], newAnimationSettings: { 0: settings(s) }, eventMask: extra.mask ?? 0 });
  return h;
}

describe('easing', () => {
  test('presets', () => {
    assert.equal(easing('linear')(0.3), 0.3);
    for (const [name, x, y] of [['ease', 0.5, 0.8024033877399112], ['ease-in', 0.5, 0.3153568], ['ease-out', 0.5, 0.6846432], ['ease-in-out', 0.5, 0.5]]) {
      close(easing(name)(x), y, 1e-4, name);
      close(easing(name)(0), 0, 1e-9); close(easing(name)(1), 1, 1e-9);
    }
    assert.equal(easing('step-start')(0), 1);
    assert.equal(easing('step-start')(0.5), 1);
    assert.equal(easing('step-end')(0.5), 0);
    assert.equal(easing('step-end')(1), 1);
  });
  test('cubicBezier, including overshooting y and the bisection fallback', () => {
    const e = easing({ name: 'cubicBezier', x1: 0.4, y1: 0, x2: 0.2, y2: 1 });
    close(e(0.5), 0.7756, 1e-3);
    const back = easing({ name: 'cubicBezier', x1: 0.68, y1: -0.6, x2: 0.32, y2: 1.6 });
    assert.ok(back(0.1) < 0 && back(0.9) > 1);
    const flat = easing({ name: 'cubicBezier', x1: 0, y1: 0, x2: 0, y2: 1 }); // zero slope at 0: Newton bails, bisection wins
    close(flat(0.001), flat(0.001), 0);
    assert.ok(flat(0.001) >= 0 && flat(0.001) < 0.2);
  });
  test('linear(points) interpolates and holds past the last point', () => {
    const e = easing({ name: 'linear', points: [{ x: 0, y: 0 }, { x: 0.5, y: 1 }, { x: 1, y: 0 }] });
    close(e(0.25), 0.5); close(e(0.75), 0.5); assert.equal(e(1), 0); assert.equal(e(2), 0); assert.equal(e(-1), -2); // extrapolates before the first point, like the C++
  });
  test('steps(points)', () => {
    const e = easing({ name: 'steps', points: [{ x: 0, y: 0 }, { x: 0.25, y: 0.25 }, { x: 0.5, y: 0.5 }, { x: 1, y: 1 }] });
    assert.equal(e(0.3), 0.25); assert.equal(e(0.5), 0.5); assert.equal(e(0.99), 0.5);
  });
  test('errors', () => {
    assert.throws(() => easing('bouncy'), /Easing function with name 'bouncy' is not defined/);
    assert.throws(() => easing({ name: 'spring', points: [] }), /Parametrized easing function with name 'spring'/);
    assert.throws(() => easing(5), /Invalid easing function/);
  });
});

describe('values', () => {
  const lerp = (prop, a, b, p, ctx = {}) => {
    const h = setup(ctx.setup);
    h.api.runCSSTransition({ reactTag: 1 }, { [prop]: tp([a, b], ctx.s) }, 0);
    h.advance(p * 1000 + 1e-6);
    return h.tr()?.[prop];
  };
  test('number', () => { close(lerp('opacity', 0, 1, 0.25), 0.25, 0.02); });
  test('length: numbers, percentages, mixed with a parent', () => {
    close(lerp('width', 0, 100, 0.5), 50, 1);
    assert.match(lerp('width', '0%', '100%', 0.5), /^5\d\.\d{6}%$/);
    assert.match(lerp('width', 0, '100%', 0.5), /%$/); // a 0 side keeps the relative unit
    // 10 -> 50% of the parent's 200 width (relative to the parent): resolved at 10..100
    close(lerp('width', 10, '50%', 0.5, { setup: { frames: { 1: [0, 0, 40, 40], 2: [0, 0, 200, 300] }, parents: { 1: 2 } } }), 55, 2);
    // no parent: unresolvable, switches at the midpoint
    assert.equal(lerp('width', 10, '50%', 0.4), 10);
    assert.equal(lerp('width', 10, '50%', 0.6), '50.000000%');
    // height resolves against the parent height, gaps against the view itself
    close(lerp('height', 10, '50%', 0.5, { setup: { frames: { 1: [0, 0, 40, 40], 2: [0, 0, 200, 300] }, parents: { 1: 2 } } }), 80, 2);
    close(lerp('rowGap', 4, '50%', 0.5, { setup: { frames: { 1: [0, 0, 40, 80] } } }), 22, 1);
  });
  test('length keyword', () => {
    assert.equal(lerp('width', 'auto', 100, 0.4, { s: { allowDiscrete: true } }), 'auto');
    assert.equal(lerp('width', 'auto', 100, 0.6, { s: { allowDiscrete: true } }), 100);
    assert.equal(lerp('width', 'auto', 100, 0.4), 100); // threshold 0 without allowDiscrete
    assert.throws(() => makeVariant([{ can: () => true, make: () => { throw new Error('[Reanimated] CSSLength: Invalid value: x'); } }], 'x'), /Invalid value/);
    assert.throws(() => makeVariant(STYLE_INTERPOLATORS.rowGap.types, 'abc'), /No compatible type found for construction from: "abc"/);
  });
  test('color: channels, alpha, transparent ends', () => {
    const c = lerp('backgroundColor', argb(255, 0, 186, 128), argb(255, 140, 83, 255), 0.25);
    assert.equal(c, argb(255, 35, 160, 160)); // round(clamp(lerp))
    assert.equal(lerp('backgroundColor', argb(0, 0, 0, 0), argb(200, 10, 20, 30), 0.5), argb(100, 5, 10, 15));
    // a boolean is the transparent keyword: fades the other end's colour
    assert.equal(lerp('backgroundColor', false, argb(200, 10, 20, 30), 0.5), argb(100, 10, 20, 30));
    assert.equal(lerp('backgroundColor', argb(200, 10, 20, 30), true, 0.5), argb(100, 10, 20, 30));
    // missing end -> the property default (backgroundColor: transparent rgba 0)
    assert.equal(lerp('color', null, argb(255, 255, 255, 255), 0.5), argb(255, 128, 128, 128));
  });
  test('angle (rotations in transforms are rad strings)', () => {
    const v = lerp('transform', [{ rotate: '0deg' }], [{ rotate: '180deg' }], 0.5);
    assert.equal(v[0].rotate, '1.5708rad');
    assert.throws(() => lerp('transform', [{ rotate: '90' }], [{ rotate: '0deg' }], 0.5), /CSSAngle: Invalid angle value: 90/);
    assert.throws(() => lerp('transform', [{ rotate: '1turn' }], [{ rotate: '0deg' }], 0.5), /Invalid angle unit: turn/);
    assert.throws(() => lerp('transform', [{ rotate: '1.2.3deg' }], [{ rotate: '0deg' }], 0.5), /Invalid angle value/);
  });
  test('keyword, display, boolean, discrete arrays need allowDiscrete', () => {
    const on = { s: { allowDiscrete: true } };
    assert.equal(lerp('justifyContent', 'flex-start', 'center', 0.4, on), 'flex-start');
    assert.equal(lerp('justifyContent', 'flex-start', 'center', 0.6, on), 'center');
    assert.equal(lerp('justifyContent', 'flex-start', 'center', 0.6), undefined); // without allowDiscrete: not transitioned
    assert.equal(lerp('display', 'none', 'flex', 0.02, on), 'flex');
    assert.equal(lerp('display', 'flex', 'none', 0.99, on), 'flex');
    assert.deepEqual(lerp('fontVariant', ['small-caps'], ['tabular-nums'], 0.7, on), ['tabular-nums']);
    // boolean is not a discrete *property* (it transitions without allowDiscrete) and always flips at the midpoint
    assert.equal(lerp('includeFontPadding', false, true, 0.4), false);
    assert.equal(lerp('includeFontPadding', false, true, 0.6), true);
  });
  test('integer and text doubles', () => {
    assert.equal(lerp('zIndex', 0, 10, 0.44), 4);
    close(lerp('fontSize', 10, 20, 0.5), 15, 0.2);
    assert.equal(lerp('fontSize', 10, 10.004, 0.5), 10.004); // within kDefaultEpsilon of the end
  });
  test('boxShadow', () => {
    const v = lerp('boxShadow', [{ offsetX: 0, offsetY: 0, blurRadius: 0, color: argb(255, 0, 0, 0) }], [{ offsetX: 10, offsetY: 4, blurRadius: 8, spreadDistance: 2, color: argb(255, 0, 0, 0), inset: false }], 0.5);
    close(v[0].offsetX, 5, 0.2); close(v[0].blurRadius, 4, 0.2); assert.equal(v[0].inset, false); assert.equal(v[0].color, argb(255, 0, 0, 0));
    // shorter list: the missing shadow is the default (transparent, inset unset)
    const w = lerp('boxShadow', [], [{ offsetX: 10, color: argb(255, 0, 0, 0) }], 0.5);
    close(w[0].offsetX, 5, 0.2); assert.equal(w[0].color >>> 24, 128);
    // inset mismatch: discrete
    const x = lerp('boxShadow', [{ offsetX: 0, inset: true }], [{ offsetX: 10, inset: false }], 0.4, { s: { allowDiscrete: true } });
    assert.equal(x[0].offsetX, 0); assert.equal(x[0].inset, true);
    assert.equal(lerp('boxShadow', [{ offsetX: 0, inset: true }], [{ offsetX: 10, inset: false }], 0.4)[0].offsetX, 10);
  });
  test('shadowOffset record and transformOrigin array', () => {
    const v = lerp('shadowOffset', { width: 0, height: 10 }, { width: 10 }, 0.5);
    close(v.width, 5, 0.2); close(v.height, 5, 0.2); // a missing height is the default 0
    const o = lerp('transformOrigin', ['0%', '0%', 0], ['100%', 20, 10], 0.5, { setup: { frames: { 1: [0, 0, 100, 40] } } });
    assert.match(o[0], /^5\d\.\d+%$/); close(o[1], 10, 0.5); close(o[2], 5, 0.2);
  });
  test('filter', () => {
    const v = lerp('filter', [{ blur: 0 }, { brightness: 1 }], [{ blur: 10 }, { brightness: 2 }, { sepia: 1 }], 0.5);
    assert.equal(v.length, 3); close(v[0].blur, 5, 0.2); close(v[1].brightness, 1.5, 0.02); close(v[2].sepia, 0.5, 0.02);
    const d = lerp('filter', [{ dropShadow: { offsetX: 0, color: argb(255, 0, 0, 0) } }], [{ dropShadow: { offsetX: 10, standardDeviation: 4, color: argb(255, 0, 0, 0) } }], 0.5);
    close(d[0].dropShadow.offsetX, 5, 0.2); close(d[0].dropShadow.standardDeviation, 2, 0.1);
    // mismatched order: discrete (the threshold is 0 for a transition -> jumps to the target)
    assert.deepEqual(lerp('filter', [{ blur: 0 }], [{ sepia: 1 }], 0.5), [{ sepia: 1 }]);
    assert.throws(() => lerp('filter', [{ glow: 1 }], [], 0.5), /Unknown filter operation: glow/);
  });
});

describe('transforms', () => {
  const at = (a, b, p, setupOpts) => {
    const h = setup(setupOpts);
    h.api.runCSSTransition({ reactTag: 1 }, { transform: tp([a, b]) }, 0);
    h.advance(p * 1000 + 1e-6);
    return h.tr().transform;
  };
  test('matching operations interpolate per operation', () => {
    const v = at([{ translateX: 0 }, { scale: 1 }], [{ translateX: 100 }, { scale: 2 }], 0.5);
    close(v[0].translateX, 50, 1); close(v[1].scale, 1.5, 0.02);
  });
  test('scale converts to scaleX/scaleY, rotateZ to rotate, missing operations use defaults', () => {
    const v = at([{ scale: 2 }], [{ scaleX: 4 }], 0.5);
    assert.deepEqual(v.map((o) => Object.keys(o)[0]), ['scaleX', 'scaleY']);
    close(v[0].scaleX, 3, 0.05); close(v[1].scaleY, 1.5, 0.02);
    const r = at([{ rotateZ: '0deg' }], [{ rotate: '90deg' }], 0.5);
    assert.equal(Object.keys(r[0])[0], 'rotate');
    const d = at([], [{ translateY: 10 }], 0.5);
    close(d[0].translateY, 5, 0.2);
  });
  test('translate percentages: relative to the view, mixed with absolute lengths', () => {
    const v = at([{ translateX: '0%' }], [{ translateX: '100%' }], 0.5);
    assert.match(v[0].translateX, /%$/);
    const m = at([{ translateX: 10 }], [{ translateX: '50%' }], 0.5, { frames: { 1: [0, 0, 200, 50] } });
    close(m[0].translateX, 55, 2);
  });
  test('mismatched operations fall back to matrix interpolation', () => {
    const v = at([{ translateX: 10 }, { rotate: '0deg' }], [{ rotate: '90deg' }, { translateX: 10 }], 0.5);
    assert.equal(v.length, 1);
    assert.equal(v[0].matrix.length, 16);
    // at the end the decomposed matrix is the target: rotate(90deg) then translate 10 -> (0, 10)
    const e = at([{ translateX: 10 }, { rotate: '0deg' }], [{ rotate: '90deg' }, { translateX: 10 }], 1 - 1e-9);
    close(e[0].matrix[12], 0, 1e-3); close(e[0].matrix[13], 10, 1e-3);
    const p = at([{ perspective: 100 }], [{ rotateX: '45deg' }], 0.5);
    assert.equal(p[0].matrix.length, 16);
    const m = at([{ matrix: [1, 0, 0, 0, 1, 0, 0, 0, 1] }], [{ matrix: [2, 0, 0, 0, 2, 0, 20, 0, 1] }], 0.5);
    close(m[0].matrix[0], 1.5, 0.02); close(m[0].matrix[12], 10, 0.2);
    assert.throws(() => at([{ matrix: [1, 2, 3] }], [], 0.5), /TransformMatrix3D: Invalid matrix size: 3/);
  });
  test('perspective from infinity uses reciprocal interpolation', () => {
    const v = at([], [{ perspective: 500 }], 0.5);
    close(v[0].perspective, 1000, 20);
  });
  test('operation validation', () => {
    assert.throws(() => at([{ skew: '1deg' }], [], 0.5), /Unknown transform operation: skew/);
    assert.throws(() => at([{ scale: 1, rotate: '1deg' }], [], 0.5), /must have exactly one property/);
    assert.throws(() => at([5], [], 0.5), /TransformOperation must be an object/);
  });
  test('2D decomposition round trip and shortest rotation', () => {
    const d = decompose2D({ d: 3, m: [0, 1, 0, -1, 0, 0, 5, 6, 1] });
    close(d.rotation, Math.PI / 2); assert.deepEqual(d.translation, [5, 6]);
    const a = { d: 3, m: [Math.cos(3), Math.sin(3), 0, -Math.sin(3), Math.cos(3), 0, 0, 0, 1] };
    const b = { d: 3, m: [Math.cos(-3), Math.sin(-3), 0, -Math.sin(-3), Math.cos(-3), 0, 0, 0, 1] };
    const mid = decompose2D(interpMatrix(0.5, a, b)); // through pi, not through 0
    close(Math.abs(mid.rotation), Math.PI, 1e-6);
  });
});

describe('transitions', () => {
  test('a property runs from the old to the new value, then settles and stops ticking', () => {
    const h = setup();
    h.api.runCSSTransition({ reactTag: 1 }, { width: tp([84, 140], { duration: 300, timingFunction: { name: 'cubicBezier', x1: 0.4, y1: 0, x2: 0.2, y2: 1 } }) }, 0);
    assert.deepEqual(h.tr(), { width: 84 });
    h.advance(150);
    assert.ok(h.tr().width > 112 && h.tr().width < 140); // eased past the midpoint
    h.advance(200);
    assert.equal(h.tr().width, 140);
    assert.equal(h.timers.length, 0, 'idle loop sleeps');
  });
  test('positive delay waits without spinning, negative delay starts part-way', () => {
    const h = setup();
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([0, 1], { delay: 500 }) }, 0);
    h.advance(FRAME + 1);
    assert.equal(h.tr().opacity, 0);
    assert.equal(h.timers.length, 1); close(h.timers[0].at, 1500, 1e-6); // one timer for when the delay ends
    h.advance(1000 - FRAME - 1);
    close(h.tr().opacity, 0.5, 0.02);
    const n = setup();
    n.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([0, 1], { delay: -250 }) }, 0);
    close(n.tr().opacity, 0.25, 1e-9);
  });
  test('duration 0 applies the target at once', () => {
    const h = setup();
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([1, 0.6], { duration: 0 }) }, 0);
    assert.equal(h.tr().opacity, 0.6);
  });
  test('per-property settings and `all` (each property keeps its own timing)', () => {
    const h = setup();
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([0, 1], { duration: 1000 }), width: tp([0, 100], { duration: 500, delay: 100 }) }, 0);
    h.advance(300);
    close(h.tr().opacity, 0.3, 0.02); close(h.tr().width, 40, 2);
  });
  test('allowDiscrete switches discrete properties at the midpoint; off removes them', () => {
    const h = setup();
    h.api.runCSSTransition({ reactTag: 1 }, { display: tp(['flex', 'none'], { allowDiscrete: true }) }, 0);
    h.advance(400); assert.equal(h.tr().display, 'flex');
    h.api.runCSSTransition({ reactTag: 1 }, { display: tp(['flex', 'none'], { allowDiscrete: false }) }, 0);
    h.advance(FRAME + 1);
    assert.equal(h.tr()?.display, undefined);
  });
  test('interruption starts from the last value; reversing shortens the duration', () => {
    const h = setup();
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([0, 1]) }, 0);
    h.advance(400);
    const mid = h.tr().opacity;
    close(mid, 0.4, 0.02);
    // reversed back to 0: starts at the current value, runs for 0.4 of the duration (the reversing shortening factor)
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([1, 0]) }, 0);
    close(h.tr().opacity, mid, 1e-9);
    h.advance(200);
    close(h.tr().opacity, mid / 2, 0.03);
    h.advance(200 + FRAME);
    assert.equal(h.tr().opacity, 0);
    // a non-reversing retarget keeps the full duration
    const g = setup();
    g.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([0, 1]) }, 0);
    g.advance(400);
    g.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([1, 0.5]) }, 0);
    g.advance(500); // runs from ~0.4 toward 0.5 over the full 1000ms
    assert.ok(g.tr().opacity > 0.4 && g.tr().opacity < 0.5);
  });
  test('removing a property (null config) and unregistering clear its style', () => {
    const h = setup();
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([0, 1]), width: tp([0, 10]) }, 0);
    h.advance(100);
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: null }, 0);
    h.advance(FRAME + 1);
    assert.equal(h.tr().opacity, undefined); assert.ok(h.tr().width > 0);
    h.api.unregisterCSSTransition(1);
    assert.equal(h.tr(), undefined);
    h.advance(100); assert.equal(h.tr(), undefined);
  });
  test('events: run/start/end with elapsed times, cancel on interruption, mask filters', () => {
    const h = setup();
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([0, 1], { delay: 100 }) }, 0b11110000);
    assert.deepEqual(h.flushEvents().map((e) => e.type), ['transitionRun']);
    h.advance(150);
    assert.deepEqual(h.flushEvents().map((e) => [e.type, e.name, e.elapsedTime]), [['transitionStart', 'opacity', 0]]);
    h.advance(1000);
    assert.deepEqual(h.flushEvents().map((e) => [e.type, e.elapsedTime, e.tag]), [['transitionEnd', 1, 1]]);
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([1, 0]) }, 0b11110000);
    h.advance(300);
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([0, 1]) }, 0b10000000); // only cancel
    const ev = h.flushEvents();
    assert.deepEqual(ev.map((e) => e.type), ['transitionRun', 'transitionStart', 'transitionCancel']);
    close(ev[2].elapsedTime, 0.3, 0.02);
    // negative delay: start reports the skipped time
    const n = setup();
    n.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([0, 1], { delay: -250 }) }, 0b00100000);
    assert.deepEqual(n.flushEvents().map((e) => [e.type, e.elapsedTime]), [['transitionStart', 0.25]]);
  });
  test('invalid config is diagnosed and thrown', () => {
    const h = setup();
    assert.throws(() => h.api.runCSSTransition({ reactTag: 1 }, { madeUp: tp([0, 1]) }, 0), /No interpolator factory found for property: madeUp/);
    assert.equal(h.unsupported.length, 1);
  });
});

describe('animations', () => {
  test('missing 0% / 100% keyframes use the style value or the default', () => {
    const h = animate({ opacity: kf([0.5, 0.2]) });
    assert.equal(h.an().opacity, undefined); // pending until the first frame (fill-mode none)
    h.advance(FRAME + 1);
    close(h.an().opacity, 1 - 0.8 * (FRAME / 500), 1e-6); // 0%: default opacity 1
    h.advance(750);
    close(h.an().opacity, 0.6, 0.03); // 0.2 -> 1 (100%: default)
    const s = setup();
    s.api.setViewStyle(1, { opacity: 0.4 });
    s.api.registerCSSKeyframes('k', 'View', { propKeyframes: { opacity: kf([1, 0]) } });
    s.api.applyCSSAnimations({ reactTag: 1 }, 'View', { animationNames: ['k'], newAnimationSettings: { 0: settings({ fillMode: 'backwards' }) } });
    assert.equal(s.an().opacity, undefined); // a missing keyframe has no backwards-fill value
    s.advance(FRAME);
    close(s.an().opacity, 0.4 * (1 - FRAME / 1000), 1e-9); // 0% from the static style
  });
  test('per-keyframe easing', () => {
    const h = animate({ opacity: kf([0, 0], [0.5, 1], [1, 0]) }, {}, { easings: { '0.5': 'step-end' } });
    h.advance(250); close(h.an().opacity, 0.5, 0.03); // linear first half
    h.advance(250 + 100); assert.equal(h.an().opacity, 1); // step-end holds the 50% value
  });
  test('iteration counts: 0, fractional and infinite', () => {
    const zero = animate({ opacity: kf([0, 0], [1, 1]) }, { iterationCount: 0, fillMode: 'forwards' });
    zero.advance(FRAME + 1); assert.equal(zero.an().opacity, 1); // Reanimated finishes a 0-count run at progress 1
    const frac = animate({ opacity: kf([0, 0], [1, 1]) }, { iterationCount: 1.5, fillMode: 'forwards' });
    frac.advance(2000); close(frac.an().opacity, 0.5, 1e-9);
    const inf = animate({ opacity: kf([0, 0], [1, 1]) }, { iterationCount: -1 });
    inf.advance(10250); close(inf.an().opacity, 0.25, 0.03);
    assert.equal(inf.timers.length, 1, 'still ticking');
  });
  test('directions', () => {
    const at = (direction, ms) => { const h = animate({ opacity: kf([0, 0], [1, 1]) }, { direction, iterationCount: 2 }); h.advance(ms); return h.an().opacity; };
    close(at('normal', 1250), 0.25, 0.03);
    close(at('reverse', 250), 0.75, 0.03);
    close(at('alternate', 1250), 0.75, 0.03);
    close(at('alternate', 250), 0.25, 0.03);
    close(at('alternate-reverse', 250), 0.75, 0.03);
    close(at('alternate-reverse', 1250), 0.25, 0.03);
  });
  test('fill modes', () => {
    const run = (fillMode, ms, direction = 'normal') => { const h = animate({ opacity: kf([0, 0.2], [1, 0.8]) }, { fillMode, delay: 500, direction }); h.advance(ms); return h.an().opacity; };
    assert.equal(run('none', 100), undefined);
    assert.equal(run('backwards', 100), 0.2);
    assert.equal(run('backwards', 100, 'reverse'), 0.8);
    assert.equal(run('both', 100), 0.2);
    assert.equal(run('forwards', 100), undefined);
    close(run('forwards', 2000), 0.8, 1e-9);
    close(run('both', 2000), 0.8, 1e-9);
    // none / backwards: the animated value is replaced by the reset (style or default) value when it finishes
    assert.equal(run('none', 2000), undefined); // reverted: the view shows its own style again
    assert.equal(run('backwards', 2000), undefined);
  });
  test('negative and positive delays', () => {
    const neg = animate({ opacity: kf([0, 0], [1, 1]) }, { delay: -400 });
    neg.advance(FRAME);
    close(neg.an().opacity, 0.4 + FRAME / 1000, 1e-9);
    const pos = animate({ opacity: kf([0, 0], [1, 1]) }, { delay: 400 });
    assert.equal(pos.an().opacity, undefined);
    assert.equal(pos.timers.length, 1); close(pos.timers[0].at, 1000 + FRAME, 1e-6);
    pos.advance(FRAME + 1);
    close(pos.timers[0].at, 1400, 1e-6); // sleeps until the delay ends
    pos.advance(600 - FRAME - 1);
    close(pos.an().opacity, 0.2, 0.03);
  });
  test('paused -> running, and settings updates mid-run', () => {
    const h = animate({ opacity: kf([0, 0], [1, 1]) }, { playState: 'paused' });
    h.advance(500);
    assert.equal(h.an().opacity, 0);
    h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { settingsUpdates: { 0: { playState: 'running' } } });
    h.advance(250);
    close(h.an().opacity, 0.25, 0.03);
    h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { settingsUpdates: { 0: { duration: 4000 } } }); // keeps its start time
    close(h.an().opacity, 0.0625, 0.03);
    h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { settingsUpdates: { 0: { playState: 'paused' } } });
    const v = h.an().opacity; h.advance(1000); close(h.an().opacity, v, 1e-9);
    assert.throws(() => h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { settingsUpdates: { 0: { direction: 'sideways' } } }), /Invalid animationDirection: sideways/);
  });
  test('name list changes: reuse by name, precedence by order, removal cancels', () => {
    const h = setup();
    h.api.registerCSSKeyframes('a', 'View', { propKeyframes: { opacity: kf([0, 0], [1, 1]) } });
    h.api.registerCSSKeyframes('b', 'View', { propKeyframes: { opacity: kf([0, 0.5], [1, 0.5]) } });
    h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { animationNames: ['a', 'b'], newAnimationSettings: { 0: settings(), 1: settings() }, eventMask: 0b1111 });
    h.advance(FRAME);
    assert.equal(h.an().opacity, 0.5); // later animation wins
    h.advance(300);
    h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { animationNames: ['b', 'a'], eventMask: 0b1111 });
    close(h.an().opacity, 0.3, 0.03); // 'a' keeps its progress and now wins
    h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { animationNames: ['a'], eventMask: 0b1111 });
    const ev = h.flushEvents().filter((e) => e.type === 'animationCancel');
    assert.deepEqual(ev.map((e) => e.name), ['b']);
    assert.throws(() => h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { animationNames: ['zz'] }), /There is no animation with name zz available to use at index 0/);
    h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { animationNames: [] });
    assert.equal(h.an(), undefined);
  });
  test('unregisterCSSKeyframes, and keyframes are per component', () => {
    const h = setup();
    h.api.registerCSSKeyframes('k', 'View$abc', { propKeyframes: { opacity: kf([0, 0], [1, 1]) } });
    assert.throws(() => h.api.applyCSSAnimations({ reactTag: 1 }, 'Text$abc', { animationNames: ['k'], newAnimationSettings: { 0: settings() } }), /No keyframes with name `k` were registered for component `abc`/);
    h.api.unregisterCSSKeyframes('k', 'View$abc');
    assert.throws(() => h.api.applyCSSAnimations({ reactTag: 1 }, 'View$abc', { animationNames: ['k'], newAnimationSettings: { 0: settings() } }), /No keyframes with name `k`/);
    assert.throws(() => h.api.registerCSSKeyframes('k', 'View', { propKeyframes: { opacity: 5 } }), /Received invalid keyframes object for property: opacity/);
  });
  test('events: start, iteration, end with elapsed times', () => {
    const h = animate({ opacity: kf([0, 0], [1, 1]) }, { iterationCount: 2, delay: -250 }, { mask: 0b0111 });
    h.advance(2000);
    assert.deepEqual(h.flushEvents().map((e) => [e.type, e.elapsedTime]), [['animationStart', 0.25], ['animationIteration', 1], ['animationEnd', 2]]);
    const m = animate({ opacity: kf([0, 0], [1, 1]) }, {}, { mask: 0b0010 }); // end only
    m.advance(1100);
    assert.deepEqual(m.flushEvents().map((e) => e.type), ['animationEnd']);
  });
  test('infinite spin is linear at 360deg per duration', () => {
    const h = animate({ transform: kf([0, [{ rotate: '0deg' }]], [1, [{ rotate: '360deg' }]]) }, { iterationCount: -1 });
    h.advance(250);
    assert.equal(h.an().transform[0].rotate, `${(Math.PI / 2).toFixed(4)}rad`);
    h.advance(1000);
    assert.equal(h.an().transform[0].rotate, `${(Math.PI / 2).toFixed(4)}rad`);
  });
});

describe('pseudo styles', () => {
  const register = (h, sel = ':active', transition = {}) => h.api.registerPseudoStyles({ reactTag: 1 }, {
    defaultStyle: { opacity: 1 },
    selectors: [{ selector: sel, selectorStyle: { opacity: 0.6 }, transition: { opacity: tp([1, 0.6], { duration: 0, ...transition }) } }],
  });
  test(':active follows the press and is dismissed by a drag', () => {
    const h = setup({ frames: { 1: [0, 0, 100, 100], 2: [0, 0, 50, 50] }, parents: { 2: 1 } });
    register(h);
    h.css.onTouch({ phase: 'start', tag: 2, x: 10, y: 10 });
    assert.equal(h.tr().opacity, 0.6);
    h.css.onTouch({ phase: 'end', tag: 2, x: 10, y: 10 });
    assert.equal(h.tr().opacity, 1);
    h.css.onTouch({ phase: 'start', tag: 2, x: 10, y: 10 });
    h.css.onTouch({ phase: 'move', tag: 2, x: 30, y: 10 });
    assert.equal(h.tr().opacity, 1);
    h.css.onTouch({ phase: 'end', tag: 2, x: 30, y: 10 });
    assert.equal(h.tr().opacity, 1);
    h.css.onTouch({ phase: 'start', tag: 5, x: 10, y: 10 }); // outside the subtree
    assert.equal(h.tr().opacity, 1);
  });
  test(':active with a transition animates', () => {
    const h = setup();
    register(h, ':active', { duration: 100 });
    h.css.onTouch({ phase: 'start', tag: 1, x: 0, y: 0 });
    h.advance(50);
    close(h.tr().opacity, 0.8, 0.02);
  });
  test(':focus and :focus-within', () => {
    const h = setup({ parents: { 2: 1 } });
    register(h, ':focus-within');
    h.css.onFocus(2, true); assert.equal(h.tr().opacity, 0.6);
    h.css.onFocus(2, false); assert.equal(h.tr().opacity, 1);
    const f = setup({ parents: { 2: 1 } });
    register(f, ':focus');
    f.css.onFocus(2, true); assert.equal(f.tr()?.opacity, undefined);
    f.css.onFocus(1, true); assert.equal(f.tr().opacity, 0.6);
  });
  test(':hover is sticky after a tap', () => {
    const h = setup({ frames: { 1: [0, 0, 100, 100] } });
    register(h, ':hover');
    h.css.onTouch({ phase: 'start', tag: 1, x: 5, y: 5 });
    h.css.onTouch({ phase: 'end', tag: 1, x: 5, y: 5 });
    assert.equal(h.tr().opacity, 0.6);
    h.css.onTouch({ phase: 'start', tag: 3, x: 500, y: 500 });
    assert.equal(h.tr().opacity, 1);
  });
  test('unregister while active returns to the default style', () => {
    const h = setup();
    register(h);
    h.css.onTouch({ phase: 'start', tag: 1, x: 0, y: 0 });
    h.api.unregisterPseudoStyles(1);
    assert.equal(h.tr().opacity, 1);
    h.css.onTouch({ phase: 'end', tag: 1, x: 0, y: 0 });
  });
});

describe('layers, removal and lifecycle', () => {
  test('removed views lose their CSS state and cancel their runs', () => {
    const h = setup();
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([0, 1]) }, 0b10000000);
    h.api.registerCSSKeyframes('k', 'View', { propKeyframes: { opacity: kf([0, 0], [1, 1]) } });
    h.api.applyCSSAnimations({ reactTag: 2 }, 'View', { animationNames: ['k'], newAnimationSettings: { 0: settings({ iterationCount: -1 }) }, eventMask: 0b1000 });
    h.api.setViewStyle(3, { opacity: 1 });
    h.api.markNodeAsRemovable({ reactTag: 3 });
    h.advance(100);
    assert.deepEqual(h.css.prune(new Set([1, 2])), [3]); // marked removable and not in the tree
    assert.ok(h.tr(1) && h.an(2)); // still live
    assert.deepEqual(h.css.prune(new Set()).sort(), [1, 2]); // seen live, now gone
    assert.equal(h.tr(1), undefined); assert.equal(h.an(2), undefined);
    assert.deepEqual(h.flushEvents().map((e) => e.type).sort(), ['animationCancel', 'transitionCancel']);
    h.advance(100);
    assert.equal(h.timers.length, 0, 'nothing left to tick');
  });
  test('unmarkNodeAsRemovable keeps a never-seen view', () => {
    const h = setup();
    h.api.setViewStyle(4, { opacity: 1 });
    h.api.markNodeAsRemovable({ reactTag: 4 });
    h.api.unmarkNodeAsRemovable(4);
    assert.deepEqual(h.css.prune(new Set()), []);
  });
  test('transition style is overridden by the animation layer (worklets merges in order)', () => {
    const h = setup();
    h.api.runCSSTransition({ reactTag: 1 }, { opacity: tp([0, 1]), width: tp([0, 10]) }, 0);
    h.api.registerCSSKeyframes('k', 'View', { propKeyframes: { opacity: kf([0, 0.5], [1, 0.5]) } });
    h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { animationNames: ['k'], newAnimationSettings: { 0: settings() } });
    h.advance(100);
    const merged = Object.assign({}, h.tr(), h.an());
    assert.equal(merged.opacity, 0.5); assert.ok(merged.width > 0);
  });
  test('animated style values are what missing keyframes fall back to', () => {
    const h = setup();
    h.animated.set(1, { opacity: 0.3 });
    h.api.setViewStyle(1, { opacity: 0.9 });
    h.api.registerCSSKeyframes('k', 'View', { propKeyframes: { opacity: kf([1, 1]) } });
    h.api.applyCSSAnimations({ reactTag: 1 }, 'View', { animationNames: ['k'], newAnimationSettings: { 0: settings() } });
    h.advance(FRAME);
    close(h.an().opacity, 0.3 + 0.7 * (FRAME / 1000), 1e-9); // the animated value wins over the static style
  });
});
