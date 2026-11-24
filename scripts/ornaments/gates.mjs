// Gates: title-page frames in the manner of the gates of old seforim —
// columns on bases, an arch or a cornice above, a crest at the top. All drawn
// here from scratch, from lines and curves. See `gate` in frame.mjs for how a
// gate is kept and fitted to the page.

import { INK, PAPER, circle, deg, diamond, g, leaf, mirrorX, n, octagram, palmette, path, polygon, pomegranate, rect, ring, rosette, strokePath, swell } from "./lib.mjs";
import { arm } from "./calli.mjs";
import { GH, gate } from "./frame.mjs";

const H = GH;
const SW = 3.2; // outlines
const TW = 1.4; // hairlines

const D = (pts, close = false) => "M" + pts.map(([x, y]) => `${n(x)} ${n(y)}`).join("L") + (close ? "Z" : "");
const ln = (pts, w = SW) => strokePath(D(pts), w);
const box = (x, y, w, h, sw = SW) => strokePath(D([[x, y], [x + w, y], [x + w, y + h], [x, y + h]], true), sw);
/** Both sides: the drawing and its mirror across the page's middle. */
const both = (s) => mirrorX(500, s);

/** Points on an ellipse from angle a0 to a1 (y grows downward). */
function ell(cx, cy, rx, ry, a0, a1, k = 90) {
  const out = [];
  for (let i = 0; i <= k; i++) {
    const a = a0 + ((a1 - a0) * i) / k;
    out.push([cx + rx * Math.cos(a), cy + ry * Math.sin(a)]);
  }
  return out;
}
/** A band between two curves given as point lists of the same length, filled. */
const band = (a, b, fill = INK) => path(D([...a, ...[...b].reverse()], true), { fill });

// --------------------------------------------------------------- columns

/** A fluted shaft from y0 to y1, centered at cx, w wide. */
function fluted(cx, y0, y1, w, k = 4) {
  let s = box(cx - w / 2, y0, w, y1 - y0);
  for (let i = 1; i <= k; i++) {
    const x = cx - w / 2 + (w * i) / (k + 1);
    s += ln([[x, y0 + 10], [x, y1 - 10]], TW * 1.3);
  }
  // Shade on one side, as engraved.
  s += ln([[cx - w / 2 + 3.5, y0 + 4], [cx - w / 2 + 3.5, y1 - 4]], TW);
  return s;
}

/** A twisted (rope) shaft: slanted bands, black and white in turn. */
function twisted(cx, y0, y1, w, pitch = 34) {
  const x0 = cx - w / 2, x1 = cx + w / 2;
  let s = box(x0, y0, w, y1 - y0);
  for (let y = y0 - pitch; y < y1; y += pitch) {
    const a = y, b = y + pitch * 0.55;
    // An S-shaped strip from the left edge down to the right one.
    const top = [[x0, a], [cx - w * 0.2, a + pitch * 0.08], [cx + w * 0.2, a + pitch * 0.42], [x1, a + pitch * 0.6]];
    const bot = top.map(([x, yy]) => [x, yy + (b - a) * 0.6]);
    const clip = (pts) => pts.map(([x, yy]) => [x, Math.min(Math.max(yy, y0), y1)]);
    s += band(clip(top), clip(bot));
  }
  return s;
}

/** Pilaster: a flat shaft with sunk panels, a diamond in each. */
function panelled(cx, y0, y1, w, k = 3) {
  let s = box(cx - w / 2, y0, w, y1 - y0) + box(cx - w / 2 + 9, y0 + 9, w - 18, y1 - y0 - 18, TW);
  const ph = (y1 - y0 - 18) / k;
  for (let i = 0; i < k; i++) {
    const py = y0 + 9 + i * ph;
    if (i) s += ln([[cx - w / 2 + 9, py], [cx + w / 2 - 9, py]], TW);
    s += diamond(cx, py + ph / 2, w * 0.18, ph * 0.16) + ln([[cx, py + 14], [cx, py + ph / 2 - ph * 0.2]], TW) + ln([[cx, py + ph / 2 + ph * 0.2], [cx, py + ph - 14]], TW);
  }
  return s;
}

