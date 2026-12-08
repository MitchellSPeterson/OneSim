// react-native-skia wire test (issue #192) against examples/expo-skia: the guest installs SkiaApi on CanvasKit, draws
// each <Canvas> for the frame the host lays it out at, and sends the PNG in `__simcoreSkia` (protocol section H).
// Needs: npm ci --prefix examples/expo-skia, npm ci --prefix frameworks/react-native/guest/skia, cargo build -p onesim-cli.
//   node frameworks/react-native/guest/run-skia.mjs [port]
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { onesimBin, root, run, sleep, startHost, startMetro, walk } from './lib.mjs';

// The drawn PNGs are read back with OneSim's CanvasKit.
const ckDir = `${root}frameworks/react-native/guest/skia/canvaskit/out`;
const CK = await createRequire(import.meta.url)(`${ckDir}/canvaskit.js`)({ locateFile: (f) => `${ckDir}/${f}` });

const port = Number(process.argv[2]) || 8097;
const canvases = (tree) => { const out = []; walk(tree, (v) => v.component === 'SkiaPictureView' && out.push(v)); return out; };
// PNG header: width and height in pixels.
const pngSize = (file) => { const b = readFileSync(file); return [b.readUInt32BE(16), b.readUInt32BE(20)]; };
const drawn = (v) => v.props.__simcoreSkia?.path;

