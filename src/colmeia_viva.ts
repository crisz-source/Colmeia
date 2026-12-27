// A colmeia ao vivo: cada agente é um hexágono que acende, pulsa enquanto
// trabalha e fica âmbar quando precisa de você; agentes abertos por um Claude
// (MCP) ganham uma linha animada a partir do hexágono central. E a colmeia
// que cresce: favos preenchidos conforme o uso (agentes, conversas,
// favoritas), na tela inicial e na marca da barra lateral.

export type HiveState = "off" | "ready" | "working" | "needs_you";

export interface HiveAgent {
  name: string;
  description: string;
  state: HiveState;
  /** Aberto por um Claude pelo MCP (linha de delegação). */
  delegated: boolean;
  /** Painéis e conversas abertos com ele. */
  open: number;
}

export interface HiveData {
  coordinator: HiveState;
  agents: HiveAgent[];
}

const NS = "http://www.w3.org/2000/svg";
const R = 46; // raio do hexágono (vértice)
const W = Math.sqrt(3) * R; // largura (pontas para cima)
const GAP = 7;

const LABEL: Record<HiveState, string> = {
  off: "dormindo",
  ready: "pronto",
  working: "trabalhando",
  needs_you: "precisa de você",
};

/** Centros em anéis ao redor do (0,0), em coordenadas axiais. */
function ringCells(n: number): [number, number][] {
  const out: [number, number][] = [];
  const dirs: [number, number][] = [[1, 0], [1, -1], [0, -1], [-1, 0], [-1, 1], [0, 1]];
  for (let ring = 1; out.length < n; ring++) {
    let q = -ring;
    let r = ring;
    // Começa no canto de baixo à esquerda e anda pelos 6 lados.
    for (let side = 0; side < 6 && out.length < n; side++) {
      for (let k = 0; k < ring && out.length < n; k++) {
        out.push([q, r]);
        q += dirs[side][0];
        r += dirs[side][1];
      }
    }
  }
  return out;
}

const toXY = ([q, r]: [number, number]) => {
  const s = W + GAP;
  return { x: s * (q + r / 2), y: s * (Math.sqrt(3) / 2) * r };
};

function hexPoints(cx: number, cy: number, r = R): string {
  return Array.from({ length: 6 }, (_, i) => {
    const a = (Math.PI / 180) * (60 * i - 90);
    return `${(cx + r * Math.cos(a)).toFixed(1)},${(cy + r * Math.sin(a)).toFixed(1)}`;
  }).join(" ");
}

function el<K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number>, text?: string): SVGElementTagNameMap[K] {
  const e = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
  if (text !== undefined) e.textContent = text;
  return e;
}

/** Nome cabe no hexágono: corta com reticências. */
const fit = (s: string, n = 13) => (s.length > n ? `${s.slice(0, n - 1)}…` : s);

/** Desenha o mapa em `host`. `pick` recebe o nome do agente (null = o
 * Claude coordenador). */
