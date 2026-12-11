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
import { mkdirSync, mkdtempSync, openSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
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
};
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
const agora = Math.floor(Date.now() / 1000);
writeFileSync(join(TMP, "data", "historico.json"), JSON.stringify([
  { session: "11111111-2222-3333-4444-555555555555", agent: "meus-agentes:k8s-auditor", cwd: TMP, transcript: TRANSCRIPT, started_at: agora - 7200, updated_at: agora - 3 * 3600 },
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
  }
}
const groups = () => js("return [...document.querySelectorAll('.dv-groupview')].map(g => { const r = g.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top), Math.round(r.width), g.querySelectorAll('[data-pane-tab]').length]; })");
const tabCount = () => js("return new Set([...document.querySelectorAll('[data-pane-tab]')].map(t => t.dataset.paneTab)).size");
const winTitle = () => jsAsync("const done = arguments[0]; window.__TAURI_INTERNALS__.invoke('plugin:window|title', { label: 'main' }).then(done, (e) => done('ERRO ' + e));");

await sleep(1500);
try {
  session = (await wd("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: BIN } } } })).sessionId;
  await until("app carregado", () => js("return document.querySelectorAll('#launch [data-kind]').length > 1"), 30000);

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

  await check("agente novo na pasta aparece ao voltar para a janela, sem reiniciar", async () => {
    writeFileSync(join(PLUGIN, "agents", "log-hunter.md"), "---\nname: log-hunter\ndescription: Caçador de teste\n---\nVocê é...");
    await js("window.dispatchEvent(new Event('focus')); return 1");
    const itens = await until("lista nova", () =>
      js("const b = [...document.querySelectorAll('#mine button')].map(x => x.textContent); return b.length === 2 ? b : null"),
    );
    if (itens.join() !== "k8s-auditor,log-hunter") throw new Error(JSON.stringify(itens));
    return itens.join(", ");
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

  // Digita na caixa e dá Enter (teclas de verdade, pelo WebDriver).
  const typeAndSend = async (text) => {
    const el = await find("#prompt");
    await wd("POST", s(`/element/${el}/value`), { text: `${text}` });
  };
  const lastReply = () => js("const r = [...document.querySelectorAll('#chat-log .thread .msg-assistant')].pop(); return r ? r.innerHTML : null");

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
    const vazio = await until("aviso", async () => (await slashItems())?.vazio);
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
