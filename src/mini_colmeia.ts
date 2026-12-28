// A mini-colmeia: um painel flutuante, dentro da janela do Colmeia, que
// abriga os agentes abertos por outro agente (ou por um Claude pelo MCP).
// Antes esses agentes tomavam o grid principal; agora ficam aqui, num cartão
// que você arrasta, redimensiona e recolhe, com uma aba por agente. Quando um
// deles precisa de você, o cartão se destaca e vem para a frente (a
// notificação do sistema continua vindo pelo Notifier).
import { type PaneView, type Status, TerminalPane } from "./pane";
import { icons } from "./icons";
import { prefs } from "./prefs";
import { statusLabel } from "./status";

interface MiniRecord {
  view: PaneView;
  host: HTMLElement;
  tab: HTMLElement;
  term: TerminalPane | null;
}

export interface MiniEvents {
  /** Algo mudou (abriu, fechou, status): a interface recalcula contagens. */
  onChange: () => void;
  /** Fechar o agente (mata o processo no backend). */
  onClose: (id: number) => void;
}

const MIN_W = 320;
const MIN_H = 220;
const MARGIN = 12;

/** Nome curto do agente para a aba. */
function shortName(view: PaneView): string {
  const a = view.agent?.split(":").pop();
  return a || view.name || view.title || "agente";
}

export class MiniColmeia {
  private readonly records = new Map<number, MiniRecord>();
  private readonly root: HTMLElement;
  private readonly tabs: HTMLElement;
  private readonly body: HTMLElement;
  private readonly countEl: HTMLElement;
  private activeId: number | null = null;
  private collapsed = false;

  constructor(
    private readonly parent: HTMLElement,
    private readonly events: MiniEvents,
  ) {
    this.root = document.createElement("section");
    this.root.className = "mini-colmeia";
    this.root.id = "mini-colmeia";
    this.root.setAttribute("aria-label", "Agentes da colmeia");
    this.root.hidden = true;
    this.root.innerHTML = `
      <div class="mini-grip" aria-hidden="true"></div>
      <header class="mini-head">
        <span class="mini-bee" aria-hidden="true">${icons.bee}</span>
        <span class="mini-title">Agentes da colmeia</span>
        <span class="mini-count" id="mini-count"></span>
        <span class="mini-fill"></span>
        <button type="button" class="mini-btn" data-act="collapse" aria-label="Recolher" title="Recolher"></button>
        <button type="button" class="mini-btn" data-act="close-all" aria-label="Fechar todos" title="Fechar todos os agentes">${icons.close}</button>
      </header>
      <div class="mini-tabs" role="tablist" aria-label="Agentes abertos"></div>
      <div class="mini-body"></div>`;
    this.parent.append(this.root);
    this.tabs = this.root.querySelector(".mini-tabs")!;
    this.body = this.root.querySelector(".mini-body")!;
    this.countEl = this.root.querySelector("#mini-count")!;
    this.paintCollapseBtn();

    this.root.querySelector<HTMLButtonElement>('[data-act="collapse"]')!.addEventListener("click", () => this.toggleCollapse());
    this.root.querySelector<HTMLButtonElement>('[data-act="close-all"]')!.addEventListener("click", () => {
      for (const id of [...this.records.keys()]) this.events.onClose(id);
    });
    this.wireDrag();
    this.wireResize();
    this.restoreRect();
  }

  get count(): number {
    return this.records.size;
  }

  has(id: number): boolean {
    return this.records.has(id);
  }

  view(id: number): PaneView | undefined {
    return this.records.get(id)?.view;
  }

  views(): PaneView[] {
    return [...this.records.values()].map((r) => r.view);
  }

