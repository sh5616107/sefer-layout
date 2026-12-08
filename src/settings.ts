import { call } from "./api";
import { S } from "./state";
import { getVersion } from "@tauri-apps/api/app";
import { h, modal, unitLabel } from "./ui";
import { checkNow } from "./update";

export function openSettings() {
  const s = S.init!.settings;
  const m = modal("הגדרות", { width: 460 });
  const unit = h("select", { class: "field", "aria-label": "יחידת מידה" }) as HTMLSelectElement;
  for (const u of ["mm", "cm", "in", "pt"]) unit.append(h("option", { value: u, text: unitLabel(u), selected: s.unit === u }));
  const size = h("input", { class: "field num", type: "number", min: "12", max: "32", value: String(s.reading_size) }) as HTMLInputElement;
  const spell = h("input", { type: "checkbox", checked: s.proof_spelling }) as HTMLInputElement;
  const divine = h("input", { type: "checkbox", checked: s.proof_divine_name }) as HTMLInputElement;
  m.body.append(
    h("label", { class: "lbl", text: "יחידת מידה" }, unit),
    h("label", { class: "lbl", text: "גודל גופן הקריאה בעורך" }, size),
    h("div", { class: "lbl", text: "הגהה" }),
    h("label", { class: "chk" }, spell, "בדיקת איות (כבויה כברירת מחדל: בספרי קודש היא מייצרת הרבה התראות שווא)"),
    h("label", { class: "chk" }, divine, "בדיקת כתיב שם ה׳"),
    h("div", { class: "lbl", text: "קיצורי מקלדת" }),
    h("div", { class: "kbd-list" }, ...shortcuts().map(([k, t]) => h("div", { class: "row between" }, h("span", { text: t }), h("kbd", { text: k })))),
    h("p", { class: "muted small", text: "הקיצורים פועלים לפי מיקום המקש, ולכן עובדים גם כשהמקלדת על עברית." }),
    h(
      "div",
      { class: "row end" },
      h("button", {
        class: "pill primary",
        text: "שמור",
        onclick: async () => {
          s.unit = unit.value;
          s.reading_size = Number(size.value) || 18;
          s.proof_spelling = spell.checked;
          s.proof_divine_name = divine.checked;
          await call("save_settings", { settings: s });
          document.documentElement.style.setProperty("--reading-size", `${s.reading_size}px`);
          m.close();
        },
      }),
    ),
  );
}

export function shortcuts(): [string, string][] {
  return [
    ["Ctrl+K", "פלטת פקודות"], ["Ctrl+F / Ctrl+H", "חיפוש והחלפה"], ["Ctrl+G", "מעבר לעמוד"], ["Ctrl+Alt+F", "הוספת הערת שוליים"],
    ["Ctrl+0 / Ctrl+1…4", "סגנון גוף / כותרת"], ["Ctrl+M", "תצוגה מקדימה / סימונים"], ["F8 / Shift+F8", "השגיאה הבאה / הקודמת"],
    ["F7", "הגהה"], ["Ctrl+E", "ייצוא"], ["Ctrl+[ / Ctrl+]", "פאנל חלקים / עיצוב"], ["F6", "מעבר בין מצבי עבודה"], ["Ctrl+Z / Ctrl+Y", "ביטול ושחזור"],
  ];
}

export function openAbout() {
  const m = modal("אודות", { width: 520 });
  const ver = h("span", { text: "" });
  void getVersion().then((v) => (ver.textContent = v));
  m.body.append(
    h("h3", { text: "כתר הספר" }),
    h("p", { class: "para", text: "ממשק עימוד לספרי קודש, מבוסס על TypesetOK." }),
    h("p", { class: "muted small" }, "גרסה ", ver, ` · גרסת המנוע: ${S.init?.engine_version ?? ""}`),
    h("div", { class: "row" }, h("button", { class: "pill", text: "בדוק עדכונים", onclick: () => checkNow() })),
    h("p", { class: "para small", text: "הממשק מופץ תחת הרישיון TOK-NCCL 1.2, עם קוד המקור המלא. הזכויות במנוע שייכות ל-TypesetOK ולבעלי הזכויות בו." }),
    h("p", { class: "para small" }, "קוד המקור של כתר הספר: ", h("a", { href: "https://github.com/sh5616107/sefer-layout", target: "_blank", text: "github.com/sh5616107/sefer-layout" })),
    h("p", { class: "para small" }, "המנוע המקורי: ", h("a", { href: "https://github.com/TypesetOK/typesetok", target: "_blank", text: "github.com/TypesetOK/typesetok" })),
    h("p", { class: "para small", text: "גופנים מובנים: Frank Ruhl Libre, David Libre, Noto Serif Hebrew, Noto Rashi Hebrew, תחת רישיון SIL OFL." }),
    h("p", { class: "muted small", text: "אין בתוכנה טלמטריה, חשבונות או שירותי ענן. התוכנה פונה לרשת רק כדי לבדוק אם יש גרסה חדשה." }),
  );
}