/** A vine climbing a thin rod: a wave about the rod, leaves at its turns. */
function vine(cx, y0, y1, amp, k) {
  let s = ln([[cx, y0], [cx, y1]], SW * 1.2);
  const seg = (y1 - y0) / (k * 2);
  let d = `M${n(cx)} ${n(y0)}`;
  for (let i = 0; i < k * 2; i++) {
    const ya = y0 + i * seg, yb = ya + seg, sd = i % 2 ? 1 : -1;
    d += `C${n(cx + sd * amp * 1.33)} ${n(ya + seg * 0.36)} ${n(cx + sd * amp * 1.33)} ${n(yb - seg * 0.36)} ${n(cx)} ${n(yb)}`;
    const ym = ya + seg / 2;
    s += leaf([cx + sd * amp, ym], sd > 0 ? deg(-35) : deg(-145), seg * 0.55, seg * 0.22, { bend: 0.15 * sd });
    if (i % 2) s += circle(cx + sd * amp * 0.4, ym + seg * 0.32, 3.2) + circle(cx + sd * amp * 0.6, ym + seg * 0.4, 2.6);
  }
  return s + strokePath(d, SW * 0.9);
}

/** An Ionic capital on a shaft ending at y. */
function capital(cx, y, w) {
  let s = rect(cx - w * 0.62, y - 10, w * 1.24, 10) + rect(cx - w * 0.9, y - 34, w * 1.8, 10);
  s += box(cx - w * 0.62, y - 24, w * 1.24, 14, TW * 1.5);
  // Egg-and-dart on the echinus.
  for (let i = -2; i <= 2; i++) s += circle(cx + (i * w) / 5.5, y - 17, w * 0.045);
  for (const sd of [-1, 1]) {
    const vx = cx + sd * w * 0.78, vy = y - 14;
    s += ring(vx, vy, 13, 3) + ring(vx, vy, 7.5, 2.2) + circle(vx, vy, 2.6);
  }
  return s;
}

/** A Doric-style capital: two slabs and a ring. */
function capitalPlain(cx, y, w) {
  return rect(cx - w * 0.75, y - 30, w * 1.5, 11) + box(cx - w * 0.6, y - 19, w * 1.2, 11, TW * 1.5) + rect(cx - w * 0.52, y - 6, w * 1.04, 6);
}

/** A column's base under a shaft starting at y: torus and plinth. */
function base(cx, y, w) {
  const tw = w * 0.62 + 6;
  const torus = `M${n(cx - tw)} ${n(y + 6)}C${n(cx - tw - 8)} ${n(y + 6)} ${n(cx - tw - 8)} ${n(y + 18)} ${n(cx - tw)} ${n(y + 18)}H${n(cx + tw)}C${n(cx + tw + 8)} ${n(y + 18)} ${n(cx + tw + 8)} ${n(y + 6)} ${n(cx + tw)} ${n(y + 6)}Z`;
  return rect(cx - w * 0.55, y, w * 1.1, 6) + strokePath(torus, SW * 0.9) + rect(cx - w * 0.85, y + 20, w * 1.7, 14);
}

/** A pedestal: a block with a sunk panel. */
function pedestal(cx, y, w, h, inside = "diamond") {
  let s = rect(cx - w / 2 - 6, y, w + 12, 8) + box(cx - w / 2, y + 8, w, h - 16) + rect(cx - w / 2 - 8, y + h - 8, w + 16, 8);
  s += box(cx - w / 2 + 8, y + 16, w - 16, h - 32, TW);
  const my = y + h / 2;
  if (inside === "diamond") s += diamond(cx, my, w * 0.22, (h - 32) * 0.3);
  else if (inside === "rosette") s += rosette(cx, my, Math.min(w, h) * 0.26, 8, { inner: false });
  else s += ring(cx, my, Math.min(w, h) * 0.22, 3) + circle(cx, my, 4);
  return s;
}

