import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import type { DockviewGroupPanel } from "dockview-core";
import licenses from "../THIRD_PARTY_NOTICES.txt?raw";
import { icons } from "./icons";
import { Notifier } from "./notify";
import type { Kind, PaneView, Status } from "./pane";
import { progress, statusLabel } from "./status";
import { currentTheme, onThemeChange, setTheme, type Theme } from "./theme";
import { MAX_PANES, Workspace } from "./workspace";

interface ShellInfo {
  name: string;
  path: string;
}

interface McpStatus {
  connected: boolean;
  points_here: boolean;
  command: string | null;
}

/** Último nome do caminho; aceita `/` e `\\` (Windows). */
function basename(path: string): string {
  return path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
}

const $ = <T extends HTMLElement = HTMLElement>(sel: string) => document.querySelector<T>(sel)!;

// Preferências da interface: perder isso não quebra nada.
const prefs = {
  get(key: string): string | null {
    try {
      return localStorage.getItem(`colmeia.${key}`);
    } catch {
      return null;
    }
  },
  set(key: string, value: string): void {
    try {
      localStorage.setItem(`colmeia.${key}`, value);
    } catch {
      /* ignora */
    }
  },
};

const state = {
  home: "/",
  shells: [] as ShellInfo[],
  shell: "",
  kind: (prefs.get("kind") === "shell" ? "shell" : "claude") as Kind,
  mcp: null as McpStatus | null,
  mcpBusy: false,
};

let msgTimer = 0;
function say(text: string): void {
  const el = $("#msg");
  el.textContent = text;
  clearTimeout(msgTimer);
  msgTimer = window.setTimeout(() => (el.textContent = ""), 7000);
}

let workspace: Workspace;
let notifier: Notifier;

/** Abre `n` terminais do tipo escolhido; com `group`, como abas dele. */
async function openPanes(n: number, group?: DockviewGroupPanel): Promise<number> {
  const cwd = state.home;
  let opened = 0;
  for (let i = 0; i < n; i++) {
    if (workspace.count >= MAX_PANES) break;
    try {
      const view = await invoke<PaneView>("spawn_pane", { kind: state.kind, shell: state.shell, cwd });
      await workspace.add(view, group);
      opened++;
    } catch (e) {
      say(`Não foi possível abrir: ${e}`);
      break;
    }
  }
  if (opened < n && workspace.count >= MAX_PANES) {
    say(`Limite de ${MAX_PANES} painéis: ${opened === 0 ? "nenhum aberto" : `abri ${opened} de ${n}`}.`);
  }
  return opened;
}

// --- Novo terminal e layout ----------------------------------------------
/** Claude e cada shell instalado, numa lista só. O marcado é o último
 * escolhido: é o que os layouts e o "+" das abas abrem. */
function renderLaunch(): void {
  const item = (kind: Kind, label: string, icon: string, shell?: ShellInfo) => {
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("role", "radio");
    b.dataset.kind = kind;
    b.className = "tool tool-label";
    b.title = shell ? `Novo ${label}: ${shell.path}` : "Novo Claude";
    if (shell) b.dataset.shell = shell.path;
    const checked = kind === state.kind && (kind === "claude" || shell?.path === state.shell);
    b.setAttribute("aria-checked", String(checked));
    b.innerHTML = `<span class="ico${kind === "claude" ? " ico-accent" : ""}">${icon}</span><span></span>`;
    b.querySelector("span:last-child")!.textContent = label;
    // Clicar escolhe o tipo e já abre um terminal dele.
    b.addEventListener("click", () => {
      state.kind = kind;
      prefs.set("kind", kind);
      if (shell) {
        state.shell = shell.path;
        prefs.set("shell", shell.path);
      }
      renderLaunch();
      void openPanes(1);
    });
    return b;
  };
  $("#launch").replaceChildren(
    item("claude", "Claude", icons.hexFilled),
    ...state.shells.map((s) => item("shell", s.name, icons.prompt, s)),
  );
  workspace.setNewTabLabel(`Nova aba: ${launchLabel()}`);
}

