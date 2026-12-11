import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { icons } from "./icons";
import { guardDrops } from "./images";
import { type PaneView, type Status, TerminalPane } from "./pane";
import { statusLabel } from "./status";

/** Janela destacada: um painel só, com botão para devolver ao grid. */
export async function runPopout(id: number): Promise<void> {
  document.body.className = "popout";
  guardDrops();
  document.body.innerHTML = `
    <header class="popout-head">
      <span class="badge" aria-hidden="true"></span>
      <span class="popout-title"></span>
      <span class="popout-state"></span>
      <button type="button" class="btn" id="dock">${icons.dock}<span>Devolver ao grid</span></button>
    </header>
    <div class="popout-body"><div class="term-host"></div></div>`;
  const view = await invoke<PaneView | null>("pane_view", { id });
  if (!view) {
    document.querySelector(".popout-title")!.textContent = `Painel ${id} não existe mais.`;
    return;
  }
  document.querySelector(".popout-title")!.textContent = view.title;
  const paint = (s: Status) => {
    const badge = document.querySelector<HTMLElement>(".badge")!;
    badge.dataset.state = view.kind === "shell" ? (s.state === "exited" ? "exited" : "shell") : s.state;
    document.querySelector(".popout-state")!.textContent = view.kind === "claude" ? statusLabel(s) : "";
  };
  paint(view.status);
  await listen<{ id: number; status: Status }>("pane-status", (e) => {
    if (e.payload.id === id) paint(e.payload.status);
  });
  document.querySelector("#dock")!.addEventListener("click", () => void invoke("dock_pane", { id }));
  const term = await TerminalPane.attach(document.querySelector<HTMLElement>(".term-host")!, id, view.kind, () => undefined);
  term.focus();
}
