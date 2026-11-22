import { call, PageInfo } from "./api";
import { emit, goTo, on, S, View } from "./state";
import { insertFootnote, notes } from "./notes";
import { openCharPicker } from "./chars";
import { editor } from "./editor";
import { icon } from "./icons";
import { toast } from "./ui";
import { $, h, uniqueSvg } from "./ui";

const PT_TO_PX = 96 / 72;
const cache = new Map<string, string>();
let cacheGen = -1;

export async function pageSvg(index: number): Promise<string> {
  const gen = S.lay?.gen ?? 0;
  if (gen !== cacheGen) {
    cache.clear();
    cacheGen = gen;
  }
  const key = `${gen}:${index}`;
  const hit = cache.get(key);
  if (hit) return hit;
  const svg = await call<string>("page_svg", { index });
  if (cache.size > 80) cache.delete(cache.keys().next().value as string);
  cache.set(key, svg);
  return svg;
}

let host: HTMLElement;
let stage: HTMLElement;
let badge: HTMLElement;
let previewLayer: HTMLElement;
let pageInput: HTMLInputElement;
let zoomLabel: HTMLElement;
let pageTotal: HTMLElement;
let io: IntersectionObserver | null = null;

export function mountPages() {
  host = $("pages");
  stage = h("div", { class: "stage", id: "stage" });
  badge = h("div", { class: "layout-badge", hidden: true, text: "מעמד…" });
  previewLayer = h("div", { class: "preview-layer", hidden: true });
  pageInput = h("input", { class: "page-input", "aria-label": "מעבר לעמוד", title: "מספר עמוד בקובץ (אפשר להקליד גם מספר מודפס, למשל קכ״ג)" }) as HTMLInputElement;
  zoomLabel = h("span", { class: "zoom-label", text: "100%" });
  pageTotal = h("span", { class: "muted", text: "0" });

  const seg = (v: View, label: string, tip: string) =>
    h("button", { dataset: { view: v }, class: "seg-btn", text: label, title: tip, onclick: () => setView(v) });

  host.replaceChildren(
    h(
      "div",
      { class: "float-top", id: "float-top" },
      h("button", { class: "pill small", id: "ft-note", text: "הערה", title: "הוספת הערת שוליים במקום הסמן (Ctrl+Alt+F)" }),
      h("button", { class: "pill small", id: "ft-char", text: "תו", title: "בחירת תו, ניקוד וטעמים" }),
      h("button", { class: "pill small", id: "ft-image", text: "תמונה", title: "הוספת תמונה אחרי הפסקה שבה הסמן" }),
      h("button", { class: "pill small", id: "ft-style", text: "סגנון ▾", title: "סגנון הפסקה שבה הסמן", "aria-haspopup": "menu" }),
    ),
    stage,
    previewLayer,
    badge,
    h(
      "div",
      { class: "float-bottom" },
      h("button", { class: "icon", "aria-label": "עמוד קודם", title: "עמוד קודם (PageUp)", onclick: () => step(-1) }, icon("prev")),
      h("span", { class: "nowrap" }, "עמוד ", pageInput, " מתוך ", pageTotal),
      h("button", { class: "icon", "aria-label": "עמוד הבא", title: "עמוד הבא (PageDown)", onclick: () => step(1) }, icon("next")),
      h("span", { class: "sep" }),
      h("button", { class: "icon", "aria-label": "הקטן", title: "הקטן (Ctrl+−)", onclick: () => zoomBy(-0.1) }, icon("minus")),
      zoomLabel,
      h("button", { class: "icon", "aria-label": "הגדל", title: "הגדל (Ctrl++)", onclick: () => zoomBy(0.1) }, icon("plus")),
      h("button", { class: "icon", id: "fit-btn", "aria-label": "התאם לחלון", title: "התאם לחלון", onclick: () => { S.fit = true; render(); } }, icon("fit")),
      h("span", { class: "sep" }),
      h("div", { class: "seg small", role: "group", "aria-label": "תצוגת עמודים" }, seg("single", "עמוד", "עמוד בודד"), seg("spread", "פריסה", "פריסה כפולה"), seg("grid", "רשת", "רשת עמודים"), seg("continuous", "רציף", "גלילה רציפה")),
    ),
  );
  pageInput.addEventListener("change", () => goToText(pageInput.value));
  // These act on the caret in the text editor, so they must not take the focus from it.
  for (const id of ["ft-note", "ft-char", "ft-style", "ft-image"]) $(id).addEventListener("mousedown", (e) => e.preventDefault());
  $("ft-image").addEventListener("click", () => void editor.insertImage());
  $("ft-note").addEventListener("click", () => void insertFootnote());
  $("ft-char").addEventListener("click", () => openCharPicker());
  $("ft-style").addEventListener("click", (e) => {
    if (S.st?.readonly) return;
    if (!editor.styleMenuForCurrent(e.currentTarget as HTMLElement)) toast("מקם את הסמן בפסקה שאת הסגנון שלה רוצים לשנות");
  });
  pageInput.addEventListener("keydown", (e) => e.stopPropagation());
  wirePinch();
  on("layout", render);
  on("goto", () => {
    render();
    scrollToCurrent();
  });
  on("busy", syncBadge);
  on("structure", syncBadge);
  on("caret", (d: { parId: string; offset: number }) => {
    caretAt = { parId: d.parId, offset: d.offset ?? 0 };
    void updateCaret();
  });
  on("layout", () => void updateCaret());
  on("page-drawn", () => { drawCaret(); drawMarks(); });
  on("layout", () => drawMarks());
  on("diag-focus", (d: { id: string }) => {
    focusedDiag = d.id;
    // The page may be drawn only after this; drawing it marks it then.
    requestAnimationFrame(drawMarks);
    clearTimeout(focusTimer);
    focusTimer = window.setTimeout(() => { focusedDiag = ""; drawMarks(); }, 6000);
  });
  // The cursor on the page blinks only while the text has the focus.
  document.addEventListener("focusin", () => drawCaret());
  document.addEventListener("focusout", () => setTimeout(drawCaret, 0));
  let raf = 0;
  new ResizeObserver(() => {
    if (!S.fit) return;
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(() => render());
  }).observe(host);
  syncSeg();
}

