// react-native-skia in the guest (skia.js, issue #192): install, the view registry, drawing for the host's frames,
// sizes, snapshots, recorders, fonts and the unsupported parts. Needs `npm ci --prefix frameworks/react-native/guest/skia`.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import vm from 'node:vm';

const require = createRequire(import.meta.url);
const createSkia = require('./skia.js');
const SRC = 'TurboModuleRegistry.getEnforcing("RNSkiaModule")';
const pngSize = (file) => { const b = fs.readFileSync(file); return [b.readUInt32BE(16), b.readUInt32BE(20)]; };

function fixture({ fonts = null, families = ['System', 'Inter'], scale = 2, platform = 'ios', canvaskitDir } = {}) {
  const calls = { emits: 0, errors: [], unsupported: [], requests: [] };
  const rt = {
    frames: {},
    scheduleEmit() { calls.emits++; },
    requestSync(method, params) {
      calls.requests.push([method, params]);
      if (method === 'font.families') return families;
      if (method === 'font.match') return fonts ? fonts(params) : null;
      throw new Error(`unexpected request ${method}`);
    },
    async request(method, params) {
      calls.requests.push([method, params]);
      if (method === 'view.snapshot' && rt.view) return rt.view(params);
      throw new Error(`unexpected request ${method}`);
    },
  };
  const h = {
    node: { Buffer },
    log() {},
    sendError: (e) => calls.errors.push(e),
    unsupported: (m, what, pkg) => { calls.unsupported.push([m, what, pkg]); return new Error(`${m}.${what} is not supported (${pkg})`); },
    cfg: { scale, platform },
    canvaskitDir,
    readUri: async (uri) => Buffer.from(`bytes of ${uri}`),
  };
  return { skia: createSkia(rt, h), rt, calls };
}

async function installed(opts) {
  const f = fixture(opts);
  await f.skia.preload(SRC);
  assert.equal(f.skia.module.install(), true);
  return { ...f, Skia: globalThis.SkiaApi, api: globalThis.SkiaViewApi };
}

// A picture with a red circle over the whole canvas of `w` x `h` points.
function picture(Skia, w = 10, h = 10) {
  const rec = Skia.PictureRecorder();
  const c = rec.beginRecording(Skia.XYWHRect(0, 0, w, h));
  const p = Skia.Paint();
  p.setColor(Skia.Color('red'));
  c.drawRect(Skia.XYWHRect(0, 0, w, h), p);
  return rec.finishRecordingAsPicture();
}

// The props the guest sends for a SkiaPictureView with `nativeID` mounted at `tag`.
const ser = (f, tag, nativeID, extra = {}) => { const props = { nativeID, ...extra }; f.skia.viewProps({ reactTag: tag }, props); return props.__simcoreSkia; };

test('a bundle without react-native-skia loads nothing; install then says it is unsupported', async () => {
  const f = fixture();
  assert.equal(f.skia.usesSkia('require("react-native")'), false);
  assert.equal(f.skia.usesSkia(SRC), true);
  await f.skia.preload('no skia here');
  assert.equal(f.skia.module.install(), false);
  assert.equal(f.calls.unsupported.length, 1);
  assert.match(f.calls.unsupported[0][1], /npm ci --prefix frameworks\/react-native\/guest\/skia/);
  assert.equal(f.calls.unsupported[0][2], '@shopify/react-native-skia');
  // Without Skia a SkiaPictureView carries nothing extra.
  const props = { nativeID: '1' };
  f.skia.viewProps({ reactTag: 2 }, props);
  assert.equal('__simcoreSkia' in props, false);
});

test('install sets the globals once', async () => {
  const f = await installed();
  assert.equal(typeof f.Skia.Paint, 'function');
  assert.equal(f.skia.module.install(), true);
  assert.equal(globalThis.SkiaApi, f.Skia, 'a second install keeps the same API');
});

test('a canvas is drawn for the frame the host lays it out at, and only again when that changes', async () => {
  const f = await installed({ scale: 3 });
  f.api.setJsiProperty('7', 'picture', picture(f.Skia));
  assert.equal(f.calls.emits, 1);
  // No frame yet: the size is 0 x 0 and there is no bitmap.
  assert.deepEqual(ser(f, 40, '7'), { width: 0, height: 0, scale: 3 });
  assert.deepEqual(f.api.size('7'), { width: 0, height: 0 });
  f.rt.frames[40] = [0, 0, 100, 50];
  f.skia.layout(f.rt.frames);
  assert.equal(f.calls.emits, 2, 'a new size asks for a tree');
  const a = ser(f, 40, '7');
  assert.deepEqual([a.width, a.height, a.scale], [100, 50, 3]);
  assert.deepEqual(pngSize(a.path), [300, 150]);
  assert.deepEqual(f.api.size('7'), { width: 100, height: 50 });
  // Same frame: nothing new, same bitmap object.
  f.skia.layout({ 40: [10, 10, 100, 50] });
  assert.equal(f.calls.emits, 2, 'moving without resizing does not draw again');
  assert.equal(ser(f, 40, '7'), a);
  // Resize: a new file, the old one is removed.
  f.rt.frames[40] = [0, 0, 20, 30];
  f.skia.layout(f.rt.frames);
  const b = ser(f, 40, '7');
  assert.deepEqual(pngSize(b.path), [60, 90]);
  await new Promise((r) => setTimeout(r, 50));
  assert.equal(fs.existsSync(a.path), false);
  // A fractional size rounds to whole pixels.
  f.rt.frames[40] = [0, 0, 10.5, 0.1];
  const c = ser(f, 40, '7');
  assert.deepEqual([c.width, c.height], [10.5, 0.1]);
  assert.equal(c.path, undefined, 'under half a pixel high draws nothing');
  f.rt.frames[40] = [0, 0, 10.5, 1];
  assert.deepEqual(pngSize(ser(f, 40, '7').path), [32, 3]);
  // An empty frame: the size is sent, no bitmap.
  f.rt.frames[40] = [0, 0, 0, 0];
  assert.deepEqual(ser(f, 40, '7'), { width: 0, height: 0, scale: 3 });
  assert.deepEqual(f.calls.errors, []);
});

test('pictures, recorders, redraws and stale updates', async () => {
  const f = await installed();
  f.rt.frames[5] = [0, 0, 10, 10];
  // A view with nothing set has a size but no bitmap.
  assert.equal(ser(f, 5, 'v').path, undefined);
  f.api.setJsiProperty('v', 'debug', true);
  assert.equal(f.calls.emits, 0, 'an unknown property is ignored');
  f.api.setJsiProperty('v', 'picture', picture(f.Skia));
  const first = ser(f, 5, 'v');
  assert.ok(first.path);
  f.api.requestRedraw('v');
  const again = ser(f, 5, 'v');
  assert.notEqual(again, first, 'requestRedraw draws again');
  assert.equal(again.path, first.path, 'the same pixels keep the same file');

  // Reanimated 4's recorder: commands replayed at draw time.
  const rec = f.Skia.Recorder();
  rec.savePaint({ color: 'blue' }, false);
  rec.drawCircle({ cx: 5, cy: 5, r: 5 });
  rec.restorePaint();
  f.api.setJsiProperty('v', 'recorder', rec);
  rec.dispose(); // the container disposes it right away; the view keeps drawing it
  const drawn = ser(f, 5, 'v');
  assert.ok(drawn.path);
  assert.notEqual(drawn.path, again.path);
  const emits = f.calls.emits;
  f.api.applyUpdates('v', rec.getId() + 1, []);
  assert.equal(f.calls.emits, emits, 'a stale recorder id is ignored');
  f.api.applyUpdates('v', rec.getId(), []);
  assert.equal(f.calls.emits, emits + 1);
  assert.notEqual(f.Skia.Recorder().getId(), rec.getId(), 'recorder ids are unique');
  // An empty recording draws a transparent canvas.
  rec.reset();
  f.api.requestRedraw('v');
  assert.ok(ser(f, 5, 'v').path);
  assert.deepEqual(f.calls.errors, []);
});

