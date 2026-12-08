// Sources quoted in the book (מראי מקומות): the index of sources, and the
// check of every source and quote against the books of Otzaria, through the
// Otzaria plugin (plugins/otzaria-sources). See src-tauri/src/sources.rs.
import { listen } from "@tauri-apps/api/event";
import { call } from "./api";
import { editor } from "./editor";
import { notes } from "./notes";
import { reloadEditor, selectPart, setTab } from "./parts";
import { goTo, mutate, S } from "./state";
import { h, modal, toast } from "./ui";
import { tip } from "./help";

export interface SourceRef {
  id: string; par: string; part: string; note: boolean; text: string; kind: string; book: string;
  nums: number[]; amud: number; quote: string; free?: string; manual?: number;
}
export interface Checked extends SourceRef { status: "match" | "differ" | "found" | "missing" | "waiting"; reference: string; source_text: string; score: number }

/** Builds the index of sources again from the references in the text. */
export async function buildSourcesIndex() {
  try {
    const n = await mutate(call<number>("build_sources_index"));
    toast(`מפתח המקורות נבנה מ-${n.toLocaleString("he-IL")} מראי מקומות`);
  } catch (e) {
    toast((e as Error).message, { error: true });
  }
}

/** The book of the last source added by hand, offered for the next. */
let lastBook = "";

/** Adds the reference selected in the text or in a footnote to the index of
 * sources by hand: the book and the place it refers to, as read from the
 * words when they can be, for the user to correct. */
