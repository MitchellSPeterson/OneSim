// Smoke test for the custom CanvasKit (out/canvaskit.js). `node smoke.mjs` exits 0 on success.
// OUT_DIR overrides the build output dir; FONT_PATH overrides the TTF used for Paragraph tests.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const out = process.env.OUT_DIR || path.join(here, 'out');
const require = createRequire(import.meta.url);
const CK = await require(path.join(out, 'canvaskit.js'))({ locateFile: (f) => path.join(out, f) });

const NAMES = [
  'IF_Blur', 'IF_ColorFilter', 'IF_Offset', 'IF_DisplacementMap', 'IF_Shader', 'IF_DropShadow',
  'IF_DropShadowOnly', 'IF_Erode', 'IF_Dilate', 'IF_Blend', 'IF_Arithmetic', 'IF_Crop', 'IF_Empty',
  'IF_Image', 'IF_Magnifier', 'IF_MatrixConvolution', 'IF_MatrixTransform', 'IF_Merge', 'IF_Picture',
  'IF_Tile', 'IF_DistantLitDiffuse', 'IF_PointLitDiffuse', 'IF_SpotLitDiffuse', 'IF_DistantLitSpecular',
  'IF_PointLitSpecular', 'IF_SpotLitSpecular', 'IF_RuntimeShader', 'IF_RuntimeShaderWithChildren',
  'PE_Compose', 'PE_Sum', 'Path_MakeFromText', 'Paragraph_getPath', 'Paragraph_extendedVisit',
  'SVG_MakeFromString', 'SVG_MakeFromData', 'Canvas_drawSvg',
];
for (const n of NAMES) assert.equal(typeof CK['_onesim_' + n], 'function', `missing _onesim_${n}`);
const O = (n) => CK['_onesim_' + n];

const W = 100;
const H = 100;
const RED = CK.Color(255, 0, 0, 1);
const BLUE = CK.Color(0, 0, 255, 1);
const GREEN = CK.Color(0, 128, 0, 1);
const WHITE = CK.Color(255, 255, 255, 1);

function render(draw, w = W, h = H) {
  const surface = CK.MakeSurface(w, h);
  assert.ok(surface, 'MakeSurface');
  const canvas = surface.getCanvas();
  canvas.clear(CK.TRANSPARENT);
  draw(canvas);
  surface.flush();
  const img = surface.makeImageSnapshot();
  const px = img.readPixels(0, 0, {
    width: w, height: h, colorType: CK.ColorType.RGBA_8888, alphaType: CK.AlphaType.Unpremul,
    colorSpace: CK.ColorSpace.SRGB,
  });
  img.delete();
  surface.delete();
  return (x, y) => Array.from(px.subarray((y * w + x) * 4, (y * w + x) * 4 + 4));
}
const near = (got, want, tol = 3, msg = '') => {
  assert.ok(got.every((v, i) => Math.abs(v - want[i]) <= tol), `${msg} got [${got}] want [${want}]`);
};
function withFilter(filter, draw) {
  const p = new CK.Paint();
  p.setColor(RED);
  p.setImageFilter(filter);
  const r = render((c) => draw(c, p));
  p.delete();
  return r;
}
const rect10 = (c, p) => c.drawRect(CK.XYWHRect(45, 45, 10, 10), p);
let n = 0;
const test = (name, fn) => { fn(); n++; console.log('ok', name); };

test('Merge of two offsets (+ crop arg accepted)', () => {
  const f = O('IF_Merge')([O('IF_Offset')(20, 0, null, null), O('IF_Offset')(-20, 0, null, null)], null);
  const px = withFilter(f, rect10);
  near(px(70, 50), [255, 0, 0, 255]);
  near(px(30, 50), [255, 0, 0, 255]);
  near(px(50, 50), [0, 0, 0, 0]);
});

test('Merge of two drop-shadow-only filters', () => {
  const s1 = O('IF_DropShadowOnly')(25, 0, 0, 0, BLUE, null, null);
  const s2 = O('IF_DropShadowOnly')(-25, 0, 0, 0, GREEN, null, null);
  const px = withFilter(O('IF_Merge')([s1, s2], null), rect10);
  near(px(75, 50), [0, 0, 255, 255]);
  near(px(25, 50), [0, 128, 0, 255]);
  near(px(50, 50), [0, 0, 0, 0]);
  const both = withFilter(O('IF_DropShadow')(25, 0, 0, 0, BLUE, null, null), rect10);
  near(both(50, 50), [255, 0, 0, 255]);
  near(both(75, 50), [0, 0, 255, 255]);
});

