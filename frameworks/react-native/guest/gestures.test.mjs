// node --test frameworks/react-native/guest/gestures.test.mjs
// RN gesture recognizer + worklets UI-runtime unit tests: velocity window, relations, multi-tap,
// dual-clock long press, fling/pinch/rotation/manual, simultaneous, _measure, keyboard, layout batches.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const createGestures = require('./gestures.js');
const createWorklets = require('./worklets.js');
const { createClock } = require('./clock.js');

function setupGestures() {
  const sent = [], wallTimers = new Map();
  let seq = 0;
  const clock = createClock({
    start: 0,
    send: () => {},
    defer: (f) => queueMicrotask(f),
    later: (f) => queueMicrotask(f),
    wall: () => 0,
  });
  const node = {
    setTimeout(fn, ms) { const id = ++seq; wallTimers.set(id, { fn, ms }); return id; },
    clearTimeout(id) { wallTimers.delete(id); },
    performance: { now: () => 0 },
  };
  const nodes = new Map([
    [1, { reactTag: 1, viewName: 'RootView', props: {}, children: [] }],
    [10, { reactTag: 10, viewName: 'RCTView', props: {}, children: [] }],
    [11, { reactTag: 11, viewName: 'RCTView', props: {}, children: [] }],
  ]);
  const parents = new Map([[10, 1], [11, 10]]);
  const rt = {
    clock,
    nodes,
    parents,
    frames: { 1: [0, 0, 402, 874], 10: [20, 100, 300, 200], 11: [40, 140, 100, 50] },
    window: { width: 402, height: 874 },
    guard: (f) => f,
    emit(name, data) { sent.push({ name, ...data }); },
    dispatch(n, type, ev) { sent.push({ name: type, node: n.reactTag, ...ev }); },
    scheduleEmit() {},
  };
  const gestures = createGestures(rt, { node, log: () => {}, unsupported: (m, what) => { throw new Error(`${m}: ${what}`); } });
  return { rt, clock, gestures, sent, wallTimers };
}

test('pan preserves 80ms sliding window velocity on same-ts end and resets when stationary > 100ms', () => {
  const { gestures, sent } = setupGestures();
  const m = gestures.module;
  m.createGestureHandler('PanGestureHandler', 1, { minDist: 5 });
  m.attachGestureHandler(1, 11, 0);
  gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 1000 });
  gestures.onTouch({ phase: 'move', tag: 11, x: 60, y: 150, timestamp: 1020 });
  gestures.onTouch({ phase: 'move', tag: 11, x: 100, y: 150, timestamp: 1060 });
  gestures.onTouch({ phase: 'end', tag: 11, x: 100, y: 150, timestamp: 1060 });
  const endEv = sent.findLast((e) => e.state === 5);
  assert.ok(endEv && Math.abs(endEv.velocityX - (50 / 0.06)) < 1, `expected sliding vx ~833, got ${endEv?.velocityX}`);

  sent.length = 0;
  gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 2000 });
  gestures.onTouch({ phase: 'move', tag: 11, x: 90, y: 150, timestamp: 2040 });
  gestures.onTouch({ phase: 'end', tag: 11, x: 90, y: 150, timestamp: 2200 });
  const staleEv = sent.findLast((e) => e.state === 5);
  assert.equal(staleEv.velocityX, 0);
});

