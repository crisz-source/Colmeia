// Backup cifrado do Colmeia: uma cópia de tudo (dados do app + conversas)
// num repositório privado do usuário no GitHub. A cifra é feita no backend
// (age/scrypt) com uma senha do usuário; o token e a senha ficam no cofre do
// sistema para o backup diário das 23h59 rodar sozinho. Esta tela só coleta
// os dados e mostra o estado — nada de segredo passa a limpo por aqui.
import { invoke } from "@tauri-apps/api/core";

interface BackupCfg {
  ativo: boolean;
  destino: string;
  repo: string;
  ultimo_em: number;
  ultimo_status: string;
  configurado: boolean;
}
interface Resultado {
  mudaram: number;
  total: number;
  resumo: string;
}

const $ = <T extends HTMLElement = HTMLElement>(s: string) => document.querySelector<T>(s)!;

function quando(unix: number): string {
  if (!unix) return "nunca";
  return new Date(unix * 1000).toLocaleString("pt-BR", { dateStyle: "short", timeStyle: "short" });
}

/** Cria um elemento com classe e, opcionalmente, texto ou HTML. */
function el(tag: string, cls?: string, text?: string): HTMLElement {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text != null) n.textContent = text;
  return n;
}

/** Linha "rótulo: campo" para os formulários. */
function campo(rotulo: string, input: HTMLElement): HTMLElement {
  const row = el("label", "bk-field");
  row.append(el("span", "bk-label", rotulo), input);
  return row;
}

function input(type: string, placeholder: string): HTMLInputElement {
  const i = document.createElement("input");
  i.type = type;
  i.placeholder = placeholder;
  i.className = "bk-input";
  i.autocomplete = "off";
  // Enter num campo não deve fechar o diálogo (o único submit do form é
  // "Fechar"): dispara a ação principal visível, se houver.
  i.addEventListener("keydown", (e) => {
    if (e.key !== "Enter") return;
    e.preventDefault();
    const primary = i.closest("#backup-body")?.querySelector<HTMLButtonElement>(".bk-primary");
    primary?.click();
  });
  return i;
}

/** Link que abre no navegador do sistema (o <a target=_blank> é descartado). */
function externalLink(text: string, url: string): HTMLAnchorElement {
  const a = document.createElement("a");
  a.textContent = text;
  a.href = url;
  a.addEventListener("click", (e) => {
    e.preventDefault();
    void invoke("open_url", { url });
  });
  return a;
}

export function wireBackup(say: (t: string) => void): void {
  const dialog = $<HTMLDialogElement>("#backup");
  const body = $("#backup-body");

  const refreshStatus = async () => {
    try {
      const c = await invoke<BackupCfg>("backup_status");
      const txt = c.configurado
        ? `GitHub: ${c.repo} · último: ${quando(c.ultimo_em)}`
        : "não configurado";
      $("#backup-status").textContent = txt;
    } catch {
      $("#backup-status").textContent = "indisponível";
    }
  };

  const render = async () => {
    const c = await invoke<BackupCfg>("backup_status");
    body.replaceChildren();
    if (!c.configurado) {
      renderSetup(body, dialog, say, render);
    } else {
      renderManage(body, c, say, render);
    }
  };

  $("#backup-open").addEventListener("click", async () => {
    await render();
    dialog.showModal();
  });
  dialog.addEventListener("close", () => void refreshStatus());
  void refreshStatus();
}

/** Primeira vez: criar o repositório e fazer o primeiro backup. */
function renderSetup(
  body: HTMLElement,
  _dialog: HTMLDialogElement,
  say: (t: string) => void,
  rerender: () => Promise<void>,
): void {
  body.append(
    el("p", "bk-note", "Crie um backup no GitHub. O repositório é privado e o conteúdo vai cifrado com a sua senha."),
  );
  const repo = input("text", "ex.: colmeia-backup");
  const token = input("password", "cole o token do GitHub");
  const senha = input("password", "senha de cifra (mín. 8)");
  const senha2 = input("password", "repita a senha");

  const ajuda = el("p", "bk-hint");
  const link = externalLink("Criar um token no GitHub", "https://github.com/settings/tokens/new?scopes=repo&description=Colmeia%20Backup");
  ajuda.append(link, document.createTextNode(" (marque o escopo \u201crepo\u201d)."));

  const aviso = el("p", "bk-warn", "Guarde bem a senha: sem ela o backup não pode ser restaurado.");

  body.append(
    campo("Nome do repositório", repo),
    campo("Token do GitHub", token),
    ajuda,
    campo("Senha de cifra", senha),
    campo("Repita a senha", senha2),
    aviso,
  );

  const btn = el("button", "btn bk-primary", "Criar e fazer o primeiro backup") as HTMLButtonElement;
  btn.type = "button";
  const linkRestore = el("button", "bk-linkbtn", "Já tenho um backup — restaurar neste PC") as HTMLButtonElement;
  linkRestore.type = "button";
  body.append(btn, linkRestore);

  btn.addEventListener("click", async () => {
    if (senha.value !== senha2.value) {
      say("As senhas não são iguais.");
      return;
    }
    btn.disabled = true;
    btn.textContent = "Criando e enviando… (pode demorar na primeira vez)";
    try {
      const r = await invoke<Resultado>("backup_setup_github", {
        repo: repo.value,
        token: token.value,
        senha: senha.value,
      });
      say(`Backup pronto: ${r.resumo}.`);
      await rerender();
    } catch (e) {
      say(`Não deu para configurar o backup: ${e}`);
      btn.disabled = false;
      btn.textContent = "Criar e fazer o primeiro backup";
    }
  });

  linkRestore.addEventListener("click", () => renderRestore(body, say, rerender));
}

