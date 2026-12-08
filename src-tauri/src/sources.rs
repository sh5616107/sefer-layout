//! Sources quoted in the book (מראי מקומות): found in the text, listed in an
//! index of sources, and checked against the books of Otzaria.
//!
//! A source is a reference in brackets that starts with the name of a book
//! this module knows: a book of the Bible ("(בראשית א, ג)"), a tractate of
//! the Babylonian Talmud ("(שבת כא ע״א)", "(שבת כא.)"), the Mishnah or the
//! Jerusalem Talmud ("(משנה ברכות א, ב)"), the Rambam ("(הל׳ ברכות פ״ה
//! ה״ב)"), or the Shulchan Aruch ("(או״ח סי׳ רנג סעי׳ ב)"). "(שם ה)" is the
//! book of the reference before it; "(דף לה ע״א)" is of the tractate named
//! just before it or referred to last, and "(סעי׳ ב)" of the last siman. A
//! source this module does not read is added by hand (`BookIndex::manual`).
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

use crate::bookindex::{norm_word, words, BookIndex, IndexEntry, IndexPlace, ManualSource, SOURCES};

/// The kind of a book, for how its places are read and its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Kind {
    Bible,
    Mishnah,
    Bavli,
    Yerushalmi,
    Rambam,
    ShulchanAruch,
    /// A book this module does not know, added by hand: its place is kept as
    /// written (`SourceRef::free`).
    Other,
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

/// The books (הלכות) of the Rambam's Mishneh Torah, each with other names.
const RAMBAM: &[(&str, &[&str])] = &[
    ("יסודי התורה", &["יסוה\"ת"]),
    ("דעות", &[]),
    ("תלמוד תורה", &["ת\"ת"]),
    ("עבודה זרה", &["ע\"ז", "עבודת כוכבים", "עכו\"ם"]),
    ("תשובה", &[]),
    ("קריאת שמע", &["ק\"ש"]),
    ("תפילה", &["תפלה", "תפילה וברכת כהנים"]),
    ("תפילין ומזוזה וספר תורה", &["תפילין", "תפלין", "מזוזה", "ספר תורה", "ס\"ת"]),
    ("ציצית", &[]),
    ("ברכות", &[]),
    ("מילה", &[]),
    ("שבת", &[]),
    ("עירובין", &["ערובין"]),
    ("שביתת עשור", &[]),
    ("שביתת יום טוב", &["יום טוב", "יו\"ט", "שביתת יו\"ט"]),
    ("חמץ ומצה", &["חמץ"]),
    ("שופר וסוכה ולולב", &["שופר", "סוכה", "לולב"]),
    ("שקלים", &[]),
    ("קידוש החודש", &["קידוה\"ח"]),
    ("תעניות", &["תענית"]),
    ("מגילה וחנוכה", &["מגילה", "חנוכה", "מגלה"]),
    ("אישות", &[]),
    ("גירושין", &["גרושין"]),
    ("יבום וחליצה", &["יבום"]),
    ("נערה בתולה", &[]),
    ("סוטה", &[]),
    ("איסורי ביאה", &["א\"ב"]),
    ("מאכלות אסורות", &["מאכ\"א"]),
    ("שחיטה", &[]),
    ("שבועות", &[]),
    ("נדרים", &[]),
    ("נזירות", &[]),
    ("ערכין וחרמין", &["ערכין"]),
    ("כלאים", &[]),
    ("מתנות עניים", &["מתנ\"ע"]),
    ("תרומות", &["תרומה"]),
    ("מעשרות", &[]),
    ("מעשר שני ונטע רבעי", &["מעשר שני", "מע\"ש"]),
    ("ביכורים", &["בכורים"]),
    ("שמיטה ויובל", &["שמיטה", "שמיטין ויובלות"]),
    ("בית הבחירה", &[]),
    ("כלי המקדש", &[]),
    ("ביאת המקדש", &["ביאת מקדש"]),
    ("איסורי המזבח", &["איסורי מזבח"]),
    ("מעשה הקרבנות", &[]),
    ("תמידין ומוספין", &["תמידין"]),
    ("פסולי המוקדשין", &[]),
    ("עבודת יום הכיפורים", &["עבודת יוה\"כ"]),
    ("מעילה", &[]),
    ("קרבן פסח", &[]),
    ("חגיגה", &[]),
    ("בכורות", &[]),
    ("שגגות", &[]),
    ("מחוסרי כפרה", &[]),
    ("תמורה", &[]),
    ("טומאת מת", &[]),
    ("פרה אדומה", &[]),
    ("טומאת צרעת", &[]),
    ("מטמאי משכב ומושב", &[]),
    ("שאר אבות הטומאות", &[]),
    ("טומאת אוכלין", &[]),
    ("כלים", &[]),
    ("מקוואות", &["מקואות"]),
    ("נזקי ממון", &[]),
    ("גניבה", &[]),
    ("גזילה ואבידה", &["גזילה", "גזלה", "אבידה"]),
    ("חובל ומזיק", &[]),
    ("רוצח ושמירת נפש", &["רוצח"]),
    ("מכירה", &[]),
    ("זכייה ומתנה", &["זכיה ומתנה", "זכיה"]),
    ("שכנים", &[]),
    ("שלוחין ושותפין", &["שלוחין"]),
    ("עבדים", &[]),
    ("שכירות", &[]),
    ("שאלה ופיקדון", &["שאלה ופקדון"]),
    ("מלווה ולווה", &["מלוה ולוה"]),
    ("טוען ונטען", &[]),
    ("נחלות", &[]),
    ("סנהדרין", &[]),
    ("עדות", &[]),
    ("ממרים", &[]),
    ("אבל", &["אבלות"]),
    ("מלכים ומלחמותיהם", &["מלכים"]),
];

