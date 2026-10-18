import { invoke } from "@tauri-apps/api/core";
import type {
  DockviewApi,
  DockviewGroupPanel,
  GroupPanelPartInitParameters,
  IContentRenderer,
  IHeaderActionsRenderer,
  ITabRenderer,
  IWatermarkRenderer,
  SerializedDockview,
  TabPartInitParameters,
} from "dockview-core";
import * as dockview from "dockview-core/dist/dockview-core.js";
import { icons } from "./icons";
import { type PaneView, type Status, TerminalPane } from "./pane";
import { paintEnv, statusLabel } from "./status";

export const MAX_PANES = 16;

interface PaneRecord {
  view: PaneView;
  /** Onde o xterm vive; o mesmo elemento acompanha o painel pelo layout. */
  host: HTMLElement;
  term: TerminalPane | null;
  /** Destacado numa janela própria. */
  floating: boolean;
}

export interface WorkspaceEvents {
  onChange: () => void;
  onPopout: (id: number) => void;
  /** Layout mudou (já com atraso para agrupar mudanças seguidas). */
  onLayout: (layout: SerializedDockview) => void;
  /** Preenche a tela vazia (o app sabe o cluster e os playbooks). */
  renderEmpty: (host: HTMLElement) => void;
  /** "+" ao lado das abas: abre um terminal novo como aba desse grupo. */
  onNewTab: (group: DockviewGroupPanel) => void;
}

const panelId = (id: number) => `p${id}`;
const paneIdOf = (panel: string) => Number(panel.slice(1));

/** Grid de painéis sobre o dockview: arrastar, dividir, redimensionar, abas. */
export class Workspace {
  private readonly records = new Map<number, PaneRecord>();
  private readonly api: DockviewApi;
  /** Painéis saindo do layout sem fechar o processo (destacar, MCP). */
  private readonly silent = new Set<number>();
  /** Tela vazia atual (o dockview a recria quando o grid esvazia). */
  private emptyHost: HTMLElement | null = null;
  /** Botões "+" dos grupos, para atualizar a dica quando o tipo muda. */
  private readonly newTabButtons = new Set<HTMLButtonElement>();
  private newTabLabel = "Nova aba";

  constructor(
    private readonly root: HTMLElement,
    private readonly events: WorkspaceEvents,
  ) {
    const component = new dockview.DockviewComponent(root, {
      theme: dockview.themeDark,
      disableFloatingGroups: true,
      defaultTabComponent: "colmeia-tab",
      createComponent: ({ id }) => this.content(id),
      createTabComponent: ({ id }) => this.tab(id),
      createWatermarkComponent: () => this.watermark(),
      createLeftHeaderActionComponent: (group) => this.newTabAction(group),
    });
    this.api = component.api;
    // O dockview só mede o contêiner depois; sem isto, a tela vazia aparece
    // espremida num canto no primeiro instante após abrir.
    const fit = () => component.layout(root.clientWidth, root.clientHeight);
    requestAnimationFrame(fit);
    new ResizeObserver(fit).observe(root);
    this.api.onDidRemovePanel((panel) => {
      const id = paneIdOf(panel.id);
      if (this.silent.delete(id)) return;
      // Fechado pelo usuário (botão da aba): encerra o processo.
      const rec = this.records.get(id);
      if (!rec) return;
      rec.term?.dispose();
      this.records.delete(id);
      void invoke("close_pane", { id }).catch(() => undefined);
      this.events.onChange();
    });
    this.api.onDidActivePanelChange(({ panel }) => {
      if (panel) this.records.get(paneIdOf(panel.id))?.term?.focus();
    });
    let layoutTimer = 0;
    this.api.onDidLayoutChange(() => {
      clearTimeout(layoutTimer);
      layoutTimer = window.setTimeout(() => this.events.onLayout(this.api.toJSON()), 800);
    });
    this.watchDragOut();
  }

  /** Monta o grid de uma sessão restaurada, com o layout salvo se houver. */
  async restore(views: PaneView[], layout: SerializedDockview | null): Promise<void> {
    const fresh = views.filter((v) => !this.records.has(v.id));
    for (const view of fresh) {
      const host = document.createElement("div");
      host.className = "term-host";
      host.dataset.paneHost = String(view.id);
      this.records.set(view.id, { view, host, term: null, floating: false });
    }
    let placed = false;
    if (layout && this.records.size === fresh.length) {
      try {
        this.api.fromJSON(layout);
        placed = fresh.every((v) => this.api.getPanel(panelId(v.id)));
      } catch {
        placed = false;
      }
    }
    if (!placed) {
      // Layout ausente ou inválido: põe os painéis um a um.
      this.api.clear();
      for (const view of fresh) this.addPanel(this.records.get(view.id)!);
    }
    await Promise.all(fresh.map((v) => this.attach(this.records.get(v.id)!)));
    this.events.onChange();
  }

