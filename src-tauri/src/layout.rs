//! Turns the document into pages: the engine's pagination plus everything the
//! interface adds on top of it (hidden parts, generated cover and table of
//! contents, per-part page numbers, running headers, diagnostics).

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use tok_core::id::{FractionalIndex, NodeId};
use tok_core::model::{DocumentRoot, FlowType, ParagraphNode};
use tok_core::overrides::PageBreakMode;
use tok_core::styles::{StylePatch, TextAlignment};
use tok_typeset::diagnostics::DiagnosticSeverity;
use tok_typeset::engine::TypesettingEngine;
use tok_typeset::geometry::{GlyphBox, PageLayoutBox, PhysicalRect, PlacedOrnamentBox, TextFrameBox};
use tok_typeset::gematria::GematriaEngine;
use tok_typeset::multi_flow::SpreadSide;

use crate::book::heading_depth;
use crate::design::{mm_to_pt, Design, TocStyle};
use crate::meta::{text_hash, PartMeta, UiMeta};

#[derive(Clone, Serialize, Debug)]
pub struct HeadingRef {
    pub id: String,
    pub part_id: String,
    pub depth: u8,
    pub text: String,
    pub page: usize,
    /// Its paragraph style ("" for a part listed under its own name).
    pub style: String,
    /// Listed in the table of contents (by its style).
    pub toc: bool,
    /// Place among the paragraphs with text of its part, to tell a heading
    /// that comes right after another.
    #[serde(skip)]
    pub seq: usize,
}

#[derive(Clone, Serialize, Debug)]
pub struct DiagItem {
    pub id: String,
    pub code: String,
    /// "error" | "warning" | "info"
    pub severity: String,
    pub page: usize,
    pub title: String,
    pub message: String,
    pub suggestion: String,
    /// Paragraph the diagnostic is anchored to (survives page renumbering).
    pub anchor: Option<String>,
    pub anchor_hash: Option<u64>,
    pub part_id: Option<String>,
    pub part_name: String,
    /// "open" | "waived" | "recheck"
    pub status: String,
    pub waiver_reason: Option<String>,
    pub waiver_scope: Option<String>,
    /// Fix the interface knows how to apply: "allow_note_split", "page_break",
    /// "none", ...
    pub fix: String,
    /// The spot on the page the problem is about (x, y, width, height in
    /// points from the page's top left), for the page to mark it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<[f32; 4]>,
    /// How big the problem is, for sorting the worst first (a line wider
    /// than its column: by how many points).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// A heading that opens a column although the column before it ends
    /// short: it may be allowed to end that column instead (uneven columns).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
}

#[derive(Default)]
pub struct Layout {
    pub gen: u64,
    pub pages: Vec<PageLayoutBox>,
    /// Section id of the part each page belongs to.
    pub page_part: Vec<String>,
    /// Printed page number per page ("" when the part has no numbering).
    pub labels: Vec<String>,
    pub headings: Vec<HeadingRef>,
    pub diags: Vec<DiagItem>,
    pub stable: bool,
    pub total_ms: u128,
    /// First paragraph on each page, to anchor waivers and cursor sync.
    pub page_first_par: Vec<Option<String>>,
    /// Printed number of each footnote (by footnote id) in this layout.
    pub fn_numbers: HashMap<String, usize>,
    /// Gap between the column bottoms of each page as typeset, before the
    /// short column was spread to close it.
    pub raw_gap: Vec<f32>,
    /// The rows of tables with a header that got it set over them in this
    /// layout, and the ones found starting a page or column (the layout is
    /// done again until the two are the same).
    pub table_heads: HashSet<tok_core::id::NodeId>,
    pub table_heads_found: HashSet<tok_core::id::NodeId>,
    /// The pages each index entry was found on, by entry id, and the places
    /// marked by hand whose paragraph is gone (see `bookindex`).
    pub index_pages: HashMap<String, Vec<usize>>,
    pub index_lost: usize,
}

pub fn gematria_label(n: usize) -> String {
    GematriaEngine::to_hebrew_numeral(n)
}

fn is_generated(pm: &PartMeta) -> bool {
    pm.kind == "cover" || pm.kind == "toc" || is_auto_index(pm)
}

/// An index part built from the book's index entries.
pub fn is_auto_index(pm: &PartMeta) -> bool {
    pm.kind == "index" && pm.auto
}

/// The parts whose pages the index does not look in: the generated ones.
fn generated_parts(doc: &DocumentRoot, meta: &UiMeta) -> HashSet<String> {
    doc.sections
        .iter()
        .map(|s| s.id.to_string())
        .filter(|id| meta.parts.get(id).is_some_and(is_generated))
        .collect()
}

fn new_par(style: &str, text: &str, idx: &mut Option<FractionalIndex>) -> ParagraphNode {
    let next = FractionalIndex::between(idx.as_ref(), None).unwrap_or_else(|_| FractionalIndex::initial());
    *idx = Some(next.clone());
    ParagraphNode::new(next, style, text)
}

/// The title page as one picture the user made: a paragraph holding it on a
/// page of its own, to the edges of the page or inside the margins
/// (`place_page_images` puts it in its place).
fn cover_picture(meta: &UiMeta, engine: &TypesettingEngine, idx: &mut Option<FractionalIndex>) -> ParagraphNode {
    let c = &meta.cover;
    let im = c.image.as_ref().expect("a cover picture");
    let content = engine.content_rect_for_side(SpreadSide::Recto);
    let fill = if c.image_fill == "margins" { tok_core::model::ImagePageFill::Margins } else { tok_core::model::ImagePageFill::Page };
    let img = tok_core::model::ImageAttachment {
        asset_path: im.asset.clone(),
        width_pt: content.width,
        height_pt: (content.height * 0.94).max(10.0),
        intrinsic_width_px: im.w_px,
        intrinsic_height_px: im.h_px,
        alignment: tok_core::styles::TextAlignment::Center,
        caption: None,
        page_fill: fill,
        stretch: c.image_stretch,
        parts_pt: Vec::new(),
    };
    new_par("cover-sub", "", idx).with_image(img)
}

/// Replaces the content of generated parts (cover, table of contents).
fn fill_generated(
    doc: &mut DocumentRoot,
    meta: &UiMeta,
    headings: &[HeadingRef],
    labels_by_par: &HashMap<String, String>,
    index_lines: &HashMap<String, Vec<(&'static str, String)>>,
    engine: &TypesettingEngine,
    content_w: f32,
) {
    let d = &meta.design;
    for sec in doc.sections.iter_mut() {
        let pm = meta.parts.get(&sec.id.to_string()).cloned().unwrap_or_default();
        if !is_generated(&pm) {
            continue;
        }
        let mut idx = None;
        let mut pars: Vec<ParagraphNode> = Vec::new();
        if is_auto_index(&pm) {
            pars = index_lines.get(&pm.index_list).map(|v| v.iter().map(|(st, t)| new_par(st, t, &mut idx)).collect()).unwrap_or_default();
        } else if pm.kind == "cover" && meta.cover.image.is_some() {
            pars.push(cover_picture(meta, engine, &mut idx));
        } else if pm.kind == "cover" && !meta.cover.rows.is_empty() {
            pars = crate::pagetpl::cover_row_pars(meta).into_iter().map(|(p, _)| p).collect();
        } else if pm.kind == "cover" {
            let c = &meta.cover;
            if !c.title.is_empty() {
                pars.push(new_par("cover-title", &c.title, &mut idx));
            }
            if !c.subtitle.is_empty() {
                pars.push(new_par("cover-sub", &c.subtitle, &mut idx));
            }
            if !c.author.is_empty() {
                pars.push(new_par("cover-author", &c.author, &mut idx));
            }
            for l in c.lines.iter().filter(|l| !l.text.trim().is_empty()) {
                let mut p = new_par("cover-free", l.text.trim(), &mut idx);
                if l.size > 0.5 {
                    p.style_patches.push(StylePatch { font_size_pt: Some(l.size), line_height_pt: Some((l.size * 1.3).round()), ..Default::default() });
                }
                pars.push(p);
            }
            let pl = [c.place.as_str(), c.year.as_str()]
                .iter()
                .filter(|s| !s.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            if !pl.is_empty() {
                pars.push(new_par("cover-place", &pl, &mut idx));
            }
        } else {
            let title = if d.toc_title.trim().is_empty() { "תוכן העניינים" } else { d.toc_title.trim() };
            let mut head = new_par("toc-title", title, &mut idx);
            if let Some(orn) = crate::pagetpl::toc_ornament(meta, content_w / f32::from(d.toc_columns.max(1))) {
                head = head.with_ornament(orn);
            }
            pars.push(head);
            // The font the entries are set in (`Design::paragraph_styles`):
            // measured in another, a line comes out too full.
            let fam = if d.toc_font.is_empty() { &d.body_font } else { &d.toc_font };
            let fm = &engine.font_manager;
            let (reg, bold) = (fm.session(&fm.face_for(fam, 400)), fm.session(&fm.face_for(fam, 700)));
            let measure = |s: &str, size: f32, b: bool| (if b { &bold } else { &reg }).shape(s, size, true).0.total_width_pt;
            let avail_full = content_w / f32::from(d.toc_columns.max(1));
            for (h, t) in toc_entries(headings, meta) {
                let style = if h.style.is_empty() { "h1".to_string() } else { h.style.clone() };
                let title = meta.toc_overrides.get(&h.id).cloned().unwrap_or_else(|| h.text.clone());
                let pid = format!("toc-{style}");
                if !t.page {
                    pars.push(new_par(&pid, &title, &mut idx));
                    continue;
                }
                let label = labels_by_par.get(&h.id).cloned().unwrap_or_default();
                let size = t.size_pt(d.body_size);
                let indent = t.indent_pt(&style);
                let text = match d.toc_leader.as_str() {
                    "none" => format!("{title}\u{00A0}\u{00A0}{label}"),
                    _ => {
                        let ch = if d.toc_leader == "line" { "_" } else { "." };
                        let cw = measure(ch, size, t.bold).max(0.5);
                        // Measured in the line's own size and weight, with room
                        // to spare: `align_toc_lines` spreads the leader over
                        // the whole width after.
                        let used = measure(&format!("{title}  {label}"), size, t.bold);
                        let n = ((avail_full - indent - used) / cw).floor() - 3.0;
                        let n = n.clamp(1.0, 200.0) as usize;
                        format!("{title}\u{00A0}{}\u{00A0}{label}", ch.repeat(n))
                    }
                };
                pars.push(new_par(&pid, &text, &mut idx));
            }
        }
        if let Some(flow) = sec.main_flow_mut() {
            flow.paragraphs = pars;
        }
    }
}

/// The lines of the table of contents in book order, each with how it is set.
fn toc_entries<'a>(headings: &'a [HeadingRef], meta: &UiMeta) -> Vec<(&'a HeadingRef, TocStyle)> {
    let d = &meta.design;
    headings
        .iter()
        .filter(|h| h.toc && !meta.toc_hidden.contains(&h.id))
        .map(|h| (h, d.toc_style(if h.style.is_empty() { "h1" } else { &h.style })))
        .collect()
}

fn collect_headings(doc: &DocumentRoot, meta: &UiMeta) -> Vec<HeadingRef> {
    let mut out = Vec::new();
    let d = &meta.design;
    for sec in &doc.sections {
        let pm = meta.parts.get(&sec.id.to_string()).cloned().unwrap_or_default();
        if !pm.in_toc || is_generated(&pm) {
            continue;
        }
        let Some(flow) = sec.main_flow() else { continue };
        let mut had = false;
        let mut seq = 0;
        for p in &flow.paragraphs {
            if p.text.trim().is_empty() {
                continue;
            }
            seq += 1;
            let Some(depth) = heading_depth(&p.style_id) else { continue };
            let toc = d.toc_style(&p.style_id).show;
            if d.head_in_toc(&p.style_id) || toc {
                had = true;
                out.push(HeadingRef {
                    id: p.id.to_string(),
                    part_id: sec.id.to_string(),
                    depth,
                    text: heading_text(p),
                    page: 0,
                    style: p.style_id.clone(),
                    toc,
                    seq,
                });
            }
        }
        // A part with no headings of its own is listed under its own name.
        if !had && pm.kind != "body" {
            if let Some(first) = flow.paragraphs.first() {
                out.push(HeadingRef {
                    id: first.id.to_string(),
                    part_id: sec.id.to_string(),
                    depth: 1,
                    text: sec.name.clone(),
                    page: 0,
                    style: String::new(),
                    toc: d.toc_style("h1").show,
                    seq: 0,
                });
            }
        }
    }
    out
}

fn first_page_by_par(pages: &[PageLayoutBox]) -> HashMap<String, usize> {
    let mut m = HashMap::new();
    // Most lines follow a line of the same paragraph: skip those without
    // making a string for each.
    let mut last = None;
    for p in pages {
        for f in &p.frames {
            for l in &f.lines {
                if let Some(id) = l.paragraph_id {
                    if last != Some(id) {
                        last = Some(id);
                        m.entry(id.to_string()).or_insert(p.page_index);
                    }
                }
            }
        }
    }
    m
}

fn page_pars(page: &PageLayoutBox) -> Vec<NodeId> {
    let mut v = Vec::new();
    for f in &page.frames {
        if f.flow_id == "header" {
            continue;
        }
        for l in &f.lines {
            if let Some(id) = l.paragraph_id {
                if v.last() != Some(&id) {
                    v.push(id);
                }
            }
        }
    }
    v
}


/// The first paragraph after a heading opens with a large first word (window)
/// or with its first words in bold, according to the design. The document
/// itself is not changed, only what is typeset.
/// The back of the title page and a blank page are pages even with nothing
/// written on them (the back of the title is the other side of its leaf):
/// an empty one gets one invisible paragraph, so it still takes its page.
fn keep_empty_pages(doc: &mut DocumentRoot, meta: &UiMeta) {
    // A part starts its new page with its first paragraph; the engine skips
    // an empty one, and the break with it, and the part would run on from
    // the page before. Empty paragraphs at the start of a part go.
    for sec in doc.sections.iter_mut() {
        if let Some(flow) = sec.main_flow_mut() {
            let lead = flow.paragraphs.iter().take_while(|p| p.text.trim().is_empty() && p.image.is_none() && p.ornament.is_none()).count();
            if lead > 0 && lead < flow.paragraphs.len() {
                flow.paragraphs.drain(..lead);
            }
        }
    }
    for sec in doc.sections.iter_mut() {
        let kind = meta.parts.get(&sec.id.to_string()).map(|p| p.kind.clone()).unwrap_or_default();
        // The generated parts fill themselves. Every other part keeps at
        // least its page, so a part just added can be seen and reached.
        if matches!(kind.as_str(), "cover" | "toc") {
            continue;
        }
        // The back of the title page filled in its form: those lines, low on
        // the page, in place of anything typed in the part itself.
        if kind == "copyright" && !meta.cover.back.trim().is_empty() {
            let pars = copyright_pars(meta, &doc.paragraph_styles);
            if sec.main_flow_mut().is_none() {
                sec.flows.push(tok_core::model::Flow::new(tok_core::model::FlowId::main(), FlowType::Main));
            }
            if let Some(flow) = sec.main_flow_mut() {
                flow.paragraphs = pars;
            }
            continue;
        }
        if sec
            .flows
            .iter()
            .flat_map(|f| f.paragraphs.iter())
            .any(|p| !p.text.trim().is_empty() || p.image.is_some() || p.ornament.is_some())
        {
            continue;
        }
        if sec.main_flow_mut().is_none() {
            sec.flows.push(tok_core::model::Flow::new(tok_core::model::FlowId::main(), FlowType::Main));
        }
        if let Some(flow) = sec.main_flow_mut() {
            let mut idx = None;
            // A zero-width space: not white space to the engine, so the
            // paragraph is set, and nothing shows.
            flow.paragraphs = vec![new_par("body", "\u{200B}", &mut idx)];
        }
    }
}

/// The lines of the back of the title page as paragraphs, the first one
/// pushed down so the block ends near the foot of the page. The height is
/// estimated with room to spare: the block must never run onto a new page.
fn copyright_pars(meta: &UiMeta, styles: &[tok_core::styles::ParagraphStyle]) -> Vec<ParagraphNode> {
    let d = &meta.design;
    let st = styles.iter().find(|s| s.id == "copyright");
    let size = st.map_or(d.body_size * 0.85, |s| s.font_size_pt);
    let leading = st.map_or(size * 1.45, |s| s.line_height_pt).max(size);
    let after = st.map_or(2.0, |s| s.space_after_pt);
    let width = mm_to_pt(d.page_w - d.margin_inner - d.margin_outer).max(50.0);
    let height = mm_to_pt(d.page_h - d.margin_top - d.margin_bottom).max(50.0);
    let mut idx = None;
    let mut pars: Vec<ParagraphNode> = Vec::new();
    let mut gap = 0.0f32;
    let mut total = 0.0f32;
    for line in meta.cover.back.lines() {
        let t = line.trim();
        if t.is_empty() {
            gap += leading;
            continue;
        }
        let mut p = new_par("copyright", t, &mut idx);
        if gap > 0.0 && !pars.is_empty() {
            p.style_patches.push(StylePatch { space_before_pt: Some(gap), ..Default::default() });
            total += gap;
        }
        gap = 0.0;
        let lines = ((t.chars().count() as f32 * size * 0.5) / width).ceil().max(1.0);
        total += lines * leading + after;
        pars.push(p);
    }
    // Space at the top of a page is dropped, so an invisible first line as
    // tall as the gap pushes the block down.
    let push = (height - total * 1.1 - leading * 1.5).max(0.0);
    if push > leading && !pars.is_empty() {
        let mut idx2 = None;
        let mut spacer = new_par("copyright", "\u{200B}", &mut idx2);
        spacer.style_patches.push(StylePatch { line_height_pt: Some(push), space_after_pt: Some(0.0), ..Default::default() });
        pars.insert(0, spacer);
        // Keep the paragraphs in order: renumber their positions.
        let mut idx3 = None;
        for p in pars.iter_mut() {
            let next = FractionalIndex::between(idx3.as_ref(), None).unwrap_or_else(|_| FractionalIndex::initial());
            idx3 = Some(next.clone());
            p.index = next;
        }
    }
    pars
}

fn apply_openings(doc: &mut DocumentRoot, meta: &UiMeta) {
    let d = &meta.design;
    if d.opening == "off" {
        return;
    }
    // A numbered paragraph starts with its number, so its first word cannot
    // stand large in a window: that paragraph opens bold instead. Only the
    // paragraphs that really get a number give way: with "only the marked
    // paragraphs" numbered, and in the parts that are not numbered, the
    // others keep their window.
    let marked: Option<HashSet<&str>> = (d.par_number_scope == "marked").then(|| meta.par_numbered.iter().map(String::as_str).collect());
    for sec in doc.sections.iter_mut() {
        let kind = meta.parts.get(&sec.id.to_string()).map(|p| p.kind.clone()).unwrap_or_default();
        if matches!(kind.as_str(), "cover" | "toc" | "blank" | "copyright") {
            continue;
        }
        // `number_paragraphs` takes a section with no part as body.
        let numbered_part = numbers_paragraphs(d) && matches!(if kind.is_empty() { "body" } else { kind.as_str() }, "body" | "appendix");
        let Some(flow) = sec.main_flow_mut() else { continue };
        let mut prev_heading = false;
        for p in flow.paragraphs.iter_mut() {
            let is_heading = heading_depth(&p.style_id).is_some();
            let numbered = numbered_part && p.image.is_none() && p.ornament.is_none() && marked.as_ref().is_none_or(|m| m.contains(p.id.to_string().as_str()));
            let window = d.opening == "window" && !numbered;
            let eligible = d.opening_scope == "all" || prev_heading;
            // A window needs a paragraph long enough to fill the lines beside it.
            let long_enough = !window || p.text.chars().count() >= 24 * usize::from(d.dropcap_lines.clamp(2, 5));
            if eligible && long_enough && p.style_id == "body" && !p.text.trim().is_empty() {
                if window {
                    p.style_id = "opening".into();
                }
                {
                    let chars: Vec<char> = p.text.chars().collect();
                    let mut words = 0;
                    let mut end = 0;
                    let mut in_word = false;
                    for (i, c) in chars.iter().enumerate() {
                        if c.is_whitespace() {
                            if in_word {
                                words += 1;
                                in_word = false;
                                if words >= if window { 1 } else { usize::from(d.dropcap_words.clamp(1, 3)) } {
                                    break;
                                }
                            }
                        } else {
                            in_word = true;
                            end = i + 1;
                        }
                    }
                    if end > 0 {
                        let bold = tok_core::styles::CharacterFormat {
                            font_weight: Some(700),
                            font_size_pt: if d.opening_size > 0.0 { Some(d.opening_size) } else { None },
                            ..Default::default()
                        };
                        p.spans = overlay_format(&p.spans, chars.len(), 0, end, &bold);
                    }
                }
            }
            prev_heading = is_heading;
        }
    }
}

/// The character style of the number set at the start of a numbered
/// paragraph (see `number_paragraphs`).
pub const PAR_NUM_STYLE: &str = "par-num";

fn numbers_paragraphs(d: &Design) -> bool {
    matches!(d.par_numbers.as_str(), "hebrew" | "digits")
}

/// A paragraph's number as it is printed: "א." "(א)" "א", or in digits.
pub fn par_number_text(d: &Design, n: usize) -> String {
    let num = if d.par_numbers == "digits" {
        n.to_string()
    } else {
        tok_core::numbering::NumberingFormatter::format(
            &tok_core::numbering::NumberingScheme::HebrewGematria(tok_core::numbering::GematriaPunctuation::PlainLetters),
            n,
        )
    };
    match d.par_number_form.as_str() {
        "paren" => format!("({num})"),
        "plain" => num,
        _ => format!("{num}."),
    }
}

/// Numbers the paragraphs of the running text (the body and appendix
/// parts), counting again from one at every chapter, every heading or never,
/// as the design says, and at every part unless the count runs through the
/// book. A paragraph of plain text gets its number, and a space, before its
/// first word; headings, pictures, empty paragraphs and the text styles not
/// counted (`TextStyle::numbered`, off for the quote) are skipped.
fn number_paragraphs(doc: &mut DocumentRoot, meta: &UiMeta) {
    let d = &meta.design;
    if !numbers_paragraphs(d) {
        return;
    }
    // Only the paragraphs marked in the editor, when the design says so.
    let marked: Option<HashSet<&str>> = (d.par_number_scope == "marked").then(|| meta.par_numbered.iter().map(String::as_str).collect());
    let mut n = 0usize;
    for sec in doc.sections.iter_mut() {
        let kind = meta.parts.get(&sec.id.to_string()).map(|p| p.kind.clone()).unwrap_or_else(|| "body".into());
        if !matches!(kind.as_str(), "body" | "appendix") {
            continue;
        }
        if d.par_number_restart != "book" {
            n = 0;
        }
        let Some(flow) = sec.main_flow_mut() else { continue };
        for p in flow.paragraphs.iter_mut() {
            if heading_depth(&p.style_id).is_some() {
                if d.par_number_restart == "heading" || (d.par_number_restart == "chapter" && d.opens_chapter(&p.style_id)) {
                    n = 0;
                }
                continue;
            }
            let text = matches!(p.style_id.as_str(), "body" | "opening") || d.text_style(&p.style_id).is_some_and(|t| t.numbered);
            if !text || p.image.is_some() || p.ornament.is_some() || p.text.trim().is_empty() {
                continue;
            }
            if marked.as_ref().is_some_and(|m| !m.contains(p.id.to_string().as_str())) {
                // A paragraph left unmarked ends a run: the next marked one
                // starts a new count.
                n = 0;
                continue;
            }
            n += 1;
            let label = par_number_text(d, n);
            let k = label.chars().count();
            let len = k + 1 + p.text.chars().count();
            let mut spans: Vec<tok_core::spans::TextSpan> = std::mem::take(&mut p.spans)
                .into_iter()
                .map(|s| tok_core::spans::TextSpan::new(s.start + k + 1, s.end + k + 1, s.format))
                .collect();
            spans.push(tok_core::spans::TextSpan::new(
                0,
                k,
                tok_core::styles::CharacterFormat {
                    character_style_id: Some(PAR_NUM_STYLE.into()),
                    font_weight: d.par_number_bold.then_some(700),
                    ..Default::default()
                },
            ));
            p.text = format!("{label} {}", p.text);
            p.spans = tok_core::spans::normalize_spans(spans, len);
        }
    }
}

/// Shrinks pictures, keeping their proportions, to the width of their column
/// and a little under the height of the text block: the page size, the
/// margins or the columns may have changed since a picture was put in, and
/// one taller than the page would never be placed.
/// The most of the text block's height a footnote's picture takes.
const NOTE_PICTURE_MAX: f32 = 0.3;

fn fit_images(doc: &mut DocumentRoot, content_w: f32, content_h: f32) {
    for sec in doc.sections.iter_mut() {
        let cols = sec.column_count.unwrap_or(1).max(1) as f32;
        let gutter = sec.column_gutter_pt.unwrap_or(0.0);
        let col_w = ((content_w - gutter * (cols - 1.0)) / cols).max(10.0);
        for flow in sec.flows.iter_mut() {
            // A footnote's picture is as wide as the notes, the whole text
            // block, and takes no more than a part of the page.
            let note = flow.flow_type == FlowType::Footnote;
            let max_h = (content_h * if note { NOTE_PICTURE_MAX } else { 0.94 }).max(10.0);
            // A picture on a page of its own takes up the whole column, starts
            // a page, and the text after it starts the next one. Where it is
            // drawn is set after the layout (`place_page_images`).
            let mut break_next = false;
            for p in flow.paragraphs.iter_mut() {
                if std::mem::take(&mut break_next) {
                    force_break_before(p);
                }
                if p.image.as_ref().is_some_and(|i| !i.page_fill.is_none()) {
                    let img = p.image.as_mut().unwrap();
                    img.width_pt = col_w;
                    img.height_pt = max_h;
                    force_break_before(p);
                    break_next = true;
                    continue;
                }
                // A picture's width is a part of the width it sits in: its
                // column, or the whole text block when it spans the columns.
                let span = spans_columns(p);
                let Some(img) = p.image.as_mut() else { continue };
                let area = if span || note { content_w } else { col_w };
                let k = area / content_w.max(1.0);
                let (w, h) = (img.width_pt.max(1.0) * k, img.height_pt.max(1.0) * k);
                let s = (area / w).min(max_h / h).min(1.0);
                img.width_pt = w * s;
                img.height_pt = h * s;
            }
        }
    }
}

/// The paragraph is set across all the columns of its page (a picture the
/// user spread over them).
pub fn spans_columns(p: &ParagraphNode) -> bool {
    p.style_patches.iter().any(|s| s.column_span == Some(tok_core::styles::ColumnSpanMode::SpanAllColumns))
}

fn force_break_before(p: &mut ParagraphNode) {
    let o = p.overrides.get_or_insert_with(Default::default);
    o.force_page_break_before = true;
    o.page_break_mode = PageBreakMode::Page;
}

/// The paragraph style of a divider (חוצץ): the name of a section of the
/// book on a page of its own, between the sections of the running text.
pub const DIVIDER: &str = "divider";

/// The pages that hold a divider.
fn divider_pages(pages: &[PageLayoutBox], doc: &DocumentRoot) -> HashSet<usize> {
    let ids: HashSet<NodeId> = doc
        .sections
        .iter()
        .flat_map(|s| s.flows.iter())
        .flat_map(|f| f.paragraphs.iter())
        .filter(|p| p.style_id == DIVIDER && !p.text.trim().is_empty())
        .map(|p| p.id)
        .collect();
    if ids.is_empty() {
        return HashSet::new();
    }
    pages.iter().enumerate().filter(|(_, p)| page_pars(p).iter().any(|id| ids.contains(id))).map(|(i, _)| i).collect()
}

/// Bleed past the trim for a picture to the edges of the page: 3 mm, what
/// printers ask for.
const PAGE_IMAGE_BLEED: f32 = 8.5;

/// Moves each picture on a page of its own over the text block or the whole
/// page, stretched or kept in proportion and centred. Returns the pages
/// holding one, which get no running head or page number.
fn place_page_images(pages: &mut [PageLayoutBox], doc: &DocumentRoot, engine: &TypesettingEngine) -> HashSet<usize> {
    let mut fills: HashMap<NodeId, (tok_core::model::ImagePageFill, bool)> = HashMap::new();
    for p in doc.sections.iter().flat_map(|s| s.flows.iter()).flat_map(|f| f.paragraphs.iter()) {
        if let Some(img) = p.image.as_ref().filter(|i| !i.page_fill.is_none()) {
            fills.insert(p.id, (img.page_fill, img.stretch));
        }
    }
    let mut out = HashSet::new();
    if fills.is_empty() {
        return out;
    }
    for (i, page) in pages.iter_mut().enumerate() {
        let (pw, ph) = (page.dimensions.width, page.dimensions.height);
        let content = engine.content_rect_for_side(if i % 2 == 0 { SpreadSide::Recto } else { SpreadSide::Verso });
        for img in page.images.iter_mut() {
            let Some(&(fill, stretch)) = img.paragraph_id.as_ref().and_then(|id| fills.get(id)) else { continue };
            out.insert(i);
            let area = match fill {
                tok_core::model::ImagePageFill::Page => {
                    PhysicalRect::new(-PAGE_IMAGE_BLEED, -PAGE_IMAGE_BLEED, pw + 2.0 * PAGE_IMAGE_BLEED, ph + 2.0 * PAGE_IMAGE_BLEED)
                }
                _ => content,
            };
            let rect = if stretch || img.intrinsic_width_px == 0 || img.intrinsic_height_px == 0 {
                area
            } else {
                // In proportion: as large as fits the trimmed page (not the
                // bleed), centred.
                let fit = if fill == tok_core::model::ImagePageFill::Page { PhysicalRect::new(0.0, 0.0, pw, ph) } else { content };
                let ratio = img.intrinsic_height_px as f32 / img.intrinsic_width_px as f32;
                let w = fit.width.min(fit.height / ratio);
                let h = w * ratio;
                PhysicalRect::new(fit.x + (fit.width - w) / 2.0, fit.y + (fit.height - h) / 2.0, w, h)
            };
            img.rect = rect;
            img.effective_dpi_x = if rect.width > 0.0 { img.intrinsic_width_px as f32 * 72.0 / rect.width } else { 0.0 };
            img.effective_dpi_y = if rect.height > 0.0 { img.intrinsic_height_px as f32 * 72.0 / rect.height } else { 0.0 };
        }
    }
    out
}

fn prepare(doc: &mut DocumentRoot, meta: &UiMeta) {
    let d = &meta.design;
    doc.sections.retain(|s| {
        !meta.parts.get(&s.id.to_string()).is_some_and(|p| p.hidden)
    });
    keep_empty_pages(doc, meta);
    apply_openings(doc, meta);
    let base = d.body_size.max(1.0);
    let pairs: Vec<(char, char, f32)> = [('(', ')', d.paren_size), ('[', ']', d.bracket_size), ('{', '}', d.brace_size)]
        .into_iter()
        .filter(|p| p.2 > 0.5 && (p.2 - base).abs() > 0.01)
        .map(|(a, b, size)| (a, b, size / base))
        .collect();
    if !pairs.is_empty() {
        for sec in doc.sections.iter_mut() {
            for flow in sec.flows.iter_mut() {
                for p in flow.paragraphs.iter_mut() {
                    if heading_depth(&p.style_id).is_none() {
                        scale_brackets(p, &pairs);
                    }
                }
            }
        }
    }
    if !meta.par_tight.is_empty() {
        for sec in doc.sections.iter_mut() {
            for flow in sec.flows.iter_mut() {
                for p in flow.paragraphs.iter_mut() {
                    if let Some(&k) = meta.par_tight.get(&p.id.to_string()) {
                        if k != 0 {
                            p.style_patches.push(StylePatch { tracking_em: Some(f32::from(k) * TIGHT_STEP), ..Default::default() });
                        }
                    }
                }
            }
        }
    }
    if !meta.par_space.is_empty() {
        let styles = doc.paragraph_styles.clone();
        for sec in doc.sections.iter_mut() {
            for flow in sec.flows.iter_mut() {
                for p in flow.paragraphs.iter_mut() {
                    if let Some(&k) = meta.par_space.get(&p.id.to_string()) {
                        if k < 0 {
                            let st = p.effective_style(&styles);
                            let f = (1.0 + f32::from(k) * SPACE_STEP).max(0.0);
                            p.style_patches.push(StylePatch {
                                space_before_pt: Some(st.space_before_pt * f),
                                space_after_pt: Some(st.space_after_pt * f),
                                ..Default::default()
                            });
                        }
                    }
                }
            }
        }
    }
    number_paragraphs(doc, meta);
    lead_chapters(doc, d);
    for (i, sec) in doc.sections.iter_mut().enumerate() {
        let pm: PartMeta = meta.parts.get(&sec.id.to_string()).cloned().unwrap_or_default();
        sec.column_count = Some(usize::from(pm.columns_in(d.columns)));
        sec.column_gutter_pt = Some(mm_to_pt(d.gutter_mm));
        sec.draw_column_rule = d.column_rule;
        // A part that opens with a chapter opens on the side chosen for
        // chapters, over the part's own odd page.
        let chapter_side = d.chapter_new_page && !d.chapter_side.is_empty() && sec.main_flow().is_some_and(|f| starts_with_chapter(&f.paragraphs, d));
        sec.page_break_mode = if i == 0 {
            PageBreakMode::Auto
        } else if chapter_side {
            d.chapter_break()
        } else if pm.start_odd {
            PageBreakMode::OddPage
        } else {
            PageBreakMode::Page
        };
        sec.start_on_odd_page = pm.start_odd && i > 0 && !chapter_side;
        // The chapter's first heading style already asks for a new page; a
        // part opening with a heading must not add a second break.
        if let Some(flow) = sec.main_flow_mut() {
            if let Some(first) = flow.paragraphs.first_mut() {
                if meta.design.opens_chapter(&first.style_id) {
                    first.overrides = None;
                }
            }
        }
    }
}

/// Most headings a chapter heading takes with it to its new page.
const MAX_CHAPTER_LEAD: usize = 3;

/// The headings set right above a chapter heading, such as the author's name
/// over the title of a חבורה: other heading styles, with text, that do not
/// open a chapter themselves. Returns the index of the first of them (`i`
/// itself when there are none).
fn chapter_lead_start(pars: &[ParagraphNode], i: usize, d: &Design) -> usize {
    let mut j = i;
    while j > 0 && i - j < MAX_CHAPTER_LEAD {
        let p = &pars[j - 1];
        if heading_depth(&p.style_id).is_none() || d.opens_chapter(&p.style_id) || p.image.is_some() || p.text.trim().is_empty() {
            break;
        }
        j -= 1;
    }
    j
}

/// Whether a part's text opens with a chapter heading, or with the headings
/// set right above one.
fn starts_with_chapter(pars: &[ParagraphNode], d: &Design) -> bool {
    pars.iter().take(MAX_CHAPTER_LEAD + 1).position(|p| d.opens_chapter(&p.style_id)).is_some_and(|i| chapter_lead_start(pars, i, d) == 0)
}

/// A chapter that starts on a new page takes the headings right above its
/// heading along: the new page starts at the first of them, and the heading
/// itself no longer breaks the page, so the author's name is not left alone
/// at the foot of the page before.
fn lead_chapters(doc: &mut DocumentRoot, d: &Design) {
    if !d.chapter_new_page {
        return;
    }
    for sec in doc.sections.iter_mut() {
        let Some(flow) = sec.main_flow_mut() else { continue };
        let pars = &mut flow.paragraphs;
        for i in 1..pars.len() {
            if !d.opens_chapter(&pars[i].style_id) {
                continue;
            }
            let j = chapter_lead_start(pars, i, d);
            if j == i {
                continue;
            }
            pars[i].style_patches.push(StylePatch { break_before: Some(PageBreakMode::Auto), ..Default::default() });
            // The first paragraph of a part already starts a page.
            if j > 0 {
                match d.chapter_break() {
                    PageBreakMode::Page => force_break_before(&mut pars[j]),
                    side => pars[j].overrides.get_or_insert_with(Default::default).page_break_mode = side,
                }
            }
        }
    }
}

/// Lays `add` over `[start, end)`, keeping whatever other formatting the
/// text there already has (an underlined opening word stays underlined).
fn overlay_format(
    spans: &[tok_core::spans::TextSpan],
    len: usize,
    start: usize,
    end: usize,
    add: &tok_core::styles::CharacterFormat,
) -> Vec<tok_core::spans::TextSpan> {
    let (start, end) = (start.min(len), end.min(len));
    let mut out: Vec<tok_core::spans::TextSpan> = Vec::new();
    let mut covered = start;
    for s in tok_core::spans::normalize_spans(spans.to_vec(), len) {
        let (a, b) = (s.start.max(start), s.end.min(end));
        if a >= b {
            out.push(s);
            continue;
        }
        if covered < a {
            out.push(tok_core::spans::TextSpan::new(covered, a, add.clone()));
        }
        if s.start < a {
            out.push(tok_core::spans::TextSpan::new(s.start, a, s.format.clone()));
        }
        out.push(tok_core::spans::TextSpan::new(a, b, s.format.merged_with(add)));
        if s.end > b {
            out.push(tok_core::spans::TextSpan::new(b, s.end, s.format.clone()));
        }
        covered = b;
    }
    if covered < end {
        out.push(tok_core::spans::TextSpan::new(covered, end, add.clone()));
    }
    tok_core::spans::normalize_spans(out, len)
}

/// Scales the text of every matched bracket pair, brackets included, keeping
/// whatever other formatting it has. Inside nested pairs the innermost wins.
fn scale_brackets(p: &mut ParagraphNode, pairs: &[(char, char, f32)]) {
    let chars: Vec<char> = p.text.chars().collect();
    let n = chars.len();
    let mut ranges: Vec<(usize, usize, f32)> = Vec::new();
    for &(open, close, s) in pairs {
        let mut stack: Vec<usize> = Vec::new();
        for (i, &c) in chars.iter().enumerate() {
            if c == open {
                stack.push(i);
            } else if c == close {
                if let Some(a) = stack.pop() {
                    ranges.push((a, i, s));
                }
            }
        }
    }
    if ranges.is_empty() {
        return;
    }
    // Longest first, so shorter (inner) pairs paint over them.
    ranges.sort_by_key(|r| std::cmp::Reverse(r.1 - r.0));
    let mut scale = vec![1.0f32; n];
    for (a, b, s) in ranges {
        for v in &mut scale[a..=b] {
            *v = s;
        }
    }
    let mut fmt: Vec<Option<tok_core::styles::CharacterFormat>> = vec![None; n];
    for s in tok_core::spans::normalize_spans(p.spans.clone(), n) {
        for f in &mut fmt[s.start..s.end] {
            *f = Some(s.format.clone());
        }
    }
    for i in 0..n {
        if (scale[i] - 1.0).abs() < 0.001 {
            continue;
        }
        let mut f = fmt[i].clone().unwrap_or_default();
        // A footnote reference keeps its own size.
        if f.character_style_id.as_deref().is_some_and(|c| c.starts_with("fn:")) {
            continue;
        }
        f.font_scale = Some(f.font_scale.unwrap_or(1.0) * scale[i]);
        fmt[i] = Some(f);
    }
    let mut spans: Vec<tok_core::spans::TextSpan> = Vec::new();
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && fmt[j] == fmt[i] {
            j += 1;
        }
        if let Some(f) = &fmt[i] {
            spans.push(tok_core::spans::TextSpan::new(i, j, f.clone()));
        }
        i = j;
    }
    p.spans = tok_core::spans::normalize_spans(spans, n);
}