/// Words in a reference that only say what the number after them is.
const FILLERS: &[&str] = &["פרק", "פסוק", "פס", "דף", "בדף", "סימן", "סי", "סעיף", "סעי", "הלכה", "הל", "הלכ", "משנה", "עמוד"];

/// Words after which a reference says no more of its place: a comment's
/// opening words (ד״ה), a sub-paragraph of a commentary (ס״ק), a heading.
const STOPS: &[&str] = &["דה", "בדה", "ובדה", "סק", "בסק", "אות", "ענפ", "הגה", "בהגה", "מדהר", "כלל", "ריש", "סופ", "בסופ"];

/// Words before the book that only lead to it ("ועיין", "לעיל").
const LEADS: &[&str] = &[
    "עיינ", "ועיינ", "ע", "וע", "עי", "ועי", "עיי", "ועיי", "ראה", "וראה", "עוד", "ועוד", "כמו", "כמש", "לעיל", "להלנ", "וכנ", "גמ", "בגמ", "גמרא", "בגמרא", "במשנה",
    "וכמבואר", "כמבואר", "מקורו", "ומקורו",
];

/// Numbers written as words, after "פרק".
const ORDINALS: &[(&str, u32)] =
    &[("ראשונ", 1), ("שני", 2), ("שלישי", 3), ("רביעי", 4), ("חמישי", 5), ("שישי", 6), ("ששי", 6), ("שביעי", 7), ("שמיני", 8), ("תשיעי", 9), ("עשירי", 10)];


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
    /// The place as written, for a book of `Kind::Other`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub free: String,
    /// Added by hand (`BookIndex::manual`): its place in that list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual: Option<usize>,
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
            Kind::Other => self.free.clone(),
            _ => n.join(", "),
        }
    }

    /// The book as the index prints it.
    pub fn book_title(&self) -> String {
        match self.kind {
            Kind::Mishnah => format!("משנה {}", self.book),
            Kind::Yerushalmi => format!("ירושלמי {}", self.book),
            Kind::ShulchanAruch => format!("שולחן ערוך {}", self.book),
            Kind::Rambam => format!("רמב״ם הלכות {}", self.book),
            _ => self.book.clone(),
        }
    }

    /// The order of the place within its book.
    fn place_key(&self) -> String {
        if self.kind == Kind::Other {
            return self.free.clone();
        }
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
            Kind::Rambam => vec![format!("רמב\"ם הלכות {} {}", self.book, n.join(" ")), format!("משנה תורה, הלכות {} {}", self.book, n.join(" "))],
            Kind::Other => vec![format!("{} {}", self.book, self.free)],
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
    let mut vals: Vec<u32> = Vec::new();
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
        vals.push(v);
    }
    // The letters of a number go from the largest down (טו and טז aside):
    // a word whose letters do not ("שבת", "סק") is not a number.
    let n = vals.len();
    let ordered = vals.windows(2).enumerate().all(|(i, p)| p[0] >= p[1] || (p[0] == 9 && matches!(p[1], 6 | 7) && i + 2 == n));
    (n > 0 && n <= 4 && ordered).then(|| vals.iter().sum())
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
        for (i, (name, other)) in RAMBAM.iter().enumerate() {
            for n in std::iter::once(name).chain(other.iter()) {
                v.push((words(n), Kind::Rambam, *name, i));
            }
        }
        v.sort_by_key(|(w, ..)| std::cmp::Reverse(w.len()));
        v
    })
}

