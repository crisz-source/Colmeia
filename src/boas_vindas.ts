// Boas-vindas: três passos para começar (Claude Code pronto, pasta dos
// agentes, primeira mensagem). Cada passo mostra ✓ ou o que falta, com um
// botão que resolve. Abre sozinha na primeira vez e quando falta o essencial.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { icons } from "./icons";
import { prefs } from "./prefs";

interface Setup {
  claude: { found: boolean; error?: string; path?: string; version?: string | null; logged_in?: boolean | null };
  git?: { found: boolean; needed: boolean };
  agents: { dir: string | null; ok: boolean; count?: number; error?: string };
  mcp: { connected: boolean; points_here: boolean };
}

export interface WelcomeCtx {
  say: (text: string) => void;
  /** Quantas conversas há no Histórico (o passo 3 fica feito com uma). */
  conversations: () => number;
  /** Abre um terminal com o `claude` (o login acontece nele). */
  openLogin: () => Promise<void>;
  /** Escolhe uma pasta de agentes que o usuário já tem. */
  pickAgentsDir: () => Promise<void>;
  /** Abre o editor num arquivo do plugin. */
  openEditor: (file?: string) => void;
  /** Fecha as boas-vindas e deixa a primeira mensagem pronta na caixa. */
  firstMessage: () => void;
  /** Começa o tour pela tela. */
  startTour: () => void;
  /** Registra o Colmeia no Claude Code (o MCP). */
  connect: () => Promise<void>;
}

const $ = <T extends HTMLElement = HTMLElement>(s: string) => document.querySelector<T>(s)!;
const INSTALL_URL = "https://docs.claude.com/pt/docs/claude-code/setup";

let ctx: WelcomeCtx;
let last: Setup | null = null;

function step(n: number, done: boolean | null, title: string, detail: string, actions: HTMLElement[]): HTMLElement {
  const li = document.createElement("li");
  li.className = "wstep";
  li.dataset.state = done === null ? "checking" : done ? "done" : "todo";
  li.innerHTML = `<span class="wstep-mark" aria-hidden="true"></span><div class="wstep-text"><div class="wstep-title"></div><div class="wstep-detail"></div></div><div class="wstep-actions"></div>`;
  li.querySelector(".wstep-mark")!.innerHTML = done ? icons.check : `<span>${n}</span>`;
  li.querySelector(".wstep-title")!.textContent = title;
  li.querySelector(".wstep-detail")!.textContent = detail;
  li.querySelector(".wstep-actions")!.append(...actions);
  li.setAttribute("aria-label", `Passo ${n}: ${title}. ${done ? "Feito." : done === null ? "Verificando." : "Falta fazer."}`);
  return li;
}

function button(label: string, primary: boolean, run: () => void | Promise<void>): HTMLButtonElement {
  const b = document.createElement("button");
  b.type = "button";
  b.className = primary ? "btn btn-accent" : "btn";
  b.textContent = label;
  b.addEventListener("click", async () => {
    b.disabled = true;
    try {
      await run();
    } finally {
      b.disabled = false;
    }
  });
  return b;
}