  /** Abre um agente no painel: cria a aba e o terminal, e traz para a frente. */
  async add(view: PaneView): Promise<void> {
    if (this.records.has(view.id)) return;
    const host = document.createElement("div");
    host.className = "term-host mini-host";
    host.dataset.paneHost = String(view.id);
    host.hidden = true;
    this.body.append(host);

    const tab = document.createElement("div");
    tab.className = "mini-tab";
    tab.setAttribute("role", "tab");
    tab.dataset.paneTab = String(view.id);
    tab.innerHTML = `<span class="badge" aria-hidden="true"></span><span class="mini-tab-name"></span><button type="button" class="mini-tab-x" aria-label="Fechar agente" title="Fechar este agente">${icons.close}</button>`;
    tab.querySelector(".mini-tab-name")!.textContent = shortName(view);
    tab.addEventListener("click", (e) => {
      if ((e.target as HTMLElement).closest(".mini-tab-x")) return;
      this.select(view.id);
    });
    tab.querySelector(".mini-tab-x")!.addEventListener("click", (e) => {
      e.stopPropagation();
      this.events.onClose(view.id);
    });
    this.tabs.append(tab);

    const rec: MiniRecord = { view, host, tab, term: null };
    this.records.set(view.id, rec);
    this.paintTab(rec);
    this.root.hidden = false;
    this.setCollapsed(false);
    this.select(view.id);
    try {
      rec.term = await TerminalPane.attach(host, view.id, view.kind, () => this.events.onChange());
      if (this.activeId === view.id) rec.term.focus();
    } catch (e) {
      host.textContent = `Não foi possível ligar o terminal: ${e}`;
    }
    this.paintCount();
    this.events.onChange();
  }

  setStatus(id: number, status: Status): void {
    const rec = this.records.get(id);
    if (!rec) return;
    const was = rec.view.status.state;
    rec.view = { ...rec.view, status };
    this.paintTab(rec);
    if (status.state === "needs_you" && was !== "needs_you") this.alert(id);
    this.paintCount();
    this.events.onChange();
  }

  /** Tira o agente do painel (fechado pelo usuário ou pelo backend). */
  forget(id: number): void {
    const rec = this.records.get(id);
    if (!rec) return;
    rec.term?.dispose();
    rec.host.remove();
    rec.tab.remove();
    this.records.delete(id);
    if (this.activeId === id) {
      this.activeId = null;
      const next = this.records.keys().next();
      if (!next.done) this.select(next.value);
    }
    if (this.records.size === 0) this.root.hidden = true;
    this.paintCount();
    this.events.onChange();
  }

  /** Vai ao agente: mostra o painel, abre a aba e foca o terminal. */
  focus(id: number): void {
    if (!this.records.has(id)) return;
    this.root.hidden = false;
    this.setCollapsed(false);
    this.bringToFront();
    this.select(id);
  }

  // --- interno -----------------------------------------------------------

  private select(id: number): void {
    const rec = this.records.get(id);
    if (!rec) return;
    this.activeId = id;
    for (const r of this.records.values()) {
      const on = r.view.id === id;
      r.host.hidden = !on;
      r.tab.setAttribute("aria-selected", String(on));
      r.tab.classList.toggle("on", on);
    }
    // Mostrar o host dispara o ResizeObserver do xterm, que ajusta a largura.
    rec.term?.focus();
  }

  private alert(id: number): void {
    this.root.hidden = false;
    this.setCollapsed(false);
    this.bringToFront();
    this.root.dataset.alert = "true";
    this.select(id);
  }

  private paintTab(rec: MiniRecord): void {
    const badge = rec.tab.querySelector<HTMLElement>(".badge")!;
    badge.dataset.state = rec.view.status.state;
    badge.title = statusLabel(rec.view.status);
    rec.tab.dataset.state = rec.view.status.state;
  }

  private paintCount(): void {
    const n = this.records.size;
    const needs = [...this.records.values()].filter((r) => r.view.status.state === "needs_you").length;
    this.countEl.textContent = n ? String(n) : "";
    if (!needs) delete this.root.dataset.alert;
  }

  private paintCollapseBtn(): void {
    const b = this.root.querySelector<HTMLButtonElement>('[data-act="collapse"]')!;
    b.innerHTML = this.collapsed ? icons.chevronUp : icons.chevronDown;
    b.title = this.collapsed ? "Expandir" : "Recolher";
    b.setAttribute("aria-label", b.title);
  }

  private toggleCollapse(): void {
    this.setCollapsed(!this.collapsed);
  }

  private setCollapsed(v: boolean): void {
    if (this.collapsed === v) return;
    this.collapsed = v;
    this.root.classList.toggle("collapsed", v);
    this.paintCollapseBtn();
    if (!v && this.activeId != null) this.records.get(this.activeId)?.term?.focus();
  }

