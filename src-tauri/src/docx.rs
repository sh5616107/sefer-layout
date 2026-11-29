//! Word import (spec 8). Reads .docx directly: headings stay headings, bold
//! and italic stay as character formatting, styles become styles, footnotes
//! are collected, and a report says what was and was not carried over.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use tok_core::id::FractionalIndex;
use tok_core::model::{DocumentRoot, ParagraphNode, SectionNode};
use tok_core::spans::{normalize_spans, TextSpan};
use tok_core::styles::CharacterFormat;

use crate::book::{heading_level_of_style, next_index};
use crate::meta::{PartMeta, UiMeta};

#[derive(Clone, Debug, Default)]
pub struct Run {
    text: String,
    bold: bool,
    italic: bool,
    underline: bool,
    /// The run's own font size, in half points (Word's `w:szCs`, else `w:sz`).
    size: Option<u16>,
    /// Word's two sets of bold and italic: `w:b`/`w:i` for Latin letters,
    /// `w:bCs`/`w:iCs` for Hebrew ("complex script"). Read while parsing;
    /// `bold` and `italic` are settled from them when the run ends.
    b: Option<bool>,
    b_cs: Option<bool>,
    i: Option<bool>,
    i_cs: Option<bool>,
    /// The run is marked right to left (`w:rtl`) or complex script (`w:cs`).
    rtl: bool,
}

/// Hebrew (or another right to left script): Word shows such letters with the
/// complex script properties, `w:bCs` and `w:iCs`.
fn is_rtl_char(c: char) -> bool {
    matches!(c, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}')
}

impl Run {
    /// Settle bold and italic the way Word shows them: a Hebrew run is bold
    /// only by `w:bCs`, so `<w:b/>` alone (which Word writes for Latin
    /// letters) leaves Hebrew text regular.
    fn settle(&mut self) {
        let cs = self.rtl || self.text.chars().any(is_rtl_char);
        let (b, i) = if cs { (self.b_cs, self.i_cs) } else { (self.b, self.i) };
        self.bold = b.unwrap_or(false);
        self.italic = i.unwrap_or(false);
    }
}

#[derive(Clone, Debug, Default)]
struct RawPara {
    style_id: String,
    outline: Option<u8>,
    runs: Vec<Run>,
    notes: Vec<(usize, String)>,
    section_break: bool,
    bold_all: bool,
    /// The paragraph's own alignment is centered (`None`: as its style).
    center: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct ImpPara {
    pub role: String,
    pub text: String,
    pub spans: Vec<(usize, usize, bool, bool, bool)>,
    pub notes: Vec<(usize, String)>,
    pub style_name: Option<String>,
    /// The Word heading style of the user's own this paragraph has (one
    /// based on a heading, or with an outline level), by name.
    pub head: Option<String>,
}

/// A heading style of the user's own found in the Word file, and what the
/// import makes of it. The preview shows these and sends the choices back.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ImpHead {
    pub name: String,
    /// 1 to 4.
    pub level: u8,
    /// Each paragraph of this style starts a new chapter (and a new part in
    /// the preview).
    pub chapter: bool,
    /// Listed in the table of contents.
    pub in_toc: bool,
    #[serde(default)]
    pub count: usize,
    /// Not a style of the file: a group of lines that look like headings by
    /// their size, weight and alignment alone (written by hand that way).
    /// Its level 0 is "not a heading"; its lines go in as the plain heading
    /// of their level.
    #[serde(default)]
    pub auto: bool,
    /// The lines of an automatic group, each with its own level when the
    /// user set one.
    #[serde(default)]
    pub lines: Vec<AutoLine>,
}

/// One line of an automatic group. `level`: `None` follows the group, 0 is
/// "not a heading".
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AutoLine {
    pub text: String,
    #[serde(default)]
    pub level: Option<u8>,
}

#[derive(Clone, Debug)]
pub struct ImpChapter {
    pub title: String,
    pub kind: String,
    pub paras: Vec<ImpPara>,
}

