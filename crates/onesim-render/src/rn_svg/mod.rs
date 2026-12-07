//! react-native-svg (protocol section H, react-native-svg): the host draws each `<Svg>` view.
//!
//! The guest sends react-native-svg's native views (`RNSVGSvgView` and its `RNSVG*` children) in the tree like any
//! other view. The host writes them out as an SVG document ([`xml`]), parses it with usvg and draws it with resvg
//! into the Svg view's frame (an image on the view's scene node, on both backends). A second document of the same
//! geometry ([`hit`]) answers which element a touch lands on and the `RNSVGRenderableModule` queries, which the guest
//! asks for synchronously (`svg.query`), and `toDataURL` (`svg.render`).
//!
//! Text is shaped by usvg with static instances of the fonts Core Text would pick ([`Fonts::svg_face`]): SF Pro (or
//! the bundled Inter) at the weight and the optical size of the point size.

pub(crate) mod hit;
pub(crate) mod xml;

use crate::text::Fonts;
use hit::Shapes;
use onesim_protocol::ViewNode;
use resvg::usvg;
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use tiny_skia::Pixmap;
use usvg::fontdb;
pub(crate) use xml::{is_svg_component, is_svg_view};

/// Rasterizes a `ForeignObject`'s RN children at `(width, height)` points and a scale.
pub(crate) type DrawForeign<'a> = dyn FnMut(&mut Fonts, &[ViewNode], f64, f64, f64) -> Option<Pixmap> + 'a;
/// The app's loaded fonts (`__simcoreFonts`): family and its files.
type LoadedFonts = Vec<(String, Vec<String>)>;

/// What drawing an Svg needs from its surroundings.
pub(crate) struct Env<'e> {
    pub fonts: &'e mut Fonts,
    /// Fonts the app loaded with expo-font (`__simcoreFonts`): alias -> font files.
    pub loaded: &'e [(String, Vec<String>)],
    /// Draws a ForeignObject's React Native children (`width` x `height` points, at `scale`).
    pub foreign: Option<&'e mut DrawForeign<'e>>,
}

/// A react-native-svg element's scene node: hit where the Svg's hit test answers with it (`origin`: the Svg view's
/// top-left in points).
pub struct SvgHit {
    pub(crate) shapes: Arc<Shapes>,
    pub(crate) origin: (f64, f64),
    pub(crate) tag: u64,
}

impl std::fmt::Debug for SvgHit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SvgHit({})", self.tag)
    }
}

impl SvgHit {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        self.shapes.target_cached(x - self.origin.0, y - self.origin.1) == Some(self.tag)
    }
}

/// One Svg view drawn: the picture (`None` when empty) and its geometry.
pub(crate) struct Drawn {
    pub pixmap: Option<Arc<Pixmap>>,
    pub shapes: Arc<Shapes>,
}

const CACHE_SIZE: usize = 64;

#[derive(Default)]
struct Cache {
    shapes: Vec<(u64, Arc<Shapes>)>,
    drawn: Vec<(u64, Option<Arc<Pixmap>>)>,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache { shapes: Vec::new(), drawn: Vec::new() });

fn lookup<T: Clone>(list: &mut Vec<(u64, T)>, key: u64) -> Option<T> {
    let i = list.iter().position(|(k, _)| *k == key)?;
    let e = list.remove(i);
    let v = e.1.clone();
    list.insert(0, e);
    Some(v)
}

fn store<T>(list: &mut Vec<(u64, T)>, key: u64, v: T) {
    list.insert(0, (key, v));
    list.truncate(CACHE_SIZE);
}

/// The faces of `keys` (font `i` is family `FONT_FAMILY{i}`), and a hash of their data.
fn database(env: &mut Env, keys: &[xml::FontKey]) -> (Arc<fontdb::Database>, u64) {
    let mut db = fontdb::Database::new();
    let mut h = DefaultHasher::new();
    for (i, k) in keys.iter().enumerate() {
        let family = k.family.as_deref().map(|name| crate::layout::rn::resolve_family(env.fonts, env.loaded, name, k.weight, k.italic).unwrap_or(name).to_string());
        let size = k.size_q as f32 / 4.0;
        let Some(data) = env.fonts.svg_face(family.as_deref(), k.weight, k.italic, size) else { continue };
        (Arc::as_ptr(&data) as usize).hash(&mut h);
        db.push_face_info(fontdb::FaceInfo {
            id: fontdb::ID::dummy(),
            source: fontdb::Source::Binary(data),
            index: 0,
            families: vec![(format!("{}{i}", xml::FONT_FAMILY), fontdb::Language::English_UnitedStates)],
            post_script_name: format!("RNSVG{i}"),
            style: fontdb::Style::Normal,
            weight: fontdb::Weight::NORMAL,
            stretch: fontdb::Stretch::Normal,
            monospaced: false,
        });
    }
    (Arc::new(db), h.finish())
}