export function paintHive(host: HTMLElement, data: HiveData, pick: (agent: string | null) => void): void {
  const cells = ringCells(data.agents.length);
  const pts = [{ x: 0, y: 0 }, ...cells.map(toXY)];
  const minX = Math.min(...pts.map((p) => p.x)) - W / 2 - 24;
  const maxX = Math.max(...pts.map((p) => p.x)) + W / 2 + 24;
  const minY = Math.min(...pts.map((p) => p.y)) - R - 24;
  const maxY = Math.max(...pts.map((p) => p.y)) + R + 24;
  const svg = el("svg", { viewBox: `${minX} ${minY} ${maxX - minX} ${maxY - minY}`, class: "hive-svg", role: "group", "aria-label": "Mapa da colmeia" });
  // As ligações "pedido por um Claude" vão POR CIMA dos favos (antes ficavam
  // por baixo e sumiam atrás do favo do meio). Saem da borda do Claude e
  // chegam na borda do agente, com um ponto em cada ponta e uma abelhinha
  // indo e voltando enquanto ele trabalha.
  const shapes = el("g", { class: "hive-shapes" });
  const labels = el("g", { class: "hive-labels" });
  const lines = el("g", { class: "hive-lines" });
  const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const link = (x: number, y: number, st: HiveState) => {
    const d = Math.hypot(x, y);
    if (d < 1) return;
    // De centro a centro, saindo um pouco do meio para não nascer em cima
    // do nome.
    const ux = x / d, uy = y / d, gap = 24;
    const x1 = ux * gap, y1 = uy * gap, x2 = x - ux * gap, y2 = y - uy * gap;
    const g = el("g", { class: "hive-link", "data-state": st });
    g.append(el("line", { x1, y1, x2, y2, class: "hive-line-halo" }));
    g.append(el("line", { x1, y1, x2, y2, class: "hive-line", "data-state": st }));
    g.append(el("circle", { cx: x1, cy: y1, r: 4, class: "hive-line-end" }));
    g.append(el("circle", { cx: x2, cy: y2, r: 4, class: "hive-line-end" }));
    if (st === "working" && !calm) {
      const bee = el("circle", { r: 5, class: "hive-line-bee" });
      const mv = el("animateMotion", { dur: "1.8s", repeatCount: "indefinite", path: `M${x1.toFixed(1)},${y1.toFixed(1)} L${x2.toFixed(1)},${y2.toFixed(1)} L${x1.toFixed(1)},${y1.toFixed(1)}` });
      bee.append(mv);
      g.append(bee);
    }
    lines.append(g);
  };
  const cell = (x: number, y: number, name: string, sub: string, st: HiveState, title: string, agent: string | null, center = false, extra = "") => {
    // O favo (forma) fica na camada de baixo; nome, estado e abelha na de
    // cima. Entre as duas passam as linhas de delegação: elas cruzam os favos
    // sem cobrir os nomes.
    const shape = el("g", { class: `hive-shape${center ? " hive-center" : ""}`, "data-state": st });
    shape.append(el("polygon", { class: "hive-glow", points: hexPoints(x, y, R + 5) }));
    shape.append(el("polygon", { class: "hive-hex", points: hexPoints(x, y) }));
    shapes.append(shape);
    const g = el("g", { class: `hive-cell${center ? " hive-center" : ""}`, "data-state": st, tabindex: 0, role: "button", "aria-label": `${name}: ${LABEL[st]}` });
    if (agent) g.setAttribute("data-agent", agent);
    g.append(el("title", {}, title));
    shape.append(el("title", {}, title));
    const hover = (on: boolean) => () => shape.classList.toggle("hover", on);
    for (const t of [shape, g]) {
      t.addEventListener("mouseenter", hover(true));
      t.addEventListener("mouseleave", hover(false));
    }
    g.addEventListener("focus", hover(true));
    g.addEventListener("blur", hover(false));
    g.append(el("text", { x, y: y - 2, class: "hive-name", "text-anchor": "middle" }, fit(name)));
    g.append(el("text", { x, y: y + 15, class: "hive-sub", "text-anchor": "middle" }, sub));
    if (extra) g.append(el("text", { x, y: y + 28, class: "hive-extra", "text-anchor": "middle" }, extra));
    if (st === "needs_you") {
      g.append(el("circle", { cx: x + W / 2 - 10, cy: y - R + 16, r: 10, class: "hive-badge" }));
      g.append(el("text", { x: x + W / 2 - 10, y: y - R + 20.5, class: "hive-badge-t", "text-anchor": "middle" }, "!"));
    }
    if (st === "working") {
      // Uma abelhinha dando voltas no favo que trabalha.
      const orbit = el("g", { class: "hive-orbit" });
      orbit.style.transformOrigin = `${x}px ${y}px`;
      orbit.append(el("circle", { cx: x, cy: y - R - 4, r: 4.5, class: "hive-bee" }));
      g.append(orbit);
    }
    const go = () => pick(agent);
    g.addEventListener("click", go);
    shape.addEventListener("click", go);
    g.addEventListener("keydown", (e) => {
      if ((e as KeyboardEvent).key === "Enter" || (e as KeyboardEvent).key === " ") {
        e.preventDefault();
        go();
      }
    });
    labels.append(g);
  };
  data.agents.forEach((a, i) => {
    const { x, y } = toXY(cells[i]);
    if (a.delegated) link(x, y, a.state);
    const extra = a.open > 1 && a.state !== "off" ? `${a.open} conversas` : "";
    cell(x, y, a.name, LABEL[a.state], a.state, `${a.name}${a.description ? `\n${a.description}` : ""}\n${LABEL[a.state]}${extra ? ` (${extra} abertas)` : ""}${a.delegated ? " (pedido por um Claude)" : ""}`, a.name, false, extra);
  });
  cell(0, 0, "Claude", data.agents.some((a) => a.delegated) ? "coordenando" : data.coordinator === "off" ? "à disposição" : LABEL[data.coordinator], data.agents.some((a) => a.delegated && a.state === "working") ? "working" : data.coordinator, "O Claude que conversa com você e distribui tarefas", null, true);
  svg.append(shapes, lines, labels);
  host.replaceChildren(svg);
}

