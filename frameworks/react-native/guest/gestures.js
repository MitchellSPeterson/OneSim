'use strict';
// react-native-gesture-handler (v3): the native side, for the OneSim guest.
//
// On iOS, RNGH attaches UIGestureRecognizers to views and reports their state machine to JS. Here the guest recognizes
// gestures itself from the host's `touch` messages (one finger): every handler on the touched view's ancestor chain
// takes part; the first one to go ACTIVE cancels the others (and RN's own responder, as RNGH's root recognizer does).
// Events go where RNGH's iOS code sends them (RNGestureHandlerManager sendEvent:withActionType:):
//   legacy API (Gesture.*, *GestureHandler): JS callbacks -> device event `onGestureHandlerStateChange`, Reanimated
//     worklets -> the attached view's `onGestureHandlerEvent`/`onGestureHandlerStateChange` (Reanimated useEvent);
//   v3 detectors (RNGestureHandlerDetector, `handlerTags` prop): direct events on the detector, `...Reanimated...` when
//     the config says dispatchesReanimatedEvents;
//   RNGestureHandlerButton views: their own topButtonPressIn/PressOut/Press/LongPress events.
// Recognized: Tap, Pan, LongPress, NativeView (buttons), Fling, Pinch, Rotation, Manual.
// Single pointer today; pinch/rotation track focal point and report scale: 1 / rotation: 0.
const S = { UNDETERMINED: 0, FAILED: 1, BEGAN: 2, CANCELLED: 3, ACTIVE: 4, END: 5 };
const RECOGNIZED = new Set([
  'TapGestureHandler',
  'PanGestureHandler',
  'LongPressGestureHandler',
  'NativeViewGestureHandler',
  'FlingGestureHandler',
  'PinchGestureHandler',
  'RotationGestureHandler',
  'ManualGestureHandler',
]);
const VELOCITY_WINDOW_MS = 80;
const STALE_VELOCITY_MS = 100;
const DIR = { RIGHT: 1, LEFT: 2, UP: 4, DOWN: 8 };
const DETECTOR = 'RNGestureHandlerDetector', BUTTON = 'RNGestureHandlerButton';

const hostFunctions = (o) => { for (const f of Object.values(o)) f.__hostFunction = true; return o; };

