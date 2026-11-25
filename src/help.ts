import { h } from "./ui";

/** Help that takes no room: a guided tour that floats over the window and
 * is gone when it ends, and small (?) marks beside settings that need a
 * word of explanation, opened on hover or click. */

// ------------------------------------------------------------------ (?) tips

let pop: HTMLElement | null = null;
let popOwner: HTMLElement | null = null;
let pinned = false;
let hideTimer: number | undefined;

function closeTip() {
  pop?.remove();
  popOwner?.setAttribute("aria-expanded", "false");
  pop = popOwner = null;
  pinned = false;
  document.removeEventListener("mousedown", offTip, true);
  document.removeEventListener("keydown", keyTip, true);
}
function offTip(e: Event) {
  if (pop && !pop.contains(e.target as Node) && e.target !== popOwner) closeTip();
}
function keyTip(e: KeyboardEvent) {
  if (e.key !== "Escape") return;
  e.stopPropagation();
  const o = popOwner;
  closeTip();
  o?.focus();
}

function openTip(btn: HTMLElement, text: string) {
  clearTimeout(hideTimer);
  if (popOwner === btn) return;
  closeTip();
  pop = h("div", { class: "tip-pop", role: "tooltip", text });
  pop.addEventListener("mouseenter", () => clearTimeout(hideTimer));
  pop.addEventListener("mouseleave", () => !pinned && laterClose());
  document.body.append(pop);
  popOwner = btn;
  btn.setAttribute("aria-expanded", "true");
  const r = btn.getBoundingClientRect();
  const w = pop.offsetWidth;
  const ph = pop.offsetHeight;
  // In RTL the text starts at the right: the bubble opens leftwards from the mark.
  const left = Math.min(Math.max(8, r.right - w), window.innerWidth - w - 8);
  const top = r.bottom + 6 + ph > window.innerHeight - 8 ? Math.max(8, r.top - 6 - ph) : r.bottom + 6;
  pop.style.left = `${left}px`;
  pop.style.top = `${top}px`;
  document.addEventListener("mousedown", offTip, true);
  document.addEventListener("keydown", keyTip, true);
}
function laterClose() {
  clearTimeout(hideTimer);
  hideTimer = window.setTimeout(() => !pinned && closeTip(), 180);
}

/** A small (?) mark. Hovering shows the explanation; a click keeps it open
 * until a click elsewhere or Esc. */
export function tip(text: string): HTMLElement {
  const b = h("button", { type: "button", class: "tip-q", "aria-label": "הסבר", "aria-expanded": "false", text: "?" });
  let showTimer: number | undefined;
  b.addEventListener("mouseenter", () => {
    clearTimeout(showTimer);
    showTimer = window.setTimeout(() => openTip(b, text), 250);
  });
  b.addEventListener("mouseleave", () => {
    clearTimeout(showTimer);
    if (!pinned && popOwner === b) laterClose();
  });
  b.addEventListener("focus", () => openTip(b, text));
  b.addEventListener("blur", () => !pinned && popOwner === b && laterClose());
  // Inside a <label> a click would also flip the switch: keep it to the mark.
  b.addEventListener("click", (e) => {
    e.preventDefault();
    e.stopPropagation();
    if (popOwner === b && pinned) return closeTip();
    openTip(b, text);
    pinned = true;
  });
  return b;
}

/** Closes an open bubble, for when the panel under it is drawn again. */
export function closeTips() {
  if (pop && popOwner && !popOwner.isConnected) closeTip();
}

// ---------------------------------------------------------------- the tour

interface Stop { sel?: string; title: string; text: string }

