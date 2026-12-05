//! Offline HTML printing. Tokenize markup without executing scripts or opening resource URLs.
//! Text uses the same shaper as the display renderer. Sparse tiles keep blank paper cheap
//! even for a large custom MediaBox.
use crate::scene::Color;
use crate::text::{FontSpec, Fonts, Span, TextAlign};
use base64::{engine::general_purpose::STANDARD, Engine};
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
use miniz_oxide::deflate::compress_to_vec_zlib;
use pdf_writer::{Content, Filter, Name, Pdf, Rect, Ref};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;

#[derive(Clone)]
struct Style {
    span: Span,
    align: TextAlign,
    margin: f32,
    hidden: bool,
}

enum Block {
    Text(Vec<Span>, TextAlign, f32),
    Image(tiny_skia::Pixmap),
    Break,
}

struct Html {
    stack: Vec<(String, Style)>,
    style: Style,
    spans: Vec<Span>,
    blocks: Vec<Block>,
    markup: bool,
    space: bool,
    lists: Vec<Option<u64>>,
}

fn points(value: &str) -> Option<f32> {
    let v = value.trim();
    let (n, unit) = v.strip_suffix("pt").map_or_else(|| (v.trim_end_matches("px"), 0.75), |n| (n, 1.0));
    n.parse::<f32>().ok().map(|n| n * unit).filter(|n| n.is_finite() && *n >= 0.0)
}

fn color(value: &str) -> Option<Color> {
    let hex = match value {
        "black" => "000000",
        "white" => "ffffff",
        "red" => "ff0000",
        "blue" => "0000ff",
        "green" => "008000",
        v => v.strip_prefix('#')?,
    };
    let rgb = u32::from_str_radix(hex, 16).ok()?;
    let rgb = match hex.len() {
        6 => rgb,
        3 => (((rgb >> 8) * 17) << 16) | ((((rgb >> 4) & 15) * 17) << 8) | ((rgb & 15) * 17),
        _ => return None,
    };
    let channel = |shift| ((rgb >> shift) & 255u32) as f32 / 255.0;
    Some(Color::rgba(channel(16), channel(8), channel(0), 1.0))
}

impl Html {
    fn flush(&mut self) {
        if !self.spans.is_empty() {
            self.blocks.push(Block::Text(std::mem::take(&mut self.spans), self.style.align, self.style.margin));
        }
        self.space = false;
    }

    fn text(&mut self, value: &str) {
        if self.style.hidden {
            return;
        }
        let mut text = String::new();
        for c in value.chars() {
            if c.is_ascii_whitespace() {
                self.space = true;
            } else {
                if self.space && (!text.is_empty() || !self.spans.is_empty()) {
                    text.push(' ');
                }
                self.space = false;
                text.push(c);
            }
        }
        if !text.is_empty() {
            self.spans.push(Span { text, ..self.style.span.clone() });
        }
    }