// --- Meus agentes ------------------------------------------------------
interface MyAgents {
  dir: string | null;
  agents?: { name: string; description: string }[];
  error?: string;
  /** Problemas da pasta que não impedem abrir (raiz_plugin, permissões). */
  avisos?: string[];
}

let mineKey = "";

/** Os agentes do plugin do usuário. Um clique abre o agente na pasta do
 * projeto ativo; é também a única lista que o MCP aceita. */
async function renderMine(): Promise<void> {
  const info = await invoke<MyAgents>("my_agents");
  // Relida a cada foco da janela: só refaz os botões se algo mudou, senão o
  // clique que trouxe o foco cairia num botão já trocado e nada abriria.
  const key = JSON.stringify(info);
  if (key === mineKey) return;
  mineKey = key;
  const items = (info.agents ?? []).map((a) => {
    const b = document.createElement("button");
    b.type = "button";
    b.title = a.description || a.name;
    b.innerHTML = `<span class="ico ico-accent">${icons.hexFilled}</span><span></span>`;
    b.querySelector("span:last-child")!.textContent = a.name;
    b.addEventListener("click", () => void openAgent(a.name));
    return b;
  });
  $("#mine").replaceChildren(...items);
  $("#mine").hidden = items.length === 0;
  const note = $("#mine-note");
  const avisos = info.avisos ?? [];
  note.textContent = !info.dir
    ? "Nenhuma pasta escolhida: use o ícone de pasta ao lado do título."
    : (info.error ?? `Pasta: ${basename(info.dir)}${avisos.length ? ` · ${avisos.length} aviso(s): passe o mouse` : ""}`);
  note.title = [info.dir ?? "", ...avisos].join("\n\n");
}

async function openAgent(name: string): Promise<void> {
  if (workspace.count >= MAX_PANES) return say(`Limite de ${MAX_PANES} painéis.`);
  try {
    const view = await invoke<PaneView>("spawn_pane", { kind: "claude", cwd: state.home, agent: name });
    await workspace.add(view);
  } catch (e) {
    say(`Não foi possível abrir ${name}: ${e}`);
  }
}

async function pickAgentsDir(): Promise<void> {
  const dir = await open({ directory: true, multiple: false, title: "Escolha a pasta dos seus agentes (plugin do Claude Code)" });
  if (typeof dir !== "string") return;
  try {
    await invoke("set_agents_dir", { dir });
  } catch (e) {
    say(`Pasta não aceita: ${e}`);
  }
  await renderMine();
}

function launchLabel(): string {
  if (state.kind === "claude") return "Claude";
  return state.shells.find((s) => s.path === state.shell)?.name ?? "shell";
}

function wireLayout(): void {
  document.querySelectorAll<HTMLButtonElement>("#layouts [data-layout]").forEach((b) => {
    const [rows, cols] = b.dataset.layout!.split("x").map(Number);
    b.innerHTML = icons.grid(rows, cols);
    b.addEventListener("click", async () => {
      const target = rows * cols;
      // Preset completa e reorganiza; nunca fecha painel aberto.
      if (workspace.count > target) {
        say(`Já há ${workspace.count} painéis abertos. Feche alguns para usar um grid menor.`);
        return;
      }
      await openPanes(target - workspace.count);
      workspace.arrange(cols);
    });
  });
}

// --- Barras laterais, seções recolhíveis e tema --------------------------
function wireSidebars(): void {
  const bar = $("#sidebar-left");
  const btn = $("#toggle-left");
  const show = (visible: boolean) => {
    bar.hidden = !visible;
    btn.setAttribute("aria-pressed", String(visible));
    btn.title = `${visible ? "Ocultar" : "Mostrar"} a barra da esquerda`;
    prefs.set("sidebar.left", visible ? "" : "hidden");
  };
  show(prefs.get("sidebar.left") !== "hidden");
  btn.addEventListener("click", () => show(bar.hidden !== false));
}

