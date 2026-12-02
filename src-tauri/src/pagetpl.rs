//! Ready-made pages: "in memory of" (לעילוי נשמת) and dedications. A part
//! with a template is not typed: its lines come from a form, and the page is
//! built from them in the chosen look: a frame drawn around the text block,
//! an ornament (an oil lamp, a candle, a crown, a flourish), the lines set in
//! the sizes their role calls for and centered on the page.

use serde::{Deserialize, Serialize};
use tok_core::id::FractionalIndex;
use tok_core::model::{DocumentRoot, OrnamentPlacement, OrnamentRef, ParagraphNode};
use tok_core::spans::TextSpan;
use tok_core::styles::{CharacterFormat, ColumnSpanMode, StylePatch, TextAlignment};
use tok_typeset::engine::TypesettingEngine;
use tok_typeset::geometry::{PageLayoutBox, PhysicalRect, PlacedImageBox, PlacedOrnamentBox};
use tok_typeset::multi_flow::SpreadSide;

use crate::design::mm_to_pt;
use crate::library::LibImg;
use crate::meta::UiMeta;

// ------------------------------------------------------------------ model

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TplLine {
    /// What the line is: its size and font come from it (see `role_style`).
    pub role: String,
    pub text: String,
    /// The small words before and after a name: "רבי" ... "זצ״ל".
    pub pre: String,
    pub suf: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PageTpl {
    /// ilui | ilui_isha | ilui_zug | hakdasha | nedava
    pub kind: String,
    /// classic | ornate | gate | soft | rules | none | img (`frame_img`)
    pub look: String,
    /// ner | candle | crown | flourish | none | img (`orn_img`)
    pub ornament: String,
    pub lines: Vec<TplLine>,
    /// A frame from the ornaments library.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_img: Option<LibImg>,
    /// An ornament from the ornaments library.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orn_img: Option<LibImg>,
}

impl Default for PageTpl {
    fn default() -> Self {
        Self::new("ilui")
    }
}

impl PageTpl {
    pub fn new(kind: &str) -> Self {
        let k = kind_of(kind);
        Self {
            kind: k.id.into(),
            look: k.look.into(),
            ornament: k.ornament.into(),
            lines: k.lines.iter().map(|l| TplLine { role: l.role.into(), text: l.text.into(), pre: l.pre.into(), suf: l.suf.into() }).collect(),
            frame_img: None,
            orn_img: None,
        }
    }
}

// ---------------------------------------------------------------- catalog

pub struct LineSpec {
    pub role: &'static str,
    pub label: &'static str,
    pub text: &'static str,
    pub pre: &'static str,
    pub suf: &'static str,
}

const fn l(role: &'static str, label: &'static str, text: &'static str) -> LineSpec {
    LineSpec { role, label, text, pre: "", suf: "" }
}
const fn n(label: &'static str, pre: &'static str, text: &'static str, suf: &'static str) -> LineSpec {
    LineSpec { role: "name", label, text, pre, suf }
}

pub struct KindSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub look: &'static str,
    pub ornament: &'static str,
    pub lines: &'static [LineSpec],
}

pub const KINDS: &[KindSpec] = &[
    KindSpec {
        id: "ilui",
        name: "לעילוי נשמת איש",
        look: "soft",
        ornament: "ner",
        lines: &[
            l("top", "שורת פתיחה", "ספר זה יוצא לאור"),
            l("intro", "כותרת", "לעילוי נשמת"),
            l("honor", "תואר", "הרב החסיד ירא ושלם"),
            n("שם", "רבי", "פלוני בן פלוני", "זצ״ל"),
            l("praise", "דברי שבח", "איש האשכולות ענוותן כהלל, עבד את בוראו באמת ובתמים\nלא פסק פומיה מגירסא, והיה עמל בתורה לילות כימים"),
            l("relation", "קרבה", "אביו של המחבר שליט״א"),
            l("date", "תאריך פטירה", "נלב״ע ביום כ״ג לחודש שבט תשפ״ה"),
            l("closing", "חתימה", "ת.נ.צ.ב.ה."),
        ],
    },
    KindSpec {
        id: "ilui_isha",
        name: "לעילוי נשמת אשה",
        look: "ornate",
        ornament: "candle",
        lines: &[
            l("intro", "כותרת", "לעילוי נשמת"),
            l("honor", "תואר", "האשה החשובה, אשת חיל עטרת בעלה"),
            n("שם", "מרת", "פלונית בת פלוני", "ע״ה"),
            l("praise", "דברי שבח", "ביתה היה פתוח לרווחה, וכל ימיה עסקה בחסד ובצדקה\nומסרה נפשה לגדל את ילדיה לתורה ולמעשים טובים"),
            l("quote", "פסוק", "רבות בנות עשו חיל ואת עלית על כולנה"),
            l("date", "תאריך פטירה", "נלב״ע ביום ה׳ לחודש אדר תשפ״ד"),
            l("closing", "חתימה", "ת.נ.צ.ב.ה."),
        ],
    },
    KindSpec {
        id: "ilui_zug",
        name: "לעילוי נשמת הורים",
        look: "classic",
        ornament: "ner",
        lines: &[
            l("intro", "כותרת", "לעילוי נשמת"),
            l("honor", "תואר", "הורינו היקרים"),
            n("שם ראשון", "ר׳", "פלוני בן פלוני", "ז״ל"),
            l("date", "תאריך פטירה", "נלב״ע ביום י״ב בניסן תשע״ח"),
            l("joiner", "מחבר בין השמות", "ורעייתו"),
            n("שם שני", "מרת", "פלונית בת פלוני", "ע״ה"),
            l("date", "תאריך פטירה", "נלב״ע ביום ג׳ בתמוז תשפ״א"),
            l("praise", "דברי שבח", "שגידלו את ילדיהם לתורה ולמעשים טובים\nבמסירות נפש ובאהבה רבה"),
            l("sign", "חתימה של המנציחים", "הונצח על ידי בניהם ובנותיהם"),
            l("closing", "חתימה", "ת.נ.צ.ב.ה."),
        ],
    },
    KindSpec {
        id: "hakdasha",
        name: "הקדשה",
        look: "gate",
        ornament: "crown",
        lines: &[
            l("top", "שורת פתיחה", "ספר זה מוקדש"),
            l("body", "פתיחה", "באהבה ובהכרת הטוב עמוקה"),
            l("honor", "תואר", "לכבוד מורי ורבי"),
            n("שם", "הגאון רבי", "פלוני", "שליט״א"),
            l("praise", "דברי שבח", "אשר האיר את עיני בתורה, והדריכני בדרך ה׳\nבמסירות ובאהבה רבה"),
            l("blessing", "ברכה", "יהי רצון שיזכה להמשיך להגדיל תורה ולהאדירה, מתוך בריות גופא ונהורא מעליא, עד ביאת גואל צדק"),
            l("sign", "חתימה", "תלמידו המחבר"),
        ],
    },
    KindSpec {
        id: "nedava",
        name: "נדבה ולזכות",
        look: "rules",
        ornament: "flourish",
        lines: &[
            l("top", "שורת פתיחה", "הספר יוצא לאור"),
            l("body", "פתיחה", "בסיוע ובנדבת לבו הטוב של"),
            n("שם", "הרה״ח ר׳", "פלוני פלוני", "הי״ו"),
            l("joiner", "המשך", "ורעייתו מרת פלונית תחי׳"),
            l("blessing", "ברכה", "יזכו לרוב נחת דקדושה מכל יוצאי חלציהם, ויתברכו בכל מילי דמיטב, בבני חיי ומזוני רוויחי"),
        ],
    },
];

pub fn kind_of(id: &str) -> &'static KindSpec {
    KINDS.iter().find(|k| k.id == id).unwrap_or(&KINDS[0])
}

pub const LOOKS: &[(&str, &str)] = &[
    ("soft", "עדין"),
    ("classic", "קלאסי"),
    ("ornate", "עיטורים"),
    ("gate", "שער"),
    ("rules", "קווים"),
    ("none", "בלי מסגרת"),
];

pub const ORNAMENTS: &[(&str, &str)] = &[
    ("ner", "נר נשמה"),
    ("candle", "נר"),
    ("crown", "כתר תורה"),
    ("flourish", "עיטור"),
    ("none", "בלי"),
];

/// What the form shows: the kinds with their default lines and labels, the looks, the ornaments.
#[derive(Serialize)]
pub struct Catalog {
    kinds: Vec<KindOut>,
    looks: Vec<(String, String)>,
    ornaments: Vec<(String, String)>,
}
#[derive(Serialize)]
struct KindOut {
    id: String,
    name: String,
    lines: Vec<LineOut>,
}
#[derive(Serialize)]
struct LineOut {
    role: String,
    label: String,
}

pub fn catalog() -> Catalog {
    Catalog {
        kinds: KINDS
            .iter()
            .map(|k| KindOut {
                id: k.id.into(),
                name: k.name.into(),
                lines: k.lines.iter().map(|l| LineOut { role: l.role.into(), label: l.label.into() }).collect(),
            })
            .collect(),
        looks: LOOKS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
        ornaments: ORNAMENTS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
    }
}

// ------------------------------------------------------------- typography

const FRANK: &str = "Frank Ruhl Libre";
const DAVID: &str = "David Libre";
const RASHI: &str = "Noto Rashi Hebrew";

/// Font, size, bold, space before (pt, before scaling), leading factor, tracking.
fn role_style(role: &str) -> (&'static str, f32, bool, f32, f32, f32) {
    match role {
        "top" => (FRANK, 13.0, true, 0.0, 1.35, 0.02),
        "intro" => (FRANK, 21.0, true, 6.0, 1.3, 0.04),
        "honor" => (FRANK, 12.5, true, 14.0, 1.35, 0.0),
        "name" => (FRANK, 30.0, true, 4.0, 1.25, 0.0),
        "joiner" => (FRANK, 14.0, false, 8.0, 1.35, 0.0),
        "praise" => (DAVID, 13.0, false, 16.0, 1.45, 0.0),
        "quote" => (RASHI, 12.5, false, 12.0, 1.45, 0.0),
        "relation" => (DAVID, 13.0, false, 14.0, 1.4, 0.0),
        "date" => (DAVID, 13.0, false, 8.0, 1.4, 0.0),
        "body" => (DAVID, 14.0, false, 8.0, 1.4, 0.0),
        "blessing" => (RASHI, 12.5, false, 16.0, 1.5, 0.0),
        "sign" => (FRANK, 13.0, true, 18.0, 1.35, 0.0),
        "closing" => (FRANK, 17.0, true, 20.0, 1.3, 0.12),
        _ => (DAVID, 13.0, false, 8.0, 1.4, 0.0),
    }
}

fn next_idx(idx: &mut Option<FractionalIndex>) -> FractionalIndex {
    let next = FractionalIndex::between(idx.as_ref(), None).unwrap_or_else(|_| FractionalIndex::initial());
    *idx = Some(next.clone());
    next
}

