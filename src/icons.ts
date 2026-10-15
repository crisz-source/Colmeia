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
  send: svg(`<path d="M2.5 8h9"/><path d="M8 4.5 11.5 8 8 11.5"/>`),
  grid: (n: number) => {
    // Pré-visualização do layout n×n.
    const gap = 1.5;
    const cell = (12 - gap * (n - 1)) / n;
    let rects = "";
    for (let r = 0; r < n; r++)
      for (let c = 0; c < n; c++)
        rects += `<rect x="${2 + c * (cell + gap)}" y="${2 + r * (cell + gap)}" width="${cell}" height="${cell}" rx="${n > 2 ? 0.4 : 0.8}" fill="currentColor" stroke="none"/>`;
    return svg(n === 1 ? `<rect x="2.5" y="2.5" width="11" height="11" rx="1.2"/>` : rects);
  },
};
