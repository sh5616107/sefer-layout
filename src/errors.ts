import { listen } from "@tauri-apps/api/event";
import { call, Diag } from "./api";
import { emit, goTo, mutate, on, S } from "./state";
import { $, h, modal, toast } from "./ui";

/** The list of everything the engine could not settle (spec 6.0). */

let group: "type" | "page" | "open" = "type";
let current = -1;
/** While "fix all" runs: what it is doing. */
let fixAll: { text: string } | null = null;

const fixable = (d: Diag) => d.status !== "waived" && (d.fix === "balance" || d.fix === "fit_line");

/** Shows a problem: its page, and the spot on it when it has one. */
export function showDiag(d: Diag) {
  goTo(d.page);
  emit("diag-focus", d);
}

export function mountErrors() {
  on("layout", () => {
    if (S.leftPanel === "errors") draw();
  });
  on("panel", () => {
    if (S.leftPanel === "errors") draw();
  });
}

export function counts() {
  const d = S.lay?.diags ?? [];
  return {
    blocking: d.filter((x) => x.severity === "error" && x.status !== "waived").length,
    warnings: d.filter((x) => x.severity !== "error" && x.status !== "waived").length,
    waived: d.filter((x) => x.status === "waived").length,
    recheck: d.filter((x) => x.status === "recheck").length,
  };
}

export function nextError(dir: 1 | -1) {
  const list = (S.lay?.diags ?? []).filter((d) => d.status !== "waived").sort((a, b) => a.page - b.page);
  if (!list.length) return toast("אין שגיאות פתוחות");
  current = (current + dir + list.length) % list.length;
  showDiag(list[current]);
  toast(`${list[current].title} · עמוד ${S.lay!.pages[list[current].page]?.label || list[current].page + 1}`);
}

function draw() {
  const panel = $("design-panel");
  const c = counts();
  const all = S.lay?.diags ?? [];
  let list = all.filter((d) => (group === "open" ? d.status !== "waived" : true));
  const root = h("div", { class: "errors-view" });
  root.append(
    h("div", { class: "row between" }, h("span", { class: "strong", text: "שגיאות והתראות" }), h("button", { class: "link", text: "חזרה לעיצוב", onclick: () => { S.leftPanel = "design"; emit("panel"); } })),
    h(
      "div",
      { class: "counters" },
      h("div", { class: "cnt red" }, h("b", { text: String(c.blocking) }), "חוסמות דפוס"),
      h("div", { class: "cnt amber" }, h("b", { text: String(c.warnings) }), "אזהרות"),
      h("div", { class: "cnt" }, h("b", { text: String(c.waived) }), "אושרו"),
    ),
    fixAllRow(all.filter(fixable).length) ?? "",
    h(
      "div",
      { class: "seg wide" },
      ...([["type", "לפי סוג"], ["page", "לפי עמוד"], ["open", "רק פתוחות"]] as const).map(([v, t]) =>
        h("button", { class: group === v ? "on" : "", text: t, onclick: () => { group = v; draw(); } }),
      ),
    ),
  );
  const rechecks = list.filter((d) => d.status === "recheck");
  if (rechecks.length) {
    root.append(h("div", { class: "lbl", text: "אישורים לבדיקה מחדש" }));
    for (const d of rechecks) root.append(item(d));
    list = list.filter((d) => d.status !== "recheck");
  }
  if (!list.length && !rechecks.length) {
    root.append(h("div", { class: "empty-state" }, h("p", { class: "strong", text: "אין שגיאות" }), h("p", { class: "muted", text: "העימוד עומד בכל הכללים." })));
  }
  if (group === "type") {
    const by = new Map<string, Diag[]>();
    for (const d of list) by.set(d.code, [...(by.get(d.code) ?? []), d]);
    // Groups that block print come first.
    const blocks = (ds: Diag[]) => ds.some((d) => d.severity === "error" && d.status !== "waived");
    for (const [code, items] of [...by].sort(([, a], [, b]) => Number(blocks(b)) - Number(blocks(a)))) {
      // A size to sort by (how far a line sticks out): the worst first.
      if (items.some((d) => d.size !== undefined)) items.sort((a, b) => (b.size ?? 0) - (a.size ?? 0) || a.page - b.page);
      const nFix = items.filter(fixable).length;
      root.append(
        h(
          "div",
          { class: "grp-head" },
          h("span", { class: "strong", text: `${items[0].title} (${items.length})` }),
          h(
            "span",
            { class: "row grp-acts" },
            nFix > 1 && !fixAll
              ? h("button", { class: "link", text: "תקן את כולן", title: `תיקון אוטומטי של ${nFix} הבעיות מהסוג הזה`, onclick: () => void runFixAll(code) })
              : null,
            items.some((d) => d.status === "open") && items.length > 1
              ? h("button", { class: "link", text: "אשר את כולן", onclick: () => waiveDialog(items.filter((d) => d.status !== "waived")) })
              : null,
          ),
        ),
        ...items.map(item),
      );
    }
  } else {
    for (const d of [...list].sort((a, b) => a.page - b.page)) root.append(item(d));
  }
  root.append(
    h(
      "div",
      { class: "errors-foot" },
      h("button", { class: "pill primary wide", disabled: c.blocking > 0, text: (c.blocking > 0 ? "🔒 " : "") + "ייצוא לדפוס", onclick: () => emit("open-export") }),
      c.blocking > 0 ? h("div", { class: "muted small", text: "ייצוא לדפוס נעול עד שכל השגיאות החוסמות יתוקנו או יאושרו." }) : null,
    ),
  );
  panel.replaceChildren(root);
}