/// Lays the book out. When footnote numbers restart on every page, the
/// numbers depend on the pages and the pages on the numbers (their width), so
/// the layout is repeated until the numbering stops changing.
pub fn compute_layout(root: &DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine, gen: u64) -> Layout {
    let t0 = std::time::Instant::now();
    // A table's header is set again over the rows that start a page or a
    // column; which rows those are shows only in the layout, and moves with
    // the room the headers take, so the layout is repeated until it stays.
    let mut heads = HashSet::new();
    let mut lay = layout_notes(root, meta, engine, gen, &heads);
    for _ in 0..3 {
        if lay.table_heads_found == heads {
            break;
        }
        heads = lay.table_heads_found.clone();
        lay = layout_notes(root, meta, engine, gen, &heads);
    }
    lay.total_ms = t0.elapsed().as_millis();
    lay
}

/// `layout_once`, repeated while the footnote numbers that restart on every
/// page keep changing.
fn layout_notes(root: &DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine, gen: u64, heads: &HashSet<tok_core::id::NodeId>) -> Layout {
    let mut lay = layout_once(root, meta, engine, gen, None, None, heads);
    if notes_restart_by_page(&meta.design) && !lay.fn_numbers.is_empty() {
        for _ in 0..3 {
            let pages_of_notes = note_pages_of(&lay);
            let next = layout_once(root, meta, engine, gen, Some(&pages_of_notes), None, heads);
            let same = next.fn_numbers == lay.fn_numbers;
            lay = next;
            if same {
                break;
            }
        }
    }
    lay
}

/// The footnote paragraphs with a number, by the page each one starts on.
fn note_pages_of(lay: &Layout) -> HashMap<String, usize> {
    let firsts = first_page_by_par(&lay.pages);
    lay.fn_numbers.keys().filter_map(|id| firsts.get(id).map(|p| (id.clone(), *p))).collect()
}

/// Lays the book out to try a small change (a paragraph tightened, the space
/// around a heading cut) against the layout `base` it was made on. The text
/// is the same, so what only the text and the page numbers before decide is
/// taken from `base` and not worked out again: the page numbers in the table
/// of contents, the footnote numbers when they restart on every page, and the
/// characters missing from the fonts. A change that moves a heading to
/// another page leaves its number in the table of contents a page off here;
/// the real layout after the change is applied puts it right.
pub fn trial_layout(root: &DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine, base: &Layout) -> Layout {
    let t0 = std::time::Instant::now();
    let notes = (notes_restart_by_page(&meta.design) && !base.fn_numbers.is_empty()).then(|| note_pages_of(base));
    let mut lay = layout_once(root, meta, engine, 0, notes.as_ref(), Some(base), &base.table_heads);
    lay.total_ms = t0.elapsed().as_millis();
    lay
}

fn layout_once(
    root: &DocumentRoot,
    meta: &UiMeta,
    engine: &TypesettingEngine,
    gen: u64,
    note_pages: Option<&HashMap<String, usize>>,
    base: Option<&Layout>,
    table_heads: &HashSet<tok_core::id::NodeId>,
) -> Layout {
    let t0 = std::time::Instant::now();
    let mut doc = root.clone();
    prepare(&mut doc, meta);
    crate::pagetpl::fill(&mut doc, meta, engine);
    let content = engine.content_rect_for_side(SpreadSide::Recto);
    let divider_names = crate::divider::set_dividers(&mut doc, meta, &content);
    crate::pagetpl::chapter_ornaments(&mut doc, meta, content.width);
    crate::pagetpl::chapter_end_ornaments(&mut doc, meta, content.width);
    fit_images(&mut doc, content.width, content.height);
    let fn_numbers = prepare_footnotes(&mut doc, meta, note_pages);
    // After the footnotes: a cell shows its notes' numbers, and the row keeps
    // the references.
    let mut tables = crate::table::prepare(&mut doc, meta, engine, content.width, table_heads);
    let note_boxes = crate::notebox::prepare(&mut doc, meta, engine, content.width, &mut tables);
    let has_toc = doc
        .sections
        .iter()
        .any(|s| meta.parts.get(&s.id.to_string()).is_some_and(|p| p.kind == "toc"));
    // The lists printed by the automatic index parts (subjects, sources).
    let index_lists: HashSet<String> = doc
        .sections
        .iter()
        .filter_map(|s| meta.parts.get(&s.id.to_string()).filter(|p| is_auto_index(p)).map(|p| p.index_list.clone()))
        .collect();
    let has_index = !index_lists.is_empty();
    let all_lines = |found: &HashMap<String, Vec<usize>>, labels: &[String]| -> HashMap<String, Vec<(&'static str, String)>> {
        index_lists.iter().map(|l| (l.clone(), crate::bookindex::lines(&meta.index, l, found, labels))).collect()
    };
    let skip_parts = generated_parts(&doc, meta);

    let mut headings = collect_headings(&doc, meta);
    // A trial starts from the page numbers of the layout it is tried on.
    let mut labels_by_par: HashMap<String, String> = match base {
        Some(b) => b
            .headings
            .iter()
            .map(|h| (h.id.clone(), b.labels.get(h.page).cloned().unwrap_or_default()))
            .collect(),
        None => HashMap::new(),
    };
    // The index the same: a trial keeps the pages it started from.
    let (mut index_pages, mut index_lost) = match base {
        Some(b) => (b.index_pages.clone(), b.index_lost),
        None => (HashMap::new(), 0),
    };
    let mut index_lines = match base {
        Some(b) => all_lines(&index_pages, &b.labels),
        None => all_lines(&HashMap::new(), &[]),
    };
    fill_generated(&mut doc, meta, &headings, &labels_by_par, &index_lines, engine, content.width);
    crate::pagetpl::frame_cover(&mut doc, meta, engine);

    let mut pages = engine.typeset_document(&doc);
    let mut stable = true;
    let mut part_of_par = par_to_section(&doc);
    let (mut page_part, mut labels) = assign_parts(&pages, &doc, meta, &part_of_par);

    // The table of contents changes the page count before it, so iterate
    // until its text stops changing (spec 5.12). A trial keeps the numbers
    // it started from.
    if let Some(b) = base {
        stable = b.stable;
    } else if has_toc || has_index {
        stable = false;
        for _ in 0..5 {
            let firsts = first_page_by_par(&pages);
            let mut changed = false;
            if has_index {
                (index_pages, index_lost) = crate::bookindex::find_pages(&meta.index, &pages, &page_part, &skip_parts);
                let next = all_lines(&index_pages, &labels);
                if next != index_lines {
                    index_lines = next;
                    changed = true;
                }
            }
            for h in headings.iter_mut() {
                let page = firsts.get(&h.id).copied().unwrap_or(0);
                h.page = page;
                let label = labels.get(page).cloned().unwrap_or_default();
                if labels_by_par.insert(h.id.clone(), label.clone()) != Some(label) {
                    changed = true;
                }
            }
            if !changed {
                stable = true;
                break;
            }
            fill_generated(&mut doc, meta, &headings, &labels_by_par, &index_lines, engine, content.width);
            crate::pagetpl::frame_cover(&mut doc, meta, engine);
            pages = engine.typeset_document(&doc);
            part_of_par = par_to_section(&doc);
            let r = assign_parts(&pages, &doc, meta, &part_of_par);
            page_part = r.0;
            labels = r.1;
        }
    }
    let firsts = first_page_by_par(&pages);
    for h in headings.iter_mut() {
        h.page = firsts.get(&h.id).copied().unwrap_or(0);
    }

    align_toc_lines(&mut pages, &doc, meta, &page_part);
    align_window_lines(&mut pages, &doc);
    add_note_rules(&mut pages, &doc, meta, engine);
    settle_drop_caps(&mut pages, usize::from(meta.design.dropcap_lines.clamp(2, 5)));
    let raw_gap: Vec<f32> = pages.iter().map(column_gap).collect();
    let heads = heading_pars(&doc);
    balance_columns(&mut pages, &meta.page_fill, &heads);
    fill_to_notes(&mut pages, crate::book::engine_config_for(&meta.design).footnote_gap_pt, &heads);
    crate::notebox::place(&mut pages, &note_boxes);
    let table_heads_found = crate::table::draw(&mut pages, &tables);
    crate::pagetpl::add_frames(&mut pages, &page_part, meta, engine);

    let page_first_par: Vec<Option<String>> = pages
        .iter()
        .map(|p| page_pars(p).first().map(|i| i.to_string()))
        .collect();

    let mut picture_pages = place_page_images(&mut pages, &doc, engine);
    // A divider page, like a picture page, has no running head or folio.
    let div_pages = divider_pages(&pages, &doc);
    crate::divider::place_art(&mut pages, &div_pages, &divider_names, meta, engine);
    picture_pages.extend(div_pages);
    add_headers(&mut pages, &doc, meta, engine, &page_part, &labels, &headings, &picture_pages);
    let mut diags = diagnose(&pages, &doc, meta, engine, &page_part, &part_of_par, base.map(|b| b.diags.as_slice()));
    if !stable {
        diags.push(DiagItem {
            id: "LAYOUT_NOT_STABLE".into(),
            code: "LAYOUT_NOT_STABLE".into(),
            severity: "error".into(),
            page: 0,
            title: "מספרי העמודים לא התייצבו".into(),
            message: "מספרי העמודים בתוכן העניינים או במפתח משתנים בכל חישוב, כי הם עצמם משנים את מספר העמודים.".into(),
            suggestion: "קבע ידנית את מספר העמודים של תוכן העניינים, או קצר אותו.".into(),
            anchor: None,
            anchor_hash: None,
            part_id: None,
            part_name: String::new(),
            status: "open".into(),
            waiver_reason: None,
            waiver_scope: None,
            mark: None,
            size: None,
            head: None,
            fix: "none".into(),
        });
    }
    apply_waivers(&mut diags, meta, &doc);

    Layout {
        gen,
        pages,
        page_part,
        labels,
        headings,
        diags,
        stable,
        total_ms: t0.elapsed().as_millis(),
        page_first_par,
        raw_gap,
        fn_numbers,
        table_heads: table_heads.clone(),
        table_heads_found,
        index_pages,
        index_lost,
    }
}