/// The book a reference's words start with: its kind, name, order, and how
/// many words its name took.
fn book_at(ws: &[String]) -> Option<(Kind, &'static str, usize, usize)> {
    book_of(ws, |k| k != Kind::Rambam)
}

/// The first book of a kind `want` takes that `ws` start with.
fn book_of(ws: &[String], want: impl Fn(Kind) -> bool) -> Option<(Kind, &'static str, usize, usize)> {
    names().iter().find(|(n, k, ..)| want(*k) && ws.len() >= n.len() && ws[..n.len()] == n[..]).map(|(n, k, name, i)| (*k, *name, *i, n.len()))
}

/// The order of a kind of book among the others in the index of sources.
fn kind_order(k: Kind) -> usize {
    match k {
        Kind::Bible => 0,
        Kind::Mishnah => 1,
        Kind::Bavli => 2,
        Kind::Yerushalmi => 3,
        Kind::Rambam => 4,
        Kind::ShulchanAruch => 5,
        Kind::Other => 6,
    }
}

/// A first word as written and without the letters that join it in front
/// ("בברכות", "ובסי׳"), each a way to read it.
fn unprefixed(w: &str) -> Vec<String> {
    let cs: Vec<char> = w.chars().collect();
    let mut v = vec![w.to_string()];
    for k in 1..=2 {
        if cs.len() > k + 1 && cs[..k].iter().all(|c| "ובלמה".contains(*c)) {
            v.push(cs[k..].iter().collect());
        }
    }
    v
}

/// What a reference's numbers say so far.
#[derive(Default)]
struct Nums {
    nums: Vec<u32>,
    amud: u8,
    /// The first number is a chapter ("פרק", "פ״א"), not a folio.
    perek: bool,
    /// "דף" was written.
    daf: bool,
    /// The words after the book were no number ("שם אות ג", "שם א״א").
    halted: bool,
}

/// A number written after the letter of what it numbers ("פ״א", "מ״ב",
/// "הט״ו"): the number alone, where the kind of book writes it so.
fn lettered(t: &str, w: &str, kind: Kind, st: &mut Nums, side: bool) -> String {
    let gersh = |c: char| matches!(c, '"' | '\u{05F4}' | '\'' | '\u{05F3}' | '\u{201D}');
    let mut cs: Vec<char> = t.chars().collect();
    if kind == Kind::Rambam && cs.len() > 3 && cs[0] == 'ב' && cs[1] == 'פ' {
        cs.remove(0);
    }
    if cs.len() < 3 {
        return w.to_string();
    }
    let first = cs[0];
    let quoted = gersh(cs[1]);
    let ok = match kind {
        Kind::Rambam => matches!(first, 'פ' | 'ה') && cs[2..].iter().any(|c| gersh(*c)) || quoted && matches!(first, 'פ' | 'ה'),
        Kind::Mishnah | Kind::Yerushalmi => quoted && matches!(first, 'פ' | 'מ' | 'ה'),
        Kind::Bavli => quoted && ((first == 'פ' && st.nums.is_empty() && !st.daf && !side) || (matches!(first, 'מ' | 'ה') && st.perek && !st.nums.is_empty())),
        Kind::ShulchanAruch => quoted && first == 'ס' && st.nums.len() == 1,
        _ => false,
    };
    if !ok {
        return w.to_string();
    }
    if first == 'פ' {
        st.perek = true;
    }
    norm_word(&cs[1..].iter().collect::<String>())
}

