// react-native-skia (`@shopify/react-native-skia`, issue #192): Skia runs here, in the guest.
//
// A real app gets `global.SkiaApi` and `global.SkiaViewApi` from the C++ module `RNSkiaModule.install()`. The guest
// installs the library's own CanvasKit backend instead (`JsiSkApi(CanvasKit)`, pinned in skia/package.json), so the
// bundle's unchanged JS draws with real Skia. Each `SkiaPictureView` (`<Canvas>`) is drawn into a CanvasKit surface at
// the size the host laid it out (`layout` frames) times the device scale, written as a PNG, and sent as
// `props.__simcoreSkia = {path, width, height, scale}` (protocol section H). The host draws the bitmap.
//
// What the CanvasKit backend lacks on its own is filled in here:
//  - `Skia.FontMgr.System()` / `matchFamilyStyle` (matchFont): the host's fonts, as static instances (`font.match`).
//  - `Skia.Recorder()`: the native recorder Reanimated 4 apps draw through, recorded and replayed in JS.
//  - `Skia.Data.fromURI`: the guest's own loader (Metro assets, files, data URIs, http).
//  - the views (`SkiaViewApi`): pictures, recorders, redraws, sizes, snapshots.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const crypto = require('node:crypto');
const process = require('node:process'); // the bundle's global `process` is Metro's

const PKG = path.join(__dirname, 'skia', 'node_modules');
const LIB = path.join(PKG, '@shopify', 'react-native-skia', 'lib', 'commonjs');
const CANVASKIT = path.join(PKG, 'canvaskit-wasm', 'bin', 'full');
const SETUP = 'npm ci --prefix frameworks/react-native/guest/skia';
// The JS API of the pinned package. A bundle built against another major version may call what this one lacks.
const PINNED = '2.14.0';

// Is this bundle using react-native-skia? Its native setup asks the TurboModule registry for `RNSkiaModule`.
const usesSkia = (src) => src.includes('RNSkiaModule');

// FontWeight / FontSlant of the Skia API (`matchFamilyStyle(name, {weight, width, slant})`).
const SLANT_UPRIGHT = 0;