/// The engine places the large opening word on the baseline of the first
/// line, so it rises above the paragraph. In a printed window the word sits on
/// the baseline of the last line it spans: move it down to there.
/// The lines under a window are indented by the first word and one plain
/// space, but the first line is justified, so its first space stretches and
/// its second word lands further in than the lines below it. Gives that space
/// back its plain width and spreads the difference over the line's other
/// spaces, so the second word lines up with the text under the window.
fn align_window_lines(pages: &mut [PageLayoutBox], doc: &DocumentRoot) {
    // Each window paragraph: the length of its text, and whether its last
    // line is centered (then that line does not start under the window).
    let windows: HashMap<NodeId, (usize, bool)> = doc
        .sections
        .iter()
        .filter_map(|s| s.main_flow())
        .flat_map(|f| f.paragraphs.iter())
        .filter(|p| p.style_id == "opening")
        .map(|p| {
            let st = p.effective_style(&doc.paragraph_styles);
            let centered = st.center_last_line || st.alignment == TextAlignment::Center;
            (p.id, (p.text.len(), centered))
        })
        .collect();
    if windows.is_empty() {
        return;
    }
    let is_space = |g: &GlyphBox| g.character.is_some_and(|c| c == ' ' || c == '\u{00A0}');
    for p in pages.iter_mut() {
        for f in p.frames.iter_mut() {
            for i in 0..f.lines.len().saturating_sub(1) {
                let Some(pid) = f.lines[i].paragraph_id else { continue };
                let Some(&(text_len, centered_last)) = windows.get(&pid) else { continue };
                if f.lines[i + 1].paragraph_id != Some(pid) {
                    continue;
                }
                // Only the paragraph's own first line.
                if f.lines[i].glyphs.iter().map(|g| g.cluster).min() != Some(0) {
                    continue;
                }
                // A centered last line (a short paragraph of two lines) sits in
                // the middle of the measure, not under the window: lining the
                // second word up with it pulled that word far in and squeezed
                // the first line's other spaces to nothing.
                let is_last = |l: &tok_typeset::geometry::LineBox| {
                    l.glyphs.iter().map(|g| g.cluster as usize + g.character.map_or(1, char::len_utf8)).max().is_some_and(|end| end >= text_len)
                };
                if centered_last && is_last(&f.lines[i + 1]) {
                    continue;
                }
                // Start of the text under the window (right edge, RTL).
                let Some(target) = f.lines[i + 1]
                    .glyphs
                    .iter()
                    .filter(|g| !is_space(g))
                    .map(|g| g.x + g.width)
                    .reduce(f32::max)
                else {
                    continue;
                };
                let line = &mut f.lines[i];
                // Visual order: the first word is at the end of the vector.
                let Some(gap) = line.glyphs.iter().rposition(is_space) else { continue };
                let first_word_starts = line.glyphs[gap + 1..].iter().any(|g| !is_space(g));
                let Some(second_right) = line.glyphs[..gap]
                    .iter()
                    .filter(|g| !is_space(g))
                    .map(|g| g.x + g.width)
                    .reduce(f32::max)
                else {
                    continue;
                };
                // How far the second word moves toward the start (rightwards).
                let mut m = target - second_right;
                if !first_word_starts || m.abs() < 0.2 || m.abs() > 40.0 {
                    continue;
                }
                let others: Vec<usize> = (0..gap).filter(|&k| is_space(&line.glyphs[k])).collect();
                let k_n = others.len() as f32;
                // The other spaces give up at most half their width, so words
                // never run together.
                if m < 0.0 {
                    let narrowest = others.iter().map(|&o| line.glyphs[o].width).fold(f32::INFINITY, f32::min);
                    let most = if k_n == 0.0 { 0.0 } else { narrowest * 0.5 * k_n };
                    m = m.max(-most);
                    if m.abs() < 0.2 {
                        continue;
                    }
                }
                for idx in 0..gap {
                    // Spaces between this glyph and the first gap.
                    let s = others.iter().filter(|&&o| o > idx).count() as f32;
                    let shift = if k_n == 0.0 { m } else { m * (1.0 - s / k_n) };
                    line.glyphs[idx].x += shift;
                }
                for &o in &others {
                    line.glyphs[o].width += m / k_n;
                }
                line.glyphs[gap].x += m;
                line.glyphs[gap].width -= m;
            }
        }
    }
}

fn settle_drop_caps(pages: &mut [PageLayoutBox], window_lines: usize) {
    for p in pages.iter_mut() {
        for f in p.frames.iter_mut() {
            for i in 0..f.lines.len() {
                if !f.lines[i].is_drop_cap {
                    continue;
                }
                let pid = f.lines[i].paragraph_id;
                let following: Vec<usize> = (i + 1..f.lines.len().min(i + window_lines))
                    .take_while(|&j| f.lines[j].paragraph_id == pid && !f.lines[j].is_drop_cap)
                    .collect();
                let Some(&first) = following.first() else { continue };
                let pitch = f.lines[first].baseline_y - f.lines[i].baseline_y;
                f.lines[i].baseline_y += pitch * following.len() as f32;
            }
        }
    }
}

/// A footnote reference in the text is one private-use character carrying a
/// span with the character style `fn:<footnote id>`.
pub const FN_MARK: char = '\u{E000}';

/// A paragraph's text on one line: a line break inside it (Shift+Enter) read
/// as a space, for a TOC entry, a running head or a heading in a list.
pub fn one_line(text: &str) -> String {
    let text: String = text.chars().filter(|c| *c != FN_MARK).collect();
    text.trim().split(tok_typeset::engine::LINE_BREAK).map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A heading's text for the table of contents and the running heads: on one
/// line, without its footnote references. After `prepare_footnotes` a
/// reference is its printed number, under a span styled `fn:<id>`.
fn heading_text(p: &ParagraphNode) -> String {
    let is_mark = |i: usize| {
        p.spans
            .iter()
            .any(|s| s.start <= i && i < s.end && s.format.character_style_id.as_deref().is_some_and(|c| c.starts_with("fn:")))
    };
    let text: String = p.text.chars().enumerate().filter(|(i, _)| !is_mark(*i)).map(|(_, c)| c).collect();
    one_line(&text)
}

/// The printed number `n` of a footnote of the first stream, or of the
/// second (`stream2`, sources).
pub fn fn_marker_label(design: &Design, stream2: bool, n: usize) -> String {
    marker_text(if stream2 { &design.note2.marker } else { &design.note_marker }, n)
}

/// Ids of the footnotes of the second stream (sources) in `doc`.
pub fn stream2_notes(doc: &DocumentRoot) -> HashSet<String> {
    doc.sections
        .iter()
        .flat_map(|s| s.flows.iter())
        .filter(|f| f.flow_type == FlowType::Footnote)
        .flat_map(|f| f.paragraphs.iter())
        .filter(|p| p.style_id == crate::design::NOTE2)
        .map(|p| p.id.to_string())
        .collect()
}

/// Whether the numbers of some footnotes start again on every page.
pub fn notes_restart_by_page(design: &Design) -> bool {
    design.note_restart == "page" || design.note2.restart == "page"
}

fn marker_text(marker: &str, n: usize) -> String {
    if marker == "hebrew" {
        tok_core::numbering::NumberingFormatter::format(
            &tok_core::numbering::NumberingScheme::HebrewGematria(
                tok_core::numbering::GematriaPunctuation::PlainLetters,
            ),
            n,
        )
    } else {
        n.to_string()
    }
}

fn marker_format(id: Option<&str>, size: f32) -> tok_core::styles::CharacterFormat {
    tok_core::styles::CharacterFormat {
        character_style_id: id.map(|i| format!("fn:{i}")),
        font_scale: Some(0.62),
        baseline_shift_pt: Some(size * 0.36),
        ..Default::default()
    }
}

/// The flows (and frames) of the two streams of footnotes, as laid out.
pub const NOTE_FLOWS: [&str; 2] = ["notes", "notes2"];

/// Whether a frame holds footnotes (of either stream).
pub fn is_note_frame(f: &TextFrameBox) -> bool {
    NOTE_FLOWS.contains(&f.flow_id.as_str())
}

/// Numbers the footnotes and writes the numbers into the text that is
/// typeset: references become small raised numbers, and each footnote
/// paragraph starts with its number. Returns the number of every footnote.
fn prepare_footnotes(
    doc: &mut DocumentRoot,
    meta: &UiMeta,
    note_pages: Option<&HashMap<String, usize>>,
) -> HashMap<String, usize> {
    use tok_core::model::{Flow, FlowId};
    let d = &meta.design;
    let mut numbers: HashMap<String, usize> = HashMap::new();
    // Each stream has its own count: [0] the footnotes, [1] the sources.
    let mut counter = [0usize; 2];
    let mut last_page: [Option<usize>; 2] = [None, None];
    let restart = [d.note_restart.as_str(), d.note2.restart.as_str()];
    let markers = [d.note_marker.as_str(), d.note2.marker.as_str()];
    let inline = [d.note_marker_inline, d.note2.marker_inline];
    let sizes = [d.note_size, d.note2.size];
    let stream2 = stream2_notes(doc);
    let stream_of = |id: &str| usize::from(stream2.contains(id));
    let body_size = d.body_size;
    let styles = doc.paragraph_styles.clone();
    for sec in doc.sections.iter_mut() {
        let note_ids: HashSet<String> = sec
            .flows
            .iter()
            .filter(|f| f.flow_type == FlowType::Footnote)
            .flat_map(|f| f.paragraphs.iter().map(|p| p.id.to_string()))
            .collect();
        if note_ids.is_empty() {
            continue;
        }
        let mut order: Vec<String> = Vec::new();
        if let Some(main) = sec.main_flow_mut() {
            for p in main.paragraphs.iter_mut() {
                if d.opens_chapter(&p.style_id) {
                    for k in 0..2 {
                        if restart[k] == "chapter" {
                            counter[k] = 0;
                        }
                    }
                }
                let chars: Vec<char> = p.text.chars().collect();
                if !chars.contains(&FN_MARK) {
                    continue;
                }
                let size = styles.iter().find(|s| s.id == p.style_id).map_or(body_size, |s| s.font_size_pt);
                let mut new_text = String::new();
                let mut map: Vec<usize> = Vec::with_capacity(chars.len() + 1);
                let mut new_len = 0usize;
                let mut marks: Vec<(usize, usize, String)> = Vec::new();
                for (i, c) in chars.iter().enumerate() {
                    map.push(new_len);
                    if *c == FN_MARK {
                        let id = p
                            .spans
                            .iter()
                            .find(|s| s.start <= i && i < s.end)
                            .and_then(|s| s.format.character_style_id.as_deref())
                            .and_then(|c| c.strip_prefix("fn:"))
                            .map(str::to_string);
                        match id {
                            Some(id) if note_ids.contains(&id) => {
                                let k = stream_of(&id);
                                if restart[k] == "page" {
                                    let pg = note_pages.and_then(|m| m.get(&id)).copied();
                                    if pg != last_page[k] {
                                        counter[k] = 0;
                                        last_page[k] = pg;
                                    }
                                }
                                counter[k] += 1;
                                numbers.insert(id.clone(), counter[k]);
                                order.push(id.clone());
                                let m = marker_text(markers[k], counter[k]);
                                let l = m.chars().count();
                                marks.push((new_len, new_len + l, id));
                                new_text.push_str(&m);
                                new_len += l;
                            }
                            _ => {} // a reference to a footnote that no longer exists
                        }
                    } else {
                        new_text.push(*c);
                        new_len += 1;
                    }
                }
                map.push(new_len);
                let mut spans: Vec<tok_core::spans::TextSpan> = p
                    .spans
                    .iter()
                    .filter(|s| !s.format.character_style_id.as_deref().is_some_and(|c| c.starts_with("fn:")))
                    .map(|s| {
                        tok_core::spans::TextSpan::new(
                            map[s.start.min(chars.len())],
                            map[s.end.min(chars.len())],
                            s.format.clone(),
                        )
                    })
                    .collect();
                for (a, b, id) in marks {
                    spans.push(tok_core::spans::TextSpan::new(a, b, marker_format(Some(&id), size)));
                }
                p.text = new_text;
                p.spans = tok_core::spans::normalize_spans(spans, new_len);
            }
        }
        // The footnote paragraphs of each stream, in the order of their
        // references.
        let mut ordered: [Vec<tok_core::model::ParagraphNode>; 2] = [Vec::new(), Vec::new()];
        {
            let by_id: HashMap<String, &tok_core::model::ParagraphNode> = sec
                .flows
                .iter()
                .filter(|f| f.flow_type == FlowType::Footnote)
                .flat_map(|f| f.paragraphs.iter())
                .map(|p| (p.id.to_string(), p))
                .collect();
            for id in &order {
                if let Some(&p) = by_id.get(id) {
                    let k = stream_of(id);
                    let mut p = p.clone();
                    let mut m = marker_text(markers[k], numbers[id]);
                    let size = styles.iter().find(|s| s.id == p.style_id).map_or(sizes[k], |s| s.font_size_pt);
                    // Characters dropped from the start of the note text.
                    let mut cut = 0usize;
                    if inline[k] {
                        // "א. text": the dot typed after the reference in the
                        // note joins the number instead of standing apart.
                        let chars: Vec<char> = p.text.chars().collect();
                        let mut k = chars.iter().take_while(|c| c.is_whitespace()).count();
                        if chars.get(k) == Some(&'.') {
                            k += 1;
                            k += chars[k..].iter().take_while(|c| c.is_whitespace()).count();
                            cut = k;
                        }
                        m.push('.');
                        p.text = chars[cut..].iter().collect();
                    }
                    let l = m.chars().count();
                    p.text = format!("{m} {}", p.text);
                    let mut spans: Vec<tok_core::spans::TextSpan> = p
                        .spans
                        .iter()
                        .filter(|s| s.end > cut)
                        .map(|s| tok_core::spans::TextSpan::new(s.start.saturating_sub(cut) + l + 1, s.end - cut + l + 1, s.format.clone()))
                        .collect();
                    let fmt = if inline[k] {
                        tok_core::styles::CharacterFormat {
                            font_weight: Some(tok_core::styles::FONT_WEIGHT_BOLD),
                            ..Default::default()
                        }
                    } else {
                        marker_format(None, size)
                    };
                    spans.push(tok_core::spans::TextSpan::new(0, l, fmt));
                    let n = p.text.chars().count();
                    p.spans = tok_core::spans::normalize_spans(spans, n);
                    ordered[k].push(p);
                }
            }
        }
        sec.flows.retain(|f| f.flow_type != FlowType::Footnote);
        // The first stream's band above the second's.
        for (k, paras) in ordered.into_iter().enumerate() {
            if !paras.is_empty() {
                let mut flow = Flow::new(FlowId::new(NOTE_FLOWS[k]), FlowType::Footnote);
                flow.paragraphs = paras;
                sec.flows.push(flow);
            }
        }
    }
    numbers
}

/// The separator above each page's footnotes: by default a short rule on
/// the right; or any line (double, thick and thin, dotted, none) at the
/// right, in the middle or on the left, with a shape, words or an ornament
/// in its middle and shapes or ornaments at its ends.
fn add_note_rules(pages: &mut [PageLayoutBox], doc: &DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine) {
    let d = &meta.design;
    add_note_sep(pages, doc, engine, NOTE_FLOWS[0], "note", d.note_size, &d.note_sep(), meta.note_sep_orn.as_ref(), meta.note_sep_side_orn.as_ref());
    add_note_sep(pages, doc, engine, NOTE_FLOWS[1], crate::design::NOTE2, d.note2.size, &d.note2.sep, meta.note2_sep_orn.as_ref(), meta.note2_sep_side_orn.as_ref());
}

/// The separator `sep` above the band of footnotes `flow` on every page
/// that has one; `style`, `size`: the notes' style and size, for words in
/// its middle; `mid`, `side`: the library's ornaments it may use.
#[allow(clippy::too_many_arguments)]
fn add_note_sep(
    pages: &mut [PageLayoutBox],
    doc: &DocumentRoot,
    engine: &TypesettingEngine,
    flow: &str,
    style: &str,
    size: f32,
    sep: &crate::design::NoteSep,
    mid: Option<&crate::library::LibImg>,
    side: Option<&crate::library::LibImg>,
) {
    let ratio = sep.ratio.clamp(0.05, 1.0);
    let wt = sep.weight.clamp(0.1, 4.0);
    let band = sep.band(size);
    let plain = sep.plain();
    let orn_h = sep.orn_size.clamp(3.0, 60.0);
    let pad = 2.5;
    // A library picture `h` points high: its width, by its shape.
    let orn_w = |i: &crate::library::LibImg| {
        let (w, h) = (i.w_px as f32, i.h_px as f32);
        if w > 0.0 && h > 0.0 { orn_h * w / h } else { orn_h }
    };
    let mid_orn = mid.filter(|_| sep.mid == "orn");
    // "orn1": one ornament only, at the line's free end (a half ornament that
    // grows out of the line): the left end of a line set from the right.
    let one = sep.ends == "orn1";
    let side_orn = side.filter(|_| sep.ends == "orn" || one);
    // The words in the middle, set once on one line.
    let words = if sep.mid == "text" { sep.text.trim() } else { "" };
    let text = (!words.is_empty())
        .then(|| doc.paragraph_styles.iter().find(|s| s.id == style).cloned())
        .flatten()
        .and_then(|st| {
            let f = small_frame(engine, &st, words, PhysicalRect::new(0.0, 0.0, 2000.0, st.line_height_pt + 2.0), TextAlignment::Left, "notesep")?;
            let l = f.lines.first()?;
            let (a, z) = l.horizontal_extent();
            Some((f.clone(), a, z - a, l.baseline_y, st.font_size_pt))
        });
    let gap_mid = match sep.mid.as_str() {
        "text" => text.as_ref().map_or(0.0, |t| t.2 + 2.0 * pad + 2.0),
        "orn" => mid_orn.map_or(0.0, |i| orn_w(i) + 2.0 * pad),
        m => {
            let s = crate::pagetpl::note_sep_shape_width(m, wt);
            if s > 0.0 { s + 2.0 * pad } else { 0.0 }
        }
    };
    let end_w = match sep.ends.as_str() {
        "orn" | "orn1" => side_orn.map_or(0.0, |i| orn_w(i)),
        e => crate::pagetpl::note_sep_shape_width(e, wt) * 0.8,
    };
    let gap_end = if end_w > 0.0 && !one { end_w + pad } else { 0.0 };
    // With one ornament, the line stops where the ornament starts.
    let ends = if one { "none" } else { sep.ends.as_str() };
    let one_w = if one { end_w } else { 0.0 };
    for p in pages.iter_mut() {
        let Some(f) = p.frames.iter().find(|f| f.flow_id == flow) else { continue };
        let side = if p.page_index % 2 == 0 { SpreadSide::Recto } else { SpreadSide::Verso };
        let c = engine.content_rect_for_side(side);
        let w = (c.width * ratio).max(gap_mid + 2.0 * gap_end + one_w + 6.0).min(c.width);
        let x1 = match sep.pos.as_str() {
            "center" => c.x + (c.width - w) / 2.0,
            "left" => c.x,
            _ => c.x + c.width - w,
        };
        if plain {
            let y = f.rect.y - 3.0;
            p.column_rules.push((x1, y, x1 + w, y));
            continue;
        }
        let h = band.max(1.0);
        let cy = f.rect.y - 3.0 - band / 2.0;
        let ink = tok_core::styles::Color::Rgb { r: 0.0, g: 0.0, b: 0.0 };
        // A line set from the left ends on the right; any other on the left.
        let one_right = sep.pos == "left";
        let (lx, lw) = match (one, one_right) {
            (false, _) => (x1, w),
            (true, false) => (x1 + one_w - 0.3, w - one_w + 0.3),
            (true, true) => (x1, w - one_w + 0.3),
        };
        p.ornaments.push(PlacedOrnamentBox {
            ornament_id: "notesep".into(),
            asset_path: Some(crate::pagetpl::note_sep_path(&sep.line, &sep.mid, ends, wt, gap_mid, gap_end, lw, h)),
            rect: PhysicalRect::new(lx, cy - h / 2.0, lw, h),
            color: ink.clone(),
        });
        let put = |i: &crate::library::LibImg, x: f32, flip: bool, p: &mut PageLayoutBox| {
            let ow = orn_w(i);
            let r = PhysicalRect::new(x, cy - orn_h / 2.0, ow, orn_h);
            if crate::libpack::is_vector(&i.asset) {
                let pre = if flip { crate::pagetpl::LIBFLIP } else { crate::pagetpl::LIB_PREFIX };
                p.ornaments.push(PlacedOrnamentBox { ornament_id: "notesep-orn".into(), asset_path: Some(format!("{pre}{}", i.asset)), rect: r, color: ink.clone() });
            } else {
                p.images.push(crate::pagetpl::picture(i.asset.clone(), r, (i.w_px, i.h_px)));
            }
        };
        if let Some(i) = mid_orn {
            put(i, lx + (lw - orn_w(i)) / 2.0, false, p);
        }
        if let (true, Some(i)) = (one, side_orn) {
            // A half ornament is drawn growing out of a line on its left:
            // as it is at the right end, mirrored at the left one.
            if one_right {
                put(i, x1 + w - orn_w(i), false, p);
            } else {
                put(i, x1, true, p);
            }
        } else if let Some(i) = side_orn {
            // The right end as it is drawn, the left one mirrored.
            put(i, x1 + w - orn_w(i), false, p);
            put(i, x1, true, p);
        }
        if let Some((mut tf, a, tw, base, size)) = text.clone() {
            // Centered on the line, the letters' middle on it.
            tf.rect.x = x1 + w / 2.0 - tw / 2.0 - a;
            tf.rect.width = tw + a + 2.0;
            tf.rect.y = cy + size * 0.3 - base;
            p.frames.push(tf);
        }
    }
}

/// Evens out column bottoms on pages where the engine's own balancer left a
/// gap (spec 6.1, "BalanceUnsatisfiable"). The shorter columns get the missing
/// height as a little extra space between paragraphs, then between lines, and
/// every change is capped so the page does not look stretched. What cannot be
/// absorbed stays reported as a warning.
/// Largest gap between column bottoms (last baselines) left on a page, in
/// points, that is still reported. Columns are meant to end on one line.
pub const GAP_TOLERANCE: f32 = 0.5;
/// A gap up to this size is closed on any page, flagged by the engine or not.
const SMALL_GAP_MAX: f32 = 24.0;
/// Most a space between paragraphs may open, in the columns where the text
/// ends, to bring them to the same height.
const CLOSING_GAP_MAX: f32 = 16.0;
/// ...and the space between its lines, per line.
const CLOSING_LINE_MAX: f32 = 3.0;

/// Bands of columns where the text ends with one line more in the earlier
/// columns (an odd number of lines): never spread to close the gap (unless
/// the user asked to fill the page), since lines out of step across the
/// columns look worse; still reported as uneven, for a paragraph to be made
/// a line shorter or longer. By the frame id prefix (`frame_{page}_b{band}`).
fn odd_bands(p: &PageLayoutBox) -> HashSet<&str> {
    p.diagnostics.iter().filter(|d| d.code == tok_typeset::column_flow::COLUMN_CLOSING_ODD).map(|d| d.message.as_str()).collect()
}

/// Largest difference between the last baselines of columns set side by side.
fn column_gap(p: &PageLayoutBox) -> f32 {
    use std::collections::BTreeMap;
    let mut groups: BTreeMap<&str, Vec<f32>> = BTreeMap::new();
    for f in &p.frames {
        if let (Some(pos), Some(l)) = (f.frame_id.find("_col_"), f.lines.last()) {
            groups.entry(&f.frame_id[..pos]).or_default().push(f.rect.y + l.baseline_y);
        }
    }
    groups
        .values()
        .filter(|v| v.len() > 1)
        .map(|v| v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min))
        .fold(0.0, f32::max)
}

