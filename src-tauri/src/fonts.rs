//! Finding the fonts installed in Windows (spec 5.10) and checking what each
//! covers, so the interface can offer them and warn about missing ones.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tok_typeset::font::FontManager;

use crate::meta::FontStamp;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FontEntry {
    pub family: String,
    pub path: String,
    pub bold_path: Option<String>,
    pub hebrew: bool,
    pub niqqud: bool,
    pub taamim: bool,
    pub builtin: bool,
    pub version: String,
    pub size: u64,
    pub mtime: u64,
}

pub const BUILTIN: &[&str] = &[
    "Frank Ruhl Libre",
    "David Libre",
    "Noto Serif Hebrew",
    "Noto Rashi Hebrew",
];

pub fn font_dirs() -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from(r"C:\Windows\Fonts")];
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        v.push(PathBuf::from(local).join(r"Microsoft\Windows\Fonts"));
    }
    v
}

fn name_of(face: &ttf_parser::Face, id: u16) -> Option<String> {
    face.names()
        .into_iter()
        .filter(|n| n.name_id == id && n.is_unicode())
        .find_map(|n| n.to_string())
}

fn mtime(path: &Path) -> u64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

/// Scans the font folders. `cache` holds entries from the previous scan; a
/// file with the same path, size and date is not read again.
pub fn scan(cache: &[FontEntry]) -> Vec<FontEntry> {
    let known: BTreeMap<&str, &FontEntry> = cache.iter().map(|e| (e.path.as_str(), e)).collect();
    let mut fams: BTreeMap<String, FontEntry> = BTreeMap::new();
    let mut bolds: BTreeMap<String, String> = BTreeMap::new();
    for dir in font_dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext != "ttf" && ext != "otf" {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&p) else { continue };
            let size = meta.len();
            let mt = mtime(&p);
            let path_s = p.to_string_lossy().to_string();
            if let Some(k) = known.get(path_s.as_str()) {
                if k.size == size && k.mtime == mt {
                    fams.entry(k.family.clone()).or_insert((*k).clone());
                    continue;
                }
            }
            let Ok(bytes) = std::fs::read(&p) else { continue };
            let Ok(face) = ttf_parser::Face::parse(&bytes, 0) else { continue };
            let family = name_of(&face, 16).or_else(|| name_of(&face, 1));
            let Some(family) = family else { continue };
            if face.is_variable() {
                continue; // spec 5.10: variable fonts are not supported
            }
            let hebrew = face.glyph_index('\u{05D0}').is_some();
            if !hebrew {
                continue; // the interface is for Hebrew books
            }
            if face.is_bold() && !face.is_italic() {
                bolds.insert(family.clone(), path_s.clone());
                continue;
            }
            if face.is_italic() || face.is_oblique() {
                continue;
            }
            fams.insert(
                family.clone(),
                FontEntry {
                    family,
                    path: path_s,
                    bold_path: None,
                    hebrew,
                    niqqud: face.glyph_index('\u{05B8}').is_some(),
                    // Some fonts list the marks with an empty drawing: no ink, no marks.
                    taamim: face.glyph_index('\u{0591}').is_some_and(|g| face.glyph_bounding_box(g).is_some()),
                    builtin: false,
                    version: name_of(&face, 5).unwrap_or_default(),
                    size,
                    mtime: mt,
                },
            );
        }
    }
    for (fam, b) in bolds {
        if let Some(e) = fams.get_mut(&fam) {
            e.bold_path = Some(b);
        }
    }
    fams.into_values().collect()
}

pub fn builtin_entries() -> Vec<FontEntry> {
    BUILTIN
        .iter()
        .map(|f| FontEntry {
            family: (*f).into(),
            path: String::new(),
            bold_path: None,
            hebrew: true,
            niqqud: *f != "Frank Ruhl Libre" && *f != "David Libre",
            taamim: *f == "Noto Serif Hebrew",
            builtin: true,
            version: "מובנה".into(),
            size: 0,
            mtime: 0,
        })
        .collect()
}

pub fn fnv_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// Makes the given families available to the engine, loading installed fonts
/// from disk when they are not built in. Returns stamps for every family used
/// and the names that could not be found.
pub fn ensure(fm: &mut FontManager, catalog: &[FontEntry], families: &[String]) -> (Vec<FontStamp>, Vec<String>) {
    let mut stamps = Vec::new();
    let mut missing = Vec::new();
    for fam in families {
        if let Some(f) = fm.font_exact(fam) {
            let builtin = BUILTIN.contains(&fam.as_str());
            stamps.push(FontStamp {
                family: fam.clone(),
                version: if builtin { "מובנה".into() } else { String::new() },
                hash: fnv_hex(&f.raw_bytes),
            });
            continue;
        }
        match catalog.iter().find(|e| &e.family == fam) {
            Some(e) => {
                let mut ok = false;
                let mut hash = String::new();
                for p in std::iter::once(&e.path).chain(e.bold_path.iter()) {
                    if let Ok(bytes) = std::fs::read(p) {
                        if p == &e.path {
                            hash = fnv_hex(&bytes);
                        }
                        if fm.register_external_font_bytes(bytes, fam).is_ok() && p == &e.path {
                            ok = true;
                        }
                    }
                }
                if ok {
                    stamps.push(FontStamp { family: fam.clone(), version: e.version.clone(), hash });
                } else {
                    missing.push(fam.clone());
                }
            }
            None => missing.push(fam.clone()),
        }
    }
    (stamps, missing)
}