// ---------------------------------------------------------------- pieces

/** A row of square teeth under a cornice, from x0 to x1 at y. */
function dentils(x0, x1, y, h = 10, step = 18) {
  let s = "";
  for (let x = x0 + 4; x + step * 0.55 <= x1; x += step) s += rect(x, y, step * 0.55, h);
  return s;
}

/** Beads along a list of points, every k-th. */
function beads(pts, r, k = 4) {
  return pts.filter((_, i) => i % k === 0).map(([x, y]) => circle(x, y, r)).join("");
}

/** A medallion: rings round a rosette. */
function medallion(cx, cy, r, inner = "rosette") {
  let s = circle(cx, cy, r + 2, PAPER) + ring(cx, cy, r, 3.4) + ring(cx, cy, r - 7, 1.4);
  s += inner === "star" ? octagram(cx, cy, r * 0.62, 4) + circle(cx, cy, r * 0.16) : rosette(cx, cy, r * 0.72, 12, { inner: true });
  return s;
}

/** A swelling rule with a dot at each end. */
const rule = (x0, x1, y, t) => swell(x0, x1, y, t) + circle(x0 - 6, y, t * 0.35) + circle(x1 + 6, y, t * 0.35);

// ----------------------------------------------------------------- gates

// 1. Fluted columns, an entablature and a pediment, an arch hung beneath.
function gateTemple() {
  const cx = 82, w = 64, top = 340, foot = 214;
  const col = both(fluted(cx, top, H - foot, w, 4) + ln([[12, top - 30], [12, H - foot + 30]], TW));
  let head = "";
  // Entablature 240..300, cornice and dentils.
  head += rect(14, 288, 972, 10) + box(22, 252, 956, 36, TW * 1.4) + rect(8, 232, 984, 12) + dentils(22, 978, 244, 8, 16);
  // Frieze: small rosettes over the columns, a running wave between.
  head += both(rosette(cx, 270, 13, 8, { inner: false }));
  for (let x = 130; x < 870; x += 40) head += ring(x + 20, 270, 6, 1.8);
  // Pediment.
  head += band([[8, 232], [500, 70], [992, 232]], [[30, 226], [500, 86], [970, 226]]);
  head += ln([[52, 222], [500, 104], [948, 222]], TW * 1.3);
  head += medallion(500, 170, 42);
  head += both(arm([548, 178], { L: 230, h: 14, r: 15, dir: -1, nib: 6, branch: 1, ball: true }));
  head += palmette(500, 66, 46, 5, 120) + both(palmette(20, 228, 34, 5, 110, deg(-60)));
  // Hanging arch under the entablature.
  const outer = ell(500, 410, 372, 112, Math.PI, 2 * Math.PI);
  const inner2 = ell(500, 410, 356, 98, Math.PI, 2 * Math.PI);
  head += band(outer, inner2) + strokePath(D(ell(500, 410, 340, 86, Math.PI * 1.02, Math.PI * 1.98)), TW) + beads(ell(500, 410, 348, 92, Math.PI * 1.04, Math.PI * 1.96, 40), 2.6, 2);
  head += both(capital(cx, top, w) + leaf([150, 318], deg(-30), 46, 16, { bend: 0.2 }) + leaf([160, 336], deg(-60), 30, 11));
  head += diamond(500, 298, 12, 14);
  let footD = both(base(cx, H - foot, w) + pedestal(cx, H - foot + 34, w + 30, 150, "rosette"));
  footD += rect(8, H - 22, 984, 10) + ln([[8, H - 34], [992, H - 34]], TW) + ln([[150, H - 60], [850, H - 60]], TW);
  footD += rule(230, 770, H - 110, 9) + both(arm([516, H - 140], { L: 150, h: 10, r: 11, dir: 1, nib: 4.6, branch: 0 })) + diamond(500, H - 140, 8, 10);
  return gate({ head, col, foot: footD, headH: top, footH: foot, inner: 140, innerTop: 340, innerBottom: 240 });
}

