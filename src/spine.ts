import { S } from "./state";
import { h, modal } from "./ui";
import { tip } from "./help";

/** Common papers: name, weight (g/m²) and bulk (cm³/g). A leaf is weight × bulk microns thick. */
const PAPERS: [string, number, number][] = [
  ["נייר דק (תנ״כי) 40 גרם", 40, 1.1],
  ["נייר דק 50 גרם", 50, 1.1],
  ["אופסט לבן 70 גרם", 70, 1.25],
  ["אופסט לבן 80 גרם", 80, 1.25],
  ["אופסט לבן 90 גרם", 90, 1.2],
  ["נייר ספרים קרם 70 גרם (מנופח)", 70, 1.8],
  ["נייר ספרים קרם 80 גרם (מנופח)", 80, 1.6],
  ["כרומו מט 115 גרם", 115, 0.95],
];

/** What the cover adds to the spine by default, in mm. */
const BINDINGS = { soft: 0.5, hard: 5 } as const;
type Binding = keyof typeof BINDINGS;

const KEY = "spine-calc";
interface Saved { gsm: number; bulk: number; binding: Binding; extra: number; sig: number; bleed: number }
const DEFAULTS: Saved = { gsm: 70, bulk: 1.25, binding: "soft", extra: BINDINGS.soft, sig: 0, bleed: 3 };

function load(): Saved {
  try {
    return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(KEY) ?? "{}") };
  } catch {
    return { ...DEFAULTS };
  }
}

const mm = (x: number) => (Math.round(x * 10) / 10).toLocaleString("he-IL", { maximumFractionDigits: 1 });

/** The page count printed: rounded up to an even count, and to whole gatherings of `sig` pages if set. */
export function printedPages(pages: number, sig: number): number {
  const even = Math.ceil(pages / 2) * 2;
  return sig > 0 ? Math.ceil(even / sig) * sig : even;
}

/** The spine width in mm: one leaf per two pages, plus what the cover adds. */
export function spineWidth(pages: number, gsm: number, bulk: number, extra: number): number {
  return (pages / 2) * ((gsm * bulk) / 1000) + extra;
}

