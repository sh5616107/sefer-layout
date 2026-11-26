//! Proofreading (spec 7): checks specific to Hebrew religious books.
//! Spelling and the divine-name check are off unless enabled in settings.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tok_core::normalizer::HebrewNormalizer;

use crate::cmds::schedule;
use crate::meta::text_hash;
use crate::AppState;

#[derive(Serialize, Clone)]
pub struct ProofItem {
    id: String,
    kind: String,
    par_id: String,
    part_id: String,
    part_name: String,
    page: Option<usize>,
    start: usize,
    end: usize,
    context: String,
    message: String,
    suggestion: Option<String>,
}

#[derive(Serialize)]
pub struct ProofReport {
    items: Vec<ProofItem>,
    spelling_available: bool,
    ignored: usize,
}

fn is_he(c: char) -> bool {
    ('\u{05D0}'..='\u{05EA}').contains(&c)
}
fn is_mark(c: char) -> bool {
    ('\u{0591}'..='\u{05C7}').contains(&c)
}
fn is_vowel(c: char) -> bool {
    ('\u{05B0}'..='\u{05BB}').contains(&c) || c == '\u{05C7}'
}

fn ctx(chars: &[char], a: usize, e: usize) -> String {
    let from = a.saturating_sub(24);
    let to = (e + 24).min(chars.len());
    chars[from..to].iter().collect()
}

#[derive(Deserialize, Default)]
pub struct ProofOpts {
    #[serde(default)]
    spelling: bool,
    #[serde(default)]
    divine: bool,
}