// 2. Rope columns under a round arch, with swashes in the spandrels.
function gateArch() {
  const cx = 80, w = 58, top = 430, foot = 200;
  const col = both(twisted(cx, top, H - foot, w));
  let head = "";
  head += rect(6, 66, 988, 12) + rect(16, 82, 968, 4) + dentils(16, 984, 88, 8, 16);
  head += both(pomegranate(46, 40, 18) + pomegranate(140, 46, 13));
  head += medallion(500, 40, 30, "star");
  head += both(arm([540, 40], { L: 170, h: 10, r: 12, dir: -1, nib: 5, branch: 0, tail: 30 }));
  // The arch: two bands with voussoirs between them.
  const A = (rx, ry) => ell(500, top, rx, ry, Math.PI, 2 * Math.PI, 120);
  const o1 = A(392, 318), o2 = A(380, 306), i1 = A(352, 280), i2 = A(342, 270);
  head += band(o1, o2) + band(i1, i2);
  for (let k = 1; k < 24; k++) {
    const a = Math.PI + (k * Math.PI) / 24;
    head += ln([[500 + 352 * Math.cos(a), top + 280 * Math.sin(a)], [500 + 380 * Math.cos(a), top + 306 * Math.sin(a)]], TW * 1.2);
  }
  // Keystone.
  head += polygon([[478, top - 322], [522, top - 322], [512, top - 268], [488, top - 268]]) + polygon([[484, top - 316], [516, top - 316], [508, top - 274], [492, top - 274]], PAPER) + diamond(500, top - 295, 6, 12);
  // Spandrels.
  head += both(arm([148, 118], { L: 120, h: -14, r: 14, dir: 1, nib: 5.5, branch: 1, ball: true }) + rosette(66, 170, 24, 8, { inner: false }) + ring(66, 170, 32, 2));
  head += both(capitalPlain(cx, top, w) + rect(cx - w * 0.8, top - 40, w * 1.6, 10));
  let footD = both(base(cx, H - foot, w) + pedestal(cx, H - foot + 34, w + 34, 140, "ring"));
  footD += rect(6, H - 22, 988, 10) + rect(6, H - 30, 988, 3);
  for (let x = 160; x < 840; x += 34) footD += polygon([[x, H - 40], [x + 17, H - 54], [x + 34, H - 40]]);
  footD += rule(260, 740, H - 96, 8);
  return gate({ head, col, foot: footD, headH: top, footH: foot, inner: 135, innerTop: 300, innerBottom: 220 });
}

