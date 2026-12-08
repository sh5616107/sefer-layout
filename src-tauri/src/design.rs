//! The design of a book as a handful of plain numbers, and how it becomes
//! engine settings: paragraph styles, page geometry in `document_settings`.
//! A template (spec 5.2) is just a preset of these numbers.

use serde::{Deserialize, Serialize};
use tok_core::model::DocumentRoot;
use tok_core::overrides::PageBreakMode;
use tok_core::styles::{
    Color, ParagraphStyle, TextAlignment, FONT_WEIGHT_BOLD, FONT_WEIGHT_REGULAR,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Design {
    // Page (mm)
    pub page_w: f32,
    pub page_h: f32,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub margin_inner: f32,
    pub margin_outer: f32,
    // Body text
    pub body_font: String,
    pub body_size: f32,
    pub leading: f32,
    pub indent: f32,
    pub para_space: f32,
    pub align: String,
    // Headings: size pt per level, font weight bold, alignment
    pub head_font: String,
    pub head_sizes: [f32; 4],
    pub head_space_before: [f32; 4],
    pub head_space_after: [f32; 4],
    pub head_align: String,
    /// Per heading level (1 to 4); a missing entry falls back to the book-wide
    /// value above (`head_font`, `head_align`, bold).
    pub head_fonts: Vec<String>,
    pub head_aligns: Vec<String>,
    pub head_bold: Vec<bool>,
    /// Heading levels that span all the columns of the page.
    pub head_span: Vec<bool>,
    pub chapter_new_page: bool,
    /// Which side of the spread a chapter that starts a new page opens on:
    /// "" any page, "left" or "right" (a blank page is added when needed).
    pub chapter_side: String,
    // Columns for body parts
    pub columns: u8,
    /// Space between columns, in millimetres.
    pub gutter_mm: f32,
    pub column_rule: bool,
    /// Opening of a section: "off" | "bold" (first words bold) | "window"
    /// (first word large, with the lines beside it indented).
    pub opening: String,
    /// Which paragraphs open that way: "all" or "heading" (only after a heading).
    pub opening_scope: String,
    /// Size of the first word in points; 0 = automatic (window height / same as text).
    pub opening_size: f32,
    /// Centre the last line of every paragraph.
    pub last_line_center: bool,
    pub dropcap_lines: u8,
    pub dropcap_words: u8,
    /// Numbers at the start of the paragraphs of the running text:
    /// "off" | "hebrew" (א, ב... יא) | "digits" (1, 2, 3).
    pub par_numbers: String,
    /// How the number is written: "dot" (א.) | "paren" ((א)) | "plain" (א).
    pub par_number_form: String,
    /// Where the count starts again from one: "chapter" (every chapter
    /// heading) | "heading" (every heading of any level) | "book" (never).
    /// Every part of the book starts again too, unless "book".
    pub par_number_restart: String,
    pub par_number_bold: bool,
    /// Which paragraphs are numbered: "all" (every paragraph of text) or
    /// "marked" (only those marked in the editor, `UiMeta::par_numbered`).
    pub par_number_scope: String,
    // Footnotes
    pub note_size: f32,
    pub note_leading: f32,
    /// "digits" | "hebrew"
    pub note_marker: String,
    /// "book" | "chapter" | "page"
    pub note_restart: String,
    pub note_rule_ratio: f32,
    /// The separator above the notes (see `layout::add_note_rules`).
    /// Its line: "single" | "double" | "thickthin" | "thinthick" | "dotted" | "none".
    pub note_sep_line: String,
    /// Where it stands: "right" | "center" | "left" (its length is
    /// `note_rule_ratio` of the width; 1 spans the whole width).
    pub note_sep_pos: String,
    /// Line thickness in points.
    pub note_sep_weight: f32,
    /// What sits in its middle: "none" | "diamond" | "diamond_open" | "dot" |
    /// "three" | "text" | "orn" (`UiMeta::note_sep_orn`).
    pub note_sep_mid: String,
    /// The words in the middle, for "text".
    pub note_sep_text: String,
    /// What sits at its two ends: "none" | "diamond" | "dot" | "orn"
    /// (`UiMeta::note_sep_side_orn`, the left one mirrored).
    pub note_sep_ends: String,
    /// Height of the ornaments on it, in points.
    pub note_sep_orn_size: f32,
    pub note_allow_split: bool,
    /// Space between the body text and the footnote rule, in points.
    pub note_gap: f32,
    /// Extra space between two footnotes, in points (0 = none).
    pub note_space: f32,
    /// Largest part of the page the footnotes may take, in percent: "40"
    /// .. "70", or "none" (no limit; the page keeps four lines of text).
    pub note_max: String,
    /// The number at the start of each footnote: same size as the note text,
    /// bold, with a dot right after it ("א."), instead of a small raised number.
    pub note_marker_inline: bool,
    /// Size in points of the text inside each kind of bracket, brackets
    /// included (0 = same as the text): ( ), [ ], { }. Footnotes get the same
    /// ratio to their own size.
    pub paren_size: f32,
    pub bracket_size: f32,
    pub brace_size: f32,
    // Running header
    pub header_on: bool,
    /// "chapter" | "book" | "part" | "none"
    pub header_recto: String,
    pub header_verso: String,
    pub header_rule: bool,
    /// A thin line on the running head's baseline, filling the space between
    /// its parts: the head and the folio, or the places of a template.
    pub header_leader: bool,
    /// Height in points of the ornaments at the leader's ends (0: 10).
    pub header_leader_orn_size: f32,
    /// Running head templates for "custom" (right-hand page, left-hand page):
    /// free text with {ספר} {מחבר} {חלק} {פרק} {סעיף}; *words* are set
    /// larger and bold.
    pub header_right_tpl: String,
    pub header_left_tpl: String,
    /// Running head type: size in points (0: a little below the body),
    /// font ("": the body font), bold, and how much larger *words* are.
    pub header_size: f32,
    pub header_font: String,
    pub header_bold: bool,
    /// The books in the index of sources: their font ("": the headings'),
    /// bold, and size in points (0: a little larger than the entries).
    pub index_book_font: String,
    pub index_book_bold: bool,
    pub index_book_size: f32,
    pub header_big: f32,
    /// "center" | "inner" | "outer"
    pub header_align: String,
    /// The running head also on a page that opens a chapter.
    pub header_on_openers: bool,
    /// "outer" | "center" | "inner" | "none"
    pub folio: String,
    pub folio_bottom: bool,
    /// Geresh / gershayim in Hebrew page numbers (י״ב). Off: plain letters (יב).
    pub folio_marks: bool,
    /// Bound on the right, as a Hebrew book: odd pages are left-hand pages,
    /// even pages right-hand ones.
    pub binding_right: bool,
    // Table of contents
    pub toc_depth: u8,
    /// "dots" | "line" | "none"
    pub toc_leader: String,
    pub toc_columns: u8,
    /// The words at the head of the table of contents ("": "תוכן העניינים"),
    /// and their size in points (0: 20).
    pub toc_title: String,
    pub toc_title_size: f32,
    /// Fonts of the table of contents: its lines ("": the body font) and the
    /// words at its head ("": the headings font).
    pub toc_font: String,
    pub toc_title_font: String,
    /// How each heading style shows in the table of contents, by style id.
    /// A style with no entry here takes `TocStyle` defaults (see `toc_style`).
    pub toc_styles: Vec<TocStyle>,
    // Layout profile: "strict" | "balanced" | "loose"
    pub profile: String,
    /// Heading styles of the user's own, beside the four levels: a Word
    /// style such as "כותרת חבורה" keeps its name and its look.
    pub extra_heads: Vec<HeadStyle>,
    // Divider (חוצץ) pages
    /// "name": the section's name alone; "list": the names of all the
    /// book's sections, this one in full ink and the others faded.
    pub divider_mode: String,
    /// A title over the names (the book's name, or `divider_title_text`).
    pub divider_title: bool,
    pub divider_title_text: String,
    /// The frame around it: "none", a drawn look ("soft", "classic",
    /// "ornate", "gate", "rules") or "img" (`UiMeta::divider_frame`).
    pub divider_look: String,
    /// The frame's width, in percent of the text block and its margin.
    pub divider_frame_width: f32,
    /// The frame runs off the foot of the page, like a tab.
    pub divider_bleed: bool,
    /// Between the names: "none", "line", "flourish" or "orn"
    /// (`UiMeta::divider_sep_orn`), and its width in percent of the names' width.
    pub divider_sep: String,
    pub divider_sep_size: f32,
    /// How light the other sections' names are, in percent (0 black, 100 white).
    pub divider_dim: f32,
    /// Size of the names in the list, in points (0: by the divider's style,
    /// made smaller if they do not fit).
    pub divider_list_size: f32,
    /// Text styles: the quote, and the user's own and Word's beside it. Each
    /// holds only what differs from the body text (see `TextStyle`).
    #[serde(default = "TextStyle::legacy_quote")]
    pub quote: TextStyle,
    pub text_styles: Vec<TextStyle>,
    /// 0: a book from before text styles could be designed; on opening, its
    /// quote gets the look it had and its Word styles enter the list
    /// (`adopt_text_styles`).
    #[serde(default)]
    pub text_styles_v: u8,
    /// The font of the notes ("": the body font).
    pub note_font: String,
    /// The second stream of footnotes (sources), set in its own band under
    /// the first: notes with the paragraph style `NOTE2`.
    pub note2: Note2,
    /// The text of tables: its font ("": the body's) and size in points (0:
    /// a little smaller than the body).
    pub table_font: String,
    pub table_size: f32,
}

/// The paragraph style of a note of the second stream (sources); a note of
/// the first stream has "note".
pub const NOTE2: &str = "note2";

/// The separator above a band of footnotes (see `layout::add_note_rules`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NoteSep {
    /// "single" | "double" | "thickthin" | "thinthick" | "dotted" | "none".
    pub line: String,
    /// "right" | "center" | "left".
    pub pos: String,
    /// Its length, as a part of the text block's width.
    pub ratio: f32,
    /// Line thickness in points.
    pub weight: f32,
    /// "none" | "diamond" | "diamond_open" | "dot" | "three" | "text" | "orn".
    pub mid: String,
    /// The words in the middle, for "text".
    pub text: String,
    /// "none" | "diamond" | "dot" | "orn" | "orn1".
    pub ends: String,
    /// Height of the ornaments on it, in points.
    pub orn_size: f32,
}

