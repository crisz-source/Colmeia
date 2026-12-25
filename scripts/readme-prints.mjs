// Prints do README: abre o Colmeia numa instância isolada (dados, agentes e
// Histórico de exemplo, nada do usuário) e salva as capturas em docs/img/.
// Mesmas ferramentas do tests/e2e/ui-windows.mjs:
//   COLMEIA_BIN   app compilado (npx tauri build --debug --no-bundle)
//   TAURI_DRIVER  tauri-driver.exe     EDGE_DRIVER  msedgedriver.exe (da versão do WebView2)
//   FAKE_CLAUDE   tests/e2e/fake_trust.rs compilado (não gasta cota)
// Uso: node scripts/readme-prints.mjs
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const need = (k) => process.env[k] ?? (console.error(`falta ${k}`), process.exit(2));
const OUT = join(import.meta.dirname, "..", "docs", "img");
mkdirSync(OUT, { recursive: true });
const TMP = mkdtempSync(join(tmpdir(), "colmeia-prints-"));
const DRIVER = "http://127.0.0.1:4444";
const EL = "element-6066-11e4-a52e-4f735466cecf";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const agora = Math.floor(Date.now() / 1000);

// --- Cena: agentes, projeto, Histórico e custos de exemplo -----------------
const PLUGIN = join(TMP, "minha-colmeia");
mkdirSync(join(PLUGIN, ".claude-plugin"), { recursive: true });
mkdirSync(join(PLUGIN, "agents"), { recursive: true });
writeFileSync(join(PLUGIN, ".claude-plugin", "plugin.json"), JSON.stringify({ name: "minha-colmeia" }));
writeFileSync(join(PLUGIN, "permissoes.json"), JSON.stringify({ permissions: { allow: ["WebSearch", "WebFetch"] } }));
const AGENTES = {
  pesquisador: "Pesquisa na web e resume com as fontes",
  revisor: "Revisa textos e aponta o que melhorar",
  professor: "Explica qualquer assunto passo a passo",
  organizador: "Transforma ideias soltas num plano com tarefas",
  tradutor: "Traduz mantendo o tom do original",
};
const CORPO = `Você transforma ideias soltas num plano que dá para executar.

## Como trabalhar
1. Pergunte o objetivo e o prazo, se não estiverem claros.
2. Quebre o trabalho em etapas de no máximo uma semana.
3. Para cada etapa: tarefas, quem faz e como saber que terminou.
4. Termine com os riscos e o primeiro passo de amanhã.

## Regras
- Escreva em português, direto, sem jargão.
- Tarefas começam com verbo ("Migrar", "Testar", "Avisar").
- Nunca invente datas: use as que a pessoa der.
`;
for (const [n, d] of Object.entries(AGENTES)) {
  writeFileSync(join(PLUGIN, "agents", `${n}.md`), `---\nname: ${n}\ndescription: ${d}\n---\n${n === "organizador" ? CORPO : `Você é o ${n}.\n`}`);
}
const PROJ = join(TMP, "site-da-loja");
mkdirSync(PROJ, { recursive: true });
const DATA = join(TMP, "data");
mkdirSync(DATA, { recursive: true });
writeFileSync(join(DATA, "config.json"), JSON.stringify({ agents_dir: PLUGIN }));

