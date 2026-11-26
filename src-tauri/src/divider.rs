//! Divider (חוצץ) pages: the page between two sections of the running text.
//! By the design (`Design::divider_*`) it holds the section's name alone, or
//! the names of all the book's sections with this one in full ink and the
//! others faded, with a line or an ornament between them; a title over them
//! (the book's name); and a frame around it all, drawn or from the library,
//! which may run off the foot of the page like a tab.

use std::collections::HashSet;

use tok_core::id::{FractionalIndex, NodeId};
use tok_core::model::{DocumentRoot, ParagraphNode};
use tok_core::overrides::PageBreakMode;
use tok_core::styles::{Color, StylePatch, TextAlignment};
use tok_typeset::engine::TypesettingEngine;
use tok_typeset::geometry::{PageLayoutBox, PhysicalRect, PlacedOrnamentBox};
use tok_typeset::multi_flow::SpreadSide;

use crate::design::mm_to_pt;
use crate::layout::DIVIDER;
use crate::meta::{PartMeta, UiMeta};
use crate::pagetpl::PageTpl;

/// Bleed past the trim for a frame run off the page: 3 mm.
const BLEED: f32 = 8.5;

/// Where things go on a divider page, from the text block's top-left corner.
struct Geom {
    /// The frame: x, y, width, height.
    frame: Option<(f32, f32, f32, f32)>,
    /// The lines' indent from each side of the text block.
    side: f32,
    /// Top and bottom of the room for the lines.
    top: f32,
    bottom: f32,
}

fn frame_tpl(meta: &UiMeta) -> Option<PageTpl> {
    let look = meta.design.divider_look.as_str();
    match look {
        "img" => meta.divider_frame.as_ref().map(|f| PageTpl { look: "img".into(), frame_img: Some(f.clone()), ..PageTpl::default() }),
        "soft" | "classic" | "ornate" | "gate" | "rules" => Some(PageTpl { look: look.into(), ..PageTpl::default() }),
        _ => None,
    }
}

fn geom(meta: &UiMeta, content: &PhysicalRect) -> Geom {
    let d = &meta.design;
    let (cw, ch) = (content.width, content.height);
    let Some(tpl) = frame_tpl(meta) else { return Geom { frame: None, side: 0.0, top: 0.0, bottom: ch } };
    let e = crate::pagetpl::reach(meta);
    let pct = if d.divider_frame_width > 0.0 { d.divider_frame_width.clamp(20.0, 100.0) } else { 100.0 };
    let fw = (cw + 2.0 * e) * pct / 100.0;
    let fx = (cw - fw) / 2.0;
    let fy = -e;
    let mut fh = if d.divider_bleed { mm_to_pt(d.page_h) - content.y + e + BLEED } else { ch + 2.0 * e };
    // Run off the page, the frame's foot is cut away with the bleed.
    if d.divider_bleed {
        fh += (crate::pagetpl::padding(&tpl, fw, fh).2 - 12.0).max(0.0);
    }
    let (ps, pt, pb) = crate::pagetpl::padding(&tpl, fw, fh);
    let side = ((fx + ps).max(0.0) + 6.0).min(cw * 0.4);
    let top = (fy + pt).max(0.0);
    let bottom = (fy + fh - pb).min(ch).max((top + 40.0).min(ch));
    Geom { frame: Some((fx, fy, fw, fh)), side, top, bottom }
}

/// The separator between the names, for names of size `s` in a column
/// `w` wide: its width and height.
fn sep_size(meta: &UiMeta, w: f32, s: f32) -> Option<(f32, f32)> {
    let d = &meta.design;
    let sw = w * (if d.divider_sep_size > 0.0 { d.divider_sep_size } else { 55.0 }).clamp(5.0, 100.0) / 100.0;
    match d.divider_sep.as_str() {
        "flourish" => {
            let h = (sw * 24.0 / 200.0).min(s * 0.9);
            Some((h * 200.0 / 24.0, h))
        }
        "orn" if meta.divider_sep_orn.is_some() => {
            let i = meta.divider_sep_orn.as_ref()?;
            let a = if i.w_px == 0 { 0.2 } else { i.h_px as f32 / i.w_px as f32 };
            let h = (sw * a).min(s * 1.6);
            Some((h / a.max(0.01), h))
        }
        "none" => None,
        _ => Some((sw, 8.0)),
    }
}

