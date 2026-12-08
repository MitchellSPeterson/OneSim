//! Static instances of variable fonts, for guests whose font engine cannot select a variation itself.
//!
//! react-native-skia's CanvasKit backend (protocol section H, react-native-skia) draws `Skia.Font` text with FreeType
//! at a typeface's default instance: it has no API to pick `wght` / `wdth` / `opsz`. SF Pro, Inter and Roboto are all
//! variable, so the host builds a plain TrueType font at the wanted location: every glyph outline (composites
//! flattened, cubic outlines approximated by quadratics), advances and vertical metrics at that location, and the
//! character map. Hinting, layout tables (GSUB / GPOS / GDEF) and variation tables are dropped: `Skia.Font` draws
//! unshaped, unhinted glyph runs.

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};

/// The face at `index` of the font file `data`, instanced at `settings` (user-space axis values such as
/// `("wght", 700.0)`; axes the font lacks are ignored, values are clamped to each axis's range).
pub fn instance(data: &[u8], index: u32, settings: &[(&str, f32)]) -> Result<Vec<u8>, String> {
    instance_with(data, index, settings, InstanceOptions::default())
}

/// The font's `trak` table at `size` points, in em: the normal track (0), interpolated linearly between the sizes the
/// table lists and held at its ends, as Core Text applies it to every glyph advance. Zero without a `trak` table.
pub fn trak_em(data: &[u8], index: u32, size: f32) -> f32 {
    let Ok(font) = FontRef::from_index(data, index) else { return 0.0 };
    let (Ok(trak), Ok(head)) = (font.trak(), font.head()) else { return 0.0 };
    let upem = head.units_per_em().max(1) as f32;
    let Some(Ok(horiz)) = trak.horiz() else { return 0.0 };
    let base = trak.offset_data();
    let Some(entry) = horiz.track_table().iter().find(|e| e.track().to_f32() == 0.0) else { return 0.0 };
    let (Ok(sizes), Ok(values)) = (horiz.size_table(base), entry.per_size_values(base, horiz.n_sizes())) else { return 0.0 };
    let points: Vec<(f32, f32)> = sizes.iter().zip(values).map(|(s, v)| (s.get().to_f32(), v.get() as f32)).collect();
    track_at(&points, size) / upem
}

/// A track's value at `size` from its `(size, value)` entries: linear between entries, the end values outside.
fn track_at(points: &[(f32, f32)], size: f32) -> f32 {
    match points.iter().position(|p| p.0 >= size) {
        None => points.last().map_or(0.0, |p| p.1),
        Some(0) => points[0].1,
        Some(i) => {
            let (a, b) = (points[i - 1], points[i]);
            if b.0 > a.0 { a.1 + (b.1 - a.1) * (size - a.0) / (b.0 - a.0) } else { b.1 }
        }
    }
}

/// What [`instance_with`] keeps or adds beyond [`instance`]'s plain glyph outlines.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct InstanceOptions {
    /// Keep `GSUB`, `GPOS` and `GDEF` (glyph ids are unchanged): a shaping engine then applies the font's ligatures and
    /// kerning, with the default instance's values (the variation deltas go with the variation tables).
    pub layout: bool,
    /// Horizontal shear of every outline, `x += y * slant`: an oblique for a family without an italic face, as Core
    /// Text and cosmic-text synthesize one.
    pub slant: f32,
    /// Added to the advance of every glyph that has one, in em: tracking baked into the font, for a layout engine
    /// that cannot track (zero-advance glyphs, combining marks, stay zero).
    pub tracking: f32,
}

