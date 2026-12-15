'use strict';
// react-native-worklets + react-native-reanimated: the native side, for the OneSim guest.
//
// Real device: two JS runtimes (React Native, UI) on two threads; "Serializables" are immutable C++ trees that are
// materialised into whichever runtime reads them; the UI runtime is driven by the display link.
// Here: the same design on one thread. The RN runtime is the worker global (where the Metro bundle runs); the UI
// runtime is a second `vm` realm with its own globals (`_WORKLET`, requestAnimationFrame, console, the Reanimated
// natives...). Serializables are `Ref` trees that `des()` rebuilds in the target realm, so worklets are eval'd by the
// library's own unpackers exactly as on Hermes, closures are copies, and nothing leaks between realms. Host objects (what
// Worklets tells by `'REANIMATED_MAGIC_KEY' in value`: TurboModules, and every Skia object, see skia.js) are the
// exception, as on a device: both realms get the same object.
//
// Reanimated's native side (what its C++ ReanimatedModuleProxy does) is the second half: animated props become an
// overlay merged into the emitted tree (PropsRegistry), `entering` layout animations are started when their view is
// first committed, and native events reach `useEvent` handlers on the UI realm.
//
// CSS animations, transitions and pseudo-selector styles run in reanimated-css.js (a port of the C++ CSS engine's loop path).
//
// Limits (diagnosed, never faked): worker runtimes (createWorkletRuntime), sensors, exiting / layout / shared-element
// animations, keyboard events, bundle mode.
const vm = require('node:vm');
const util = require('node:util');

const RN = 1, UI = 2; // runtime ids == RuntimeKind
const STATIC_FLAGS = { // package defaults (staticFlags.json); cross-runtime stack traces off: capturing them is costly and the stacks are RN-only
  RUNTIME_TEST_FLAG: false, IOS_DYNAMIC_FRAMERATE_ENABLED: true, ENABLE_CROSS_RUNTIME_STACK_TRACES: false,
  DISABLE_COMMIT_PAUSING_MECHANISM: false, ANDROID_SYNCHRONOUSLY_UPDATE_UI_PROPS: false, IOS_SYNCHRONOUSLY_UPDATE_UI_PROPS: false,
  EXPERIMENTAL_CSS_ANIMATIONS_FOR_SVG_COMPONENTS: true, IOS_CSS_CORE_ANIMATION: false, ANDROID_CSS_PLATFORM_TRANSITIONS: false,
  USE_COMMIT_HOOK_ONLY_FOR_REACT_COMMITS: true, ENABLE_SHARED_ELEMENT_TRANSITIONS: false, USE_LEGACY_LAYOUT_ANIMATIONS_PROXY: false,
  FORCE_REACT_RENDER_FOR_SETTLED_ANIMATIONS: true, USE_ANIMATION_BACKEND: false,
};

// A Serializable. `__serializableRef` is the marker the JS side looks for.
// t: s scalar | o object | a array | h host object | f remote function | w worklet | m map | st set | e error | rx regexp
//    ab array buffer | abv array buffer view | c custom | sh shareable | sy synchronizable
class Ref {
  constructor(t, v, x) { this.t = t; this.v = v; this.x = x; }
  get __serializableRef() { return true; }
}

