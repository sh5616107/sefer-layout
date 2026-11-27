import { call, Part } from "./api";
import { editor } from "./editor";
import { insertFootnote, notes } from "./notes";
import { openCharPicker } from "./chars";
import { pageSvg } from "./pages";
import { emit, goTo, labelRange, mutate, on, pageOf, S } from "./state";
import { $, confirmBox, h, kindNames, menu, menuAt, modal, toast, uniqueSvg } from "./ui";
import { icon } from "./icons";
import { headMenu, startHeadDrag } from "./headdrag";

let list: HTMLElement;
/** Parts whose whole list of headings is open. */
const expandedHeads = new Set<string>();
/** The deepest heading level shown in the list of headings (0: all of them).
 * Kept between sessions, for long books with many levels. */
let headDepth = (() => {
  try {
    return Number(localStorage.getItem("heads-depth")) || 0;
  } catch {
    return 0;
  }
})();
function setHeadDepth(d: number) {
  headDepth = d;
  try {
    localStorage.setItem("heads-depth", String(d));
  } catch {
    /* a convenience only */
  }
  draw();
}
let body: HTMLElement;
let summary: HTMLElement;
let textWrap: HTMLElement;

/** Drags a part by its handle with pointer events and moves it on release. */
function startPartDrag(e: PointerEvent, li: HTMLElement, id: string) {
  if (e.button !== 0) return;
  e.preventDefault();
  let target: { el: HTMLElement; after: boolean } | null = null;
  let moved = false;
  const clear = () => list.querySelectorAll(".drop-before, .drop-after").forEach((x) => x.classList.remove("drop-before", "drop-after"));
  const move = (ev: PointerEvent) => {
    if (!moved && Math.abs(ev.clientY - e.clientY) < 4) return;
    moved = true;
    li.classList.add("dragging");
    document.body.style.cursor = "grabbing";
    clear();
    target = null;
    const items = [...list.querySelectorAll<HTMLElement>(":scope > li.part")];
    for (const it of items) {
      const r = it.getBoundingClientRect();
      if (ev.clientY >= r.top && ev.clientY < r.bottom) {
        const after = ev.clientY >= r.top + r.height / 2;
        it.classList.add(after ? "drop-after" : "drop-before");
        target = { el: it, after };
        break;
      }
    }
    // Past the end of the list: after the last part.
    const last = items[items.length - 1];
    if (!target && last && ev.clientY >= last.getBoundingClientRect().bottom) {
      last.classList.add("drop-after");
      target = { el: last, after: true };
    }
  };
  const up = async () => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    document.body.style.cursor = "";
    li.classList.remove("dragging");
    clear();
    const t = target as { el: HTMLElement; after: boolean } | null;
    if (!moved || !t) return;
    const parts = S.st!.parts;
    const from = parts.findIndex((x) => x.id === id);
    let to = parts.findIndex((x) => x.id === t.el.dataset.id) + (t.after ? 1 : 0);
    if (from < to) to -= 1;
    if (from >= 0 && to >= 0 && from !== to) await mutate(call("move_part", { id, to }));
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
}
/** Toolbar buttons act on the caret, so a click must not move the focus. */
const keep = (e: Event) => e.preventDefault();

