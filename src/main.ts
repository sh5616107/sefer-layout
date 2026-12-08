import { getCurrentWebview } from "@tauri-apps/api/webview";
import { call, InitInfo } from "./api";
import { runCommandPalette } from "./commands";
import { mountDesign } from "./design";
import { editor } from "./editor";
import { counts, mountErrors, nextError } from "./errors";
import { openExport } from "./export";
import { openSpineCalc } from "./spine";
import { findDialog } from "./find";
import { mountPages, setView } from "./pages";
import { insertFootnote, mountNotes } from "./notes";
import { syncEdBar } from "./edbar";
import { mountEditorIn, mountParts, reloadEditor, restoreEditor, setTab } from "./parts";
import { openProof } from "./proof";
import { openSettings, openAbout } from "./settings";
import { hideStart, newBookWizard, openBook, setStartHooks, showStart } from "./start";
import { emit, goTo, Mode, on, refreshLayout, refreshStructure, S, saveNow, wireBackendEvents, mutate } from "./state";
import { $, confirmBox, h, menu, modal, toast } from "./ui";
import { setIcon } from "./icons";
import { mountSplitters } from "./resize";
import { checkOnStartup } from "./update";
import { browseLibrary } from "./library";
import { headMenu, startHeadDrag } from "./headdrag";
import { startTour, tourOnFirstRun } from "./help";
import { indexSelection } from "./bookindex";
import { rememberPlace, restoreCaret, restorePlace, wirePlace } from "./resume";

let mounted = false;

async function boot() {
  S.init = await call<InitInfo>("app_init");
  setStartHooks({ onOpened: enter, openSettings, openAbout });
  await wireBackendEvents();
  S.mode = (S.init.settings.mode as Mode) || "normal";
  wireGlobal();
  checkOnStartup();
  const last = S.init.settings.last_book;
  const known = S.init.recents.find((r) => r.path === last);
  if (last && known?.exists) {
    try {
      await call("open_book", { path: last });
      await enter();
      return;
    } catch (e) {
      toast((e as Error).message, { error: true });
    }
  } else if (last) {
    toast("הספר האחרון לא נמצא, חוזרים למסך הפתיחה", { error: true });
  }
  goStart();
}

function goStart() {
  call<InitInfo>("app_init").then((i) => {
    S.init = i;
    showStart({ onOpened: enter, openSettings, openAbout });
  });
}

async function enter() {
  hideStart();
  await refreshStructure();
  await refreshLayout();
  if (!mounted) {
    mounted = true;
    mountParts();
    mountNotes();
    mountPages();
    mountDesign();
    mountErrors();
    mountSplitters();
    wireTopbar();
  }
  wirePlace();
  // Back to where the user stood in this book last time: page, part, design panel.
  restorePlace();
  setMode(S.mode);
  drawChrome();
  drawNotices();
  emit("layout");
  emit("structure");
  emit("part");
  void reloadEditor().finally(restoreCaret);
  tourOnFirstRun();
}

function setMode(m: Mode) {
  S.mode = m;
  document.body.dataset.mode = m;
  document.querySelectorAll<HTMLButtonElement>("[data-mode-btn]").forEach((b) => b.classList.toggle("on", b.dataset.modeBtn === m));
  if (m === "writing") {
    mountEditorIn($("w-center"), $("w-notes"));
    drawWriting();
    void editor.load(S.part);
  } else {
    restoreEditor();
    if (S.rightTab === "text") void editor.load(S.part);
    emit("goto");
  }
  syncEdBar();
  if (S.init) {
    S.init.settings.mode = m;
    void call("save_settings", { settings: S.init.settings });
  }
}

function cycleMode() {
  const order: Mode[] = ["normal", "writing", "layout"];
  setMode(order[(order.indexOf(S.mode) + 1) % order.length]);
}

function drawWriting() {
  const st = S.st;
  if (!st) return;
  const nav = $("w-nav");
  nav.replaceChildren(h("div", { class: "strong pad", text: "פרקים וכותרות" }));
  for (const p of st.parts) {
    nav.append(
      h("button", { class: "w-part" + (p.id === S.part ? " on" : ""), text: p.name, onclick: () => { S.part = p.id; void editor.load(p.id); drawWriting(); } }),
    );
    if (p.id === S.part) {
      p.headings.forEach((x, i) =>
        nav.append(
          h("button", {
            class: "w-head",
            dataset: { head: x.id },
            title: "גרור כדי להזיז את הכותרת עם כל התוכן שלה",
            style: { paddingInlineStart: `${x.depth * 12}px` },
            text: x.text || "(בלי טקסט)",
            onclick: () => void editor.focusPar(x.id),
            onpointerdown: (e: PointerEvent) => startHeadDrag(e, e.currentTarget as HTMLElement, () => [...nav.querySelectorAll<HTMLElement>(".w-head")], p, x.id),
            oncontextmenu: (e: MouseEvent) => headMenu(e, p, i),
          }),
        ),
      );
    }
  }
}