function item(d: Diag): HTMLElement {
  const pg = S.lay?.pages[d.page]?.label || String(d.page + 1);
  const el = h(
    "div",
    { class: `diag ${d.severity} ${d.status}` },
    h(
      "button",
      { class: "diag-main", onclick: () => showDiag(d) },
      h("span", { class: "sev-dot" }),
      h("span", { class: "strong", text: d.title }),
      h("span", { class: "muted small", text: `עמוד ${pg}${d.part_name ? " · " + d.part_name : ""}` }),
    ),
    h("div", { class: "muted small", text: d.message }),
    d.suggestion ? h("div", { class: "small", text: "הצעה: " + d.suggestion }) : null,
    d.status === "waived" ? h("div", { class: "small ok", text: `אושר: ${d.waiver_reason}` }) : null,
    d.status === "recheck" ? h("div", { class: "small amber-t", text: `הטקסט השתנה מאז האישור. הסיבה הקודמת: ${d.waiver_reason}` }) : null,
    h(
      "div",
      { class: "row" },
      d.fix === "page_break" && d.status !== "waived"
        ? h("button", { class: "pill small primary", text: "החל הצעה", onclick: () => void applyFix(d) })
        : null,
      d.fix === "balance" && d.status !== "waived"
        ? h("button", { class: "pill small primary", text: "תקן", title: "חפש פסקה בעמוד לצמצום או לריווח קל", onclick: (e: Event) => void balance(d, e.currentTarget as HTMLButtonElement) })
        : null,
      d.fix === "fit_line" && d.status !== "waived"
        ? h("button", { class: "pill small primary", text: "תקן", title: "צמצום או ריווח קל של הפסקה כך שהשורה תיכנס לעמודה", onclick: (e: Event) => void fitLine(d, e.currentTarget as HTMLButtonElement) })
        : null,
      d.head && d.status !== "waived"
        ? h("button", { class: "pill small", text: "כותרת בסוף טור", title: "במקרה דחוק: הכותרת תישאר בתחתית הטור הקודם, והטורים יסתיימו יחד בלי מילוי ברווח", onclick: () => void headAtColumnEnd(d) })
        : null,
      d.fix === "balance" && d.code === "COLUMN_BALANCE_DELTA_EXCEEDED" && d.status !== "waived"
        ? h("button", { class: "pill small", text: "מלא ברווח", title: "חלק את ההפרש בין השורות והפסקאות בעמוד הזה בלבד", onclick: () => void fillPage(d) })
        : null,
      d.status !== "waived"
        ? h("button", { class: "pill small", text: "אשר כמו שזה", onclick: () => waiveDialog([d]) })
        : h("button", { class: "pill small", text: "בטל אישור", onclick: async () => { await mutate(call("unwaive", { id: d.id })); } }),
      h("button", { class: "link small", text: "פרטים", title: d.code, onclick: () => toast(`קוד במנוע: ${d.code}`) }),
    ),
  );
  return el;
}