test('multi-tap waitFor succeeds only after maxDelayMs expiry and suppresses when second tap wins', () => {
  for (const order of ['single-child-double-parent', 'double-child-single-parent']) {
    const { gestures, clock, sent } = setupGestures();
    const m = gestures.module;
    m.createGestureHandler('TapGestureHandler', 1, { numberOfTaps: 1 });
    m.createGestureHandler('TapGestureHandler', 2, { numberOfTaps: 2, maxDelayMs: 300 });
    m.attachGestureHandler(1, order.startsWith('single') ? 11 : 10, 0);
    m.attachGestureHandler(2, order.startsWith('single') ? 10 : 11, 0);
    m.configureRelations(1, { waitHandlers: [2] });

    // Single tap followed by timer expiry -> single tap fires END
    gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 10 });
    gestures.onTouch({ phase: 'end', tag: 11, x: 50, y: 150, timestamp: 40 });
    assert.equal(sent.some((e) => e.handlerTag === 1 && e.state === 5), false, `${order}: waited for double tap`);
    clock.tick(350);
    assert.equal(sent.some((e) => e.handlerTag === 1 && e.state === 5), true, `${order}: single tap fired after expiry`);

    // Double tap within maxDelayMs -> double wins, single fails
    sent.length = 0;
    gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 500 });
    gestures.onTouch({ phase: 'end', tag: 11, x: 50, y: 150, timestamp: 520 });
    gestures.onTouch({ phase: 'start', tag: 11, x: 52, y: 151, timestamp: 600 });
    gestures.onTouch({ phase: 'end', tag: 11, x: 52, y: 151, timestamp: 620 });
    assert.equal(sent.some((e) => e.handlerTag === 2 && e.state === 5), true, `${order}: double tap succeeded`);
    assert.equal(sent.some((e) => e.handlerTag === 1 && e.state === 5), false, `${order}: single tap suppressed`);
  }
});

test('waitFor blocks pan until long press fails and cancels on long press activation', () => {
  const { gestures, clock, sent } = setupGestures();
  const m = gestures.module;
  m.createGestureHandler('PanGestureHandler', 1, { minDist: 5 });
  m.createGestureHandler('LongPressGestureHandler', 2, { minDurationMs: 400, maxDist: 10 });
  m.attachGestureHandler(1, 11, 0);
  m.attachGestureHandler(2, 11, 0);
  m.configureRelations(1, { waitHandlers: [2] });

  // Move past maxDist 10 -> long press fails -> pan immediately activates
  gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 0 });
  gestures.onTouch({ phase: 'move', tag: 11, x: 65, y: 150, timestamp: 16 });
  assert.equal(sent.some((e) => e.handlerTag === 2 && e.state === 1), true);
  assert.equal(sent.some((e) => e.handlerTag === 1 && e.state === 4), true);
  gestures.onTouch({ phase: 'end', tag: 11, x: 65, y: 150, timestamp: 32 });

  // Hold statically past 400ms on session clock -> long press activates deterministically!
  sent.length = 0;
  gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 100 });
  clock.tick(200);
  assert.equal(sent.some((e) => e.handlerTag === 2 && e.state === 4), false);
  clock.tick(400);
  const lp = sent.find((e) => e.handlerTag === 2 && e.state === 4);
  assert.ok(lp && lp.duration >= 400);
});

test('fling, manual _setGestureState, simultaneous, pinch, and rotation do not error', () => {
  const { gestures, sent } = setupGestures();
  const m = gestures.module;
  m.createGestureHandler('FlingGestureHandler', 1, { direction: 1 }); // RIGHT
  m.createGestureHandler('ManualGestureHandler', 2, {});
  m.createGestureHandler('PinchGestureHandler', 3, {});
  m.createGestureHandler('RotationGestureHandler', 4, {});
  m.attachGestureHandler(1, 11, 0);
  m.attachGestureHandler(2, 10, 0);
  m.configureRelations(1, { simultaneousHandlers: [2] });
  m.configureRelations(2, { simultaneousHandlers: [1] });

  gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 0 });
  gestures.setState(2, 4); // Manual becomes ACTIVE simultaneously
  assert.equal(gestures.simultaneous(), true);
  gestures.onTouch({ phase: 'move', tag: 11, x: 95, y: 150, timestamp: 32 });
  assert.equal(sent.some((e) => e.handlerTag === 1 && e.state === 5), true);
  gestures.onTouch({ phase: 'end', tag: 11, x: 95, y: 150, timestamp: 48 });

  sent.length = 0;
  m.attachGestureHandler(3, 11, 0);
  m.attachGestureHandler(4, 11, 0);
  gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 100 });
  assert.ok(sent.some((e) => e.handlerTag === 3 && e.scale === 1));
  assert.ok(sent.some((e) => e.handlerTag === 4 && e.rotation === 0));
});

