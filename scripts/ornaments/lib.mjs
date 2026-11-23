// Drawing helpers for the ornaments library. Everything is drawn here from
// scratch, as geometry: no outside picture, font or clip-art is used.
//
// The drawings keep to what the PDF's SVG compiler reads (see the "art" note
// in src-tauri/src/pagetpl.rs): path with M L H V C S Q T Z (no arcs), rect,
// circle, ellipse, line, polygon, polyline, `g` with translate / scale /
// matrix, and solid colors given on each element (nothing is inherited).

export const INK = "#000000";
export const PAPER = "#ffffff";

/** A number, short. */
export const n = (v) => {
  const r = Math.round(v * 100) / 100;
  return Object.is(r, -0) ? "0" : String(r);
};
const pt = ([x, y]) => `${n(x)} ${n(y)}`;

const rot = ([x, y], a, [cx, cy] = [0, 0]) => {
  const c = Math.cos(a), s = Math.sin(a);
  const dx = x - cx, dy = y - cy;
  return [cx + dx * c - dy * s, cy + dx * s + dy * c];
};
const add = (a, b) => [a[0] + b[0], a[1] + b[1]];
const mul = (a, k) => [a[0] * k, a[1] * k];
export const deg = (d) => (d * Math.PI) / 180;

const fillAttrs = (fill, evenodd) => `fill="${fill}"${evenodd ? ' fill-rule="evenodd"' : ""}`;

export function path(d, { fill = INK, evenodd = false } = {}) {
  return `<path d="${d}" ${fillAttrs(fill, evenodd)}/>`;
}
export function strokePath(d, w, color = INK) {
  return `<path d="${d}" fill="none" stroke="${color}" stroke-width="${n(w)}"/>`;
}
export function circle(cx, cy, r, fill = INK) {
  return `<circle cx="${n(cx)}" cy="${n(cy)}" r="${n(r)}" fill="${fill}"/>`;
}
export function rect(x, y, w, h, fill = INK) {
  return `<rect x="${n(x)}" y="${n(y)}" width="${n(Math.max(w, 0.1))}" height="${n(Math.max(h, 0.1))}" fill="${fill}"/>`;
}
export function polygon(pts, fill = INK) {
  return `<polygon points="${pts.map(pt).join(" ")}" fill="${fill}"/>`;
}
export function line(x1, y1, x2, y2, w, color = INK) {
  return `<line x1="${n(x1)}" y1="${n(y1)}" x2="${n(x2)}" y2="${n(y2)}" stroke="${color}" stroke-width="${n(w)}"/>`;
}
export function g(transform, body) {
  return `<g transform="${transform}">${body}</g>`;
}
/** The same drawing, mirrored across the vertical line x = cx. */
export function mirrorX(cx, body) {
  return body + g(`matrix(-1 0 0 1 ${n(2 * cx)} 0)`, body);
}
/** Mirrored across x = cx and y = cy: four copies. */
export function mirror4(cx, cy, body) {
  const two = mirrorX(cx, body);
  return two + g(`matrix(1 0 0 -1 0 ${n(2 * cy)})`, two);
}

/** A circle as path data (four Bézier quarters), for rings with holes. */
export function circleD(cx, cy, r) {
  const k = 0.5523 * r;
  return `M${n(cx + r)} ${n(cy)}C${n(cx + r)} ${n(cy + k)} ${n(cx + k)} ${n(cy + r)} ${n(cx)} ${n(cy + r)}C${n(cx - k)} ${n(cy + r)} ${n(cx - r)} ${n(cy + k)} ${n(cx - r)} ${n(cy)}C${n(cx - r)} ${n(cy - k)} ${n(cx - k)} ${n(cy - r)} ${n(cx)} ${n(cy - r)}C${n(cx + k)} ${n(cy - r)} ${n(cx + r)} ${n(cy - k)} ${n(cx + r)} ${n(cy)}Z`;
}
/** A ring: an outer circle with a round hole. */
export function ring(cx, cy, r, w) {
  return path(circleD(cx, cy, r) + circleD(cx, cy, r - w), { evenodd: true });
}

