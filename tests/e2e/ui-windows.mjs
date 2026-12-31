// Teste da interface no Windows (WebDriver: tauri-driver + msedgedriver),
// numa instância isolada: COLMEIA_INSTANCE, COLMEIA_DATA_DIR e
// WEBVIEW2_USER_DATA_FOLDER próprios (não toca num Colmeia aberto nem nas
// preferências dele). Roda no GitHub Actions (.github/workflows/build.yml) e
// à mão:
//
//   COLMEIA_BIN=target\debug\colmeia.exe  (com o frontend embutido:
//               npx tauri build --debug --no-bundle)
//   TAURI_DRIVER=...	auri-driver.exe   EDGE_DRIVER=...\msedgedriver.exe
//               (mesma versão do WebView2)
//   FAKE_CLAUDE=...ake_trust.exe     (rustc tests/e2e/fake_trust.rs)
//   E2E_OUT=pasta dos prints            (padrão: e2e-out)
//   node tests/e2e/ui-windows.mjs
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, openSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const need = (k) => process.env[k] || (console.error(`falta a variável ${k}`), process.exit(2));
const BIN = need("COLMEIA_BIN");
const OUT = process.env.E2E_OUT || "e2e-out";
mkdirSync(OUT, { recursive: true });
const TMP = mkdtempSync(join(tmpdir(), "colmeia-ui-"));
const DRIVER = "http://127.0.0.1:4444";
const EL = "element-6066-11e4-a52e-4f735466cecf";

const env = {
  ...process.env,
  COLMEIA_INSTANCE: "uitest",
  COLMEIA_DATA_DIR: join(TMP, "data"),
  WEBVIEW2_USER_DATA_FOLDER: join(TMP, "webview"),
  COLMEIA_CLAUDE_BIN: need("FAKE_CLAUDE"),
  // Claude simulado do chat (stream-json): rustc tests/e2e/fake_chat.rs.
  COLMEIA_CHAT_BIN: need("FAKE_CHAT"),
  // Onde o Claude falso grava os transcripts (e o Colmeia os procura).
  CLAUDE_CONFIG_DIR: join(TMP, "claude-config"),
  // A conexão sozinha mexeria no registro do MCP que os testes conferem à mão.
  COLMEIA_NO_AUTOCONNECT: "1",
  // Rotinas: nada de tarefa de verdade no Agendador do Windows de quem roda.
  COLMEIA_SEM_AGENDADOR: "1",
  // Trava de recurso: espera só 1 s (o padrão é 15 min) para o teste da rodada adiada.
  COLMEIA_RESOURCE_WAIT_S: "1",
  // Versão nova de mentira (só no build de teste), para o destaque da barra.
  COLMEIA_FAKE_UPDATE_FILE: join(TMP, "fake-update.txt"),
};
// Pasta de projeto para o chip de pasta.
const PROJ = join(TMP, "projeto-x");
// Plugin de agentes de teste, já configurado (seção Meus agentes).
const PLUGIN = join(TMP, "meus-agentes");
mkdirSync(join(PLUGIN, ".claude-plugin"), { recursive: true });
mkdirSync(join(PLUGIN, "agents"), { recursive: true });
mkdirSync(join(TMP, "data"), { recursive: true });
writeFileSync(join(PLUGIN, ".claude-plugin", "plugin.json"), JSON.stringify({ name: "meus-agentes" }));
// Desde a meus-agentes 0.4.0 agente sem permissões não abre: um permissoes.json
// na raiz vale para todos os agentes de teste.
writeFileSync(join(PLUGIN, "permissoes.json"), JSON.stringify({ permissions: { allow: [] } }));
writeFileSync(join(PLUGIN, "agents", "k8s-auditor.md"), "---\nname: k8s-auditor\ndescription: Auditor de teste\n---\nVocê é...");
writeFileSync(join(TMP, "data", "config.json"), JSON.stringify({ agents_dir: PLUGIN }));
// Uma sessão guardada de agente; o título sai da primeira mensagem do transcript.
const TRANSCRIPT = join(TMP, "sessao-k8s.jsonl");
writeFileSync(TRANSCRIPT, [
  JSON.stringify({ type: "user", isMeta: true, message: { content: "Caveat" } }),
  JSON.stringify({ type: "user", message: { content: "Audite os namespaces de HML" } }),
].join("\n"));
// Conversa longa (40 trocas), antiga: para conferir que abre no fim.
const LONGA = join(TMP, "sessao-longa.jsonl");
writeFileSync(LONGA, Array.from({ length: 40 }, (_, i) => [
  JSON.stringify({ type: "user", message: { role: "user", content: i === 0 ? "Conversa longa para rolar" : `pergunta ${i + 1}` } }),
  JSON.stringify({ type: "assistant", message: { role: "assistant", content: [{ type: "text", text: `Resposta ${i + 1}.\n\nUm parágrafo para a conversa ficar comprida e precisar de rolagem.` }] } }),
]).flat().join("\n"));
const agora = Math.floor(Date.now() / 1000);
writeFileSync(join(TMP, "data", "historico.json"), JSON.stringify([
  { session: "11111111-2222-3333-4444-555555555555", agent: "meus-agentes:k8s-auditor", cwd: TMP, transcript: TRANSCRIPT, started_at: agora - 7200, updated_at: agora - 3 * 3600 },
  { session: "66666666-7777-8888-9999-000000000000", agent: "", cwd: TMP, transcript: LONGA, started_at: agora - 5 * 86400, updated_at: agora - 5 * 86400 },
]));

// Saída do driver (e do app que ele abre) num arquivo: é o que explica um
// "session not created".
const driverLog = openSync(join(OUT, "driver.log"), "w");
const driver = spawn(need("TAURI_DRIVER"), ["--native-driver", need("EDGE_DRIVER")], { env, stdio: ["ignore", driverLog, driverLog] });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let session;
let failures = 0;
async function wd(method, path, body) {
  const res = await fetch(`${DRIVER}${path}`, { method, headers: { "content-type": "application/json" }, body: body ? JSON.stringify(body) : undefined });
  const json = await res.json();
  if (!res.ok) throw new Error(`${method} ${path} → ${res.status}: ${JSON.stringify(json.value).slice(0, 300)}`);
  return json.value;
}
const s = (p) => `/session/${session}${p}`;
const find = async (css) => (await wd("POST", s("/element"), { using: "css selector", value: css }))[EL];
const click = async (css) => wd("POST", s(`/element/${await find(css)}/click`), {});
const js = (script, ...args) => wd("POST", s("/execute/sync"), { script, args });
const jsAsync = (script, ...args) => wd("POST", s("/execute/async"), { script, args });
const shot = async (name) => writeFileSync(join(OUT, `${name}.png`), Buffer.from(await wd("GET", s("/screenshot")), "base64"));
async function until(what, fn, ms = 15000) {
  const t0 = Date.now();
  let last;
  while (Date.now() - t0 < ms) {
    try {
      last = await fn();
    } catch (e) {
      last = `erro: ${e.message}`;
    }
    if (last && !String(last).startsWith("erro:")) return last;
    await sleep(200);
  }
  throw new Error(`timeout: ${what} (último: ${JSON.stringify(last)})`);
}
async function check(name, fn) {
  try {
    const d = await fn();
    console.log(`✅ ${name}${d ? ` — ${d}` : ""}`);
  } catch (e) {
    failures++;
    console.log(`❌ ${name}\n   ${e.message}`);
    await shot(`falha-${name.replace(/\W+/g, "-").slice(0, 50)}`).catch(() => {});
    // Um diálogo aberto pela falha cobriria a tela dos testes seguintes.
    await js("document.querySelectorAll('dialog[open]').forEach(d => d.close()); const t = document.querySelector('#tour'); if (t && !t.hidden) document.querySelector('#tour-skip').click(); return 1").catch(() => {});
  }
}
const groups = () => js("return [...document.querySelectorAll('.dv-groupview')].map(g => { const r = g.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top), Math.round(r.width), g.querySelectorAll('[data-pane-tab]').length]; })");
const tabCount = () => js("return new Set([...document.querySelectorAll('[data-pane-tab]')].map(t => t.dataset.paneTab)).size");
// Digita na caixa e dá Enter (teclas de verdade, pelo WebDriver; \uE007 é o Enter).
async function typeAndSend(text) {
  const el = await find("#prompt");
  await wd("POST", s(`/element/${el}/value`), { text: `${text}\uE007` });
}
// Teclas de verdade num campo qualquer.
async function keysTo(css, text) {
  await wd("POST", s(`/element/${await find(css)}/value`), { text });
}
const lastReply = () => js("const r = [...document.querySelectorAll('#chat-log .thread .msg-assistant')].pop(); return r ? r.innerHTML : null");
// Processos do Claude falso do chat vivos agora.
function fakeChats() {
  const exe = process.env.FAKE_CHAT.split(/[\\/]/).pop();
  const out = execFileSync("tasklist", ["/FI", `IMAGENAME eq ${exe}`, "/FO", "CSV", "/NH"], { encoding: "utf8" });
  return out.split("\n").filter((l) => l.toLowerCase().includes(exe.toLowerCase())).length;
}
// Linha de comando de um processo (para conferir os argumentos do claude).
function cmdlines(exe) {
  const out = execFileSync("powershell", ["-NoProfile", "-Command", `Get-CimInstance Win32_Process -Filter "Name='${exe}'" | ForEach-Object { $_.CommandLine }`], { encoding: "utf8" });
  return out.split("\n").map((l) => l.trim()).filter(Boolean);
}
const invokeAsync = (cmd, args) =>
  jsAsync("const [cmd, args, done] = arguments; window.__TAURI_INTERNALS__.invoke(cmd, args).then((v) => done({ ok: v }), (e) => done({ erro: String(e) }));", cmd, args);
const winTitle = () => jsAsync("const done = arguments[0]; window.__TAURI_INTERNALS__.invoke('plugin:window|title', { label: 'main' }).then(done, (e) => done('ERRO ' + e));");

