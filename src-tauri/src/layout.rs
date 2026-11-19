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
use tok_typeset::geometry::{GlyphBox, PageLayoutBox, PhysicalRect, TextFrameBox};
use tok_typeset::gematria::GematriaEngine;
use tok_typeset::multi_flow::SpreadSide;

use crate::book::heading_depth;
use crate::design::{mm_to_pt, Design};
use crate::meta::{text_hash, PartMeta, UiMeta};

#[derive(Clone, Serialize, Debug)]
pub struct HeadingRef {
    pub id: String,
    pub part_id: String,
    pub depth: u8,
    pub text: String,
    pub page: usize,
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
}

pub fn gematria_label(n: usize) -> String {
    GematriaEngine::to_hebrew_numeral(n)
}

fn is_generated(kind: &str) -> bool {
    kind == "cover" || kind == "toc"
}

fn new_par(style: &str, text: &str, idx: &mut Option<FractionalIndex>) -> ParagraphNode {
    let next = FractionalIndex::between(idx.as_ref(), None).unwrap_or_else(|_| FractionalIndex::initial());
    *idx = Some(next.clone());
    ParagraphNode::new(next, style, text)
}

/// Replaces the content of generated parts (cover, table of contents).
fn fill_generated(
    doc: &mut DocumentRoot,
    meta: &UiMeta,
    headings: &[HeadingRef],
    labels_by_par: &HashMap<String, String>,
    engine: &TypesettingEngine,
    content_w: f32,
) {
    let d = &meta.design;
    for sec in doc.sections.iter_mut() {
        let pm = meta.parts.get(&sec.id.to_string()).cloned().unwrap_or_default();
        if !is_generated(&pm.kind) {
            continue;
        }
        let mut idx = None;
        let mut pars: Vec<ParagraphNode> = Vec::new();
        if pm.kind == "cover" {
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
            pars.push(new_par("part-title", "תוכן העניינים", &mut idx));
            let fam = &d.body_font;
            let session = engine.font_manager.session(fam);
            let measure = |s: &str, size: f32| session.shape(s, size, true).0.total_width_pt;
            let dot_w = measure(".", d.body_size).max(0.5);
            let avail_full = content_w / f32::from(d.toc_columns.max(1));
            for h in headings.iter().filter(|h| h.depth <= d.toc_depth) {
                let label = labels_by_par.get(&h.id).cloned().unwrap_or_default();
                let title = meta
                    .toc_overrides
                    .get(&h.id)
                    .cloned()
                    .unwrap_or_else(|| h.text.clone());
                let indent = 14.0 * f32::from(h.depth.saturating_sub(1));
                let text = match d.toc_leader.as_str() {
                    "none" => format!("{title}\u{00A0}\u{00A0}{label}"),
                    _ => {
                        let ch = if d.toc_leader == "line" { "_" } else { "." };
                        let cw = if d.toc_leader == "line" { measure("_", d.body_size).max(0.5) } else { dot_w };
                        let used = measure(&format!("{title}  {label}"), d.body_size);
                        let n = ((avail_full - indent - used) / cw).floor() - 2.0;
                        let n = n.clamp(1.0, 200.0) as usize;
                        format!("{title}\u{00A0}{}\u{00A0}{label}", ch.repeat(n))
                    }
                };
                pars.push(new_par(&format!("toc-{}", h.depth.min(3)), &text, &mut idx));
            }
        }
        if let Some(flow) = sec.main_flow_mut() {
            flow.paragraphs = pars;
        }
    }
}

fn collect_headings(doc: &DocumentRoot, meta: &UiMeta) -> Vec<HeadingRef> {
    let mut out = Vec::new();
    for sec in &doc.sections {
        let pm = meta.parts.get(&sec.id.to_string()).cloned().unwrap_or_default();
        if !pm.in_toc || is_generated(&pm.kind) {
            continue;
        }
        let Some(flow) = sec.main_flow() else { continue };
        let mut had = false;
        for p in &flow.paragraphs {
            if let Some(depth) = heading_depth(&p.style_id) {
                had = true;
                out.push(HeadingRef {
                    id: p.id.to_string(),
                    part_id: sec.id.to_string(),
                    depth,
                    text: p.text.trim().to_string(),
                    page: 0,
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
                });
            }
        }
    }
    out
}

