// Tour pela tela: uma abelha voa até cada parte do app e mostra ela
// funcionando. Na tela de verdade: digita na caixa, abre os menus, passa
// pelos agentes e troca o tema por um instante. O que é janela (Colmeia ao
// vivo, Custos) vira uma prévia animada no balão, com dados de exemplo.
// Nada é enviado nem gravado, e tudo volta como estava ao sair da parada.
// Sem agentes ainda (quem acabou de baixar), a lista e a pílula mostram
// agentes de exemplo só durante o tour, e a última parada leva a criar os seus.
// Curto, pulável, com teclado (→ ← Esc) e sem animação para quem pede menos
// movimento (aí cada demonstração aparece já no estado final).
import { type HiveData, type HiveState, hiveSummary, paintHive } from "./colmeia_viva";
import { prefs } from "./prefs";

/** O que uma demonstração pode fazer; tudo é desfeito ao sair da parada. */
interface Demo {
  /** Área da prévia no balão. */
  box: HTMLElement;
  calm: boolean;
  later(fn: () => void, ms: number): void;
  every(fn: () => void, ms: number): void;
  undo(fn: () => void): void;
  /** Reposiciona o destaque (um menu abriu, por exemplo). */
  replace(): void;
  /** Troca o texto do balão nesta parada. */
  text(t: string): void;
}

export interface Stop {
  /** Elemento destacado (o primeiro visível da lista). */
  target: string[];
  /** Outros elementos que entram no destaque se estiverem visíveis. */
  also?: string[];
  title: string;
  text: string;
  /** A prévia no balão (altura fixa, para o balão não pular). */
  preview?: number;
  demo?: (d: Demo) => void;
}

const $ = <T extends HTMLElement = HTMLElement>(s: string) => document.querySelector<T>(s)!;
const calm = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

function el(tag: string, cls: string, text = ""): HTMLElement {
  const e = document.createElement(tag);
  e.className = cls;
  if (text) e.textContent = text;
  return e;
}

/** Acende um item de cada vez de `sel` (os itens ganham `tour-hl`). */
function cycle(d: Demo, sel: string, ms = 750): void {
  const items = [...document.querySelectorAll<HTMLElement>(sel)].slice(0, 6);
  if (!items.length) return;
  let i = 0;
  const step = () => {
    items.forEach((x, j) => x.classList.toggle("tour-hl", j === i % items.length));
    i++;
  };
  step();
  if (!d.calm) d.every(step, ms);
  d.undo(() => items.forEach((x) => x.classList.remove("tour-hl")));
}

/** Agentes de exemplo para quem ainda não tem nenhum. Só existem na tela,
 * durante o tour: nada vai para o disco. */
const EXAMPLES = [
  { name: "pesquisador", description: "Pesquisa na web e resume com as fontes" },
  { name: "revisor", description: "Revisa textos e aponta o que melhorar" },
  { name: "professor", description: "Explica qualquer assunto passo a passo" },
  { name: "organizador", description: "Transforma ideias soltas num plano com tarefas" },
];
const HEX = `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M8 1.5 13.6 4.75v6.5L8 14.5 2.4 11.25v-6.5z"/></svg>`;

/** Sem agentes de verdade na pasta (decidido no começo do tour). */
let noAgents = false;

/** Item de exemplo (lista ou menu), com a etiqueta "exemplo". */
function exampleItem(cls: string, name: string, hint: string): HTMLElement {
  const b = el("div", `${cls} tour-example`);
  b.dataset.kind = "claude";
  b.title = hint;
  b.innerHTML = `<span class="ico ico-accent">${HEX}</span><span class="${cls === "nav-item" ? "nav-label" : "menu-label"}"></span><span class="ex-tag">exemplo</span>`;
  b.querySelector(cls === "nav-item" ? ".nav-label" : ".menu-label")!.textContent = name;
  return b;
}

// --- Demonstrações ---------------------------------------------------------

/** Caixa de verdade recebe um pedido letra a letra; no balão, a conversa
 * acontece: balão, "pesquisando", resposta chegando, pergunta de memória. */
