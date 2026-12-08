import { editor } from "./editor";
import { insertFootnote } from "./notes";
import { openCharPicker } from "./chars";
import { openStyleDesign } from "./design";
import { call } from "./api";
import { emit, mutate, on, S } from "./state";
import { h, toast } from "./ui";
import { icon } from "./icons";
import { tip } from "./help";

/** The toolbar of the text editor: the paragraph's style on top, and the
 * tools in groups. A narrow panel shows one group at a time under tabs; a
 * wide one (writing mode, or a wide panel) lays all of them out in a row,
 * each with its name under it. */

type GroupId = "home" | "insert" | "hebrew" | "par" | "view";
const GROUPS: [GroupId, string][] = [
  ["home", "בית"],
  ["insert", "הוספה"],
  ["hebrew", "עברית"],
  ["par", "פסקה"],
  ["view", "תצוגה"],
];

/** Toolbar buttons act on the caret, so a click must not move the focus. */
const keep = (e: Event) => e.preventDefault();

function load(key: string, def: string): string {
  try {
    return localStorage.getItem(key) ?? def;
  } catch {
    return def;
  }
}
function store(key: string, v: string) {
  try {
    localStorage.setItem(key, v);
  } catch {
    /* a convenience only */
  }
}

interface BtnOpts {
  icon?: string;
  /** A letter or two set in the book's typeface, in place of an icon. */
  glyph?: string;
  glyphClass?: string;
  label?: string;
  title: string;
  onClick: (e: MouseEvent) => void;
  /** Changes the book: off while it is open to read only. */
  edit?: boolean;
  id?: string;
}

/** A square button with an icon only. */
function sq(o: BtnOpts): HTMLButtonElement {
  return h(
    "button",
    { class: "eb-btn", title: o.title, "aria-label": o.label ?? o.title, id: o.id, dataset: o.edit === false ? {} : { edit: "1" }, onmousedown: keep, onclick: o.onClick },
    o.icon ? icon(o.icon, 18) : h("span", { class: "eb-glyph " + (o.glyphClass ?? ""), text: o.glyph ?? "" }),
  );
}

/** A button with an icon over a short name. */
function tile(o: BtnOpts): HTMLButtonElement {
  return h(
    "button",
    { class: "eb-tile", title: o.title, id: o.id, dataset: o.edit === false ? {} : { edit: "1" }, onmousedown: keep, onclick: o.onClick },
    h("span", { class: "eb-tile-ic" }, o.icon ? icon(o.icon, 20) : h("span", { class: "eb-glyph " + (o.glyphClass ?? ""), text: o.glyph ?? "" })),
    h("span", { class: "eb-tile-lbl", text: o.label ?? "" }),
  );
}

// ----- Hebrew text tools

const LETTER = /[א-ת]/;
const MARK = /[֑-ׇ]/;
/** Points: vowels, dagesh, shin and sin dots, rafe, qamats qatan. */
const NIQQUD = /[ְ-ׇּֿׁׂׅׄ]/g;
/** Cantillation marks, with the meteg that goes with them. */
const TAAMIM = /[֑-ֽ֯]/g;

/** ' and " in Hebrew words to geresh and gershayim (ר' → ר׳, רמב"ם → רמב״ם).
 * A pair of single quotes around words is a quotation and stays as it is. */
export function fixGeresh(s: string): string {
  const cs = Array.from(s);
  const isLetter = (c?: string) => !!c && LETTER.test(c);
  const prevLetter = (i: number) => {
    let j = i - 1;
    while (j >= 0 && MARK.test(cs[j])) j--;
    return isLetter(cs[j]);
  };
  let open = false;
  for (let i = 0; i < cs.length; i++) {
    const c = cs[i];
    if (c === '"' || c === "“" || c === "”") {
      if (prevLetter(i) && isLetter(cs[i + 1])) cs[i] = "״";
    } else if (c === "'" || c === "‘" || c === "’") {
      if (!prevLetter(i)) {
        // An opening quote before a word.
        if (isLetter(cs[i + 1])) open = true;
      } else if (open) open = false;
      else cs[i] = "׳";
    }
  }
  return cs.join("");
}

