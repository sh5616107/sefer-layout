// Frames that fit any page. A frame is kept as a recipe: a corner, a tile
// repeated along the edges, an optional piece at the middle of each edge,
// and plain bands (rules) at set distances from the outer edge. The program
// builds the frame for the page's own size (src-tauri/src/libpack.rs does
// the same as `compose` here, which only draws the previews).
//
// Units: the frame's short side is 1000.
//
// <svg data-keter-frame="1" data-corner="C" data-tile="T" data-mid="M"
//      data-side-mid="1" data-bands="inset:width,inset:width" data-inner="I">
//   <g id="corner">top-left corner, within 0..C on both axes</g>
//   <g id="edge">a piece of the top edge, x 0..T, y 0..C</g>
//   <g id="mid">the top edge's middle, x -M/2..M/2, y 0..C</g>
// </svg>

import { g, n, rect, svg } from "./lib.mjs";

export function recipe({ corner, edge = "", tile = 0, mid = "", midW = 0, sideMid = false, bands = [], inner, cornerSize }) {
  const attrs =
    ` data-keter-frame="1" data-corner="${n(cornerSize)}" data-tile="${n(tile)}" data-mid="${n(midW)}"` +
    ` data-side-mid="${sideMid ? 1 : 0}" data-bands="${bands.map(([i, w]) => `${n(i)}:${n(w)}`).join(",")}" data-inner="${n(inner)}"`;
  return svg(1000, 1000, `<g id="corner">${corner}</g><g id="edge">${edge}</g><g id="mid">${mid}</g>`, attrs);
}

function attr(s, name) {
  const m = new RegExp(`${name}="([^"]*)"`).exec(s.slice(0, s.indexOf(">")));
  return m ? m[1] : "";
}
function group(s, id) {
  const start = s.indexOf(`<g id="${id}">`);
  if (start < 0) return "";
  let i = start + `<g id="${id}">`.length;
  const from = i;
  let depth = 1;
  while (depth > 0) {
    const o = s.indexOf("<g", i), c = s.indexOf("</g>", i);
    if (c < 0) return "";
    if (o >= 0 && o < c) {
      const end = s.indexOf(">", o);
      if (s[end - 1] !== "/") depth++;
      i = end + 1;
    } else {
      depth--;
      if (depth === 0) return s.slice(from, c);
      i = c + 4;
    }
  }
  return "";
}

// A gate (a title page's frame, like the gates of old seforim) is drawn
// whole, for a page 1000 x GH: a head (arch, cornice, crest) and a foot
// (bases, steps) that keep their shape, and the columns between them, which
// are stretched to the page's height. Drawn as it is, the SVG is the gate.
//
// <svg data-keter-gate="1" data-h="GH" data-head="top of the columns"
//      data-foot="height of the foot" data-inner="side" data-inner-top
//      data-inner-bottom>
//   <g id="col">both columns</g><g id="head">…</g><g id="foot">…</g>
// </svg>
export const GH = 1414;

export function gate({ head, col, foot, headH, footH, inner, innerTop, innerBottom }) {
  const attrs =
    ` data-keter-gate="1" data-h="${GH}" data-head="${n(headH)}" data-foot="${n(footH)}"` +
    ` data-inner="${n(inner)}" data-inner-top="${n(innerTop)}" data-inner-bottom="${n(innerBottom)}"`;
  return svg(1000, GH, `<g id="col">${col}</g><g id="head">${head}</g><g id="foot">${foot}</g>`, attrs);
}

function composeGate(src, W, H) {
  const NH = +attr(src, "data-h") || GH;
  const a = +attr(src, "data-head") || 0;
  const f = +attr(src, "data-foot") || 0;
  const sx = W / 1000;
  const sy = (H - f - a) / Math.max(1, NH - f - a);
  return svg(
    W,
    H,
    g(`matrix(${n(sx)} 0 0 ${n(sy)} 0 ${n(a * (1 - sy))})`, group(src, "col")) +
      g(`matrix(${n(sx)} 0 0 1 0 0)`, group(src, "head")) +
      g(`matrix(${n(sx)} 0 0 1 0 ${n(H - NH)})`, group(src, "foot")),
  );
}

/** The frame for a W x H box (in the recipe's units), as an SVG. */
export function compose(src, W, H) {
  if (attr(src, "data-keter-gate") === "1") return composeGate(src, W, H);
  const C = +attr(src, "data-corner") || 0;
  const T = +attr(src, "data-tile") || 0;
  const M = +attr(src, "data-mid") || 0;
  const sideMid = attr(src, "data-side-mid") === "1";
  const bands = attr(src, "data-bands").split(",").filter(Boolean).map((b) => b.split(":").map(Number));
  const corner = group(src, "corner"), edge = group(src, "edge"), mid = group(src, "mid");
  let out = "";
  for (const [i, w] of bands) {
    out += rect(i, i, W - 2 * i, w) + rect(i, H - i - w, W - 2 * i, w) + rect(i, i, w, H - 2 * i) + rect(W - i - w, i, w, H - 2 * i);
  }
  const spans = (len, m) => (m && M ? [[C, len / 2 - M / 2], [len / 2 + M / 2, len - C]] : [[C, len - C]]);
  const tiles = (a, b, place) => {
    const len = b - a;
    if (!T || !edge || len <= 1) return "";
    const k = Math.max(1, Math.round(len / T));
    const sx = len / (k * T);
    let s = "";
    for (let j = 0; j < k; j++) s += place(a + j * T * sx, sx);
    return s;
  };
  for (const [a, b] of spans(W, !!mid)) {
    out += tiles(a, b, (x, sx) => g(`matrix(${n(sx)} 0 0 1 ${n(x)} 0)`, edge) + g(`matrix(${n(sx)} 0 0 -1 ${n(x)} ${n(H)})`, edge));
  }
  for (const [a, b] of spans(H, sideMid && !!mid)) {
    out += tiles(a, b, (y, sy) => g(`matrix(0 ${n(sy)} 1 0 0 ${n(y)})`, edge) + g(`matrix(0 ${n(sy)} -1 0 ${n(W)} ${n(y)})`, edge));
  }
  if (mid) {
    out += g(`matrix(1 0 0 1 ${n(W / 2)} 0)`, mid) + g(`matrix(1 0 0 -1 ${n(W / 2)} ${n(H)})`, mid);
    if (sideMid) out += g(`matrix(0 1 1 0 0 ${n(H / 2)})`, mid) + g(`matrix(0 1 -1 0 ${n(W)} ${n(H / 2)})`, mid);
  }
  out +=
    g("matrix(1 0 0 1 0 0)", corner) +
    g(`matrix(-1 0 0 1 ${n(W)} 0)`, corner) +
    g(`matrix(1 0 0 -1 0 ${n(H)})`, corner) +
    g(`matrix(-1 0 0 -1 ${n(W)} ${n(H)})`, corner);
  return svg(W, H, out);
}
