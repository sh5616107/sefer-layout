import { call, Match } from "./api";
import { editor } from "./editor";
import { notes } from "./notes";
import { reloadEditor, selectPart, setTab } from "./parts";
import { emit, goTo, mutate, S } from "./state";
import { debounce, h, modal, toast } from "./ui";

/** Search and replace across the book. Niqqud and cantillation are ignored
 * unless the box is ticked (spec 3.2). */
export function findDialog(initial = "") {
  const m = modal("חיפוש והחלפה", { width: 560 });
  const q = h("input", { class: "field", placeholder: "חפש", value: initial, "aria-label": "חיפוש" }) as HTMLInputElement;
  const r = h("input", { class: "field", placeholder: "החלף ב…", "aria-label": "החלפה" }) as HTMLInputElement;
  const nik = h("input", { type: "checkbox" }) as HTMLInputElement;
  const withNotes = h("input", { type: "checkbox", checked: true }) as HTMLInputElement;
  const scope = h("select", { class: "field", "aria-label": "היקף" }) as HTMLSelectElement;
  scope.append(h("option", { value: "", text: "כל הספר" }), h("option", { value: S.part, text: "החלק הנבחר" }));
  const list = h("div", { class: "find-list" });
  const info = h("div", { class: "muted small" });
  let matches: Match[] = [];
  const opts = () => ({ match_niqqud: nik.checked, part_id: scope.value || null, include_notes: withNotes.checked });
  const run = debounce(async () => {
    if (!q.value.trim()) {
      matches = [];
      list.replaceChildren();
      info.textContent = "";
      return;
    }
    matches = await call<Match[]>("find_text", { query: q.value, opts: opts() });
    info.textContent = matches.length ? `${matches.length}${matches.length >= 1000 ? "+" : ""} תוצאות` : "לא נמצא";
    list.replaceChildren(
      ...matches.slice(0, 200).map((x) =>
        h(
          "button",
          {
            class: "find-item",
            onclick: async () => {
              if (S.part !== x.part_id) selectPart(x.part_id, false);
              setTab("text");
              await reloadEditor();
              await editor.focusPar(x.par_id);
              const pg = await call<number | null>("locate", { parId: x.par_id });
              if (pg !== null) goTo(pg);
              // A match in a note opens the note, with the cursor on it.
              if (x.note_id) {
                if (notes.partId !== x.part_id) await notes.load(x.part_id);
                notes.placeCaret(x.note_id, x.start);
              }
            },
          },
          x.note_id ? h("span", { class: "find-tag", text: "הערה" }) : null,
          x.context,
        ),
      ),
    );
  }, 200);
  q.addEventListener("input", run);
  nik.addEventListener("change", run);
  withNotes.addEventListener("change", run);
  scope.addEventListener("change", run);
  m.body.append(
    h("label", { class: "lbl", text: "חיפוש" }, q),
    h("label", { class: "lbl", text: "החלפה" }, r),
    h("div", { class: "row" }, h("label", { class: "chk" }, nik, "התאם ניקוד וטעמים"), h("label", { class: "chk" }, withNotes, "כולל הערות"), h("span", { class: "grow" }), scope),
    info,
    list,
    h(
      "div",
      { class: "row end" },
      h("button", {
        class: "pill primary",
        text: "החלף הכל",
        onclick: async () => {
          if (!matches.length) return;
          const n = await mutate(call<number>("replace_text", { query: q.value, with: r.value, opts: opts(), only: null }));
          toast(`הוחלפו ${n} מופעים`, { action: "בטל", onAction: () => emit("undo-request") });
          await reloadEditor();
          run();
        },
      }),
    ),
  );
  q.focus();
  q.select();
  if (initial) run();
}
