// node --test frameworks/react-native/guest/clock.test.mjs
// The React Native guest's session clock (clock.js): frames, session timers, `schedule` answers.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { createClock, FRAME_MS } = require('./clock.js');

// A clock whose deferred work runs on `flush()` (real time jumps 1 s first, so no zero-time frame is held back) and
// whose `schedule` lines collect in `sent`. `later` work waits for `elapse(ms)` of real time.
function setup(start) {
  const sent = [], deferred = [], timeouts = [], errors = [];
  let real = 0;
  const clock = createClock({
    start, send: (m) => sent.push(m), defer: (f) => deferred.push(f), later: (f, ms) => timeouts.push({ at: real + ms, f }),
    wall: () => real, onError: (e) => errors.push(e),
  });
  const flush = () => { while (deferred.length) deferred.shift()(); };
  const elapse = (ms) => {
    real += ms;
    for (const t of timeouts.filter((t) => t.at <= real)) { timeouts.splice(timeouts.indexOf(t), 1); t.f(); }
    flush();
  };
  return { clock, sent, flush, elapse, errors, last: () => sent[sent.length - 1] };
}
// A linear withTiming-like animation driven by frame callbacks: value at each frame, re-requested until done.
function timing(clock, duration, seen) {
  const start = clock.now();
  const step = (ts) => {
    const p = Math.min(1, (ts - start) / duration);
    seen.push(p);
    if (p < 1) clock.requestFrame(step);
  };
  clock.requestFrame(step);
}

test('a frame requested outside a frame runs once at the current time; frames it requests wait for a tick', () => {
  const { clock, flush, sent } = setup();
  const seen = [];
  timing(clock, 600, seen);
  flush();
  assert.deepEqual(seen, [0], 'first frame at time 0, no spinning');
  flush();
  assert.deepEqual(seen, [0]);
  assert.deepEqual(sent.at(-1), { type: 'schedule', afterMs: FRAME_MS });
});

test('zero-time frames run only what was asked from outside a frame, at most once per frame of real time', () => {
  const { clock, flush, elapse } = setup();
  const a = [], b = [], c = [];
  timing(clock, 600, a);
  flush();
  assert.deepEqual(a, [0]);
  clock.requestFrame((ts) => b.push(ts)); // e.g. a gesture's mapper
  flush();
  assert.deepEqual(b, [], 'held back: a zero-time frame ran less than a frame ago');
  elapse(FRAME_MS);
  assert.deepEqual([a, b], [[0], [0]], 'the mapper ran at the current time; the waiting animation did not run again');
  clock.requestFrame((ts) => c.push(ts)); clock.requestFrame((ts) => c.push(ts));
  elapse(100);
  assert.deepEqual(c, [0, 0], 'one frame for both');
  elapse(1000);
  assert.deepEqual(a, [0], 'nothing spins');
  clock.tick(300);
  assert.equal(a.at(-1), 0.5);
});

test('a tick supersedes a held-back zero-time frame; what the tick sets off gets one at once', () => {
  const { clock, flush, elapse } = setup();
  const seen = [], free = [];
  timing(clock, 600, seen);
  flush();
  clock.requestFrame((ts) => free.push(ts)); // held back (a zero-time frame just ran)
  assert.equal(clock.queued, true);
  clock.tick(FRAME_MS);
  assert.deepEqual([seen, free], [[0, FRAME_MS / 600], [FRAME_MS]], 'the tick ran it');
  assert.equal(clock.queued, false);
  clock.requestFrame((ts) => free.push(ts)); // e.g. requested by JS work the frame set off
  assert.equal(clock.queued, true);
  flush();
  assert.deepEqual(free, [FRAME_MS, FRAME_MS], 'at once, at the tick time');
  elapse(100);
  assert.deepEqual(free, [FRAME_MS, FRAME_MS], 'the superseded one never runs');
});

test('inFrame is true only while frames and session timers run', () => {
  const { clock, flush } = setup();
  const seen = [];
  assert.equal(clock.inFrame, false);
  clock.requestFrame(() => seen.push(clock.inFrame));
  clock.setTimer(() => seen.push(clock.inFrame), 100);
  flush();
  clock.tick(100);
  assert.deepEqual(seen, [true, true]);
  assert.equal(clock.inFrame, false);
});