/// The paragraphs set as headings: the space around them is what the user
/// set, and spreading a page never opens it.
fn heading_pars(doc: &DocumentRoot) -> HashSet<NodeId> {
    doc.sections
        .iter()
        .flat_map(|s| s.flows.iter())
        .flat_map(|f| f.paragraphs.iter())
        .filter(|p| crate::book::heading_depth(&p.style_id).is_some())
        .map(|p| p.id)
        .collect()
}

/// Where a column's paragraphs meet (the index of the line after each
/// gap), leaving out the gaps above and below a heading.
fn body_gaps(lines: &[tok_typeset::geometry::LineBox], heads: &HashSet<NodeId>) -> Vec<usize> {
    let head = |j: usize| lines[j].paragraph_id.is_some_and(|id| heads.contains(&id));
    (1..lines.len()).filter(|&j| lines[j].paragraph_id != lines[j - 1].paragraph_id && !head(j) && !head(j - 1)).collect()
}

fn balance_columns(pages: &mut [PageLayoutBox], fill: &[String], heads: &HashSet<NodeId>) {
    use std::collections::BTreeMap;
    let bottom_of = |f: &TextFrameBox| f.lines.last().map(|l| f.rect.y + l.baseline_y);
    for p in pages.iter_mut() {
        let flagged = p.diagnostics.iter().any(|d| d.code == "COLUMN_BALANCE_DELTA_EXCEEDED");
        // Columns end on the same line. The engine flags only gaps over 2pt,
        // but even a smaller gap shows; one under a line is closed here too.
        // (A larger one without a flag is a part not set to balance.)
        if !flagged && column_gap(p) > SMALL_GAP_MAX {
            continue;
        }
        // A page the user asked to fill takes as much space as it needs.
        let filled = page_pars(p).first().is_some_and(|id| fill.contains(&id.to_string()));
        let (para_gap_cap, line_gap_cap) = if filled { (60.0f32, 6.0f32) } else { (6.0, 1.0) };
        let odd: HashSet<String> = if filled { HashSet::new() } else { odd_bands(p).into_iter().map(str::to_string).collect() };
        let closing: HashSet<String> = p.diagnostics.iter().filter(|d| d.code == tok_typeset::column_flow::COLUMN_CLOSING).map(|d| d.message.clone()).collect();
        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, f) in p.frames.iter().enumerate() {
            if let Some(pos) = f.frame_id.find("_col_") {
                groups.entry(f.frame_id[..pos].to_string()).or_default().push(i);
            }
        }
        let mut residual = 0.0f32;
        for (key, idxs) in &groups {
            if idxs.len() < 2 {
                continue;
            }
            let bottoms: Vec<Option<f32>> = idxs.iter().map(|&i| bottom_of(&p.frames[i])).collect();
            let target = bottoms.iter().flatten().cloned().fold(f32::MIN, f32::max);
            if odd.contains(key) {
                // Left as set: the gap is the extra line.
                let low = bottoms.iter().flatten().cloned().fold(f32::MAX, f32::min);
                residual = residual.max(target - low);
                continue;
            }
            // Where the text ends, the columns may hold the same number of
            // lines but a space between paragraphs only in one of them: the
            // other may open its own paragraph gap or, failing that, its
            // lines a little more to come out even.
            let (para_gap_cap, line_gap_cap) = if !filled && closing.contains(key) {
                (para_gap_cap.max(CLOSING_GAP_MAX), line_gap_cap.max(CLOSING_LINE_MAX))
            } else {
                (para_gap_cap, line_gap_cap)
            };
            for (k, &i) in idxs.iter().enumerate() {
                let Some(b) = bottoms[k] else { continue };
                let delta = target - b;
                if delta <= 0.3 {
                    continue;
                }
                let lines = &mut p.frames[i].lines;
                let n = lines.len();
                let mut extra = vec![0.0f32; n];
                let mut left = delta;
                // Between body paragraphs; only a column with no such gap
                // opens the space around a heading, to come out even.
                let mut para_gaps = body_gaps(lines, heads);
                if para_gaps.is_empty() {
                    para_gaps = (1..n).filter(|&j| lines[j].paragraph_id != lines[j - 1].paragraph_id).collect();
                }
                if !para_gaps.is_empty() {
                    let per = (left / para_gaps.len() as f32).min(para_gap_cap);
                    for &j in &para_gaps {
                        extra[j] += per;
                    }
                    left -= per * para_gaps.len() as f32;
                }
                if left > 0.01 && n > 1 {
                    let per = (left / (n - 1) as f32).min(line_gap_cap);
                    for e in extra.iter_mut().skip(1) {
                        *e += per;
                    }
                    left -= per * (n - 1) as f32;
                }
                // A picture in the column sits on its own empty lines and
                // comes down with them.
                let frame_rect = p.frames[i].rect;
                let mut moves: Vec<(NodeId, f32, f32)> = Vec::new();
                let mut cum = 0.0;
                for (j, l) in p.frames[i].lines.iter_mut().enumerate() {
                    cum += extra[j];
                    if cum > 0.0 && l.text.is_empty() {
                        if let Some(pid) = l.paragraph_id {
                            moves.push((pid, frame_rect.y + l.baseline_y - l.height, cum));
                        }
                    }
                    l.baseline_y += cum;
                }
                for (pid, top, dy) in moves {
                    if let Some(im) = p.images.iter_mut().find(|im| {
                        im.paragraph_id == Some(pid)
                            && (im.rect.y - top.max(frame_rect.y)).abs() < 0.5
                            && im.rect.x >= frame_rect.x - 0.5
                            && im.rect.x <= frame_rect.x + frame_rect.width
                    }) {
                        im.rect.y += dy;
                    }
                }
                residual = residual.max(left.max(0.0));
            }
        }
        if residual <= GAP_TOLERANCE {
            p.diagnostics.retain(|d| d.code != "COLUMN_BALANCE_DELTA_EXCEEDED");
        } else if flagged {
            for d in p.diagnostics.iter_mut().filter(|d| d.code == "COLUMN_BALANCE_DELTA_EXCEEDED") {
                d.bottom_delta_pt = Some(residual);
            }
        } else {
            p.diagnostics.push(tok_typeset::diagnostics::LayoutDiagnostic {
                code: "COLUMN_BALANCE_DELTA_EXCEEDED".into(),
                severity: DiagnosticSeverity::Warning,
                message: format!("residual column bottom delta is {residual:.2}pt"),
                page_index: p.page_index,
                bottom_delta_pt: Some(residual),
                waiver: None,
            });
        }
    }
}

/// Most a space between paragraphs may open to bring the text down to the
/// footnotes, and the space between lines, per line.
const NOTES_PARA_MAX: f32 = 8.0;
const NOTES_LINE_MAX: f32 = 1.0;
/// Room above the footnotes of more than this many lines is where the text
/// ends, and is left as it is.
const NOTES_FILL_LINES: f32 = 3.0;

/// The engine sets the footnotes at the foot of the page and the text from
/// the top, in whole lines; a line that refers to a footnote brings at least
/// two of its lines along. So above the footnotes there is often more room
/// than the gap the user set (10 to 40pt), and a change of a few points to
/// that gap does not show. Brings the text of the last band down to exactly
/// the set gap above the footnotes, by opening the spaces between its
/// paragraphs a little and then between its lines, each within a cap; what
/// cannot be absorbed stays above the footnotes. The end of a part (the text
/// ends on the page) and bands with pictures or ornaments are left as set.
fn fill_to_notes(pages: &mut [PageLayoutBox], sep: f32, heads: &HashSet<NodeId>) {
    use std::collections::BTreeMap;
    for p in pages.iter_mut() {
        let Some(notes_y) = p.frames.iter().filter(|f| is_note_frame(f)).map(|f| f.rect.y).reduce(f32::min) else { continue };
        let target = notes_y - sep;
        // The body's frames, by band (`frame_{page}_b{band}`).
        let mut bands: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, f) in p.frames.iter().enumerate() {
            if f.lines.is_empty() || f.rect.y >= notes_y {
                continue;
            }
            if let Some(pos) = f.frame_id.find("_col_") {
                bands.entry(f.frame_id[..pos].to_string()).or_default().push(i);
            }
        }
        let bottom_of = |f: &TextFrameBox| f.lines.last().map_or(f.rect.y, |l| f.rect.y + l.baseline_y);
        // The band right above the footnotes.
        let Some((key, idxs)) = bands
            .into_iter()
            .max_by(|a, b| {
                let ba = a.1.iter().map(|&i| bottom_of(&p.frames[i])).fold(f32::MIN, f32::max);
                let bb = b.1.iter().map(|&i| bottom_of(&p.frames[i])).fold(f32::MIN, f32::max);
                ba.total_cmp(&bb)
            })
        else {
            continue;
        };
        let ends = p
            .diagnostics
            .iter()
            .any(|d| (d.code == tok_typeset::column_flow::COLUMN_CLOSING || d.code == tok_typeset::column_flow::COLUMN_CLOSING_ODD) && d.message == key);
        if ends {
            continue;
        }
        let top = idxs.iter().map(|&i| p.frames[i].rect.y).fold(f32::MAX, f32::min);
        let low = idxs.iter().map(|&i| bottom_of(&p.frames[i])).fold(f32::MIN, f32::max);
        // More than a few lines short is the end of the text (a part set in
        // one column is not marked as closing), not room the lines left.
        let line = idxs.iter().flat_map(|&i| p.frames[i].lines.iter().map(|l| l.height)).fold(0.0f32, f32::max);
        if target - low <= 0.3 || target - low > NOTES_FILL_LINES * line {
            continue;
        }
        let inside = |y: f32, h: f32| y + h > top && y < low;
        if p.images.iter().any(|im| inside(im.rect.y, im.rect.height)) || p.ornaments.iter().any(|o| inside(o.rect.y, o.rect.height)) {
            continue;
        }
        // Every column comes down to the same line: as far as the one with
        // the least room to open allows.
        let gaps_of = |f: &TextFrameBox| body_gaps(&f.lines, heads);
        let goal = idxs
            .iter()
            .map(|&i| {
                let f = &p.frames[i];
                let room = gaps_of(f).len() as f32 * NOTES_PARA_MAX + f.lines.len().saturating_sub(1) as f32 * NOTES_LINE_MAX;
                bottom_of(f) + room
            })
            .fold(target, f32::min);
        if goal - low <= 0.3 {
            continue;
        }
        for &i in &idxs {
            let f = &mut p.frames[i];
            let delta = goal - bottom_of(f);
            if delta <= 0.01 {
                continue;
            }
            let n = f.lines.len();
            let gaps = gaps_of(f);
            // Spread evenly, a paragraph gap taking three times what a line
            // takes; what one kind cannot take within its cap goes to the other.
            let lines_n = n.saturating_sub(1) as f32;
            let gaps_n = gaps.len() as f32;
            let unit = delta / (lines_n + 3.0 * gaps_n).max(1.0);
            let mut per_line = unit.min(NOTES_LINE_MAX);
            let mut per_gap = (3.0 * unit).min(NOTES_PARA_MAX);
            let left = delta - per_line * lines_n - per_gap * gaps_n;
            if left > 0.01 && gaps_n > 0.0 {
                per_gap = (per_gap + left / gaps_n).min(NOTES_PARA_MAX);
            }
            let left = delta - per_line * lines_n - per_gap * gaps_n;
            if left > 0.01 && lines_n > 0.0 {
                per_line = (per_line + left / lines_n).min(NOTES_LINE_MAX);
            }
            let mut extra = vec![per_line; n];
            extra[0] = 0.0;
            for &j in &gaps {
                extra[j] += per_gap;
            }
            let mut cum = 0.0;
            for (j, l) in f.lines.iter_mut().enumerate() {
                cum += extra[j];
                l.baseline_y += cum;
            }
            f.rect.height = f.rect.height.max(bottom_of(f) - f.rect.y);
        }
        // The rules between the columns reach down with them.
        let new_low = idxs.iter().map(|&i| bottom_of(&p.frames[i])).fold(f32::MIN, f32::max);
        for r in p.column_rules.iter_mut() {
            if (r.0 - r.2).abs() < 0.01 && (r.1 - top).abs() < 1.0 && r.3 < new_low {
                r.3 = new_low;
            }
        }
    }
}

fn par_to_section(doc: &DocumentRoot) -> HashMap<NodeId, usize> {
    let mut m = HashMap::new();
    for (i, s) in doc.sections.iter().enumerate() {
        for f in &s.flows {
            for p in &f.paragraphs {
                m.insert(p.id, i);
            }
        }
    }
    m
}

fn assign_parts(
    pages: &[PageLayoutBox],
    doc: &DocumentRoot,
    meta: &UiMeta,
    part_of_par: &HashMap<NodeId, usize>,
) -> (Vec<String>, Vec<String>) {
    let mut page_part: Vec<String> = Vec::with_capacity(pages.len());
    let mut sec_idx: Vec<usize> = Vec::with_capacity(pages.len());
    let mut last = 0usize;
    for p in pages {
        let found = page_pars(p).iter().find_map(|id| part_of_par.get(id).copied());
        let s = found.unwrap_or(last);
        last = s;
        sec_idx.push(s);
        page_part.push(doc.sections.get(s).map(|x| x.id.to_string()).unwrap_or_default());
    }
    let mut labels = Vec::with_capacity(pages.len());
    let mut counter = 0usize;
    let mut prev_sec: Option<usize> = None;
    for (i, &s) in sec_idx.iter().enumerate() {
        let pm = doc
            .sections
            .get(s)
            .and_then(|x| meta.parts.get(&x.id.to_string()))
            .cloned()
            .unwrap_or_default();
        if prev_sec != Some(s) && pm.restart {
            counter = 0;
        }
        prev_sec = Some(s);
        counter += 1;
        let blank = pages[i].is_blank;
        labels.push(if blank {
            String::new()
        } else {
            match pm.numbering.as_str() {
                "none" => String::new(),
                "digits" => counter.to_string(),
                _ if meta.design.folio_marks => gematria_label(counter),
                _ => gematria_label(counter).replace(['\u{05F3}', '\u{05F4}'], ""),
            }
        });
    }
    (page_part, labels)
}


