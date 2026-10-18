import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { DockviewGroupPanel } from "dockview-core";
import licenses from "../THIRD_PARTY_NOTICES.txt?raw";
import { Explorer } from "./explorer";
import { icons } from "./icons";
import { Notifier } from "./notify";
import type { Env, Kind, PaneView, Profile, Status } from "./pane";
import { basename, Projects } from "./projects";
import { paintEnv, progress, statusLabel } from "./status";
import { currentTheme, onThemeChange, setTheme, type Theme } from "./theme";
import { MAX_PANES, Workspace } from "./workspace";

interface ShellInfo {
  name: string;
  path: string;
}

interface ContextInfo {
  name: string;
  env: Env;
  chosen: boolean;
  default_profile: Profile;
  profiles: Profile[];
}

interface McpStatus {
  connected: boolean;
  points_here: boolean;
  command: string | null;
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
  contexts: [] as ContextInfo[],
  kubeError: null as string | null,
  /** Cluster dos terminais abertos pela interface (null: nenhum). */
  kube: null as { context: string; profile: Profile } | null,
  /** O Azure usa o login só leitura do Colmeia (null: ainda não lido). */
  azureDedicated: null as boolean | null,
};

let msgTimer = 0;
function say(text: string): void {
  const el = $("#msg");
  el.textContent = text;
  clearTimeout(msgTimer);
  msgTimer = window.setTimeout(() => (el.textContent = ""), 7000);
}

let workspace: Workspace;
let projects: Projects;
let explorer: Explorer;
let notifier: Notifier;

