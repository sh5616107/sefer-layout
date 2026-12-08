import { call, Design } from "./api";
import { findDialog } from "./find";
import { openExport } from "./export";
import { openProof } from "./proof";
import { browseLibrary } from "./library";
import { openSpineCalc } from "./spine";
import { openSettings, openAbout } from "./settings";
import { editor } from "./editor";
import { selectPart, setTab } from "./parts";
import { setView } from "./pages";
import { emit, goTo, mutate, S } from "./state";
import { debounce, h, toast } from "./ui";
import { buildSourcesIndex, checkSources } from "./sources";
import { startTour } from "./help";

/** The command palette (spec 1.1): plain Hebrew phrases are matched to
 * actions and to settings. No cloud, no language model. */

interface Cmd { label: string; words: string; hint?: string; run: () => void }

function setDesign(patch: Partial<Design>, label: string) {
  const d = { ...S.st!.design, ...patch };
  return mutate(call("set_design", { design: d, label }));
}

function commands(): Cmd[] {
  const d = S.st!.design;
  const goKind = (kind: string) => {
    const p = S.st!.parts.find((x) => x.kind === kind);
    if (p) selectPart(p.id);
    else toast("אין חלק כזה בספר");
  };
  const list: Cmd[] = [
    { label: "סיור מודרך", words: "סיור הדרכה עזרה מדריך הסבר איך", hint: "F1", run: () => startTour() },
    { label: "שני טורים", words: "טורים עמודות שניים 2", run: () => setDesign({ columns: 2 }, "שני טורים") },
    { label: "טור אחד", words: "טורים עמודה אחת 1", run: () => setDesign({ columns: 1 }, "טור אחד") },
    { label: "שלושה טורים", words: "טורים 3", run: () => setDesign({ columns: 3 }, "שלושה טורים") },
    { label: "הגדל אותיות", words: "גדול גודל גופן אותיות הגדל", run: () => setDesign({ body_size: d.body_size + 0.5, leading: d.leading + 0.6 }, "גודל אותיות") },
    { label: "הקטן אותיות", words: "קטן גודל גופן אותיות הקטן", run: () => setDesign({ body_size: Math.max(6, d.body_size - 0.5), leading: Math.max(7, d.leading - 0.6) }, "גודל אותיות") },
    { label: "הגדל הערות", words: "הערות שוליים הגדל גודל", run: () => setDesign({ note_size: d.note_size + 0.5, note_leading: d.note_leading + 0.6 }, "גודל הערות") },
    { label: "הקטן הערות", words: "הערות שוליים הקטן", run: () => setDesign({ note_size: Math.max(6, d.note_size - 0.5), note_leading: Math.max(7, d.note_leading - 0.6) }, "גודל הערות") },
    { label: "כל פרק בעמוד חדש", words: "פרק עמוד חדש", run: () => setDesign({ chapter_new_page: true }, "פרק בעמוד חדש") },
    { label: "פרק ממשיך באותו עמוד", words: "פרק רציף", run: () => setDesign({ chapter_new_page: false }, "פרק רציף") },
    { label: "כל פרק נפתח בצד שמאל", words: "פרק עמוד שמאל שמאלי", run: () => setDesign({ chapter_new_page: true, chapter_side: "left" }, "פרק בצד שמאל") },
    { label: "כל פרק נפתח בצד ימין", words: "פרק עמוד ימין ימני", run: () => setDesign({ chapter_new_page: true, chapter_side: "right" }, "פרק בצד ימין") },
    { label: "פתיח עם חלון", words: "פתיח חלון מילה פותחת גדולה", run: () => setDesign({ opening: "window" }, "פתיח") },
    { label: "פתיח: מילה מודגשת", words: "פתיח מילה ראשונה מודגשת", run: () => setDesign({ opening: "bold" }, "פתיח") },
    { label: "בלי פתיח", words: "פתיח כבה", run: () => setDesign({ opening: "off" }, "פתיח") },
    { label: "מספור פסקאות באותיות", words: "מספור מספר מספרים פסקאות פסקה סעיפים אותיות עבריות א ב ג", run: () => setDesign({ par_numbers: "hebrew" }, "מספור פסקאות") },
    { label: "מספור פסקאות בספרות", words: "מספור מספר מספרים פסקאות פסקה סעיפים ספרות 1 2 3", run: () => setDesign({ par_numbers: "digits" }, "מספור פסקאות") },
    { label: "בלי מספור פסקאות", words: "מספור מספר פסקאות פסקה כבה הסר בטל", run: () => setDesign({ par_numbers: "off" }, "מספור פסקאות") },
    { label: "מספר את הפסקאות שנבחרו", words: "מספור מספר סמן פסקאות שנבחרו נבחרות טווח", run: () => (setTab("text"), void editor.numberPicked(true)) },
    { label: "הסר מספור מהפסקאות שנבחרו", words: "מספור הסר בטל פסקאות שנבחרו טווח", run: () => (setTab("text"), void editor.numberPicked(false)) },
    { label: "מספור לכל הפסקאות", words: "מספור פסקאות כל הכל", run: () => setDesign({ par_number_scope: "all" }, "מספור פסקאות") },
    { label: "מספור רק לפסקאות שסימנתי", words: "מספור פסקאות סימנתי מסומנות טווח", run: () => setDesign({ par_number_scope: "marked" }, "מספור פסקאות") },
    { label: "מספור פסקאות מתחיל מחדש בכל פרק", words: "מספור פסקאות מחדש פרק", run: () => setDesign({ par_number_restart: "chapter" }, "מספור פסקאות") },
    { label: "מספור פסקאות מתחיל מחדש אחרי כל כותרת", words: "מספור פסקאות מחדש כותרת סעיף", run: () => setDesign({ par_number_restart: "heading" }, "מספור פסקאות") },
    { label: "מספור פסקאות רציף בכל הספר", words: "מספור פסקאות רציף ספר", run: () => setDesign({ par_number_restart: "book" }, "מספור פסקאות") },
    { label: "שורה אחרונה ממורכזת", words: "שורה אחרונה מרכוז פסקה", run: () => setDesign({ last_line_center: true }, "שורה אחרונה") },
    { label: "כבה כותרת עליונה", words: "כותרת עליונה", run: () => setDesign({ header_on: false }, "כותרת עליונה") },
    { label: "הפעל כותרת עליונה", words: "כותרת עליונה", run: () => setDesign({ header_on: true }, "כותרת עליונה") },
    { label: "תוכן עניינים", words: "תוכן עניינים", hint: "מעבר", run: () => goKind("toc") },
    { label: "שער", words: "שער כריכה", hint: "מעבר", run: () => goKind("cover") },
    { label: "גוף הספר", words: "גוף טקסט", hint: "מעבר", run: () => goKind("body") },
    { label: "שוליים פנימיים", words: "שוליים פנימי כריכה", hint: "הגדרה", run: () => openField("שוליים פנימיים") },
    { label: "שוליים חיצוניים", words: "שוליים חיצוני", hint: "הגדרה", run: () => openField("שוליים חיצוניים") },
    { label: "גודל עמוד", words: "גודל עמוד רוחב גובה", hint: "הגדרה", run: () => openField("רוחב") },
    { label: "גופן הטקסט", words: "גופן", hint: "הגדרה", run: () => openField("גופן הטקסט") },
    { label: "חיפוש והחלפה", words: "חפש החלף", hint: "Ctrl+H", run: () => findDialog() },
    { label: "הגהה", words: "הגהה בדיקה איות", hint: "F7", run: () => openProof() },
    { label: "בדוק מקורות מול אוצריא", words: "מקורות מראי מקומות ציטוטים אוצריא בדיקה", run: () => void checkSources() },
    { label: "בנה מפתח מקורות", words: "מפתח מקורות פסוקים מראי מקומות", run: () => void buildSourcesIndex() },
    { label: "הוסף תוכן מקובץ Word", words: "וורד word ייבוא יבוא קובץ קבצים docx חבורה הוסף תוכן", run: () => void editor.insertWord() },
    { label: "ספריית עיטורים ומסגרות", words: "ספרייה עיטור עיטורים מסגרת מסגרות קישוט תמונה", run: () => browseLibrary() },
    { label: "מחשבון עובי שדרה", words: "שדרה עובי כריכה גב נייר עמודים מחשבון כריכה רכה קשה", run: () => openSpineCalc() },
    { label: "ייצוא", words: "ייצוא pdf דפוס הגהה", hint: "Ctrl+E", run: () => openExport() },
    { label: "שגיאות", words: "שגיאות התראות", hint: "F8", run: () => { S.leftPanel = "errors"; emit("panel"); } },
    { label: "תצוגת פריסה כפולה", words: "פריסה כפולה שני עמודים", run: () => setView("spread") },
    { label: "תצוגת עמוד בודד", words: "עמוד בודד", run: () => setView("single") },
    { label: "תצוגת רשת", words: "רשת ממוזערים", run: () => setView("grid") },
    { label: "גלילה רציפה", words: "רציף גלילה", run: () => setView("continuous") },
    { label: "מצב כתיבה", words: "כתיבה מסך מלא", hint: "F6", run: () => (document.querySelector('[data-mode-btn="writing"]') as HTMLElement).click() },
    { label: "מצב עימוד", words: "עימוד מסך מלא הגהה חזותית", hint: "F6", run: () => (document.querySelector('[data-mode-btn="layout"]') as HTMLElement).click() },
    { label: "מצב רגיל", words: "רגיל שלושה פאנלים", run: () => (document.querySelector('[data-mode-btn="normal"]') as HTMLElement).click() },
    { label: "הגדרות", words: "הגדרות יחידות מידה", run: () => openSettings() },
    { label: "אודות", words: "אודות רישיון", run: () => openAbout() },
    { label: "סגנון: גוף", words: "סגנון פסקה גוף", hint: "Ctrl+0", run: () => (setTab("text"), editor.setCurrentStyle("body")) },
    { label: "סגנון: כותרת 1", words: "סגנון כותרת פרק", hint: "Ctrl+1", run: () => (setTab("text"), editor.setCurrentStyle("h1")) },
    { label: "סגנון: כותרת 2", words: "סגנון כותרת סעיף", hint: "Ctrl+2", run: () => (setTab("text"), editor.setCurrentStyle("h2")) },
    { label: "סגנון: ציטוט", words: "סגנון ציטוט", run: () => (setTab("text"), editor.setCurrentStyle("quote")) },
    { label: "אחד את הפסקאות שנבחרו", words: "איחוד מיזוג חיבור שורות שבורות פסקאות", hint: "Ctrl+J", run: () => (setTab("text"), void editor.mergePicked()) },
    { label: "עמוד ראשון", words: "התחלה ראשון", run: () => goTo(0) },
    { label: "עמוד אחרון", words: "סוף אחרון", run: () => goTo((S.lay?.pages.length ?? 1) - 1) },
  ];
  // The book's own heading styles (from Word, or added in the headings step).
  for (const e of S.st!.design.extra_heads ?? []) {
    list.push({ label: `סגנון: ${e.name}`, words: `סגנון כותרת ${e.name}`, run: () => (setTab("text"), editor.setCurrentStyle(e.id)) });
  }
  for (const t of S.st!.design.text_styles ?? []) {
    list.push({ label: `סגנון: ${t.name}`, words: `סגנון טקסט ${t.name}`, run: () => (setTab("text"), editor.setCurrentStyle(t.id)) });
  }
  for (const [id, name] of S.st!.templates) {
    list.push({ label: `תבנית: ${name}`, words: "תבנית עיצוב " + name, run: () => void mutate(call("apply_template", { id })) });
  }
  for (const p of S.st!.parts) list.push({ label: `חלק: ${p.name}`, words: "חלק מעבר " + p.name, hint: "מעבר", run: () => selectPart(p.id) });
  return list;
}

