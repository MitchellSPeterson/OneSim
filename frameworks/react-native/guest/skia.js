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
//  - `Skia.ParagraphBuilder.Make(style, provider?)`: the host's fonts beside a user's TypefaceFontProvider, as native.
//  - `TypefaceFontProvider.matchFamilyStyle`: over what `registerFont` registered.
//  - `Skia.ImageFilter.Make*`, `PathEffect.MakeCompose/MakeSum`, `Path.MakeFromText`, `Paragraph.getPath/extendedVisit`,
//    `Skia.RuntimeShaderBuilder`, `Skia.SVG` and `canvas.drawSvg`: the web build throws or loses arguments, the bindings
//    of OneSim's CanvasKit (`CK._onesim_*`) do what the native JSI classes do.
//  - `Skia.Recorder()`: the native recorder Reanimated 4 apps draw through, recorded and replayed in JS.
//  - Worklets: natively every Skia object reaches another runtime as the same native object (a worklet that captures
//    `Skia`, a path, an image or a picture, or a shared value that holds one). Here they are marked as host objects,
//    which worklets.js passes by reference into the UI realm, so mappers, frame callbacks and `runOnUI` work on them.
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
// OneSim's CanvasKit (Skia m154 as react-native-skia ships it, CPU-only, plus the native JSI API surface the web
// build lacks): skia/canvaskit/onesim_bindings.cpp, fetched or built by skia/canvaskit/fetch.sh.
const CANVASKIT = path.join(__dirname, 'skia', 'canvaskit', 'out');
const SETUP = 'npm ci --prefix frameworks/react-native/guest/skia';
const FETCH = 'frameworks/react-native/guest/skia/canvaskit/fetch.sh';
// The JS API of the pinned package. A bundle built against another major version may call what this one lacks.
const PINNED = '2.14.0';

// Is this bundle using react-native-skia? Its native setup asks the TurboModule registry for `RNSkiaModule`.
const usesSkia = (src) => src.includes('RNSkiaModule');

// Natively every Skia object (the API, its factories, paths, images, pictures, recorders, SkiaViewApi) is a JSI host
// object: a worklet that captures one, or a shared value that holds one, gets the same object on the UI runtime.
// Worklets tells a host object by `'REANIMATED_MAGIC_KEY' in value` (a host object answers every `in` with true), so the
// guest's JS objects carry that key as a non-enumerable own property: they are then passed by reference between the
// realms (worklets.js, `h` Serializables) instead of being copied into prototype-less objects. Own, not on a prototype:
// a prototype that answers is a TurboModule-like object to Worklets, whose own properties are copied.
const MAGIC_KEY = 'REANIMATED_MAGIC_KEY';
const asHostObject = (o) => {
  if (o !== null && (typeof o === 'object' || typeof o === 'function') && !Object.prototype.hasOwnProperty.call(o, MAGIC_KEY)) Object.defineProperty(o, MAGIC_KEY, { value: true });
  return o;
};
// The library's base classes (skia/web/Host.js), replaced by subclasses whose instances are host objects. Every Jsi* class
// reads them from the module's exports when it is defined, so this runs before any of them loads.
function shareByReference(host) {
  if (host.__onesimShared) return;
  for (const k of ['Host', 'BaseHostObject', 'HostObject']) {
    const Base = host[k];
    host[k] = { [k]: class extends Base { constructor(...a) { super(...a); asHostObject(this); } } }[k];
  }
  host.__onesimShared = true;
}

// FontWeight / FontSlant of the Skia API (`matchFamilyStyle(name, {weight, width, slant})`).
const SLANT_UPRIGHT = 0;

