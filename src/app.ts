import { type HiveData, type HiveState, favos, hiveSummary, paintGrowth, paintHive } from "./colmeia_viva";
import { maybeWelcome, openWelcome, recheckWelcome, wireWelcome } from "./boas_vindas";
import { startTour, wireTour } from "./tour";
import { maybeNews, wireNews } from "./novidades";
import { prefs } from "./prefs";
import { openTeach, wireTeach } from "./ensinar";
import { askSensitive, findSensitive, redact } from "./sensiveis";
import { openCosts, wireCosts } from "./custos";
import { wireBackup } from "./backup";
import { wireRoutines } from "./rotinas";
import { openEditor, wireEditor } from "./editor";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import type { DockviewGroupPanel } from "dockview-core";
import licenses from "../THIRD_PARTY_NOTICES.txt?raw";
import { ChatManager, type ChatState, type Choices, formatCost, formatTokens, type Thread } from "./chat";
import { SlashMenu, type SlashCommand } from "./slash";
import { icons } from "./icons";
import { Attachments, filesOf, guardDrops, hasFiles, withFiles } from "./images";
import { Notifier } from "./notify";
import type { Kind, PaneView, Status } from "./pane";
import { progress, statusLabel } from "./status";
import { chosenSkin, currentTheme, onThemeChange, setTheme, type Skin, type Theme, toggleTheme } from "./theme";
import { MAX_PANES, Workspace } from "./workspace";
import { MiniColmeia } from "./mini_colmeia";
import { PainelNavegador } from "./navegador";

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

/** Modelos e modos de permissão dos chips da caixa de mensagem. */
const MODELS: { value: string | null; label: string; hint: string }[] = [
  { value: null, label: "Padrão", hint: "O modelo padrão do seu Claude Code" },
  { value: "opus", label: "Opus", hint: "O mais capaz" },
  { value: "sonnet", label: "Sonnet", hint: "Equilíbrio entre capacidade e velocidade" },
  { value: "haiku", label: "Haiku", hint: "O mais rápido e barato" },
];
const MODES: { value: string; label: string; hint: string }[] = [
  { value: "default", label: "Pede permissão", hint: "Pergunta antes de editar arquivos e rodar comandos" },
  { value: "plan", label: "Plano", hint: "Só pesquisa e planeja; nada muda até você aprovar o plano" },
  { value: "acceptEdits", label: "Aceitar edições", hint: "Edita arquivos sem perguntar; comandos ainda pedem permissão" },
  { value: "auto", label: "Automático", hint: "Faz sem perguntar o que o Claude Code considera seguro" },
];
const MAX_RECENT = 8;

/** Onde fica o modelo escolhido: um por agente; o Claude sem agente usa "model". */
const modelKey = (agent: string | null) => (agent ? `model.agent.${agent.split(":").pop()}` : "model");

/** Modelo guardado para o agente (null: Padrão do Claude Code). */
function loadModel(agent: string | null): string | null {
  const model = prefs.get(modelKey(agent));
  return MODELS.some((m) => m.value === model) ? model : null;
}

function loadChoices(): Choices {
  const mode = prefs.get("mode");
  return {
    model: loadModel(prefs.get("agent") || null),
    mode: MODES.some((m) => m.value === mode) ? mode! : "default",
  };
}

function loadRecent(): string[] {
  try {
    const v = JSON.parse(prefs.get("recentDirs") ?? "[]");
    return Array.isArray(v) ? v.filter((d) => typeof d === "string").slice(0, MAX_RECENT) : [];
  } catch {
    return [];
  }
}

const state = {
  /** Pasta do usuário (o padrão). */
  home: "/",
  /** Pasta onde abrem as conversas novas e os painéis. */
  cwd: "/",
  /** Pastas usadas por último, mais recente primeiro. */
  recent: loadRecent(),
  /** Modelo e modo das conversas novas. */
  choices: loadChoices(),
  shells: [] as ShellInfo[],
  shell: "",
  kind: (prefs.get("kind") === "shell" ? "shell" : "claude") as Kind,
  /** Agente escolhido na pílula da tela inicial; null é o Claude sem agente. */
  agent: prefs.get("agent") || null,
  agents: [] as AgentInfo[],
  /** "Novo chat" mostra a tela inicial mesmo com painéis abertos. */
  homeView: false,
  /** A próxima conversa nova é privada (vale só para ela). */
  private: false,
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
let mini: MiniColmeia;
let notifier: Notifier;
let chat: ChatManager;

/** Painéis do Claude de todo lugar: o grid e a mini-colmeia dos agentes. */
function allPaneViews(): PaneView[] {
  return [...(workspace?.views() ?? []), ...(mini?.views() ?? [])];
}

/** Acha o painel (grid ou mini) e o traz à frente. */
function focusPane(id: number): boolean {
  if (workspace.has(id)) {
    workspace.focus(id);
    return true;
  }
  if (mini?.has(id)) {
    mini.focus(id);
    return true;
  }
  return false;
}

/** Abre `n` terminais do tipo escolhido; com `group`, como abas dele. */
async function openPanes(n: number, group?: DockviewGroupPanel): Promise<number> {
  const cwd = state.cwd;
  let opened = 0;
  for (let i = 0; i < n; i++) {
    if (workspace.count >= MAX_PANES) break;
    try {
      const claude = state.kind === "claude";
      const view = await invoke<PaneView>("spawn_pane", {
        kind: state.kind,
        shell: state.shell,
        cwd,
        agent: claude ? state.agent : null,
        model: claude ? state.choices.model : null,
        permissionMode: claude ? state.choices.mode : null,
      });
      await workspace.add(view, group);
      if (!opened) addRecent(cwd);
      opened++;
    } catch (e) {
      say(`Não foi possível abrir: ${e}`);
      break;
    }
  }
  if (opened < n && workspace.count >= MAX_PANES) {
    say(`Limite de ${MAX_PANES} painéis: ${opened === 0 ? "nenhum aberto" : `abri ${opened} de ${n}`}.`);
  }
  if (opened) showHome(false);
  return opened;
}

// --- Pílula: com quem conversar ------------------------------------------
/** Menu da pílula: Claude, os agentes e os shells. Claude e agente ficam
 * escolhidos para a mensagem da tela inicial (e para os layouts e o "+" das
 * abas); shell abre na hora, porque não recebe mensagem. */
function renderLaunch(): void {
  const item = (kind: Kind, label: string, icon: string, opts: { shell?: ShellInfo; agent?: string; hint?: string } = {}) => {
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("role", "menuitemradio");
    b.dataset.kind = kind;
    b.className = "menu-item";
    b.title = opts.shell ? `Novo ${label}: ${opts.shell.path}` : (opts.hint ?? label);
    if (opts.shell) b.dataset.shell = opts.shell.path;
    if (opts.agent) b.dataset.agent = opts.agent;
    const checked = kind === "claude" && state.kind === "claude" && (opts.agent ?? null) === state.agent;
    b.setAttribute("aria-checked", String(checked));
    b.innerHTML = `<span class="ico${kind === "claude" ? " ico-accent" : ""}">${icon}</span><span class="menu-label"></span>`;
    b.querySelector(".menu-label")!.textContent = label;
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      closeMenu();
      if (opts.shell) {
        state.kind = "shell";
        state.shell = opts.shell.path;
        prefs.set("kind", "shell");
        prefs.set("shell", opts.shell.path);
        renderLaunch();
        void openPanes(1);
      } else selectAgent(opts.agent ?? null);
    });
    return b;
  };
  const head = (text: string) => {
    const h = document.createElement("div");
    h.className = "menu-head";
    h.textContent = text;
    return h;
  };
  $("#launch").replaceChildren(
    item("claude", "Claude", icons.hexFilled, { hint: "Claude sem agente" }),
    ...(state.agents.length
      ? [head("Agentes"), ...state.agents.map((a) => item("claude", a.name, icons.hexFilled, { agent: a.name, hint: a.description || a.name }))]
      : []),
    ...(state.shells.length ? [head("Terminal"), ...state.shells.map((sh) => item("shell", sh.name, icons.prompt, { shell: sh }))] : []),
  );
  $("#pill-ico").innerHTML = icons.hexFilled;
  paintComposer();
  workspace.setNewTabLabel(`Nova aba: ${launchLabel()}`);
}

