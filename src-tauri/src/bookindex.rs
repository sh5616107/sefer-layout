//! The book's index (מפתח עניינים): entries the user marks, found on the
//! pages of the laid-out book and printed as a generated part with their page
//! numbers.
//!
//! An entry is found in two ways: by its words, anywhere in the running text
//! and the footnotes (with the letters that join a Hebrew word in front, "ו",
//! "ה", "ב" and so on, when the book allows them), and by the places the user
//! marked by hand, each a paragraph and the words marked in it. Nothing is
//! written into the text itself, so the index never changes how a line is set.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use tok_core::id::NodeId;
use tok_typeset::geometry::PageLayoutBox;

/// The index settings and entries of a book (`UiMeta::index`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BookIndex {
    pub entries: Vec<IndexEntry>,
    /// The words at the head of the index ("": "מפתח עניינים").
    pub title: String,
    /// A large letter over the entries that begin with it.
    pub letters: bool,
    /// A word is found also with the letters that join it in front
    /// (ו, ה, ב, כ, ל, מ, ש).
    pub prefixes: bool,
    /// The words at the head of the index of sources ("": "מפתח מקורות").
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sources_title: String,
    /// Sources added to the index of sources by hand, for references it does
    /// not read by itself.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub manual: Vec<ManualSource>,
}

/// A source added by hand: the words marked in a paragraph, and the book and
/// the place they refer to.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ManualSource {
    pub par: String,
    pub text: String,
    pub book: String,
    pub place: String,
}

impl Default for BookIndex {
    fn default() -> Self {
        Self { entries: Vec::new(), title: String::new(), letters: true, prefixes: true, sources_title: String::new(), manual: Vec::new() }
    }
}

/// One line of the index.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct IndexEntry {
    pub id: String,
    /// The words printed in the index.
    pub term: String,
    /// The id of the entry this one is printed under ("": a main entry).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub parent: String,
    /// Words or phrases looked for everywhere in the book.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forms: Vec<String>,
    /// Places marked by hand.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<IndexPlace>,
    /// The index it is printed in: "" the index of subjects, "sources" the
    /// index of sources (see `sources`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub list: String,
    /// Its place among the entries beside it, when not by the alphabet (a
    /// book of the Bible by its order, a verse by its number).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sort: String,
}

/// The list of the index of sources.
pub const SOURCES: &str = "sources";

/// A place marked by hand: the words marked, in one paragraph.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct IndexPlace {
    pub par: String,
    pub text: String,
}

pub const TITLE_STYLE: &str = "index-title";
pub const LETTER_STYLE: &str = "index-letter";
pub const ENTRY_STYLE: &str = "index-entry";
pub const SUB_STYLE: &str = "index-sub";
/// A book in the index of sources.
pub const BOOK_STYLE: &str = "index-book";

/// Letters that may join a Hebrew word in front of it.
const PREFIX_LETTERS: &str = "ובהכלמש";
/// At most this many of them in front of one word ("ושכשהוא" is rare).
const PREFIX_MAX: usize = 3;

/// A word as it is compared: without vowel points and cantillation, without
/// geresh, gershayim and quotes, and with final letters as plain ones.
pub fn norm_word(w: &str) -> String {
    w.chars()
        .filter(|c| !('\u{0591}'..='\u{05C7}').contains(c) || *c == '\u{05BE}')
        .filter(|c| !matches!(c, '\u{05F3}' | '\u{05F4}' | '"' | '\'' | '\u{2019}' | '\u{201D}'))
        .map(|c| match c {
            'ך' => 'כ',
            'ם' => 'מ',
            'ן' => 'נ',
            'ף' => 'פ',
            'ץ' => 'צ',
            c => c,
        })
        .collect()
}

/// The words of a text, compared form (`norm_word`), in order. A maqaf and
/// any mark that is not a letter part the words.
pub fn words(text: &str) -> Vec<String> {
    text.split(|c: char| {
        !(c.is_alphanumeric() || ('\u{0591}'..='\u{05C7}').contains(&c) && c != '\u{05BE}' || matches!(c, '\u{05F3}' | '\u{05F4}' | '"' | '\''))
    })
    .map(norm_word)
    .filter(|w| !w.is_empty())
    .collect()
}

/// Whether a word of the text is the word `form`, alone or with letters that
/// join it in front.
fn word_is(word: &str, form: &str, prefixes: bool) -> bool {
    if word == form {
        return true;
    }
    if !prefixes {
        return false;
    }
    let Some(head) = word.strip_suffix(form) else { return false };
    let n = head.chars().count();
    n > 0 && n <= PREFIX_MAX && head.chars().all(|c| PREFIX_LETTERS.contains(c))
}

