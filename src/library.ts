// The ornaments library: the user's own folder of frames and ornaments,
// read where it is on the disk. A picture goes into the book only when it is
// chosen here.

import { listen } from "@tauri-apps/api/event";
import { call } from "./api";
import { emit, mutate, S } from "./state";
import { h, menu, modal, toast } from "./ui";

export interface LibItem {
  path: string; name: string; folder: string; kind: "frame" | "ornament";
  w: number; h: number; opening: [number, number, number, number] | null; thumb: string;
}
/** A library picture as the book keeps it. */
export interface LibImg { asset: string; w_px: number; h_px: number; opening: [number, number, number, number] | null; name: string }

let scanned: { dir: string | null; items: LibItem[] } | null = null;

async function scan(progress: (done: number, total: number) => void): Promise<{ dir: string | null; items: LibItem[] }> {
  const off = await listen<{ done: number; total: number }>("library-progress", (e) => progress(e.payload.done, e.payload.total));
  try {
    scanned = await call<{ dir: string | null; items: LibItem[] }>("library_scan");
    return scanned;
  } finally {
    off();
  }
}

/** Opens the library to choose a frame or an ornament; resolves with the
 * picture put into the book, or null. */
export function openLibrary(want: "frame" | "ornament" | "all", browse = false): Promise<LibImg | null> {
  return new Promise((resolve) => {
    let done = false;
    const finish = (v: LibImg | null) => {
      if (done) return;
      done = true;
      resolve(v);
    };
    const m = modal(browse ? "ספריית עיטורים ומסגרות" : want === "frame" ? "מסגרת מהספרייה" : "עיטור מהספרייה", { wide: true, onClose: () => finish(null) });
    let kind: "frame" | "ornament" | "all" = want;
    let folder = "";
    let query = "";
    const dirLine = h("span", { class: "muted small ellipsis grow" });
    const kinds = h("div", { class: "seg small" });
    const folders = h("select", { class: "field sel", "aria-label": "תיקייה" }) as HTMLSelectElement;
    const search = h("input", { class: "field", placeholder: "חיפוש לפי שם", "aria-label": "חיפוש" }) as HTMLInputElement;
    const grid = h("div", { class: "lib-grid" });
    const status = h("div", { class: "muted small" });

    const pickDir = async () => {
      const d = await call<string | null>("library_pick_dir").catch((e) => void toast((e as Error).message, { error: true }));
      if (!d) return;
      if (S.init) S.init.settings.ornament_dir = d;
      scanned = null;
      await load();
    };

    const drawKinds = () =>
      kinds.replaceChildren(
        ...([["frame", "מסגרות"], ["ornament", "עיטורים"], ["all", "הכול"]] as const).map(([v, t]) =>
          h("button", { class: kind === v ? "on" : "", text: t, onclick: () => { kind = v; drawKinds(); draw(); } }),
        ),
      );

    function draw() {
      const items = (scanned?.items ?? []).filter(
        (it) => (kind === "all" || it.kind === kind) && (!folder || it.folder === folder) && (!query || it.name.includes(query) || it.folder.includes(query)),
      );
      grid.replaceChildren(
        ...items.map((it) =>
          h(
            "button",
            {
              class: "lib-item",
              title: `${it.folder ? it.folder + " / " : ""}${it.name}\n${it.w}×${it.h} פיקסלים`,
              onclick: async (e: Event) => {
                const b = e.currentTarget as HTMLButtonElement;
                if (browse) return void useMenu(b, it, () => m.close());
                b.disabled = true;
                try {
                  const img = await call<LibImg>("library_use", { path: it.path });
                  finish(img);
                  m.close();
                } catch (err) {
                  toast((err as Error).message, { error: true });
                  b.disabled = false;
                }
              },
            },
            h("img", { src: it.thumb, alt: it.name, loading: "lazy" }),
            h("span", { class: "small ellipsis", text: it.name }),
          ),
        ),
      );
      status.textContent = scanned?.items.length ? `${items.length} מתוך ${scanned.items.length} תמונות` : "";
      if (scanned?.items.length && !items.length) grid.append(h("p", { class: "muted", text: "אין כאן תמונות מהסוג הזה. נסה ״הכול״." }));
    }

    function drawFolders() {
      const names = [...new Set((scanned?.items ?? []).map((i) => i.folder))].sort();
      folders.replaceChildren(h("option", { value: "", text: "כל התיקיות" }), ...names.map((f) => h("option", { value: f, text: f || "(בראש התיקייה)", selected: f === folder })));
      folders.hidden = names.length < 2;
    }

    async function load() {
      const dir = S.init?.settings.ornament_dir ?? null;
      dirLine.textContent = dir ?? "";
      if (!dir) {
        grid.replaceChildren(
          h(
            "div",
            { class: "empty-state" },
            h("p", { class: "strong", text: "עדיין לא נבחרה תיקיית עיטורים" }),
            h("p", { class: "muted", text: "בחר תיקייה עם מסגרות ועיטורים (PNG או JPEG). התמונות נשארות במקומן, ונכנסות לספר רק כשבוחרים אותן." }),
            h("button", { class: "pill primary", text: "בחר תיקייה", onclick: () => void pickDir() }),
          ),
        );
        return;
      }
      if (!scanned) {
        grid.replaceChildren(h("div", { class: "row center" }, h("span", { class: "spinner" }), h("span", { class: "muted", text: "קורא את התיקייה…" })));
        try {
          await scan((d, t) => {
            const p = grid.querySelector(".muted");
            if (p) p.textContent = `קורא את התיקייה… ${d} מתוך ${t} (רק בפעם הראשונה)`;
          });
        } catch (e) {
          grid.replaceChildren(h("div", { class: "empty-state" }, h("p", { class: "bad-t", text: (e as Error).message }), h("button", { class: "pill", text: "בחר תיקייה", onclick: () => void pickDir() })));
          return;
        }
      }
      drawFolders();
      draw();
    }

    folders.addEventListener("change", () => { folder = folders.value; draw(); });
    search.addEventListener("input", () => { query = search.value.trim(); draw(); });
    drawKinds();
    m.body.append(
      h("div", { class: "row" }, dirLine, h("button", { class: "link small", text: "החלף תיקייה", onclick: () => void pickDir() }), h("button", { class: "link small", text: "רענן", title: "קרא שוב את התיקייה", onclick: () => { scanned = null; void load(); } })),
      h("div", { class: "row lib-bar" }, kinds, folders, search),
      grid,
      status,
    );
    void load();
  });
}

