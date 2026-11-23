// The ornaments, one by one. Every drawing here is original, built from the
// helpers in lib.mjs: geometric shapes, leaves, flowers, vines and scrolls.
// No figures of people or animals, and no symbols of other faiths.

import {
  INK, PAPER, along, bud, circle, circleD, curl, deg, diamond, diamondRing, g, leaf, leafD, line, mirror4, mirrorX,
  octagram, palmette, path, polygon, pomegranate, rect, ring, rosette, star, strokePath, svg, swell, taper, wave,
} from "./lib.mjs";
import { recipe } from "./frame.mjs";

const W = 600, H = 60, CX = 300, CY = 30;
/** A divider: the middle once, the right arm mirrored to the left. */
const divider = (mid, arm, h = H) => svg(W, h, mid + mirrorX(CX, arm));

// ---------------------------------------------------------------- dividers

export const dividers = [
  {
    id: "div-swell-diamond",
    name: "קו מתעבה ומעוין",
    svg: divider(diamondRing(CX, CY, 14, 14, 4) + diamond(CX, CY, 5), swell(322, 590, CY, 5) + circle(318, CY, 2.4)),
  },
  {
    id: "div-vine-leaves",
    name: "גפן ועלים",
    svg: (() => {
      const wv = wave(318, 585, CY, 7, 3, 1.6);
      let arm = wv.d;
      for (const [x, y, s] of wv.peaks) arm += leaf([x, y], s > 0 ? deg(60) : deg(-60), 15, 7, { bend: 0.15 * s, vein: true });
      arm += circle(588, CY, 2.4);
      return divider(rosette(CX, CY, 16, 8), arm);
    })(),
  },
  {
    id: "div-scrolls",
    name: "סלסולים כפולים",
    svg: divider(
      diamond(CX, CY, 7, 11),
      curl(330, CY - 4, 13, { dir: -1, a0: deg(90), turns: 6, w: 1.8 }) +
        curl(330, CY + 4, 13, { dir: 1, a0: deg(-90), turns: 6, w: 1.8 }) +
        taper(348, 560, CY, 3.2) + circle(566, CY, 2.2),
    ),
  },
  {
    id: "div-beads",
    name: "שורת פנינים",
    svg: divider(ring(CX, CY, 9, 3) + circle(CX, CY, 3), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10].map((i) => circle(322 + i * 24, CY, Math.max(1.2, 4.6 - i * 0.33))).join("")),
  },
  {
    id: "div-three-diamonds",
    name: "שלושה מעוינים וקו",
    svg: divider(
      diamond(CX, CY, 9, 12) + diamond(CX - 22, CY, 5, 7) + diamond(CX + 22, CY, 5, 7),
      line(336, CY - 3, 580, CY - 3, 1) + line(336, CY + 3, 580, CY + 3, 1),
    ),
  },
  {
    id: "div-leaf-spray",
    name: "ענף עלים",
    svg: (() => {
      let arm = strokePath(`M314 ${CY}Q440 ${CY - 3} 560 ${CY}`, 1.4);
      for (const { p, a, t } of along([330, CY], [440, CY - 3], [550, CY], 7)) {
        const l = 17 * (1 - t * 0.5);
        arm += leaf(p, a - deg(48), l, l * 0.6, { round: 0.35 }) + leaf(p, a + deg(48), l, l * 0.6, { round: 0.35 });
      }
      arm += leaf([560, CY], 0, 14, 6);
      return divider(bud(CX, CY + 10, 20) + circle(CX, CY + 12, 3), arm);
    })(),
  },
  {
    id: "div-star",
    name: "כוכב שמונה ושני קווים",
    svg: divider(octagram(CX, CY, 15, 3.4) + circle(CX, CY, 3.4), swell(324, 470, CY, 4) + diamond(482, CY, 4) + swell(494, 590, CY, 2.4)),
  },
  {
    id: "div-pomegranates",
    name: "רימונים",
    svg: (() => {
      const arm = leaf([314, CY], 0, 26, 9, { vein: true }) + strokePath(`M340 ${CY}L520 ${CY}`, 1.2) +
        pomegranate(470, CY + 1, 9) + circle(540, CY, 3) + circle(556, CY, 2) + circle(568, CY, 1.4);
      return divider(pomegranate(CX, CY + 2, 12), arm);
    })(),
  },
  {
    id: "div-lattice",
    name: "שרשרת מעוינים",
    svg: divider(diamond(CX, CY, 11, 13), [0, 1, 2, 3, 4, 5, 6, 7, 8].map((i) => diamondRing(326 + i * 30, CY, 12, 9, 2.4)).join("") + diamond(326 + 9 * 30 - 6, CY, 3)),
  },
  {
    id: "div-palmette",
    name: "כפות תמר",
    svg: divider(
      palmette(CX, CY + 12, 26, 7, 150),
      taper(322, 580, CY + 9, 3) + leaf([360, CY + 9], deg(-35), 16, 6) + leaf([420, CY + 9], deg(-30), 14, 5) + leaf([480, CY + 9], deg(-25), 12, 4.5),
      H,
    ),
  },
  {
    id: "div-wave-dots",
    name: "גל ונקודות",
    svg: (() => {
      const wv = wave(314, 590, CY, 8, 4, 1.4);
      return divider(ring(CX, CY, 8, 2.6) + circle(CX, CY, 2.6), wv.d + wv.peaks.map(([x, y, s]) => circle(x, CY - s * 6, 2)).join(""));
    })(),
  },
  {
    id: "div-flower-chain",
    name: "שרשרת פרחים",
    svg: divider(rosette(CX, CY, 15, 6), [0, 1, 2, 3, 4].map((i) => rosette(338 + i * 52, CY, 9 - i * 0.8, 6, { inner: false, hole: false }) + (i < 4 ? line(350 + i * 52 - i * 0.8, CY, 378 + i * 52, CY, 1) : "")).join("")),
  },
  {
    id: "div-hairline",
    name: "קו דק ונקודה",
    svg: divider(circle(CX, CY, 4), line(312, CY, 598, CY, 0.9)),
  },
  {
    id: "div-double-rule-rosette",
    name: "קו כפול ושושנה",
    svg: divider(rosette(CX, CY, 17, 12, { petal: 0.5 }), rect(322, CY - 4, 270, 2) + rect(322, CY + 2.4, 270, 0.9) + diamond(596, CY - 0.6, 3, 4)),
  },
  {
    id: "div-tendrils",
    name: "קנוקנות",
    svg: divider(
      diamond(CX, CY, 6, 6) + leaf([CX, CY - 6], deg(-90), 14, 6) + leaf([CX, CY + 6], deg(90), 14, 6),
      strokePath(`M310 ${CY}C360 ${CY - 18} 400 ${CY + 18} 450 ${CY}C490 ${CY - 14} 530 ${CY + 12} 570 ${CY}`, 1.5) +
        curl(450, CY - 9, 6, { dir: -1, a0: deg(90), turns: 5, w: 1.1 }) + curl(370, CY + 9, 6, { dir: 1, a0: deg(-90), turns: 5, w: 1.1 }) +
        leaf([405, CY + 3], deg(-50), 13, 5) + leaf([510, CY - 3], deg(50), 12, 5) + circle(574, CY, 2.2),
    ),
  },
  {
    id: "div-steps",
    name: "מדרגות מעוינים",
    svg: divider(diamond(CX, CY, 16, 16) + diamond(CX, CY, 9, 9, PAPER) + diamond(CX, CY, 4, 4), [0, 1, 2, 3, 4, 5, 6].map((i) => diamond(332 + i * 20, CY, 6 - i * 0.6, 6 - i * 0.6)).join("") + line(468, CY, 590, CY, 1)),
  },
  {
    id: "div-buds",
    name: "ניצנים",
    svg: divider(bud(CX, CY + 14, 26) + rect(CX - 10, CY + 14, 20, 2.2), [0, 1, 2].map((i) => bud(360 + i * 70, CY + 8, 16 - i * 2.5) + rect(345 + i * 70, CY + 8, 30, 1.4)).join("") + line(316, CY + 8, 580, CY + 8, 0.8)),
  },
  {
    id: "div-arcs",
    name: "קשתות",
    svg: divider(
      ring(CX, CY, 10, 3) + circle(CX, CY, 3.4),
      [0, 1, 2, 3, 4, 5, 6].map((i) => strokePath(`M${318 + i * 38} ${CY + 6}Q${337 + i * 38} ${CY - 12} ${356 + i * 38} ${CY + 6}`, 1.6) + circle(318 + i * 38, CY + 6, 2.2)).join("") + circle(584, CY + 6, 2.2),
    ),
  },
  {
    id: "div-leaf-pair",
    name: "שני עלים גדולים",
    svg: divider(circle(CX, CY, 5) + ring(CX, CY, 10, 2), leaf([314, CY], deg(0), 120, 22, { vein: true, bend: 0.03 }) + taper(440, 590, CY, 2.2)),
  },
  {
    id: "div-knot",
    name: "שושנת טבעות וקווים",
    svg: divider(
      [0, 1, 2, 3, 4, 5].map((i) => ring(CX + 8 * Math.cos(deg(i * 60)), CY + 8 * Math.sin(deg(i * 60)), 9, 2)).join("") + circle(CX, CY, 3),
      rect(326, CY - 1, 254, 2) + rect(326, CY - 6, 180, 0.9) + rect(326, CY + 5, 180, 0.9) + circle(584, CY, 2.6),
    ),
  },
  {
    id: "div-garland",
    name: "זר תלוי",
    svg: (() => {
      let arm = "";
      for (let i = 0; i < 3; i++) {
        const x0 = 318 + i * 90, x1 = x0 + 90;
        arm += strokePath(`M${x0} ${CY - 8}Q${(x0 + x1) / 2} ${CY + 18} ${x1} ${CY - 8}`, 1.4);
        for (const { p, a } of along([x0, CY - 8], [(x0 + x1) / 2, CY + 18], [x1, CY - 8], 5).slice(1, 4)) arm += leaf(p, a + deg(-140), 9, 4) + leaf(p, a + deg(140), 9, 4);
        arm += circle(x1, CY - 8, 2.6);
      }
      return divider(rosette(CX, CY - 4, 14, 8), arm);
    })(),
  },
];

