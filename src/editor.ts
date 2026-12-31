// Editor de agentes: os arquivos do plugin do usuário (agentes, skills,
// permissões e CLAUDE.md) editados dentro do app. O backend
// (editor_agentes.rs) só aceita os caminhos do formato do plugin, confere o
// arquivo antes de gravar e guarda a versão anterior em backup.
import { invoke } from "@tauri-apps/api/core";

interface Files {
  dir: string;
  agents: { name: string; description: string; skills: string[]; file: string; permissions: string | null; memory?: string }[];
  skills: { name: string; description: string; file: string }[];
  rules: boolean;
  permissions_root: boolean;
  avisos_pasta: string[];
  erro_pasta: string | null;
}
interface Saved {
  avisos: string[];
  backup: string | null;
  avisos_pasta: string[];
  erro_pasta: string | null;
}

const $ = <T extends HTMLElement = HTMLElement>(s: string) => document.querySelector<T>(s)!;

let files: Files | null = null;
let current: string | null = null;
let original = "";
/** Ação que espera a decisão sobre alterações não salvas. */
let pending: (() => void) | null = null;
let say: (text: string) => void = () => undefined;

const area = () => $<HTMLTextAreaElement>("#ed-text");
const dirty = () => current !== null && area().value !== original;

function status(lines: string[], kind: "info" | "error" | "ok" = "info"): void {
  const box = $("#ed-status");
  box.dataset.kind = kind;
  box.replaceChildren(
    ...lines.map((l) => {
      const d = document.createElement("div");
      d.textContent = l;
      return d;
    }),
  );
  box.hidden = lines.length === 0;
}

/** Nome do agente aberto (agents/<nome>.md), ou null. */
const openAgent = () => current?.match(/^agents\/([^/]+)\.md$/)?.[1] ?? null;
/** Lixeira da última exclusão, para o "Desfazer". */
let lastTrash: string | null = null;

function paintDirty(): void {
  $("#ed-delete").hidden = openAgent() === null;
  const d = dirty();
  $<HTMLButtonElement>("#ed-save").disabled = !d;
  $("#ed-path").dataset.dirty = String(d);
}

function item(label: string, file: string, sub = "", child = false): HTMLElement {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "ed-file" + (child ? " ed-child" : "");
  b.dataset.file = file;
  b.setAttribute("aria-current", String(file === current));
  const name = document.createElement("span");
  name.className = "ed-name";
  name.textContent = label;
  b.append(name);
  if (sub) {
    const s = document.createElement("span");
    s.className = "ed-sub";
    s.textContent = sub;
    b.append(s);
    b.title = sub;
  }
  b.addEventListener("click", () => guard(() => void load(file)));
  return b;
}

function heading(text: string): HTMLElement {
  const h = document.createElement("div");
  h.className = "ed-group";
  h.textContent = text;
  return h;
}

function paintList(): void {
  const list = $("#ed-list");
  if (!files) return list.replaceChildren();
  const parts: HTMLElement[] = [heading("Agentes")];
  for (const a of files.agents) {
    parts.push(item(a.name, a.file, a.description));
    if (a.permissions) parts.push(item("permissões", a.permissions, "", true));
    if (a.memory) parts.push(item("memória", a.memory, "o que ele sabe sobre você", true));
  }
  if (!files.agents.length) parts.push(heading("nenhum ainda"));
  parts.push(heading("Skills"));
  for (const s of files.skills) parts.push(item(s.name, s.file, s.description));
  if (!files.skills.length) parts.push(heading("nenhuma ainda"));
  parts.push(heading("Geral"));
  parts.push(item("CLAUDE.md", "CLAUDE.md", files.rules ? "regras de delegação" : "ainda não existe: crie ao salvar"));
  if (files.permissions_root) parts.push(item("permissoes.json", "permissoes.json", "permissões de todos os agentes"));
  list.replaceChildren(...parts);
  $("#ed-dir").textContent = files.dir;
  $("#ed-dir").title = files.dir;
}

async function refresh(): Promise<void> {
  try {
    files = await invoke<Files>("plugin_files");
  } catch (e) {
    files = null;
    status([String(e)], "error");
  }
  paintList();
}