/// [`instance`] with `options`.
pub fn instance_with(data: &[u8], index: u32, settings: &[(&str, f32)], options: InstanceOptions) -> Result<Vec<u8>, String> {
    let font = FontRef::from_index(data, index).map_err(|e| format!("not a font: {e}"))?;
    let axes = font.axes();
    let tags: Vec<(Tag, f32)> = settings.iter().filter_map(|(t, v)| Some((Tag::new_checked(t.as_bytes()).ok()?, *v))).collect();
    let location = axes.location(tags.iter().map(|&(t, v)| (t, v)));
    let loc = LocationRef::new(location.coords());
    let count = font.maxp().map_err(|e| e.to_string())?.num_glyphs();
    let outlines = font.outline_glyphs();
    let metrics = font.glyph_metrics(Size::unscaled(), loc);
    let vertical = font.metrics(Size::unscaled(), loc);

    let mut glyf = Vec::new();
    let mut loca = Vec::with_capacity(count as usize + 1);
    let mut hmtx = Vec::with_capacity(count as usize * 4);
    let (mut max_points, mut max_contours, mut max_advance) = (0u16, 0u16, 0u16);
    let mut bounds: Option<[i16; 4]> = None;
    let (mut min_lsb, mut min_rsb, mut max_extent) = (i16::MAX, i16::MAX, i16::MIN);
    for gid in 0..count {
        let id = GlyphId::new(gid as u32);
        let mut pen = Contours { slant: options.slant, ..Contours::default() };
        if let Some(outline) = outlines.get(id) {
            outline.draw(DrawSettings::unhinted(Size::unscaled(), loc), &mut pen).map_err(|e| format!("glyph {gid}: {e:?}"))?;
        }
        pen.finish();
        let advance = metrics.advance_width(id).unwrap_or(0.0);
        let advance = if advance > 0.0 { advance + options.tracking * vertical.units_per_em as f32 } else { advance };
        let advance = advance.round().clamp(0.0, u16::MAX as f32) as u16;
        max_advance = max_advance.max(advance);
        loca.push(glyf.len() as u32);
        let encoded = encode_glyph(&pen.contours);
        let lsb = match encoded {
            Some((bytes, bb, points)) => {
                glyf.extend_from_slice(&bytes);
                while glyf.len() % 4 != 0 {
                    glyf.push(0);
                }
                max_points = max_points.max(points);
                max_contours = max_contours.max(pen.contours.len() as u16);
                bounds = Some(match bounds {
                    None => bb,
                    Some(b) => [b[0].min(bb[0]), b[1].min(bb[1]), b[2].max(bb[2]), b[3].max(bb[3])],
                });
                min_lsb = min_lsb.min(bb[0]);
                min_rsb = min_rsb.min((advance as i32 - bb[2] as i32).clamp(i16::MIN as i32, i16::MAX as i32) as i16);
                max_extent = max_extent.max(bb[2]);
                bb[0]
            }
            None => 0,
        };
        hmtx.extend_from_slice(&advance.to_be_bytes());
        hmtx.extend_from_slice(&lsb.to_be_bytes());
    }
    loca.push(glyf.len() as u32);
    let bounds = bounds.unwrap_or([0; 4]);
    if min_lsb == i16::MAX {
        (min_lsb, min_rsb, max_extent) = (0, 0, 0);
    }

    let copy = |tag: &[u8; 4]| font.table_data(Tag::new(tag)).map(|d| d.as_bytes().to_vec());
    let round = |v: f32| v.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
    let (ascent, descent, gap) = (round(vertical.ascent), round(vertical.descent), round(vertical.leading));

    let mut head = copy(b"head").ok_or("no head table")?;
    if head.len() < 54 {
        return Err("short head table".into());
    }
    head[8..12].copy_from_slice(&[0; 4]); // checkSumAdjustment, set once the file is assembled
    for (i, v) in bounds.iter().enumerate() {
        head[36 + 2 * i..38 + 2 * i].copy_from_slice(&v.to_be_bytes());
    }
    head[50..52].copy_from_slice(&1i16.to_be_bytes()); // long loca offsets

    let mut hhea = copy(b"hhea").ok_or("no hhea table")?;
    if hhea.len() < 36 {
        return Err("short hhea table".into());
    }
    hhea[4..6].copy_from_slice(&ascent.to_be_bytes());
    hhea[6..8].copy_from_slice(&descent.to_be_bytes());
    hhea[8..10].copy_from_slice(&gap.to_be_bytes());
    hhea[10..12].copy_from_slice(&max_advance.to_be_bytes());
    hhea[12..14].copy_from_slice(&min_lsb.to_be_bytes());
    hhea[14..16].copy_from_slice(&min_rsb.to_be_bytes());
    hhea[16..18].copy_from_slice(&max_extent.to_be_bytes());
    hhea[34..36].copy_from_slice(&count.to_be_bytes());

    let mut maxp = Vec::with_capacity(32);
    maxp.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    for v in [count, max_points, max_contours, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0] {
        maxp.extend_from_slice(&v.to_be_bytes());
    }

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"maxp", maxp),
        (*b"hmtx", hmtx),
        (*b"glyf", glyf),
        (*b"loca", loca.iter().flat_map(|o| o.to_be_bytes()).collect()),
        (*b"cmap", copy(b"cmap").ok_or("no cmap table")?),
    ];
    if let Some(mut os2) = copy(b"OS/2") {
        if os2.len() >= 8 {
            let weight = tags.iter().find(|(t, _)| *t == Tag::new(b"wght")).map(|&(_, w)| w);
            if let (Some(w), Some(axis)) = (weight, axes.iter().find(|a| a.tag() == Tag::new(b"wght"))) {
                let w = w.clamp(axis.min_value(), axis.max_value()).round() as u16;
                os2[4..6].copy_from_slice(&w.to_be_bytes());
            }
        }
        tables.push((*b"OS/2", os2));
    }
    if let Some(name) = copy(b"name") {
        tables.push((*b"name", name));
    }
    if options.layout {
        for tag in [b"GDEF", b"GPOS", b"GSUB"] {
            if let Some(table) = copy(tag) {
                tables.push((*tag, table));
            }
        }
    }
    if let Some(post) = copy(b"post").filter(|p| p.len() >= 32) {
        let mut post = post[..32].to_vec();
        post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes()); // no glyph names
        tables.push((*b"post", post));
    }
    Ok(assemble(tables))
}

