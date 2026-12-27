// Painel de custos: soma das respostas do chat (custos.jsonl, gravado pelo
// backend a cada `result`) por dia, agente e modelo. Os números são o custo
// estimado pelo preço da API que o próprio Claude Code informa.
import { invoke } from "@tauri-apps/api/core";
import { formatCost, formatTokens } from "./chat";
import { BEE } from "./tour";

/** Colmeia (cortiço) que marca o "Agora" nas barras de uso. */
const HIVE = `<svg viewBox="0 0 24 26" width="22" height="24" aria-hidden="true">
  <path class="hive-body" d="M4 21.5C4 10 7.8 3 12 3s8 7 8 18.5Z" />
  <path class="hive-band" d="M8.3 8h7.4M5.7 12.5h12.6M4.5 17h15" />
  <ellipse class="hive-door" cx="12" cy="19" rx="2.5" ry="2" />
  <rect class="hive-base" x="2.5" y="21" width="19" height="3" rx="1.4" />
</svg>`;

interface Sum {
  cost: number;
  tokens: number;
  turns: number;
  sessions: number;
}
interface Summary {
  from: string;
  to: string;
  total: Sum;
  by_day: (Sum & { day: string })[];
  by_agent: (Sum & { agent: string })[];
  by_model: (Sum & { model: string })[];
}

const $ = <T extends HTMLElement = HTMLElement>(s: string) => document.querySelector<T>(s)!;
const PERIODS: { days: number | null; label: string }[] = [
  { days: 7, label: "7 dias" },
  { days: 30, label: "30 dias" },
  { days: 90, label: "90 dias" },
  { days: null, label: "Tudo" },
];
/** Mais dias que isto viram colunas por semana (senão as barras somem). */
const MAX_BARS = 120;

let period: number | null = 30;
let showTable = false;

const ptDate = (iso: string, opts: Intl.DateTimeFormatOptions = { day: "2-digit", month: "2-digit" }) =>
  new Date(`${iso}T12:00:00`).toLocaleDateString("pt-BR", opts);

function cell(tag: "td" | "th" | "div" | "span", text: string, cls = ""): HTMLElement {
  const c = document.createElement(tag);
  c.textContent = text;
  if (cls) c.className = cls;
  return c;
}

/** Valor "redondo" para o topo do eixo (1, 2, 2,5 ou 5 × 10^n). */
function niceMax(v: number): number {
  if (v <= 0) return 0.01;
  const p = 10 ** Math.floor(Math.log10(v));
  for (const m of [1, 2, 2.5, 5, 10]) if (m * p >= v) return m * p;
  return 10 * p;
}

type Bar = Sum & { label: string; title: string };

/** Dias, ou semanas quando o período é longo. */
function bars(s: Summary): Bar[] {
  const days = s.by_day;
  if (days.length <= MAX_BARS) return days.map((d) => ({ ...d, label: ptDate(d.day), title: ptDate(d.day, { weekday: "short", day: "2-digit", month: "2-digit", year: "numeric" }) }));
  const out: Bar[] = [];
  for (let i = 0; i < days.length; i += 7) {
    const week = days.slice(i, i + 7);
    out.push({
      cost: week.reduce((a, d) => a + d.cost, 0),
      tokens: week.reduce((a, d) => a + d.tokens, 0),
      turns: week.reduce((a, d) => a + d.turns, 0),
      sessions: week.reduce((a, d) => a + d.sessions, 0),
      label: ptDate(week[0].day),
      title: `${ptDate(week[0].day)} a ${ptDate(week[week.length - 1].day)}`,
    });
  }
  return out;
}

/** Colunas de custo por dia em SVG: uma série só (sem legenda), barras
 * finas com topo arredondado, grade discreta e dica ao passar o mouse. */