fn parse(svg: &str, db: Arc<fontdb::Database>, images: Vec<Option<Arc<Vec<u8>>>>, foreign: Vec<Option<Arc<Vec<u8>>>>) -> Option<usvg::Tree> {
    let mut opt = usvg::Options { fontdb: db, font_family: format!("{}0", xml::FONT_FAMILY), ..Default::default() };
    opt.image_href_resolver = usvg::ImageHrefResolver {
        resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
        resolve_string: Box::new(move |href: &str, _: &usvg::Options| {
            let at = |list: &[Option<Arc<Vec<u8>>>], prefix: &str| href.strip_prefix(prefix).and_then(|i| i.parse::<usize>().ok()).and_then(|i| list.get(i).cloned().flatten());
            at(&images, xml::IMAGE_HREF).or_else(|| at(&foreign, xml::FOREIGN_HREF)).map(usvg::ImageKind::PNG)
        }),
    };
    usvg::Tree::from_str(svg, &opt).ok()
}

fn png(pm: &Pixmap) -> Option<Arc<Vec<u8>>> {
    pm.encode_png().ok().map(Arc::new)
}

/// The geometry (hit document) of the Svg view `root` laid out at `width` x `height` points.
pub(crate) fn shapes(root: &ViewNode, width: f64, height: f64, env: &mut Env) -> Option<Arc<Shapes>> {
    let out = xml::write(root, width, height, xml::Mode::Hit, None);
    let (db, faces) = database(env, &out.fonts);
    let mut h = DefaultHasher::new();
    out.xml.hash(&mut h);
    faces.hash(&mut h);
    out.images.hash(&mut h);
    let key = h.finish();
    if let Some(s) = lookup(&mut CACHE.lock().ok()?.shapes, key) {
        return Some(s);
    }
    let images = out.images.iter().map(|p| crate::image::load(p).and_then(|pm| png(&pm))).collect();
    let tree = parse(&out.xml, db, images, vec![])?;
    let shapes = Arc::new(Shapes { tree, info: out.info, codes: out.codes, last: Default::default() });
    store(&mut CACHE.lock().ok()?.shapes, key, shapes.clone());
    Some(shapes)
}

/// Draw the Svg view `root` at `width` x `height` points into a bitmap of `scale` pixels per point.
pub(crate) fn draw(root: &ViewNode, width: f64, height: f64, scale: f64, env: &mut Env) -> Option<Drawn> {
    let shapes = shapes(root, width, height, env)?;
    let viewbox = xml::write(root, width, height, xml::Mode::Hit, None).viewbox;
    let geom = |t: u64| shapes.geom(t, viewbox);
    let out = xml::write(root, width, height, xml::Mode::Render, Some(&geom));
    let (db, faces) = database(env, &out.fonts);
    let (pw, ph) = ((width * scale).round(), (height * scale).round());
    if pw < 1.0 || ph < 1.0 || pw * ph > 64.0e6 {
        return Some(Drawn { pixmap: None, shapes });
    }
    let foreign: Vec<Option<Pixmap>> = out
        .foreign
        .iter()
        .map(|f| {
            // ponytail: drawn at the device scale times the larger viewBox scale, not the element's full transform.
            let k = scale * out.viewbox[0].abs().max(out.viewbox[3].abs()).max(1e-3);
            env.foreign.as_mut().and_then(|draw| draw(env.fonts, f.children, f.width, f.height, k))
        })
        .collect();
    let mut h = DefaultHasher::new();
    out.xml.hash(&mut h);
    faces.hash(&mut h);
    out.images.hash(&mut h);
    (pw as u64, ph as u64).hash(&mut h);
    for f in foreign.iter().flatten() {
        f.data().hash(&mut h);
    }
    let key = h.finish();
    if let Some(pixmap) = lookup(&mut CACHE.lock().ok()?.drawn, key) {
        return Some(Drawn { pixmap, shapes });
    }
    let images = out.images.iter().map(|p| crate::image::load(p).and_then(|pm| png(&pm))).collect();
    let foreign = foreign.iter().map(|f| f.as_ref().and_then(png)).collect();
    let pixmap = parse(&out.xml, db, images, foreign).and_then(|tree| {
        let mut pm = Pixmap::new(pw as u32, ph as u32)?;
        resvg::render(&tree, tiny_skia::Transform::from_scale((pw / width) as f32, (ph / height) as f32), &mut pm.as_mut());
        Some(Arc::new(pm))
    });
    store(&mut CACHE.lock().ok()?.drawn, key, pixmap.clone());
    Some(Drawn { pixmap, shapes })
}

/// The `RNSVG*` subtree, laid-out size and fonts of a guest request.
fn request_tree(params: &Value) -> Result<(ViewNode, f64, f64, LoadedFonts), String> {
    let tree: ViewNode = serde_json::from_value(params.get("tree").cloned().unwrap_or(Value::Null)).map_err(|e| format!("bad svg tree: {e}"))?;
    let num = |k: &str| params.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v >= 0.0);
    let (w, h) = (num("width").unwrap_or(0.0), num("height").unwrap_or(0.0));
    let loaded = crate::layout::rn::loaded_fonts(params);
    Ok((tree, w, h, loaded))
}

