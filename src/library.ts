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
  /** From the program's own library: its kind there, and what a frame suits. */
  pack?: boolean; cat?: "divider" | "end" | "frame" | "gate" | "half"; use_for?: string;
}
/** A library picture as the book keeps it. */
export interface LibImg { asset: string; w_px: number; h_px: number; opening: [number, number, number, number] | null; name: string; inset?: number; inset_tb?: [number, number] }
interface PackStatus { installed: boolean; name: string; version: string; count: number; license: string }

let scanned: { dir: string | null; items: LibItem[]; pack: LibItem[] } | null = null;
/** Which library the window opened on last time. */
let lastSource: "pack" | "folder" | null = null;

async function scan(progress: (done: number, total: number) => void): Promise<{ dir: string | null; items: LibItem[]; pack: LibItem[] }> {
  const off = await listen<{ done: number; total: number }>("library-progress", (e) => progress(e.payload.done, e.payload.total));
  try {
    scanned = await call<{ dir: string | null; items: LibItem[]; pack: LibItem[] }>("library_scan");
    return scanned;
  } finally {
    off();
  }
}

type Cat = "divider" | "end" | "frame" | "gate" | "half" | "all";

/** Opens the library to choose a frame or an ornament; resolves with the
 * picture put into the book, or null. */