function openField(label: string) {
  S.leftPanel = "design";
  document.body.classList.remove("hide-design");
  emit("panel");
  const btn = [...document.querySelectorAll<HTMLButtonElement>("#design-panel .tab")].find((b) => b.textContent === "הגדרות");
  btn?.click();
  setTimeout(() => {
    const row = [...document.querySelectorAll<HTMLElement>("#design-panel .frow")].find((r) => r.textContent?.includes(label));
    if (row) {
      row.closest("details")?.setAttribute("open", "");
      row.scrollIntoView({ block: "center" });
      row.classList.add("flash");
      (row.querySelector("input,select") as HTMLElement | null)?.focus();
    }
  }, 60);
}

const norm = (s: string) => s.replace(/[֑-ׇ"״׳']/g, "").toLowerCase();

export function runCommandPalette() {
  if (!S.st) return;
  const back = h("div", { class: "modal-back top" });
  const input = h("input", { class: "palette-input", placeholder: "מה לעשות? למשל: שני טורים, תוכן עניינים, הגדל הערות", "aria-label": "פקודה" }) as HTMLInputElement;
  const listEl = h("div", { class: "palette-list", role: "listbox" });
  const box = h("div", { class: "palette" }, input, listEl);
  back.append(box);
  document.body.append(back);
  const all = commands();
  let sel = 0;
  let shown: Cmd[] = [];
  const close = () => back.remove();
  const draw = () => {
    const q = norm(input.value.trim());
    const words = q.split(/\s+/).filter(Boolean);
    shown = all
      .map((c) => {
        const hay = norm(c.label + " " + c.words);
        if (!words.length) return { c, s: 1 };
        let s = 0;
        for (const w of words) {
          if (hay.includes(w)) s += norm(c.label).includes(w) ? 3 : 1;
          else if (w.length > 2 && hay.includes(w.slice(0, -1))) s += 0.5;
          else return { c, s: 0 };
        }
        return { c, s };
      })
      .filter((x) => x.s > 0)
      .sort((a, b) => b.s - a.s)
      .slice(0, 12)
      .map((x) => x.c);
    sel = Math.min(sel, Math.max(0, shown.length - 1));
    listEl.replaceChildren(
      ...shown.map((c, i) =>
        h("button", { class: "palette-item" + (i === sel ? " sel" : ""), role: "option", onclick: () => run(c) }, h("span", { text: c.label }), c.hint ? h("span", { class: "muted small", text: c.hint }) : null),
      ),
    );
    if (!shown.length) listEl.append(h("div", { class: "muted pad", text: "לא נמצאה פקודה מתאימה" }));
  };
  const run = (c: Cmd) => {
    close();
    try {
      c.run();
    } catch (e) {
      toast((e as Error).message, { error: true });
    }
  };
  input.addEventListener("input", debounce(draw, 30));
  input.addEventListener("keydown", (e) => {
    if (e.key === "Escape") close();
    else if (e.key === "ArrowDown") { e.preventDefault(); sel = Math.min(sel + 1, shown.length - 1); draw(); }
    else if (e.key === "ArrowUp") { e.preventDefault(); sel = Math.max(sel - 1, 0); draw(); }
    else if (e.key === "Enter" && shown[sel]) run(shown[sel]);
  });
  back.addEventListener("mousedown", (e) => { if (e.target === back) close(); });
  draw();
  input.focus();
}