fn fresh_indices(lo: Option<&FractionalIndex>, hi: Option<&FractionalIndex>, n: usize) -> Vec<FractionalIndex> {
    let mut out: Vec<FractionalIndex> = Vec::with_capacity(n);
    for _ in 0..n {
        let prev = out.last().or(lo);
        let k = FractionalIndex::between(prev, hi).unwrap_or_else(|_| prev.or(hi).cloned().unwrap_or_else(FractionalIndex::initial));
        out.push(k);
    }
    out
}

/// Sets every divider on a page of its own (always a left-hand page) with
/// the lines its design calls for, and the text after it on a new page.
/// Returns the paragraphs that hold the sections' names in a list, between
/// which `place_art` draws the separators.
pub fn set_dividers(doc: &mut DocumentRoot, meta: &UiMeta, content: &PhysicalRect) -> HashSet<NodeId> {
    let d = &meta.design;
    let mut names_ids = HashSet::new();
    let names: Vec<(NodeId, String)> = doc
        .sections
        .iter()
        .filter_map(|s| s.main_flow())
        .flat_map(|f| f.paragraphs.iter())
        .filter(|p| p.style_id == DIVIDER && !p.text.trim().is_empty())
        .map(|p| (p.id, p.text.clone()))
        .collect();
    if names.is_empty() {
        return names_ids;
    }
    // A left-hand page: odd in a book bound on the right.
    let left = if d.binding_right { PageBreakMode::OddPage } else { PageBreakMode::EvenPage };
    let to_side = |p: &mut ParagraphNode, side: PageBreakMode| {
        let o = p.overrides.get_or_insert_with(Default::default);
        o.force_page_break_before = side == PageBreakMode::Page;
        o.page_break_mode = side;
    };

    let style_size = doc.paragraph_styles.iter().find(|s| s.id == DIVIDER).map_or(26.0, |s| s.font_size_pt).max(4.0);
    let g = geom(meta, content);
    let list = d.divider_mode == "list" && names.len() > 1;
    let title = if d.divider_title {
        let t = if d.divider_title_text.trim().is_empty() { meta.cover.title.trim() } else { d.divider_title_text.trim() };
        (!t.is_empty()).then(|| t.to_string())
    } else {
        None
    };
    let text_w = (content.width - 2.0 * g.side).max(40.0);
    let n = if list { names.len() } else { 1 };
    let title_h = if title.is_some() { style_size * 1.3 + style_size * 0.9 } else { 0.0 };
    let avail = (g.bottom - g.top - title_h).max(20.0);
    // The names' size, made smaller until the list fits its room.
    let mut s = if list { if d.divider_list_size > 0.0 { d.divider_list_size } else { (style_size * 0.85).round() } } else { style_size };
    let gap_of = |s: f32| if list { sep_size(meta, text_w, s).map_or(s * 0.6, |(_, h)| h + s * 0.9) } else { 0.0 };
    let block_of = |s: f32| n as f32 * s * 1.3 + (n as f32 - 1.0) * gap_of(s);
    for _ in 0..8 {
        let b = block_of(s);
        if b <= avail || s <= 6.0 {
            break;
        }
        s = (s * (avail / b).max(0.5) * 0.98).max(6.0);
    }
    // The names spread over most of their room, as on a tab, the space
    // between them up to three times their size.
    let mut gap = gap_of(s);
    if list {
        let want = (avail * 0.88 - n as f32 * s * 1.3) / (n as f32 - 1.0);
        gap = gap.max(want.min(gap.max(s * 3.0)));
    }
    let rest = (avail - (n as f32 * s * 1.3 + (n as f32 - 1.0) * gap)).max(0.0);
    // The lines a little above the middle of their room, or under the title.
    let (push, first_gap) = match title {
        Some(_) => (g.top, rest * 0.45),
        None => (g.top + rest * 0.42, 0.0),
    };
    let ink_dim = (d.divider_dim / 100.0).clamp(0.0, 0.95);
    let dim = Color::Rgb { r: ink_dim, g: ink_dim, b: ink_dim };
    let line = |size: Option<f32>, before: f32| StylePatch {
        font_size_pt: size,
        line_height_pt: size.map(|s| (s * 1.3).round()),
        space_before_pt: Some(before),
        space_after_pt: Some(0.0),
        alignment: Some(TextAlignment::Center),
        first_line_indent_pt: Some(0.0),
        indent_start_pt: Some(g.side),
        indent_end_pt: Some(g.side),
        break_before: Some(PageBreakMode::Auto),
        ..Default::default()
    };
    let name_size = list.then_some(s);

    for (si, sec) in doc.sections.iter_mut().enumerate() {
        let pm: PartMeta = meta.parts.get(&sec.id.to_string()).cloned().unwrap_or_default();
        // The text after a divider opens on a left-hand page when chapters
        // or this part are set to open there; otherwise on the next page.
        let after = if d.chapter_side == "left" || pm.start_odd { left } else { PageBreakMode::Page };
        let mut opens_part = false;
        let Some(flow) = sec.main_flow_mut() else { continue };
        let pars = &mut flow.paragraphs;
        let mut i = 0;
        while i < pars.len() {
            if pars[i].style_id != DIVIDER || pars[i].text.trim().is_empty() {
                i += 1;
                continue;
            }
            if let Some(next) = pars.get_mut(i + 1) {
                to_side(next, after);
            }
            let cur = pars[i].id;
            let at = names.iter().position(|(id, _)| *id == cur).unwrap_or(0);
            // What comes before this divider's own line on its page, and after it.
            let mut before: Vec<ParagraphNode> = Vec::new();
            let mut later: Vec<ParagraphNode> = Vec::new();
            // The space above it, as a line of its own: space before a
            // paragraph is dropped at the top of a page.
            let mut spacer = ParagraphNode::new(FractionalIndex::initial(), DIVIDER, "\u{200B}");
            spacer.style_patches.push(StylePatch {
                line_height_pt: Some(push.max(1.0)),
                font_size_pt: Some(2.0),
                space_before_pt: Some(0.0),
                space_after_pt: Some(0.0),
                ..Default::default()
            });
            // A divider always stands on a left-hand page.
            if i > 0 {
                to_side(&mut spacer, left);
            } else {
                opens_part = true;
            }
            before.push(spacer);
            if let Some(t) = title.as_deref() {
                let mut p = ParagraphNode::new(FractionalIndex::initial(), DIVIDER, t);
                p.style_patches.push(line(Some(style_size), 0.0));
                before.push(p);
            }
            let shown: Vec<usize> = if list { (0..names.len()).collect() } else { vec![at] };
            for (k, &j) in shown.iter().enumerate() {
                let sp = if k == 0 { first_gap } else { gap };
                if j == at {
                    pars[i].overrides = None;
                    pars[i].style_patches.push(line(name_size, sp));
                    if list {
                        names_ids.insert(cur);
                    }
                    continue;
                }
                let mut p = ParagraphNode::new(FractionalIndex::initial(), DIVIDER, &names[j].1);
                let mut patch = line(name_size, sp);
                patch.color = Some(dim.clone());
                p.style_patches.push(patch);
                names_ids.insert(p.id);
                if j < at {
                    before.push(p);
                } else {
                    later.push(p);
                }
            }
            let ks = fresh_indices(if i > 0 { Some(&pars[i - 1].index) } else { None }, Some(&pars[i].index), before.len());
            for (p, k) in before.iter_mut().zip(ks) {
                p.index = k;
            }
            let ks = fresh_indices(Some(&pars[i].index), pars.get(i + 1).map(|p| &p.index), later.len());
            for (p, k) in later.iter_mut().zip(ks) {
                p.index = k;
            }
            let (nb, nl) = (before.len(), later.len());
            pars.splice(i + 1..i + 1, later);
            pars.splice(i..i, before);
            i += nb + 1 + nl;
        }
        if opens_part && si > 0 {
            sec.page_break_mode = left;
            sec.start_on_odd_page = left == PageBreakMode::OddPage;
        }
    }
    names_ids
}

