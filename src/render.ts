// Partes do desenho do chat que não dependem da conversa: blocos de código
// (cabeçalho com a linguagem, botão Copiar e realce de sintaxe) e o diff
// colorido das edições de arquivo.
import hljs from "highlight.js/lib/common";

type Json = Record<string, any>;

/** Código maior que isto não ganha realce (custa caro e não ajuda a ler). */
const HIGHLIGHT_MAX = 60_000;
/** Sem linguagem declarada, só tenta adivinhar em blocos pequenos. */
const AUTO_MAX = 4_000;

function lang(code: HTMLElement): string {
  const m = /(?:^|\s)language-([\w+#.-]+)/.exec(code.className);
  return m ? m[1].toLowerCase() : "";
}

/** Põe cabeçalho (linguagem + Copiar) em cada `pre > code` de `root`. Com
 * `highlight`, também colore; a resposta ao vivo não colore (é redesenhada a
 * cada pedaço que chega), só a final. */
export function decorateCode(root: HTMLElement, highlight: boolean): void {
  for (const pre of root.querySelectorAll<HTMLPreElement>("pre")) {
    const code = pre.querySelector<HTMLElement>(":scope > code");
    if (!code || pre.parentElement?.classList.contains("code-block")) continue;
    const name = lang(code);
    const wrap = document.createElement("div");
    wrap.className = "code-block";
    const head = document.createElement("div");
    head.className = "code-head";
    const label = document.createElement("span");
    label.className = "code-lang";
    label.textContent = name || "código";
    const copy = document.createElement("button");
    copy.type = "button";
    copy.className = "code-copy";
    copy.dataset.act = "copy-code";
    copy.textContent = "Copiar";
    head.append(label, copy);
    pre.replaceWith(wrap);
    wrap.append(head, pre);
    if (!highlight) continue;
    const text = code.textContent ?? "";
    if (text.length > HIGHLIGHT_MAX) continue;
    try {
      if (name && hljs.getLanguage(name)) {
        code.innerHTML = hljs.highlight(text, { language: name, ignoreIllegals: true }).value;
        code.classList.add("hljs");
      } else if (!name && text.length <= AUTO_MAX) {
        const r = hljs.highlightAuto(text);
        // Palpite fraco colore errado: melhor deixar sem cor.
        if (r.language && r.relevance >= 5) {
          code.innerHTML = r.value;
          code.classList.add("hljs");
          label.textContent = r.language;
        }
      }
    } catch {
      /* sem realce: o texto continua lá */
    }
  }
}

/** Clique em "Copiar" de um bloco (delegado a partir do log da conversa). */
export function copyCodeClick(e: MouseEvent): boolean {
  const b = (e.target as HTMLElement).closest?.<HTMLButtonElement>("[data-act=copy-code]");
  if (!b) return false;
  const code = b.closest(".code-block")?.querySelector("code");
  const text = code?.textContent ?? "";
  void navigator.clipboard.writeText(text).then(
    () => flash(b, "Copiado"),
    () => flash(b, "Não copiou"),
  );
  return true;
}

function flash(b: HTMLButtonElement, text: string): void {
  b.textContent = text;
  window.setTimeout(() => (b.textContent = "Copiar"), 1400);
}

// --- Diff ------------------------------------------------------------------

export type DiffLine = { kind: " " | "-" | "+"; text: string };

/** Acima disto (linhas × linhas) o LCS fica caro: o diff vira "tudo saiu,
 * tudo entrou", que ainda é correto, só menos enxuto. */
const LCS_MAX_CELLS = 400_000;

/** Diff por linha (LCS), com as linhas iguais das pontas aparadas antes. */
export function diffLines(before: string, after: string): DiffLine[] {
  const a = before.split("\n");
  const b = after.split("\n");
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }
  const out: DiffLine[] = a.slice(0, start).map((text) => ({ kind: " ", text }));
  const ma = a.slice(start, endA);
  const mb = b.slice(start, endB);
  if (ma.length * mb.length > LCS_MAX_CELLS) {
    out.push(...ma.map((text) => ({ kind: "-" as const, text })), ...mb.map((text) => ({ kind: "+" as const, text })));
  } else {
    // Tabela de sufixos: lcs[i][j] = LCS de ma[i..] e mb[j..].
    const w = mb.length + 1;
    const lcs = new Uint32Array((ma.length + 1) * w);
    for (let i = ma.length - 1; i >= 0; i--)
      for (let j = mb.length - 1; j >= 0; j--)
        lcs[i * w + j] = ma[i] === mb[j] ? lcs[(i + 1) * w + j + 1] + 1 : Math.max(lcs[(i + 1) * w + j], lcs[i * w + j + 1]);
    let i = 0;
    let j = 0;
    while (i < ma.length || j < mb.length) {
      if (i < ma.length && j < mb.length && ma[i] === mb[j]) {
        out.push({ kind: " ", text: ma[i] });
        i++;
        j++;
      } else if (i < ma.length && (j >= mb.length || lcs[(i + 1) * w + j] >= lcs[i * w + j + 1])) {
        // Empate: a remoção vem antes da adição (− depois +, como no git).
        out.push({ kind: "-", text: ma[i++] });
      } else {
        out.push({ kind: "+", text: mb[j++] });
      }
    }
  }
  out.push(...a.slice(endA).map((text) => ({ kind: " " as const, text })));
  return out;
}

/** Linhas iguais mostradas em volta de cada mudança. */
const CONTEXT = 3;
/** Linhas desenhadas no máximo (o resto vira um aviso). */
const MAX_ROWS = 400;

/** Esconde trechos iguais longos, deixando `CONTEXT` linhas em volta. */
function fold(lines: DiffLine[]): (DiffLine | { kind: "…"; text: string })[] {
  const keep = lines.map(() => false);
  lines.forEach((l, i) => {
    if (l.kind === " ") return;
    for (let k = Math.max(0, i - CONTEXT); k <= Math.min(lines.length - 1, i + CONTEXT); k++) keep[k] = true;
  });
  const out: (DiffLine | { kind: "…"; text: string })[] = [];
  let hidden = 0;
  lines.forEach((l, i) => {
    if (keep[i]) {
      if (hidden) out.push({ kind: "…", text: `${hidden} linha${hidden > 1 ? "s" : ""} igual${hidden > 1 ? "is" : ""}` });
      hidden = 0;
      out.push(l);
    } else hidden++;
  });
  if (hidden) out.push({ kind: "…", text: `${hidden} linha${hidden > 1 ? "s" : ""} igual${hidden > 1 ? "is" : ""}` });
  return out;
}

export function diffBox(lines: DiffLine[]): HTMLElement {
  const box = document.createElement("div");
  box.className = "diff";
  const rows = fold(lines);
  const add = lines.filter((l) => l.kind === "+").length;
  const del = lines.filter((l) => l.kind === "-").length;
  const stat = document.createElement("div");
  stat.className = "diff-stat";
  stat.innerHTML = `<span class="diff-add"></span> <span class="diff-del"></span>`;
  stat.querySelector(".diff-add")!.textContent = `+${add}`;
  stat.querySelector(".diff-del")!.textContent = `−${del}`;
  box.append(stat);
  for (const r of rows.slice(0, MAX_ROWS)) {
    const row = document.createElement("div");
    row.className = r.kind === "+" ? "dl dl-add" : r.kind === "-" ? "dl dl-del" : r.kind === "…" ? "dl dl-fold" : "dl";
    const sign = document.createElement("span");
    sign.className = "dl-sign";
    sign.textContent = r.kind === "…" ? "" : r.kind === " " ? "" : r.kind === "-" ? "−" : "+";
    const text = document.createElement("span");
    text.className = "dl-text";
    text.textContent = r.text || " ";
    row.append(sign, text);
    box.append(row);
  }
  if (rows.length > MAX_ROWS) {
    const more = document.createElement("div");
    more.className = "dl dl-fold";
    more.textContent = `… mais ${rows.length - MAX_ROWS} linhas`;
    box.append(more);
  }
  return box;
}

/** Diff de uma edição de arquivo do Claude (Edit, MultiEdit, Write), ou null
 * se não for uma. `Write` mostra o arquivo novo inteiro como adição. */
export function editDiff(name: string, input: Json): HTMLElement | null {
  const file = typeof input?.file_path === "string" ? input.file_path : null;
  if (!file) return null;
  let parts: { before: string; after: string }[] | null = null;
  if (name === "Edit" && typeof input.old_string === "string" && typeof input.new_string === "string") {
    parts = [{ before: input.old_string, after: input.new_string }];
  } else if (name === "MultiEdit" && Array.isArray(input.edits)) {
    parts = input.edits
      .filter((e: Json) => typeof e?.old_string === "string" && typeof e?.new_string === "string")
      .map((e: Json) => ({ before: e.old_string, after: e.new_string }));
  } else if (name === "Write" && typeof input.content === "string") {
    parts = [{ before: "", after: input.content }];
  }
  if (!parts || !parts.length) return null;
  const wrap = document.createElement("div");
  wrap.className = "diff-wrap";
  const head = document.createElement("div");
  head.className = "diff-file";
  head.textContent = file + (input.replace_all ? "  (todas as ocorrências)" : "");
  wrap.append(head);
  for (const p of parts) {
    const lines = p.before === "" ? p.after.split("\n").map((text) => ({ kind: "+" as const, text })) : diffLines(p.before, p.after);
    wrap.append(diffBox(lines));
  }
  return wrap;
}