impl Default for NoteSep {
    fn default() -> Self {
        Self {
            line: "single".into(),
            pos: "right".into(),
            ratio: 0.25,
            weight: 0.5,
            mid: "none".into(),
            text: String::new(),
            ends: "none".into(),
            orn_size: 10.0,
        }
    }
}

impl NoteSep {
    /// The plain short rule (drawn as a page rule).
    pub fn plain(&self) -> bool {
        self.line == "single" && self.mid == "none" && self.ends == "none"
    }

    /// Height of the band it takes beyond a plain rule, in points: the room
    /// its middle and its ends need. `text_size`: the notes' size, for words.
    pub fn band(&self, text_size: f32) -> f32 {
        let w = self.weight.clamp(0.1, 4.0);
        let mut h: f32 = match self.line.as_str() {
            "double" | "thickthin" | "thinthick" => w * 5.0,
            "none" => 0.0,
            _ => w,
        };
        let shape = 4.0 + w * 2.0;
        let orn = self.orn_size.clamp(3.0, 60.0);
        h = h.max(match self.mid.as_str() {
            "diamond" | "diamond_open" | "dot" | "three" => shape,
            "text" if !self.text.trim().is_empty() => text_size * 1.15,
            "orn" => orn,
            _ => 0.0,
        });
        h = h.max(match self.ends.as_str() {
            "diamond" | "dot" => shape * 0.8,
            "orn" | "orn1" => orn,
            _ => 0.0,
        });
        if self.plain() { 0.0 } else { h }
    }
}

/// The second stream of footnotes: its own numbers, letters and separator.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Note2 {
    pub size: f32,
    pub leading: f32,
    /// "": the first stream's font.
    pub font: String,
    /// "digits" | "hebrew"
    pub marker: String,
    /// "book" | "chapter" | "page"
    pub restart: String,
    /// The number at the start of the note bold, full size, with a dot.
    pub marker_inline: bool,
    pub sep: NoteSep,
}

impl Default for Note2 {
    fn default() -> Self {
        Self {
            size: 8.5,
            leading: 10.9,
            font: String::new(),
            marker: "hebrew".into(),
            restart: "page".into(),
            marker_inline: true,
            sep: NoteSep::default(),
        }
    }
}

/// A style the design makes for the pages it builds (title page, table of
/// contents, running head, dividers), never one the text is written in.
pub fn is_generated_style(id: &str) -> bool {
    id.starts_with("toc-") || id.starts_with("cover-") || id.starts_with("index-") || matches!(id, "header" | "part-title" | "divider" | "copyright")
}

/// A style of running text (not a heading). Every setting left empty, zero
/// or `None` is taken from the body text whenever the book is laid out, so
/// a change in the body reaches it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct TextStyle {
    pub id: String,
    pub name: String,
    /// Came from a Word file.
    pub word: bool,
    pub font: String,
    /// Points; 0: the body's size. A fixed number, it does not follow the body.
    pub size: f32,
    pub bold: bool,
    /// Points; 0: by the size, as the body's line is to its size.
    pub leading: f32,
    pub space_before: Option<f32>,
    pub space_after: Option<f32>,
    pub indent: Option<f32>,
    /// Indents from the right and the left, in points.
    pub indent_start: f32,
    pub indent_end: f32,
    /// "": the body's; "justify" | "right" | "center" | "left".
    pub align: String,
    pub center_last: Option<bool>,
    /// Spans all the columns of a part set in several.
    pub span: bool,
    /// Counted in the numbering of paragraphs, like the body.
    pub numbered: bool,
}

