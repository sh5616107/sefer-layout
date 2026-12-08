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
    notes: Vec<(usize, ImpNote)>,
    section_break: bool,
    bold_all: bool,
    /// The paragraph's own alignment is centered (`None`: as its style).
    center: Option<bool>,
    /// The pictures in the paragraph, each at the place in its text where it
    /// stands (in letters).
    pics: Vec<(usize, RawPic)>,
    /// A row of a table: the text of its cells in one paragraph, with
    /// `table::CELL` between them.
    table_row: bool,
    /// The first row of a table: the widths of its columns in Word (any
    /// unit; empty when the file does not give them).
    table_start: Option<Vec<f32>>,
    /// The first row of a table, marked in Word to repeat at the top of
    /// every page (`w:tblHeader`).
    table_header: bool,
    /// The first row of a table: its merged cells (`w:gridSpan`, `w:vMerge`).
    table_merges: Vec<crate::table::Merge>,
}

impl RawPara {
    fn len(&self) -> usize {
        self.runs.iter().map(|r| r.text.chars().count()).sum()
    }

    /// Adds a paragraph of a cell to the row, after the cell's earlier
    /// paragraphs with a line break. Its footnotes and pictures keep their
    /// places.
    fn append_cell_para(&mut self, c: RawPara, same_cell: bool) {
        if same_cell {
            self.runs.push(Run { text: tok_typeset::engine::LINE_BREAK.to_string(), ..Default::default() });
        }
        let at = self.len();
        self.notes.extend(c.notes.into_iter().map(|(p, t)| (p + at, t)));
        self.pics.extend(c.pics.into_iter().map(|(p, x)| (p + at, x)));
        self.runs.extend(c.runs);
    }
}

/// A picture of the Word file as the text refers to it: its relationship id
/// and the size Word shows it in, in points.
#[derive(Clone, Debug, Default)]
struct RawPic {
    rid: String,
    /// The picture links to a file outside the document (`r:link`).
    linked: bool,
    w_pt: f32,
    h_pt: f32,
}