/// Outline contours in font units: `(x, y, on_curve)` points, TrueType style.
#[derive(Default)]
struct Contours {
    contours: Vec<Vec<(i16, i16, bool)>>,
    current: Vec<(f32, f32, bool)>,
    /// [`InstanceOptions::slant`].
    slant: f32,
}

impl Contours {
    fn last(&self) -> (f32, f32) {
        self.current.last().map(|&(x, y, _)| (x, y)).unwrap_or_default()
    }

    fn finish(&mut self) {
        let mut pts = std::mem::take(&mut self.current);
        if pts.len() > 1 {
            let (first, last) = (pts[0], pts[pts.len() - 1]);
            if last.2 && first.0 == last.0 && first.1 == last.1 {
                pts.pop(); // the closing point repeats the start
            }
        }
        let mut out: Vec<(i16, i16, bool)> = Vec::with_capacity(pts.len());
        for (x, y, on) in pts {
            let p = (round16(x + y * self.slant), round16(y), on);
            // Rounding can collapse neighbouring on-curve points; a repeat adds nothing.
            if on && out.last().is_some_and(|q| q.2 && q.0 == p.0 && q.1 == p.1) {
                continue;
            }
            out.push(p);
        }
        if out.iter().filter(|p| p.2).count() > 0 && out.len() >= 2 {
            self.contours.push(out);
        }
    }
}

fn round16(v: f32) -> i16 {
    v.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16
}

impl OutlinePen for Contours {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish();
        self.current.push((x, y, true));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.current.push((x, y, true));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.current.push((cx, cy, false));
        self.current.push((x, y, true));
    }

    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        // Quadratic approximation: split the cubic into n parts so the error stays under a quarter unit.
        let (p0x, p0y) = self.last();
        let (dx, dy) = (x - 3.0 * c2x + 3.0 * c1x - p0x, y - 3.0 * c2y + 3.0 * c1y - p0y);
        let err = (dx * dx + dy * dy).sqrt() * 3f32.sqrt() / 36.0;
        let n = ((err / 0.25).cbrt().ceil() as usize).clamp(1, 32);
        let at = |t: f32| {
            let mt = 1.0 - t;
            let a = mt * mt * mt;
            let b = 3.0 * mt * mt * t;
            let c = 3.0 * mt * t * t;
            let d = t * t * t;
            (a * p0x + b * c1x + c * c2x + d * x, a * p0y + b * c1y + c * c2y + d * y)
        };
        let deriv = |t: f32| {
            let mt = 1.0 - t;
            (
                3.0 * (mt * mt * (c1x - p0x) + 2.0 * mt * t * (c2x - c1x) + t * t * (x - c2x)),
                3.0 * (mt * mt * (c1y - p0y) + 2.0 * mt * t * (c2y - c1y) + t * t * (y - c2y)),
            )
        };
        for i in 0..n {
            let (t0, t1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            let (a, b) = (at(t0), at(t1));
            let (da, db) = (deriv(t0), deriv(t1));
            let h = (t1 - t0) / 3.0;
            // The cubic piece's control points, then the quadratic control that best matches both.
            let q1 = (a.0 + da.0 * h, a.1 + da.1 * h);
            let q2 = (b.0 - db.0 * h, b.1 - db.1 * h);
            let c = ((3.0 * (q1.0 + q2.0) - a.0 - b.0) / 4.0, (3.0 * (q1.1 + q2.1) - a.1 - b.1) / 4.0);
            self.current.push((c.0, c.1, false));
            self.current.push((b.0, b.1, true));
        }
    }

    fn close(&mut self) {
        self.finish();
    }
}

