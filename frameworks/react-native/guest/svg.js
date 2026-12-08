// react-native-svg (issue #57): the host draws every `<Svg>` (protocol section H, react-native-svg).
//
// Its native views (`RNSVGSvgView` and the `RNSVG*` elements under it) go to the host in the tree like any other view;
// the host writes them out as SVG and draws them with resvg. This side does what the native views and modules do
// besides drawing:
//  - `RNSVGImage`: loads `src` with the guest's image loader, sends the file as `__simcoreImage`, fires `onLoad`.
//  - `onSvgLayout` (an element's `onLayout`): marked on the element (`onSvgLayout: true`) so the host frames it with
//    its client rect; fired when that rect changes.
//  - `RNSVGRenderableModule` (isPointInFill, getBBox, getCTM, ...): answered by the host from the last tree sent
//    (`svg.query`, synchronous like the iOS methods).
//  - `RNSVGSvgViewModule.toDataURL`: the host draws the Svg into a PNG (`svg.render`).
'use strict';

const SVG_VIEWS = new Set(['RNSVGSvgView', 'RNSVGSvgViewAndroid']);
// Every native view of react-native-svg 15 (`src/fabric`), for the guest's view registry.
const VIEWS = ['RNSVGSvgView', 'RNSVGSvgViewAndroid', 'RNSVGGroup', 'RNSVGPath', 'RNSVGRect', 'RNSVGCircle', 'RNSVGEllipse', 'RNSVGLine',
  'RNSVGText', 'RNSVGTSpan', 'RNSVGTextPath', 'RNSVGImage', 'RNSVGUse', 'RNSVGSymbol', 'RNSVGDefs', 'RNSVGClipPath', 'RNSVGMask',
  'RNSVGPattern', 'RNSVGLinearGradient', 'RNSVGRadialGradient', 'RNSVGMarker', 'RNSVGForeignObject', 'RNSVGFilter', 'RNSVGFeBlend',
  'RNSVGFeColorMatrix', 'RNSVGFeComposite', 'RNSVGFeFlood', 'RNSVGFeGaussianBlur', 'RNSVGFeMerge', 'RNSVGFeOffset'];

