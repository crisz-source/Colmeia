// Rotinas: agentes que rodam sozinhos em horários fixos. O backend cadastra,
// põe no Agendador do Windows e roda (colmeia.exe rotina <id>, mesmo com o
// app fechado); aqui ficam a seção da barra, o formulário e as execuções.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { formatCost, formatDuration, formatTokens } from "./chat";
import { icons } from "./icons";

export interface Rotina {
  id: string;
  nome: string;
  agente: string;
  pedido: string;
  pasta: string;
  horarios: string[];
  dias: number[];
  modelo: string | null;
  /** O que a rotina usa e outra não pode usar ao mesmo tempo. */
  recursos?: string[];
  ativa: boolean;
  criada_em: number;
}

export interface Execucao {
  rotina: string;
  inicio: number;
  fim: number;
  status: "ok" | "permissao" | "falhou" | "pulada" | "adiada";
  sessao: string | null;
  custo: number;
  tokens: number;
  resumo: string;
  negadas: string[];
  erro: string | null;
  /** Rodada sem novidade: fica no painel, sem aviso. */
  quieta?: boolean;
}

interface Lista {
  rotinas: Rotina[];
  execucoes: Execucao[];
  rodando: string[];
}

export interface RoutinesCtx {
  agents: () => { name: string; description?: string }[];
  cwd: () => string;
  openSession: (session: string) => void;
  say: (msg: string) => void;
  /** Notificação do sistema (só com a janela sem foco). */
  notify: (title: string, body: string, go: () => void) => void;
}

const $ = <T extends HTMLElement = HTMLElement>(s: string) => document.querySelector<T>(s)!;
const DAYS = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];
const STATUS: Record<Execucao["status"] | "rodando", { label: string; cls: string }> = {
  ok: { label: "concluída", cls: "ok" },
  permissao: { label: "parou: faltou permissão", cls: "warn" },
  falhou: { label: "falhou", cls: "bad" },
  pulada: { label: "pulada", cls: "muted" },
  adiada: { label: "adiada: recurso em uso", cls: "warn" },
  rodando: { label: "rodando agora", cls: "run" },
};

let ctx: RoutinesCtx;
let data: Lista = { rotinas: [], execucoes: [], rodando: [] };
/** Rotina aberta no diálogo ("" = nova). */
let editing = "";
let form = { pasta: "", horarios: [] as string[], dias: [] as number[] };
let poll = 0;

/** Próxima execução a partir de `now` (null sem horário ou pausada). */
export function nextRun(r: Pick<Rotina, "horarios" | "dias" | "ativa">, now = new Date()): Date | null {
  if (!r.ativa || r.horarios.length === 0) return null;
  for (let add = 0; add <= 7; add++) {
    const day = new Date(now.getFullYear(), now.getMonth(), now.getDate() + add);
    // getDay: 0 = domingo; aqui 1 = segunda … 7 = domingo.
    const wd = day.getDay() === 0 ? 7 : day.getDay();
    if (r.dias.length && !r.dias.includes(wd)) continue;
    for (const h of [...r.horarios].sort()) {
      const [hh, mm] = h.split(":").map(Number);
      const at = new Date(day.getFullYear(), day.getMonth(), day.getDate(), hh, mm);
      if (at > now) return at;
    }
  }
  return null;
}

/** "hoje 08:00", "amanhã 12:00" ou "sex 17:30". */
export function whenText(d: Date, now = new Date()): string {
  const hm = d.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
  const days = Math.round((new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() - new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()) / 86_400_000);
  if (days === 0) return `hoje ${hm}`;
  if (days === 1) return `amanhã ${hm}`;
  return `${DAYS[d.getDay() === 0 ? 6 : d.getDay() - 1]} ${hm}`;
}

function scheduleText(r: Rotina): string {
  const days = r.dias.length === 0 ? "todo dia" : r.dias.map((d) => DAYS[d - 1]).join(", ");
  return `${days} às ${r.horarios.join(", ")}`;
}

function lastRun(id: string): Execucao | undefined {
  return data.execucoes.find((e) => e.rotina === id);
}

function stateOf(r: Rotina): keyof typeof STATUS | null {
  if (data.rodando.includes(r.id)) return "rodando";
  return lastRun(r.id)?.status ?? null;
}