function syncSeg() {
  document.querySelectorAll<HTMLButtonElement>("[data-view]").forEach((b) => b.classList.toggle("on", b.dataset.view === S.view));
}

function syncBadge() {
  const stale = S.busy || (S.lay && S.st ? S.lay.gen !== S.st.gen : false);
  badge.hidden = !stale;
  stage.classList.toggle("stale", !!stale);
  const ls = $("layout-state");
  if (ls) {
    ls.classList.toggle("bad", !!S.layoutError);
    ls.classList.toggle("busy", !S.layoutError && !!stale);
    if (S.layoutError) ls.textContent = "העימוד נעצר";
    else if (stale) ls.textContent = `מעמד…${S.lay?.pages.length ? ` ${S.lay.pages.length} עמודים` : ""}`;
    else ls.textContent = S.lay?.ready ? "העימוד עדכני" : "מעמד…";
  }
}

export function setView(v: View) {
  S.view = v;
  S.fit = v !== "grid";
  syncSeg();
  render();
}

function step(delta: number) {
  const n = S.lay?.pages.length ?? 0;
  if (!n) return;
  let next: number;
  if (S.view === "spread") {
    next = delta > 0 ? (S.current === 0 ? 1 : (S.current % 2 === 0 ? S.current : S.current + 1) + 1) : S.current <= 2 ? 0 : (S.current % 2 === 0 ? S.current : S.current + 1) - 3;
    if (delta < 0 && S.current <= 2) next = 0;
  } else next = S.current + delta;
  goTo(Math.max(0, Math.min(n - 1, next)));
}

function zoomBy(d: number) {
  S.fit = false;
  S.zoom = Math.max(0.2, Math.min(4, Math.round((S.zoom + d) * 10) / 10));
  render();
}

/**
 * Zooming by gesture: a pinch on a touch screen, a pinch on a touchpad (it
 * arrives as Ctrl+wheel), or Ctrl+mouse wheel. While the fingers move the
 * pages are only scaled on screen, which is instant; when they stop, the
 * pages are drawn again at the new size, with the point under the fingers
 * kept in place.
 */
