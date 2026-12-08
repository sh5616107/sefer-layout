//! Sources quoted in the book (מראי מקומות): found in the text, listed in an
//! index of sources, and checked against the books of Otzaria.
//!
//! A source is a reference in brackets that starts with the name of a book
//! this module knows: a book of the Bible ("(בראשית א, ג)"), a tractate of
//! the Babylonian Talmud ("(שבת כא ע״א)", "(שבת כא.)"), the Mishnah or the
//! Jerusalem Talmud ("(משנה ברכות א, ב)"), or the Shulchan Aruch ("(או״ח
//! סי׳ רנג סעי׳ ב)"). "(שם ה)" is the book of the reference before it.
//!
//! The check runs in Otzaria: Keter offers the list of references on a small
//! server that listens on this computer only (`serve`), and opens the Otzaria
//! plugin, which finds each reference with Otzaria's own "find a source",
//! reads its text and sends it back. The quotes are compared here.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tok_core::model::{DocumentRoot, FlowType};

use crate::bookindex::{norm_word, words, IndexEntry, IndexPlace, SOURCES};

/// The kind of a book, for how its places are read and its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Kind {
    Bible,
    Mishnah,
    Bavli,
    Yerushalmi,
    ShulchanAruch,
}

/// The books of the Bible in their order, each with other names it goes by.
const BIBLE: &[(&str, &[&str])] = &[
    ("בראשית", &[]),
    ("שמות", &[]),
    ("ויקרא", &[]),
    ("במדבר", &[]),
    ("דברים", &[]),
    ("יהושע", &[]),
    ("שופטים", &[]),
    ("שמואל א", &["ש\"א", "שמו\"א"]),
    ("שמואל ב", &["ש\"ב", "שמו\"ב"]),
    ("מלכים א", &["מ\"א", "מלכים\"א"]),
    ("מלכים ב", &["מ\"ב"]),
    ("ישעיהו", &["ישעיה", "ישעי'"]),
    ("ירמיהו", &["ירמיה"]),
    ("יחזקאל", &[]),
    ("הושע", &[]),
    ("יואל", &[]),
    ("עמוס", &[]),
    ("עובדיה", &[]),
    ("יונה", &[]),
    ("מיכה", &[]),
    ("נחום", &[]),
    ("חבקוק", &[]),
    ("צפניה", &[]),
    ("חגי", &[]),
    ("זכריה", &[]),
    ("מלאכי", &[]),
    ("תהלים", &["תהילים", "תה'"]),
    ("משלי", &[]),
    ("איוב", &[]),
    ("שיר השירים", &["שה\"ש", "שיה\"ש"]),
    ("רות", &[]),
    ("איכה", &[]),
    ("קהלת", &[]),
    ("אסתר", &[]),
    ("דניאל", &[]),
    ("עזרא", &[]),
    ("נחמיה", &[]),
    ("דברי הימים א", &["דה\"י א", "דהי\"א"]),
    ("דברי הימים ב", &["דה\"י ב", "דהי\"ב"]),
];

/// The tractates of the Talmud in their order, each with other names.
const TRACTATES: &[(&str, &[&str])] = &[
    ("ברכות", &[]),
    ("שבת", &[]),
    ("עירובין", &["ערובין"]),
    ("פסחים", &[]),
    ("שקלים", &[]),
    ("יומא", &[]),
    ("סוכה", &[]),
    ("ביצה", &[]),
    ("ראש השנה", &["ר\"ה"]),
    ("תענית", &[]),
    ("מגילה", &[]),
    ("מועד קטן", &["מו\"ק"]),
    ("חגיגה", &[]),
    ("יבמות", &[]),
    ("כתובות", &[]),
    ("נדרים", &[]),
    ("נזיר", &[]),
    ("סוטה", &[]),
    ("גיטין", &[]),
    ("קידושין", &["קדושין"]),
    ("בבא קמא", &["ב\"ק"]),
    ("בבא מציעא", &["ב\"מ"]),
    ("בבא בתרא", &["ב\"ב"]),
    ("סנהדרין", &[]),
    ("מכות", &[]),
    ("שבועות", &[]),
    ("עבודה זרה", &["ע\"ז"]),
    ("הוריות", &[]),
    ("זבחים", &[]),
    ("מנחות", &[]),
    ("חולין", &["חלין"]),
    ("בכורות", &[]),
    ("ערכין", &[]),
    ("תמורה", &[]),
    ("כריתות", &[]),
    ("מעילה", &[]),
    ("תמיד", &[]),
    ("נדה", &["נידה"]),
];