fn styled(text: &str, role: &str, s: f32, side: f32, first: bool, idx: &mut Option<FractionalIndex>) -> ParagraphNode {
    let (font, size, bold, before, lead, track) = role_style(role);
    let size = size * s;
    let mut p = ParagraphNode::new(next_idx(idx), "copyright", text);
    p.style_patches.push(StylePatch {
        font_family: Some(font.into()),
        font_size_pt: Some(size),
        line_height_pt: Some((size * lead).max(size + 1.0)),
        alignment: Some(TextAlignment::Center),
        font_weight: Some(if bold { 700 } else { 400 }),
        tracking_em: if track > 0.0 { Some(track) } else { None },
        space_before_pt: Some(if first { 0.0 } else { before * s }),
        space_after_pt: Some(0.0),
        first_line_indent_pt: Some(0.0),
        indent_start_pt: Some(side),
        indent_end_pt: Some(side),
        ..Default::default()
    });
    p
}

/// Height over width of a library picture.
fn img_aspect(i: &LibImg) -> f32 {
    if i.w_px == 0 {
        1.0
    } else {
        i.h_px as f32 / i.w_px as f32
    }
}

/// Where the ornament goes: "top" (over the lines), "name" (after the
/// name, a divider) or "bottom".
fn slot(t: &PageTpl) -> &'static str {
    match t.ornament.as_str() {
        "crown" => "top",
        "flourish" => "name",
        "ner" | "candle" => "bottom",
        "img" => match t.orn_img.as_ref() {
            // A wide, low picture reads as a divider.
            Some(i) if img_aspect(i) < 0.34 => "name",
            Some(_) => "bottom",
            None => "",
        },
        _ => "",
    }
}

/// Ornament size (width, height in pt) for a text block `w` wide.
fn ornament_size(t: &PageTpl, w: f32, s: f32) -> (f32, f32) {
    let id = t.ornament.as_str();
    if let (true, Some(i)) = (id == "img", t.orn_img.as_ref()) {
        let a = img_aspect(i);
        // Wide pictures as wide as a divider; tall ones kept to a modest height.
        let fw = if a < 0.34 { 0.5 } else { (0.3 / a.max(0.5)).min(0.36) };
        let width = (w * fw * s.clamp(0.6, 1.0)).max(12.0);
        return (width, width * a);
    }
    let (fw, aspect) = match id {
        "ner" => (0.34, 110.0 / 120.0),
        "candle" => (0.13, 130.0 / 60.0),
        "crown" => (0.26, 80.0 / 140.0),
        "flourish" => (0.5, 24.0 / 200.0),
        _ => (0.3, 1.0),
    };
    let width = (w * fw * s.clamp(0.6, 1.0)).max(12.0);
    (width, width * aspect)
}

fn ornament_par(t: &PageTpl, w: f32, s: f32, space: f32, idx: &mut Option<FractionalIndex>) -> ParagraphNode {
    let id = t.ornament.as_str();
    let (ow, oh) = ornament_size(t, w, s);
    // A library picture: the engine places it as an ornament, and
    // `add_frames` puts the picture in its place.
    let asset = match (id, t.orn_img.as_ref()) {
        ("img", Some(i)) => format!("{LIB}{}", i.asset),
        _ => format!("tpl/orn/{id}"),
    };
    let mut p = ParagraphNode::new(next_idx(idx), "copyright", "");
    p.style_patches.push(StylePatch { space_before_pt: Some(space), space_after_pt: Some(0.0), ..Default::default() });
    p.ornament = Some(OrnamentRef {
        ornament_id: id.into(),
        asset_path: Some(asset),
        width_pt: ow,
        height_pt: oh,
        color: None,
        placement: OrnamentPlacement::AfterParagraph,
    });
    p
}

/// The page's lines as paragraphs, at scale `s`, inset `side` from the text block.
fn build(t: &PageTpl, s: f32, side: f32, text_w: f32) -> Vec<ParagraphNode> {
    let mut idx = None;
    let mut out = Vec::new();
    let at = slot(t);
    if at == "top" {
        out.push(ornament_par(t, text_w, s, 0.0, &mut idx));
    }
    let mut placed_flourish = false;
    for line in &t.lines {
        let has_name = line.role == "name" && !(line.text.trim().is_empty() && line.pre.trim().is_empty() && line.suf.trim().is_empty());
        if line.role == "name" {
            if !has_name {
                continue;
            }
            let (pre, name, suf) = (line.pre.trim(), line.text.trim(), line.suf.trim());
            let mut text = String::new();
            let mut spans = Vec::new();
            let (_, size, ..) = role_style("name");
            let small = CharacterFormat { font_size_pt: Some(size * s * 0.48), font_weight: Some(700), ..Default::default() };
            if !pre.is_empty() {
                spans.push(TextSpan::new(0, pre.chars().count(), small.clone()));
                text.push_str(pre);
                text.push(' ');
            }
            text.push_str(name);
            if !suf.is_empty() {
                text.push(' ');
                let a = text.chars().count();
                text.push_str(suf);
                spans.push(TextSpan::new(a, a + suf.chars().count(), small.clone()));
            }
            let mut p = styled(&text, "name", s, side, out.is_empty(), &mut idx);
            let nchars = p.text.chars().count();
            p.spans = tok_core::spans::normalize_spans(spans, nchars);
            out.push(p);
            if at == "name" && !placed_flourish {
                out.push(ornament_par(t, text_w, s, 6.0 * s, &mut idx));
                placed_flourish = true;
            }
            continue;
        }
        let rows: Vec<&str> = line.text.lines().map(str::trim).filter(|r| !r.is_empty()).collect();
        for (i, r) in rows.iter().enumerate() {
            let mut p = styled(r, &line.role, s, side, out.is_empty(), &mut idx);
            if i > 0 {
                if let Some(patch) = p.style_patches.last_mut() {
                    patch.space_before_pt = Some(0.0);
                }
            }
            out.push(p);
        }
    }
    if at == "name" && !placed_flourish {
        out.push(ornament_par(t, text_w, s, 14.0 * s, &mut idx));
    }
    if at == "bottom" {
        out.push(ornament_par(t, text_w, s, 18.0 * s, &mut idx));
    }
    out
}

// --------------------------------------------------------------- geometry

/// How far the frame reaches out from the text block into the margins.
pub(crate) fn reach(meta: &UiMeta) -> f32 {
    let d = &meta.design;
    let least = d.margin_top.min(d.margin_bottom).min(d.margin_inner).min(d.margin_outer);
    mm_to_pt((least - 7.0).clamp(0.0, 7.0))
}

/// Room the frame's drawing takes inside it: (side, top, bottom), in pt.
pub(crate) fn padding(t: &PageTpl, w: f32, h: f32) -> (f32, f32, f32) {
    match t.look.as_str() {
        "img" => match t.frame_img.as_ref().and_then(|i| i.inset.map(|k| (k * w.min(h), i.inset_tb))) {
            // A gate from the program's library: its head and foot are deeper.
            Some((s, Some([top, bottom]))) => (s + 10.0, top * w.min(h) + 12.0, bottom * w.min(h) + 12.0),
            // A frame from the program's library, built for this size.
            Some((s, None)) => (s + 10.0, s + 12.0, s + 12.0),
            None => match t.frame_img.as_ref().and_then(|i| i.opening) {
            // The picture's own empty middle, and a little air inside it.
            Some([l, top, r, b]) => (l.max(1.0 - r) * w + 10.0, top * h + 12.0, (1.0 - b) * h + 12.0),
            None => (0.12 * w, 0.12 * h, 0.12 * h),
            },
        },
        "classic" => (26.0, 30.0, 30.0),
        "ornate" => (34.0, 40.0, 40.0),
        "soft" => (30.0, 34.0, 34.0),
        "gate" => {
            let g = gate_geometry(w, h);
            (g.inner_side + 12.0, g.text_top, g.text_bottom)
        }
        "rules" => (6.0, 26.0, 26.0),
        _ => (0.0, 0.0, 0.0),
    }
}

fn frame_rect(content: &PhysicalRect, e: f32) -> PhysicalRect {
    PhysicalRect { x: content.x - e, y: content.y - e, width: content.width + 2.0 * e, height: content.height + 2.0 * e }
}

/// How far the title page's frame keeps from the trim, so that no part of
/// it is cut away: 6 mm.
const COVER_FRAME_SAFE_MM: f32 = 6.0;

/// Bleed past the trim for the title page's frame run off the page: 3 mm.
const COVER_FRAME_BLEED_MM: f32 = 3.0;

/// The title page's frame: over the whole page (not inside the margins, as
/// the other pages' frames are), a little in from its edges, or past them
/// into the bleed when asked.
fn cover_frame_rect(meta: &UiMeta) -> PhysicalRect {
    let d = &meta.design;
    let s = if meta.cover.frame_bleed { -mm_to_pt(COVER_FRAME_BLEED_MM) } else { mm_to_pt(COVER_FRAME_SAFE_MM) };
    let (w, h) = (mm_to_pt(d.page_w), mm_to_pt(d.page_h));
    PhysicalRect { x: s, y: s, width: (w - 2.0 * s).max(1.0), height: (h - 2.0 * s).max(1.0) }
}

/// Where the title page's lines may go inside its frame `f`: (top from the
/// text block's top, height, indent on each side), all kept in the text block.
fn cover_text_area(meta: &UiMeta, content: &PhysicalRect, f: &LibImg) -> (f32, f32, f32) {
    let frame = cover_frame_rect(meta);
    let tpl = PageTpl { look: "img".into(), frame_img: Some(f.clone()), ..PageTpl::default() };
    let (pad_side, pad_top, pad_bottom) = padding(&tpl, frame.width, frame.height);
    let top = (frame.y + pad_top).max(content.y);
    let bottom = (frame.y + frame.height - pad_bottom).min(content.y + content.height);
    let left = frame.x + pad_side - content.x;
    let right = (content.x + content.width) - (frame.x + frame.width - pad_side);
    let side = left.max(right).max(0.0) + 6.0;
    (top - content.y, (bottom - top).max(40.0), side)
}

/// Top of the text and bottom of its last line on the first page, from content top.
fn measure(engine: &TypesettingEngine, doc: &DocumentRoot, content: &PhysicalRect) -> Option<(f32, f32, usize)> {
    let pages = engine.typeset_document(doc);
    let p = pages.iter().find(|p| !p.is_blank)?;
    let mut top = f32::MAX;
    let mut bottom = f32::MIN;
    for f in &p.frames {
        for line in &f.lines {
            let base = f.rect.y + line.baseline_y;
            top = top.min(base - line.height * 0.78);
            bottom = bottom.max(base + line.height * 0.22);
        }
    }
    (top < bottom).then(|| (top - content.y, bottom - content.y, pages.iter().filter(|p| !p.is_blank).count()))
}