function createSvg(rt, h) {
  const { loadImage, log, unsupported, cfg } = h;
  const trees = new Map(); // Svg view tag -> the view as last sent
  const images = new Map(); // RNSVGImage tag -> { key, info?, err? }
  const laidOut = new Map(); // element tag -> last onSvgLayout rect

  // The outermost Svg view containing `tag` (the one the host draws).
  const svgOf = (tag) => {
    let found = null;
    for (let at = tag; at != null && rt.parents.has(at); at = rt.parents.get(at)) {
      const n = rt.nodes.get(at);
      if (n && SVG_VIEWS.has(n.viewName)) found = at;
    }
    return found;
  };

  function imageProps(n, props, after) {
    const src = props.src, uri = src && src.uri;
    if (!uri) { images.delete(n.reactTag); return; }
    let st = images.get(n.reactTag);
    if (!st || st.key !== uri) {
      const mine = (st = { key: uri });
      images.set(n.reactTag, mine);
      after.push(() => loadImage(uri, src.headers, { width: src.width, height: src.height }).then((info) => {
        if (images.get(n.reactTag) !== mine) return;
        mine.info = info;
        // RNSVGImage's onLoad: the image's size in pixels.
        rt.dispatch(rt.nodes.get(n.reactTag) || n, 'topLoad', { source: { width: info.width, height: info.height, uri } });
        rt.scheduleEmit();
      }, (e) => { mine.err = e; log(`react-native-svg image ${uri}: ${e && e.message || e}`); }));
    }
    if (st.info) props.__simcoreImage = st.info;
  }

  return {
    views: VIEWS,
    isSvgView: (name) => SVG_VIEWS.has(name),
    // Per-view props on the way out (scheduleEmit's `ser`).
    viewProps(n, props, after) {
      if (n.props.onSvgLayout) props.onSvgLayout = true; // a handler (Fabric keeps `true` in the props)
      if (n.viewName === 'RNSVGImage') imageProps(n, props, after);
    },
    // A serialized view: keep each Svg view's tree for the module queries.
    emitted(view) { if (SVG_VIEWS.has(view.component)) trees.set(+view.id, view); },
    prune(parents) {
      for (const t of trees.keys()) if (!parents.has(t)) trees.delete(t);
      for (const t of images.keys()) if (!parents.has(t)) images.delete(t);
      for (const t of laidOut.keys()) if (!parents.has(t)) laidOut.delete(t);
    },
    // `onSvgLayout`: the host frames such elements with their client rect (Svg view points, truncated like iOS).
    fireLayouts(frames) {
      for (const [tag, n] of rt.nodes) {
        if (!n.viewName.startsWith('RNSVG') || !n.props.onSvgLayout || !rt.parents.has(tag)) continue;
        const f = frames[tag], svg = svgOf(tag), sf = svg != null && frames[svg];
        if (!f || !sf) continue;
        const layout = { x: Math.trunc(f[0] - sf[0]), y: Math.trunc(f[1] - sf[1]), width: Math.trunc(f[2]), height: Math.trunc(f[3]) };
        const key = `${layout.x},${layout.y},${layout.width},${layout.height}`;
        if (laidOut.get(tag) === key) continue;
        laidOut.set(tag, key);
        rt.dispatch(n, 'topSvgLayout', { layout });
      }
    },
    // The host's answer for element `tag` (null when it is not in a drawn Svg).
    query(tag, method, options) {
      const svg = svgOf(Number(tag));
      const tree = svg != null && trees.get(svg);
      if (!tree) return null;
      const f = rt.frames[svg];
      const num = (v) => (typeof v === 'number' ? v : 0);
      const [width, height] = f ? [f[2], f[3]] : [num(tree.props.width), num(tree.props.height)];
      return rt.requestSync('svg.query', { tree, width, height, tag: Number(tag), method, options: options ?? null, __simcoreFonts: rt.rootProps.__simcoreFonts });
    },
    toDataURL(tag, options, callback) {
      const tree = trees.get(Number(tag));
      if (!tree) { log('RNSVGSvgViewModule.toDataURL: no Svg view with tag', tag); return; }
      const f = rt.frames[Number(tag)];
      let width = f ? f[2] : 0, height = f ? f[3] : 0;
      if (options != null) {
        if (typeof options.width !== 'number' || typeof options.height !== 'number') { log('Invalid width or height given to toDataURL'); return; }
        width = Math.trunc(options.width); height = Math.trunc(options.height);
      }
      rt.request('svg.render', { tree, width, height, scale: cfg.scale, appearance: rt.appearance, __simcoreFonts: rt.rootProps.__simcoreFonts })
        .then((b64) => callback?.(b64), (e) => { log('toDataURL:', e && e.message || e); callback?.(); });
    },
    // TurboModules (`src/fabric/NativeSvg*Module.ts`).
    renderable() {
      const self = this;
      const q = (tag, method, options, fallback) => { const r = self.query(tag, method, options); return r == null ? fallback : r; };
      const point = (o) => o && typeof o.x === 'number' && typeof o.y === 'number';
      return {
        isPointInFill: (tag, o) => point(o) ? !!q(tag, 'isPointInFill', o, false) : false,
        isPointInStroke: (tag, o) => point(o) ? !!q(tag, 'isPointInStroke', o, false) : false,
        getTotalLength: (tag) => q(tag, 'getTotalLength', null, 0),
        getPointAtLength: (tag, o) => q(tag, 'getPointAtLength', { length: Number(o?.length) || 0 }, null),
        getBBox: (tag, o) => q(tag, 'getBBox', o ?? {}, null),
        getCTM: (tag) => q(tag, 'getCTM', null, null),
        getScreenCTM: (tag) => q(tag, 'getScreenCTM', null, null),
        // iOS implements it as a no-op: the promise never settles. (Android reads a raw resource.)
        getRawResource: (name) => { unsupported('RNSVGRenderableModule', `getRawResource(${JSON.stringify(name)})`); return new Promise(() => {}); },
      };
    },
    svgView() { return { toDataURL: (tag, options, callback) => this.toDataURL(tag, options, callback) }; },
  };
};
module.exports = createSvg;
module.exports.VIEWS = VIEWS;