/** Abre `n` terminais do tipo escolhido; com `group`, como abas dele. */
async function openPanes(n: number, group?: DockviewGroupPanel): Promise<number> {
  const cwd = projects.active ?? state.home;
  let opened = 0;
  for (let i = 0; i < n; i++) {
    if (workspace.count >= MAX_PANES) break;
    try {
      const view = await invoke<PaneView>("spawn_pane", { kind: state.kind, shell: state.shell, cwd, kube: state.kube });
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
    if (shell) {
      b.dataset.shell = shell.path;
      b.title = shell.path;
    }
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
  for (const side of ["left", "right"] as const) {
    const bar = $(`#sidebar-${side}`);
    const btn = $(`#toggle-${side}`);
    const where = side === "left" ? "da esquerda" : "da direita";
    const show = (visible: boolean) => {
      bar.hidden = !visible;
      btn.setAttribute("aria-pressed", String(visible));
      btn.title = `${visible ? "Ocultar" : "Mostrar"} a barra ${where}`;
      prefs.set(`sidebar.${side}`, visible ? "" : "hidden");
    };
    show(prefs.get(`sidebar.${side}`) !== "hidden");
    btn.addEventListener("click", () => show(bar.hidden !== false));
  }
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

// --- Cluster -----------------------------------------------------------
const PROFILE_LABEL: Record<Profile, string> = {
  leitura: "Leitura",
  aprovacao: "Aprovação",
  livre: "Livre",
};

const PROFILE_HINT: Record<Profile, string> = {
  leitura: "Claude só roda comandos de leitura; o que altera o cluster é bloqueado sem perguntar.",
  aprovacao: "Leitura livre; o que altera o cluster pede a sua aprovação.",
  livre: "Sem restrição de comandos, só o contexto fixo.",
};

async function loadContexts(): Promise<void> {
  const r = await invoke<{ contexts: ContextInfo[]; error: string | null }>("kube_contexts").catch((e) => ({ contexts: [], error: String(e) }));
  state.contexts = r.contexts;
  state.kubeError = r.error;
  const saved = prefs.get("kube.context");
  const ctx = state.contexts.find((c) => c.name === (state.kube?.context ?? saved));
  if (!ctx) state.kube = null;
  else {
    const p = (state.kube?.profile ?? prefs.get("kube.profile")) as Profile | null;
    state.kube = { context: ctx.name, profile: p && ctx.profiles.includes(p) ? p : ctx.default_profile };
  }
  renderKube();
}

function renderKube(): void {
  const select = $<HTMLSelectElement>("#kube-context");
  const none = new Option("Nenhum (sem cluster)", "");
  select.replaceChildren(none, ...state.contexts.map((c) => new Option(`${c.name} · ${c.env.toUpperCase()}`, c.name)));
  select.value = state.kube?.context ?? "";
  const ctx = state.contexts.find((c) => c.name === state.kube?.context);
  $("#kube-row").hidden = !ctx;
  const hint = $("#kube-hint");
  renderOps();
  if (!ctx || !state.kube) {
    hint.textContent = state.kubeError && state.contexts.length === 0 ? state.kubeError : "";
    delete hint.dataset.env;
    return;
  }
  $<HTMLSelectElement>("#kube-env").value = ctx.env;
  const profile = $<HTMLSelectElement>("#kube-profile");
  profile.replaceChildren(...ctx.profiles.map((p) => new Option(PROFILE_LABEL[p], p)));
  profile.value = state.kube.profile;
  const where = ctx.chosen ? "" : " (pelo nome; desconhecido conta como PROD)";
  hint.textContent = `Terminais novos ficam presos a ${ctx.name}${where}. ${PROFILE_HINT[state.kube.profile]}`;
  hint.dataset.env = ctx.env;
}

// --- Operação (playbooks) ------------------------------------------------
type PlaybookReq =
  | { kind: "auditar" }
  | { kind: "incidente"; sintoma: string }
  | { kind: "comparar"; outro: string }
  | { kind: "certificados" }
  | { kind: "azure" };

async function runPlaybook(pb: PlaybookReq): Promise<void> {
  // O do Azure usa a assinatura padrão do az, não um cluster.
  if (!state.kube && pb.kind !== "azure") {
    say("Escolha um cluster na seção Cluster.");
    return;
  }
  try {
    const context = pb.kind === "azure" ? "" : state.kube!.context;
    const view = await invoke<PaneView>("run_playbook", { playbook: pb, context, cwd: projects.active ?? state.home });
    await workspace.add(view);
    say(`Playbook aberto: ${view.name ?? view.title}. Os agentes que ele abrir são só de leitura.`);
  } catch (e) {
    say(`Não foi possível abrir o playbook: ${e}`);
  }
}

function renderOps(): void {
  const ctx = state.kube?.context;
  document.querySelectorAll<HTMLButtonElement>("#playbooks [data-pb]").forEach((b) => (b.disabled = !ctx && !("semCluster" in b.dataset)));
  const others = state.contexts.filter((c) => c.name !== ctx);
  $<HTMLSelectElement>("#pb-outro").replaceChildren(...others.map((c) => new Option(`${c.name} · ${c.env.toUpperCase()}`, c.name)));
  const azureLogin =
    state.azureDedicated === true
      ? "Auditar Azure usa o login só leitura do Colmeia."
      : "Auditar Azure usa o seu az login (para um login só leitura: colmeia-cli azure-leitura login).";
  $("#ops-hint").textContent = ctx
    ? `Abre um Claude que coordena agentes só de leitura em ${ctx}; ele mesmo não toca no cluster.`
    : state.contexts.length
      ? `Escolha um cluster acima para usar os playbooks. ${azureLogin}`
      : `Nenhum contexto do kubectl encontrado. ${azureLogin}`;
  if (!ctx) {
    $("#pb-incidente").hidden = true;
    $("#pb-comparar").hidden = true;
  }
  workspace?.refreshEmpty();
}

function wireOps(): void {
  document.querySelectorAll<HTMLButtonElement>("#playbooks [data-pb]").forEach((b) =>
    b.addEventListener("click", () => {
      const kind = b.dataset.pb!;
      // Incidente e comparação pedem um dado antes; os outros abrem direto.
      $("#pb-incidente").hidden = kind !== "incidente";
      $("#pb-comparar").hidden = kind !== "comparar";
      if (kind === "incidente") $<HTMLInputElement>("#pb-incidente input").focus();
      else if (kind === "comparar" && !$<HTMLSelectElement>("#pb-outro").options.length) say("Só há um contexto no kubeconfig: nada a comparar.");
      else if (kind === "auditar" || kind === "certificados" || kind === "azure") void runPlaybook({ kind });
    }),
  );
  $<HTMLFormElement>("#pb-incidente").addEventListener("submit", (e) => {
    e.preventDefault();
    const input = $<HTMLInputElement>("#pb-incidente input");
    if (!input.value.trim()) return;
    void runPlaybook({ kind: "incidente", sintoma: input.value.trim() });
    input.value = "";
    $("#pb-incidente").hidden = true;
  });
  $<HTMLFormElement>("#pb-comparar").addEventListener("submit", (e) => {
    e.preventDefault();
    const outro = $<HTMLSelectElement>("#pb-outro").value;
    if (!outro) return;
    void runPlaybook({ kind: "comparar", outro });
    $("#pb-comparar").hidden = true;
  });
}

/** Tela vazia: o que fazer primeiro, já com o cluster escolhido. */
function renderEmpty(host: HTMLElement): void {
  const ctx = state.contexts.find((c) => c.name === state.kube?.context);
  host.innerHTML = `
    <div class="empty-mark">${icons.hex}</div>
    <h2 class="empty-title">Operação de Kubernetes com agentes</h2>
    <p class="empty-sub"></p>
    <div class="empty-actions"></div>`;
  const sub = host.querySelector(".empty-sub")!;
  const actions = host.querySelector(".empty-actions")!;
  const button = (label: string, icon: string, primary: boolean, run: () => void) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = primary ? "btn-primary" : "btn";
    b.innerHTML = `${icon}<span></span>`;
    b.querySelector("span")!.textContent = label;
    b.addEventListener("click", run);
    return b;
  };
  if (ctx) {
    sub.innerHTML = `Cluster <span class="env-tag"></span> <strong></strong>: escolha um playbook ou abra um terminal preso a ele.`;
    const tag = sub.querySelector<HTMLElement>(".env-tag")!;
    tag.textContent = ctx.env.toUpperCase();
    tag.dataset.env = ctx.env;
    sub.querySelector("strong")!.textContent = ctx.name;
    actions.append(
      button("Auditar cluster", icons.shield, true, () => void runPlaybook({ kind: "auditar" })),
      button("Investigar incidente", icons.search, false, () => {
        $("#pb-incidente").hidden = false;
        $("#pb-comparar").hidden = true;
        $<HTMLInputElement>("#pb-incidente input").focus();
      }),
      button("Novo terminal", icons.plus, false, () => void openPanes(1)),
    );
  } else {
    sub.textContent = state.contexts.length
      ? "Escolha um cluster na barra lateral (seção Cluster) para auditar, investigar ou abrir agentes presos a ele."
      : "Nenhum contexto do kubectl encontrado. Você ainda pode abrir terminais e agentes sem cluster.";
    actions.append(button("Novo terminal", icons.plus, true, () => void openPanes(1)));
  }
}

function wireKube(): void {
  const select = $<HTMLSelectElement>("#kube-context");
  // A lista pode mudar fora do app (kubectl config); relê ao abrir.
  select.addEventListener("focus", () => void loadContexts());
  select.addEventListener("change", () => {
    const ctx = state.contexts.find((c) => c.name === select.value);
    state.kube = ctx ? { context: ctx.name, profile: ctx.default_profile } : null;
    prefs.set("kube.context", ctx?.name ?? "");
    prefs.set("kube.profile", state.kube?.profile ?? "");
    renderKube();
  });
  $<HTMLSelectElement>("#kube-profile").addEventListener("change", (e) => {
    if (!state.kube) return;
    state.kube.profile = (e.target as HTMLSelectElement).value as Profile;
    prefs.set("kube.profile", state.kube.profile);
    renderKube();
  });
  $<HTMLSelectElement>("#kube-env").addEventListener("change", async (e) => {
    if (!state.kube) return;
    const env = (e.target as HTMLSelectElement).value as Env;
    try {
      await invoke("set_context_env", { context: state.kube.context, env });
      // Ambiente novo, perfil padrão dele: o recarregar escolhe pelo
      // contexto salvo e, sem perfil salvo, usa o padrão.
      prefs.set("kube.context", state.kube.context);
      prefs.set("kube.profile", "");
      state.kube = null;
      await loadContexts();
      say(`${select.value} agora é ${env.toUpperCase()}.`);
    } catch (err) {
      say(`Não foi possível salvar o ambiente: ${err}`);
    }
  });
  $("#audit-log").addEventListener("click", () =>
    void invoke<string>("open_audit_dir").then((d) => say(`Registro de auditoria: ${d}`)).catch((e) => say(String(e))),
  );
}

/** Alerta de arquivos com cara de credencial nas pastas dos Claudes abertos. */
function renderCredentials(): void {
  const byDir = new Map<string, string[]>();
  for (const v of workspace.views()) {
    if (v.kind === "claude" && v.credentials.length) byDir.set(v.cwd, v.credentials);
  }
  const el = $("#cred-alert");
  el.hidden = byDir.size === 0;
  el.replaceChildren(
    ...[...byDir].map(([dir, files]) => {
      const p = document.createElement("div");
      p.innerHTML = `<strong>Credenciais na pasta</strong> <code></code>: <span></span>. Os agentes podem ler esses arquivos; tire-os da pasta antes de apontar a ambientes reais.`;
      p.querySelector("code")!.textContent = basename(dir);
      p.querySelector("code")!.title = dir;
      p.querySelector("span")!.textContent = files.join(", ");
      return p;
    }),
  );
}

// --- Agentes -----------------------------------------------------------
function renderAgents(): void {
  const views = workspace.views().filter((v) => v.kind === "claude");
  $("#agents-group").hidden = views.length === 0;
  const p = progress(views);
  const parts = [`${p.done} de ${p.total} concluído${p.total === 1 ? "" : "s"}`];
  if (p.needsYou) parts.push(`${p.needsYou} precisa${p.needsYou === 1 ? "" : "m"} de você`);
  $("#agents-summary").textContent = views.length ? parts.join(" · ") : "";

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

  $("#agents").replaceChildren(
    ...views.map((v) => {
      const li = document.createElement("li");
      li.innerHTML = `<button type="button" class="agent-row"><span class="badge" aria-hidden="true"></span><span class="env-tag"></span><span class="agent-name"></span><span class="agent-state"></span></button>`;
      li.querySelector<HTMLElement>(".badge")!.dataset.state = v.status.state;
      paintEnv(li.querySelector<HTMLElement>(".env-tag")!, li, v);
      li.querySelector(".agent-name")!.textContent = v.name ?? v.title;
      li.querySelector(".agent-state")!.textContent = shortState(v.status);
      li.querySelector<HTMLButtonElement>(".agent-row")!.title = v.task ?? v.title;
      li.querySelector("button")!.addEventListener("click", () => workspace.focus(v.id));
      return li;
    }),
  );
  paintIcons($("#agents-group"));
}

function shortState(s: Status): string {
  return s.state === "needs_you" ? "precisa de você" : statusLabel(s).replace(/ \(.*\)$/, "");
}

// --- Projetos ----------------------------------------------------------
function renderProjects(): void {
  const ul = $("#projects");
  const active = projects.active;
  $("#explorer").hidden = !active;
  $("#explorer-title").textContent = active ? basename(active) : "";
  $("#explorer-title").title = active ?? "";
  explorer?.setRoot(active);
  if (projects.all.length === 0) {
    ul.innerHTML = `<li class="projects-empty"><button type="button" class="btn" id="open-project-empty">${icons.folder}<span>Abrir projeto</span></button></li>`;
    $("#open-project-empty").addEventListener("click", () => void projects.pick().catch((e) => say(`Não foi possível abrir o seletor: ${e}`)));
  } else {
    ul.replaceChildren(
      ...projects.all.map((path) => {
        const li = document.createElement("li");
        li.className = "project" + (path === projects.active ? " active" : "");
        li.innerHTML = `
          <button type="button" class="project-pick"><span class="ico" data-icon="folder"></span><span class="project-name"></span></button>
          <button type="button" class="project-remove" aria-label="Remover da lista">${icons.close}</button>`;
        const pick = li.querySelector<HTMLButtonElement>(".project-pick")!;
        pick.title = path;
        li.querySelector(".project-name")!.textContent = basename(path);
        pick.addEventListener("click", () => projects.select(path === projects.active ? null : path));
        li.querySelector(".project-remove")!.addEventListener("click", () => projects.remove(path));
        return li;
      }),
    );
  }
  paintIcons(ul);
  renderFooter();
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
  const active = projects.active;
  $("#where").textContent = active ? basename(active) : "Pasta pessoal (~)";
  $("#where").title = active ?? state.home;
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
    dialog.showModal();
  });
}