function chart(list: Bar[]): SVGSVGElement {
  const NS = "http://www.w3.org/2000/svg";
  const W = 640;
  const H = 200;
  const left = 52;
  const right = 8;
  const top = 10;
  const bottom = 24;
  const plotW = W - left - right;
  const plotH = H - top - bottom;
  const max = niceMax(Math.max(...list.map((b) => b.cost), 0));
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", `0 0 ${W} ${H}`);
  svg.setAttribute("class", "cost-chart");
  svg.setAttribute("role", "img");
  svg.setAttribute("aria-label", "Custo estimado por dia");
  const add = (tag: string, attrs: Record<string, string | number>, text?: string) => {
    const e = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
    if (text !== undefined) e.textContent = text;
    svg.append(e);
    return e;
  };
  for (const f of [0, 0.5, 1]) {
    const y = top + plotH - f * plotH;
    add("line", { x1: left, x2: W - right, y1: y, y2: y, class: f === 0 ? "cc-base" : "cc-grid" });
    add("text", { x: left - 6, y: y + 3.5, class: "cc-tick", "text-anchor": "end" }, formatCost(max * f));
  }
  const slot = plotW / list.length;
  const gap = Math.max(2, slot * 0.25);
  const bw = Math.min(24, Math.max(1, slot - gap));
  const tip = $("#cost-tip");
  list.forEach((b, i) => {
    const x = left + i * slot + (slot - bw) / 2;
    const h = (b.cost / max) * plotH;
    if (h > 0) {
      const y = top + plotH - h;
      const r = Math.min(4, bw / 2, h);
      // Topo arredondado, base reta na linha do zero.
      add("path", {
        class: "cc-bar",
        d: `M${x},${top + plotH}V${y + r}Q${x},${y} ${x + r},${y}H${x + bw - r}Q${x + bw},${y} ${x + bw},${y + r}V${top + plotH}Z`,
      });
    }
    // Área de toque da coluna inteira (maior que a barra).
    const hit = add("rect", { x: left + i * slot, y: top, width: slot, height: plotH, class: "cc-hit", tabindex: 0 });
    hit.setAttribute("aria-label", `${b.title}: ${formatCost(b.cost)}`);
    const show = () => {
      tip.replaceChildren(cell("div", b.title, "tip-head"), cell("div", formatCost(b.cost), "tip-val"), cell("div", `${formatTokens(b.tokens)} tokens · ${b.turns} resposta${b.turns === 1 ? "" : "s"}`, "tip-sub"));
      tip.hidden = false;
      const box = svg.getBoundingClientRect();
      const px = box.left + ((left + (i + 0.5) * slot) / W) * box.width;
      const host = tip.offsetParent?.getBoundingClientRect() ?? { left: 0, top: 0 };
      tip.style.left = `${Math.min(Math.max(px - host.left - tip.offsetWidth / 2, 0), box.width - tip.offsetWidth + (box.left - host.left))}px`;
      tip.style.top = `${box.top - host.top + ((top + plotH - h) / H) * box.height - tip.offsetHeight - 8}px`;
    };
    hit.addEventListener("mouseenter", show);
    hit.addEventListener("focus", show);
    hit.addEventListener("mouseleave", () => (tip.hidden = true));
    hit.addEventListener("blur", () => (tip.hidden = true));
  });
  // Rótulos de data: começo, meio e fim.
  const marks = list.length > 2 ? [0, Math.floor((list.length - 1) / 2), list.length - 1] : list.map((_, i) => i);
  for (const i of marks) {
    const anchor = i === 0 ? "start" : i === list.length - 1 ? "end" : "middle";
    const x = i === 0 ? left : i === list.length - 1 ? W - right : left + (i + 0.5) * slot;
    add("text", { x, y: H - 6, class: "cc-tick", "text-anchor": anchor }, list[i].label);
  }
  return svg;
}

function table(head: string[], rows: string[][]): HTMLTableElement {
  const t = document.createElement("table");
  t.className = "cost-table";
  const tr = document.createElement("tr");
  head.forEach((h, i) => tr.append(cell("th", h, i ? "num" : "")));
  const thead = document.createElement("thead");
  thead.append(tr);
  const tbody = document.createElement("tbody");
  for (const r of rows) {
    const row = document.createElement("tr");
    r.forEach((v, i) => row.append(cell("td", v, i ? "num" : "")));
    tbody.append(row);
  }
  t.append(thead, tbody);
  return t;
}

const sumCols = (s: Sum) => [formatCost(s.cost), formatTokens(s.tokens), String(s.turns), String(s.sessions)];