/// The four parts of the Shulchan Aruch.
const SA_PARTS: &[(&str, &[&str])] = &[
    ("אורח חיים", &["או\"ח", "אר\"ח"]),
    ("יורה דעה", &["יו\"ד"]),
    ("אבן העזר", &["אה\"ע", "אבה\"ע"]),
    ("חושן משפט", &["חו\"מ", "חו\"ה"]),
];

/// Words in a reference that only say what the number after them is.
const FILLERS: &[&str] = &["פרק", "פסוק", "פס", "דף", "סימן", "סי", "סעיף", "סעי", "הלכה", "הל", "משנה", "עמוד"];

/// A source found in the text.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct SourceRef {
    /// Its own id, for the check (paragraph id and its place in it).
    pub id: String,
    pub par: String,
    /// The part it is in, and whether it is in a footnote.
    pub part: String,
    pub note: bool,
    /// The reference as written, without its brackets.
    pub text: String,
    pub kind: Kind,
    /// The book's name, as the index prints it.
    pub book: String,
    /// Its order among the books.
    pub book_order: usize,
    /// The numbers of the place: chapter and verse, folio, siman and se'if.
    pub nums: Vec<u32>,
    /// The side of a folio: 1 (ע״א) or 2 (ע״ב), 0 when not given.
    pub amud: u8,
    /// The words quoted before it in quotation marks, if any.
    pub quote: String,
}

impl SourceRef {
    /// The place within the book, as printed ("א, ג"; "כא ע״א"; "סי׳ רנג, ב").
    pub fn place(&self) -> String {
        let n: Vec<String> = self.nums.iter().map(|n| heb(*n)).collect();
        match self.kind {
            Kind::Bavli => {
                let side = match self.amud {
                    1 => " ע״א",
                    2 => " ע״ב",
                    _ => "",
                };
                format!("{}{side}", n.first().cloned().unwrap_or_default())
            }
            Kind::ShulchanAruch => match n.as_slice() {
                [s] => format!("סי׳ {s}"),
                [s, k, ..] => format!("סי׳ {s}, {k}"),
                _ => String::new(),
            },
            _ => n.join(", "),
        }
    }

    /// The order of the place within its book.
    fn place_key(&self) -> String {
        let mut k: String = self.nums.iter().map(|n| format!("{n:05}")).collect::<Vec<_>>().join(".");
        k.push_str(&format!(".{}", self.amud));
        k
    }

    /// The references Otzaria is asked to find, best first.
    pub fn queries(&self) -> Vec<String> {
        let n: Vec<String> = self.nums.iter().map(|n| heb(*n)).collect();
        let mut q = match self.kind {
            Kind::Bible => vec![format!("{} {}", self.book, n.join(" ")), format!("{} {}", self.book, n.join(", "))],
            Kind::Bavli => {
                let d = n.first().cloned().unwrap_or_default();
                let mut v = Vec::new();
                match self.amud {
                    1 => v.push(format!("{} {d}.", self.book)),
                    2 => v.push(format!("{} {d}:", self.book)),
                    _ => {}
                }
                v.push(format!("{} {d}", self.book));
                v
            }
            Kind::Mishnah => vec![format!("משנה {} {}", self.book, n.join(" "))],
            Kind::Yerushalmi => vec![format!("ירושלמי {} {}", self.book, n.join(" "))],
            Kind::ShulchanAruch => vec![format!("שולחן ערוך {} {}", self.book, n.join(" "))],
        };
        q.push(self.text.clone());
        q.dedup();
        q
    }
}

/// A number in Hebrew letters, without geresh.
fn heb(n: u32) -> String {
    crate::layout::gematria_label(n as usize).replace(['\u{05F3}', '\u{05F4}', '\'', '"'], "")
}

/// A number written in Hebrew letters (or digits), or None.
pub fn parse_num(w: &str) -> Option<u32> {
    if !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()) {
        return w.parse().ok();
    }
    let mut sum = 0u32;
    let mut n = 0;
    for c in w.chars() {
        let v = match c {
            'א' => 1,
            'ב' => 2,
            'ג' => 3,
            'ד' => 4,
            'ה' => 5,
            'ו' => 6,
            'ז' => 7,
            'ח' => 8,
            'ט' => 9,
            'י' => 10,
            'כ' | 'ך' => 20,
            'ל' => 30,
            'מ' | 'ם' => 40,
            'נ' | 'ן' => 50,
            'ס' => 60,
            'ע' => 70,
            'פ' | 'ף' => 80,
            'צ' | 'ץ' => 90,
            'ק' => 100,
            'ר' => 200,
            'ש' => 300,
            'ת' => 400,
            _ => return None,
        };
        sum += v;
        n += 1;
    }
    (n > 0 && n <= 4).then_some(sum)
}

