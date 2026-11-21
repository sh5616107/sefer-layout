import { h } from "./ui";

/** A side panel whose width the user drags. The width lives in a CSS variable. */
type Edge = {
  /** The CSS variable the grid reads, e.g. --parts-w. */
  cssVar: string;
  /** The panel itself, to measure. */
  panel: HTMLElement;
  /** Which edge of the container the panel sits on. */
  side: "right" | "left";
  /** Where the handle goes; it is positioned against this element. */
  container: HTMLElement;
  label: string;
};

const MIN = 170;
/** The pages, or the text, keep at least this much between the panels. */
const KEEP_CENTER = 320;

function load(v: string): number | null {
  try {
    const n = Number(localStorage.getItem(`w${v}`));
    return n > 0 ? n : null;
  } catch {
    return null;
  }
}
function store(v: string, n: number | null) {
  try {
    if (n === null) localStorage.removeItem(`w${v}`);
    else localStorage.setItem(`w${v}`, String(Math.round(n)));
  } catch {
    /* only a convenience */
  }
}

function setWidth(e: Edge, n: number | null) {
  if (n === null) document.documentElement.style.removeProperty(e.cssVar);
  else document.documentElement.style.setProperty(e.cssVar, `${Math.round(n)}px`);
}
function current(e: Edge): number {
  return e.panel.getBoundingClientRect().width;
}
function clamp(e: Edge, n: number): number {
  const max = Math.max(MIN, e.container.clientWidth - KEEP_CENTER - 200);
  return Math.max(MIN, Math.min(max, n));
}

function splitter(e: Edge, cls: string) {
  const handle = h("div", {
    class: `splitter ${cls}`,
    role: "separator",
    tabindex: "0",
    "aria-orientation": "vertical",
    "aria-label": e.label,
    title: "גררו כדי לשנות את הרוחב · לחיצה כפולה מחזירה לרוחב הרגיל",
  });
  const saved = load(e.cssVar);
  if (saved) setWidth(e, saved);

  handle.addEventListener("pointerdown", (ev) => {
    if (ev.button !== 0) return;
    ev.preventDefault();
    handle.setPointerCapture(ev.pointerId);
    handle.classList.add("drag");
    document.body.classList.add("resizing");
    const move = (m: PointerEvent) => {
      const r = e.container.getBoundingClientRect();
      setWidth(e, clamp(e, e.side === "right" ? r.right - m.clientX : m.clientX - r.left));
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      handle.classList.remove("drag");
      document.body.classList.remove("resizing");
      store(e.cssVar, current(e));
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  });
  handle.addEventListener("dblclick", () => {
    setWidth(e, null);
    store(e.cssVar, null);
  });
  handle.addEventListener("keydown", (ev) => {
    // The arrow points the way the edge moves.
    const d = ev.key === "ArrowLeft" ? -1 : ev.key === "ArrowRight" ? 1 : 0;
    if (!d) return;
    ev.preventDefault();
    ev.stopPropagation();
    const grow = e.side === "right" ? -d : d;
    const n = clamp(e, current(e) + grow * (ev.shiftKey ? 48 : 16));
    setWidth(e, n);
    store(e.cssVar, n);
  });
  e.container.append(handle);
}

/** Handles on the inner edge of each side panel, in the normal view and in writing mode. */
export function mountSplitters() {
  const ws = document.querySelector<HTMLElement>(".workspace")!;
  const wr = document.getElementById("writing")!;
  splitter({ cssVar: "--parts-w", panel: document.getElementById("parts-panel")!, side: "right", container: ws, label: "רוחב פאנל החלקים" }, "split-parts");
  splitter({ cssVar: "--design-w", panel: document.getElementById("design-panel")!, side: "left", container: ws, label: "רוחב פאנל העיצוב" }, "split-design");
  splitter({ cssVar: "--wnav-w", panel: document.getElementById("w-nav")!, side: "right", container: wr, label: "רוחב הניווט בפרקים" }, "split-wnav");
  splitter({ cssVar: "--wnotes-w", panel: document.getElementById("w-notes")!, side: "left", container: wr, label: "רוחב פאנל ההערות" }, "split-wnotes");
}
