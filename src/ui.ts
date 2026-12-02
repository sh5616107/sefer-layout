import { iconSvg } from "./icons";
import type { Merge } from "./api";

type Child = Node | string | number | null | undefined | false;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props?: Record<string, any> | null,
  ...children: (Child | Child[])[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  if (props) {
    for (const [k, v] of Object.entries(props)) {
      if (v === undefined || v === null || v === false) continue;
      if (k === "class") el.className = v;
      else if (k === "text") el.textContent = v;
      else if (k === "html") el.innerHTML = v;
      else if (k === "style" && typeof v === "object") Object.assign(el.style, v);
      else if (k.startsWith("on") && typeof v === "function") el.addEventListener(k.slice(2).toLowerCase(), v);
      else if (k === "dataset") Object.assign(el.dataset, v);
      else if (k in el && k !== "list") (el as any)[k] = v;
      else el.setAttribute(k, v === true ? "" : String(v));
    }
  }
  for (const c of children.flat()) {
    if (c === null || c === undefined || c === false) continue;
    el.append(c instanceof Node ? c : String(c));
  }
  return el;
}

export const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

export function debounce<A extends unknown[]>(fn: (...a: A) => void, ms: number) {
  let t: number | undefined;
  const d = (...a: A) => {
    clearTimeout(t);
    t = window.setTimeout(() => fn(...a), ms);
  };
  d.flush = (...a: A) => {
    clearTimeout(t);
    fn(...a);
  };
  d.cancel = () => clearTimeout(t);
  return d;
}

export function toast(text: string, opts: { action?: string; onAction?: () => void; error?: boolean; ms?: number } = {}) {
  let host = document.getElementById("toasts");
  if (!host) {
    host = h("div", { id: "toasts", class: "toasts" });
    document.body.append(host);
  }
  // The same message again (a repeated layout error, say) replaces the old one.
  for (const old of host.querySelectorAll<HTMLElement>(".toast")) {
    if (old.dataset.text === text) old.remove();
  }
  const t = h("div", { class: "toast" + (opts.error ? " err" : ""), role: opts.error ? "alert" : "status", dataset: { text } }, h("span", { text }));
  if (opts.action) {
    t.append(
      h("button", {
        class: "link",
        text: opts.action,
        onclick: () => {
          opts.onAction?.();
          t.remove();
        },
      }),
    );
  }
  host.append(t);
  setTimeout(() => t.remove(), opts.ms ?? (opts.error ? 7000 : 4500));
}

export interface ModalHandle { el: HTMLElement; body: HTMLElement; close: () => void }

export function modal(title: string, opts: { width?: number; wide?: boolean; onClose?: () => void } = {}): ModalHandle {
  const back = h("div", { class: "modal-back" });
  const body = h("div", { class: "modal-body" });
  const box = h(
    "div",
    { class: "modal", role: "dialog", "aria-label": title, style: { width: (opts.width ?? (opts.wide ? 880 : 460)) + "px" } },
    h(
      "div",
      { class: "modal-head" },
      h("span", { class: "strong", text: title }),
      h("button", { class: "icon", "aria-label": "סגור", title: "סגור (Esc)", html: iconSvg("close"), onclick: () => close() }),
    ),
    body,
  );
  back.append(box);
  const close = () => {
    back.remove();
    document.removeEventListener("keydown", onKey, true);
    opts.onClose?.();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      close();
    }
  };
  document.addEventListener("keydown", onKey, true);
  back.addEventListener("mousedown", (e) => {
    if (e.target === back) close();
  });
  document.body.append(back);
  return { el: box, body, close };
}

export function confirmBox(text: string, ok = "אישור", cancel = "ביטול", danger = false): Promise<boolean> {
  return new Promise((resolve) => {
    let done = false;
    const m = modal("אישור", {
      width: 420,
      onClose: () => {
        if (!done) resolve(false);
      },
    });
    m.body.append(
      h("p", { class: "para", text }),
      h(
        "div",
        { class: "row end" },
        h("button", { class: "pill", text: cancel, onclick: () => m.close() }),
        h("button", {
          class: "pill " + (danger ? "danger-solid" : "primary"),
          text: ok,
          onclick: () => {
            done = true;
            m.close();
            resolve(true);
          },
        }),
      ),
    );
  });
}

/** Asks for a short name in a small box; resolves to it, or to null when cancelled. */
export function askName(title: string, placeholder: string): Promise<string | null> {
  return new Promise((resolve) => {
    let done = false;
    const m = modal(title, { width: 380, onClose: () => { if (!done) resolve(null); } });
    const inp = h("input", { class: "field", dir: "rtl", placeholder, "aria-label": title }) as HTMLInputElement;
    const ok = () => {
      const v = inp.value.trim();
      if (!v) return void inp.focus();
      done = true;
      m.close();
      resolve(v);
    };
    inp.addEventListener("keydown", (e) => { if (e.key === "Enter") ok(); });
    m.body.append(inp, h("div", { class: "row end" }, h("button", { class: "pill", text: "ביטול", onclick: () => m.close() }), h("button", { class: "pill primary", text: "אישור", onclick: ok })));
    setTimeout(() => inp.focus(), 0);
  });
}

