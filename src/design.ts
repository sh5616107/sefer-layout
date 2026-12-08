import { call, Design, FontInfo, HeadStyle, Note2, NoteSep, TextStyle, TocStyle } from "./api";
import { coverForm } from "./editor";
import { LibImg, libSlot, openLibrary } from "./library";
import { hidePreview, showPreview } from "./pages";
import { emit, mutate, on, S } from "./state";
import { icon } from "./icons";
import { closeTips, tip } from "./help";
import { setIndexPart, setSourcesPart } from "./bookindex";
import { $, confirmBox, debounce, h, kindNames, MM_PER, unitLabel } from "./ui";

/** The design panel (spec 5.0): step by step with visual cards, or exact settings. */

const STEPS: [string, string][] = [
  ["template", "עיצוב"],
  ["page", "עמוד"],
  ["running", "כותרת עליונה"],
  ["fonts", "פסקאות"],
  ["heads", "סגנונות"],
  ["notes", "הערות"],
  ["cover", "שער"],
  ["toc", "תוכן"],
];

let view: "steps" | "settings" = "steps";
let step = "template";
let fonts: FontInfo[] = [];
let search = "";
const open = new Set<string>(["page"]);
let panel: HTMLElement;
let redrawOnLeave = false;

/** The field of the panel the user is typing in, if any. */
function typingField(): HTMLElement | null {
  const a = document.activeElement as HTMLElement | null;
  if (!a || !panel.contains(a)) return null;
  if (a.tagName === "TEXTAREA" || a.isContentEditable) return a;
  return a.tagName === "INPUT" && /^(text|search|)$/.test((a as HTMLInputElement).type) ? a : null;
}

/** Redraws the panel, but not under the caret of a field the user is typing
 * in (the title page's lines, say): that would throw the field away and cut
 * the typing off. The panel is redrawn once the user leaves the fields. */
function drawUnlessTyping() {
  const f = typingField();
  if (!f) return draw();
  if (redrawOnLeave) return;
  redrawOnLeave = true;
  f.addEventListener(
    "focusout",
    () =>
      setTimeout(() => {
        redrawOnLeave = false;
        if (S.leftPanel === "design") drawUnlessTyping();
      }, 0),
    { once: true },
  );
}
const thumbCache = new Map<string, string>();
let thumbGen = -1;

export function mountDesign() {
  panel = $("design-panel");
  // Scrolling the panel stops a pending preview and hides one that is showing.
  const onScroll = () => {
    lastScroll = performance.now();
    placeMoved();
    clearTimeout(hoverTimer);
    previewSeq++;
    hidePreview();
  };
  panel.addEventListener("scroll", onScroll, { passive: true });
  panel.addEventListener("wheel", onScroll, { passive: true });
  on("structure", () => {
    if (S.leftPanel === "design") drawUnlessTyping();
  });
  on("panel", () => {
    if (S.leftPanel === "design") draw();
  });
  void call<FontInfo[]>("list_fonts").then((f) => {
    fonts = f;
  });
  draw();
}

/** Where the user stands in the panel, kept per book so a reopened book opens there. */
export interface DesignPlace { view: "steps" | "settings"; step: string; open: string[]; scroll: number }

export function designPlace(): DesignPlace {
  return { view, step, open: [...open], scroll: panel?.scrollTop ?? 0 };
}

/** Puts the panel back where it was; with nothing saved, at the start. */
export function restoreDesignPlace(p: Partial<DesignPlace> | null | undefined) {
  view = p?.view === "settings" ? "settings" : "steps";
  step = typeof p?.step === "string" && (p.step === "" || STEPS.some(([id]) => id === p.step)) ? p.step : "template";
  open.clear();
  for (const g of Array.isArray(p?.open) ? p!.open : ["page"]) open.add(g);
  shownStep = step;
  if (!panel) return;
  draw();
  const y = Number(p?.scroll) || 0;
  panel.scrollTop = y;
  // The panel may still be growing (thumbnails), so try once more after it settles.
  requestAnimationFrame(() => (panel.scrollTop = y));
}

const placeMoved = () => emit("design-place");

const D = (): Design => S.st!.design;

const push = debounce(async (label: string) => {
  await mutate(call("set_design", { design: S.st!.design, label }));
}, 180);

function setD(patch: Partial<Design>, label = "שינוי עיצוב", redraw = false) {
  if (!S.st) return;
  Object.assign(S.st.design, patch);
  void push(label);
  if (redraw) draw();
}

function markDone(id: string) {
  if (!S.st!.steps_done.includes(id)) {
    S.st!.steps_done.push(id);
    void call("mark_step", { step: id, done: true });
  }
}

/** The words of a (?) bubble beside a setting that needs explaining, shared
 *  by the step-by-step view and the exact settings. */
const TIP = {
  margins: "הרווח הלבן סביב הטקסט. הפנימי הוא הצד הצמוד לכריכה, והחיצוני בצד הפתוח של הספר. הבחירות המוכנות מותאמות לגודל העמוד.",
  columns: "כמה טורים בעמוד של גוף הספר. הקדמה, הסכמות והקדשה נשארות בטור אחד, ולכל חלק אפשר לבחור אחרת בהגדרות החלק (גלגל השיניים ליד שמו).",
  headLooks: "לחיצה אחת קובעת מה יופיע בכותרת העליונה בעמוד הימני ובעמוד השמאלי. אחר כך אפשר לשנות כל צד בנפרד.",
  headBig: "כמה גדולות המילים שסימנתם ״גדול ומודגש״ בכותרת מותאמת (בבחירה ״מותאם״, בכל אחד משלושת המקומות), פי המספר שנבחר כאן ביחס לשאר הכותרת.",
  headAlign: "היכן עומדת הכותרת כשהיא מקשה אחת. בכותרת מותאמת שמחולקת לימין, אמצע ושמאל כל חלק עומד במקומו, ולכן היישור לא מופיע.",
  leading: "המרחק בין שורה לשורה, בנקודות. כשמשנים את גודל האותיות הוא משתנה איתו באותו יחס.",
  brackets: "טקסט שבתוך סוגריים יכול להיות קטן מהטקסט הרגיל. לחיצה על סוג הסוגריים מפעילה את זה, ובשדה שלידו מקלידים את הגודל בנקודות.",
  profile: "מה קורה כשפסקה נחתכת בין עמוד לעמוד (או בין טור לטור). מאוזן: לפחות שתי שורות מהפסקה נשארות בתחתית העמוד ולפחות שתיים עוברות לעמוד הבא, כך שאין שורה בודדת בראש או בסוף עמוד. קפדני: לפחות שלוש שורות בכל צד, מראה נקי יותר, אבל לפעמים עמוד נגמר מעט מוקדם יותר. גמיש: מתיר גם שורה בודדת, כדי שכל העמודים יהיו מלאים עד הסוף. בכל השלושה כותרת לא נשארת לבד בסוף עמוד.",
  opening: "המילה שפותחת פסקה מודגשת, ואפשר גם להגדיל אותה ולהשאיר מתחתיה חלון ריק: השורות שמתחתיה מוזחות כדי לפנות לה מקום.",
  parNumbers: "מספר לפני כל פסקה בגוף הספר (א. ב. ג. או 1. 2. 3.). אפשר למספר את כל הפסקאות, או רק פסקאות שמסמנים בעורך.",
  parRestart: "מתי מספור הפסקאות חוזר להתחלה: בכל פרק, אחרי כל כותרת, או ברצף לאורך הספר. בתחילת כל חלק הוא מתחיל מחדש בכל מקרה.",
  headLevels: "כל הכותרות שבספר: כותרת 1 (בדרך כלל שם הפרק), כותרות 2 עד 4, וסגנונות כותרת שהגיעו מוורד או שהוספת. החץ פותח את ההגדרות של כל כותרת. בתוך כל כותרת אפשר לבחור מראה מוכן, והוא משנה רק אותה.",
  textStyles: "סגנונות של פסקאות טקסט, כמו ציטוט או תוספת. כל מה שלא משנים בסגנון נלקח מגוף הטקסט, ומשתנה איתו.",
  styleSpan: "בספר עם כמה טורים: הפסקה נפרשת מעל כל הטורים, והטקסט שאחריה ממשיך בטורים מתחתיה.",
  styleNumbered: "כשהספר ממספר פסקאות: האם גם פסקאות בסגנון הזה מקבלות מספר.",
  headSpan: "בספר עם כמה טורים: הכותרת נפרשת מעל כל הטורים, והטקסט שאחריה ממשיך בטורים מתחתיה.",
  chapterSide: "בספרים רבים פרק חדש נפתח תמיד באותו צד של הפריסה. כשהפרק הקודם נגמר באותו צד, נוסף לפניו עמוד ריק.",
  noteRestart: "מתי מספור הערות השוליים חוזר להתחלה: בכל עמוד, בכל פרק, או ברצף לאורך הספר.",
  headOrnaments: "עיטורים מהספרייה שהתוכנה מציבה לבד: בפתיחת כל פרק, בכל כותרת 2, ובסוף כל חבורה. לכל אחד בוחרים אם הוא מעל הכותרת או מתחתיה, את רוחבו ואת הרווח. ״מתחת לכל קבוצת הכותרות״ מוריד את העיטור מתחת לכותרות הנמוכות שבאות מיד אחרי הכותרת, כמו שורת מקור בסוגריים. אפשר לבחור מתחת לכמה מהן, כך שהעיטור יעמוד למשל אחרי שתי כותרות ומעל השלישית.",
  divider: "איך מוסיפים חוצץ: לוחצים בטקסט על הפסקה האחרונה של המדור הקודם, ואז על הכפתור ״חוצץ״ בסרגל שמעל הטקסט (או לחיצה ימנית על הפסקה ← ״חוצץ אחרי הפסקה״). נוספת אחריה שורה חדשה, ובה כותבים את שם המדור. החוצץ יופיע בעמוד משלו, והטקסט שאחריו יתחיל בעמוד חדש.",
  dividerDim: "כמה בהירים (חיוורים) שמות שאר המדורים בעמוד החוצץ, לעומת המדור הנוכחי שתמיד בשחור. מספר גבוה = בהיר יותר: 30% אפור כהה, 90% כמעט לבן.",
  noteGap: "המרחק משורת הטקסט האחרונה בעמוד עד קו ההפרדה של ההערות. כשנשאר מקום עודף שאין בו שורה שלמה, הרווחים בין הפסקאות ובין השורות נפתחים מעט, כך שהטקסט מגיע בדיוק לרווח הזה. בסוף פרק, כשהטקסט נגמר באמצע העמוד, הרווח נשאר כמו שהוא.",
  noteSpace: "רווח נוסף בין סוף הערה אחת לתחילת ההערה הבאה, מעבר לגובה השורה של ההערות. 0 = ההערות צמודות זו לזו.",
  note2: "זרם שני של הערות, למשל מקורות, שיוצא ברצועה משלו מתחת להערות השוליים, עם מספור וקו הפרדה משלו. מוסיפים הערת מקור בעורך בכפתור ״מקור״ (Ctrl+Alt+G), והערות סיום מ-Word נכנסות לכאן.",
  noteInline: "בתחתית העמוד, לפני ההערה: מספר בגודל הטקסט, מודגש ועם נקודה (א.), במקום מספר קטן ומורם.",
  noteSep: "הקו שמפריד בין הטקסט להערות בתחתית העמוד. בוחרים צורה מוכנה, וב״התאמה אישית״ קובעים כל פרט: סוג הקו, מיקום, אורך, ומה באמצע ובקצוות.",
  noteSplit: "הערה ארוכה שלא נכנסת כולה בעמוד יכולה להמשיך בתחתית העמוד הבא.",
  noteMax: "כמה מהעמוד ההערות יכולות לתפוס. ״ללא הגבלה״: הערות ארוכות יכולות למלא את רוב העמוד, ונשארות בו לפחות ארבע שורות של טקסט. בכל מקרה כל הערה מתחילה בעמוד של ההפניה שלה, והמשך של הערה ארוכה עובר לעמוד הבא ובא שם ראשון.",
  tocLeader: "מה ממלא את הרווח בין שם הכותרת למספר העמוד בתוכן העניינים: שורת נקודות, קו, או כלום.",
  tocStyles: "כל רמת כותרת בספר, וגם סגנונות כותרת שהגיעו מוורד, מופיעה כאן עם מתג. מדליקים את הרמות שייכנסו לתוכן העניינים (למשל רק כותרת 1, או כותרת 1 וכותרת 2), ולכל אחת קובעים אם יופיע לה מספר עמוד או שהיא שורה לבד (שם הכותב, שם המדור).",
  headerTpl: "מה כתוב בכותרת. אפשר לשלב {ספר}, {מחבר}, {חלק}, {פרק} ו־{סעיף}. הסימן | מחלק בין ימין, אמצע ושמאל, ומילים בין כוכביות (*כך*) גדולות ומודגשות. זה מה שהתיבה ״גדול ומודגש״ בשלבים כותבת כאן.",
};

/** A section title in the design panel, with a (?) when it needs a word. */
function lbl(text: string, help?: string) {
  return h("div", { class: "lbl" }, text, help ? tip(help) : null);
}
/** Adds a (?) to a switch or slider row. */
function withTip<T extends HTMLElement>(el: T, help: string): T {
  const spot = el.classList.contains("chk") ? el : el.querySelector(".row.between > span:first-child") ?? el;
  spot.append(tip(help));
  return el;
}

function draw() {
  if (!S.st) return;
  const keepScroll = panel.scrollTop;
  panel.replaceChildren(
    h(
      "div",
      { class: "tabs", role: "tablist" },
      h("button", { class: "tab" + (view === "steps" ? " on" : ""), role: "tab", text: "צעד אחר צעד", onclick: () => { view = "steps"; draw(); } }),
      h("button", { class: "tab" + (view === "settings" ? " on" : ""), role: "tab", text: "הגדרות", onclick: () => { view = "settings"; draw(); } }),
    ),
    view === "steps" ? stepsView() : settingsView(),
  );
  closeTips();
  panel.scrollTop = keepScroll;
  placeMoved();
}

// ------------------------------------------------------------- step by step

/** A short line under a step's name: what is chosen in it now. */
function stepSummary(id: string): string {
  const d = D();
  const cm = (v: number) => String(Math.round(v) / 10);
  switch (id) {
    case "template":
      return S.st!.templates.find((t) => t[0] === S.st!.template)?.[1] ?? "";
    case "page":
      return `${cm(d.page_w)}×${cm(d.page_h)} ס״מ`;
    case "running":
      return d.header_on ? "מופעלת" : "כבויה";
    case "fonts":
      return d.opening === "off" ? "מילה ראשונה רגילה" : "מילה ראשונה מודגשת";
    case "notes":
      return `${d.note_size} נק׳`;
    case "cover":
      return S.st!.cover.title || "";
    default:
      return "";
  }
}

let shownStep: string | null = null;

function stepsView(): HTMLElement {
  const done = S.st!.steps_done;
  const total = STEPS.length;
  const doneCount = STEPS.filter(([id]) => done.includes(id)).length;
  const root = h("div", { class: "steps-view" });
  root.append(
    h(
      "div",
      { class: "step-progress" },
      h("div", { class: "row between" }, h("span", { class: "strong", text: "עיצוב הספר" }), h("span", { class: "muted small", text: `${doneCount} מתוך ${total} שלבים` })),
      h("div", { class: "step-bar", role: "progressbar", "aria-valuemin": "0", "aria-valuemax": String(total), "aria-valuenow": String(doneCount) }, h("span", { style: { width: `${(doneCount / total) * 100}%` } })),
      h("div", { class: "muted small", text: "אפשר לשנות כל דבר אחר כך" }),
    ),
  );
  const entering = shownStep !== step;
  shownStep = step;
  const list = h("ol", { class: "step-list" });
  STEPS.forEach(([id, label], i) => {
    const isOpen = id === step;
    const isDone = done.includes(id);
    const sum = stepSummary(id);
    const num = h("span", { class: "step-num" });
    if (isDone) num.append(icon("check", 14));
    else num.textContent = String(i + 1);
    const head = h(
      "button",
      {
        class: "step-head",
        "aria-expanded": String(isOpen),
        onclick: () => {
          step = isOpen ? "" : id;
          draw();
          if (!isOpen) requestAnimationFrame(() => panel.querySelector(".step-item.open")?.scrollIntoView({ block: "nearest", behavior: "smooth" }));
        },
      },
      num,
      h("span", { class: "step-label" }, h("span", { class: "step-name", text: label }), sum && !isOpen ? h("span", { class: "step-sum", dir: "auto", text: sum }) : null),
      h("span", { class: "step-chev" }, icon("next", 14)),
    );
    const item = h("li", { class: "step-item" + (isOpen ? " open" : "") + (isDone ? " done" : "") }, head);
    if (isOpen) {
      const body = h("div", { class: "step-body" + (entering ? " enter" : "") });
      ({ template: stepTemplate, page: stepPage, running: stepRunning, fonts: stepFonts, heads: stepHeads, notes: stepNotes, cover: stepCover, toc: stepToc } as Record<string, (b: HTMLElement) => void>)[id](body);
      const last = i === total - 1;
      const go = (to: string) => {
        step = to;
        draw();
        requestAnimationFrame(() => panel.querySelector(".step-item.open")?.scrollIntoView({ block: "nearest", behavior: "smooth" }));
      };
      body.append(
        h(
          "div",
          { class: "row between step-nav" },
          last ? h("span") : h("button", { class: "link", text: "דלג", onclick: () => go(STEPS[i + 1][0]) }),
          h("button", {
            class: "pill primary",
            text: last ? "סיום" : "הבא",
            onclick: () => {
              markDone(id);
              go(last ? "" : STEPS[i + 1][0]);
            },
          }),
        ),
      );
      item.append(body);
    }
    list.append(item);
  });
  root.append(list);
  return root;
}

