//! Commands the interface calls. Each one is a thin wrapper over the book.

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tok_core::id::NodeId;
use tok_core::model::{DocumentRoot, ParagraphNode, SectionNode};
use tok_core::normalizer::HebrewNormalizer;
use tok_core::spans::TextSpan;
use tok_core::styles::CharacterFormat;
use tok_storage::package::TokPackage;
use tok_typeset::font::FontManager;

use crate::book::{heading_depth, heading_level_of_style, next_index, Book};
use crate::design::{Design, TEMPLATES};
use crate::files::{self, Settings};
use crate::layout::{compute_layout, DiagItem, HeadingRef};
use crate::meta::{text_hash, Cover, PartMeta, UiMeta, Waiver};
use crate::{AppState, Inner, LockExt};

type Res<T> = Result<T, String>;

fn with_book<T>(st: &State<'_, AppState>, f: impl FnOnce(&mut Book) -> Res<T>) -> Res<T> {
    let mut g = st.0.book.lk();
    let b = g.as_mut().ok_or("אין ספר פתוח")?;
    f(b)
}

/// Puts off the next layout until `ms` from now, or later if it is already
/// put off further.
fn hold_layout(inner: &Inner, ms: u64) {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    let mut q = inner.quiet_until.lk();
    if q.is_none_or(|t| t < until) {
        *q = Some(until);
    }
}

/// The editor says the user is typing. A layout of the whole book while
/// they type only slows the typing, and its pages are out of date before
/// they are drawn: the layout waits until the typing has stopped for a
/// moment. The editor calls this at most every 200 ms while keys are typed.
#[tauri::command]
pub fn typing(st: State<'_, AppState>) {
    hold_layout(&st.0, 700);
}

/// Waits until no one has asked to hold the layout back.
fn wait_for_quiet(inner: &Inner) {
    loop {
        let left = inner.quiet_until.lk().and_then(|t| t.checked_duration_since(std::time::Instant::now()));
        match left {
            Some(d) if !d.is_zero() => std::thread::sleep(d),
            _ => return,
        }
    }
}

/// Starts a layout pass in the background, once the user is not typing.
/// Edits made while it runs make it start over; the interface hears about the
/// final result (spec 13).
pub fn schedule(app: &AppHandle, inner: &Arc<Inner>) {
    if inner.layout_running.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    let inner = inner.clone();
    std::thread::spawn(move || {
        let _ = app.emit("layout-start", ());
        loop {
            wait_for_quiet(&inner);
            let snap = {
                let g = inner.book.lk();
                g.as_ref().map(|b| (b.root.clone(), b.meta.clone(), b.engine.clone(), b.gen))
            };
            let Some((root, meta, engine, gen)) = snap else {
                inner.layout_running.store(false, Ordering::SeqCst);
                return;
            };
            let res = std::panic::catch_unwind(AssertUnwindSafe(|| compute_layout(&root, &meta, &engine, gen)));
            let mut g = inner.book.lk();
            match (res, g.as_mut()) {
                (Ok(lay), Some(b)) => {
                    if b.gen == gen {
                        let ms = lay.total_ms;
                        b.layout = Some(Arc::new(lay));
                        inner.layout_running.store(false, Ordering::SeqCst);
                        drop(g);
                        let _ = app.emit("layout-done", serde_json::json!({ "gen": gen, "ms": ms }));
                        return;
                    }
                }
                (Err(_), _) => {
                    inner.layout_running.store(false, Ordering::SeqCst);
                    drop(g);
                    let _ = app.emit(
                        "layout-error",
                        "העימוד נעצר בגלל תקלה. העבודה האחרונה נשמרה. אפשר לנסות שוב.",
                    );
                    return;
                }
                (Ok(_), None) => {
                    inner.layout_running.store(false, Ordering::SeqCst);
                    return;
                }
            }
        }
    });
}

#[derive(Serialize)]
pub struct InitInfo {
    settings: Settings,
    recents: Vec<RecentInfo>,
    engine_version: &'static str,
    fonts_ready: usize,
}

#[derive(Serialize)]
pub struct RecentInfo {
    path: String,
    title: String,
    author: String,
    pages: usize,
    edited: String,
    exists: bool,
}

#[tauri::command]
pub fn app_init(st: State<'_, AppState>) -> InitInfo {
    let s = st.0.settings.lk().clone();
    let recents = s
        .recents
        .iter()
        .map(|r| RecentInfo {
            path: r.path.clone(),
            title: r.title.clone(),
            author: r.author.clone(),
            pages: r.pages,
            edited: r.edited.clone(),
            exists: std::path::Path::new(&r.path).exists(),
        })
        .collect();
    InitInfo {
        settings: s,
        recents,
        engine_version: crate::ENGINE_VERSION,
        fonts_ready: st.0.catalog.lk().len(),
    }
}

#[tauri::command]
pub fn save_settings(settings: Settings, st: State<'_, AppState>) -> Res<()> {
    // The interface owns its preferences; the shelf and the last book are
    // maintained here and must not be overwritten by a stale copy.
    let mut cur = st.0.settings.lk();
    let recents = cur.recents.clone();
    let last = cur.last_book.clone();
    *cur = settings;
    cur.recents = recents;
    cur.last_book = last;
    files::save_settings(&st.0.data_dir, &cur);
    Ok(())
}

fn size_mm(size: &str) -> Option<(f32, f32)> {
    match size {
        "17x24" => Some((170.0, 240.0)),
        "15x21" => Some((150.0, 210.0)),
        "12x17" => Some((120.0, 170.0)),
        "a5" => Some((148.0, 210.0)),
        "a4" => Some((210.0, 297.0)),
        "b5" => Some((176.0, 250.0)),
        _ => None,
    }
}

fn template_for_kind(kind: &str) -> &'static str {
    match kind {
        "shut" => "shut",
        "perush" => "perush",
        "kuntres" => "kuntres",
        _ => "iyun",
    }
}

#[derive(Deserialize)]
pub struct NewBookIn {
    title: String,
    author: String,
    kind: String,
    size: String,
    custom_w: Option<f32>,
    custom_h: Option<f32>,
    text: Option<String>,
    docx: Option<String>,
    docx_map: Option<Vec<String>>,
    /// Several Word files, in order, imported as one (in place of `docx`).
    #[serde(default)]
    docx_files: Option<Vec<String>>,
    /// The preview's choices for the Word file's own heading styles.
    #[serde(default)]
    docx_heads: Option<Vec<crate::docx::ImpHead>>,
    #[serde(default)]
    empty: bool,
}

fn make_section(name: &str, kind: &str, meta: &mut UiMeta) -> SectionNode {
    let sec = SectionNode::new(name, "page");
    meta.parts.insert(sec.id.to_string(), PartMeta::for_kind(kind));
    sec
}

fn fill_body(sec: &mut SectionNode, text: &str) {
    let flow = sec.main_flow_mut().unwrap();
    flow.paragraphs.clear();
    let mut prev = None;
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let idx = next_index(prev.as_ref(), None);
        prev = Some(idx.clone());
        flow.paragraphs.push(ParagraphNode::new(idx, "body", t));
    }
}

pub fn build_new_book(inp: &NewBookIn, fonts: FontManager, docx: Option<crate::docx::Imported>) -> Book {
    let mut root = DocumentRoot::new(&inp.title);
    root.metadata.author = inp.author.clone();
    root.sections.clear();
    let mut meta = UiMeta::default();
    let tpl = template_for_kind(&inp.kind);
    meta.template = tpl.into();
    meta.design = Design::preset(tpl);
    if let Some((w, h)) = size_mm(&inp.size) {
        meta.design.page_w = w;
        meta.design.page_h = h;
    } else if let (Some(w), Some(h)) = (inp.custom_w, inp.custom_h) {
        meta.design.page_w = w.clamp(60.0, 500.0);
        meta.design.page_h = h.clamp(60.0, 700.0);
    }
    meta.cover = Cover {
        title: inp.title.clone(),
        author: inp.author.clone(),
        ..Default::default()
    };
    meta.design.apply(&mut root);
    root.sections.push(make_section("שער", "cover", &mut meta));
    root.sections.push(make_section("גב השער", "copyright", &mut meta));
    root.sections.push(make_section("תוכן עניינים", "toc", &mut meta));
    let mut body = make_section("גוף הספר", "body", &mut meta);
    let mut pkg = TokPackage::new();
    if let Some(mut d) = docx {
        for (asset, bytes) in std::mem::take(&mut d.assets) {
            pkg.add_image_asset(&asset, bytes);
        }
        crate::docx::apply_import(&mut root, &mut meta, &mut body, d, inp.docx_map.as_deref());
    } else {
        if let Some(t) = &inp.text {
            fill_body(&mut body, t);
        }
        root.sections.push(body);
    }
    let mut b = Book::new(root, meta, pkg, fonts);
    b.dirty = true;
    b
}

fn used_families(root: &DocumentRoot, m: &UiMeta) -> Vec<String> {
    let mut v: Vec<String> = root.paragraph_styles.iter().map(|s| s.font_family.clone()).collect();
    v.push(m.design.body_font.clone());
    v.push(m.design.head_font.clone());
    v.extend(m.design.head_fonts.iter().filter(|f| !f.is_empty()).cloned());
    if !m.design.header_font.is_empty() {
        v.push(m.design.header_font.clone());
    }
    v.sort();
    v.dedup();
    v
}

/// Returns the chosen path, or None when the user cancelled the dialog.
#[tauri::command]
pub async fn new_book(inp: NewBookIn, app: AppHandle, st: State<'_, AppState>) -> Res<Option<String>> {
    let suggested = format!("{}.tok", inp.title.trim());
    let Some(path) = rfd::FileDialog::new()
        .set_title("איפה לשמור את הספר?")
        .set_file_name(suggested)
        .add_filter("ספר", &["tok"])
        .save_file()
    else {
        return Ok(None);
    };
    let files: Vec<PathBuf> = match (&inp.docx_files, &inp.docx) {
        (Some(v), _) if !v.is_empty() => v.iter().map(PathBuf::from).collect(),
        (_, Some(p)) => vec![PathBuf::from(p)],
        _ => Vec::new(),
    };
    let imported = if files.is_empty() { None } else { Some(crate::docx::import_many(&files, inp.docx_heads.as_deref())?) };
    let mut fonts = FontManager::default();
    let catalog = st.0.catalog.lk().clone();
    let mut book = build_new_book(&inp, fonts.clone(), imported);
    let fams = used_families(&book.root, &book.meta);
    let (stamps, _) = crate::fonts::ensure(&mut fonts, &catalog, &fams);
    book.fonts = fonts.clone();
    book.engine = Arc::new(tok_typeset::engine::TypesettingEngine::with_font_manager(
        crate::book::engine_config_for(&book.meta.design),
        fonts,
    ));
    book.meta.fonts = stamps;
    book.meta.engine_version = crate::ENGINE_VERSION.to_string();
    book.sync_meta();
    let path: PathBuf = if path.extension().is_none() { path.with_extension("tok") } else { path };
    install_book(&app, &st, book, path, true)?;
    Ok(Some(st.0.settings.lk().last_book.clone().unwrap_or_default()))
}

fn install_book(app: &AppHandle, st: &State<'_, AppState>, mut book: Book, path: PathBuf, save_now: bool) -> Res<()> {
    close_current(st);
    let lock = files::take_lock(&path);
    book.readonly = lock.is_none();
    if !book.readonly {
        files::clean_stale_temps(&path);
    }
    book.path = Some(path.clone());
    if save_now && !book.readonly {
        files::save_to(&mut book, &path)?;
        book.dirty = false;
    }
    {
        let mut s = st.0.settings.lk();
        files::record_recent(&mut s, &book);
        s.last_book = Some(path.to_string_lossy().to_string());
        files::save_settings(&st.0.data_dir, &s);
    }
    *st.0.lock.lk() = lock;
    *st.0.book.lk() = Some(book);
    schedule(app, &st.0);
    Ok(())
}

fn close_current(st: &State<'_, AppState>) {
    st.0.book.lk().take();
    // Closing the handle deletes the lock file (it is opened delete-on-close).
    *st.0.lock.lk() = None;
}

#[tauri::command]
pub async fn open_book(path: Option<String>, app: AppHandle, st: State<'_, AppState>) -> Res<Option<String>> {
    let path = match path {
        Some(p) => PathBuf::from(p),
        None => {
            let Some(p) = rfd::FileDialog::new()
                .set_title("פתיחת ספר")
                .add_filter("ספר", &["tok"])
                .pick_file()
            else {
                return Ok(None);
            };
            p
        }
    };
    if !path.exists() {
        return Err("הקובץ לא נמצא. ייתכן שהוזז או נמחק.".into());
    }
    close_current(&st);
    let catalog = st.0.catalog.lk().clone();
    let opened = files::open_path(&path, &catalog)?;
    *st.0.lock.lk() = opened.lock;
    {
        let mut s = st.0.settings.lk();
        s.last_book = Some(path.to_string_lossy().to_string());
        files::record_recent(&mut s, &opened.book);
        files::save_settings(&st.0.data_dir, &s);
    }
    *st.0.book.lk() = Some(opened.book);
    schedule(&app, &st.0);
    Ok(Some(path.to_string_lossy().to_string()))
}

#[tauri::command]
pub async fn save_book(app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    let r = {
        let mut g = st.0.book.lk();
        let Some(b) = g.as_mut() else { return Ok(()) };
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        let Some(p) = b.path.clone() else { return Err("אין נתיב לשמירה".into()) };
        let before = b.gen;
        match files::save_to(b, &p) {
            Ok(()) => {
                if b.gen == before {
                    b.dirty = false;
                }
                b.save_error = None;
                let mut s = st.0.settings.lk();
                files::record_recent(&mut s, b);
                files::save_settings(&st.0.data_dir, &s);
                Ok(())
            }
            Err(e) => {
                let msg = save_error_text(&e, &p);
                b.save_error = Some(msg.clone());
                Err(msg)
            }
        }
    };
    let _ = app.emit("saved", ());
    r
}

fn save_error_text(e: &str, p: &std::path::Path) -> String {
    let _ = p;
    format!("לא ניתן לשמור. בדוק שהקובץ לא פתוח בתוכנה אחרת ושיש מקום בדיסק, או שמור בשם אחר. ({e})")
}

/// "Save a copy as": the open book stays the original.
#[tauri::command]
pub async fn save_copy(st: State<'_, AppState>) -> Res<Option<String>> {
    let (title, ) = with_book(&st, |b| Ok((b.root.metadata.title.clone(),)))?;
    let Some(path) = rfd::FileDialog::new()
        .set_title("שמירת עותק בשם")
        .set_file_name(format!("{title} - עותק.tok"))
        .add_filter("ספר", &["tok"])
        .save_file()
    else {
        return Ok(None);
    };
    with_book(&st, |b| {
        files::save_to(b, &path)?;
        Ok(())
    })?;
    Ok(Some(path.to_string_lossy().to_string()))
}

#[tauri::command]
pub fn close_book(st: State<'_, AppState>) -> Res<()> {
    close_current(&st);
    let mut s = st.0.settings.lk();
    s.last_book = None;
    files::save_settings(&st.0.data_dir, &s);
    Ok(())
}

#[tauri::command]
pub fn forget_recent(path: String, st: State<'_, AppState>) {
    let mut s = st.0.settings.lk();
    s.recents.retain(|r| r.path != path);
    if s.last_book.as_deref() == Some(path.as_str()) {
        s.last_book = None;
    }
    files::save_settings(&st.0.data_dir, &s);
}

#[tauri::command]
pub async fn docx_preview(paths: Vec<String>, heads: Option<Vec<crate::docx::ImpHead>>) -> Res<crate::docx::DocxPreview> {
    let files: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    crate::docx::preview(&files, heads.as_deref())
}

#[tauri::command]
pub async fn pick_file(title: String, exts: Vec<String>) -> Option<String> {
    let e: Vec<&str> = exts.iter().map(String::as_str).collect();
    rfd::FileDialog::new()
        .set_title(title)
        .add_filter("קובץ", &e)
        .pick_file()
        .map(|p| p.to_string_lossy().to_string())
}

/// Several files at once. None when the user cancelled the dialog.
#[tauri::command]
pub async fn pick_files(title: String, exts: Vec<String>) -> Option<Vec<String>> {
    let e: Vec<&str> = exts.iter().map(String::as_str).collect();
    rfd::FileDialog::new()
        .set_title(title)
        .add_filter("קובץ", &e)
        .pick_files()
        .map(|v| v.into_iter().map(|p| p.to_string_lossy().to_string()).collect())
}

/// Adds the text of Word files (in order) into a part, after the paragraph
/// `after` (at the end when None): a study someone brought after the book
/// was already laid out.
#[tauri::command]
pub async fn insert_docx(
    part_id: String,
    after: Option<String>,
    paths: Vec<String>,
    app: AppHandle,
    st: State<'_, AppState>,
) -> Res<crate::docx::Inserted> {
    let files: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let mut imp = crate::docx::import_many(&files, None)?;
    if imp.chapters.iter().all(|c| c.paras.is_empty()) {
        return Err("לא נמצא טקסט בקובץ.".into());
    }
    let label = if files.len() == 1 { "הוספה מקובץ Word" } else { "הוספה מקבצי Word" };
    let out = with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        for (asset, bytes) in std::mem::take(&mut imp.assets) {
            b.pkg.add_image_asset(&asset, bytes);
        }
        b.edit(label, |root, meta| crate::docx::insert_into(root, meta, &part_id, after.as_deref(), imp))
    })?;
    schedule(&app, &st.0);
    Ok(out)
}

/// A new part after `after`, filled with the text of Word files and named
/// after the first of them. Returns the part's id.
#[tauri::command]
pub async fn add_part_docx(after: Option<String>, paths: Vec<String>, app: AppHandle, st: State<'_, AppState>) -> Res<String> {
    let files: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let mut imp = crate::docx::import_many(&files, None)?;
    if imp.chapters.iter().all(|c| c.paras.is_empty()) {
        return Err("לא נמצא טקסט בקובץ.".into());
    }
    let name = files
        .first()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "חלק חדש".into());
    let id = with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        for (asset, bytes) in std::mem::take(&mut imp.assets) {
            b.pkg.add_image_asset(&asset, bytes);
        }
        b.edit("חלק מקובץ Word", |root, meta| {
            let mut sec = SectionNode::new(&name, "page");
            meta.parts.insert(sec.id.to_string(), PartMeta::for_kind("other"));
            if let Some(flow) = sec.main_flow_mut() {
                flow.paragraphs.clear();
            }
            let id = sec.id.to_string();
            let pos = after
                .as_ref()
                .and_then(|a| root.sections.iter().position(|s| s.id.to_string() == *a))
                .map_or(root.sections.len(), |i| i + 1);
            root.sections.insert(pos, sec);
            crate::docx::insert_into(root, meta, &id, None, imp).map(|_| id)
        })
    })?;
    schedule(&app, &st.0);
    Ok(id)
}

/// Moves a heading with all its content to before the paragraph `before`
/// (the end of the part when None), as dragging a heading in Word's
/// navigation pane does.
#[tauri::command]
pub fn move_heading(part_id: String, id: String, before: Option<String>, app: AppHandle, st: State<'_, AppState>) -> Res<bool> {
    let moved = with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        // Try on a copy first: a drop that changes nothing makes no undo step.
        let mut probe = b.main_paragraphs(&part_id).into_iter().cloned().collect::<Vec<_>>();
        if !crate::docx::move_heading(&mut probe, &id, before.as_deref())? {
            return Ok(false);
        }
        b.edit("הזזת כותרת", |root, _| {
            let sec = root.sections.iter_mut().find(|s| s.id.to_string() == part_id).ok_or("אין חלק כזה")?;
            let flow = sec.main_flow_mut().ok_or("אין טקסט בחלק")?;
            crate::docx::move_heading(&mut flow.paragraphs, &id, before.as_deref())
        })
    })?;
    if moved {
        schedule(&app, &st.0);
    }
    Ok(moved)
}

#[tauri::command]
pub fn reveal(path: String) {
    let _ = std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn();
}

// ---------------------------------------------------------------- structure

#[derive(Serialize)]
pub struct HeadingBrief {
    id: String,
    depth: u8,
    text: String,
}

#[derive(Serialize)]
pub struct PartInfo {
    id: String,
    name: String,
    #[serde(flatten)]
    meta: PartMeta,
    words: usize,
    paragraphs: usize,
    headings: Vec<HeadingBrief>,
}

#[derive(Serialize)]
pub struct StyleInfo {
    id: String,
    name: String,
    base: bool,
    size: f32,
    font: String,
    /// The heading level, for headings (1 to 4).
    level: Option<u8>,
    /// A text style that came from a Word file.
    word: bool,
    /// Paragraphs of the book in this style.
    count: usize,
}

#[derive(Serialize)]
pub struct Structure {
    title: String,
    author: String,
    path: Option<String>,
    dirty: bool,
    readonly: bool,
    save_error: Option<String>,
    can_undo: bool,
    can_redo: bool,
    undo_label: Option<String>,
    redo_label: Option<String>,
    undo_list: Vec<String>,
    gen: u64,
    parts: Vec<PartInfo>,
    cover: Cover,
    notices: Vec<crate::book::Notice>,
    steps_done: Vec<String>,
    template: String,
    styles: Vec<StyleInfo>,
    design: Design,
    waivers: Vec<Waiver>,
    templates: Vec<(String, String, String)>,
    toc_overrides: std::collections::HashMap<String, String>,
    toc_hidden: Vec<String>,
    /// Paragraphs marked to be numbered (see `Design::par_number_scope`).
    par_numbered: Vec<String>,
    chapter_orn: Option<crate::library::LibImg>,
    chapter_orn_pos: String,
    chapter_orn_size: f32,
    chapter_orn_gap: f32,
    chapter_orn_group: bool,
    chapter_orn_group_n: u8,
    head2_orn: Option<crate::library::LibImg>,
    head2_orn_pos: String,
    head2_orn_size: f32,
    head2_orn_gap: f32,
    head2_orn_group: bool,
    head2_orn_group_n: u8,
    chapter_end_orn: Option<crate::library::LibImg>,
    chapter_end_level: u8,
    chapter_end_size: f32,
    note_sep_orn: Option<crate::library::LibImg>,
    note_sep_side_orn: Option<crate::library::LibImg>,
    note2_sep_orn: Option<crate::library::LibImg>,
    note2_sep_side_orn: Option<crate::library::LibImg>,
    header_leader_orn: Option<crate::library::LibImg>,
    toc_orn: Option<crate::library::LibImg>,
    toc_orn_size: f32,
    divider_frame: Option<crate::library::LibImg>,
    divider_sep_orn: Option<crate::library::LibImg>,
    /// How every heading style shows in the table of contents, as set or
    /// by default.
    toc_styles: Vec<crate::design::TocStyle>,
    /// The index entries and settings (see `bookindex`).
    index: crate::bookindex::BookIndex,
}

const BASE_STYLES: &[&str] = &["body", "opening", "h1", "h2", "h3", "h4", "quote", "note", "note2"];

#[tauri::command]
pub fn structure(st: State<'_, AppState>) -> Res<Structure> {
    with_book(&st, |b| Ok(structure_of(b)))
}