test('cropRect is honoured (Offset, Blur)', () => {
  const crop = Float32Array.of(0, 0, 60, 100);
  const px = withFilter(O('IF_Offset')(10, 0, null, crop), rect10);
  near(px(57, 50), [255, 0, 0, 255]); // shifted rect spans 55..65 but is clipped at x=60
  near(px(62, 50), [0, 0, 0, 0]);
  const b = withFilter(O('IF_Blur')(4, 4, CK.TileMode.Decal, null, Float32Array.of(0, 0, 50, 100)),
    (c, p) => c.drawRect(CK.XYWHRect(30, 30, 40, 40), p));
  assert.ok(b(40, 50)[3] > 200);
  near(b(55, 50), [0, 0, 0, 0]);
});

test('Crop with tile modes', () => {
  const full = (c, p) => c.drawRect(CK.XYWHRect(0, 0, W, H), p);
  const decal = withFilter(O('IF_Crop')([40, 40, 60, 60], CK.TileMode.Decal, null), full);
  near(decal(50, 50), [255, 0, 0, 255]);
  near(decal(10, 10), [0, 0, 0, 0]);
  const clamp = withFilter(O('IF_Crop')(Float32Array.of(40, 40, 60, 60), CK.TileMode.Clamp, null), full);
  near(clamp(10, 10), [255, 0, 0, 255]);
  const dflt = withFilter(O('IF_Crop')([40, 40, 60, 60], null, null), full); // default Decal
  near(dflt(10, 10), [0, 0, 0, 0]);
});

test('Arithmetic + Blend + Shader + ColorFilter', () => {
  const sh = (c) => O('IF_Shader')(CK.Shader.MakeColor(c, CK.ColorSpace.SRGB), false, null);
  const full = (c, p) => c.drawRect(CK.XYWHRect(0, 0, W, H), p);
  const arith = withFilter(O('IF_Arithmetic')(0, 1, 1, 0, true, sh(RED), sh(BLUE), null), full);
  near(arith(50, 50), [255, 0, 255, 255]);
  const blend = withFilter(O('IF_Blend')(CK.BlendMode.Plus, sh(RED), sh(BLUE), null), full);
  near(blend(50, 50), [255, 0, 255, 255]);
  const cf = withFilter(O('IF_ColorFilter')(CK.ColorFilter.MakeBlend(BLUE, CK.BlendMode.SrcIn), null, null), rect10);
  near(cf(50, 50), [0, 0, 255, 255]);
});

test('lighting filters (diffuse/specular, distant/point/spot)', () => {
  const base = (c, p) => { p.setColor(CK.Color(128, 128, 128, 1)); c.drawRect(CK.XYWHRect(0, 0, W, H), p); };
  const d = withFilter(O('IF_DistantLitDiffuse')([0, 0, 1], WHITE, 1, 0.5, null, null), base);
  near(d(50, 50), [128, 128, 128, 255], 4);
  const p = withFilter(O('IF_PointLitDiffuse')([50, 50, 100], WHITE, 1, 0.5, null, null), base);
  assert.ok(p(50, 50)[3] === 255 && p(50, 50)[0] > 60);
  const s = withFilter(O('IF_SpotLitDiffuse')([50, 50, 100], [50, 50, 0], 1, 90, WHITE, 1, 0.5, null, null), base);
  assert.ok(s(50, 50)[0] > 60);
  const ds = withFilter(O('IF_DistantLitSpecular')([0, 0, 1], WHITE, 1, 0.5, 1, null, null), base);
  assert.ok(ds(50, 50)[0] > 60);
  const ps = withFilter(O('IF_PointLitSpecular')([50, 50, 100], WHITE, 1, 0.5, 1, null, null), base);
  assert.ok(ps(50, 50)[0] > 20);
  const ss = withFilter(O('IF_SpotLitSpecular')([50, 50, 100], [50, 50, 0], 1, 90, WHITE, 1, 0.5, 1, null, null), base);
  assert.ok(ss(50, 50)[0] > 20);
});