export function mountParts() {
  const root = $("parts-panel");
  summary = h("div", { class: "muted small", id: "page-count" });
  list = h("ul", { class: "part-list", role: "list" });
  body = h("div", { class: "tab-body" });
  textWrap = h("div", { class: "tab-body text-tab", hidden: true });
  const tabs = h(
    "div",
    { class: "tabs", role: "tablist" },
    h("button", { class: "tab", role: "tab", id: "tab-parts", text: "חלקים", onclick: () => setTab("parts") }),
    h("button", { class: "tab", role: "tab", id: "tab-text", text: "טקסט", onclick: () => setTab("text") }),
  );
  body.append(
    summary,
    list,
    h("button", {
      class: "link add-part",
      text: "+ חלק חדש",
      onclick: (e: Event) =>
        menu(e.currentTarget as HTMLElement, [
          ...["dedication", "approvals", "preface", "appendix", "index", "notes", "blank"].map((k) => ({
            label: kindNames[k],
            onClick: () => void addPart(k),
          })),
          { label: "", sep: true, onClick: () => {} },
          { label: "חלק מקובץ Word…", disabled: !!S.st?.readonly, onClick: () => void addWordPart() },
        ]),
    }),
  );
  const tools = h(
    "div",
    { class: "ed-tools" },
    h("button", { class: "tool", title: "מודגש (Ctrl+B)", "aria-label": "מודגש", html: "<b>מ</b>", onmousedown: keep, onclick: () => editor.format("bold") }),
    h("button", { class: "tool", title: "נטוי (Ctrl+I)", "aria-label": "נטוי", html: "<i>נ</i>", onmousedown: keep, onclick: () => editor.format("italic") }),
    h("button", { class: "tool", title: "סגנון תו ״מקור״", text: "מקור", onmousedown: keep, onclick: () => editor.format("source") }),
    h("span", { class: "sep" }),
    h("button", { class: "tool", title: "הוספת הערת שוליים (Ctrl+Alt+F)", text: "הערה", onmousedown: keep, onclick: () => void insertFootnote() }),
    h("button", { class: "tool", title: "בחירת תו, ניקוד וטעמים", text: "תו", onmousedown: keep, onclick: () => openCharPicker() }),
    h("button", { class: "tool", title: "הוספת תמונה (PNG או JPEG) אחרי הפסקה שבה הסמן", text: "תמונה", onmousedown: keep, onclick: () => void editor.insertImage() }),
    h("button", { class: "tool", title: "הוספת תוכן מקובץ Word (אחד או כמה) אחרי הפסקה שבה הסמן, עם הכותרות והערות השוליים", text: "Word", onmousedown: keep, onclick: () => void editor.insertWord() }),
    h("button", { class: "tool", title: "חוצץ בין מדור למדור: שם המדור בעמוד לבד, אחרי הפסקה שבה הסמן", text: "חוצץ", onmousedown: keep, onclick: () => void editor.insertDivider() }),
    h("button", { class: "tool", title: "חיפוש והחלפה (Ctrl+H)", "aria-label": "חיפוש והחלפה", onclick: () => emit("find") }, icon("search", 16)),
    h("span", { class: "sep" }),
    h("button", { class: "tool", title: "הורד שורה מהפסקה: צמצום קל של הריווח בפסקה הזאת בלבד", text: "−שורה", onmousedown: keep, onclick: () => void fitPar(-1) }),
    h("button", { class: "tool", title: "הוסף שורה לפסקה: ריווח קל של הפסקה הזאת בלבד", text: "+שורה", onmousedown: keep, onclick: () => void fitPar(1) }),
    h("button", { class: "tool", title: "החזר את הפסקה לריווח הרגיל", text: "ריווח רגיל", onmousedown: keep, onclick: () => void resetPar() }),
    h("span", { class: "grow" }),
    h("span", { class: "muted small", id: "word-count" }),
  );
  textWrap.append(tools, editor.el, notes.el);
  root.replaceChildren(tabs, body, textWrap);
  on("structure", draw);
  on("layout", draw);
  on("layout", () => {
    if (pendingJump && hasPage(pendingJump)) {
      const id = pendingJump;
      pendingJump = "";
      if (S.part === id) goTo(pageOf(id));
    }
  });
  on("structure", () => (document.getElementById("word-count")!.textContent = wordsOfPart()));
  on("goto", syncCurrent);
  on("current", syncCurrent);
  setTab(S.rightTab);
}

/** Takes a line out of (or adds one to) the paragraph at the caret. */
async function fitPar(dir: -1 | 1) {
  await editor.flushAll();
  const id = editor.currentParId;
  if (!id) return void toast("הצב את הסמן בתוך הפסקה");
  const r = await mutate(call<{ level: number; message: string }>("fit_paragraph", { parId: id, dir }));
  toast(r.message, { action: "בטל", onAction: () => emit("undo-request") });
}

async function resetPar() {
  const id = editor.currentParId;
  if (!id) return void toast("הצב את הסמן בתוך הפסקה");
  await mutate(call("reset_paragraph_fit", { parId: id }));
  toast("הפסקה חזרה לריווח הרגיל", { action: "בטל", onAction: () => emit("undo-request") });
}

function wordsOfPart(): string {
  const p = S.st?.parts.find((x) => x.id === S.part);
  return p ? `${p.words.toLocaleString("he-IL")} מילים` : "";
}

export function setTab(t: "parts" | "text") {
  S.rightTab = t;
  $("tab-parts").classList.toggle("on", t === "parts");
  $("tab-text").classList.toggle("on", t === "text");
  $("tab-parts").setAttribute("aria-selected", String(t === "parts"));
  $("tab-text").setAttribute("aria-selected", String(t === "text"));
  body.hidden = t !== "parts";
  textWrap.hidden = t !== "text";
  if (t === "text") void editor.load(S.part);
  emit("tab");
}

export function mountEditorIn(container: HTMLElement, notesHost?: HTMLElement) {
  container.append(editor.el);
  notesHost?.append(notes.el);
}
export function restoreEditor() {
  textWrap.append(editor.el, notes.el);
}