function demoChat(d: Demo): void {
  const prompt = $<HTMLTextAreaElement>("#prompt");
  const before = prompt.value;
  d.undo(() => (prompt.value = before));
  const ask = "Quais vagas de DevOps remotas saíram hoje?";
  const chat = el("div", "td-chat");
  const user = el("div", "td-user", ask);
  const tool = el("div", "td-tool", "Pesquisando na web…");
  const typing = el("div", "td-typing");
  typing.innerHTML = "<span></span><span></span><span></span>";
  const ans = el("div", "td-ans");
  const mem = el("div", "td-mem", "Lembrar isto? Prefere vagas remotas");
  chat.append(user, tool, typing, ans, mem);
  d.box.append(chat);
  const words = "Achei 3 vagas remotas: Platform Engineer, SRE Pleno e DevOps Sênior. Quer que eu monte a candidatura?".split(" ");
  const show = (...xs: HTMLElement[]) => xs.forEach((x) => x.classList.add("on"));
  if (d.calm) {
    prompt.value = ask;
    tool.textContent = "Pesquisou na web";
    ans.textContent = words.join(" ");
    show(user, tool, ans, mem);
    return;
  }
  prompt.value = "";
  let i = 0;
  d.every(() => {
    if (i <= ask.length) prompt.value = ask.slice(0, i++);
  }, 40);
  const t0 = ask.length * 40 + 300;
  d.later(() => {
    prompt.value = "";
    show(user);
  }, t0);
  d.later(() => show(tool), t0 + 400);
  d.later(() => {
    tool.textContent = "Pesquisou na web";
    tool.classList.add("done");
    show(typing);
  }, t0 + 1400);
  d.later(() => {
    typing.classList.remove("on");
    show(ans);
    let w = 0;
    d.every(() => {
      if (w < words.length) ans.textContent = words.slice(0, ++w).join(" ");
    }, 90);
  }, t0 + 2200);
  d.later(() => show(mem), t0 + 2200 + words.length * 90 + 400);
}

/** Menu da pílula aberto, passando pelos agentes. */
function demoPill(d: Demo): void {
  const menu = $("#launch");
  const was = menu.hidden;
  menu.hidden = false;
  $("#pill-pick").setAttribute("aria-expanded", "true");
  d.undo(() => {
    menu.hidden = was;
    $("#pill-pick").setAttribute("aria-expanded", String(!was));
  });
  if (noAgents) {
    const first = menu.querySelector(".menu-item");
    const added = [el("div", "menu-head tour-example", "Agentes de exemplo"), ...EXAMPLES.map((a) => exampleItem("menu-item", a.name, a.description))];
    first ? first.after(...added) : menu.prepend(...added);
    d.undo(() => added.forEach((x) => x.remove()));
    d.text("O Claude puro ou um agente seu. Estes são de exemplo: cada agente é uma abelha especialista.");
  }
  d.replace();
  cycle(d, "#launch .menu-item[data-kind='claude']");
}

/** A lista "Sua colmeia"; sem agentes, com os de exemplo. */
function demoMine(d: Demo): void {
  if (noAgents) {
    const mine = $("#mine");
    const note = $("#mine-note");
    const was = { hidden: mine.hidden, note: note.style.visibility };
    const added = EXAMPLES.map((a) => exampleItem("nav-item", a.name, a.description));
    mine.append(...added);
    mine.hidden = false;
    note.style.visibility = "hidden";
    d.undo(() => {
      added.forEach((x) => x.remove());
      mine.hidden = was.hidden;
      note.style.visibility = was.note;
    });
    d.text("Seus agentes moram aqui. Estes são só de exemplo: no fim do tour eu te ajudo a criar os seus.");
    d.replace();
  }
  cycle(d, "#mine [data-agent], #mine .tour-example");
}

