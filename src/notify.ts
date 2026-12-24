import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow, UserAttentionType } from "@tauri-apps/api/window";
import type { PaneView, Status } from "./pane";
import { prefs } from "./prefs";

/** Agentes que pedem ajuda juntos (vários diálogos de confiança ao
 * restaurar) viram uma notificação só. */
const GROUP_MS = 1200;
/** Destinos guardados de notificações antigas (o clique pode vir depois). */
const MAX_TARGETS = 50;

/** O que fazer quando a notificação é clicada (ir ao agente). */
export type Go = () => void;

/**
 * Avisa fora da janela quando um Claude passa a precisar de você:
 * notificação do sistema e ícone piscando na barra de tarefas (só com a
 * janela sem foco), e o contador no título da janela (sempre).
 */
export class Notifier {
  private readonly last = new Map<number, Status["state"]>();
  private pending: { line: string; go?: Go }[] = [];
  private readonly targets = new Map<string, Go>();
  private seq = 0;
  private timer = 0;
  // Título que a janela tem ao abrir; `base` é "Colmeia" ou "Colmeia 2"...
  private title = "Colmeia";
  private base = "Colmeia";

  constructor(private readonly onError: (text: string) => void) {
    // Clique na notificação: o backend já trouxe a janela; aqui vai ao agente.
    void listen<string>("notification-click", (e) => {
      const go = this.targets.get(e.payload);
      if (go) go();
    });
  }

  /** Janela 2 em diante: o título diz qual é. */
  setWindow(n: number): void {
    this.base = n > 1 ? `Colmeia ${n}` : "Colmeia";
  }

  /** Chamado a cada status novo de um painel. */
  status(view: PaneView, go?: Go): void {
    const prev = this.last.get(view.id);
    this.last.set(view.id, view.status.state);
    if (view.kind !== "claude" || view.status.state !== "needs_you" || prev === "needs_you") return;
    this.pending.push({ line: `${view.name ?? view.title}: ${reasonText(view.status)}`, go });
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

  /** Resposta terminada numa conversa, com a janela sem foco: notificação
   * do sistema e o ícone piscando de leve (sem a urgência do "precisa de
   * você"). Quem chama decide o aviso dentro da janela. */
  done(title: string, body: string, go?: Go): void {
    if (document.hasFocus() || !prefs.on("notifyDone")) return;
    void getCurrentWindow().requestUserAttention(UserAttentionType.Informational).catch(() => undefined);
    void this.send(title, body, go);
  }

  private async flush(): Promise<void> {
    const lines = this.pending;
    this.pending = [];
    // Com a janela em foco, a badge e a lista de Agentes já avisam.
    if (lines.length === 0 || document.hasFocus() || !prefs.on("notifyNeeds")) return;
    const win = getCurrentWindow();
    void win.requestUserAttention(UserAttentionType.Critical).catch(() => undefined);
    const title = lines.length === 1 ? "Um agente precisa de você" : `${lines.length} agentes precisam de você`;
    // Vários juntos: o clique leva ao primeiro (os outros ficam no alerta).
    await this.send(title, lines.map((l) => l.line).join("\n"), lines.find((l) => l.go)?.go);
  }

  private async send(title: string, body: string, go?: Go): Promise<void> {
    try {
      // A permissão do sistema fica com o backend (no Windows o toast sai
      // direto pelo Colmeia; nos outros, pelo plugin, que já tem permissão).
      const token = `n${++this.seq}`;
      if (go) {
        this.targets.set(token, go);
        if (this.targets.size > MAX_TARGETS) this.targets.delete(this.targets.keys().next().value!);
      }
      await invoke("notify", { title, body, token });
      // Última notificação enviada (o teste e2e simula o clique com ela).
      document.documentElement.dataset.notification = token;
    } catch (e) {
      this.onError(`Não foi possível notificar: ${e}`);
    }
  }
}

function reasonText(s: Status): string {
  if (s.state !== "needs_you") return "";
  return s.reason === "trust" ? "confiar na pasta?" : s.reason === "permission" ? "pede permissão" : "espera sua resposta";
}
