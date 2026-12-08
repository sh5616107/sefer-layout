//! The open book: the engine's document, the interface's own settings, the
//! undo history, and the latest layout.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tok_core::id::FractionalIndex;
use tok_core::model::{DocumentRoot, ParagraphNode, SectionNode};
use tok_core::outline::HierarchyLevel;
use tok_storage::package::TokPackage;
use tok_typeset::engine::{TypesettingEngine, TypesettingEngineConfig};
use tok_typeset::font::FontManager;
use tok_typeset::geometry::PageLayoutBox;

use crate::design::{mm_to_pt, Design};
use crate::layout::{compute_layout, Layout};
use crate::meta::{self, PartMeta, UiMeta};

pub struct Snapshot {
    pub label: String,
    pub root: DocumentRoot,
    pub at: std::time::Instant,
}

/// The layout generation counter, shared by every book opened in this run.
/// The window caches drawn pages by generation, so two books must never share
/// one: a fresh per-book counter made a newly opened book show the pages
/// (the title page first) still cached from the book open before it.
static NEXT_GEN: AtomicU64 = AtomicU64::new(1);

fn next_gen() -> u64 {
    NEXT_GEN.fetch_add(1, Ordering::Relaxed)
}

pub struct Book {
    pub path: Option<PathBuf>,
    pub root: DocumentRoot,
    pub meta: UiMeta,
    pub pkg: TokPackage,
    pub undo: Vec<Snapshot>,
    pub redo: Vec<Snapshot>,
    pub dirty: bool,
    pub readonly: bool,
    pub gen: u64,
    pub layout: Option<Arc<Layout>>,
    pub engine: Arc<TypesettingEngine>,
    pub engine_key: String,
    pub fonts: FontManager,
    pub save_error: Option<String>,
    /// Marks a book that was opened with another engine version or other
    /// fonts, until the user has seen the notice (spec 9.1, 5.10).
    pub notices: Vec<Notice>,
}

#[derive(Clone, serde::Serialize)]
pub struct Notice {
    pub kind: String,
    pub text: String,
}

pub const MAX_UNDO: usize = 60;

pub fn next_index(prev: Option<&FractionalIndex>, next: Option<&FractionalIndex>) -> FractionalIndex {
    FractionalIndex::between(prev, next).unwrap_or_else(|_| FractionalIndex::initial())
}

pub fn engine_config_for(d: &Design) -> TypesettingEngineConfig {
    TypesettingEngineConfig {
        page_width_pt: mm_to_pt(d.page_w),
        page_height_pt: mm_to_pt(d.page_h),
        margin_top_pt: mm_to_pt(d.margin_top),
        margin_bottom_pt: mm_to_pt(d.margin_bottom),
        margin_inner_pt: mm_to_pt(d.margin_inner),
        margin_outer_pt: mm_to_pt(d.margin_outer),
        // The rule sits 3pt above the notes; the gap is measured to the rule.
        // A separator with a middle or ends takes its own band above that.
        footnote_gap_pt: d.note_gap.max(0.0) + 3.0 + d.note_sep_band(),
        footnote_para_gap_pt: d.note_space.max(0.0),
        footnote_max_ratio: d.note_max_ratio(),
        // A page of long footnotes keeps four lines of text.
        footnote_min_body_pt: 4.0 * d.leading.max(1.0),
        footnote_stream_gap_pt: Some(d.note2_gap()),
        binding_right: d.binding_right,
        ..Default::default()
    }
}

fn engine_key(d: &Design) -> String {
    format!(
        "{}x{}:{}/{}/{}/{}:{}+{}:{}:{}:{}:{}:{}",
        d.page_w, d.page_h, d.margin_top, d.margin_bottom, d.margin_inner, d.margin_outer, d.note_gap, d.note_sep_band(), d.binding_right, d.note_space, d.note_max, d.leading, d.note2_gap()
    )
}

impl Book {
    pub fn new(root: DocumentRoot, meta: UiMeta, pkg: TokPackage, fonts: FontManager) -> Self {
        let engine = Arc::new(TypesettingEngine::with_font_manager(
            engine_config_for(&meta.design),
            fonts.clone(),
        ));
        let key = engine_key(&meta.design);
        let mut b = Self {
            path: None,
            root,
            meta,
            pkg,
            undo: Vec::new(),
            redo: Vec::new(),
            dirty: false,
            readonly: false,
            gen: next_gen(),
            layout: None,
            engine,
            engine_key: key,
            fonts,
            save_error: None,
            notices: Vec::new(),
        };
        b.sync_meta();
        b
    }