// --- Chips da caixa: pasta, modelo e modo ---------------------------------
type MenuEntry = { head: string } | { label: string; hint?: string; checked?: boolean; run: () => void };

/** Menu de um chip, acima da caixa (a caixa fica no pé da tela no chat).
 * Clicar de novo no mesmo chip fecha. */
function popMenu(anchor: HTMLElement, entries: MenuEntry[]): void {
  const menu = $("#chip-menu");
  const again = !menu.hidden && menu.dataset.for === anchor.id;
  closeChipMenu();
  if (again) return;
  menu.replaceChildren(
    ...entries.map((e) => {
      if ("head" in e) {
        const h = document.createElement("div");
        h.className = "menu-head";
        h.textContent = e.head;
        return h;
      }
      const b = document.createElement("button");
      b.type = "button";
      b.className = "menu-item";
      b.setAttribute("role", "menuitemradio");
      b.setAttribute("aria-checked", String(!!e.checked));
      b.innerHTML = `<span class="menu-label"></span><span class="menu-hint"></span>`;
      b.querySelector(".menu-label")!.textContent = e.label;
      b.querySelector(".menu-hint")!.textContent = e.hint ?? "";
      b.addEventListener("click", (ev) => {
        ev.stopPropagation();
        closeChipMenu();
        e.run();
      });
      return b;
    }),
  );
  menu.dataset.for = anchor.id;
  menu.style.left = `${anchor.offsetLeft}px`;
  menu.hidden = false;
  anchor.setAttribute("aria-expanded", "true");
}

function closeChipMenu(): void {
  const menu = $("#chip-menu");
  if (menu.dataset.for) document.getElementById(menu.dataset.for)?.setAttribute("aria-expanded", "false");
  menu.hidden = true;
  menu.dataset.for = "";
}

/** Escolhas que valem para a caixa agora: as da conversa da tela, ou as
 * das conversas novas. */
function currentChoices(): Choices {
  return chat?.active?.choices ?? state.choices;
}

function paintChips(): void {
  const t = chat?.active;
  const cwd = t ? t.info.cwd : state.cwd;
  const chip = $<HTMLButtonElement>("#cwd-chip");
  $("#cwd-label").textContent = cwd === state.home ? "~" : basename(cwd);
  chip.disabled = !!t;
  chip.title = t ? `Pasta desta conversa: ${cwd}` : `Pasta das conversas e painéis novos: ${cwd}`;
  const c = currentChoices();
  const model = MODELS.find((m) => m.value === c.model) ?? MODELS[0];
  $("#model-label").textContent = model.label;
  $("#model-chip").title = `Modelo: ${model.label}${t?.activeModel ? ` (em uso: ${t.activeModel})` : ""}`;
  const mode = MODES.find((m) => m.value === c.mode) ?? { value: c.mode, label: c.mode, hint: "" };
  $("#mode-label").textContent = mode.label;
  $("#mode-chip").title = `Permissões: ${mode.label}. ${mode.hint}`;
  $("#mode-chip").dataset.mode = c.mode;
}

/** Guarda a pasta no topo das recentes. No Windows a mesma pasta pode vir
 * com maiúsculas ou barras diferentes. */
function addRecent(dir: string): void {
  const key = (d: string) => d.replace(/[\\/]+$/, "").replace(/\\/g, "/").toLowerCase();
  state.recent = [dir, ...state.recent.filter((d) => key(d) !== key(dir))].slice(0, MAX_RECENT);
  prefs.set("recentDirs", JSON.stringify(state.recent));
}

function setCwd(dir: string): void {
  state.cwd = dir;
  prefs.set("cwd", dir);
  addRecent(dir);
  paintChips();
  $<HTMLTextAreaElement>("#prompt").focus();
}

async function pickCwd(): Promise<void> {
  const dir = await open({ directory: true, multiple: false, defaultPath: state.cwd, title: "Pasta das conversas e painéis novos" });
  if (typeof dir === "string") setCwd(dir);
}

async function cwdMenu(): Promise<void> {
  const anchor = $("#cwd-chip");
  // Recentes que sumiram do disco saem da lista.
  const exists = await invoke<boolean[]>("dirs_exist", { dirs: state.recent }).catch(() => state.recent.map(() => true));
  state.recent = state.recent.filter((_, i) => exists[i]);
  prefs.set("recentDirs", JSON.stringify(state.recent));
  const dirs = state.recent.includes(state.home) ? state.recent : [...state.recent, state.home];
  popMenu(anchor, [
    { head: "Pastas recentes" },
    ...dirs.map((d) => ({ label: d === state.home ? "~ (pasta do usuário)" : basename(d), hint: d, checked: d === state.cwd, run: () => setCwd(d) })),
    { label: "Escolher pasta…", run: () => void pickCwd().catch((e) => say(`Não foi possível abrir o seletor: ${e}`)) },
  ]);
}

/** Troca modelo ou modo: na conversa da tela (vale já) e para as novas. */
async function choose(next: Partial<Choices>): Promise<void> {
  const t = chat.active;
  // O modelo fica guardado no agente da conversa (ou no escolhido na pílula)
  // e volta sempre que ele for escolhido, até trocar de novo.
  if ("model" in next) {
    const agent = t ? t.info.agent : state.agent;
    prefs.set(modelKey(agent), next.model ?? "");
    if (modelKey(agent) === modelKey(state.agent)) state.choices = { ...state.choices, model: next.model ?? null };
  }
  if (next.mode) state.choices = { ...state.choices, mode: next.mode };
  prefs.set("mode", state.choices.mode);
  try {
    if (t) await chat.setChoices(t, next);
  } catch (e) {
    say(`Não foi possível trocar: ${e}`);
  }
  paintChips();
}

function wireChips(): void {
  $("#cwd-chip").addEventListener("click", (e) => {
    e.stopPropagation();
    void cwdMenu();
  });
  $("#model-chip").addEventListener("click", (e) => {
    e.stopPropagation();
    const c = currentChoices();
    popMenu(e.currentTarget as HTMLElement, [
      { head: "Modelo" },
      ...MODELS.map((m) => ({ label: m.label, hint: m.hint, checked: m.value === c.model, run: () => void choose({ model: m.value }) })),
    ]);
  });
  $("#mode-chip").addEventListener("click", (e) => {
    e.stopPropagation();
    const c = currentChoices();
    popMenu(e.currentTarget as HTMLElement, [
      { head: "Permissões" },
      ...MODES.map((m) => ({ label: m.label, hint: m.hint, checked: m.value === c.mode, run: () => void choose({ mode: m.value }) })),
    ]);
  });
  document.addEventListener("click", (e) => {
    const menu = $("#chip-menu");
    if (!menu.hidden && !menu.contains(e.target as Node)) closeChipMenu();
  });
}

// --- Ferramentas da conversa: custo, exportar, terminal, encerrar --------
function paintChatTools(): void {
  const t = chat?.active;
  $("#chat-tools").hidden = !t;
  if (!t) return;
  const cost = $("#chat-cost");
  cost.textContent = t.tokens || t.cost ? `${formatCost(t.cost)} · ${formatTokens(t.tokens)} tokens` : "";
  cost.title = "Custo estimado desta conversa no Colmeia (preço da API; na assinatura Pro/Max não é cobrado à parte)";
  const priv = !!t.info.private;
  $("#chat-private").hidden = !priv;
  $<HTMLButtonElement>("#chat-export").disabled = !t.session || priv;
  $<HTMLButtonElement>("#chat-term").disabled = !t.session || priv;
  $<HTMLButtonElement>("#chat-close").disabled = !t.alive;
  $("#chat-teach").hidden = !t.info.agent;
}

/** Nome de arquivo a partir do título: sem caracteres que o Windows recusa. */
function fileName(title: string): string {
  const base = title
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .replace(/[^\w\- ]+/g, " ")
    .trim()
    .replace(/\s+/g, "-")
    .slice(0, 60);
  return `${base || "conversa"}.md`;
}

async function exportChat(): Promise<void> {
  const t = chat.active;
  if (!t?.session) return;
  const sep = t.info.cwd.includes("\\") ? "\\" : "/";
  const path = await save({
    title: "Exportar a conversa em Markdown",
    defaultPath: `${t.info.cwd.replace(/[\\/]+$/, "")}${sep}${fileName(t.title || t.name)}`,
    filters: [{ name: "Markdown", extensions: ["md"] }],
  });
  if (!path) return;
  const saved = await invoke<string>("chat_export", { session: t.session, title: t.title || null, path });
  say(`Conversa exportada: ${saved}`);
}

