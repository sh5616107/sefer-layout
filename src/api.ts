import { invoke } from "@tauri-apps/api/core";

export interface Recent { path: string; title: string; author: string; pages: number; edited: string; exists: boolean }
export interface Settings {
  recents: unknown[]; last_book: string | null; mode: string; parts_width: number; design_width: number;
  unit: string; reading_size: number; personal_dictionary: string[]; proof_spelling: boolean;
  proof_divine_name: boolean; recent_reasons: string[]; shortcuts: Record<string, string>;
  /** The ornaments library folder. */
  ornament_dir: string | null;
}
export interface InitInfo { settings: Settings; recents: Recent[]; engine_version: string; fonts_ready: number }

export interface Heading { id: string; depth: number; text: string }
export interface PartMeta {
  kind: string; numbering: string; restart: boolean; start_odd: boolean; in_toc: boolean; hidden: boolean; columns: number;
  /** A ready-made page (in memory of, dedication) built from a form. */
  page?: import("./dedication").PageTpl;
  /** An index part built from the book's index entries, and which index it prints ("": subjects, "sources"). */
  auto?: boolean; index_list?: string;
}
export interface Part extends PartMeta { id: string; name: string; words: number; paragraphs: number; headings: Heading[] }
export interface Cover {
  title: string; subtitle: string; author: string; place: string; year: string; back: string;
  /** A frame and an ornament for the title page, from the ornaments library. */
  frame?: import("./library").LibImg | null; ornament?: import("./library").LibImg | null;
  /** Lines of free text, and where on the page each field goes ("top" | "middle" | "bottom"; none: its usual place). */
  lines?: CoverLine[]; pos?: Record<string, string>;
  /** The frame runs to the page's edges and into the bleed, instead of a little in from the trim. */
  frame_bleed?: boolean;
  /** The whole title page as one picture of the user's, in place of the lines, frame and ornament:
   * where it goes ("page": to the edges, "margins": inside them; "" is "page"), and stretched or in proportion. */
  image?: import("./library").LibImg | null; image_fill?: string; image_stretch?: boolean;
  /** The title page as an ordered list of rows (when there are rows, they take the place of the fields and free lines),
   * and the color ("#rrggbb"; "": black) and font ("": the headings') of all of it.
   * `valign`: "center" sets the rows in the middle of the page when no space is flexible; "" from the top. */
  rows?: CoverRow[]; color?: string; font?: string; valign?: string;
}
/** A row of the title page. `role`: "title" | "subtitle" | "author" | "place" | "year" | "" (free text);
 * `text` may hold several lines; `size` in points (0: the role's own); `bold` (absent: the role's own);
 * `font` and `color` ("": the page's); `gap`: the space above it in mm, below zero a flexible space. */
export interface CoverRow { role: string; text: string; size: number; bold?: boolean | null; font?: string; color?: string; gap: number;
  /** Set on the same line as the row before it, after its words (its gap is not used). */
  join?: boolean }
/** A line of free text on the title page: its place ("": after the author's name) and size in points (0: the usual one). */
export interface CoverLine { text: string; pos: string; size: number }
export interface Notice { kind: string; text: string }
/** `level`: the heading level (1 to 4) of a heading style. */
export interface StyleInfo { id: string; name: string; base: boolean; size: number; font: string; level: number | null; word: boolean; count: number }
/** A style of running text: the quote, or one of the user's own or Word's.
 *  Every setting left empty, 0 or null is the body text's, whenever the book is laid out. */
export interface TextStyle {
  id: string; name: string; word: boolean;
  font: string; size: number; bold: boolean; leading: number;
  space_before: number | null; space_after: number | null; indent: number | null;
  indent_start: number; indent_end: number; align: string; center_last: boolean | null;
  span: boolean; numbered: boolean;
}
/** A heading style of the user's own (from Word, or added in the headings step). Its id starts with its level: "h1-…". */
export interface HeadStyle {
  id: string; name: string; chapter: boolean; in_toc: boolean;
  font: string; size: number; align: string; bold: boolean; space_before: number; space_after: number; span: boolean;
}
/** How the headings of one style show in the table of contents: listed, with
 * leader and page number, size (0: the body's), bold, indent (negative: by level). */
