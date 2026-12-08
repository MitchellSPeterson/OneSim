// react-native-svg wire test (issue #57) against examples/expo-svg: the RNSVG* views reach the host in the tree, the
// element methods (getBBox, isPointInFill, getCTM, ...) and Svg.toDataURL are answered by the host (`svg.query`,
// `svg.render`), and the native events (onSvgLayout, RNSVGImage onLoad, onPress on shapes) reach the app.
// Needs: npm ci --prefix examples/expo-svg, cargo build -p onesim-cli.
//   node frameworks/react-native/guest/run-svg.mjs [port]
import { root, run, startHost, startMetro, walk } from './lib.mjs';

const port = Number(process.argv[2]) || 8098;
const find = (tree, component) => { const out = []; walk(tree, (v) => v.component === component && out.push(v)); return out; };
const probe = (h) => { const m = /probe:(\{.*\})/.exec(h.text); return m ? JSON.parse(m[1]) : {}; };
const near = (a, b, what, eps = 0.01) => { if (Math.abs(a - b) > eps) throw new Error(`${what}: ${a}, expected ${b}`); };
const rect = (r, [x, y, w, hgt], what) => { near(r.x, x, `${what}.x`); near(r.y, y, `${what}.y`); near(r.width, w, `${what}.width`); near(r.height, hgt, `${what}.height`); };