/** Leva a conversa ao terminal: fecha o Claude do chat e abre
 * `claude --resume` num painel. */
async function chatToTerminal(): Promise<void> {
  const t = chat.active;
  if (!t?.session) return;
  if (t.state === "working" || t.state === "starting" || t.state === "needs_you") {
    say("Espere a resposta terminar (ou pare com o quadrado) antes de levar a conversa ao terminal.");
    return;
  }
  if (workspace.count >= MAX_PANES) {
    say(`Limite de ${MAX_PANES} painéis: feche um antes.`);
    return;
  }
  const session = t.session;
  await chat.drop(t);
  const view = await invoke<PaneView>("resume_history", { session });
  await workspace.add(view);
  showHome(false);
  refreshHistory(300);
}

async function closeChat(): Promise<void> {
  const t = chat.active;
  if (!t) return;
  await chat.close(t);
  chat.activate(null);
  showHome(true);
  say(`Conversa com ${t.name} encerrada. Ela fica no Histórico; abrir e mandar mensagem retoma.`);
}

/** Aba do Claude → chat: a conversa continua no chat, o painel fecha. */
async function paneToChat(id: number): Promise<void> {
  const v = workspace.view(id);
  if (v && (v.status.state === "working" || v.status.state === "starting")) {
    say("Espere o Claude deste painel terminar antes de levar a conversa ao chat.");
    return;
  }
  try {
    const session = await invoke<string>("pane_to_chat", { id });
    await chat.open(session, { ...state.choices });
    showHome(true);
    refreshHistory();
  } catch (e) {
    say(`Não foi possível abrir no chat: ${e}`);
  }
}

function wireChatTools(): void {
  const run = (f: () => Promise<void>, what: string) => () => void f().catch((e) => say(`Não foi possível ${what}: ${e}`));
  $("#chat-export").addEventListener("click", run(exportChat, "exportar"));
  $("#chat-term").addEventListener("click", run(chatToTerminal, "abrir no terminal"));
  $("#chat-close").addEventListener("click", run(closeChat, "encerrar"));
  $("#chat-teach").addEventListener("click", () => {
    const t = chat?.active;
    const name = t?.info.agent?.split(":").pop();
    if (t && name) openTeach(name, t.lastUser);
  });
  wireTeach((msg) => say(msg));
}

/** Vai à conversa do chat (clique na notificação, alerta da barra). */
function goToThread(t: Thread): void {
  chat.activate(t);
  showHome(true);
}

/** Vai ao painel do agente (clique na notificação). */
function goToPane(id: number): void {
  if (mini?.has(id)) {
    showHome(false);
    mini.focus(id);
    return;
  }
  if (!workspace.view(id)) return say("Esse agente já foi fechado.");
  showHome(false);
  workspace.focus(id);
}

/** Resposta terminada: notificação com a janela sem foco; aviso no rodapé
 * se a conversa não está à vista. */
function onChatFinished(t: Thread, summary: string): void {
  const visible = chat.active === t && !$("#home").hidden;
  if (document.hasFocus()) {
    if (!visible) say(`${t.name} terminou${t.title ? `: ${t.title}` : ""}`);
    return;
  }
  notifier.done(`${t.name} terminou`, `${t.title || "Resposta pronta"}${summary ? `\n${summary}` : ""}`, () => goToThread(t));
}

/** Pílula, dica e botão de enviar/parar conforme a conversa da tela. */
function paintComposer(): void {
  paintChips();
  paintChatTools();
  const t = chat?.active;
  const pc = $("#private-chip");
  pc.hidden = !!t;
  pc.setAttribute("aria-pressed", String(state.private));
  $("#pill-name").textContent = t ? t.name : (state.agent ?? "Claude");
  const busy = !!t && (t.state === "working" || t.state === "starting");
  $("#composer-hint").textContent = t
    ? t.state === "needs_you"
      ? `${t.name} espera sua resposta acima`
      : busy
        ? `${t.name} está respondendo · Enter manda na fila · o quadrado para`
        : "Enter envia · Shift+Enter quebra a linha"
    : `Enter começa a conversa com ${state.agent ?? "o Claude"} · Shift+Enter quebra a linha`;
  const send = $<HTMLButtonElement>("#send");
  send.innerHTML = busy ? icons.stop : icons.arrowRight;
  send.dataset.mode = busy ? "stop" : "send";
  send.setAttribute("aria-label", busy ? "Parar" : "Enviar");
  send.title = busy ? "Parar a resposta" : "Enviar (Enter)";
}

/** Escolhe com quem a mensagem da tela inicial conversa. */
function selectAgent(agent: string | null): void {
  chat.activate(null);
  state.kind = "claude";
  state.agent = agent;
  state.choices = { ...state.choices, model: loadModel(agent) };
  prefs.set("kind", "claude");
  prefs.set("agent", agent ?? "");
  renderLaunch();
  paintMineSelection();
  $<HTMLTextAreaElement>("#prompt").focus();
}

function closeMenu(): void {
  $("#launch").hidden = true;
  $("#pill-pick").setAttribute("aria-expanded", "false");
}

function wirePill(): void {
  const menu = $("#launch");
  $("#pill-pick").addEventListener("click", (e) => {
    e.stopPropagation();
    menu.hidden = !menu.hidden;
    $("#pill-pick").setAttribute("aria-expanded", String(!menu.hidden));
  });
  document.addEventListener("click", (e) => {
    if (!menu.hidden && !menu.contains(e.target as Node)) closeMenu();
  });
  $("#pill-settings").addEventListener("click", openSettings);
}

// --- Tela inicial --------------------------------------------------------
/** Tela inicial (pílula + mensagem) por cima do grid: aparece com o grid
 * vazio ou pelo "Novo chat"; some quando algo abre. */
function showHome(on: boolean): void {
  state.homeView = on;
  paintHome();
  if (on) $<HTMLTextAreaElement>("#prompt").focus();
}

function paintHome(): void {
  const n = workspace?.count ?? 0;
  const visible = state.homeView || n === 0;
  $("#home").hidden = !visible;
  // visibility, não display: o dockview mede o grid e os terminais seguem vivos.
  $("#workspace").classList.toggle("behind", visible);
  $("#layouts").hidden = visible;
  const chatting = !!chat?.active;
  $("#home").classList.toggle("chatting", chatting);
  const back = $("#home-back");
  back.hidden = n === 0 || chatting;
  back.textContent = `Voltar aos painéis (${n}) · Esc`;
  $("#new-chat").setAttribute("aria-current", String(visible));
  if (!visible) closeMenu();
}

/** Boas-vindas na abertura, sem cobrir outra janela (restaurar sessão). */
function welcomeWhenFree(): void {
  const open = document.querySelector<HTMLDialogElement>("dialog[open]");
  if (open) open.addEventListener("close", welcomeWhenFree, { once: true });
  else
    window.setTimeout(async () => {
      // Acabou de atualizar: primeiro as novidades; as boas-vindas ficam para depois.
      const v = await invoke<{ version: string }>("app_info").then((i) => i.version).catch(() => "");
      if (!(v && (await maybeNews(v)))) void maybeWelcome();
    }, 400);
}

// --- Colmeia ao vivo ---------------------------------------------------------
const shortAgent = (a: string | null | undefined) => (a ? a.split(":").pop()! : null);