// -------------------------------------------------- end of section (tailpieces)

const tail = (w, h, body) => svg(w, h, body);

export const tails = [
  {
    id: "end-dots-triangle",
    name: "משולש נקודות",
    svg: tail(200, 120, [5, 4, 3, 2, 1].map((k, row) => Array.from({ length: k }, (_, i) => circle(100 + (i - (k - 1) / 2) * 24, 18 + row * 22, 6.4 - row * 0.5)).join("")).join("")),
  },
  {
    id: "end-three-rosettes",
    name: "שלוש שושנים",
    svg: tail(200, 130, rosette(62, 38, 26, 6) + rosette(138, 38, 26, 6) + rosette(100, 98, 26, 6)),
  },
  {
    id: "end-hanging-leaves",
    name: "עלים תלויים",
    svg: tail(
      300,
      170,
      mirrorX(
        150,
        strokePath("M150 20C120 20 80 22 30 18", 1.8) +
          leaf([150, 20], deg(115), 70, 22, { vein: true, bend: 0.06 }) +
          leaf([130, 20], deg(150), 56, 16, { vein: true, bend: 0.08 }) +
          curl(40, 30, 14, { dir: -1, a0: deg(-90), turns: 6, w: 1.6 }),
      ) + leaf([150, 22], deg(90), 120, 26, { vein: true }) + circle(150, 18, 7),
    ),
  },
  {
    id: "end-medallion",
    name: "מדליון",
    svg: tail(160, 160, ring(80, 80, 72, 3) + ring(80, 80, 64, 1.2) + rosette(80, 80, 50, 12, { petal: 0.5 }) + [...Array(24)].map((_, i) => circle(80 + 68 * Math.cos((i * Math.PI) / 12), 80 + 68 * Math.sin((i * Math.PI) / 12), 1.6)).join("")),
  },
  {
    id: "end-octagram",
    name: "כוכב שמונה בעיגול",
    svg: tail(160, 160, ring(80, 80, 74, 2) + octagram(80, 80, 60, 7) + ring(80, 80, 22, 5) + circle(80, 80, 8) + [...Array(8)].map((_, i) => circle(80 + 42 * Math.cos(deg(22.5 + i * 45)), 80 + 42 * Math.sin(deg(22.5 + i * 45)), 4)).join("")),
  },
  {
    id: "end-pomegranate",
    name: "רימון ועלים",
    svg: tail(220, 150, pomegranate(110, 82, 36) + leaf([110, 118], deg(160), 70, 24, { vein: true, bend: -0.08 }) + leaf([110, 118], deg(20), 70, 24, { vein: true, bend: 0.08 }) + strokePath("M110 118L110 140", 3)),
  },
  {
    id: "end-scroll-v",
    name: "סלסולים ועלה",
    svg: tail(
      300,
      110,
      mirrorX(150, strokePath("M150 70C120 70 80 72 64 56", 2.4) + curl(78, 44, 18, { dir: -1, a0: deg(140), turns: 8, w: 2.4 }) + leaf([128, 70], deg(200), 34, 13, { bend: -0.1 })) +
        rosette(150, 66, 20, 8),
    ),
  },
  {
    id: "end-fleuron",
    name: "פרח קטן",
    svg: tail(120, 120, rosette(60, 60, 52, 12, { petal: 0.48 })),
  },
  {
    id: "end-asterism",
    name: "שלושה מעוינים",
    svg: tail(160, 120, diamond(80, 30, 18, 24) + diamond(42, 88, 18, 24) + diamond(118, 88, 18, 24)),
  },
  {
    id: "end-laurel",
    name: "חצי זר עלים",
    svg: (() => {
      let s = "";
      for (const side of [-1, 1]) {
        const pts = along([100, 140], [100 + side * 96, 120], [100 + side * 82, 26], 9);
        s += strokePath(`M100 140Q${100 + side * 96} 120 ${100 + side * 82} 26`, 1.8);
        for (const { p, a, t } of pts.slice(1)) {
          const l = 22 - t * 8;
          s += leaf(p, a + side * deg(-38), l, l * 0.45) + leaf(p, a + side * deg(38), l, l * 0.45);
        }
      }
      return tail(200, 160, s + circle(100, 144, 6));
    })(),
  },
  {
    id: "end-lattice",
    name: "מעוינים במעוין",
    svg: tail(160, 160, [[-1, 0], [1, 0], [0, -1], [0, 1], [0, 0]].map(([i, j]) => diamondRing(80 + i * 30 - j * 0, 80 + j * 30 + i * 0, 22, 22, 4)).join("") + diamond(80, 80, 6)),
  },
  {
    id: "end-tulip",
    name: "צבעוני",
    svg: tail(160, 180, bud(80, 96, 70) + strokePath("M80 96L80 170", 3) + leaf([80, 150], deg(-150), 52, 16, { bend: 0.1 }) + leaf([80, 150], deg(-30), 52, 16, { bend: -0.1 })),
  },
  {
    id: "end-swell-short",
    name: "קו קצר ונקודות",
    svg: tail(240, 40, swell(40, 200, 20, 5) + circle(20, 20, 4) + circle(220, 20, 4) + circle(8, 20, 2.2) + circle(232, 20, 2.2)),
  },
  {
    id: "end-cul-de-lampe",
    name: "מנורת עלים",
    svg: tail(
      260,
      200,
      mirrorX(
        130,
        swell(10, 130, 14, 5) +
          along([20, 20], [60, 130], [130, 186], 6).slice(1, 5).map(({ p, a }, i) => leaf(p, a - deg(40), 30 - i * 4, 12 - i)).join("") +
          strokePath("M20 20Q60 130 130 186", 1.6),
      ) + leaf([130, 30], deg(90), 150, 22, { vein: true }) + circle(130, 190, 5),
    ),
  },
  {
    id: "end-palmette",
    name: "כף תמר",
    svg: tail(200, 140, palmette(100, 120, 96, 7, 120) + rect(60, 124, 80, 3) + circle(100, 132, 5)),
  },
  {
    id: "end-star-ring",
    name: "כוכב ונקודות",
    svg: tail(140, 140, polygon(star(70, 70, 8, 60, 30, deg(-90))) + circle(70, 70, 18, PAPER) + rosette(70, 70, 16, 8, { inner: false })),
  },
];

