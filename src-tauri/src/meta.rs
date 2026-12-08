//! Everything the interface stores in the book file beyond the engine's own
//! model. It lives under `metadata.document_settings["ui"]`, next to the page
//! geometry keys the engine reads itself (`pageWidthMm`, `marginTopMm`, ...).
//! Keeping it inside the document means the book stays one file (spec 9).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::design::Design;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PartMeta {
    /// cover, copyright, approvals, preface, toc, body, appendix, index,
    /// dedication, notes, blank, other
    pub kind: String,
    /// "none" | "hebrew" | "digits"
    pub numbering: String,
    /// Restart the numbering at 1 in this part (otherwise continue).
    pub restart: bool,
    pub start_odd: bool,
    pub in_toc: bool,
    pub hidden: bool,
    /// 0 = use the book's default for this kind of part.
    pub columns: u8,
    /// A ready-made page (in memory of, dedication) built from a form.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<crate::pagetpl::PageTpl>,
    /// An index part built from the book's index entries (`UiMeta::index`)
    /// instead of text written in it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    /// Which index an automatic index part prints: "" the subjects,
    /// "sources" the sources (`bookindex::SOURCES`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub index_list: String,
}

impl Default for PartMeta {
    fn default() -> Self {
        Self {
            kind: "body".into(),
            numbering: "hebrew".into(),
            restart: false,
            start_odd: false,
            in_toc: true,
            hidden: false,
            columns: 0,
            page: None,
            auto: false,
            index_list: String::new(),
        }
    }
}

impl PartMeta {
    /// The columns this part is set in: its own choice, or else the book's
    /// columns for the parts that carry the running text (body, appendix,
    /// index) and one column for the rest (preface, approvals...).
    pub fn columns_in(&self, book: u8) -> u8 {
        let c = if self.columns > 0 {
            self.columns
        } else if matches!(self.kind.as_str(), "body" | "appendix" | "index") {
            book
        } else {
            1
        };
        c.clamp(1, 4)
    }

    pub fn for_kind(kind: &str) -> Self {
        let mut m = Self { kind: kind.into(), ..Default::default() };
        match kind {
            "cover" | "copyright" | "blank" => {
                m.numbering = "none".into();
                m.in_toc = false;
            }
            "approvals" | "preface" | "dedication" | "toc" => {
                m.numbering = "none".into();
                m.in_toc = kind != "toc" && kind != "dedication";
            }
            "body" => {
                m.numbering = "hebrew".into();
                m.restart = true;
                m.start_odd = true;
            }
            _ => {}
        }
        m
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Cover {
    pub title: String,
    pub subtitle: String,
    pub author: String,
    pub place: String,
    pub year: String,
    /// The back of the title page: the author's details, "all rights
    /// reserved" and so on. One paragraph per line; an empty line is space.
    pub back: String,
    /// A frame around the title page, from the ornaments library.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<crate::library::LibImg>,
    /// The frame runs to the edges of the page and past them into the
    /// bleed, instead of keeping a little in from the trim.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub frame_bleed: bool,
    /// An ornament under the title, from the ornaments library.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ornament: Option<crate::library::LibImg>,
    /// Lines of free text on the title page, after the author's name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<CoverLine>,
    /// Where on the page each field goes, by its name ("title", "subtitle",
    /// "author", "place"): "top", "middle" or "bottom". A field not listed
    /// (or "") keeps its usual place.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub pos: std::collections::BTreeMap<String, String>,
    /// The whole title page as one picture the user made, with all its
    /// art and lettering. When set, it takes the place of the lines, the
    /// frame and the ornament (the fields still name the book in the
    /// running head and the PDF).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<crate::library::LibImg>,
    /// Where the picture goes: "page" (to the edges of the page) or
    /// "margins" (inside the text block). "" is "page".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image_fill: String,
    /// Stretched to fill its place, instead of kept in proportion.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub image_stretch: bool,
    /// The title page as an ordered list of rows, each set in its own
    /// size, weight, font and color, with its own space above it. When
    /// there are rows, they take the place of the fields, the free lines
    /// and their places (the fields still name the book in the running head
    /// and the PDF).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<CoverRow>,
    /// The color of all the lettering on the title page ("#rrggbb"; "" is black).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub color: String,
    /// The font of all the lines on the title page ("": the headings' font).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font: String,
    /// With rows and no flexible space: "center" sets the whole block in the
    /// middle of the page; "" sets it from the top, by the rows' spaces.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub valign: String,
}

/// A row of the title page: one or more lines of text set alike.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct CoverRow {
    /// "title", "subtitle", "author", "place", "year", or "" for free text.
    /// The book's name and author are read from their rows.
    pub role: String,
    /// The text; each line of it is a line on the page.
    pub text: String,
    /// Size in points (0: the usual one for its role).
    pub size: f32,
    /// Bold or not (None: as usual for its role).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    /// Its own font ("": the title page's).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font: String,
    /// Its own color ("#rrggbb"; "": the title page's).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub color: String,
    /// The space above it in millimeters; below zero, a flexible space that
    /// takes an equal share of the room left on the page.
    pub gap: f32,
    /// Set on the same line as the row before it, after its words, in its
    /// own size, weight, font and color ("יאיר" big, "בהרה״ג יהושע" small,
    /// "רינמן" big again). Its space is not used.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub join: bool,
}

impl CoverRow {
    /// The paragraph style a row is set in.
    pub fn style_id(&self) -> &'static str {
        match self.role.as_str() {
            "title" => "cover-title",
            "subtitle" => "cover-sub",
            "author" => "cover-author",
            "place" | "year" => "cover-place",
            _ => "cover-free",
        }
    }
}

