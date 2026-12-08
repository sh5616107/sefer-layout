// The book's index (מפתח עניינים): marking entries from the editor, the list
// of entries in the index part, and its settings. The pages are found by the
// layout (src-tauri/src/bookindex.rs).
import { BookIndex, call, IndexEntry } from "./api";
import { goTo, mutate, on, S } from "./state";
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

/** The order of the index: by the first letters, brackets and marks aside. */
const sortKey = (t: string) => clean(t).replace(/^[^\p{L}\p{N}]+/u, "");
const byTerm = (a: IndexEntry, b: IndexEntry) => sortKey(a.term).localeCompare(sortKey(b.term), "he");

/** The box that adds the words marked in the editor to the index: the
 * entry's name, the entry it goes under, and whether every place in the
 * book with these words is listed or only this one. */
export function addToIndex(selected: string, parId: string | null) {
  if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
  const words = clean(selected);
  if (!words) return void toast("סמן קודם מילה או כמה מילים בטקסט");
  const m = modal("הוספה למפתח", { width: 420 });
  // The names already in the index are offered as it is typed, so a word
  // goes to the entry it belongs to.
  const names = h("datalist", { id: "ix-names" }, ...IX().entries.filter((e) => !e.list).map((e) => h("option", { value: e.term })));
  const term = h("input", { class: "field", dir: "rtl", value: words, list: "ix-names", "aria-label": "שם הערך" }) as HTMLInputElement;
  const mains = IX().entries.filter((e) => !e.parent && !e.list).sort(byTerm);
  const parent = h(
    "select",
    { class: "field", "aria-label": "תת-ערך של" },
    h("option", { value: "", text: "ערך ראשי" }),
    ...mains.map((e) => h("option", { value: e.id, text: `תת-ערך של ״${e.term}״`, selected: e.id === lastParent })),
  ) as HTMLSelectElement;
  const all = h("input", { type: "checkbox", checked: lastAll }) as HTMLInputElement;
  const ok = async () => {
    const t = term.value.trim();
    if (!t) return void term.focus();
    m.close();
    lastParent = parent.value;
    lastAll = all.checked;
    await mutate(call("add_index_mark", { term: t, parent: parent.value || null, text: words, par: parId, all: all.checked }));
    await ensureIndexPart();
    toast(all.checked ? `״${words}״ נוסף למפתח בכל מקום בספר` : "המקום נוסף למפתח");
  };
  term.addEventListener("keydown", (e) => {
    if (e.key === "Enter") void ok();
  });
  m.body.append(
    names,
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

/** The choices of the last mark, offered again for the next. */
let lastParent = "";
let lastAll = true;

/** Adds the words selected in the text or in a footnote to the index
 * (Ctrl+Alt+I). */
export function indexSelection() {
  const sel = getSelection();
  const text = sel?.toString() ?? "";
  const node = sel?.anchorNode;
  const el = node instanceof HTMLElement ? node : node?.parentElement;
  const par = el?.closest<HTMLElement>(".blk")?.dataset.id ?? el?.closest<HTMLElement>(".fn-text")?.dataset.note ?? null;
  if (!text.trim() || !par) return void toast("סמן קודם מילה או כמה מילים בטקסט או בהערה");
  addToIndex(text, par);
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

type Found = { id: string; pages: string; count: number; first: number | null };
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

/** What the list of entries shows: all of them, or only those not found. */
let filter = "";
let onlyMissing = false;
let open = "";

/** The index part in the editor: a field that finds an entry or adds one,
 * every entry on one line with the pages it was found on (a click on them
 * turns to the first), and under a line it opens, its name, the words it is
 * looked for by, the places marked by hand and the entry it is under. */
export function indexPartView(el: HTMLElement) {
  const ro = !!S.st?.readonly;
  const draw = () => {
    if (!el.isConnected) {
      redraw = null;
      return;
    }
    const focused = document.activeElement?.classList.contains("ix-find");
    const ix = IX();
    const mine = ix.entries.filter((e) => !e.list);
    const subsOf = (id: string) => mine.filter((e) => e.parent === id).sort(byTerm);
    const ids = new Set(mine.map((e) => e.id));
    const mains = mine.filter((e) => !e.parent || !ids.has(e.parent)).sort(byTerm);
    const missing = mine.filter((e) => found.get(e.id)?.count === 0).length;
    const q = clean(filter);
    const shows = (e: IndexEntry) => (!q || clean(e.term).includes(q) || (e.forms ?? []).some((f) => clean(f).includes(q))) && (!onlyMissing || found.get(e.id)?.count === 0);
    const setEntry = (id: string, patch: Partial<IndexEntry>) => save({ entries: IX().entries.map((e) => (e.id === id ? { ...e, ...patch } : e)) });
    const remove = async (e: IndexEntry) => {
      const subs = subsOf(e.id).length;
      const ask = subs ? `למחוק את ״${e.term}״ ואת ${subs} תת-הערכים שלו?` : `למחוק את ״${e.term}״ מהמפתח?`;
      if (!(await confirmBox(ask, "מחק", "ביטול", true))) return;
      if (open === e.id) open = "";
      await save({ entries: IX().entries.filter((x) => x.id !== e.id && x.parent !== e.id) });
    };
    const pages = (e: IndexEntry) => {
      const f = found.get(e.id);
      if (!f) return h("span", { class: "ix-pages muted", text: "…" });
      if (!f.count) return h("span", { class: "ix-pages none", text: "לא נמצא" });
      return h("button", {
        class: "ix-pages",
        text: f.pages,
        title: "מעבר לעמוד הראשון",
        onclick: (ev: MouseEvent) => {
          ev.stopPropagation();
          if (f.first !== null) goTo(f.first);
        },
      });
    };
    const editCard = (e: IndexEntry) => {
      const name = h("input", { class: "field", dir: "rtl", value: e.term, disabled: ro, "aria-label": "שם הערך" }) as HTMLInputElement;
      name.addEventListener("change", () => {
        const t = name.value.trim();
        if (t && t !== e.term) void setEntry(e.id, { term: t });
        else name.value = e.term;
      });
      const forms = h("input", { class: "field", dir: "rtl", value: (e.forms ?? []).join(", "), placeholder: "למשל: שבת, שבתות", disabled: ro, "aria-label": "המילים שמחפשים" }) as HTMLInputElement;
      forms.addEventListener("change", () => void setEntry(e.id, { forms: forms.value.split(/[,،]/).map((x) => x.trim()).filter(Boolean) }));
      const places = (e.places ?? []).map((p, i) =>
        h(
          "span",
          { class: "ix-chip" },
          `״${p.text.length > 40 ? p.text.slice(0, 40) + "…" : p.text}״`,
          ro ? null : h("button", { class: "ix-x", text: "×", title: "הסר את המקום", "aria-label": "הסר את המקום", onclick: () => void setEntry(e.id, { places: (e.places ?? []).filter((_, k) => k !== i) }) }),
        ),
      );
      const others = mains.filter((x) => x.id !== e.id);
      const under = h(
        "select",
        { class: "field", disabled: ro || !!subsOf(e.id).length, "aria-label": "מקומו" },
        h("option", { value: "", text: "ערך ראשי", selected: !e.parent }),
        ...others.map((x) => h("option", { value: x.id, text: `תת-ערך של ״${x.term}״`, selected: e.parent === x.id })),
      ) as HTMLSelectElement;
      under.addEventListener("change", () => void setEntry(e.id, { parent: under.value }));
      return h(
        "div",
        { class: "ix-card" },
        h("label", { class: "lbl", text: "שם הערך במפתח" }, name),
        h("label", { class: "lbl" }, "מילים שמחפשים בכל הספר", tip("מפרידים בפסיק. כל מילה נמצאת גם עם אותיות שימוש לפניה, ובלי קשר לניקוד. אפשר גם צירוף של כמה מילים, למשל ״קריאת שמע״."), forms),
        places.length ? h("div", { class: "lbl", text: "מקומות שסומנו ביד" }) : null,
        places.length ? h("div", { class: "ix-chips" }, ...places) : null,
        h("label", { class: "lbl", text: "מקומו" }, under),
        ro ? null : h("div", { class: "row end" }, h("button", { class: "pill small danger", text: "מחק את הערך", onclick: () => void remove(e) })),
      );
    };
    const row = (e: IndexEntry, sub: boolean): HTMLElement[] => {
      const isOpen = open === e.id;
      const line = h(
        "div",
        {
          class: "ix-row" + (sub ? " sub" : "") + (isOpen ? " open" : ""),
          role: "button",
          tabindex: "0",
          "aria-expanded": String(isOpen),
          title: e.term,
          onclick: () => {
            open = isOpen ? "" : e.id;
            draw();
          },
          onkeydown: (ev: KeyboardEvent) => {
            if (ev.key === "Enter" || ev.key === " ") {
              ev.preventDefault();
              open = isOpen ? "" : e.id;
              draw();
            }
          },
        },
        h("span", { class: "ix-term", text: e.term }),
        pages(e),
      );
      return isOpen ? [line, editCard(e)] : [line];
    };
    // Finds as it is typed; Enter adds the words as a new entry when none is
    // named so.
    const find = h("input", { class: "field ix-find", dir: "rtl", value: filter, placeholder: ro ? "חיפוש ערך" : "חיפוש או ערך חדש (Enter מוסיף)", "aria-label": "חיפוש או ערך חדש" }) as HTMLInputElement;
    const addNow = async () => {
      const t = find.value.trim();
      if (!t || ro) return;
      if (mine.some((e) => clean(e.term) === clean(t))) return void toast(`״${t}״ כבר במפתח`);
      await mutate(call("add_index_mark", { term: t, parent: null, text: t, par: null, all: true }));
      filter = "";
      draw();
      toast(`״${t}״ נוסף למפתח`);
    };
    find.addEventListener("input", () => {
      filter = find.value;
      draw();
    });
    find.addEventListener("keydown", (e) => {
      if (e.key === "Enter") void addNow();
      if (e.key === "Escape" && filter) {
        filter = "";
        draw();
      }
    });
    const shown = mains.flatMap((e) => {
      const subs = subsOf(e.id).filter(shows);
      if (!shows(e) && !subs.length) return [];
      return [...row(e, false), ...subs.flatMap((s) => row(s, true))];
    });
    const title = h("input", { class: "field", dir: "rtl", value: ix.title, placeholder: "מפתח עניינים", disabled: ro, "aria-label": "כותרת המפתח" }) as HTMLInputElement;
    title.addEventListener("change", () => void save({ title: title.value.trim() }));
    const chk = (label: string, v: boolean, set: (v: boolean) => void, help?: string) => {
      const c = h("input", { type: "checkbox", checked: v, disabled: ro }) as HTMLInputElement;
      c.addEventListener("change", () => set(c.checked));
      return h("label", { class: "chk" }, c, h("span", {}, label, help ? tip(help) : null));
    };
    const settings = h(
      "details",
      { class: "group ix-settings", open: settingsOpen },
      h("summary", { text: "הגדרות המפתח" }),
      h("label", { class: "lbl", text: "כותרת" }, title),
      chk("אות גדולה בראש כל קבוצה (א, ב, ג...)", ix.letters, (v) => void save({ letters: v })),
      chk("למצוא מילה גם עם אותיות שימוש לפניה", ix.prefixes, (v) => void save({ prefixes: v }), "למשל ״שבת״ נמצאת גם ב״ובשבת״ וב״השבת״. כדאי לכבות אם מילה קצרה נמצאת במקומות שאינם שלה."),
    ) as HTMLDetailsElement;
    settings.addEventListener("toggle", () => (settingsOpen = settings.open));
    el.replaceChildren(
      h(
        "div",
        { class: "gen-form ix" },
        h("h3", {}, "מפתח עניינים", tip("המפתח נבנה בכל עימוד, עם מספרי העמודים שבהם נמצא כל ערך. מוסיפים ערך מכאן, או מסמנים מילים בטקסט או בהערה ולוחצים Ctrl+Alt+I (או ״הוסף למפתח״ בלחיצה ימנית). ערך שלא נמצא בספר לא מודפס.")),
        h(
          "div",
          { class: "ix-stats muted small" },
          `${mine.length.toLocaleString("he-IL")} ערכים`,
          missing
            ? h("button", { class: "link small" + (onlyMissing ? " on" : ""), text: onlyMissing ? "הצג הכול" : `${missing} לא נמצאו בספר`, onclick: () => { onlyMissing = !onlyMissing; draw(); } })
            : null,
          lost ? h("span", { title: "הפסקה שלהם נמחקה", text: `${lost} מקומות שסומנו ביד אבדו` }) : null,
        ),
        h("div", { class: "row" }, find, ro ? null : h("button", { class: "pill", text: "הוסף", onclick: () => void addNow() })),
        h("div", { class: "ix-list" }, ...shown),
        !mains.length ? h("p", { class: "muted", text: "עדיין אין ערכים. כתוב ערך בשדה למעלה, או סמן מילים בטקסט ולחץ Ctrl+Alt+I." }) : null,
        mains.length && !shown.length ? h("p", { class: "muted small", text: "אין ערך כזה. Enter מוסיף אותו." }) : null,
        settings,
      ),
    );
    if (focused) {
      const f = el.querySelector<HTMLInputElement>(".ix-find");
      f?.focus();
      f?.setSelectionRange(f.value.length, f.value.length);
    }
  };
  redraw = draw;
  draw();
  void refreshFound();
}
let settingsOpen = false;
