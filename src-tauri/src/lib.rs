//! Tauri shell around the TypesetOK engine (spec 15.1: the engine is linked
//! as a Rust library, with no IPC server).

mod svg;

use std::sync::Mutex;

use serde::Serialize;
use tauri::State;
use tok_core::model::DocumentRoot;
use tok_typeset::engine::{TypesettingEngine, TypesettingEngineConfig};
use tok_typeset::geometry::PageLayoutBox;

/// The open book and its latest layout.
struct Book {
    title: String,
    engine: TypesettingEngine,
    pages: Vec<PageLayoutBox>,
    glyphs: svg::GlyphCache,
}

#[derive(Default)]
struct AppState(Mutex<Option<Book>>);

#[derive(Serialize)]
struct PageInfo {
    index: usize,
    /// Printed page number (gematria or digits, per the section).
    label: String,
    width_pt: f32,
    height_pt: f32,
    is_blank: bool,
}

#[derive(Serialize)]
struct DiagnosticInfo {
    page_index: usize,
    code: String,
    severity: String,
    message: String,
}

#[derive(Serialize)]
struct BookInfo {
    title: String,
    pages: Vec<PageInfo>,
    diagnostics: Vec<DiagnosticInfo>,
}

fn book_info(book: &Book) -> BookInfo {
    BookInfo {
        title: book.title.clone(),
        pages: book
            .pages
            .iter()
            .map(|p| PageInfo {
                index: p.page_index,
                label: p.page_number_gematria.clone(),
                width_pt: p.dimensions.width,
                height_pt: p.dimensions.height,
                is_blank: p.is_blank,
            })
            .collect(),
        diagnostics: book
            .pages
            .iter()
            .flat_map(|p| {
                p.diagnostics.iter().map(move |d| DiagnosticInfo {
                    page_index: p.page_index,
                    code: d.code.clone(),
                    severity: format!("{:?}", d.severity),
                    message: d.message.clone(),
                })
            })
            .collect(),
    }
}

/// Opens a built-in sample text so the shell has something to show until
/// opening real books is wired up.
#[tauri::command]
fn open_sample(state: State<'_, AppState>) -> Result<BookInfo, String> {
    let doc: DocumentRoot = tok_typeset::fixtures::create_realistic_prose_document(3);
    let engine = TypesettingEngine::new(TypesettingEngineConfig::default());
    let pages = engine.typeset_document(&doc);
    let book = Book {
        title: doc.metadata.title.clone(),
        engine,
        pages,
        glyphs: svg::GlyphCache::default(),
    };
    let info = book_info(&book);
    *state.0.lock().map_err(|e| e.to_string())? = Some(book);
    Ok(info)
}

/// Returns one page as SVG, drawn from glyph outlines.
#[tauri::command]
fn page_svg(index: usize, state: State<'_, AppState>) -> Result<String, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    let book = guard.as_mut().ok_or("אין ספר פתוח")?;
    let page = book.pages.get(index).ok_or("אין עמוד כזה")?;
    Ok(svg::page_svg(page, &book.engine.font_manager, &mut book.glyphs))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![open_sample, page_svg])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