function wireFolds(): void {
  let saved: unknown = [];
  try {
    saved = JSON.parse(prefs.get("folded") ?? "[]");
  } catch {
    /* valor estragado: tudo aberto */
  }
  const folded = new Set<string>(Array.isArray(saved) ? saved.filter((k) => typeof k === "string") : []);
  document.querySelectorAll<HTMLElement>(".group[data-fold]").forEach((group) => {
    const key = group.dataset.fold!;
    const btn = group.querySelector<HTMLButtonElement>(".h-title")!;
    const paint = () => {
      const open = !folded.has(key);
      group.classList.toggle("folded", !open);
      btn.setAttribute("aria-expanded", String(open));
    };
    paint();
    btn.addEventListener("click", () => {
      if (folded.has(key)) folded.delete(key);
      else folded.add(key);
      prefs.set("folded", JSON.stringify([...folded]));
      paint();
    });
  });
}

function wireTheme(): void {
  const btn = $("#theme-toggle");
  const paint = (t: Theme) => {
    // O ícone mostra o tema para onde o clique leva.
    const next = t === "dark" ? "claro" : "escuro";
    btn.innerHTML = `<span class="ico">${t === "dark" ? icons.sun : icons.moon}</span>`;
    btn.title = `Usar o tema ${next}`;
    btn.setAttribute("aria-label", `Usar o tema ${next}`);
  };
  paint(currentTheme());
  onThemeChange(paint);
  btn.addEventListener("click", () => setTheme(currentTheme() === "dark" ? "light" : "dark"));
}

/** Tela vazia: o que fazer primeiro. */
function renderEmpty(host: HTMLElement): void {
  host.innerHTML = `
    <div class="empty-mark">${icons.hex}</div>
    <h2 class="empty-title">Agentes Claude lado a lado</h2>
    <p class="empty-sub">Abra um Claude ou um shell, ou conecte o Claude Code para ele abrir agentes aqui.</p>
    <div class="empty-actions"><button type="button" class="btn-primary">${icons.plus}<span>Novo terminal</span></button></div>`;
  host.querySelector("button")!.addEventListener("click", () => void openPanes(1));
}

// --- Agentes e histórico ---------------------------------------------
/** Resumo no título do Histórico e o alerta de quem precisa de você. */
function renderAgents(): void {
  const views = workspace.views().filter((v) => v.kind === "claude");
  const p = progress(views);
  const parts = [];
  if (p.total) parts.push(`${p.done} de ${p.total} concluído${p.total === 1 ? "" : "s"}`);
  if (p.needsYou) parts.push(`${p.needsYou} precisa${p.needsYou === 1 ? "" : "m"} de você`);
  $("#agents-summary").textContent = parts.join(" · ");

  const needing = views.filter((v) => v.status.state === "needs_you");
  const alert = $("#needs-you");
  alert.hidden = needing.length === 0;
  alert.replaceChildren(
    ...needing.map((v) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "alert-item";
      b.innerHTML = `<span class="ico" data-icon="alert"></span><span class="alert-text"></span><span class="alert-go">Ir</span>`;
      b.querySelector(".alert-text")!.textContent = `${v.name ?? v.title}: ${statusLabel(v.status).replace("precisa de você: ", "")}`;
      b.addEventListener("click", () => workspace.focus(v.id));
      return b;
    }),
  );
  paintIcons(alert);
  paintHistory();
}

interface HistoryEntry {
  session: string;
  agent: string;
  name: string;
  cwd: string;
  title: string | null;
  started_at: number;
  updated_at: number;
  pane: number | null;
}

let history: HistoryEntry[] = [];
let historyTimer = 0;