type Pinch = { base: number; zoom: number; el: HTMLElement; fx: number; fy: number; ox: number; oy: number; x: number; y: number };
let pinch: Pinch | null = null;
let pinchTimer = 0;

function pinchStart(x: number, y: number): Pinch | null {
  const el = stage.firstElementChild as HTMLElement | null;
  if (!el) return null;
  const r = el.getBoundingClientRect();
  if (!r.width || !r.height) return null;
  el.style.transformOrigin = `${x - r.left}px ${y - r.top}px`;
  el.style.willChange = "transform";
  return { base: S.zoom, zoom: S.zoom, el, fx: (x - r.left) / r.width, fy: (y - r.top) / r.height, ox: x, oy: y, x, y };
}

function pinchMove(p: Pinch, zoom: number, x: number, y: number) {
  p.zoom = Math.max(0.2, Math.min(4, zoom));
  p.x = x;
  p.y = y;
  p.el.style.transform = `translate(${x - p.ox}px, ${y - p.oy}px) scale(${p.zoom / p.base})`;
  zoomLabel.textContent = `${Math.round(p.zoom * 100)}%`;
}

function pinchEnd() {
  const p = pinch;
  pinch = null;
  clearTimeout(pinchTimer);
  if (!p) return;
  p.el.style.transform = "";
  p.el.style.willChange = "";
  if (Math.abs(p.zoom - p.base) < 0.005) {
    zoomLabel.textContent = `${Math.round(S.zoom * 100)}%`;
    return;
  }
  S.fit = false;
  S.zoom = Math.round(p.zoom * 100) / 100;
  render();
  // Bring the point that was under the fingers back under them.
  const el = stage.firstElementChild as HTMLElement | null;
  if (!el) return;
  const r = el.getBoundingClientRect();
  host.scrollLeft += r.left + p.fx * r.width - p.x;
  host.scrollTop += r.top + p.fy * r.height - p.y;
}

function wirePinch() {
  host.addEventListener("wheel", (e) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    pinch ??= pinchStart(e.clientX, e.clientY);
    if (!pinch) return;
    // A touchpad sends many small steps, a mouse wheel a few big ones.
    const dy = e.deltaMode === 1 ? e.deltaY * 33 : e.deltaY;
    pinchMove(pinch, pinch.zoom * Math.exp(-Math.max(-100, Math.min(100, dy)) * 0.0022), pinch.x, pinch.y);
    clearTimeout(pinchTimer);
    pinchTimer = window.setTimeout(pinchEnd, 180);
  }, { passive: false });

  let startDist = 0;
  const two = (t: TouchList) => {
    const [a, b] = [t[0], t[1]];
    return { d: Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY), x: (a.clientX + b.clientX) / 2, y: (a.clientY + b.clientY) / 2 };
  };
  host.addEventListener("touchstart", (e) => {
    if (e.touches.length !== 2) return;
    e.preventDefault();
    const g = two(e.touches);
    if (g.d < 10) return;
    if (pinch) pinchEnd();
    startDist = g.d;
    pinch = pinchStart(g.x, g.y);
  }, { passive: false });
  host.addEventListener("touchmove", (e) => {
    if (!pinch || e.touches.length !== 2) return;
    e.preventDefault();
    const g = two(e.touches);
    pinchMove(pinch, pinch.base * (g.d / startDist), g.x, g.y);
  }, { passive: false });
  const done = (e: TouchEvent) => {
    if (pinch && e.touches.length < 2 && startDist) {
      startDist = 0;
      pinchEnd();
    }
  };
  host.addEventListener("touchend", done);
  host.addEventListener("touchcancel", done);
}