/// `svg.query`: an `RNSVGRenderableModule` method for element `tag` of the Svg `tree` (laid out at `width` x
/// `height`), or `layout` (the client rects of `tags`, for `onSvgLayout`).
pub(crate) fn query(fonts: &mut Fonts, params: &Value) -> Result<Value, String> {
    let (tree, w, h, loaded) = request_tree(params)?;
    let mut env = Env { fonts, loaded: &loaded, foreign: None };
    let shapes = shapes(&tree, w, h, &mut env).ok_or("cannot read the svg")?;
    let tag = params.get("tag").and_then(Value::as_u64).unwrap_or(0);
    let options = params.get("options").cloned().unwrap_or(Value::Null);
    let f = |k: &str| options.get(k).and_then(Value::as_f64);
    let flag = |k: &str| options.get(k).and_then(Value::as_bool).unwrap_or(false);
    Ok(match params.get("method").and_then(Value::as_str).unwrap_or("") {
        "isPointInFill" => match (f("x"), f("y")) {
            (Some(x), Some(y)) => json!(shapes.point_in_fill(tag, x, y)),
            _ => json!(false),
        },
        "isPointInStroke" => match (f("x"), f("y")) {
            (Some(x), Some(y)) => json!(shapes.point_in_stroke(tag, x, y)),
            _ => json!(false),
        },
        "getTotalLength" => json!(hit::Measure::new(&shapes.path(tag)).length()),
        "getPointAtLength" => {
            let (x, y, angle) = hit::Measure::new(&shapes.path(tag)).point_at(f("length").unwrap_or(0.0));
            json!({ "x": x, "y": y, "angle": angle })
        }
        "getBBox" => {
            let (fill, stroke, markers) = shapes.bounds(tag).unwrap_or((None, None, None));
            let mut b = None;
            if flag("fill") {
                b = union(b, fill);
            }
            if flag("stroke") {
                b = union(b, stroke);
            }
            if flag("markers") {
                b = union(b, markers);
            }
            if flag("clipped") {
                if let (Some(c), Some(v)) = (shapes.clip_bounds(tag), b) {
                    let i = hit::Bounds(v.0.max(c.0), v.1.max(c.1), v.2.min(c.2), v.3.min(c.3));
                    b = Some(if i.2 < i.0 || i.3 < i.1 { hit::Bounds(0.0, 0.0, 0.0, 0.0) } else { i });
                }
            }
            let [x, y, w, h] = b.map_or([0.0; 4], |b| b.xywh());
            json!({ "x": x, "y": y, "width": w, "height": h })
        }
        "getCTM" | "getScreenCTM" => {
            let m = shapes.ctm(tag).unwrap_or(xml::IDENTITY);
            json!({ "a": m[0], "b": m[1], "c": m[2], "d": m[3], "e": m[4], "f": m[5] })
        }
        "layout" => {
            let mut out = serde_json::Map::new();
            for t in params.get("tags").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64) {
                if let Some(r) = shapes.client_rect(t) {
                    out.insert(t.to_string(), json!(r));
                }
            }
            Value::Object(out)
        }
        "hit" => json!(shapes.target(f("x").unwrap_or(0.0), f("y").unwrap_or(0.0))),
        m => return Err(format!("unknown svg query {m:?}")),
    })
}

fn union(a: Option<hit::Bounds>, b: Option<hit::Bounds>) -> Option<hit::Bounds> {
    match (a, b) {
        (Some(a), Some(b)) => Some(hit::Bounds(a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
        (a, b) => a.or(b),
    }
}

/// `svg.render` (`RNSVGSvgViewModule.toDataURL`): the Svg drawn into `width` x `height` points (its viewBox fitted
/// to that rect, as `drawRect:` does) at `scale`, as base64 PNG.
pub(crate) fn data_url(fonts: &mut Fonts, params: &Value) -> Result<Value, String> {
    let (tree, w, h, loaded) = request_tree(params)?;
    let scale = params.get("scale").and_then(Value::as_f64).filter(|s| *s > 0.0 && s.is_finite()).unwrap_or(1.0);
    let appearance = if params.get("appearance").and_then(Value::as_str) == Some("dark") { onesim_protocol::Appearance::Dark } else { onesim_protocol::Appearance::Light };
    let mut draw_foreign = |fonts: &mut Fonts, children: &[ViewNode], fw: f64, fh: f64, k: f64| crate::layout::rn::foreign_raster(children, fw, fh, k, appearance, fonts, &loaded);
    let mut env = Env { fonts, loaded: &loaded, foreign: Some(&mut draw_foreign) };
    let drawn = draw(&tree, w, h, scale, &mut env).ok_or("cannot draw the svg")?;
    let pm = match drawn.pixmap {
        Some(pm) => pm,
        None => Arc::new(Pixmap::new((w * scale).round().max(1.0) as u32, (h * scale).round().max(1.0) as u32).ok_or("empty svg")?),
    };
    use base64::Engine as _;
    Ok(json!(base64::engine::general_purpose::STANDARD.encode(pm.encode_png().map_err(|e| e.to_string())?)))
}

#[cfg(test)]
mod tests;