fn structure_of(b: &Book) -> Structure {
    let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for p in b.root.sections.iter().flat_map(|s| s.flows.iter()).flat_map(|f| f.paragraphs.iter()) {
        *counts.entry(p.style_id.as_str()).or_default() += 1;
    }
    let parts = b
        .root
        .sections
        .iter()
        .map(|s| {
            let pm = b.part_meta(s);
            let flow = s.main_flow();
            let (words, paragraphs) = flow
                .map(|f| {
                    (
                        f.paragraphs.iter().map(|p| p.text.split_whitespace().count()).sum(),
                        f.paragraphs.len(),
                    )
                })
                .unwrap_or((0, 0));
            let headings = flow
                .map(|f| {
                    f.paragraphs
                        .iter()
                        .filter_map(|p| {
                            heading_depth(&p.style_id).map(|d| HeadingBrief {
                                id: p.id.to_string(),
                                depth: d,
                                text: crate::layout::one_line(&p.text),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            PartInfo { id: s.id.to_string(), name: s.name.clone(), meta: pm, words, paragraphs, headings }
        })
        .collect();
    Structure {
        title: b.root.metadata.title.clone(),
        author: b.root.metadata.author.clone(),
        path: b.path.as_ref().map(|p| p.to_string_lossy().to_string()),
        dirty: b.dirty,
        readonly: b.readonly,
        save_error: b.save_error.clone(),
        can_undo: !b.undo.is_empty(),
        can_redo: !b.redo.is_empty(),
        undo_label: b.undo.last().map(|s| s.label.clone()),
        redo_label: b.redo.last().map(|s| s.label.clone()),
        undo_list: b.undo.iter().rev().take(8).map(|s| s.label.clone()).collect(),
        gen: b.gen,
        parts,
        cover: b.meta.cover.clone(),
        notices: b.notices.clone(),
        steps_done: b.meta.steps_done.clone(),
        template: b.meta.template.clone(),
        styles: b
            .root
            .paragraph_styles
            .iter()
            .filter(|s| !crate::design::is_generated_style(&s.id) || s.id == "copyright" || s.id == crate::layout::DIVIDER)
            .map(|s| StyleInfo {
                id: s.id.clone(),
                name: s.name.clone(),
                base: BASE_STYLES.contains(&s.id.as_str()),
                size: s.font_size_pt,
                font: s.font_family.clone(),
                level: heading_depth(&s.id),
                word: b.meta.design.text_style(&s.id).is_some_and(|t| t.word),
                count: counts.get(s.id.as_str()).copied().unwrap_or(0),
            })
            .collect(),
        design: b.meta.design.clone(),
        waivers: b.meta.waivers.clone(),
        templates: TEMPLATES.iter().map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).collect(),
        toc_overrides: b.meta.toc_overrides.clone(),
        toc_hidden: b.meta.toc_hidden.clone(),
        par_numbered: b.meta.par_numbered.clone(),
        chapter_orn: b.meta.chapter_orn.clone(),
        chapter_orn_pos: b.meta.chapter_orn_pos.clone(),
        chapter_orn_size: b.meta.chapter_orn_size,
        chapter_orn_gap: b.meta.chapter_orn_gap,
        chapter_orn_group: b.meta.chapter_orn_group,
        chapter_orn_group_n: b.meta.chapter_orn_group_n,
        head2_orn: b.meta.head2_orn.clone(),
        head2_orn_pos: b.meta.head2_orn_pos.clone(),
        head2_orn_size: b.meta.head2_orn_size,
        head2_orn_gap: b.meta.head2_orn_gap,
        head2_orn_group: b.meta.head2_orn_group,
        head2_orn_group_n: b.meta.head2_orn_group_n,
        chapter_end_orn: b.meta.chapter_end_orn.clone(),
        chapter_end_level: b.meta.chapter_end_level.max(1),
        chapter_end_size: b.meta.chapter_end_size,
        note_sep_orn: b.meta.note_sep_orn.clone(),
        note_sep_side_orn: b.meta.note_sep_side_orn.clone(),
        note2_sep_orn: b.meta.note2_sep_orn.clone(),
        note2_sep_side_orn: b.meta.note2_sep_side_orn.clone(),
        header_leader_orn: b.meta.header_leader_orn.clone(),
        toc_orn: b.meta.toc_orn.clone(),
        toc_orn_size: b.meta.toc_orn_size,
        divider_frame: b.meta.divider_frame.clone(),
        divider_sep_orn: b.meta.divider_sep_orn.clone(),
        toc_styles: b.meta.design.head_style_ids().iter().map(|id| b.meta.design.toc_style(id)).collect(),
        index: b.meta.index.clone(),
    }
}

#[derive(Serialize)]
pub struct PageInfo {
    index: usize,
    label: String,
    part_id: String,
    width: f32,
    height: f32,
    blank: bool,
    errors: usize,
    warnings: usize,
}

#[derive(Serialize)]
pub struct LayoutInfo {
    ready: bool,
    gen: u64,
    current_gen: u64,
    pages: Vec<PageInfo>,
    headings: Vec<HeadingRef>,
    diags: Vec<DiagItem>,
    stable: bool,
    ms: u128,
    /// Printed marker of each footnote (by footnote id).
    note_labels: HashMap<String, String>,
}

#[tauri::command]
pub fn layout_info(st: State<'_, AppState>) -> Res<LayoutInfo> {
    with_book(&st, |b| {
        let Some(l) = &b.layout else {
            return Ok(LayoutInfo {
                ready: false,
                gen: 0,
                current_gen: b.gen,
                pages: vec![],
                headings: vec![],
                diags: vec![],
                stable: true,
                ms: 0,
                note_labels: HashMap::new(),
            });
        };
        let two = crate::layout::stream2_notes(&b.root);
        let pages = l
            .pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let on = |sev: &str| {
                    l.diags
                        .iter()
                        .filter(|d| d.page == i && d.severity == sev && d.status != "waived")
                        .count()
                };
                PageInfo {
                    index: i,
                    label: l.labels.get(i).cloned().unwrap_or_default(),
                    part_id: l.page_part.get(i).cloned().unwrap_or_default(),
                    width: p.dimensions.width,
                    height: p.dimensions.height,
                    blank: p.is_blank,
                    errors: on("error"),
                    warnings: on("warning"),
                }
            })
            .collect();
        Ok(LayoutInfo {
            ready: true,
            gen: l.gen,
            current_gen: b.gen,
            pages,
            headings: l.headings.clone(),
            diags: l.diags.clone(),
            stable: l.stable,
            ms: l.total_ms,
            note_labels: l
                .fn_numbers
                .iter()
                .map(|(id, n)| (id.clone(), crate::layout::fn_marker_label(&b.meta.design, two.contains(id), *n)))
                .collect(),
        })
    })
}

#[tauri::command]
pub fn page_svg(index: usize, st: State<'_, AppState>) -> Res<String> {
    let (lay, engine, assets) = with_book(&st, |b| {
        let l = b.layout.clone().ok_or("העימוד עדיין לא מוכן")?;
        // Only the pictures on this page, and the drawings from the
        // program's ornaments library it uses.
        let assets: HashMap<String, Vec<u8>> = l
            .pages
            .get(index)
            .map(|p| {
                let pics = p.images.iter().map(|i| i.asset_path.as_str());
                let drawings = p.ornaments.iter().filter_map(|o| o.asset_path.as_deref()).filter_map(crate::pagetpl::book_asset_of);
                pics.chain(drawings).filter_map(|a| b.pkg.assets.get(a).map(|v| (a.to_string(), v.clone()))).collect()
            })
            .unwrap_or_default();
        Ok((l, b.engine.clone(), assets))
    })?;
    let page = lay.pages.get(index).ok_or("אין עמוד כזה")?;
    let mut cache = st.0.glyphs.lk();
    Ok(crate::svg::page_svg(page, &engine.font_manager, &mut cache, &assets))
}

// ------------------------------------------------------------------- text

#[derive(Serialize, Deserialize, Clone)]
pub struct SpanIo {
    start: usize,
    end: usize,
    #[serde(default)]
    bold: bool,
    #[serde(default)]
    italic: bool,
    #[serde(default)]
    underline: bool,
    #[serde(default)]
    cstyle: Option<String>,
}

#[derive(Serialize)]
pub struct ParaInfo {
    id: String,
    style: String,
    text: String,
    spans: Vec<SpanIo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<ImageInfo>,
    /// The paragraph starts a new page.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    page_break: bool,
    /// A row that starts a table of its own: its settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    table: Option<crate::table::TableMeta>,
}

/// A picture in the text, as the editor shows it.
#[derive(Serialize)]
pub struct ImageInfo {
    path: String,
    /// The width as a part of the width of the text block, 0..1.
    frac: f32,
    /// "center" | "right" | "left"
    align: String,
    w_px: u32,
    h_px: u32,
    /// "" (in the text) | "margins" | "page": on a page of its own.
    fill: String,
    /// On a page of its own: stretched to the area, not in proportion.
    stretch: bool,
    /// The columns of the part it is in.
    cols: u8,
    /// Spread over all the columns, not in one of them.
    span: bool,
}

fn fill_name(f: tok_core::model::ImagePageFill) -> &'static str {
    use tok_core::model::ImagePageFill as F;
    match f {
        F::None => "",
        F::Margins => "margins",
        F::Page => "page",
    }
}

fn image_info(p: &ParagraphNode, content_w: f32, cols: u8) -> Option<ImageInfo> {
    let img = p.image.as_ref()?;
    use tok_core::styles::TextAlignment as A;
    Some(ImageInfo {
        path: img.asset_path.clone(),
        frac: if content_w > 0.0 { (img.width_pt / content_w).clamp(0.05, 1.0) } else { 1.0 },
        align: match img.alignment {
            A::Left => "left",
            A::Right | A::Justified => "right",
            A::Center => "center",
        }
        .into(),
        w_px: img.intrinsic_width_px,
        h_px: img.intrinsic_height_px,
        fill: fill_name(img.page_fill).into(),
        stretch: img.stretch,
        cols,
        span: crate::layout::spans_columns(p),
    })
}

fn content_width(b: &Book) -> f32 {
    b.engine.content_rect_for_side(tok_typeset::multi_flow::SpreadSide::Recto).width
}

/// Sets a picture's size from a part of the text width, keeping its proportions.
fn size_image(img: &mut tok_core::model::ImageAttachment, frac: f32, content_w: f32) {
    let w = (frac.clamp(0.05, 1.0) * content_w).max(1.0);
    let ratio = if img.intrinsic_width_px > 0 { img.intrinsic_height_px as f32 / img.intrinsic_width_px as f32 } else { 1.0 };
    img.width_pt = w;
    img.height_pt = (w * ratio).max(1.0);
}

fn spans_out(p: &ParagraphNode) -> Vec<SpanIo> {
    p.spans
        .iter()
        .map(|s| SpanIo {
            start: s.start,
            end: s.end,
            bold: s.format.font_weight.is_some_and(|w| w >= 600),
            italic: s.format.italic == Some(true),
            underline: s.format.underline == Some(true),
            cstyle: s.format.character_style_id.clone(),
        })
        .collect()
}

fn spans_in(spans: &[SpanIo]) -> Vec<TextSpan> {
    spans
        .iter()
        .filter(|s| s.end > s.start)
        .map(|s| {
            TextSpan::new(
                s.start,
                s.end,
                CharacterFormat {
                    font_weight: if s.bold { Some(700) } else { None },
                    italic: if s.italic { Some(true) } else { None },
                    underline: if s.underline { Some(true) } else { None },
                    character_style_id: s.cstyle.clone(),
                    ..Default::default()
                },
            )
        })
        .collect()
}

#[tauri::command]
pub fn part_paragraphs(part_id: String, st: State<'_, AppState>) -> Res<Vec<ParaInfo>> {
    with_book(&st, |b| {
        let cw = content_width(b);
        let cols = b.meta.parts.get(&part_id).cloned().unwrap_or_default().columns_in(b.meta.design.columns);
        Ok(b.main_paragraphs(&part_id)
            .into_iter()
            .map(|p| ParaInfo {
                id: p.id.to_string(),
                style: p.style_id.clone(),
                text: p.text.clone(),
                spans: spans_out(p),
                image: image_info(p, cw, cols),
                page_break: p.overrides.as_ref().is_some_and(|o| o.page_break_mode == tok_core::overrides::PageBreakMode::Page),
                table: b.meta.tables.get(&p.id.to_string()).cloned(),
            })
            .collect())
    })
}

#[derive(Deserialize)]
pub struct ParaIn {
    id: Option<String>,
    style: String,
    text: String,
    #[serde(default)]
    spans: Vec<SpanIo>,
    /// A row of a table: `Some` with its settings when it starts a table of
    /// its own, `None` inside `Some` when it no longer does. Left out, the
    /// table's settings are not touched.
    #[serde(default, deserialize_with = "some_value")]
    table: Option<Option<crate::table::TableMeta>>,
}

/// A field that may be given as null (`Some(None)`) or left out (`None`).
fn some_value<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

fn set_para(p: &mut ParagraphNode, inp: &ParaIn) {
    p.text = HebrewNormalizer::normalize(&inp.text);
    p.style_id = inp.style.clone();
    p.heading_level = heading_level_of_style(&inp.style);
    let n = p.text.chars().count();
    p.spans = tok_core::spans::normalize_spans(
        spans_in(&inp.spans).into_iter().map(|mut s| {
            s.start = s.start.min(n);
            s.end = s.end.min(n);
            s
        }).collect(),
        n,
    );
}

/// The one text-editing primitive: update or insert the given paragraphs
/// after `after`, and delete `remove`. Typing, splitting, merging and pasting
/// are all expressed with it.
#[tauri::command]
pub fn replace_paragraphs(
    part_id: String,
    remove: Vec<String>,
    after: Option<String>,
    new: Vec<ParaIn>,
    label: Option<String>,
    app: AppHandle,
    st: State<'_, AppState>,
) -> Res<Vec<String>> {
    let ids = with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        let label = label.unwrap_or_else(|| "עריכת טקסט".into());
        if label == "הקלדה" {
            // The text sent after a pause in typing: the user may go on.
            hold_layout(&st.0, 200);
        }
        b.edit(&label, |root, meta| {
            let sec = root
                .sections
                .iter_mut()
                .find(|s| s.id.to_string() == part_id)
                .ok_or("אין חלק כזה")?;
            let refs_before = footnote_refs(sec);
            let flow = sec.main_flow_mut().ok_or("אין טקסט בחלק")?;
            let mut cursor: Option<usize> = after
                .as_ref()
                .and_then(|a| flow.paragraphs.iter().position(|p| p.id.to_string() == *a));
            let mut out = Vec::new();
            let mut tables: Vec<(usize, &Option<crate::table::TableMeta>)> = Vec::new();
            for inp in &new {
                if let Some(t) = &inp.table {
                    tables.push((out.len(), t));
                }
                let existing = inp
                    .id
                    .as_ref()
                    .and_then(|id| flow.paragraphs.iter().position(|p| p.id.to_string() == *id));
                if let Some(i) = existing {
                    set_para(&mut flow.paragraphs[i], inp);
                    cursor = Some(i);
                    out.push(flow.paragraphs[i].id.to_string());
                } else {
                    let at = cursor.map_or(0, |c| c + 1);
                    let prev = at.checked_sub(1).and_then(|i| flow.paragraphs.get(i)).map(|p| p.index.clone());
                    let next = flow.paragraphs.get(at).map(|p| p.index.clone());
                    let mut node = ParagraphNode::new(next_index(prev.as_ref(), next.as_ref()), &inp.style, "");
                    if let Some(id) = inp.id.as_ref().and_then(|s| NodeId::from_string(s).ok()) {
                        node.id = id;
                    }
                    set_para(&mut node, inp);
                    out.push(node.id.to_string());
                    flow.paragraphs.insert(at, node);
                    cursor = Some(at);
                }
            }
            flow.paragraphs.retain(|p| !remove.contains(&p.id.to_string()) || out.contains(&p.id.to_string()));
            for (k, t) in tables {
                match t {
                    Some(t) => meta.tables.insert(out[k].clone(), t.clone()),
                    None => meta.tables.remove(&out[k]),
                };
            }
            for id in &remove {
                if !out.contains(id) {
                    meta.tables.remove(id);
                }
            }
            // A footnote whose reference was deleted goes with it.
            let refs_after = footnote_refs(sec);
            for gone in refs_before.difference(&refs_after) {
                for f in sec.flows.iter_mut().filter(|f| f.flow_type == tok_core::model::FlowType::Footnote) {
                    f.paragraphs.retain(|p| p.id.to_string() != *gone);
                }
            }
            Ok::<_, String>(out)
        })
    })?;
    schedule(&app, &st.0);
    Ok(ids)
}