function paint(s: Setup | null): void {
  const list = $("#welcome-steps");
  if (!s) {
    list.replaceChildren(
      step(1, null, "Claude Code", "verificando…", []),
      step(2, null, "Seus agentes", "verificando…", []),
      step(3, null, "Primeira mensagem", "", []),
    );
    return;
  }
  // 1. Claude Code (e, no Windows, o Git) instalado e com a conta conectada.
  const c = s.claude;
  const needGit = !!s.git?.needed && !s.git.found;
  const claudeOk = c.found && !needGit && c.logged_in !== false;
  const faltam = [!c.found ? "o Claude Code" : "", needGit ? "o Git" : ""].filter(Boolean);
  const claudeDetail = faltam.length
    ? `O Colmeia roda os agentes no Claude Code, o programa da Anthropic para o computador. O app Claude de conversar não basta, mas a conta é a mesma.${s.git?.needed ? " No Windows, o Claude Code precisa também do Git." : ""} Falta${faltam.length > 1 ? "m" : ""}: ${faltam.join(" e ")}. O botão instala tudo; depois é só entrar na sua conta.`
    : c.logged_in === false
      ? `Instalado (${c.version ?? "versão desconhecida"}), mas sem conta conectada. Falta só entrar na conta.`
      : `Instalado${c.version ? ` (${c.version.replace(/\s*\(Claude Code\)/, "")})` : ""}${c.logged_in ? " e conectado à sua conta" : ""}.`;
  const login = async () => {
    await ctx.openLogin();
    // A janela é modal: aberta, ela não deixa digitar no terminal do login.
    close();
    ctx.say("No terminal que abriu: escolha a sua conta, entre pelo navegador que abrir e, se ele mostrar um código, copie e cole no terminal. Para conferir depois: Configurações, Ajuda, Boas-vindas.");
  };
  const claudeActions = faltam.length
    ? [button("Instalar tudo", true, async () => {
          try {
            const r = await invoke<{ instalado: string[] }>("install_claude");
            ctx.say(r.instalado.length ? `Instalado: ${r.instalado.join(" e ")}. Agora entre na sua conta.` : "Já estava tudo instalado.");
          } catch (e) {
            $("#welcome-ready").textContent = `Não deu para instalar sozinho: ${e}. Veja o "Passo a passo".`;
            ctx.say(`Não deu para instalar sozinho: ${e}`);
            return;
          }
          await check();
          // Instalado e sem conta: já abre o login, o único passo que sobra.
          if (last?.claude.found && last.claude.logged_in !== true) await login();
        }), button("Passo a passo", false, () => toggleTutorial(!!s.git?.needed)), button("Verificar de novo", false, check)]
    : c.logged_in === false
      ? [button("Entrar na conta", true, login), button("Verificar de novo", false, check)]
      : [];
  // Ligado ao Colmeia: o Claude Code do terminal consegue abrir os agentes daqui.
  const linked = s.mcp.points_here;
  if (claudeOk && !linked) {
    claudeActions.push(button("Conectar ao Colmeia", true, async () => {
      await ctx.connect();
      await check();
    }));
  }
  const claudeText = claudeOk
    ? `${claudeDetail} ${linked ? "Ligado ao Colmeia: ele pode abrir os seus agentes aqui." : "Falta ligar ao Colmeia, para ele poder abrir os seus agentes aqui."}`
    : claudeDetail;
  // 2. Pasta dos agentes.
  const a = s.agents;
  const agentsDetail = a.ok
    ? `${a.count} agente${a.count === 1 ? "" : "s"} em ${a.dir}.`
    : a.dir
      ? `A pasta ${a.dir} tem um problema: ${a.error ?? "desconhecido"}`
      : "Os agentes ficam numa pasta sua. Crie uma nova (já vem com um agente de exemplo) ou escolha a que você já tem.";
  const agentsActions = a.ok
    ? [button("Editar agentes", false, () => ctx.openEditor())]
    : [
        button("Criar minha colmeia", true, createColmeia),
        button(a.dir ? "Escolher outra pasta" : "Já tenho uma pasta", false, async () => {
          await ctx.pickAgentsDir();
          await check();
        }),
      ];
  // 3. Primeira mensagem.
  const talked = ctx.conversations() > 0;
  list.replaceChildren(
    step(1, claudeOk && linked, s.git?.needed ? "Claude Code e Git" : "Claude Code", claudeText, claudeActions),
    step(2, a.ok, "Seus agentes", agentsDetail, agentsActions),
    step(3, talked, "Primeira mensagem", talked ? "Você já conversou com a colmeia." : "Mande um oi para um agente e veja ele trabalhar.", talked ? [] : [button("Mandar agora", true, () => {
      close();
      ctx.firstMessage();
    })]),
  );
  const ready = claudeOk && a.ok;
  $("#welcome-ready").textContent = ready ? "Tudo pronto. Quer um passeio rápido pela tela?" : "Resolva os passos acima; dá para voltar aqui por Configurações › Ajuda.";
}

