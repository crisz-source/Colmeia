// A janelinha do navegador: mostra ao vivo o Chrome de cada agente com
// `navegador:` no cabeçalho e deixa o usuário assumir, pausar ou parar. As
// imagens e os textos vêm do processo `colmeia navegador` (evento
// "navegador"); os cliques voltam por `navegador_comando`.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { icons } from "./icons";
import { prefs } from "./prefs";

type Modo = "agente" | "pausado" | "usuario";

interface Tela {
  id: string;
  agente: string;
  aberto: boolean;
  quadro?: string;
  url?: string;
  acao?: string;
  ajuda?: string | null;
  modo?: Modo;
}

interface Registro {
  tela: Tela;
  visto: number;
}

/** Sem notícias por este tempo: o processo caiu, a janelinha some. */
const SUMIU_MS = 20_000;
const MARGEM = 12;

export class PainelNavegador {
  private readonly telas = new Map<string, Registro>();
  private readonly root: HTMLElement;
  private ativo: string | null = null;

  constructor(private readonly parent: HTMLElement) {
    this.root = document.createElement("section");
    this.root.id = "navegador";
    this.root.className = "nav-painel";
    this.root.hidden = true;
    this.root.setAttribute("aria-label", "Navegador do agente");
    this.root.innerHTML = `
      <header class="mini-head">
        <span class="mini-title" id="nav-titulo"></span>
        <span class="mini-fill"></span>
        <button type="button" class="mini-btn" id="nav-ampliar" aria-label="Ampliar" title="Ampliar">${icons.popout}</button>
        <button type="button" class="mini-btn" id="nav-recolher" aria-label="Recolher" title="Recolher">${icons.chevronDown}</button>
      </header>
      <div class="mini-tabs" id="nav-abas" role="tablist" aria-label="Navegadores abertos"></div>
      <div class="nav-url" id="nav-url"></div>
      <div class="nav-tela" id="nav-tela" tabindex="-1"><img id="nav-img" draggable="false" alt="Tela do navegador do agente" hidden /></div>
      <p class="nav-estado" id="nav-estado" role="status"></p>
      <div class="nav-acoes">
        <button type="button" class="btn btn-accent" id="nav-assumir"></button>
        <button type="button" class="btn" id="nav-pausar"></button>
        <button type="button" class="btn" id="nav-janela" title="Para escolher arquivos ou janelas de login à parte" hidden>Abrir janela</button>
        <button type="button" class="btn btn-danger" id="nav-parar">Parar</button>
      </div>`;
    parent.append(this.root);
    this.el("#nav-assumir").addEventListener("click", () => this.manda(this.modo() === "usuario" ? "devolver" : "assumir"));
    this.el("#nav-pausar").addEventListener("click", () => this.manda(this.modo() === "pausado" ? "devolver" : "pausar"));
    this.el("#nav-janela").addEventListener("click", () => this.manda("janela"));
    this.el("#nav-ampliar").addEventListener("click", () => this.ampliar(!this.root.classList.contains("grande")));
    this.usar();
    this.el("#nav-parar").addEventListener("click", () => this.manda("parar"));
    this.el("#nav-recolher").addEventListener("click", () => {
      const fechado = this.root.classList.toggle("collapsed");
      const b = this.el("#nav-recolher");
      b.innerHTML = fechado ? icons.chevronUp : icons.chevronDown;
      b.title = fechado ? "Expandir" : "Recolher";
      b.setAttribute("aria-label", b.title);
    });
    this.arrastar();
    this.lugar();
  }

  async ouvir(): Promise<void> {
    await listen<Tela>("navegador", (e) => this.recebe(e.payload));
    setInterval(() => {
      for (const [id, r] of this.telas) if (Date.now() - r.visto > SUMIU_MS) this.tira(id);
    }, 5000);
  }

  private el<T extends HTMLElement = HTMLElement>(css: string): T {
    return this.root.querySelector<T>(css)!;
  }

  private modo(): Modo {
    return (this.ativo && this.telas.get(this.ativo)?.tela.modo) || "agente";
  }

  private manda(comando: string): void {
    if (!this.ativo) return;
    this.el("#nav-estado").textContent = "Um instante…";
    void invoke("navegador_comando", { id: this.ativo, comando }).catch((e) => (this.el("#nav-estado").textContent = String(e)));
  }

