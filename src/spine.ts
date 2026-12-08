import { S } from "./state";
import { h, modal, toast } from "./ui";
import { tip } from "./help";

/** A paper: its group, name, weight (g/m²) and the thickness of one leaf (mm). */
interface Paper { group: string; name: string; gsm: number; mm: number }
const PAPERS: Paper[] = [
  ...([[70, 0.091], [80, 0.104], [90, 0.117], [100, 0.13], [120, 0.156]] as const).map(([g, t]) => ({ group: "אופסט (נטול עץ)", name: `אופסט ${g} גרם`, gsm: g, mm: t })),
  ...([[70, 2.0, 0.14], [80, 1.5, 0.12], [80, 2.0, 0.16]] as const).map(([g, v, t]) => ({ group: "נייר ספרים קרם (מנופח)", name: `קרם ${g} גרם, נפח ${v.toFixed(1)}`, gsm: g, mm: t })),
  ...([[90, 0.077], [115, 0.098], [135, 0.115], [150, 0.128], [170, 0.145], [250, 0.215]] as const).map(([g, t]) => ({ group: "כרומו מט", name: `כרומו מט ${g} גרם`, gsm: g, mm: t })),
  ...([[90, 0.072], [115, 0.092], [135, 0.108], [150, 0.12], [170, 0.136]] as const).map(([g, t]) => ({ group: "כרומו מבריק", name: `כרומו מבריק ${g} גרם`, gsm: g, mm: t })),
  ...([[40, 0.045], [50, 0.055]] as const).map(([g, t]) => ({ group: "נייר דק", name: `נייר דק (תנ״כי) ${g} גרם`, gsm: g, mm: t })),
];

/** Hard cover (casewrap) allowances, in mm: the board's overhang past the pages, the hinge groove, and the wrap folded inside. */
const HARD = { overhang: 3, groove: 8, wrap: 20 };
/** What a soft cover (PUR) adds to the spine, in mm. */
const SOFT_EXTRA = 0.5;

type Binding = "soft" | "hard";
const KEY = "spine-calc-2";
interface Saved { paper: string; gsm: number; leaf: number; binding: Binding; board: number; flaps: boolean; flap: number; sig: number; bleed: number }
const DEFAULTS: Saved = { paper: "אופסט 80 גרם", gsm: 80, leaf: 0.104, binding: "soft", board: 2.5, flaps: false, flap: 80, sig: 0, bleed: 5 };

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

/** The spine width in mm: one leaf per two pages, plus what the cover adds (for a hard cover, both boards and a little play). */
export function spineWidth(pages: number, leaf: number, binding: Binding, board: number): number {
  const block = (pages / 2) * leaf;
  return block + (binding === "hard" ? 2 * board + 1 : SOFT_EXTRA);
}

type Panel = { w: number; kind: "flap" | "side" | "groove" | "spine" };

/** The flat cover, in mm: its panels from the left edge, the trimmed size, and the size with bleed (soft) or wrap (hard). */
export function flatCover(w: number, hh: number, spine: number, s: Saved) {
  if (s.binding === "hard") {
    // Each board is the page plus its overhang at the fore-edge; a groove at the hinge on both sides of the spine.
    const board: Panel = { w: w + HARD.overhang, kind: "side" };
    const groove: Panel = { w: HARD.groove, kind: "groove" };
    const panels: Panel[] = [board, groove, { w: spine, kind: "spine" }, groove, board];
    const net = { w: panels.reduce((a, p) => a + p.w, 0), h: hh + 2 * HARD.overhang };
    return { panels, edge: HARD.wrap, net, gross: { w: net.w + 2 * HARD.wrap, h: net.h + 2 * HARD.wrap } };
  }
  const flap: Panel[] = s.flaps ? [{ w: s.flap, kind: "flap" }] : [];
  const panels: Panel[] = [...flap, { w, kind: "side" }, { w: spine, kind: "spine" }, { w, kind: "side" }, ...flap];
  const net = { w: panels.reduce((a, p) => a + p.w, 0), h: hh };
  return { panels, edge: s.bleed, net, gross: { w: net.w + 2 * s.bleed, h: net.h + 2 * s.bleed } };
}

/** About how much the book weighs, in grams: the pages, and the cover (card, or boards and their wrap). */
export function bookWeight(pages: number, w: number, hh: number, gsm: number, binding: Binding, board: number, flatArea: number): number {
  const leafArea = (w / 1000) * (hh / 1000);
  const block = (pages / 2) * leafArea * gsm;
  const cover = binding === "hard" ? 2 * leafArea * board * 620 + flatArea * 150 : flatArea * 300;
  return block + cover;
}