impl TextStyle {
    /// The quote as books had it before it could be designed; its size and
    /// line are filled in from the body on opening.
    pub fn legacy_quote() -> Self {
        Self {
            id: "quote".into(),
            name: "ציטוט".into(),
            space_before: Some(2.0),
            space_after: Some(6.0),
            indent: Some(0.0),
            indent_start: 18.0,
            indent_end: 18.0,
            center_last: Some(false),
            ..Default::default()
        }
    }

    /// The quote of a new design: a little smaller than its body.
    pub fn quote_for(body_size: f32, leading: f32) -> Self {
        Self { size: body_size - 0.5, leading: leading - 1.0, ..Self::legacy_quote() }
    }

    /// A new style of the user's own that looks like the body text.
    pub fn plain(id: &str, name: &str) -> Self {
        Self { id: id.into(), name: name.into(), numbered: true, ..Default::default() }
    }

    /// The paragraph style it makes over the body text `body`.
    pub fn style(&self, body: &ParagraphStyle) -> ParagraphStyle {
        let size = if self.size > 0.0 { self.size } else { body.font_size_pt };
        let line = if self.leading > 0.0 {
            self.leading
        } else if (size - body.font_size_pt).abs() < 0.01 {
            body.line_height_pt
        } else {
            (body.line_height_pt * size / body.font_size_pt.max(1.0) * 2.0).round() / 2.0
        };
        ParagraphStyle {
            id: self.id.clone(),
            name: self.name.clone(),
            font_family: if self.font.is_empty() { body.font_family.clone() } else { self.font.clone() },
            font_weight: if self.bold { FONT_WEIGHT_BOLD } else { body.font_weight },
            font_size_pt: size,
            line_height_pt: line,
            space_before_pt: self.space_before.unwrap_or(body.space_before_pt),
            space_after_pt: self.space_after.unwrap_or(body.space_after_pt),
            first_line_indent_pt: self.indent.unwrap_or(body.first_line_indent_pt),
            indent_start_pt: self.indent_start,
            indent_end_pt: self.indent_end,
            alignment: if self.align.is_empty() { body.alignment } else { Design::align(&self.align) },
            center_last_line: self.center_last.unwrap_or(body.center_last_line),
            column_span: if self.span {
                tok_core::styles::ColumnSpanMode::SpanAllColumns
            } else {
                tok_core::styles::ColumnSpanMode::SingleColumn
            },
            ..body.clone()
        }
    }

    /// What `s` holds beyond the body `body`, as a text style.
    pub fn differences(s: &ParagraphStyle, body: &ParagraphStyle) -> Self {
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        let mut t = Self { id: s.id.clone(), name: if s.name.trim().is_empty() { s.id.clone() } else { s.name.clone() }, ..Default::default() };
        if s.font_family != body.font_family {
            t.font = s.font_family.clone();
        }
        if !near(s.font_size_pt, body.font_size_pt) {
            t.size = s.font_size_pt;
        }
        t.bold = s.font_weight >= FONT_WEIGHT_BOLD && body.font_weight < FONT_WEIGHT_BOLD;
        if !near(t.style(body).line_height_pt, s.line_height_pt) {
            t.leading = s.line_height_pt;
        }
        t.space_before = (!near(s.space_before_pt, body.space_before_pt)).then_some(s.space_before_pt);
        t.space_after = (!near(s.space_after_pt, body.space_after_pt)).then_some(s.space_after_pt);
        t.indent = (!near(s.first_line_indent_pt, body.first_line_indent_pt)).then_some(s.first_line_indent_pt);
        t.indent_start = s.indent_start_pt;
        t.indent_end = s.indent_end_pt;
        if s.alignment != body.alignment {
            t.align = match s.alignment {
                TextAlignment::Center => "center",
                TextAlignment::Right => "right",
                TextAlignment::Left => "left",
                TextAlignment::Justified => "justify",
            }
            .into();
        }
        t.center_last = (s.center_last_line != body.center_last_line).then_some(s.center_last_line);
        t.span = s.column_span == tok_core::styles::ColumnSpanMode::SpanAllColumns;
        t
    }
}

/// How the headings of one style show in the table of contents.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TocStyle {
    /// The heading style id ("h1", "h1-…").
    pub style: String,
    /// Listed in the table of contents.
    pub show: bool,
    /// With the leader and the page number; without, the line is set alone
    /// (an author's name over the title of his piece, the name of a section).
    pub page: bool,
    /// Size in points (0: the body size).
    pub size: f32,
    pub bold: bool,
    /// Indent from the right in points (negative: by its level).
    pub indent: f32,
}

impl Default for TocStyle {
    fn default() -> Self {
        Self { style: String::new(), show: true, page: true, size: 0.0, bold: false, indent: -1.0 }
    }
}

/// A named heading style at one of the four levels. Its id is
/// `h{level}-…`, so everything that asks "is this a heading, and at what
/// depth" reads it from the id alone (see `book::heading_depth`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HeadStyle {
    pub id: String,
    pub name: String,
    /// Opens a chapter: a new page when chapters start on one, the chapter
    /// ornament, the chapter in the running head, notes restart.
    pub chapter: bool,
    /// Listed in the table of contents and the running head.
    pub in_toc: bool,
    pub font: String,
    pub size: f32,
    pub align: String,
    pub bold: bool,
    pub space_before: f32,
    pub space_after: f32,
    pub span: bool,
}

impl Default for HeadStyle {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            chapter: false,
            in_toc: true,
            font: String::new(),
            size: 0.0,
            align: String::new(),
            bold: true,
            space_before: 0.0,
            space_after: 0.0,
            span: false,
        }
    }
}

impl TocStyle {
    pub fn size_pt(&self, body: f32) -> f32 {
        if self.size > 0.0 { self.size.clamp(5.0, 40.0) } else { body }
    }

    pub fn indent_pt(&self, id: &str) -> f32 {
        if self.indent >= 0.0 {
            self.indent.min(200.0)
        } else {
            14.0 * f32::from(crate::book::heading_depth(id).unwrap_or(1).saturating_sub(1))
        }
    }
}

impl HeadStyle {
    pub fn level(&self) -> u8 {
        crate::book::heading_depth(&self.id).unwrap_or(1)
    }
}

impl Default for Design {
    fn default() -> Self {
        Self::preset("iyun")
    }
}

impl Design {
    /// The width of the text block, in points: the page less its margins.
    pub fn content_width_pt(&self) -> f32 {
        mm_to_pt(self.page_w - self.margin_inner - self.margin_outer).max(1.0)
    }

    /// Whether the notes' separator is the plain short rule (drawn as a page
    /// rule, as before there were other kinds).
    pub fn note_sep_plain(&self) -> bool {
        self.note_sep().plain()
    }

    /// The separator above the first stream of footnotes.
    pub fn note_sep(&self) -> NoteSep {
        NoteSep {
            line: self.note_sep_line.clone(),
            pos: self.note_sep_pos.clone(),
            ratio: self.note_rule_ratio,
            weight: self.note_sep_weight,
            mid: self.note_sep_mid.clone(),
            text: self.note_sep_text.clone(),
            ends: self.note_sep_ends.clone(),
            orn_size: self.note_sep_orn_size,
        }
    }