function drawChrome() {
  const st = S.st;
  if (!st) return;
  $("book-title").textContent = st.title || "ספר ללא שם";
  ($("undo-btn") as HTMLButtonElement).disabled = !st.can_undo;
  ($("redo-btn") as HTMLButtonElement).disabled = !st.can_redo;
  $("undo-btn").title = st.undo_label ? `בטל: ${st.undo_label} (Ctrl+Z)` : "בטל (Ctrl+Z)";
  $("redo-btn").title = st.redo_label ? `חזור: ${st.redo_label} (Ctrl+Y)` : "חזור (Ctrl+Y)";
  const c = counts();
  const btn = $("errors-btn");
  btn.textContent = c.blocking ? `${c.blocking} שגיאות` : c.warnings ? `${c.warnings} אזהרות` : "אין שגיאות";
  btn.className = "pill" + (c.blocking ? " danger" : c.warnings ? " amber" : "") + (S.leftPanel === "errors" ? " open" : "");
  const ss = $("save-state");
  document.body.classList.toggle("readonly", st.readonly);
  if (st.readonly) {
    ss.textContent = "קריאה בלבד";
    ss.className = "save-state failed";
  } else {
    ss.textContent = S.saveState === "failed" ? "השמירה נכשלה" : S.saveState === "saving" ? "שומר…" : "נשמר";
    ss.className = "save-state" + (S.saveState === "failed" ? " failed" : "");
    ss.title = S.saveError;
  }
  const p = S.lay?.pages[S.current];
  // The page bar counts the pages of the file, 1, 2, 3…; the printed
  // number (which may be Hebrew letters, or none) is in the tooltip.
  $("status-page").textContent = p ? `עמוד ${S.current + 1} מתוך ${S.lay!.pages.length}` : "";
  $("status-page").title = p?.label ? `מספר מודפס: ${p.label}` : "";
  $("status-unit").textContent = `יחידה: ${({ mm: "מ״מ", cm: "ס״מ", in: "אינץ׳", pt: "נק׳" } as Record<string, string>)[S.init?.settings.unit ?? "mm"]}`;
  ($("export-btn") as HTMLButtonElement).title = c.blocking ? "יש שגיאות שלא אושרו: אפשר לייצא להגהה בלבד" : "ייצוא (Ctrl+E)";
}

function drawNotices() {
  const box = $("notices");
  box.replaceChildren();
  const st = S.st;
  if (!st) return;
  if (st.readonly) box.append(notice("הספר פתוח לקריאה בלבד, כי הוא פתוח בחלון אחר או שהוא מגרסה חדשה יותר.", null));
  if (S.saveState === "failed") box.append(notice(S.saveError || "השמירה נכשלה", "נסה שוב", true, () => void saveNow()));
  for (const n of st.notices) box.append(notice(n.text, "הבנתי", false, async () => { await call("dismiss_notice", { kind: n.kind }); await refreshStructure(); }));
}
function notice(text: string, action: string | null, bad = false, fn?: () => void) {
  return h("div", { class: "notice" + (bad ? " bad" : "") }, h("span", { text }), action ? h("button", { class: "link", text: action, onclick: fn }) : null);
}

