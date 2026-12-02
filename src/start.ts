import { call, DocxPreview, ImpHead, Recent } from "./api";
import { S } from "./state";
import { $, fmtDate, h, kindNames, modal, toast, confirmBox, uniqueSvg, pastedText } from "./ui";
import { tip } from "./help";

export interface StartHooks {
  onOpened: () => Promise<void>;
  openSettings: () => void;
  openAbout: () => void;
}

let hooks: StartHooks;

/** What opening or creating a book does next. Set at startup, since a book
 *  can be opened from the book menu without the start screen ever showing. */
export function setStartHooks(hk: StartHooks) {
  hooks = hk;
}

export function showStart(hk: StartHooks) {
  hooks = hk;
  const root = $("start");
  root.hidden = false;
  $("app").hidden = true;
  render(root);
}

export function hideStart() {
  $("start").hidden = true;
  $("app").hidden = false;
}

function render(root: HTMLElement) {
  const init = S.init!;
  root.replaceChildren();
  const search = h("input", { class: "search", placeholder: "חיפוש בספרים שלי", "aria-label": "חיפוש בספרים" }) as HTMLInputElement;
  const shelf = h("div", { class: "shelf" });
  const drawShelf = () => {
    shelf.replaceChildren();
    const q = search.value.trim();
    const list = init.recents.filter((r) => !q || r.title.includes(q) || r.author.includes(q));
    if (!list.length) {
      shelf.append(h("div", { class: "muted pad", text: init.recents.length ? "לא נמצא ספר כזה" : "עדיין אין ספרים. התחל בספר חדש." }));
    }
    for (const r of list) shelf.append(bookCard(r, drawShelf));
    shelf.append(
      h("button", { class: "book more", onclick: () => openBook(undefined) }, h("div", { class: "more-label", text: "ספרים נוספים…" })),
    );
  };
  search.addEventListener("input", drawShelf);

  root.append(
    h(
      "div",
      { class: "start-corner" },
      h("button", { class: "link", text: "הגדרות", onclick: () => hooks.openSettings() }),
      h("button", { class: "link", text: "אודות", onclick: () => hooks.openAbout() }),
    ),
    h(
      "div",
      { class: "start-inner" },
      h("h1", { class: "start-title", text: "כתר הספר" }),
      h("p", { class: "muted center", text: "עימוד ספרי קודש, בלי חשבון ובלי חיבור לרשת" }),
      h(
        "div",
        { class: "start-actions" },
        h("button", { class: "big primary", text: "ספר חדש", onclick: () => newBookWizard() }),
        h("button", { class: "big", text: "ספר מקובץ Word", onclick: () => newBookWizard(true) }),
        h("button", { class: "big", text: "פתח ספר", onclick: () => openBook(undefined) }),
      ),
      h("div", { class: "row between" }, h("h2", { class: "shelf-title", text: "ספרים אחרונים" }), search),
      shelf,
    ),
  );
  drawShelf();
}

function bookCard(r: Recent, redraw: () => void) {
  const missing = !r.exists;
  const hue = [...r.title].reduce((a, c) => (a * 31 + c.charCodeAt(0)) % 360, 20);
  const card = h(
    "button",
    {
      class: "book" + (missing ? " missing" : ""),
      title: r.path,
      onclick: () => {
        if (missing) return missingDialog(r, redraw);
        void openBook(r.path);
      },
    },
    h(
      "div",
      { class: "cover", style: { background: `hsl(${hue} 28% 36%)` } },
      h("div", { class: "cover-rule" }),
      h("div", { class: "cover-title", text: r.title }),
      h("div", { class: "cover-author", text: r.author || "\u00A0" }),
    ),
    h("div", { class: "strong ellipsis", text: r.title }),
    h("div", { class: "muted small", text: missing ? "הקובץ הוזז" : `${r.pages || "?"} עמודים · ${fmtDate(r.edited)}` }),
  );
  return card;
}