    /// Space between the two bands of footnotes, in points: like the one
    /// above the first band, with the second band's separator.
    pub fn note2_gap(&self) -> f32 {
        self.note_gap.max(0.0) + 3.0 + self.note2.sep.band(self.note2.size)
    }

    /// Height of the band the notes' separator takes beyond a plain rule, in
    /// points: the room its middle and its ends need.
    /// The part of the page the footnotes may take (1.0 = no limit).
    pub fn note_max_ratio(&self) -> f32 {
        self.note_max.parse::<f32>().map_or(1.0, |v| (v / 100.0).clamp(0.2, 1.0))
    }

    pub fn note_sep_band(&self) -> f32 {
        self.note_sep().band(self.note_size)
    }

    pub fn preset(id: &str) -> Self {
        let mut d = Self {
            page_w: 170.0,
            page_h: 240.0,
            margin_top: 27.0,
            margin_bottom: 27.0,
            margin_inner: 20.0,
            margin_outer: 20.0,
            body_font: "Frank Ruhl Libre".into(),
            body_size: 11.0,
            leading: 15.0,
            indent: 0.0,
            para_space: 4.0,
            align: "justify".into(),
            head_font: "Frank Ruhl Libre".into(),
            head_sizes: [20.0, 15.0, 12.5, 11.0],
            head_space_before: [30.0, 18.0, 12.0, 8.0],
            head_space_after: [14.0, 8.0, 5.0, 3.0],
            head_align: "center".into(),
            head_fonts: Vec::new(),
            head_aligns: Vec::new(),
            head_bold: Vec::new(),
            head_span: vec![true, false, false, false],
            chapter_new_page: true,
            chapter_side: String::new(),
            columns: 1,
            gutter_mm: 7.5,
            column_rule: false,
            opening: "window".into(),
            opening_scope: "all".into(),
            opening_size: 0.0,
            last_line_center: true,
            dropcap_lines: 2,
            dropcap_words: 1,
            par_numbers: "off".into(),
            par_number_form: "dot".into(),
            par_number_restart: "chapter".into(),
            par_number_bold: true,
            par_number_scope: "all".into(),
            note_size: 9.0,
            note_leading: 11.5,
            note_marker: "digits".into(),
            note_restart: "page".into(),
            note_rule_ratio: 0.25,
            note_sep_line: "single".into(),
            note_sep_pos: "right".into(),
            note_sep_weight: 0.5,
            note_sep_mid: "none".into(),
            note_sep_text: String::new(),
            note_sep_ends: "none".into(),
            note_sep_orn_size: 10.0,
            note_allow_split: true,
            note_gap: 6.0,
            note_space: 0.0,
            note_max: "none".into(),
            note_marker_inline: true,
            paren_size: 0.0,
            bracket_size: 0.0,
            brace_size: 0.0,
            header_on: true,
            header_recto: "chapter".into(),
            header_verso: "book".into(),
            header_rule: true,
            header_leader: false,
            header_leader_orn_size: 0.0,
            header_right_tpl: String::new(),
            header_left_tpl: String::new(),
            header_size: 0.0,
            header_font: String::new(),
            header_bold: false,
            index_book_font: String::new(),
            index_book_bold: true,
            index_book_size: 0.0,
            header_big: 1.6,
            header_align: "center".into(),
            header_on_openers: false,
            folio: "outer".into(),
            folio_bottom: false,
            folio_marks: false,
            binding_right: true,
            toc_depth: 2,
            toc_leader: "dots".into(),
            toc_columns: 1,
            toc_title: String::new(),
            toc_font: String::new(),
            toc_title_font: String::new(),
            toc_title_size: 0.0,
            toc_styles: Vec::new(),
            profile: "balanced".into(),
            extra_heads: Vec::new(),
            divider_mode: "name".into(),
            divider_title: false,
            divider_title_text: String::new(),
            divider_look: "none".into(),
            divider_frame_width: 100.0,
            divider_bleed: false,
            divider_sep: "line".into(),
            divider_sep_size: 55.0,
            divider_dim: 78.0,
            divider_list_size: 0.0,
            quote: TextStyle::legacy_quote(),
            text_styles: Vec::new(),
            text_styles_v: 1,
            note_font: String::new(),
            note2: Note2::default(),
            table_font: String::new(),
            table_size: 0.0,
        };
        match id {
            "shut" => {
                d.page_w = 150.0;
                d.page_h = 210.0;
                d.head_align = "right".into();
                d.head_sizes = [17.0, 13.5, 12.0, 11.0];
                d.head_space_before = [20.0, 14.0, 10.0, 8.0];
                d.opening = "window".into();
                d.dropcap_lines = 2;
                d.chapter_new_page = false;
                d.header_recto = "chapter".into();
            }
            "perush" => {
                d.page_w = 170.0;
                d.page_h = 240.0;
                d.columns = 2;
                d.body_size = 10.0;
                d.leading = 13.0;
                d.head_sizes = [18.0, 13.0, 11.5, 10.0];
                d.note_size = 8.5;
            }
            "kuntres" => {
                d.page_w = 148.0;
                d.page_h = 210.0;
                d.margin_top = 15.0;
                d.margin_bottom = 17.0;
                d.margin_inner = 17.0;
                d.margin_outer = 12.0;
                d.body_size = 10.0;
                d.leading = 13.0;
                d.head_sizes = [16.0, 12.5, 11.0, 10.0];
                d.head_space_before = [18.0, 12.0, 9.0, 6.0];
                d.chapter_new_page = false;
                d.note_size = 8.5;
                d.note_leading = 10.5;
            }
            "kis" => {
                d.page_w = 120.0;
                d.page_h = 170.0;
                d.margin_top = 12.0;
                d.margin_bottom = 14.0;
                d.margin_inner = 14.0;
                d.margin_outer = 10.0;
                d.body_size = 9.5;
                d.leading = 12.0;
                d.head_sizes = [14.0, 11.5, 10.0, 9.5];
                d.head_space_before = [14.0, 10.0, 8.0, 6.0];
                d.head_space_after = [8.0, 5.0, 3.0, 2.0];
                d.chapter_new_page = false;
                d.note_size = 8.0;
                d.note_leading = 10.0;
            }
            _ => {}
        }
        // A centred last line suits narrow columns; across a full page it looks out of place.
        d.last_line_center = d.columns > 1;
        d.quote = TextStyle::quote_for(d.body_size, d.leading);
        d
    }

    fn weight(bold: bool) -> u16 {
        if bold {
            FONT_WEIGHT_BOLD
        } else {
            FONT_WEIGHT_REGULAR
        }
    }

    fn align(s: &str) -> TextAlignment {
        match s {
            "center" => TextAlignment::Center,
            "right" => TextAlignment::Right,
            "left" => TextAlignment::Left,
            _ => TextAlignment::Justified,
        }
    }