/// Where the phrase `form` (its words) starts in `words`, at every place.
fn find_phrase(words: &[(String, usize)], form: &[String], prefixes: bool) -> Vec<usize> {
    let mut out = Vec::new();
    if form.is_empty() || words.len() < form.len() {
        return out;
    }
    for i in 0..=words.len() - form.len() {
        if word_is(&words[i].0, &form[0], prefixes) && form[1..].iter().enumerate().all(|(k, f)| words[i + 1 + k].0 == *f) {
            out.push(i);
        }
    }
    out
}

/// The words of every paragraph on the pages, each with the page it is on,
/// in reading order. Pages of the parts in `skip_parts` (the index itself,
/// the table of contents, the title page) and the running heads are left out.
fn paragraph_words(pages: &[PageLayoutBox], page_part: &[String], skip_parts: &HashSet<String>) -> HashMap<NodeId, Vec<(String, usize)>> {
    let mut out: HashMap<NodeId, Vec<(String, usize)>> = HashMap::new();
    for (pi, p) in pages.iter().enumerate() {
        if page_part.get(pi).is_some_and(|id| skip_parts.contains(id)) {
            continue;
        }
        for f in &p.frames {
            if f.flow_id == "header" {
                continue;
            }
            for l in &f.lines {
                let Some(id) = l.paragraph_id else { continue };
                let v = out.entry(id).or_default();
                v.extend(words(&l.text).into_iter().map(|w| (w, pi)));
            }
        }
    }
    out
}

/// The pages each entry is found on (page indexes, in order), by entry id.
/// Also the places marked by hand whose paragraph is gone.
pub fn find_pages(index: &BookIndex, pages: &[PageLayoutBox], page_part: &[String], skip_parts: &HashSet<String>) -> (HashMap<String, Vec<usize>>, usize) {
    let pw = paragraph_words(pages, page_part, skip_parts);
    let mut found: HashMap<String, Vec<usize>> = HashMap::new();
    let mut lost = 0;
    for e in &index.entries {
        let mut set: BTreeSet<usize> = BTreeSet::new();
        for form in &e.forms {
            let f = words(form);
            if f.is_empty() {
                continue;
            }
            for ws in pw.values() {
                for i in find_phrase(ws, &f, index.prefixes) {
                    set.insert(ws[i].1);
                }
            }
        }
        for pl in &e.places {
            let Some(ws) = NodeId::from_string(&pl.par).ok().and_then(|id| pw.get(&id)) else {
                lost += 1;
                continue;
            };
            let f = words(&pl.text);
            match find_phrase(ws, &f, true).first() {
                Some(&i) => {
                    set.insert(ws[i].1);
                }
                // The words were changed: the paragraph's first page.
                None => {
                    if let Some(w) = ws.first() {
                        set.insert(w.1);
                    }
                }
            }
        }
        found.insert(e.id.clone(), set.into_iter().collect());
    }
    (found, lost)
}

/// Pages as printed: consecutive pages joined into a range ("טו-יז").
pub fn page_list(pages: &[usize], labels: &[String]) -> String {
    let label = |p: usize| labels.get(p).cloned().filter(|l| !l.is_empty()).unwrap_or_else(|| (p + 1).to_string());
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < pages.len() {
        let mut j = i;
        while j + 1 < pages.len() && pages[j + 1] == pages[j] + 1 {
            j += 1;
        }
        out.push(if j > i { format!("{}-{}", label(pages[i]), label(pages[j])) } else { label(pages[i]) });
        i = j + 1;
    }
    out.join(", ")
}

/// The order of the index: by the Hebrew alphabet, vowel points and final
/// letters aside.
fn sort_key(term: &str) -> String {
    // Brackets and marks before the first letter do not count.
    let t = norm_word(term.trim());
    t.trim_start_matches(|c: char| !c.is_alphanumeric()).to_string()
}

fn entry_key(e: &IndexEntry) -> String {
    if e.sort.is_empty() {
        sort_key(&e.term)
    } else {
        e.sort.clone()
    }
}

/// The letter an entry is listed under.
fn first_letter(term: &str) -> Option<char> {
    sort_key(term).chars().find(|c| c.is_alphabetic())
}

