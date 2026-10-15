// Teste ponta a ponta do grid, pelo protocolo WebDriver (tauri-driver).
// Uso: rodado por scripts/e2e-webdriver.sh, que prepara Xvfb, D-Bus e driver.
import { execSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";

const BIN = process.env.COLMEIA_BIN;
const OUT = process.env.E2E_OUT ?? "e2e-out";
const DRIVER = "http://127.0.0.1:4444";
// Chave fixa do W3C WebDriver para referência de elemento.
const EL = "element-6066-11e4-a52e-4f735466cecf";

let session;
let failures = 0;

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

async function until(what, fn, timeoutMs = 15000) {
  const t0 = Date.now();
  let last;
  while (Date.now() - t0 < timeoutMs) {
    last = await fn();
    if (last) return Date.now() - t0;
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`timeout esperando: ${what} (último valor: ${JSON.stringify(last)})`);
}

async function check(name, fn) {
  try {
    const detail = await fn();
    console.log(`✅ ${name}${detail ? ` — ${detail}` : ""}`);
  } catch (e) {
    failures++;
    console.log(`❌ ${name}\n   ${e.message}`);
    await shot(`falha-${name.replace(/\W+/g, "-")}`).catch(() => {});
  }
}

// Processos filhos do app que são terminais (exclui os do WebKit).
function paneProcesses() {
  const app = execSync(`pgrep -fx '${BIN}' || true`).toString().trim().split("\n")[0];
  if (!app) return [];
  return execSync(`ps -o args= --ppid ${app} || true`)
    .toString()
    .trim()
    .split("\n")
    .filter((l) => l && !l.includes("WebKit"));
}
function rssMiB() {
  const app = execSync(`pgrep -fx '${BIN}'`).toString().trim().split("\n")[0];
  const pids = [app, ...execSync(`pgrep -P ${app} -f WebKit || true`).toString().trim().split("\n").filter(Boolean)];
  const kb = execSync(`ps -o rss= -p ${pids.join(",")}`).toString().trim().split(/\s+/).map(Number);
  return Math.round(kb.reduce((a, b) => a + b, 0) / 1024);
}

const paneCount = () => js("return document.querySelectorAll('.pane').length");
const paneTexts = () => js("return [...document.querySelectorAll('.pane')].map(p => p.querySelector('.xterm-rows')?.textContent ?? '')");

session = (await wd("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: BIN } } } })).sessionId;

try {
  await check("estado vazio aparece ao abrir", async () => {
    await until("estado vazio", () => js("return !!document.querySelector('.empty-state button')"));
    await until("lista de shells", () => js("return document.querySelectorAll('#shells button').length > 0"));
    const shells = await js("return [...document.querySelectorAll('#shells button')].map(b => b.textContent)");
    await shot("01-vazio");
    return `shells: ${shells.join(", ")}`;
  });

  await check("clicar em Shell abre 1 terminal com processo real", async () => {
    await click('#launch [data-kind="shell"]');
    await until("1 painel", async () => (await paneCount()) === 1);
    await until("1 processo", () => paneProcesses().length === 1);
    await until("prompt no painel", async () => (await paneTexts())[0].includes("$"));
  });

  await check("preset 2×2 completa até 4 painéis", async () => {
    await click('#layouts [data-n="2"]');
    await until("4 painéis", async () => (await paneCount()) === 4);
    await until("4 processos", () => paneProcesses().length === 4);
    const cols = await js("return getComputedStyle(document.querySelector('#workspace')).gridTemplateColumns.split(' ').length");
    if (cols !== 2) throw new Error(`grid com ${cols} colunas, esperado 2`);
    await shot("02-grid-2x2");
  });

  await check("enviar a todos chega em cada painel com o seu próprio id", async () => {
    await until("prompts", async () => (await paneTexts()).every((t) => t.includes("$")));
    await type("#broadcast input", "echo eco-$COLMEIA_PANE_ID");
    await click('#broadcast button[type="submit"]');
    await until("eco nos 4", async () => (await paneTexts()).every((t) => /eco-\d+/.test(t.split("echo")[1] ?? "")));
    const ids = (await paneTexts()).map((t) => t.match(/eco-(\d+)(?!.*eco-)/s)?.[1]);
    if (new Set(ids).size !== 4) throw new Error(`ids repetidos ou ausentes: ${ids}`);
    await shot("03-broadcast");
    return `ids ${ids.join(",")}`;
  });

  await check("preset 4×4 completa até 16, em grid 4 colunas", async () => {
    const ms = await (async () => {
      await click('#layouts [data-n="4"]');
      return until("16 processos", () => paneProcesses().length === 16, 30000);
    })();
    if ((await paneCount()) !== 16) throw new Error(`painéis: ${await paneCount()}`);
    const cols = await js("return getComputedStyle(document.querySelector('#workspace')).gridTemplateColumns.split(' ').length");
    if (cols !== 4) throw new Error(`grid com ${cols} colunas`);
    await until("16 prompts", async () => (await paneTexts()).every((t) => t.includes("$")), 30000);
    await shot("04-grid-4x4");
    return `16 processos em ${ms} ms; memória app+WebKit ${rssMiB()} MiB`;
  });

  await check("preset menor nunca fecha painel", async () => {
    await click('#layouts [data-n="2"]');
    await new Promise((r) => setTimeout(r, 500));
    const n = await paneCount();
    const msg = await js("return document.querySelector('#msg').textContent");
    if (n !== 16) throw new Error(`painéis: ${n}`);
    if (!msg.includes("Já há 16")) throw new Error(`mensagem: ${msg}`);
    return `mensagem: "${msg}"`;
  });

  await check("limite de 16: clicar em Shell não abre o 17º", async () => {
    await click('#launch [data-kind="shell"]');
    await new Promise((r) => setTimeout(r, 500));
    if ((await paneCount()) !== 16 || paneProcesses().length !== 16) throw new Error("passou do limite");
    return `mensagem: "${await js("return document.querySelector('#msg').textContent")}"`;
  });

  await check("fechar painel encerra o processo dele", async () => {
    await click(".pane:first-child .pane-close");
    await until("15 painéis", async () => (await paneCount()) === 15);
    await until("15 processos", () => paneProcesses().length === 15, 5000);
  });

  await check("16 painéis gerando saída ao mesmo tempo (seq 1 200000)", async () => {
    await click('#launch [data-kind="shell"]');
    await until("16 prompts", async () => (await paneCount()) === 16 && (await paneTexts()).every((t) => t.includes("$")), 20000);
    const before = rssMiB();
    await type("#broadcast input", "clear; seq 1 200000 | tail -c 4000000 >/dev/tty; echo fim-$((40+2))");
    const t0 = Date.now();
    await click('#broadcast button[type="submit"]');
    await until("fim nos 16", async () => (await paneTexts()).every((t) => t.includes("fim-42")), 120000);
    const ms = Date.now() - t0;
    const t1 = Date.now();
    await js("return document.querySelector('#broadcast input').value");
    const ui = Date.now() - t1;
    await shot("05-flood");
    return `${ms} ms para 16 × ~1,3 MB; memória ${before} → ${rssMiB()} MiB; ida e volta da UI depois: ${ui} ms`;
  });

  await check("Personalizado roda o comando digitado", async () => {
    await click(".pane:first-child .pane-close");
    await until("15", async () => (await paneCount()) === 15);
    await click('#launch [data-kind="custom"]');
    await until("campo visível", () => js("return !document.querySelector('#custom-cmd').hidden"));
    if ((await paneCount()) !== 15) throw new Error("abriu painel com comando vazio");
    await type("#custom-cmd", "echo custom-$((6*7)); sleep 30");
    await until("16 painéis", async () => (await paneCount()) === 16);
    await until("saída do comando", async () => (await paneTexts()).at(-1).includes("custom-42"));
    const title = await js("return [...document.querySelectorAll('.pane-title')].at(-1).textContent");
    return `título: "${title}"`;
  });

  await check("shell fora de /etc/shells é recusado pelo backend", async () => {
    // Canais válidos (formato __CHANNEL__:<id> do Tauri), para a recusa vir
    // da validação do shell e não de argumento malformado.
    const err = await js(`
      const t = window.__TAURI_INTERNALS__;
      const ch = () => "__CHANNEL__:" + t.transformCallback(() => {});
      return t.invoke("spawn_pane", { launch: { kind: "shell" }, shell: "/usr/bin/python3", cwd: "/", rows: 10, cols: 10,
        onOutput: ch(), onExit: ch() }).then(() => "ACEITO", (e) => String(e));`);
    if (!String(err).includes("não está entre os shells instalados")) throw new Error(`resposta: ${err}`);
    if (paneProcesses().some((l) => l.includes("python3"))) throw new Error("python3 foi executado");
    return String(err);
  });
} finally {
  await wd("DELETE", s("")).catch(() => {});
}

console.log(failures ? `\n${failures} falha(s). Screenshots em ${OUT}` : `\nTudo passou. Screenshots em ${OUT}`);
process.exit(failures ? 1 : 0);