#[derive(Clone, Debug)]
pub struct Imported {
    pub chapters: Vec<ImpChapter>,
    pub report: Vec<ReportLine>,
    pub footnotes: usize,
    pub words: usize,
    pub custom_styles: Vec<String>,
    pub heads: Vec<ImpHead>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReportLine {
    pub kind: String, // "kept" | "changed" | "dropped"
    pub text: String,
}

#[derive(Serialize)]
pub struct ChapterPreview {
    title: String,
    kind: String,
    paragraphs: usize,
    words: usize,
}

#[derive(Serialize)]
pub struct DocxPreview {
    chapters: Vec<ChapterPreview>,
    report: Vec<ReportLine>,
    footnotes: usize,
    words: usize,
    heads: Vec<ImpHead>,
}

fn attr(e: &quick_xml::events::BytesStart, key: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .and_then(|a| a.unescape_value().ok().map(|v| v.to_string()))
}

fn read_entry(z: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    let mut f = z.by_name(name).ok()?;
    if f.size() > 200 * 1024 * 1024 {
        return None;
    }
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

#[derive(Default)]
struct StyleDef {
    name: String,
    outline: Option<u8>,
    based_on: Option<String>,
    size: Option<u16>,
    center: Option<bool>,
    /// `w:b` (Latin letters) and `w:bCs` (Hebrew).
    bold: Option<bool>,
    bold_cs: Option<bool>,
}

/// The paragraph styles by id, the default paragraph style's id, and the
/// document's default font size (half points).
struct Styles {
    defs: HashMap<String, StyleDef>,
    default_id: Option<String>,
    default_size: Option<u16>,
}

impl Styles {
    /// A property of a style, or of the styles it is based on.
    fn get<T>(&self, id: &str, f: impl Fn(&StyleDef) -> Option<T>) -> Option<T> {
        let mut cur = if id.is_empty() { self.default_id.clone() } else { Some(id.to_string()) };
        for _ in 0..8 {
            let d = self.defs.get(cur.as_deref()?)?;
            if let Some(v) = f(d) {
                return Some(v);
            }
            cur = d.based_on.clone();
        }
        None
    }
}

fn on(e: &quick_xml::events::BytesStart) -> bool {
    !matches!(attr(e, b"w:val").as_deref(), Some("0") | Some("false") | Some("none"))
}

fn parse_styles(xml: &str) -> Styles {
    let mut m = HashMap::new();
    let mut default_id = None;
    let mut default_size = None;
    let mut in_defaults = false;
    let mut r = Reader::from_str(xml);
    let mut cur: Option<(String, StyleDef)> = None;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match e.name().as_ref() {
                b"w:docDefaults" => in_defaults = true,
                b"w:sz" | b"w:szCs" if in_defaults => {
                    if let Some(v) = attr(&e, b"w:val").and_then(|v| v.parse().ok()) {
                        if e.name().as_ref() == b"w:szCs" || default_size.is_none() {
                            default_size = Some(v);
                        }
                    }
                }
                b"w:sz" | b"w:szCs" => {
                    if let (Some((_, d)), Some(v)) = (cur.as_mut(), attr(&e, b"w:val").and_then(|v| v.parse().ok())) {
                        if e.name().as_ref() == b"w:szCs" || d.size.is_none() {
                            d.size = Some(v);
                        }
                    }
                }
                b"w:jc" => {
                    if let Some((_, d)) = cur.as_mut() {
                        d.center = Some(attr(&e, b"w:val").as_deref() == Some("center"));
                    }
                }
                b"w:b" => {
                    if let Some((_, d)) = cur.as_mut() {
                        d.bold = Some(on(&e));
                    }
                }
                b"w:bCs" => {
                    if let Some((_, d)) = cur.as_mut() {
                        d.bold_cs = Some(on(&e));
                    }
                }
                b"w:style" => {
                    if attr(&e, b"w:type").as_deref() == Some("paragraph") {
                        if let Some(id) = attr(&e, b"w:styleId") {
                            if matches!(attr(&e, b"w:default").as_deref(), Some("1") | Some("true")) {
                                default_id = Some(id.clone());
                            }
                            cur = Some((id, StyleDef::default()));
                        }
                    }
                }
                b"w:name" => {
                    if let Some((_, d)) = cur.as_mut() {
                        d.name = attr(&e, b"w:val").unwrap_or_default();
                    }
                }
                b"w:basedOn" => {
                    if let Some((_, d)) = cur.as_mut() {
                        d.based_on = attr(&e, b"w:val");
                    }
                }
                b"w:outlineLvl" => {
                    if let Some((_, d)) = cur.as_mut() {
                        d.outline = attr(&e, b"w:val").and_then(|v| v.parse().ok());
                    }
                }
                _ => {}
            },
            Ok(Event::End(e)) if e.name().as_ref() == b"w:style" => {
                if let Some((id, d)) = cur.take() {
                    m.insert(id, d);
                }
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"w:docDefaults" => in_defaults = false,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    Styles { defs: m, default_id, default_size }
}

fn parse_footnotes(xml: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    let mut r = Reader::from_str(xml);
    let mut id: Option<String> = None;
    let mut text = String::new();
    let mut in_t = false;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => match e.name().as_ref() {
                b"w:footnote" => {
                    let sep = attr(&e, b"w:type").is_some_and(|t| t != "normal");
                    id = if sep { None } else { attr(&e, b"w:id") };
                    text.clear();
                }
                b"w:t" => in_t = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => {
                if e.name().as_ref() == b"w:tab" {
                    text.push(' ');
                }
            }
            Ok(Event::Text(t)) if in_t => {
                if let Ok(s) = t.unescape() {
                    text.push_str(&s);
                }
            }
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"w:t" => in_t = false,
                b"w:p" => {
                    if id.is_some() && !text.is_empty() && !text.ends_with(' ') {
                        text.push(' ');
                    }
                }
                b"w:footnote" => {
                    if let Some(i) = id.take() {
                        m.insert(i, text.trim().to_string());
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    m
}

fn role_of(name: &str, outline: Option<u8>) -> (String, bool) {
    let n = name.to_lowercase();
    let n = n.trim();
    // (role, is_known_standard_style)
    for (i, role) in ["h1", "h2", "h3", "h4"].iter().enumerate() {
        let d = (i + 1).to_string();
        if n == format!("heading {d}") || n == format!("כותרת {d}") || n == format!("heading{d}") {
            return ((*role).into(), true);
        }
    }
    if n == "title" || n == "כותרת ראשית" || n == "כותרת" {
        return ("h1".into(), true);
    }
    if n == "subtitle" || n == "כותרת משנה" {
        return ("h2".into(), true);
    }
    if n.contains("quote") || n.contains("ציטוט") {
        return ("quote".into(), true);
    }
    if let Some(l) = outline {
        if l < 4 {
            return (["h1", "h2", "h3", "h4"][usize::from(l)].into(), true);
        }
    }
    let plain = [
        "normal", "רגיל", "body text", "גוף טקסט", "list paragraph", "פיסקת רשימה", "default", "footnote text",
        "טקסט הערת שוליים", "no spacing", "ללא מרווח", "plain text", "טקסט רגיל", "",
    ];
    if plain.contains(&n) {
        ("body".into(), true)
    } else {
        ("body".into(), false)
    }
}

/// Reads a Word or text file. `choices` are the preview's answers for the
/// heading styles of the user's own (level, chapter, contents); styles not in
/// it get the suggested ones.
pub fn import(path: &Path, choices: Option<&[ImpHead]>) -> Result<Imported, String> {
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "doc" {
        return Err("זה קובץ Word ישן (doc). פתח אותו ב-Word ושמור מחדש כ-docx, ואז נסה שוב.".into());
    }
    if ext == "txt" {
        let text = std::fs::read_to_string(path).map_err(|e| format!("לא ניתן לקרוא את הקובץ: {e}"))?;
        return Ok(from_plain(&text));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("לא ניתן לפתוח את הקובץ: {e}"))?;
    let mut z = zip::ZipArchive::new(file).map_err(|_| {
        "הקובץ פגום או לא נתמך. נסה לשמור אותו מחדש כ-docx ב-Word, או לייבא רק את הטקסט.".to_string()
    })?;
    let doc_xml = read_entry(&mut z, "word/document.xml")
        .ok_or("הקובץ פגום או לא נתמך. נסה לשמור אותו מחדש כ-docx ב-Word, או לייבא רק את הטקסט.")?;
    let styles = read_entry(&mut z, "word/styles.xml")
        .map(|x| parse_styles(&x))
        .unwrap_or(Styles { defs: HashMap::new(), default_id: None, default_size: None });
    let notes_map = read_entry(&mut z, "word/footnotes.xml").map(|x| parse_footnotes(&x)).unwrap_or_default();

    let mut report = Vec::new();
    let raws = parse_document(&doc_xml, &notes_map, &mut report);

    // Resolve roles and merge runs.
    let mut custom: Vec<String> = Vec::new();
    let mut paras: Vec<(ImpPara, bool)> = Vec::new();
    let mut looks: Vec<Option<Look>> = Vec::new();
    let mut footnotes = 0usize;
    let resolved: Vec<(String, String, bool)> = raws.iter().map(|rp| style_role(rp, &styles)).collect();
    // Whether the file marks its headings with styles at all.
    let styled_heads = resolved.iter().zip(&raws).any(|((_, role, _), rp)| role.starts_with('h') && rp.runs.iter().any(|r| !r.text.trim().is_empty()));
    for (rp, (name, role, known)) in raws.into_iter().zip(resolved) {
        looks.push(look_of(&rp, &styles));
        // A style of the user's own that is a heading by its outline level
        // (its own, or one inherited from "heading 1" and the like) keeps
        // its name.
        let head = (!name.trim().is_empty() && !role_of(&name, None).1 && role.starts_with('h')).then(|| name.clone());
        let mut text = String::new();
        let mut spans = Vec::new();
        for r in &rp.runs {
            let start = text.chars().count();
            text.push_str(&r.text);
            let end = text.chars().count();
            if end > start && (r.bold || r.italic || r.underline) {
                spans.push((start, end, r.bold, r.italic, r.underline));
            }
        }
        let t = text.trim_end();
        if t.trim().is_empty() && rp.notes.is_empty() {
            paras.push((ImpPara { role: "empty".into(), text: String::new(), spans: vec![], notes: vec![], style_name: None, head: None }, rp.section_break));
            continue;
        }
        let keep = t.chars().count();
        spans.retain(|s| s.0 < keep);
        for s in spans.iter_mut() {
            s.1 = s.1.min(keep);
        }
        footnotes += rp.notes.len();
        let style_name = if role == "body" && !known && !name.is_empty() {
            if !custom.contains(&name) {
                custom.push(name.clone());
            }
            Some(name)
        } else {
            None
        };
        let mut role = role;
        // A short line that is bold from start to end reads as a heading
        // (a file whose headings are styles; in one with none, the lines that
        // look like headings are found below, all together).
        if role == "body" && style_name.is_none() && styled_heads && rp.bold_all && keep > 0 && keep <= 60 && !t.ends_with('.') && !t.ends_with(':') {
            role = "h2".into();
            report.push(ReportLine { kind: "changed".into(), text: format!("שורה מודגשת קצרה סומנה ככותרת: {}", t.chars().take(30).collect::<String>()) });
        }
        paras.push((
            ImpPara { role, text: t.to_string(), spans, notes: rp.notes, style_name, head },
            rp.section_break,
        ));
    }

    let mut heads = suggest_heads(&paras, choices);
    // A file with no heading styles at all: its headings were most likely
    // written by hand, in a larger or bold font. Find them by their look.
    if !styled_heads {
        heads.extend(detect_heads(&mut paras, &looks, choices));
        custom = Vec::new();
        for (p, _) in &paras {
            if let Some(n) = &p.style_name {
                if !custom.contains(n) {
                    custom.push(n.clone());
                }
            }
        }
        let n_auto: usize = heads.iter().filter(|h| h.auto).map(|h| h.lines.iter().filter(|l| l.level.unwrap_or(h.level) > 0).count()).sum();
        if n_auto > 0 {
            report.push(ReportLine { kind: "changed".into(), text: format!("{n_auto} שורות זוהו ככותרות לפי גודל הגופן, ההדגשה והמיקום") });
        }
    }
    for (p, _) in paras.iter_mut() {
        if let Some(h) = p.head.as_ref().and_then(|n| heads.iter().find(|h| &h.name == n)) {
            p.role = format!("h{}", h.level.clamp(1, 4));
        }
    }
    let opens = |p: &ImpPara| match &p.head {
        Some(n) => heads.iter().any(|h| &h.name == n && h.chapter),
        None => p.role == "h1",
    };

    // Chapters: split on level-1 headings (and the heading styles chosen to
    // open one) and on Word section breaks.
    let mut chapters: Vec<ImpChapter> = Vec::new();
    let mut cur: Option<ImpChapter> = None;
    let mut pending_break = false;
    for (p, sect_break) in paras {
        if p.role == "empty" {
            pending_break |= sect_break;
            continue;
        }
        let opens_here = opens(&p);
        if opens_here || pending_break || cur.is_none() {
            if let Some(c) = cur.take() {
                chapters.push(c);
            }
            let title = if opens_here { crate::layout::one_line(&p.text) } else { format!("קטע {}", chapters.len() + 1) };
            cur = Some(ImpChapter { kind: suggest_kind(&title), title, paras: Vec::new() });
        }
        pending_break = sect_break;
        cur.as_mut().unwrap().paras.push(p);
    }
    if let Some(c) = cur.take() {
        chapters.push(c);
    }
    let words: usize = chapters.iter().flat_map(|c| c.paras.iter()).map(|p| p.text.split_whitespace().count()).sum();
    let n_heads = chapters.iter().flat_map(|c| c.paras.iter()).filter(|p| p.role.starts_with('h')).count();
    report.insert(0, ReportLine { kind: "kept".into(), text: format!("{n_heads} כותרות נשמרו ככותרות") });
    if footnotes > 0 {
        report.insert(1, ReportLine { kind: "kept".into(), text: format!("{footnotes} הערות שוליים נקראו מהקובץ") });
    }
    if heads.iter().any(|h| !h.auto) {
        report.push(ReportLine {
            kind: "kept".into(),
            text: format!(
                "{} סגנונות כותרת נשמרו בשמם: {}",
                heads.iter().filter(|h| !h.auto).count(),
                heads.iter().filter(|h| !h.auto).map(|h| format!("{} (רמה {})", h.name, h.level)).collect::<Vec<_>>().join(", ")
            ),
        });
    }
    if !custom.is_empty() {
        report.push(ReportLine {
            kind: "kept".into(),
            text: format!("{} סגנונות נשמרו כסגנונות חופשיים: {}", custom.len(), custom.join(", ")),
        });
    }
    Ok(Imported { chapters, report, footnotes, words, custom_styles: custom, heads })
}

/// A paragraph's style name, the role it gives, and whether it is a style
/// Word knows (not one of the user's own).
fn style_role(rp: &RawPara, styles: &Styles) -> (String, String, bool) {
    let def = styles.defs.get(&rp.style_id);
    // The outline level: the paragraph's own, else its style's or one it is
    // based on.
    let outline = rp.outline.or_else(|| styles.get(&rp.style_id, |d| d.outline).filter(|_| def.is_some()));
    let name = def.map(|d| d.name.clone()).unwrap_or_default();
    let (role, known) = role_of(&name, outline);
    (name, role, known)
}

/// How a paragraph looks: its font size (half points, the one most of its
/// letters have), whether it is bold throughout, and whether it is centered.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    size: u16,
    bold: bool,
    center: bool,
}

fn look_of(rp: &RawPara, styles: &Styles) -> Option<Look> {
    let base = styles.get(&rp.style_id, |d| d.size).or(styles.default_size).unwrap_or(20);
    let mut by: Vec<(u16, usize)> = Vec::new();
    for r in &rp.runs {
        let n = r.text.chars().filter(|c| !c.is_whitespace()).count();
        if n == 0 {
            continue;
        }
        let sz = r.size.unwrap_or(base);
        match by.iter_mut().find(|x| x.0 == sz) {
            Some(x) => x.1 += n,
            None => by.push((sz, n)),
        }
    }
    let size = by.iter().max_by_key(|x| x.1)?.0;
    // A Hebrew paragraph is bold by its style's `w:bCs`, a Latin one by `w:b`.
    let hebrew = rp.runs.iter().any(|r| r.text.chars().any(is_rtl_char));
    let style_bold = if hebrew { styles.get(&rp.style_id, |d| d.bold_cs) } else { styles.get(&rp.style_id, |d| d.bold) };
    let bold = rp.bold_all || style_bold.unwrap_or(false);
    let center = rp.center.or_else(|| styles.get(&rp.style_id, |d| d.center)).unwrap_or(false);
    Some(Look { size, bold, center })
}

/// The longest line, in words, that can pass for a heading.
const AUTO_WORDS: usize = 12;

/// The name of an automatic group: its size in points, bold, centered.
fn auto_name(l: &Look, body: u16) -> String {
    let mut parts = vec![if l.size >= body + 2 {
        let pt = f32::from(l.size) / 2.0;
        if pt.fract() == 0.0 { format!("גודל {pt:.0}") } else { format!("גודל {pt:.1}") }
    } else {
        "גודל רגיל".to_string()
    }];
    if l.bold {
        parts.push("מודגש".into());
    }
    if l.center {
        parts.push("ממורכז".into());
    }
    parts.join(", ")
}

/// In a file with no heading styles: the short lines that stand out from the
/// running text (larger, or bold throughout), grouped by how they look. The
/// largest size is suggested as level 1, the next as level 2, and so on;
/// lines bold in the body's size come after them. `choices` are the
/// preview's answers, for each group and for single lines in it. The lines
/// taken as headings get the plain heading role of their level.
fn detect_heads(paras: &mut [(ImpPara, bool)], looks: &[Option<Look>], choices: Option<&[ImpHead]>) -> Vec<ImpHead> {
    // The body's size: the one most of the text is set in.
    let mut by: Vec<(u16, usize)> = Vec::new();
    for ((p, _), l) in paras.iter().zip(looks) {
        if let (Some(l), true) = (l, p.role == "body") {
            let n = p.text.chars().count();
            match by.iter_mut().find(|x| x.0 == l.size) {
                Some(x) => x.1 += n,
                None => by.push((l.size, n)),
            }
        }
    }
    let Some(body) = by.iter().max_by_key(|x| x.1).map(|x| x.0) else { return Vec::new() };
    let mut groups: Vec<(ImpHead, u16)> = Vec::new();
    let mut members: Vec<(usize, usize)> = Vec::new(); // (paragraph, group)
    for (i, ((p, _), l)) in paras.iter().zip(looks).enumerate() {
        let Some(l) = l else { continue };
        if p.role != "body" || p.head.is_some() {
            continue;
        }
        let t = p.text.trim();
        let bigger = l.size >= body + 2;
        let short = t.split_whitespace().count() <= AUTO_WORDS && t.chars().count() <= 90;
        let ends = t.ends_with('.') || t.ends_with(':') || t.ends_with(',') || t.ends_with(';');
        if !(bigger || l.bold) || !short || ends || !t.chars().any(char::is_alphabetic) {
            continue;
        }
        let name = auto_name(l, body);
        let g = match groups.iter().position(|g| g.0.name == name) {
            Some(g) => g,
            None => {
                groups.push((
                    ImpHead { name, level: 0, chapter: false, in_toc: true, count: 0, auto: true, lines: Vec::new() },
                    if bigger { l.size } else { 0 },
                ));
                groups.len() - 1
            }
        };
        groups[g].0.count += 1;
        groups[g].0.lines.push(AutoLine { text: t.to_string(), level: None });
        members.push((i, g));
    }
    // Suggested levels: by size, largest first.
    let mut sizes: Vec<u16> = groups.iter().map(|g| g.1).filter(|s| *s > 0).collect();
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    sizes.dedup();
    for (g, size) in groups.iter_mut() {
        g.level = match sizes.iter().position(|s| s == size) {
            Some(i) => (i + 1).min(4) as u8,
            None => (sizes.len() + 1).clamp(2, 4) as u8,
        };
        if let Some(c) = choices.and_then(|c| c.iter().find(|c| c.auto && c.name == g.name)) {
            g.level = c.level.min(4);
            for l in g.lines.iter_mut() {
                if let Some(cl) = c.lines.iter().find(|cl| cl.text == l.text) {
                    l.level = cl.level.map(|v| v.min(4));
                }
            }
        }
        g.chapter = g.level == 1;
        g.in_toc = g.level > 0;
    }
    for (k, &(i, g)) in members.iter().enumerate() {
        let grp = &groups[g].0;
        let nth = members[..k].iter().filter(|m| m.1 == g).count();
        let level = grp.lines[nth].level.unwrap_or(grp.level);
        if level > 0 {
            let p = &mut paras[i].0;
            p.role = format!("h{level}");
            p.style_name = None;
        }
    }
    groups.into_iter().map(|g| g.0).collect()
}

/// The heading styles of the user's own in the order they first appear, with
/// what to make of each: the preview's choice when there is one, else a
/// suggestion. A level-1 style that mostly comes right after another level-1
/// heading (the author's name under the title of a section) is a subtitle:
/// it does not open a chapter and stays out of the contents.
fn suggest_heads(paras: &[(ImpPara, bool)], choices: Option<&[ImpHead]>) -> Vec<ImpHead> {
    let mut out: Vec<ImpHead> = Vec::new();
    let mut follows: HashMap<String, usize> = HashMap::new();
    let mut prev_l1 = false;
    for (p, _) in paras {
        if p.role == "empty" {
            continue;
        }
        if let Some(n) = &p.head {
            match out.iter_mut().find(|h| &h.name == n) {
                Some(h) => h.count += 1,
                None => out.push(ImpHead {
                    name: n.clone(),
                    level: p.role.trim_start_matches('h').parse().unwrap_or(1),
                    chapter: false,
                    in_toc: true,
                    count: 1,
                    auto: false,
                    lines: Vec::new(),
                }),
            }
            if prev_l1 {
                *follows.entry(n.clone()).or_default() += 1;
            }
        }
        prev_l1 = p.role == "h1";
    }
    for h in out.iter_mut() {
        if h.level == 1 {
            let sub = follows.get(&h.name).copied().unwrap_or(0) * 2 > h.count;
            h.chapter = !sub;
            h.in_toc = !sub;
        }
        if let Some(c) = choices.and_then(|c| c.iter().find(|c| !c.auto && c.name == h.name)) {
            h.level = c.level.clamp(1, 4);
            h.chapter = c.chapter;
            h.in_toc = c.in_toc;
        }
    }
    out
}

fn from_plain(text: &str) -> Imported {
    let paras: Vec<ImpPara> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| ImpPara { role: "body".into(), text: l.to_string(), spans: vec![], notes: vec![], style_name: None, head: None })
        .collect();
    let words = paras.iter().map(|p| p.text.split_whitespace().count()).sum();
    Imported {
        chapters: vec![ImpChapter { title: "גוף הספר".into(), kind: "body".into(), paras }],
        report: vec![ReportLine { kind: "dropped".into(), text: "קובץ טקסט: אין בו עיצוב וכותרות, הכל יובא כגוף הטקסט.".into() }],
        footnotes: 0,
        words,
        custom_styles: vec![],
        heads: vec![],
    }
}

/// Maps a chapter title to the part of the book it most likely belongs to (spec 8.2).
fn suggest_kind(title: &str) -> String {
    let t = title.trim();
    let has = |w: &str| t.contains(w);
    if has("הקדמה") || has("פתח דבר") || has("מבוא") {
        "preface".into()
    } else if has("הסכמ") || has("מכתב") || has("ברכה") || has("ברכות") {
        "approvals".into()
    } else if has("מפתח") {
        "index".into()
    } else if has("נספח") {
        "appendix".into()
    } else if has("הקדשה") || has("לעילוי") || has("לזכר") {
        "dedication".into()
    } else if has("תוכן") {
        "toc".into()
    } else {
        "body".into()
    }
}

fn parse_document(xml: &str, notes: &HashMap<String, String>, report: &mut Vec<ReportLine>) -> Vec<RawPara> {
    let mut out: Vec<RawPara> = Vec::new();
    let mut r = Reader::from_str(xml);
    let mut cur: Option<RawPara> = None;
    let (mut in_ppr, mut in_rpr, mut in_t) = (false, false, false);
    let mut run = Run::default();
    let mut tables = 0usize;
    let mut images = 0usize;
    let mut table_depth = 0usize;
    loop {
        let ev = r.read_event();
        match ev {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let is_empty = matches!(ev, Ok(Event::Empty(_)));
                match e.name().as_ref() {
                    b"w:p" => {
                        cur = Some(RawPara::default());
                        if is_empty {
                            out.push(cur.take().unwrap());
                        }
                    }
                    b"w:pPr" => in_ppr = true,
                    b"w:pStyle" if in_ppr => {
                        if let Some(c) = cur.as_mut() {
                            c.style_id = attr(e, b"w:val").unwrap_or_default();
                        }
                    }
                    b"w:jc" if in_ppr && !in_rpr => {
                        if let Some(c) = cur.as_mut() {
                            c.center = Some(attr(e, b"w:val").as_deref() == Some("center"));
                        }
                    }
                    b"w:sz" | b"w:szCs" if in_rpr && !in_ppr => {
                        if let Some(v) = attr(e, b"w:val").and_then(|v| v.parse().ok()) {
                            if e.name().as_ref() == b"w:szCs" || run.size.is_none() {
                                run.size = Some(v);
                            }
                        }
                    }
                    b"w:outlineLvl" if in_ppr => {
                        if let Some(c) = cur.as_mut() {
                            c.outline = attr(e, b"w:val").and_then(|v| v.parse().ok());
                        }
                    }
                    b"w:sectPr" if in_ppr => {
                        if let Some(c) = cur.as_mut() {
                            c.section_break = true;
                        }
                    }
                    b"w:r" => run = Run::default(),
                    b"w:rPr" => in_rpr = true,
                    b"w:b" if in_rpr => run.b = Some(on(e)),
                    b"w:bCs" if in_rpr => run.b_cs = Some(on(e)),
                    b"w:i" if in_rpr => run.i = Some(on(e)),
                    b"w:iCs" if in_rpr => run.i_cs = Some(on(e)),
                    b"w:rtl" | b"w:cs" if in_rpr && !in_ppr => run.rtl = on(e),
                    b"w:u" if in_rpr => run.underline = attr(e, b"w:val").as_deref() != Some("none"),
                    b"w:t" => in_t = true,
                    b"w:tab" => run.text.push(' '),
                    // A manual line break stays a line break inside the paragraph.
                    b"w:br" | b"w:cr" => match attr(e, b"w:type").as_deref() {
                        Some("page") => {}
                        Some("column") => run.text.push(' '),
                        _ => run.text.push(tok_typeset::engine::LINE_BREAK),
                    },
                    b"w:footnoteReference" => {
                        if let (Some(c), Some(id)) = (cur.as_mut(), attr(e, b"w:id")) {
                            let pos: usize = c.runs.iter().map(|r| r.text.chars().count()).sum::<usize>() + run.text.chars().count();
                            if let Some(t) = notes.get(&id) {
                                c.notes.push((pos, t.clone()));
                            }
                        }
                    }
                    b"w:tbl" => {
                        tables += 1;
                        table_depth += 1;
                    }
                    b"w:drawing" | b"w:pict" => images += 1,
                    _ => {}
                }
            }
            Ok(Event::Text(t)) if in_t => {
                if let Ok(s) = t.unescape() {
                    run.text.push_str(&s);
                }
            }
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"w:t" => in_t = false,
                b"w:pPr" => in_ppr = false,
                b"w:rPr" => in_rpr = false,
                b"w:r" => {
                    if let Some(c) = cur.as_mut() {
                        if !run.text.is_empty() {
                            run.settle();
                            c.runs.push(std::mem::take(&mut run));
                        }
                    }
                }
                b"w:tbl" => table_depth = table_depth.saturating_sub(1),
                b"w:p" => {
                    if let Some(mut c) = cur.take() {
                        c.bold_all = !c.runs.is_empty() && c.runs.iter().all(|r| r.bold || r.text.trim().is_empty());
                        out.push(c);
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let _ = table_depth;
    if tables > 0 {
        report.push(ReportLine { kind: "changed".into(), text: format!("{tables} טבלאות יובאו כטקסט רציף, בלי מבנה טבלה") });
    }
    if images > 0 {
        report.push(ReportLine { kind: "dropped".into(), text: format!("{images} תמונות לא יובאו. אפשר להוסיף תמונה בשער ובעמודים נבחרים") });
    }
    out
}

pub fn preview(paths: &[std::path::PathBuf], choices: Option<&[ImpHead]>) -> Result<DocxPreview, String> {
    let imp = import_many(paths, choices)?;
    Ok(DocxPreview {
        chapters: imp
            .chapters
            .iter()
            .map(|c| ChapterPreview {
                title: c.title.clone(),
                kind: c.kind.clone(),
                paragraphs: c.paras.len(),
                words: c.paras.iter().map(|p| p.text.split_whitespace().count()).sum(),
            })
            .collect(),
        report: imp.report,
        footnotes: imp.footnotes,
        words: imp.words,
        heads: imp.heads,
    })
}

fn slug(name: &str) -> String {
    let mut h: u32 = 5381;
    for b in name.bytes() {
        h = h.wrapping_mul(33).wrapping_add(u32::from(b));
    }
    format!("imp-{h:x}")
}

/// The heading styles and free styles of an import, in the book. Returns the
/// style id for each of the file's own heading styles, by name. `reuse`
/// (content added to a book that already has its design): a heading style
/// the book already has by that name is used as it is, so its look stays.
fn add_styles(root: &mut DocumentRoot, meta: &mut UiMeta, imp: &Imported, reuse: bool) -> HashMap<String, String> {
    let mut head_ids: HashMap<String, String> = HashMap::new();
    for h in imp.heads.iter().filter(|h| !h.auto) {
        if reuse {
            if let Some(e) = meta.design.extra_heads.iter().find(|e| e.name == h.name) {
                head_ids.insert(h.name.clone(), e.id.clone());
                continue;
            }
        }
        // Each a heading style of its own, at its level, looking at first
        // like that level.
        let key = slug(&h.name);
        let mut e = meta.design.new_extra_head(&h.name, h.level, &key);
        e.chapter = h.chapter;
        e.in_toc = h.in_toc;
        head_ids.insert(h.name.clone(), e.id.clone());
        meta.design.extra_heads.retain(|x| x.id != e.id);
        meta.design.extra_heads.push(e);
    }
    // Each free Word style a text style of the book, under its name, looking
    // at first like the body text (designed later in the styles step). One
    // the book already has stays as it is.
    for name in &imp.custom_styles {
        let id = slug(name);
        if !meta.design.text_styles.iter().any(|t| t.id == id) {
            meta.design.text_styles.push(crate::design::TextStyle { word: true, numbered: false, ..crate::design::TextStyle::plain(&id, name) });
        }
    }
    meta.design.apply(root);
    head_ids
}

/// The style id an imported paragraph gets.
fn style_of(p: &ImpPara, head_ids: &HashMap<String, String>) -> String {
    match (&p.head, &p.style_name, p.role.as_str()) {
        (Some(h), _, r) => head_ids.get(h).cloned().unwrap_or_else(|| r.to_string()),
        (None, Some(n), _) => slug(n),
        (None, None, r) => r.to_string(),
    }
}

/// One imported paragraph as a paragraph of the book, at `idx`. Its Word
/// footnotes become real footnotes: their paragraphs go to `notes_acc`
/// (indexed after `notes_prev`), their references into the text.
fn make_para(
    p: &ImpPara,
    style: &str,
    idx: FractionalIndex,
    notes_prev: &mut Option<FractionalIndex>,
    notes_acc: &mut Vec<ParagraphNode>,
) -> ParagraphNode {
    let mut node = ParagraphNode::new(idx, style, &p.text);
    node.heading_level = heading_level_of_style(style);
    let n = node.text.chars().count();
    let spans: Vec<TextSpan> = p
        .spans
        .iter()
        .map(|&(s, e, b, i, u)| {
            TextSpan::new(
                s.min(n),
                e.min(n),
                CharacterFormat {
                    font_weight: if b { Some(700) } else { None },
                    italic: if i { Some(true) } else { None },
                    underline: if u { Some(true) } else { None },
                    ..Default::default()
                },
            )
        })
        .collect();
    node.spans = normalize_spans(spans, n);
    if !p.notes.is_empty() {
        // Each Word footnote becomes a real footnote: its paragraph goes to
        // the part's notes, and its reference into the text.
        let mut notes = p.notes.clone();
        notes.sort_by_key(|(pos, _)| *pos);
        let chars: Vec<char> = node.text.chars().collect();
        let mut new_text = String::new();
        let mut map: Vec<usize> = Vec::with_capacity(chars.len() + 1);
        let mut marks: Vec<(usize, String)> = Vec::new();
        let mut next_note = 0usize;
        let mut new_len = 0usize;
        for i in 0..=chars.len() {
            while next_note < notes.len() && notes[next_note].0.min(chars.len()) == i {
                let nidx = next_index(notes_prev.as_ref(), None);
                *notes_prev = Some(nidx.clone());
                let np = ParagraphNode::new(nidx, "note", &notes[next_note].1);
                marks.push((new_len, np.id.to_string()));
                notes_acc.push(np);
                new_text.push(crate::layout::FN_MARK);
                new_len += 1;
                next_note += 1;
            }
            map.push(new_len);
            if i < chars.len() {
                new_text.push(chars[i]);
                new_len += 1;
            }
        }
        let mut sp: Vec<TextSpan> = node
            .spans
            .iter()
            .map(|t| TextSpan::new(map[t.start.min(chars.len())], map[t.end.min(chars.len())], t.format.clone()))
            .collect();
        for (at, id) in marks {
            sp.push(TextSpan::new(at, at + 1, CharacterFormat { character_style_id: Some(format!("fn:{id}")), ..Default::default() }));
        }
        node.text = new_text;
        node.spans = normalize_spans(sp, new_len);
    }
    node
}

/// Builds the sections from the imported chapters. `kinds` overrides the
/// suggested part for each chapter (the preview step, spec 8.2).
pub fn apply_import(
    root: &mut DocumentRoot,
    meta: &mut UiMeta,
    body: &mut SectionNode,
    imp: Imported,
    kinds: Option<&[String]>,
) {
    let mut pre: Vec<SectionNode> = Vec::new();
    let mut post: Vec<SectionNode> = Vec::new();
    let mut body_started = false;
    let body_flow_idx = &mut None::<FractionalIndex>;
    body.main_flow_mut().unwrap().paragraphs.clear();

    let head_ids = add_styles(root, meta, &imp, false);

    for (i, ch) in imp.chapters.iter().enumerate() {
        let kind = kinds.and_then(|k| k.get(i)).cloned().unwrap_or_else(|| ch.kind.clone());
        let (target_body, mut sec) = if kind == "body" {
            (true, None)
        } else {
            let mut s = SectionNode::new(
                if ch.title.starts_with("קטע ") { default_name(&kind).to_string() } else { ch.title.clone() },
                "page",
            );
            meta.parts.insert(s.id.to_string(), PartMeta::for_kind(&kind));
            s.main_flow_mut().unwrap().paragraphs.clear();
            (false, Some(s))
        };
        let mut prev: Option<FractionalIndex> = None;
        let mut notes_prev: Option<FractionalIndex> = None;
        let mut notes_acc: Vec<ParagraphNode> = Vec::new();
        for p in &ch.paras {
            let style = style_of(p, &head_ids);
            let flow = if target_body { body.main_flow_mut().unwrap() } else { sec.as_mut().unwrap().main_flow_mut().unwrap() };
            let idx = if target_body {
                let n = next_index(body_flow_idx.as_ref(), None);
                *body_flow_idx = Some(n.clone());
                n
            } else {
                let n = next_index(prev.as_ref(), None);
                prev = Some(n.clone());
                n
            };
            let node = make_para(p, &style, idx, &mut notes_prev, &mut notes_acc);
            flow.paragraphs.push(node);
        }
        if !notes_acc.is_empty() {
            let tsec: &mut SectionNode = if target_body { &mut *body } else { sec.as_mut().unwrap() };
            if !tsec.flows.iter().any(|f| f.flow_type == tok_core::model::FlowType::Footnote) {
                tsec.flows.push(tok_core::model::Flow::new(tok_core::model::FlowId::new("notes"), tok_core::model::FlowType::Footnote));
            }
            if let Some(f) = tsec.flows.iter_mut().find(|f| f.flow_type == tok_core::model::FlowType::Footnote) {
                f.paragraphs.extend(notes_acc);
            }
        }
        if let Some(s) = sec {
            if body_started {
                post.push(s);
            } else {
                pre.push(s);
            }
        } else {
            body_started = true;
        }
    }
    root.sections.extend(pre);
    root.sections.push(body.clone());
    root.sections.extend(post);
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "קובץ".into())
}

/// Reads several Word or text files, in the given order, as one import: the
/// chapters of each file follow those of the one before. A file's first
/// stretch of text with no heading to name it is named after the file.
pub fn import_many(paths: &[std::path::PathBuf], choices: Option<&[ImpHead]>) -> Result<Imported, String> {
    if paths.len() == 1 {
        return import(&paths[0], choices);
    }
    if paths.is_empty() {
        return Err("לא נבחר קובץ.".into());
    }
    let mut all = Imported { chapters: Vec::new(), report: Vec::new(), footnotes: 0, words: 0, custom_styles: Vec::new(), heads: Vec::new() };
    let mut notes: Vec<ReportLine> = Vec::new();
    for path in paths {
        let stem = file_stem(path);
        let imp = import(path, choices).map_err(|e| format!("{stem}: {e}"))?;
        let mut untitled = 0usize;
        for mut c in imp.chapters {
            if c.title.starts_with("קטע ") {
                untitled += 1;
                c.title = if untitled == 1 { stem.clone() } else { format!("{stem} ({untitled})") };
                c.kind = suggest_kind(&c.title);
            }
            all.chapters.push(c);
        }
        all.footnotes += imp.footnotes;
        all.words += imp.words;
        for n in imp.custom_styles {
            if !all.custom_styles.contains(&n) {
                all.custom_styles.push(n);
            }
        }
        for h in imp.heads {
            match all.heads.iter_mut().find(|x| x.name == h.name && x.auto == h.auto) {
                Some(x) => {
                    x.count += h.count;
                    x.lines.extend(h.lines);
                }
                None => all.heads.push(h),
            }
        }
        // What one file lost or changed, by file; what was kept is summed below.
        for r in imp.report.into_iter().filter(|r| r.kind != "kept") {
            notes.push(ReportLine { kind: r.kind, text: format!("{stem}: {}", r.text) });
        }
    }
    let n_heads = all.chapters.iter().flat_map(|c| c.paras.iter()).filter(|p| p.role.starts_with('h')).count();
    all.report.push(ReportLine { kind: "kept".into(), text: format!("{} קבצים יובאו, לפי הסדר שבחרת", paths.len()) });
    all.report.push(ReportLine { kind: "kept".into(), text: format!("{n_heads} כותרות נשמרו ככותרות") });
    if all.footnotes > 0 {
        all.report.push(ReportLine { kind: "kept".into(), text: format!("{} הערות שוליים נקראו מהקבצים", all.footnotes) });
    }
    if all.heads.iter().any(|h| !h.auto) {
        all.report.push(ReportLine {
            kind: "kept".into(),
            text: format!(
                "{} סגנונות כותרת נשמרו בשמם: {}",
                all.heads.iter().filter(|h| !h.auto).count(),
                all.heads.iter().filter(|h| !h.auto).map(|h| format!("{} (רמה {})", h.name, h.level)).collect::<Vec<_>>().join(", ")
            ),
        });
    }
    if !all.custom_styles.is_empty() {
        all.report.push(ReportLine {
            kind: "kept".into(),
            text: format!("{} סגנונות נשמרו כסגנונות חופשיים: {}", all.custom_styles.len(), all.custom_styles.join(", ")),
        });
    }
    all.report.extend(notes);
    Ok(all)
}

/// What adding a Word file into a part did.
#[derive(Serialize)]
pub struct Inserted {
    /// The first paragraph added, to show it.
    pub first: Option<String>,
    pub paragraphs: usize,
    pub words: usize,
    pub footnotes: usize,
    pub report: Vec<ReportLine>,
}

/// Gives the paragraphs of a flow fresh positions in their order.
pub fn reindex(paras: &mut [ParagraphNode]) {
    let mut prev: Option<FractionalIndex> = None;
    for p in paras.iter_mut() {
        let n = next_index(prev.as_ref(), None);
        prev = Some(n.clone());
        p.index = n;
    }
}

/// Puts the text of an import into a part of a book that already exists,
/// after the paragraph `after` (at the end of the part when None). An empty
/// paragraph there takes the text in its place. Heading styles the book
/// already has by name are used as they are; new ones are added. The
/// footnotes go to the part's notes.
pub fn insert_into(
    root: &mut DocumentRoot,
    meta: &mut UiMeta,
    part_id: &str,
    after: Option<&str>,
    imp: Imported,
) -> Result<Inserted, String> {
    use tok_core::model::{Flow, FlowId, FlowType};
    if !root.sections.iter().any(|s| s.id.to_string() == part_id) {
        return Err("אין חלק כזה".into());
    }
    let paras: Vec<&ImpPara> = imp.chapters.iter().flat_map(|c| c.paras.iter()).collect();
    if paras.is_empty() {
        return Err("לא נמצא טקסט בקובץ.".into());
    }
    let head_ids = add_styles(root, meta, &imp, true);
    let mut notes_prev: Option<FractionalIndex> = root
        .sections
        .iter()
        .find(|s| s.id.to_string() == part_id)
        .and_then(|s| s.flows.iter().find(|f| f.flow_type == FlowType::Footnote))
        .and_then(|f| f.paragraphs.last().map(|p| p.index.clone()));
    let mut notes_acc: Vec<ParagraphNode> = Vec::new();
    let nodes: Vec<ParagraphNode> = paras
        .iter()
        .map(|p| make_para(p, &style_of(p, &head_ids), FractionalIndex::initial(), &mut notes_prev, &mut notes_acc))
        .collect();
    let first = nodes.first().map(|n| n.id.to_string());
    let words = nodes.iter().map(|n| n.text.split_whitespace().count()).sum();
    let count = nodes.len();
    let sec = root.sections.iter_mut().find(|s| s.id.to_string() == part_id).unwrap();
    let flow = sec.main_flow_mut().ok_or("אין טקסט בחלק")?;
    let mut at = after
        .and_then(|a| flow.paragraphs.iter().position(|p| p.id.to_string() == a))
        .map_or(flow.paragraphs.len(), |i| i + 1);
    // The caret in an empty paragraph: the text goes in its place.
    if at > 0 {
        let p = &flow.paragraphs[at - 1];
        if p.text.trim().is_empty() && p.image.is_none() && p.ornament.is_none() {
            flow.paragraphs.remove(at - 1);
            at -= 1;
        }
    }
    flow.paragraphs.splice(at..at, nodes);
    reindex(&mut flow.paragraphs);
    if !notes_acc.is_empty() {
        if !sec.flows.iter().any(|f| f.flow_type == FlowType::Footnote) {
            sec.flows.push(Flow::new(FlowId::new("notes"), FlowType::Footnote));
        }
        if let Some(f) = sec.flows.iter_mut().find(|f| f.flow_type == FlowType::Footnote) {
            f.paragraphs.extend(notes_acc);
        }
    }
    Ok(Inserted { first, paragraphs: count, words, footnotes: imp.footnotes, report: imp.report })
}

/// The paragraphs a heading carries with it: the heading and everything after
/// it up to the next heading of its level or higher. Returns the range in
/// `paras`.
pub fn heading_block(paras: &[ParagraphNode], head: usize) -> std::ops::Range<usize> {
    let depth = crate::book::heading_depth(&paras[head].style_id).unwrap_or(1);
    let end = paras[head + 1..]
        .iter()
        .position(|p| crate::book::heading_depth(&p.style_id).is_some_and(|d| d <= depth))
        .map_or(paras.len(), |i| head + 1 + i);
    head..end
}

/// Moves a heading with all its content (its block, as in Word's navigation
/// pane) to before the paragraph `before`, or to the end of the part when
/// None. Returns false when there is nothing to move (the place is inside the
/// block itself, or where it already is).
pub fn move_heading(paras: &mut Vec<ParagraphNode>, head: &str, before: Option<&str>) -> Result<bool, String> {
    let h = paras.iter().position(|p| p.id.to_string() == head).ok_or("הכותרת לא נמצאה")?;
    if crate::book::heading_depth(&paras[h].style_id).is_none() {
        return Err("הפסקה הזו אינה כותרת".into());
    }
    let block = heading_block(paras, h);
    let to = match before {
        Some(b) => paras.iter().position(|p| p.id.to_string() == b).ok_or("המקום לא נמצא")?,
        None => paras.len(),
    };
    if to >= block.start && to <= block.end {
        return Ok(false);
    }
    let moved: Vec<ParagraphNode> = paras.drain(block.clone()).collect();
    let at = if to > block.end { to - moved.len() } else { to };
    paras.splice(at..at, moved);
    reindex(paras);
    Ok(true)
}

fn default_name(kind: &str) -> &'static str {
    match kind {
        "preface" => "הקדמה",
        "approvals" => "הסכמות ומכתבי ברכה",
        "index" => "מפתח",
        "appendix" => "נספח",
        "dedication" => "הקדשה",
        "toc" => "תוכן עניינים",
        _ => "חלק",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A Word file with two styles of the user's own based on heading 1
    /// ("כותרת חבורה", "שם הכותב"), and headings 2 and 3, as Hebrew Word
    /// writes them (style ids "1", "2", "3"; the custom ones carry no outline
    /// level of their own).
    fn sample_docx() -> std::path::PathBuf {
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:style w:type="paragraph" w:default="1" w:styleId="a"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="1"><w:name w:val="heading 1"/><w:basedOn w:val="a"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="2"><w:name w:val="heading 2"/><w:basedOn w:val="a"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="3"><w:name w:val="heading 3"/><w:basedOn w:val="a"/><w:pPr><w:outlineLvl w:val="2"/></w:pPr></w:style>
<w:style w:type="paragraph" w:customStyle="1" w:styleId="hav"><w:name w:val="כותרת חבורה"/><w:basedOn w:val="1"/><w:rPr><w:sz w:val="40"/></w:rPr></w:style>
<w:style w:type="paragraph" w:customStyle="1" w:styleId="auth"><w:name w:val="שם הכותב"/><w:basedOn w:val="1"/></w:style>
</w:styles>"#;
        let p = |style: &str, text: &str| {
            let st = if style.is_empty() { String::new() } else { format!(r#"<w:pPr><w:pStyle w:val="{style}"/></w:pPr>"#) };
            format!("<w:p>{st}<w:r><w:t>{text}</w:t></w:r></w:p>")
        };
        let mut body = String::new();
        for (hav, auth) in [("חבורה ראשונה", "רבי ראובן"), ("חבורה שנייה", "רבי שמעון")] {
            body += &p("hav", hav);
            body += &p("auth", auth);
            body += &p("", "דברי פתיחה של החבורה, טקסט רגיל לגמרי.");
            body += &p("2", "סעיף ראשון");
            body += &p("", "טקסט של הסעיף הראשון בחבורה.");
            body += &p("3", "תת סעיף");
            body += &p("", "טקסט של תת הסעיף.");
        }
        let doc = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
        );
        let dir = std::env::temp_dir().join(format!("keter-docx-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("heads.docx");
        let f = std::fs::File::create(&path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("word/styles.xml", o).unwrap();
        z.write_all(styles.as_bytes()).unwrap();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(doc.as_bytes()).unwrap();
        z.finish().unwrap();
        path
    }

    #[test]
    fn heading_styles_of_the_users_own_keep_their_names() {
        let path = sample_docx();
        let imp = import(&path, None).unwrap();
        assert_eq!(
            imp.heads,
            vec![
                ImpHead { name: "כותרת חבורה".into(), level: 1, chapter: true, in_toc: true, count: 2, auto: false, lines: vec![] },
                ImpHead { name: "שם הכותב".into(), level: 1, chapter: false, in_toc: false, count: 2, auto: false, lines: vec![] },
            ],
            "the author's name under each title is a subtitle, not a chapter"
        );
        let titles: Vec<&str> = imp.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["חבורה ראשונה", "חבורה שנייה"]);
        assert!(imp.custom_styles.is_empty());

        // In the book: styles by name, at their level, paragraphs in them.
        let inp: crate::cmds::NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "בדיקה", "author": "", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null, "text": null, "docx": null, "docx_map": null
        }))
        .unwrap();
        let mut b = crate::cmds::build_new_book(&inp, tok_typeset::font::FontManager::default(), Some(imp));
        let d = &b.meta.design;
        assert_eq!(d.extra_heads.len(), 2);
        let hav = d.extra_heads.iter().find(|e| e.name == "כותרת חבורה").unwrap().clone();
        let auth = d.extra_heads.iter().find(|e| e.name == "שם הכותב").unwrap().clone();
        assert!(hav.id.starts_with("h1-") && auth.id.starts_with("h1-"));
        assert!(d.opens_chapter(&hav.id) && !d.opens_chapter(&auth.id));
        assert!(d.head_in_toc(&hav.id) && !d.head_in_toc(&auth.id));
        for e in [&hav, &auth] {
            let s = b.root.paragraph_styles.iter().find(|s| s.id == e.id).expect("style in the book");
            assert_eq!(s.name, e.name);
        }
        let pars: Vec<(String, String)> = b
            .root
            .sections
            .iter()
            .filter_map(|s| s.main_flow())
            .flat_map(|f| f.paragraphs.iter().map(|p| (p.style_id.clone(), p.text.clone())))
            .collect();
        let style_of = |t: &str| pars.iter().find(|p| p.1 == t).map(|p| p.0.clone()).unwrap();
        assert_eq!(style_of("חבורה שנייה"), hav.id);
        assert_eq!(style_of("רבי שמעון"), auth.id);
        assert_eq!(style_of("סעיף ראשון"), "h2");
        assert_eq!(style_of("תת סעיף"), "h3");
        assert_eq!(crate::book::heading_depth(&auth.id), Some(1));
        b.relayout_now();

        // A book whose design lost its heading styles (the paragraphs and the
        // styles are still in it) gets them back by name, so the headings
        // step shows "שם הכותב" again; a style no paragraph uses stays out.
        b.root.paragraph_styles.push(tok_core::styles::ParagraphStyle { id: "h2-gone".into(), name: "ישן".into(), ..Default::default() });
        b.meta.design.extra_heads.clear();
        b.sync_meta();
        let d = &b.meta.design;
        let back = d.extra_head(&auth.id).expect("the author's style is back");
        assert_eq!(back.name, "שם הכותב");
        assert!(!back.chapter && back.in_toc);
        assert!(d.extra_head(&hav.id).is_some());
        assert!(d.extra_head("h2-gone").is_none());
        assert_eq!(d.extra_heads.len(), 2);

        // The preview's choices win: the author's name as a level-2 heading in the contents.
        let mine = [ImpHead { name: "שם הכותב".into(), level: 2, chapter: false, in_toc: true, count: 0, auto: false, lines: vec![] }];
        let imp = import(&path, Some(&mine)).unwrap();
        let auth = imp.heads.iter().find(|h| h.name == "שם הכותב").unwrap();
        assert_eq!((auth.level, auth.chapter, auth.in_toc), (2, false, true));
        assert_eq!(imp.chapters.len(), 2);
        // ...or a chapter of its own.
        let mine = [ImpHead { name: "שם הכותב".into(), level: 1, chapter: true, in_toc: true, count: 0, auto: false, lines: vec![] }];
        assert_eq!(import(&path, Some(&mine)).unwrap().chapters.len(), 4);
    }

    /// A plain Word file: paragraphs of (Word style id, text), the styles of
    /// `sample_docx`, and a footnote on every paragraph whose text ends in "*".
    fn plain_docx(name: &str, paras: &[(&str, &str)]) -> std::path::PathBuf {
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:style w:type="paragraph" w:default="1" w:styleId="a"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="1"><w:name w:val="heading 1"/><w:basedOn w:val="a"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="2"><w:name w:val="heading 2"/><w:basedOn w:val="a"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
<w:style w:type="paragraph" w:customStyle="1" w:styleId="hav"><w:name w:val="כותרת חבורה"/><w:basedOn w:val="1"/></w:style>
</w:styles>"#;
        let mut body = String::new();
        let mut notes = String::new();
        let mut n = 1;
        for (style, text) in paras {
            let st = if style.is_empty() { String::new() } else { format!(r#"<w:pPr><w:pStyle w:val="{style}"/></w:pPr>"#) };
            let (t, note) = match text.strip_suffix('*') {
                Some(t) => (t, true),
                None => (*text, false),
            };
            let r = if note {
                n += 1;
                notes += &format!(r#"<w:footnote w:id="{n}"><w:p><w:r><w:t>הערה על {t}</w:t></w:r></w:p></w:footnote>"#);
                format!(r#"<w:r><w:t>{t}</w:t></w:r><w:r><w:footnoteReference w:id="{n}"/></w:r>"#)
            } else {
                format!("<w:r><w:t>{t}</w:t></w:r>")
            };
            body += &format!("<w:p>{st}{r}</w:p>");
        }
        let doc = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
        );
        let fns = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnote w:type="separator" w:id="0"/>{notes}</w:footnotes>"#
        );
        let dir = std::env::temp_dir().join(format!("keter-docx-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.docx"));
        let f = std::fs::File::create(&path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("word/styles.xml", o).unwrap();
        z.write_all(styles.as_bytes()).unwrap();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(doc.as_bytes()).unwrap();
        z.start_file("word/footnotes.xml", o).unwrap();
        z.write_all(fns.as_bytes()).unwrap();
        z.finish().unwrap();
        path
    }

    /// A Word file whose headings are only bigger or bold text: (size in half
    /// points, bold, centered, text). The body is 12 points (sz 24), set in
    /// the document defaults.
    fn hand_docx(name: &str, paras: &[(u16, bool, bool, &str)]) -> std::path::PathBuf {
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/><w:szCs w:val="24"/></w:rPr></w:rPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="a"><w:name w:val="Normal"/></w:style>
</w:styles>"#;
        let mut body = String::new();
        for &(sz, b, c, text) in paras {
            let ppr = if c { r#"<w:pPr><w:jc w:val="center"/><w:rPr><w:b/></w:rPr></w:pPr>"# } else { "" };
            let mut rpr = String::new();
            if b {
                rpr += "<w:b/><w:bCs/>";
            }
            if sz != 24 {
                rpr += &format!(r#"<w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/>"#);
            }
            body += &format!("<w:p>{ppr}<w:r><w:rPr>{rpr}</w:rPr><w:t>{text}</w:t></w:r></w:p>");
        }
        let doc = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
        );
        let dir = std::env::temp_dir().join(format!("keter-docx-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.docx"));
        let f = std::fs::File::create(&path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("word/styles.xml", o).unwrap();
        z.write_all(styles.as_bytes()).unwrap();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(doc.as_bytes()).unwrap();
        z.finish().unwrap();
        path
    }

    fn hand_sample() -> std::path::PathBuf {
        let long = "טקסט רגיל של גוף הספר, ארוך דיו כדי להיות הגודל הנפוץ בקובץ כולו ולא כותרת בשום אופן.";
        hand_docx(
            "hand",
            &[
                (36, true, true, "פרק ראשון"),
                (28, true, false, "סעיף א"),
                (24, false, false, long),
                (24, true, false, "הערה חשובה"),
                (24, false, false, long),
                (24, true, false, "שורה מודגשת שמסתיימת בנקודה."),
                (36, true, true, "פרק שני"),
                (28, true, false, "סעיף ב"),
                (24, false, false, long),
                (36, false, false, &format!("{long} {long}")),
            ],
        )
    }

    #[test]
    fn headings_written_by_hand_are_found_by_their_look() {
        let imp = import(&hand_sample(), None).unwrap();
        let auto: Vec<_> = imp.heads.iter().filter(|h| h.auto).map(|h| (h.name.as_str(), h.level, h.count)).collect();
        assert_eq!(auto, [("גודל 18, מודגש, ממורכז", 1, 2), ("גודל 14, מודגש", 2, 2), ("גודל רגיל, מודגש", 3, 1)]);
        assert_eq!(imp.chapters.len(), 2, "a level 1 heading opens a chapter");
        assert_eq!(imp.chapters[0].title, "פרק ראשון");
        let roles: Vec<_> = imp.chapters[0].paras.iter().map(|p| p.role.as_str()).collect();
        assert_eq!(roles, ["h1", "h2", "body", "h3", "body", "body"]);
        // A long paragraph in a big font is not a heading.
        assert_eq!(imp.chapters[1].paras.last().unwrap().role, "body");
        assert!(imp.custom_styles.is_empty());

        // The preview's answers: a group, and one line on its own.
        let mut choices = imp.heads.clone();
        choices[2].level = 0;
        choices[1].lines[1].level = Some(3);
        let imp = import(&hand_sample(), Some(&choices)).unwrap();
        let roles: Vec<_> = imp.chapters.iter().flat_map(|c| c.paras.iter()).map(|p| p.role.as_str()).collect();
        assert_eq!(roles, ["h1", "h2", "body", "body", "body", "body", "h1", "h3", "body", "body"]);

        // In the book they are the plain heading styles, not styles of their own.
        let b = new_book_from(Some(imp));
        assert!(b.meta.design.extra_heads.is_empty());
    }

    /// Word shows Hebrew bold only by `w:bCs`. A run with `<w:b/>` alone (as
    /// Word writes it when bold was turned on and off around Latin letters)
    /// is regular Hebrew text, and Latin text still follows `w:b`.
    #[test]
    fn hebrew_is_bold_only_by_its_complex_script_bold() {
        let xml = r#"<w:document><w:body>
<w:p><w:r><w:rPr><w:b/><w:rtl/></w:rPr><w:t>טקסט רגיל</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b/><w:bCs/><w:rtl/></w:rPr><w:t>טקסט מודגש</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:bCs/></w:rPr><w:t>מודגש בלי סימון כיוון</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r><w:r><w:rPr><w:bCs/></w:rPr><w:t>Plain</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:i/><w:rtl/></w:rPr><w:t>לא נטוי</w:t></w:r><w:r><w:rPr><w:iCs/></w:rPr><w:t>נטוי</w:t></w:r></w:p>
</w:body></w:document>"#;
        let mut report = Vec::new();
        let p = parse_document(xml, &HashMap::new(), &mut report);
        let bold: Vec<Vec<bool>> = p.iter().map(|p| p.runs.iter().map(|r| r.bold).collect()).collect();
        assert_eq!(bold, [vec![false], vec![true], vec![true], vec![true, false], vec![false, false]]);
        let italic: Vec<bool> = p[4].runs.iter().map(|r| r.italic).collect();
        assert_eq!(italic, [false, true]);
        assert!(!p[0].bold_all && p[1].bold_all);
    }

    /// A manual line break in Word stays a line break inside the paragraph,
    /// and a page break is not a line break.
    #[test]
    fn a_manual_line_break_stays_inside_the_paragraph() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>כותרת ארוכה</w:t><w:br/><w:t>המשך</w:t></w:r></w:p><w:p><w:r><w:t>א</w:t><w:br w:type="page"/><w:t>ב</w:t></w:r></w:p></w:body></w:document>"#;
        let mut report = Vec::new();
        let raws = parse_document(xml, &HashMap::new(), &mut report);
        let texts: Vec<String> = raws.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(texts, ["כותרת ארוכה\u{2028}המשך", "אב"]);
        assert_eq!(crate::layout::one_line("כותרת ארוכה\u{2028}המשך"), "כותרת ארוכה המשך");
    }

    #[test]
    fn a_file_with_heading_styles_is_not_guessed_at() {
        let imp = import(&sample_docx(), None).unwrap();
        assert!(imp.heads.iter().all(|h| !h.auto));
    }

    fn new_book_from(imp: Option<Imported>) -> crate::book::Book {
        let inp: crate::cmds::NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "בדיקה", "author": "", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null, "text": null, "docx": null, "docx_map": null
        }))
        .unwrap();
        crate::cmds::build_new_book(&inp, tok_typeset::font::FontManager::default(), imp)
    }

    fn body_texts(b: &crate::book::Book) -> Vec<String> {
        let sec = b.root.sections.iter().find(|s| b.part_meta(s).kind == "body").unwrap();
        sec.main_flow().unwrap().paragraphs.iter().map(|p| p.text.replace(crate::layout::FN_MARK, "")).collect()
    }

    #[test]
    fn several_files_import_as_one_in_order() {
        let a = plain_docx("הקדמה", &[("", "דברי הקדמה*")]);
        let b = plain_docx("חבורה א", &[("hav", "חבורה ראשונה"), ("", "טקסט א*")]);
        let c = plain_docx("חבורה ב", &[("hav", "חבורה שנייה"), ("", "טקסט ב"), ("hav", "חבורה שלישית"), ("", "טקסט ג*")]);
        let imp = import_many(&[a, b, c], None).unwrap();
        let titles: Vec<&str> = imp.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["הקדמה", "חבורה ראשונה", "חבורה שנייה", "חבורה שלישית"], "a file's untitled start is named after the file");
        assert_eq!(imp.chapters[0].kind, "preface", "the file's name suggests the part");
        assert_eq!(imp.footnotes, 3);
        assert_eq!(imp.heads.len(), 1);
        assert_eq!(imp.heads[0].count, 3, "a heading style used in several files is one style");
        let p = preview(&[plain_docx("x", &[("", "א")]), plain_docx("y", &[("", "ב")])], None).unwrap();
        assert_eq!(p.chapters.len(), 2);

        let kinds: Vec<String> = vec!["preface".into(), "body".into(), "body".into(), "body".into()];
        let inp: crate::cmds::NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "בדיקה", "author": "", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null, "text": null, "docx": null, "docx_map": kinds
        }))
        .unwrap();
        let bk = crate::cmds::build_new_book(&inp, tok_typeset::font::FontManager::default(), Some(imp));
        assert!(bk.root.sections.iter().any(|s| s.name == "הקדמה" && bk.part_meta(s).kind == "preface"));
        assert_eq!(body_texts(&bk), ["חבורה ראשונה", "טקסט א", "חבורה שנייה", "טקסט ב", "חבורה שלישית", "טקסט ג"]);
    }

    #[test]
    fn a_word_file_goes_in_after_a_paragraph() {
        let first = plain_docx("ספר", &[("hav", "חבורה ראשונה"), ("", "טקסט א*"), ("hav", "חבורה שלישית"), ("", "טקסט ג")]);
        let mut bk = new_book_from(Some(import(&first, None).unwrap()));
        let hav = bk.meta.design.extra_heads.iter().find(|e| e.name == "כותרת חבורה").unwrap().id.clone();
        let body_id = bk.root.sections.iter().find(|s| bk.part_meta(s).kind == "body").unwrap().id.to_string();
        let after = bk.main_paragraphs(&body_id)[1].id.to_string();

        let late = plain_docx("מאוחרת", &[("hav", "חבורה שנייה"), ("", "טקסט ב*"), ("2", "סעיף")]);
        let imp = import(&late, None).unwrap();
        let r = bk.edit("הוספה", |root, meta| insert_into(root, meta, &body_id, Some(&after), imp)).unwrap();
        assert_eq!(r.paragraphs, 3);
        assert_eq!(r.footnotes, 1);
        assert_eq!(body_texts(&bk), ["חבורה ראשונה", "טקסט א", "חבורה שנייה", "טקסט ב", "סעיף", "חבורה שלישית", "טקסט ג"]);
        let paras = bk.main_paragraphs(&body_id);
        assert_eq!(paras[2].style_id, hav, "the book's own heading style of that name is used");
        assert_eq!(paras[4].style_id, "h2");
        assert!(paras.windows(2).all(|w| w[0].index < w[1].index), "positions follow the order");
        assert_eq!(bk.meta.design.extra_heads.iter().filter(|e| e.name == "כותרת חבורה").count(), 1);
        let sec = bk.root.sections.iter().find(|s| s.id.to_string() == body_id).unwrap();
        let notes = sec.flows.iter().find(|f| f.flow_type == tok_core::model::FlowType::Footnote).unwrap();
        assert_eq!(notes.paragraphs.len(), 2);
        let refs = crate::cmds::footnote_refs_of(sec);
        assert!(notes.paragraphs.iter().all(|n| refs.contains(&n.id.to_string())), "every note has its reference");
        bk.relayout_now();

        // An empty paragraph at the caret takes the text in its place.
        let empty_after = {
            let flow = bk.root.sections.iter_mut().find(|s| s.id.to_string() == body_id).unwrap().main_flow_mut().unwrap();
            let p = ParagraphNode::new(next_index(flow.paragraphs.last().map(|p| &p.index), None), "body", "");
            let id = p.id.to_string();
            flow.paragraphs.push(p);
            id
        };
        let imp = import(&plain_docx("סוף", &[("", "שורה אחרונה")]), None).unwrap();
        bk.edit("הוספה", |root, meta| insert_into(root, meta, &body_id, Some(&empty_after), imp)).unwrap();
        assert_eq!(body_texts(&bk).last().unwrap(), "שורה אחרונה");
        assert!(!bk.main_paragraphs(&body_id).iter().any(|p| p.id.to_string() == empty_after));
    }

    #[test]
    fn a_heading_moves_with_its_content() {
        let f = plain_docx(
            "סדר",
            &[("", "פתיחה"), ("1", "א"), ("", "טקסט א"), ("2", "א1"), ("", "טקסט א1"), ("1", "ב"), ("", "טקסט ב"), ("1", "ג"), ("", "טקסט ג")],
        );
        let bk = new_book_from(Some(import(&f, None).unwrap()));
        let mut paras: Vec<ParagraphNode> = bk.root.sections.iter().filter_map(|s| s.main_flow()).flat_map(|f| f.paragraphs.clone()).collect();
        let id = |paras: &[ParagraphNode], t: &str| paras.iter().find(|p| p.text == t).unwrap().id.to_string();
        let texts = |paras: &[ParagraphNode]| paras.iter().map(|p| p.text.clone()).collect::<Vec<_>>();
        // "ג" before "א": its text goes with it.
        let (g, a) = (id(&paras, "ג"), id(&paras, "א"));
        assert!(move_heading(&mut paras, &g, Some(&a)).unwrap());
        assert_eq!(texts(&paras), ["פתיחה", "ג", "טקסט ג", "א", "טקסט א", "א1", "טקסט א1", "ב", "טקסט ב"]);
        // "א" to the end: its sub-heading goes with it.
        assert!(move_heading(&mut paras, &a, None).unwrap());
        assert_eq!(texts(&paras), ["פתיחה", "ג", "טקסט ג", "ב", "טקסט ב", "א", "טקסט א", "א1", "טקסט א1"]);
        assert!(paras.windows(2).all(|w| w[0].index < w[1].index));
        // Into itself, or where it already is: nothing to do.
        let a1 = id(&paras, "א1");
        assert!(!move_heading(&mut paras, &a, Some(&a1)).unwrap());
        let b = id(&paras, "ב");
        assert!(!move_heading(&mut paras, &b, Some(&a)).unwrap());
        // A sub-heading moves alone.
        let tg = id(&paras, "טקסט ג");
        assert!(move_heading(&mut paras, &a1, Some(&tg)).unwrap());
        assert_eq!(texts(&paras), ["פתיחה", "ג", "א1", "טקסט א1", "טקסט ג", "ב", "טקסט ב", "א", "טקסט א"]);
        let tb = id(&paras, "טקסט ב");
        assert!(move_heading(&mut paras, &tb, None).is_err(), "only a heading moves");
    }

    #[test]
    fn heading_depth_reads_the_level_from_the_id() {
        use crate::book::heading_depth;
        assert_eq!(heading_depth("h1"), Some(1));
        assert_eq!(heading_depth("h4"), Some(4));
        assert_eq!(heading_depth("h2-imp-1a2b"), Some(2));
        assert_eq!(heading_depth("h5"), None);
        assert_eq!(heading_depth("header"), None);
        assert_eq!(heading_depth("h12"), None);
        assert_eq!(heading_depth("hakdasha"), None);
        assert_eq!(heading_depth("imp-1a2b"), None);
    }
}