module.exports = function createSkia(rt, h) {
  const { node, log, sendError, unsupported, cfg, readUri } = h;
  let CK = null, lib = null, Skia = null, loadError = null;
  const views = new Map(); // nativeID (string) -> view state
  const byTag = new Map(); // Fabric tag -> nativeID
  const outDir = path.join(os.tmpdir(), 'onesim-skia');
  let recorderSeq = 0;

  // CanvasKit compiles its wasm asynchronously, so it is loaded before the bundle runs (`install()` is synchronous).
  async function preload(src) {
    if (!usesSkia(src)) return;
    try {
      const init = require(path.join(CANVASKIT, 'canvaskit.js'));
      CK = await init({ locateFile: (f) => path.join(CANVASKIT, f) });
      lib = {
        api: require(path.join(LIB, 'skia', 'web', 'JsiSkia.js')).JsiSkApi,
        typeface: require(path.join(LIB, 'skia', 'web', 'JsiSkTypeface.js')).JsiSkTypeface,
        fontMgr: require(path.join(LIB, 'skia', 'web', 'JsiSkFontMgr.js')).JsiSkFontMgr,
        image: require(path.join(LIB, 'skia', 'web', 'JsiSkImage.js')).JsiSkImage,
        canvas: require(path.join(LIB, 'skia', 'web', 'JsiSkCanvas.js')).JsiSkCanvas,
        Recorder: require(path.join(LIB, 'sksg', 'Recorder', 'Recorder.js')).Recorder,
        replay: require(path.join(LIB, 'sksg', 'Recorder', 'Player.js')).replay,
        drawingContext: require(path.join(LIB, 'sksg', 'Recorder', 'DrawingContext.js')).createDrawingContext,
      };
    } catch (e) {
      CK = null;
      loadError = e;
    }
  }

  // ---- fonts ----
  // The platform's system typeface (what `matchFont()` and a Font without a typeface use).
  const typefaces = new Map(); // family|weight|italic -> JsiSkTypeface or null
  function matchTypeface(family, style = {}) {
    const weight = Number(style.weight ?? 400) || 400, italic = (style.slant ?? SLANT_UPRIGHT) !== SLANT_UPRIGHT;
    const key = `${family}|${weight}|${italic}`;
    if (!typefaces.has(key)) {
      let tf = null;
      const r = rt.requestSync('font.match', { family: String(family ?? ''), weight, italic, platform: cfg.platform });
      if (r && r.data) {
        const bytes = node.Buffer.from(r.data, 'base64');
        const ref = CK.Typeface.MakeTypefaceFromData(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length));
        if (ref) tf = new lib.typeface(CK, ref);
      }
      // Android's font manager never answers null: a name it lacks is an empty typeface, which draws nothing.
      if (!tf && cfg.platform === 'android') tf = emptyTypeface();
      typefaces.set(key, tf);
    }
    return typefaces.get(key);
  }
  const systemTypeface = () => matchTypeface('System');
  // CanvasKit's Font over a null typeface has no glyphs (every id 0, every width 0).
  const emptyTypeface = () => Object.assign(new lib.typeface(CK, null), { getGlyphIDs: (str) => Array.from(String(str), () => 0) });
  let families = null, SystemFontMgr = null;
  // The system font manager (`Skia.FontMgr.System()`), made once CanvasKit is in.
  function systemFontMgr() {
    SystemFontMgr ??= class extends lib.fontMgr {
      constructor() { super(CK, CK.TypefaceFontProvider.Make()); }
      countFamilies() { return this.families().length; }
      getFamilyName(i) {
        const f = this.families();
        if (!(i >= 0 && i < f.length)) throw new Error(`Font family index out of bounds: ${i} (total families: ${f.length})`);
        return f[i];
      }
      families() { return (families ??= rt.requestSync('font.families', { platform: cfg.platform }) || []); }
      // react-native-skia on iOS: `System` is the UI font; an unknown family has no typeface (Skia then draws with
      // the default one, the UI font here). On Android only the device's family names match (`font.match`).
      matchFamilyStyle(name, style) { return matchTypeface(name, style); }
    };
    return new SystemFontMgr();
  }

  // ---- Skia.Recorder(): Reanimated 4's path (NativeReanimatedContainer) ----
  // The library's JS recorder keeps the commands with their shared values; each draw replays them, reading the values.
  function makeRecorder() {
    const inner = { rec: new lib.Recorder(), id: ++recorderSeq };
    const r = {
      play(canvas) {
        const recording = inner.recording ??= inner.rec.getRecording();
        const ctx = lib.drawingContext(Skia, recording.paintPool, canvas);
        try { lib.replay(ctx, recording.commands); } finally { ctx.dispose(); }
      },
      applyUpdates() {},
      reset() { inner.rec = new lib.Recorder(); inner.recording = null; },
      getId: () => inner.id,
      dispose() {}, // the view owns the recording (as the native one does)
    };
    for (const k of Object.getOwnPropertyNames(lib.Recorder.prototype)) {
      if (k === 'constructor' || k === 'getRecording' || k in r || typeof lib.Recorder.prototype[k] !== 'function') continue;
      r[k] = (...a) => { inner.recording = null; return inner.rec[k](...a); };
    }
    return r;
  }

  // ---- views ----
  const view = (id) => {
    const k = String(id);
    let v = views.get(k);
    if (!v) views.set(k, (v = { id: k, tag: null, picture: null, recorder: null, version: 0, drawn: null, file: null }));
    return v;
  };
  const sizeOf = (v) => {
    const f = v.tag != null && rt.frames[v.tag];
    return f ? { width: f[2], height: f[3] } : { width: 0, height: 0 };
  };
  const changed = (v) => { v.version++; rt.scheduleEmit(); };

  // Draw `v` at `size` (points) and `scale` into a CanvasKit image, or null when there is nothing to draw.
  function drawImage(v, size, rect) {
    const pw = Math.round(size.width * cfg.scale), ph = Math.round(size.height * cfg.scale);
    if (!(pw > 0 && ph > 0) || (!v.picture && !v.recorder)) return null;
    const surface = CK.MakeSurface(pw, ph);
    if (!surface) throw new Error(`Skia: cannot make a ${pw}x${ph} surface`);
    try {
      const c = surface.getCanvas();
      c.clear(v.opaque ? CK.BLACK : CK.TRANSPARENT);
      c.scale(pw / size.width, ph / size.height);
      if (v.recorder) v.recorder.play(new lib.canvas(CK, c));
      else c.drawPicture(v.picture.ref);
      surface.flush();
      if (!rect) return surface.makeImageSnapshot();
      const s = pw / size.width;
      return surface.makeImageSnapshot([Math.round(rect.x * s), Math.round(rect.y * s), Math.round((rect.x + rect.width) * s), Math.round((rect.y + rect.height) * s)]);
    } finally { surface.delete(); }
  }

  // The bitmap of `v` for its current frame: drawn again only when the drawing or the size changed.
  function bitmap(v) {
    const size = sizeOf(v);
    const key = `${v.version}|${size.width}|${size.height}|${cfg.scale}|${!!v.opaque}`;
    if (v.drawn && v.drawn.key === key) return v.drawn.wire;
    let file = null;
    try {
      const img = drawImage(v, size);
      if (img) {
        const png = img.encodeToBytes();
        img.delete();
        if (!png) throw new Error('Skia: PNG encoding failed');
        fs.mkdirSync(outDir, { recursive: true });
        const sum = crypto.createHash('sha1').update(png).digest('hex').slice(0, 20);
        file = path.join(outDir, `${process.pid}-${v.id}-${sum}.png`);
        if (file !== v.file) fs.writeFileSync(file, png);
      }
    } catch (e) {
      sendError(`Skia drawing failed: ${e && e.stack || e}`);
    }
    if (v.file && v.file !== file) fs.rm(v.file, { force: true }, () => {});
    v.file = file;
    const wire = { width: size.width, height: size.height, scale: cfg.scale };
    if (file) wire.path = file;
    v.drawn = { key, wire };
    return wire;
  }

  const viewApi = {
    setJsiProperty(nativeId, name, value) {
      const v = view(nativeId);
      if (name === 'picture') { v.picture = value; v.recorder = null; }
      else if (name === 'recorder') { v.recorder = value; v.picture = null; }
      else return;
      changed(v);
    },
    requestRedraw(nativeId) { changed(view(nativeId)); },
    // A mapper of the recorder's shared values ran: draw again with the values as they are now (stale recordings, from
    // a mapper stopped after a newer recording came, are ignored as on iOS).
    applyUpdates(nativeId, recorderId) {
      const v = view(nativeId);
      if (v.recorder && v.recorder.getId() === recorderId) changed(v);
    },
    size(nativeId) { return sizeOf(view(nativeId)); },
    makeImageSnapshot(nativeId, rect) {
      const v = views.get(String(nativeId));
      if (!v) throw new Error(`Cannot make image snapshot: view with nativeID ${nativeId} is not registered (it may have unmounted)`);
      const img = drawImage(v, sizeOf(v), rect);
      if (!img) throw new Error(`Cannot make image snapshot: view with nativeID ${nativeId} has nothing drawn yet`);
      return new lib.image(CK, img);
    },
    makeImageSnapshotAsync(nativeId, rect) {
      try { return Promise.resolve(viewApi.makeImageSnapshot(nativeId, rect)); } catch (e) { return Promise.reject(e); }
    },
  };

  function install() {
    if (!CK) {
      const why = loadError ? `CanvasKit did not load (${loadError.message}); run \`${SETUP}\`` : `run \`${SETUP}\``;
      unsupported('RNSkiaModule', `install (${why})`, '@shopify/react-native-skia');
      return false;
    }
    if (Skia) return true;
    Skia = lib.api(CK);
    const font = Skia.Font;
    Skia.Font = (typeface, size) => font(typeface ?? systemTypeface() ?? undefined, size);
    Skia.FontMgr.System = systemFontMgr;
    Skia.Recorder = makeRecorder;
    Skia.Data.fromURI = (uri) => readUri(String(uri)).then((buf) => Skia.Data.fromBytes(new Uint8Array(buf.buffer, buf.byteOffset, buf.length)));
    const error = (what) => unsupported('RNSkiaModule', what, '@shopify/react-native-skia');
    Skia.getNativeDevice = () => { throw error('getNativeDevice (WebGPU)'); };
    Skia.Video = () => { throw error('Video'); };
    // makeImageFromView is async: its failure is a rejected promise.
    Skia.Image.MakeImageFromViewTag = () => Promise.reject(error('Image.MakeImageFromViewTag (makeImageFromView)'));
    globalThis.SkiaApi = Skia;
    globalThis.SkiaViewApi = viewApi;
    return true;
  }

  return {
    preload,
    usesSkia,
    module: { install }, // RNSkiaModule (modules.js)
    // `ser()` for a SkiaPictureView: link its nativeID to the tag, add what was drawn for the current frame.
    viewProps(n, props) {
      if (!CK) return;
      const id = props.nativeID;
      if (id == null) return;
      const v = view(id);
      if (v.tag !== n.reactTag) { if (v.tag != null) byTag.delete(v.tag); v.tag = n.reactTag; byTag.set(n.reactTag, v.id); }
      v.opaque = !!props.opaque;
      props.__simcoreSkia = bitmap(v);
    },
    // New frames from the host: a canvas whose size changed is drawn again (the host waits for that tree).
    layout(frames) {
      let any = false;
      for (const [tag, id] of byTag) {
        const f = frames[tag], v = views.get(id);
        if (!f || !v || !v.drawn) continue;
        if (f[2] !== v.drawn.wire.width || f[3] !== v.drawn.wire.height) any = true;
      }
      if (any) rt.scheduleEmit();
    },
    // Views that left the tree: their bitmaps go.
    prune(live) {
      for (const [tag, id] of byTag) {
        if (live.has(tag)) continue;
        byTag.delete(tag);
        const v = views.get(id);
        if (v && v.tag === tag) { if (v.file) fs.rm(v.file, { force: true }, () => {}); views.delete(id); }
      }
    },
    version: PINNED,
  };
};
