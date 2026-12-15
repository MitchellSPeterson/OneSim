'use strict';
// The session clock of a React Native guest (docs/protocol.md §P, "Session clock: React Native guests"). Time moves
// only when the host sends `tick` (`--wait`, live viewers, an input after the clock moved); every tick is one display
// frame at that time. Animation time comes from here: frame callbacks (`requestAnimationFrame` of both realms,
// Reanimated's display link), their timestamps, `_getAnimationTimestamp`, the UI realm's `performance.now`, React
// Native Animated's animation time and the CSS engine's frames, delays and durations. JS timers (`setTimeout`,
// `setInterval`, `setImmediate`) and the React Native realm's `performance.now` / `Date.now` stay on the wall clock, as
// Foundation timers do for a SwiftUI guest: they are not animation time, and React's scheduler and app logic need them
// to keep running between ticks.
//
// A frame requested outside any frame (an event, a JS timer, a commit) still runs soon, at the current time, as the
// next vsync would on a device but without time passing: a gesture's mapper or an animation's first frame shows up
// without waiting for a tick. These zero-time frames run only what was requested from outside a frame, at most once per
// 1000/60 ms (one frame) of real time (at once after a tick). Frames requested by a frame wait for the next tick, so animations advance
// only with the clock and nothing spins.
//
// After a tick the guest answers with `schedule` (the next tick it needs, relative to the tick's time, or none).
// Outside a tick it sends one only when it needs a tick sooner than it last said (an animation starts while idle): a
// later or no tick waits for the next answer, so few lines arrive unasked, where they could be taken for the answer
// to a tick in flight.

// Frames fall on multiples of 1000/60 ms of session time (the host's 60 Hz display slice), so how a span is split
// into waits does not move them; a tick between them (the end of a wait, an input) is one more frame.
const FRAME_MS = 1000 / 60;
// A session timer this short is the next frame (the CSS engine asks for 1000/60 ms): display-linked.
const NEXT_FRAME_MS = 1000 / 60 + 1e-6;

// `defer(fn)` runs fn on a later turn, `later(fn, ms)` after ms of real time, `wall()` reads real time in ms.
function createClock({ start = 0, send, defer, later, wall, guard = (f) => f, onError = () => {} } = {}) {
  let now = Number.isFinite(start) && start > 0 ? start : 0;
  let seq = 0, inFrame = false, reportedAt = Infinity, reportQueued = false;
  let freeQueued = false, freeGen = 0, lastFree = -Infinity;
  let frames = new Map(); // id -> callback(timestamp): requested by a frame, run on the next tick
  let fresh = new Map(); // ... requested outside a frame: run by a zero-time frame (or a tick, whichever comes first)
  const timers = new Map(); // id -> { at, fn }, run on the first tick at or after `at`
  const run = (fn, ...a) => { try { fn(...a); } catch (e) { onError(e); } };

  // The next tick this guest needs, in ms after `now` (undefined = none).
  function due() {
    let at = frames.size || fresh.size ? ((Math.floor(now / FRAME_MS + 1e-6) + 1) * 1000) / 60 : Infinity;
    for (const t of timers.values()) at = Math.min(at, t.at);
    return at === Infinity ? undefined : Math.max(0, at - now);
  }
  function report(answer) {
    const after = due(), at = after === undefined ? Infinity : now + after;
    if (!answer && !(at < reportedAt - 1e-6)) return;
    reportedAt = at;
    send(after === undefined ? { type: 'schedule' } : { type: 'schedule', afterMs: after });
  }
  // A change outside a frame: tell the host once this turn is over if it needs to hear now.
  function changed() {
    if (inFrame || reportQueued) return;
    reportQueued = true;
    defer(guard(() => { reportQueued = false; report(false); }));
  }
  // Run `batch` as one frame at the current time; what it requests waits for the next tick.
  function runFrames(batch) {
    inFrame = true;
    try { for (const cb of batch.values()) run(cb, now); } finally { inFrame = false; }
    return batch.size > 0;
  }
  // A zero-time frame for what was requested from outside a frame, soon.
  function freeFrame() {
    if (freeQueued) return;
    freeQueued = true;
    const gen = freeGen;
    const go = guard(() => {
      if (gen !== freeGen) return; // a tick ran them first
      freeQueued = false;
      lastFree = wall();
      const batch = fresh;
      fresh = new Map();
      runFrames(batch);
      report(false);
    });
    const wait = lastFree + FRAME_MS - wall();
    if (wait > 0) later(go, wait); else defer(go);
  }

  return {
    FRAME_MS,
    now: () => now,
    get inFrame() { return inFrame; },
    get queued() { return freeQueued; }, // a zero-time frame is on its way
    get pending() { return { frames: frames.size + fresh.size, timers: timers.size }; },
    requestFrame(cb) {
      const id = ++seq;
      if (inFrame) frames.set(id, cb);
      else { fresh.set(id, cb); freeFrame(); }
      changed();
      return id;
    },
    cancelFrame(id) { if (frames.delete(id) || fresh.delete(id)) changed(); },
    // A timer on the session clock (CSS delays and durations); one at most a frame long is the next frame.
    setTimer(fn, ms) {
      if (!(ms > NEXT_FRAME_MS)) return this.requestFrame(() => fn());
      const id = ++seq;
      timers.set(id, { at: now + ms, fn });
      changed();
      return id;
    },
    clearTimer(id) { if (frames.delete(id) || fresh.delete(id) || timers.delete(id)) changed(); },
    // The host's `tick`: move to `time` (never back), run due timers (earliest first), then every frame callback
    // requested before this tick, with `time` as its timestamp. Returns whether anything ran. Then call `answer` once
    // what ran has been emitted.
    tick(time) {
      if (Number.isFinite(time) && time > now) now = time;
      // This frame runs what a queued zero-time frame would have; what it sets off may have its own at once.
      freeGen++;
      freeQueued = false;
      lastFree = -Infinity;
      let ran = false;
      for (;;) {
        let next = null;
        for (const [id, t] of timers) if (t.at <= now + 1e-6 && (!next || t.at < next[1].at)) next = [id, t];
        if (!next) break;
        timers.delete(next[0]);
        ran = true;
        inFrame = true;
        try { run(next[1].fn); } finally { inFrame = false; }
      }
      const batch = new Map([...fresh, ...frames]);
      fresh = new Map();
      frames = new Map();
      return runFrames(batch) || ran;
    },
    // The answer to a tick (and a new guest instance's first word): always a `schedule` line.
    answer() { report(true); },
  };
}

module.exports = { createClock, FRAME_MS };