export function menu(anchor: HTMLElement, items: { label: string; hint?: string; onClick: () => void; disabled?: boolean; sep?: boolean }[]) {
  document.querySelectorAll(".menu").forEach((m) => m.remove());
  const r = anchor.getBoundingClientRect();
  const m = h("div", { class: "menu", role: "menu" });
  for (const it of items) {
    if (it.sep) {
      m.append(h("div", { class: "menu-sep" }));
      continue;
    }
    m.append(
      h(
        "button",
        {
          class: "menu-item",
          role: "menuitem",
          disabled: it.disabled,
          onclick: () => {
            close(false);
            it.onClick();
          },
        },
        h("span", { text: it.label }),
        it.hint ? h("span", { class: "muted", text: it.hint }) : null,
      ),
    );
  }
  document.body.append(m);
  const w = m.offsetWidth;
  const left = Math.min(Math.max(8, r.right - w), window.innerWidth - w - 8);
  const top = r.bottom + 4 + m.offsetHeight > window.innerHeight ? Math.max(8, r.top - 4 - m.offsetHeight) : r.bottom + 4;
  m.style.left = left + "px";
  m.style.top = top + "px";
  const close = (refocus: boolean) => {
    m.remove();
    document.removeEventListener("mousedown", off, true);
    document.removeEventListener("keydown", onKey, true);
    if (refocus) anchor.focus();
  };
  const off = (e: Event) => {
    if (!m.contains(e.target as Node)) close(false);
  };
  // Arrows move between the items, Esc closes and returns to the button.
  const onKey = (e: KeyboardEvent) => {
    if (!m.isConnected) return close(false);
    const btns = [...m.querySelectorAll<HTMLButtonElement>(".menu-item:not(:disabled)")];
    const i = btns.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && btns.length) {
      e.preventDefault();
      e.stopPropagation();
      const n = btns.length;
      const next = i < 0 ? (e.key === "ArrowDown" ? 0 : n - 1) : (i + (e.key === "ArrowDown" ? 1 : n - 1)) % n;
      btns[next].focus();
    } else if (e.key === "Tab") close(false);
  };
  document.addEventListener("keydown", onKey, true);
  setTimeout(() => document.addEventListener("mousedown", off, true), 0);
}

export function fmtDate(secs: string): string {
  const n = Number(secs);
  if (!n) return "";
  const d = new Date(n * 1000);
  const days = Math.floor((Date.now() - d.getTime()) / 86400000);
  if (days <= 0) return "היום";
  if (days === 1) return "אתמול";
  if (days < 30) return `לפני ${days} ימים`;
  return d.toLocaleDateString("he-IL");
}

export const kindNames: Record<string, string> = {
  cover: "שער", copyright: "גב השער", approvals: "הסכמות ומכתבי ברכה", preface: "הקדמה", toc: "תוכן עניינים",
  body: "גוף הספר", appendix: "נספח", index: "מפתח", dedication: "הקדשה ולעילוי נשמת", notes: "הערות ותיקונים",
  blank: "עמוד ריק", other: "אחר",
};

export const MM_PER: Record<string, number> = { mm: 1, cm: 10, in: 25.4, pt: 25.4 / 72 };
export function unitLabel(u: string) {
  return ({ mm: "מ״מ", cm: "ס״מ", in: "אינץ׳", pt: "נק׳" } as Record<string, string>)[u] ?? u;
}

let svgSeq = 0;
/** Page SVGs reuse the ids g0, g1, ... for their glyphs. Several pages and
 * thumbnails live in one document, so every injection gets its own prefix;
 * otherwise `<use>` picks the glyph from whichever SVG came first. */
export function uniqueSvg(svg: string): string {
  const pre = `s${++svgSeq}_`;
  return svg.replace(/id="(g\d+)"/g, `id="${pre}$1"`).replace(/href="#(g\d+)"/g, `href="#${pre}$1"`);
}

/** A menu at a point on the screen (a right click). */
export function menuAt(x: number, y: number, items: Parameters<typeof menu>[1]) {
  const spot = h("div", { style: { position: "fixed", left: `${x}px`, top: `${y}px`, width: "0", height: "0" } });
  document.body.append(spot);
  menu(spot, items);
  spot.remove();
}

/** The bar at the bottom of the window that says what is selected and what
 * can be done with it. One at a time; `null` takes it away. */