    /// Orphan/widow control follows the layout profile (spec 5.8): how many
    /// lines of a paragraph cut by a page or column end stay on each side.
    /// Strict keeps three, balanced two, flexible allows a single line. A
    /// heading is kept with the text after it in every profile.
    fn lines_control(&self) -> u8 {
        match self.profile.as_str() {
            "strict" => 3,
            "loose" => 1,
            _ => 2,
        }
    }

    /// The fixed set of styles every book has (spec 5.9, "base group").
    pub fn base_styles(&self) -> Vec<ParagraphStyle> {
        let ctl = self.lines_control();
        let mut body = ParagraphStyle {
            id: "body".into(),
            name: "גוף הטקסט".into(),
            font_family: self.body_font.clone(),
            font_size_pt: self.body_size,
            line_height_pt: self.leading,
            space_after_pt: self.para_space,
            first_line_indent_pt: self.indent,
            alignment: Self::align(&self.align),
            orphan_control: ctl,
            widow_control: ctl,
            ..Default::default()
        };
        body.keep_with_next = false;
        body.center_last_line = self.last_line_center;

        let mut opening = body.clone();
        opening.id = "opening".into();
        opening.name = "פסקה פותחת".into();
        // The first paragraph after a heading is not indented; when every
        // paragraph opens this way, they keep the indent like any other.
        if self.opening_scope != "all" {
            opening.first_line_indent_pt = 0.0;
        }
        opening.center_last_line = self.last_line_center;
        if self.opening == "window" {
            let n = self.dropcap_lines.clamp(2, 5);
            opening.hang_first_word_lines = n;
            // A column never ends on the opening or inside its window: the
            // first line, the window and at least one full line stay together.
            opening.orphan_control = n + 1;
            opening.widow_control = 2;
        }

        let mut styles = vec![body, opening];
        let names = ["כותרת 1", "כותרת 2", "כותרת 3", "כותרת 4"];
        for i in 0..4 {
            let font = self.head_fonts.get(i).filter(|f| !f.is_empty()).unwrap_or(&self.head_font);
            let align = self.head_aligns.get(i).filter(|a| !a.is_empty()).unwrap_or(&self.head_align);
            let mut h = ParagraphStyle {
                id: format!("h{}", i + 1),
                name: names[i].into(),
                font_family: font.clone(),
                font_weight: Self::weight(self.head_bold.get(i).copied().unwrap_or(true)),
                font_size_pt: self.head_sizes[i],
                line_height_pt: (self.head_sizes[i] * 1.3).round(),
                space_before_pt: self.head_space_before[i],
                space_after_pt: self.head_space_after[i],
                alignment: Self::align(align),
                keep_with_next: true,
                orphan_control: ctl,
                widow_control: ctl,
                ..Default::default()
            };
            if self.head_span.get(i).copied().unwrap_or(false) {
                h.column_span = tok_core::styles::ColumnSpanMode::SpanAllColumns;
            }
            if i == 0 && self.chapter_new_page {
                h.break_before = self.chapter_break();
            }
            styles.push(h);
        }

        for e in &self.extra_heads {
            let i = usize::from(e.level().clamp(1, 4) - 1);
            let level = styles.iter().find(|s| s.id == format!("h{}", i + 1)).cloned().unwrap_or_default();
            let font = if e.font.is_empty() { level.font_family.clone() } else { e.font.clone() };
            let size = if e.size > 0.0 { e.size } else { level.font_size_pt };
            let mut h = ParagraphStyle {
                id: e.id.clone(),
                name: e.name.clone(),
                font_family: font,
                font_weight: Self::weight(e.bold),
                font_size_pt: size,
                line_height_pt: (size * 1.3).round(),
                space_before_pt: e.space_before,
                space_after_pt: e.space_after,
                alignment: if e.align.is_empty() { level.alignment } else { Self::align(&e.align) },
                column_span: if e.span {
                    tok_core::styles::ColumnSpanMode::SpanAllColumns
                } else {
                    tok_core::styles::ColumnSpanMode::SingleColumn
                },
                break_before: PageBreakMode::default(),
                ..level
            };
            if e.chapter && self.chapter_new_page {
                h.break_before = self.chapter_break();
            }
            styles.push(h);
        }

        // Text styles: what they hold over the body, the rest from it.
        let body = styles[0].clone();
        styles.push(TextStyle { id: "quote".into(), name: "ציטוט".into(), ..self.quote.clone() }.style(&body));
        for t in &self.text_styles {
            styles.push(t.style(&body));
        }
        // The text of tables: a little smaller than the body unless set, no indent.
        let tsize = if self.table_size > 0.0 { self.table_size } else { ((body.font_size_pt * 0.9) * 2.0).round() / 2.0 };
        styles.push(ParagraphStyle {
            id: crate::table::TABLE.into(),
            name: "טבלה".into(),
            font_family: if self.table_font.is_empty() { body.font_family.clone() } else { self.table_font.clone() },
            font_size_pt: tsize,
            line_height_pt: (body.line_height_pt * tsize / body.font_size_pt.max(1.0) * 2.0).round() / 2.0,
            first_line_indent_pt: 0.0,
            space_before_pt: 0.0,
            space_after_pt: 0.0,
            column_span: tok_core::styles::ColumnSpanMode::SingleColumn,
            ..body.clone()
        });
        styles.push(ParagraphStyle {
            id: "note".into(),
            name: "הערה".into(),
            font_family: if self.note_font.is_empty() { self.body_font.clone() } else { self.note_font.clone() },
            font_size_pt: self.note_size,
            line_height_pt: self.note_leading,
            space_after_pt: 1.0,
            alignment: Self::align(&self.align),
            orphan_control: 1,
            widow_control: 1,
            ..Default::default()
        });
        styles.push(ParagraphStyle {
            id: NOTE2.into(),
            name: "הערת מקור".into(),
            font_family: [&self.note2.font, &self.note_font, &self.body_font].into_iter().find(|f| !f.is_empty()).cloned().unwrap_or_default(),
            font_size_pt: self.note2.size,
            line_height_pt: self.note2.leading,
            space_after_pt: 1.0,
            alignment: Self::align(&self.align),
            orphan_control: 1,
            widow_control: 1,
            ..Default::default()
        });

        // Generated pages: cover and table of contents.
        let centered = |id: &str, name: &str, size: f32, bold: bool, before: f32, after: f32| {
            ParagraphStyle {
                id: id.into(),
                name: name.into(),
                font_family: self.head_font.clone(),
                font_weight: Self::weight(bold),
                font_size_pt: size,
                line_height_pt: (size * 1.3).round(),
                space_before_pt: before,
                space_after_pt: after,
                alignment: TextAlignment::Center,
                ..Default::default()
            }
        };
        styles.push(centered("cover-title", "שער: שם הספר", 34.0, true, 90.0, 14.0));
        styles.push(centered("cover-sub", "שער: כותרת משנה", 17.0, false, 0.0, 14.0));
        styles.push(centered("cover-author", "שער: מחבר", 18.0, true, 60.0, 6.0));
        styles.push(centered("cover-place", "שער: מקום ושנה", 12.0, false, 100.0, 4.0));
        styles.push(centered("cover-free", "שער: טקסט חופשי", 14.0, false, 12.0, 4.0));
        styles.push(centered("part-title", "כותרת חלק", 20.0, true, 20.0, 18.0));
        // A divider between the sections of the running text: the section's
        // name on a page of its own (see `layout::set_dividers`).
        styles.push(ParagraphStyle {
            keep_with_next: true,
            column_span: tok_core::styles::ColumnSpanMode::SpanAllColumns,
            first_line_indent_pt: 0.0,
            ..centered(crate::layout::DIVIDER, "חוצץ (שם המדור בעמוד לבד)", (self.head_sizes.first().copied().unwrap_or(20.0) * 1.3).round(), true, 0.0, 0.0)
        });
        // The back of the title page: small, centered, in the body font.
        let small = ((self.body_size * 0.85) * 2.0).round() / 2.0;
        styles.push(ParagraphStyle {
            id: "copyright".into(),
            name: "גב השער".into(),
            font_family: self.body_font.clone(),
            font_size_pt: small,
            line_height_pt: (small * 1.45).round(),
            space_after_pt: 2.0,
            alignment: TextAlignment::Center,
            ..Default::default()
        });
        let mut toc_title = centered("toc-title", "כותרת תוכן העניינים", self.toc_title_size_pt(), true, 10.0, 16.0);
        if !self.toc_title_font.is_empty() {
            toc_title.font_family = self.toc_title_font.clone();
        }
        let toc_title_style = toc_title.clone();
        styles.push(toc_title);
        let toc_font = if self.toc_font.is_empty() { self.body_font.clone() } else { self.toc_font.clone() };
        // One style per heading style for its lines in the table of contents.
        for id in self.head_style_ids() {
            let t = self.toc_style(&id);
            let size = t.size_pt(self.body_size);
            let lead = (self.leading * size / self.body_size.max(1.0)).max(size * 1.2).round();
            let before = if !t.page { 6.0 } else if crate::book::heading_depth(&id) == Some(1) { 4.0 } else { 0.0 };
            styles.push(ParagraphStyle {
                id: format!("toc-{id}"),
                name: format!("תוכן עניינים: {}", self.head_name(&id)),
                font_family: toc_font.clone(),
                font_weight: Self::weight(t.bold),
                font_size_pt: size,
                line_height_pt: lead,
                space_before_pt: before,
                indent_start_pt: t.indent_pt(&id),
                alignment: TextAlignment::Right,
                color: Color::default(),
                // A line set alone, without a page number ("סימן א" over the
                // subject), stays on the page of the line it heads.
                keep_with_next: !t.page,
                ..Default::default()
            });
        }
        for (i, (indent, bold)) in [(0.0f32, true), (14.0, false), (28.0, false)].iter().enumerate() {
            styles.push(ParagraphStyle {
                id: format!("toc-{}", i + 1),
                name: format!("תוכן עניינים {}", i + 1),
                font_family: toc_font.clone(),
                font_weight: Self::weight(*bold),
                font_size_pt: self.body_size,
                line_height_pt: self.leading,
                space_before_pt: if i == 0 { 4.0 } else { 0.0 },
                indent_start_pt: *indent,
                alignment: TextAlignment::Right,
                color: Color::default(),
                ..Default::default()
            });
        }
        // The index (see `bookindex`): its title as the table of contents',
        // a letter over each group of entries, and the entries in the body
        // font, a long one running on indented under its first line.
        let mut index_title = toc_title_style.clone();
        index_title.id = crate::bookindex::TITLE_STYLE.into();
        index_title.name = "כותרת המפתח".into();
        index_title.column_span = tok_core::styles::ColumnSpanMode::SpanAllColumns;
        styles.push(index_title);
        styles.push(ParagraphStyle {
            id: crate::bookindex::LETTER_STYLE.into(),
            name: "מפתח: אות".into(),
            font_family: if self.head_font.is_empty() { self.body_font.clone() } else { self.head_font.clone() },
            font_weight: 700,
            font_size_pt: (self.body_size * 1.25).round(),
            line_height_pt: self.leading,
            space_before_pt: (self.leading * 0.6).round(),
            space_after_pt: 2.0,
            alignment: TextAlignment::Center,
            keep_with_next: true,
            ..Default::default()
        });
        for (id, name, indent) in [(crate::bookindex::ENTRY_STYLE, "מפתח: ערך", 0.0f32), (crate::bookindex::SUB_STYLE, "מפתח: תת-ערך", 12.0)] {
            styles.push(ParagraphStyle {
                id: id.into(),
                name: name.into(),
                font_family: toc_font.clone(),
                font_weight: 400,
                font_size_pt: self.body_size,
                line_height_pt: self.leading,
                indent_start_pt: indent + 12.0,
                first_line_indent_pt: -12.0,
                alignment: TextAlignment::Right,
                color: Color::default(),
                ..Default::default()
            });
        }
        // A book in the index of sources, over its places: bold, in the
        // headings' font, kept with the first of them.
        let book_font = if !self.index_book_font.is_empty() {
            self.index_book_font.clone()
        } else if self.head_font.is_empty() {
            self.body_font.clone()
        } else {
            self.head_font.clone()
        };
        styles.push(ParagraphStyle {
            id: crate::bookindex::BOOK_STYLE.into(),
            name: "מפתח מקורות: ספר".into(),
            font_family: book_font,
            font_weight: Self::weight(self.index_book_bold),
            font_size_pt: if self.index_book_size > 0.0 { self.index_book_size } else { (self.body_size * 1.1 * 2.0).round() / 2.0 },
            line_height_pt: self.leading,
            space_before_pt: (self.leading * 0.5).round(),
            alignment: TextAlignment::Right,
            keep_with_next: true,
            color: Color::default(),
            ..Default::default()
        });
        styles.push(ParagraphStyle {
            id: "header".into(),
            name: "כותרת עליונה".into(),
            font_family: if self.header_font.is_empty() { self.body_font.clone() } else { self.header_font.clone() },
            font_weight: Self::weight(self.header_bold),
            font_size_pt: if self.header_size > 0.0 { self.header_size } else { (self.body_size - 1.5).max(7.0) },
            line_height_pt: self.leading,
            alignment: TextAlignment::Center,
            ..Default::default()
        });
        styles
    }