// Worklets' own tests (react-native-worklets serializable.native.ts): `isHostObject` and `isTurboModuleLike`.
const MAGIC = 'REANIMATED_MAGIC_KEY';
const isHostObject = (v) => MAGIC in v;
const isTurboModuleLike = (v) => { const p = Object.getPrototypeOf(v); return p !== null && MAGIC in p; };
const SPINNER = new URL('../../../examples/expo-skia/assets/spinner.gif', import.meta.url);
// The RGBA of the pixel at (x, y) of a drawn view (its PNG) or of an image.
function rgba(f, x, y, src) {
  const img = src.path ? f.Skia.Image.MakeImageFromEncoded(f.Skia.Data.fromBytes(new Uint8Array(fs.readFileSync(src.path)))) : src;
  return Array.from(img.readPixels(x, y, { width: 1, height: 1, alphaType: 3, colorType: 4 }));
}

test('Skia objects cross worklet runtimes by reference, as JSI objects do: none is copied or loses its prototype', async () => {
  const f = await installed();
  const { Skia, api } = f;
  const effect = Skia.RuntimeEffect.Make('half4 main(float2 p) { return half4(1); }');
  const objects = {
    Skia, factory: Skia.Path, path: Skia.Path.MakeFromSVGString('M 0 0 L 4 4'), builder: Skia.PathBuilder.Make(), paint: Skia.Paint(),
    point: Skia.Point(1, 2), rect: Skia.XYWHRect(0, 0, 1, 1), rrect: Skia.RRectXY(Skia.XYWHRect(0, 0, 1, 1), 1, 1),
    rsxform: Skia.RSXform(1, 0, 0, 0), matrix: Skia.Matrix(), picture: picture(Skia), surface: Skia.Surface.MakeOffscreen(4, 4),
    recorder: Skia.Recorder(), SkiaViewApi: api, paragraphBuilder: Skia.ParagraphBuilder.Make({}), shaderBuilder: Skia.RuntimeShaderBuilder(effect),
    effect, font: Skia.Font(), fontMgr: Skia.FontMgr.System(), provider: Skia.TypefaceFontProvider.Make(),
  };
  for (const [name, o] of Object.entries(objects)) {
    assert.ok(isHostObject(o), `${name} is passed by reference`);
    assert.ok(!isTurboModuleLike(o), `${name} is not copied as a TurboModule-like object`);
    assert.ok(!Object.keys(o).includes(MAGIC), `${name}: the marker is not enumerable`);
  }
  // A worklet on the UI runtime (another realm) gets the same objects and makes working ones: the textures hooks.
  const ui = vm.createContext({ Skia, picture: objects.picture });
  const image = vm.runInContext(`const s = Skia.Surface.MakeOffscreen(10, 10); s.getCanvas().drawPicture(picture); s.flush(); s.makeImageSnapshot()`, ui);
  assert.ok(isHostObject(image));
  assert.deepEqual([image.width(), image.height(), ...rgba(f, 5, 5, image)], [10, 10, 255, 0, 0, 255]);
  const built = vm.runInContext('Skia.PathBuilder.Make().moveTo(0, 0).lineTo(8, 6).build()', ui);
  const bounds = built.getBounds();
  assert.deepEqual([bounds.x, bounds.y, bounds.width, bounds.height], [0, 0, 8, 6]);
  // SkPoint is read-only natively (getters only): sloppy code assigning to it changes nothing (usePointBuffer), strict code throws.
  const point = Skia.Point(1, 2);
  vm.runInContext('point.x = 5; point.y = 6', vm.createContext({ point }));
  assert.deepEqual([point.x, point.y], [1, 2]);
  assert.throws(() => vm.runInContext('"use strict"; point.x = 5', vm.createContext({ point })), /only a getter/);
  // The setters the buffer hooks call do work.
  const rect = Skia.XYWHRect(0, 0, 0, 0);
  rect.setXYWH(1, 2, 3, 4);
  assert.deepEqual([rect.x, rect.y, rect.width, rect.height], [1, 2, 3, 4]);
  const xf = Skia.RSXform(1, 0, 0, 0);
  xf.set(0, 1, 2, 3);
  assert.deepEqual([xf.scos, xf.ssin, xf.tx, xf.ty], [0, 1, 2, 3]);
  // interpolatePaths / interpolateVector run on the objects as given.
  const a = Skia.Path.MakeFromSVGString('M 0 0 L 10 0'), b = Skia.Path.MakeFromSVGString('M 0 10 L 10 10');
  assert.equal(b.interpolate(a, 0.5).toSVGString(), 'M0 5L10 5');
});

test('a recorder reads its shared values when it draws: a mapper update redraws with the value of now', async () => {
  const f = await installed({ scale: 1 });
  f.rt.frames[7] = [0, 0, 20, 10];
  const cx = { _isReanimatedSharedValue: true, value: 5 };
  const rec = f.Skia.Recorder();
  rec.savePaint({ color: 'blue' }, false);
  rec.drawCircle({ cx, cy: 5, r: 4 });
  rec.restorePaint();
  f.api.setJsiProperty('r', 'recorder', rec);
  const before = ser(f, 7, 'r');
  assert.deepEqual([rgba(f, 5, 5, before)[2], rgba(f, 15, 5, before)[2]], [255, 0]);
  cx.value = 15;
  const emits = f.calls.emits;
  f.api.applyUpdates('r', rec.getId(), [cx]);
  assert.equal(f.calls.emits, emits + 1, 'the view is emitted again');
  const after = ser(f, 7, 'r');
  assert.deepEqual([rgba(f, 5, 5, after)[2], rgba(f, 15, 5, after)[2]], [0, 255]);
});

