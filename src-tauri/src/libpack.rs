//! The program's own ornaments library: dividers for under a heading,
//! ornaments for the end of a section, and frames for dedication and memorial
//! pages, all drawn for the program (see `scripts/ornaments`). It is not in
//! the installer: it is downloaded once, as one file, from the public
//! releases page, and kept in the program's data folder. It is shown in the
//! ornaments library next to the user's own folder.
//!
//! Every drawing is vector (SVG), so it prints sharp at any size. A frame is
//! kept as a recipe (a corner, an edge tile, a middle piece and rules) and is
//! built for the size of the page it goes on (`compose`), so its corners
//! keep their shape on any page.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::library::{LibImg, LibItem};
use crate::AppState;

type Res<T> = Result<T, String>;

/// Where the program downloads the library from.
pub const PACK_URL: &str = "https://github.com/sh5616107/keter-hasefer/releases/download/ornaments/keter-ornaments.json";
/// The prefix of a library item's path (`LibItem::path`).
pub const PREFIX: &str = "keter:";
/// A frame's size in its thumbnail, and the size its opening is given for.
const NOMINAL: (f32, f32) = (700.0, 1000.0);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackItem {
    pub id: String,
    pub name: String,
    /// "divider" (under a heading), "end" (end of a section) or "frame".
    pub kind: String,
    /// What a frame suits ("הקדשה", "לעילוי נשמת").
    #[serde(default, rename = "use")]
    pub use_for: String,
    pub svg: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pack {
    pub format: u32,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub license: String,
    pub items: Vec<PackItem>,
}

fn pack_path(data: &Path) -> PathBuf {
    data.join("ornaments").join("keter-ornaments.json")
}

/// Reads and checks a library file.
fn parse(bytes: &[u8]) -> Res<Pack> {
    let p: Pack = serde_json::from_slice(bytes).map_err(|_| "הקובץ אינו ספריית עיטורים של כתר הספר.".to_string())?;
    if p.format != 1 {
        return Err("ספריית העיטורים הזאת חדשה מהתוכנה. עדכן את התוכנה ונסה שוב.".into());
    }
    if p.items.is_empty() || p.items.iter().any(|i| !i.svg.trim_start().starts_with("<svg") || i.id.is_empty()) {
        return Err("קובץ ספריית העיטורים פגום.".into());
    }
    Ok(p)
}

pub fn load(data: &Path) -> Option<Pack> {
    std::fs::read(pack_path(data)).ok().and_then(|b| parse(&b).ok())
}

fn save(data: &Path, bytes: &[u8]) -> Res<Pack> {
    let p = parse(bytes)?;
    let path = pack_path(data);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.part");
    std::fs::write(&tmp, bytes).map_err(|e| format!("לא ניתן לשמור את ספריית העיטורים ({e})"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("לא ניתן לשמור את ספריית העיטורים ({e})"))?;
    Ok(p)
}

#[derive(Serialize)]
pub struct PackStatus {
    installed: bool,
    name: String,
    version: String,
    count: usize,
    license: String,
}

fn status(p: Option<&Pack>) -> PackStatus {
    match p {
        Some(p) => PackStatus { installed: true, name: p.name.clone(), version: p.version.clone(), count: p.items.len(), license: p.license.clone() },
        None => PackStatus { installed: false, name: String::new(), version: String::new(), count: 0, license: String::new() },
    }
}

#[tauri::command]
pub fn libpack_status(st: State<'_, AppState>) -> PackStatus {
    status(load(&st.0.data_dir).as_ref())
}

/// Downloads the library (again) from the releases page.
#[tauri::command]
pub async fn libpack_download(st: State<'_, AppState>) -> Res<PackStatus> {
    let data = st.0.data_dir.clone();
    let client = reqwest::Client::builder()
        .user_agent("keter-hasefer")
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let res = client
        .get(PACK_URL)
        .send()
        .await
        .map_err(|_| "אין חיבור לאינטרנט, או שהאתר לא זמין. נסה שוב מאוחר יותר, או ייבא את הקובץ ידנית.".to_string())?;
    if !res.status().is_success() {
        return Err(format!("ההורדה נכשלה (שגיאה {}). נסה שוב מאוחר יותר.", res.status().as_u16()));
    }
    let bytes = res.bytes().await.map_err(|e| format!("ההורדה נקטעה ({e})"))?;
    let p = save(&data, &bytes)?;
    Ok(status(Some(&p)))
}

/// Takes the library from a file the user downloaded by hand.
#[tauri::command]
pub fn libpack_import(st: State<'_, AppState>) -> Res<Option<PackStatus>> {
    let Some(path) = rfd::FileDialog::new().set_title("קובץ ספריית העיטורים").add_filter("ספריית עיטורים", &["json"]).pick_file() else {
        return Ok(None);
    };
    let bytes = std::fs::read(&path).map_err(|e| format!("לא ניתן לקרוא את הקובץ ({e})"))?;
    let p = save(&st.0.data_dir, &bytes)?;
    Ok(Some(status(Some(&p))))
}

// ------------------------------------------------------------------ drawing

fn root_attr<'a>(svg: &'a str, name: &str) -> Option<&'a str> {
    let start = svg.find("<svg")?;
    let head = &svg[start..start + svg[start..].find('>')?];
    let key = format!(" {name}=\"");
    let at = head.find(&key)? + key.len();
    let len = head[at..].find('"')?;
    Some(&head[at..at + len])
}

