import { call, Cover, CoverRow, FontInfo, Merge, Para, ParaImage, ParaIn, Part, Span, TableMeta } from "./api";
import { emit, goTo, mutate, S } from "./state";
import { askName, confirmBox, debounce, h, menu, menuAt, selectionBar, toast, pastedText, pastedTable } from "./ui";
import { openStyleDesign } from "./design";
import { dedicationForm, offerTemplates } from "./dedication";
import { libSlot, type LibImg } from "./library";
import { tip } from "./help";
import { notes } from "./notes";
import { addToIndex, indexPartView } from "./bookindex";
import { addSource, sourcesPartView } from "./sources";

/** Text of the book in editable blocks. Each paragraph is its own editable
 * block so a structural change is always an explicit command to the engine. */

const chars = (s: string) => Array.from(s);
const clen = (s: string) => chars(s).length;

/** A line break inside a paragraph (Shift+Enter, or a manual line break from
 * Word). The paragraph stays one paragraph: one heading, one TOC entry. */
export const LINE_BREAK = "\u2028";

/** Puts text into an element, a line break as <br>. */
function appendPiece(el: Node, piece: string) {
  piece.split(LINE_BREAK).forEach((t, i) => {
    if (i > 0) el.appendChild(document.createElement("br"));
    if (t) el.appendChild(document.createTextNode(t));
  });
}

/** The style of a row of a table, and what stands between its cells in its
 * text (as in `table.rs`). */
export const TABLE = "table";
export const CELL = "\t";

/** The spans of `spans` over characters `a..b`, counted from `a`. */
function sliceSpans(spans: Span[], a: number, b: number): Span[] {
  return spans
    .filter((s) => s.end > a && s.start < b)
    .map((s) => ({ ...s, start: Math.max(s.start, a) - a, end: Math.min(s.end, b) - a }))
    .filter((s) => s.end > s.start);
}

type Cell = { text: string; spans: Span[] };

/** The cells of a row's text. */
export function splitRow(text: string, spans: Span[]): Cell[] {
  const out: Cell[] = [];
  let at = 0;
  for (const t of text.split(CELL)) {
    const n = clen(t);
    out.push({ text: t, spans: sliceSpans(spans, at, at + n) });
    at += n + 1;
  }
  return out;
}

/** A row's text from its cells. */
export function joinRow(cells: Cell[]): Cell {
  let text = "";
  const spans: Span[] = [];
  cells.forEach((c, i) => {
    if (i) text += CELL;
    spans.push(...shiftSpans(c.spans, clen(text)));
    text += c.text.split(CELL).join(" ");
  });
  return { text, spans };
}

/** A row of a table: each cell editable on its own, side by side, and a
 * hidden tab between them, so the row reads back as its text. */
function renderRow(el: HTMLElement, text: string, spans: Span[]) {
  el.replaceChildren();
  const editable = el.dataset.ro ? "false" : "true";
  splitRow(text, spans).forEach((c, i) => {
    if (i) el.append(h("span", { class: "cell-tab", contentEditable: "false" }, CELL));
    const cell = h("div", { class: "blk-cell", contentEditable: editable, spellcheck: false, dir: "rtl", dataset: { cell: String(i) } });
    renderText(cell, c.text, c.spans);
    el.append(cell);
  });
}

/** The merges of a table after a row or column is put in before `at`
 * (`by` 1) or taken out at `at` (`by` -1): a merge over that place grows or
 * shrinks with it, and one past it moves. */
export function shiftMerges(ms: Merge[], axis: "row" | "col", at: number, by: 1 | -1): Merge[] {
  const span = axis === "row" ? "rows" : "cols";
  return ms
    .map((m) => {
      const [s, n] = [m[axis], m[span]];
      if (by > 0) return s >= at ? { ...m, [axis]: s + 1 } : at < s + n ? { ...m, [span]: n + 1 } : m;
      return s > at ? { ...m, [axis]: s - 1 } : at < s + n ? { ...m, [span]: n - 1 } : m;
    })
    .filter((m) => m.rows >= 1 && m.cols >= 1 && m.rows * m.cols > 1);
}

/** The merge that takes the cell at row `r` and column `c`. */
function mergeAt(ms: Merge[], r: number, c: number): Merge | undefined {
  return ms.find((m) => r >= m.row && r < m.row + m.rows && c >= m.col && c < m.col + m.cols);
}

/** Whether the caret can go into a cell: not one that a merge covers. */
const usable = (el: HTMLElement | undefined) => !!el && !el.classList.contains("m-hide") && !el.classList.contains("m-down");

/** The cells of a row's text box, in order. */
function cellsOf(el: HTMLElement): HTMLElement[] {
  return [...el.querySelectorAll<HTMLElement>(":scope > [data-cell]")];
}

/** Whether no cell comes after `el` among its siblings. */
function lastCell(el: HTMLElement): boolean {
  for (let n = el.nextElementSibling; n; n = n.nextElementSibling) if ((n as HTMLElement).dataset?.cell !== undefined) return false;
  return true;
}

export function renderText(el: HTMLElement, text: string, spans: Span[]) {
  if (el.dataset.row !== undefined) return renderRow(el, text, spans);
  el.replaceChildren();
  const cs = chars(text);
  const cuts = new Set<number>([0, cs.length]);
  for (const s of spans) {
    cuts.add(Math.min(s.start, cs.length));
    cuts.add(Math.min(s.end, cs.length));
  }
  const pts = [...cuts].sort((a, b) => a - b);
  for (let i = 0; i < pts.length - 1; i++) {
    const [a, b] = [pts[i], pts[i + 1]];
    if (a === b) continue;
    const piece = cs.slice(a, b).join("");
    const cover = spans.filter((s) => s.start <= a && s.end >= b);
    const bold = cover.some((s) => s.bold);
    const italic = cover.some((s) => s.italic);
    const underline = cover.some((s) => s.underline);
    const style = cover.find((s) => s.cstyle)?.cstyle ?? null;
    let node: Node = document.createDocumentFragment();
    appendPiece(node, piece);
    if (style?.startsWith("fn:")) {
      // A footnote reference: shown as its number, kept as one character.
      el.append(h("span", { class: "fn-ref", dataset: { cs: style }, contentEditable: "false" }, "\uE000"));
      continue;
    }
    if (style) node = h("span", { dataset: { cs: style }, class: "cs-" + style }, node);
    if (underline) node = h("u", null, node);
    if (italic) node = h("i", null, node);
    if (bold) node = h("b", null, node);
    el.append(node);
  }
  // An empty paragraph, or one that ends in a line break, needs a last <br>
  // for the caret to have a line to stand on.
  if (!cs.length || cs[cs.length - 1] === LINE_BREAK) el.append(document.createElement("br"));
}

/** A heading style: "h1" to "h4", or the user's own ("h2-…"). */
const isHeading = (style: string) => /^h[1-4](-|$)/.test(style);

interface Flags { bold: boolean; italic: boolean; underline: boolean; cs: string | null }

/** The text and character formats of an editable block. A <br> is a line
 * break inside the paragraph; the ones at the end are only there for the
 * caret and are dropped, unless `keepTrailing` (to count a caret offset). */
export function readText(el: Node, keepTrailing = false): { text: string; spans: Span[] } {
  let text = "";
  const spans: Span[] = [];
  const walk = (n: Node, f: Flags) => {
    if (n.nodeType === Node.TEXT_NODE || (n.nodeType === Node.ELEMENT_NODE && (n as HTMLElement).tagName === "BR")) {
      // Chromium types Shift+Enter in a pre-wrap block as "\n", not as <br>.
      const t = n.nodeType === Node.TEXT_NODE ? (n.textContent ?? "").replace(/\r\n?/g, "\n").replace(/\n/g, LINE_BREAK) : LINE_BREAK;
      if (!t) return;
      const start = clen(text);
      text += t;
      const end = clen(text);
      if (f.bold || f.italic || f.underline || f.cs) {
        const last = spans[spans.length - 1];
        const same = last && last.end === start && last.bold === f.bold && last.italic === f.italic && last.underline === f.underline && (last.cstyle ?? null) === f.cs;
        if (same) last.end = end;
        else spans.push({ start, end, bold: f.bold, italic: f.italic, underline: f.underline, cstyle: f.cs });
      }
      return;
    }
    if (n.nodeType !== Node.ELEMENT_NODE) return;
    const e = n as HTMLElement;
    if (e.dataset?.cell !== undefined) {
      // A cell of a row: read on its own, so the line it keeps for the caret
      // (an empty cell's <br>) is not taken for text.
      const sub = readText(e, keepTrailing && lastCell(e));
      spans.push(...shiftSpans(sub.spans, clen(text)));
      text += sub.text;
      return;
    }
    const tag = e.tagName;
    const nf = { ...f };
    if (tag === "B" || tag === "STRONG" || e.style.fontWeight === "bold" || Number(e.style.fontWeight) >= 600) nf.bold = true;
    if (tag === "I" || tag === "EM" || e.style.fontStyle === "italic") nf.italic = true;
    if (tag === "U") nf.underline = true;
    if (e.dataset?.cs) nf.cs = e.dataset.cs;
    e.childNodes.forEach((c) => walk(c, nf));
  };
  el.childNodes.forEach((c) => walk(c, { bold: false, italic: false, underline: false, cs: null }));
  if (!keepTrailing && text.endsWith(LINE_BREAK)) {
    text = text.replace(/\u2028+$/, "");
    const n = clen(text);
    for (const s of spans) s.end = Math.min(s.end, n);
    return { text, spans: spans.filter((s) => s.end > s.start) };
  }
  return { text, spans };
}

function shiftSpans(spans: Span[], by: number): Span[] {
  return spans.map((s) => ({ ...s, start: s.start + by, end: s.end + by }));
}

function splitAt(block: HTMLElement, node: Node, offset: number) {
  const before = document.createRange();
  before.setStart(block, 0);
  before.setEnd(node, offset);
  const after = document.createRange();
  after.setStart(node, offset);
  after.setEnd(block, block.childNodes.length);
  const read = (r: Range) => {
    const holder = document.createElement("div");
    holder.append(r.cloneContents());
    return readText(holder);
  };
  return { left: read(before), right: read(after) };
}

/** Types text at the caret, its line breaks as line breaks. */
export function insertWithBreaks(t: string) {
  t.split(LINE_BREAK).forEach((piece, i) => {
    if (i > 0) document.execCommand("insertLineBreak");
    if (piece) document.execCommand("insertText", false, piece);
  });
}

export function caretOffsetIn(block: HTMLElement): number {
  const sel = getSelection();
  if (!sel || !sel.rangeCount) return 0;
  const r = sel.getRangeAt(0);
  const pre = document.createRange();
  pre.setStart(block, 0);
  pre.setEnd(r.startContainer, r.startOffset);
  const holder = document.createElement("div");
  holder.append(pre.cloneContents());
  return clen(readText(holder, true).text);
}

export function setCaret(block: HTMLElement, at: number | "end" | "start") {
  if (block.dataset.row !== undefined) {
    // A row: the place is in one of its cells.
    const cells = cellsOf(block);
    if (!cells.length) return;
    if (at === "start") return setCaret(cells[0], "start");
    if (at === "end") return setCaret(cells[cells.length - 1], "end");
    let left = at;
    for (const c of cells) {
      const n = clen(readText(c).text);
      if (left <= n) return setCaret(c, left);
      left -= n + 1;
    }
    return setCaret(cells[cells.length - 1], "end");
  }
  const sel = getSelection();
  if (!sel) return;
  // A cell is an editable box of its own: the caret goes there with the focus.
  if (block.dataset.cell !== undefined && document.activeElement !== block) block.focus({ preventScroll: true });
  const r = document.createRange();
  if (at === "start") {
    r.setStart(block, 0);
    r.collapse(true);
  } else if (at === "end") {
    r.selectNodeContents(block);
    r.collapse(false);
  } else {
    let left = at;
    let placed = false;
    const walk = (n: Node) => {
      if (placed) return;
      if (n.nodeType === Node.TEXT_NODE) {
        const len = clen(n.textContent ?? "");
        if (left <= len) {
          const units = chars(n.textContent ?? "").slice(0, left).join("").length;
          r.setStart(n, units);
          r.collapse(true);
          placed = true;
        } else left -= len;
      } else if ((n as HTMLElement).tagName === "BR") {
        // A line break counts as one character.
        if (left === 0) {
          r.setStartBefore(n);
          r.collapse(true);
          placed = true;
        } else left -= 1;
      } else n.childNodes.forEach(walk);
    };
    walk(block);
    if (!placed) {
      r.selectNodeContents(block);
      r.collapse(false);
    }
  }
  sel.removeAllRanges();
  sel.addRange(r);
}

/** The cover's fields (spec 5.11: first version of the cover is lines). */
/** The usual size and weight of each kind of row on the title page (as in the styles `cover-*`). */
const ROLE_SIZE: Record<string, number> = { title: 34, subtitle: 17, author: 18, place: 12, year: 12, "": 14 };
const roleBold = (role: string) => role === "title" || role === "author";
const ROLES: [string, string][] = [["title", "שם הספר"], ["subtitle", "כותרת משנה"], ["author", "מחבר"], ["place", "מקום"], ["year", "שנה"], ["", "טקסט חופשי"]];
let fontList: Promise<FontInfo[]> | null = null;

/** The rows of a title page built the old way, from its fields and free lines, set about where they were. */
function rowsFromFields(c: Cover): CoverRow[] {
  const placed = Object.values(c.pos ?? {}).some((p) => ["top", "middle", "bottom"].includes(p)) || (c.lines ?? []).some((l) => ["top", "middle", "bottom"].includes(l.pos) && l.text.trim());
  type R = CoverRow & { at: string };
  const at = (field: string) => {
    const p = c.pos?.[field] ?? "";
    return ["top", "middle", "bottom"].includes(p) ? p : field === "place" ? "bottom" : "middle";
  };
  const out: R[] = [];
  const add = (role: string, text: string, gap: number, where: string, size = 0) => text.trim() && out.push({ role, text, size, gap, at: where });
  add("title", c.title, 32, at("title"));
  add("subtitle", c.subtitle, 5, at("subtitle"));
  add("author", c.author, 26, at("author"));
  for (const l of c.lines ?? []) add("", l.text, 4, ["top", "middle", "bottom"].includes(l.pos) ? l.pos : at("author"), l.size || 0);
  add("place", c.place, 35, at("place"));
  add("year", c.year, c.place.trim() ? 1 : 35, at("place"));
  if (!placed) return out.map(({ at: _, ...r }) => r);
  // Lines given a place: the groups at the top, the middle and the foot, with flexible space between them.
  const rows: CoverRow[] = [];
  for (const g of ["top", "middle", "bottom"]) {
    const group = out.filter((r) => r.at === g);
    if (g === "top") group.sort((a, b) => Number(!!a.role) - Number(!!b.role));
    group.forEach(({ at: _, ...r }, n) => rows.push({ ...r, gap: n ? Math.min(r.gap, 5) : g === "top" ? 0 : -1 }));
  }
  return rows;
}

