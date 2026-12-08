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
  nums: number[]; amud: number; quote: string;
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
  const m = modal("בדיקת מקורות מול אוצריא", { width: 720, onClose: () => (box = null) });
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

async function drawResults() {
  if (!box) return;
  const [list, done] = await call<[Checked[], boolean]>("sources_results");
  const waiting = list.filter((c) => c.status === "waiting").length;
  const head = h(
    "p",
    { class: "muted" },
    waiting === list.length
      ? "ממתין לאוצריא… אם אוצריא לא נפתחה, פתח בה את התוסף ״מקורות לכתר״."
      : done
      ? `הבדיקה הסתיימה: ${list.length.toLocaleString("he-IL")} מראי מקומות.`
      : `נבדקו ${(list.length - waiting).toLocaleString("he-IL")} מתוך ${list.length.toLocaleString("he-IL")}…`,
    tip("הבדיקה נעשית באוצריא, על הספרים שבמחשב שלך: התוסף ״מקורות לכתר״ מאתר כל מקור ומחזיר את לשונו. ציטוט נחשב תואם גם בלי ניקוד, בכתיב מלא או חסר ובכל כתיבה של שמות הקודש, וגם כשחסרות בו מילים במקום ״וגו׳״ או ״...״."),
  );
  const groups = ORDER.map((st) => [st, list.filter((c) => c.status === st)] as const).filter(([, v]) => v.length);
  box.body.replaceChildren(
    head,
    ...groups.map(([st, items]) => {
      const det = h("details", { class: "group", open: st === "differ" || st === "missing" }, h("summary", { text: `${LABEL[st]} (${items.length.toLocaleString("he-IL")})` }));
      for (const c of items.slice(0, 300)) {
        det.append(
          h(
            "button",
            { class: "find-item src-item", onclick: () => void jump(c) },
            h("div", { class: "strong", text: `(${c.text})` + (c.reference && c.reference !== c.text ? `  ·  באוצריא: ${c.reference}` : "") }),
            c.quote ? h("div", { class: "small", text: `בספר: ״${c.quote}״` }) : null,
            st === "differ" && c.source_text ? h("div", { class: "small muted", text: `במקור: ${c.source_text.length > 300 ? c.source_text.slice(0, 300) + "…" : c.source_text}` }) : null,
          ),
        );
      }
      return det;
    }),
  );
}

/** The index of sources part in the editor: its title, the books and
 * places in it, and the two actions. */
export function sourcesPartView(el: HTMLElement) {
  const ro = !!S.st?.readonly;
  const ix = S.st!.index;
  const books = ix.entries.filter((e) => e.list === "sources" && !e.parent).sort((a, b) => (a.sort ?? "").localeCompare(b.sort ?? ""));
  const count = (id: string) => ix.entries.filter((e) => e.parent === id).length;
  const title = h("input", { class: "field", dir: "rtl", value: ix.sources_title ?? "", placeholder: "מפתח מקורות", disabled: ro, "aria-label": "כותרת מפתח המקורות" }) as HTMLInputElement;
  title.addEventListener("change", () => void mutate(call("set_index", { index: { ...S.st!.index, sources_title: title.value.trim() } })));
  el.replaceChildren(
    h(
      "div",
      { class: "gen-form" },
      h("h3", {}, "מפתח מקורות", tip("נבנה ממראי המקומות שבסוגריים בטקסט ובהערות, כמו (בראשית א, ג), (שבת כא ע״א), (או״ח סי׳ רנג) או (שם ה). הספרים מסודרים לפי סדרם, והמקומות לפי פרק ופסוק. אחרי שינוי בטקסט לוחצים ״בנה מחדש״.")),
      h("label", { class: "lbl", text: "כותרת" }, title),
      h(
        "div",
        { class: "row" },
        ro ? null : h("button", { class: "pill", text: "בנה מחדש מהטקסט", onclick: () => void buildSourcesIndex().then(() => sourcesPartView(el)) }),
        h("button", { class: "pill", text: "בדוק מול אוצריא", onclick: () => void checkSources() }),
        tip("פותח באוצריא את התוסף ״מקורות לכתר״, שבודק שכל מקור קיים ושהציטוט שלפניו במירכאות זהה ללשון המקור. צריך אוצריא 0.9.98.1 ומעלה עם התוסף מותקן."),
      ),
      ...books.map((b) => h("div", { class: "toc-row" }, h("span", { text: b.term }), h("span", { class: "muted small", text: `${count(b.id).toLocaleString("he-IL")} מקומות` }))),
      !books.length ? h("p", { class: "muted", text: "עדיין לא נבנה. לחץ ״בנה מחדש מהטקסט״." }) : null,
    ),
  );
}