fn num_attr(svg: &str, name: &str) -> f32 {
    root_attr(svg, name).and_then(|v| v.trim().parse().ok()).unwrap_or(0.0)
}

/// Width and height of a drawing, from its viewBox.
pub fn view_box(svg: &str) -> (f32, f32) {
    let nums: Vec<f32> = root_attr(svg, "viewBox")
        .unwrap_or("")
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter_map(|s| s.parse().ok())
        .collect();
    if nums.len() == 4 && nums[2] > 0.0 && nums[3] > 0.0 {
        (nums[2], nums[3])
    } else {
        (100.0, 100.0)
    }
}

/// The drawing turned left for right (for the left end of a line whose
/// right end has it as it is).
pub fn mirror(src: &str) -> String {
    let Some(start) = src.find("<svg") else { return src.to_string() };
    let Some(open_end) = src[start..].find('>').map(|k| k + start + 1) else { return src.to_string() };
    let close = src.rfind("</svg>").unwrap_or(src.len());
    let inner = &src[open_end..close.max(open_end)];
    let nums: Vec<f32> = root_attr(src, "viewBox")
        .unwrap_or("")
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter_map(|s| s.parse().ok())
        .collect();
    let (x, y, w, h) = if nums.len() == 4 { (nums[0], nums[1], nums[2], nums[3]) } else { (0.0, 0.0, 100.0, 100.0) };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}"><g transform="matrix(-1 0 0 1 {} 0)">{inner}</g></svg>"#,
        f(x),
        f(y),
        f(w),
        f(h),
        f(2.0 * x + w)
    )
}

/// A frame recipe, or a gate (a title page's frame, see `compose_gate`).
pub fn is_frame(svg: &str) -> bool {
    root_attr(svg, "data-keter-frame") == Some("1") || is_gate(svg)
}

pub fn is_gate(svg: &str) -> bool {
    root_attr(svg, "data-keter-gate") == Some("1")
}

/// A gate's head and foot: how far in from the top and from the bottom the
/// text may come, as parts of the gate's short side.
pub fn gate_insets(svg: &str) -> Option<[f32; 2]> {
    is_gate(svg).then(|| [num_attr(svg, "data-inner-top") / 1000.0, num_attr(svg, "data-inner-bottom") / 1000.0])
}