/// A simple `glyf` entry, its bounds and point count. `None` for an empty glyph.
fn encode_glyph(contours: &[Vec<(i16, i16, bool)>]) -> Option<(Vec<u8>, [i16; 4], u16)> {
    let points: Vec<&(i16, i16, bool)> = contours.iter().flatten().collect();
    if points.is_empty() {
        return None;
    }
    let bb = points.iter().fold([i16::MAX, i16::MAX, i16::MIN, i16::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]);
    let mut out = Vec::with_capacity(12 + points.len() * 5);
    out.extend_from_slice(&(contours.len() as i16).to_be_bytes());
    for v in bb {
        out.extend_from_slice(&v.to_be_bytes());
    }
    let mut end = 0u16;
    for c in contours {
        end += c.len() as u16;
        out.extend_from_slice(&(end - 1).to_be_bytes());
    }
    out.extend_from_slice(&0u16.to_be_bytes()); // no instructions
    out.extend(points.iter().map(|p| p.2 as u8)); // ON_CURVE; both coordinates as 16-bit deltas
    let (mut px, mut py) = (0i32, 0i32);
    let mut ys = Vec::with_capacity(points.len() * 2);
    for p in &points {
        out.extend_from_slice(&((p.0 as i32 - px) as i16).to_be_bytes());
        ys.extend_from_slice(&((p.1 as i32 - py) as i16).to_be_bytes());
        (px, py) = (p.0 as i32, p.1 as i32);
    }
    out.extend_from_slice(&ys);
    Some((out, bb, points.len() as u16))
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, c| {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(w))
    })
}

