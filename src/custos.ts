// Painel de custos: soma das respostas do chat (custos.jsonl, gravado pelo
// backend a cada `result`) por dia, agente e modelo. Os números são o custo
// estimado pelo preço da API que o próprio Claude Code informa.
import { invoke } from "@tauri-apps/api/core";
import { formatCost, formatTokens } from "./chat";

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

export function openCosts(): void {
  const dialog = $<HTMLDialogElement>("#costs");
  if (!dialog.open) dialog.showModal();
  void paint();
}

export function wireCosts(): void {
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