  private ampliar(sim: boolean): void {
    this.root.classList.toggle("grande", sim);
    const b = this.el("#nav-ampliar");
    b.title = sim ? "Reduzir" : "Ampliar";
    b.setAttribute("aria-label", b.title);
    b.innerHTML = sim ? icons.dock : icons.popout;
  }

  /** Mouse e teclado do usuário na página, quando ele está no controle. */
  private usar(): void {
    const tela = this.el("#nav-tela");
    const img = this.el<HTMLImageElement>("#nav-img");
    const envia = (entrada: Record<string, unknown>) => {
      if (this.ativo && this.modo() === "usuario") void invoke("navegador_entrada", { id: this.ativo, entrada }).catch((e) => (this.el("#nav-estado").textContent = String(e)));
    };
    // A imagem cabe inteira na área (object-fit: contain): desconta as sobras.
    const ponto = (e: MouseEvent) => {
      const r = img.getBoundingClientRect();
      const k = Math.min(r.width / img.naturalWidth, r.height / img.naturalHeight);
      const w = img.naturalWidth * k;
      const h = img.naturalHeight * k;
      const fx = (e.clientX - r.left - (r.width - w) / 2) / w;
      const fy = (e.clientY - r.top - (r.height - h) / 2) / h;
      return fx >= 0 && fx <= 1 && fy >= 0 && fy <= 1 ? { fx, fy } : null;
    };
    img.addEventListener("click", (e) => {
      tela.focus();
      const p = ponto(e);
      if (p) envia({ t: "clique", ...p, n: e.detail || 1 });
    });
    tela.addEventListener(
      "wheel",
      (e) => {
        if (this.modo() !== "usuario") return;
        e.preventDefault();
        const p = ponto(e);
        if (p) envia({ t: "rola", ...p, dy: e.deltaY });
      },
      { passive: false },
    );
    const ESPECIAIS = new Set(["Backspace", "Tab", "Enter", "Escape", "PageUp", "PageDown", "End", "Home", "ArrowLeft", "ArrowUp", "ArrowRight", "ArrowDown", "Delete", "F2"]);
    tela.addEventListener("keydown", (e) => {
      if (this.modo() !== "usuario" || e.isComposing) return;
      // AltGr (que o Windows manda como Ctrl+Alt) escreve @, €...
      const altGr = e.getModifierState("AltGraph");
      const ctrl = (e.ctrlKey || e.metaKey) && !altGr;
      if (ctrl && e.key.toLowerCase() === "v") return; // vem no "paste"
      if (ESPECIAIS.has(e.key)) envia({ t: "tecla", k: e.key, mods: (ctrl ? 2 : 0) + (e.shiftKey ? 8 : 0) });
      else if (ctrl && /^[a-z0-9]$/i.test(e.key)) envia({ t: "tecla", k: e.key.toLowerCase(), mods: 2 });
      else if (e.key.length === 1 && !ctrl) envia({ t: "texto", s: e.key });
      else return;
      // As teclas são da página, não dos atalhos do Colmeia.
      e.preventDefault();
      e.stopPropagation();
    });
    tela.addEventListener("paste", (e) => {
      const s = e.clipboardData?.getData("text/plain");
      if (s && this.modo() === "usuario") envia({ t: "texto", s });
      e.preventDefault();
      e.stopPropagation();
    });
    // Letras com acento (tecla morta) chegam compostas.
    tela.addEventListener("compositionend", (e) => e.data && envia({ t: "texto", s: e.data }));
  }

  private recebe(t: Tela): void {
    if (!t.aberto) return this.tira(t.id);
    const antes = this.telas.get(t.id)?.tela;
    // Quadro que não veio (página trocando): fica o anterior.
    this.telas.set(t.id, { tela: { ...t, quadro: t.quadro ?? antes?.quadro }, visto: Date.now() });
    if (t.modo === "usuario" && antes?.modo !== "usuario" && this.ativo === t.id) {
      this.ampliar(true);
      this.el("#nav-tela").focus();
    } else if (t.modo !== "usuario" && antes?.modo === "usuario" && this.ativo === t.id) this.ampliar(false);
    if (!antes || (t.ajuda && !antes.ajuda)) {
      this.ativo = t.id;
      if (this.root.classList.contains("collapsed")) this.el("#nav-recolher").click();
    }
    this.root.hidden = false;
    this.pinta();
  }