/// Puts the generated lines in place of every template part's own text,
/// sized to fit inside its frame and centered between the frame's top and bottom.
pub fn fill(doc: &mut DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine) {
    let content = engine.content_rect_for_side(SpreadSide::Recto);
    let e = reach(meta);
    let frame = frame_rect(&content, e);
    for i in 0..doc.sections.len() {
        let id = doc.sections[i].id.to_string();
        let Some(t) = meta.parts.get(&id).and_then(|m| m.page.clone()) else { continue };
        let (pad_side, pad_top, pad_bottom) = padding(&t, frame.width, frame.height);
        let side = (pad_side - e).max(0.0) + 6.0;
        let text_w = (content.width - 2.0 * side).max(40.0);
        let start = (pad_top - e).max(0.0);
        let avail = (frame.height - pad_top - pad_bottom).max(40.0);
        // Larger pages get larger letters, within reason.
        let mut s = (content.width / 300.0).clamp(0.75, 1.35);
        let mut pars = build(&t, s, side, text_w);
        let mut used = (0.0, 0.0);
        for _ in 0..5 {
            let mut mini = doc.clone();
            let mut sec = mini.sections[i].clone();
            if let Some(f) = sec.main_flow_mut() {
                f.paragraphs = pars.clone();
            }
            sec.flows.retain(|f| f.flow_type == tok_core::model::FlowType::Main);
            mini.sections = vec![sec];
            let Some((top, bottom, n)) = measure(engine, &mini, &content) else { break };
            used = (top, bottom);
            let h = bottom - top;
            if n <= 1 && h <= avail {
                break;
            }
            let k = if n > 1 { 0.8 } else { (avail / h * 0.97).min(0.95) };
            s = (s * k).max(0.4);
            pars = build(&t, s, side, text_w);
        }
        // An invisible first line as tall as the space above the block
        // (space at the top of a page is dropped).
        let (top, bottom) = used;
        let h = (bottom - top).max(0.0);
        let push = start + ((avail - h) / 2.0).max(0.0) - top;
        if push > 1.0 {
            let mut idx = None;
            let mut spacer = ParagraphNode::new(next_idx(&mut idx), "copyright", "\u{200B}");
            spacer.style_patches.push(StylePatch {
                line_height_pt: Some(push),
                font_size_pt: Some(2.0),
                space_before_pt: Some(0.0),
                space_after_pt: Some(0.0),
                ..Default::default()
            });
            pars.insert(0, spacer);
            let mut idx = None;
            for p in pars.iter_mut() {
                p.index = next_idx(&mut idx);
            }
        }
        let sec = &mut doc.sections[i];
        sec.flows.retain(|f| f.flow_type == tok_core::model::FlowType::Main);
        if let Some(f) = sec.main_flow_mut() {
            f.paragraphs = pars;
        }
    }
}

/// Draws the frame on each page of a template part, under everything else.
pub fn add_frames(pages: &mut [PageLayoutBox], page_part: &[String], meta: &UiMeta, engine: &TypesettingEngine) {
    let e = reach(meta);
    for (i, p) in pages.iter_mut().enumerate() {
        if p.is_blank {
            continue;
        }
        let t = page_part.get(i).and_then(|id| meta.parts.get(id)).and_then(|m| m.page.as_ref());
        // Library ornaments: the picture where the engine put the ornament.
        let mut k = 0;
        while k < p.ornaments.len() {
            let Some(asset) = p.ornaments[k].asset_path.as_deref().and_then(|a| a.strip_prefix(LIB)).map(str::to_string) else {
                k += 1;
                continue;
            };
            // A drawing from the program's library stays a drawing (vector),
            // in the room left once the space to its heading is taken off.
            if crate::libpack::is_vector(&asset) {
                let id = p.ornaments[k].ornament_id.clone();
                p.ornaments[k].rect = gapped(&id, p.ornaments[k].rect);
                k += 1;
                continue;
            }
            let o = p.ornaments.remove(k);
            let px = lib_px(meta, &asset);
            p.images.push(picture(asset, gapped(&o.ornament_id, o.rect), px));
        }
        // The title page's frame.
        let is_cover = page_part.get(i).and_then(|id| meta.parts.get(id)).is_some_and(|m| m.kind == "cover");
        if is_cover && meta.cover.image.is_some() {
            continue;
        }
        if let (true, Some(im)) = (is_cover, meta.cover.frame.as_ref()) {
            place_frame(p, im, cover_frame_rect(meta));
            continue;
        }
        let Some(t) = t else { continue };
        if let ("img", Some(im)) = (t.look.as_str(), t.frame_img.as_ref()) {
            let side = if p.page_index % 2 == 0 { SpreadSide::Recto } else { SpreadSide::Verso };
            let r = frame_rect(&engine.content_rect_for_side(side), e);
            place_frame(p, im, r);
            continue;
        }
        if t.look == "none" || t.look == "img" {
            continue;
        }
        let side = if p.page_index % 2 == 0 { SpreadSide::Recto } else { SpreadSide::Verso };
        let r = frame_rect(&engine.content_rect_for_side(side), e);
        p.ornaments.insert(
            0,
            PlacedOrnamentBox {
                ornament_id: format!("frame-{}", t.look),
                asset_path: Some(format!("tpl/frame/{}/{:.2}x{:.2}", t.look, r.width, r.height)),
                rect: r,
                color: tok_core::styles::Color::Rgb { r: 0.0, g: 0.0, b: 0.0 },
            },
        );
    }
}

/// A library frame under everything on the page: a picture, or a frame from
/// the program's library drawn for this size.
pub(crate) fn place_frame(p: &mut PageLayoutBox, im: &LibImg, r: PhysicalRect) {
    if crate::libpack::is_vector(&im.asset) {
        p.ornaments.insert(
            0,
            PlacedOrnamentBox {
                ornament_id: "libframe".into(),
                asset_path: Some(format!("{LIBFRAME}{}/{:.2}x{:.2}", im.asset, r.width, r.height)),
                rect: r,
                color: tok_core::styles::Color::Rgb { r: 0.0, g: 0.0, b: 0.0 },
            },
        );
    } else {
        // First, so it is drawn under any other picture on the page.
        p.images.insert(0, picture(im.asset.clone(), r, (im.w_px, im.h_px)));
    }
}

/// Prefix of an ornament's asset path that stands for a library picture.
const LIB: &str = "lib/";
/// Prefix of a frame from the program's library, with the size it is drawn for.
const LIBFRAME: &str = "libframe/";
/// Prefix of a drawing from the library turned left for right.
pub const LIBFLIP: &str = "libflip/";
/// Prefix of a library picture, as an ornament's asset path.
pub const LIB_PREFIX: &str = LIB;

/// The book asset an ornament's drawing comes from (a drawing from the
/// program's library), if any.
pub fn book_asset_of(path: &str) -> Option<&str> {
    if let Some(a) = path.strip_prefix(LIB).or_else(|| path.strip_prefix(LIBFLIP)) {
        return crate::libpack::is_vector(a).then_some(a);
    }
    path.strip_prefix(LIBFRAME).and_then(|r| r.rsplit_once('/')).map(|(a, _)| a)
}

/// The SVG for an ornament's asset path, the book's own drawings included.
pub fn svg_for_book(path: &str, assets: &std::collections::HashMap<String, Vec<u8>>) -> Option<String> {
    let text = |a: &str| assets.get(a).and_then(|b| String::from_utf8(b.clone()).ok());
    if let Some(a) = path.strip_prefix(LIB) {
        return crate::libpack::is_vector(a).then(|| text(a)).flatten();
    }
    if let Some(a) = path.strip_prefix(LIBFLIP) {
        return crate::libpack::is_vector(a).then(|| text(a)).flatten().map(|t| crate::libpack::mirror(&t));
    }
    if let Some(rest) = path.strip_prefix(LIBFRAME) {
        let (a, size) = rest.rsplit_once('/')?;
        let (w, h) = size.split_once('x')?;
        return Some(crate::libpack::compose(&text(a)?, w.parse().ok()?, h.parse().ok()?));
    }
    svg_for(path)
}

/// The picture's place in the room kept for an ornament with space to its
/// heading ("img:<gap>:top" keeps the space above the picture, ":bottom"
/// below it).
fn gapped(id: &str, mut r: PhysicalRect) -> PhysicalRect {
    let mut it = id.split(':');
    let (Some("img"), Some(g), Some(side)) = (it.next(), it.next().and_then(|g| g.parse::<f32>().ok()), it.next()) else { return r };
    let g = g.min(r.height - 1.0).max(0.0);
    if side == "top" {
        r.y += g;
    }
    r.height -= g;
    r
}

/// Pixel size of a library picture the book uses, wherever it is used.
fn lib_px(meta: &UiMeta, asset: &str) -> (u32, u32) {
    let tpl = meta.parts.values().filter_map(|m| m.page.as_ref()).flat_map(|t| [t.frame_img.as_ref(), t.orn_img.as_ref()]);
    tpl.chain([meta.cover.frame.as_ref(), meta.cover.ornament.as_ref(), meta.chapter_orn.as_ref(), meta.head2_orn.as_ref(), meta.chapter_end_orn.as_ref(), meta.note_sep_orn.as_ref(), meta.note_sep_side_orn.as_ref(), meta.header_leader_orn.as_ref(), meta.toc_orn.as_ref(), meta.divider_frame.as_ref(), meta.divider_sep_orn.as_ref()])
        .flatten()
        .find(|i| i.asset == asset)
        .map_or((0, 0), |i| (i.w_px, i.h_px))
}

/// A library picture as an ornament the engine places (see `add_frames`).
fn lib_ornament(i: &LibImg, width: f32, placement: OrnamentPlacement) -> OrnamentRef {
    OrnamentRef {
        ornament_id: "img".into(),
        asset_path: Some(format!("{LIB}{}", i.asset)),
        width_pt: width,
        height_pt: width * img_aspect(i),
        color: None,
        placement,
    }
}

/// The ornament under the title of the table of contents, with a little
/// space above it (see `gapped`).
pub fn toc_ornament(meta: &UiMeta, content_w: f32) -> Option<OrnamentRef> {
    let img = meta.toc_orn.as_ref()?;
    let a = img_aspect(img);
    let width = if meta.toc_orn_size > 0.0 {
        content_w * (meta.toc_orn_size / 100.0).min(1.0)
    } else if a < 0.34 {
        content_w * 0.4
    } else {
        (content_w * 0.12 / a.max(0.3)).clamp(24.0, content_w * 0.3)
    };
    let gap = 4.0;
    let mut orn = lib_ornament(img, width, OrnamentPlacement::AfterParagraph);
    orn.height_pt += gap;
    orn.ornament_id = format!("img:{gap}:top");
    Some(orn)
}