/// Reads the numbers of a place from `tokens` (as written) and `ws` (the
/// same, compared form). False when the words say it is no source of a book
/// this module reads (a page of a printed edition, "עמ׳").
fn read_nums(tokens: &[&str], ws: &[String], kind: Kind, st: &mut Nums) -> bool {
    let side = ws.iter().any(|w| w == "עא" || w == "עב") || tokens.iter().any(|t| t.ends_with('.') || t.ends_with(':'));
    let mut after_perek = false;
    for (t, w) in tokens.iter().zip(ws.iter()) {
        if w.is_empty() {
            continue;
        }
        if w == "עמ" {
            return false;
        }
        if STOPS.contains(&w.as_str()) || kind == Kind::Bavli && st.amud != 0 {
            st.halted |= st.nums.is_empty();
            break;
        }
        if FILLERS.iter().any(|f| norm_word(f) == *w) {
            if w == "פרק" && st.nums.is_empty() {
                st.perek = true;
                after_perek = true;
            }
            if w == "דפ" {
                st.daf = true;
            }
            continue;
        }
        if w == "עא" {
            st.amud = 1;
            continue;
        }
        if w == "עב" {
            st.amud = 2;
            continue;
        }
        if after_perek {
            after_perek = false;
            if let Some((_, n)) = ORDINALS.iter().find(|(o, _)| o == w) {
                st.nums.push(*n);
                continue;
            }
        }
        let w = lettered(t, w, kind, st, side);
        let Some(n) = parse_num(w.trim_end_matches(['.', ':'])) else {
            st.halted |= st.nums.is_empty();
            break;
        };
        st.nums.push(n);
        if kind == Kind::Bavli {
            if t.ends_with('.') {
                st.amud = 1;
            } else if t.ends_with(':') {
                st.amud = 2;
            }
        }
    }
    true
}

/// Where the words name a book of the Rambam ("הל׳ ברכות", "מהל׳ שבת"): the
/// word "הלכות", the book, its order and how many words its name took.
fn rambam_at(ws: &[String]) -> Option<(usize, &'static str, usize, usize)> {
    (0..ws.len().min(4)).find_map(|m| {
        if !unprefixed(&ws[m]).iter().any(|c| matches!(c.as_str(), "הל" | "הלכ" | "הלכות")) {
            return None;
        }
        book_of(&ws[m + 1..], |k| k == Kind::Rambam).map(|(_, name, i, n)| (m, name, i, n))
    })
}

/// Reads one reference ("בראשית א, ג", "שבת כא.", "שם ה", "דף כא ע״א",
/// "הל׳ ברכות פ״ה ה״ב"). `before` are the references before it in the same
/// part: "שם" is the book of the last, and a folio, a siman or a se'if given
/// without a book are of the last tractate or part of the Shulchan Aruch.
fn parse_ref(raw: &str, before: &[SourceRef]) -> Option<SourceRef> {
    let raw = raw.trim();
    let mut tokens: Vec<&str> = raw.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).collect();
    // "לעיל סי׳ ה", "להלן סעי׳ ב": a place in this very book.
    let mut within = false;
    while let Some(t) = tokens.first() {
        let w = norm_word(t);
        if !LEADS.contains(&w.as_str()) {
            break;
        }
        within |= matches!(w.as_str(), "לעיל" | "להלנ");
        tokens.remove(0);
    }
    let mut ws: Vec<String> = tokens.iter().map(|t| norm_word(t.trim_end_matches(['.', ':', ';']))).collect();
    // "מדה״ר": a folio of the Rif, not of the Gemara.
    if ws.iter().any(|w| w == "מדהר" || w == "בדפי" || w == "מדפי") {
        return None;
    }
    let first = ws.first()?.clone();
    let last = before.last();
    let last_of = |ks: &[Kind]| before.iter().rev().find(|r| ks.contains(&r.kind));
    let mut st = Nums::default();
    let (mut kind, book, order);
    if let Some((m, name, i, n)) = rambam_at(&ws) {
        // The numbers may come before the book too ("פ״א מהל׳ עירובין ה״ט").
        kind = Kind::Rambam;
        book = name.to_string();
        order = i;
        let pre: Vec<usize> = (0..m).filter(|k| !matches!(ws[*k].as_str(), "רמבמ" | "ברמבמ" | "ורמבמ")).collect();
        let pt: Vec<&str> = pre.iter().map(|k| tokens[*k]).collect();
        let pw: Vec<String> = pre.iter().map(|k| ws[*k].clone()).collect();
        if !read_nums(&pt, &pw, kind, &mut st) {
            return None;
        }
        let from = m + 1 + n;
        if !read_nums(&tokens[from..], &ws[from..], kind, &mut st) {
            return None;
        }
    } else {
        let mut head: Option<(Kind, String, usize, usize)> = None;
        if first == "שמ" {
            let l = last.filter(|l| l.kind != Kind::Other)?;
            head = Some((l.kind, l.book.clone(), l.book_order, 1));
        } else {
            for c in unprefixed(&first) {
                let mut w2 = ws.clone();
                w2[0] = c.clone();
                head = match c.as_str() {
                    "דפ" => last_of(&[Kind::Bavli, Kind::Mishnah]).map(|l| (Kind::Bavli, l.book.clone(), l.book_order, 0)),
                    "סי" | "סימנ" | "סעי" | "סעיפ" if !within => last_of(&[Kind::ShulchanAruch]).map(|l| {
                        if c.starts_with("סע") {
                            st.nums.extend(l.nums.first());
                        }
                        (Kind::ShulchanAruch, l.book.clone(), l.book_order, 0)
                    }),
                    "משנה" | "ירושלמי" | "ירוש" => book_at(&w2[1..])
                        .filter(|b| b.0 == Kind::Bavli)
                        .map(|(_, name, i, n)| (if c == "משנה" { Kind::Mishnah } else { Kind::Yerushalmi }, name.to_string(), i, n + 1)),
                    "שוע" | "שולחנ" | "שלחנ" => {
                        let skip = if c == "שוע" { 1 } else { 2 };
                        w2.get(skip..).and_then(book_at).filter(|b| b.0 == Kind::ShulchanAruch).map(|(k, name, i, n)| (k, name.to_string(), i, n + skip))
                    }
                    _ => book_at(&w2).map(|(k, name, i, n)| (k, name.to_string(), i, n)),
                };
                if head.is_some() {
                    ws = w2;
                    break;
                }
            }
        }
        let (k, b, i, used) = head?;
        kind = k;
        book = b;
        order = i;
        let bare = used == 0 || first == "שמ";
        // "ברכות שם": the place of the last reference to that book.
        if used > 0 && ws.get(used).is_some_and(|w| w == "שמ") {
            let l = before.iter().rev().find(|r| r.book == book && r.kind == kind)?;
            st.nums = l.nums.clone();
            st.amud = l.amud;
        } else if !read_nums(&tokens[used..], &ws[used..], kind, &mut st) {
            return None;
        }
        // "שם אות ג", "שם א״א ס״ק ב", "דף ... בהגה": of a commentary on it.
        if bare && st.halted {
            return None;
        }
    }
    // "(שם)" alone: the same place.
    if st.nums.is_empty() && first == "שמ" {
        let l = last?;
        st.nums = l.nums.clone();
        st.amud = l.amud;
    }
    // A tractate is of the Mishnah when its first number is a chapter, or
    // when it has a chapter and a mishnah and no folio side ("ברכות א, ב").
    if kind == Kind::Bavli && st.amud == 0 && !st.daf && (st.perek || st.nums.len() == 2) {
        kind = Kind::Mishnah;
    }
    if kind != Kind::Bavli {
        st.nums.truncate(2);
    }
    let ok = match kind {
        Kind::Bavli => st.nums.len() == 1 && (2..=180).contains(&st.nums[0]),
        Kind::Other => false,
        _ => !st.nums.is_empty(),
    };
    ok.then(|| SourceRef {
        id: String::new(),
        par: String::new(),
        part: String::new(),
        note: false,
        text: raw.to_string(),
        kind,
        book,
        book_order: order,
        nums: st.nums,
        amud: st.amud,
        quote: String::new(),
        free: String::new(),
        manual: None,
    })
}