/// `#rrggbb` as a color, or None.
pub fn hex_color(s: &str) -> Option<tok_core::styles::Color> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    let c = |sh: u32| ((v >> sh) & 0xff) as f32 / 255.0;
    Some(tok_core::styles::Color::Rgb { r: c(16), g: c(8), b: c(0) })
}

/// A line of free text on the title page.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct CoverLine {
    pub text: String,
    /// "top", "middle", "bottom", or "" for after the author's name.
    pub pos: String,
    /// Its size in points (0: the usual one).
    pub size: f32,
}

impl Cover {
    /// Whether any line of the title page was given a place on the page.
    pub fn placed(&self) -> bool {
        self.pos.values().any(|p| is_place(p)) || self.lines.iter().any(|l| is_place(&l.pos) && !l.text.trim().is_empty())
    }

    /// Where a field goes once some line has a place: as chosen, or the
    /// middle of the page (the place and year at its foot).
    pub fn place_of(&self, field: &str) -> &str {
        match self.pos.get(field).map(String::as_str) {
            Some(p) if is_place(p) => p,
            _ if field == "place" => "bottom",
            _ => "middle",
        }
    }
}

fn is_place(p: &str) -> bool {
    matches!(p, "top" | "middle" | "bottom")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Waiver {
    pub id: String,
    pub code: String,
    /// "page" | "part" | "book"
    pub scope: String,
    /// For page scope: the paragraph the page started with. Survives page
    /// renumbering (spec 6.2).
    pub anchor_paragraph: Option<String>,
    /// Hash of the text in the anchored paragraph when the waiver was given.
    pub anchor_hash: Option<u64>,
    pub part_id: Option<String>,
    pub reason: String,
    pub created: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReplaceRule {
    pub find: String,
    pub with: String,
    pub ignore_niqqud: bool,
}

/// Stamp of a font the layout depended on (spec 5.10: name, version, hash).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FontStamp {
    pub family: String,
    pub version: String,
    pub hash: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct UiMeta {
    pub template: String,
    pub design: Design,
    pub parts: HashMap<String, PartMeta>,
    pub cover: Cover,
    pub waivers: Vec<Waiver>,
    /// Proofreading items the user chose to ignore in this book.
    pub ignored: Vec<String>,
    /// Words the user added to this book's dictionary.
    pub dictionary: Vec<String>,
    pub replacements: Vec<ReplaceRule>,
    pub fonts: Vec<FontStamp>,
    pub engine_version: String,
    /// Design steps the user finished (spec 5.0).
    pub steps_done: Vec<String>,
    /// Pages in the last accepted layout, for the "before and after" notices.
    pub last_page_count: usize,
    pub last_page: usize,
    /// Text of a table of contents line typed by the user, by heading id.
    pub toc_overrides: HashMap<String, String>,
    /// Headings left out of the table of contents by hand.
    pub toc_hidden: Vec<String>,
    /// Paragraph tightness, by paragraph id: negative tightens (to lose a
    /// line), positive loosens (to gain one). One step = `layout::TIGHT_STEP`.
    pub par_tight: HashMap<String, i8>,
    /// Space around a paragraph (a heading, mostly) cut on its page only, by
    /// paragraph id: each step takes `layout::SPACE_STEP` of its space away.
    #[serde(default)]
    pub par_space: HashMap<String, i8>,
    /// Paragraphs marked in the editor to be numbered, when only marked
    /// paragraphs are (`Design::par_number_scope` "marked").
    #[serde(default)]
    pub par_numbered: Vec<String>,
    /// Pages (by their first paragraph) whose short columns may take as much
    /// extra space between lines and paragraphs as needed to end evenly.
    pub page_fill: Vec<String>,
    /// The settings of each table, by the id of its first row. A row with
    /// settings starts a table of its own (see `table`).
    #[serde(default)]
    pub tables: HashMap<String, crate::table::TableMeta>,
    /// The table in each footnote that has one, by the note's id (see
    /// `notebox`).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub note_tables: HashMap<String, crate::notebox::NoteTable>,
    /// Section ends (by the paragraph that closes the section) whose end
    /// ornament is left out: it would stand alone on a page of its own.
    pub end_orn_skip: Vec<String>,
    /// An ornament at every chapter opening (each heading 1), from the
    /// ornaments library, "before" or "after" the heading.
    pub chapter_orn: Option<crate::library::LibImg>,
    pub chapter_orn_pos: String,
    /// Its width, in percent of the heading's width (0: chosen by its shape).
    #[serde(default)]
    pub chapter_orn_size: f32,
    /// Space between it and the heading, in points.
    #[serde(default)]
    pub chapter_orn_gap: f32,
    /// Below the heading: under the lower headings that follow it at once
    /// too (a source line in brackets), not right under it.
    #[serde(default)]
    pub chapter_orn_group: bool,
    /// How many of those lower headings it goes under (0: all of them), so
    /// it may stand between two of them.
    #[serde(default)]
    pub chapter_orn_group_n: u8,
    /// The same for every heading 2 (that does not open a chapter): the
    /// ornament, "before" or "after" it, its width and its space to it.
    #[serde(default)]
    pub head2_orn: Option<crate::library::LibImg>,
    #[serde(default)]
    pub head2_orn_pos: String,
    #[serde(default)]
    pub head2_orn_size: f32,
    #[serde(default)]
    pub head2_orn_gap: f32,
    #[serde(default)]
    pub head2_orn_group: bool,
    #[serde(default)]
    pub head2_orn_group_n: u8,
    /// An ornament at the end of every section (חבורה), from the library.
    #[serde(default)]
    pub chapter_end_orn: Option<crate::library::LibImg>,
    /// The heading level that opens a section: 1 (each chapter) or 2.
    #[serde(default)]
    pub chapter_end_level: u8,
    /// Its width, in percent of the column (0: chosen by its shape).
    #[serde(default)]
    pub chapter_end_size: f32,
    /// Ornaments from the library on the notes' separator: in its middle,
    /// and at its two ends (see `Design::note_sep_mid`, `note_sep_ends`).
    #[serde(default)]
    pub note_sep_orn: Option<crate::library::LibImg>,
    #[serde(default)]
    pub note_sep_side_orn: Option<crate::library::LibImg>,
    /// The same, on the separator of the second stream (sources).
    #[serde(default)]
    pub note2_sep_orn: Option<crate::library::LibImg>,
    #[serde(default)]
    pub note2_sep_side_orn: Option<crate::library::LibImg>,
    /// An ornament from the library at each end of the running head's
    /// leader line (`Design::header_leader`), the left one mirrored.
    #[serde(default)]
    pub header_leader_orn: Option<crate::library::LibImg>,
    /// How a line runs on into that ornament (`libpack::join_profile`),
    /// taken from its drawing whenever the book's settings are synced.
    #[serde(skip)]
    pub header_leader_join: Vec<[f32; 2]>,
    /// An ornament under the title of the table of contents, from the
    /// library, and its width in percent of the column (0: by its shape).
    #[serde(default)]
    pub toc_orn: Option<crate::library::LibImg>,
    #[serde(default)]
    pub toc_orn_size: f32,
    /// The frame of a divider page and the ornament between the names on
    /// it, from the library (see `Design::divider_look`, `divider_sep`).
    #[serde(default)]
    pub divider_frame: Option<crate::library::LibImg>,
    #[serde(default)]
    pub divider_sep_orn: Option<crate::library::LibImg>,
    /// The index entries and how the index is set (see `bookindex`).
    #[serde(default)]
    pub index: crate::bookindex::BookIndex,
}

impl Default for UiMeta {
    fn default() -> Self {
        Self {
            template: "iyun".into(),
            design: Design::preset("iyun"),
            parts: HashMap::new(),
            cover: Cover::default(),
            waivers: Vec::new(),
            ignored: Vec::new(),
            dictionary: Vec::new(),
            replacements: Vec::new(),
            fonts: Vec::new(),
            engine_version: String::new(),
            steps_done: Vec::new(),
            last_page_count: 0,
            last_page: 0,
            toc_overrides: HashMap::new(),
            toc_hidden: Vec::new(),
            par_tight: HashMap::new(),
            par_space: HashMap::new(),
            par_numbered: Vec::new(),
            page_fill: Vec::new(),
            tables: HashMap::new(),
            note_tables: HashMap::new(),
            end_orn_skip: Vec::new(),
            chapter_orn: None,
            chapter_orn_pos: "before".into(),
            chapter_orn_size: 0.0,
            chapter_orn_gap: 0.0,
            chapter_orn_group: false,
            chapter_orn_group_n: 0,
            head2_orn: None,
            head2_orn_pos: "before".into(),
            head2_orn_size: 0.0,
            head2_orn_gap: 0.0,
            head2_orn_group: false,
            head2_orn_group_n: 0,
            chapter_end_orn: None,
            chapter_end_level: 1,
            chapter_end_size: 0.0,
            note_sep_orn: None,
            note_sep_side_orn: None,
            note2_sep_orn: None,
            note2_sep_side_orn: None,
            header_leader_orn: None,
            header_leader_join: Vec::new(),
            toc_orn: None,
            toc_orn_size: 0.0,
            divider_frame: None,
            divider_sep_orn: None,
            index: crate::bookindex::BookIndex::default(),
        }
    }
}

pub fn load(settings: &Option<serde_json::Value>) -> UiMeta {
    settings
        .as_ref()
        .and_then(|v| v.get("ui"))
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

pub fn store(settings: &mut Option<serde_json::Value>, meta: &UiMeta) {
    let mut obj = match settings.take() {
        Some(serde_json::Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    obj.insert("ui".into(), serde_json::to_value(meta).unwrap_or_default());
    *settings = Some(serde_json::Value::Object(obj));
}

/// Cheap, stable hash used to detect that the text under a waiver changed.
pub fn text_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
