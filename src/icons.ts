// Ícones próprios do Colmeia, em SVG inline (traço herda a cor do texto).
const svg = (body: string, size = 16) =>
  `<svg width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${body}</svg>`;

export const icons = {
  prompt: svg(`<path d="M3 4.5 6.5 8 3 11.5"/><path d="M8.5 11.5H13"/>`),
  hex: svg(`<path d="M8 1.8 13.4 4.9v6.2L8 14.2 2.6 11.1V4.9Z"/>`),
  hexFilled: svg(`<path d="M8 1.8 13.4 4.9v6.2L8 14.2 2.6 11.1V4.9Z" fill="currentColor"/>`),
  plus: svg(`<path d="M8 3.5v9M3.5 8h9"/>`),
  close: svg(`<path d="m4.5 4.5 7 7M11.5 4.5l-7 7"/>`, 14),
  folder: svg(`<path d="M2 4.5c0-.6.4-1 1-1h3l1.5 1.5H13c.6 0 1 .4 1 1V12c0 .6-.4 1-1 1H3c-.6 0-1-.4-1-1Z"/>`),
  clip: svg(`<path d="M10.5 4.5 5.6 9.4a1.4 1.4 0 0 0 2 2l5-5a2.8 2.8 0 0 0-4-4l-5 5a4.2 4.2 0 0 0 6 6l4.4-4.4"/>`),
  file: svg(`<path d="M4 2.5h5L12.5 6v7.5H4Z"/><path d="M9 2.5V6h3.5"/>`, 14),
  chevronRight: svg(`<path d="m6.5 4.5 3.5 3.5-3.5 3.5"/>`, 12),
  chevronDown: svg(`<path d="m4.5 6.5 3.5 3.5 3.5-3.5"/>`, 12),
  chevronUp: svg(`<path d="m4.5 9.5 3.5-3.5 3.5 3.5"/>`, 12),
  refresh: svg(`<path d="M12.5 8a4.5 4.5 0 1 1-1.3-3.2"/><path d="M12.5 2.8v2.4h-2.4"/>`, 14),
  popout: svg(`<path d="M9 2.5h4.5V7"/><path d="M13.5 2.5 8 8"/><path d="M11.5 9.5v3c0 .6-.4 1-1 1h-7c-.6 0-1-.4-1-1v-7c0-.6.4-1 1-1h3"/>`, 13),
  dock: svg(`<rect x="2.5" y="2.5" width="11" height="11" rx="1.2"/><path d="M9.5 6.5 6.5 9.5M6.5 6.5v3h3"/>`),
  plug: svg(`<path d="M6 2.5v3M10 2.5v3"/><path d="M4.5 5.5h7v2a3.5 3.5 0 0 1-7 0Z"/><path d="M8 11v2.5"/>`),
  alert: svg(`<path d="M8 2.2 14 13H2Z"/><path d="M8 6.5v3"/><path d="M8 11.2v.1"/>`),
  info: svg(`<circle cx="8" cy="8" r="5.8"/><path d="M8 7.3v3.7"/><path d="M8 5v.1"/>`),
  sidebarLeft: svg(`<rect x="2" y="3" width="12" height="10" rx="1.2"/><path d="M6 3v10"/>`),
  sidebarRight: svg(`<rect x="2" y="3" width="12" height="10" rx="1.2"/><path d="M10 3v10"/>`),
  chat: svg(`<path d="M3 3.5h10c.6 0 1 .4 1 1v6c0 .6-.4 1-1 1H7l-3 2.5v-2.5H3c-.6 0-1-.4-1-1v-6c0-.6.4-1 1-1Z" fill="currentColor" stroke="none"/>`),
  gear: svg(`<circle cx="8" cy="8" r="2"/><path d="M8 1.8v1.6M8 12.6v1.6M1.8 8h1.6M12.6 8h1.6M3.6 3.6l1.1 1.1M11.3 11.3l1.1 1.1M3.6 12.4l1.1-1.1M11.3 4.7l1.1-1.1"/><circle cx="8" cy="8" r="4.4"/>`),
  caretDown: svg(`<path d="M4.5 6.5h7L8 10.5Z" fill="currentColor" stroke="none"/>`, 14),
  arrowRight: svg(`<path d="M3.5 8h9M8.5 4l4 4-4 4"/>`),
  arrowDown: svg(`<path d="M8 3.5v9M4 8.5l4 4 4-4"/>`),
  image: svg(`<rect x="2" y="3" width="12" height="10" rx="1.4"/><circle cx="5.6" cy="6.4" r="1.1"/><path d="m2.5 11.5 3.3-3 2.4 2.1 2.6-2.8 2.9 3"/>`),
  download: svg(`<path d="M8 2.5v7.5M4.8 7 8 10.2 11.2 7"/><path d="M3 12.8h10"/>`),
  star: svg(`<path d="m8 2.3 1.7 3.6 3.9.5-2.9 2.7.7 3.9L8 11.1 4.6 13l.7-3.9-2.9-2.7 3.9-.5Z"/>`, 14),
  starFill: svg(`<path d="m8 2.3 1.7 3.6 3.9.5-2.9 2.7.7 3.9L8 11.1 4.6 13l.7-3.9-2.9-2.7 3.9-.5Z" fill="currentColor"/>`, 14),
  pencil: svg(`<path d="M10.6 2.9a1.4 1.4 0 0 1 2 2L5.5 12 2.8 12.7l.7-2.7Z"/><path d="m9.6 3.9 2 2"/>`, 14),
  search: svg(`<circle cx="7" cy="7" r="4.2"/><path d="m10.2 10.2 3.3 3.3"/>`, 14),
  coins: svg(`<ellipse cx="6.5" cy="5" rx="4" ry="1.8"/><path d="M2.5 5v3c0 1 1.8 1.8 4 1.8s4-.8 4-1.8V5"/><path d="M5.5 11.4c.6.3 1.6.6 3 .6 2.2 0 4-.8 4-1.8v-3"/><path d="M10.6 7.2c1.1.3 1.9.8 1.9 1.4"/>`),
  clock: svg(`<circle cx="8" cy="8" r="6"/><path d="M8 4.8V8l2.2 1.6"/>`),
  check: svg(`<path d="m3.5 8.5 3 3 6-7"/>`, 14),
  mic: svg(`<rect x="6" y="2" width="4" height="7.5" rx="2"/><path d="M3.8 7.8a4.2 4.2 0 0 0 8.4 0"/><path d="M8 12v2"/>`),
  eyeOff: svg(`<path d="M2.5 8s2-4 5.5-4c1 0 1.9.3 2.7.8M13.5 8s-.8 1.6-2.3 2.8M6.5 11.7c.5.2 1 .3 1.5.3"/><path d="m3 13 10-10"/>`),
  map: svg(`<path d="M8 1.8 13.4 4.9v6.2L8 14.2 2.6 11.1V4.9Z"/><path d="M8 5.2 10.5 6.6v2.8L8 10.8 5.5 9.4V6.6Z"/>`),
  brain: svg(`<path d="M6 3a2 2 0 0 0-2 2 2 2 0 0 0-1 3.6A2 2 0 0 0 5.5 12a1.8 1.8 0 0 0 2.5.6V3.6A1.8 1.8 0 0 0 6 3Z"/><path d="M10 3a2 2 0 0 1 2 2 2 2 0 0 1 1 3.6A2 2 0 0 1 10.5 12 1.8 1.8 0 0 1 8 12.6"/>`),
  bee: svg(`<ellipse cx="8" cy="9.5" rx="3.2" ry="4"/><path d="M5 8.5h6M5.2 11h5.6"/><ellipse cx="5.5" cy="4.6" rx="2.2" ry="1.4"/><ellipse cx="10.5" cy="4.6" rx="2.2" ry="1.4"/>`),
  power: svg(`<path d="M8 2.2v5.3"/><path d="M4.9 4.4a4.8 4.8 0 1 0 6.2 0"/>`),
  stop: svg(`<rect x="4.5" y="4.5" width="7" height="7" rx="1.2" fill="currentColor" stroke="none"/>`),
  sun: svg(`<circle cx="8" cy="8" r="2.8"/><path d="M8 1.8v1.4M8 12.8v1.4M1.8 8h1.4M12.8 8h1.4M3.6 3.6l1 1M11.4 11.4l1 1M3.6 12.4l1-1M11.4 4.6l1-1"/>`),
  moon: svg(`<path d="M13 9.6A5.2 5.2 0 0 1 6.4 3a5.2 5.2 0 1 0 6.6 6.6Z"/>`),
  grid: (rows: number, cols: number) => {
    // Pré-visualização do layout linhas × colunas.
    const gap = 1.5;
    const w = (12 - gap * (cols - 1)) / cols;
    const h = (12 - gap * (rows - 1)) / rows;
    const rx = Math.max(rows, cols) > 2 ? 0.4 : 0.8;
    let rects = "";
    for (let r = 0; r < rows; r++)
      for (let c = 0; c < cols; c++)
        rects += `<rect x="${2 + c * (w + gap)}" y="${2 + r * (h + gap)}" width="${w}" height="${h}" rx="${rx}" fill="currentColor" stroke="none"/>`;
    return svg(rects);
  },
};