/// An ornament at every chapter opening (heading 1), above or below it,
/// and another at every heading 2 that does not open a chapter.
/// Wide, low pictures are set as dividers; others are kept small.
pub fn chapter_ornaments(doc: &mut DocumentRoot, meta: &UiMeta, content_w: f32) {
    let d = &meta.design;
    if let Some(img) = meta.chapter_orn.as_ref() {
        let span = d.head_span.first().copied().unwrap_or(true);
        heading_ornaments(doc, meta, content_w, img, &meta.chapter_orn_pos, meta.chapter_orn_size, meta.chapter_orn_gap, meta.chapter_orn_group.then_some(meta.chapter_orn_group_n), |s| {
            d.opens_chapter(s).then(|| d.extra_head(s).map_or(span, |e| e.span))
        });
    }
    if let Some(img) = meta.head2_orn.as_ref() {
        let span = d.head_span.get(1).copied().unwrap_or(false);
        heading_ornaments(doc, meta, content_w, img, &meta.head2_orn_pos, meta.head2_orn_size, meta.head2_orn_gap, meta.head2_orn_group.then_some(meta.head2_orn_group_n), |s| {
            (head_level(s) == Some(2) && !d.opens_chapter(s)).then(|| d.extra_head(s).map_or(span, |e| e.span))
        });
    }
}

/// The ornament `img` at every heading `span_of` takes (it tells whether
/// the heading spans the columns), "before" or "after" it. With `group`,
/// "after" is after the lower headings that follow it at once, that many
/// of them at most (0: all; see `group_end`).
#[allow(clippy::too_many_arguments)]
fn heading_ornaments(
    doc: &mut DocumentRoot,
    meta: &UiMeta,
    content_w: f32,
    img: &LibImg,
    pos: &str,
    size: f32,
    gap: f32,
    group: Option<u8>,
    span_of: impl Fn(&str) -> Option<bool>,
) {
    let a = img_aspect(img);
    let after = pos == "after";
    let place = if after { OrnamentPlacement::AfterParagraph } else { OrnamentPlacement::BeforeParagraph };
    // The space to the heading goes into the room the engine keeps for the
    // ornament; `add_frames` takes it off the picture again (see `gapped`).
    let gap = gap.max(0.0);
    // The heading is as wide as its part's column unless it spans them, and
    // each part may have its own columns.
    let ornament_for = |cols: u8, span: bool| {
        let w = if span { content_w } else { content_w / f32::from(cols.max(1)) };
        let width = if size > 0.0 {
            w * (size / 100.0).min(1.0)
        } else if a < 0.34 {
            w * 0.45
        } else {
            (w * 0.12 / a.max(0.3)).clamp(24.0, w * 0.4)
        };
        let mut orn = lib_ornament(img, width, place);
        if gap > 0.0 {
            orn.height_pt += gap;
            orn.ornament_id = format!("img:{gap}:{}", if after { "top" } else { "bottom" });
        }
        orn
    };
    for sec in doc.sections.iter_mut() {
        let pm = meta.parts.get(&sec.id.to_string());
        if pm.is_some_and(|m| m.page.is_some() || matches!(m.kind.as_str(), "cover" | "toc" | "copyright" | "blank")) {
            continue;
        }
        let cols = pm.cloned().unwrap_or_default().columns_in(meta.design.columns);
        let Some(flow) = sec.main_flow_mut() else { continue };
        let pars = &mut flow.paragraphs;
        for i in 0..pars.len() {
            let Some(span) = span_of(&pars[i].style_id) else { continue };
            if pars[i].image.is_some() || pars[i].text.trim().is_empty() {
                continue;
            }
            // Under the whole group: the lower headings that follow it at
            // once (a source line in brackets under a סימן) stay with it,
            // above the ornament.
            let (at, span) = match (after, group) {
                (true, Some(n)) => group_end(pars, i, n, &meta.design).unwrap_or((i, span)),
                _ => (i, span),
            };
            if pars[at].ornament.is_none() {
                pars[at].ornament = Some(ornament_for(cols, span));
            }
        }
    }
}

/// The last of the lower headings that follow heading `i` at once (`most`
/// of them at most, 0: all), with whether it spans the columns; None when
/// the next paragraph is not one.
fn group_end(pars: &[ParagraphNode], i: usize, most: u8, d: &crate::design::Design) -> Option<(usize, bool)> {
    let level = head_level(&pars[i].style_id)?;
    let mut end = None;
    let most = if most == 0 { usize::MAX } else { usize::from(most) };
    for (j, p) in pars.iter().enumerate().skip(i + 1).take(most) {
        let deeper = head_level(&p.style_id).is_some_and(|l| l > level) && !d.opens_chapter(&p.style_id);
        if !deeper || p.image.is_some() || p.text.trim().is_empty() {
            break;
        }
        end = Some(j);
    }
    end.map(|j| {
        let s = &pars[j].style_id;
        let lvl = usize::from(head_level(s).unwrap_or(1));
        (j, d.extra_head(s).map_or(d.head_span.get(lvl - 1).copied().unwrap_or(false), |e| e.span))
    })
}

/// Heading level of a paragraph style ("h2" is 2), or None.
fn head_level(style: &str) -> Option<u8> {
    crate::book::heading_depth(style)
}

/// An ornament at the end of every section (חבורה): after the last line
/// before each heading of `chapter_end_level` or above, and at the end of
/// every part with text.
pub fn chapter_end_ornaments(doc: &mut DocumentRoot, meta: &UiMeta, content_w: f32) {
    let Some(img) = meta.chapter_end_orn.as_ref() else { return };
    let level = meta.chapter_end_level.clamp(1, 4);
    let cols_of = |pm: Option<&crate::meta::PartMeta>| pm.cloned().unwrap_or_default().columns_in(meta.design.columns).max(1);
    // Its size follows the width of a column of the book's running text.
    let cols = f32::from(meta.design.columns.max(1));
    let w = content_w / cols;
    let a = img_aspect(img);
    let width = if meta.chapter_end_size > 0.0 {
        w * (meta.chapter_end_size / 100.0).min(1.0)
    } else if a < 0.34 {
        w * 0.4
    } else {
        (w * 0.16 / a.max(0.4)).clamp(24.0, w * 0.3)
    };
    let gap = 10.0;
    let mut orn = lib_ornament(img, width, OrnamentPlacement::AfterParagraph);
    orn.height_pt += gap;
    orn.ornament_id = format!("img:{gap}:top");
    for sec in doc.sections.iter_mut() {
        let pm = meta.parts.get(&sec.id.to_string());
        if pm.is_some_and(|m| m.page.is_some() || matches!(m.kind.as_str(), "cover" | "toc" | "copyright" | "blank")) {
            continue;
        }
        let Some(flow) = sec.main_flow_mut() else { continue };
        let pars = &mut flow.paragraphs;
        let has_text = |p: &ParagraphNode| !p.text.trim().is_empty() && p.image.is_none();
        // The paragraphs that close a section: the last with text before each
        // heading that opens a new one, and the last in the part.
        let mut ends = Vec::new();
        let mut last: Option<usize> = None;
        let mut seen_text = false;
        for (i, p) in pars.iter().enumerate() {
            // A divider (חוצץ) closes the section before it, like a heading.
            let lvl = if p.style_id == crate::layout::DIVIDER { Some(1) } else { head_level(&p.style_id) };
            match lvl {
                Some(l) if l <= level => {
                    if let (Some(k), true) = (last, seen_text) {
                        ends.push(k);
                    }
                    last = None;
                    seen_text = false;
                }
                Some(_) => {}
                None if has_text(p) => {
                    last = Some(i);
                    seen_text = true;
                }
                None => {}
            }
        }
        if let (Some(k), true) = (last, seen_text) {
            ends.push(k);
        }
        ends.retain(|&k| !meta.end_orn_skip.contains(&pars[k].id.to_string()));
        if cols_of(pm) <= 1 {
            for k in ends {
                if pars[k].ornament.is_none() {
                    pars[k].ornament = Some(orn.clone());
                }
            }
            continue;
        }
        // In columns the ornament goes on a line of its own across all of
        // them, centred like a heading that spans them, so the columns above
        // it are evened out to the same height.
        for k in ends.into_iter().rev() {
            if pars[k].ornament.is_some() {
                continue;
            }
            let index = FractionalIndex::between(Some(&pars[k].index), pars.get(k + 1).map(|p| &p.index)).unwrap_or_else(|_| pars[k].index.clone());
            let mut p = ParagraphNode::new(index, pars[k].style_id.clone(), "");
            p.style_patches.push(StylePatch {
                column_span: Some(ColumnSpanMode::SpanAllColumns),
                space_before_pt: Some(0.0),
                space_after_pt: Some(0.0),
                first_line_indent_pt: Some(0.0),
                indent_start_pt: Some(0.0),
                indent_end_pt: Some(0.0),
                line_height_pt: Some(1.0),
                font_size_pt: Some(1.0),
                ..Default::default()
            });
            p.ornament = Some(orn.clone());
            pars.insert(k + 1, p);
        }
    }
}

