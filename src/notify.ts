import { getCurrentWindow, UserAttentionType } from "@tauri-apps/api/window";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import type { PaneView, Status } from "./pane";

/** Agentes que pedem ajuda juntos (vários diálogos de confiança ao
 * restaurar) viram uma notificação só. */
const GROUP_MS = 1200;

/**
 * Avisa fora da janela quando um Claude passa a precisar de você:
 * notificação do sistema e ícone piscando na barra de tarefas (só com a
 * janela sem foco), e o contador no título da janela (sempre).
 */
export class Notifier {
  private readonly last = new Map<number, Status["state"]>();
  private pending: string[] = [];
  private timer = 0;
  // Título que a janela tem ao abrir; `base` é "Colmeia" ou "Colmeia 2"...
  private title = "Colmeia";
  private base = "Colmeia";

  constructor(private readonly onError: (text: string) => void) {}

  /** Janela 2 em diante: o título diz qual é. */
  setWindow(n: number): void {
    this.base = n > 1 ? `Colmeia ${n}` : "Colmeia";
  }

  /** Chamado a cada status novo de um painel. */
  status(view: PaneView): void {
    const prev = this.last.get(view.id);
    this.last.set(view.id, view.status.state);
    if (view.kind !== "claude" || view.status.state !== "needs_you" || prev === "needs_you") return;
    this.pending.push(`${view.name ?? view.title}: ${reasonText(view.status)}`);
    clearTimeout(this.timer);
    this.timer = window.setTimeout(() => void this.flush(), GROUP_MS);
  }

  forget(id: number): void {
    this.last.delete(id);
  }

  /** Título da janela com quantos agentes esperam você. */
  count(needing: number): void {
    const title = needing ? `${this.base} — ${needing} ${needing === 1 ? "precisa" : "precisam"} de você` : this.base;
    if (title === this.title) return;
    this.title = title;
    void getCurrentWindow().setTitle(title).catch(() => undefined);
  }

  private async flush(): Promise<void> {
    const lines = this.pending;
    this.pending = [];
    // Com a janela em foco, a badge e a lista de Agentes já avisam.
    if (lines.length === 0 || document.hasFocus()) return;
    const win = getCurrentWindow();
    void win.requestUserAttention(UserAttentionType.Critical).catch(() => undefined);
    try {
      let granted = await isPermissionGranted();
      if (!granted) granted = (await requestPermission()) === "granted";
      if (!granted) {
        this.onError("Notificações do Colmeia bloqueadas: libere em Configurações do Windows > Sistema > Notificações.");
        return;
      }
      const title = lines.length === 1 ? "Um agente precisa de você" : `${lines.length} agentes precisam de você`;
      sendNotification({ title, body: lines.join("\n") });
    } catch (e) {
      this.onError(`Não foi possível notificar: ${e}`);
    }
  }
}

function reasonText(s: Status): string {
  if (s.state !== "needs_you") return "";
  return s.reason === "trust" ? "confiar na pasta?" : s.reason === "permission" ? "pede permissão" : "espera sua resposta";
}