export async function applyFix(d: Diag) {
  if (d.fix === "page_break" && d.anchor && d.part_id) {
    // Start a new page before the heading left alone at the bottom.
    await mutate(call("set_page_break", { partId: d.part_id, parId: d.anchor, on: true }));
    toast("הוחל: העמוד יתחיל לפני הכותרת", { action: "בטל", onAction: () => emit("undo-request") });
  }
}

/** Lets the program find paragraphs on the page to tighten or loosen. */
export async function balance(d: Diag, btn?: HTMLButtonElement) {
  if (btn) {
    btn.disabled = true;
    btn.textContent = "מחפש…";
  } else toast("מחפש תיקון…");
  try {
    // Only a found fix changes the book: otherwise no layout follows, and the
    // page would wait for one forever.
    const r = await call<{ fixed: boolean; message: string }>("fix_columns", { page: d.page, fill: false }).catch((e) => {
      toast((e as Error).message, { error: true });
      throw e;
    });
    if (r.fixed) await mutate(Promise.resolve(r));
    if (r.fixed) toast(r.message, { action: "בטל", onAction: () => emit("undo-request"), ms: 9000 });
    else if (d.head) toast(r.message, { action: "כותרת בסוף טור", onAction: () => void headAtColumnEnd(d), ms: 9000 });
    else if (d.code === "COLUMN_BALANCE_DELTA_EXCEEDED") toast(r.message, { action: "מלא ברווח", onAction: () => void fillPage(d), ms: 9000 });
    else toast(r.message, { ms: 9000 });
  } finally {
    if (btn) {
      btn.disabled = false;
      btn.textContent = "תקן";
    }
  }
}

/** Brings a too-wide line back into its column. */
export async function fitLine(d: Diag, btn?: HTMLButtonElement) {
  if (!d.anchor) return;
  showDiag(d);
  if (btn) {
    btn.disabled = true;
    btn.textContent = "מחפש…";
  } else toast("מחפש תיקון…");
  try {
    const r = await call<{ fixed: boolean; message: string }>("fix_line", { parId: d.anchor }).catch((e) => {
      toast((e as Error).message, { error: true });
      throw e;
    });
    if (r.fixed) {
      await mutate(Promise.resolve(r));
      toast(r.message, { action: "בטל", onAction: () => emit("undo-request"), ms: 9000 });
    } else toast(r.message, { ms: 9000 });
  } finally {
    if (btn) {
      btn.disabled = false;
      btn.textContent = "תקן";
    }
  }
}

function fixAllRow(n: number): HTMLElement | null {
  if (fixAll) {
    return h(
      "div",
      { class: "fix-all running" },
      h("span", { class: "spinner" }),
      h("span", { class: "grow small", text: fixAll.text }),
      h("button", { class: "pill small", text: "עצור", onclick: () => void call("stop_fix_all") }),
    );
  }
  if (!n) return null;
  return h(
    "div",
    { class: "fix-all" },
    h("span", { class: "grow small", text: `ל-${n} מהבעיות יש תיקון אוטומטי.` }),
    h("button", { class: "pill small primary", text: "תקן את כולם", onclick: () => void runFixAll() }),
  );
}

/** Fixes every problem that has an automatic fix (or only those of one
 * kind), page after page. */
