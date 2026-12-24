// "Ensinar ao agente": a correção do usuário vira uma regra na seção
// "## Regras aprendidas" do arquivo do agente. O backend propõe a regra e o
// arquivo novo; aqui o usuário vê o diff e só grava se aprovar.
import { invoke } from "@tauri-apps/api/core";
import { diffBox, diffLines } from "./render";

const $ = <T extends HTMLElement = HTMLElement>(s: string) => document.querySelector<T>(s)!;

interface Preview {
  file: string;
  old: string;
  new: string;
  rule: string;
}

let agent = "";
let preview: Preview | null = null;
let onSaved: (msg: string) => void = () => {};

function status(text: string): void {
  $("#teach-status").textContent = text;
}

function paint(p: Preview): void {
  preview = p;
  $<HTMLInputElement>("#teach-rule").value = p.rule;
  $("#teach-file").textContent = p.file;
  // Só a vizinhança da mudança: o arquivo inteiro cansa.
  const lines = diffLines(p.old, p.new);
  const first = lines.findIndex((l) => l.kind !== " ");
  const last = lines.length - 1 - [...lines].reverse().findIndex((l) => l.kind !== " ");
  const shown = first < 0 ? lines : lines.slice(Math.max(0, first - 3), last + 4);
  $("#teach-diff").replaceChildren(diffBox(shown));
  $("#teach-result").hidden = false;
}

async function make(rule: string | null): Promise<void> {
  const correction = $<HTMLTextAreaElement>("#teach-text").value.trim();
  if (!correction && !rule) {
    status("Escreva a correção primeiro.");
    return;
  }
  const buttons = ["#teach-make", "#teach-redo", "#teach-save"].map((s) => $<HTMLButtonElement>(s));
  buttons.forEach((b) => (b.disabled = true));
  status(rule ? "Atualizando…" : "Escrevendo a regra…");
  try {
    paint(await invoke<Preview>("teach_preview", { agent, correction, rule }));
    status("");
  } catch (e) {
    status(`Não deu: ${e}`);
  } finally {
    buttons.forEach((b) => (b.disabled = false));
  }
}

async function save(): Promise<void> {
  if (!preview) return;
  // A regra editada à mão e ainda não atualizada entra antes de gravar.
  const typed = $<HTMLInputElement>("#teach-rule").value.trim();
  if (typed && typed !== preview.rule) await make(typed);
  if (!preview) return;
  try {
    await invoke("plugin_write", { file: preview.file, text: preview.new });
    $<HTMLDialogElement>("#teach").close();
    onSaved(`Regra gravada em ${preview.file}. Vale a partir da próxima conversa com o ${agent}.`);
  } catch (e) {
    status(`Não foi possível gravar: ${e}`);
  }
}

/** Abre o diálogo para `name` (nome curto), com `correction` já escrita. */
export function openTeach(name: string, correction: string): void {
  agent = name;
  preview = null;
  $("#teach-agent").textContent = name;
  $<HTMLTextAreaElement>("#teach-text").value = correction;
  $("#teach-result").hidden = true;
  $("#teach-diff").replaceChildren();
  status("");
  $<HTMLDialogElement>("#teach").showModal();
  $<HTMLTextAreaElement>("#teach-text").select();
}

export function wireTeach(saved: (msg: string) => void): void {
  onSaved = saved;
  $("#teach-close").addEventListener("click", () => $<HTMLDialogElement>("#teach").close());
  $("#teach-make").addEventListener("click", () => void make(null));
  $("#teach-redo").addEventListener("click", () => void make($<HTMLInputElement>("#teach-rule").value.trim() || null));
  $("#teach-save").addEventListener("click", () => void save());
  $("#teach-rule").addEventListener("keydown", (e) => {
    if ((e as KeyboardEvent).key === "Enter") {
      e.preventDefault();
      void make($<HTMLInputElement>("#teach-rule").value.trim() || null);
    }
  });
}