export interface TocStyle { style: string; show: boolean; page: boolean; size: number; bold: boolean; indent: number }
export interface Waiver { id: string; code: string; scope: string; reason: string; created: string; anchor_paragraph: string | null; part_id: string | null }

export interface Design {
  page_w: number; page_h: number; margin_top: number; margin_bottom: number; margin_inner: number; margin_outer: number;
  body_font: string; body_size: number; leading: number; indent: number; para_space: number; align: string;
  head_font: string; head_sizes: number[]; head_space_before: number[]; head_space_after: number[]; head_align: string;
  head_fonts: string[]; head_aligns: string[]; head_bold: boolean[]; head_span: boolean[];
  chapter_new_page: boolean; chapter_side?: string; columns: number; gutter_mm: number; column_rule: boolean;
  opening: string; opening_scope: string; opening_size: number; last_line_center: boolean; dropcap_lines: number; dropcap_words: number;
  /** Numbers before the paragraphs of the running text: "off" | "hebrew" | "digits"; written "dot" | "paren" | "plain"; counted again at every "chapter" | "heading" | never ("book"). */
  par_numbers: string; par_number_form: string; par_number_restart: string; par_number_bold: boolean;
  /** "all" paragraphs of text, or only those "marked" in the editor (Structure.par_numbered). */
  par_number_scope: string;
  note_size: number; note_leading: number; note_marker: string; note_restart: string; note_rule_ratio: number; note_allow_split: boolean;
  /** The separator above the notes: its line, place, thickness, middle (and words), ends and ornament height. */
  note_sep_line: string; note_sep_pos: string; note_sep_weight: number; note_sep_mid: string; note_sep_text: string; note_sep_ends: string; note_sep_orn_size: number; note_marker_inline: boolean;
  paren_size: number; bracket_size: number; brace_size: number; folio_marks: boolean; note_gap: number; note_space: number; binding_right: boolean;
  /** Largest part of the page the footnotes may take, in percent ("40" .. "70"), or "none". */
  note_max: string;
  header_on: boolean; header_recto: string; header_verso: string; header_rule: boolean; header_leader: boolean; header_leader_orn_size: number; header_right_tpl: string; header_left_tpl: string; header_size: number; header_font: string; header_bold: boolean; index_book_font: string; index_book_bold: boolean; index_book_size: number; header_big: number; header_align: string; header_on_openers: boolean; folio: string; folio_bottom: boolean;
  toc_depth: number; toc_leader: string; toc_columns: number; profile: string;
  /** The words at the head of the table of contents ("": "תוכן העניינים") and their size (0: 20pt). */
  toc_title: string; toc_title_size: number;
  /** Fonts of the table of contents: its lines ("": the body's) and its title ("": the headings'). */
  toc_font: string; toc_title_font: string;
  /** How heading styles show in the table of contents, as the user set them. */
  toc_styles: TocStyle[];
  extra_heads: HeadStyle[];
  /** The quote, and the text styles of the user's own and Word's; the font of the notes ("": the body's). */
  quote: TextStyle; text_styles: TextStyle[]; note_font: string;
  /** The second stream of footnotes (sources), in its own band under the footnotes. */
  note2: Note2;
  /** The text of tables: font ("" the body's) and size (0: a little under the body). */
  table_font: string; table_size: number;
  /** The divider (חוצץ) page: the section's name alone ("name") or all the book's sections with this one in full ink ("list"),
   * a title over them, a frame (drawn look or "img" from the library) of some width that may run off the foot of the page,
   * what goes between the names and its width (%), how faded the other names are (%), and their size (0: auto). */
  divider_mode: string; divider_title: boolean; divider_title_text: string; divider_look: string; divider_frame_width: number;
  divider_bleed: boolean; divider_sep: string; divider_sep_size: number; divider_dim: number; divider_list_size: number;
}