async function runFixAll(code?: string) {
  if (fixAll) return;
  fixAll = { text: "מתחיל…" };
  draw();
  const off = await listen<{ page: string; fixed: number; failed: number; left: number }>("fix-all-progress", (e) => {
    const p = e.payload;
    fixAll = { text: `מתקן בעמוד ${p.page} · תוקנו ${p.fixed}${p.failed ? ` · בלי תיקון ${p.failed}` : ""} · נשארו ${p.left}` };
    if (S.leftPanel === "errors") draw();
  });
  try {
    const r = await call<{ fixed: number; failed: number; left: string[]; stopped: boolean }>("fix_all", { code: code ?? null });
    if (r.fixed) await mutate(Promise.resolve(r));
    const parts = [`תוקנו ${r.fixed} בעיות`];
    if (r.failed) parts.push(`ל-${r.failed} לא נמצא תיקון קל (עמודים ${r.left.join(", ")})`);
    if (r.stopped) parts.push("נעצר לפני הסוף");
    toast(parts.join(". ") + ".", r.fixed ? { action: "בטל אחרון", onAction: () => emit("undo-request"), ms: 12000 } : { ms: 12000 });
  } catch (e) {
    toast((e as Error).message, { error: true });
  } finally {
    off();
    fixAll = null;
    if (S.leftPanel === "errors") draw();
  }
}

/** Lets the heading that opens a column end the column before it, so the columns end together. */
export async function headAtColumnEnd(d: Diag) {
  if (!d.head) return;
  await mutate(call("set_head_col_end", { parId: d.head, on: true }));
  toast("הכותרת תוכל להישאר בתחתית הטור", { action: "בטל", onAction: () => emit("undo-request") });
}

export async function fillPage(d: Diag) {
  const r = await mutate(call<{ fixed: boolean; message: string }>("fix_columns", { page: d.page, fill: true }));
  toast(r.message, { action: "בטל", onAction: () => emit("undo-request") });
}

export function waiveDialog(items: Diag[]) {
  if (!items.length) return;
  const m = modal(items.length > 1 ? `אישור ${items.length} שגיאות` : "אישור שגיאה", { width: 460 });
  const reason = h("input", { class: "field", placeholder: "למה זה בסדר?", "aria-label": "סיבה" }) as HTMLInputElement;
  let scope = "page";
  const scopes = h("div", { class: "seg wide" });
  const drawScopes = () =>
    scopes.replaceChildren(
      ...([["page", "העמוד הזה"], ["part", "כל החלק"], ["book", "כל הספר"]] as const).map(([v, t]) =>
        h("button", { class: scope === v ? "on" : "", text: t, onclick: () => { scope = v; drawScopes(); } }),
      ),
    );
  drawScopes();
  const quick = h("div", { class: "chips" });
  for (const r of ["בכוונה", "מוכר, כך נדפס במקור", ...(S.init?.settings.recent_reasons ?? [])].slice(0, 6)) {
    quick.append(h("button", { class: "chip", text: r, onclick: () => { reason.value = r; reason.focus(); } }));
  }
  const err = h("div", { class: "small bad-t" });
  m.body.append(
    items.length > 1 ? h("p", { class: "muted small", text: `הסיבה תישמר לכל ${items.length} השגיאות.` }) : h("p", { class: "para", text: items[0].title }),
    h("label", { class: "lbl", text: "למה זה בסדר?" }, reason),
    quick,
    h("div", { class: "lbl", text: "היקף" }),
    scopes,
    h("p", { class: "muted small", text: "אם הטקסט בעמוד ישתנה, האישור יחזור לבדיקה." }),
    err,
    h(
      "div",
      { class: "row end" },
      h("button", { class: "pill", text: "ביטול", onclick: () => m.close() }),
      h("button", {
        class: "pill primary",
        text: "אשר",
        onclick: async () => {
          try {
            await mutate(call("waive", { ids: items.map((d) => d.id), reason: reason.value, scope }));
            const s = S.init!.settings;
            s.recent_reasons = [reason.value, ...s.recent_reasons.filter((x) => x !== reason.value)].slice(0, 8);
            m.close();
          } catch (e) {
            err.textContent = (e as Error).message;
          }
        },
      }),
    ),
  );
  reason.focus();
}