fn first_page_by_par(pages: &[PageLayoutBox]) -> HashMap<String, usize> {
    let mut m = HashMap::new();
    for p in pages {
        for f in &p.frames {
            for l in &f.lines {
                if let Some(id) = l.paragraph_id {
                    m.entry(id.to_string()).or_insert(p.page_index);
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
fn apply_openings(doc: &mut DocumentRoot, meta: &UiMeta) {
    let d = &meta.design;
    if d.opening == "off" {
        return;
    }
    for sec in doc.sections.iter_mut() {
        let kind = meta.parts.get(&sec.id.to_string()).map(|p| p.kind.clone()).unwrap_or_default();
        if matches!(kind.as_str(), "cover" | "toc" | "blank" | "copyright") {
            continue;
        }
        let Some(flow) = sec.main_flow_mut() else { continue };
        let mut prev_heading = false;
        for p in flow.paragraphs.iter_mut() {
            let is_heading = heading_depth(&p.style_id).is_some();
            let eligible = d.opening_scope == "all" || prev_heading;
            // A window needs a paragraph long enough to fill the lines beside it.
            let long_enough = d.opening != "window" || p.text.chars().count() >= 24 * usize::from(d.dropcap_lines.clamp(2, 5));
            if eligible && long_enough && p.style_id == "body" && !p.text.trim().is_empty() {
                if d.opening == "window" {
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
                                if words >= if d.opening == "window" { 1 } else { usize::from(d.dropcap_words.clamp(1, 3)) } {
                                    break;
                                }
                            }
                        } else {
                            in_word = true;
                            end = i + 1;
                        }
                    }
                    if end > 0 {
                        let mut spans = std::mem::take(&mut p.spans);
                        spans.push(tok_core::spans::TextSpan::new(
                            0,
                            end,
                            tok_core::styles::CharacterFormat {
                                font_weight: Some(700),
                                font_size_pt: if d.opening_size > 0.0 { Some(d.opening_size) } else { None },
                                ..Default::default()
                            },
                        ));
                        p.spans = tok_core::spans::normalize_spans(spans, chars.len());
                    }
                }
            }
            prev_heading = is_heading;
        }
    }
}

fn prepare(doc: &mut DocumentRoot, meta: &UiMeta) {
    let d = &meta.design;
    doc.sections.retain(|s| {
        !meta.parts.get(&s.id.to_string()).is_some_and(|p| p.hidden)
    });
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
    for (i, sec) in doc.sections.iter_mut().enumerate() {
        let pm: PartMeta = meta.parts.get(&sec.id.to_string()).cloned().unwrap_or_default();
        let cols = if pm.columns > 0 {
            pm.columns
        } else if matches!(pm.kind.as_str(), "body" | "appendix" | "index") {
            d.columns
        } else {
            1
        };
        sec.column_count = Some(usize::from(cols.clamp(1, 4)));
        sec.column_gutter_pt = Some(mm_to_pt(d.gutter_mm));
        sec.draw_column_rule = d.column_rule;
        sec.page_break_mode = if i == 0 {
            PageBreakMode::Auto
        } else if pm.start_odd {
            PageBreakMode::OddPage
        } else {
            PageBreakMode::Page
        };
        sec.start_on_odd_page = pm.start_odd && i > 0;
        // The chapter's first heading style already asks for a new page; a
        // part opening with a heading must not add a second break.
        if let Some(flow) = sec.main_flow_mut() {
            if let Some(first) = flow.paragraphs.first_mut() {
                if first.style_id == "h1" {
                    first.overrides = None;
                }
            }
        }
    }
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
    let mut lay = layout_once(root, meta, engine, gen, None);
    if meta.design.note_restart == "page" && !lay.fn_numbers.is_empty() {
        for _ in 0..3 {
            let firsts = first_page_by_par(&lay.pages);
            let pages_of_notes: HashMap<String, usize> = lay
                .fn_numbers
                .keys()
                .filter_map(|id| firsts.get(id).map(|p| (id.clone(), *p)))
                .collect();
            let next = layout_once(root, meta, engine, gen, Some(&pages_of_notes));
            let same = next.fn_numbers == lay.fn_numbers;
            lay = next;
            if same {
                break;
            }
        }
    }
    lay.total_ms = t0.elapsed().as_millis();
    lay
}

fn layout_once(
    root: &DocumentRoot,
    meta: &UiMeta,
    engine: &TypesettingEngine,
    gen: u64,
    note_pages: Option<&HashMap<String, usize>>,
) -> Layout {
    let t0 = std::time::Instant::now();
    let mut doc = root.clone();
    prepare(&mut doc, meta);
    let fn_numbers = prepare_footnotes(&mut doc, meta, note_pages);
    let has_toc = doc
        .sections
        .iter()
        .any(|s| meta.parts.get(&s.id.to_string()).is_some_and(|p| p.kind == "toc"));
    let content = engine.content_rect_for_side(SpreadSide::Recto);

    let mut headings = collect_headings(&doc, meta);
    let mut labels_by_par: HashMap<String, String> = HashMap::new();
    fill_generated(&mut doc, meta, &headings, &labels_by_par, engine, content.width);

    let mut pages = engine.typeset_document(&doc);
    let mut stable = true;
    let mut part_of_par = par_to_section(&doc);
    let (mut page_part, mut labels) = assign_parts(&pages, &doc, meta, &part_of_par);

    // The table of contents changes the page count before it, so iterate
    // until its text stops changing (spec 5.12).
    if has_toc {
        stable = false;
        for _ in 0..5 {
            let firsts = first_page_by_par(&pages);
            let mut changed = false;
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
            fill_generated(&mut doc, meta, &headings, &labels_by_par, engine, content.width);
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

    align_toc_lines(&mut pages, meta, &page_part);
    align_window_lines(&mut pages, &doc);
    add_note_rules(&mut pages, meta, engine);
    settle_drop_caps(&mut pages, usize::from(meta.design.dropcap_lines.clamp(2, 5)));
    balance_columns(&mut pages, &meta.page_fill);

    let page_first_par: Vec<Option<String>> = pages
        .iter()
        .map(|p| page_pars(p).first().map(|i| i.to_string()))
        .collect();

    add_headers(&mut pages, &doc, meta, engine, &page_part, &labels, &headings);
    let mut diags = diagnose(&pages, &doc, meta, engine, &page_part, &part_of_par);
    if !stable {
        diags.push(DiagItem {
            id: "LAYOUT_NOT_STABLE".into(),
            code: "LAYOUT_NOT_STABLE".into(),
            severity: "error".into(),
            page: 0,
            title: "מספרי העמודים לא התייצבו".into(),
            message: "מספרי העמודים בתוכן העניינים משתנים בכל חישוב, כי התוכן עצמו משנה את מספר העמודים.".into(),
            suggestion: "קבע ידנית את מספר העמודים של תוכן העניינים, או קצר אותו.".into(),
            anchor: None,
            anchor_hash: None,
            part_id: None,
            part_name: String::new(),
            status: "open".into(),
            waiver_reason: None,
            waiver_scope: None,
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
        fn_numbers,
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
    let windows: HashSet<NodeId> = doc
        .sections
        .iter()
        .filter_map(|s| s.main_flow())
        .flat_map(|f| f.paragraphs.iter())
        .filter(|p| p.style_id == "opening")
        .map(|p| p.id)
        .collect();
    if windows.is_empty() {
        return;
    }
    let is_space = |g: &GlyphBox| g.character.is_some_and(|c| c == ' ' || c == '\u{00A0}');
    for p in pages.iter_mut() {
        for f in p.frames.iter_mut() {
            for i in 0..f.lines.len().saturating_sub(1) {
                let Some(pid) = f.lines[i].paragraph_id else { continue };
                if !windows.contains(&pid) || f.lines[i + 1].paragraph_id != Some(pid) {
                    continue;
                }
                // Only the paragraph's own first line.
                if f.lines[i].glyphs.iter().map(|g| g.cluster).min() != Some(0) {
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
                let m = target - second_right;
                if !first_word_starts || m.abs() < 0.2 || m.abs() > 40.0 {
                    continue;
                }
                let others: Vec<usize> = (0..gap).filter(|&k| is_space(&line.glyphs[k])).collect();
                let k_n = others.len() as f32;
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

pub fn fn_marker_label(design: &Design, n: usize) -> String {
    fn_marker_text(design, n)
}

fn fn_marker_text(design: &Design, n: usize) -> String {
    if design.note_marker == "hebrew" {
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
    let mut counter = 0usize;
    let mut last_page: Option<usize> = None;
    let body_size = d.body_size;
    let styles = doc.paragraph_styles.clone();
    for sec in doc.sections.iter_mut() {
        let note_ids: Vec<String> = sec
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
                if d.note_restart == "chapter" && p.style_id == "h1" {
                    counter = 0;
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
                                if d.note_restart == "page" {
                                    let pg = note_pages.and_then(|m| m.get(&id)).copied();
                                    if pg != last_page {
                                        counter = 0;
                                        last_page = pg;
                                    }
                                }
                                counter += 1;
                                numbers.insert(id.clone(), counter);
                                order.push(id.clone());
                                let m = fn_marker_text(d, counter);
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
        // The footnote paragraphs, in the order of their references.
        let mut ordered: Vec<tok_core::model::ParagraphNode> = Vec::new();
        if let Some(fl) = sec.flows.iter().find(|f| f.flow_type == FlowType::Footnote) {
            for id in &order {
                if let Some(p) = fl.paragraphs.iter().find(|p| p.id.to_string() == *id) {
                    let mut p = p.clone();
                    let mut m = fn_marker_text(d, numbers[id]);
                    let size = styles.iter().find(|s| s.id == p.style_id).map_or(d.note_size, |s| s.font_size_pt);
                    // Characters dropped from the start of the note text.
                    let mut cut = 0usize;
                    if d.note_marker_inline {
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
                    let fmt = if d.note_marker_inline {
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
                    ordered.push(p);
                }
            }
        }
        sec.flows.retain(|f| f.flow_type != FlowType::Footnote);
        if !ordered.is_empty() {
            let mut flow = Flow::new(FlowId::new("notes"), FlowType::Footnote);
            flow.paragraphs = ordered;
            sec.flows.push(flow);
        }
    }
    numbers
}

/// The short rule above each page's footnotes.
fn add_note_rules(pages: &mut [PageLayoutBox], meta: &UiMeta, engine: &TypesettingEngine) {
    let ratio = meta.design.note_rule_ratio.clamp(0.05, 1.0);
    for p in pages.iter_mut() {
        let Some(f) = p.frames.iter().find(|f| f.flow_id == "notes") else { continue };
        let side = if p.page_index % 2 == 0 { SpreadSide::Recto } else { SpreadSide::Verso };
        let c = engine.content_rect_for_side(side);
        let y = f.rect.y - 3.0;
        let x2 = c.x + c.width;
        let x1 = x2 - c.width * ratio;
        p.column_rules.push((x1, y, x2, y));
    }
}

/// Evens out column bottoms on pages where the engine's own balancer left a
/// gap (spec 6.1, "BalanceUnsatisfiable"). The shorter columns get the missing
/// height as a little extra space between paragraphs, then between lines, and
/// every change is capped so the page does not look stretched. What cannot be
/// absorbed stays reported as a warning.
fn balance_columns(pages: &mut [PageLayoutBox], fill: &[String]) {
    use std::collections::BTreeMap;
    let bottom_of = |f: &TextFrameBox| f.lines.last().map(|l| f.rect.y + l.baseline_y);
    for p in pages.iter_mut() {
        if !p.diagnostics.iter().any(|d| d.code == "COLUMN_BALANCE_DELTA_EXCEEDED") {
            continue;
        }
        // A page the user asked to fill takes as much space as it needs.
        let filled = page_pars(p).first().is_some_and(|id| fill.contains(&id.to_string()));
        let (para_gap_cap, line_gap_cap) = if filled { (60.0f32, 6.0f32) } else { (6.0, 1.0) };
        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, f) in p.frames.iter().enumerate() {
            if let Some(pos) = f.frame_id.find("_col_") {
                groups.entry(f.frame_id[..pos].to_string()).or_default().push(i);
            }
        }
        let mut residual = 0.0f32;
        for idxs in groups.values() {
            if idxs.len() < 2 {
                continue;
            }
            let bottoms: Vec<Option<f32>> = idxs.iter().map(|&i| bottom_of(&p.frames[i])).collect();
            let target = bottoms.iter().flatten().cloned().fold(f32::MIN, f32::max);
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
                let para_gaps: Vec<usize> = (1..n).filter(|&j| lines[j].paragraph_id != lines[j - 1].paragraph_id).collect();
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
                let mut cum = 0.0;
                for (j, l) in lines.iter_mut().enumerate() {
                    cum += extra[j];
                    l.baseline_y += cum;
                }
                residual = residual.max(left.max(0.0));
            }
        }
        if residual <= 2.0 {
            p.diagnostics.retain(|d| d.code != "COLUMN_BALANCE_DELTA_EXCEEDED");
        } else {
            for d in p.diagnostics.iter_mut().filter(|d| d.code == "COLUMN_BALANCE_DELTA_EXCEEDED") {
                d.bottom_delta_pt = Some(residual);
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
    let lines = engine.typeset_paragraph_with_font(
        &node,
        &style.font_family,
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
) {
    let d: &Design = &meta.design;
    let Some(style) = doc.paragraph_styles.iter().find(|s| s.id == "header").cloned() else {
        return;
    };
    let by_id: HashMap<String, &HeadingRef> = headings.iter().map(|h| (h.id.clone(), h)).collect();
    let mut chapter_text = String::new();
    let mut last_part = String::new();
    for i in 0..pages.len() {
        let recto = i % 2 == 0;
        let side = if recto { SpreadSide::Recto } else { SpreadSide::Verso };
        let content = engine.content_rect_for_side(side);
        let part_id = &page_part[i];
        let pm = meta.parts.get(part_id).cloned().unwrap_or_default();
        if *part_id != last_part {
            chapter_text.clear();
            last_part = part_id.clone();
        }
        let page_ids = page_pars(&pages[i]);
        let mut opens_chapter = false;
        for (n, id) in page_ids.iter().enumerate() {
            if let Some(h) = by_id.get(&id.to_string()) {
                if h.depth == 1 {
                    chapter_text = h.text.clone();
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
        let part_name = doc
            .sections
            .iter()
            .find(|s| s.id.to_string() == *part_id)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let plain = matches!(pm.kind.as_str(), "cover" | "copyright" | "blank");
        let show_header = d.header_on && !plain && !pages[i].is_blank && !opens_chapter && pm.kind != "toc";
        let rule = if recto { &d.header_recto } else { &d.header_verso };
        let text = match rule.as_str() {
            "chapter" => {
                if chapter_text.is_empty() { part_name.clone() } else { chapter_text.clone() }
            }
            "book" => doc.metadata.title.clone(),
            "part" => part_name.clone(),
            _ => String::new(),
        };
        let band_top = (content.y * 0.38).max(8.0);
        let band_h = style.line_height_pt + 2.0;
        let mut frames: Vec<TextFrameBox> = Vec::new();
        let folio_label = labels.get(i).cloned().unwrap_or_default();
        let folio_top = !d.folio_bottom;
        let outer_right = recto; // recto is the right-hand page: outer edge is the right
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
        if show_header && !text.is_empty() {
            let w = content.width * 0.7;
            let rect = PhysicalRect::new(content.x + (content.width - w) / 2.0, band_top, w, band_h);
            if let Some(f) = small_frame(engine, &style, &text, rect, TextAlignment::Center, "header") {
                frames.push(f);
            }
        }
        pages[i].frames.extend(frames);
        if show_header && d.header_rule && !text.is_empty() {
            let y = band_top + band_h + 1.0;
            pages[i].column_rules.push((content.x, y, content.x + content.width, y));
        }
    }
}

/// Table of contents lines are `title NBSP leader NBSP number`. The leader is
/// a whole number of dots, so the numbers end at slightly different places.
/// Moves each number flush to the frame's left edge and spreads the leader
/// over the freed space, so every entry spans the full width.
fn align_toc_lines(pages: &mut [PageLayoutBox], meta: &UiMeta, page_part: &[String]) {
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
                if shift.abs() < 0.05 {
                    continue;
                }
                for g in &mut line.glyphs[..=a] {
                    g.x -= shift;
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

fn engine_bottom(page_h: f32, content: PhysicalRect) -> f32 {
    (page_h - (content.y + content.height)).max(10.0)
}

/// Looks up the paragraph and the part by walking the document.
struct ParInfo<'a> {
    node: &'a ParagraphNode,
    part: usize,
}

fn diagnose(
    pages: &[PageLayoutBox],
    doc: &DocumentRoot,
    meta: &UiMeta,
    engine: &TypesettingEngine,
    page_part: &[String],
    part_of_par: &HashMap<NodeId, usize>,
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

    // 1. Engine diagnostics.
    for p in pages {
        for d in &p.diagnostics {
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
                _ => ("בעיית עימוד", "בדוק את העמוד.", "none"),
            };
            let first = page_pars(p).first().copied();
            let pi = first.and_then(|id| part_of_par.get(&id).copied()).unwrap_or(0);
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
                    ("COLUMN_BALANCE_DELTA_EXCEEDED", Some(v)) => format!("הטורים בעמוד נגמרים בהפרש של {v:.0} נקודות (הסף הוא 2)."),
                    ("COLUMN_BALANCE_DELTA_EXCEEDED", None) => "הטורים בעמוד לא נגמרים באותו גובה.".to_string(),
                    ("COLUMN_WIDOW_ORPHAN_RELAXED", _) => "כדי לאזן את הטורים, המנוע התיר שורה בודדת בראש או בסוף טור.".to_string(),
                    _ => d.message.clone(),
                },
                suggestion: suggestion.into(),
                anchor: first.map(|i| i.to_string()),
                anchor_hash: first.and_then(|id| infos.get(&id)).map(|i| text_hash(&i.node.text)),
                part_id: part_id(pi),
                part_name: part_name(pi),
                status: "open".into(),
                waiver_reason: None,
                waiver_scope: None,
                fix: fix.into(),
            });
        }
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
                            "אפשר לשבור את המילה ידנית, או לצמצם את גודל האותיות."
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
                        fix: "none".into(),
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
                    fix: "page_break".into(),
                });
            }
        }
    }

    // 3. Characters no font in the chain can draw.
    let mut fams: HashMap<String, Option<Vec<u8>>> = HashMap::new();
    let chain = |fam: &str| -> Vec<String> {
        vec![fam.to_string(), "Noto Serif Hebrew".into(), "David Libre".into()]
    };
    let mut face_cache: HashMap<String, HashSet<char>> = HashMap::new();
    let page_of = first_page_by_par(pages);
    for (pid, info) in &infos {
        if info.node.text.is_empty() {
            continue;
        }
        let style = doc.paragraph_styles.iter().find(|s| s.id == info.node.style_id);
        let fam = style.map(|s| s.font_family.clone()).unwrap_or_else(|| "Frank Ruhl Libre".into());
        let mut missing: Vec<char> = Vec::new();
        for c in info.node.text.chars().filter(|c| !c.is_whitespace() && !c.is_control()) {
            let mut ok = false;
            for f in chain(&fam) {
                let set = face_cache.entry(f.clone()).or_insert_with(HashSet::new);
                if set.contains(&c) {
                    ok = true;
                    break;
                }
                // lazily load coverage for this char
                let bytes = fams
                    .entry(f.clone())
                    .or_insert_with(|| engine.font_manager.get_font(&f).map(|fd| fd.raw_bytes.to_vec()));
                if let Some(b) = bytes {
                    if let Ok(face) = ttf_parser::Face::parse(b, 0) {
                        if face.glyph_index(c).is_some() {
                            set.insert(c);
                            ok = true;
                            break;
                        }
                    }
                }
            }
            if !ok && !missing.contains(&c) {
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
                fix: "none".into(),
            });
        }
    }
    let _ = (page_part, meta);
    out.sort_by(|a, b| a.page.cmp(&b.page).then(a.id.cmp(&b.id)));
    out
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
/// Furthest a paragraph may be tightened or loosened, in steps.
pub const TIGHT_MAX: i8 = 5;

/// The document as the engine sees it, to measure single paragraphs.
fn prepared(root: &DocumentRoot, meta: &UiMeta) -> DocumentRoot {
    let mut doc = root.clone();
    prepare(&mut doc, meta);
    let _ = prepare_footnotes(&mut doc, meta, None);
    doc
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

pub struct BalanceFix {
    /// Paragraph id, new tightness, start of its text.
    pub changes: Vec<(String, i8, String)>,
    /// Difference left between the column bottoms, in points.
    pub remaining: f32,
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

/// How far a page is from fixed (0 = fixed). For uneven columns, the gap
/// between their bottoms. For a lone line, 100 while it is there, plus the
/// lines left on the page when it is the last one (fewer is better: it can
/// disappear altogether).
fn page_score(lay: &Layout, page: usize, lone: bool) -> f32 {
    if !lone {
        return page_delta(lay, page);
    }
    let Some(p) = lay.pages.get(page) else { return 0.0 };
    let present = lay.diags.iter().any(|d| d.page == page && d.code == LONE_LINE && d.status != "waived");
    let last = page + 1 == lay.pages.len();
    let lines: usize = if last { p.frames.iter().filter(|f| f.frame_id.contains("_col_")).map(|f| f.lines.len()).sum() } else { 0 };
    // Once the line is no longer alone, the columns must still end together.
    if present { 100.0 + lines as f32 } else { page_delta(lay, page) }
}

/// Makes a page's columns end together by tightening or loosening a few
/// paragraphs on it (up to three), each by the least amount that changes its
/// line count. Each round keeps the change that narrows the gap most without
/// new problems or new pages. Paragraphs whose last line is short are tried
/// for tightening first, nearly full ones for loosening.
pub fn solve_balance(root: &DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine, lay: &Layout, page: usize) -> Option<BalanceFix> {
    const ROUNDS: usize = 4;
    const TRIALS: usize = 12;
    lay.pages.get(page)?;
    // A lone line is fixed from this page and the one before it.
    let lone = lay.diags.iter().any(|d| d.page == page && d.code == LONE_LINE && d.status != "waived")
        && !lay.diags.iter().any(|d| d.page == page && d.code == "COLUMN_BALANCE_DELTA_EXCEEDED" && d.status != "waived");
    let first_page = if lone { page.saturating_sub(1) } else { page };
    let code = if lone { LONE_LINE } else { "COLUMN_BALANCE_DELTA_EXCEEDED" };
    let base_problems = other_problems(lay, page, code);
    let base_off = problems_off_page(lay, page);
    // Best state so far that is clean apart from what is left of the problem.
    let mut best_valid: Option<(Vec<(String, i8, String)>, f32)> = None;
    let mut cur_meta = meta.clone();
    let mut cur_lay: Option<Layout> = None;
    let mut delta = page_score(lay, page, lone);
    let mut changes: Vec<(String, i8, String)> = Vec::new();
    for _ in 0..ROUNDS {
        if delta <= 2.0 {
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
        let cands: Vec<(String, f32)> = order
            .iter()
            .filter(|id| on_page.contains(id))
            .map(|id| (id.to_string(), fill_of.get(id).copied().unwrap_or(0.5)))
            .filter(|(id, _)| find_par(root, id).is_some_and(|p| heading_depth(&p.style_id).is_none()))
            .collect();
        let mut tighten = cands.clone();
        tighten.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut loosen = cands;
        loosen.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut trials: Vec<(String, i8)> = Vec::new();
        for i in 0..tighten.len() {
            trials.push((tighten[i].0.clone(), -1));
            trials.push((loosen[i].0.clone(), 1));
        }
        let doc = prepared(root, &cur_meta);
        let mut best: Option<(f32, String, i8, Layout)> = None;
        let mut tried = 0;
        for (id, dir) in trials {
            if tried >= TRIALS {
                break;
            }
            let Some(width) = par_width(l, &id) else { continue };
            let Some(level) = fit_level_in(engine, &doc, &cur_meta, width, &id, dir) else { continue };
            tried += 1;
            let mut m2 = cur_meta.clone();
            m2.par_tight.insert(id.clone(), level);
            let lay2 = compute_layout(root, &m2, engine, 0);
            if lay2.pages.len() > lay.pages.len() || problems_off_page(&lay2, page) > base_off {
                continue;
            }
            let d2 = page_score(&lay2, page, lone);
            if d2 + 0.5 < delta && best.as_ref().is_none_or(|b| d2 < b.0) {
                let done = d2 <= 2.0;
                best = Some((d2, id, level, lay2));
                if done {
                    break;
                }
            }
        }
        let Some((d2, id, level, lay2)) = best else { break };
        cur_meta.par_tight.insert(id.clone(), level);
        let text = find_par(root, &id).map(|p| p.text.chars().take(30).collect()).unwrap_or_default();
        changes.retain(|c| c.0 != id);
        changes.push((id, level, text));
        delta = d2;
        // On the way, the page itself may get worse in another way (one line
        // left after pulling one back); only a clean state is offered.
        if other_problems(&lay2, page, code) <= base_problems && best_valid.as_ref().is_none_or(|b| d2 < b.1) {
            best_valid = Some((changes.clone(), d2));
        }
        cur_lay = Some(lay2);
    }
    best_valid.map(|(changes, remaining)| BalanceFix { changes, remaining })
}