function goToText(text: string) {
  const l = S.lay;
  if (!l) return;
  const t = text.trim().replace(/["״']/g, "");
  // Digits are the page in the file (as the bar shows); letters, a printed number.
  const idx = /^\d+$/.test(t) ? Number(t) - 1 : l.pages.findIndex((p) => p.label.replace(/["״׳']/g, "") === t && t !== "");
  if (idx >= 0 && idx < l.pages.length) goTo(idx);
  else render();
}

/** Pages shown together in the spread view: the first page stands alone on the
 * right; after it the even-indexed (right-hand) page pairs with the page before. */
const bindingRight = () => S.st?.design.binding_right ?? true;

export function visibleIndices(): number[] {
  const n = S.lay?.pages.length ?? 0;
  if (!n) return [];
  if (S.view === "single") return [S.current];
  if (S.current === 0) return [0];
  // Pages 2-3, 4-5…: in a Hebrew book (bound on the right) the even page is
  // the right-hand one; bound on the left, the odd page is. The row runs
  // right to left, so the first index is drawn on the right.
  const odd = S.current % 2 === 0 ? S.current : S.current + 1;
  const pair = bindingRight() ? [odd - 1, odd] : [odd, odd - 1];
  return pair.filter((i) => i < n);
}

function computeFit(): number {
  const l = S.lay;
  if (!l || !l.pages.length) return 1;
  const w = host.clientWidth - 48;
  const hh = host.clientHeight - 150;
  const p = l.pages[Math.min(S.current, l.pages.length - 1)];
  if (S.view === "continuous") return Math.max(0.3, Math.min(2, w / (p.width * PT_TO_PX)));
  const perRow = S.view === "spread" ? 2 : 1;
  const zw = w / (p.width * PT_TO_PX * perRow + 8);
  const zh = hh / (p.height * PT_TO_PX);
  return Math.max(0.25, Math.min(2, Math.floor(Math.min(zw, zh) * 20) / 20));
}

function pageEl(info: PageInfo, scale: number, opts: { lazy?: boolean; label?: boolean } = {}) {
  const el = h("div", {
    class: "page" + (info.blank ? " blank" : "") + (info.errors ? " has-error" : "") + (S.marks && info.warnings ? " has-warn" : "") + (info.index === S.current ? " cur" : ""),
    style: { width: `${info.width * PT_TO_PX * scale}px`, height: `${info.height * PT_TO_PX * scale}px` },
    dataset: { index: String(info.index) },
    title: `עמוד ${info.label || info.index + 1}`,
  });
  if (info.blank) {
    el.append(h("div", { class: "blank-note", text: "עמוד ריק שנוסף אוטומטית" }));
  } else if (opts.lazy) {
    io?.observe(el);
  } else {
    void fill(el, info.index);
  }
  if (info.errors) el.append(h("div", { class: "mark-tick", title: `${info.errors} שגיאות בעמוד`, text: "!" }));
  el.addEventListener("click", (e) => {
    if (S.view !== "grid" && !info.blank) void clickText(e, el, info.index);
    if (S.view === "grid") {
      S.view = "spread";
      S.fit = true;
      syncSeg();
    }
    goTo(info.index);
  });
  return el;
}

async function fill(el: HTMLElement, index: number) {
  if (el.dataset.filled === String(S.lay?.gen)) return;
  try {
    const svg = await pageSvg(index);
    if (!el.isConnected) return;
    const keep = el.querySelector(".blank-note, .mark-tick");
    el.innerHTML = uniqueSvg(svg);
    if (keep) el.append(keep);
    const info = S.lay?.pages[index];
    if (info?.errors) el.append(h("div", { class: "mark-tick", text: "!", title: `${info.errors} שגיאות בעמוד` }));
    el.dataset.filled = String(S.lay?.gen);
    emit("page-drawn", { el, index });
  } catch (e) {
    el.textContent = String((e as Error).message);
  }
}

/** What the stage now holds; when only the size changes, the pages stay and are resized. */
let built = "";

export function render() {
  const l = S.lay;
  syncBadge();
  if (!l || !l.ready) {
    io?.disconnect();
    io = null;
    built = "";
    stage.replaceChildren(h("div", { class: "empty-note", text: S.busy ? "מעמד את הספר…" : "אין עמודים להצגה" }));
    return;
  }
  if (S.fit) S.zoom = computeFit();
  zoomLabel.textContent = `${Math.round(S.zoom * 100)}%`;
  document.getElementById("fit-btn")?.classList.toggle("on", S.fit);
  pageTotal.textContent = String(l.pages.length);
  const cur = l.pages[S.current];
  if (document.activeElement !== pageInput) pageInput.value = cur ? String(S.current + 1) : "";
  pageInput.title = cur ? `עמוד ${S.current + 1} בקובץ · מספר מודפס: ${cur.label || "ללא"} (אפשר להקליד גם אותו)` : "";
  stage.className = "stage view-" + S.view + (S.busy ? " stale" : "");
  const scale = S.zoom;

  // Same pages as drawn already (a zoom, a resized window or panel): only
  // their size changes. Drawing every page again is what made zooming slow.
  const what = [S.view, l.gen, l.pages.length, S.marks, S.view === "single" || S.view === "spread" ? visibleIndices().join(",") : ""].join("|");
  if (what === built && stage.firstElementChild) {
    const k = S.view === "grid" ? Math.max(0.15, Math.min(0.5, S.zoom || 0.3)) : scale;
    stage.querySelectorAll<HTMLElement>(".page, .page-ghost").forEach((el) => {
      const p = l.pages[Number(el.dataset.index ?? 0)];
      if (!p) return;
      el.style.width = `${p.width * PT_TO_PX * k}px`;
      el.style.height = `${p.height * PT_TO_PX * k}px`;
      el.classList.toggle("cur", p.index === S.current && !el.classList.contains("page-ghost"));
    });
    drawCaret();
    drawMarks();
    return;
  }
  built = what;
  io?.disconnect();
  io = null;

  if (S.view === "single" || S.view === "spread") {
    const row = h("div", { class: "spread" });
    for (const i of visibleIndices()) row.append(pageEl(l.pages[i], scale));
    // The first page stands alone on its own side of the spread: on the left
    // in a Hebrew book, on the right otherwise. An empty place keeps the side.
    if (S.view === "spread" && S.current === 0 && l.pages.length) {
      const p = l.pages[0];
      const ghost = h("div", { class: "page-ghost", dataset: { index: "0" }, style: { width: `${p.width * PT_TO_PX * scale}px`, height: `${p.height * PT_TO_PX * scale}px` } });
      if (bindingRight()) row.prepend(ghost);
      else row.append(ghost);
    }
    stage.replaceChildren(row);
    host.scrollTop = 0;
  } else if (S.view === "grid") {
    const gridScale = Math.max(0.15, Math.min(0.5, S.zoom || 0.3));
    const g = h("div", { class: "grid" });
    io = new IntersectionObserver(onIntersect, { root: host, rootMargin: "400px" });
    for (const p of l.pages) {
      g.append(h("figure", { class: "thumb" }, pageEl(p, gridScale, { lazy: true }), h("figcaption", { text: p.label || String(p.index + 1) })));
    }
    stage.replaceChildren(g);
  } else {
    const col = h("div", { class: "continuous" });
    io = new IntersectionObserver(onIntersect, { root: host, rootMargin: "800px" });
    for (const p of l.pages) col.append(pageEl(p, scale, { lazy: true }));
    stage.replaceChildren(col);
    host.onscroll = onScroll;
    scrollToCurrent();
  }
}

function onIntersect(entries: IntersectionObserverEntry[]) {
  for (const e of entries) {
    if (e.isIntersecting) {
      const el = e.target as HTMLElement;
      void fill(el, Number(el.dataset.index));
    }
  }
}

let scrollTimer: number | undefined;
function onScroll() {
  if (S.view !== "continuous") return;
  clearTimeout(scrollTimer);
  scrollTimer = window.setTimeout(() => {
    const mid = host.getBoundingClientRect().top + host.clientHeight * 0.35;
    let best = S.current;
    stage.querySelectorAll<HTMLElement>(".page").forEach((el) => {
      const r = el.getBoundingClientRect();
      if (r.top <= mid && r.bottom >= mid) best = Number(el.dataset.index);
    });
    if (best !== S.current) {
      S.current = best;
      const cur = S.lay?.pages[best];
      if (cur && document.activeElement !== pageInput) pageInput.value = cur.label || String(best + 1);
      emit("current");
    }
  }, 80);
}

function scrollToCurrent() {
  if (S.view !== "continuous" && S.view !== "grid") return;
  const el = stage.querySelector<HTMLElement>(`.page[data-index="${S.current}"]`);
  el?.scrollIntoView({ block: "center" });
}

// ----- hover preview of a template or a candidate design (spec 5.0)
export function showPreview(pages: [number, number, string][], label: string) {
  previewLayer.replaceChildren(
    h("div", { class: "preview-label", text: label }),
    h(
      "div",
      { class: "spread" },
      ...pages.slice(0, 2).map(([w, hh, svg]) => {
        const scale = Math.min(1, (host.clientHeight - 140) / (hh * PT_TO_PX), (host.clientWidth - 80) / (2 * w * PT_TO_PX));
        const el = h("div", { class: "page", style: { width: `${w * PT_TO_PX * scale}px`, height: `${hh * PT_TO_PX * scale}px` } });
        el.innerHTML = uniqueSvg(svg);
        return el;
      }),
    ),
  );
  previewLayer.hidden = false;
}
export function hidePreview() {
  previewLayer.hidden = true;
  previewLayer.replaceChildren();
}


// ---------------------------------------------------------------------------
// The text cursor, drawn on the page where the editor's cursor stands.

let caretAt: { parId: string; offset: number } | null = null;
let caretBox: { page: number; x: number; y: number; h: number } | null = null;
let caretSeq = 0;

async function updateCaret() {
  if (!caretAt || !S.lay?.ready) return drawCaret();
  const my = ++caretSeq;
  try {
    const b = await call<typeof caretBox>("caret_box", { parId: caretAt.parId, offset: caretAt.offset });
    if (my !== caretSeq) return;
    caretBox = b;
  } catch {
    caretBox = null;
  }
  drawCaret();
}

function drawCaret() {
  document.querySelectorAll(".page-caret").forEach((c) => c.remove());
  const b = caretBox;
  if (!b || S.view === "grid") return;
  const page = stage?.querySelector<HTMLElement>(`.page[data-index="${b.page}"]`);
  if (!page) return;
  const k = page.clientWidth / (S.lay?.pages[b.page]?.width || 1);
  const active = !!document.activeElement?.closest(".blk-text, .fn-text");
  page.append(
    h("div", {
      class: "page-caret" + (active ? " live" : ""),
      style: { left: `${b.x * k}px`, top: `${b.y * k}px`, height: `${Math.max(6, b.h * k)}px` },
    }),
  );
}

/** A click on the text of a page puts the editor's cursor there. */
async function clickText(e: MouseEvent, el: HTMLElement, index: number) {
  if (S.mode !== "normal") return;
  const r = el.getBoundingClientRect();
  const k = r.width / (S.lay?.pages[index]?.width || 1);
  const spot = await call<{ part_id: string; par_id: string; offset: number; note: boolean } | null>("hit_text", {
    page: index,
    x: (e.clientX - r.left) / k,
    y: (e.clientY - r.top) / k,
  });
  if (!spot) return;
  const parts = await import("./parts");
  if (S.part !== spot.part_id) parts.selectPart(spot.part_id, false);
  if (S.rightTab !== "text") parts.setTab("text");
  const place = () => (spot.note ? notes.placeCaret(spot.par_id, spot.offset) : editor.placeCaret(spot.par_id, spot.offset));
  if (!place()) {
    await parts.reloadEditor();
    if (spot.note) await notes.load(S.part);
    place();
  }
}


// ---------------------------------------------------------------------------
// Problems that are about one spot of a page (a line too wide, say) are
// outlined there, so the line can be found; the one just picked stands out.

let focusedDiag = "";
let focusTimer = 0;

function drawMarks() {
  document.querySelectorAll(".page-mark").forEach((m) => m.remove());
  if (S.view === "grid") return;
  for (const d of S.lay?.diags ?? []) {
    if (!d.mark || d.status === "waived") continue;
    const page = stage?.querySelector<HTMLElement>(`.page[data-index="${d.page}"]`);
    if (!page || page.classList.contains("blank")) continue;
    const k = page.clientWidth / (S.lay?.pages[d.page]?.width || 1);
    const [x, y, w, hh] = d.mark;
    const el = h("div", {
      class: `page-mark ${d.severity}` + (d.id === focusedDiag ? " focus" : ""),
      title: `${d.title}: ${d.message}`,
      style: { left: `${x * k - 2}px`, top: `${y * k - 1}px`, width: `${w * k + 4}px`, height: `${hh * k + 2}px` },
    });
    page.append(el);
    if (d.id === focusedDiag) el.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
}