/** Estado de cada agente pelos painéis e conversas abertos com ele. */
function hiveData(): HiveData {
  const rank: Record<HiveState, number> = { off: 0, ready: 1, working: 2, needs_you: 3 };
  const max = (a: HiveState, b: HiveState) => (rank[b] > rank[a] ? b : a);
  const fromPane = (s: Status["state"]): HiveState => (s === "needs_you" ? "needs_you" : s === "working" || s === "starting" ? "working" : s === "exited" ? "off" : "ready");
  const fromChat = (s: ChatState): HiveState => (s === "needs_you" ? "needs_you" : s === "working" || s === "starting" ? "working" : s === "exited" ? "off" : "ready");
  let coordinator: HiveState = "off";
  const agents = state.agents.map((a) => {
    let st: HiveState = "off";
    let delegated = false;
    let open = 0;
    for (const v of allPaneViews()) {
      if (v.kind !== "claude") continue;
      if (shortAgent(v.agent) !== a.name) continue;
      const s = fromPane(v.status.state);
      if (s !== "off") open++;
      st = max(st, s);
      if (v.origin === "agent" && (s === "working" || s === "needs_you")) delegated = true;
    }
    for (const t of chat.all()) {
      if (shortAgent(t.info.agent) !== a.name) continue;
      const s = fromChat(t.state);
      if (s !== "off") open++;
      st = max(st, s);
    }
    return { name: a.name, description: a.description, state: st, delegated, open };
  });
  for (const v of workspace.views()) if (v.kind === "claude" && !v.agent) coordinator = max(coordinator, fromPane(v.status.state));
  for (const t of chat.all()) if (!t.info.agent) coordinator = max(coordinator, fromChat(t.state));
  return { coordinator, agents };
}

/** Clique num favo: vai ao que precisa de você, ao que trabalha, ou abre uma
 * conversa nova com o agente. */
function hivePick(agent: string | null): void {
  $<HTMLDialogElement>("#hive").close();
  const panes = allPaneViews().filter((v) => v.kind === "claude" && shortAgent(v.agent) === agent);
  const threads = chat.all().filter((t) => shortAgent(t.info.agent) === agent);
  const order = ["needs_you", "working", "starting", "idle"];
  const pane = [...panes].sort((a, b) => order.indexOf(a.status.state) - order.indexOf(b.status.state))[0];
  const thread = [...threads].sort((a, b) => order.indexOf(a.state) - order.indexOf(b.state))[0];
  if (thread && (thread.state === "needs_you" || !pane || pane.status.state !== "needs_you")) return goToThread(thread);
  if (pane) return goToPane(pane.id);
  selectAgent(agent);
  showHome(true);
}

function paintHiveIfOpen(): void {
  const data = workspace && chat ? hiveData() : null;
  if (!data) return;
  const busy = data.agents.filter((a) => a.state === "working" || a.state === "needs_you").length;
  $("#map-count").textContent = busy ? String(busy) : "";
  $("#map-count").dataset.alert = String(data.agents.some((a) => a.state === "needs_you"));
  if (!$<HTMLDialogElement>("#hive").open) return;
  paintHive($("#hive-map"), data, hivePick);
  $("#hive-summary").textContent = hiveSummary(data);
}

function wireHive(): void {
  const dialog = $<HTMLDialogElement>("#hive");
  $("#map-btn").addEventListener("click", () => {
    closeMenu();
    if (!dialog.open) dialog.showModal();
    paintHiveIfOpen();
  });
  $("#hive-close").addEventListener("click", () => dialog.close());
}

/** Colmeia da tela inicial: favos novos acendem com animação. */
function paintGrowthHome(): void {
  const g = { agents: state.agents.length, conversations: history.length, favorites: history.filter((h) => h.pinned).length };
  const total = favos(g).total;
  const before = Number(prefs.get("favos") ?? total);
  paintGrowth($("#growth"), g, Math.max(0, Math.min(19, total - before)));
  prefs.set("favos", String(total));
}

// --- Ajuda e notificações (Configurações) ---------------------------------
// --- Privado, ditado e lembrete de pausa ---------------------------------
function wirePrivacyAndVoice(): void {
  $("#private-chip").addEventListener("click", () => {
    state.private = !state.private;
    paintComposer();
    say(state.private ? "A próxima conversa é privada: fora do Histórico e dos custos, e some ao fechar." : "Conversa normal de novo.");
  });
  const mic = $<HTMLButtonElement>("#mic");
  // A digitação por voz (Win+H) é do Windows.
  mic.hidden = !navigator.userAgent.includes("Windows");
  mic.addEventListener("click", () => {
    const p = $<HTMLTextAreaElement>("#prompt");
    p.focus();
    p.setSelectionRange(p.value.length, p.value.length);
    invoke("voice_typing").catch((e) => say(`Ditado indisponível: ${e}`));
  });
}

/** Lembrete de pausa: conta os minutos de uso ativo (teclado ou mouse no
 * último minuto, com a janela visível). Cinco minutos sem uso contam como
 * pausa e zeram a conta. */
function wirePause(): void {
  const sel = $<HTMLSelectElement>("#pause-select");
  sel.value = prefs.get("pause") ?? "50";
  sel.addEventListener("change", () => {
    prefs.set("pause", sel.value);
    active = 0;
  });
  let last = Date.now();
  let active = 0;
  let snoozeUntil = 0;
  for (const ev of ["keydown", "pointerdown", "wheel"]) window.addEventListener(ev, () => (last = Date.now()), { passive: true, capture: true });
  const note = $("#pause-note");
  const hide = () => (note.hidden = true);
  $("#pause-ok").addEventListener("click", () => {
    active = 0;
    hide();
  });
  $("#pause-later").addEventListener("click", () => {
    snoozeUntil = Date.now() + 15 * 60_000;
    hide();
  });
  const tick = () => {
    const limit = Number(prefs.get("pause") ?? "50");
    const idle = Date.now() - last;
    if (idle >= 5 * 60_000) {
      active = 0;
      hide();
      return;
    }
    if (document.visibilityState === "visible" && idle < 60_000) active++;
    if (limit > 0 && active >= limit && Date.now() >= snoozeUntil && note.hidden) {
      $("#pause-text").textContent = `Você está há ${active} minutos seguidos por aqui. Que tal esticar as pernas e beber uma água?`;
      note.hidden = false;
    }
  };
  setInterval(tick, 60_000);
  // Para o teste: simula minutos de uso sem esperar.
  (window as unknown as { __pauseTick?: (n: number) => void }).__pauseTick = (n: number) => {
    for (let i = 0; i < n; i++) {
      last = Date.now();
      tick();
    }
  };
}

function wireHelp(): void {
  const settings = $<HTMLDialogElement>("#settings");
  $("#help-welcome").addEventListener("click", () => {
    settings.close();
    void openWelcome();
  });
  $("#help-tour").addEventListener("click", () => {
    settings.close();
    showHome(true);
    startTour(undefined, () => void openWelcome());
  });
  for (const [id, key] of [["#pref-notify-needs", "notifyNeeds"], ["#pref-notify-done", "notifyDone"], ["#pref-auto-connect", "autoConnect"]] as const) {
    const box = $<HTMLInputElement>(id);
    box.checked = prefs.on(key);
    box.addEventListener("change", () => prefs.set(key, box.checked ? "1" : "0"));
  }
}

function growPrompt(): void {
  const t = $<HTMLTextAreaElement>("#prompt");
  t.style.height = "auto";
  t.style.height = `${Math.min(t.scrollHeight, 240)}px`;
}

/** Clique no botão da caixa: com o Claude respondendo, para; senão, envia. */
async function sendOrStop(): Promise<void> {
  if ($("#send").dataset.mode === "stop") {
    await chat.stop().catch((e) => say(`Não foi possível parar: ${e}`));
    return;
  }
  await sendPrompt();
}

/** Envia o texto da caixa. Com o Claude respondendo, a mensagem entra na
 * fila dele (como no Claude Code). */
async function sendPrompt(): Promise<void> {
  const t = $<HTMLTextAreaElement>("#prompt");
  const send = $<HTMLButtonElement>("#send");
  if (send.disabled) return t.focus();
  let text = t.value.trim();
  slash.close();
  send.disabled = true;
  try {
    const { images, files } = await attachments.ready();
    if (!text && !images.length && !files.length) return t.focus();
    const found = findSensitive(text);
    if (found.length) {
      const choice = await askSensitive(found);
      if (choice === "edit") return t.focus();
      if (choice === "hide") text = redact(text, found);
    }
    const full = withFiles(text, files);
    if (chat.active) await chat.send(full, images);
    else {
      await chat.start(state.agent, state.cwd, full, images, { ...state.choices }, state.private);
      // Pasta de conversa privada não entra nas recentes.
      if (!state.private) addRecent(state.cwd);
      state.private = false;
    }
    attachments.remove({ images, files });
    t.value = "";
    growPrompt();
    showHome(true);
  } catch (e) {
    say(`Não foi possível enviar para ${chat.active?.name ?? state.agent ?? "o Claude"}: ${e}`);
  } finally {
    send.disabled = false;
    paintComposer();
  }
}