/// The title page with a library frame and ornament: the ornament under the
/// title, and the lines brought inside the frame's opening (indented from
/// its sides, the space between them cut if they do not fit, and centered
/// between its top and bottom).
pub fn frame_cover(doc: &mut DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine) {
    let c = &meta.cover;
    if c.image.is_none() && !c.rows.is_empty() {
        return rows_cover(doc, meta, engine);
    }
    let placed = c.placed();
    if c.image.is_some() || c.frame.is_none() && c.ornament.is_none() && !placed {
        return;
    }
    let Some(i) = doc.sections.iter().position(|s| meta.parts.get(&s.id.to_string()).is_some_and(|m| m.kind == "cover")) else { return };
    let content = engine.content_rect_for_side(SpreadSide::Recto);
    let Some(flow) = doc.sections[i].main_flow() else { return };
    let mut pars = flow.paragraphs.clone();
    if pars.is_empty() {
        return;
    }
    // Where each line goes on the page, when some line was given a place.
    let mut free = c.lines.iter().filter(|l| !l.text.trim().is_empty());
    let mut places: Vec<&str> = pars
        .iter()
        .map(|p| match p.style_id.as_str() {
            "cover-title" => c.place_of("title"),
            "cover-sub" => c.place_of("subtitle"),
            "cover-author" => c.place_of("author"),
            "cover-place" => c.place_of("place"),
            "cover-free" => match free.next().map(|l| l.pos.as_str()) {
                Some(p @ ("top" | "middle" | "bottom")) => p,
                _ => c.place_of("author"),
            },
            _ => "middle",
        })
        .collect();
    if let Some(o) = c.ornament.as_ref() {
        let a = img_aspect(o);
        let width = if a < 0.34 { content.width * 0.5 } else { (content.width * 0.3 / a.max(0.5)).min(content.width * 0.4) };
        let at = pars.iter().rposition(|p| p.style_id == "cover-title" || p.style_id == "cover-sub").map_or(0, |k| k + 1);
        let mut p = ParagraphNode::new(FractionalIndex::initial(), "cover-sub", "");
        p.style_patches.push(StylePatch { space_before_pt: Some(18.0), space_after_pt: Some(0.0), ..Default::default() });
        p.ornament = Some(lib_ornament(o, width, OrnamentPlacement::AfterParagraph));
        pars.insert(at, p);
        places.insert(at, if at > 0 { places[at - 1] } else { "middle" });
    }
    if placed {
        let (start, avail, side) = match c.frame.as_ref() {
            Some(f) => cover_text_area(meta, &content, f),
            None => (0.0, content.height, 0.0),
        };
        pars = place_lines(doc, i, engine, &content, pars, &places, start, avail, side);
    } else if let Some(f) = c.frame.as_ref() {
        let (start, avail, side) = cover_text_area(meta, &content, f);
        let base: Vec<f32> = pars
            .iter()
            .map(|p| {
                p.style_patches.iter().rev().find_map(|s| s.space_before_pt).unwrap_or_else(|| {
                    doc.paragraph_styles.iter().find(|s| s.id == p.style_id).map_or(0.0, |s| s.space_before_pt)
                })
            })
            .collect();
        let shaped = |k: f32| -> Vec<ParagraphNode> {
            pars.iter()
                .zip(&base)
                .enumerate()
                .map(|(n, (p, b))| {
                    let mut p = p.clone();
                    p.style_patches.push(StylePatch {
                        indent_start_pt: Some(side),
                        indent_end_pt: Some(side),
                        space_before_pt: Some(if n == 0 { 0.0 } else { b * k }),
                        ..Default::default()
                    });
                    p
                })
                .collect()
        };
        let mut used = None;
        let mut out = shaped(1.0);
        for k in [1.0, 0.7, 0.45, 0.25, 0.1, 0.0] {
            out = shaped(k);
            let mut mini = doc.clone();
            let mut sec = mini.sections[i].clone();
            if let Some(fl) = sec.main_flow_mut() {
                fl.paragraphs = out.clone();
            }
            sec.flows.retain(|f| f.flow_type == tok_core::model::FlowType::Main);
            mini.sections = vec![sec];
            let Some((top, bottom, n)) = measure(engine, &mini, &content) else { break };
            used = Some((top, bottom));
            if n <= 1 && bottom - top <= avail {
                break;
            }
        }
        if let Some((top, bottom)) = used {
            let push = start + ((avail - (bottom - top)) / 2.0).max(0.0) - top;
            if push > 1.0 {
                let mut spacer = ParagraphNode::new(FractionalIndex::initial(), "cover-sub", "\u{200B}");
                spacer.style_patches.push(StylePatch {
                    line_height_pt: Some(push),
                    font_size_pt: Some(2.0),
                    space_before_pt: Some(0.0),
                    space_after_pt: Some(0.0),
                    ..Default::default()
                });
                out.insert(0, spacer);
            }
        }
        pars = out;
    }
    let mut idx = None;
    for p in pars.iter_mut() {
        p.index = next_idx(&mut idx);
    }
    if let Some(fl) = doc.sections[i].main_flow_mut() {
        fl.paragraphs = pars;
    }
}

/// The paragraphs of the title page's rows, each with the space above it in
/// points (None: a flexible space). A row of several lines is set as one
/// paragraph per line, with no space between them.
pub fn cover_row_pars(meta: &UiMeta) -> Vec<(ParagraphNode, Option<f32>)> {
    let c = &meta.cover;
    let mut out = Vec::new();
    let mut idx = None;
    for r in &c.rows {
        let lines: Vec<&str> = r.text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        // On the line before, in its own look.
        if r.join {
            if let Some((p, _)) = out.last_mut() {
                let p: &mut ParagraphNode = p;
                let font = if r.font.trim().is_empty() { c.font.trim() } else { r.font.trim() };
                let color = crate::meta::hex_color(if r.color.trim().is_empty() { &c.color } else { &r.color });
                let size = if r.size > 0.5 { r.size } else { role_size(&r.role) };
                let start = p.text.chars().count() + 1;
                let add = lines.join(" ");
                p.text.push(' ');
                p.text.push_str(&add);
                let end = p.text.chars().count();
                let fmt = CharacterFormat {
                    font_family: (!font.is_empty()).then(|| font.to_string()),
                    font_size_pt: Some(size),
                    font_weight: Some(if r.bold.unwrap_or(matches!(r.role.as_str(), "title" | "author")) { 700 } else { 400 }),
                    color,
                    ..Default::default()
                };
                p.spans.push(TextSpan::new(start, end, fmt));
                // The line as tall as its biggest letters.
                let lh = (size * 1.3).round();
                if let Some(sp) = p.style_patches.last_mut() {
                    if sp.line_height_pt.is_none_or(|h| h < lh) {
                        sp.line_height_pt = Some(lh);
                    }
                }
                continue;
            }
        }
        for (n, line) in lines.iter().enumerate() {
            let mut p = ParagraphNode::new(next_idx(&mut idx), r.style_id(), line);
            let font = if r.font.trim().is_empty() { c.font.trim() } else { r.font.trim() };
            let color = crate::meta::hex_color(if r.color.trim().is_empty() { &c.color } else { &r.color });
            p.style_patches.push(StylePatch {
                font_family: (!font.is_empty()).then(|| font.to_string()),
                font_size_pt: (r.size > 0.5).then_some(r.size),
                line_height_pt: Some((if r.size > 0.5 { r.size } else { role_size(&r.role) } * 1.3).round()),
                font_weight: r.bold.map(|b| if b { 700 } else { 400 }),
                color,
                alignment: Some(TextAlignment::Center),
                first_line_indent_pt: Some(0.0),
                space_after_pt: Some(0.0),
                ..Default::default()
            });
            let gap = if n > 0 {
                Some(0.0)
            } else if r.gap < 0.0 {
                None
            } else {
                Some(mm_to_pt(r.gap))
            };
            out.push((p, gap));
        }
    }
    out
}

/// The usual size of a row of the title page (the styles `cover-*`).
fn role_size(role: &str) -> f32 {
    match role {
        "title" => 34.0,
        "subtitle" => 17.0,
        "author" => 18.0,
        "place" | "year" => 12.0,
        _ => 14.0,
    }
}

/// The title page built from rows: each row the space it asked for below
/// the one before, the flexible spaces sharing what is left of the page,
/// inside the frame's opening when there is a frame. When the rows do not
/// fit, the fixed spaces shrink until they do.
fn rows_cover(doc: &mut DocumentRoot, meta: &UiMeta, engine: &TypesettingEngine) {
    let c = &meta.cover;
    let Some(i) = doc.sections.iter().position(|s| meta.parts.get(&s.id.to_string()).is_some_and(|m| m.kind == "cover")) else { return };
    let content = engine.content_rect_for_side(SpreadSide::Recto);
    let mut items = cover_row_pars(meta);
    if items.is_empty() {
        return;
    }
    if let Some(o) = c.ornament.as_ref() {
        let a = img_aspect(o);
        let width = if a < 0.34 { content.width * 0.5 } else { (content.width * 0.3 / a.max(0.5)).min(content.width * 0.4) };
        let at = items.iter().rposition(|(p, _)| p.style_id == "cover-title" || p.style_id == "cover-sub").map_or(0, |k| k + 1);
        let mut p = ParagraphNode::new(FractionalIndex::initial(), "cover-sub", "");
        p.style_patches.push(StylePatch { space_after_pt: Some(0.0), ..Default::default() });
        p.ornament = Some(lib_ornament(o, width, OrnamentPlacement::AfterParagraph));
        items.insert(at, (p, Some(18.0)));
    }
    let (start, avail, side) = match c.frame.as_ref() {
        Some(f) => cover_text_area(meta, &content, f),
        None => (0.0, content.height, 0.0),
    };
    // The lines with the fixed spaces cut by `k` and `flex` above each
    // flexible one, the first line's own space left to the spacer.
    let build = |k: f32, flex: f32| -> Vec<ParagraphNode> {
        items
            .iter()
            .enumerate()
            .map(|(n, (p, gap))| {
                let mut p = p.clone();
                let before = if n == 0 { 0.0 } else { gap.map_or(flex, |g| g * k) };
                p.style_patches.push(StylePatch {
                    indent_start_pt: Some(side),
                    indent_end_pt: Some(side),
                    space_before_pt: Some(before),
                    ..Default::default()
                });
                p
            })
            .collect()
    };
    let measure_pars = |pars: &[ParagraphNode]| {
        let mut mini = doc.clone();
        let mut sec = mini.sections[i].clone();
        if let Some(fl) = sec.main_flow_mut() {
            fl.paragraphs = pars.to_vec();
        }
        sec.flows.retain(|f| f.flow_type == tok_core::model::FlowType::Main);
        mini.sections = vec![sec];
        measure(engine, &mini, &content)
    };
    let nflex = items.iter().filter(|(_, g)| g.is_none()).count();
    let mut out = build(1.0, 0.0);
    for k in [1.0, 0.7, 0.45, 0.25, 0.1, 0.0] {
        let tight = build(k, 0.0);
        let Some((lead, bottom, n)) = measure_pars(&tight) else { break };
        let height = bottom - lead;
        let first = items[0].1.map(|g| g * k);
        let room = avail - height - first.unwrap_or(0.0);
        if (room < -0.5 || n > 1) && k > 0.0 {
            continue;
        }
        let flex = if nflex > 0 { room.max(0.0) / nflex as f32 } else { 0.0 };
        let offset = match first {
            None => flex,
            Some(_) if nflex == 0 && c.valign == "center" => ((avail - height) / 2.0).max(0.0),
            Some(g) => g,
        };
        out = build(k, flex);
        let push = start + offset - lead;
        if push > 1.0 {
            out.insert(0, spacer(push));
        }
        break;
    }
    let mut idx = None;
    for p in out.iter_mut() {
        p.index = next_idx(&mut idx);
    }
    if let Some(fl) = doc.sections[i].main_flow_mut() {
        fl.paragraphs = out;
    }
}

/// A line of `h` points with nothing on it, to push what comes after down.
fn spacer(h: f32) -> ParagraphNode {
    let mut p = ParagraphNode::new(FractionalIndex::initial(), "cover-sub", "\u{200B}");
    p.style_patches.push(StylePatch {
        line_height_pt: Some(h),
        font_size_pt: Some(2.0),
        space_before_pt: Some(0.0),
        space_after_pt: Some(0.0),
        ..Default::default()
    });
    p
}

