// Calligraphic ornaments: swashes and scrolls drawn with a broad-nib pen
// (pen.mjs), in the manner of old printers' flourishes. All drawn here from
// scratch, from curves and numbers.

import { INK, PAPER, circle, deg, diamond, g, leaf, line, mirrorX, n, path, rect, ring, rosette, svg } from "./lib.mjs";
import { bez, endDir, pen, spiral } from "./pen.mjs";
import { recipe } from "./frame.mjs";

/** A small, repeatable random sequence, so every build draws the same. */
function rng(seed) {
  let s = seed >>> 0;
  return () => {
    s = (s * 1664525 + 1013904223) >>> 0;
    return s / 4294967296;
  };
}

/**
 * One arm of a swash, from `p0` going right: a wave `L` long and `h` high,
 * ending in a spiral of radius `r` (dir 1 curls down, -1 up), with an
 * optional smaller scroll branching off, a ball at the end and a hairline
 * going on past the curl.
 */
export function arm(p0, o) {
  const { L, h, r, dir = 1, turns = 1.7, nib = 7, hair = 0.6, ang = 35, branch = 0, ball = true, tail = 0, dy = 0, lift = 0.55 } = o;
  const [x, y] = p0;
  const spine = bez([[x, y], [x + L * 0.25, y - h * lift], [x + L * 0.55, y + h], [x + L, y + dy - h * 0.15 * dir]], 40);
  const sp = spiral(spine[spine.length - 1], endDir(spine), r, { dir, turns, shrink: 0.4 });
  let s = pen([...spine, ...sp], { nib, hair, angle: ang, taper: [0.1, 0.22] });
  const end = sp[sp.length - 1];
  if (ball) s += circle(end[0], end[1], nib * 0.38);
  if (branch) {
    // A smaller scroll off the inside of the wave, turning the other way.
    const k = Math.floor(spine.length * 0.5);
    const b0 = spine[k];
    const u = -Math.sign(h || 1); // the side away from the wave's crest there
    const bs = bez([b0, [b0[0] + L * 0.14, b0[1] + u * Math.abs(h) * 0.15], [b0[0] + L * 0.12 * branch, b0[1] + u * Math.abs(h) * 1.7], [b0[0] - L * 0.06 * branch, b0[1] + u * Math.abs(h) * 1.6]], 30);
    const bsp = spiral(bs[bs.length - 1], endDir(bs), r * 0.5, { dir: u > 0 ? 1 : -1, turns: 1.5, shrink: 0.4 });
    s += pen([...bs, ...bsp], { nib: nib * 0.65, hair, angle: ang, taper: [0.3, 0.25] });
    const e2 = bsp[bsp.length - 1];
    if (ball) s += circle(e2[0], e2[1], nib * 0.3);
  }
  if (tail) {
    const tx = x + L + r * 0.4;
    s += pen(bez([[tx, y + dy], [tx + tail * 0.3, y + dy - 1], [tx + tail * 0.7, y + dy + 1], [tx + tail, y + dy]], 20), { nib: nib * 0.45, hair, angle: ang, taper: [0, 0.6] });
    s += circle(tx + tail + 3, y + dy, nib * 0.3);
  }
  return s;
}

/** An eight-shaped loop (a lemniscate), stroked with the pen. */
export function loop8(cx, cy, a, b, nib = 3.5) {
  const pts = [];
  for (let i = 0; i <= 160; i++) {
    const t = (i / 160) * 2 * Math.PI;
    const d = 1 + Math.sin(t) ** 2;
    pts.push([cx + (a * Math.cos(t)) / d, cy + (b * 2 * Math.sin(t) * Math.cos(t)) / d]);
  }
  return pen(pts, { nib, hair: 0.45, taper: 0, cap: 1 });
}

const W = 600, H = 100, CX = 300, CY = 50;

const centers = {
  diamond: ["מעוין", () => diamond(CX, CY, 7, 9)],
  rose: ["שושנה", () => rosette(CX, CY, 11, 8, { inner: false })],
  eye: ["עין", () => path(`M${CX - 14} ${CY}C${CX - 6} ${CY - 8} ${CX + 6} ${CY - 8} ${CX + 14} ${CY}C${CX + 6} ${CY + 8} ${CX - 6} ${CY + 8} ${CX - 14} ${CY}Z`) + circle(CX, CY, 3, PAPER)],
  loop: ["לולאה", () => loop8(CX, CY, 22, 9)],
  dots: ["נקודות", () => circle(CX, CY, 3.6) + circle(CX - 11, CY, 2.2) + circle(CX + 11, CY, 2.2)],
  ring: ["טבעת", () => ring(CX, CY, 7, 2.4) + circle(CX, CY, 2.2)],
  leafpair: ["עלים", () => leaf([CX, CY], deg(-150), 18, 8) + leaf([CX, CY], deg(-30), 18, 8) + circle(CX, CY + 1, 3)],
};