function slider(label: string, min: number, max: number, stepv: number, value: number, fmt: (v: number) => string, onInput: (v: number) => void, unit?: string) {
  const inp = h("input", { type: "range", min: String(min), max: String(max), step: String(stepv), value: String(value), "aria-label": label }) as HTMLInputElement;
  if (unit) {
    // An exact value can be typed, finer than the slider's step and outside its range.
    const num = h("input", { class: "field num slider-num", type: "number", step: "any", min: "0", value: String(value), "aria-label": label }) as HTMLInputElement;
    inp.addEventListener("input", () => {
      num.value = inp.value;
      onInput(Number(inp.value));
    });
    num.addEventListener("change", () => {
      const v = Number(num.value.replace(",", "."));
      if (!num.value.trim() || isNaN(v) || v < 0) return void (num.value = inp.value);
      const r = Math.round(v * 100) / 100;
      num.value = String(r);
      inp.value = String(r);
      onInput(r);
    });
    return h("label", { class: "slider" }, h("span", { class: "row between" }, h("span", { text: label }), h("span", { class: "row" }, num, h("span", { class: "muted small", text: unit }))), inp);
  }
  const out = h("span", { class: "muted small", text: fmt(value) });
  inp.addEventListener("input", () => {
    out.textContent = fmt(Number(inp.value));
    onInput(Number(inp.value));
  });
  return h("label", { class: "slider" }, h("span", { class: "row between" }, h("span", { text: label }), out), inp);
}

function toggle(label: string, v: boolean, on: (v: boolean) => void) {
  const c = h("input", { type: "checkbox", checked: v }) as HTMLInputElement;
  c.addEventListener("change", () => on(c.checked));
  return h("label", { class: "chk" }, c, label);
}

function card(label: string, sub: string, selected: boolean, onClick: () => void, visual?: HTMLElement | SVGElement) {
  return h("button", { class: "card" + (selected ? " sel" : ""), "aria-pressed": String(selected), onclick: onClick }, visual, h("div", { class: "strong", dir: "auto", text: label }), sub ? h("div", { class: "muted small", text: sub }) : null);
}

/** A row of ready-made cards folded to the chosen one, one more when the panel
 * is wide enough, and a card that opens the whole list ("הצג פחות" folds it).
 * `make(i, extra)` builds card i; `own` stands for a choice that is none of them. */
function foldedCards(cls: string, count: number, sel: number, more: string, open: { v: boolean }, make: (i: number) => HTMLElement, own?: () => HTMLElement): HTMLElement {
  const grid = h("div", { class: "cards three " + cls });
  const fewer = h("button", { class: "link fold-fewer", text: "הצג פחות", onclick: () => { open.v = false; fill(); } }) as HTMLButtonElement;
  const fill = () => {
    grid.replaceChildren();
    grid.classList.toggle("folded", !open.v);
    fewer.hidden = !open.v;
    if (open.v) {
      for (let i = 0; i < count; i++) grid.append(make(i));
      return;
    }
    if (sel >= 0) grid.append(make(sel));
    else if (own) grid.append(own());
    const extra = make(sel === 0 ? 1 : 0);
    extra.classList.add("fold-extra");
    grid.append(extra);
    const m = card(more, "", false, () => { open.v = true; fill(); }, h("div", { class: "fold-more-vis", "aria-hidden": "true" }, "• • •"));
    m.classList.add("fold-more-card");
    m.setAttribute("aria-expanded", "false");
    grid.append(m);
  };
  fill();
  return h("div", { class: "fold-box" }, grid, fewer);
}

// 1. templates with live thumbnails of the user's own text
function stepTemplate(b: HTMLElement) {
  b.append(h("p", { class: "muted small", text: "כל כרטיס מראה את הטקסט שלך בתבנית. העבר עכבר כדי לראות על העמוד, לחץ כדי להחיל." }));
  const grid = h("div", { class: "cards" });
  b.append(grid);
  if (S.st!.gen !== thumbGen) {
    thumbCache.clear();
    previewCache.clear();
    thumbGen = S.st!.gen;
  }
  for (const [id, name, sub] of S.st!.templates) {
    const vis = h("div", { class: "tpl-thumb" });
    const c = card(name, sub, S.st!.template === id, async () => {
      hidePreview();
      await mutate(call("apply_template", { id }));
      markDone("template");
    }, vis);
    hoverIntent(c, async () => {
      const seq = ++previewSeq;
      try {
        let pages = previewCache.get(id);
        if (!pages) {
          pages = await call<[number, number, string][]>("template_preview", { id, pages: 2 });
          previewCache.set(id, pages);
        }
        if (seq === previewSeq && c.matches(":hover")) showPreview(pages, `תצוגה מקדימה: ${name}`);
      } catch {
        /* ignore */
      }
    }, () => {
      previewSeq++;
      hidePreview();
    });
    grid.append(c);
    const cached = thumbCache.get(id);
    if (cached) {
      setThumb(vis, cached);
    } else {
      call<[number, number, string][]>("template_preview", { id, pages: 1 })
        .then((r) => {
          if (!r.length) return;
          const html = `${r[0][0]}|${r[0][1]}|${r[0][2]}`;
          thumbCache.set(id, html);
          setThumb(vis, html);
        })
        .catch(() => undefined);
    }
  }
}
/** Two-page previews of each template, for the book as it is now. */
const previewCache = new Map<string, [number, number, string][]>();
let previewSeq = 0;
let hoverTimer: number | undefined;
/** When the design panel last scrolled: a card that slides under a still
 * pointer while scrolling is not one the user is pointing at. */
let lastScroll = 0;

/** Shows a preview only once the pointer rests on the card: not while the
 * panel scrolls under it, and not while the pointer is passing over it. */
function hoverIntent(el: HTMLElement, fire: () => void, cancel: () => void) {
  const REST = 450;
  const arm = () => {
    clearTimeout(hoverTimer);
    if (performance.now() - lastScroll < 300) return;
    hoverTimer = window.setTimeout(fire, REST);
  };
  el.addEventListener("mouseenter", arm);
  el.addEventListener("mousemove", arm);
  el.addEventListener("mouseleave", () => {
    clearTimeout(hoverTimer);
    cancel();
  });
}
function setThumb(el: HTMLElement, packed: string) {
  const i = packed.indexOf("|");
  const j = packed.indexOf("|", i + 1);
  el.style.aspectRatio = `${packed.slice(0, i)} / ${packed.slice(i + 1, j)}`;
  // As a picture, not inline SVG: a page of text is thousands of glyphs, and
  // inline they are drawn again on every scroll and hover. A picture is drawn
  // once and then only moved.
  el.replaceChildren(h("img", { class: "tpl-thumb-img", alt: "", decoding: "async", src: "data:image/svg+xml;charset=utf-8," + encodeURIComponent(packed.slice(j + 1)) }));
}

// 2. page
const SIZES: [string, string, number, number][] = [
  ["17×24", "נפוץ בדפוס", 170, 240],
  ["15×21", "", 150, 210],
  ["12×17", "כיס", 120, 170],
  ["A5", "", 148, 210],
  ["B5", "", 176, 250],
  ["A4", "", 210, 297],
];
const sizesOpen = { v: false };
function stepPage(b: HTMLElement) {
  const d = D();
  const isSize = ([, , w, hh]: (typeof SIZES)[number]) => Math.abs(d.page_w - w) < 0.6 && Math.abs(d.page_h - hh) < 0.6;
  const sizeVis = (w: number, hh: number) => h("div", { class: "size-vis", style: { aspectRatio: `${w} / ${hh}` } });
  const grid = foldedCards("size-cards", SIZES.length, SIZES.findIndex(isSize), "גדלים נוספים…", sizesOpen, (i) => {
    const [n, sub, w, hh] = SIZES[i];
    return card(n, sub, isSize(SIZES[i]), () => setD({ page_w: w, page_h: hh }, "גודל עמוד", true), sizeVis(w, hh));
  }, () => card(`${round1(d.page_w / 10)}×${round1(d.page_h / 10)}`, "מותאם אישית", true, () => { sizesOpen.v = true; draw(); }, sizeVis(d.page_w, d.page_h)));
  b.append(h("div", { class: "lbl", text: "גודל עמוד (ס״מ)" }), grid);
  const margins: [string, number[]][] = [
    ["צרים", [14, 16, 16, 12]],
    ["רגילים", [27, 27, 20, 20]],
    ["רחבים", [33, 33, 26, 26]],
  ];
  const k = d.page_w / 170;
  const mg = h("div", { class: "cards four" });
  let preset = false;
  for (const [n, [t, bt, i, o]] of margins) {
    const sel =
      Math.abs(d.margin_top - t * k) < 0.05 && Math.abs(d.margin_bottom - bt * k) < 0.05 &&
      Math.abs(d.margin_inner - i * k) < 0.05 && Math.abs(d.margin_outer - o * k) < 0.05;
    preset ||= sel;
    mg.append(
      card(n, "", sel, () => setD({ margin_top: round1(t * k), margin_bottom: round1(bt * k), margin_inner: round1(i * k), margin_outer: round1(o * k) }, "שוליים", true), marginVis(t / 30, i / 30, o / 30, bt / 30)),
    );
  }
  // Custom: any four values, typed exactly.
  const fields = h("div", { class: "mg-fields" });
  const fieldsOf: [keyof Design, string][] = [["margin_top", "עליון"], ["margin_bottom", "תחתון"], ["margin_inner", "פנימי (כריכה)"], ["margin_outer", "חיצוני"]];
  for (const [key, label] of fieldsOf) {
    const v = d[key] as number;
    const inp = h("input", { class: "field num", type: "number", step: "any", min: "0", value: String(round2(v)), "aria-label": `שוליים ${label}` }) as HTMLInputElement;
    inp.addEventListener("change", () => {
      const n = Number(inp.value.replace(",", "."));
      const max = (key === "margin_top" || key === "margin_bottom" ? D().page_h : D().page_w) / 3;
      if (!inp.value.trim() || isNaN(n) || n < 0 || n > max) return void (inp.value = String(round2(D()[key] as number)));
      setD({ [key]: round2(n) } as Partial<Design>, "שוליים", true);
    });
    fields.append(h("label", { class: "mg-field" }, h("span", { class: "small", text: label }), h("span", { class: "row" }, inp, h("span", { class: "muted small", text: "מ״מ" }))));
  }
  mg.append(card("מותאם אישית", "", !preset, () => (fields.querySelector("input") as HTMLInputElement | null)?.focus(), marginVis(d.margin_top / d.page_h * 4, d.margin_inner / d.page_w * 4, d.margin_outer / d.page_w * 4, d.margin_bottom / d.page_h * 4)));
  b.append(lbl("שוליים", TIP.margins), mg, fields);
  b.append(
    lbl("כריכה", d.binding_right ? "העמודים הזוגיים מימין והאי־זוגיים משמאל. השוליים הפנימיים בצד הכריכה." : "העמודים האי־זוגיים מימין, כמו בספר לועזי."),
    segmented(
      [["right", "מימין (ספר עברי)"], ["left", "משמאל"]],
      d.binding_right ? "right" : "left",
      (v) => setD({ binding_right: v === "right" }, "צד הכריכה", true),
    ),
  );
  const cols = h("div", { class: "cards three" });
  for (const n of [1, 2, 3]) cols.append(card(n === 1 ? "טור אחד" : n === 2 ? "שני טורים" : "שלושה טורים", "", d.columns === n, () => setD({ columns: n }, "מספר טורים", true), colsVis(n)));
  b.append(lbl("טורים בגוף הספר", TIP.columns), cols);
  if (d.columns > 1) {
    b.append(
      slider("מרווח בין הטורים", 2, 15, 0.5, d.gutter_mm, (v) => `${v} מ״מ`, (v) => setD({ gutter_mm: v }, "מרווח בין טורים"), "מ״מ"),
    );
  }
  b.append(h("div", { class: "muted small", text: "הכותרת העליונה ומספרי העמודים: בשלב ״כותרת עליונה״." }));
}

// The running head: what each side shows, how it looks, and the folio.
function stepRunning(b: HTMLElement) {
  const d = D();
  b.append(toggle("כותרת עליונה בעמודים", d.header_on, (v) => setD({ header_on: v }, "כותרת עליונה", true)));
  if (d.header_on) {
    b.append(
      toggle("קו מפריד בין הכותרת לטקסט", d.header_rule, (v) => setD({ header_rule: v }, "קו כותרת", true)),
      headPreview(),
    );
    // Ready-made arrangements: one click sets both sides.
    const looks: [string, string, Partial<Design>][] = [
      ["פרק וספר", "ימין: הפרק · שמאל: הספר", { header_recto: "chapter", header_verso: "book", header_leader: false }],
      ["פרק בשני הצדדים", "אותה כותרת בכל עמוד", { header_recto: "chapter", header_verso: "chapter", header_leader: false }],
      ["חוברת תורנית", "ימין: הכותב · שמאל: החבורה", { header_recto: "custom", header_right_tpl: " | {פרק} | ", header_verso: "custom", header_left_tpl: " | {ספר} | ", header_leader: false }],
      ["שם הספר סביב הענין", "חצי השם · הענין · חצי השם", { header_recto: "custom", header_right_tpl: "*{ספר:1}* | {פרק} | *{ספר:2}*", header_verso: "custom", header_left_tpl: "*{ספר:1}* | {פרק} | *{ספר:2}*", header_leader: false }],
      ["כותרת וקו עד המספר", "הכותרת ליד הכריכה, קו, ומספר העמוד בצד החיצוני", { header_leader: true, header_align: "inner", folio: "outer", folio_bottom: false, header_rule: false }],
    ];
    const grid = h("div", { class: "cards two" });
    for (const [n, sub, patch] of looks) {
      const sel = Object.entries(patch).every(([k, v]) => (d as unknown as Record<string, unknown>)[k] === v);
      grid.append(card(n, sub, sel, () => setD(patch, "סגנון כותרת עליונה", true)));
    }
    b.append(lbl("סידור מוכן", TIP.headLooks), grid);
    if (d.header_leader) b.append(leaderOrnament());
    b.append(
      headSide("בעמוד ימני", "header_recto", "header_right_tpl"),
      headSide("בעמוד שמאלי", "header_verso", "header_left_tpl"),
      h("div", { class: "lbl", text: "מראה" }),
      fontSelect("גופן", d.header_font || d.body_font, (v) => setD({ header_font: v === d.body_font ? "" : v }, "גופן כותרת עליונה", true)),
      slider("גודל", 6, 18, 0.5, d.header_size > 0 ? d.header_size : Math.max(7, d.body_size - 1.5), (v) => `${v} נק׳`, (v) => setD({ header_size: v }, "גודל כותרת עליונה"), "נק׳"),
      toggle("מודגשת", d.header_bold, (v) => setD({ header_bold: v }, "כותרת עליונה", true)),
      ...(hasBigWords(d) ? [withTip(slider("גודל המילים הגדולות", 1, 2.5, 0.1, d.header_big || 1.6, (v) => `פי ${v}`, (v) => setD({ header_big: v }, "כותרת עליונה")), TIP.headBig)] : []),
      ...headAlign(d),
      toggle("כותרת גם בעמוד שפותח פרק", d.header_on_openers, (v) => setD({ header_on_openers: v }, "כותרת עליונה", true)),
    );
  }
  b.append(
    h("div", { class: "lbl", text: "מספר העמוד" }),
    segmented([["outer", "בצד החיצוני"], ["center", "במרכז"], ["inner", "לצד הכריכה"], ["none", "בלי"]], d.folio, (v) => setD({ folio: v }, "מספור", true)),
    toggle("מספר העמוד בתחתית", d.folio_bottom, (v) => setD({ folio_bottom: v }, "מספור", true)),
    toggle("גרש וגרשיים במספרי העמודים (י״ב)", d.folio_marks, (v) => setD({ folio_marks: v }, "מספור", true)),
  );
}

/** Whether a side's head is set as one piece (so alignment places it),
 *  rather than split into right, middle and left places. A leader line
 *  joins the places into one piece, as the layout does. */
function headIsOnePiece(d: Design, kind: string, tpl: string): boolean {
  if (kind === "none") return false;
  if (kind !== "custom") return true;
  return d.header_leader || !tpl.includes("|");
}

/** Whether any side's custom head has words marked big (between asterisks). */
function hasBigWords(d: Design): boolean {
  return [[d.header_recto, d.header_right_tpl], [d.header_verso, d.header_left_tpl]].some(([k, t]) => k === "custom" && /\*[^*]+\*/.test(t));
}