    /// The extra heading style with this id.
    pub fn extra_head(&self, id: &str) -> Option<&HeadStyle> {
        self.extra_heads.iter().find(|e| e.id == id)
    }

    /// Whether paragraphs of this style open a chapter: heading 1, and the
    /// user's heading styles marked so.
    /// The page break before a chapter that starts a new page, by the side
    /// it opens on. Bound on the right, odd pages are the left-hand ones.
    pub fn chapter_break(&self) -> PageBreakMode {
        let left_odd = self.binding_right;
        match self.chapter_side.as_str() {
            "left" if left_odd => PageBreakMode::OddPage,
            "left" => PageBreakMode::EvenPage,
            "right" if left_odd => PageBreakMode::EvenPage,
            "right" => PageBreakMode::OddPage,
            _ => PageBreakMode::Page,
        }
    }

    pub fn opens_chapter(&self, style: &str) -> bool {
        style == "h1" || self.extra_head(style).is_some_and(|e| e.chapter)
    }

    /// Whether headings of this style go into the table of contents and the
    /// running head.
    pub fn head_in_toc(&self, style: &str) -> bool {
        self.extra_head(style).map_or(true, |e| e.in_toc)
    }

    pub fn toc_title_size_pt(&self) -> f32 {
        if self.toc_title_size > 0.0 { self.toc_title_size.clamp(8.0, 60.0) } else { 20.0 }
    }

