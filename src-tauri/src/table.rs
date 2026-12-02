//! Tables. A table is a run of paragraphs in the style `TABLE`, one to a
//! row, the text of its cells side by side with `CELL` between them; a row
//! whose id has settings in `UiMeta::tables` starts a table of its own even
//! right after another one. So the text of a table stays text: find, proof
//! and copy reach it as they reach any paragraph.
//!
//! For the layout each row is set ahead (`prepare`): every cell is set at
//! the width of its column, and the row is left to the engine as an empty
//! paragraph holding a picture as high as its tallest cell. The engine
//! breaks pages between rows, sets a table in a column or across them, and
//! evens out the columns with it as with any picture. After the layout
//! `draw` puts the cells' lines and the rules where each row's picture was.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use tok_core::id::NodeId;
use tok_core::model::{DocumentRoot, ImageAttachment, ParagraphNode};
use tok_core::spans::TextSpan;
use tok_core::styles::{ParagraphStyle, StylePatch, TextAlignment};
use tok_typeset::engine::TypesettingEngine;
use tok_typeset::geometry::{LineBox, PageLayoutBox, PhysicalRect, PlacedOrnamentBox, TextFrameBox};
use tok_typeset::knuth_plass::MeasureProfile;

use crate::meta::UiMeta;

/// The paragraph style of a row of a table.
pub const TABLE: &str = "table";
/// Between the cells of a row, in its text.
pub const CELL: char = '\t';
/// The picture that keeps a row's place in the layout, by the row's id.
const ROW_ASSET: &str = "tpl/tblrow/";
/// The drawing of a row's rules: `tpl/table/{w}x{h}/{x,x,...}/{weight}/{top}/{kind}`,
/// `top` 0 for a row whose top rule is the bottom one of the row above, and
/// `kind` "rows" for the rules across alone.
pub const RULES_ASSET: &str = "tpl/table/";

/// Space between a cell's rules and its text, in points.
const PAD_X: f32 = 4.0;
const PAD_Y: f32 = 2.5;
/// The weight of the rules, in points.
const RULE: f32 = 0.5;
/// Space above and below a table, in points.
const AROUND: f32 = 6.0;

/// The settings of one table, kept by the id of its first row.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TableMeta {
    /// The width of each column as a part of the table's (summing to 1), as
    /// Word had them; empty: by the text in them.
    pub widths: Vec<f32>,
    /// "" every rule, "rows" only the rules between the rows (and above and
    /// below the table), "none" no rules.
    pub rules: String,
    /// The first row is the table's header: bold, and set again at the top
    /// of every page (or column) the table goes on to.
    pub header: bool,
    /// The alignment of each column: "" (right), "center" or "left".
    pub align: Vec<String>,
}

/// The cells of a row's text.
pub fn cells(text: &str) -> Vec<&str> {
    text.split(CELL).collect()
}

/// Each cell of a row: where it starts from the table's left edge, its
/// width (between its rules), and its lines (baselines from the cell's top).
type CellPlan = (f32, f32, Vec<LineBox>);

/// A row of a table laid out ahead.
#[derive(Clone, Debug)]
pub struct RowPlan {
    cells: Vec<CellPlan>,
    width: f32,
    /// The row's own height, without a header set over it.
    height: f32,
    /// The table's first row, and whether this is it.
    table: NodeId,
    first: bool,
    /// The table has a header row.
    header: bool,
    rules: String,
    /// The header set again over this row, at the top of a page or column:
    /// the header row's id, cells and height.
    repeat: Option<(NodeId, Vec<CellPlan>, f32)>,
}

/// The rows of every table, set ahead, by row id.
pub type Plans = HashMap<NodeId, RowPlan>;