    fn tag(&mut self, tag: html5ever::tokenizer::Tag) {
        let name = tag.name.as_ref();
        let block = matches!(name, "p" | "div" | "section" | "article" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "ul" | "ol" | "table" | "tr");
        if block && !self.style.hidden {
            self.flush();
        }
        if tag.kind != StartTag {
            if let Some(i) = self.stack.iter().rposition(|(n, _)| n == name) {
                self.style = self.stack[i].1.clone();
                self.stack.truncate(i);
                if matches!(name, "ol" | "ul") {
                    self.lists.pop();
                }
            }
            return;
        }
        let attr = |key: &str| tag.attrs.iter().find(|a| a.name.local.as_ref() == key).map(|a| a.value.as_ref());
        match name {
            "br" if !self.style.hidden => {
                if self.spans.is_empty() {
                    self.spans.push(Span { text: " ".into(), ..self.style.span.clone() });
                }
                self.flush();
                return;
            }
            "img" => {
                if self.markup || self.style.hidden {
                    return;
                }
                let image = attr("src")
                    .and_then(|src| src.split_once(','))
                    .filter(|(meta, _)| meta.starts_with("data:image/") && meta.ends_with(";base64"))
                    .and_then(|(_, body)| STANDARD.decode(body).ok())
                    .and_then(|bytes| crate::image::decode(&bytes));
                if let Some(pm) = image {
                    self.flush();
                    self.blocks.push(Block::Image(pm));
                }
                return;
            }
            "base" | "br" | "area" | "col" | "embed" | "hr" | "input" | "link" | "meta" | "param" | "source" | "track" | "wbr" => return,
            _ => {}
        }
        self.stack.push((name.to_owned(), self.style.clone()));
        match name {
            "script" | "style" | "head" | "template" => self.style.hidden = true,
            "strong" | "b" => self.style.span.weight = 700,
            "em" | "i" => self.style.span.italic = true,
            "u" | "a" => self.style.span.underline = true,
            "p" => self.style.margin = 4.0,
            "ol" => self.lists.push(Some(0)),
            "ul" => self.lists.push(None),
            "li" => {
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{n}. ")
                    }
                    _ => "• ".to_owned(),
                };
                self.text(&marker);
            }
            "td" | "th" => self.space = true,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.style.span.pt = [24., 18., 15., 12., 10., 9.][usize::from(name.as_bytes()[1] - b'1')];
                self.style.span.weight = 700;
                self.style.margin = 4.;
            }
            _ => {}
        }
        for (key, value) in attr("style").unwrap_or("").split(';').filter_map(|decl| decl.split_once(':')) {
            let value = value.trim();
            match key.trim() {
                "font-size" => {
                    if let Some(pt) = points(value) {
                        self.style.span.pt = pt;
                    }
                }
                "font-weight" => self.style.span.weight = if value == "bold" { 700 } else { value.parse().unwrap_or(400) },
                "color" => {
                    if let Some(c) = color(value) {
                        self.style.span.color = c;
                    }
                }
                "text-align" => {
                    self.style.align = match value {
                        "center" => TextAlign::Center,
                        "right" | "end" => TextAlign::Trailing,
                        "justify" => TextAlign::Justify,
                        _ => TextAlign::Leading,
                    }
                }
                "margin" => {
                    if let Some(m) = points(value) {
                        self.style.margin = m;
                    }
                }
                "display" if value == "none" => self.style.hidden = true,
                "break-before" | "page-break-before" if matches!(value, "page" | "always") && !self.style.hidden => {
                    self.flush();
                    self.blocks.push(Block::Break);
                }
                _ => {}
            }
        }
    }
}

