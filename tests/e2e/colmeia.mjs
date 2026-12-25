// Teste ponta a ponta do Colmeia: interface (WebDriver/tauri-driver) e MCP
// (o próprio `colmeia mcp`, falando JSON-RPC por stdio).
// Rodado por scripts/e2e-webdriver.sh, que prepara Xvfb, D-Bus isolado,
// XDG_RUNTIME_DIR e CLAUDE_CONFIG_DIR temporários e o Claude simulado.
import { execFileSync, execSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";

const BIN = process.env.COLMEIA_BIN;
const OUT = process.env.E2E_OUT;
const TMP = process.env.E2E_TMP;
// Plugin de agentes de teste, já configurado: desde a 0.7.0 o spawn_agents só
// abre agentes do usuário (mesmo plugin do tests/e2e/ui-windows.mjs).
const PLUGIN = join(TMP, "meus-agentes");
mkdirSync(join(PLUGIN, ".claude-plugin"), { recursive: true });
mkdirSync(join(PLUGIN, "agents"), { recursive: true });
mkdirSync(process.env.COLMEIA_DATA_DIR, { recursive: true });
writeFileSync(join(PLUGIN, ".claude-plugin", "plugin.json"), JSON.stringify({ name: "meus-agentes" }));
// Desde a meus-agentes 0.4.0 agente sem permissões não abre: um permissoes.json
// na raiz vale para todos os agentes de teste.
writeFileSync(join(PLUGIN, "permissoes.json"), JSON.stringify({ permissions: { allow: [] } }));
writeFileSync(join(PLUGIN, "agents", "auditor.md"), "---\nname: auditor\ndescription: Auditor de teste\n---\nVocê é o auditor de teste.");
writeFileSync(join(process.env.COLMEIA_DATA_DIR, "config.json"), JSON.stringify({ agents_dir: PLUGIN }));
const DRIVER = "http://127.0.0.1:4444";
// Chave fixa do W3C WebDriver para referência de elemento.
const EL = "element-6066-11e4-a52e-4f735466cecf";
// Tecla Enter no protocolo WebDriver.
const ENTER = "\uE007";

let session;
let failures = 0;
const results = [];

// ---------- WebDriver ----------
async function wd(method, path, body) {
  const res = await fetch(`${DRIVER}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: body ? JSON.stringify(body) : undefined,
  });
  const json = await res.json();
  if (!res.ok) throw new Error(`${method} ${path} → ${res.status}: ${JSON.stringify(json.value)}`);
  return json.value;
}
const s = (p) => `/session/${session}${p}`;
const find = async (css) => (await wd("POST", s("/element"), { using: "css selector", value: css }))[EL];
const click = async (css) => wd("POST", s(`/element/${await find(css)}/click`), {});
const type = async (css, text) => wd("POST", s(`/element/${await find(css)}/value`), { text });
const js = (script, ...args) => wd("POST", s("/execute/sync"), { script, args });
const shot = async (name) => writeFileSync(join(OUT, `${name}.png`), Buffer.from(await wd("GET", s("/screenshot")), "base64"));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function until(what, fn, timeoutMs = 15000) {
  const t0 = Date.now();
  let last;
  while (Date.now() - t0 < timeoutMs) {
    try {
      last = await fn();
    } catch (e) {
      last = `erro: ${e.message}`;
    }
    if (last && !String(last).startsWith("erro:")) return Date.now() - t0;
    await sleep(150);
  }
  throw new Error(`timeout esperando: ${what} (último valor: ${JSON.stringify(last)})`);
}

async function check(name, fn) {
  try {
    const detail = await fn();
    results.push(`✅ ${name}${detail ? ` — ${detail}` : ""}`);
    console.log(results.at(-1));
  } catch (e) {
    failures++;
    results.push(`❌ ${name}\n   ${e.message}`);
    console.log(results.at(-1));
    await shot(`falha-${name.replace(/\W+/g, "-").slice(0, 60)}`).catch(() => {});
  }
}

// ---------- Leitura da interface ----------
const tabIds = () => js("return [...new Set([...document.querySelectorAll('[data-pane-tab]')].map(t => +t.dataset.paneTab))]");
const textOf = (id) => js(`return document.querySelector('[data-pane-host="${id}"] .xterm-rows')?.textContent ?? ''`);
const badgeOf = (id) => js(`return document.querySelector('[data-pane-tab="${id}"] .badge')?.dataset.state ?? null`);
const msg = () => js("return document.querySelector('#msg').textContent");
/** A mesma linha em todos os painéis do grid, pelo comando do backend. */
const sendLineToAll = async (text) => {
  for (const id of await tabIds()) await js(`return window.__TAURI_INTERNALS__.invoke("send_line", { id: ${id}, text: ${JSON.stringify(text)} }).then(() => true)`);
};
const typeInPane = async (id, text) => {
  await click(`[data-pane-host="${id}"] .xterm-screen`);
  await wd("POST", s(`/element/${await find(`[data-pane-host="${id}"] .xterm-helper-textarea`)}/value`), { text });
};
// Desde a 0.9 o app abre no chat: o menu da pílula (na tela inicial) abre
// shells; com painéis abertos, o "Novo chat" traz a tela inicial de volta.
const openShell = async () => {
  if (await js("return document.querySelector('#home').hidden")) await click("#new-chat");
  await click("#pill-pick");
  await click('#launch [data-kind="shell"]');
  await until("grid à mostra", () => js("return document.querySelector('#home').hidden"));
};
// Claude na pílula escolhe com quem o chat conversa, não abre painel: com
// ele escolhido, o "+" das abas abre um terminal do Claude (Esc volta ao grid).
const openClaude = async () => {
  await click("#new-chat");
  await click("#pill-pick");
  await click('#launch [data-kind="claude"]:not([data-agent])');
  await js("document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); return 1");
  await until("grid à mostra", () => js("return document.querySelector('#home').hidden"));
  await click(".dv-left-actions-container .tab-new-btn");
};

// ---------- Processos ----------
function appPid() {
  return execSync(`pgrep -fx '${BIN}' || true`).toString().trim().split("\n")[0];
}
function paneProcs() {
  const app = appPid();
  if (!app) return [];
  return execSync(`ps -o args= --ppid ${app} || true`).toString().trim().split("\n").filter((l) => l && !l.includes("WebKit"));
}

// ---------- Cliente MCP ----------
class Mcp {
  constructor(cwd) {
    this.proc = spawn(BIN, ["mcp"], { cwd, stdio: ["pipe", "pipe", "inherit"] });
    this.pending = new Map();
    this.next = 1;
    createInterface({ input: this.proc.stdout }).on("line", (line) => {
      const m = JSON.parse(line);
      this.pending.get(m.id)?.(m);
      this.pending.delete(m.id);
    });
  }
  request(method, params) {
    const id = this.next++;
    this.proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
    return new Promise((resolve, reject) => {
      const t = setTimeout(() => reject(new Error(`MCP ${method} sem resposta`)), 120000);
      this.pending.set(id, (m) => {
        clearTimeout(t);
        resolve(m);
      });
    });
  }
  notify(method) {
    this.proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", method }) + "\n");
  }
  async call(name, args = {}) {
    const m = await this.request("tools/call", { name, arguments: args });
    if (m.error) throw new Error(`erro JSON-RPC: ${m.error.message}`);
    return m.result;
  }
  async ok(name, args) {
    const r = await this.call(name, args);
    if (r.isError) throw new Error(`${name} falhou: ${r.content[0].text}`);
    return r.structuredContent;
  }
}

// ---------- Cenário ----------
const repo = join(TMP, "projeto");
const untrusted = join(TMP, "untrusted-pasta");
mkdirSync(repo, { recursive: true });
mkdirSync(untrusted, { recursive: true });
execFileSync("git", ["-C", repo, "init", "-q"]);
execFileSync("git", ["-C", repo, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]);

session = (await wd("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: BIN } } } })).sessionId;
const mcp = new Mcp(repo);
let userShell, userClaude, agents;

try {
  await check("abre vazio, com shells e 'não conectado'", async () => {
    await until("app carregado", () => js("return document.querySelectorAll('#launch [data-kind=shell]').length > 0"), 30000);
    // Primeiro uso: as boas-vindas abrem por cima de tudo (diálogo modal).
    await until("boas-vindas", () => js("return document.querySelector('#welcome').open"), 5000).then(
      () => click("#welcome-skip"),
      () => undefined, // já vistas numa execução anterior
    );
    await until("sem diálogo aberto", () => js("return !document.querySelector('dialog[open]')"));
    await until("tela inicial", () => js("return !document.querySelector('#home').hidden && document.querySelectorAll('[data-pane-tab]').length === 0"));
    await until("status da conexão", async () => (await js("return document.querySelector('#connect-sub').textContent")) === "não conectado");
    await shot("01-vazio");
  });

  await check("boas-vindas sem conta: 'Entrar na conta' abre o terminal do login na grade e libera a tela", async () => {
    const semConta = join(TMP, "sem-conta");
    writeFileSync(semConta, "");
    try {
      await click("#settings-btn");
      await until("Configurações", () => js("return document.querySelector('#settings').open"));
      await click("#help-welcome");
      await until("passo 1 pede login", () => js("const b = document.querySelector('#welcome-steps .wstep .btn-accent'); return b?.textContent === 'Entrar na conta'"), 20000);
      await shot("00-boas-vindas-sem-conta");
      await click("#welcome-steps .wstep .btn-accent");
      await until("boas-vindas fechou", () => js("return !document.querySelector('#welcome').open"));
      await until("terminal do login na grade", async () => (await tabIds()).length === 1);
      const id = (await tabIds())[0];
      await until("processo do Claude", () => paneProcs().length === 1);
      const r = { grade: await js("return document.querySelector('#home').hidden"), badge: await badgeOf(id), aviso: await msg() };
      if (!r.grade || r.badge === "shell" || !r.aviso.includes("Boas-vindas")) throw new Error(JSON.stringify(r));
      await shot("00b-login-na-grade");
      await click(`[data-pane-tab="${id}"] [data-act="close"]`);
      await until("aba some", async () => (await tabIds()).length === 0);
      await until("processo some", () => paneProcs().length === 0, 5000);
      return `badge ${r.badge}; "${r.aviso}"`;
    } finally {
      rmSync(semConta, { force: true });
    }
  });

  await check("Shell e Claude abrem abas com processo real; Claude ganha status", async () => {
    await openShell();
    await until("1 aba", async () => (await tabIds()).length === 1);
    userShell = (await tabIds())[0];
    await openClaude();
    await until("2 abas", async () => (await tabIds()).length === 2);
    userClaude = (await tabIds()).find((i) => i !== userShell);
    await until("2 processos", () => paneProcs().length === 2);
    await until("Claude ocioso (SessionStart)", async () => (await badgeOf(userClaude)) === "idle");
    await until("resumo dos agentes", () => js("return document.querySelector('#agents-summary').textContent.includes('de 1')"));
    return `badge shell=${await badgeOf(userShell)}, claude=${await badgeOf(userClaude)}`;
  });

  await check("preset 2×2 completa até 4, em grid de tamanhos iguais", async () => {
    await click('#layouts [data-layout="2x2"]');
    await until("4 abas", async () => (await tabIds()).length === 4);
    await sleep(400);
    const rects = await js(
      "return [...document.querySelectorAll('[data-pane-host]')].map(h => { const r = h.closest('.dv-groupview').getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)] })",
    );
    const lefts = new Set(rects.map((r) => r[0]));
    const tops = new Set(rects.map((r) => r[1]));
    const widths = rects.map((r) => r[2]);
    if (lefts.size !== 2 || tops.size !== 2) throw new Error(`não é 2×2: ${JSON.stringify(rects)}`);
    if (Math.max(...widths) - Math.min(...widths) > 4) throw new Error(`larguras desiguais: ${widths}`);
    await shot("02-grid-2x2");
    return `grupos ${JSON.stringify(rects)}`;
  });

  // "Enviar a todos" saiu da interface (2026-10-18); o envio de linha
  // (send_line, que o MCP usa) continua e é testado direto.
  await check("send_line chega aos shells e aos Claudes", async () => {
    await sendLineToAll("echo eco-$COLMEIA_PANE_ID");
    await until("eco no shell", async () => (await textOf(userShell)).includes(`eco-${userShell}`));
    await until("Claude concluiu a linha", async () => (await badgeOf(userClaude)) === "done");
  });

  await check("fechar pela aba encerra o processo", async () => {
    const before = paneProcs().length;
    const victim = (await tabIds()).find((i) => i !== userShell && i !== userClaude);
    await click(`[data-pane-tab="${victim}"] [data-act="close"]`);
    await until("aba some", async () => !(await tabIds()).includes(victim));
    await until("processo some", () => paneProcs().length === before - 1, 5000);
  });

  await check("MCP: initialize e as seis ferramentas", async () => {
    const init = await mcp.request("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "e2e", version: "0" } });
    mcp.notify("notifications/initialized");
    const list = await mcp.request("tools/list", {});
    return `${init.result.protocolVersion}; ${list.result.tools.map((t) => t.name).join(", ")}`;
  });

  await check("spawn_agents abre 3 agentes, cada um com sua tarefa", async () => {
    const r = await mcp.ok("spawn_agents", {
      agents: [
        { agent: "auditor", task: "tarefa A", name: "agente-a" },
        { agent: "auditor", task: "tarefa B PERMISSAO", name: "agente-b" },
        { agent: "auditor", task: "tarefa C", name: "agente-c" },
      ],
    });
    agents = Object.fromEntries(r.agents.map((a) => [a.name.slice(-1), a.id]));
    await until("3 abas novas", async () => {
      const ids = await tabIds();
      return ["a", "b", "c"].every((k) => ids.includes(agents[k]));
    });
    await until("tarefa no painel", async () => (await textOf(agents.a)).includes("tarefa A"));
    const titles = await js("return [...document.querySelectorAll('.ctab-title')].map(t => t.textContent)");
    return `ids ${JSON.stringify(agents)}; títulos ${titles.filter((t) => t.startsWith("agente")).join(", ")}`;
  });

  await check("wait_for_agents: dois concluídos, um precisa de você", async () => {
    const r = await mcp.ok("wait_for_agents", { ids: Object.values(agents), timeout_seconds: 30 });
    const st = Object.fromEntries(r.agents.map((a) => [a.name, a.status.state]));
    if (!r.settled) throw new Error(`não assentou: ${JSON.stringify(st)}`);
    if (st["agente-a"] !== "done" || st["agente-c"] !== "done" || st["agente-b"] !== "needs_you") throw new Error(JSON.stringify(st));
    if (r.needs_you[0] !== agents.b) throw new Error(`needs_you: ${r.needs_you}`);
    return JSON.stringify(st);
  });

  await check("barra lateral mostra progresso e o alerta 'precisa de você'", async () => {
    await until("alerta", () => js("return !document.querySelector('#needs-you').hidden"));
    const summary = await js("return document.querySelector('#agents-summary').textContent");
    const alert = await js("return document.querySelector('.alert-text').textContent");
    if (!summary.includes("1 precisa de você")) throw new Error(summary);
    if (!alert.includes("agente-b") || !alert.includes("permissão")) throw new Error(alert);
    if ((await badgeOf(agents.b)) !== "needs_you") throw new Error(`badge ${await badgeOf(agents.b)}`);
    await shot("03-precisa-de-voce");
    return `"${summary}" / "${alert}"`;
  });

  await check("'Ir' leva ao painel, e só o usuário responde", async () => {
    await click(".alert-item");
    await until("aba do agente-b ativa", () => js(`return !!document.querySelector('.dv-active-tab [data-pane-tab="${agents.b}"]')`));
    await typeInPane(agents.b, ENTER);
    // "Precisa de você" conta como assentado: espera sair dele antes do wait.
    await until("agente-b voltou a trabalhar", async () => (await badgeOf(agents.b)) !== "needs_you");
    const r = await mcp.ok("wait_for_agents", { ids: [agents.b], timeout_seconds: 20 });
    if (r.agents[0].status.state !== "done") throw new Error(JSON.stringify(r.agents[0].status));
    await until("alerta some", () => js("return document.querySelector('#needs-you').hidden"));
  });

  await check("read_agent_result devolve a resposta final do agente", async () => {
    const r = await mcp.ok("read_agent_result", { id: agents.b });
    if (r.result !== "feito: tarefa B PERMISSAO") throw new Error(JSON.stringify(r));
    return `"${r.result}"`;
  });

  await check("send_to_agent manda nova instrução", async () => {
    await mcp.ok("send_to_agent", { id: agents.a, text: "mais uma coisa" });
    await until("agente-a trabalhando de novo", async () => (await mcp.ok("read_agent_result", { id: agents.a })).result === "feito: mais uma coisa", 20000);
  });

  await check("MCP não controla terminal aberto pelo usuário", async () => {
    const r = await mcp.call("read_agent_result", { id: userShell });
    if (!r.isError || !r.content[0].text.includes("não foi aberto pelo MCP")) throw new Error(JSON.stringify(r));
    const w = await mcp.call("send_to_agent", { id: userClaude, text: "x" });
    if (!w.isError) throw new Error("send_to_agent aceitou o Claude do usuário");
    return r.content[0].text;
  });

  await check("close_agent fecha o painel do agente", async () => {
    await mcp.ok("close_agent", { id: agents.c });
    await until("aba some", async () => !(await tabIds()).includes(agents.c));
    const l = await mcp.ok("list_agents");
    if (l.agents.some((a) => a.id === agents.c)) throw new Error("ainda listado");
  });

  await check("worktree=true dá a cada agente seu próprio branch", async () => {
    const r = await mcp.ok("spawn_agents", { agents: [{ agent: "auditor", task: "tarefa wt", name: "wt-teste" }], worktree: true, cwd: repo });
    const a = r.agents[0];
    const branches = execFileSync("git", ["-C", repo, "branch", "--list", "colmeia/*"]).toString();
    if (!branches.includes("colmeia/wt-teste") || !existsSync(join(a.cwd, ".git"))) throw new Error(`${branches} ${a.cwd}`);
    await mcp.ok("wait_for_agents", { ids: [a.id], timeout_seconds: 20 });
    await mcp.ok("close_agent", { id: a.id });
    return `${a.branch} em ${a.cwd}`;
  });

  await check("diálogo de confiança: precisa de você até o usuário responder", async () => {
    const r = await mcp.ok("spawn_agents", { agents: [{ agent: "auditor", task: "tarefa T", name: "confianca" }], cwd: untrusted });
    const id = r.agents[0].id;
    const w = await mcp.ok("wait_for_agents", { ids: [id], timeout_seconds: 15 });
    const st = w.agents[0].status;
    if (st.state !== "needs_you" || st.reason !== "trust") throw new Error(JSON.stringify(st));
    await until("alerta de confiança", async () => (await js("return document.querySelector('.alert-text')?.textContent ?? ''")).includes("confiar na pasta"));
    await typeInPane(id, ENTER);
    await until("saiu do diálogo", async () => (await badgeOf(id)) !== "needs_you");
    const done = await mcp.ok("wait_for_agents", { ids: [id], timeout_seconds: 20 });
    if (done.agents[0].status.state !== "done") throw new Error(JSON.stringify(done.agents[0].status));
    await mcp.ok("close_agent", { id });
    return "needs_you(trust) → Enter → done";
  });

  await check("destacar em janela própria e devolver ao grid, sem perder o processo", async () => {
    const main = await wd("GET", s("/window"));
    const pid = paneProcs().length;
    await click(`[data-pane-tab="${userShell}"] [data-act="pop"]`);
    await until("2 janelas", async () => (await wd("GET", s("/window/handles"))).length === 2);
    await until("saiu do grid", async () => !(await tabIds()).includes(userShell));
    const other = (await wd("GET", s("/window/handles"))).find((h) => h !== main);
    await wd("POST", s("/window"), { handle: other });
    await until("histórico na janela nova", () => js(`return document.querySelector('.xterm-rows')?.textContent.includes('eco-${userShell}')`));
    const title = await js("return document.querySelector('.popout-title').textContent");
    await shot("04-janela-destacada");
    // Devolver destrói esta janela: clicar pelo WebDriver às vezes perde a
    // resposta ("no such window") e o teste nem volta à janela principal.
    await js("setTimeout(() => document.querySelector('#dock').click(), 0); return true");
    await wd("POST", s("/window"), { handle: main });
    await until("1 janela", async () => (await wd("GET", s("/window/handles"))).length === 1);
    await until("voltou ao grid", async () => (await tabIds()).includes(userShell));
    await until("histórico de volta", async () => (await textOf(userShell)).includes(`eco-${userShell}`));
    if (paneProcs().length !== pid) throw new Error("o processo mudou");
    return `janela "${title}"`;
  });

  await check("recarregar a interface reconstrói o grid a partir do backend", async () => {
    const before = (await tabIds()).sort();
    const r = await mcp.ok("spawn_agents", { agents: [{ agent: "auditor", task: "durante o recarregamento", name: "recarga" }] });
    // A marca some quando a página nova carrega: sem ela, a espera abaixo
    // poderia ser satisfeita pela página antiga.
    await until("aba nova na página antiga", async () => (await tabIds()).includes(r.agents[0].id));
    await js("window.__antiga = true; setTimeout(() => location.reload(), 0); return true");
    await until("página nova", () => js("return window.__antiga !== true && !!document.querySelector('#launch [data-kind=shell]')"), 20000);
    await until("grid de volta", async () => (await tabIds()).length === before.length + 1, 20000);
    const after = (await tabIds()).sort();
    if (!after.includes(r.agents[0].id)) throw new Error(`agente sumiu: ${after}`);
    await until("histórico religado", async () => (await textOf(userShell)).includes(`eco-${userShell}`));
    await mcp.ok("close_agent", { id: r.agents[0].id });
    await until("aba some", async () => !(await tabIds()).includes(r.agents[0].id));
    return `${after.length} painéis depois do reload`;
  });

  await check("conectar e desconectar do Claude Code (config temporária)", async () => {
    await click("#settings-btn"); // a conexão fica em Configurações desde a 0.9
    await until("Configurações", () => js("return document.querySelector('#settings').open"));
    await click("#connect-actions .btn-accent");
    await until("conectado", async () => (await js("return document.querySelector('#connect-title').textContent")) === "Claude conectado", 40000);
    const cfg = JSON.parse(readFileSync(join(process.env.CLAUDE_CONFIG_DIR, ".claude.json"), "utf8"));
    const entry = cfg.mcpServers?.colmeia;
    if (entry?.command !== BIN || JSON.stringify(entry.args) !== '["mcp"]') throw new Error(JSON.stringify(entry));
    await shot("05-conectado");
    await click("#connect-actions .link");
    await until("desconectado", async () => (await js("return document.querySelector('#connect-sub').textContent")) === "não conectado", 40000);
    const after = JSON.parse(readFileSync(join(process.env.CLAUDE_CONFIG_DIR, ".claude.json"), "utf8"));
    if (after.mcpServers?.colmeia) throw new Error("registro ficou");
    await click("#settings form > .btn");
    return `${entry.command} ${entry.args.join(" ")}`;
  });

  // Desde a 0.7.4 cada instância é uma janela com o seu canal (só a 1 salva
  // a sessão): a segunda fica aberta como "Colmeia 2", sem tocar na primeira.
  await check("segunda instância abre a própria janela sem derrubar a primeira", async () => {
    const second = spawn(BIN, [], { stdio: "ignore" });
    await sleep(3000);
    const code = second.exitCode;
    second.kill();
    if (!appPid()) throw new Error("a primeira morreu");
    if (code !== null) throw new Error(`a segunda saiu sozinha com ${code}`);
    return "segunda janela aberta e fechada";
  });

  await check("preset menor nunca fecha painel", async () => {
    while ((await tabIds()).length < 5) await openShell().then(() => sleep(300));
    const n = (await tabIds()).length;
    await click('#layouts [data-layout="2x2"]');
    await sleep(300);
    if ((await tabIds()).length !== n) throw new Error("fechou painel");
    return `"${await msg()}"`;
  });

  await check("backend recusa shell fora de /etc/shells", async () => {
    const err = await js(`return window.__TAURI_INTERNALS__.invoke("spawn_pane", { kind: "shell", shell: "/usr/bin/python3", cwd: "/" }).then(() => "ACEITO", (e) => String(e));`);
    if (!String(err).includes("não está entre os shells instalados")) throw new Error(err);
    return err;
  });

  await shot("06-final");

  // ---------- Sessão: fechar, reabrir, restaurar ----------
  const closeMain = () => js('window.__TAURI_INTERNALS__.invoke("plugin:window|close", { label: "main" }).catch(() => {}); return true');
  let saved;

  await check("fechar com agente trabalhando pede confirmação; cancelar mantém tudo", async () => {
    const r = await mcp.ok("spawn_agents", { agents: [{ agent: "auditor", task: "tarefa DEMORADA", name: "demorado" }] });
    await until("demorado trabalhando", async () => (await badgeOf(r.agents[0].id)) === "working");
    await closeMain();
    await until("diálogo de confirmação", () => js("return document.querySelector('#confirm-close').open"));
    const title = await js("return document.querySelector('#confirm-title').textContent");
    if (!title.includes("1 agente trabalhando")) throw new Error(title);
    await shot("07-confirmar-fechar");
    await click('#confirm-close button[value="cancel"]');
    await sleep(500);
    if (!appPid()) throw new Error("o app fechou mesmo cancelando");
    await mcp.ok("close_agent", { id: r.agents[0].id });
    return `"${title}"`;
  });

  await check("fechar salva a sessão (layout, painéis, tela dos shells, sessão do Claude)", async () => {
    await sendLineToAll("echo antes-de-fechar-$((40+2))");
    await until("eco no shell", async () => (await textOf(userShell)).includes("antes-de-fechar-42"));
    // A linha também chega aos Claudes: espera terminarem, senão o
    // fechamento pede confirmação (comportamento certo, testado acima).
    // O Enter chega aos Claudes 150 ms depois do texto: espera cada um
    // responder àquela linha, não só "não estar trabalhando" agora.
    await until("Claudes responderam", () => js(`return [...document.querySelectorAll('[data-pane-tab]')]
      .filter(t => t.querySelector('.badge').dataset.state !== 'shell')
      .every(t => document.querySelector('[data-pane-host="' + t.dataset.paneTab + '"] .xterm-rows').textContent.includes('feito: echo antes-de-fechar'))`), 20000);
    await until("nenhum agente trabalhando", () => js("return ![...document.querySelectorAll('.badge')].some(b => b.dataset.state === 'working')"), 20000);
    saved = { tabs: (await tabIds()).length, cols: await js("return new Set([...document.querySelectorAll('.dv-groupview')].map(g => Math.round(g.getBoundingClientRect().left))).size") };
    await sleep(1200); // salvamento automático do layout
    await closeMain();
    // Sem agente trabalhando, fecha direto, sem perguntar.
    await until("app fechou", () => !appPid(), 10000);
    await wd("DELETE", s("")).catch(() => {}); // o tauri-driver aceita uma sessão por vez
    const sess = JSON.parse(readFileSync(join(process.env.COLMEIA_DATA_DIR, "session.json"), "utf8"));
    const claude = sess.panes.find((p) => p.old_id === userClaude);
    if (sess.panes.length !== saved.tabs) throw new Error(`salvou ${sess.panes.length} de ${saved.tabs}`);
    if (!claude?.claude_session?.startsWith("fake-")) throw new Error(`sessão do Claude: ${JSON.stringify(claude)}`);
    if (!sess.panes.find((p) => p.old_id === userShell).history_file) throw new Error("tela do shell não salva");
    return `${sess.panes.length} painéis; Claude ${claude.claude_session}`;
  });

  await check("reabrir oferece restaurar e traz tudo de volta", async () => {
    session = (await wd("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: BIN } } } })).sessionId;
    await until("oferta de restaurar", () => js("return !document.querySelector('#restore').hidden"), 20000);
    const sub = await js("return document.querySelector('#restore-sub').textContent");
    await shot("08-oferta-restaurar");
    await click("#restore-yes");
    await until("painéis de volta", async () => (await tabIds()).length === saved.tabs, 20000);
    const ids = await tabIds();
    const texts = await Promise.all(ids.map((id) => textOf(id)));
    await until("tela do shell restaurada", async () => {
      const t = await Promise.all((await tabIds()).map((id) => textOf(id)));
      return t.some((x) => x.includes("antes-de-fechar-42") && x.includes("sessão anterior restaurada"));
    });
    await until("Claude retomado com --resume", async () => {
      const t = await Promise.all((await tabIds()).map((id) => textOf(id)));
      return t.some((x) => x.includes("Retomando sessão fake-"));
    });
    if (!paneProcs().some((l) => l.includes("--resume fake-"))) throw new Error("processo sem --resume");
    const cols = await js("return new Set([...document.querySelectorAll('.dv-groupview')].map(g => Math.round(g.getBoundingClientRect().left))).size");
    if (cols !== saved.cols) throw new Error(`layout: ${cols} colunas, antes ${saved.cols}`);
    await shot("09-restaurado");
    return `"${sub}"; ${ids.length} painéis, ${cols} colunas como antes (${texts.length} telas)`;
  });

  await check("'Começar do zero' não restaura e não pergunta de novo", async () => {
    await closeMain();
    await until("app fechou", () => !appPid(), 10000);
    await wd("DELETE", s("")).catch(() => {});
    session = (await wd("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: BIN } } } })).sessionId;
    await until("oferta de restaurar", () => js("return !document.querySelector('#restore').hidden"), 20000);
    await click("#restore-no");
    await sleep(500);
    if ((await tabIds()).length !== 0) throw new Error("restaurou mesmo assim");
    if (existsSync(join(process.env.COLMEIA_DATA_DIR, "session.json"))) throw new Error("session.json continua");
    if (!existsSync(join(process.env.COLMEIA_DATA_DIR, "session.prev.json"))) throw new Error("sem cópia em session.prev.json");
  });
} finally {
  mcp.proc.kill();
  await wd("DELETE", s("")).catch(() => {});
}

console.log(failures ? `\n${failures} falha(s). Screenshots em ${OUT}` : `\nTudo passou (${results.length}). Screenshots em ${OUT}`);
process.exit(failures ? 1 : 0);
