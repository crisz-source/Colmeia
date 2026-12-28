import { Channel, invoke } from "@tauri-apps/api/core";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { hasFiles, imagesOf, prepareImage } from "./images";
import { onThemeChange, terminalTheme } from "./theme";

export type Kind = "shell" | "claude";

export type Status =
  | { state: "starting" | "idle" | "working" | "done" }
  | { state: "needs_you"; reason: "trust" | "permission" | "input"; message: string | null }
  | { state: "exited"; code: number; signal: string | null };

export interface PaneView {
  id: number;
  kind: Kind;
  origin: "user" | "agent";
  title: string;
  cwd: string;
  name: string | null;
  task: string | null;
  branch: string | null;
  agent?: string | null;
  /** Agente aninhado (aberto por outro agente): vai para a mini-colmeia. */
  nested?: boolean;
  status: Status;
}

export interface ExitInfo {
  code: number;
  signal: string | null;
}

/**
 * Um xterm.js ligado a um processo que já roda no backend. Fechar a tela
 * (`dispose`) não mata o processo: ele pode ser religado em outra janela.
 */
export class TerminalPane {
  private readonly term: Terminal;
  private readonly fit = new FitAddon();
  private readonly resizeObserver: ResizeObserver;
  private readonly unwatchTheme: () => void;
  private readonly listeners = new AbortController();
  private resizeQueued = false;
  private disposed = false;
  private exited = false;
  /**
   * Redesenhando o histórico. O xterm responde sozinho a perguntas do
   * terminal (posição do cursor, tipo de terminal) que estiverem no
   * histórico; essas respostas são velhas e iriam ao programa como se
   * fossem digitadas. Até o histórico acabar de ser processado, nada vai.
   */
  private replaying = true;

  private constructor(
    private readonly host: HTMLElement,
    readonly id: number,
    kind: Kind,
    private readonly onExit: (info: ExitInfo) => void,
  ) {
    this.term = new Terminal({
      theme: terminalTheme(),
      fontFamily: "'JetBrains Mono', 'Cascadia Mono', Consolas, 'DejaVu Sans Mono', monospace",
      fontSize: 13,
      cursorBlink: true,
      scrollback: 10_000,
    });
    this.term.loadAddon(this.fit);
    this.term.open(host);
    this.unwatchTheme = onThemeChange((t) => (this.term.options.theme = terminalTheme(t)));

    this.term.onData((data) => {
      if (!this.exited && !this.replaying) void invoke("write_pane", { id, data });
    });
    this.term.onResize(({ rows, cols }) => this.sendSize(rows, cols));
    // Mudar o grid ou arrastar a janela dispara dezenas de eventos; um fit
    // por frame basta.
    this.resizeObserver = new ResizeObserver(() => {
      if (this.resizeQueued) return;
      this.resizeQueued = true;
      requestAnimationFrame(() => {
        this.resizeQueued = false;
        if (!this.disposed && this.host.clientWidth > 0) this.fit.fit();
      });
    });
    this.resizeObserver.observe(host);
    if (kind === "claude") this.wireImages();
  }

  /** Imagem colada ou arrastada num Claude: vira arquivo e o caminho é
   * colado no terminal; o Claude Code o troca por [Image #n]. */
  private wireImages(): void {
    // Sem isto o xterm manda Ctrl+V como tecla (^V) e o `paste` do
    // navegador, que traz a imagem, nunca acontece. Texto segue colando.
    this.term.attachCustomKeyEventHandler((e) => !(e.ctrlKey && !e.altKey && !e.metaKey && e.key.toLowerCase() === "v"));
    const signal = this.listeners.signal;
    this.host.addEventListener(
      "paste",
      (e) => {
        const files = imagesOf(e.clipboardData);
        if (!files.length) return;
        e.preventDefault();
        e.stopPropagation();
        void this.pasteImages(files);
      },
      { capture: true, signal },
    );
    this.host.addEventListener(
      "drop",
      (e) => {
        if (!hasFiles(e.dataTransfer)) return;
        e.preventDefault();
        e.stopPropagation();
        void this.pasteImages(imagesOf(e.dataTransfer));
      },
      { capture: true, signal },
    );
  }

  private async pasteImages(files: File[]): Promise<void> {
    for (const f of files) {
      try {
        const path = await invoke<string>("save_image", { image: await prepareImage(f) });
        if (this.disposed || this.exited) return;
        this.term.paste(path);
        this.term.paste(" ");
      } catch (e) {
        // Só na tela: nada vai ao processo.
        this.term.write(`\r\n\x1b[31m[imagem não colada: ${e instanceof Error ? e.message : e}]\x1b[0m\r\n`);
      }
    }
    this.term.focus();
  }

  /** Liga a tela ao painel `id`: desenha o histórico e segue ao vivo. */
  static async attach(host: HTMLElement, id: number, kind: Kind, onExit: (info: ExitInfo) => void): Promise<TerminalPane> {
    const pane = new TerminalPane(host, id, kind, onExit);
    // A saída ao vivo pode chegar antes da resposta com o histórico; ela
    // espera numa fila para a ordem ficar histórico → ao vivo.
    let ready = false;
    const queue: Uint8Array[] = [];
    let pendingExit: ExitInfo | null = null;
    const onOutput = new Channel<ArrayBuffer>();
    onOutput.onmessage = (buf) => {
      const bytes = new Uint8Array(buf);
      if (ready) pane.term.write(bytes);
      else queue.push(bytes);
    };
    const onExitCh = new Channel<ExitInfo>();
    onExitCh.onmessage = (info) => (ready ? pane.handleExit(info) : (pendingExit = info));

    // Ajusta a largura antes de redesenhar o histórico: as linhas quebram
    // na largura do painel, não nas 80 colunas padrão do xterm.
    if (host.clientWidth > 0) pane.fit.fit();
    const history = await invoke<ArrayBuffer>("attach_pane", { id, onOutput, onExit: onExitCh });
    // O callback do write roda quando o xterm terminou de processar o
    // histórico (incluindo as respostas automáticas, que são descartadas).
    pane.term.write(new Uint8Array(history), () => (pane.replaying = false));
    queue.forEach((b) => pane.term.write(b));
    ready = true;
    if (pendingExit) pane.handleExit(pendingExit);
    if (host.clientWidth > 0) pane.fit.fit();
    pane.sendSize(pane.term.rows, pane.term.cols);
    return pane;
  }

  focus(): void {
    this.term.focus();
  }

  private sendSize(rows: number, cols: number): void {
    if (!this.exited && !this.disposed) void invoke("resize_pane", { id: this.id, rows, cols }).catch(() => undefined);
  }

  private handleExit(info: ExitInfo): void {
    if (this.exited) return;
    this.exited = true;
    const why = info.signal ? `sinal ${info.signal}` : `código ${info.code}`;
    this.term.write(`\r\n\x1b[2m[processo encerrado: ${why}]\x1b[0m\r\n`);
    this.onExit(info);
  }

  /** Solta a tela; o processo continua no backend. */
  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.listeners.abort();
    this.resizeObserver.disconnect();
    this.unwatchTheme();
    this.term.dispose();
    this.host.replaceChildren();
  }
}