export async function reloadEditor() {
  await editor.load(S.part);
}

/** A part chosen before the layout gave it a page: jump there once it has one. */
let pendingJump = "";

export function selectPart(id: string, jump = true) {
  S.part = id;
  pendingJump = "";
  if (jump) {
    // A part with no page yet (just added) must not jump to the first page:
    // the panel would follow that page back to the part it belongs to.
    if (hasPage(id)) goTo(pageOf(id));
    else pendingJump = id;
  }
  draw();
  if (S.rightTab === "text" || S.mode === "writing") void editor.load(id);
  emit("part");
}

function hasPage(id: string): boolean {
  return !!S.lay?.pages.some((p) => p.part_id === id && !p.blank);
}

/** A new part after the selected one, filled from Word files. */
async function addWordPart() {
  const paths = await call<string[] | null>("pick_files", { title: "חלק חדש מקובץ Word (אפשר כמה קבצים יחד)", exts: ["docx", "txt"] });
  if (!paths?.length) return;
  const id = await mutate(call<string>("add_part_docx", { after: S.part, paths }));
  selectPart(id);
  toast("נוסף חלק חדש מהקובץ. אפשר לשנות את סוג החלק ואת שמו בהגדרות החלק.", { action: "בטל", onAction: () => emit("undo-request") });
}

async function addPart(kind: string) {
  const id = await mutate(call<string>("add_part", { kind, after: S.part }));
  selectPart(id);
  // Open it for typing: a new part starts empty.
  if (kind !== "blank" && S.mode !== "writing") setTab("text");
}

function syncCurrent() {
  const l = S.lay;
  if (!l) return;
  if (pendingJump) return;
  const p = l.pages[S.current];
  if (p && p.part_id && p.part_id !== S.part && S.rightTab === "parts") {
    S.part = p.part_id;
    draw();
  }
}

function draw() {
  const st = S.st;
  if (!st) return;
  const pages = S.lay?.pages.length ?? 0;
  summary.textContent = `${pages ? pages + " עמודים · " : ""}${st.parts.length} חלקים`;
  list.replaceChildren();
  for (const p of st.parts) list.append(partItem(p));
  thumbs();
}

function partDetail(p: Part): string {
  const bits: string[] = [];
  if (p.hidden) bits.push("מוסתר");
  if (p.kind === "toc") bits.push("נבנה אוטומטית");
  else if (p.kind === "cover") bits.push(S.st?.cover.image ? "תמונה מיובאת" : "נבנה משדות השער");
  if (p.numbering === "none" && !p.hidden) bits.push("בלי מספור");
  const cols = partColumns(p.kind, p.columns);
  if (cols > 1 && !["cover", "copyright", "toc", "blank"].includes(p.kind) && !p.page) bits.push(`${cols} טורים`);
  if (!bits.length && p.words) bits.push(`${p.words.toLocaleString("he-IL")} מילים`);
  return bits.join(" · ");
}