async function load(file: string): Promise<void> {
  try {
    const text = await invoke<string>("plugin_read", { file });
    current = file;
    original = text;
    area().value = text;
    area().disabled = false;
    $("#ed-path").textContent = file;
    $("#ed-form").hidden = true;
    $("#ed-main").hidden = false;
    $("#ed-del-confirm").hidden = true;
    $("#ed-undo").hidden = true;
    status(files?.erro_pasta ? [`A pasta tem um erro: ${files.erro_pasta}`] : [], files?.erro_pasta ? "error" : "info");
    paintDirty();
    paintList();
    area().focus();
  } catch (e) {
    status([String(e)], "error");
  }
}

async function save(): Promise<boolean> {
  if (!current || !dirty()) return true;
  try {
    const r = await invoke<Saved>("plugin_write", { file: current, text: area().value });
    original = area().value.replace(/\r\n/g, "\n");
    area().value = original;
    paintDirty();
    const lines = ["Salvo." + (r.backup ? " A versão anterior ficou no backup." : "")];
    lines.push(...r.avisos.map((a) => `Aviso: ${a}`));
    if (r.erro_pasta) lines.push(`A pasta ainda não abre: ${r.erro_pasta}`);
    status(lines, r.avisos.length || r.erro_pasta ? "info" : "ok");
    await refresh();
    return true;
  } catch (e) {
    status([`Não salvou: ${e}`], "error");
    return false;
  }
}

/** Antes de trocar de arquivo ou fechar com alterações: pergunta. */
function guard(next: () => void): void {
  if (!dirty()) return next();
  pending = next;
  $("#ed-unsaved").hidden = false;
}

function resolvePending(action: "save" | "discard" | "cancel"): void {
  $("#ed-unsaved").hidden = true;
  const next = pending;
  pending = null;
  if (action === "cancel" || !next) return;
  if (action === "discard") {
    area().value = original;
    paintDirty();
    return next();
  }
  void save().then((ok) => ok && next());
}

function askDelete(): void {
  const name = openAgent();
  if (!name) return;
  const a = files?.agents.find((x) => x.name === name);
  const extra = [a?.permissions ? "as permissões" : "", "a memória dele"].filter(Boolean).join(" e ");
  $("#ed-del-text").textContent = `Excluir o agente ${name}? O arquivo e ${extra} vão para a lixeira do Colmeia; dá para desfazer. Skills ficam.`;
  $("#ed-del-confirm").hidden = false;
  $("#ed-del-cancel").focus();
}

async function doDelete(): Promise<void> {
  const name = openAgent();
  $("#ed-del-confirm").hidden = true;
  if (!name) return;
  try {
    const r = await invoke<{ lixeira: string; arquivos: string[]; rotinas: string[]; erro_pasta: string | null }>("plugin_delete_agent", { name });
    lastTrash = r.lixeira;
    current = null;
    original = "";
    area().value = "";
    area().disabled = true;
    $("#ed-path").textContent = "";
    paintDirty();
    const lines = [`Agente ${name} excluído. Os arquivos (${r.arquivos.join(", ")}) estão em ${r.lixeira}.`];
    if (r.rotinas.length) lines.push(`Atenção: as rotinas ${r.rotinas.join(", ")} usam este agente e vão falhar até você trocar o agente delas.`);
    if (r.erro_pasta) lines.push(`A pasta ficou sem agentes válidos: ${r.erro_pasta}`);
    status(lines, r.rotinas.length || r.erro_pasta ? "info" : "ok");
    $("#ed-undo").hidden = false;
    say(`Agente ${name} excluído.`);
    await refresh();
  } catch (e) {
    status([`Não excluiu: ${e}`], "error");
  }
}

async function undoDelete(): Promise<void> {
  if (!lastTrash) return;
  try {
    const r = await invoke<{ arquivos: string[] }>("plugin_restore_agent", { lixeira: lastTrash });
    lastTrash = null;
    $("#ed-undo").hidden = true;
    await refresh();
    const md = r.arquivos.find((f) => f.startsWith("agents/"));
    if (md) await load(md);
    status([`Restaurado: ${r.arquivos.join(", ")}.`], "ok");
  } catch (e) {
    status([`Não restaurou: ${e}`], "error");
  }
}

let creating: "agent" | "skill" = "agent";