/// The lines of the index, each with its paragraph style, in order. An entry
/// not found on any page is left out, unless an entry under it was found.
pub fn lines(index: &BookIndex, list: &str, found: &HashMap<String, Vec<usize>>, labels: &[String]) -> Vec<(&'static str, String)> {
    let sources = list == SOURCES;
    let (own_title, default_title) = if sources { (&index.sources_title, "מפתח מקורות") } else { (&index.title, "מפתח עניינים") };
    let title = if own_title.trim().is_empty() { default_title } else { own_title.trim() };
    let mut out = vec![(TITLE_STYLE, title.to_string())];
    let entries: Vec<&IndexEntry> = index.entries.iter().filter(|e| e.list == list).collect();
    let ids: HashSet<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    let pages_of = |e: &IndexEntry| found.get(&e.id).map(Vec::as_slice).unwrap_or(&[]);
    let mut mains: Vec<&IndexEntry> = entries.iter().copied().filter(|e| e.parent.is_empty() || !ids.contains(e.parent.as_str())).collect();
    mains.sort_by_key(|e| entry_key(e));
    let mut letter = None;
    for m in mains {
        let mut subs: Vec<&IndexEntry> = entries.iter().copied().filter(|e| e.parent == m.id && !pages_of(e).is_empty()).collect();
        subs.sort_by_key(|e| entry_key(e));
        let own = pages_of(m);
        if own.is_empty() && subs.is_empty() {
            continue;
        }
        let l = first_letter(&m.term);
        if index.letters && !sources && l.is_some() && l != letter {
            letter = l;
            out.push((LETTER_STYLE, l.map(String::from).unwrap_or_default()));
        }
        let term = crate::layout::one_line(&m.term);
        let style = if sources { BOOK_STYLE } else { ENTRY_STYLE };
        out.push((style, if own.is_empty() { term } else { format!("{term} \u{2013} {}", page_list(own, labels)) }));
        for s in subs {
            out.push((SUB_STYLE, format!("{} \u{2013} {}", crate::layout::one_line(&s.term), page_list(pages_of(s), labels))));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_drop_points_and_finals() {
        assert_eq!(words("בְּרֵאשִׁית בָּרָא, אֱלֹהִים"), vec!["בראשית", "ברא", "אלהימ"]);
        assert_eq!(words("בית־המקדש"), vec!["בית", "המקדש"]);
        assert_eq!(words("רש״י (שם)"), vec!["רשי", "שמ"]);
    }

    #[test]
    fn a_word_with_joining_letters() {
        assert!(word_is("ובשבת", "שבת", true));
        assert!(word_is("השבת", "שבת", true));
        assert!(!word_is("ובשבת", "שבת", false));
        // Not every word that ends the same is the word.
        assert!(!word_is("תשבת", "שבת", true));
        assert!(!word_is("ושכשהשבת", "שבת", true));
    }

    #[test]
    fn a_phrase_across_words() {
        let ws: Vec<(String, usize)> = words("וזמן קריאת שמע של שחרית").into_iter().map(|w| (w, 3)).collect();
        assert_eq!(find_phrase(&ws, &words("קריאת שמע"), true), vec![1]);
        assert_eq!(find_phrase(&ws, &words("שמע ישראל"), true), Vec::<usize>::new());
    }

    #[test]
    fn page_ranges() {
        let labels: Vec<String> = ["א", "ב", "ג", "ד", "ה", "ו"].iter().map(|s| s.to_string()).collect();
        assert_eq!(page_list(&[0, 2, 3, 4], &labels), "א, ג-ה");
        assert_eq!(page_list(&[5], &labels), "ו");
    }

    #[test]
    fn lines_by_letter_with_subentries() {
        let e = |id: &str, term: &str, parent: &str| IndexEntry { id: id.into(), term: term.into(), parent: parent.into(), ..Default::default() };
        let index = BookIndex {
            entries: vec![e("1", "שבת", ""), e("2", "אבלות", ""), e("3", "הדלקת נרות", "1"), e("4", "ברכות", ""), e("5", "לא נמצא", "")],
            ..Default::default()
        };
        let labels: Vec<String> = (1..=20).map(|n| n.to_string()).collect();
        let found: HashMap<String, Vec<usize>> = [("1", vec![4, 5]), ("2", vec![0]), ("3", vec![9]), ("4", vec![2])]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        let got: Vec<(&str, String)> = lines(&index, "", &found, &labels);
        let want = vec![
            (TITLE_STYLE, "מפתח עניינים".to_string()),
            (LETTER_STYLE, "א".into()),
            (ENTRY_STYLE, "אבלות \u{2013} 1".into()),
            (LETTER_STYLE, "ב".into()),
            (ENTRY_STYLE, "ברכות \u{2013} 3".into()),
            (LETTER_STYLE, "ש".into()),
            (ENTRY_STYLE, "שבת \u{2013} 5-6".into()),
            (SUB_STYLE, "הדלקת נרות \u{2013} 10".into()),
        ];
        assert_eq!(got, want);
    }
}