test('MatrixConvolution (3x3 box) bleeds past the edge', () => {
  const k = Float32Array.from({ length: 9 }, () => 1);
  const px = withFilter(O('IF_MatrixConvolution')(3, 3, k, 1 / 9, 0, 1, 1, CK.TileMode.Decal, true, null, null), rect10);
  near(px(50, 50), [255, 0, 0, 255]);
  const edge = px(44, 50); // one pixel outside the rect
  assert.ok(edge[3] > 40 && edge[3] < 215, `edge alpha ${edge[3]}`);
  assert.equal(O('IF_MatrixConvolution')(3, 3, [1, 2], 1, 0, 1, 1, CK.TileMode.Clamp, true, null, null), null);
});

test('Erode / Dilate / Offset / Tile / MatrixTransform / Empty', () => {
  const big = (c, p) => c.drawRect(CK.XYWHRect(40, 40, 20, 20), p);
  near(withFilter(O('IF_Dilate')(5, 5, null, null), big)(36, 50), [255, 0, 0, 255]);
  near(withFilter(O('IF_Erode')(5, 5, null, null), big)(42, 50), [0, 0, 0, 0]);
  const tile = withFilter(O('IF_Tile')([40, 40, 60, 60], [0, 0, 100, 100], null), big);
  near(tile(10, 10), [255, 0, 0, 255]);
  const mt = withFilter(O('IF_MatrixTransform')([1, 0, 20, 0, 1, 0, 0, 0, 1], CK.FilterMode.Linear, CK.MipmapMode.None, null), rect10);
  near(mt(70, 50), [255, 0, 0, 255]);
  near(mt(50, 50), [0, 0, 0, 0]);
  near(withFilter(O('IF_Empty')(), rect10)(50, 50), [0, 0, 0, 0]);
});

test('Image / Picture / Magnifier / DisplacementMap', () => {
  const src = CK.MakeSurface(10, 10);
  src.getCanvas().clear(CK.Color(0, 0, 255, 1));
  const img = src.makeImageSnapshot();
  const im = withFilter(O('IF_Image')(img, null, [20, 20, 40, 40], CK.FilterMode.Nearest, CK.MipmapMode.None), rect10);
  near(im(30, 30), [0, 0, 255, 255]);
  near(im(80, 80), [0, 0, 0, 0]);
  const rec = new CK.PictureRecorder();
  const rc = rec.beginRecording(CK.LTRBRect(0, 0, 100, 100));
  const pp = new CK.Paint(); pp.setColor(GREEN);
  rc.drawRect(CK.XYWHRect(10, 10, 20, 20), pp);
  const pic = rec.finishRecordingAsPicture();
  near(withFilter(O('IF_Picture')(pic, null), rect10)(20, 20), [0, 128, 0, 255]);
  const mag = withFilter(O('IF_Magnifier')([30, 30, 70, 70], 2, 10, CK.FilterMode.Linear, CK.MipmapMode.None, null, null), rect10);
  assert.equal(mag(50, 50)[3], 255);
  const dm = withFilter(O('IF_DisplacementMap')(CK.ColorChannel.Red, CK.ColorChannel.Green, 10,
    O('IF_Shader')(CK.Shader.MakeColor(CK.Color(255, 255, 255, 1), CK.ColorSpace.SRGB), false, null), null, null), rect10);
  assert.ok(dm(50, 50));
});

test('RuntimeShader image filters (single child, with children)', () => {
  const eff = CK.RuntimeEffect.Make(`
    uniform shader image; uniform float amt; uniform int mode;
    half4 main(float2 xy) { half4 c = image.eval(xy); return half4(c.r * amt, c.g, c.b, c.a) + half4(0, 0, mode == 3 ? 0.0 : 1.0, 0) * c.a; }`);
  assert.ok(eff, 'RuntimeEffect.Make');
  const f = O('IF_RuntimeShader')(eff, Float32Array.of(0.5, 3), 'image', null);
  near(withFilter(f, rect10)(50, 50), [128, 0, 0, 255]);
  const eff2 = CK.RuntimeEffect.Make(`
    uniform shader a; uniform shader b;
    half4 main(float2 xy) { return a.eval(xy) + b.eval(xy); }`);
  const sh = (c) => O('IF_Shader')(CK.Shader.MakeColor(c, CK.ColorSpace.SRGB), false, null);
  const f2 = O('IF_RuntimeShaderWithChildren')(eff2, new Float32Array(0), 0, ['a', 'b'], [sh(RED), sh(BLUE)]);
  near(withFilter(f2, (c, p) => c.drawRect(CK.XYWHRect(0, 0, W, H), p))(50, 50), [255, 0, 255, 255]);
  assert.equal(O('IF_RuntimeShaderWithChildren')(eff2, new Float32Array(0), 0, ['a', 'b'], [sh(RED)]), null);
});

