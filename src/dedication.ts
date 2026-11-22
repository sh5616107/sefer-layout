// The form for a ready-made page: "in memory of" (לעילוי נשמת) and
// dedications. The page is built in the backend from these lines; the form
// only edits them, picks the kind, the frame and the ornament, and shows
// small previews of the frames with the user's own lines.

import { call } from "./api";
import { mutate, S } from "./state";
import { confirmBox, debounce, h } from "./ui";
import { LibImg, openLibrary } from "./library";

export interface TplLine { role: string; text: string; pre: string; suf: string }
export interface PageTpl {
  kind: string; look: string; ornament: string; lines: TplLine[];
  /** A frame and an ornament from the ornaments library ("img"). */
  frame_img?: LibImg | null; orn_img?: LibImg | null;
}
interface Catalog {
  kinds: { id: string; name: string; lines: { role: string; label: string }[] }[];
  looks: [string, string][];
  ornaments: [string, string][];
}

let catalogP: Promise<Catalog> | null = null;
const catalog = () => (catalogP ??= call<Catalog>("page_tpl_catalog").catch((e) => { catalogP = null; throw e; }));

/** Lines that read as a few rows get a box of several rows. */
const MULTI = new Set(["praise", "blessing", "quote", "body"]);

const ROLE_LABEL: Record<string, string> = {
  top: "שורת פתיחה", intro: "כותרת", honor: "תואר", name: "שם", joiner: "מחבר", praise: "דברי שבח", quote: "פסוק",
  relation: "קרבה", date: "תאריך", body: "פתיחה", blessing: "ברכה", sign: "חתימה", closing: "חתימה",
};