export function coverForm(): HTMLElement {
  const c = S.st!.cover;
  const form = h("div", { class: "gen-form" });
  // The rows of the page: the book's own, or the old fields as rows until the first change.
  let rows: CoverRow[] = c.rows?.length ? c.rows.map((r) => ({ ...r })) : rowsFromFields(c);
  const page = { color: c.color ?? "", font: c.font ?? "", valign: c.valign ?? (!c.rows?.length && c.frame ? "center" : "") };
  const rowText = (role: string) => {
    const k = rows.findIndex((x) => x.role === role);
    if (k < 0) return null;
    // With the rows set on the same line after it.
    let e = k + 1;
    while (e < rows.length && rows[e].join) e++;
    return rows.slice(k, e).flatMap((r) => r.text.split("\n")).map((l) => l.trim()).filter(Boolean).join(" ");
  };
  // The title page is laid out again once the typing stops (or the field is left), not at every letter.
  const save = debounce(async () => {
    const cover: Cover = { ...S.st!.cover, rows: rows.map((r) => ({ ...r })), color: page.color, font: page.font, valign: page.valign };
    form.querySelectorAll<HTMLInputElement>("input[data-field]").forEach((i) => ((cover as any)[i.dataset.field!] = i.value));
    if (!cover.image) {
      cover.title = rowText("title") ?? cover.title;
      cover.author = rowText("author") ?? cover.author;
    }
    await mutate(call("set_cover", { cover }));
    if (cover.title !== S.st?.title || cover.author !== S.st?.author) await mutate(call("set_book_info", { title: cover.title || S.st!.title, author: cover.author }));
  }, 900);
  // The title page built from rows, or one picture the user made with all its art and lettering.
  const modeBox = h("div", { class: "cover-mode" });
  // With a picture, the book's name and author are still asked for (the running head and the PDF).
  const fieldLabels: HTMLElement[] = [];
  for (const [k, label] of [["title", "שם הספר"], ["author", "מחבר"]] as const) {
    const input = h("input", { class: "field", dataset: { field: k }, value: c[k], oninput: () => save(), onchange: () => save.flush(), "aria-label": label });
    const lbl = h("label", { class: "lbl", dataset: { key: k }, text: label }, input);
    fieldLabels.push(lbl);
    form.append(lbl);
  }
  const fontSel = (value: string, empty: string, label: string, onPick: (v: string) => void) => {
    const sel = h("select", { class: "field", "aria-label": label, title: label }) as HTMLSelectElement;
    sel.append(h("option", { value: "", text: empty, selected: !value }));
    if (value) sel.append(h("option", { value, text: value, selected: true }));
    void (fontList ??= call<FontInfo[]>("list_fonts")).then((fs) => {
      for (const f of fs) if (f.family !== value) sel.append(h("option", { value: f.family, text: f.family }));
    });
    sel.addEventListener("change", () => onPick(sel.value));
    return sel;
  };
  const colorPick = (value: string, fallback: string, label: string, onPick: (v: string) => void) => {
    const inp = h("input", { type: "color", class: "cover-color", value: value || fallback || "#000000", "aria-label": label, title: label }) as HTMLInputElement;
    inp.addEventListener("input", () => onPick(inp.value));
    return inp;
  };
  // The look of the whole page: font, color, and where the rows stand.
  const pageBox = h("div", { class: "cover-page" });
  const drawPage = () => {
    pageBox.replaceChildren(
      h("div", { class: "row cover-opts" },
        h("label", { class: "lbl grow", text: "גופן לכל השער" }, fontSel(page.font, "גופן הכותרות", "גופן לכל השער", (v) => { page.font = v; drawRows(); save(); })),
        h("label", { class: "lbl", text: "צבע" }, h("div", { class: "row cover-opts" },
          colorPick(page.color, "#000000", "צבע לכל השער", (v) => { page.color = v; drawRows(); save(); }),
          page.color ? h("button", { class: "link small", text: "שחור", onclick: () => { page.color = ""; drawPage(); drawRows(); save(); } }) : null,
        )),
      ),
      h("div", { class: "lbl" }, "מיקום השורות", tip("״מלמעלה״ מתחיל מראש העמוד, לפי הרווח שמעל כל שורה. ״במרכז״ מעמיד את כל השורות באמצע העמוד. כששורה כלשהי קיבלה רווח גמיש, הרווחים הגמישים ממלאים את העמוד ואז זה לא משנה.")),
      h("div", { class: "seg wide", role: "group", "aria-label": "מיקום השורות" },
        ...([["", "מלמעלה"], ["center", "במרכז העמוד"]] as const).map(([v, t]) =>
          h("button", { class: page.valign === v ? "on" : "", text: t, onclick: () => { page.valign = v; drawPage(); save(); } }),
        ),
      ),
    );
  };
  const rowsBox = h("div", { class: "cover-rows" });
  const drawRows = () => {
    rowsBox.replaceChildren(
      h("div", { class: "lbl" }, "שורות השער", tip("כל שורה בשער מקבלת גודל, הדגשה, גופן וצבע משלה, ואפשר לכתוב בה כמה שורות זו מתחת לזו. ״רווח״ הוא המרחק מהשורה שמעליה במילימטרים (מעל השורה הראשונה: מראש העמוד). רווח ״גמיש״ מתחלק בשווה במקום שנשאר בעמוד, למשל כדי להוריד את המקום והשנה לתחתית. ״באותה שורה״ ממשיך את השורה הקודמת באותו קו, למשל כדי לכתוב חלק מהמילים באותיות קטנות יותר. שם הספר והמחבר נלקחים לכותרת העליונה ולמאפייני ה-PDF מהשורות שסומנו כך.")),
      ...rows.map((r, i) => {
        const roleSel = h("select", { class: "field cover-role", "aria-label": "סוג השורה" }) as HTMLSelectElement;
        for (const [v, t] of ROLES) roleSel.append(h("option", { value: v, text: t, selected: r.role === v }));
        roleSel.addEventListener("change", () => {
          r.role = roleSel.value;
          drawRows();
          save();
        });
        const move = (d: number) => {
          const j = i + d;
          if (j < 0 || j >= rows.length) return;
          [rows[i], rows[j]] = [rows[j], rows[i]];
          drawRows();
          save();
        };
        const text = h("textarea", { class: "field cover-text", dir: "rtl", rows: Math.max(1, r.text.split("\n").length), "aria-label": "הטקסט של השורה", placeholder: r.role ? "" : "למשל: ספר, בעזהי״ת, בעזרת החונן לאדם דעת…" }) as HTMLTextAreaElement;
        text.value = r.text;
        text.addEventListener("input", () => {
          r.text = text.value;
          text.rows = Math.max(1, text.value.split("\n").length);
          save();
        });
        text.addEventListener("change", () => save.flush());
        const size = h("input", { class: "field num", type: "number", step: "0.5", min: "6", max: "120", value: r.size > 0 ? String(r.size) : "", placeholder: String(ROLE_SIZE[r.role] ?? 14), "aria-label": "גודל האותיות בנקודות", title: "גודל האותיות בנקודות" }) as HTMLInputElement;
        size.addEventListener("change", () => {
          const v = Number(size.value.replace(",", "."));
          r.size = size.value.trim() && v >= 6 && v <= 120 ? v : 0;
          size.value = r.size ? String(r.size) : "";
          save();
        });
        const bold = r.bold ?? roleBold(r.role);
        const boldBtn = h("button", { class: "icon cover-bold" + (bold ? " on" : ""), text: "B", title: "מודגש", "aria-label": "מודגש", "aria-pressed": String(bold), onclick: () => {
          r.bold = !bold;
          if (r.bold === roleBold(r.role)) delete r.bold;
          drawRows();
          save();
        } });
        const flex = r.gap < 0;
        const gap = h("input", { class: "field num cover-gap", type: "number", step: "1", min: "0", max: "250", value: flex ? "" : String(r.gap), disabled: flex, "aria-label": "רווח מעל השורה במילימטרים", title: "רווח מעל השורה במילימטרים" }) as HTMLInputElement;
        gap.addEventListener("change", () => {
          const v = Number(gap.value.replace(",", "."));
          r.gap = isNaN(v) ? 0 : Math.max(0, Math.min(250, v));
          gap.value = String(r.gap);
          save();
        });
        const flexBtn = h("button", { class: "chip small" + (flex ? " on" : ""), text: "גמיש", "aria-pressed": String(flex), title: "רווח גמיש: חלק שווה מהמקום שנשאר בעמוד", onclick: () => {
          r.gap = flex ? 10 : -1;
          drawRows();
          save();
        } });
        const join = !!r.join && i > 0;
        const joinBtn = i > 0 ? h("button", { class: "chip small" + (join ? " on" : ""), text: "באותה שורה", "aria-pressed": String(join), title: "המשך את השורה הקודמת, בגודל ובמראה של השורה הזו", onclick: () => {
          if (join) delete r.join;
          else r.join = true;
          drawRows();
          save();
        } }) : null;
        return h("div", { class: "cover-row" + (join ? " joined" : "") },
          h("div", { class: "row cover-opts" },
            roleSel,
            fontSel(r.font ?? "", "גופן השער", "גופן השורה", (v) => { r.font = v; save(); }),
            h("span", { class: "grow" }),
            h("button", { class: "icon", text: "↑", title: "העלה", "aria-label": "העלה את השורה", disabled: i === 0, onclick: () => move(-1) }),
            h("button", { class: "icon", text: "↓", title: "הורד", "aria-label": "הורד את השורה", disabled: i === rows.length - 1, onclick: () => move(1) }),
            h("button", { class: "icon", text: "✕", title: "הסר את השורה", "aria-label": "הסר את השורה", onclick: () => {
              rows.splice(i, 1);
              drawRows();
              save();
            } }),
          ),
          text,
          h("div", { class: "row cover-opts" },
            h("span", { class: "muted small", text: "גודל" }), size, boldBtn,
            colorPick(r.color ?? "", page.color, "צבע השורה", (v) => { r.color = v; save(); }),
            ...(join ? [] : [h("span", { class: "muted small", text: "רווח מעל" }), gap, flexBtn]),
            joinBtn,
          ),
        );
      }),
      h("button", { class: "link small", text: "+ שורה", onclick: () => {
        rows.push({ role: "", text: "", size: 0, gap: 6 });
        drawRows();
        rowsBox.querySelectorAll<HTMLTextAreaElement>("textarea")[rows.length - 1]?.focus();
      } }),
    );
  };
  drawPage();
  drawRows();
  form.append(pageBox, rowsBox);
  // A frame and an ornament from the ornaments library, redrawn in place
  // (the fields above keep their own state).
  const lib = h("div", { class: "lib-slots" });
  const drawLib = () => {
    const cv = S.st!.cover;
    const set = async (patch: Partial<typeof cv>) => {
      save.flush();
      await mutate(call("set_cover", { cover: { ...S.st!.cover, ...patch } }));
      drawLib();
    };
    lib.replaceChildren(
      ...[
        h("div", { class: "lbl", text: "מהספרייה" }),
        libSlot("מסגרת", "frame", cv.frame, (img) => set({ frame: img })),
        cv.frame ? frameBleed(cv.frame_bleed, (v) => set({ frame_bleed: v })) : null,
        libSlot("עיטור", "ornament", cv.ornament, (img) => set({ ornament: img })),
      ].filter((x): x is HTMLElement => !!x),
    );
  };
  drawLib();
  form.append(lib);
  // Picked "one picture" but no picture yet: the fields stay as they are.
  let wantImage = !!c.image;
  const drawMode = () => {
    const cv = S.st!.cover;
    const ro = !!S.st?.readonly;
    const image = wantImage || !!cv.image;
    const set = async (patch: Partial<typeof cv>) => {
      save.flush();
      await mutate(call("set_cover", { cover: { ...S.st!.cover, ...patch } }));
      drawMode();
    };
    const pick = async () => {
      const path = await call<string | null>("pick_file", { title: "תמונת השער", exts: ["png", "jpg", "jpeg"] });
      if (!path) return;
      try {
        const img = await call<LibImg>("library_use", { path });
        await set({ image: img });
        toast("התמונה נקבעה כעמוד השער");
      } catch (e) {
        toast((e as Error).message, { error: true });
      }
    };
    const seg = h(
      "div",
      { class: "seg wide", role: "group", "aria-label": "איך בנוי השער" },
      ...([["fields", "משורות"], ["image", "תמונה אחת"]] as const).map(([v, t]) =>
        h("button", {
          class: (v === "image") === image ? "on" : "",
          text: t,
          disabled: ro,
          onclick: async () => {
            if ((v === "image") === image) return;
            wantImage = v === "image";
            if (!wantImage && S.st!.cover.image) await set({ image: null });
            else drawMode();
          },
        }),
      ),
    );
    const parts: (HTMLElement | null)[] = [h("div", { class: "lbl", text: "איך בנוי השער" }), h("div", { class: "seg-note" }, seg)];
    if (image) {
      const fill = h("select", { class: "field", "aria-label": "מקום התמונה בעמוד", disabled: ro }) as HTMLSelectElement;
      for (const [v, t] of [["page", "על כל הדף, עד הקצוות"], ["margins", "בתוך השוליים"]]) fill.append(h("option", { value: v, text: t, selected: (cv.image_fill === "margins" ? "margins" : "page") === v }));
      fill.addEventListener("change", () => void set({ image_fill: fill.value === "margins" ? "margins" : "" }));
      const stretch = h("input", { type: "checkbox", checked: !!cv.image_stretch, disabled: ro }) as HTMLInputElement;
      stretch.addEventListener("change", () => void set({ image_stretch: stretch.checked }));
      parts.push(
        h(
          "div",
          { class: "lib-slot" },
          h("span", { class: "small strong" }, "תמונה", tip("התמונה היא כל עמוד השער, עם שם הספר, המחבר וכל העיטורים שבה. לדפוס כדאי תמונה בגודל הדף וב-300 נקודות לאינץ׳ לפחות (לספר 17 על 24 ס״מ: 2000 פיקסלים ברוחב ו-2835 בגובה). שם הספר והמחבר שלמטה משמשים לכותרת העליונה ולמאפייני ה-PDF בלבד.")),
          h("span", { class: "muted small ellipsis grow", dir: "auto", text: cv.image ? cv.image.name : "לא נבחרה" }),
          h("button", { class: "pill small", text: cv.image ? "החלף" : "בחר תמונה…", disabled: ro, onclick: () => void pick() }),
        ),
        cv.image
          ? h(
              "div",
              { class: "gen-form" },
              h("label", { class: "lbl", text: "מקום בעמוד" }, fill),
              h("label", { class: "chk" }, stretch, "למתוח למילוי המקום (בלי לשמור על היחס בין הרוחב לגובה)"),
              cv.image.w_px && cv.image.h_px ? h("div", { class: "muted small", text: `רוחב ${cv.image.w_px} פיקסלים, גובה ${cv.image.h_px}` }) : null,
            )
          : null,
      );
    }
    modeBox.replaceChildren(...parts.filter((x): x is HTMLElement => !!x));
    // With a picture, only the book's name and author are still asked for.
    for (const l of fieldLabels) l.hidden = !image;
    pageBox.hidden = image;
    rowsBox.hidden = image;
    lib.hidden = image;
  };
  form.prepend(modeBox);
  drawMode();
  return form;
}

/** Whether the title page's frame runs off the page, into the bleed. */
function frameBleed(on: boolean | undefined, set: (v: boolean) => void): HTMLElement {
  const box = h("input", { type: "checkbox", checked: !!on, disabled: !!S.st?.readonly }) as HTMLInputElement;
  box.addEventListener("change", () => set(box.checked));
  return h(
    "label",
    { class: "chk" },
    box,
    "המסגרת עד קצה הדף",
    tip("המסגרת נמשכת עד קצה הדף ו-3 מ״מ מעבר לו, אל שולי הגלישה, והחיתוך עובר בתוכה. בלי הסימון היא נעצרת 6 מ״מ לפני הקצה, כדי שלא ייחתך ממנה דבר."),
  );
}

/** The back of the title page: free lines, set small and low on the page. */
function backForm(partId: string): HTMLElement {
  const c = S.st!.cover;
  const box = h("textarea", {
    class: "field back-text",
    rows: 12,
    dir: "rtl",
    "aria-label": "גב השער",
    placeholder: "© כל הזכויות שמורות למחבר\nשם המחבר\nלהשגת הספר: כתובת, טלפון",
  }) as HTMLTextAreaElement;
  box.value = c.back ?? "";
  // Text typed into the part before the form existed starts the form off.
  if (!box.value.trim()) {
    void call<Para[]>("part_paragraphs", { partId }).then((ps) => {
      const old = ps.map((p) => p.text.trim()).filter(Boolean).join("\n");
      if (old && !box.value.trim()) box.value = old;
    });
  }
  const save = debounce(async () => {
    await mutate(call("set_cover", { cover: { ...S.st!.cover, back: box.value } }));
  }, 600);
  box.addEventListener("input", () => save());
  box.addEventListener("blur", () => save.flush());
  const sample = () => {
    const cv = S.st!.cover;
    const lines = [
      `© כל הזכויות שמורות${cv.author ? " למחבר" : ""}`,
      cv.author || "שם המחבר",
      "",
      "אין להעתיק, לצלם, לשכפל או להפיץ חלק כלשהו מהספר בשום צורה ובשום אמצעי ללא רשות בכתב מהמחבר",
      "",
      "להשגת הספר ולהערות:",
      `${cv.place || "כתובת"} · טלפון: `,
      "דוא״ל: ",
      "",
      cv.year || "",
    ];
    box.value = lines.join("\n").trim();
    save();
    box.focus();
  };
  return h(
    "div",
    { class: "gen-form" },
    h("h3", {}, "גב השער", tip("כל שורה כאן היא שורה בעמוד, באותיות קטנות, ממורכזת בתחתית העמוד. שורה ריקה מוסיפה רווח.")),
    box,
    h("div", { class: "row" }, h("button", { class: "pill small", text: "הכנס נוסח מקובל", onclick: async () => {
      if (box.value.trim() && !(await confirmBox("להחליף את הטקסט הקיים בנוסח המקובל?", "החלף"))) return;
      sample();
    } })),
  );
}

/** Pictures already fetched from the book, as data URLs, by asset path. */
const imageUrls = new Map<string, Promise<string>>();
export function imageUrl(path: string): Promise<string> {
  let p = imageUrls.get(path);
  if (!p) {
    p = call<string>("image_data", { path });
    p.catch(() => imageUrls.delete(path));
    imageUrls.set(path, p);
  }
  return p;
}

/** When the editor last told the backend that the user is typing. */
let lastTypingPing = 0;

/** Holds the layout back while the user types (at most one call every 200 ms). */
function holdLayout() {
  const now = Date.now();
  if (now - lastTypingPing < 200) return;
  lastTypingPing = now;
  void call("typing").catch(() => {});
}

/** The scroller a block of the editor sits in, wherever the editor is
 * mounted (the text tab, the writing mode). */
function scrollerOf(el: HTMLElement): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const o = getComputedStyle(p).overflowY;
    if ((o === "auto" || o === "scroll") && p.scrollHeight > p.clientHeight) return p;
  }
  return null;
}

/** How much of the top of a scroller its sticky bars (the editor's toolbar)
 * cover. */
