//! Word import (spec 8). Reads .docx directly: headings stay headings, bold
//! and italic stay as character formatting, styles become styles, footnotes
//! are collected, and a report says what was and was not carried over.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;
use serde::Serialize;
use tok_core::id::FractionalIndex;
use tok_core::model::{DocumentRoot, ParagraphNode, SectionNode};
use tok_core::spans::{normalize_spans, TextSpan};
use tok_core::styles::{CharacterFormat, ParagraphStyle};

use crate::book::{heading_level_of_style, next_index};
use crate::meta::{PartMeta, UiMeta};

#[derive(Clone, Debug, Default)]
pub struct Run {
    text: String,
    bold: bool,
    italic: bool,
    underline: bool,
}

#[derive(Clone, Debug, Default)]
struct RawPara {
    style_id: String,
    outline: Option<u8>,
    runs: Vec<Run>,
    notes: Vec<(usize, String)>,
    section_break: bool,
    bold_all: bool,
}

#[derive(Clone, Debug)]
pub struct ImpPara {
    pub role: String,
    pub text: String,
    pub spans: Vec<(usize, usize, bool, bool, bool)>,
    pub notes: Vec<(usize, String)>,
    pub style_name: Option<String>,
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

struct StyleDef {
    name: String,
    outline: Option<u8>,
    based_on: Option<String>,
}

fn parse_styles(xml: &str) -> HashMap<String, StyleDef> {
    let mut m = HashMap::new();
    let mut r = Reader::from_str(xml);
    let mut cur: Option<(String, StyleDef)> = None;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match e.name().as_ref() {
                b"w:style" => {
                    if attr(&e, b"w:type").as_deref() == Some("paragraph") {
                        if let Some(id) = attr(&e, b"w:styleId") {
                            cur = Some((id, StyleDef { name: String::new(), outline: None, based_on: None }));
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
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    m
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

pub fn import(path: &Path) -> Result<Imported, String> {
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
    let styles = read_entry(&mut z, "word/styles.xml").map(|x| parse_styles(&x)).unwrap_or_default();
    let notes_map = read_entry(&mut z, "word/footnotes.xml").map(|x| parse_footnotes(&x)).unwrap_or_default();

    let mut report = Vec::new();
    let raws = parse_document(&doc_xml, &notes_map, &mut report);

    // Resolve roles and merge runs.
    let mut custom: Vec<String> = Vec::new();
    let mut paras: Vec<(ImpPara, bool)> = Vec::new();
    let mut footnotes = 0usize;
    for rp in raws {
        let def = styles.get(&rp.style_id);
        let mut outline = rp.outline.or_else(|| def.and_then(|d| d.outline));
        if outline.is_none() {
            // Walk the inheritance chain for an outline level.
            let mut cur = def.and_then(|d| d.based_on.clone());
            let mut guard = 0;
            while let Some(id) = cur {
                guard += 1;
                if guard > 6 {
                    break;
                }
                let Some(d) = styles.get(&id) else { break };
                if d.outline.is_some() {
                    outline = d.outline;
                    break;
                }
                cur = d.based_on.clone();
            }
        }
        let name = def.map(|d| d.name.clone()).unwrap_or_default();
        let (role, known) = role_of(&name, outline);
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
            paras.push((ImpPara { role: "empty".into(), text: String::new(), spans: vec![], notes: vec![], style_name: None }, rp.section_break));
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
        // A short line that is bold from start to end reads as a heading.
        if role == "body" && style_name.is_none() && rp.bold_all && keep > 0 && keep <= 60 && !t.ends_with('.') && !t.ends_with(':') {
            role = "h2".into();
            report.push(ReportLine { kind: "changed".into(), text: format!("שורה מודגשת קצרה סומנה ככותרת: {}", t.chars().take(30).collect::<String>()) });
        }
        paras.push((
            ImpPara { role, text: t.to_string(), spans, notes: rp.notes, style_name },
            rp.section_break,
        ));
    }

    // Chapters: split on level-1 headings and on Word section breaks.
    let mut chapters: Vec<ImpChapter> = Vec::new();
    let mut cur: Option<ImpChapter> = None;
    let mut pending_break = false;
    for (p, sect_break) in paras {
        if p.role == "empty" {
            pending_break |= sect_break;
            continue;
        }
        if p.role == "h1" || pending_break || cur.is_none() {
            if let Some(c) = cur.take() {
                chapters.push(c);
            }
            let title = if p.role == "h1" { p.text.clone() } else { format!("קטע {}", chapters.len() + 1) };
            cur = Some(ImpChapter { kind: suggest_kind(&title), title, paras: Vec::new() });
        }
        pending_break = sect_break;
        cur.as_mut().unwrap().paras.push(p);
    }
    if let Some(c) = cur.take() {
        chapters.push(c);
    }
    let words: usize = chapters.iter().flat_map(|c| c.paras.iter()).map(|p| p.text.split_whitespace().count()).sum();
    let heads = chapters.iter().flat_map(|c| c.paras.iter()).filter(|p| p.role.starts_with('h')).count();
    report.insert(0, ReportLine { kind: "kept".into(), text: format!("{heads} כותרות נשמרו ככותרות") });
    if footnotes > 0 {
        report.insert(1, ReportLine { kind: "kept".into(), text: format!("{footnotes} הערות שוליים נקראו מהקובץ") });
    }
    if !custom.is_empty() {
        report.push(ReportLine {
            kind: "kept".into(),
            text: format!("{} סגנונות נשמרו כסגנונות חופשיים: {}", custom.len(), custom.join(", ")),
        });
    }
    Ok(Imported { chapters, report, footnotes, words, custom_styles: custom })
}

fn from_plain(text: &str) -> Imported {
    let paras: Vec<ImpPara> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| ImpPara { role: "body".into(), text: l.to_string(), spans: vec![], notes: vec![], style_name: None })
        .collect();
    let words = paras.iter().map(|p| p.text.split_whitespace().count()).sum();
    Imported {
        chapters: vec![ImpChapter { title: "גוף הספר".into(), kind: "body".into(), paras }],
        report: vec![ReportLine { kind: "dropped".into(), text: "קובץ טקסט: אין בו עיצוב וכותרות, הכל יובא כגוף הטקסט.".into() }],
        footnotes: 0,
        words,
        custom_styles: vec![],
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
                    b"w:b" if in_rpr => run.bold = attr(e, b"w:val").as_deref() != Some("0") && attr(e, b"w:val").as_deref() != Some("false"),
                    b"w:i" if in_rpr => run.italic = attr(e, b"w:val").as_deref() != Some("0") && attr(e, b"w:val").as_deref() != Some("false"),
                    b"w:u" if in_rpr => run.underline = attr(e, b"w:val").as_deref() != Some("none"),
                    b"w:t" => in_t = true,
                    b"w:tab" => run.text.push(' '),
                    b"w:br" => {
                        if attr(e, b"w:type").as_deref() != Some("page") {
                            run.text.push(' ');
                        }
                    }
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

pub fn preview(path: &Path) -> Result<DocxPreview, String> {
    let imp = import(path)?;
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
    })
}

fn slug(name: &str) -> String {
    let mut h: u32 = 5381;
    for b in name.bytes() {
        h = h.wrapping_mul(33).wrapping_add(u32::from(b));
    }
    format!("imp-{h:x}")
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

    // Free styles for custom Word styles.
    for name in &imp.custom_styles {
        let base = root.paragraph_styles.iter().find(|s| s.id == "body").cloned().unwrap_or_default();
        root.paragraph_styles.push(ParagraphStyle { id: slug(name), name: name.clone(), ..base });
    }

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
            let style = match (&p.style_name, p.role.as_str()) {
                (Some(n), _) => slug(n),
                (None, r) => r.to_string(),
            };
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
            let mut node = ParagraphNode::new(idx, &style, &p.text);
            node.heading_level = heading_level_of_style(&style);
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
                        notes_prev = Some(nidx.clone());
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