/** A picture of the flat cover: its panels, with the trim line, the folds and the bleed or wrap. */
function drawFlat(f: ReturnType<typeof flatCover>, hebrew: boolean): SVGSVGElement {
  const W = f.gross.w, H = f.gross.h, e = f.edge;
  const NS = "http://www.w3.org/2000/svg";
  const el = (tag: string, a: Record<string, string | number>, text?: string) => {
    const x = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(a)) x.setAttribute(k, String(v));
    if (text) x.textContent = text;
    return x;
  };
  const svg = el("svg", { viewBox: `0 0 ${W} ${H}`, class: "spine-svg", role: "img", "aria-label": "שרטוט הכריכה הפרוסה" }) as SVGSVGElement;
  svg.append(el("rect", { x: 0, y: 0, width: W, height: H, class: "sv-bleed" }), el("rect", { x: e, y: e, width: f.net.w, height: f.net.h, class: "sv-trim" }));
  const fs = Math.max(6, Math.min(14, H / 18));
  let x = e, side = 0;
  f.panels.forEach((p, i) => {
    if (i > 0) svg.append(el("line", { x1: x, y1: 0, x2: x, y2: H, class: "sv-fold" }));
    const cx = x + p.w / 2, cy = e + f.net.h / 2;
    if (p.kind === "spine") {
      svg.append(el("rect", { x, y: e, width: p.w, height: f.net.h, class: "sv-spine" }));
      if (p.w > fs * 0.9) svg.append(el("text", { x: cx, y: cy, class: "sv-t", "font-size": Math.min(fs, p.w * 0.7), transform: `rotate(90 ${cx} ${cy})` }, "שדרה"));
    } else if (p.kind !== "groove") {
      // In a Hebrew book the front is the panel left of the spine.
      const name = p.kind === "flap" ? "דש" : (side++ === 0) === hebrew ? "כריכה קדמית" : "כריכה אחורית";
      svg.append(el("text", { x: cx, y: cy, class: "sv-t", "font-size": p.kind === "flap" ? fs * 0.8 : fs }, name));
      svg.append(el("text", { x: cx, y: cy + fs * 1.3, class: "sv-t sv-m", "font-size": fs * 0.75 }, `${mm(p.w)} מ״מ`));
    }
    x += p.w;
  });
  return svg;
}