/// A running head template with its fields filled in. Unknown braces stay.
fn fill_head_template(tpl: &str, book: &str, author: &str, part: &str, chapter: &str, section: &str) -> String {
    // The book's title in two halves, by words ("first half | second half"): to set it
    // around the running head, one half on each side.
    let words: Vec<&str> = book.split_whitespace().collect();
    let cut = words.len().div_ceil(2);
    let (first, second) = (words[..cut].join(" "), words[cut..].join(" "));
    tpl.replace("{ספר:1}", &first)
        .replace("{ספר:2}", &second)
        .replace("{ספר}", book)
        .replace("{מחבר}", author)
        .replace("{חלק}", part)
        .replace("{פרק}", chapter)
        .replace("{סעיף}", section)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Takes the *stars* out of a running head and returns the spans they marked,
/// set larger and bold.
fn head_spans(text: &str, big: f32) -> (String, Vec<tok_core::spans::TextSpan>) {
    let mut out = String::new();
    let mut spans = Vec::new();
    let mut n = 0usize;
    let mut open: Option<usize> = None;
    for c in text.chars() {
        if c == '*' {
            match open.take() {
                Some(a) if n > a => spans.push(tok_core::spans::TextSpan::new(
                    a,
                    n,
                    tok_core::styles::CharacterFormat {
                        font_scale: Some(big),
                        font_weight: Some(tok_core::styles::FONT_WEIGHT_BOLD),
                        ..Default::default()
                    },
                )),
                Some(_) => {}
                None => open = Some(n),
            }
            continue;
        }
        out.push(c);
        n += 1;
    }
    (out, spans)
}

fn small_frame_spans(
    engine: &TypesettingEngine,
    style: &tok_core::styles::ParagraphStyle,
    text: &str,
    spans: &[tok_core::spans::TextSpan],
    rect: PhysicalRect,
    align: TextAlignment,
    flow: &str,
) -> Option<TextFrameBox> {
    if spans.is_empty() {
        return small_frame(engine, style, text, rect, align, flow);
    }
    if text.trim().is_empty() {
        return None;
    }
    let mut node = ParagraphNode::new(FractionalIndex::initial(), &style.id, text);
    node.spans = spans.to_vec();
    node.style_patches.push(StylePatch { alignment: Some(align), ..Default::default() });
    // The face of the style's weight: a bold running head is set bold.
    let face = engine.font_manager.face_for(&style.font_family, style.font_weight);
    let mut lines = engine.typeset_paragraph_with_font(&node, &face, rect.width, style.font_size_pt, rect.height - 2.0);
    if lines.is_empty() {
        return None;
    }
    for l in lines.iter_mut() {
        l.paragraph_id = None;
    }
    Some(TextFrameBox { frame_id: format!("{flow}-{}", text.len()), flow_id: flow.to_string(), rect, lines })
}

fn small_frame(
    engine: &TypesettingEngine,
    style: &tok_core::styles::ParagraphStyle,
    text: &str,
    rect: PhysicalRect,
    align: TextAlignment,
    flow: &str,
) -> Option<TextFrameBox> {
    if text.trim().is_empty() {
        return None;
    }
    let mut node = ParagraphNode::new(FractionalIndex::initial(), &style.id, text);
    node.style_patches.push(StylePatch { alignment: Some(align), ..Default::default() });
    let face = engine.font_manager.face_for(&style.font_family, style.font_weight);
    let lines = engine.typeset_paragraph_with_font(
        &node,
        &face,
        rect.width,
        style.font_size_pt,
        style.line_height_pt,
    );
    if lines.is_empty() {
        return None;
    }
    let mut lines = lines;
    for l in lines.iter_mut() {
        l.paragraph_id = None;
    }
    Some(TextFrameBox {
        frame_id: format!("{flow}-{}", text.len()),
        flow_id: flow.to_string(),
        rect,
        lines,
    })
}

fn add_headers(
    pages: &mut [PageLayoutBox],
    doc: &DocumentRoot,
    meta: &UiMeta,
    engine: &TypesettingEngine,
    page_part: &[String],
    labels: &[String],
    headings: &[HeadingRef],
    picture_pages: &HashSet<usize>,
) {
    let d: &Design = &meta.design;
    let Some(style) = doc.paragraph_styles.iter().find(|s| s.id == "header").cloned() else {
        return;
    };
    // Headings listed in the table of contents only (an author's name) are
    // not running heads.
    let by_id: HashMap<String, &HeadingRef> = headings
        .iter()
        .filter(|h| h.style.is_empty() || d.head_in_toc(&h.style))
        .map(|h| (h.id.clone(), h))
        .collect();
    let mut chapter_text = String::new();
    let mut section_text = String::new();
    let mut last_part = String::new();
    for i in 0..pages.len() {
        let recto = i % 2 == 0;
        let side = if recto { SpreadSide::Recto } else { SpreadSide::Verso };
        let content = engine.content_rect_for_side(side);
        let part_id = &page_part[i];
        let pm = meta.parts.get(part_id).cloned().unwrap_or_default();
        if *part_id != last_part {
            chapter_text.clear();
            section_text.clear();
            last_part = part_id.clone();
        }
        let page_ids = page_pars(&pages[i]);
        let mut opens_chapter = false;
        for (n, id) in page_ids.iter().enumerate() {
            if let Some(h) = by_id.get(&id.to_string()) {
                if h.depth == 1 {
                    chapter_text = h.text.clone();
                    section_text.clear();
                    if n == 0 {
                        opens_chapter = true;
                    }
                }
            }
        }
        if chapter_text.is_empty() {
            // Chapter heading not yet seen in this part: fall back to the first
            // level-2 heading, then to the part name.
            for id in &page_ids {
                if let Some(h) = by_id.get(&id.to_string()) {
                    if h.depth == 2 {
                        chapter_text = h.text.clone();
                        break;
                    }
                }
            }
        }
        // The section in the running head: the first one that starts on the
        // page, else the one carried over from the pages before.
        if let Some(h) = page_ids.iter().filter_map(|id| by_id.get(&id.to_string())).find(|h| h.depth == 2) {
            section_text = h.text.clone();
        }
        let part_name = doc
            .sections
            .iter()
            .find(|s| s.id.to_string() == *part_id)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        // A page that is all picture gets no running head and no number.
        let plain = matches!(pm.kind.as_str(), "cover" | "copyright" | "blank") || pm.page.is_some() || picture_pages.contains(&i);
        let show_header = d.header_on && !plain && !pages[i].is_blank && (!opens_chapter || d.header_on_openers) && pm.kind != "toc";
        // `header_recto` is the right-hand page's head, `header_verso` the left's.
        let right_hand = recto != d.binding_right;
        let rule = if right_hand { &d.header_recto } else { &d.header_verso };
        let text = match rule.as_str() {
            "chapter" => {
                if chapter_text.is_empty() { part_name.clone() } else { chapter_text.clone() }
            }
            "book" => doc.metadata.title.clone(),
            "part" => part_name.clone(),
            "custom" => {
                let tpl = if right_hand { &d.header_right_tpl } else { &d.header_left_tpl };
                let book = if meta.cover.title.trim().is_empty() { doc.metadata.title.clone() } else { meta.cover.title.clone() };
                let chapter = if chapter_text.is_empty() { part_name.clone() } else { chapter_text.clone() };
                fill_head_template(tpl, &book, &meta.cover.author, &part_name, &chapter, &section_text)
            }
            _ => String::new(),
        };
        // *words* in a template: larger and bold.
        let head_big = d.header_big.clamp(1.0, 3.0);
        // A template in places: "right | middle | left" (or "right | left").
        // With a leader line the head is one piece by the binding: the places
        // of a template are set together.
        let text = if d.header_leader && text.contains('|') {
            text.split('|').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
        } else {
            text
        };
        let slots: Option<Vec<String>> = text.contains('|').then(|| text.split('|').map(|s| s.trim().to_string()).collect());
        let has_head = match &slots {
            Some(v) => v.iter().any(|s| !s.replace('*', "").trim().is_empty()),
            None => !text.replace('*', "").trim().is_empty(),
        };
        let (text, spans) = head_spans(&text, head_big);
        let big = !spans.is_empty();
        let band_top = (content.y * 0.38).max(8.0);
        let band_h = style.line_height_pt + 2.0;
        let mut frames: Vec<TextFrameBox> = Vec::new();
        let folio_label = labels.get(i).cloned().unwrap_or_default();
        let folio_top = !d.folio_bottom;
        // Odd pages are right-hand pages in a book bound on the left, and
        // left-hand ones in a Hebrew book bound on the right.
        let outer_right = right_hand;
        // Folio, in its own small frame.
        if d.folio != "none" && !folio_label.is_empty() && !plain {
            let fw = 60.0;
            let (x, al) = match d.folio.as_str() {
                "center" => (content.x + (content.width - fw) / 2.0, TextAlignment::Center),
                "inner" => {
                    if outer_right { (content.x, TextAlignment::Left) } else { (content.x + content.width - fw, TextAlignment::Right) }
                }
                _ => {
                    if outer_right { (content.x + content.width - fw, TextAlignment::Right) } else { (content.x, TextAlignment::Left) }
                }
            };
            let y = if folio_top {
                band_top
            } else {
                (content.y + content.height) + ((engine_bottom(pages[i].dimensions.height, content) ) * 0.35)
            };
            let rect = PhysicalRect::new(x, y, fw, band_h);
            if let Some(f) = small_frame(engine, &style, &folio_label, rect, al, "header") {
                frames.push(f);
            }
        }
        let mut head_bottom = band_top + band_h;
        if show_header && has_head && slots.is_some() {
            let slots = slots.clone().unwrap_or_default();
            // The outer places stand over the page's outer columns, each
            // centered on its column (over each half of a one-column page);
            // the middle one is centered on the page, between them.
            let cols = f32::from(pm.columns_in(d.columns));
            let gutter = if cols > 1.0 { mm_to_pt(d.gutter_mm) } else { 0.0 };
            let col_w = if cols > 1.0 { (content.width - gutter * (cols - 1.0)) / cols } else { content.width / 2.0 };
            let right_col = (content.x + content.width - col_w, col_w);
            let left_col = (content.x, col_w);
            let (right, middle, left) = match slots.len() {
                0 | 1 => (String::new(), slots.first().cloned().unwrap_or_default(), String::new()),
                2 => (slots[0].clone(), String::new(), slots[1].clone()),
                _ => (slots[0].clone(), slots[1].clone(), slots[2].clone()),
            };
            // Each place set on one line, wide enough never to wrap.
            let one_line = |text: &str, st: &tok_core::styles::ParagraphStyle| -> Option<(TextFrameBox, f32)> {
                let (t, sp) = head_spans(text, head_big);
                if t.trim().is_empty() {
                    return None;
                }
                let h = if sp.is_empty() { st.line_height_pt + 2.0 } else { st.line_height_pt * head_big + 2.0 };
                let f = small_frame_spans(engine, st, &t, &sp, PhysicalRect::new(0.0, band_top, content.width * 4.0, h), TextAlignment::Left, "header")?;
                let w = f.lines.first().map(|l| {
                    let (a, z) = l.horizontal_extent();
                    z - a
                })?;
                Some((f, w))
            };
            // Moves a frame set flush left so its text is centered on `c`.
            let place = |mut f: TextFrameBox, w: f32, c: f32| -> TextFrameBox {
                let a = f.lines.first().map_or(0.0, |l| l.horizontal_extent().0);
                f.rect.x = c - w / 2.0 - a;
                f.rect.width = w + a + 2.0;
                f
            };
            // How far the line may reach: the text area, short of a folio.
            let folio_ext = frames.first().filter(|_| folio_top).and_then(|ff| ff.lines.first().map(|l| {
                let (a, z) = l.horizontal_extent();
                (ff.rect.x + a, ff.rect.x + z)
            }));
            let mut lim_r = content.x + content.width;
            let mut lim_l = content.x;
            if let Some((fa, fz)) = folio_ext {
                if fa > content.x + content.width / 2.0 { lim_r = lim_r.min(fa - 10.0) } else { lim_l = lim_l.max(fz + 10.0) }
            }
            let pad = 10.0;
            let mid = content.x + content.width / 2.0;
            let r = one_line(&right, &style);
            let l = one_line(&left, &style);
            let mut m = one_line(&middle, &style);
            let wr = r.as_ref().map_or(0.0, |x| x.1);
            let wl = l.as_ref().map_or(0.0, |x| x.1);
            // The halves sit over their columns; when the middle needs more
            // room they move out toward the edges, as far as it needs.
            let mut cr = right_col.0 + right_col.1 / 2.0;
            let mut cl = left_col.0 + left_col.1 / 2.0;
            cr = cr.min(lim_r - wr / 2.0).max(mid + wr / 2.0);
            cl = cl.max(lim_l + wl / 2.0).min(mid - wl / 2.0);
            if let Some((_, wm)) = m.as_ref().map(|x| (0, x.1)) {
                let need = wm / 2.0 + pad;
                if r.is_some() && cr - wr / 2.0 < mid + need {
                    cr = (mid + need + wr / 2.0).min(lim_r - wr / 2.0);
                }
                if l.is_some() && cl + wl / 2.0 > mid - need {
                    cl = (mid - need - wl / 2.0).max(lim_l + wl / 2.0);
                }
                // Still too long: the middle is set a little smaller, down to
                // three quarters of its size, to stay on one line.
                let room_r = if r.is_some() { cr - wr / 2.0 - pad } else { lim_r };
                let room_l = if l.is_some() { cl + wl / 2.0 + pad } else { lim_l };
                let room = 2.0 * (room_r - mid).min(mid - room_l);
                if wm > room && room > 0.0 {
                    let k = (room / wm).max(0.75);
                    let mut small = style.clone();
                    small.font_size_pt *= k;
                    small.line_height_pt *= k;
                    m = one_line(&middle, &small);
                }
            }
            // With a leader line between them, the outer places go to the
            // edges, leaving the line all the room in between.
            if d.header_leader {
                if r.is_some() {
                    cr = lim_r - wr / 2.0;
                }
                if l.is_some() {
                    cl = lim_l + wl / 2.0;
                }
            }
            let mut made: Vec<TextFrameBox> = Vec::new();
            if let Some((f, w)) = r {
                made.push(place(f, w, cr));
            }
            if let Some((f, w)) = l {
                made.push(place(f, w, cl));
            }
            if let Some((f, w)) = m {
                made.push(place(f, w, mid));
            }
            // All on one baseline: the folio's, or else the lowest of them.
            let folio_base = frames.first().filter(|_| folio_top).and_then(|ff| ff.lines.first().map(|l| ff.rect.y + l.baseline_y));
            let base = folio_base.unwrap_or_else(|| made.iter().filter_map(|f| f.lines.first().map(|l| f.rect.y + l.baseline_y)).fold(band_top, f32::max));
            for mut f in made {
                if let Some(l) = f.lines.first() {
                    f.rect.y = base - l.baseline_y;
                }
                head_bottom = head_bottom.max(f.rect.y + f.rect.height);
                frames.push(f);
            }
        } else if show_header && has_head {
            let h = if big { style.line_height_pt * head_big + 2.0 } else { band_h };
            // Centered, or against the inner or outer edge, leaving room for
            // a folio on that side.
            let folio_room = if d.folio != "none" && !folio_label.is_empty() && folio_top { 60.0 } else { 0.0 };
            // A leader line runs from the head to the folio: the head is never
            // in the middle, but by the binding.
            let head_align = if d.header_leader && d.header_align != "outer" { "inner" } else { d.header_align.as_str() };
            let (rect, al) = match head_align {
                "inner" | "outer" => {
                    let w = content.width - folio_room - 4.0;
                    let toward_right = (head_align == "outer") == outer_right;
                    // The folio on the same edge: the head stands just inside it.
                    let folio_same_side = d.folio == head_align;
                    let shift = if folio_same_side { folio_room + 4.0 } else { 0.0 };
                    if toward_right {
                        (PhysicalRect::new(content.x + content.width - w - shift, band_top, w, h), TextAlignment::Right)
                    } else {
                        (PhysicalRect::new(content.x + shift, band_top, w, h), TextAlignment::Left)
                    }
                }
                _ => {
                    let w = content.width * 0.78;
                    (PhysicalRect::new(content.x + (content.width - w) / 2.0, band_top, w, h), TextAlignment::Center)
                }
            };
            if let Some(mut f) = small_frame_spans(engine, &style, &text, &spans, rect, al, "header") {
                // On the folio's baseline, as one line with it.
                let folio_base = frames.first().filter(|_| folio_top).and_then(|ff| ff.lines.first().map(|l| ff.rect.y + l.baseline_y));
                if let (Some(fb), Some(l)) = (folio_base, f.lines.first()) {
                    f.rect.y = fb - l.baseline_y;
                }
                head_bottom = head_bottom.max(f.rect.y + f.rect.height);
                frames.push(f);
            }
        }
        if show_header && has_head && d.header_leader {
            let orn = meta.header_leader_orn.as_ref();
            let orn_h = if d.header_leader_orn_size > 0.0 { d.header_leader_orn_size.clamp(3.0, 40.0) } else { 10.0 };
            let orn_w = |o: &crate::library::LibImg| if o.w_px > 0 && o.h_px > 0 { orn_h * o.w_px as f32 / o.h_px as f32 } else { orn_h };
            for (x1, y, x2, _) in leader_rules(&frames, content.x, content.x + content.width) {
                let Some(o) = orn else {
                    pages[i].column_rules.push((x1, y, x2, y));
                    continue;
                };
                // An ornament at each end of the line, the left one mirrored;
                // the line between them.
                let ow = orn_w(o);
                if x2 - x1 < 2.0 * ow + 8.0 {
                    pages[i].column_rules.push((x1, y, x2, y));
                    continue;
                }
                let ink = tok_core::styles::Color::Rgb { r: 0.0, g: 0.0, b: 0.0 };
                let mut put = |x: f32, flip: bool| {
                    let r = PhysicalRect::new(x, y - orn_h / 2.0, ow, orn_h);
                    if crate::libpack::is_vector(&o.asset) {
                        let pre = if flip { crate::pagetpl::LIBFLIP } else { crate::pagetpl::LIB_PREFIX };
                        pages[i].ornaments.push(PlacedOrnamentBox { ornament_id: "header-leader-orn".into(), asset_path: Some(format!("{pre}{}", o.asset)), rect: r, color: ink.clone() });
                    } else {
                        pages[i].images.push(crate::pagetpl::picture(o.asset.clone(), r, (o.w_px, o.h_px)));
                    }
                };
                put(x2 - ow, false);
                put(x1, true);
                // The line runs on into each ornament as far as its drawing
                // lets it: through the empty margin and the hair-thin start of
                // a half ornament, to where the drawing is as thick as it.
                let reach = crate::libpack::join_reach(&meta.header_leader_join, LEADER_BAND / orn_h) * ow;
                pages[i].column_rules.push((x1 + ow - reach - 0.3, y, x2 - ow + reach + 0.3, y));
            }
        }
        pages[i].frames.extend(frames);
        if show_header && d.header_rule && has_head {
            let y = (head_bottom + 1.0).min(content.y - 3.0);
            pages[i].column_rules.push((content.x, y, content.x + content.width, y));
        }
    }
}

/// Table of contents lines are `title NBSP leader NBSP number`. The leader is
/// a whole number of dots, so the numbers end at slightly different places.
/// Moves each number flush to the frame's left edge and spreads the leader
/// over the freed space, so every entry spans the full width. The title
/// ends at its level's indent: a line set too full runs into the indent
/// (the engine keeps its left edge), and would start out of line with the
/// entries of its level.
fn align_toc_lines(pages: &mut [PageLayoutBox], doc: &DocumentRoot, meta: &UiMeta, page_part: &[String]) {
    let d = &meta.design;
    let mut indent_of: HashMap<NodeId, f32> = HashMap::new();
    for s in &doc.sections {
        if !meta.parts.get(&s.id.to_string()).is_some_and(|p| p.kind == "toc") {
            continue;
        }
        for f in &s.flows {
            for p in &f.paragraphs {
                let Some(id) = p.style_id.strip_prefix("toc-") else { continue };
                let indent = match id {
                    "1" => 0.0,
                    "2" => 14.0,
                    "3" => 28.0,
                    "title" => continue,
                    _ => d.toc_style(id).indent_pt(id),
                };
                indent_of.insert(p.id, indent);
            }
        }
    }
    for (i, page) in pages.iter_mut().enumerate() {
        let is_toc = page_part
            .get(i)
            .and_then(|id| meta.parts.get(id))
            .is_some_and(|p| p.kind == "toc");
        if !is_toc {
            continue;
        }
        for frame in page.frames.iter_mut() {
            for line in frame.lines.iter_mut() {
                // Visual order, left to right: number, NBSP, leader, NBSP, title.
                let nbsp: Vec<usize> = line
                    .glyphs
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.character == Some('\u{00A0}'))
                    .map(|(k, _)| k)
                    .collect();
                if nbsp.len() < 2 {
                    continue;
                }
                let (a, b) = (nbsp[0], nbsp[1]);
                let left = 0.0;
                let Some(first) = line.glyphs.first() else { continue };
                let shift = first.x - left;
                // The title ends at the column's edge: a line set a little
                // too full would stick out of it.
                let indent = line.paragraph_id.and_then(|id| indent_of.get(&id)).copied().unwrap_or(0.0);
                let right = line.glyphs[b..].iter().map(|g| g.x + g.width).fold(f32::MIN, f32::max);
                let over = right - (frame.rect.width - indent);
                if shift.abs() < 0.05 && over.abs() <= 0.05 {
                    continue;
                }
                for g in &mut line.glyphs[..=a] {
                    g.x -= shift;
                }
                if over.abs() > 0.05 {
                    for g in &mut line.glyphs[b..] {
                        g.x -= over;
                    }
                }
                // Leader between the two spaces: refill it from the end of the
                // first space to the start of the second.
                if b > a + 1 {
                    let template = line.glyphs[a + 1].clone();
                    let w = template.width.max(0.1);
                    let from = line.glyphs[a].x + line.glyphs[a].width;
                    let to = line.glyphs[b].x;
                    let n = ((to - from) / w).floor().max(1.0) as usize;
                    let step = (to - from) / n as f32;
                    let leader: Vec<GlyphBox> = (0..n)
                        .map(|k| {
                            let mut g = template.clone();
                            g.x = from + step * k as f32 + (step - w) / 2.0;
                            g
                        })
                        .collect();
                    line.glyphs.splice(a + 1..b, leader);
                }
            }
        }
    }
}

/// The band, in points, the leader line runs on in (its own width and a
/// little more): a drawing within it does not stop the line.
const LEADER_BAND: f32 = 1.2;

/// The running head's leader: a line on its baseline across each stretch of
/// the text area its parts (and a folio set beside them) leave empty.
fn leader_rules(frames: &[TextFrameBox], left: f32, right: f32) -> Vec<(f32, f32, f32, f32)> {
    const GAP: f32 = 4.0;
    let mut ink: Vec<(f32, f32)> = Vec::new();
    let mut base = f32::MIN;
    for f in frames {
        for l in &f.lines {
            let mut ext: Option<(f32, f32)> = None;
            for g in l.glyphs.iter().filter(|g| !g.character.is_some_and(char::is_whitespace)) {
                let (a, z) = (f.rect.x + g.x, f.rect.x + g.x + g.width);
                ext = Some(ext.map_or((a, z), |(x, y)| (x.min(a), y.max(z))));
            }
            if let Some(e) = ext {
                ink.push(e);
                base = base.max(f.rect.y + l.baseline_y);
            }
        }
    }
    if ink.is_empty() {
        return Vec::new();
    }
    ink.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut from = left - GAP;
    for (a, z) in ink.into_iter().chain(std::iter::once((right + GAP, right + GAP))) {
        if a - from >= 2.0 * GAP + 8.0 {
            out.push((from + GAP, base, a - GAP, base));
        }
        from = from.max(z);
    }
    out
}

fn engine_bottom(page_h: f32, content: PhysicalRect) -> f32 {
    (page_h - (content.y + content.height)).max(10.0)
}

/// Looks up the paragraph and the part by walking the document.
struct ParInfo<'a> {
    node: &'a ParagraphNode,
    part: usize,
}

/// A heading that opens a column (not the first) of a page while the column
/// before it ends short: the engine moved it over rather than leave it at the
/// bottom of that column. Allowed to stay there, the columns could end
/// together.
fn pushed_heading(p: &PageLayoutBox, doc: &DocumentRoot, infos: &HashMap<NodeId, ParInfo>) -> Option<NodeId> {
    let mut groups: HashMap<&str, Vec<&TextFrameBox>> = HashMap::new();
    for f in &p.frames {
        if let Some(pos) = f.frame_id.find("_col_") {
            groups.entry(&f.frame_id[..pos]).or_default().push(f);
        }
    }
    let bottom = |f: &TextFrameBox| f.lines.last().map(|l| f.rect.y + l.baseline_y);
    for cols in groups.values() {
        for w in cols.windows(2) {
            let (prev, col) = (w[0], w[1]);
            let Some(id) = col.lines.first().and_then(|l| l.paragraph_id) else { continue };
            // The heading itself, not the continuation of its paragraph.
            if prev.lines.last().and_then(|l| l.paragraph_id) == Some(id) {
                continue;
            }
            let Some(info) = infos.get(&id) else { continue };
            if !info.node.effective_style(&doc.paragraph_styles).keep_with_next {
                continue;
            }
            let (Some(a), Some(b)) = (bottom(prev), bottom(col)) else { continue };
            if b - a > GAP_TOLERANCE {
                return Some(id);
            }
        }
    }
    None
}