/** A star (or a polygon when ri = ro) of `k` points. */
export function star(cx, cy, k, ro, ri, a0 = -Math.PI / 2) {
  const pts = [];
  for (let i = 0; i < k * 2; i++) {
    const r = i % 2 ? ri : ro;
    const a = a0 + (i * Math.PI) / k;
    pts.push([cx + r * Math.cos(a), cy + r * Math.sin(a)]);
  }
  return pts;
}
export function diamond(cx, cy, rx, ry = rx, fill = INK) {
  return polygon([[cx, cy - ry], [cx + rx, cy], [cx, cy + ry], [cx - rx, cy]], fill);
}
/** A diamond with a diamond hole. */
export function diamondRing(cx, cy, rx, ry, w) {
  const o = `M${pt([cx, cy - ry])}L${pt([cx + rx, cy])}L${pt([cx, cy + ry])}L${pt([cx - rx, cy])}Z`;
  const k = Math.max(0.05, 1 - w / Math.min(rx, ry));
  const i = `M${pt([cx, cy - ry * k])}L${pt([cx + rx * k, cy])}L${pt([cx, cy + ry * k])}L${pt([cx - rx * k, cy])}Z`;
  return path(o + i, { evenodd: true });
}

/**
 * A leaf (or a petal) from its base `b`, at angle `a`, `len` long and `wid`
 * wide; `bend` curves its tip sideways (a part of its length), `round`
 * fattens the base (0 pointed, 1 round).
 */
export function leafD(b, a, len, wid, { bend = 0, round = 0.25, vein = false } = {}) {
  const dir = [Math.cos(a), Math.sin(a)];
  const nor = [-dir[1], dir[0]];
  const tip = add(add(b, mul(dir, len)), mul(nor, bend * len));
  const at = (t, side) => add(add(b, mul(dir, len * t)), mul(nor, (side * wid) / 2 + bend * len * t * t));
  const c1 = at(round, 1), c2 = at(0.78, 0.9), c3 = at(0.78, -0.9), c4 = at(round, -1);
  let d = `M${pt(b)}C${pt(c1)} ${pt(c2)} ${pt(tip)}C${pt(c3)} ${pt(c4)} ${pt(b)}Z`;
  if (vein) {
    // A thin vein cut out of the middle.
    const v0 = add(b, mul(dir, len * 0.12));
    const v1 = at(0.8, 0);
    const vm = at(0.45, 0);
    const vw = wid * 0.07;
    d += `M${pt(add(v0, mul(nor, vw)))}Q${pt(add(vm, mul(nor, vw)))} ${pt(v1)}Q${pt(add(vm, mul(nor, -vw)))} ${pt(add(v0, mul(nor, -vw)))}Z`;
  }
  return d;
}
export function leaf(b, a, len, wid, o = {}) {
  return path(leafD(b, a, len, wid, o), { evenodd: !!o.vein, fill: o.fill ?? INK });
}

/** A rosette of `k` petals around (cx, cy), with a ring and a dot in the middle. */
export function rosette(cx, cy, r, k, { petal = 0.42, center = 0.28, a0 = -Math.PI / 2, inner = true, hole = true } = {}) {
  let s = "";
  const c = [cx, cy];
  for (let i = 0; i < k; i++) {
    const a = a0 + (i * 2 * Math.PI) / k;
    const base = add(c, [Math.cos(a) * r * center * 0.8, Math.sin(a) * r * center * 0.8]);
    s += path(leafD(base, a, r * (1 - center * 0.8), r * petal * (6 / k) * 1.1, { round: 0.35 }));
    if (inner) {
      const a2 = a + Math.PI / k;
      const base2 = add(c, [Math.cos(a2) * r * center, Math.sin(a2) * r * center]);
      s += path(leafD(base2, a2, r * 0.42, r * petal * (6 / k) * 0.5, { round: 0.4 }));
    }
  }
  s += hole ? ring(cx, cy, r * center, r * center * 0.4) + circle(cx, cy, r * center * 0.32) : circle(cx, cy, r * center);
  return s;
}