function tile(label: string, value: string): HTMLElement {
  const d = document.createElement("div");
  d.className = "stat";
  d.append(cell("div", label, "stat-label"), cell("div", value, "stat-value"));
  return d;
}

async function paint(): Promise<void> {
  document.querySelectorAll<HTMLButtonElement>("#cost-periods button").forEach((b) => b.setAttribute("aria-pressed", String((b.dataset.days ? Number(b.dataset.days) : null) === period)));
  const body = $("#cost-body");
  let s: Summary;
  try {
    s = await invoke<Summary>("cost_summary", { days: period });
  } catch (e) {
    body.textContent = `Não foi possível ler os custos: ${e}`;
    return;
  }
  $("#cost-range").textContent = `${ptDate(s.from, { day: "2-digit", month: "2-digit", year: "numeric" })} a ${ptDate(s.to, { day: "2-digit", month: "2-digit", year: "numeric" })}`;
  const tiles = document.createElement("div");
  tiles.className = "stats";
  tiles.append(tile("Custo estimado", formatCost(s.total.cost)), tile("Tokens", formatTokens(s.total.tokens)), tile("Respostas", String(s.total.turns)), tile("Conversas", String(s.total.sessions)));
  const parts: HTMLElement[] = [tiles];
  if (!s.total.turns) {
    const empty = document.createElement("p");
    empty.className = "cost-empty";
    empty.textContent = "Nenhuma resposta do chat neste período. Os custos passam a ser anotados a partir desta versão.";
    parts.push(empty);
  } else {
    const list = bars(s);
    const h = document.createElement("div");
    h.className = "cost-h";
    h.append(cell("span", list.length === s.by_day.length ? "Custo por dia" : "Custo por semana", "cost-h-title"));
    const toggle = document.createElement("button");
    toggle.type = "button";
    toggle.className = "link";
    toggle.textContent = showTable ? "Ver gráfico" : "Ver tabela";
    toggle.addEventListener("click", () => {
      showTable = !showTable;
      void paint();
    });
    h.append(toggle);
    parts.push(h);
    if (showTable) {
      const rows = list.filter((b) => b.turns).reverse().map((b) => [b.title, ...sumCols(b)]);
      const wrap = document.createElement("div");
      wrap.className = "cost-scroll";
      wrap.append(table(["Período", "Custo", "Tokens", "Respostas", "Conversas"], rows));
      parts.push(wrap);
    } else {
      const box = document.createElement("div");
      box.className = "cost-chart-box";
      box.append(chart(list));
      parts.push(box);
    }
    const two = document.createElement("div");
    two.className = "cost-two";
    const block = (title: string, t: HTMLTableElement) => {
      const d = document.createElement("div");
      const h3 = document.createElement("h2");
      h3.textContent = title;
      d.append(h3, t);
      return d;
    };
    two.append(
      block("Por agente", table(["Agente", "Custo", "Tokens", "Resp.", "Conv."], s.by_agent.map((a) => [a.agent, ...sumCols(a)]))),
      block("Por modelo", table(["Modelo", "Custo", "Tokens", "Resp.", "Conv."], s.by_model.map((m) => [m.model.replace(/^claude-/, ""), ...sumCols(m)]))),
    );
    parts.push(two);
  }
  body.replaceChildren(...parts);
}

// --- Uso do plano (como em claude.ai › Configurações › Uso) ---------------

interface Window_ {
  utilization: number;
  resets_at: number;
}
interface PlanUsage {
  five_hour?: Window_ | null;
  seven_day?: Window_ | null;
  at?: number;
  plan?: string | null;
}

const FIVE_H = 5 * 3600;
const SEVEN_D = 7 * 86400;
/** Dados mais velhos que isto, com a aba aberta: pergunta de novo sozinho. */
const STALE_S = 5 * 60;
/** Com a aba aberta, relê o uso (que chega com cada resposta do chat e das
 * rotinas) e move o marcador "Agora", sem gastar nada. */
const LIVE_MS = 10 * 1000;
let live: number | undefined;
let tab: "custos" | "uso" = "custos";
let refreshing = false;
/** Erro do último "Atualizar agora", mostrado embaixo. */
let usageErr = "";