/// One reference of the brackets at `at` of `chars`. A folio without its
/// tractate takes the tractate named just before the brackets ("בגמ׳ ברכות
/// (דף לה ע״א)"), and only then the last tractate referred to.
fn read_at(part: &str, chars: &[char], at: usize, before: &[SourceRef]) -> Option<SourceRef> {
    let rest: Vec<&str> = part.split_whitespace().skip_while(|t| LEADS.contains(&norm_word(t).as_str())).collect();
    if rest.first().is_some_and(|t| matches!(norm_word(t).as_str(), "דפ" | "בדפ")) {
        let prev: String = chars[at.saturating_sub(60)..at].iter().collect();
        let pw = words(&prev);
        let named = (0..pw.len()).rev().find_map(|s| {
            unprefixed(&pw[s]).into_iter().find_map(|c| {
                let mut w2 = pw[s..].to_vec();
                w2[0] = c;
                book_at(&w2).filter(|b| b.0 == Kind::Bavli)
            })
        });
        if let Some((_, name, ..)) = named {
            if let Some(mut r) = parse_ref(&format!("{name} {}", rest.join(" ")), before) {
                r.text = part.trim().to_string();
                return Some(r);
            }
        }
    }
    parse_ref(part, before)
}

/// The words in quotation marks just before position `at` (a char index) of
/// `chars`, if the text before it ends with a closing quotation mark: double
/// ("…") or single ('…', as many books quote a word or two).
fn quote_before(chars: &[char], at: usize) -> String {
    let mut i = at;
    while i > 0 && chars[i - 1].is_whitespace() {
        i -= 1;
    }
    // A comma or a full stop between the quote and its source.
    if i > 0 && matches!(chars[i - 1], ',' | '.' | ':') {
        i -= 1;
    }
    if i == 0 {
        return String::new();
    }
    let end = i - 1;
    let starts_word = |j: usize| j == 0 || !chars[j - 1].is_alphabetic();
    if matches!(chars[end], '"' | '\u{201D}' | '\u{05F4}' | '\u{201C}') {
        let from = end.saturating_sub(600);
        // The opening mark: at the start of a word (gershayim inside a word,
        // as in רש״י, is not one).
        let mut j = end;
        while j > from {
            j -= 1;
            if matches!(chars[j], '"' | '\u{201E}' | '\u{05F4}' | '\u{201C}' | '\u{201D}') && starts_word(j) {
                return chars[j + 1..end].iter().collect::<String>().trim().to_string();
            }
        }
        return String::new();
    }
    if matches!(chars[end], '\'' | '\u{2019}' | '\u{05F3}') && end > 0 && chars[end - 1].is_alphabetic() {
        // A geresh also ends a short word (סי׳, עי׳): the mark before it must
        // open a word, with no other geresh between them.
        let from = end.saturating_sub(300);
        let mut j = end;
        while j > from {
            j -= 1;
            if matches!(chars[j], '\'' | '\u{2018}' | '\u{2019}' | '\u{05F3}') {
                let q: String = chars[j + 1..end].iter().collect();
                return if starts_word(j) && chars.get(j + 1).is_some_and(|c| c.is_alphabetic()) { q.trim().to_string() } else { String::new() };
            }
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
                        if let Some(mut r) = read_at(part, &chars, i, &out) {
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

/// A source added by hand, read as a book this module knows when it can be
/// ("ברכות" and "לה ע״א"), or else kept as written. None when its paragraph
/// is no longer in the book.
pub fn manual_ref(m: &ManualSource, i: usize, doc: &DocumentRoot) -> Option<SourceRef> {
    let (sec, f, p) = doc.sections.iter().find_map(|s| s.flows.iter().find_map(|f| f.paragraphs.iter().find(|p| p.id.to_string() == m.par).map(|p| (s, f, p))))?;
    let book = crate::layout::one_line(&m.book).trim().to_string();
    let place = crate::layout::one_line(&m.place).trim().to_string();
    let mut r = parse_ref(&format!("{book} {place}"), &[]).unwrap_or_else(|| SourceRef {
        id: String::new(),
        par: String::new(),
        part: String::new(),
        note: false,
        text: String::new(),
        kind: Kind::Other,
        book: book.clone(),
        book_order: 0,
        nums: Vec::new(),
        amud: 0,
        quote: String::new(),
        free: place.clone(),
        manual: None,
    });
    r.id = format!("m{i}");
    r.par = m.par.clone();
    r.part = sec.id.to_string();
    r.note = f.flow_type == FlowType::Footnote;
    r.text = if m.text.trim().is_empty() { format!("{book} {place}") } else { m.text.trim().to_string() };
    r.manual = Some(i);
    if let Some(at) = p.text.find(m.text.trim()).filter(|_| !m.text.trim().is_empty()) {
        let chars: Vec<char> = p.text.chars().collect();
        let mut at = p.text[..at].chars().count();
        // The words marked may be inside the brackets.
        if at > 0 && matches!(chars[at - 1], '(' | '[') {
            at -= 1;
        }
        r.quote = quote_before(&chars, at);
    }
    Some(r)
}

/// Every source of the book: those found in the text and those added by hand.
pub fn all(doc: &DocumentRoot, index: &BookIndex) -> Vec<SourceRef> {
    let mut v = find(doc);
    v.extend(index.manual.iter().enumerate().filter_map(|(i, m)| manual_ref(m, i, doc)));
    v
}

/// The book and the place a marked reference is read as, offered when it is
/// added by hand ("" and the words, when they are not read).
pub fn guess(text: &str, doc: &DocumentRoot) -> (String, String) {
    let before = find(doc);
    let t = crate::layout::one_line(text);
    let t = t.trim().trim_matches(|c| matches!(c, '(' | ')' | '[' | ']')).trim();
    match parse_ref(t, &before) {
        Some(r) => (r.book_title(), r.place()),
        None => (String::new(), t.to_string()),
    }
}

/// Every book this module knows, by the name the index prints, in order.
pub fn known_books() -> Vec<String> {
    let mut v: Vec<String> = BIBLE.iter().map(|(n, _)| n.to_string()).collect();
    v.extend(TRACTATES.iter().map(|(n, _)| n.to_string()));
    v.extend(TRACTATES.iter().map(|(n, _)| format!("משנה {n}")));
    v.extend(TRACTATES.iter().map(|(n, _)| format!("ירושלמי {n}")));
    v.extend(RAMBAM.iter().map(|(n, _)| format!("רמב״ם הלכות {n}")));
    v.extend(SA_PARTS.iter().map(|(n, _)| format!("שולחן ערוך {n}")));
    v
}

/// The entries of the index of sources for `refs`: a main entry for each
/// book, and under it one for each place, marked at the reference itself.
pub fn index_entries(refs: &[SourceRef]) -> Vec<IndexEntry> {
    let mut books: Vec<IndexEntry> = Vec::new();
    let mut places: HashMap<(String, String), IndexEntry> = HashMap::new();
    for r in refs {
        let book_name = r.book_title();
        let book_id = format!("src:{book_name}");
        if !books.iter().any(|b| b.id == book_id) {
            books.push(IndexEntry {
                id: book_id.clone(),
                term: book_name.clone(),
                list: SOURCES.into(),
                sort: if r.kind == Kind::Other { format!("{}.{}", kind_order(r.kind), r.book) } else { format!("{}.{:03}", kind_order(r.kind), r.book_order) },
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
        parse_ref(s, &[]).unwrap_or_else(|| panic!("not read: {s}"))
    }

    #[test]
    fn numbers_in_letters() {
        assert_eq!(parse_num("טו"), Some(15));
        assert_eq!(parse_num("רנג"), Some(253));
        assert_eq!(parse_num("תשפז"), Some(787));
        assert_eq!(parse_num("12"), Some(12));
        assert_eq!(parse_num("שבת"), None);
        assert_eq!(parse_num("שני"), Some(360));
        assert_eq!(parse_num("סק"), None);
        assert_eq!(parse_num("טז"), Some(16));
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
        assert!(parse_ref("כמובא לעיל", &[]).is_none());
        assert!(parse_ref("שבת", &[]).is_none());
        // "שם": the book before.
        let j = parse_ref("שם ה", std::slice::from_ref(&a)).unwrap();
        assert_eq!((j.book.as_str(), j.nums.clone()), ("בראשית", vec![5]));
    }

    /// The ways the books write their references, as found in a real book.
    #[test]
    fn references_as_books_write_them() {
        // A number with the letter מ, ס or ה is a number in the Gemara.
        let a = r("ברכות מ\"ט ע\"א");
        assert_eq!((a.kind, a.nums.clone(), a.amud), (Kind::Bavli, vec![49], 1));
        assert_eq!(r("סוטה דף מ\"ג ע\"א").nums, vec![43]);
        // A chapter of the Mishnah, in letters or in words.
        let b = r("ברכות פרק שישי");
        assert_eq!((b.kind, b.nums.clone()), (Kind::Mishnah, vec![6]));
        assert_eq!(r("משנה ברכות פ\"א מ\"ב").nums, vec![1, 2]);
        // A page of a printed edition, a folio of the Rif, a comment: no source.
        assert!(parse_ref("ברכות עמ' שע\"ח", &[]).is_none());
        assert!(parse_ref("ברכות דף כ\"ה ע\"א מדה\"ר", &[]).is_none());
        // "דף" and "סעי׳" alone: the last tractate, the last siman.
        let prev = vec![r("ברכות לה ע\"א"), r("או\"ח סימן ר\"ב סעי' ג'")];
        let c = parse_ref("דף ל\"ו ע\"ב", &prev).unwrap();
        assert_eq!((c.book.as_str(), c.nums.clone(), c.amud), ("ברכות", vec![36], 2));
        let d = parse_ref("בסעי' ז'", &prev).unwrap();
        assert_eq!((d.kind, d.nums.clone()), (Kind::ShulchanAruch, vec![202, 7]));
        let e = parse_ref("סי' ר\"ו סעי' ה'", &prev).unwrap();
        assert_eq!(e.nums, vec![206, 5]);
        // "לעיל סי׳": a place in this book.
        assert!(parse_ref("לעיל סי' כ\"ז ענף ג'", &prev).is_none());
        // "שם" of a commentary is not the book before.
        assert!(parse_ref("שם אות צ\"א", &prev).is_none());
        let f = parse_ref("ברכות שם", &prev).unwrap();
        assert_eq!(f.nums, vec![35]);
        // More numbers than a place has: the first ones.
        assert_eq!(r("או\"ח סימן ר\"ב סעי' ג' ה'").nums, vec![202, 3]);
        // The Rambam, its numbers before or after the book.
        let g = r("הל' ברכות פ\"ה הט\"ו");
        assert_eq!((g.kind, g.book.as_str(), g.nums.clone()), (Kind::Rambam, "ברכות", vec![5, 15]));
        assert_eq!(g.book_title(), "רמב״ם הלכות ברכות");
        let h = r("פ\"א מהל' עירובין ה\"ט");
        assert_eq!((h.book.as_str(), h.nums.clone()), ("עירובין", vec![1, 9]));
        assert_eq!(r("בפי\"א מהל' תרומות").nums, vec![11]);
    }

    #[test]
    fn a_folio_takes_the_tractate_named_before_it() {
        let t: Vec<char> = "ובגמ' ברכות (דף ל\"ה ע\"א) מבואר".chars().collect();
        let at = t.iter().position(|c| *c == '(').unwrap();
        let r = read_at("דף ל\"ה ע\"א", &t, at, &[]).unwrap();
        assert_eq!((r.book.as_str(), r.nums.clone(), r.text.as_str()), ("ברכות", vec![35], "דף ל\"ה ע\"א"));
    }

    #[test]
    fn a_source_added_by_hand() {
        let mut doc = DocumentRoot::new("t");
        let mut sec = tok_core::model::SectionNode::new("גוף", "body");
        let p = tok_core::model::ParagraphNode::new(crate::book::next_index(None, None), "body", "כמ״ש \"ונשמרתם מאד\" (אג\"מ או\"ח ח\"א סי' ה)");
        let par = p.id.to_string();
        sec.main_flow_mut().unwrap().paragraphs.push(p);
        doc.sections.push(sec);
        let m = |book: &str, place: &str| ManualSource { par: par.clone(), text: "אג\"מ או\"ח ח\"א סי' ה".into(), book: book.into(), place: place.into() };
        let a = manual_ref(&m("אגרות משה", "או״ח ח״א סי׳ ה"), 0, &doc).unwrap();
        assert_eq!((a.kind, a.place(), a.book_title(), a.quote.as_str()), (Kind::Other, "או״ח ח״א סי׳ ה".to_string(), "אגרות משה".to_string(), "ונשמרתם מאד"));
        assert_eq!(a.queries()[0], "אגרות משה או״ח ח״א סי׳ ה");
        // A book the index knows is read as one.
        let b = manual_ref(&m("ברכות", "לה ע״א"), 1, &doc).unwrap();
        assert_eq!((b.kind, b.nums.clone(), b.amud, b.manual), (Kind::Bavli, vec![35], 1, Some(1)));
        let c = manual_ref(&m("שולחן ערוך אורח חיים", "סי׳ רב, א"), 2, &doc).unwrap();
        assert_eq!((c.kind, c.nums.clone()), (Kind::ShulchanAruch, vec![202, 1]));
        // Its paragraph gone: no source.
        let mut gone = m("ברכות", "ב");
        gone.par = "x".into();
        assert!(manual_ref(&gone, 3, &doc).is_none());
        let idx = index_entries(&[a]);
        assert_eq!(idx[0].term, "אגרות משה");
        assert_eq!(idx[1].term, "או״ח ח״א סי׳ ה");
    }

    #[test]
    fn quote_before_a_reference() {
        let t: Vec<char> = "וכתיב \"בראשית ברא אלהים\" (בראשית א, א) ועוד".chars().collect();
        let at = t.iter().position(|c| *c == '(').unwrap();
        assert_eq!(quote_before(&t, at), "בראשית ברא אלהים");
        let t: Vec<char> = "כדברי רש״י שם (בראשית א, א)".chars().collect();
        let at = t.iter().position(|c| *c == '(').unwrap();
        assert_eq!(quote_before(&t, at), "");
        // In single quotes; a geresh that ends a word is no quote.
        let q = |s: &str| {
            let t: Vec<char> = s.chars().collect();
            quote_before(&t, t.iter().position(|c| *c == '(').unwrap())
        };
        assert_eq!(q("ומברך 'בורא פרי העץ' (ברכות לה ע\"א)"), "בורא פרי העץ");
        assert_eq!(q("ומברך ׳שהכל׳, (או\"ח סי' רב)"), "שהכל");
        assert_eq!(q("כמבואר בסי' (או\"ח סי' רב)"), "");
        assert_eq!(q("ברכת 'שהכל' כמבואר בסי' (או\"ח סי' רב)"), "");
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
