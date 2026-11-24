//! The ornaments library: a folder of the user's own pictures (scanned
//! frames, flourishes, vignettes) read where it is on the disk. Nothing is
//! copied into the program; a picture goes into a book only when it is used
//! there. Each picture is looked at once (a small thumbnail, and whether it
//! is a frame with an empty middle), and the result is kept in a cache keyed
//! by the file's path, size and time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use crate::AppState;

type Res<T> = Result<T, String>;

const EXTS: &[&str] = &["png", "jpg", "jpeg", "jfif"];
const THUMB: u32 = 180;

/// What the library knows about one picture.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LibItem {
    pub path: String,
    pub name: String,
    /// The subfolder it is in, "" at the top.
    pub folder: String,
    /// "frame" (a border with an empty middle) or "ornament".
    pub kind: String,
    pub w: u32,
    pub h: u32,
    /// The frame's empty middle: left, top, right, bottom, as parts of the
    /// picture's width and height.
    pub opening: Option<[f32; 4]>,
    /// A small JPEG on white, as a `data:` URL (an SVG for the program's own library).
    pub thumb: String,
    /// From the program's own ornaments library (`libpack`), not the user's folder.
    #[serde(default)]
    pub pack: bool,
    /// Its kind there: "divider", "end" or "frame".
    #[serde(default)]
    pub cat: String,
    /// What a frame suits ("הקדשה", "לעילוי נשמת").
    #[serde(default)]
    pub use_for: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Cache(HashMap<String, LibItem>);

fn cache_path(dir: &Path) -> PathBuf {
    dir.join("library-cache.json")
}

fn key(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some(format!("{}|{}|{t}", p.to_string_lossy(), m.len()))
}

fn files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| EXTS.contains(&x.to_ascii_lowercase().as_str()))
                && e.metadata().is_ok_and(|m| m.len() > 0)
            {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// A file name for people: no extension, no "(2019_06_24 13_53_22 UTC)".
fn pretty(p: &Path) -> String {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let re = regex::Regex::new(r"\s*\(\d{4}_\d\d_\d\d \d\d_\d\d_\d\d UTC\)").unwrap();
    re.replace_all(&stem, "").trim().to_string()
}

fn decode(bytes: &[u8]) -> Option<image::DynamicImage> {
    image::load_from_memory(bytes).ok()
}

/// The picture on white, in gray levels (0 black .. 255 white).
fn gray_on_white(img: &image::DynamicImage) -> image::GrayImage {
    let rgba = img.to_rgba8();
    image::GrayImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let p = rgba.get_pixel(x, y).0;
        let a = f32::from(p[3]) / 255.0;
        let l = 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]);
        image::Luma([(l * a + 255.0 * (1.0 - a)).round() as u8])
    })
}

/// Finds the empty middle of a frame: from the center out, on several rows
/// and columns, to the first ink. None when the middle is not empty or the
/// edges have no ink around it.
fn opening(g: &image::GrayImage) -> Option<[f32; 4]> {
    let (w, h) = (g.width() as usize, g.height() as usize);
    if w < 20 || h < 20 {
        return None;
    }
    let ink = |x: usize, y: usize| g.get_pixel(x as u32, y as u32).0[0] < 200;
    // The center must be (almost) empty.
    let (cx0, cx1, cy0, cy1) = (w * 35 / 100, w * 65 / 100, h * 35 / 100, h * 65 / 100);
    let mut n = 0usize;
    for y in cy0..cy1 {
        for x in cx0..cx1 {
            n += usize::from(ink(x, y));
        }
    }
    if n * 100 > (cx1 - cx0) * (cy1 - cy0) * 2 {
        return None;
    }
    let samples = |a: usize, b: usize| (0..9).map(move |i| a + (b - a) * i / 8);
    let (mut l, mut r, mut t, mut bt) = (0usize, w - 1, 0usize, h - 1);
    for y in samples(h * 30 / 100, h * 70 / 100) {
        let left = (0..w / 2).rev().find(|&x| ink(x, y))?;
        let right = (w / 2..w).find(|&x| ink(x, y))?;
        l = l.max(left);
        r = r.min(right);
    }
    for x in samples(w * 30 / 100, w * 70 / 100) {
        let top = (0..h / 2).rev().find(|&y| ink(x, y))?;
        let bottom = (h / 2..h).find(|&y| ink(x, y))?;
        t = t.max(top);
        bt = bt.min(bottom);
    }
    let o = [l as f32 / w as f32, t as f32 / h as f32, r as f32 / w as f32, bt as f32 / h as f32];
    // A frame leaves most of the picture empty in the middle.
    ((o[2] - o[0]) > 0.4 && (o[3] - o[1]) > 0.4).then_some(o)
}