let slash: SlashMenu;
let attachments: Attachments;

/** Anexos na caixa (imagens e qualquer arquivo): Ctrl+V em qualquer ponto
 * da tela do chat, arrastar ou o botão. Nos terminais quem cuida é o painel (pane.ts). */
function wireImages(): void {
  attachments = new Attachments($("#attachments"), say);
  guardDrops();
  const attach = (files: File[]) => {
    attachments.add(files);
    $<HTMLTextAreaElement>("#prompt").focus();
  };
  document.addEventListener("paste", (e) => {
    if ($("#home").hidden || document.querySelector("dialog[open]:not(#update)")) return;
    const files = filesOf(e.clipboardData, true);
    if (!files.length) return;
    e.preventDefault();
    attach(files);
  });
  const home = $("#home");
  const mark = (on: boolean) => home.classList.toggle("dropping", on);
  home.addEventListener("dragover", (e) => {
    if (hasFiles(e.dataTransfer)) mark(true);
  });
  home.addEventListener("dragleave", (e) => {
    if (!home.contains(e.relatedTarget as Node | null)) mark(false);
  });
  home.addEventListener("drop", (e) => {
    mark(false);
    if (!hasFiles(e.dataTransfer)) return;
    e.preventDefault();
    const files = filesOf(e.dataTransfer);
    if (files.length) attach(files);
    else say("Solte arquivos, não pastas.");
  });
  const input = $<HTMLInputElement>("#attach-input");
  $("#attach").addEventListener("click", () => input.click());
  input.addEventListener("change", () => {
    attach([...(input.files ?? [])]);
    input.value = "";
  });
}

function wireHome(): void {
  const t = $<HTMLTextAreaElement>("#prompt");
  // "/" lista os comandos e skills do agente da conversa (ou o escolhido na
  // pílula, numa conversa nova).
  slash = new SlashMenu(
    t,
    $("#slash-menu"),
    () => invoke<SlashCommand[]>("chat_commands", { agent: chat.active ? chat.active.info.agent : state.agent, cwd: chat.active ? chat.active.info.cwd : state.cwd }),
    growPrompt,
  );
  $("#composer").addEventListener("submit", (e) => {
    e.preventDefault();
    void sendOrStop();
  });
  t.addEventListener("input", growPrompt);
  t.addEventListener("keydown", (e) => {
    if (slash.handleKey(e)) return;
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      void sendPrompt();
    }
  });
  $("#new-chat").addEventListener("click", () => {
    chat.activate(null);
    showHome(true);
  });
  $("#home-back").addEventListener("click", () => showHome(false));
  // Ctrl+N fora dos terminais (dentro, a tecla é do programa que roda nele).
  window.addEventListener("keydown", (e) => {
    const inTerm = (e.target as HTMLElement | null)?.closest?.(".term-host");
    if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "n" && !inTerm) {
      e.preventDefault();
      chat.activate(null);
      showHome(true);
    } else if (e.key === "Escape" && !$("#chip-menu").hidden) {
      closeChipMenu();
    } else if (e.key === "Escape" && state.homeView && workspace.count > 0 && !document.querySelector("dialog[open]")) {
      if (!$("#launch").hidden) closeMenu();
      else showHome(false);
    }
  });
}

// --- Meus agentes ------------------------------------------------------
interface AgentInfo {
  name: string;
  description: string;
}

interface MyAgents {
  dir: string | null;
  agents?: AgentInfo[];
  error?: string;
  /** Problemas da pasta que não impedem abrir (raiz_plugin, permissões). */
  avisos?: string[];
  /** Agentes achados fora de agents/ (a barra oferece trazer). */
  novos?: { name: string; rel: string }[];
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
  state.agents = info.agents ?? [];
  // Agente escolhido que sumiu da pasta: volta ao Claude sem agente.
  if (state.agent && !state.agents.some((a) => a.name === state.agent)) {
    state.agent = null;
    state.choices = { ...state.choices, model: loadModel(null) };
    prefs.set("agent", "");
  }
  const items = state.agents.map((a) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "nav-item";
    b.dataset.agent = a.name;
    b.title = a.description || a.name;
    b.innerHTML = `<span class="ico ico-accent">${icons.hexFilled}</span><span class="nav-label"></span>`;
    b.querySelector(".nav-label")!.textContent = a.name;
    // Escolhe o agente e abre a tela inicial para a primeira mensagem.
    b.addEventListener("click", () => {
      selectAgent(a.name);
      showHome(true);
    });
    return b;
  });
  $("#mine").replaceChildren(...items);
  $("#mine").hidden = items.length === 0;
  paintMineSelection();
  renderLaunch();
  paintGrowthHome();
  paintHiveIfOpen();
  const note = $("#mine-note");
  const avisos = info.avisos ?? [];
  const novos = info.novos ?? [];
  const add = $<HTMLButtonElement>("#mine-new");
  add.hidden = !novos.length || !info.dir;
  add.textContent = `+ ${novos.length} agente${novos.length === 1 ? "" : "s"} novo${novos.length === 1 ? "" : "s"}: ${novos.map((n) => n.name).join(", ")}`;
  add.title = novos.map((n) => n.rel).join("\n") + "\n\nClique para trazer para agents/ e usar.";
  note.textContent = !info.dir
    ? "Nenhuma pasta escolhida: clique em Escolher pasta dos agentes."
    : (info.error ?? (avisos.length ? `${avisos.length} aviso(s) na pasta ${basename(info.dir)}: passe o mouse` : ""));
  note.title = [info.dir ?? "", ...avisos].join("\n\n");
  $("#mine-dir-path").textContent = info.dir ?? "nenhuma";
  $("#mine-dir-path").title = info.dir ?? "";
}

function paintMineSelection(): void {
  document.querySelectorAll<HTMLElement>("#mine [data-agent]").forEach((b) => {
    b.setAttribute("aria-current", String(state.kind === "claude" && b.dataset.agent === state.agent));
  });
}

interface FolderScan {
  dir: string;
  plugin: boolean;
  agents: string[];
  novos: { name: string; rel: string }[];
  permissoes: boolean;
  pronta: boolean;
  erro: string | null;
}

async function pickAgentsDir(): Promise<void> {
  const dir = await open({ directory: true, multiple: false, title: "Escolha a pasta dos seus agentes" });
  if (typeof dir !== "string") return;
  await useAgentsDir(dir);
}

/** Usa a pasta escolhida: se já está pronta, na hora; senão mostra o que
 * falta (plugin.json, agentes fora de agents/, permissões) e prepara na hora,
 * sem apagar nem sobrescrever. Os agentes aparecem na barra assim que termina. */
async function useAgentsDir(dir: string): Promise<void> {
  const scan = await invoke<FolderScan>("scan_agents_dir", { dir });
  if (scan.pronta) {
    try {
      await invoke("set_agents_dir", { dir });
    } catch (e) {
      say(`Pasta não aceita: ${e}`);
    }
    await renderMine();
    say(`Pronto: ${scan.agents.length} agente${scan.agents.length === 1 ? "" : "s"} de ${basename(dir)}.`);
    return;
  }
  const total = scan.agents.length + scan.novos.length;
  if (!total) {
    say(`Nenhum agente em ${basename(dir)}. Um agente é um arquivo .md com um cabeçalho name/description; crie o primeiro em Editar agentes.`);
    return;
  }
  try {
    const r = await invoke<{ feito: string[]; agentes: number }>("prepare_agents_dir", { dir });
    await renderMine();
    say(`Pronto: ${r.agentes} agente${r.agentes === 1 ? "" : "s"} de ${basename(dir)}.${r.feito.length ? " Feito: " + r.feito.join("; ") + "." : ""}`);
  } catch (e) {
    say(`Não deu para preparar a pasta: ${e}`);
  }
}

function launchLabel(): string {
  if (state.kind === "claude") return state.agent ?? "Claude";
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
  wireSideResize(bar);
}

const SIDE_MIN = 200;
const SIDE_MAX = 520;