test('every tick is one frame stamped with its time; exact mid-animation values', () => {
  const { clock, flush } = setup();
  const seen = [];
  timing(clock, 600, seen);
  flush();
  for (let t = FRAME_MS; t < 300; t += FRAME_MS) clock.tick(t);
  clock.tick(300); // the lagging tick at the end of `--wait 300`
  assert.equal(seen.at(-1), 0.5);
  assert.equal(clock.now(), 300);
});

test('zero time: a tick at the same time runs frames without moving the animation', () => {
  const { clock, flush } = setup(100);
  const seen = [];
  timing(clock, 600, seen);
  flush();
  clock.tick(100);
  assert.deepEqual(seen, [0, 0]);
});

test('waits add up: two waits of 150 equal one of 300', () => {
  const run = (waits) => {
    const { clock, flush } = setup();
    const seen = [];
    timing(clock, 600, seen);
    flush();
    let t = 0;
    for (const w of waits) {
      const end = t + w;
      while (t + FRAME_MS < end) clock.tick((t += FRAME_MS));
      clock.tick((t = end));
    }
    return seen.at(-1);
  };
  assert.equal(run([150, 150]), run([300]));
  assert.equal(run([300]), 0.5);
});

test('frames fall on multiples of 1000/60 ms whatever the waits: a tick between them is one more frame', () => {
  const { clock, flush, last } = setup();
  const times = [];
  const loop = (ts) => { times.push(ts); clock.requestFrame(loop); };
  clock.requestFrame(loop);
  flush();
  clock.tick(140); clock.answer();
  assert.ok(Math.abs(last().afterMs - 10) < 1e-9, 'next frame on the 60 Hz grid, at 150');
  clock.tick(150); clock.answer();
  assert.ok(Math.abs(last().afterMs - FRAME_MS) < 1e-9);
  assert.deepEqual(times, [0, 140, 150]);
});

test('a wait longer than the animation: it ends on 1 and the guest stops asking for ticks', () => {
  const { clock, flush, sent } = setup();
  const seen = [];
  timing(clock, 100, seen);
  flush();
  for (let t = FRAME_MS; t <= 1000; t += FRAME_MS) clock.tick(t);
  clock.answer();
  assert.equal(seen.at(-1), 1);
  assert.equal(seen.filter((p) => p === 1).length, 1);
  assert.deepEqual(sent.at(-1), { type: 'schedule' });
});

test('an endless animation keeps asking for a tick 1000/60 ms out (60 Hz cadence without drift)', () => {
  const { clock, flush, last } = setup();
  let frames = 0;
  const loop = () => { frames++; clock.requestFrame(loop); };
  clock.requestFrame(loop);
  flush();
  for (let k = 1; k <= 300; k++) {
    clock.tick(k * FRAME_MS); clock.answer();
    assert.ok(Math.abs(last().afterMs - FRAME_MS) < 1e-6);
  }
  assert.equal(frames, 1 + 300);
});

test('animations started during a wait start at the time of the frame that started them', () => {
  const { clock, flush } = setup();
  const a = [], b = [];
  timing(clock, 300, a);
  flush();
  clock.tick(16); clock.tick(32);
  clock.requestFrame(() => timing(clock, 100, b)); // e.g. withSequence's next step, or a runOnUI from an event
  clock.tick(48);
  clock.tick(98);
  assert.deepEqual(b, [0.5]);
});

test('several animations at once each follow the clock', () => {
  const { clock, flush } = setup();
  const a = [], b = [], c = [];
  timing(clock, 200, a); timing(clock, 400, b); timing(clock, 800, c);
  flush();
  clock.tick(100);
  assert.deepEqual([a.at(-1), b.at(-1), c.at(-1)], [0.5, 0.25, 0.125]);
});

test('session timers run on the first tick at or after their time, earliest first; short ones are the next frame', () => {
  const { clock, flush, sent } = setup();
  const order = [];
  clock.setTimer(() => order.push('b'), 200);
  clock.setTimer(() => order.push('a'), 100);
  const short = clock.setTimer(() => order.push('frame'), 1000 / 60);
  assert.equal(typeof short, 'number');
  flush();
  assert.deepEqual(order, ['frame']);
  assert.deepEqual(sent, [{ type: 'schedule', afterMs: FRAME_MS }], 'unasked: the frame; the later timer waits for an answer');
  clock.tick(FRAME_MS); clock.answer();
  assert.ok(Math.abs(sent.at(-1).afterMs - (100 - FRAME_MS)) < 1e-9, 'answered: the next timer');
  clock.tick(99);
  assert.deepEqual(order, ['frame']);
  clock.tick(250);
  assert.deepEqual(order, ['frame', 'a', 'b']);
});

