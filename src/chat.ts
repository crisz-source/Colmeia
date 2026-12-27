// Chat: a conversa com o Claude Code desenhada como chat (balões do usuário,
// resposta em markdown escrita ao vivo, ferramentas recolhíveis e pedidos de
// permissão em cartões), no lugar do terminal. O backend (chat.rs) roda o
// `claude` em stream-json e repassa cada evento em `chat-event`.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import DOMPurify from "dompurify";
import { marked } from "marked";
import { icons } from "./icons";
import { type ChatImage, fileCard, splitFiles, thumb } from "./images";
import { copyCodeClick, decorateCode, editDiff } from "./render";

export interface ChatInfo {
  id: number;
  agent: string | null;
  name: string;
  cwd: string;
  /** Privada: fora do Histórico e dos custos, sem transcript gravado. */
  private?: boolean;
}

export type ChatState = "starting" | "working" | "needs_you" | "idle" | "exited";

type Json = Record<string, any>;

/** Até esta distância do fim a conversa continua grudada no fim. */
const STICK_PX = 80;
/** A partir desta distância do fim aparece o botão "ir para o fim". */
const JUMP_PX = 240;

interface Events {
  /** Estado de alguma conversa mudou (badges, alerta, título da janela). */
  onChange: () => void;
  /** Conversa passou a pedir permissão (para notificar fora da janela). */
  onNeedsYou: (thread: Thread, what: string) => void;
  /** Uma resposta terminou (para avisar se a conversa não está à vista). */
  onFinished: (thread: Thread, summary: string) => void;
  /** Modelo guardado para o agente (null = Padrão), usado ao reabrir uma
   * conversa do Histórico: vale o agente da conversa, não o da pílula. */
  modelFor?: (agent: string | null) => string | null;
  say: (text: string) => void;
}

/** Modelo e modo de permissão escolhidos; null/"default" são os padrões. */
export interface Choices {
  model: string | null;
  mode: string;
}

/** Conversa parada fora da tela por mais que isto tem o processo fechado;
 * ela volta sozinha (`--resume`) no próximo envio. */
const IDLE_CLOSE_MS = 10 * 60 * 1000;

const usd = (v: number) =>
  new Intl.NumberFormat("pt-BR", { style: "currency", currency: "USD", minimumFractionDigits: 2, maximumFractionDigits: v < 1 ? 3 : 2 })
    .format(v)
    .replace(/ /g, " ");

export function formatTokens(n: number): string {
  if (n < 1000) return `${n}`;
  if (n < 1_000_000) return `${(n / 1000).toLocaleString("pt-BR", { maximumFractionDigits: n < 10_000 ? 1 : 0 })} mil`;
  return `${(n / 1_000_000).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} mi`;
}

export function formatDuration(ms: number): string {
  const s = ms / 1000;
  if (s < 60) return `${s.toLocaleString("pt-BR", { maximumFractionDigits: 1 })} s`;
  const m = Math.floor(s / 60);
  return `${m} min ${String(Math.round(s - m * 60)).padStart(2, "0")} s`;
}

export function formatCost(v: number): string {
  return usd(v);
}

/** Tokens de uma resposta: entrada (com cache) e saída. */
function usageTokens(u: Json | undefined): { input: number; output: number; cacheRead: number; cacheWrite: number } {
  const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : 0);
  return { input: n(u?.input_tokens), output: n(u?.output_tokens), cacheRead: n(u?.cache_read_input_tokens), cacheWrite: n(u?.cache_creation_input_tokens) };
}

// O registro interno das Rotinas (`<estado>…</estado>`, ainda aberto enquanto chega)
// e a marca de rodada quieta são para o Colmeia, não para quem lê a conversa.
const ROUTINE_MARKS = /<estado>[\s\S]*?(<\/estado>|$)|<nada-novo\/>/g;
const md = (text: string): string =>
  DOMPurify.sanitize(marked.parse(text.replace(ROUTINE_MARKS, "").trimEnd(), { async: false, gfm: true }) as string);

/** Markdown já desenhado num elemento, com os blocos de código decorados
 * (`final` = resposta terminada: também colore a sintaxe). */
function paintMd(node: HTMLElement, text: string, final = true): HTMLElement {
  node.innerHTML = md(text);
  decorateCode(node, final);
  return node;
}

/** Linhas `MEMORIA: ...` que o agente usa para propor o que lembrar. */
const MEMORY_LINE = /^[ \t]*\**MEM[OÓ]RIA\**:[ \t]*(.+?)[ \t]*$/gim;

