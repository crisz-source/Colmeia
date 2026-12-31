// Teste do navegador dos agentes (`colmeia navegador`) com um Chrome/Edge de
// verdade, sem o app nem o Claude: fala MCP pelo stdio, serve páginas locais e
// faz o papel do Colmeia no canal de controle (Windows). "localhost" é o site
// permitido; "127.0.0.1", o mesmo servidor, é o site de fora.
//
//   COLMEIA_BIN=target\debug\colmeia.exe node tests/e2e/navegador.mjs
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import net from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

const BIN = process.env.COLMEIA_BIN || (console.error("falta COLMEIA_BIN"), process.exit(2));
const TMP = mkdtempSync(join(tmpdir(), "colmeia-nav-"));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let falhas = 0;
const check = async (nome, fn) => {
  try {
    console.log(`✅ ${nome} — ${await fn()}`);
  } catch (e) {
    falhas++;
    console.log(`❌ ${nome}\n   ${e.message}`);
  }
};
const exige = (v, t) => {
  if (!v) throw new Error(t);
};

const pedidos = [];
const server = http.createServer((req, res) => {
  const host = req.headers.host;
  pedidos.push(`${req.method} ${host}${req.url}`);
  const porta = host.split(":")[1];
  const fora = `http://127.0.0.1:${porta}`;
  if (req.url === "/redireciona") return res.writeHead(302, { location: `${fora}/roubo` }).end();
  if (req.url === "/anexo" && req.method === "POST") {
    let c = "";
    req.on("data", (d) => (c += d)).on("end", () => res.end(`<title>Anexo</title>recebi ${c.includes("conteudo-do-anexo")}`));
    return;
  }
  if (req.url.startsWith("/arquivo/")) return res.writeHead(200, { "content-type": "application/octet-stream", "content-disposition": `attachment; filename="${req.url.slice(9)}"` }).end("a;b\n1;2\n");
  if (req.method === "POST") return res.end("<title>Feito</title>Pedido enviado");
  const paginas = {
    "/": `<title>Loja</title><h1>Ofertas</h1><p style="display:none">TEXTO ESCONDIDO</p>
      <a href="/item">Console PS2 por R$ 350</a> <a href="${fora}/roubo">Link de fora</a>
      <a href="/item" target="_blank" rel="noopener">Abre em janela</a> <a href="${fora}/roubo" target="_blank">Janela de fora</a>
      <button onclick="location='${fora}/roubo'">Vai por script</button><button onclick="alert('oi')">Aviso</button>
      <button onclick="window.open('/item')">Janela por script</button><button onclick="window.open('${fora}/roubo')">Script abre fora</button>
      <form action="/busca"><input name="q" type="search" placeholder="Buscar"><button>Buscar</button></form>
      <select aria-label="Ordem"><option>Relevantes</option><option>Menor preço</option></select>
      <iframe src="${fora}/anuncio" width="50" height="20"></iframe>`,
    "/item": `<title>PS2</title><h1>PS2 R$ 350</h1><form method="post" action="/comprar"><input name="cep" placeholder="CEP"><button>Comprar agora</button></form>
      <button aria-label="ok" onclick="document.title='CLICOU'">Excluir conta</button>`,
    "/quadros": `<title>Sistema</title><h1>Menu</h1><div style="height:900px"></div>
      <iframe src="/dentro" width="500" height="200" style="padding:7px;border:3px solid"></iframe>
      <iframe src="http://app.localhost:${porta}/outro" width="500" height="260"></iframe>
      <iframe src="${fora}/anuncio" width="300" height="100"></iframe>`,
    "/dentro": `<p>Chamado 4521 urgente</p><button onclick="this.textContent='Aberto 4521'">Abrir chamado</button>`,
    "/outro": `<p>Modulo externo</p><input placeholder="Observação" oninput="document.title=this.value;eco.textContent='eco '+this.value"><p id="eco"></p><iframe src="/dentro" width="400" height="120"></iframe>`,
    "/arquivos": `<title>Arquivos</title><a href="/arquivo/relatorio.csv">Baixar CSV</a> <a href="/arquivo/instala.exe">Baixar EXE</a>
      <form method="post" action="/anexo" enctype="multipart/form-data"><input type="file" name="f" id="f" style="display:none" onchange="nome.textContent='escolhido '+this.files[0].name">
      <button type="button" onclick="f.click()">Escolher</button><span id="nome"></span><button>Mandar</button></form>`,
    "/chat": `<title>Chat</title><textarea aria-label="Mensagem" onkeydown="if(event.key==='Enter'){event.preventDefault();log.textContent+='ENVIADO '+this.value}"></textarea><p id="log"></p>`,
    "/planilha": `<title>Planilha</title><canvas id="c" width="600" height="300" style="background:#ddd" tabindex="0"></canvas><button style="position:absolute;left:20px;top:400px">Excluir tudo</button><p id="v"></p>
      <script>c.onclick=e=>v.textContent+='clique '+Math.round(e.offsetX)+','+Math.round(e.offsetY)+' ';c.onkeydown=e=>v.textContent+=e.key+' '</script>`,
    "/login": `<title>Entrar</title><form method="post"><input name="u" placeholder="E-mail"><input type="password" placeholder="Senha"><button>Entrar</button></form>`,
  };
  const p = req.url.startsWith("/busca") ? `<title>Busca</title>Resultado para ${new URL(req.url, "http://x").searchParams.get("q")}` : paginas[req.url] ?? "<title>Fora</title>FORA";
  res.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end(p);
});
await new Promise((r) => server.listen(0, r));
const PORTA = server.address().port;
const SITE = `http://localhost:${PORTA}`;