function partItem(p: Part): HTMLElement {
  const sel = p.id === S.part;
  const li = h(
    "li",
    { class: "part" + (sel ? " sel" : "") + (p.hidden ? " hidden-part" : ""), dataset: { id: p.id } },
    h(
      "div",
      { class: "part-row" },
      h("span", { class: "handle", "aria-hidden": "true", title: "גרור לשינוי סדר" }, icon("grip", 16)),
      h("div", { class: "thumb-mini", dataset: { part: p.id } }),
      h(
        "button",
        { class: "part-main", onclick: () => selectPart(p.id) },
        h("span", { class: "strong ellipsis", text: p.name }),
        h("span", { class: "muted small", text: labelRange(p.id) }),
        h("span", { class: "muted small ellipsis", text: partDetail(p) }),
      ),
      p.hidden ? h("span", { class: "muted", title: "מוסתר זמנית" }, icon("eyeoff", 16)) : null,
      h("button", { class: "icon part-gear", title: "הגדרות החלק", "aria-label": `הגדרות ${p.name}`, onclick: () => partSettings(p) }, icon("gear", 17)),
    ),
  );
  if (sel && p.headings.length) {
    const hs = h("ul", { class: "heads" });
    const all = expandedHeads.has(p.id);
    // Only the levels chosen above the list (all of them when the part has
    // just one level).
    const depths = [...new Set(p.headings.map((x) => x.depth))].sort((a, b) => a - b);
    const maxDepth = headDepth && depths.length > 1 ? headDepth : 99;
    const listed = p.headings.filter((x) => x.depth <= maxDepth);
    const shown = all ? listed : listed.slice(0, 8);
    // Which levels to list, from the right-click menu of the list.
    const levelItems = () =>
      depths.length > 1
        ? [
            { label: "", sep: true, onClick: () => {} },
            { label: "הצג כל הרמות", hint: maxDepth === 99 ? "✓" : "", onClick: () => setHeadDepth(0) },
            ...depths.slice(0, -1).map((d) => ({
              label: d === 1 ? "הצג רק רמה 1" : `הצג רמות 1 עד ${d}`,
              hint: maxDepth === d ? "✓" : "",
              onClick: () => setHeadDepth(d),
            })),
          ]
        : [];
    hs.addEventListener("contextmenu", (e: MouseEvent) => {
      if (e.defaultPrevented) return;
      const items = levelItems();
      if (!items.length) return;
      e.preventDefault();
      menuAt(e.clientX, e.clientY, items.slice(1));
    });
    if (maxDepth !== 99) hs.append(h("li", { class: "muted small heads-filter", text: maxDepth === 1 ? "מוצגת רק רמה 1 (לחיצה ימנית לשינוי)" : `מוצגות רמות 1 עד ${maxDepth} (לחיצה ימנית לשינוי)` }));
    for (const x of shown) {
      const pg = S.lay?.headings.find((y) => y.id === x.id)?.page;
      const i = p.headings.indexOf(x);
      hs.append(
        h(
          "li",
          {
            class: "head-item",
            dataset: { head: x.id },
            title: "גרור כדי להזיז את הכותרת עם כל התוכן שלה",
            style: { paddingInlineStart: `${(x.depth - 1) * 12}px` },
            onpointerdown: (e: PointerEvent) => startHeadDrag(e, e.currentTarget as HTMLElement, () => [...hs.querySelectorAll<HTMLElement>(".head-item")], p, x.id, maxDepth),
            oncontextmenu: (e: MouseEvent) => headMenu(e, p, i, levelItems()),
          },
          h(
            "button",
            {
              class: "head-link",
              onclick: async () => {
                if (pg !== undefined) goTo(pg);
                if (S.rightTab === "text") await editor.focusPar(x.id);
              },
            },
            h("span", { class: "ellipsis", text: x.text || "(בלי טקסט)" }),
            h("span", { class: "muted small", text: pg !== undefined ? S.lay?.pages[pg]?.label || String(pg + 1) : "" }),
          ),
        ),
      );
    }
    // The rest of the headings, on demand (and back to the first few).
    if (listed.length > 8) {
      hs.append(
        h("li", {},
          h("button", {
            class: "link small heads-more",
            text: all ? "הצג פחות" : `+ עוד ${listed.length - shown.length} כותרות`,
            "aria-expanded": String(all),
            onclick: () => {
              if (all) expandedHeads.delete(p.id);
              else expandedHeads.add(p.id);
              draw();
            },
          }),
        ),
      );
    }
    li.append(hs);
  }
  // Reorder with the mouse: the window catches HTML drag-and-drop for file drops.
  li.querySelector<HTMLElement>(".handle")!.addEventListener("pointerdown", (e) => startPartDrag(e, li, p.id));
  return li;
}

async function thumbs() {
  const l = S.lay;
  if (!l?.ready) return;
  for (const el of list.querySelectorAll<HTMLElement>(".thumb-mini")) {
    const id = el.dataset.part!;
    const idx = l.pages.findIndex((p) => p.part_id === id && !p.blank);
    if (idx < 0) continue;
    const pg = l.pages[idx];
    el.style.aspectRatio = `${pg.width} / ${pg.height}`;
    try {
      el.innerHTML = uniqueSvg(await pageSvg(idx));
    } catch {
      /* the thumbnail is decoration */
    }
  }
}

const colNames = ["", "טור אחד", "שני טורים", "שלושה טורים", "ארבעה טורים"];
/** Parts that carry the running text follow the book's columns; the rest
 * (preface, approvals...) are set in one column unless chosen otherwise. */
const followsBook = (kind: string) => ["body", "appendix", "index"].includes(kind);
/** The columns a part is set in, as the layout does it. */
export function partColumns(kind: string, own: number): number {
  return Math.min(4, Math.max(1, own > 0 ? own : followsBook(kind) ? S.st!.design.columns : 1));
}
/** Kinds the user may give a part by hand (the title page, its back and the
 * table of contents are built by the program). */
const pickKinds = ["body", "preface", "approvals", "dedication", "appendix", "index", "notes", "other"];

