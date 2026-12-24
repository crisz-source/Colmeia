// Dados sensíveis na mensagem antes do envio: CPF (com dígitos conferidos),
// chaves e tokens de serviços conhecidos, chaves privadas e senhas escritas
// como "senha: ...". Achou algo: o usuário escolhe ocultar, enviar assim ou
// voltar para editar. Nada sai do computador nessa checagem.

export interface Found {
  kind: string;
  /** Trecho encontrado, como está no texto. */
  text: string;
  start: number;
  end: number;
}

function cpfOk(digits: string): boolean {
  if (digits.length !== 11 || /^(\d)\1{10}$/.test(digits)) return false;
  const d = [...digits].map(Number);
  for (const n of [9, 10]) {
    let sum = 0;
    for (let i = 0; i < n; i++) sum += d[i] * (n + 1 - i);
    const check = ((sum * 10) % 11) % 10;
    if (check !== d[n]) return false;
  }
  return true;
}

interface Rule {
  kind: string;
  re: RegExp;
  /** Grupo com o segredo (o resto do casamento fica visível). */
  group?: number;
  ok?: (m: string) => boolean;
}

const RULES: Rule[] = [
  { kind: "chave privada", re: /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)/g },
  { kind: "chave da Anthropic", re: /\bsk-ant-[A-Za-z0-9_-]{20,}/g },
  { kind: "chave de API", re: /\bsk-(?:proj-)?[A-Za-z0-9_-]{20,}/g },
  { kind: "token do GitHub", re: /\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,})/g },
  { kind: "chave da AWS", re: /\b(?:AKIA|ASIA)[A-Z0-9]{16}\b/g },
  { kind: "chave do Google", re: /\bAIza[0-9A-Za-z_-]{35}\b/g },
  { kind: "token do Slack", re: /\bxox[abprs]-[A-Za-z0-9-]{10,}/g },
  { kind: "token JWT", re: /\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}/g },
  {
    kind: "senha",
    re: /\b(?:senha|password|passwd|pwd|secret|segredo|token|api[_-]?key|apikey)\b["']?\s*[:=]\s*["']?([^\s"',;]{4,})/gi,
    group: 1,
  },
  {
    kind: "CPF",
    re: /(?<![\d.-])(\d{3}\.?\d{3}\.?\d{3}-?\d{2})(?![\d.-])/g,
    group: 1,
    ok: (m) => cpfOk(m.replace(/\D/g, "")),
  },
];

/** Trechos sensíveis em `text`, em ordem e sem sobreposição. */
export function findSensitive(text: string): Found[] {
  const out: Found[] = [];
  for (const r of RULES) {
    for (const m of text.matchAll(r.re)) {
      const secret = r.group ? m[r.group] : m[0];
      if (!secret || (r.ok && !r.ok(secret))) continue;
      const start = (m.index ?? 0) + (r.group ? m[0].indexOf(secret) : 0);
      const end = start + secret.length;
      if (out.some((f) => start < f.end && end > f.start)) continue;
      out.push({ kind: r.kind, text: secret, start, end });
    }
  }
  return out.sort((a, b) => a.start - b.start);
}

/** `text` com cada trecho trocado por `[<tipo> oculto]` (ou oculta). */
export function redact(text: string, found: Found[]): string {
  let out = text;
  for (const f of [...found].sort((a, b) => b.start - a.start)) {
    const fem = /^(senha|chave)/.test(f.kind);
    out = out.slice(0, f.start) + `[${f.kind} ${fem ? "oculta" : "oculto"}]` + out.slice(f.end);
  }
  return out;
}

/** Trecho para mostrar sem expor tudo: começo e fim. */
export function mask(s: string): string {
  const one = s.replace(/\s+/g, " ");
  if (one.length <= 8) return one[0] + "•".repeat(Math.max(1, one.length - 1));
  return `${one.slice(0, 4)}${"•".repeat(Math.min(12, one.length - 6))}${one.slice(-2)}`;
}

export type Choice = "hide" | "send" | "edit";

/** Pergunta o que fazer com o que foi achado (diálogo `#sensitive`). */
export function askSensitive(found: Found[]): Promise<Choice> {
  const dlg = document.querySelector<HTMLDialogElement>("#sensitive")!;
  const list = dlg.querySelector<HTMLElement>("#sensitive-list")!;
  list.replaceChildren(
    ...found.map((f) => {
      const li = document.createElement("li");
      const b = document.createElement("b");
      b.textContent = f.kind;
      const code = document.createElement("code");
      code.textContent = mask(f.text);
      li.append(b, " ", code);
      return li;
    }),
  );
  return new Promise((resolve) => {
    const pick = (c: Choice) => () => {
      cleanup();
      dlg.close();
      resolve(c);
    };
    const hide = pick("hide");
    const send = pick("send");
    const edit = pick("edit");
    const cancel = () => {
      cleanup();
      resolve("edit");
    };
    const b = (id: string) => dlg.querySelector<HTMLButtonElement>(id)!;
    const cleanup = () => {
      b("#sensitive-hide").removeEventListener("click", hide);
      b("#sensitive-send").removeEventListener("click", send);
      b("#sensitive-edit").removeEventListener("click", edit);
      dlg.removeEventListener("cancel", cancel);
    };
    b("#sensitive-hide").addEventListener("click", hide);
    b("#sensitive-send").addEventListener("click", send);
    b("#sensitive-edit").addEventListener("click", edit);
    dlg.addEventListener("cancel", cancel);
    dlg.showModal();
    b("#sensitive-hide").focus();
  });
}