// ----- the bar

let bar: HTMLElement;
let styleBtn: HTMLButtonElement;
let styleName: HTMLElement;
let zoomLbl: HTMLElement;
let wholePart = false;
let zoom = Number(load("ed-zoom", "1")) || 1;

function applyZoom() {
  document.documentElement.style.setProperty("--ed-zoom", String(zoom));
  if (zoomLbl) zoomLbl.textContent = `${Math.round(zoom * 100)}%`;
}
function zoomBy(d: number) {
  zoom = Math.min(2, Math.max(0.7, Math.round((zoom + d) * 10) / 10));
  store("ed-zoom", String(zoom));
  applyZoom();
}

function setGroup(g: GroupId) {
  store("ed-group", g);
  bar.querySelectorAll<HTMLElement>(".eb-tab").forEach((t) => {
    const on = t.dataset.g === g;
    t.classList.toggle("on", on);
    t.setAttribute("aria-selected", String(on));
  });
  bar.querySelectorAll<HTMLElement>(".eb-group").forEach((p) => p.classList.toggle("on", p.dataset.g === g));
}

function group(g: GroupId, name: string, ...kids: (HTMLElement | null)[]): HTMLElement {
  return h("div", { class: "eb-group", role: "tabpanel", dataset: { g } }, h("div", { class: "eb-items" }, ...kids), h("div", { class: "eb-cap", text: name }));
}

const div = () => h("span", { class: "eb-div" });