fn diagnose(
    pages: &[PageLayoutBox],
    doc: &DocumentRoot,
    meta: &UiMeta,
    engine: &TypesettingEngine,
    page_part: &[String],
    part_of_par: &HashMap<NodeId, usize>,
    glyphs_from: Option<&[DiagItem]>,
) -> Vec<DiagItem> {
    let mut out = Vec::new();
    let mut infos: HashMap<NodeId, ParInfo> = HashMap::new();
    for (pi, s) in doc.sections.iter().enumerate() {
        for f in &s.flows {
            for p in &f.paragraphs {
                infos.insert(p.id, ParInfo { node: p, part: pi });
            }
        }
    }
    let part_name = |pi: usize| doc.sections.get(pi).map(|s| s.name.clone()).unwrap_or_default();
    let part_id = |pi: usize| doc.sections.get(pi).map(|s| s.id.to_string());
    let generated = |pi: usize| {
        doc.sections
            .get(pi)
            .and_then(|s| meta.parts.get(&s.id.to_string()))
            .is_some_and(|m| matches!(m.kind.as_str(), "toc" | "cover"))
    };

    // 1. Engine diagnostics.
    for p in pages {
        for d in p.diagnostics.iter().filter(|d| d.code != tok_typeset::column_flow::COLUMN_CLOSING_ODD && d.code != tok_typeset::column_flow::COLUMN_CLOSING) {
            let (title, suggestion, fix) = match d.code.as_str() {
                "COLUMN_BALANCE_DELTA_EXCEEDED" => (
                    "הטורים לא מסתיימים באותו גובה",
                    "התוכנה תחפש פסקה בעמוד שאפשר לצמצם או לרווח מעט כדי שהטורים יסתיימו יחד.",
                    "balance",
                ),
                "COLUMN_WIDOW_ORPHAN_RELAXED" => (
                    "שורה בודדת בראש או בסוף טור",
                    "התוכנה תחפש פסקה בעמוד או בעמוד שלפניו שאפשר לצמצם או לרווח מעט כדי שהשורה לא תישאר לבד.",
                    "balance",
                ),
                tok_typeset::column_flow::FOOTNOTE_DEFERRED => (
                    "הערת שוליים לא מתחילה בעמוד של ההפניה",
                    "אפשר להגדיל את הגובה המרבי של ההערות בעיצוב ההערות, או לקצר את ההערות שבעמוד.",
                    "none",
                ),
                _ => ("בעיית עימוד", "בדוק את העמוד.", "none"),
            };
            let first = page_pars(p).first().copied();
            let pi = first.and_then(|id| part_of_par.get(&id).copied()).unwrap_or(0);
            // The only uneven columns on the page are text that ends with an
            // extra line in the first column.
            let odd = odd_bands(p);
            let odd_end = !odd.is_empty() && {
                let mut groups: HashMap<&str, Vec<f32>> = HashMap::new();
                for f in &p.frames {
                    if let (Some(pos), Some(l)) = (f.frame_id.find("_col_"), f.lines.last()) {
                        groups.entry(&f.frame_id[..pos]).or_default().push(l.baseline_y);
                    }
                }
                groups.iter().all(|(k, v)| odd.contains(k) || v.len() < 2 || v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min) <= GAP_TOLERANCE)
            };
            let head = if d.code == "COLUMN_BALANCE_DELTA_EXCEEDED" && !odd_end { pushed_heading(p, doc, &infos) } else { None };
            out.push(DiagItem {
                id: format!("{}:{}", d.code, first.map(|i| i.to_string()).unwrap_or_default()),
                code: d.code.clone(),
                severity: match d.severity {
                    DiagnosticSeverity::Error => "error",
                    DiagnosticSeverity::Warning => "warning",
                    DiagnosticSeverity::Info => "info",
                }
                .into(),
                page: p.page_index,
                title: title.into(),
                message: match (d.code.as_str(), d.bottom_delta_pt) {
                    ("COLUMN_BALANCE_DELTA_EXCEEDED", _) if odd_end => "הקטע נגמר בעמוד הזה, ובטור הימני יש שורה אחת יותר מבשמאלי.".to_string(),
                    ("COLUMN_BALANCE_DELTA_EXCEEDED", Some(v)) => format!("הטורים בעמוד לא נגמרים באותה שורה: הפרש של {v:.1} נקודות."),
                    ("COLUMN_BALANCE_DELTA_EXCEEDED", None) => "הטורים בעמוד לא נגמרים באותו גובה.".to_string(),
                    ("COLUMN_WIDOW_ORPHAN_RELAXED", _) => "כדי לאזן את הטורים, המנוע התיר שורה בודדת בראש או בסוף טור.".to_string(),
                    (tok_typeset::column_flow::FOOTNOTE_DEFERRED, _) => "יש בעמוד הזה הפניה להערה שאין לה מקום כאן, והיא מתחילה רק בעמוד הבא.".to_string(),
                    _ => d.message.clone(),
                },
                suggestion: if odd_end && d.code == "COLUMN_BALANCE_DELTA_EXCEEDED" {
                    "התוכנה תצמצם או תרווח מעט פסקה בעמוד, כך שהשורות יתחלקו שווה בין הטורים."
                } else {
                    suggestion
                }
                .into(),
                anchor: first.map(|i| i.to_string()),
                anchor_hash: first.and_then(|id| infos.get(&id)).map(|i| text_hash(&i.node.text)),
                part_id: part_id(pi),
                part_name: part_name(pi),
                status: "open".into(),
                waiver_reason: None,
                waiver_scope: None,
                mark: None,
                size: None,
                head: head.map(|i| i.to_string()),
                fix: fix.into(),
            });
        }
    }

    // 1b. The last page of a section or part (the next text starts a new
    // page) with only a few lines on it. The page looks all but empty, and
    // balancing its columns cannot help: the lines belong on the page before.
    for (pi, p) in pages.iter().enumerate() {
        let Some(prev) = pi.checked_sub(1).and_then(|i| pages.get(i)) else { continue };
        if page_part.get(pi - 1) != page_part.get(pi) || col_lines(prev) == 0 {
            continue;
        }
        // Only the section's end ornament went over onto the page.
        if orn_alone(p) {
            let first = prev.frames.iter().filter(|f| f.frame_id.contains("_col_")).flat_map(|f| f.lines.iter()).filter(|l| !l.glyphs.is_empty()).filter_map(|l| l.paragraph_id).last();
            let Some(end) = first.map(|i| i.to_string()) else { continue };
            let part = first.and_then(|id| part_of_par.get(&id).copied()).unwrap_or(0);
            out.retain(|d| !(d.page == p.page_index && (d.code == "COLUMN_BALANCE_DELTA_EXCEEDED" || d.code == LONE_LINE)));
            out.push(DiagItem {
                id: format!("{SHORT_END}:orn:{end}"),
                code: SHORT_END.into(),
                severity: "warning".into(),
                page: p.page_index,
                title: "עמוד שיש בו רק עיטור".into(),
                message: "בעמוד הזה נשאר רק עיטור סוף הקטע, בלי טקסט.".into(),
                suggestion: "התוכנה תצמצם מעט פסקאות בעמודים שלפניו כדי שהעיטור ייכנס לשם, ואם זה לא אפשרי, תשמיט את העיטור במקום הזה בלבד.".into(),
                anchor: Some(end.clone()),
                anchor_hash: first.and_then(|id| infos.get(&id)).map(|i| text_hash(&i.node.text)),
                part_id: part_id(part),
                part_name: part_name(part),
                status: "open".into(),
                waiver_reason: None,
                waiver_scope: None,
                mark: None,
                size: None,
                head: None,
                fix: "balance".into(),
            });
            continue;
        }
        // Lines of text only: the section's end ornament has a line of its own.
        let text_lines = |f: &TextFrameBox| f.lines.iter().filter(|l| !l.glyphs.is_empty()).count();
        let longest = p.frames.iter().filter(|f| f.frame_id.contains("_col_")).map(text_lines).max().unwrap_or(0);
        if longest == 0 || longest > SHORT_END_LINES {
            continue;
        }
        if ends_flow(doc, meta, pages, page_part, pi).is_none() || ends_flow(doc, meta, pages, page_part, pi - 1).is_some() {
            continue;
        }
        let first = page_pars(p).first().copied();
        let part = first.and_then(|id| part_of_par.get(&id).copied()).unwrap_or(0);
        let n: usize = p.frames.iter().filter(|f| f.frame_id.contains("_col_")).map(text_lines).sum();
        // Its lines are the whole problem: no separate report for their columns.
        out.retain(|d| !(d.page == p.page_index && (d.code == "COLUMN_BALANCE_DELTA_EXCEEDED" || d.code == LONE_LINE)));
        out.push(DiagItem {
            id: format!("{SHORT_END}:{}", first.map(|i| i.to_string()).unwrap_or_default()),
            code: SHORT_END.into(),
            severity: "warning".into(),
            page: p.page_index,
            title: "עמוד סיום עם שורות ספורות".into(),
            message: if n == 1 { "בעמוד האחרון לפני העמוד החדש נשארה שורה אחת בלבד.".to_string() } else { format!("בעמוד האחרון לפני העמוד החדש נשארו רק {n} שורות.") },
            suggestion: "התוכנה תצמצם מעט כמה פסקאות בעמודים שלפניו, כדי שהשורות ייכנסו לשם והעמוד הזה ייעלם.".into(),
            anchor: first.map(|i| i.to_string()),
            anchor_hash: first.and_then(|id| infos.get(&id)).map(|i| text_hash(&i.node.text)),
            part_id: part_id(part),
            part_name: part_name(part),
            status: "open".into(),
            waiver_reason: None,
            waiver_scope: None,
            mark: None,
            size: None,
            head: None,
            fix: "balance".into(),
        });
    }

    // 2. Overflow and heading at the bottom of a page.
    let mut seen_overflow: HashSet<(usize, String)> = HashSet::new();
    for p in pages {
        let content = engine.content_rect_for_side(if p.page_index % 2 == 0 { SpreadSide::Recto } else { SpreadSide::Verso });
        let bottom = content.y + content.height + 1.5;
        let mut last_body: Option<(NodeId, String)> = None;
        for f in &p.frames {
            if f.flow_id == "header" {
                continue;
            }
            for l in &f.lines {
                let Some(pid) = l.paragraph_id else { continue };
                let style = infos.get(&pid).map(|i| i.node.style_id.clone()).unwrap_or_default();
                let y = f.rect.y + l.baseline_y;
                let (ext_l, ext_r) = l.horizontal_extent();
                let over_pt = (ext_r - f.rect.width).max(-ext_l);
                let line_over = over_pt > 1.0;
                // A line a few points wider than its column sits in the gutter and
                // is only a warning; a real overflow is an error.
                let slight = line_over && over_pt <= 8.0 && y <= bottom;
                if (y > bottom || line_over) && seen_overflow.insert((p.page_index, pid.to_string())) {
                    let pi = infos.get(&pid).map(|i| i.part).unwrap_or(0);
                    let code = if slight { "LINE_SLIGHT_OVERFLOW" } else if line_over { "LINE_OVERFLOW" } else { "PAGE_OVERFLOW" };
                    out.push(DiagItem {
                        id: format!("{code}:{pid}"),
                        code: code.into(),
                        severity: if slight { "warning" } else { "error" }.into(),
                        page: p.page_index,
                        title: if slight { "שורה רחבה מעט מהעמודה" } else if line_over { "שורה חורגת מרוחב העמודה" } else { "תוכן חורג מגבול העמוד" }.into(),
                        message: if slight {
                            format!("השורה חורגת מהעמודה ב-{over_pt:.1} נקודות, לתוך המרווח שבין הטורים.")
                        } else if line_over {
                            "יש מילה ארוכה מדי שלא נכנסת בעמודה.".to_string()
                        } else {
                            "חלק מהטקסט יוצא מחוץ לאזור הדפוס של העמוד.".to_string()
                        }
                        .to_string(),
                        suggestion: if line_over {
                            "התוכנה תנסה לצמצם או לרווח מעט את הפסקה כך שהשורה תיכנס. אם לא יעזור, אפשר לשבור את המילה ידנית."
                        } else {
                            "בדרך כלל זו כותרת ארוכה או תמונה. עבור לתוכן ותקן."
                        }
                        .into(),
                        anchor: Some(pid.to_string()),
                        anchor_hash: infos.get(&pid).map(|i| text_hash(&i.node.text)),
                        part_id: part_id(pi),
                        part_name: part_name(pi),
                        status: "open".into(),
                        waiver_reason: None,
                        waiver_scope: None,
                        mark: Some(if y > bottom && !line_over {
                            [f.rect.x, y - l.height, f.rect.width, l.height * 1.3]
                        } else {
                            [f.rect.x + ext_l.min(0.0), y - l.height * 0.85, ext_r.max(f.rect.width) - ext_l.min(0.0), l.height * 1.15]
                        }),
                        // Only text the user wrote can be tightened; the table of
                        // contents is set by the program.
                        fix: if line_over && !generated(pi) { "fit_line" } else { "none" }.into(),
                        size: line_over.then_some(over_pt),
                        head: None,
                    });
                }
                last_body = Some((pid, style));
            }
        }
        if let Some((pid, style)) = last_body {
            if heading_depth(&style).is_some() && p.page_index + 1 < pages.len() {
                let pi = infos.get(&pid).map(|i| i.part).unwrap_or(0);
                out.push(DiagItem {
                    id: format!("HEADING_AT_BOTTOM:{pid}"),
                    code: "HEADING_AT_BOTTOM".into(),
                    severity: "warning".into(),
                    page: p.page_index,
                    title: "כותרת בתחתית העמוד".into(),
                    message: "הכותרת נשארה לבד בתחתית העמוד, בלי שורת טקסט אחריה.".into(),
                    suggestion: "אפשר להתחיל עמוד חדש לפני הכותרת.".into(),
                    anchor: Some(pid.to_string()),
                    anchor_hash: infos.get(&pid).map(|i| text_hash(&i.node.text)),
                    part_id: part_id(pi),
                    part_name: part_name(pi),
                    status: "open".into(),
                    waiver_reason: None,
                    waiver_scope: None,
                    mark: None,
                    size: None,
                    head: None,
                    fix: "page_break".into(),
                });
            }
        }
    }

    // 3. Characters no font in the chain can draw. The text does not depend
    // on the pages, so a trial layout takes the answer of the layout it
    // starts from.
    match glyphs_from {
        Some(base) => out.extend(base.iter().filter(|d| d.code == "FONT_GLYPH_MISSING").cloned()),
        None => missing_glyphs(&mut out, pages, doc, engine, &infos, &part_id, &part_name),
    }
    let _ = (page_part, meta);
    out.sort_by(|a, b| a.page.cmp(&b.page).then(a.id.cmp(&b.id)));
    out
}

/// Adds a problem for every paragraph with characters that neither its font
/// nor the fallback fonts can draw. Each font is read once, and each
/// character is looked up once per font, however often the book uses it.
fn missing_glyphs(
    out: &mut Vec<DiagItem>,
    pages: &[PageLayoutBox],
    doc: &DocumentRoot,
    engine: &TypesettingEngine,
    infos: &HashMap<NodeId, ParInfo>,
    part_id: &dyn Fn(usize) -> Option<String>,
    part_name: &dyn Fn(usize) -> String,
) {
    const FALLBACKS: [&str; 2] = ["Noto Serif Hebrew", "David Libre"];
    // Invisible format characters (zero-width space, joiners, marks of
    // direction) are never drawn, so a font need not have them.
    let drawable = |c: &char| {
        !c.is_whitespace()
            && !c.is_control()
            && !matches!(c, '\u{200B}'..='\u{200F}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}' | '\u{202A}'..='\u{202E}')
    };
    let family_of = |info: &ParInfo| {
        doc.paragraph_styles
            .iter()
            .find(|s| s.id == info.node.style_id)
            .map_or("Frank Ruhl Libre", |s| s.font_family.as_str())
    };
    // The characters each font family is asked for.
    let mut used: HashMap<&str, HashSet<char>> = HashMap::new();
    for info in infos.values() {
        used.entry(family_of(info)).or_default().extend(info.node.text.chars().filter(drawable));
    }
    let fonts: Vec<(&str, std::sync::Arc<tok_typeset::font::FontData>)> = used
        .keys()
        .copied()
        .chain(FALLBACKS)
        .filter_map(|f| Some((f, engine.font_manager.get_font(f)?)))
        .collect();
    let faces: HashMap<&str, ttf_parser::Face> = fonts
        .iter()
        .filter_map(|(f, d)| Some((*f, ttf_parser::Face::parse(&d.raw_bytes, 0).ok()?)))
        .collect();
    let has = |f: &str, c: char| faces.get(f).is_some_and(|face| face.glyph_index(c).is_some());
    // The characters no font in a family's chain draws, by family.
    let lacking: HashMap<&str, HashSet<char>> = used
        .iter()
        .map(|(f, chars)| {
            let lack: HashSet<char> = chars.iter().copied().filter(|&c| !has(f, c) && !FALLBACKS.iter().any(|g| has(g, c))).collect();
            (*f, lack)
        })
        .filter(|(_, lack)| !lack.is_empty())
        .collect();
    if lacking.is_empty() {
        return;
    }
    let page_of = first_page_by_par(pages);
    for (pid, info) in infos {
        let Some(lack) = lacking.get(family_of(info)) else { continue };
        let mut missing: Vec<char> = Vec::new();
        for c in info.node.text.chars().filter(|c| lack.contains(c)) {
            if !missing.contains(&c) {
                missing.push(c);
            }
        }
        if !missing.is_empty() {
            let page = page_of.get(&pid.to_string()).copied().unwrap_or(0);
            let list: String = missing.iter().take(6).collect();
            out.push(DiagItem {
                id: format!("FONT_GLYPH_MISSING:{pid}"),
                code: "FONT_GLYPH_MISSING".into(),
                severity: "error".into(),
                page,
                title: "תו שאין בגופן".into(),
                message: format!("הגופן לא כולל את התווים: {list}"),
                suggestion: "החלף גופן, או השתמש בגופן אחר לתו הזה.".into(),
                anchor: Some(pid.to_string()),
                anchor_hash: Some(text_hash(&info.node.text)),
                part_id: part_id(info.part),
                part_name: part_name(info.part),
                status: "open".into(),
                waiver_reason: None,
                waiver_scope: None,
                mark: None,
                size: None,
                head: None,
                fix: "none".into(),
            });
        }
    }
}

fn apply_waivers(diags: &mut [DiagItem], meta: &UiMeta, doc: &DocumentRoot) {
    let hash_of: HashMap<String, u64> = doc
        .sections
        .iter()
        .flat_map(|s| s.flows.iter())
        .flat_map(|f| f.paragraphs.iter())
        .map(|p| (p.id.to_string(), text_hash(&p.text)))
        .collect();
    for d in diags.iter_mut() {
        for w in &meta.waivers {
            if w.code != d.code {
                continue;
            }
            let hit = match w.scope.as_str() {
                "book" => true,
                "part" => w.part_id.is_some() && w.part_id == d.part_id,
                _ => w.anchor_paragraph.is_some() && w.anchor_paragraph == d.anchor,
            };
            if !hit {
                continue;
            }
            // A waiver on a page is tied to the text it was given for.
            let stale = w.scope == "page"
                && match (&w.anchor_paragraph, w.anchor_hash) {
                    (Some(a), Some(h)) => hash_of.get(a).is_some_and(|cur| *cur != h),
                    _ => false,
                };
            d.waiver_reason = Some(w.reason.clone());
            d.waiver_scope = Some(w.scope.clone());
            d.status = if stale { "recheck" } else { "waived" }.into();
            break;
        }
    }
}

pub fn count_flow_type(doc: &DocumentRoot, t: FlowType) -> usize {
    doc.sections.iter().flat_map(|s| s.flows.iter()).filter(|f| f.flow_type == t).count()
}

// ------------------------------------------------------------ local fitting

/// One step of paragraph tightness, in em of letter spacing; word spaces
/// change ten times as much (see the engine's `tracking_em`).
pub const TIGHT_STEP: f32 = 0.004;
/// Share of a paragraph's space before and after taken away per step of
/// [`UiMeta::par_space`]; at most `SPACE_MAX` steps.
pub const SPACE_STEP: f32 = 0.25;
pub const SPACE_MAX: i8 = 3;
/// Furthest a paragraph may be tightened or loosened, in steps.
pub const TIGHT_MAX: i8 = 5;

/// The document as the engine sees it, to measure single paragraphs.
pub(crate) fn prepared(root: &DocumentRoot, meta: &UiMeta) -> DocumentRoot {
    let mut doc = root.clone();
    prepare(&mut doc, meta);
    let _ = prepare_footnotes(&mut doc, meta, None);
    doc
}

/// Whether the paragraph is the first of the headings a chapter heading
/// takes along to its new page (`lead_chapters`).
fn leads_chapter(root: &DocumentRoot, d: &Design, par: &ParagraphNode) -> bool {
    let Some(pars) = root.sections.iter().filter_map(|s| s.main_flow()).map(|f| &f.paragraphs).find(|ps| ps.iter().any(|p| p.id == par.id)) else {
        return false;
    };
    let Some(j) = pars.iter().position(|p| p.id == par.id) else { return false };
    (j + 1..pars.len().min(j + 1 + MAX_CHAPTER_LEAD))
        .find(|&i| d.opens_chapter(&pars[i].style_id))
        .is_some_and(|i| chapter_lead_start(pars, i, d) == j)
}

fn find_par<'a>(doc: &'a DocumentRoot, id: &str) -> Option<&'a ParagraphNode> {
    doc.sections
        .iter()
        .flat_map(|s| s.flows.iter())
        .flat_map(|f| f.paragraphs.iter())
        .find(|p| p.id.to_string() == id)
}

/// Width of the column a paragraph is set in.
fn par_width(lay: &Layout, id: &str) -> Option<f32> {
    lay.pages.iter().flat_map(|p| p.frames.iter()).find_map(|f| {
        f.lines
            .iter()
            .any(|l| l.paragraph_id.is_some_and(|p| p.to_string() == id))
            .then_some(f.rect.width)
    })
}

/// Lines the paragraph takes at `width` with tightness `k`.
fn par_lines(engine: &TypesettingEngine, doc: &DocumentRoot, id: &str, width: f32, k: i8) -> Option<usize> {
    let mut p = find_par(doc, id)?.clone();
    p.style_patches.retain(|sp| sp.tracking_em.is_none());
    if k != 0 {
        p.style_patches.push(StylePatch { tracking_em: Some(f32::from(k) * TIGHT_STEP), ..Default::default() });
    }
    let style = p.effective_style(&doc.paragraph_styles);
    let family = engine.font_manager.face_for(&style.font_family, style.font_weight);
    let lines = engine.typeset_paragraph_shaped_with_style(
        &p,
        Some(&style),
        &family,
        &tok_typeset::knuth_plass::MeasureProfile::uniform(width),
        style.font_size_pt,
        style.line_height_pt,
    );
    Some(lines.len())
}

/// The smallest change of tightness, in the direction of `dir`, that makes
/// the paragraph one line shorter (`dir` < 0) or longer (`dir` > 0).
fn fit_level_in(engine: &TypesettingEngine, doc: &DocumentRoot, meta: &UiMeta, width: f32, id: &str, dir: i8) -> Option<i8> {
    let cur = meta.par_tight.get(id).copied().unwrap_or(0);
    let base = par_lines(engine, doc, id, width, cur)?;
    let mut k = cur;
    loop {
        k += dir.signum();
        if k.abs() > TIGHT_MAX {
            return None;
        }
        let n = par_lines(engine, doc, id, width, k)?;
        if (dir < 0 && n < base) || (dir > 0 && n > base) {
            return Some(k);
        }
    }
}

/// Tightness level that takes one line out of (or adds one to) a paragraph.
pub fn fit_level(root: &DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine, lay: &Layout, id: &str, dir: i8) -> Result<i8, String> {
    if dir < 0 && find_par(root, id).is_some_and(|p| heading_depth(&p.style_id).is_some()) {
        return Err("אי אפשר לצמצם כותרת.".into());
    }
    let width = par_width(lay, id).ok_or("הפסקה לא נמצאה בעימוד.")?;
    let doc = prepared(root, meta);
    fit_level_in(engine, &doc, meta, width, id, dir).ok_or_else(|| {
        if dir < 0 {
            "אי אפשר להוריד שורה מהפסקה הזאת בלי לצופף אותה יותר מדי.".to_string()
        } else {
            "אי אפשר להוסיף שורה לפסקה הזאת בלי לרווח אותה יותר מדי.".to_string()
        }
    })
}

/// One change the column fixer made to a paragraph.
#[derive(Clone)]
pub struct FitChange {
    pub id: String,
    /// New tightness, or with `space` the new cut of the space around it.
    pub level: i8,
    /// The space before and after the paragraph was cut, on its page only.
    pub space: bool,
}

pub struct BalanceFix {
    pub changes: Vec<FitChange>,
    /// Difference left between the column bottoms, in points.
    pub remaining: f32,
    /// The section end (its closing paragraph) whose end ornament is left
    /// out, when it stood alone on a page and could not be brought back.
    pub drop_orn: Option<String>,
    /// The page (by its first paragraph) whose column bottoms are evened
    /// out by spreading its lines, as "fill with space" does.
    pub fill: Option<String>,
}

/// Largest difference between column bottoms on a page, in points.
fn page_delta(lay: &Layout, page: usize) -> f32 {
    use std::collections::BTreeMap;
    let Some(p) = lay.pages.get(page) else { return 0.0 };
    let mut groups: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    for f in &p.frames {
        if let (Some(pos), Some(l)) = (f.frame_id.find("_col_"), f.lines.last()) {
            groups.entry(f.frame_id[..pos].to_string()).or_default().push(f.rect.y + l.baseline_y);
        }
    }
    groups
        .values()
        .filter(|v| v.len() > 1)
        .map(|v| v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min))
        .fold(0.0, f32::max)
}

const LONE_LINE: &str = "COLUMN_WIDOW_ORPHAN_RELAXED";
/// The last page of a section with only a few lines (see `diagnose`).
const SHORT_END: &str = "SHORT_LAST_PAGE";
/// A closing page whose longest column has at most this many lines of text
/// is short (four lines in a column already read as a page of text).
const SHORT_END_LINES: usize = 3;

