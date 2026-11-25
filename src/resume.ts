import { DesignPlace, designPlace, restoreDesignPlace } from "./design";
import { editor } from "./editor";
import { setTab } from "./parts";
import { on, S, View } from "./state";
import { debounce } from "./ui";

/**
 * Where the user stood in each book: the page, the view and zoom, the part
 * and the cursor in its text, and the place in the design panel. A book that
 * is opened again, also when the program starts, opens there.
 *
 * It is kept in the window's own storage, one entry per book file. Losing it
 * costs only the convenience, so every failure is ignored.
 */
interface Place {
  page: number;
  view: View;
  zoom: number;
  fit: boolean;
  part: string;
  tab: "parts" | "text";
  par: string;
  offset: number;
  scroll: number;
  design: DesignPlace;
  at: number;
}

const PREFIX = "place:";
/** The places of this many books are kept; older ones are dropped. */
const KEEP = 40;

let caret: { parId: string; offset: number } | null = null;
/** The book whose place is being kept; empty while none is open or while one is being restored. */
let book = "";

function read(path: string): Partial<Place> | null {
  try {
    const raw = localStorage.getItem(PREFIX + path);
    return raw ? (JSON.parse(raw) as Partial<Place>) : null;
  } catch {
    return null;
  }
}

function editorScroller(): HTMLElement | null {
  return editor.el.parentElement;
}

/** Writes down where the user stands now in the open book. */
export function rememberPlace() {
  saveSoon.cancel();
  if (!book || !S.st || S.st.path !== book) return;
  const par = caret?.parId || editor.currentParId || "";
  const p: Place = {
    page: S.current,
    view: S.view,
    zoom: S.zoom,
    fit: S.fit,
    part: S.part,
    tab: S.rightTab,
    par,
    offset: caret && caret.parId === par ? caret.offset : 0,
    scroll: editorScroller()?.scrollTop ?? 0,
    design: designPlace(),
    at: Date.now(),
  };
  try {
    localStorage.setItem(PREFIX + book, JSON.stringify(p));
    prune();
  } catch {
    /* only a convenience */
  }
}

const saveSoon = debounce(() => rememberPlace(), 600);

function prune() {
  const all: [string, number][] = [];
  for (let i = 0; i < localStorage.length; i++) {
    const k = localStorage.key(i);
    if (!k?.startsWith(PREFIX)) continue;
    try {
      all.push([k, Number((JSON.parse(localStorage.getItem(k) ?? "{}") as Place).at) || 0]);
    } catch {
      all.push([k, 0]);
    }
  }
  if (all.length <= KEEP) return;
  all.sort((a, b) => b[1] - a[1]);
  for (const [k] of all.slice(KEEP)) localStorage.removeItem(k);
}

/**
 * Before the book is shown: sets the page, view, part and design panel from
 * the last visit. The layout is not ready yet; the page is kept and checked
 * against the real page count when it is.
 */
export function restorePlace() {
  saveSoon.cancel();
  book = "";
  caret = null;
  const st = S.st;
  if (!st) return;
  const p = st.path ? read(st.path) : null;
  const views: View[] = ["single", "spread", "grid", "continuous"];
  S.current = Math.max(0, Math.floor(Number(p?.page) || 0));
  S.view = p?.view && views.includes(p.view) ? p.view : S.view;
  S.fit = p?.fit ?? true;
  if (!S.fit && Number(p?.zoom) > 0) S.zoom = Math.max(0.2, Math.min(4, Number(p!.zoom)));
  const body = st.parts.find((x) => x.kind === "body")?.id ?? st.parts[0].id;
  S.part = p?.part && st.parts.some((x) => x.id === p.part) ? p.part : body;
  setTab(p?.tab === "text" ? "text" : "parts");
  restoreDesignPlace(p?.design);
}

/** After the text of the part is loaded: the cursor and the scroll of the text, as they were. */
export function restoreCaret() {
  const st = S.st;
  const p = st?.path ? read(st.path) : null;
  book = st?.path ?? "";
  if (!p || p.part !== S.part) return;
  const visible = S.mode === "writing" || S.rightTab === "text";
  if (!visible) return;
  if (p.par) {
    editor.placeCaret(p.par, Math.max(0, Number(p.offset) || 0));
    caret = { parId: p.par, offset: Math.max(0, Number(p.offset) || 0) };
  }
  const sc = editorScroller();
  if (sc && Number(p.scroll) > 0) sc.scrollTop = Number(p.scroll);
}

let wired = false;
/** Keeps the place written down as the user moves. */
export function wirePlace() {
  if (wired) return;
  wired = true;
  const soon = () => {
    if (book) saveSoon();
  };
  for (const ev of ["goto", "current", "part", "tab", "design-place", "layout"]) on(ev, soon);
  on("caret", (d: { parId: string; offset: number }) => {
    caret = { parId: d.parId, offset: d.offset ?? 0 };
    soon();
  });
  document.addEventListener("focusin", soon);
  document.addEventListener("scroll", soon, { capture: true, passive: true });
  window.addEventListener("beforeunload", () => rememberPlace());
  window.addEventListener("pagehide", () => rememberPlace());
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") rememberPlace();
  });
}