/// The inside of a group `<g id="...">`, nested groups and all.
fn group<'a>(svg: &'a str, id: &str) -> &'a str {
    let open = format!(r#"<g id="{id}">"#);
    let Some(start) = svg.find(&open) else { return "" };
    let from = start + open.len();
    let mut i = from;
    let mut depth = 1;
    loop {
        let o = svg[i..].find("<g").map(|k| k + i);
        let Some(c) = svg[i..].find("</g>").map(|k| k + i) else { return "" };
        match o {
            Some(o) if o < c => {
                let Some(end) = svg[o..].find('>').map(|k| k + o) else { return "" };
                if !svg[..end].ends_with('/') {
                    depth += 1;
                }
                i = end + 1;
            }
            _ => {
                depth -= 1;
                if depth == 0 {
                    return &svg[from..c];
                }
                i = c + 4;
            }
        }
    }
}

fn f(v: f32) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == 0.0 {
        "0".into()
    } else {
        format!("{r}")
    }
}

/// How far in from the frame's edge its drawing reaches, as a part of the
/// frame's short side.
pub fn frame_inner(svg: &str) -> f32 {
    num_attr(svg, "data-inner") / 1000.0
}

/// Builds a frame recipe for a box `w` x `h` (any unit) as a plain SVG. The
/// recipe's units are a thousandth of the box's short side.
pub fn compose(src: &str, w: f32, h: f32) -> String {
    if is_gate(src) {
        return compose_gate(src, w, h);
    }
    let k = w.min(h).max(1.0) / 1000.0;
    let (bw, bh) = (w / k, h / k);
    let c = num_attr(src, "data-corner");
    let t = num_attr(src, "data-tile");
    let m = num_attr(src, "data-mid");
    let side_mid = root_attr(src, "data-side-mid") == Some("1");
    let (corner, edge, mid) = (group(src, "corner"), group(src, "edge"), group(src, "mid"));
    let mut out = String::new();
    let rect = |out: &mut String, x: f32, y: f32, rw: f32, rh: f32| {
        out.push_str(&format!(r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#000000"/>"##, f(x), f(y), f(rw.max(0.1)), f(rh.max(0.1))));
    };
    for b in root_attr(src, "data-bands").unwrap_or("").split(',').filter(|s| !s.is_empty()) {
        let Some((i, bwid)) = b.split_once(':') else { continue };
        let (Ok(i), Ok(wd)) = (i.parse::<f32>(), bwid.parse::<f32>()) else { continue };
        rect(&mut out, i, i, bw - 2.0 * i, wd);
        rect(&mut out, i, bh - i - wd, bw - 2.0 * i, wd);
        rect(&mut out, i, i, wd, bh - 2.0 * i);
        rect(&mut out, bw - i - wd, i, wd, bh - 2.0 * i);
    }
    let spans = |len: f32, with_mid: bool| -> Vec<(f32, f32)> {
        if with_mid && m > 0.0 {
            vec![(c, len / 2.0 - m / 2.0), (len / 2.0 + m / 2.0, len - c)]
        } else {
            vec![(c, len - c)]
        }
    };
    let tiles = |out: &mut String, a: f32, b: f32, place: &dyn Fn(f32, f32) -> String| {
        let len = b - a;
        if t <= 0.0 || edge.is_empty() || len <= 1.0 {
            return;
        }
        let n = (len / t).round().max(1.0) as usize;
        let s = len / (n as f32 * t);
        for j in 0..n {
            out.push_str(&place(a + j as f32 * t * s, s));
        }
    };
    let g = |m: String, body: &str| format!(r#"<g transform="matrix({m})">{body}</g>"#);
    for (a, b) in spans(bw, !mid.is_empty()) {
        tiles(&mut out, a, b, &|x, s| g(format!("{} 0 0 1 {} 0", f(s), f(x)), edge) + &g(format!("{} 0 0 -1 {} {}", f(s), f(x), f(bh)), edge));
    }
    for (a, b) in spans(bh, side_mid && !mid.is_empty()) {
        tiles(&mut out, a, b, &|y, s| g(format!("0 {} 1 0 0 {}", f(s), f(y)), edge) + &g(format!("0 {} -1 0 {} {}", f(s), f(bw), f(y)), edge));
    }
    if !mid.is_empty() {
        out += &g(format!("1 0 0 1 {} 0", f(bw / 2.0)), mid);
        out += &g(format!("1 0 0 -1 {} {}", f(bw / 2.0), f(bh)), mid);
        if side_mid {
            out += &g(format!("0 1 1 0 0 {}", f(bh / 2.0)), mid);
            out += &g(format!("0 1 -1 0 {} {}", f(bw), f(bh / 2.0)), mid);
        }
    }
    out += &g("1 0 0 1 0 0".into(), corner);
    out += &g(format!("-1 0 0 1 {} 0", f(bw)), corner);
    out += &g(format!("1 0 0 -1 0 {}", f(bh)), corner);
    out += &g(format!("-1 0 0 -1 {} {}", f(bw), f(bh)), corner);
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {} {}" preserveAspectRatio="none">{out}</svg>"#, f(bw), f(bh))
}

/// A gate for a box `w` x `h`: drawn for a page 1000 wide and `data-h` high,
/// its head and foot keep their shape and the columns between them are
/// stretched to the box's height (scripts/ornaments/frame.mjs, `gate`).
fn compose_gate(src: &str, w: f32, h: f32) -> String {
    let k = w.min(h).max(1.0) / 1000.0;
    let (bw, bh) = (w / k, h / k);
    let nh = match num_attr(src, "data-h") {
        v if v > 0.0 => v,
        _ => 1414.0,
    };
    let (a, ft) = (num_attr(src, "data-head"), num_attr(src, "data-foot"));
    let sx = bw / 1000.0;
    let sy = (bh - ft - a) / (nh - ft - a).max(1.0);
    let g = |m: String, body: &str| format!(r#"<g transform="matrix({m})">{body}</g>"#);
    let mut out = g(format!("{} 0 0 {} 0 {}", f(sx), f(sy), f(a * (1.0 - sy))), group(src, "col"));
    out += &g(format!("{} 0 0 1 0 0", f(sx)), group(src, "head"));
    out += &g(format!("{} 0 0 1 0 {}", f(sx), f(bh - nh)), group(src, "foot"));
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {} {}" preserveAspectRatio="none">{out}</svg>"#, f(bw), f(bh))
}

fn svg_data_url(svg: &str) -> String {
    crate::svg::data_url_typed("image/svg+xml", svg.as_bytes())
}

fn folder_name(kind: &str) -> &'static str {
    match kind {
        "divider" => "מתחת לכותרת",
        "end" => "סוף חבורה",
        "frame" => "מסגרות",
        "gate" => "שערים",
        "half" => "לקו ההערות",
        _ => "עיטורים",
    }
}

/// The library's items as the ornaments library shows them.
pub fn items(data: &Path) -> Vec<LibItem> {
    let Some(p) = load(data) else { return Vec::new() };
    p.items
        .iter()
        .map(|it| {
            let frame = (it.kind == "frame" || it.kind == "gate") && is_frame(&it.svg);
            let (w, h, thumb, opening) = if frame {
                (NOMINAL.0, NOMINAL.1, svg_data_url(&compose(&it.svg, NOMINAL.0, NOMINAL.1)), Some(nominal_opening(&it.svg)))
            } else {
                let (w, h) = view_box(&it.svg);
                (w, h, svg_data_url(&it.svg), None)
            };
            LibItem {
                path: format!("{PREFIX}{}", it.id),
                name: it.name.clone(),
                folder: folder_name(&it.kind).into(),
                kind: if frame { "frame" } else { "ornament" }.into(),
                w: w.round() as u32,
                h: h.round() as u32,
                opening,
                thumb,
                pack: true,
                cat: it.kind.clone(),
                use_for: it.use_for.clone(),
            }
        })
        .collect()
}

/// Puts a library drawing into the book (`ornaments/<hash>.svg`) and says how
/// the book refers to it.
pub fn take(data: &Path, id: &str, pkg: &mut tok_storage::package::TokPackage) -> Res<LibImg> {
    let p = load(data).ok_or("ספריית העיטורים לא הורדה עדיין.")?;
    let it = p.items.iter().find(|i| i.id == id).ok_or("העיטור לא נמצא בספרייה. עדכן את ספריית העיטורים.")?;
    let bytes = it.svg.as_bytes().to_vec();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for c in &bytes {
        hash ^= u64::from(*c);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let asset = format!("ornaments/{hash:016x}.svg");
    if !pkg.assets.contains_key(&asset) {
        pkg.add_ornament_asset(&asset, bytes);
    }
    let frame = is_frame(&it.svg);
    let (w, h) = if frame { NOMINAL } else { view_box(&it.svg) };
    let inset = frame.then(|| frame_inner(&it.svg));
    let opening = frame.then(|| nominal_opening(&it.svg));
    Ok(LibImg { asset, w_px: w.round() as u32, h_px: h.round() as u32, opening, name: it.name.clone(), inset, inset_tb: gate_insets(&it.svg) })
}

/// A frame's (or gate's) empty middle at its nominal size, as parts of it.
fn nominal_opening(svg: &str) -> [f32; 4] {
    let k = NOMINAL.0.min(NOMINAL.1);
    let i = frame_inner(svg) * k;
    let [t, b] = gate_insets(svg).map_or([i, i], |[t, b]| [t * k, b * k]);
    [i / NOMINAL.0, t / NOMINAL.1, 1.0 - i / NOMINAL.0, 1.0 - b / NOMINAL.1]
}

/// How far a line at the drawing's middle height may run on into it from
/// its left edge before it meets the drawing (a half ornament grows out of
/// a line there, thin as a hair at first). A staircase of `[x, dy]`, parts
/// of the width and of the height: the line may run to the first `x` whose
/// ink lies more than `dy` from the middle (see `join_reach`). Small closed
/// shapes (a dot, a diamond) stop it wherever they lie.
pub fn join_profile(svg: &str) -> Vec<[f32; 2]> {
    let (w, h) = view_box(svg);
    let mid = h / 2.0;
    let mut marks: Vec<[f32; 2]> = Vec::new();
    for pts in shapes(svg) {
        let Some(&[fx, fy]) = pts.first() else { continue };
        let (mut x0, mut y0, mut x1, mut y1) = (fx, fy, fx, fy);
        for &[x, y] in &pts {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        if x1 - x0 < 3.0 * (y1 - y0) {
            marks.push([x0, f32::INFINITY]);
        } else {
            marks.extend(pts.iter().map(|&[x, y]| [x, (y - mid).abs()]));
        }
    }
    marks.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut out = Vec::new();
    let mut top = -1.0f32;
    for [x, dy] in marks {
        if dy > top {
            top = dy;
            out.push([(x / w).clamp(0.0, 1.0), dy / h]);
        }
    }
    out
}

/// How far, as a part of its width, a line `band` thick (as a part of the
/// drawing's height) runs on into a drawing with this `join_profile`.
pub fn join_reach(profile: &[[f32; 2]], band: f32) -> f32 {
    profile.iter().find(|p| p[1] > band / 2.0).map_or(1.0, |p| p[0])
}

/// The outline points of each shape in a drawing (a path's each part, a
/// circle, a polygon...), in the drawing's units, its groups' transforms
/// applied. Arcs are taken by their end points.
fn shapes(svg: &str) -> Vec<Vec<[f32; 2]>> {
    type M = [f32; 6];
    let mul = |a: M, b: M| -> M {
        [a[0] * b[0] + a[2] * b[1], a[1] * b[0] + a[3] * b[1], a[0] * b[2] + a[2] * b[3], a[1] * b[2] + a[3] * b[3], a[0] * b[4] + a[2] * b[5] + a[4], a[1] * b[4] + a[3] * b[5] + a[5]]
    };
    let attr = |tag: &str, name: &str| -> Option<String> {
        let key = format!(" {name}=\"");
        let at = tag.find(&key)? + key.len();
        Some(tag[at..at + tag[at..].find('"')?].to_string())
    };
    let num = |tag: &str, name: &str| attr(tag, name).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(0.0);
    let transform = |tag: &str| -> M {
        let mut m: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let Some(t) = attr(tag, "transform") else { return m };
        for part in t.split(')') {
            let Some((name, args)) = part.split_once('(') else { continue };
            let v = numbers(args);
            let g = |k: usize, d: f32| v.get(k).copied().unwrap_or(d);
            let step: M = match name.trim() {
                "matrix" if v.len() == 6 => [v[0], v[1], v[2], v[3], v[4], v[5]],
                "translate" => [1.0, 0.0, 0.0, 1.0, g(0, 0.0), g(1, 0.0)],
                "scale" => [g(0, 1.0), 0.0, 0.0, g(1, g(0, 1.0)), 0.0, 0.0],
                _ => continue,
            };
            m = mul(m, step);
        }
        m
    };
    let mut out = Vec::new();
    let mut stack: Vec<M> = vec![[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]];
    let mut rest = svg;
    while let Some(lt) = rest.find('<') {
        let Some(gt) = rest[lt..].find('>').map(|k| k + lt) else { break };
        let tag = &rest[lt..=gt];
        rest = &rest[gt + 1..];
        let name: String = tag[1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '/').collect();
        let closed = tag.ends_with("/>");
        let m = mul(*stack.last().unwrap_or(&[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), transform(tag));
        let put = |pts: Vec<[f32; 2]>| -> Vec<[f32; 2]> { pts.into_iter().map(|[x, y]| [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]).collect() };
        let ring = |cx: f32, cy: f32, rx: f32, ry: f32| -> Vec<[f32; 2]> {
            (0..16).map(|k| { let a = k as f32 * std::f32::consts::TAU / 16.0; [cx + rx * a.cos(), cy + ry * a.sin()] }).collect()
        };
        match name.as_str() {
            "g" if !closed => stack.push(m),
            "/g" => {
                if stack.len() > 1 {
                    stack.pop();
                }
            }
            "path" => out.extend(attr(tag, "d").map(|d| path_points(&d)).unwrap_or_default().into_iter().map(put)),
            "circle" => out.push(put(ring(num(tag, "cx"), num(tag, "cy"), num(tag, "r"), num(tag, "r")))),
            "ellipse" => out.push(put(ring(num(tag, "cx"), num(tag, "cy"), num(tag, "rx"), num(tag, "ry")))),
            "rect" => {
                let (x, y, w, h) = (num(tag, "x"), num(tag, "y"), num(tag, "width"), num(tag, "height"));
                out.push(put(vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]));
            }
            "line" => out.push(put(vec![[num(tag, "x1"), num(tag, "y1")], [num(tag, "x2"), num(tag, "y2")]])),
            "polygon" | "polyline" => {
                let v = numbers(&attr(tag, "points").unwrap_or_default());
                out.push(put(v.chunks_exact(2).map(|c| [c[0], c[1]]).collect()));
            }
            _ => {}
        }
    }
    out.retain(|p: &Vec<[f32; 2]>| !p.is_empty());
    out
}

/// The numbers in a list ("1,2 -3.5.5e1").
fn numbers(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<f32>| {
        if let Ok(v) = cur.parse() {
            out.push(v);
        }
        cur.clear();
    };
    let mut prev = ' ';
    for c in s.chars() {
        let new = match c {
            '-' | '+' => !matches!(prev, 'e' | 'E'),
            '.' => cur.contains('.') || cur.contains(['e', 'E']),
            '0'..='9' | 'e' | 'E' => false,
            _ => {
                flush(&mut cur, &mut out);
                prev = c;
                continue;
            }
        };
        if new {
            flush(&mut cur, &mut out);
        }
        cur.push(c);
        prev = c;
    }
    flush(&mut cur, &mut out);
    out
}

/// Points along each part of a path, its curves and long lines sampled.
fn path_points(d: &str) -> Vec<Vec<[f32; 2]>> {
    let mut out: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut cur: Vec<[f32; 2]> = Vec::new();
    let (mut p, mut start, mut ctrl) = ([0.0f32, 0.0], [0.0f32, 0.0], None::<[f32; 2]>);
    let seg = |cur: &mut Vec<[f32; 2]>, f: &dyn Fn(f32) -> [f32; 2]| {
        for k in 1..=8 {
            cur.push(f(k as f32 / 8.0));
        }
    };
    // Commands and their numbers.
    let mut cmds: Vec<(char, Vec<f32>)> = Vec::new();
    for (i, c) in d.char_indices() {
        if c.is_ascii_alphabetic() && c != 'e' && c != 'E' {
            let end = d[i + 1..].find(|ch: char| ch.is_ascii_alphabetic() && ch != 'e' && ch != 'E').map_or(d.len(), |k| k + i + 1);
            cmds.push((c, numbers(&d[i + 1..end])));
        }
    }
    for (c, v) in cmds {
        let rel = c.is_ascii_lowercase();
        let n = match c.to_ascii_uppercase() {
            'M' | 'L' | 'T' => 2,
            'H' | 'V' => 1,
            'C' => 6,
            'S' | 'Q' => 4,
            'A' => 7,
            _ => 0,
        };
        if n == 0 {
            cur.push(start);
            p = start;
            ctrl = None;
            continue;
        }
        for (k, a) in v.chunks_exact(n).enumerate() {
            let o = if rel { p } else { [0.0, 0.0] };
            let at = |i: usize| [o[0] + a[i], o[1] + a[i + 1]];
            let up = c.to_ascii_uppercase();
            let mut next_ctrl = None;
            match (up, k) {
                ('M', 0) => {
                    if !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                    p = at(0);
                    start = p;
                    cur.push(p);
                    ctrl = None;
                    continue;
                }
                ('M' | 'L' | 'T' | 'A', _) => {
                    let q = if up == 'A' { at(5) } else { at(0) };
                    let s = p;
                    seg(&mut cur, &|t| [s[0] + (q[0] - s[0]) * t, s[1] + (q[1] - s[1]) * t]);
                    p = q;
                }
                ('H', _) => {
                    let q = [if rel { p[0] + a[0] } else { a[0] }, p[1]];
                    let s = p;
                    seg(&mut cur, &|t| [s[0] + (q[0] - s[0]) * t, s[1]]);
                    p = q;
                }
                ('V', _) => {
                    let q = [p[0], if rel { p[1] + a[0] } else { a[0] }];
                    cur.push(q);
                    p = q;
                }
                ('C' | 'S', _) => {
                    let (c1, c2, q) = if up == 'C' {
                        (at(0), at(2), at(4))
                    } else {
                        (ctrl.map_or(p, |r| [2.0 * p[0] - r[0], 2.0 * p[1] - r[1]]), at(0), at(2))
                    };
                    let s = p;
                    seg(&mut cur, &|t| {
                        let u = 1.0 - t;
                        let (a0, a1, a2, a3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        [a0 * s[0] + a1 * c1[0] + a2 * c2[0] + a3 * q[0], a0 * s[1] + a1 * c1[1] + a2 * c2[1] + a3 * q[1]]
                    });
                    p = q;
                    next_ctrl = Some(c2);
                }
                ('Q', _) => {
                    let (c1, q) = (at(0), at(2));
                    let s = p;
                    seg(&mut cur, &|t| {
                        let u = 1.0 - t;
                        [u * u * s[0] + 2.0 * u * t * c1[0] + t * t * q[0], u * u * s[1] + 2.0 * u * t * c1[1] + t * t * q[1]]
                    });
                    p = q;
                }
                _ => {}
            }
            ctrl = next_ctrl;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Whether a book asset is a drawing from this library.
pub fn is_vector(asset: &str) -> bool {
    asset.ends_with(".svg")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000" data-keter-frame="1" data-corner="50" data-tile="20" data-mid="0" data-side-mid="0" data-bands="10:2" data-inner="40"><g id="corner"><circle cx="20" cy="20" r="10" fill="#000000"/></g><g id="edge"><circle cx="10" cy="20" r="3" fill="#000000"/></g><g id="mid"></g></svg>"##;

    #[test]
    fn frames_fit_any_box() {
        assert!(is_frame(FRAME));
        assert!((frame_inner(FRAME) - 0.04).abs() < 1e-6);
        let s = compose(FRAME, 300.0, 600.0);
        assert!(s.contains(r#"viewBox="0 0 1000 2000""#), "{s}");
        // Four corners, four bands' sides, and tiles along every edge.
        assert_eq!(s.matches("r=\"10\"").count(), 4);
        assert_eq!(s.matches("<rect").count(), 4);
        // (1000 - 100) / 20 = 45 tiles on top and bottom, (2000 - 100) / 20 = 95 on each side.
        assert_eq!(s.matches("r=\"3\"").count(), 2 * 45 + 2 * 95);
        assert_eq!(view_box(&s), (1000.0, 2000.0));
    }

    #[test]
    fn gates_keep_head_and_foot() {
        const GATE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1300" data-keter-gate="1" data-h="1300" data-head="300" data-foot="200" data-inner="120" data-inner-top="320" data-inner-bottom="220"><g id="col"><rect x="40" y="300" width="60" height="800" fill="#000000"/></g><g id="head"><circle cx="500" cy="100" r="40" fill="#000000"/></g><g id="foot"><circle cx="500" cy="1200" r="30" fill="#000000"/></g></svg>"##;
        assert!(is_frame(GATE) && is_gate(GATE) && !is_gate(FRAME));
        assert_eq!(gate_insets(GATE), Some([0.32, 0.22]));
        // A taller page: the head stays, the foot moves down, the columns stretch.
        let s = compose(GATE, 100.0, 160.0);
        assert_eq!(view_box(&s), (1000.0, 1600.0));
        assert!(s.contains(r#"matrix(1 0 0 1 0 0)"><circle cx="500" cy="100""#), "{s}");
        assert!(s.contains(r#"matrix(1 0 0 1 0 300)"><circle cx="500" cy="1200""#), "{s}");
        // (1600 - 200 - 300) / (1300 - 200 - 300) = 1.375
        assert!(s.contains(r#"matrix(1 0 0 1.38 0 -112.5)"><rect"#), "{s}");
    }

    #[test]
    fn nested_groups() {
        let s = r#"<svg viewBox="0 0 10 10"><g id="corner"><g transform="x"><rect/></g><circle/></g><g id="edge"></g></svg>"#;
        assert_eq!(group(s, "corner"), r#"<g transform="x"><rect/></g><circle/>"#);
        assert_eq!(group(s, "edge"), "");
        assert_eq!(group(s, "mid"), "");
    }

    #[test]
    fn checks_the_file() {
        assert!(parse(b"{}").is_err());
        assert!(parse(br#"{"format":2,"name":"","version":"","items":[]}"#).is_err());
        let ok = format!(r#"{{"format":1,"name":"n","version":"1","items":[{{"id":"a","name":"x","kind":"frame","svg":{}}}]}}"#, serde_json::to_string(FRAME).unwrap());
        assert_eq!(parse(ok.as_bytes()).unwrap().items.len(), 1);
    }

    /// The library built by `scripts/ornaments/build.mjs` reads, and every
    /// drawing in it compiles into the PDF.
    #[test]
    fn the_real_library() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ornaments/keter-ornaments.json");
        let Ok(bytes) = std::fs::read(&path) else { return };
        let p = parse(&bytes).expect("the library reads");
        assert!(p.items.len() >= 40);
        for it in &p.items {
            let svg = if it.kind == "frame" || it.kind == "gate" { compose(&it.svg, 400.0, 600.0) } else { it.svg.clone() };
            let mut c = pdf_writer::Content::new();
            let n = tok_pdf::SvgVectorCompiler::compile_into_content(
                &svg,
                0.0,
                0.0,
                400.0,
                600.0,
                &tok_core::styles::Color::Rgb { r: 0.0, g: 0.0, b: 0.0 },
                tok_pdf::IccProfileId::default(),
                &std::collections::BTreeMap::new(),
                &mut c,
            )
            .expect(&it.id);
            assert!(n > 0, "{} draws nothing", it.id);
        }
    }
}