/** O Claude Code do terminal pedindo dois agentes, e o Colmeia abrindo. */
function demoLink(d: Demo): void {
  const linked = $("#pill-dot").dataset.state === "connected";
  d.text(
    linked
      ? "Este ponto aceso quer dizer: o Claude Code está ligado ao Colmeia. No terminal, ele pode abrir os seus agentes aqui, e você acompanha cada um ao vivo."
      : "Este ponto mostra a ligação com o Claude Code. Ligado, ele abre os seus agentes aqui pelo terminal. O Colmeia liga sozinho quando acha o Claude Code; dá para ligar também em Configurações.",
  );
  const lines = [
    ["td-in", "› pesquisador e revisor, vejam isto"],
    ["td-out", "Colmeia abriu: pesquisador"],
    ["td-out", "Colmeia abriu: revisor"],
    ["td-ok", "os dois terminaram"],
  ];
  const term = el("div", "td-term");
  const rows = lines.map(([cls, t]) => el("div", cls, t));
  term.append(...rows);
  d.box.append(term);
  if (d.calm) return rows.forEach((r) => r.classList.add("on"));
  rows.forEach((r, i) => d.later(() => r.classList.add("on"), 300 + i * 700));
}

/** Menu de modelo aberto, passando pelos modelos. */
function demoChips(d: Demo): void {
  $<HTMLButtonElement>("#model-chip").click();
  d.undo(() => {
    const m = $("#chip-menu");
    m.hidden = true;
    m.dataset.for = "";
    $("#model-chip").setAttribute("aria-expanded", "false");
  });
  d.replace();
  cycle(d, "#chip-menu .menu-item");
}

/** Mapa de exemplo: um Claude delega, um agente pede você, outros terminam. */
function demoHive(d: Demo): void {
  const a = (name: string, state: HiveState, delegated = false) => ({ name, description: "", state, delegated, open: 1 });
  const frames: HiveData[] = [
    { coordinator: "working", agents: [a("pesquisador", "working", true), a("revisor", "working", true), a("professor", "off"), a("organizador", "off"), a("tradutor", "ready")] },
    { coordinator: "working", agents: [a("pesquisador", "needs_you", true), a("revisor", "working", true), a("professor", "off"), a("organizador", "off"), a("tradutor", "ready")] },
    { coordinator: "ready", agents: [a("pesquisador", "ready"), a("revisor", "ready"), a("professor", "working"), a("organizador", "off"), a("tradutor", "ready")] },
  ];
  const map = el("div", "td-hive");
  const cap = el("div", "td-cap");
  d.box.append(map, cap);
  let i = 0;
  const step = () => {
    const f = frames[i++ % frames.length];
    paintHive(map, f, () => undefined);
    cap.textContent = hiveSummary(f);
  };
  step();
  if (!d.calm) d.every(step, 1600);
}

/** Colunas de gasto por dia subindo e o total contando. */
function demoCosts(d: Demo): void {
  const days = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];
  const vals = [0.04, 0.09, 0.03, 0.12, 0.07, 0.02, 0.05];
  const total = vals.reduce((s, v) => s + v, 0);
  const head = el("div", "td-total", "US$ 0,00 na semana");
  const chart = el("div", "td-bars");
  const max = Math.max(...vals);
  const bars = vals.map((v, i) => {
    const col = el("div", "td-col");
    const bar = el("div", "td-bar");
    bar.style.setProperty("--h", `${Math.round((v / max) * 100)}%`);
    bar.title = `${days[i]}: US$ ${v.toFixed(2).replace(".", ",")}`;
    col.append(bar, el("span", "td-day", days[i]));
    chart.append(col);
    return bar;
  });
  d.box.append(head, chart);
  const fmt = (v: number) => `US$ ${v.toFixed(2).replace(".", ",")} na semana`;
  if (d.calm) {
    bars.forEach((b) => b.classList.add("on"));
    head.textContent = fmt(total);
    return;
  }
  bars.forEach((b, i) => d.later(() => b.classList.add("on"), 150 + i * 120));
  let n = 0;
  d.every(() => {
    if (n < 20) head.textContent = fmt((total * ++n) / 20);
  }, 50);
}