test('animated images: the first frame, frame durations, and a play-once GIF that stops on its last frame', async () => {
  const f = await installed();
  const gif = f.Skia.AnimatedImage.MakeAnimatedImageFromEncoded(f.Skia.Data.fromBytes(new Uint8Array(fs.readFileSync(SPINNER))));
  assert.ok(isHostObject(gif));
  assert.equal(gif.getFrameCount(), 4);
  // spinner.gif: a 120 x 120 dot that moves 10 px right per frame, red, orange, green, blue, 100 ms each, no loop.
  const colors = [[255, 59, 48], [255, 149, 0], [52, 199, 89], [0, 122, 255]];
  const frames = [];
  for (let i = 0; i < 6; i++) {
    const img = gif.getCurrentFrame();
    frames.push([rgba(f, 50 + 10 * Math.min(i, 3), 60, img).slice(0, 3), gif.currentFrameDuration()]);
    gif.decodeNextFrame();
  }
  assert.deepEqual(frames.map((x) => x[0]), [...colors, colors[3], colors[3]], 'the last frame stays');
  assert.deepEqual(frames.map((x) => x[1]).slice(0, 3), [100, 100, 100]);
  assert.equal(gif.decodeNextFrame(), -1, 'finished: SkAnimatedImage::kFinished');
});

test('opaque canvases start black, others transparent', async () => {
  const f = await installed({ scale: 1 });
  f.rt.frames[1] = [0, 0, 4, 4];
  const pixel = (props) => {
    const img = f.Skia.Image.MakeImageFromEncoded(f.Skia.Data.fromBytes(new Uint8Array(fs.readFileSync(props.path))));
    return Array.from(img.readPixels(0, 0, { width: 1, height: 1, alphaType: 3, colorType: 4 }));
  };
  // an empty picture
  const rec = f.Skia.PictureRecorder();
  rec.beginRecording(f.Skia.XYWHRect(0, 0, 4, 4));
  f.api.setJsiProperty('o', 'picture', rec.finishRecordingAsPicture());
  assert.deepEqual(pixel(ser(f, 1, 'o', { opaque: true })), [0, 0, 0, 255]);
  assert.deepEqual(pixel(ser(f, 1, 'o', { opaque: false })), [0, 0, 0, 0]);
});

test('colorSpace: iOS draws "p3" canvases in Display P3, Android ignores it, snapshots stay sRGB', async () => {
  const pixel = (file) => {
    const img = globalThis.SkiaApi.Image.MakeImageFromEncoded(globalThis.SkiaApi.Data.fromBytes(new Uint8Array(fs.readFileSync(file))));
    return Array.from(img.readPixels(0, 0, { width: 1, height: 1, alphaType: 3, colorType: 4 }));
  };
  // A runtime shader returns raw working-space values: (204, 51, 77) in sRGB, more saturated read as P3.
  const shaded = (f) => {
    const rec = f.Skia.PictureRecorder();
    const c = rec.beginRecording(f.Skia.XYWHRect(0, 0, 4, 4));
    const p = f.Skia.Paint();
    p.setShader(f.Skia.RuntimeEffect.Make('half4 main(float2 p) { return half4(0.8, 0.2, 0.3, 1); }').makeShader([]));
    c.drawPaint(p);
    return rec.finishRecordingAsPicture();
  };
  const SRGB = [204, 51, 77, 255], P3 = [222, 24, 73, 255];
  for (const [platform, p3] of [['ios', P3], ['android', SRGB]]) {
    const f = await installed({ scale: 1, platform });
    f.rt.frames[1] = [0, 0, 4, 4];
    f.api.setJsiProperty('c', 'picture', shaded(f));
    near(pixel(ser(f, 1, 'c', { colorSpace: 'p3' }).path), p3, 2);
    near(pixel(ser(f, 1, 'c', { colorSpace: 'bogus' }).path), p3, 2); // an unknown value keeps the last one
    near(pixel(ser(f, 1, 'c', { colorSpace: 'srgb' }).path), SRGB, 2);
    near(pixel(ser(f, 1, 'c', { colorSpace: 'bogus' }).path), SRGB, 2);
    near(pixel(ser(f, 1, 'c', {}).path), SRGB, 2);
    ser(f, 1, 'c', { colorSpace: 'p3' });
    near(Array.from(f.api.makeImageSnapshot('c').readPixels(0, 0, { width: 1, height: 1, alphaType: 3, colorType: 4 })), SRGB, 2);
  }
});

test('snapshots of a view, of a part of it, and of views that cannot have one', async () => {
  const f = await installed({ scale: 2 });
  assert.throws(() => f.api.makeImageSnapshot('nope'), /not registered/);
  await assert.rejects(f.api.makeImageSnapshotAsync('nope'), /not registered/);
  f.rt.frames[3] = [0, 0, 20, 10];
  ser(f, 3, 's');
  assert.throws(() => f.api.makeImageSnapshot('s'), /nothing drawn/);
  f.api.setJsiProperty('s', 'picture', picture(f.Skia, 20, 10));
  const whole = f.api.makeImageSnapshot('s');
  assert.deepEqual([whole.width(), whole.height()], [40, 20]);
  const part = await f.api.makeImageSnapshotAsync('s', { x: 5, y: 0, width: 10, height: 5 });
  assert.deepEqual([part.width(), part.height()], [20, 10]);
});

test('views that leave the tree lose their bitmaps; a remount under a new tag draws for its own frame', async () => {
  const f = await installed();
  f.api.setJsiProperty('p', 'picture', picture(f.Skia));
  f.rt.frames[9] = [0, 0, 10, 10];
  const a = ser(f, 9, 'p');
  f.skia.prune(new Set([9]));
  assert.ok(fs.existsSync(a.path), 'a live view keeps its bitmap');
  // The same nativeID under a new tag (remount): it follows the new tag's frame.
  f.rt.frames[11] = [0, 0, 6, 6];
  const b = ser(f, 11, 'p');
  assert.deepEqual([b.width, b.height], [6, 6]);
  f.skia.prune(new Set([11]));
  assert.equal(f.api.size('p').width, 6, 'pruning the old tag keeps the view now at the new one');
  f.skia.prune(new Set());
  await new Promise((r) => setTimeout(r, 50));
  assert.equal(fs.existsSync(b.path), false);
  assert.throws(() => f.api.makeImageSnapshot('p'), /not registered/);
  // A view without a nativeID is not tracked.
  const props = {};
  f.skia.viewProps({ reactTag: 12 }, props);
  assert.equal('__simcoreSkia' in props, false);
});

