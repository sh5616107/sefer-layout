import { listen } from "@tauri-apps/api/event";
import { call, InitInfo, LayoutInfo, Structure } from "./api";
import { debounce, toast } from "./ui";

export type Mode = "writing" | "normal" | "layout";
export type View = "single" | "spread" | "grid" | "continuous";
export type LeftPanel = "design" | "errors" | "proof";

export const S = {
  init: null as InitInfo | null,
  st: null as Structure | null,
  lay: null as LayoutInfo | null,
  busy: false,
  mode: "normal" as Mode,
  view: "spread" as View,
  zoom: 1,
  fit: true,
  current: 0,
  part: "",
  leftPanel: "design" as LeftPanel,
  rightTab: "parts" as "parts" | "text",
  saveState: "saved" as "saved" | "saving" | "failed",
  saveError: "",
  marks: false,
  layoutError: "",
};

const bus = new EventTarget();
export const emit = (name: string, detail?: unknown) => bus.dispatchEvent(new CustomEvent(name, { detail }));
export const on = (name: string, fn: (d: any) => void) => {
  const f = (e: Event) => fn((e as CustomEvent).detail);
  bus.addEventListener(name, f);
  return () => bus.removeEventListener(name, f);
};

export async function refreshStructure() {
  try {
    S.st = await call<Structure>("structure");
  } catch {
    S.st = null;
  }
  if (S.st && !S.st.parts.some((p) => p.id === S.part)) {
    S.part = S.st.parts.find((p) => p.kind === "body")?.id ?? S.st.parts[0]?.id ?? "";
  }
  emit("structure");
}

export async function refreshLayout() {
  try {
    S.lay = await call<LayoutInfo>("layout_info");
  } catch {
    S.lay = null;
  }
  if (S.lay?.ready) {
    const n = S.lay.pages.length;
    if (S.current >= n) S.current = Math.max(0, n - 1);
  }
  emit("layout");
}

const doSave = async () => {
  if (!S.st || S.st.readonly || !S.st.path) return;
  S.saveState = "saving";
  emit("save");
  try {
    await call("save_book");
    S.saveState = "saved";
    S.saveError = "";
    if (S.st) S.st.dirty = false;
  } catch (e) {
    S.saveState = "failed";
    S.saveError = (e as Error).message;
    setTimeout(() => {
      if (S.saveState === "failed") saveSoon();
    }, 10000);
  }
  emit("save");
};
export const saveSoon = debounce(() => void doSave(), 2500);
export const saveNow = () => {
  saveSoon.cancel();
  return doSave();
};

/** Runs a command that changes the book, then refreshes and schedules a save. */
export async function mutate<T>(p: Promise<T>): Promise<T> {
  // Marked busy before the change is known to be done: a short layout can
  // finish (and clear it) before the command's answer comes back, and must
  // not leave the pages marked as laying out for good.
  S.busy = true;
  emit("busy");
  try {
    const r = await p;
    await refreshStructure();
    if (S.st) S.st.dirty = true;
    S.saveState = "saving";
    emit("save");
    saveSoon();
    return r;
  } catch (e) {
    // Nothing changed, so no layout is coming to clear the mark.
    S.busy = false;
    emit("busy");
    toast((e as Error).message, { error: true });
    throw e;
  }
}

export async function wireBackendEvents() {
  await listen("layout-start", () => {
    S.busy = true;
    emit("busy");
  });
  await listen("layout-done", async () => {
    S.busy = false;
    S.layoutError = "";
    await refreshLayout();
    emit("busy");
  });
  await listen("layout-error", (e) => {
    S.busy = false;
    S.layoutError = String(e.payload);
    toast(S.layoutError, { error: true });
    emit("busy");
  });
}

export function pageOf(partId: string): number {
  const l = S.lay;
  if (!l) return 0;
  const i = l.pages.findIndex((p) => p.part_id === partId && !p.blank);
  return Math.max(0, i);
}

export function goTo(i: number) {
  const n = S.lay?.pages.length ?? 0;
  if (n === 0) return;
  S.current = Math.max(0, Math.min(n - 1, i));
  emit("goto");
}

export function labelRange(partId: string): string {
  const l = S.lay;
  if (!l) return "";
  const idx = l.pages.map((p, i) => ({ p, i })).filter((x) => x.p.part_id === partId && !x.p.blank);
  if (!idx.length) return "";
  const a = l.pages[idx[0].i].label;
  const b = l.pages[idx[idx.length - 1].i].label;
  if (!a && !b) return `${idx.length} עמ׳`;
  return a === b ? a : `${a}–${b}`;
}

export function openErrors() {
  if (!S.lay) return 0;
  return S.lay.diags.filter((d) => d.severity === "error" && d.status !== "waived").length;
}