/// The lines of the title page set in three groups, by the place given to
/// each: at the top of the area `start` points down from the text block's
/// top and `avail` high, in its middle and at its foot, inset `side` from
/// its sides. Each group keeps its lines in order and the space between them.
#[allow(clippy::too_many_arguments)]
fn place_lines(
    doc: &DocumentRoot,
    i: usize,
    engine: &TypesettingEngine,
    content: &PhysicalRect,
    pars: Vec<ParagraphNode>,
    places: &[&str],
    start: f32,
    avail: f32,
    side: f32,
) -> Vec<ParagraphNode> {
    let mut groups: [Vec<ParagraphNode>; 3] = Default::default();
    for (mut p, at) in pars.into_iter().zip(places) {
        let g = match *at {
            "top" => 0,
            "bottom" => 2,
            _ => 1,
        };
        p.style_patches.push(StylePatch { indent_start_pt: Some(side), indent_end_pt: Some(side), ..Default::default() });
        groups[g].push(p);
    }
    // Free lines at the top (בס״ד, בעזהי״ת) go above the title.
    let (mut free, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut groups[0]).into_iter().partition(|p| p.style_id == "cover-free");
    free.extend(rest);
    groups[0] = free;
    // The space above a line within its group: none above the first, and
    // no more than a little above the others (the styles' own space places
    // them down the page, which the groups now do).
    for g in groups.iter_mut() {
        for (n, p) in g.iter_mut().enumerate() {
            let before = if n == 0 { 0.0 } else { p.effective_style(&doc.paragraph_styles).space_before_pt.min(16.0) };
            p.style_patches.push(StylePatch { space_before_pt: Some(before), ..Default::default() });
        }
    }
    // Each group's height, and how far its first letters sit below the top
    // of its first line.
    let measured: Vec<Option<(f32, f32)>> = groups
        .iter()
        .map(|g| {
            if g.is_empty() {
                return None;
            }
            let mut mini = doc.clone();
            let mut sec = mini.sections[i].clone();
            if let Some(fl) = sec.main_flow_mut() {
                fl.paragraphs = g.clone();
            }
            sec.flows.retain(|f| f.flow_type == tok_core::model::FlowType::Main);
            mini.sections = vec![sec];
            measure(engine, &mini, content).map(|(top, bottom, _)| (top, bottom - top))
        })
        .collect();
    let gap = 12.0;
    let mut out = Vec::new();
    // The spacer before the last group placed: what is taken off when the
    // lines run past the area.
    let mut last_spacer: Option<usize> = None;
    // Where the flow stands (from the text block's top), and where the
    // letters of the last group end.
    let mut flow_y = 0.0f32;
    let mut ink_end = start - gap;
    for (k, g) in groups.into_iter().enumerate() {
        let Some((lead, height)) = measured[k] else {
            out.extend(g);
            continue;
        };
        let want = match k {
            0 => start,
            1 => start + (avail - height) / 2.0,
            _ => start + avail - height,
        };
        let at = want.max(ink_end + gap);
        let push = at - lead - flow_y;
        if push > 1.0 {
            last_spacer = Some(out.len());
            out.push(spacer(push));
            flow_y += push;
        }
        out.extend(g);
        flow_y += lead + height;
        ink_end = flow_y;
    }
    // The heights above are measured group by group: check the whole page,
    // and pull the last group up if it runs past the area or the page.
    let measure_all = |pars: &[ParagraphNode]| {
        let mut mini = doc.clone();
        let mut sec = mini.sections[i].clone();
        if let Some(fl) = sec.main_flow_mut() {
            fl.paragraphs = pars.to_vec();
        }
        sec.flows.retain(|f| f.flow_type == tok_core::model::FlowType::Main);
        mini.sections = vec![sec];
        measure(engine, &mini, content)
    };
    if let Some(k) = last_spacer {
        for _ in 0..4 {
            let Some((_, bottom, n)) = measure_all(&out) else { break };
            let over = if n > 1 { gap * 2.0 } else { bottom - (start + avail) };
            if over <= 0.5 {
                break;
            }
            let h = out[k].style_patches.last().and_then(|s| s.line_height_pt).unwrap_or(0.0);
            let nh = h - over - 1.0;
            if nh <= 1.0 {
                out.remove(k);
                break;
            }
            out[k] = spacer(nh);
        }
    }
    out
}

pub fn picture(asset: String, rect: PhysicalRect, (w_px, h_px): (u32, u32)) -> PlacedImageBox {
    let dpi = |px: u32, pt: f32| if pt > 0.0 { px as f32 / (pt / 72.0) } else { 0.0 };
    PlacedImageBox {
        asset_path: asset,
        intrinsic_width_px: w_px,
        intrinsic_height_px: h_px,
        effective_dpi_x: dpi(w_px, rect.width),
        effective_dpi_y: dpi(h_px, rect.height),
        rect,
        paragraph_id: None,
    }
}

// -------------------------------------------------------------------- art
//
// The drawings keep to what the PDF's SVG compiler reads: path (no arcs),
// rect (no rounded corners), circle, ellipse, line, polygon, polyline, `g`
// with translate/scale/matrix, solid colors. Grays are printed in black ink
// alone (see ENGINE_PATCHES.md).

/// The SVG for a template asset path, sized for frames from the path itself.
pub fn svg_for(path: &str) -> Option<String> {
    if let Some(rest) = path.strip_prefix("tpl/orn/") {
        return ornament_svg(rest).map(str::to_string);
    }
    if let Some(rest) = path.strip_prefix(NOTESEP) {
        return note_sep_svg(rest);
    }
    if let Some(rest) = path.strip_prefix(crate::table::RULES_ASSET) {
        return crate::table::rules_svg(rest);
    }
    let rest = path.strip_prefix("tpl/frame/")?;
    let (look, size) = rest.split_once('/')?;
    let (w, h) = size.split_once('x')?;
    frame_svg(look, w.parse().ok()?, h.parse().ok()?)
}

const INK: &str = "#000000";
const MID: &str = "#7a7a7a";
const LIGHT: &str = "#d4d4d4";
const PALE: &str = "#ececec";

fn corners(w: f32, h: f32, art: &str) -> String {
    format!(
        r#"<g>{art}</g><g transform="matrix(-1 0 0 1 {w} 0)">{art}</g><g transform="matrix(1 0 0 -1 0 {h})">{art}</g><g transform="matrix(-1 0 0 -1 {w} {h})">{art}</g>"#
    )
}

