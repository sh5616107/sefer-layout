import { call, FootnoteInfo, NoteRow, NoteTable, Span } from "./api";
import { caretOffsetIn, editor, imageUrl, readText, renderText, reveal, setCaret } from "./editor";
import { emit, mutate, on, S } from "./state";
import { confirmBox, debounce, h, menuAt, toast } from "./ui";
import { addToIndex } from "./bookindex";
import { addSource } from "./sources";

/** Footnotes of the part being edited (spec 3.1a): a reference in the text is
 * one character; its note is edited here, in the side or under the text. */

const FN_MARK = "";

class NotesPanel {
  el: HTMLElement;
  private list: HTMLElement;
  partId = "";
  items: FootnoteInfo[] = [];
  private seq = 0;
  /** The note the cursor was last in, while it has not gone back to the text. */
  private last: string | null = null;

  constructor() {
    this.list = h("div", { class: "fn-list" });
    this.el = h("div", { class: "fn-panel" }, h("div", { class: "fn-head strong", text: "הערות בחלק" }), this.list);
    // The cursor in a note is shown on the page too.
    const report = debounce(() => {
      const t = document.activeElement as HTMLElement | null;
      if (!t || !this.list.contains(t) || !t.classList.contains("fn-text")) return;
      const id = (t.closest(".fn-item") as HTMLElement | null)?.dataset.id;
      if (id) emit("caret", { parId: id, offset: caretOffsetIn(t) });
    }, 250);
    document.addEventListener("selectionchange", () => {
      if (this.list.contains(document.activeElement)) report();
    });
    // The toolbar's picture and table go into the note the cursor is in:
    // its buttons take the focus, so the note is the last one focused.
    document.addEventListener("focusin", (e) => {
      const t = e.target as HTMLElement | null;
      if (!t) return;
      const item = t.closest?.(".fn-item") as HTMLElement | null;
      if (item && this.list.contains(item)) this.last = item.dataset.id ?? null;
      else if (editor.el.contains(t) || t.isContentEditable) this.last = null;
    });
  }

  /** The note the cursor is in (or was in, before a toolbar button). */
  current(): string | null {
    return this.last && this.items.some((n) => n.id === this.last) && this.el.isConnected ? this.last : null;
  }

  /** Puts the cursor `offset` characters into a note of the open part. */
  placeCaret(id: string, offset: number): boolean {
    const t = this.list.querySelector<HTMLElement>(`.fn-item[data-id="${id}"] .fn-text`);
    if (!t) return false;
    t.focus({ preventScroll: true });
    setCaret(t, offset);
    reveal(t);
    return true;
  }

  label(id: string, index: number): string {
    const n = this.items.find((x) => x.id === id);
    // Before the layout has numbers: each stream counts on its own.
    const k = n ? this.items.filter((x) => !!x.stream2 === !!n.stream2).indexOf(n) : index;
    return S.lay?.note_labels?.[id] ?? this.hebrewOrDigits(k + 1, !!n?.stream2);
  }

  private hebrewOrDigits(n: number, stream2 = false): string {
    const marker = stream2 ? S.st?.design.note2?.marker : S.st?.design.note_marker;
    return marker === "hebrew" ? hebrew(n) : String(n);
  }

  /** Moves note `id` to the other stream: footnotes or sources. */
  private async moveStream(id: string, stream2: boolean) {
    if (S.st?.readonly) return;
    await mutate(call("set_footnote_stream", { partId: this.partId, id, stream2 }));
    await this.reload();
    this.numberMarkers();
    toast(stream2 ? "ההערה עברה להערות המקורות." : "ההערה עברה להערות השוליים.", { action: "בטל", onAction: () => emit("undo-request") });
  }

  async load(partId: string) {
    this.partId = partId;
    const my = ++this.seq;
    const part = S.st?.parts.find((p) => p.id === partId);
    // Parts drawn as a form have no notes.
    if (!part || part.kind === "cover" || part.kind === "toc" || part.kind === "copyright" || part.auto || part.page) {
      this.items = [];
      this.render();
      return;
    }
    const items = await call<FootnoteInfo[]>("part_footnotes", { partId });
    if (my !== this.seq) return;
    // While a note is being typed, redrawing the list would drop what is typed.
    const typing = this.list.contains(document.activeElement) && document.activeElement !== this.list;
    const sameIds = items.length === this.items.length && items.every((x, i) => x.id === this.items[i].id);
    if (typing && sameIds) {
      this.list.querySelectorAll<HTMLElement>(".fn-num").forEach((b, i) => (b.textContent = this.label(items[i].id, i)));
      this.numberMarkers();
      return;
    }
    this.items = items;
    this.render();
    this.numberMarkers();
  }

