//! Draws a typeset page as SVG from the glyph outlines of the fonts the
//! engine used, so the screen matches the PDF glyph for glyph (spec 4.1).
//!
//! Coordinates follow `tok-pdf`'s placement: a glyph's origin is
//! `frame.x + glyph.x` across, and `frame.y + line.baseline_y - glyph.y`
//! down (the engine's `y` is a PDF text rise, positive upward). The font
//! size is `glyph.height`.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use tok_typeset::font::{FontData, FontManager};
use tok_typeset::geometry::PageLayoutBox;

/// Writes a glyph outline as SVG path data in font units (y up).
struct PathSink(String);

impl ttf_parser::OutlineBuilder for PathSink {
    fn move_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.0, "M{x} {y}");
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.0, "L{x} {y}");
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let _ = write!(self.0, "Q{x1} {y1} {x} {y}");
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let _ = write!(self.0, "C{x1} {y1} {x2} {y2} {x} {y}");
    }
    fn close(&mut self) {
        self.0.push('Z');
    }
}

/// Outline of one glyph, ready to reference from the page.
struct Glyph {
    id: String,
    units_per_em: f32,
}

/// Caches glyph outlines across pages. Each glyph is emitted once in the
/// page's `<defs>` and drawn with `<use>`.
#[derive(Default)]
pub struct GlyphCache {
    /// (font family, glyph id) -> outline path data and units per em.
    outlines: HashMap<(String, u32), Option<(String, f32)>>,
}

impl GlyphCache {
    fn outline(&mut self, font: &FontData, gid: u32) -> Option<(String, f32)> {
        self.outlines
            .entry((font.family_name.clone(), gid))
            .or_insert_with(|| {
                let face = ttf_parser::Face::parse(&font.raw_bytes, 0).ok()?;
                let gid16 = u16::try_from(gid).ok()?;
                let mut sink = PathSink(String::new());
                face.outline_glyph(ttf_parser::GlyphId(gid16), &mut sink)?;
                Some((sink.0, f32::from(face.units_per_em())))
            })
            .clone()
    }
}

fn resolve_font(fm: &FontManager, family: Option<&str>) -> Option<Arc<FontData>> {
    family
        .and_then(|f| fm.get_font(f))
        .or_else(|| fm.default_font())
}