#[tauri::command]
pub fn set_paragraph_style(
    part_id: String,
    ids: Vec<String>,
    style: String,
    app: AppHandle,
    st: State<'_, AppState>,
) -> Res<()> {
    with_book(&st, |b| {
        b.edit("שינוי סגנון", |root, _| {
            if let Some(sec) = root.sections.iter_mut().find(|s| s.id.to_string() == part_id) {
                if let Some(f) = sec.main_flow_mut() {
                    for p in f.paragraphs.iter_mut().filter(|p| ids.contains(&p.id.to_string())) {
                        if heading_depth(&style).is_some() && heading_depth(&p.style_id).is_none() {
                            clear_manual_format(p);
                        }
                        p.style_id = style.clone();
                        p.heading_level = heading_level_of_style(&style);
                    }
                }
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// Drops the bold, italic and underline typed into a paragraph that becomes
/// a heading: a heading looks as its style says. Footnote references and
/// marked sources stay.
fn clear_manual_format(p: &mut ParagraphNode) {
    let n = p.text.chars().count();
    let kept = p
        .spans
        .iter()
        .filter(|s| s.format.character_style_id.is_some())
        .map(|s| TextSpan::new(s.start, s.end, CharacterFormat { character_style_id: s.format.character_style_id.clone(), ..Default::default() }))
        .collect();
    p.spans = tok_core::spans::normalize_spans(kept, n);
}

/// Gives every paragraph of style `from` the style `to` (None: back to the
/// plain heading of its level).
fn restyle_all(root: &mut DocumentRoot, from: &str, to: &str) {
    for sec in root.sections.iter_mut() {
        for f in sec.flows.iter_mut() {
            for p in f.paragraphs.iter_mut().filter(|p| p.style_id == from) {
                p.style_id = to.to_string();
                p.heading_level = heading_level_of_style(to);
            }
        }
    }
}

/// Adds a heading style of the user's own at `level`. Returns its id.
#[tauri::command]
pub fn add_head_style(name: String, level: u8, app: AppHandle, st: State<'_, AppState>) -> Res<String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("לסגנון צריך שם".into());
    }
    let id = with_book(&st, |b| {
        if b.root.paragraph_styles.iter().any(|s| s.name == name) {
            return Err(format!("כבר יש סגנון בשם ״{name}״"));
        }
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let key = format!("u{:x}", hash(&format!("{name}{nanos}")) & 0xff_ffff);
        Ok(b.edit("סגנון כותרת חדש", |_, meta| {
            let e = meta.design.new_extra_head(&name, level, &key);
            let id = e.id.clone();
            meta.design.extra_heads.push(e);
            id
        }))
    })?;
    schedule(&app, &st.0);
    Ok(id)
}

/// Moves a heading style of the user's own to another level. Its id carries
/// the level, so the style and every paragraph in it get the new id.
/// Returns the new id.
#[tauri::command]
pub fn set_head_level(id: String, level: u8, app: AppHandle, st: State<'_, AppState>) -> Res<String> {
    let level = level.clamp(1, 4);
    let new_id = with_book(&st, |b| {
        let Some(e) = b.meta.design.extra_head(&id).cloned() else {
            return Err("הסגנון לא נמצא".into());
        };
        if e.level() == level {
            return Ok(id.clone());
        }
        let key = id.split_once('-').map_or(id.as_str(), |x| x.1).to_string();
        let new_id = format!("h{level}-{key}");
        b.edit("רמת כותרת", |root, meta| {
            if let Some(x) = meta.design.extra_heads.iter_mut().find(|x| x.id == id) {
                x.id = new_id.clone();
                if level != 1 {
                    x.chapter = false;
                }
            }
            restyle_all(root, &id, &new_id);
        });
        Ok(new_id)
    })?;
    schedule(&app, &st.0);
    Ok(new_id)
}

/// Removes a heading style of the user's own; its paragraphs become the plain
/// heading of the same level.
#[tauri::command]
pub fn remove_head_style(id: String, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        let Some(level) = b.meta.design.extra_head(&id).map(crate::design::HeadStyle::level) else {
            return Err("הסגנון לא נמצא".into());
        };
        b.edit("מחיקת סגנון כותרת", |root, meta| {
            meta.design.extra_heads.retain(|x| x.id != id);
            restyle_all(root, &id, &format!("h{level}"));
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// Adds a text style of the user's own, called `name`, looking at first like
/// the style `from` (the body text when it is none or "body"). The
/// paragraphs `ids` of the part `part_id`, if given, move into it. Returns
/// its id.
#[tauri::command]
pub fn add_text_style(
    name: String,
    from: Option<String>,
    part_id: Option<String>,
    ids: Option<Vec<String>>,
    app: AppHandle,
    st: State<'_, AppState>,
) -> Res<String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("לסגנון צריך שם".into());
    }
    let id = with_book(&st, |b| {
        if b.root.paragraph_styles.iter().any(|s| s.name == name) {
            return Err(format!("כבר יש סגנון בשם ״{name}״"));
        }
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let id = format!("t-{:x}", hash(&format!("{name}{nanos}")) & 0xff_ffff);
        let source = from.as_deref().filter(|f| *f != "body").and_then(|f| b.meta.design.text_style(f).cloned());
        Ok(b.edit("סגנון טקסט חדש", |root, meta| {
            let t = match source {
                // Its own from here on: what the source holds over the body, and no Word mark.
                Some(src) => crate::design::TextStyle { id: id.clone(), name: name.clone(), word: false, ..src },
                None => crate::design::TextStyle::plain(&id, &name),
            };
            meta.design.text_styles.push(t);
            if let (Some(part), Some(ids)) = (&part_id, &ids) {
                if let Some(f) = root.sections.iter_mut().find(|s| &s.id.to_string() == part).and_then(|s| s.main_flow_mut()) {
                    for p in f.paragraphs.iter_mut().filter(|p| ids.contains(&p.id.to_string())) {
                        p.style_id = id.clone();
                        p.heading_level = None;
                    }
                }
            }
            id.clone()
        }))
    })?;
    schedule(&app, &st.0);
    Ok(id)
}

/// Removes a text style of the user's own or Word's; its paragraphs become
/// body text.
#[tauri::command]
pub fn remove_text_style(id: String, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        if !b.meta.design.text_styles.iter().any(|t| t.id == id) {
            return Err("הסגנון לא נמצא".into());
        }
        b.edit("מחיקת סגנון טקסט", |root, meta| {
            meta.design.text_styles.retain(|t| t.id != id);
            root.paragraph_styles.retain(|s| s.id != id);
            restyle_all(root, &id, "body");
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

// ----------------------------------------------------------------- images

/// Puts a picture (PNG or JPEG) from a file into a part, as a paragraph of
/// its own after `after` (or at the end of the part). Returns its id.
/// A picture file for the book: its name in the book (from its bytes, so
/// the same picture is stored once), its bytes and its size in pixels.
fn read_picture(path: &str) -> Res<(String, Vec<u8>, u32, u32)> {
    let bytes = std::fs::read(path).map_err(|e| format!("לא ניתן לקרוא את הקובץ ({e})"))?;
    // The PDF has to read it too: refuse now what it could not.
    let dec = tok_pdf::decode_image(&bytes)
        .map_err(|_| "אפשר להוסיף רק תמונות PNG או JPEG רגילות. שמור את התמונה מחדש כ-PNG או JPEG ונסה שוב.".to_string())?;
    let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "png" } else { "jpg" };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for c in &bytes {
        hash ^= u64::from(*c);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    Ok((format!("images/{hash:016x}.{ext}"), bytes, dec.width, dec.height))
}

#[tauri::command]
pub fn insert_image(
    part_id: String,
    after: Option<String>,
    path: String,
    replace_empty: Option<bool>,
    app: AppHandle,
    st: State<'_, AppState>,
) -> Res<String> {
    let (asset, bytes, w_px, h_px) = read_picture(&path)?;
    let id = with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        b.pkg.add_image_asset(&asset, bytes);
        let cw = content_width(b);
        b.edit("הוספת תמונה", |root, _| {
            let sec = root.sections.iter_mut().find(|s| s.id.to_string() == part_id).ok_or("אין חלק כזה")?;
            if sec.main_flow_mut().is_none() {
                sec.flows.push(tok_core::model::Flow::new(tok_core::model::FlowId::main(), tok_core::model::FlowType::Main));
            }
            let flow = sec.main_flow_mut().ok_or("אין טקסט בחלק")?;
            let mut at = after
                .as_ref()
                .and_then(|a| flow.paragraphs.iter().position(|p| p.id.to_string() == *a))
                .map_or(flow.paragraphs.len(), |i| i + 1);
            // The caret in an empty paragraph: the picture goes in its place,
            // and the empty paragraph stays after it to go on typing.
            if replace_empty == Some(true)
                && at > 0
                && flow.paragraphs[at - 1].text.trim().is_empty()
                && flow.paragraphs[at - 1].image.is_none()
                && flow.paragraphs[at - 1].ornament.is_none()
            {
                at -= 1;
            }
            let at_end = at == flow.paragraphs.len();
            let prev = at.checked_sub(1).and_then(|i| flow.paragraphs.get(i)).map(|p| p.index.clone());
            let next = flow.paragraphs.get(at).map(|p| p.index.clone());
            let mut img = tok_core::model::ImageAttachment {
                asset_path: asset.clone(),
                width_pt: 0.0,
                height_pt: 0.0,
                intrinsic_width_px: w_px,
                intrinsic_height_px: h_px,
                alignment: tok_core::styles::TextAlignment::Center,
                caption: None,
                page_fill: Default::default(),
                stretch: false,
                parts_pt: Vec::new(),
            };
            size_image(&mut img, 1.0, cw);
            let node = ParagraphNode::new(next_index(prev.as_ref(), next.as_ref()), "body", "").with_image(img);
            let id = node.id.to_string();
            let img_index = node.index.clone();
            flow.paragraphs.insert(at, node);
            if at_end {
                // A picture at the end of the part: a paragraph after it to type into.
                flow.paragraphs.push(ParagraphNode::new(next_index(Some(&img_index), None), "body", ""));
            }
            Ok::<_, String>(id)
        })
    })?;
    schedule(&app, &st.0);
    Ok(id)
}

/// Changes a picture's width (a part of the width it sits in: its column, or
/// the text block), its alignment, spreads it over all the columns of its
/// part (`span`) or back into one, or puts it on a page of its own (`fill`:
/// "" | "margins" | "page"), stretched or in proportion. A width takes it
/// back into the text.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn set_image(
    par_id: String,
    frac: Option<f32>,
    align: Option<String>,
    fill: Option<String>,
    stretch: Option<bool>,
    span: Option<bool>,
    app: AppHandle,
    st: State<'_, AppState>,
) -> Res<()> {
    with_book(&st, |b| {
        let cw = content_width(b);
        b.edit("שינוי תמונה", |root, _| {
            let p = root
                .sections
                .iter_mut()
                .flat_map(|s| s.flows.iter_mut())
                .flat_map(|f| f.paragraphs.iter_mut())
                .find(|p| p.id.to_string() == par_id)
                .ok_or("אין תמונה כזו")?;
            if p.image.is_none() {
                return Err("אין תמונה כזו".into());
            }
            if let Some(on) = span {
                p.style_patches.retain(|s| s.column_span.is_none());
                if on {
                    p.style_patches.push(tok_core::styles::StylePatch {
                        column_span: Some(tok_core::styles::ColumnSpanMode::SpanAllColumns),
                        ..Default::default()
                    });
                }
            }
            let img = p.image.as_mut().ok_or("אין תמונה כזו")?;
            if let Some(f) = frac {
                size_image(img, f, cw);
                img.page_fill = Default::default();
            }
            if let Some(f) = fill {
                use tok_core::model::ImagePageFill as F;
                img.page_fill = match f.as_str() {
                    "margins" => F::Margins,
                    "page" => F::Page,
                    _ => F::None,
                };
            }
            if let Some(s) = stretch {
                img.stretch = s;
            }
            if let Some(a) = align {
                use tok_core::styles::TextAlignment as A;
                img.alignment = match a.as_str() {
                    "left" => A::Left,
                    "right" => A::Right,
                    _ => A::Center,
                };
            }
            Ok::<_, String>(())
        })
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// A stored picture as a data URL, for the editor to show.
#[tauri::command]
pub fn image_data(path: String, st: State<'_, AppState>) -> Res<String> {
    with_book(&st, |b| {
        let bytes = b.pkg.assets.get(&path).ok_or("התמונה חסרה בקובץ הספר")?;
        Ok(crate::svg::data_url(&path, bytes))
    })
}

// ------------------------------------------------------- ready-made pages

#[tauri::command]
pub fn page_tpl_catalog() -> crate::pagetpl::Catalog {
    crate::pagetpl::catalog()
}

/// A fresh ready-made page of a kind, with its own frame, ornament and sample lines.
#[tauri::command]
pub fn page_tpl_new(kind: String) -> crate::pagetpl::PageTpl {
    crate::pagetpl::PageTpl::new(&kind)
}

/// Sets a part's ready-made page, or takes it away. Taken away with
/// `to_text`, its lines become the part's paragraphs, so nothing is lost.
#[tauri::command]
pub fn set_page_tpl(
    part_id: String,
    tpl: Option<crate::pagetpl::PageTpl>,
    to_text: Option<bool>,
    app: AppHandle,
    st: State<'_, AppState>,
) -> Res<()> {
    with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        let label = if tpl.is_some() { "דף הקדשה" } else { "טקסט חופשי" };
        b.edit(label, |root, meta| {
            let m = meta.parts.entry(part_id.clone()).or_default();
            let old = m.page.take();
            m.page = tpl;
            if to_text == Some(true) {
                if let (Some(old), Some(sec)) = (old, root.sections.iter_mut().find(|s| s.id.to_string() == part_id)) {
                    if let Some(flow) = sec.main_flow_mut() {
                        let mut idx = None;
                        flow.paragraphs = old
                            .lines
                            .iter()
                            .flat_map(|l| {
                                let t = if l.role == "name" {
                                    [l.pre.trim(), l.text.trim(), l.suf.trim()].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" ")
                                } else {
                                    l.text.clone()
                                };
                                t.lines().map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect::<Vec<_>>()
                            })
                            .map(|t| {
                                let i = next_index(idx.as_ref(), None);
                                idx = Some(i.clone());
                                ParagraphNode::new(i, "copyright", &t)
                            })
                            .collect();
                    }
                }
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// A ready-made page as it would come out in this book's page size and
/// margins, as SVG, for the form's gallery.
#[tauri::command]
pub fn page_tpl_preview(tpl: crate::pagetpl::PageTpl, st: State<'_, AppState>) -> Res<String> {
    // The library pictures it uses, as the book keeps them.
    let wanted: Vec<String> = [tpl.frame_img.as_ref(), tpl.orn_img.as_ref()].into_iter().flatten().map(|i| i.asset.clone()).collect();
    let (mut root, mut meta, engine, assets) = with_book(&st, |b| {
        let assets: HashMap<String, Vec<u8>> = wanted.iter().filter_map(|a| b.pkg.assets.get(a).map(|v| (a.clone(), v.clone()))).collect();
        Ok((b.root.clone(), b.meta.clone(), b.engine.clone(), assets))
    })?;
    let sec = SectionNode::new("תצוגה", "page");
    let mut pm = PartMeta::for_kind("dedication");
    pm.page = Some(tpl);
    meta.parts = HashMap::from([(sec.id.to_string(), pm)]);
    root.sections = vec![sec];
    let lay = compute_layout(&root, &meta, &engine, 0);
    let page = lay.pages.iter().find(|p| !p.is_blank).ok_or("אין עמוד")?;
    let mut cache = st.0.glyphs.lk();
    Ok(crate::svg::page_svg(page, &engine.font_manager, &mut cache, &assets))
}

// ------------------------------------------------------------------ parts

fn default_part_name(kind: &str) -> &'static str {
    match kind {
        "cover" => "שער",
        "copyright" => "גב השער",
        "approvals" => "הסכמות ומכתבי ברכה",
        "preface" => "הקדמה",
        "toc" => "תוכן עניינים",
        "body" => "גוף הספר",
        "appendix" => "נספח",
        "index" => "מפתח",
        "dedication" => "הקדשה ולעילוי נשמת",
        "notes" => "הערות ותיקונים",
        "blank" => "עמוד ריק",
        _ => "חלק חדש",
    }
}

#[tauri::command]
pub fn add_part(kind: String, after: Option<String>, app: AppHandle, st: State<'_, AppState>) -> Res<String> {
    let id = with_book(&st, |b| {
        let id = b.edit("הוספת חלק", |root, meta| {
            let mut sec = SectionNode::new(default_part_name(&kind), "page");
            let mut pm = PartMeta::for_kind(&kind);
            if kind == "dedication" {
                // Starts as a ready-made page; the form can turn it into free text.
                pm.page = Some(crate::pagetpl::PageTpl::default());
            }
            meta.parts.insert(sec.id.to_string(), pm);
            if let Some(flow) = sec.main_flow_mut() {
                flow.paragraphs.clear();
                if kind != "blank" {
                    // One empty paragraph to type into. A blank page stays
                    // empty on purpose, for hand control of recto and verso.
                    flow.paragraphs.push(ParagraphNode::new(next_index(None, None), "body", ""));
                }
            }
            let id = sec.id.to_string();
            let pos = match kind.as_str() {
                "cover" => 0,
                "appendix" | "index" | "notes" => root.sections.len(),
                _ => after
                    .as_ref()
                    .and_then(|a| root.sections.iter().position(|s| s.id.to_string() == *a))
                    .map_or(root.sections.len(), |i| i + 1),
            };
            root.sections.insert(pos, sec);
            id
        });
        Ok(id)
    })?;
    schedule(&app, &st.0);
    Ok(id)
}

#[tauri::command]
pub fn delete_part(id: String, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        if b.root.sections.len() <= 1 {
            return Err("אי אפשר למחוק את החלק האחרון.".into());
        }
        b.edit("מחיקת חלק", |root, meta| {
            root.sections.retain(|s| s.id.to_string() != id);
            meta.parts.remove(&id);
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

#[tauri::command]
pub fn move_part(id: String, to: usize, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit("שינוי סדר חלקים", |root, _| {
            if let Some(from) = root.sections.iter().position(|s| s.id.to_string() == id) {
                let s = root.sections.remove(from);
                let to = to.min(root.sections.len());
                root.sections.insert(to, s);
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

#[derive(Deserialize)]
pub struct PartPatch {
    name: Option<String>,
    kind: Option<String>,
    numbering: Option<String>,
    restart: Option<bool>,
    start_odd: Option<bool>,
    in_toc: Option<bool>,
    hidden: Option<bool>,
    columns: Option<u8>,
    auto: Option<bool>,
}

#[tauri::command]
pub fn update_part(id: String, patch: PartPatch, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit("הגדרות חלק", |root, meta| {
            if let Some(sec) = root.sections.iter_mut().find(|s| s.id.to_string() == id) {
                if let Some(n) = &patch.name {
                    sec.name = n.clone();
                }
                let m = meta.parts.entry(id.clone()).or_default();
                if let Some(k) = &patch.kind {
                    m.kind = k.clone();
                }
                if let Some(v) = &patch.numbering {
                    m.numbering = v.clone();
                }
                if let Some(v) = patch.restart {
                    m.restart = v;
                }
                if let Some(v) = patch.start_odd {
                    m.start_odd = v;
                }
                if let Some(v) = patch.in_toc {
                    m.in_toc = v;
                }
                if let Some(v) = patch.hidden {
                    m.hidden = v;
                }
                if let Some(v) = patch.columns {
                    m.columns = v;
                }
                if let Some(v) = patch.auto {
                    m.auto = v;
                }
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

// ----------------------------------------------------------------- design

#[tauri::command]
pub fn get_design(st: State<'_, AppState>) -> Res<Design> {
    with_book(&st, |b| Ok(b.meta.design.clone()))
}

fn refresh_fonts(b: &mut Book, catalog: &[crate::fonts::FontEntry]) {
    let fams = used_families(&b.root, &b.meta);
    let mut fm = b.fonts.clone();
    let (stamps, _missing) = crate::fonts::ensure(&mut fm, catalog, &fams);
    b.fonts = fm.clone();
    b.engine = Arc::new(tok_typeset::engine::TypesettingEngine::with_font_manager(
        crate::book::engine_config_for(&b.meta.design),
        fm,
    ));
    b.meta.fonts = stamps;
}

#[tauri::command]
pub fn set_design(design: Design, label: Option<String>, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    let catalog = st.0.catalog.lk().clone();
    with_book(&st, |b| {
        // Any font the design names (the text styles' and the contents' too) is loaded.
        let fonts_changed = b.meta.design.families() != design.families();
        let l = label.unwrap_or_else(|| "שינוי עיצוב".into());
        b.edit(&l, |_, meta| {
            meta.design = design;
        });
        if fonts_changed {
            refresh_fonts(b, &catalog);
            b.sync_meta();
        }
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

#[tauri::command]
pub fn apply_template(id: String, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    let catalog = st.0.catalog.lk().clone();
    with_book(&st, |b| {
        b.edit("החלפת תבנית", |_, meta| {
            let keep_size = (meta.design.page_w, meta.design.page_h);
            let extra = std::mem::take(&mut meta.design.extra_heads);
            // Text styles hold only what differs from the body: they stay, over the new body.
            let texts = std::mem::take(&mut meta.design.text_styles);
            let toc = (
                std::mem::take(&mut meta.design.toc_styles),
                std::mem::take(&mut meta.design.toc_title),
                meta.design.toc_title_size,
            );
            meta.design = Design::preset(&id);
            meta.design.text_styles = texts;
            (meta.design.toc_styles, meta.design.toc_title, meta.design.toc_title_size) = toc;
            // The user's own heading styles stay; they follow the new look of their level.
            meta.design.extra_heads = extra
                .into_iter()
                .map(|e| {
                    let key = e.id.split_once('-').map_or("", |x| x.1).to_string();
                    let fresh = meta.design.new_extra_head(&e.name, e.level(), &key);
                    crate::design::HeadStyle { chapter: e.chapter, in_toc: e.in_toc, ..fresh }
                })
                .collect();
            meta.template = id.clone();
            // The template sets the style; a size the user chose stays.
            if id == "iyun" || id == "shut" || id == "perush" {
                meta.design.page_w = keep_size.0;
                meta.design.page_h = keep_size.1;
            }
        });
        refresh_fonts(b, &catalog);
        b.sync_meta();
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

#[tauri::command]
pub fn mark_step(step: String, done: bool, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.meta.steps_done.retain(|s| s != &step);
        if done {
            b.meta.steps_done.push(step);
        }
        b.sync_meta();
        b.dirty = true;
        Ok(())
    })
}

#[tauri::command]
pub fn set_cover(mut cover: Cover, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    // The book's name and author are read from their rows, for the running
    // head and the PDF.
    let image = cover.image.is_some();
    for (role, field) in [("title", &mut cover.title), ("author", &mut cover.author)] {
        if let Some(k) = cover.rows.iter().position(|r| r.role == role && !image) {
            // With the rows set on the same line after it.
            let n = cover.rows[k + 1..].iter().take_while(|r| r.join).count();
            *field = cover.rows[k..=k + n].iter().flat_map(|r| r.text.lines()).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
        }
    }
    with_book(&st, |b| {
        b.edit("עריכת שער", |_, meta| {
            meta.cover = cover;
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// The ornament at the end of every section (None takes it away), the
/// heading level that opens a section (1 or 2), and its width in percent.
#[tauri::command]
pub fn set_chapter_end_ornament(
    img: Option<crate::library::LibImg>,
    level: Option<u8>,
    size: Option<f32>,
    app: AppHandle,
    st: State<'_, AppState>,
) -> Res<()> {
    with_book(&st, |b| {
        b.edit("עיטור בסוף חבורה", |_, meta| {
            meta.chapter_end_orn = img;
            if let Some(l) = level {
                meta.chapter_end_level = l.clamp(1, 4);
            }
            if let Some(s) = size {
                meta.chapter_end_size = s.clamp(0.0, 100.0);
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// The ornament at the ends of the running head's leader line (None takes it away).
#[tauri::command]
pub fn set_header_leader_ornament(img: Option<crate::library::LibImg>, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit("עיטור בקו הכותרת העליונה", |_, meta| {
            meta.header_leader_orn = img;
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// An ornament from the library on the notes' separator (None takes it
/// away): `side` false for its middle, true for its two ends; `stream2`
/// for the separator of the second stream (sources). Choosing one also puts
/// it there.
#[tauri::command]
pub fn set_note_sep_ornament(img: Option<crate::library::LibImg>, side: bool, stream2: Option<bool>, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    let two = stream2.unwrap_or(false);
    with_book(&st, |b| {
        b.edit("עיטור בקו ההערות", |_, meta| {
            let mut sep = if two { meta.design.note2.sep.clone() } else { meta.design.note_sep() };
            if side {
                // A half ornament stays one ("orn1"); taking it away leaves a plain end.
                let had = sep.ends == "orn" || sep.ends == "orn1";
                sep.ends = match (img.is_some(), sep.ends == "orn1") {
                    (true, true) => "orn1".into(),
                    (true, false) => "orn".into(),
                    (false, _) if had => "none".into(),
                    _ => sep.ends.clone(),
                };
                if two { meta.note2_sep_side_orn = img } else { meta.note_sep_side_orn = img }
            } else {
                sep.mid = if img.is_some() { "orn".into() } else if sep.mid == "orn" { "none".into() } else { sep.mid.clone() };
                if two { meta.note2_sep_orn = img } else { meta.note_sep_orn = img }
            }
            let d = &mut meta.design;
            if two {
                d.note2.sep = sep;
            } else {
                d.note_sep_ends = sep.ends;
                d.note_sep_mid = sep.mid;
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// The ornament at every chapter opening (None takes it away), where it
/// goes ("before" or "after" the heading), its width in percent (0: by its
/// shape), the space between it and the heading in points, and whether below
/// the heading it goes under the lower headings that follow it at once too
/// (`group_n` of them, 0: all).
/// With `level` 2 it is the ornament at every heading 2 instead.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn set_chapter_ornament(
    img: Option<crate::library::LibImg>,
    pos: Option<String>,
    size: Option<f32>,
    gap: Option<f32>,
    group: Option<bool>,
    group_n: Option<u8>,
    level: Option<u8>,
    app: AppHandle,
    st: State<'_, AppState>,
) -> Res<()> {
    let two = level == Some(2);
    with_book(&st, |b| {
        b.edit(if two { "עיטור בכותרת 2" } else { "עיטור בפתיחת פרק" }, |_, meta| {
            let (o, p0, s0, g0, gr0, n0) = if two {
                (&mut meta.head2_orn, &mut meta.head2_orn_pos, &mut meta.head2_orn_size, &mut meta.head2_orn_gap, &mut meta.head2_orn_group, &mut meta.head2_orn_group_n)
            } else {
                (&mut meta.chapter_orn, &mut meta.chapter_orn_pos, &mut meta.chapter_orn_size, &mut meta.chapter_orn_gap, &mut meta.chapter_orn_group, &mut meta.chapter_orn_group_n)
            };
            if let Some(g) = group {
                *gr0 = g;
            }
            if let Some(n) = group_n {
                *n0 = n.min(9);
            }
            *o = img;
            if let Some(p) = pos {
                *p0 = p;
            }
            if let Some(s) = size {
                *s0 = s.clamp(0.0, 100.0);
            }
            if let Some(g) = gap {
                *g0 = g.clamp(0.0, 144.0);
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// The ornament under the title of the table of contents (None takes it
/// away) and its width in percent of the column (0: by its shape).
#[tauri::command]
pub fn set_toc_ornament(img: Option<crate::library::LibImg>, size: Option<f32>, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit("עיטור בתוכן העניינים", |_, meta| {
            meta.toc_orn = img;
            if let Some(s) = size {
                meta.toc_orn_size = s.clamp(0.0, 100.0);
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// A picture from the library on the divider pages: "frame" (around the
/// page) or "sep" (between the names). Choosing one sets the page to use
/// it; taking it away goes back to no frame / a plain line.
#[tauri::command]
pub fn set_divider_image(which: String, img: Option<crate::library::LibImg>, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit("עיצוב החוצץ", |_, meta| {
            let d = &mut meta.design;
            if which == "frame" {
                d.divider_look = if img.is_some() { "img".into() } else if d.divider_look == "img" { "none".into() } else { d.divider_look.clone() };
                meta.divider_frame = img;
            } else {
                d.divider_sep = if img.is_some() { "orn".into() } else if d.divider_sep == "orn" { "line".into() } else { d.divider_sep.clone() };
                meta.divider_sep_orn = img;
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

#[derive(Deserialize, Default)]
pub struct TocStylePatch {
    show: Option<bool>,
    page: Option<bool>,
    size: Option<f32>,
    bold: Option<bool>,
    indent: Option<f32>,
}

/// How the headings of one style show in the table of contents. The style's
/// current look (set or by default) is kept where the patch says nothing.
#[tauri::command]
pub fn set_toc_style(style: String, patch: TocStylePatch, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit("סגנון בתוכן העניינים", |_, meta| apply_toc_style(&mut meta.design, &style, &patch));
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

fn apply_toc_style(d: &mut Design, style: &str, p: &TocStylePatch) {
    let mut t = d.toc_style(style);
    if let Some(v) = p.show {
        t.show = v;
    }
    if let Some(v) = p.page {
        t.page = v;
    }
    if let Some(v) = p.size {
        t.size = v.clamp(0.0, 40.0);
    }
    if let Some(v) = p.bold {
        t.bold = v;
    }
    if let Some(v) = p.indent {
        t.indent = v.min(200.0);
    }
    d.toc_styles.retain(|x| x.style != style);
    d.toc_styles.push(t);
}

/// Deletes every empty paragraph of a style, in the whole book (such as the
/// empty paragraphs an ornament stood in, in the Word file). Returns how
/// many went.
#[tauri::command]
pub fn delete_empty_paragraphs(style: String, app: AppHandle, st: State<'_, AppState>) -> Res<usize> {
    let n = with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        let empty = |p: &ParagraphNode| p.style_id == style && p.text.trim().is_empty() && p.image.is_none() && p.ornament.is_none();
        let count: usize = b.root.sections.iter().filter_map(|s| s.main_flow()).map(|f| f.paragraphs.iter().filter(|p| empty(p)).count()).sum();
        if count == 0 {
            return Ok(0);
        }
        b.edit("מחיקת פסקאות ריקות", |root, _| {
            for sec in root.sections.iter_mut() {
                let Some(flow) = sec.main_flow_mut() else { continue };
                // A part is not left with no paragraph at all.
                if flow.paragraphs.iter().all(|p| empty(p)) {
                    flow.paragraphs.truncate(1);
                    continue;
                }
                flow.paragraphs.retain(|p| !empty(p));
            }
        });
        Ok(count)
    })?;
    if n > 0 {
        schedule(&app, &st.0);
    }
    Ok(n)
}

/// What deleting the content of some pages would take: the paragraphs that
/// begin on them (a paragraph that begins on an earlier page stays, and one
/// that begins on them goes whole, even where it runs on past them).
#[derive(Serialize)]
pub struct PagesContent {
    ids: Vec<String>,
    words: usize,
    parts: Vec<String>,
    /// A paragraph from before the pages runs onto them and stays.
    spill_before: bool,
    /// The last paragraph that goes runs on past the pages (to this page).
    spill_after: Option<usize>,
    /// The layout is older than the text: the pages may have moved.
    stale: bool,
}

#[tauri::command]
pub fn pages_content(pages: Vec<usize>, st: State<'_, AppState>) -> Res<PagesContent> {
    with_book(&st, |b| {
        let l = b.layout.as_ref().ok_or("העימוד עדיין לא מוכן")?;
        let want: std::collections::HashSet<usize> = pages.iter().copied().collect();
        // First and last page of every paragraph, text lines and pictures alike.
        let mut span: HashMap<String, (usize, usize)> = HashMap::new();
        for p in &l.pages {
            let ids = p
                .frames
                .iter()
                .filter(|f| f.flow_id != "header")
                .flat_map(|f| f.lines.iter().filter_map(|ln| ln.paragraph_id))
                .chain(p.images.iter().filter_map(|i| i.paragraph_id));
            for id in ids {
                let e = span.entry(id.to_string()).or_insert((p.page_index, p.page_index));
                e.1 = e.1.max(p.page_index);
                e.0 = e.0.min(p.page_index);
            }
        }
        let mut out = PagesContent { ids: vec![], words: 0, parts: vec![], spill_before: false, spill_after: None, stale: l.gen != b.gen };
        let last_page = pages.iter().copied().max().unwrap_or(0);
        for sec in &b.root.sections {
            let Some(flow) = sec.main_flow() else { continue };
            let mut any = false;
            for p in &flow.paragraphs {
                let Some(&(first, last)) = span.get(&p.id.to_string()) else { continue };
                if want.contains(&first) {
                    out.ids.push(p.id.to_string());
                    out.words += p.text.split_whitespace().count();
                    any = true;
                    if last > last_page {
                        out.spill_after = Some(out.spill_after.map_or(last, |x: usize| x.max(last)));
                    }
                } else if (first..=last).any(|i| want.contains(&i)) {
                    out.spill_before = true;
                }
            }
            if any {
                out.parts.push(sec.name.clone());
            }
        }
        Ok(out)
    })
}

/// Deletes paragraphs anywhere in the book, as one step to undo. A footnote
/// whose reference goes, goes with it.
#[tauri::command]
pub fn delete_paragraphs(ids: Vec<String>, label: Option<String>, app: AppHandle, st: State<'_, AppState>) -> Res<usize> {
    let n = with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        let gone: std::collections::HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
        let count: usize = b
            .root
            .sections
            .iter()
            .filter_map(|s| s.main_flow())
            .map(|f| f.paragraphs.iter().filter(|p| gone.contains(p.id.to_string().as_str())).count())
            .sum();
        if count == 0 {
            return Ok(0);
        }
        let label = label.unwrap_or_else(|| "מחיקת פסקאות".into());
        b.edit(&label, |root, _| {
            for sec in root.sections.iter_mut() {
                let refs_before = footnote_refs(sec);
                let Some(flow) = sec.main_flow_mut() else { continue };
                flow.paragraphs.retain(|p| !gone.contains(p.id.to_string().as_str()));
                let refs_after = footnote_refs(sec);
                for g in refs_before.difference(&refs_after) {
                    for f in sec.flows.iter_mut().filter(|f| f.flow_type == tok_core::model::FlowType::Footnote) {
                        f.paragraphs.retain(|p| p.id.to_string() != *g);
                    }
                }
            }
        });
        Ok(count)
    })?;
    if n > 0 {
        schedule(&app, &st.0);
    }
    Ok(n)
}

#[tauri::command]
pub fn set_book_info(title: String, author: String, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit("פרטי הספר", |root, meta| {
            root.metadata.title = title.clone();
            root.metadata.author = author.clone();
            meta.cover.title = title;
            meta.cover.author = author;
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

#[derive(Serialize)]
pub struct FontInfo {
    family: String,
    hebrew: bool,
    niqqud: bool,
    taamim: bool,
    builtin: bool,
}

#[tauri::command]
pub fn list_fonts(st: State<'_, AppState>) -> Vec<FontInfo> {
    let mut v: Vec<FontInfo> = crate::fonts::builtin_entries()
        .into_iter()
        .chain(st.0.catalog.lk().iter().cloned())
        .map(|e| FontInfo { family: e.family, hebrew: e.hebrew, niqqud: e.niqqud, taamim: e.taamim, builtin: e.builtin })
        .collect();
    v.sort_by(|a, b| b.builtin.cmp(&a.builtin).then(a.family.cmp(&b.family)));
    v.dedup_by(|a, b| a.family == b.family);
    v
}

/// Renders up to `pages` pages of the user's own text in another template,
/// without applying it (spec 5.0 hover preview, 5.1 live cards).
#[tauri::command]
pub fn template_preview(id: String, pages: usize, st: State<'_, AppState>) -> Res<Vec<(f32, f32, String)>> {
    let (root, mut meta, fm) = with_book(&st, |b| Ok((b.root.clone(), b.meta.clone(), b.fonts.clone())))?;
    let keep = (meta.design.page_w, meta.design.page_h);
    let _ = keep;
    meta.design = Design::preset(&id);
    // Only the opening of the first body part is typeset: fast enough to run on hover.
    let mut doc = root.clone();
    let body_id = doc
        .sections
        .iter()
        .find(|s| meta.parts.get(&s.id.to_string()).is_some_and(|m| m.kind == "body"))
        .map(|s| s.id);
    doc.sections.retain(|s| Some(s.id) == body_id);
    for s in doc.sections.iter_mut() {
        if let Some(f) = s.main_flow_mut() {
            f.paragraphs.truncate(40);
            if f.paragraphs.is_empty() {
                let idx = tok_core::id::FractionalIndex::initial();
                f.paragraphs.push(ParagraphNode::new(idx.clone(), "h1", "פרק א׳"));
                let n = tok_core::id::FractionalIndex::between(Some(&idx), None).unwrap_or(idx);
                f.paragraphs.push(ParagraphNode::new(
                    n,
                    "body",
                    "טקסט לדוגמה. כך ייראה הספר שלך בתבנית הזאת, עם הפסקאות, הכותרות וההערות כפי שיעמדו בעמוד.",
                ));
            }
        }
    }
    meta.design.apply(&mut doc);
    let mut m2 = meta.clone();
    m2.parts.clear();
    for s in &doc.sections {
        m2.parts.insert(s.id.to_string(), PartMeta::for_kind("body"));
    }
    let engine = tok_typeset::engine::TypesettingEngine::with_font_manager(
        crate::book::engine_config_for(&meta.design),
        fm,
    );
    let mut prep = doc.clone();
    for s in prep.sections.iter_mut() {
        s.column_count = Some(usize::from(meta.design.columns.clamp(1, 4)));
        s.column_gutter_pt = Some(crate::design::mm_to_pt(meta.design.gutter_mm));
    }
    let pages_out = engine.typeset_document(&prep);
    let mut cache = st.0.glyphs.lk();
    Ok(pages_out
        .iter()
        .take(pages.max(1))
        .map(|p| (p.dimensions.width, p.dimensions.height, crate::svg::page_svg(p, &engine.font_manager, &mut cache, &HashMap::new())))
        .collect())
}

// ------------------------------------------------------------ undo / redo

#[tauri::command]
pub fn undo(app: AppHandle, st: State<'_, AppState>) -> Res<Option<String>> {
    let l = with_book(&st, |b| Ok(b.undo()))?;
    schedule(&app, &st.0);
    Ok(l)
}

#[tauri::command]
pub fn redo(app: AppHandle, st: State<'_, AppState>) -> Res<Option<String>> {
    let l = with_book(&st, |b| Ok(b.redo()))?;
    schedule(&app, &st.0);
    Ok(l)
}

#[tauri::command]
pub fn dismiss_notice(kind: String, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.notices.retain(|n| n.kind != kind);
        Ok(())
    })
}

// --------------------------------------------------------------- waivers

#[tauri::command]
pub fn waive(ids: Vec<String>, reason: String, scope: String, app: AppHandle, st: State<'_, AppState>) -> Res<usize> {
    let reason = reason.trim().to_string();
    if reason.chars().count() < 2 || reason.chars().all(|c| !c.is_alphanumeric()) {
        return Err("צריך לכתוב סיבה קצרה.".into());
    }
    let n = with_book(&st, |b| {
        let diags: Vec<DiagItem> = b
            .layout
            .as_ref()
            .map(|l| l.diags.iter().filter(|d| ids.contains(&d.id)).cloned().collect())
            .unwrap_or_default();
        let n = diags.len();
        b.edit("אישור שגיאה", |_, meta| {
            let stamp = files::now_string();
            for d in diags {
                meta.waivers.retain(|w| !(w.code == d.code && w.anchor_paragraph == d.anchor && w.scope == "page"));
                meta.waivers.push(Waiver {
                    id: format!("{}-{}", d.id, stamp),
                    code: d.code.clone(),
                    scope: scope.clone(),
                    anchor_paragraph: d.anchor.clone(),
                    anchor_hash: d.anchor_hash,
                    part_id: d.part_id.clone(),
                    reason: reason.clone(),
                    created: stamp.clone(),
                });
            }
        });
        Ok(n)
    })?;
    {
        let mut s = st.0.settings.lk();
        s.recent_reasons.retain(|r| r != &reason);
        s.recent_reasons.insert(0, reason);
        s.recent_reasons.truncate(8);
        files::save_settings(&st.0.data_dir, &s);
    }
    schedule(&app, &st.0);
    Ok(n)
}

#[tauri::command]
pub fn unwaive(id: String, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        let d = b.layout.as_ref().and_then(|l| l.diags.iter().find(|d| d.id == id).cloned());
        b.edit("ביטול אישור", |_, meta| {
            if let Some(d) = d {
                meta.waivers.retain(|w| {
                    !(w.code == d.code
                        && match w.scope.as_str() {
                            "book" => true,
                            "part" => w.part_id == d.part_id,
                            _ => w.anchor_paragraph == d.anchor,
                        })
                });
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

// --------------------------------------------------------------- search

#[derive(Deserialize, Clone)]
pub struct FindOpts {
    #[serde(default)]
    match_niqqud: bool,
    part_id: Option<String>,
    /// Search the footnotes too.
    #[serde(default)]
    include_notes: bool,
}

#[derive(Serialize)]
pub struct Match {
    part_id: String,
    /// Paragraph of the text; for a match in a footnote, the paragraph that
    /// holds its reference.
    par_id: String,
    /// The footnote the match is in, if it is in one.
    note_id: Option<String>,
    start: usize,
    end: usize,
    context: String,
}

/// Footnote ids a paragraph refers to, in the order of the references.
fn note_refs_in(p: &ParagraphNode) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for sp in &p.spans {
        if let Some(id) = sp.format.character_style_id.as_deref().and_then(|c| c.strip_prefix("fn:")) {
            if !out.iter().any(|o| o == id) {
                out.push(id.to_string());
            }
        }
    }
    out
}

/// Replaces every hit in one paragraph; returns how many.
fn replace_in(p: &mut ParagraphNode, q: &[char], with: &str, keep: bool) -> usize {
    let hits = find_in(&p.text, q, keep);
    if hits.is_empty() {
        return 0;
    }
    let chars: Vec<char> = p.text.chars().collect();
    let mut res = String::new();
    let mut last = 0;
    for (a, e) in &hits {
        res.extend(&chars[last..*a]);
        res.push_str(with);
        last = *e;
    }
    res.extend(&chars[last..]);
    p.text = HebrewNormalizer::normalize(&res);
    p.spans.clear();
    hits.len()
}

fn is_mark(c: char) -> bool {
    ('\u{0591}'..='\u{05C7}').contains(&c)
}

/// (stripped string, map from stripped char index to original char index)
fn stripped(s: &str, keep_marks: bool) -> (Vec<char>, Vec<usize>) {
    let mut out = Vec::new();
    let mut map = Vec::new();
    for (i, c) in s.chars().enumerate() {
        if keep_marks || !is_mark(c) {
            out.push(c);
            map.push(i);
        }
    }
    map.push(s.chars().count());
    (out, map)
}

fn find_in(text: &str, q: &[char], keep: bool) -> Vec<(usize, usize)> {
    let (hay, map) = stripped(text, keep);
    let mut out = Vec::new();
    if q.is_empty() || hay.len() < q.len() {
        return out;
    }
    let mut i = 0;
    while i + q.len() <= hay.len() {
        if hay[i..i + q.len()] == *q {
            let start = map[i];
            // Include marks that follow the last matched letter.
            let mut end = map[i + q.len()];
            if !keep {
                let chars: Vec<char> = text.chars().collect();
                while end < chars.len() && is_mark(chars[end]) {
                    end += 1;
                }
            }
            out.push((start, end));
            i += q.len();
        } else {
            i += 1;
        }
    }
    out
}

#[tauri::command]
pub fn find_text(query: String, opts: FindOpts, st: State<'_, AppState>) -> Res<Vec<Match>> {
    with_book(&st, |b| Ok(find_matches(&b.root, &query, &opts)))
}

/// Matches in reading order: each paragraph of the text, then the footnotes
/// it refers to.
fn find_matches(root: &DocumentRoot, query: &str, opts: &FindOpts) -> Vec<Match> {
    let (q, _) = stripped(query, opts.match_niqqud);
    let mut out = Vec::new();
    let push = |out: &mut Vec<Match>, sid: &str, par: &str, note: Option<&str>, text: &str| {
        for (a, e) in find_in(text, &q, opts.match_niqqud) {
            let chars: Vec<char> = text.chars().collect();
            let from = a.saturating_sub(18);
            let to = (e + 18).min(chars.len());
            out.push(Match {
                part_id: sid.to_string(),
                par_id: par.to_string(),
                note_id: note.map(str::to_string),
                start: a,
                end: e,
                context: chars[from..to].iter().collect(),
            });
        }
    };
    for s in &root.sections {
        let sid = s.id.to_string();
        if opts.part_id.as_ref().is_some_and(|p| *p != sid) {
            continue;
        }
        let notes: Vec<&ParagraphNode> = if opts.include_notes {
            s.flows
                .iter()
                .filter(|f| f.flow_type == tok_core::model::FlowType::Footnote)
                .flat_map(|f| f.paragraphs.iter())
                .collect()
        } else {
            vec![]
        };
        if let Some(f) = s.main_flow() {
            for p in &f.paragraphs {
                let pid = p.id.to_string();
                push(&mut out, &sid, &pid, None, &p.text);
                for id in note_refs_in(p) {
                    if let Some(n) = notes.iter().find(|n| n.id.to_string() == id) {
                        push(&mut out, &sid, &pid, Some(&id), &n.text);
                    }
                }
                if out.len() >= 1000 {
                    out.truncate(1000);
                    return out;
                }
            }
        }
    }
    out
}

#[tauri::command]
pub fn replace_text(
    query: String,
    with: String,
    opts: FindOpts,
    only: Option<Vec<String>>,
    app: AppHandle,
    st: State<'_, AppState>,
) -> Res<usize> {
    let n = with_book(&st, |b| {
        let (q, _) = stripped(&query, opts.match_niqqud);
        let mut total = 0usize;
        b.edit("החלפת טקסט", |root, _| {
            for s in root.sections.iter_mut() {
                let sid = s.id.to_string();
                if opts.part_id.as_ref().is_some_and(|p| *p != sid) {
                    continue;
                }
                // Only notes whose reference is in the text are searched, as
                // in find_text.
                let refs = if opts.include_notes { footnote_refs(s) } else { Default::default() };
                let main_id = s.main_flow().map(|f| f.id.clone());
                for f in s.flows.iter_mut() {
                    let is_main = main_id.as_ref() == Some(&f.id);
                    let is_note = f.flow_type == tok_core::model::FlowType::Footnote;
                    if !is_main && !is_note {
                        continue;
                    }
                    for p in f.paragraphs.iter_mut() {
                        let id = p.id.to_string();
                        if is_note && !refs.contains(&id) {
                            continue;
                        }
                        if only.as_ref().is_some_and(|o| !o.contains(&id)) {
                            continue;
                        }
                        total += replace_in(p, &q, &with, opts.match_niqqud);
                    }
                }
            }
        });
        Ok(total)
    })?;
    schedule(&app, &st.0);
    Ok(n)
}

pub fn hash(s: &str) -> u64 {
    text_hash(s)
}

pub fn unused(_: HashMap<String, String>) {}

const SAMPLE_TEXT: &str = "זהו טקסט לדוגמה שמראה איך ייראה הספר בעמוד. כאן יופיעו הפסקאות של הספר שלך, בגופן, בגודל ובמרווחים של התבנית שבחרת.\nפסקה שנייה, כדי שיהיה אפשר לראות את המרווח בין פסקאות ואת היישור של השורות.";

/// Cover and first page of a book that does not exist yet, for the wizard.
#[tauri::command]
pub async fn wizard_preview(inp: NewBookIn, st: State<'_, AppState>) -> Res<Vec<(f32, f32, String)>> {
    let mut inp = inp;
    inp.docx = None;
    inp.docx_map = None;
    inp.docx_files = None;
    if inp.text.as_deref().unwrap_or("").trim().is_empty() {
        inp.text = Some(SAMPLE_TEXT.to_string());
    }
    let mut b = build_new_book(&inp, FontManager::default(), None);
    let lay = b.relayout_now();
    let mut out = Vec::new();
    let mut cache = st.0.glyphs.lk();
    let body_page = lay
        .page_part
        .iter()
        .position(|pid| b.meta.parts.get(pid).is_some_and(|m| m.kind == "body"));
    for idx in [Some(0usize), body_page].into_iter().flatten() {
        if let Some(p) = lay.pages.get(idx) {
            out.push((p.dimensions.width, p.dimensions.height, crate::svg::page_svg(p, &b.engine.font_manager, &mut cache, &HashMap::new())));
        }
    }
    Ok(out)
}

/// Where the text cursor stands on the pages.
#[tauri::command]
pub fn caret_box(par_id: String, offset: usize, st: State<'_, AppState>) -> Res<Option<crate::layout::CaretBox>> {
    with_book(&st, |b| {
        let Some(l) = &b.layout else { return Ok(None) };
        Ok(crate::layout::caret_box(&b.root, &b.meta, l, &par_id, offset))
    })
}

/// The place in the text under a click on a page (point in points).
#[tauri::command]
pub fn hit_text(page: usize, x: f32, y: f32, st: State<'_, AppState>) -> Res<Option<crate::layout::TextSpot>> {
    with_book(&st, |b| {
        let Some(l) = &b.layout else { return Ok(None) };
        Ok(crate::layout::hit_text(&b.root, &b.meta, l, page, x, y))
    })
}

/// The page a paragraph starts on.
#[tauri::command]
pub fn locate(par_id: String, st: State<'_, AppState>) -> Res<Option<usize>> {
    with_book(&st, |b| {
        let Some(l) = &b.layout else { return Ok(None) };
        for p in &l.pages {
            for f in &p.frames {
                for ln in &f.lines {
                    if ln.paragraph_id.is_some_and(|i| i.to_string() == par_id) {
                        return Ok(Some(p.page_index));
                    }
                }
            }
        }
        Ok(None)
    })
}

#[tauri::command]
pub fn set_page_break(part_id: String, par_id: String, on: bool, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit("מעבר עמוד", |root, _| {
            if let Some(sec) = root.sections.iter_mut().find(|s| s.id.to_string() == part_id) {
                for f in sec.flows.iter_mut() {
                    for p in f.paragraphs.iter_mut().filter(|p| p.id.to_string() == par_id) {
                        let mut o = p.overrides.clone().unwrap_or_default();
                        o.page_break_mode = if on { tok_core::overrides::PageBreakMode::Page } else { tok_core::overrides::PageBreakMode::Auto };
                        p.overrides = if o == Default::default() { None } else { Some(o) };
                    }
                }
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// Lets a heading end a column (never a page), so that the columns of its
/// page can end together: for a page where the heading would otherwise open
/// the next column and leave the one before it short.
#[tauri::command]
pub fn set_head_col_end(par_id: String, on: bool, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit(if on { "כותרת בסוף טור" } else { "ביטול כותרת בסוף טור" }, |root, _| {
            for p in root.sections.iter_mut().flat_map(|s| s.flows.iter_mut()).flat_map(|f| f.paragraphs.iter_mut()).filter(|p| p.id.to_string() == par_id) {
                let mut o = p.overrides.clone().unwrap_or_default();
                o.may_end_column = on;
                p.overrides = if o == Default::default() { None } else { Some(o) };
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}


/// Sets a table of contents line by hand: its own text (None or empty goes
/// back to the heading's text) and whether it is left out.
#[tauri::command]
pub fn set_toc_entry(par_id: String, text: Option<String>, hidden: bool, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit("עריכת תוכן העניינים", |_, meta| {
            match text.as_deref().map(str::trim) {
                Some(t) if !t.is_empty() => {
                    meta.toc_overrides.insert(par_id.clone(), t.to_string());
                }
                _ => {
                    meta.toc_overrides.remove(&par_id);
                }
            }
            meta.toc_hidden.retain(|x| *x != par_id);
            if hidden {
                meta.toc_hidden.push(par_id.clone());
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// Marks paragraphs to be numbered, or takes the mark off. Marking turns
/// paragraph numbering on, in letters when it was off, for the marked
/// paragraphs only.
#[tauri::command]
pub fn set_paragraphs_numbered(ids: Vec<String>, on: bool, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit(if on { "מספור פסקאות" } else { "הסרת מספור פסקאות" }, |_, meta| {
            meta.par_numbered.retain(|x| !ids.contains(x));
            if on {
                meta.par_numbered.extend(ids.iter().cloned());
                if meta.design.par_numbers == "off" || meta.design.par_numbers.is_empty() {
                    meta.design.par_numbers = "hebrew".into();
                }
                meta.design.par_number_scope = "marked".into();
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

// ----------------------------------------------------------------- footnotes

#[cfg(test)]
pub fn footnote_refs_of(sec: &SectionNode) -> std::collections::HashSet<String> {
    footnote_refs(sec)
}

/// Ids of the footnotes the section's text refers to.
fn footnote_refs(sec: &SectionNode) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    if let Some(f) = sec.main_flow() {
        for p in &f.paragraphs {
            for sp in &p.spans {
                if let Some(id) = sp.format.character_style_id.as_deref().and_then(|c| c.strip_prefix("fn:")) {
                    set.insert(id.to_string());
                }
            }
        }
    }
    set
}

#[derive(Serialize)]
pub struct FootnoteInfo {
    id: String,
    text: String,
    spans: Vec<SpanIo>,
    /// Paragraph holding the reference.
    par_id: String,
    /// The note's picture, under its text.
    image: Option<NoteImageIo>,
    /// The note's table, under its text (and its picture).
    table: Option<NoteTableIo>,
    /// A note of the second stream (sources).
    stream2: bool,
}

#[derive(Serialize)]
pub struct NoteImageIo {
    asset: String,
    /// Its width as a part of the text block's.
    frac: f32,
    /// "right" | "center" | "left".
    align: String,
}

/// A row of a table in a note: its cells' text side by side with
/// `table::CELL` between them.
#[derive(Serialize, Deserialize, Clone)]
pub struct NoteRowIo {
    text: String,
    #[serde(default)]
    spans: Vec<SpanIo>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct NoteTableIo {
    rows: Vec<NoteRowIo>,
    #[serde(default)]
    table: crate::table::TableMeta,
}

/// What a note holds besides its text, for the notes panel.
fn note_extras(n: &ParagraphNode, meta: &crate::meta::UiMeta, cw: f32) -> (Option<NoteImageIo>, Option<NoteTableIo>) {
    let image = n.image.as_ref().map(|i| NoteImageIo {
        asset: i.asset_path.clone(),
        frac: (i.width_pt / cw.max(1.0)).clamp(0.05, 1.0),
        align: match i.alignment {
            tok_core::styles::TextAlignment::Center => "center",
            tok_core::styles::TextAlignment::Left => "left",
            _ => "right",
        }
        .into(),
    });
    let table = meta.note_tables.get(&n.id.to_string()).filter(|t| !t.rows.is_empty()).map(|t| NoteTableIo {
        rows: t
            .rows
            .iter()
            .map(|r| {
                let mut p = ParagraphNode::new(n.index.clone(), "", &r.text);
                p.spans = r.spans.clone();
                NoteRowIo { text: r.text.clone(), spans: spans_out(&p) }
            })
            .collect(),
        table: t.table.clone(),
    });
    (image, table)
}

/// The footnotes of a part in the order of their references in the text.
#[tauri::command]
pub fn part_footnotes(part_id: String, st: State<'_, AppState>) -> Res<Vec<FootnoteInfo>> {
    with_book(&st, |b| {
        let cw = content_width(b);
        let Some(sec) = b.root.sections.iter().find(|s| s.id.to_string() == part_id) else {
            return Ok(vec![]);
        };
        let mut out = Vec::new();
        let notes: Vec<&ParagraphNode> = sec
            .flows
            .iter()
            .filter(|f| f.flow_type == tok_core::model::FlowType::Footnote)
            .flat_map(|f| f.paragraphs.iter())
            .collect();
        if let Some(main) = sec.main_flow() {
            for p in &main.paragraphs {
                for sp in &p.spans {
                    let Some(id) = sp.format.character_style_id.as_deref().and_then(|c| c.strip_prefix("fn:")) else { continue };
                    if let Some(n) = notes.iter().find(|n| n.id.to_string() == id) {
                        if !out.iter().any(|o: &FootnoteInfo| o.id == id) {
                            let (image, table) = note_extras(n, &b.meta, cw);
                            let stream2 = n.style_id == crate::design::NOTE2;
                            out.push(FootnoteInfo { id: id.to_string(), text: n.text.clone(), spans: spans_out(n), par_id: p.id.to_string(), image, table, stream2 });
                        }
                    }
                }
            }
        }
        Ok(out)
    })
}

/// Creates an empty footnote, of the second stream (sources) with
/// `stream2`; the caller puts its reference in the text.
#[tauri::command]
pub fn add_footnote(part_id: String, stream2: Option<bool>, app: AppHandle, st: State<'_, AppState>) -> Res<String> {
    let style = if stream2.unwrap_or(false) { crate::design::NOTE2 } else { "note" };
    let id = with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        b.edit("הוספת הערה", |root, _| {
            let sec = root.sections.iter_mut().find(|s| s.id.to_string() == part_id).ok_or("אין חלק כזה")?;
            // Notes that were created but never got a reference in the text go.
            let refs = footnote_refs(sec);
            for f in sec.flows.iter_mut().filter(|f| f.flow_type == tok_core::model::FlowType::Footnote) {
                f.paragraphs.retain(|p| refs.contains(&p.id.to_string()));
            }
            if !sec.flows.iter().any(|f| f.flow_type == tok_core::model::FlowType::Footnote) {
                sec.flows.push(tok_core::model::Flow::new(tok_core::model::FlowId::new("notes"), tok_core::model::FlowType::Footnote));
            }
            let flow = sec.flows.iter_mut().find(|f| f.flow_type == tok_core::model::FlowType::Footnote).unwrap();
            let prev = flow.paragraphs.last().map(|p| p.index.clone());
            let node = ParagraphNode::new(next_index(prev.as_ref(), None), style, "");
            let id = node.id.to_string();
            flow.paragraphs.push(node);
            Ok::<_, String>(id)
        })
    })?;
    schedule(&app, &st.0);
    Ok(id)
}

#[tauri::command]
pub fn set_footnote(
    part_id: String,
    id: String,
    text: String,
    spans: Vec<SpanIo>,
    app: AppHandle,
    st: State<'_, AppState>,
) -> Res<()> {
    with_book(&st, |b| {
        b.edit("עריכת הערה", |root, _| {
            if let Some(sec) = root.sections.iter_mut().find(|s| s.id.to_string() == part_id) {
                for f in sec.flows.iter_mut().filter(|f| f.flow_type == tok_core::model::FlowType::Footnote) {
                    for p in f.paragraphs.iter_mut().filter(|p| p.id.to_string() == id) {
                        p.text = HebrewNormalizer::normalize(&text);
                        let n = p.text.chars().count();
                        p.spans = tok_core::spans::normalize_spans(
                            spans_in(&spans).into_iter().map(|mut s| {
                                s.start = s.start.min(n);
                                s.end = s.end.min(n);
                                s
                            }).collect(),
                            n,
                        );
                    }
                }
            }
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// Puts a picture under a footnote's text (from the file at `path`), in
/// place of the one it had, or takes it away (`path` None).
#[tauri::command]
pub fn set_note_image(part_id: String, id: String, path: Option<String>, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    let pic = path.as_deref().map(read_picture).transpose()?;
    with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        let cw = content_width(b);
        let label = if pic.is_some() { "תמונה בהערה" } else { "הסרת תמונה מהערה" };
        let img = pic.map(|(asset, bytes, w_px, h_px)| {
            b.pkg.add_image_asset(&asset, bytes);
            let mut img = tok_core::model::ImageAttachment {
                asset_path: asset,
                width_pt: 0.0,
                height_pt: 0.0,
                intrinsic_width_px: w_px,
                intrinsic_height_px: h_px,
                alignment: tok_core::styles::TextAlignment::Right,
                caption: None,
                page_fill: Default::default(),
                stretch: false,
                parts_pt: Vec::new(),
            };
            size_image(&mut img, NOTE_PICTURE_FRAC, cw);
            img
        });
        b.edit(label, |root, _| {
            let note = footnote_mut(root, &part_id, &id).ok_or("אין הערה כזו")?;
            note.image = img;
            Ok::<_, String>(())
        })
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// The width of a picture put in a footnote, as a part of the text block's.
const NOTE_PICTURE_FRAC: f32 = 0.4;

/// Sets the table under a footnote's text (`rows` None: takes it away).
#[tauri::command]
pub fn set_note_table(part_id: String, id: String, rows: Option<Vec<NoteRowIo>>, table: Option<crate::table::TableMeta>, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        let label = if rows.is_some() { "טבלה בהערה" } else { "מחיקת טבלה מהערה" };
        b.edit(label, |root, meta| {
            footnote_mut(root, &part_id, &id).ok_or("אין הערה כזו")?;
            match rows {
                Some(rows) if !rows.is_empty() => {
                    let rows = rows
                        .into_iter()
                        .map(|r| {
                            let text = HebrewNormalizer::normalize(&r.text);
                            let n = text.chars().count();
                            let spans = tok_core::spans::normalize_spans(spans_in(&r.spans).into_iter().filter(|s| s.end <= n).collect(), n);
                            crate::notebox::NoteRow { text, spans }
                        })
                        .collect();
                    let table = table.unwrap_or_else(|| meta.note_tables.get(&id).map(|t| t.table.clone()).unwrap_or_default());
                    meta.note_tables.insert(id.clone(), crate::notebox::NoteTable { rows, table });
                }
                _ => {
                    meta.note_tables.remove(&id);
                }
            }
            Ok::<_, String>(())
        })
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// Moves a footnote to the second stream (sources, `stream2`) or back to
/// the first.
#[tauri::command]
pub fn set_footnote_stream(part_id: String, id: String, stream2: bool, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        let label = if stream2 { "העברה להערות המקורות" } else { "העברה להערות השוליים" };
        b.edit(label, |root, _| {
            let note = footnote_mut(root, &part_id, &id).ok_or("אין הערה כזו")?;
            note.style_id = if stream2 { crate::design::NOTE2.into() } else { "note".into() };
            Ok::<_, String>(())
        })
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// The footnote `id` of part `part_id`.
fn footnote_mut<'a>(root: &'a mut DocumentRoot, part_id: &str, id: &str) -> Option<&'a mut ParagraphNode> {
    root.sections
        .iter_mut()
        .find(|s| s.id.to_string() == part_id)?
        .flows
        .iter_mut()
        .filter(|f| f.flow_type == tok_core::model::FlowType::Footnote)
        .flat_map(|f| f.paragraphs.iter_mut())
        .find(|p| p.id.to_string() == id)
}

// ------------------------------------------------------------ local fitting

/// The layout of the book as it is now (recomputed if an edit is pending).
fn current_layout(b: &mut Book) -> Arc<crate::layout::Layout> {
    match &b.layout {
        Some(l) if l.gen == b.gen => l.clone(),
        _ => b.relayout_now(),
    }
}

#[derive(Serialize)]
pub struct FitResult {
    /// Tightness now set on the paragraph (0 = normal).
    level: i8,
    message: String,
}

/// Tightens (`dir` = -1) or loosens (`dir` = 1) one paragraph by the least
/// amount that takes a line out of it or adds one.
#[tauri::command]
pub async fn fit_paragraph(par_id: String, dir: i8, app: AppHandle, st: State<'_, AppState>) -> Res<FitResult> {
    let r = with_book(&st, |b| {
        let lay = current_layout(b);
        let level = crate::layout::fit_level(&b.root, &b.meta, &b.engine, &lay, &par_id, dir)?;
        let label = if dir < 0 { "הורדת שורה" } else { "הוספת שורה" };
        b.edit(label, |_, meta| {
            if level == 0 {
                meta.par_tight.remove(&par_id);
            } else {
                meta.par_tight.insert(par_id.clone(), level);
            }
        });
        let how = match level {
            0 => "הפסקה חזרה לריווח הרגיל".to_string(),
            l if l < 0 => format!("הפסקה צומצמה ב-{} דרגות", -l),
            l => format!("הפסקה רווחה ב-{l} דרגות"),
        };
        Ok(FitResult { level, message: format!("{label}: {how}.") })
    })?;
    schedule(&app, &st.0);
    Ok(r)
}

/// Puts a paragraph back to normal spacing.
#[tauri::command]
pub fn reset_paragraph_fit(par_id: String, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit("ריווח רגיל לפסקה", |_, meta| {
            meta.par_tight.remove(&par_id);
            meta.par_space.remove(&par_id);
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// Tightness of the paragraphs that have one, by id.
#[tauri::command]
pub fn paragraph_fits(st: State<'_, AppState>) -> Res<HashMap<String, i8>> {
    with_book(&st, |b| {
        let mut all = b.meta.par_tight.clone();
        for (id, k) in &b.meta.par_space {
            all.entry(id.clone()).or_insert(*k);
        }
        Ok(all)
    })
}

#[derive(Serialize)]
pub struct BalanceResult {
    fixed: bool,
    message: String,
}

/// Makes the columns of a page end together: first by tightening or
/// loosening one paragraph on it, and if none works, by spreading the
/// missing height over the page's spaces (`fill`).
#[tauri::command]
pub async fn fix_columns(page: usize, fill: bool, app: AppHandle, st: State<'_, AppState>) -> Res<BalanceResult> {
    // The search lays the book out many times. It works on a copy, so the
    // book stays free for drawing pages and for the regular layout meanwhile.
    let snap = with_book(&st, |b| {
        let lay = current_layout(b);
        let anchor = lay.page_first_par.get(page).cloned().flatten().ok_or("העמוד לא נמצא.")?;
        if fill {
            b.edit("מילוי עמוד", |_, meta| {
                if !meta.page_fill.contains(&anchor) {
                    meta.page_fill.push(anchor.clone());
                }
            });
            return Ok(None);
        }
        Ok(Some((b.root.clone(), b.meta.clone(), b.engine.clone(), lay, b.gen)))
    })?;
    let Some((root, meta, engine, lay, gen)) = snap else {
        schedule(&app, &st.0);
        return Ok(BalanceResult {
            fixed: true,
            message: "הרווח החסר חולק בין הפסקאות והשורות בעמוד הזה בלבד.".into(),
        });
    };
    let short = lay.diags.iter().any(|d| d.page == page && d.code == "SHORT_LAST_PAGE" && d.status != "waived");
    let orn = lay.diags.iter().any(|d| d.page == page && d.code == "SHORT_LAST_PAGE" && d.status != "waived" && d.id.starts_with("SHORT_LAST_PAGE:orn:"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(40);
    let fix = tauri::async_runtime::spawn_blocking(move || crate::layout::solve_balance(&root, &meta, &engine, &lay, page, deadline))
        .await
        .map_err(|e| e.to_string())?;
    let Some(fix) = fix else {
        return Ok(BalanceResult {
            fixed: false,
            message: if short {
                "לא נמצאו בעמודים שלפניו פסקאות שצמצום קל שלהן מכניס את השורות. אפשר לקצר מעט את הטקסט בסוף הקטע, או לאשר את העמוד כמו שהוא."
            } else {
                "לא נמצא בעמוד שינוי קל (צמצום פסקה או הקטנת הרווח סביב כותרת) שפותר את הבעיה."
            }
            .into(),
        });
    };
    let r = with_book(&st, |b| {
        if b.gen != gen {
            return Ok(BalanceResult { fixed: false, message: "הספר השתנה בזמן החיפוש. לחץ שוב על תקן.".into() });
        }
        b.edit("איזון טורים", |_, meta| {
            if let Some(id) = &fix.drop_orn {
                if !meta.end_orn_skip.contains(id) {
                    meta.end_orn_skip.push(id.clone());
                }
            }
            if let Some(id) = &fix.fill {
                if !meta.page_fill.contains(id) {
                    meta.page_fill.push(id.clone());
                }
            }
            for c in &fix.changes {
                if c.space {
                    meta.par_space.insert(c.id.clone(), c.level);
                } else {
                    meta.par_tight.insert(c.id.clone(), c.level);
                }
            }
        });
        // A short summary, not the list of paragraphs: a long list of
        // quotes reads as alarming, and the page itself shows the result.
        let tight = fix.changes.iter().filter(|c| !c.space && c.level < 0).count();
        let loose = fix.changes.iter().filter(|c| !c.space && c.level > 0).count();
        let spaced = fix.changes.iter().any(|c| c.space);
        let count = |n: usize, one: &str, many: &str| if n == 1 { one.to_string() } else { many.replace("{n}", &n.to_string()) };
        let mut what = Vec::new();
        if tight > 0 {
            what.push(count(tight, "צומצמה מעט פסקה אחת", "צומצמו מעט {n} פסקאות"));
        }
        if loose > 0 {
            what.push(count(loose, "רווחה מעט פסקה אחת", "רווחו מעט {n} פסקאות"));
        }
        if spaced {
            what.push("הרווח בין הפסקאות הוקטן מעט".to_string());
        }
        let list = what.join(" ו");
        let message = if fix.drop_orn.is_some() {
            "לא נמצאו בעמודים שלפניו פסקאות שצמצום קל שלהן מכניס את העיטור, ולכן העיטור הושמט בסוף הקטע הזה בלבד.".to_string()
        } else if short {
            format!("בעמודים שלפניו {list}. {}", if orn { "העיטור נכנס לשם, והעמוד שהיה בו רק עיטור נעלם." } else { "השורות נכנסו לשם, והעמוד הכמעט ריק נעלם." })
        } else if fix.fill.is_some() {
            format!("{list}, והרווח החסר חולק בין השורות בעמוד, כך שהטורים מסתיימים יחד. העמוד תוקן.")
        } else if fix.remaining <= crate::layout::GAP_TOLERANCE {
            format!("{list}. העמוד תוקן.")
        } else if fix.remaining >= 100.0 {
            format!("{list}. השורה הבודדת עדיין לא נפתרה לגמרי.")
        } else {
            format!("{list}. נשאר הפרש של {:.1} נקודות; אפשר למלא את העמוד ברווח.", fix.remaining)
        };
        Ok(BalanceResult { fixed: true, message })
    })?;
    if r.fixed {
        schedule(&app, &st.0);
    }
    Ok(r)
}

/// Brings a line that is wider than its column back inside it, by tightening
/// or loosening its paragraph a little.
#[tauri::command]
pub async fn fix_line(par_id: String, app: AppHandle, st: State<'_, AppState>) -> Res<BalanceResult> {
    let (root, meta, engine, lay, gen) = with_book(&st, |b| {
        let lay = current_layout(b);
        Ok((b.root.clone(), b.meta.clone(), b.engine.clone(), lay, b.gen))
    })?;
    let id = par_id.clone();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(40);
    let level = tauri::async_runtime::spawn_blocking(move || crate::layout::solve_line(&root, &meta, &engine, &lay, &id, deadline))
        .await
        .map_err(|e| e.to_string())?;
    let Some(level) = level else {
        return Ok(BalanceResult {
            fixed: false,
            message: "צמצום או ריווח קל של הפסקה לא מכניס את השורה לעמודה. אפשר לשבור את המילה הארוכה ידנית.".into(),
        });
    };
    let r = with_book(&st, |b| {
        if b.gen != gen {
            return Ok(BalanceResult { fixed: false, message: "הספר השתנה בזמן החיפוש. לחץ שוב על תקן.".into() });
        }
        b.edit("התאמת שורה לעמודה", |_, meta| {
            if level == 0 {
                meta.par_tight.remove(&par_id);
            } else {
                meta.par_tight.insert(par_id.clone(), level);
            }
        });
        let what = if level < 0 { "צומצמה" } else { "רווחה" };
        Ok(BalanceResult { fixed: true, message: format!("הפסקה {what} מעט, והשורה נכנסת עכשיו לעמודה.") })
    })?;
    if r.fixed {
        schedule(&app, &st.0);
    }
    Ok(r)
}

/// What "fix all" remembers about a problem it tried: a line by its paragraph,
/// a page problem by the paragraph the page starts with.
fn fix_key(d: &DiagItem) -> String {
    format!("{}:{}", d.code, d.anchor.as_deref().unwrap_or(""))
}

static FIX_ALL_STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Serialize)]
pub struct FixAllResult {
    fixed: usize,
    failed: usize,
    /// Pages (printed numbers) whose problem was left as it was.
    left: Vec<String>,
    stopped: bool,
}

/// Stops "fix all" after the problem it is working on.
#[tauri::command]
pub fn stop_fix_all() {
    FIX_ALL_STOP.store(true, Ordering::SeqCst);
}

/// Fixes, one after another from the start of the book, every problem that has
/// an automatic fix: uneven columns, lone lines and lines wider than their
/// column. Each fix is checked on the book as it stands after the ones before
/// it. Reports progress as "fix-all-progress".
#[tauri::command]
/// With `code`, only the problems of that kind.
pub async fn fix_all(code: Option<String>, app: AppHandle, st: State<'_, AppState>) -> Res<FixAllResult> {
    FIX_ALL_STOP.store(false, Ordering::SeqCst);
    let mut tried: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut res = FixAllResult { fixed: 0, failed: 0, left: Vec::new(), stopped: false };
    let started = std::time::Instant::now();
    loop {
        if FIX_ALL_STOP.load(Ordering::SeqCst) {
            res.stopped = true;
            break;
        }
        // The next problem not tried yet, on the book as it stands now.
        let snap = with_book(&st, |b| {
            let lay = current_layout(b);
            let mut open: Vec<&DiagItem> = lay
                .diags
                .iter()
                .filter(|d| d.status != "waived" && (d.fix == "balance" || d.fix == "fit_line") && !tried.contains(&fix_key(d)))
                .filter(|d| code.as_ref().is_none_or(|c| *c == d.code))
                .collect();
            open.sort_by_key(|d| d.page);
            let total_left = open.len();
            let next = open.first().map(|d| (fix_key(d), d.fix.clone(), d.page, d.anchor.clone(), lay.labels.get(d.page).cloned().unwrap_or_default()));
            Ok(next.map(|n| (n, total_left, b.root.clone(), b.meta.clone(), b.engine.clone(), lay.clone(), b.gen)))
        })?;
        let Some(((did, fix, page, anchor, label), left, root, meta, engine, lay, gen)) = snap else { break };
        tried.insert(did);
        let _ = app.emit(
            "fix-all-progress",
            serde_json::json!({ "page": label, "fixed": res.fixed, "failed": res.failed, "left": left }),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(40);
        // The changes, and the page to fill with space (by its first paragraph).
        type Outcome = (Vec<(String, i8, bool)>, Option<String>);
        let outcome = tauri::async_runtime::spawn_blocking(move || -> Option<Outcome> {
            if fix == "fit_line" {
                let id = anchor?;
                crate::layout::solve_line(&root, &meta, &engine, &lay, &id, deadline).map(|k| (vec![(id, k, false)], None))
            } else {
                crate::layout::solve_balance(&root, &meta, &engine, &lay, page, deadline)
                    .filter(|f| f.remaining <= crate::layout::GAP_TOLERANCE || f.remaining < 100.0 && f.remaining < crate::layout::page_gap(&lay, page))
                    .map(|f| (f.changes.into_iter().map(|c| (c.id, c.level, c.space)).collect(), f.fill))
            }
        })
        .await
        .map_err(|e| e.to_string())?;
        match outcome {
            Some((changes, fill)) => {
                let applied = with_book(&st, |b| {
                    if b.gen != gen {
                        return Ok(false);
                    }
                    b.edit("תיקון אוטומטי", |_, meta| {
                        if let Some(id) = &fill {
                            if !meta.page_fill.contains(id) {
                                meta.page_fill.push(id.clone());
                            }
                        }
                        for (id, k, space) in &changes {
                            let map = if *space { &mut meta.par_space } else { &mut meta.par_tight };
                            if *k == 0 {
                                map.remove(id);
                            } else {
                                map.insert(id.clone(), *k);
                            }
                        }
                    });
                    Ok(true)
                })?;
                if applied {
                    res.fixed += 1;
                } else {
                    // The book was edited meanwhile: stop rather than guess.
                    res.stopped = true;
                    break;
                }
            }
            None => {
                res.failed += 1;
                res.left.push(label);
            }
        }
        if tried.len() > 200 || started.elapsed() > std::time::Duration::from_secs(20 * 60) {
            res.stopped = true;
            break;
        }
    }
    schedule(&app, &st.0);
    Ok(res)
}

#[cfg(test)]
mod para_in_tests {
    use super::*;

    /// A row says whether it starts a table (with its settings), no longer
    /// does (null), or leaves that as it is (left out).
    #[test]
    fn a_paragraph_sent_in_may_set_or_clear_a_table() {
        let p = |v: serde_json::Value| serde_json::from_value::<ParaIn>(v).unwrap().table;
        assert_eq!(p(serde_json::json!({"style": "table", "text": "א\tב"})), None);
        assert_eq!(p(serde_json::json!({"style": "table", "text": "", "table": null})), Some(None));
        assert_eq!(
            p(serde_json::json!({"style": "table", "text": "", "table": {"widths": [0.5, 0.5]}})),
            Some(Some(crate::table::TableMeta { widths: vec![0.5, 0.5], ..Default::default() }))
        );
    }
}

#[cfg(test)]
mod page_image_tests {
    use super::*;

    fn book_with_picture(fill: tok_core::model::ImagePageFill, stretch: bool) -> Book {
        let inp: NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "בדיקה", "author": "", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null, "text": "שורה ראשונה של טקסט\nשורה שנייה של טקסט\nשורה שלישית", "docx": null, "docx_map": null
        }))
        .unwrap();
        let mut b = build_new_book(&inp, tok_typeset::font::FontManager::default(), None);
        let flow = b.root.sections.iter_mut().flat_map(|s| s.flows.iter_mut()).find(|f| f.paragraphs.len() >= 3).expect("a flow with text");
        let idx = tok_core::FractionalIndex::between(Some(&flow.paragraphs[0].index), Some(&flow.paragraphs[1].index)).unwrap();
        let img = tok_core::model::ImageAttachment {
            asset_path: "images/x.png".into(),
            width_pt: 100.0,
            height_pt: 50.0,
            intrinsic_width_px: 1000,
            intrinsic_height_px: 500,
            alignment: tok_core::styles::TextAlignment::Center,
            caption: None,
            page_fill: fill,
            stretch,
            parts_pt: Vec::new(),
        };
        let style = flow.paragraphs[0].style_id.clone();
        flow.paragraphs.insert(1, ParagraphNode::new(idx, style, "").with_image(img));
        b.sync_meta();
        b
    }

    #[test]
    fn picture_takes_a_whole_page() {
        for (fill, stretch) in [(tok_core::model::ImagePageFill::Page, true), (tok_core::model::ImagePageFill::Page, false), (tok_core::model::ImagePageFill::Margins, true)] {
            let mut b = book_with_picture(fill, stretch);
            let lay = b.relayout_now();
            let (pi, page) = lay.pages.iter().enumerate().find(|(_, p)| !p.images.is_empty()).expect("picture placed");
            let r = page.images[0].rect;
            let (pw, ph) = (page.dimensions.width, page.dimensions.height);
            println!("{fill:?} stretch={stretch} page {pi} of {} rect {:?} page {pw}x{ph}", lay.pages.len(), r);
            let words: usize = page.frames.iter().flat_map(|f| f.lines.iter()).map(|l| l.glyphs.len()).sum();
            assert_eq!(words, 0, "nothing else on the picture page (no text, head or number)");
            match (fill, stretch) {
                (tok_core::model::ImagePageFill::Page, true) => {
                    assert!(r.x < 0.0 && r.y < 0.0 && r.width > pw && r.height > ph);
                }
                (tok_core::model::ImagePageFill::Page, false) => {
                    assert!((r.width - pw).abs() < 0.5 && (r.height - pw / 2.0).abs() < 0.5);
                }
                _ => assert!(r.x > 0.0 && r.width < pw),
            }
            // Text before and after it on other pages.
            assert!(pi > 0 && pi + 1 < lay.pages.len(), "text before and after the picture page");
        }
    }
}

#[cfg(test)]
mod library_page_tests {
    use super::*;
    use crate::library::LibImg;

    fn new_book(text: &str) -> Book {
        let inp: NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "שם הספר", "author": "המחבר", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null, "text": text, "docx": null, "docx_map": null
        }))
        .unwrap();
        build_new_book(&inp, tok_typeset::font::FontManager::default(), None)
    }

    /// The title page in a library frame, with an ornament under the title.
    #[test]
    fn cover_in_a_library_frame() {
        let mut b = new_book("שורה ראשונה");
        b.meta.cover.title = "שם הספר".into();
        b.meta.cover.author = "המחבר".into();
        b.meta.cover.place = "ירושלים".into();
        b.meta.cover.frame = Some(LibImg { asset: "images/f.jpg".into(), w_px: 780, h_px: 1000, opening: Some([0.15, 0.15, 0.85, 0.85]), name: "f".into(), inset: None, inset_tb: None });
        b.meta.cover.ornament = Some(LibImg { asset: "images/o.png".into(), w_px: 400, h_px: 80, opening: None, name: "o".into(), inset: None, inset_tb: None });
        b.sync_meta();
        let lay = b.relayout_now();
        let cover_id = b.meta.parts.iter().find(|(_, m)| m.kind == "cover").map(|(k, _)| k.clone()).expect("a cover");
        let first = b.root.sections.iter().position(|s| s.id.to_string() == cover_id).unwrap();
        let page = lay.pages.iter().filter(|p| !p.is_blank).nth(first).expect("cover page");
        assert_eq!(page.images.first().map(|i| i.asset_path.as_str()), Some("images/f.jpg"));
        let fr = page.images[0].rect;
        let orn = page.images.iter().find(|i| i.asset_path == "images/o.png").expect("ornament");
        assert!((orn.rect.height / orn.rect.width - 0.2).abs() < 0.01);
        let (top, bottom) = (fr.y + fr.height * 0.15, fr.y + fr.height * 0.85);
        let mut n = 0;
        for f in &page.frames {
            for l in f.lines.iter().filter(|l| !l.glyphs.is_empty()) {
                let y = f.rect.y + l.baseline_y;
                n += 1;
                assert!(y > top && y < bottom + 2.0, "line at {y} outside {top}..{bottom}");
            }
        }
        assert!(n >= 3, "title, author and place ({n})");
    }

    /// The title page as one picture of the user's: the picture alone on
    /// the page (no lines, frame, running head or number), to the edges of
    /// the page or inside the margins.
    #[test]
    fn cover_as_one_picture() {
        for fill in ["", "margins"] {
            let mut b = new_book("שורה ראשונה");
            b.meta.cover.title = "שם הספר".into();
            b.meta.cover.author = "המחבר".into();
            b.meta.cover.frame = Some(LibImg { asset: "images/f.jpg".into(), w_px: 780, h_px: 1000, opening: Some([0.15, 0.15, 0.85, 0.85]), name: "f".into(), inset: None, inset_tb: None });
            b.meta.cover.image = Some(LibImg { asset: "images/cover.jpg".into(), w_px: 1700, h_px: 2400, opening: None, name: "שער".into(), inset: None, inset_tb: None });
            b.meta.cover.image_fill = fill.into();
            b.sync_meta();
            let lay = b.relayout_now();
            let cover_id = b.meta.parts.iter().find(|(_, m)| m.kind == "cover").map(|(k, _)| k.clone()).expect("a cover");
            let first = b.root.sections.iter().position(|s| s.id.to_string() == cover_id).unwrap();
            let page = lay.pages.iter().filter(|p| !p.is_blank).nth(first).expect("cover page");
            assert_eq!(page.images.len(), 1, "the picture alone, no frame");
            assert_eq!(page.images[0].asset_path, "images/cover.jpg");
            assert!(page.ornaments.is_empty());
            let glyphs: usize = page.frames.iter().flat_map(|f| f.lines.iter()).map(|l| l.glyphs.len()).sum();
            assert_eq!(glyphs, 0, "no lines on the picture");
            let r = page.images[0].rect;
            let (pw, ph) = (page.dimensions.width, page.dimensions.height);
            assert!((r.height / r.width - 2400.0 / 1700.0).abs() < 0.01, "kept in proportion");
            if fill.is_empty() {
                assert!(r.width >= pw - 0.5 || r.height >= ph - 0.5, "to the edges: {r:?} on {pw}x{ph}");
            } else {
                assert!(r.x > 0.0 && r.width < pw - 20.0, "inside the margins: {r:?}");
            }
        }
    }

    /// A gate from the program's library on the title page: drawn for the
    /// page, and the lines kept below its head and above its foot.
    #[test]
    fn cover_in_a_library_gate() {
        let mut b = new_book("שורה ראשונה");
        b.meta.cover.title = "שם הספר".into();
        b.meta.cover.author = "המחבר".into();
        b.meta.cover.place = "ירושלים".into();
        b.meta.cover.frame = Some(LibImg { asset: "ornaments/g.svg".into(), w_px: 700, h_px: 1000, opening: None, name: "g".into(), inset: Some(0.14), inset_tb: Some([0.34, 0.24]) });
        b.sync_meta();
        let lay = b.relayout_now();
        let cover_id = b.meta.parts.iter().find(|(_, m)| m.kind == "cover").map(|(k, _)| k.clone()).expect("a cover");
        let first = b.root.sections.iter().position(|s| s.id.to_string() == cover_id).unwrap();
        let page = lay.pages.iter().filter(|p| !p.is_blank).nth(first).expect("cover page");
        let fr = page.ornaments.iter().find(|o| o.ornament_id == "libframe").expect("the gate").rect;
        assert!(page.ornaments[0].asset_path.as_deref().is_some_and(|a| a.starts_with("libframe/ornaments/g.svg/")));
        // Over the whole page, a little in from its edges (not in the margins).
        let (pw, ph) = (page.dimensions.width, page.dimensions.height);
        let safe = crate::design::mm_to_pt(6.0);
        assert!((fr.x - safe).abs() < 0.5 && (fr.y - safe).abs() < 0.5, "from near the corner: {fr:?}");
        assert!((fr.width - (pw - 2.0 * safe)).abs() < 0.5 && (fr.height - (ph - 2.0 * safe)).abs() < 0.5, "to near the other edges: {fr:?}");
        let k = fr.width.min(fr.height);
        let (top, bottom) = (fr.y + 0.34 * k, fr.y + fr.height - 0.24 * k);
        let mut n = 0;
        for f in &page.frames {
            for l in f.lines.iter().filter(|l| !l.glyphs.is_empty()) {
                let y = f.rect.y + l.baseline_y;
                n += 1;
                assert!(y > top && y < bottom, "line at {y} outside {top}..{bottom}");
            }
        }
        assert!(n >= 3, "title, author and place ({n})");
    }

    /// Asked to, the title page's frame runs off the page into the bleed,
    /// and the lines stay inside the text block.
    #[test]
    fn cover_frame_into_the_bleed() {
        let mut b = new_book("שורה ראשונה");
        b.meta.cover.title = "שם הספר".into();
        b.meta.cover.author = "המחבר".into();
        b.meta.cover.frame = Some(LibImg { asset: "ornaments/g.svg".into(), w_px: 700, h_px: 1000, opening: None, name: "g".into(), inset: Some(0.14), inset_tb: Some([0.34, 0.24]) });
        b.meta.cover.frame_bleed = true;
        b.sync_meta();
        let lay = b.relayout_now();
        let cover_id = b.meta.parts.iter().find(|(_, m)| m.kind == "cover").map(|(k, _)| k.clone()).expect("a cover");
        let first = b.root.sections.iter().position(|s| s.id.to_string() == cover_id).unwrap();
        let page = lay.pages.iter().filter(|p| !p.is_blank).nth(first).expect("cover page");
        let fr = page.ornaments.iter().find(|o| o.ornament_id == "libframe").expect("the gate").rect;
        let (pw, ph) = (page.dimensions.width, page.dimensions.height);
        let bleed = crate::design::mm_to_pt(3.0);
        assert!((fr.x + bleed).abs() < 0.5 && (fr.y + bleed).abs() < 0.5, "past the corner: {fr:?}");
        assert!((fr.width - (pw + 2.0 * bleed)).abs() < 0.5 && (fr.height - (ph + 2.0 * bleed)).abs() < 0.5, "past the other edges: {fr:?}");
        let n = page.frames.iter().flat_map(|f| f.lines.iter()).filter(|l| !l.glyphs.is_empty()).count();
        assert!(n >= 2, "title and author ({n})");
    }

    /// Every chapter heading gets the ornament above it.
    #[test]
    fn ornament_at_each_chapter() {
        let mut b = new_book("פרק א
טקסט של הפרק הראשון
פרק ב
טקסט של הפרק השני");
        let body = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 4)).expect("text");
        body.paragraphs[0].style_id = "h1".into();
        body.paragraphs[2].style_id = "h1".into();
        b.meta.chapter_orn = Some(LibImg { asset: "images/c.png".into(), w_px: 300, h_px: 60, opening: None, name: "c".into(), inset: None, inset_tb: None });
        b.sync_meta();
        let lay = b.relayout_now();
        let imgs: Vec<_> = lay.pages.iter().flat_map(|p| p.images.iter()).filter(|i| i.asset_path == "images/c.png").collect();
        assert_eq!(imgs.len(), 2, "one per chapter");
        assert!(lay.pages.iter().all(|p| p.ornaments.iter().all(|o| !o.asset_path.as_deref().unwrap_or("").starts_with("lib/"))));
    }

    /// The author's name right above a chapter heading goes with it to the
    /// new page, instead of staying alone at the foot of the page before.
    #[test]
    fn author_over_chapter_heading_starts_its_page() {
        for cols in [1u8, 2] {
            let mut b = new_book("פרק א\nטקסט של הפרק הראשון\nרבי שמעון\nפרק ב\nטקסט של הפרק השני");
            let author = b.meta.design.new_extra_head("שם הכותב", 1, "auth");
            let aid = author.id.clone();
            b.meta.design.extra_heads.push(crate::design::HeadStyle { chapter: false, ..author });
            b.meta.design.columns = cols;
            let body = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 5)).expect("text");
            body.paragraphs[0].style_id = "h1".into();
            body.paragraphs[2].style_id = aid.clone();
            body.paragraphs[3].style_id = "h1".into();
            let ids: Vec<_> = body.paragraphs.iter().map(|p| p.id).collect();
            b.sync_meta();
            let lay = b.relayout_now();
            let page_of = |id| {
                lay.pages
                    .iter()
                    .position(|p| p.frames.iter().flat_map(|f| f.lines.iter()).any(|l| l.paragraph_id == Some(id)))
                    .expect("on a page")
            };
            let (first, auth, second) = (page_of(ids[1]), page_of(ids[2]), page_of(ids[3]));
            assert_eq!(auth, second, "{cols} columns: the author is on the chapter's page");
            assert!(auth > first, "{cols} columns: the chapter still starts a new page");
            assert_eq!(page_of(ids[4]), second, "{cols} columns: no extra page between them");
        }
    }

    /// Paragraph numbers: letters before every paragraph of text, counted
    /// again at every chapter; headings are not counted.
    #[test]
    fn paragraphs_numbered_per_chapter() {
        let mut b = new_book("פרק א\nטקסט ראשון\nטקסט שני\nסעיף\nטקסט שלישי\nפרק ב\nטקסט רביעי");
        let body = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 7)).expect("text");
        body.paragraphs[0].style_id = "h1".into();
        body.paragraphs[3].style_id = "h2".into();
        body.paragraphs[5].style_id = "h1".into();
        let first = body.paragraphs[1].id.to_string();
        b.meta.design.par_numbers = "hebrew".into();
        b.sync_meta();
        let texts = |b: &Book| -> Vec<String> {
            let doc = crate::layout::prepared(&b.root, &b.meta);
            doc.sections.iter().find_map(|s| s.main_flow().filter(|f| f.paragraphs.len() >= 7)).unwrap().paragraphs.iter().map(|p| p.text.clone()).collect()
        };
        assert_eq!(texts(&b), ["פרק א", "א. טקסט ראשון", "ב. טקסט שני", "סעיף", "ג. טקסט שלישי", "פרק ב", "א. טקסט רביעי"]);
        b.meta.design.par_number_restart = "heading".into();
        b.meta.design.par_number_form = "paren".into();
        b.meta.design.par_numbers = "digits".into();
        assert_eq!(texts(&b)[4], "(1) טקסט שלישי");
        b.meta.design.par_number_restart = "book".into();
        b.meta.design.par_number_form = "plain".into();
        b.meta.design.par_numbers = "hebrew".into();
        assert_eq!(texts(&b)[6], "ד טקסט רביעי");
        // Only the paragraphs marked in the editor, still counted per chapter.
        let ids: Vec<String> = b.root.sections.iter().find_map(|s| s.main_flow().filter(|f| f.paragraphs.len() >= 7)).unwrap().paragraphs.iter().map(|p| p.id.to_string()).collect();
        b.meta.design.par_number_restart = "chapter".into();
        b.meta.design.par_number_form = "dot".into();
        b.meta.design.par_number_scope = "marked".into();
        b.meta.par_numbered = vec![ids[2].clone(), ids[4].clone(), ids[6].clone()];
        assert_eq!(texts(&b), ["פרק א", "טקסט ראשון", "א. טקסט שני", "סעיף", "ב. טקסט שלישי", "פרק ב", "א. טקסט רביעי"]);
        // A paragraph left unmarked between two marked ranges starts a new count.
        b.meta.par_numbered = vec![ids[1].clone(), ids[4].clone()];
        b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 7)).unwrap().paragraphs[3].style_id = "body".into();
        assert_eq!(texts(&b)[1..5], ["א. טקסט ראשון", "טקסט שני", "סעיף", "א. טקסט שלישי"]);
        b.meta.par_numbered = vec![ids[1].clone(), ids[2].clone()];
        assert_eq!(texts(&b)[1..3], ["א. טקסט ראשון", "ב. טקסט שני"]);
        b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 7)).unwrap().paragraphs[3].style_id = "h2".into();
        b.meta.design.par_number_scope = "all".into();
        // The cursor at the start of a numbered paragraph stands after its number.
        b.meta.design.par_numbers = "hebrew".into();
        b.meta.design.par_number_form = "dot".into();
        // A window opening gives way to the number.
        b.meta.design.opening = "window".into();
        b.sync_meta();
        assert!(!b.relayout_now().pages.is_empty());
        b.meta.design.opening = "off".into();
        b.sync_meta();
        let lay = b.relayout_now();
        let at0 = crate::layout::caret_box(&b.root, &b.meta, &lay, &first, 0).expect("caret");
        b.meta.design.par_numbers = "off".into();
        b.sync_meta();
        let plain = b.relayout_now();
        let off0 = crate::layout::caret_box(&b.root, &b.meta, &plain, &first, 0).expect("caret");
        assert!(at0.x < off0.x - 1.0, "the text moves left of its number: {} vs {}", at0.x, off0.x);
    }

    /// Every chapter opens on the side of the spread chosen for it, with the
    /// author's name above the heading kept on its page, and a blank page
    /// added where the chapter before ends on that side.
    #[test]
    fn chapter_opens_on_chosen_side() {
        for cols in [1u8, 2] {
            for (side, binding_right) in [("left", true), ("right", true), ("left", false), ("right", false)] {
                let mut b = new_book("פרק א\nטקסט של הפרק הראשון\nרבי שמעון\nפרק ב\nטקסט של הפרק השני\nפרק ג\nטקסט של הפרק השלישי");
                let author = b.meta.design.new_extra_head("שם הכותב", 1, "auth");
                let aid = author.id.clone();
                b.meta.design.extra_heads.push(crate::design::HeadStyle { chapter: false, ..author });
                b.meta.design.columns = cols;
                b.meta.design.chapter_side = side.into();
                b.meta.design.binding_right = binding_right;
                let body = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 7)).expect("text");
                body.paragraphs[0].style_id = "h1".into();
                body.paragraphs[2].style_id = aid.clone();
                body.paragraphs[3].style_id = "h1".into();
                body.paragraphs[5].style_id = "h1".into();
                let ids: Vec<_> = body.paragraphs.iter().map(|p| p.id).collect();
                b.sync_meta();
                let lay = b.relayout_now();
                let page_of = |id| {
                    lay.pages
                        .iter()
                        .position(|p| p.frames.iter().flat_map(|f| f.lines.iter()).any(|l| l.paragraph_id == Some(id)))
                        .expect("on a page")
                };
                // Page index 0 is page 1; an odd page is a left-hand page when bound on the right.
                let is_left = |i: usize| (i % 2 == 0) == binding_right;
                for k in [0, 3, 5] {
                    let at = page_of(ids[k]);
                    assert_eq!(is_left(at), side == "left", "{cols} columns, {side}, bound right {binding_right}: chapter at paragraph {k} on page index {at}");
                }
                assert_eq!(page_of(ids[2]), page_of(ids[3]), "{cols} columns, {side}: the author is on the chapter's page");
                assert!(lay.pages.iter().any(|p| p.is_blank), "{cols} columns, {side}: a blank page was added");
            }
        }
    }

    /// The chapter ornament's width and its space to the heading, set by hand.
    #[test]
    fn chapter_ornament_size_and_gap() {
        let place = |size: f32, gap: f32| {
            let mut b = new_book("פרק א\nטקסט של הפרק הראשון");
            let body = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 2)).expect("text");
            body.paragraphs[0].style_id = "h1".into();
            b.meta.chapter_orn = Some(LibImg { asset: "images/c.png".into(), w_px: 300, h_px: 60, opening: None, name: "c".into(), inset: None, inset_tb: None });
            b.meta.chapter_orn_pos = "after".into();
            b.meta.chapter_orn_size = size;
            b.meta.chapter_orn_gap = gap;
            b.sync_meta();
            let lay = b.relayout_now();
            lay.pages.iter().flat_map(|p| p.images.iter()).find(|i| i.asset_path == "images/c.png").expect("ornament").rect
        };
        let a = place(50.0, 0.0);
        let b = place(50.0, 20.0);
        let c = place(25.0, 0.0);
        assert!((b.y - a.y - 20.0).abs() < 0.5, "the gap moves it down: {a:?} {b:?}");
        assert!((b.height - a.height).abs() < 0.5 && (b.width - a.width).abs() < 0.5, "the gap keeps its size: {a:?} {b:?}");
        assert!((a.width - 2.0 * c.width).abs() < 1.0, "half the width: {a:?} {c:?}");
        assert!((a.width / a.height - 5.0).abs() < 0.1, "in proportion: {a:?}");
    }

    /// The heading 2 ornament goes at every heading 2 and nowhere else.
    #[test]
    fn heading2_ornament() {
        let mut b = new_book("פרק א\nסימן א\nטקסט של הסימן\nסימן ב\nעוד טקסט");
        let body = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 5)).expect("text");
        body.paragraphs[0].style_id = "h1".into();
        body.paragraphs[1].style_id = "h2".into();
        body.paragraphs[3].style_id = "h2".into();
        b.meta.head2_orn = Some(LibImg { asset: "images/s.png".into(), w_px: 300, h_px: 60, opening: None, name: "s".into(), inset: None, inset_tb: None });
        b.meta.head2_orn_pos = "after".into();
        b.meta.head2_orn_size = 50.0;
        b.sync_meta();
        let lay = b.relayout_now();
        let n = lay.pages.iter().flat_map(|p| p.images.iter()).filter(|i| i.asset_path == "images/s.png").count();
        assert_eq!(n, 2, "one under each heading 2");
    }

    /// With the group switch on, the heading 2 ornament below the heading
    /// goes under the heading 4 that follows it at once, not between them.
    #[test]
    fn heading2_ornament_under_group() {
        let mut b = new_book("סימן א\nבדין ברכה\n(או״ח סימן רב)\nטקסט של הסימן");
        let body = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 4)).expect("text");
        body.paragraphs[0].style_id = "h1".into();
        body.paragraphs[1].style_id = "h2".into();
        body.paragraphs[2].style_id = "h4".into();
        b.meta.head2_orn = Some(LibImg { asset: "images/s.png".into(), w_px: 300, h_px: 60, opening: None, name: "s".into(), inset: None, inset_tb: None });
        b.meta.head2_orn_pos = "after".into();
        let mut doc = b.root.clone();
        let mut meta = b.meta.clone();
        let has = |doc: &tok_core::model::DocumentRoot| -> Vec<bool> {
            let f = doc.sections.iter().find_map(|s| s.main_flow().filter(|f| f.paragraphs.len() >= 4)).expect("text");
            f.paragraphs.iter().take(3).map(|p| p.ornament.is_some()).collect()
        };
        crate::pagetpl::chapter_ornaments(&mut doc, &meta, 300.0);
        assert_eq!(has(&doc), vec![false, true, false], "switch off: right under heading 2");
        let mut doc = b.root.clone();
        meta.head2_orn_group = true;
        crate::pagetpl::chapter_ornaments(&mut doc, &meta, 300.0);
        assert_eq!(has(&doc), vec![false, false, true], "switch on: under heading 4");
        // Under one of the lower headings only: between the second and the third.
        let mut b2 = new_book("סימן א\nבדין ברכה\nנושא\n(או״ח סימן רב)\nטקסט של הסימן");
        let f = b2.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 5)).expect("text");
        for (k, st) in ["h1", "h2", "h3", "h4"].iter().enumerate() {
            f.paragraphs[k].style_id = (*st).into();
        }
        let mut doc = b2.root.clone();
        meta.head2_orn_group_n = 1;
        crate::pagetpl::chapter_ornaments(&mut doc, &meta, 300.0);
        let f = doc.sections.iter().find_map(|s| s.main_flow().filter(|f| f.paragraphs.len() >= 5)).expect("text");
        let got: Vec<bool> = f.paragraphs.iter().take(4).map(|p| p.ornament.is_some()).collect();
        assert_eq!(got, vec![false, false, true, false], "under one more heading only");
    }

    /// A dedication page with a frame and an ornament from the library: the
    /// frame is a picture under the page, the ornament a picture where the
    /// engine placed it, and the lines sit inside the frame's opening.
    #[test]
    fn library_frame_and_ornament() {
        let inp: NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "בדיקה", "author": "", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null, "text": "שורה", "docx": null, "docx_map": null
        }))
        .unwrap();
        let b = build_new_book(&inp, tok_typeset::font::FontManager::default(), None);
        let mut root = b.root.clone();
        let mut meta = b.meta.clone();
        let sec = SectionNode::new("הקדשה", "page");
        let mut pm = PartMeta::for_kind("dedication");
        let mut tpl = crate::pagetpl::PageTpl::default();
        tpl.look = "img".into();
        tpl.frame_img = Some(LibImg { asset: "images/f.jpg".into(), w_px: 780, h_px: 1000, opening: Some([0.2, 0.2, 0.8, 0.8]), name: "f".into(), inset: None, inset_tb: None });
        tpl.ornament = "img".into();
        tpl.orn_img = Some(LibImg { asset: "images/o.png".into(), w_px: 300, h_px: 300, opening: None, name: "o".into(), inset: None, inset_tb: None });
        pm.page = Some(tpl);
        meta.parts = HashMap::from([(sec.id.to_string(), pm)]);
        root.sections = vec![sec];
        let lay = compute_layout(&root, &meta, &b.engine, 0);
        let page = lay.pages.iter().find(|p| !p.is_blank).expect("a page");
        assert!(page.ornaments.iter().all(|o| !o.asset_path.as_deref().unwrap_or("").starts_with("lib/")), "{:?}", page.ornaments);
        assert_eq!(page.images.first().map(|i| i.asset_path.as_str()), Some("images/f.jpg"), "frame first");
        let frame = page.images[0].rect;
        let orn = page.images.iter().find(|i| i.asset_path == "images/o.png").expect("ornament placed");
        assert!((orn.rect.width - orn.rect.height).abs() < 0.5, "square ornament stays square: {:?}", orn.rect);
        let inner = (frame.x + frame.width * 0.2, frame.y + frame.height * 0.2, frame.x + frame.width * 0.8, frame.y + frame.height * 0.8);
        let n: usize = page.frames.iter().map(|f| f.lines.iter().filter(|l| !l.glyphs.is_empty()).count()).sum();
        assert!(n >= 3, "the lines are set ({n})");
        for f in &page.frames {
            for l in f.lines.iter().filter(|l| !l.glyphs.is_empty()) {
                let y = f.rect.y + l.baseline_y;
                assert!(y > inner.1 && y < inner.3 + 2.0, "line at {y} outside the opening {inner:?}");
            }
        }
        assert!(orn.rect.y > inner.1 && orn.rect.y + orn.rect.height < inner.3 + 2.0, "ornament inside: {:?}", orn.rect);
    }

    const VFRAME: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000" data-keter-frame="1" data-corner="50" data-tile="20" data-mid="0" data-side-mid="0" data-bands="10:2" data-inner="80"><g id="corner"><circle cx="20" cy="20" r="10" fill="#000000"/></g><g id="edge"></g><g id="mid"></g></svg>"##;
    const VORN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 60"><circle cx="300" cy="30" r="20" fill="#000000"/></svg>"##;

    /// A dedication page with a frame and a divider from the program's own
    /// library: both stay drawings (vector) on the page and in the PDF, the
    /// frame drawn for the page's own size, the lines inside it.
    #[test]
    fn vector_frame_and_ornament() {
        let inp: NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "בדיקה", "author": "", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null, "text": "שורה", "docx": null, "docx_map": null
        }))
        .unwrap();
        let mut b = build_new_book(&inp, tok_typeset::font::FontManager::default(), None);
        b.pkg.add_ornament_asset("ornaments/f.svg", VFRAME.as_bytes().to_vec());
        b.pkg.add_ornament_asset("ornaments/o.svg", VORN.as_bytes().to_vec());
        let mut root = b.root.clone();
        let mut meta = b.meta.clone();
        let sec = SectionNode::new("הקדשה", "page");
        let mut pm = PartMeta::for_kind("dedication");
        let mut tpl = crate::pagetpl::PageTpl::default();
        tpl.look = "img".into();
        tpl.frame_img = Some(LibImg { asset: "ornaments/f.svg".into(), w_px: 700, h_px: 1000, opening: Some([0.11, 0.08, 0.89, 0.92]), name: "f".into(), inset: Some(0.08), inset_tb: None });
        tpl.ornament = "img".into();
        tpl.orn_img = Some(LibImg { asset: "ornaments/o.svg".into(), w_px: 600, h_px: 60, opening: None, name: "o".into(), inset: None, inset_tb: None });
        pm.page = Some(tpl);
        meta.parts = HashMap::from([(sec.id.to_string(), pm)]);
        root.sections = vec![sec];
        let lay = compute_layout(&root, &meta, &b.engine, 0);
        let page = lay.pages.iter().find(|p| !p.is_blank).expect("a page");
        assert!(page.images.is_empty(), "no pictures: {:?}", page.images);
        let fr = page.ornaments.first().expect("the frame first");
        let path = fr.asset_path.clone().unwrap();
        assert!(path.starts_with("libframe/ornaments/f.svg/"), "{path}");
        let svg = crate::pagetpl::svg_for_book(&path, &b.pkg.assets).expect("the frame is drawn");
        assert_eq!(svg.matches("r=\"10\"").count(), 4, "four corners");
        let orn = page.ornaments.iter().find(|o| o.asset_path.as_deref() == Some("lib/ornaments/o.svg")).expect("the divider");
        assert!((orn.rect.width / orn.rect.height - 10.0).abs() < 0.2, "in proportion: {:?}", orn.rect);
        assert!(crate::pagetpl::svg_for_book("lib/ornaments/o.svg", &b.pkg.assets).is_some());
        let inset = fr.rect.width.min(fr.rect.height) * 0.08;
        for f in &page.frames {
            for l in f.lines.iter().filter(|l| !l.glyphs.is_empty()) {
                let y = f.rect.y + l.baseline_y;
                assert!(y > fr.rect.y + inset && y < fr.rect.y + fr.rect.height - inset, "line at {y} outside the frame {:?}", fr.rect);
            }
        }
        // And into the PDF, as drawings.
        let o = tok_pdf::PdfExportOptions {
            ornament_assets: page.ornaments.iter().filter_map(|o| o.asset_path.clone()).filter_map(|a| crate::pagetpl::svg_for_book(&a, &b.pkg.assets).map(|s| (a, s))).collect(),
            ..Default::default()
        };
        assert_eq!(o.ornament_assets.len(), 2);
        tok_pdf::PdfPrePressEngine::export_pdf_with_fonts(&lay.pages, &o, &b.engine.font_manager).expect("pdf");
    }

    /// An ornament after the last line of every chapter (חבורה), and none
    /// after an empty chapter; with level 2, after every sub-section too.
    #[test]
    fn ornament_at_each_section_end() {
        let count = |level: u8| {
            let mut b = new_book("פרק א\nטקסט א\nסעיף\nטקסט ב\nפרק ב\nטקסט ג\nפרק ג");
            let body = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 7)).expect("text");
            for (i, st) in [(0, "h1"), (2, "h2"), (4, "h1"), (6, "h1")] {
                body.paragraphs[i].style_id = st.into();
            }
            b.meta.chapter_end_orn = Some(LibImg { asset: "images/e.png".into(), w_px: 200, h_px: 100, opening: None, name: "e".into(), inset: None, inset_tb: None });
            b.meta.chapter_end_level = level;
            b.sync_meta();
            let lay = b.relayout_now();
            lay.pages.iter().flat_map(|p| p.images.iter()).filter(|i| i.asset_path == "images/e.png").count()
        };
        assert_eq!(count(1), 2, "after chapter א and chapter ב, not after the empty ג");
        assert_eq!(count(2), 3, "and after the sub-section");
    }
    /// A divider from the program's library under every chapter heading, in a
    /// two-column book: it is on the page and in the page's picture.
    #[test]
    fn vector_chapter_ornament_two_columns() {
        for (cols, span, pos) in [(1u8, true, "after"), (2, true, "after"), (2, false, "after"), (2, false, "before")] {
            let mut text = String::from("פרק ראשון\n");
            for _ in 0..30 {
                text.push_str("טקסט ארוך של הפרק הראשון שממשיך הלאה ועוד מילים רבות כדי למלא את העמוד כולו בשורות\n");
            }
            text.push_str("פרק שני\nטקסט");
            let mut b = new_book(&text);
            b.meta.design.columns = cols;
            b.meta.design.head_span = vec![span];
            let body = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 30)).expect("text");
            body.paragraphs[0].style_id = "h1".into();
            let last = body.paragraphs.len() - 2;
            body.paragraphs[last].style_id = "h1".into();
            b.pkg.add_ornament_asset("ornaments/d.svg", r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 60"><circle cx="300" cy="30" r="20" fill="#000000"/></svg>"##.as_bytes().to_vec());
            b.meta.chapter_orn = Some(LibImg { asset: "ornaments/d.svg".into(), w_px: 600, h_px: 60, opening: None, name: "d".into(), inset: None, inset_tb: None });
            b.meta.chapter_orn_pos = pos.into();
            b.meta.chapter_orn_gap = 21.0;
            b.sync_meta();
            let lay = b.relayout_now();
            let n = lay.pages.iter().flat_map(|p| p.ornaments.iter()).filter(|o| o.asset_path.as_deref() == Some("lib/ornaments/d.svg")).count();
            let mut cache = crate::svg::GlyphCache::default();
            // Only what the page asks for, as the screen gets it (`page_svg`).
            let drawn = lay
                .pages
                .iter()
                .filter(|p| {
                    let assets: HashMap<String, Vec<u8>> = p
                        .ornaments
                        .iter()
                        .filter_map(|o| o.asset_path.as_deref())
                        .filter_map(crate::pagetpl::book_asset_of)
                        .filter_map(|a| b.pkg.assets.get(a).map(|v| (a.to_string(), v.clone())))
                        .collect();
                    crate::svg::page_svg(p, &b.engine.font_manager, &mut cache, &assets).contains("r=\"20\"")
                })
                .count();
            assert_eq!((n, drawn), (2, 2), "cols {cols} span {span} {pos}");
        }
    }

    /// A book whose body text has one footnote, and the body's part id.
    fn book_with_note(text: &str) -> Book {
        let mut b = new_book(text);
        let body = b.meta.parts.iter().find(|(_, m)| m.kind == "body").map(|(k, _)| k.clone()).expect("a body part");
        let sec = b.root.sections.iter_mut().find(|s| s.id.to_string() == body).unwrap();
        let note = ParagraphNode::new(next_index(None, None), "note", "ולכאורה ה״ה במי שבירך על יין בורא פרי האדמה.");
        let id = note.id.to_string();
        sec.flows.push(tok_core::model::Flow::new(tok_core::model::FlowId::new("notes"), tok_core::model::FlowType::Footnote));
        sec.flows.last_mut().unwrap().paragraphs.push(note);
        let main = sec.flows.iter_mut().find(|f| f.flow_type != tok_core::model::FlowType::Footnote).unwrap();
        let p = main.paragraphs.first_mut().unwrap();
        // After the first word: the page with the reference is full.
        let at = p.text.chars().position(|c| c == ' ').unwrap_or(p.text.chars().count());
        let byte = p.text.char_indices().nth(at).map_or(p.text.len(), |(i, _)| i);
        p.text.insert(byte, crate::layout::FN_MARK);
        p.spans.push(tok_core::spans::TextSpan::new(at, at + 1, tok_core::styles::CharacterFormat { character_style_id: Some(format!("fn:{id}")), ..Default::default() }));
        b.sync_meta();
        b
    }

    /// The id of the note of `book_with_note`.
    fn note_id(b: &Book) -> String {
        b.root.sections.iter().flat_map(|s| s.flows.iter()).find(|f| f.flow_type == tok_core::model::FlowType::Footnote).unwrap().paragraphs[0].id.to_string()
    }

    /// Footnotes and sources on the same page: each in its own band, the
    /// sources under the footnotes, each with its own numbers and its own
    /// separator.
    #[test]
    fn sources_are_a_second_stream_of_notes() {
        let mut b = book_with_note("שורה ראשונה של הספר עם הערה ועוד מילים אחדות");
        b.meta.design.note2.sep = crate::design::NoteSep { line: "double".into(), pos: "center".into(), ratio: 0.5, ..Default::default() };
        let body = b.meta.parts.iter().find(|(_, m)| m.kind == "body").map(|(k, _)| k.clone()).unwrap();
        let sec = b.root.sections.iter_mut().find(|s| s.id.to_string() == body).unwrap();
        // Two sources, after the second and third words.
        let mut ids = Vec::new();
        for k in 0..2 {
            let fl = sec.flows.iter_mut().find(|f| f.flow_type == tok_core::model::FlowType::Footnote).unwrap();
            let prev = fl.paragraphs.last().map(|p| p.index.clone());
            let n = ParagraphNode::new(next_index(prev.as_ref(), None), crate::design::NOTE2, &format!("מקור {k}: שבת דף כא ע״א."));
            ids.push(n.id.to_string());
            fl.paragraphs.push(n);
            let main = sec.flows.iter_mut().find(|f| f.flow_type != tok_core::model::FlowType::Footnote).unwrap();
            let p = main.paragraphs.first_mut().unwrap();
            let at = p.text.chars().enumerate().filter(|(_, c)| *c == ' ').nth(2 + k).map(|(i, _)| i).unwrap();
            let byte = p.text.char_indices().nth(at).unwrap().0;
            p.text.insert(byte, crate::layout::FN_MARK);
            for sp in p.spans.iter_mut() {
                if sp.start >= at {
                    sp.start += 1;
                    sp.end += 1;
                }
            }
            p.spans.push(tok_core::spans::TextSpan::new(at, at + 1, tok_core::styles::CharacterFormat { character_style_id: Some(format!("fn:{}", ids[k])), ..Default::default() }));
        }
        b.sync_meta();
        let lay = b.relayout_now();
        let page = lay.pages.iter().find(|p| p.frames.iter().any(|f| f.flow_id == "notes2")).expect("a page with sources");
        let a = page.frames.iter().find(|f| f.flow_id == "notes").expect("the footnote on the same page");
        let s2 = page.frames.iter().find(|f| f.flow_id == "notes2").unwrap();
        assert!(a.rect.y + a.rect.height < s2.rect.y, "the sources under the footnotes");
        // Their own numbers: the footnote is 1, the sources א and ב.
        assert_eq!(lay.fn_numbers.get(&note_id(&b)).copied(), Some(1));
        assert_eq!((lay.fn_numbers.get(&ids[0]).copied(), lay.fn_numbers.get(&ids[1]).copied()), (Some(1), Some(2)));
        assert!(s2.lines[0].text.starts_with("א."), "a source starts with its letter: {}", s2.lines[0].text);
        // A separator above each band: the plain rule over the footnotes,
        // the double line over the sources.
        assert!(page.column_rules.iter().any(|r| (r.1 - (a.rect.y - 3.0)).abs() < 0.5), "the footnotes' rule");
        assert!(page.ornaments.iter().any(|o| o.ornament_id == "notesep" && o.rect.y < s2.rect.y && o.rect.y > a.rect.y + a.rect.height), "the sources' separator between the bands");
        let body_bottom = page.frames.iter().filter(|f| !crate::layout::is_note_frame(f) && f.flow_id != "header").flat_map(|f| f.lines.iter().map(move |l| f.rect.y + l.baseline_y)).fold(0.0, f32::max);
        assert!(body_bottom < a.rect.y, "the text above the notes");
        // Moving a source to the footnotes.
        let two = crate::layout::stream2_notes(&b.root);
        assert!(two.contains(&ids[0]) && !two.contains(&note_id(&b)));
    }

    /// A footnote's picture is set under its text, inside the notes.
    #[test]
    fn a_picture_in_a_footnote() {
        let mut b = book_with_note("שורה ראשונה של הספר עם הערה");
        let id = note_id(&b);
        for f in b.root.sections.iter_mut().flat_map(|s| s.flows.iter_mut()) {
            for p in f.paragraphs.iter_mut().filter(|p| p.id.to_string() == id) {
                p.image = Some(tok_core::model::ImageAttachment {
                    asset_path: "images/n.png".into(),
                    width_pt: 80.0,
                    height_pt: 40.0,
                    intrinsic_width_px: 800,
                    intrinsic_height_px: 400,
                    alignment: tok_core::styles::TextAlignment::Right,
                    caption: None,
                    page_fill: Default::default(),
                    stretch: false,
                    parts_pt: Vec::new(),
                });
            }
        }
        b.sync_meta();
        let lay = b.relayout_now();
        let page = lay.pages.iter().find(|p| p.images.iter().any(|i| i.asset_path == "images/n.png")).expect("the note's picture is placed");
        let notes = page.frames.iter().find(|f| f.flow_id == "notes").expect("the notes on its page");
        let im = page.images.iter().find(|i| i.asset_path == "images/n.png").unwrap().rect;
        let text_bottom = notes.lines.iter().filter(|l| !l.glyphs.is_empty()).map(|l| notes.rect.y + l.baseline_y).fold(0.0, f32::max);
        println!("notes {:?} picture {:?} text bottom {text_bottom}", notes.rect, im);
        assert!(im.y >= text_bottom, "under the note's text");
        assert!(im.y + im.height <= notes.rect.y + notes.rect.height + 0.5, "inside the notes");
        assert!((im.width - 80.0).abs() < 0.5 && (im.x + im.width - (notes.rect.x + notes.rect.width)).abs() < 0.5, "at the right");
        let body_bottom = page.frames.iter().filter(|f| f.flow_id != "notes" && f.flow_id != "header").flat_map(|f| f.lines.iter().map(move |l| f.rect.y + l.baseline_y)).fold(0.0, f32::max);
        assert!(body_bottom < notes.rect.y, "the text stays above the notes");
    }

    /// A footnote's table is drawn under its text, row by row, in the notes;
    /// a table taller than the room for notes still comes out.
    #[test]
    fn a_table_in_a_footnote() {
        for rows in [2usize, 60] {
            let mut b = book_with_note("שורה ראשונה של הספר עם הערה");
            let id = note_id(&b);
            let t = crate::notebox::NoteTable {
                rows: (0..rows).map(|k| crate::notebox::NoteRow { text: format!("שורה {k}\tתא שני"), spans: vec![] }).collect(),
                table: Default::default(),
            };
            b.meta.note_tables.insert(id, t);
            b.sync_meta();
            let lay = b.relayout_now();
            let cells: Vec<(usize, String, f32)> = lay
                .pages
                .iter()
                .flat_map(|p| p.frames.iter().filter(|f| f.flow_id == "table").flat_map(move |f| f.lines.iter().map(move |l| (p.page_index, l.text.clone(), f.rect.y))))
                .collect();
            assert_eq!(cells.len(), rows * 2, "every cell is drawn: {cells:?}");
            if rows == 2 {
                let page = lay.pages.iter().find(|p| p.frames.iter().any(|f| f.flow_id == "table")).unwrap();
                let notes = page.frames.iter().find(|f| f.flow_id == "notes").expect("the notes on the table's page");
                for (_, t, y) in &cells {
                    assert!(*y >= notes.rect.y && *y <= notes.rect.y + notes.rect.height, "{t} inside the notes {:?}", notes.rect);
                }
                assert!(page.ornaments.iter().any(|o| o.asset_path.as_deref().is_some_and(|a| a.starts_with(crate::table::RULES_ASSET))), "with its rules");
            }
        }
    }

    /// A heading broken by Shift+Enter is two lines in the book, one heading.
    #[test]
    fn heading_with_a_line_break_is_two_lines() {
        let mut b = new_book("טקסט ראשון של הספר");
        let body = b.meta.parts.iter().find(|(_, m)| m.kind == "body").map(|(k, _)| k.clone()).unwrap();
        let sec = b.root.sections.iter_mut().find(|s| s.id.to_string() == body).unwrap();
        let main = sec.flows.iter_mut().find(|f| f.flow_type != tok_core::model::FlowType::Footnote).unwrap();
        let head = ParagraphNode::new(next_index(None, None), "h2", "מאימתי נחשב פרי לברך עליו\u{2028}וברכת עגבניות");
        let id = head.id;
        main.paragraphs.insert(0, head);
        b.sync_meta();
        let lay = b.relayout_now();
        let lines: Vec<String> = lay.pages.iter().flat_map(|p| p.frames.iter()).flat_map(|f| f.lines.iter()).filter(|l| l.paragraph_id == Some(id)).map(|l| l.text.clone()).collect();
        assert_eq!(lines, ["מאימתי נחשב פרי לברך עליו", "וברכת עגבניות"]);
    }

    const SEP_ORN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 50"><path d="M0 25 L150 10 L200 25 L150 40 Z" fill="#000000"/></svg>"##;

    /// The plain short rule stays a page rule on the right; every other kind
    /// is drawn as a separator of its own, with its words and ornaments, and
    /// the notes move down to make room for it.
    #[test]
    fn note_separator_kinds() {
        let mut b = book_with_note("שורה ראשונה של הספר עם הערה");
        let lay = b.relayout_now();
        let page = lay.pages.iter().find(|p| p.frames.iter().any(|f| f.flow_id == "notes")).expect("a page with notes").clone();
        let plain_top = page.frames.iter().find(|f| f.flow_id == "notes").unwrap().rect.y;
        assert!(page.column_rules.iter().any(|r| (r.1 - (plain_top - 3.0)).abs() < 0.01), "the short rule");
        assert!(page.ornaments.iter().all(|o| o.ornament_id != "notesep"));

        b.pkg.add_ornament_asset("ornaments/s.svg", SEP_ORN.as_bytes().to_vec());
        let img = LibImg { asset: "ornaments/s.svg".into(), w_px: 200, h_px: 50, opening: None, name: "s".into(), inset: None, inset_tb: None };
        let d = &mut b.meta.design;
        d.note_sep_line = "double".into();
        d.note_sep_pos = "center".into();
        d.note_sep_mid = "text".into();
        d.note_sep_text = "הערות".into();
        d.note_sep_ends = "orn".into();
        b.meta.note_sep_side_orn = Some(img);
        b.sync_meta();
        let lay = b.relayout_now();
        let page = lay.pages.iter().find(|p| p.frames.iter().any(|f| f.flow_id == "notes")).unwrap();
        let notes = page.frames.iter().find(|f| f.flow_id == "notes").unwrap();
        let _ = plain_top;
        let sep = page.ornaments.iter().find(|o| o.ornament_id == "notesep").expect("the separator");
        assert!(sep.rect.y + sep.rect.height <= notes.rect.y);
        let path = sep.asset_path.as_deref().unwrap();
        assert!(path.starts_with("tpl/notesep/double/text/orn/"), "{path}");
        let svg = crate::pagetpl::svg_for_book(path, &b.pkg.assets).expect("drawn");
        assert_eq!(svg.matches("<rect").count(), 4, "two lines on each side of the words: {svg}");
        let ends: Vec<_> = page.ornaments.iter().filter(|o| o.ornament_id == "notesep-orn").collect();
        assert_eq!(ends.len(), 2);
        let flipped = ends.iter().find(|o| o.asset_path.as_deref() == Some("libflip/ornaments/s.svg")).expect("the left end mirrored");
        assert!(crate::pagetpl::svg_for_book(flipped.asset_path.as_deref().unwrap(), &b.pkg.assets).unwrap().contains("matrix(-1 0 0 1 200 0)"));
        let words = page.frames.iter().find(|f| f.flow_id == "notesep").expect("the words");
        let mid = sep.rect.x + sep.rect.width / 2.0;
        assert!((words.rect.x..words.rect.x + words.rect.width).contains(&mid));
        // The page draws, and the PDF takes every drawing.
        let assets: HashMap<String, Vec<u8>> = b.pkg.assets.clone();
        let mut cache = crate::svg::GlyphCache::default();
        assert!(crate::svg::page_svg(page, &b.engine.font_manager, &mut cache, &assets).contains("matrix(-1 0 0 1 200 0)"));
        let o = tok_pdf::PdfExportOptions {
            draw_page_numbers: false,
            ornament_assets: lay.pages.iter().flat_map(|p| p.ornaments.iter()).filter_map(|o| o.asset_path.clone()).filter_map(|a| crate::pagetpl::svg_for_book(&a, &b.pkg.assets).map(|s| (a, s))).collect(),
            ..Default::default()
        };
        tok_pdf::PdfPrePressEngine::export_pdf_with_fonts(&lay.pages, &o, &b.engine.font_manager).unwrap();
    }

    /// A half ornament: one only, at the line's free end, the line stopping
    /// where it starts; mirrored at the left end, as drawn at the right one.
    #[test]
    fn note_separator_half_ornament() {
        let mut b = book_with_note("שורה ראשונה של הספר עם הערה");
        b.pkg.add_ornament_asset("ornaments/s.svg", SEP_ORN.as_bytes().to_vec());
        b.meta.note_sep_side_orn = Some(LibImg { asset: "ornaments/s.svg".into(), w_px: 200, h_px: 50, opening: None, name: "s".into(), inset: None, inset_tb: None });
        for (pos, flipped) in [("right", true), ("left", false)] {
            let d = &mut b.meta.design;
            (d.note_sep_line, d.note_sep_pos, d.note_rule_ratio, d.note_sep_ends, d.note_sep_orn_size) = ("single".into(), pos.into(), 0.4, "orn1".into(), 10.0);
            b.sync_meta();
            let lay = b.relayout_now();
            let page = lay.pages.iter().find(|p| p.frames.iter().any(|f| f.flow_id == "notes")).unwrap();
            let ends: Vec<_> = page.ornaments.iter().filter(|o| o.ornament_id == "notesep-orn").collect();
            assert_eq!(ends.len(), 1, "{pos}: one ornament");
            let o = ends[0];
            assert_eq!(o.asset_path.as_deref().unwrap().starts_with("libflip/"), flipped, "{pos}");
            assert!((o.rect.width - 40.0).abs() < 0.01, "10pt high, by its shape");
            let line = page.ornaments.iter().find(|o| o.ornament_id == "notesep").expect("the line");
            assert!(line.asset_path.as_deref().unwrap().contains("/none/none/"), "{:?}", line.asset_path);
            let c = b.engine.content_rect_for_side(if page.page_index % 2 == 0 { tok_typeset::multi_flow::SpreadSide::Recto } else { tok_typeset::multi_flow::SpreadSide::Verso });
            if flipped {
                // From the right margin, the ornament at its left end.
                assert!((line.rect.x + line.rect.width - (c.x + c.width)).abs() < 0.01);
                assert!((o.rect.x + o.rect.width - line.rect.x).abs() < 0.5);
            } else {
                assert!((line.rect.x - c.x).abs() < 0.01);
                assert!((line.rect.x + line.rect.width - o.rect.x).abs() < 0.5);
            }
        }
    }

    /// One page for each kind of notes' separator, to look at by eye:
    /// `SEP_OUT=dir cargo test --lib note_separator_samples -- --ignored`
    /// (page-N.svg and samples.pdf).
    #[test]
    #[ignore]
    fn note_separator_samples() {
        let Ok(dir) = std::env::var("SEP_OUT") else { return };
        let bytes = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ornaments/keter-ornaments.json")).unwrap();
        let pack: crate::libpack::Pack = serde_json::from_slice(&bytes).unwrap();
        let div = pack.items.iter().find(|i| i.kind != "frame" && i.kind != "gate").unwrap();
        let half = pack.items.iter().find(|i| i.kind == "half").unwrap_or(div);
        let small = pack.items.iter().filter(|i| i.kind != "frame" && i.kind != "gate").min_by(|a, b| {
            let (aw, ah) = crate::libpack::view_box(&a.svg);
            let (bw, bh) = crate::libpack::view_box(&b.svg);
            (aw / ah).partial_cmp(&(bw / bh)).unwrap()
        }).unwrap();
        let kinds: &[(&str, &str, f32, &str, &str, &str)] = &[
            ("single", "right", 0.25, "none", "", "none"),
            ("single", "center", 0.6, "diamond", "", "none"),
            ("single", "center", 1.0, "none", "", "none"),
            ("double", "right", 0.3, "none", "", "none"),
            ("thickthin", "center", 0.5, "none", "", "none"),
            ("single", "center", 0.7, "text", "הערות וציונים", "none"),
            ("single", "center", 0.6, "orn", "", "none"),
            ("single", "center", 0.8, "none", "", "orn"),
            ("single", "right", 0.3, "none", "", "orn1"),
            ("none", "right", 0.2, "none", "", "orn1"),
            ("single", "left", 0.35, "none", "", "orn1"),
            ("dotted", "center", 0.5, "three", "", "diamond"),
            ("none", "center", 0.5, "three", "", "none"),
        ];
        let mut pages = Vec::new();
        let mut assets = HashMap::new();
        let mut font = None;
        for (n, (line, pos, ratio, mid, text, ends)) in kinds.iter().enumerate() {
            let mut b = book_with_note(&"ברכת המוציא לחם מן הארץ היא ברכה יותר מפורשת מברכת בורא פרי האדמה, ודברכת בורא פרי הגפן היא ברכה יותר כוללת. ".repeat(40));
            for it in [div, small, half] {
                b.pkg.add_ornament_asset(&format!("ornaments/{}.svg", it.id), it.svg.as_bytes().to_vec());
            }
            let lib = |it: &crate::libpack::PackItem| {
                let (w, h) = crate::libpack::view_box(&it.svg);
                LibImg { asset: format!("ornaments/{}.svg", it.id), w_px: w as u32, h_px: h as u32, opening: None, name: it.name.clone(), inset: None, inset_tb: None }
            };
            let d = &mut b.meta.design;
            (d.note_sep_line, d.note_sep_pos, d.note_rule_ratio) = (line.to_string(), pos.to_string(), *ratio);
            (d.note_sep_mid, d.note_sep_text, d.note_sep_ends) = (mid.to_string(), text.to_string(), ends.to_string());
            b.meta.note_sep_orn = Some(lib(div));
            b.meta.note_sep_side_orn = Some(lib(if *ends == "orn1" { half } else { small }));
            b.sync_meta();
            let lay = b.relayout_now();
            let page = lay.pages.iter().find(|p| p.frames.iter().any(|f| f.flow_id == "notes")).unwrap().clone();
            let mut cache = crate::svg::GlyphCache::default();
            std::fs::write(format!("{dir}/page-{n}.svg"), crate::svg::page_svg(&page, &b.engine.font_manager, &mut cache, &b.pkg.assets)).unwrap();
            for o in &page.ornaments {
                if let Some(a) = o.asset_path.clone() {
                    if let Some(s) = crate::pagetpl::svg_for_book(&a, &b.pkg.assets) {
                        assets.insert(a, s);
                    }
                }
            }
            pages.push(page);
            font.get_or_insert(b.engine.font_manager.clone());
        }
        let o = tok_pdf::PdfExportOptions { draw_page_numbers: false, ornament_assets: assets.into_iter().collect(), ..Default::default() };
        std::fs::write(format!("{dir}/samples.pdf"), tok_pdf::PdfPrePressEngine::export_pdf_with_fonts(&pages, &o, font.as_ref().unwrap()).unwrap()).unwrap();
    }

    /// Writes a PDF with each frame of the program's library on a dedication
    /// page, to look at by eye:
    /// `ORN_PDF=out.pdf cargo test --lib ornaments_sample_pdf -- --ignored`
    #[test]
    #[ignore]
    fn ornaments_sample_pdf() {
        let Ok(out) = std::env::var("ORN_PDF") else { return };
        let bytes = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ornaments/keter-ornaments.json")).unwrap();
        let pack: crate::libpack::Pack = serde_json::from_slice(&bytes).unwrap();
        let inp: NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "בדיקה", "author": "", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null, "text": "שורה", "docx": null, "docx_map": null
        }))
        .unwrap();
        let mut b = build_new_book(&inp, tok_typeset::font::FontManager::default(), None);
        let mut root = b.root.clone();
        let mut meta = b.meta.clone();
        root.sections.clear();
        meta.parts.clear();
        let divs: Vec<_> = pack.items.iter().filter(|i| i.kind != "frame").collect();
        for (n, f) in pack.items.iter().filter(|i| i.kind == "frame").enumerate() {
            let d = divs[n % divs.len()];
            for (it, asset) in [(f, format!("ornaments/{}.svg", f.id)), (d, format!("ornaments/{}.svg", d.id))] {
                b.pkg.add_ornament_asset(&asset, it.svg.as_bytes().to_vec());
            }
            let (dw, dh) = crate::libpack::view_box(&d.svg);
            let sec = SectionNode::new("הקדשה", "page");
            let mut pm = PartMeta::for_kind("dedication");
            let mut tpl = crate::pagetpl::PageTpl::new(if f.use_for == "לעילוי נשמת" { "ilui" } else { "hakdasha" });
            tpl.look = "img".into();
            tpl.frame_img = Some(LibImg { asset: format!("ornaments/{}.svg", f.id), w_px: 700, h_px: 1000, opening: None, name: f.name.clone(), inset: Some(crate::libpack::frame_inner(&f.svg)), inset_tb: crate::libpack::gate_insets(&f.svg) });
            tpl.ornament = "img".into();
            tpl.orn_img = Some(LibImg { asset: format!("ornaments/{}.svg", d.id), w_px: dw as u32, h_px: dh as u32, opening: None, name: d.name.clone(), inset: None, inset_tb: None });
            pm.page = Some(tpl);
            meta.parts.insert(sec.id.to_string(), pm);
            root.sections.push(sec);
        }
        let lay = compute_layout(&root, &meta, &b.engine, 0);
        let o = tok_pdf::PdfExportOptions {
            draw_page_numbers: false,
            ornament_assets: lay.pages.iter().flat_map(|p| p.ornaments.iter()).filter_map(|o| o.asset_path.clone()).filter_map(|a| crate::pagetpl::svg_for_book(&a, &b.pkg.assets).map(|s| (a, s))).collect(),
            ..Default::default()
        };
        std::fs::write(out, tok_pdf::PdfPrePressEngine::export_pdf_with_fonts(&lay.pages, &o, &b.engine.font_manager).unwrap()).unwrap();
    }

    /// A title page in each gate of the library, one PDF for each, to look at:
    /// `GATE_PDF=dir cargo test --lib gates_sample_pdf -- --ignored`
    #[test]
    #[ignore]
    fn gates_sample_pdf() {
        let Ok(dir) = std::env::var("GATE_PDF") else { return };
        let bytes = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ornaments/keter-ornaments.json")).unwrap();
        let pack: crate::libpack::Pack = serde_json::from_slice(&bytes).unwrap();
        for it in pack.items.iter().filter(|i| i.kind == "gate") {
            let mut b = new_book("שורה");
            b.meta.cover.title = "ספר שערי חכמה".into();
            b.meta.cover.subtitle = "חידושים וביאורים על מסכת ברכות".into();
            b.meta.cover.author = "מאת פלוני בן פלוני".into();
            b.meta.cover.place = "ירושלים תשפ״ז".into();
            let asset = format!("ornaments/{}.svg", it.id);
            b.pkg.add_ornament_asset(&asset, it.svg.as_bytes().to_vec());
            b.meta.cover.frame = Some(LibImg { asset, w_px: 700, h_px: 1000, opening: None, name: it.name.clone(), inset: Some(crate::libpack::frame_inner(&it.svg)), inset_tb: crate::libpack::gate_insets(&it.svg) });
            b.sync_meta();
            let lay = b.relayout_now();
            let o = tok_pdf::PdfExportOptions {
                draw_page_numbers: false,
                ornament_assets: lay.pages.iter().flat_map(|p| p.ornaments.iter()).filter_map(|o| o.asset_path.clone()).filter_map(|a| crate::pagetpl::svg_for_book(&a, &b.pkg.assets).map(|s| (a, s))).collect(),
                ..Default::default()
            };
            let first: Vec<_> = lay.pages.iter().take(1).cloned().collect();
            std::fs::write(format!("{dir}/{}.pdf", it.id), tok_pdf::PdfPrePressEngine::export_pdf_with_fonts(&first, &o, &b.engine.font_manager).unwrap()).unwrap();
        }
    }
    /// Cantillation marks typed into the text are drawn on the page, in a
    /// font that has none too: a font that has them stands in for the word,
    /// even when that font lacks a sign beside it (the quotation marks here).
    #[test]
    fn cantillation_marks_reach_the_page() {
        for font in ["Frank Ruhl Libre", "David Libre"] {
            let mut b = new_book("פרק א\n„בְּרֵאשִׁ֖ית בָּרָ֣א” – אֱלֹהִ֑ים אֵ֥ת הַשָּׁמַ֖יִם וְאֵ֥ת הָאָֽרֶץ׃…");
            b.meta.design.body_font = font.into();
            b.sync_meta();
            let lay = b.relayout_now();
            let mut marks = 0;
            for p in &lay.pages {
                for f in &p.frames {
                    for l in &f.lines {
                        for g in &l.glyphs {
                            if matches!(g.character, Some('\u{0591}' | '\u{0596}' | '\u{05A3}' | '\u{05A5}')) {
                                marks += 1;
                                assert_ne!(g.glyph_id, 0, "{font}: a mark drawn as a missing glyph in {:?}", l.font_of(g));
                            }
                        }
                    }
                }
            }
            assert_eq!(marks, 6, "{font}: the cantillation marks on the page");
        }
    }

    /// With only the marked paragraphs numbered, the others keep the empty
    /// window under their first word.
    #[test]
    fn window_opening_stays_on_unnumbered_paragraphs() {
        let long = "מילים רבות בפסקה ארוכה מאוד ".repeat(8);
        let mut b = new_book(&format!("פרק א\n{long}\n{long}"));
        let ids: Vec<String> = b.root.sections.iter().find_map(|s| s.main_flow().filter(|f| f.paragraphs.len() >= 3)).unwrap().paragraphs.iter().map(|p| p.id.to_string()).collect();
        b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 3)).unwrap().paragraphs[0].style_id = "h1".into();
        b.meta.design.opening = "window".into();
        b.meta.design.opening_scope = "all".into();
        b.meta.design.par_numbers = "hebrew".into();
        b.meta.design.par_number_scope = "marked".into();
        b.meta.par_numbered = vec![ids[2].clone()];
        b.sync_meta();
        let styles = |b: &Book| -> Vec<String> {
            let doc = crate::layout::prepared(&b.root, &b.meta);
            doc.sections.iter().find_map(|s| s.main_flow().filter(|f| f.paragraphs.len() >= 3)).unwrap().paragraphs.iter().map(|p| p.style_id.clone()).collect()
        };
        assert_eq!(styles(&b)[1..], ["opening", "body"]);
        b.meta.design.par_number_scope = "all".into();
        b.sync_meta();
        assert_eq!(styles(&b)[1..], ["body", "body"]);
    }

    /// Regression: in a window paragraph of two lines whose last line is
    /// centered, the second word was lined up with that centered line. It
    /// moved far in and the first line's other spaces shrank to nothing, so
    /// the words in the small parentheses ran together.
    #[test]
    fn window_first_line_keeps_its_spaces_over_a_centered_last_line() {
        let text = format!("גרנולה ({}וכדו').", "גרעיני שבולת שועל קלויים בתנור, מעורב עם אגוזים, שקדים חמוציות ".repeat(3));
        // Two lines; the second, centered, ends a little inside the window's edge.
        let mut b = new_book(&format!("פרק א\n{text}"));
        let flow = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 2)).unwrap();
        flow.paragraphs[0].style_id = "h1".into();
        flow.paragraphs[1].spans = vec![tok_core::spans::TextSpan::new(0, 6, tok_core::styles::CharacterFormat { font_weight: Some(700), ..Default::default() })];
        b.meta.design.opening = "window".into();
        b.meta.design.opening_scope = "all".into();
        b.meta.design.last_line_center = true;
        b.meta.design.paren_size = b.meta.design.body_size * 0.7;
        b.sync_meta();
        let lay = b.relayout_now();
        let mut checked = 0;
        for p in &lay.pages {
            for f in &p.frames {
                for l in f.lines.iter().filter(|l| l.text.starts_with("גרנולה")) {
                    checked += 1;
                    let spaces: Vec<f32> = l.glyphs.iter().filter(|g| g.character == Some(' ')).map(|g| g.width).collect();
                    assert!(spaces.len() > 3, "{:?}", l.text);
                    // The spaces of a justified line never shrink below 80%,
                    // nor does the one after the opening word stretch far.
                    for w in spaces {
                        assert!(w > 0.8 * 3.0 && w < 3.0 * 3.0, "a space of {w}pt in {:?}", l.text);
                    }
                }
            }
        }
        assert_eq!(checked, 1);
    }

}

#[cfg(test)]
mod toc_style_tests {
    use super::*;
    use crate::library::LibImg;

    /// A book as from Word: the title of each piece (a "כותרת חבורה" style),
    /// the author's name right after it (a style of its own, a subtitle),
    /// and the name of a section of the book (heading 1).
    fn book() -> Book {
        let inp: NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "שם הספר", "author": "המחבר", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null,
            "text": "באר מים חיים\nבענין צירוף ב׳ מקומות לביטול\nמרן ראש הישיבה הגאון רבי אשר הכהן זצוק״ל\nטקסט\nבגדרי טעם כעיקר וגרירת חיטים את האורז\nמרן ראש הישיבה הגאון רבי אשר הכהן זצוק״ל\nטקסט\nהחוטף מצוה מחבירו - ומצות האב במילה\nהגאון הצדיק רבי נתן נטע זצוק״ל\nטקסט",
            "docx": null, "docx_map": null
        }))
        .unwrap();
        let mut b = build_new_book(&inp, tok_typeset::font::FontManager::default(), None);
        let piece = b.meta.design.new_extra_head("כותרת חבורה", 1, "havura");
        let mut author = b.meta.design.new_extra_head("שם הכותב", 1, "author");
        author.chapter = false;
        author.in_toc = false;
        let (pid, aid) = (piece.id.clone(), author.id.clone());
        b.meta.design.extra_heads = vec![piece, author];
        let flow = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 10)).expect("text");
        for (i, p) in flow.paragraphs.iter_mut().enumerate() {
            p.style_id = match i {
                0 => "h1".into(),
                1 | 4 | 7 => pid.clone(),
                2 | 5 | 8 => aid.clone(),
                _ => "body".into(),
            };
        }
        b.sync_meta();
        b
    }

    fn toc_lines(b: &mut Book) -> Vec<(String, String)> {
        let lay = b.relayout_now();
        let toc = b.meta.parts.iter().find(|(_, m)| m.kind == "toc").map(|(k, _)| k.clone()).unwrap();
        let mut out = Vec::new();
        for (i, p) in lay.pages.iter().enumerate() {
            if lay.page_part[i] != toc {
                continue;
            }
            for f in &p.frames {
                for l in &f.lines {
                    let mut gs: Vec<_> = l.glyphs.iter().collect();
                    gs.sort_by(|a, b| b.x.total_cmp(&a.x));
                    let text: String = gs.iter().filter_map(|g| g.character).collect();
                    let fam = l.glyphs.first().and_then(|g| l.font_of(g)).unwrap_or("").to_string();
                    out.push((text, fam));
                }
            }
        }
        out
    }

    #[test]
    fn author_line_in_book_order_without_page() {
        let mut b = book();
        let aid = b.meta.design.extra_heads[1].id.clone();
        // Left out until the user lists it.
        let lines = toc_lines(&mut b);
        assert!(!lines.iter().any(|(t, _)| t.contains("זצוק")), "{lines:?}");
        apply_toc_style(&mut b.meta.design, &aid, &TocStylePatch { show: Some(true), ..Default::default() });
        apply_toc_style(&mut b.meta.design, "h1", &TocStylePatch { page: Some(false), size: Some(14.0), ..Default::default() });
        b.sync_meta();
        let lines = toc_lines(&mut b);
        let texts: Vec<&str> = lines.iter().map(|(t, _)| t.as_str()).collect();
        let at = |w: &str| texts.iter().position(|t| t.contains(w)).unwrap_or_else(|| panic!("{w} in {texts:?}"));
        assert!(at("תוכן") < at("באר מים"));
        assert!(at("באר מים") < at("צירוף"));
        // In the order of the book: the author's line right where it is, after its title.
        assert!(at("צירוף") + 1 == at("רבי אשר"), "author in book order: {texts:?}");
        assert!(at("החוטף") + 1 == at("נטע"), "{texts:?}");
        assert!(!texts[at("רבי אשר")].contains('.'), "no leader on the author's line");
        assert!(!texts[at("באר מים")].contains('.'), "no page number on the section line");
        assert!(texts[at("צירוף")].contains(".."), "the title keeps its leader");
        let lay = b.relayout_now();
        assert!(lay.headings.iter().any(|h| h.style == aid && h.toc));
        // Every titled line fits on one line (none breaks in two).
        assert_eq!(texts.iter().filter(|t| t.contains("..")).count(), 3, "{texts:?}");
    }

    #[test]
    fn old_files_with_above_still_load() {
        let t: crate::design::TocStyle = serde_json::from_str(r#"{"style":"h1","show":true,"page":false,"above":true,"indent":4}"#).expect("loads");
        assert_eq!((t.style.as_str(), t.page, t.indent), ("h1", false, 4.0));
    }

    /// Writes the table of contents page as SVG, to look at by eye:
    /// TOC_SVG=/path/to/out.svg cargo test toc_preview -- --ignored
    #[test]
    #[ignore]
    fn toc_preview() {
        let mut b = book();
        let aid = b.meta.design.extra_heads[1].id.clone();
        b.meta.design.body_font = "David Libre".into();
        apply_toc_style(&mut b.meta.design, &aid, &TocStylePatch { show: Some(true), ..Default::default() });
        apply_toc_style(&mut b.meta.design, "h1", &TocStylePatch { page: Some(false), size: Some(15.0), indent: Some(0.0), ..Default::default() });
        let pid = b.meta.design.extra_heads[0].id.clone();
        apply_toc_style(&mut b.meta.design, &pid, &TocStylePatch { size: Some(12.5), indent: Some(14.0), ..Default::default() });
        apply_toc_style(&mut b.meta.design, &aid, &TocStylePatch { indent: Some(14.0), ..Default::default() });
        b.meta.design.toc_title = "תוכן עניינים".into();
        let svg = std::fs::read("../ornaments/svg/divider/calli-div-03.svg").unwrap();
        b.pkg.assets.insert("ornaments/d.svg".into(), svg);
        b.meta.toc_orn = Some(LibImg { asset: "ornaments/d.svg".into(), w_px: 600, h_px: 80, opening: None, name: "d".into(), inset: None, inset_tb: None });
        b.sync_meta();
        let lay = b.relayout_now();
        let toc = b.meta.parts.iter().find(|(_, m)| m.kind == "toc").map(|(k, _)| k.clone()).unwrap();
        let i = lay.page_part.iter().position(|p| *p == toc).unwrap();
        let mut assets: std::collections::HashMap<String, Vec<u8>> = b.pkg.assets.clone().into_iter().collect();
        for o in lay.pages[i].ornaments.iter() {
            if let Some(a) = &o.asset_path {
                if let Some(s) = crate::pagetpl::svg_for_book(a, &b.pkg.assets) {
                    assets.insert(a.clone(), s.into_bytes());
                }
            }
        }
        let mut cache = crate::svg::GlyphCache::default();
        let out = std::env::var("TOC_SVG").unwrap_or_else(|_| "/tmp/toc.svg".into());
        std::fs::write(&out, crate::svg::page_svg(&lay.pages[i], &b.engine.font_manager, &mut cache, &assets)).unwrap();
        // And what the design panel is given, to look at it in a browser.
        let _ = std::fs::write(format!("{out}.json"), serde_json::to_string(&structure_of(&b)).unwrap());
    }

    /// A running head with a leader: the chapter by the outer edge, the
    /// folio by the binding, a line between them.
    fn header_leader_book() -> Book {
        let body = "טקסט ארוך של הסימן שממלא את העמוד. ".repeat(400);
        let inp: NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "שם הספר", "author": "המחבר", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null,
            "text": format!("הברכה על מאכלים שנשתנו\n{body}"),
            "docx": null, "docx_map": null
        }))
        .unwrap();
        let mut b = build_new_book(&inp, tok_typeset::font::FontManager::default(), None);
        let flow = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 2 && f.paragraphs[0].text.contains("מאכלים"))).expect("text");
        flow.paragraphs[0].style_id = "h1".into();
        let d = &mut b.meta.design;
        d.header_on = true;
        d.header_recto = "chapter".into();
        d.header_verso = "chapter".into();
        d.header_align = "inner".into();
        d.header_rule = false;
        d.folio = "outer".into();
        d.folio_bottom = false;
        d.header_leader = true;
        b.sync_meta();
        b
    }

    #[test]
    fn running_head_leader_fills_to_the_folio() {
        let mut b = header_leader_book();
        let lay = b.relayout_now();
        let mut seen = 0;
        for p in &lay.pages {
            let heads: Vec<_> = p.frames.iter().filter(|f| f.flow_id == "header").collect();
            if heads.len() < 2 {
                continue;
            }
            let top = heads.iter().map(|f| f.rect.y + f.rect.height).fold(f32::MIN, f32::max);
            let rules: Vec<_> = p.column_rules.iter().filter(|r| r.1 <= top && (r.1 - r.3).abs() < 0.01).collect();
            assert_eq!(rules.len(), 1, "one line between head and folio: {rules:?}");
            let r = rules[0];
            // The line reaches from one text to the other.
            let ink = |f: &tok_typeset::geometry::TextFrameBox| f.lines[0].horizontal_extent();
            let mut ends: Vec<(f32, f32)> = heads.iter().map(|f| { let (a, z) = ink(f); (f.rect.x + a, f.rect.x + z) }).collect();
            ends.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!((r.0 - (ends[0].1 + 4.0)).abs() < 1.0 && (r.2 - (ends[1].0 - 4.0)).abs() < 1.0, "{r:?} {ends:?}");
            seen += 1;
        }
        assert!(seen >= 2, "pages with a running head: {seen}");
        // Off: no line.
        b.meta.design.header_leader = false;
        b.sync_meta();
        let lay = b.relayout_now();
        assert!(lay.pages.iter().all(|p| p.column_rules.iter().all(|r| r.1 > 60.0)));
    }

    /// HEADER_SVG=/path/out.svg cargo test header_leader_preview -- --ignored
    #[test]
    #[ignore]
    fn header_leader_preview() {
        let mut b = header_leader_book();
        b.meta.design.body_font = "Frank Ruhl Libre".into();
        b.meta.design.header_bold = true;
        if let Ok(f) = std::env::var("HEADER_ORN") {
            let svg = std::fs::read_to_string(f).unwrap();
            let (w, h) = crate::libpack::view_box(&svg);
            b.pkg.add_ornament_asset("ornaments/d.svg", svg.into_bytes());
            b.meta.header_leader_orn = Some(LibImg { asset: "ornaments/d.svg".into(), w_px: w.round() as u32, h_px: h.round() as u32, opening: None, name: "d".into(), inset: None, inset_tb: None });
            if let Ok(size) = std::env::var("HEADER_ORN_SIZE") {
                b.meta.design.header_leader_orn_size = size.parse().unwrap();
            }
        }
        b.sync_meta();
        let lay = b.relayout_now();
        let mut cache = crate::svg::GlyphCache::default();
        let out = std::env::var("HEADER_SVG").unwrap_or_else(|_| "/tmp/header".into());
        let mut assets: HashMap<String, Vec<u8>> = b.pkg.assets.clone();
        for o in lay.pages.iter().flat_map(|p| p.ornaments.iter()) {
            if let Some(a) = &o.asset_path {
                if let Some(s) = crate::pagetpl::svg_for_book(a, &b.pkg.assets) {
                    assets.insert(a.clone(), s.into_bytes());
                }
            }
        }
        let with_head: Vec<_> = lay.pages.iter().filter(|p| p.frames.iter().filter(|f| f.flow_id == "header").count() >= 2).take(2).collect();
        for (k, p) in with_head.iter().enumerate() {
            std::fs::write(format!("{out}-{k}.svg"), crate::svg::page_svg(p, &b.engine.font_manager, &mut cache, &assets)).unwrap();
        }
    }

    #[test]
    fn bold_running_head_is_set_bold() {
        let mut b = header_leader_book();
        b.meta.design.body_font = "Frank Ruhl Libre".into();
        let face = |b: &mut Book| -> String {
            let lay = b.relayout_now();
            let p = lay.pages.iter().find(|p| p.frames.iter().filter(|f| f.flow_id == "header").count() >= 2).expect("a running head");
            let f = p.frames.iter().filter(|f| f.flow_id == "header").max_by(|a, b| a.rect.width.total_cmp(&b.rect.width)).unwrap();
            let l = &f.lines[0];
            l.font_of(&l.glyphs[0]).unwrap_or("").to_string()
        };
        b.meta.design.header_bold = false;
        b.sync_meta();
        let plain = face(&mut b);
        b.meta.design.header_bold = true;
        b.sync_meta();
        let bold = face(&mut b);
        assert_ne!(plain, bold, "the bold face: {plain} / {bold}");
    }

    #[test]
    fn running_head_leader_never_centered_and_with_ornaments() {
        let mut b = header_leader_book();
        // A centered head and a template in places: with the leader, one
        // piece by the binding all the same.
        b.meta.design.header_align = "center".into();
        b.meta.design.header_recto = "custom".into();
        b.meta.design.header_right_tpl = " | {פרק} | ".into();
        let svg = std::fs::read("../ornaments/svg/divider/calli-div-03.svg").unwrap();
        b.pkg.add_ornament_asset("ornaments/d.svg", svg);
        b.meta.header_leader_orn = Some(LibImg { asset: "ornaments/d.svg".into(), w_px: 600, h_px: 80, opening: None, name: "d".into(), inset: None, inset_tb: None });
        b.sync_meta();
        let lay = b.relayout_now();
        let mut seen = 0;
        for p in &lay.pages {
            let heads: Vec<_> = p.frames.iter().filter(|f| f.flow_id == "header").collect();
            if heads.len() < 2 {
                continue;
            }
            let top = heads.iter().map(|f| f.rect.y + f.rect.height).fold(f32::MIN, f32::max);
            let rules: Vec<_> = p.column_rules.iter().filter(|r| r.1 <= top).collect();
            assert_eq!(rules.len(), 1, "one line, not one on each side: {rules:?}");
            let orns: Vec<_> = p.ornaments.iter().filter(|o| o.ornament_id == "header-leader-orn").collect();
            assert_eq!(orns.len(), 2, "an ornament at each end");
            assert!(orns.iter().any(|o| o.asset_path.as_deref() == Some("libflip/ornaments/d.svg")));
            let r = rules[0];
            for o in &orns {
                let (a, z) = (o.rect.x, o.rect.x + o.rect.width);
                assert!((a - 0.5..z + 0.5).contains(&r.2) || (a - 0.5..z + 0.5).contains(&r.0), "the line meets the ornaments: {r:?} {a}..{z}");
            }
            seen += 1;
        }
        assert!(seen >= 2);
    }

    /// A half ornament starts as a hair-thin line: the leader runs on into
    /// it, up to its head, and leaves no gap.
    #[test]
    fn running_head_leader_runs_into_a_half_ornament() {
        let mut b = header_leader_book();
        let svg = std::fs::read_to_string("../ornaments/svg/half/half-dots.svg").unwrap();
        let (w, h) = crate::libpack::view_box(&svg);
        b.pkg.add_ornament_asset("ornaments/d.svg", svg.into_bytes());
        b.meta.header_leader_orn = Some(LibImg { asset: "ornaments/d.svg".into(), w_px: w as u32, h_px: h as u32, opening: None, name: "d".into(), inset: None, inset_tb: None });
        b.sync_meta();
        assert!(!b.meta.header_leader_join.is_empty(), "the drawing's join is read");
        let lay = b.relayout_now();
        let mut seen = 0;
        for p in &lay.pages {
            let orns: Vec<_> = p.ornaments.iter().filter(|o| o.ornament_id == "header-leader-orn").collect();
            if orns.len() != 2 {
                continue;
            }
            let (lo, hi) = (orns.iter().map(|o| o.rect.x + o.rect.width).fold(f32::MAX, f32::min), orns.iter().map(|o| o.rect.x).fold(f32::MIN, f32::max));
            let y = orns[0].rect.y + orns[0].rect.height / 2.0;
            let r = p.column_rules.iter().find(|r| (r.1 - y).abs() < 0.5).expect("the leader");
            let ow = orns[0].rect.width;
            // The line goes most of the way into each ornament: its first
            // three quarters are a hair-thin line before the diamond.
            assert!(r.0 < lo - 0.6 * ow && r.2 > hi + 0.6 * ow, "{r:?} {lo} {hi} {ow}");
            assert!(r.0 > lo - ow && r.2 < hi + ow, "not past the head: {r:?}");
            seen += 1;
        }
        assert!(seen >= 2);
    }

    /// A book in two columns, with a chapter heading between two long runs
    /// of text.
    fn two_column_book(lines: usize) -> Book {
        let body = "טקסט ארוך של הסימן שממלא את העמוד ועוד מילים. ".repeat(12);
        let text: Vec<String> = std::iter::once("פרק ראשון".to_string())
            .chain((0..lines).map(|_| body.clone()))
            .chain(std::iter::once("פרק שני".to_string()))
            .chain((0..lines).map(|_| body.clone()))
            .collect();
        let inp: NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "שם הספר", "author": "המחבר", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null,
            "text": text.join("\n"), "docx": null, "docx_map": null
        }))
        .unwrap();
        let mut b = build_new_book(&inp, tok_typeset::font::FontManager::default(), None);
        let flow = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() > lines)).expect("text");
        let second = lines + 1;
        flow.paragraphs[0].style_id = "h1".into();
        flow.paragraphs[second].style_id = "h1".into();
        b.meta.design.columns = 2;
        b.meta.design.chapter_new_page = false;
        b.sync_meta();
        b
    }

    /// The ornament at the end of a section in a book in columns stands on
    /// a line of its own across both columns, centred on the page, and the
    /// columns above it end at the same height.
    #[test]
    fn end_ornament_spans_the_columns() {
        let mut b = two_column_book(3);
        b.pkg.assets.insert("ornaments/e.svg".into(), b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 40'/>".to_vec());
        b.meta.chapter_end_orn = Some(LibImg { asset: "ornaments/e.svg".into(), w_px: 100, h_px: 40, opening: None, name: "e".into(), inset: None, inset_tb: None });
        b.meta.chapter_end_level = 1;
        b.sync_meta();
        let lay = b.relayout_now();
        let (pi, page, orn) = lay
            .pages
            .iter()
            .enumerate()
            .find_map(|(i, p)| p.ornaments.iter().find(|o| o.asset_path.as_deref() == Some("lib/ornaments/e.svg")).map(|o| (i, p, o.clone())))
            .expect("an end ornament");
        let content = b.engine.content_rect_for_side(if pi % 2 == 0 { tok_typeset::multi_flow::SpreadSide::Recto } else { tok_typeset::multi_flow::SpreadSide::Verso });
        let mid = orn.rect.x + orn.rect.width / 2.0;
        let page_mid = content.x + content.width / 2.0;
        assert!((mid - page_mid).abs() < 2.0, "ornament centre {mid} vs page centre {page_mid}");
        // The two columns of text right above it end near the same height.
        let bottoms: Vec<f32> = page
            .frames
            .iter()
            .filter(|f| f.flow_id != "header" && f.rect.y + f.rect.height <= orn.rect.y + 0.5 && f.rect.width < content.width * 0.7)
            .filter_map(|f| f.lines.last().map(|l| f.rect.y + l.baseline_y))
            .collect();
        assert!(bottoms.len() >= 2, "{bottoms:?}");
        let (lo, hi) = bottoms.iter().fold((f32::MAX, f32::MIN), |(a, z), &v| (a.min(v), z.max(v)));
        let lead = b.meta.design.leading;
        assert!(hi - lo <= lead * 1.5, "columns end at {bottoms:?}");
    }

    /// A divider stands alone on its page, with no running head, and the
    /// text after it starts on the next page.
    #[test]
    fn divider_has_a_page_of_its_own() {
        let mut b = two_column_book(2);
        b.meta.design.header_on = true;
        b.meta.design.chapter_side = String::new();
        for m in b.meta.parts.values_mut() {
            m.start_odd = false;
        }
        let flow = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() > 3)).expect("text");
        let at = flow.paragraphs.len() / 2;
        flow.paragraphs[at].style_id = crate::layout::DIVIDER.into();
        flow.paragraphs[at].text = "מדור שני".into();
        let div_id = flow.paragraphs[at].id;
        let next_id = flow.paragraphs[at + 1].id;
        b.sync_meta();
        let lay = b.relayout_now();
        let page_of = |id: tok_core::id::NodeId| lay.pages.iter().position(|p| p.frames.iter().any(|f| f.lines.iter().any(|l| l.paragraph_id == Some(id)))).unwrap();
        let dp = page_of(div_id);
        assert_eq!(dp % 2, 0, "a divider stands on a left-hand (odd) page");
        assert_eq!(page_of(next_id), dp + 1, "the text after the divider starts on the next page");
        let page = &lay.pages[dp];
        let ids: std::collections::HashSet<_> = page.frames.iter().filter(|f| f.flow_id != "header").flat_map(|f| f.lines.iter().filter_map(|l| l.paragraph_id)).collect();
        assert!(ids.iter().all(|id| *id == div_id || !b.root.sections.iter().flat_map(|s| s.flows.iter()).flat_map(|f| f.paragraphs.iter()).any(|p| p.id == *id)), "only the divider on its page");
        assert!(!page.frames.iter().any(|f| f.flow_id == "header"), "no running head on a divider page");
        // A little above the middle of the page.
        let content = b.engine.content_rect_for_side(tok_typeset::multi_flow::SpreadSide::Recto);
        let y = page.frames.iter().filter(|f| f.flow_id != "header").flat_map(|f| f.lines.iter().filter(|l| l.paragraph_id == Some(div_id)).map(move |l| f.rect.y + l.baseline_y)).next().unwrap();
        assert!(y > content.y + content.height * 0.25 && y < content.y + content.height * 0.6, "divider at {y}");
    }

    /// A book with three sections (dividers), each in list mode: the page
    /// of the second shows all three names, its own in full ink and the
    /// others faded, the book's name over them, a separator between each
    /// two, and a gate from the library that runs off the foot of the page.
    fn divider_list_book(sep: &str) -> (Book, Vec<tok_core::id::NodeId>) {
        let body = "טקסט ארוך של הסימן שממלא את העמוד ועוד מילים. ".repeat(6);
        let names = ["טעם כעיקר", "נותן טעם לפגם", "חתיכה נעשית נבילה", "בשר בחלב", "נ״ט בר נ״ט", "ביטול יבש ביבש", "בהמה המקשה"];
        let mut lines = Vec::new();
        for n in names {
            lines.push(n.to_string());
            lines.push(body.clone());
        }
        let inp: NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "שירת הבאר", "author": "המחבר", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null,
            "text": lines.join("\n"), "docx": null, "docx_map": null
        }))
        .unwrap();
        let mut b = build_new_book(&inp, tok_typeset::font::FontManager::default(), None);
        let flow = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() >= 14)).expect("text");
        let mut ids = Vec::new();
        for (i, p) in flow.paragraphs.iter_mut().enumerate() {
            if i % 2 == 0 {
                p.style_id = crate::layout::DIVIDER.into();
                ids.push(p.id);
            }
        }
        let d = &mut b.meta.design;
        d.divider_mode = "list".into();
        d.divider_title = true;
        d.divider_frame_width = 75.0;
        d.divider_bleed = true;
        d.divider_sep = sep.into();
        let svg = std::fs::read_to_string("../ornaments/svg/gate/gate-arch.svg").unwrap();
        b.pkg.assets.insert("ornaments/g.svg".into(), svg.clone().into_bytes());
        b.meta.divider_frame = Some(LibImg {
            asset: "ornaments/g.svg".into(),
            w_px: 700,
            h_px: 1000,
            opening: None,
            name: "g".into(),
            inset: Some(crate::libpack::frame_inner(&svg)),
            inset_tb: crate::libpack::gate_insets(&svg),
        });
        b.meta.design.divider_look = "img".into();
        b.sync_meta();
        (b, ids)
    }

    #[test]
    fn divider_lists_every_section() {
        let (mut b, ids) = divider_list_book("line");
        let lay = b.relayout_now();
        let page_of = |id: tok_core::id::NodeId| lay.pages.iter().position(|p| p.frames.iter().any(|f| f.lines.iter().any(|l| l.paragraph_id == Some(id)))).unwrap();
        let dp = page_of(ids[2]);
        let page = &lay.pages[dp];
        assert!(!page.frames.iter().any(|f| f.flow_id == "header"), "no running head on a divider page");
        let lines: Vec<_> = page.frames.iter().flat_map(|f| f.lines.iter()).filter(|l| !l.text.trim().trim_matches('\u{200B}').is_empty()).collect();
        let texts: Vec<String> = lines.iter().map(|l| l.text.clone()).collect();
        assert!(texts.iter().any(|t| t.contains("שירת הבאר")), "the book's name on top: {texts:?}");
        for n in ["טעם כעיקר", "חתיכה נעשית נבילה", "בהמה המקשה"] {
            assert!(texts.iter().any(|t| t.contains(n)), "{n} in the list: {texts:?}");
        }
        let colour = |l: &tok_typeset::geometry::LineBox| l.visual_runs.first().map(|r| r.color.clone());
        let own = lines.iter().find(|l| l.paragraph_id == Some(ids[2])).expect("its own name");
        let other = lines.iter().find(|l| l.text.contains("בשר בחלב")).expect("another name");
        assert_ne!(colour(own), colour(other), "the other names are faded");
        // The faded names are faded on screen too, not only in the PDF.
        let svg = crate::svg::page_svg(page, &b.engine.font_manager, &mut crate::svg::GlyphCache::default(), &std::collections::HashMap::new());
        let grey = other.colors.iter().map(|c| c.to_css_rgb()).find(|c| c != "#000000").expect("a grey");
        assert!(svg.contains(&format!("fill=\"{grey}\"")), "{grey} in the page shown on screen");
        let seps = page.ornaments.iter().filter(|o| o.ornament_id == "divider-sep").count();
        assert_eq!(seps, 6, "a line between each two names");
        let frame = page.ornaments.first().expect("the gate");
        assert!(frame.asset_path.as_deref().is_some_and(|a| a.starts_with("libframe/")), "the gate first, under the text");
        assert!(frame.rect.y + frame.rect.height > page.dimensions.height, "the gate runs off the foot of the page");
        assert!(frame.rect.width < page.dimensions.width * 0.8, "narrower than the page");
        // Every name inside the gate.
        for l in &lines {
            let f = page.frames.iter().find(|f| f.lines.iter().any(|x| std::ptr::eq(x, *l))).unwrap();
            let y = f.rect.y + l.baseline_y;
            assert!(y > frame.rect.y && y < page.dimensions.height, "line at {y}");
        }
        // Still only the divider's own paragraph from the book on its page.
        let book_ids: std::collections::HashSet<_> = b.root.sections.iter().flat_map(|s| s.flows.iter()).flat_map(|f| f.paragraphs.iter()).map(|p| p.id).collect();
        assert!(lines.iter().filter_map(|l| l.paragraph_id).filter(|id| book_ids.contains(id)).all(|id| id == ids[2]));
        assert_eq!(dp % 2, 0, "on a left-hand page");
    }

    /// Writes the divider pages as PDF, to look at by eye:
    /// DIVIDER_PDF=/path/out.pdf cargo test divider_preview -- --ignored
    #[test]
    #[ignore]
    fn divider_preview() {
        let (mut b, ids) = divider_list_book(&std::env::var("DIVIDER_SEP").unwrap_or_else(|_| "line".into()));
        if let Ok(look) = std::env::var("DIVIDER_LOOK") {
            b.meta.design.divider_look = look;
            b.sync_meta();
        }
        let lay = b.relayout_now();
        let pages: Vec<_> = ids
            .iter()
            .filter_map(|id| lay.pages.iter().find(|p| p.frames.iter().any(|f| f.lines.iter().any(|l| l.paragraph_id == Some(*id)))).cloned())
            .take(3)
            .collect();
        let o = tok_pdf::PdfExportOptions {
            draw_page_numbers: false,
            ornament_assets: pages
                .iter()
                .flat_map(|p| p.ornaments.iter())
                .filter_map(|o| o.asset_path.clone())
                .filter_map(|a| crate::pagetpl::svg_for_book(&a, &b.pkg.assets).map(|s| (a, s)))
                .collect(),
            ..Default::default()
        };
        let bytes = tok_pdf::PdfPrePressEngine::export_pdf_with_fonts(&pages, &o, &b.engine.font_manager).unwrap();
        std::fs::write(std::env::var("DIVIDER_PDF").unwrap(), bytes).unwrap();
    }

    /// Lines of the title page given a place: at the top, the middle and the
    /// foot of the page, and a free line among them.
    #[test]
    fn cover_lines_go_where_placed() {
        let mut b = book();
        b.meta.cover.title = "שם הספר".into();
        b.meta.cover.author = "המחבר".into();
        b.meta.cover.place = "ירושלים".into();
        b.meta.cover.pos.insert("title".into(), "top".into());
        b.meta.cover.lines = vec![crate::meta::CoverLine { text: "בעזהי״ת".into(), pos: "top".into(), size: 11.0 }, crate::meta::CoverLine { text: "שורה למטה".into(), pos: "bottom".into(), size: 0.0 }];
        b.sync_meta();
        let lay = b.relayout_now();
        let cover = b.meta.parts.iter().find(|(_, m)| m.kind == "cover").map(|(k, _)| k.clone()).unwrap();
        let i = lay.page_part.iter().position(|p| *p == cover).unwrap();
        let page = &lay.pages[i];
        let content = b.engine.content_rect_for_side(tok_typeset::multi_flow::SpreadSide::Recto);
        let lines: Vec<(f32, String)> = page
            .frames
            .iter()
            .flat_map(|f| f.lines.iter().map(move |l| (f.rect.y + l.baseline_y - content.y, l.glyphs.len())))
            .filter(|(_, n)| *n > 1)
            .map(|(y, n)| (y, n.to_string()))
            .collect();
        assert!(lines.len() >= 5, "{lines:?}");
        let ys: Vec<f32> = lines.iter().map(|l| l.0).collect();
        let h = content.height;
        // The free line and the title at the top, the author in the middle,
        // the place and the free line at the foot.
        assert!(ys[0] < h * 0.15 && ys[1] < h * 0.2, "{ys:?}");
        assert!(ys[2] > h * 0.35 && ys[2] < h * 0.65, "{ys:?}");
        assert!(ys[ys.len() - 1] > h * 0.85, "{ys:?}");
        assert_eq!(lay.page_part.iter().filter(|p| **p == cover).count(), 1);
    }

    /// The title page as rows, like a sample of the user's: "ספר" small
    /// over the name, three lines of description, the author and the place,
    /// each row its own size and color, the spaces between them kept, and
    /// the place and year at the foot by a flexible space.
    #[test]
    fn cover_rows_set_as_asked() {
        use crate::meta::CoverRow;
        let mut b = book();
        let row = |role: &str, text: &str, size: f32, gap: f32| CoverRow { role: role.into(), text: text.into(), size, gap, ..Default::default() };
        b.meta.cover.color = "#3a2a7a".into();
        b.meta.cover.rows = vec![
            row("", "ספר", 12.0, 10.0),
            row("title", "פתחי ברכה", 22.0, 4.0),
            row("subtitle", "בו נסדרו הלכות ברכות לפרטיהן\nעם מקורות הדינים מהש״ס והראשונים\nבשילוב הוראות הפוסקים בנידונים מעשיים", 13.0, 40.0),
            row("", "בעזרת החונן לאדם דעת", 13.0, 35.0),
            row("author", "יאיר", 12.0, 6.0),
            CoverRow { join: true, ..row("", "בהרה״ג יהושע שליט״א", 10.0, 0.0) },
            CoverRow { join: true, ..row("", "רינמן", 12.0, 0.0) },
            row("place", "מודיעין עילית", 12.0, -1.0),
            row("year", "כסלו תשפ״ז", 12.0, 2.0),
        ];
        b.sync_meta();
        let lay = b.relayout_now();
        let cover = b.meta.parts.iter().find(|(_, m)| m.kind == "cover").map(|(k, _)| k.clone()).unwrap();
        let i = lay.page_part.iter().position(|p| *p == cover).unwrap();
        let page = &lay.pages[i];
        let content = b.engine.content_rect_for_side(tok_typeset::multi_flow::SpreadSide::Recto);
        let lines: Vec<f32> = page
            .frames
            .iter()
            .flat_map(|f| f.lines.iter().filter(|l| l.glyphs.len() > 1).map(move |l| f.rect.y + l.baseline_y - content.y))
            .collect();
        assert_eq!(lines.len(), 9, "{lines:?}");
        let h = content.height;
        // "ספר" near the top, the name right under it, the description
        // some 40 mm lower, the place and year at the foot.
        assert!(lines[0] < h * 0.12, "{lines:?}");
        assert!(lines[1] - lines[0] < 50.0, "{lines:?}");
        assert!(lines[2] - lines[1] > crate::design::mm_to_pt(35.0), "{lines:?}");
        assert!(lines[8] > h * 0.9, "{lines:?}");
        assert_eq!(lay.page_part.iter().filter(|p| **p == cover).count(), 1);
        // The color of the page reaches the lines.
        let colored = page.frames.iter().flat_map(|f| f.lines.iter()).any(|l| l.colors.iter().any(|c| matches!(c, tok_core::styles::Color::Rgb { b, .. } if *b > 0.4)));
        assert!(colored);
        // The author's line holds three rows, the middle one smaller.
        let author = page.frames.iter().flat_map(|f| f.lines.iter()).filter(|l| l.glyphs.len() > 1).nth(6).unwrap();
        assert!(author.glyphs.len() > 24, "{}", author.glyphs.len());
    }

    /// With chapters set to open on the left, the text after a divider
    /// opens on a left-hand page too, the page between them left blank.
    #[test]
    fn text_after_divider_opens_on_the_left() {
        for at_off in [0usize, 1] {
            let mut b = two_column_book(2);
            b.meta.design.chapter_side = "left".into();
            let flow = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() > 3)).expect("text");
            let at = flow.paragraphs.len() / 2 + at_off;
            flow.paragraphs[at].style_id = crate::layout::DIVIDER.into();
            flow.paragraphs[at].text = "מדור".into();
            let (div_id, next_id) = (flow.paragraphs[at].id, flow.paragraphs[at + 1].id);
            b.sync_meta();
            let lay = b.relayout_now();
            let page_of = |id: tok_core::id::NodeId| lay.pages.iter().position(|p| p.frames.iter().any(|f| f.lines.iter().any(|l| l.paragraph_id == Some(id)))).unwrap();
            let dp = page_of(div_id);
            assert_eq!(dp % 2, 0, "divider on a left-hand page");
            assert_eq!(page_of(next_id), dp + 2, "text after it on the next left-hand page");
        }
    }

    /// The book of `two_column_book` with the program's end-of-section
    /// ornament.
    fn with_end_ornament(b: &mut Book) {
        b.pkg.assets.insert("ornaments/e.svg".into(), b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 40'/>".to_vec());
        b.meta.chapter_end_orn = Some(LibImg { asset: "ornaments/e.svg".into(), w_px: 100, h_px: 40, opening: None, name: "e".into(), inset: None, inset_tb: None });
        b.meta.chapter_end_level = 1;
        b.sync_meta();
    }

    /// The end-of-section ornament is never alone on a page: whatever the
    /// length of the text, it shares its page with the end of that text.
    #[test]
    fn end_ornament_never_alone_on_a_page() {
        let mut tried = 0;
        for lines in 1..=4 {
            for extra in 0..14 {
                let mut b = two_column_book(lines);
                let flow = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() > lines)).expect("text");
                let more = " ועוד שורה של טקסט".repeat(extra * 3);
                flow.paragraphs[lines].text.push_str(&more);
                with_end_ornament(&mut b);
                let lay = b.relayout_now();
                for p in &lay.pages {
                    for o in p.ornaments.iter().filter(|o| o.asset_path.as_deref() == Some("lib/ornaments/e.svg")) {
                        tried += 1;
                        let above = p
                            .frames
                            .iter()
                            .filter(|f| f.flow_id != "header")
                            .flat_map(|f| f.lines.iter().map(move |l| (f.rect.y + l.baseline_y, l.glyphs.len())))
                            .any(|(y, n)| n > 0 && y < o.rect.y);
                        assert!(above, "ornament alone at the top of page {} (lines {lines}, extra {extra})", p.page_index);
                    }
                }
            }
        }
        assert!(tried > 20);
    }

    /// The section before a divider ends with the ornament, on the page of
    /// its last text, and the divider's own page has none.
    #[test]
    fn end_ornament_before_a_divider() {
        let mut b = two_column_book(3);
        let flow = b.root.sections.iter_mut().find_map(|s| s.main_flow_mut().filter(|f| f.paragraphs.len() > 3)).expect("text");
        let at = flow.paragraphs.len() - 2;
        flow.paragraphs[at].style_id = crate::layout::DIVIDER.into();
        flow.paragraphs[at].text = "רבותינו".into();
        let (div_id, before_id) = (flow.paragraphs[at].id, flow.paragraphs[at - 1].id);
        with_end_ornament(&mut b);
        let lay = b.relayout_now();
        let page_of = |id: tok_core::id::NodeId| lay.pages.iter().rposition(|p| p.frames.iter().any(|f| f.lines.iter().any(|l| l.paragraph_id == Some(id)))).unwrap();
        let has_orn = |i: usize| lay.pages[i].ornaments.iter().any(|o| o.asset_path.as_deref() == Some("lib/ornaments/e.svg"));
        assert!(!has_orn(page_of(div_id)), "no end ornament on the divider's page");
        assert!(has_orn(page_of(before_id)), "the end ornament after the text before the divider");
    }
}

#[cfg(test)]
mod find_tests {
    use super::*;
    use tok_core::id::FractionalIndex;
    use tok_core::model::{Flow, FlowId, FlowType};
    use tok_core::spans::TextSpan;
    use tok_core::styles::CharacterFormat;

    /// A part with one paragraph that refers to a footnote, and one note
    /// that nothing refers to.
    fn book() -> (DocumentRoot, String, String) {
        let mut root = DocumentRoot::new("ספר");
        let mut sec = SectionNode::new("גוף", "default");
        let note = ParagraphNode::new(FractionalIndex("a".into()), "note", "שלום בהערה");
        let orphan = ParagraphNode::new(FractionalIndex("b".into()), "note", "שלום יתום");
        let nid = note.id.to_string();
        let mut p = ParagraphNode::new(FractionalIndex("a".into()), "body", "שלום עולם\u{E000}");
        p.spans.push(TextSpan::new(9, 10, CharacterFormat { character_style_id: Some(format!("fn:{nid}")), ..Default::default() }));
        let pid = p.id.to_string();
        sec.flows[0].paragraphs.push(p);
        let mut notes = Flow::new(FlowId::new("notes"), FlowType::Footnote);
        notes.paragraphs.push(note);
        notes.paragraphs.push(orphan);
        sec.flows.push(notes);
        root.sections.push(sec);
        (root, pid, nid)
    }

    #[test]
    fn notes_are_searched_only_when_asked() {
        let (root, pid, nid) = book();
        let opts = |include_notes| FindOpts { match_niqqud: false, part_id: None, include_notes };
        let text_only = find_matches(&root, "שלום", &opts(false));
        assert_eq!(text_only.len(), 1);
        assert!(text_only[0].note_id.is_none());

        let all = find_matches(&root, "שלום", &opts(true));
        assert_eq!(all.len(), 2, "the note without a reference is not searched");
        assert_eq!(all[1].note_id.as_deref(), Some(nid.as_str()));
        assert_eq!(all[1].par_id, pid, "a note's match points at the paragraph of its reference");
        assert_eq!(all[1].context, "שלום בהערה");
    }
}

#[cfg(test)]
mod restyle_tests {
    use super::*;

    /// A body paragraph made a heading loses its bold and italic, and keeps
    /// its footnote reference.
    #[test]
    fn new_heading_drops_manual_format() {
        let mut p = ParagraphNode::new(next_index(None, None), "body", "סימן א בדין ברכת הפירות");
        let bold = CharacterFormat { font_weight: Some(700), italic: Some(true), ..Default::default() };
        let note = CharacterFormat { character_style_id: Some("fn:x".into()), ..Default::default() };
        p.spans = vec![TextSpan::new(0, 6, bold), TextSpan::new(10, 11, note)];
        clear_manual_format(&mut p);
        assert_eq!(p.spans.len(), 1);
        assert_eq!(p.spans[0].format.character_style_id.as_deref(), Some("fn:x"));
        assert_eq!(p.spans[0].format.font_weight, None);
    }
}

// ------------------------------------------------------------------ index

/// Replaces the book's index: its entries and settings.
#[tauri::command]
pub fn set_index(index: crate::bookindex::BookIndex, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        b.edit("עריכת המפתח", |_, meta| meta.index = index);
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// Adds a mark to the index entry `term` (under `parent`, an entry id, or
/// at the top): its words looked for in the whole book (`all`), or only the
/// place in paragraph `par`. Makes the entry when there is none. Returns
/// its id.
#[tauri::command]
pub fn add_index_mark(term: String, parent: Option<String>, text: String, par: Option<String>, all: bool, app: AppHandle, st: State<'_, AppState>) -> Res<String> {
    use crate::bookindex::{norm_word, IndexEntry, IndexPlace};
    let term = crate::layout::one_line(&term);
    let text = crate::layout::one_line(&text);
    if term.is_empty() {
        return Err("כתוב את שם הערך.".into());
    }
    let parent = parent.unwrap_or_default();
    let id = with_book(&st, |b| {
        Ok(b.edit("הוספה למפתח", |_, meta| {
            let ix = &mut meta.index;
            let key = norm_word(&term);
            let at = match ix.entries.iter().position(|e| e.list.is_empty() && e.parent == parent && norm_word(&e.term) == key) {
                Some(i) => i,
                None => {
                    ix.entries.push(IndexEntry { id: NodeId::new().to_string(), term: term.clone(), parent: parent.clone(), ..Default::default() });
                    ix.entries.len() - 1
                }
            };
            let e = &mut ix.entries[at];
            let words = if text.is_empty() { term.clone() } else { text.clone() };
            match par {
                Some(p) if !all => {
                    let place = IndexPlace { par: p, text: words };
                    if !e.places.contains(&place) {
                        e.places.push(place);
                    }
                }
                _ => {
                    let k = norm_word(&words);
                    if !e.forms.iter().any(|f| norm_word(f) == k) {
                        e.forms.push(words);
                    }
                }
            }
            e.id.clone()
        }))
    })?;
    schedule(&app, &st.0);
    Ok(id)
}

#[derive(Serialize)]
pub struct IndexFound {
    id: String,
    /// The pages, as printed in the index ("" when not found).
    pages: String,
    count: usize,
    /// The first page it is on (an index into the layout), to turn to.
    first: Option<usize>,
}

/// Where each index entry was found in the last layout, and how many places
/// marked by hand lost their paragraph.
#[tauri::command]
pub fn index_info(st: State<'_, AppState>) -> Res<(Vec<IndexFound>, usize)> {
    with_book(&st, |b| {
        let Some(l) = &b.layout else { return Ok((Vec::new(), 0)) };
        let found = b
            .meta
            .index
            .entries
            .iter()
            .map(|e| {
                let pages = l.index_pages.get(&e.id).cloned().unwrap_or_default();
                IndexFound { id: e.id.clone(), pages: crate::bookindex::page_list(&pages, &l.labels), count: pages.len(), first: pages.first().copied() }
            })
            .collect();
        Ok((found, l.index_lost))
    })
}

// ---------------------------------------------------------------- sources

/// The sources quoted in the book (see `sources`).
#[tauri::command]
pub fn find_sources(st: State<'_, AppState>) -> Res<Vec<crate::sources::SourceRef>> {
    with_book(&st, |b| Ok(crate::sources::all(&b.root, &b.meta.index)))
}

/// Writes the index of sources again from `refs`, and adds its part at the
/// end of the book when there is none.
fn write_sources(root: &mut DocumentRoot, meta: &mut crate::meta::UiMeta, refs: &[crate::sources::SourceRef]) {
    let entries = crate::sources::index_entries(refs);
    meta.index.entries.retain(|e| e.list != crate::bookindex::SOURCES);
    meta.index.entries.extend(entries);
    let has = root
        .sections
        .iter()
        .any(|s| meta.parts.get(&s.id.to_string()).is_some_and(|p| crate::layout::is_auto_index(p) && p.index_list == crate::bookindex::SOURCES));
    if !has {
        let mut sec = SectionNode::new("מפתח מקורות", "page");
        let mut pm = PartMeta::for_kind("index");
        pm.auto = true;
        pm.index_list = crate::bookindex::SOURCES.into();
        meta.parts.insert(sec.id.to_string(), pm);
        if let Some(flow) = sec.main_flow_mut() {
            flow.paragraphs.clear();
            flow.paragraphs.push(ParagraphNode::new(next_index(None, None), "body", ""));
        }
        root.sections.push(sec);
    }
}

/// The book and the place that marked words are read as, offered when a
/// source is added by hand, and every book the index knows by name.
#[tauri::command]
pub fn guess_source(text: String, st: State<'_, AppState>) -> Res<(String, String, Vec<String>)> {
    with_book(&st, |b| {
        let (book, place) = crate::sources::guess(&text, &b.root);
        let mut books = crate::sources::known_books();
        for m in &b.meta.index.manual {
            if !books.contains(&m.book) {
                books.push(m.book.clone());
            }
        }
        Ok((book, place, books))
    })
}

/// Adds a source by hand (the words marked in paragraph `par`, and the book
/// and place they refer to) and writes the index of sources again.
#[tauri::command]
pub fn add_source(par: String, text: String, book: String, place: String, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    let book = crate::layout::one_line(&book).trim().to_string();
    let place = crate::layout::one_line(&place).trim().to_string();
    if book.is_empty() {
        return Err("כתוב את שם הספר.".into());
    }
    with_book(&st, |b| {
        b.edit("הוספה למפתח המקורות", |root, meta| {
            meta.index.manual.push(crate::bookindex::ManualSource { par, text: crate::layout::one_line(&text), book, place });
            let refs = crate::sources::all(root, &meta.index);
            write_sources(root, meta, &refs);
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// Takes a source added by hand out of the index of sources.
#[tauri::command]
pub fn remove_source(at: usize, app: AppHandle, st: State<'_, AppState>) -> Res<()> {
    with_book(&st, |b| {
        if at >= b.meta.index.manual.len() {
            return Err("המקור כבר הוסר.".into());
        }
        b.edit("הסרה ממפתח המקורות", |root, meta| {
            meta.index.manual.remove(at);
            let refs = crate::sources::all(root, &meta.index);
            write_sources(root, meta, &refs);
        });
        Ok(())
    })?;
    schedule(&app, &st.0);
    Ok(())
}

/// Builds the index of sources again from the sources in the book, and adds
/// its part at the end of the book when there is none. Returns how many
/// sources it lists.
#[tauri::command]
pub fn build_sources_index(app: AppHandle, st: State<'_, AppState>) -> Res<usize> {
    let n = with_book(&st, |b| {
        let refs = crate::sources::all(&b.root, &b.meta.index);
        if refs.is_empty() {
            return Err("לא נמצאו בספר מראי מקומות בסוגריים, כמו (בראשית א, ג) או (שבת כא ע״א).".into());
        }
        Ok(b.edit("מפתח מקורות", |root, meta| {
            write_sources(root, meta, &refs);
            refs.len()
        }))
    })?;
    schedule(&app, &st.0);
    Ok(n)
}

/// Starts checking the book's sources in Otzaria: the list waits on this
/// computer for the Otzaria plugin, which is opened. Returns how many.
#[tauri::command]
pub fn check_sources(app: AppHandle, st: State<'_, AppState>) -> Res<usize> {
    let refs = with_book(&st, |b| Ok(crate::sources::all(&b.root, &b.meta.index)))?;
    if refs.is_empty() {
        return Err("לא נמצאו בספר מראי מקומות בסוגריים, כמו (בראשית א, ג) או (שבת כא ע״א).".into());
    }
    crate::sources::serve(app.clone())?;
    let n = refs.len();
    crate::sources::start(refs);
    // Windows opens a link of a program's own scheme (otzaria://) in it.
    let url = format!("otzaria://open/plugin/{}", crate::sources::PLUGIN_ID);
    let _ = std::process::Command::new("explorer").arg(url).spawn();
    Ok(n)
}

/// The check of the sources so far, and whether Otzaria finished it.
#[tauri::command]
pub fn sources_results() -> Res<(Vec<crate::sources::Checked>, bool)> {
    Ok(crate::sources::results())
}

#[cfg(test)]
mod index_tests {
    use super::*;
    use crate::bookindex::{BookIndex, IndexEntry, IndexPlace};

    fn book(text: &str) -> Book {
        let inp: NewBookIn = serde_json::from_value(serde_json::json!({
            "title": "שם הספר", "author": "המחבר", "kind": "iyun", "size": "17x24",
            "custom_w": null, "custom_h": null, "text": text, "docx": null, "docx_map": null
        }))
        .unwrap();
        build_new_book(&inp, tok_typeset::font::FontManager::default(), None)
    }

    /// The text of the index part, as laid out.
    fn index_text(b: &Book, lay: &crate::layout::Layout) -> Vec<String> {
        let id = b.meta.parts.iter().find(|(_, m)| crate::layout::is_auto_index(m)).map(|(k, _)| k.clone()).unwrap();
        lay.pages
            .iter()
            .enumerate()
            .filter(|(i, _)| lay.page_part[*i] == id)
            .flat_map(|(_, p)| p.frames.iter().filter(|f| f.flow_id != "header").flat_map(|f| f.lines.iter().map(|l| l.text.clone())))
            .collect()
    }

    /// Entries found by their words (with joining letters) and by a place
    /// marked by hand come out in the index part with their page numbers,
    /// and the index itself is not looked in.
    #[test]
    fn an_index_part_lists_entries_with_pages() {
        let body: Vec<String> = (0..120)
            .map(|i| match i {
                3 => "ובשבת מדליקים נרות לכבוד היום.".to_string(),
                80 => "ודין השבת נאמר גם כאן.".to_string(),
                _ => format!("פסקה מספר {i} של הספר עם מילים רבות כדי למלא את העמוד עד סופו ולהמשיך הלאה."),
            })
            .collect();
        let mut b = book(&body.join("\n"));
        let body_sec = b.root.sections.iter().find(|s| b.meta.parts.get(&s.id.to_string()).is_some_and(|m| m.kind == "body")).unwrap();
        let place_par = body_sec.main_flow().unwrap().paragraphs[50].id.to_string();
        let mut sec = SectionNode::new("מפתח", "page");
        let mut pm = PartMeta::for_kind("index");
        pm.auto = true;
        b.meta.parts.insert(sec.id.to_string(), pm);
        sec.main_flow_mut().unwrap().paragraphs.push(ParagraphNode::new(next_index(None, None), "body", "שבת"));
        b.root.sections.push(sec);
        b.meta.index = BookIndex {
            entries: vec![
                IndexEntry { id: "a".into(), term: "שבת".into(), forms: vec!["שבת".into()], ..Default::default() },
                IndexEntry { id: "b".into(), term: "פסקה חמישים".into(), places: vec![IndexPlace { par: place_par, text: "מספר 50".into() }], ..Default::default() },
                IndexEntry { id: "c".into(), term: "אין כזה".into(), forms: vec!["אתרוג".into()], ..Default::default() },
            ],
            ..Default::default()
        };
        b.sync_meta();
        let lay = b.relayout_now();
        let pages_a = lay.index_pages.get("a").cloned().unwrap();
        assert_eq!(pages_a.len(), 2, "two pages with שבת: {pages_a:?}");
        assert!(pages_a[0] < pages_a[1]);
        assert_eq!(lay.index_pages.get("b").map(Vec::len), Some(1));
        assert!(lay.index_pages.get("c").unwrap().is_empty());
        let text = index_text(&b, &lay);
        println!("{text:#?}");
        assert!(text.iter().any(|l| l.contains("מפתח עניינים")));
        let want = format!("שבת \u{2013} {}, {}", lay.labels[pages_a[0]], lay.labels[pages_a[1]]);
        assert!(text.iter().any(|l| *l == want), "the entry line {want}");
        assert!(text.iter().any(|l| l.starts_with("פסקה חמישים \u{2013} ")));
        assert!(!text.iter().any(|l| l.contains("אין כזה")), "an entry not found is left out");
        assert!(lay.stable);
    }

    /// The sources in brackets become an index of sources, by the order of
    /// the books and the places in them.
    #[test]
    fn an_index_of_sources_from_the_text() {
        let text = "וכתיב \"בראשית ברא אלהים\" (בראשית א, א) ועוד.\nכדאיתא בגמרא (שבת כא ע\"ב) ובמשנה.\nועיין (שמות ג, ב; שם ד, ה).\nושוב (בראשית א, א) כנ\"ל.";
        let mut b = book(text);
        let refs = crate::sources::find(&b.root);
        assert_eq!(refs.len(), 5);
        assert_eq!(refs[0].quote, "בראשית ברא אלהים");
        assert_eq!(refs[3].book, "שמות");
        let entries = crate::sources::index_entries(&refs);
        b.edit("t", |root, meta| {
            meta.index.entries = entries;
            let mut sec = SectionNode::new("מפתח מקורות", "page");
            let mut pm = PartMeta::for_kind("index");
            pm.auto = true;
            pm.index_list = crate::bookindex::SOURCES.into();
            meta.parts.insert(sec.id.to_string(), pm);
            sec.main_flow_mut().unwrap().paragraphs.push(ParagraphNode::new(next_index(None, None), "body", ""));
            root.sections.push(sec);
        });
        let lay = b.relayout_now();
        let text = index_text(&b, &lay);
        println!("{text:#?}");
        let pos = |s: &str| text.iter().position(|l| l.starts_with(s)).unwrap_or_else(|| panic!("no line {s}"));
        assert!(text[0].contains("מפתח מקורות"));
        assert!(pos("בראשית") < pos("שמות") && pos("שמות") < pos("שבת"));
        assert!(text.iter().any(|l| l.starts_with("ג, ב \u{2013} ")));
        assert!(text.iter().any(|l| l.starts_with("ד, ה \u{2013} ")));
        assert!(text.iter().any(|l| l.starts_with("כא ע״ב \u{2013} ")));
        // The books in their own style: bold, in the headings' font.
        let lines = crate::bookindex::lines(&b.meta.index, crate::bookindex::SOURCES, &HashMap::from([("src:בראשית:א, א".to_string(), vec![0])]), &["1".to_string()]);
        assert!(lines.contains(&(crate::bookindex::BOOK_STYLE, "בראשית".to_string())), "{lines:?}");
        let st = b.root.paragraph_styles.iter().find(|s| s.id == crate::bookindex::BOOK_STYLE).unwrap();
        assert_eq!((st.font_weight, st.font_family.as_str()), (700, b.meta.design.head_font.as_str()));
        b.meta.design.index_book_bold = false;
        b.meta.design.index_book_font = "David".into();
        b.sync_meta();
        let st = b.root.paragraph_styles.iter().find(|s| s.id == crate::bookindex::BOOK_STYLE).unwrap();
        assert_eq!((st.font_weight, st.font_family.as_str()), (400, "David"));
    }
}