export async function refreshRoutines(): Promise<void> {
  try {
    data = await invoke<Lista>("routines_list");
  } catch {
    return;
  }
  paintList();
  if (($("#routine") as HTMLDialogElement).open && editing) paintRuns();
  // Rodando: confere de novo até terminar (o aviso de fim também atualiza).
  clearTimeout(poll);
  if (data.rodando.length) poll = window.setTimeout(() => void refreshRoutines(), 3000);
}

function paintList(): void {
  const now = new Date();
  const rows = data.rotinas.map((r) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "nav-item routine-item";
    b.dataset.routine = r.id;
    const st = stateOf(r);
    const next = nextRun(r, now);
    const meta = st === "rodando" ? "rodando" : r.ativa ? (next ? whenText(next, now) : "") : "pausada";
    b.innerHTML = `<span class="ico">${icons.clock}</span><span class="nav-label"></span><span class="routine-meta"></span>`;
    b.querySelector(".nav-label")!.textContent = r.nome;
    b.querySelector(".routine-meta")!.textContent = meta;
    if (st) b.dataset.state = STATUS[st].cls;
    const last = lastRun(r.id);
    b.title = `${r.agente} · ${scheduleText(r)}${last ? `\nÚltima: ${new Date(last.inicio * 1000).toLocaleString("pt-BR")} — ${STATUS[last.status].label}` : ""}`;
    b.addEventListener("click", () => openRoutine(r.id));
    return b;
  });
  $("#routines").replaceChildren(...rows);
  $("#routines").hidden = rows.length === 0;
}

function status(text: string): void {
  $("#rt-status").textContent = text;
}

function paintTimes(): void {
  const chips = form.horarios.map((h) => {
    const c = document.createElement("button");
    c.type = "button";
    c.className = "rt-chip";
    c.title = "Tirar este horário";
    c.textContent = `${h} ×`;
    c.addEventListener("click", () => {
      form.horarios = form.horarios.filter((x) => x !== h);
      paintTimes();
    });
    return c;
  });
  $("#rt-times").replaceChildren(...chips);
}

function paintDays(): void {
  const btns = DAYS.map((d, i) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "seg-btn";
    b.textContent = d;
    b.setAttribute("aria-pressed", String(form.dias.includes(i + 1)));
    b.addEventListener("click", () => {
      form.dias = form.dias.includes(i + 1) ? form.dias.filter((x) => x !== i + 1) : [...form.dias, i + 1].sort();
      paintDays();
    });
    return b;
  });
  $("#rt-days").replaceChildren(...btns);
}

function paintAgents(selected: string): void {
  const sel = $<HTMLSelectElement>("#rt-agent");
  const names = ctx.agents().map((a) => a.name);
  if (selected && !names.includes(selected)) names.unshift(selected);
  sel.replaceChildren(...names.map((n) => new Option(n, n, false, n === selected)));
  if (!names.length) sel.append(new Option("(nenhum agente na sua pasta)", ""));
}

function fill(r: Rotina | null): void {
  editing = r?.id ?? "";
  $("#routine-title").textContent = r ? `Rotina ${r.nome}` : "Nova rotina";
  $<HTMLInputElement>("#rt-name").value = r?.nome ?? "";
  $<HTMLTextAreaElement>("#rt-prompt").value = r?.pedido ?? "";
  $<HTMLSelectElement>("#rt-model").value = r?.modelo ?? "";
  $<HTMLInputElement>("#rt-resources").value = (r?.recursos ?? []).join(", ");
  $<HTMLInputElement>("#rt-active").checked = r?.ativa ?? true;
  form = { pasta: r?.pasta ?? ctx.cwd(), horarios: r ? [...r.horarios] : ["08:00"], dias: r ? [...r.dias] : [] };
  $("#rt-dir").textContent = form.pasta || "(escolha a pasta)";
  paintAgents(r?.agente ?? ctx.agents()[0]?.name ?? "");
  paintTimes();
  paintDays();
  $("#rt-delete").hidden = !r;
  $("#rt-run").hidden = !r;
  $("#rt-history").hidden = !r;
  // "Cancelar agendamento" só aparece quando o agente desta rotina tem alguma
  // rotina ativa (incluindo esta); para tudo daquele agente de uma vez.
  $("#rt-cancel-agent").hidden = !r || !data.rotinas.some((x) => x.agente === r!.agente && x.ativa);
  status("");
  if (r) paintRuns();
}