const hhmm = (t: number) => new Date(t * 1000).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
const weekdayShort = (t: number) => new Date(t * 1000).toLocaleDateString("pt-BR", { weekday: "short" });
const weekdayLong = (t: number) => new Date(t * 1000).toLocaleDateString("pt-BR", { weekday: "long" });

function el(tag: string, cls: string, text = ""): HTMLElement {
  const e = document.createElement(tag);
  e.className = cls;
  if (text) e.textContent = text;
  return e;
}

/** Uma linha: nome e reinício, barra com o "Agora" e a porcentagem. */
function usageRow(name: string, reset: string, used: number, nowFrac: number, nowLabel: string): HTMLElement {
  const row = el("div", "use-row");
  const left = el("div", "use-l");
  left.append(el("div", "use-name", name), el("div", "use-reset", reset));
  const mid = el("div", "use-mid");
  const bar = el("div", "use-bar");
  const fill = el("div", "use-fill");
  fill.style.width = `${Math.min(100, used * 100)}%`;
  if (used >= 0.9) fill.dataset.level = "high";
  // O "Agora" é uma colmeia em cima da barra, com um traço fino até ela.
  const now = el("div", "use-now");
  now.innerHTML = HIVE;
  const label = el("div", "use-now-label", nowLabel);
  const pos = `${Math.min(100, Math.max(0, nowFrac * 100))}%`;
  now.style.left = pos;
  label.style.left = pos;
  // A abelha voa na ponta do que já foi usado.
  const bee = el("div", "use-bee");
  bee.innerHTML = BEE;
  bee.style.left = `${Math.min(100, used * 100)}%`;
  bar.append(fill, bee, now);
  mid.append(bar, label);
  row.append(left, mid, el("div", "use-pct", `${Math.round(used * 100)}%`));
  return row;
}

function duration(s: number): string {
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return h ? `${h} h ${m} min` : `${m} min`;
}

/** A frase do topo, pelo ritmo da semana (e da sessão, se estiver no fim). */
function verdict(five: Window_ | null, week: Window_ | null, now: number): string {
  if (five && five.utilization >= 1) return `Limite da sessão atingido. Libera às ${hhmm(five.resets_at)}.`;
  if (week && week.utilization >= 1) return `Limite da semana atingido. Libera ${weekdayLong(week.resets_at)}, ${hhmm(week.resets_at)}.`;
  if (five && five.utilization >= 0.8) return `Sessão quase no limite (${Math.round(five.utilization * 100)}%). Ela reinicia às ${hhmm(five.resets_at)}.`;
  if (!week) return "Uso da sessão atual abaixo.";
  const elapsed = Math.max(0.02, (now - (week.resets_at - SEVEN_D)) / SEVEN_D);
  const pace = week.utilization / elapsed;
  return pace <= 1
    ? `Dentro do previsto. Você deve chegar à redefinição de ${weekdayLong(week.resets_at)} com folga.`
    : `Acima do ritmo. Se continuar assim, o limite da semana acaba antes da redefinição de ${weekdayLong(week.resets_at)}.`;
}

/** Janela que já reiniciou desde a leitura: uso zero até a próxima resposta. */
function current(w: Window_ | null | undefined, now: number): Window_ | null {
  if (!w) return null;
  return now >= w.resets_at ? null : w;
}