function svgImg(svg: string, alt: string): HTMLImageElement {
  // Each preview in its own image, so glyph ids of one never clash with another's.
  return h("img", { class: "tpl-thumb-img", alt, src: "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg) });
}

const clone = (t: PageTpl): PageTpl => JSON.parse(JSON.stringify(t));

export function dedicationForm(partId: string, tpl: PageTpl, onTextMode: () => void): HTMLElement {
  const ro = !!S.st?.readonly;
  let t = clone(tpl);
  const root = h("div", { class: "gen-form tpl-form" });
  const save = debounce(() => void mutate(call("set_page_tpl", { partId, tpl: t })).catch(() => {}), 500);
  const refreshThumbs = debounce(() => void drawThumbs(), 900);
  const changed = (thumbs = true) => {
    save();
    if (thumbs) refreshThumbs();
  };

  const kindRow = h("div", { class: "chips" });
  const lookRow = h("div", { class: "tpl-looks" });
  const ornRow = h("div", { class: "chips" });
  const linesBox = h("div", { class: "tpl-lines" });
  let cat: Catalog | null = null;
  let thumbSeq = 0;

  const label = (i: number, role: string) => cat?.kinds.find((k) => k.id === t.kind)?.lines[i]?.label ?? ROLE_LABEL[role] ?? role;

  function drawKinds() {
    kindRow.replaceChildren(
      ...cat!.kinds.map((k) =>
        h("button", {
          class: "chip" + (k.id === t.kind ? " on" : ""),
          text: k.name,
          disabled: ro,
          onclick: async () => {
            if (k.id === t.kind) return;
            if (!(await confirmBox(`לעבור ל״${k.name}״? השורות שכתבת יוחלפו בנוסח לדוגמה, ואפשר לבטל.`, "החלף"))) return;
            save.flush();
            // The backend builds the new kind with its own frame, ornament and sample lines.
            const fresh = await call<PageTpl>("page_tpl_new", { kind: k.id }).catch(() => null);
            if (!fresh) return;
            t = fresh;
            drawAll();
            save.flush();
            void drawThumbs();
          },
        }),
      ),
    );
  }

  function drawOrnaments() {
    const lib = t.ornament === "img" && t.orn_img;
    ornRow.replaceChildren(
      ...cat!.ornaments.map(([id, name]) =>
        h("button", {
          class: "chip" + (id === t.ornament ? " on" : ""),
          text: name,
          disabled: ro,
          onclick: () => {
            t.ornament = id;
            drawOrnaments();
            changed();
          },
        }),
      ),
      h(
        "button",
        {
          class: "chip lib-chip" + (lib ? " on" : ""),
          disabled: ro,
          title: lib ? `מהספרייה: ${t.orn_img!.name}. לחץ להחלפה` : "עיטור מתיקיית העיטורים שלך",
          onclick: async () => {
            const img = await openLibrary("ornament");
            if (!img) return;
            t.orn_img = img;
            t.ornament = "img";
            drawOrnaments();
            changed();
          },
        },
        lib ? `מהספרייה: ${t.orn_img!.name}` : "מהספרייה…",
      ),
    );
  }

  function drawLooks() {
    lookRow.replaceChildren(
      ...cat!.looks.map(([id, name]) =>
        h(
          "button",
          {
            class: "tpl-look" + (id === t.look ? " on" : ""),
            dataset: { look: id },
            title: name,
            disabled: ro,
            onclick: () => {
              t.look = id;
              lookRow.querySelectorAll(".tpl-look").forEach((b) => b.classList.toggle("on", (b as HTMLElement).dataset.look === id));
              save();
            },
          },
          h("div", { class: "tpl-thumb" }, h("span", { class: "muted small", text: "…" })),
          h("span", { class: "small", text: name }),
        ),
      ),
      h(
        "button",
        {
          class: "tpl-look" + (t.look === "img" ? " on" : ""),
          dataset: { look: "img" },
          title: t.frame_img ? `מהספרייה: ${t.frame_img.name}. לחץ להחלפה` : "מסגרת מתיקיית העיטורים שלך",
          disabled: ro,
          onclick: async () => {
            const img = await openLibrary("frame");
            if (!img) return;
            t.frame_img = img;
            t.look = "img";
            drawLooks();
            save();
            void drawThumbs();
          },
        },
        h("div", { class: "tpl-thumb" }, h("span", { class: "muted", text: t.frame_img ? "…" : "+" })),
        h("span", { class: "small ellipsis", text: t.frame_img ? t.frame_img.name : "מהספרייה…" }),
      ),
    );
  }

  /** Small pages of each frame with the current lines, one after another. */
  async function drawThumbs() {
    const my = ++thumbSeq;
    const looks: [string, string][] = [...cat!.looks, ...(t.frame_img ? ([["img", t.frame_img.name]] as [string, string][]) : [])];
    for (const [id, name] of looks) {
      if (my !== thumbSeq || !root.isConnected) return;
      const svg = await call<string>("page_tpl_preview", { tpl: { ...t, look: id } }).catch(() => "");
      if (my !== thumbSeq) return;
      const slot = lookRow.querySelector(`.tpl-look[data-look="${id}"] .tpl-thumb`);
      if (slot && svg) slot.replaceChildren(svgImg(svg, name));
    }
  }

  function input(value: string, ph: string, multi: boolean, set: (v: string) => void, cls = "") {
    const el = multi
      ? (h("textarea", { class: "field area tpl-area " + cls, rows: 2, dir: "rtl", placeholder: ph, disabled: ro }) as HTMLTextAreaElement)
      : (h("input", { class: "field " + cls, dir: "rtl", placeholder: ph, disabled: ro }) as HTMLInputElement);
    el.value = value;
    el.addEventListener("input", () => {
      set(el.value);
      changed();
    });
    el.addEventListener("blur", () => save.flush());
    return el;
  }

  function drawLines() {
    linesBox.replaceChildren(
      ...t.lines.map((ln, i) => {
        const name = label(i, ln.role);
        if (ln.role === "name") {
          return h(
            "label",
            { class: "tpl-line" },
            h("span", { class: "small strong", text: name }),
            h(
              "div",
              { class: "tpl-name" },
              input(ln.pre, "רבי", false, (v) => (ln.pre = v), "tpl-small"),
              input(ln.text, "פלוני בן פלוני", false, (v) => (ln.text = v), "tpl-main"),
              input(ln.suf, "זצ״ל", false, (v) => (ln.suf = v), "tpl-small"),
            ),
          );
        }
        return h(
          "label",
          { class: "tpl-line" },
          h("span", { class: "small strong", text: name }),
          input(ln.text, MULTI.has(ln.role) ? "כל שורה כאן היא שורה בעמוד" : "", MULTI.has(ln.role), (v) => (ln.text = v)),
        );
      }),
    );
  }

  function drawAll() {
    drawKinds();
    drawLooks();
    drawOrnaments();
    drawLines();
  }

  root.append(
    h("h3", { text: "דף הקדשה ולעילוי נשמת" }),
    h("p", { class: "muted", text: "ממלאים את השורות, והעמוד נבנה מהן: גודל האותיות מותאם כך שהכול ייכנס במסגרת, ממורכז בעמוד. שורה ריקה לא תודפס." }),
    h("div", { class: "tpl-sec" }, h("div", { class: "small strong", text: "סוג הדף" }), kindRow),
    h("div", { class: "tpl-sec" }, h("div", { class: "small strong", text: "מסגרת" }), lookRow),
    h("div", { class: "tpl-sec" }, h("div", { class: "small strong", text: "עיטור" }), ornRow),
    h("div", { class: "tpl-sec" }, h("div", { class: "small strong", text: "הנוסח" }), linesBox),
  );
  if (!ro)
    root.append(
      h(
          "div",
          { class: "row tpl-foot" },
          h("button", {
            class: "pill small",
            text: "עבור לטקסט חופשי",
            title: "השורות יהפכו לפסקאות רגילות שאפשר לערוך ולעצב בחופשיות",
            onclick: async () => {
              if (!(await confirmBox("להפוך את הדף לטקסט חופשי? השורות יישמרו כפסקאות רגילות, והמסגרת והעיטור יוסרו. אפשר לבטל.", "המר"))) return;
              save.cancel();
              await mutate(call("set_page_tpl", { partId, tpl: null, toText: true }));
              onTextMode();
            },
          }),
        ),
    );

  void catalog().then((c) => {
    cat = c;
    drawAll();
    void drawThumbs();
  });
  return root;
}

/** For a dedication part in free text: offers the ready-made pages. */
export function offerTemplates(partId: string, reload: () => void): HTMLElement | null {
  if (S.st?.readonly) return null;
  return h(
    "div",
    { class: "tpl-offer" },
    h("span", { class: "muted small", text: "רוצה דף מעוצב מוכן, עם מסגרת ועיטור?" }),
    h("button", {
      class: "pill small",
      text: "דפים מוכנים",
      onclick: async () => {
        const tpl = await call<PageTpl>("page_tpl_new", { kind: "ilui" });
        await mutate(call("set_page_tpl", { partId, tpl }));
        reload();
      },
    }),
  );
}