export function openLibrary(want: "frame" | "ornament" | "all", browse = false, startCat?: Cat): Promise<LibImg | null> {
  return new Promise((resolve) => {
    let done = false;
    const finish = (v: LibImg | null) => {
      if (done) return;
      done = true;
      resolve(v);
    };
    const m = modal(browse ? "ספריית עיטורים ומסגרות" : want === "frame" ? "בחירת מסגרת" : "בחירת עיטור", { wide: true, onClose: () => finish(null) });
    let source: "pack" | "folder" = lastSource ?? "pack";
    let cat: Cat = startCat ?? (want === "frame" ? "frame" : want === "ornament" ? "divider" : "all");
    let kind: "frame" | "ornament" | "all" = want;
    let folder = "";
    let query = "";
    let pack: PackStatus | null = null;
    const sources = h("div", { class: "seg" });
    const head = h("div", { class: "lib-head" });
    const kinds = h("div", { class: "seg small" });
    const folders = h("select", { class: "field sel", "aria-label": "תיקייה" }) as HTMLSelectElement;
    const search = h("input", { class: "field", placeholder: "חיפוש לפי שם", "aria-label": "חיפוש" }) as HTMLInputElement;
    const bar = h("div", { class: "row lib-bar" }, kinds, folders, search);
    const grid = h("div", { class: "lib-grid" });
    const status = h("div", { class: "muted small" });

    const pickDir = async () => {
      const d = await call<string | null>("library_pick_dir").catch((e) => void toast((e as Error).message, { error: true }));
      if (!d) return;
      if (S.init) S.init.settings.ornament_dir = d;
      scanned = null;
      await load();
    };

    /** Downloads (or imports) the program's library, then shows it. */
    const getPack = async (how: "download" | "import", btn?: HTMLButtonElement) => {
      if (btn) {
        btn.disabled = true;
        btn.replaceChildren(h("span", { class: "spinner" }), document.createTextNode(how === "download" ? " מוריד…" : " מייבא…"));
      }
      try {
        const old = pack?.version;
        const st = await call<PackStatus | null>(how === "download" ? "libpack_download" : "libpack_import");
        if (!st) return;
        pack = st;
        scanned = null;
        toast(old && old === st.version ? "ספריית העיטורים מעודכנת" : `ספריית העיטורים הותקנה: ${st.count} עיטורים ומסגרות`);
        await load();
      } catch (e) {
        toast((e as Error).message, { error: true, ms: 9000 });
      } finally {
        if (btn?.isConnected) {
          btn.disabled = false;
          draw();
        }
      }
    };

    const drawSources = () =>
      sources.replaceChildren(
        ...([["pack", "ספריית כתר הספר"], ["folder", "התיקייה שלי"]] as const).map(([v, t]) =>
          h("button", { class: source === v ? "on" : "", text: t, onclick: () => { source = lastSource = v; folder = ""; drawSources(); drawKinds(); drawHead(); draw(); } }),
        ),
      );

    function drawKinds() {
      if (source === "pack") {
        const opts: [Cat, string][] =
          want === "frame"
            ? [["frame", "מסגרות"], ["gate", "שערים"]]
            : want === "ornament"
              ? [["divider", "מתחת לכותרת"], ["end", "סוף חבורה"], ["half", "לקו ההערות"], ["all", "הכול"]]
              : [["divider", "מתחת לכותרת"], ["end", "סוף חבורה"], ["half", "לקו ההערות"], ["frame", "מסגרות"], ["gate", "שערים"], ["all", "הכול"]];
        kinds.hidden = !opts.length;
        kinds.replaceChildren(...opts.map(([v, t]) => h("button", { class: cat === v ? "on" : "", text: t, onclick: () => { cat = v; drawKinds(); draw(); } })));
      } else {
        kinds.hidden = false;
        kinds.replaceChildren(
          ...([["frame", "מסגרות"], ["ornament", "עיטורים"], ["all", "הכול"]] as const).map(([v, t]) =>
            h("button", { class: kind === v ? "on" : "", text: t, onclick: () => { kind = v; drawKinds(); draw(); } }),
          ),
        );
      }
    }

    function drawHead() {
      if (source === "pack") {
        head.replaceChildren(
          ...(pack?.installed
            ? [
                h("span", { class: "muted small grow", text: `גרסה ${pack.version} · ${pack.count} עיטורים ומסגרות`, title: pack.license }),
                h("button", { class: "link small", text: "בדוק עדכון", title: "הורד שוב את ספריית העיטורים, אם יצאה גרסה חדשה", onclick: (e: Event) => void getPack("download", e.currentTarget as HTMLButtonElement) }),
                h("button", { class: "link small", text: "ייבוא מקובץ", title: "קובץ keter-ornaments.json שהורד ידנית", onclick: () => void getPack("import") }),
              ]
            : []),
        );
      } else {
        const dir = scanned?.dir ?? S.init?.settings.ornament_dir ?? null;
        head.replaceChildren(
          h("span", { class: "muted small ellipsis grow", text: dir ?? "" }),
          ...(dir
            ? [
                h("button", { class: "link small", text: "החלף תיקייה", onclick: () => void pickDir() }),
                h("button", { class: "link small", text: "רענן", title: "קרא שוב את התיקייה", onclick: () => { scanned = null; void load(); } }),
              ]
            : []),
        );
      }
    }

    function packEmpty(): HTMLElement {
      const dl = h("button", { class: "pill primary", text: "הורד את ספריית העיטורים" }) as HTMLButtonElement;
      dl.onclick = () => void getPack("download", dl);
      return h(
        "div",
        { class: "empty-state lib-welcome" },
        h("div", { class: "lib-welcome-art", html: WELCOME_ART }),
        h("p", { class: "strong", text: "ספריית העיטורים של כתר הספר" }),
        h("p", { class: "muted", text: "עיטורים מתחת לכותרות, עיטורים לסוף כל חבורה, מסגרות לדף הקדשה ולעילוי נשמת, ושערים מפוארים לעמוד השער. הכול צויר במיוחד לתוכנה, כקווים חדים שנראים טוב בכל גודל, ומותר להשתמש בהם בכל ספר בלי חשש לזכויות יוצרים." }),
        h("p", { class: "muted small", text: "ההורדה קטנה (פחות ממגה־בייט) ונעשית פעם אחת." }),
        h("div", { class: "row center" }, dl, h("button", { class: "link small", text: "ייבוא מקובץ", onclick: () => void getPack("import") })),
      );
    }

    function card(it: LibItem): HTMLElement {
      const wide = it.cat === "divider" || it.cat === "half" || (it.pack && it.h > 0 && it.w / it.h > 2.6);
      return h(
        "button",
        {
          class: "lib-item" + (wide ? " wide" : "") + (it.cat === "frame" || it.cat === "gate" ? " tall" : ""),
          title: it.pack ? `${it.folder} / ${it.name}${it.use_for ? `\nמתאימה ל${it.use_for}` : ""}` : `${it.folder ? it.folder + " / " : ""}${it.name}\n${it.w}×${it.h} פיקסלים`,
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
        h("img", { src: it.thumb, alt: it.name, loading: "lazy", draggable: false }),
        h("span", { class: "small ellipsis", text: it.name }),
        it.use_for ? h("span", { class: "lib-tag", text: it.use_for }) : null,
      );
    }

    function draw() {
      folders.hidden = source === "pack" || folders.options.length < 3;
      if (source === "pack") {
        const all = scanned?.pack ?? [];
        if (!all.length) {
          bar.hidden = true;
          status.textContent = "";
          grid.replaceChildren(packEmpty());
          return;
        }
        bar.hidden = false;
        const isFrame = (it: LibItem) => it.cat === "frame" || it.cat === "gate";
        const allowed = (it: LibItem) => (want === "frame" ? isFrame(it) : want === "ornament" ? !isFrame(it) : true);
        const items = all.filter((it) => allowed(it) && (cat === "all" || it.cat === cat) && (!query || it.name.includes(query) || (it.use_for ?? "").includes(query)));
        grid.replaceChildren(...items.map(card));
        status.textContent = `${items.length} מתוך ${all.filter(allowed).length}`;
        if (!items.length) grid.append(h("p", { class: "muted", text: "לא נמצא עיטור בשם הזה." }));
        return;
      }
      bar.hidden = false;
      const dir = scanned?.dir ?? S.init?.settings.ornament_dir ?? null;
      if (!dir) {
        bar.hidden = true;
        grid.replaceChildren(
          h(
            "div",
            { class: "empty-state" },
            h("p", { class: "strong", text: "עדיין לא נבחרה תיקיית עיטורים" }),
            h("p", { class: "muted", text: "בחר תיקייה עם מסגרות ועיטורים משלך (PNG או JPEG). התמונות נשארות במקומן, ונכנסות לספר רק כשבוחרים אותן." }),
            h("button", { class: "pill primary", text: "בחר תיקייה", onclick: () => void pickDir() }),
          ),
        );
        status.textContent = "";
        return;
      }
      if (scanned && !scanned.items.length) {
        grid.replaceChildren(h("div", { class: "empty-state" }, h("p", { class: "muted", text: "לא נמצאו בתיקייה תמונות PNG או JPEG." }), h("button", { class: "pill", text: "בחר תיקייה אחרת", onclick: () => void pickDir() })));
        status.textContent = "";
        return;
      }
      const items = (scanned?.items ?? []).filter(
        (it) => (kind === "all" || it.kind === kind) && (!folder || it.folder === folder) && (!query || it.name.includes(query) || it.folder.includes(query)),
      );
      grid.replaceChildren(...items.map(card));
      status.textContent = scanned?.items.length ? `${items.length} מתוך ${scanned.items.length} תמונות` : "";
      if (scanned?.items.length && !items.length) grid.append(h("p", { class: "muted", text: "אין כאן תמונות מהסוג הזה. נסה ״הכול״." }));
    }

    function drawFolders() {
      const names = [...new Set((scanned?.items ?? []).map((i) => i.folder))].sort();
      folders.replaceChildren(h("option", { value: "", text: "כל התיקיות" }), ...names.map((f) => h("option", { value: f, text: f || "(בראש התיקייה)", selected: f === folder })));
    }

    async function load() {
      if (!scanned) {
        grid.replaceChildren(h("div", { class: "row center" }, h("span", { class: "spinner" }), h("span", { class: "muted", text: "קורא את הספרייה…" })));
        try {
          [, pack] = await Promise.all([
            scan((d, t) => {
              const p = grid.querySelector(".muted");
              if (p) p.textContent = `קורא את התיקייה… ${d} מתוך ${t} (רק בפעם הראשונה)`;
            }),
            call<PackStatus>("libpack_status"),
          ]);
        } catch (e) {
          grid.replaceChildren(h("div", { class: "empty-state" }, h("p", { class: "bad-t", text: (e as Error).message }), h("button", { class: "pill", text: "בחר תיקייה", onclick: () => void pickDir() })));
          return;
        }
      } else if (!pack) {
        pack = await call<PackStatus>("libpack_status").catch(() => null);
      }
      // First time: the program's library, unless only the user's folder has pictures.
      if (!lastSource) source = !scanned?.pack.length && scanned?.items.length ? "folder" : "pack";
      drawSources();
      drawKinds();
      drawHead();
      drawFolders();
      draw();
    }

    folders.addEventListener("change", () => { folder = folders.value; draw(); });
    search.addEventListener("input", () => { query = search.value.trim(); draw(); });
    drawSources();
    drawKinds();
    m.body.append(h("div", { class: "row lib-top" }, sources, head), bar, grid, status);
    void load();
  });
}

/** A small drawing for the library's first screen (a rosette between two leaves). */
const WELCOME_ART =
  '<svg viewBox="0 0 240 60" width="240" height="60" aria-hidden="true"><g fill="currentColor"><path d="M120 30 m-9 0 a9 9 0 1 0 18 0 a9 9 0 1 0 -18 0"/>' +
  '<path d="M104 30 C90 18 70 18 46 30 C70 42 90 42 104 30Z"/><path d="M136 30 C150 18 170 18 194 30 C170 42 150 42 136 30Z"/>' +
  '<circle cx="34" cy="30" r="3"/><circle cx="206" cy="30" r="3"/><circle cx="22" cy="30" r="2"/><circle cx="218" cy="30" r="2"/></g>' +
  '<circle cx="120" cy="30" r="4" fill="var(--surface)"/></svg>';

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
  const textPart = !!part && !part.page && !(["cover", "toc", "copyright"].includes(part.kind) || !!part.auto);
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
    it.cat === "gate"
      ? { label: "שער לעמוד השער של הספר", onClick: run((img) => setCover({ frame: img }), "השער נוסף לעמוד השער") }
      : { label: "מסגרת לשער", onClick: run((img) => setCover({ frame: img }), "המסגרת נוספה לשער") },
    { label: "עיטור בשער, מתחת לשם הספר", onClick: run((img) => setCover({ ornament: img }), "העיטור נוסף לשער") },
    {
      label: "עיטור בפתיחת כל פרק",
      onClick: run((img) => mutate(call("set_chapter_ornament", { img, pos: S.st!.chapter_orn_pos || "before" })), "העיטור נוסף לכל פתיחת פרק"),
    },
    {
      label: "עיטור בכל כותרת 2",
      onClick: run((img) => mutate(call("set_chapter_ornament", { img, pos: S.st!.head2_orn_pos || "before", level: 2 })), "העיטור נוסף לכל כותרת 2"),
    },
    {
      label: "עיטור בסוף כל חבורה",
      onClick: run((img) => mutate(call("set_chapter_end_ornament", { img, level: S.st!.chapter_end_level || 1, size: null })), "העיטור נוסף בסוף כל חבורה"),
    },
    { label: "", sep: true, onClick: () => {} },
    ...(part && page
      ? [
          { label: `מסגרת ל״${part.name}״`, onClick: run((img) => mutate(call("set_page_tpl", { partId: part.id, tpl: { ...page, look: "img", frame_img: img } })), "המסגרת הוחלפה") },
          { label: `עיטור ל״${part.name}״`, onClick: run((img) => mutate(call("set_page_tpl", { partId: part.id, tpl: { ...page, ornament: "img", orn_img: img } })), "העיטור הוחלף") },
        ]
      : []),
    {
      label: it.pack ? "תמונה בטקסט (רק מהתיקייה שלך)" : textPart ? `תמונה בטקסט של ״${part!.name}״, במקום הסמן` : "תמונה בטקסט (בחר קודם חלק עם טקסט)",
      disabled: !textPart || !!it.pack,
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