/** O app inteiro troca de tema por um instante e volta ao seu. */
function demoThemes(d: Demo): void {
  const root = document.documentElement;
  const before = { theme: root.dataset.theme, skin: root.dataset.skin };
  d.undo(() => {
    if (before.theme) root.dataset.theme = before.theme;
    if (before.skin) root.dataset.skin = before.skin;
    else delete root.dataset.skin;
  });
  const looks: [string, string, string | null][] = [
    ["Mel", "light", "mel"],
    ["Noite na colmeia", "dark", "noite"],
    ["Claro", "light", null],
    ["Escuro", "dark", null],
  ];
  const label = el("div", "td-theme");
  d.box.append(label);
  let i = 0;
  const step = () => {
    const [name, theme, skin] = looks[i++ % looks.length];
    root.dataset.theme = theme;
    if (skin) root.dataset.skin = skin;
    else delete root.dataset.skin;
    label.textContent = `Tema: ${name}`;
  };
  if (d.calm) {
    label.textContent = "Claro, escuro, mel e noite na colmeia";
    return;
  }
  step();
  d.every(step, 1400);
}

const STOPS: Stop[] = [
  { target: ["#prompt"], title: "Aqui você conversa", text: "Escreva o que precisa e dê Enter. Olha uma conversa acontecendo:", preview: 150, demo: demoChat },
  { target: ["#pill-pick"], also: ["#launch"], title: "Com quem falar", text: "O Claude puro ou um dos seus agentes. Cada agente é uma abelha especialista.", demo: demoPill },
  { target: [".composer-row"], also: ["#chip-menu"], title: "Pasta, modelo e permissões", text: "Onde a conversa trabalha e quanto ela pode fazer sozinha. Haiku é o mais barato; Opus, o mais caprichado.", demo: demoChips },
  { target: ["#mine-group"], title: "Sua colmeia", text: "Seus agentes moram aqui. Um clique e você já está conversando com ele.", demo: demoMine },
  { target: ["#mine-pick"], title: "Já tem agentes?", text: "Escolha a pasta deles aqui. O Colmeia arruma o formato sozinho, sem apagar nada, e os agentes aparecem na hora. Criou um agente novo na pasta? Ele aparece sozinho." },
  { target: ["#history-group"], title: "Nada se perde", text: "Toda conversa fica guardada. A estrela favorita, o lápis renomeia.", demo: (d) => cycle(d, "#history .hist") },
  { target: ["#pill-dot"], title: "Ligado ao Claude Code", text: "", preview: 118, demo: demoLink },
  { target: ["#map-btn"], title: "A colmeia ao vivo", text: "Quem trabalha, quem terminou e quem precisa de você. As linhas mostram o que um Claude pediu a cada agente.", preview: 250, demo: demoHive },
  { target: ["#costs-btn"], title: "Quanto custou o mel", text: "Gasto por dia, por agente e por modelo.", preview: 120, demo: demoCosts },
  { target: ["#settings-btn"], title: "Do seu jeito", text: "Temas, notificações, pausa e este tour de novo, se quiser.", preview: 40, demo: demoThemes },
];

/** Última parada de quem ainda não tem agentes. */
const CREATE: Stop = {
  target: ["#mine-group"],
  title: "Agora, a sua colmeia",
  text: "As abelhas que você viu eram de exemplo. Em “Começar a usar”, eu te ajudo a criar a sua pasta, com um agente modelo explicado linha a linha.",
  demo: (d) => d.replace(),
};

/** Abelha desenhada (asas batem pelo CSS). */
export const BEE = `<svg viewBox="0 0 64 64" width="44" height="44" aria-hidden="true">
  <ellipse class="bee-wing bee-wing-l" cx="24" cy="20" rx="11" ry="7" />
  <ellipse class="bee-wing bee-wing-r" cx="40" cy="20" rx="11" ry="7" />
  <ellipse class="bee-body" cx="32" cy="38" rx="14" ry="17" />
  <path class="bee-stripe" d="M18.5 33h27M18 41h28M20.5 49h23" />
  <circle class="bee-eye" cx="27" cy="29" r="2.2" /><circle class="bee-eye" cx="37" cy="29" r="2.2" />
  <path class="bee-smile" d="M28 34.5q4 3 8 0" />
</svg>`;

let index = 0;
let stops: Stop[] = [];
let onEnd: () => void = () => undefined;
let onCreate: (() => void) | null = null;
let textOverride: string | null = null;
let timers: number[] = [];
let undos: (() => void)[] = [];