/** Arrastar a borda da barra muda a largura (guardada); duplo clique volta ao padrão. */
function wireSideResize(bar: HTMLElement): void {
  const handle = $("#side-resize");
  const apply = (w: number | null) => {
    bar.style.width = w ? `${Math.round(Math.min(SIDE_MAX, Math.max(SIDE_MIN, w)))}px` : "";
  };
  const saved = Number(prefs.get("sidebar.width"));
  if (saved) apply(saved);
  handle.addEventListener("pointerdown", (e) => {
    e.preventDefault();
    handle.setPointerCapture(e.pointerId);
    handle.classList.add("dragging");
    document.body.classList.add("resizing-side");
    const left = bar.getBoundingClientRect().left;
    const move = (ev: PointerEvent) => apply(ev.clientX - left);
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.classList.remove("dragging");
      document.body.classList.remove("resizing-side");
      prefs.set("sidebar.width", String(bar.getBoundingClientRect().width));
      window.dispatchEvent(new Event("resize"));
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up, { once: true });
    handle.addEventListener("pointercancel", up, { once: true });
  });
  handle.addEventListener("dblclick", () => {
    apply(null);
    prefs.set("sidebar.width", "");
    window.dispatchEvent(new Event("resize"));
  });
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
  btn.addEventListener("click", toggleTheme);
  // Configurações › Aparência.
  const select = $<HTMLSelectElement>("#theme-select");
  const sync = () => (select.value = chosenSkin());
  sync();
  onThemeChange(sync);
  select.addEventListener("change", () => setTheme(select.value === "system" ? null : (select.value as Skin)));

  // Modo de janela: salvo no backend e reaplicado ao abrir.
  const wmode = $<HTMLSelectElement>("#window-mode-select");
  void invoke<string>("window_mode")
    .then((m) => (wmode.value = m))
    .catch(() => undefined);
  wmode.addEventListener("change", () => void invoke("set_window_mode", { mode: wmode.value }).catch((e) => say(`Não foi possível mudar a janela: ${e}`)));
}

/** Grid vazio: quem aparece é a tela inicial (#home), por cima. */
function renderEmpty(host: HTMLElement): void {
  host.replaceChildren();
}

// --- Agentes e histórico ---------------------------------------------
/** Resumo no título do Histórico e o alerta de quem precisa de você. */
function renderAgents(): void {
  const views = allPaneViews().filter((v) => v.kind === "claude");
  const p = progress(views);
  const parts = [];
  if (p.total) parts.push(`${p.done} de ${p.total} concluído${p.total === 1 ? "" : "s"}`);
  if (p.needsYou) parts.push(`${p.needsYou} precisa${p.needsYou === 1 ? "" : "m"} de você`);
  $("#agents-summary").textContent = parts.join(" · ");

  const needing = views.filter((v) => v.status.state === "needs_you");
  const chatsNeeding = chat.all().filter((t) => t.state === "needs_you");
  const alert = $("#needs-you");
  alert.hidden = needing.length + chatsNeeding.length === 0;
  alert.replaceChildren(
    ...chatsNeeding.map((t) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "alert-item";
      b.innerHTML = `<span class="ico" data-icon="alert"></span><span class="alert-text"></span><span class="alert-go">Ir</span>`;
      b.querySelector(".alert-text")!.textContent = `${t.name}: pede permissão`;
      b.addEventListener("click", () => {
        chat.activate(t);
        showHome(true);
      });
      return b;
    }),
    ...needing.map((v) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "alert-item";
      b.innerHTML = `<span class="ico" data-icon="alert"></span><span class="alert-text"></span><span class="alert-go">Ir</span>`;
      b.querySelector(".alert-text")!.textContent = `${v.name ?? v.title}: ${statusLabel(v.status).replace("precisa de você: ", "")}`;
      b.addEventListener("click", () => focusPane(v.id));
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
  renamed: boolean;
  pinned: boolean;
  started_at: number;
  updated_at: number;
  pane: number | null;
}

let history: HistoryEntry[] = [];
let historyTimer = 0;
/** Busca digitada no Histórico. */
let historyQuery = "";
/** Conversa com o título sendo editado: o redesenho espera terminar. */
let renaming: string | null = null;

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
    paintGrowthHome();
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

/** Sem acento e minúsculo, para a busca achar "sessao" em "Sessão". */
const fold = (s: string) => s.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();

/** Uma linha por sessão: agente, título, há quanto tempo e, se aberta, o
 * estado ao vivo. As favoritas ficam no topo; o resto numa seção "Recentes"
 * que recolhe, como no Claude Code. Filtradas pela busca. */
function paintHistory(): void {
  if (renaming) return;
  const ul = $("#history");
  $("#hist-search-box").hidden = history.length < 6 && !historyQuery;
  if (history.length === 0) {
    ul.innerHTML = `<li class="history-empty">As conversas dos seus agentes aparecem aqui para retomar depois.</li>`;
    return;
  }
  const q = fold(historyQuery.trim());
  const shown = q ? history.filter((h) => fold(`${h.title ?? ""} ${h.name} ${h.agent} ${h.cwd}`).includes(q)) : history;
  if (shown.length === 0) {
    ul.innerHTML = `<li class="history-empty">Nenhuma conversa com “${esc(historyQuery.trim())}”.</li>`;
    return;
  }
  const items: HTMLElement[] = [];
  // Favoritas no topo, sem cabeçalho, como o Claude Code fixa no alto.
  for (const h of shown.filter((h) => h.pinned)) items.push(historyRow(h));
  const rest = shown.filter((h) => !h.pinned);
  if (rest.length) {
    // Com busca, tudo aberto: o que achou aparece.
    const open = !!q || folderOpen("Recentes");
    const head = document.createElement("li");
    head.className = "hist-group";
    head.dataset.group = "Recentes";
    head.dataset.open = String(open);
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "hist-folder";
    btn.setAttribute("aria-expanded", String(open));
    btn.title = open ? "Fechar Recentes" : "Abrir Recentes";
    btn.innerHTML = `<span class="hist-chev">${open ? icons.chevronDown : icons.chevronRight}</span><span class="hist-group-name"></span><span class="hist-count"></span>`;
    btn.querySelector(".hist-group-name")!.textContent = "Recentes";
    btn.querySelector(".hist-count")!.textContent = String(rest.length);
    btn.addEventListener("click", () => {
      if (q) return;
      setFolderOpen("Recentes", !folderOpen("Recentes"));
      paintHistory();
    });
    head.append(btn);
    const rows = rest.map(historyRow);
    for (const r of rows) r.hidden = !open;
    items.push(head, ...rows);
  }
  ul.replaceChildren(...items);
}

/** "Recentes" começa aberto; o que o usuário recolher fica guardado. */
function folderOpen(name: string): boolean {
  const v = prefs.get(`history.folder.${name}`);
  return v ? v === "1" : true;
}
function setFolderOpen(name: string, open: boolean): void {
  prefs.set(`history.folder.${name}`, open ? "1" : "0");
}

function esc(s: string): string {
  const d = document.createElement("div");
  d.textContent = s;
  return d.innerHTML;
}

function historyRow(h: HistoryEntry): HTMLElement {
  const view = h.pane != null ? workspace.view(h.pane) : undefined;
  const thread = chat.bySession(h.session);
  const li = document.createElement("li");
  li.className = "hist" + (view || thread ? " open" : "") + (thread && thread === chat.active ? " current" : "") + (h.pinned ? " pinned" : "") + (h.renamed ? " renamed" : "");
  li.dataset.session = h.session;
  li.innerHTML = `
    <button type="button" class="hist-pick"><span class="hist-agent"></span><span class="hist-title"></span><span class="hist-when"></span><span class="badge" aria-hidden="true"></span></button>
    <span class="hist-acts">
      <button type="button" class="hist-act hist-rename" aria-label="Renomear" title="Renomear">${icons.pencil}</button>
      <button type="button" class="hist-act hist-remove" aria-label="Tirar do histórico" title="Tirar do histórico">${icons.close}</button>
    </span>
    <button type="button" class="hist-act hist-star" aria-pressed="${h.pinned}"></button>`;
  li.querySelector(".hist-agent")!.textContent = h.name;
  li.querySelector(".hist-title")!.textContent = h.title ?? "sem mensagem";
  li.querySelector(".hist-when")!.textContent = ago(h.updated_at);
  const star = li.querySelector<HTMLButtonElement>(".hist-star")!;
  star.innerHTML = h.pinned ? icons.starFill : icons.star;
  star.title = star.ariaLabel = h.pinned ? "Tirar dos favoritos" : "Favoritar";
  const badge = li.querySelector<HTMLElement>(".badge")!;
  if (view) badge.dataset.state = view.status.state;
  else if (thread && thread.state !== "exited") badge.dataset.state = chatBadge(thread.state);
  else badge.hidden = true;
  const pick = li.querySelector<HTMLButtonElement>(".hist-pick")!;
  const where = view ? `aberta no terminal: ${shortState(view.status)}` : thread ? "aberta no chat" : "clique para continuar a conversa";
  pick.title = `${h.title ?? "Sessão sem mensagem"}\n${h.agent} · ${h.cwd}\n${new Date(h.updated_at * 1000).toLocaleString("pt-BR")} · ${where}`;
  pick.addEventListener("click", () => void openHistory(h));
  star.addEventListener("click", async () => {
    try {
      await invoke("pin_history", { session: h.session, pinned: !h.pinned });
    } catch (e) {
      say(String(e));
    }
    refreshHistory();
  });
  li.querySelector(".hist-rename")!.addEventListener("click", () => renameHistory(li, h));
  li.querySelector(".hist-remove")!.addEventListener("click", async () => {
    await invoke("forget_history", { session: h.session }).catch(() => undefined);
    refreshHistory();
  });
  return li;
}

/** Troca o título por uma caixa de texto. Enter ou sair do campo salva; Esc
 * desiste; vazio volta ao título automático (a primeira mensagem). */
function renameHistory(li: HTMLElement, h: HistoryEntry): void {
  renaming = h.session;
  const input = document.createElement("input");
  input.className = "hist-input";
  input.value = h.title ?? "";
  input.maxLength = 90;
  input.setAttribute("aria-label", "Novo título da conversa");
  input.placeholder = "Vazio volta ao título automático";
  li.classList.add("editing");
  li.querySelector(".hist-pick")!.replaceWith(input);
  input.focus();
  input.select();
  let done = false;
  const finish = async (save: boolean) => {
    if (done) return;
    done = true;
    renaming = null;
    if (save && input.value.trim() !== (h.title ?? "")) {
      try {
        await invoke("rename_history", { session: h.session, title: input.value });
      } catch (e) {
        say(String(e));
      }
    }
    refreshHistory();
  };
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") void finish(true);
    else if (e.key === "Escape") {
      e.stopPropagation();
      void finish(false);
    }
  });
  input.addEventListener("blur", () => void finish(true));
}