test('fonts: the system font manager and matchFamilyStyle ask the host; a font without a typeface uses the system one', async () => {
  const inter = fs.readFileSync(new URL('../../../assets/fonts/InterVariable.ttf', import.meta.url));
  const f = await installed({ fonts: (p) => (p.family === 'Nope' || p.family === '' ? null : { data: inter.toString('base64'), family: 'Inter' }) });
  const mgr = f.Skia.FontMgr.System();
  assert.equal(mgr.countFamilies(), 2);
  assert.equal(mgr.getFamilyName(0), 'System');
  assert.throws(() => mgr.getFamilyName(2), /out of bounds/);
  assert.throws(() => mgr.getFamilyName(-1), /out of bounds/);
  assert.equal(f.calls.requests.filter(([m]) => m === 'font.families').length, 1, 'the family list is asked once');
  // iOS: a name the host lacks is an empty typeface, not null and not an error (as on Android).
  for (const name of ['Nope', '']) {
    const none = mgr.matchFamilyStyle(name, { weight: 400 });
    assert.ok(none, `${name}: a typeface`);
    assert.deepEqual(none.getGlyphIDs('ab'), [0, 0]);
  }
  {
    const bold = mgr.matchFamilyStyle('System', { weight: 700, width: 5, slant: 1 });
    assert.ok(bold);
    const req = f.calls.requests.find(([m, p]) => m === 'font.match' && p.weight === 700)[1];
    assert.deepEqual(req, { family: 'System', weight: 700, italic: true, platform: 'ios' });
    assert.equal(mgr.matchFamilyStyle('System', { weight: 700, slant: 1 }), bold, 'typefaces are cached');
    assert.ok(f.Skia.Font(bold, 17).getGlyphIDs('Hi').every((g) => g > 0), 'the host typeface has the glyphs');
  }
  // A Font over no typeface throws (JsiSkFont.h); with no argument it is SkFont(), the platform's default face.
  for (const tf of [undefined, null]) assert.throws(() => f.Skia.Font(tf, 17), /typeface is null or undefined/);
  assert.throws(() => f.Skia.Font(undefined), /typeface/);
  assert.ok(f.Skia.Font().getGlyphIDs('Hi').every((g) => g > 0));
  // A weight that is not a number is the regular one.
  mgr.matchFamilyStyle('Nope', { weight: 'x' });
  assert.equal(f.calls.requests.at(-1)[1].weight, 400);
});

test('fonts on Android: a family the device lacks is an empty typeface that draws nothing', async () => {
  const roboto = fs.readFileSync(new URL('../../../assets/fonts/RobotoVariable.ttf', import.meta.url));
  const f = await installed({ platform: 'android', fonts: (p) => (p.family === 'sans-serif' ? { data: roboto.toString('base64'), family: 'Roboto' } : null) });
  const mgr = f.Skia.FontMgr.System();
  assert.ok(f.Skia.Font(mgr.matchFamilyStyle('sans-serif', { weight: 400 }), 17).getGlyphIDs('ab').every((g) => g > 0));
  for (const name of ['System', 'Roboto', '']) {
    const empty = mgr.matchFamilyStyle(name, { weight: 400 });
    assert.ok(empty, `${name}: a typeface, not null`);
    assert.deepEqual(empty.getGlyphIDs('ab'), [0, 0]);
    const font = f.Skia.Font(empty, 17);
    assert.deepEqual(Array.from(font.getGlyphIDs('ab')), [0, 0]);
    assert.equal(font.measureText('abc').width, 0);
  }
  // A Font over no typeface throws on the device too.
  assert.throws(() => f.Skia.Font(undefined, 17), /typeface/);
  assert.ok(f.calls.requests.every(([, p]) => p.platform === 'android'));
});

const fontFile = (n) => fs.readFileSync(new URL(`../../../assets/fonts/${n}`, import.meta.url));
// A host whose regular faces are Inter and whose bold ones are Roboto (widths differ), and that lacks `Nope`.
const hostFonts = (extra = {}) => {
  const inter = fontFile('InterVariable.ttf').toString('base64'), roboto = fontFile('RobotoVariable.ttf').toString('base64');
  return (p) => (p.family === 'Nope' ? null : { data: p.weight >= 600 ? roboto : inter, family: p.weight >= 600 ? 'Roboto' : 'Inter', ...extra });
};
const TEXT = 'Hamburgefonstiv 123';
const para = (f, { style = {}, provider, push, text = TEXT } = {}) => {
  const b = f.Skia.ParagraphBuilder.Make({ textStyle: { fontSize: 20 }, ...style }, provider);
  if (push) b.pushStyle(push).addText(text).pop(); else b.addText(text);
  const p = b.build();
  p.layout(1000);
  return p;
};
const userProvider = (f, family, file = 'RobotoVariable.ttf') => {
  const prov = f.Skia.TypefaceFontProvider.Make();
  prov.registerFont(f.Skia.Typeface.MakeFreeTypeFaceFromData(f.Skia.Data.fromBytes(new Uint8Array(fontFile(file)))), family);
  return prov;
};
const matches = (f, family) => f.calls.requests.filter(([m, p]) => m === 'font.match' && p.family === family);

test('a Paragraph without a provider lays out with the host fonts: raw CoreText names, Helvetica by default on iOS', async () => {
  const f = await installed({ fonts: hostFonts() });
  const p = para(f);
  assert.ok(p.getHeight() > 0 && p.getLongestLine() > 0 && p.getMaxIntrinsicWidth() > 0);
  assert.deepEqual(matches(f, 'Helvetica').map(([, q]) => [q.weight, q.italic, q.platform]), [[400, false, 'ios']]);
  assert.equal(matches(f, 'System').length + matches(f, 'sans-serif').length, 0, 'no family is Helvetica, not the UI font');
  // Same text, same width as the host's own face (Inter here) measured directly.
  const font = f.Skia.Font(f.Skia.FontMgr.System().matchFamilyStyle('Helvetica', { weight: 400 }), 20);
  assert.ok(Math.abs(p.getLongestLine() - font.measureText(TEXT).width) < 2, `${p.getLongestLine()} vs ${font.measureText(TEXT).width}`);
  // Built again, the typeface is not asked for again; an empty paragraph and an unusable style still lay out.
  para(f);
  assert.equal(matches(f, 'Helvetica').length, 1);
  assert.doesNotThrow(() => para(f, { text: '' }));
  const noStyle = f.Skia.ParagraphBuilder.Make().addText('x').build();
  noStyle.layout(100);
  assert.ok(noStyle.getHeight() > 0);
  // A named family the host has is asked for by name, with the style's weight and slant.
  para(f, { style: { textStyle: { fontSize: 20, fontFamilies: ['Helvetica'], fontStyle: { weight: 300, slant: 1 } } } });
  assert.deepEqual(matches(f, 'Helvetica').filter(([, q]) => q.weight === 300).map(([, q]) => [q.weight, q.italic]), [[300, true]]);
  // iOS: System, sans-serif, serif, monospace and unknown names are no CoreText families: Helvetica. .AppleSystemUIFont is the UI font.
  const before = f.calls.requests.length;
  for (const name of ['System', 'sans-serif', 'serif', 'monospace', 'Nope']) para(f, { style: { textStyle: { fontSize: 20, fontFamilies: [name] } } });
  para(f, { style: { textStyle: { fontSize: 20, fontFamilies: ['.AppleSystemUIFont'] } } });
  const asked = f.calls.requests.slice(before).filter(([m]) => m === 'font.match').map(([, q]) => q.family);
  assert.ok(!asked.includes('serif') && !asked.includes('monospace') && !asked.includes('sans-serif') && asked.includes('System'), asked.join());
  assert.deepEqual(f.calls.errors, []);
});

