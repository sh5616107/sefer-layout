// Builds the ornaments library: ornaments/keter-ornaments.json (the file the
// program downloads), one SVG per ornament, and a page to look at them all.
//
//   node scripts/ornaments/build.mjs
//
// Publish it with scripts/ornaments/publish.mjs.

import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { calliDividers, calliFrames, calliTails } from "./calli.mjs";
import { dividers as plainDividers, frames as plainFrames, tails as plainTails } from "./catalog.mjs";

const dividers = [...calliDividers, ...plainDividers];
const tails = [...calliTails, ...plainTails];
const frames = [...calliFrames, ...plainFrames];
import { gates } from "./gates.mjs";
import { halves } from "./halves.mjs";
import { compose } from "./frame.mjs";

const root = join(import.meta.dirname, "..", "..");
const out = join(root, "ornaments");
const meta = JSON.parse(readFileSync(join(out, "pack.json"), "utf8"));

const items = [
  ...dividers.map((d) => ({ ...d, kind: "divider" })),
  ...tails.map((d) => ({ ...d, kind: "end" })),
  ...frames.map((d) => ({ ...d, kind: "frame" })),
  ...gates.map((d) => ({ ...d, kind: "gate" })),
  ...halves.map((d) => ({ ...d, kind: "half" })),
];
const ids = new Set();
for (const it of items) {
  if (ids.has(it.id)) throw new Error(`two ornaments named ${it.id}`);
  ids.add(it.id);
  if (/<(text|image|use|style|defs|clipPath|mask|linearGradient|radialGradient)\b|\b(opacity|style|class)=|[ "]A[\d -]/.test(it.svg)) throw new Error(`${it.id}: outside what the PDF reads`);
}

rmSync(join(out, "svg"), { recursive: true, force: true });
for (const k of ["divider", "end", "frame", "gate", "half"]) mkdirSync(join(out, "svg", k), { recursive: true });
for (const it of items) writeFileSync(join(out, "svg", it.kind, `${it.id}.svg`), it.svg + "\n");

const pack = { format: 1, ...meta, count: items.length, items: items.map(({ id, name, kind, use, svg }) => ({ id, name, kind, ...(use ? { use } : {}), svg })) };
writeFileSync(join(out, "keter-ornaments.json"), JSON.stringify(pack));

const title = { divider: "מתחת לכותרת", end: "סוף חבורה", frame: "מסגרות", gate: "שערים", half: "חצי עיטור לקו ההערות" };
const cell = (it) => {
  const art = it.kind === "frame" || it.kind === "gate" ? compose(it.svg, 700, 1000) : it.svg;
  return `<figure class="${it.kind}"><div>${art}</div><figcaption>${it.name}<br><code>${it.id}</code></figcaption></figure>`;
};
let html = `<!doctype html><html lang="he" dir="rtl"><meta charset="utf-8"><title>${meta.name}</title><style>
body{font:14px "Segoe UI",sans-serif;background:#f6f1e7;color:#2b2118;margin:24px}
h2{color:#8a5a2b;border-bottom:1px solid #e0d6c4;padding-bottom:4px}
section{display:flex;flex-wrap:wrap;gap:14px}
figure{margin:0;background:#fff;border:1px solid #e0d6c4;border-radius:6px;padding:10px;text-align:center}
figure div svg{display:block;margin:auto}
figure.divider div svg{width:var(--dw,300px);height:auto}
figure.end div svg{width:auto;height:var(--eh,90px)}
figure.half div svg{width:auto;height:var(--hh,40px)}
figure.frame div svg,figure.gate div svg{width:var(--fw,175px);height:var(--fh,250px)}
figcaption{font-size:12px;margin-top:6px}code{color:#8a7a68;font-size:10px}
</style><h1>${meta.name} · גרסה ${meta.version} · ${items.length} עיטורים</h1>`;
for (const k of ["divider", "end", "frame", "gate", "half"]) html += `<h2>${title[k]}</h2><section>${items.filter((i) => i.kind === k).map(cell).join("")}</section>`;
writeFileSync(join(out, "preview.html"), html);
console.log(`${items.length} ornaments: ${dividers.length} dividers, ${tails.length} end, ${frames.length} frames, ${gates.length} gates, ${halves.length} halves`);