/** The arm styles, with names. Sizes are for a 600-wide divider. */
const arms = [
  ["סלסול", { L: 150, h: 16, r: 15, dir: 1, branch: 0 }],
  ["סלסול כפול", { L: 160, h: 18, r: 16, dir: 1, branch: 1 }],
  ["סלסול הפוך", { L: 150, h: -16, r: 15, dir: -1, branch: 0 }],
  ["גל ארוך", { L: 210, h: 10, r: 11, dir: 1, branch: 0, tail: 30 }],
  ["סלסול מתולתל", { L: 120, h: 20, r: 20, dir: 1, branch: 1, turns: 1.6 }],
  ["קשת עם זנב", { L: 170, h: 14, r: 12, dir: -1, branch: 0, tail: 50 }],
  ["סלסול קצר", { L: 95, h: 14, r: 14, dir: 1, branch: 1 }],
  ["סלסול רחב", { L: 230, h: 22, r: 18, dir: 1, branch: 1 }],
];

export const calliDividers = (() => {
  const out = [];
  const r = rng(5787);
  const order = ["diamond", "rose", "eye", "loop", "dots", "ring", "leafpair"];
  let i = 0;
  for (const [an, ao] of arms) {
    for (const k of [0, 1, 2]) {
      const cn = order[(i * 3 + k * 2) % order.length];
      if (k === 2 && i % 2) continue; // not every pair: 20 in all
      const [cname, cdraw] = centers[cn];
      const gap = cn === "loop" ? 24 : cn === "eye" ? 16 : cn === "dots" ? 16 : 12;
      const o = { ...ao, nib: 6 + r() * 2.5, ang: 30 + r() * 12 };
      const art = cdraw() + mirrorX(CX, arm([CX + gap, CY], o));
      out.push({ id: `calli-div-${String(out.length + 1).padStart(2, "0")}`, name: `${an} ו${cname}`, svg: svg(W, H, art) });
    }
    i++;
  }
  return out;
})();

// ------------------------------------------------------------ tailpieces

export const calliTails = [
  {
    id: "calli-end-steps",
    name: "שלושה סלסולים מדורגים",
    svg: svg(
      300,
      150,
      [[30, 1], [72, 0.66], [108, 0.36]]
        .map(([y, k]) => mirrorX(150, arm([150 + 6, y], { L: 110 * k, h: 9 * k + 3, r: 9 * k + 3, dir: 1, nib: 3.6, branch: 0, ball: true })) + diamond(150, y, 4 * k + 2, 5 * k + 2.5))
        .join("") + circle(150, 136, 3.4),
    ),
  },
  {
    id: "calli-end-scrolls",
    name: "שני תלתלים",
    svg: svg(260, 120, mirrorX(130, arm([136, 56], { L: 70, h: 20, r: 24, dir: -1, turns: 1.7, nib: 5.5, branch: 0 })) + rosette(130, 56, 12, 8, { inner: false })),
  },
  {
    id: "calli-end-loop",
    name: "לולאה ונקודות",
    svg: svg(240, 90, loop8(120, 45, 70, 26, 5) + circle(120, 45, 4) + circle(30, 45, 3) + circle(210, 45, 3) + circle(16, 45, 2) + circle(224, 45, 2)),
  },
  {
    id: "calli-end-swash",
    name: "קו מסולסל קצר",
    svg: svg(300, 70, mirrorX(150, arm([160, 35], { L: 90, h: 12, r: 10, dir: 1, nib: 4.2, tail: 20 })) + diamond(150, 35, 6, 8)),
  },
  {
    id: "calli-end-crescent-dots",
    name: "קשת מסולסלת",
    svg: svg(260, 110, mirrorX(130, arm([132, 70], { L: 80, h: -26, r: 13, dir: -1, nib: 5, branch: 0, lift: 1.1 })) + circle(130, 70, 5) + circle(130, 88, 3) + circle(130, 101, 2)),
  },
];