/// Draws on each divider page its frame (under everything) and the
/// separators between the names of a list.
pub fn place_art(pages: &mut [PageLayoutBox], at: &HashSet<usize>, names: &HashSet<NodeId>, meta: &UiMeta, engine: &TypesettingEngine) {
    let ink = Color::Rgb { r: 0.0, g: 0.0, b: 0.0 };
    for &i in at {
        let Some(p) = pages.get_mut(i) else { continue };
        let side = if p.page_index % 2 == 0 { SpreadSide::Recto } else { SpreadSide::Verso };
        let content = engine.content_rect_for_side(side);
        let g = geom(meta, &content);
        // The separators: halfway between the ink of one name and the next.
        let mut rows: Vec<(NodeId, f32, f32, f32)> = Vec::new(); // id, top, bottom, size
        for f in &p.frames {
            if f.flow_id == "header" {
                continue;
            }
            for l in &f.lines {
                let Some(id) = l.paragraph_id.filter(|id| names.contains(id)) else { continue };
                let base = f.rect.y + l.baseline_y;
                let s = l.height / 1.3;
                let (top, bottom) = (base - s * 0.68, base + s * 0.06);
                match rows.last_mut() {
                    Some(r) if r.0 == id => r.2 = bottom,
                    _ => rows.push((id, top, bottom, s)),
                }
            }
        }
        rows.sort_by(|a, b| a.1.total_cmp(&b.1));
        let text_w = (content.width - 2.0 * g.side).max(40.0);
        let cx = content.x + content.width / 2.0;
        for w in rows.windows(2) {
            let Some((sw, sh)) = sep_size(meta, text_w, w[0].3) else { break };
            let cy = (w[0].2 + w[1].1) / 2.0;
            let r = PhysicalRect::new(cx - sw / 2.0, cy - sh / 2.0, sw, sh);
            match (meta.design.divider_sep.as_str(), meta.divider_sep_orn.as_ref()) {
                ("orn", Some(im)) if !crate::libpack::is_vector(&im.asset) => p.images.push(crate::pagetpl::picture(im.asset.clone(), r, (im.w_px, im.h_px))),
                ("orn", Some(im)) => p.ornaments.push(PlacedOrnamentBox { ornament_id: "divider-sep".into(), asset_path: Some(format!("{}{}", crate::pagetpl::LIB_PREFIX, im.asset)), rect: r, color: ink.clone() }),
                ("flourish", _) => p.ornaments.push(PlacedOrnamentBox { ornament_id: "flourish".into(), asset_path: Some("tpl/orn/flourish".into()), rect: r, color: ink.clone() }),
                _ => p.ornaments.push(PlacedOrnamentBox {
                    ornament_id: "divider-sep".into(),
                    asset_path: Some(crate::pagetpl::note_sep_path("single", "none", "diamond", 0.5, 0.0, 0.0, sw, sh)),
                    rect: r,
                    color: ink.clone(),
                }),
            }
        }
        // The frame, under everything else on the page.
        let (Some((fx, fy, fw, fh)), Some(tpl)) = (g.frame, frame_tpl(meta)) else { continue };
        let r = PhysicalRect::new(content.x + fx, content.y + fy, fw, fh);
        match tpl.frame_img.as_ref() {
            Some(im) => crate::pagetpl::place_frame(p, im, r),
            None => p.ornaments.insert(
                0,
                PlacedOrnamentBox {
                    ornament_id: format!("frame-{}", tpl.look),
                    asset_path: Some(format!("tpl/frame/{}/{:.2}x{:.2}", tpl.look, r.width, r.height)),
                    rect: r,
                    color: ink.clone(),
                },
            ),
        }
    }
}
