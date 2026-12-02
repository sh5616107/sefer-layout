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
//!
//! A merged cell (`TableMeta::merges`) is set at the width of the columns it
//! takes, and the cells it covers stay in the row's text, empty. A cell over
//! several rows is drawn in each of them, its lines where they fall, and
//! keeps its rows on one page unless they are taller than a page.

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
/// The style of a row in the layout that a merged cell goes on from: as
/// `TABLE`, kept with the next row.
const KEEP: &str = "table~keep";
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
    /// In a part set in several columns: in one column, not across them all
    /// (as it is unless set).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub column: bool,
    /// The merged cells. Left out of the file when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub merges: Vec<Merge>,
}

/// A merged cell: from row `row` and column `col` (counted from the table's
/// first row and its first column, at the right), over `rows` rows and
/// `cols` columns. The text is the first cell's; the others stay empty.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Merge {
    pub row: usize,
    pub col: usize,
    pub rows: usize,
    pub cols: usize,
}

/// What a place of a table's grid holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// A cell of its own.
    Free,
    /// The first cell of merge `m`.
    Anchor(usize),
    /// A cell that merge `m` covers.
    Covered(usize),
}

/// The grid of a table of `rows` rows and `cols` columns with `merges`, and
/// the merges it keeps (cut to the table, those over one cell and those
/// over another merge dropped), which its slots point to.
pub fn grid(merges: &[Merge], rows: usize, cols: usize) -> (Vec<Vec<Slot>>, Vec<Merge>) {
    let mut slots = vec![vec![Slot::Free; cols]; rows];
    let mut kept = Vec::new();
    for m in merges {
        if m.row >= rows || m.col >= cols {
            continue;
        }
        let m = Merge { rows: m.rows.max(1).min(rows - m.row), cols: m.cols.max(1).min(cols - m.col), ..*m };
        if m.rows * m.cols < 2 {
            continue;
        }
        let free = (m.row..m.row + m.rows).all(|r| (m.col..m.col + m.cols).all(|c| slots[r][c] == Slot::Free));
        if !free {
            continue;
        }
        let k = kept.len();
        for r in m.row..m.row + m.rows {
            for c in m.col..m.col + m.cols {
                slots[r][c] = if (r, c) == (m.row, m.col) { Slot::Anchor(k) } else { Slot::Covered(k) };
            }
        }
        kept.push(m);
    }
    (slots, kept)
}

/// The cells of a row's text.
pub fn cells(text: &str) -> Vec<&str> {
    text.split(CELL).collect()
}