const STOPS: Stop[] = [
  { title: "ברוכים הבאים", text: "סיור קצר בחלקי המסך, פחות מדקה. אפשר לדלג בכל שלב, ולחזור אליו תמיד מ״סיור מודרך״ בשורה התחתונה או במקש F1." },
  { sel: "#parts-panel", title: "חלקי הספר", text: "שער, הקדמה, גוף הספר, נספחים ועוד. לחיצה על חלק עוברת אליו, גרירה משנה את הסדר, וגלגל השיניים פותח את הגדרות החלק. בלשונית ״טקסט״ כותבים ועורכים." },
  { sel: "#stage", title: "העמודים", text: "כך ייראה הספר המודפס. לחיצה על הטקסט בעמוד מעבירה אליו את הסמן. בסרגל שלמטה עוברים בין עמודים, מגדילים, ובוחרים תצוגה: עמוד, פריסה, רשת או גלילה רציפה." },
  { sel: "#design-panel", title: "עיצוב הספר", text: "״צעד אחר צעד״ עובר על העיצוב בשלבים עם דוגמאות לבחירה. ״הגדרות״ מציג כל ערך במדויק. ליד הגדרות מורכבות יש סימן ? קטן: מעבר עם העכבר מציג הסבר." },
  { sel: ".topbar .seg", title: "שלושה מצבי עבודה", text: "כתיבה: הטקסט לבד, בלי עמודים. רגיל: טקסט, עמודים ועיצוב יחד. עימוד: העמודים בלבד על כל המסך. F6 עובר ביניהם." },
  { sel: "#palette-btn", title: "מה לעשות?", text: "כותבים במילים פשוטות מה רוצים, למשל ״שני טורים״ או ״הגדל הערות״, והפקודה מתבצעת. מקש מהיר: Ctrl+K." },
  { sel: "#errors-btn", title: "שגיאות עימוד", text: "בעיות שנמצאו בעמודים, עם תיקון בלחיצה. שגיאה חוסמת צריך לתקן או לאשר לפני ייצוא לדפוס. F8 קופץ לשגיאה הבאה." },
  { sel: "#proof-btn", title: "הגהה", text: "בדיקת הטקסט: סוגריים שלא נסגרו, רווחים ופיסוק, גרש וגרשיים, ניקוד שבור ועוד. מקש מהיר: F7." },
  { sel: "#export-btn", title: "ייצוא", text: "יצירת PDF לדפוס או להגהה, עם גלישה וסימני חיתוך לפי הצורך. מקש מהיר: Ctrl+E." },
  { sel: "#file-menu", title: "תפריט הספר", text: "ספר חדש, פתיחה, שמירת עותק, חיפוש והחלפה, ספריית העיטורים וההגדרות." },
  { sel: "#tour-btn", title: "זהו, אפשר להתחיל", text: "הסיור נמצא כאן תמיד. בהצלחה בעבודה!" },
];

const SEEN = "tour-seen";
let active: (() => void) | null = null;

/** The first time the workspace opens, the tour starts by itself. */
export function tourOnFirstRun() {
  let seen = true;
  try {
    seen = localStorage.getItem(SEEN) === "1";
  } catch {
    /* without storage the tour waits for the button */
  }
  if (!seen) setTimeout(startTour, 600);
}

function visible(el: Element | null): el is HTMLElement {
  if (!el) return false;
  const r = el.getBoundingClientRect();
  return r.width > 4 && r.height > 4;
}