export function mountEdBar(): HTMLElement {
  styleName = h("span", { class: "eb-style-name", text: "סגנון הפסקה" });
  styleBtn = h(
    "button",
    {
      class: "eb-style",
      title: "סגנון הפסקה שבה הסמן (Ctrl+0 עד Ctrl+4 לסגנונות הקבועים)",
      dataset: { edit: "1" },
      onmousedown: keep,
      onclick: (e: MouseEvent) => {
        if (!editor.styleMenuForCurrent(e.currentTarget as HTMLElement)) toast("הצב את הסמן בפסקה שאת הסגנון שלה רוצים לשנות");
      },
    },
    h("span", { class: "eb-style-tag", text: "¶" }),
    styleName,
    icon("chevron", 16),
  );
  zoomLbl = h("span", { class: "eb-zoom-lbl" });

  const tabs = h(
    "div",
    { class: "eb-tabs", role: "tablist" },
    ...GROUPS.map(([g, name]) => h("button", { class: "eb-tab", role: "tab", dataset: { g }, text: name, onmousedown: keep, onclick: () => setGroup(g) })),
  );

  const hebrew = (fn: (s: string) => string, label: string) => () => void editor.transformText(fn, wholePart, label);
  const scope = h(
    "div",
    { class: "seg small eb-scope", role: "group", "aria-label": "על מה לפעול" },
    h("button", { text: "פסקה", class: "on", onmousedown: keep, onclick: (e: MouseEvent) => setScope(false, e) }),
    h("button", { text: "כל החלק", onmousedown: keep, onclick: (e: MouseEvent) => setScope(true, e) }),
  );
  function setScope(whole: boolean, e: MouseEvent) {
    wholePart = whole;
    scope.querySelectorAll("button").forEach((b) => b.classList.toggle("on", b === e.currentTarget));
  }

  const groups = h(
    "div",
    { class: "eb-groups" },
    group(
      "home",
      "בית",
      sq({ glyph: "מ", glyphClass: "g-bold", label: "מודגש", title: "מודגש (Ctrl+B)", id: "eb-bold", onClick: () => editor.format("bold") }),
      sq({ glyph: "נ", glyphClass: "g-italic", label: "נטוי", title: "נטוי (Ctrl+I)", id: "eb-italic", onClick: () => editor.format("italic") }),
      sq({ glyph: "ק", glyphClass: "g-under", label: "קו תחתון", title: "קו תחתון (Ctrl+U)", id: "eb-underline", onClick: () => editor.format("underline") }),
      sq({ glyph: "מקור", glyphClass: "g-source", label: "מקור", title: "סגנון תו ״מקור״ לטקסט המסומן", onClick: () => editor.format("source") }),
      div(),
      sq({ icon: "eraser", label: "ניקוי עיצוב", title: "ניקוי עיצוב: מהטקסט המסומן, או מכל הפסקה", onClick: () => void editor.clearFormat() }),
      sq({ icon: "search", label: "חיפוש והחלפה", title: "חיפוש והחלפה (Ctrl+H)", edit: false, onClick: () => emit("find") }),
    ),
    group(
      "insert",
      "הוספה",
      tile({ icon: "footnote", label: "הערה", title: "הערת שוליים במקום הסמן (Ctrl+Alt+F)", onClick: () => void insertFootnote() }),
      tile({ icon: "footnote", label: "הערת מקור", title: "הערת מקור במקום הסמן: יוצאת ברצועה משלה מתחת להערות השוליים (Ctrl+Alt+G)", onClick: () => void insertFootnote(true) }),
      tile({ icon: "image", label: "תמונה", title: "תמונה (PNG או JPEG) אחרי הפסקה שבה הסמן", onClick: () => void editor.insertImage() }),
      tile({ icon: "table", label: "טבלה", title: "טבלה חדשה אחרי הפסקה שבה הסמן", onClick: () => void editor.insertTable() }),
      tile({ glyph: "אֹ", glyphClass: "g-char", label: "תו מיוחד", title: "ניקוד, טעמים ופיסוק עברי", onClick: () => openCharPicker() }),
      tile({ icon: "linebreak", label: "שבירת שורה", title: "שורה חדשה בתוך אותה פסקה (Shift+Enter)", onClick: () => editor.lineBreak() }),
      tile({ icon: "divider", label: "חוצץ", title: "חוצץ בין מדור למדור: שם המדור בעמוד לבד", onClick: () => void editor.insertDivider() }),
      tile({ icon: "doc-in", label: "מ-Word", title: "תוכן מקובץ Word אחרי הפסקה שבה הסמן, עם הכותרות וההערות", onClick: () => void editor.insertWord() }),
    ),
    group(
      "hebrew",
      "עברית",
      tile({ glyph: "בָּ", glyphClass: "g-heb", label: "הסר ניקוד", title: "מסיר את הניקוד ומשאיר את הטעמים", onClick: hebrew((s) => s.replace(NIQQUD, ""), "הסרת ניקוד") }),
      tile({ glyph: "ב֑", glyphClass: "g-heb", label: "הסר טעמים", title: "מסיר את הטעמים ומשאיר את הניקוד", onClick: hebrew((s) => s.replace(TAAMIM, ""), "הסרת טעמים") }),
      tile({ glyph: "״", glyphClass: "g-heb", label: "גרש וגרשיים", title: "מחליף ' ו-\" במילים עבריות בגרש ובגרשיים", onClick: hebrew(fixGeresh, "תיקון גרשיים") }),
      h(
        "div",
        { class: "eb-scope-wrap" },
        scope,
        tip("״פסקה״ פועל על הטקסט המסומן, על הפסקאות שנבחרו, או על הפסקה שבה הסמן. ״כל החלק״ פועל על כל הטקסט של החלק הפתוח. הערות השוליים לא משתנות, ואפשר לבטל בלחיצה אחת."),
      ),
    ),
    group(
      "par",
      "פסקה",
      tile({ icon: "numbered", label: "מספור", title: "מספר את הפסקה, או את הפסקאות שנבחרו", id: "eb-num", onClick: () => void editor.toggleNumbering() }),
      tile({ icon: "tighten", label: "−שורה", title: "הורד שורה: צמצום קל של הריווח בפסקה הזאת בלבד", onClick: () => void fitPar(-1) }),
      tile({ icon: "loosen", label: "+שורה", title: "הוסף שורה: ריווח קל של הפסקה הזאת בלבד", onClick: () => void fitPar(1) }),
      tile({ icon: "reset", label: "ריווח רגיל", title: "החזר את הפסקה לריווח הרגיל", onClick: () => void resetPar() }),
      tile({
        icon: "gear",
        label: "עיצוב סגנון",
        title: "עיצוב הסגנון של הפסקה שבה הסמן",
        edit: false,
        onClick: () => {
          const s = editor.currentStyle();
          if (!s) return void toast("הצב את הסמן בפסקה שאת הסגנון שלה רוצים לעצב");
          openStyleDesign(s.id);
        },
      }),
    ),
    group(
      "view",
      "תצוגה",
      h(
        "div",
        { class: "eb-zoom", role: "group", "aria-label": "גודל הטקסט בעורך" },
        sq({ icon: "minus", label: "הקטן טקסט", title: "הקטן את הטקסט בעורך (לא משנה את הספר)", edit: false, onClick: () => zoomBy(-0.1) }),
        zoomLbl,
        sq({ icon: "plus", label: "הגדל טקסט", title: "הגדל את הטקסט בעורך (לא משנה את הספר)", edit: false, onClick: () => zoomBy(0.1) }),
      ),
      tile({
        icon: "pen",
        label: "מצב כתיבה",
        title: "מעבר בין מצב כתיבה, מסך מלא לטקסט, לבין העמודים",
        id: "eb-writing",
        edit: false,
        onClick: () => (document.querySelector<HTMLButtonElement>(`[data-mode-btn="${S.mode === "writing" ? "normal" : "writing"}"]`) ?? null)?.click(),
      }),
    ),
  );

  bar = h("div", { class: "ed-bar", role: "toolbar", "aria-label": "כלי העורך" }, h("div", { class: "eb-in" }, h("div", { class: "eb-head" }, styleBtn), h("div", { class: "eb-body" }, tabs, groups)));
  const saved = load("ed-group", "home") as GroupId;
  setGroup(GROUPS.some(([g]) => g === saved) ? saved : "home");
  applyZoom();

  document.addEventListener("selectionchange", () => {
    const a = getSelection()?.anchorNode ?? null;
    if (a && editor.el.contains(a)) sync();
  });
  on("structure", sync);
  on("part", sync);
  return bar;
}

/** Shows the state of the caret: its paragraph's style, and which formats are on. */
function sync() {
  if (!bar) return;
  const ro = !!S.st?.readonly;
  bar.querySelectorAll<HTMLButtonElement>("[data-edit]").forEach((b) => (b.disabled = ro));
  const s = editor.currentStyle();
  styleName.textContent = s ? s.name : "סגנון הפסקה";
  styleBtn.classList.toggle("empty", !s);
  const inText = !!getSelection()?.anchorNode && editor.el.contains(getSelection()!.anchorNode);
  for (const [id, cmd] of [["eb-bold", "bold"], ["eb-italic", "italic"], ["eb-underline", "underline"]] as const) {
    let on = false;
    try {
      on = inText && document.queryCommandState(cmd);
    } catch {
      /* not in an editable place */
    }
    document.getElementById(id)?.classList.toggle("on", on);
  }
  document.getElementById("eb-num")?.classList.toggle("on", editor.currentNumbered());
  document.getElementById("eb-writing")?.classList.toggle("on", S.mode === "writing");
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

export function edBar(): HTMLElement {
  return bar;
}

/** Called when the mode changes, so the writing button shows where we are. */
export function syncEdBar() {
  sync();
}