/// A cell of a row as drawn.
#[derive(Clone, Debug)]
struct CellPlan {
    /// Where it starts from the table's left edge, and its width (between
    /// its rules).
    x: f32,
    w: f32,
    /// Its lines, baselines from the cell's top in this row.
    lines: Vec<LineBox>,
    /// A cell merged from a row above: the row whose text it shows.
    owner: Option<NodeId>,
}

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
    /// Where a merged cell goes on into the row below: no rule between them
    /// (from the table's left edge, from and to).
    gaps: Vec<(f32, f32)>,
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
    let mut keep = false;
    for sec in doc.sections.iter_mut() {
        let cols = sec.column_count.unwrap_or(1).max(1) as f32;
        let gutter = sec.column_gutter_pt.unwrap_or(0.0);
        let col_w = ((content_w - gutter * (cols - 1.0)) / cols).max(20.0);
        let Some(flow) = sec.main_flow_mut() else { continue };
        let tables = tables_of(&flow.paragraphs, meta);
        for range in tables {
            let first = &flow.paragraphs[range.start];
            let tm = meta.tables.get(&first.id.to_string()).cloned().unwrap_or_default();
            // In several columns a table goes across them all unless set
            // to stay in one.
            let span = cols > 1.0 && (crate::layout::spans_columns(first) || !tm.column);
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
            let (slots, merges) = grid(&tm.merges, rows.len(), n);
            let set = tm.widths.clone();
            let widths: Vec<f32> = if set.len() == n && set.iter().all(|w| *w > 0.0) {
                let sum: f32 = set.iter().sum();
                set.iter().map(|w| width * w / sum).collect()
            } else {
                // A cell over several columns does not widen any one of them.
                let alone: Vec<Vec<ParagraphNode>> = rows
                    .iter()
                    .enumerate()
                    .map(|(k, r)| {
                        r.iter()
                            .enumerate()
                            .map(|(c, p)| {
                                let mut p = p.clone();
                                if !matches!(slots[k][c], Slot::Free) && !matches!(slots[k][c], Slot::Anchor(m) if merges[m].cols == 1) {
                                    p.text.clear();
                                    p.spans.clear();
                                }
                                p
                            })
                            .collect()
                    })
                    .collect();
                auto_widths(engine, &style, &alone, n, width)
            };
            // Where columns `c..c + k` start from the table's left edge (the
            // first column at the right), and how wide they are together.
            let span_x = |c: usize, k: usize| -> (f32, f32) { (width - widths[..c + k].iter().sum::<f32>(), widths[c..c + k].iter().sum()) };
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
            // How high a cell's text is, from the cell's top.
            let text_h = |lines: &[LineBox]| lines.last().map_or(style.line_height_pt, |l| style.line_height_pt.max(l.baseline_y + style.font_size_pt * 0.3));
            // Each cell's lines (none for one that a merge covers), and the
            // height of each row by its cells of one row.
            let mut set_lines: Vec<Vec<Option<Vec<LineBox>>>> = Vec::new();
            let mut heights: Vec<f32> = Vec::new();
            for (k, (row_cells, row_starts)) in rows.iter().zip(&starts).enumerate() {
                let bold = tm.header && k == 0;
                let mut tallest = style.line_height_pt;
                let mut out = Vec::new();
                for c in 0..n {
                    let (cols, alone) = match slots[k][c] {
                        Slot::Free => (1, true),
                        Slot::Anchor(m) => (merges[m].cols, merges[m].rows == 1),
                        Slot::Covered(_) => {
                            out.push(None);
                            continue;
                        }
                    };
                    let w = span_x(c, cols).1;
                    let mut lines = row_cells.get(c).map(|p| set_cell(engine, &col_style(c, bold), p, w - 2.0 * PAD_X)).unwrap_or_default();
                    // Places in the cell as places in the row, for the cursor.
                    let from = row_starts.get(c).copied().unwrap_or(0);
                    for g in lines.iter_mut().flat_map(|l| l.glyphs.iter_mut()) {
                        g.cluster += from;
                    }
                    if alone {
                        tallest = tallest.max(text_h(&lines));
                    }
                    out.push(Some(lines));
                }
                heights.push((tallest + 2.0 * PAD_Y).ceil());
                set_lines.push(out);
            }
            // A cell over several rows: the last of them grows when the cell
            // needs more room than they have.
            let mut tall: Vec<&Merge> = merges.iter().filter(|m| m.rows > 1).collect();
            tall.sort_by_key(|m| m.row + m.rows);
            for m in tall {
                let need = (text_h(set_lines[m.row][m.col].as_deref().unwrap_or(&[])) + 2.0 * PAD_Y).ceil();
                let have: f32 = heights[m.row..m.row + m.rows].iter().sum();
                if need > have {
                    heights[m.row + m.rows - 1] += need - have;
                }
            }
            // The lines of a cell over several rows that fall in row `j`,
            // from that row's top.
            let part = |m: &Merge, lines: &[LineBox], j: usize| -> Vec<LineBox> {
                let off = |r: usize| heights[m.row..r].iter().sum::<f32>();
                lines
                    .iter()
                    .filter(|l| {
                        // The first row the line ends inside.
                        let bottom = PAD_Y + l.baseline_y + style.font_size_pt * 0.3;
                        (m.row..m.row + m.rows).find(|&r| bottom <= off(r + 1) + 0.01).unwrap_or(m.row + m.rows - 1) == j
                    })
                    .map(|l| {
                        let mut l = l.clone();
                        l.baseline_y -= off(j);
                        l
                    })
                    .collect()
            };
            let ids: Vec<NodeId> = flow.paragraphs[range.clone()].iter().map(|p| p.id).collect();
            let mut header_plan: Option<(NodeId, Vec<CellPlan>, f32)> = None;
            for (k, i) in range.clone().enumerate() {
                let bold = tm.header && k == 0;
                // Right to left: the first cell at the right.
                let mut cells_out = Vec::new();
                for c in 0..n {
                    match slots[k][c] {
                        Slot::Free => {
                            let (x, w) = span_x(c, 1);
                            cells_out.push(CellPlan { x, w, lines: set_lines[k][c].take().unwrap_or_default(), owner: None });
                        }
                        // A merged cell, in its first column.
                        Slot::Anchor(m) | Slot::Covered(m) if merges[m].col == c => {
                            let m = &merges[m];
                            let (x, w) = span_x(c, m.cols);
                            let all = set_lines[m.row][c].as_deref().unwrap_or(&[]);
                            let lines = if m.rows == 1 { all.to_vec() } else { part(m, all, k) };
                            cells_out.push(CellPlan { x, w, lines, owner: (k != m.row).then(|| ids[m.row]) });
                        }
                        _ => {}
                    }
                }
                let gaps: Vec<(f32, f32)> = merges
                    .iter()
                    .filter(|m| m.row <= k && k + 1 < m.row + m.rows)
                    .map(|m| {
                        let (x, w) = span_x(m.col, m.cols);
                        (x, x + w)
                    })
                    .collect();
                let height = heights[k];
                let p = &mut flow.paragraphs[i];
                if bold {
                    header_plan = Some((p.id, cells_out.clone(), height));
                }
                let repeat = if k > 0 && tm.header && heads.contains(&p.id) { header_plan.clone() } else { None };
                let total = height + repeat.as_ref().map_or(0.0, |r| r.2);
                // A row that a merged cell goes on from stays on the page of
                // the row below it.
                if !gaps.is_empty() {
                    p.style_id = KEEP.into();
                    keep = true;
                }
                plans.insert(p.id, RowPlan { cells: cells_out, width, height, table: first_id, first: k == 0, header: tm.header, rules: tm.rules.clone(), gaps, repeat });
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
                    column_span: span.then_some(tok_core::styles::ColumnSpanMode::SpanAllColumns),
                    space_before_pt: Some(if k == 0 { AROUND } else { 0.0 }),
                    space_after_pt: Some(if i == last { AROUND } else { 0.0 }),
                    first_line_indent_pt: Some(0.0),
                    ..Default::default()
                });
            }
        }
    }
    if keep {
        let mut st = styles.iter().find(|s| s.id == TABLE).cloned().unwrap_or_default();
        st.id = KEEP.into();
        st.keep_with_next = true;
        doc.paragraph_styles.push(st);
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
            // Right over another row of its table: a merged cell goes on
            // into it with no rule between them.
            let over = rows.iter().any(|o| {
                (r.y + r.height - o.rect.y).abs() < 0.5
                    && o.rect.x < r.x + r.width
                    && r.x < o.rect.x + o.rect.width
                    && o.paragraph_id.and_then(|i| plans.get(&i)).is_some_and(|p| p.table == plan.table)
            });
            let left = r.x + (r.width - plan.width).max(0.0) / 2.0;
            let mut y = r.y;
            let mut top = !under;
            if let Some((hid, cells, h)) = &plan.repeat {
                if !under {
                    put_row(page, *hid, cells, plan, left, y, *h, true, &[]);
                    top = false;
                }
                y += h;
            }
            put_row(page, id, &plan.cells, plan, left, y, plan.height, top, if over { &plan.gaps } else { &[] });
        }
    }
    heads
}