/// Every name of every book this module knows, as compared words, with the
/// book's kind, name and order. Longer names first.
fn names() -> &'static Vec<(Vec<String>, Kind, &'static str, usize)> {
    static N: OnceLock<Vec<(Vec<String>, Kind, &'static str, usize)>> = OnceLock::new();
    N.get_or_init(|| {
        let mut v = Vec::new();
        for (i, (name, other)) in BIBLE.iter().enumerate() {
            for n in std::iter::once(name).chain(other.iter()) {
                v.push((words(n), Kind::Bible, *name, i));
            }
        }
        for (i, (name, other)) in TRACTATES.iter().enumerate() {
            for n in std::iter::once(name).chain(other.iter()) {
                v.push((words(n), Kind::Bavli, *name, i));
            }
        }
        for (i, (name, other)) in SA_PARTS.iter().enumerate() {
            for n in std::iter::once(name).chain(other.iter()) {
                v.push((words(n), Kind::ShulchanAruch, *name, i));
            }
        }
        v.sort_by_key(|(w, ..)| std::cmp::Reverse(w.len()));
        v
    })
}

/// The book a reference's words start with: its kind, name, order, and how
/// many words its name took.
fn book_at(ws: &[String]) -> Option<(Kind, &'static str, usize, usize)> {
    names().iter().find(|(n, ..)| ws.len() >= n.len() && ws[..n.len()] == n[..]).map(|(n, k, name, i)| (*k, *name, *i, n.len()))
}

/// The order of a kind of book among the others in the index of sources.
fn kind_order(k: Kind) -> usize {
    match k {
        Kind::Bible => 0,
        Kind::Mishnah => 1,
        Kind::Bavli => 2,
        Kind::Yerushalmi => 3,
        Kind::ShulchanAruch => 4,
    }
}

/// Reads one reference ("בראשית א, ג", "שבת כא.", "שם ה"). `last` is the
/// reference before it, for "שם".
fn parse_ref(raw: &str, last: Option<&SourceRef>) -> Option<SourceRef> {
    let raw = raw.trim();
    // Words such as "ועיין", "ראה" before the book.
    let mut tokens: Vec<&str> = raw.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).collect();
    while let Some(t) = tokens.first() {
        let w = norm_word(t);
        if matches!(w.as_str(), "עיינ" | "ועיינ" | "ע" | "וע" | "עי" | "ועי" | "ראה" | "וראה" | "עוד" | "ועוד" | "כמו" | "כמש" | "עיי" | "ועיי") {
            tokens.remove(0);
        } else {
            break;
        }
    }
    let ws: Vec<String> = tokens.iter().map(|t| norm_word(t.trim_end_matches(['.', ':', ';']))).collect();
    let first = ws.first()?;
    let (mut kind, book, order, used) = if first == "שמ" {
        let l = last?;
        (l.kind, leak(&l.book), l.book_order, 1)
    } else if first == "משנה" || first == "ירושלמי" || first == "ירוש" {
        let (k, name, i, n) = book_at(&ws[1..])?;
        if k != Kind::Bavli {
            return None;
        }
        (if first == "משנה" { Kind::Mishnah } else { Kind::Yerushalmi }, name, i, n + 1)
    } else if matches!(first.as_str(), "שוע" | "שולחנ" | "שלחנ") {
        let skip = if first == "שוע" { 1 } else { 2 };
        let (k, name, i, n) = book_at(ws.get(skip..)?)?;
        if k != Kind::ShulchanAruch {
            return None;
        }
        (k, name, i, n + skip)
    } else {
        book_at(&ws)?
    };
    let mut nums = Vec::new();
    let mut amud = 0u8;
    for (t, w) in tokens.iter().zip(ws.iter()).skip(used) {
        if w.is_empty() || FILLERS.iter().any(|f| norm_word(f) == *w) {
            continue;
        }
        if w == "עא" {
            amud = 1;
            continue;
        }
        if w == "עב" {
            amud = 2;
            continue;
        }
        // "פ״א", "מ״ב", "ס״ג", "ה״ד": a chapter, mishnah, se'if or halacha
        // by its first letter and the number.
        let mut cs = t.chars();
        let w = match (cs.next(), cs.next()) {
            (Some('פ' | 'מ' | 'ס' | 'ה' | 'ד'), Some('"' | '\u{05F4}')) if t.chars().count() > 2 => norm_word(&t.chars().skip(2).collect::<String>()),
            _ => w.clone(),
        };
        let Some(n) = parse_num(w.trim_end_matches(['.', ':'])) else { break };
        nums.push(n);
        if t.ends_with('.') && kind == Kind::Bavli {
            amud = 1;
        } else if t.ends_with(':') && kind == Kind::Bavli {
            amud = 2;
        }
    }
    // "(שם)" alone: the same place.
    if nums.is_empty() && first == "שמ" {
        let l = last?;
        nums = l.nums.clone();
        amud = l.amud;
    }
    // A tractate read as of the Mishnah when it has a chapter and a mishnah
    // and no folio side ("ברכות א, ב" is rare for the Gemara).
    if kind == Kind::Bavli && nums.len() == 2 && amud == 0 {
        kind = Kind::Mishnah;
    }
    let ok = match kind {
        Kind::Bible | Kind::Mishnah | Kind::Yerushalmi => !nums.is_empty() && nums.len() <= 2,
        Kind::Bavli => nums.len() == 1 && nums[0] >= 2,
        Kind::ShulchanAruch => !nums.is_empty() && nums.len() <= 2,
    };
    ok.then(|| SourceRef {
        id: String::new(),
        par: String::new(),
        part: String::new(),
        note: false,
        text: raw.to_string(),
        kind,
        book: book.to_string(),
        book_order: order,
        nums,
        amud,
        quote: String::new(),
    })
}