function showCreate(kind: "agent" | "skill"): void {
  creating = kind;
  $("#ed-form-title").textContent = kind === "agent" ? "Novo agente" : "Nova skill";
  $<HTMLInputElement>("#ed-new-name").value = "";
  $<HTMLInputElement>("#ed-new-desc").value = "";
  $("#ed-nav").hidden = kind !== "agent";
  $<HTMLInputElement>("#ed-new-nav").checked = false;
  $<HTMLInputElement>("#ed-new-sites").value = "";
  $("#ed-nav-more").hidden = true;
  $("#ed-form-note").textContent =
    kind === "agent"
      ? "Cria agents/<nome>.md com um modelo. Sem permissoes.json na raiz, cria também permissoes/<nome>.json vazio (tudo pede permissão)."
      : "Cria skills/<nome>/SKILL.md. Para um agente usar, acrescente skills: <nome> no cabeçalho dele.";
  $("#ed-main").hidden = true;
  $("#ed-form").hidden = false;
  current = null;
  paintList();
  $<HTMLInputElement>("#ed-new-name").focus();
}

async function create(): Promise<void> {
  const name = $<HTMLInputElement>("#ed-new-name").value.trim();
  const description = $<HTMLInputElement>("#ed-new-desc").value.trim();
  const comNavegador = creating === "agent" && $<HTMLInputElement>("#ed-new-nav").checked;
  const navegador = comNavegador ? $<HTMLInputElement>("#ed-new-sites").value : null;
  try {
    const r = await invoke<{ file: string; permissions?: string | null }>("plugin_create", { kind: creating, name, description, navegador });
    await refresh();
    await load(r.file);
    status([`Criado: ${r.file}${r.permissions ? ` e ${r.permissions}` : ""}.`], "ok");
    say(`Criado ${r.file}`);
  } catch (e) {
    $("#ed-form-note").textContent = String(e);
  }
}

export async function openEditor(file?: string): Promise<void> {
  const dialog = $<HTMLDialogElement>("#agent-editor");
  if (!dialog.open) dialog.showModal();
  status([]);
  await refresh();
  if (!files) return;
  if (file) return load(file);
  if (!current) {
    const first = files.agents[0]?.file ?? files.skills[0]?.file ?? "CLAUDE.md";
    await load(first);
  }
}

export function wireEditor(onSay: (text: string) => void): void {
  say = onSay;
  const dialog = $<HTMLDialogElement>("#agent-editor");
  area().addEventListener("input", paintDirty);
  // Tab escreve recuo em vez de sair do campo.
  area().addEventListener("keydown", (e) => {
    if (e.key === "Tab" && !e.shiftKey && !e.ctrlKey) {
      e.preventDefault();
      document.execCommand("insertText", false, "  ");
    }
  });
  dialog.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void save();
    }
  });
  // Esc ou Fechar com alterações: pergunta antes.
  dialog.addEventListener("cancel", (e) => {
    if (dirty()) {
      e.preventDefault();
      guard(() => dialog.close());
    }
  });
  $("#ed-close").addEventListener("click", () => guard(() => dialog.close()));
  $("#ed-save").addEventListener("click", () => void save());
  $("#ed-delete").addEventListener("click", () => guard(askDelete));
  $("#ed-del-cancel").addEventListener("click", () => ($("#ed-del-confirm").hidden = true));
  $("#ed-del-ok").addEventListener("click", () => void doDelete());
  $("#ed-undo").addEventListener("click", () => void undoDelete());
  $("#ed-new-agent").addEventListener("click", () => guard(() => showCreate("agent")));
  $("#ed-new-skill").addEventListener("click", () => guard(() => showCreate("skill")));
  $("#ed-new-nav").addEventListener("change", (e) => {
    const on = (e.target as HTMLInputElement).checked;
    $("#ed-nav-more").hidden = !on;
    if (on) $<HTMLInputElement>("#ed-new-sites").focus();
  });
  $("#ed-create").addEventListener("click", () => void create());
  $("#ed-new-name").addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      void create();
    }
  });
  $("#ed-cancel-new").addEventListener("click", () => {
    $("#ed-form").hidden = true;
    $("#ed-main").hidden = false;
    void openEditor();
  });
  $("#ed-u-save").addEventListener("click", () => resolvePending("save"));
  $("#ed-u-discard").addEventListener("click", () => resolvePending("discard"));
  $("#ed-u-cancel").addEventListener("click", () => resolvePending("cancel"));
  dialog.addEventListener("close", () => {
    current = null;
    original = "";
  });
}
