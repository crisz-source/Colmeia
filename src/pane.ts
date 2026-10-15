import { Channel, invoke } from "@tauri-apps/api/core";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";

export type Launch = { kind: "shell" } | { kind: "claude" } | { kind: "custom"; command: string };

export interface PaneOptions {
  launch: Launch;
  shell: string;
  cwd: string;
}

export interface ExitInfo {
  code: number;
  signal: string | null;
}

const THEME = {
  background: "#14110d",
  foreground: "#ece4d6",
  cursor: "#f5a524",
  selectionBackground: "#f5a52455",
};

/** Um painel: um xterm.js ligado a um processo real num PTY do backend. */
export class TerminalPane {
  private readonly term: Terminal;
  private readonly fit = new FitAddon();
  private readonly resizeObserver: ResizeObserver;
  private id: number | null = null;
  private resizeQueued = false;
  private closed = false;

  private constructor(
    private readonly host: HTMLElement,
    private readonly onExit: (info: ExitInfo) => void,
  ) {
    this.term = new Terminal({
      theme: THEME,
      fontFamily: "'JetBrains Mono', 'DejaVu Sans Mono', monospace",
      fontSize: 13,
      cursorBlink: true,
      scrollback: 10_000,
    });
    this.term.loadAddon(this.fit);
    this.term.open(host);
    this.fit.fit();

    this.term.onData((data) => this.write(data));
    this.term.onResize(({ rows, cols }) => {
      if (this.id !== null) void invoke("resize_pane", { id: this.id, rows, cols });
    });
    // Mudar o grid ou arrastar a janela dispara dezenas de eventos; um fit
    // por frame basta.
    this.resizeObserver = new ResizeObserver(() => {
      if (this.resizeQueued) return;
      this.resizeQueued = true;
      requestAnimationFrame(() => {
        this.resizeQueued = false;
        if (!this.closed) this.fit.fit();
      });
    });
    this.resizeObserver.observe(host);
  }

  static async open(host: HTMLElement, opts: PaneOptions, onExit: (info: ExitInfo) => void): Promise<TerminalPane> {
    const pane = new TerminalPane(host, onExit);
    // Os canais existem antes do spawn: a primeira saída do processo pode
    // chegar antes de o invoke devolver o id.
    const onOutput = new Channel<ArrayBuffer>();
    onOutput.onmessage = (buf) => pane.term.write(new Uint8Array(buf));
    const onExitCh = new Channel<ExitInfo>();
    onExitCh.onmessage = (info) => pane.handleExit(info);

    try {
      pane.id = await invoke<number>("spawn_pane", {
        launch: opts.launch,
        shell: opts.shell,
        cwd: opts.cwd,
        rows: pane.term.rows,
        cols: pane.term.cols,
        onOutput,
        onExit: onExitCh,
      });
    } catch (err) {
      pane.term.write(`\x1b[31mNão foi possível iniciar: ${String(err)}\x1b[0m\r\n`);
      throw err;
    }
    return pane;
  }

  get alive(): boolean {
    return this.id !== null;
  }

  write(data: string): void {
    if (this.id !== null) void invoke("write_pane", { id: this.id, data });
  }

  focus(): void {
    this.term.focus();
  }

  private handleExit(info: ExitInfo): void {
    const why = info.signal ? `sinal ${info.signal}` : `código ${info.code}`;
    this.term.write(`\r\n\x1b[2m[processo encerrado: ${why}]\x1b[0m\r\n`);
    this.id = null;
    this.onExit(info);
  }

  async close(): Promise<void> {
    if (this.closed) return;
    this.closed = true;
    this.resizeObserver.disconnect();
    const id = this.id;
    this.id = null;
    if (id !== null) await invoke("close_pane", { id }).catch(() => undefined);
    this.term.dispose();
    this.host.replaceChildren();
  }
}
