// A broad-nib pen: a line drawn along a path gets thick where it runs across
// the nib and thin where it runs along it, like hand lettering. The result
// is a plain filled outline (straight segments, densely sampled), which the
// PDF draws as it is.

import { n, path } from "./lib.mjs";

const sub = (a, b) => [a[0] - b[0], a[1] - b[1]];
const len = (v) => Math.hypot(v[0], v[1]);

/** Points along a chain of cubic Béziers: [p0, c1, c2, p1, c1, c2, p2, ...]. */
export function bez(pts, per = 28) {
  const out = [];
  for (let i = 0; i + 3 < pts.length; i += 3) {
    const [a, b, c, d] = pts.slice(i, i + 4);
    for (let k = i === 0 ? 0 : 1; k <= per; k++) {
      const t = k / per, u = 1 - t;
      out.push([
        u * u * u * a[0] + 3 * u * u * t * b[0] + 3 * u * t * t * c[0] + t * t * t * d[0],
        u * u * u * a[1] + 3 * u * u * t * b[1] + 3 * u * t * t * c[1] + t * t * t * d[1],
      ]);
    }
  }
  return out;
}

/** The direction a list of points ends in (unit vector). */
export function endDir(pts) {
  const d = sub(pts[pts.length - 1], pts[pts.length - 2]);
  const l = len(d) || 1;
  return [d[0] / l, d[1] / l];
}

/**
 * A spiral that goes on from point `p` in direction `t`, turning to the left
 * (dir -1) or the right (dir 1, clockwise on the page), from radius `r`
 * inward, `turns` whole turns.
 */
export function spiral(p, t, r, { dir = 1, turns = 1.1, shrink = 0.55, steps = 90 } = {}) {
  // Center: to the side the spiral turns to.
  const c = dir > 0 ? [p[0] - t[1] * r, p[1] + t[0] * r] : [p[0] + t[1] * r, p[1] - t[0] * r];
  const a0 = Math.atan2(p[1] - c[1], p[0] - c[0]);
  const out = [];
  const total = steps * turns;
  for (let k = 1; k <= total; k++) {
    const f = k / steps; // turns so far
    const a = a0 + dir * f * 2 * Math.PI;
    const rr = r * Math.pow(shrink, f);
    out.push([c[0] + rr * Math.cos(a), c[1] + rr * Math.sin(a)]);
  }
  return out;
}

/**
 * The pen's outline along `pts`: `nib` wide at most, `hair` at least, the
 * nib held at `angle` degrees; thin at both ends over `taper` of the length
 * (start and end can differ).
 */
export function pen(pts, { nib = 5, hair = 0.5, angle = 35, taper = [0.12, 0.18], cap = 0 } = {}) {
  if (pts.length < 2) return "";
  const pa = (angle * Math.PI) / 180;
  const acc = [0];
  for (let i = 1; i < pts.length; i++) acc.push(acc[i - 1] + len(sub(pts[i], pts[i - 1])));
  const total = acc[acc.length - 1] || 1;
  const [t0, t1] = Array.isArray(taper) ? taper : [taper, taper];
  const smooth = (x) => x * x * (3 - 2 * x);
  const L = [], R = [];
  for (let i = 0; i < pts.length; i++) {
    const a = pts[Math.max(0, i - 1)], b = pts[Math.min(pts.length - 1, i + 1)];
    const d = sub(b, a);
    const l = len(d) || 1;
    const th = Math.atan2(d[1], d[0]);
    const s = acc[i] / total;
    let k = 1;
    if (t0 > 0 && s < t0) k = Math.min(k, smooth(s / t0));
    if (t1 > 0 && s > 1 - t1) k = Math.min(k, smooth((1 - s) / t1));
    const w = (hair + (nib - hair) * Math.abs(Math.sin(th - pa))) * Math.max(k, cap);
    const nx = -d[1] / l, ny = d[0] / l;
    L.push([pts[i][0] + (nx * w) / 2, pts[i][1] + (ny * w) / 2]);
    R.push([pts[i][0] - (nx * w) / 2, pts[i][1] - (ny * w) / 2]);
  }
  const all = [...L, ...R.reverse()];
  // Drop points closer than a tenth of a unit, to keep the files small.
  const keep = [all[0]];
  for (const p of all.slice(1)) if (len(sub(p, keep[keep.length - 1])) > 0.35) keep.push(p);
  return path(`M${keep.map(([x, y]) => `${n(x)} ${n(y)}`).join("L")}Z`);
}