    /// Every heading style: the four levels and the user's own.
    pub fn head_style_ids(&self) -> Vec<String> {
        let mut v: Vec<String> = (1..=4).map(|i| format!("h{i}")).collect();
        v.extend(self.extra_heads.iter().map(|e| e.id.clone()));
        v
    }

    pub fn head_name(&self, id: &str) -> String {
        match self.extra_head(id) {
            Some(e) => e.name.clone(),
            None => format!("כותרת {}", crate::book::heading_depth(id).unwrap_or(1)),
        }
    }

    /// How headings of this style show in the table of contents: as set by
    /// the user, else by their level. A subtitle style (the author's name
    /// under a title: level 1 that neither opens a chapter nor is listed) is
    /// left out, and when the user lists it, it is set small, plain, without
    /// a page number.
    pub fn toc_style(&self, id: &str) -> TocStyle {
        if let Some(t) = self.toc_styles.iter().find(|t| t.style == id) {
            return t.clone();
        }
        let depth = crate::book::heading_depth(id).unwrap_or(1);
        let sub = self.extra_head(id).is_some_and(|e| !e.in_toc && !e.chapter && depth == 1);
        TocStyle {
            style: id.to_string(),
            show: depth <= self.toc_depth && self.head_in_toc(id),
            page: !sub,
            size: if sub { (self.body_size - 1.0).max(6.0) } else { 0.0 },
            bold: depth == 1 && !sub,
            indent: -1.0,
        }
    }

    /// Heading styles of the user's own that the book's paragraphs are in but
    /// the design lost (the style is in the document, its entry is not): each
    /// comes back under its name and with the look it has, so it shows in the
    /// headings step again. It does not open a chapter and stays in the table
    /// of contents, as it was laid out while lost. Returns whether any came back.
    pub fn adopt_lost_heads(&mut self, root: &DocumentRoot) -> bool {
        let lost: Vec<&ParagraphStyle> = root
            .paragraph_styles
            .iter()
            .filter(|s| s.id.contains('-') && crate::book::heading_depth(&s.id).is_some() && self.extra_head(&s.id).is_none())
            .collect();
        if lost.is_empty() {
            return false;
        }
        let used: std::collections::HashSet<&str> = root
            .sections
            .iter()
            .flat_map(|s| s.flows.iter())
            .flat_map(|f| f.paragraphs.iter())
            .map(|p| p.style_id.as_str())
            .collect();
        let mut any = false;
        for s in lost.into_iter().filter(|s| used.contains(s.id.as_str())) {
            let align = match s.alignment {
                TextAlignment::Center => "center",
                TextAlignment::Right => "right",
                TextAlignment::Left => "left",
                TextAlignment::Justified => "justify",
            };
            self.extra_heads.push(HeadStyle {
                id: s.id.clone(),
                name: if s.name.trim().is_empty() { s.id.clone() } else { s.name.clone() },
                chapter: false,
                in_toc: true,
                font: s.font_family.clone(),
                size: s.font_size_pt,
                align: align.into(),
                bold: s.font_weight >= FONT_WEIGHT_BOLD,
                space_before: s.space_before_pt,
                space_after: s.space_after_pt,
                span: s.column_span == tok_core::styles::ColumnSpanMode::SpanAllColumns,
            });
            any = true;
        }
        any
    }

    /// Every font family the design names, for loading them.
    pub fn families(&self) -> Vec<String> {
        let mut v = vec![self.body_font.clone(), self.head_font.clone()];
        v.extend(self.head_fonts.iter().cloned());
        v.extend(self.extra_heads.iter().map(|e| e.font.clone()));
        v.extend([self.header_font.clone(), self.note_font.clone(), self.note2.font.clone(), self.table_font.clone(), self.quote.font.clone(), self.toc_font.clone(), self.toc_title_font.clone()]);
        v.extend(self.text_styles.iter().map(|t| t.font.clone()));
        v.retain(|f| !f.is_empty());
        v.sort();
        v.dedup();
        v
    }

    pub fn text_style(&self, id: &str) -> Option<&TextStyle> {
        if id == "quote" {
            return Some(&self.quote);
        }
        self.text_styles.iter().find(|t| t.id == id)
    }

    /// Brings a book's text styles into the design. A book from before they
    /// could be designed: the quote keeps the size and line it had (a little
    /// below the body). Any free style the document has and the design does
    /// not (one from a Word file) enters the list with the look it has now,
    /// held as what differs from the body, so nothing on the page moves.
    /// Returns whether anything changed.
    pub fn adopt_text_styles(&mut self, root: &DocumentRoot) -> bool {
        let mut any = false;
        if self.text_styles_v == 0 {
            if self.quote.size <= 0.0 {
                self.quote.size = self.body_size - 0.5;
            }
            if self.quote.leading <= 0.0 {
                self.quote.leading = self.leading - 1.0;
            }
            self.text_styles_v = 1;
            any = true;
        }
        let base = self.base_styles();
        let body = base[0].clone();
        let known: std::collections::HashSet<&str> = base.iter().map(|s| s.id.as_str()).collect();
        // A style the layout makes for a page of its own (a line of the table
        // of contents of a heading style since removed) is not a text style;
        // one taken in as such before is let go.
        let before = self.text_styles.len();
        self.text_styles.retain(|t| !is_generated_style(&t.id));
        any |= self.text_styles.len() != before;
        let lost: Vec<TextStyle> = root
            .paragraph_styles
            .iter()
            .filter(|s| !known.contains(s.id.as_str()) && s.id != "default-body" && !is_generated_style(&s.id) && crate::book::heading_depth(&s.id).is_none())
            .map(|s| TextStyle { word: s.id.starts_with("imp-"), ..TextStyle::differences(s, &body) })
            .collect();
        for t in lost {
            if !self.text_styles.iter().any(|x| x.id == t.id) {
                self.text_styles.push(t);
                any = true;
            }
        }
        any
    }

    /// A new extra heading style at `level`, looking like that level does now.
    pub fn new_extra_head(&self, name: &str, level: u8, key: &str) -> HeadStyle {
        let i = usize::from(level.clamp(1, 4) - 1);
        HeadStyle {
            id: format!("h{}-{key}", i + 1),
            name: name.to_string(),
            chapter: i == 0,
            in_toc: true,
            font: self.head_fonts.get(i).filter(|f| !f.is_empty()).unwrap_or(&self.head_font).clone(),
            size: self.head_sizes[i],
            align: self.head_aligns.get(i).filter(|a| !a.is_empty()).unwrap_or(&self.head_align).clone(),
            bold: self.head_bold.get(i).copied().unwrap_or(true),
            space_before: self.head_space_before[i],
            space_after: self.head_space_after[i],
            span: self.head_span.get(i).copied().unwrap_or(i == 0),
        }
    }

