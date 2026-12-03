//! Export to PDF (spec 10). The print PDF is PDF/X-1a and is refused while
//! blocking errors are unresolved; the proof PDF is always allowed.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::State;
use tok_pdf::{PdfExportOptions, PdfPrePressEngine, PdfXStandard, PreflightEngine, PreflightReport, PreflightStatus};

use crate::design::mm_to_pt;
use crate::AppState;

#[derive(Deserialize, Clone)]
pub struct ExportOpts {
    /// "print" | "proof"
    pub kind: String,
    pub bleed_mm: f32,
    pub crop_marks: bool,
    pub color: String,
    pub path: Option<String>,
}

#[derive(Serialize)]
pub struct Preflight {
    report: PreflightReport,
    blocking: usize,
    waivers_active: usize,
    book_waivers: usize,
    default_path: String,
}

fn default_path(b: &crate::book::Book, kind: &str) -> PathBuf {
    let dir = b
        .path
        .as_ref()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::env::temp_dir());
    let name = format!("{} - {}.pdf", sanitize(&b.root.metadata.title), if kind == "print" { "דפוס" } else { "הגהה" });
    dir.join(name)
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect::<String>().trim().to_string()
}

fn options(b: &crate::book::Book, o: &ExportOpts, pages: &[tok_typeset::geometry::PageLayoutBox]) -> PdfExportOptions {
    let print = o.kind == "print";
    let c = b.pkg.manifest.created_at.clone();
    PdfExportOptions {
        standard: PdfXStandard::PdfX1a2001,
        title: b.root.metadata.title.clone(),
        author: b.root.metadata.author.clone(),
        bleed_pt: if print { mm_to_pt(o.bleed_mm) } else { 0.0 },
        draw_crop_marks: print && o.crop_marks,
        draw_page_numbers: false,
        creation_date: Some(c.clone()),
        mod_date: Some(c),
        image_assets: b.pkg.image_assets().into_iter().map(|(k, v)| (k.to_string(), v.to_vec())).collect(),
        // The frames and ornaments of ready-made pages, drawn for their size.
        ornament_assets: pages
            .iter()
            .flat_map(|p| p.ornaments.iter())
            .filter_map(|o| o.asset_path.as_ref())
            .filter_map(|a| crate::pagetpl::svg_for_book(a, &b.pkg.assets).map(|s| (a.clone(), s)))
            .collect(),
        ..Default::default()
    }
}

/// A proof PDF has no bleed by design, so the engine's "bleed under 3 mm"
/// warning does not apply to it. Only a broken page size still counts.
fn proof_geometry(report: &mut PreflightReport) {
    if let Some(g) = report.checks.iter_mut().find(|c| c.id == "geometry") {
        if g.status == PreflightStatus::Warning {
            g.status = PreflightStatus::Pass;
            g.summary = "גודל העמוד תקין (להגהה אין צורך בגלישה)".to_string();
            g.details.clear();
        }
    }
    report.overall_status = report.checks.iter().map(|c| c.status).max().unwrap_or(PreflightStatus::Pass);
}

#[tauri::command]
pub async fn export_preflight(opts: ExportOpts, st: State<'_, AppState>) -> Result<Preflight, String> {
    let mut g = st.0.book.lock().map_err(|e| e.to_string())?;
    let b = g.as_mut().ok_or("אין ספר פתוח")?;
    let lay = b.layout.clone().ok_or("העימוד עדיין לא מוכן")?;
    let mut report = PreflightEngine::evaluate(&b.root, &lay.pages, &b.engine.font_manager, &options(b, &opts, &lay.pages));
    if opts.kind != "print" {
        proof_geometry(&mut report);
    }
    let blocking = lay.diags.iter().filter(|d| d.severity == "error" && d.status != "waived").count();
    let waivers_active = lay.diags.iter().filter(|d| d.status == "waived").count();
    let book_waivers = b.meta.waivers.iter().filter(|w| w.scope != "page").count();
    Ok(Preflight { report, blocking, waivers_active, book_waivers, default_path: default_path(b, &opts.kind).to_string_lossy().to_string() })
}

#[tauri::command]
pub async fn pick_save_path(default: String) -> Option<String> {
    let p = PathBuf::from(&default);
    let mut d = rfd::FileDialog::new().set_title("איפה לשמור את ה-PDF?").add_filter("PDF", &["pdf"]);
    if let Some(dir) = p.parent() {
        d = d.set_directory(dir);
    }
    if let Some(n) = p.file_name() {
        d = d.set_file_name(n.to_string_lossy().to_string());
    }
    d.save_file().map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn export_pdf(opts: ExportOpts, st: State<'_, AppState>) -> Result<String, String> {
    let (bytes, path) = {
        let g = st.0.book.lock().map_err(|e| e.to_string())?;
        let b = g.as_ref().ok_or("אין ספר פתוח")?;
        let lay = b.layout.clone().ok_or("העימוד עדיין לא מוכן")?;
        if lay.gen != b.gen {
            return Err("העימוד עדיין מתעדכן. נסה שוב בעוד רגע.".into());
        }
        if opts.kind == "print" {
            let blocking = lay.diags.iter().filter(|d| d.severity == "error" && d.status != "waived").count();
            if blocking > 0 {
                return Err(format!("יש {blocking} שגיאות שלא אושרו. אי אפשר לייצא לדפוס עד שיטופלו, אבל אפשר לייצא PDF להגהה."));
            }
        }
        let path = opts.path.clone().map(PathBuf::from).unwrap_or_else(|| default_path(b, &opts.kind));
        let o = options(b, &opts, &lay.pages);
        let pages = lay.pages.clone();
        let fm = b.engine.font_manager.clone();
        drop(g);
        let bytes = PdfPrePressEngine::export_pdf_with_fonts(&pages, &o, &fm).map_err(|e| format!("הייצוא נכשל: {e}"))?;
        (bytes, path)
    };
    std::fs::write(&path, bytes).map_err(|e| {
        format!("לא ניתן לכתוב את הקובץ. בדרך כלל ה-PDF פתוח בתוכנת קריאה: סגור אותו או שמור בשם אחר. ({e})")
    })?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn open_path(path: String) {
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", &path]).spawn();
}

#[tauri::command]
pub fn open_folder(path: String) {
    // Explorer reads "/select," only when the quotes wrap the path alone. Rust's
    // .arg() quotes the whole argument when the path has spaces, and Explorer
    // then falls back to Documents, so the argument is passed raw.
    let path = path.replace('/', "\\");
    let mut cmd = std::process::Command::new("explorer");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.raw_arg(format!("/select,\"{path}\""));
    }
    #[cfg(not(windows))]
    cmd.arg(format!("/select,{path}"));
    let _ = cmd.spawn();
}