  private tira(id: string): void {
    if (!this.telas.delete(id)) return;
    if (this.ativo === id) this.ativo = this.telas.keys().next().value ?? null;
    this.root.hidden = this.telas.size === 0;
    this.pinta();
  }

  private pinta(): void {
    const t = this.ativo ? this.telas.get(this.ativo)?.tela : undefined;
    if (!t) return;
    const modo = t.modo ?? "agente";
    this.el("#nav-titulo").textContent = `Navegador · ${t.agente}`;
    this.el("#nav-url").textContent = t.url ?? "";
    this.el("#nav-url").title = t.url ?? "";
    const img = this.el<HTMLImageElement>("#nav-img");
    img.hidden = !t.quadro;
    if (t.quadro) img.src = `data:image/jpeg;base64,${t.quadro}`;
    this.root.dataset.alert = String(Boolean(t.ajuda) && modo !== "usuario");
    this.el("#nav-estado").textContent =
      modo === "usuario"
        ? "Você está no controle: clique e digite aqui. Quando terminar, devolva ao agente."
        : t.ajuda
          ? `Precisa de você: ${t.ajuda}`
          : modo === "pausado"
            ? "Pausado."
            : t.acao || "Aberto.";
    this.el("#nav-assumir").textContent = modo === "usuario" ? "Devolver ao agente" : "Assumir controle";
    const pausar = this.el<HTMLButtonElement>("#nav-pausar");
    pausar.textContent = modo === "pausado" ? "Continuar" : "Pausar";
    pausar.hidden = modo === "usuario";
    this.el("#nav-janela").hidden = modo !== "usuario";
    this.root.dataset.modo = modo;
    this.abas();
  }

  private abas(): void {
    const abas = this.el("#nav-abas");
    abas.hidden = this.telas.size < 2;
    abas.replaceChildren(
      ...[...this.telas.values()].map(({ tela }) => {
        const b = document.createElement("button");
        b.type = "button";
        b.className = `mini-tab${tela.id === this.ativo ? " on" : ""}`;
        b.setAttribute("role", "tab");
        b.setAttribute("aria-selected", String(tela.id === this.ativo));
        b.textContent = tela.ajuda ? `${tela.agente} (precisa de você)` : tela.agente;
        b.addEventListener("click", () => {
          this.ativo = tela.id;
          this.pinta();
        });
        return b;
      }),
    );
  }

  /** Lugar guardado, sempre dentro da janela; o padrão é à direita. */
  private lugar(): void {
    try {
      const { left, top } = JSON.parse(prefs.get("navRect") ?? "");
      const max = (total: number, v: number) => Math.max(MARGEM, Math.min(v, total - 120));
      Object.assign(this.root.style, { left: `${max(this.parent.clientWidth, left)}px`, top: `${max(this.parent.clientHeight, top)}px`, right: "auto" });
    } catch {
      /* padrão do CSS */
    }
  }

  private arrastar(): void {
    const head = this.el(".mini-head");
    head.addEventListener("pointerdown", (e) => {
      if ((e.target as HTMLElement).closest("button")) return;
      e.preventDefault();
      const ox = e.clientX - this.root.offsetLeft;
      const oy = e.clientY - this.root.offsetTop;
      head.setPointerCapture(e.pointerId);
      const move = (ev: PointerEvent) => {
        const left = Math.max(0, Math.min(ev.clientX - ox, this.parent.clientWidth - 120));
        const top = Math.max(0, Math.min(ev.clientY - oy, this.parent.clientHeight - 40));
        Object.assign(this.root.style, { left: `${left}px`, top: `${top}px`, right: "auto" });
      };
      const up = () => {
        head.removeEventListener("pointermove", move);
        head.removeEventListener("pointerup", up);
        prefs.set("navRect", JSON.stringify({ left: this.root.offsetLeft, top: this.root.offsetTop }));
      };
      head.addEventListener("pointermove", move);
      head.addEventListener("pointerup", up);
    });
  }
}