test('PathEffect Compose / Sum', () => {
  const dash = CK.PathEffect.MakeDash([10, 10], 0);
  const draw = (pe) => render((c) => {
    const p = new CK.Paint();
    p.setStyle(CK.PaintStyle.Stroke); p.setStrokeWidth(6); p.setColor(RED); p.setPathEffect(pe);
    const path = CK.Path.MakeFromSVGString('M10 50L90 50');
    c.drawPath(path, p);
  });
  // (Skia dashing consumes the stroke, so two dashes do not add up; sum a dash with a discrete wobble instead.)
  const count = (px) => { let k = 0; for (let y = 30; y < 70; y++) for (let x = 0; x < W; x++) if (px(x, y)[3] > 0) k++; return k; };
  const sum = draw(O('PE_Sum')(CK.PathEffect.MakeDash([10, 10], 0), CK.PathEffect.MakeDiscrete(5, 2, 1)));
  near(sum(15, 50), [255, 0, 0, 255]);
  assert.ok(count(sum) > count(draw(dash)), 'sum covers more than the dash alone');
  const only = draw(dash);
  near(only(15, 50), [255, 0, 0, 255]);
  near(only(25, 50), [0, 0, 0, 0]);
  const comp = draw(O('PE_Compose')(CK.PathEffect.MakeCorner(2), dash));
  near(comp(15, 50), [255, 0, 0, 255]);
  near(comp(25, 50), [0, 0, 0, 0]);
});

const fontBytes = fs.readFileSync(process.env.FONT_PATH || new URL('../../../../../assets/fonts/RobotoVariable.ttf', import.meta.url));

test('Path_MakeFromText', () => {
  const tf = CK.Typeface.MakeTypefaceFromData(fontBytes);
  const font = new CK.Font(tf, 24);
  const p = O('Path_MakeFromText')('Hello', 10, 40, font);
  const b = p.getBounds();
  assert.ok(b[2] - b[0] > 30 && b[3] - b[1] > 10, `bounds ${b}`);
  assert.ok(b[0] >= 9 && b[3] <= 45);
  const empty = O('Path_MakeFromText')('', 0, 0, font);
  assert.ok(empty.getBounds().every((v) => v === 0));
  const uni = O('Path_MakeFromText')('é', 0, 30, font);
  assert.ok(uni.getBounds()[2] > 0);
});

function makeParagraph(text, width) {
  const mgr = CK.FontMgr.FromData(fontBytes);
  const style = new CK.ParagraphStyle({ textStyle: { fontSize: 20, color: CK.BLACK, fontFamilies: [mgr.getFamilyName(0)] } });
  const pb = CK.ParagraphBuilder.Make(style, mgr);
  pb.addText(text);
  const para = pb.build();
  para.layout(width);
  return para;
}

test('Paragraph getPath / extendedVisit', () => {
  const para = makeParagraph('Hello wrapped paragraph text', 120);
  assert.ok(para.getLineMetrics().length >= 2, 'wraps to several lines');
  const p0 = O('Paragraph_getPath')(para, 0);
  const b = p0.getBounds();
  assert.ok(b[2] - b[0] > 20 && b[3] > b[1], `bounds ${b}`);
  assert.equal(O('Paragraph_getPath')(para, 99), null);
  assert.equal(O('Paragraph_getPath')(para, -1), null);
  const seen = [];
  let ends = 0;
  O('Paragraph_extendedVisit')(para, (line, info) => {
    if (info === null) { ends++; return; }
    seen.push(line);
    assert.ok(info.glyphs.length > 0 && info.positions.length === info.glyphs.length * 2);
    assert.equal(info.bounds.length, info.glyphs.length * 4);
    assert.ok(info.font.getSize() === 20 && info.advance.width > 0);
  });
  assert.ok(ends >= 2 && seen.includes(0));
});

const SVG = `<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100">
  <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f"/></linearGradient></defs>
  <rect x="0" y="0" width="50" height="100" fill="url(#g)"/>
  <circle cx="75" cy="50" r="20" fill="#008000"/>
</svg>`;