export interface Structure {
  title: string; author: string; path: string | null; dirty: boolean; readonly: boolean; save_error: string | null;
  can_undo: boolean; can_redo: boolean; undo_label: string | null; redo_label: string | null; undo_list: string[];
  gen: number; parts: Part[]; cover: Cover; notices: Notice[]; steps_done: string[]; template: string;
  styles: StyleInfo[]; design: Design; waivers: Waiver[]; templates: [string, string, string][];
  /** Table of contents lines typed by hand, and the ones left out, by heading id. */
  toc_overrides: Record<string, string>; toc_hidden: string[];
  /** Paragraphs marked in the editor to be numbered. */
  par_numbered?: string[];
  /** The ornament at every chapter opening, and "before" or "after" the heading. */
  chapter_orn: import("./library").LibImg | null; chapter_orn_pos: string;
  /** Its width in percent of the heading's (0: by its shape), and the space to the heading in points. */
  chapter_orn_size: number; chapter_orn_gap: number;
  /** Below the heading: under the lower headings that follow it at once too. */
  chapter_orn_group?: boolean;
  /** How many of the lower headings that follow it the ornament goes under (0: all). */
  chapter_orn_group_n?: number;
  /** The same ornament settings for every heading 2. */
  head2_orn: import("./library").LibImg | null; head2_orn_pos: string; head2_orn_size: number; head2_orn_gap: number; head2_orn_group?: boolean; head2_orn_group_n?: number;
  /** The ornament at the end of every section (חבורה), the heading level that opens one, and its width in percent (0: by its shape). */
  chapter_end_orn: import("./library").LibImg | null; chapter_end_level: number; chapter_end_size: number;
  /** Library ornaments on the notes' separator: in its middle, and at its two ends. */
  note_sep_orn: import("./library").LibImg | null; note_sep_side_orn: import("./library").LibImg | null; header_leader_orn: import("./library").LibImg | null;
  /** The same, on the separator of the second stream (sources). */
  note2_sep_orn: import("./library").LibImg | null; note2_sep_side_orn: import("./library").LibImg | null;
  /** The ornament under the title of the table of contents, and its width in percent (0: by its shape). */
  toc_orn: import("./library").LibImg | null; toc_orn_size: number;
  /** The divider page's frame and the ornament between the names on it, from the library. */
  divider_frame: import("./library").LibImg | null; divider_sep_orn: import("./library").LibImg | null;
  /** How every heading style shows in the table of contents (as set, or by default). */
  toc_styles: TocStyle[];
  /** The index entries and settings. */
  index: BookIndex;
}

/** A place marked by hand for the index: the words marked, in one paragraph. */
export interface IndexPlace { par: string; text: string }
/** One line of the index: its words, the entry it is under (""), the words looked for everywhere, and places marked by hand. */
export interface IndexEntry {
  id: string; term: string; parent?: string; forms?: string[]; places?: IndexPlace[];
  /** The index it is printed in ("": subjects, "sources"), and its order when not by the alphabet. */
  list?: string; sort?: string;
}
/** A source added to the index of sources by hand. */
export interface ManualSource { par: string; text: string; book: string; place: string }
export interface BookIndex { entries: IndexEntry[]; title: string; letters: boolean; prefixes: boolean; sources_title?: string; manual?: ManualSource[] }

export interface PageInfo { index: number; label: string; part_id: string; width: number; height: number; blank: boolean; errors: number; warnings: number }
/** `style`: its paragraph style; `toc`: listed in the table of contents. */
export interface HeadingRef { id: string; part_id: string; depth: number; text: string; page: number; style: string; toc: boolean }
export interface Diag {
  id: string; code: string; severity: "error" | "warning" | "info"; page: number; title: string; message: string;
  suggestion: string; anchor: string | null; anchor_hash: number | null; part_id: string | null; part_name: string;
  status: "open" | "waived" | "recheck"; waiver_reason: string | null; waiver_scope: string | null; fix: string;
  /** The spot on the page (x, y, width, height in points from its top left). */
  mark?: [number, number, number, number];
  /** How big the problem is (a too-wide line: by how many points), for sorting. */
  size?: number;
  /** Uneven columns: the heading that opens a column and may end the one before it instead. */
  head?: string;
}
export interface LayoutInfo {
  ready: boolean; gen: number; current_gen: number; pages: PageInfo[]; headings: HeadingRef[]; diags: Diag[]; stable: boolean; ms: number; note_labels: Record<string, string>;
}
export interface Span { start: number; end: number; bold: boolean; italic: boolean; underline: boolean; cstyle?: string | null }
export interface ParaImage {
  path: string;
  frac: number;
  align: "center" | "right" | "left";
  w_px: number;
  h_px: number;
  /** "" in the text, or on a page of its own: over the text block or the whole page. */
  fill: "" | "margins" | "page";
  /** On a page of its own: stretched to the area, not in proportion. */
  stretch: boolean;
  /** The columns of the part it is in. */
  cols: number;
  /** Spread over all the columns, not in one of them. */
  span: boolean;
}
/** The settings of a table, kept on the row that starts it: the width of
 * each column as a part of the table's (empty: by the text in them). */
