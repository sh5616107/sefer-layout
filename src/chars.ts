import { editor } from "./editor";
import { S } from "./state";
import { h, modal, toast } from "./ui";

/** Character picker (the "תו" button): niqqud, cantillation marks and Hebrew
 * punctuation that are hard to type on a regular keyboard. The character goes
 * in at the caret of the text editor, and the picker stays open so several
 * marks can be added to one letter. */

const NIQQUD: [string, string][] = [
  ["ְ", "שווא"], ["ֱ", "חטף סגול"], ["ֲ", "חטף פתח"], ["ֳ", "חטף קמץ"],
  ["ִ", "חיריק"], ["ֵ", "צירה"], ["ֶ", "סגול"], ["ַ", "פתח"],
  ["ָ", "קמץ"], ["ׇ", "קמץ קטן"], ["ֹ", "חולם"], ["ֺ", "חולם חסר לוו"],
  ["ֻ", "קובוץ"], ["ּ", "דגש או מפיק"], ["ׁ", "נקודת שי״ן"], ["ׂ", "נקודת שׂי״ן"],
  ["ֽ", "מתג"], ["ֿ", "רפה"],
];

const TAAMIM: [string, string][] = [
  ["֑", "אתנחתא"], ["֒", "סגול"], ["֓", "שלשלת"], ["֔", "זקף קטן"],
  ["֕", "זקף גדול"], ["֖", "טפחא"], ["֗", "רביע"], ["֘", "זרקא"],
  ["֙", "פשטא"], ["֚", "יתיב"], ["֛", "תביר"], ["֜", "גרש"],
  ["֝", "גרש מוקדם"], ["֞", "גרשיים"], ["֟", "קרני פרה"], ["֠", "תלישא גדולה"],
  ["֡", "פזר"], ["֣", "מונח"], ["֤", "מהפך"], ["֥", "מרכא"],
  ["֦", "מרכא כפולה"], ["֧", "דרגא"], ["֨", "קדמא"], ["֩", "תלישא קטנה"],
  ["֪", "ירח בן יומו"], ["֫", "עולה"], ["֬", "עילוי"], ["֭", "דחי"],
  ["֮", "צינור"],
];

const PUNCT: [string, string][] = [
  ["־", "מקף"], ["׳", "גרש"], ["״", "גרשיים"], ["׀", "פסק"],
  ["׃", "סוף פסוק"], ["–", "קו מפריד"], ["—", "קו ארוך"], ["„", "מירכאות פותחות"],
  ["”", "מירכאות סוגרות"], ["«", "גרשיים זוויתיים פותחים"], ["»", "גרשיים זוויתיים סוגרים"], ["§", "סעיף"],
  ["…", "שלוש נקודות"], [" ", "רווח קשיח"],
];

const DOTTED = "◌";

export function openCharPicker() {
  if (S.st?.readonly) return toast("הספר פתוח לקריאה בלבד");
  const sel = getSelection();
  if (!sel || !sel.rangeCount || !editor.el.contains(sel.anchorNode)) {
    toast("מקם את הסמן בטקסט, במקום שבו יבוא התו");
    return;
  }
  let saved = sel.getRangeAt(0).cloneRange();
  const host = saved.startContainer.parentElement?.closest(".blk-cell, .blk-text, .fn-text") as HTMLElement | null;

  const insert = (ch: string) => {
    if (!host?.isConnected) return;
    host.focus();
    const s = getSelection()!;
    s.removeAllRanges();
    s.addRange(saved);
    document.execCommand("insertText", false, ch);
    if (s.rangeCount) saved = s.getRangeAt(0).cloneRange();
  };

  const m = modal("בחירת תו", { width: 520 });
  const section = (title: string, list: [string, string][], combining: boolean) =>
    h(
      "div",
      { class: "char-sec" },
      h("div", { class: "lbl", text: title }),
      h(
        "div",
        { class: "char-grid" },
        ...list.map(([c, name]) =>
          h("button", {
            class: "char-btn",
            title: `${name} · U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}`,
            "aria-label": name,
            text: c === " " ? "␣" : combining ? DOTTED + c : c,
            // keep the caret where it is
            onmousedown: (e: Event) => e.preventDefault(),
            onclick: () => insert(c),
          }),
        ),
      ),
    );
  m.body.append(
    h("p", { class: "muted small", text: "לחיצה מוסיפה את התו במקום הסמן. אפשר להוסיף כמה סימנים לאות אחת לפני שסוגרים." }),
    section("ניקוד", NIQQUD, true),
    section("טעמי המקרא", TAAMIM, true),
    section("פיסוק", PUNCT, false),
  );
}