function missingDialog(r: Recent, redraw: () => void) {
  const m = modal("הקובץ הוזז או נמחק", { width: 420 });
  m.body.append(
    h("p", { class: "para", text: `לא נמצא הקובץ של ״${r.title}״.` }),
    h("div", { class: "muted small", text: r.path }),
    h(
      "div",
      { class: "row end" },
      h("button", {
        class: "pill",
        text: "הסר מהמדף",
        onclick: async () => {
          await call("forget_recent", { path: r.path });
          S.init!.recents = S.init!.recents.filter((x) => x.path !== r.path);
          m.close();
          redraw();
        },
      }),
      h("button", {
        class: "pill primary",
        text: "אתר את הקובץ",
        onclick: async () => {
          m.close();
          await call("forget_recent", { path: r.path });
          await openBook(undefined);
        },
      }),
    ),
  );
}

export async function openBook(path: string | undefined) {
  try {
    const p = await call<string | null>("open_book", { path: path ?? null });
    if (p) await hooks.onOpened();
  } catch (e) {
    toast((e as Error).message, { error: true });
  }
}

/** The starting designs (design.rs presets): key, name, what sets it apart.
 *  The page size is chosen apart, so only the look of the text is told here. */
const KINDS: [string, string, string][] = [
  ["iyun", "ספר עיון", "טור אחד, הערות בתחתית העמוד"],
  ["shut", "שו״ת", "כותרות לימין, אות פתיחה גדולה"],
  ["perush", "פירוש", "שני טורים, גופן קטן"],
  ["kuntres", "קונטרס", "צפוף, גופן קטן, פרקים ברצף"],
];
/** The ready-made page sizes, as in the design panel: key, name, mm. */
const SIZES: [string, string, number, number][] = [
  ["17x24", "17×24", 170, 240],
  ["15x21", "15×21", 150, 210],
  ["12x17", "12×17", 120, 170],
  ["a5", "A5", 148, 210],
  ["b5", "B5", 176, 250],
  ["a4", "A4", 210, 297],
];
/** A page outline drawn to scale (A4 is the tallest), for the size tiles. */
const sizeVis = (w: number, hh: number, own = false) =>
  h("span", { class: "st-vis" + (own ? " own" : ""), "aria-hidden": "true", style: { width: `${Math.max(14, (w / 297) * 46)}px`, height: `${Math.max(18, (hh / 297) * 46)}px` } });