/** Puts a library picture into the book and hands it on. */
async function take(path: string): Promise<LibImg | null> {
  try {
    return await call<LibImg>("library_use", { path });
  } catch (e) {
    toast((e as Error).message, { error: true });
    return null;
  }
}

const undo = { action: "בטל", onAction: () => emit("undo-request") };

/** Where a picture chosen from the general library entry goes. */
function useMenu(anchor: HTMLElement, it: LibItem, close: () => void) {
  const st = S.st;
  if (!st) return;
  if (st.readonly) return void toast("הספר פתוח לקריאה בלבד", { error: true });
  const part = st.parts.find((p) => p.id === S.part);
  const textPart = !!part && !part.page && !["cover", "toc", "copyright"].includes(part.kind);
  const run = (f: (img: LibImg) => Promise<unknown>, done: string) => async () => {
    const img = await take(it.path);
    if (!img) return;
    close();
    await f(img);
    toast(done, undo);
  };
  const setCover = (patch: object) => mutate(call("set_cover", { cover: { ...S.st!.cover, ...patch } }));
  const page = part?.page;
  menu(anchor, [
    { label: "מסגרת לשער", onClick: run((img) => setCover({ frame: img }), "המסגרת נוספה לשער") },
    { label: "עיטור בשער, מתחת לשם הספר", onClick: run((img) => setCover({ ornament: img }), "העיטור נוסף לשער") },
    {
      label: "עיטור בפתיחת כל פרק",
      onClick: run((img) => mutate(call("set_chapter_ornament", { img, pos: S.st!.chapter_orn_pos || "before" })), "העיטור נוסף לכל פתיחת פרק"),
    },
    { label: "", sep: true, onClick: () => {} },
    ...(part && page
      ? [
          { label: `מסגרת ל״${part.name}״`, onClick: run((img) => mutate(call("set_page_tpl", { partId: part.id, tpl: { ...page, look: "img", frame_img: img } })), "המסגרת הוחלפה") },
          { label: `עיטור ל״${part.name}״`, onClick: run((img) => mutate(call("set_page_tpl", { partId: part.id, tpl: { ...page, ornament: "img", orn_img: img } })), "העיטור הוחלף") },
        ]
      : []),
    {
      label: textPart ? `תמונה בטקסט של ״${part!.name}״, במקום הסמן` : "תמונה בטקסט (בחר קודם חלק עם טקסט)",
      disabled: !textPart,
      onClick: async () => {
        close();
        const { editor } = await import("./editor");
        await editor.insertImage(it.path);
      },
    },
  ]);
}

/** The general entry: the whole library, and a choice of where each picture goes. */
export function browseLibrary() {
  if (!S.st) return void toast("פתח ספר כדי להשתמש בספריית העיטורים");
  void openLibrary("all", true);
}

/** A row in a form: the library picture used for something, to choose,
 * change or take away. */
export function libSlot(label: string, want: "frame" | "ornament", cur: LibImg | null | undefined, set: (img: LibImg | null) => void | Promise<unknown>): HTMLElement {
  const ro = !!S.st?.readonly;
  return h(
    "div",
    { class: "lib-slot" },
    h("span", { class: "small strong", text: label }),
    h("span", { class: "muted small ellipsis grow", text: cur ? cur.name : "בלי" }),
    h("button", {
      class: "pill small",
      text: cur ? "החלף" : "בחר מהספרייה",
      disabled: ro,
      onclick: async () => {
        const img = await openLibrary(want);
        if (img) await set(img);
      },
    }),
    cur ? h("button", { class: "link small", text: "הסר", disabled: ro, onclick: () => void set(null) }) : null,
  );
}