// 3. A palace gate: panelled pilasters, an ogee arch, rosettes, a crest.
function gateHall() {
  const cx = 86, w = 84, top = 400, foot = 220;
  const col = both(panelled(cx, top, H - foot, w, 4));
  let head = "";
  head += rect(6, 36, 988, 14) + rect(18, 52, 964, 5) + dentils(18, 982, 60, 10, 20) + ln([[6, 80], [994, 80]], TW);
  // Ogee arch from the pilasters up to a point.
  const ogee = (dx, w2) => {
    const L = [[140 - dx, top - 30], [140 - dx, top - 160], [300, top - 150 - dx], [420, top - 210 - dx * 0.4], [470, top - 236 - dx * 0.2], [500, top - 268 - dx]];
    return L;
  };
  const curve = (dx) => {
    const [p0, c1, c2, p1, c3, p2] = ogee(dx);
    return `M${n(p0[0])} ${n(p0[1])}C${n(c1[0])} ${n(c1[1])} ${n(c2[0])} ${n(c2[1])} ${n(p1[0])} ${n(p1[1])}S${n(c3[0])} ${n(c3[1])} ${n(p2[0])} ${n(p2[1])}`;
  };
  head += both(strokePath(curve(0), SW * 2.2) + strokePath(curve(18), TW * 1.4) + strokePath(curve(-14), TW));
  head += palmette(500, top - 272, 60, 7, 130) + circle(500, top - 268, 7);
  head += both(medallion(220, 170, 44) + rosette(380, 108, 14, 8, { inner: false }));
  head += both(rect(cx - w * 0.72, top - 22, w * 1.44, 12) + box(cx - w * 0.62, top - 10, w * 1.24, 10, TW * 1.5) + palmette(cx, top - 26, 40, 5, 120));
  let footD = both(rect(cx - w * 0.7, H - foot, w * 1.4, 12) + pedestal(cx, H - foot + 12, w + 26, 170, "rosette"));
  footD += rect(6, H - 24, 988, 12) + ln([[6, H - 34], [994, H - 34]], TW);
  // A plate between the pedestals.
  footD += strokePath(`M${n(300)} ${n(H - 150)}H700C700 ${n(H - 134)} 716 ${n(H - 120)} 730 ${n(H - 120)}C716 ${n(H - 120)} 700 ${n(H - 106)} 700 ${n(H - 90)}H300C300 ${n(H - 106)} 284 ${n(H - 120)} 270 ${n(H - 120)}C284 ${n(H - 120)} 300 ${n(H - 134)} 300 ${n(H - 150)}Z`, SW);
  footD += rule(340, 660, H - 120, 7) + both(circle(256, H - 120, 5));
  return gate({ head, col, foot: footD, headH: top, footH: foot, inner: 150, innerTop: 330, innerBottom: 250 });
}

// 4. A vine gate: vines up the sides, an arch of leaves, pomegranates.
function gateVine() {
  const cx = 70, top = 360, foot = 170;
  const col = both(vine(cx, top, H - foot, 22, 9) + ln([[20, top], [20, H - foot]], TW) + ln([[120, top], [120, H - foot]], TW));
  let head = "";
  const arc = ell(500, top, 430, 290, Math.PI, 2 * Math.PI, 60);
  head += strokePath(D(arc), SW * 1.1) + strokePath(D(ell(500, top, 412, 274, Math.PI, 2 * Math.PI, 60)), TW);
  arc.forEach(([x, y], i) => {
    if (i % 2 || i < 4 || i > 56) return;
    const a = Math.atan2(y - top, x - 500);
    const sd = i % 4 ? 1 : -1;
    head += leaf([x, y], a + sd * deg(35), 30, 11, { bend: 0.12 * sd });
  });
  head += pomegranate(500, top - 312, 24) + both(pomegranate(300, top - 258, 15) + leaf([480, top - 300], deg(200), 46, 14, { bend: -0.2 }));
  head += both(ln([[20, top], [120, top]], SW) + rect(14, top - 16, 112, 10) + pomegranate(70, top - 44, 20) + leaf([50, top - 24], deg(200), 40, 12) + leaf([90, top - 24], deg(-20), 40, 12));
  let footD = both(rect(14, H - foot, 112, 10) + box(20, H - foot + 10, 100, 110) + rosette(70, H - foot + 65, 28, 10, { inner: false }) + rect(10, H - foot + 120, 120, 10));
  footD += rect(10, H - 30, 980, 10);
  const w2 = 170;
  footD += both(arm([510, H - 84], { L: w2, h: 12, r: 13, dir: 1, nib: 5, branch: 1 })) + bud(500, H - 84, 40);
  return gate({ head, col, foot: footD, headH: top, footH: foot, inner: 140, innerTop: 300, innerBottom: 190 });
}