/** The alignment of the running head, only where it moves something: not
 *  for a head split into three places. With a leader line the head stands
 *  by the binding or the outer edge, never in the middle. */
function headAlign(d: Design): HTMLElement[] {
  const matters = headIsOnePiece(d, d.header_recto, d.header_right_tpl) || headIsOnePiece(d, d.header_verso, d.header_left_tpl);
  if (!matters) return [];
  const opts: [string, string][] = d.header_leader
    ? [["inner", "לצד הכריכה"], ["outer", "לצד החיצוני"]]
    : [["center", "במרכז"], ["inner", "לצד הכריכה"], ["outer", "לצד החיצוני"]];
  const value = d.header_leader ? (d.header_align === "outer" ? "outer" : "inner") : d.header_align || "center";
  return [lbl("יישור", TIP.headAlign), segmented(opts, value, (v) => setD({ header_align: v }, "יישור כותרת עליונה", true))];
}

/** Sample values for the fields of a running head, as the preview shows them. */
function headValues(): Record<string, string> {
  const c = S.st?.cover;
  const book = c?.title || S.st?.title || "שם הספר";
  const words = book.split(/\s+/).filter(Boolean);
  const cut = Math.ceil(words.length / 2);
  return {
    "{ספר:1}": words.slice(0, cut).join(" "),
    "{ספר:2}": words.slice(cut).join(" "),
    "{ספר}": book,
    "{מחבר}": c?.author || "שם המחבר",
    "{חלק}": "גוף הספר",
    "{פרק}": "כותרת הפרק",
    "{סעיף}": "כותרת משנה",
  };
}

/** The ornament at the ends of the running head's leader line, and its height. */
function leaderOrnament(): HTMLElement {
  const st = S.st!;
  const d = D();
  const set = async (img: LibImg | null) => {
    await mutate(call("set_header_leader_ornament", { img }));
    draw();
  };
  return h("div", { class: "lib-slots" },
    libSlot("עיטור בקצות הקו", "ornament", st.header_leader_orn, (img) => set(img)),
    h("div", { class: "muted small", text: "העיטור שבצד שמאל מוצג בהיפוך. חצאי העיטורים (בלשונית ״לקו ההערות״) מתחברים יפה לקו." }),
    st.header_leader_orn ? slider("גובה העיטור", 4, 30, 1, d.header_leader_orn_size || 10, (v) => `${v} נק׳`, (v) => setD({ header_leader_orn_size: v }, "גודל עיטור בכותרת עליונה"), "נק׳") : null,
  );
}

/** Both running heads as they will read, one page under the other. */
function headPreview(): HTMLElement {
  const d = D();
  const vals = headValues();
  const fill = (t: string) => Object.entries(vals).reduce((x, [k, v]) => x.split(k).join(v), t);
  const textOf = (kind: string, tpl: string) =>
    kind === "chapter" ? vals["{פרק}"] : kind === "book" ? vals["{ספר}"] : kind === "part" ? vals["{חלק}"] : kind === "custom" ? fill(tpl) : "";
  const piece = (text: string) => {
    const el = h("span", { class: "hp-text" });
    text.split("*").forEach((p, i) => el.append(i % 2 ? h("b", { class: "hp-big", style: { fontSize: `${d.header_big || 1.6}em` }, text: p }) : p));
    return el;
  };
  const page = (right: boolean, kind: string, tpl: string, n: string) => {
    const folioSide = d.folio === "center" ? "center" : (d.folio === "outer") === right ? "right" : "left";
    // With a leader line the head is one piece by the binding (as the layout sets it).
    const raw = textOf(kind, tpl);
    const text = d.header_leader ? raw.split("|").map((x) => x.trim()).filter(Boolean).join(" ") : raw;
    const align = d.header_leader && d.header_align !== "outer" ? "inner" : d.header_align;
    const slots = text.includes("|") ? text.split("|") : null;
    const head = h("div", {
      class: "hp-head" + (d.header_rule ? " rule" : "") + (slots ? " slots" : ""),
      style: slots ? { fontWeight: d.header_bold ? "700" : "400" } : { justifyContent: align === "center" || !align ? "center" : (align === "outer") === right ? "flex-start" : "flex-end", fontWeight: d.header_bold ? "700" : "400" },
    }, ...(slots ? (slots.length === 2 ? [slots[0], "", slots[1]] : slots.slice(0, 3)).map(piece) : [piece(text)]));
    // The leader: a line across the room the head leaves (up to the folio).
    if (d.header_leader && !slots && text.trim()) {
      const lead = h("span", { class: "hp-lead" });
      if (head.style.justifyContent === "flex-end") head.prepend(lead); else head.append(lead);
    }
    const folio = d.folio === "none" ? null : h("span", { class: `hp-folio ${folioSide}`, text: n });
    return h("figure", { class: "hp-item" },
      h("div", { class: "hp-page" }, d.folio_bottom ? null : folio, head, h("div", { class: "hp-body" }), d.folio_bottom ? folio : null),
      h("figcaption", { class: "muted small", text: right ? "עמוד ימני" : "עמוד שמאלי" }));
  };
  return h("div", { class: "hp-spread", dir: "rtl" }, page(true, d.header_recto, d.header_right_tpl, "יב"), page(false, d.header_verso, d.header_left_tpl, "יג"));
}

/** What a running head shows on one side, or three places of its own. */
const HEAD_KINDS: [string, string][] = [["chapter", "כותרת הפרק"], ["book", "שם הספר"], ["part", "שם החלק"], ["custom", "מותאם"], ["none", "כלום"]];
/** What a place in a custom running head can hold. */
const SLOT_FIELDS: [string, string][] = [
  ["", "ריק"],
  ["{ספר}", "שם הספר"],
  ["{ספר:1}", "חציו הראשון של שם הספר"],
  ["{ספר:2}", "חציו השני של שם הספר"],
  ["{פרק}", "כותרת הפרק"],
  ["{סעיף}", "כותרת משנה"],
  ["{מחבר}", "מחבר"],
  ["{חלק}", "שם החלק"],
  ["text", "טקסט שאכתוב"],
];

/** A custom running head as its three places: right, middle, left. */
function slotsOf(tpl: string): string[] {
  const parts = tpl.includes("|") ? tpl.split("|").map((x) => x.trim()) : ["", tpl.trim(), ""];
  if (parts.length === 2) return [parts[0], "", parts[1]];
  while (parts.length < 3) parts.push("");
  return parts.slice(0, 3);
}

function headSide(label: string, kindKey: "header_recto" | "header_verso", tplKey: "header_right_tpl" | "header_left_tpl"): HTMLElement {
  const d = D();
  const box = h("div", { class: "head-side" }, h("div", { class: "lbl", text: label }));
  box.append(segmented(HEAD_KINDS, d[kindKey], (v) => {
    const patch: Partial<Design> = { [kindKey]: v } as Partial<Design>;
    // Custom starts from what the side showed until now, in the middle.
    if (v === "custom" && !D()[tplKey].trim()) {
      const was = D()[kindKey];
      (patch as Record<string, string>)[tplKey] = `|${was === "book" ? "{ספר}" : was === "part" ? "{חלק}" : "{פרק}"}|`;
    }
    setD(patch, "כותרת עליונה", true);
  }));
  if (d[kindKey] !== "custom") return box;
  const slots = slotsOf(d[tplKey]);
  const save = () => setD({ [tplKey]: slots.join(" | ") } as Partial<Design>, "כותרת עליונה", true);
  const names = ["מימין", "באמצע", "משמאל"];
  const grid = h("div", { class: "slot-grid" });
  slots.forEach((raw, k) => {
    const big = /^\*.*\*$/.test(raw) && raw.length > 1;
    const inner = big ? raw.slice(1, -1) : raw;
    const field = SLOT_FIELDS.some(([v]) => v && v !== "text" && v === inner) ? inner : inner ? "text" : "";
    const set = (value: string, isBig: boolean) => {
      slots[k] = value && isBig ? `*${value}*` : value;
      save();
    };
    const sel = h("select", { class: "field", "aria-label": `${label}, ${names[k]}` }, ...SLOT_FIELDS.map(([v, t]) => h("option", { value: v, text: t, selected: v === field }))) as HTMLSelectElement;
    const txt = h("input", { class: "field", dir: "rtl", value: field === "text" ? inner : "", placeholder: "למשל: בס\"ד", hidden: field !== "text", "aria-label": `טקסט ${names[k]}` }) as HTMLInputElement;
    const bigBox = h("input", { type: "checkbox", checked: big }) as HTMLInputElement;
    sel.addEventListener("change", () => {
      if (sel.value === "text") {
        txt.hidden = false;
        txt.focus();
        return;
      }
      set(sel.value, bigBox.checked);
    });
    txt.addEventListener("change", () => set(txt.value.replace(/[|*]/g, "").trim(), bigBox.checked));
    bigBox.addEventListener("change", () => set(sel.value === "text" ? txt.value.replace(/[|*]/g, "").trim() : sel.value, bigBox.checked));
    grid.append(
      h("div", { class: "slot" },
        h("span", { class: "small strong", text: names[k] }),
        sel,
        txt,
        h("label", { class: "chk small" }, bigBox, "גדול ומודגש"),
      ),
    );
  });
  box.append(grid);
  return box;
}

const round1 = (n: number) => Math.round(n * 10) / 10;
function marginVis(t: number, i: number, o: number, bt: number) {
  const v = h("div", { class: "mg-vis" });
  v.append(h("div", { class: "mg-in", style: { inset: `${t * 100}% ${o * 100}% ${bt * 100}% ${i * 100}%` } }));
  return v;
}
function colsVis(n: number) {
  const v = h("div", { class: "col-vis" });
  for (let i = 0; i < n; i++) v.append(h("span"));
  return v;
}
function segmented(opts: [string, string][], value: string, onPick: (v: string) => void) {
  return h("div", { class: "seg wide", role: "group" }, ...opts.map(([v, t]) => h("button", { class: v === value ? "on" : "", text: t, onclick: () => onPick(v) })));
}

// 3. fonts
function fontSelect(label: string, value: string, onPick: (v: string) => void) {
  const sel = h("select", { class: "field", "aria-label": label }) as HTMLSelectElement;
  const list = fonts.length ? fonts : [{ family: value, hebrew: true, niqqud: true, taamim: true, builtin: true }];
  if (!list.some((f) => f.family === value)) list.unshift({ family: value, hebrew: true, niqqud: true, taamim: true, builtin: false });
  for (const f of list) sel.append(h("option", { value: f.family, selected: f.family === value, text: f.family + (f.builtin ? " (מובנה)" : "") + (!f.taamim ? "" : "") }));
  sel.addEventListener("change", () => onPick(sel.value));
  const f = list.find((x) => x.family === value);
  const warn = f && (!f.niqqud || !f.taamim) ? h("div", { class: "muted small warn", text: !f.niqqud ? "הגופן הזה לא תומך בניקוד" : "הגופן הזה לא תומך בטעמי מקרא" }) : null;
  return h("label", { class: "lbl", text: label }, sel, warn);
}
/** Text inside each kind of bracket in its own size: one click turns it on
 *  (a little smaller than the text), and the size can be typed exactly. */
function bracketButtons() {
  const d = D();
  const kinds = [["paren_size", "( )", "סוגריים עגולים"], ["bracket_size", "[ ]", "סוגריים מרובעים"], ["brace_size", "{ }", "סוגריים מסולסלים"]] as const;
  const rows = h("div", { class: "bracket-rows" });
  for (const [k, sym, name] of kinds) {
    const on = d[k] > 0;
    const num = h("input", { class: "field num slider-num", type: "number", step: "any", min: "3", value: on ? String(d[k]) : "", placeholder: String(d.body_size), disabled: !on, "aria-label": `גודל הטקסט ב${name}` }) as HTMLInputElement;
    num.addEventListener("change", () => {
      const v = Number(num.value.replace(",", "."));
      if (isNaN(v) || v < 3 || v > 60) return void (num.value = String(D()[k] || ""));
      setD({ [k]: Math.round(v * 100) / 100 } as Partial<Design>, "גודל בסוגריים");
    });
    rows.append(h("div", { class: "row" },
      h("button", {
        class: "chip" + (on ? " on" : ""), "aria-pressed": String(on), title: name, text: sym,
        onclick: () => setD({ [k]: on ? 0 : Math.max(3, D().body_size - 2) } as Partial<Design>, "גודל בסוגריים", true),
      }),
      num, h("span", { class: "muted small", text: "נק׳" }),
    ));
  }
  return h("div", {}, lbl("גודל הטקסט בסוגריים", TIP.brackets), rows);
}
function stepFonts(b: HTMLElement) {
  const d = D();
  // The fonts, sizes and spaces of the text are set in the styles step, under "גוף הטקסט".
  b.append(
    bracketButtons(),
    lbl("פרופיל עימוד", TIP.profile),
    segmented([["strict", "קפדני"], ["balanced", "מאוזן"], ["loose", "גמיש"]], d.profile, (v) => setD({ profile: v }, "פרופיל עימוד", true)),
  );
  openingControls(b);
  parNumberControls(b);
}
const round2 = (n: number) => Math.round(n * 100) / 100;

// first word of a paragraph (spec 3.2): bold, in a size the user picks, optionally with
// an empty window under it (the following lines are indented)
function openingControls(b: HTMLElement) {
  const d = D();
  const on = d.opening !== "off";
  const window = d.opening === "window";
  b.append(
    lbl("מילה ראשונה בפסקה", TIP.opening),
    segmented([["off", "רגילה"], ["on", "מודגשת"]], on ? "on" : "off", (v) => setD({ opening: v === "off" ? "off" : window ? "window" : "bold" }, "מילה ראשונה", true)),
  );
  if (!on) {
    b.append(toggle("שורה אחרונה בפסקה ממורכזת", d.last_line_center, (v) => setD({ last_line_center: v }, "שורה אחרונה", true)));
    return;
  }
  b.append(
    slider("גודל המילה הראשונה", 0, 48, 1, d.opening_size, (v) => (v === 0 ? "כמו הטקסט" : `${v} נק׳`), (v) => setD({ opening_size: v }, "גודל מילה ראשונה")),
    toggle("חלון ריק מתחת למילה (השורות שמתחתיה מוזחות)", window, (v) => setD({ opening: v ? "window" : "bold" }, "חלון מתחת למילה", true)),
  );
  if (window) {
    b.append(slider("שורות מוזחות מתחת למילה", 1, 4, 1, d.dropcap_lines - 1, (v) => (v === 1 ? "שורה אחת" : `${v} שורות`), (v) => setD({ dropcap_lines: v + 1 }, "חלון מתחת למילה")));
  } else {
    b.append(slider("מספר מילים מודגשות", 1, 3, 1, d.dropcap_words, (v) => String(v), (v) => setD({ dropcap_words: v }, "מילה ראשונה")));
  }
  b.append(
    h("div", { class: "lbl", text: "באילו פסקאות" }),
    segmented([["all", "בכל פסקה"], ["heading", "אחרי כותרת"]], d.opening_scope, (v) => setD({ opening_scope: v }, "מילה ראשונה", true)),
    toggle("שורה אחרונה בפסקה ממורכזת", d.last_line_center, (v) => setD({ last_line_center: v }, "שורה אחרונה", true)),
  );
}

// numbers before the paragraphs of the running text (א. ב. ג.), counted again at every chapter
function parNumberControls(b: HTMLElement) {
  const d = D();
  b.append(
    lbl("מספור פסקאות", TIP.parNumbers),
    segmented([["off", "בלי"], ["hebrew", "אותיות"], ["digits", "ספרות"]], d.par_numbers || "off", (v) => setD({ par_numbers: v }, "מספור פסקאות", true)),
  );
  if (d.par_numbers !== "hebrew" && d.par_numbers !== "digits") return;
  const one = d.par_numbers === "digits" ? "1" : "א";
  const marked = (S.st?.par_numbered ?? []).length;
  b.append(
    h("div", { class: "lbl", text: "אילו פסקאות" }),
    segmented([["all", "כל הפסקאות"], ["marked", "רק פסקאות שסימנתי"]], d.par_number_scope || "all", (v) => setD({ par_number_scope: v }, "מספור פסקאות", true)),
  );
  if (d.par_number_scope === "marked")
    b.append(h("p", { class: "muted small", text: marked ? `סומנו ${marked.toLocaleString("he-IL")} פסקאות. כדי לסמן עוד: בוחרים פסקאות בעורך (Shift ולחיצה) ולוחצים ״מספר״, או לחיצה ימנית על פסקה.` : "עדיין לא סומנו פסקאות. בוחרים פסקאות בעורך (Shift ולחיצה) ולוחצים ״מספר״, או לחיצה ימנית על פסקה ← ״מספר את הפסקה״." }));
  b.append(
    h("div", { class: "lbl", text: "צורת המספר" }),
    segmented([["dot", `${one}.`], ["paren", `(${one})`], ["plain", one]], d.par_number_form, (v) => setD({ par_number_form: v }, "מספור פסקאות", true)),
    lbl("המספור מתחיל מחדש", TIP.parRestart),
    segmented([["chapter", "בכל פרק"], ["heading", "אחרי כל כותרת"], ["book", "בלי, רציף"]], d.par_number_restart, (v) => setD({ par_number_restart: v }, "מספור פסקאות", true)),
    toggle("מספר מודגש", d.par_number_bold, (v) => setD({ par_number_bold: v }, "מספור פסקאות", true)),
    h("p", { class: "muted small", text: "ממוספרות פסקאות הטקסט בגוף הספר ובנספחים, בלי כותרות, ציטוטים ותמונות." }),
  );
  if (d.opening === "window") b.append(h("p", { class: "muted small", text: "פסקה ממוספרת לא נפתחת בחלון: המילה הראשונה שלה מודגשת בלבד." }));
}