/** A coiled scroll: a spiral of `turns` quarter turns from radius r inward,
 * stroked, ending in a dot. `dir` 1 turns clockwise, -1 the other way. */
export function curl(cx, cy, r, { turns = 5, dir = 1, w = 1.6, a0 = 0, shrink = 0.8, dot = true } = {}) {
  let a = a0;
  let rr = r;
  const P = (ang, rad) => [cx + rad * Math.cos(ang), cy + rad * Math.sin(ang)];
  let p = P(a, rr);
  let d = `M${pt(p)}`;
  for (let i = 0; i < turns; i++) {
    const r2 = rr * shrink;
    const a2 = a + (dir * Math.PI) / 2;
    const k = 0.5523;
    const t1 = [-Math.sin(a) * dir, Math.cos(a) * dir];
    const t2 = [-Math.sin(a2) * dir, Math.cos(a2) * dir];
    const p2 = P(a2, r2);
    const c1 = add(p, mul(t1, rr * k));
    const c2 = add(p2, mul(t2, -r2 * k));
    d += `C${pt(c1)} ${pt(c2)} ${pt(p2)}`;
    p = p2;
    a = a2;
    rr = r2;
  }
  return strokePath(d, w) + (dot ? circle(p[0], p[1], w * 1.25) : "");
}

/** A swelling rule: thin at both ends, `t` thick in the middle. */
export function swell(x0, x1, y, t) {
  const m = (x0 + x1) / 2;
  return path(`M${n(x0)} ${n(y)}C${n(m - (m - x0) * 0.4)} ${n(y - t / 2)} ${n(m - (m - x0) * 0.1)} ${n(y - t / 2)} ${n(m)} ${n(y - t / 2)}C${n(m + (x1 - m) * 0.1)} ${n(y - t / 2)} ${n(x1 - (x1 - m) * 0.4)} ${n(y - t / 2)} ${n(x1)} ${n(y)}C${n(x1 - (x1 - m) * 0.4)} ${n(y + t / 2)} ${n(m + (x1 - m) * 0.1)} ${n(y + t / 2)} ${n(m)} ${n(y + t / 2)}C${n(m - (m - x0) * 0.1)} ${n(y + t / 2)} ${n(m - (m - x0) * 0.4)} ${n(y + t / 2)} ${n(x0)} ${n(y)}Z`);
}
/** A rule thick at x0 that tapers to a point at x1. */
export function taper(x0, x1, y, t) {
  const k = (x1 - x0) * 0.35;
  return path(`M${n(x0)} ${n(y - t / 2)}C${n(x0 + k)} ${n(y - t / 2)} ${n(x1 - k)} ${n(y - t * 0.08)} ${n(x1)} ${n(y)}C${n(x1 - k)} ${n(y + t * 0.08)} ${n(x0 + k)} ${n(y + t / 2)} ${n(x0)} ${n(y + t / 2)}Z`);
}

/** A wave from x0 to x1 around y, `amp` high, `waves` whole waves; its points
 * (for leaves along it) and the stroke. */
export function wave(x0, x1, y, amp, waves, w) {
  const seg = (x1 - x0) / (waves * 2);
  let d = `M${n(x0)} ${n(y)}`;
  const peaks = [];
  for (let i = 0; i < waves * 2; i++) {
    const xa = x0 + i * seg, xb = xa + seg;
    const s = i % 2 ? 1 : -1;
    d += `C${n(xa + seg * 0.36)} ${n(y + s * amp * 1.33)} ${n(xb - seg * 0.36)} ${n(y + s * amp * 1.33)} ${n(xb)} ${n(y)}`;
    peaks.push([xa + seg / 2, y + s * amp, s]);
  }
  return { d: strokePath(d, w), peaks };
}

