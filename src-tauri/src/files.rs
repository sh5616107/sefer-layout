//! Opening, saving and the user's own settings (spec 9, 11).

use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tok_core::model::{DocumentModel, DocumentRoot};
use tok_storage::package::TokPackage;
use tok_typeset::font::FontManager;

use crate::book::{Book, Notice};
use crate::meta::{self, UiMeta};

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Recent {
    pub path: String,
    pub title: String,
    pub pages: usize,
    pub edited: String,
    pub author: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub recents: Vec<Recent>,
    pub last_book: Option<String>,
    pub mode: String,
    pub parts_width: f32,
    pub design_width: f32,
    pub unit: String,
    pub reading_size: f32,
    pub personal_dictionary: Vec<String>,
    pub proof_spelling: bool,
    pub proof_divine_name: bool,
    pub recent_reasons: Vec<String>,
    pub shortcuts: std::collections::HashMap<String, String>,
    /// The ornaments library: a folder of the user's own frames and ornaments.
    pub ornament_dir: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recents: Vec::new(),
            last_book: None,
            mode: "normal".into(),
            parts_width: 250.0,
            design_width: 280.0,
            unit: "mm".into(),
            reading_size: 18.0,
            personal_dictionary: Vec::new(),
            proof_spelling: false,
            proof_divine_name: false,
            recent_reasons: Vec::new(),
            shortcuts: Default::default(),
            ornament_dir: None,
        }
    }
}

pub fn load_settings(dir: &Path) -> Settings {
    std::fs::read_to_string(dir.join("settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(dir: &Path, s: &Settings) {
    let _ = std::fs::create_dir_all(dir);
    if let Ok(j) = serde_json::to_string_pretty(s) {
        let tmp = dir.join("settings.json.tmp");
        if std::fs::write(&tmp, j).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("settings.json"));
        }
    }
}

pub fn lock_path(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".lock");
    PathBuf::from(p)
}

const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;

/// Takes the book's lock: a hidden `<book>.tok.lock` beside the book that
/// tells another window the book is open here, so it opens it read-only.
/// The OS deletes it as soon as the handle closes, when the book is closed
/// or the program ends, even after a crash, so it never stays behind.
/// Returns None when another window holds it.
pub fn take_lock(path: &Path) -> Option<std::fs::File> {
    OpenOptions::new()
        .create(true)
        .write(true)
        .share_mode(0)
        .attributes(FILE_ATTRIBUTE_HIDDEN)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(lock_path(path))
        .ok()
}

/// Removes temporary files (`.<book>.tmp_<id>`) that a save left beside the
/// book when it was cut off midway: the program was closed or the computer
/// went down while saving. A save writes the whole book to such a file and
/// then puts it in the book's place, so the book itself is never half
/// written. Only files older than a few minutes go, so a save in progress
/// is never touched. Call it only while holding the book's lock.
pub fn clean_stale_temps(path: &Path) {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { return };
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let prefix = format!(".{name}.tmp_");
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let old = std::time::Duration::from_secs(10 * 60);
    for e in entries.flatten() {
        let fname = e.file_name();
        let Some(f) = fname.to_str() else { continue };
        if !f.starts_with(&prefix) {
            continue;
        }
        let stale = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > old);
        if stale {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

pub fn now_string() -> String {
    // Seconds since the epoch is enough; the interface formats it.
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().to_string())
        .unwrap_or_default()
}

pub struct Opened {
    pub book: Book,
    pub lock: Option<std::fs::File>,
}

pub fn open_path(path: &Path, catalog: &[crate::fonts::FontEntry]) -> Result<Opened, String> {
    let lock = take_lock(path);
    let readonly = lock.is_none();
    if !readonly {
        clean_stale_temps(path);
    }
    let (model, pkg) = TokPackage::open(path).map_err(|e| format!("{e}"))?;
    let root: DocumentRoot = model.root().clone();
    let m: UiMeta = meta::load(&root.metadata.document_settings);
    let mut fonts = FontManager::default();
    let mut families: Vec<String> = root.paragraph_styles.iter().map(|s| s.font_family.clone()).collect();
    families.push(m.design.body_font.clone());
    families.push(m.design.head_font.clone());
    families.extend(m.design.head_fonts.iter().filter(|f| !f.is_empty()).cloned());
    if !m.design.header_font.is_empty() {
        families.push(m.design.header_font.clone());
    }
    families.sort();
    families.dedup();
    let (stamps, missing) = crate::fonts::ensure(&mut fonts, catalog, &families);
    let old_stamps = m.fonts.clone();
    let old_engine = m.engine_version.clone();
    let mut book = Book::new(root, m, pkg, fonts);
    book.path = Some(path.to_path_buf());
    book.readonly = readonly;
    for f in &missing {
        book.notices.push(Notice {
            kind: "font-missing".into(),
            text: format!("הגופן ״{f}״ לא נמצא במחשב הזה. הוא הוחלף בגופן אחר, והעימוד עשוי להשתנות."),
        });
    }
    for s in &stamps {
        if let Some(o) = old_stamps.iter().find(|o| o.family == s.family) {
            if o.hash != s.hash && !missing.contains(&s.family) {
                book.notices.push(Notice {
                    kind: "font-changed".into(),
                    text: format!("הגופן ״{}״ במחשב הזה שונה מהגרסה שבה עומד הספר (גרסה אחרת). העימוד עשוי להשתנות.", s.family),
                });
            }
        }
    }
    if !old_engine.is_empty() && old_engine != crate::ENGINE_VERSION {
        book.notices.push(Notice {
            kind: "engine".into(),
            text: "גרסת התוכנה עודכנה מאז שהספר עומד, ייתכן שהעימוד ישתנה.".into(),
        });
    }
    book.meta.fonts = stamps;
    book.meta.engine_version = crate::ENGINE_VERSION.to_string();
    book.sync_meta();
    book.dirty = false;
    Ok(Opened { book, lock })
}

pub fn save_to(book: &mut Book, path: &Path) -> Result<(), String> {
    book.meta.engine_version = crate::ENGINE_VERSION.to_string();
    if let Some(l) = &book.layout {
        book.meta.last_page_count = l.pages.len();
    }
    book.sync_meta();
    let model = DocumentModel::new(book.root.clone());
    book.pkg.manifest.page_count = book.layout.as_ref().map_or(0, |l| l.pages.len() as u32);
    book.pkg
        .save_atomic(&model, path)
        .map_err(|e| format!("{e}"))
}

pub fn record_recent(settings: &mut Settings, book: &Book) {
    let Some(p) = &book.path else { return };
    let path = p.to_string_lossy().to_string();
    settings.recents.retain(|r| r.path != path);
    settings.recents.insert(
        0,
        Recent {
            path,
            title: book.root.metadata.title.clone(),
            author: book.root.metadata.author.clone(),
            pages: book.layout.as_ref().map_or(book.meta.last_page_count, |l| l.pages.len()),
            edited: now_string(),
        },
    );
    settings.recents.truncate(24);
}