const line = (o) => JSON.stringify(o);
const user = (text) => line({ type: "user", message: { role: "user", content: text } });
const said = (text) => line({ type: "assistant", message: { role: "assistant", content: [{ type: "text", text }] } });
const RESPOSTA = `Comparei os três pela documentação oficial e por números públicos de uso.

| | **Vitest** | **Jest** | **Playwright Test** |
|---|---|---|---|
| Foco | testes de unidade | testes de unidade | ponta a ponta no navegador |
| Velocidade | muito rápido (Vite) | bom | depende do navegador |
| Configuração | quase nenhuma com Vite | média | média |

**Minha sugestão:** para um projeto novo com Vite, comece com **Vitest** nos testes de unidade e some o **Playwright** só nos fluxos críticos (login e pagamento).

\`\`\`bash
npm i -D vitest @playwright/test
npx playwright install
\`\`\`

Quer que eu escreva os primeiros testes do carrinho?`;
const sessoes = [
  { id: "a1", agente: "pesquisador", h: 0.6, linhas: [
    user("Compare Vitest, Jest e Playwright e me diga qual usar no site da loja"),
    line({ type: "assistant", message: { role: "assistant", content: [{ type: "tool_use", id: "t1", name: "WebSearch", input: { query: "Vitest vs Jest vs Playwright 2026" } }] } }),
    line({ type: "user", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "t1", content: "12 resultados" }] } }),
    said(RESPOSTA),
  ] },
  { id: "a2", agente: "revisor", h: 3, linhas: [user("Revise o e-mail de lançamento da coleção de verão"), said("Pronto: três ajustes.")] },
  { id: "a3", agente: "professor", h: 26, linhas: [user("Me explique juros compostos com um exemplo do dia a dia"), said("Claro!")] },
  { id: "a4", agente: "organizador", h: 50, linhas: [user("Transforme a migração do site num plano de tarefas"), said("Plano em 4 etapas.")] },
  { id: "a5", agente: "tradutor", h: 75, linhas: [user("Traduza a página Sobre nós para o inglês"), said("Feito.")] },
  { id: "a6", agente: null, h: 98, linhas: [user("Ideias de nomes para a newsletter da loja"), said("Dez ideias.")] },
];
const hist = sessoes.map((s, i) => {
  const t = join(TMP, `${s.id}.jsonl`);
  writeFileSync(t, s.linhas.join("\n"));
  const at = agora - Math.round(s.h * 3600);
  return {
    session: `00000000-0000-0000-0000-00000000000${i + 1}`,
    agent: s.agente ? `minha-colmeia:${s.agente}` : "",
    cwd: PROJ,
    transcript: t,
    started_at: at - 600,
    updated_at: at,
    ...(s.id === "a1" ? { pinned: true } : {}),
  };
});
writeFileSync(join(DATA, "historico.json"), JSON.stringify(hist));
// Uma semana de gastos: poucos centavos por resposta, modelos variados.
const turnos = [];
const modelos = ["claude-haiku-4-5", "claude-sonnet-4-5", "claude-sonnet-4-5", "claude-opus-4-1"];
const nomes = Object.keys(AGENTES);
for (let d = 0; d < 7; d++) {
  for (let k = 0; k < 3 + ((d * 5) % 4); k++) {
    const m = modelos[(d + k) % modelos.length];
    const base = m.includes("haiku") ? 0.004 : m.includes("opus") ? 0.09 : 0.02;
    turnos.push({
      at: agora - d * 86400 - k * 1800 - 600,
      session: `s${d}${k}`,
      agent: (d + k) % 5 === 4 ? "" : `minha-colmeia:${nomes[(d + k) % nomes.length]}`,
      model: m,
      cost: +(base * (1 + ((d * 7 + k * 3) % 5) / 4)).toFixed(4),
      input: 1200 + k * 300,
      output: 400 + d * 50,
      cache_read: 8000,
      cache_write: 900,
      duration_ms: 4000 + k * 900,
    });
  }
}
writeFileSync(join(DATA, "custos.jsonl"), turnos.map((t) => JSON.stringify(t)).join("\n") + "\n");

// --- WebDriver --------------------------------------------------------------
const env = {
  ...process.env,
  COLMEIA_DATA_DIR: DATA,
  WEBVIEW2_USER_DATA_FOLDER: join(TMP, "webview"),
  COLMEIA_CLAUDE_BIN: need("FAKE_CLAUDE"),
  CLAUDE_CONFIG_DIR: join(TMP, "claude-config"),
  COLMEIA_NO_AUTOCONNECT: "1",
  COLMEIA_INSTANCE: "prints",
};
const driver = spawn(need("TAURI_DRIVER"), ["--native-driver", need("EDGE_DRIVER")], { env, stdio: "ignore" });
let session;
async function wd(method, path, body) {
  const res = await fetch(`${DRIVER}${path}`, { method, headers: { "content-type": "application/json" }, body: body ? JSON.stringify(body) : undefined });
  const json = await res.json();
  if (!res.ok) throw new Error(`${method} ${path} → ${res.status}: ${JSON.stringify(json.value).slice(0, 200)}`);
  return json.value;
}
const s = (p) => `/session/${session}${p}`;
const find = async (css) => (await wd("POST", s("/element"), { using: "css selector", value: css }))[EL];
const click = async (css) => wd("POST", s(`/element/${await find(css)}/click`), {});
const js = (script, ...args) => wd("POST", s("/execute/sync"), { script, args });
async function until(what, fn, ms = 15000) {
  const t0 = Date.now();
  while (Date.now() - t0 < ms) {
    try {
      const v = await fn();
      if (v) return v;
    } catch {
      /* ainda carregando */
    }
    await sleep(200);
  }
  throw new Error(`timeout: ${what}`);
}
const shot = async (name) => {
  await sleep(400);
  writeFileSync(join(OUT, `${name}.png`), Buffer.from(await wd("GET", s("/screenshot")), "base64"));
  console.log(`docs/img/${name}.png`);
};
const tourTo = async (title) => {
  for (let i = 0; i < 12; i++) {
    if ((await js("return document.querySelector('#tour-title').textContent")) === title) return;
    await click("#tour-next");
    await sleep(500);
  }
  throw new Error(`parada ${title} não encontrada`);
};