    /// Pushes the interface settings into the document so that saving and
    /// undo snapshots carry them.
    pub fn sync_meta(&mut self) {
        self.meta.design.adopt_lost_heads(&self.root);
        self.meta.design.adopt_text_styles(&self.root);
        self.meta.design.apply(&mut self.root);
        meta::store(&mut self.root.metadata.document_settings, &self.meta);
        self.meta.header_leader_join = self
            .meta
            .header_leader_orn
            .as_ref()
            .filter(|o| crate::libpack::is_vector(&o.asset))
            .and_then(|o| self.pkg.assets.get(&o.asset))
            .and_then(|b| std::str::from_utf8(b).ok())
            .map(crate::libpack::join_profile)
            .unwrap_or_default();
        let key = engine_key(&self.meta.design);
        if key != self.engine_key {
            self.engine = Arc::new(TypesettingEngine::with_font_manager(
                engine_config_for(&self.meta.design),
                self.fonts.clone(),
            ));
            self.engine_key = key;
        }
    }

    pub fn part_meta(&self, section: &SectionNode) -> PartMeta {
        self.meta
            .parts
            .get(&section.id.to_string())
            .cloned()
            .unwrap_or_default()
    }

    /// Records an undo step and runs `f`. Consecutive edits with the same
    /// label inside a second collapse into one step.
    pub fn edit<R>(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut DocumentRoot, &mut UiMeta) -> R,
    ) -> R {
        let coalesce = self
            .undo
            .last()
            .is_some_and(|s| s.label == label && s.at.elapsed().as_millis() < 1500);
        if !coalesce {
            self.undo.push(Snapshot {
                label: label.to_string(),
                root: self.root.clone(),
                at: std::time::Instant::now(),
            });
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        } else if let Some(s) = self.undo.last_mut() {
            s.at = std::time::Instant::now();
        }
        self.redo.clear();
        let r = f(&mut self.root, &mut self.meta);
        self.sync_meta();
        self.dirty = true;
        self.gen = next_gen();
        r
    }

    pub fn undo(&mut self) -> Option<String> {
        let snap = self.undo.pop()?;
        let label = snap.label.clone();
        self.redo.push(Snapshot {
            label: label.clone(),
            root: std::mem::replace(&mut self.root, snap.root),
            at: std::time::Instant::now(),
        });
        self.after_restore();
        Some(label)
    }

    pub fn redo(&mut self) -> Option<String> {
        let snap = self.redo.pop()?;
        let label = snap.label.clone();
        self.undo.push(Snapshot {
            label: label.clone(),
            root: std::mem::replace(&mut self.root, snap.root),
            at: std::time::Instant::now(),
        });
        self.after_restore();
        Some(label)
    }

    fn after_restore(&mut self) {
        self.meta = meta::load(&self.root.metadata.document_settings);
        self.sync_meta();
        self.dirty = true;
        self.gen = next_gen();
    }

    pub fn relayout_now(&mut self) -> Arc<Layout> {
        let lay = Arc::new(compute_layout(&self.root, &self.meta, &self.engine, self.gen));
        self.layout = Some(lay.clone());
        lay
    }

    pub fn section_index(&self, id: &str) -> Option<usize> {
        self.root.sections.iter().position(|s| s.id.to_string() == id)
    }

    pub fn main_paragraphs(&self, section_id: &str) -> Vec<&ParagraphNode> {
        self.root
            .sections
            .iter()
            .find(|s| s.id.to_string() == section_id)
            .and_then(|s| s.main_flow())
            .map(|f| f.paragraphs.iter().collect())
            .unwrap_or_default()
    }
}

pub fn heading_level_of_style(style: &str) -> Option<HierarchyLevel> {
    match heading_depth(style)? {
        1 => Some(HierarchyLevel::Chapter),
        2 => Some(HierarchyLevel::Section),
        3 => Some(HierarchyLevel::Subsection),
        _ => Some(HierarchyLevel::Clause),
    }
}

/// The heading level of a paragraph style: "h1" to "h4", and the user's own
/// heading styles, whose ids start with their level ("h1-…").
pub fn heading_depth(style: &str) -> Option<u8> {
    let rest = style.strip_prefix('h')?;
    let (digit, tail) = rest.split_at(rest.char_indices().nth(1).map_or(rest.len(), |(i, _)| i));
    let d: u8 = digit.parse().ok()?;
    ((1..=4).contains(&d) && (tail.is_empty() || tail.starts_with('-'))).then_some(d)
}

pub fn pages_of(book: &Book) -> Vec<PageLayoutBox> {
    book.layout.as_ref().map(|l| l.pages.clone()).unwrap_or_default()
}

pub type PartIndex = HashMap<String, usize>;