export function startTour() {
  active?.();
  document.querySelectorAll(".menu").forEach((m) => m.remove());
  closeTip();
  // Only the parts of the screen that are showing now (a hidden panel, or another mode, is skipped).
  const stops = STOPS.filter((s) => !s.sel || visible(document.querySelector(s.sel)));
  let i = 0;
  const shade = h("div", { class: "tour-shade" });
  const ring = h("div", { class: "tour-ring" });
  const card = h("div", { class: "tour-card", role: "dialog", "aria-modal": "true", "aria-live": "polite" });
  document.body.append(shade, ring, card);

  const finish = () => {
    shade.remove();
    ring.remove();
    card.remove();
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("resize", place);
    active = null;
  };
  active = finish;
  try {
    localStorage.setItem(SEEN, "1");
  } catch {
    /* only a convenience */
  }
  const go = (n: number) => {
    if (n < 0) return;
    if (n >= stops.length) return finish();
    i = n;
    draw();
  };

  function draw() {
    const s = stops[i];
    const last = i === stops.length - 1;
    card.setAttribute("aria-label", s.title);
    card.replaceChildren(
      h("div", { class: "row between" }, h("span", { class: "strong", text: s.title }), h("span", { class: "muted small", text: `${i + 1} מתוך ${stops.length}` })),
      h("p", { class: "para", text: s.text }),
      h(
        "div",
        { class: "row between" },
        last ? h("span") : h("button", { class: "link small", text: "דלג על הסיור", onclick: finish }),
        h(
          "span",
          { class: "row" },
          i > 0 ? h("button", { class: "pill small", text: "הקודם", onclick: () => go(i - 1) }) : null,
          h("button", { class: "pill small primary", text: last ? "סיום" : "הבא", onclick: () => go(i + 1) }),
        ),
      ),
    );
    place();
    (card.querySelector(".primary") as HTMLButtonElement | null)?.focus();
  }

  function place() {
    const s = stops[i];
    const el = s.sel ? document.querySelector<HTMLElement>(s.sel) : null;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const cw = card.offsetWidth;
    const ch = card.offsetHeight;
    if (!visible(el)) {
      ring.hidden = true;
      shade.classList.add("dim");
      card.style.left = `${(vw - cw) / 2}px`;
      card.style.top = `${(vh - ch) / 2}px`;
      return;
    }
    shade.classList.remove("dim");
    ring.hidden = false;
    const r = el.getBoundingClientRect();
    const pad = 4;
    const x = Math.max(2, r.left - pad);
    const y = Math.max(2, r.top - pad);
    ring.style.left = `${x}px`;
    ring.style.top = `${y}px`;
    ring.style.width = `${Math.min(vw - 2, r.right + pad) - x}px`;
    ring.style.height = `${Math.min(vh - 2, r.bottom + pad) - y}px`;
    const gap = 12;
    const clampX = (v: number) => Math.min(Math.max(8, v), vw - cw - 8);
    const clampY = (v: number) => Math.min(Math.max(8, v), vh - ch - 8);
    let left: number;
    let top: number;
    if (r.bottom + gap + ch < vh - 8) {
      left = clampX(r.left + r.width / 2 - cw / 2);
      top = r.bottom + gap;
    } else if (r.top - gap - ch > 8) {
      left = clampX(r.left + r.width / 2 - cw / 2);
      top = r.top - gap - ch;
    } else if (r.left - gap - cw > 8) {
      left = r.left - gap - cw;
      top = clampY(r.top + r.height / 2 - ch / 2);
    } else if (r.right + gap + cw < vw - 8) {
      left = r.right + gap;
      top = clampY(r.top + r.height / 2 - ch / 2);
    } else {
      // A large area (the pages): the card sits inside it, near the top.
      left = clampX(r.left + r.width / 2 - cw / 2);
      top = clampY(r.top + 60);
    }
    card.style.left = `${left}px`;
    card.style.top = `${top}px`;
  }

  // The tour owns the keyboard while it is open: shortcuts must not change
  // the screen under it. Arrows follow the reading direction.
  function onKey(e: KeyboardEvent) {
    const k = e.key;
    const onBtn = document.activeElement instanceof HTMLButtonElement && card.contains(document.activeElement);
    if ((k === "Enter" || k === " ") && onBtn) return void e.stopPropagation();
    e.preventDefault();
    e.stopPropagation();
    if (k === "Escape") finish();
    else if (k === "ArrowLeft" || k === "PageDown" || k === "Enter") go(i + 1);
    else if (k === "ArrowRight" || k === "PageUp") go(i - 1);
    else if (k === "Tab") {
      const btns = [...card.querySelectorAll<HTMLButtonElement>("button")];
      const at = btns.indexOf(document.activeElement as HTMLButtonElement);
      btns[(at + (e.shiftKey ? btns.length - 1 : 1)) % btns.length]?.focus();
    }
  }
  window.addEventListener("keydown", onKey, true);
  window.addEventListener("resize", place);
  draw();
}