test('a Paragraph asks the host for every weight and slant it pushes; bold and regular differ', async () => {
  const f = await installed({ fonts: hostFonts() });
  const regular = para(f).getLongestLine();
  const bold = para(f, { push: { fontSize: 20, fontStyle: { weight: 700 } } }).getLongestLine();
  assert.notEqual(Math.round(regular), Math.round(bold));
  assert.deepEqual(matches(f, 'Helvetica').map(([, q]) => q.weight).sort(), [400, 700]);
  // Mixed in one paragraph: wider than all regular (Roboto Bold vs Inter) or narrower, but not either of the pure ones.
  const b = f.Skia.ParagraphBuilder.Make({ textStyle: { fontSize: 20 } });
  b.addText('Hamburg').pushStyle({ fontSize: 20, fontStyle: { weight: 700, slant: 1 } }).addText('efonstiv 123').pop();
  const mixed = b.build();
  mixed.layout(1000);
  assert.ok(mixed.getLongestLine() > 0 && Math.abs(mixed.getLongestLine() - regular) > 1 && Math.abs(mixed.getLongestLine() - bold) > 1);
  assert.ok(matches(f, 'Helvetica').some(([, q]) => q.weight === 700 && q.italic));
  // The builder is reusable: reset starts over; building twice gives the same paragraph.
  b.reset();
  b.addText(TEXT);
  assert.equal(Math.round(b.build().getLongestLine() || (() => { const p = b.build(); p.layout(1000); return p.getLongestLine(); })()), Math.round(regular));
  // Struts take their families from the host too.
  const strut = para(f, { style: { strutStyle: { strutEnabled: true, fontFamilies: ['sans-serif'], fontSize: 40, fontStyle: { weight: 800 } } } });
  assert.ok(strut.getHeight() > 0);
  assert.ok(matches(f, 'Helvetica').some(([, q]) => q.weight === 800));
});

test('a family in the user provider wins over the system one; the system fills the others', async () => {
  const f = await installed({ fonts: hostFonts() });
  const system = para(f).getLongestLine();
  const roboto = para(f, { style: { textStyle: { fontSize: 20, fontFamilies: ['Brand'] } }, provider: userProvider(f, 'Brand') });
  assert.notEqual(Math.round(roboto.getLongestLine()), Math.round(system));
  assert.equal(matches(f, 'Brand').length, 0, 'a user family is not asked of the host');
  // The same user font under the default family name replaces the system one for text with no family.
  const dflt = para(f, { provider: userProvider(f, 'sans-serif') });
  assert.equal(Math.round(dflt.getLongestLine()), Math.round(roboto.getLongestLine()));
  // Another family beside the user's: the system font (Inter), whatever the provider holds.
  const other = para(f, { style: { textStyle: { fontSize: 20, fontFamilies: ['Other'] } }, provider: userProvider(f, 'Brand') });
  assert.equal(Math.round(other.getLongestLine()), Math.round(system));
  // A list: the user family first, the system one for what it lacks, in order.
  const list = para(f, { style: { textStyle: { fontSize: 20, fontFamilies: ['Brand', 'System'] } }, provider: userProvider(f, 'Brand') });
  assert.equal(Math.round(list.getLongestLine()), Math.round(roboto.getLongestLine()));
  // A font registered after Make() but before build() counts, as with the native shared provider.
  const prov = f.Skia.TypefaceFontProvider.Make();
  const b = f.Skia.ParagraphBuilder.Make({ textStyle: { fontSize: 20, fontFamilies: ['Late'] } }, prov);
  b.addText(TEXT);
  prov.registerFont(f.Skia.Typeface.MakeFreeTypeFaceFromData(f.Skia.Data.fromBytes(new Uint8Array(fontFile('RobotoVariable.ttf')))), 'Late');
  const late = b.build();
  late.layout(1000);
  assert.equal(Math.round(late.getLongestLine()), Math.round(roboto.getLongestLine()));
  assert.equal(matches(f, 'Late').length, 0);
});

test('a Paragraph on Android falls back to the default family for a name the device lacks (a Font draws nothing)', async () => {
  const roboto = fontFile('RobotoVariable.ttf').toString('base64');
  const f = await installed({ platform: 'android', fonts: (p) => (p.family === 'sans-serif' ? { data: roboto, family: 'Roboto' } : null) });
  const dflt = para(f).getLongestLine();
  assert.ok(dflt > 0);
  // Native: SkFontMgr_Android has no `Nope` set, FontCollection::findTypefaces then takes the default family
  // (`sans-serif`, Roboto); only a Font's matchFamilyStyle gets the empty typeface.
  for (const name of ['Nope', 'System', 'Roboto', '']) {
    const p = para(f, { style: { textStyle: { fontSize: 20, fontFamilies: [name] } } });
    assert.equal(Math.round(p.getLongestLine()), Math.round(dflt), name);
  }
  assert.equal(f.Skia.Font(f.Skia.FontMgr.System().matchFamilyStyle('Nope', { weight: 400 }), 20).measureText(TEXT).width, 0);
  assert.ok(f.calls.requests.filter(([m]) => m === 'font.match').every(([, p]) => p.platform === 'android'));
  // With nothing from the host at all the paragraph still lays out (nothing to draw with, no throw).
  const none = await installed({ platform: 'android', fonts: () => null });
  assert.doesNotThrow(() => para(none));
});

test('TypefaceFontProvider.matchFamilyStyle returns the nearest registered face (CSS3 matching) and throws as native does', async () => {
  const f = await installed({ fonts: hostFonts() });
  const mgr = f.Skia.FontMgr.System();
  const face = (weight, slant = 0) => mgr.matchFamilyStyle('System', { weight, slant });
  const [w300, w700, i400] = [face(300), face(700), face(400, 1)];
  const prov = f.Skia.TypefaceFontProvider.Make();
  prov.registerFont(w300, 'F');
  prov.registerFont(w700, 'F');
  prov.registerFont(i400, 'F');
  assert.equal(prov.countFamilies(), 1);
  assert.equal(prov.getFamilyName(0), 'F');
  const at = (weight, slant = 0, width = 5) => prov.matchFamilyStyle('F', { weight, width, slant });
  assert.ok(at(300) === w300, 'exact');
  assert.ok(at(700) === w700, "face");
  assert.ok(at(100) === w300, 'below 400: the lighter one');
  assert.ok(at(350) === w300, "face");
  assert.ok(at(600) === w700, 'above 500: the heavier one');
  assert.ok(at(900) === w700, "face");
  assert.ok(at(400) === w300, 'a 400 asks for 500 downwards when 400..500 has none');
  assert.ok(at(400, 1) === i400, 'slant beats weight');
  // Skia adds the slant score (<< 8) and the weight score (up to 2000) into overlapping bits, so an exact weight can win.
  assert.ok(at(700, 1) === w700, 'an exact weight (1000) outweighs the italic bonus (512)');
  assert.ok(at(700, 2) === w700);
  assert.ok(at(500, 2) === i400, 'oblique: italic beats upright when the weights are about as far');
  assert.ok(prov.matchFamilyStyle('F', {}) === w300, 'a style without fields is a regular one');
  // Native throws (JsiSkTypefaceFontProvider.h:46-56) rather than answering null.
  assert.throws(() => prov.matchFamilyStyle('Nope', { weight: 400 }), /Could not find font family Nope/);
  assert.throws(() => prov.matchFamilyStyle('', { weight: 400 }), /requires a name and a style/);
  assert.throws(() => prov.matchFamilyStyle('F'), /requires a name and a style/);
  assert.throws(() => prov.matchFamilyStyle('f', { weight: 400 }), /Could not find/, 'family names are case sensitive');
  // A face made from font data has the style the font file says: Inter and Roboto are regular, upright, normal width.
  const data = f.Skia.Data.fromBytes(new Uint8Array(fontFile('RobotoVariable.ttf')));
  const roboto = f.Skia.Typeface.MakeFreeTypeFaceFromData(data);
  const user = f.Skia.TypefaceFontProvider.Make();
  user.registerFont(roboto, 'R');
  user.registerFont(f.Skia.Typeface.MakeFreeTypeFaceFromData(f.Skia.Data.fromBytes(new Uint8Array(fontFile('InterVariable.ttf')))), 'R');
  assert.ok(user.matchFamilyStyle('R', { weight: 400 }) === roboto, 'ties go to the first registered');
  assert.deepEqual(roboto.__style, { weight: 400, width: 5, slant: 0 });
  assert.equal(f.Skia.Typeface.MakeFreeTypeFaceFromData(f.Skia.Data.fromBytes(new Uint8Array([1, 2, 3, 4]))), null);
});