/// What the body of a Word file holds besides its paragraphs.
#[derive(Default)]
struct DocExtras {
    tables: usize,
    /// Drawings that are not pictures (charts, shapes, SmartArt). Text boxes
    /// are not counted: their text comes in as paragraphs.
    shapes: usize,
    /// The width of the text block, in points: the page less its margins.
    text_w_pt: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct ImpPara {
    pub role: String,
    pub text: String,
    pub spans: Vec<(usize, usize, bool, bool, bool)>,
    pub notes: Vec<(usize, ImpNote)>,
    pub style_name: Option<String>,
    /// The Word heading style of the user's own this paragraph has (one
    /// based on a heading, or with an outline level), by name.
    pub head: Option<String>,
    /// A picture of the file, in a paragraph of its own (role "image").
    pub image: Option<ImpImage>,
    /// The first row of a table (role "table"): the table's settings, the
    /// widths of its columns as parts of the table's (empty: by their text).
    pub table: Option<crate::table::TableMeta>,
}

/// A picture brought from the Word file. Its bytes are in `Imported::assets`
/// under `asset`.
#[derive(Clone, Debug)]
pub struct ImpImage {
    pub asset: String,
    pub w_px: u32,
    pub h_px: u32,
    /// Its width in Word as a part of the width of Word's text block (0..1),
    /// so it takes the same part of the book's.
    pub frac: f32,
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
    /// The pictures' files, to go into the book's package: (path, bytes).
    pub assets: Vec<(String, Vec<u8>)>,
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

/// A Word footnote as the book keeps it: one paragraph, Word's paragraphs
/// joined by line breaks, its bold, italic and underline kept; under it the
/// first picture and the first table it has. A table after the first comes
/// as lines of text, its cells side by side.
#[derive(Clone, Debug, Default)]
pub struct ImpNote {
    /// An endnote: it becomes a note of the second stream (sources), set
    /// at the foot of the page like the footnotes.
    pub end: bool,
    pub text: String,
    pub spans: Vec<(usize, usize, bool, bool, bool)>,
    pub image: Option<ImpImage>,
    pub table: Option<ImpNoteTable>,
    /// The pictures and tables after the first, to report.
    pub more_pics: usize,
    pub more_tables: usize,
    /// Its pictures as the file refers to them (`image` is the first, once
    /// read from the file).
    raw_pics: Vec<RawPic>,
}

/// A table in a footnote: each row's cells side by side with `table::CELL`
/// between them, with its formatting, and the table's settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImpNoteTable {
    pub rows: Vec<(String, Vec<(usize, usize, bool, bool, bool)>)>,
    pub table: crate::table::TableMeta,
}

/// A table's settings from its first row as read from Word.
fn table_meta_of(rp: &RawPara) -> Option<crate::table::TableMeta> {
    rp.table_start.as_ref().map(|g| {
        let sum: f32 = g.iter().sum();
        let widths = if sum > 0.0 && g.iter().all(|w| *w > 0.0) { g.iter().map(|w| w / sum).collect() } else { Vec::new() };
        crate::table::TableMeta { widths, header: rp.table_header, merges: rp.table_merges.clone(), ..Default::default() }
    })
}

/// The text of `runs` and its bold, italic and underlined stretches.
fn runs_text(runs: &[Run]) -> (String, Vec<(usize, usize, bool, bool, bool)>) {
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut n = 0usize;
    for r in runs {
        let start = n;
        text.push_str(&r.text);
        n += r.text.chars().count();
        if n > start && (r.bold || r.italic || r.underline) {
            spans.push((start, n, r.bold, r.italic, r.underline));
        }
    }
    (text, spans)
}

/// The paragraphs of a footnote as one: each on a line of its own, the
/// spaces at its ends dropped; its first table and pictures apart.
fn note_of(raws: &[RawPara]) -> ImpNote {
    let mut note = ImpNote::default();
    let mut n = 0usize;
    // In the note's first table.
    let mut in_first = false;
    let mut tables = 0usize;
    for rp in raws {
        note.raw_pics.extend(rp.pics.iter().map(|(_, p)| p.clone()));
        if rp.table_row && rp.table_start.is_some() {
            tables += 1;
            in_first = tables == 1;
            if in_first {
                note.table = Some(ImpNoteTable { rows: Vec::new(), table: table_meta_of(rp).unwrap_or_default() });
            }
        }
        if !rp.table_row {
            in_first = false;
        }
        let (text, spans) = runs_text(&rp.runs);
        if rp.table_row && in_first {
            if let Some(t) = note.table.as_mut() {
                t.rows.push((text, spans));
            }
            continue;
        }
        // A row of a later table: its cells side by side, with spaces between them.
        let text = if rp.table_row { text.replace(crate::table::CELL, "  ") } else { text };
        let chars: Vec<char> = text.chars().collect();
        let lead = chars.iter().take_while(|c| c.is_whitespace()).count();
        let keep = chars.len() - chars[lead..].iter().rev().take_while(|c| c.is_whitespace()).count();
        if keep <= lead {
            continue;
        }
        if n > 0 {
            note.text.push(tok_typeset::engine::LINE_BREAK);
            n += 1;
        }
        note.text.extend(&chars[lead..keep]);
        for (s, e, b, i, u) in spans {
            let (s, e) = (s.clamp(lead, keep), e.clamp(lead, keep));
            if e > s {
                note.spans.push((s - lead + n, e - lead + n, b, i, u));
            }
        }
        n += keep - lead;
    }
    note.more_tables = tables.saturating_sub(1);
    note.more_pics = note.raw_pics.len().saturating_sub(1);
    note
}

/// The footnotes of a Word file (`word/footnotes.xml`) by their ids, each
/// read as the body is (its runs, tables and pictures).
fn parse_footnotes(xml: &str) -> HashMap<String, ImpNote> {
    parse_notes(xml, b"w:footnote", false)
}

/// The key of endnote `id` among the notes: apart from the footnotes', which
/// Word numbers from the same ids.
fn endnote_key(id: &str) -> String {
    format!("e{id}")
}

/// The endnotes of a Word file (`word/endnotes.xml`), by `endnote_key`.
fn parse_endnotes(xml: &str) -> HashMap<String, ImpNote> {
    parse_notes(xml, b"w:endnote", true)
        .into_iter()
        .map(|(id, n)| (endnote_key(&id), n))
        .collect()
}

/// The notes (elements `tag`) of a Word notes part, by their ids.
fn parse_notes(xml: &str, tag: &[u8], end: bool) -> HashMap<String, ImpNote> {
    let mut m = HashMap::new();
    let mut r = Reader::from_str(xml);
    // The note being read: its id and where its content starts in `xml`.
    let mut open: Option<(String, usize)> = None;
    loop {
        let before = r.buffer_position() as usize;
        match r.read_event() {
            Ok(Event::Start(e)) if e.name().as_ref() == tag => {
                // Separators and the like are not notes.
                let sep = attr(&e, b"w:type").is_some_and(|t| t != "normal");
                open = if sep { None } else { attr(&e, b"w:id").map(|id| (id, r.buffer_position() as usize)) };
            }
            Ok(Event::End(e)) if e.name().as_ref() == tag => {
                if let Some((id, from)) = open.take() {
                    let inner = &xml[from.min(before)..before];
                    let (raws, _) = parse_document(inner, &HashMap::new(), &mut Vec::new());
                    m.insert(id, ImpNote { end, ..note_of(&raws) });
                }
            }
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
    let mut notes_map = read_entry(&mut z, "word/footnotes.xml").map(|x| parse_footnotes(&x)).unwrap_or_default();
    // Endnotes come to the foot of the page too, as the second stream.
    notes_map.extend(read_entry(&mut z, "word/endnotes.xml").map(|x| parse_endnotes(&x)).unwrap_or_default());

    let mut report = Vec::new();
    let (raws, extras) = parse_document(&doc_xml, &notes_map, &mut report);
    let rels = read_entry(&mut z, "word/_rels/document.xml.rels").map(|x| parse_rels(&x)).unwrap_or_default();
    let mut pics = Pictures::new(extras.text_w_pt.unwrap_or(DEFAULT_TEXT_W));

    // Resolve roles and merge runs.
    let mut custom: Vec<String> = Vec::new();
    let mut paras: Vec<(ImpPara, bool)> = Vec::new();
    let mut looks: Vec<Option<Look>> = Vec::new();
    let mut footnotes = 0usize;
    let mut endnotes = 0usize;
    // Pictures and tables in the footnotes: those after the first in a
    // note are not kept as such; the first tables are.
    let (mut note_pics, mut note_tables, mut kept_tables) = (0usize, 0usize, 0usize);
    let note_rels = read_entry(&mut z, "word/_rels/footnotes.xml.rels").map(|x| parse_rels(&x)).unwrap_or_default();
    let resolved: Vec<(String, String, bool)> = raws.iter().map(|rp| style_role(rp, &styles)).collect();
    // Whether the file marks its headings with styles at all.
    let styled_heads = resolved.iter().zip(&raws).any(|((_, role, _), rp)| role.starts_with('h') && rp.runs.iter().any(|r| !r.text.trim().is_empty()));
    for (mut rp, (name, role, known)) in raws.into_iter().zip(resolved) {
        // A footnote's picture, read from the file.
        for (_, n) in rp.notes.iter_mut() {
            if let Some(raw) = n.raw_pics.first() {
                n.image = pics.take(&mut z, &note_rels, raw);
            }
        }
        // The paragraph's pictures, each in a paragraph of its own: those at
        // its start before it, the rest after it (a paragraph with no text
        // is just its pictures).
        let has_text = rp.runs.iter().any(|r| !r.text.trim().is_empty());
        let (lead, trail): (Vec<_>, Vec<_>) = std::mem::take(&mut rp.pics).into_iter().partition(|(pos, _)| *pos == 0 || !has_text);
        let pic_para = |image: ImpImage| ImpPara { role: "image".into(), text: String::new(), spans: vec![], notes: vec![], style_name: None, head: None, image: Some(image), table: None };
        for (_, raw) in &lead {
            if let Some(image) = pics.take(&mut z, &rels, raw) {
                paras.push((pic_para(image), false));
                looks.push(None);
            }
        }
        let section_break = rp.section_break;
        let text_at = paras.len();
        'text: {
            // A row of a table is running text: never a heading, and not in
            // the styles of its cells.
            let (name, role, known) = if rp.table_row { (String::new(), crate::table::TABLE.to_string(), true) } else { (name, role, known) };
            let table_widths = table_meta_of(&rp);
            looks.push(if rp.table_row { None } else { look_of(&rp, &styles) });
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
            if t.trim().is_empty() && rp.notes.is_empty() && !rp.table_row {
                paras.push((ImpPara { role: "empty".into(), text: String::new(), spans: vec![], notes: vec![], style_name: None, head: None, image: None, table: None }, rp.section_break));
                break 'text;
            }
            let keep = t.chars().count();
            spans.retain(|s| s.0 < keep);
            for s in spans.iter_mut() {
                s.1 = s.1.min(keep);
            }
            footnotes += rp.notes.len();
            endnotes += rp.notes.iter().filter(|(_, n)| n.end).count();
            for (_, n) in &rp.notes {
                note_pics += n.more_pics;
                note_tables += n.more_tables;
                kept_tables += usize::from(n.table.is_some());
            }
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
                ImpPara { role, text: t.to_string(), spans, notes: rp.notes, style_name, head, image: None, table: table_widths },
                rp.section_break,
            ));
        }
        let mut added = false;
        for (_, raw) in &trail {
            if let Some(image) = pics.take(&mut z, &rels, raw) {
                paras.push((pic_para(image), false));
                looks.push(None);
                added = true;
            }
        }
        // A section break after the paragraph comes after its pictures.
        if added && section_break {
            paras[text_at].1 = false;
            paras.last_mut().unwrap().1 = true;
        }
    }
    report.extend(pics.report());
    if kept_tables > 0 {
        let text = if kept_tables == 1 { "טבלה אחת בהערות השוליים יובאה כטבלה".to_string() } else { format!("{kept_tables} טבלאות בהערות השוליים יובאו כטבלאות") };
        report.push(ReportLine { kind: "kept".into(), text });
    }
    if note_tables > 0 {
        let n = if note_tables == 1 { "טבלה נוספת בהערה יובאה".to_string() } else { format!("{note_tables} טבלאות נוספות בהערות יובאו") };
        report.push(ReportLine { kind: "changed".into(), text: format!("{n} כשורות טקסט, כי בהערה יש מקום לטבלה אחת") });
    }
    if note_pics > 0 {
        let n = if note_pics == 1 { "תמונה נוספת בהערה לא יובאה".to_string() } else { format!("{note_pics} תמונות נוספות בהערות לא יובאו") };
        report.push(ReportLine { kind: "dropped".into(), text: format!("{n}, כי בהערה יש מקום לתמונה אחת") });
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
    if footnotes > endnotes {
        report.insert(1, ReportLine { kind: "kept".into(), text: format!("{} הערות שוליים נקראו מהקובץ", footnotes - endnotes) });
    }
    if endnotes > 0 {
        report.insert(1, ReportLine { kind: "kept".into(), text: format!("{endnotes} הערות סיום נקראו מהקובץ, והן יוצאות בתחתית העמוד כזרם הערות שני, מתחת להערות השוליים") });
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
    Ok(Imported { chapters, report, footnotes, words, custom_styles: custom, heads, assets: pics.assets })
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
        .map(|l| ImpPara { role: "body".into(), text: l.to_string(), spans: vec![], notes: vec![], style_name: None, head: None, image: None, table: None })
        .collect();
    let words = paras.iter().map(|p| p.text.split_whitespace().count()).sum();
    Imported {
        chapters: vec![ImpChapter { title: "גוף הספר".into(), kind: "body".into(), paras }],
        report: vec![ReportLine { kind: "dropped".into(), text: "קובץ טקסט: אין בו עיצוב וכותרות, הכל יובא כגוף הטקסט.".into() }],
        footnotes: 0,
        words,
        custom_styles: vec![],
        heads: vec![],
        assets: vec![],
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

/// The width of Word's text block when the file does not say: an A4 page
/// with Word's margins of 2.54 cm, in points.
const DEFAULT_TEXT_W: f32 = 451.3;

/// The relationships of the document by id: the file each points to, and
/// whether it is outside the document (a link).
fn parse_rels(xml: &str) -> HashMap<String, (String, bool)> {
    let mut m = HashMap::new();
    let mut r = Reader::from_str(xml);
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if e.name().as_ref() == b"Relationship" => {
                if let (Some(id), Some(target)) = (attr(&e, b"Id"), attr(&e, b"Target")) {
                    let external = attr(&e, b"TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("external"));
                    m.insert(id, (target, external));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    m
}

/// The path in the package of a target of `word/document.xml`'s
/// relationships ("media/image1.png" is "word/media/image1.png").
fn package_path(target: &str) -> String {
    let full = match target.strip_prefix('/') {
        Some(abs) => abs.to_string(),
        None => format!("word/{target}"),
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in full.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn read_bytes(z: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<Vec<u8>> {
    let mut f = z.by_name(name).ok()?;
    if f.size() > 200 * 1024 * 1024 {
        return None;
    }
    let mut v = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut v).ok()?;
    Some(v)
}

/// The name a picture is kept under in the book: from its bytes, so the same
/// picture is stored once (as when it is added in the editor).
pub fn picture_asset(bytes: &[u8]) -> String {
    let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "png" } else { "jpg" };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for c in bytes {
        hash ^= u64::from(*c);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("images/{hash:016x}.{ext}")
}

/// A picture as the PDF can take it, with its size in pixels: PNG and JPEG
/// as they are, other kinds the image library reads (GIF, BMP, TIFF) as PNG.
/// None for one that cannot be read (Word's own drawing formats, EMF and WMF).
pub fn printable_picture(bytes: Vec<u8>) -> Option<(Vec<u8>, u32, u32)> {
    if let Ok(d) = tok_pdf::decode_image(&bytes) {
        return Some((bytes, d.width, d.height));
    }
    let img = image::load_from_memory(&bytes).ok()?;
    let mut png = Vec::new();
    img.to_rgba8().write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    let d = tok_pdf::decode_image(&png).ok()?;
    Some((png, d.width, d.height))
}

/// The pictures of one Word file as they are brought in, and what could not
/// be.
struct Pictures {
    text_w: f32,
    /// Each relationship read so far: the picture, or None when it could not
    /// be brought.
    by_rid: HashMap<String, Option<(String, u32, u32)>>,
    assets: Vec<(String, Vec<u8>)>,
    count: usize,
    linked: usize,
    /// Pictures that could not be read, by the kind of file ("EMF").
    unread: Vec<(String, usize)>,
}

impl Pictures {
    fn new(text_w: f32) -> Self {
        Self { text_w, by_rid: HashMap::new(), assets: Vec::new(), count: 0, linked: 0, unread: Vec::new() }
    }

    /// The picture a drawing shows, or None (counted for the report) when it
    /// links to a file outside the document or is of a kind that cannot be
    /// printed.
    fn take(&mut self, z: &mut zip::ZipArchive<std::fs::File>, rels: &HashMap<String, (String, bool)>, raw: &RawPic) -> Option<ImpImage> {
        let Some((target, external)) = rels.get(&raw.rid) else {
            self.note_unread("");
            return None;
        };
        if raw.linked || *external {
            self.linked += 1;
            return None;
        }
        if !self.by_rid.contains_key(&raw.rid) {
            let path = package_path(target);
            let got = read_bytes(z, &path).and_then(printable_picture).map(|(bytes, w, h)| {
                let asset = picture_asset(&bytes);
                if !self.assets.iter().any(|(a, _)| *a == asset) {
                    self.assets.push((asset.clone(), bytes));
                }
                (asset, w, h)
            });
            if got.is_none() {
                let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_uppercase()).unwrap_or_default();
                self.note_unread(&ext);
            }
            self.by_rid.insert(raw.rid.clone(), got);
        } else if self.by_rid[&raw.rid].is_none() {
            let ext = package_path(target).rsplit_once('.').map(|(_, e)| e.to_ascii_uppercase()).unwrap_or_default();
            self.note_unread(&ext);
        }
        let (asset, w_px, h_px) = self.by_rid[&raw.rid].clone()?;
        self.count += 1;
        // Its width in Word, as a part of Word's text block; a picture with
        // no size of its own fills the width.
        let frac = if raw.w_pt > 0.0 { (raw.w_pt / self.text_w).clamp(0.05, 1.0) } else { 1.0 };
        Some(ImpImage { asset, w_px, h_px, frac })
    }

    fn note_unread(&mut self, ext: &str) {
        match self.unread.iter_mut().find(|(e, _)| e == ext) {
            Some(x) => x.1 += 1,
            None => self.unread.push((ext.to_string(), 1)),
        }
    }

    fn report(&self) -> Vec<ReportLine> {
        let mut out = Vec::new();
        if self.count > 0 {
            let text = if self.count == 1 { "תמונה אחת יובאה במקומה בטקסט".to_string() } else { format!("{} תמונות יובאו, כל אחת במקומה בטקסט", self.count) };
            out.push(ReportLine { kind: "kept".into(), text });
        }
        for (ext, n) in &self.unread {
            let kind = if ext.is_empty() { String::new() } else { format!(" (קובץ {ext})") };
            let text = if *n == 1 {
                format!("תמונה אחת{kind} לא יובאה, כי התוכנה לא קוראת את סוג הקובץ. אפשר לשמור אותה מ-Word כ-PNG ולהוסיף בעורך")
            } else {
                format!("{n} תמונות{kind} לא יובאו, כי התוכנה לא קוראת את סוג הקובץ. אפשר לשמור אותן מ-Word כ-PNG ולהוסיף בעורך")
            };
            out.push(ReportLine { kind: "dropped".into(), text });
        }
        if self.linked > 0 {
            let text = if self.linked == 1 {
                "תמונה אחת מקושרת לקובץ חיצוני ואינה שמורה בתוך קובץ ה-Word, ולכן לא יובאה".to_string()
            } else {
                format!("{} תמונות מקושרות לקובץ חיצוני ואינן שמורות בתוך קובץ ה-Word, ולכן לא יובאו", self.linked)
            };
            out.push(ReportLine { kind: "dropped".into(), text });
        }
        out
    }
}

/// A length of Word's in twentieths of a point (twips), in points.
fn twips(e: &quick_xml::events::BytesStart, key: &[u8]) -> Option<f32> {
    attr(e, key).and_then(|v| v.parse::<f32>().ok()).map(|v| v / 20.0)
}

/// A length of a drawing in EMU (914,400 to the inch), in points.
fn emu(e: &quick_xml::events::BytesStart, key: &[u8]) -> Option<f32> {
    attr(e, key).and_then(|v| v.parse::<f64>().ok()).map(|v| (v / 12_700.0) as f32)
}

/// The width and height of an old (VML) picture, from its shape's style:
/// "width:120pt;height:80.5pt" (or in, cm, mm, px).
fn vml_size(style: &str) -> (f32, f32) {
    let len = |v: &str| -> f32 {
        let v = v.trim();
        let (num, unit) = v.split_at(v.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(v.len()));
        let n: f32 = num.trim().parse().unwrap_or(0.0);
        match unit.trim() {
            "in" => n * 72.0,
            "cm" => n * 72.0 / 2.54,
            "mm" => n * 72.0 / 25.4,
            "px" => n * 0.75,
            _ => n,
        }
    };
    let (mut w, mut h) = (0.0, 0.0);
    for part in style.split(';') {
        if let Some((k, v)) = part.split_once(':') {
            match k.trim() {
                "width" => w = len(v),
                "height" => h = len(v),
                _ => {}
            }
        }
    }
    (w, h)
}

fn parse_document(xml: &str, notes: &HashMap<String, ImpNote>, report: &mut Vec<ReportLine>) -> (Vec<RawPara>, DocExtras) {
    let mut out: Vec<RawPara> = Vec::new();
    let mut ex = DocExtras::default();
    let mut r = Reader::from_str(xml);
    let mut cur: Option<RawPara> = None;
    let (mut in_ppr, mut in_rpr, mut in_t) = (false, false, false);
    let mut run = Run::default();
    // A drawing (`w:drawing`) or an old picture (`w:pict`, `w:object`) being
    // read: the picture in it, and whether it is a text box.
    let mut drawing: Option<(RawPic, bool)> = None;
    let mut drawing_depth = 0usize;
    // Word writes some drawings twice: as it shows them (`mc:Choice`) and for
    // older programs (`mc:Fallback`). Only the first is read.
    let mut fallback = 0usize;
    // The page and margins of the body's section (the last `w:sectPr`, not in
    // a paragraph), for the width of the text block.
    let mut in_body_sect = false;
    let (mut page_w, mut margins) = (None::<f32>, (None::<f32>, None::<f32>));
    // A table: each row of the outermost one becomes one paragraph, its
    // cells' text side by side. A table inside a cell is part of that cell.
    let mut tbl_depth = 0usize;
    let mut row: Option<RawPara> = None;
    let mut cell_has_text = false;
    // The cells of the row so far, the columns the current cell takes
    // (`w:gridSpan`), the widths of the table's columns, and whether the next
    // row is its first.
    let mut cells_in_row = 0usize;
    let mut cell_span = 1usize;
    let mut grid: Vec<f32> = Vec::new();
    let mut first_row = false;
    // The merged cells of the table: the row so far, the column the current
    // cell starts at, its `w:vMerge` (Some(true) where a merge down starts,
    // Some(false) where it goes on), the merge going down in each column,
    // and where its first row is in `out`.
    let mut merges: Vec<crate::table::Merge> = Vec::new();
    let (mut row_at, mut grid_col, mut cell_col) = (0usize, 0usize, 0usize);
    let mut cell_vmerge: Option<bool> = None;
    let mut down: HashMap<usize, usize> = HashMap::new();
    let mut table_at = 0usize;
    // Where the text of the current paragraph has got to, in letters.
    let at = |c: &Option<RawPara>, run: &Run| -> usize {
        c.as_ref().map_or(0, |c| c.runs.iter().map(|r| r.text.chars().count()).sum::<usize>()) + run.text.chars().count()
    };
    loop {
        let ev = r.read_event();
        if fallback > 0 {
            match &ev {
                Ok(Event::Start(e)) if e.name().as_ref() == b"mc:Fallback" => fallback += 1,
                Ok(Event::End(e)) if e.name().as_ref() == b"mc:Fallback" => fallback -= 1,
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
            continue;
        }
        match ev {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let is_empty = matches!(ev, Ok(Event::Empty(_)));
                if drawing.is_some() && !is_empty && e.name().as_ref() != b"mc:Fallback" {
                    drawing_depth += 1;
                }
                match e.name().as_ref() {
                    b"mc:Fallback" if !is_empty => fallback = 1,
                    b"w:drawing" | b"w:pict" | b"w:object" if !is_empty && drawing.is_none() => {
                        drawing = Some((RawPic::default(), false));
                        drawing_depth = 1;
                    }
                    // The size Word shows a drawing in (not `a:ext`, the size
                    // inside its own frame).
                    b"wp:extent" => {
                        if let Some((p, _)) = drawing.as_mut() {
                            p.w_pt = emu(e, b"cx").unwrap_or(0.0);
                            p.h_pt = emu(e, b"cy").unwrap_or(0.0);
                        }
                    }
                    b"a:blip" => {
                        if let Some((p, _)) = drawing.as_mut() {
                            if let Some(id) = attr(e, b"r:embed").filter(|v| !v.is_empty()) {
                                p.rid = id;
                            } else if let Some(id) = attr(e, b"r:link").filter(|v| !v.is_empty()) {
                                p.rid = id;
                                p.linked = true;
                            }
                        }
                    }
                    b"v:shape" => {
                        if let (Some((p, _)), Some(st)) = (drawing.as_mut(), attr(e, b"style")) {
                            let (w, h) = vml_size(&st);
                            p.w_pt = w;
                            p.h_pt = h;
                        }
                    }
                    b"v:imagedata" => {
                        if let Some((p, _)) = drawing.as_mut() {
                            if let Some(id) = attr(e, b"r:id").filter(|v| !v.is_empty()) {
                                p.rid = id;
                            }
                        }
                    }
                    b"wps:txbx" | b"w:txbxContent" | b"v:textbox" => {
                        if let Some((_, tb)) = drawing.as_mut() {
                            *tb = true;
                        }
                    }
                    b"w:p" => {
                        cur = Some(RawPara::default());
                        if is_empty {
                            let c = cur.take().unwrap();
                            // An empty paragraph of a cell adds nothing to its row.
                            if !(tbl_depth > 0 && row.is_some()) {
                                out.push(c);
                            }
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
                    b"w:sectPr" if !is_empty => in_body_sect = true,
                    b"w:pgSz" if in_body_sect => page_w = twips(e, b"w:w"),
                    b"w:pgMar" if in_body_sect => {
                        margins = (
                            twips(e, b"w:left").or_else(|| twips(e, b"w:start")),
                            twips(e, b"w:right").or_else(|| twips(e, b"w:end")),
                        );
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
                    b"w:footnoteReference" | b"w:endnoteReference" => {
                        let end = e.name().as_ref() == b"w:endnoteReference";
                        if let Some(id) = attr(e, b"w:id").map(|id| if end { endnote_key(&id) } else { id }) {
                            let pos = at(&cur, &run);
                            if let (Some(c), Some(t)) = (cur.as_mut(), notes.get(&id)) {
                                c.notes.push((pos, t.clone()));
                            }
                        }
                    }
                    b"w:tbl" if !is_empty => {
                        if tbl_depth == 0 {
                            ex.tables += 1;
                            grid.clear();
                            first_row = true;
                            merges.clear();
                            down.clear();
                            row_at = 0;
                            table_at = out.len();
                        }
                        tbl_depth += 1;
                    }
                    b"w:gridCol" if tbl_depth == 1 => grid.push(attr(e, b"w:w").and_then(|v| v.parse().ok()).unwrap_or(0.0)),
                    b"w:tr" if !is_empty && tbl_depth == 1 => {
                        row = Some(RawPara { table_row: true, table_start: std::mem::take(&mut first_row).then(|| grid.clone()), ..Default::default() });
                        cells_in_row = 0;
                        grid_col = 0;
                    }
                    b"w:tc" if tbl_depth == 1 => {
                        if let Some(rw) = row.as_mut() {
                            if cells_in_row > 0 {
                                rw.runs.push(Run { text: crate::table::CELL.to_string(), ..Default::default() });
                            }
                        }
                        cells_in_row += 1;
                        cell_has_text = false;
                        cell_span = 1;
                        cell_vmerge = None;
                        cell_col = grid_col;
                    }
                    b"w:tblHeader" if tbl_depth == 1 => {
                        if let Some(rw) = row.as_mut().filter(|r| r.table_start.is_some()) {
                            rw.table_header = attr(e, b"w:val").is_none_or(|v| v != "0" && v != "false");
                        }
                    }
                    b"w:vMerge" if tbl_depth == 1 => cell_vmerge = Some(attr(e, b"w:val").as_deref() == Some("restart")),
                    b"w:gridSpan" if tbl_depth == 1 => cell_span = attr(e, b"w:val").and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, 63),
                    _ => {}
                }
            }
            Ok(Event::Text(t)) if in_t => {
                if let Ok(s) = t.unescape() {
                    run.text.push_str(&s);
                }
            }
            Ok(Event::End(e)) => {
                if drawing.is_some() {
                    drawing_depth = drawing_depth.saturating_sub(1);
                    if drawing_depth == 0 {
                        let (pic, text_box) = drawing.take().unwrap();
                        if !pic.rid.is_empty() {
                            let pos = at(&cur, &run);
                            if let Some(c) = cur.as_mut() {
                                c.pics.push((pos, pic));
                            }
                        } else if !text_box && e.name().as_ref() != b"w:object" {
                            ex.shapes += 1;
                        }
                        continue;
                    }
                }
                match e.name().as_ref() {
                    b"w:t" => in_t = false,
                    b"w:pPr" => in_ppr = false,
                    b"w:rPr" => in_rpr = false,
                    b"w:sectPr" => in_body_sect = false,
                    b"w:r" => {
                        if let Some(c) = cur.as_mut() {
                            if !run.text.is_empty() {
                                run.settle();
                                c.runs.push(std::mem::take(&mut run));
                            }
                        }
                    }
                    b"w:p" => {
                        if let Some(mut c) = cur.take() {
                            match row.as_mut() {
                                Some(rw) if tbl_depth > 0 => {
                                    let has = c.runs.iter().any(|r| !r.text.trim().is_empty()) || !c.pics.is_empty() || !c.notes.is_empty();
                                    if has {
                                        rw.append_cell_para(c, cell_has_text);
                                        cell_has_text = true;
                                    }
                                }
                                _ => {
                                    c.bold_all = !c.runs.is_empty() && c.runs.iter().all(|r| r.bold || r.text.trim().is_empty());
                                    out.push(c);
                                }
                            }
                        }
                    }
                    // A cell over several columns: the ones it covers stay empty.
                    b"w:tc" if tbl_depth == 1 => {
                        let span = crate::table::Merge { row: row_at, col: cell_col, rows: 1, cols: cell_span };
                        match cell_vmerge {
                            // Goes on down from the cell above in its column.
                            Some(false) if down.get(&cell_col).is_some_and(|&m| merges[m].row + merges[m].rows == row_at) => {
                                merges[down[&cell_col]].rows += 1;
                            }
                            Some(true) => {
                                down.insert(cell_col, merges.len());
                                merges.push(span);
                            }
                            _ => {
                                down.remove(&cell_col);
                                if cell_span > 1 {
                                    merges.push(span);
                                }
                            }
                        }
                        grid_col += cell_span;
                        if let Some(rw) = row.as_mut() {
                            for _ in 1..cell_span {
                                rw.runs.push(Run { text: crate::table::CELL.to_string(), ..Default::default() });
                            }
                        }
                    }
                    b"w:tr" if tbl_depth == 1 => {
                        if let Some(rw) = row.take() {
                            out.push(rw);
                            row_at += 1;
                        }
                    }
                    b"w:tbl" => {
                        tbl_depth = tbl_depth.saturating_sub(1);
                        if tbl_depth == 0 {
                            // The table's merges go with its first row.
                            if let Some(rw) = out.get_mut(table_at).filter(|r| r.table_start.is_some()) {
                                rw.table_merges = std::mem::take(&mut merges).into_iter().filter(|m| m.rows * m.cols > 1).collect();
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    if let (Some(w), (Some(l), Some(r))) = (page_w, margins) {
        ex.text_w_pt = Some(w - l - r).filter(|w| *w > 36.0);
    }
    if ex.tables > 0 {
        let text = if ex.tables == 1 { "טבלה אחת יובאה כטבלה".to_string() } else { format!("{} טבלאות יובאו כטבלאות", ex.tables) };
        report.push(ReportLine { kind: "kept".into(), text });
    }
    if ex.shapes > 0 {
        let text = if ex.shapes == 1 {
            "ציור אחד של Word (תרשים או צורה) לא יובא. אפשר לשמור אותו כתמונה ולהוסיף בעורך".to_string()
        } else {
            format!("{} ציורים של Word (תרשימים, צורות) לא יובאו. אפשר לשמור אותם כתמונה ולהוסיף בעורך", ex.shapes)
        };
        report.push(ReportLine { kind: "dropped".into(), text });
    }
    (out, ex)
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

/// Bold, italic and underlined stretches (start, end, bold, italic,
/// underline) as the spans of a paragraph of `n` letters.
fn text_spans(spans: &[(usize, usize, bool, bool, bool)], n: usize) -> Vec<TextSpan> {
    let spans: Vec<TextSpan> = spans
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
    normalize_spans(spans, n)
}

/// A picture brought from Word, its width the part of the text block it
/// took in Word; at the right, as in a footnote.
fn picture_of(img: &ImpImage, content_w: f32) -> tok_core::model::ImageAttachment {
    let w = (img.frac * content_w).max(1.0);
    let ratio = if img.w_px > 0 { img.h_px as f32 / img.w_px as f32 } else { 1.0 };
    tok_core::model::ImageAttachment {
        asset_path: img.asset.clone(),
        width_pt: w,
        height_pt: (w * ratio).max(1.0),
        intrinsic_width_px: img.w_px,
        intrinsic_height_px: img.h_px,
        alignment: tok_core::styles::TextAlignment::Right,
        caption: None,
        page_fill: Default::default(),
        stretch: false,
        parts_pt: Vec::new(),
    }
}

/// One imported paragraph as a paragraph of the book, at `idx`. Its Word
/// footnotes become real footnotes: their paragraphs go to `notes_acc`
/// (indexed after `notes_prev`), their references into the text.
fn make_para(
    p: &ImpPara,
    style: &str,
    idx: FractionalIndex,
    content_w: f32,
    notes_prev: &mut Option<FractionalIndex>,
    notes_acc: &mut Vec<ParagraphNode>,
    note_tables: &mut Vec<(String, crate::notebox::NoteTable)>,
) -> ParagraphNode {
    if let Some(img) = &p.image {
        // As a picture added in the editor: centered.
        let mut pic = picture_of(img, content_w);
        pic.alignment = tok_core::styles::TextAlignment::Center;
        return ParagraphNode::new(idx, "body", "").with_image(pic);
    }
    let mut node = ParagraphNode::new(idx, style, &p.text);
    node.heading_level = heading_level_of_style(style);
    node.spans = text_spans(&p.spans, node.text.chars().count());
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
                let note = &notes[next_note].1;
                let style = if note.end { crate::design::NOTE2 } else { "note" };
                let mut np = ParagraphNode::new(nidx, style, &note.text);
                np.spans = text_spans(&note.spans, np.text.chars().count());
                np.image = note.image.as_ref().map(|img| picture_of(img, content_w));
                if let Some(t) = &note.table {
                    let rows = t
                        .rows
                        .iter()
                        .map(|(text, spans)| {
                            let mut row = ParagraphNode::new(np.index.clone(), crate::table::TABLE, text);
                            row.spans = text_spans(spans, row.text.chars().count());
                            crate::notebox::NoteRow { text: row.text, spans: row.spans }
                        })
                        .collect();
                    note_tables.push((np.id.to_string(), crate::notebox::NoteTable { rows, table: t.table.clone() }));
                }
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
    let content_w = meta.design.content_width_pt();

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
        let mut note_tables = Vec::new();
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
            let node = make_para(p, &style, idx, content_w, &mut notes_prev, &mut notes_acc, &mut note_tables);
            if let Some(w) = &p.table {
                meta.tables.insert(node.id.to_string(), w.clone());
            }
            flow.paragraphs.push(node);
        }
        meta.note_tables.extend(note_tables);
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
    let mut all = Imported { chapters: Vec::new(), report: Vec::new(), footnotes: 0, words: 0, custom_styles: Vec::new(), heads: Vec::new(), assets: Vec::new() };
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
        for (a, bytes) in imp.assets {
            if !all.assets.iter().any(|(x, _)| *x == a) {
                all.assets.push((a, bytes));
            }
        }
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
    let n_pics = all.chapters.iter().flat_map(|c| c.paras.iter()).filter(|p| p.image.is_some()).count();
    if n_pics > 0 {
        let text = if n_pics == 1 { "תמונה אחת יובאה במקומה בטקסט".to_string() } else { format!("{n_pics} תמונות יובאו, כל אחת במקומה בטקסט") };
        all.report.push(ReportLine { kind: "kept".into(), text });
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
    let content_w = meta.design.content_width_pt();
    let mut notes_prev: Option<FractionalIndex> = root
        .sections
        .iter()
        .find(|s| s.id.to_string() == part_id)
        .and_then(|s| s.flows.iter().find(|f| f.flow_type == FlowType::Footnote))
        .and_then(|f| f.paragraphs.last().map(|p| p.index.clone()));
    let mut notes_acc: Vec<ParagraphNode> = Vec::new();
    let mut note_tables = Vec::new();
    let nodes: Vec<ParagraphNode> = paras
        .iter()
        .map(|p| {
            let node = make_para(p, &style_of(p, &head_ids), FractionalIndex::initial(), content_w, &mut notes_prev, &mut notes_acc, &mut note_tables);
            if let Some(w) = &p.table {
                meta.tables.insert(node.id.to_string(), w.clone());
            }
            node
        })
        .collect();
    meta.note_tables.extend(note_tables);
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
        let (p, _) = parse_document(xml, &HashMap::new(), &mut report);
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
        let (raws, _) = parse_document(xml, &HashMap::new(), &mut report);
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

    /// A picture as Word writes it: inline, `cx`/`cy` in EMU.
    fn inline_pic(rid: &str, w_pt: f32, h_pt: f32) -> String {
        let (cx, cy) = ((w_pt * 12_700.0) as i64, (h_pt * 12_700.0) as i64);
        format!(
            r#"<w:r><w:drawing><wp:inline><wp:extent cx="{cx}" cy="{cy}"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="{rid}"/></pic:blipFill><pic:spPr><a:xfrm><a:ext cx="1" cy="1"/></a:xfrm></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
        )
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb([200, 120, 40]));
        let mut v = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Png).unwrap();
        v
    }

    /// A Word file with pictures of every kind the import meets. Its page is
    /// 600pt wide with margins of 75pt: a text block of 450pt.
    fn pictures_docx() -> std::path::PathBuf {
        let mut gif = Vec::new();
        image::RgbImage::from_pixel(30, 10, image::Rgb([0, 0, 0])).write_to(&mut std::io::Cursor::new(&mut gif), image::ImageFormat::Gif).unwrap();
        let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/>
<Relationship Id="rId6" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image2.emf"/>
<Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="file:///C:/pics/far.png" TargetMode="External"/>
<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="/word/media/image3.gif"/>
<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image4.png"/>
</Relationships>"#;
        let t = |s: &str| format!("<w:r><w:t>{s}</w:t></w:r>");
        let mut body = String::new();
        body += &format!("<w:p>{}</w:p>", t("פתיחה"));
        // A picture alone in its paragraph, half the text block wide.
        body += &format!(r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr>{}</w:p>"#, inline_pic("rId5", 225.0, 112.5));
        // Text and a picture after it; the same picture again, stored once.
        body += &format!("<w:p>{}{}</w:p>", t("לפני התמונה"), inline_pic("rId5", 450.0, 225.0));
        // A picture at the start of a paragraph with text.
        body += &format!("<w:p>{}{}</w:p>", inline_pic("rId9", 900.0, 90.0), t("אחרי התמונה"));
        // Word's two copies of one drawing: only the first is read.
        body += &format!(
            r#"<w:p><w:r><mc:AlternateContent><mc:Choice Requires="wps">{}</mc:Choice><mc:Fallback><w:pict><v:shape style="width:100pt;height:50pt"><v:imagedata r:id="rId5"/></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"#,
            inline_pic("rId8", 90.0, 30.0).trim_start_matches("<w:r>").trim_end_matches("</w:r>")
        );
        // An old (VML) picture, its size in the shape's style.
        body += r#"<w:p><w:r><w:pict><v:shape style="width:2in;height:1in"><v:imagedata r:id="rId9"/></v:shape></w:pict></w:r></w:p>"#;
        // What cannot come: an EMF, a linked picture, a chart.
        body += &format!("<w:p>{}</w:p>", inline_pic("rId6", 100.0, 100.0));
        body += r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="100" cy="100"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:link="rId7"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
        body += r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="100" cy="100"/><a:graphic><a:graphicData><c:chart r:id="rId99"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
        // A text box: its text comes in, and it is not a lost drawing.
        body += r#"<w:p><w:r><w:drawing><wp:anchor><wp:extent cx="100" cy="100"/><a:graphic><a:graphicData><wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>בתוך תיבה</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p>"#;
        body += &format!("<w:p>{}</w:p>", t("סוף"));
        body += r#"<w:sectPr><w:pgSz w:w="12000" w:h="16000"/><w:pgMar w:top="1440" w:right="1500" w:bottom="1440" w:left="1500"/></w:sectPr>"#;
        let doc = format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="w" xmlns:wp="wp" xmlns:a="a" xmlns:pic="pic" xmlns:r="r" xmlns:mc="mc" xmlns:v="v" xmlns:wps="wps" xmlns:c="c"><w:body>{body}</w:body></w:document>"#);
        let dir = std::env::temp_dir().join(format!("keter-docx-pics-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pics.docx");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (name, bytes) in [
            ("word/document.xml", doc.into_bytes()),
            ("word/_rels/document.xml.rels", rels.as_bytes().to_vec()),
            ("word/media/image1.png", png(40, 20)),
            ("word/media/image2.emf", b"\x01\x00\x00\x00 not a picture we read".to_vec()),
            ("word/media/image3.gif", gif),
            ("word/media/image4.png", png(100, 10)),
        ] {
            z.start_file(name, o).unwrap();
            z.write_all(&bytes).unwrap();
        }
        z.finish().unwrap();
        path
    }

    #[test]
    fn pictures_come_in_where_they_stand_in_the_text() {
        let imp = import(&pictures_docx(), None).unwrap();
        let paras: Vec<&ImpPara> = imp.chapters.iter().flat_map(|c| c.paras.iter()).collect();
        let shape: Vec<String> = paras
            .iter()
            .map(|p| match &p.image {
                Some(i) => format!("[{}x{} {:.2}]", i.w_px, i.h_px, i.frac),
                None => p.text.clone(),
            })
            .collect();
        assert_eq!(
            shape,
            [
                "פתיחה",
                "[40x20 0.50]",
                "לפני התמונה",
                "[40x20 1.00]",
                "[100x10 1.00]",
                "אחרי התמונה",
                "[30x10 0.20]",
                "[100x10 0.32]",
                "בתוך תיבה",
                "סוף",
            ],
            "each picture in its place, its width a part of Word's text block (450pt)"
        );
        assert!(paras.iter().filter(|p| p.image.is_some()).all(|p| p.role == "image"));
        // One file for the picture used twice; the GIF made a PNG.
        assert_eq!(imp.assets.len(), 3);
        assert!(imp.assets.iter().all(|(a, b)| tok_pdf::decode_image(b).is_ok() && a.ends_with(".png")));
        let report: Vec<String> = imp.report.iter().map(|r| format!("{}: {}", r.kind, r.text)).collect();
        assert!(report.iter().any(|r| r.starts_with("kept: 5 תמונות יובאו")), "{report:?}");
        assert!(report.iter().any(|r| r.starts_with("dropped: תמונה אחת (קובץ EMF) לא יובאה")), "{report:?}");
        assert!(report.iter().any(|r| r.starts_with("dropped: תמונה אחת מקושרת")), "{report:?}");
        assert!(report.iter().any(|r| r.starts_with("dropped: ציור אחד של Word")), "the chart, and not the text box: {report:?}");
    }

    #[test]
    fn imported_pictures_are_in_the_book_and_on_its_pages() {
        let imp = import(&pictures_docx(), None).unwrap();
        let mut b = new_book_from(Some(imp));
        let body = b.root.sections.iter().find(|s| s.main_flow().is_some_and(|f| f.paragraphs.iter().any(|p| p.image.is_some()))).expect("pictures in the body");
        let pics: Vec<&ParagraphNode> = body.main_flow().unwrap().paragraphs.iter().filter(|p| p.image.is_some()).collect();
        assert_eq!(pics.len(), 5);
        let assets: Vec<String> = b.pkg.image_assets().iter().map(|(a, _)| a.to_string()).collect();
        for p in &pics {
            assert!(assets.contains(&p.image.as_ref().unwrap().asset_path), "the picture's file is in the book");
        }
        // Half of Word's text block is half of the book's.
        let cw = b.meta.design.content_width_pt();
        let first = pics[0].image.as_ref().unwrap();
        assert!((first.width_pt - cw * 0.5).abs() < 0.5, "{} of {cw}", first.width_pt);
        assert!((first.height_pt - first.width_pt * 0.5).abs() < 0.5, "in proportion");
        let lay = b.relayout_now();
        let placed: usize = lay.pages.iter().map(|p| p.images.len()).sum();
        assert_eq!(placed, 5, "every picture is drawn");
        assert_no_text_over_pictures(&lay);
    }


    /// A book in two columns: text, a picture as wide as it can be, more text.
    /// `span`: the picture is spread over both columns.
    fn two_column_picture(span: bool) -> (crate::book::Book, tok_core::id::NodeId) {
        let mut b = new_book_from(None);
        b.meta.design.columns = 2;
        let bytes = png(200, 100);
        let asset = picture_asset(&bytes);
        b.pkg.add_image_asset(&asset, bytes);
        let cw = b.meta.design.content_width_pt();
        let sec = b.root.sections.iter_mut().find(|s| s.name == "גוף הספר").unwrap();
        let flow = sec.main_flow_mut().unwrap();
        flow.paragraphs.clear();
        let line = "שורה של טקסט רגיל בגוף הספר שממלאת את הטור עד סופו ועוד קצת. ".repeat(3);
        let mut texts: Vec<ParagraphNode> = (0..8).map(|_| ParagraphNode::new(FractionalIndex::initial(), "body", &line)).collect();
        let mut pic = ParagraphNode::new(FractionalIndex::initial(), "body", "").with_image(tok_core::model::ImageAttachment {
            asset_path: asset,
            width_pt: cw,
            height_pt: cw / 2.0,
            intrinsic_width_px: 200,
            intrinsic_height_px: 100,
            alignment: tok_core::styles::TextAlignment::Center,
            caption: None,
            page_fill: Default::default(),
            stretch: false,
            parts_pt: Vec::new(),
        });
        if span {
            pic.style_patches.push(tok_core::styles::StylePatch { column_span: Some(tok_core::styles::ColumnSpanMode::SpanAllColumns), ..Default::default() });
        }
        let id = pic.id;
        let after = texts.split_off(4);
        flow.paragraphs.extend(texts);
        flow.paragraphs.push(pic);
        flow.paragraphs.extend(after);
        reindex(&mut flow.paragraphs);
        b.meta.design.apply(&mut b.root);
        (b, id)
    }

    #[test]
    fn a_picture_in_two_columns_is_as_wide_as_its_column() {
        let (mut b, id) = two_column_picture(false);
        let cw = b.meta.design.content_width_pt();
        let gutter = crate::design::mm_to_pt(b.meta.design.gutter_mm);
        let col_w = (cw - gutter) / 2.0;
        let lay = b.relayout_now();
        let img = lay.pages.iter().flat_map(|p| p.images.iter()).find(|i| i.paragraph_id == Some(id)).expect("placed");
        assert!((img.rect.width - col_w).abs() < 1.0, "{} in a column of {col_w}", img.rect.width);
        assert!((img.rect.height - col_w / 2.0).abs() < 1.0, "in proportion");
    }

    #[test]
    fn a_picture_spread_over_the_columns_takes_the_whole_width_between_them() {
        let (mut b, id) = two_column_picture(true);
        let cw = b.meta.design.content_width_pt();
        let lay = b.relayout_now();
        let (pi, page) = lay.pages.iter().enumerate().find(|(_, p)| p.images.iter().any(|i| i.paragraph_id == Some(id))).expect("placed");
        let img = page.images.iter().find(|i| i.paragraph_id == Some(id)).unwrap();
        assert!((img.rect.width - cw).abs() < 1.0, "{} of {cw}", img.rect.width);
        // Two columns of text above it and two below, on its own page.
        let lines: Vec<(f32, f32)> = page
            .frames
            .iter()
            .filter(|f| f.flow_id == "main")
            .flat_map(|f| f.lines.iter().filter(|l| !l.text.is_empty()).map(move |l| (f.rect.x, f.rect.y + l.baseline_y)))
            .collect();
        let top = img.rect.y;
        let bottom = img.rect.y + img.rect.height;
        let xs = |above: bool| {
            let mut v: Vec<i32> = lines.iter().filter(|(_, y)| if above { *y < top } else { *y > bottom }).map(|(x, _)| *x as i32).collect();
            v.sort();
            v.dedup();
            v
        };
        assert_eq!(xs(true).len(), 2, "page {pi}: two columns above the picture: {lines:?} / {top}");
        assert_eq!(xs(false).len(), 2, "page {pi}: two columns below the picture: {lines:?} / {bottom}");
        assert!(lines.iter().all(|(_, y)| *y < top || *y > bottom), "no text over the picture");
    }


    /// No line of text is drawn over a picture.
    fn assert_no_text_over_pictures(lay: &crate::layout::Layout) {
        for (pi, page) in lay.pages.iter().enumerate() {
            for f in &page.frames {
                for l in f.lines.iter().filter(|l| !l.text.trim().is_empty()) {
                    let (top, bottom) = (f.rect.y + l.baseline_y - l.height * 0.8, f.rect.y + l.baseline_y);
                    for im in &page.images {
                        let across = f.rect.x < im.rect.x + im.rect.width && im.rect.x < f.rect.x + f.rect.width;
                        let over = top < im.rect.y + im.rect.height - 0.5 && im.rect.y + 0.5 < bottom;
                        assert!(!(across && over), "page {pi}: \"{}\" over a picture at {:?}", l.text, im.rect);
                    }
                }
            }
        }
    }

    /// When the columns of a page are evened out, a picture in a column moves
    /// down with the lines around it.
    #[test]
    fn evening_out_the_columns_moves_their_pictures_too() {
        let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="x"><Relationship Id="rId1" Target="media/a.png"/><Relationship Id="rId2" Target="media/b.png"/></Relationships>"#;
        let t = "זהו טקסט לדוגמה בגוף הספר, כדי לראות איך התמונות נכנסות במקומן בין הפסקאות. ";
        let p = |s: String| format!("<w:p><w:r><w:t>{s}</w:t></w:r></w:p>");
        let mut body = String::new();
        body += r#"<w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:r><w:t>פרק</w:t></w:r></w:p>"#;
        body += &p(t.repeat(3));
        body += &format!("<w:p>{}</w:p>", inline_pic("rId1", 113.0, 38.0));
        body += &p("תא עם טקסט".into());
        body += &format!("<w:p>{}</w:p>", inline_pic("rId2", 85.0, 57.0));
        body += &p(t.repeat(6));
        let doc = format!(r#"<w:document xmlns:w="w" xmlns:wp="wp" xmlns:a="a" xmlns:pic="pic" xmlns:r="r"><w:body>{body}</w:body></w:document>"#);
        let dir = std::env::temp_dir().join(format!("keter-docx-even-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("even.docx");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (name, bytes) in [("word/document.xml", doc.into_bytes()), ("word/_rels/document.xml.rels", rels.as_bytes().to_vec()), ("word/media/a.png", png(300, 100)), ("word/media/b.png", png(90, 60))] {
            z.start_file(name, o).unwrap();
            z.write_all(&bytes).unwrap();
        }
        z.finish().unwrap();
        let mut b = new_book_from(Some(import(&path, None).unwrap()));
        b.meta.design.columns = 2;
        let lay = b.relayout_now();
        assert_eq!(lay.pages.iter().map(|p| p.images.len()).sum::<usize>(), 2);
        assert_no_text_over_pictures(&lay);
    }

    /// Each row of a table is one paragraph, its cells side by side with
    /// `table::CELL` between them.
    #[test]
    fn a_table_comes_in_a_row_to_a_paragraph() {
        let tc = |inner: &str| format!("<w:tc><w:tcPr/>{inner}</w:tc>");
        let p = |s: &str| format!("<w:p><w:r><w:t>{s}</w:t></w:r></w:p>");
        let bold = |s: &str| format!("<w:p><w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>{s}</w:t></w:r></w:p>");
        let note = r#"<w:p><w:r><w:t>ראה</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#;
        let nested = format!("<w:tbl><w:tr>{}{}</w:tr></w:tbl>", tc(&p("פנימי א")), tc(&p("פנימי ב")));
        let wide = r#"<w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>רחב</w:t></w:r></w:p></w:tc>"#;
        let body = format!(
            r#"{}<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/></w:tblGrid><w:tr><w:trPr><w:tblHeader/></w:trPr>{}{}{}</w:tr><w:tr>{}{}{}</w:tr><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>{}"#,
            p("לפני"),
            tc(&bold("שיטה")),
            tc(&bold("מקור")),
            tc("<w:p/>"),
            tc(&(p("רש״י") + &p("שורה שנייה"))),
            tc("<w:p/>"),
            tc(note),
            tc(&p("חיצוני")),
            tc(&nested),
            wide,
            tc(&p("אחרון")),
            p("אחרי")
        );
        let xml = format!("<w:document><w:body>{body}</w:body></w:document>");
        let note = ImpNote { text: "הערה בתא".into(), ..Default::default() };
        let notes: HashMap<String, ImpNote> = [("1".to_string(), note.clone())].into();
        let mut report = Vec::new();
        let (raws, ex) = parse_document(&xml, &notes, &mut report);
        let texts: Vec<String> = raws.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(
            texts,
            ["לפני", "שיטה\tמקור\t", "רש״י\u{2028}שורה שנייה\t\tראה", "חיצוני\tפנימי א\u{2028}פנימי ב", "רחב\t\tאחרון", "אחרי"],
            "empty cells keep their place; a cell over two columns leaves the second empty"
        );
        assert_eq!(ex.tables, 1, "the table inside a cell is part of it");
        assert!(raws[1..5].iter().all(|r| r.table_row) && !raws[0].table_row && !raws[5].table_row);
        assert_eq!(raws[1].table_start, Some(vec![2000.0, 1000.0, 1000.0]), "the first row carries the widths");
        assert!(raws[2..5].iter().all(|r| r.table_start.is_none()));
        assert!(raws[1].table_header && !raws[2].table_header, "Word's repeated header row");
        // The footnote stays after its word.
        assert_eq!(raws[2].notes.len(), 1);
        assert_eq!((raws[2].notes[0].0, raws[2].notes[0].1.text.as_str()), ("רש״י\u{2028}שורה שנייה\t\tראה".chars().count(), "הערה בתא"));
        assert!(report.iter().any(|r| r.text == "טבלה אחת יובאה כטבלה"));
    }

    /// A Word footnote keeps its bold and italic, and its paragraphs as lines;
    /// its first table and picture come apart, a second table as text.
    #[test]
    fn a_footnote_keeps_its_formatting_and_lines() {
        let tbl = |a: &str, b: &str| format!("<w:tbl><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"1000\"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>{a}</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>{b}</w:t></w:r></w:p></w:tc></w:tr></w:tbl>");
        let pic = r#"<w:p><w:r><w:drawing><wp:inline><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rId9"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
        let xml = format!(
            r#"<?xml version="1.0"?><w:footnotes xmlns:w="w"><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> ראה </w:t></w:r><w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>רש״י</w:t></w:r><w:r><w:t xml:space="preserve"> שם.</w:t></w:r></w:p><w:p><w:r><w:rPr><w:iCs/></w:rPr><w:t>שורה שנייה</w:t></w:r></w:p><w:p/>{}{pic}{}{pic}</w:footnote><w:footnote w:id="2"><w:p><w:r><w:t>פשוטה</w:t></w:r></w:p></w:footnote></w:footnotes>"#,
            tbl("א", "ב"),
            tbl("ג", "ד")
        );
        let m = parse_footnotes(&xml);
        assert_eq!(m.len(), 2, "the separator is not a note");
        let n = &m["1"];
        assert_eq!(n.text, "ראה רש״י שם.\u{2028}שורה שנייה\u{2028}ג  ד", "the second table as a line of text");
        let bold = "ראה ".chars().count();
        assert_eq!(n.spans[0], (bold, bold + 4, true, false, false));
        let second = "ראה רש״י שם.\u{2028}".chars().count();
        assert_eq!(n.spans[1], (second, second + "שורה שנייה".chars().count(), false, true, false));
        let t = n.table.as_ref().expect("the first table");
        assert_eq!(t.rows, [("א\tב".to_string(), vec![(2, 3, true, false, false)])]);
        assert_eq!(t.table.widths, [0.75, 0.25]);
        assert_eq!((n.raw_pics.len(), n.more_pics, n.more_tables), (2, 1, 1));
        assert_eq!((m["2"].text.as_str(), m["2"].table.is_none(), m["2"].raw_pics.len()), ("פשוטה", true, 0));
        // As a paragraph of the book: the bold stays.
        let sp = text_spans(&n.spans, n.text.chars().count());
        assert!(sp.iter().any(|s| s.start == bold && s.format.font_weight == Some(700)));
    }

    /// A Word file whose footnote holds a picture and a table: both come
    /// into the book under the note's text, and onto its page.
    #[test]
    fn a_picture_and_a_table_in_a_footnote_come_from_word() {
        let ns = r#"xmlns:w="w" xmlns:wp="wp" xmlns:a="a" xmlns:pic="pic" xmlns:r="r""#;
        let body = r#"<w:p><w:r><w:t>טקסט עם הערה</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#;
        let tc = |s: &str| format!("<w:tc><w:p><w:r><w:t>{s}</w:t></w:r></w:p></w:tc>");
        let note = format!(
            r#"<w:footnote w:id="1"><w:p><w:r><w:t>הערה עם טבלה</w:t></w:r></w:p><w:p>{}</w:p><w:tbl><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl></w:footnote>"#,
            inline_pic("rId1", 120.0, 60.0),
            tc("שיטה"),
            tc("מקור"),
            tc("רש״י"),
            tc("ברכות ב.")
        );
        let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="r"><Relationship Id="rId1" Type="image" Target="media/n.png"/></Relationships>"#;
        let dir = std::env::temp_dir().join(format!("keter-docx-notebox-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("notebox.docx");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (name, bytes) in [
            ("word/document.xml", format!(r#"<?xml version="1.0"?><w:document {ns}><w:body>{body}</w:body></w:document>"#).into_bytes()),
            ("word/footnotes.xml", format!(r#"<?xml version="1.0"?><w:footnotes {ns}>{note}</w:footnotes>"#).into_bytes()),
            ("word/_rels/footnotes.xml.rels", rels.as_bytes().to_vec()),
            ("word/media/n.png", png(40, 20)),
        ] {
            z.start_file(name, o).unwrap();
            z.write_all(&bytes).unwrap();
        }
        z.finish().unwrap();
        let imp = import(&path, None).unwrap();
        let report: Vec<String> = imp.report.iter().map(|r| format!("{}: {}", r.kind, r.text)).collect();
        assert!(report.iter().any(|r| r == "kept: טבלה אחת בהערות השוליים יובאה כטבלה"), "{report:?}");
        assert_eq!(imp.assets.len(), 1, "the note's picture is in the book");
        let mut b = new_book_from(Some(imp));
        let note = b.root.sections.iter().flat_map(|s| s.flows.iter()).filter(|f| f.flow_type == tok_core::model::FlowType::Footnote).flat_map(|f| f.paragraphs.iter()).next().expect("the note").clone();
        assert_eq!(note.text, "הערה עם טבלה");
        assert!(note.image.is_some(), "its picture");
        let t = b.meta.note_tables.get(&note.id.to_string()).expect("its table");
        assert_eq!(t.rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["שיטה\tמקור", "רש״י\tברכות ב."]);
        let lay = b.relayout_now();
        let page = lay.pages.iter().find(|p| p.frames.iter().any(|f| f.flow_id == "notes")).expect("a page with the note");
        assert!(page.images.iter().any(|i| i.asset_path.starts_with("images/")), "the picture on the note's page");
        let cells: Vec<String> = page.frames.iter().filter(|f| f.flow_id == "table").flat_map(|f| f.lines.iter().map(|l| l.text.clone())).collect();
        assert_eq!(cells.len(), 4, "the table on the note's page: {cells:?}");
    }

    /// A bold header row of a table is not taken for a heading.
    #[test]
    fn a_bold_table_row_is_not_a_heading() {
        let dir = std::env::temp_dir().join(format!("keter-docx-table-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("table.docx");
        let tc = |s: &str| format!(r#"<w:tc><w:p><w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>{s}</w:t></w:r></w:p></w:tc>"#);
        let body = format!(
            r#"<w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:r><w:t>פרק</w:t></w:r></w:p><w:p><w:r><w:t>טקסט רגיל.</w:t></w:r></w:p><w:tbl><w:tr>{}{}</w:tr></w:tbl><w:p><w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>שורה מודגשת</w:t></w:r></w:p>"#,
            tc("שם"),
            tc("מקום")
        );
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        z.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(format!(r#"<w:document xmlns:w="w"><w:body>{body}</w:body></w:document>"#).as_bytes()).unwrap();
        z.finish().unwrap();
        let imp = import(&path, None).unwrap();
        let paras: Vec<(&str, &str)> = imp.chapters.iter().flat_map(|c| c.paras.iter()).map(|p| (p.role.as_str(), p.text.as_str())).collect();
        assert_eq!(paras, [("h1", "פרק"), ("body", "טקסט רגיל."), ("table", "שם\tמקום"), ("h2", "שורה מודגשת")], "the bold line out of the table still reads as a heading");
    }


    /// A Word file of `body` (the XML inside `w:body`) and footnotes
    /// `notes` (id, text).
    fn raw_docx(name: &str, body: &str, notes: &[(&str, &str)]) -> std::path::PathBuf {
        let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        let notes: String = notes.iter().map(|(id, t)| format!(r#"<w:footnote w:id="{id}"><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:footnote>"#)).collect();
        let dir = std::env::temp_dir().join(format!("keter-docx-raw-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.docx"));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{ns}"><w:body>{body}</w:body></w:document>"#).as_bytes()).unwrap();
        z.start_file("word/footnotes.xml", o).unwrap();
        z.write_all(format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:footnotes xmlns:w="{ns}"><w:footnote w:type="separator" w:id="0"/>{notes}</w:footnotes>"#).as_bytes()).unwrap();
        z.finish().unwrap();
        path
    }

    /// A Word file with footnotes and endnotes: the endnotes come as the
    /// second stream (sources), at the foot of the page of their reference,
    /// under the footnotes.
    #[test]
    fn endnotes_come_from_word_as_sources_at_the_foot_of_the_page() {
        use std::io::Write;
        let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        let body = r#"<w:p><w:r><w:t>פתיחה של הספר</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r><w:r><w:t xml:space="preserve"> ועוד מילים </w:t></w:r><w:r><w:endnoteReference w:id="1"/></w:r><w:r><w:t xml:space="preserve"> וסוף</w:t></w:r></w:p>"#;
        let dir = std::env::temp_dir().join(format!("keter-docx-end-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("end.docx");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{ns}"><w:body>{body}</w:body></w:document>"#).as_bytes()).unwrap();
        z.start_file("word/footnotes.xml", o).unwrap();
        z.write_all(format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:footnotes xmlns:w="{ns}"><w:footnote w:type="separator" w:id="0"/><w:footnote w:id="1"><w:p><w:r><w:t>הרחבה על הפתיחה</w:t></w:r></w:p></w:footnote></w:footnotes>"#).as_bytes()).unwrap();
        z.start_file("word/endnotes.xml", o).unwrap();
        z.write_all(format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:endnotes xmlns:w="{ns}"><w:endnote w:type="separator" w:id="0"/><w:endnote w:id="1"><w:p><w:r><w:t>מקור: שבת כא ע״א</w:t></w:r></w:p></w:endnote></w:endnotes>"#).as_bytes()).unwrap();
        z.finish().unwrap();
        let imp = import(&path, None).unwrap();
        assert_eq!(imp.footnotes, 2);
        assert!(imp.report.iter().any(|r| r.text.contains("הערות סיום")), "the report tells of the endnotes");
        let mut b = new_book_from(Some(imp));
        let notes: Vec<(String, String)> = b
            .root
            .sections
            .iter()
            .flat_map(|s| s.flows.iter())
            .filter(|f| f.flow_type == tok_core::model::FlowType::Footnote)
            .flat_map(|f| f.paragraphs.iter())
            .map(|p| (p.style_id.clone(), p.text.clone()))
            .collect();
        assert!(notes.contains(&("note".into(), "הרחבה על הפתיחה".into())));
        assert!(notes.contains(&(crate::design::NOTE2.into(), "מקור: שבת כא ע״א".into())));
        let lay = b.relayout_now();
        let page = lay.pages.iter().find(|p| p.frames.iter().any(|f| f.flow_id == "notes2")).expect("the endnote at the foot of a page");
        let a = page.frames.iter().find(|f| f.flow_id == "notes").expect("with the footnote");
        let e = page.frames.iter().find(|f| f.flow_id == "notes2").unwrap();
        assert!(a.rect.y < e.rect.y, "the endnote under the footnote");
    }

    /// A book of text around a table of `rows` rows of three cells (Word
    /// widths 2:1:1), the second row with a footnote in its last cell.
    fn table_book(rows: usize, columns: u8) -> crate::book::Book {
        let p = |s: &str| format!("<w:p><w:r><w:t>{s}</w:t></w:r></w:p>");
        let tc = |inner: &str| format!("<w:tc>{inner}</w:tc>");
        let text = "שורה של טקסט רגיל בגוף הספר שממלאת את הטור עד סופו ועוד קצת. ".repeat(4);
        let mut body = p("פתיחה") + &p(&text) + &p(&text);
        body += r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/></w:tblGrid>"#;
        body += &format!("<w:tr>{}{}{}</w:tr>", tc(&p("שיטה")), tc(&p("מקור")), tc(&p("הערות")));
        for r in 0..rows {
            let last = if r == 0 { r#"<w:p><w:r><w:t>ראה</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#.to_string() } else { p(&format!("{}", r + 1)) };
            body += &format!(
                "<w:tr>{}{}{}</w:tr>",
                tc(&p(&format!("דעה מספר {} שנאמרה בבית המדרש בשם רבותינו ומובאת כאן בהרחבה", r + 1))),
                tc(&p("מסכת ברכות")),
                tc(&last)
            );
        }
        body += "</w:tbl>";
        body += &(p(&text) + &p(&text));
        let path = raw_docx(&format!("tbl-{rows}-{columns}"), &body, &[("1", "הערה שנכתבה בתוך תא של טבלה")]);
        let imp = import(&path, None).unwrap();
        let mut b = new_book_from(Some(imp));
        b.meta.design.columns = columns;
        b.meta.design.apply(&mut b.root);
        b
    }

    /// The table's rows on the pages: (page, row id, its frames, its rules).
    fn drawn_rows(lay: &crate::layout::Layout) -> Vec<(usize, String, Vec<&tok_typeset::geometry::TextFrameBox>, &tok_typeset::geometry::PlacedOrnamentBox)> {
        let mut out = Vec::new();
        for (i, p) in lay.pages.iter().enumerate() {
            let rules: Vec<_> = p.ornaments.iter().filter(|o| o.ornament_id == "table").collect();
            let mut ids: Vec<String> = Vec::new();
            for f in p.frames.iter().filter(|f| f.flow_id == "table") {
                let id = f.frame_id.trim_start_matches("tbl_").rsplit_once('_').unwrap().0.to_string();
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            assert_eq!(ids.len(), rules.len(), "each row on page {i} has its rules");
            for (id, rule) in ids.into_iter().zip(rules) {
                let frames = p.frames.iter().filter(|f| f.frame_id.starts_with(&format!("tbl_{id}_"))).collect();
                out.push((i, id, frames, rule));
            }
        }
        out
    }

    /// A table from Word is set as a table: its cells side by side in the
    /// widths Word gave them, inside rules, between the text before and after
    /// it, and the footnote in a cell at the foot of the row's page.
    #[test]
    fn a_table_is_set_in_its_cells_with_rules() {
        let mut b = table_book(3, 1);
        let lay = b.relayout_now();
        let rows = drawn_rows(&lay);
        assert_eq!(rows.len(), 4, "the header and three rows");
        let cw = b.meta.design.content_width_pt();
        for (_, _, frames, rule) in &rows {
            assert!((rule.rect.width - cw).abs() < 0.5, "as wide as the text block");
            assert_eq!(frames.len(), 3);
            // Right to left, in the widths of Word (2:1:1).
            assert!(frames[0].rect.x > frames[1].rect.x && frames[1].rect.x > frames[2].rect.x);
            let w: Vec<f32> = frames.iter().map(|f| f.rect.width + 8.0).collect();
            assert!((w[0] / w[1] - 2.0).abs() < 0.05 && (w[1] - w[2]).abs() < 0.5, "{w:?}");
            for f in frames {
                assert!(f.rect.x >= rule.rect.x && f.rect.x + f.rect.width <= rule.rect.x + rule.rect.width);
                assert!(f.rect.y >= rule.rect.y && f.rect.y + f.rect.height <= rule.rect.y + rule.rect.height + 0.01);
            }
        }
        // One under the other, sharing their rules, and clear of the text.
        let page = &lay.pages[rows[0].0];
        for w in rows.windows(2) {
            assert!((w[0].3.rect.y + w[0].3.rect.height - w[1].3.rect.y).abs() < 0.5);
            assert!(w[1].3.asset_path.as_deref().unwrap().ends_with("/0/all"), "the row below draws no top rule of its own");
        }
        assert!(rows[0].3.asset_path.as_deref().unwrap().ends_with("/1/all"));
        let (top, bottom) = (rows[0].3.rect.y, rows[3].3.rect.y + rows[3].3.rect.height);
        for f in page.frames.iter().filter(|f| f.flow_id != "table") {
            for l in f.lines.iter().filter(|l| !l.glyphs.is_empty()) {
                let y = f.rect.y + l.baseline_y;
                assert!(y < top || y - l.height > bottom, "a line of text at {y} is inside the table ({top}..{bottom})");
            }
        }
        // The cells' text.
        let text = |f: &tok_typeset::geometry::TextFrameBox| f.lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>().join(" ");
        assert_eq!(text(rows[0].2[0]), "שיטה");
        assert!(text(rows[1].2[2]).starts_with("ראה"), "{}", text(rows[1].2[2]));
        // The footnote of the cell is on the row's page.
        let note = page.frames.iter().filter(|f| f.flow_id != "table").flat_map(|f| f.lines.iter()).any(|l| l.text.contains("הערה שנכתבה בתוך תא"));
        assert!(note, "the footnote is at the foot of the table's page");
        // A click on the second cell puts the cursor in the second cell of
        // the row's text.
        let f = rows[2].2[1];
        let g = &f.lines[0].glyphs[0];
        let spot = crate::layout::hit_text(&b.root, &b.meta, &lay, rows[2].0, f.rect.x + g.x + g.width * 0.75, f.rect.y + f.lines[0].baseline_y - 3.0).unwrap();
        assert_eq!(spot.par_id, rows[2].1);
        let row_text = b.root.sections.iter().flat_map(|s| s.flows.iter()).flat_map(|f| f.paragraphs.iter()).find(|p| p.id.to_string() == rows[2].1).unwrap().text.clone();
        let second = row_text.split('\t').next().unwrap().chars().count() + 1;
        assert!((second..second + "מסכת ברכות".chars().count()).contains(&spot.offset), "{} not in the second cell of {row_text:?}", spot.offset);
        assert!(lay.diags.is_empty(), "{:?}", lay.diags.iter().map(|d| &d.code).collect::<Vec<_>>());
    }

    /// A long table goes on from page to page between its rows.
    #[test]
    fn a_long_table_breaks_between_rows() {
        let mut b = table_book(40, 1);
        let lay = b.relayout_now();
        let rows = drawn_rows(&lay);
        assert_eq!(rows.len(), 41, "every row is drawn once");
        let pages: std::collections::BTreeSet<usize> = rows.iter().map(|r| r.0).collect();
        assert!(pages.len() >= 3, "{pages:?}");
        let body = b.root.sections.iter().find(|s| b.part_meta(s).kind == "body").unwrap();
        let order: Vec<String> = body.main_flow().unwrap().paragraphs.iter().filter(|p| p.style_id == crate::table::TABLE).map(|p| p.id.to_string()).collect();
        assert_eq!(rows.iter().map(|r| r.1.clone()).collect::<Vec<_>>(), order, "in order");
        for (i, _, _, rule) in &rows {
            let p = &lay.pages[*i];
            assert!(rule.rect.y + rule.rect.height <= p.dimensions.height - 20.0, "a row inside the page");
        }
        // The first row on a page draws its top rule.
        for w in rows.windows(2) {
            if w[0].0 != w[1].0 {
                assert!(w[1].3.asset_path.as_deref().unwrap().ends_with("/1/all"));
            }
        }
    }

    /// The settings of the table of a `table_book`.
    fn set_table(b: &mut crate::book::Book, f: impl FnOnce(&mut crate::table::TableMeta)) {
        let body = b.root.sections.iter().find(|s| b.part_meta(s).kind == "body").unwrap();
        let first = body.main_flow().unwrap().paragraphs.iter().find(|p| p.style_id == crate::table::TABLE).unwrap().id.to_string();
        f(b.meta.tables.entry(first).or_default());
    }

    /// A table with a header row has it again at the top of every page it
    /// goes on to, in bold, above the rows and not over them.
    #[test]
    fn a_header_row_is_set_again_on_every_page() {
        let mut b = table_book(40, 1);
        set_table(&mut b, |t| t.header = true);
        let lay = b.relayout_now();
        let body = b.root.sections.iter().find(|s| b.part_meta(s).kind == "body").unwrap();
        let rows: Vec<String> = body.main_flow().unwrap().paragraphs.iter().filter(|p| p.style_id == crate::table::TABLE).map(|p| p.id.to_string()).collect();
        let head = rows[0].clone();
        let pages: Vec<usize> = (0..lay.pages.len()).filter(|&i| lay.pages[i].frames.iter().any(|f| f.flow_id == "table")).collect();
        assert!(pages.len() >= 3);
        for &i in &pages {
            let p = &lay.pages[i];
            let table: Vec<_> = p.frames.iter().filter(|f| f.flow_id == "table").collect();
            let top = table.iter().map(|f| f.rect.y).fold(f32::MAX, f32::min);
            let at_top: Vec<_> = table.iter().filter(|f| (f.rect.y - top).abs() < 0.5).collect();
            assert!(at_top.iter().all(|f| f.frame_id.starts_with(&format!("tbl_{head}_"))), "page {i} starts with the header");
            // Bold: its glyphs are of the bold face.
            let heads: Vec<_> = table.iter().filter(|f| f.frame_id.starts_with(&format!("tbl_{head}_"))).collect();
            assert_eq!(heads.len(), 3, "once on page {i}");
            let bottom = heads.iter().map(|f| f.rect.y + f.rect.height).fold(0.0f32, f32::max);
            for f in table.iter().filter(|f| !f.frame_id.starts_with(&format!("tbl_{head}_"))) {
                assert!(f.rect.y >= bottom, "a row on page {i} is under the header");
            }
        }
        // Every row is still drawn once.
        let drawn: std::collections::HashSet<String> = lay.pages.iter().flat_map(|p| p.frames.iter()).filter(|f| f.flow_id == "table").map(|f| f.frame_id.trim_start_matches("tbl_").rsplit_once('_').unwrap().0.to_string()).collect();
        assert_eq!(drawn.len(), rows.len());
        assert!(lay.table_heads == lay.table_heads_found, "the layout settled");
        // The header's text is bold.
        let p = &lay.pages[pages[1]];
        let f = p.frames.iter().find(|f| f.frame_id == format!("tbl_{head}_0")).unwrap();
        let plain = p.frames.iter().find(|f| f.flow_id == "table" && !f.frame_id.starts_with(&format!("tbl_{head}_"))).unwrap();
        assert_ne!(f.lines[0].fonts, plain.lines[0].fonts, "a bold face for the header");
    }

    /// Rules: every one, only across, or none; and a column set in the middle.
    #[test]
    fn a_table_has_the_rules_and_alignment_it_is_given() {
        let kinds = |b: &mut crate::book::Book| -> Vec<String> {
            let lay = b.relayout_now();
            lay.pages.iter().flat_map(|p| p.ornaments.iter()).filter(|o| o.ornament_id == "table").map(|o| o.asset_path.clone().unwrap()).collect()
        };
        let mut b = table_book(3, 1);
        assert!(kinds(&mut b).iter().all(|a| a.ends_with("/all")));
        set_table(&mut b, |t| t.rules = "rows".into());
        let rows = kinds(&mut b);
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|a| a.ends_with("/rows")));
        let svg = crate::pagetpl::svg_for(&rows[0]).unwrap();
        assert_eq!(svg.matches("<rect").count(), 2, "the rules across alone: {svg}");
        set_table(&mut b, |t| t.rules = "none".into());
        assert!(kinds(&mut b).is_empty());
        // The second column ("מסכת ברכות") in the middle of its cell.
        set_table(&mut b, |t| t.align = vec![String::new(), "center".into(), String::new()]);
        let lay = b.relayout_now();
        let f = lay.pages.iter().flat_map(|p| p.frames.iter()).find(|f| f.frame_id.ends_with("_1") && f.lines.first().is_some_and(|l| l.text.contains("ברכות"))).unwrap();
        let l = &f.lines[0];
        let lo = l.glyphs.iter().map(|g| g.x).fold(f32::MAX, f32::min);
        let hi = l.glyphs.iter().map(|g| g.x + g.width).fold(f32::MIN, f32::max);
        assert!(((lo + hi) / 2.0 - f.rect.width / 2.0).abs() < 2.0, "centered: {lo}..{hi} in {}", f.rect.width);
    }

    /// In two columns a table set to stay in a column is as wide as it, and
    /// goes on in the next column.
    #[test]
    fn a_table_in_two_columns_is_as_wide_as_its_column() {
        let mut b = table_book(3, 2);
        set_table(&mut b, |t| t.column = true);
        let cw = b.meta.design.content_width_pt();
        let gutter = crate::design::mm_to_pt(b.meta.design.gutter_mm);
        let lay = b.relayout_now();
        let rows = drawn_rows(&lay);
        assert_eq!(rows.len(), 4);
        for r in &rows {
            assert!((r.3.rect.width - (cw - gutter) / 2.0).abs() < 0.5, "{} of {cw}", r.3.rect.width);
        }
        // The rows do not overlap the text of the other column.
        for (i, _, _, rule) in &rows {
            for f in lay.pages[*i].frames.iter().filter(|f| f.flow_id != "table") {
                let side = f.rect.x + f.rect.width <= rule.rect.x + 0.5 || f.rect.x >= rule.rect.x + rule.rect.width - 0.5;
                let clear = f.lines.iter().filter(|l| !l.glyphs.is_empty()).all(|l| {
                    let y = f.rect.y + l.baseline_y;
                    y < rule.rect.y || y - l.height > rule.rect.y + rule.rect.height
                });
                assert!(side || clear);
            }
        }
    }

    /// Merged cells from Word: across (`w:gridSpan`) and down (`w:vMerge`),
    /// kept with the table's first row; the cells they cover stay empty.
    #[test]
    fn merged_cells_come_in_from_word() {
        let p = |s: &str| format!("<w:p><w:r><w:t>{s}</w:t></w:r></w:p>");
        let tc = |pr: &str, inner: &str| format!("<w:tc><w:tcPr>{pr}</w:tcPr>{inner}</w:tc>");
        let body = format!(
            r#"<w:tbl><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/></w:tblGrid><w:tr>{}{}</w:tr><w:tr>{}{}{}</w:tr><w:tr>{}{}{}</w:tr></w:tbl>"#,
            tc(r#"<w:gridSpan w:val="2"/>"#, &p("רחב")),
            tc("", &p("ג")),
            tc(r#"<w:vMerge w:val="restart"/>"#, &p("גבוה")),
            tc("", &p("ה")),
            tc("", &p("ו")),
            tc("<w:vMerge/>", "<w:p/>"),
            tc("", &p("ח")),
            tc("", &p("ט")),
        );
        let xml = format!("<w:document><w:body>{body}</w:body></w:document>");
        let (raws, _) = parse_document(&xml, &HashMap::new(), &mut Vec::new());
        let texts: Vec<String> = raws.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(texts, ["רחב\t\tג", "גבוה\tה\tו", "\tח\tט"]);
        use crate::table::Merge;
        assert_eq!(raws[0].table_merges, [Merge { row: 0, col: 0, rows: 1, cols: 2 }, Merge { row: 1, col: 0, rows: 2, cols: 1 }]);
    }

    /// A cell merged across is one cell as wide as its columns, with no rule
    /// inside it; a cell merged down is drawn in both rows, its text in the
    /// first, with no rule between them, and keeps them on one page.
    #[test]
    fn a_merged_cell_is_set_as_one() {
        use crate::table::Merge;
        let mut b = table_book(40, 1);
        set_table(&mut b, |t| t.merges = vec![Merge { row: 1, col: 1, rows: 1, cols: 2 }, Merge { row: 2, col: 0, rows: 2, cols: 1 }]);
        let lay = b.relayout_now();
        let rows = drawn_rows(&lay);
        // Across: two frames in row 1, the second as wide as two columns.
        let r1 = &rows[1];
        assert_eq!(r1.2.len(), 2);
        let w: Vec<f32> = r1.2.iter().map(|f| f.rect.width + 8.0).collect();
        assert!((w[0] - w[1]).abs() < 0.5, "2:1:1, the last two as one: {w:?}");
        let a = r1.3.asset_path.as_deref().unwrap();
        assert_eq!(a.split('/').nth(3).unwrap().split(',').count(), 1, "one rule inside the row: {a}");
        // Down: row 2 leaves a gap under its first cell; row 3 draws its part.
        let (r2, r3) = (&rows[2], &rows[3]);
        assert_eq!(r2.0, r3.0, "on one page");
        let a2 = r2.3.asset_path.as_deref().unwrap();
        assert_eq!(a2.split('/').count(), 8, "a gap under the merged cell: {a2}");
        let svg = crate::pagetpl::svg_for(a2).unwrap();
        assert!(svg.contains(r#"x="0.00""#), "{svg}");
        assert_eq!(r3.2.len(), 3);
        assert!(r3.2[0].lines.is_empty() || r3.2[0].lines.iter().all(|l| l.paragraph_id.map(|i| i.to_string()) == Some(r2.1.clone())), "its lines are the first row's");
        let text = r2.2[0].lines.iter().chain(&r3.2[0].lines).map(|l| l.text.clone()).collect::<Vec<_>>().join(" ");
        assert!(text.starts_with("דעה מספר 2"), "{text}");
        assert!(!text.contains("דעה מספר 3"), "the covered cell's text is not drawn: {text}");
        // The setting goes into the file only when there are merges.
        let t = crate::table::TableMeta::default();
        assert!(!serde_json::to_string(&t).unwrap().contains("merges"));
    }

    /// Merges that overlap or reach out of the table are cut or dropped.
    #[test]
    fn merges_are_kept_inside_the_grid() {
        use crate::table::{grid, Merge, Slot};
        let (slots, kept) = grid(&[Merge { row: 0, col: 0, rows: 5, cols: 2 }, Merge { row: 1, col: 1, rows: 2, cols: 2 }, Merge { row: 2, col: 2, rows: 1, cols: 1 }], 3, 3);
        assert_eq!(kept, [Merge { row: 0, col: 0, rows: 3, cols: 2 }]);
        assert_eq!(slots[0][0], Slot::Anchor(0));
        assert_eq!(slots[2][1], Slot::Covered(0));
        assert_eq!(slots[1][2], Slot::Free);
    }

    /// Rows that a cell is merged down over stay on one page: where the
    /// table went on to the next page between them, both go there.
    #[test]
    fn a_cell_merged_down_keeps_its_rows_together() {
        use crate::table::Merge;
        let mut b = table_book(40, 1);
        let first = b.relayout_now();
        let rows = drawn_rows(&first);
        let k = (1..rows.len() - 1).find(|&k| rows[k].0 != rows[k + 1].0).unwrap();
        set_table(&mut b, |t| t.merges = vec![Merge { row: k, col: 2, rows: 2, cols: 1 }]);
        let lay = b.relayout_now();
        let after = drawn_rows(&lay);
        assert_eq!(after.len(), rows.len());
        assert_eq!(after[k].0, after[k + 1].0, "row {k} goes on with the next");
        assert!(after[k].3.asset_path.as_deref().unwrap().contains("/1/all"), "it starts the page with its top rule");
        assert!(lay.table_heads == lay.table_heads_found);
    }

    /// A cell merged down whose text is longer than its rows makes the last
    /// of them taller.
    #[test]
    fn a_long_merged_cell_makes_its_last_row_taller() {
        use crate::table::Merge;
        let mut b = table_book(4, 1);
        let first = b.relayout_now();
        let before = drawn_rows(&first).iter().map(|r| r.3.rect.height).collect::<Vec<_>>();
        // The long first column merged over rows 1 and 2, narrowed by the
        // second and third merged into it: as wide as the first column only.
        set_table(&mut b, |t| t.merges = vec![Merge { row: 1, col: 0, rows: 2, cols: 1 }]);
        let lay = b.relayout_now();
        let rows = drawn_rows(&lay);
        let h: Vec<f32> = rows.iter().map(|r| r.3.rect.height).collect();
        assert!(h[1] + h[2] + 0.5 >= before[1], "the merged cell fits: {h:?} {before:?}");
        // All its lines are drawn, inside the rows.
        let lines: Vec<_> = rows[1].2[0].lines.iter().chain(&rows[2].2[0].lines).collect();
        let all = lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>().join(" ");
        assert!(all.contains("בהרחבה"), "{all}");
        for r in &rows[1..3] {
            for l in &r.2[0].lines {
                assert!(r.2[0].rect.y + l.baseline_y <= r.3.rect.y + r.3.rect.height + 0.5);
            }
        }
    }

    /// In two columns a table goes across both unless set otherwise: as
    /// wide as the text block, its rows one under the other and clear of the
    /// text of the columns.
    #[test]
    fn a_table_in_two_columns_goes_across_them() {
        let mut b = table_book(3, 2);
        let cw = b.meta.design.content_width_pt();
        let lay = b.relayout_now();
        let rows = drawn_rows(&lay);
        assert_eq!(rows.len(), 4);
        for w in rows.windows(2) {
            assert_eq!(w[0].0, w[1].0, "on one page");
            assert!((w[0].3.rect.y + w[0].3.rect.height - w[1].3.rect.y).abs() < 0.5, "one under the other");
        }
        for (i, _, _, rule) in &rows {
            assert!((rule.rect.width - cw).abs() < 0.5, "{} of {cw}", rule.rect.width);
            for f in lay.pages[*i].frames.iter().filter(|f| f.flow_id != "table") {
                for l in f.lines.iter().filter(|l| !l.glyphs.is_empty()) {
                    let y = f.rect.y + l.baseline_y;
                    assert!(y < rule.rect.y || y - l.height > rule.rect.y + rule.rect.height, "text at {y} inside a row");
                }
            }
        }
        assert!(!serde_json::to_string(&crate::table::TableMeta::default()).unwrap().contains("column"));
    }

    /// A long table across two columns goes on from page to page.
    #[test]
    fn a_long_table_across_two_columns_breaks_between_rows() {
        let mut b = table_book(40, 2);
        let cw = b.meta.design.content_width_pt();
        let lay = b.relayout_now();
        let rows = drawn_rows(&lay);
        assert_eq!(rows.len(), 41, "every row once");
        let pages: std::collections::BTreeSet<usize> = rows.iter().map(|r| r.0).collect();
        assert!(pages.len() >= 2, "{pages:?}");
        for (i, _, _, rule) in &rows {
            assert!((rule.rect.width - cw).abs() < 0.5);
            assert!(rule.rect.y + rule.rect.height <= lay.pages[*i].dimensions.height - 20.0);
        }
        for w in rows.windows(2) {
            if w[0].0 == w[1].0 {
                assert!(w[1].3.rect.y >= w[0].3.rect.y + w[0].3.rect.height - 0.5, "in order down the page");
            }
        }
    }
}
