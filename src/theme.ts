import { emit, listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { ITheme } from "@xterm/xterm";

export type Theme = "light" | "dark";

const KEY = "colmeia.theme";
const EVENT = "colmeia-theme";
const system = window.matchMedia("(prefers-color-scheme: light)");
const listeners = new Set<(t: Theme) => void>();

// Sem preferência salva, segue o sistema. Perder a preferência só volta ao
// tema do sistema.
function saved(): Theme | null {
  try {
    const v = localStorage.getItem(KEY);
    return v === "light" || v === "dark" ? v : null;
  } catch {
    return null;
  }
}

/** Tema fixado pelo usuário nesta janela; null segue o sistema. */
let chosen: Theme | null = saved();

export function currentTheme(): Theme {
  return chosen ?? (system.matches ? "light" : "dark");
}

/** Cores do xterm por tema. No escuro, a paleta ANSI padrão do xterm já
 * funciona; no claro, amarelo e branco padrão somem no fundo. */
export function terminalTheme(t: Theme = currentTheme()): ITheme {
  if (t === "dark") {
    return { background: "#1a1a1a", foreground: "#ececec", cursor: "#f5a524", selectionBackground: "#f5a52455" };
  }
  return {
    background: "#ffffff",
    foreground: "#1f1f1f",
    cursor: "#b06f08",
    cursorAccent: "#ffffff",
    selectionBackground: "#d4880640",
    black: "#2a231b",
    red: "#c0392b",
    green: "#2f7d32",
    yellow: "#8a5d00",
    blue: "#1f63a8",
    magenta: "#8e3aa8",
    cyan: "#137a7a",
    white: "#6b5f52",
    brightBlack: "#7d7062",
    brightRed: "#d64a3a",
    brightGreen: "#3b9440",
    brightYellow: "#a06d00",
    brightBlue: "#2f7ac2",
    brightMagenta: "#a34cbd",
    brightCyan: "#1a8f8f",
    brightWhite: "#3d342a",
  };
}

function apply(): void {
  const t = currentTheme();
  document.documentElement.dataset.theme = t;
  // Barra de título nativa acompanha; null devolve ao tema do sistema.
  void getCurrentWindow().setTheme(chosen).catch(() => undefined);
  listeners.forEach((fn) => fn(t));
}

/** Aplica o tema nesta janela e passa a seguir mudanças (sistema e outras janelas). */
export function initTheme(): void {
  apply();
  system.addEventListener("change", apply);
  void listen<Theme>(EVENT, (e) => {
    chosen = e.payload;
    apply();
  });
}

/** Fixa o tema escolhido e avisa as janelas destacadas. */
export function setTheme(t: Theme): void {
  chosen = t;
  try {
    localStorage.setItem(KEY, t);
  } catch {
    /* sem armazenamento: vale só até fechar */
  }
  apply();
  void emit(EVENT, t);
}

export function onThemeChange(fn: (t: Theme) => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}