  /** Redesenha a tela vazia (ex.: o cluster escolhido mudou). */
  refreshEmpty(): void {
    if (this.emptyHost?.isConnected) this.events.renderEmpty(this.emptyHost);
  }

  get count(): number {
    return this.records.size;
  }

  views(): PaneView[] {
    return [...this.records.values()].map((r) => r.view);
  }

  has(id: number): boolean {
    return this.records.has(id);
  }

  view(id: number): PaneView | undefined {
    return this.records.get(id)?.view;
  }

  /** Põe no grid um painel que já existe no backend; com `group`, como aba dele. */
  async add(view: PaneView, group?: DockviewGroupPanel): Promise<void> {
    if (this.records.has(view.id)) return;
    const host = document.createElement("div");
    host.className = "term-host";
    host.dataset.paneHost = String(view.id);
    const rec: PaneRecord = { view, host, term: null, floating: false };
    this.records.set(view.id, rec);
    this.addPanel(rec, group);
    await this.attach(rec);
    this.events.onChange();
  }

  /** Painel que já está numa janela destacada: entra só na contagem. */
  addFloating(view: PaneView): void {
    if (this.records.has(view.id)) return;
    const host = document.createElement("div");
    host.className = "term-host";
    host.dataset.paneHost = String(view.id);
    this.records.set(view.id, { view, host, term: null, floating: true });
    this.events.onChange();
  }

  private addPanel(rec: PaneRecord, group?: DockviewGroupPanel): void {
    if (group && this.api.getGroup(group.id)) {
      this.api.addPanel({ id: panelId(rec.view.id), component: "terminal", title: rec.view.title, position: { referenceGroup: group } });
      return;
    }
    // Painel novo divide o grupo ativo no sentido mais largo, mantendo o
    // arranjo que o usuário montou.
    const active = this.api.activeGroup;
    const position = active
      ? { referenceGroup: active, direction: (active.width >= active.height ? "right" : "below") as "right" | "below" }
      : undefined;
    this.api.addPanel({ id: panelId(rec.view.id), component: "terminal", title: rec.view.title, position });
  }

  private async attach(rec: PaneRecord): Promise<void> {
    try {
      rec.term = await TerminalPane.attach(rec.host, rec.view.id, () => this.events.onChange());
      rec.term.focus();
    } catch (e) {
      rec.host.textContent = `Não foi possível ligar o terminal: ${e}`;
    }
  }

  /** Reorganiza todos os painéis do grid em `cols` colunas de tamanho igual. */
  arrange(cols: number): void {
    const docked = [...this.records.values()].filter((r) => !r.floating);
    if (docked.length === 0) return;
    const rows = Math.ceil(docked.length / cols);
    const width = this.root.clientWidth;
    const height = this.root.clientHeight;
    const rowNodes = [];
    for (let r = 0; r < rows; r++) {
      const inRow = docked.slice(r * cols, (r + 1) * cols);
      rowNodes.push({
        type: "branch" as const,
        size: height / rows,
        data: inRow.map((rec) => ({
          type: "leaf" as const,
          size: width / inRow.length,
          data: { id: `g${rec.view.id}`, views: [panelId(rec.view.id)], activeView: panelId(rec.view.id) },
        })),
      });
    }
    const layout = {
      grid: { root: { type: "branch", data: rowNodes, size: width }, width, height, orientation: "VERTICAL" },
      panels: Object.fromEntries(
        docked.map((rec) => [panelId(rec.view.id), { id: panelId(rec.view.id), contentComponent: "terminal", title: rec.view.title }]),
      ),
    } as unknown as SerializedDockview;
    docked.forEach((r) => this.silent.add(r.view.id));
    this.api.fromJSON(layout, { reuseExistingPanels: true });
    docked.forEach((r) => this.silent.delete(r.view.id));
    // Painéis recriados (sem reaproveitamento) perderam o xterm: religa.
    for (const rec of docked) if (!rec.host.isConnected || !rec.host.firstChild) void this.reattach(rec);
  }

  private async reattach(rec: PaneRecord): Promise<void> {
    rec.term?.dispose();
    rec.term = null;
    await this.attach(rec);
  }

  setStatus(id: number, status: Status): void {
    const rec = this.records.get(id);
    if (!rec) return;
    rec.view = { ...rec.view, status };
    document.querySelectorAll<HTMLElement>(`[data-pane-tab="${id}"]`).forEach((t) => paintBadge(t, rec.view));
    this.events.onChange();
  }

  focus(id: number): void {
    const rec = this.records.get(id);
    if (!rec) return;
    if (rec.floating) {
      void invoke("popout_pane", { id }); // já aberta: só traz para frente
      return;
    }
    this.api.getPanel(panelId(id))?.api.setActive();
    rec.term?.focus();
  }

  /** O painel foi para uma janela própria: sai do grid, processo segue. */
  detach(id: number): void {
    const rec = this.records.get(id);
    if (!rec || rec.floating) return;
    rec.floating = true;
    rec.term?.dispose();
    rec.term = null;
    this.silent.add(id);
    this.api.getPanel(panelId(id))?.api.close();
    this.events.onChange();
  }