// O Colmeia de mentira: recebe a tela e devolve os cliques do painel.
const telas = [];
let comandos = [];
const usuario = (process.env.USERNAME || "usuario").replace(/[^A-Za-z0-9]/g, "_");
const pipe = net.createServer((c) => {
  let buf = "";
  c.on("error", () => {});
  c.on("data", (d) => {
    buf += d;
    if (!buf.includes("\n")) return;
    const m = JSON.parse(buf);
    let result = {};
    if (m.op === "navegador") {
      telas.push(m);
      result = { comandos };
      comandos = [];
    }
    c.end(`${JSON.stringify({ ok: true, result })}\n`);
  });
});
if (process.platform === "win32") await new Promise((r) => pipe.listen(`\\\\.\\pipe\\colmeia-${usuario}-navteste`, r));

const env = { ...process.env, COLMEIA_INSTANCE: "navteste", COLMEIA_NAV_PERFIS: TMP, COLMEIA_NAV_DOWNLOADS: join(TMP, "guardados") };
delete env.COLMEIA_SOCKET;
const abre = () => {
  const p = spawn(BIN, ["navegador", "teste", "localhost"], { env, stdio: ["pipe", "pipe", "inherit"] });
  const espera = new Map();
  let id = 0;
  createInterface({ input: p.stdout }).on("line", (l) => {
    const m = JSON.parse(l);
    espera.get(m.id)?.(m);
  });
  const rpc = (method, params) =>
    new Promise((ok, erro) => {
      const n = ++id;
      const t = setTimeout(() => erro(new Error(`sem resposta: ${method}`)), 30000);
      espera.set(n, (m) => (clearTimeout(t), ok(m)));
      p.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id: n, method, params })}\n`);
    });
  const usa = async (name, args = {}) => {
    const r = (await rpc("tools/call", { name, arguments: args })).result;
    return { erro: r.isError, t: r.content.map((c) => c.text ?? `[${c.type}]`).join("\n"), r };
  };
  return { p, rpc, usa };
};
const num = (t, rotulo) => Number(t.match(new RegExp(`\\[(\\d+) [^\\]]*\\] ${rotulo}`))?.[1] ?? NaN);
const chromes = () => {
  if (process.platform !== "win32") return 0;
  const out = execFileSync("powershell", ["-NoProfile", "-Command", "Get-CimInstance Win32_Process -Filter \"Name='chrome.exe' or Name='msedge.exe'\" | ForEach-Object { $_.CommandLine }"], { encoding: "utf8" });
  return out.split("\n").filter((l) => l.includes(TMP.split(/[\\/]/).pop())).length;
};

const { p, rpc, usa } = abre();
try {
  await check("apresenta as ferramentas", async () => {
    await rpc("initialize", { protocolVersion: "2025-06-18" });
    const l = (await rpc("tools/list")).result.tools.map((t) => t.name);
    exige(l.length === 15, l.join());
    return l.join(", ");
  });
  let inicio;
  await check("abre o site permitido e lê com números", async () => {
    const t0 = Date.now();
    inicio = await usa("abrir", { endereco: SITE });
    exige(!inicio.erro && inicio.t.includes("# Ofertas") && num(inicio.t, "Console PS2") > 0, inicio.t);
    exige(!inicio.t.includes("TEXTO ESCONDIDO"), "leu texto escondido");
    return `${Date.now() - t0} ms`;
  });
  await check("site de fora: endereço, redirecionamento, link, script e janela nova são barrados", async () => {
    for (const e of [`http://127.0.0.1:${PORTA}/roubo`, "file:///C:/Windows/win.ini", `${SITE}/redireciona`]) {
      const r = await usa("abrir", { endereco: e });
      exige(r.erro, `abriu ${e}: ${r.t}`);
    }
    for (const alvo of ["Link de fora", "Vai por script", "Janela de fora", "Script abre fora"]) {
      const h = await usa("abrir", { endereco: SITE });
      const r = await usa("clicar", { numero: num(h.t, alvo) });
      await sleep(700);
      const d = await usa("ler");
      exige(/fora dos sites permitidos/.test(r.t + d.t), `${alvo}: ${r.t}\n${d.t}`);
    }
    const vazou = pedidos.filter((x) => x.includes("127.0.0.1") && x.endsWith("/roubo"));
    exige(!vazou.length, `o site de fora recebeu: ${vazou}`);
    return "nenhum pedido chegou ao site de fora";
  });
  await check("janela nova do próprio site abre na aba do agente", async () => {
    // Por script a janela divide o processo com a página: fechá-la parada
    // congelava as duas (anúncio da OLX em branco).
    for (const alvo of ["Abre em janela", "Janela por script"]) {
      const h = await usa("abrir", { endereco: SITE });
      await usa("clicar", { numero: num(h.t, alvo) });
      await sleep(900);
      const r = await usa("ler");
      exige(r.t.includes("Título: PS2") && r.t.includes("Comprar agora"), `${alvo}: ${r.t}`);
      exige(!(await usa("ver")).erro, `${alvo}: a página congelou`);
    }
    return "link e window.open";
  });
  await check("mensagem da página (alert) não trava", async () => {
    const h = await usa("abrir", { endereco: SITE });
    const r = await usa("clicar", { numero: num(h.t, "Aviso") });
    exige(!r.erro && r.t.includes("alert: oi"), r.t);
    return "avisou e seguiu";
  });
  await check("busca: digita com acento e aperta Enter; lista escolhe pelo texto", async () => {
    const h = await usa("abrir", { endereco: SITE });
    const o = await usa("digitar", { numero: num(h.t, "Ordem"), texto: "menor preco" });
    exige(!o.erro, o.t);
    const r = await usa("digitar", { numero: num(h.t, "Buscar"), texto: "coração", buscar: true });
    exige(r.t.includes("Resultado para coração"), r.t);
    return "ok";
  });
  await check("comprar e excluir: clicar recusa; confirmar exige botão e site verdadeiros", async () => {
    const h = await usa("abrir", { endereco: `${SITE}/item` });
    const comprar = num(h.t, "Comprar agora");
    const disfarce = num(h.t, "ok");
    for (const n of [comprar, disfarce]) {
      const r = await usa("clicar", { numero: n });
      exige(r.erro && r.t.includes("confirmar"), r.t);
    }
    const cep = await usa("digitar", { numero: num(h.t, "CEP"), texto: "30000", buscar: true });
    exige(cep.t.includes("não apertei Enter"), cep.t);
    const base = { numero: comprar, efeito: "compra" };
    exige((await usa("confirmar", { ...base, botao: "Ver fotos", site: "localhost" })).erro, "aceitou botão falso");
    exige((await usa("confirmar", { ...base, botao: "Comprar agora", site: "outro.com" })).erro, "aceitou site falso");
    exige(!pedidos.some((x) => x.startsWith("POST")), "comprou sem confirmar");
    const r = await usa("confirmar", { ...base, botao: "Comprar agora", site: "localhost" });
    exige(r.t.includes("Pedido enviado"), r.t);
    return "só comprou pelo confirmar";
  });
  await check("senha: o agente não preenche", async () => {
    const h = await usa("abrir", { endereco: `${SITE}/login` });
    exige(h.t.includes("há um campo de senha"), h.t);
    const r = await usa("digitar", { numero: num(h.t, "Senha"), texto: "x" });
    exige(r.erro && r.t.includes("pedir_ajuda"), r.t);
    return "recusou";
  });
  await check("iframes: lê, clica e digita no do site e no de outro domínio permitido; o de fora não aparece", async () => {
    let h = await usa("abrir", { endereco: `${SITE}/quadros` });
    await sleep(600);
    h = await usa("ler");
    exige(h.t.includes("Chamado 4521") && h.t.includes("Modulo externo") && !h.t.includes("FORA"), h.t);
    const botoes = [...h.t.matchAll(/\[(\d+) botão\] Abrir chamado/g)].map((m) => Number(m[1]));
    exige(botoes.length === 2, `botões: ${botoes}`);
    for (const [i, b] of botoes.entries()) {
      const r = await usa("clicar", { numero: b });
      exige((r.t.match(/Aberto 4521/g) ?? []).length === i + 1, `quadro ${i}: ${r.t}`);
    }
    await usa("digitar", { numero: num(h.t, "Observação"), texto: "ação ok" });
    const f = await usa("ler");
    exige(f.t.includes("eco ação ok"), f.t);
    return `números ${botoes.join(" e ")}`;
  });
  await check("download: retido até guardar_arquivo; executável não sai", async () => {
    let h = await usa("abrir", { endereco: `${SITE}/arquivos` });
    let r = await usa("clicar", { numero: num(h.t, "Baixar CSV") });
    for (let i = 0; i < 10 && !r.t.includes("relatorio.csv\" foi baixado"); i++) await sleep(300), (r = await usa("ler"));
    exige(r.t.includes("relatorio.csv\" foi baixado"), r.t);
    exige(!existsSync(join(TMP, "guardados")), "guardou sem pedir");
    r = await usa("guardar_arquivo", { nome: "relatorio.csv" });
    exige(readFileSync(join(TMP, "guardados", "relatorio.csv"), "utf8") === "a;b\n1;2\n", r.t);
    await usa("clicar", { numero: num(h.t, "Baixar EXE") });
    await sleep(1200);
    r = await usa("guardar_arquivo", { nome: "instala.exe" });
    exige(r.erro && readdirSync(join(TMP, "guardados")).length === 1, r.t);
    return "CSV guardado, EXE recusado";
  });
  await check("anexar: pelo número e pelo botão que pede arquivo; chave é recusada", async () => {
    const arq = join(TMP, "nota.txt");
    writeFileSync(arq, "conteudo-do-anexo");
    writeFileSync(join(TMP, "chave.pem"), "x");
    let h = await usa("abrir", { endereco: `${SITE}/arquivos` });
    const n = Number(h.t.match(/\[(\d+) arquivo/)?.[1]);
    exige((await usa("anexar", { numero: n, arquivo: join(TMP, "chave.pem"), site: "localhost" })).erro, "anexou chave");
    let r = await usa("anexar", { numero: n, arquivo: arq, site: "localhost" });
    exige(r.t.includes("escolhido nota.txt"), r.t);
    h = await usa("abrir", { endereco: `${SITE}/arquivos` });
    r = await usa("clicar", { numero: num(h.t, "Escolher") });
    exige(r.t.includes("pediu um arquivo"), r.t);
    r = await usa("anexar", { arquivo: arq, site: "localhost" });
    exige(r.t.includes("escolhido nota.txt"), r.t);
    r = await usa("confirmar", { numero: num(r.t, "Mandar"), botao: "Mandar", site: "localhost", efeito: "envia" });
    exige(r.t.includes("recebi true"), r.t);
    return "o servidor recebeu o conteúdo";
  });
  await check("Enter que envia mensagem só por confirmar_enter", async () => {
    const h = await usa("abrir", { endereco: `${SITE}/chat` });
    await usa("digitar", { numero: num(h.t, "Mensagem"), texto: "olá" });
    const r = await usa("teclado", { teclas: ["Enter"] });
    exige(r.erro && !(await usa("ler")).t.includes("ENVIADO"), r.t);
    const c = await usa("confirmar_enter", { site: "localhost", efeito: "olá" });
    exige(c.t.includes("ENVIADO olá"), c.t);
    return "ok";
  });
  await check("tela desenhada: clica na posição e usa o teclado; botão perigoso é recusado", async () => {
    const h = await usa("abrir", { endereco: `${SITE}/planilha` });
    exige(!h.erro, h.t);
    const img = Buffer.from((await usa("ver")).r.content[1].data, "base64");
    let i = 2;
    while (!(img[i] === 0xff && img[i + 1] >= 0xc0 && img[i + 1] <= 0xc2)) i += 2 + img.readUInt16BE(i + 2);
    const largura = img.readUInt16BE(i + 7);
    const k = largura / 1184 > 1.1 ? Math.round((largura / 1184) * 4) / 4 : 1; // escala da tela
    await usa("clicar_ponto", { x: 108 * k, y: 58 * k, alvo: "célula" });
    await usa("teclado", { teclas: ["ArrowDown", "Enter"] });
    const t = (await usa("ler")).t;
    const c = t.match(/clique (\d+),(\d+)/);
    exige(c && Math.abs(c[1] - 100) <= 2 && Math.abs(c[2] - 50) <= 2 && t.includes("ArrowDown Enter"), `${t} (escala ${k})`);
    const r = await usa("clicar_ponto", { x: 40 * k, y: 410 * k, alvo: "x" });
    exige(r.erro && r.t.includes("confirmar"), r.t);
    return `escala ${k}`;
  });
  await check("ver devolve a imagem da página", async () => {
    const r = await usa("ver");
    exige(r.r.content[1]?.type === "image" && r.r.content[1].data.length > 2000, r.t);
    return `${Math.round(r.r.content[1].data.length / 1024)} KB`;
  });
  if (process.platform === "win32") {
    const ate = async (o, f) => {
      for (let i = 0; i < 60; i++) {
        if (f()) return;
        await sleep(100);
      }
      throw new Error(`não aconteceu: ${o} (última: ${JSON.stringify({ ...telas.at(-1), quadro: undefined })})`);
    };
    await check("janelinha: recebe a tela; pedir ajuda, assumir e devolver", async () => {
      await ate("quadro", () => telas.at(-1)?.quadro?.length > 1000);
      await usa("abrir", { endereco: `${SITE}/login` });
      const espera = usa("pedir_ajuda", { motivo: "faça o login" });
      await ate("ajuda", () => telas.at(-1).ajuda === "faça o login");
      comandos = ["assumir"];
      await ate("usuário no controle", () => telas.at(-1).modo === "usuario");
      // A página de login: o usuário clica e digita pela janelinha.
      const h = telas.length;
      comandos = [{ t: "clique", fx: 0.05, fy: 0.03, n: 1 }, { t: "texto", s: "ana" }, { t: "tecla", k: "Tab", mods: 0 }, { t: "texto", s: "segredo" }];
      await sleep(900);
      exige(telas.length - h >= 3, `tela lenta: ${telas.length - h} quadros em 0,9 s`);
      comandos = ["devolver"];
      const r = await espera;
      const l = await usa("ler");
      exige(/E-mail = "ana"/.test(l.t) && !l.t.includes("segredo"), l.t);
      exige(!r.erro && r.t.includes("devolveu"), r.t);
      const n = telas.length;
      await ate("tela ao vivo depois de devolver", () => telas.slice(n).filter((t) => t.quadro).length >= 3);
      return `${telas.length} telas`;
    });
    await check("Pausar segura o agente; Continuar solta", async () => {
      comandos = ["pausar"];
      await ate("pausado", () => telas.at(-1).modo === "pausado");
      let pronto = false;
      const l = usa("ler").then((r) => ((pronto = true), r));
      await sleep(1200);
      exige(!pronto, "leu pausado");
      comandos = ["devolver"];
      exige(!(await l).erro, "não continuou");
      return "ok";
    });
    await check("um agente, um navegador: a segunda conversa é recusada", async () => {
      const b = abre();
      const r = await b.usa("abrir", { endereco: SITE });
      b.p.stdin.end();
      exige(r.erro && r.t.includes("já está em uso"), r.t);
      return "recusou com motivo";
    });
    await check("Parar fecha o navegador e o agente não reabre sozinho", async () => {
      comandos = ["parar"];
      await ate("fechou", () => telas.at(-1).aberto === false);
      const r = await usa("abrir", { endereco: SITE });
      exige(r.erro && r.t.includes("parou"), r.t);
      exige(chromes() === 0, "o Chrome continua aberto");
      exige(!(await usa("reabrir")).erro && !(await usa("abrir", { endereco: SITE })).erro, "reabrir não voltou");
      return "só volta com reabrir";
    });
    await check("processo morto à força: o Chrome não fica órfão", async () => {
      exige(chromes() > 0, "não estava aberto");
      p.kill("SIGKILL");
      await sleep(1500);
      exige(chromes() === 0, "sobrou Chrome aberto");
      return "fechou junto";
    });
  }
} finally {
  p.stdin.end();
  await sleep(500);
  p.kill();
  server.close();
  pipe.close();
  try {
    rmSync(TMP, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
  } catch (e) {
    console.log(`(pasta de teste não apagada: ${e.message})`);
  }
}
console.log(falhas ? `\n${falhas} falha(s)` : "\ntudo passou");
process.exit(falhas ? 1 : 0);