fn look_at(root: &Path, p: &Path) -> Option<LibItem> {
    let bytes = std::fs::read(p).ok()?;
    let img = decode(&bytes)?;
    let (w, h) = (img.width(), img.height());
    let small = img.thumbnail(400, 400);
    let o = opening(&gray_on_white(&small));
    let t = small.thumbnail(THUMB, THUMB);
    let mut flat = image::RgbImage::new(t.width(), t.height());
    for (x, y, px) in t.to_rgba8().enumerate_pixels() {
        let a = u16::from(px.0[3]);
        let c = |v: u8| ((u16::from(v) * a + 255 * (255 - a)) / 255) as u8;
        flat.put_pixel(x, y, image::Rgb([c(px.0[0]), c(px.0[1]), c(px.0[2])]));
    }
    let mut jpg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 80).encode_image(&flat).ok()?;
    let folder = p
        .parent()
        .and_then(|d| d.strip_prefix(root).ok())
        .map(|d| d.to_string_lossy().replace('\\', " / "))
        .unwrap_or_default();
    Some(LibItem {
        path: p.to_string_lossy().to_string(),
        name: pretty(p),
        folder,
        kind: if o.is_some() { "frame" } else { "ornament" }.into(),
        w,
        h,
        opening: o,
        thumb: crate::svg::data_url("t.jpg", &jpg),
        pack: false,
        cat: String::new(),
        use_for: String::new(),
    })
}

#[derive(Serialize)]
pub struct LibScan {
    dir: Option<String>,
    items: Vec<LibItem>,
    /// The program's own library, when it was downloaded.
    pack: Vec<LibItem>,
}