async function paintUsage(refresh = false): Promise<void> {
  const body = $("#use-body");
  let u: PlanUsage;
  try {
    u = await invoke<PlanUsage>("plan_usage", { refresh });
    if (refresh) usageErr = "";
  } catch (e) {
    u = await invoke<PlanUsage>("plan_usage", { refresh: false }).catch(() => ({}));
    if (refresh) usageErr = `Não deu para atualizar: ${e}`;
  }
  const now = Math.floor(Date.now() / 1000);
  const parts: HTMLElement[] = [];
  const head = el("div", "use-head");
  head.append(el("span", "use-title", "Seu uso"));
  if (u.plan) head.append(el("span", "use-plan", u.plan.charAt(0).toUpperCase() + u.plan.slice(1)));
  parts.push(head);
  if (!u.at) {
    parts.push(el("p", "use-status", "Ainda sem dados do plano. Eles chegam com a próxima resposta do chat, ou clique em Atualizar agora."));
  } else {
    const five = current(u.five_hour, now);
    const week = current(u.seven_day, now);
    parts.push(el("p", "use-status", verdict(five, week, now)));
    const rows = el("div", "use-rows");
    if (five) {
      const start = five.resets_at - FIVE_H;
      rows.append(usageRow("Sessão atual", `Reinicia ${weekdayShort(five.resets_at)}, ${hhmm(five.resets_at)}`, five.utilization, (now - start) / FIVE_H, `Agora: ${duration(now - start)} de 5 h`));
    } else {
      rows.append(usageRow("Sessão atual", "Começa na próxima mensagem", 0, 0, ""));
    }
    if (week) {
      const start = week.resets_at - SEVEN_D;
      const day = Math.min(7, Math.floor((now - start) / 86400) + 1);
      const long = weekdayLong(week.resets_at);
      rows.append(usageRow("Esta semana", `Reinicia ${long}, ${hhmm(week.resets_at)}`, week.utilization, (now - start) / SEVEN_D, `Agora: dia ${day} de 7`));
    }
    parts.push(rows);
  }
  const foot = el("div", "use-foot");
  const when = u.at ? `Atualizado às ${hhmm(u.at)}, pelo Claude Code.` : "";
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "link";
  btn.textContent = refreshing ? "Atualizando…" : "Atualizar agora";
  btn.disabled = refreshing;
  btn.addEventListener("click", () => void doRefresh());
  foot.append(el("span", "", when), btn);
  const err = el("div", "use-err", usageErr);
  parts.push(foot, err);
  parts.push(el("p", "h-note use-note", "Os mesmos números de claude.ai › Configurações › Uso, em tempo real: o Claude Code informa o uso em cada resposta do chat e das rotinas. Com esta aba aberta e sem resposta há 5 min, o Colmeia faz sozinho uma pergunta mínima ao Haiku, que gasta um pouco do limite."));
  body.replaceChildren(...parts);
  if (!refresh && !refreshing && !usageErr && (!u.at || now - u.at > STALE_S)) void doRefresh();
}

async function doRefresh(): Promise<void> {
  if (refreshing) return;
  refreshing = true;
  await paintUsage(false).catch(() => undefined);
  try {
    await paintUsage(true);
  } finally {
    refreshing = false;
    if (tab === "uso") await paintUsage(false).catch(() => undefined);
  }
}

function showTab(t: "custos" | "uso"): void {
  tab = t;
  document.querySelectorAll<HTMLButtonElement>("#cost-tabs button").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.tab === t)));
  const uso = t === "uso";
  $("#cost-body").hidden = uso;
  $("#cost-periods").hidden = uso;
  $("#cost-range").hidden = uso;
  $("#cost-note").hidden = uso;
  $("#use-body").hidden = !uso;
  window.clearInterval(live);
  live = undefined;
  if (uso) {
    void paintUsage(false);
    live = window.setInterval(() => {
      if (!$<HTMLDialogElement>("#costs").open || tab !== "uso") {
        window.clearInterval(live);
        live = undefined;
        return;
      }
      if (!refreshing) void paintUsage(false).catch(() => undefined);
    }, LIVE_MS);
  } else void paint();
}

export function openCosts(): void {
  const dialog = $<HTMLDialogElement>("#costs");
  if (!dialog.open) dialog.showModal();
  showTab(tab);
}

export function wireCosts(): void {
  document.querySelectorAll<HTMLButtonElement>("#cost-tabs button").forEach((b) => b.addEventListener("click", () => showTab(b.dataset.tab === "uso" ? "uso" : "custos")));
  const seg = $("#cost-periods");
  seg.replaceChildren(
    ...PERIODS.map((p) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "seg-btn";
      b.textContent = p.label;
      if (p.days) b.dataset.days = String(p.days);
      b.addEventListener("click", () => {
        period = p.days;
        void paint();
      });
      return b;
    }),
  );
}