// ------------------------------------------------------------------ frames
//
// Each recipe: the top-left corner (in 0..C), an edge tile and a middle piece.
// Units: the frame's short side is 1000.

const fr = (o) => recipe(o);

export const frames = [
  {
    id: "frame-double-rule",
    name: "קו כפול",
    use: "הקדשה",
    svg: fr({ cornerSize: 60, bands: [[14, 7], [34, 2]], inner: 60, corner: rect(4, 4, 40, 40) + rect(10, 10, 28, 28, PAPER) + diamond(24, 24, 10) }),
  },
  {
    id: "frame-vine",
    name: "גפן מסביב",
    use: "הקדשה",
    svg: fr({
      cornerSize: 110,
      bands: [[12, 4], [104, 1.6]],
      inner: 122,
      tile: 120,
      edge: (() => {
        const wv = wave(0, 120, 58, 16, 1, 2);
        return wv.d + leaf([30, 42], deg(-120), 26, 11, { vein: true }) + leaf([90, 74], deg(60), 26, 11, { vein: true }) + circle(60, 58, 3);
      })(),
      corner: rosette(58, 58, 36, 8) + ring(58, 58, 44, 2),
      mid: rosette(0, 58, 30, 6) + leaf([-30, 58], deg(180), 30, 11) + leaf([30, 58], 0, 30, 11),
      midW: 110,
      sideMid: true,
    }),
  },
  {
    id: "frame-pearls",
    name: "פנינים",
    use: "הקדשה",
    svg: fr({
      cornerSize: 70,
      bands: [[14, 3], [62, 3]],
      inner: 80,
      tile: 24,
      edge: circle(12, 40.5, 6),
      corner: ring(40.5, 40.5, 16, 4) + circle(40.5, 40.5, 6),
    }),
  },
  {
    id: "frame-leaf-garland",
    name: "שרשרת עלים",
    use: "לעילוי נשמת",
    svg: fr({
      cornerSize: 90,
      bands: [[16, 2], [84, 2]],
      inner: 100,
      tile: 50,
      edge: strokePath("M0 50L50 50", 1.4) + leaf([25, 50], deg(-145), 24, 13, { vein: true }) + leaf([25, 50], deg(-35), 24, 13, { vein: true }) + circle(25, 50, 2.4),
      corner: palmette(50, 50, 34, 5, 90, deg(-135)) + circle(50, 50, 6),
    }),
  },
  {
    id: "frame-meander",
    name: "מפתח יווני",
    use: "הקדשה",
    svg: fr({
      cornerSize: 80,
      bands: [[14, 4], [72, 4]],
      inner: 92,
      tile: 40,
      edge: path("M4 64V30H32V56H14V40H22V48H26V36H10V60H36V24H4Z M0 62H40V64H0Z", {}),
      corner: rect(24, 24, 40, 40) + rect(32, 32, 24, 24, PAPER) + diamond(44, 44, 8),
    }),
  },
  {
    id: "frame-braid",
    name: "צמה",
    use: "הקדשה",
    svg: fr({
      cornerSize: 80,
      bands: [[14, 2], [70, 2]],
      inner: 86,
      tile: 48,
      edge: strokePath("M0 32C12 32 12 56 24 56C36 56 36 32 48 32", 3) + strokePath("M0 56C12 56 12 32 24 32C36 32 36 56 48 56", 3) + circle(12, 44, 2.6) + circle(36, 44, 2.6),
      corner: octagram(44, 44, 24, 4) + circle(44, 44, 5),
    }),
  },
  {
    id: "frame-diamonds",
    name: "מעוינים",
    use: "הקדשה",
    svg: fr({
      cornerSize: 72,
      bands: [[12, 5], [66, 1.6]],
      inner: 82,
      tile: 30,
      edge: diamondRing(15, 41, 13, 15, 3) + circle(0, 41, 2),
      corner: diamond(41, 41, 22) + diamond(41, 41, 14, 14, PAPER) + diamond(41, 41, 7),
    }),
  },
  {
    id: "frame-rose-corners",
    name: "שושנים בפינות",
    use: "לעילוי נשמת",
    svg: fr({
      cornerSize: 160,
      bands: [[30, 1.6], [40, 0.8]],
      inner: 70,
      corner: rosette(70, 70, 40, 12, { petal: 0.5 }) + leaf([110, 70], deg(0), 60, 16, { vein: true, bend: 0.05 }) + leaf([70, 110], deg(90), 60, 16, { vein: true, bend: -0.05 }) + circle(150, 40, 3) + circle(40, 150, 3),
      mid: diamond(0, 35, 12, 14) + diamond(-24, 35, 5) + diamond(24, 35, 5),
      midW: 70,
      sideMid: true,
    }),
  },
  {
    id: "frame-scallops",
    name: "קשתות פנימיות",
    use: "הקדשה",
    svg: fr({
      cornerSize: 70,
      bands: [[14, 4]],
      inner: 72,
      tile: 40,
      edge: strokePath("M0 34Q20 64 40 34", 2) + circle(20, 42, 3) + circle(0, 34, 2.6),
      corner: diamondRing(34, 34, 14, 14, 3) + circle(34, 34, 4),
    }),
  },
  {
    id: "frame-royal",
    name: "מלכותית",
    use: "הקדשה",
    svg: fr({
      cornerSize: 150,
      bands: [[10, 9], [26, 2], [132, 2], [140, 5]],
      inner: 160,
      tile: 64,
      edge: [8, 24, 40, 56].map((x, i) => (i % 2 ? diamond(x, 80, 8, 18) : circle(x, 80, 6))).join("") + rect(0, 54, 64, 1) + rect(0, 106, 64, 1),
      corner: rect(26, 26, 116, 116) + rect(32, 32, 104, 104, PAPER) + octagram(84, 84, 44, 6) + rosette(84, 84, 24, 8),
      mid: rect(-70, 38, 140, 84) + rect(-64, 44, 128, 72, PAPER) + palmette(0, 108, 58, 7, 140) + circle(-48, 80, 5) + circle(48, 80, 5),
      midW: 140,
    }),
  },
  {
    id: "frame-wreath-memorial",
    name: "ענפים שקטים",
    use: "לעילוי נשמת",
    svg: fr({
      cornerSize: 170,
      bands: [[22, 1.2], [30, 1.2]],
      inner: 60,
      corner: (() => {
        let s = strokePath("M40 40Q110 44 160 40", 1.4) + strokePath("M40 40Q44 110 40 160", 1.4);
        for (const { p, a } of along([44, 40], [110, 44], [156, 40], 5).slice(1)) s += leaf(p, a - deg(40), 16, 8) + leaf(p, a + deg(40), 16, 8);
        for (const { p, a } of along([40, 44], [44, 110], [40, 156], 5).slice(1)) s += leaf(p, a - deg(40), 16, 8) + leaf(p, a + deg(40), 16, 8);
        return s + circle(40, 40, 6);
      })(),
      mid: circle(0, 26, 4) + circle(-12, 26, 2) + circle(12, 26, 2),
      midW: 40,
      sideMid: true,
    }),
  },
  {
    id: "frame-simple-corners",
    name: "פינות מסולסלות",
    use: "לעילוי נשמת",
    svg: fr({
      cornerSize: 130,
      bands: [[30, 1.4]],
      inner: 60,
      corner: curl(66, 30, 18, { dir: 1, a0: deg(-90), turns: 6, w: 2 }) + curl(30, 66, 18, { dir: -1, a0: deg(180), turns: 6, w: 2 }) + diamond(30, 30, 10) + taper(84, 126, 30, 3) + g("matrix(0 1 1 0 0 0)", taper(84, 126, 30, 3)),
    }),
  },
  {
    id: "frame-stars",
    name: "כוכבים",
    use: "הקדשה",
    svg: fr({
      cornerSize: 80,
      bands: [[12, 3], [74, 3]],
      inner: 90,
      tile: 40,
      edge: polygon(star(20, 43.5, 8, 14, 7)) + circle(20, 43.5, 3, PAPER) + circle(0, 43.5, 2),
      corner: octagram(43.5, 43.5, 26, 5) + circle(43.5, 43.5, 6),
    }),
  },
  {
    id: "frame-flowers-band",
    name: "פס פרחים",
    use: "הקדשה",
    svg: fr({
      cornerSize: 90,
      bands: [[14, 3], [86, 3]],
      inner: 102,
      tile: 50,
      edge: rosette(25, 50, 18, 6, { inner: false }) + circle(0, 50, 3),
      corner: rect(16, 16, 72, 72) + rect(22, 22, 60, 60, PAPER) + rosette(52, 52, 26, 8),
    }),
  },
];

export { INK, circleD, leafD, mirror4 };