test('cancelled frames and timers do not run, and the schedule follows', () => {
  const { clock, flush, sent } = setup();
  let ran = 0;
  const f = clock.requestFrame(() => ran++);
  const t = clock.setTimer(() => ran++, 500);
  clock.cancelFrame(f);
  clock.clearTimer(t);
  flush();
  assert.equal(sent.length, 0, 'nothing left to report');
  clock.tick(1000);
  clock.answer();
  assert.equal(ran, 0);
  assert.deepEqual(sent.at(-1), { type: 'schedule' });
});

test('the clock never goes back, ignores a bad time, and keeps running after a throwing callback', () => {
  const { clock, errors } = setup(500);
  clock.tick(100);
  assert.equal(clock.now(), 500);
  clock.tick(NaN);
  assert.equal(clock.now(), 500);
  let ok = false;
  clock.requestFrame(() => { throw new Error('boom'); });
  clock.requestFrame(() => { ok = true; });
  clock.tick(516);
  assert.ok(ok);
  assert.equal(errors.length, 1);
});

test('every tick is answered, also when nothing changed; unasked, only a sooner need is reported', () => {
  const { clock, flush, sent } = setup();
  clock.answer();
  clock.answer();
  assert.equal(sent.length, 2);
  clock.setTimer(() => {}, 2000);
  clock.setTimer(() => {}, 1000);
  flush();
  assert.equal(sent.length, 3, 'one report for both changes');
  assert.deepEqual(sent.at(-1), { type: 'schedule', afterMs: 1000 });
  clock.setTimer(() => {}, 3000);
  flush();
  assert.equal(sent.length, 3, 'a later need waits for the next answer');
  clock.setTimer(() => {}, 500);
  flush();
  assert.deepEqual(sent.at(-1), { type: 'schedule', afterMs: 500 }, 'a sooner one is told at once');
  const f = clock.requestFrame(() => {});
  clock.cancelFrame(f);
  flush();
  assert.equal(sent.length, 4, 'nothing new by the end of the turn');
});

test('a reloaded guest starts from the time the previous one last heard', () => {
  const { clock } = setup(1234.5);
  assert.equal(clock.now(), 1234.5);
  assert.equal(setup(-5).clock.now(), 0);
  assert.equal(setup(undefined).clock.now(), 0);
});

test('ULP-safe 60 Hz host stepping lands on exact 50 ms multiples and hands off 200 ms sequences at 200 ms', () => {
  const stepHost = (waits) => {
    const { clock, flush, last } = setup();
    let val = 0, leg = 1, legStart = 0;
    const loop = () => clock.requestFrame(loop);
    const tickSeq = (ts) => {
      if (leg === 1) {
        const p = Math.min(1, (ts - legStart) / 200);
        val = 100 * p;
        if (p >= 1) { leg = 2; legStart = ts; }
        clock.requestFrame(tickSeq);
      } else {
        const p = Math.min(1, (ts - legStart) / 200);
        val = 100 * (1 - p);
        if (p < 1) clock.requestFrame(tickSeq);
      }
    };
    clock.requestFrame(loop);
    clock.requestFrame(tickSeq);
    flush();
    const seen = [0];
    for (const w of waits) {
      const end = clock.now() + w;
      while (end - clock.now() > 1e-6) {
        const left = end - clock.now();
        let step = Math.min(FRAME_MS, left);
        const after = last()?.afterMs;
        if (after != null && after > 1e-6 && after <= step + 1e-6) step = Math.min(after, left);
        const t = clock.now() + step;
        clock.tick(t); clock.answer();
        seen.push(t);
      }
    }
    return { seen, val, now: clock.now() };
  };
  const one = stepHost([300]);
  const two = stepHost([150, 150]);
  assert.deepEqual(one.seen, two.seen);
  assert.equal(one.val, 50);
  assert.equal(one.now, 300);
  assert.equal(one.seen[12], 200);
  assert.equal(one.seen[15], 250);
  const longRun = stepHost([300, 400, 5000]);
  assert.equal(longRun.seen[36], 600);
  assert.equal(longRun.seen[42], 700);
  assert.equal(longRun.seen.at(-1), 5700);
});
