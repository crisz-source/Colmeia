import { invoke } from "@tauri-apps/api/core";
import { icons } from "./icons";
import type { Launch } from "./pane";
import { basename, Projects } from "./projects";
import { MAX_PANES, Workspace } from "./workspace";
import "./styles.css";

type Kind = Launch["kind"];
interface ShellInfo {
  name: string;
  path: string;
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
  kind: (prefs.get("kind") as Kind | null) ?? "claude",
  custom: prefs.get("custom") ?? "",
};

let msgTimer = 0;
function say(text: string): void {
  const el = $("#msg");
  el.textContent = text;
  clearTimeout(msgTimer);
  msgTimer = window.setTimeout(() => (el.textContent = ""), 6000);
}

function currentLaunch(): Launch | null {
  if (state.kind !== "custom") return { kind: state.kind };
  const command = state.custom.trim();
  if (!command) {
    say("Escreva o comando personalizado antes de abrir.");
    $("#custom-cmd").focus();
    return null;
  }
  return { kind: "custom", command };
}

function launchTitle(launch: Launch, cwd: string): string {
  const what = launch.kind === "claude" ? "Claude" : launch.kind === "shell" ? basename(state.shell) : launch.command;
  return `${what} · ${cwd === state.home ? "~" : basename(cwd)}`;
}

const projects = new Projects(() => renderProjects());
const workspace = new Workspace($("#workspace"), () => void openPanes(1), () => renderFooter());

async function openPanes(n: number): Promise<void> {
  const launch = currentLaunch();
  if (!launch) return;
  const cwd = projects.active ?? state.home;
  const opened = await workspace.open(n, launchTitle(launch, cwd), { launch, shell: state.shell, cwd });
  if (opened < n) say(`Limite de ${MAX_PANES} painéis: ${opened === 0 ? "nenhum aberto" : `abri ${opened} de ${n}`}.`);
}

// --- Shell -------------------------------------------------------------
function renderShells(): void {
  const host = $("#shells");
  host.replaceChildren(
    ...state.shells.map((s) => {
      const b = document.createElement("button");
      b.type = "button";
      b.setAttribute("role", "radio");
      b.setAttribute("aria-checked", String(s.path === state.shell));
      b.title = s.path;
      b.textContent = s.name;
      b.addEventListener("click", () => {
        state.shell = s.path;
        prefs.set("shell", s.path);
        renderShells();
      });
      return b;
    }),
  );
}

// --- Abrir -------------------------------------------------------------
function renderLaunch(): void {
  document.querySelectorAll<HTMLButtonElement>("#launch [data-kind]").forEach((b) => {
    b.setAttribute("aria-checked", String(b.dataset.kind === state.kind));
  });
  const input = $<HTMLInputElement>("#custom-cmd");
  input.hidden = state.kind !== "custom";
  if (input.value !== state.custom) input.value = state.custom;
}

// Clicar escolhe o tipo (usado pelos presets) e já abre um terminal dele.
document.querySelectorAll<HTMLButtonElement>("#launch [data-kind]").forEach((b) =>
  b.addEventListener("click", () => {
    state.kind = b.dataset.kind as Kind;
    prefs.set("kind", state.kind);
    renderLaunch();
    if (state.kind === "custom" && !state.custom.trim()) {
      $("#custom-cmd").focus();
      return;
    }
    void openPanes(1);
  }),
);
const customInput = $<HTMLInputElement>("#custom-cmd");
customInput.addEventListener("input", () => {
  state.custom = customInput.value;
  prefs.set("custom", state.custom);
});
customInput.addEventListener("keydown", (e) => {
  if (e.key === "Enter") void openPanes(1);
});

// --- Layout ------------------------------------------------------------
document.querySelectorAll<HTMLButtonElement>("#layouts [data-n]").forEach((b) => {
  const n = Number(b.dataset.n);
  b.innerHTML = icons.grid(n);
  b.addEventListener("click", () => {
    const target = n * n;
    const missing = target - workspace.count;
    // Preset só completa o grid; nunca fecha painel aberto.
    if (missing <= 0) {
      say(`Já há ${workspace.count} painéis abertos. Feche alguns para usar um grid menor.`);
      return;
    }
    void openPanes(missing);
  });
});

// --- Central -----------------------------------------------------------
$("#clear-all").addEventListener("click", () => {
  // Ctrl+L: limpa a tela no shell e redesenha no Claude, sem apagar nada digitado.
  const n = workspace.broadcast("\x0c");
  say(n ? `Limpei ${n} painel(is).` : "Nenhum painel ativo.");
});
$<HTMLFormElement>("#broadcast").addEventListener("submit", (e) => {
  e.preventDefault();
  const input = (e.target as HTMLFormElement).elements.namedItem("text") as HTMLInputElement;
  const text = input.value;
  if (!text.trim()) return;
  const n = workspace.broadcast(text + "\r");
  say(n ? `Enviado a ${n} painel(is).` : "Nenhum painel ativo.");
  if (n) input.value = "";
});

// --- Projetos ----------------------------------------------------------
function renderProjects(): void {
  const ul = $("#projects");
  if (projects.all.length === 0) {
    ul.innerHTML = `<li class="projects-empty">Nenhuma pasta ainda. Clique em + para adicionar.</li>`;
  } else {
    ul.replaceChildren(
      ...projects.all.map((path) => {
        const li = document.createElement("li");
        li.className = "project" + (path === projects.active ? " active" : "");
        li.innerHTML = `
          <button type="button" class="project-pick" title=""><span class="ico" data-icon="folder"></span><span class="project-name"></span></button>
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
$("#add-project").addEventListener("click", () => void projects.pick().catch((e) => say(`Não foi possível abrir o seletor: ${e}`)));

// --- Rodapé ------------------------------------------------------------
function renderFooter(): void {
  const active = projects.active;
  $("#where").textContent = active ? basename(active) : "Pasta pessoal (~)";
  $("#where").title = active ?? state.home;
  const total = workspace.count;
  const live = workspace.liveCount;
  $("#count").textContent = total === 0 ? "" : live === total ? `${total} painel(is)` : `${live}/${total} ativos`;
}

function paintIcons(root: ParentNode = document): void {
  root.querySelectorAll<HTMLElement>("[data-icon]").forEach((el) => {
    const icon = icons[el.dataset.icon as keyof typeof icons];
    if (typeof icon === "string") el.innerHTML = icon;
  });
}

async function boot(): Promise<void> {
  $("#brand-mark").innerHTML = icons.hexFilled;
  $("#agent-mark").innerHTML = icons.hex;
  paintIcons();
  const [home, shells] = await Promise.all([
    invoke<string>("default_cwd"),
    invoke<{ shells: ShellInfo[]; default: string | null }>("list_shells"),
  ]);
  state.home = home;
  state.shells = shells.shells;
  const saved = prefs.get("shell");
  state.shell = shells.shells.some((s) => s.path === saved) ? saved! : (shells.default ?? "");
  if (!state.shell) say("Nenhum shell interativo (bash, zsh, fish…) encontrado em /etc/shells.");
  renderShells();
  renderLaunch();
  renderProjects();
}

void boot().catch((e) => say(String(e)));