/** Tutorial para instalar à mão, se o botão não der conta. */
function toggleTutorial(windows: boolean): void {
  const old = document.querySelector("#welcome-tut");
  if (old) return old.remove();
  const ol = document.createElement("ol");
  ol.id = "welcome-tut";
  ol.className = "welcome-tut";
  const steps = [
    windows ? "Instale o Git: baixe em git-scm.com/download/win e avance com as opções padrão." : "",
    windows
      ? "Instale o Claude Code: abra o PowerShell (menu Iniciar, digite PowerShell) e cole: irm https://claude.ai/install.ps1 | iex"
      : "Instale o Claude Code: abra o Terminal e cole: curl -fsSL https://claude.ai/install.sh | bash",
    "Volte aqui e clique em Verificar de novo.",
    "Clique em Entrar na conta: no terminal que abrir, escolha a conta, entre pelo navegador e, se aparecer um código, copie e cole no terminal.",
  ].filter(Boolean);
  ol.append(
    ...steps.map((t) => {
      const li = document.createElement("li");
      li.textContent = t;
      return li;
    }),
  );
  const more = document.createElement("li");
  const a = document.createElement("button");
  a.type = "button";
  a.className = "link";
  a.textContent = "Documentação oficial da instalação";
  a.addEventListener("click", () => void invoke("open_url", { url: INSTALL_URL }));
  more.append(a);
  ol.append(more);
  $("#welcome-steps").after(ol);
}

async function createColmeia(): Promise<void> {
  const parent = await open({ directory: true, multiple: false, title: "Onde criar a pasta dos seus agentes? (uma pasta meus-agentes será criada dentro)" });
  if (typeof parent !== "string") return;
  try {
    const r = await invoke<{ dir: string; file: string }>("create_agents_dir", { parent });
    ctx.say(`Colmeia criada em ${r.dir}, com o agente assistente.`);
    await check();
    ctx.openEditor(r.file);
  } catch (e) {
    ctx.say(String(e));
  }
}

async function check(): Promise<void> {
  try {
    last = await invoke<Setup>("setup_status");
  } catch (e) {
    ctx.say(`Não foi possível verificar: ${e}`);
    return;
  }
  paint(last);
}

function close(): void {
  const d = $<HTMLDialogElement>("#welcome");
  if (d.open) d.close();
  prefs.set("welcomeDone", "1");
}

/** Abre as boas-vindas e verifica cada passo. */
export async function openWelcome(): Promise<void> {
  const d = $<HTMLDialogElement>("#welcome");
  paint(null);
  if (!d.open) d.showModal();
  await check();
}

/** Na abertura do app: mostra na primeira vez, ou se o Claude Code sumiu ou a
 * pasta dos agentes não abre (sem isso nada funciona). */
export async function maybeWelcome(): Promise<void> {
  if (!prefs.get("welcomeDone")) return openWelcome();
  try {
    last = await invoke<Setup>("setup_status");
  } catch {
    return;
  }
  if (!last.claude.found || (last.git?.needed && !last.git.found) || last.claude.logged_in === false || !last.agents.ok) await openWelcome();
}

export function wireWelcome(c: WelcomeCtx): void {
  ctx = c;
  void listen<string>("install-step", (e) => {
    $("#welcome-ready").textContent = e.payload;
    ctx.say(e.payload);
  });
  $("#welcome-mark").innerHTML = icons.hexFilled;
  $("#welcome-tour").addEventListener("click", () => {
    close();
    ctx.startTour();
  });
  $("#welcome-skip").addEventListener("click", close);
  $<HTMLDialogElement>("#welcome").addEventListener("cancel", () => prefs.set("welcomeDone", "1"));
}

/** Confere de novo se as boas-vindas estão abertas (ex.: a conexão sozinha terminou). */
export function recheckWelcome(): void {
  if ($<HTMLDialogElement>("#welcome").open) void check();
}