/// Open problems other than the one being fixed (`code` on `page`).
fn other_problems(lay: &Layout, page: usize, code: &str) -> usize {
    lay.diags
        .iter()
        .filter(|d| d.status != "waived" && (d.severity == "error" || d.severity == "warning" || d.code == LONE_LINE))
        .filter(|d| !(d.page == page && d.code == code))
        .count()
}

/// Open problems on pages other than `page`.
fn problems_off_page(lay: &Layout, page: usize) -> usize {
    lay.diags
        .iter()
        .filter(|d| d.status != "waived" && (d.severity == "error" || d.severity == "warning" || d.code == LONE_LINE))
        .filter(|d| d.page != page)
        .count()
}

/// The gap left between the column bottoms of a page, in points.
pub fn page_gap(lay: &Layout, page: usize) -> f32 {
    page_delta(lay, page)
}

/// Up to this gap, spreading the short column's paragraph gaps closes it
/// without showing; a larger one spreads its lines apart.
const QUIET_SPREAD: f32 = 6.0;

/// How uneven a page's columns are: what is left after spreading, plus the
/// spreading beyond what passes unseen. Real lines moved beat spread lines.
fn balance_score(lay: &Layout, page: usize) -> f32 {
    let raw = lay.raw_gap.get(page).copied().unwrap_or(0.0);
    page_delta(lay, page) + (raw - QUIET_SPREAD).max(0.0) * 0.5
}

/// How far a page is from fixed (0 = fixed). For uneven columns, the gap
/// between their bottoms. For a lone line, 100 while it is there, plus the
/// lines left on the page when it is the last one (fewer is better: it can
/// disappear altogether).
fn page_score(lay: &Layout, page: usize, lone: bool, end_of: Option<&str>) -> f32 {
    if !lone {
        return balance_score(lay, page);
    }
    // The last page before a forced break (end of a part or chapter): fewer
    // lines left on it is better, and none at all (its lines pulled back onto
    // the page before) is best. `end_of` is the paragraph that ends it.
    let page = match end_of {
        Some(par) => match last_page_of_par(lay, par) {
            Some(lp) if lp < page => return 0.0,
            Some(lp) => lp,
            None => return 0.0,
        },
        None => page,
    };
    let Some(p) = lay.pages.get(page) else { return 0.0 };
    let present = lay.diags.iter().any(|d| d.page == page && d.code == LONE_LINE && d.status != "waived");
    let last = end_of.is_some() || page + 1 == lay.pages.len();
    let lines: usize = if last { col_lines(p) } else { 0 };
    // Once the line is no longer alone, the columns must still end together.
    if present { 100.0 + lines as f32 } else { balance_score(lay, page) }
}

/// Lines in the columns of a page.
/// A page whose columns hold only the section's end ornament, no text.
fn orn_alone(p: &PageLayoutBox) -> bool {
    let mut lines = p.frames.iter().filter(|f| f.frame_id.contains("_col_")).flat_map(|f| f.lines.iter()).peekable();
    lines.peek().is_some() && lines.all(|l| l.glyphs.is_empty())
}

/// The last paragraph with text on a page.
fn last_text_par(p: &PageLayoutBox) -> Option<String> {
    p.frames.iter().filter(|f| f.frame_id.contains("_col_")).flat_map(|f| f.lines.iter()).filter(|l| !l.glyphs.is_empty()).filter_map(|l| l.paragraph_id).last().map(|i| i.to_string())
}

fn col_lines(p: &PageLayoutBox) -> usize {
    p.frames.iter().filter(|f| f.frame_id.contains("_col_")).map(|f| f.lines.len()).sum()
}

/// Lays out each setting side by side on all cores.
fn layouts_of(root: &DocumentRoot, engine: &TypesettingEngine, base: &Layout, metas: &[UiMeta]) -> Vec<Layout> {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
    let mut out = Vec::with_capacity(metas.len());
    for chunk in metas.chunks(cores) {
        out.extend(std::thread::scope(|sc| {
            let hs: Vec<_> = chunk.iter().map(|m| sc.spawn(move || trial_layout(root, m, engine, base))).collect();
            hs.into_iter().map(|h| h.join().expect("layout")).collect::<Vec<_>>()
        }));
    }
    out
}

/// A few lines left alone on the last page before a forced break (a chapter
/// that starts on a new page): pulls them back onto the pages before it by
/// tightening several paragraphs there together, since one line freed is
/// seldom enough (the lines may bring a footnote with them). Then gives back
/// every change that turns out not to be needed.
#[allow(clippy::too_many_arguments)]
/// Takes back onto the pages before it the few lines left on the last page
/// of a section (`page`, ended by `end_par`), so that the page goes away.
/// Paragraphs on the pages before are tightened a little, one at a time and
/// cheapest first (those whose last line is short lose a line with the least
/// tightening); a paragraph whose tightening brings a new problem anywhere
/// (a line into the gutter, uneven columns) is passed over.
fn pull_back_short_end(
    root: &DocumentRoot,
    meta: &UiMeta,
    engine: &TypesettingEngine,
    lay: &Layout,
    page: usize,
    end_par: &str,
    deadline: std::time::Instant,
) -> Option<BalanceFix> {
    const PAGES_BACK: usize = 5;
    const MAX_CANDS: usize = 30;
    let key = |d: &DiagItem| format!("{}|{}", d.code, d.anchor.as_deref().unwrap_or(""));
    // A line left alone at the top or bottom of a column is a smaller fault
    // than a page all but empty, and may come with taking the lines back.
    let open = |d: &&DiagItem| d.status != "waived" && (d.severity == "error" || d.severity == "warning") && d.code != SHORT_END;
    let before: HashSet<String> = lay.diags.iter().filter(open).map(key).collect();
    let clean = |l: &Layout| l.pages.len() <= lay.pages.len() && !l.diags.iter().filter(open).any(|d| !before.contains(&key(d)));
    // The text ends before the page, and its end ornament with it.
    let gone = |l: &Layout| last_page_of_par(l, end_par).is_some_and(|lp| lp < page && !l.pages.get(lp + 1).is_some_and(orn_alone));
    let doc = prepared(root, meta);
    let mut cands: Vec<(String, f32, i8)> = Vec::new();
    for p in lay.pages.iter().take(page).skip(page.saturating_sub(PAGES_BACK)) {
        for f in p.frames.iter().filter(|f| f.frame_id.contains("_col_")) {
            for ln in &f.lines {
                let Some(pid) = ln.paragraph_id else { continue };
                let id = pid.to_string();
                let (a, b) = ln.horizontal_extent();
                let fill = if b > a { (b - a) / f.rect.width.max(1.0) } else { 0.0 };
                if let Some(c) = cands.iter_mut().find(|c| c.0 == id) {
                    c.1 = fill;
                } else {
                    cands.push((id, fill, 0));
                }
            }
        }
    }
    // Already tightened as far as it goes, or a heading: not a candidate.
    cands.retain(|c| find_par(root, &c.0).is_some_and(|p| heading_depth(&p.style_id).is_none()));
    for c in cands.iter_mut() {
        let Some(width) = par_width(lay, &c.0) else { continue };
        c.2 = fit_level_in(engine, &doc, meta, width, &c.0, -1).unwrap_or(0);
    }
    cands.retain(|c| c.2 != 0);
    cands.sort_by(|a, b| a.1.total_cmp(&b.1));
    cands.truncate(MAX_CANDS);
    let mut m = meta.clone();
    let mut kept: Vec<usize> = Vec::new();
    let mut done = false;
    for (i, c) in cands.iter().enumerate() {
        if std::time::Instant::now() > deadline {
            return None;
        }
        let prev = m.par_tight.get(&c.0).copied();
        m.par_tight.insert(c.0.clone(), c.2);
        let l = trial_layout(root, &m, engine, lay);
        if !clean(&l) {
            match prev {
                Some(v) => m.par_tight.insert(c.0.clone(), v),
                None => m.par_tight.remove(&c.0),
            };
            continue;
        }
        kept.push(i);
        if gone(&l) {
            done = true;
            break;
        }
    }
    // Not enough from tightening alone: the space between paragraphs is
    // made smaller too, a quarter at a time and the same on whole pages
    // (the pages nearest the end first), so the pages still look even.
    let mut spaced: Vec<(String, i8)> = Vec::new();
    if !done {
        let is_body = |id: &str| find_par(root, id).is_some_and(|p| heading_depth(&p.style_id).is_none() && !p.text.trim().is_empty());
        'outer: for level in 1..=2i8 {
            for k in 1..=PAGES_BACK.min(page) {
                if std::time::Instant::now() > deadline {
                    return None;
                }
                let mut ids: Vec<String> = Vec::new();
                for p in lay.pages.iter().take(page + 1).skip(page - k) {
                    for id in page_pars(p) {
                        let id = id.to_string();
                        if !ids.contains(&id) && is_body(&id) {
                            ids.push(id);
                        }
                    }
                }
                let mut m2 = m.clone();
                let mut set = Vec::new();
                for id in ids {
                    if meta.par_space.get(&id).copied().unwrap_or(0) > -level {
                        m2.par_space.insert(id.clone(), -level);
                        set.push((id, -level));
                    }
                }
                if set.is_empty() {
                    continue;
                }
                let l = trial_layout(root, &m2, engine, lay);
                if gone(&l) && clean(&l) {
                    m = m2;
                    spaced = set;
                    done = true;
                    break 'outer;
                }
            }
        }
    }
    if !done {
        return None;
    }
    // Give back the changes that are not needed, one at a time.
    for &i in kept.clone().iter() {
        if std::time::Instant::now() > deadline {
            break;
        }
        let c = &cands[i];
        let mut m2 = m.clone();
        match meta.par_tight.get(&c.0) {
            Some(v) => m2.par_tight.insert(c.0.clone(), *v),
            None => m2.par_tight.remove(&c.0),
        };
        let l = trial_layout(root, &m2, engine, lay);
        if gone(&l) && clean(&l) {
            m = m2;
            kept.retain(|&k| k != i);
        }
    }
    let changes = kept
        .iter()
        .map(|&i| FitChange {
            id: cands[i].0.clone(),
            level: cands[i].2,
            space: false,
        })
        .chain(spaced.into_iter().map(|(id, level)| FitChange {
            id,
            level,
            space: true,
        }))
        .collect();
    Some(BalanceFix { changes, remaining: 0.0, drop_orn: None, fill: None })
}

fn empty_flow_end(
    root: &DocumentRoot,
    meta: &UiMeta,
    engine: &TypesettingEngine,
    lay: &Layout,
    page: usize,
    end_par: &str,
    base_off: usize,
    deadline: std::time::Instant,
) -> Option<BalanceFix> {
    let gone = |l: &Layout| last_page_of_par(l, end_par).is_some_and(|lp| lp < page) && l.pages.len() <= lay.pages.len() && problems_off_page(l, page) <= base_off;
    // Paragraphs on the two pages before, cheapest first: those whose last
    // line is short lose a line with the least tightening.
    let from = page.saturating_sub(2);
    let doc = prepared(root, meta);
    let mut cands: Vec<(String, f32, i8)> = Vec::new();
    for p in lay.pages.iter().take(page).skip(from) {
        for f in p.frames.iter().filter(|f| f.frame_id.contains("_col_")) {
            for ln in &f.lines {
                let Some(pid) = ln.paragraph_id else { continue };
                let id = pid.to_string();
                let (a, b) = ln.horizontal_extent();
                let fill = if b > a { (b - a) / f.rect.width.max(1.0) } else { 0.0 };
                if let Some(c) = cands.iter_mut().find(|c| c.0 == id) {
                    c.1 = fill;
                } else {
                    cands.push((id, fill, 0));
                }
            }
        }
    }
    cands.retain(|c| find_par(root, &c.0).is_some_and(|p| heading_depth(&p.style_id).is_none()));
    for c in cands.iter_mut() {
        let Some(width) = par_width(lay, &c.0) else { continue };
        c.2 = fit_level_in(engine, &doc, meta, width, &c.0, -1).unwrap_or(0);
    }
    cands.retain(|c| c.2 != 0);
    cands.sort_by(|a, b| a.1.total_cmp(&b.1));
    cands.truncate(10);
    if cands.is_empty() {
        return None;
    }
    // The fewest paragraphs (cheapest first) that empty the page.
    let with = |n: usize, skip: Option<usize>| {
        let mut m = meta.clone();
        for (i, c) in cands.iter().take(n).enumerate() {
            if Some(i) != skip {
                m.par_tight.insert(c.0.clone(), c.2);
            }
        }
        m
    };
    let tries: Vec<UiMeta> = (2..=cands.len()).map(|n| with(n, None)).collect();
    if std::time::Instant::now() > deadline {
        return None;
    }
    let lays = layouts_of(root, engine, lay, &tries);
    let n = (2..=cands.len()).zip(lays.iter()).find(|(_, l)| gone(l)).map(|(n, _)| n)?;
    // Give back the changes that are not needed, one at a time.
    let mut keep: Vec<bool> = vec![true; n];
    for i in 0..n {
        if std::time::Instant::now() > deadline {
            break;
        }
        let mut m = meta.clone();
        for (j, c) in cands.iter().take(n).enumerate() {
            if keep[j] && j != i {
                m.par_tight.insert(c.0.clone(), c.2);
            }
        }
        if gone(&trial_layout(root, &m, engine, lay)) {
            keep[i] = false;
        }
    }
    let changes = cands
        .iter()
        .take(n)
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(c, _)| FitChange {
            id: c.0.clone(),
            level: c.2,
            space: false,
        })
        .collect();
    Some(BalanceFix { changes, remaining: 0.0, drop_orn: None, fill: None })
}

/// The page with the last line of a paragraph.
fn last_page_of_par(lay: &Layout, par: &str) -> Option<usize> {
    (0..lay.pages.len()).rev().find(|&i| {
        lay.pages[i].frames.iter().filter(|f| f.frame_id.contains("_col_")).any(|f| f.lines.iter().any(|l| l.paragraph_id.is_some_and(|p| p.to_string() == par)))
    })
}

/// The paragraph that ends a page, when the next text can only start on a
/// new page: the book or a part ends there, or the next paragraph starts a
/// new page (a chapter heading, a page break).
fn page_ends_flow(root: &DocumentRoot, meta: &UiMeta, lay: &Layout, page: usize) -> Option<String> {
    ends_flow(root, meta, &lay.pages, &lay.page_part, page)
}
fn ends_flow(root: &DocumentRoot, meta: &UiMeta, pages: &[PageLayoutBox], page_part: &[String], page: usize) -> Option<String> {
    let p = pages.get(page)?;
    // The last line of text: the section's end ornament, on a line of its
    // own after it, is a paragraph made anew in each layout.
    let last = p.frames.iter().filter(|f| f.frame_id.contains("_col_")).flat_map(|f| f.lines.iter()).filter(|l| !l.glyphs.is_empty()).filter_map(|l| l.paragraph_id).last()?;
    let last = last.to_string();
    let Some(next) = pages.get(page + 1) else { return Some(last) };
    if page_part.get(page + 1) != page_part.get(page) {
        return Some(last);
    }
    let first = next.frames.iter().filter(|f| f.frame_id.contains("_col_")).flat_map(|f| f.lines.iter()).find_map(|l| l.paragraph_id)?;
    let par = find_par(root, &first.to_string())?;
    let forced = (meta.design.chapter_new_page && (meta.design.opens_chapter(&par.style_id) || leads_chapter(root, &meta.design, par)))
        || par.overrides.as_ref().is_some_and(|o| o.page_break_mode != PageBreakMode::Auto);
    forced.then_some(last)
}

/// Makes a page's columns end together by tightening or loosening a few
/// paragraphs on it (up to three), each by the least amount that changes its
/// line count. Each round keeps the change that narrows the gap most without
/// new problems or new pages. Paragraphs whose last line is short are tried
/// for tightening first, nearly full ones for loosening.
pub fn solve_balance(root: &DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine, lay: &Layout, page: usize, deadline: std::time::Instant) -> Option<BalanceFix> {
    let open = |code: &str| lay.diags.iter().any(|d| d.page == page && d.code == code && d.status != "waived");
    // A lone line is fixed first, even where the columns are also uneven;
    // when it cannot be, the columns are evened out at least.
    if open(LONE_LINE) && open("COLUMN_BALANCE_DELTA_EXCEEDED") && !open(SHORT_END) {
        if let Some(fix) = solve_page(root, meta, engine, lay, page, deadline, true).filter(|f| f.remaining < 100.0) {
            return Some(fix);
        }
        return solve_page(root, meta, engine, lay, page, deadline, false);
    }
    solve_page(root, meta, engine, lay, page, deadline, open(LONE_LINE))
}

/// Spreads the lines of a page whose lone line was taken away but whose
/// columns now end unevenly (`changes` in `m`), as "fill with space" does.
/// Only when this evens the columns with no new problem elsewhere.
fn fill_after(root: &DocumentRoot, m: &UiMeta, engine: &TypesettingEngine, lay: &Layout, page: usize, changes: Vec<FitChange>, base_off: usize) -> Option<BalanceFix> {
    let l = trial_layout(root, m, engine, lay);
    let anchor = l.page_first_par.get(page).cloned().flatten()?;
    let mut m2 = m.clone();
    if !m2.page_fill.contains(&anchor) {
        m2.page_fill.push(anchor.clone());
    }
    let l2 = trial_layout(root, &m2, engine, lay);
    let lone = l2.diags.iter().any(|d| d.page == page && d.code == LONE_LINE && d.status != "waived");
    let even = page_delta(&l2, page) <= GAP_TOLERANCE;
    (!lone && even && l2.pages.len() <= lay.pages.len() && problems_off_page(&l2, page) <= base_off)
        .then_some(BalanceFix { changes, remaining: 0.0, drop_orn: None, fill: Some(anchor) })
}

fn solve_page(root: &DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine, lay: &Layout, page: usize, deadline: std::time::Instant, lone: bool) -> Option<BalanceFix> {
    const ROUNDS: usize = 5;
    const TRIALS: usize = 12;
    lay.pages.get(page)?;
    // A short last page of a section: its lines go back onto the pages before.
    if lay.diags.iter().any(|d| d.page == page && d.code == SHORT_END && d.status != "waived") {
        // Only the end ornament on the page: it goes back with a little
        // tightening, or else is left out at this section end only.
        if orn_alone(&lay.pages[page]) {
            let par = last_text_par(lay.pages.get(page.checked_sub(1)?)?)?;
            return pull_back_short_end(root, meta, engine, lay, page, &par, deadline).or(Some(BalanceFix { changes: Vec::new(), remaining: 0.0, drop_orn: Some(par), fill: None }));
        }
        let par = page_ends_flow(root, meta, lay, page)?;
        return pull_back_short_end(root, meta, engine, lay, page, &par, deadline);
    }
    // A lone line is fixed from this page and the one before it.
    // Lines can also come from the page before: loosening a paragraph there
    // pushes a line onto this page, tightening one pulls a line back.
    let first_page = page.saturating_sub(1);
    let closing_page = lay.pages[page].diagnostics.iter().any(|d| d.code == tok_typeset::column_flow::COLUMN_CLOSING);
    let has_short = |l: &Layout| l.diags.iter().any(|d| d.page == page && d.code == SHORT_END && d.status != "waived");
    let mut chained = false;
    let code = if lone { LONE_LINE } else { "COLUMN_BALANCE_DELTA_EXCEEDED" };
    let base_problems = other_problems(lay, page, code);
    let base_off = problems_off_page(lay, page);
    // Best state so far that is clean apart from what is left of the problem.
    let mut best_valid: Option<(Vec<FitChange>, f32, f32)> = None;
    let mut cur_meta = meta.clone();
    let mut cur_lay: Option<Layout> = None;
    // A lone line on the last page of a part may go away with the page.
    let end_par = if lone { page_ends_flow(root, meta, lay, page) } else { None };
    let end_of = end_par.as_deref();
    let mut delta = page_score(lay, page, lone, end_of);
    // The page has no problem left when the score is this low.
    let mut changes: Vec<FitChange> = Vec::new();
    let mut lone_gone: Option<(Vec<FitChange>, UiMeta)> = None;
    for _ in 0..ROUNDS {
        if delta <= GAP_TOLERANCE {
            break;
        }
        let l = cur_lay.as_ref().unwrap_or(lay);
        // Each paragraph with a line on this page, with how full its last line is.
        let mut order: Vec<NodeId> = Vec::new();
        let mut fill_of: HashMap<NodeId, f32> = HashMap::new();
        let mut on_page: HashSet<NodeId> = HashSet::new();
        for (pi, p) in l.pages.iter().enumerate().skip(first_page).take(page - first_page + 2) {
            for f in p.frames.iter().filter(|f| f.frame_id.contains("_col_")) {
                for ln in &f.lines {
                    let Some(pid) = ln.paragraph_id else { continue };
                    if pi >= first_page && pi <= page {
                        on_page.insert(pid);
                    }
                    if !order.contains(&pid) {
                        order.push(pid);
                    }
                    let (a, b) = ln
                        .glyphs
                        .iter()
                        .filter(|g| g.character != Some(' '))
                        .fold((f32::MAX, f32::MIN), |(a, b), g| (a.min(g.x), b.max(g.x + g.width)));
                    fill_of.insert(pid, if b > a { (b - a) / f.rect.width.max(1.0) } else { 0.0 });
                }
            }
        }
        let is_head = |id: &str| find_par(root, id).is_some_and(|p| heading_depth(&p.style_id).is_some());
        let cands: Vec<(String, f32)> = order
            .iter()
            .filter(|id| on_page.contains(id))
            .map(|id| (id.to_string(), fill_of.get(id).copied().unwrap_or(0.5)))
            .filter(|(id, _)| !is_head(id))
            .collect();
        // Headings on the page whose space around them can still be cut.
        // Where the text ends on the page, any paragraph's: the columns may
        // hold the same lines with a space between paragraphs in one only.
        let heads: Vec<String> = order
            .iter()
            .filter(|id| on_page.contains(id))
            .map(|id| id.to_string())
            .filter(|id| (is_head(id) || closing_page) && cur_meta.par_space.get(id).copied().unwrap_or(0) > -SPACE_MAX)
            .collect();
        let mut tighten = cands.clone();
        tighten.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut loosen = cands;
        loosen.sort_by(|a, b| b.1.total_cmp(&a.1));
        // (paragraph, direction, cut the space around it instead)
        let mut trials: Vec<(String, i8, bool)> = Vec::new();
        for i in 0..tighten.len() {
            trials.push((tighten[i].0.clone(), -1, false));
            trials.push((loosen[i].0.clone(), 1, false));
        }
        // The space around headings is tried early: on a page of short
        // paragraphs and headings it is often the only thing that can give.
        let at = trials.len().min(4);
        for (k, id) in heads.iter().enumerate() {
            trials.insert(at + k, (id.clone(), -1, true));
        }
        let max_trials = TRIALS + heads.len();
        let doc = prepared(root, &cur_meta);
        // The candidate settings, then their layouts, side by side on all cores.
        let mut runs: Vec<(String, i8, bool, UiMeta)> = Vec::new();
        for (id, dir, space) in trials {
            if runs.len() >= max_trials {
                break;
            }
            let mut m2 = cur_meta.clone();
            let level = if space {
                let level = cur_meta.par_space.get(&id).copied().unwrap_or(0) - 1;
                m2.par_space.insert(id.clone(), level);
                level
            } else {
                let Some(width) = par_width(l, &id) else { continue };
                let Some(level) = fit_level_in(engine, &doc, &cur_meta, width, &id, dir) else { continue };
                m2.par_tight.insert(id.clone(), level);
                level
            };
            runs.push((id, level, space, m2));
        }
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
        let mut results: Vec<Option<Layout>> = Vec::with_capacity(runs.len());
        for chunk in runs.chunks(cores) {
            if std::time::Instant::now() > deadline {
                break;
            }
            let lays: Vec<Layout> = std::thread::scope(|sc| {
                let hs: Vec<_> = chunk.iter().map(|r| sc.spawn(|| trial_layout(root, &r.3, engine, lay))).collect();
                hs.into_iter().map(|h| h.join().expect("layout")).collect()
            });
            results.extend(lays.into_iter().map(Some));
        }
        let mut best: Option<(f32, String, i8, bool, Layout, bool)> = None;
        for ((id, level, space, m2), lay2) in runs.into_iter().zip(results) {
            let Some(lay2) = lay2 else { continue };
            if lay2.pages.len() > lay.pages.len() || problems_off_page(&lay2, page) > base_off {
                continue;
            }
            // The text ends on this page, and the change took lines back onto
            // the page before, leaving only a few here: go on and take back
            // the rest, so the page goes away.
            if closing_page && !chained && has_short(&lay2) && !has_short(lay) {
                chained = true;
                if let Some(par) = page_ends_flow(root, &m2, &lay2, page) {
                    if let Some(f) = pull_back_short_end(root, &m2, engine, &lay2, page, &par, deadline) {
                        changes.retain(|c| !(c.id == id && c.space == space));
                        changes.push(FitChange { id, level, space });
                        changes.extend(f.changes);
                        return Some(BalanceFix { changes, remaining: 0.0, drop_orn: None, fill: None });
                    }
                }
            }
            let d2 = page_score(&lay2, page, lone, end_of);
            // A state with no new problem on the page beats a better score
            // that brings one (that could not be offered).
            let ok = other_problems(&lay2, page, code) <= base_problems;
            if d2 + 0.1 < delta && best.as_ref().is_none_or(|b| (ok && !b.5) || (ok == b.5 && d2 < b.0)) {
                best = Some((d2, id, level, space, lay2, ok));
            }
        }
        let Some((d2, id, level, space, lay2, _)) = best else { break };
        if space {
            cur_meta.par_space.insert(id.clone(), level);
        } else {
            cur_meta.par_tight.insert(id.clone(), level);
        }
        changes.retain(|c| !(c.id == id && c.space == space));
        changes.push(FitChange { id, level, space });
        delta = d2;
        // The lone line is gone, though the columns may now end unevenly.
        if lone && d2 < 100.0 && lone_gone.is_none() {
            lone_gone = Some((changes.clone(), cur_meta.clone()));
        }
        // On the way, the page itself may get worse in another way (one line
        // left after pulling one back); only a clean state is offered.
        if other_problems(&lay2, page, code) <= base_problems && best_valid.as_ref().is_none_or(|b| d2 < b.1) {
            // What the reader sees: the gap left, or the lone line (100+).
            let shown = if d2 >= 100.0 || d2 == 0.0 { d2 } else { page_delta(&lay2, page) };
            best_valid = Some((changes.clone(), d2, shown));
        }
        cur_lay = Some(lay2);
    }
    if best_valid.is_none() || best_valid.as_ref().is_some_and(|b| b.1 >= 100.0) {
        if let Some(par) = end_of {
            if let Some(fix) = empty_flow_end(root, meta, engine, lay, page, par, base_off, deadline) {
                return Some(fix);
            }
        }
    }
    if best_valid.is_none() || best_valid.as_ref().is_some_and(|b| b.1 >= 100.0) {
        if let Some(fix) = lone_gone.and_then(|(changes, m)| fill_after(root, &m, engine, lay, page, changes, base_off)) {
            return Some(fix);
        }
    }
    best_valid.map(|(changes, _, remaining)| BalanceFix { changes, remaining, drop_orn: None, fill: None })
}

