import { call } from "./api";
import { editor } from "./editor";
import { reloadEditor, selectPart, setTab } from "./parts";
import { goTo, mutate, S } from "./state";
import { h, modal, toast } from "./ui";

interface Item {
  id: string; kind: string; par_id: string; part_id: string; part_name: string; page: number | null;
  start: number; end: number; context: string; message: string; suggestion: string | null;
}
interface Report { items: Item[]; spelling_available: boolean; ignored: number }

const KINDS: [string, string][] = [
  ["pairs", "סוגריים ומירכאות שלא זוגו"],
  ["reversed", "סוגריים הפוכים"],
  ["spaces", "רווחים וסימני פיסוק"],
  ["geresh", "גרש וגרשיים"],
  ["maqaf", "מקף במקום מקף עליון"],
  ["niqqud", "ניקוד שבור"],
  ["divine", "שם ה׳ כתוב במלואו"],
  ["spelling", "איות"],
];

/** Proofreading screen (spec 7.0). Opens as its own window with three
 * columns: kinds of checks, the item in context, all occurrences. */
export async function openProof() {
  if (!S.st) return;
  const m = modal("הגהה", { wide: true, width: 980 });
  const settings = S.init!.settings;
  let rep: Report = { items: [], spelling_available: false, ignored: 0 };
  let kind = "";
  let idx = 0;
  const cols = h("div", { class: "proof" });
  m.body.append(cols);

  const run = async () => {
    await call("save_settings", { settings });
    rep = await call<Report>("proof_run", { opts: { spelling: settings.proof_spelling, divine: settings.proof_divine_name } });
    if (!kind || !KINDS.some(([k]) => k === kind && count(k) > 0)) kind = KINDS.find(([k]) => count(k) > 0)?.[0] ?? "pairs";
    idx = 0;
    draw();
  };
  const count = (k: string) => rep.items.filter((i) => i.kind === k).length;
  const items = () => rep.items.filter((i) => i.kind === kind);

  const jump = async (it: Item) => {
    if (it.page !== null) goTo(it.page);
    if (S.part !== it.part_id) selectPart(it.part_id, false);
    setTab("text");
    await reloadEditor();
    await editor.focusPar(it.par_id);
  };

  const fixOne = async (it: Item) => {
    if (it.suggestion === null) return;
    await mutate(call("proof_fix", { fixes: [{ par_id: it.par_id, start: it.start, end: it.end, with: it.suggestion }] }));
    await reloadEditor();
    await run();
  };

  const draw = () => {
    const list = items();
    const cur = list[idx];
    const kindsCol = h("div", { class: "pcol kinds" });
    for (const [k, name] of KINDS) {
      const n = k === "spelling" ? 0 : count(k);
      const off = (k === "spelling" && !settings.proof_spelling) || (k === "divine" && !settings.proof_divine_name);
      kindsCol.append(
        h("button", { class: "kind" + (k === kind ? " on" : "") + (n === 0 ? " zero" : ""), onclick: () => { kind = k; idx = 0; draw(); } }, h("span", { text: name }), h("span", { class: "badge", text: off ? "כבויה" : String(n) })),
      );
    }
    kindsCol.append(
      h("button", { class: "pill small", text: "בדוק שוב", onclick: () => void run() }),
      h("p", { class: "muted small", text: "בדיקת האיות אינה זמינה: עדיין לא נבחר מילון עברי עם רישיון שמתיישב עם רישיון הפרויקט." }),
      h("p", { class: "muted small", text: rep.ignored ? `${rep.ignored} פריטים הותעלמו בספר הזה` : "" }),
    );
    const mid = h("div", { class: "pcol mid" });
    if (!cur) {
      mid.append(h("div", { class: "empty-state" }, h("p", { class: "strong", text: kind === "spelling" ? "בדיקת האיות כבויה" : "אין פריטים בסוג הזה" }), h("p", { class: "muted", text: "בחר סוג אחר מהרשימה, או לחץ ״בדוק שוב״ אחרי עריכה." })));
    } else {
      const ctxEl = h("div", { class: "ctx", dir: "rtl" });
      ctxEl.textContent = cur.context;
      mid.append(
        h("div", { class: "muted small", text: `${cur.part_name} · עמוד ${cur.page !== null ? S.lay?.pages[cur.page]?.label || cur.page + 1 : "?"} · פריט ${idx + 1} מתוך ${list.length}` }),
        ctxEl,
        h("div", { class: "strong", text: cur.message }),
        cur.suggestion !== null ? h("div", { class: "small" }, "הצעה: ", h("span", { class: "sugg", text: cur.suggestion === "" ? "(הסרה)" : cur.suggestion })) : h("div", { class: "muted small", text: "אין תיקון אוטומטי. אפשר לעבור לטקסט ולתקן ידנית." }),
        h(
          "div",
          { class: "row wrap" },
          cur.suggestion !== null ? h("button", { class: "pill primary", text: "תקן", onclick: () => void fixOne(cur) }) : h("button", { class: "pill primary", text: "עבור לטקסט", onclick: () => void jump(cur) }),
          cur.suggestion !== null && list.filter((x) => x.message === cur.message && x.suggestion !== null).length > 1
            ? h("button", { class: "pill", text: `תקן את כל ${list.filter((x) => x.message === cur.message && x.suggestion !== null).length}`, onclick: () => void fixAll(list.filter((x) => x.message === cur.message && x.suggestion !== null)) })
            : null,
          h("button", { class: "pill", text: "דלג", onclick: () => { idx = Math.min(idx + 1, list.length - 1); draw(); } }),
          h("button", { class: "pill", text: "התעלם בכל הספר", onclick: async () => { await call("proof_ignore", { ids: [cur.id] }); await run(); } }),
          h("button", { class: "link", text: "עבור לטקסט", onclick: () => void jump(cur) }),
        ),
      );
    }
    const right = h("div", { class: "pcol occ" }, h("div", { class: "lbl", text: "כל המופעים" }));
    list.forEach((x, i) => right.append(h("button", { class: "occ-item" + (i === idx ? " on" : ""), text: x.context, onclick: () => { idx = i; draw(); void jump(x); } })));
    cols.replaceChildren(kindsCol, mid, right);
  };

  const fixAll = async (list: Item[]) => {
    const ok = window.confirm(`לתקן ${list.length} מופעים בבת אחת? אפשר לבטל את כולם יחד.`);
    if (!ok) return;
    await mutate(call("proof_fix", { fixes: list.map((x) => ({ par_id: x.par_id, start: x.start, end: x.end, with: x.suggestion ?? "" })) }));
    toast(`תוקנו ${list.length} מופעים`);
    await reloadEditor();
    await run();
  };

  m.el.addEventListener("keydown", (e) => {
    const list = items();
    if (e.key === "ArrowDown") { idx = Math.min(idx + 1, list.length - 1); draw(); e.preventDefault(); }
    else if (e.key === "ArrowUp") { idx = Math.max(idx - 1, 0); draw(); e.preventDefault(); }
    else if (e.key === "Enter" && list[idx]) { void fixOne(list[idx]); e.preventDefault(); }
  });
  m.el.tabIndex = 0;
  m.el.focus();
  await run();
}
