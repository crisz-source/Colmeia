import { icons } from "./icons";
import { type PaneOptions, TerminalPane } from "./pane";

export const MAX_PANES = 16;

interface Slot {
  el: HTMLElement;
  pane: TerminalPane | null;
}

/** Grid de painéis. Calcula linhas e colunas pela quantidade aberta. */
export class Workspace {
  private readonly slots: Slot[] = [];
  private readonly empty: HTMLElement;
  private focused: Slot | null = null;

  constructor(
    private readonly root: HTMLElement,
    private readonly onNewTerminal: () => void,
    private readonly onChange: () => void,
  ) {
    this.empty = document.createElement("div");
    this.empty.className = "empty-state";
    this.empty.innerHTML = `
      <div class="empty-mark">${icons.hex}</div>
      <p>Nenhum terminal aberto.</p>
      <button type="button" class="btn-primary">${icons.plus}<span>Novo terminal</span></button>`;
    this.empty.querySelector("button")!.addEventListener("click", () => this.onNewTerminal());
    this.render();
  }

  get count(): number {
    return this.slots.length;
  }

  get liveCount(): number {
    return this.slots.filter((s) => s.pane?.alive).length;
  }

  /** Abre `n` painéis novos, respeitando o limite. Devolve quantos abriu. */
  async open(n: number, title: string, opts: PaneOptions): Promise<number> {
    const room = Math.min(n, MAX_PANES - this.slots.length);
    const created = Array.from({ length: room }, () => this.createSlot(title));
    this.render();
    // Só depois do render cada painel tem tamanho real, e o PTY nasce com
    // as linhas e colunas certas.
    await Promise.all(
      created.map(async (slot) => {
        const body = slot.el.querySelector<HTMLElement>(".pane-body")!;
        try {
          slot.pane = await TerminalPane.open(body, opts, () => {
            slot.el.classList.add("exited");
            this.onChange();
          });
        } catch {
          slot.el.classList.add("exited");
        }
      }),
    );
    if (created.length) this.focus(created[created.length - 1]);
    this.onChange();
    return room;
  }

  /** Manda o mesmo texto para todos os painéis vivos. */
  broadcast(data: string): number {
    const live = this.slots.filter((s) => s.pane?.alive);
    live.forEach((s) => s.pane!.write(data));
    return live.length;
  }

  private createSlot(title: string): Slot {
    const el = document.createElement("section");
    el.className = "pane";
    el.innerHTML = `
      <header class="pane-head">
        <span class="pane-dot" aria-hidden="true"></span>
        <span class="pane-title"></span>
        <button type="button" class="pane-close" aria-label="Fechar painel" title="Fechar painel">${icons.close}</button>
      </header>
      <div class="pane-body"></div>`;
    el.querySelector(".pane-title")!.textContent = title;
    const slot: Slot = { el, pane: null };
    el.querySelector(".pane-close")!.addEventListener("click", () => void this.close(slot));
    el.addEventListener("focusin", () => this.markFocused(slot));
    el.addEventListener("mousedown", () => this.markFocused(slot));
    this.slots.push(slot);
    return slot;
  }

  private async close(slot: Slot): Promise<void> {
    const i = this.slots.indexOf(slot);
    if (i < 0) return;
    this.slots.splice(i, 1);
    if (this.focused === slot) this.focused = null;
    await slot.pane?.close();
    slot.el.remove();
    this.render();
    const next = this.slots[Math.min(i, this.slots.length - 1)];
    if (next) this.focus(next);
    this.onChange();
  }

  private focus(slot: Slot): void {
    this.markFocused(slot);
    slot.pane?.focus();
  }

  private markFocused(slot: Slot): void {
    if (this.focused === slot) return;
    this.focused?.el.classList.remove("focused");
    this.focused = slot;
    slot.el.classList.add("focused");
  }

  private render(): void {
    const n = this.slots.length;
    if (n === 0) {
      this.root.replaceChildren(this.empty);
      this.root.style.removeProperty("grid-template-columns");
      this.root.style.removeProperty("grid-template-rows");
      return;
    }
    this.empty.remove();
    const cols = Math.ceil(Math.sqrt(n));
    const rows = Math.ceil(n / cols);
    this.root.style.gridTemplateColumns = `repeat(${cols}, minmax(0, 1fr))`;
    this.root.style.gridTemplateRows = `repeat(${rows}, minmax(0, 1fr))`;
    for (const s of this.slots) if (s.el.parentElement !== this.root) this.root.append(s.el);
  }
}
