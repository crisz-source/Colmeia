// Tour pela tela: uma abelha voa até cada parte do app e explica em uma ou
// duas frases. Curto (pula o que não está visível), pulável a qualquer
// momento, com teclado (→ ← Esc) e sem voo para quem pede menos movimento.
import { prefs } from "./prefs";

interface Stop {
  /** Elemento destacado (o primeiro visível da lista). */
  target: string[];
  title: string;
  text: string;
}

const STOPS: Stop[] = [
  { target: ["#prompt"], title: "Aqui você conversa", text: "Escreva o que precisa e dê Enter. Digite / para ver os atalhos e as skills do agente." },
  { target: ["#pill-pick"], title: "Com quem falar", text: "O Claude puro ou um dos seus agentes. Cada agente é uma abelha especialista." },
  { target: [".composer-row .chip"], title: "Pasta, modelo e permissões", text: "Onde a conversa trabalha e quanto ela pode fazer sozinha. Haiku é o mais barato; Opus, o mais caprichado." },
  { target: ["#mine-group"], title: "Sua colmeia", text: "Seus agentes moram aqui. Um clique e você já está conversando com ele." },
  { target: ["#history-group"], title: "Nada se perde", text: "Toda conversa fica guardada. A estrela favorita, o lápis renomeia." },
  { target: ["#map-btn"], title: "A colmeia ao vivo", text: "Veja quem está trabalhando, quem terminou e quem precisa de você." },
  { target: ["#costs-btn"], title: "Quanto custou o mel", text: "Gasto por dia, por agente e por modelo." },
  { target: ["#settings-btn"], title: "Do seu jeito", text: "Temas, notificações, pausa e este tour de novo, se quiser." },
];

const $ = <T extends HTMLElement = HTMLElement>(s: string) => document.querySelector<T>(s)!;
const calm = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Abelha desenhada (asas batem pelo CSS). */
const BEE = `<svg viewBox="0 0 64 64" width="44" height="44" aria-hidden="true">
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

function visible(sel: string[]): HTMLElement | null {
  for (const s of sel) {
    const el = document.querySelector<HTMLElement>(s);
    if (!el) continue;
    const r = el.getBoundingClientRect();
    if (r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== "hidden") return el;
  }
  return null;
}

function place(): void {
  const stop = stops[index];
  const el = visible(stop.target);
  const root = $("#tour");
  const spot = $("#tour-spot");
  const bubble = $("#tour-bubble");
  const bee = $("#tour-bee");
  if (!el) return next(1);
  const r = el.getBoundingClientRect();
  const pad = 6;
  Object.assign(spot.style, { left: `${r.left - pad}px`, top: `${r.top - pad}px`, width: `${r.width + pad * 2}px`, height: `${r.height + pad * 2}px` });
  $("#tour-title").textContent = stop.title;
  $("#tour-text").textContent = stop.text;
  $("#tour-count").textContent = `${index + 1} de ${stops.length}`;
  $<HTMLButtonElement>("#tour-back").disabled = index === 0;
  $("#tour-next").textContent = index === stops.length - 1 ? "Começar a usar" : "Próximo";
  // Balão abaixo do alvo; sem espaço, acima; à direita se o alvo for alto.
  const bw = Math.min(320, window.innerWidth - 24);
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
  place();
}

function end(finished: boolean): void {
  const root = $("#tour");
  root.hidden = true;
  document.removeEventListener("keydown", keys, true);
  window.removeEventListener("resize", place);
  prefs.set("tourDone", "1");
  if (finished && !calm()) burst();
  onEnd();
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

/** Começa o tour. `done` roda ao terminar ou pular. */
export function startTour(done: () => void = () => undefined): void {
  stops = STOPS.filter((s) => visible(s.target));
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
  requestAnimationFrame(place);
}

export function wireTour(): void {
  $("#tour-bee").innerHTML = BEE;
  $("#tour-next").addEventListener("click", () => next(1));
  $("#tour-back").addEventListener("click", () => next(-1));
  $("#tour-skip").addEventListener("click", () => end(false));
}