/** Texto sem as linhas de memória, e os fatos propostos nelas. */
export function splitMemory(text: string): { body: string; facts: string[] } {
  const facts: string[] = [];
  const body = text.replace(MEMORY_LINE, (_, f: string) => {
    const fact = f.replace(/^[`*"]+|[`*"]+$/g, "").trim();
    if (fact && !facts.includes(fact)) facts.push(fact);
    return "";
  });
  return { body: body.replace(/\n{3,}/g, "\n\n").trimEnd(), facts };
}

/** Linhas de texto de um subagente mostradas por mensagem. */
const SUB_TEXT_MAX = 600;

function esc(s: string): string {
  const d = document.createElement("div");
  d.textContent = s;
  return d.innerHTML;
}

function basename(p: string): string {
  return p.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || p;
}

function el(tag: string, cls: string, html = ""): HTMLElement {
  const e = document.createElement(tag);
  e.className = cls;
  if (html) e.innerHTML = html;
  return e;
}

/** Nome amigável e resumo de uma chamada de ferramenta. */
export function toolLabel(name: string, input: Json): { verb: string; detail: string } {
  const short = name.startsWith("mcp__") ? name.split("__").slice(2).join("__") || name : name;
  const first = (s: unknown) => (typeof s === "string" ? s.split("\n")[0] : "");
  switch (name) {
    case "Bash":
    case "PowerShell":
      return { verb: "Comando", detail: first(input.command) };
    case "Read":
      return { verb: "Ler", detail: basename(String(input.file_path ?? "")) };
    case "Write":
      return { verb: "Escrever", detail: basename(String(input.file_path ?? "")) };
    case "Edit":
    case "MultiEdit":
    case "NotebookEdit":
      return { verb: "Editar", detail: basename(String(input.file_path ?? input.notebook_path ?? "")) };
    case "Grep":
      return { verb: "Buscar", detail: first(input.pattern) };
    case "Glob":
      return { verb: "Procurar arquivos", detail: first(input.pattern) };
    case "WebFetch":
      return { verb: "Abrir página", detail: first(input.url) };
    case "WebSearch":
      return { verb: "Pesquisar", detail: first(input.query) };
    case "Task":
    case "Agent":
      return { verb: "Subagente", detail: first(input.description) };
    case "TodoWrite":
      return { verb: "Tarefas", detail: `${Array.isArray(input.todos) ? input.todos.length : 0} itens` };
    case "Skill":
      return { verb: "Skill", detail: first(input.skill ?? input.command) };
    default: {
      const s = Object.values(input ?? {}).find((v) => typeof v === "string");
      return { verb: short, detail: first(s) };
    }
  }
}

/** Texto de um tool_result (string ou lista de partes). */
function resultText(content: unknown): string {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) return content.map((p) => (p?.type === "text" ? p.text : p?.type === "image" ? "[imagem]" : "")).join("\n");
  return "";
}

/** Uma conversa: o elemento dela no log e o estado ao vivo. */
export class Thread {
  readonly el = el("div", "thread");
  state: ChatState = "starting";
  session: string | null = null;
  /** Modelo e modo escolhidos para esta conversa. */
  choices: Choices = { model: null, mode: "default" };
  /** Modelo em uso, como o Claude Code informa no `system/init`. */
  activeModel: string | null = null;
  /** Custo dos processos anteriores desta conversa (o `total_cost_usd` do
   * `result` é acumulado por processo e recomeça ao reabrir). */
  private costBase = 0;
  /** `total_cost_usd` do último `result` do processo atual. */
  private costNow = 0;
  tokens = 0;
  /** Encerrada pelo usuário: o fim do processo não vira aviso de erro. */
  closing = false;
  /** Quando ficou parada (para fechar o processo de conversas esquecidas). */
  idleSince = 0;
  /** Primeira mensagem, para avisos e exportação. */
  title = "";
  /** Última mensagem do usuário (o "ensinar ao agente" parte dela). */
  lastUser = "";
  private live: { el: HTMLElement; text: string; frame: number } | null = null;
  private readonly tools = new Map<string, HTMLElement>();
  /** Ferramentas chamadas por subagentes: id → linha dentro do subagente. */
  private readonly subTools = new Map<string, HTMLElement>();
  private readonly cards = new Map<string, HTMLElement>();
  private readonly typing = el("div", "typing", "<span></span><span></span><span></span>");

  constructor(public info: ChatInfo, private readonly mgr: ChatManager) {}

  get name(): string {
    return this.info.name;
  }

  get needing(): number {
    return this.cards.size;
  }

  /** Custo estimado da conversa inteira (todos os processos). */
  get cost(): number {
    return this.costBase + this.costNow;
  }

  /** Tem um `claude` rodando por trás. */
  get alive(): boolean {
    return this.state !== "exited";
  }

  /** Cartões pendentes, na ordem em que chegaram (a doca mostra estes). */
  pendingCards(): HTMLElement[] {
    return [...this.cards.values()];
  }

  setState(s: ChatState): void {
    if (s === "idle" && this.state !== "idle") this.idleSince = Date.now();
    this.state = s;
    this.paintTyping();
    this.mgr.changed(this);
  }

  // --- Desenho -----------------------------------------------------------
  private append(node: HTMLElement): void {
    const log = this.el.parentElement;
    const atBottom = !log || log.scrollHeight - log.scrollTop - log.clientHeight < 120;
    this.el.insertBefore(node, this.typing.isConnected ? this.typing : null);
    if (atBottom && log) log.scrollTop = log.scrollHeight;
  }

  private paintTyping(): void {
    const show = (this.state === "working" || this.state === "starting") && !this.live;
    if (show && !this.typing.isConnected) {
      this.el.append(this.typing);
      this.scrollIfNear();
    } else if (!show) this.typing.remove();
  }

  private scrollIfNear(): void {
    const log = this.el.parentElement;
    if (log && log.scrollHeight - log.scrollTop - log.clientHeight < 160) log.scrollTop = log.scrollHeight;
  }

  userBubble(full: string, images: ChatImage[] = []): void {
    const { text, files } = splitFiles(full);
    if (!this.title) this.title = text.trim().split("\n")[0].slice(0, 90) || files[0]?.name || (images.length ? "Imagem" : "");
    if (full.trim()) this.lastUser = full.trim();
    const b = el("div", "msg-user");
    b.textContent = text;
    if (files.length) {
      const row = el("div", "msg-files");
      row.append(...files.map(fileCard));
      b.prepend(row);
    }
    if (images.length) {
      const row = el("div", "msg-images");
      row.append(...images.map(thumb));
      b.prepend(row);
    }
    this.append(b);
  }

  notice(text: string, kind: "info" | "error" = "info", action?: { label: string; run: () => void }): void {
    const n = el("div", `notice notice-${kind}`);
    n.textContent = text;
    if (action) {
      const b = el("button", "link");
      (b as HTMLButtonElement).type = "button";
      b.textContent = action.label;
      b.addEventListener("click", () => {
        b.remove();
        action.run();
      });
      n.append(" ", b);
    }
    this.append(n);
  }

  private text(raw: string): void {
    const { body: text, facts } = splitMemory(raw);
    if (!text.trim() && !facts.length) return;
    if (this.live) {
      cancelAnimationFrame(this.live.frame);
      if (text.trim()) paintMd(this.live.el, text);
      else this.live.el.remove();
      this.live = null;
      this.paintTyping();
    } else if (text.trim()) {
      this.append(paintMd(el("div", "msg-assistant"), text));
    }
    for (const f of facts) this.memoryCard(f);
  }

  /** "Lembrar isto?": o fato só entra na memória do agente se o usuário aprovar. */
  private memoryCard(fact: string): void {
    const agent = this.info.agent?.split(":").pop();
    if (!agent) return;
    const card = el("div", "memory-card");
    card.innerHTML = `<span class="ico">${icons.brain}</span><div class="memory-text"><b>Lembrar isto nas próximas conversas?</b><span></span></div><div class="memory-acts"><button type="button" class="btn">Agora não</button><button type="button" class="btn primary">Lembrar</button></div>`;
    card.querySelector(".memory-text span")!.textContent = fact;
    const [no, yes] = card.querySelectorAll<HTMLButtonElement>("button");
    const done = (msg: string, ok = true) => {
      card.dataset.done = ok ? "yes" : "no";
      card.querySelector(".memory-acts")!.replaceChildren(Object.assign(el("span", "memory-done"), { textContent: msg }));
    };
    no.addEventListener("click", () => done("Não guardado", false));
    yes.addEventListener("click", async () => {
      yes.disabled = no.disabled = true;
      try {
        const r = await invoke<{ added: boolean }>("memory_add", { agent, fact });
        done(r.added ? `Guardado na memória do ${agent}` : "Já estava na memória");
      } catch (e) {
        yes.disabled = no.disabled = false;
        this.notice(`Não foi possível guardar: ${e}`, "error");
      }
    });
    this.append(card);
  }

  private thinking(text: string): void {
    if (!text.trim()) return;
    const d = el("details", "thinking");
    d.innerHTML = `<summary>Pensamento</summary><div class="thinking-body"></div>`;
    paintMd(d.querySelector<HTMLElement>(".thinking-body")!, text);
    this.append(d);
  }

  private toolUse(block: Json): void {
    if (this.tools.has(block.id)) return;
    const { verb, detail } = toolLabel(block.name, block.input ?? {});
    const d = el("details", "tool-row");
    d.dataset.state = "running";
    d.innerHTML = `<summary><span class="tool-ico"></span><span class="tool-verb"></span><span class="tool-detail"></span></summary>
      <div class="tool-body"><div class="tool-label">Entrada</div><pre class="tool-in"></pre></div>`;
    d.querySelector(".tool-verb")!.textContent = verb;
    d.querySelector(".tool-detail")!.textContent = detail;
    const diff = editDiff(block.name, block.input ?? {});
    if (diff) {
      d.querySelector(".tool-label")!.textContent = "Alteração";
      d.querySelector(".tool-in")!.replaceWith(diff);
    } else d.querySelector(".tool-in")!.textContent = JSON.stringify(block.input ?? {}, null, 2);
    if (block.name === "Agent" || block.name === "Task") {
      d.classList.add("tool-agent");
      d.querySelector("summary")!.append(el("span", "sub-status"), el("span", "sub-count"));
      const prompt = typeof block.input?.prompt === "string" ? block.input.prompt : "";
      if (prompt) {
        // A tarefa passada ao subagente lê melhor como texto que como JSON.
        d.querySelector(".tool-label")!.textContent = "Tarefa";
        const pre = d.querySelector(".tool-in");
        if (pre) pre.textContent = prompt.length > 4000 ? `${prompt.slice(0, 4000)}\n[…]` : prompt;
      }
    }
    this.tools.set(block.id, d);
    this.append(d);
  }

  // --- Subagentes ------------------------------------------------------------
  /** Área dentro da linha do subagente onde aparece o que ele faz. */
  private subLog(parent: string): HTMLElement | null {
    const row = this.tools.get(parent);
    if (!row) return null;
    let log = row.querySelector<HTMLElement>(".sub-log");
    if (!log) {
      const body = row.querySelector(".tool-body")!;
      body.append(el("div", "tool-label", "O que o subagente fez"));
      log = el("div", "sub-log");
      body.append(log);
    }
    return log;
  }

  private subCount(parent: string): void {
    const row = this.tools.get(parent);
    const n = row?.querySelectorAll(".sub-tool").length ?? 0;
    const badge = row?.querySelector(".sub-count");
    if (badge) badge.textContent = n ? `${n} ${n === 1 ? "ferramenta" : "ferramentas"}` : "";
  }

  /** Mensagem de um subagente (`parent_tool_use_id` = a chamada Agent/Task). */
  private subMessage(parent: string, ev: Json): void {
    const log = this.subLog(parent);
    if (!log) return;
    const content = ev.message?.content;
    if (ev.type === "user") {
      // A primeira mensagem "user" é a tarefa (já mostrada acima); depois vêm
      // os resultados das ferramentas do subagente.
      for (const part of Array.isArray(content) ? content : []) {
        if (part.type !== "tool_result") continue;
        const line = this.subTools.get(part.tool_use_id);
        if (line) {
          line.dataset.state = part.is_error ? "error" : "done";
          if (part.is_error) line.title = resultText(part.content).slice(0, 500);
        }
      }
      return;
    }
    for (const block of Array.isArray(content) ? content : []) {
      if (block.type === "text" && String(block.text ?? "").trim()) {
        const t = String(block.text).trim();
        const p = el("div", "sub-text");
        p.textContent = t.length > SUB_TEXT_MAX ? `${t.slice(0, SUB_TEXT_MAX)}…` : t;
        log.append(p);
      } else if ((block.type === "tool_use" || block.type === "server_tool_use") && !this.subTools.has(block.id)) {
        const { verb, detail } = toolLabel(block.name, block.input ?? {});
        const line = el("div", "sub-tool");
        line.dataset.state = "running";
        line.innerHTML = `<span class="tool-ico"></span><span class="tool-verb"></span><span class="tool-detail"></span>`;
        line.querySelector(".tool-verb")!.textContent = verb;
        line.querySelector(".tool-detail")!.textContent = detail;
        this.subTools.set(block.id, line);
        log.append(line);
        this.subCount(parent);
      }
    }
    this.scrollIfNear();
  }

  /** Andamento do subagente (`system/task_*`): frase curta ao lado do nome. */
  private subTask(ev: Json): void {
    const row = this.tools.get(ev.tool_use_id);
    const status = row?.querySelector<HTMLElement>(".sub-status");
    if (!row || !status) return;
    const done = ev.subtype === "task_notification" || (ev.subtype === "task_updated" && ev.patch?.status && ev.patch.status !== "running");
    if (done) status.textContent = "";
    else if (typeof ev.description === "string" && ev.subtype === "task_progress") status.textContent = ev.description;
  }

  private toolResult(part: Json): void {
    const row = this.tools.get(part.tool_use_id);
    if (!row) return;
    row.dataset.state = part.is_error ? "error" : "done";
    const status = row.querySelector(".sub-status");
    if (status) status.textContent = "";
    const out = resultText(part.content).trim();
    if (out && !row.querySelector(".tool-out")) {
      const body = row.querySelector(".tool-body")!;
      body.append(el("div", "tool-label", part.is_error ? "Erro" : "Saída"));
      const pre = el("pre", "tool-out");
      pre.textContent = out.length > 8000 ? `${out.slice(0, 8000)}\n[… cortado]` : out;
      body.append(pre);
    }
  }

  /** Mensagem `assistant` (ao vivo ou do transcript). */
  assistant(message: Json): void {
    for (const block of message?.content ?? []) {
      if (block.type === "text") this.text(block.text ?? "");
      else if (block.type === "thinking") this.thinking(block.thinking ?? "");
      else if (block.type === "tool_use" || block.type === "server_tool_use") this.toolUse(block);
    }
  }

  /** Mensagem `user`: texto do usuário (transcript) ou resultados de ferramentas. */
  user(message: Json, fromTranscript: boolean): void {
    const c = message?.content;
    if (typeof c === "string") {
      if (fromTranscript && !c.trimStart().startsWith("<")) this.userBubble(c);
      return;
    }
    // Mensagem com imagem: texto e imagens num balão só.
    const parts: Json[] = Array.isArray(c) ? c : [];
    const images = fromTranscript ? parts.filter((p) => p.type === "image" && p.source?.type === "base64").map((p) => p.source as ChatImage) : [];
    if (images.length) {
      const texts = parts.filter((p) => p.type === "text" && !String(p.text).trimStart().startsWith("<")).map((p) => p.text);
      this.userBubble(texts.join("\n"), images);
    }
    for (const part of parts) {
      if (part.type === "tool_result") this.toolResult(part);
      else if (part.type === "text" && fromTranscript && !images.length && !String(part.text).trimStart().startsWith("<")) this.userBubble(part.text);
    }
  }

  private stream(e: Json): void {
    if (e.type === "content_block_start" && e.content_block?.type === "text") {
      const node = el("div", "msg-assistant live");
      this.live = { el: node, text: "", frame: 0 };
      this.append(node);
      this.paintTyping();
    } else if (e.type === "content_block_delta" && e.delta?.type === "text_delta" && this.live) {
      const live = this.live;
      live.text += e.delta.text ?? "";
      cancelAnimationFrame(live.frame);
      live.frame = requestAnimationFrame(() => {
        paintMd(live.el, splitMemory(live.text).body, false);
        this.scrollIfNear();
      });
    }
  }

  // --- Permissões --------------------------------------------------------
  private permission(rid: string, req: Json): void {
    const name: string = req.tool_name;
    const input: Json = req.input ?? {};
    const card = el("div", "perm");
    card.dataset.request = rid;
    const decide = async (allow: boolean, updatedInput: Json = input, always = false) => {
      // A decisão vai para a tela antes do envio: o Claude pode seguir e
      // terminar antes de `chat_permission` voltar.
      this.resolveCard(rid, allow ? (always ? "Permitido sempre nesta sessão" : "Permitido") : "Negado", label);
      if (this.cards.size === 0) this.setState("working");
      try {
        await invoke("chat_permission", {
          id: this.info.id,
          requestId: rid,
          allow,
          input: updatedInput,
          updatedPermissions: always ? (req.permission_suggestions ?? null) : null,
          message: allow ? null : "O usuário negou esta ação.",
        });
      } catch (e) {
        this.notice(`Resposta não enviada: ${e}`, "error");
      }
    };
    const { verb, detail } = toolLabel(name, input);
    const label = `${verb}${detail ? `: ${detail}` : ""}`;

    if (name === "AskUserQuestion" && Array.isArray(input.questions)) {
      card.classList.add("perm-ask");
      const answers: Record<string, string> = {};
      for (const q of input.questions) {
        const box = el("div", "ask-q");
        box.innerHTML = `<div class="ask-title"></div><div class="ask-opts"></div>`;
        box.querySelector(".ask-title")!.textContent = q.question;
        const chosen = new Set<string>();
        const opts = box.querySelector(".ask-opts")!;
        for (const o of q.options ?? []) {
          const b = el("button", "ask-opt") as HTMLButtonElement;
          b.type = "button";
          b.innerHTML = `<span class="ask-label"></span><span class="ask-desc"></span>`;
          b.querySelector(".ask-label")!.textContent = o.label;
          b.querySelector(".ask-desc")!.textContent = o.description ?? "";
          b.addEventListener("click", () => {
            if (!q.multiSelect) {
              chosen.clear();
              opts.querySelectorAll(".ask-opt").forEach((x) => x.setAttribute("aria-pressed", "false"));
            }
            if (chosen.has(o.label)) chosen.delete(o.label);
            else chosen.add(o.label);
            b.setAttribute("aria-pressed", String(chosen.has(o.label)));
            answers[q.question] = [...chosen].join(", ");
          });
          opts.append(b);
        }
        const other = el("input", "ask-other") as HTMLInputElement;
        other.placeholder = "Outra resposta…";
        other.addEventListener("input", () => {
          if (other.value.trim()) answers[q.question] = other.value.trim();
          else answers[q.question] = [...chosen].join(", ");
        });
        box.append(other);
        card.append(box);
      }
      const actions = el("div", "perm-actions");
      actions.append(
        this.button("Pular", "btn", () => void decide(false)),
        this.button("Responder", "btn btn-accent", () => void decide(true, { ...input, answers })),
      );
      card.append(actions);
    } else {
      const title = el("div", "perm-title");
      title.innerHTML = name === "ExitPlanMode" ? "Aprovar o plano?" : `Permitir <b></b>?`;
      if (name !== "ExitPlanMode") title.querySelector("b")!.textContent = label;
      card.append(title);
      if (req.description && name !== "ExitPlanMode") card.append(el("div", "perm-desc", esc(String(req.description))));
      if (name === "ExitPlanMode" && typeof input.plan === "string") {
        card.append(paintMd(el("div", "perm-plan msg-assistant"), input.plan));
      } else {
        const diff = editDiff(name, input);
        if (diff) card.append(diff);
        else {
          const pre = el("pre", "perm-pre");
          pre.textContent = permissionPreview(name, input);
          card.append(pre);
        }
      }
      const actions = el("div", "perm-actions");
      actions.append(this.button("Negar", "btn", () => void decide(false)));
      if (Array.isArray(req.permission_suggestions) && req.permission_suggestions.length) {
        actions.append(this.button("Permitir sempre nesta sessão", "btn", () => void decide(true, input, true)));
      }
      actions.append(this.button(name === "ExitPlanMode" ? "Aprovar" : "Permitir", "btn btn-accent", () => void decide(true)));
      card.append(actions);
    }
    this.cards.set(rid, card);
    this.setState("needs_you");
    this.mgr.paintDock();
    this.mgr.needsYou(this, label);
  }

  private button(label: string, cls: string, run: () => void): HTMLButtonElement {
    const b = el("button", cls) as HTMLButtonElement;
    b.type = "button";
    b.textContent = label;
    b.addEventListener("click", run);
    return b;
  }

  /** Tira o cartão da doca e deixa na conversa a linha com a decisão. */
  private resolveCard(rid: string, verdict: string, label: string): void {
    const card = this.cards.get(rid);
    this.cards.delete(rid);
    if (!card) return;
    card.remove();
    const line = el("div", `perm-done ${verdict === "Negado" ? "denied" : ""}`);
    line.textContent = `${verdict}: ${label}`;
    this.append(line);
    this.mgr.paintDock();
  }

  // --- Eventos do backend --------------------------------------------------
  event(ev: Json): void {
    switch (ev.type) {
      case "system":
        if (ev.subtype === "init" && ev.session_id) {
          this.session = ev.session_id;
          // O init de cada resposta diz o modelo e o modo em uso (aprovar o
          // plano, por exemplo, tira do modo plano).
          if (typeof ev.model === "string") this.activeModel = ev.model;
          if (typeof ev.permissionMode === "string") this.choices = { ...this.choices, mode: ev.permissionMode };
          if (this.state === "starting") this.setState("working");
          else this.mgr.changed(this);
        } else if (typeof ev.subtype === "string" && ev.subtype.startsWith("task_") && ev.tool_use_id) {
          this.subTask(ev);
        }
        break;
      case "stream_event":
        this.stream(ev.event ?? {});
        break;
      case "assistant":
        if (ev.parent_tool_use_id) this.subMessage(ev.parent_tool_use_id, ev);
        else this.assistant(ev.message);
        if (this.state !== "needs_you") this.setState("working");
        break;
      case "user":
        if (ev.parent_tool_use_id) this.subMessage(ev.parent_tool_use_id, ev);
        else this.user(ev.message, false);
        break;
      case "control_request":
        if (ev.request?.subtype === "can_use_tool") this.permission(ev.request_id, ev.request);
        break;
      case "control_cancel_request": {
        // O próprio Claude Code desistiu do pedido: some da doca e, sem outro
        // pendente, deixa de "precisar de você".
        const card = this.cards.get(ev.request_id);
        if (card) {
          this.cards.delete(ev.request_id);
          card.remove();
          this.mgr.paintDock();
          if (this.cards.size === 0 && this.state === "needs_you") this.setState("working");
        }
        break;
      }
      case "result": {
        if (this.live) this.text(this.live.text);
        for (const rid of [...this.cards.keys()]) this.resolveCard(rid, "Cancelado", "pedido de permissão");
        if (ev.subtype && ev.subtype !== "success") {
          this.notice(ev.subtype === "error_during_execution" ? "Interrompido." : `Erro: ${(ev.errors ?? []).join("; ") || ev.subtype}`, "error");
        } else if (ev.is_error && ev.result) {
          this.notice(String(ev.result), "error");
        }
        const summary = this.turnMeta(ev);
        this.setState("idle");
        this.mgr.finished(this, summary);
        break;
      }
    }
  }

  /** Linha discreta depois da resposta: duração, tokens e custo estimado.
   * Devolve o resumo (vai no aviso de resposta terminada). */
  private turnMeta(ev: Json): string {
    const u = usageTokens(ev.usage);
    const tokens = u.input + u.cacheRead + u.cacheWrite + u.output;
    this.tokens += tokens;
    let turnCost: number | null = null;
    if (typeof ev.total_cost_usd === "number") {
      turnCost = Math.max(0, ev.total_cost_usd - this.costNow);
      this.costNow = ev.total_cost_usd;
    }
    const parts: string[] = [];
    if (typeof ev.duration_ms === "number") parts.push(formatDuration(ev.duration_ms));
    if (tokens) parts.push(`${formatTokens(tokens)} tokens`);
    if (turnCost !== null) parts.push(formatCost(turnCost));
    if (!parts.length) return "";
    const line = el("div", "turn-meta");
    line.textContent = parts.join(" · ");
    line.title = [
      `Entrada: ${u.input.toLocaleString("pt-BR")} · cache lido: ${u.cacheRead.toLocaleString("pt-BR")} · cache criado: ${u.cacheWrite.toLocaleString("pt-BR")} · saída: ${u.output.toLocaleString("pt-BR")}`,
      "Custo estimado pelo preço da API. Na assinatura Pro/Max ele não é cobrado à parte.",
    ].join("\n");
    this.append(line);
    this.mgr.changed(this);
    return parts.join(" · ");
  }

  exited(code: number | null, stderr: string): void {
    if (this.live) this.text(this.live.text);
    for (const c of this.cards.values()) c.remove();
    this.cards.clear();
    this.mgr.paintDock();
    // O próximo processo recomeça a conta do custo.
    this.costBase += this.costNow;
    this.costNow = 0;
    const asked = this.closing;
    this.closing = false;
    this.setState("exited");
    // Encerrada pelo usuário (ou por estar parada): sem aviso; o próximo
    // envio reabre com --resume.
    if (asked) return;
    const why = code && code !== 0 ? ` (código ${code})${stderr.trim() ? `: ${stderr.trim().split("\n").slice(-3).join(" ")}` : ""}` : "";
    this.notice(`Conversa encerrada${why}.`, code && code !== 0 ? "error" : "info", this.session ? { label: "Continuar", run: () => void this.mgr.revive(this) } : undefined);
  }
}

function permissionPreview(name: string, input: Json): string {
  const cut = (s: string, n = 1500) => (s.length > n ? `${s.slice(0, n)}\n[…]` : s);
  if ((name === "Bash" || name === "PowerShell") && typeof input.command === "string") return cut(input.command);
  return cut(JSON.stringify(input, null, 2));
}

/** Todas as conversas abertas e qual está na tela. */
export class ChatManager {
  private readonly threads = new Map<number, Thread>();
  /** Eventos de uma conversa que ainda não foi registrada aqui: o backend
   * pode responder antes de `chat_start`/`chat_resume` voltarem. */
  private readonly early = new Map<number, ({ kind: "ev"; ev: Json } | { kind: "exit"; code: number | null; stderr: string })[]>();
  active: Thread | null = null;
  /** Grudado no fim: o que crescer (resposta chegando, imagem carregando, a
   * área do chat aparecendo) rola junto. Solta quando o usuário rola para cima. */
  private stick = true;
  /** Altura da conversa na última medida (para saber se chegou coisa nova). */
  private lastHeight = 0;
  private readonly sizes = new ResizeObserver(() => this.resized());

  constructor(
    private readonly log: HTMLElement,
    private readonly dock: HTMLElement,
    private readonly events: Events,
    /** Botão "ir para o fim" (aparece com a conversa rolada para cima). */
    private readonly jump: HTMLElement | null = null,
  ) {
    log.addEventListener(
      "scroll",
      () => {
        this.stick = this.distance() < STICK_PX;
        if (this.stick) this.jump?.classList.remove("has-new");
        this.paintJump();
      },
      { passive: true },
    );
    // A área do chat nasce escondida (display: none) e só aparece depois de a
    // conversa ser desenhada: medir aqui é o que leva ao fim ao abrir.
    this.sizes.observe(log);
    jump?.addEventListener("click", () => this.toBottom(true));
    // Link da resposta abre no navegador do sistema, nunca dentro do app.
    log.addEventListener("click", (e) => {
      if (copyCodeClick(e)) return;
      const a = (e.target as HTMLElement).closest?.("a[href]") as HTMLAnchorElement | null;
      if (!a) return;
      e.preventDefault();
      if (/^https?:\/\//.test(a.href)) void invoke("open_url", { url: a.href }).catch((err) => events.say(String(err)));
    });
  }

  async listen(): Promise<void> {
    window.setInterval(() => void this.sweep(), 60_000);
    await listen<{ id: number; ev: Json }>("chat-event", (e) => {
      const t = this.threads.get(e.payload.id);
      if (t) t.event(e.payload.ev);
      else this.hold(e.payload.id, { kind: "ev", ev: e.payload.ev });
    });
    await listen<{ id: number; code: number | null; stderr: string }>("chat-exit", (e) => {
      const t = this.threads.get(e.payload.id);
      if (!t) return this.hold(e.payload.id, { kind: "exit", code: e.payload.code, stderr: e.payload.stderr });
      this.threads.delete(e.payload.id);
      t.exited(e.payload.code, e.payload.stderr);
    });
  }

  private hold(id: number, item: { kind: "ev"; ev: Json } | { kind: "exit"; code: number | null; stderr: string }): void {
    const list = this.early.get(id) ?? [];
    if (list.length < 500) list.push(item);
    this.early.set(id, list);
  }

  /** Liga a conversa ao id do backend e aplica o que chegou antes. */
  private register(id: number, t: Thread): void {
    this.threads.set(id, t);
    const held = this.early.get(id) ?? [];
    this.early.delete(id);
    for (const item of held) {
      if (item.kind === "ev") t.event(item.ev);
      else {
        this.threads.delete(id);
        t.exited(item.code, item.stderr);
      }
    }
  }

  say(text: string): void {
    this.events.say(text);
  }

  changed(_t: Thread): void {
    this.events.onChange();
  }

  needsYou(t: Thread, what: string): void {
    this.events.onNeedsYou(t, what);
  }

  finished(t: Thread, summary: string): void {
    this.events.onFinished(t, summary);
  }

  all(): Thread[] {
    const seen = new Set<Thread>(this.threads.values());
    if (this.active) seen.add(this.active);
    return [...seen];
  }

  bySession(session: string): Thread | undefined {
    return this.all().find((t) => t.session === session);
  }

  activate(t: Thread | null): void {
    const before = this.active;
    this.active = t;
    for (const child of [...this.log.children]) if (child !== t?.el) child.remove();
    if (t && !t.el.isConnected) this.log.append(t.el);
    if (before && before !== t) this.sizes.unobserve(before.el);
    if (t) {
      this.sizes.observe(t.el);
      // Conversa aberta (nova, do Histórico ou de outra aba) começa no fim.
      this.lastHeight = 0;
      this.toBottom();
    } else this.paintJump();
    this.paintDock();
    this.events.onChange();
  }

  /** Distância do fim da conversa, em px. */
  private distance(): number {
    return this.log.scrollHeight - this.log.scrollTop - this.log.clientHeight;
  }

  /** Vai ao fim e volta a grudar. `smooth` só no clique do botão. */
  toBottom(smooth = false): void {
    this.stick = true;
    const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    this.log.scrollTo({ top: this.log.scrollHeight, behavior: smooth && !reduce ? "smooth" : "auto" });
    this.jump?.classList.remove("has-new");
    this.paintJump();
  }

  private resized(): void {
    const h = this.active?.el.scrollHeight ?? 0;
    const grew = h > this.lastHeight;
    this.lastHeight = h;
    if (this.stick) return this.toBottom();
    if (grew) this.jump?.classList.add("has-new");
    this.paintJump();
  }

  private paintJump(): void {
    if (!this.jump) return;
    // Área escondida (clientHeight 0) ou perto do fim: sem botão.
    this.jump.hidden = !this.active || this.log.clientHeight === 0 || this.distance() < JUMP_PX;
  }

  /** Pedidos de permissão da conversa da tela, presos acima da caixa de
   * mensagem: sempre à vista, por mais que a conversa role. */
  paintDock(): void {
    const cards = this.active?.pendingCards() ?? [];
    this.dock.replaceChildren(...cards);
    this.dock.hidden = cards.length === 0;
  }

  /** Conversa nova com a primeira mensagem. */
  async start(agent: string | null, cwd: string, text: string, images: ChatImage[] = [], choices: Choices = { model: null, mode: "default" }, priv = false): Promise<Thread> {
    const info = await invoke<ChatInfo>("chat_start", { agent, cwd, prompt: text, images, model: choices.model, permissionMode: choices.mode, private: priv });
    const t = new Thread(info, this);
    t.choices = { ...choices };
    // Balão e estado antes dos eventos guardados: a resposta vem depois.
    this.activate(t);
    t.userBubble(text, images);
    t.setState("starting");
    this.register(info.id, t);
    return t;
  }

  /** Mensagem na conversa da tela; se ela tinha terminado, retoma antes. */
  async send(text: string, images: ChatImage[] = []): Promise<void> {
    const t = this.active;
    if (!t) return;
    if (t.state === "exited") {
      // Sem transcript gravado não há o que retomar.
      if (t.info.private) throw new Error("a conversa privada terminou e não fica guardada; comece outra em Novo chat");
      await this.revive(t);
    }
    // Antes do envio: a resposta (até um pedido de permissão) pode chegar
    // antes de `chat_send` voltar, e o estado dela vale mais.
    const prev = t.state;
    t.userBubble(text, images);
    if (prev !== "needs_you") t.setState("working");
    try {
      await invoke("chat_send", { id: t.info.id, text, images });
    } catch (e) {
      t.notice(`Mensagem não enviada: ${e}`, "error");
      if (t.state === "working") t.setState(prev);
      throw e;
    }
  }

  async stop(): Promise<void> {
    const t = this.active;
    if (t && t.state !== "exited") await invoke("chat_interrupt", { id: t.info.id });
  }

  /** Reabre uma conversa do Histórico como chat, com as mensagens antigas.
   * Só lê o transcript: o `claude --resume` abre no primeiro envio. */
  async open(session: string, choices?: Choices): Promise<Thread> {
    const open = this.bySession(session);
    if (open) {
      // Já aberta antes: o modelo guardado no agente pode ter mudado desde
      // então. Vale o atual (com processo aberto, troca na hora).
      const model = this.events.modelFor?.(open.info.agent);
      if (model !== undefined && model !== open.choices.model) await this.setChoices(open, { model }).catch(() => undefined);
      this.activate(open);
      return open;
    }
    const r = await invoke<{ agent: string | null; name: string; cwd: string; messages: Json[] }>("chat_transcript", { session });
    // id 0: ainda sem processo no backend.
    const t = new Thread({ id: 0, agent: r.agent, name: r.name, cwd: r.cwd }, this);
    t.session = session;
    if (choices) t.choices = { ...choices };
    if (this.events.modelFor) t.choices = { ...t.choices, model: this.events.modelFor(r.agent) };
    for (const m of r.messages) {
      if (m.type === "assistant") t.assistant(m.message);
      else t.user(m.message, true);
    }
    if (r.messages.length === 0) t.notice("Sem mensagens anteriores para mostrar.");
    t.state = "exited";
    this.activate(t);
    return t;
  }

  /** Conversa sem processo (encerrada ou só lida): abre de novo com
   * `--resume`, no modelo e modo dela. */
  async revive(t: Thread): Promise<void> {
    if (!t.session) throw new Error("conversa sem sessão para retomar");
    const info = await invoke<ChatInfo>("chat_resume", { session: t.session, model: t.choices.model, permissionMode: t.choices.mode });
    t.info = info;
    t.setState("idle");
    this.register(info.id, t);
  }

  /** Fecha o processo da conversa (ela continua no Histórico e na tela; o
   * próximo envio reabre). Espera o processo sair. */
  async close(t: Thread): Promise<void> {
    if (!t.alive || !this.threads.has(t.info.id)) return;
    t.closing = true;
    await invoke("chat_close", { id: t.info.id });
  }

  /** Tira a conversa da tela e da memória (foi para o terminal). */
  async drop(t: Thread): Promise<void> {
    await this.close(t);
    // O `chat-exit` do processo tira a conversa da lista.
    if (this.active === t) this.activate(null);
  }

  /** Troca modelo e/ou modo. Com processo aberto vale já; sem, vale ao
   * reabrir. */
  async setChoices(t: Thread, next: Partial<Choices>): Promise<void> {
    if (t.alive && this.threads.has(t.info.id)) {
      await invoke("chat_set", {
        id: t.info.id,
        // "" volta ao modelo padrão; undefined não mexe.
        model: "model" in next ? (next.model ?? "") : null,
        permissionMode: next.mode ?? null,
      });
    }
    t.choices = { ...t.choices, ...next };
    this.events.onChange();
  }

  /** Fecha o processo de conversas paradas há muito tempo fora da tela. */
  private async sweep(): Promise<void> {
    const now = Date.now();
    for (const t of [...this.threads.values()]) {
      // A privada não reabre depois: fica aberta enquanto o app estiver.
      if (t !== this.active && !t.info.private && t.state === "idle" && now - t.idleSince > IDLE_CLOSE_MS) await this.close(t).catch(() => undefined);
    }
  }
}