/// A book's name for "שם": the names are all `'static` already, found again.
fn leak(name: &str) -> &'static str {
    names().iter().find(|(.., n, _)| *n == name).map(|(.., n, _)| *n).unwrap_or("")
}

/// The words in quotation marks just before position `at` (a char index) of
/// `chars`, if the text before it ends with a closing quotation mark.
fn quote_before(chars: &[char], at: usize) -> String {
    let mut i = at;
    while i > 0 && chars[i - 1].is_whitespace() {
        i -= 1;
    }
    // A comma or a full stop between the quote and its source.
    if i > 0 && matches!(chars[i - 1], ',' | '.' | ':') {
        i -= 1;
    }
    if i == 0 || !matches!(chars[i - 1], '"' | '\u{201D}' | '\u{05F4}' | '\u{201C}') {
        return String::new();
    }
    let end = i - 1;
    let from = end.saturating_sub(600);
    // The opening mark: at the start of a word (gershayim inside a word, as
    // in רש״י, is not one).
    let mut j = end;
    while j > from {
        j -= 1;
        let c = chars[j];
        if matches!(c, '"' | '\u{201E}' | '\u{05F4}' | '\u{201C}' | '\u{201D}') && (j == 0 || !chars[j - 1].is_alphabetic()) {
            return chars[j + 1..end].iter().collect::<String>().trim().to_string();
        }
    }
    String::new()
}

/// Every source in the running text and the footnotes, in book order.
pub fn find(doc: &DocumentRoot) -> Vec<SourceRef> {
    let mut out: Vec<SourceRef> = Vec::new();
    for sec in &doc.sections {
        for f in sec.flows.iter().filter(|f| matches!(f.flow_type, FlowType::Main | FlowType::Footnote)) {
            for p in &f.paragraphs {
                let chars: Vec<char> = p.text.chars().collect();
                let mut i = 0;
                while i < chars.len() {
                    let close = match chars[i] {
                        '(' => ')',
                        '[' => ']',
                        _ => {
                            i += 1;
                            continue;
                        }
                    };
                    let Some(len) = chars[i + 1..].iter().take(120).position(|c| *c == close) else {
                        i += 1;
                        continue;
                    };
                    let inner: String = chars[i + 1..i + 1 + len].iter().collect();
                    let quote = quote_before(&chars, i);
                    for (k, part) in inner.split(';').enumerate() {
                        if let Some(mut r) = parse_ref(part, out.last()) {
                            r.id = format!("{}:{i}:{k}", p.id);
                            r.par = p.id.to_string();
                            r.part = sec.id.to_string();
                            r.note = f.flow_type == FlowType::Footnote;
                            if k == 0 {
                                r.quote = quote.clone();
                            }
                            out.push(r);
                        }
                    }
                    i += len + 2;
                }
            }
        }
    }
    out
}