export interface TableMeta {
  widths: number[];
  /** "" every rule, "rows" only across, "none" none. */
  rules?: string;
  /** The first row is a header: bold, and again at the top of every page. */
  header?: boolean;
  /** Each column: "" (right), "center" or "left". */
  align?: string[];
  /** In a part of several columns: in one column, not across them all. */
  column?: boolean;
  /** The merged cells. */
  merges?: Merge[];
}
/** A merged cell: from row `row` and column `col` (from the table's first
 * row and its first column, at the right), over `rows` rows and `cols`
 * columns. The text is the first cell's; the cells it covers stay empty. */
export interface Merge { row: number; col: number; rows: number; cols: number }
/** `table` is set on a row of a table that starts a table of its own. */
export interface Para { id: string; style: string; text: string; spans: Span[]; image?: ParaImage; page_break?: boolean; table?: TableMeta }
/** `table`: the settings of a table that this row now starts, or null when it
 * no longer starts one; left out, they are not touched. */
export interface ParaIn { id?: string | null; style: string; text: string; spans: Span[]; table?: TableMeta | null }
export interface FontInfo { family: string; hebrew: boolean; niqqud: boolean; taamim: boolean; builtin: boolean }
/** `note_id` is set for a match in a footnote; `par_id` is then the paragraph
 * that holds its reference. */
export interface Match { part_id: string; par_id: string; note_id: string | null; start: number; end: number; context: string }
export interface DocxPreview {
  chapters: { title: string; kind: string; paragraphs: number; words: number }[];
  report: { kind: string; text: string }[]; footnotes: number; words: number;
  /** The Word file's own heading styles, and what the import makes of each. */
  heads: ImpHead[];
}
/** A heading style of the Word file, or (`auto`) a group of lines that look
 * like headings by their size and weight alone. An automatic group's level 0
 * is "not a heading"; each of its lines can have a level of its own. */
export interface ImpHead { name: string; level: number; chapter: boolean; in_toc: boolean; count: number; auto?: boolean; lines?: AutoLine[] }
export interface AutoLine { text: string; level: number | null }

export async function call<T = void>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw new Error(typeof e === "string" ? e : (e as Error)?.message ?? String(e));
  }
}

/** The separator above a band of footnotes (as `design::NoteSep`). */
export interface NoteSep { line: string; pos: string; ratio: number; weight: number; mid: string; text: string; ends: string; orn_size: number }
/** The second stream of footnotes (sources): its letters, numbers and separator. */
export interface Note2 { size: number; leading: number; font: string; marker: string; restart: string; marker_inline: boolean; sep: NoteSep }

export interface FootnoteInfo {
  id: string;
  text: string;
  spans: Span[];
  par_id: string;
  /** The picture under the note's text: its width as a part of the text block's. */
  image?: { asset: string; frac: number; align: string } | null;
  /** The table under the note's text: each row's cells side by side, a tab between them. */
  table?: NoteTable | null;
  /** A note of the second stream (sources). */
  stream2?: boolean;
}
export interface NoteRow { text: string; spans: Span[] }
export interface NoteTable { rows: NoteRow[]; table: TableMeta }

/** What deleting the content of some pages would take (see `pages_content`). */
export interface PagesContent { ids: string[]; words: number; parts: string[]; spill_before: boolean; spill_after: number | null; stale: boolean }