// 4. headings
function stepHeads(b: HTMLElement) {
  const d = D();
  const names = ["כותרת 1 (פרק)", "כותרת 2", "כותרת 3", "כותרת 4"];
  const extras = d.extra_heads ?? [];
  if (headOpen && !/^[0-3]$/.test(headOpen) && !extras.some((e) => e.id === headOpen) && !isTextKey(headOpen)) headOpen = "";
  b.append(
    lbl("כותרות", TIP.headLevels),
    h("div", { class: "toc-lvls head-lvls" },
      ...[0, 1, 2, 3].map((k) => headRow(String(k), names[k], levelSummary(k), () => levelControls(k))),
      ...extras.map((e) => {
        const lvl = Number(e.id.charAt(1)) || 1;
        return headRow(e.id, e.name, extraSummary(e), () => extraHeadControls(e), `כותרת ${lvl}`);
      }),
      newHead ? newHeadCard(newHead) : null,
    ),
    newHead ? "" : h("button", { class: "link small head-add", text: "+ הוספת כותרת", title: "סגנון כותרת בשם משלו, למשל ״שם הכותב״", onclick: () => { newHead = draftHead(); newText = null; headOpen = ""; draw(); } }),
    ...textStylesList(),
    dividerDesign(),
    ornamentsDesign(),
  );
}

// ------------------------------------------------------------- text styles

/** The keys of the text group's rows in the list: the body, the quote, the notes, and the styles of the user's own and Word's. */
const isTextKey = (k: string) => k === "body" || k === "quote" || k === "note" || k === "table" || (D().text_styles ?? []).some((t) => t.id === k);
/** A text style being added: its name and the style it starts from, made only when confirmed. */
let newText: { name: string; from: string } | null = null;

/** Opens one style's settings in the styles step, from outside the panel (the editor's style menu). */
export function openStyleDesign(id: string) {
  const extra = (D().extra_heads ?? []).some((e) => e.id === id);
  const lvl = /^h[1-4]$/.exec(id);
  headOpen = lvl ? String(Number(id.charAt(1)) - 1) : extra || isTextKey(id) ? id : "";
  if (id === "opening") headOpen = "body";
  view = "steps";
  step = "heads";
  S.leftPanel = "design";
  document.body.classList.remove("hide-design");
  emit("panel");
  draw();
  requestAnimationFrame(() => panel.querySelector(".toc-lvl.open")?.scrollIntoView({ block: "nearest", behavior: "smooth" }));
}

const ALIGN_TEXT: Record<string, string> = { justify: "מיושר", right: "ימין", center: "מרכז", left: "שמאל" };

/** What a text style changes from the body, in a few words. */
function textSummary(t: TextStyle): string {
  const d = D();
  const parts: string[] = [];
  if (t.size > 0) parts.push(`${t.size} נק׳`);
  if (t.font) parts.push(`⁨${t.font}⁩`);
  if (t.bold) parts.push("מודגש");
  if (t.indent_start || t.indent_end) parts.push(t.indent_start && t.indent_end ? "הזחה משני הצדדים" : "הזחה מהצד");
  if (t.align && t.align !== d.align) parts.push(ALIGN_TEXT[t.align] ?? t.align);
  if (t.space_before !== null || t.space_after !== null || t.leading > 0) parts.push("מרווחים משלו");
  return parts.length ? parts.join(" · ") : "כמו גוף הטקסט";
}
function countNote(id: string): string {
  const n = S.st?.styles.find((s) => s.id === id)?.count ?? 0;
  return n ? `${n.toLocaleString("he-IL")} פסקאות` : "לא בשימוש";
}

/** The second group of the styles step: the body text, the quote, the notes, and the styles of the user's own and Word's. */
function textStylesList(): (HTMLElement | string)[] {
  const d = D();
  const texts = d.text_styles ?? [];
  const look = (t: { font: string; size: number; bold?: boolean }) => ({ fontFamily: `"${t.font || d.body_font}"`, fontSize: `${Math.min(16, (t.size || d.body_size) * 1.2)}px`, fontWeight: t.bold ? "700" : "400" });
  return [
    lbl("טקסט", TIP.textStyles),
    h("div", { class: "toc-lvls head-lvls text-lvls" },
      headRow("body", "גוף הטקסט", `${d.body_size} נק׳ · ⁨${d.body_font}⁩`, () => bodyControls(), "", look({ font: d.body_font, size: d.body_size })),
      headRow("quote", "ציטוט", `${textSummary(d.quote)} · ${countNote("quote")}`, () => textStyleControls(d.quote, false), "", look(d.quote)),
      headRow("note", "הערה", `${d.note_size} נק׳${d.note_font ? ` · ⁨${d.note_font}⁩` : ""}`, () => noteControls(), "", look({ font: d.note_font, size: d.note_size })),
      headRow("note2", "הערת מקור", `${d.note2.size} נק׳${d.note2.font ? ` · ⁨${d.note2.font}⁩` : ""} · ${countNote("note2")}`, () => note2Controls(), "", look({ font: d.note2.font || d.note_font, size: d.note2.size })),
      headRow("table", "טבלה", `${tableSize()} נק׳${d.table_font ? ` · ⁨${d.table_font}⁩` : ""} · ${countNote("table")}`, () => tableControls(), "", look({ font: d.table_font, size: tableSize() })),
      ...texts.map((t) => headRow(t.id, t.name, `${textSummary(t)} · ${countNote(t.id)}`, () => textStyleControls(t, true), t.word ? "מ-Word" : "", look(t))),
      newText ? newTextCard(newText) : null,
    ),
    newText ? "" : h("button", { class: "link small head-add", text: "+ הוספת סגנון טקסט", title: "סגנון פסקה בשם משלו, למשל ״תוספת״ או ״חתימה״", onclick: () => { newText = { name: "", from: "body" }; newHead = null; headOpen = ""; draw(); } }),
  ];
}

/** The body text's settings: the same ones as in the fonts step. */
function bodyControls(): HTMLElement {
  const d = D();
  return h("div", { class: "head-level" },
    fontSelect("גופן", d.body_font, (v) => setD({ body_font: v }, "גופן", true)),
    ...bodySliders(),
    h("div", { class: "lbl", text: "יישור" }),
    segmented([["justify", "מיושר"], ["right", "לימין"]], d.align, (v) => setD({ align: v }, "יישור", true)),
  );
}
/** Size, line, space and indent of the body text (the fonts step and the body's row in the styles step). */
function bodySliders(): HTMLElement[] {
  const d = D();
  return [
    slider("גודל אותיות", 8, 16, 0.5, d.body_size, (v) => `${v} נק׳`, (v) => setD({ body_size: v, leading: round1(v * (d.leading / d.body_size)) }, "גודל אותיות"), "נק׳"),
    withTip(slider("גובה שורה (מרווח בין שורות)", 8, 30, 0.5, d.leading, (v) => `${v} נק׳`, (v) => setD({ leading: v }, "מרווח שורות"), "נק׳"), TIP.leading),
    slider("מרווח בין פסקאות", 0, 14, 0.5, d.para_space, (v) => `${v} נק׳`, (v) => setD({ para_space: v }, "מרווח פסקאות"), "נק׳"),
    slider("הזחת שורה ראשונה", 0, 30, 1, d.indent, (v) => `${v} נק׳`, (v) => setD({ indent: v }, "הזחה"), "נק׳"),
  ];
}

/** The notes' font, size and line: the same values as in the notes step. */
function noteControls(): HTMLElement {
  const d = D();
  return h("div", { class: "head-level" },
    fontOrBody("גופן", d.note_font, (v) => setD({ note_font: v }, "גופן הערות", true)),
    slider("גודל אותיות", 7, 12, 0.5, d.note_size, (v) => `${v} נק׳`, (v) => setD({ note_size: v, note_leading: round1(v * 1.28) }, "גודל הערות"), "נק׳"),
    slider("גובה שורה", 7, 20, 0.5, d.note_leading, (v) => `${v} נק׳`, (v) => setD({ note_leading: v }, "גובה שורה בהערות"), "נק׳"),
  );
}

/** The sources' font, size and line. */
function note2Controls(): HTMLElement {
  const n = D().note2;
  const set = (patch: Partial<Note2>, label: string, redraw = false) => setD({ note2: { ...D().note2, ...patch } }, label, redraw);
  return h("div", { class: "head-level" },
    fontOrBody("גופן", n.font, (v) => set({ font: v }, "גופן המקורות", true), "כמו ההערות", D().note_font || D().body_font),
    slider("גודל אותיות", 6, 12, 0.5, n.size, (v) => `${v} נק׳`, (v) => set({ size: v, leading: round1(v * 1.28) }, "גודל המקורות"), "נק׳"),
    slider("גובה שורה", 7, 20, 0.5, n.leading, (v) => `${v} נק׳`, (v) => set({ leading: v }, "גובה שורה במקורות"), "נק׳"),
  );
}

/** The size of the text of tables: set, or a little under the body's (as `design.rs` makes it). */
function tableSize(): number {
  const d = D();
  return d.table_size > 0 ? d.table_size : Math.round(d.body_size * 0.9 * 2) / 2;
}

/** The font and size of the text of every table in the book. Rules, a header
 * and the alignment of columns are set on each table, in the text. */
function tableControls(): HTMLElement {
  const d = D();
  return h("div", { class: "head-level" },
    fontOrBody("גופן", d.table_font ?? "", (v) => setD({ table_font: v }, "גופן טבלאות", true)),
    slider("גודל אותיות", 7, 14, 0.5, tableSize(), (v) => `${v} נק׳`, (v) => setD({ table_size: v }, "גודל טבלאות"), "נק׳"),
  );
}

/** A font list whose first choice leaves it open (""): the body's font, or another named one. */
function fontOrBody(label: string, value: string, onPick: (v: string) => void, same = "כמו גוף הטקסט", fallback = D().body_font): HTMLElement {
  const el = fontSelect(label, value || fallback, onPick);
  const sel = el.querySelector("select") as HTMLSelectElement;
  sel.prepend(h("option", { value: "", text: same, selected: !value }));
  if (!value) sel.value = "";
  return el;
}

/** Ready looks for a text style; picking one sets only that style. */
const TEXT_PRESETS: [string, string, Partial<TextStyle>][] = [
  ["ציטוט מוזח", "מוזח משני הצדדים", { indent_start: 18, indent_end: 18, align: "" }],
  ["אותיות קטנות", "לתוספת או ביאור", { indent_start: 0, indent_end: 0 }],
  ["שורה במרכז", "פסוק, חתימה", { align: "center", indent: 0, indent_start: 0, indent_end: 0 }],
];

/** The design of one text style: its look over the body, and for one of the user's own its name and removal. */
function textStyleControls(t: TextStyle, own: boolean): HTMLElement {
  const d = D();
  const save = (label: string, redraw: boolean) => {
    if (t.id === "quote") setD({ quote: { ...t } }, label, redraw);
    else setD({ text_styles: [...D().text_styles] }, label, redraw);
  };
  const set = (patch: Partial<TextStyle>, label: string, redraw = false) => {
    Object.assign(t, patch);
    save(label, redraw);
    if (!redraw) refreshTextSummary(t);
  };
  const presets = h("div", { class: "cards three head-presets" });
  for (const [n, sub, patch] of TEXT_PRESETS) {
    const small = n === "אותיות קטנות" ? { size: Math.max(7, d.body_size - 1.5) } : {};
    const sel = Object.entries({ ...patch, ...small }).every(([k, v]) => (t as unknown as Record<string, unknown>)[k] === v);
    const vis = h("div", { class: "head-vis", style: { textAlign: patch.align === "center" ? "center" : "right", paddingInline: patch.indent_start ? "18%" : "", fontSize: n === "אותיות קטנות" ? "9px" : "" } }, "טקסט");
    presets.append(card(n, sub, sel, () => set({ ...patch, ...small }, "סגנון טקסט", true), vis));
  }
  const remove = async () => {
    const n = S.st?.styles.find((s) => s.id === t.id)?.count ?? 0;
    const msg = n ? `למחוק את הסגנון ״${t.name}״? ${n.toLocaleString("he-IL")} הפסקאות שבו יהפכו לגוף הטקסט.` : `למחוק את הסגנון ״${t.name}״?`;
    if (!(await confirmBox(msg, "מחק", "ביטול", true))) return;
    await mutate(call("remove_text_style", { id: t.id }));
    headOpen = "";
    draw();
  };
  let name: HTMLInputElement | null = null;
  if (own) {
    name = h("input", { class: "field", dir: "rtl", value: t.name, "aria-label": "שם הסגנון" }) as HTMLInputElement;
    name.addEventListener("change", () => {
      const v = name!.value.trim();
      if (!v) return void (name!.value = t.name);
      set({ name: v }, "שם סגנון", true);
    });
  }
  const changed = !!(t.font || t.size || t.bold || t.leading || t.space_before !== null || t.space_after !== null || t.indent !== null || t.indent_start || t.indent_end || t.align || t.center_last !== null || t.span);
  return h("div", { class: "head-level" },
    name ? h("label", { class: "lbl", text: "שם" }, name) : null,
    presets,
    fontOrBody("גופן", t.font, (v) => set({ font: v }, "גופן סגנון", true)),
    slider(inherit("גודל", !t.size), 6, 24, 0.5, t.size || d.body_size, (v) => `${v} נק׳`, (v) => set({ size: v }, "גודל סגנון"), "נק׳"),
    toggle("מודגש", t.bold, (v) => set({ bold: v }, "הדגשת סגנון", true)),
    slider(inherit("גובה שורה", !t.leading), 6, 30, 0.5, t.leading || round1(Math.round(((d.leading * (t.size || d.body_size)) / d.body_size) * 2) / 2), (v) => `${v} נק׳`, (v) => set({ leading: v }, "גובה שורה בסגנון"), "נק׳"),
    slider(inherit("רווח מעל", t.space_before === null), 0, 40, 0.5, t.space_before ?? 0, (v) => `${v} נק׳`, (v) => set({ space_before: v }, "רווח בסגנון"), "נק׳"),
    slider(inherit("רווח מתחת", t.space_after === null), 0, 40, 0.5, t.space_after ?? d.para_space, (v) => `${v} נק׳`, (v) => set({ space_after: v }, "רווח בסגנון"), "נק׳"),
    slider(inherit("הזחת שורה ראשונה", t.indent === null), 0, 30, 1, t.indent ?? d.indent, (v) => `${v} נק׳`, (v) => set({ indent: v }, "הזחה בסגנון"), "נק׳"),
    slider("הזחה מימין", 0, 80, 1, t.indent_start, (v) => `${v} נק׳`, (v) => set({ indent_start: v }, "הזחה בסגנון"), "נק׳"),
    slider("הזחה משמאל", 0, 80, 1, t.indent_end, (v) => `${v} נק׳`, (v) => set({ indent_end: v }, "הזחה בסגנון"), "נק׳"),
    h("div", { class: "lbl", text: "יישור" }),
    segmented([["", "כמו הגוף"], ["right", "ימין"], ["center", "מרכז"]], t.align, (v) => set({ align: v }, "יישור סגנון", true)),
    toggle("שורה אחרונה בפסקה ממורכזת", t.center_last ?? d.last_line_center, (v) => set({ center_last: v }, "שורה אחרונה בסגנון", true)),
    withTip(toggle("לרוחב כל הטורים", t.span, (v) => set({ span: v }, "סגנון לרוחב העמוד", true)), TIP.styleSpan),
    withTip(toggle("נכלל במספור הפסקאות", t.numbered, (v) => set({ numbered: v }, "מספור בסגנון", true)), TIP.styleNumbered),
    h("div", { class: "row between" },
      changed
        ? h("button", { class: "link small", text: "החזרה לגוף הטקסט", title: "כל ההגדרות של הסגנון יחזרו להיות כמו גוף הטקסט", onclick: () => set({ font: "", size: 0, bold: false, leading: 0, space_before: null, space_after: null, indent: null, indent_start: 0, indent_end: 0, align: "", center_last: null, span: false }, "סגנון כמו גוף הטקסט", true) })
        : h("span"),
      own ? h("button", { class: "link small danger", text: "מחק את הסגנון", onclick: () => void remove() }) : null,
    ),
  );
}

/** A setting's label, marked when its value is the body text's. */
const inherit = (label: string, open: boolean) => (open ? `${label} (כמו הגוף)` : label);

/** A slider moves without redrawing the panel, so the open text style's summary is brought up to date by hand. */
function refreshTextSummary(t: TextStyle) {
  const sum = panel.querySelector(".text-lvls .toc-lvl.open .toc-lvl-sum");
  if (sum) sum.textContent = `${textSummary(t)} · ${countNote(t.id)}`;
}