test('worklets: relative _measure, keyboard animation, entering/exiting/layout batching', () => {
  const clock = createClock({
    start: 0,
    send: () => {},
    defer: (f) => queueMicrotask(f),
    later: (f) => queueMicrotask(f),
    wall: () => 0,
  });
  const nodes = new Map([
    [1, { reactTag: 1, viewName: 'RootView', props: {}, children: [] }],
    [10, { reactTag: 10, viewName: 'RCTView', props: {}, children: [] }],
    [11, { reactTag: 11, viewName: 'RCTView', props: { nativeID: 'n11' }, children: [] }],
  ]);
  nodes.get(1).children.push(nodes.get(10));
  nodes.get(10).children.push(nodes.get(11));
  const parents = new Map([[10, 1], [11, 10]]);
  let scheduledEmits = 0, manualState = null;
  const rt = {
    nodes,
    parents,
    frames: { 1: [0, 0, 402, 874], 10: [20, 100, 300, 200], 11: [50, 140, 80, 40] },
    window: { width: 402, height: 874 },
    guard: (f) => f,
    scheduleEmit() { scheduledEmits++; },
    command() {},
    gestures: { setState(tag, st) { manualState = [tag, st]; } },
  };
  const node = { setTimeout: () => 1, clearTimeout: () => {}, setImmediate: (f) => queueMicrotask(f), performance: { now: () => 0 } };
  const w = createWorklets(rt, { node, log: () => {}, sendError: (e) => { throw new Error(e); }, unsupported: () => {}, clock });
  globalThis._WORKLETS_VERSION_JS = '1';
  globalThis._REANIMATED_VERSION_JS = '1';
  w.modules.WorkletsModule().installTurboModule();
  w.modules.ReanimatedModule().installTurboModule();

  // Access the UI VM globals via Worklets' official loadUnpackersWithCode + serializable primitives.
  const managersStarts = [];
  const p = globalThis.__workletsModuleProxy;
  p.loadUnpackersWithCode(
    '(function() { globalThis.__valueUnpacker = function(o) { return eval("(" + o.__initData.code + ")"); }; })',
    'test-unpacker',
    null,
  );
  const uiJson = (fnCode) => JSON.parse(p.runOnUISync(p.createSerializableWorklet({
    __workletHash: Math.random(),
    __closure: {},
    __initData: {
      code: `function() { return globalThis._createSerializableString(JSON.stringify((${fnCode})())); }`,
    },
  })));
  uiJson('function() { globalThis.__starts = []; globalThis.LayoutAnimationsManager = { start(tag, type, vals) { globalThis.__starts.push({ tag, type, vals }); } }; return true; }');
  const mRes = uiJson('function() { globalThis._setGestureState(7, 4); return globalThis._measure({ reactTag: 11 }); }');
  assert.deepEqual(manualState, [7, 4]);
  assert.deepEqual(mRes, { x: 30, y: 40, width: 80, height: 40, pageX: 50, pageY: 140 });

  // Keyboard subscription: 250ms curve over clock
  const kbSub = p.createSerializableWorklet({
    __workletHash: 3,
    __closure: {},
    __initData: {
      code: 'function(state, height) { (globalThis.__kb = globalThis.__kb || []).push([state, Math.round(height)]); }',
    },
  });
  const subId = globalThis.__reanimatedModuleProxy.subscribeForKeyboardEvents(kbSub);
  w.onKeyboard(300);
  clock.tick(100);
  clock.tick(250);
  const readKb = uiJson('function() { return globalThis.__kb; }');
  assert.equal(readKb[0][0], 1); // OPENING
  assert.ok(readKb.some(([st, h]) => st === 1 && h > 0 && h < 300), 'mid-keyboard frame interpolated');
  assert.deepEqual(readKb.at(-1), [2, 300]); // OPEN
  globalThis.__reanimatedModuleProxy.unsubscribeFromKeyboardEvents(subId);

  // Batch type 1 (ENTERING matches nativeID only, NOT unrelated reactTag collision),
  // type 2 (EXITING ghost retained until _notifyAboutEnd), type 3 (LAYOUT)
  const cfg = p.createSerializableObject({ duration: 300 });
  globalThis.__reanimatedModuleProxy.configureLayoutAnimationBatch([
    { viewTag: 10, type: 1, config: cfg }, // must NOT match tag 10 without nativeID: "10"
    { viewTag: 'n11', type: 1, config: cfg },
    { viewTag: 11, type: 2, config: cfg },
    { viewTag: 11, type: 3, config: cfg },
  ]);
  w.beforeEmit([nodes.get(10)]);
  assert.deepEqual(uiJson('function() { return globalThis.__starts.map(function(s) { return [s.tag, s.type]; }); }'), [[11, 1]]);
  // Node with matching numeric-string nativeID DOES match type 1 ENTERING
  nodes.set(12, { reactTag: 99, viewName: 'RCTView', props: { nativeID: '10' }, children: [] });
  rt.frames[99] = [0, 0, 20, 20];
  nodes.get(10).children.push(nodes.get(12));
  w.beforeEmit([nodes.get(10)]);
  nodes.get(10).children = [nodes.get(11)];
  rt.frames[11] = [50, 140, 80, 40];
  w.beforeEmit([nodes.get(10)]);
  // Move frame of tag 11 -> triggers LAYOUT (type 3)
  rt.frames[11] = [70, 140, 80, 40];
  w.beforeEmit([nodes.get(10)]);
  // Remove tag 11 from parent 10 -> triggers EXITING (type 2) and retains ghost on parent 10
  nodes.get(10).children = [];
  w.beforeEmit([nodes.get(10)]);
  assert.equal(w.exitingChildren(10).length, 1);
  // Simulate _notifyAboutEnd(11) from UI runtime -> drops exiting ghost
  uiJson('function() { globalThis._notifyAboutEnd(11); return globalThis.__starts.map(function(s) { return [s.tag, s.type, s.vals.currentOriginX != null ? s.vals.currentOriginX : s.vals.targetOriginX]; }); }')
    .forEach((entry) => managersStarts.push(entry));
  assert.equal(w.exitingChildren(10).length, 0);
  assert.deepEqual(managersStarts.map((s) => [s[0], s[1]]), [[11, 1], [99, 1], [11, 3], [11, 2]]);
});