  /** Puts the printed number on every reference in the editor. */
  numberMarkers() {
    const refs = [...editor.el.querySelectorAll<HTMLElement>(".fn-ref")];
    refs.forEach((r, i) => {
      const id = r.dataset.cs?.slice(3) ?? "";
      r.dataset.n = this.label(id, i);
      r.classList.toggle("fn-src", !!this.items.find((x) => x.id === id)?.stream2);
    });
  }

  private render() {
    this.list.replaceChildren();
    if (!this.items.length) {
      this.list.append(h("div", { class: "muted small pad", text: "אין הערות בחלק הזה. Ctrl+Alt+F מוסיף הערה במקום הסמן." }));
      return;
    }
    this.items.forEach((n, i) => {
      const text = h("div", { class: "fn-text", contentEditable: S.st?.readonly ? "false" : "true", dir: "rtl", spellcheck: false, dataset: { note: n.id }, "aria-label": `הערה ${this.label(n.id, i)}` });
      // With words selected, the menu offers to add them to the index (and
      // cut and copy); without, the usual menu.
      text.addEventListener("contextmenu", (e) => {
        const sel = getSelection();
        if (!sel || sel.isCollapsed || !text.contains(sel.anchorNode)) return;
        e.preventDefault();
        const ro = !!S.st?.readonly;
        menuAt(e.clientX, e.clientY, [
          { label: "גזור", hint: "Ctrl+X", disabled: ro, onClick: () => document.execCommand("cut") },
          { label: "העתק", hint: "Ctrl+C", onClick: () => document.execCommand("copy") },
          { label: "", sep: true, onClick: () => {} },
          { label: "הוסף למפתח…", hint: "Ctrl+Alt+I", disabled: ro, onClick: () => addToIndex(sel.toString(), n.id) },
          { label: "הוסף למפתח מקורות…", disabled: ro, onClick: () => void addSource(sel.toString(), n.id) },
        ]);
      });
      renderText(text, n.text, n.spans);
      // One timer per field, bound to this very element: a timer kept from an
      // earlier drawing would read a field that is no longer on screen.
      const save = debounce(() => void this.save(n.id, text), 450);
      text.addEventListener("input", () => save());
      text.addEventListener("blur", () => save.flush());
      text.addEventListener("keydown", (e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          this.backToText(n.id);
        } else if (e.key === "Enter") {
          e.preventDefault(); // a footnote is one paragraph, Shift+Enter breaks a line in it
          if (e.shiftKey) {
            document.execCommand("insertLineBreak");
            save();
          }
        } else if ((e.ctrlKey || e.metaKey) && !e.altKey && (e.code === "KeyB" || e.code === "KeyI")) {
          e.preventDefault();
          document.execCommand(e.code === "KeyB" ? "bold" : "italic");
          save();
        }
      });
      text.addEventListener("paste", (e) => {
        e.preventDefault();
        const t = (e.clipboardData?.getData("text/plain") ?? "").replace(/\s+/g, " ");
        document.execCommand("insertText", false, t);
      });
      const move = S.st?.readonly
        ? null
        : h("button", {
            class: "link small fn-move",
            text: n.stream2 ? "העבר להערות" : "העבר למקורות",
            title: n.stream2 ? "ההערה תצא עם הערות השוליים" : "ההערה תצא ברצועת המקורות, מתחת להערות השוליים",
            onclick: () => void this.moveStream(n.id, !n.stream2),
          });
      this.list.append(
        h(
          "div",
          { class: "fn-item" + (n.stream2 ? " fn-src" : ""), dataset: { id: n.id } },
          h("button", { class: "fn-num", title: "עבור למקום ההפניה בטקסט", text: this.label(n.id, i), onclick: () => this.backToText(n.id) }),
          h("div", { class: "fn-body" }, n.stream2 ? h("div", { class: "fn-tag small", text: "מקור" }) : null, text, n.image ? this.pictureOf(n) : null, n.table?.rows.length ? this.tableOf(n, n.table) : null, move),
        ),
      );
    });
  }

  /** Puts a picture (from `file`, or one the user picks) under note `id`'s text. */
  async addImage(id: string, file?: string) {
    if (S.st?.readonly) return;
    const path = file ?? (await call<string | null>("pick_file", { title: "בחירת תמונה", exts: ["png", "jpg", "jpeg"] }));
    if (!path) return;
    await mutate(call("set_note_image", { partId: this.partId, id, path }));
    await this.reload();
    toast("התמונה נוספה מתחת להערה.", { action: "בטל", onAction: () => emit("undo-request") });
  }

  /** A table of two rows of two cells under note `id`'s text (or the cursor
   * in the one it has). */
  async addTable(id: string) {
    if (S.st?.readonly) return;
    const n = this.items.find((x) => x.id === id);
    if (n?.table?.rows.length) return void this.focusCell(id, 0, 0);
    const rows: NoteRow[] = [0, 1].map(() => ({ text: "\t", spans: [] }));
    await mutate(call("set_note_table", { partId: this.partId, id, rows, table: { widths: [] } }));
    await this.reload();
    this.focusCell(id, 0, 0);
  }

  private async reload() {
    this.items = await call<FootnoteInfo[]>("part_footnotes", { partId: this.partId });
    this.render();
  }

  private focusCell(id: string, r: number, c: number) {
    const cell = this.list.querySelector<HTMLElement>(`.fn-item[data-id="${id}"] .fn-grid tr:nth-child(${r + 1}) td:nth-child(${c + 1})`);
    if (!cell) return;
    cell.focus({ preventScroll: true });
    setCaret(cell, "end");
    reveal(cell);
  }

  /** The picture under a note: its width, its side, and taking it away. */
  private pictureOf(n: FootnoteInfo): HTMLElement {
    const im = n.image!;
    const img = h("img", { class: "fn-pic-img", alt: "תמונה בהערה" }) as HTMLImageElement;
    void imageUrl(im.asset).then((u) => (img.src = u)).catch(() => {});
    const ro = !!S.st?.readonly;
    const set = (args: Record<string, unknown>) => void mutate(call("set_image", { parId: n.id, ...args })).then(() => this.reload());
    const width = h(
      "select",
      { class: "field small", "aria-label": "רוחב התמונה", title: "רוחב התמונה, מתוך רוחב הטקסט", disabled: ro, onchange: (e: Event) => set({ frac: Number((e.target as HTMLSelectElement).value) }) },
      ...[0.2, 0.3, 0.4, 0.5, 0.6, 0.8, 1].map((f) => h("option", { value: String(f), text: `${Math.round(f * 100)}%`, selected: Math.abs(f - im.frac) < 0.05 })),
    );
    const side = h(
      "select",
      { class: "field small", "aria-label": "מיקום התמונה", disabled: ro, onchange: (e: Event) => set({ align: (e.target as HTMLSelectElement).value }) },
      ...[["right", "ימין"], ["center", "מרכז"], ["left", "שמאל"]].map(([v, t]) => h("option", { value: v, text: t, selected: v === im.align })),
    );
    const remove = h("button", {
      class: "pill small",
      text: "הסר תמונה",
      disabled: ro,
      onclick: async () => {
        await mutate(call("set_note_image", { partId: this.partId, id: n.id, path: null }));
        await this.reload();
      },
    });
    return h("div", { class: "fn-pic" }, img, h("div", { class: "fn-tools" }, width, side, remove));
  }

  /** The table under a note, its cells typed in place: Tab to the next
   * cell, Enter to the cell below. */
  private tableOf(n: FootnoteInfo, t: NoteTable): HTMLElement {
    const ro = !!S.st?.readonly;
    const cols = Math.max(1, ...t.rows.map((r) => r.text.split("\t").length));
    const grid = h("table", { class: "fn-grid" });
    const body = h("tbody");
    grid.append(body);
    let at: [number, number] = [0, 0];
    t.rows.forEach((row, r) => {
      const tr = h("tr");
      const cells = row.text.split("\t");
      let start = 0;
      for (let c = 0; c < cols; c++) {
        const txt = cells[c] ?? "";
        const end = start + [...txt].length;
        const spans: Span[] = row.spans
          .filter((s) => s.end > start && s.start < end)
          .map((s) => ({ ...s, start: Math.max(s.start, start) - start, end: Math.min(s.end, end) - start }));
        const td = h("td", { contentEditable: ro ? "false" : "true", dir: "rtl", spellcheck: false, class: t.table.header && r === 0 ? "head" : "" });
        renderText(td, txt, spans);
        td.addEventListener("focus", () => (at = [r, c]));
        td.addEventListener("input", () => {
          dirty = true;
          save();
        });
        td.addEventListener("blur", () => save.flush());
        td.addEventListener("paste", (e) => {
          e.preventDefault();
          document.execCommand("insertText", false, (e.clipboardData?.getData("text/plain") ?? "").replace(/\s+/g, " "));
        });
        td.addEventListener("keydown", (e) => {
          const go = (rr: number, cc: number) => {
            e.preventDefault();
            save.flush();
            const next = body.querySelector<HTMLElement>(`tr:nth-child(${rr + 1}) td:nth-child(${cc + 1})`);
            if (next) {
              next.focus();
              setCaret(next, "end");
            }
          };
          if (e.key === "Tab") {
            const k = r * cols + c + (e.shiftKey ? -1 : 1);
            if (k >= 0 && k < t.rows.length * cols) go(Math.floor(k / cols), k % cols);
            else e.preventDefault();
          } else if (e.key === "Enter" && !e.shiftKey) {
            if (r + 1 < t.rows.length) go(r + 1, c);
            else e.preventDefault();
          } else if (e.key === "Enter") {
            e.preventDefault();
            document.execCommand("insertLineBreak");
            dirty = true;
            save();
          } else if ((e.ctrlKey || e.metaKey) && !e.altKey && (e.code === "KeyB" || e.code === "KeyI")) {
            e.preventDefault();
            document.execCommand(e.code === "KeyB" ? "bold" : "italic");
            dirty = true;
            save();
          } else if (e.key === "Escape") {
            e.preventDefault();
            this.backToText(n.id);
          }
        });
        tr.append(td);
        start = end + 1;
      }
      body.append(tr);
    });
    // The table as typed: each row's cells side by side.
    const read = (): NoteRow[] =>
      [...body.querySelectorAll("tr")].map((tr) => {
        let text = "";
        const spans: Span[] = [];
        [...tr.querySelectorAll("td")].forEach((td, c) => {
          if (c > 0) text += "\t";
          const r = readText(td);
          const off = [...text].length;
          spans.push(...r.spans.map((s) => ({ ...s, start: s.start + off, end: s.end + off })));
          text += r.text.replace(/\t/g, " ");
        });
        return { text, spans };
      });
    const store = (rows: NoteRow[], table = t.table, redraw = false) =>
      mutate(call("set_note_table", { partId: this.partId, id: n.id, rows, table })).then(() => (redraw ? this.reload() : undefined));
    // Only a table typed in is stored (not every move between its cells).
    let dirty = false;
    const save = debounce(() => {
      if (!dirty) return;
      dirty = false;
      void store(read());
    }, 450);
    // A change of the rows or columns: merges and widths as Word had them no longer fit.
    const reshape = async (rows: NoteRow[], focus: [number, number]) => {
      save.cancel();
      await store(rows, { ...t.table, merges: [], widths: [] }, true);
      this.focusCell(n.id, focus[0], focus[1]);
    };
    const cellsOf = (row: NoteRow) => row.text.split("\t");
    const plain = (cells: string[]): NoteRow => ({ text: cells.join("\t"), spans: [] });
    const btn = (text: string, title: string, onclick: () => void) => h("button", { class: "pill small", text, title, disabled: ro, onclick });
    const tools = h(
      "div",
      { class: "fn-tools" },
      btn("שורה +", "שורה חדשה מתחת לשורה שבה הסמן", () => {
        const rows = read();
        rows.splice(at[0] + 1, 0, plain(Array(cols).fill("")));
        void reshape(rows, [at[0] + 1, 0]);
      }),
      btn("עמודה +", "עמודה חדשה משמאל לעמודה שבה הסמן", () => {
        const rows = read().map((r) => {
          const cs = cellsOf(r);
          cs.splice(at[1] + 1, 0, "");
          return plain(cs);
        });
        void reshape(rows, [at[0], at[1] + 1]);
      }),
      btn("מחק שורה", "מוחק את השורה שבה הסמן", () => {
        const rows = read();
        if (rows.length <= 1) return void removeAll();
        rows.splice(at[0], 1);
        void reshape(rows, [Math.min(at[0], rows.length - 1), at[1]]);
      }),
      btn("מחק עמודה", "מוחק את העמודה שבה הסמן", () => {
        if (cols <= 1) return void removeAll();
        const rows = read().map((r) => {
          const cs = cellsOf(r);
          cs.splice(at[1], 1);
          return plain(cs);
        });
        void reshape(rows, [at[0], Math.min(at[1], cols - 2)]);
      }),
      h("button", {
        class: "pill small" + (t.table.header ? " on" : ""),
        text: "שורת כותרת",
        title: "השורה הראשונה מודגשת",
        disabled: ro,
        onclick: async () => {
          save.cancel();
          await store(read(), { ...t.table, header: !t.table.header }, true);
        },
      }),
      btn("מחק טבלה", "מוחק את הטבלה מההערה", () => void removeAll()),
    );
    const removeAll = async () => {
      if (!(await confirmBox("למחוק את הטבלה מההערה?", "מחק"))) return;
      save.cancel();
      await mutate(call("set_note_table", { partId: this.partId, id: n.id, rows: null }));
      await this.reload();
    };
    return h("div", { class: "fn-table" }, grid, tools);
  }

  private async save(id: string, el: HTMLElement) {
    const { text, spans } = readText(el);
    await mutate(call("set_footnote", { partId: this.partId, id, text, spans }));
  }

  focus(id: string) {
    const t = this.list.querySelector<HTMLElement>(`.fn-item[data-id="${id}"] .fn-text`);
    if (!t) return;
    t.scrollIntoView({ block: "nearest" });
    t.focus();
    const sel = getSelection();
    if (sel) {
      sel.selectAllChildren(t);
      sel.collapseToEnd();
    }
  }

  /** Esc in a note returns to its reference in the text. */
  backToText(id: string) {
    const r = editor.el.querySelector<HTMLElement>(`.fn-ref[data-cs="fn:${id}"]`);
    if (!r) return;
    const blk = r.closest(".blk-cell, .blk-text") as HTMLElement | null;
    blk?.focus();
    const sel = getSelection();
    if (sel) {
      const range = document.createRange();
      range.setStartAfter(r);
      range.collapse(true);
      sel.removeAllRanges();
      sel.addRange(range);
    }
    r.scrollIntoView({ block: "center" });
  }
}