// ---- the native API surface over OneSim's CanvasKit bindings ----
const draw = (f, w, h, fn) => {
  const surface = f.Skia.Surface.Make(w, h);
  fn(surface.getCanvas());
  surface.flush();
  const px = surface.makeImageSnapshot().readPixels(0, 0, { width: w, height: h, alphaType: 3, colorType: 4 });
  return (x, y) => Array.from(px.subarray((y * w + x) * 4, (y * w + x) * 4 + 4));
};
const paint = (f, color = 'red', set = (p) => p) => { const p = f.Skia.Paint(); p.setColor(f.Skia.Color(color)); set(p); return p; };
const box = (f, p) => (c) => c.drawRect(f.Skia.XYWHRect(45, 45, 10, 10), p);
const near = (got, want, tol = 3) => assert.ok(got.every((v, i) => Math.abs(v - want[i]) <= tol), `got [${got}] want [${want}]`);

test('image filters: every factory is the native one; cropRect and null inputs are honoured', async () => {
  const f = await installed();
  const F = f.Skia.ImageFilter;
  const shifted = (filter) => draw(f, 100, 100, box(f, paint(f, 'red', (p) => p.setImageFilter(filter))));
  near(shifted(F.MakeOffset(20, 0, null))(70, 50), [255, 0, 0, 255]);
  // A cropRect cuts the output (the web build ignored it with a warning).
  const crop = f.Skia.XYWHRect(0, 0, 50, 100);
  near(shifted(F.MakeOffset(20, 0, null, crop))(70, 50), [0, 0, 0, 0]);
  near(shifted(F.MakeBlur(0, 0, 0, null, f.Skia.XYWHRect(0, 0, 50, 100)))(52, 50), [0, 0, 0, 0]);
  near(shifted(F.MakeBlur(0, 0, 0, null, f.Skia.XYWHRect(0, 0, 50, 100)))(47, 50), [255, 0, 0, 255]);
  // Blend with a cropRect, Erode/Dilate, DropShadow(Only), ColorFilter, Shader, DisplacementMap, Compose.
  const blend = F.MakeBlend(3, F.MakeOffset(30, 0, null), null, f.Skia.XYWHRect(0, 0, 100, 100));
  assert.ok(blend);
  near(shifted(F.MakeDilate(5, 5, null, f.Skia.XYWHRect(0, 0, 100, 100)))(42, 50), [255, 0, 0, 255]);
  near(shifted(F.MakeErode(3, 3, null))(46, 50), [0, 0, 0, 0]);
  near(shifted(F.MakeDropShadowOnly(25, 0, 0, 0, f.Skia.Color('blue'), null, null))(75, 50), [0, 0, 255, 255]);
  near(shifted(F.MakeDropShadow(25, 0, 0, 0, f.Skia.Color('blue'), null, null))(50, 50), [255, 0, 0, 255]);
  near(shifted(F.MakeColorFilter(f.Skia.ColorFilter.MakeBlend(f.Skia.Color('blue'), 3), null))(50, 50), [0, 0, 255, 255]);
  near(shifted(F.MakeShader(f.Skia.Shader.MakeColor(f.Skia.Color('green')), false, f.Skia.XYWHRect(0, 0, 100, 100)))(5, 5), [0, 128, 0, 255]);
  near(shifted(F.MakeCrop(f.Skia.XYWHRect(0, 0, 50, 50), 3, F.MakeEmpty()))(50, 50), [0, 0, 0, 0]);
  near(shifted(F.MakeArithmetic(0, 1, 0, 0, true, null, null))(50, 50), [255, 0, 0, 255]);
  assert.ok(F.MakeCompose(F.MakeOffset(1, 1, null), null));
  assert.equal(F.MakeMatrixConvolution(3, 3, [1, 2], 1, 0, 1, 1, 0, true, null), null, 'a kernel shorter than its size makes no filter');
  near(shifted(F.MakeMatrixTransform(f.Skia.Matrix().translate(20, 0), 1, 0, null))(70, 50), [255, 0, 0, 255]);
  near(shifted(F.MakeTile(f.Skia.XYWHRect(45, 45, 10, 10), f.Skia.XYWHRect(0, 0, 100, 100), null))(5, 5), [255, 0, 0, 255]);
  assert.ok(F.MakeMagnifier(f.Skia.XYWHRect(0, 0, 50, 50), 2, 5, 1, 0, null));
  near(shifted(F.MakeDisplacementMap(0, 1, 0, F.MakeEmpty(), null))(50, 50), [0, 0, 0, 0], 255);
  const img = f.Skia.Surface.Make(4, 4);
  img.getCanvas().clear(f.Skia.Color('blue'));
  near(shifted(F.MakeImage(img.makeImageSnapshot(), null, f.Skia.XYWHRect(10, 10, 20, 20), 0, 0))(15, 15), [0, 0, 255, 255]);
  const rec = f.Skia.PictureRecorder();
  rec.beginRecording(f.Skia.XYWHRect(0, 0, 100, 100)).drawRect(f.Skia.XYWHRect(0, 0, 100, 100), paint(f, 'green'));
  near(shifted(F.MakePicture(rec.finishRecordingAsPicture(), f.Skia.XYWHRect(0, 0, 100, 100)))(5, 5), [0, 128, 0, 255]);
  assert.equal(F.MakeBlur(2, 2, 0, null).__typename__, 'ImageFilter');
});