export async function addSource(selected: string, parId: string | null) {
  if (S.st?.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
  const words = selected.replace(/\s+/g, " ").trim();
  if (!words || !parId) return void toast("סמן קודם את מראה המקום בטקסט או בהערה");
  let guessed: [string, string, string[]];
  try {
    guessed = await call<[string, string, string[]]>("guess_source", { text: words });
  } catch (e) {
    return void toast((e as Error).message, { error: true });
  }
  const [gBook, gPlace, books] = guessed;
  const m = modal("הוספה למפתח המקורות", { width: 440 });
  const list = h("datalist", { id: "src-books" }, ...books.map((b) => h("option", { value: b })));
  const book = h("input", { class: "field", dir: "rtl", value: gBook || lastBook, list: "src-books", placeholder: "למשל: ברכות, אגרות משה", "aria-label": "הספר" }) as HTMLInputElement;
  const place = h("input", { class: "field", dir: "rtl", value: gPlace, placeholder: "למשל: לה ע״א, או״ח ח״א סי׳ ה", "aria-label": "המקום בספר" }) as HTMLInputElement;
  const ok = async () => {
    const b = book.value.trim();
    if (!b) return void book.focus();
    m.close();
    lastBook = b;
    try {
      await mutate(call("add_source", { par: parId, text: words, book: b, place: place.value.trim() }));
      toast(`״${b} ${place.value.trim()}״ נוסף למפתח המקורות`);
    } catch (e) {
      toast((e as Error).message, { error: true });
    }
  };
  for (const f of [book, place])
    f.addEventListener("keydown", (e) => {
      if (e.key === "Enter") void ok();
    });
  m.body.append(
    list,
    h("p", { class: "muted small" }, h("span", { text: `״${words}״` }), gBook ? h("span", { class: "find-tag", text: "זוהה" }) : null),
    h("label", { class: "lbl", text: "הספר" }, book),
    h("label", { class: "lbl" }, h("span", {}, "המקום בספר", tip("כתוב את המקום כמו שתרצה שיודפס במפתח. בספר שהתוכנה מכירה (תנ״ך, משנה, גמרא, רמב״ם, שולחן ערוך) המקום מסודר לפי המספרים, ואפשר גם לבדוק אותו מול אוצריא.")), place),
    h("div", { class: "row end" }, h("button", { class: "pill", text: "ביטול", onclick: () => m.close() }), h("button", { class: "pill primary", text: "הוסף", onclick: () => void ok() })),
  );
  setTimeout(() => (gBook ? place : book).select(), 0);
}

let box: { close: () => void; body: HTMLElement } | null = null;
let listening = false;

/** Sends the book's sources to Otzaria to be checked, and shows the results
 * as they come back. */
export async function checkSources() {
  let n = 0;
  try {
    n = await call<number>("check_sources");
  } catch (e) {
    return void toast((e as Error).message, { error: true });
  }
  if (!listening) {
    listening = true;
    await listen<boolean>("sources-checked", () => void drawResults());
  }
  box?.close();
  const m = modal("בדיקת מקורות מול אוצריא", { width: 760, onClose: () => (box = null) });
  box = m;
  m.body.append(h("p", { class: "muted", text: `${n.toLocaleString("he-IL")} מראי מקומות נשלחו לאוצריא. התוצאות יופיעו כאן.` }));
  await drawResults();
}

const LABEL: Record<Checked["status"], string> = {
  differ: "הציטוט שונה מהמקור",
  missing: "המקור לא נמצא באוצריא",
  match: "הציטוט תואם",
  found: "המקור נמצא (אין ציטוט להשוות)",
  waiting: "ממתין לאוצריא",
};
const ORDER: Checked["status"][] = ["differ", "missing", "waiting", "match", "found"];

/** The last check's counts, for the index of sources part. */
let lastCounts: Partial<Record<Checked["status"], number>> | null = null;

async function jump(c: Checked) {
  const pg = await call<number | null>("locate", { parId: c.par });
  if (pg !== null) goTo(pg);
  if (S.part !== c.part) selectPart(c.part, false);
  setTab("text");
  await reloadEditor();
  if (c.note) {
    if (notes.partId !== c.part) await notes.load(c.part);
    notes.placeCaret(c.par, 0);
  } else await editor.focusPar(c.par);
}

// The words of a quote and of its source as compared (as in sources.rs):
// without vowel points, quotes and final letters, a name of God in any of
// its ways of writing as one, and ו and י left out.
const POINTS = /[֑-ֽֿ-ׇ]/g;
const FINALS: Record<string, string> = { "ך": "כ", "ם": "מ", "ן": "נ", "ף": "פ", "ץ": "צ" };
function key(w: string): string {
  const n = w.replace(POINTS, "").replace(/["'׳״]/g, "").replace(/[ךםןףץ]/g, (c) => FINALS[c]);
  if (["יהוה", "יקוק", "ידוד", "ה", "יי", "השמ"].includes(n)) return "@";
  const e = n.startsWith("אלק") ? "אלה" + n.slice(3) : n;
  return e.replace(/[וי]/g, "") || e;
}
const split = (t: string) => t.replace(/<[^>]*>/g, " ").split(/[\s־,.:;!?()[\]{}״"]+/).filter((w) => /[\p{L}\p{N}]/u.test(w));

/** The quote with the words missing from the source marked, and the part of
 * the source closest to it with the words that are not in the quote marked. */
function compare(quote: string, source: string): [HTMLElement, HTMLElement] {
  const qw = split(quote);
  const sw = split(source);
  const qk = qw.map(key);
  const sk = sw.map(key);
  const n = Math.max(1, qw.length);
  // The window of the source with most of the quote's words.
  let best = 0;
  let bestAt = 0;
  const qset = new Set(qk);
  for (let i = 0; i < Math.max(1, sk.length - n + 1); i++) {
    let c = 0;
    for (let k = i; k < Math.min(sk.length, i + n); k++) if (qset.has(sk[k])) c++;
    if (c > best) {
      best = c;
      bestAt = i;
    }
  }
  const from = Math.max(0, bestAt - 4);
  const to = Math.min(sw.length, bestAt + n + 4);
  const win = new Set(sk.slice(bestAt, bestAt + n));
  const wset = new Set(sk.slice(from, to));
  const words = (ws: string[], ks: string[], miss: (k: string) => boolean) => ws.flatMap((w, i) => [miss(ks[i]) ? h("mark", { class: "src-diff", text: w }) : document.createTextNode(w), document.createTextNode(" ")]);
  const q = h("div", { class: "src-q" }, h("span", { class: "src-tag", text: "בספר" }), h("span", {}, ...words(qw, qk, (k) => !wset.has(k))));
  const s = h(
    "div",
    { class: "src-q" },
    h("span", { class: "src-tag", text: "במקור" }),
    h("span", {}, from > 0 ? "… " : "", ...words(sw.slice(from, to), sk.slice(from, to), (k) => win.has(k) && !qset.has(k)), to < sw.length ? "…" : ""),
  );
  return [q, s];
}

/** The start of a source's text, when there is no quote to compare it with. */
function excerpt(source: string): HTMLElement | null {
  const ws = split(source);
  if (!ws.length) return null;
  return h("div", { class: "src-q", title: source.slice(0, 2000) }, h("span", { class: "src-tag", text: "במקור" }), h("span", { text: ws.slice(0, 40).join(" ") + (ws.length > 40 ? " …" : "") }));
}

async function drawResults() {
  if (!box) return;
  const [list, done] = await call<[Checked[], boolean]>("sources_results");
  const waiting = list.filter((c) => c.status === "waiting").length;
  const counts: Partial<Record<Checked["status"], number>> = {};
  for (const c of list) counts[c.status] = (counts[c.status] ?? 0) + 1;
  if (done) lastCounts = counts;
  const pct = list.length ? Math.round((100 * (list.length - waiting)) / list.length) : 0;
  const head = h(
    "div",
    { class: "src-head" },
    h(
      "div",
      { class: "row between" },
      h(
        "span",
        { class: "muted" },
        waiting === list.length
          ? "ממתין לאוצריא… אם היא לא נפתחה, פתח בה את התוסף ״מקורות לכתר״."
          : done
          ? `הבדיקה הסתיימה: ${list.length.toLocaleString("he-IL")} מראי מקומות.`
          : `נבדקו ${(list.length - waiting).toLocaleString("he-IL")} מתוך ${list.length.toLocaleString("he-IL")}…`,
      ),
      tip("הבדיקה נעשית באוצריא, על הספרים שבמחשב שלך. ציטוט נחשב תואם גם בלי ניקוד, בכתיב מלא או חסר ובכל כתיבה של שמות הקודש, וגם כשחסרות בו מילים במקום ״וגו׳״ או ״...״. מילים מסומנות: בציטוט, מה שאין במקור; במקור, מה שאין בציטוט."),
    ),
    done ? null : h("div", { class: "src-bar" }, h("div", { style: { width: `${pct}%` } })),
    h(
      "div",
      { class: "src-counts" },
      ...ORDER.filter((st) => counts[st]).map((st) => h("span", { class: `src-count ${st}`, text: `${counts[st]!.toLocaleString("he-IL")} ${LABEL[st]}` })),
    ),
  );
  const groups = ORDER.map((st) => [st, list.filter((c) => c.status === st)] as const).filter(([, v]) => v.length);
  box.body.replaceChildren(
    head,
    ...groups.map(([st, items]) => {
      const det = h("details", { class: "group", open: st === "differ" || st === "missing" }, h("summary", {}, h("span", {}, h("span", { class: `src-dot ${st}` }), `${LABEL[st]} (${items.length.toLocaleString("he-IL")})`)));
      for (const c of items.slice(0, 300)) {
        const [q, src] = (st === "differ" || st === "match") && c.source_text ? compare(c.quote, c.source_text) : [null, st === "found" ? excerpt(c.source_text) : null];
        det.append(
          h(
            "button",
            { class: "src-item", title: "מעבר למקום בספר", onclick: () => void jump(c) },
            h(
              "div",
              { class: "row between" },
              h("span", { class: "strong", text: `(${c.text})` }),
              h("span", { class: "muted small" }, c.manual != null ? h("span", { class: "find-tag", text: "נוסף ביד" }) : null, c.note ? h("span", { class: "find-tag", text: "הערה" }) : null, c.reference && c.reference !== c.text ? `באוצריא: ${c.reference}` : ""),
            ),
            q ?? (c.quote ? h("div", { class: "src-q" }, h("span", { class: "src-tag", text: "בספר" }), h("span", { text: c.quote })) : null),
            src,
          ),
        );
      }
      if (items.length > 300) det.append(h("p", { class: "muted small", text: `ועוד ${(items.length - 300).toLocaleString("he-IL")}…` }));
      return det;
    }),
  );
}

/** The index of sources part in the editor: its title, the two actions,
 * the last check's counts, and the books and places in it. */
export function sourcesPartView(el: HTMLElement) {
  const ro = !!S.st?.readonly;
  const ix = S.st!.index;
  const srcs = ix.entries.filter((e) => e.list === "sources");
  const books = srcs.filter((e) => !e.parent).sort((a, b) => (a.sort ?? "").localeCompare(b.sort ?? ""));
  const placesOf = (id: string) => srcs.filter((e) => e.parent === id).sort((a, b) => (a.sort ?? "").localeCompare(b.sort ?? ""));
  const total = srcs.filter((e) => e.parent).length;
  const manual = ix.manual ?? [];
  const title = h("input", { class: "field", dir: "rtl", value: ix.sources_title ?? "", placeholder: "מפתח מקורות", disabled: ro, "aria-label": "כותרת מפתח המקורות" }) as HTMLInputElement;
  title.addEventListener("change", () => void mutate(call("set_index", { index: { ...S.st!.index, sources_title: title.value.trim() } })));
  const places = (n: number) => (n === 1 ? "מקום אחד" : `${n.toLocaleString("he-IL")} מקומות`);
  el.replaceChildren(
    h(
      "div",
      { class: "gen-form ix" },
      h("h3", {}, "מפתח מקורות", tip("נבנה ממראי המקומות שבסוגריים בטקסט ובהערות: תנ״ך, משנה, גמרא (גם ״דף לה ע״א״ אחרי שם המסכת), ירושלמי, רמב״ם ושולחן ערוך (גם ״סי׳״ ו״סעי׳״ לבד). מקור שלא זוהה מוסיפים בלחיצה ימנית על מראה המקום המסומן, ״הוסף למפתח מקורות…״. אחרי שינוי בטקסט לוחצים ״בנה מחדש״.")),
      h("div", { class: "ix-stats muted small" }, books.length ? `${books.length.toLocaleString("he-IL")} ספרים, ${places(total)}` : "עדיין לא נבנה"),
      h(
        "div",
        { class: "row wrap" },
        h("button", { class: "pill primary", text: "בדוק מול אוצריא", onclick: () => void checkSources() }),
        ro ? null : h("button", { class: "pill", text: "בנה מחדש מהטקסט", onclick: () => void buildSourcesIndex().then(() => sourcesPartView(el)) }),
        tip("״בדוק מול אוצריא״ פותח באוצריא את התוסף ״מקורות לכתר״, שבודק שכל מקור קיים ושהציטוט שלפניו במירכאות זהה ללשון המקור. צריך אוצריא 0.9.98.1 ומעלה עם התוסף מותקן."),
      ),
      lastCounts
        ? h(
            "button",
            { class: "src-last", onclick: () => void openLast() },
            h("span", { class: "muted small", text: "בדיקה אחרונה:" }),
            ...ORDER.filter((st) => lastCounts![st]).map((st) => h("span", { class: `src-count ${st}`, text: `${lastCounts![st]} ${SHORT[st]}` })),
          )
        : null,
      h(
        "div",
        { class: "ix-list" },
        ...books.flatMap((b) => {
          const ps = placesOf(b.id);
          return [
            h("div", { class: "ix-row static" }, h("span", { class: "ix-term strong", text: b.term }), h("span", { class: "muted small", text: places(ps.length) })),
            h("div", { class: "src-places" }, ...ps.map((p) => h("span", { class: "ix-chip plain", text: p.term }))),
          ];
        }),
      ),
      !books.length ? h("p", { class: "muted", text: "לחץ ״בנה מחדש מהטקסט״ כדי לאסוף את מראי המקומות שבסוגריים." }) : null,
      manual.length
        ? h(
            "details",
            { class: "group" },
            h("summary", {}, h("span", {}, `נוספו ביד (${manual.length.toLocaleString("he-IL")})`, tip("מקורות שהוספת בלחיצה ימנית על מראה מקום מסומן, ״הוסף למפתח מקורות…״. הם נשארים גם כשבונים את המפתח מחדש."))),
            h(
              "div",
              { class: "ix-chips" },
              ...manual.map((x, i) =>
                h(
                  "span",
                  { class: "ix-chip", title: x.text },
                  `${x.book} ${x.place}`,
                  ro ? null : h("button", { class: "ix-x", text: "×", title: "הסר מהמפתח", "aria-label": "הסר מהמפתח", onclick: () => void mutate(call("remove_source", { at: i })).then(() => sourcesPartView(el)) }),
                ),
              ),
            ),
          )
        : null,
      h("label", { class: "lbl", text: "כותרת" }, title),
    ),
  );
}

const SHORT: Record<Checked["status"], string> = { differ: "שונים", missing: "לא נמצאו", match: "תואמים", found: "נמצאו", waiting: "ממתינים" };

/** The results of the last check again, without checking again. */
async function openLast() {
  box?.close();
  const m = modal("בדיקת מקורות מול אוצריא", { width: 760, onClose: () => (box = null) });
  box = m;
  await drawResults();
}
