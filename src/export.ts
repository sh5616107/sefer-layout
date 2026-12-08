import { call } from "./api";
import { S, emit } from "./state";
import { h, modal, toast } from "./ui";
import { tip } from "./help";
import { openSpineCalc } from "./spine";

interface Check { id: string; title: string; status: "Pass" | "Warning" | "Fail"; summary: string; details: string[] }
interface Pre {
  report: { overall_status: string; checks: Check[] };
  blocking: number; waivers_active: number; book_waivers: number; default_path: string;
}

const CHECK_NAMES: Record<string, string> = {
  fonts: "גופנים מוטמעים וכל האותיות והניקוד קיימים",
  color: "צבע וכמות דיו",
  geometry: "גודל עמוד וגלישה",
  images: "רזולוציית תמונות",
  columns: "איזון טורים",
  pagination: "עימוד העמודים",
  "missing-sty": "סגנונות חסרים",
};

/** The export window (spec 10.0). */
export async function openExport() {
  if (!S.lay?.ready) return toast("העימוד עדיין לא מוכן");
  const m = modal("ייצוא", { wide: true });
  const st = { kind: "print" as "print" | "proof", bleed: 3, crop: true, color: "bw", path: "" };
  const left = h("div", { class: "exp-settings" });
  const targets = h("div", { class: "exp-targets" });
  const status = h("div", { class: "exp-status" });
  m.body.append(h("div", { class: "exp" }, targets, left), status);

  let pre: Pre | null = null;
  const load = async () => {
    left.replaceChildren(h("div", { class: "muted pad", text: "בודק את הספר…" }));
    try {
      pre = await call<Pre>("export_preflight", { opts: opts() });
      if (!st.path) st.path = pre.default_path;
    } catch (e) {
      left.replaceChildren(h("div", { class: "bad-t pad", text: (e as Error).message }));
      return;
    }
    drawLeft();
  };
  const opts = () => ({ kind: st.kind, bleed_mm: st.bleed, crop_marks: st.crop, color: st.color, path: st.path || null });

  const drawTargets = () => {
    targets.replaceChildren(
      target("print", "PDF לדפוס", "PDF/X-1a לבית דפוס"),
      target("proof", "PDF להגהה", "נקי, בלי סימנים"),
      h("div", { class: "target off" }, h("div", { class: "strong", text: "HTML" }), h("div", { class: "muted small", text: "בקרוב" })),
    );
  };
  const target = (k: "print" | "proof", t: string, sub: string) =>
    h("button", { class: "target" + (st.kind === k ? " sel" : ""), onclick: () => { st.kind = k; st.path = ""; drawTargets(); void load(); } }, h("div", { class: "strong", text: t }), h("div", { class: "muted small", text: sub }));

  const row = (ok: "ok" | "warn" | "bad", text: string, extra?: HTMLElement | null) =>
    h("div", { class: "pf " + ok }, h("span", { class: "pf-mark", text: ok === "ok" ? "✓" : ok === "warn" ? "!" : "✕" }), h("span", { class: "grow", text }), extra);

  const drawLeft = () => {
    if (!pre) return;
    const p = pre;
    left.replaceChildren();
    if (st.kind === "print") {
      const bleed = h("div", { class: "seg wide" }, ...([[0, "בלי"], [3, "3 מ״מ"], [5, "5 מ״מ"]] as const).map(([v, t]) => h("button", { class: st.bleed === v ? "on" : "", text: t, onclick: () => { st.bleed = v; drawLeft(); } })));
      const crop = h("div", { class: "seg wide" }, ...([[true, "עם סימני חיתוך"], [false, "בלי"]] as const).map(([v, t]) => h("button", { class: st.crop === v ? "on" : "", text: t, onclick: () => { st.crop = v; drawLeft(); } })));
      left.append(h("div", { class: "lbl" }, "גלישה", tip("גלישה היא שטח קטן מעבר לקצה הדף, שבית הדפוס חותך אחרי ההדפסה. החיתוך אף פעם לא מדויק לגמרי, ולכן כל מה שאמור להגיע עד הקצה (תמונה עד קצה הדף, מסגרת או רקע) ממשיך עוד קצת מעבר לקו החיתוך, כדי שלא יישאר פס לבן. התקן המקובל הוא 3 מ״מ. אם בדף אין שום דבר שנוגע בקצה ובית הדפוס לא דורש גלישה, אפשר לבחור ״בלי״. כדאי לשאול את בית הדפוס.")), bleed, h("div", { class: "lbl" }, "סימני חיתוך", tip("קווים דקים בפינות הגיליון שמראים לבית הדפוס איפה לחתוך. הם מודפסים מחוץ לגבול הדף ונחתכים יחד עם הגלישה.")), crop);
    }
    left.append(h("div", { class: "lbl", text: st.kind === "print" ? "בדיקה לפני דפוס" : "בדיקות (לידיעה בלבד)" }));
    // What stops a print export comes first, bold and framed in red; then
    // failed checks, then warnings, then what passed.
    const blockRow = row(p.blocking ? "bad" : "ok", p.blocking ? `${p.blocking} שגיאות עימוד שלא אושרו: חוסמות ייצוא לדפוס` : "אין שגיאות עימוד שלא אושרו", p.blocking ? h("button", { class: "link small", text: "הצג", onclick: () => { m.close(); S.leftPanel = "errors"; emit("panel"); } }) : null);
    if (p.blocking && st.kind === "print") blockRow.classList.add("blocker");
    if (p.blocking) left.append(blockRow);
    const rank = { Fail: 0, Warning: 1, Pass: 2 } as const;
    for (const c of [...p.report.checks].sort((a, b) => rank[a.status] - rank[b.status])) {
      left.append(row(c.status === "Pass" ? "ok" : c.status === "Warning" ? "warn" : "bad", CHECK_NAMES[c.id] ?? c.title, c.status !== "Pass" ? h("button", { class: "link small", text: "פרטים", onclick: () => toast(c.details.join(" · ") || c.summary) }) : null));
    }
    if (!p.blocking) left.append(blockRow);
    left.append(
      row(p.waivers_active ? "warn" : "ok", p.waivers_active ? `${p.waivers_active} אישורים פעילים (${p.book_waivers} בהיקף חלק או ספר)` : "אין אישורים פעילים", p.waivers_active ? h("button", { class: "link small", text: "הצג", onclick: () => { m.close(); S.leftPanel = "errors"; emit("panel"); } }) : null),
    );
    left.append(
      h("div", { class: "lbl", text: "מיקום השמירה" }),
      h("div", { class: "row" }, h("span", { class: "ellipsis grow small", dir: "ltr", text: st.path }), h("button", { class: "pill small", text: "שנה", onclick: async () => { const x = await call<string | null>("pick_save_path", { default: st.path }); if (x) { st.path = x; drawLeft(); } } })),
    );
    if (st.kind === "print") {
      left.append(h("div", { class: "row spine-link" }, h("span", { class: "muted small grow", text: "לפני הכנת הכריכה כדאי לחשב את עובי השדרה." }), h("button", { class: "pill small", text: "מחשבון עובי שדרה", onclick: () => openSpineCalc() })));
      left.append(h("p", { class: "muted small license", html: "מותר להפיץ במחיר עלות, או למכור ספר שכתבת ועימדת בעצמך. הוצאה לאור או עימוד בתשלום לאחרים דורשים רישיון מסחרי. <a href='https://github.com/TypesetOK/typesetok' target='_blank'>הרישיון</a>" }));
    }
    const locked = st.kind === "print" && p.blocking > 0;
    status.replaceChildren(
      locked
        ? h("div", { class: "lock-box" }, h("span", { class: "bad-t", text: "ייצוא לדפוס נעול: יש שגיאות שלא אושרו." }), h("button", { class: "pill", text: "עבור לשגיאות", onclick: () => { m.close(); S.leftPanel = "errors"; emit("panel"); } }), h("button", { class: "pill primary", text: "ייצא PDF להגהה במקום", onclick: () => { st.kind = "proof"; st.path = ""; drawTargets(); void load(); } }))
        : h("button", { class: "pill primary big-pill", text: st.kind === "print" ? "ייצוא לדפוס" : "ייצוא להגהה", onclick: run }),
    );
  };

  const run = async () => {
    status.replaceChildren(h("div", { class: "progress-bar" }, h("div", { class: "bar indeterminate" })), h("span", { class: "muted", text: "מייצא…" }));
    try {
      const path = await call<string>("export_pdf", { opts: opts() });
      status.replaceChildren(
        h("div", { class: "ok-t strong", text: "הקובץ מוכן" }),
        h("div", { class: "row" }, h("button", { class: "pill primary", text: "פתח קובץ", onclick: () => void call("open_path", { path }) }), h("button", { class: "pill", text: "פתח תיקייה", onclick: () => void call("open_folder", { path }) }), h("button", { class: "pill", text: "סגור", onclick: () => m.close() })),
      );
    } catch (e) {
      status.replaceChildren(h("div", { class: "bad-t", text: (e as Error).message }), h("button", { class: "pill", text: "חזרה", onclick: () => drawLeft() }));
    }
  };

  drawTargets();
  await load();
}