/// The entries of the index of sources for `refs`: a main entry for each
/// book, and under it one for each place, marked at the reference itself.
pub fn index_entries(refs: &[SourceRef]) -> Vec<IndexEntry> {
    let mut books: Vec<IndexEntry> = Vec::new();
    let mut places: HashMap<(String, String), IndexEntry> = HashMap::new();
    for r in refs {
        let book_name = match r.kind {
            Kind::Mishnah => format!("משנה {}", r.book),
            Kind::Yerushalmi => format!("ירושלמי {}", r.book),
            Kind::ShulchanAruch => format!("שולחן ערוך {}", r.book),
            _ => r.book.clone(),
        };
        let book_id = format!("src:{book_name}");
        if !books.iter().any(|b| b.id == book_id) {
            books.push(IndexEntry {
                id: book_id.clone(),
                term: book_name.clone(),
                list: SOURCES.into(),
                sort: format!("{}.{:03}", kind_order(r.kind), r.book_order),
                ..Default::default()
            });
        }
        let place = r.place();
        let e = places.entry((book_id.clone(), place.clone())).or_insert_with(|| IndexEntry {
            id: format!("{book_id}:{place}"),
            term: place.clone(),
            parent: book_id.clone(),
            list: SOURCES.into(),
            sort: r.place_key(),
            ..Default::default()
        });
        let pl = IndexPlace { par: r.par.clone(), text: r.text.clone() };
        if !e.places.contains(&pl) {
            e.places.push(pl);
        }
    }
    let mut v = books;
    let mut subs: Vec<IndexEntry> = places.into_values().collect();
    subs.sort_by(|a, b| a.id.cmp(&b.id));
    v.extend(subs);
    v
}

// ------------------------------------------------------------------ check

/// A word as compared with the source: a name of God in any of its ways of
/// writing as one, and the letters ו and י (full and defective spelling)
/// left out.
fn skeleton(w: &str) -> String {
    if matches!(w, "יהוה" | "יקוק" | "ידוד" | "ה" | "יי" | "השמ") {
        return "@".into();
    }
    let w = if let Some(rest) = w.strip_prefix("אלק") { format!("אלה{rest}") } else { w.to_string() };
    let s: String = w.chars().filter(|c| *c != 'ו' && *c != 'י').collect();
    if s.is_empty() {
        w
    } else {
        s
    }
}

/// The text of a line from Otzaria without its HTML tags.
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => {
                tag = false;
                out.push(' ');
            }
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
}

/// Whether the quote is in the source's text: each part of it (parts are
/// split by "..." or "וגו׳"), in order, with the spelling differences
/// `skeleton` allows. Returns the share of its words found, 1.0 for all in
/// order.
pub fn quote_found(quote: &str, source: &str) -> f32 {
    let src: Vec<String> = words(&strip_tags(source)).iter().map(|w| skeleton(w)).collect();
    let q = quote.replace("...", "…");
    // Its parts, split at "…" and at "וגו׳", "וכו׳".
    let mut split: Vec<Vec<String>> = Vec::new();
    for seg in q.split('…') {
        let mut cur = Vec::new();
        for w in words(seg) {
            if matches!(w.as_str(), "וגו" | "וכו" | "וגומר" | "וכולי") {
                split.push(std::mem::take(&mut cur));
                continue;
            }
            cur.push(skeleton(&w));
        }
        split.push(cur);
    }
    let parts: Vec<Vec<String>> = split.into_iter().filter(|p| !p.is_empty()).collect();
    let total: usize = parts.iter().map(Vec::len).sum();
    if total == 0 {
        return 1.0;
    }
    let mut from = 0;
    let mut all = true;
    for p in &parts {
        let at = (from..src.len().saturating_sub(p.len() - 1)).find(|&i| src[i..i + p.len()] == p[..]);
        match at {
            Some(i) => from = i + p.len(),
            None => {
                all = false;
                break;
            }
        }
    }
    if all {
        return 1.0;
    }
    let found = parts.iter().flatten().filter(|w| src.contains(w)).count();
    (found as f32 / total as f32).min(0.99)
}

/// What Otzaria answered for one reference.
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(default)]
pub struct Answer {
    pub id: String,
    /// Found in Otzaria.
    pub ok: bool,
    /// The place as Otzaria names it ("בראשית א, ג").
    pub reference: String,
    /// The text of that place.
    pub text: String,
    /// Found only to the chapter or folio, not to the verse or line.
    pub rough: bool,
}

/// A checked reference, for the results list.
#[derive(Clone, Debug, Serialize)]
pub struct Checked {
    #[serde(flatten)]
    pub source: SourceRef,
    /// "match" | "differ" | "found" (no quote to compare) | "missing"
    /// (Otzaria has no such place) | "waiting" (no answer yet).
    pub status: String,
    pub reference: String,
    /// The text of the place in Otzaria.
    pub source_text: String,
    /// The share of the quote's words found in the source.
    pub score: f32,
}

#[derive(Default)]
struct Job {
    id: String,
    refs: Vec<SourceRef>,
    answers: HashMap<String, Answer>,
    done: bool,
}