  private bringToFront(): void {
    // Um único painel: garantir que fique sobre diálogos não-modais e o grid.
    this.parent.append(this.root);
  }

  private clampRect(): void {
    const pw = this.parent.clientWidth;
    const ph = this.parent.clientHeight;
    const r = this.root;
    let w = Math.min(r.offsetWidth, pw - 2 * MARGIN);
    let h = Math.min(r.offsetHeight, ph - 2 * MARGIN);
    w = Math.max(MIN_W, w);
    h = Math.max(MIN_H, h);
    let left = r.offsetLeft;
    let top = r.offsetTop;
    left = Math.max(MARGIN, Math.min(left, pw - w - MARGIN));
    top = Math.max(MARGIN, Math.min(top, ph - h - MARGIN));
    Object.assign(r.style, { width: `${w}px`, height: `${h}px`, left: `${left}px`, top: `${top}px`, right: "auto", bottom: "auto" });
  }

  private saveRect(): void {
    const r = this.root;
    prefs.set("miniRect", JSON.stringify({ left: r.offsetLeft, top: r.offsetTop, w: r.offsetWidth, h: r.offsetHeight }));
  }

  private restoreRect(): void {
    const raw = prefs.get("miniRect");
    if (raw) {
      try {
        const { left, top, w, h } = JSON.parse(raw);
        Object.assign(this.root.style, { left: `${left}px`, top: `${top}px`, width: `${w}px`, height: `${h}px`, right: "auto", bottom: "auto" });
        return;
      } catch {
        /* usa o padrão */
      }
    }
    // Padrão: canto inferior direito.
    Object.assign(this.root.style, { right: `${MARGIN}px`, bottom: `${MARGIN}px`, width: "420px", height: "320px" });
  }

  private wireDrag(): void {
    const head = this.root.querySelector<HTMLElement>(".mini-head")!;
    head.addEventListener("pointerdown", (e) => {
      if ((e.target as HTMLElement).closest(".mini-btn")) return;
      e.preventDefault();
      // Fixa posição atual em left/top antes de arrastar (pode estar em right/bottom).
      const rect = this.root.getBoundingClientRect();
      const pr = this.parent.getBoundingClientRect();
      Object.assign(this.root.style, { left: `${rect.left - pr.left}px`, top: `${rect.top - pr.top}px`, right: "auto", bottom: "auto" });
      const ox = e.clientX - this.root.offsetLeft;
      const oy = e.clientY - this.root.offsetTop;
      head.setPointerCapture(e.pointerId);
      const move = (ev: PointerEvent) => {
        this.root.style.left = `${ev.clientX - ox}px`;
        this.root.style.top = `${ev.clientY - oy}px`;
      };
      const up = () => {
        head.removeEventListener("pointermove", move);
        head.removeEventListener("pointerup", up);
        this.clampRect();
        this.saveRect();
      };
      head.addEventListener("pointermove", move);
      head.addEventListener("pointerup", up);
    });
  }

  private wireResize(): void {
    const grip = this.root.querySelector<HTMLElement>(".mini-grip")!;
    grip.addEventListener("pointerdown", (e) => {
      e.preventDefault();
      e.stopPropagation();
      // Redimensiona pela ponta superior-esquerda, fixando a inferior-direita.
      const rect = this.root.getBoundingClientRect();
      const pr = this.parent.getBoundingClientRect();
      const rightEdge = rect.right - pr.left;
      const bottomEdge = rect.bottom - pr.top;
      grip.setPointerCapture(e.pointerId);
      const move = (ev: PointerEvent) => {
        const left = Math.min(ev.clientX - pr.left, rightEdge - MIN_W);
        const top = Math.min(ev.clientY - pr.top, bottomEdge - MIN_H);
        Object.assign(this.root.style, { left: `${left}px`, top: `${top}px`, width: `${rightEdge - left}px`, height: `${bottomEdge - top}px`, right: "auto", bottom: "auto" });
      };
      const up = () => {
        grip.removeEventListener("pointermove", move);
        grip.removeEventListener("pointerup", up);
        this.clampRect();
        this.saveRect();
      };
      grip.addEventListener("pointermove", move);
      grip.addEventListener("pointerup", up);
    });
  }
}