export const notes = new NotesPanel();

/** A footnote at the caret, or a note of the second stream (sources) with `stream2`. */
export async function insertFootnote(stream2 = false) {
  if (S.st?.readonly) return;
  const sel = getSelection();
  const inEditor = sel && sel.rangeCount && editor.el.contains(sel.anchorNode);
  const blk = editor.currentBlock();
  if (!inEditor || !blk) {
    toast("מקם את הסמן בטקסט, במקום שבו תבוא ההערה");
    return;
  }
  const range = sel!.getRangeAt(0);
  range.collapse(false);
  await editor.flushAll();
  const id = await mutate(call<string>("add_footnote", { partId: editor.partId, stream2 }));
  const ref = h("span", { class: "fn-ref", dataset: { cs: `fn:${id}` }, contentEditable: "false" }, FN_MARK);
  range.insertNode(ref);
  const after = document.createRange();
  after.setStartAfter(ref);
  after.collapse(true);
  sel!.removeAllRanges();
  sel!.addRange(after);
  editor.markDirty(blk);
  await editor.flushAll();
  await notes.load(editor.partId);
  notes.focus(id);
}

export function mountNotes() {
  const refresh = debounce(() => void notes.load(editor.partId || S.part), 300);
  on("editor-loaded", (id) => void notes.load(id));
  on("editor-flushed", () => refresh());
  on("layout", () => notes.numberMarkers());
  editor.el.addEventListener("click", (e) => {
    const r = (e.target as HTMLElement).closest?.(".fn-ref") as HTMLElement | null;
    if (r?.dataset.cs) notes.focus(r.dataset.cs.slice(3));
  });
}

/** 1..n as Hebrew letters, without gershayim (ו, כב, תקפ). */
function hebrew(n: number): string {
  const units = ["", "א", "ב", "ג", "ד", "ה", "ו", "ז", "ח", "ט"];
  const tens = ["", "י", "כ", "ל", "מ", "נ", "ס", "ע", "פ", "צ"];
  const hundreds = ["", "ק", "ר", "ש", "ת"];
  let out = "";
  let x = n;
  while (x >= 400) {
    out += "ת";
    x -= 400;
  }
  out += hundreds[Math.floor(x / 100)];
  x %= 100;
  if (x === 15) return out + "טו";
  if (x === 16) return out + "טז";
  return out + tens[Math.floor(x / 10)] + units[x % 10];
}