  /** A janela do painel fechou: ele volta ao grid com o histórico. */
  async dock(id: number): Promise<void> {
    const rec = this.records.get(id);
    if (!rec || !rec.floating) return;
    rec.floating = false;
    rec.host.replaceChildren();
    this.addPanel(rec);
    await this.attach(rec);
    this.events.onChange();
  }

  /** O backend fechou o painel (MCP): tira do grid sem pedir de novo. */
  forget(id: number): void {
    const rec = this.records.get(id);
    if (!rec) return;
    rec.term?.dispose();
    this.records.delete(id);
    if (!rec.floating) {
      this.silent.add(id);
      this.api.getPanel(panelId(id))?.api.close();
    }
    this.events.onChange();
  }

  /** Dica do "+" das abas: o que ele abre (o último tipo escolhido). */
  setNewTabLabel(label: string): void {
    this.newTabLabel = label;
    for (const b of this.newTabButtons) {
      b.title = label;
      b.setAttribute("aria-label", label);
    }
  }

  // --- Renderizadores do dockview ----------------------------------------

  private content(panel: string): IContentRenderer {
    const rec = this.records.get(paneIdOf(panel));
    const element = rec?.host ?? document.createElement("div");
    return { element, init: (_: GroupPanelPartInitParameters) => undefined };
  }

  private tab(panel: string): ITabRenderer {
    const id = paneIdOf(panel);
    const element = document.createElement("div");
    element.className = "ctab";
    element.dataset.paneTab = String(id);
    element.innerHTML = `
      <span class="badge" aria-hidden="true"></span>
      <span class="env-tag"></span>
      <span class="ctab-title"></span>
      <button type="button" class="ctab-btn" data-act="pop" title="Destacar em janela" aria-label="Destacar em janela">${icons.popout}</button>
      <button type="button" class="ctab-btn" data-act="close" title="Fechar terminal" aria-label="Fechar terminal">${icons.close}</button>`;
    return {
      element,
      init: (params: TabPartInitParameters) => {
        const rec = this.records.get(id);
        element.querySelector(".ctab-title")!.textContent = params.title;
        if (rec) paintBadge(element, rec.view);
        for (const btn of element.querySelectorAll<HTMLButtonElement>(".ctab-btn")) {
          // Sem isto o clique no botão começa a arrastar a aba.
          btn.addEventListener("pointerdown", (e) => e.stopPropagation());
          btn.addEventListener("mousedown", (e) => e.stopPropagation());
          btn.addEventListener("click", (e) => {
            e.stopPropagation();
            if (btn.dataset.act === "close") params.api.close();
            else this.events.onPopout(id);
          });
        }
      },
    };
  }

  private newTabAction(group: DockviewGroupPanel): IHeaderActionsRenderer {
    const element = document.createElement("div");
    element.className = "tab-new";
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "tab-new-btn";
    btn.innerHTML = icons.plus;
    btn.title = this.newTabLabel;
    btn.setAttribute("aria-label", this.newTabLabel);
    // Sem isto o clique começa a arrastar o grupo.
    btn.addEventListener("pointerdown", (e) => e.stopPropagation());
    btn.addEventListener("mousedown", (e) => e.stopPropagation());
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      this.events.onNewTab(group);
    });
    element.append(btn);
    this.newTabButtons.add(btn);
    return { element, init: () => undefined, dispose: () => void this.newTabButtons.delete(btn) };
  }

  private watermark(): IWatermarkRenderer {
    const element = document.createElement("div");
    element.className = "empty-state";
    this.emptyHost = element;
    this.events.renderEmpty(element);
    return { element, init: () => undefined };
  }

  /** Arrastar uma aba para fora da janela a destaca numa janela própria. */
  private watchDragOut(): void {
    this.root.addEventListener("dragend", (e) => {
      const tab = (e.target as HTMLElement | null)?.closest?.<HTMLElement>("[data-pane-tab]");
      if (!tab) return;
      const outside = e.clientX < 0 || e.clientY < 0 || e.clientX > window.innerWidth || e.clientY > window.innerHeight;
      if (outside && e.dataTransfer?.dropEffect === "none") this.events.onPopout(Number(tab.dataset.paneTab));
    });
  }
}

function paintBadge(tab: HTMLElement, view: PaneView): void {
  paintEnv(tab.querySelector<HTMLElement>(".env-tag")!, tab, view);
  const badge = tab.querySelector<HTMLElement>(".badge")!;
  if (view.kind === "shell") {
    badge.dataset.state = view.status.state === "exited" ? "exited" : "shell";
    badge.title = view.status.state === "exited" ? "encerrado" : "shell";
    return;
  }
  badge.dataset.state = view.status.state;
  badge.title = statusLabel(view.status);
}