/** The card of a text style being added: its name and the style it starts from. */
function newTextCard(n: { name: string; from: string }): HTMLElement {
  const name = h("input", { class: "field", dir: "rtl", value: n.name, placeholder: "שם הסגנון, למשל ״תוספת״", "aria-label": "שם הסגנון החדש" }) as HTMLInputElement;
  name.addEventListener("input", () => (n.name = name.value));
  const from = h("select", { class: "field", "aria-label": "מתחיל כמו" }) as HTMLSelectElement;
  for (const [v, t] of [["body", "גוף הטקסט"], ["quote", "ציטוט"], ...(D().text_styles ?? []).map((x) => [x.id, x.name])]) from.append(h("option", { value: v, text: t, selected: v === n.from }));
  from.addEventListener("change", () => (n.from = from.value));
  const cancel = () => { newText = null; draw(); };
  const add = async () => {
    const nm = name.value.trim();
    if (!nm) return void name.focus();
    let id: string;
    try {
      id = await mutate(call<string>("add_text_style", { name: nm, from: n.from, partId: null, ids: null }));
    } catch {
      return;
    }
    newText = null;
    headOpen = id;
    draw();
  };
  name.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter") void add();
    if (ev.key === "Escape") cancel();
  });
  if (!n.name) setTimeout(() => name.focus(), 0);
  return h("div", { class: "toc-lvl open head-new" },
    h("div", { class: "toc-lvl-head" }, h("span", { class: "toc-lvl-open" }, h("span", { class: "toc-lvl-label" }, h("span", { class: "toc-lvl-name", text: "סגנון טקסט חדש" })))),
    h("div", { class: "toc-lvl-body" },
      h("div", { class: "head-level" },
        h("label", { class: "lbl", text: "שם" }, name),
        h("label", { class: "lbl", text: "מתחיל כמו" }, from),
        h("div", { class: "row head-new-actions" },
          h("button", { class: "pill", text: "אישור והוספה", onclick: () => void add() }),
          h("button", { class: "link small", text: "ביטול", onclick: cancel })),
      ),
    ),
  );
}

/** Which heading's settings are open in the list: "0" to "3" for the four levels, a style's id, or "". */
let headOpen = "";
/** A heading being added: set up first, made only when confirmed. */
let newHead: (HeadStyle & { level: number }) | null = null;

/** Ready looks for one heading: its alignment, and its size by its level. */
const HEAD_PRESETS: [string, string, string, number[]][] = [
  ["מרכזי וגדול", "כותרת באמצע", "center", [20, 15, 12.5, 11]],
  ["מימין", "פשוט ונקי", "right", [17, 13.5, 12, 11]],
  ["קטן ושקט", "לספר צפוף", "right", [14, 12, 11, 10]],
];
/** The ready looks inside a heading's card: picking one sets only that heading. */
function headPresets(i: number, align: string, size: number, pick: (align: string, size: number) => void): HTMLElement {
  const grid = h("div", { class: "cards three head-presets" });
  for (const [n, sub, al, sizes] of HEAD_PRESETS) {
    const sel = align === al && size === sizes[i];
    const vis = h("div", { class: "head-vis", style: { textAlign: al === "center" ? "center" : "right", fontSize: `${sizes[i] * 0.7}px` } }, i === 0 ? "פרק א׳" : "כותרת");
    grid.append(card(n, sub, sel, () => pick(al, sizes[i]), vis));
  }
  return grid;
}

const ALIGNS: Record<string, string> = { right: "ימין", center: "מרכז", left: "שמאל" };
function headSummary(font: string, size: number, align: string, bold: boolean): string {
  // The font name is isolated so a Latin name does not pull the size out of place.
  return `${size} נק׳ · \u2068${font}\u2069 · ${ALIGNS[align] ?? align}${bold ? " · מודגשת" : ""}`;
}
/** The value of a per-level list, falling back to the book-wide one. */
function atLevel<T>(list: T[], i: number, fallback: T): T {
  return i < list.length && list[i] !== "" && list[i] !== undefined ? list[i] : fallback;
}
function levelSummary(i: number): string {
  const d = D();
  return headSummary(atLevel(d.head_fonts, i, d.head_font), d.head_sizes[i], atLevel(d.head_aligns, i, d.head_align), atLevel(d.head_bold, i, true));
}
function extraSummary(e: HeadStyle): string {
  const d = D();
  const lvl = Number(e.id.charAt(1)) || 1;
  return headSummary(e.font || d.head_font, e.size || d.head_sizes[lvl - 1], e.align || d.head_align, e.bold);
}

/** One heading in the list, like a level of the table of contents: its name
 *  and a summary of its look, and an arrow that opens its settings in the card. */
function headRow(key: string, name: string, sum: string, body: () => HTMLElement, tag = "", nameLook?: Partial<CSSStyleDeclaration>): HTMLElement {
  const open = headOpen === key;
  const head = h(
    "div",
    { class: "toc-lvl-head" },
    h(
      "button",
      {
        class: "toc-lvl-open",
        "aria-expanded": String(open),
        title: open ? "סגירת ההגדרות של הכותרת" : "פתיחת ההגדרות של הכותרת",
        onclick: () => {
          headOpen = open ? "" : key;
          draw();
        },
      },
      h("span", { class: "toc-lvl-label" },
        h("span", { class: "toc-lvl-name" }, nameLook ? h("span", { dir: "auto", style: nameLook, text: name }) : name, tag ? h("span", { class: "head-lvl-tag", text: tag }) : null),
        h("span", { class: "toc-lvl-sum", text: sum })),
      h("span", { class: "toc-lvl-chev" }, icon("next", 14)),
    ),
  );
  if (!open) return h("div", { class: "toc-lvl" }, head);
  return h("div", { class: "toc-lvl open" }, head, h("div", { class: "toc-lvl-body" }, body()));
}

/** The design of one of the four levels. */
function levelControls(i: number): HTMLElement {
  const d = D();
  const setAt = <K extends "head_aligns" | "head_fonts" | "head_bold" | "head_span">(key: K, fallback: Design[K][number], v: Design[K][number], label: string, redraw = true) => {
    const list = D()[key] as unknown[];
    const cur = [0, 1, 2, 3].map((k) => (k < list.length && list[k] !== "" ? list[k] : fallback));
    cur[i] = v;
    setD({ [key]: cur } as Partial<Design>, label, redraw);
  };
  const setNum = (key: "head_sizes" | "head_space_before" | "head_space_after", v: number, label: string) => {
    const cur = [...D()[key]];
    cur[i] = v;
    setD({ [key]: cur } as Partial<Design>, label);
    if (key === "head_sizes") refreshSummary();
  };
  const pickPreset = (al: string, size: number) => {
    const aligns = [0, 1, 2, 3].map((k) => atLevel(D().head_aligns, k, D().head_align));
    aligns[i] = al;
    const sizes = [...D().head_sizes];
    sizes[i] = size;
    setD({ head_aligns: aligns, head_sizes: sizes }, "סגנון כותרת", true);
  };
  return h("div", { class: "head-level" },
    headPresets(i, atLevel(d.head_aligns, i, d.head_align), d.head_sizes[i], pickPreset),
    fontSelect("גופן", atLevel(d.head_fonts, i, d.head_font), (v) => setAt("head_fonts", d.head_font, v, "גופן כותרת")),
    slider("גודל", 8, 40, 0.5, d.head_sizes[i], (v) => `${v} נק׳`, (v) => setNum("head_sizes", v, "גודל כותרת"), "נק׳"),
    h("div", { class: "lbl", text: "יישור" }),
    segmented([["right", "ימין"], ["center", "מרכז"], ["left", "שמאל"]], atLevel(d.head_aligns, i, d.head_align), (v) => setAt("head_aligns", d.head_align, v, "יישור כותרת")),
    toggle("מודגשת", atLevel(d.head_bold, i, true), (v) => setAt("head_bold", true, v, "הדגשת כותרת")),
    slider("רווח מעל", 0, 80, 1, d.head_space_before[i], (v) => `${v} נק׳`, (v) => setNum("head_space_before", v, "רווח כותרת"), "נק׳"),
    slider("רווח מתחת", 0, 40, 0.5, d.head_space_after[i], (v) => `${v} נק׳`, (v) => setNum("head_space_after", v, "רווח כותרת"), "נק׳"),
    withTip(toggle("לרוחב כל הטורים (טור אחד מעל הטקסט)", atLevel(d.head_span, i, i === 0), (v) => setAt("head_span", false, v, "כותרת לרוחב העמוד")), TIP.headSpan),
    i === 0 ? toggle("כל פרק מתחיל בעמוד חדש", d.chapter_new_page, (v) => setD({ chapter_new_page: v }, "פרק בעמוד חדש", true)) : null,
    ...(i === 0 && d.chapter_new_page ? chapterSide(d.chapter_side ?? "") : []),
  );
}

/** A slider moves without redrawing the panel, so the open card's summary is brought up to date by hand. */
function refreshSummary() {
  const sum = panel.querySelector(".head-lvls .toc-lvl.open .toc-lvl-sum");
  if (!sum) return;
  const extra = (D().extra_heads ?? []).find((e) => e.id === headOpen);
  sum.textContent = extra ? extraSummary(extra) : /^[0-3]$/.test(headOpen) ? levelSummary(Number(headOpen)) : sum.textContent;
}

/** On which side of the spread a chapter opens. */
function chapterSide(side: string): HTMLElement[] {
  const out: HTMLElement[] = [
    lbl("הפרק נפתח", TIP.chapterSide),
    segmented([["", "בכל עמוד"], ["left", "תמיד בצד שמאל"], ["right", "תמיד בצד ימין"]], side, (v) => setD({ chapter_side: v }, "צד פתיחת הפרק", true)),
  ];
  return out;
}

/** A new heading starts from the look of כותרת 2, as the book has it now. */
function draftHead(): HeadStyle & { level: number } {
  const d = D();
  const i = 1;
  return {
    id: "", name: "", level: i + 1, chapter: false, in_toc: true,
    font: atLevel(d.head_fonts, i, d.head_font), size: d.head_sizes[i], align: atLevel(d.head_aligns, i, d.head_align),
    bold: atLevel(d.head_bold, i, true), space_before: d.head_space_before[i], space_after: d.head_space_after[i], span: atLevel(d.head_span, i, false),
  };
}

/** The fields of a heading style of the user's own, for one being designed or one being added. */
function headStyleFields(e: HeadStyle, lvl: number, set: (patch: Partial<HeadStyle>, label: string, redraw?: boolean) => void): (HTMLElement | null)[] {
  const d = D();
  return [
    headPresets(lvl - 1, e.align || d.head_align, e.size || d.head_sizes[lvl - 1], (align, size) => set({ align, size }, "סגנון כותרת", true)),
    lvl === 1 ? toggle("פותח פרק (עמוד חדש, עיטור פרק, כותרת עליונה)", e.chapter, (v) => set({ chapter: v }, "כותרת פותחת פרק", true)) : null,
    toggle("מופיע בכותרת העליונה", e.in_toc, (v) => {
      pinToc(e.id);
      set({ in_toc: v }, "כותרת בכותרת העליונה", true);
    }),
    fontSelect("גופן", e.font || d.head_font, (v) => set({ font: v }, "גופן כותרת", true)),
    slider("גודל", 8, 40, 0.5, e.size || d.head_sizes[lvl - 1], (v) => `${v} נק׳`, (v) => set({ size: v }, "גודל כותרת"), "נק׳"),
    h("div", { class: "lbl", text: "יישור" }),
    segmented([["right", "ימין"], ["center", "מרכז"], ["left", "שמאל"]], e.align || d.head_align, (v) => set({ align: v }, "יישור כותרת", true)),
    toggle("מודגשת", e.bold, (v) => set({ bold: v }, "הדגשת כותרת", true)),
    slider("רווח מעל", 0, 80, 1, e.space_before, (v) => `${v} נק׳`, (v) => set({ space_before: v }, "רווח כותרת"), "נק׳"),
    slider("רווח מתחת", 0, 40, 0.5, e.space_after, (v) => `${v} נק׳`, (v) => set({ space_after: v }, "רווח כותרת"), "נק׳"),
    toggle("לרוחב כל הטורים (טור אחד מעל הטקסט)", e.span, (v) => set({ span: v }, "כותרת לרוחב העמוד", true)),
  ];
}

/** Keeps a heading style's place in the table of contents as it is now. Its
 *  default there follows the running-head switch, which the contents step, not
 *  this one, decides. */
function pinToc(id: string) {
  const d = D();
  if (!id || (d.toc_styles ?? []).some((t) => t.style === id)) return;
  const now = (S.st?.toc_styles ?? []).find((t) => t.style === id);
  if (now) d.toc_styles = [...(d.toc_styles ?? []), { ...now }];
}

/** The card of a heading being added, at the end of the list: its name, level
 *  and look, and a confirm that makes it and puts it in the list. */
function newHeadCard(n: HeadStyle & { level: number }): HTMLElement {
  const name = h("input", { class: "field", dir: "rtl", value: n.name, placeholder: "שם הכותרת, למשל ״שם הכותב״", "aria-label": "שם הכותרת החדשה" }) as HTMLInputElement;
  name.addEventListener("input", () => (n.name = name.value));
  const cancel = () => { newHead = null; draw(); };
  const add = async () => {
    const nm = name.value.trim();
    if (!nm) return void name.focus();
    let id: string;
    try {
      id = await mutate(call<string>("add_head_style", { name: nm, level: n.level }));
    } catch {
      return;
    }
    const e = (D().extra_heads ?? []).find((x) => x.id === id);
    if (e) {
      const { level: _l, id: _i, name: _n, ...look } = n;
      Object.assign(e, look, { chapter: n.level === 1 && n.chapter });
      setD({ extra_heads: [...D().extra_heads] }, "סגנון כותרת חדש");
    }
    newHead = null;
    headOpen = id;
    draw();
  };
  name.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter") void add();
    if (ev.key === "Escape") cancel();
  });
  if (!n.name) setTimeout(() => name.focus(), 0);
  const set = (patch: Partial<HeadStyle>, _label: string, redraw = false) => {
    Object.assign(n, patch);
    if (redraw) draw();
  };
  return h("div", { class: "toc-lvl open head-new" },
    h("div", { class: "toc-lvl-head" }, h("span", { class: "toc-lvl-open" }, h("span", { class: "toc-lvl-label" }, h("span", { class: "toc-lvl-name", text: "כותרת חדשה" })))),
    h("div", { class: "toc-lvl-body" },
      h("div", { class: "head-level" },
        h("label", { class: "lbl", text: "שם" }, name),
        h("div", { class: "lbl", text: "רמת הכותרת" }),
        segmented([["1", "1"], ["2", "2"], ["3", "3"], ["4", "4"]], String(n.level), (v) => {
          n.level = Number(v);
          n.chapter = v === "1";
          draw();
        }),
        ...headStyleFields(n, n.level, set),
        h("div", { class: "row head-new-actions" },
          h("button", { class: "pill", text: "אישור והוספה", onclick: () => void add() }),
          h("button", { class: "link small", text: "ביטול", onclick: cancel })),
      ),
    ),
  );
}

/** The design of one heading style of the user's own: its level, whether it opens a chapter and is in the contents, and its look. */
function extraHeadControls(e: HeadStyle): HTMLElement {
  const lvl = Number(e.id.charAt(1)) || 1;
  const set = (patch: Partial<HeadStyle>, label: string, redraw = false) => {
    Object.assign(e, patch);
    setD({ extra_heads: [...D().extra_heads] }, label, redraw);
    if (!redraw) refreshSummary();
  };
  const level = async (v: string) => {
    try {
      headOpen = await mutate(call<string>("set_head_level", { id: e.id, level: Number(v) }));
    } catch {
      /* reported */
    }
    draw();
  };
  const remove = async () => {
    if (!(await confirmBox(`למחוק את הסגנון ״${e.name}״? הפסקאות שבו יהפכו ל״כותרת ${lvl}״ רגילה.`, "מחק", "ביטול", true))) return;
    await mutate(call("remove_head_style", { id: e.id }));
    headOpen = "";
    draw();
  };
  return h("div", { class: "head-level" },
    h("div", { class: "lbl", text: "רמת הכותרת" }),
    segmented([["1", "1"], ["2", "2"], ["3", "3"], ["4", "4"]], String(lvl), (v) => void level(v)),
    ...headStyleFields(e, lvl, set),
    h("button", { class: "link small danger", text: "מחק את הסגנון", onclick: () => void remove() }),
  );
}

