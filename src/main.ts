import { invoke } from "@tauri-apps/api/core";
import { type Agent, TerminalPane } from "./pane";
import "./styles.css";

const host = document.querySelector<HTMLElement>("#pane-host")!;
const status = document.querySelector<HTMLElement>("#status")!;

let current: TerminalPane | null = null;
const cwdPromise = invoke<string>("default_cwd");

// F0: um painel só. Abrir outro substitui o atual.
async function launch(agent: Agent): Promise<void> {
  await current?.close();
  current = null;
  status.textContent = "";
  try {
    current = await TerminalPane.open(host, agent, await cwdPromise, (info) => {
      status.textContent = info.signal ? `encerrado (${info.signal})` : `encerrado (código ${info.code})`;
    });
  } catch (err) {
    status.textContent = String(err);
  }
}

document.querySelector("#new-shell")!.addEventListener("click", () => void launch("shell"));
document.querySelector("#new-claude")!.addEventListener("click", () => void launch("claude"));

void launch("shell");