function stickyCover(sc: HTMLElement): number {
  const top = sc.getBoundingClientRect().top;
  let cover = 0;
  for (const c of Array.from(sc.children) as HTMLElement[]) {
    if (c.hidden || getComputedStyle(c).position !== "sticky") continue;
    const r = c.getBoundingClientRect();
    if (r.top - top < 4) cover = Math.max(cover, r.bottom - top);
  }
  return cover;
}

/** Scrolls the editor until `el` (or the cursor in it, in a long
 * paragraph) stands in view, below the toolbar. A paragraph far off keeps
 * only an estimated height until it comes near (content-visibility), so one
 * scroll lands off once those around the target take their real height: the
 * scroll is corrected frame by frame until the target stays put. */
export function reveal(el: HTMLElement, at: "nearest" | "center" = "nearest") {
  const sc = scrollerOf(el);
  if (!sc) return void el.scrollIntoView({ block: at });
  let stop = false;
  const quit = () => (stop = true);
  sc.addEventListener("wheel", quit, { once: true, passive: true });
  sc.addEventListener("pointerdown", quit, { once: true });
  const target = (): DOMRect => {
    const r = el.getBoundingClientRect();
    const sel = getSelection();
    if (r.height > sc.clientHeight / 2 && sel?.rangeCount && el.contains(sel.anchorNode)) {
      const c = sel.getRangeAt(0).getClientRects()[0];
      if (c && c.height) return c;
    }
    return r;
  };
  let tries = 0;
  let still = 0;
  const step = () => {
    if (stop || !el.isConnected) return;
    const box = sc.getBoundingClientRect();
    const top = box.top + stickyCover(sc) + 8;
    const bottom = box.bottom - 8;
    const r = target();
    const h = Math.min(r.height, bottom - top);
    let d = 0;
    if (at === "center") d = r.top + h / 2 - (top + bottom) / 2;
    else if (r.top < top || r.top + h > bottom) d = r.top - (top + (bottom - top) / 3);
    if (Math.abs(d) > 1) sc.scrollTop += d;
    still = Math.abs(d) > 1 ? 0 : still + 1;
    if (still < 4 && ++tries < 40) requestAnimationFrame(step);
    else {
      sc.removeEventListener("wheel", quit);
      sc.removeEventListener("pointerdown", quit);
    }
  };
  step();
}

export class Editor {
  el: HTMLElement;
  partId = "";
  private dirty = new Map<string, HTMLElement>();
  private flushTimer = debounce(() => void this.flushAll(), 400);
  private caretTimer = debounce(() => void this.reportCaret(), 250);
  private seq = 0;
  currentParId = "";
  /** Paragraphs picked together to delete at once (Shift or Ctrl and a
   * click), the one the range is counted from, and its other end. */
  private picked = new Set<string>();
  private pickAnchor = "";
  private pickEnd = "";
  /** Cells picked to merge (dragged over, or Shift and a click): the
   * table's first row, and two corners as (row, column) in it. */
  private cellPick: { first: HTMLElement; a: [number, number]; b: [number, number] } | null = null;
  /** Where a drag over cells started. */
  private cellDrag: { first: HTMLElement; at: [number, number] } | null = null;

  constructor() {
    this.el = h("div", { class: "editor", dir: "rtl", tabIndex: -1 });
    document.addEventListener("selectionchange", () => {
      if (this.el.contains(document.activeElement)) this.caretTimer();
    });
    this.el.addEventListener("mousedown", (e) => this.onPickMouse(e), true);
    this.el.addEventListener("keydown", (e) => this.onPickKey(e));
    this.el.addEventListener("contextmenu", (e) => this.contextMenu(e));
    // A click anywhere else (but on the bar of the selection) lets go of it.
    document.addEventListener("mousedown", (e) => {
      const t = e.target as Node;
      if (this.picked.size && !this.el.contains(t) && !document.getElementById("sel-bar")?.contains(t) && !(t as HTMLElement).closest?.(".modal-back, .menu")) this.clearPicks();
    });
  }

  // ----- picking several paragraphs

  private blocks(): HTMLElement[] {
    return [...this.el.querySelectorAll<HTMLElement>(":scope > .blk")];
  }

  private blockOf(id: string): HTMLElement | null {
    return id ? this.el.querySelector<HTMLElement>(`:scope > .blk[data-id="${id}"]`) : null;
  }

  private onPickMouse(e: MouseEvent) {
    if (e.button !== 0) return;
    const t = e.target as HTMLElement;
    const blk = t.closest<HTMLElement>(".blk");
    const add = e.ctrlKey || e.metaKey;
    if (!blk || !this.el.contains(blk) || (t.closest(".blk-pic-tools") && !e.shiftKey && !add)) {
      if (this.picked.size && !e.shiftKey && !add) this.clearPicks();
      return;
    }
    const id = blk.dataset.id!;
    if (e.shiftKey) {
      const from = this.pickAnchor || this.currentBlock()?.dataset.id || "";
      // Shift and a click in the paragraph being typed in selects text in it, as usual.
      if (!this.picked.size && (!from || from === id)) return;
      e.preventDefault();
      e.stopPropagation();
      this.pickRange(from || id, id);
    } else if (add) {
      e.preventDefault();
      e.stopPropagation();
      if (!this.picked.size) {
        const cur = this.currentBlock()?.dataset.id;
        if (cur && cur !== id) this.picked.add(cur);
      }
      if (this.picked.has(id)) this.picked.delete(id);
      else this.picked.add(id);
      this.pickAnchor = this.pickEnd = id;
      this.afterPick();
    } else if (this.picked.size) this.clearPicks();
  }

  private pickRange(from: string, to: string) {
    const all = this.blocks().map((b) => b.dataset.id!);
    let a = all.indexOf(from);
    let b = all.indexOf(to);
    if (a < 0) a = b;
    if (b < 0) return;
    this.picked = new Set(all.slice(Math.min(a, b), Math.max(a, b) + 1));
    this.pickAnchor = all[a];
    this.pickEnd = all[b];
    this.afterPick();
  }

  /** Picks every paragraph of the part, or from one to its end. */
  pickAll(fromId?: string) {
    const all = this.blocks();
    if (!all.length) return;
    this.pickRange(fromId ?? all[0].dataset.id!, all[all.length - 1].dataset.id!);
  }

  private afterPick() {
    if (!this.picked.size) return this.clearPicks();
    getSelection()?.removeAllRanges();
    if (document.activeElement !== this.el) this.el.focus({ preventScroll: true });
    this.syncPicks();
    this.blockOf(this.pickEnd)?.scrollIntoView({ block: "nearest" });
  }

  clearPicks() {
    if (!this.picked.size && !this.el.classList.contains("picking")) return;
    this.picked.clear();
    this.pickAnchor = this.pickEnd = "";
    this.syncPicks();
  }

  private syncPicks() {
    let words = 0;
    let pics = 0;
    for (const b of this.blocks()) {
      const on = this.picked.has(b.dataset.id!);
      b.classList.toggle("picked", on);
      if (!on) continue;
      if (b.dataset.image) pics++;
      else words += (b.querySelector(".blk-text")?.textContent ?? "").split(/\s+/).filter(Boolean).length;
    }
    const n = this.picked.size;
    this.el.classList.toggle("picking", n > 0);
    if (!n) return selectionBar("editor", null);
    const what = n === 1 ? "נבחרה פסקה אחת" : `נבחרו ${n.toLocaleString("he-IL")} פסקאות`;
    const extra = [words ? `${words.toLocaleString("he-IL")} מילים` : "", pics ? (pics === 1 ? "תמונה אחת" : `${pics} תמונות`) : ""].filter(Boolean).join(", ");
    const all = n === this.blocks().length;
    const joinable = this.mergeRuns().length > 0;
    selectionBar("editor", extra ? `${what} (${extra})` : what, [
      ...(joinable ? [{ label: "אחד לפסקה אחת", title: "מחבר את הפסקאות הרצופות שנבחרו לפסקה אחת, עם רווח ביניהן (Ctrl+J). לשורות שהגיעו שבורות מהמקור.", onClick: () => void this.mergePicked() }] : []),
      ...(this.pickedTextIds().length ? [{ label: "סגנון", title: "החלת סגנון אחד על כל הפסקאות שנבחרו. אפשר לבטל עם Ctrl+Z.", onClick: (e: MouseEvent) => this.pickedStyleMenu(e.currentTarget as HTMLElement) }] : []),
      { label: "מספר", title: "רק הפסקאות שסומנו כך ימוספרו (א. ב. ג.), והמספור מתחיל מחדש בכל פרק.", onClick: () => void this.numberPicked(true) },
      { label: "מחק", danger: true, title: "מחיקת הפסקאות שנבחרו (Delete). אפשר לבטל עם Ctrl+Z.", onClick: () => void this.deletePicked() },
      ...(all ? [] : [{ label: "בחר את כל החלק", title: "Ctrl+A", onClick: () => this.pickAll() }]),
      { label: "בטל בחירה", title: "Esc", onClick: () => this.leavePicks() },
    ]);
  }

  /** Lets go of the picked paragraphs and goes back to typing in the last one. */
  private leavePicks(to?: string) {
    const id = to ?? this.pickEnd;
    this.clearPicks();
    const t = this.blockOf(id)?.querySelector<HTMLElement>(".blk-text");
    if (t) {
      t.focus();
      setCaret(t, "end");
    }
  }