function visible(sel: string[]): HTMLElement | null {
  for (const s of sel) {
    const el = document.querySelector<HTMLElement>(s);
    if (!el) continue;
    const r = el.getBoundingClientRect();
    if (r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== "hidden") return el;
  }
  return null;
}

/** Retângulo do destaque: o alvo e os extras visíveis juntos. */
function spotRect(stop: Stop, el: HTMLElement): { left: number; top: number; right: number; bottom: number; width: number; height: number } {
  const rects = [el, ...(stop.also ?? []).map((s) => visible([s])).filter((x): x is HTMLElement => !!x)].map((x) => x.getBoundingClientRect());
  const left = Math.min(...rects.map((r) => r.left));
  const top = Math.min(...rects.map((r) => r.top));
  const right = Math.max(...rects.map((r) => r.right));
  const bottom = Math.max(...rects.map((r) => r.bottom));
  return { left, top, right, bottom, width: right - left, height: bottom - top };
}

/** Desfaz a demonstração da parada atual. */
function leave(): void {
  timers.forEach((t) => {
    window.clearTimeout(t);
    window.clearInterval(t);
  });
  timers = [];
  for (const u of undos.reverse()) {
    try {
      u();
    } catch {
      /* a tela mudou; segue desfazendo o resto */
    }
  }
  undos = [];
  textOverride = null;
  const box = $("#tour-demo");
  box.replaceChildren();
  box.hidden = true;
}

/** Entra na parada: prepara a prévia, posiciona e começa a demonstração. */
function enter(): void {
  leave();
  const stop = stops[index];
  const box = $("#tour-demo");
  box.hidden = !stop.preview;
  box.style.height = stop.preview ? `${stop.preview}px` : "";
  if (stop.demo) {
    const d: Demo = {
      box,
      calm: calm(),
      later: (fn, ms) => void timers.push(window.setTimeout(fn, ms)),
      every: (fn, ms) => void timers.push(window.setInterval(fn, ms)),
      undo: (fn) => void undos.push(fn),
      replace: () => requestAnimationFrame(place),
      text: (t) => {
        textOverride = t;
        $("#tour-text").textContent = t;
      },
    };
    try {
      stop.demo(d);
    } catch {
      /* demonstração quebrada não trava o tour */
    }
  }
  place();
}

function place(): void {
  const stop = stops[index];
  const el = visible(stop.target);
  const root = $("#tour");
  const spot = $("#tour-spot");
  const bubble = $("#tour-bubble");
  const bee = $("#tour-bee");
  if (!el) return next(1);
  const r = spotRect(stop, el);
  const pad = 6;
  Object.assign(spot.style, { left: `${r.left - pad}px`, top: `${r.top - pad}px`, width: `${r.width + pad * 2}px`, height: `${r.height + pad * 2}px` });
  $("#tour-title").textContent = stop.title;
  $("#tour-text").textContent = textOverride ?? stop.text;
  $("#tour-count").textContent = `${index + 1} de ${stops.length}`;
  $<HTMLButtonElement>("#tour-back").disabled = index === 0;
  $("#tour-next").textContent = index === stops.length - 1 ? "Começar a usar" : "Próximo";
  // Balão abaixo do alvo; sem espaço, acima; ao lado se o alvo for alto.
  const bw = Math.min(stop.preview ? 360 : 320, window.innerWidth - 24);
  bubble.style.width = `${bw}px`;
  const bh = bubble.offsetHeight || 140;
  let left: number;
  let top: number;
  if (r.height > window.innerHeight * 0.45 || (r.bottom + bh + 24 > window.innerHeight && r.top - bh - 24 < 0)) {
    left = r.right + 18;
    top = Math.max(12, Math.min(r.top + 20, window.innerHeight - bh - 12));
  } else if (r.bottom + bh + 24 <= window.innerHeight) {
    left = r.left + r.width / 2 - bw / 2;
    top = r.bottom + 18;
  } else {
    left = r.left + r.width / 2 - bw / 2;
    top = r.top - bh - 18;
  }
  left = Math.max(12, Math.min(left, window.innerWidth - bw - 12));
  top = Math.max(12, Math.min(top, window.innerHeight - bh - 12));
  Object.assign(bubble.style, { left: `${left}px`, top: `${top}px` });
  // A abelha pousa no canto do balão mais perto do alvo.
  const bx = Math.max(4, Math.min(left - 22, window.innerWidth - 48));
  const by = Math.max(4, top - 30);
  bee.style.transform = `translate(${bx}px, ${by}px) rotate(${bx > (Number(bee.dataset.x) || 0) ? 8 : -8}deg)`;
  bee.dataset.x = String(bx);
  root.dataset.calm = String(calm());
  $<HTMLButtonElement>("#tour-next").focus({ preventScroll: true });
}