module.exports = function createGestures(rt, { node, log, unsupported }) {
  const handlers = new Map(); // handlerTag -> {tag, name, config, view?, action?, simultaneous: Set, waitFor: Set, blocksHandlers: Set}
  const multiTap = new Map(); // handlerTag -> { count, timer, clockTimer, at, x, y }
  const pendingWaiters = new Map(); // targetTag -> Set<pendingPart> waiting across touches on multi-tap failure
  let touch = null; // the touch in progress: {parts, start: {x,y,t}, last, samples, targetTag, captured, vx, vy, wall, clock0}

  const frameOf = (tag) => rt.frames[tag];
  const inside = (tag, x, y) => { const f = frameOf(tag); return !f || (x >= f[0] && y >= f[1] && x <= f[0] + f[2] && y <= f[1] + f[3]); };
  const local = (tag, p) => { const f = frameOf(tag); return f ? [p.x - f[0], p.y - f[1]] : tag === touch.targetTag ? [p.lx, p.ly] : [p.x, p.y]; };

  // ---- event payloads ----
  function data(part) {
    const h = part.h, p = touch.last, [x, y] = local(part.view, p);
    const d = { x, y, absoluteX: p.x, absoluteY: p.y, numberOfPointers: 1, pointerType: 0, pointerInside: inside(part.view, p.x, p.y) };
    if (h.name === 'PanGestureHandler') Object.assign(d, { translationX: p.x - touch.start.x, translationY: p.y - touch.start.y, velocityX: touch.vx, velocityY: touch.vy });
    if (h.name === 'LongPressGestureHandler') d.duration = p.t - touch.start.t;
    if (h.name === 'PinchGestureHandler') Object.assign(d, { scale: 1, focalX: x, focalY: y, velocity: 0 });
    if (h.name === 'RotationGestureHandler') Object.assign(d, { rotation: 0, anchorX: x, anchorY: y, velocity: 0 });
    return d;
  }
  function send(part, state, oldState, snapshot) {
    const cur = snapshot || touch;
    if (!cur) return;
    const h = part.h, isState = oldState !== undefined;
    const d = snapshot ? (() => {
      const p = snapshot.last, f = frameOf(part.view);
      const [x, y] = f ? [p.x - f[0], p.y - f[1]] : part.view === snapshot.targetTag ? [p.lx, p.ly] : [p.x, p.y];
      return { x, y, absoluteX: p.x, absoluteY: p.y, numberOfPointers: 1, pointerType: 0, pointerInside: inside(part.view, p.x, p.y) };
    })() : data(part);
    const base = { handlerTag: h.tag, state };
    if (isState) base.oldState = oldState;
    if (part.detector != null) { // v3 detector: direct events, handler data nested
      const det = rt.nodes.get(part.detector), re = h.config.dispatchesReanimatedEvents ? 'Reanimated' : '';
      const type = `topGestureHandler${re}${isState ? 'StateChange' : 'Event'}`, ev = { ...base, handlerData: d, target: part.detector };
      if (re) rt.worklets.onEvent(part.detector, type, ev); else if (det) rt.dispatch(det, type, ev, isState ? 2 : 8);
    } else if (h.action === 1) rt.worklets.onEvent(h.view, isState ? 'topGestureHandlerStateChange' : 'topGestureHandlerEvent', { ...d, ...base, target: h.view });
    else rt.emit('onGestureHandlerStateChange', { ...d, ...base, target: h.view }); // iOS sends updates under this name too
  }
  const dropMultiTap = (tag) => {
    const mt = multiTap.get(tag);
    if (!mt) return;
    node.clearTimeout(mt.timer);
    rt.clock?.clearTimer?.(mt.clockTimer);
    multiTap.delete(tag);
  };
  const clearMultiTap = (tag) => {
    dropMultiTap(tag);
    failCrossTouchWaiters(tag);
  };
  function failCrossTouchWaiters(tag) {
    const waiters = pendingWaiters.get(tag);
    if (!waiters) return;
    pendingWaiters.delete(tag);
    for (const w of waiters) {
      w.blockedBy.delete(tag);
      if (w.blockedBy.size === 0 && !w.settled) {
        w.settled = true;
        send(w.part, S.ACTIVE, S.BEGAN, w.snapshot);
        w.part.state = S.END;
        send(w.part, S.END, S.ACTIVE, w.snapshot);
      }
    }
  }
  function winCrossTouchWaiters(tag) {
    const waiters = pendingWaiters.get(tag);
    if (!waiters) return;
    pendingWaiters.delete(tag);
    for (const w of waiters) {
      if (!w.settled) {
        w.settled = true;
        w.part.state = S.FAILED;
        send(w.part, S.FAILED, S.BEGAN, w.snapshot);
      }
    }
  }
  function go(part, state) {
    const old = part.state;
    if (old === state) return;
    part.state = state;
    send(part, state, old);
    if (state === S.ACTIVE && !part.native) {
      activated(part);
      if (part.h) winCrossTouchWaiters(part.h.tag);
    }
    if (state === S.ACTIVE || state === S.FAILED || state === S.CANCELLED || state === S.END) {
      node.clearTimeout(part.timer);
      rt.clock?.clearTimer?.(part.clockTimer);
    }
    resolveWaiting();
  }
  const live = (part) => part.state === S.BEGAN || part.state === S.ACTIVE;
  const together = (a, b) => a.h && b.h && (a.h.simultaneous.has(b.h.tag) || b.h.simultaneous.has(a.h.tag));
  const mustWait = (a, b) => a.h && b.h && !together(a, b) && (a.h.waitFor.has(b.h.tag) || b.h.blocksHandlers.has(a.h.tag));
  function resolveWaiting() {
    if (!touch) return;
    for (const w of [...touch.parts]) {
      if (!w.waitingActivation || w.state !== S.BEGAN) continue;
      const blockerActive = touch.parts.some((p) => p !== w && mustWait(w, p) && (p.state === S.ACTIVE || (p.state === S.END && !p.native && p.h?.name === 'TapGestureHandler')));
      if (blockerActive) { w.waitingActivation = false; go(w, S.FAILED); continue; }
      const stillPending = touch.parts.some((p) => p !== w && mustWait(w, p) && (p.state === S.BEGAN || (p.h?.name === 'TapGestureHandler' && multiTap.has(p.h.tag))));
      if (!stillPending) {
        w.waitingActivation = false;
        activate(w);
        if (w.state === S.ACTIVE && w.endPending) { w.endPending = false; go(w, S.END); }
      }
    }
  }
  // A recognizer won: cancel the rest (buttons and native views included) and RN's JS responder.
  function activated(winner) {
    for (const p of touch.parts) if (p !== winner && !together(p, winner)) cancel(p);
    if (!touch.captured) {
      touch.captured = true;
      const n = rt.nodes.get(touch.targetTag), t = touch.last;
      if (n) rt.dispatch(n, 'topTouchCancel', { touches: [], changedTouches: [{ identifier: 0, target: touch.targetTag, pageX: t.x, pageY: t.y, locationX: t.lx, locationY: t.ly, timestamp: t.t }], target: touch.targetTag, identifier: 0, pageX: t.x, pageY: t.y, timestamp: t.t }, 2);
    }
  }
  function cancel(p) {
    if (p.button != null) return button(p, 'cancel');
    if (live(p)) go(p, p.state === S.ACTIVE ? S.CANCELLED : S.FAILED);
  }
  // May `part` activate now? Not while another (non-native, non-simultaneous) recognizer holds the touch, or a waiter blocks it.
  const free = (part) => !touch.parts.some((p) => p !== part && p.h && !p.native && p.state === S.ACTIVE && !together(p, part));
  const activate = (part) => {
    if (!free(part)) return go(part, S.FAILED);
    const activeBlocker = touch.parts.some((p) => p !== part && mustWait(part, p) && p.state === S.ACTIVE);
    if (activeBlocker) return go(part, S.FAILED);
    const beganBlocker = touch.parts.some((p) => p !== part && mustWait(part, p) && (p.state === S.BEGAN || multiTap.has(p.h?.tag)));
    if (beganBlocker) { part.waitingActivation = true; return; }
    part.waitingActivation = false;
    go(part, S.ACTIVE);
  };

  // ---- RNGestureHandlerButton (UIControl-like) ----
  function button(p, what) {
    const n = rt.nodes.get(p.button);
    if (!n || p.done) return;
    const t = touch.last, [x, y] = local(p.button, t);
    const ev = (type) => rt.dispatch(rt.nodes.get(p.button) || n, type, { pointerInside: inside(p.button, t.x, t.y), x, y, absoluteX: t.x, absoluteY: t.y, numberOfPointers: 1, pointerType: 0, target: p.button }, 2);
    if (what === 'start') {
      ev('topButtonPressIn');
      if (n.props.hasLongPressHandler) p.timer = node.setTimeout(rt.guard(() => { if (!p.done && touch && touch.parts.includes(p)) { p.long = true; ev('topButtonLongPress'); } }), n.props.longPressDuration ?? 500);
      return;
    }
    p.done = true;
    node.clearTimeout(p.timer);
    ev('topButtonPressOut');
    if (what === 'end' && !p.long && inside(p.button, t.x, t.y)) ev('topButtonPress');
    ev('topButtonInteractionFinished');
  }

  // ---- per-kind recognition ----
  function begin(p) {
    const c = p.h.config;
    go(p, S.BEGAN);
    if (p.h.name === 'NativeViewGestureHandler') go(p, S.ACTIVE);
    else if (p.h.name === 'LongPressGestureHandler') {
      const ms = Math.max(0, c.minDurationMs ?? 500);
      const fire = () => {
        if (!touch || p.state !== S.BEGAN) return;
        const dtClock = rt.clock?.now ? rt.clock.now() - touch.clock0 : 0;
        const dtElapsed = Math.max(dtClock, Date.now() - touch.wall);
        touch.last = { ...touch.last, t: touch.start.t + Math.max(ms, dtElapsed) };
        activate(p);
      };
      p.timer = node.setTimeout(rt.guard(fire), ms);
      if (rt.clock?.setTimer) p.clockTimer = rt.clock.setTimer(rt.guard(fire), ms);
    }
  }
  function flingMatched(c, t) {
    const dir = c.direction ?? DIR.RIGHT;
    const dx = t.x - touch.start.x, dy = t.y - touch.start.y;
    return ((dir & DIR.RIGHT) && (dx >= 32 || (dx >= 12 && touch.vx >= 300)))
      || ((dir & DIR.LEFT) && (dx <= -32 || (dx <= -12 && touch.vx <= -300)))
      || ((dir & DIR.UP) && (dy <= -32 || (dy <= -12 && touch.vy <= -300)))
      || ((dir & DIR.DOWN) && (dy >= 32 || (dy >= 12 && touch.vy >= 300)));
  }
  function move(p) {
    if (!live(p)) return;
    const c = p.h.config, t = touch.last, dx = t.x - touch.start.x, dy = t.y - touch.start.y, dist = Math.hypot(dx, dy);
    switch (p.h.name) {
      case 'TapGestureHandler':
        if ((c.maxDist != null && dist > c.maxDist) || (c.maxDeltaX != null && Math.abs(dx) > c.maxDeltaX) || (c.maxDeltaY != null && Math.abs(dy) > c.maxDeltaY)
          || (c.shouldCancelWhenOutside !== false && !inside(p.view, t.x, t.y))) {
          multiTap.delete(p.h.tag);
          go(p, S.FAILED);
        }
        break;
      case 'LongPressGestureHandler':
        if (p.state === S.BEGAN) {
          if (dist > (c.maxDist ?? 10)) go(p, S.FAILED);
          else if (t.t - touch.start.t >= (c.minDurationMs ?? 500)) activate(p);
        } else if (p.state === S.ACTIVE) send(p, S.ACTIVE);
        break;
      case 'PanGestureHandler': {
        if (p.state === S.ACTIVE) return send(p, S.ACTIVE);
        const over = (v, lo, hi) => (lo != null && v < lo) || (hi != null && v > hi);
        if (over(dx, c.failOffsetXStart, c.failOffsetXEnd) || over(dy, c.failOffsetYStart, c.failOffsetYEnd)) return go(p, S.FAILED);
        const offsets = ['activeOffsetXStart', 'activeOffsetXEnd', 'activeOffsetYStart', 'activeOffsetYEnd'].some((k) => c[k] != null);
        if (over(dx, c.activeOffsetXStart, c.activeOffsetXEnd) || over(dy, c.activeOffsetYStart, c.activeOffsetYEnd) || dist >= (c.minDist ?? (offsets ? Infinity : 10))) {
          activate(p);
          if (p.state === S.ACTIVE) send(p, S.ACTIVE);
        }
        break;
      }
      case 'FlingGestureHandler':
        if (p.state === S.BEGAN && flingMatched(c, t)) {
          activate(p);
          if (p.state === S.ACTIVE) go(p, S.END);
        }
        break;
      case 'NativeViewGestureHandler':
      case 'PinchGestureHandler':
      case 'RotationGestureHandler':
      case 'ManualGestureHandler':
        break;
    }
  }
  function end(p, cancelled) {
    if (p.button != null) return button(p, cancelled ? 'cancel' : 'end');
    if (!live(p)) return;
    if (cancelled) { if (p.h?.name === 'TapGestureHandler') clearMultiTap(p.h.tag); return go(p, p.state === S.ACTIVE ? S.CANCELLED : S.FAILED); }
    const c = p.h.config;
    if (p.h.name === 'TapGestureHandler' && p.state === S.BEGAN) {
      if (touch.last.t - touch.start.t > (c.maxDurationMs ?? 500)) { clearMultiTap(p.h.tag); return go(p, S.FAILED); }
      const needed = c.numberOfTaps ?? 1;
      if (needed > 1) {
        const prev = multiTap.get(p.h.tag);
        const sameSpot = prev && touch.last.t - prev.at <= (c.maxDelayMs ?? 500) && Math.hypot(touch.last.x - prev.x, touch.last.y - prev.y) < 45;
        const count = sameSpot ? prev.count + 1 : 1;
        dropMultiTap(p.h.tag);
        if (count < needed) {
          const delay = Math.max(0, c.maxDelayMs ?? 500);
          const expire = () => clearMultiTap(p.h.tag);
          multiTap.set(p.h.tag, {
            count, at: touch.last.t, x: touch.last.x, y: touch.last.y,
            timer: node.setTimeout(rt.guard(expire), delay),
            clockTimer: rt.clock?.setTimer ? rt.clock.setTimer(rt.guard(expire), delay) : null,
          });
          return go(p, S.FAILED);
        }
      }
      activate(p);
      if (p.waitingActivation) { p.endPending = true; return; }
    }
    if (p.h.name === 'LongPressGestureHandler' && p.state === S.BEGAN) {
      const dist = Math.hypot(touch.last.x - touch.start.x, touch.last.y - touch.start.y);
      if (dist <= (c.maxDist ?? 10) && touch.last.t - touch.start.t >= (c.minDurationMs ?? 500)) activate(p);
    }
    if (p.h.name === 'FlingGestureHandler' && p.state === S.BEGAN && flingMatched(c, touch.last)) activate(p);
    if (p.waitingActivation) { p.endPending = true; return; }
    go(p, p.state === S.ACTIVE ? S.END : S.FAILED);
  }
  function queueCrossTouchWaiters(cur) {
    for (const p of cur.parts) {
      if (!p.waitingActivation || !p.endPending || p.state !== S.BEGAN) continue;
      const multiBlockers = cur.parts.filter((o) => o !== p && mustWait(p, o) && multiTap.has(o.h?.tag));
      if (!multiBlockers.length) continue;
      const waiter = { part: p, blockedBy: new Set(multiBlockers.map((b) => b.h.tag)), settled: false, snapshot: { last: cur.last, targetTag: cur.targetTag } };
      for (const b of multiBlockers) {
        if (!pendingWaiters.has(b.h.tag)) pendingWaiters.set(b.h.tag, new Set());
        pendingWaiters.get(b.h.tag).add(waiter);
      }
      p.waitingActivation = false;
    }
  }

  // Handlers that take part in a touch on `tag`: the view's ancestor chain, deepest first.
  function participants(tag) {
    const parts = [], seen = new Set();
    for (let t = tag, prev = tag; t != null && rt.nodes.has(t); prev = t, t = rt.parents.get(t)) {
      const n = rt.nodes.get(t);
      if (n.viewName === BUTTON && n.props.enabled !== false) parts.push({ button: t });
      if (n.viewName === DETECTOR) for (const ht of n.props.handlerTags || []) { const h = handlers.get(ht); if (h && !seen.has(h.tag)) { seen.add(h.tag); parts.push({ h, view: prev, detector: t }); } }
      for (const h of handlers.values()) if (h.view === t && !seen.has(h.tag)) { seen.add(h.tag); parts.push({ h, view: t }); }
      if (t === 1) break;
    }
    return parts.filter((p) => !p.h || (p.h.config.enabled !== false && RECOGNIZED.has(p.h.name))).map((p) => Object.assign(p, { state: S.UNDETERMINED, native: p.h && p.h.name === 'NativeViewGestureHandler' }));
  }

  return {
    // Whether a recognizer won the touch in progress (it then never reaches RN's responder or a scroll view).
    captured: () => !!(touch && touch.captured),
    // Whether any ACTIVE handler on this touch declares simultaneous relations.
    simultaneous: () => !!(touch && touch.parts.some((p) => p.state === S.ACTIVE && p.h && (p.h.simultaneous.size > 0 || touch.parts.some((q) => q !== p && q.h && together(q, p))))),
    // Reanimated `_setGestureState(handlerTag, state)`: drives ManualGestureHandler / active recognizers from UI worklets.
    setState(tag, state) {
      if (!touch) return;
      const p = touch.parts.find((x) => x.h && x.h.tag === tag);
      if (!p) return;
      if (state === S.ACTIVE) activate(p);
      else go(p, state);
      rt.scheduleEmit();
    },
    // Host `touch` (before RN sees it). Returns true when a gesture owns the touch (RN's responder was cancelled).
    onTouch(m) {
      const fallbackTs = touch ? touch.last.t : Date.now();
      const t = { x: m.x, y: m.y, lx: m.lx ?? 0, ly: m.ly ?? 0, t: Number.isFinite(m.timestamp) ? m.timestamp : fallbackTs };
      if (m.phase === 'start') {
        if (touch) touch.parts.forEach((p) => end(p, true));
        touch = {
          parts: participants(m.tag), start: t, last: t, samples: [t], targetTag: m.tag, captured: false,
          vx: 0, vy: 0, wall: Date.now(), clock0: rt.clock?.now ? rt.clock.now() : 0,
        };
        if (!touch.parts.length) { touch = null; return false; }
        for (const p of touch.parts) { if (p.button != null) button(p, 'start'); else begin(p); }
        return touch && touch.captured;
      }
      if (!touch) return false;
      const prev = touch.last;
      if (t.t - prev.t > STALE_VELOCITY_MS && t.x === prev.x && t.y === prev.y) {
        touch.vx = 0; touch.vy = 0;
        touch.samples = [t];
      } else {
        const lastSample = touch.samples[touch.samples.length - 1];
        if (!lastSample || t.t > lastSample.t || t.x !== lastSample.x || t.y !== lastSample.y) touch.samples.push(t);
        while (touch.samples.length > 2 && t.t - touch.samples[0].t > VELOCITY_WINDOW_MS) touch.samples.shift();
        const first = touch.samples[0], dt = t.t - first.t;
        if (dt > 0) { touch.vx = ((t.x - first.x) / dt) * 1000; touch.vy = ((t.y - first.y) / dt) * 1000; }
      }
      touch.last = t;
      const cur = touch;
      if (m.phase === 'move') cur.parts.forEach(move);
      else {
        cur.parts.forEach((p) => end(p, m.phase === 'cancel'));
        if (m.phase !== 'cancel') queueCrossTouchWaiters(cur);
        touch = null;
      }
      return cur.captured;
    },
    // Methods are JSI host functions to react-native-worklets: NativeProxy.updateGestureHandlerConfig calls one from a worklet.
    module: hostFunctions({
      createGestureHandler(name, tag, config) {
        if (!RECOGNIZED.has(name)) unsupported('RNGestureHandlerModule', `${name} (never activates)`, 'react-native-gesture-handler');
        handlers.set(tag, { tag, name, config: { ...config }, simultaneous: new Set(), waitFor: new Set(), blocksHandlers: new Set() });
      },
      attachGestureHandler(tag, view, action) { const h = handlers.get(tag); if (h) Object.assign(h, { view, action }); },
      setGestureHandlerConfig(tag, config) { const h = handlers.get(tag); if (h) h.config = { ...config }; },
      updateGestureHandlerConfig(tag, config) { const h = handlers.get(tag); if (h) Object.assign(h.config, config); },
      configureRelations(tag, rel) {
        const h = handlers.get(tag);
        if (!h) return;
        h.simultaneous = new Set(rel && rel.simultaneousHandlers || []);
        h.waitFor = new Set(rel && (rel.waitHandlers || rel.waitFor) || []);
        h.blocksHandlers = new Set(rel && rel.blocksHandlers || []);
      },
      dropGestureHandler(tag) { handlers.delete(tag); clearMultiTap(tag); },
      flushOperations() {},
      installUIRuntimeBindings: () => true,
    }),
  };
};
