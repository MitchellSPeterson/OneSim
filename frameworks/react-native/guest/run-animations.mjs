// React Native animations on the session clock (issue #201): node frameworks/react-native/guest/run-animations.mjs [port=8241]
// Boots examples/expo-gestures' `animations.js` entry with a manual clock (as `--wait` drives it) and reads exact
// mid-animation values from the tree: Reanimated withTiming / withSpring / withDecay / withRepeat / withSequence /
// withDelay, useFrameCallback, the CSS engine's animations and transitions, React Native Animated and
// requestAnimationFrame, all started at once by one press, plus one started from JS when another ends.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
import { onesimBin, root, run, startHost, startMetro, walk } from './lib.mjs';

const port = Number(process.argv[2]) || 8241;
const ok = (m) => console.log('ok:', m);

run(async () => {
  await startMetro(join(root, "examples/expo-gestures"), port);
  const bundle = `http://localhost:${port}/animations.bundle?platform=ios&dev=true&minify=false&lazy=false`;

  // A session started and pressed; `waits` are the --wait steps it then takes. Returns a reader of the tree.
  async function session(waits) {
    const h = startHost({ SIMCORE_BUNDLE_URL: bundle, SIMCORE_HMR: '0', SIMCORE_VIEWPORT: '393x852' }, null, { clock: 'manual' });
    const until = async (pred, what, ms = 120000) => { await h.until(() => h.errors.length || pred(), what, ms); if (h.errors.length) throw new Error(h.errors[0]); };
    const node = (id) => { let r; walk(h.tree, (v) => { if (v.props.testID === id) r = v; }); return r; };
    const tf = (id, key) => (node(id)?.props.transform || []).find((t) => key in t)?.[key];
    await until(() => h.text.includes('Start'), 'first render');
    h.tap('Start');
    await until(() => node('css') && tf('raf', 'translateY') === 0 && tf('frame', 'translateX') === 0, 'animations started (their zero-time first frames)');
    await h.advance(0); // --wait 0: nothing moves, the frame at time 0 is out
    for (const w of waits) await h.advance(w);
    await until(() => true, 'tree');
    const read = () => ({
      time: h.time, timing: tf('timing', 'translateX'), spring: tf('spring', 'translateX'), decay: tf('decay', 'translateX'),
      repeat: tf('repeat', 'rotate'), sequence: tf('sequence', 'translateX'), delay: tf('delay', 'translateX'), chained: tf('chained', 'translateX'),
      frame: tf('frame', 'translateX'), since: tf('frame', 'translateY'), rn: tf('rn', 'translateX'), css: node('css')?.props.opacity,
      width: node('transition')?.props.width, raf: `${tf('raf', 'translateY')}/${tf('raf', 'translateX')}`, phase: h.text.match(/Phase: (idle|second)/)?.[1],
    });
    return { h, read, until };
  }

  // Zero wait: everything at its first frame, time 0.
  {
    const { h, read } = await session([]);
    const v = read();
    assert.equal(v.time, 0);
    assert.deepEqual([v.timing, v.sequence, v.delay, v.rn, v.frame, v.since, v.raf], [0, 0, 0, 0, 0, 0, '0/0'], JSON.stringify(v));
    assert.ok(v.css === 0 || v.css === undefined, `css opacity at 0: ${v.css}`);
    h.kill();
    ok('--wait 0: every animation at its first frame (time 0)');
  }

  // --wait 300, and two waits of 150: exact mid-animation values, identical either way.
  const one = await session([300]), two = await session([150, 150]), again = await session([300]);
  const a = one.read(), b = two.read();
  assert.deepEqual(again.read(), a, 'the same waits give the same frame, every value included');
  again.h.kill();
  // withSpring is a closed form of the time since it started (equal up to rounding). Reanimated's withDecay compounds
  // its velocity on every frame it runs (as on a device, where it depends on the frame rate), so the extra frame at the
  // end of the first wait (150) changes it: it is compared between equal waits above, not here.
  const { spring: sa, decay: da, ...ra } = a, { spring: sb, decay: db, ...rb } = b;
  assert.deepEqual(ra, rb, 'two waits of 150 equal one of 300');
  assert.ok(Math.abs(sa - sb) < 1e-9, `withSpring ${sa} vs ${sb}`);
  assert.ok(da > 0 && db > 0, `withDecay moving: ${da}, ${db}`);
  assert.equal(a.time, 300);
  assert.equal(a.timing, 150, 'withTiming 600 ms linear to 300: 50%');
  assert.equal(a.rn, 150, 'Animated.timing 600 ms linear to 300: 50%');
  assert.equal(a.width, 190, 'CSS transition of width 40 -> 340 over 600 ms: 50%');
  assert.ok(Math.abs(a.css - 0.5) < 1e-9, `CSS animation opacity 0 -> 1 over 600 ms: ${a.css}`);
  assert.equal(a.repeat, '108deg', 'withRepeat(withTiming(360, 1000 ms)): 30% of a turn');
  assert.equal(a.frame, 300, 'useFrameCallback timestamp = session time');
  assert.equal(a.since, 300, 'useFrameCallback timeSinceFirstFrame');
  assert.equal(a.raf, '0/300', 'requestAnimationFrame timestamps');
  // Each leg of a sequence (and a delay) starts on the frame that ends the one before: frames come at 60 Hz
  // (1000/60 ms), so the 200 ms leg ends on frame 12 at exact 200.
  assert.equal(a.sequence, 50, 'withSequence: back leg 100 ms into 200 from 100 to 0');
  assert.equal(a.delay, 50, 'withDelay(200): 100 ms into a 200 ms timing to 100');
  assert.ok(a.spring > 0 && a.spring !== 100, `withSpring moving: ${a.spring}`);
  assert.ok(a.decay > 0, `withDecay moving: ${a.decay}`);
  assert.equal(a.phase, 'idle');
  ok(`--wait 300 = --wait 150 --wait 150: exact values ${JSON.stringify(a)}`);

  // An animation started from JS during the wait (withTiming's callback -> runOnJS -> effect -> withTiming) starts on
  // the frame that ended the first one (600, frame 36) and is exactly 100 ms in at 700.
  await one.h.advance(400);
  const c = one.read();
  assert.equal(c.time, 700);
  assert.equal(c.timing, 300, 'withTiming ended');
  assert.equal(c.rn, 300, 'Animated.timing ended');
  assert.equal(c.width, 340, 'CSS transition ended');
  assert.equal(c.phase, 'second');
  assert.equal(c.chained, 50, 'animation started during the wait: 100 ms into 200 ms');
  ok(`an animation started during a wait runs on the clock from its start: ${c.chained} at 700`);

  // A wait far longer than every finite animation: an endless withRepeat keeps asking for frames, and the wait returns.
  const t0 = Date.now();
  await one.h.advance(5000);
  const d = one.read();
  assert.equal(d.time, 5700);
  assert.deepEqual([d.timing, d.rn, d.width, d.sequence, d.delay, d.chained, d.spring], [300, 300, 340, 0, 100, 100, 100], JSON.stringify(d));
  assert.equal(d.repeat, c.repeat, 'withRepeat(-1) keeps exact 1000 ms period across 5 turns');
  assert.ok(Math.abs(parseFloat(d.repeat) - 252) < 1e-9, `withRepeat(-1) at 5700: ${d.repeat}`);
  assert.equal(d.frame, 5700);
  await one.h.advance(100);
  assert.equal(one.read().repeat, '288deg', 'withRepeat(-1) still turning after 5000 ms wait');
  ok(`--wait 5000 with an endless withRepeat returns (${Date.now() - t0} ms real); finite animations settled`);
  one.h.kill(); two.h.kill();

  // The same through the Rust host and the CLI (`Host::wait`): x of each box (2 pt margin + its translateX), the CSS
  // animation's opacity and the transition's width, after `--click Start --wait ...`.
  const cli = (...waits) => {
    const args = ['expo', '--url', `http://localhost:${port}`, '--click', 'Start', ...waits.flatMap((w) => ['--wait', String(w)]), '--inspect'];
    const r = spawnSync(onesimBin(), args, { env: { ...process.env, SIMCORE_BUNDLE_URL: bundle }, encoding: 'utf8', timeout: 180000 });
    if (r.status !== 0) throw new Error(`onesim ${args.join(' ')}: ${r.stderr.slice(-2000)}`);
    const views = [];
    const visit = (n) => { if (n.kind === 'view' && n.frame.width !== 402 && n.role === 'none') views.push(n); (n.children || []).forEach(visit); };
    visit(JSON.parse(r.stdout));
    const [timing, spring, decay, repeat, sequence, delay, chained, frame, raf, rn, css, transition] = views;
    return { timing: timing.frame.x, spring: spring.frame.x, decay: decay.frame.x, sequence: sequence.frame.x, delay: delay.frame.x,
      chained: chained.frame.x, frame: frame.frame.x, raf: raf.frame.x, rn: rn.frame.x, css: css.opacity, width: transition.frame.width };
  };
  const e = cli(300), f = cli(150, 150);
  const { spring: es, decay: ed, ...re } = e;
  assert.deepEqual(re, { timing: 152, sequence: 52, delay: 52, chained: 2, frame: 302, raf: 302, rn: 152, css: 0.5, width: 190 }, JSON.stringify(e));
  assert.ok(Math.abs(es - (a.spring + 2)) < 1e-9, `cli spring ${es} vs ${a.spring + 2}`);
  assert.ok(Math.abs(ed - (a.decay + 2)) < 1e-9, `cli decay ${ed} vs ${a.decay + 2}`);
  assert.deepEqual({ ...f, decay: undefined, spring: Math.round(f.spring * 1e6) }, { ...e, decay: undefined, spring: Math.round(e.spring * 1e6) }, JSON.stringify(f));
  ok(`onesim expo --click Start --wait 300 (and --wait 150 --wait 150): the same exact values through the host ${JSON.stringify(e)}`);
}, 600000);