/// Renders one page as a standalone SVG document in points.
pub fn page_svg(page: &PageLayoutBox, fm: &FontManager, cache: &mut GlyphCache, assets: &HashMap<String, Vec<u8>>) -> String {
    let w = page.dimensions.width;
    let h = page.dimensions.height;
    let mut defs = String::new();
    let mut body = String::new();
    let mut used: HashMap<(String, u32), Glyph> = HashMap::new();
    let mut fonts: HashMap<String, Option<Arc<FontData>>> = HashMap::new();

    for frame in &page.frames {
        for line in &frame.lines {
            let base_y = frame.rect.y + line.baseline_y;
            // Underlines as the PDF draws them: one bar per run of touching
            // underlined glyphs of the same size and color, under the text.
            let mut bars: Vec<(f32, f32, f32, f32, String)> = Vec::new();
            for g in &line.glyphs {
                let size = g.height;
                if !(size.is_finite() && size > 0.0) {
                    continue;
                }
                if g.underline && g.width > 0.0 {
                    let gx = frame.rect.x + g.x;
                    let uy = base_y + size * 0.12;
                    let thickness = (size * 0.06).max(0.4);
                    let color = line.color_of(g).map_or_else(|| "#000000".to_string(), |c| c.to_css_rgb());
                    match bars.last_mut() {
                        Some(last)
                            if (last.1 - gx).abs() <= 0.5
                                && (last.2 - uy).abs() <= 0.2
                                && (last.3 - thickness).abs() <= 0.1
                                && last.4 == color =>
                        {
                            last.1 = gx + g.width;
                        }
                        _ => bars.push((gx, gx + g.width, uy, thickness, color)),
                    }
                }
                let family = line.font_of(g).unwrap_or("").to_string();
                let font = fonts
                    .entry(family.clone())
                    .or_insert_with(|| resolve_font(fm, Some(family.as_str()).filter(|f| !f.is_empty())))
                    .clone();
                let Some(font) = font else { continue };
                let key = (font.family_name.clone(), g.glyph_id);
                if !used.contains_key(&key) {
                    let Some((path, upem)) = cache.outline(&font, g.glyph_id) else {
                        continue;
                    };
                    let id = format!("g{}", used.len());
                    let _ = write!(defs, r#"<path id="{id}" class="gp" d="{path}"/>"#);
                    used.insert(key.clone(), Glyph { id, units_per_em: upem });
                }
                let glyph = &used[&key];
                let s = size / glyph.units_per_em;
                let x = frame.rect.x + g.x;
                let y = base_y - g.y;
                // Bold asked for in a font without a bold face: strike the glyph
                // twice, a little apart, as a thickened outline (the PDF strokes it).
                let offsets: &[f32] = if g.fake_bold { &[-0.015, 0.015] } else { &[0.0] };
                // Text in a color of its own (a faded name on a divider page).
                let fill = match line.color_of(g).map(|c| c.to_css_rgb()) {
                    Some(c) if c != "#000000" => format!(r#" fill="{c}" stroke="{c}""#),
                    _ => String::new(),
                };
                for off in offsets {
                    let xx = x + off * size;
                    let _ = write!(
                        body,
                        r##"<use href="#{}"{fill} transform="translate({xx:.3} {y:.3}) scale({s:.6} {:.6})"/>"##,
                        glyph.id, -s
                    );
                }
            }
            for (x0, x1, uy, t, color) in bars {
                let _ = write!(
                    body,
                    r#"<rect x="{:.3}" y="{:.3}" width="{:.3}" height="{t:.3}" fill="{color}"/>"#,
                    x0.min(x1),
                    uy - t / 2.0,
                    (x1 - x0).abs()
                );
            }
        }
    }

    // Pictures, under the text, where the PDF puts them.
    let mut pics = String::new();
    for img in &page.images {
        let Some(bytes) = assets.get(&img.asset_path) else { continue };
        let r = &img.rect;
        let _ = write!(
            pics,
            r#"<image href="{}" x="{:.3}" y="{:.3}" width="{:.3}" height="{:.3}" preserveAspectRatio="none"/>"#,
            data_url(&img.asset_path, bytes),
            r.x,
            r.y,
            r.width,
            r.height
        );
    }

    // Frames and ornaments: ready-made pages' own drawings, or the engine's.
    for orn in &page.ornaments {
        let art = orn
            .asset_path
            .as_deref()
            .and_then(|a| crate::pagetpl::svg_for_book(a, assets))
            .or_else(|| tok_pdf::BuiltinOrnaments::get_svg(&orn.ornament_id).map(str::to_string));
        let Some(art) = art else { continue };
        let r = &orn.rect;
        let _ = write!(
            pics,
            r##"<svg x="{:.3}" y="{:.3}" width="{:.3}" height="{:.3}" color="#000"{}"##,
            r.x,
            r.y,
            r.width,
            r.height,
            art.trim_start().strip_prefix("<svg").unwrap_or(&art)
        );
    }

    for (x1, y1, x2, y2) in &page.column_rules {
        let _ = write!(
            body,
            r##"<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="#000" stroke-width="0.5"/>"##
        );
    }

    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}pt" height="{h}pt"><rect width="{w}" height="{h}" fill="#fff"/><defs>{defs}</defs>{pics}<g fill="#000" stroke="#000" stroke-width="0">{body}</g></svg>"##
    )
}

/// Bytes of a stored picture as a `data:` URL.
pub fn data_url(path: &str, bytes: &[u8]) -> String {
    let mime = if path.to_ascii_lowercase().ends_with(".png") { "image/png" } else { "image/jpeg" };
    data_url_typed(mime, bytes)
}

/// Bytes as a `data:` URL of the given type.
pub fn data_url_typed(mime: &str, bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 32);
    out.push_str("data:");
    out.push_str(mime);
    out.push_str(";base64,");
    for ch in bytes.chunks(3) {
        let b = [ch[0], *ch.get(1).unwrap_or(&0), *ch.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if ch.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if ch.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}