fn rect(x: f32, y: f32, w: f32, h: f32, fill: &str, stroke: &str, sw: f32) -> String {
    format!(r#"<rect x="{x:.2}" y="{y:.2}" width="{:.2}" height="{:.2}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}"/>"#, w.max(0.1), h.max(0.1))
}

fn diamond(cx: f32, cy: f32, r: f32, fill: &str) -> String {
    format!(r#"<polygon points="{:.2},{:.2} {:.2},{:.2} {:.2},{:.2} {:.2},{:.2}" fill="{fill}"/>"#, cx, cy - r, cx + r, cy, cx, cy + r, cx - r, cy)
}

pub fn frame_svg(look: &str, w: f32, h: f32) -> Option<String> {
    let body = match look {
        "classic" => classic(w, h),
        "ornate" => ornate(w, h),
        "soft" => soft(w, h),
        "gate" => gate(w, h),
        "rules" => rules(w, h),
        _ => return None,
    };
    Some(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:.2} {h:.2}">{body}</svg>"#))
}

/// A thick rule and a thin one inside it, with blocks at the corners and
/// small diamonds halfway along each side.
fn classic(w: f32, h: f32) -> String {
    let mut s = String::new();
    s += &rect(1.2, 1.2, w - 2.4, h - 2.4, "none", INK, 2.4);
    s += &rect(6.0, 6.0, w - 12.0, h - 12.0, "none", INK, 0.7);
    s += &rect(9.0, 9.0, w - 18.0, h - 18.0, "none", INK, 0.35);
    let corner = format!(
        "{}{}{}",
        rect(0.0, 0.0, 16.0, 16.0, "#ffffff", INK, 1.2),
        rect(3.5, 3.5, 9.0, 9.0, "none", INK, 0.5),
        diamond(8.0, 8.0, 3.2, INK)
    );
    s += &corners(w, h, &corner);
    for (cx, cy) in [(w / 2.0, 1.2), (w / 2.0, h - 1.2), (1.2, h / 2.0), (w - 1.2, h / 2.0)] {
        s += &diamond(cx, cy, 7.0, "#ffffff");
        s += &diamond(cx, cy, 5.0, INK);
    }
    s
}

/// Double rules that sweep round at the corners into a scroll with two leaves,
/// and a small fleuron in the middle of the top and the bottom.
fn ornate(w: f32, h: f32) -> String {
    let mut s = String::new();
    let c = 46.0;
    // The rules, stopping short of the corners.
    for (inset, sw) in [(4.0, 1.1), (9.0, 0.45)] {
        s += &format!(
            r#"<line x1="{a:.2}" y1="{inset}" x2="{b:.2}" y2="{inset}" stroke="{INK}" stroke-width="{sw}"/><line x1="{a:.2}" y1="{y2:.2}" x2="{b:.2}" y2="{y2:.2}" stroke="{INK}" stroke-width="{sw}"/><line x1="{inset}" y1="{a2:.2}" x2="{inset}" y2="{b2:.2}" stroke="{INK}" stroke-width="{sw}"/><line x1="{x2:.2}" y1="{a2:.2}" x2="{x2:.2}" y2="{b2:.2}" stroke="{INK}" stroke-width="{sw}"/>"#,
            a = c,
            b = w - c,
            y2 = h - inset,
            a2 = c,
            b2 = h - c,
            x2 = w - inset,
        );
    }
    let corner = format!(
        concat!(
            // the rules turning in at the corner
            r#"<path d="M4 {c} C4 30 10 20 18 18 C20 10 30 4 {c} 4" fill="none" stroke="{ink}" stroke-width="1.1"/>"#,
            r#"<path d="M9 {c} C9 34 13 26 20 24 C22 15 30 9 {c} 9" fill="none" stroke="{ink}" stroke-width="0.45"/>"#,
            // scroll
            r#"<path d="M18 18 C26 24 34 26 40 22 C44 19 42 14 38 15 C35 16 35 19 37 20" fill="none" stroke="{ink}" stroke-width="0.9"/>"#,
            r#"<path d="M18 18 C24 26 26 34 22 40 C19 44 14 42 15 38 C16 35 19 35 20 37" fill="none" stroke="{ink}" stroke-width="0.9"/>"#,
            // leaves
            r#"<path d="M24 24 C32 26 40 32 46 42 C36 40 28 34 24 24 Z" fill="{ink}"/>"#,
            r##"<path d="M28 28 C34 34 37 38 42 42" fill="none" stroke="#ffffff" stroke-width="0.5"/>"##,
            r##"<circle cx="16" cy="16" r="3.2" fill="{ink}"/><circle cx="16" cy="16" r="1.3" fill="#ffffff"/>"##,
            r#"<circle cx="52" cy="4" r="1.6" fill="{ink}"/><circle cx="4" cy="52" r="1.6" fill="{ink}"/>"#,
        ),
        c = c,
        ink = INK
    );
    s += &corners(w, h, &corner);
    // fleurons, top and bottom
    let fl = |cy: f32, dir: f32| {
        format!(
            concat!(
                r##"<rect x="{x0:.2}" y="{ry:.2}" width="44" height="12" fill="#ffffff"/>"##,
                r#"<path d="M{cx:.2} {a:.2} C{l1:.2} {b:.2} {l2:.2} {b:.2} {cx:.2} {d:.2} C{r2:.2} {b:.2} {r1:.2} {b:.2} {cx:.2} {a:.2} Z" fill="{ink}"/>"#,
                r#"<path d="M{x1:.2} {cy:.2} C{x2:.2} {e:.2} {x3:.2} {e:.2} {x4:.2} {cy:.2} C{x3:.2} {f:.2} {x2:.2} {f:.2} {x1:.2} {cy:.2} Z" fill="none" stroke="{ink}" stroke-width="0.7"/>"#,
                r#"<path d="M{y1:.2} {cy:.2} C{y2:.2} {e:.2} {y3:.2} {e:.2} {y4:.2} {cy:.2} C{y3:.2} {f:.2} {y2:.2} {f:.2} {y1:.2} {cy:.2} Z" fill="none" stroke="{ink}" stroke-width="0.7"/>"#,
            ),
            x0 = w / 2.0 - 22.0,
            ry = cy - 6.0,
            cx = w / 2.0,
            a = cy - 6.0 * dir,
            b = cy,
            d = cy + 6.0 * dir,
            l1 = w / 2.0 - 5.0,
            l2 = w / 2.0 - 5.0,
            r1 = w / 2.0 + 5.0,
            r2 = w / 2.0 + 5.0,
            x1 = w / 2.0 - 7.0,
            x2 = w / 2.0 - 12.0,
            x3 = w / 2.0 - 17.0,
            x4 = w / 2.0 - 21.0,
            y1 = w / 2.0 + 7.0,
            y2 = w / 2.0 + 12.0,
            y3 = w / 2.0 + 17.0,
            y4 = w / 2.0 + 21.0,
            e = cy - 3.5,
            f = cy + 3.5,
            cy = cy,
            ink = INK,
        )
    };
    s += &fl(6.5, 1.0);
    s += &fl(h - 6.5, -1.0);
    s
}

/// A soft gray band with a fine line on each edge, round rosettes at the
/// corners with curls, and a thin line inside: the look of a printed
/// memorial card.
fn soft(w: f32, h: f32) -> String {
    let mut s = String::new();
    let band = 9.0;
    s += &format!(
        r#"<path d="M3 3 H{a:.2} V{b:.2} H3 Z M{i:.2} {i:.2} V{c:.2} H{d:.2} V{i:.2} Z" fill="{PALE}" fill-rule="evenodd"/>"#,
        a = w - 3.0,
        b = h - 3.0,
        i = 3.0 + band,
        c = h - 3.0 - band,
        d = w - 3.0 - band,
    );
    s += &rect(3.0, 3.0, w - 6.0, h - 6.0, "none", MID, 0.7);
    s += &rect(3.0 + band, 3.0 + band, w - 6.0 - 2.0 * band, h - 6.0 - 2.0 * band, "none", MID, 0.5);
    s += &rect(17.0, 17.0, w - 34.0, h - 34.0, "none", LIGHT, 0.6);
    let corner = format!(
        concat!(
            r#"<circle cx="7.5" cy="7.5" r="11" fill="{pale}" stroke="{mid}" stroke-width="0.7"/>"#,
            r##"<circle cx="7.5" cy="7.5" r="6.5" fill="#ffffff" stroke="{mid}" stroke-width="0.5"/>"##,
            r#"<circle cx="7.5" cy="7.5" r="2.4" fill="{mid}"/>"#,
            r#"<path d="M18 7.5 C26 2 34 5 34 11 C34 15 29 16 28 13" fill="none" stroke="{mid}" stroke-width="0.7"/>"#,
            r#"<path d="M7.5 18 C2 26 5 34 11 34 C15 34 16 29 13 28" fill="none" stroke="{mid}" stroke-width="0.7"/>"#,
            r#"<path d="M17 17 C22 19 25 22 27 27 C22 25 19 22 17 17 Z" fill="{mid}"/>"#,
        ),
        pale = PALE,
        mid = MID
    );
    s += &corners(w, h, &corner);
    s
}

/// Rules only, above and below, each with a diamond and dots in the middle.
fn rules(w: f32, h: f32) -> String {
    let mut s = String::new();
    for (y, dir) in [(4.0, 1.0), (h - 4.0, -1.0)] {
        let y2 = y + 4.0 * dir;
        s += &format!(
            r#"<line x1="{a:.2}" y1="{y:.2}" x2="{b:.2}" y2="{y:.2}" stroke="{INK}" stroke-width="1.2"/><line x1="{c:.2}" y1="{y2:.2}" x2="{d:.2}" y2="{y2:.2}" stroke="{INK}" stroke-width="0.4"/>"#,
            a = w * 0.12,
            b = w * 0.88,
            c = w * 0.2,
            d = w * 0.8,
        );
        s += &rect(w / 2.0 - 16.0, y - 5.0, 32.0, 10.0, "#ffffff", "none", 0.0);
        s += &diamond(w / 2.0, y, 4.5, INK);
        for dx in [-10.0, 10.0] {
            s += &format!(r#"<circle cx="{:.2}" cy="{y:.2}" r="1.6" fill="{INK}"/>"#, w / 2.0 + dx);
        }
        for x in [w * 0.12, w * 0.88] {
            s += &diamond(x, y, 2.4, INK);
        }
    }
    s
}

struct Gate {
    pillar: f32,
    inner_side: f32,
    spring: f32,
    apex: f32,
    base: f32,
    text_top: f32,
    text_bottom: f32,
}

fn gate_geometry(w: f32, h: f32) -> Gate {
    let pillar = (w * 0.085).clamp(14.0, 34.0);
    let inner_side = 6.0 + pillar + 6.0;
    let base = 22.0;
    let half = (w - 2.0 * inner_side) / 2.0;
    let rise = half * 0.62;
    let spring = (rise + 26.0).min(h * 0.4);
    let apex = spring - rise;
    Gate { pillar, inner_side, spring, apex, base, text_top: apex + rise * 0.55 + 18.0, text_bottom: base + 18.0 }
}

/// A gate as on the title pages of old seforim: two fluted pillars on bases,
/// an arch between their capitals with a keystone, and steps below.
fn gate(w: f32, h: f32) -> String {
    let g = gate_geometry(w, h);
    let mut s = String::new();
    let (p, top, bot) = (g.pillar, g.spring, h - g.base);
    // steps
    s += &rect(0.6, h - 10.0, w - 1.2, 9.4, PALE, INK, 1.0);
    s += &rect(5.0, h - g.base, w - 10.0, g.base - 10.0, "#ffffff", INK, 0.8);
    for x0 in [6.0, w - 6.0 - p] {
        // shaft with flutes
        s += &rect(x0, top + 10.0, p, bot - top - 20.0, "#ffffff", INK, 0.9);
        for k in 1..4 {
            let x = x0 + p * k as f32 / 4.0;
            s += &format!(r#"<line x1="{x:.2}" y1="{:.2}" x2="{x:.2}" y2="{:.2}" stroke="{MID}" stroke-width="0.5"/>"#, top + 14.0, bot - 14.0);
        }
        // capital and base
        s += &rect(x0 - 3.0, top + 4.0, p + 6.0, 6.0, PALE, INK, 0.9);
        s += &rect(x0 - 5.0, top - 1.0, p + 10.0, 5.0, "#ffffff", INK, 0.9);
        s += &rect(x0 - 3.0, bot - 10.0, p + 6.0, 6.0, PALE, INK, 0.9);
        s += &rect(x0 - 5.0, bot - 4.0, p + 10.0, 4.0, "#ffffff", INK, 0.9);
        // finial
        let cx = x0 + p / 2.0;
        s += &format!(
            r#"<path d="M{a:.2} {y0:.2} C{a:.2} {y1:.2} {b:.2} {y1:.2} {b:.2} {y0:.2} Z" fill="{LIGHT}" stroke="{INK}" stroke-width="0.7"/><circle cx="{cx:.2}" cy="{y2:.2}" r="3" fill="{INK}"/>"#,
            a = cx - p * 0.32,
            b = cx + p * 0.32,
            y0 = top - 1.0,
            y1 = top - 1.0 - p * 0.5,
            y2 = top - 4.0 - p * 0.5,
        );
    }
    // the arch: two half-ellipses from capital to capital
    let k = 0.5523;
    for (inset, sw) in [(0.0, 1.4), (6.0, 0.6), (9.0, 0.3)] {
        let x1 = g.inner_side - 6.0 + inset * 0.3;
        let x2 = w - x1;
        let cx = w / 2.0;
        let rx = cx - x1;
        let ry = top - g.apex - inset * 0.2;
        let y = top + inset * 0.0;
        let ty = y - ry + inset;
        s += &format!(
            r#"<path d="M{x1:.2} {y:.2} C{x1:.2} {c1:.2} {c2:.2} {ty:.2} {cx:.2} {ty:.2} C{c3:.2} {ty:.2} {x2:.2} {c1:.2} {x2:.2} {y:.2}" fill="none" stroke="{INK}" stroke-width="{sw}"/>"#,
            c1 = y - k * (ry - inset),
            c2 = cx - k * rx,
            c3 = cx + k * rx,
        );
    }
    // keystone
    let cx = w / 2.0;
    let ty = g.apex;
    s += &format!(
        r#"<polygon points="{:.2},{:.2} {:.2},{:.2} {:.2},{:.2} {:.2},{:.2}" fill="{PALE}" stroke="{INK}" stroke-width="0.9"/>"#,
        cx - 8.0,
        ty - 4.0,
        cx + 8.0,
        ty - 4.0,
        cx + 5.0,
        ty + 12.0,
        cx - 5.0,
        ty + 12.0
    );
    s += &diamond(cx, ty + 3.5, 2.6, INK);
    s
}

pub fn ornament_svg(id: &str) -> Option<&'static str> {
    Some(match id {
        // An oil lamp with its flame, in grays.
        "ner" => concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 110">"##,
            r##"<ellipse cx="60" cy="34" rx="20" ry="30" fill="#f3f3f3"/>"##,
            r##"<ellipse cx="60" cy="38" rx="13" ry="22" fill="#e6e6e6"/>"##,
            r##"<path d="M60 8 C65 20 71 30 71 41 C71 50 66 56 60 56 C54 56 49 50 49 41 C49 30 55 20 60 8 Z" fill="#cfcfcf" stroke="#6e6e6e" stroke-width="0.7"/>"##,
            r##"<path d="M60 26 C63 33 65 39 65 45 C65 50 63 53 60 53 C57 53 55 50 55 45 C55 39 57 33 60 26 Z" fill="#ffffff"/>"##,
            r##"<line x1="60" y1="53" x2="60" y2="61" stroke="#333333" stroke-width="1.4"/>"##,
            r##"<path d="M96 63 C104 61 110 58 115 53 C113 61 107 68 99 71 Z" fill="#d6d6d6" stroke="#5a5a5a" stroke-width="0.8"/>"##,
            r##"<path d="M17 63 C21 86 39 98 60 98 C81 98 99 86 103 63 Z" fill="#d9d9d9" stroke="#5a5a5a" stroke-width="0.8"/>"##,
            r##"<path d="M28 72 C34 84 44 90 56 92" fill="none" stroke="#f4f4f4" stroke-width="2.4"/>"##,
            r##"<path d="M88 70 C84 80 78 86 70 90" fill="none" stroke="#bdbdbd" stroke-width="1.6"/>"##,
            r##"<ellipse cx="60" cy="63" rx="43" ry="6.5" fill="#f0f0f0" stroke="#5a5a5a" stroke-width="0.8"/>"##,
            r##"<ellipse cx="60" cy="63.5" rx="34" ry="3.6" fill="#bcbcbc"/>"##,
            r##"<ellipse cx="60" cy="101" rx="21" ry="4.5" fill="#cfcfcf" stroke="#5a5a5a" stroke-width="0.7"/>"##,
            r##"<ellipse cx="60" cy="106" rx="34" ry="2.2" fill="#ececec"/>"##,
            r##"</svg>"##
        ),
        // A candle on a holder.
        "candle" => concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 130">"##,
            r##"<ellipse cx="30" cy="24" rx="16" ry="24" fill="#f2f2f2"/>"##,
            r##"<path d="M30 4 C34 13 38 20 38 28 C38 34 34 38 30 38 C26 38 22 34 22 28 C22 20 26 13 30 4 Z" fill="#cfcfcf" stroke="#6e6e6e" stroke-width="0.6"/>"##,
            r##"<path d="M30 17 C32 22 33.5 26 33.5 30 C33.5 33 32 35 30 35 C28 35 26.5 33 26.5 30 C26.5 26 28 22 30 17 Z" fill="#ffffff"/>"##,
            r##"<line x1="30" y1="35" x2="30" y2="44" stroke="#333333" stroke-width="1.2"/>"##,
            r##"<rect x="21" y="44" width="18" height="62" fill="#f4f4f4" stroke="#4a4a4a" stroke-width="0.8"/>"##,
            r##"<path d="M21 44 L39 44 L39 50 C37 50 37 58 35 58 C33 58 33 50 31 50 L21 50 Z" fill="#e2e2e2" stroke="#4a4a4a" stroke-width="0.6"/>"##,
            r##"<line x1="25" y1="56" x2="25" y2="102" stroke="#ffffff" stroke-width="1.6"/>"##,
            r##"<path d="M8 106 L52 106 L46 114 L14 114 Z" fill="#d4d4d4" stroke="#4a4a4a" stroke-width="0.8"/>"##,
            r##"<rect x="26" y="114" width="8" height="6" fill="#d4d4d4" stroke="#4a4a4a" stroke-width="0.7"/>"##,
            r##"<ellipse cx="30" cy="123" rx="16" ry="4" fill="#d4d4d4" stroke="#4a4a4a" stroke-width="0.8"/>"##,
            r##"</svg>"##
        ),
        // A Torah crown: five points with pearls, a jewelled band.
        "crown" => concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 140 80">"##,
            r##"<path d="M22 58 L12 22 L40 42 L54 14 L70 36 L86 14 L100 42 L128 22 L118 58 Z" fill="#000000"/>"##,
            r##"<path d="M27 54 L21 32 L41 47 L54 24 L70 43 L86 24 L99 47 L119 32 L113 54 Z" fill="#ffffff"/>"##,
            r##"<path d="M31 51 L27 39 L42 50 L54 31 L70 48 L86 31 L98 50 L113 39 L109 51 Z" fill="#000000"/>"##,
            r##"<circle cx="12" cy="19" r="4" fill="#000000"/><circle cx="54" cy="10" r="4" fill="#000000"/><circle cx="86" cy="10" r="4" fill="#000000"/><circle cx="128" cy="19" r="4" fill="#000000"/>"##,
            r##"<circle cx="70" cy="30" r="3.2" fill="#000000"/><circle cx="70" cy="22" r="2.2" fill="#000000"/>"##,
            r##"<rect x="18" y="58" width="104" height="13" fill="#000000"/>"##,
            r##"<rect x="21" y="61" width="98" height="7" fill="#ffffff"/>"##,
            r##"<polygon points="70,60.5 74,64.5 70,68.5 66,64.5" fill="#000000"/>"##,
            r##"<circle cx="52" cy="64.5" r="2.3" fill="#000000"/><circle cx="88" cy="64.5" r="2.3" fill="#000000"/><circle cx="34" cy="64.5" r="1.6" fill="#000000"/><circle cx="106" cy="64.5" r="1.6" fill="#000000"/>"##,
            r##"<rect x="14" y="73" width="112" height="2.4" fill="#000000"/>"##,
            r##"</svg>"##
        ),
        // A divider: a diamond and two leaves, with fine tails.
        "flourish" => concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 24">"##,
            r##"<polygon points="100,3 108,12 100,21 92,12" fill="#000000"/>"##,
            r##"<polygon points="100,8 104,12 100,16 96,12" fill="#ffffff"/>"##,
            r##"<circle cx="86" cy="12" r="1.8" fill="#000000"/><circle cx="114" cy="12" r="1.8" fill="#000000"/>"##,
            r##"<path d="M82 12 C72 4 60 4 50 12 C60 20 72 20 82 12 Z" fill="#000000"/>"##,
            r##"<path d="M118 12 C128 4 140 4 150 12 C140 20 128 20 118 12 Z" fill="#000000"/>"##,
            r##"<path d="M78 12 L54 12" stroke="#ffffff" stroke-width="0.7"/><path d="M122 12 L146 12" stroke="#ffffff" stroke-width="0.7"/>"##,
            r##"<path d="M50 12 C40 4 26 5 16 11 C12 13 10 9 13 8" fill="none" stroke="#000000" stroke-width="0.9"/>"##,
            r##"<path d="M150 12 C160 4 174 5 184 11 C188 13 190 9 187 8" fill="none" stroke="#000000" stroke-width="0.9"/>"##,
            r##"<path d="M46 14 C38 20 28 20 22 16" fill="none" stroke="#000000" stroke-width="0.6"/>"##,
            r##"<path d="M154 14 C162 20 172 20 178 16" fill="none" stroke="#000000" stroke-width="0.6"/>"##,
            r##"</svg>"##
        ),
        _ => return None,
    })
}

