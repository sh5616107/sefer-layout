import { invoke } from "@tauri-apps/api/core";

interface PageInfo {
  index: number;
  label: string;
  width_pt: number;
  height_pt: number;
  is_blank: boolean;
}

interface DiagnosticInfo {
  page_index: number;
  code: string;
  severity: string;
  message: string;
}

interface BookInfo {
  title: string;
  pages: PageInfo[];
  diagnostics: DiagnosticInfo[];
}

type Mode = "writing" | "normal" | "layout";
type View = "single" | "spread";

const PT_TO_PX = 96 / 72;

const state = {
  book: null as BookInfo | null,
  current: 0,
  zoom: 1,
  view: "spread" as View,
  mode: "normal" as Mode,
  svgCache: new Map<number, string>(),
};

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

async function pageSvg(index: number): Promise<string> {
  const cached = state.svgCache.get(index);
  if (cached) return cached;
  const svg = await invoke<string>("page_svg", { index });
  state.svgCache.set(index, svg);
  return svg;
}

/** Pages shown together. In a spread the first page stands alone on the
 * right, then pairs: right page odd-numbered (index even after the first). */
function visiblePages(): number[] {
  const n = state.book?.pages.length ?? 0;
  if (n === 0) return [];
  if (state.view === "single") return [state.current];
  if (state.current === 0) return [0];
  const right = state.current % 2 === 1 ? state.current : state.current - 1;
  return [right, right + 1].filter((i) => i < n);
}

function errorPages(): Set<number> {
  const set = new Set<number>();
  for (const d of state.book?.diagnostics ?? []) {
    if (d.severity === "Error") set.add(d.page_index);
  }
  return set;
}

async function renderSpread() {
  const book = state.book;
  const spread = $("spread");
  if (!book) return;
  const indices = visiblePages();
  const errors = errorPages();
  spread.replaceChildren();
  for (const i of indices) {
    const info = book.pages[i];
    const el = document.createElement("div");
    el.className = "page page-loading";
    if (errors.has(i)) el.classList.add("has-error");
    el.style.width = `${info.width_pt * PT_TO_PX * state.zoom}px`;
    el.style.height = `${info.height_pt * PT_TO_PX * state.zoom}px`;
    el.title = `עמוד ${info.label}`;
    spread.appendChild(el);
    if (info.is_blank) {
      el.classList.remove("page-loading");
      el.innerHTML = `<div class="blank-note">עמוד ריק שנוסף אוטומטית</div>`;
      continue;
    }
    pageSvg(i)
      .then((svg) => {
        el.classList.remove("page-loading");
        el.innerHTML = svg;
      })
      .catch((e) => {
        el.classList.remove("page-loading");
        el.textContent = String(e);
      });
  }
  ($("page-input") as HTMLInputElement).value = book.pages[state.current]?.label ?? "";
  $("zoom-label").textContent = `${Math.round(state.zoom * 100)}%`;
}

/** Zoom so a whole page fits the height of the page area. */
function fitZoom() {
  const first = state.book?.pages[0];
  if (!first) return;
  const available = $("pages").clientHeight - 56 - 72 - 8;
  const pageHeightPx = first.height_pt * PT_TO_PX;
  state.zoom = Math.max(0.3, Math.min(1.5, Math.floor((available / pageHeightPx) * 20) / 20));
}

function step(delta: number) {
  const n = state.book?.pages.length ?? 0;
  if (n === 0) return;
  const stride = state.view === "spread" ? 2 : 1;
  let next = state.current + delta * stride;
  if (state.view === "spread" && state.current === 0 && delta > 0) next = 1;
  state.current = Math.max(0, Math.min(n - 1, next));
  renderSpread();
}

/** Accepts a printed page number (gematria or digits) or a physical one. */
function goTo(text: string) {
  const book = state.book;
  if (!book) return;
  const t = text.trim();
  let idx = book.pages.findIndex((p) => p.label === t);
  if (idx < 0 && /^\d+$/.test(t)) idx = Number(t) - 1;
  if (idx >= 0 && idx < book.pages.length) {
    state.current = idx;
    renderSpread();
  } else {
    renderSpread();
  }
}

function setMode(mode: Mode) {
  state.mode = mode;
  document.body.dataset.mode = mode;
  document.querySelectorAll<HTMLButtonElement>("[data-mode-btn]").forEach((b) => {
    b.classList.toggle("on", b.dataset.modeBtn === mode);
  });
}

function cycleMode() {
  const order: Mode[] = ["normal", "writing", "layout"];
  setMode(order[(order.indexOf(state.mode) + 1) % order.length]);
}

function renderChrome() {
  const book = state.book;
  if (!book) return;
  $("book-title").textContent = book.title;
  $("page-total").textContent = String(book.pages.length);
  $("page-count").textContent = `${book.pages.length} עמודים`;

  const first = book.pages[0]?.label ?? "";
  const last = book.pages[book.pages.length - 1]?.label ?? "";
  $("part-list").innerHTML = `<li class="sel"><div class="strong">גוף הספר</div><div class="muted">${first}–${last}</div></li>`;

  const errors = book.diagnostics.filter((d) => d.severity === "Error").length;
  const btn = $("errors-btn");
  btn.textContent = errors > 0 ? `${errors} שגיאות` : "אין שגיאות";
  btn.classList.toggle("danger", errors > 0);
  $("layout-state").textContent = "העימוד עדכני";
}

function wire() {
  document.querySelectorAll<HTMLButtonElement>("[data-mode-btn]").forEach((b) =>
    b.addEventListener("click", () => setMode(b.dataset.modeBtn as Mode)),
  );
  document.querySelectorAll<HTMLButtonElement>("[data-view]").forEach((b) =>
    b.addEventListener("click", () => {
      state.view = b.dataset.view as View;
      document.querySelectorAll<HTMLButtonElement>("[data-view]").forEach((o) => o.classList.toggle("on", o === b));
      renderSpread();
    }),
  );
  $("prev").addEventListener("click", () => step(-1));
  $("next").addEventListener("click", () => step(1));
  $("zoom-in").addEventListener("click", () => {
    state.zoom = Math.min(3, state.zoom + 0.1);
    renderSpread();
  });
  $("zoom-out").addEventListener("click", () => {
    state.zoom = Math.max(0.3, state.zoom - 0.1);
    renderSpread();
  });
  $("page-input").addEventListener("change", (e) => goTo((e.target as HTMLInputElement).value));
  $("toggle-parts").addEventListener("click", () => document.body.classList.toggle("hide-parts"));
  $("toggle-design").addEventListener("click", () => document.body.classList.toggle("hide-design"));

  document.addEventListener("keydown", (e) => {
    if (e.key === "F6") {
      e.preventDefault();
      cycleMode();
    } else if (e.target instanceof HTMLInputElement) {
      return;
    } else if (e.key === "PageDown" || e.key === "ArrowLeft") {
      step(1);
    } else if (e.key === "PageUp" || e.key === "ArrowRight") {
      step(-1);
    }
  });
}

async function start() {
  wire();
  const pages = $("pages");
  const placeholder = document.createElement("div");
  placeholder.className = "writing-placeholder";
  placeholder.textContent = "מצב כתיבה ייבנה בשלב הבא";
  pages.appendChild(placeholder);
  try {
    state.book = await invoke<BookInfo>("open_sample");
    renderChrome();
    fitZoom();
    await renderSpread();
  } catch (e) {
    $("layout-state").textContent = `שגיאה בטעינה: ${e}`;
  }
}

start();