function wireTopbar() {
  on("structure", () => { drawChrome(); drawNotices(); if (S.mode === "writing") drawWriting(); });
  on("layout", drawChrome);
  on("save", () => { drawChrome(); drawNotices(); });
  on("goto", drawChrome);
  on("current", drawChrome);
  on("busy", drawChrome);
  on("panel", drawChrome);
  on("undo-request", () => void doUndo());
  on("find", () => findDialog());
  on("open-export", () => openExport());
  document.querySelectorAll<HTMLButtonElement>("[data-mode-btn]").forEach((b) => b.addEventListener("click", () => setMode(b.dataset.modeBtn as Mode)));
  setIcon($("file-menu"), "menu");
  setIcon($("toggle-parts"), "panel-right");
  setIcon($("toggle-design"), "panel-left");
  setIcon($("undo-btn"), "undo");
  setIcon($("redo-btn"), "redo");
  setIcon($("palette-btn").querySelector(".cmd-ic"), "search", 16);
  $("toggle-parts").addEventListener("click", () => togglePanel("parts"));
  $("toggle-design").addEventListener("click", () => togglePanel("design"));
  restorePanels();
  $("undo-btn").addEventListener("click", () => void doUndo());
  $("redo-btn").addEventListener("click", () => void doRedo());
  $("errors-btn").addEventListener("click", () => toggleLeft("errors"));
  $("proof-btn").addEventListener("click", () => openProof());
  $("export-btn").addEventListener("click", () => openExport());
  $("palette-btn").addEventListener("click", () => runCommandPalette());
  $("book-title").addEventListener("click", () => bookInfo());
  $("file-menu").addEventListener("click", (e) => fileMenu(e.currentTarget as HTMLElement));
  $("tour-btn").addEventListener("click", () => startTour());
}

export function toggleLeft(p: "design" | "errors" | "proof") {
  S.leftPanel = S.leftPanel === p ? "design" : p;
  togglePanel("design", true);
  emit("panel");
}

/** Shows or hides a side panel and remembers the choice for the next session. */
function togglePanel(which: "parts" | "design", show?: boolean) {
  const cls = `hide-${which}`;
  const hidden = show === undefined ? !document.body.classList.contains(cls) : !show;
  document.body.classList.toggle(cls, hidden);
  $(`toggle-${which}`).setAttribute("aria-pressed", String(!hidden));
  $(`toggle-${which}`).classList.toggle("on", !hidden);
  try {
    localStorage.setItem(cls, hidden ? "1" : "0");
  } catch {
    /* only a convenience */
  }
}
function restorePanels() {
  for (const w of ["parts", "design"] as const) {
    let hidden = false;
    try {
      hidden = localStorage.getItem(`hide-${w}`) === "1";
    } catch {
      /* only a convenience */
    }
    togglePanel(w, !hidden);
  }
}

function bookInfo() {
  const st = S.st!;
  const m = modal("פרטי הספר", { width: 420 });
  const t = h("input", { class: "field", value: st.title }) as HTMLInputElement;
  const a = h("input", { class: "field", value: st.author }) as HTMLInputElement;
  m.body.append(
    h("label", { class: "lbl", text: "שם הספר" }, t),
    h("label", { class: "lbl", text: "מחבר" }, a),
    h("p", { class: "muted small", text: st.path ?? "" }),
    h("div", { class: "row end" }, h("button", { class: "pill primary", text: "שמור", onclick: async () => { m.close(); await mutate(call("set_book_info", { title: t.value, author: a.value })); } })),
  );
}

function fileMenu(anchor: HTMLElement) {
  menu(anchor, [
    { label: "ספר חדש…", onClick: () => newBookWizard() },
    { label: "פתח ספר…", onClick: async () => { rememberPlace(); await saveNow(); await openBook(undefined); } },
    { label: "שמור עותק בשם…", onClick: async () => { const p = await call<string | null>("save_copy"); if (p) toast("העותק נשמר"); } },
    { label: "", sep: true, onClick: () => {} },
    { label: "חיפוש והחלפה", hint: "Ctrl+H", onClick: () => findDialog() },
    { label: "פלטת פקודות", hint: "Ctrl+K", onClick: () => runCommandPalette() },
    { label: "ספריית עיטורים ומסגרות…", onClick: () => browseLibrary() },
    { label: "מחשבון עובי שדרה…", onClick: () => openSpineCalc() },
    { label: "", sep: true, onClick: () => {} },
    { label: "הגדרות", onClick: () => openSettings() },
    { label: "סיור מודרך", hint: "F1", onClick: () => startTour() },
    { label: "אודות", onClick: () => openAbout() },
    { label: "", sep: true, onClick: () => {} },
    { label: "סגור ספר", onClick: closeBook },
  ]);
}

async function closeBook() {
  rememberPlace();
  await saveNow();
  await call("close_book");
  S.st = null;
  S.lay = null;
  goStart();
}

