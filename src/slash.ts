// "/" na caixa de mensagem: lista os comandos e skills do Claude Code (a
// lista oficial, da resposta do `initialize`) e completa enquanto se digita.
// "/les" mostra os que começam com "les", inclusive skills de plugin
// ("plugin:lesson").

export interface SlashCommand {
  name: string;
  description: string;
  argumentHint: string;
  builtin: boolean;
}

/** Comandos cujo nome (ou a parte depois de "plugin:") começa com `q`. */
export function matchCommands(list: SlashCommand[], q: string): SlashCommand[] {
  const query = q.toLowerCase();
  return list.filter((c) => {
    const name = c.name.toLowerCase();
    return name.startsWith(query) || name.split(":").some((part) => part.startsWith(query));
  });
}

/** O "/comando" sendo digitado: só no começo da caixa e antes do primeiro espaço. */
export function slashQuery(value: string, caret: number): string | null {
  const m = /^\/(\S*)$/.exec(value.slice(0, caret));
  return m ? m[1] : null;
}

export class SlashMenu {
  private items: SlashCommand[] = [];
  private selected = 0;
  private seq = 0;

  constructor(
    private readonly input: HTMLTextAreaElement,
    private readonly menu: HTMLElement,
    private readonly load: () => Promise<SlashCommand[]>,
    private readonly onApply: () => void,
  ) {
    input.addEventListener("input", () => void this.update());
    input.addEventListener("click", () => void this.update());
    // Fecha ao sair da caixa, mas não se o foco já voltou (o clique num
    // item, ou digitar logo em seguida).
    input.addEventListener("blur", () =>
      window.setTimeout(() => {
        if (document.activeElement !== input) this.close();
      }, 120),
    );
    // mousedown no menu não tira o foco da caixa.
    menu.addEventListener("mousedown", (e) => e.preventDefault());
  }

  get open(): boolean {
    return !this.menu.hidden;
  }

  close(): void {
    this.menu.hidden = true;
    this.input.removeAttribute("aria-activedescendant");
    this.input.setAttribute("aria-expanded", "false");
  }

  /** Teclas com o menu aberto. Devolve true se a tecla foi dele. */
  handleKey(e: KeyboardEvent): boolean {
    if (!this.open) return false;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (this.items.length) {
        const n = this.items.length;
        this.selected = (this.selected + (e.key === "ArrowDown" ? 1 : n - 1)) % n;
        this.paintSelection();
      }
    } else if ((e.key === "Enter" && !e.shiftKey) || e.key === "Tab") {
      const c = this.items[this.selected];
      if (!c) {
        // Nada combina: Enter segue para o envio normal; Tab não faz nada.
        if (e.key === "Enter") return false;
      } else this.apply(c);
    } else if (e.key === "Escape") {
      this.close();
    } else return false;
    e.preventDefault();
    e.stopPropagation();
    return true;
  }

  private async update(): Promise<void> {
    const q = slashQuery(this.input.value, this.input.selectionStart ?? this.input.value.length);
    if (q === null) return this.close();
    const seq = ++this.seq;
    if (!this.open) this.render(null, q);
    let list: SlashCommand[];
    try {
      list = await this.load();
    } catch (e) {
      if (seq === this.seq) this.message(`Não foi possível listar os comandos: ${e}`);
      return;
    }
    // Uma digitação mais nova já respondeu, ou o "/" saiu da caixa.
    const now = slashQuery(this.input.value, this.input.selectionStart ?? this.input.value.length);
    if (seq !== this.seq || now === null) return;
    this.render(matchCommands(list, now), now);
  }

  private message(text: string): void {
    const m = document.createElement("div");
    m.className = "slash-empty";
    m.textContent = text;
    this.menu.replaceChildren(m);
    this.menu.hidden = false;
  }

  private render(items: SlashCommand[] | null, q: string): void {
    this.input.setAttribute("aria-expanded", "true");
    if (items === null) return this.message("Carregando comandos…");
    if (items.length === 0) return this.message(`Nenhum comando começa com /${q}`);
    const keep = this.items[this.selected]?.name;
    this.items = items;
    const at = items.findIndex((c) => c.name === keep);
    this.selected = at >= 0 ? at : 0;
    this.menu.replaceChildren(
      ...items.map((c, i) => {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "slash-item";
        b.id = `slash-${i}`;
        b.setAttribute("role", "option");
        b.dataset.name = c.name;
        b.innerHTML = `<span class="slash-name"></span><span class="slash-hint"></span><span class="slash-tag"></span><span class="slash-desc"></span>`;
        b.querySelector(".slash-name")!.textContent = `/${c.name}`;
        b.querySelector(".slash-hint")!.textContent = c.argumentHint;
        b.querySelector(".slash-tag")!.textContent = c.builtin ? "" : "skill";
        b.querySelector(".slash-desc")!.textContent = c.description.replace(/\s*\((user|project)\)\s*$/, "");
        b.title = c.description;
        b.addEventListener("click", () => this.apply(c));
        b.addEventListener("mousemove", () => {
          if (this.selected !== i) {
            this.selected = i;
            this.paintSelection(false);
          }
        });
        return b;
      }),
    );
    this.menu.hidden = false;
    this.paintSelection();
  }

  private paintSelection(scroll = true): void {
    this.menu.querySelectorAll<HTMLElement>(".slash-item").forEach((b, i) => {
      const on = i === this.selected;
      b.setAttribute("aria-selected", String(on));
      if (on) {
        this.input.setAttribute("aria-activedescendant", b.id);
        if (scroll) b.scrollIntoView({ block: "nearest" });
      }
    });
  }

  /** Troca o "/parcial" por "/nome " e mantém o que vinha depois. */
  private apply(c: SlashCommand): void {
    const v = this.input.value;
    const caret = this.input.selectionStart ?? v.length;
    const rest = v.slice(caret).replace(/^\S*/, "").replace(/^\s*/, "");
    const head = `/${c.name} `;
    this.input.value = head + rest;
    this.input.setSelectionRange(head.length, head.length);
    this.close();
    this.input.focus();
    this.onApply();
  }
}