/** Relê o histórico do disco (sessão nova, painel fechado, foco na janela). */
function refreshHistory(delay = 0): void {
  clearTimeout(historyTimer);
  historyTimer = window.setTimeout(async () => {
    try {
      history = await invoke<HistoryEntry[]>("agent_history");
    } catch (e) {
      say(`Não foi possível ler o histórico: ${e}`);
    }
    paintHistory();
  }, delay);
}

function ago(secs: number): string {
  const d = Math.max(0, Date.now() / 1000 - secs);
  if (d < 60) return "agora";
  if (d < 3600) return `${Math.floor(d / 60)}m`;
  if (d < 86400) return `${Math.floor(d / 3600)}h`;
  if (d < 86400 * 30) return `${Math.floor(d / 86400)}d`;
  return new Date(secs * 1000).toLocaleDateString("pt-BR", { day: "2-digit", month: "2-digit" });
}

/** Uma linha por sessão: agente, título, há quanto tempo e, se aberta, o
 * estado ao vivo. Clicar vai ao painel ou retoma a conversa. */
function paintHistory(): void {
  const ul = $("#history");
  if (history.length === 0) {
    ul.innerHTML = `<li class="history-empty">As conversas dos seus agentes aparecem aqui para retomar depois.</li>`;
    return;
  }
  ul.replaceChildren(
    ...history.map((h) => {
      const view = h.pane != null ? workspace.view(h.pane) : undefined;
      const li = document.createElement("li");
      li.className = "hist" + (view ? " open" : "");
      li.innerHTML = `
        <button type="button" class="hist-pick"><span class="hist-agent"></span><span class="hist-title"></span><span class="hist-when"></span><span class="badge" aria-hidden="true"></span></button>
        <button type="button" class="hist-remove" aria-label="Tirar do histórico" title="Tirar do histórico">${icons.close}</button>`;
      li.querySelector(".hist-agent")!.textContent = h.name;
      li.querySelector(".hist-title")!.textContent = h.title ?? "sem mensagem";
      li.querySelector(".hist-when")!.textContent = ago(h.updated_at);
      const badge = li.querySelector<HTMLElement>(".badge")!;
      if (view) badge.dataset.state = view.status.state;
      else badge.hidden = true;
      const pick = li.querySelector<HTMLButtonElement>(".hist-pick")!;
      const where = view ? `aberta: ${shortState(view.status)}` : "clique para retomar";
      pick.title = `${h.title ?? "Sessão sem mensagem"}\n${h.agent} · ${h.cwd}\n${new Date(h.updated_at * 1000).toLocaleString("pt-BR")} · ${where}`;
      pick.addEventListener("click", () => void openHistory(h));
      li.querySelector(".hist-remove")!.addEventListener("click", async () => {
        await invoke("forget_history", { session: h.session }).catch(() => undefined);
        refreshHistory();
      });
      return li;
    }),
  );
}

async function openHistory(h: HistoryEntry): Promise<void> {
  if (h.pane != null && workspace.view(h.pane)) return workspace.focus(h.pane);
  if (workspace.count >= MAX_PANES) return say(`Limite de ${MAX_PANES} painéis.`);
  try {
    const view = await invoke<PaneView>("resume_history", { session: h.session });
    if (!workspace.view(view.id)) await workspace.add(view);
    workspace.focus(view.id);
    refreshHistory();
  } catch (e) {
    say(`Não foi possível retomar ${h.name}: ${e}`);
  }
}

function shortState(s: Status): string {
  return s.state === "needs_you" ? "precisa de você" : statusLabel(s).replace(/ \(.*\)$/, "");
}

// --- Conexão com o Claude Code ------------------------------------------
async function refreshMcp(): Promise<void> {
  try {
    state.mcp = await invoke<McpStatus>("mcp_status");
  } catch {
    state.mcp = null;
  }
  renderConnect();
}