module.exports = function createSkia(rt, h) {
  const { node, log, sendError, unsupported, cfg, readUri } = h;
  const canvaskitDir = h.canvaskitDir || CANVASKIT; // a test can point it elsewhere
  let CK = null, lib = null, Skia = null, loadError = null;
  const views = new Map(); // nativeID (string) -> view state
  const byTag = new Map(); // Fabric tag -> nativeID
  const outDir = path.join(os.tmpdir(), 'onesim-skia');
  let recorderSeq = 0;

  // CanvasKit compiles its wasm asynchronously, so it is loaded before the bundle runs (`install()` is synchronous).
  async function preload(src) {
    if (!usesSkia(src)) return;
    try {
      if (!fs.existsSync(path.join(canvaskitDir, 'canvaskit.wasm'))) throw Object.assign(new Error(`no CanvasKit in ${canvaskitDir}`), { fetch: true });
      const init = require(path.join(canvaskitDir, 'canvaskit.js'));
      CK = await init({ locateFile: (f) => path.join(canvaskitDir, f) });
      if (typeof CK._onesim_IF_Blur !== 'function') throw Object.assign(new Error('this CanvasKit lacks the OneSim bindings (onesim_bindings.cpp)'), { fetch: true });
      shareByReference(require(path.join(LIB, 'skia', 'web', 'Host.js'))); // before any class extends them
      lib = {
        api: require(path.join(LIB, 'skia', 'web', 'JsiSkia.js')).JsiSkApi,
        typeface: require(path.join(LIB, 'skia', 'web', 'JsiSkTypeface.js')).JsiSkTypeface,
        fontMgr: require(path.join(LIB, 'skia', 'web', 'JsiSkFontMgr.js')).JsiSkFontMgr,
        image: require(path.join(LIB, 'skia', 'web', 'JsiSkImage.js')).JsiSkImage,
        imageFilter: require(path.join(LIB, 'skia', 'web', 'JsiSkImageFilter.js')).JsiSkImageFilter,
        pathEffect: require(path.join(LIB, 'skia', 'web', 'JsiSkPathEffect.js')).JsiSkPathEffect,
        path: require(path.join(LIB, 'skia', 'web', 'JsiSkPath.js')).JsiSkPath,
        rect: require(path.join(LIB, 'skia', 'web', 'JsiSkRect.js')).JsiSkRect,
        font: require(path.join(LIB, 'skia', 'web', 'JsiSkFont.js')).JsiSkFont,
        paragraph: require(path.join(LIB, 'skia', 'web', 'JsiSkParagraph.js')).JsiSkParagraph,
        svg: require(path.join(LIB, 'skia', 'web', 'JsiSkSVG.js')).JsiSkSVG,
        matrix: require(path.join(LIB, 'skia', 'web', 'JsiSkMatrix.js')).JsiSkMatrix,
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
  const IOS = cfg.platform !== 'android';
  const typefaces = new Map(); // family|weight|italic -> JsiSkTypeface or null
  // The host's typeface for a family, or null when it has none (the caller decides what that means).
  function hostTypeface(family, style = {}) {
    const weight = Number(style.weight ?? 400) || 400, italic = (style.slant ?? SLANT_UPRIGHT) !== SLANT_UPRIGHT;
    const key = `${family}|${weight}|${italic}`;
    if (!typefaces.has(key)) {
      let tf = null;
      const r = rt.requestSync('font.match', { family: String(family ?? ''), weight, italic, platform: cfg.platform });
      if (r && r.data) {
        const bytes = node.Buffer.from(r.data, 'base64');
        const ref = CK.Typeface.MakeTypefaceFromData(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length));
        if (ref) {
          tf = new lib.typeface(CK, ref);
          tf.__style = { weight, width: 5, slant: italic ? 1 : 0 };
        }
      }
      typefaces.set(key, tf);
    }
    return typefaces.get(key);
  }
  // A Font / matchFamilyStyle lookup. On both platforms the font manager never answers null: a name it lacks is an empty
  // typeface, which draws nothing (a Paragraph differs: it falls back to a default family, see `paragraphBuilder`).
  let empty = null;
  function matchTypeface(family, style = {}) {
    return hostTypeface(family, style) ?? (empty ??= emptyTypeface());
  }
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
      // The host decides what matches (`font.match`: on iOS `System` is the UI font, on Android only the device's
      // `fonts.xml` names); anything else is the empty typeface, as natively.
      matchFamilyStyle(name, style) { return matchTypeface(name, style); }
    };
    return new SystemFontMgr();
  }

  // ---- TypefaceFontProvider.matchFamilyStyle ----
  // Style of an sfnt (OS/2 weight, width and italic bit; a variable font's default `wght`), as Skia's scanner reads it.
  function sfntStyle(raw) {
    const style = { weight: 400, width: 5, slant: 0 };
    try {
      const u8 = raw instanceof ArrayBuffer ? new Uint8Array(raw) : new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength);
      const dv = new DataView(u8.buffer, u8.byteOffset, u8.byteLength);
      const base = dv.getUint32(0) === 0x74746366 ? dv.getUint32(12) : 0; // 'ttcf': the first font
      const tables = {};
      for (let i = 0, n = dv.getUint16(base + 4); i < n; i++) {
        const o = base + 12 + i * 16;
        tables[String.fromCharCode(u8[o], u8[o + 1], u8[o + 2], u8[o + 3])] = dv.getUint32(o + 8);
      }
      if (tables['OS/2'] !== undefined) {
        const o = tables['OS/2'];
        style.weight = dv.getUint16(o + 4) || 400;
        style.width = dv.getUint16(o + 6) || 5;
        style.slant = dv.getUint16(o + 62) & 1 ? 1 : 0;
      }
      if (tables.fvar !== undefined) {
        const o = tables.fvar, first = o + dv.getUint16(o + 4), size = dv.getUint16(o + 10);
        for (let i = 0, n = dv.getUint16(o + 8); i < n; i++) {
          const a = first + i * size;
          if (String.fromCharCode(u8[a], u8[a + 1], u8[a + 2], u8[a + 3]) === 'wght') style.weight = Math.round(dv.getInt32(a + 8) / 65536);
        }
      }
    } catch { /* not an sfnt we can read: a regular face */ }
    return style;
  }
  // SkFontStyleSet::matchStyleCSS3 over `faces` ({style: {weight, width, slant}}): the best face, the first on ties.
  function matchStyleCSS3(faces, p) {
    const SLANT = [[3, 1, 2], [1, 3, 2], [1, 2, 3]];
    let best = null, max = -1;
    for (const f of faces) {
      const c = f.style;
      let w = p.width <= 5 ? (c.width <= p.width ? 10 - p.width + c.width : 10 - c.width) : (c.width > p.width ? 10 + p.width - c.width : c.width);
      let score = (w << 8) + SLANT[p.slant][c.slant];
      score <<= 8;
      if (p.weight === c.weight) score += 1000;
      else if (p.weight < 400) score += c.weight <= p.weight ? 1000 - p.weight + c.weight : 1000 - c.weight;
      else if (p.weight <= 500) score += c.weight >= p.weight && c.weight <= 500 ? 1000 + p.weight - c.weight : c.weight <= p.weight ? 500 + c.weight : 1000 - c.weight;
      else score += c.weight > p.weight ? 1000 + p.weight - c.weight : c.weight;
      if (score > max) { max = score; best = f; }
    }
    return best;
  }
  // Records what a provider registers (the CanvasKit one cannot be asked) and answers matchFamilyStyle like native:
  // it throws for a missing name or style and for a family nothing was registered under.
  function trackProvider(p) {
    const families = (p.__families = new Map()); // family -> [{typeface, style}]
    const register = p.registerFont.bind(p);
    p.registerFont = (typeface, family) => {
      register(typeface, family);
      if (!families.has(family)) families.set(family, []);
      families.get(family).push({ typeface, style: typeface.__style ?? { weight: 400, width: 5, slant: 0 } });
    };
    p.matchFamilyStyle = (name, style) => {
      if (!name || !style) throw new Error('matchFamilyStyle requires a name and a style');
      const set = families.get(name);
      if (!set) throw new Error(`Could not find font family ${name}`);
      const want = { weight: style.weight ?? 400, width: style.width ?? 5, slant: style.slant ?? 0 };
      return matchStyleCSS3(set, want).typeface;
    };
    return p;
  }

  // ---- Skia.ParagraphBuilder.Make(style, provider?) ----
  // Native: the platform font manager is the collection's default one and the user's provider, when given, its asset
  // one (JsiSkParagraphBuilder.h:70-76): SkParagraph asks the asset manager first (FontCollection.cpp getFontManagerOrder),
  // so a user family wins and every other family comes from the system. A family neither has resolves to the default
  // family `sans-serif` (DEFAULT_FONT_FAMILY, TextStyle.h:19; FontCollection.cpp findTypefaces): the UI font on iOS
  // (CoreText has no such family and falls to its default face) and Roboto on Android (fonts.xml), unlike a Font on
  // Android, where an unknown name is an empty typeface. CanvasKit's collection has one manager, so a collection is made
  // per build() with the user's fonts under their names and the host's typefaces under `onesim:<family>:<weight>:<italic>`
  // (one per style a paragraph uses: the host returns static instances, not a family to pick a weight from). The
  // family lists of the paragraph style, struts and pushed styles are rewritten to those names, unresolvable names
  // dropped, as the collection would skip them. The calls are recorded and replayed so a font registered late counts.
  // A family name as the platform's raw font manager sees it. iOS (CoreText): `.AppleSystemUIFont` is the UI font and a
  // real family name is itself; `System`, `sans-serif`, `serif`, `monospace` and `` are no CoreText families (the CSS names
  // are only mapped by legacyMakeTypeface), nor are unknown names: they find nothing and the default face, Helvetica, is
  // used. Android (fonts.xml): the names `font.match` knows.
  const CSS_NAMES = /^(system|sans-serif|serif|monospace|)$/i;
  function paragraphHostName(name) {
    if (!IOS) return hostTypeface(name, {}) ? name : null;
    if (name === '.AppleSystemUIFont') return 'System';
    return CSS_NAMES.test(name) || !hostTypeface(name, {}) ? null : name;
  }
  function paragraphBuilder(style, user) {
    const ops = [];
    const build = () => {
      const merged = Skia.TypefaceFontProvider.Make();
      const registered = new Set();
      for (const [family, faces] of user?.__families ?? []) for (const f of faces) merged.registerFont(f.typeface, family);
      const resolve = (given, fontStyle) => {
        const weight = Number(fontStyle?.weight ?? 400) || 400, slant = fontStyle?.slant ?? SLANT_UPRIGHT;
        const out = [];
        const addHost = (name, as = name) => {
          const tf = hostTypeface(name, { weight, slant });
          if (!tf) return;
          const alias = `onesim:${as}:${weight}:${slant !== SLANT_UPRIGHT ? 1 : 0}`;
          if (!registered.has(alias)) { registered.add(alias); merged.registerFont(tf, alias); }
          out.push(alias);
        };
        const add = (name) => {
          if (user?.__families?.has(name)) return out.push(name);
          const host = paragraphHostName(name);
          if (host) addHost(host, name);
        };
        (given?.length ? given : ['sans-serif']).forEach(add);
        if (!out.length) {
          if (given?.length) add('sans-serif'); // findTypefaces: no family matched, the default family `sans-serif`
          if (!out.length) addHost(IOS ? 'Helvetica' : 'sans-serif');
        }
        return out.length ? out : given;
      };
      const restyle = (ts) => ({ ...ts, fontFamilies: resolve(ts?.fontFamilies, ts?.fontStyle) });
      const s = { ...style, textStyle: restyle(style?.textStyle) };
      if (style?.strutStyle?.fontFamilies?.length) s.strutStyle = { ...style.strutStyle, fontFamilies: resolve(style.strutStyle.fontFamilies, style.strutStyle.fontStyle) };
      const real = makeBuilder(s, merged);
      for (const [op, args] of ops) real[op](...(op === 'pushStyle' ? [restyle(args[0]), ...args.slice(1)] : args));
      return real.build();
    };
    const b = asHostObject({ __typename__: 'ParagraphBuilder', build, reset() { ops.length = 0; }, dispose() {}, [Symbol.dispose]() {} });
    for (const op of ['addText', 'addPlaceholder', 'pushStyle', 'pop']) b[op] = (...args) => { ops.push([op, args]); return b; };
    return b;
  }
  let makeBuilder = null;

  // ---- the native API surface over OneSim's CanvasKit bindings (`CK._onesim_*`) ----
  const wrapFilter = (f) => (f ? new lib.imageFilter(CK, f) : null);
  const ref = (x) => (x == null ? null : x.ref);
  const rectOf = (r) => (r == null ? null : lib.rect.fromValue(CK, r));
  const p3 = (p) => [p.x, p.y, p.z];
  const matrixOf = (m) => {
    if (m == null) return null;
    let a = m instanceof lib.matrix ? Array.from(lib.matrix.fromValue(m)) : Array.from(m);
    if (a.length === 16) a = [a[0], a[1], a[3], a[4], a[5], a[7], a[12], a[13], a[15]];
    return a;
  };
  // A CanvasKit Path (immutable, from a binding) as the library's SkPath (a PathBuilder in 2.14).
  const wrapPath = (path) => {
    const b = new CK.PathBuilder(path);
    path.delete();
    return new lib.path(CK, b);
  };

  // JsiSkImageFilterFactory.h argument handling: optional inputs and crop rects may be null or undefined.
  function installImageFilters(Skia) {
    const O = (n) => CK[`_onesim_IF_${n}`], F = Skia.ImageFilter;
    const make = (name, impl) => { F[name] = (...a) => wrapFilter(impl(...a)); };
    make('MakeBlur', (sx, sy, mode, input, crop) => O('Blur')(sx, sy, mode, ref(input), rectOf(crop)));
    make('MakeColorFilter', (cf, input, crop) => O('ColorFilter')(ref(cf), ref(input), rectOf(crop)));
    make('MakeOffset', (dx, dy, input, crop) => O('Offset')(dx, dy, ref(input), rectOf(crop)));
    make('MakeDisplacementMap', (xc, yc, scale, displacement, input, crop) => O('DisplacementMap')(xc, yc, scale, ref(displacement), ref(input), rectOf(crop)));
    make('MakeShader', (shader, dither, crop) => O('Shader')(ref(shader), dither, rectOf(crop)));
    make('MakeDropShadow', (dx, dy, sx, sy, color, input, crop) => O('DropShadow')(dx, dy, sx, sy, color, ref(input), rectOf(crop)));
    make('MakeDropShadowOnly', (dx, dy, sx, sy, color, input, crop) => O('DropShadowOnly')(dx, dy, sx, sy, color, ref(input), rectOf(crop)));
    make('MakeErode', (rx, ry, input, crop) => O('Erode')(rx, ry, ref(input), rectOf(crop)));
    make('MakeDilate', (rx, ry, input, crop) => O('Dilate')(rx, ry, ref(input), rectOf(crop)));
    make('MakeBlend', (mode, background, foreground, crop) => O('Blend')(mode, ref(background), ref(foreground), rectOf(crop)));
    make('MakeArithmetic', (k1, k2, k3, k4, enforcePM, background, foreground, crop) => O('Arithmetic')(k1, k2, k3, k4, !!enforcePM, ref(background), ref(foreground), rectOf(crop)));
    make('MakeCrop', (rect, tile, input) => O('Crop')(rectOf(rect), tile, ref(input)));
    make('MakeEmpty', () => O('Empty')());
    make('MakeImage', (image, src, dst, filterMode, mipmap) => O('Image')(ref(image), rectOf(src), rectOf(dst), filterMode, mipmap));
    make('MakeMagnifier', (lens, zoom, inset, filterMode, mipmap, input, crop) => O('Magnifier')(rectOf(lens), zoom, inset, filterMode, mipmap, ref(input), rectOf(crop)));
    make('MakeMatrixConvolution', (kx, ky, kernel, gain, bias, ox, oy, tile, convolveAlpha, input, crop) => O('MatrixConvolution')(kx, ky, Float32Array.from(kernel), gain, bias, ox, oy, tile, !!convolveAlpha, ref(input), rectOf(crop)));
    make('MakeMatrixTransform', (matrix, filterMode, mipmap, input) => O('MatrixTransform')(matrixOf(matrix), filterMode, mipmap, ref(input)));
    make('MakeMerge', (filters, crop) => O('Merge')(filters.map(ref), rectOf(crop)));
    make('MakePicture', (picture, target) => O('Picture')(ref(picture), rectOf(target)));
    make('MakeTile', (src, dst, input) => O('Tile')(rectOf(src), rectOf(dst), ref(input)));
    make('MakeDistantLitDiffuse', (dir, color, scale, kd, input, crop) => O('DistantLitDiffuse')(p3(dir), color, scale, kd, ref(input), rectOf(crop)));
    make('MakePointLitDiffuse', (loc, color, scale, kd, input, crop) => O('PointLitDiffuse')(p3(loc), color, scale, kd, ref(input), rectOf(crop)));
    make('MakeSpotLitDiffuse', (loc, target, falloff, cutoff, color, scale, kd, input, crop) => O('SpotLitDiffuse')(p3(loc), p3(target), falloff, cutoff, color, scale, kd, ref(input), rectOf(crop)));
    make('MakeDistantLitSpecular', (dir, color, scale, ks, shininess, input, crop) => O('DistantLitSpecular')(p3(dir), color, scale, ks, shininess, ref(input), rectOf(crop)));
    make('MakePointLitSpecular', (loc, color, scale, ks, shininess, input, crop) => O('PointLitSpecular')(p3(loc), color, scale, ks, shininess, ref(input), rectOf(crop)));
    make('MakeSpotLitSpecular', (loc, target, falloff, cutoff, color, scale, ks, shininess, input, crop) => O('SpotLitSpecular')(p3(loc), p3(target), falloff, cutoff, color, scale, ks, shininess, ref(input), rectOf(crop)));
    make('MakeRuntimeShader', (builder, childName, input) => O('RuntimeShader')(builder.effect.ref, builder.uniforms(), childName ?? '', ref(input)));
    make('MakeRuntimeShaderWithChildren', (builder, radius, names, inputs) => O('RuntimeShaderWithChildren')(builder.effect.ref, builder.uniforms(), radius, names, inputs.map(ref)));

    // SkRuntimeShaderBuilder: uniforms by name (a wrong name or float count sets nothing, as `BuilderUniform::set`).
    Skia.RuntimeShaderBuilder = (effect) => {
      const eff = effect.ref, total = eff.getUniformFloatCount(), data = new Float32Array(total), slots = new Map();
      for (let i = 0, n = eff.getUniformCount(); i < n; i++) slots.set(eff.getUniformName(i), { slot: eff.getUniform(i).slot, end: i + 1 < n ? eff.getUniform(i + 1).slot : total });
      return asHostObject({
        __typename__: 'RuntimeShaderBuilder',
        effect,
        setUniform(name, value) {
          const u = slots.get(name);
          if (!u || value.length !== u.end - u.slot) return;
          data.set(value, u.slot);
        },
        uniforms: () => Float32Array.from(data),
        dispose() {},
        [Symbol.dispose]() {},
      });
    };

    const PE = Skia.PathEffect;
    PE.MakeCompose = (outer, inner) => { const e = CK._onesim_PE_Compose(ref(outer), ref(inner)); return e ? new lib.pathEffect(CK, e) : null; };
    PE.MakeSum = (a, b) => { const e = CK._onesim_PE_Sum(ref(a), ref(b)); return e ? new lib.pathEffect(CK, e) : null; };
    Skia.Path.MakeFromText = (text, x, y, font) => wrapPath(CK._onesim_Path_MakeFromText(String(text), x, y, font.ref));
  }

  // Paragraph.getPath(line) / extendedVisit(visitor) (JsiSkParagraph.h:130-220). A line out of range has an empty path.
  function installParagraph() {
    lib.paragraph.prototype.getPath = function getPath(line) {
      const path = CK._onesim_Paragraph_getPath(this.ref, line);
      return path ? wrapPath(path) : new lib.path(CK, new CK.PathBuilder());
    };
    lib.paragraph.prototype.extendedVisit = function extendedVisit(visitor) {
      CK._onesim_Paragraph_extendedVisit(this.ref, (line, i) => {
        if (i === null) return visitor(line, null);
        const rects = [];
        for (let k = 0; k < i.glyphs.length; k++) rects.push(new lib.rect(CK, i.bounds.slice(k * 4, k * 4 + 4)));
        visitor(line, {
          font: new lib.font(CK, i.font),
          origin: i.origin,
          advance: i.advance,
          glyphs: Array.from(i.glyphs),
          positions: Array.from({ length: i.glyphs.length }, (_, k) => ({ x: i.positions[2 * k], y: i.positions[2 * k + 1] })),
          bounds: rects,
          utf8Starts: Array.from(i.utf8Starts),
          flags: i.flags,
        });
      });
    };
  }

  // ---- Skia.SVG (SkSVGDOM) ----
  // The text of an SVG is shaped with `legacyMakeTypeface(family, style)` of the font manager it is made with (SkSVGText.cpp),
  // and with none it draws nothing. For the system manager the families, weights and slants the SVG names (attributes,
  // `style=""`, <style> blocks) get the host's typefaces in a TypefaceFontProvider under those names. That provider answers
  // an unknown family, or none, with its first family, so `sans-serif` (the platform default) is registered first. A user's
  // provider is passed as it is.
  // The family `legacyMakeTypeface` finds for a name. iOS (SkFontMgr_mac_ct.cpp:158-174, 510-527): `sans-serif`, `serif` and
  // `monospace` are Helvetica, Times and Courier; `.AppleSystemUIFont` is the UI font; a real family is itself; anything else
  // (`System`, ``, unknown) falls to CoreText's default face, Helvetica, which the provider's first family stands for.
  // null: the provider's default family answers.
  function svgHostName(name) {
    if (!IOS) return hostTypeface(name, {}) ? name : null;
    if (name === '.AppleSystemUIFont') return 'System';
    if (/^sans-serif$/i.test(name)) return 'Helvetica';
    if (/^(serif|monospace)$/i.test(name)) return name.toLowerCase();
    return /^(system|)$/i.test(name) || !hostTypeface(name, {}) ? null : name;
  }
  const WEIGHTS = { normal: 400, bold: 700, bolder: 700, lighter: 300 };
  function svgFonts(svg) {
    const all = (re) => Array.from(svg.matchAll(re), (m) => (m[1] ?? m[2] ?? '').trim()).filter(Boolean);
    const lists = new Set([...all(/font-family\s*=\s*(?:"([^"]*)"|'([^']*)')/g), ...all(/font-family\s*:\s*((?:"[^"<>]*"(?=\s*[,;}])|[^;}<>"])+)/g)]);
    const weights = new Set([400]);
    for (const w of [...all(/font-weight\s*=\s*(?:"([^"]*)"|'([^']*)')/g), ...all(/font-weight\s*:\s*([^;}<>"']+)/g)]) {
      const n = WEIGHTS[w.toLowerCase()] ?? Number(w);
      if (n >= 1 && n <= 1000) weights.add(Math.round(n));
    }
    const slants = new Set([SLANT_UPRIGHT]);
    for (const v of [...all(/font-style\s*=\s*(?:"([^"]*)"|'([^']*)')/g), ...all(/font-style\s*:\s*([^;}<>"']+)/g)]) if (/italic|oblique/i.test(v)) slants.add(1);
    const prov = Skia.TypefaceFontProvider.Make(), done = new Set();
    const add = (key, family) => {
      for (const weight of weights) for (const slant of slants) {
        const id = `${key}|${weight}|${slant}`;
        if (done.has(id)) continue;
        done.add(id);
        const tf = hostTypeface(family, { weight, slant });
        if (tf) prov.registerFont(tf, key);
      }
    };
    add('sans-serif', IOS ? 'Helvetica' : 'sans-serif');
    for (const list of lists) {
      const names = list.split(',').map((n) => n.trim().replace(/^['"]|['"]$/g, '')).filter(Boolean);
      const first = names.map(svgHostName).find(Boolean);
      if (first === undefined) continue;
      for (const n of names) add(n, svgHostName(n) ?? first);
      add(list, first);
      add(names.join(', '), first);
    }
    return prov.ref;
  }
  function svgFontMgr(fontMgr, svg) {
    if (fontMgr == null) return null;
    if (SystemFontMgr && fontMgr instanceof SystemFontMgr) return svgFonts(svg);
    return fontMgr.ref;
  }
  function installSVG(Skia) {
    class SVG extends lib.svg {
      width() { return this.ref.width(); }
      height() { return this.ref.height(); }
      [Symbol.dispose]() { if (!this.ref.isDeleted()) this.ref.delete(); }
    }
    const assetsOf = (assets) => {
      if (assets == null || typeof assets !== 'object') return null;
      const out = {};
      for (const [k, v] of Object.entries(assets)) if (v != null && v.ref) out[k] = v.ref;
      return out;
    };
    const make = (str, fontMgr, assets) => {
      const dom = CK._onesim_SVG_MakeFromString(str, svgFontMgr(fontMgr, str), assetsOf(assets));
      return dom ? new SVG(CK, dom) : null;
    };
    Skia.SVG.MakeFromString = (str, fontMgr, assets) => make(String(str), fontMgr, assets);
    Skia.SVG.MakeFromData = (data, fontMgr, assets) => make(node.Buffer.from(data.ref).toString('utf8'), fontMgr, assets);
    lib.canvas.prototype.drawSvg = function drawSvg(svg, w, h) { CK._onesim_Canvas_drawSvg(this.ref, svg.ref, w, h); };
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
    return asHostObject(r);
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
  // `p3`: draw like an iOS view whose Metal surface is Display P3 (the default `colorSpace="p3"`), so
  // runtime shaders, noise and blends work in P3, then convert to sRGB like the screen capture does.
  // Snapshots use an sRGB offscreen surface on both platforms, as natively.
  function drawImage(v, size, rect, p3 = false) {
    const pw = Math.round(size.width * cfg.scale), ph = Math.round(size.height * cfg.scale);
    if (!(pw > 0 && ph > 0) || (!v.picture && !v.recorder)) return null;
    const out = CK.MakeSurface(pw, ph);
    if (!out) throw new Error(`Skia: cannot make a ${pw}x${ph} surface`);
    const surface = p3 ? out.makeSurface({ width: pw, height: ph, colorType: CK.ColorType.RGBA_8888, alphaType: CK.AlphaType.Premul, colorSpace: CK.ColorSpace.DISPLAY_P3 }) : out;
    try {
      if (!surface) throw new Error(`Skia: cannot make a ${pw}x${ph} Display P3 surface`);
      const c = surface.getCanvas();
      c.clear(v.opaque ? CK.BLACK : CK.TRANSPARENT);
      c.scale(pw / size.width, ph / size.height);
      if (v.recorder) v.recorder.play(new lib.canvas(CK, c));
      else c.drawPicture(v.picture.ref);
      surface.flush();
      if (surface !== out) {
        const img = surface.makeImageSnapshot();
        const oc = out.getCanvas();
        oc.clear(CK.TRANSPARENT);
        oc.drawImage(img, 0, 0, null);
        img.delete();
        out.flush();
      }
      if (!rect) return out.makeImageSnapshot();
      const s = pw / size.width;
      return out.makeImageSnapshot([Math.round(rect.x * s), Math.round(rect.y * s), Math.round((rect.x + rect.width) * s), Math.round((rect.y + rect.height) * s)]);
    } finally { if (surface && surface !== out) surface.delete(); out.delete(); }
  }

  // The bitmap of `v` for its current frame: drawn again only when the drawing or the size changed.
  function bitmap(v) {
    const size = sizeOf(v);
    const key = `${v.version}|${size.width}|${size.height}|${cfg.scale}|${!!v.opaque}|${!!v.p3}`;
    if (v.drawn && v.drawn.key === key) return v.drawn.wire;
    let file = null;
    try {
      const img = drawImage(v, size, null, v.p3);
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
      // OneSim's CanvasKit is built or fetched on its own; the library's JS comes from npm.
      const cmd = loadError && loadError.fetch ? FETCH : SETUP;
      const why = loadError ? `CanvasKit did not load (${loadError.message}); run \`${cmd}\`` : `run \`${cmd}\``;
      unsupported('RNSkiaModule', `install (${why})`, '@shopify/react-native-skia');
      return false;
    }
    if (Skia) return true;
    Skia = lib.api(CK);
    const font = Skia.Font;
    // JsiSkFont.h:228-245: no argument is SkFont() (the platform's default face); an argument that is not a typeface throws.
    Skia.Font = (...a) => {
      if (a.length === 0) return font(hostTypeface(IOS ? 'Helvetica' : 'sans-serif') ?? undefined, undefined);
      if (a[0] == null) throw new Error('Skia.Font: the typeface is null or undefined (expected a SkTypeface)');
      return font(...a);
    };
    Skia.FontMgr.System = systemFontMgr;
    installImageFilters(Skia);
    installParagraph();
    installSVG(Skia);
    const makeProvider = Skia.TypefaceFontProvider.Make.bind(Skia.TypefaceFontProvider);
    Skia.TypefaceFontProvider.Make = () => trackProvider(makeProvider());
    const makeFace = Skia.Typeface.MakeFreeTypeFaceFromData.bind(Skia.Typeface);
    Skia.Typeface.MakeFreeTypeFaceFromData = (data) => {
      const tf = makeFace(data);
      if (tf) tf.__style = sfntStyle(data.ref);
      return tf;
    };
    makeBuilder = Skia.ParagraphBuilder.Make.bind(Skia.ParagraphBuilder);
    Skia.ParagraphBuilder.Make = (style, provider) => paragraphBuilder(style, provider);
    Skia.Recorder = makeRecorder;
    Skia.Data.fromURI = (uri) => readUri(String(uri)).then((buf) => Skia.Data.fromBytes(new Uint8Array(buf.buffer, buf.byteOffset, buf.length)));
    const error = (what) => unsupported('RNSkiaModule', what, '@shopify/react-native-skia');
    Skia.getNativeDevice = () => { throw error('getNativeDevice (WebGPU)'); };
    Skia.Video = () => { throw error('Video'); };
    // makeImageFromView: the host draws the view and its descendants as it presents them (protocol §H, `view.snapshot`),
    // at the device scale as the native view snapshot is; a missing view is a rejected promise.
    Skia.Image.MakeImageFromViewTag = async (tag) => {
      const { png } = await rt.request('view.snapshot', { tag: Number(tag) });
      const bytes = node.Buffer.from(png, 'base64');
      return Skia.Image.MakeImageFromEncoded(Skia.Data.fromBytes(new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.length)));
    };
    globalThis.SkiaApi = asHostObject(Skia);
    globalThis.SkiaViewApi = asHostObject(viewApi);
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
      // Native iOS: "p3" turns P3 on, "" / "srgb" / no value off, anything else keeps the last setting.
      // Android ignores the prop.
      const cs = props.colorSpace ?? '';
      if (cs === 'p3') v.p3 = IOS; else if (cs === '' || cs === 'srgb') v.p3 = false;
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