/** A pomegranate: round fruit, a crown of short points at the top. */
export function pomegranate(cx, cy, r, { up = true } = {}) {
  const s = up ? -1 : 1;
  let out = path(circleD(cx, cy, r) + circleD(cx - r * 0.25, cy - s * r * 0.2 * -1, r * 0.22), { evenodd: true });
  // The crown: three points, a band under them.
  const y0 = cy + s * r * 0.88;
  out += polygon([[cx - r * 0.34, y0], [cx - r * 0.38, y0 + s * r * 0.5], [cx - r * 0.16, y0 + s * r * 0.24], [cx, y0 + s * r * 0.58], [cx + r * 0.16, y0 + s * r * 0.24], [cx + r * 0.38, y0 + s * r * 0.5], [cx + r * 0.34, y0]]);
  return out;
}

/** A tulip-like bud of three petals on a short stem, pointing at angle a. */
export function bud(cx, cy, len, a = -Math.PI / 2) {
  const b = [cx, cy];
  let s = path(leafD(b, a, len, len * 0.5, { round: 0.5 }));
  s += path(leafD(b, a - deg(28), len * 0.82, len * 0.32, { bend: -0.12, round: 0.45 }));
  s += path(leafD(b, a + deg(28), len * 0.82, len * 0.32, { bend: 0.12, round: 0.45 }));
  return s;
}

/** A palmette: a fan of leaves from a base, pointing at angle a. */
export function palmette(cx, cy, len, k = 5, spread = 110, a = -Math.PI / 2) {
  let s = "";
  for (let i = 0; i < k; i++) {
    const t = k === 1 ? 0 : i / (k - 1) - 0.5;
    const ang = a + deg(spread) * t;
    const l = len * (1 - Math.abs(t) * 0.55);
    s += path(leafD([cx, cy], ang, l, l * 0.3, { bend: t * 0.18, round: 0.4 }));
  }
  s += circle(cx, cy, len * 0.12);
  return s;
}

/** Points along a quadratic curve, for laying things out. */
export function along(p0, c, p1, k) {
  const out = [];
  for (let i = 0; i < k; i++) {
    const t = k === 1 ? 0.5 : i / (k - 1);
    const x = (1 - t) * (1 - t) * p0[0] + 2 * (1 - t) * t * c[0] + t * t * p1[0];
    const y = (1 - t) * (1 - t) * p0[1] + 2 * (1 - t) * t * c[1] + t * t * p1[1];
    const dx = 2 * (1 - t) * (c[0] - p0[0]) + 2 * t * (p1[0] - c[0]);
    const dy = 2 * (1 - t) * (c[1] - p0[1]) + 2 * t * (p1[1] - c[1]);
    out.push({ p: [x, y], a: Math.atan2(dy, dx), t });
  }
  return out;
}

/** An eight-pointed interlace: two squares turned against each other. */
export function octagram(cx, cy, r, w) {
  const sq = (a0) => {
    const ps = [0, 1, 2, 3].map((i) => [cx + r * Math.cos(a0 + (i * Math.PI) / 2), cy + r * Math.sin(a0 + (i * Math.PI) / 2)]);
    const k = 1 - w / (r * 0.7071);
    const qs = ps.map(([x, y]) => [cx + (x - cx) * k, cy + (y - cy) * k]);
    return `M${ps.map(pt).join("L")}Z M${qs.map(pt).join("L")}Z`;
  };
  return path(sq(-Math.PI / 4), { evenodd: true }) + path(sq(0), { evenodd: true });
}

export function svg(w, h, body, attrs = "") {
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${n(w)} ${n(h)}"${attrs}>${body}</svg>`;
}

export { rot, add, mul };
