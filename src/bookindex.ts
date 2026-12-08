// The book's index (מפתח עניינים): marking entries from the editor, the list
// of entries in the index part, and its settings. The pages are found by the
// layout (src-tauri/src/bookindex.rs).
import { BookIndex, call, IndexEntry } from "./api";
import { mutate, on, S } from "./state";
import { confirmBox, h, modal, toast } from "./ui";
import { tip } from "./help";
import { buildSourcesIndex } from "./sources";

/** The book's index, as stored. */
export const IX = (): BookIndex => S.st?.index ?? { entries: [], title: "", letters: true, prefixes: true };

/** Turns the index of sources on (built from the text) or off. */
export async function setSourcesPart(on: boolean) {
  const p = S.st?.parts.find((x) => x.kind === "index" && x.auto && x.index_list === "sources");
  if (p) await mutate(call("update_part", { id: p.id, patch: { hidden: !on } }));
  else if (on) await buildSourcesIndex();
}

/** Letters that are not part of a word for the index: vowel points,
 * cantillation, footnote marks. */
const clean = (s: string) => s.replace(/[\u0591-\u05BD\u05BF-\u05C7\uE000\u2028]/g, "").replace(/\s+/g, " ").trim();

const byTerm = (a: IndexEntry, b: IndexEntry) => clean(a.term).localeCompare(clean(b.term), "he");

/** The box that adds the words marked in the editor to the index: the
 * entry's name, the entry it goes under, and whether every place in the
 * book with these words is listed or only this one. */
export function addToIndex(selected: string, parId: string | null) {
  if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
  const words = clean(selected);
  if (!words) return void toast("סמן קודם מילה או כמה מילים בטקסט");
  const m = modal("הוספה למפתח", { width: 420 });
  const term = h("input", { class: "field", dir: "rtl", value: words, "aria-label": "שם הערך" }) as HTMLInputElement;
  const mains = IX().entries.filter((e) => !e.parent && !e.list).sort(byTerm);
  const parent = h(
    "select",
    { class: "field", "aria-label": "תת-ערך של" },
    h("option", { value: "", text: "ערך ראשי" }),
    ...mains.map((e) => h("option", { value: e.id, text: e.term })),
  ) as HTMLSelectElement;
  const all = h("input", { type: "checkbox", checked: true }) as HTMLInputElement;
  const ok = async () => {
    const t = term.value.trim();
    if (!t) return void term.focus();
    m.close();
    await mutate(call("add_index_mark", { term: t, parent: parent.value || null, text: words, par: parId, all: all.checked }));
    await ensureIndexPart();
    toast(all.checked ? `״${words}״ נוסף למפתח בכל מקום בספר` : "המקום נוסף למפתח");
  };
  term.addEventListener("keydown", (e) => {
    if (e.key === "Enter") void ok();
  });
  m.body.append(
    h("label", { class: "lbl", text: "שם הערך במפתח" }, term),
    h("label", { class: "lbl", text: "מקומו" }, parent),
    h(
      "label",
      { class: "chk" },
      all,
      `כל המקומות בספר שכתוב בהם ״${words}״`,
      tip("מסומן: התוכנה מוצאת את המילים האלה בכל הספר, גם עם אותיות שימוש לפניהן (ו, ה, ב...), גם בהערות, ומוסיפה כל עמוד שהן בו. לא מסומן: נכנס רק המקום הזה."),
    ),
    h("div", { class: "row end" }, h("button", { class: "pill", text: "ביטול", onclick: () => m.close() }), h("button", { class: "pill primary", text: "הוסף", onclick: () => void ok() })),
  );
  setTimeout(() => term.select(), 0);
}

/** The first time an entry is added, the book gets an index part at its end. */
async function ensureIndexPart() {
  const parts = S.st?.parts ?? [];
  if (parts.some((p) => p.kind === "index" && p.auto && !p.index_list)) return;
  const id = await mutate(call<string>("add_part", { kind: "index", after: null }));
  await mutate(call("update_part", { id, patch: { auto: true, name: "מפתח עניינים" } }));
  toast("נוסף לספר חלק ״מפתח עניינים״ בסופו");
}