/// The tables of a paragraph list: (first row, rows after it), as indices.
fn tables_of(paras: &[ParagraphNode], meta: &UiMeta) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, p) in paras.iter().enumerate() {
        if p.style_id != TABLE {
            continue;
        }
        let starts = meta.tables.contains_key(&p.id.to_string());
        match out.last_mut() {
            Some(r) if r.end == i && !starts => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

/// A cell of a row as a paragraph of its own, in the row's style, with the
/// row's formatting of its letters.
fn cell_par(row: &ParagraphNode, start: usize, text: &str) -> ParagraphNode {
    let mut p = ParagraphNode::new(row.index.clone(), TABLE, text);
    let n = p.text.chars().count();
    let end = start + text.chars().count();
    p.spans = row
        .spans
        .iter()
        .filter(|s| s.end > start && s.start < end)
        .map(|s| TextSpan::new(s.start.max(start) - start, s.end.min(end) - start, s.format.clone()))
        .filter(|s| s.end > s.start && s.end <= n)
        .collect();
    p.style_patches = row.style_patches.clone();
    p
}

/// Sets a cell's text at `width`; no lines for an empty cell.
fn set_cell(engine: &TypesettingEngine, style: &ParagraphStyle, p: &ParagraphNode, width: f32) -> Vec<LineBox> {
    if p.text.trim().is_empty() {
        return Vec::new();
    }
    let family = engine.font_manager.face_for(&style.font_family, style.font_weight);
    engine.typeset_paragraph_shaped_with_style(p, Some(style), &family, &MeasureProfile::uniform(width.max(4.0)), style.font_size_pt, style.line_height_pt)
}

/// The width the letters of lines take.
fn ink_width(lines: &[LineBox]) -> f32 {
    lines
        .iter()
        .map(|l| {
            let lo = l.glyphs.iter().map(|g| g.x).fold(f32::MAX, f32::min);
            let hi = l.glyphs.iter().map(|g| g.x + g.width).fold(f32::MIN, f32::max);
            if hi > lo { hi - lo } else { 0.0 }
        })
        .fold(0.0, f32::max)
}

/// The widths of the columns of a table `width` wide, from what is in them:
/// each column as wide as its longest line when they all fit, else as much
/// more than its longest word as there is room for.
fn auto_widths(engine: &TypesettingEngine, style: &ParagraphStyle, rows: &[Vec<ParagraphNode>], n: usize, width: f32) -> Vec<f32> {
    const WIDE: f32 = 100_000.0;
    let mut most = vec![0.0f32; n];
    let mut least = vec![0.0f32; n];
    for row in rows {
        for (c, p) in row.iter().enumerate() {
            if p.text.trim().is_empty() {
                continue;
            }
            most[c] = most[c].max(ink_width(&set_cell(engine, style, p, WIDE)));
            for w in p.text.split_whitespace() {
                let mut word = p.clone();
                word.text = w.to_string();
                word.spans.clear();
                least[c] = least[c].max(ink_width(&set_cell(engine, style, &word, WIDE)));
            }
        }
    }
    let pad = 2.0 * PAD_X;
    let most: Vec<f32> = most.iter().map(|w| w + pad).collect();
    let least: Vec<f32> = least.iter().map(|w| (w + pad).min(width)).collect();
    let (sum_most, sum_least): (f32, f32) = (most.iter().sum(), least.iter().sum());
    if sum_most <= width {
        // All fit on one line: the room left goes to each by its text.
        let extra = width - sum_most;
        return most.iter().map(|m| m + extra * m / sum_most.max(1.0)).collect();
    }
    if sum_least <= width {
        let flex: f32 = most.iter().zip(&least).map(|(m, l)| m - l).sum();
        let room = width - sum_least;
        return most.iter().zip(&least).map(|(m, l)| l + if flex > 0.0 { room * (m - l) / flex } else { room / n as f32 }).collect();
    }
    least.iter().map(|l| width * l / sum_least.max(1.0)).collect()
}

/// Sets every table of the book ahead and leaves each row to the engine as
/// a picture of its height. `content_w` is the width of the text block.
/// `heads`: the rows that start a page or column of a table with a header,
/// found in a layout before (`draw`), that get the header set over them.
pub fn prepare(doc: &mut DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine, content_w: f32, heads: &HashSet<NodeId>) -> Plans {
    let mut plans = Plans::new();
    let styles = doc.paragraph_styles.clone();
    for sec in doc.sections.iter_mut() {
        let cols = sec.column_count.unwrap_or(1).max(1) as f32;
        let gutter = sec.column_gutter_pt.unwrap_or(0.0);
        let col_w = ((content_w - gutter * (cols - 1.0)) / cols).max(20.0);
        let Some(flow) = sec.main_flow_mut() else { continue };
        let tables = tables_of(&flow.paragraphs, meta);
        for range in tables {
            let first = &flow.paragraphs[range.start];
            let span = crate::layout::spans_columns(first);
            let width = if span { content_w } else { col_w };
            let style = first.effective_style(&styles);
            let style = ParagraphStyle { first_line_indent_pt: 0.0, indent_start_pt: 0.0, indent_end_pt: 0.0, alignment: TextAlignment::Right, center_last_line: false, ..style };
            // Each row's cells as paragraphs, with where each starts in the
            // row's text (in bytes).
            let mut starts: Vec<Vec<u32>> = Vec::new();
            let rows: Vec<Vec<ParagraphNode>> = flow.paragraphs[range.clone()]
                .iter()
                .map(|row| {
                    let (mut at, mut byte) = (0, 0);
                    let mut row_starts = Vec::new();
                    let ps = cells(&row.text)
                        .into_iter()
                        .map(|t| {
                            let p = cell_par(row, at, t);
                            row_starts.push(byte as u32);
                            at += t.chars().count() + 1;
                            byte += t.len() + CELL.len_utf8();
                            p
                        })
                        .collect();
                    starts.push(row_starts);
                    ps
                })
                .collect();
            let n = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
            let first_id = first.id;
            let tm = meta.tables.get(&first.id.to_string()).cloned().unwrap_or_default();
            let set = tm.widths.clone();
            let widths: Vec<f32> = if set.len() == n && set.iter().all(|w| *w > 0.0) {
                let sum: f32 = set.iter().sum();
                set.iter().map(|w| width * w / sum).collect()
            } else {
                auto_widths(engine, &style, &rows, n, width)
            };
            let last = range.end - 1;
            // Each column's style: its alignment, and bold in a header.
            let col_style = |c: usize, bold: bool| {
                let alignment = match tm.align.get(c).map(String::as_str) {
                    Some("center") => TextAlignment::Center,
                    Some("left") => TextAlignment::Left,
                    _ => TextAlignment::Right,
                };
                ParagraphStyle { alignment, font_weight: if bold { tok_core::styles::FONT_WEIGHT_BOLD } else { style.font_weight }, ..style.clone() }
            };
            let mut header_plan: Option<(NodeId, Vec<CellPlan>, f32)> = None;
            for (k, ((i, row_cells), row_starts)) in range.clone().zip(rows).zip(starts).enumerate() {
                let bold = tm.header && k == 0;
                // Right to left: the first cell at the right.
                let mut x = width;
                let mut cells_out = Vec::new();
                let mut tallest = style.line_height_pt;
                for c in 0..n {
                    let w = widths[c];
                    x -= w;
                    let cs = col_style(c, bold);
                    let mut lines = row_cells.get(c).map(|p| set_cell(engine, &cs, p, w - 2.0 * PAD_X)).unwrap_or_default();
                    // Places in the cell as places in the row, for the cursor.
                    let from = row_starts.get(c).copied().unwrap_or(0);
                    for g in lines.iter_mut().flat_map(|l| l.glyphs.iter_mut()) {
                        g.cluster += from;
                    }
                    if let Some(l) = lines.last() {
                        tallest = tallest.max(l.baseline_y + style.font_size_pt * 0.3);
                    }
                    cells_out.push((x, w, lines));
                }
                let height = (tallest + 2.0 * PAD_Y).ceil();
                let p = &mut flow.paragraphs[i];
                if bold {
                    header_plan = Some((p.id, cells_out.clone(), height));
                }
                let repeat = if k > 0 && tm.header && heads.contains(&p.id) { header_plan.clone() } else { None };
                let total = height + repeat.as_ref().map_or(0.0, |r| r.2);
                plans.insert(p.id, RowPlan { cells: cells_out, width, height, table: first_id, first: k == 0, header: tm.header, rules: tm.rules.clone(), repeat });
                // The footnotes referred to in its cells stay anchored to the
                // row, so the engine sets them on the row's page.
                let refs: Vec<TextSpan> = p
                    .spans
                    .iter()
                    .filter(|s| s.format.character_style_id.as_deref().is_some_and(|c| c.starts_with("fn:")))
                    .map(|s| TextSpan::new(0, 0, s.format.clone()))
                    .collect();
                p.text.clear();
                p.spans = refs;
                p.image = Some(ImageAttachment {
                    asset_path: format!("{ROW_ASSET}{}", p.id),
                    width_pt: width,
                    height_pt: total,
                    intrinsic_width_px: 1,
                    intrinsic_height_px: 1,
                    alignment: TextAlignment::Center,
                    caption: None,
                    page_fill: Default::default(),
                    stretch: false,
                });
                p.style_patches.push(StylePatch {
                    space_before_pt: Some(if k == 0 { AROUND } else { 0.0 }),
                    space_after_pt: Some(if i == last { AROUND } else { 0.0 }),
                    first_line_indent_pt: Some(0.0),
                    ..Default::default()
                });
            }
        }
    }
    plans
}

/// Whether a picture keeps the place of a row of a table (not one to fit).
pub fn is_row(asset: &str) -> bool {
    asset.starts_with(ROW_ASSET)
}

/// Puts each row's cells and rules where the engine placed its picture.
/// Returns the rows of tables with a header that start a page or column,
/// for the header to be set over them (`prepare`'s `heads`).
pub fn draw(pages: &mut [PageLayoutBox], plans: &Plans) -> HashSet<NodeId> {
    let mut heads = HashSet::new();
    if plans.is_empty() {
        return heads;
    }
    for page in pages.iter_mut() {
        let rows: Vec<_> = page.images.iter().filter(|im| is_row(&im.asset_path)).cloned().collect();
        if rows.is_empty() {
            continue;
        }
        page.images.retain(|im| !is_row(&im.asset_path));
        for im in &rows {
            let Some(id) = im.paragraph_id else { continue };
            let Some(plan) = plans.get(&id) else { continue };
            let r = im.rect;
            // Right under another row of its table: they share a rule.
            let under = rows.iter().any(|o| {
                (o.rect.y + o.rect.height - r.y).abs() < 0.5
                    && o.rect.x < r.x + r.width
                    && r.x < o.rect.x + o.rect.width
                    && o.paragraph_id.and_then(|i| plans.get(&i)).is_some_and(|p| p.table == plan.table)
            });
            if plan.header && !plan.first && !under {
                heads.insert(id);
            }
            let left = r.x + (r.width - plan.width).max(0.0) / 2.0;
            let mut y = r.y;
            let mut top = !under;
            if let Some((hid, cells, h)) = &plan.repeat {
                if !under {
                    put_row(page, *hid, cells, plan, left, y, *h, true);
                    top = false;
                }
                y += h;
            }
            put_row(page, id, &plan.cells, plan, left, y, plan.height, top);
        }
    }
    heads
}

/// The cells of a row and its rules, `h` high from `y`.
#[allow(clippy::too_many_arguments)]
fn put_row(page: &mut PageLayoutBox, id: NodeId, cells: &[CellPlan], plan: &RowPlan, left: f32, y: f32, h: f32, top: bool) {
    for (c, (x, w, lines)) in cells.iter().enumerate() {
        let mut lines = lines.clone();
        for l in lines.iter_mut() {
            l.paragraph_id = Some(id);
        }
        page.frames.push(TextFrameBox {
            frame_id: format!("tbl_{id}_{c}"),
            flow_id: "table".into(),
            rect: PhysicalRect::new(left + x + PAD_X, y + PAD_Y, (w - 2.0 * PAD_X).max(1.0), (h - 2.0 * PAD_Y).max(1.0)),
            lines,
        });
    }
    if plan.rules == "none" {
        return;
    }
    let inner: Vec<String> = cells.iter().skip(1).map(|(x, w, _)| format!("{:.2}", x + w)).collect();
    let kind = if plan.rules == "rows" { "rows" } else { "all" };
    page.ornaments.push(PlacedOrnamentBox {
        ornament_id: "table".into(),
        asset_path: Some(format!("{RULES_ASSET}{:.2}x{:.2}/{}/{RULE:.2}/{}/{kind}", plan.width, h, inner.join(","), u8::from(top))),
        rect: PhysicalRect::new(left, y, plan.width, h),
        color: tok_core::styles::Color::Rgb { r: 0.0, g: 0.0, b: 0.0 },
    });
}

/// The SVG of a row's rules from its asset path (after `RULES_ASSET`).
pub fn rules_svg(rest: &str) -> Option<String> {
    let mut parts = rest.split('/');
    let (w, h) = parts.next()?.split_once('x')?;
    let (w, h): (f32, f32) = (w.parse().ok()?, h.parse().ok()?);
    let xs: Vec<f32> = parts.next()?.split(',').filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
    let t: f32 = parts.next()?.parse().ok()?;
    let top = parts.next() != Some("0");
    // "rows": only the rules across, between the rows.
    let sides = parts.next() != Some("rows");
    let bar = |x: f32, y: f32, bw: f32, bh: f32| format!(r##"<rect x="{x:.2}" y="{y:.2}" width="{bw:.2}" height="{bh:.2}" fill="#000000"/>"##);
    let mut body = String::new();
    if top {
        body += &bar(0.0, 0.0, w, t);
    }
    body += &bar(0.0, h - t, w, t);
    if sides {
        body += &bar(0.0, 0.0, t, h);
        body += &bar(w - t, 0.0, t, h);
        for x in xs {
            body += &bar(x - t / 2.0, 0.0, t, h);
        }
    }
    Some(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:.2} {h:.2}">{body}</svg>"#))
}