async function mcpAction(cmd: "mcp_connect" | "mcp_disconnect"): Promise<void> {
  state.mcpBusy = true;
  renderConnect();
  try {
    state.mcp = await invoke<McpStatus>(cmd);
    say(cmd === "mcp_connect" ? "Conectado. Abra uma sessão nova do Claude Code para usar o Colmeia." : "Desconectado do Claude Code.");
  } catch (e) {
    say(String(e));
  } finally {
    state.mcpBusy = false;
    renderConnect();
  }
}

function renderConnect(): void {
  const title = $("#connect-title");
  const sub = $("#connect-sub");
  const actions = $("#connect-actions");
  const card = $("#connect-card");
  const m = state.mcp;
  const agentViews = workspace.views().filter((v) => v.origin === "agent");
  const p = progress(agentViews);
  card.dataset.state = m?.points_here ? "connected" : "off";
  title.textContent = m?.points_here ? "Claude conectado" : "Claude";

  if (state.mcpBusy) sub.textContent = "aguarde…";
  else if (m?.points_here) sub.textContent = p.total ? `${p.done} de ${p.total} agentes concluídos` : "aguardando instruções";
  else if (m?.connected) sub.textContent = "registro aponta para outro caminho";
  else sub.textContent = "não conectado";

  const btn = (label: string, cmd: "mcp_connect" | "mcp_disconnect", primary: boolean) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = primary ? "btn btn-accent" : "link";
    b.textContent = label;
    b.disabled = state.mcpBusy;
    b.addEventListener("click", () => void mcpAction(cmd));
    return b;
  };
  if (!m?.connected) actions.replaceChildren(btn("Conectar ao Claude Code", "mcp_connect", true));
  else if (!m.points_here) actions.replaceChildren(btn("Reconectar", "mcp_connect", true));
  else actions.replaceChildren(btn("Desconectar", "mcp_disconnect", false));
}

// --- Rodapé ------------------------------------------------------------
function renderFooter(): void {
  const n = workspace?.count ?? 0;
  $("#count").textContent = n === 0 ? "" : `${n} painel(is)`;
}

function paintIcons(root: ParentNode = document): void {
  root.querySelectorAll<HTMLElement>("[data-icon]").forEach((el) => {
    const icon = icons[el.dataset.icon as keyof typeof icons];
    if (typeof icon === "string") el.innerHTML = icon;
  });
}

function wireAbout(): void {
  const dialog = $<HTMLDialogElement>("#about");
  $("#about-mark").innerHTML = icons.hexFilled;
  $("#about-licenses").textContent = licenses;
  $("#about-btn").addEventListener("click", async () => {
    const info = await invoke<{ version: string }>("app_info");
    $("#about-version").textContent = `v${info.version}`;
    $("#about-update").textContent = updateError ? `Atualização automática indisponível: ${updateError}` : "";
    dialog.showModal();
  });
}

// --- Atualização -----------------------------------------------------
const UPDATE_EVERY_MS = 30 * 60 * 1000;
let updateTimer: number | undefined;
let updateError = "";

type UpdateCheck =
  | { state: "available"; version: string; current: string }
  | { state: "snoozed"; until: number }
  | { state: "none" };

function scheduleUpdate(ms: number): void {
  window.clearTimeout(updateTimer);
  updateTimer = window.setTimeout(() => void checkUpdate(), Math.max(1000, ms));
}

// Consulta a release mais nova; com versão nova, mostra o aviso. Adiado,
// volta a consultar quando o adiamento acaba.
async function checkUpdate(): Promise<void> {
  let next = UPDATE_EVERY_MS;
  try {
    const r = await invoke<UpdateCheck>("update_check");
    updateError = "";
    if (r.state === "available") showUpdate(r.version, r.current);
    else closeUpdate();
    if (r.state === "snoozed") next = r.until * 1000 - Date.now();
  } catch (e) {
    updateError = String(e);
  }
  scheduleUpdate(next);
}

