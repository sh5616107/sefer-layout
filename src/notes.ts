import { call, FootnoteInfo } from "./api";
import { caretOffsetIn, editor, readText, renderText, setCaret } from "./editor";
import { emit, mutate, on, S } from "./state";
import { debounce, h, toast } from "./ui";

/** Footnotes of the part being edited (spec 3.1a): a reference in the text is
 * one character; its note is edited here, in the side or under the text. */

const FN_MARK = "";

class NotesPanel {
  el: HTMLElement;
  private list: HTMLElement;
  partId = "";
  items: FootnoteInfo[] = [];
  private seq = 0;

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
  }

  /** Puts the cursor `offset` characters into a note of the open part. */
  placeCaret(id: string, offset: number): boolean {
    const t = this.list.querySelector<HTMLElement>(`.fn-item[data-id="${id}"] .fn-text`);
    if (!t) return false;
    t.focus({ preventScroll: true });
    setCaret(t, offset);
    t.scrollIntoView({ block: "nearest" });
    return true;
  }

  label(id: string, index: number): string {
    return S.lay?.note_labels?.[id] ?? this.hebrewOrDigits(index + 1);
  }

  private hebrewOrDigits(n: number): string {
    return S.st?.design.note_marker === "hebrew" ? hebrew(n) : String(n);
  }

  async load(partId: string) {
    this.partId = partId;
    const my = ++this.seq;
    const part = S.st?.parts.find((p) => p.id === partId);
    // Parts drawn as a form have no notes.
    if (!part || part.kind === "cover" || part.kind === "toc" || part.kind === "copyright" || part.page) {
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
    });
  }

  private render() {
    this.list.replaceChildren();
    if (!this.items.length) {
      this.list.append(h("div", { class: "muted small pad", text: "אין הערות בחלק הזה. Ctrl+Alt+F מוסיף הערה במקום הסמן." }));
      return;
    }
    this.items.forEach((n, i) => {
      const text = h("div", { class: "fn-text", contentEditable: S.st?.readonly ? "false" : "true", dir: "rtl", spellcheck: false, "aria-label": `הערה ${this.label(n.id, i)}` });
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
      this.list.append(
        h(
          "div",
          { class: "fn-item", dataset: { id: n.id } },
          h("button", { class: "fn-num", title: "עבור למקום ההפניה בטקסט", text: this.label(n.id, i), onclick: () => this.backToText(n.id) }),
          text,
        ),
      );
    });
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
    const blk = r.closest(".blk-text") as HTMLElement | null;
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

export async function insertFootnote() {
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
  const id = await mutate(call<string>("add_footnote", { partId: editor.partId }));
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
