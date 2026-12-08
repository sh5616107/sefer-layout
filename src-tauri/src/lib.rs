//! Tauri shell around the TypesetOK engine (spec 15.1: the engine is linked
//! as a Rust library, with no IPC server).

mod book;
mod bookindex;
mod cmds;
mod design;
mod divider;
mod docx;
mod export;
mod files;
mod fonts;
mod layout;
mod library;
mod libpack;
mod meta;
mod notebox;
mod pagetpl;
mod proof;
mod sources;
mod svg;
mod table;

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

use book::Book;

/// The engine revision this build links (shown in "about" and stored in books).
pub const ENGINE_VERSION: &str = "0.36.1";

pub struct Inner {
    pub book: Mutex<Option<Book>>,
    pub lock: Mutex<Option<std::fs::File>>,
    pub settings: Mutex<files::Settings>,
    pub catalog: Mutex<Vec<fonts::FontEntry>>,
    pub data_dir: PathBuf,
    pub glyphs: Mutex<svg::GlyphCache>,
    pub layout_running: AtomicBool,
    /// No layout starts before this moment: the user is still typing.
    pub quiet_until: Mutex<Option<std::time::Instant>>,
}

pub struct AppState(pub Arc<Inner>);

/// Locks that outlive a panic. A panic while a lock is held (a bug in the
/// engine, say) poisons the lock, and from then on `lock().unwrap()` fails
/// for good: the book could no longer be saved until the app restarts. The
/// data under the lock is still whole enough to save, so take it anyway.
pub trait LockExt<T> {
    fn lk(&self) -> MutexGuard<'_, T>;
}