function closeUpdate(): void {
  const dialog = $<HTMLDialogElement>("#update");
  if (dialog.open) dialog.close();
}

// Painel no canto superior esquerdo, sem bloquear o app (show, não
// showModal). Não abre de novo se já estiver aberto: a consulta de 30 em 30
// min acharia a mesma versão.
function showUpdate(version: string, current: string): void {
  const dialog = $<HTMLDialogElement>("#update");
  if (dialog.open) return;
  $("#update-title").textContent = `Nova versão do Colmeia: ${version}`;
  $("#update-sub").textContent = `Você está na ${current}. Ao atualizar, o Colmeia fecha, instala e abre de novo; a sessão fica salva para restaurar.`;
  $<HTMLButtonElement>("#update-now").textContent = "Atualizar agora";
  $<HTMLButtonElement>("#update-now").disabled = false;
  dialog.dataset.force = "";
  dialog.show();
}

function wireUpdate(): void {
  const now = $<HTMLButtonElement>("#update-now");
  now.addEventListener("click", async () => {
    const force = $("#update").dataset.force === "1";
    now.disabled = true;
    now.textContent = "Baixando…";
    try {
      const r = await invoke<{ busy?: { working: number; waiting: number } }>("update_now", { force });
      if (r.busy) {
        const parts = [];
        if (r.busy.working) parts.push(`${r.busy.working} agente${r.busy.working === 1 ? "" : "s"} trabalhando`);
        if (r.busy.waiting) parts.push(`${r.busy.waiting} esperando você`);
        $("#update-sub").textContent = `Há ${parts.join(" e ")}: atualizar interrompe o que estiver em andamento.`;
        $("#update").dataset.force = "1";
        now.textContent = "Atualizar mesmo assim";
        now.disabled = false;
      }
    } catch (e) {
      $("#update-sub").textContent = `Não foi possível atualizar: ${e}`;
      now.textContent = "Tentar de novo";
      now.disabled = false;
    }
  });
  const later = async () => {
    closeUpdate();
    try {
      const until = await invoke<number>("update_later");
      scheduleUpdate(until * 1000 - Date.now());
    } catch (e) {
      say(String(e));
    }
  };
  $("#update-later").addEventListener("click", () => void later());
  scheduleUpdate(5000);
}

function onChange(): void {
  renderAgents();
  renderConnect();
  renderFooter();
  notifier.count(progress(workspace.views()).needsYou);
}