/** An ornament from the library at every chapter opening (level 1) or every heading 2, above or below the heading. */
function chapterOrnament(level: 1 | 2 = 1): HTMLElement {
  const cur = () => {
    const st = S.st!;
    return level === 2
      ? { img: st.head2_orn, pos: st.head2_orn_pos, size: st.head2_orn_size, gap: st.head2_orn_gap, group: !!st.head2_orn_group, groupN: st.head2_orn_group_n ?? 0 }
      : { img: st.chapter_orn, pos: st.chapter_orn_pos, size: st.chapter_orn_size, gap: st.chapter_orn_gap, group: !!st.chapter_orn_group, groupN: st.chapter_orn_group_n ?? 0 };
  };
  const set = async (img: LibImg | null, more: { pos?: string; size?: number; gap?: number; group?: boolean; groupN?: number } = {}, redraw = true) => {
    await mutate(call("set_chapter_ornament", { img, pos: more.pos ?? null, size: more.size ?? null, gap: more.gap ?? null, group: more.group ?? null, groupN: more.groupN ?? null, level }));
    if (redraw) draw();
  };
  // Sliders send their value once the hand rests, without redrawing the step
  // (which would take the slider from under the mouse).
  const later = debounce((more: { size?: number; gap?: number }) => void set(cur().img, more, false), 350);
  const o = cur();
  const auto = !o.size;
  return h(
    "div",
    { class: "lib-slots" },
    h("div", { class: "lbl", text: level === 2 ? "בכל כותרת 2" : "בפתיחת כל פרק (כותרת 1)" }),
    libSlot("עיטור", "ornament", o.img, (img) => set(img)),
    o.img
      ? segmented([["before", "מעל הכותרת"], ["after", "מתחת לכותרת"]], o.pos || "before", (v) => void set(o.img, { pos: v }))
      : null,
    o.img && o.pos === "after"
      ? toggle("מתחת לכל קבוצת הכותרות", o.group, (v) => void set(o.img, { group: v }))
      : null,
    o.img && o.pos === "after" && o.group ? h("div", { class: "lbl", text: "מתחת לכמה כותרות נוספות" }) : null,
    o.img && o.pos === "after" && o.group
      ? segmented([["1", "1"], ["2", "2"], ["3", "3"], ["0", "כולן"]], String(o.groupN), (v) => void set(o.img, { groupN: Number(v) }))
      : null,
    o.img ? toggle("גודל אוטומטי לפי צורת העיטור", auto, (v) => void set(o.img, { size: v ? 0 : 40 })) : null,
    o.img && !auto
      ? slider("רוחב העיטור", 5, 100, 1, o.size, (v) => `${v}%`, (v) => later({ size: v }), "% מרוחב הכותרת")
      : null,
    o.img
      ? slider("רווח בין העיטור לכותרת", 0, 48, 1, o.gap || 0, (v) => `${v} נק׳`, (v) => later({ gap: v }), "נק׳")
      : null,
  );
}

/** An ornament from the library at the end of every section (חבורה). */
function chapterEndOrnament(): HTMLElement {
  const st = S.st!;
  const set = async (img: LibImg | null, more: { level?: number; size?: number } = {}, redraw = true) => {
    await mutate(call("set_chapter_end_ornament", { img, level: more.level ?? null, size: more.size ?? null }));
    if (redraw) draw();
  };
  const later = debounce((size: number) => void set(S.st!.chapter_end_orn, { size }, false), 350);
  const cur = st.chapter_end_orn;
  const auto = !st.chapter_end_size;
  return h(
    "div",
    { class: "lib-slots" },
    h("div", { class: "lbl", text: "בסוף כל חבורה" }),
    libSlot("עיטור", "ornament", cur, (img) => set(img)),
    cur
      ? segmented([["1", "בסוף כל פרק"], ["2", "גם בסוף כל סעיף"]], String(st.chapter_end_level || 1), (v) => void set(cur, { level: Number(v) }))
      : null,
    cur ? toggle("גודל אוטומטי לפי צורת העיטור", auto, (v) => void set(cur, { size: v ? 0 : 30 })) : null,
    cur && !auto ? slider("רוחב העיטור", 5, 100, 1, st.chapter_end_size, (v) => `${v}%`, (v) => later(v), "% מרוחב הטור") : null,
  );
}

let dividerOpen = false;
let ornamentsOpen = false;

/** The ornaments at headings and at section ends, in a place of their own
 * after the divider rather than inside the heading cards. */
function ornamentsDesign(): HTMLElement {
  return h(
    "details",
    { class: "sep-more", open: ornamentsOpen, ontoggle: (e: Event) => { ornamentsOpen = (e.target as HTMLDetailsElement).open; } },
    h("summary", {}, "עיטורים בטקסט", tip(TIP.headOrnaments)),
    chapterOrnament(1),
    chapterOrnament(2),
    chapterEndOrnament(),
  );
}

/** The divider (חוצץ) page between sections: the name alone or a list of
 * all the sections with this one in full ink, a title, a frame, and what
 * goes between the names. */
function dividerDesign(): HTMLElement {
  const d = D();
  const st = S.st!;
  const setImg = async (which: "frame" | "sep", img: LibImg | null) => {
    await mutate(call("set_divider_image", { which, img }));
    draw();
  };
  const list = d.divider_mode === "list";
  const look = d.divider_look || "none";
  const framed = look !== "none" && (look !== "img" || !!st.divider_frame);
  const titleIn = h("input", { class: "field", dir: "rtl", value: d.divider_title_text ?? "", placeholder: st.cover.title || "שם הספר", "aria-label": "הכותרת שבראש החוצץ" }) as HTMLInputElement;
  titleIn.addEventListener("change", () => setD({ divider_title_text: titleIn.value.trim() }, "כותרת החוצץ"));
  return h(
    "details",
    { class: "sep-more", open: dividerOpen, ontoggle: (e: Event) => { dividerOpen = (e.target as HTMLDetailsElement).open; } },
    h("summary", {}, "חוצץ בין מדור למדור", tip(TIP.divider)),
    h("div", { class: "muted small", text: "כאן קובעים איך נראה עמוד החוצץ." }),
    h("div", { class: "lbl", text: "מה מופיע בעמוד" }),
    segmented([["name", "שם המדור לבד"], ["list", "כל המדורים, הנוכחי מודגש"]], d.divider_mode || "name", (v) => setD({ divider_mode: v }, "עיצוב החוצץ", true)),
    list ? withTip(slider("בהירות שאר המדורים", 30, 90, 1, d.divider_dim || 78, (v) => `${v}%`, (v) => setD({ divider_dim: v }, "בהירות בחוצץ"), "%"), TIP.dividerDim) : null,
    list ? toggle("גודל אוטומטי לשמות המדורים", !d.divider_list_size, (v) => setD({ divider_list_size: v ? 0 : 18 }, "גודל השמות בחוצץ", true)) : null,
    list && d.divider_list_size ? slider("גודל השמות", 8, 36, 0.5, d.divider_list_size, (v) => `${v} נק׳`, (v) => setD({ divider_list_size: v }, "גודל השמות בחוצץ"), "נק׳") : null,
    list ? h("div", { class: "lbl", text: "בין שם לשם" }) : null,
    list
      ? segmented([["line", "קו"], ["flourish", "עיטור מצויר"], ["orn", "מהספרייה"], ["none", "כלום"]], d.divider_sep || "line", (v) => {
          if (v === "orn" && !st.divider_sep_orn) return void openLibrary("ornament").then((img) => img && setImg("sep", img));
          setD({ divider_sep: v }, "עיצוב החוצץ", true);
        })
      : null,
    list && d.divider_sep === "orn" ? h("div", { class: "lib-slots" }, libSlot("עיטור בין השמות", "ornament", st.divider_sep_orn, (img) => setImg("sep", img))) : null,
    list && d.divider_sep !== "none" ? slider("רוחב הקו או העיטור", 10, 100, 1, d.divider_sep_size || 55, (v) => `${v}%`, (v) => setD({ divider_sep_size: v }, "רוחב הקו בחוצץ"), "%") : null,
    toggle("כותרת בראש העמוד", !!d.divider_title, (v) => setD({ divider_title: v }, "כותרת החוצץ", true)),
    d.divider_title ? h("label", { class: "lbl", text: "הכותרת (ריק: שם הספר)" }, titleIn) : null,
    h("div", { class: "lbl", text: "מסגרת" }),
    segmented([["none", "בלי"], ["gate", "שער"], ["soft", "עדין"], ["classic", "קלאסי"], ["rules", "קווים"], ["img", "מהספרייה"]], look, (v) => {
      if (v === "img" && !st.divider_frame) return void openLibrary("frame", false, "gate").then((img) => img && setImg("frame", img));
      setD({ divider_look: v }, "מסגרת החוצץ", true);
    }),
    look === "img" ? h("div", { class: "lib-slots" }, libSlot("מסגרת או שער", "frame", st.divider_frame, (img) => setImg("frame", img)), h("div", { class: "muted small", text: "בספריית כתר הספר, בלשוניות ״שערים״ ו״מסגרות״." })) : null,
    framed ? slider("רוחב המסגרת", 40, 100, 1, d.divider_frame_width || 100, (v) => `${v}%`, (v) => setD({ divider_frame_width: v }, "רוחב מסגרת החוצץ"), "% מרוחב הטקסט") : null,
    framed ? toggle("המסגרת יורדת עד קצה הדף (כמו לשונית)", !!d.divider_bleed, (v) => setD({ divider_bleed: v }, "מסגרת החוצץ", true)) : null,
  );
}

// 5. notes
function stepNotes(b: HTMLElement) {
  const d = D();
  const mk = h("div", { class: "cards three" });
  for (const [v, n, ex] of [["digits", "ספרות", "1 2 3"], ["hebrew", "אותיות", "א ב ג"]] as const) mk.append(card(n, ex, d.note_marker === v, () => setD({ note_marker: v }, "סימון הערות", true)));
  b.append(
    h("div", { class: "lbl", text: "סימון ההערות" }), mk,
    lbl("המספור מתחיל מחדש", TIP.noteRestart),
    segmented([["page", "בכל עמוד"], ["chapter", "בכל פרק"], ["book", "בלי, רציף"]], d.note_restart, (v) => setD({ note_restart: v }, "מספור הערות", true)),
    slider("גודל אותיות בהערות", 7, 12, 0.5, d.note_size, (v) => `${v} נק׳`, (v) => setD({ note_size: v, note_leading: round1(v * 1.28) }, "גודל הערות"), "נק׳"),
    withTip(toggle("מספר ההערה בגודל מלא, מודגש ועם נקודה (א.)", d.note_marker_inline, (v) => setD({ note_marker_inline: v }, "סימון הערות", true)), TIP.noteInline),
    withTip(slider("רווח בין הערות", 0, 12, 0.5, d.note_space ?? 0, (v) => `${v} נק׳`, (v) => setD({ note_space: v }, "רווח בין הערות"), "נק׳"), TIP.noteSpace),
    lbl("גובה מרבי להערות", TIP.noteMax),
    segmented([["none", "ללא הגבלה"], ["70", "70%"], ["60", "60%"], ["50", "50%"], ["40", "40%"]], d.note_max || "none", (v) => setD({ note_max: v }, "גובה ההערות", true)),
    withTip(slider("רווח בין הטקסט לקו ההפרדה", 0, 30, 0.5, d.note_gap, (v) => `${v} נק׳`, (v) => setD({ note_gap: v }, "רווח מעל הערות"), "נק׳"), TIP.noteGap),
    noteSeparator(),
    note2Box(),
  );
}

/** The second stream of notes (sources): its numbers, letters and separator. */
function note2Box(): HTMLElement {
  const n = D().note2;
  const set = (patch: Partial<Note2>, label: string, redraw = false) => setD({ note2: { ...D().note2, ...patch } }, label, redraw);
  const mk = h("div", { class: "cards three" });
  for (const [v, name, ex] of [["digits", "ספרות", "1 2 3"], ["hebrew", "אותיות", "א ב ג"]] as const) mk.append(card(name, ex, n.marker === v, () => set({ marker: v }, "סימון המקורות", true)));
  return h("div", { class: "sep-box note2-box" },
    lbl("הערות מקורות (זרם שני)", TIP.note2),
    h("div", { class: "lbl", text: "סימון" }), mk,
    h("div", { class: "lbl", text: "המספור מתחיל מחדש" }),
    segmented([["page", "בכל עמוד"], ["chapter", "בכל פרק"], ["book", "בלי, רציף"]], n.restart, (v) => set({ restart: v }, "מספור המקורות", true)),
    slider("גודל אותיות", 6, 12, 0.5, n.size, (v) => `${v} נק׳`, (v) => set({ size: v, leading: round1(v * 1.28) }, "גודל המקורות"), "נק׳"),
    toggle("הסימן בגודל מלא, מודגש ועם נקודה (א.)", n.marker_inline, (v) => set({ marker_inline: v }, "סימון המקורות", true)),
    noteSeparator(true),
  );
}

// The separator above the notes: ready-made kinds, then each part of it.

type Sep = Pick<Design, "note_sep_line" | "note_sep_pos" | "note_rule_ratio" | "note_sep_weight" | "note_sep_mid" | "note_sep_text" | "note_sep_ends">;

const SEP_KINDS: [string, string, Partial<Sep>, "mid" | "side" | null][] = [
  ["short", "קו קצר מימין", { note_sep_line: "single", note_sep_pos: "right", note_rule_ratio: 0.25, note_sep_mid: "none", note_sep_ends: "none" }, null],
  ["diamond", "קו עם מעוין", { note_sep_line: "single", note_sep_pos: "center", note_rule_ratio: 0.6, note_sep_mid: "diamond", note_sep_ends: "none" }, null],
  ["full", "קו לכל הרוחב", { note_sep_line: "single", note_sep_pos: "center", note_rule_ratio: 1, note_sep_mid: "none", note_sep_ends: "none" }, null],
  ["double", "קו כפול", { note_sep_line: "double", note_sep_pos: "right", note_rule_ratio: 0.3, note_sep_mid: "none", note_sep_ends: "none" }, null],
  ["thickthin", "עבה ודק", { note_sep_line: "thickthin", note_sep_pos: "center", note_rule_ratio: 0.5, note_sep_mid: "none", note_sep_ends: "none" }, null],
  ["dotted", "נקודות ומעוינים", { note_sep_line: "dotted", note_sep_pos: "center", note_rule_ratio: 0.5, note_sep_mid: "three", note_sep_ends: "diamond" }, null],
  ["text", "מילים באמצע", { note_sep_line: "single", note_sep_pos: "center", note_rule_ratio: 0.7, note_sep_mid: "text", note_sep_ends: "none" }, null],
  ["three", "שלושה מעוינים", { note_sep_line: "none", note_sep_pos: "center", note_rule_ratio: 0.3, note_sep_mid: "three", note_sep_ends: "none" }, null],
  ["orn", "עיטור באמצע", { note_sep_line: "single", note_sep_pos: "center", note_rule_ratio: 0.6, note_sep_mid: "orn", note_sep_ends: "none" }, "mid"],
  ["sides", "עיטורים בצדדים", { note_sep_line: "single", note_sep_pos: "center", note_rule_ratio: 0.8, note_sep_mid: "none", note_sep_ends: "orn" }, "side"],
  ["half", "קו וחצי עיטור", { note_sep_line: "single", note_sep_pos: "right", note_rule_ratio: 0.3, note_sep_mid: "none", note_sep_ends: "orn1" }, "side"],
  ["halfonly", "חצי עיטור בלבד", { note_sep_line: "none", note_sep_pos: "right", note_rule_ratio: 0.2, note_sep_mid: "none", note_sep_ends: "orn1" }, "side"],
  ["none", "בלי קו", { note_sep_line: "none", note_sep_pos: "center", note_rule_ratio: 0.3, note_sep_mid: "none", note_sep_ends: "none" }, null],
];

