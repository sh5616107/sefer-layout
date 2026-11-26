// Moving a heading with all its content (the text under it and its own
// sub-headings), as in Word's navigation pane: drag it in the list of
// headings at the side, or move it up or down from its menu.

import { call, Part } from "./api";
import { editor } from "./editor";
import { emit, mutate, S } from "./state";
import { menuAt, toast } from "./ui";

type Head = Part["headings"][number];

/** Where moving the heading `i` up (-1) or down (1) among the headings of its
 * own level under the same parent puts it: the paragraph it goes before
 * (null: the end of the part), or undefined when it cannot go that way. */
export function siblingTarget(heads: Head[], i: number, dir: -1 | 1): string | null | undefined {
  const d = heads[i].depth;
  if (dir < 0) {
    for (let j = i - 1; j >= 0; j--) {
      if (heads[j].depth < d) return undefined;
      if (heads[j].depth === d) return heads[j].id;
    }
    return undefined;
  }
  const k = heads.findIndex((x, j) => j > i && x.depth <= d);
  if (k < 0 || heads[k].depth < d) return undefined;
  const m = heads.findIndex((x, j) => j > k && x.depth <= d);
  return m < 0 ? null : heads[m].id;
}

export async function moveHeading(part: Part, id: string, before: string | null) {
  await editor.flushAll();
  let moved = false;
  try {
    moved = await mutate(call<boolean>("move_heading", { partId: part.id, id, before }));
  } catch {
    return;
  }
  if (!moved) return;
  if (editor.partId === part.id && (S.rightTab === "text" || S.mode === "writing")) {
    await editor.load(part.id);
    void editor.focusPar(id);
  }
  toast("הכותרת הוזזה עם כל התוכן שלה", { action: "בטל", onAction: () => emit("undo-request") });
}

/** The right-click menu of a heading in the side list. */
export function headMenu(e: MouseEvent, part: Part, i: number, more: Parameters<typeof menuAt>[2] = []) {
  e.preventDefault();
  const heads = part.headings;
  const ro = !!S.st?.readonly;
  const up = siblingTarget(heads, i, -1);
  const down = siblingTarget(heads, i, 1);
  menuAt(e.clientX, e.clientY, [
    { label: "הזז למעלה (עם התוכן)", disabled: ro || up === undefined, onClick: () => void moveHeading(part, heads[i].id, up!) },
    { label: "הזז למטה (עם התוכן)", disabled: ro || down === undefined, onClick: () => void moveHeading(part, heads[i].id, down!) },
    ...more,
  ]);
}

/** Drags a heading in a side list with pointer events (the window takes HTML
 * drag-and-drop for dropping files). `items` are the list's heading rows, in
 * the order of `part.headings`, each with `data-head` set to its id.
 * `maxDepth`: the deepest level the list shows, so a drop after a heading
 * goes after the headings under it that the list leaves out. */
export function startHeadDrag(e: PointerEvent, row: HTMLElement, items: () => HTMLElement[], part: Part, id: string, maxDepth = 99) {
  if (e.button !== 0 || S.st?.readonly) return;
  let target: { el: HTMLElement; after: boolean } | null = null;
  let moved = false;
  const clear = () => items().forEach((x) => x.classList.remove("drop-before", "drop-after"));
  const move = (ev: PointerEvent) => {
    if (!moved && Math.abs(ev.clientY - e.clientY) < 5) return;
    moved = true;
    row.classList.add("dragging");
    document.body.style.cursor = "grabbing";
    clear();
    target = null;
    const all = items();
    for (const it of all) {
      const r = it.getBoundingClientRect();
      if (ev.clientY >= r.top && ev.clientY < r.bottom) {
        const after = ev.clientY >= r.top + r.height / 2;
        it.classList.add(after ? "drop-after" : "drop-before");
        target = { el: it, after };
        break;
      }
    }
    const last = all[all.length - 1];
    if (!target && last && ev.clientY >= last.getBoundingClientRect().bottom) {
      last.classList.add("drop-after");
      target = { el: last, after: true };
    }
  };
  const up = () => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    document.body.style.cursor = "";
    row.classList.remove("dragging");
    clear();
    if (!moved) return;
    // The click that ends a drag must not also jump to the heading.
    const swallow = (c: MouseEvent) => { c.stopPropagation(); c.preventDefault(); };
    window.addEventListener("click", swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener("click", swallow, { capture: true }), 0);
    const t = target as { el: HTMLElement; after: boolean } | null;
    if (!t) return;
    const heads = part.headings;
    const at = heads.findIndex((x) => x.id === t.el.dataset.head);
    if (at < 0) return;
    const before = t.after ? heads.slice(at + 1).find((x) => x.depth <= maxDepth)?.id ?? null : heads[at].id;
    void moveHeading(part, id, before);
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
}