export async function runMain(): Promise<void> {
  $("#brand-mark").innerHTML = icons.hexFilled;
  $("#agent-mark").innerHTML = icons.hex;
  paintIcons();

  notifier = new Notifier(say);
  void invoke<{ version: string; window: number }>("app_info").then((i) => {
    $("#app-version").textContent = `v${i.version}`;
    notifier.setWindow(i.window);
    notifier.count(progress(workspace.views()).needsYou);
  });
  workspace = new Workspace($("#workspace"), {
    onChange,
    renderEmpty,
    onPopout: (id) => void invoke("popout_pane", { id }).catch((e) => say(String(e))),
    onLayout: (layout) => void invoke("set_layout", { layout }).catch(() => undefined),
    onNewTab: (group) => void openPanes(1, group),
  });
  wireConfirmClose();
  wireSidebars();
  wireFolds();
  wireTheme();
  wireLayout();
  wireAbout();
  wireUpdate();

  await listen<{ id: number; status: Status }>("pane-status", (e) => {
    workspace.setStatus(e.payload.id, e.payload.status);
    const view = workspace.view(e.payload.id);
    if (view) notifier.status(view);
  });
  await listen<PaneView>("pane-created", (e) => {
    void workspace.add(e.payload);
    refreshHistory(300);
  });
  await listen<number>("pane-closed", (e) => {
    workspace.forget(e.payload);
    notifier.forget(e.payload);
    refreshHistory(300);
  });
  await listen("history-changed", () => refreshHistory(300));
  await listen<number>("pane-popped", (e) => workspace.detach(e.payload));
  await listen<number>("pane-docked", (e) => void workspace.dock(e.payload));
  // Depois dos ouvintes: painéis criados antes desta janela carregar (ex.:
  // agentes abertos pelo MCP logo na abertura) não chegaram por evento.
  for (const item of await invoke<(PaneView & { floating: boolean })[]>("list_panes")) {
    if (item.floating) workspace.addFloating(item);
    else await workspace.add(item);
  }

  const [home, shells] = await Promise.all([
    invoke<string>("default_cwd"),
    invoke<{ shells: ShellInfo[]; default: string | null }>("list_shells"),
  ]);
  state.home = home;
  state.shells = shells.shells;
  const saved = prefs.get("shell");
  state.shell = shells.shells.some((s) => s.path === saved) ? saved! : (shells.default ?? "");
  if (!state.shell) say("Nenhum shell interativo (bash, zsh, fish…) encontrado em /etc/shells.");
  renderLaunch();
  $("#mine-dir").addEventListener("click", () => void pickAgentsDir().catch((e) => say(`Não foi possível abrir o seletor: ${e}`)));
  void renderMine();
  // Agente novo na pasta aparece ao voltar para a janela, sem reiniciar.
  window.addEventListener("focus", () => {
    void renderMine();
    refreshHistory();
  });
  // "5m" envelhece sozinho.
  window.setInterval(paintHistory, 60_000);
  refreshHistory();
  onChange();
  void refreshMcp();
  if (workspace.count === 0) void offerRestore();
}

// --- Sessão anterior ----------------------------------------------------
interface SessionInfo {
  saved_at: number;
  panes: number;
  claude: number;
  shells: number;
}

async function offerRestore(): Promise<void> {
  const info = await invoke<SessionInfo | null>("session_info");
  if (!info) return;
  const when = new Date(info.saved_at * 1000);
  const today = new Date().toDateString() === when.toDateString();
  const at = today ? `hoje às ${when.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" })}` : when.toLocaleString("pt-BR");
  const parts = [];
  if (info.claude) parts.push(`${info.claude} Claude`);
  if (info.shells) parts.push(`${info.shells} shell${info.shells === 1 ? "" : "s"}`);
  $("#restore-sub").textContent = `${parts.join(" + ")} · salva ${at}`;
  $("#restore").hidden = false;
  const done = () => ($("#restore").hidden = true);
  $("#restore-yes").onclick = async () => {
    done();
    try {
      const r = await invoke<{ panes: PaneView[]; layout: unknown; skipped: string[] }>("restore_session");
      await workspace.restore(r.panes, r.layout as never);
      say(r.skipped.length ? `Restaurado, exceto: ${r.skipped.join("; ")}` : `Sessão restaurada: ${r.panes.length} painel(is).`);
    } catch (e) {
      say(`Não foi possível restaurar: ${e}`);
    }
  };
  $("#restore-no").onclick = () => {
    done();
    void invoke("discard_session");
  };
}

// --- Fechar com agentes em andamento -----------------------------------
function wireConfirmClose(): void {
  const dialog = $<HTMLDialogElement>("#confirm-close");
  void listen<{ working: number; waiting: number }>("confirm-close", (e) => {
    const { working, waiting } = e.payload;
    const parts = [];
    if (working) parts.push(`${working} agente${working === 1 ? "" : "s"} trabalhando`);
    if (waiting) parts.push(`${waiting} esperando você`);
    $("#confirm-title").textContent = `Há ${parts.join(" e ")}. Fechar mesmo?`;
    if (!dialog.open) dialog.showModal();
  });
  dialog.addEventListener("close", () => {
    if (dialog.returnValue === "quit") void invoke("confirm_quit");
  });
}