export function newBookWizard(wordFirst = false, dropped: string[] = []) {
  const m = modal("ספר חדש", { width: 960 });
  m.el.classList.add("wiz-modal");
  const st = {
    title: "",
    author: "",
    kind: "iyun",
    size: "17x24",
    w: 170,
    h: 240,
    source: (wordFirst || dropped.length ? "word" : "paste") as "word" | "paste",
    text: "",
    /** The Word files, in the order they go into the book. */
    files: [] as string[],
    map: [] as string[],
    preview: null as DocxPreview | null,
    heads: [] as ImpHead[],
  };
  const title = h("input", { class: "field", placeholder: "שם הספר", "aria-label": "שם הספר" }) as HTMLInputElement;
  const author = h("input", { class: "field", placeholder: "שם המחבר", "aria-label": "שם המחבר" }) as HTMLInputElement;
  const kindBox = h("div", { class: "kind-opts", role: "group", "aria-label": "סגנון העימוד" });
  const sizeBox = h("div", { class: "size-tiles", role: "group", "aria-label": "גודל העמוד" });
  const custom = h("div", { class: "custom-size", hidden: true });
  const wIn = h("input", { class: "field num", type: "number", value: "170", min: "60", "aria-label": "רוחב במ״מ" }) as HTMLInputElement;
  const hIn = h("input", { class: "field num", type: "number", value: "240", min: "60", "aria-label": "גובה במ״מ" }) as HTMLInputElement;
  custom.append(
    h("label", { class: "row tight" }, h("span", { class: "muted", text: "רוחב" }), wIn),
    h("span", { class: "muted", text: "×" }),
    h("label", { class: "row tight" }, h("span", { class: "muted", text: "גובה" }), hIn),
    h("span", { class: "muted", text: "מ״מ" }),
  );
  const srcBox = h("div", { class: "src-opts", role: "group", "aria-label": "מקור הטקסט" });
  const srcBody = h("div", { class: "src-body" });
  const prev = h("div", { class: "wiz-preview" });
  const capSize = h("span", { class: "strong", dir: "ltr" });
  const capKind = h("span", { class: "muted" });
  const create = h("button", { class: "pill primary big-pill", text: "צור ספר" });
  const empty = h("button", { class: "pill big-pill", text: "ספר ריק", title: "ספר בלי טקסט: מה שהודבק או הקבצים שנבחרו לא ייכנסו" });

  let previewTimer: number | undefined;
  const refreshPreview = () => {
    clearTimeout(previewTimer);
    previewTimer = window.setTimeout(async () => {
      try {
        const pages = await call<[number, number, string][]>("wizard_preview", { inp: payload(false) });
        prev.replaceChildren(
          ...pages.map(([w, hh, svg]) => {
            const box = h("div", { class: "wp-page", style: { aspectRatio: `${w} / ${hh}` } });
            box.innerHTML = uniqueSvg(svg);
            return box;
          }),
        );
      } catch {
        /* the preview is a convenience */
      }
    }, 250);
  };

  const curMm = (): [number, number] => {
    const f = SIZES.find(([k]) => k === st.size);
    return f ? [f[2], f[3]] : [Number(wIn.value) || 170, Number(hIn.value) || 240];
  };
  const drawCaption = () => {
    const [w, hh] = curMm();
    capSize.textContent = `${Math.round(w) / 10}×${Math.round(hh) / 10}`;
    capKind.textContent = KINDS.find(([k]) => k === st.kind)?.[1] ?? "";
  };
  const srcOpt = (k: "word" | "paste", name: string, sub: string) =>
    h("button", { class: "src-opt" + (st.source === k ? " on" : ""), "aria-pressed": String(st.source === k), onclick: () => { if (st.source !== k) { st.source = k; drawChips(); } } },
      h("span", { class: "src-radio", "aria-hidden": "true" }),
      h("span", { class: "src-txt" }, h("span", { class: "strong", text: name }), h("span", { class: "muted small", text: sub })),
    );
  const drawChips = () => {
    kindBox.replaceChildren(
      ...KINDS.map(([k, n, sub]) =>
        h("button", { class: "src-opt kind-opt" + (st.kind === k ? " on" : ""), "aria-pressed": String(st.kind === k), onclick: () => { st.kind = k; drawChips(); refreshPreview(); } },
          h("span", { class: "src-txt" }, h("span", { class: "strong", text: n }), h("span", { class: "muted small", text: sub })),
        ),
      ),
    );
    const tile = (k: string, n: string, vis: HTMLElement, tipText: string) =>
      h("button", { class: "size-tile" + (st.size === k ? " on" : ""), "aria-pressed": String(st.size === k), title: tipText, onclick: () => { st.size = k; drawChips(); refreshPreview(); if (k === "custom") wIn.focus(); } },
        h("span", { class: "st-box" }, vis),
        h("span", { class: "st-name", dir: k === "custom" ? "rtl" : "ltr", text: n }),
      );
    sizeBox.replaceChildren(
      ...SIZES.map(([k, n, w, hh]) => tile(k, n, sizeVis(w, hh), `${w}×${hh} מ״מ`)),
      tile("custom", "מותאם", sizeVis(Number(wIn.value) || 170, Number(hIn.value) || 240, true), "גודל אחר, במ״מ"),
    );
    custom.hidden = st.size !== "custom";
    srcBox.replaceChildren(
      srcOpt("word", "קובץ Word", "קובץ אחד או כמה, עם ההערות והכותרות"),
      srcOpt("paste", "הדבקה והקלדה", "הדבק טקסט, או התחל מדף ריק"),
    );
    drawCaption();
    drawSource();
  };

  const drawSource = () => {
    srcBody.replaceChildren();
    if (st.source === "paste") {
      const ta = h("textarea", { class: "field area src-area", placeholder: "הדבק כאן את הטקסט, או השאר ריק", "aria-label": "הטקסט של הספר", value: st.text }) as HTMLTextAreaElement;
      ta.addEventListener("input", () => { st.text = ta.value; refreshPreview(); });
      // A table pasted in keeps its rows, each as one line (see `pastedText`).
      ta.addEventListener("paste", (e) => {
        const t = pastedText(e);
        if (t === (e.clipboardData?.getData("text/plain") ?? "")) return;
        e.preventDefault();
        ta.setRangeText(t, ta.selectionStart, ta.selectionEnd, "end");
        ta.dispatchEvent(new Event("input"));
      });
      srcBody.append(ta);
      return;
    }
    if (!st.files.length) {
      srcBody.append(
        h("div", { class: "drop-zone" },
          h("button", { class: "pill primary", text: "בחר קבצי Word…", onclick: pickWord }),
          h("span", { class: "muted small", text: "אפשר לבחור כמה קבצים יחד, או לגרור אותם לחלון" }),
        ),
      );
      return;
    }
    srcBody.append(
      h(
        "div",
        { class: "row between files-head" },
        h("span", { class: "muted small", text: st.files.length > 1 ? `${st.files.length} קבצים, לפי הסדר הזה` : "אפשר להוסיף עוד קבצים, והם ייכנסו לפי הסדר" }),
        h("button", { class: "pill small", text: "הוסף עוד קבצים…", onclick: pickWord }),
      ),
    );
    if (st.files.length) srcBody.append(filesList());
    if (st.preview) {
      const p = st.preview;
      const tbl = h("div", { class: "map wiz-box" });
      tbl.append(h("div", { class: "muted small", text: `${p.words.toLocaleString("he-IL")} מילים, ${p.chapters.length} קטעים. לכל קטע בחר לאיזה חלק בספר ישויך:` }));
      p.chapters.forEach((c, i) => {
        const sel = h("select", { class: "field sel", "aria-label": `חלק עבור ${c.title}` }) as HTMLSelectElement;
        for (const k of ["body", "preface", "approvals", "dedication", "appendix", "index"]) sel.append(h("option", { value: k, text: kindNames[k], selected: st.map[i] === k }));
        sel.addEventListener("change", () => (st.map[i] = sel.value));
        tbl.append(
          h("div", { class: "map-row" }, h("span", { class: "ellipsis", text: c.title }), h("span", { class: "muted small", text: `${c.words} מילים` }), sel),
        );
      });
      const rep = h("div", { class: "report" });
      for (const r of p.report) rep.append(h("div", { class: "rep " + r.kind }, h("span", { class: "dot" }), r.text));
      srcBody.append(...(autoHeads().length ? [autoBar()] : []), ...(p.heads.some((x) => !x.auto) ? [headsTable()] : []), tbl, h("div", { class: "wiz-box" }, h("div", { class: "strong small", text: "מה נשמר" }), rep));
    }
  };

  // The Word file's own heading styles ("כותרת חבורה", "שם הכותב"): each keeps
  // its name; here the user picks its level, whether it opens a chapter, and
  // whether it goes into the table of contents.
  const headsTable = () => {
    const box = h("div", { class: "map heads-map wiz-box" });
    box.append(h("div", { class: "muted small", text: "סגנונות כותרת מהקובץ. כל סגנון נשמר בשמו, ואפשר לעצב אותו בנפרד בשלב ״סגנונות״:" }));
    st.heads.filter((x) => !x.auto).forEach((hd) => {
      const lvl = h("select", { class: "field sel", "aria-label": `רמה עבור ${hd.name}` }) as HTMLSelectElement;
      for (const n of [1, 2, 3, 4]) lvl.append(h("option", { value: String(n), text: `רמה ${n}`, selected: hd.level === n }));
      lvl.addEventListener("change", () => {
        hd.level = Number(lvl.value);
        if (hd.level !== 1) hd.chapter = false;
        void reloadPreview();
      });
      const check = (label: string, v: boolean, set: (v: boolean) => void, disabled = false) => {
        const c = h("input", { type: "checkbox", checked: v, disabled }) as HTMLInputElement;
        c.addEventListener("change", () => { set(c.checked); void reloadPreview(); });
        return h("label", { class: "small row tight" }, c, label);
      };
      box.append(
        h("div", { class: "map-row" },
          h("span", { class: "ellipsis strong", text: hd.name, title: hd.name }),
          h("span", { class: "muted small", text: `${hd.count} פעמים` }),
          lvl,
          check("פותח פרק", hd.chapter, (v) => (hd.chapter = v), hd.level !== 1),
          check("בתוכן העניינים", hd.in_toc, (v) => (hd.in_toc = v)),
        ),
      );
    });
    return box;
  };
  // A file with no heading styles: lines that look like headings (a larger or
  // bold font) were found. They go in as headings unless the user says
  // otherwise, in a screen of its own (a well made file never shows it).
  const autoHeads = () => st.heads.filter((x) => x.auto);
  const lineLevel = (g: ImpHead, l: { level: number | null }) => l.level ?? g.level;
  const autoCount = () => autoHeads().reduce((n, g) => n + (g.lines ?? []).filter((l) => lineLevel(g, l) > 0).length, 0);
  const autoBar = () =>
    h("div", { class: "auto-bar" },
      h("span", { text: `נמצאו ${autoCount()} שורות שנראות ככותרות, והן ייכנסו ככותרות.` }),
      tip("בקובץ אין סגנונות כותרת, ולכן התוכנה זיהתה כותרות לפי גודל הגופן, ההדגשה והאורך הקצר של השורה. הגודל הגדול ביותר נעשה כותרת רמה 1 ופותח פרק, הבא אחריו רמה 2, וכן הלאה. אפשר לבדוק ולתקן כל קבוצה וכל שורה."),
      h("button", { class: "pill", text: "בדוק ותקן…", onclick: openAutoHeads }),
    );
  const levelSelect = (cur: number, label: string, follow: string | null, set: (v: number | null) => void) => {
    const sel = h("select", { class: "field sel", "aria-label": label }) as HTMLSelectElement;
    if (follow !== null) sel.append(h("option", { value: "", text: follow, selected: cur < 0 }));
    for (const n of [1, 2, 3, 4]) sel.append(h("option", { value: String(n), text: `רמה ${n}`, selected: cur === n }));
    sel.append(h("option", { value: "0", text: "לא כותרת", selected: cur === 0 }));
    sel.addEventListener("change", () => set(sel.value === "" ? null : Number(sel.value)));
    return sel;
  };
  const openAutoHeads = () => {
    const am = modal("כותרות שזוהו בקובץ", { width: 640, onClose: () => drawSource() });
    const summary = h("div", { class: "muted small" });
    const list = h("div", { class: "auto-list" });
    const render = () => {
      const top = list.scrollTop;
      const n = st.preview?.chapters.length ?? 0;
      summary.textContent = `${autoCount()} שורות ייכנסו ככותרות. הקובץ יתחלק ל־${n} ${n === 1 ? "פרק" : "פרקים"}.`;
      list.replaceChildren();
      for (const g of autoHeads()) {
        list.append(
          h("div", { class: "auto-group" },
            h("span", { class: "strong ellipsis", text: g.name }),
            h("span", { class: "muted small", text: `${g.count} שורות` }),
            levelSelect(g.level, `רמה עבור ${g.name}`, null, (v) => change(() => (g.level = v ?? 0))),
          ),
        );
        for (const l of g.lines ?? []) {
          const lv = lineLevel(g, l);
          list.append(
            h("div", { class: "auto-line" },
              h("span", { class: `auto-text lv${lv}`, dir: "auto", text: l.text, title: l.text }),
              levelSelect(l.level ?? -1, `רמה עבור ${l.text}`, "כמו הקבוצה", (v) => change(() => (l.level = v))),
            ),
          );
        }
      }
      list.scrollTop = top;
    };
    // Every answer reads the file again, so the split into parts follows it.
    const change = async (set: () => void) => {
      set();
      await reloadPreview();
      render();
    };
    am.body.append(
      summary,
      list,
      h("div", { class: "row end" }, h("button", { class: "pill primary", text: "סיום", onclick: () => am.close() })),
    );
    render();
  };

  // A choice above can change how the file splits into parts: read it again.
  const reloadPreview = async () => {
    if (!st.files.length) {
      st.preview = null;
      st.heads = [];
      st.map = [];
      drawSource();
      refreshPreview();
      return;
    }
    try {
      const prevKinds = new Map(st.preview?.chapters.map((c, i) => [c.title, st.map[i]]) ?? []);
      st.preview = await call<DocxPreview>("docx_preview", { paths: st.files, heads: st.heads });
      st.heads = st.preview.heads;
      st.map = st.preview.chapters.map((c) => prevKinds.get(c.title) ?? c.kind);
    } catch (e) {
      toast((e as Error).message, { error: true });
    }
    drawSource();
    refreshPreview();
  };

  // The chosen files, in order: each can move up or down or come out.
  const fileName = (p: string) => p.split(/[\\/]/).pop()!;
  const filesList = () => {
    const box = h("ol", { class: "map files-list wiz-box" });
    st.files.forEach((f, i) => {
      const move = (d: number) => {
        const j = i + d;
        [st.files[i], st.files[j]] = [st.files[j], st.files[i]];
        void reloadPreview();
      };
      box.append(
        h("li", { class: "map-row" },
          h("span", { class: "muted small", text: `${i + 1}.` }),
          h("span", { class: "ellipsis", text: fileName(f), title: f }),
          h("button", { class: "icon", title: "הקדם", "aria-label": `הקדם את ${fileName(f)}`, text: "↑", disabled: i === 0, onclick: () => move(-1) }),
          h("button", { class: "icon", title: "אחר", "aria-label": `אחר את ${fileName(f)}`, text: "↓", disabled: i === st.files.length - 1, onclick: () => move(1) }),
          h("button", { class: "icon", title: "הסר מהרשימה", "aria-label": `הסר את ${fileName(f)}`, text: "×", onclick: () => { st.files.splice(i, 1); void reloadPreview(); } }),
        ),
      );
    });
    return box;
  };

  const pickWord = async () => {
    const ps = await call<string[] | null>("pick_files", { title: "בחר קבצי Word (אפשר כמה יחד)", exts: ["docx", "txt"] });
    if (ps?.length) await addFiles(ps);
  };
  const addFiles = async (ps: string[]) => {
    const before = st.files.slice();
    for (const p of ps) if (!st.files.includes(p)) st.files.push(p);
    try {
      const prevKinds = new Map(st.preview?.chapters.map((c, i) => [c.title, st.map[i]]) ?? []);
      st.preview = await call<DocxPreview>("docx_preview", { paths: st.files, heads: st.heads.length ? st.heads : null });
      st.map = st.preview.chapters.map((c) => prevKinds.get(c.title) ?? c.kind);
      st.heads = st.preview.heads;
      if (!title.value) title.value = fileName(st.files[0]).replace(/\.[^.]+$/, "");
      st.title = title.value;
    } catch (e) {
      st.files = before;
      toast((e as Error).message, { error: true });
    }
    drawSource();
    refreshPreview();
  };

  const payload = (real: boolean) => ({
    title: title.value.trim() || "ספר חדש",
    author: author.value.trim(),
    kind: st.kind,
    size: st.size === "custom" ? "custom" : st.size,
    custom_w: Number(wIn.value) || 170,
    custom_h: Number(hIn.value) || 240,
    text: st.source === "paste" && real ? st.text : st.source === "paste" ? st.text || SAMPLE : null,
    docx: null as string | null,
    docx_files: st.source === "word" && st.files.length ? st.files : null,
    docx_map: st.source === "word" && st.files.length ? st.map : null,
    docx_heads: st.source === "word" && st.files.length ? st.heads : null,
    empty: false,
  });

  const go = async (emptyBook: boolean) => {
    if (!title.value.trim()) {
      title.focus();
      title.classList.add("bad");
      return;
    }
    const p = payload(true);
    if (emptyBook) {
      p.text = null;
      p.docx = null;
      p.docx_files = null;
      p.docx_map = null;
      p.docx_heads = null;
    }
    create.disabled = true;
    try {
      const path = await call<string | null>("new_book", { inp: p });
      if (path !== null) {
        m.close();
        await hooks.onOpened();
      }
    } catch (e) {
      toast((e as Error).message, { error: true });
    } finally {
      create.disabled = false;
    }
  };
  create.addEventListener("click", () => go(false));
  empty.addEventListener("click", () => go(true));
  for (const i of [title, author]) i.addEventListener("input", () => { i.classList.remove("bad"); refreshPreview(); });
  // The custom tile's outline follows the numbers as they are typed.
  for (const i of [wIn, hIn]) i.addEventListener("input", () => { drawChips(); refreshPreview(); });

  drawChips();
  const field = (name: string, input: HTMLElement) => h("label", { class: "wiz-field" }, h("span", { class: "lbl", text: name }), input);
  const section = (name: string, ...kids: (HTMLElement | null)[]) => h("section", { class: "wiz-sec" }, h("div", { class: "lbl", text: name }), ...kids);
  m.body.append(
    h(
      "div",
      { class: "wizard" },
      h(
        "div",
        { class: "wiz-form" },
        h("div", { class: "wiz-two" }, field("שם הספר", title), field("שם המחבר", author)),
        h("section", { class: "wiz-sec" },
          h("div", { class: "lbl row tight" }, "סגנון העימוד",
            tip("כל סגנון הוא נקודת התחלה: גופן, גודל אות, מרווחים, טורים וכותרות. התצוגה המקדימה מתעדכנת מיד, ואפשר לשנות כל פרט גם אחר כך בפאנל העיצוב.")),
          kindBox),
        section("גודל העמוד", sizeBox, custom),
        section("מקור הטקסט", srcBox, srcBody),
      ),
      h("aside", { class: "wiz-side", "aria-label": "תצוגה מקדימה" }, prev, h("div", { class: "wiz-cap" }, h("span", {}, capSize, " ס״מ"), capKind)),
    ),
  );
  m.el.append(
    h("div", { class: "wiz-foot" },
      h("span", { class: "muted small grow", text: "את הכול אפשר לשנות גם אחר כך, בפאנל העיצוב." }),
      empty,
      create,
    ),
  );
  if (dropped.length) void addFiles(dropped);
  refreshPreview();
  title.focus();
}

const SAMPLE =
  "זהו טקסט לדוגמה שמראה איך ייראה הספר בעמוד. כאן יופיעו הפסקאות של הספר שלך, בגופן, בגודל ובמרווחים של התבנית שבחרת.\nפסקה שנייה, כדי שיהיה אפשר לראות את המרווח בין פסקאות ואת היישור של השורות.";

export async function confirmClose(): Promise<boolean> {
  return confirmBox("לסגור את הספר ולחזור למסך הפתיחה?", "סגור", "ביטול");
}