// ---------------------------------------------------------------------------
// The text cursor on the page: from a place in the text to a spot on a page,
// and from a click on a page back to a place in the text.

/// Where the text cursor stands on a page, in points from the page's top left.
#[derive(Serialize, Clone, Copy)]
pub struct CaretBox {
    pub page: usize,
    pub x: f32,
    pub y: f32,
    pub h: f32,
}

/// A place in the text that a click on a page landed on.
#[derive(Serialize)]
pub struct TextSpot {
    pub part_id: String,
    pub par_id: String,
    /// In characters of the paragraph's text as the editor holds it.
    pub offset: usize,
    /// The place is in a footnote (`par_id` is the footnote's id).
    pub note: bool,
}

/// For each character position of a paragraph's own text, the character
/// position in the text that is typeset: in the body each footnote reference
/// has become its printed number; a footnote starts with its number.
fn typeset_offsets(own: &str, set: &ParagraphNode, is_note: bool) -> Vec<usize> {
    if is_note {
        let o: Vec<char> = own.chars().collect();
        let s: Vec<char> = set.text.chars().collect();
        // Characters dropped from the start of the note ("." after the number).
        let cut = (0..=o.len()).find(|&k| s.len() >= o.len() - k && s[s.len() - (o.len() - k)..] == o[k..]).unwrap_or(0);
        let lead = s.len().saturating_sub(o.len() - cut);
        return (0..=o.len()).map(|i| lead + i.saturating_sub(cut)).collect();
    }
    let mut marks: Vec<(usize, usize)> = set
        .spans
        .iter()
        .filter(|s| s.format.character_style_id.as_deref().is_some_and(|c| c.starts_with("fn:")))
        .map(|s| (s.start, s.end))
        .collect();
    marks.sort();
    let mut marks = marks.into_iter().peekable();
    let mut map = Vec::new();
    // A numbered paragraph starts with its number and a space.
    let mut j = set
        .spans
        .iter()
        .find(|s| s.start == 0 && s.format.character_style_id.as_deref() == Some(PAR_NUM_STYLE))
        .map_or(0, |s| s.end + 1);
    for c in own.chars() {
        map.push(j);
        if c == FN_MARK {
            if let Some(&(a, b)) = marks.peek() {
                if a == j {
                    j = b;
                    marks.next();
                }
            }
        } else {
            j += 1;
        }
    }
    map.push(j);
    map
}

/// The part a paragraph is in, and whether it is a footnote.
fn par_home(root: &DocumentRoot, id: &str) -> Option<(String, bool)> {
    root.sections.iter().find_map(|s| {
        s.flows
            .iter()
            .find(|f| f.paragraphs.iter().any(|p| p.id.to_string() == id))
            .map(|f| (s.id.to_string(), f.flow_type == FlowType::Footnote))
    })
}

fn byte_at(text: &str, chars: usize) -> u32 {
    text.char_indices().nth(chars).map_or(text.len(), |(b, _)| b) as u32
}

/// Where the cursor stands when it is `offset` characters into a paragraph.
pub fn caret_box(root: &DocumentRoot, meta: &UiMeta, lay: &Layout, par_id: &str, offset: usize) -> Option<CaretBox> {
    let own = find_par(root, par_id)?;
    let (_, is_note) = par_home(root, par_id)?;
    let doc = prepared(root, meta);
    let set = find_par(&doc, par_id)?;
    let map = typeset_offsets(&own.text, set, is_note);
    let target = byte_at(&set.text, map[offset.min(map.len() - 1)]);
    // The first glyph at or after the cursor: the cursor stands at its start.
    // Past the last glyph, the cursor stands at the end of the last one.
    let mut next: Option<(u32, CaretBox, f32)> = None;
    let mut last: Option<(u32, CaretBox, f32)> = None;
    for p in &lay.pages {
        for f in &p.frames {
            for ln in f.lines.iter().filter(|l| l.paragraph_id.is_some_and(|i| i.to_string() == par_id)) {
                let base = f.rect.y + ln.baseline_y;
                for g in &ln.glyphs {
                    let size = if g.height > 0.0 { g.height } else { ln.height.max(1.0) };
                    let (start, end) = if ln.is_rtl { (g.x + g.width, g.x) } else { (g.x, g.x + g.width) };
                    let at = |x: f32| CaretBox { page: p.page_index, x: f.rect.x + x, y: base - size * 0.82, h: size * 1.1 };
                    // Of the glyphs of one letter, the letter itself (not its marks).
                    if g.cluster >= target && next.as_ref().is_none_or(|n| g.cluster < n.0 || (g.cluster == n.0 && g.width > n.2)) {
                        next = Some((g.cluster, at(start), g.width));
                    }
                    if last.as_ref().is_none_or(|l| g.cluster > l.0 || (g.cluster == l.0 && g.width > l.2)) {
                        last = Some((g.cluster, at(end), g.width));
                    }
                }
            }
        }
    }
    next.or(last).map(|(_, b, _)| b)
}

/// The place in the text under a point of a page (in points).
pub fn hit_text(root: &DocumentRoot, meta: &UiMeta, lay: &Layout, page: usize, x: f32, y: f32) -> Option<TextSpot> {
    let p = lay.pages.get(page)?;
    // The line nearest the point, among the lines of the column it is in.
    let mut best: Option<(f32, &TextFrameBox, &tok_typeset::geometry::LineBox)> = None;
    for f in &p.frames {
        let dx = if x < f.rect.x { f.rect.x - x } else if x > f.rect.x + f.rect.width { x - f.rect.x - f.rect.width } else { 0.0 };
        for ln in f.lines.iter().filter(|l| l.paragraph_id.is_some() && !l.glyphs.is_empty()) {
            let mid = f.rect.y + ln.baseline_y - ln.height * 0.35;
            let d = (y - mid).abs() + dx * 4.0;
            if best.as_ref().is_none_or(|b| d < b.0) {
                best = Some((d, f, ln));
            }
        }
    }
    let (_, f, ln) = best?;
    let par_id = ln.paragraph_id?.to_string();
    let (part_id, note) = par_home(root, &par_id)?;
    let lx = x - f.rect.x;
    let g = ln
        .glyphs
        .iter()
        .filter(|g| g.width > 0.0)
        .min_by(|a, b| {
            let d = |g: &GlyphBox| if lx < g.x { g.x - lx } else if lx > g.x + g.width { lx - g.x - g.width } else { 0.0 };
            d(a).total_cmp(&d(b))
        })?;
    // A click on the first half of a letter (in reading order) puts the cursor
    // before it, on the second half after it.
    let before = if ln.is_rtl { lx > g.x + g.width / 2.0 } else { lx < g.x + g.width / 2.0 };
    let own = find_par(root, &par_id)?;
    let doc = prepared(root, meta);
    let set = find_par(&doc, &par_id)?;
    let mut byte = g.cluster as usize;
    if !before {
        byte += set.text.get(byte..).and_then(|s| s.chars().next()).map_or(0, char::len_utf8);
        // Skip marks (nikud, teamim) that sit on the letter.
        while let Some(c) = set.text.get(byte..).and_then(|s| s.chars().next()) {
            if !matches!(c, '\u{0591}'..='\u{05C7}') || matches!(c, '\u{05BE}' | '\u{05C0}' | '\u{05C3}' | '\u{05C6}') {
                break;
            }
            byte += c.len_utf8();
        }
    }
    let set_chars = set.text.get(..byte.min(set.text.len())).map_or(0, |s| s.chars().count());
    let map = typeset_offsets(&own.text, set, note);
    let offset = map.iter().rposition(|&j| j <= set_chars).unwrap_or(0);
    Some(TextSpot { part_id, par_id, offset, note })
}

// ---------------------------------------------------------------------------
// A line wider than its column.

/// How far the widest line of a paragraph sticks out of its column, in points.
fn par_overflow(lay: &Layout, id: &str) -> f32 {
    let mut worst = 0.0f32;
    for p in &lay.pages {
        for f in &p.frames {
            for l in f.lines.iter().filter(|l| l.paragraph_id.is_some_and(|i| i.to_string() == id)) {
                let (a, b) = l.horizontal_extent();
                worst = worst.max((b - f.rect.width).max(-a));
            }
        }
    }
    worst
}

/// Open problems in a layout, apart from the overflow of one paragraph.
fn problems_but(lay: &Layout, skip_anchor: &str) -> usize {
    lay.diags
        .iter()
        .filter(|d| d.status != "waived" && (d.severity == "error" || d.severity == "warning" || d.code == LONE_LINE))
        .filter(|d| !(d.anchor.as_deref() == Some(skip_anchor) && d.code.starts_with("LINE_")))
        .count()
}

/// The least tightening or loosening of a paragraph that brings all its
/// lines inside the column, without new problems or pages. Tighter first
/// at each step: it is the usual cure for a line that is too full.
pub fn solve_line(root: &DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine, lay: &Layout, id: &str, deadline: std::time::Instant) -> Option<i8> {
    find_par(root, id)?;
    let cur = meta.par_tight.get(id).copied().unwrap_or(0);
    let base = problems_but(lay, id);
    let mut levels: Vec<i8> = Vec::new();
    for k in 1..=TIGHT_MAX {
        for l in [cur - k, cur + k] {
            if l.abs() <= TIGHT_MAX && l != 0 || (l == 0 && cur != 0) {
                levels.push(l);
            }
        }
    }
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
    for chunk in levels.chunks(cores) {
        if std::time::Instant::now() > deadline {
            break;
        }
        let lays: Vec<Layout> = std::thread::scope(|sc| {
            let hs: Vec<_> = chunk
                .iter()
                .map(|&k| {
                    let mut m = meta.clone();
                    m.par_tight.insert(id.to_string(), k);
                    sc.spawn(move || trial_layout(root, &m, engine, lay))
                })
                .collect();
            hs.into_iter().map(|h| h.join().expect("layout")).collect()
        });
        // In the order tried: the smallest change wins.
        for (k, l2) in chunk.iter().zip(lays) {
            if par_overflow(&l2, id) <= 1.0 && l2.pages.len() <= lay.pages.len() && problems_but(&l2, id) <= base {
                return Some(*k);
            }
        }
    }
    None
}

/// Times the layout and a column fix on a book (for `examples/bench.rs`).
pub fn debug_timing(root: &DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine) -> Vec<String> {
    let mut out = Vec::new();
    let t = std::time::Instant::now();
    let lay = compute_layout(root, meta, engine, 0);
    out.push(format!("first layout: {} ms, {} pages, {} sections", t.elapsed().as_millis(), lay.pages.len(), root.sections.len()));
    let t = std::time::Instant::now();
    let lay = compute_layout(root, meta, engine, 0);
    out.push(format!("warm layout: {} ms", t.elapsed().as_millis()));
    let doc = prepared(root, meta);
    let t = std::time::Instant::now();
    let _ = engine.typeset_document(&doc);
    out.push(format!("typeset_document alone: {} ms", t.elapsed().as_millis()));
    let t = std::time::Instant::now();
    let _ = trial_layout(root, meta, engine, &lay);
    out.push(format!("trial layout: {} ms", t.elapsed().as_millis()));
    let mut codes: Vec<&str> = lay.diags.iter().map(|d| d.code.as_str()).collect();
    codes.dedup();
    out.push(format!("diags: {} ({})", lay.diags.len(), codes.join(", ")));
    let open: Vec<&DiagItem> = lay.diags.iter().filter(|d| d.status != "waived" && d.fix == "balance").collect();
    out.push(format!("balance problems: {}", open.len()));
    for d in open.iter().take(3) {
        let t = std::time::Instant::now();
        let fix = solve_balance(root, meta, engine, &lay, d.page, std::time::Instant::now() + std::time::Duration::from_secs(120));
        out.push(format!(
            "solve_balance page {} ({}): {} ms -> {}",
            d.page + 1,
            d.code,
            t.elapsed().as_millis(),
            fix.as_ref().map_or("none".to_string(), |f| format!("{} changes, remaining {:.1}", f.changes.len(), f.remaining))
        ));
        // The fix, laid out for real and as a trial: the two must agree.
        let Some(fix) = fix else { continue };
        let mut m = meta.clone();
        for c in &fix.changes {
            if c.space {
                m.par_space.insert(c.id.clone(), c.level);
            } else {
                m.par_tight.insert(c.id.clone(), c.level);
            }
        }
        let full = compute_layout(root, &m, engine, 0);
        let trial = trial_layout(root, &m, engine, &lay);
        let lines = |l: &Layout| l.pages.iter().map(|p| p.frames.iter().map(|f| f.lines.len()).sum::<usize>()).collect::<Vec<_>>();
        let codes = |l: &Layout| l.diags.iter().map(|d| format!("p{}:{}", d.page + 1, d.code)).collect::<Vec<_>>();
        out.push(format!(
            "  full vs trial: same lines per page {}, same problems {}; problems left on page: {:?}",
            lines(&full) == lines(&trial),
            codes(&full) == codes(&trial),
            full.diags.iter().filter(|x| x.page == d.page && x.code == d.code).count()
        ));
    }
    // A change on every tenth paragraph: full and trial layout must agree.
    let ids: Vec<String> = root.sections.iter().filter_map(|s| s.main_flow()).flat_map(|f| f.paragraphs.iter()).map(|p| p.id.to_string()).collect();
    let mut m = meta.clone();
    for id in ids.iter().step_by(10) {
        m.par_tight.insert(id.clone(), -2);
    }
    let full = compute_layout(root, &m, engine, 0);
    let trial = trial_layout(root, &m, engine, &lay);
    let lines = |l: &Layout| l.pages.iter().map(|p| p.frames.iter().map(|f| f.lines.len()).sum::<usize>()).collect::<Vec<_>>();
    out.push(format!(
        "tightened every 10th paragraph: pages {} -> {}, full vs trial same lines {}, same problem count {}",
        lay.pages.len(),
        full.pages.len(),
        lines(&full) == lines(&trial),
        full.diags.len() == trial.diags.len()
    ));
    out
}

#[cfg(test)]
mod overlay_tests {
    use super::overlay_format;
    use tok_core::spans::TextSpan;
    use tok_core::styles::CharacterFormat;

    #[test]
    fn bold_opening_keeps_underline() {
        let under = CharacterFormat { underline: Some(true), ..Default::default() };
        let bold = CharacterFormat { font_weight: Some(700), ..Default::default() };
        // "ולענין הלכה, ..." underlined over its first 11 chars, bold over the first word.
        let out = overlay_format(&[TextSpan::new(0, 11, under.clone())], 20, 0, 6, &bold);
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].start, out[0].end), (0, 6));
        assert_eq!(out[0].format.underline, Some(true));
        assert_eq!(out[0].format.font_weight, Some(700));
        assert_eq!((out[1].start, out[1].end), (6, 11));
        assert_eq!(out[1].format, under);
    }

    #[test]
    fn bold_opening_fills_gaps() {
        let under = CharacterFormat { underline: Some(true), ..Default::default() };
        let bold = CharacterFormat { font_weight: Some(700), ..Default::default() };
        let out = overlay_format(&[TextSpan::new(2, 4, under)], 20, 0, 6, &bold);
        let parts: Vec<(usize, usize, Option<bool>, Option<u16>)> =
            out.iter().map(|s| (s.start, s.end, s.format.underline, s.format.font_weight)).collect();
        assert_eq!(parts, vec![(0, 2, None, Some(700)), (2, 4, Some(true), Some(700)), (4, 6, None, Some(700))]);
    }
}

#[cfg(test)]
mod fill_notes_tests {
    use super::fill_to_notes;
    use tok_core::id::NodeId;
    use tok_typeset::geometry::{LineBox, PageLayoutBox, PhysicalRect, TextFrameBox};

    /// A column of `n` lines 16pt apart, a new paragraph every `per` lines.
    fn column(id: &str, n: usize, per: usize) -> TextFrameBox {
        let mut pid = NodeId::new();
        let lines = (0..n)
            .map(|i| {
                if i > 0 && i % per == 0 {
                    pid = NodeId::new();
                }
                LineBox { line_index: i, paragraph_id: Some(pid.clone()), baseline_y: 16.0 * (i + 1) as f32, height: 16.0, ..Default::default() }
            })
            .collect();
        TextFrameBox { frame_id: id.into(), flow_id: "main".into(), rect: PhysicalRect::new(50.0, 50.0, 150.0, 16.0 * n as f32), lines }
    }

    fn page(cols: Vec<TextFrameBox>, notes_y: f32) -> PageLayoutBox {
        let mut frames = cols;
        frames.push(TextFrameBox {
            frame_id: "frame_1_footnote_notes".into(),
            flow_id: "notes".into(),
            rect: PhysicalRect::new(50.0, notes_y, 300.0, 40.0),
            lines: vec![LineBox { baseline_y: 10.0, height: 10.0, ..Default::default() }],
        });
        PageLayoutBox::new(0, "א".into(), PhysicalRect::new(0.0, 0.0, 400.0, 600.0), frames, None)
    }

    fn bottom(f: &TextFrameBox) -> f32 {
        f.rect.y + f.lines.last().unwrap().baseline_y
    }

    #[test]
    fn text_comes_down_to_the_set_gap() {
        // 20 lines end at 370; the notes start at 400 with a 9pt gap: 21pt to fill.
        let mut pages = vec![page(vec![column("frame_1_b0_col_0", 20, 5), column("frame_1_b0_col_1", 20, 4)], 400.0)];
        fill_to_notes(&mut pages, 9.0, &Default::default());
        for f in &pages[0].frames[..2] {
            assert!((bottom(f) - 391.0).abs() < 0.01, "{}", bottom(f));
        }
    }

    #[test]
    fn columns_stay_even_within_the_caps() {
        // 40pt to fill: one column has no paragraph gap, so it can take only
        // 19 x 1pt; both stop there.
        let mut pages = vec![page(vec![column("frame_1_b0_col_0", 20, 100), column("frame_1_b0_col_1", 20, 4)], 419.0)];
        fill_to_notes(&mut pages, 9.0, &Default::default());
        let (a, b) = (bottom(&pages[0].frames[0]), bottom(&pages[0].frames[1]));
        assert!((a - b).abs() < 0.01 && (a - 389.0).abs() < 0.01, "{a} {b}");
    }

    #[test]
    fn end_of_text_is_left() {
        // Far more than three lines above the notes: the text ends here.
        let mut pages = vec![page(vec![column("frame_1_b0_col_0", 10, 5)], 400.0)];
        fill_to_notes(&mut pages, 9.0, &Default::default());
        assert!((bottom(&pages[0].frames[0]) - 210.0).abs() < 0.01);
    }
}

#[cfg(test)]
mod heading_text_tests {
    use super::{heading_text, one_line, FN_MARK};
    use tok_core::id::FractionalIndex;
    use tok_core::model::ParagraphNode;
    use tok_core::spans::TextSpan;
    use tok_core::styles::CharacterFormat;

    #[test]
    fn footnote_number_stays_out_of_heading_text() {
        // "פרק א" with the printed reference "12" after it, as prepare_footnotes leaves it.
        let mut p = ParagraphNode::new(FractionalIndex::new("a"), "h1", "פרק א12");
        let mark = CharacterFormat { character_style_id: Some("fn:n1".into()), ..Default::default() };
        p.spans = vec![TextSpan::new(5, 7, mark)];
        assert_eq!(heading_text(&p), "פרק א");
    }

    #[test]
    fn reference_mark_stays_out_of_one_line() {
        assert_eq!(one_line(&format!("פרק א{FN_MARK}")), "פרק א");
    }
}