// ------------------------------------------------------- notes' separator

/// Prefix of the separator above the notes, drawn for its size:
/// `tpl/notesep/<line>/<mid>/<ends>/<weight>/<middle gap>/<end gap>/<w>x<h>`.
pub const NOTESEP: &str = "tpl/notesep/";

/// Half the size of a small shape on the notes' separator (a diamond, a dot),
/// for a line of thickness `wt`.
pub fn note_sep_shape(wt: f32) -> f32 {
    2.0 + wt
}

/// Width a small shape takes in the middle or at an end of the separator.
pub fn note_sep_shape_width(kind: &str, wt: f32) -> f32 {
    let s = note_sep_shape(wt);
    match kind {
        "diamond" | "diamond_open" => 2.0 * s,
        "dot" => 1.2 * s,
        "three" => 2.0 * 0.6 * s * 3.0 + 2.0 * 0.6 * s,
        _ => 0.0,
    }
}

/// The asset path of a separator `w` x `h` points.
#[allow(clippy::too_many_arguments)]
pub fn note_sep_path(line: &str, mid: &str, ends: &str, wt: f32, gap_mid: f32, gap_end: f32, w: f32, h: f32) -> String {
    format!("{NOTESEP}{line}/{mid}/{ends}/{wt:.2}/{gap_mid:.2}/{gap_end:.2}/{w:.2}x{h:.2}")
}

fn small_shape(kind: &str, cx: f32, cy: f32, s: f32) -> String {
    match kind {
        "diamond" => diamond(cx, cy, s, INK),
        "diamond_open" => {
            let i = s * 0.5;
            format!(
                r#"<path d="M{:.2} {:.2} L{:.2} {:.2} L{:.2} {:.2} L{:.2} {:.2} Z M{:.2} {:.2} L{:.2} {:.2} L{:.2} {:.2} L{:.2} {:.2} Z" fill="{INK}" fill-rule="evenodd"/>"#,
                cx, cy - s, cx + s, cy, cx, cy + s, cx - s, cy,
                cx, cy - i, cx + i, cy, cx, cy + i, cx - i, cy
            )
        }
        "dot" => format!(r#"<circle cx="{cx:.2}" cy="{cy:.2}" r="{:.2}" fill="{INK}"/>"#, s * 0.6),
        "three" => {
            let r = s * 0.6;
            let step = 2.0 * r + r;
            (-1..=1).map(|k| diamond(cx + step * k as f32, cy, r, INK)).collect()
        }
        _ => String::new(),
    }
}

/// The line of the separator from `a` to `b`, centered on `cy`.
fn sep_line(kind: &str, a: f32, b: f32, cy: f32, wt: f32) -> String {
    if b - a < 0.2 {
        return String::new();
    }
    let bar = |y: f32, t: f32| rect(a, y, b - a, t, INK, "none", 0.0);
    match kind {
        "single" => bar(cy - wt / 2.0, wt),
        "double" => bar(cy - 2.0 * wt, wt) + &bar(cy + wt, wt),
        "thickthin" | "thinthick" => {
            let (thick, thin, gap) = (wt * 2.2, wt, wt * 1.2);
            let top = cy - (thick + thin + gap) / 2.0;
            if kind == "thickthin" {
                bar(top, thick) + &bar(top + thick + gap, thin)
            } else {
                bar(top, thin) + &bar(top + thin + gap, thick)
            }
        }
        "dotted" => {
            let r = (wt * 0.9).max(0.4);
            let step = (r * 4.0).max(2.0);
            let n = ((b - a - 2.0 * r) / step).floor().max(0.0) as usize;
            let start = (a + b) / 2.0 - step * n as f32 / 2.0;
            (0..=n).map(|k| format!(r#"<circle cx="{:.2}" cy="{cy:.2}" r="{r:.2}" fill="{INK}"/>"#, start + step * k as f32)).collect()
        }
        _ => String::new(),
    }
}

/// The separator above the notes as an SVG of its own size, from its path
/// (see `note_sep_path`). Text and library ornaments on it are placed apart;
/// the line leaves room for them.
fn note_sep_svg(rest: &str) -> Option<String> {
    let parts: Vec<&str> = rest.split('/').collect();
    let [line, mid, ends, wt, gm, ge, size] = parts.as_slice() else { return None };
    let (w, h) = size.split_once('x')?;
    let (w, h): (f32, f32) = (w.parse().ok()?, h.parse().ok()?);
    let (wt, gm, ge): (f32, f32, f32) = (wt.parse().ok()?, gm.parse().ok()?, ge.parse().ok()?);
    let cy = h / 2.0;
    let mut body = String::new();
    let (a, b) = (ge, w - ge);
    if gm > 0.0 {
        body += &sep_line(line, a, w / 2.0 - gm / 2.0, cy, wt);
        body += &sep_line(line, w / 2.0 + gm / 2.0, b, cy, wt);
    } else {
        body += &sep_line(line, a, b, cy, wt);
    }
    let s = note_sep_shape(wt);
    body += &small_shape(mid, w / 2.0, cy, s);
    if matches!(*ends, "diamond" | "dot") {
        let k = 0.8;
        let half = note_sep_shape_width(ends, wt) * k / 2.0;
        body += &small_shape(ends, half, cy, s * k);
        body += &small_shape(ends, w - half, cy, s * k);
    }
    Some(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:.2} {h:.2}">{body}</svg>"#))
}