async function doUndo() {
  await editor.flushAll();
  const l = await call<string | null>("undo");
  if (l) {
    toast(`בוטל: ${l}`);
    await afterHistory();
  }
}
async function doRedo() {
  const l = await call<string | null>("redo");
  if (l) {
    toast(`שוחזר: ${l}`);
    await afterHistory();
  }
}
async function afterHistory() {
  await refreshStructure();
  S.busy = true;
  emit("busy");
  await reloadEditor();
}

function wireGlobal() {
  document.addEventListener("keydown", (e) => {
    if (!mounted || $("app").hidden) return;
    const mod = e.ctrlKey || e.metaKey;
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement || e.target instanceof HTMLTextAreaElement;
    if (e.code === "F6") { e.preventDefault(); cycleMode(); return; }
    if (e.code === "F7") { e.preventDefault(); openProof(); return; }
    if (e.code === "F1") { e.preventDefault(); startTour(); return; }
    if (e.code === "F8") { e.preventDefault(); nextError(e.shiftKey ? -1 : 1); return; }
    if (!mod) return;
    if (e.altKey && e.code === "KeyI") {
      e.preventDefault();
      indexSelection();
      return;
    }
    if (e.altKey && (e.code === "KeyF" || e.code === "KeyG")) {
      e.preventDefault();
      void insertFootnote(e.code === "KeyG");
      return;
    }
    switch (e.code) {
      case "KeyK": e.preventDefault(); runCommandPalette(); break;
      case "KeyZ": if (!typing) { e.preventDefault(); void (e.shiftKey ? doRedo() : doUndo()); } break;
      case "KeyY": if (!typing) { e.preventDefault(); void doRedo(); } break;
      case "KeyS": e.preventDefault(); void saveNow(); break;
      case "KeyE": e.preventDefault(); openExport(); break;
      case "KeyH": case "KeyF": e.preventDefault(); findDialog(); break;
      case "KeyG": e.preventDefault(); ($("pages").querySelector(".page-input") as HTMLInputElement)?.focus(); break;
      case "KeyM": e.preventDefault(); S.marks = !S.marks; emit("layout"); toast(S.marks ? "מצב סימונים" : "תצוגה מקדימה"); break;
      case "BracketLeft": e.preventDefault(); togglePanel("parts"); break;
      case "BracketRight": e.preventDefault(); togglePanel("design"); break;
      case "Equal": case "NumpadAdd": if (!typing) { e.preventDefault(); S.fit = false; S.zoom = Math.min(4, S.zoom + 0.1); emit("layout"); } break;
      case "Minus": case "NumpadSubtract": if (!typing) { e.preventDefault(); S.fit = false; S.zoom = Math.max(0.2, S.zoom - 0.1); emit("layout"); } break;
      default:
    }
  });
  document.addEventListener("keydown", (e) => {
    const t = e.target as HTMLElement | null;
    if (!mounted || $("app").hidden || e.ctrlKey || e.altKey || e.metaKey) return;
    if (t instanceof HTMLInputElement || t instanceof HTMLSelectElement || t instanceof HTMLTextAreaElement || t?.isContentEditable) return;
    // a dialog, menu or the command palette owns the keyboard while it is open
    if (document.querySelector(".modal-back, .menu")) return;
    if (S.mode === "writing") return;
    if (e.key === "PageDown" || e.key === "ArrowLeft") goTo(S.current + (S.view === "spread" ? 2 : 1));
    else if (e.key === "PageUp" || e.key === "ArrowRight") goTo(S.current - (S.view === "spread" ? 2 : 1));
  });
  window.addEventListener("beforeunload", () => void saveNow());
  getCurrentWebview().onDragDropEvent((ev) => {
    if (ev.payload.type !== "drop") return;
    const fs = ev.payload.paths.filter((p) => /\.(docx|txt)$/i.test(p));
    if (!fs.length) return;
    if ($("app").hidden) newBookWizard(true, fs);
    // A book is open: the files go into it, after the paragraph at the caret.
    else void editor.insertWord(fs);
  }).catch(() => undefined);
}

window.addEventListener("error", (e) => {
  // The browser reports this when a resize handler changes the size again in the same frame. It is harmless.
  if (/ResizeObserver loop/.test(e.message)) {
    e.stopImmediatePropagation();
    return;
  }
  toast(`תקלה: ${e.message}`, { error: true });
});
window.addEventListener("unhandledrejection", (e) => {
  const m = (e.reason as Error)?.message ?? String(e.reason);
  toast(m, { error: true });
});

void boot();
export { confirmBox, setTab, setView };
