/** A small set of line icons drawn on a 20×20 grid, so every icon in the
 * interface has the same weight instead of mixing unicode glyphs. Icons that
 * point in a reading direction are drawn for RTL. */

const P: Record<string, string> = {
  // the parts panel sits on the right in RTL
  "panel-right": '<rect x="3" y="4" width="14" height="12" rx="2"/><path d="M12 4v12"/>',
  "panel-left": '<rect x="3" y="4" width="14" height="12" rx="2"/><path d="M8 4v12"/>',
  menu: '<path d="M4 6h12M4 10h12M4 14h12"/>',
  undo: '<path d="M12 7h-4.5a3.5 3.5 0 0 0 0 7H11"/><path d="M10 4l3 3-3 3"/>',
  redo: '<path d="M8 7h4.5a3.5 3.5 0 0 1 0 7H9"/><path d="M10 4L7 7l3 3"/>',
  next: '<path d="M12 5l-5 5 5 5"/>',
  prev: '<path d="M8 5l5 5-5 5"/>',
  plus: '<path d="M10 5v10M5 10h10"/>',
  minus: '<path d="M5 10h10"/>',
  fit: '<path d="M4 8V5a1 1 0 0 1 1-1h3M12 4h3a1 1 0 0 1 1 1v3M16 12v3a1 1 0 0 1-1 1h-3M8 16H5a1 1 0 0 1-1-1v-3"/>',
  gear: '<path d="M4 6h7M15 6h1M4 14h1M9 14h7"/><circle cx="13" cy="6" r="2"/><circle cx="7" cy="14" r="2"/>',
  grip: '<circle cx="8" cy="6" r=".9"/><circle cx="12" cy="6" r=".9"/><circle cx="8" cy="10" r=".9"/><circle cx="12" cy="10" r=".9"/><circle cx="8" cy="14" r=".9"/><circle cx="12" cy="14" r=".9"/>',
  close: '<path d="M5.5 5.5l9 9M14.5 5.5l-9 9"/>',
  search: '<circle cx="9" cy="9" r="4.5"/><path d="M12.5 12.5L16 16"/>',
  eyeoff: '<path d="M4 4l12 12"/><path d="M8.5 5.3A7 7 0 0 1 17 10a8 8 0 0 1-1.6 2.2M12.3 14.6A7 7 0 0 1 3 10a8 8 0 0 1 2.4-3"/>',
  check: '<path d="M5 10.5l3.2 3L15 6.5"/>',
  lock: '<rect x="5" y="9" width="10" height="7" rx="1.5"/><path d="M7 9V7a3 3 0 0 1 6 0v2"/>',
  chevron: '<path d="M6.5 8.5L10 12l3.5-3.5"/>',
  eraser: '<path d="M9 16h7"/><path d="M4.7 11.3l6.6-6.6a1.4 1.4 0 0 1 2 0l2.6 2.6a1.4 1.4 0 0 1 0 2L10 16H7.4l-2.7-2.7a1.4 1.4 0 0 1 0-2z"/><path d="M8 8l4.6 4.6"/>',
  footnote: '<path d="M3.5 8h7M3.5 11.5h13M3.5 15h13"/><path d="M15 3.5v4.5M13.8 4.6 15 3.5"/>',
  image: '<rect x="3" y="4" width="14" height="12" rx="2"/><circle cx="7.5" cy="8.2" r="1.4"/><path d="M17 13l-4-4-7 7"/>',
  linebreak: '<path d="M4.5 4.5v5a2 2 0 0 0 2 2h9"/><path d="M12.5 8.5l3 3-3 3"/>',
  table: '<rect x="3" y="4" width="14" height="12" rx="1.5"/><path d="M3 8.5h14M3 12.3h14M10 8.5V16"/>',
  divider: '<rect x="4.5" y="3" width="11" height="14" rx="1.5"/><path d="M7.5 9.2h5M8.7 11.8h2.6"/>',
  "doc-in": '<path d="M11 3H6.2a1.5 1.5 0 0 0-1.5 1.5v11A1.5 1.5 0 0 0 6.2 17h7.6a1.5 1.5 0 0 0 1.5-1.5V7.3z"/><path d="M11 3v4.3h4.3"/><path d="M10 9.5v5M7.9 12.4 10 14.5l2.1-2.1"/>',
  numbered: '<path d="M3.5 6h8.5M3.5 10h8.5M3.5 14h8.5"/><path d="M15.6 4v4M14.6 5l1-1"/><path d="M14.6 12.3a1 1 0 0 1 2 .2c0 .8-2 1.6-2 2.5h2.1"/>',
  tighten: '<path d="M4 3.5h12M4 16.5h12"/><path d="M10 6v3.2M8.4 7.7 10 9.3l1.6-1.6M10 14v-3.2M8.4 12.3 10 10.7l1.6 1.6"/>',
  loosen: '<path d="M4 3.5h12M4 16.5h12"/><path d="M10 9V6M8.4 7.5 10 5.9l1.6 1.6M10 11v3M8.4 12.5 10 14.1l1.6-1.6"/>',
  reset: '<path d="M5 10.5a5 5 0 1 0 1.6-4.3"/><path d="M5.3 3.6v3.2h3.2"/>',
  pen: '<path d="M13.3 3.8l2.9 2.9-8.4 8.4-3.6.8.8-3.6z"/><path d="M11.6 5.5l2.9 2.9"/>',
};

export type IconName = keyof typeof P;

export function iconSvg(name: string, size = 18): string {
  const body = P[name] ?? "";
  return `<svg class="ic" width="${size}" height="${size}" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${body}</svg>`;
}

export function icon(name: string, size = 18): HTMLElement {
  const s = document.createElement("span");
  s.className = "ic-wrap";
  s.innerHTML = iconSvg(name, size);
  return s;
}

/** Puts an icon into a static button from index.html. */
export function setIcon(el: HTMLElement | null, name: string, size = 18) {
  if (el) el.innerHTML = iconSvg(name, size);
}