/** Resumo em palavras: "2 trabalhando · 1 precisa de você · 6 dormindo". */
export function hiveSummary(data: HiveData): string {
  const n = (s: HiveState) => data.agents.filter((a) => a.state === s).length;
  const parts = [
    n("needs_you") && `${n("needs_you")} precisa${n("needs_you") > 1 ? "m" : ""} de você`,
    n("working") && `${n("working")} trabalhando`,
    n("ready") && `${n("ready")} pronto${n("ready") > 1 ? "s" : ""}`,
    n("off") && `${n("off")} dormindo`,
  ].filter(Boolean);
  return parts.join(" · ") || "Nenhum agente ainda";
}

// --- Colmeia que cresce ----------------------------------------------------

export interface Growth {
  agents: number;
  conversations: number;
  favorites: number;
}

/** Favos da colmeia: 2 por agente, 1 a cada 5 conversas, 1 por favorita
 * (até 3). A colmeia da tela inicial tem 19 favos; passando disso, sobe de
 * nível e recomeça a encher. */
export function favos(g: Growth): { total: number; level: number; filled: number; parts: string } {
  const fromAgents = g.agents * 2;
  const fromTalk = Math.floor(g.conversations / 5);
  const fromFav = Math.min(3, g.favorites);
  const total = fromAgents + fromTalk + fromFav;
  const level = Math.floor(total / 19) + 1;
  const filled = total % 19 || (total > 0 ? 19 : 0);
  const parts = `${fromAgents} por ${g.agents} agente${g.agents === 1 ? "" : "s"}, ${fromTalk} por ${g.conversations} conversa${g.conversations === 1 ? "" : "s"}, ${fromFav} por favoritas`;
  return { total, level, filled, parts };
}

/** Colmeia de 19 favos (centro + 2 anéis); `filled` acesos, os `fresh`
 * últimos com a animação de recém-preenchidos. */
export function paintGrowth(host: HTMLElement, g: Growth, fresh: number): void {
  const f = favos(g);
  const cells: [number, number][] = [[0, 0], ...ringCells(18)];
  const r = 11;
  const w = Math.sqrt(3) * r;
  const svg = el("svg", { viewBox: `${-2.6 * w - 2} ${-2.4 * w - 2} ${5.2 * w + 4} ${4.8 * w + 4}`, class: "growth-svg", "aria-hidden": "true" });
  cells.forEach(([q, rr], i) => {
    const s = w + 2;
    const x = s * (q + rr / 2);
    const y = s * (Math.sqrt(3) / 2) * rr;
    const on = i < f.filled;
    const cls = `growth-cell${on ? " on" : ""}${on && i >= f.filled - fresh ? " fresh" : ""}`;
    const p = el("polygon", { points: hexPoints(x, y, r), class: cls });
    if (on && i >= f.filled - fresh) p.style.animationDelay = `${(i - (f.filled - fresh)) * 0.12}s`;
    svg.append(p);
  });
  host.replaceChildren(svg);
  host.title = `Sua colmeia: nível ${f.level}, ${f.total} favo${f.total === 1 ? "" : "s"} (${f.parts}). Cresce com novos agentes, conversas e favoritas.`;
  host.dataset.level = String(f.level);
}