/** The spine thickness calculator: from the book's page count and the paper. */
export function openSpineCalc() {
  const st = load();
  const laid = S.lay?.ready ? S.lay.pages.length : 0;
  let pages = laid;
  const m = modal("מחשבון עובי שדרה", { width: 500 });

  const num = (value: number, step: number, min: number, label: string, set: (v: number) => void) => {
    const i = h("input", { class: "field num", type: "number", step: String(step), min: String(min), value: String(value), "aria-label": label }) as HTMLInputElement;
    i.addEventListener("input", () => {
      const v = Number(i.value);
      i.classList.toggle("bad", !Number.isFinite(v) || v < min || i.value === "");
      if (Number.isFinite(v) && v >= min && i.value !== "") { set(v); calc(); }
    });
    return i;
  };

  const pagesIn = num(pages, 2, 1, "מספר העמודים", (v) => (pages = Math.round(v)));
  const pagesHint = h("span", { class: "muted small", text: laid ? `לפי העימוד: ${laid} עמודים` : "העימוד עדיין לא מוכן, אפשר להקליד" });

  const paper = h("select", { class: "field", "aria-label": "סוג הנייר" }) as HTMLSelectElement;
  PAPERS.forEach(([name, g, b], i) => paper.append(h("option", { value: String(i), text: name, selected: g === st.gsm && b === st.bulk })));
  paper.append(h("option", { value: "custom", text: "אחר (הקלדה ידנית)", selected: !PAPERS.some(([, g, b]) => g === st.gsm && b === st.bulk) }));
  const gsmIn = num(st.gsm, 5, 20, "משקל הנייר בגרם", (v) => { st.gsm = v; paper.value = "custom"; });
  const bulkIn = num(st.bulk, 0.05, 0.5, "נפח הנייר", (v) => { st.bulk = v; paper.value = "custom"; });
  const caliper = h("span", { class: "muted small" });
  paper.addEventListener("change", () => {
    const p = PAPERS[Number(paper.value)];
    if (!p) return;
    [, st.gsm, st.bulk] = p;
    gsmIn.value = String(st.gsm);
    bulkIn.value = String(st.bulk);
    gsmIn.classList.remove("bad");
    bulkIn.classList.remove("bad");
    calc();
  });

  const extraIn = num(st.extra, 0.5, 0, "תוספת הכריכה במ״מ", (v) => (st.extra = v));
  const bindSeg = h("div", { class: "seg wide" });
  const drawBind = () => bindSeg.replaceChildren(...(([["soft", "כריכה רכה"], ["hard", "כריכה קשה"]] as const).map(([k, t]) =>
    h("button", { class: st.binding === k ? "on" : "", text: t, onclick: () => { st.binding = k; st.extra = BINDINGS[k]; extraIn.value = String(st.extra); extraIn.classList.remove("bad"); drawBind(); calc(); } }))));
  drawBind();

  const sigSeg = h("div", { class: "seg wide" });
  const drawSig = () => sigSeg.replaceChildren(...([[0, "בלי"], [8, "8"], [16, "16"], [32, "32"]] as const).map(([v, t]) =>
    h("button", { class: st.sig === v ? "on" : "", text: t, onclick: () => { st.sig = v; drawSig(); calc(); } })));
  drawSig();

  const bleedIn = num(st.bleed, 1, 0, "גלישה במ״מ", (v) => (st.bleed = v));

  const result = h("div", { class: "spine-result" });
  const flat = h("div", { class: "spine-flat" });

  const calc = () => {
    localStorage.setItem(KEY, JSON.stringify(st));
    caliper.textContent = `עובי דף: ${Math.round(st.gsm * st.bulk)} מיקרון`;
    const printed = printedPages(pages, st.sig);
    const w = spineWidth(printed, st.gsm, st.bulk, st.extra);
    result.replaceChildren(
      h("div", { class: "spine-num" }, h("span", { text: mm(w) }), h("span", { class: "spine-unit", text: " מ״מ" })),
      h("div", { class: "muted small", text: `${printed} עמודים (${printed / 2} דפים)` + (printed > pages ? `, כולל ${printed - pages} עמודים ריקים בסוף` + (st.sig ? " להשלמת הקונטרס" : "") : "") }),
    );
    const d = S.st?.design;
    if (!d) return flat.replaceChildren();
    if (st.binding === "soft") {
      const fw = 2 * d.page_w + w + 2 * st.bleed;
      const fh = d.page_h + 2 * st.bleed;
      flat.replaceChildren(
        h("div", { class: "lbl" }, "גודל הכריכה הפרוסה", tip("גודל הקובץ של הכריכה, כשהיא פרוסה: הכריכה האחורית, השדרה והכריכה הקדמית זו לצד זו, עם הגלישה מכל הצדדים. בכריכה עברית הכריכה הקדמית בצד שמאל של הקובץ, והאחורית בצד ימין.")),
        h("div", { class: "row wrap spine-dims" },
          h("span", { class: "strong", text: `${mm(fw)} × ${mm(fh)} מ״מ` }),
          h("span", { class: "muted small", text: `(${mm(d.page_w)} + ${mm(w)} + ${mm(d.page_w)}, ועוד ${mm(st.bleed)} מ״מ גלישה מכל צד)` })),
        h("div", { class: "row" }, h("span", { class: "small", text: "גלישה" }), bleedIn, h("span", { class: "muted small", text: "מ״מ" })),
      );
    } else {
      flat.replaceChildren(h("p", { class: "muted small", text: "בכריכה קשה מידות הבד והקיפול נקבעים בבית הכריכייה, לפי השדרה והקרטון." }));
    }
  };

  m.body.append(
    h("label", { class: "lbl" }, "מספר העמודים", tip("כל העמודים שיודפסו, כולל עמודים ריקים, השער וגב השער. מספר אי־זוגי מעוגל כלפי מעלה, כי כל דף מודפס משני צדדיו.")),
    h("div", { class: "row" }, pagesIn, pagesHint),
    h("div", { class: "lbl" }, "נייר", tip("העובי של הנייר נקבע לפי המשקל שלו (גרם למטר רבוע) כפול הנפח שלו. נייר ״מנופח״ (נייר ספרים קרם) עבה יותר מאופסט באותו משקל. הערכים כאן מקובלים, אבל כל מפעל נייר שונה: כדאי לבקש מבית הדפוס את עובי הנייר המדויק, או את הנפח שלו.")),
    paper,
    h("div", { class: "row wrap spine-paper" },
      h("span", { class: "small", text: "משקל" }), gsmIn, h("span", { class: "muted small", text: "גרם" }),
      h("span", { class: "small", text: "נפח" }), bulkIn, caliper),
    h("div", { class: "lbl" }, "כריכה", tip("הכריכה מוסיפה לשדרה. בכריכה רכה (דבק) זה עובי הקרטון הדק של העטיפה, בערך חצי מילימטר. בכריכה קשה זה עובי שני הקרטונים ועוד מרווח קטן, בדרך כלל 4 עד 6 מ״מ. בית הכריכייה יודע לומר את המספר המדויק.")),
    bindSeg,
    h("div", { class: "row spine-extra" }, h("span", { class: "small", text: "תוספת לשדרה" }), extraIn, h("span", { class: "muted small", text: "מ״מ" })),
    h("div", { class: "lbl" }, "השלמה לקונטרסים", tip("בדפוס אופסט מדפיסים גיליונות גדולים שמקופלים לקונטרסים של 8, 16 או 32 עמודים, ולכן מספר העמודים מתעגל למעלה לקונטרס שלם. בדפוס דיגיטלי בדרך כלל אין צורך. כדאי לשאול את בית הדפוס.")),
    sigSeg,
    h("div", { class: "lbl", text: "עובי השדרה" }),
    result,
    flat,
    h("p", { class: "muted small spine-note", text: "זו הערכה, וכדאי לאשר את העובי מול בית הדפוס לפני הדפסת הכריכה." }),
  );
  calc();
}