test('edge cases: zero/negative thresholds, NaN timestamps, Exclusive DoubleTap, and timestamp LongPress', () => {
  // Tap with numberOfTaps: 0 / negative maxDelayMs completes without throwing.
  {
    const { gestures, sent } = setupGestures();
    const m = gestures.module;
    m.createGestureHandler('TapGestureHandler', 1, { numberOfTaps: 0, maxDelayMs: -10 });
    m.attachGestureHandler(1, 11, 0);
    gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 100 });
    gestures.onTouch({ phase: 'end', tag: 11, x: 50, y: 150, timestamp: 120 });
    assert.equal(sent.some((e) => e.handlerTag === 1 && e.state === 5), true);
  }

  // Pan with minDist: 0 + NaN timestamps never produces NaN velocity, and rapid cancel resets cleanly.
  {
    const { gestures, sent } = setupGestures();
    const m = gestures.module;
    m.createGestureHandler('TapGestureHandler', 1, { numberOfTaps: 1 });
    m.createGestureHandler('PanGestureHandler', 2, { minDist: 0 });
    m.attachGestureHandler(1, 11, 0);
    m.attachGestureHandler(2, 10, 0);

    gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 100 });
    gestures.onTouch({ phase: 'move', tag: 11, x: 50, y: 150, timestamp: Number.NaN });
    const panMove = sent.findLast((e) => e.handlerTag === 2);
    assert.ok(panMove && panMove.state === 4 && Number.isFinite(panMove.velocityX) && Number.isFinite(panMove.velocityY));
    assert.equal(sent.some((e) => e.handlerTag === 1 && e.state === 1), true);
    gestures.onTouch({ phase: 'end', tag: 11, x: 50, y: 150, timestamp: Number.NaN });

    // Rapid cancel mid-active followed by immediate new touch works cleanly.
    gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 200 });
    gestures.onTouch({ phase: 'cancel', tag: 11, x: 50, y: 150, timestamp: 210 });
    sent.length = 0;
    gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 220 });
    gestures.onTouch({ phase: 'move', tag: 11, x: 60, y: 150, timestamp: 230 });
    gestures.onTouch({ phase: 'end', tag: 11, x: 60, y: 150, timestamp: 240 });
    assert.equal(sent.some((e) => e.handlerTag === 2 && e.state === 5), true);
  }

  // Gesture.Exclusive(doubleTap, singleTap) on RNGestureHandlerDetector matching RnInput::DoubleClick timing.
  {
    const { rt, clock, gestures, sent } = setupGestures();
    const m = gestures.module;
    rt.nodes.set(12, { reactTag: 12, viewName: 'RNGestureHandlerDetector', props: { handlerTags: [101, 102] }, children: [] });
    rt.parents.set(12, 10);
    rt.frames[12] = [20, 100, 300, 100];
    m.createGestureHandler('TapGestureHandler', 101, { numberOfTaps: 2, maxDelayMs: 500 });
    m.createGestureHandler('TapGestureHandler', 102, { numberOfTaps: 1 });
    m.attachGestureHandler(101, 12, 2);
    m.attachGestureHandler(102, 12, 2);
    m.configureRelations(102, { waitFor: [101] });

    // Double tap matching RnInput (48ms hold, 100ms gap) -> doubleTap wins, singleTap suppressed.
    gestures.onTouch({ phase: 'start', tag: 12, x: 80, y: 140, timestamp: 0 });
    gestures.onTouch({ phase: 'end', tag: 12, x: 80, y: 140, timestamp: 48 });
    gestures.onTouch({ phase: 'start', tag: 12, x: 80, y: 140, timestamp: 148 });
    gestures.onTouch({ phase: 'end', tag: 12, x: 80, y: 140, timestamp: 196 });
    clock.tick(600);
    assert.equal(sent.some((e) => e.handlerTag === 101 && e.state === 5), true);
    assert.equal(sent.some((e) => e.handlerTag === 102 && e.state === 5), false);

    // Single tap followed by maxDelayMs expiry -> singleTap fires END.
    sent.length = 0;
    gestures.onTouch({ phase: 'start', tag: 12, x: 80, y: 140, timestamp: 1000 });
    gestures.onTouch({ phase: 'end', tag: 12, x: 80, y: 140, timestamp: 1048 });
    assert.equal(sent.some((e) => e.handlerTag === 102 && e.state === 5), false);
    clock.tick(1200);
    assert.equal(sent.some((e) => e.handlerTag === 102 && e.state === 5), true);
  }

  // Timestamp-driven LongPressGestureHandler activates via Move/End without clock ticks, and fails past maxDist.
  {
    const { gestures, sent } = setupGestures();
    const m = gestures.module;
    m.createGestureHandler('LongPressGestureHandler', 201, { minDurationMs: 500, maxDist: 10 });
    m.attachGestureHandler(201, 11, 0);

    gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 0 });
    gestures.onTouch({ phase: 'move', tag: 11, x: 52, y: 150, timestamp: 250 });
    assert.equal(sent.some((e) => e.handlerTag === 201 && e.state === 4), false);
    gestures.onTouch({ phase: 'move', tag: 11, x: 52, y: 150, timestamp: 500 });
    assert.equal(sent.some((e) => e.handlerTag === 201 && e.state === 4), true);
    gestures.onTouch({ phase: 'end', tag: 11, x: 52, y: 150, timestamp: 600 });
    assert.equal(sent.some((e) => e.handlerTag === 201 && e.state === 5), true);

    sent.length = 0;
    gestures.onTouch({ phase: 'start', tag: 11, x: 50, y: 150, timestamp: 1000 });
    gestures.onTouch({ phase: 'move', tag: 11, x: 75, y: 150, timestamp: 1600 });
    assert.equal(sent.some((e) => e.handlerTag === 201 && e.state === 1), true);
    assert.equal(sent.some((e) => e.handlerTag === 201 && e.state === 4), false);
  }
});