function runRow(e: Execucao): HTMLLIElement {
  const li = document.createElement("li");
  const st = STATUS[e.status];
  li.className = `rt-run ${st.cls}`;
  const when = new Date(e.inicio * 1000).toLocaleString("pt-BR", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" });
  const facts = [when, st.label];
  if (e.fim > e.inicio) facts.push(formatDuration((e.fim - e.inicio) * 1000));
  if (e.custo || e.tokens) facts.push(`${formatCost(e.custo)} · ${formatTokens(e.tokens)} tokens`);
  const head = document.createElement("div");
  head.className = "rt-run-head";
  head.textContent = facts.join(" · ");
  li.append(head);
  // Rodadas antigas guardaram o começo da resposta com markdown.
  const text = (e.resumo || e.erro || "").replace(/\*\*|__|`|^#+\s*/g, "");
  if (text) {
    const p = document.createElement("div");
    p.className = "rt-run-text";
    p.textContent = text;
    li.append(p);
  }
  if (e.negadas.length) {
    const p = document.createElement("div");
    p.className = "rt-run-denied";
    p.textContent = `Precisou de permissão para: ${e.negadas.join(" · ")}. Para liberar, ajuste as permissões do agente em Editar agentes.`;
    li.append(p);
  }
  if (e.sessao) {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "btn rt-open";
    b.innerHTML = `<span class="ico">${icons.chat}</span>Abrir a conversa`;
    b.addEventListener("click", () => {
      ($("#routine") as HTMLDialogElement).close();
      ctx.openSession(e.sessao!);
    });
    li.append(b);
  }
  return li;
}

function paintRuns(): void {
  const runs = data.execucoes.filter((e) => e.rotina === editing);
  const items: HTMLLIElement[] = [];
  if (data.rodando.includes(editing)) {
    const li = document.createElement("li");
    li.className = "rt-run run";
    li.textContent = "Rodando agora…";
    items.push(li);
  }
  items.push(...runs.slice(0, 30).map(runRow));
  if (!items.length) {
    const li = document.createElement("li");
    li.className = "rt-run muted";
    li.textContent = "Ainda não rodou. Use Rodar agora para testar.";
    items.push(li);
  }
  $("#rt-runs").replaceChildren(...items);
  void invoke<string>("routine_state", { id: editing }).then((s) => {
    $("#rt-state-text").textContent = s.trim() || "Nada ainda: o agente devolve este registro no fim de cada rodada.";
  });
}

export function openRoutine(id = ""): void {
  const r = data.rotinas.find((x) => x.id === id) ?? null;
  fill(r);
  const dlg = $("#routine") as HTMLDialogElement;
  if (!dlg.open) dlg.showModal();
  if (!r) $<HTMLInputElement>("#rt-name").focus();
}

async function save(): Promise<void> {
  const rotina: Rotina = {
    id: editing,
    nome: $<HTMLInputElement>("#rt-name").value,
    agente: $<HTMLSelectElement>("#rt-agent").value,
    pedido: $<HTMLTextAreaElement>("#rt-prompt").value,
    pasta: form.pasta,
    horarios: form.horarios,
    dias: form.dias,
    modelo: $<HTMLSelectElement>("#rt-model").value || null,
    recursos: $<HTMLInputElement>("#rt-resources").value.split(",").map((x) => x.trim()).filter(Boolean),
    ativa: $<HTMLInputElement>("#rt-active").checked,
    criada_em: 0,
  };
  status("Salvando…");
  try {
    const res = await invoke<{ rotina: Rotina; aviso: string | null }>("routine_save", { rotina, previous: editing || null });
    editing = res.rotina.id;
    await refreshRoutines();
    fill(res.rotina);
    const next = nextRun(res.rotina);
    status(res.aviso ? `Salva, mas ${res.aviso}` : res.rotina.ativa ? `Salva. Próxima: ${next ? whenText(next) : "—"}.` : "Salva (pausada: não roda sozinha).");
  } catch (e) {
    status(`Não salvou: ${e}`);
  }
}

/** Ação sem volta em dois cliques: o primeiro troca o texto do botão por
 *  alguns segundos; só o segundo, nesse tempo, confirma. */
function armed(b: HTMLElement, label: string): boolean {
  if (b.dataset.armed === "1") {
    delete b.dataset.armed;
    b.textContent = b.dataset.label ?? b.textContent;
    return true;
  }
  b.dataset.label = b.textContent ?? "";
  b.dataset.armed = "1";
  b.textContent = label;
  window.setTimeout(() => {
    if (b.dataset.armed !== "1") return;
    delete b.dataset.armed;
    b.textContent = b.dataset.label ?? "";
  }, 4000);
  return false;
}

export function wireRoutines(c: RoutinesCtx): void {
  ctx = c;
  $("#routine-new").addEventListener("click", () => openRoutine());
  $("#routine-close").addEventListener("click", () => ($("#routine") as HTMLDialogElement).close());
  $("#rt-save").addEventListener("click", () => void save());
  $("#rt-time-add").addEventListener("click", () => {
    const v = $<HTMLInputElement>("#rt-time").value;
    if (/^\d{2}:\d{2}$/.test(v) && !form.horarios.includes(v)) form.horarios = [...form.horarios, v].sort();
    paintTimes();
  });
  $("#rt-dir-pick").addEventListener("click", async () => {
    const dir = await open({ directory: true, multiple: false, defaultPath: form.pasta || undefined, title: "Pasta onde a rotina trabalha" });
    if (typeof dir === "string") {
      form.pasta = dir;
      $("#rt-dir").textContent = dir;
    }
  });
  $("#rt-run").addEventListener("click", async () => {
    try {
      await invoke("routine_run", { id: editing });
      status("Rodando. O resultado aparece aqui e chega um aviso no fim.");
      window.setTimeout(() => void refreshRoutines(), 800);
    } catch (e) {
      status(`Não rodou: ${e}`);
    }
  });
  $("#rt-delete").addEventListener("click", async () => {
    const r = data.rotinas.find((x) => x.id === editing);
    if (!r || !armed($("#rt-delete"), "Confirmar: apagar")) return;
    try {
      await invoke("routine_delete", { id: r.id });
      ($("#routine") as HTMLDialogElement).close();
      ctx.say(`Rotina "${r.nome}" apagada.`);
      await refreshRoutines();
    } catch (e) {
      status(`Não apagou: ${e}`);
    }
  });
  $("#rt-cancel-agent").addEventListener("click", async () => {
    const r = data.rotinas.find((x) => x.id === editing);
    if (!r) return;
    const quantas = data.rotinas.filter((x) => x.agente === r.agente && x.ativa).length;
    if (!armed($("#rt-cancel-agent"), `Confirmar: parar ${quantas} do agente ${r.agente}`)) return;
    try {
      const n = await invoke<number>("routines_cancel_agent", { agente: r.agente });
      await refreshRoutines();
      openRoutine(editing);
      const msg = n === 0 ? `O agente ${r.agente} não tinha rotina agendada.` : `Agendamento cancelado: ${n} rotina(s) do agente ${r.agente} não rodam mais sozinhas (nada foi apagado; religue em "Rodar nos horários").`;
      status(msg);
      ctx.say(msg);
    } catch (e) {
      status(`Não deu para cancelar: ${e}`);
    }
  });
  $("#rt-state-reset").addEventListener("click", async () => {
    if (!armed($("#rt-state-reset"), "Confirmar: esquecer (pode repetir itens)")) return;
    await invoke("routine_state_reset", { id: editing });
    paintRuns();
  });
  void listen<Execucao>("routine-finished", (e) => {
    const run = e.payload;
    void refreshRoutines();
    const r = data.rotinas.find((x) => x.id === run.rotina);
    const name = r?.nome ?? run.rotina;
    const body = run.status === "ok" ? run.resumo || "Terminou." : STATUS[run.status].label + (run.erro ? `: ${run.erro}` : "");
    if (run.rotina === editing && ($("#routine") as HTMLDialogElement).open) status(`Última rodada: ${STATUS[run.status].label}.`);
    if (run.quieta) return;
    ctx.say(`Rotina ${name}: ${STATUS[run.status].label}.`);
    ctx.notify(`Rotina ${name}`, body.slice(0, 160), () => openRoutine(run.rotina));
  });
  // Uma rotina pode ter rodado com o app fechado: atualiza ao voltar à janela.
  window.addEventListener("focus", () => void refreshRoutines());
  void refreshRoutines();
}