/** A small drawing of a separator, as close to the page as a sketch can be. */
function sepSketch(s: Sep, w = 120, hgt = 22): SVGElement {
  const NS = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", `0 0 ${w} ${hgt}`);
  svg.setAttribute("class", "sep-sketch");
  const add = (tag: string, at: Record<string, string | number>, text?: string) => {
    const e = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(at)) e.setAttribute(k, String(v));
    if (text) e.textContent = text;
    svg.append(e);
  };
  const cy = hgt / 2;
  const wt = Math.max(0.6, Math.min(3, s.note_sep_weight * 1.6));
  const len = Math.max(0.15, Math.min(1, s.note_rule_ratio)) * (w - 8);
  const x1 = s.note_sep_pos === "left" ? 4 : s.note_sep_pos === "center" ? (w - len) / 2 : w - 4 - len;
  const x2 = x1 + len;
  const mid = (x1 + x2) / 2;
  const sh = 3 + wt;
  const diamond = (cx: number, r: number, open = false) =>
    add("path", { d: `M${cx} ${cy - r}L${cx + r} ${cy}L${cx} ${cy + r}L${cx - r} ${cy}Z` + (open ? `M${cx} ${cy - r / 2}L${cx - r / 2} ${cy}L${cx} ${cy + r / 2}L${cx + r / 2} ${cy}Z` : ""), "fill-rule": "evenodd" });
  const words = s.note_sep_text.trim() || "הערות";
  let gm = 0;
  switch (s.note_sep_mid) {
    case "diamond": diamond(mid, sh); gm = 2 * sh + 5; break;
    case "diamond_open": diamond(mid, sh, true); gm = 2 * sh + 5; break;
    case "dot": add("circle", { cx: mid, cy, r: sh * 0.6 }); gm = sh + 5; break;
    case "three": for (const k of [-1, 0, 1]) diamond(mid + k * sh * 1.8, sh * 0.6); gm = sh * 5.4 + 5; break;
    case "text": add("text", { x: mid, y: cy + 3.5, "text-anchor": "middle", "font-size": 10 }, words); gm = Math.min(len - 10, words.length * 5.2 + 8); break;
    case "orn": add("text", { x: mid, y: cy + 4.5, "text-anchor": "middle", "font-size": 13 }, "❦"); gm = 18; break;
  }
  let ge = 0;
  switch (s.note_sep_ends) {
    case "diamond": diamond(x1 + sh * 0.8, sh * 0.8); diamond(x2 - sh * 0.8, sh * 0.8); ge = sh * 1.6 + 3; break;
    case "dot": add("circle", { cx: x1 + sh * 0.5, cy, r: sh * 0.5 }); add("circle", { cx: x2 - sh * 0.5, cy, r: sh * 0.5 }); ge = sh + 3; break;
    case "orn1":
      // The free end: the left one, unless the line starts at the left.
      if (s.note_sep_pos === "left") add("text", { x: x2 - 6, y: cy + 4.5, "text-anchor": "middle", "font-size": 13 }, "❧");
      else add("text", { x: x1 + 6, y: cy + 4.5, "text-anchor": "middle", "font-size": 13, transform: `matrix(-1 0 0 1 ${2 * (x1 + 6)} 0)` }, "❧");
      ge = 15;
      break;
    case "orn":
      add("text", { x: x2 - 6, y: cy + 4.5, "text-anchor": "middle", "font-size": 13 }, "❧");
      add("text", { x: x1 + 6, y: cy + 4.5, "text-anchor": "middle", "font-size": 13, transform: `matrix(-1 0 0 1 ${2 * (x1 + 6)} 0)` }, "❧");
      ge = 15;
      break;
  }
  const seg = (a: number, b: number) => {
    if (b - a < 1) return;
    const bar = (y: number, t: number) => add("rect", { x: a, y, width: b - a, height: t });
    switch (s.note_sep_line) {
      case "single": bar(cy - wt / 2, wt); break;
      case "double": bar(cy - 2 * wt, wt); bar(cy + wt, wt); break;
      case "thickthin": bar(cy - 2.2 * wt, wt * 2.2); bar(cy + 1.2 * wt, wt); break;
      case "thinthick": bar(cy - 2.2 * wt, wt); bar(cy - 0.2 * wt, wt * 2.2); break;
      case "dotted": for (let x = a + 1; x <= b - 1; x += 3.5) add("circle", { cx: x, cy, r: Math.max(0.6, wt * 0.6) }); break;
    }
  };
  if (gm > 0) {
    seg(x1 + ge, mid - gm / 2);
    seg(mid + gm / 2, x2 - ge);
  } else seg(x1 + ge, x2 - ge);
  return svg;
}

function sepOf(d: Design): Sep {
  return { note_sep_line: d.note_sep_line, note_sep_pos: d.note_sep_pos, note_rule_ratio: d.note_rule_ratio, note_sep_weight: d.note_sep_weight, note_sep_mid: d.note_sep_mid, note_sep_text: d.note_sep_text, note_sep_ends: d.note_sep_ends };
}

/** The separator being designed: the footnotes' (`stream2` false) or the sources'. */
interface SepTarget {
  cur: Sep & { note_sep_orn_size: number };
  set: (patch: Partial<Sep & { note_sep_orn_size: number }>, label: string, redraw?: boolean) => void;
  orn: LibImg | null;
  side: LibImg | null;
  stream2: boolean;
  open: { v: boolean };
  all: { v: boolean };
}

const SEP_KEYS: [keyof NoteSep, keyof (Sep & { note_sep_orn_size: number })][] = [
  ["line", "note_sep_line"], ["pos", "note_sep_pos"], ["ratio", "note_rule_ratio"], ["weight", "note_sep_weight"],
  ["mid", "note_sep_mid"], ["text", "note_sep_text"], ["ends", "note_sep_ends"], ["orn_size", "note_sep_orn_size"],
];

function sepTarget(stream2: boolean): SepTarget {
  const d = D();
  const st = S.st!;
  if (!stream2) {
    return { cur: { ...sepOf(d), note_sep_orn_size: d.note_sep_orn_size }, set: (p, l, r) => setD(p, l, r), orn: st.note_sep_orn, side: st.note_sep_side_orn, stream2, open: sepOpen, all: sepAll };
  }
  const n = d.note2.sep;
  const cur = Object.fromEntries(SEP_KEYS.map(([a, b]) => [b, n[a]])) as SepTarget["cur"];
  const set = (p: Partial<SepTarget["cur"]>, l: string, r?: boolean) => {
    const sep: NoteSep = { ...D().note2.sep };
    for (const [a, b] of SEP_KEYS) if (b in p) (sep as unknown as Record<string, unknown>)[a] = p[b];
    setD({ note2: { ...D().note2, sep } }, l, r);
  };
  return { cur, set, orn: st.note2_sep_orn, side: st.note2_sep_side_orn, stream2, open: sep2Open, all: sep2All };
}

function noteSeparator(stream2 = false): HTMLElement {
  const t = sepTarget(stream2);
  const c = t.cur;
  const cur: Sep = c;
  const setOrn = async (side: boolean, img: LibImg | null) => {
    await mutate(call("set_note_sep_ornament", { img, side, stream2 }));
    draw();
  };
  const pickOrn = async (side: boolean, half = false) => {
    const img = await openLibrary("ornament", false, half ? "half" : undefined);
    if (img) await setOrn(side, img);
    return !!img;
  };
  const kindCard = (i: number) => {
    const [, name, patch, orn] = SEP_KINDS[i];
    const look = { ...cur, ...patch } as Sep;
    const same = (Object.keys(patch) as (keyof Sep)[]).every((k) => cur[k] === patch[k]);
    return card(name, "", same, async () => {
      const need = (orn === "mid" && !t.orn) || (orn === "side" && !t.side);
      if (need && !(await pickOrn(orn === "side", patch.note_sep_ends === "orn1"))) return;
      t.set({ ...patch, note_sep_text: patch.note_sep_mid === "text" && !c.note_sep_text.trim() ? (stream2 ? "מקורות" : "הערות") : c.note_sep_text }, "קו ההערות", true);
    }, sepSketch(look));
  };
  const at = SEP_KINDS.findIndex(([, , patch]) => (Object.keys(patch) as (keyof Sep)[]).every((k) => cur[k] === patch[k]));
  const kinds = foldedCards("sep-cards", SEP_KINDS.length, at, "עיטורים נוספים…", t.all, kindCard, () => card("התאמה אישית", "", true, () => { t.open.v = true; draw(); }, sepSketch(cur)));
  const later = debounce((patch: Partial<SepTarget["cur"]>) => t.set(patch, "קו ההערות"), 300);
  const textIn = h("input", { class: "field", type: "text", dir: "rtl", value: c.note_sep_text, placeholder: stream2 ? "למשל: מקורות" : "למשל: הערות", "aria-label": "המילים באמצע הקו" }) as HTMLInputElement;
  textIn.addEventListener("input", () => later({ note_sep_text: textIn.value }));
  const usesOrn = c.note_sep_mid === "orn" || c.note_sep_ends === "orn" || c.note_sep_ends === "orn1";
  return h(
    "div",
    { class: "sep-box" },
    stream2 ? h("div", { class: "lbl", text: "קו ההפרדה מעל המקורות" }) : lbl("קו ההפרדה מעל ההערות", TIP.noteSep),
    kinds,
    h("details", { class: "sep-more", open: t.open.v, ontoggle: (e: Event) => { t.open.v = (e.target as HTMLDetailsElement).open; } },
      h("summary", { text: "התאמה אישית" }),
      h("div", { class: "lbl", text: "הקו" }),
      segmented([["single", "קו"], ["double", "כפול"], ["thickthin", "עבה ודק"], ["thinthick", "דק ועבה"], ["dotted", "נקודות"], ["none", "בלי"]], c.note_sep_line, (v) => t.set({ note_sep_line: v }, "קו ההערות", true)),
      h("div", { class: "lbl", text: "מיקום" }),
      segmented([["right", "ימין"], ["center", "מרכז"], ["left", "שמאל"]], c.note_sep_pos, (v) => t.set({ note_sep_pos: v }, "קו ההערות", true)),
      slider("אורך הקו", 0.1, 1, 0.05, c.note_rule_ratio, (v) => `${Math.round(v * 100)}%`, (v) => t.set({ note_rule_ratio: v }, "קו הערות")),
      slider("עובי הקו", 0.2, 2, 0.1, c.note_sep_weight, (v) => `${v} נק׳`, (v) => t.set({ note_sep_weight: v }, "עובי קו ההערות"), "נק׳"),
      h("div", { class: "lbl", text: "באמצע הקו" }),
      segmented([["none", "כלום"], ["diamond", "◆"], ["diamond_open", "◈"], ["dot", "●"], ["three", "◆◆◆"], ["text", "מילים"], ["orn", "עיטור"]], c.note_sep_mid, (v) => {
        if (v === "orn" && !t.orn) return void pickOrn(false);
        t.set({ note_sep_mid: v, note_sep_text: v === "text" && !c.note_sep_text.trim() ? (stream2 ? "מקורות" : "הערות") : c.note_sep_text }, "קו ההערות", true);
      }),
      c.note_sep_mid === "text" ? h("label", { class: "lbl", text: "המילים" }, textIn) : null,
      c.note_sep_mid === "orn" ? h("div", { class: "lib-slots" }, libSlot("עיטור באמצע", "ornament", t.orn, (img) => setOrn(false, img))) : null,
      h("div", { class: "lbl", text: "בקצוות הקו" }),
      segmented([["none", "כלום"], ["diamond", "◆"], ["dot", "●"], ["orn", "עיטורים"], ["orn1", "חצי עיטור"]], c.note_sep_ends, (v) => {
        if ((v === "orn" || v === "orn1") && !t.side) {
          return void pickOrn(true, v === "orn1").then((ok) => ok && t.set({ note_sep_ends: v }, "קו ההערות", true));
        }
        t.set({ note_sep_ends: v }, "קו ההערות", true);
      }),
      c.note_sep_ends === "orn"
        ? h("div", { class: "lib-slots" }, libSlot("עיטור בצדדים", "ornament", t.side, (img) => setOrn(true, img)), h("div", { class: "muted small", text: "העיטור שבצד שמאל מוצג בהיפוך, כמו בבבואה." }))
        : c.note_sep_ends === "orn1"
        ? h("div", { class: "lib-slots" }, libSlot("חצי עיטור בקצה הקו", "ornament", t.side, (img) => setOrn(true, img)), h("div", { class: "muted small", text: "בספריית כתר הספר, בלשונית ״לקו ההערות״. הוא נמשך מקצה הקו, בצד שאינו צמוד לשוליים." }))
        : null,
      usesOrn ? slider("גובה העיטור", 4, 40, 1, c.note_sep_orn_size, (v) => `${v} נק׳`, (v) => t.set({ note_sep_orn_size: v }, "גודל עיטור בקו ההערות"), "נק׳") : null,
    ),
  );
}

const sepOpen = { v: false };
const sepAll = { v: false };
const sep2Open = { v: false };
const sep2All = { v: false };

// 6. cover
function stepCover(b: HTMLElement) {
  b.append(h("p", { class: "muted small", text: "הפרטים מופיעים בשער, בכותרת העליונה ובמאפייני ה-PDF." }), coverForm());
}

// 7. table of contents
function stepToc(b: HTMLElement) {
  const d = D();
  const tocPart = S.st!.parts.find((p) => p.kind === "toc");
  b.append(
    toggle("ספר עם תוכן עניינים", !!tocPart && !tocPart.hidden, async (v) => {
      if (tocPart) await mutate(call("update_part", { id: tocPart.id, patch: { hidden: !v } }));
      else if (v) await mutate(call("add_part", { kind: "toc", after: S.st!.parts[1]?.id ?? null }));
    }),
    lbl("מחבר בין כותרת למספר", TIP.tocLeader),
    segmented([["dots", "נקודות"], ["line", "קו"], ["none", "בלי"]], d.toc_leader, (v) => setD({ toc_leader: v }, "מחבר בתוכן", true)),
    fontOrBody("גופן השורות", d.toc_font, (v) => setD({ toc_font: v }, "גופן תוכן העניינים", true)),
    tocTitle(),
    tocStyles(),
    h("div", { class: "lbl" }, "מפתח עניינים", tip("מפתח בסוף הספר שנבנה אוטומטית, עם מספרי העמודים של כל ערך. מסמנים מילים בטקסט ובוחרים ״הוסף למפתח״ בלחיצה ימנית, ומנהלים את הערכים בחלק ״מפתח עניינים״ שברשימת החלקים.")),
    toggle("ספר עם מפתח עניינים", !!S.st!.parts.find((p) => p.kind === "index" && p.auto && !p.index_list && !p.hidden), (v) => void setIndexPart(v).then(draw)),
    h("div", { class: "lbl" }, "מפתח מקורות", tip("מפתח שנבנה ממראי המקומות שבסוגריים בטקסט, כמו (בראשית א, ג) או (שבת כא ע״א), מסודר לפי סדר הספרים, הפרקים והפסוקים. משם אפשר גם לבדוק את המקורות מול אוצריא.")),
    toggle("ספר עם מפתח מקורות", !!S.st!.parts.find((p) => p.kind === "index" && p.auto && p.index_list === "sources" && !p.hidden), (v) => void setSourcesPart(v).then(draw)),
    ...(S.st!.parts.some((p) => p.kind === "index" && p.auto && p.index_list === "sources" && !p.hidden)
      ? [h(
          "div",
          {},
          h("div", { class: "lbl", text: "שמות הספרים במפתח המקורות" }),
          fontSelect("גופן", D().index_book_font || D().head_font || D().body_font, (v) => setD({ index_book_font: v === (D().head_font || D().body_font) ? "" : v }, "גופן הספרים במפתח המקורות", true)),
          toggle("מודגש", D().index_book_bold, (v) => setD({ index_book_bold: v }, "הדגשת הספרים במפתח המקורות", true)),
          slider("גודל", 6, 30, 0.5, D().index_book_size || Math.round(D().body_size * 2.2) / 2, (v) => `${v} נק׳`, (v) => setD({ index_book_size: v }, "גודל הספרים במפתח המקורות"), "נק׳"),
        )]
      : []),
  );
}

/** The words at the head of the table of contents, their size, and an
 * ornament from the library under them. */
function tocTitle(): HTMLElement {
  const d = D();
  const st = S.st!;
  const title = h("input", { class: "field", dir: "rtl", value: d.toc_title, placeholder: "תוכן העניינים", "aria-label": "כותרת תוכן העניינים" }) as HTMLInputElement;
  title.addEventListener("change", () => setD({ toc_title: title.value.trim() }, "כותרת תוכן העניינים"));
  const setOrn = async (img: LibImg | null, size: number | null = null, redraw = true) => {
    await mutate(call("set_toc_ornament", { img, size }));
    if (redraw) draw();
  };
  const later = debounce((size: number) => void setOrn(S.st!.toc_orn, size, false), 350);
  const auto = !st.toc_orn_size;
  return h(
    "div",
    { class: "lib-slots" },
    h("div", { class: "lbl", text: "כותרת התוכן" }),
    title,
    fontOrBody("גופן הכותרת", d.toc_title_font, (v) => setD({ toc_title_font: v }, "גופן כותרת התוכן", true), "כמו גופן הכותרות", d.head_font),
    slider("גודל", 10, 40, 0.5, d.toc_title_size || 20, (v) => `${v} נק׳`, (v) => setD({ toc_title_size: v }, "גודל כותרת התוכן"), "נק׳"),
    libSlot("עיטור מתחת לכותרת", "ornament", st.toc_orn, (img) => setOrn(img)),
    st.toc_orn ? toggle("גודל אוטומטי לפי צורת העיטור", auto, (v) => void setOrn(st.toc_orn, v ? 0 : 40)) : null,
    st.toc_orn && !auto ? slider("רוחב העיטור", 5, 100, 1, st.toc_orn_size, (v) => `${v}%`, (v) => later(v), "% מרוחב העמוד") : null,
  );
}

let tocStyleOpen = "";

/** Which heading styles show in the table of contents, and how: with the
 * leader and page number or alone, size, weight, and an author's name set
 * over the title it follows. */