try {
  for (let i = 0; i < 50; i++) {
    try {
      await fetch(`${DRIVER}/status`);
      break;
    } catch {
      await sleep(200);
    }
  }
  session = (await wd("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: need("COLMEIA_BIN") } } } })).sessionId;
  await wd("POST", s("/window/rect"), { width: 1440, height: 900 });
  await until("app", () => js("return document.querySelectorAll('#launch [data-kind]').length > 1"), 30000);
  await js(
    "localStorage.setItem('colmeia.welcomeDone','1'); localStorage.setItem('colmeia.tourDone','1'); localStorage.setItem('colmeia.cwd', arguments[0]); localStorage.setItem('colmeia.theme','dark'); location.reload(); return 1",
    PROJ,
  );
  await sleep(1500);
  await until("recarregou", () => js("return document.querySelectorAll('#mine [data-agent]').length === 5 && document.querySelectorAll('#history .hist').length === 6"), 30000);
  await js("document.querySelectorAll('dialog[open]').forEach(d => d.close()); return 1");

  // 1. Tela inicial.
  await shot("inicio");

  // 2. Uma conversa do Histórico: tabela, código e a ferramenta usada.
  await js("[...document.querySelectorAll('#history .hist')].find(x => x.querySelector('.hist-agent').textContent === 'pesquisador').querySelector('.hist-pick').click(); return 1");
  await until("conversa", () => js("return document.querySelector('#chat-log table') && document.querySelector('#chat-log pre')"));
  await js("document.querySelector('#chat-log').scrollTop = 0; return 1");
  await shot("conversa");

  // 3. Tema mel, na mesma conversa.
  await js("localStorage.setItem('colmeia.theme','mel'); location.reload(); return 1");
  await sleep(1500);
  await until("recarregou", () => js("return document.querySelectorAll('#history .hist').length === 6"), 30000);
  await js("document.querySelectorAll('dialog[open]').forEach(d => d.close()); [...document.querySelectorAll('#history .hist')].find(x => x.querySelector('.hist-agent').textContent === 'pesquisador').querySelector('.hist-pick').click(); return 1");
  await until("conversa", () => js("return document.querySelector('#chat-log table')"));
  await shot("tema-mel");
  await js("localStorage.setItem('colmeia.theme','dark'); location.reload(); return 1");
  await sleep(1500);
  await until("recarregou", () => js("return document.querySelectorAll('#history .hist').length === 6"), 30000);
  await js("document.querySelectorAll('dialog[open]').forEach(d => d.close()); return 1");

  // 4. Tour: a abelha e a conversa acontecendo na prévia.
  await click("#new-chat");
  await click("#settings-btn");
  await click("#help-tour");
  await until("tour", () => js("return !document.querySelector('#tour').hidden"));
  await until("resposta na prévia", () => js("return document.querySelector('#tour-demo .td-mem.on')"), 20000);
  await shot("tour");

  // 5. Colmeia ao vivo, pela prévia do tour (um Claude delegando).
  await tourTo("A colmeia ao vivo");
  await sleep(1800);
  await shot("colmeia-ao-vivo");
  await click("#tour-skip");

  // 6. Custos.
  await click("#costs-btn");
  await until("custos", () => js("return document.querySelector('#costs').open && document.querySelectorAll('#costs .stat').length === 4"));
  await js("[...document.querySelectorAll('#cost-periods button')].find(b => b.textContent === '7 dias').click(); return 1");
  await sleep(600);
  await shot("custos");
  await js("document.querySelector('#costs').close(); return 1");

  // 7. Editor de agentes.
  await click("#mine-edit");
  await until("editor", () => js("return document.querySelector('#agent-editor').open"));
  await sleep(800);
  // O caminho real é uma pasta temporária com o nome do usuário do Windows.
  await js("document.querySelector('#ed-dir').textContent = 'Documentos\\\\minha-colmeia'; document.activeElement?.blur(); return 1");
  await shot("editor");
  await js("document.querySelector('#agent-editor').close(); return 1");
} finally {
  await wd("DELETE", s("")).catch(() => {});
  driver.kill();
  await sleep(500);
  rmSync(TMP, { recursive: true, force: true });
}
