import { emit, listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { ITheme } from "@xterm/xterm";

/** Base clara ou escura (o resto do app e o xterm seguem esta). */
export type Theme = "light" | "dark";
/** O que o usuário escolhe: a base pura ou uma pele com identidade própria
 * ("mel" é clara; "noite na colmeia", escura). */
export type Skin = Theme | "mel" | "noite";
const SKINS: Skin[] = ["light", "dark", "mel", "noite"];
const baseOf = (s: Skin): Theme => (s === "mel" ? "light" : s === "noite" ? "dark" : s);

const KEY = "colmeia.theme";
const EVENT = "colmeia-theme";
const system = window.matchMedia("(prefers-color-scheme: light)");
const listeners = new Set<(t: Theme) => void>();

// Sem preferência salva, segue o sistema. Perder a preferência só volta ao
// tema do sistema.
function saved(): Skin | null {
  try {
    const v = localStorage.getItem(KEY) as Skin | null;
    return v && SKINS.includes(v) ? v : null;
  } catch {
    return null;
  }
}

/** Tema fixado pelo usuário nesta janela; null segue o sistema. */
let chosen: Skin | null = saved();

export function currentSkin(): Skin {
  return chosen ?? (system.matches ? "light" : "dark");
}

/** O que está escolhido ("system" = seguir o Windows). */
export function chosenSkin(): Skin | "system" {
  return chosen ?? "system";
}

export function currentTheme(): Theme {
  return baseOf(currentSkin());
}

/** Cores do xterm por tema. No escuro, a paleta ANSI padrão do xterm já
 * funciona; no claro, amarelo e branco padrão somem no fundo. */
export function terminalTheme(t: Theme = currentTheme(), skin: Skin = currentSkin()): ITheme {
  if (skin === "noite") {
    return { background: "#121020", foreground: "#ece8f5", cursor: "#ffb627", selectionBackground: "#ffb62750" };
  }
  if (skin === "mel") {
    return { ...terminalTheme("light", "light"), background: "#fffaf0", cursor: "#b8650a", cursorAccent: "#fffaf0", selectionBackground: "#e8a93e55" };
  }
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
  const skin = currentSkin();
  document.documentElement.dataset.theme = t;
  if (skin === "mel" || skin === "noite") document.documentElement.dataset.skin = skin;
  else delete document.documentElement.dataset.skin;
  // Barra de título nativa acompanha; null devolve ao tema do sistema.
  void getCurrentWindow().setTheme(chosen ? baseOf(chosen) : null).catch(() => undefined);
  listeners.forEach((fn) => fn(t));
}

/** Aplica o tema nesta janela e passa a seguir mudanças (sistema e outras janelas). */
export function initTheme(): void {
  apply();
  system.addEventListener("change", apply);
  void listen<Skin | null>(EVENT, (e) => {
    chosen = e.payload;
    apply();
  });
}

/** Fixa o tema escolhido (null volta a seguir o sistema) e avisa as janelas
 * destacadas. */
export function setTheme(t: Skin | null): void {
  chosen = t;
  try {
    if (t) localStorage.setItem(KEY, t);
    else localStorage.removeItem(KEY);
  } catch {
    /* sem armazenamento: vale só até fechar */
  }
  apply();
  void emit(EVENT, t);
}

/** Botão da barra: troca entre claro e escuro, mantendo a família (mel ↔
 * noite na colmeia). */
export function toggleTheme(): void {
  const s = currentSkin();
  setTheme(s === "mel" ? "noite" : s === "noite" ? "mel" : s === "dark" ? "light" : "dark");
}

export function onThemeChange(fn: (t: Theme) => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}