// ----------------------------------------------------------------- frames

/** A swash corner for a frame: an arm along the top edge and its mirror
 * along the left edge (across the diagonal), with a curl in the corner. */
function swashCorner(at, o) {
  const one = arm([at, at], o);
  return one + g("matrix(0 1 1 0 0 0)", one) + circle(at, at, (o.nib ?? 4.5) * 1.1);
}

export const calliFrames = [
  {
    id: "frame-calli-corners",
    name: "פינות קליגרפיות",
    use: "הקדשה",
    svg: recipe({
      cornerSize: 240,
      bands: [[40, 1.6]],
      inner: 80,
      corner: swashCorner(40, { L: 170, h: 18, r: 18, dir: 1, nib: 6, branch: 1 }),
      mid: arm([6, 40], { L: 60, h: 8, r: 8, dir: 1, nib: 4 }) + g("matrix(-1 0 0 1 0 0)", arm([6, 40], { L: 60, h: 8, r: 8, dir: 1, nib: 4 })) + diamond(0, 40, 5, 6),
      midW: 170,
    }),
  },
  {
    id: "frame-calli-double",
    name: "קליגרפית כפולה",
    use: "לעילוי נשמת",
    svg: recipe({
      cornerSize: 230,
      bands: [[30, 2.4], [42, 0.9]],
      inner: 90,
      corner: swashCorner(36, { L: 160, h: -16, r: 15, dir: -1, nib: 5.5, branch: 0, tail: 20 }),
      mid: loop8(0, 36, 34, 12, 4) + circle(0, 36, 3),
      midW: 90,
      sideMid: true,
    }),
  },
  {
    id: "frame-rope",
    name: "חבל שזור",
    use: "הקדשה",
    svg: recipe({
      cornerSize: 70,
      bands: [[20, 1.6], [56, 1.6]],
      inner: 76,
      tile: 14,
      edge: path("M0 26C4 26 10 32 14 50C10 50 4 44 0 26Z"),
      corner: rect(18, 18, 40, 40) + rect(22, 22, 32, 32, PAPER) + rosette(38, 38, 13, 8, { inner: false }),
    }),
  },
  {
    id: "frame-lace",
    name: "תחרה",
    use: "הקדשה",
    svg: recipe({
      cornerSize: 70,
      bands: [[16, 1.4], [60, 1.4]],
      inner: 80,
      tile: 28,
      edge: path("M0 18C4 34 24 34 28 18L28 20C24 36 4 36 0 20Z") + circle(14, 30, 2.6) + diamond(0, 44, 3, 5) + circle(14, 46, 1.6),
      corner: ring(38, 38, 14, 2.4) + rosette(38, 38, 10, 6, { inner: false, hole: false }),
    }),
  },
  {
    id: "frame-chain",
    name: "שרשרת אליפסות",
    use: "לעילוי נשמת",
    svg: recipe({
      cornerSize: 64,
      bands: [[14, 1.2], [56, 1.2]],
      inner: 72,
      tile: 26,
      edge: path(`M2 35C2 28 24 28 24 35C24 42 2 42 2 35Z M6 35C6 31.5 20 31.5 20 35C20 38.5 6 38.5 6 35Z`, { evenodd: true }),
      corner: diamond(35, 35, 13) + diamond(35, 35, 7, 7, PAPER) + circle(35, 35, 3),
    }),
  },
  {
    id: "frame-calli-wave",
    name: "גל סלסולים",
    use: "הקדשה",
    svg: recipe({
      cornerSize: 90,
      bands: [[14, 2], [82, 1]],
      inner: 96,
      tile: 60,
      edge: pen([...bez([[0, 48], [15, 30], [30, 30], [38, 44]], 20), ...spiral([38, 44], [0.5, 0.86], 8, { dir: 1, turns: 1, shrink: 0.5 })], { nib: 4, hair: 0.5, taper: [0, 0.3], cap: 0.8 }) +
        pen(bez([[30, 48], [42, 66], [52, 62], [60, 48]], 20), { nib: 4, hair: 0.5, taper: [0.4, 0], cap: 0.8 }),
      corner: swashCorner(24, { L: 54, h: 8, r: 9, dir: 1, nib: 4, ball: true }) + rosette(52, 52, 16, 8, { inner: false }),
    }),
  },
];

export { INK, line, n };