/// Every picture in the library folder (looked at once, then from the cache).
/// Reports "library-progress" { done, total } while it works.
#[tauri::command]
pub async fn library_scan(app: AppHandle, st: State<'_, AppState>) -> Res<LibScan> {
    let data = st.0.data_dir.clone();
    let pack = crate::libpack::items(&data);
    let Some(dir) = st.0.settings.lock().unwrap().ornament_dir.clone() else {
        return Ok(LibScan { dir: None, items: Vec::new(), pack });
    };
    let root = PathBuf::from(&dir);
    if !root.is_dir() {
        // The program's own library still shows; the folder is asked for again.
        return Ok(LibScan { dir: Some(dir), items: Vec::new(), pack });
    }
    let items = tauri::async_runtime::spawn_blocking(move || {
        let mut cache: Cache = std::fs::read(cache_path(&data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let list = files(&root);
        let total = list.len();
        let todo: Vec<(usize, PathBuf, String)> = list
            .iter()
            .enumerate()
            .filter_map(|(i, p)| key(p).map(|k| (i, p.clone(), k)))
            .filter(|(_, _, k)| !cache.0.contains_key(k))
            .collect();
        let done = AtomicUsize::new(total - todo.len());
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
        let found: Vec<(String, LibItem)> = std::thread::scope(|s| {
            let chunks: Vec<&[(usize, PathBuf, String)]> = todo.chunks(todo.len().div_ceil(threads).max(1)).collect();
            let hs: Vec<_> = chunks
                .into_iter()
                .map(|c| {
                    let (root, done, app) = (&root, &done, &app);
                    s.spawn(move || {
                        let mut out = Vec::new();
                        for (_, p, k) in c {
                            if let Some(it) = look_at(root, p) {
                                out.push((k.clone(), it));
                            }
                            let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                            let _ = app.emit("library-progress", serde_json::json!({ "done": d, "total": total }));
                        }
                        out
                    })
                })
                .collect();
            hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        });
        let changed = !found.is_empty();
        cache.0.extend(found);
        // Only what is still in the folder.
        let keys: Vec<String> = list.iter().filter_map(|p| key(p)).collect();
        let before = cache.0.len();
        cache.0.retain(|k, _| keys.contains(k));
        if changed || before != cache.0.len() {
            if let Ok(j) = serde_json::to_vec(&cache) {
                let _ = std::fs::write(cache_path(&data), j);
            }
        }
        let mut items: Vec<LibItem> = keys.iter().filter_map(|k| cache.0.get(k).cloned()).collect();
        items.sort_by(|a, b| a.folder.cmp(&b.folder).then(a.name.cmp(&b.name)));
        items
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(LibScan { dir: Some(dir), items, pack })
}

/// Asks for the library folder and keeps it in the settings.
#[tauri::command]
pub async fn library_pick_dir(st: State<'_, AppState>) -> Res<Option<String>> {
    let cur = st.0.settings.lock().unwrap().ornament_dir.clone();
    let mut d = rfd::FileDialog::new().set_title("תיקיית העיטורים והמסגרות");
    if let Some(c) = cur.as_ref() {
        d = d.set_directory(c);
    }
    let Some(p) = d.pick_folder() else { return Ok(None) };
    let s = p.to_string_lossy().to_string();
    let mut g = st.0.settings.lock().unwrap();
    g.ornament_dir = Some(s.clone());
    crate::files::save_settings(&st.0.data_dir, &g);
    Ok(Some(s))
}

/// A library picture as a book keeps it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LibImg {
    /// Its asset in the book: images/<hash>.png|jpg.
    pub asset: String,
    pub w_px: u32,
    pub h_px: u32,
    /// A frame's empty middle (see `LibItem::opening`).
    pub opening: Option<[f32; 4]>,
    /// The file it came from, for the form to show.
    pub name: String,
    /// A frame from the program's own library: how far in its drawing
    /// reaches, as a part of the frame's short side (it is built for each
    /// page's size, see `libpack::compose`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inset: Option<f32>,
    /// A gate from the program's library: how far its head and its foot
    /// reach in (top, bottom), as parts of the gate's short side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inset_tb: Option<[f32; 2]>,
}

/// Puts a library picture into the open book (once, by its bytes) and says
/// how the book refers to it. A picture the PDF cannot read as it is (an
/// unusual PNG) is saved again as a plain PNG.
#[tauri::command]
pub fn library_use(path: String, st: State<'_, AppState>) -> Res<LibImg> {
    if let Some(id) = path.strip_prefix(crate::libpack::PREFIX) {
        let mut g = st.0.book.lock().map_err(|e| e.to_string())?;
        let b = g.as_mut().ok_or("אין ספר פתוח")?;
        if b.readonly {
            return Err("הספר פתוח לקריאה בלבד.".into());
        }
        return crate::libpack::take(&st.0.data_dir, id, &mut b.pkg);
    }
    let mut bytes = std::fs::read(&path).map_err(|e| format!("לא ניתן לקרוא את הקובץ ({e})"))?;
    let img = decode(&bytes).ok_or("התמונה לא נקראת. שמור אותה מחדש כ-PNG או JPEG.")?;
    let o = opening(&gray_on_white(&img.thumbnail(400, 400)));
    if tok_pdf::decode_image(&bytes).is_err() {
        let mut png = Vec::new();
        img.to_rgba8()
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        bytes = png;
    }
    let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "png" } else { "jpg" };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for c in &bytes {
        hash ^= u64::from(*c);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let asset = format!("images/{hash:016x}.{ext}");
    let mut g = st.0.book.lock().map_err(|e| e.to_string())?;
    let b = g.as_mut().ok_or("אין ספר פתוח")?;
    if b.readonly {
        return Err("הספר פתוח לקריאה בלבד.".into());
    }
    if !b.pkg.assets.contains_key(&asset) {
        b.pkg.add_image_asset(&asset, bytes);
    }
    Ok(LibImg { asset, w_px: img.width(), h_px: img.height(), opening: o, name: pretty(Path::new(&path)), inset: None, inset_tb: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_middle_of_a_frame() {
        let mut g = image::GrayImage::from_pixel(200, 300, image::Luma([255]));
        for y in 0..300 {
            for x in 0..200 {
                if !(20..180).contains(&x) || !(30..270).contains(&y) {
                    g.put_pixel(x, y, image::Luma([0]));
                }
            }
        }
        let o = opening(&g).expect("a frame");
        assert!((o[0] - 19.0 / 200.0).abs() < 0.01 && (o[3] - 270.0 / 300.0).abs() < 0.01, "{o:?}");
        let full = image::GrayImage::from_pixel(200, 200, image::Luma([0]));
        assert!(opening(&full).is_none());
        let blank = image::GrayImage::from_pixel(200, 200, image::Luma([255]));
        assert!(opening(&blank).is_none());
    }
}

#[cfg(test)]
mod real_folder {
    /// `LIB_DIR=... cargo test --lib real_folder -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn sorts_a_real_folder() {
        let Ok(dir) = std::env::var("LIB_DIR") else { return };
        let root = std::path::PathBuf::from(dir);
        let t = std::time::Instant::now();
        let list = super::files(&root);
        let mut bad = 0;
        for p in &list {
            match super::look_at(&root, p) {
                Some(it) => println!("{:8} {:5}x{:<5} {:?}  {} / {}", it.kind, it.w, it.h, it.opening.map(|o| o.map(|v| (v * 100.0).round() / 100.0)), it.folder, it.name),
                None => {
                    bad += 1;
                    println!("UNREAD   {}", p.display());
                }
            }
        }
        println!("{} files, {bad} unread, {:?}", list.len(), t.elapsed());
    }
}