#[tauri::command]
pub fn proof_run(opts: ProofOpts, st: State<'_, AppState>) -> Result<ProofReport, String> {
    let mut g = st.0.book.lock().map_err(|e| e.to_string())?;
    let b = g.as_mut().ok_or("אין ספר פתוח")?;
    let ignored: std::collections::HashSet<&String> = b.meta.ignored.iter().collect();
    let mut page_of: HashMap<String, usize> = HashMap::new();
    if let Some(l) = &b.layout {
        for p in &l.pages {
            for f in &p.frames {
                for ln in &f.lines {
                    if let Some(id) = ln.paragraph_id {
                        page_of.entry(id.to_string()).or_insert(p.page_index);
                    }
                }
            }
        }
    }
    let mut items: Vec<ProofItem> = Vec::new();
    let mut n_ignored = 0usize;
    for sec in &b.root.sections {
        let pm = b.part_meta(sec);
        if matches!(pm.kind.as_str(), "cover" | "toc") {
            continue;
        }
        let Some(flow) = sec.main_flow() else { continue };
        for p in &flow.paragraphs {
            let ch: Vec<char> = p.text.chars().collect();
            if ch.is_empty() {
                continue;
            }
            let has_niqqud = ch.iter().any(|c| is_vowel(*c));
            let pid = p.id.to_string();
            let mut push = |kind: &str, a: usize, e: usize, message: &str, sugg: Option<String>| {
                let slice: String = ch[a..e.min(ch.len())].iter().collect();
                let id = format!("{kind}:{pid}:{a}:{:x}", text_hash(&slice));
                if ignored.contains(&id) {
                    n_ignored += 1;
                    return;
                }
                items.push(ProofItem {
                    id,
                    kind: kind.into(),
                    par_id: pid.clone(),
                    part_id: sec.id.to_string(),
                    part_name: sec.name.clone(),
                    page: page_of.get(&pid).copied(),
                    start: a,
                    end: e,
                    context: ctx(&ch, a, e),
                    message: message.into(),
                    suggestion: sugg,
                });
            };

            // Paired punctuation, and pairs written the wrong way round.
            for (open, close, name) in [('(', ')', "סוגריים"), ('[', ']', "סוגריים מרובעים"), ('{', '}', "סוגריים מסולסלים")] {
                let (lone, rev) = bracket_pairs(&ch, open, close);
                for (a, e) in rev {
                    let mut fixed: Vec<char> = ch[a..=e].to_vec();
                    fixed[0] = open;
                    fixed[e - a] = close;
                    push("reversed", a, e + 1, &format!("{name} הפוכים: הסוגר בא לפני הפותח"), Some(fixed.into_iter().collect()));
                }
                for (i, opened) in lone {
                    push("pairs", i, i + 1, &format!("{name} {}", if opened { "שנפתחו ולא נסגרו" } else { "שנסגרו ולא נפתחו" }), None);
                }
            }
            let quotes: Vec<usize> = ch.iter().enumerate().filter(|(i, c)| (**c == '"' || **c == '\u{201C}' || **c == '\u{201D}') && !(*i > 0 && is_he(ch[*i - 1]) && *i + 1 < ch.len() && is_he(ch[*i + 1]))).map(|(i, _)| i).collect();
            if quotes.len() % 2 == 1 {
                let i = quotes[quotes.len() - 1];
                push("pairs", i, i + 1, "מירכאות שלא נסגרו", None);
            }

            // Spaces and punctuation.
            let mut i = 0;
            while i < ch.len() {
                if ch[i] == ' ' && i + 1 < ch.len() && ch[i + 1] == ' ' {
                    let a = i;
                    while i < ch.len() && ch[i] == ' ' {
                        i += 1;
                    }
                    push("spaces", a, i, "רווחים כפולים", Some(" ".into()));
                    continue;
                }
                if ch[i] == ' ' && i + 1 < ch.len() && matches!(ch[i + 1], ',' | '.' | ';' | ':' | '!' | '?') {
                    push("spaces", i, i + 1, "רווח לפני סימן פיסוק", Some(String::new()));
                }
                if matches!(ch[i], ',' | ';' | ':') && i + 1 < ch.len() && ch[i + 1] != ' ' && !ch[i + 1].is_ascii_digit() && !matches!(ch[i + 1], ')' | '"' | '״' | '”' | ',' | '.') {
                    push("spaces", i, i + 1, "חסר רווח אחרי סימן פיסוק", Some(format!("{} ", ch[i])));
                }
                if i + 1 < ch.len() && ch[i] == ch[i + 1] && matches!(ch[i], ',' | ';' | ':') {
                    push("spaces", i, i + 2, "סימן פיסוק כפול", Some(ch[i].to_string()));
                    i += 1;
                }
                i += 1;
            }
            if ch.last() == Some(&' ') {
                push("spaces", ch.len() - 1, ch.len(), "רווח בסוף הפסקה", Some(String::new()));
            }

            // Geresh and gershayim.
            for i in 1..ch.len().saturating_sub(1) {
                if ch[i] == '"' && is_he(base_before(&ch, i)) && is_he(ch[i + 1]) {
                    push("geresh", i, i + 1, "מירכאות רגילות בראשי תיבות. הצורה העברית היא גרשיים (״)", Some("״".into()));
                } else if ch[i] == '\'' && is_he(base_before(&ch, i)) {
                    push("geresh", i, i + 1, "אפוסטרוף רגיל אחרי אות עברית. הצורה העברית היא גרש (׳)", Some("׳".into()));
                }
            }
            if matches!(ch.last(), Some('\'')) && ch.len() > 1 && is_he(base_before(&ch, ch.len() - 1)) {
                let i = ch.len() - 1;
                push("geresh", i, i + 1, "אפוסטרוף רגיל אחרי אות עברית. הצורה העברית היא גרש (׳)", Some("׳".into()));
            }

            // Hyphen instead of maqaf in pointed text.
            if has_niqqud {
                for i in 1..ch.len().saturating_sub(1) {
                    if ch[i] == '-' && (is_he(ch[i - 1]) || is_mark(ch[i - 1])) && is_he(ch[i + 1]) {
                        push("maqaf", i, i + 1, "מקף רגיל בטקסט מנוקד. מקף עליון (־) מתאים לטקסט עם ניקוד", Some("־".into()));
                    }
                }
            }

            // Broken niqqud.
            let mut i = 0;
            while i < ch.len() {
                if is_mark(ch[i]) && (i == 0 || (!is_he(ch[i]) && !is_he(ch[i - 1]) && !is_mark(ch[i - 1]))) {
                    push("niqqud", i, i + 1, "סימן ניקוד בלי אות בסיס", Some(String::new()));
                    i += 1;
                    continue;
                }
                if is_he(ch[i]) {
                    let mut j = i + 1;
                    let mut vowels = 0;
                    while j < ch.len() && is_mark(ch[j]) {
                        if is_vowel(ch[j]) {
                            vowels += 1;
                        }
                        j += 1;
                    }
                    if vowels >= 2 && !(ch[i + 1..j].contains(&'\u{05B7}') && ch[i + 1..j].contains(&'\u{05B8}') && false) {
                        push("niqqud", i, j, "שני סימני ניקוד על אות אחת", None);
                    }
                    i = j;
                    continue;
                }
                i += 1;
            }

            // The divine name written out (optional).
            if opts.divine {
                let stripped = HebrewNormalizer::strip_niqqud(&p.text);
                let sc: Vec<char> = stripped.chars().collect();
                let needle: Vec<char> = "יהוה".chars().collect();
                if sc.len() >= 4 && ch.len() == sc.len() {
                    for i in 0..=sc.len() - 4 {
                        if sc[i..i + 4] == needle[..] && (i == 0 || !is_he(sc[i - 1])) && (i + 4 == sc.len() || !is_he(sc[i + 4])) {
                            push("divine", i, i + 4, "שם ה׳ כתוב במלואו", Some("ה׳".into()));
                        }
                    }
                }
            }
        }
    }
    items.sort_by(|a, b| a.page.cmp(&b.page).then(a.start.cmp(&b.start)));
    let _ = opts.spelling;
    Ok(ProofReport { items, spelling_available: false, ignored: n_ignored })
}

