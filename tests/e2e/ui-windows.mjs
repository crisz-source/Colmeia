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
import { mkdirSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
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

  await check("duas colunas: Meus agentes e Histórico à esquerda, sem barra da direita", async () => {
    const r = await js(`const b = (s) => document.querySelector(s)?.getBoundingClientRect();
      return { vw: window.innerWidth, left: b('#sidebar-left'), main: b('.main'), mine: b('#mine-group'), hist: b('#history-group'),
        direita: !!document.querySelector('#sidebar-right, #projects, #explorer, #toggle-right'),
        launchNaBarra: !!document.querySelector('.toolbar #launch'), toolbar: !!document.querySelector('.toolbar #layouts') }`);
    if (!(r.left.right <= r.main.left + 1) || Math.abs(r.main.right - r.vw) > 2) throw new Error(JSON.stringify(r));
    if (r.direita || !r.launchNaBarra || !r.toolbar || !(r.mine.bottom <= r.hist.top + 1)) throw new Error(JSON.stringify(r));
    await shot("01-escuro-vazio");
    return `esq ${Math.round(r.left.width)}px | centro ${Math.round(r.main.width)}px`;
  });

  await check("Histórico mostra a sessão guardada com título do transcript", async () => {
    const r = await until("linha do histórico", () =>
      js("const l = document.querySelector('#history .hist'); return l ? [l.querySelector('.hist-agent').textContent, l.querySelector('.hist-title').textContent, l.querySelector('.hist-when').textContent] : null"),
    );
    if (r.join("|") !== "k8s-auditor|Audite os namespaces de HML|3h") throw new Error(JSON.stringify(r));
    return r.join(" · ");
  });

  await check("rodapé mostra a versão do Colmeia", async () => {
    const esperada = `v${JSON.parse(readFileSync(join(import.meta.dirname, "..", "..", "src-tauri", "tauri.conf.json"), "utf8")).version}`;
    await until("versão no rodapé", async () => (await js("return document.querySelector('#app-version').textContent")) === esperada);
    return esperada;
  });

  await check("Novo terminal junta Claude e os shells", async () => {
    const items = await js("return [...document.querySelectorAll('#launch [data-kind]')].map(b => b.dataset.kind + ':' + b.textContent)");
    if (items[0] !== "claude:Claude" || !items.slice(1).every((i) => i.startsWith("shell:"))) throw new Error(JSON.stringify(items));
    return items.join(", ");
  });

  await check("Meus agentes lista os agentes do plugin configurado", async () => {
    const r = await until("lista", () =>
      js("const b = [...document.querySelectorAll('#mine button')]; return b.length ? { itens: b.map(x => x.textContent + ' (' + x.title + ')'), nota: document.querySelector('#mine-note').textContent } : null"),
    );
    if (r.itens.join() !== "k8s-auditor (Auditor de teste)" || !r.nota.includes("meus-agentes")) throw new Error(JSON.stringify(r));
    return `${r.itens.join()} · ${r.nota}`;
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

  await check("precisa de você: título da janela e notificação com a janela sem foco", async () => {
    // Destacar um shell tira o foco da janela principal (a destacada ganha).
    await click('#launch [data-kind="shell"]');
    const shellId = await until("shell", () => js("return document.querySelector('[data-pane-tab]')?.dataset.paneTab"));
    await js(`window.__TAURI_INTERNALS__.invoke('popout_pane', { id: ${shellId} }); return true`);
    await sleep(2500);
    const focus = await js("return document.hasFocus()");
    // Clique de DOM: o clique do WebDriver devolve o foco à janela.
    await js(`document.querySelector('#launch [data-kind="claude"]').click(); return true`);
    await until("badge precisa de você", () => js("return [...document.querySelectorAll('.badge')].some(b => b.dataset.state === 'needs_you')"), 20000);
    const focusAtNeed = await js("return document.hasFocus()");
    // No runner do GitHub o foco nem sempre sai da janela; à mão, isso
    // quer dizer que o teste não exercitou a notificação.
    if (focusAtNeed && !process.env.CI) throw new Error("a janela principal voltou a ter foco: o teste não exercita a notificação");
    const title = await until("título com contador", async () => {
      const t = await winTitle();
      return String(t).includes("precisa") ? t : null;
    });
    await sleep(2500); // agrupamento (1,2 s) + aparecer a notificação
    // Só o canto onde a notificação aparece (não a tela inteira). Sem sessão
    // gráfica (CI), a captura falha e o teste segue.
    const corner = join(OUT, "06-canto-notificacao.png").replace(/\\/g, "\\\\");
    try {
      execFileSync("powershell.exe", ["-NoProfile", "-Command", `Add-Type -MemberDefinition '[DllImport(\"user32.dll\")] public static extern bool SetProcessDPIAware();' -Name U -Namespace W; [W.U]::SetProcessDPIAware() | Out-Null; Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $w=[Math]::Min(700,$b.Width); $h=[Math]::Min(500,$b.Height); $bmp=New-Object System.Drawing.Bitmap $w,$h; $g=[System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($b.Width-$w,$b.Height-$h,0,0,(New-Object System.Drawing.Size $w,$h)); $bmp.Save('${corner}')`], { stdio: "ignore" });
    } catch {}
    const msg = await js("return document.querySelector('#msg').textContent");
    if (msg.includes("notificar")) throw new Error(msg);
    await shot("06-precisa-de-voce");
    const note = focusAtNeed ? " (notificação não exercitada: a janela estava com foco)" : "";
    return `janela principal com foco=${focus}; título "${title}"; mensagem de erro: "${msg}"${note}`;
  });

  await check("clicar num agente abre o painel dele", async () => {
    const before = await tabCount();
    await click("#mine button");
    const label = await until("aba do agente", async () =>
      (await tabCount()) === before + 1 ? js("return [...document.querySelectorAll('[data-pane-tab]')].map(t => t.textContent).find(t => t.includes('k8s-auditor'))") : null,
    );
    await shot("07-meus-agentes");
    return `aba "${label}"`;
  });

  await check("clicar numa sessão do histórico retoma o agente", async () => {
    const before = await tabCount();
    await click("#history .hist-pick");
    await until("aba retomada", async () => (await tabCount()) === before + 1);
    const open = await until("linha marcada como aberta", () => js("return document.querySelector('#history .hist.open') ? true : null"));
    await shot("08-historico-retomado");
    return `abas ${before} → ${before + 1}; linha aberta=${open}`;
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
