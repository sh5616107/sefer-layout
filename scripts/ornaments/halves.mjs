// Half ornaments: a flourish that grows out of one end of a line, for the
// rule above the footnotes. Each is drawn with its head at the right and
// joins the line at the left edge, at mid-height (x = 0, y = middle), thin
// there like the line itself. The program puts it at the line's right end as
// it is drawn, and mirrors it for the left end.

import { INK, circle, deg, diamond, g, leaf, n, rosette, svg } from "./lib.mjs";
import { bez, endDir, pen, spiral } from "./pen.mjs";
import { arm, loop8 } from "./calli.mjs";

const Y = 50; // the line's height inside the drawing, before fitting

/** The drawing's extent, from the numbers in its paths and circles. */
function bounds(body) {
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
  const take = (x, y, r = 0) => {
    x0 = Math.min(x0, x - r); x1 = Math.max(x1, x + r);
    y0 = Math.min(y0, y - r); y1 = Math.max(y1, y + r);
  };
  for (const [, d] of body.matchAll(/ d="([^"]*)"/g)) {
    const nums = d.match(/-?\d+(\.\d+)?/g).map(Number);
    for (let i = 0; i + 1 < nums.length; i += 2) take(nums[i], nums[i + 1]);
  }
  for (const m of body.matchAll(/<circle cx="([^"]+)" cy="([^"]+)" r="([^"]+)"/g)) take(+m[1], +m[2], +m[3]);
  return { x0, y0, x1, y1 };
}

/** The drawing fitted so the join is at the left edge, halfway down. */
function fit(body) {
  const b = bounds(body);
  // One height for all (unless a drawing needs more), so one size fits them all.
  const half = Math.max(Y - b.y0 + 1.5, b.y1 - Y + 1.5, 26);
  const w = b.x1 + 1.5;
  return svg(w, 2 * half, g(`matrix(1 0 0 1 0 ${n(half - Y)})`, body));
}

/** A thin-to-thick stroke along points, the pen held flat. */
const stroke = (pts, nib, taper = [0.5, 0.1]) => pen(pts, { nib, hair: 0.5, angle: 0, taper });

function swash(o) {
  return arm([0, Y], { L: 120, h: 10, r: 14, dir: 1, nib: 5, branch: 0, ...o });
}

function fork() {
  return arm([0, Y], { L: 120, h: 9, r: 13, dir: 1, nib: 5 }) + arm([30, Y], { L: 80, h: -8, r: 10, dir: -1, nib: 3.6 });
}

function leafy() {
  const line = bez([[0, Y], [40, Y], [80, Y - 1], [118, Y]], 30);
  return stroke(line, 3.4) + rosette(132, Y, 13, 8, { inner: false }) + leaf([112, Y - 2], deg(-150), 26, 9, { bend: -0.15 }) + leaf([112, Y + 2], deg(150), 26, 9, { bend: 0.15 }) + leaf([150, Y], 0, 18, 8);
}

function loopEnd() {
  const line = bez([[0, Y], [30, Y], [60, Y + 1], [82, Y]], 24);
  return stroke(line, 2.6, [0.5, 0]) + loop8(112, Y, 32, 10, 3.6) + circle(146, Y, 3.2);
}

function dots() {
  const line = bez([[0, Y], [40, Y], [80, Y], [110, Y]], 30);
  return pen(line, { nib: 4, hair: 0.5, angle: 0, taper: [0.6, 0.05] }) + diamond(120, Y, 5, 6) + circle(132, Y, 3) + circle(141, Y, 2.2) + circle(148, Y, 1.5);
}

function wave() {
  const sp = bez([[0, Y], [30, Y - 10], [50, Y + 12], [80, Y], [100, Y - 10], [110, Y + 4], [128, Y + 2]], 30);
  const curl = spiral(sp[sp.length - 1], endDir(sp), 11, { dir: -1, turns: 1.6, shrink: 0.4 });
  const end = curl[curl.length - 1];
  return pen([...sp, ...curl], { nib: 5, hair: 0.5, angle: 35, taper: [0.15, 0.2] }) + circle(end[0], end[1], 1.9);
}

function leafSpray() {
  const line = bez([[0, Y], [50, Y], [90, Y + 1], [140, Y]], 36);
  let s = stroke(line, 2.6, [0.3, 0.05]);
  for (const [x, k] of [[70, 0.7], [95, 0.85], [120, 1]]) s += leaf([x, Y], deg(-35), 18 * k, 6.5 * k, { bend: 0.12 }) + leaf([x, Y], deg(35), 18 * k, 6.5 * k, { bend: -0.12 });
  return s + leaf([140, Y], 0, 20, 8);
}

export const halves = [
  { id: "half-swash-down", name: "חצי סלסול למטה", svg: fit(swash({})) },
  { id: "half-swash-up", name: "חצי סלסול למעלה", svg: fit(swash({ h: -10, dir: -1 })) },
  { id: "half-swash-branch", name: "חצי סלסול עם ענף", svg: fit(swash({ L: 130, h: 12, r: 15, branch: 1, nib: 5.5 })) },
  { id: "half-swash-big", name: "חצי סלסול גדול", svg: fit(swash({ L: 150, h: 16, r: 22, nib: 7, branch: 1, lift: 0.8 })) },
  { id: "half-swash-short", name: "חצי סלסול קצר", svg: fit(swash({ L: 70, h: 6, r: 10, nib: 4 })) },
  { id: "half-fork", name: "סלסול כפול לשני הכיוונים", svg: fit(fork()) },
  { id: "half-wave", name: "גל וסלסול", svg: fit(wave()) },
  { id: "half-loop", name: "קו ולולאה", svg: fit(loopEnd()) },
  { id: "half-rosette", name: "קו ושושנה עם עלים", svg: fit(leafy()) },
  { id: "half-leaves", name: "ענף עלים", svg: fit(leafSpray()) },
  { id: "half-dots", name: "קו מתעבה ונקודות", svg: fit(dots()) },
];

void INK;