/// The cells of a row and its rules, `h` high from `y`, with no rule under
/// it at `gaps`.
#[allow(clippy::too_many_arguments)]
fn put_row(page: &mut PageLayoutBox, id: NodeId, cells: &[CellPlan], plan: &RowPlan, left: f32, y: f32, h: f32, top: bool, gaps: &[(f32, f32)]) {
    for (c, cell) in cells.iter().enumerate() {
        let mut lines = cell.lines.clone();
        for l in lines.iter_mut() {
            l.paragraph_id = Some(cell.owner.unwrap_or(id));
        }
        page.frames.push(TextFrameBox {
            frame_id: format!("tbl_{id}_{c}"),
            flow_id: "table".into(),
            rect: PhysicalRect::new(left + cell.x + PAD_X, y + PAD_Y, (cell.w - 2.0 * PAD_X).max(1.0), (h - 2.0 * PAD_Y).max(1.0)),
            lines,
        });
    }
    if plan.rules == "none" {
        return;
    }
    let inner: Vec<String> = cells.iter().skip(1).map(|c| format!("{:.2}", c.x + c.w)).collect();
    let kind = if plan.rules == "rows" { "rows" } else { "all" };
    let gaps: String = gaps.iter().map(|(a, b)| format!("{a:.2}-{b:.2}")).collect::<Vec<_>>().join(",");
    let gaps = if gaps.is_empty() { gaps } else { format!("/{gaps}") };
    page.ornaments.push(PlacedOrnamentBox {
        ornament_id: "table".into(),
        asset_path: Some(format!("{RULES_ASSET}{:.2}x{:.2}/{}/{RULE:.2}/{}/{kind}{gaps}", plan.width, h, inner.join(","), u8::from(top))),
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
    // Where a merged cell goes on below: no rule under the row there.
    let mut gaps: Vec<(f32, f32)> = parts
        .next()
        .unwrap_or("")
        .split(',')
        .filter_map(|g| g.split_once('-'))
        .filter_map(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
        .collect();
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let bar = |x: f32, y: f32, bw: f32, bh: f32| format!(r##"<rect x="{x:.2}" y="{y:.2}" width="{bw:.2}" height="{bh:.2}" fill="#000000"/>"##);
    let mut body = String::new();
    if top {
        body += &bar(0.0, 0.0, w, t);
    }
    let mut from = 0.0;
    for (a, b) in gaps {
        if a > from {
            body += &bar(from, h - t, a - from, t);
        }
        from = from.max(b);
    }
    if w > from {
        body += &bar(from, h - t, w - from, t);
    }
    if sides {
        body += &bar(0.0, 0.0, t, h);
        body += &bar(w - t, 0.0, t, h);
        for x in xs {
            body += &bar(x - t / 2.0, 0.0, t, h);
        }
    }
    Some(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:.2} {h:.2}">{body}</svg>"#))
}