function wireHistorySearch(): void {
  const input = $<HTMLInputElement>("#hist-search");
  input.addEventListener("input", () => {
    historyQuery = input.value;
    paintHistory();
  });
  input.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && input.value) {
      e.stopPropagation();
      input.value = historyQuery = "";
      paintHistory();
    }
  });
}

/** Sessão aberta num terminal: vai ao painel. Senão, abre como chat (as
 * mensagens antigas aparecem e a conversa continua com --resume). */
async function openHistory(h: HistoryEntry): Promise<void> {
  if (h.pane != null && workspace.view(h.pane)) {
    showHome(false);
    return workspace.focus(h.pane);
  }
  try {
    await chat.open(h.session, { ...state.choices });
    showHome(true);
    refreshHistory();
  } catch (e) {
    say(`Não foi possível retomar ${h.name}: ${e}`);
  }
}

function chatBadge(s: ChatState): string {
  return s === "starting" ? "starting" : s === "working" ? "working" : s === "needs_you" ? "needs_you" : "idle";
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
    // Desconectar à mão desliga o "conectar sozinho": senão ele voltaria na próxima abertura.
    setAutoConnect(cmd === "mcp_connect");
    say(cmd === "mcp_connect" ? "Conectado. Abra uma sessão nova do Claude Code para usar o Colmeia." : "Desconectado do Claude Code.");
  } catch (e) {
    say(String(e));
  } finally {
    state.mcpBusy = false;
    renderConnect();
  }
}

function setAutoConnect(on: boolean): void {
  prefs.set("autoConnect", on ? "1" : "0");
  $<HTMLInputElement>("#pref-auto-connect").checked = on;
}

/** Na abertura: sem nenhum registro do Colmeia no Claude Code, registra
 * sozinho e avisa. Registro apontando para outro caminho (outra instalação)
 * fica como está: quem decide é o usuário, em Configurações. */