function partSettings(p: Part) {
  const m = modal(`הגדרות: ${p.name}`, { width: 440 });
  const name = h("input", { class: "field", value: p.name, "aria-label": "שם החלק" }) as HTMLInputElement;
  const num = h("select", { class: "field", "aria-label": "סגנון מספור" }) as HTMLSelectElement;
  for (const [v, t] of [["none", "בלי מספור"], ["hebrew", "אותיות עבריות"], ["digits", "ספרות"]]) num.append(h("option", { value: v, text: t, selected: p.numbering === v }));
  // What kind of part this is: it decides the columns and numbering it gets
  // by default (an introduction stays in one column in a two-column book).
  const builtIn = !pickKinds.includes(p.kind) || !!p.page;
  const kind = h("select", { class: "field", "aria-label": "סוג החלק" }) as HTMLSelectElement;
  for (const k of pickKinds) kind.append(h("option", { value: k, text: kindNames[k], selected: p.kind === k }));
  // Columns: the default for the kind, or one, two or three of its own.
  let colChoice = p.columns;
  const colSeg = h("div", { class: "seg wide tight", role: "group", "aria-label": "מספר טורים" });
  const colNote = h("div", { class: "muted small seg-note" });
  const drawCols = () => {
    const k = builtIn ? p.kind : kind.value;
    const opts = [0, 1, 2, 3, ...(colChoice === 4 ? [4] : [])];
    colSeg.replaceChildren(
      ...opts.map((v) =>
        h("button", {
          type: "button",
          class: v === colChoice ? "on" : "",
          "aria-pressed": String(v === colChoice),
          text: v === 0 ? "אוטומטי" : colNames[v],
          onclick: () => {
            colChoice = v;
            drawCols();
          },
        }),
      ),
    );
    const auto = partColumns(k, 0);
    colNote.textContent =
      colChoice === 0
        ? followsBook(k)
          ? `כמו בעיצוב הספר: ${colNames[auto]}.`
          : `${kindNames[k] ?? "חלק כזה"} מעומד בטור אחד גם כשהספר בכמה טורים.`
        : `החלק הזה תמיד ב${colNames[colChoice]}, בלי קשר לעיצוב הספר.`;
  };
  kind.addEventListener("change", drawCols);
  drawCols();
  const restart = h("select", { class: "field", "aria-label": "מתחיל מחדש או ממשיך" }) as HTMLSelectElement;
  for (const [v, t] of [["1", "מתחיל מחדש מ-1"], ["0", "ממשיך את החלק הקודם"]]) restart.append(h("option", { value: v, text: t, selected: String(p.restart ? 1 : 0) === v }));
  const chk = (label: string, v: boolean) => {
    const c = h("input", { type: "checkbox", checked: v }) as HTMLInputElement;
    return { c, row: h("label", { class: "chk" }, c, label) };
  };
  // An odd page is a left-hand page in a book bound on the right.
  const odd = chk((S.st?.design.binding_right ?? true) ? "מתחיל תמיד בעמוד שמאלי" : "מתחיל תמיד בעמוד ימני", p.start_odd);
  const toc = chk("נכלל בתוכן העניינים", p.in_toc);
  const hid = chk("הסתר זמנית (לא מעומד ולא מיוצא)", p.hidden);
  m.body.append(
    h("label", { class: "lbl", text: "שם" }, name),
    h("label", { class: "lbl", text: "סגנון מספור עמודים" }, num),
    h("label", { class: "lbl", text: "מספור" }, restart),
    ...(builtIn ? [] : [h("label", { class: "lbl", text: "סוג החלק" }, kind), h("div", { class: "lbl", text: "טורים" }), colSeg, colNote]),
    odd.row,
    toc.row,
    hid.row,
    h(
      "div",
      { class: "row between" },
      h("button", {
        class: "pill danger",
        text: "מחק חלק",
        onclick: async () => {
          const words = p.words;
          const ok = await confirmBox(
            words ? `החלק ״${p.name}״ כולל ${words.toLocaleString("he-IL")} מילים, והן יימחקו. אפשר לבטל מיד אחרי.` : `למחוק את ״${p.name}״?`,
            "מחק",
            "ביטול",
            true,
          );
          if (!ok) return;
          m.close();
          await mutate(call("delete_part", { id: p.id }));
        },
      }),
      h("button", {
        class: "pill primary",
        text: "שמור",
        onclick: async () => {
          m.close();
          await mutate(
            call("update_part", {
              id: p.id,
              patch: {
                name: name.value.trim() || p.name,
                numbering: num.value,
                restart: restart.value === "1",
                ...(builtIn ? {} : { kind: kind.value, columns: colChoice }),
                start_odd: odd.c.checked,
                in_toc: toc.c.checked,
                hidden: hid.c.checked,
              },
            }),
          );
        },
      }),
    ),
  );
}