function tocStyles(): HTMLElement {
  const st = S.st!;
  const d = D();
  // A style of the user's own (from Word) is named by its level too, so it
  // is clear where it stands beside כותרת 1 to כותרת 4.
  const name = (id: string) => {
    const s = st.styles.find((x) => x.id === id);
    if (!s) return id;
    return /^h[1-4]$/.test(id) || !s.level ? s.name : `${s.name} (רמת כותרת ${s.level})`;
  };
  const set = async (t: TocStyle, patch: Partial<TocStyle>, redraw = true) => {
    await mutate(call("set_toc_style", { style: t.style, patch }));
    if (redraw) draw();
  };
  const later = debounce((t: TocStyle, patch: Partial<TocStyle>) => void set(t, patch, false), 300);
  // The levels are one continuous list, each row like a design step: a switch and the level's
  // name on the right, a summary of its look under the name, and an arrow
  // on the left that opens its settings inside the card.
  const row = (t: TocStyle) => {
    const open = tocStyleOpen === t.style && t.show;
    const sw = h("input", { type: "checkbox", checked: t.show, "aria-label": `${name(t.style)} בתוכן העניינים` }) as HTMLInputElement;
    sw.addEventListener("change", () => {
      if (sw.checked) tocStyleOpen = t.style;
      void set(t, { show: sw.checked });
    });
    const sum = t.show ? `${t.page ? "עם מספר עמוד" : "בלי מספר עמוד"} · ${t.size || d.body_size} נק׳${t.bold ? " · מודגש" : ""}` : "לא מופיע בתוכן";
    const head = h(
      "div",
      { class: "toc-lvl-head" },
      sw,
      h(
        "button",
        {
          class: "toc-lvl-open",
          "aria-expanded": String(open),
          disabled: !t.show,
          title: t.show ? (open ? "סגירת ההגדרות של הרמה" : "פתיחת ההגדרות של הרמה") : "",
          onclick: () => {
            tocStyleOpen = open ? "" : t.style;
            draw();
          },
        },
        h("span", { class: "toc-lvl-label" }, h("span", { class: "toc-lvl-name", text: name(t.style) }), h("span", { class: "toc-lvl-sum", text: sum })),
        t.show ? h("span", { class: "toc-lvl-chev" }, icon("next", 14)) : null,
      ),
    );
    if (!open) return h("div", { class: `toc-lvl${t.show ? "" : " off"}` }, head);
    return h(
      "div",
      { class: "toc-lvl open" },
      head,
      h(
        "div",
        { class: "toc-lvl-body" },
        segmented([["page", "עם נקודות ומספר עמוד"], ["plain", "בלי מספר עמוד"]], t.page ? "page" : "plain", (v) => void set(t, { page: v === "page" })),
        slider("גודל", 6, 30, 0.5, t.size || d.body_size, (v) => `${v} נק׳`, (v) => later(t, { size: v }), "נק׳"),
        toggle("מודגש", t.bold, (v) => void set(t, { bold: v })),
        slider("הזחה מימין", 0, 80, 1, t.indent >= 0 ? t.indent : 14 * ((st.styles.find((s) => s.id === t.style)?.level ?? 1) - 1), (v) => `${v} נק׳`, (v) => later(t, { indent: v }), "נק׳"),
      ),
    );
  };
  return h(
    "div",
    { class: "lib-slots" },
    lbl("מה מופיע בתוכן ואיך", TIP.tocStyles),
    h("div", { class: "toc-lvls" }, ...st.toc_styles.map(row)),
  );
}

// ---------------------------------------------------------------- settings

type Field =
  | { k: keyof Design; label: string; t: "len" | "pt" | "num" | "bool" | "text"; min?: number; max?: number; step?: number }
  | { k: keyof Design; label: string; t: "select"; opts: [string, string][] }
  | { k: keyof Design; label: string; t: "font" };

const GROUPS: [string, string, Field[]][] = [
  ["page", "עמוד", [
    { k: "page_w", label: "רוחב", t: "len" }, { k: "page_h", label: "גובה", t: "len" },
    { k: "margin_top", label: "שוליים עליונים", t: "len" }, { k: "margin_bottom", label: "שוליים תחתונים", t: "len" },
    { k: "margin_inner", label: "שוליים פנימיים (צד הכריכה)", t: "len" }, { k: "margin_outer", label: "שוליים חיצוניים", t: "len" },
    { k: "columns", label: "טורים בגוף הספר", t: "num", min: 1, max: 4, step: 1 }, { k: "gutter_mm", label: "מרווח בין טורים", t: "len" },
    { k: "column_rule", label: "קו בין טורים", t: "bool" },
    { k: "binding_right", label: "כריכה מימין (ספר עברי: זוגי מימין)", t: "bool" },
  ]],
  ["text", "גופנים וטקסט", [
    { k: "body_font", label: "גופן הטקסט", t: "font" }, { k: "body_size", label: "גודל אותיות", t: "pt", min: 6, max: 30, step: 0.5 },
    { k: "leading", label: "גובה שורה", t: "pt", min: 6, max: 50, step: 0.5 }, { k: "indent", label: "הזחת שורה ראשונה", t: "pt", min: 0, max: 60, step: 1 },
    { k: "para_space", label: "מרווח בין פסקאות", t: "pt", min: 0, max: 40, step: 0.5 },
    { k: "align", label: "יישור", t: "select", opts: [["justify", "מיושר"], ["right", "לימין"]] },
  ]],
  ["heads", "כותרות", [
    { k: "head_font", label: "גופן כותרות", t: "font" },
    { k: "head_align", label: "יישור כותרות", t: "select", opts: [["center", "מרכז"], ["right", "ימין"]] },
    { k: "chapter_new_page", label: "פרק בעמוד חדש", t: "bool" },
    { k: "chapter_side", label: "הפרק נפתח", t: "select", opts: [["", "בכל עמוד"], ["left", "תמיד בצד שמאל"], ["right", "תמיד בצד ימין"]] },
    { k: "opening", label: "מילה ראשונה בפסקה", t: "select", opts: [["off", "רגילה"], ["bold", "מודגשת"], ["window", "מודגשת עם חלון ריק מתחתיה"]] },
    { k: "opening_scope", label: "באילו פסקאות", t: "select", opts: [["all", "בכל פסקה"], ["heading", "אחרי כותרת"]] },
    { k: "opening_size", label: "גודל המילה הראשונה (0 = אוטומטי)", t: "pt", min: 0, max: 60, step: 1 },
    { k: "dropcap_lines", label: "אורך החלון בשורות (כולל השורה הראשונה)", t: "num", min: 2, max: 5, step: 1 },
    { k: "dropcap_words", label: "מילים מודגשות (בפתיח מודגש)", t: "num", min: 1, max: 3, step: 1 },
    { k: "last_line_center", label: "שורה אחרונה בפסקה ממורכזת", t: "bool" },
    { k: "par_numbers", label: "מספור פסקאות", t: "select", opts: [["off", "בלי"], ["hebrew", "אותיות"], ["digits", "ספרות"]] },
    { k: "par_number_form", label: "צורת מספר הפסקה", t: "select", opts: [["dot", "א."], ["paren", "(א)"], ["plain", "א"]] },
    { k: "par_number_restart", label: "מספור הפסקאות מתחיל מחדש", t: "select", opts: [["chapter", "בכל פרק"], ["heading", "אחרי כל כותרת"], ["book", "בלי, רציף"]] },
    { k: "par_number_bold", label: "מספר הפסקה מודגש", t: "bool" },
    { k: "par_number_scope", label: "אילו פסקאות ממוספרות", t: "select", opts: [["all", "כל הפסקאות"], ["marked", "רק פסקאות שסימנתי"]] },
  ]],
  ["notes", "הערות שוליים", [
    { k: "note_size", label: "גודל אותיות", t: "pt", min: 6, max: 14, step: 0.5 }, { k: "note_leading", label: "גובה שורה", t: "pt", min: 6, max: 20, step: 0.5 },
    { k: "note_marker", label: "סימון", t: "select", opts: [["digits", "ספרות"], ["hebrew", "אותיות עבריות"]] },
    { k: "note_marker_inline", label: "מספר ההערה בגודל מלא, מודגש ועם נקודה", t: "bool" },
    { k: "note_restart", label: "מתחיל מחדש", t: "select", opts: [["page", "בכל עמוד"], ["chapter", "בכל פרק"], ["book", "בלי"]] },
    { k: "note_rule_ratio", label: "אורך קו ההפרדה (חלק מהרוחב)", t: "num", min: 0.1, max: 1, step: 0.05 },
    { k: "note_sep_line", label: "סוג קו ההפרדה", t: "select", opts: [["single", "קו"], ["double", "כפול"], ["thickthin", "עבה ודק"], ["thinthick", "דק ועבה"], ["dotted", "נקודות"], ["none", "בלי קו"]] },
    { k: "note_sep_pos", label: "מיקום קו ההפרדה", t: "select", opts: [["right", "ימין"], ["center", "מרכז"], ["left", "שמאל"]] },
    { k: "note_sep_weight", label: "עובי קו ההפרדה", t: "pt", min: 0.2, max: 4, step: 0.1 },
    { k: "note_sep_mid", label: "באמצע הקו", t: "select", opts: [["none", "כלום"], ["diamond", "מעוין"], ["diamond_open", "מעוין חלול"], ["dot", "נקודה"], ["three", "שלושה מעוינים"], ["text", "מילים"], ["orn", "עיטור מהספרייה"]] },
    { k: "note_sep_text", label: "המילים באמצע הקו", t: "text" },
    { k: "note_sep_ends", label: "בקצוות הקו", t: "select", opts: [["none", "כלום"], ["diamond", "מעוין"], ["dot", "נקודה"], ["orn", "עיטור מהספרייה"]] },
    { k: "note_sep_orn_size", label: "גובה העיטור בקו", t: "pt", min: 4, max: 60, step: 1 },
    { k: "note_gap", label: "רווח בין הטקסט לקו ההפרדה", t: "pt", min: 0, max: 40, step: 0.5 },
    { k: "note_space", label: "רווח בין הערות", t: "pt", min: 0, max: 12, step: 0.5 },
    { k: "note_allow_split", label: "הערה יכולה לגלוש לעמוד הבא", t: "bool" },
    { k: "note_max", label: "גובה מרבי להערות", t: "select", opts: [["none", "ללא הגבלה"], ["70", "70%"], ["60", "60%"], ["50", "50%"], ["40", "40%"]] },
  ]],
  ["header", "כותרת עליונה ומספור", [
    { k: "header_on", label: "כותרת עליונה", t: "bool" },
    { k: "header_recto", label: "בעמוד ימני", t: "select", opts: HEAD_KINDS },
    { k: "header_right_tpl", label: "תבנית לעמוד ימני", t: "text" },
    { k: "header_verso", label: "בעמוד שמאלי", t: "select", opts: HEAD_KINDS },
    { k: "header_left_tpl", label: "תבנית לעמוד שמאלי", t: "text" },
    { k: "header_rule", label: "קו מתחת לכותרת", t: "bool" },
    { k: "header_leader", label: "קו מילוי בין הכותרת למספר העמוד", t: "bool" },
    { k: "folio", label: "מיקום מספר העמוד", t: "select", opts: [["outer", "חיצוני"], ["center", "מרכז"], ["inner", "פנימי"], ["none", "בלי"]] },
    { k: "folio_bottom", label: "מספר העמוד בתחתית", t: "bool" },
    { k: "folio_marks", label: "גרש וגרשיים במספרי העמודים (י״ב)", t: "bool" },
  ]],
  ["toc", "תוכן עניינים", [
    { k: "toc_leader", label: "מחבר", t: "select", opts: [["dots", "נקודות"], ["line", "קו"], ["none", "בלי"]] },
  ]],
  ["rules", "כללי עימוד", [
    { k: "profile", label: "פרופיל", t: "select", opts: [["strict", "קפדני"], ["balanced", "מאוזן"], ["loose", "גמיש"]] },
  ]],
];

function parseLen(text: string, unit: string): number | null {
  const m = /^\s*(-?[\d.,]+)\s*(mm|cm|in|pt|מ"מ|מ״מ|ס"מ|ס״מ)?\s*$/i.exec(text);
  if (!m) return null;
  const v = parseFloat(m[1].replace(",", "."));
  if (isNaN(v)) return null;
  const u = (m[2] ?? unit).toLowerCase();
  const key = u.startsWith("מ") ? "mm" : u.startsWith("ס") ? "cm" : u;
  return v * (MM_PER[key] ?? 1);
}

/** The same explanations beside the matching exact settings. */
const FIELD_TIPS: Record<string, string> = {
  margin_inner: TIP.margins, columns: TIP.columns, leading: TIP.leading, profile: TIP.profile,
  chapter_side: TIP.chapterSide, opening: TIP.opening, par_numbers: TIP.parNumbers, par_number_restart: TIP.parRestart,
  note_marker_inline: TIP.noteInline, note_restart: TIP.noteRestart, note_sep_line: TIP.noteSep, note_allow_split: TIP.noteSplit, note_max: TIP.noteMax,
  header_right_tpl: TIP.headerTpl, header_left_tpl: TIP.headerTpl, toc_leader: TIP.tocLeader,
};

function settingsView(): HTMLElement {
  const d = D();
  const unit = S.init?.settings.unit ?? "mm";
  const q = h("input", { class: "field", placeholder: "חיפוש הגדרה", value: search, "aria-label": "חיפוש הגדרה" }) as HTMLInputElement;
  q.addEventListener("input", () => {
    search = q.value;
    draw();
    ($("design-panel").querySelector("input.field") as HTMLInputElement)?.focus();
  });
  const root = h("div", { class: "settings-view" }, q, h("p", { class: "muted small", text: "אפשר להקליד יחידה, למשל 12pt בשדה שמוגדר במילימטרים." }));
  for (const [gid, gname, fields] of GROUPS) {
    const shown = fields.filter((f) => !search || f.label.includes(search) || gname.includes(search));
    if (!shown.length) continue;
    const det = h("details", { class: "group", open: open.has(gid) || !!search }, h("summary", { text: gname }));
    det.addEventListener("toggle", () => {
      if (det.open) open.add(gid);
      else open.delete(gid);
      placeMoved();
    });
    for (const f of shown) det.append(fieldRow(f, d, unit));
    root.append(det);
  }
  // The text styles, as in the styles step (each opens in its row).
  if (!search || "סגנונות טקסט ציטוט".includes(search)) {
    const det = h("details", { class: "group", open: open.has("text-styles") || !!search }, h("summary", { text: "סגנונות טקסט" }), ...textStylesList().slice(1));
    det.addEventListener("toggle", () => {
      if (det.open) open.add("text-styles");
      else open.delete("text-styles");
      placeMoved();
    });
    root.append(det);
  }
  root.append(
    h(
      "div",
      { class: "muted small pad" },
      `יחידת מידה: `,
      ...(["mm", "cm", "in", "pt"] as const).map((u) =>
        h("button", {
          class: "link" + (unit === u ? " strong" : ""),
          text: unitLabel(u) + " ",
          onclick: () => {
            S.init!.settings.unit = u;
            void call("save_settings", { settings: S.init!.settings });
            draw();
          },
        }),
      ),
    ),
  );
  return root;
}

function fieldRow(f: Field, d: Design, unit: string): HTMLElement {
  const val = d[f.k] as unknown;
  let input: HTMLElement;
  if (f.t === "bool") {
    const c = h("input", { type: "checkbox", checked: !!val }) as HTMLInputElement;
    c.addEventListener("change", () => setD({ [f.k]: c.checked } as Partial<Design>, f.label, true));
    input = c;
  } else if (f.t === "select") {
    const s = h("select", { class: "field" }) as HTMLSelectElement;
    for (const [v, t] of f.opts) s.append(h("option", { value: v, text: t, selected: v === val }));
    s.addEventListener("change", () => setD({ [f.k]: s.value } as Partial<Design>, f.label, true));
    input = s;
  } else if (f.t === "font") {
    const s = h("select", { class: "field" }) as HTMLSelectElement;
    const list = fonts.length ? fonts : [];
    if (!list.some((x) => x.family === val)) s.append(h("option", { value: String(val), text: String(val), selected: true }));
    for (const x of list) s.append(h("option", { value: x.family, text: x.family, selected: x.family === val }));
    s.addEventListener("change", () => setD({ [f.k]: s.value } as Partial<Design>, f.label, true));
    input = s;
  } else if (f.t === "len") {
    const per = MM_PER[unit] ?? 1;
    const i = h("input", { class: "field num", value: String(round2((val as number) / per)) }) as HTMLInputElement;
    i.addEventListener("change", () => {
      const mm = parseLen(i.value, unit);
      if (mm === null || mm < 0) return void (i.value = String(round2((val as number) / per)));
      setD({ [f.k]: round2(mm) } as Partial<Design>, f.label, true);
    });
    input = h("span", { class: "row" }, i, h("span", { class: "muted small", text: unitLabel(unit) }));
  } else if (f.t === "text") {
    const i = h("input", { class: "field", type: "text", dir: "rtl", value: String(val ?? "") }) as HTMLInputElement;
    i.addEventListener("change", () => setD({ [f.k]: i.value } as Partial<Design>, f.label, true));
    input = i;
  } else {
    const i = h("input", { class: "field num", type: "number", value: String(val), min: (f as any).min, max: (f as any).max, step: (f as any).step }) as HTMLInputElement;
    i.addEventListener("change", () => {
      const n = Number(i.value);
      if (isNaN(n)) return;
      setD({ [f.k]: Math.min((f as any).max ?? n, Math.max((f as any).min ?? n, n)) } as Partial<Design>, f.label, true);
    });
    input = f.t === "pt" ? h("span", { class: "row" }, i, h("span", { class: "muted small", text: "נק׳" })) : i;
  }
  const help = FIELD_TIPS[f.k as string];
  return h("label", { class: "frow" }, h("span", {}, f.label, help ? tip(help) : null), input);
}

export { kindNames };