/** Já configurado: status, backup agora, diário, restaurar, desconectar. */
function renderManage(
  body: HTMLElement,
  c: BackupCfg,
  say: (t: string) => void,
  rerender: () => Promise<void>,
): void {
  body.append(el("p", "bk-note", `Repositório: ${c.repo}`));
  body.append(el("p", "bk-note", `Último backup: ${quando(c.ultimo_em)}${c.ultimo_status ? ` — ${c.ultimo_status}` : ""}`));

  const diario = el("label", "set-check") as HTMLLabelElement;
  const chk = document.createElement("input");
  chk.type = "checkbox";
  chk.checked = c.ativo;
  diario.append(chk, document.createTextNode(" Fazer backup sozinho todo dia às 23h59"));
  body.append(diario);
  chk.addEventListener("change", async () => {
    try {
      await invoke("backup_set_enabled", { ativo: chk.checked });
      say(chk.checked ? "Backup diário ligado." : "Backup diário desligado.");
    } catch (e) {
      chk.checked = !chk.checked;
      say(`Não deu para mudar: ${e}`);
    }
  });

  const agora = el("button", "btn bk-primary", "Fazer backup agora") as HTMLButtonElement;
  agora.type = "button";
  agora.addEventListener("click", async () => {
    agora.disabled = true;
    agora.textContent = "Enviando…";
    try {
      const r = await invoke<Resultado>("backup_now");
      say(`Backup: ${r.resumo}.`);
      await rerender();
    } catch (e) {
      say(`Backup falhou: ${e}`);
      agora.disabled = false;
      agora.textContent = "Fazer backup agora";
    }
  });

  const trocar = el("button", "bk-linkbtn", "Trocar a senha de cifra") as HTMLButtonElement;
  trocar.type = "button";
  trocar.addEventListener("click", () => renderChangePassword(body, say, rerender));

  const restaurar = el("button", "bk-linkbtn", "Restaurar um backup neste PC") as HTMLButtonElement;
  restaurar.type = "button";
  restaurar.addEventListener("click", () => renderRestore(body, say, rerender));

  const sair = el("button", "bk-linkbtn bk-danger", "Desconectar (não apaga o que já está no GitHub)") as HTMLButtonElement;
  sair.type = "button";
  sair.addEventListener("click", async () => {
    try {
      await invoke("backup_disconnect");
      say("Backup desconectado deste PC.");
      await rerender();
    } catch (e) {
      say(`Não deu para desconectar: ${e}`);
    }
  });

  body.append(agora, trocar, restaurar, sair);
}

/** Trocar a senha de cifra: recifra só a chave, rápido. */
function renderChangePassword(body: HTMLElement, say: (t: string) => void, rerender: () => Promise<void>): void {
  body.replaceChildren();
  body.append(el("p", "bk-note", "Troca a senha que protege a chave do backup. Os dados não são recifrados, então é rápido."));
  const atual = input("password", "senha atual");
  const nova = input("password", "senha nova (mín. 8)");
  const nova2 = input("password", "repita a senha nova");
  body.append(campo("Senha atual", atual), campo("Senha nova", nova), campo("Repita a nova", nova2));

  const btn = el("button", "btn bk-primary", "Trocar a senha") as HTMLButtonElement;
  btn.type = "button";
  const voltar = el("button", "bk-linkbtn", "Voltar") as HTMLButtonElement;
  voltar.type = "button";
  body.append(btn, voltar);

  btn.addEventListener("click", async () => {
    if (nova.value !== nova2.value) {
      say("As senhas novas não são iguais.");
      return;
    }
    btn.disabled = true;
    btn.textContent = "Trocando…";
    try {
      await invoke("backup_change_password", { antiga: atual.value, nova: nova.value });
      say("Senha trocada.");
      await rerender();
    } catch (e) {
      say(`Não deu para trocar a senha: ${e}`);
      btn.disabled = false;
      btn.textContent = "Trocar a senha";
    }
  });
  voltar.addEventListener("click", () => void rerender());
}

/** Restaurar: baixa o repo e decifra os arquivos de volta. */
function renderRestore(body: HTMLElement, say: (t: string) => void, rerender: () => Promise<void>): void {
  body.replaceChildren();
  body.append(el("p", "bk-note", "Traga um backup de volta para este PC. Os arquivos atuais com o mesmo nome serão substituídos."));
  const repo = input("text", "login/colmeia-backup");
  const token = input("password", "token do GitHub");
  const senha = input("password", "senha de cifra do backup");
  body.append(campo("Repositório", repo), campo("Token do GitHub", token), campo("Senha de cifra", senha));

  const btn = el("button", "btn bk-primary", "Restaurar") as HTMLButtonElement;
  btn.type = "button";
  const voltar = el("button", "bk-linkbtn", "Voltar") as HTMLButtonElement;
  voltar.type = "button";
  body.append(btn, voltar);

  btn.addEventListener("click", async () => {
    btn.disabled = true;
    btn.textContent = "Baixando e decifrando…";
    try {
      const n = await invoke<number>("backup_restore", { repo: repo.value, token: token.value, senha: senha.value });
      say(`Restaurados ${n} arquivo(s). Reabra o Colmeia para ver tudo no lugar.`);
      await rerender();
    } catch (e) {
      say(`Não deu para restaurar: ${e}`);
      btn.disabled = false;
      btn.textContent = "Restaurar";
    }
  });
  voltar.addEventListener("click", () => void rerender());
}