run(async () => {
  await startMetro(`${root}examples/expo-skia`, port);
  const scale = 3;
  const h = startHost({ SIMCORE_METRO_URL: `http://localhost:${port}`, SIMCORE_SCALE: String(scale), SIMCORE_FALLBACK: '1' });
  // The guest has no frame for the canvas until the host lays it out: it says so (0 x 0, no bitmap).
  await h.until(() => h.tree && canvases(h.tree).length === 1, 'a SkiaPictureView', 120000);
  const first = canvases(h.tree)[0];
  if (!first.props.nativeID) throw new Error('SkiaPictureView without nativeID');
  const wire = first.props.__simcoreSkia;
  if (!wire || wire.width !== 0 || wire.height !== 0 || wire.path) throw new Error(`before layout: ${JSON.stringify(wire)}`);
  if (wire.scale !== scale) throw new Error(`scale ${wire.scale}`);
  let tag = first.id;

  // The host lays it out: the guest draws for that size and answers with the bitmap.
  const layout = (w, hgt) => h.send({ type: 'layout', frames: { [tag]: [24, 128, w, hgt] } });
  layout(354, 354);
  await h.until(() => drawn(canvases(h.tree)[0]), 'the drawn canvas');
  let s = canvases(h.tree)[0].props.__simcoreSkia;
  if (s.width !== 354 || s.height !== 354) throw new Error(`drawn for ${s.width}x${s.height}`);
  const [pw, ph] = pngSize(s.path);
  if (pw !== 354 * scale || ph !== 354 * scale) throw new Error(`bitmap ${pw}x${ph}`);
  if (!h.modules.flat().some((m) => m.name === 'RNSkiaModule' && m.status === 'implemented')) throw new Error('RNSkiaModule not listed');

  // A resize draws again; the same size does not.
  const versions = h.versions.length;
  layout(354, 354);
  await new Promise((r) => setTimeout(r, 300));
  if (h.versions.length !== versions) throw new Error('an unchanged frame emitted a tree');
  layout(200, 100);
  await h.until(() => canvases(h.tree)[0].props.__simcoreSkia.width === 200, 'the resized canvas');
  s = canvases(h.tree)[0].props.__simcoreSkia;
  if (pngSize(s.path).join('x') !== '600x300') throw new Error(`resized bitmap ${pngSize(s.path)}`);
  // An empty frame: nothing to draw, the size is still answered.
  layout(0, 0);
  await h.until(() => canvases(h.tree)[0].props.__simcoreSkia.width === 0, 'the empty canvas');
  if (canvases(h.tree)[0].props.__simcoreSkia.path) throw new Error('an empty frame has a bitmap');
  layout(354, 354);
  await h.until(() => drawn(canvases(h.tree)[0]) && canvases(h.tree)[0].props.__simcoreSkia.width === 354, 'redrawn');

  // Every screen draws without errors (paths, paint, text with system and file fonts).
  // A new screen mounts a new canvas (new tag and nativeID): it waits for its frame like the first.
  const content = (v) => createHash('sha1').update(readFileSync(drawn(v))).digest('hex');
  const pngs = new Set([content(canvases(h.tree)[0])]);
  for (const screen of ['Paths', 'Paint', 'Text', 'Images', 'Gradients', 'Shaders', 'Filters', 'Effects', 'Paragraph', 'SVG', 'Snapshot', 'Shapes']) {
    const old = tag, heights = screen === 'Snapshot' ? [160, 194] : [354]; // Snapshot: two canvases
    h.tap(screen);
    await h.until(() => canvases(h.tree).length === heights.length && canvases(h.tree)[0].id !== old, `${screen} mounted`);
    tag = canvases(h.tree)[0].id;
    // The screen snapshots its first canvas after 1 s: lay every canvas out at once.
    let y = 128;
    h.send({ type: 'layout', frames: Object.fromEntries(canvases(h.tree).map((c, i) => { const f = [c.id, [24, y, 354, heights[i]]]; y += heights[i]; return f; })) });
    await h.until(() => canvases(h.tree).every(drawn), `${screen} drawn`);
    if (screen === 'Text' || screen === 'Paragraph') { // useFont loads its file asynchronously: the canvas draws again once the font is in
      const before = drawn(canvases(h.tree)[0]);
      await h.until(() => drawn(canvases(h.tree)[0]) !== before, 'the Roboto text', 10000);
    }
    pngs.add(content(canvases(h.tree)[0]));
  }
  // Shapes again draws what it drew first (same pixels); every other screen differs.
  if (pngs.size !== 12) throw new Error(`expected 12 distinct drawings, got ${pngs.size}`);

  // Reanimated-driven screens (Skia objects in worklets and shared values, mapper redraws, frame callbacks, animated
  // images, textures): each settles on its device end state (this host runs a live clock; the manual-clock frames are
  // checked below).
  const rgbOf = (file, x, y) => {
    const img = CK.MakeImageFromEncoded(readFileSync(file));
    const px = img.readPixels(Math.round(x * scale), Math.round(y * scale), { width: 1, height: 1, colorType: CK.ColorType.RGBA_8888, alphaType: CK.AlphaType.Unpremul, colorSpace: CK.ColorSpace.SRGB });
    img.delete();
    return Array.from(px.slice(0, 3));
  };
  const rgb = (x, y) => rgbOf(drawn(canvases(h.tree)[0]), x, y);
  // `want` null: anything but the white background.
  const near = (a, b) => (b ? a.every((v, i) => Math.abs(v - b[i]) <= 3) : !a.every((v) => v >= 252));
  const expect = (screen, x, y, want) => { const got = rgb(x, y); if (!near(got, want)) throw new Error(`${screen} (${x}, ${y}): ${got} instead of ${want} (${drawn(canvases(h.tree)[0])})`); };
  // Waits until the canvas has not changed for 600 ms (the animations are over).
  const settled = async (what) => {
    for (let last = null, since = Date.now(), end = Date.now() + 15000; Date.now() < end; await sleep(50)) {
      const now = drawn(canvases(h.tree)[0]);
      if (now !== last) { last = now; since = Date.now(); } else if (now && Date.now() - since > 600) return;
    }
    throw new Error(`${what} did not settle`);
  };
  const BLUE = [0, 122, 255], PINK = [255, 45, 85], ORANGE = [255, 149, 0], INDIGO = [88, 86, 214], GREY6 = [242, 242, 247], RED = [255, 59, 48];
  const checks = {
    Timing: [[260, 50, BLUE]], // withTiming 0 -> 1: the circle moved, turned blue
    // useClock past 1200 ms: the tilted square, the circle at the end of its vector interpolation; usePointBuffer's
    // `point.x = ...` changes nothing (SkPoint is read-only natively): the points stay at the origin.
    Clock: [[76, 76, INDIGO], [300, 300, BLUE], [2, 2, [28, 28, 30]]],
    Gesture: [[197, 177, BLUE]],
    // The play-once GIF ends on its last (blue) frame; the paused one stays on the frame its first callback decoded.
    Textures: [[96, 76, BLUE], [210, 76, ORANGE], [255, 200, ORANGE], [280, 290, INDIGO]],
    // The sprite sheet's red tile at 0.8 scale, and the RSXform buffer's first tile once its timing ended (angle 0).
    Atlas: [[48, 52, RED], [43, 253, RED]],
    // Per-vertex colours (triangles, strip, indexed fan), a textured triangle and a coons patch: painted, not white.
    Vertices: [[60, 60, null], [260, 45, null], [90, 270, null], [230, 250, null], [262, 135, null]],
    // Skottie frame 0 (the square at its start) and the clock-driven copy on frame 59 (the square at its end).
    Skottie: [[36, 36, INDIGO], [241, 294, INDIGO]],
  };
  const gestures = async () => {
    // Gesture: a pan moves the circle by exactly the drag (the line follows); a tap moves it to the tap point, pink.
    let ts = Date.now();
    const touch = (phase, lx, ly) => h.send({ type: 'touch', phase, tag: +tag, x: 24 + lx, y: 128 + ly, lx, ly, timestamp: (ts = Math.max(ts + 16, Date.now())) });
    touch('start', 177, 177);
    for (let i = 1; i <= 8; i++) touch('move', 177 + 10 * i, 177 - 7.5 * i);
    touch('end', 257, 117);
    await sleep(100);
    await settled('the pan');
    expect('Gesture after the pan', 257, 117, BLUE);
    expect('Gesture after the pan', 197 + 30, 177 + 30, GREY6);
    touch('start', 100, 260);
    await sleep(50);
    touch('end', 100, 260);
    await sleep(100);
    await settled('the tap');
    expect('Gesture after the tap', 100, 260, PINK);
  };
  for (const screen of Object.keys(checks)) {
    const old = tag;
    h.tap(screen);
    await h.until(() => canvases(h.tree).length === 1 && canvases(h.tree)[0].id !== old, `${screen} mounted`);
    tag = canvases(h.tree)[0].id;
    layout(354, 354);
    await h.until(() => drawn(canvases(h.tree)[0]), `${screen} drawn`);
    await settled(screen);
    // An asset (the GIF, an image) can arrive after the canvas went quiet on a slow machine: give it time to show up.
    const matches = () => checks[screen].every(([x, y, want]) => near(rgb(x, y), want));
    for (const end = Date.now() + 15000; !matches() && Date.now() < end; ) await sleep(100);
    await settled(screen);
    for (const [x, y, want] of checks[screen]) expect(screen, x, y, want);
    pngs.add(content(canvases(h.tree)[0]));
    if (screen === 'Gesture') await gestures();
  }
  if (pngs.size !== 19) throw new Error(`expected 19 distinct drawings, got ${pngs.size}`);
  if (h.errors.length) throw new Error(`errors: ${h.errors.join('\n')}`);
  h.kill();

  // Mid-animation frames on the session clock (issue #201): with a manual clock a screen draws exactly what `--wait`
  // asks for, the same every time, and two waits of 150 draw what one of 300 does.
  const frameAt = async (screen, waits) => {
    const m = startHost({ SIMCORE_METRO_URL: `http://localhost:${port}`, SIMCORE_SCALE: String(scale), SIMCORE_FALLBACK: '1' }, null, { clock: 'manual' });
    const canvas = () => m.tree && canvases(m.tree)[0];
    const lay = () => m.send({ type: 'layout', frames: { [canvas().id]: [24, 128, 354, 354] } });
    await m.until(() => canvas(), 'a canvas', 120000);
    lay();
    await m.until(() => drawn(canvas()), 'the first canvas drawn');
    const first = canvas().id;
    m.tap(screen);
    await m.until(() => canvas() && canvas().id !== first, `${screen} mounted`);
    lay();
    await m.until(() => drawn(canvas()), `${screen} drawn`);
    await m.advance(0);
    for (const w of waits) await m.advance(w);
    await sleep(300); // the last tick's redraw
    if (m.errors.length) throw new Error(`errors: ${m.errors.join('\n')}`);
    const file = drawn(canvas());
    m.kill();
    return { file, bytes: readFileSync(file) };
  };
  // withTiming(1, 600 ms, Easing.out(cubic)) at 300 ms: p = 1 - 0.5^3 = 0.875, the circle at cx 232.5 with r 33.75.
  const t0 = await frameAt('Timing', []), t300 = await frameAt('Timing', [300]);
  const t300b = await frameAt('Timing', [300]), t150 = await frameAt('Timing', [150, 150]), tEnd = await frameAt('Timing', [700]);
  if (!t300.bytes.equals(t300b.bytes)) throw new Error('Timing at 300 ms drew two different frames');
  if (!t300.bytes.equals(t150.bytes)) throw new Error('Timing: two waits of 150 differ from one of 300');
  if (t300.bytes.equals(t0.bytes) || t300.bytes.equals(tEnd.bytes)) throw new Error('Timing at 300 ms is not mid-animation');
  const WHITE = [255, 255, 255];
  for (const [f, at, want] of [[t0, 0, WHITE], [t300, 300, null], [tEnd, 700, WHITE]]) {
    const got = rgbOf(f.file, 205, 50); // inside the circle only at 300 ms
    if (want ? !near(got, want) : near(got, WHITE)) throw new Error(`Timing at ${at} ms (205, 50): ${got} (${f.file})`);
  }
  if (!near(rgbOf(tEnd.file, 260, 50), BLUE)) throw new Error(`Timing settled: ${rgbOf(tEnd.file, 260, 50)}`);
  // useClock: the frame at 300 ms (t = 0.25) is the same every time, and differs from the start and the end (1200 ms).
  const c300 = await frameAt('Clock', [300]), c300b = await frameAt('Clock', [150, 150]);
  const c0 = await frameAt('Clock', []), cEnd = await frameAt('Clock', [1300]);
  if (!c300.bytes.equals(c300b.bytes)) throw new Error('Clock at 300 ms differs between --wait 300 and --wait 150 --wait 150');
  if (c300.bytes.equals(c0.bytes) || c300.bytes.equals(cEnd.bytes)) throw new Error('Clock at 300 ms is not mid-animation');

  // makeImageFromView needs the host's scene (`view.snapshot`), so it runs through the Rust host: the copy of the view in
  // the second canvas shows the view's indigo card, its Text and both circles, the Canvas one included.
  const shotFile = join(tmpdir(), `onesim-viewshot-${process.pid}.png`);
  const r = spawnSync(onesimBin(), ['expo', '--url', `http://localhost:${port}`, '--device', 'iphone-18-pro', '--click', 'ViewShot', '--wait', '1500', '--screenshot', shotFile], { encoding: 'utf8', timeout: 180000, env: { ...process.env, SIMCORE_FALLBACK: '1' } });
  if (r.status !== 0) throw new Error(`onesim expo --click ViewShot: ${r.stderr.slice(-2000)}`);
  // Screen points: the view sits at (24, 290 + 42 · header rows); its copy is drawn 1:1 at (32, 430) in the canvas below.
  const screen = (x, y) => { const img = CK.MakeImageFromEncoded(readFileSync(shotFile)); const px = img.readPixels(x * 3, y * 3, { width: 1, height: 1, colorType: CK.ColorType.RGBA_8888, alphaType: CK.AlphaType.Unpremul, colorSpace: CK.ColorSpace.SRGB }); img.delete(); return Array.from(px.slice(0, 3)); };
  const view = { x: 24, y: 290 }, copy = { x: 32, y: 430 };
  for (const [dx, dy, want, what] of [[150, 100, INDIGO, 'card'], [32, 64, ORANGE, 'View circle'], [80, 64, [52, 199, 89], 'Canvas circle']]) {
    for (const [o, where] of [[view, 'view'], [copy, 'snapshot']]) {
      const got = screen(o.x + dx, o.y + dy);
      if (!near(got, want)) throw new Error(`ViewShot ${where} ${what} at (${o.x + dx}, ${o.y + dy}): ${got} instead of ${want} (${shotFile})`);
    }
  }
  console.log('PASS react-native-skia');
}, 300000);