function onChange(): void {
  renderAgents();
  renderCredentials();
  renderConnect();
  renderFooter();
  notifier.count(progress(workspace.views()).needsYou);
}

export async function runMain(): Promise<void> {
  $("#brand-mark").innerHTML = icons.hexFilled;
  $("#agent-mark").innerHTML = icons.hex;
  paintIcons();

  notifier = new Notifier(say);
  explorer = new Explorer($("#explorer-tree"), say);
  $("#explorer-refresh").addEventListener("click", () => void explorer.refresh());
  $("#explorer-editor").addEventListener("click", () => void explorer.openInEditor());
  projects = new Projects(() => renderProjects());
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
  wireKube();
  wireOps();
  wireAbout();
  $("#add-project").addEventListener("click", () => void projects.pick().catch((e) => say(`Não foi possível abrir o seletor: ${e}`)));

  await listen<{ id: number; status: Status }>("pane-status", (e) => {
    workspace.setStatus(e.payload.id, e.payload.status);
    const view = workspace.view(e.payload.id);
    if (view) notifier.status(view);
  });
  await listen<PaneView>("pane-created", (e) => void workspace.add(e.payload));
  await listen<number>("pane-closed", (e) => {
    workspace.forget(e.payload);
    notifier.forget(e.payload);
  });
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
  renderProjects();
  onChange();
  void refreshMcp();
  void loadContexts();
  void invoke<{ dedicado: boolean }>("azure_login")
    .then((r) => {
      state.azureDedicated = r.dedicado;
      renderOps();
    })
    .catch(() => undefined);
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