test('image filters: Merge, and the six lighting filters', async () => {
  const f = await installed();
  const F = f.Skia.ImageFilter;
  const merged = draw(f, 100, 100, box(f, paint(f, 'red', (p) => p.setImageFilter(F.MakeMerge([F.MakeOffset(20, 0, null), F.MakeOffset(-20, 0, null)], null)))));
  near(merged(70, 50), [255, 0, 0, 255]);
  near(merged(30, 50), [255, 0, 0, 255]);
  near(merged(50, 50), [0, 0, 0, 0]);
  const white = f.Skia.Color('white'), at = { x: 50, y: 50, z: 20 }, up = { x: 0, y: 0, z: 1 };
  const lit = (filter) => draw(f, 100, 100, (c) => c.drawRect(f.Skia.XYWHRect(20, 20, 60, 60), paint(f, 'red', (p) => p.setImageFilter(filter))));
  const cases = {
    DistantLitDiffuse: [up, white, 1, 1],
    PointLitDiffuse: [at, white, 1, 1],
    SpotLitDiffuse: [at, { x: 50, y: 50, z: 0 }, 1, 90, white, 1, 1],
    DistantLitSpecular: [up, white, 1, 1, 10],
    PointLitSpecular: [at, white, 1, 1, 10],
    SpotLitSpecular: [at, { x: 50, y: 50, z: 0 }, 1, 90, white, 1, 1, 10],
  };
  for (const [name, args] of Object.entries(cases)) {
    const px = lit(F[`Make${name}`](...args, null, null));
    assert.ok(px(50, 50)[3] > 20, `${name}: the lit surface has alpha ${px(50, 50)}`);
  }
  // The same filter with a cropRect lights nothing outside it.
  const cropped = lit(F.MakeDistantLitDiffuse(up, white, 1, 1, null, f.Skia.XYWHRect(0, 0, 50, 100)));
  assert.ok(cropped(30, 50)[3] > 20 && cropped(70, 50)[3] === 0);
});

test('image filters: RuntimeShaderBuilder with MakeRuntimeShader and WithChildren', async () => {
  const f = await installed();
  const F = f.Skia.ImageFilter;
  const effect = f.Skia.RuntimeEffect.Make('uniform shader image; uniform float amount; uniform float2 pair; half4 main(float2 xy) { half4 c = image.eval(xy); return half4(c.b * amount, c.g, c.r * amount, c.a) + half4(0, 0, 0, pair.x * 0); }');
  assert.ok(effect);
  const builder = f.Skia.RuntimeShaderBuilder(effect);
  builder.setUniform('amount', [1]);
  builder.setUniform('nope', [1]); // unknown names and wrong sizes set nothing
  builder.setUniform('pair', [1, 2, 3]);
  const px = draw(f, 100, 100, box(f, paint(f, 'red', (p) => p.setImageFilter(F.MakeRuntimeShader(builder, 'image', null)))));
  near(px(50, 50), [0, 0, 255, 255]);
  const off = f.Skia.RuntimeShaderBuilder(effect);
  off.setUniform('amount', [0]);
  near(draw(f, 100, 100, box(f, paint(f, 'red', (p) => p.setImageFilter(F.MakeRuntimeShader(off, 'image', F.MakeOffset(10, 0, null))))))(60, 50), [0, 0, 0, 255], 255);
  // Children: two named shaders fed by filters.
  const two = f.Skia.RuntimeEffect.Make('uniform shader a; uniform shader b; half4 main(float2 xy) { return half4(a.eval(xy).r, b.eval(xy).g, 0, 1); }');
  const b2 = f.Skia.RuntimeShaderBuilder(two);
  const filter = F.MakeRuntimeShaderWithChildren(b2, 0, ['a', 'b'], [null, F.MakeOffset(0, 0, null)]);
  assert.ok(filter);
  assert.equal(F.MakeRuntimeShaderWithChildren(b2, 0, ['a', 'b'], [null]), null, 'names and inputs must pair up');
});

test('PathEffect.MakeCompose / MakeSum and Path.MakeFromText', async () => {
  const f = await installed({ fonts: hostFonts() });
  const PE = f.Skia.PathEffect;
  const line = (pe) => {
    const path = f.Skia.PathBuilder.Make().moveTo(10, 50).lineTo(90, 50).build();
    return draw(f, 100, 100, (c) => c.drawPath(path, paint(f, 'red', (p) => { p.setStyle(1); p.setStrokeWidth(6); p.setPathEffect(pe); })));
  };
  const count = (px) => { let k = 0; for (let y = 30; y < 70; y++) for (let x = 0; x < 100; x++) if (px(x, y)[3] > 0) k++; return k; };
  const dash = () => PE.MakeDash([10, 10], 0);
  const only = line(dash());
  near(only(15, 50), [255, 0, 0, 255]);
  near(only(25, 50), [0, 0, 0, 0]);
  // Skia dashing consumes the stroke, so two dashes do not add up: sum a dash with a discrete wobble.
  const sum = line(PE.MakeSum(dash(), PE.MakeDiscrete(5, 2, 1)));
  near(sum(15, 50), [255, 0, 0, 255]);
  assert.ok(count(sum) > count(only), 'the sum covers more than the dash alone');
  const comp = line(PE.MakeCompose(PE.MakeCorner(2), dash()));
  near(comp(15, 50), [255, 0, 0, 255]);
  near(comp(25, 50), [0, 0, 0, 0]);
  assert.equal(PE.MakeCompose(PE.MakeCorner(2), dash()).__typename__, 'PathEffect');

  const font = f.Skia.Font(f.Skia.FontMgr.System().matchFamilyStyle('System', { weight: 400 }), 24);
  const text = f.Skia.Path.MakeFromText('Hello', 10, 40, font);
  assert.equal(text.__typename__, 'Path');
  const b = text.getBounds();
  assert.ok(b.width > 30 && b.height > 10 && b.x >= 9 && b.y + b.height <= 45, `${b.x},${b.y},${b.width},${b.height}`);
  assert.equal(f.Skia.Path.MakeFromText('', 0, 0, font).getBounds().width, 0);
  assert.ok(f.Skia.Path.MakeFromText('é', 0, 30, font).getBounds().width > 0);
  // The path is a normal SkPath: it can be filled.
  near(draw(f, 100, 60, (c) => c.drawPath(text, paint(f, 'black')))(0, 0), [0, 0, 0, 0]);
});

test('Paragraph.getPath and extendedVisit', async () => {
  const f = await installed({ fonts: hostFonts() });
  const p = para(f, { text: 'Hello wrapped paragraph text' });
  p.layout(120);
  const lines = p.getLineMetrics().length;
  assert.ok(lines >= 2);
  const b = p.getPath(0).getBounds();
  assert.ok(b.width > 20 && b.height > 0, `${b.x},${b.y},${b.width},${b.height}`);
  assert.equal(p.getPath(99).getBounds().width, 0, 'a line out of range has an empty path');
  assert.equal(p.getPath(-1).getBounds().width, 0);
  const seen = [];
  let ends = 0;
  p.extendedVisit((line, info) => {
    if (info === null) { ends++; return; }
    seen.push(line);
    assert.ok(info.glyphs.length > 0 && Array.isArray(info.glyphs));
    assert.equal(info.positions.length, info.glyphs.length);
    assert.equal(typeof info.positions[0].x, 'number');
    assert.equal(info.bounds.length, info.glyphs.length);
    assert.equal(info.bounds[0].__typename__, 'Rect');
    assert.equal(info.utf8Starts.length, info.glyphs.length);
    assert.equal(info.font.getSize(), 20);
    assert.ok(info.advance.width > 0 && typeof info.origin.y === 'number' && typeof info.flags === 'number');
  });
  assert.ok(ends === lines && seen.includes(0) && seen.includes(lines - 1));
});