/** Turns the index part on or off from the design panel. */
export async function setIndexPart(on: boolean) {
  const p = S.st?.parts.find((x) => x.kind === "index" && x.auto && !x.index_list);
  if (p) await mutate(call("update_part", { id: p.id, patch: { hidden: !on } }));
  else if (on) await ensureIndexPart();
}

async function save(patch: Partial<BookIndex>) {
  await mutate(call("set_index", { index: { ...IX(), ...patch } }));
  redraw?.();
}

type Found = { id: string; pages: string; count: number };
let found: Map<string, Found> = new Map();
let lost = 0;
let redraw: (() => void) | null = null;

async function refreshFound() {
  try {
    const [list, l] = await call<[Found[], number]>("index_info");
    found = new Map(list.map((f) => [f.id, f]));
    lost = l;
  } catch {
    found = new Map();
  }
  redraw?.();
}
on("layout", () => {
  if (redraw) void refreshFound();
});

/** The index part in the editor: its settings, and every entry with where
 * it was found, its name, the words it is looked for by and the entries
 * under it. */
export function indexPartView(el: HTMLElement) {
  const ro = !!S.st?.readonly;
  let open = "";
  const draw = () => {
    if (!el.isConnected) {
      redraw = null;
      return;
    }
    const ix = IX();
    const mine = ix.entries.filter((e) => !e.list);
    const subsOf = (id: string) => mine.filter((e) => e.parent === id).sort(byTerm);
    const ids = new Set(mine.map((e) => e.id));
    const mains = mine.filter((e) => !e.parent || !ids.has(e.parent)).sort(byTerm);
    const setEntry = (id: string, patch: Partial<IndexEntry>) => save({ entries: IX().entries.map((e) => (e.id === id ? { ...e, ...patch } : e)) });
    const remove = async (e: IndexEntry) => {
      const subs = subsOf(e.id).length;
      if (subs && !(await confirmBox(`למחוק את ״${e.term}״ ואת ${subs} תת-הערכים שלו?`, "מחק", "ביטול", true))) return;
      await save({ entries: IX().entries.filter((x) => x.id !== e.id && x.parent !== e.id) });
    };
    const row = (e: IndexEntry, sub: boolean): HTMLElement[] => {
      const f = found.get(e.id);
      const name = h("input", { class: "field toc-text", dir: "rtl", value: e.term, "aria-label": "שם הערך", disabled: ro }) as HTMLInputElement;
      name.addEventListener("change", () => {
        const t = name.value.trim();
        if (t && t !== e.term) void setEntry(e.id, { term: t });
        else name.value = e.term;
      });
      const isOpen = open === e.id;
      const line = h(
        "div",
        { class: "toc-row toc-edit" + (f && !f.count ? " off" : ""), style: { paddingInlineStart: sub ? "20px" : "0" } },
        h("button", { class: "icon small", text: isOpen ? "▾" : "◂", title: "מילים ומקומות", "aria-expanded": String(isOpen), onclick: () => { open = isOpen ? "" : e.id; draw(); } }),
        name,
        h("span", { class: "muted small", text: !f ? "" : f.count ? `עמ׳ ${f.pages}` : "לא נמצא" }),
        ro ? null : h("button", { class: "link small", text: "מחק", onclick: () => void remove(e) }),
      );
      if (!isOpen) return [line];
      const forms = h("input", { class: "field", dir: "rtl", value: (e.forms ?? []).join(", "), placeholder: "למשל: שבת, שבתות", disabled: ro, "aria-label": "המילים שמחפשים" }) as HTMLInputElement;
      forms.addEventListener("change", () => void setEntry(e.id, { forms: forms.value.split(/[,،]/).map((x) => x.trim()).filter(Boolean) }));
      const places = (e.places ?? []).map((p, i) =>
        h(
          "div",
          { class: "row" },
          h("span", { class: "small", text: `״${p.text}״` }),
          ro ? null : h("button", { class: "link small", text: "הסר", onclick: () => void setEntry(e.id, { places: (e.places ?? []).filter((_, k) => k !== i) }) }),
        ),
      );
      const mainsElse = mains.filter((x) => x.id !== e.id && !subsOf(e.id).length);
      const under = h(
        "select",
        { class: "field", disabled: ro || !!subsOf(e.id).length, "aria-label": "מקומו" },
        h("option", { value: "", text: "ערך ראשי", selected: !e.parent }),
        ...mainsElse.map((x) => h("option", { value: x.id, text: `תת-ערך של ״${x.term}״`, selected: e.parent === x.id })),
      ) as HTMLSelectElement;
      under.addEventListener("change", () => void setEntry(e.id, { parent: under.value }));
      return [
        line,
        h(
          "div",
          { class: "index-more", style: { paddingInlineStart: sub ? "44px" : "24px" } },
          h("label", { class: "lbl" }, "מילים שמחפשים בכל הספר", tip("מפרידים בפסיק. כל מילה נמצאת גם עם אותיות שימוש לפניה, ובלי קשר לניקוד. אפשר גם צירוף של כמה מילים, למשל ״קריאת שמע״."), forms),
          places.length ? h("div", { class: "lbl", text: "מקומות שסומנו ביד" }) : null,
          ...places,
          h("label", { class: "lbl", text: "מקומו" }, under),
        ),
      ];
    };
    const title = h("input", { class: "field", dir: "rtl", value: ix.title, placeholder: "מפתח עניינים", disabled: ro, "aria-label": "כותרת המפתח" }) as HTMLInputElement;
    title.addEventListener("change", () => void save({ title: title.value.trim() }));
    const chk = (label: string, v: boolean, set: (v: boolean) => void, help?: string) => {
      const c = h("input", { type: "checkbox", checked: v, disabled: ro }) as HTMLInputElement;
      c.addEventListener("change", () => set(c.checked));
      return h("label", { class: "chk" }, c, label, help ? tip(help) : null);
    };
    const add = h("input", { class: "field", dir: "rtl", placeholder: "ערך חדש, למשל: שבת", disabled: ro, "aria-label": "ערך חדש" }) as HTMLInputElement;
    const addNow = async () => {
      const t = add.value.trim();
      if (!t) return;
      await mutate(call("add_index_mark", { term: t, parent: null, text: t, par: null, all: true }));
      add.value = "";
      draw();
    };
    add.addEventListener("keydown", (e) => {
      if (e.key === "Enter") void addNow();
    });
    el.replaceChildren(
      h(
        "div",
        { class: "gen-form" },
        h("h3", {}, "מפתח עניינים", tip("המפתח נבנה אוטומטית בכל עימוד, עם מספרי העמודים שבהם נמצא כל ערך. מוסיפים ערך מכאן, או מסמנים מילים בטקסט ובוחרים ״הוסף למפתח״ בלחיצה ימנית. ערך שלא נמצא בספר לא מודפס.")),
        h("label", { class: "lbl", text: "כותרת" }, title),
        chk("אות גדולה בראש כל קבוצה (א, ב, ג...)", ix.letters, (v) => void save({ letters: v })),
        chk("למצוא מילה גם עם אותיות שימוש לפניה", ix.prefixes, (v) => void save({ prefixes: v }), "למשל ״שבת״ נמצאת גם ב״ובשבת״ וב״השבת״. כדאי לכבות אם מילה קצרה נמצאת במקומות שאינם שלה."),
        lost ? h("p", { class: "muted small", text: `${lost} מקומות שסומנו ביד כבר לא נמצאים בספר (הפסקה שלהם נמחקה).` }) : null,
        ro ? null : h("div", { class: "row" }, add, h("button", { class: "pill", text: "הוסף", onclick: () => void addNow() })),
        ...mains.flatMap((e) => [...row(e, false), ...subsOf(e.id).flatMap((s) => row(s, true))]),
        !mains.length ? h("p", { class: "muted", text: "עדיין אין ערכים במפתח." }) : null,
      ),
    );
  };
  redraw = draw;
  draw();
  void refreshFound();
}