/** The spine thickness calculator: from the book's page count and the paper, with the flat cover's size. */
export function openSpineCalc() {
  const st = load();
  const laid = S.lay?.ready ? S.lay.pages.length : 0;
  let pages = laid || 96;
  const m = modal("מחשבון עובי שדרה", { width: 780 });

  const num = (value: number, step: number, min: number, label: string, set: (v: number) => void) => {
    const i = h("input", { class: "field num", type: "number", step: String(step), min: String(min), value: String(value), "aria-label": label }) as HTMLInputElement;
    i.addEventListener("input", () => {
      const v = Number(i.value);
      const ok = i.value !== "" && Number.isFinite(v) && v >= min;
      i.classList.toggle("bad", !ok);
      if (ok) { set(v); calc(); }
    });
    return i;
  };
  const seg = <T,>(items: readonly (readonly [T, string])[], get: () => T, set: (v: T) => void) => {
    const box = h("div", { class: "seg wide" });
    const draw = () => box.replaceChildren(...items.map(([v, t]) => h("button", { class: get() === v ? "on" : "", text: t, onclick: () => { set(v); draw(); calc(); } })));
    draw();
    return box;
  };

  const pagesIn = num(pages, 2, 1, "מספר העמודים", (v) => (pages = Math.round(v)));
  const pagesHint = h("span", { class: "muted small", text: laid ? `לפי העימוד: ${laid} עמודים` : "העימוד עדיין לא מוכן, אפשר להקליד" });

  // Paper: a list by kind, or weight and leaf thickness typed in.
  const paper = h("select", { class: "field", "aria-label": "סוג הנייר" }) as HTMLSelectElement;
  for (const g of [...new Set(PAPERS.map((p) => p.group))]) {
    const og = h("optgroup", { label: g });
    for (const p of PAPERS.filter((p) => p.group === g)) og.append(h("option", { value: p.name, text: `${p.name} (${p.mm.toFixed(3)} מ״מ לדף)`, selected: p.name === st.paper }));
    paper.append(og);
  }
  paper.append(h("option", { value: "", text: "אחר (הקלדה ידנית)", selected: !PAPERS.some((p) => p.name === st.paper) }));
  const gsmIn = num(st.gsm, 5, 20, "משקל הנייר בגרם", (v) => { st.gsm = v; st.paper = ""; paper.value = ""; });
  const leafIn = num(st.leaf, 0.001, 0.02, "עובי דף במ״מ", (v) => { st.leaf = v; st.paper = ""; paper.value = ""; });
  paper.addEventListener("change", () => {
    const p = PAPERS.find((x) => x.name === paper.value);
    st.paper = paper.value;
    if (p) {
      st.gsm = p.gsm; st.leaf = p.mm;
      gsmIn.value = String(p.gsm); leafIn.value = String(p.mm);
      gsmIn.classList.remove("bad"); leafIn.classList.remove("bad");
    }
    calc();
  });

  // Binding, and the options of each kind.
  const bindOpts = h("div", { class: "spine-bind" });
  const boardSeg = seg([[2, "2 מ״מ"], [2.5, "2.5 מ״מ"], [3, "3 מ״מ"]] as const, () => st.board, (v) => (st.board = v));
  const flapCheck = h("input", { type: "checkbox", checked: st.flaps }) as HTMLInputElement;
  const flapSeg = seg([[60, "60 מ״מ"], [80, "80 מ״מ"], [100, "100 מ״מ"]] as const, () => st.flap, (v) => (st.flap = v));
  const bleedSeg = seg([[3, "3 מ״מ"], [5, "5 מ״מ"]] as const, () => st.bleed, (v) => (st.bleed = v));
  flapCheck.addEventListener("change", () => { st.flaps = flapCheck.checked; drawBind(); calc(); });
  const drawBind = () => {
    if (st.binding === "hard") {
      bindOpts.replaceChildren(
        h("div", { class: "lbl" }, "עובי הקרטון", tip("הכריכה הקשה בנויה משני קרטונים מצופים בנייר מודפס או בבד. עובי הקרטון נכנס פעמיים לשדרה, ולכן הוא משנה את המידה. 2.5 מ״מ הוא העובי המקובל.")),
        boardSeg,
      );
    } else {
      bindOpts.replaceChildren(
        h("label", { class: "row spine-check" }, flapCheck, h("span", { text: "דשים פנימיים" }), tip("דש הוא המשך של הכריכה שמתקפל פנימה, בקדמית ובאחורית. הוא מוסיף לרוחב הכריכה הפרוסה, ולא לשדרה.")),
        ...(st.flaps ? [flapSeg] : []),
        h("div", { class: "lbl" }, "גלישה", tip("שטח מעבר לקו החיתוך, כדי שהרקע של הכריכה יגיע עד הקצה בלי פס לבן. בכריכות מקובל 5 מ״מ, אבל כדאי לשאול את בית הדפוס.")),
        bleedSeg,
      );
    }
  };
  const bindSeg = seg([["soft", "כריכה רכה (PUR)"], ["hard", "כריכה קשה"]] as const, () => st.binding, (v) => { st.binding = v; drawBind(); });
  drawBind();

  const sigSeg = seg([[0, "בלי"], [8, "8"], [16, "16"], [32, "32"]] as const, () => st.sig, (v) => (st.sig = v));

  const result = h("div", { class: "spine-result" });
  const out = h("div", { class: "spine-out" });
  let spec = "";

  const calc = () => {
    localStorage.setItem(KEY, JSON.stringify(st));
    const printed = printedPages(pages, st.sig);
    const w = spineWidth(printed, st.leaf, st.binding, st.board);
    result.replaceChildren(
      h("div", { class: "spine-num" }, h("span", { text: mm(w) }), h("span", { class: "spine-unit", text: " מ״מ" })),
      h("div", { class: "muted small", text: `${printed} עמודים (${printed / 2} דפים)` + (printed > pages ? `, כולל ${printed - pages} עמודים ריקים בסוף` + (st.sig ? " להשלמת הקונטרס" : "") : "") }),
    );
    const d = S.st?.design;
    if (!d) return out.replaceChildren();
    const hebrew = d.binding_right !== false;
    const f = flatCover(d.page_w, d.page_h, w, st);
    const g = bookWeight(printed, d.page_w, d.page_h, st.gsm, st.binding, st.board, (f.gross.w / 1000) * (f.gross.h / 1000));
    const edgeName = st.binding === "hard" ? `קיפול ${f.edge} מ״מ` : `גלישה ${f.edge} מ״מ`;
    const rows: [string, string][] = [
      ["גודל נטו (בקו החיתוך)", `${mm(f.net.w)} × ${mm(f.net.h)} מ״מ`],
      [`גודל ברוטו (עם ${edgeName} מכל צד)`, `${mm(f.gross.w)} × ${mm(f.gross.h)} מ״מ`],
      ["משקל משוער של הספר", `כ־${Math.round(g / 5) * 5} גרם`],
    ];
    const paperName = st.paper || `נייר ${st.gsm} גרם, ${st.leaf} מ״מ לדף`;
    const bindName = st.binding === "hard" ? `כריכה קשה, קרטון ${st.board} מ״מ` : "כריכה רכה (PUR)" + (st.flaps ? `, דשים ${st.flap} מ״מ` : "");
    const panelsText = f.panels.map((p) => mm(p.w)).join(" + ");
    spec = [
      `מפרט כריכה${S.st?.title ? ": " + S.st.title : ""}`,
      `גודל עמוד: ${mm(d.page_w)} × ${mm(d.page_h)} מ״מ`,
      `עמודים: ${printed}`,
      `נייר פנים: ${paperName}`,
      `כריכה: ${bindName}`,
      `עובי השדרה: ${mm(w)} מ״מ`,
      ...rows.map(([k, v]) => `${k}: ${v}`),
      `חלוקת הרוחב נטו, משמאל לימין: ${panelsText} מ״מ`,
      `כיוון: ${hebrew ? "עברית, הכריכה הקדמית משמאל לשדרה בקובץ" : "לועזית, הכריכה הקדמית מימין לשדרה בקובץ"}`,
      ...(st.binding === "hard" ? [`הקרטון בולט ${HARD.overhang} מ״מ מעבר לדפים, חריץ ${HARD.groove} מ״מ משני צדי השדרה`] : []),
    ].join("\n");
    out.replaceChildren(
      h("div", { class: "spine-table" }, ...rows.map(([k, v]) => h("div", { class: "row between" }, h("span", { class: "muted small", text: k }), h("span", { class: "strong", text: v })))),
      drawFlat(f, hebrew),
      h("div", { class: "muted small", text: `רוחב נטו משמאל לימין: ${panelsText} מ״מ` }),
    );
  };

  const form = h("div", { class: "spine-form" },
    h("label", { class: "lbl" }, "מספר העמודים", tip("כל העמודים שיודפסו, כולל עמודים ריקים, השער וגב השער. מספר אי־זוגי מעוגל כלפי מעלה, כי כל דף מודפס משני צדדיו.")),
    h("div", { class: "row" }, pagesIn, pagesHint),
    h("div", { class: "lbl" }, "נייר הפנים", tip("עובי השדרה תלוי בעובי של כל דף. נייר ספרים קרם ״מנופח״ עבה יותר מאופסט באותו משקל, וכרומו דק יותר. הערכים כאן מקובלים, אבל כל מפעל נייר שונה, וכדאי לבקש מבית הדפוס את עובי הנייר המדויק.")),
    paper,
    h("div", { class: "row wrap spine-paper" },
      h("span", { class: "small", text: "משקל" }), gsmIn, h("span", { class: "muted small", text: "גרם" }),
      h("span", { class: "small", text: "עובי דף" }), leafIn, h("span", { class: "muted small", text: "מ״מ" })),
    h("div", { class: "lbl" }, "כריכה", tip("בכריכה רכה העטיפה מוסיפה לשדרה בערך חצי מילימטר. בכריכה קשה נכנסים לשדרה שני הקרטונים ועוד מרווח קטן, ומסביב לכריכה יש קיפול של 20 מ״מ פנימה במקום גלישה.")),
    bindSeg,
    bindOpts,
    h("div", { class: "lbl" }, "השלמה לקונטרסים", tip("בדפוס אופסט מדפיסים גיליונות גדולים שמקופלים לקונטרסים של 8, 16 או 32 עמודים, ולכן מספר העמודים מתעגל למעלה לקונטרס שלם. בדפוס דיגיטלי בדרך כלל אין צורך.")),
    sigSeg,
  );
  const side = h("div", { class: "spine-side" },
    h("div", { class: "lbl", text: "עובי השדרה" }),
    result,
    out,
    h("div", { class: "row end" }, h("button", { class: "pill", text: "העתק מפרט לבית הדפוס", onclick: async () => {
      try { await navigator.clipboard.writeText(spec); toast("המפרט הועתק"); } catch { toast("ההעתקה לא הצליחה", { error: true }); }
    } })),
    h("p", { class: "muted small spine-note", text: "אלה הערכות, וכדאי לאשר אותן מול בית הדפוס לפני הדפסת הכריכה." }),
  );
  m.body.append(h("div", { class: "spine-grid" }, form, side));
  calc();
}