struct Sink(RefCell<Html>);
impl TokenSink for Sink {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut html = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(chars) => html.text(&chars),
            Token::TagToken(tag) => html.tag(tag),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

const TILE: i32 = 64;
type Tiles = BTreeMap<(i32, i32), Vec<u8>>;

fn pixel(tiles: &mut Tiles, x: i32, y: i32, rgba: [u8; 4]) {
    if x < 0 || y < 0 || rgba[3] == 0 {
        return;
    }
    let data = tiles.entry((x / TILE, y / TILE)).or_insert_with(|| vec![255; (TILE * TILE * 3) as usize]);
    let i = ((y % TILE * TILE + x % TILE) * 3) as usize;
    let a = u32::from(rgba[3]);
    for c in 0..3 {
        data[i + c] = ((u32::from(rgba[c]) * a + u32::from(data[i + c]) * (255 - a)) / 255) as u8;
    }
}

struct Paper {
    width: f32,
    height: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Paper {
    fn parse(p: &Value) -> Result<Self, String> {
        let field = |obj: &str, k: &str| p[obj][k].as_f64().map(|v| v as f32).filter(|v| v.is_finite()).ok_or("invalid page dimensions");
        let paper = Self {
            width: field("pageSize", "width")?,
            height: field("pageSize", "height")?,
            x: field("printableRect", "x")?,
            y: field("printableRect", "y")?,
            w: field("printableRect", "width")?,
            h: field("printableRect", "height")?,
        };
        if paper.width <= 0. || paper.height <= 0. || paper.w <= 0. || paper.h <= 0. {
            return Err("page and printable area must have positive dimensions".into());
        }
        Ok(paper)
    }
}

fn write_page(pdf: &mut Pdf, next: &mut Ref, paper: &Paper, tiles: Tiles) -> Ref {
    let page = next.bump();
    let stream = next.bump();
    let mut content = Content::new();
    let mut objects = Vec::new();
    for ((tx, ty), rgb) in tiles {
        let name = format!("I{}", objects.len());
        let id = next.bump();
        let data = compress_to_vec_zlib(&rgb, 3);
        let mut image = pdf.image_xobject(id, &data);
        image.width(TILE).height(TILE).bits_per_component(8).filter(Filter::FlateDecode);
        image.color_space().device_rgb();
        content.save_state();
        content.transform([TILE as f32, 0., 0., TILE as f32, paper.x + tx as f32 * TILE as f32, paper.height - paper.y - (ty as f32 + 1.) * TILE as f32]);
        content.x_object(Name(name.as_bytes()));
        content.restore_state();
        objects.push((name, id));
    }
    pdf.stream(stream, &content.finish());
    let mut writer = pdf.page(page);
    writer.parent(Ref::new(2)).media_box(Rect::new(0., 0., paper.width, paper.height)).contents(stream);
    let mut resources = writer.resources();
    let mut images = resources.x_objects();
    for (name, id) in objects {
        images.pair(Name(name.as_bytes()), id);
    }
    page
}

pub(super) fn render(fonts: &mut Fonts, params: &Value) -> Result<Value, String> {
    let paper = Paper::parse(params)?;
    let html = params["html"].as_str().ok_or("expected html")?;
    let style = Style { span: Span::basic("", 12., 400, Color::rgba(0., 0., 0., 1.)), align: TextAlign::Leading, margin: 0., hidden: false };
    let parser = Tokenizer::new(
        Sink(RefCell::new(Html {
            stack: Vec::new(),
            style,
            spans: Vec::new(),
            blocks: Vec::new(),
            markup: params["useMarkupFormatter"] == true,
            space: false,
            lists: Vec::new(),
        })),
        Default::default(),
    );
    let queue = BufferQueue::default();
    queue.push_back(html.into());
    let _ = parser.feed(&queue);
    parser.end();
    let mut document = parser.sink.0.into_inner();
    document.flush();

    let mut pdf = Pdf::new();
    let mut next = Ref::new(3);
    let mut pages = Vec::new();
    let mut active = BTreeMap::<usize, Tiles>::new();
    let mut y = 0.;
    let mut page = 0;
    for block in document.blocks {
        match block {
            Block::Break => {
                if y > 0. {
                    page += 1;
                    y = 0.;
                }
            }
            Block::Text(spans, align, margin) => {
                let size = spans.iter().map(|s| s.pt).fold(1., f32::max);
                let line = (size * 1.3).ceil().max(1.);
                let mut spec = FontSpec::new(size, line, 400, align);
                spec.fixed_pitch = true;
                spec.pitch = line;
                let text: String = spans.iter().map(|s| s.text.as_str()).collect();
                let width = (paper.w - 2. * margin).max(1.);
                let (_, height) = fonts.measure(&text, &spec, Some(width), &spans);
                if y > 0. && y + line + margin > paper.h {
                    page += 1;
                    y = 0.;
                }
                y += margin.min((paper.h - line).max(0.));
                let first = ((paper.h - y) / line).floor().max(1.) * line;
                let band = (paper.h / line).floor().max(1.) * line;
                let position = |dy: f32| {
                    if dy < first {
                        (page, y + dy)
                    } else {
                        (page + 1 + ((dy - first) / band).floor() as usize, (dy - first) % band)
                    }
                };
                fonts.draw(&text, &spec, width, [0, 0, 0, 255], (0., 0.), &spans, |x, dy, w, h, rgba| {
                    for yy in dy..dy.saturating_add(h as i32) {
                        if yy < 0 {
                            continue;
                        }
                        let (p, py) = position(yy as f32);
                        if py >= paper.h {
                            continue;
                        }
                        for xx in x..x.saturating_add(w as i32) {
                            let px = xx as f32 + margin;
                            if px >= 0. && px < paper.w {
                                pixel(active.entry(p).or_default(), px as i32, py as i32, rgba);
                            }
                        }
                    }
                });
                let (last, baseline) = position((height.ceil() as f32 - 1.).max(0.));
                page = last;
                y = baseline + 1. + margin;
            }
            Block::Image(img) => {
                let scale = 0.75_f32.min(paper.w / img.width() as f32).min(paper.h / img.height() as f32);
                let (w, h) = (img.width() as f32 * scale, img.height() as f32 * scale);
                if y > 0. && y + h > paper.h {
                    page += 1;
                    y = 0.;
                }
                let tiles = active.entry(page).or_default();
                for yy in 0..h.ceil() as i32 {
                    for xx in 0..w.ceil() as i32 {
                        if let Some(c) = img.pixel((xx as f32 / scale) as u32, (yy as f32 / scale) as u32) {
                            let c = c.demultiply();
                            pixel(tiles, xx, y as i32 + yy, [c.red(), c.green(), c.blue(), c.alpha()]);
                        }
                    }
                }
                y += h;
            }
        }
        while pages.len() < page {
            pages.push(write_page(&mut pdf, &mut next, &paper, active.remove(&pages.len()).unwrap_or_default()));
        }
    }
    pages.push(write_page(&mut pdf, &mut next, &paper, active.remove(&page).unwrap_or_default()));
    pdf.catalog(Ref::new(1)).pages(Ref::new(2));
    pdf.pages(Ref::new(2)).kids(pages.iter().copied()).count(i32::try_from(pages.len()).map_err(|_| "too many PDF pages")?);
    Ok(json!({"base64": STANDARD.encode(pdf.finish()), "numberOfPages":pages.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(html: &str) -> Value {
        json!({"html":html, "pageSize":{"width":240,"height":100}, "printableRect":{"x":10,"y":15,"width":220,"height":70}})
    }

    #[test]
    fn pdf_structure_pagination_sandbox_and_size() {
        let mut fonts = Fonts::with_fallback(true);
        let mut generate = |p: &Value| {
            let result = render(&mut fonts, p).unwrap();
            let bytes = STANDARD.decode(result["base64"].as_str().unwrap()).unwrap();
            assert!(bytes.starts_with(b"%PDF-"));
            let pdf = String::from_utf8_lossy(&bytes);
            let start = pdf.rsplit_once("startxref").unwrap().1.split_whitespace().next().unwrap().parse::<usize>().unwrap();
            assert!(bytes[start..].starts_with(b"xref"));
            assert_eq!(pdf.matches("/Type /Page\n").count(), result["numberOfPages"].as_u64().unwrap() as usize);
            (result["numberOfPages"].as_u64().unwrap(), bytes)
        };
        let blank = generate(&params(""));
        assert_eq!(blank.0, 1);
        let inert = "<script>alert(1)</script><style>p{}</style><img src='file:///etc/passwd'><img src='https://example.org/x.png'>";
        assert_eq!(generate(&params(inert)), blank);
        let style = "<h2>Print</h2><p style='color:#f00;text-align:right'><b>مرحبا</b> &amp; 🌏</p>";
        assert_ne!(generate(&params(style)).1, blank.1);
        let html = format!("<div hidden></div><!--{}-->{}", "x".repeat(1_000_000), "<p style='break-before:page'>Test</p>".repeat(115));
        assert_eq!(generate(&params(&html)).0, 115);
        assert!(generate(&params(&"Long paragraph ".repeat(200))).0 > 1);
        let pm = tiny_skia::Pixmap::new(10, 10).unwrap();
        let img = format!("<img src='data:image/png;base64,{}'>", STANDARD.encode(pm.encode_png().unwrap()));
        let mut image = params(&img.replace("src=", "alt='demo' src="));
        image["useMarkupFormatter"] = true.into();
        assert_eq!(generate(&image), blank);
        let mut invalid = params("");
        invalid["printableRect"]["width"] = (-1).into();
        assert!(render(&mut fonts, &invalid).is_err());
    }
}