await sleep(1500);
try {
  session = (await wd("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: BIN } } } })).sessionId;
  await until("app carregado", () => js("return document.querySelectorAll('#launch [data-kind]').length > 1"), 30000);

  // Primeiro uso: as boas-vindas abrem sozinhas e ficam por cima de tudo.
  await check("boas-vindas no primeiro uso: três passos com ✓ e o que falta", async () => {
    const r = await until("boas-vindas", () =>
      js(`const d = document.querySelector('#welcome'); const st = [...document.querySelectorAll('#welcome-steps .wstep')];
        return d?.open && st.length === 3 && st.every(x => x.dataset.state !== 'checking')
          ? { estados: st.map(x => x.dataset.state), textos: st.map(x => x.querySelector('.wstep-text').textContent) } : null`), 20000);
    await shot("00-boas-vindas");
    const t = r.textos.join(" | ");
    // Passo 1 só fica pronto com o Claude Code ligado ao Colmeia (o MCP); o teste
    // desliga a conexão sozinha, então o botão aparece. Conectar usa o Claude Code
    // real, mas com o CLAUDE_CONFIG_DIR temporário do teste.
    if (r.estados[0] === "done" || r.estados[1] !== "done" || !t.includes("9.9.9") || !t.includes("Falta ligar ao Colmeia") || !/1 agente/.test(t)) throw new Error(JSON.stringify(r));
    const ok = await js("const b = [...document.querySelectorAll('#welcome-steps .wstep:first-child button')].find(x => x.textContent === 'Conectar ao Colmeia'); if (b) b.click(); return !!b");
    if (!ok) throw new Error("sem o botão Conectar ao Colmeia");
    const ligado = await until("passo 1 pronto", () => js(`const s = document.querySelector('#welcome-steps .wstep'); return s.dataset.state === 'done' && s.querySelector('.wstep-text').textContent.includes('Ligado ao Colmeia') && document.querySelector('#pill-dot').dataset.state === 'connected' ? s.querySelector('.wstep-text').textContent : null`), 60000);
    const reg = JSON.parse(readFileSync(join(TMP, "claude-config", ".claude.json"), "utf8")).mcpServers?.colmeia;
    if (!reg || !String(reg.command).toLowerCase().endsWith("colmeia.exe")) throw new Error(`registro: ${JSON.stringify(reg)}`);
    await shot("00b-boas-vindas-conectado");
    await click("#welcome-skip");
    await until("fechou", () => js("return document.querySelector('#welcome').open ? null : 1"));
    const pref = await js("return localStorage.getItem('colmeia.welcomeDone')");
    if (pref !== "1") throw new Error(`welcomeDone=${pref}`);
    return `${r.estados.join(", ")} → conectado ("${ligado.slice(-56)}") · ${t.slice(0, 80)}`;
  });

  await check("barra lateral com Novo chat, Agentes e Histórico; tela inicial no centro", async () => {
    const r = await js(`const b = (s) => document.querySelector(s)?.getBoundingClientRect();
      return { vw: window.innerWidth, left: b('#sidebar-left'), main: b('.main'), novo: b('#new-chat'), mine: b('#mine-group'), hist: b('#history-group'), cfg: b('#settings-btn'),
        direita: !!document.querySelector('#sidebar-right, #projects, #explorer, #toggle-right'),
        home: !document.querySelector('#home').hidden, pill: document.querySelector('#pill-name').textContent,
        titulo: document.querySelector('.home-title').textContent, launchNoMenu: !!document.querySelector('#pill #launch'), toolbar: !!document.querySelector('.toolbar #layouts') }`);
    if (!(r.left.right <= r.main.left + 1) || Math.abs(r.main.right - r.vw) > 2) throw new Error(JSON.stringify(r));
    if (r.direita || !r.launchNoMenu || !r.toolbar || !r.home || r.pill !== "Claude") throw new Error(JSON.stringify(r));
    if (!(r.novo.bottom <= r.mine.top + 1) || !(r.mine.bottom <= r.hist.top + 1) || !(r.hist.bottom <= r.cfg.top + 1)) throw new Error(JSON.stringify(r));
    await shot("01-escuro-vazio");
    return `esq ${Math.round(r.left.width)}px | centro ${Math.round(r.main.width)}px | "${r.titulo}"`;
  });

  await check("Histórico mostra a sessão guardada com título do transcript", async () => {
    const r = await until("linha do histórico", () =>
      js("const l = document.querySelector('#history .hist'); return l ? [l.querySelector('.hist-agent').textContent, l.querySelector('.hist-title').textContent, l.querySelector('.hist-when').textContent] : null"),
    );
    if (r.join("|") !== "k8s-auditor|Audite os namespaces de HML|3h") throw new Error(JSON.stringify(r));
    return r.join(" · ");
  });

  await check("Configurações mostra a versão, a pasta e a conexão", async () => {
    const esperada = `v${JSON.parse(readFileSync(join(import.meta.dirname, "..", "..", "src-tauri", "tauri.conf.json"), "utf8")).version}`;
    await click("#settings-btn");
    await until("versão", async () => (await js("return document.querySelector('#app-version').textContent")) === esperada);
    const r = await js("return { aberto: document.querySelector('#settings').open, pasta: document.querySelector('#mine-dir-path').textContent, conexao: document.querySelector('#connect-title').textContent }");
    if (!r.aberto || !r.pasta.includes("meus-agentes")) throw new Error(JSON.stringify(r));
    await shot("01b-configuracoes");
    await click('#settings form > .btn');
    return `${esperada} · ${r.conexao} · pasta ${r.pasta}`;
  });

  await check("menu da pílula: Claude, os agentes e os shells", async () => {
    await click("#pill-pick");
    const items = await until("menu com o agente", async () => {
      const i = await js("return [...document.querySelectorAll('#launch [data-kind]')].map(b => b.dataset.kind + ':' + b.textContent)");
      return i.includes("claude:k8s-auditor") ? i : null;
    });
    const aberto = await js("return !document.querySelector('#launch').hidden");
    if (!aberto || items[0] !== "claude:Claude" || items[1] !== "claude:k8s-auditor" || !items.slice(2).every((i) => i.startsWith("shell:"))) throw new Error(JSON.stringify(items));
    await shot("01c-menu-pilula");
    // Escolher o agente troca a pílula e fecha o menu; volta ao Claude.
    await click('#launch [data-agent="k8s-auditor"]');
    const pill = await js("return [document.querySelector('#pill-name').textContent, document.querySelector('#launch').hidden]");
    if (pill[0] !== "k8s-auditor" || !pill[1]) throw new Error(JSON.stringify(pill));
    await click("#pill-pick");
    await click('#launch [data-kind="claude"]:not([data-agent])');
    return `${items.join(", ")}; escolher troca a pílula para ${pill[0]}`;
  });

  await check("Meus agentes lista os agentes do plugin configurado", async () => {
    const r = await until("lista", () =>
      js("const b = [...document.querySelectorAll('#mine button')]; return b.length ? { itens: b.map(x => x.textContent + ' (' + x.title + ')'), nota: document.querySelector('#mine-note').textContent } : null"),
    );
    if (r.itens.join() !== "k8s-auditor (Auditor de teste)") throw new Error(JSON.stringify(r));
    return `${r.itens.join()}${r.nota ? ` · ${r.nota}` : ""}`;
  });

  await check("agente novo na pasta aparece sozinho, sem clicar nem reiniciar", async () => {
    writeFileSync(join(PLUGIN, "agents", "log-hunter.md"), "---\nname: log-hunter\ndescription: Caçador de teste\n---\nVocê é...");
    const t0 = Date.now();
    const itens = await until("lista nova", () =>
      js("const b = [...document.querySelectorAll('#mine button')].map(x => x.textContent); return b.length === 2 ? b : null"),
    );
    if (itens.join() !== "k8s-auditor,log-hunter") throw new Error(JSON.stringify(itens));
    return `${itens.join(", ")} em ${((Date.now() - t0) / 1000).toFixed(1)} s`;
  });

  await check("agente fora de agents/ entra sozinho; nome ruim fica de fora com aviso", async () => {
    // Nome inválido não derruba a pasta; agente numa subpasta é copiado para agents/.
    writeFileSync(join(PLUGIN, "agents", "Nome Ruim.md"), "---\nname: Nome Ruim\ndescription: x\n---\n");
    mkdirSync(join(PLUGIN, "extra", "agents"), { recursive: true });
    writeFileSync(join(PLUGIN, "extra", "agents", "radar-extra.md"), "---\nname: radar-extra\ndescription: Agente de subpasta\n---\nVocê é...");
    const depois = await until("na barra", () => js("const b = [...document.querySelectorAll('#mine [data-agent]')].map(x => x.dataset.agent); return b.length === 3 ? b : null"));
    if (depois.join() !== "k8s-auditor,log-hunter,radar-extra") throw new Error(JSON.stringify(depois));
    if (!existsSync(join(PLUGIN, "agents", "radar-extra.md"))) throw new Error("não copiou para agents/");
    const nota = await until("aviso", () => js("const t = document.querySelector('#mine-note').title; return t.includes('Nome Ruim') ? t : null"));
    await shot("06c-agente-novo-sozinho");
    rmSync(join(PLUGIN, "extra"), { recursive: true });
    rmSync(join(PLUGIN, "agents", "radar-extra.md"));
    rmSync(join(PLUGIN, "agents", "Nome Ruim.md"));
    await until("volta a dois", () => js("return document.querySelectorAll('#mine [data-agent]').length === 2 ? 1 : null"));
    return `${depois.join(", ")}; aviso: "${nota.slice(0, 80)}…"`;
  });

  await check("barra: versão do Colmeia acima de Custos; Escolher pasta abaixo de Colmeia ao vivo; clicar procura atualização", async () => {
    const pkg = JSON.parse(readFileSync(join(process.cwd(), "package.json"), "utf8")).version;
    const v = await until("versão", () => js("const b = document.querySelector('#version-btn'); return b && b.nextElementSibling.id === 'costs-btn' && document.querySelector('#mine-pick').previousElementSibling.id === 'map-btn' && document.querySelector('#version-label').textContent.includes('v') ? document.querySelector('#version-label').textContent : null"));
    if (v !== `Colmeia v${pkg}`) throw new Error(v);
    await click("#version-btn");
    const msg = await until("resposta", () => js("const m = document.querySelector('#msg').textContent; const pop = document.querySelector('#update').open; return pop ? 'aviso de versão nova aberto' : (/mais nova|Não deu para procurar/.test(m) ? m : null)"), 30000);
    if (await js("return document.querySelector('#update').open")) await click("#update-later");
    return `${v}; ${msg}`;
  });

  await check("notebook (1280×760): a barra rola numa só e o rodapé fica visível", async () => {
    const antes = await wd("GET", s("/window/rect"));
    await wd("POST", s("/window/rect"), { width: 1280, height: 760 });
    try {
      const r = await until("layout compacto", () => js(`
        const bar = document.querySelector('#sidebar-left');
        if (innerHeight > 1050) return null;
        const foot = bar.querySelector('.foot').getBoundingClientRect();
        const hist = document.querySelector('#history-group > .group-body');
        return { h: innerHeight, rola: getComputedStyle(bar).overflowY, histInterna: getComputedStyle(hist).overflowY,
                 footVisivel: foot.bottom <= innerHeight + 1 && foot.top > 0, nav: document.querySelector('.nav-item').offsetHeight };
      `));
      if (r.rola !== "auto" || r.histInterna !== "visible" || !r.footVisivel) throw new Error(JSON.stringify(r));
      await shot("06d-notebook");
      return `altura ${r.h}px: barra com rolagem única, histórico sem rolagem própria, rodapé visível, itens de ${r.nav}px`;
    } finally {
      await wd("POST", s("/window/rect"), { width: antes.width, height: antes.height });
    }
  });

  await check("layouts: 1×1, 1×2, 2×2, 3×3, 4×4", async () => {
    const l = await js("return [...document.querySelectorAll('#layouts [data-layout]')].map(b => b.dataset.layout + '/' + b.querySelectorAll('rect').length)");
    if (l.join() !== "1x1/1,1x2/2,2x2/4,3x3/9,4x4/16") throw new Error(l.join());
    return l.join(" ");
  });

  await check("1×2 abre dois terminais lado a lado", async () => {
    await click("#pill-pick");
    await click('#launch [data-kind="shell"]');
    await until("1 painel", async () => (await tabCount()) === 1);
    await click('#layouts [data-layout="1x2"]');
    const g = await until("2 grupos", async () => {
      const g = await groups();
      return g.length === 2 ? g : null;
    });
    if (g[0][1] !== g[1][1] || g[0][0] === g[1][0]) throw new Error(`não estão lado a lado: ${JSON.stringify(g)}`);
    if (Math.abs(g[0][2] - g[1][2]) > 4) throw new Error(`larguras diferentes: ${JSON.stringify(g)}`);
    return `grupos [esq, topo, larg, abas] ${JSON.stringify(g)}`;
  });

  await check('"+" ao lado das abas abre uma aba nova no mesmo grupo', async () => {
    const plus = await js("return [...document.querySelectorAll('.dv-groupview .tab-new-btn, .dv-left-actions-container .tab-new-btn')].map(b => b.title)");
    const before = await groups();
    if (plus.length !== before.length) throw new Error(`${plus.length} botões para ${before.length} grupos`);
    await click(".dv-left-actions-container .tab-new-btn");
    const after = await until("aba nova", async () => {
      const g = await groups();
      return g.reduce((n, x) => n + x[3], 0) === 3 ? g : null;
    });
    if (after.length !== 2) throw new Error(`criou grupo novo em vez de aba: ${JSON.stringify(after)}`);
    await shot("02-escuro-1x2-com-aba-nova");
    return `dica "${plus[0]}"; grupos ${JSON.stringify(after)}`;
  });

  await check("esconder e mostrar a barra lateral", async () => {
    const w0 = await js("return document.querySelector('#workspace').getBoundingClientRect().width");
    await click("#toggle-left");
    const r = await js("return { l: document.querySelector('#sidebar-left').hidden, w: document.querySelector('#workspace').getBoundingClientRect().width, pl: document.querySelector('#toggle-left').getAttribute('aria-pressed') }");
    if (!r.l || r.w <= w0 + 200 || r.pl !== "false") throw new Error(JSON.stringify({ w0, ...r }));
    await sleep(300);
    await shot("03-sem-barra");
    await click("#toggle-left");
    const back = await js("return !document.querySelector('#sidebar-left').hidden");
    if (!back) throw new Error("não voltou");
    return `grid ${Math.round(w0)}px → ${Math.round(r.w)}px sem a barra`;
  });

  await check("seção recolhe pelo título e lembra depois de recarregar", async () => {
    await click('#mine-group .h-title');
    const folded = await js("return { cls: document.querySelector('#mine-group').classList.contains('folded'), vis: document.querySelector('#mine').offsetParent !== null, aria: document.querySelector('#mine-group .h-title').getAttribute('aria-expanded') }");
    if (!folded.cls || folded.vis || folded.aria !== "false") throw new Error(JSON.stringify(folded));
    await click("#toggle-left"); // também testa lembrar da barra escondida
    await js("location.reload(); return true");
    await until("recarregou", () => js("return document.querySelectorAll('#launch [data-kind]').length > 1"), 20000);
    const after = await js("return { fold: document.querySelector('#mine-group').classList.contains('folded'), left: document.querySelector('#sidebar-left').hidden }");
    if (!after.fold || !after.left) throw new Error(JSON.stringify(after));
    await click("#toggle-left");
    await click('#mine-group .h-title');
    return "recolhida e barra oculta continuam assim após recarregar";
  });

  await check("tema claro e escuro: página, abas e terminal", async () => {
    await until("painéis religados", async () => (await tabCount()) === 3);
    const read = () => js(`const bg = (s) => getComputedStyle(document.querySelector(s)).backgroundColor;
      const painted = [...document.querySelector('.term-host .xterm').querySelectorAll('*')].map(e => getComputedStyle(e).backgroundColor).find(c => c !== 'rgba(0, 0, 0, 0)' && c !== 'rgb(0, 0, 0)');
      return { theme: document.documentElement.dataset.theme, body: bg('body'), side: bg('#sidebar-left'), term: painted + ' / texto ' + getComputedStyle(document.querySelector('.xterm-rows')).color, tab: bg('.dv-tabs-and-actions-container') }`);
    const a = await read();
    await click("#theme-toggle");
    await sleep(300);
    const b = await read();
    if (a.theme === b.theme || a.body === b.body || a.term === b.term || a.side === b.side) throw new Error(JSON.stringify({ a, b }));
    await shot(`04-tema-${b.theme}`);
    await js("location.reload(); return true");
    await until("recarregou", () => js("return document.querySelectorAll('#launch [data-kind]').length > 1"), 20000);
    const c = await read();
    if (c.theme !== b.theme) throw new Error(`não lembrou: ${c.theme}`);
    return `${a.theme} ${JSON.stringify(a)} → ${b.theme} ${JSON.stringify(b)}; lembrado após recarregar`;
  });

  await check("preferência de seções corrompida não quebra a abertura", async () => {
    await js("localStorage.setItem('colmeia.folded', '{estragado'); location.reload(); return true");
    await until("recarregou", () => js("return document.querySelectorAll('#launch [data-kind]').length > 1"), 20000);
    const folded = await js("return document.querySelectorAll('.group.folded').length");
    if (folded !== 0) throw new Error(`${folded} seções recolhidas`);
    return "app abriu, todas as seções abertas";
  });

  await check("estado vazio no tema claro", async () => {
    await js("document.querySelectorAll('[data-act=\"close\"]').forEach(b => b.click()); return true");
    await until("grid vazio", async () => (await tabCount()) === 0);
    await sleep(300);
    await shot("05-claro-vazio");
  });

  await check("pasta: recentes que sumiram saem; escolher uma faz a conversa nova abrir nela", async () => {
    mkdirSync(PROJ, { recursive: true });
    await js(`localStorage.setItem('colmeia.recentDirs', JSON.stringify(arguments[0])); location.reload(); return 1`, [PROJ, join(TMP, "nao-existe")]);
    await until("recarregou", () => js("return document.querySelectorAll('#launch [data-kind]').length > 1"), 20000);
    const antes = await js("return document.querySelector('#cwd-label').textContent");
    await click("#cwd-chip");
    const itens = await until("menu de pastas", () =>
      js("const m = document.querySelector('#chip-menu'); return m.hidden ? null : [...m.querySelectorAll('.menu-item')].map(b => b.querySelector('.menu-label').textContent)"),
    );
    if (antes !== "~" || itens.join("|") !== "projeto-x|~ (pasta do usuário)|Escolher pasta…") throw new Error(JSON.stringify({ antes, itens }));
    await shot("15-menu-de-pastas");
    await js("[...document.querySelectorAll('#chip-menu .menu-item')].find(b => b.textContent.startsWith('projeto-x')).click(); return 1");
    const depois = await js("return { label: document.querySelector('#cwd-label').textContent, salvo: localStorage.getItem('colmeia.cwd'), recentes: JSON.parse(localStorage.getItem('colmeia.recentDirs')) }");
    if (depois.label !== "projeto-x" || depois.salvo !== PROJ || depois.recentes.length !== 1) throw new Error(JSON.stringify(depois));
    await typeAndSend("em qual pasta você está?");
    const r = await until("resposta com a pasta", async () => {
      const h = (await lastReply()) ?? "";
      return h.includes("pasta=") ? h : null;
    });
    if (!r.includes(`pasta=${PROJ}`)) throw new Error(r);
    const chip = await js("const c = document.querySelector('#cwd-chip'); return [c.disabled, c.title]");
    if (!chip[0] || !chip[1].includes(PROJ)) throw new Error(JSON.stringify(chip));
    return `menu ${itens.join(", ")} → ${depois.label}; o Claude respondeu de ${PROJ}; chip travado na conversa`;
  });

  // Teclas do WebDriver.
  const KEY = { down: "\uE015", tab: "\uE004", esc: "\uE00C", enter: "\uE007" };
  const keys = async (text) => wd("POST", s(`/element/${await find("#prompt")}/value`), { text });
  const clearPrompt = async () => wd("POST", s(`/element/${await find("#prompt")}/clear`), {});
  const slashItems = () => js("const m = document.querySelector('#slash-menu'); return m.hidden ? null : { itens: [...m.querySelectorAll('.slash-item')].map(b => b.querySelector('.slash-name').textContent + (b.querySelector('.slash-tag').textContent ? '*' : '')), sel: m.querySelector('[aria-selected=true] .slash-name')?.textContent ?? null, vazio: m.querySelector('.slash-empty')?.textContent ?? null }");

  await check('"/" lista comandos e skills; "/les" filtra; Tab e Enter completam', async () => {
    await click("#new-chat");
    await clearPrompt();
    await keys("/");
    const todos = await until("menu com a lista", async () => {
      const m = await slashItems();
      return m?.itens.length ? m : null;
    });
    if (todos.itens.join(",") !== "/lesson*,/meus-agentes:lesson-plan*,/video-lesson*,/compact,/cost" || todos.sel !== "/lesson") throw new Error(JSON.stringify(todos));
    await keys("les");
    const les = await until("filtro", async () => {
      const m = await slashItems();
      return m && m.itens.length === 2 ? m : null;
    });
    if (les.itens.join(",") !== "/lesson*,/meus-agentes:lesson-plan*") throw new Error(JSON.stringify(les));
    await shot("12-slash-les");
    await keys(KEY.down);
    const sel = (await slashItems()).sel;
    await keys(KEY.tab);
    const depoisTab = await js("return { v: document.querySelector('#prompt').value, menu: document.querySelector('#slash-menu').hidden }");
    if (sel !== "/meus-agentes:lesson-plan" || depoisTab.v !== "/meus-agentes:lesson-plan " || !depoisTab.menu) throw new Error(JSON.stringify({ sel, depoisTab }));
    // Sem combinação: avisa; Esc fecha.
    await clearPrompt();
    await keys("/xyz");
    // "Carregando comandos…" aparece antes da lista chegar: espera o aviso de verdade.
    const vazio = await until("aviso", async () => {
      const v = (await slashItems())?.vazio;
      return v && !v.startsWith("Carregando") ? v : null;
    });
    await keys(KEY.esc);
    const fechou = await js("return document.querySelector('#slash-menu').hidden");
    // Enter com o menu aberto completa, não envia.
    await clearPrompt();
    await keys("/co");
    await until("menu /co", async () => (await slashItems())?.itens.join(",") === "/compact,/cost");
    await keys(KEY.enter);
    const enter = await js("return { v: document.querySelector('#prompt').value, conversa: document.querySelector('#home').classList.contains('chatting') }");
    if (vazio !== "Nenhum comando começa com /xyz" || !fechou || enter.v !== "/compact " || enter.conversa) throw new Error(JSON.stringify({ vazio, fechou, enter }));
    // Texto normal (sem "/" no começo) não abre o menu.
    await clearPrompt();
    await keys("oi /les");
    await sleep(300);
    const normal = await js("return document.querySelector('#slash-menu').hidden");
    await clearPrompt();
    if (!normal) throw new Error("menu abriu fora do começo da caixa");
    return `todos: ${todos.itens.join(" ")} | /les: ${les.itens.join(" ")} | Tab: "${depoisTab.v}" | Enter: "${enter.v}"`;
  });

  await check("chat: mensagem vira balão, resposta chega ao vivo em markdown e entra no Histórico", async () => {
    await click("#new-chat");
    // Sobra de um teste anterior que falhou não vai junto na mensagem.
    await clearPrompt();
    await click("#pill-pick");
    await click('#launch [data-kind="claude"]:not([data-agent])');
    await typeAndSend("Olá Colmeia");
    const vivo = await until("resposta ao vivo", () => js("return document.querySelector('#chat-log .msg-assistant.live') ? true : null"), 10000);
    const html = await until("resposta final", async () => {
      const h = await lastReply();
      return h && h.includes("item dois") && (await js("return document.querySelector('#chat-log .thread .typing') === null")) ? h : null;
    });
    const r = await js("return { balao: document.querySelector('#chat-log .msg-user').textContent, chatting: document.querySelector('#home').classList.contains('chatting'), titulo: getComputedStyle(document.querySelector('.home-title')).display, pill: document.querySelector('#pill-name').textContent, caixa: document.querySelector('#prompt').value }");
    if (r.balao !== "Olá Colmeia" || !r.chatting || r.titulo !== "none" || r.caixa !== "" || !html.includes("<strong>Olá Colmeia</strong>") || !html.includes("<li>item um</li>")) throw new Error(JSON.stringify({ r, html }));
    const hist = await until("linha no Histórico", () =>
      js("const l = [...document.querySelectorAll('#history .hist')].find(x => x.querySelector('.hist-title').textContent === 'Olá Colmeia'); return l ? [l.querySelector('.hist-agent').textContent, l.className] : null"),
    );
    if (hist[0] !== "Claude" || !hist[1].includes("current")) throw new Error(JSON.stringify(hist));
    await shot("09-chat-resposta");
    return `vivo=${vivo}; balão "${r.balao}"; histórico ${hist.join(" ")}`;
  });

  await check("chat: segunda mensagem na mesma conversa", async () => {
    await typeAndSend("e agora?");
    await until("segunda resposta", async () => ((await lastReply()) ?? "").includes("<strong>e agora?</strong>"));
    const n = await js("return [document.querySelectorAll('#chat-log .msg-user').length, document.querySelectorAll('#chat-log .msg-assistant').length]");
    if (n.join() !== "2,2") throw new Error(JSON.stringify(n));
    return `${n[0]} mensagens, ${n[1]} respostas`;
  });

  // Cola uma imagem de verdade (PNG gerado na página) num elemento. O evento
  // é sintético para não mexer na área de transferência de quem roda o teste.
  const pasteImage = (css, w = 40, h = 30, kind = "paste") => jsAsync(`const [css, w, h, kind, done] = arguments;
    const c = document.createElement('canvas'); c.width = w; c.height = h;
    const g = c.getContext('2d'); g.fillStyle = '#c33'; g.fillRect(0, 0, w, h);
    c.toBlob((b) => {
      const dt = new DataTransfer(); dt.items.add(new File([b], 'print.png', { type: 'image/png' }));
      const ev = kind === 'paste' ? new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }) : new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true });
      document.querySelector(css).dispatchEvent(ev); done(ev.defaultPrevented);
    }, 'image/png');`, css, w, h, kind);
  const trayCount = () => js("return document.querySelectorAll('#attachments .attach').length");

  await check("imagem: colar, arrastar, tirar e enviar com texto; imagem grande é reduzida", async () => {
    const colou = await pasteImage("#prompt");
    const soltou = await pasteImage("#home", 3000, 1000, "drop");
    // Colada fora da caixa, na tela do chat.
    await pasteImage("body");
    await until("3 miniaturas", async () => (await trayCount()) === 3);
    const lado = await js("return document.querySelectorAll('#attachments img')[1].naturalWidth");
    await click("#attachments .attach:nth-child(3) .attach-x");
    if (!colou || !soltou || lado !== 2000 || (await trayCount()) !== 2) throw new Error(JSON.stringify({ colou, soltou, lado }));
    await shot("13-imagens-na-caixa");
    await typeAndSend("veja isto\uE007");
    await until("resposta com 2 imagens", async () => ((await lastReply()) ?? "").includes("veja isto (2 imagem)"));
    const r = await js("const b = [...document.querySelectorAll('#chat-log .msg-user')].pop(); return { imgs: [...b.querySelectorAll('img')].map(i => i.naturalWidth), texto: b.textContent, bandeja: document.querySelectorAll('#attachments .attach').length }");
    if (r.imgs.join() !== "40,2000" || r.texto !== "veja isto" || r.bandeja) throw new Error(JSON.stringify(r));
    await shot("14-imagens-no-balao");
    return JSON.stringify(r);
  });

  await check("imagem: conversa nova só com imagem, sem texto", async () => {
    await click("#new-chat");
    await pasteImage("#prompt");
    // Enter logo depois de colar: o envio espera a imagem carregar.
    await typeAndSend("\uE007");
    await until("resposta", async () => ((await lastReply()) ?? "").includes("(1 imagem)"));
    await until("título no Histórico", () => js("return [...document.querySelectorAll('#history .hist-title')].some(x => x.textContent === 'Imagem') || null"));
    await js("[...document.querySelectorAll('#history .hist')].find(x => x.querySelector('.hist-title').textContent === 'Olá Colmeia').querySelector('.hist-pick').click(); return 1");
    await until("de volta", () => js("return document.querySelectorAll('#chat-log .msg-user').length >= 3 || null"));
  });

  await check("imagem: quatro imagens pesadas não travam o envio", async () => {
    // Ruído não comprime: PNG de ~2,4 MB por imagem.
    await jsAsync(`const done = arguments[0]; const dt = new DataTransfer(); let n = 0;
      for (let k = 0; k < 4; k++) { const c = document.createElement('canvas'); c.width = 1000; c.height = 800; const g = c.getContext('2d'); const d = g.createImageData(1000, 800);
        for (let i = 0; i < d.data.length; i++) d.data[i] = i % 4 === 3 ? 255 : Math.random() * 256; g.putImageData(d, 0, 0);
        c.toBlob((b) => { dt.items.add(new File([b], 'r.png', { type: 'image/png' })); if (++n === 4) { document.querySelector('#prompt').dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true })); done(1); } }, 'image/png'); }`);
    await until("4 miniaturas", async () => (await trayCount()) === 4);
    const t0 = Date.now();
    await typeAndSend("pesadas\uE007");
    await until("resposta", async () => ((await lastReply()) ?? "").includes("pesadas (4 imagem)"), 30000);
    return `${Date.now() - t0} ms`;
  });

  await check("imagem: texto colado continua texto; arquivo quebrado avisa", async () => {
    const r = await js(`const dt = new DataTransfer(); dt.setData('text/plain', 'oi'); dt.items.add(new File(['x'], 'a.png', { type: 'image/png' }));
      const ev = new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }); document.querySelector('#prompt').dispatchEvent(ev);
      const d2 = new DataTransfer(); d2.items.add(new File(['x'], 'quebrada.png', { type: 'image/png' }));
      document.querySelector('#prompt').dispatchEvent(new ClipboardEvent('paste', { clipboardData: d2, bubbles: true, cancelable: true }));
      return ev.defaultPrevented`);
    const msg = await until("aviso", () => js("const m = document.querySelector('#msg').textContent; return m.includes('não anexada') ? m : null"));
    if (r || (await trayCount()) !== 0) throw new Error(JSON.stringify({ r, n: await trayCount() }));
    return msg;
  });

  await check("anexo: .txt e .zip viram cartões, o caminho vai na mensagem e o arquivo está no disco", async () => {
    await js(`const dt = new DataTransfer();
      dt.items.add(new File(['linha 1\\nlinha 2'], 'notas.txt', { type: 'text/plain' }));
      dt.items.add(new File([new Uint8Array([80, 75, 3, 4, 1, 2, 3])], '../../fora.zip', { type: 'application/zip' }));
      document.querySelector('#home').dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true })); return 1`);
    await until("2 cartões", async () => (await js("return document.querySelectorAll('#attachments .file-card').length")) === 2);
    const cards = await js("return [...document.querySelectorAll('#attachments .file-name')].map(x => x.textContent)");
    await shot("45-anexos-na-caixa");
    await typeAndSend("leia os anexos\uE007");
    // A resposta simulada ecoa o texto em markdown: no CI a pasta temporária
    // tem nome curto (RUNNER~1) e o par de "~" vira riscado; desfaz.
    const reply = await until("resposta com caminhos", async () => { const r = (await lastReply()) ?? ""; return r.includes("Arquivos anexados") ? r.replace(/<\/?del>/g, "~") : null; });
    const paths = [...reply.matchAll(/"([^"]+?\.(?:txt|zip))"/g)].map((m) => m[1]);
    const okDisk = paths.length === 2 && paths.every((p) => existsSync(p) && p.includes("anexos")) && readFileSync(paths[0], "utf8") === "linha 1\nlinha 2";
    const b = await js("const b = [...document.querySelectorAll('#chat-log .msg-user')].pop(); return { texto: b.textContent, nomes: [...b.querySelectorAll('.file-name')].map(x => x.textContent), bandeja: document.querySelectorAll('#attachments .attach').length }");
    if (!okDisk || b.nomes.join() !== "notas.txt,fora.zip" || !b.texto.startsWith("notas.txt") || b.texto.includes("Arquivos anexados") || b.bandeja) throw new Error(JSON.stringify({ cards, paths, okDisk, b }));
    await shot("46-anexos-no-balao");
    return `${cards.join(", ")} → ${paths.map((p) => p.split(/[\\/]/).slice(-2).join("/")).join(", ")}`;
  });

  await check("chat: HTML da resposta é limpo (sem script nem atributo on*)", async () => {
    await typeAndSend(`<img src=x onerror="window.__xss=1"><script>window.__xss=2</script><a href="javascript:window.__xss=3">link</a>`);
    await until("resposta", async () => ((await lastReply()) ?? "").includes("link"));
    await sleep(300);
    const r = await js("const h = [...document.querySelectorAll('#chat-log .msg-assistant')].pop(); return { xss: window.__xss ?? null, onerror: !!h.querySelector('[onerror]'), script: !!h.querySelector('script'), js: [...h.querySelectorAll('a')].some(a => a.getAttribute('href')?.startsWith('javascript')) }");
    if (r.xss !== null || r.onerror || r.script || r.js) throw new Error(JSON.stringify(r));
    return JSON.stringify(r);
  });

  await check("chat: pedido de permissão em cartão; precisa de você no título; Permitir executa", async () => {
    // Destacar um shell tira o foco da janela principal (a destacada ganha).
    await click("#home-back").catch(() => {});
    const shell = await jsAsync("const done = arguments[0]; window.__TAURI_INTERNALS__.invoke('list_panes').then((l) => done(l.find((p) => p.kind === 'shell')?.id ?? null));");
    if (shell != null) await js(`window.__TAURI_INTERNALS__.invoke('popout_pane', { id: ${shell} }); return true`);
    await sleep(2000);
    // Erros de JavaScript da página, para explicar uma falha.
    await js("window.__erros = []; window.addEventListener('error', (e) => window.__erros.push(String(e.message))); window.addEventListener('unhandledrejection', (e) => window.__erros.push(String(e.reason))); return 1");
    // Clique de DOM: o do WebDriver devolveria o foco à janela.
    await js("document.querySelector('#prompt').value = 'pede permissão'; document.querySelector('#send').click(); return 1");
    await until("cartão", () => js("return document.querySelector('#chat-dock .perm') ? true : null"));
    let lido = "";
    const title = await until("título com contador", async () => {
      lido = String(await winTitle());
      return lido.includes("precisa") ? lido : null;
    }).catch(async (e) => {
      const tela = await js("return { hint: document.querySelector('#composer-hint').textContent, alerta: document.querySelector('#needs-you').textContent, foco: document.hasFocus() }");
      throw new Error(`${e.message}; título lido: "${lido}"; erros: ${JSON.stringify(await js("return window.__erros"))}; tela: ${JSON.stringify(tela)}`);
    });
    const r = await js("const p = document.querySelector('#chat-dock .perm'); return { texto: p.querySelector('.perm-title').textContent, pre: p.querySelector('.perm-pre').textContent, botoes: [...p.querySelectorAll('button')].map(b => b.textContent), alerta: document.querySelector('#needs-you').textContent, ferramenta: document.querySelector('#chat-log .tool-row').dataset.state }");
    // O cartão fica na doca, logo acima da caixa, e à vista mesmo com a
    // conversa rolada para cima.
    await js("document.querySelector('#chat-log').scrollTop = 0; return 1");
    const doca = await js("const p = document.querySelector('#chat-dock .perm').getBoundingClientRect(); const c = document.querySelector('#composer').getBoundingClientRect(); return { acima: p.bottom <= c.top + 1, visivel: p.top >= 0 && p.bottom <= window.innerHeight, noLog: !!document.querySelector('#chat-log .perm') }");
    if (!doca.acima || !doca.visivel || doca.noLog) throw new Error(`doca: ${JSON.stringify(doca)}`);
    if (r.texto !== "Permitir Comando: echo oi?" || r.pre !== "echo oi" || r.botoes.join("|") !== "Negar|Permitir sempre nesta sessão|Permitir" || !r.alerta.includes("pede permissão") || r.ferramenta !== "running") throw new Error(JSON.stringify(r));
    await shot("10-chat-permissao");
    await js("[...document.querySelectorAll('#chat-dock .perm button')].find(b => b.textContent === 'Permitir').click(); return 1");
    const fim = await until("executou", async () => {
      const h = await lastReply();
      return h?.includes("Comando executado") ? await js("return { feito: document.querySelector('#chat-log .perm-done').textContent, ferramenta: document.querySelector('#chat-log .tool-row').dataset.state, cartao: !!document.querySelector('#chat-dock .perm'), alerta: document.querySelector('#needs-you').hidden }") : null;
    });
    if (fim.feito !== "Permitido: Comando: echo oi" || fim.ferramenta !== "done" || fim.cartao || !fim.alerta) throw new Error(JSON.stringify(fim));
    // A saída da ferramenta fica dentro da linha recolhível.
    const saida = await js("const d = document.querySelector('#chat-log .tool-row'); d.open = true; return d.querySelector('.tool-out').textContent");
    if (saida !== "oi") throw new Error(saida);
    await shot("11-chat-permitido");
    return `título "${title}"; ${fim.feito}; saída "${saida}"`;
  });

  await check("chat: Negar avisa o Claude e não executa", async () => {
    await typeAndSend("pede permissão de novo");
    await until("cartão", () => js("return document.querySelectorAll('#chat-dock .perm').length === 1 ? true : null"));
    await js("[...document.querySelectorAll('#chat-dock .perm button')].find(b => b.textContent === 'Negar').click(); return 1");
    const r = await until("negado", async () => ((await lastReply()) ?? "").includes("não executei") ? js("const d = [...document.querySelectorAll('#chat-log .perm-done')].pop(); const t = [...document.querySelectorAll('#chat-log .tool-row')].pop(); return [d.textContent, d.className, t.dataset.state]") : null);
    if (r[0] !== "Negado: Comando: echo oi" || !r[1].includes("denied") || r[2] !== "error") throw new Error(JSON.stringify(r));
    return r.join(" · ");
  });

  await check("chat: pedido que o Claude Code cancela some e deixa de precisar de você", async () => {
    await typeAndSend("pedido que se cancela");
    await until("cartão na doca", () => js("return document.querySelector('#chat-dock .perm') ? true : null"));
    const r = await until("cartão sumiu", () =>
      js("return document.querySelector('#chat-dock .perm') ? null : { doca: document.querySelector('#chat-dock').hidden, hint: document.querySelector('#composer-hint').textContent, alerta: document.querySelector('#needs-you').hidden }"),
    );
    const titulo = String(await winTitle());
    if (!r.doca || !r.alerta || r.hint.includes("espera sua resposta") || titulo.includes("precisa")) throw new Error(JSON.stringify({ r, titulo }));
    await until("fim", async () => ((await lastReply()) ?? "").includes("sem precisar de você"));
    return `${JSON.stringify(r)}; título "${titulo}"`;
  });

  await check("agente na barra lateral: conversa nova com ele", async () => {
    await click("#mine button");
    const r = await js("return { home: !document.querySelector('#home').hidden, chatting: document.querySelector('#home').classList.contains('chatting'), pill: document.querySelector('#pill-name').textContent, atual: document.querySelector('#mine button').getAttribute('aria-current'), foco: document.activeElement?.id }");
    if (!r.home || r.chatting || r.pill !== "k8s-auditor" || r.atual !== "true" || r.foco !== "prompt") throw new Error(JSON.stringify(r));
    await shot("07a-novo-chat-com-agente");
    await typeAndSend("Audite o namespace de HML");
    await until("resposta do agente", async () => ((await lastReply()) ?? "").includes("Audite o namespace de HML"));
    const depois = await js("return { pill: document.querySelector('#pill-name').textContent, baloes: document.querySelectorAll('#chat-log .msg-user').length }");
    if (depois.pill !== "k8s-auditor" || depois.baloes !== 1) throw new Error(JSON.stringify(depois));
    await shot("07-meus-agentes");
    return JSON.stringify(depois);
  });

  await check("Novo chat volta à tela inicial; Esc devolve ao grid; a conversa continua no Histórico", async () => {
    await click("#pill-pick");
    await click('#launch [data-kind="shell"]');
    await until("shell no grid", async () => (await js("return document.querySelector('#home').hidden")) === true);
    await click("#new-chat");
    const a = await js("return { home: !document.querySelector('#home').hidden, chatting: document.querySelector('#home').classList.contains('chatting'), log: document.querySelector('#chat-log').children.length }");
    await js("document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); return 1");
    const b = await js("return { home: !document.querySelector('#home').hidden, grid: getComputedStyle(document.querySelector('#workspace')).visibility }");
    if (!a.home || a.chatting || a.log !== 0 || b.home || b.grid !== "visible") throw new Error(JSON.stringify({ a, b }));
    // Clicar na conversa do Histórico volta a ela, com as mensagens.
    await js("[...document.querySelectorAll('#history .hist')].find(x => x.querySelector('.hist-title').textContent === 'Olá Colmeia').querySelector('.hist-pick').click(); return 1");
    const c = await until("conversa de volta", () => js("return document.querySelector('#home').classList.contains('chatting') ? document.querySelectorAll('#chat-log .msg-user').length : null"));
    if (c < 4) throw new Error(`só ${c} balões`);
    return `${JSON.stringify(a)} → ${JSON.stringify(b)}; de volta com ${c} mensagens`;
  });

  await check("sessão guardada no Histórico reabre como chat, com as mensagens do transcript", async () => {
    await js("[...document.querySelectorAll('#history .hist')].find(x => x.querySelector('.hist-title').textContent === 'Audite os namespaces de HML' && x.querySelector('.hist-when').textContent === '3h').querySelector('.hist-pick').click(); return 1");
    const r = await until("conversa retomada", () =>
      js("const b = [...document.querySelectorAll('#chat-log .msg-user')].map(x => x.textContent); const pill = document.querySelector('#pill-name').textContent; return document.querySelector('#home').classList.contains('chatting') && pill === 'k8s-auditor' && b.length ? { baloes: b, pill } : null"),
    );
    if (r.baloes.join("|") !== "Audite os namespaces de HML" || r.pill !== "k8s-auditor") throw new Error(JSON.stringify(r));
    // Continua a conversa com --resume.
    await typeAndSend("continua");
    await until("resposta na retomada", async () => ((await lastReply()) ?? "").includes("<strong>continua</strong>"));
    await shot("08-historico-retomado");
    return `${r.baloes.join(", ")} · ${r.pill}`;
  });

  await check("conversa do Histórico abre no fim; rolar para cima mostra o botão e ele volta ao fim", async () => {
    const dist = "const l = document.querySelector('#chat-log'); return Math.round(l.scrollHeight - l.scrollTop - l.clientHeight)";
    await js("[...document.querySelectorAll('#history .hist')].find(x => x.querySelector('.hist-title').textContent === 'Conversa longa para rolar').querySelector('.hist-pick').click(); return 1");
    await until("conversa longa aberta", () => js("return document.querySelector('#home').classList.contains('chatting') && document.querySelectorAll('#chat-log .msg-user').length === 40 || null"));
    // Tem de ter rolagem de verdade, senão o teste não prova nada.
    const alto = await js("const l = document.querySelector('#chat-log'); return { conteudo: l.scrollHeight, janela: l.clientHeight }");
    if (alto.conteudo < alto.janela * 2) throw new Error(`conversa curta demais para rolar: ${JSON.stringify(alto)}`);
    const aberta = await until("no fim ao abrir", async () => ((await js(dist)) <= 2 ? { dist: await js(dist), botao: await js("return document.querySelector('#chat-to-bottom').hidden") } : null), 5000);
    if (!aberta.botao) throw new Error(`botão visível já no fim: ${JSON.stringify(aberta)}`);
    await js("const l = document.querySelector('#chat-log'); l.scrollTop = 0; l.dispatchEvent(new Event('scroll')); return 1");
    await until("botão aparece", () => js("return document.querySelector('#chat-to-bottom').hidden ? null : 1"), 5000);
    await shot("08b-ir-para-o-fim");
    await click("#chat-to-bottom");
    const volta = await until("de volta ao fim", async () => ((await js(dist)) <= 2 && (await js("return document.querySelector('#chat-to-bottom').hidden")) ? { dist: await js(dist) } : null), 5000);
    return `abriu a ${aberta.dist}px do fim (conteúdo ${alto.conteudo}px, janela ${alto.janela}px) → topo mostra o botão → clique → ${volta.dist}px`;
  });

  // Escolhe um item do menu de um chip pelo texto do rótulo.
  const pick = async (chip, label) => {
    await click(chip);
    await until(`menu de ${chip}`, () => js("return document.querySelector('#chip-menu').hidden ? null : true"));
    const ok = await js("const b = [...document.querySelectorAll('#chip-menu .menu-item')].find(x => x.querySelector('.menu-label').textContent === arguments[0]); if (b) b.click(); return !!b", label);
    if (!ok) throw new Error(`sem "${label}" no menu de ${chip}`);
  };
  const replyWith = (part) => until(`resposta com ${part}`, async () => ((await lastReply()) ?? "").includes(part) || null);

  await check("modelo por agente: cada agente guarda o seu até trocar", async () => {
    await click("#new-chat");
    const escolher = async (agente) => {
      await click("#pill-pick");
      await click(agente ? `#launch [data-kind="claude"][data-agent="${agente}"]` : '#launch [data-kind="claude"]:not([data-agent])');
      return js("return document.querySelector('#model-label').textContent");
    };
    await escolher("k8s-auditor");
    await pick("#model-chip", "Haiku");
    const claude = await escolher(null);
    const logPadrao = await escolher("log-hunter");
    await pick("#model-chip", "Opus");
    const k8s = await escolher("k8s-auditor");
    const log = await escolher("log-hunter");
    const claude2 = await escolher(null);
    const seq = [claude, logPadrao, k8s, log, claude2].join(" → ");
    // Conversa antiga do Histórico abre no modelo do agente DELA, não no da
    // pílula: com log-hunter (Opus) na pílula, a do k8s-auditor abre em Haiku.
    await escolher("log-hunter");
    await js("[...document.querySelectorAll('#history .hist')].find(x => x.querySelector('.hist-title').textContent === 'Audite os namespaces de HML').querySelector('.hist-pick').click(); return 1");
    const antiga = await until("conversa antiga", () => js("return document.querySelector('#pill-name').textContent === 'k8s-auditor' ? document.querySelector('#model-label').textContent : null"));
    await click("#new-chat");
    await js("localStorage.removeItem('colmeia.model.agent.k8s-auditor'); localStorage.removeItem('colmeia.model.agent.log-hunter'); return 1");
    if (seq !== "Padrão → Padrão → Haiku → Opus → Padrão" || antiga !== "Haiku") throw new Error(JSON.stringify({ seq, antiga }));
    return `k8s-auditor=Haiku, log-hunter=Opus; trocando: ${seq}; conversa antiga do k8s-auditor abre em ${antiga}`;
  });

  await check("modelo e modo: valem na conversa nova e trocam no meio dela", async () => {
    await click("#new-chat");
    // O teste do agente deixou o k8s-auditor escolhido: volta ao Claude sem agente.
    await click("#pill-pick");
    await click('#launch [data-kind="claude"]:not([data-agent])');
    await pick("#model-chip", "Sonnet");
    await pick("#mode-chip", "Plano");
    const chips = await js("return [document.querySelector('#model-label').textContent, document.querySelector('#mode-label').textContent, document.querySelector('#mode-chip').dataset.mode]");
    if (chips.join("|") !== "Sonnet|Plano|plan") throw new Error(JSON.stringify(chips));
    await shot("16-chips-modelo-e-modo");
    await typeAndSend("qual modelo?");
    await replyWith("modelo=sonnet modo=plan");
    // No meio da conversa: set_model e set_permission_mode.
    await pick("#model-chip", "Haiku");
    await pick("#mode-chip", "Aceitar edições");
    await typeAndSend("e o modelo agora?");
    await replyWith("modelo=haiku modo=acceptEdits");
    // Padrão: set_model sem modelo.
    await pick("#model-chip", "Padrão");
    await pick("#mode-chip", "Pede permissão");
    await typeAndSend("modelo padrão?");
    await replyWith("modelo=padrao-falso modo=default");
    const titulo = await js("return document.querySelector('#model-chip').title");
    if (!titulo.includes("padrao-falso")) throw new Error(titulo);
    return `nova: sonnet/plan → no meio: haiku/acceptEdits → padrão/default; dica "${titulo}"`;
  });

  await check("custo: cada resposta mostra duração, tokens e custo; a pílula soma a conversa", async () => {
    // A 3ª resposta pode ainda estar chegando (no CI, mais lento): espera as três.
    const r = await until("três respostas", () => js("const l = [...document.querySelectorAll('#chat-log .turn-meta')].map(x => x.textContent); return l.length === 3 ? { linhas: l, total: document.querySelector('#chat-cost').textContent, dica: document.querySelector('#chat-log .turn-meta').title } : null"));
    // Claude falso: 1,53 s, 1250 tokens e US$ 0,0125 por resposta (acumulado no processo).
    // 0,0125 não é exato em ponto flutuante: a 3ª casa pode arredondar para os dois lados.
    if (r.linhas.length !== 3 || !r.linhas.every((l) => /^1,5 s · 1,3 mil tokens · US\$ 0,01[23]$/.test(l))) throw new Error(JSON.stringify(r));
    if (!/^US\$ 0,03[78] · 3,8 mil tokens$/.test(r.total) || !r.dica.includes("saída: 40")) throw new Error(JSON.stringify(r));
    await shot("17-custo");
    return `${r.linhas[0]} (×3); total ${r.total}`;
  });

  let sessaoModelo = "";
  await check("encerrar fecha o processo; o Histórico abre a conversa sem processo; enviar retoma", async () => {
    const antes = fakeChats();
    await click("#chat-close");
    await until("processo fechado", async () => fakeChats() === antes - 1 || null);
    const tela = await js("return { chatting: document.querySelector('#home').classList.contains('chatting'), msg: document.querySelector('#msg').textContent }");
    if (tela.chatting || !tela.msg.includes("encerrada")) throw new Error(JSON.stringify(tela));
    // Abrir do Histórico: mensagens do transcript, nenhum processo novo.
    await js("[...document.querySelectorAll('#history .hist')].find(x => x.querySelector('.hist-title').textContent === 'qual modelo?').querySelector('.hist-pick').click(); return 1");
    const baloes = await until("conversa aberta", () => js("return document.querySelector('#home').classList.contains('chatting') && document.querySelectorAll('#chat-log .msg-user').length || null"));
    await sleep(1500);
    const lendo = fakeChats();
    if (baloes !== 3 || lendo !== antes - 1) throw new Error(JSON.stringify({ baloes, lendo, antes }));
    sessaoModelo = await invokeAsync("agent_history", {}).then((r) => r.ok.find((h) => h.title === "qual modelo?").session);
    await typeAndSend("volta");
    await replyWith("<strong>volta</strong>");
    const depois = fakeChats();
    if (depois !== antes) throw new Error(JSON.stringify({ antes, depois }));
    return `processos: ${antes} → encerrar ${antes - 1} → abrir do Histórico ${lendo} (${baloes} balões) → enviar ${depois}`;
  });

  await check("resposta que termina fora da tela avisa no rodapé", async () => {
    await typeAndSend("isto demora um pouco");
    await click("#new-chat");
    const msg = await until("aviso", () => js("const m = document.querySelector('#msg').textContent; return m.includes('terminou') ? m : null"), 10000);
    if (!msg.includes("Claude terminou: qual modelo?")) throw new Error(msg);
    return msg;
  });

  await check("exportar a conversa em Markdown", async () => {
    const destino = join(TMP, "conversa");
    const r = await invokeAsync("chat_export", { session: sessaoModelo, title: "qual modelo?", path: destino });
    if (!r.ok?.endsWith("conversa.md")) throw new Error(JSON.stringify(r));
    const md = readFileSync(r.ok, "utf8");
    const esperado = ["# qual modelo?", "- **Agente:** Claude", "## Você\n\nqual modelo?", "## Claude\n\nOlá! Recebi: **qual modelo?**", "## Você\n\nvolta", "## Você\n\nisto demora um pouco"];
    const falta = esperado.filter((e) => !md.includes(e));
    if (falta.length) throw new Error(`falta ${JSON.stringify(falta)} em:\n${md}`);
    // O botão abre o "Salvar como" (não dá para dirigir pelo WebDriver): só
    // confere que fica ativo numa conversa com sessão.
    await js("[...document.querySelectorAll('#history .hist')].find(x => x.querySelector('.hist-title').textContent === 'qual modelo?').querySelector('.hist-pick').click(); return 1");
    const ativo = await until("botão", () => js("const b = document.querySelector('#chat-export'); return !document.querySelector('#chat-tools').hidden && !b.disabled || null"));
    return `${md.split("\n").length} linhas, ${(md.match(/## /g) ?? []).length} seções; botão ativo=${ativo}`;
  });

  await check("chat → terminal → chat: a mesma sessão continua nos dois", async () => {
    const abas = await tabCount();
    const antes = fakeChats();
    await click("#chat-term");
    await until("painel novo", async () => (await tabCount()) === abas + 1 || null);
    const painel = await invokeAsync("list_panes", {}).then((r) => r.ok.find((p) => p.claude_session === sessaoModelo));
    const tela = await js("return document.querySelector('#home').hidden");
    if (!painel || painel.kind !== "claude" || !tela || fakeChats() !== antes - 1) throw new Error(JSON.stringify({ painel, tela, antes, agora: fakeChats() }));
    const linha = cmdlines(process.env.FAKE_CLAUDE.split(/[\\/]/).pop()).find((l) => l.includes(sessaoModelo));
    if (!linha?.includes(`--resume ${sessaoModelo}`)) throw new Error(`linha de comando: ${linha}`);
    await shot("18-chat-no-terminal");
    // De volta: o botão de chat da aba do Claude.
    await until("painel pronto", async () => (await invokeAsync("pane_view", { id: painel.id })).ok?.status.state === "needs_you" || null);
    await click(`[data-pane-tab="${painel.id}"] [data-act="chat"]`);
    const volta = await until("no chat", () =>
      js("return document.querySelector('#home').classList.contains('chatting') ? { baloes: document.querySelectorAll('#chat-log .msg-user').length, abas: new Set([...document.querySelectorAll('[data-pane-tab]')].map(t => t.dataset.paneTab)).size } : null"),
    );
    if (volta.baloes < 4 || volta.abas !== abas) throw new Error(JSON.stringify(volta));
    await shot("19-terminal-no-chat");
    return `painel ${painel.id} com --resume ${sessaoModelo.slice(-6)}; de volta ao chat com ${volta.baloes} balões`;
  });

  await check("painel do Claude abre com o modelo e o modo escolhidos; valores inválidos são recusados", async () => {
    const ok = await invokeAsync("spawn_pane", { kind: "claude", shell: "", cwd: PROJ, agent: null, model: "sonnet", permissionMode: "plan" });
    if (!ok.ok) throw new Error(JSON.stringify(ok));
    const linha = await until("processo", () => cmdlines(process.env.FAKE_CLAUDE.split(/[\\/]/).pop()).find((l) => l.includes("--model sonnet")) ?? null);
    if (!linha.includes("--permission-mode plan")) throw new Error(linha);
    const ruins = [
      await invokeAsync("spawn_pane", { kind: "claude", shell: "", cwd: PROJ, agent: null, model: "--dangerously-skip-permissions", permissionMode: null }),
      await invokeAsync("spawn_pane", { kind: "claude", shell: "", cwd: PROJ, agent: null, model: null, permissionMode: "bypassPermissions" }),
      await invokeAsync("spawn_pane", { kind: "claude", shell: "", cwd: join(TMP, "nao-existe"), agent: null, model: null, permissionMode: null }),
    ];
    await invokeAsync("close_pane", { id: ok.ok.id });
    if (!ruins.every((r) => r.erro)) throw new Error(JSON.stringify(ruins));
    return `${linha.slice(linha.indexOf("--model"), linha.indexOf("--model") + 40)}… | ${ruins.map((r) => r.erro).join(" | ")}`;
  });

  // --- Bloco 0.10: código, subagentes, diff, custos, editor, histórico, notificação ---
  const novaConversa = async () => {
    await click("#new-chat");
    await until("tela inicial", () => js("return !document.querySelector('#home').classList.contains('chatting') ? true : null"));
  };

  await check("bloco de código: linguagem, realce de sintaxe e Copiar", async () => {
    await novaConversa();
    await typeAndSend("mostra codigo");
    const r = await until("bloco", () =>
      js("const b = [...document.querySelectorAll('#chat-log .code-block')].pop(); return b && b.querySelector('.hljs-keyword') ? { lang: b.querySelector('.code-lang').textContent, kw: [...b.querySelectorAll('.hljs-keyword')].map(k => k.textContent), com: !!b.querySelector('.hljs-comment'), cor: getComputedStyle(b.querySelector('.hljs-keyword')).color } : null"),
    );
    if (r.lang !== "python" || !r.kw.includes("def") || !r.com) throw new Error(JSON.stringify(r));
    await click("#chat-log .code-block .code-copy");
    const copiado = await until("copiado", () => js("const b = [...document.querySelectorAll('#chat-log .code-copy')].pop(); return b.textContent === 'Copiado' ? b.textContent : null"), 5000);
    // A área de transferência do Windows (o WebView sem foco não lê).
    const area = execFileSync("powershell", ["-NoProfile", "-Command", "Get-Clipboard -Raw"], { encoding: "utf8" });
    if (!String(area).includes("def soma(a, b):")) throw new Error(`área de transferência: ${area}`);
    await shot("20-bloco-de-codigo");
    return `${r.lang}, palavras-chave ${r.kw.join(",")} em ${r.cor}; ${copiado}`;
  });

  await check("subagente: andamento ao vivo, ferramentas dele e conclusão dentro da linha", async () => {
    await typeAndSend("chama subagente");
    const vivo = await until("andamento", () =>
      js("const r = document.querySelector('#chat-log .tool-agent:last-of-type') && [...document.querySelectorAll('#chat-log .tool-agent')].pop(); return r && r.querySelector('.sub-status').textContent ? { status: r.querySelector('.sub-status').textContent, rodando: r.querySelectorAll('.sub-tool[data-state=running]').length } : null"),
    );
    if (vivo.status !== "Procurando arquivos" || vivo.rodando !== 1) throw new Error(JSON.stringify(vivo));
    const fim = await until("fim", () =>
      js("const r = [...document.querySelectorAll('#chat-log .tool-agent')].pop(); const reply = [...document.querySelectorAll('#chat-log .msg-assistant')].pop()?.textContent; return r.dataset.state === 'done' && reply?.includes('contou') ? { status: r.querySelector('.sub-status').textContent, count: r.querySelector('.sub-count').textContent, tools: [...r.querySelectorAll('.sub-tool')].map(t => t.dataset.state + ':' + t.querySelector('.tool-verb').textContent + ' ' + t.querySelector('.tool-detail').textContent), texto: r.querySelector('.sub-text')?.textContent, tarefa: r.querySelector('.tool-in').textContent, soltos: document.querySelectorAll('#chat-log .thread > .tool-row').length } : null"),
    );
    if (fim.status !== "" || fim.count !== "2 ferramentas" || fim.tools.join("|") !== "done:Procurar arquivos *|done:Ler a.txt" || fim.texto !== "São 2 arquivos." || fim.tarefa !== "Conte os arquivos da pasta.") throw new Error(JSON.stringify(fim));
    await js("[...document.querySelectorAll('#chat-log .tool-agent')].pop().open = true; return 1");
    await shot("21-subagente");
    return `ao vivo "${vivo.status}"; ${fim.count}: ${fim.tools.join(", ")}`;
  });

  await check("diff colorido no pedido de permissão e na linha da edição", async () => {
    await typeAndSend("edita o arquivo");
    const r = await until("cartão", () =>
      js("const c = document.querySelector('#chat-dock .perm .diff'); return c ? { stat: c.querySelector('.diff-stat').textContent, linhas: [...c.querySelectorAll('.dl')].map(l => (l.classList.contains('dl-add') ? '+' : l.classList.contains('dl-del') ? '-' : ' ') + l.querySelector('.dl-text').textContent), arquivo: document.querySelector('#chat-dock .perm .diff-file').textContent, fundo: getComputedStyle(c.querySelector('.dl-add')).backgroundColor } : null"),
    );
    if (r.stat !== "+2 −1" || r.linhas.join("|") !== " a = 1|-b = 2|+b = 20| c = 3|+d = 4" || !r.arquivo.endsWith("app.py")) throw new Error(JSON.stringify(r));
    await shot("22-diff-permissao");
    await click("#chat-dock .perm .btn-accent");
    const linha = await until("linha da edição", () =>
      js("const t = [...document.querySelectorAll('#chat-log .tool-row')].pop(); const reply = [...document.querySelectorAll('#chat-log .msg-assistant')].pop()?.textContent; return reply?.trim() === 'Editado.' && t.querySelector('.diff') ? { add: t.querySelectorAll('.dl-add').length, del: t.querySelectorAll('.dl-del').length, rotulo: t.querySelector('.tool-label').textContent } : 'erro: ' + JSON.stringify({ reply, linha: t?.className, diff: !!t?.querySelector('.diff'), doca: document.querySelector('#chat-dock').textContent.slice(0, 80) })"),
    );
    if (linha.add !== 2 || linha.del !== 1 || linha.rotulo !== "Alteração") throw new Error(JSON.stringify(linha));
    return `${r.stat}: ${r.linhas.join(" / ")} (fundo ${r.fundo})`;
  });

  await check("painel de custos: totais iguais ao registro, gráfico por dia, tabela e períodos", async () => {
    const reg = readFileSync(join(TMP, "data", "custos.jsonl"), "utf8").trim().split("\n").map((l) => JSON.parse(l));
    const custo = reg.reduce((a, t) => a + t.cost, 0);
    await click("#costs-btn");
    const r = await until("painel", () =>
      js("const v = [...document.querySelectorAll('#costs .stat')].map(s => s.querySelector('.stat-value').textContent); return document.querySelector('#costs').open && v.length === 4 ? { v, barras: document.querySelectorAll('#costs .cc-bar').length, colunas: document.querySelectorAll('#costs .cc-hit').length, ativo: document.querySelector('#cost-periods [aria-pressed=true]').textContent, agentes: [...document.querySelectorAll('#costs .cost-two table')[0].querySelectorAll('tbody tr')].map(t => t.firstChild.textContent) } : null"),
    );
    // Mesmo formato do app: 2 casas, até 3 abaixo de US$ 1.
    const esperado = custo.toLocaleString("pt-BR", { minimumFractionDigits: 2, maximumFractionDigits: custo < 1 ? 3 : 2 });
    if (r.v[2] !== String(reg.length) || !r.v[0].includes(esperado) || r.barras !== 1 || r.colunas !== 30 || r.ativo !== "30 dias") throw new Error(JSON.stringify({ r, esperado, n: reg.length }));
    // Dica ao passar o mouse na coluna de hoje.
    await wd("POST", s("/actions"), { actions: [{ type: "pointer", id: "m", actions: [{ type: "pointerMove", origin: { [EL]: await find("#costs .cc-hit:last-of-type") }, x: 0, y: 0 }] }] });
    const dica = await until("dica", () => js("const t = document.querySelector('#cost-tip'); return t.hidden ? null : t.textContent"), 4000);
    await shot("23-custos");
    await click("#cost-periods .seg-btn");
    const sete = await until("7 dias", () => js("return document.querySelectorAll('#costs .cc-hit').length === 7 ? document.querySelector('#cost-periods [aria-pressed=true]').textContent : null"));
    await click("#costs .cost-h .link");
    const tabela = await until("tabela", () => js("const t = document.querySelector('#costs .cost-scroll table'); return t ? t.querySelectorAll('tbody tr').length : null"));
    await click("#costs .cost-h .link");
    await js("document.querySelector('#costs').close(); return 1");
    return `${r.v.join(" · ")} (registro: ${reg.length} respostas, US$ ${esperado}); agentes ${r.agentes.join(",")}; dica "${dica}"; ${sete}; tabela ${tabela} dia(s)`;
  });

  await check("editor de agentes: confere antes de salvar, guarda backup, cria agente e avisa de alteração não salva", async () => {
    await click("#mine-edit");
    const lista = await until("lista", () => js("const f = [...document.querySelectorAll('#ed-list .ed-file')].map(b => b.dataset.file); const t = document.querySelector('#ed-text').value; return f.length && t ? { f, t } : null"));
    if (!lista.f.includes("agents/k8s-auditor.md") || !lista.t.includes("name: k8s-auditor")) throw new Error(JSON.stringify(lista));
    const arquivo = join(PLUGIN, "agents", "k8s-auditor.md");
    const antes = readFileSync(arquivo, "utf8");
    // Nome trocado: não grava.
    await js("const t = document.querySelector('#ed-text'); t.value = t.value.replace('name: k8s-auditor', 'name: outro'); t.dispatchEvent(new Event('input')); return 1");
    await click("#ed-save");
    const erro = await until("erro", () => js("const s = document.querySelector('#ed-status'); return s.dataset.kind === 'error' ? s.textContent : null"));
    if (readFileSync(arquivo, "utf8") !== antes) throw new Error("gravou com erro");
    // Corrigido e com uma linha a mais: grava, com backup.
    await js("const t = document.querySelector('#ed-text'); t.value = t.value.replace('name: outro', 'name: k8s-auditor') + '\\nLinha nova do teste.'; t.dispatchEvent(new Event('input')); return 1");
    await wd("POST", s("/actions"), { actions: [{ type: "key", id: "k", actions: [{ type: "keyDown", value: "" }, { type: "keyDown", value: "s" }, { type: "keyUp", value: "s" }, { type: "keyUp", value: "" }] }] });
    const ok = await until("salvo", () => js("const s = document.querySelector('#ed-status'); return s.textContent.startsWith('Salvo') ? s.textContent : null"));
    if (!readFileSync(arquivo, "utf8").endsWith("Linha nova do teste.")) throw new Error("não gravou");
    const bk = join(TMP, "data", "backups", "agentes");
    const copia = readdirSync(bk).map((d) => readFileSync(join(bk, d, "agents", "k8s-auditor.md"), "utf8"));
    if (copia[0] !== antes) throw new Error("backup diferente");
    // Alteração não salva + trocar de arquivo: pergunta.
    await js("const t = document.querySelector('#ed-text'); t.value += 'x'; t.dispatchEvent(new Event('input')); return 1");
    await click('#ed-list [data-file="permissoes.json"]');
    const pergunta = await js("return !document.querySelector('#ed-unsaved').hidden");
    await click("#ed-u-discard");
    await until("permissoes.json", () => js("return document.querySelector('#ed-path').textContent === 'permissoes.json' ? 1 : null"));
    // Agente novo pelo formulário: aparece na lista de Agentes da barra.
    await click("#ed-new-agent");
    await keysTo("#ed-new-name", "radar-teste");
    await keysTo("#ed-new-desc", "Agente criado no teste");
    await click("#ed-create");
    await until("criado", () => js("return document.querySelector('#ed-path').textContent === 'agents/radar-teste.md' ? 1 : null"));
    await until("na barra", () => js("return document.querySelector('#mine [data-agent=\"radar-teste\"]') ? 1 : null"));
    await shot("24-editor");
    // Agente com navegador: sem site não cria; com site, vai para o cabeçalho.
    await click("#ed-new-agent");
    await keysTo("#ed-new-name", "site-teste");
    await click("#ed-new-nav");
    await click("#ed-create");
    await until("pede um site", () => js("return document.querySelector('#ed-form-note').textContent.includes('pelo menos um site') ? 1 : null"));
    await keysTo("#ed-new-sites", "https://www.olx.com.br/games");
    await shot("24a-editor-navegador");
    await click("#ed-create");
    await until("criado com navegador", () => js("return document.querySelector('#ed-path').textContent === 'agents/site-teste.md' ? 1 : null"));
    if (!/^navegador: olx\.com\.br$/m.test(readFileSync(join(PLUGIN, "agents", "site-teste.md"), "utf8"))) throw new Error("sem a linha navegador:");
    await click('#ed-list [data-file="agents/radar-teste.md"]');
    await until("de volta ao radar-teste", () => js("return document.querySelector('#ed-path').textContent === 'agents/radar-teste.md' ? 1 : null"));
    // Excluir: confirma, some da barra, vai para a lixeira; Desfazer devolve.
    await click("#ed-delete");
    const aviso = await until("confirmação", () => js("const c = document.querySelector('#ed-del-confirm'); return c.hidden ? null : c.textContent"));
    await click("#ed-del-ok");
    await until("fora da barra", () => js("return document.querySelector('#mine [data-agent=\"radar-teste\"]') ? null : 1"));
    if (existsSync(join(PLUGIN, "agents", "radar-teste.md"))) throw new Error("arquivo continua na pasta");
    const lixo = readdirSync(join(TMP, "data", "backups", "agentes")).find((d) => d.includes("_excluido_radar-teste"));
    if (!lixo || !existsSync(join(TMP, "data", "backups", "agentes", lixo, "agents", "radar-teste.md"))) throw new Error("não está na lixeira");
    if (await js("return document.querySelector('#ed-list [data-file=\"agents/radar-teste.md\"]') ? 1 : 0")) throw new Error("continua no editor");
    await shot("24b-editor-excluido");
    await click("#ed-undo");
    await until("restaurado", () => js("return document.querySelector('#ed-path').textContent === 'agents/radar-teste.md' && document.querySelector('#mine [data-agent=\"radar-teste\"]') ? 1 : null"));
    await click("#ed-close");
    return `erro: "${erro.slice(0, 70)}…"; ${ok}; pergunta ao trocar: ${pergunta}; radar-teste criado e na barra; excluído ("${aviso.slice(0, 60)}…") para ${lixo} e restaurado`;
  });

  await check("Histórico: favoritar (sobe ao topo), renomear e busca", async () => {
    const primeira = await until("linhas", () => js("const l = document.querySelector('#history .hist'); return l ? l.dataset.session : null"));
    await js(`document.querySelector('#history .hist[data-session="${primeira}"] .hist-star').click(); return 1`);
    // Favorita vira a primeira linha, acima do cabeçalho "Recentes".
    const fav = await until("favorita", () => js(`const first = document.querySelector('#history > li'); const l = document.querySelector('#history .hist[data-session="${primeira}"]'); const grp = document.querySelector('#history .hist-group'); return l?.classList.contains('pinned') && !l.hidden && first === l && grp?.dataset.group === 'Recentes' ? grp.dataset.group : null`));
    await js(`document.querySelector('#history .hist[data-session="${primeira}"] .hist-rename').click(); return 1`);
    await keysTo("#history .hist-input", "Conversa importante");
    const titulo = await until("renomeada", () => js(`const l = document.querySelector('#history .hist[data-session="${primeira}"] .hist-title'); return l?.textContent === 'Conversa importante' ? l.textContent : null`));
    const h = JSON.parse(readFileSync(join(TMP, "data", "historico.json"), "utf8")).find((e) => e.session === primeira);
    if (!h.pinned || h.custom_title !== "Conversa importante") throw new Error(JSON.stringify(h));
    await js("const i = document.querySelector('#hist-search'); i.value = 'importante'; i.dispatchEvent(new Event('input')); return 1");
    const achou = await js("return [...document.querySelectorAll('#history .hist .hist-title')].map(t => t.textContent)");
    await js("const i = document.querySelector('#hist-search'); i.value = 'zzz-nada'; i.dispatchEvent(new Event('input')); return 1");
    const nada = await js("return document.querySelector('#history .history-empty')?.textContent");
    await js("const i = document.querySelector('#hist-search'); i.value = ''; i.dispatchEvent(new Event('input')); return 1");
    if (achou.join() !== "Conversa importante" || !nada?.includes("zzz-nada")) throw new Error(JSON.stringify({ achou, nada }));
    await shot("25-historico");
    return `favorita no topo + ${fav}; "${titulo}"; busca → ${achou.length}; vazia → "${nada}"`;
  });

  await check("notificação clicada vai direto ao agente que espera", async () => {
    // Finge a janela sem foco (só assim sai notificação do sistema).
    const antes = await js("document.hasFocus = () => false; return document.documentElement.dataset.notification || ''");
    await novaConversa();
    await typeAndSend("pede permissão");
    await until("pedido", () => js("return document.querySelector('#chat-dock .perm') ? 1 : null"));
    const quem = await js("return document.querySelector('#pill-name').textContent");
    // Sai da conversa: outra conversa na tela.
    await novaConversa();
    const env = await until("notificação enviada", () => js("const t = document.documentElement.dataset.notification; return t && t !== arguments[0] ? { token: t } : null", antes), 5000).catch(async (e) => {
      throw new Error(`${e.message}; rodapé: ${await js("return document.querySelector('#msg').textContent")}`);
    });
    const longe = await js("return document.querySelector('#chat-dock .perm') ? 'na conversa' : 'fora'");
    await jsAsync("const [t, done] = arguments; window.__TAURI_INTERNALS__.invoke('plugin:event|emit', { event: 'notification-click', payload: t }).then(() => done(1), (e) => done(String(e)))", env.token);
    const r = await until("foi ao agente", () => js("const c = document.querySelector('#chat-dock .perm'); return c && document.querySelector('#home').classList.contains('chatting') ? { pill: document.querySelector('#pill-name').textContent, pedido: c.querySelector('.perm-title').textContent } : null"), 5000);
    await click("#chat-dock .perm .btn");
    await js("delete document.hasFocus; return 1");
    if (longe !== "fora" || r.pill !== quem) throw new Error(JSON.stringify({ longe, r, quem }));
    return `notificação ${env.token} → clique → ${r.pill}, "${r.pedido}"`;
  });

  await check("tour: mostra cada parte funcionando e devolve a tela como estava", async () => {
    const antes = await js("return { prompt: document.querySelector('#prompt').value, theme: document.documentElement.dataset.theme, skin: document.documentElement.dataset.skin || '' }");
    const viu = {};
    await click("#settings-btn");
    await click("#help-tour");
    const primeira = await until("tour", () => js("const t = document.querySelector('#tour'); return !t.hidden && document.querySelector('#tour-title').textContent ? document.querySelector('#tour-count').textContent : null"));
    const titulos = [];
    // O balão desliza até a parada nova: clica depois que ele para.
    const parado = () => until("balão parado", async () => {
      const a = await js("const r = document.querySelector('#tour-bubble').getBoundingClientRect(); return Math.round(r.left) + ',' + Math.round(r.top)");
      await sleep(120);
      const b = await js("const r = document.querySelector('#tour-bubble').getBoundingClientRect(); return Math.round(r.left) + ',' + Math.round(r.top)");
      return a === b ? 1 : null;
    });
    for (let i = 0; i < 12; i++) {
      await parado();
      const vis = await js("return document.querySelector('#tour').hidden ? null : document.querySelector('#tour-title').textContent");
      if (!vis) break;
      titulos.push(vis);
      if (vis === "Aqui você conversa") viu.digitou = await until("digitando", () => js("const v = document.querySelector('#prompt').value; return v.length > 5 ? v : null"));
      if (vis === "Aqui você conversa") viu.conversa = await until("conversa na prévia", () => js("return document.querySelector('#tour-demo .td-ans.on') ? document.querySelector('#tour-demo .td-user').textContent : null"), 12000);
      if (vis === "Com quem falar") viu.menu = await js("return document.querySelector('#launch').hidden ? null : document.querySelectorAll('#launch .tour-hl').length");
      if (vis === "Pasta, modelo e permissões") viu.modelos = await js("return document.querySelector('#chip-menu').hidden ? null : document.querySelectorAll('#chip-menu .menu-item').length");
      if (vis === "Ligado ao Claude Code") viu.ligacao = await until("terminal na prévia", () => js("return document.querySelectorAll('#tour-demo .td-term > .on').length === 4 && /Este ponto (aceso|mostra)/.test(document.querySelector('#tour-text').textContent) ? 4 : null"), 6000);
      if (vis === "A colmeia ao vivo") viu.mapa = await js("return document.querySelectorAll('#tour-demo .hive-cell').length");
      if (vis === "Quanto custou o mel") viu.custos = await until("colunas", () => js("return document.querySelectorAll('#tour-demo .td-bar.on').length === 7 ? 7 : null"));
      if (vis === "Do seu jeito") {
        const temas = new Set();
        for (let k = 0; k < 8 && temas.size < 3; k++) {
          temas.add(await js("return document.querySelector('#tour-demo .td-theme').textContent"));
          await sleep(500);
        }
        viu.temas = [...temas];
      }
      if (i === 1) {
        await click("#tour-back");
        await parado();
        const back = await js("return document.querySelector('#tour-title').textContent");
        if (back !== titulos[0]) throw new Error(`voltar: ${back}`);
        await click("#tour-next");
        await parado();
      }
      await shot(`26-tour-${i}`);
      await click("#tour-next");
    }
    const fim = await js("return { oculto: document.querySelector('#tour').hidden, pref: localStorage.getItem('colmeia.tourDone'), prompt: document.querySelector('#prompt').value, theme: document.documentElement.dataset.theme, skin: document.documentElement.dataset.skin || '', launch: document.querySelector('#launch').hidden, chip: document.querySelector('#chip-menu').hidden, hl: document.querySelectorAll('.tour-hl').length }");
    const ok = fim.oculto && fim.pref === "1" && titulos.length === 10 && fim.prompt === antes.prompt && fim.theme === antes.theme && fim.skin === antes.skin && fim.launch && fim.chip && fim.hl === 0;
    // Com "reduzir movimento" (o runner do CI tem) os temas não se alternam:
    // a parada mostra todos de uma vez, já no estado final.
    const calmo = await js("return matchMedia('(prefers-reduced-motion: reduce)').matches");
    const temasOk = calmo ? viu.temas?.length === 1 && /mel/.test(viu.temas[0]) && /noite/.test(viu.temas[0]) : viu.temas?.length >= 3;
    const demos = viu.digitou && viu.conversa && viu.menu === 1 && viu.ligacao === 4 && viu.modelos >= 4 && viu.mapa === 6 && viu.custos === 7 && temasOk;
    if (!ok || !demos) throw new Error(JSON.stringify({ fim, antes, viu, titulos }));
    return `${primeira} → ${titulos.length} paradas; caixa "${viu.digitou}"; conversa na prévia; menu e ${viu.modelos} modelos abertos; mapa ${viu.mapa} favos; ${viu.custos} colunas; temas ${viu.temas.join(", ")}${calmo ? " (reduzir movimento)" : ""}; tela restaurada`;
  });

  await check("tour sem agentes: agentes de exemplo, parada final e boas-vindas para criar os seus", async () => {
    // Como quem acabou de baixar: a lista de agentes vazia.
    await js("document.querySelectorAll('#mine [data-agent]').forEach(b => b.remove()); document.querySelector('#mine').hidden = true; return 1");
    await click("#settings-btn");
    await click("#help-tour");
    const viu = {};
    const titulos = [];
    for (let i = 0; i < 14; i++) {
      await sleep(450);
      const vis = await js("return document.querySelector('#tour').hidden ? null : document.querySelector('#tour-title').textContent");
      if (!vis) break;
      titulos.push(vis);
      if (vis === "Com quem falar") viu.menu = await js("return document.querySelectorAll('#launch .menu-item.tour-example').length");
      if (vis === "Sua colmeia") {
        viu.lista = await js("return document.querySelectorAll('#mine .tour-example').length");
        viu.texto = await js("return document.querySelector('#tour-text').textContent");
        await shot("26b-tour-exemplos");
      }
      if (vis === "Agora, a sua colmeia") await shot("26c-tour-crie-a-sua");
      await click("#tour-next");
    }
    const fim = await until("boas-vindas abertas", () => js("return document.querySelector('#welcome').open ? { sobras: document.querySelectorAll('.tour-example').length, mine: document.querySelector('#mine').hidden } : null"), 10000);
    await click("#welcome-skip");
    if (viu.menu !== 4 || viu.lista !== 4 || !viu.texto.includes("exemplo") || titulos.at(-1) !== "Agora, a sua colmeia" || fim.sobras !== 0 || !fim.mine) throw new Error(JSON.stringify({ viu, titulos, fim }));
    // Volta a lista de verdade.
    await js("location.reload(); return 1");
    await until("recarregou", () => js("return document.querySelectorAll('#mine [data-agent]').length > 0 ? 1 : null"), 20000);
    return `${titulos.length} paradas; ${viu.menu} no menu e ${viu.lista} na lista, com "exemplo"; terminou nas boas-vindas; nada sobrou na tela`;
  });

  await check("configurações em linguagem de uso", async () => {
    await click("#settings-btn");
    const h = await js("return [...document.querySelectorAll('#settings h2')].map(x => x.textContent)");
    await click("#settings form > .btn");
    for (const want of ["Conectar ao Claude Code", "Onde ficam meus agentes", "Aparência", "Notificações", "Bem-estar", "Ajuda"]) if (!h.includes(want)) throw new Error(`falta ${want}: ${h.join(" | ")}`);
    return h.join(" · ");
  });

  await check("temas mel e noite: cores próprias, terminal junto, e lembrados", async () => {
    const pick = (v) => js("const s = document.querySelector('#theme-select'); s.value = arguments[0]; s.dispatchEvent(new Event('change')); return 1", v);
    const read = () => js("const r = document.documentElement; return { skin: r.dataset.skin || '', theme: r.dataset.theme, body: getComputedStyle(document.body).backgroundColor, accent: getComputedStyle(r).getPropertyValue('--accent').trim() }");
    const antes = await js("return document.querySelector('#theme-select').value");
    await pick("mel");
    await sleep(200);
    const mel = await read();
    await shot("27-tema-mel");
    await pick("noite");
    await sleep(200);
    const noite = await read();
    await shot("27-tema-noite");
    const salvo = await js("return localStorage.getItem('colmeia.theme')");
    await pick(antes);
    if (mel.skin !== "mel" || mel.theme !== "light" || noite.skin !== "noite" || noite.theme !== "dark" || mel.body === noite.body || salvo !== "noite") throw new Error(JSON.stringify({ mel, noite, salvo }));
    return `mel ${mel.body} ${mel.accent} · noite ${noite.body} ${noite.accent} · volta para "${antes}"`;
  });

  await check("tela inicial sem cartões; conversa com um agente novo pela barra", async () => {
    const w = await invokeAsync("plugin_write", { file: "agents/vagas.md", text: "---\nname: vagas\ndescription: Acha vagas\n---\nVocê acha vagas." });
    if (!w.ok) throw new Error(JSON.stringify(w));
    await novaConversa();
    await until("vagas na barra", () => js("return document.querySelector('#mine [data-agent=\"vagas\"]') ? 1 : null"));
    const cartoes = await js("return document.querySelectorAll('#home-cards, .home-card').length");
    await js("document.querySelector('#mine [data-agent=\"vagas\"]').click(); return 1");
    await typeAndSend("Vagas de hoje");
    const r = await until("conversa", () => js("const u = [...document.querySelectorAll('#chat-log .thread .msg-user')].pop(); return document.querySelector('#home').classList.contains('chatting') && u ? { pill: document.querySelector('#pill-name').textContent, msg: u.textContent } : null"));
    if (cartoes !== 0 || r.pill !== "vagas" || r.msg !== "Vagas de hoje") throw new Error(JSON.stringify({ cartoes, r }));
    return `nenhum cartão; ${r.pill}: "${r.msg}"`;
  });

  await check("memória: o agente propõe, o cartão pergunta, Lembrar grava e o próximo prompt inclui", async () => {
    await until("vagas respondeu", () => js("return document.querySelector('#pill-name').textContent === 'vagas' && document.querySelector('#chat-log .thread .msg-assistant') ? 1 : null"));
    await typeAndSend("lembra que prefiro remotas");
    const card = await until("cartão", () => js("const c = [...document.querySelectorAll('#chat-log .thread .memory-card')].pop(); return c ? { fato: c.querySelector('.memory-text span').textContent, linhaCrua: document.querySelector('#chat-log .thread').textContent.includes('MEMORIA:') } : null"));
    if (card.fato !== "Prefere vagas remotas" || card.linhaCrua) throw new Error(JSON.stringify(card));
    await shot("29-memoria");
    await js("[...document.querySelectorAll('#chat-log .thread .memory-card')].pop().querySelector('.btn.primary').click(); return 1");
    const done = await until("guardado", () => js("const c = [...document.querySelectorAll('#chat-log .thread .memory-card')].pop(); return c.dataset.done ? c.querySelector('.memory-done').textContent : null"));
    const file = readFileSync(join(PLUGIN, "memoria", "vagas.md"), "utf8");
    if (!file.includes("- Prefere vagas remotas")) throw new Error(file);
    // Conversa nova com o vagas: o prompt dele traz a memória.
    await novaConversa();
    await js("document.querySelector('#mine [data-agent=\"vagas\"]').click(); return 1");
    await typeAndSend("oi de novo");
    const prompt = await until("prompt com memória", () => {
      for (const l of cmdlines(process.env.FAKE_CHAT.split(/[\\/]/).pop())) {
        const m = l.match(/--append-system-prompt-file\s+"?([^"]+?agent-prompt-vagas-user\.md)"?/);
        if (m) return readFileSync(m[1], "utf8");
      }
      return null;
    });
    if (!prompt.includes("- Prefere vagas remotas") || !prompt.includes("MEMORIA:")) throw new Error(prompt.slice(0, 400));
    await click("#mine-edit");
    const ed = await until("editor", () => js("return [...document.querySelectorAll('#ed-list .ed-file')].find(b => b.dataset.file === 'memoria/vagas.md')?.textContent ?? null"));
    await js("document.querySelector('#ed-close').click(); return 1");
    return `cartão "${card.fato}" → "${done}"; memoria/vagas.md e prompt do agente com o fato; no editor: "${ed}"`;
  });

  await check("ensinar ao agente: correção vira regra, com diff, e grava ao aprovar", async () => {
    await until("vagas respondeu", () => js("return document.querySelectorAll('#chat-log .thread .msg-assistant').length ? 1 : null"));
    const vis = await js("return !document.querySelector('#chat-teach').hidden");
    await click("#chat-teach");
    const pre = await until("diálogo", () => js("return document.querySelector('#teach').open ? document.querySelector('#teach-text').value : null"));
    await js("document.querySelector('#teach-text').value = 'não, eu quis dizer só Curitiba'; return 1");
    await click("#teach-make");
    const r = await until("regra", () => js("return document.querySelector('#teach-result').hidden ? null : { regra: document.querySelector('#teach-rule').value, arquivo: document.querySelector('#teach-file').textContent, add: [...document.querySelectorAll('#teach-diff .dl-add')].map(x => x.textContent) }"), 25000);
    await shot("30-ensinar");
    await click("#teach-save");
    await until("gravou", () => js("return document.querySelector('#teach').open ? null : 1"));
    const file = readFileSync(join(PLUGIN, "agents", "vagas.md"), "utf8");
    if (!vis || pre !== "oi de novo" || r.regra !== "Busque vagas só em Curitiba." || r.arquivo !== "agents/vagas.md" || !r.add.some((x) => x.includes("Busque vagas só em Curitiba.")) || !file.includes("## Regras aprendidas") || !file.includes("- Busque vagas só em Curitiba.")) throw new Error(JSON.stringify({ vis, pre, r, file }));
    return `"${r.regra}" em ${r.arquivo}; diff +${r.add.length} linhas; gravado`;
  });

  await check("modo privado: sem transcript, fora do Histórico e dos custos; vale só para uma conversa", async () => {
    const hist = () => JSON.parse(readFileSync(join(TMP, "data", "historico.json"), "utf8")).length;
    const custos = () => { try { return readFileSync(join(TMP, "data", "custos.jsonl"), "utf8").split("\n").filter(Boolean).length; } catch { return 0; } };
    const [h0, c0] = [hist(), custos()];
    await novaConversa();
    await click("#private-chip");
    const pressed = await js("return document.querySelector('#private-chip').getAttribute('aria-pressed')");
    await typeAndSend("conversa privado aqui");
    const reply = await until("resposta", async () => ((await lastReply()) ?? "").includes("persist=") ? lastReply() : null);
    await until("terminou", () => js("return document.querySelector('#send').dataset.mode === 'send' ? 1 : null"));
    await sleep(800);
    const badge = await js("return { privada: !document.querySelector('#chat-private').hidden, exportar: document.querySelector('#chat-export').disabled }");
    await shot("31-privado");
    const [h1, c1] = [hist(), custos()];
    await novaConversa();
    const depois = await js("return document.querySelector('#private-chip').getAttribute('aria-pressed')");
    if (pressed !== "true" || !reply.includes("persist=nao") || !badge.privada || !badge.exportar || h1 !== h0 || c1 !== c0 || depois !== "false") throw new Error(JSON.stringify({ pressed, reply: reply.slice(-80), badge, h0, h1, c0, c1, depois }));
    return `persist=nao; Histórico ${h0}→${h1}; custos ${c0}→${c1}; selo "Privada"; próxima conversa volta a normal`;
  });

  await check("dados sensíveis: avisa antes de enviar; Voltar mantém o texto; Ocultar troca e envia", async () => {
    await novaConversa();
    await typeAndSend("meu cpf é 529.982.247-25 e senha: Abc12345");
    const lista = await until("aviso", () => js("return document.querySelector('#sensitive').open ? [...document.querySelectorAll('#sensitive-list li')].map(x => x.textContent) : null"));
    if (lista.join().includes("529.982")) throw new Error(`mostrou inteiro: ${lista}`);
    await shot("32-sensivel");
    await click("#sensitive-edit");
    const ficou = await js("return document.querySelector('#prompt').value");
    await typeAndSend("");
    await until("aviso de novo", () => js("return document.querySelector('#sensitive').open ? 1 : null"));
    await click("#sensitive-hide");
    const enviado = await until("balão", () => js("const u = [...document.querySelectorAll('#chat-log .thread .msg-user')].pop(); return u ? u.textContent : null"));
    if (lista.length !== 2 || !ficou.includes("529.982.247-25") || enviado !== "meu cpf é [CPF oculto] e senha: [senha oculta]") throw new Error(JSON.stringify({ lista, ficou, enviado }));
    return `${lista.join(" · ")} → "${enviado}"`;
  });

  await check("lembrete de pausa: aparece depois do tempo de uso escolhido; Mais tarde esconde", async () => {
    const sel = await js("const s = document.querySelector('#pause-select'); s.value = '30'; s.dispatchEvent(new Event('change')); return localStorage.getItem('colmeia.pause')");
    await js("window.__pauseTick(29); return 1");
    const cedo = await js("return document.querySelector('#pause-note').hidden");
    await js("window.__pauseTick(1); return 1");
    const texto = await until("aviso", () => js("return document.querySelector('#pause-note').hidden ? null : document.querySelector('#pause-text').textContent"));
    await shot("33-pausa");
    await click("#pause-later");
    const some = await js("return document.querySelector('#pause-note').hidden");
    await js("const s = document.querySelector('#pause-select'); s.value = '0'; s.dispatchEvent(new Event('change')); window.__pauseTick(200); return 1");
    const desligado = await js("return document.querySelector('#pause-note').hidden");
    if (sel !== "30" || !cedo || !some || !desligado) throw new Error(JSON.stringify({ sel, cedo, some, desligado }));
    return `29 min: nada; 30 min: "${texto.slice(0, 60)}…"; Mais tarde esconde; Desligado não avisa`;
  });

  await check("ditado: botão do microfone na caixa (Windows)", async () => {
    const r = await js("const m = document.querySelector('#mic'); return { visivel: !m.hidden && m.getBoundingClientRect().width > 0, titulo: m.title }");
    if (!r.visivel) throw new Error(JSON.stringify(r));
    return r.titulo;
  });

  await check("colmeia ao vivo: favo por agente, estados em palavras e clique leva ao agente", async () => {
    await novaConversa();
    await js("document.querySelector('#mine [data-agent=\"k8s-auditor\"]').click(); return 1");
    await typeAndSend("pede permissão");
    await until("pedido", () => js("return document.querySelector('#chat-dock .perm') ? 1 : null"));
    await novaConversa();
    await click("#map-btn");
    const r = await until("mapa", () => js("const cells = [...document.querySelectorAll('#hive-map .hive-cell')]; return document.querySelector('#hive').open && cells.length ? { n: cells.length, estados: Object.fromEntries(cells.map(c => [c.querySelector('.hive-name').textContent, c.dataset.state])), resumo: document.querySelector('#hive-summary').textContent, badge: document.querySelector('#map-count').textContent } : null"));
    await shot("34-colmeia-viva");
    const agentes = await js("return document.querySelectorAll('#mine [data-agent]').length");
    if (r.n !== agentes + 1 || r.estados["k8s-auditor"] !== "needs_you" || !r.resumo.includes("precisa de você")) throw new Error(JSON.stringify(r));
    await js("[...document.querySelectorAll('#hive-map .hive-cell')].find(c => c.querySelector('.hive-name').textContent === 'k8s-auditor').dispatchEvent(new MouseEvent('click', { bubbles: true })); return 1");
    const foi = await until("foi ao agente", () => js("return !document.querySelector('#hive').open && document.querySelector('#chat-dock .perm') ? document.querySelector('#pill-name').textContent : null"));
    await click("#chat-dock .perm .btn");
    if (foi !== "k8s-auditor") throw new Error(foi);
    return `${r.n} favos; ${r.resumo}; badge ${r.badge || "-"}; clique → ${foi}`;
  });

  await check("colmeia crescendo: favos acesos conforme agentes e conversas", async () => {
    await novaConversa();
    const r = await js("return { total: document.querySelectorAll('#growth .growth-cell').length, acesos: document.querySelectorAll('#growth .growth-cell.on').length, dica: document.querySelector('#growth').title }");
    await shot("35-crescendo");
    // 2 por agente, 1 a cada 5 conversas, até 3 pelas favoritas (19 por nível).
    const agentes = await js("return document.querySelectorAll('#mine [data-agent]').length");
    if (r.total !== 19 || r.acesos < Math.min(19, agentes * 2) || !r.dica.includes("favo")) throw new Error(JSON.stringify({ r, agentes }));
    return `${r.acesos} favos acesos; ${r.dica.slice(0, 90)}`;
  });

  await check("mini-colmeia: agente aberto por outro vai ao painel flutuante, não ao grid; needs_you destaca", async () => {
    await novaConversa();
    const emitEv = (event, payload) =>
      jsAsync("const [event, payload, done] = arguments; window.__TAURI_INTERNALS__.invoke('plugin:event|emit', { event, payload }).then(() => done(1), (e) => done('ERRO ' + e));", event, payload);
    const view = { id: 987654, kind: "claude", origin: "agent", nested: true, title: "qa", cwd: TMP, name: "qa", task: null, branch: null, agent: "meus-agentes:qa", status: { state: "working" } };
    await emitEv("pane-created", view);
    const r = await until("painel da mini-colmeia", () =>
      js("const p = document.querySelector('#mini-colmeia'); const tab = document.querySelector('#mini-colmeia .mini-tab[data-pane-tab=\"987654\"] .mini-tab-name'); const noGrid = !document.querySelector('.workspace [data-pane-tab=\"987654\"]'); return p && !p.hidden && tab ? { nome: tab.textContent, noGrid, count: document.querySelector('#mini-count').textContent } : null"));
    if (r.nome !== "qa" || !r.noGrid || r.count !== "1") throw new Error(JSON.stringify(r));
    await emitEv("pane-status", { id: 987654, status: { state: "needs_you", reason: "permission", message: null } });
    const alerta = await until("destaque", () => js("return document.querySelector('#mini-colmeia')?.dataset.alert === 'true' ? 1 : null"));
    await shot("36-mini-colmeia");
    await emitEv("pane-closed", 987654);
    const sumiu = await until("some ao fechar", () => js("const p = document.querySelector('#mini-colmeia'); return p && p.hidden ? 1 : null"));
    return `aba "qa" na mini-colmeia, fora do grid; needs_you destacou (${alerta}); fechou e sumiu (${sumiu})`;
  });

  await check("navegador do agente: janelinha ao vivo, precisa de você, comandos e some ao fechar", async () => {
    const emitNav = (payload) =>
      jsAsync("const [payload, done] = arguments; window.__TAURI_INTERNALS__.invoke('plugin:event|emit', { event: 'navegador', payload }).then(() => done(1), (e) => done('ERRO ' + e));", payload);
    const quadro = await js("const c = document.createElement('canvas'); c.width = 600; c.height = 400; const g = c.getContext('2d'); g.fillStyle = '#6a3fb5'; g.fillRect(0, 0, 600, 400); g.fillStyle = '#fff'; g.font = '40px sans-serif'; g.fillText('Página de teste', 60, 200); return c.toDataURL('image/jpeg').split(',')[1]");
    const tela = { id: "t1", agente: "olx", aberto: true, quadro, url: "https://www.olx.com.br/games", acao: "Lendo a página", ajuda: null, modo: "agente" };
    const ve = () => js("const p = document.querySelector('#navegador'); const v = (s) => p.querySelector(s); return { aberto: !p.hidden, titulo: v('#nav-titulo').textContent, url: v('#nav-url').textContent, estado: v('#nav-estado').textContent, img: v('#nav-img').naturalWidth, assumir: v('#nav-assumir').textContent, pausar: v('#nav-pausar').hidden ? null : v('#nav-pausar').textContent, alerta: p.dataset.alert, abas: v('#nav-abas').hidden ? 0 : v('#nav-abas').children.length }");
    await emitNav(tela);
    const a = await until("tela ao vivo", async () => { const r = await ve(); return r.aberto && r.img === 600 ? r : null; });
    if (a.titulo !== "Navegador · olx" || a.url !== tela.url || a.estado !== "Lendo a página" || a.alerta !== "false" || a.abas) throw new Error(JSON.stringify(a));
    await shot("37-navegador");
    await emitNav({ ...tela, quadro: undefined, ajuda: "faça o login", modo: "pausado" });
    const b = await until("alerta", async () => { const r = await ve(); return r.alerta === "true" ? r : null; });
    if (b.estado !== "Precisa de você: faça o login" || b.img !== 600) throw new Error(JSON.stringify(b));
    await click("#nav-assumir");
    await emitNav({ ...tela, modo: "usuario" });
    const c = await until("no controle", async () => { const r = await ve(); return r.assumir === "Devolver ao agente" ? r : null; });
    const grande = await js("const p = document.querySelector('#navegador'); return p.classList.contains('grande') && !document.querySelector('#nav-janela').hidden && document.activeElement.id === 'nav-tela'");
    if (!grande) throw new Error("não ampliou com o usuário no controle");
    await shot("38-navegador-controle");
    if (c.pausar !== null) throw new Error(JSON.stringify(c));
    const ruim = await invokeAsync("navegador_comando", { id: "t1", comando: "formatar" });
    if (!ruim.erro) throw new Error("aceitou comando desconhecido");
    await emitNav({ ...tela, id: "t2", agente: "<img src=x onerror=alert(1)>" });
    const d = await until("duas abas", async () => { const r = await ve(); return r.abas === 2 ? r : null; });
    await emitNav({ id: "t1", agente: "olx", aberto: false });
    await emitNav({ id: "t2", agente: "x", aberto: false });
    await until("sumiu", async () => ((await ve()).aberto ? null : 1));
    return `"${a.titulo}"; "${b.estado}"; "${c.assumir}"; ${d.abas} abas; fecha com o navegador`;
  });

  const runsText = () => js("return [...document.querySelectorAll('#rt-runs .rt-run')].map(li => li.className.replace('rt-run ', '') + ': ' + li.textContent)");

  await check("rotinas: criar, rodar agora, o registro passa de uma rodada à outra e abre a conversa", async () => {
    await novaConversa();
    await click("#routine-new");
    await until("diálogo", () => js("return document.querySelector('#routine').open ? 1 : null"));
    await keysTo("#rt-name", "Teste e2e");
    await keysTo("#rt-prompt", "rotina-estado confira os itens");
    await js("document.querySelector('#rt-time').value = '17:30'; return 1");
    await click("#rt-time-add");
    await js("[...document.querySelectorAll('#rt-days .seg-btn')].slice(0, 5).forEach(b => b.click()); return 1");
    const dir = await js("return document.querySelector('#rt-dir').textContent");
    await click("#rt-save");
    const salvo = await until("salva", () => js("const t = document.querySelector('#rt-status').textContent; return /^(Salva[ .,]|Não)/.test(t) ? t : null"));
    if (!salvo.startsWith("Salva")) throw new Error(salvo);
    const chips = await js("return [...document.querySelectorAll('#rt-times .rt-chip')].map(c => c.textContent.replace(' ×', '')).join(',')");
    const item = await js("const b = document.querySelector('#routines .routine-item'); return b ? b.querySelector('.nav-label').textContent + ' | ' + b.querySelector('.routine-meta').textContent : null");
    await shot("36-rotina-nova");
    if (dir !== PROJ || chips !== "08:00,17:30" || !item?.startsWith("Teste e2e |")) throw new Error(JSON.stringify({ dir, chips, item }));
    await click("#rt-run");
    const r1 = await until("rodada 1", () => js("const li = document.querySelector('#rt-runs .rt-run.ok'); return li ? li.textContent : null"), 30000);
    const estado = await until("registro", () => js("const t = document.querySelector('#rt-state-text').textContent; return t.includes('item-A') ? t : null"));
    await click("#rt-run");
    const r2 = await until("rodada 2", () => js("const li = document.querySelectorAll('#rt-runs .rt-run.ok'); return li.length === 2 ? li[0].textContent : null"), 30000);
    await js("document.querySelector('#routine details.rt-state').open = true; return 1");
    await shot("37-rotina-execucoes");
    if (!r1.includes("ja-sabia=nao") || !r2.includes("ja-sabia=sim") || r2.includes("<estado>") || r2.includes("Detalhes") || r2.includes("**") || !r2.includes("US$")) throw new Error(JSON.stringify({ r1, r2 }));
    await js("document.querySelector('#rt-runs .rt-run.ok .rt-open').click(); return 1");
    // A pílula troca para o agente logo depois de o diálogo fechar: no CI,
    // mais lento, a primeira leitura ainda dava "Claude". Espera o agente.
    const aberta = await until("conversa aberta", () => js("const n = document.querySelector('#pill-name').textContent; return !document.querySelector('#routine').open && n === 'k8s-auditor' ? n : null")).catch(() => js("return document.querySelector('#pill-name').textContent"));
    // A conversa abriu com as mensagens da rodada, mas fica fora da barra do
    // Histórico (não tira as conversas do usuário pelo limite).
    const msgs = await until("mensagens", () => js("return document.querySelectorAll('#chat-log .thread .msg-assistant').length || null"));
    const naBarra = await js("return [...document.querySelectorAll('#history li.hist')].some(e => e.textContent.includes('Rotina:'))");
    if (aberta !== "k8s-auditor" || naBarra) throw new Error(JSON.stringify({ aberta, naBarra }));
    return `${item}; r2: ${r2.slice(0, 80)}; registro: ${estado.trim()}; conversa aberta com ${msgs} resposta(s), fora da barra`;
  });

  await check("rotinas: sem permissão vira aviso e duas rodadas juntas → a segunda é pulada", async () => {
    await novaConversa();
    await js("document.querySelector('#routines .routine-item').click(); return 1");
    await until("diálogo", () => js("return document.querySelector('#routine').open ? 1 : null"));
    await js("const t = document.querySelector('#rt-prompt'); t.value = 'rotina-negada demora'; return 1");
    await click("#rt-save");
    await until("salva", () => js("return document.querySelector('#rt-status').textContent.startsWith('Salva.') ? 1 : null"));
    await js("document.querySelector('#rt-run').click(); document.querySelector('#rt-run').click(); return 1");
    const rodando = await until("rodando", () => js("return document.querySelector('#routines .routine-item')?.dataset.state === 'run' ? document.querySelector('#routines .routine-meta').textContent : null"), 5000).catch(() => "(não pegou o momento)");
    const runs = await until("as duas", async () => { const r = await runsText(); return r.some((x) => x.startsWith("warn")) && r.some((x) => x.startsWith("muted") && x.includes("pulada")) ? r : null; }, 30000);
    const estado = await js("return document.querySelector('#routines .routine-item').dataset.state");
    await shot("38-rotina-permissao");
    const warn = runs.find((x) => x.startsWith("warn"));
    if (!warn.includes("Precisou de permissão") || !warn.includes("echo oi") || estado !== "warn") throw new Error(JSON.stringify({ runs, estado }));
    return `meta: ${rodando}; ${warn.slice(0, 110)}`;
  });

  await check("rotinas: recurso em uso por outra rotina → a segunda fica adiada dizendo quem usa", async () => {
    // A primeira rotina (do teste anterior) passa a usar "planilha-x" e demora 2,5 s.
    await js("const t = document.querySelector('#rt-prompt'); t.value = 'rotina demora confira'; return 1");
    await keysTo("#rt-resources", "Planilha-X, gmail-teste");
    await click("#rt-save");
    await until("salva A", () => js("return document.querySelector('#rt-status').textContent.startsWith('Salva.') ? 1 : null"));
    const idA = "teste-e2e";
    await click("#routine-close");
    await click("#routine-new");
    await until("diálogo B", () => js("return document.querySelector('#routine').open ? 1 : null"));
    await keysTo("#rt-name", "Teste trava");
    await keysTo("#rt-prompt", "rotina outra");
    await keysTo("#rt-resources", "planilha-x");
    await click("#rt-save");
    await until("salva B", () => js("const t = document.querySelector('#rt-status').textContent; return t.startsWith('Salva') ? t : null"));
    const recursos = await js("return document.querySelector('#rt-resources').value");
    const a = await invokeAsync("routine_run", { id: idA });
    await sleep(700);
    await click("#rt-run");
    const runsB = await until("B adiada", async () => { const r = await runsText(); return r.some((x) => x.includes("adiada")) ? r : null; }, 30000);
    await shot("49-rotina-adiada");
    const adiada = runsB.find((x) => x.includes("adiada"));
    if (a.erro || recursos !== "planilha-x" || !adiada.startsWith("warn") || !adiada.includes("Teste e2e estava usando planilha-x")) throw new Error(JSON.stringify({ a, recursos, runsB }));
    // Depois que A termina, B roda normalmente.
    await sleep(3000);
    await click("#rt-run");
    const ok = await until("B roda", async () => { const r = await runsText(); return r.some((x) => x.startsWith("ok")) ? r : null; }, 30000);
    await click("#rt-delete");
    await click("#rt-delete");
    await until("B apagada", () => js("return [...document.querySelectorAll('#routines .routine-item')].length === 1 || null"));
    await js("document.querySelector('#routines .routine-item').click(); return 1");
    await until("diálogo A", () => js("return document.querySelector('#routine').open ? 1 : null"));
    return `${adiada.slice(0, 120)} → depois: ${ok.find((x) => x.startsWith("ok")).slice(0, 60)}`;
  });

  await check("rotinas: sem nome não salva; apagar pede o segundo clique", async () => {
    await click("#routine-close");
    await click("#routine-new");
    await click("#rt-save");
    const erro = await until("erro", () => js("const t = document.querySelector('#rt-status').textContent; return t.startsWith('Não salvou') ? t : null"));
    await click("#routine-close");
    await js("document.querySelector('#routines .routine-item').click(); return 1");
    await until("diálogo", () => js("return document.querySelector('#routine').open ? 1 : null"));
    await click("#rt-delete");
    const armado = await js("return [document.querySelector('#rt-delete').textContent, document.querySelector('#routine').open, document.querySelectorAll('#routines .routine-item').length]");
    await click("#rt-delete");
    await until("apagada", () => js("return !document.querySelector('#routine').open && document.querySelectorAll('#routines .routine-item').length === 0 ? 1 : null"));
    const lista = await invokeAsync("routines_list", {});
    if (!/nome/i.test(erro) || armado[0] !== "Confirmar: apagar" || !armado[1] || armado[2] !== 1 || lista.ok.rotinas.length !== 0) throw new Error(JSON.stringify({ erro, armado, lista }));
    return `${erro}; 1º clique: "${armado[0]}"`;
  });

  await check("rotinas: Cancelar agendamento para tudo do agente, sem apagar nada", async () => {
    // Duas rotinas do mesmo agente (o padrão), ambas ativas.
    for (const [nome, hora] of [["Cancela A", "09:00"], ["Cancela B", "10:00"]]) {
      await click("#routine-new");
      await until("diálogo", () => js("return document.querySelector('#routine').open ? 1 : null"));
      await keysTo("#rt-name", nome);
      await keysTo("#rt-prompt", "rotina qualquer");
      await js(`document.querySelector('#rt-time').value = '${hora}'; return 1`);
      await click("#rt-time-add");
      await click("#rt-save");
      await until("salva", () => js("return document.querySelector('#rt-status').textContent.startsWith('Salva') ? 1 : null"));
      await click("#routine-close");
    }
    // Abre a primeira e cancela o agendamento do agente inteiro.
    await js("document.querySelector('#routines .routine-item').click(); return 1");
    await until("diálogo", () => js("return document.querySelector('#routine').open ? 1 : null"));
    const agente = await js("return document.querySelector('#rt-agent').value");
    await click("#rt-cancel-agent");
    const armado = await js("return document.querySelector('#rt-cancel-agent').textContent");
    await click("#rt-cancel-agent");
    await until("cancelado", () => js("const t = document.querySelector('#rt-status').textContent; return /Agendamento cancelado/.test(t) ? t : null"));
    const escondeu = await js("return document.querySelector('#rt-cancel-agent').hidden");
    const lista = await invokeAsync("routines_list", {});
    const doAgente = lista.ok.rotinas.filter((r) => r.agente === agente);
    const ativas = doAgente.filter((r) => r.ativa).length;
    await shot("50-rotina-cancelar-agendamento");
    // Limpa: apaga as duas (nenhuma foi apagada pelo cancelamento).
    await click("#rt-delete");
    await click("#rt-delete");
    await until("uma a menos", () => js("return document.querySelectorAll('#routines .routine-item').length === 1 ? 1 : null"));
    await js("document.querySelector('#routines .routine-item').click(); return 1");
    await until("diálogo", () => js("return document.querySelector('#routine').open ? 1 : null"));
    await click("#rt-delete");
    await click("#rt-delete");
    await until("vazio", () => js("return document.querySelectorAll('#routines .routine-item').length === 0 ? 1 : null"));
    if (!/^Confirmar: parar \d+ do agente/.test(armado) || doAgente.length < 2 || ativas !== 0 || !escondeu) {
      throw new Error(JSON.stringify({ armado, doAgente, ativas, escondeu }));
    }
    return `"${armado}" → ${doAgente.length} rotina(s) do agente ${agente} ficaram inativas, nada apagado`;
  });

  // Por último: recarrega a página para o painel novo aparecer.
  await check("imagem: no terminal do Claude vira arquivo, e Ctrl+V dispara o colar do navegador", async () => {
    const id = await jsAsync("const [cwd, done] = arguments; window.__TAURI_INTERNALS__.invoke('spawn_pane', { kind: 'claude', shell: '', cwd, agent: null }).then((v) => done(v.id), (e) => done('ERRO ' + e));", TMP);
    if (typeof id !== "number") throw new Error(String(id));
    await js("location.reload(); return true");
    const ta = `[data-e2e-claude] .xterm-helper-textarea`;
    await until("terminal", () => js("return document.querySelector('.term-host .xterm-helper-textarea') ? true : null"), 20000);
    // Só o painel do Claude trata imagem: acha o que cancela o evento.
    await sleep(1000);
    const pasta = join(TMP, "data", "imagens");
    const antes = readdirSync(pasta).length;
    const n = await js("return document.querySelectorAll('.term-host').length");
    let ok = false;
    for (let i = 0; i < n && !ok; i++) {
      await js(`document.querySelectorAll('[data-e2e-claude]').forEach(e => delete e.dataset.e2eClaude); document.querySelectorAll('.term-host')[${i}].dataset.e2eClaude = ''; return 1`);
      ok = await pasteImage(ta);
    }
    await until("arquivo gravado", async () => readdirSync(pasta).length === antes + 1);
    // Tecla de verdade; o evento é cancelado antes de ler a área de transferência.
    await js("window.__colou = 0; window.addEventListener('paste', (e) => { window.__colou++; e.preventDefault(); e.stopImmediatePropagation(); }, true); document.querySelector('[data-e2e-claude] .xterm-helper-textarea').focus(); return 1");
    const key = (type, value) => ({ type, value });
    await wd("POST", s("/actions"), { actions: [{ type: "key", id: "k", actions: [key("keyDown", "\uE009"), key("keyDown", "v"), key("keyUp", "v"), key("keyUp", "\uE009")] }] });
    const colou = await js("return window.__colou");
    if (!ok || colou !== 1) throw new Error(JSON.stringify({ ok, colou, n }));
    return readdirSync(pasta).join(", ");
  });

  await check("barra: arrastar a borda muda a largura (guardada); duplo clique volta; histórico com o nome do agente", async () => {
    const antes = await js("return document.querySelector('#sidebar-left').getBoundingClientRect().width");
    const alca = await find("#side-resize");
    await wd("POST", s("/actions"), { actions: [{ type: "pointer", id: "m", parameters: { pointerType: "mouse" }, actions: [
      { type: "pointerMove", origin: { [EL]: alca }, x: 0, y: 0 },
      { type: "pointerDown", button: 0 },
      { type: "pointerMove", origin: "pointer", x: 60, y: 0, duration: 200 },
      { type: "pointerMove", origin: "pointer", x: 60, y: 0, duration: 200 },
      { type: "pointerUp", button: 0 },
    ] }] });
    const depois = await until("largura nova", () => js("const w = document.querySelector('#sidebar-left').getBoundingClientRect().width; return w > " + (antes + 80) + " ? { w, salvo: localStorage.getItem('colmeia.sidebar.width') } : null"));
    await shot("44-barra-larga");
    await wd("POST", s("/actions"), { actions: [{ type: "pointer", id: "m", parameters: { pointerType: "mouse" }, actions: [
      { type: "pointerMove", origin: { [EL]: alca }, x: 0, y: 0 },
      { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 },
    ] }] });
    await js("document.querySelector('#side-resize').dispatchEvent(new MouseEvent('dblclick', { bubbles: true })); return 1");
    const volta = await until("padrão", () => js("const w = document.querySelector('#sidebar-left').getBoundingClientRect().width; return Math.abs(w - " + antes + ") < 2 ? w : null"));
    // Histórico: o nome do agente; a conversa renomeada mostra o nome dado.
    const item = await js(`const vis = (e) => getComputedStyle(e).display !== 'none';
      const ls = [...document.querySelectorAll('#history .hist')];
      const comum = ls.find(l => !l.classList.contains('renamed') && l.querySelector('.hist-title').textContent === 'Audite os namespaces de HML');
      const ren = ls.find(l => l.classList.contains('renamed'));
      return { comum: comum && [...comum.querySelectorAll('.hist-agent, .hist-title, .hist-when')].filter(vis).map(e => e.className + '=' + e.textContent),
               ren: ren && [...ren.querySelectorAll('.hist-agent, .hist-title, .hist-when')].filter(vis).map(e => e.textContent) }`);
    if (!depois.salvo || item.comum?.length !== 1 || !/^hist-agent=k8s-auditor$/.test(item.comum[0]) || item.ren?.length !== 1 || item.ren[0] !== "Conversa importante") throw new Error(JSON.stringify({ depois, item }));
    await shot("47-historico-agente");
    return `${Math.round(antes)} px → ${Math.round(depois.w)} px (guardado ${Math.round(Number(depois.salvo))}) → duplo clique ${Math.round(volta)} px; histórico mostra "${item.comum[0].split("=")[1]}" e a renomeada "${item.ren[0]}"`;
  });

  await check("histórico: seção Recentes recolhe e expande (lista corrida como no Claude), e fica guardado", async () => {
    // O cabeçalho pode estar sob o rodapé fixo da barra: rola até ele antes.
    const clickFolder = async (css) => { await js("document.querySelector(arguments[0])?.scrollIntoView({ block: 'center' }); return 1", css); await click(css); };
    const estado = () => js(`const g = document.querySelector('#history .hist-group[data-group="Recentes"]');
      if (!g) return null;
      const rows = []; let n = g.nextElementSibling; while (n && n.classList.contains('hist')) { rows.push(n); n = n.nextElementSibling; }
      return { aberta: g.dataset.open, conta: g.querySelector('.hist-count').textContent, visiveis: rows.filter(r => !r.hidden && getComputedStyle(r).display !== 'none').length, total: rows.length };`);
    const antes = await estado();
    // Não deve sobrar nenhuma pasta de data (Hoje, Ontem, Últimos 7 dias...).
    const datas = await js(`return [...document.querySelectorAll('#history .hist-group')].map(g => g.dataset.group).filter(n => n !== 'Recentes')`);
    if (!antes || antes.aberta !== "true" || antes.visiveis !== antes.total || datas.length) throw new Error(JSON.stringify({ antes, datas }));
    await shot("48-historico-recentes");
    await clickFolder('#history .hist-group[data-group="Recentes"] .hist-folder');
    const fechada = await estado();
    const salvo = await js("return localStorage.getItem('colmeia.history.folder.Recentes')");
    await clickFolder('#history .hist-group[data-group="Recentes"] .hist-folder');
    const reaberta = await estado();
    if (fechada.visiveis !== 0 || salvo !== "0" || reaberta.visiveis !== reaberta.total) throw new Error(JSON.stringify({ fechada, salvo, reaberta }));
    return `Recentes (${antes.conta}) abre/fecha; guardado=${salvo}; sem pastas de data`;
  });

  await check("modo de janela: a escolha é salva e volta; modo inválido é recusado", async () => {
    const inicial = await invokeAsync("window_mode", {});
    await invokeAsync("set_window_mode", { mode: "maximizada" });
    const salvo = await invokeAsync("window_mode", {});
    // Modo inválido não grava: continua "maximizada".
    const recusa = await invokeAsync("set_window_mode", { mode: "abc" });
    const depoisDoLixo = await invokeAsync("window_mode", {});
    // Sem borda → Tela cheia tem de preencher a tela (não herdar os ~60 px a
    // menos do modo sem borda). Mede a altura útil contra a da tela.
    await invokeAsync("set_window_mode", { mode: "sem-borda" });
    await invokeAsync("set_window_mode", { mode: "cheia" });
    await sleep(400);
    const cheia = await js("return { ih: window.innerHeight, sh: screen.height }");
    const preenche = cheia.sh > 0 && cheia.ih >= cheia.sh - 4;
    // Volta para janela normal para não atrapalhar os testes seguintes.
    await invokeAsync("set_window_mode", { mode: "janela" });
    const voltou = await invokeAsync("window_mode", {});
    if (salvo?.ok !== "maximizada" || !recusa?.erro || depoisDoLixo?.ok !== "maximizada" || !preenche || voltou?.ok !== "janela") throw new Error(JSON.stringify({ inicial, salvo, recusa, depoisDoLixo, cheia, voltou }));
    return `maximizada → lixo recusado (${recusa.erro.slice(0, 32)}) → sem-borda → cheia preenche (${cheia.ih}/${cheia.sh}) → janela`;
  });

  await check("backup: sem configurar, a tela abre no formulário do GitHub", async () => {
    const st = await invokeAsync("backup_status", {});
    // Fecha qualquer diálogo aberto e abre Configurações › Backup.
    await js("document.querySelectorAll('dialog[open]').forEach((d) => d.close()); return 1");
    await click("#settings-btn");
    await until("status do backup", () => js("const t = document.querySelector('#backup-status').textContent; return t && t !== 'verificando…' ? t : null"));
    await click("#backup-open");
    const form = await until("formulário", () => js("const d = document.querySelector('#backup'); if (!d || !d.open) return null; const n = d.querySelectorAll('.bk-input').length; const btn = [...d.querySelectorAll('button')].some((b) => /Criar e fazer/.test(b.textContent)); return { n, btn, status: document.querySelector('#backup-status').textContent }; "));
    await js("document.querySelector('#backup').close(); document.querySelector('#settings').close(); return 1");
    // Não configurado de início; o formulário tem os quatro campos e o botão de criar.
    if (st?.ok?.configurado !== false || form.n < 4 || !form.btn || !/não configurado/.test(form.status)) throw new Error(JSON.stringify({ st, form }));
    return `não configurado → formulário com ${form.n} campos e botão de criar`;
  });

  await check("versão nova: só pinta a barra de amarelo; o aviso abre no clique e nada atualiza sozinho", async () => {
    writeFileSync(join(TMP, "fake-update.txt"), "9.9.9");
    // A primeira procura roda 5 s depois de abrir: recarrega para ela achar a 9.9.9 sozinha.
    await js("location.reload(); return 1");
    const r = await until("selo", () => js("const b = document.querySelector('#version-badge'); const i = document.querySelector('#version-btn'); return b && !b.hidden ? { cortado: b.scrollWidth > b.clientWidth + 1, selo: b.textContent, cor: getComputedStyle(i).color, estado: i.dataset.update } : null"), 30000);
    if (r.selo !== "Nova versão disponível" || r.estado !== "true" || r.cortado) throw new Error(JSON.stringify(r));
    await sleep(2500);
    if (await js("return document.querySelector('#update').open")) throw new Error("o aviso abriu sozinho");
    await shot("42-versao-nova");
    await click("#version-btn");
    const d = await until("aviso", () => js("const d = document.querySelector('#update'); return d.open ? { agora: document.querySelector('#update-now').textContent, depois: document.querySelector('#update-later').textContent } : null"));
    await sleep(2000);
    const still = await js("return { aberto: document.querySelector('#update').open, botao: document.querySelector('#update-now').textContent }");
    if (d.agora !== "Atualizar agora" || !still.aberto || still.botao !== "Atualizar agora") throw new Error(JSON.stringify({ d, still }));
    await click("#update-later");
    const after = await js("return { aberto: document.querySelector('#update').open, selo: !document.querySelector('#version-badge').hidden }");
    if (after.aberto || !after.selo) throw new Error(JSON.stringify(after));
    rmSync(join(TMP, "fake-update.txt"));
    return `selo "${r.selo}" (cor ${r.cor}); aviso só no clique, com "${d.agora}" e "${d.depois}"; depois de adiar o selo continua`;
  });

  await check("Custos › Uso do plano: sessão e semana como no claude.ai", async () => {
    const agora = Math.floor(Date.now() / 1000);
    writeFileSync(join(TMP, "data", "uso-plano.json"), JSON.stringify({ at: agora, five_hour: { utilization: 0.19, resets_at: agora + 3 * 3600 + 23 * 60 }, seven_day: { utilization: 0.44, resets_at: agora + Math.round(3.5 * 86400) } }));
    await click("#costs-btn");
    await click('#cost-tabs [data-tab="uso"]');
    const u = await until("uso", () => js("const rows = [...document.querySelectorAll('#use-body .use-row')]; return rows.length === 2 ? { status: document.querySelector('.use-status').textContent, linhas: rows.map(r => [r.querySelector('.use-name').textContent, r.querySelector('.use-reset').textContent, r.querySelector('.use-pct').textContent, r.querySelector('.use-now-label').textContent]), periodos: document.querySelector('#cost-periods').hidden } : null"));
    if (u.linhas[0][2] !== "19%" || u.linhas[1][2] !== "44%" || !u.linhas[0][3].startsWith("Agora: 1 h 37 min de 5 h") || u.linhas[1][3] !== "Agora: dia 4 de 7" || !u.periodos || !u.status.startsWith("Dentro do previsto")) throw new Error(JSON.stringify(u));
    await shot("43-uso-do-plano");
    // Tempo real: uso novo no arquivo (como depois de uma resposta) aparece sem clicar.
    writeFileSync(join(TMP, "data", "uso-plano.json"), JSON.stringify({ at: agora + 1, five_hour: { utilization: 0.31, resets_at: agora + 3 * 3600 + 23 * 60 }, seven_day: { utilization: 0.45, resets_at: agora + Math.round(3.5 * 86400) } }));
    await until("31% sem clicar", () => js("const p = document.querySelector('#use-body .use-pct'); return p && p.textContent === '31%' || null"), 20000);
    await click('#cost-tabs [data-tab="custos"]');
    await js("document.querySelector('#costs').close(); return 1");
    return `${u.status} | ${u.linhas.map((l) => l.join(" · ")).join(" | ")}`;
  });

  await check("depois de atualizar: janela de novidades e tour da abelha nas coisas novas", async () => {
    const pkg = JSON.parse(readFileSync(join(process.cwd(), "package.json"), "utf8")).version;
    await js("localStorage.setItem('colmeia.lastVersion', '0.12.1'); localStorage.setItem('colmeia.welcomeDone', '1'); location.reload(); return 1");
    const n = await until("novidades", () => js("const d = document.querySelector('#news'); return d && d.open ? { t: document.querySelector('#news-title').textContent, itens: document.querySelectorAll('#news-list li').length } : null"), 30000);
    if (n.t !== `Novidades do Colmeia ${pkg}` || n.itens < 3) throw new Error(JSON.stringify(n));
    await shot("40-novidades");
    await click("#news-tour");
    const parada = await until("abelha", () => js("const t = document.querySelector('#tour'); return t && !t.hidden ? document.querySelector('#tour-title').textContent : null"));
    await shot("41-novidades-tour");
    await js("document.querySelector('#tour-skip').click(); return 1");
    const visto = await js("return localStorage.getItem('colmeia.lastVersion')");
    if (visto !== pkg) throw new Error(`lastVersion=${visto}`);
    return `"${n.t}" com ${n.itens} itens; tour começa em "${parada}"`;
  });
} catch (e) {
  failures++;
  console.log(`❌ fatal: ${e.message}`);
} finally {
  if (session) await wd("DELETE", s("")).catch(() => {});
  driver.kill();
  try {
    // Só o Claude falso; o app de teste fecha com a sessão do WebDriver.
    execFileSync("taskkill", ["/F", "/IM", process.env.FAKE_CLAUDE.split(/[\\/]/).pop()], { stdio: "ignore" });
    execFileSync("taskkill", ["/F", "/IM", process.env.FAKE_CHAT.split(/[\\/]/).pop()], { stdio: "ignore" });
  } catch {}
  // Dados, WebView2 e plugin de teste. O WebView2 solta os arquivos alguns
  // segundos depois de fechar: tenta de novo antes de desistir.
  try {
    rmSync(TMP, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
  } catch (e) {
    console.log(`(pasta de teste não apagada: ${TMP}: ${e.message})`);
  }
}
console.log(failures ? `\n${failures} falha(s)` : "\ntudo passou");
process.exit(failures ? 1 : 0);
