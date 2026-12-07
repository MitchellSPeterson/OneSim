// react-native-skia wire test (issue #192) against examples/expo-skia: the guest installs SkiaApi on CanvasKit, draws
// each <Canvas> for the frame the host lays it out at, and sends the PNG in `__simcoreSkia` (protocol section H).
// Needs: npm ci --prefix examples/expo-skia, npm ci --prefix frameworks/react-native/guest/skia, cargo build -p onesim-cli.
//   node frameworks/react-native/guest/run-skia.mjs [port]
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { root, run, startHost, startMetro, walk } from './lib.mjs';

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
    // The screen snapshots its first canvas after 300 ms: lay every canvas out at once.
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
  if (h.errors.length) throw new Error(`errors: ${h.errors.join('\n')}`);
  console.log('PASS react-native-skia');
}, 300000);