const SVG = '<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100"><rect width="50" height="100" fill="#f00"/><circle cx="75" cy="50" r="20" fill="#008000"/></svg>';

test('SVG: intrinsic size against the container, drawSvg(svg, w, h), data and assets', async () => {
  const f = await installed();
  const sized = f.Skia.SVG.MakeFromString(SVG);
  assert.equal(sized.width(), 100);
  assert.equal(sized.height(), 100);
  const big = draw(f, 200, 200, (c) => c.drawSvg(sized, 200, 200));
  near(big(75, 50), [0, 128, 0, 255]); // intrinsic 100x100 size: not scaled by the container
  assert.equal(sized.width(), 200, 'drawSvg sets the container size, as native');
  // Without a size the canvas is the container.
  const noSize = f.Skia.SVG.MakeFromString(SVG.replace(' width="100" height="100"', ''));
  near(draw(f, 200, 200, (c) => c.drawSvg(noSize))(150, 100), [0, 128, 0, 255]);
  const fromData = f.Skia.SVG.MakeFromData(f.Skia.Data.fromBytes(new TextEncoder().encode(SVG)));
  assert.equal(fromData.width(), 100);
  assert.equal(f.Skia.SVG.MakeFromString('not svg'), null);
  // Embedded images resolve by name from the assets map.
  const src = f.Skia.Surface.Make(4, 4);
  src.getCanvas().clear(f.Skia.Color('blue'));
  const png = src.makeImageSnapshot().encodeToBytes();
  const withImg = f.Skia.SVG.MakeFromString('<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="40"><image xlink:href="pic.png" width="40" height="40"/></svg>', undefined, { 'pic.png': f.Skia.Data.fromBytes(png) });
  near(draw(f, 40, 40, (c) => c.drawSvg(withImg, 40, 40))(20, 20), [0, 0, 255, 255]);
  sized.dispose();
  assert.doesNotThrow(() => sized.dispose(), 'disposing twice is fine');
});

test('SVG text draws only with a font manager: the system one gets the host fonts it names', async () => {
  const f = await installed({ fonts: hostFonts() });
  const svg = (attrs = '') => `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="50"><text x="2" y="35" font-size="30" ${attrs}>Hi</text></svg>`;
  const ink = (str, mgr) => { const px = draw(f, 200, 50, (c) => c.drawSvg(f.Skia.SVG.MakeFromString(str, mgr), 200, 50)); let n = 0; for (let y = 0; y < 50; y++) for (let x = 0; x < 200; x++) if (px(x, y)[3] > 0) n++; return n; };
  assert.equal(ink(svg()), 0, 'no font manager: nothing, as native');
  const system = ink(svg(), f.Skia.FontMgr.System());
  assert.ok(system > 20, `system manager: ${system}`);
  assert.ok(matches(f, 'Helvetica').length > 0, 'iOS: the default face is Helvetica');
  // A named family the host lacks falls back to the default; a weight is asked of the host.
  assert.ok(ink(svg('font-family="Nope"'), f.Skia.FontMgr.System()) > 20);
  assert.ok(ink(svg('style="font-family: Helvetica, sans-serif; font-weight: bold"'), f.Skia.FontMgr.System()) > 20);
  assert.ok(matches(f, 'Helvetica').some(([, q]) => q.weight === 700));
  // Families in a <style> block, double-quoted or not, are asked of the host too.
  const styled = `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="50"><style>text { font-family: "Brand Two", serif; } .b { font-family:Three }</style><text x="2" y="35" font-size="30">Hi</text></svg>`;
  assert.ok(ink(styled, f.Skia.FontMgr.System()) > 20);
  assert.ok(matches(f, 'Brand Two').length > 0 && matches(f, 'Three').length > 0);
  // (The fake host's bold is an uninstanced variable font whose OS/2 says 400, so the weight pick is not observable here.)
  ink(svg('font-weight="700"'), f.Skia.FontMgr.System());
  assert.ok(matches(f, 'Helvetica').some(([, q]) => q.weight === 700));
  // A user provider is used as it is: its family, nothing from the host.
  const user = userProvider(f, 'Brand');
  const before = f.calls.requests.length;
  assert.ok(ink(svg('font-family="Brand"'), user) > 20);
  assert.equal(f.calls.requests.length, before, 'the host is not asked for a user provider');
  assert.equal(ink(svg('font-family="Brand"'), undefined), 0);
});

test('without the OneSim CanvasKit, install says to fetch it; the library alone is not enough', async () => {
  const f = fixture({ canvaskitDir: '/nonexistent/canvaskit/out' });
  await f.skia.preload(SRC);
  assert.equal(f.skia.module.install(), false);
  assert.match(f.calls.unsupported[0][1], /frameworks\/react-native\/guest\/skia\/canvaskit\/fetch\.sh/);
  assert.equal(f.calls.unsupported[0][2], '@shopify/react-native-skia');
  // Stock canvaskit-wasm has no OneSim bindings: the same command.
  const stock = fixture({ canvaskitDir: new URL('./skia/node_modules/canvaskit-wasm/bin/full', import.meta.url).pathname });
  await stock.skia.preload(SRC);
  assert.equal(stock.skia.module.install(), false);
  assert.match(stock.calls.unsupported[0][1], /canvaskit\/fetch\.sh/);
  assert.match(stock.calls.unsupported[0][1], /lacks the OneSim bindings/);
});

test('makeImageFromView: the host draws the view, the guest decodes it at its pixel size', async () => {
  const f = await installed();
  // The host's answer: a 4 x 2 pixel PNG (a 2 x 1 point view at 2x), red.
  const surface = f.Skia.Surface.Make(4, 2);
  surface.getCanvas().clear(f.Skia.Color('#FF0000'));
  const png = Buffer.from(surface.makeImageSnapshot().encodeToBytes()).toString('base64');
  f.rt.view = ({ tag }) => {
    if (tag !== 3) throw new Error(`makeImageFromView: no view with tag ${tag} on screen`);
    return { png, width: 4, height: 2 };
  };
  const image = await f.Skia.Image.MakeImageFromViewTag('3'); // findNodeHandle's tag, as a number or a string
  assert.deepEqual([image.width(), image.height()], [4, 2]);
  assert.deepEqual(Array.from(image.readPixels(0, 0, image.getImageInfo())).slice(0, 4), [255, 0, 0, 255]);
  assert.deepEqual(f.calls.requests.at(-1), ['view.snapshot', { tag: 3 }]);
  await assert.rejects(f.Skia.Image.MakeImageFromViewTag(9), /no view with tag 9/);
});

test('data from URIs, and the parts that are not supported', async () => {
  const f = await installed();
  const data = await f.Skia.Data.fromURI('asset://x.png');
  assert.equal(Buffer.from(data.ref).toString(), 'bytes of asset://x.png');
  assert.throws(() => f.Skia.Video('a.mp4'), /Video is not supported/);
  assert.throws(() => f.Skia.getNativeDevice(), /getNativeDevice/);
  assert.ok(f.calls.unsupported.every(([m, , pkg]) => m === 'RNSkiaModule' && pkg === '@shopify/react-native-skia'));
});