    /// Writes the design into the document: base styles (user styles are
    /// kept) and the page geometry the engine reads.
    pub fn apply(&self, root: &mut DocumentRoot) {
        let base = self.base_styles();
        let base_ids: Vec<String> = base.iter().map(|s| s.id.clone()).collect();
        let mut styles = base;
        for s in root.paragraph_styles.drain(..) {
            if !base_ids.contains(&s.id) && s.id != "default-body" && !is_generated_style(&s.id) {
                styles.push(s);
            }
        }
        root.paragraph_styles = styles;

        let mut settings = match root.metadata.document_settings.take() {
            Some(serde_json::Value::Object(m)) => m,
            _ => serde_json::Map::new(),
        };
        let mut put = |k: &str, v: f32| {
            settings.insert(k.into(), serde_json::json!(f64::from(v)));
        };
        put("pageWidthMm", self.page_w);
        put("pageHeightMm", self.page_h);
        put("marginTopMm", self.margin_top);
        put("marginBottomMm", self.margin_bottom);
        put("marginInsideMm", self.margin_inner);
        put("marginOutsideMm", self.margin_outer);
        root.metadata.document_settings = Some(serde_json::Value::Object(settings));
    }
}

pub const TEMPLATES: &[(&str, &str, &str)] = &[
    ("iyun", "ספר עיון", "טור אחד, הערות בתחתית"),
    ("shut", "שו״ת", "כותרות שאלה ותשובה, פתיח מודגש"),
    ("perush", "פירוש בשני טורים", "שני טורים, גופן קטן"),
    ("kuntres", "קונטרס", "A5, צפוף"),
    ("kis", "ספר כיס", "קטן ונוח"),
];

pub fn mm_to_pt(mm: f32) -> f32 {
    mm * 72.0 / 25.4
}

#[cfg(test)]
mod text_style_tests {
    use super::*;

    fn style<'a>(root: &'a DocumentRoot, id: &str) -> &'a ParagraphStyle {
        root.paragraph_styles.iter().find(|s| s.id == id).expect(id)
    }

    /// A book saved before text styles: its design has no quote entry and
    /// its Word style is a copy of the body as it was then. Opened, nothing
    /// on the page changes, and the Word style enters the list.
    #[test]
    fn old_book_keeps_its_look() {
        let mut old = Design::preset("iyun");
        old.body_size = 12.0;
        old.leading = 16.0;
        let mut v = serde_json::to_value(&old).unwrap();
        for k in ["quote", "text_styles", "text_styles_v", "note_font"] {
            v.as_object_mut().unwrap().remove(k);
        }
        let mut d: Design = serde_json::from_value(v).unwrap();
        assert_eq!(d.text_styles_v, 0);
        let mut root = DocumentRoot::new("ספר");
        // The Word style was copied from a body of another font and size.
        let mut word = d.base_styles()[0].clone();
        word.id = "imp-1a2b".into();
        word.name = "תוספת".into();
        word.font_family = "David Libre".into();
        word.font_size_pt = 11.0;
        root.paragraph_styles.push(word.clone());

        assert!(d.adopt_text_styles(&root));
        d.apply(&mut root);
        let q = style(&root, "quote");
        assert_eq!((q.font_size_pt, q.line_height_pt, q.space_before_pt, q.space_after_pt), (11.5, 15.0, 2.0, 6.0));
        assert_eq!((q.indent_start_pt, q.indent_end_pt, q.first_line_indent_pt), (18.0, 18.0, 0.0));
        let w = style(&root, "imp-1a2b");
        assert_eq!((w.font_family.as_str(), w.font_size_pt, w.line_height_pt), ("David Libre", 11.0, word.line_height_pt));
        let t = d.text_style("imp-1a2b").unwrap();
        assert!(t.word && !t.numbered);
        assert_eq!(t.name, "תוספת");
        // A second opening changes nothing more.
        assert!(!d.adopt_text_styles(&root));

        // A line style of the table of contents left from a heading style
        // since removed is not a text style, and one taken in before goes.
        let mut gone = d.base_styles()[0].clone();
        gone.id = "toc-h2-old".into();
        gone.name = "תוכן עניינים: ישן".into();
        root.paragraph_styles.push(gone);
        d.text_styles.push(TextStyle::plain("toc-h1-x", "תוכן עניינים: x"));
        assert!(d.adopt_text_styles(&root));
        assert!(d.text_styles.iter().all(|t| !t.id.starts_with("toc-")));
        d.apply(&mut root);
        assert!(!root.paragraph_styles.iter().any(|s| s.id == "toc-h2-old"));
    }

    /// A new book centres the last line of a paragraph only in columns.
    #[test]
    fn last_line_centred_only_in_columns() {
        for id in ["iyun", "shut", "perush", "kuntres", "kis"] {
            let d = Design::preset(id);
            assert_eq!(d.last_line_center, d.columns > 1, "{id}");
        }
        assert!(Design::preset("perush").last_line_center);
        assert!(!Design::preset("iyun").last_line_center);
    }

    /// The table of contents takes the fonts chosen for it, else the body's
    /// (its lines) and the headings' (its title).
    #[test]
    fn contents_fonts() {
        let mut d = Design::preset("iyun");
        d.head_font = "Noto Serif Hebrew".into();
        let mut root = DocumentRoot::new("ספר");
        d.apply(&mut root);
        assert_eq!(style(&root, "toc-h1").font_family, d.body_font);
        assert_eq!(style(&root, "toc-title").font_family, "Noto Serif Hebrew");
        d.toc_font = "David Libre".into();
        d.toc_title_font = "David Libre".into();
        d.apply(&mut root);
        assert_eq!(style(&root, "toc-h1").font_family, "David Libre");
        assert_eq!(style(&root, "toc-title").font_family, "David Libre");
        assert!(d.families().contains(&"David Libre".to_string()));
    }

    /// What a text style leaves open follows the body; what it sets stays.
    #[test]
    fn follows_the_body_where_left_open() {
        let mut d = Design::preset("iyun");
        d.text_styles.push(TextStyle { size: 10.0, ..TextStyle::plain("t-1", "חתימה") });
        let mut root = DocumentRoot::new("ספר");
        d.body_font = "David Libre".into();
        d.body_size = 13.0;
        d.apply(&mut root);
        let t = style(&root, "t-1");
        assert_eq!((t.font_family.as_str(), t.font_size_pt), ("David Libre", 10.0));
        assert_eq!(t.space_after_pt, d.para_space);
        // The quote of a new book is fixed too, half a point under its body then.
        assert_eq!(style(&root, "quote").font_size_pt, Design::preset("iyun").body_size - 0.5);
    }
}
