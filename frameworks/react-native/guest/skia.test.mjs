// react-native-skia in the guest (skia.js, issue #192): install, the view registry, drawing for the host's frames,
// sizes, snapshots, recorders, fonts and the unsupported parts. Needs `npm ci --prefix frameworks/react-native/guest/skia`.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const createSkia = require('./skia.js');
const SRC = 'TurboModuleRegistry.getEnforcing("RNSkiaModule")';
const pngSize = (file) => { const b = fs.readFileSync(file); return [b.readUInt32BE(16), b.readUInt32BE(20)]; };

function fixture({ fonts = null, families = ['System', 'Inter'], scale = 2, platform = 'ios' } = {}) {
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
  };
  const h = {
    node: { Buffer },
    log() {},
    sendError: (e) => calls.errors.push(e),
    unsupported: (m, what, pkg) => { calls.unsupported.push([m, what, pkg]); return new Error(`${m}.${what} is not supported (${pkg})`); },
    cfg: { scale, platform },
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
  const f = await installed({ fonts: (p) => (p.family === 'Nope' ? null : { data: inter.toString('base64'), family: 'Inter' }) });
  const mgr = f.Skia.FontMgr.System();
  assert.equal(mgr.countFamilies(), 2);
  assert.equal(mgr.getFamilyName(0), 'System');
  assert.throws(() => mgr.getFamilyName(2), /out of bounds/);
  assert.throws(() => mgr.getFamilyName(-1), /out of bounds/);
  assert.equal(f.calls.requests.filter(([m]) => m === 'font.families').length, 1, 'the family list is asked once');
  assert.equal(mgr.matchFamilyStyle('Nope', { weight: 400 }), null);
  {
    const bold = mgr.matchFamilyStyle('System', { weight: 700, width: 5, slant: 1 });
    assert.ok(bold);
    const req = f.calls.requests.find(([m, p]) => m === 'font.match' && p.weight === 700)[1];
    assert.deepEqual(req, { family: 'System', weight: 700, italic: true, platform: 'ios' });
    assert.equal(mgr.matchFamilyStyle('System', { weight: 700, slant: 1 }), bold, 'typefaces are cached');
    const font = f.Skia.Font(undefined, 17);
    assert.ok(font.getGlyphIDs('Hi').every((g) => g > 0), 'the system typeface has the glyphs');
  }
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
  // matchFont's default family is System: nothing drawn, as on the device.
  assert.equal(f.Skia.Font(undefined, 17).measureText('abc').width, 0);
  assert.ok(f.calls.requests.every(([, p]) => p.platform === 'android'));
});

test('data from URIs, and the parts that are not supported', async () => {
  const f = await installed();
  const data = await f.Skia.Data.fromURI('asset://x.png');
  assert.equal(Buffer.from(data.ref).toString(), 'bytes of asset://x.png');
  assert.throws(() => f.Skia.Video('a.mp4'), /Video is not supported/);
  assert.throws(() => f.Skia.getNativeDevice(), /getNativeDevice/);
  await assert.rejects(f.Skia.Image.MakeImageFromViewTag(3), /MakeImageFromViewTag/);
  assert.ok(f.calls.unsupported.every(([m, , pkg]) => m === 'RNSkiaModule' && pkg === '@shopify/react-native-skia'));
});