module.exports = function createWorklets(rt, { node, log, sendError, unsupported, clock }) {
  const rn = { id: RN, name: 'ReactNative', get g() { return globalThis; } };
  const ctx = vm.createContext({});
  const ui = { id: UI, name: 'UI', ctx, g: vm.runInContext('globalThis', ctx) };
  const realms = { [RN]: rn, [UI]: ui };
  const remoteFns = new WeakMap(); // guard function made in a realm -> the original function
  const customTypes = [];
  let uiQueue = [], draining = false;

  // ---- Serializables ----
  const scalar = (v) => new Ref('s', v);
  const U = scalar(undefined), N = scalar(null), T = scalar(true), F = scalar(false);
  // Any JS value -> Ref (the C++ makeSerializableClone, for values the JS side did not already flatten).
  function from(v) {
    if (v instanceof Ref) return v;
    if (v === undefined) return U;
    if (v === null) return N;
    if (typeof v !== 'object' && typeof v !== 'function') return scalar(typeof v === 'symbol' ? String(v) : v);
    if (v.__serializableRef === true && v.t) return v;
    if (v.__workletHash !== undefined) return worklet(v);
    if (typeof v === 'function') return new Ref(v.__hostFunction ? 'h' : 'f', v, v.name);
    if (Array.isArray(v)) return new Ref('a', Array.from(v, (e) => from(e))); // holes (sparse arrays) become undefined
    return obj(v);
  }
  const obj = (o, persist) => { const m = {}; for (const k of Object.keys(o)) m[k] = from(o[k]); const r = new Ref('o', m); r.persist = persist; return r; };
  const worklet = (o) => new Ref('w', obj(o).v);

  const cached = (r, realm, make) => { // persisted refs (worklet __initData) are materialised once per realm
    if (!r.persist) return make();
    r.cache ??= new Map();
    if (!r.cache.has(realm.id)) r.cache.set(realm.id, make());
    return r.cache.get(realm.id);
  };
  // Ref -> value in `realm` (the C++ Serializable::toJSValue).
  function des(r, realm) {
    const g = realm.g;
    switch (r.t) {
      case 's': return r.v;
      case 'o': return cached(r, realm, () => { const o = new g.Object(); for (const k in r.v) o[k] = des(r.v[k], realm); return o; });
      case 'a': { const a = new g.Array(); for (const e of r.v) a.push(des(e, realm)); return a; }
      case 'h': return r.v;
      case 'f': {
        if (realm.id === r.home) return r.v;
        const guard = g.__remoteFunctionUnpacker(r.x);
        remoteFns.set(guard, r.v);
        return guard;
      }
      case 'w': { const o = new g.Object(); for (const k in r.v) o[k] = des(r.v[k], realm); return g.__valueUnpacker(o, 'Worklet'); }
      case 'm': { const m = new g.Map(); r.v.forEach(([k, v]) => m.set(des(k, realm), des(v, realm))); return m; }
      case 'st': { const s = new g.Set(); r.v.forEach((e) => s.add(des(e, realm))); return s; }
      case 'e': { const e = new g.Error(r.v.message); e.name = r.v.name; if (r.v.stack !== undefined) e.stack = r.v.stack; return e; }
      case 'rx': return new g.RegExp(r.v.pattern, r.v.flags);
      case 'ab': { const b = new g.ArrayBuffer(r.v.byteLength); new g.Uint8Array(b).set(new Uint8Array(r.v)); return b; }
      case 'abv': { const b = des(r.v.buffer, realm); return new g[r.v.typeName](b, r.v.byteOffset, r.v.length); }
      case 'c': return g.__customSerializableUnpacker(des(r.v, realm), r.x);
      case 'sh': return shareable(r, realm);
      case 'sy': return g.__synchronizableUnpacker(r, r.x.fixed);
    }
    throw new Error(`[Worklets] cannot materialise serializable "${r.t}"`);
  }
  // Shareable: the value lives on its host runtime; every other runtime gets a guest (get/set through the host).
  function shareable(r, realm) {
    const s = r.x;
    if (realm.id === s.hostId) return hostValue(r);
    return realm.g.__shareableGuestUnpacker(s.hostId, r, des(s.decorateGuest, realm));
  }
  function hostValue(r) {
    const s = r.x, host = realms[s.hostId];
    if (!s.hasHost) { s.host = host.g.__shareableHostUnpacker(des(s.initial, host), des(s.decorateHost, host)); s.hasHost = true; }
    return s.host;
  }

  // ---- The UI runtime's job queue ----
  function reportUI(e) { sendError(`UI runtime: ${e && e.stack ? e.stack : e}`); }
  function runJob(fn) { try { fn(); } catch (e) { reportUI(e); } }
  function drainUI() {
    if (draining || !uiQueue.length) return;
    draining = true;
    try { while (uiQueue.length) runJob(uiQueue.shift()); } finally { draining = false; }
    // UI work outside a frame (an event, or the JS thread moved a shared value) may have dirtied mappers, which
    // Reanimated runs at the end of a display-link frame: one is due now (a zero-time frame, clock.js).
    if (!clock.inFrame) wantLink(true);
  }
  // The UI runtime's display link. react-native-worklets re-requests it after every frame (a CADisplayLink that never
  // stops, its frame callbacks queued in JS); on the session clock it runs only when that queue has work (a UI-realm
  // requestAnimationFrame) or mappers may be dirty, so an app at rest lets the host stop ticking.
  let link = null, linkFrame = null, linkWanted = false;
  function runLink(ts) {
    linkFrame = null; linkWanted = false;
    const f = link;
    link = null;
    if (f) runJob(() => { drainUI(); f(ts); });
  }
  // `now`: from outside a frame, run at once at the current time (replacing a request waiting for the next tick).
  function wantLink(now) {
    linkWanted = true;
    if (!link) return; // running: it asks again when it is done
    if (linkFrame !== null) { if (!now || clock.inFrame) return; clock.cancelFrame(linkFrame); }
    linkFrame = clock.requestFrame(runLink);
  }
  const pushUI = (job) => { rt.activity++; uiQueue.push(job); node.setImmediate(rt.guard(drainUI)); };
  const onRN = (fn) => { rt.activity++; node.setImmediate(rt.guard(fn)); }; // scheduleOnRN: a later turn of the JS thread
  const realmOf = (id) => { const r = realms[typeof id === 'object' ? id && id.__runtimeId : id]; if (!r) throw new Error(`[Worklets] unknown runtime ${id}`); return r; };
  const flagOf = (n) => STATIC_FLAGS[n] === true;

  // ---- __workletsModuleProxy (one per realm; only getCurrentThreadId and result materialisation differ) ----
  const proxyFor = (cur) => {
    const p = {
      loadUnpackersWithCode(...a) { for (let i = 0; i < a.length; i += 3) vm.runInContext(a[i], ctx, { filename: a[i + 1] || 'unpacker' })(); },
      loadUnpackersWithBytecode() { throw new Error('[Worklets] Hermes bytecode unpackers are not supported by the OneSim guest.'); },
      createSerializableImport() { throw new Error('[Worklets] Bundle mode (createSerializableImport) is not supported by the OneSim guest.'); },
      createSerializableString: scalar, createSerializableNumber: scalar, createSerializableBigInt: scalar,
      createSerializableBoolean: (b) => (b ? T : F), createSerializableUndefined: () => U, createSerializableNull: () => N,
      createSerializableTurboModuleLike: (props) => obj(props),
      createSerializableObject: (o, retain) => obj(o, retain),
      createSerializableHostObject: (o) => new Ref('h', o),
      createSerializableArray: (a) => new Ref('a', Array.from(a, (e) => from(e))),
      createSerializableArrayBuffer: (b) => new Ref('ab', b.slice(0)),
      createSerializableMap: (ks, vs) => new Ref('m', ks.map((k, i) => [from(k), from(vs[i])])),
      createSerializableSet: (vs) => new Ref('st', vs.map(from)),
      createSerializableError: (name, message, stack) => new Ref('e', { name, message, stack }),
      createSerializableRegExp: (pattern, flags) => new Ref('rx', { pattern, flags }),
      createSerializableArrayBufferView: (typeName, buffer, byteOffset, length) => new Ref('abv', { typeName, buffer: new Ref('ab', buffer.slice(0)), byteOffset, length }),
      // JSI host functions (TurboModule methods; ours carry `__hostFunction`) are callable from any runtime, like SerializableHostFunction.
      createSerializableNonWorkletFunction: (fn, name) => { if (fn.__hostFunction) return new Ref('h', fn); const r = new Ref('f', fn, name); r.home = cur.id; return r; },
      createSerializableWorklet: (w) => worklet(w),
      createSerializableLEGACY: (v) => from(v),
      createCustomSerializable: (data, typeId) => new Ref('c', from(data), typeId),
      registerCustomSerializable(determine, pack, unpack, typeId) {
        customTypes[typeId] = { determine, pack, unpack };
        ui.g.__customSerializationRegistry[typeId] = { determine: des(determine, ui), pack: des(pack, ui), unpack: des(unpack, ui) };
      },
      createShareable(hostId, initial, initSync, decorateHost, decorateGuest) {
        const r = new Ref('sh', null, { hostId, initial, decorateHost, decorateGuest, hasHost: false });
        if (initSync) hostValue(r);
        return r;
      },
      scheduleOnRN(fn, args) { const f = remoteFns.get(fn) || fn, a = args ? des(args, rn) : []; onRN(() => f(...a)); },
      handlePromise(settle, value) { const f = remoteFns.get(settle) || settle, v = des(value, rn); onRN(() => f(v)); },
      scheduleOnUI(worklets, args) {
        worklets.v.forEach((w, i) => pushUI(() => des(w, ui)(...des(args.v[i], ui))));
      },
      runOnUISync(w) { drainUI(); return des(des(w, ui)(), cur); },
      createWorkletRuntime() { unsupported('Worklets', 'createWorkletRuntime (worker runtimes)'); throw new Error('[Worklets] Worker runtimes are not supported by the OneSim guest.'); },
      scheduleOnRuntime: (r, w) => p.scheduleOnRuntimeWithId(realmOf(r).id, w),
      scheduleOnRuntimeWithId(id, w) { const r = realmOf(id); const run = () => des(w, r)(); if (r.id === UI) pushUI(run); else onRN(run); },
      runOnRuntimeSync: (r, w) => p.runOnRuntimeSyncWithId(realmOf(r).id, w),
      runOnRuntimeSyncWithId(id, w) { const r = realmOf(id); if (r.id === UI) drainUI(); return des(des(w, r)(), cur); },
      reportFatalErrorOnJS: (message, stack, name) => sendError(`${name}: ${message}\n${stack}`),
      createSynchronizable: (value, fixed) => new Ref('sy', null, { fixed, value }), // fixed: a plain number/boolean, else a Ref
      synchronizableGetDirty: (r) => (r.x.fixed ? r.x.value : des(r.x.value, cur)),
      synchronizableGetBlocking: (r) => (r.x.fixed ? r.x.value : des(r.x.value, cur)),
      synchronizableSetBlocking(r, v) { r.x.value = v; }, synchronizableSetDirty(r, v) { r.x.value = v; },
      synchronizableLock() {}, synchronizableUnlock() {},
      getStaticFeatureFlag: flagOf, setDynamicFeatureFlag() {},
      getCurrentThreadId: () => cur.name,
      getUIRuntimeHolder: () => ({ __runtimeId: UI }), getUISchedulerHolder: () => ({}),
    };
    return p;
  };

  // ---- the UI runtime's globals ----
  function decorateUI() {
    const g = ui.g;
    g.global = g; g._WORKLET = true; g.__RUNTIME_KIND = UI; g.__RUNTIME_NAME = ui.name; g.__DEV__ = true;
    g.__customSerializationRegistry = [];
    g.__workletsModuleProxy = proxyFor(ui);
    g.performance = { now: () => clock.now() }; // the session clock (clock.js)
    g.HermesInternal = { enqueueJob: (job) => g.Promise.resolve().then(job) };
    g.__drainMicrotasks = () => {}; // microtasks drain on their own between turns
    g.evalWithSourceUrl = (code, url) => vm.runInContext(code, ctx, { filename: url });
    const out = (level) => (...a) => log(`[UI ${level}]`, a.map((x) => (typeof x === 'string' ? x : util.inspect(x, { depth: 3 }))).join(' '));
    g.console = { log: out('log'), warn: out('warn'), error: out('error'), info: out('info'), debug: out('debug'), assert: out('assert') };
    g._log = (v) => log('[UI]', typeof v === 'string' ? v : util.inspect(v, { depth: 3 }));
    g._toString = (v) => (typeof v === 'string' ? v : util.inspect(v, { depth: 2 }));
    g._beginSection = () => {}; g._endSection = () => {};
    const make = { _createSerializableHostObject: (o) => new Ref('h', o), _createSerializableString: scalar, _createSerializableNumber: scalar,
      _createSerializableBoolean: (b) => (b ? T : F), _createSerializableBigInt: scalar, _createSerializableUndefined: () => U, _createSerializableNull: () => N,
      _createSerializableArray: (a) => new Ref('a', Array.from(a, (e) => from(e))), _createSerializableObject: (o, retain) => obj(o, retain), _createSerializableWorklet: (w) => worklet(w),
      _createSerializableSynchronizable: (s) => s, _scheduleOnRuntime: (r, w) => proxyFor(ui).scheduleOnRuntime(r, w) };
    Object.assign(g, make);
    // The display link: every frame callback runs on the UI realm at the host's next tick, stamped with its time.
    g.__nativeRequestAnimationFrame = (cb) => { link = cb; if (linkWanted) wantLink(false); };
    // Its queue: worklets installs requestAnimationFrame later; every call wants the next frame.
    let raf;
    Object.defineProperty(g, 'requestAnimationFrame', {
      configurable: true, enumerable: true,
      get: () => raf && ((cb) => { const h = raf(cb); wantLink(false); return h; }),
      set: (f) => { raf = f; },
    });
    g._getAnimationTimestamp = () => clock.now();
  }

  // ---- TurboModules ----
  const worklets = {
    installTurboModule() {
      globalThis._WORKLET = false;
      globalThis._WORKLETS_VERSION_CPP = globalThis._WORKLETS_VERSION_JS; // one package: same build as the JS
      globalThis.__workletsModuleProxy = proxyFor(rn);
      decorateUI();
      return true;
    },
    prepareBundleMode: () => false, start: () => true, toggleSlowAnimationsOnUIRuntime: () => false,
  };

  // ---- Reanimated's native part ----
  const overlay = new Map(); // tag -> props animated by useAnimatedStyle / animatedProps (PropsRegistry)
  const layoutAnim = new Map(); // tag -> props animated by a layout (entering/exiting/layout) animation
  const entering = new Map(); // String(tag) or nativeID -> Ref of the config
  const exiting = new Map(); // String(tag) or nativeID -> Ref of the config
  const layoutConfigs = new Map(); // String(tag) or nativeID -> Ref of the config
  const started = new Set(); // tags that began their entering animation
  const prevNodes = new Map(); // tag -> { node, parentTag } from previous tree
  const prevFrames = new Map(); // tag -> { f: [x,y,w,h], p: [px,py] }
  const exitingGhosts = new Map(); // tag -> { snapshot, parentTag, timer }
  const handlers = new Map(); // id -> {tag, name, handler}
  let handlerSeq = 0, warnedLayout = false, kbSeq = 0;
  const kb = { height: 0, target: 0, startHeight: 0, startTime: 0, timer: null, subs: new Map() };
  const KB_DURATION_MS = 250;
  const kbEase = (t) => {
    const p1x = 0.38, p1y = 0.7, p2x = 0.125, p2y = 1.0;
    let lo = 0, hi = 1, s = t;
    for (let i = 0; i < 12; i++) {
      s = 0.5 * (lo + hi);
      const u = 1 - s;
      const x = 3 * u * u * s * p1x + 3 * u * s * s * p2x + s * s * s;
      if (x < t) lo = s; else hi = s;
    }
    const u = 1 - s;
    return 3 * u * u * s * p1y + 3 * u * s * s * p2y + s * s * s;
  };
  const notifyKeyboard = (state, height) => {
    for (const ref of kb.subs.values()) pushUI(() => des(ref, ui)(state, height));
  };
  // AnimatedPropsRegistry bookkeeping for getSettledUpdates: last _updateProps time per view, and the views whose settled
  // props were already handed back to React (synced) or changed again after that (invalidated).
  const updatedAt = new Map(), synced = new Set(), invalidated = new Set();
  const css = require('./reanimated-css.js')({ rt, node, unsupported, animatedProps: (tag) => overlay.get(tag),
    now: clock.now, setTimer: (fn, ms) => clock.setTimer(rt.guard(fn), ms), clearTimer: clock.clearTimer });
  const nodeOf = (w) => (typeof w === 'number' ? rt.nodes.get(w) : w && rt.nodes.get(w.reactTag));
  const merge = (map, tag, props) => {
    const cur = Object.assign({}, map.get(tag));
    for (const k of Object.keys(props)) { if (props[k] === undefined) delete cur[k]; else cur[k] = props[k]; }
    map.set(tag, cur);
    rt.scheduleEmit();
  };
  const topName = (n) => (/^on[A-Z]/.test(n) ? 'top' + n.slice(2) : n);
  const enteringCfg = (n) => (n.props?.nativeID != null ? entering.get(String(n.props.nativeID)) : undefined);
  const tagCfg = (map, n) => map.get(String(n.reactTag));
  const cloneSnapshot = (n) => ({
    reactTag: n.reactTag,
    viewName: n.viewName,
    props: Object.assign({}, n.props),
    children: (n.children || []).map(cloneSnapshot),
  });
  const startManager = (tag, type, values, cfg) => {
    runJob(() => {
      const mgr = ui.g.LayoutAnimationsManager;
      if (!mgr) throw new Error('[Reanimated] LayoutAnimationsManager is not initialised');
      mgr.start(tag, type, Object.assign(new ui.g.Object(), values), des(cfg, ui));
    });
  };

  function decorateReanimatedUI() {
    const g = ui.g;
    g._updateProps = (ops) => {
      for (const { shadowNodeWrapper: w, updates } of ops) {
        if (!nodeOf(w)) continue;
        merge(overlay, w.reactTag, updates);
        updatedAt.set(w.reactTag, clock.now());
        if (synced.delete(w.reactTag)) invalidated.add(w.reactTag);
      }
    };
    g._maybeFlushUIUpdatesQueue = () => rt.scheduleEmit();
    g._notifyAboutProgress = (tag, style) => merge(layoutAnim, tag, style);
    g._notifyAboutEnd = (tag) => {
      layoutAnim.delete(tag);
      const gh = exitingGhosts.get(tag);
      if (gh) {
        clock.clearTimer(gh.timer);
        exitingGhosts.delete(tag);
      }
      rt.scheduleEmit();
    };
    g._measure = (w) => {
      const n = nodeOf(w), f = n && rt.frames[n.reactTag];
      if (!f) return null; // null until the host laid the view out
      const pf = rt.frames[rt.parents.get(n.reactTag)];
      return { x: f[0] - (pf ? pf[0] : 0), y: f[1] - (pf ? pf[1] : 0), width: f[2], height: f[3], pageX: f[0], pageY: f[1] };
    };
    g._dispatchCommand = (w, name, args) => { const n = nodeOf(w); if (n) rt.command(n, name, Array.from(args)); };
    g._obtainProp = (w, name) => { const n = nodeOf(w), v = n && Object.assign({}, n.props, overlay.get(n.reactTag))[name]; return v === undefined ? '' : typeof v === 'string' ? v : JSON.stringify(v); };
    g._setGestureState = (tag, state) => rt.gestures?.setState?.(tag, state);
  }
  const reanimated = {
    installTurboModule() {
      globalThis._REANIMATED_VERSION_CPP = globalThis._REANIMATED_VERSION_JS;
      decorateReanimatedUI();
      globalThis.__reanimatedModuleProxy = {
        registerEventHandler(handler, name, tag) { const id = ++handlerSeq; handlers.set(id, { tag, name: topName(name), ref: handler }); return id; },
        unregisterEventHandler: (id) => { handlers.delete(id); },
        getViewProp(w, name, cb) {
          const n = nodeOf(w), v = n && Object.assign({}, n.props, overlay.get(n.reactTag))[name];
          if (cb) onRN(() => cb(v));
          return Promise.resolve(v);
        },
        registerSensor() { unsupported('Reanimated', 'registerSensor'); return -1; }, unregisterSensor() {},
        getStaticFeatureFlag: flagOf, setDynamicFeatureFlag() {},
        subscribeForKeyboardEvents(handler) {
          const id = ++kbSeq;
          kb.subs.set(id, handler);
          if (kb.height > 0 || kb.timer != null) pushUI(() => des(handler, ui)(kb.timer ? (kb.target > kb.startHeight ? 1 : 3) : 2, kb.height));
          return id;
        },
        unsubscribeFromKeyboardEvents(id) { kb.subs.delete(id); },
        configureLayoutAnimationBatch(batch) {
          for (const { viewTag, type, config } of batch) {
            const k = String(viewTag);
            if (type === 1) { if (config) entering.set(k, config); else entering.delete(k); }
            else if (type === 2) { if (config) exiting.set(k, config); else exiting.delete(k); }
            else if (type === 3) { if (config) layoutConfigs.set(k, config); else layoutConfigs.delete(k); }
            else if (config && !warnedLayout) { warnedLayout = true; unsupported('Reanimated layout animations', `type ${type}`); }
          }
        },
        setShouldAnimateExitingForTag() {},
        ...css.api, // setViewStyle, setCSSEventHandler, (un)markNodeAsRemovable, CSS keyframes/animations/transitions/pseudo styles
        // AnimatedPropsRegistry::collectSettledUpdates: props untouched for a second (or changed again after a sync) are
        // handed back so the JS garbage collector can commit them to React and the overlay entry can be dropped.
        getSettledUpdates() {
          const threshold = clock.now() - 1000, out = [];
          for (const [tag, props] of overlay) {
            if (synced.has(tag)) { synced.delete(tag); updatedAt.delete(tag); overlay.delete(tag); continue; }
            const ts = updatedAt.get(tag);
            if (ts === undefined) continue;
            const settled = ts < threshold;
            if (!settled && !invalidated.has(tag)) continue;
            // A copy, as JSI hands JS one: the collector's unprocessProps rewrites colors to strings in place.
            out.push({ viewTag: tag, styleProps: { ...props } });
            if (settled) synced.add(tag); else invalidated.delete(tag);
          }
          return out;
        },
      };
      return true;
    },
  };

  return {
    modules: { WorkletsModule: () => worklets, ReanimatedModule: () => reanimated },
    // Props to merge into `tag`'s props when the tree is emitted, lowest layer first: CSS transitions, animated style,
    // CSS animations, layout (entering) animation.
    overlay: (tag) => {
      const layers = [css.transitionStyle(tag), overlay.get(tag), css.animationStyle(tag), layoutAnim.get(tag)].filter(Boolean);
      return layers.length > 1 ? Object.assign({}, ...layers) : layers[0];
    },
    onTouch: (m) => css.onTouch(m), // :active / :hover selector observers
    onFocus: (tag, focused) => css.onFocus(tag, focused), // :focus / :focus-within
    onKeyboard(targetHeight) {
      const target = Number(targetHeight) || 0;
      if (target === kb.target && kb.timer == null) return;
      if (kb.timer != null) { clock.clearTimer(kb.timer); kb.timer = null; }
      kb.startHeight = kb.height;
      kb.target = target;
      kb.startTime = clock.now();
      const opening = target > kb.startHeight;
      if (kb.subs.size) notifyKeyboard(opening ? 1 : 3, kb.height);
      const step = () => {
        kb.timer = null;
        const p = Math.min(1, (clock.now() - kb.startTime) / KB_DURATION_MS);
        kb.height = kb.startHeight + (kb.target - kb.startHeight) * kbEase(p);
        if (p >= 1) {
          kb.height = kb.target;
          if (kb.subs.size) notifyKeyboard(kb.target > 0 ? 2 : 4, kb.height);
        } else {
          if (kb.subs.size) notifyKeyboard(opening ? 1 : 3, kb.height);
          kb.timer = clock.setTimer(rt.guard(step), clock.FRAME_MS);
        }
      };
      kb.timer = clock.setTimer(rt.guard(step), clock.FRAME_MS);
    },
    exitingChildren: (parentTag) => {
      const out = [];
      for (const gh of exitingGhosts.values()) if (gh.parentTag === parentTag) out.push(gh.snapshot);
      return out;
    },
    // Before each emit: start `entering`/`exiting`/`layout` animations and retain exiting ghosts until animated away.
    beforeEmit(children) {
      const live = new Set([1]);
      const nextNodes = new Map();
      const visit = (n, parentTag) => {
        live.add(n.reactTag);
        nextNodes.set(n.reactTag, { node: n, parentTag });
        if (exitingGhosts.has(n.reactTag)) {
          const gh = exitingGhosts.get(n.reactTag);
          clock.clearTimer(gh.timer);
          exitingGhosts.delete(n.reactTag);
        }
        const enterCfg = entering.size ? enteringCfg(n) : undefined;
        if (enterCfg && !started.has(n.reactTag)) this.start(n, enterCfg, parentTag);
        const curF = rt.frames[n.reactTag], curP = rt.frames[parentTag] || [0, 0];
        const layoutCfg = layoutConfigs.size ? tagCfg(layoutConfigs, n) : undefined;
        if (layoutCfg && curF && prevFrames.has(n.reactTag)) {
          const prev = prevFrames.get(n.reactTag);
          const dx = Math.abs(curF[0] - prev.f[0]), dy = Math.abs(curF[1] - prev.f[1]);
          const dw = Math.abs(curF[2] - prev.f[2]), dh = Math.abs(curF[3] - prev.f[3]);
          if (Math.max(dx, dy, dw, dh) > 0.5 && (prev.f[2] > 0 || prev.f[3] > 0)) {
            startManager(n.reactTag, 3, {
              currentOriginX: prev.f[0] - prev.p[0], currentOriginY: prev.f[1] - prev.p[1],
              currentWidth: prev.f[2], currentHeight: prev.f[3],
              currentGlobalOriginX: prev.f[0], currentGlobalOriginY: prev.f[1],
              targetOriginX: curF[0] - curP[0], targetOriginY: curF[1] - curP[1],
              targetWidth: curF[2], targetHeight: curF[3],
              targetGlobalOriginX: curF[0], targetGlobalOriginY: curF[1],
              windowWidth: rt.window.width, windowHeight: rt.window.height,
            }, layoutCfg);
          }
        }
        if (curF) prevFrames.set(n.reactTag, { f: curF.slice(), p: [curP[0], curP[1]] });
        n.children.forEach((c) => visit(c, n.reactTag));
      };
      children.forEach((c) => visit(c, 1));
      if (exiting.size) {
        for (const [tag, prev] of prevNodes) {
          if (live.has(tag) || exitingGhosts.has(tag)) continue;
          const exitCfg = tagCfg(exiting, prev.node);
          if (!exitCfg || !live.has(prev.parentTag)) continue;
          const snapshot = cloneSnapshot(prev.node);
          const f = rt.frames[tag] || [0, 0, 0, 0], p = rt.frames[prev.parentTag] || [0, 0];
          const timer = clock.setTimer(rt.guard(() => {
            exitingGhosts.delete(tag);
            layoutAnim.delete(tag);
            rt.scheduleEmit();
          }), 5000);
          exitingGhosts.set(tag, { snapshot, parentTag: prev.parentTag, timer });
          startManager(tag, 2, {
            currentOriginX: f[0] - p[0], currentOriginY: f[1] - p[1],
            currentWidth: f[2], currentHeight: f[3],
            currentGlobalOriginX: f[0], currentGlobalOriginY: f[1],
            windowWidth: rt.window.width, windowHeight: rt.window.height,
          }, exitCfg);
        }
      }
      for (const [tag, gh] of [...exitingGhosts]) {
        if (!live.has(gh.parentTag)) {
          clock.clearTimer(gh.timer);
          exitingGhosts.delete(tag);
        }
      }
      const retained = new Set(live);
      const keepGhost = (n) => { retained.add(n.reactTag); n.children.forEach(keepGhost); };
      for (const gh of exitingGhosts.values()) keepGhost(gh.snapshot);
      prevNodes.clear();
      for (const [tag, entry] of nextNodes) prevNodes.set(tag, entry);
      for (const m of [overlay, layoutAnim]) for (const tag of m.keys()) if (!retained.has(tag)) m.delete(tag);
      for (const tag of updatedAt.keys()) if (!retained.has(tag)) { updatedAt.delete(tag); synced.delete(tag); invalidated.delete(tag); }
      for (const tag of prevFrames.keys()) if (!live.has(tag)) prevFrames.delete(tag);
      css.prune(live); // handleNodeRemovals: CSS state (and cancel events) of views that left the tree
      for (const tag of started) if (!live.has(tag)) started.delete(tag);
    },
    start(n, cfg = enteringCfg(n), parentTag = rt.parents.get(n.reactTag)) {
      if (!cfg) return;
      started.add(n.reactTag);
      const f = rt.frames[n.reactTag] || [0, 0, 0, 0], p = rt.frames[parentTag] || [0, 0];
      startManager(n.reactTag, 1, {
        targetOriginX: f[0] - p[0], targetOriginY: f[1] - p[1], targetWidth: f[2], targetHeight: f[3],
        targetGlobalOriginX: f[0], targetGlobalOriginY: f[1], windowWidth: rt.window.width, windowHeight: rt.window.height,
      }, cfg);
    },
    // Native event -> `useEvent` handlers registered for this view (called by Runtime.dispatch).
    onEvent(tag, type, payload) {
      for (const h of handlers.values()) {
        if (h.tag !== tag || h.name !== type) continue;
        pushUI(() => des(h.ref, ui)(clock.now(), Object.assign(des(from(payload), ui), { eventName: type }))); // Reanimated's handleEvent(eventTimestamp, event)
      }
    },
  };
};