/// The brackets of one kind that have no partner, and the pairs written the
/// wrong way round: a closing bracket with no opener before it, then an
/// opening one with no closer after it, and no other lone bracket between
/// them (")מקור(" for "(מקור)", as text copied from some programs comes).
/// Returns the lone ones (index, whether it opens) and the reversed pairs
/// (index of the closer, index of the opener).
fn bracket_pairs(ch: &[char], open: char, close: char) -> (Vec<(usize, bool)>, Vec<(usize, usize)>) {
    let mut stack: Vec<usize> = Vec::new();
    let mut lone: Vec<(usize, bool)> = Vec::new();
    for (i, c) in ch.iter().enumerate() {
        if *c == open {
            stack.push(i);
        } else if *c == close && stack.pop().is_none() {
            lone.push((i, false));
        }
    }
    lone.extend(stack.into_iter().map(|i| (i, true)));
    lone.sort_unstable();
    let mut rev = Vec::new();
    let mut rest = Vec::new();
    let mut k = 0;
    while k < lone.len() {
        if k + 1 < lone.len() && !lone[k].1 && lone[k + 1].1 {
            rev.push((lone[k].0, lone[k + 1].0));
            k += 2;
        } else {
            rest.push(lone[k]);
            k += 1;
        }
    }
    (rest, rev)
}

fn base_before(ch: &[char], i: usize) -> char {
    let mut j = i;
    while j > 0 {
        j -= 1;
        if !is_mark(ch[j]) {
            return ch[j];
        }
    }
    ' '
}

#[derive(Deserialize)]
pub struct FixIn {
    par_id: String,
    start: usize,
    end: usize,
    with: String,
}

#[tauri::command]
pub fn proof_fix(fixes: Vec<FixIn>, app: AppHandle, st: State<'_, AppState>) -> Result<usize, String> {
    let n = {
        let mut g = st.0.book.lock().map_err(|e| e.to_string())?;
        let b = g.as_mut().ok_or("אין ספר פתוח")?;
        let mut by: HashMap<String, Vec<&FixIn>> = HashMap::new();
        for f in &fixes {
            by.entry(f.par_id.clone()).or_default().push(f);
        }
        let mut count = 0;
        b.edit(if fixes.len() > 1 { "תיקון הגהה (המוני)" } else { "תיקון הגהה" }, |root, _| {
            for s in root.sections.iter_mut() {
                for f in s.flows.iter_mut() {
                    for p in f.paragraphs.iter_mut() {
                        let Some(list) = by.get(&p.id.to_string()) else { continue };
                        let mut list: Vec<&&FixIn> = list.iter().collect();
                        list.sort_by(|a, b| b.start.cmp(&a.start));
                        let mut chars: Vec<char> = p.text.chars().collect();
                        for fx in list {
                            if fx.start <= fx.end && fx.end <= chars.len() {
                                chars.splice(fx.start..fx.end, fx.with.chars());
                                count += 1;
                            }
                        }
                        p.text = chars.into_iter().collect();
                        p.spans.clear();
                    }
                }
            }
        });
        count
    };
    schedule(&app, &st.0);
    Ok(n)
}

#[tauri::command]
pub fn proof_ignore(ids: Vec<String>, st: State<'_, AppState>) -> Result<(), String> {
    let mut g = st.0.book.lock().map_err(|e| e.to_string())?;
    let b = g.as_mut().ok_or("אין ספר פתוח")?;
    b.meta.ignored.extend(ids);
    b.meta.ignored.sort();
    b.meta.ignored.dedup();
    b.sync_meta();
    b.dirty = true;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::bracket_pairs;

    #[test]
    fn finds_reversed_brackets() {
        let ch: Vec<char> = "כמו שכתוב )ברכות ב.( ועוד (שם) ".chars().collect();
        let (lone, rev) = bracket_pairs(&ch, '(', ')');
        assert!(lone.is_empty());
        assert_eq!(rev.len(), 1);
        let (a, e) = rev[0];
        assert_eq!(ch[a], ')');
        assert_eq!(ch[e], '(');
        // A bracket left open is not taken for half of a reversed pair.
        let ch: Vec<char> = "(שם ועוד".chars().collect();
        let (lone, rev) = bracket_pairs(&ch, '(', ')');
        assert_eq!(lone, vec![(0, true)]);
        assert!(rev.is_empty());
        let ch: Vec<char> = "א) ב) ג".chars().collect();
        let (lone, rev) = bracket_pairs(&ch, '(', ')');
        assert_eq!(lone.len(), 2);
        assert!(rev.is_empty());
    }
}