test('SVG MakeFromString / drawSvg container rules', () => {
  // absolute width/height: intrinsic size, not scaled by the container (Skia semantics, same as native)
  const sized = O('SVG_MakeFromString')(SVG, null, null);
  assert.ok(sized);
  assert.equal(sized.width(), 100);
  assert.equal(sized.height(), 100);
  const raw = render((c) => O('Canvas_drawSvg')(c, sized, 200, 200), 200, 200);
  near(raw(75, 50), [0, 128, 0, 255]);
  const left = raw(2, 50); // gradient start is red
  assert.ok(left[0] > 200 && left[2] < 60, `gradient left ${left}`);
  assert.equal(sized.width(), 200); // native: drawSvg sets the container size
  // viewBox only: fills the container
  const vb = O('SVG_MakeFromString')(SVG.replace(' width="100" height="100"', ''), null, null);
  assert.equal(vb.width(), 0);
  const px = render((c) => O('Canvas_drawSvg')(c, vb, 200, 200), 200, 200);
  near(px(150, 100), [0, 128, 0, 255]);
  assert.equal(vb.width(), 200);
  // no size: canvas base layer size
  const px2 = render((c) => O('Canvas_drawSvg')(c, vb, null, null), 50, 50);
  near(px2(37, 25), [0, 128, 0, 255]);
  assert.equal(vb.width(), 50);
  // only one of w/h -> falls back to the canvas size like native
  render((c) => O('Canvas_drawSvg')(c, vb, 20, undefined), 30, 30);
  assert.equal(vb.width(), 30);
  vb.delete();
  sized.delete();
});

test('SVG MakeFromData, text, embedded asset, invalid input', () => {
  const bytes = new TextEncoder().encode(SVG);
  const svg = O('SVG_MakeFromData')(bytes, null, null);
  assert.ok(svg && svg.width() === 100);
  // <text> draws only with a font manager, as on native (none: SkFontMgr::RefEmpty).
  const TEXT = '<svg xmlns="http://www.w3.org/2000/svg" width="100" height="40"><text x="2" y="30" font-size="30" fill="#000">Hi</text></svg>';
  const inkOf = (fontMgr) => {
    const t = render((c) => O('Canvas_drawSvg')(c, O('SVG_MakeFromString')(TEXT, fontMgr, null), 100, 40), 100, 40);
    let ink = 0;
    for (let y = 0; y < 40; y++) for (let x = 0; x < 100; x++) if (t(x, y)[3] > 0) ink++;
    return ink;
  };
  assert.equal(inkOf(null), 0, 'no font manager: no text');
  assert.ok(inkOf(CK.FontMgr.FromData(fontBytes)) > 20, 'with a font manager the text paints');
  const provider = CK.TypefaceFontProvider.Make();
  provider.registerFont(fontBytes, 'Roboto');
  assert.ok(inkOf(provider) > 20, 'a TypefaceFontProvider is a font manager too');
  // asset resolved by name (image href)
  const src = CK.MakeSurface(4, 4); src.getCanvas().clear(CK.Color(0, 0, 255, 1));
  const png = src.makeImageSnapshot().encodeToBytes();
  const withImg = O('SVG_MakeFromString')('<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="40"><image xlink:href="pic.png" x="0" y="0" width="40" height="40"/></svg>', null, { 'pic.png': png });
  near(render((c) => O('Canvas_drawSvg')(c, withImg, 40, 40), 40, 40)(20, 20), [0, 0, 255, 255]);
  assert.equal(O('SVG_MakeFromString')('this is not svg', null, null), null);
});

test('stock APIs still work', () => {
  const s = CK.MakeSurface(8, 8);
  s.getCanvas().clear(CK.Color(0, 255, 0, 1));
  const enc = s.makeImageSnapshot().encodeToBytes();
  const img = CK.MakeImageFromEncoded(enc);
  assert.ok(img && img.width() === 8);
  const para = makeParagraph('stock paragraph', 400);
  assert.ok(para.getHeight() > 10);
  const eff = CK.RuntimeEffect.Make('half4 main(float2 xy) { return half4(1, 0, 0, 1); }');
  const px = render((c) => { const p = new CK.Paint(); p.setShader(eff.makeShader([])); c.drawPaint(p); });
  near(px(5, 5), [255, 0, 0, 255]);
  const blur = CK.ImageFilter.MakeBlur(2, 2, CK.TileMode.Clamp, null);
  assert.ok(blur);
  assert.ok(CK.Path.MakeFromSVGString('M0 0L10 10'));
});

console.log(`\nall ${n} smoke groups passed`);
process.exit(0);