// 5. A grand gate: paired columns, a deep cornice, a crest with scrolls.
function gateGrand() {
  const c1 = 48, c2 = 118, w = 40, top = 330, foot = 230;
  const col = both(fluted(c1, top, H - foot, w, 2) + fluted(c2, top, H - foot, w, 2) + ln([[c1 + w / 2 + 6, top], [c1 + w / 2 + 6, H - foot]], TW));
  let head = "";
  head += rect(4, 180, 992, 14) + rect(12, 196, 976, 5) + dentils(12, 988, 203, 10, 18) + box(18, 220, 964, 56, TW * 1.5) + rect(10, 278, 980, 10);
  for (let x = 60; x <= 940; x += 88) head += rosette(x, 248, 15, 8, { inner: false });
  head += both(ln([[104, 226], [104, 272]], TW) + capital(c1, top, w) + capital(c2, top, w));
  // Crest: a medallion between big scrolls, on the cornice.
  head += medallion(500, 104, 62, "star");
  head += both(arm([566, 140], { L: 260, h: -26, r: 22, dir: -1, nib: 8, branch: 1, lift: 0.9 }) + pomegranate(30, 152, 20) + rosette(250, 88, 12, 8, { inner: false }));
  head += palmette(500, 38, 34, 5, 120);
  // A lambrequin: shallow scallops under the entablature.
  for (let i = 0; i < 9; i++) {
    const x0 = 170 + i * 73.3, x1 = x0 + 73.3, xm = (x0 + x1) / 2;
    head += strokePath(`M${n(x0)} 288C${n(x0)} 312 ${n(x1)} 312 ${n(x1)} 288`, SW * 0.8) + circle(xm, 314, 4);
  }
  let footD = both(base(c1, H - foot, w) + base(c2, H - foot, w) + pedestal(83, H - foot + 34, 128, 160, "rosette"));
  footD += rect(4, H - 30, 992, 12) + rect(4, H - 14, 992, 6);
  footD += medallion(500, H - 110, 34) + both(arm([548, H - 110], { L: 220, h: 14, r: 15, dir: 1, nib: 6, branch: 1 }));
  return gate({ head, col, foot: footD, headH: top, footH: foot, inner: 170, innerTop: 350, innerBottom: 270 });
}

// 6. A calligraphic gate: thick-thin rules and great swashes, no building.
function gateCalli() {
  const top = 230, foot = 200;
  const col = both(rect(40, top, 9, H - foot - top) + rect(60, top, 2.4, H - foot - top) + rect(28, top, 2.4, H - foot - top));
  const end = (y, s) => both(arm([46, y], { L: 60, h: 8 * s, r: 12, dir: s, nib: 5, branch: 0 }) + circle(44, y + s * 10, 6));
  let head = both(arm([520, 120], { L: 330, h: -30, r: 30, dir: -1, nib: 10, branch: 1, lift: 0.8 }) + arm([560, 196], { L: 240, h: 10, r: 14, dir: 1, nib: 5, tail: 40 }));
  head += rosette(500, 120, 26, 10) + diamond(500, 196, 9, 12);
  head += end(top, -1);
  let footD = g(`matrix(1 0 0 -1 0 ${H})`, both(arm([520, 120], { L: 330, h: -30, r: 30, dir: -1, nib: 10, branch: 1, lift: 0.8 })));
  footD += rosette(500, H - 120, 22, 10) + end(H - foot, 1);
  return gate({ head, col, foot: footD, headH: top, footH: foot, inner: 110, innerTop: 260, innerBottom: 230 });
}

/** A tulip-like bud standing up at (cx, cy). */
function bud(cx, cy, len) {
  return leaf([cx, cy], deg(-90), len, len * 0.42, { round: 0.5 }) + leaf([cx, cy], deg(-118), len * 0.8, len * 0.28, { bend: -0.12 }) + leaf([cx, cy], deg(-62), len * 0.8, len * 0.28, { bend: 0.12 });
}

export const gates = [
  { id: "gate-temple", name: "שער עמודים וגמלון", svg: gateTemple() },
  { id: "gate-arch", name: "שער קשת ועמודים שזורים", svg: gateArch() },
  { id: "gate-hall", name: "שער היכל", svg: gateHall() },
  { id: "gate-grand", name: "שער מפואר בעמודים כפולים", svg: gateGrand() },
  { id: "gate-vine", name: "שער גפנים ורימונים", svg: gateVine() },
  { id: "gate-calli", name: "שער קליגרפי", svg: gateCalli() },
];

void INK;