/// An sfnt file holding `tables` (sorted by tag, 4-byte aligned, with checksums and `head.checkSumAdjustment`).
fn assemble(mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|a| a.0);
    let n = tables.len() as u16;
    let pow = 1u16 << (15 - n.leading_zeros() as u16).min(15);
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&(pow * 16).to_be_bytes());
    out.extend_from_slice(&(pow.trailing_zeros() as u16).to_be_bytes());
    out.extend_from_slice(&(n * 16 - pow * 16).to_be_bytes());
    let mut offset = 12 + 16 * tables.len();
    let mut head_at = None;
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&checksum(data).to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        if tag == b"head" {
            head_at = Some(offset);
        }
        offset += data.len().div_ceil(4) * 4;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(4) * 4, 0);
    }
    if let Some(at) = head_at {
        let adjust = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        out[at + 8..at + 12].copy_from_slice(&adjust.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTER: &[u8] = include_bytes!("../../../assets/fonts/InterVariable.ttf");

    fn advance(font: &[u8], ch: char) -> f32 {
        let f = FontRef::new(font).unwrap();
        let gid = f.charmap().map(ch).unwrap();
        f.glyph_metrics(Size::unscaled(), LocationRef::default()).advance_width(gid).unwrap()
    }

    #[test]
    fn instances_follow_the_weight_axis() {
        let regular = instance(INTER, 0, &[("wght", 400.0)]).unwrap();
        let bold = instance(INTER, 0, &[("wght", 700.0)]).unwrap();
        let f = FontRef::new(INTER).unwrap();
        let src = |w: f32| {
            let loc = f.axes().location([("wght", w)]);
            let gid = f.charmap().map('H').unwrap();
            f.glyph_metrics(Size::unscaled(), &loc).advance_width(gid).unwrap()
        };
        assert_eq!(advance(&regular, 'H'), src(400.0).round());
        assert_eq!(advance(&bold, 'H'), src(700.0).round());
        assert!(advance(&bold, 'H') > advance(&regular, 'H'));
        // A static font: no variation tables, and the weight class says which instance it is.
        let b = FontRef::new(&bold).unwrap();
        assert!(b.axes().is_empty());
        assert_eq!(b.os2().unwrap().us_weight_class(), 700);
    }

    #[test]
    fn outlines_match_the_source_instance() {
        let bold = instance(INTER, 0, &[("wght", 700.0)]).unwrap();
        let f = FontRef::new(INTER).unwrap();
        let loc = f.axes().location([("wght", 700.0)]);
        let b = FontRef::new(&bold).unwrap();
        for ch in ['a', 'g', 'O', '&', '8', 'é'] {
            let bounds = |font: &FontRef, loc: LocationRef| {
                let gid = font.charmap().map(ch).unwrap();
                let mut pen = Contours::default();
                font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(Size::unscaled(), loc), &mut pen).unwrap();
                pen.finish();
                encode_glyph(&pen.contours).unwrap().1
            };
            let (want, got) = (bounds(&f, LocationRef::new(loc.coords())), bounds(&b, LocationRef::default()));
            for i in 0..4 {
                assert!((want[i] - got[i]).abs() <= 1, "{ch}: {want:?} vs {got:?}");
            }
        }
    }

    #[test]
    fn tracking_widens_every_advance_but_marks() {
        let upem = FontRef::new(INTER).unwrap().head().unwrap().units_per_em() as f32;
        let plain = instance_with(INTER, 0, &[("wght", 400.0)], InstanceOptions::default()).unwrap();
        let tracked = instance_with(INTER, 0, &[("wght", 400.0)], InstanceOptions { tracking: 0.05, ..Default::default() }).unwrap();
        let tight = instance_with(INTER, 0, &[("wght", 400.0)], InstanceOptions { tracking: -0.05, ..Default::default() }).unwrap();
        for ch in ['H', 'i', ' ', 'é'] {
            assert_eq!(advance(&tracked, ch), (advance(&plain, ch) + 0.05 * upem).round(), "{ch:?}");
            assert_eq!(advance(&tight, ch), (advance(&plain, ch) - 0.05 * upem).round(), "{ch:?}");
        }
        // A combining mark has no advance and keeps none.
        assert_eq!(advance(&plain, '\u{0301}'), 0.0);
        assert_eq!(advance(&tracked, '\u{0301}'), 0.0);
        // Tracking larger than a glyph never makes an advance negative.
        let crushed = instance_with(INTER, 0, &[], InstanceOptions { tracking: -10.0, ..Default::default() }).unwrap();
        assert_eq!(advance(&crushed, 'H'), 0.0);
    }

    #[test]
    fn trak_tracks_interpolate_by_size() {
        // Inter has no `trak` table.
        assert_eq!(trak_em(INTER, 0, 17.0), 0.0);
        assert_eq!(trak_em(b"not a font", 0, 17.0), 0.0);
        let pts = [(9.0, 40.0), (17.0, -70.0), (28.0, 30.0)];
        assert_eq!(track_at(&pts, 4.0), 40.0, "below the first size: its value");
        assert_eq!(track_at(&pts, 9.0), 40.0);
        assert_eq!(track_at(&pts, 13.0), -15.0);
        assert_eq!(track_at(&pts, 17.0), -70.0);
        assert_eq!(track_at(&pts, 100.0), 30.0, "above the last size: its value");
        assert_eq!(track_at(&[], 12.0), 0.0);
        assert_eq!(track_at(&[(12.0, 5.0), (12.0, 9.0)], 12.0), 5.0);
    }

    #[test]
    fn unknown_axes_and_out_of_range_values_are_tolerated() {
        let a = instance(INTER, 0, &[("wght", 5000.0), ("zzzz", 1.0), ("toolong", 1.0)]).unwrap();
        let b = instance(INTER, 0, &[("wght", 900.0)]).unwrap();
        assert_eq!(a, b);
        assert!(instance(b"not a font", 0, &[]).is_err());
        assert!(instance(INTER, 3, &[]).is_err());
    }

    #[test]
    fn checksums_are_consistent() {
        let f = instance(INTER, 0, &[]).unwrap();
        assert_eq!(f.len() % 4, 0);
        assert_eq!(checksum(&f), 0xB1B0_AFBA);
    }

    #[test]
    fn cubic_segments_become_quadratics_within_tolerance() {
        let mut pen = Contours::default();
        pen.move_to(0.0, 0.0);
        pen.curve_to(0.0, 500.0, 1000.0, 500.0, 1000.0, 0.0);
        pen.close();
        let c = &pen.contours[0];
        assert!(c.len() > 3, "split into several quadratics");
        assert!(c.iter().all(|p| p.1 <= 376 && p.1 >= 0), "the curve peaks at 375: {c:?}");
        assert!(c.iter().any(|p| p.2 && (p.1 - 375).abs() <= 1 && (p.0 - 500).abs() <= 1), "passes through the peak");
    }
}