  private onPickKey(e: KeyboardEvent) {
    if (e.target !== this.el || !this.picked.size) return;
    const mod = e.ctrlKey || e.metaKey;
    const all = this.blocks().map((b) => b.dataset.id!);
    const at = all.indexOf(this.pickEnd);
    let done = true;
    if (e.key === "Delete" || e.key === "Backspace") void this.deletePicked();
    else if (e.key === "Escape") this.leavePicks();
    else if (mod && e.code === "KeyA") this.pickAll();
    else if (mod && e.code === "KeyJ") void this.mergePicked();
    else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && !mod) {
      const next = all[Math.max(0, Math.min(all.length - 1, at + (e.key === "ArrowDown" ? 1 : -1)))];
      if (e.shiftKey) this.pickRange(this.pickAnchor, next);
      else this.leavePicks(next);
    } else if (!mod && !e.altKey && e.key.length === 1) {
      // Typing goes back to the text, and does not replace the picked paragraphs.
      this.leavePicks();
      done = false;
    } else done = false;
    if (done) {
      e.preventDefault();
      e.stopPropagation();
    }
  }

  /** Starts picking paragraphs at one (Shift+click goes on from it). */
  pickFrom(id: string) {
    if (this.blockOf(id)) this.pickRange(id, id);
  }

  /** What the editor knows of a paragraph of the open part. */
  blockInfo(id: string): { image: boolean; pageBreak: boolean } | null {
    const b = this.blockOf(id);
    return b ? { image: !!b.dataset.image, pageBreak: !!b.dataset.pageBreak } : null;
  }

  /** Deletes one paragraph of the open part by its id. */
  async deleteById(id: string) {
    const b = this.blockOf(id);
    if (b) await this.deleteBlock(b);
  }

  /** Opens the style menu of a paragraph at a point on the screen. */
  styleMenuAt(id: string, x: number, y: number) {
    const b = this.blockOf(id);
    if (!b) return;
    const spot = h("div", { style: { position: "fixed", left: `${x}px`, top: `${y}px`, width: "0", height: "0" } });
    document.body.append(spot);
    this.styleMenu(b, spot);
    spot.remove();
  }

  /** The right-click menu of the text: our own, in place of the webview's. */
  private contextMenu(e: MouseEvent) {
    const blk = (e.target as HTMLElement).closest<HTMLElement>(".blk");
    if (!blk || !this.el.contains(blk)) return;
    e.preventDefault();
    const ro = !!S.st?.readonly;
    const id = blk.dataset.id!;
    if (this.picked.size && !this.picked.has(id)) this.clearPicks();
    if (this.picked.size) {
      const n = this.picked.size;
      const runs = this.mergeRuns();
      return menuAt(e.clientX, e.clientY, [
        ...(this.pickedTextIds().length
          ? [{ label: "סגנון הפסקאות שנבחרו…", disabled: ro, onClick: () => this.pickedStyleMenuAt(e.clientX, e.clientY) }]
          : []),
        { label: "", sep: true, onClick: () => {} },
        { label: "אחד לפסקה אחת", hint: "Ctrl+J", disabled: ro || !runs.length, onClick: () => void this.mergePicked() },
        { label: "מספר את הפסקאות שנבחרו", disabled: ro, onClick: () => void this.numberPicked(true) },
        { label: "הסר מספור מהפסקאות שנבחרו", disabled: ro || ![...this.picked].some((x) => this.isNumbered(x)), onClick: () => void this.numberPicked(false) },
        { label: n === 1 ? "מחק את הפסקה" : `מחק ${n.toLocaleString("he-IL")} פסקאות`, hint: "Delete", disabled: ro, onClick: () => void this.deletePicked() },
        { label: "", sep: true, onClick: () => {} },
        { label: "בחר את כל החלק", hint: "Ctrl+A", onClick: () => this.pickAll() },
        { label: "בטל בחירה", hint: "Esc", onClick: () => this.leavePicks() },
      ]);
    }
    const sel = getSelection();
    const hasSel = !!sel && !sel.isCollapsed && blk.contains(sel.anchorNode);
    const text = blk.querySelector<HTMLElement>(".blk-text");
    menuAt(e.clientX, e.clientY, [
      { label: "גזור", hint: "Ctrl+X", disabled: ro || !hasSel || !text, onClick: () => document.execCommand("cut") },
      { label: "העתק", hint: "Ctrl+C", disabled: !hasSel, onClick: () => document.execCommand("copy") },
      { label: "הדבק", hint: "Ctrl+V", disabled: ro || !text, onClick: () => void this.pasteFromClipboard(text!) },
      { label: "", sep: true, onClick: () => {} },
      ...(text ? [{ label: "סגנון הפסקה…", onClick: () => this.styleMenuAt(id, e.clientX, e.clientY) }] : []),
      ...(text && !blk.dataset.image ? [{ label: "הוסף למפתח…", hint: "Ctrl+Alt+I", disabled: ro || !hasSel, onClick: () => addToIndex(sel!.toString(), id) }] : []),
      ...(text && !blk.dataset.image ? [{ label: "הוסף למפתח מקורות…", disabled: ro || !hasSel, onClick: () => void addSource(sel!.toString(), id) }] : []),
      ...(text && !blk.dataset.image
        ? [this.isNumbered(id)
            ? { label: "הסר מספור מהפסקה", disabled: ro, onClick: () => void this.numberPicked(false, [id]) }
            : { label: "מספר את הפסקה", disabled: ro, onClick: () => void this.numberPicked(true, [id]) }]
        : []),
      ...(blk.dataset.row
        ? [
            { label: "", sep: true, onClick: () => {} },
            { label: "שורה מעל", disabled: ro, onClick: () => void this.addRow(blk, false, this.cellIndex(blk)) },
            { label: "שורה מתחת", hint: "Enter", disabled: ro, onClick: () => void this.addRow(blk, true, this.cellIndex(blk)) },
            { label: "עמודה מימין", disabled: ro, onClick: () => void this.addColumn(blk, this.cellIndex(blk), false) },
            { label: "עמודה משמאל", disabled: ro, onClick: () => void this.addColumn(blk, this.cellIndex(blk), true) },
            { label: "מחק את השורה", disabled: ro, onClick: () => void this.deleteRow(blk) },
            { label: "מחק את העמודה", disabled: ro, onClick: () => void this.deleteColumn(blk, this.cellIndex(blk)) },
            { label: "מחק את הטבלה", disabled: ro, onClick: () => void this.deleteTable(blk) },
            { label: "", sep: true, onClick: () => {} },
          ]
        : [{ label: "טבלה אחרי הפסקה", disabled: ro, onClick: () => { this.placeCaret(id, 0); void this.insertTable(); } }]),
      { label: "הוסף כאן מקובץ Word…", disabled: ro, onClick: () => void this.insertWord(undefined, id) },
      { label: "חוצץ אחרי הפסקה (מדור חדש)", disabled: ro, onClick: () => { this.placeCaret(id, 0); void this.insertDivider(); } },
      { label: "", sep: true, onClick: () => {} },
      { label: "בחר פסקאות מכאן", hint: "Shift+לחיצה", onClick: () => this.pickRange(id, id) },
      { label: "בחר מכאן עד סוף החלק", onClick: () => this.pickAll(id) },
      { label: "", sep: true, onClick: () => {} },
      { label: "מחק את הפסקה", disabled: ro, onClick: () => void this.deleteBlock(blk) },
    ]);
  }

  /** Paste from the menu: goes through the same path as Ctrl+V. */
  private async pasteFromClipboard(text: HTMLElement) {
    let raw = "";
    try {
      raw = await navigator.clipboard.readText();
    } catch {
      return void toast("אין גישה ללוח. אפשר להדביק עם Ctrl+V.");
    }
    if (!raw) return;
    text.focus();
    const dt = new DataTransfer();
    dt.setData("text/plain", raw);
    text.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
  }

  /** The picked text paragraphs, in runs of two or more that follow one
   * another (a picture or a paragraph left out ends a run). */
  private mergeRuns(): HTMLElement[][] {
    const runs: HTMLElement[][] = [];
    let cur: HTMLElement[] = [];
    for (const b of this.blocks()) {
      if (this.picked.has(b.dataset.id!) && !b.dataset.image && !b.dataset.row) cur.push(b);
      else {
        if (cur.length > 1) runs.push(cur);
        cur = [];
      }
    }
    if (cur.length > 1) runs.push(cur);
    return runs;
  }

  /** Joins each run of picked paragraphs into its first one, with a space
   * between them, as one step to undo. The first keeps its style. */
  async mergePicked() {
    if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
    const runs = this.mergeRuns();
    if (!runs.length) return void toast("בחר לפחות שתי פסקאות רצופות כדי לאחד אותן");
    await this.flushAll();
    const items: ParaIn[] = [];
    const remove: string[] = [];
    for (const run of runs) {
      const first = this.toIn(run[0]);
      let text = first.text;
      const spans = [...first.spans];
      for (const b of run.slice(1)) {
        const x = this.toIn(b);
        if (!x.text.trim()) {
          remove.push(x.id!);
          continue;
        }
        if (text.trim() && !/\s$/.test(text) && !/^\s/.test(x.text)) text += " ";
        spans.push(...shiftSpans(x.spans, clen(text)));
        text += x.text;
        remove.push(x.id!);
      }
      items.push({ ...first, text, spans });
    }
    const joined = runs.reduce((n, r) => n + r.length, 0);
    for (const id of remove) this.dirty.delete(id);
    await mutate(call("replace_paragraphs", { partId: this.partId, remove, after: null, new: items, label: `איחוד ${joined} פסקאות` }));
    this.clearPicks();
    for (const [i, run] of runs.entries()) {
      renderText(run[0].querySelector(".blk-text") as HTMLElement, items[i].text, items[i].spans);
      run.slice(1).forEach((b) => b.remove());
    }
    this.leavePicks(runs[runs.length - 1][0].dataset.id);
    toast(runs.length === 1 ? `${joined} פסקאות אוחדו לאחת` : `${joined} פסקאות אוחדו ל-${runs.length} פסקאות`, { action: "בטל", onAction: () => emit("undo-request") });
  }

  /** Deletes the picked paragraphs, as one step to undo. */
  /** Marks the picked paragraphs (or one paragraph) to be numbered, or
   * takes the mark off. */
  async numberPicked(on: boolean, ids?: string[]) {
    if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
    const list = ids ?? this.blocks().filter((b) => this.picked.has(b.dataset.id!) && !b.dataset.image).map((b) => b.dataset.id!);
    if (!list.length) return void toast("סמן קודם פסקאות (Shift ולחיצה), ואז בחר למספר אותן");
    await this.flushAll();
    await mutate(call("set_paragraphs_numbered", { ids: list, on }));
    const n = list.length;
    toast(on ? (n === 1 ? "הפסקה תמוספר" : `${n.toLocaleString("he-IL")} פסקאות ימוספרו`) : n === 1 ? "המספור הוסר מהפסקה" : `המספור הוסר מ-${n.toLocaleString("he-IL")} פסקאות`);
  }

  /** Whether a paragraph is marked to be numbered. */
  private isNumbered(id: string) {
    return (S.st?.par_numbered ?? []).includes(id);
  }

  async deletePicked() {
    if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
    const blocks = this.blocks().filter((b) => this.picked.has(b.dataset.id!));
    if (!blocks.length) return;
    await this.flushAll();
    const ids = blocks.map((b) => b.dataset.id!);
    const n = ids.length;
    let near = blocks[blocks.length - 1].nextElementSibling as HTMLElement | null;
    if (!near?.classList.contains("blk")) near = blocks[0].previousElementSibling as HTMLElement | null;
    for (const id of ids) this.dirty.delete(id);
    await mutate(call("replace_paragraphs", { partId: this.partId, remove: ids, after: null, new: [], label: n === 1 ? "מחיקת פסקה" : `מחיקת ${n} פסקאות` }));
    this.clearPicks();
    if (n === this.blocks().length) await this.load(this.partId);
    else {
      blocks.forEach((b) => b.remove());
      const t = near?.classList.contains("blk") ? (near.dataset.image ? this.textSibling(near, true) ?? this.textSibling(near, false) : near)?.querySelector<HTMLElement>(".blk-text") : null;
      if (t) {
        t.focus();
        setCaret(t, "start");
      }
    }
    toast(n === 1 ? "הפסקה נמחקה" : `נמחקו ${n.toLocaleString("he-IL")} פסקאות`, { action: "בטל", onAction: () => emit("undo-request") });
  }

  /** The load under way, so a jump to a paragraph can wait for it: a jump
   * made into the old text would be wiped out when the new one comes in. */
  private loading: Promise<void> = Promise.resolve();

  load(partId: string): Promise<void> {
    const p = this.loadNow(partId);
    this.loading = p;
    return p;
  }

  /** Resolves once no load of the editor is under way. */
  async ready() {
    let p: Promise<void>;
    do {
      p = this.loading;
      await p.catch(() => {});
    } while (p !== this.loading);
  }

  private async loadNow(partId: string) {
    await this.fill(partId);
    // The notes under the text follow the part opened, whatever it is: a part
    // drawn as a form (the title page, its back, the contents) or an empty
    // one has none, and must not go on showing the notes of the part before.
    if (this.partId === partId) emit("editor-loaded", partId);
  }

  private async fill(partId: string) {
    this.clearPicks();
    // The paragraph the cursor stood in belongs to the part left behind: kept,
    // a click in the title page's fields would report it and jump the pages
    // back to where the cursor was in that part.
    if (partId !== this.partId) this.currentParId = "";
    this.partId = partId;
    const my = ++this.seq;
    const part = S.st?.parts.find((p) => p.id === partId);
    if (!part) {
      this.el.replaceChildren();
      return;
    }
    if (part.kind === "copyright") {
      this.el.replaceChildren(backForm(partId));
      return;
    }
    if (part.kind === "cover") {
      this.el.replaceChildren(h("h3", {}, "שער הספר", tip("השער נבנה משורות שאתה מסדר ומעצב, או מתמונה אחת שהכנת. שם הספר והמחבר משמשים גם בכותרת העליונה ובמאפייני ה-PDF.")), coverForm());
      return;
    }
    if (part.kind === "toc") return this.renderToc(part);
    if (part.kind === "index" && part.auto) return part.index_list === "sources" ? sourcesPartView(this.el) : indexPartView(this.el);
    if (part.page) {
      this.el.replaceChildren(dedicationForm(partId, part.page, () => void this.load(partId)));
      return;
    }
    const offer = part.kind === "dedication" && !part.words ? offerTemplates(partId, () => void this.load(partId)) : null;
    const paras = await call<Para[]>("part_paragraphs", { partId });
    if (my !== this.seq) return;
    this.el.replaceChildren();
    if (offer) this.el.append(offer);
    if (!paras.length) {
      this.el.append(
        h(
          "div",
          { class: "empty-state" },
          h("p", { class: "strong", text: "החלק הזה ריק" }),
          h("p", { class: "muted", text: "התחל להקליד, הדבק טקסט, הוסף טקסט מקובץ Word, או הוסף תמונה (למשל סריקה של מכתב הסכמה)." }),
          h(
            "div",
            { class: "row center" },
            h("button", { class: "pill primary", text: "התחל לכתוב", onclick: () => void this.insertFirst() }),
            S.st?.readonly ? null : h("button", { class: "pill", text: "הוסף תמונה", onclick: () => void this.insertImage() }),
            S.st?.readonly ? null : h("button", { class: "pill", text: "הוסף מקובץ Word", onclick: () => void this.insertWord() }),
          ),
        ),
      );
      return;
    }
    const frag = document.createDocumentFragment();
    for (const p of paras) frag.append(this.makeBlock(p));
    this.el.append(frag);
    this.showWidths();
  }

  /** Shows each table's settings in its cells: the widths from Word, the
   * alignment of its columns, and its header row in bold. */
  private showWidths() {
    let meta: TableMeta | undefined;
    let first = true;
    // The row's place in its table.
    let k = 0;
    for (const b of this.blocks()) {
      if (!b.dataset.row) {
        meta = undefined;
        first = true;
        k = 0;
        continue;
      }
      if (b.dataset.tstart) {
        meta = this.tableMeta(b);
        first = true;
        k = 0;
      }
      const widths = meta?.widths ?? [];
      const ms = meta?.merges ?? [];
      const text = b.querySelector(".blk-text") as HTMLElement;
      const cells = cellsOf(text);
      cells.forEach((c, i) => {
        // A merged cell takes the room of its columns; the cells it covers
        // across are hidden, and those below it show as its continuation.
        const m = mergeAt(ms, k, i);
        const cols = m && i === m.col ? m.cols : 1;
        const w = widths.length === cells.length ? widths.slice(i, i + cols).reduce((a, x) => a + x, 0) * 100 : cols;
        c.style.flexGrow = widths.length === cells.length || cols > 1 ? String(w) : "";
        c.classList.toggle("m-hide", !!m && i !== m.col);
        c.classList.toggle("m-down", !!m && i === m.col && k > m.row);
        c.classList.toggle("m-open", !!m && i === m.col && k < m.row + m.rows - 1);
        c.contentEditable = text.dataset.ro || (m && (k !== m.row || i !== m.col)) ? "false" : "true";
        const a = meta?.align?.[i];
        c.style.textAlign = a === "center" ? "center" : a === "left" ? "left" : "";
      });
      b.classList.toggle("thead", first && !!meta?.header);
      first = false;
      k++;
    }
  }

  private async insertFirst() {
    const ids = await mutate(call<string[]>("replace_paragraphs", { partId: this.partId, remove: [], after: null, new: [{ id: null, style: "body", text: "", spans: [] }], label: "הוספת פסקה" }));
    await this.load(this.partId);
    this.el.querySelector<HTMLElement>(`.blk[data-id="${ids[0]}"] .blk-text`)?.focus();
  }

  /** The table of contents: built from the headings, and each line can be
   * retyped by hand or left out. */
  private renderToc(_part: Part) {
    const hs = S.lay?.headings.filter((x) => x.toc) ?? [];
    const ro = !!S.st?.readonly;
    const row = (x: (typeof hs)[number]) => {
      const own = () => S.st?.toc_overrides?.[x.id];
      const out = () => !!S.st?.toc_hidden?.includes(x.id);
      const input = h("input", { class: "field toc-text", value: own() ?? x.text, placeholder: x.text, "aria-label": `שורת תוכן: ${x.text}`, disabled: ro }) as HTMLInputElement;
      const shown = h("input", { type: "checkbox", checked: !out(), disabled: ro, title: "מופיע בתוכן העניינים" }) as HTMLInputElement;
      const reset = h("button", { class: "link small", text: "מקור", title: "החזר לטקסט של הכותרת" });
      const el = h(
        "div",
        { class: "toc-row toc-edit", style: { paddingInlineStart: `${(x.depth - 1) * 16}px` } },
        shown,
        input,
        reset,
        h("span", { class: "muted small", text: `עמ׳ ${S.lay?.pages[x.page]?.label || x.page + 1}` }),
      );
      const sync = () => {
        reset.hidden = own() === undefined;
        el.classList.toggle("off", out());
      };
      const save = async (text: string | null) => {
        const t = text?.trim();
        await mutate(call("set_toc_entry", { parId: x.id, text: t && t !== x.text ? t : null, hidden: !shown.checked }));
        sync();
      };
      input.addEventListener("change", () => void save(input.value));
      input.addEventListener("keydown", (e) => {
        if (e.key === "Enter") input.blur();
        if (e.key === "Escape") {
          input.value = own() ?? x.text;
          input.blur();
        }
      });
      shown.addEventListener("change", () => void save(own() ?? null));
      reset.addEventListener("click", () => {
        input.value = x.text;
        void save(null);
      });
      sync();
      return el;
    };
    this.el.replaceChildren(
      h(
        "div",
        { class: "gen-form" },
        h("h3", { text: "תוכן עניינים" }),
        h("p", { class: "muted", text: "נבנה אוטומטית מהכותרות של הספר. אפשר לשנות כאן את הנוסח של כל שורה או להוציא אותה מהתוכן; הכותרת בגוף הספר לא משתנה. אילו רמות כותרת נכנסות ואיך הן נראות קובעים בפאנל העיצוב, בשלב ״תוכן״." }),
        ...hs.map(row),
        !hs.length ? h("p", { class: "muted", text: "עדיין אין כותרות בספר. סמן פסקה ככותרת כדי שתופיע כאן." }) : null,
      ),
    );
  }

  private styleName(id: string): string {
    return S.st?.styles.find((s) => s.id === id)?.name ?? id;
  }

  /** Asks for a picture file and puts it after the paragraph at the caret
   * (or at the end of the part). */
  async insertImage(file?: string) {
    if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
    // The cursor in a footnote: the picture goes under its text.
    const note = notes.current();
    if (note) return void notes.addImage(note, file);
    const part = S.st?.parts.find((p) => p.id === this.partId);
    if (!part || (["cover", "toc", "copyright"].includes(part.kind) || !!part.auto)) return void toast("בחר חלק עם טקסט כדי להוסיף בו תמונה");
    if (part.page) return void toast("בדף מוכן אין מקום לתמונה. עבור לטקסט חופשי כדי להוסיף תמונה.");
    await this.flushAll();
    const path = file ?? (await call<string | null>("pick_file", { title: "בחירת תמונה", exts: ["png", "jpg", "jpeg"] }));
    if (!path) return;
    const cur = this.currentBlock();
    const after = cur && this.el.contains(cur) ? cur.dataset.id ?? null : null;
    // An empty paragraph at the caret takes the picture in its place; the
    // backend keeps a paragraph after it to go on typing.
    const id = await mutate(call<string>("insert_image", { partId: this.partId, after, path, replaceEmpty: true }));
    await this.load(this.partId);
    const b = this.el.querySelector<HTMLElement>(`.blk[data-id="${id}"]`);
    b?.scrollIntoView({ block: "nearest" });
    const t = b && this.textSibling(b, true)?.querySelector<HTMLElement>(".blk-text");
    if (t) {
      t.focus({ preventScroll: true });
      setCaret(t, "start");
    }
    toast("התמונה נוספה. אפשר לשנות את הגודל והמיקום שלה מתחת לתמונה.", { action: "בטל", onAction: () => emit("undo-request") });
  }

  /** A divider (חוצץ) after the paragraph at the caret: the name of the next
   * section of the book on a page of its own, ready to be typed over. */
  async insertDivider() {
    if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
    const part = S.st?.parts.find((p) => p.id === this.partId);
    if (!part || (["cover", "toc", "copyright", "blank"].includes(part.kind) || !!part.auto) || part.page) return void toast("בחר חלק עם טקסט (למשל גוף הספר) כדי להוסיף בו חוצץ");
    await this.flushAll();
    const cur = this.currentBlock();
    const after = cur && this.el.contains(cur) ? cur.dataset.id ?? null : null;
    const ids = await mutate(
      call<string[]>("replace_paragraphs", { partId: this.partId, remove: [], after, new: [{ id: null, style: "divider", text: "שם המדור", spans: [] }], label: "הוספת חוצץ" }),
    );
    await this.load(this.partId);
    const t = this.el.querySelector<HTMLElement>(`.blk[data-id="${ids[0]}"] .blk-text`);
    if (t) {
      t.scrollIntoView({ block: "nearest" });
      t.focus({ preventScroll: true });
      const r = document.createRange();
      r.selectNodeContents(t);
      const sel = window.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(r);
    }
    toast("נוסף חוצץ: הקלד את שם המדור. הוא יופיע בעמוד משלו, והטקסט שאחריו יתחיל בעמוד חדש. את עיצוב העמוד קובעים בעיצוב, בשלב הכותרות.", { action: "בטל", onAction: () => emit("undo-request") });
  }

  /** Adds the text of Word files (asked for when not given) after the
   * paragraph at the caret, or at the end of the part: a study someone
   * brought after the book was laid out. Headings, styles and footnotes come
   * with it, as in the import of a new book. */
  async insertWord(files?: string[], at?: string) {
    if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
    const partId = this.partId || S.part;
    const part = S.st?.parts.find((p) => p.id === partId);
    if (!part || (["cover", "toc", "copyright", "blank"].includes(part.kind) || !!part.auto) || part.page)
      return void toast("בחר חלק עם טקסט (למשל גוף הספר) כדי להוסיף אליו תוכן מקובץ Word");
    await this.flushAll();
    const paths = files ?? (await call<string[] | null>("pick_files", { title: "הוספה מקובץ Word (אפשר כמה קבצים יחד)", exts: ["docx", "txt"] }));
    if (!paths?.length) return;
    const cur = this.currentBlock();
    const after = at ?? (cur && this.el.contains(cur) && this.partId === partId ? cur.dataset.id ?? null : null);
    const where = after ? "אחרי הפסקה שבה הסמן" : `בסוף ״${part.name}״`;
    if (files && !(await confirmBox(`להוסיף ${files.length === 1 ? "את הקובץ" : `${files.length} קבצים`} ל״${part.name}״, ${where}?`, "הוסף", "ביטול"))) return;
    let r: { first: string | null; paragraphs: number; words: number; footnotes: number; report: { kind: string; text: string }[] };
    try {
      r = await mutate(call("insert_docx", { partId, after, paths }));
    } catch {
      return;
    }
    if (this.partId === partId) await this.load(partId);
    const b = r.first ? this.el.querySelector<HTMLElement>(`.blk[data-id="${r.first}"]`) : null;
    b?.scrollIntoView({ block: "start" });
    const lost = r.report.filter((x) => x.kind === "dropped").map((x) => x.text);
    const bits = [`נוספו ${r.paragraphs.toLocaleString("he-IL")} פסקאות (${r.words.toLocaleString("he-IL")} מילים)`];
    if (r.footnotes) bits.push(`${r.footnotes.toLocaleString("he-IL")} הערות שוליים`);
    toast(bits.join(" ועוד ") + (lost.length ? `. ${lost.join(". ")}` : ""), { action: "בטל", onAction: () => emit("undo-request"), ms: 8000 });
  }

  private makeImageBlock(p: Para, img: ParaImage): HTMLElement {
    const pic = h("img", { class: "blk-pic", alt: "תמונה", draggable: false }) as HTMLImageElement;
    if (img.w_px && img.h_px) pic.style.aspectRatio = `${img.w_px} / ${img.h_px}`;
    void imageUrl(img.path).then((u) => (pic.src = u)).catch(() => (pic.alt = "התמונה חסרה בקובץ הספר"));
    const frame = h("div", { class: "blk-pic-frame" }, pic);
    const note = h("div", { class: "blk-pic-note muted small" });
    const ro = !!S.st?.readonly;
    const set = async (patch: { frac?: number; align?: string; fill?: ParaImage["fill"]; stretch?: boolean; span?: boolean }) => {
      await mutate(call("set_image", { parId: p.id, ...patch }));
      if (patch.frac !== undefined) {
        img.frac = patch.frac;
        img.fill = "";
      }
      if (patch.align) img.align = patch.align as ParaImage["align"];
      if (patch.fill !== undefined) img.fill = patch.fill;
      if (patch.stretch !== undefined) img.stretch = patch.stretch;
      if (patch.span !== undefined) img.span = patch.span;
      sync();
    };
    const sizes: [number, string][] = [[1, "מלא"], [0.75, "¾"], [0.5, "½"], [0.33, "⅓"]];
    const aligns: [string, string][] = [["right", "ימין"], ["center", "מרכז"], ["left", "שמאל"]];
    const fills: [ParaImage["fill"], string, string][] = [
      ["margins", "בתוך השוליים", "התמונה בעמוד משלה, על כל שטח הטקסט"],
      ["page", "עד קצה הדף", "התמונה בעמוד משלה, על כל הדף עד הקצוות (עם גלישה לחיתוך)"],
    ];
    const fits: [boolean, string, string][] = [
      [false, "שמור יחס", "התמונה גדלה עד שהיא נוגעת בקצה, בלי לעוות אותה"],
      [true, "מתח", "התמונה נמתחת על כל השטח, גם אם היחס שלה משתנה"],
    ];
    const sizeBtns = sizes.map(([f, t]) => h("button", { class: "tool", text: t, title: `רוחב ${t === "מלא" ? "מלא" : t}`, onclick: () => void set({ frac: f }) }));
    const alignBtns = aligns.map(([a, t]) => h("button", { class: "tool", text: t, title: `יישור ל${t}`, onclick: () => void set({ align: a }) }));
    const fillBtns = fills.map(([f, t, tip]) => h("button", { class: "tool", text: t, title: tip, onclick: () => void set({ fill: f }) }));
    const fitBtns = fits.map(([s, t, tip]) => h("button", { class: "tool", text: t, title: tip, onclick: () => void set({ stretch: s }) }));
    const fitSep = h("span", { class: "sep" });
    // In a part set in several columns: in one column, or across all of them.
    const spans: [boolean, string, string][] = [
      [false, "בטור", "התמונה בתוך הטור, והרוחב שלה הוא חלק מרוחב הטור"],
      [true, "על פני הטורים", "התמונה פרוסה על כל רוחב הטקסט, והטורים ממשיכים מעליה ומתחתיה"],
    ];
    const spanBtns = spans.map(([v, t, tip]) => h("button", { class: "tool", text: t, title: tip, onclick: () => void set({ span: v }) }));
    const spanSep = h("span", { class: "sep" });
    const sync = () => {
      const onPage = img.fill !== "";
      sizeBtns.forEach((b, i) => b.classList.toggle("on", !onPage && Math.abs(sizes[i][0] - img.frac) < 0.03));
      alignBtns.forEach((b, i) => {
        b.classList.toggle("on", aligns[i][0] === img.align);
        b.classList.toggle("hide", onPage);
      });
      fillBtns.forEach((b, i) => b.classList.toggle("on", fills[i][0] === img.fill));
      fitBtns.forEach((b, i) => {
        b.classList.toggle("on", fits[i][0] === img.stretch);
        b.classList.toggle("hide", !onPage);
      });
      fitSep.classList.toggle("hide", !onPage);
      const multi = img.cols > 1 && !onPage;
      spanBtns.forEach((b, i) => {
        b.classList.toggle("on", spans[i][0] === img.span);
        b.classList.toggle("hide", !multi);
      });
      spanSep.classList.toggle("hide", !multi);
      pic.style.width = onPage ? "100%" : `${Math.round(img.frac * 100)}%`;
      pic.style.aspectRatio = onPage && img.stretch ? "" : img.w_px && img.h_px ? `${img.w_px} / ${img.h_px}` : "";
      pic.style.height = onPage && img.stretch ? "160px" : "";
      frame.className = `blk-pic-frame a-${onPage ? "center" : img.align}`;
      note.textContent = onPage ? "התמונה בעמוד משלה, בלי כותרת ומספר עמוד. הטקסט ממשיך בעמוד הבא." : "";
      note.hidden = !onPage;
    };
    sync();
    const bar = ro
      ? null
      : h(
          "div",
          { class: "blk-pic-tools" },
          h("span", { class: "muted small", text: "רוחב:" }),
          ...sizeBtns,
          h("span", { class: "sep" }),
          ...alignBtns,
          spanSep,
          ...spanBtns,
          h("span", { class: "row-break" }),
          h("span", { class: "muted small", text: "עמוד שלם:" }),
          ...fillBtns,
          fitSep,
          ...fitBtns,
          h("span", { class: "grow" }),
          h("button", {
            class: "tool danger",
            text: "הסר",
            title: "הסרת התמונה",
            onclick: async () => {
              await mutate(call("replace_paragraphs", { partId: this.partId, remove: [p.id], after: null, new: [], label: "הסרת תמונה" }));
              blk.remove();
              toast("התמונה הוסרה", { action: "בטל", onAction: () => emit("undo-request") });
            },
          }),
        );
    const blk = h("div", { class: "blk blk-img", dataset: { id: p.id, style: p.style, image: "1", ...(p.page_break ? { pageBreak: "1" } : {}) } }, frame, note, bar);
    return blk;
  }

  private makeBlock(p: Para): HTMLElement {
    if (p.image) return this.makeImageBlock(p, p.image);
    const row = p.style === TABLE;
    const ro = !!S.st?.readonly;
    // A row of a table is a box of cells, each editable on its own.
    const text = h("div", {
      class: row ? "blk-text blk-row" : "blk-text",
      contentEditable: ro || row ? "false" : "true",
      spellcheck: false,
      dir: "rtl",
      "aria-label": row ? "שורה של טבלה" : `פסקה, סגנון ${this.styleName(p.style)}`,
      dataset: row ? { row: "1", ...(ro ? { ro: "1" } : {}) } : undefined,
    });
    renderText(text, p.text, p.spans);
    const chip = h("button", {
      class: "blk-style",
      tabIndex: -1,
      text: this.styleName(p.style),
      title: "שינוי סגנון הפסקה",
      onclick: (e: Event) => this.styleMenu(blk, e.currentTarget as HTMLElement),
    });
    const blk: HTMLElement = h(
      "div",
      {
        class: `blk s-${p.style}`,
        dataset: {
          id: p.id,
          style: p.style,
          ...(p.page_break ? { pageBreak: "1" } : {}),
          ...(row ? { row: "1" } : {}),
          ...(row && p.table ? { tstart: "1", table: JSON.stringify(p.table) } : {}),
        },
      },
      chip,
      text,
      row && !ro ? this.rowTools(() => blk) : null,
    );
    text.addEventListener("input", () => {
      holdLayout();
      this.dirty.set(blk.dataset.id!, blk);
      this.flushTimer();
    });
    text.addEventListener("keydown", (e) => void this.onKey(e, blk, text));
    if (row) {
      text.addEventListener("mousedown", (e) => this.onCellDown(e, blk));
      text.addEventListener("mouseover", (e) => this.onCellOver(e, blk));
    }
    text.addEventListener("paste", (e) => void this.onPaste(e, blk, text));
    text.addEventListener("focusin", () => {
      this.currentParId = blk.dataset.id!;
      this.el.querySelectorAll(".blk.cur").forEach((b) => b.classList.remove("cur"));
      blk.classList.add("cur");
      // The table's tools show under its last row.
      this.el.querySelectorAll(".blk.tlast").forEach((b) => b.classList.remove("tlast"));
      if (row) {
        this.tableRows(blk).slice(-1)[0]?.classList.add("tlast");
        this.syncRowTools(blk);
      }
      this.caretTimer();
    });
    text.addEventListener("focusout", () => void this.flushAll());
    return blk;
  }

  // ----- tables

  /** The bar under the row the caret is in: rows and columns. */
  private rowTools(blk: () => HTMLElement): HTMLElement {
    const tool = (text: string, title: string, run: (b: HTMLElement, c: number) => Promise<void>, cls = "tool") =>
      h("button", {
        class: cls,
        text,
        title,
        tabIndex: -1,
        // The caret stays in its cell, so the tool knows which column it means.
        onmousedown: (e: Event) => e.preventDefault(),
        onclick: () => {
          // The row the caret is in (the bar shows under the table's last row).
          const cur = this.currentBlock();
          const b = cur?.dataset.row && this.tableRows(blk()).includes(cur) ? cur : blk();
          void run(b, this.cellIndex(b));
        },
      });
    return h(
      "div",
      { class: "blk-row-tools" },
      h("span", { class: "muted small", text: "שורה:" }),
      tool("מעל", "שורה חדשה מעל השורה הזו", (b) => this.addRow(b, false)),
      tool("מתחת", "שורה חדשה מתחת לשורה הזו (Enter)", (b) => this.addRow(b, true)),
      h("span", { class: "sep" }),
      h("span", { class: "muted small", text: "עמודה:" }),
      tool("מימין", "עמודה חדשה מימין לעמודה שבה הסמן", (b, c) => this.addColumn(b, c, false)),
      tool("משמאל", "עמודה חדשה משמאל לעמודה שבה הסמן", (b, c) => this.addColumn(b, c, true)),
      h("span", { class: "grow" }),
      tool("מחק שורה", "מחיקת השורה הזו", (b) => this.deleteRow(b), "tool danger"),
      tool("מחק עמודה", "מחיקת העמודה שבה הסמן מכל השורות", (b, c) => this.deleteColumn(b, c), "tool danger"),
      tool("מחק טבלה", "מחיקת כל הטבלה", (b) => this.deleteTable(b), "tool danger"),
      h("span", { class: "row-break" }),
      h("span", { class: "muted small", text: "תאים:" }),
      tool("מזג תאים", "מיזוג התאים המסומנים לתא אחד. מסמנים בגרירה על התאים, או בלחיצה על תא ואחר כך Shift+לחיצה על תא אחר", (b) => this.mergeCells(b)),
      tool("פצל תא", "פיצול התא הממוזג שבו הסמן בחזרה לתאים", (b, c) => this.splitCell(b, c)),
      h("span", { class: "sep" }),
      h("span", { class: "muted small", text: "קווים:" }),
      ...([["", "הכול", "קווים סביב כל תא"], ["rows", "רק לרוחב", "קווים רק בין השורות, מעל הטבלה ומתחתיה"], ["none", "בלי", "טבלה בלי קווים"]] as const).map(([v, t, tip]) => {
        const b = tool(t, tip, (r) => this.setTable(r, { rules: v }, "קווי טבלה"));
        b.dataset.rules = v;
        return b;
      }),
      h("span", { class: "sep" }),
      (() => {
        const b = tool("שורת כותרת", "השורה הראשונה מודגשת, וחוזרת בראש כל עמוד שהטבלה ממשיכה אליו", async (r) => {
          const first = this.tableRows(r)[0];
          await this.setTable(r, { header: !this.tableMeta(first)?.header }, "שורת כותרת");
        });
        b.dataset.head = "1";
        return b;
      })(),
      h("span", { class: "sep" }),
      // In a part of several columns: across them all, or in one.
      ...([[false, "על פני הטורים", "הטבלה פרוסה על כל רוחב הטקסט, והטורים ממשיכים מעליה ומתחתיה"], [true, "בטור", "הטבלה בתוך הטור, ברוחב הטור"]] as const).map(([v, t, tip]) => {
        const b = tool(t, tip, (r) => this.setTable(r, { column: v }, "רוחב הטבלה"));
        b.dataset.column = String(v);
        return b;
      }),
      h("span", { class: "sep", dataset: { column: "sep" } }),
      h("span", { class: "muted small", text: "יישור העמודה:" }),
      ...([["", "ימין"], ["center", "מרכז"], ["left", "שמאל"]] as const).map(([v, t]) => {
        const b = tool(t, `יישור העמודה שבה הסמן ל${t}`, (r, c) => this.setColumnAlign(r, c, v));
        b.dataset.align = v;
        return b;
      }),
    );
  }

  /** Marks the tools under a table by its settings and the column of the caret. */
  private syncRowTools(blk: HTMLElement) {
    const rows = this.tableRows(blk);
    const bar = rows[rows.length - 1]?.querySelector<HTMLElement>(".blk-row-tools");
    if (!bar) return;
    const m = this.tableMeta(rows[0]);
    const c = this.cellIndex(blk);
    bar.querySelectorAll<HTMLElement>("[data-rules]").forEach((b) => b.classList.toggle("on", (m?.rules ?? "") === b.dataset.rules));
    bar.querySelector<HTMLElement>("[data-head]")?.classList.toggle("on", !!m?.header);
    const part = S.st?.parts.find((p) => p.id === this.partId);
    const multi = (part?.columns || (["body", "appendix", "index"].includes(part?.kind ?? "") ? S.st?.design.columns : 1) || 1) > 1;
    bar.querySelectorAll<HTMLElement>("[data-column]").forEach((b) => {
      b.classList.toggle("on", b.dataset.column === String(!!m?.column));
      b.classList.toggle("hide", !multi);
    });
    bar.querySelectorAll<HTMLElement>("[data-align]").forEach((b) => b.classList.toggle("on", (m?.align?.[c] ?? "") === b.dataset.align));
  }

  /** Changes the settings of the table that `blk` is in, as one step to undo. */
  private async setTable(blk: HTMLElement, patch: Partial<TableMeta>, label: string, focus = this.cellIndex(blk)) {
    if (this.readonlyNote()) return;
    await this.flushAll();
    const first = this.tableRows(blk)[0];
    const meta: TableMeta = { widths: [], ...this.tableMeta(first), ...patch };
    await mutate(call("replace_paragraphs", { partId: this.partId, remove: [], after: null, new: [{ ...this.toIn(first), table: meta }], label }));
    await this.reloadAt(blk.dataset.id!, focus);
  }

  private async setColumnAlign(blk: HTMLElement, c: number, align: string) {
    const rows = this.tableRows(blk);
    const n = this.columnsOf(rows);
    const cur = this.tableMeta(rows[0])?.align ?? [];
    const next = Array.from({ length: n }, (_, i) => (i === c ? align : cur[i] ?? ""));
    await this.setTable(blk, { align: next.every((a) => !a) ? [] : next }, "יישור עמודה", c);
  }

  /** The cell the caret is in, in the row `blk` (0 when it is not in one). */
  private cellIndex(blk: HTMLElement): number {
    const n = getSelection()?.anchorNode ?? null;
    const el = (n instanceof HTMLElement ? n : n?.parentElement)?.closest<HTMLElement>("[data-cell]");
    return el && blk.contains(el) ? Number(el.dataset.cell) || 0 : 0;
  }

  /** The rows of the table that the row `blk` is in, in order. */
  private tableRows(blk: HTMLElement): HTMLElement[] {
    const all = this.blocks();
    const i = all.indexOf(blk);
    if (i < 0 || !blk.dataset.row) return [];
    let a = i;
    while (a > 0 && !all[a].dataset.tstart && all[a - 1].dataset.row) a--;
    let b = i;
    while (b + 1 < all.length && all[b + 1].dataset.row && !all[b + 1].dataset.tstart) b++;
    return all.slice(a, b + 1);
  }

  /** The settings of the table that starts at `first`, when it has them. */
  private tableMeta(first: HTMLElement): TableMeta | undefined {
    if (!first.dataset.tstart) return undefined;
    try {
      return { widths: [], ...JSON.parse(first.dataset.table ?? "{}") };
    } catch {
      return { widths: [] };
    }
  }

  /** The number of cells of the widest row of a table. */
  private columnsOf(rows: HTMLElement[]): number {
    return Math.max(1, ...rows.map((r) => cellsOf(r.querySelector(".blk-text") as HTMLElement).length));
  }

  /** Lays the part out again in the editor, and puts the caret in a cell. */
  private async reloadAt(rowId: string | null, cell: number, at: "start" | "end" = "start") {
    await this.load(this.partId);
    const t = rowId ? this.blockOf(rowId)?.querySelector<HTMLElement>(".blk-text") : null;
    if (!t) return;
    const cells = cellsOf(t);
    const c = cells[Math.min(cell, cells.length - 1)];
    if (c) setCaret(c, at);
    else {
      t.focus();
      setCaret(t, at);
    }
    reveal(t.closest<HTMLElement>(".blk")!);
  }

  private readonlyNote(): boolean {
    if (S.st?.readonly) toast("הספר פתוח לקריאה בלבד", { error: true });
    return !!S.st?.readonly;
  }

  /** A new table after the paragraph at the caret (in place of it when it is
   * empty), three rows of three cells, with a paragraph after it to go on. */
  async insertTable() {
    if (this.readonlyNote()) return;
    const note = notes.current();
    if (note) return void notes.addTable(note);
    const part = S.st?.parts.find((p) => p.id === this.partId);
    if (!part || (["cover", "toc", "copyright", "blank"].includes(part.kind) || !!part.auto) || part.page) return void toast("בחר חלק עם טקסט (למשל גוף הספר) כדי להוסיף בו טבלה");
    await this.flushAll();
    const cur = this.currentBlock();
    const here = cur && this.el.contains(cur) ? cur : null;
    const empty = !!here && !here.dataset.image && !here.dataset.row && !this.toIn(here).text.trim();
    const after = here ? (empty ? this.prevId(here) : here.dataset.id!) : null;
    const rows: ParaIn[] = [0, 1, 2].map((k) => ({ id: null, style: TABLE, text: CELL.repeat(2), spans: [], ...(k === 0 ? { table: { widths: [] } } : {}) }));
    const next = here ? (here.nextElementSibling as HTMLElement | null) : null;
    const keep = empty ? [{ ...this.toIn(here!), table: undefined }] : !next || next.dataset.image || next.dataset.row ? [{ id: null, style: "body", text: "", spans: [] }] : [];
    if (empty) this.dirty.delete(here!.dataset.id!);
    const ids = await mutate(call<string[]>("replace_paragraphs", { partId: this.partId, remove: [], after, new: [...rows, ...keep], label: "הוספת טבלה" }));
    await this.reloadAt(ids[0], 0);
    toast("נוספה טבלה. Tab עובר לתא הבא, Enter מוסיף שורה, ובסרגל שמתחת לשורה מוסיפים ומוחקים שורות ועמודות.", { action: "בטל", onAction: () => emit("undo-request"), ms: 7000 });
  }

  /** A new empty row over or under `blk`. */
  private async addRow(blk: HTMLElement, below: boolean, cell = 0) {
    if (this.readonlyNote()) return;
    await this.flushAll();
    const rows = this.tableRows(blk);
    const n = this.columnsOf(rows);
    const fresh: ParaIn = { id: null, style: TABLE, text: CELL.repeat(n - 1), spans: [] };
    const meta0 = this.tableMeta(rows[0]);
    if (meta0?.merges?.length) {
      // The merges move or grow with the new row: the whole table is sent.
      const at = rows.indexOf(blk) + (below ? 1 : 0);
      const items = rows.map((r) => this.toIn(r));
      items.splice(at, 0, fresh);
      const ids = await this.rewriteTable(rows, items, { ...meta0, merges: shiftMerges(meta0.merges, "row", at, 1) }, "הוספת שורה");
      return void (await this.reloadAt(ids[at], cell));
    }
    let items: ParaIn[];
    let after: string | null;
    if (below) {
      items = [fresh];
      after = blk.dataset.id!;
    } else {
      after = this.prevId(blk);
      // Over the first row, the new row starts the table and takes its settings.
      const meta = blk === rows[0] ? this.tableMeta(blk) : undefined;
      items = meta ? [{ ...fresh, table: meta }, { ...this.toIn(blk), table: null }] : [fresh];
      if (!meta) after = this.prevId(blk);
    }
    const ids = await mutate(call<string[]>("replace_paragraphs", { partId: this.partId, remove: [], after, new: items, label: "הוספת שורה" }));
    await this.reloadAt(ids[0], cell);
  }

  private async deleteRow(blk: HTMLElement) {
    if (this.readonlyNote()) return;
    const rows = this.tableRows(blk);
    if (rows.length <= 1) return this.deleteTable(blk);
    await this.flushAll();
    const i = rows.indexOf(blk);
    const meta0 = this.tableMeta(rows[0]);
    if (meta0?.merges?.length) {
      const items = rows.map((r) => this.toIn(r));
      // A merged cell that starts in this row goes on from the next one,
      // with its text.
      for (const m of meta0.merges.filter((m) => m.row === i && m.rows > 1)) {
        const [from, to] = [splitRow(items[i].text, items[i].spans), splitRow(items[i + 1].text, items[i + 1].spans)];
        while (to.length <= m.col) to.push({ text: "", spans: [] });
        to[m.col] = from[m.col] ?? { text: "", spans: [] };
        items[i + 1] = { ...items[i + 1], ...joinRow(to) };
      }
      items.splice(i, 1);
      await this.rewriteTable(rows, items, { ...meta0, merges: shiftMerges(meta0.merges, "row", i, -1) }, "מחיקת שורה", [blk.dataset.id!]);
      const to = rows[i + 1] ?? rows[i - 1];
      await this.reloadAt(to.dataset.id!, this.cellIndex(blk));
      return void toast("השורה נמחקה", { action: "בטל", onAction: () => emit("undo-request") });
    }
    const meta = i === 0 ? this.tableMeta(blk) : undefined;
    const items: ParaIn[] = meta ? [{ ...this.toIn(rows[1]), table: meta }] : [];
    for (const r of rows) this.dirty.delete(r.dataset.id!);
    await mutate(call("replace_paragraphs", { partId: this.partId, remove: [blk.dataset.id], after: null, new: items, label: "מחיקת שורה" }));
    const to = rows[i + 1] ?? rows[i - 1];
    await this.reloadAt(to.dataset.id!, this.cellIndex(blk));
    toast("השורה נמחקה", { action: "בטל", onAction: () => emit("undo-request") });
  }

  /** Changes every row of the table that `blk` is in, as one step to undo. */
  private async editColumns(blk: HTMLElement, label: string, edit: (cells: Cell[], row: number) => Cell[], widths: (w: number[]) => number[], focus: number, merges: (ms: Merge[]) => Merge[] = (ms) => ms) {
    if (this.readonlyNote()) return;
    await this.flushAll();
    const rows = this.tableRows(blk);
    const n = this.columnsOf(rows);
    const meta = this.tableMeta(rows[0]);
    const items: ParaIn[] = rows.map((r, k) => {
      const x = this.toIn(r);
      const cells = splitRow(x.text, x.spans);
      while (cells.length < n) cells.push({ text: "", spans: [] });
      const row = joinRow(edit(cells, k));
      const w = meta && meta.widths.length === n ? widths(meta.widths) : [];
      // The alignment of the columns moves with them as the widths do.
      const al = meta?.align?.length ? edit(Array.from({ length: n }, (_, i) => ({ text: meta.align![i] ?? "", spans: [] })), -1).map((c) => c.text) : [];
      return { ...x, ...row, ...(k === 0 && meta ? { table: { ...meta, widths: w, align: al, merges: merges(meta.merges ?? []) } } : {}) };
    });
    for (const r of rows) this.dirty.delete(r.dataset.id!);
    await mutate(call("replace_paragraphs", { partId: this.partId, remove: [], after: null, new: items, label }));
    await this.reloadAt(blk.dataset.id!, focus);
  }

  /** A new empty column at the side of column `c` (to its left: `after`). */
  private async addColumn(blk: HTMLElement, c: number, after: boolean) {
    const at = c + (after ? 1 : 0);
    const norm = (w: number[]) => {
      const sum = w.reduce((a, b) => a + b, 0) || 1;
      return w.map((x) => x / sum);
    };
    await this.editColumns(
      blk,
      "הוספת עמודה",
      (cells) => [...cells.slice(0, at), { text: "", spans: [] }, ...cells.slice(at)],
      (w) => norm([...w.slice(0, at), w.reduce((a, b) => a + b, 0) / w.length, ...w.slice(at)]),
      at,
      (ms) => shiftMerges(ms, "col", at, 1),
    );
  }

  private async deleteColumn(blk: HTMLElement, c: number) {
    const rows = this.tableRows(blk);
    if (this.columnsOf(rows) <= 1) return this.deleteTable(blk);
    const ms = this.tableMeta(rows[0])?.merges ?? [];
    await this.editColumns(
      blk,
      "מחיקת עמודה",
      (cells, k) => {
        // A merged cell that starts in this column goes on from the next
        // one, with its text.
        if (ms.some((m) => m.row === k && m.col === c && m.cols > 1)) cells[c + 1] = cells[c];
        return cells.filter((_, i) => i !== c);
      },
      (w) => {
        const rest = w.filter((_, i) => i !== c);
        const sum = rest.reduce((a, b) => a + b, 0) || 1;
        return rest.map((x) => x / sum);
      },
      Math.max(0, c - 1),
      (ms) => shiftMerges(ms, "col", c, -1),
    );
    toast("העמודה נמחקה", { action: "בטל", onAction: () => emit("undo-request") });
  }

  private async deleteTable(blk: HTMLElement) {
    if (this.readonlyNote()) return;
    const rows = this.tableRows(blk);
    if (!rows.length) return;
    await this.flushAll();
    const ids = rows.map((r) => r.dataset.id!);
    for (const id of ids) this.dirty.delete(id);
    const near = (rows[rows.length - 1].nextElementSibling ?? rows[0].previousElementSibling) as HTMLElement | null;
    await mutate(call("replace_paragraphs", { partId: this.partId, remove: ids, after: null, new: [], label: "מחיקת טבלה" }));
    await this.load(this.partId);
    const t = near?.dataset.id ? this.blockOf(near.dataset.id)?.querySelector<HTMLElement>(".blk-text") : null;
    if (t) {
      t.focus();
      setCaret(t, "start");
    }
    toast("הטבלה נמחקה", { action: "בטל", onAction: () => emit("undo-request") });
  }

  /** Puts rows pasted in after the row `blk` of a table, or as a table of
   * their own after the paragraph `blk` (in place of it when it is empty). */
  private async pasteTable(blk: HTMLElement, pasted: { rows: string[][]; merges: Merge[] }) {
    if (this.readonlyNote()) return;
    await this.flushAll();
    const cells = pasted.rows;
    const inRow = !!blk.dataset.row;
    const empty = !inRow && !this.toIn(blk).text.trim();
    const n = Math.max(...cells.map((r) => r.length));
    const rows: ParaIn[] = cells.map((r, k) => {
      const full = [...r, ...Array(inRow ? 0 : n - r.length).fill("")];
      return { id: null, style: TABLE, text: full.map((c) => c.split(CELL).join(" ")).join(CELL), spans: [], ...(k === 0 && !inRow ? { table: { widths: [], ...(pasted.merges.length ? { merges: pasted.merges } : {}) } } : {}) };
    });
    const trows = inRow ? this.tableRows(blk) : [];
    const meta0 = inRow ? this.tableMeta(trows[0]) : undefined;
    if (inRow && (pasted.merges.length || meta0?.merges?.length)) {
      // Into a table with merges, or rows with merges of their own: the
      // whole table is sent, its merges moved and the pasted ones added.
      const at = trows.indexOf(blk) + 1;
      let ms = meta0?.merges ?? [];
      for (let i = 0; i < rows.length; i++) ms = shiftMerges(ms, "row", at, 1);
      ms = [...ms, ...pasted.merges.map((m) => ({ ...m, row: m.row + at }))];
      const items = trows.map((r) => this.toIn(r));
      items.splice(at, 0, ...rows);
      const ids = await this.rewriteTable(trows, items, { widths: [], ...meta0, merges: ms }, "הדבקת טבלה");
      await this.reloadAt(ids[at + rows.length - 1], 0, "end");
      return void toast(rows.length === 1 ? "הודבקה שורה אחת של טבלה" : `הודבקו ${rows.length.toLocaleString("he-IL")} שורות של טבלה`, { action: "בטל", onAction: () => emit("undo-request") });
    }
    const after = empty ? this.prevId(blk) : blk.dataset.id!;
    const next = blk.nextElementSibling as HTMLElement | null;
    const keep = empty ? [this.toIn(blk)] : !inRow && (!next || next.dataset.image || next.dataset.row) ? [{ id: null, style: "body", text: "", spans: [] }] : [];
    if (empty) this.dirty.delete(blk.dataset.id!);
    const ids = await mutate(call<string[]>("replace_paragraphs", { partId: this.partId, remove: [], after, new: [...rows, ...keep], label: "הדבקת טבלה" }));
    await this.reloadAt(ids[rows.length - 1], 0, "end");
    toast(rows.length === 1 ? "הודבקה שורה אחת של טבלה" : `הודבקה טבלה של ${rows.length.toLocaleString("he-IL")} שורות`, { action: "בטל", onAction: () => emit("undo-request") });
  }

  /** Sends every row of a table as `items` (the rows as they are and new
   * ones, in order; `remove` the rows taken out), the first with the
   * table's settings, as one step to undo. Returns the ids of `items`. */
  private async rewriteTable(rows: HTMLElement[], items: ParaIn[], meta: TableMeta, label: string, remove: string[] = []): Promise<string[]> {
    for (const r of rows) this.dirty.delete(r.dataset.id!);
    const firstId = rows[0].dataset.id!;
    const out = items.map((x, k) => ({ ...x, table: k === 0 ? meta : x.id === firstId ? null : undefined }));
    this.cellPick = null;
    return mutate(call<string[]>("replace_paragraphs", { partId: this.partId, remove, after: this.prevId(rows[0]), new: out, label }));
  }

  /** The cell under a mouse event in the row `blk`: (row, column) in its
   * table, and the table's first row. */
  private cellAt(e: MouseEvent, blk: HTMLElement): { first: HTMLElement; at: [number, number]; el: HTMLElement } | null {
    const el = (e.target as HTMLElement | null)?.closest<HTMLElement>("[data-cell]");
    if (!el || !blk.contains(el)) return null;
    const rows = this.tableRows(blk);
    return { first: rows[0], at: [rows.indexOf(blk), Number(el.dataset.cell) || 0], el };
  }

  private onCellDown(e: MouseEvent, blk: HTMLElement) {
    const hit = this.cellAt(e, blk);
    if (!hit || e.button !== 0) return;
    if (e.shiftKey) {
      // From the cell of the caret (or the picked corner) to this one.
      const cur = this.currentBlock();
      const rows = this.tableRows(blk);
      const from: [number, number] | null =
        this.cellPick?.first === hit.first ? this.cellPick.a : cur && rows.includes(cur) ? [rows.indexOf(cur), this.cellIndex(cur)] : null;
      if (from) {
        e.preventDefault();
        this.cellPick = { first: hit.first, a: from, b: hit.at };
        this.paintPick();
        return;
      }
    }
    this.cellDrag = { first: hit.first, at: hit.at };
    if (this.cellPick) {
      this.cellPick = null;
      this.paintPick();
    }
    // A cell that a merge covers: the caret goes to the merged cell.
    if (!usable(hit.el)) {
      e.preventDefault();
      const m = mergeAt(this.tableMeta(hit.first)?.merges ?? [], ...hit.at);
      const rows = this.tableRows(blk);
      const target = m && rows[m.row] ? cellsOf(rows[m.row].querySelector(".blk-text") as HTMLElement)[m.col] : null;
      if (target) setCaret(target, "end");
    }
  }

  private onCellOver(e: MouseEvent, blk: HTMLElement) {
    if (!(e.buttons & 1) || !this.cellDrag) return;
    const hit = this.cellAt(e, blk);
    if (!hit || hit.first !== this.cellDrag.first) return;
    const [a, b] = [this.cellDrag.at, hit.at];
    if (a[0] === b[0] && a[1] === b[1] && !this.cellPick) return;
    this.cellPick = { first: hit.first, a, b };
    getSelection()?.collapseToEnd();
    this.paintPick();
  }

  /** The rectangle of the picked cells, grown to take in whole every merge
   * it reaches into: [first row, last row, first column, last column]. */
  private pickRect(): [number, number, number, number] | null {
    const p = this.cellPick;
    if (!p) return null;
    let [r0, r1] = [Math.min(p.a[0], p.b[0]), Math.max(p.a[0], p.b[0])];
    let [c0, c1] = [Math.min(p.a[1], p.b[1]), Math.max(p.a[1], p.b[1])];
    const ms = this.tableMeta(p.first)?.merges ?? [];
    for (let grew = true; grew; ) {
      grew = false;
      for (const m of ms) {
        const meets = m.row <= r1 && m.row + m.rows - 1 >= r0 && m.col <= c1 && m.col + m.cols - 1 >= c0;
        if (!meets) continue;
        const [a0, a1, b0, b1] = [Math.min(r0, m.row), Math.max(r1, m.row + m.rows - 1), Math.min(c0, m.col), Math.max(c1, m.col + m.cols - 1)];
        if (a0 !== r0 || a1 !== r1 || b0 !== c0 || b1 !== c1) {
          [r0, r1, c0, c1] = [a0, a1, b0, b1];
          grew = true;
        }
      }
    }
    return [r0, r1, c0, c1];
  }

  /** Marks the picked cells. */
  private paintPick() {
    this.el.querySelectorAll(".blk-cell.cpick").forEach((c) => c.classList.remove("cpick"));
    const r = this.pickRect();
    if (!r || !this.cellPick) return;
    this.tableRows(this.cellPick.first).forEach((row, k) => {
      if (k < r[0] || k > r[1]) return;
      cellsOf(row.querySelector(".blk-text") as HTMLElement).forEach((c, i) => c.classList.toggle("cpick", i >= r[2] && i <= r[3]));
    });
  }

  /** Merges the picked cells into one: their text goes into the first, a
   * line apart, as Word does. */
  private async mergeCells(blk: HTMLElement) {
    if (this.readonlyNote()) return;
    const rows = this.tableRows(blk);
    const r = this.cellPick?.first === rows[0] ? this.pickRect() : null;
    if (!r || (r[0] === r[1] && r[2] === r[3])) return void toast("סמן קודם את התאים: גרור עליהם בעכבר, או לחץ על תא ואחר כך Shift+לחיצה על תא אחר");
    const [r0, r1, c0, c1] = r;
    await this.flushAll();
    const n = this.columnsOf(rows);
    const meta: TableMeta = { widths: [], ...this.tableMeta(rows[0]) };
    const grid = rows.map((row) => {
      const x = this.toIn(row);
      const cs = splitRow(x.text, x.spans);
      while (cs.length < n) cs.push({ text: "", spans: [] });
      return { x, cs };
    });
    let text = "";
    const spans: Span[] = [];
    for (let k = r0; k <= r1; k++) {
      for (let c = c0; c <= c1; c++) {
        const cell = grid[k].cs[c];
        grid[k].cs[c] = { text: "", spans: [] };
        if (!cell.text.trim()) continue;
        if (text) text += LINE_BREAK;
        spans.push(...shiftSpans(cell.spans, clen(text)));
        text += cell.text;
      }
    }
    grid[r0].cs[c0] = { text, spans };
    const inside = (m: Merge) => m.row >= r0 && m.row + m.rows - 1 <= r1 && m.col >= c0 && m.col + m.cols - 1 <= c1;
    const merges = [...(meta.merges ?? []).filter((m) => !inside(m)), { row: r0, col: c0, rows: r1 - r0 + 1, cols: c1 - c0 + 1 }];
    const items = grid.map(({ x, cs }) => ({ ...x, ...joinRow(cs) }));
    await this.rewriteTable(rows, items, { ...meta, merges }, "מיזוג תאים");
    await this.reloadAt(rows[r0].dataset.id!, c0, "end");
  }

  /** Splits the merged cell of the caret back into cells; its text stays in
   * the first. */
  private async splitCell(blk: HTMLElement, c: number) {
    const rows = this.tableRows(blk);
    const ms = this.tableMeta(rows[0])?.merges ?? [];
    const m = mergeAt(ms, rows.indexOf(blk), c);
    if (!m) return void toast("התא שבו הסמן אינו ממוזג");
    await this.setTable(blk, { merges: ms.filter((x) => x !== m) }, "פיצול תא", c);
  }

  /** The keys that move between the cells of a row and add rows. True when
   * the key was taken. */
  private async onRowKey(e: KeyboardEvent, blk: HTMLElement, text: HTMLElement): Promise<boolean> {
    const cells = cellsOf(text);
    const ci = this.cellIndex(blk);
    const cell = cells[ci];
    if (!cell || e.ctrlKey || e.metaKey || e.altKey) return false;
    const rows = this.tableRows(blk);
    const ri = rows.indexOf(blk);
    const rowText = (r: HTMLElement) => r.querySelector(".blk-text") as HTMLElement;
    if (e.key === "Tab") {
      e.preventDefault();
      // The cells that a merge covers are passed over.
      const next = cells.slice(ci + 1).find(usable);
      const prev = cells.slice(0, ci).reverse().find(usable);
      if (!e.shiftKey) {
        if (next) setCaret(next, "end");
        else if (rows[ri + 1]) setCaret(cellsOf(rowText(rows[ri + 1])).find(usable) ?? rowText(rows[ri + 1]), "end");
        else await this.addRow(blk, true);
      } else if (prev) setCaret(prev, "end");
      else if (rows[ri - 1]) setCaret(cellsOf(rowText(rows[ri - 1])).reverse().find(usable) ?? rowText(rows[ri - 1]), "end");
      return true;
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      await this.addRow(blk, true);
      return true;
    }
    const sel = getSelection();
    const collapsed = !!sel && sel.isCollapsed;
    const off = collapsed ? caretOffsetIn(cell) : -1;
    const len = clen(readText(cell).text);
    const rowEmpty = !readText(text).text.split(CELL).join("").trim();
    if (e.key === "Backspace" && off === 0) {
      e.preventDefault();
      if (rowEmpty && rows.length > 1) await this.deleteRow(blk);
      else if (ci > 0) setCaret(cells[ci - 1], "end");
      return true;
    }
    if (e.key === "Delete" && collapsed && off >= len) {
      e.preventDefault();
      if (ci + 1 < cells.length) setCaret(cells[ci + 1], "start");
      return true;
    }
    if ((e.key === "ArrowDown" || e.key === "ArrowUp") && !e.shiftKey && collapsed) {
      const down = e.key === "ArrowDown";
      if (!this.onEdgeLine(cell, down)) return false;
      const target = this.textSibling(blk, down);
      if (!target) return false;
      e.preventDefault();
      const t = rowText(target);
      const tc = cellsOf(t);
      if (tc.length) setCaret(tc.slice(0, Math.min(ci, tc.length - 1) + 1).reverse().find(usable) ?? tc[0], down ? "start" : "end");
      else {
        t.focus();
        setCaret(t, down ? "start" : "end");
      }
      return true;
    }
    return false;
  }

  /** The styles to pick from, headings first and then text; the opening
   * paragraph is set by the layout, so it shows only when it is `keep`. */
  private styleItems(keep: string, pick: (style: string) => void) {
    return [...(S.st?.styles ?? [])]
      .filter((s) => s.id !== "opening" || s.id === keep)
      .sort((a, b) => Number(a.level === null) - Number(b.level === null))
      .flatMap((s, i, all) => [
        ...(i > 0 && s.level === null && all[i - 1].level !== null ? [{ label: "", sep: true, onClick: () => {} }] : []),
        { label: s.name, hint: s.level ? (s.base ? "" : `כותרת ${s.level}`) : s.word ? "מ-Word" : "", onClick: () => pick(s.id) },
      ]);
  }

  /** The picked paragraphs that hold text (not pictures), in book order. */
  private pickedTextIds(): string[] {
    return this.blocks().filter((b) => this.picked.has(b.dataset.id!) && !b.dataset.image).map((b) => b.dataset.id!);
  }

  /** The style menu for all the picked paragraphs together. */
  private pickedStyleMenu(anchor: HTMLElement) {
    menu(anchor, this.styleItems("", (s) => void this.setPickedStyle(s)));
  }

  private pickedStyleMenuAt(x: number, y: number) {
    menuAt(x, y, this.styleItems("", (s) => void this.setPickedStyle(s)));
  }

  /** Puts every picked text paragraph in one style, as one step to undo. */
  async setPickedStyle(style: string) {
    if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
    const ids = this.pickedTextIds();
    if (!ids.length) return;
    await this.flushAll();
    await mutate(call("set_paragraph_style", { partId: this.partId, ids, style }));
    for (const id of ids) {
      const blk = this.blockOf(id);
      if (blk) this.showStyle(blk, style);
    }
    this.syncPicks();
    const n = ids.length;
    toast(n === 1 ? `הפסקה הועברה לסגנון ״${this.styleName(style)}״` : `${n.toLocaleString("he-IL")} פסקאות הועברו לסגנון ״${this.styleName(style)}״`, { action: "בטל", onAction: () => emit("undo-request") });
  }

  private styleMenu(blk: HTMLElement, anchor: HTMLElement) {
    const ro = !!S.st?.readonly;
    const style = blk.dataset.style ?? "body";
    const empty = !blk.dataset.image && !readText(blk.querySelector(".blk-text") as HTMLElement).text;
    menu(anchor, [
      ...this.styleItems(style, (s) => void this.setStyle(blk, s)),
      { label: "", sep: true, onClick: () => {} },
      { label: `עיצוב הסגנון ״${this.styleName(style)}״`, onClick: () => openStyleDesign(style) },
      { label: "סגנון חדש מהפסקה הזו…", disabled: ro || !!S.st?.styles.find((s) => s.id === style)?.level, onClick: () => void this.newStyleFrom(blk, style) },
      { label: "", sep: true, onClick: () => {} },
      { label: "מחק את הפסקה", disabled: ro, onClick: () => void this.deleteBlock(blk) },
      { label: "בחר פסקאות מכאן", hint: "Shift+לחיצה", disabled: ro, onClick: () => this.pickRange(blk.dataset.id!, blk.dataset.id!) },
      { label: "בחר מכאן עד סוף החלק", disabled: ro, onClick: () => this.pickAll(blk.dataset.id!) },
      ...(empty
        ? [{ label: `מחק את כל הפסקאות הריקות בסגנון ״${this.styleName(style)}״ בספר`, disabled: ro, onClick: () => void this.deleteEmptyOfStyle(style) }]
        : []),
    ]);
  }

  /** Asks for a name, makes a text style like the paragraph's and puts the paragraph in it. */
  private async newStyleFrom(blk: HTMLElement, style: string) {
    const name = await askName("סגנון טקסט חדש", "שם הסגנון, למשל ״תוספת״");
    if (!name) return;
    await this.flushAll();
    const id = await mutate(call<string>("add_text_style", { name, from: style === "opening" ? "body" : style, partId: this.partId, ids: [blk.dataset.id] }));
    blk.className = `blk cur s-${id}`;
    blk.dataset.style = id;
    (blk.querySelector(".blk-style") as HTMLElement).textContent = name;
    openStyleDesign(id);
  }

  /** Deletes a whole paragraph (or picture), whatever is in it. */
  private async deleteBlock(blk: HTMLElement) {
    await this.flushAll();
    const near = (blk.previousElementSibling ?? blk.nextElementSibling) as HTMLElement | null;
    this.dirty.delete(blk.dataset.id!);
    await mutate(call("replace_paragraphs", { partId: this.partId, remove: [blk.dataset.id], after: null, new: [], label: "מחיקת פסקה" }));
    blk.remove();
    const t = near?.querySelector(".blk-text") as HTMLElement | null;
    if (t) {
      t.focus();
      setCaret(t, "end");
    }
    toast("הפסקה נמחקה", { action: "בטל", onAction: () => emit("undo-request") });
  }

  /** Deletes every empty paragraph of a style in the book. */
  private async deleteEmptyOfStyle(style: string) {
    await this.flushAll();
    const n = await mutate(call<number>("delete_empty_paragraphs", { style }));
    await this.load(this.partId);
    toast(n ? `נמחקו ${n.toLocaleString("he-IL")} פסקאות ריקות` : "לא נמצאו פסקאות ריקות בסגנון הזה", n ? { action: "בטל", onAction: () => emit("undo-request") } : undefined);
  }

  async setStyle(blk: HTMLElement, style: string) {
    await this.flushAll();
    await mutate(call("set_paragraph_style", { partId: this.partId, ids: [blk.dataset.id], style }));
    const nb = this.showStyle(blk, style);
    nb.classList.add("cur");
    if (nb !== blk) setCaret(nb.querySelector(".blk-text") as HTMLElement, "start");
  }

  /** Shows a paragraph in the style it was just given: the block itself, or
   * a new one in its place when it becomes a row of a table or stops being one. */
  private showStyle(blk: HTMLElement, style: string): HTMLElement {
    if ((style === TABLE) !== !!blk.dataset.row) {
      const { text, spans } = this.toIn(blk);
      const nb = this.makeBlock({ id: blk.dataset.id!, style, text, spans, ...(blk.dataset.pageBreak ? { page_break: true } : {}) });
      blk.replaceWith(nb);
      return nb;
    }
    if (isHeading(style) && !isHeading(blk.dataset.style ?? "")) {
      // As the book does: a new heading loses the bold, italic and underline
      // typed into it, and keeps its footnote references and sources.
      const el = blk.querySelector(".blk-text") as HTMLElement | null;
      if (el) {
        const { text, spans } = readText(el);
        renderText(el, text, spans.filter((s) => s.cstyle).map((s) => ({ ...s, bold: false, italic: false, underline: false })));
      }
    }
    [...blk.classList].filter((c) => c.startsWith("s-")).forEach((c) => blk.classList.remove(c));
    blk.classList.add(`s-${style}`);
    blk.dataset.style = style;
    (blk.querySelector(".blk-style") as HTMLElement).textContent = this.styleName(style);
    return blk;
  }

  /** Opens the paragraph style menu for the block under the caret. */
  styleMenuForCurrent(anchor: HTMLElement): boolean {
    const blk = this.currentBlock();
    if (!blk) return false;
    this.styleMenu(blk, anchor);
    return true;
  }

  setCurrentStyle(style: string) {
    const blk = this.currentBlock();
    if (blk) void this.setStyle(blk, style);
  }

  /** Marks a block as changed from outside the editor (a footnote reference was inserted). */
  markDirty(blk: HTMLElement) {
    this.dirty.set(blk.dataset.id!, blk);
    this.flushTimer();
  }

  currentBlock(): HTMLElement | null {
    const a = document.activeElement?.closest?.(".blk") as HTMLElement | null;
    return a && this.el.contains(a) ? a : this.el.querySelector(".blk.cur");
  }

  private toIn(blk: HTMLElement): ParaIn {
    const t = blk.querySelector(".blk-text") as HTMLElement;
    const { text, spans } = readText(t);
    return { id: blk.dataset.id, style: blk.dataset.style ?? "body", text, spans };
  }

  private prevId(blk: HTMLElement): string | null {
    return (blk.previousElementSibling as HTMLElement | null)?.dataset?.id ?? null;
  }

  async flushAll() {
    if (!this.dirty.size) return;
    const items = [...this.dirty.values()];
    this.dirty.clear();
    for (const blk of items) {
      if (!blk.isConnected) continue;
      try {
        await mutate(call("replace_paragraphs", { partId: this.partId, remove: [], after: this.prevId(blk), new: [this.toIn(blk)], label: "הקלדה" }));
      } catch {
        this.dirty.set(blk.dataset.id!, blk);
      }
    }
    emit("editor-flushed", this.partId);
  }

  private async onKey(e: KeyboardEvent, blk: HTMLElement, text: HTMLElement) {
    if (blk.dataset.row && (await this.onRowKey(e, blk, text))) return;
    const mod = e.ctrlKey || e.metaKey;
    if (mod && !e.altKey) {
      const k = e.code;
      if (k === "KeyB" || k === "KeyI" || k === "KeyU") {
        e.preventDefault();
        document.execCommand(k === "KeyB" ? "bold" : k === "KeyI" ? "italic" : "underline");
        this.dirty.set(blk.dataset.id!, blk);
        this.flushTimer();
        return;
      }
      if (k === "KeyA" && !e.shiftKey) {
        // A second Ctrl+A, when the paragraph is already all selected, picks every paragraph of the part.
        const sel = getSelection();
        const len = (text.textContent ?? "").length;
        if (!len || (sel && sel.toString().length >= len)) {
          e.preventDefault();
          this.pickAll();
        }
        return;
      }
      const m = /^(Digit|Numpad)([0-4])$/.exec(k);
      if (m) {
        e.preventDefault();
        const n = Number(m[2]);
        await this.setStyle(blk, n === 0 ? "body" : `h${n}`);
      }
      return; // other shortcuts (undo, save, palette) are global
    }
    if (e.key === "Enter" && e.shiftKey) {
      // A line break inside the paragraph: a long heading stays one heading.
      e.preventDefault();
      document.execCommand("insertLineBreak");
      this.dirty.set(blk.dataset.id!, blk);
      this.flushTimer();
    } else if (e.key === "Enter") {
      e.preventDefault();
      await this.split(blk, text);
    } else if (e.key === "Backspace" && this.atEdge(text, "start") && blk.previousElementSibling) {
      e.preventDefault();
      const prev = blk.previousElementSibling as HTMLElement;
      // An empty paragraph just goes (after a picture too, which is not merged into).
      if (!readText(text).text) return void (await this.dropEmpty(blk, prev));
      if (prev.dataset.image) return;
      // A paragraph is not merged into a row of a table: the caret goes there.
      if (prev.dataset.row) return void setCaret(prev.querySelector(".blk-text") as HTMLElement, "end");
      await this.merge(prev, blk);
    } else if (e.key === "Delete" && this.atEdge(text, "end") && blk.nextElementSibling) {
      e.preventDefault();
      const next = blk.nextElementSibling as HTMLElement;
      // An empty paragraph goes, and the next one keeps its own style.
      if (!readText(text).text) return void (await this.dropEmpty(blk, next, true));
      if (next.dataset.image) return;
      if (next.dataset.row) return void setCaret(next.querySelector(".blk-text") as HTMLElement, "start");
      await this.merge(blk, next);
    } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && e.shiftKey) {
      // Shift and an arrow past the first or last line picks whole paragraphs.
      const down = e.key === "ArrowDown";
      const next = (down ? blk.nextElementSibling : blk.previousElementSibling) as HTMLElement | null;
      if (next?.classList.contains("blk") && this.onEdgeLine(text, down)) {
        e.preventDefault();
        this.pickRange(blk.dataset.id!, next.dataset.id!);
      }
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      this.maybeCross(e, blk, text, e.key === "ArrowDown");
    }
  }

  /** Removes an empty paragraph and moves the caret to the nearest text. */
  private async dropEmpty(blk: HTMLElement, near: HTMLElement, forward = false) {
    this.dirty.delete(blk.dataset.id!);
    await mutate(call("replace_paragraphs", { partId: this.partId, remove: [blk.dataset.id], after: null, new: [], label: "מחיקת פסקה" }));
    const target = near.dataset.image ? this.textSibling(near, forward) ?? this.textSibling(near, !forward) : near;
    blk.remove();
    if (target) {
      const t = target.querySelector(".blk-text") as HTMLElement;
      t.focus();
      setCaret(t, forward ? "start" : "end");
    }
  }

  /** The nearest block with text before or after `blk`, past any pictures. */
  private textSibling(blk: HTMLElement, down: boolean): HTMLElement | null {
    let n = (down ? blk.nextElementSibling : blk.previousElementSibling) as HTMLElement | null;
    while (n && n.dataset.image) n = (down ? n.nextElementSibling : n.previousElementSibling) as HTMLElement | null;
    return n;
  }

  private atEdge(text: HTMLElement, edge: "start" | "end"): boolean {
    const sel = getSelection();
    if (!sel || !sel.isCollapsed) return false;
    const off = caretOffsetIn(text);
    return edge === "start" ? off === 0 : off >= clen(readText(text).text);
  }

  /** Whether the end of the selection is on the first (or last) line of the paragraph. */
  private onEdgeLine(text: HTMLElement, down: boolean): boolean {
    const sel = getSelection();
    if (!sel || !sel.rangeCount || !sel.focusNode) return false;
    const r = document.createRange();
    r.setStart(sel.focusNode, sel.focusOffset);
    r.collapse(true);
    const rect = r.getClientRects()[0] ?? r.getBoundingClientRect();
    const box = text.getBoundingClientRect();
    if (!rect || (!rect.height && !rect.top)) return true;
    const lh = parseFloat(getComputedStyle(text).lineHeight) || 24;
    return down ? box.bottom - rect.bottom < lh * 0.9 : rect.top - box.top < lh * 0.9;
  }

  private maybeCross(e: KeyboardEvent, blk: HTMLElement, text: HTMLElement, down: boolean) {
    const sel = getSelection();
    if (!sel || !sel.rangeCount || !sel.isCollapsed) return;
    const rect = sel.getRangeAt(0).getClientRects()[0] ?? sel.getRangeAt(0).getBoundingClientRect();
    const box = text.getBoundingClientRect();
    const lh = parseFloat(getComputedStyle(text).lineHeight) || 24;
    const edge = down ? box.bottom - rect.bottom < lh * 0.9 : rect.top - box.top < lh * 0.9;
    const target = this.textSibling(blk, down);
    if (edge && target) {
      e.preventDefault();
      const t = target.querySelector(".blk-text") as HTMLElement;
      t.focus();
      setCaret(t, down ? "start" : "end");
    }
  }

  private nextStyleAfter(style: string): string {
    return /^h[1-4]$/.test(style) ? "body" : style;
  }

  private async split(blk: HTMLElement, text: HTMLElement) {
    const sel = getSelection();
    if (!sel || !sel.rangeCount) return;
    if (!sel.isCollapsed) sel.deleteFromDocument();
    const r = sel.getRangeAt(0);
    const { left, right } = splitAt(text, r.startContainer, r.startOffset);
    const style = blk.dataset.style ?? "body";
    const nextStyle = this.nextStyleAfter(style);
    this.dirty.delete(blk.dataset.id!);
    const ids = await mutate(
      call<string[]>("replace_paragraphs", {
        partId: this.partId,
        remove: [],
        after: this.prevId(blk),
        new: [
          { id: blk.dataset.id, style, text: left.text, spans: left.spans },
          { id: null, style: nextStyle, text: right.text, spans: right.spans },
        ],
        label: "פסקה חדשה",
      }),
    );
    renderText(text, left.text, left.spans);
    const nb = this.makeBlock({ id: ids[1], style: nextStyle, text: right.text, spans: right.spans });
    blk.after(nb);
    const t = nb.querySelector(".blk-text") as HTMLElement;
    t.focus();
    setCaret(t, "start");
    nb.scrollIntoView({ block: "nearest" });
  }

  private async merge(a: HTMLElement, b: HTMLElement) {
    await this.flushAll();
    const A = this.toIn(a);
    const B = this.toIn(b);
    const joinAt = clen(A.text);
    const text = A.text + B.text;
    const spans = [...A.spans, ...shiftSpans(B.spans, joinAt)];
    await mutate(call("replace_paragraphs", { partId: this.partId, remove: [B.id], after: this.prevId(a), new: [{ ...A, text, spans }], label: "מיזוג פסקאות" }));
    const at = a.querySelector(".blk-text") as HTMLElement;
    renderText(at, text, spans);
    b.remove();
    at.focus();
    setCaret(at, joinAt);
  }

  private async onPaste(e: ClipboardEvent, blk: HTMLElement, text: HTMLElement) {
    e.preventDefault();
    const table = pastedTable(e);
    if (table) return void (await this.pasteTable(blk, table));
    if (blk.dataset.row) {
      // In a cell: all of it in the cell, its lines as line breaks.
      const t = (e.clipboardData?.getData("text/plain") ?? "")
        .replace(/\r\n?/g, "\n")
        .replace(/[\v\u2028\n]+/g, LINE_BREAK)
        .replace(/\t+/g, " ")
        .replace(/^\u2028+|\u2028+$/g, "");
      if (t) insertWithBreaks(t);
      return;
    }
    const raw = pastedText(e);
    // A manual line break (Word copies it as \v) stays a line break inside the paragraph.
    const clean = raw
      .replace(/\r\n?/g, "\n")
      .replace(/[\v\u2028]/g, LINE_BREAK)
      .split("\n")
      .map((l) => l.replace(/[^\S\u2028]+$/g, "").replace(/^\u2028+|\u2028+$/g, ""))
      .filter((l) => l.trim() !== "");
    if (!clean.length) return;
    if (clean.length === 1) {
      insertWithBreaks(clean[0]);
      return;
    }
    const sel = getSelection();
    if (!sel || !sel.rangeCount) return;
    if (!sel.isCollapsed) sel.deleteFromDocument();
    const r = sel.getRangeAt(0);
    const { left, right } = splitAt(text, r.startContainer, r.startOffset);
    const style = blk.dataset.style ?? "body";
    const firstText = left.text + clean[0];
    const lastText = clean[clean.length - 1] + right.text;
    const items: ParaIn[] = [
      { id: blk.dataset.id, style, text: firstText, spans: left.spans },
      ...clean.slice(1, -1).map((t) => ({ id: null, style: this.nextStyleAfter(style), text: t, spans: [] as Span[] })),
      { id: null, style: this.nextStyleAfter(style), text: lastText, spans: shiftSpans(right.spans, clen(clean[clean.length - 1])) },
    ];
    this.dirty.delete(blk.dataset.id!);
    const ids = await mutate(call<string[]>("replace_paragraphs", { partId: this.partId, remove: [], after: this.prevId(blk), new: items, label: "הדבקה" }));
    renderText(text, firstText, left.spans);
    let anchor = blk;
    items.slice(1).forEach((it, i) => {
      const nb = this.makeBlock({ id: ids[i + 1], style: it.style, text: it.text, spans: it.spans });
      anchor.after(nb);
      anchor = nb;
    });
    toast(`הודבקו ${items.length} פסקאות`, { action: "בטל", onAction: () => emit("undo-request") });
  }

  private async reportCaret() {
    const id = this.currentParId;
    if (!id || !S.lay?.ready || !this.blockOf(id)) return;
    try {
      const page = await call<number | null>("locate", { parId: id });
      if (page === null || page === undefined) return;
      const near = [S.current, S.current + 1, S.current - 1];
      if (S.mode !== "writing" && S.view !== "grid" && !near.includes(page)) goTo(page);
      const t = this.el.querySelector<HTMLElement>(`.blk[data-id="${id}"] .blk-text`);
      const offset = t && t.contains(getSelection()?.anchorNode ?? null) ? caretOffsetIn(t) : 0;
      emit("caret", { parId: id, page, offset });
    } catch {
      /* the layout may not be ready */
    }
  }

  /** Puts the cursor `offset` characters into a paragraph of the open part. */
  placeCaret(parId: string, offset: number): boolean {
    const t = this.el.querySelector<HTMLElement>(`.blk[data-id="${parId}"] .blk-text`);
    if (!t) return false;
    t.focus({ preventScroll: true });
    setCaret(t, offset);
    const b = t.closest<HTMLElement>(".blk");
    if (b) reveal(b);
    return true;
  }

  async focusPar(parId: string) {
    const b = this.el.querySelector<HTMLElement>(`.blk[data-id="${parId}"]`);
    if (!b) return;
    const t = b.querySelector<HTMLElement>(".blk-text");
    // A row of a table takes the caret in its first cell.
    if (t?.dataset.row !== undefined) setCaret(t, "start");
    else t?.focus({ preventScroll: true });
    reveal(b, "center");
  }

  format(kind: "bold" | "italic" | "underline" | "source") {
    const blk = this.currentBlock();
    if (!blk || blk.dataset.image) return;
    const text = blk.querySelector(".blk-text") as HTMLElement;
    text.focus();
    if (kind === "source") {
      const sel = getSelection();
      if (!sel || sel.isCollapsed) return;
      const r = sel.getRangeAt(0);
      const span = h("span", { dataset: { cs: "source" }, class: "cs-source" });
      span.append(r.extractContents());
      r.insertNode(span);
    } else document.execCommand(kind);
    this.dirty.set(blk.dataset.id!, blk);
    this.flushTimer();
  }

  /** A line break inside the paragraph at the caret (as Shift+Enter). */
  lineBreak() {
    const blk = this.currentBlock();
    if (!blk || blk.dataset.image) return void toast("הצב את הסמן בתוך הפסקה");
    (blk.querySelector(".blk-text") as HTMLElement).focus();
    document.execCommand("insertLineBreak");
    this.dirty.set(blk.dataset.id!, blk);
    this.flushTimer();
  }

  /** The style of the paragraph at the caret, for the toolbar. */
  currentStyle(): { id: string; name: string } | null {
    const blk = this.currentBlock();
    if (!blk || blk.dataset.image) return null;
    const id = blk.dataset.style ?? "body";
    return { id, name: this.styleName(id) };
  }

  /** Whether the paragraph at the caret is marked to be numbered. */
  currentNumbered(): boolean {
    const blk = this.currentBlock();
    return !!blk && this.isNumbered(blk.dataset.id!);
  }

  /** Numbers the picked paragraphs, or the one at the caret, or takes the
   * numbering off: off when the first of them is numbered already. */
  async toggleNumbering() {
    const ids = this.picked.size ? this.pickedTextIds() : [this.currentBlock()].filter((b) => b && !b.dataset.image).map((b) => b!.dataset.id!);
    if (!ids.length) return void toast("הצב את הסמן בתוך הפסקה");
    await this.numberPicked(!this.isNumbered(ids[0]), ids);
  }

  /** The text paragraphs a tool acts on: the picked ones, or the one at the caret. */
  private targets(): HTMLElement[] {
    if (this.picked.size) return this.blocks().filter((b) => this.picked.has(b.dataset.id!) && !b.dataset.image);
    const b = this.currentBlock();
    return b && !b.dataset.image ? [b] : [];
  }

  /** The selection inside one paragraph's text, in characters; null when nothing is selected there. */
  private selectedIn(text: HTMLElement): [number, number] | null {
    const sel = getSelection();
    if (!sel || !sel.rangeCount || sel.isCollapsed) return null;
    const r = sel.getRangeAt(0);
    if (!text.contains(r.startContainer) || !text.contains(r.endContainer)) return null;
    const upTo = (node: Node, off: number) => {
      const pre = document.createRange();
      pre.setStart(text, 0);
      pre.setEnd(node, off);
      const holder = document.createElement("div");
      holder.append(pre.cloneContents());
      return clen(readText(holder, true).text);
    };
    return [upTo(r.startContainer, r.startOffset), upTo(r.endContainer, r.endOffset)];
  }

  /** Takes bold, italic, underline and character styles off the selected
   * text, or off the whole paragraph (or the picked ones) when nothing is
   * selected. Footnote references stay. */
  async clearFormat() {
    if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
    const blocks = this.targets();
    if (!blocks.length) return void toast("הצב את הסמן בתוך הפסקה, או סמן בה טקסט");
    const changed: HTMLElement[] = [];
    for (const blk of blocks) {
      const el = blk.querySelector(".blk-text") as HTMLElement;
      const [a, b] = (blocks.length === 1 && this.selectedIn(el)) || [0, Infinity];
      const { text, spans } = readText(el);
      const out: Span[] = [];
      for (const s of spans) {
        if (s.cstyle?.startsWith("fn:") || s.end <= a || s.start >= b) {
          out.push(s);
          continue;
        }
        if (s.start < a) out.push({ ...s, end: a });
        if (s.end > b) out.push({ ...s, start: b });
      }
      if (out.length === spans.length && out.every((s, i) => s === spans[i])) continue;
      renderText(el, text, out);
      // A row's cells come back without their widths and merges.
      if (el.dataset.row !== undefined) this.showWidths();
      if (blocks.length === 1) setCaret(el, a === 0 && b === Infinity ? "end" : Math.min(b, clen(text)));
      changed.push(blk);
    }
    if (!changed.length) return void toast("אין כאן עיצוב להסיר");
    await this.saveBlocks(changed, "ניקוי עיצוב");
    toast("העיצוב הוסר", { action: "בטל", onAction: () => emit("undo-request") });
  }

  /** Changes the letters of the text with `fn` (taking niqqud off, and so
   * on): in the selection, the picked paragraphs or the paragraph at the
   * caret, or in the whole part. One step to undo. Footnotes are not touched. */
  async transformText(fn: (s: string) => string, wholePart: boolean, label: string) {
    if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
    const blocks = wholePart ? this.blocks().filter((b) => !b.dataset.image && b.querySelector(".blk-text")) : this.targets();
    if (!blocks.length) return void toast("הצב את הסמן בתוך הפסקה, או סמן בה טקסט");
    await this.flushAll();
    const sel = getSelection();
    const range = !wholePart && blocks.length === 1 && sel && sel.rangeCount && !sel.isCollapsed ? sel.getRangeAt(0) : null;
    const changed: HTMLElement[] = [];
    for (const blk of blocks) {
      const el = blk.querySelector(".blk-text") as HTMLElement;
      const inRange = range && el.contains(range.commonAncestorContainer) ? range : null;
      const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      const nodes: Text[] = [];
      for (let n = walker.nextNode(); n; n = walker.nextNode()) {
        if ((n.parentElement as HTMLElement | null)?.closest(".fn-ref, .cell-tab")) continue;
        if (inRange && !inRange.intersectsNode(n)) continue;
        nodes.push(n as Text);
      }
      let any = false;
      for (const n of nodes) {
        const t = n.data;
        const s = inRange && inRange.startContainer === n ? inRange.startOffset : 0;
        const e = inRange && inRange.endContainer === n ? inRange.endOffset : t.length;
        const mid = fn(t.slice(s, e));
        if (mid === t.slice(s, e)) continue;
        n.data = t.slice(0, s) + mid + t.slice(e);
        any = true;
      }
      if (any) changed.push(blk);
    }
    if (!changed.length) return void toast(wholePart ? "לא נמצא מה לשנות בחלק הזה" : "לא נמצא מה לשנות כאן");
    await this.saveBlocks(changed, label);
    const n = changed.length;
    toast(n === 1 ? `${label}: פסקה אחת שונתה` : `${label}: ${n.toLocaleString("he-IL")} פסקאות שונו`, { action: "בטל", onAction: () => emit("undo-request") });
  }

  /** Sends paragraphs changed in place as one step to undo. */
  private async saveBlocks(blocks: HTMLElement[], label: string) {
    for (const b of blocks) this.dirty.delete(b.dataset.id!);
    await this.flushAll();
    await mutate(call("replace_paragraphs", { partId: this.partId, remove: [], after: null, new: blocks.map((b) => this.toIn(b)), label }));
  }
}

export const editor = new Editor();