impl<T> LockExt<T> for Mutex<T> {
    fn lk(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Until 0.0.1 the app was called "typeset-ui" and kept its settings, recent
/// books and font list under another folder. Copy them over once.
fn migrate_old_data(dir: &std::path::Path) {
    let Some(old) = dir.parent().map(|p| p.join("local.typeset-ui.app")) else { return };
    if dir.exists() || !old.is_dir() {
        return;
    }
    let _ = std::fs::create_dir_all(dir);
    for name in ["settings.json", "fonts.json"] {
        let _ = std::fs::copy(old.join(name), dir.join(name));
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let handler: fn(tauri::ipc::Invoke) -> bool = tauri::generate_handler![
        cmds::app_init,
        cmds::typing,
        cmds::save_settings,
        cmds::new_book,
        cmds::open_book,
        cmds::save_book,
        cmds::save_copy,
        cmds::close_book,
        cmds::forget_recent,
        cmds::structure,
        cmds::layout_info,
        cmds::page_svg,
        cmds::insert_image,
        cmds::page_tpl_catalog,
        cmds::page_tpl_new,
        cmds::set_page_tpl,
        cmds::page_tpl_preview,
        cmds::set_image,
        cmds::set_note_image,
        cmds::set_note_table,
        cmds::image_data,
        cmds::part_paragraphs,
        cmds::replace_paragraphs,
        cmds::set_paragraph_style,
        cmds::add_part,
        cmds::delete_part,
        cmds::move_part,
        cmds::update_part,
        cmds::get_design,
        cmds::set_design,
        cmds::add_head_style,
        cmds::set_head_level,
        cmds::remove_head_style,
        cmds::add_text_style,
        cmds::remove_text_style,
        cmds::apply_template,
        cmds::set_cover,
        cmds::list_fonts,
        cmds::undo,
        cmds::redo,
        cmds::mark_step,
        cmds::set_book_info,
        cmds::waive,
        cmds::unwaive,
        cmds::find_text,
        cmds::replace_text,
        cmds::template_preview,
        cmds::dismiss_notice,
        cmds::reveal,
        cmds::docx_preview,
        cmds::pick_file,
        cmds::pick_files,
        cmds::insert_docx,
        cmds::add_part_docx,
        cmds::move_heading,
        cmds::wizard_preview,
        cmds::locate,
        cmds::fix_line,
        cmds::fix_all,
        cmds::stop_fix_all,
        cmds::caret_box,
        cmds::hit_text,
        cmds::set_page_break,
        cmds::set_head_col_end,
        cmds::set_toc_entry,
        cmds::set_index,
        cmds::add_index_mark,
        cmds::index_info,
        cmds::find_sources,
        cmds::build_sources_index,
        cmds::guess_source,
        cmds::add_source,
        cmds::remove_source,
        cmds::check_sources,
        cmds::sources_results,
        cmds::set_paragraphs_numbered,
        cmds::set_toc_ornament,
        cmds::set_divider_image,
        cmds::set_toc_style,
        library::library_scan,
        library::library_pick_dir,
        library::library_use,
        libpack::libpack_status,
        libpack::libpack_download,
        libpack::libpack_import,
        cmds::set_chapter_end_ornament,
        cmds::set_chapter_ornament,
        cmds::set_note_sep_ornament,
        cmds::set_footnote_stream,
        cmds::set_header_leader_ornament,
        cmds::delete_empty_paragraphs,
        cmds::pages_content,
        cmds::delete_paragraphs,
        cmds::fit_paragraph,
        cmds::reset_paragraph_fit,
        cmds::paragraph_fits,
        cmds::fix_columns,
        cmds::part_footnotes,
        cmds::add_footnote,
        cmds::set_footnote,
        export::export_preflight,
        export::pick_save_path,
        export::export_pdf,
        export::open_path,
        export::open_folder,
        proof::proof_run,
        proof::proof_fix,
        proof::proof_ignore,
    ];
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            use tauri::Manager;
            let dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("typeset-ui"));
            migrate_old_data(&dir);
            let _ = std::fs::create_dir_all(&dir);
            let settings = files::load_settings(&dir);
            let cached: Vec<fonts::FontEntry> = std::fs::read_to_string(dir.join("fonts.json"))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            let inner = Arc::new(Inner {
                book: Mutex::new(None),
                lock: Mutex::new(None),
                settings: Mutex::new(settings),
                catalog: Mutex::new(cached.clone()),
                data_dir: dir.clone(),
                glyphs: Mutex::new(svg::GlyphCache::default()),
                layout_running: AtomicBool::new(false),
                quiet_until: Mutex::new(None),
            });
            // Scan installed fonts in the background; the list is cached.
            let bg = inner.clone();
            std::thread::spawn(move || {
                let list = fonts::scan(&cached);
                if let Ok(j) = serde_json::to_string(&list) {
                    let _ = std::fs::write(bg.data_dir.join("fonts.json"), j);
                }
                *bg.catalog.lk() = list;
            });
            app.manage(AppState(inner));
            Ok(())
        })
        .invoke_handler(move |invoke: tauri::ipc::Invoke| {
            // A panic in a command (a bug in the engine, say) would take the
            // whole program down with the user's unsaved work. Catch it, and
            // answer the call with an error instead, so the interface goes on
            // and the book can still be saved.
            let resolver = invoke.resolver.clone();
            match std::panic::catch_unwind(AssertUnwindSafe(|| handler(invoke))) {
                Ok(handled) => handled,
                Err(_) => {
                    resolver.reject("הפעולה נעצרה בגלל תקלה פנימית. אפשר להמשיך לעבוד ולשמור את הספר.");
                    true
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// Developer aid: opens a book and lists what the layout found.
pub fn debug_docx(path: &std::path::Path) -> Result<Vec<String>, String> {
    let imp = docx::import(path, None)?;
    let mut out = vec![format!("chapters={} footnotes={} words={}", imp.chapters.len(), imp.footnotes, imp.words)];
    for r in &imp.report {
        out.push(format!("{}: {}", r.kind, r.text));
    }
    let with_notes: usize = imp.chapters.iter().flat_map(|c| c.paras.iter()).filter(|p| !p.notes.is_empty()).count();
    out.push(format!("paragraphs with notes: {with_notes}"));
    let inp: cmds::NewBookIn = serde_json::from_value(serde_json::json!({
        "title": "בדיקה", "author": "", "kind": "iyun", "size": "17x24",
        "custom_w": null, "custom_h": null, "text": null, "docx": null, "docx_map": null
    }))
    .map_err(|e| e.to_string())?;
    let mut book = cmds::build_new_book(&inp, tok_typeset::font::FontManager::default(), Some(imp));
    let lay = book.relayout_now();
    let notes: usize = book.root.sections.iter().flat_map(|s| s.flows.iter()).filter(|f| f.flow_type == tok_core::model::FlowType::Footnote).map(|f| f.paragraphs.len()).sum();
    let pages_with = lay.pages.iter().filter(|p| p.frames.iter().any(|f| f.flow_id == "notes")).count();
    out.push(format!("book: footnote paragraphs={notes} numbered={} pages={} pages_with_notes={pages_with}", lay.fn_numbers.len(), lay.pages.len()));
    Ok(out)
}

pub fn debug_diags(path: &std::path::Path) -> Result<Vec<String>, String> {
    let catalog: Vec<fonts::FontEntry> = std::env::var("APPDATA")
        .ok()
        .and_then(|a| std::fs::read_to_string(format!("{a}/local.typeset-ui.app/fonts.json")).ok())
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default();
    let opened = files::open_path(path, &catalog)?;
    let mut b = opened.book;
    if std::env::var("DIAG_FN").is_ok() {
        // Footnotes on a spread of paragraphs, to check placement.
        let part = b.root.sections.iter().position(|s| b.meta.parts.get(&s.id.to_string()).is_some_and(|m| m.kind == "body")).unwrap();
        let sec = &mut b.root.sections[part];
        let mut notes: Vec<tok_core::model::ParagraphNode> = Vec::new();
        let mut prev = None;
        let flow = sec.main_flow_mut().unwrap();
        for (i, p) in flow.paragraphs.iter_mut().enumerate() {
            if i % 2 == 1 || p.text.chars().count() < 40 || p.style_id != "body" { continue; }
            let idx = crate::book::next_index(prev.as_ref(), None);
            prev = Some(idx.clone());
            let note = tok_core::model::ParagraphNode::new(idx, "note", "הערה לדוגמה שמסבירה את המקור, וכוללת מספר מילים כדי שתתפוס שורה או שתיים בתחתית העמוד.");
            let mut chars: Vec<char> = p.text.chars().collect();
            let at = 25.min(chars.len());
            chars.insert(at, layout::FN_MARK);
            p.text = chars.into_iter().collect();
            p.spans = vec![tok_core::spans::TextSpan::new(at, at + 1, tok_core::styles::CharacterFormat { character_style_id: Some(format!("fn:{}", note.id)), ..Default::default() })];
            notes.push(note);
        }
        let mut fl = tok_core::model::Flow::new(tok_core::model::FlowId::new("notes"), tok_core::model::FlowType::Footnote);
        fl.paragraphs = notes;
        sec.flows.push(fl);
        b.sync_meta();
    }
    if let Ok(o) = std::env::var("DIAG_OPENING") {
        b.meta.design.opening = o;
        b.meta.design.last_line_center = true;
        b.meta.design.opening_scope = "all".into();
        b.meta.design.opening_size = std::env::var("DIAG_SIZE").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
        b.meta.design.dropcap_lines = std::env::var("DIAG_LINES").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
        b.sync_meta();
    }
    let lay = b.relayout_now();
    let mut out = vec![format!("pages={} ms={} stable={}", lay.pages.len(), lay.total_ms, lay.stable)];
    for d in &lay.diags {
        out.push(format!("p{} {} [{}] {} | {}", d.page + 1, d.code, d.severity, d.title, d.message));
    }
    for p in lay.pages.iter().filter(|p| matches!(p.page_index, 2 | 4 | 5)) {
        for f in &p.frames {
            for l in &f.lines {
                let (a, b2) = l.horizontal_extent();
                if b2 > f.rect.width + 1.0 || a < -1.0 {
                    out.push(format!("  page {} frame {} w={:.1} x={:.1} ext=({:.1},{:.1}) line_w={:.1} xoff={:.1} text={}", p.page_index + 1, f.frame_id, f.rect.width, f.rect.x, a, b2, l.width, l.x_offset, l.text));
                }
            }
        }
    }
    {
        // Word-space statistics: gap between neighbouring glyph boxes wider than 0.12em.
        let mut buckets = [0usize; 8];
        let (mut total, mut worst) = (0usize, (0.0f32, 0usize, String::new()));
        for p in &lay.pages {
            for f in &p.frames {
                if f.flow_id == "header" { continue; }
                for l in &f.lines {
                    let gaps: Vec<f32> = l.glyphs.iter().filter(|g| g.character.is_some_and(|c| c == ' ')).map(|g| g.width / g.height.max(1.0)).collect();
                    if gaps.len() < 3 { continue; }
                    let avg = gaps.iter().sum::<f32>() / gaps.len() as f32;
                    total += 1;
                    let b = ((avg / 0.1) as usize).min(7);
                    buckets[b] += 1;
                    if avg > worst.0 { worst = (avg, p.page_index + 1, l.text.chars().take(40).collect()); }
                }
            }
        }
        out.push(format!("avg word space (em) histogram per 0.1em from 0: {:?} of {} lines; worst {:.2}em p{} {}", buckets, total, worst.0, worst.1, worst.2));
    }
    for p in &lay.pages {
        for f in &p.frames {
            if f.flow_id == "header" { continue; }
            for l in &f.lines {
                let sp: Vec<f32> = l.glyphs.iter().filter(|g| g.character == Some(' ')).map(|g| g.width / g.height.max(1.0)).collect();
                let mx = sp.iter().cloned().fold(0.0f32, f32::max);
                if mx > 0.7 {
                    out.push(format!("WIDE p{} max={:.2}em n={} fw={:.0} lw={:.0} | {}", p.page_index + 1, mx, sp.len(), f.rect.width, l.width, l.text));
                }
            }
        }
    }
    if std::env::var("DIAG_OPENING").is_ok() {
        let mut doc = tok_core::model::DocumentRoot::new("t");
        doc.paragraph_styles = b.root.paragraph_styles.clone();
        doc.metadata.document_settings = b.root.metadata.document_settings.clone();
        let sec = &mut doc.sections[0];
        let flow = sec.main_flow_mut().unwrap();
        flow.paragraphs.clear();
        let txt = "והתוס' (ד\"ה לקט) הק' על רש\"י דהברייתא דלקט מכולן לא איירי על מנחות, דהא קתני בה אם חמץ הוא ענוש כרת, והא אמרינן (מנחות נב ב) כל המנחות באות מצה, וע\"כ דאיירי בחביצא של פת שנתבשלה, אך על כל פנים הדבר צריך עיון גדול ואין לנו אלא לדון בדברי רבותינו ז\"ל כפי הנראה לעניות דעתנו";
        flow.add_paragraph(tok_core::model::ParagraphNode::new(tok_core::id::FractionalIndex::initial(), "opening", txt));
        for (label, pages) in [("typeset_document", b.engine.typeset_document(&doc))] {
            for p in &pages {
                for f in &p.frames {
                    for l in f.lines.iter().take(5) {
                        let hs: Vec<String> = l.glyphs.iter().take(4).map(|g| format!("{:.1}@{:.0}/{:.1}", g.height, g.x, g.width)).collect();
                        out.push(format!("DC[{label}] fw={:.0} drop={} off={:.0} w={:.0} | {} | {}", f.rect.width, l.is_drop_cap, l.x_offset, l.width, l.text, hs.join(" ")));
                    }
                }
            }
        }
    }
    if std::env::var("DIAG_OPENING").is_ok() {
        let mut shown = 0;
        for p in &lay.pages {
            for f in &p.frames {
                for (i, l) in f.lines.iter().enumerate() {
                    if l.is_drop_cap && shown < 3 {
                        shown += 1;
                        for k in i..(i + 3).min(f.lines.len()) {
                            let l2 = &f.lines[k];
                            let hs: Vec<String> = l2.glyphs.iter().take(5).map(|g| format!("{:.0}@{:.0}/{:.0}", g.height, g.x, g.width)).collect();
                            out.push(format!("DCP p{} frame={} fw={:.0} y={:.0} base={:.0} drop={} off={:.0} lw={:.0} | {} | {}", p.page_index + 1, f.frame_id, f.rect.width, f.rect.y, l2.baseline_y, l2.is_drop_cap, l2.x_offset, l2.width, l2.text, hs.join(" ")));
                        }
                    }
                }
            }
        }
    }
    {
        // 1. lines that are not the last of their paragraph and do not reach the edge.
        // 2. paragraphs cut so that fewer than N lines stay in the first column.
        let root_ref = &b.root;
        let n_win: usize = std::env::var("DIAG_LINES").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
        let mut short = 0usize;
        let mut worst_short: Vec<(f32, String)> = Vec::new();
        let mut chunks: std::collections::HashMap<String, Vec<usize>> = Default::default();
        for p in &lay.pages {
            for f in &p.frames {
                if f.flow_id == "header" { continue; }
                let mut i = 0;
                while i < f.lines.len() {
                    let pid = f.lines[i].paragraph_id;
                    let mut j = i;
                    while j < f.lines.len() && f.lines[j].paragraph_id == pid { j += 1; }
                    if let Some(id) = pid { chunks.entry(id.to_string()).or_default().push(j - i); }
                    for k in i..j {
                        let last = k + 1 == j && f.lines.get(k + 1).map_or(true, |nx| nx.paragraph_id != pid);
                        let _ = last;
                        if k + 1 == j { continue; }
                        let (a, b) = f.lines[k].horizontal_extent();
                        let second = k == i + 1 && std::env::var("DIAG_OPENING").is_ok();
                        let first_of_par = k == i;
                        let _ = first_of_par;
                        let want = if second { f.rect.width - 120.0 } else { f.rect.width - 0.8 };
                        if b - a < want - (if second { 0.0 } else { 0.0 }) && !(second && b - a > f.rect.width - 120.0) {
                            short += 1;
                            if worst_short.len() < 5 {
                                let sty = pid.and_then(|id| root_ref.sections.iter().flat_map(|x| x.flows.iter()).flat_map(|fl| fl.paragraphs.iter()).find(|pp| pp.id == id)).map(|pp| pp.style_id.clone()).unwrap_or_default();
                                worst_short.push((f.rect.width - (b - a), format!("{} | style={} | next={}", f.lines[k].text.chars().take(30).collect::<String>(), sty, f.lines[k + 1].text.chars().take(20).collect::<String>())));
                            }
                        }
                    }
                    i = j;
                }
            }
        }
        let split = chunks.values().filter(|c| c.len() > 1 && c[0] < n_win).count();
        out.push(format!("FLUSH short_inner_lines={short} window_split_paragraphs={split} examples={:?}", worst_short));
    }
    if std::env::var("DIAG_FN").is_ok() {
        let firsts: std::collections::HashMap<String, usize> = {
            let mut m = std::collections::HashMap::new();
            for p in &lay.pages { for f in &p.frames { for l in &f.lines { if let Some(id) = l.paragraph_id { m.entry(id.to_string()).or_insert(p.page_index); } } } }
            m
        };
        let mut lasts: std::collections::HashMap<String, usize> = Default::default();
        for p in &lay.pages { for f in p.frames.iter().filter(|f| f.flow_id != "notes") { for l in &f.lines { if let Some(id) = l.paragraph_id { lasts.insert(id.to_string(), p.page_index); } } } }
        let sec = b.root.sections.iter().find(|s| b.meta.parts.get(&s.id.to_string()).is_some_and(|m| m.kind == "body")).unwrap();
        let (mut ok, mut bad) = (0, 0);
        for p in &sec.main_flow().unwrap().paragraphs {
            for sp in &p.spans {
                if let Some(id) = sp.format.character_style_id.as_deref().and_then(|c| c.strip_prefix("fn:")) {
                    let np = firsts.get(id).copied();
                    let a = firsts.get(&p.id.to_string()).copied();
                    let z = lasts.get(&p.id.to_string()).copied();
                    match (np, a, z) { (Some(n), Some(a), Some(z)) if n >= a && n <= z + 0 => ok += 1, _ => { bad += 1; if bad < 4 { out.push(format!("FN? note page {:?} paragraph pages {:?}..{:?}", np, a, z)); } } }
                }
            }
        }
        let with_notes = lay.pages.iter().filter(|p| p.frames.iter().any(|f| f.flow_id == "notes")).count();
        out.push(format!("FN placement ok={ok} bad={bad} pages_with_notes={with_notes} of {} numbers={}", lay.pages.len(), lay.fn_numbers.len()));
    }
    if let Ok(dir) = std::env::var("DIAG_OUT") {
        let mut cache = svg::GlyphCache::default();
        for i in [0usize, 2, 3, 6] {
            if let Some(p) = lay.pages.get(i) {
                let svg = svg::page_svg(p, &b.engine.font_manager, &mut cache, &b.pkg.assets);
                let _ = std::fs::write(format!("{dir}/page{}.svg", i + 1), svg);
            }
        }
        let o = tok_pdf::PdfExportOptions { bleed_pt: 8.5, draw_page_numbers: false, ..Default::default() };
        match tok_pdf::PdfPrePressEngine::export_pdf_with_fonts(&lay.pages, &o, &b.engine.font_manager) {
            Ok(bytes) => {
                out.push(format!("pdf ok: {} bytes", bytes.len()));
                let _ = std::fs::write(format!("{dir}/out.pdf"), bytes);
            }
            Err(e) => out.push(format!("pdf error: {e}")),
        }
    }
    Ok(out)
}

/// Times the layout and a column fix on a book (for `examples/bench.rs`).
pub fn debug_bench(path: &std::path::Path) -> Result<Vec<String>, String> {
    let catalog: Vec<fonts::FontEntry> = std::env::var("APPDATA")
        .ok()
        .and_then(|a| std::fs::read_to_string(format!("{a}/local.typeset-ui.app/fonts.json")).ok())
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default();
    let b = files::open_path(path, &catalog)?.book;
    Ok(layout::debug_timing(&b.root, &b.meta, &b.engine))
}

/// Lays out every ready-made page (each kind in its own look, and the first
/// kind in every look) and writes them as one PDF, to check them by eye.
pub fn debug_page_templates(out: &std::path::Path, size: &str) -> Result<usize, String> {
    let inp: cmds::NewBookIn = serde_json::from_value(serde_json::json!({
        "title": "בדיקה", "author": "", "kind": "iyun", "size": size,
        "custom_w": null, "custom_h": null, "text": "טקסט", "docx": null, "docx_map": null
    }))
    .map_err(|e| e.to_string())?;
    let mut b = cmds::build_new_book(&inp, tok_typeset::font::FontManager::default(), None);
    let mut tpls: Vec<pagetpl::PageTpl> = pagetpl::KINDS.iter().map(|k| pagetpl::PageTpl::new(k.id)).collect();
    for (look, _) in pagetpl::LOOKS {
        let mut t = pagetpl::PageTpl::new("ilui");
        t.look = look.to_string();
        tpls.push(t);
    }
    b.root.sections.clear();
    b.meta.parts.clear();
    for t in tpls {
        let sec = tok_core::model::SectionNode::new("דף", "page");
        let mut pm = meta::PartMeta::for_kind("dedication");
        pm.page = Some(t);
        b.meta.parts.insert(sec.id.to_string(), pm);
        b.root.sections.push(sec);
    }
    b.sync_meta();
    let lay = b.relayout_now();
    let o = tok_pdf::PdfExportOptions {
        draw_page_numbers: false,
        ornament_assets: lay
            .pages
            .iter()
            .flat_map(|p| p.ornaments.iter())
            .filter_map(|o| o.asset_path.clone())
            .filter_map(|a| pagetpl::svg_for_book(&a, &b.pkg.assets).map(|s| (a, s)))
            .collect(),
        ..Default::default()
    };
    let bytes = tok_pdf::PdfPrePressEngine::export_pdf_with_fonts(&lay.pages, &o, &b.engine.font_manager).map_err(|e| e.to_string())?;
    std::fs::write(out, bytes).map_err(|e| e.to_string())?;
    let mut cache = svg::GlyphCache::default();
    if std::env::var("TPL_DUMP").is_ok() {
        for (i, p) in lay.pages.iter().enumerate() {
            for f in &p.frames {
                for l in &f.lines {
                    let fam = l.glyphs.first().and_then(|g| l.font_of(g)).unwrap_or("").to_string();
                    if fam.contains("Rashi") {
                        let minx = l.glyphs.iter().map(|g| g.x).fold(f32::MAX, f32::min);
                        let maxx = l.glyphs.iter().map(|g| g.x + g.width).fold(f32::MIN, f32::max);
                        println!("p{i} frame x={:.1} w={:.1} line w={:.1} glyphs {:.1}..{:.1} n={} fam={fam}", f.rect.x, f.rect.width, l.width, minx, maxx, l.glyphs.len());
                    }
                }
            }
        }
    }
    let mut html = String::from("<!doctype html><meta charset=utf-8><body style='background:#888;display:flex;flex-wrap:wrap;gap:12px'>");
    for (i, p) in lay.pages.iter().enumerate() {
        let name = format!("p{i}.svg");
        let _ = std::fs::write(out.with_file_name(&name), svg::page_svg(p, &b.engine.font_manager, &mut cache, &std::collections::HashMap::new()));
        html.push_str(&format!("<img src='{name}' style='width:420px;background:#fff'>"));
    }
    let _ = std::fs::write(out.with_extension("html"), html);
    Ok(lay.pages.len())
}

#[cfg(test)]
mod lock_tests {
    use super::LockExt;
    use std::sync::{Arc, Mutex};

    #[test]
    fn a_lock_held_through_a_panic_still_opens() {
        let m = Arc::new(Mutex::new(5));
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = m2.lock().unwrap();
            panic!("engine bug");
        })
        .join();
        assert!(m.is_poisoned());
        *m.lk() += 1;
        assert_eq!(*m.lk(), 6);
    }
}