fn job() -> &'static Mutex<Job> {
    static J: OnceLock<Mutex<Job>> = OnceLock::new();
    J.get_or_init(|| Mutex::new(Job::default()))
}

/// The port Keter listens on for the Otzaria plugin.
pub const PORT: u16 = 36917;
/// The Otzaria plugin's id.
pub const PLUGIN_ID: &str = "com.keterhasefer.sources";

/// Starts a new check of `refs`: they wait for the plugin to take them.
pub fn start(refs: Vec<SourceRef>) -> String {
    let id = tok_core::id::NodeId::new().to_string();
    let mut j = job().lock().unwrap_or_else(|e| e.into_inner());
    *j = Job { id: id.clone(), refs, answers: HashMap::new(), done: false };
    id
}

/// Keeps Otzaria's answers for the check `id`. None when it is not the
/// check waiting (an old one); else whether the check is done.
fn take_answers(id: &str, items: Vec<Answer>, done: bool) -> Option<bool> {
    let mut j = job().lock().unwrap_or_else(|e| e.into_inner());
    if id != j.id {
        return None;
    }
    for a in items {
        j.answers.insert(a.id.clone(), a);
    }
    j.done |= done;
    Some(j.done)
}

/// The check so far: every reference with its status.
pub fn results() -> (Vec<Checked>, bool) {
    let j = job().lock().unwrap_or_else(|e| e.into_inner());
    let list = j
        .refs
        .iter()
        .map(|r| {
            let a = j.answers.get(&r.id);
            let (status, score) = match a {
                None => ("waiting", 0.0),
                Some(a) if !a.ok => ("missing", 0.0),
                // No quote, or no text to compare it with (a PDF).
                Some(a) if r.quote.trim().is_empty() || a.text.trim().is_empty() => ("found", 1.0),
                Some(a) => {
                    let s = quote_found(&r.quote, &a.text);
                    (if s >= 1.0 { "match" } else { "differ" }, s)
                }
            };
            Checked {
                source: r.clone(),
                status: status.into(),
                reference: a.map(|a| a.reference.clone()).unwrap_or_default(),
                source_text: a.map(|a| strip_tags(&a.text).split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default(),
                score,
            }
        })
        .collect();
    (list, j.done)
}

/// Listens on this computer only, for the plugin, once for the whole run of
/// the program. Answers:
/// - `GET /keter/v1/ping`: that Keter is there;
/// - `GET /keter/v1/job`: the check waiting (id, and each reference with the
///   places to look for and its quote), or no id;
/// - `POST /keter/v1/results`: Otzaria's answers for the check `id`.
pub fn serve(app: AppHandle) -> Result<(), String> {
    static STARTED: OnceLock<Result<(), String>> = OnceLock::new();
    STARTED
        .get_or_init(|| {
            let l = TcpListener::bind(("127.0.0.1", PORT)).map_err(|e| format!("לא ניתן לפתוח את החיבור לאוצריא (פורט {PORT}): {e}"))?;
            std::thread::spawn(move || {
                for s in l.incoming().flatten() {
                    let app = app.clone();
                    std::thread::spawn(move || {
                        let _ = handle(s, &|done| {
                            let _ = app.emit("sources-checked", done);
                        });
                    });
                }
            });
            Ok(())
        })
        .clone()
}

/// The largest request taken: the answers for a few thousand references.
const MAX_BODY: usize = 8 << 20;

/// Answers one request; `answered` is told when answers came in, and
/// whether the check is done.
fn handle(mut s: TcpStream, answered: &dyn Fn(bool)) -> std::io::Result<()> {
    s.set_read_timeout(Some(std::time::Duration::from_secs(20)))?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let head_end = loop {
        let n = s.read(&mut tmp)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 16 << 10 {
            return reply(&mut s, 431, "{}");
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut first = head.lines().next().unwrap_or("").split_whitespace();
    let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let len: usize = head
        .lines()
        .find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim().parse().unwrap_or(0)))
        .unwrap_or(0);
    if len > MAX_BODY {
        return reply(&mut s, 413, "{}");
    }
    let mut body = buf[head_end..].to_vec();
    while body.len() < len {
        let n = s.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    match (method, path) {
        ("OPTIONS", _) => reply(&mut s, 204, ""),
        ("GET", "/keter/v1/ping") => reply(&mut s, 200, &serde_json::json!({ "app": "keter", "version": env!("CARGO_PKG_VERSION") }).to_string()),
        ("GET", "/keter/v1/job") => {
            let j = job().lock().unwrap_or_else(|e| e.into_inner());
            let body = if j.id.is_empty() || j.done {
                serde_json::json!({ "id": null })
            } else {
                serde_json::json!({
                    "id": j.id,
                    "refs": j.refs.iter().map(|r| serde_json::json!({ "id": r.id, "queries": r.queries(), "quote": r.quote })).collect::<Vec<_>>(),
                })
            };
            drop(j);
            reply(&mut s, 200, &body.to_string())
        }
        ("POST", "/keter/v1/results") => {
            #[derive(Deserialize)]
            struct In {
                id: String,
                items: Vec<Answer>,
                #[serde(default)]
                done: bool,
            }
            let Ok(inp) = serde_json::from_slice::<In>(&body) else { return reply(&mut s, 400, "{}") };
            let Some(done) = take_answers(&inp.id, inp.items, inp.done) else { return reply(&mut s, 409, "{}") };
            answered(done);
            reply(&mut s, 200, "{}")
        }
        _ => reply(&mut s, 404, "{}"),
    }
}

fn reply(s: &mut TcpStream, code: u16, body: &str) -> std::io::Result<()> {
    let text = match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        409 => "Conflict",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        _ => "Not Found",
    };
    let head = format!(
        "HTTP/1.1 {code} {text}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Content-Type\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes())?;
    s.write_all(body.as_bytes())?;
    s.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests that use the one check waiting take turns.
    static TURN: Mutex<()> = Mutex::new(());

    fn r(s: &str) -> SourceRef {
        parse_ref(s, None).unwrap_or_else(|| panic!("not read: {s}"))
    }

    #[test]
    fn numbers_in_letters() {
        assert_eq!(parse_num("טו"), Some(15));
        assert_eq!(parse_num("רנג"), Some(253));
        assert_eq!(parse_num("תשפז"), Some(787));
        assert_eq!(parse_num("12"), Some(12));
        assert_eq!(parse_num("שבת"), Some(702));
        assert_eq!(parse_num("abc"), None);
    }

    #[test]
    fn references_of_every_kind() {
        let a = r("בראשית א, ג");
        assert_eq!((a.kind, a.book.as_str(), a.nums.clone()), (Kind::Bible, "בראשית", vec![1, 3]));
        assert_eq!(a.place(), "א, ג");
        let b = r("שבת כא ע\"א");
        assert_eq!((b.kind, b.nums.clone(), b.amud), (Kind::Bavli, vec![21], 1));
        assert_eq!(b.place(), "כא ע״א");
        let c = r("ב\"מ נט:");
        assert_eq!((c.kind, c.book.as_str(), c.nums.clone(), c.amud), (Kind::Bavli, "בבא מציעא", vec![59], 2));
        let d = r("שו\"ע או\"ח סי' רנג סעי' ב");
        assert_eq!((d.kind, d.book.as_str(), d.nums.clone()), (Kind::ShulchanAruch, "אורח חיים", vec![253, 2]));
        let e = r("או״ח סימן תרע");
        assert_eq!((e.kind, e.nums.clone()), (Kind::ShulchanAruch, vec![670]));
        let f = r("משנה ברכות פ\"א מ\"ב");
        assert_eq!((f.kind, f.nums.clone()), (Kind::Mishnah, vec![1, 2]));
        let g = r("תהילים קיט, קה");
        assert_eq!((g.book.as_str(), g.nums.clone()), ("תהלים", vec![119, 105]));
        let h = r("שמואל א' טז, ז");
        assert_eq!((h.book.as_str(), h.nums.clone()), ("שמואל א", vec![16, 7]));
        let i = r("ועיין דברים ו, ה");
        assert_eq!(i.book, "דברים");
        // Not a source.
        assert!(parse_ref("כמובא לעיל", None).is_none());
        assert!(parse_ref("שבת", None).is_none());
        // "שם": the book before.
        let j = parse_ref("שם ה", Some(&a)).unwrap();
        assert_eq!((j.book.as_str(), j.nums.clone()), ("בראשית", vec![5]));
    }

    #[test]
    fn quote_before_a_reference() {
        let t: Vec<char> = "וכתיב \"בראשית ברא אלהים\" (בראשית א, א) ועוד".chars().collect();
        let at = t.iter().position(|c| *c == '(').unwrap();
        assert_eq!(quote_before(&t, at), "בראשית ברא אלהים");
        let t: Vec<char> = "כדברי רש״י שם (בראשית א, א)".chars().collect();
        let at = t.iter().position(|c| *c == '(').unwrap();
        assert_eq!(quote_before(&t, at), "");
    }

    #[test]
    fn quotes_compared_with_their_source() {
        let src = "<b>בְּרֵאשִׁית</b> בָּרָא אֱלֹהִים אֵת הַשָּׁמַיִם וְאֵת הָאָרֶץ׃";
        assert_eq!(quote_found("בראשית ברא אלקים", src), 1.0);
        assert_eq!(quote_found("בראשית ברא ... את הארץ", src), 1.0);
        assert_eq!(quote_found("בראשית ברא אלהים וגו'", src), 1.0);
        assert!(quote_found("בראשית עשה אלהים", src) < 1.0);
        // Full and defective spelling.
        assert_eq!(quote_found("ויאמר", "וַיֹּאמֶר"), 1.0);
        assert_eq!(quote_found("ויאמר ה'", "וַיֹּאמֶר יְהוָה"), 1.0);
    }

    #[test]
    fn answers_from_otzaria_give_each_source_its_status() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let mk = |id: &str, s: &str, quote: &str| {
            let mut x = r(s);
            x.id = id.into();
            x.quote = quote.into();
            x
        };
        let id = start(vec![mk("1", "בראשית א, א", "בראשית ברא אלהים"), mk("2", "בראשית א, א", "בראשית עשה אלהים"), mk("3", "שבת קסא.", ""), mk("4", "שמות ג, ב", "")]);
        let ans = |i: &str, ok: bool| Answer { id: i.into(), ok, reference: "בראשית א, א".into(), text: "בְּרֵאשִׁית בָּרָא אֱלֹהִים אֵת הַשָּׁמַיִם".into(), rough: false };
        assert_eq!(take_answers("old", vec![ans("1", true)], true), None);
        assert_eq!(take_answers(&id, vec![ans("1", true), ans("2", true), ans("3", false)], false), Some(false));
        let (list, done) = results();
        let st: Vec<&str> = list.iter().map(|c| c.status.as_str()).collect();
        assert_eq!((st, done), (vec!["match", "differ", "missing", "waiting"], false));
        assert_eq!(take_answers(&id, vec![ans("4", true)], true), Some(true));
        assert_eq!(results().0[3].status, "found");
    }

    /// The plugin's side, over HTTP: it takes the check and sends answers.
    #[test]
    fn the_plugin_takes_the_check_and_answers_over_http() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let _ = handle(s, &|_| {});
            }
        });
        let ask = |req: String| -> String {
            let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
            c.write_all(req.as_bytes()).unwrap();
            let mut out = String::new();
            c.read_to_string(&mut out).unwrap();
            out
        };
        let mut x = r("בראשית א, א");
        x.id = "q1".into();
        let id = start(vec![x]);
        let got = ask("GET /keter/v1/job HTTP/1.1\r\nHost: x\r\n\r\n".into());
        assert!(got.starts_with("HTTP/1.1 200"), "{got}");
        let body: serde_json::Value = serde_json::from_str(got.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["id"], serde_json::json!(id));
        assert_eq!(body["refs"][0]["queries"][0], "בראשית א א");
        let post = serde_json::json!({ "id": id, "items": [{ "id": "q1", "ok": true, "reference": "בראשית א, א", "text": "בראשית ברא" }], "done": true }).to_string();
        let got = ask(format!("POST /keter/v1/results HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{post}", post.len()));
        assert!(got.starts_with("HTTP/1.1 200"), "{got}");
        assert_eq!(results().0[0].status, "found");
        // Done: no check waits any more.
        let got = ask("GET /keter/v1/job HTTP/1.1\r\n\r\n".into());
        assert!(got.contains("\"id\":null"));
        assert!(ask("GET /other HTTP/1.1\r\n\r\n".into()).starts_with("HTTP/1.1 404"));
    }

    #[test]
    fn an_index_of_sources_by_book_and_place() {
        let mut a = r("בראשית א, ג");
        a.par = "p1".into();
        let mut b = r("שמות ב, ד");
        b.par = "p2".into();
        let mut c = r("בראשית א, ג");
        c.par = "p3".into();
        let e = index_entries(&[b, a, c]);
        let books: Vec<&str> = e.iter().filter(|x| x.parent.is_empty()).map(|x| x.term.as_str()).collect();
        assert_eq!(books, vec!["שמות", "בראשית"]);
        let gen = e.iter().find(|x| x.term == "בראשית").unwrap();
        assert!(gen.sort < e.iter().find(|x| x.term == "שמות").unwrap().sort);
        let sub = e.iter().find(|x| x.parent == gen.id).unwrap();
        assert_eq!(sub.term, "א, ג");
        assert_eq!(sub.places.len(), 2);
    }
}