run(async () => {
  await startMetro(`${root}examples/expo-svg`, port);
  const h = startHost({ SIMCORE_METRO_URL: `http://localhost:${port}`, SIMCORE_SCALE: '3', SIMCORE_FALLBACK: '1', SIMCORE_LAUNCH_URL: 'exposvg://probe' });
  await h.until(() => h.tree && h.text.includes('probe:'), 'the probe screen', 120000);
  const mods = h.modules.flat();
  for (const name of ['RNSVGRenderableModule', 'RNSVGSvgViewModule', 'RNSVGSoundModule'])
    if (!mods.some((m) => m.name === name && m.status === 'implemented')) throw new Error(`${name} not listed`);

  // The tree: one Svg view with the elements under it, props as react-native-svg sends them.
  const [svg] = find(h.tree, 'RNSVGSvgView');
  if (!svg) throw new Error('no RNSVGSvgView');
  if (svg.props.vbWidth !== 240 || svg.props.vbHeight !== 160) throw new Error(`viewBox props ${JSON.stringify(svg.props)}`);
  const rects = find(svg, 'RNSVGRect');
  if (rects.length !== 2 || !find(svg, 'RNSVGCircle').length || !find(svg, 'RNSVGPath').length || !find(svg, 'RNSVGGroup').length) throw new Error('missing elements');
  // onLayout on an element: marked for the host (it frames the element with its client rect).
  if (rects[0].props.onSvgLayout !== true) throw new Error(`onSvgLayout not marked: ${JSON.stringify(rects[0].props)}`);

  // RNSVGImage: loaded by the guest, sent as `__simcoreImage`, onLoad with the image's pixel size.
  await h.until(() => find(h.tree, 'RNSVGImage')[0]?.props.__simcoreImage?.path, 'the loaded RNSVGImage');
  const img = find(h.tree, 'RNSVGImage')[0].props.__simcoreImage;
  if (img.width !== 8 || img.height !== 6) throw new Error(`image ${JSON.stringify(img)}`);
  await h.until(() => probe(h).load, 'RNSVGImage onLoad');
  const load = probe(h).load;
  if (load.width !== 8 || load.height !== 6 || !/dot\.png|assets/.test(load.uri)) throw new Error(`onLoad ${JSON.stringify(load)}`);

  // onSvgLayout: the element's frame (its client rect, from the host's layout) relative to the Svg view, truncated.
  h.send({ type: 'layout', frames: { [svg.id]: [10, 100, 360, 240], [rects[0].id]: [40.7, 130.2, 90.9, 60] } });
  await h.until(() => probe(h).layout, 'onSvgLayout');
  rect(probe(h).layout, [30, 30, 90, 60], 'layout');
  // The same frame again fires nothing; a new one fires again.
  const events = h.versions.length;
  h.send({ type: 'layout', frames: { [rects[0].id]: [40.7, 130.2, 90.9, 60] } });
  await new Promise((r) => setTimeout(r, 300));
  if (h.versions.length !== events) throw new Error('an unchanged element frame fired onSvgLayout');
  h.send({ type: 'layout', frames: { [rects[0].id]: [50, 140, 90, 60] } });
  await h.until(() => probe(h).layout?.x === 40, 'onSvgLayout after a move');

  // The element methods, answered synchronously by the host.
  h.tap('Run probe');
  await h.until(() => probe(h).png, 'the probe answers');
  const p = probe(h);
  rect(p.bbox, [20, 20, 60, 40], 'rect getBBox');
  rect(p.ringFill, [130, 20, 40, 40], 'circle getBBox fill');
  rect(p.ringAll, [125, 15, 50, 50], 'circle getBBox fill+stroke');
  if (JSON.stringify(p.inFill) !== '[true,false,true]') throw new Error(`isPointInFill ${JSON.stringify(p.inFill)}`);
  if (JSON.stringify(p.inStroke) !== '[true,false]') throw new Error(`isPointInStroke ${JSON.stringify(p.inStroke)}`);
  near(p.length, 150, 'getTotalLength');
  near(p.points[0].x, 60, 'point 50 x'); near(p.points[0].y, 100, 'point 50 y'); near(p.points[0].angle, 0, 'point 50 angle');
  near(p.points[1].x, 110, 'point 125 x'); near(p.points[1].y, 125, 'point 125 y'); near(p.points[1].angle, Math.PI / 2, 'point 125 angle');
  // getCTM: the element's transform to the Svg view (viewBox scale 1.5, then the group's translate and scale).
  const m = p.ctm;
  [[m.a, 3], [m.b, 0], [m.c, 0], [m.d, 3], [m.e, 300], [m.f, 150]].forEach(([v, e], i) => near(v, e, `getCTM[${i}]`));
  // toDataURL({width: 100, height: 50}): a PNG of that size in points at the device scale.
  const png = Buffer.from(p.png, 'base64');
  if (png.toString('latin1', 1, 4) !== 'PNG') throw new Error('toDataURL is not a PNG');
  if (png.readUInt32BE(16) !== 300 || png.readUInt32BE(20) !== 150) throw new Error(`toDataURL ${png.readUInt32BE(16)}x${png.readUInt32BE(20)}`);

  // onPress on shapes: a touch on an element's tag reaches its handler (the host picks the tag by the shape).
  h.tap('Touch');
  await h.until(() => h.text.includes('circle 0 · square 0 · group 0'), 'the Touch screen');
  const circle = find(h.tree, 'RNSVGCircle')[0];
  const ts = Date.now();
  h.send({ type: 'touch', phase: 'start', tag: +circle.id, x: 90, y: 300, lx: 5, ly: 5, timestamp: ts });
  setTimeout(() => h.send({ type: 'touch', phase: 'end', tag: +circle.id, x: 90, y: 300, lx: 5, ly: 5, timestamp: ts + 60 }), 60);
  await h.until(() => h.text.includes('circle 1 · square 0'), 'onPress on the circle');
  const group = find(h.tree, 'RNSVGGroup').find((g) => g.props.responsible); // not the Svg's own root group
  if (!group) throw new Error('no responsible RNSVGGroup');
  h.send({ type: 'touch', phase: 'start', tag: +group.id, x: 90, y: 400, lx: 5, ly: 5, timestamp: ts + 200 });
  setTimeout(() => h.send({ type: 'touch', phase: 'end', tag: +group.id, x: 90, y: 400, lx: 5, ly: 5, timestamp: ts + 260 }), 60);
  await h.until(() => h.text.includes('group 1'), 'onPress on the group');

  if (h.errors.length) throw new Error(`errors: ${h.errors.join('\n')}`);
  console.log('PASS react-native-svg');
}, 300000);
