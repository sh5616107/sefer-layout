//! A picture and a table in a footnote. A footnote stays one paragraph (its
//! reference finds it by its id); its picture is the paragraph's own
//! picture, and its table is kept by the note's id in `UiMeta::note_tables`.
//!
//! For the layout (`prepare`) the two become one box under the note's text:
//! the note's picture is swapped for an empty one as high as the picture and
//! the table together, which the engine keeps a line for at the foot of the
//! page. After the layout (`place`) the picture and the table's rows are put
//! where that line fell, and `table::draw` draws the rows.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use tok_core::id::NodeId;
use tok_core::model::{DocumentRoot, FlowType, ImageAttachment, ParagraphNode};
use tok_core::spans::TextSpan;
use tok_core::styles::{ParagraphStyle, TextAlignment};
use tok_typeset::engine::TypesettingEngine;
use tok_typeset::geometry::{PageLayoutBox, PhysicalRect};

use crate::meta::UiMeta;
use crate::table::{Plans, TableMeta, TABLE};

/// A table in a footnote: its rows (the cells' text side by side with
/// `table::CELL` between them, as a row of the text) and its settings.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NoteTable {
    pub rows: Vec<NoteRow>,
    pub table: TableMeta,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NoteRow {
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<TextSpan>,
}

/// The empty picture that keeps the place of a note's box, by the note's id.
const BOX_ASSET: &str = "tpl/notebox/";
/// Space between the note's text and its box, and between its picture and
/// its table, in points.
const GAP: f32 = 3.0;

/// A part of a note's box, on a line of its own: its picture or a row of
/// its table, with the space above it.
#[derive(Clone, Debug)]
enum Part {
    Picture(ImageAttachment),
    Row(NodeId),
}

/// What goes in a note's box, part by part: (part, space above, height).
#[derive(Clone, Debug)]
pub struct NoteBox {
    parts: Vec<(Part, f32, f32)>,
    /// The width of the table.
    table_w: f32,
}

/// The boxes of the notes, by note id.
pub type Boxes = HashMap<NodeId, NoteBox>;

/// Sets every note's table ahead (into `plans`) and swaps each note's
/// picture and table for one empty picture in parts: the picture, then each
/// row, so that a long table breaks between rows from page to page.
/// `content_w` is the width of the text block, the notes' width.
pub fn prepare(doc: &mut DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine, content_w: f32, plans: &mut Plans) -> Boxes {
    let mut boxes = Boxes::new();
    let styles = doc.paragraph_styles.clone();
    for sec in doc.sections.iter_mut() {
        for flow in sec.flows.iter_mut().filter(|f| f.flow_type == FlowType::Footnote) {
            for note in flow.paragraphs.iter_mut() {
                let table = meta.note_tables.get(&note.id.to_string()).filter(|t| !t.rows.is_empty());
                if note.image.is_none() && table.is_none() {
                    continue;
                }
                let mut parts = Vec::new();
                let mut width = 0.0f32;
                if let Some(img) = note.image.take() {
                    width = img.width_pt;
                    parts.push((Part::Picture(img.clone()), GAP, img.height_pt.max(1.0)));
                }
                if let Some(t) = table {
                    let mut rows: Vec<ParagraphNode> = t
                        .rows
                        .iter()
                        .map(|r| {
                            let mut p = ParagraphNode::new(note.index.clone(), TABLE, &r.text);
                            let n = p.text.chars().count();
                            p.spans = r.spans.iter().filter(|s| s.end <= n && s.end > s.start).cloned().collect();
                            p
                        })
                        .collect();
                    // In the notes' letters.
                    let style = note.effective_style(&styles);
                    let style = ParagraphStyle { first_line_indent_pt: 0.0, indent_start_pt: 0.0, indent_end_pt: 0.0, alignment: TextAlignment::Right, center_last_line: false, ..style };
                    crate::table::plan_table(&mut rows, &t.table, content_w, false, &style, engine, &HashSet::new(), plans);
                    for (k, r) in rows.iter().enumerate() {
                        if let Some(p) = plans.get(&r.id) {
                            parts.push((Part::Row(r.id), if k == 0 { GAP } else { 0.0 }, p.height()));
                        }
                    }
                    width = content_w;
                }
                let heights: Vec<f32> = parts.iter().map(|(_, pad, h)| pad + h).collect();
                note.image = Some(ImageAttachment {
                    asset_path: format!("{BOX_ASSET}{}", note.id),
                    width_pt: width.max(1.0),
                    height_pt: heights.iter().sum(),
                    intrinsic_width_px: 1,
                    intrinsic_height_px: 1,
                    alignment: TextAlignment::Right,
                    caption: None,
                    page_fill: Default::default(),
                    stretch: false,
                    parts_pt: heights,
                });
                boxes.insert(note.id, NoteBox { parts, table_w: content_w });
            }
        }
    }
    boxes
}

/// Puts each note's picture and the rows of its table where the engine
/// placed the parts of the note's box: its last lines, wherever they fell.
pub fn place(pages: &mut [PageLayoutBox], boxes: &Boxes) {
    if boxes.is_empty() {
        return;
    }
    // Every line of each note with a box, in order: (page, frame, line).
    let mut lines: HashMap<NodeId, Vec<(usize, usize, usize)>> = HashMap::new();
    for (pi, page) in pages.iter().enumerate() {
        for (fi, fr) in page.frames.iter().enumerate().filter(|(_, f)| f.frame_id.contains("_footnote_")) {
            for (li, l) in fr.lines.iter().enumerate() {
                if let Some(id) = l.paragraph_id.filter(|id| boxes.contains_key(id)) {
                    lines.entry(id).or_default().push((pi, fi, li));
                }
            }
        }
    }
    let mut add: Vec<(usize, tok_typeset::geometry::PlacedImageBox)> = Vec::new();
    for (id, at) in &lines {
        let b = &boxes[id];
        // The parts are the note's last lines.
        let Some(first) = at.len().checked_sub(b.parts.len()) else { continue };
        for ((part, pad, h), &(pi, fi, li)) in b.parts.iter().zip(&at[first..]) {
            let fr = &pages[pi].frames[fi];
            let l = &fr.lines[li];
            if !l.glyphs.is_empty() {
                continue;
            }
            let y = fr.rect.y + l.baseline_y - l.height + pad;
            let right = fr.rect.x + fr.rect.width;
            match part {
                Part::Picture(img) => {
                    let w = img.width_pt.min(fr.rect.width).max(1.0);
                    let x = match img.alignment {
                        TextAlignment::Center => fr.rect.x + (fr.rect.width - w) / 2.0,
                        TextAlignment::Left => fr.rect.x,
                        _ => right - w,
                    };
                    add.push((pi, crate::pagetpl::picture(img.asset_path.clone(), PhysicalRect::new(x, y, w, *h), (img.intrinsic_width_px, img.intrinsic_height_px))));
                }
                Part::Row(rid) => add.push((pi, crate::table::row_box(*rid, PhysicalRect::new(right - b.table_w, y, b.table_w, *h)))),
            }
        }
    }
    for (pi, im) in add {
        pages[pi].images.push(im);
    }
}