async function autoConnect(): Promise<void> {
  const m = state.mcp;
  if (!m || m.connected || state.mcpBusy || !prefs.on("autoConnect")) return;
  if (!(await invoke<boolean>("mcp_auto_allowed").catch(() => false))) return;
  state.mcpBusy = true;
  renderConnect();
  try {
    state.mcp = await invoke<McpStatus>("mcp_connect");
    say("Conectei o Colmeia ao seu Claude Code: numa sessão nova, ele já consegue abrir os seus agentes. Para desligar: Configurações.");
    recheckWelcome();
  } catch {
    // Sem Claude Code (ou sem login): as boas-vindas mostram o que falta.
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
  const agentViews = allPaneViews().filter((v) => v.origin === "agent");
  const p = progress(agentViews);
  card.dataset.state = m?.points_here ? "connected" : "off";
  const dot = $("#pill-dot");
  dot.dataset.state = m?.points_here ? "connected" : "off";
  dot.title = m?.points_here ? "Claude Code conectado ao Colmeia" : "Claude Code não conectado: veja Configurações";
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
  $("#count").textContent = n === 0 ? "" : `${n} painel${n === 1 ? "" : "s"}`;
}

function paintIcons(root: ParentNode = document): void {
  root.querySelectorAll<HTMLElement>("[data-icon]").forEach((el) => {
    const icon = icons[el.dataset.icon as keyof typeof icons];
    if (typeof icon === "string") el.innerHTML = icon;
  });
}

function openSettings(): void {
  closeMenu();
  $("#update-note").textContent = updateError ? `atualização automática indisponível: ${updateError}` : "";
  $<HTMLDialogElement>("#settings").showModal();
}

function wireAbout(): void {
  $("#settings-btn").addEventListener("click", openSettings);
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
// Procura de 5 em 5 minutos. Versão nova só pinta o item da barra de amarelo
// com "Nova versão disponível"; o aviso com Atualizar agora/depois abre
// quando o usuário clica nele. Nada atualiza sozinho.
const UPDATE_EVERY_MS = 5 * 60 * 1000;
let updateTimer: number | undefined;
let updateError = "";

type UpdateCheck =
  | { state: "available"; version: string; current: string; auto?: boolean }
  | { state: "snoozed"; until: number; version?: string; current?: string }
  | { state: "none" };

function scheduleUpdate(ms: number): void {
  window.clearTimeout(updateTimer);
  updateTimer = window.setTimeout(() => void checkUpdate(), Math.max(1000, ms));
}

// Consulta a release mais nova e pinta o item da versão. Adiado, volta a
// consultar quando o adiamento acaba (o selo continua amarelo).
async function checkUpdate(): Promise<UpdateCheck | null> {
  let next = UPDATE_EVERY_MS;
  let r: UpdateCheck | null = null;
  try {
    r = await invoke<UpdateCheck>("update_check");
    updateError = "";
    if (r.state === "none") closeUpdate();
    if (r.state === "snoozed") next = r.until * 1000 - Date.now();
    paintVersion(r.state === "none" ? null : (r.version ?? null), r.state === "none" ? null : (r.current ?? null));
  } catch (e) {
    updateError = String(e);
  }
  scheduleUpdate(next);
  return r;
}

/** Versão nova à espera (para o item da barra). */
let updateAvailable: { version: string; current: string } | null = null;
/** Versão em uso (de app_info). */
let appVersion = "";

/** Item acima de Custos: a versão atual e, com versão nova, "Atualizar". */
function paintVersion(version: string | null, current: string | null): void {
  updateAvailable = version && current ? { version, current } : null;
  const btn = $("#version-btn");
  // Com o selo, o nome encurta para caber inteiro na barra.
  if (appVersion) $("#version-label").textContent = updateAvailable ? `v${appVersion}` : `Colmeia v${appVersion}`;
  $("#version-badge").hidden = !updateAvailable;
  btn.dataset.update = String(!!updateAvailable);
  btn.title = updateAvailable ? `Nova versão ${updateAvailable.version}: clique para atualizar` : "Procurar atualização";
}

async function versionClick(): Promise<void> {
  if (updateAvailable) {
    const d = $<HTMLDialogElement>("#update");
    if (d.open) d.close();
    showUpdate(updateAvailable.version, updateAvailable.current);
    return;
  }
  say("Procurando atualização…");
  const r = await checkUpdate();
  if (!r) say(`Não deu para procurar atualização: ${updateError}`);
  else if (r.state === "none") say(`Você está na versão mais nova (Colmeia v${appVersion}).`);
  else {
    // checkUpdate mudou updateAvailable (o TypeScript não vê).
    const u = updateAvailable as { version: string; current: string } | null;
    if (u) showUpdate(u.version, u.current);
  }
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
        // Tenta de novo sozinho, de minuto em minuto, até os agentes terminarem.
        const retry = () =>
          window.setTimeout(async () => {
            const d = $<HTMLDialogElement>("#update");
            if (!d.open || d.dataset.force !== "1") return;
            const again = await invoke<{ busy?: unknown }>("update_now", { force: false }).catch(() => null);
            if (again?.busy) retry();
          }, 60_000);
        retry();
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
  paintHome();
  paintHiveIfOpen();
  paintComposer();
  renderAgents();
  renderConnect();
  renderFooter();
  notifier.count(progress(allPaneViews()).needsYou + chat.all().filter((t) => t.state === "needs_you").length);
}

export async function runMain(): Promise<void> {
  $("#brand-mark").innerHTML = icons.hexFilled;
  $("#agent-mark").innerHTML = icons.hex;
  paintIcons();

  notifier = new Notifier(say);
  void invoke<{ version: string; window: number }>("app_info").then((i) => {
    $("#app-version").textContent = `v${i.version}`;
    appVersion = i.version;
    paintVersion(updateAvailable?.version ?? null, updateAvailable?.current ?? null);
    notifier.setWindow(i.window);
    notifier.count(progress(allPaneViews()).needsYou);
  });
  chat = new ChatManager($("#chat-log"), $("#chat-dock"), {
    onChange: () => onChange(),
    // Cada pedido de permissão do chat avisa de novo (notificação e barra
    // de tarefas com a janela sem foco), como um painel em "precisa de você".
    onNeedsYou: (t: Thread, what: string) => {
      const id = 1_000_000 + t.info.id;
      notifier.forget(id);
      notifier.status({ id, kind: "claude", origin: "user", title: t.name, cwd: t.info.cwd, name: t.name, task: null, branch: null, status: { state: "needs_you", reason: "permission", message: what } }, () => goToThread(t));
    },
    onFinished: onChatFinished,
    modelFor: (agent) => loadModel(agent),
    say,
  }, $("#chat-to-bottom"));
  await chat.listen();
  workspace = new Workspace($("#workspace"), {
    onChange,
    renderEmpty,
    onPopout: (id) => void invoke("popout_pane", { id }).catch((e) => say(String(e))),
    onLayout: (layout) => void invoke("set_layout", { layout }).catch(() => undefined),
    onNewTab: (group) => void openPanes(1, group),
    onToChat: (id) => void paneToChat(id),
  });
  mini = new MiniColmeia($(".main"), {
    onChange,
    onClose: (id) => void invoke("close_pane", { id }).catch((e) => say(String(e))),
  });
  await new PainelNavegador($(".main")).ouvir();
  wireConfirmClose();
  wireSidebars();
  wireFolds();
  wireTheme();
  wireLayout();
  wireAbout();
  wireUpdate();
  wirePill();
  wireHome();
  wireImages();
  wireChips();
  wireChatTools();
  wireHistorySearch();
  wirePrivacyAndVoice();
  wirePause();
  wireTour();
  wireNews();
  wireWelcome({
    say,
    connect: () => mcpAction("mcp_connect"),
    conversations: () => history.length,
    openLogin: async () => {
      // spawn_pane não avisa a interface (só os painéis do MCP chegam por
      // evento): sem o add, o Claude do login rodava fora da grade.
      const view = await invoke<PaneView>("spawn_pane", { kind: "claude", shell: "", cwd: state.home, agent: null });
      await workspace.add(view);
      showHome(false);
    },
    pickAgentsDir,
    openEditor: (file?: string) => void openEditor(file),
    firstMessage: () => {
      selectAgent(state.agents[0]?.name ?? null);
      showHome(true);
      const t = $<HTMLTextAreaElement>("#prompt");
      t.value = "Olá! O que você sabe fazer?";
      growPrompt();
      t.focus();
      say("Sua primeira mensagem está pronta: é só dar Enter.");
    },
    startTour: () => {
      showHome(true);
      startTour(undefined, () => void openWelcome());
    },
  });
  wireHelp();
  wireHive();
  wireCosts();
  wireBackup(say);
  wireRoutines({
    agents: () => state.agents,
    cwd: () => state.cwd,
    say,
    notify: (title, body, go) => notifier.done(title, body, go),
    openSession: (session) => {
      const h = history.find((x) => x.session === session);
      if (h) return void openHistory(h);
      void chat
        .open(session, { ...state.choices })
        .then(() => showHome(true))
        .catch((e) => say(`Não foi possível abrir a conversa: ${e}`));
    },
  });
  wireEditor(say);
  $("#version-btn").addEventListener("click", () => void versionClick());
  $("#costs-btn").addEventListener("click", () => {
    closeMenu();
    openCosts();
  });
  const editAgents = () => {
    const settings = $<HTMLDialogElement>("#settings");
    if (settings.open) settings.close();
    void openEditor();
  };
  $("#mine-edit").addEventListener("click", editAgents);
  $("#mine-edit-2").addEventListener("click", editAgents);
  await listen("agents-changed", () => void renderMine());

  await listen<{ id: number; status: Status }>("pane-status", (e) => {
    if (mini.has(e.payload.id)) {
      mini.setStatus(e.payload.id, e.payload.status);
      const mv = mini.view(e.payload.id);
      if (mv) notifier.status(mv, () => goToPane(mv.id));
      return;
    }
    workspace.setStatus(e.payload.id, e.payload.status);
    const view = workspace.view(e.payload.id);
    if (view) notifier.status(view, () => goToPane(view.id));
  });
  await listen<PaneView>("pane-created", (e) => {
    // Só os agentes ANINHADOS (abertos por outro agente) vão para a mini-colmeia.
    // Os agentes de topo (do spawn_agents do seu Claude) seguem no grid.
    if (e.payload.nested) void mini.add(e.payload);
    else void workspace.add(e.payload);
    refreshHistory(300);
  });
  await listen<number>("pane-closed", (e) => {
    if (mini.has(e.payload)) mini.forget(e.payload);
    else workspace.forget(e.payload);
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
    else if (item.nested) void mini.add(item);
    else await workspace.add(item);
  }

  const [home, shells] = await Promise.all([
    invoke<string>("default_cwd"),
    invoke<{ shells: ShellInfo[]; default: string | null }>("list_shells"),
  ]);
  state.home = home;
  // Pasta escolhida da última vez, se ainda existir; senão a do usuário.
  const savedCwd = prefs.get("cwd");
  const [cwdOk] = savedCwd ? await invoke<boolean[]>("dirs_exist", { dirs: [savedCwd] }).catch(() => [false]) : [false];
  state.cwd = savedCwd && cwdOk ? savedCwd : home;
  state.shells = shells.shells;
  const saved = prefs.get("shell");
  state.shell = shells.shells.some((s) => s.path === saved) ? saved! : (shells.default ?? "");
  if (!state.shell) say("Nenhum shell interativo (bash, zsh, fish…) encontrado em /etc/shells.");
  renderLaunch();
  $("#mine-new").addEventListener("click", () => {
    const dir = $("#mine-dir-path").title;
    if (dir) void useAgentsDir(dir);
  });
  $("#mine-dir").addEventListener("click", () => void pickAgentsDir().catch((e) => say(`Não foi possível abrir o seletor: ${e}`)));
  $("#mine-pick").addEventListener("click", () => void pickAgentsDir().catch((e) => say(`Não foi possível abrir o seletor: ${e}`)));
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
  showHome(workspace.count === 0);
  void refreshMcp().then(autoConnect);
  if (workspace.count === 0) void offerRestore().finally(welcomeWhenFree);
  else welcomeWhenFree();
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
