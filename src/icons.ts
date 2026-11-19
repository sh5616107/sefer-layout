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