export function selectionBar(owner: string, text: string | null, actions: { label: string; danger?: boolean; title?: string; onClick: (e: MouseEvent) => void }[] = []) {
  let bar = document.getElementById("sel-bar");
  if (!text) {
    if (bar && bar.dataset.owner === owner) bar.remove();
    return;
  }
  if (!bar) {
    bar = h("div", { id: "sel-bar", class: "sel-bar", role: "toolbar" });
    document.body.append(bar);
  }
  bar.dataset.owner = owner;
  bar.replaceChildren(
    h("span", { class: "sel-bar-text", text }),
    ...actions.map((a) =>
      h("button", {
        class: "sel-bar-btn" + (a.danger ? " danger" : ""),
        text: a.label,
        title: a.title,
        // The selection lives on the focus; a click on the bar must not take it.
        onmousedown: (e: Event) => e.preventDefault(),
        onclick: a.onClick,
      }),
    ),
  );
}

/** Between the cells of a table row pasted as one paragraph (as in the Word
 * import). */
export const CELL_SEP = " | ";

/** The plain text of a paste. A table (copied from Word or a web page) comes
 * as one line per row with tabs between its cells: each row stays one line,
 * its cells side by side with `CELL_SEP` and its empty cells left out. Any
 * other tab is a space. */
export function pastedText(e: ClipboardEvent): string {
  const raw = e.clipboardData?.getData("text/plain") ?? "";
  const html = e.clipboardData?.getData("text/html") ?? "";
  if (!raw.includes("\t")) return raw;
  if (!/<table[\s>]/i.test(html)) return raw.replace(/\t+/g, " ");
  return raw
    .split(/\r\n?|\n/)
    .map((l) => l.split("\t").map((c) => c.trim()).filter((c) => c !== "").join(CELL_SEP))
    .join("\n");
}

/** A table pasted in (from Word, a spreadsheet or a web page): the rows,
 * each a list of its cells' text, with a line break between the paragraphs
 * of a cell and the cells that a merged one covers (`colspan`, `rowspan`)
 * left empty; and its merged cells. Null when the clipboard holds no
 * table, or holds text besides it. */
export function pastedTable(e: ClipboardEvent): { rows: string[][]; merges: Merge[] } | null {
  const html = e.clipboardData?.getData("text/html") ?? "";
  if (!/<table[\s>]/i.test(html)) return null;
  const doc = new DOMParser().parseFromString(html, "text/html");
  const tables = [...doc.body.querySelectorAll("table")].filter((t) => !t.parentElement?.closest("table"));
  if (!tables.length) return null;
  const rest = doc.body.cloneNode(true) as HTMLElement;
  rest.querySelectorAll("table, style, script").forEach((t) => t.remove());
  if ((rest.textContent ?? "").replace(/[\s\u00a0]+/g, "")) return null;
  const flat = (s: string) => s.replace(/[ \t\n\r\f\v\u00a0]+/g, " ").trim();
  const cellText = (c: HTMLElement) => {
    c.querySelectorAll("br").forEach((b) => b.replaceWith("\u2028"));
    const blocks = [...c.querySelectorAll<HTMLElement>("p, div, li, h1, h2, h3, h4, h5, h6")].filter((b) => !b.querySelector("p, div, li, h1, h2, h3, h4, h5, h6"));
    const parts = (blocks.length ? blocks.map((b) => b.textContent ?? "") : [c.textContent ?? ""]).map(flat).filter(Boolean);
    return parts.join("\u2028").replace(/ ?\u2028 ?/g, "\u2028").replace(/^\u2028+|\u2028+$/g, "");
  };
  const rows: string[][] = [];
  const merges: Merge[] = [];
  for (const t of tables) {
    // The places that a cell from a row above covers (`rowspan`), by row and column.
    const taken = new Set<string>();
    for (const tr of t.querySelectorAll("tr")) {
      if (tr.closest("table") !== t) continue;
      const k = rows.length;
      const row: string[] = [];
      const skip = () => {
        while (taken.has(`${k},${row.length}`)) row.push("");
      };
      for (const c of [...tr.children] as HTMLElement[]) {
        if (c.tagName !== "TD" && c.tagName !== "TH") continue;
        skip();
        const col = row.length;
        const cols = Math.max(1, Math.min(Number(c.getAttribute("colspan")) || 1, 50));
        const down = Math.max(1, Math.min(Number(c.getAttribute("rowspan")) || 1, 500));
        row.push(cellText(c));
        for (let i = 1; i < cols; i++) row.push("");
        for (let r = 1; r < down; r++) for (let i = 0; i < cols; i++) taken.add(`${k + r},${col + i}`);
        if (cols > 1 || down > 1) merges.push({ row: k, col, rows: down, cols });
      }
      skip();
      if (row.length) rows.push(row);
    }
  }
  if (!rows.length) return null;
  // A cell over more rows than the table has goes down to its last row.
  const all = merges.map((m) => ({ ...m, rows: Math.min(m.rows, rows.length - m.row) })).filter((m) => m.rows * m.cols > 1);
  return { rows, merges: all };
}