function next(dir: 1 | -1): void {
  const n = index + dir;
  if (n < 0) return;
  if (n >= stops.length) return end(true);
  index = n;
  enter();
}

function end(finished: boolean): void {
  leave();
  const root = $("#tour");
  root.hidden = true;
  document.removeEventListener("keydown", keys, true);
  window.removeEventListener("resize", place);
  prefs.set("tourDone", "1");
  if (finished && !calm()) burst();
  onEnd();
  if (finished && onCreate && stops.includes(CREATE)) onCreate();
}

/** Comemoração: alguns hexágonos sobem e somem. */
function burst(): void {
  const box = document.createElement("div");
  box.className = "tour-burst";
  for (let i = 0; i < 14; i++) {
    const h = document.createElement("span");
    h.style.setProperty("--x", `${(Math.random() - 0.5) * 360}px`);
    h.style.setProperty("--d", `${0.9 + Math.random() * 0.8}s`);
    h.style.setProperty("--s", `${0.6 + Math.random() * 0.8}`);
    h.style.left = `${45 + Math.random() * 10}%`;
    box.append(h);
  }
  document.body.append(box);
  window.setTimeout(() => box.remove(), 2000);
}

function keys(e: KeyboardEvent): void {
  if ($("#tour").hidden) return;
  if (e.key === "Escape") end(false);
  else if (e.key === "ArrowRight") next(1);
  else if (e.key === "ArrowLeft") next(-1);
  else return;
  e.preventDefault();
  e.stopPropagation();
}

/** Começa o tour. `done` roda ao terminar ou pular; `create`, ao terminar o
 * tour de quem ainda não tem agentes (leva a criar a pasta deles). */
export function startTour(done: () => void = () => undefined, create?: () => void): void {
  noAgents = !document.querySelector("#mine [data-agent]");
  onCreate = create ?? null;
  stops = [...STOPS, ...(noAgents ? [CREATE] : [])].filter((s) => visible(s.target));
  if (!stops.length) return done();
  onEnd = done;
  index = 0;
  const root = $("#tour");
  root.hidden = false;
  const bee = $("#tour-bee");
  // Entra voando do canto de cima.
  bee.style.transition = "none";
  bee.style.transform = `translate(${window.innerWidth - 80}px, -60px)`;
  void bee.offsetWidth;
  bee.style.transition = "";
  document.addEventListener("keydown", keys, true);
  window.addEventListener("resize", place);
  requestAnimationFrame(enter);
}

/** Tour só com as paradas dadas (as novidades de uma versão). */
export function startTourWith(list: Stop[], done: () => void = () => undefined): void {
  noAgents = !document.querySelector("#mine [data-agent]");
  onCreate = null;
  stops = list.filter((s) => visible(s.target));
  if (!stops.length) return done();
  onEnd = done;
  index = 0;
  $("#tour").hidden = false;
  const bee = $("#tour-bee");
  bee.style.transition = "none";
  bee.style.transform = `translate(${window.innerWidth - 80}px, -60px)`;
  void bee.offsetWidth;
  bee.style.transition = "";
  document.addEventListener("keydown", keys, true);
  window.addEventListener("resize", place);
  requestAnimationFrame(enter);
}

export function wireTour(): void {
  $("#tour-bee").innerHTML = BEE;
  // Clique no tour não chega ao documento: lá ele fecharia os menus que a
  // demonstração abriu.
  $("#tour").addEventListener("click", (e) => e.stopPropagation());
  $("#tour-next").addEventListener("click", () => next(1));
  $("#tour-back").addEventListener("click", () => next(-1));
  $("#tour-skip").addEventListener("click", () => end(false));
}
