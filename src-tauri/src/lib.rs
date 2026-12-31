mod agents;
mod anexos;
mod app;
mod chat;
mod atualizacao;
mod aprender;
mod backup;
mod boas_vindas;
mod connect;
mod control;
mod custos;
mod editor_agentes;
mod historico;
mod hook_cli;
mod imagens;
mod janela;
mod mcp;
mod meus_agentes;
mod navegador;
mod notificacao;
mod paths;
mod relatorio;
mod rotinas;
mod uso_plano;
mod session;

use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use colmeia_core::{HookEvent, PaneEvent, PaneManager, Status};
use serde::Serialize;
use serde_json::{json, Value};
use tauri::ipc::{Channel, InvokeResponseBody, Response};
use tauri::{AppHandle, Emitter, Manager, State, UserAttentionType, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use app::{installed_shells, App, Kind, Origin, PaneView, SpawnRequest};

pub use backup::backup_main;
pub use hook_cli::run as hook_main;
pub use mcp::run as mcp_main;
pub use navegador::run as navegador_main;
pub use rotinas::run_main as rotina_main;

#[derive(Debug, Clone, Serialize)]
struct ExitInfo {
    code: u32,
    signal: Option<String>,
}

#[derive(Debug, Serialize)]
struct ShellInfo {
    name: String,
    path: String,
}

#[derive(Debug, Serialize)]
struct Shells {
    shells: Vec<ShellInfo>,
    default: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct StatusEvent {
    id: u64,
    status: Status,
}

fn exe_path() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "colmeia".into())
}

#[tauri::command]
fn default_cwd() -> String {
    app::home().unwrap_or_else(|| "/".into()).display().to_string()
}

#[tauri::command]
fn list_shells() -> Shells {
    let shells = installed_shells();
    let user = std::env::var("SHELL").ok();
    let default = user
        .filter(|u| shells.iter().any(|s| s.path == std::path::Path::new(u)))
        .or_else(|| shells.first().map(|s| s.path.display().to_string()));
    Shells {
        shells: shells.into_iter().map(|s| ShellInfo { name: s.name, path: s.path.display().to_string() }).collect(),
        default,
    }
}

// async: achar o `claude` pode esperar o atualizador dele por até ~3 s.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn spawn_pane(
    app: State<'_, App>,
    kind: Kind,
    shell: Option<String>,
    cwd: String,
    agent: Option<String>,
    prompt: Option<String>,
    model: Option<String>,
    permission_mode: Option<String>,
) -> Result<PaneView, String> {
    let (task, prompt_args) = initial_prompt(kind, prompt);
    let (model, mode) = match kind {
        Kind::Claude => chat::check_choices(model, permission_mode)?,
        Kind::Shell => (None, None),
    };
    // `--model` antes do `-- texto` da primeira mensagem.
    let mut extra_args = chat::choice_args(model.as_deref(), None);
    extra_args.extend(prompt_args);
    let cwd = PathBuf::from(cwd);
    if !cwd.is_dir() {
        return Err(format!("a pasta {} não existe", cwd.display()));
    }
    app.spawn(SpawnRequest {
        kind,
        shell,
        cwd,
        origin: Origin::User,
        name: None,
        task,
        branch: None,
        permission_mode: mode.filter(|m| m != "default"),
        agent,
        nested: false,
        resume: None,
        history: vec![],
        extra_args,
    })
}

/// Quais destas pastas ainda existem (a lista de pastas recentes).
#[tauri::command]
fn dirs_exist(dirs: Vec<String>) -> Vec<bool> {
    dirs.iter().map(|d| std::path::Path::new(d).is_dir()).collect()
}

/// Mensagem da tela inicial: vira a primeira instrução do Claude (`-- texto`,
/// como a tarefa de um agente do MCP) e o título no Histórico. Shell e texto
/// vazio não levam nada.
fn initial_prompt(kind: Kind, prompt: Option<String>) -> (Option<String>, Vec<String>) {
    match prompt.map(|p| p.trim().to_string()) {
        Some(p) if !p.is_empty() && kind == Kind::Claude => (Some(p.clone()), vec!["--".to_string(), p]),
        _ => (None, vec![]),
    }
}

// --- Chat ---------------------------------------------------------------

/// Conversa nova em modo chat, com o agente (ou o Claude sem agente) e a
/// primeira mensagem.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn chat_start(
    handle: AppHandle,
    chats: State<'_, chat::Chats>,
    agent: Option<String>,
    cwd: String,
    prompt: Option<String>,
    images: Option<Vec<imagens::Image>>,
    model: Option<String>,
    permission_mode: Option<String>,
    private: Option<bool>,
) -> Result<chat::ChatInfo, String> {
    chats.start(
        &handle,
        chat::StartRequest {
            agent,
            cwd: PathBuf::from(cwd),
            prompt,
            images: images.unwrap_or_default(),
            resume: None,
            model,
            permission_mode,
            private: private.unwrap_or(false),
        },
    )
}

/// Conversa do Histórico para ler: as mensagens do transcript, sem abrir
/// processo. O `claude --resume` só abre no primeiro envio (`chat_resume`).
#[tauri::command]
async fn chat_transcript(session: String) -> Result<Value, String> {
    let e = historico::find(&session).ok_or("sessão não está no histórico")?;
    let messages = historico::transcript_of(&e).map(|p| historico::messages(&p)).unwrap_or_default();
    let name = if e.agent.is_empty() { "Claude".to_string() } else { e.agent.rsplit(':').next().unwrap_or(&e.agent).to_string() };
    Ok(json!({ "agent": Some(e.agent).filter(|a| !a.is_empty()), "name": name, "cwd": e.cwd, "messages": messages }))
}

/// Continua uma conversa do Histórico com `--resume`, no modelo e modo
/// escolhidos.
#[tauri::command]
async fn chat_resume(handle: AppHandle, chats: State<'_, chat::Chats>, session: String, model: Option<String>, permission_mode: Option<String>) -> Result<chat::ChatInfo, String> {
    let e = historico::find(&session).ok_or("sessão não está no histórico")?;
    if !e.cwd.is_dir() {
        return Err(format!("a pasta {} não existe mais", e.cwd.display()));
    }
    let agent = Some(e.agent.clone()).filter(|a| !a.is_empty());
    chats.start(&handle, chat::StartRequest { agent, cwd: e.cwd, prompt: None, images: vec![], resume: Some(session), model, permission_mode, private: false })
}

/// Troca modelo e/ou modo da conversa aberta (`model: ""` volta ao padrão).
#[tauri::command]
fn chat_set(chats: State<'_, chat::Chats>, id: u64, model: Option<String>, permission_mode: Option<String>) -> Result<(), String> {
    chats.set_choices(id, model, permission_mode)
}

/// Grava a conversa em Markdown no caminho escolhido no "Salvar como".
#[tauri::command]
async fn chat_export(session: String, title: Option<String>, path: String) -> Result<String, String> {
    let e = historico::find(&session).ok_or("sessão não está no histórico")?;
    let transcript = historico::transcript_of(&e).filter(|p| p.is_file()).ok_or("o transcript da conversa não foi encontrado")?;
    let title = title.or(e.task.clone()).or(e.title.clone()).unwrap_or_else(|| "Conversa".to_string());
    let when = chrono::Local::now().format("%d/%m/%Y %H:%M").to_string();
    let md = historico::markdown(&transcript, &title, &e.agent, &e.cwd, &when).map_err(|e| format!("não foi possível ler o transcript: {e}"))?;
    let mut path = PathBuf::from(path);
    if path.extension().is_none() {
        path.set_extension("md");
    }
    fs::write(&path, md).map_err(|e| format!("não foi possível gravar {}: {e}", path.display()))?;
    Ok(path.display().to_string())
}

/// Painel do Claude vira chat: a sessão entra no Histórico (se ainda não
/// estava), o painel fecha e a interface abre a conversa no chat.
#[tauri::command]
async fn pane_to_chat(handle: AppHandle, app: State<'_, App>, id: u64) -> Result<String, String> {
    let view = app.view(id).ok_or("painel não existe")?;
    if view.meta.kind != Kind::Claude {
        return Err("só painéis do Claude viram chat".into());
    }
    let session = view.meta.claude_session.clone().ok_or("o Claude deste painel ainda não abriu uma sessão: mande uma mensagem antes")?;
    historico::record(&session, view.meta.agent.as_deref().unwrap_or_default(), &view.meta.cwd, view.meta.task.as_deref());
    if let Some(w) = handle.get_webview_window(&popout_label(id)) {
        let _ = w.destroy();
    }
    app.close(id, true)?;
    let _ = handle.emit("history-changed", ());
    Ok(session)
}

/// Comandos e skills do agente para o "/" da caixa de mensagem.
#[tauri::command]
async fn chat_commands(handle: AppHandle, agent: Option<String>, cwd: String) -> Result<Value, String> {
    // Abrir o claude leva ~1 s: fora da thread dos comandos.
    tauri::async_runtime::spawn_blocking(move || handle.state::<chat::Chats>().commands(agent, PathBuf::from(cwd)))
        .await
        .map_err(|e| e.to_string())?
}

// Fora da thread da janela: com imagens são megabytes para o stdin.
#[tauri::command(async)]
fn chat_send(chats: State<'_, chat::Chats>, id: u64, text: String, images: Option<Vec<imagens::Image>>) -> Result<(), String> {
    chats.send(id, &text, &images.unwrap_or_default())
}

/// Arquivo anexado no chat (qualquer tipo): grava e devolve o caminho.
#[tauri::command(async)]
fn save_attachment(name: String, data: String) -> Result<String, String> {
    anexos::save(&name, &data).map(|p| p.display().to_string())
}

/// Imagem colada num terminal: grava e devolve o caminho do arquivo.
#[tauri::command(async)]
fn save_image(image: imagens::Image) -> Result<String, String> {
    imagens::save(&image).map(|p| p.display().to_string())
}

#[tauri::command]
fn chat_permission(
    chats: State<'_, chat::Chats>,
    id: u64,
    request_id: String,
    allow: bool,
    input: Value,
    updated_permissions: Option<Value>,
    message: Option<String>,
) -> Result<(), String> {
    chats.permission(id, &request_id, allow, &input, updated_permissions.as_ref(), message.as_deref())
}

#[tauri::command]
fn chat_interrupt(chats: State<'_, chat::Chats>, id: u64) -> Result<(), String> {
    chats.interrupt(id)
}

// async: espera o processo sair, fora da thread da janela.
#[tauri::command]
async fn chat_close(chats: State<'_, chat::Chats>, id: u64) -> Result<(), String> {
    chats.close(id);
    Ok(())
}

/// Link de uma resposta do chat: abre no navegador do sistema (dentro do app
/// a página trocaria o Colmeia). Só http(s), sem espaço nem aspas.
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !valid_url(&url) {
        return Err(format!("link não aceito: {url}"));
    }
    #[cfg(windows)]
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", &url]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(&url);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(&url);
        c
    };
    app::no_console(&mut cmd).spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn valid_url(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && url.len() < 4096
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '`' | '<' | '>' | '^' | '|'))
}

/// Os agentes da pasta configurada, para a seção Meus agentes.
#[tauri::command]
fn my_agents() -> Value {
    let Some(dir) = meus_agentes::configured_dir() else { return json!({ "dir": null }) };
    match meus_agentes::load(&dir) {
        Ok(c) => json!(c),
        Err(e) => json!({ "dir": dir, "error": e }),
    }
}

/// O que falta para a pasta escolhida funcionar (não mexe em nada).
#[tauri::command]
fn scan_agents_dir(dir: String) -> Value {
    meus_agentes::scan(&PathBuf::from(dir))
}

/// Prepara a pasta (plugin.json, agentes para `agents/`, permissões) e a usa.
#[tauri::command]
fn prepare_agents_dir(dir: String) -> Result<Value, String> {
    let d = PathBuf::from(dir);
    let r = meus_agentes::prepare(&d)?;
    meus_agentes::set_dir(Some(d))?;
    Ok(r)
}

#[tauri::command]
fn set_agents_dir(dir: Option<String>) -> Result<Value, String> {
    meus_agentes::set_dir(dir.map(PathBuf::from)).map(|c| json!(c))
}

/// Modo de janela salvo ("janela", "maximizada", "cheia", "sem-borda").
#[tauri::command]
fn window_mode() -> String {
    janela::read_mode()
}

/// Salva o modo e aplica na janela principal na hora.
#[tauri::command]
fn set_window_mode(app: AppHandle, mode: String) -> Result<(), String> {
    janela::write_mode(&mode)?;
    if let Some(w) = app.get_webview_window("main") {
        janela::apply(&w, &mode);
    }
    Ok(())
}

/// Estado do backup (para a tela de Configurações).
#[tauri::command]
fn backup_status() -> backup::BackupCfg {
    backup::ler_cfg()
}

/// Configuração inicial do backup no GitHub: cria o repo, guarda os segredos
/// e faz o primeiro envio.
#[tauri::command]
async fn backup_setup_github(repo: String, token: String, senha: String) -> Result<backup::Resultado, String> {
    tauri::async_runtime::spawn_blocking(move || backup::configurar_github(&repo, &token, &senha))
        .await
        .map_err(|e| e.to_string())?
}

/// "Backup agora": usa os segredos já guardados.
#[tauri::command]
async fn backup_now() -> Result<backup::Resultado, String> {
    tauri::async_runtime::spawn_blocking(backup::backup_agora).await.map_err(|e| e.to_string())?
}

/// Liga/desliga o backup diário das 23h59.
#[tauri::command]
fn backup_set_enabled(ativo: bool) -> Result<(), String> {
    backup::definir_ativo(ativo)
}

/// Troca a senha de cifra do backup (recifra só a chave, não os dados).
#[tauri::command]
async fn backup_change_password(antiga: String, nova: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || backup::trocar_senha(&antiga, &nova))
        .await
        .map_err(|e| e.to_string())?
}

/// Desconecta o backup (apaga os segredos locais; não mexe no GitHub).
#[tauri::command]
fn backup_disconnect() -> Result<(), String> {
    backup::desconectar()
}

/// Restaura o backup neste PC a partir do repositório.
#[tauri::command]
async fn backup_restore(repo: String, token: String, senha: String) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || backup::restaurar(&repo, &token, &senha))
        .await
        .map_err(|e| e.to_string())?
}

/// Liga a saída do painel a esta janela e devolve o histórico (bytes crus).
#[tauri::command]
fn attach_pane(
    app: State<'_, App>,
    id: u64,
    on_output: Channel<InvokeResponseBody>,
    on_exit: Channel<ExitInfo>,
) -> Result<Response, String> {
    // Bytes crus viram ArrayBuffer no JS: o xterm.js remonta UTF-8 partido
    // entre blocos, e JSON de números seria 4x maior.
    let sink = Arc::new(move |ev| match ev {
        PaneEvent::Output(bytes) => {
            let _ = on_output.send(InvokeResponseBody::Raw(bytes));
        }
        PaneEvent::Exited { code, signal } => {
            let _ = on_exit.send(ExitInfo { code, signal });
        }
    });
    app.mgr.attach(id.into(), sink).map(Response::new).map_err(|e| e.to_string())
}

#[tauri::command]
fn write_pane(app: State<'_, App>, id: u64, data: String) -> Result<(), String> {
    app.mgr.write(id.into(), data.as_bytes()).map_err(|e| e.to_string())
}

#[tauri::command]
fn send_line(app: State<'_, App>, id: u64, text: String) -> Result<(), String> {
    app.send_line(id, &text)
}

#[tauri::command]
fn resize_pane(app: State<'_, App>, id: u64, rows: u16, cols: u16) -> Result<(), String> {
    app.mgr.resize(id.into(), rows, cols).map_err(|e| e.to_string())
}

#[tauri::command]
async fn close_pane(handle: AppHandle, app: State<'_, App>, id: u64) -> Result<(), String> {
    if let Some(w) = handle.get_webview_window(&popout_label(id)) {
        let _ = w.destroy();
    }
    app.close(id, false)
}

#[tauri::command]
fn pane_view(app: State<'_, App>, id: u64) -> Option<PaneView> {
    app.view(id)
}

#[derive(Debug, Serialize)]
struct PaneListItem {
    #[serde(flatten)]
    view: PaneView,
    /// Está numa janela destacada agora.
    floating: bool,
}

/// Estado atual, para a interface se montar ao abrir (ou recarregar): os
/// eventos só cobrem o que muda depois.
#[tauri::command]
fn list_panes(handle: AppHandle, app: State<'_, App>) -> Vec<PaneListItem> {
    app.views(None)
        .into_iter()
        .map(|view| {
            let floating = handle.get_webview_window(&popout_label(view.meta.id)).is_some();
            PaneListItem { view, floating }
        })
        .collect()
}

// Comandos que chamam o `claude` levam segundos: async para não travar a
// thread da interface.
#[tauri::command]
async fn mcp_status() -> connect::McpStatus {
    connect::status(&exe_path())
}

/// Conectar sozinho ao abrir: os testes desligam com COLMEIA_NO_AUTOCONNECT
/// (o registro do MCP mexe na configuração do Claude Code).
#[tauri::command]
fn mcp_auto_allowed() -> bool {
    std::env::var_os("COLMEIA_NO_AUTOCONNECT").is_none()
}

#[tauri::command]
async fn mcp_connect() -> Result<connect::McpStatus, String> {
    connect::connect(&exe_path())
}

#[tauri::command]
async fn mcp_disconnect() -> Result<connect::McpStatus, String> {
    connect::disconnect(&exe_path())
}

#[tauri::command]
fn app_info(app: State<'_, App>) -> Value {
    json!({ "version": env!("CARGO_PKG_VERSION"), "exe": exe_path(), "window": app.window_no })
}

/// Sessões guardadas dos agentes, mais recente primeiro; `pane` é o painel
/// aberto com a sessão, se houver.
#[tauri::command]
async fn agent_history(app: State<'_, App>) -> Result<Vec<Value>, String> {
    Ok(historico::list()
        .into_iter()
        .map(|e| {
            let pane = app.pane_with_session(&e.session);
            let name = if e.agent.is_empty() { "Claude".to_string() } else { e.agent.rsplit(':').next().unwrap_or(&e.agent).to_string() };
            let title = historico::display_title(&e);
            json!({
                "session": e.session,
                "agent": e.agent,
                "name": name,
                "cwd": e.cwd,
                "title": title,
                "renamed": e.custom_title.is_some(),
                "pinned": e.pinned,
                "started_at": e.started_at,
                "updated_at": e.updated_at,
                "pane": pane,
            })
        })
        .collect())
}

/// Reabre a conversa de um agente com `claude --resume`, na pasta original.
#[tauri::command]
async fn resume_history(app: State<'_, App>, session: String) -> Result<PaneView, String> {
    if let Some(id) = app.pane_with_session(&session) {
        return app.view(id).ok_or_else(|| "painel sumiu".into());
    }
    let e = historico::find(&session).ok_or("sessão não está no histórico")?;
    if !e.cwd.is_dir() {
        return Err(format!("a pasta {} não existe mais", e.cwd.display()));
    }
    app.spawn(SpawnRequest {
        kind: Kind::Claude,
        shell: None,
        cwd: e.cwd,
        origin: Origin::User,
        name: None,
        task: e.task,
        branch: None,
        permission_mode: None,
        agent: Some(e.agent).filter(|a| !a.is_empty()),
        nested: false,
        resume: Some(e.session),
        history: vec![],
        extra_args: vec![],
    })
}

#[tauri::command]
fn forget_history(session: String) {
    historico::forget(&session);
}

/// Título próprio da conversa no Histórico (vazio volta ao automático).
#[tauri::command]
fn rename_history(app: tauri::AppHandle, session: String, title: String) -> Result<(), String> {
    historico::rename(&session, &title)?;
    let _ = app.emit("history-changed", ());
    Ok(())
}

/// Fixar no topo do Histórico; fixadas não saem pelo limite de conversas.
#[tauri::command]
fn pin_history(app: tauri::AppHandle, session: String, pinned: bool) -> Result<(), String> {
    historico::pin(&session, pinned)?;
    let _ = app.emit("history-changed", ());
    Ok(())
}

/// Boas-vindas: Claude Code instalado e logado, pasta dos agentes, MCP.
#[tauri::command]
async fn setup_status() -> Value {
    let exe = exe_path();
    tauri::async_runtime::spawn_blocking(move || boas_vindas::status(&exe)).await.unwrap_or_else(|e| json!({ "error": e.to_string() }))
}

/// Cria `<parent>/meus-agentes` com o primeiro agente e passa a usá-la.
#[tauri::command]
async fn create_agents_dir(app: tauri::AppHandle, parent: String) -> Result<Value, String> {
    let out = boas_vindas::create_agents_dir(std::path::Path::new(&parent))?;
    let _ = app.emit("agents-changed", ());
    Ok(out)
}

/// Notificação do sistema; clicada, traz a janela e manda o `token` de volta
/// (`notification-click`) para a interface abrir o agente certo.
#[tauri::command]
fn notify(app: tauri::AppHandle, window: tauri::WebviewWindow, title: String, body: String, token: String) -> Result<(), String> {
    notificacao::show(&app, &window, &title, &body, &token)
}

/// Painel de custos: respostas do chat somadas por dia, agente e modelo.
#[tauri::command]
async fn routines_list() -> Value {
    json!({ "rotinas": rotinas::list(), "execucoes": rotinas::runs(None, 200), "rodando": rotinas::running() })
}

#[tauri::command]
async fn routine_save(rotina: rotinas::Rotina, previous: Option<String>) -> Result<Value, String> {
    let (r, aviso) = rotinas::save(rotina, previous.as_deref())?;
    Ok(json!({ "rotina": r, "aviso": aviso }))
}

#[tauri::command]
async fn routine_delete(id: String) -> Result<(), String> {
    rotinas::delete(&id)
}

/// Cancela o agendamento de todas as rotinas de um agente (não apaga nada).
/// Devolve quantas pararam.
#[tauri::command]
async fn routines_cancel_agent(agente: String) -> Result<usize, String> {
    rotinas::cancel_agent(&agente)
}

#[tauri::command]
async fn routine_run(id: String) -> Result<(), String> {
    rotinas::run_now(&id)
}

#[tauri::command]
async fn routine_state(id: String) -> String {
    rotinas::state(&id)
}

#[tauri::command]
async fn routine_state_reset(id: String) -> Result<(), String> {
    rotinas::reset_state(&id)
}

#[tauri::command]
async fn cost_summary(days: Option<u32>) -> Value {
    custos::summary(days)
}

fn plugin_dir() -> Result<PathBuf, String> {
    meus_agentes::configured_dir().ok_or_else(|| "escolha antes a pasta dos agentes em Configurações".into())
}

/// Editor de agentes: arquivos do plugin configurado.
#[tauri::command]
async fn plugin_files() -> Result<Value, String> {
    Ok(editor_agentes::files(&plugin_dir()?))
}

#[tauri::command]
async fn plugin_read(file: String) -> Result<String, String> {
    editor_agentes::read(&plugin_dir()?, &file)
}

#[tauri::command]
async fn plugin_write(app: tauri::AppHandle, file: String, text: String) -> Result<Value, String> {
    let out = editor_agentes::write(&plugin_dir()?, &file, &text)?;
    let _ = app.emit("agents-changed", ());
    Ok(out)
}

/// Ditado: abre a digitação por voz do Windows (Win+H) no campo com foco.
/// A interface põe o foco na caixa antes de chamar.
#[tauri::command]
fn voice_typing() -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_H, VK_LWIN};
        let key = |vk: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } },
        };
        let inputs = [key(VK_LWIN, false), key(VK_H, false), key(VK_H, true), key(VK_LWIN, true)];
        // SAFETY: vetor de INPUT válido, com o tamanho de cada item.
        let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            return Err("o Windows não aceitou o atalho Win+H".into());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    Err("o ditado usa a digitação por voz do Windows".into())
}

/// Guarda um fato na memória do agente (o usuário aprovou no chat).
#[tauri::command]
async fn memory_add(app: tauri::AppHandle, agent: String, fact: String) -> Result<Value, String> {
    let out = aprender::memory_add(&plugin_dir()?, &agent, &fact)?;
    let _ = app.emit("agents-changed", ());
    Ok(out)
}

/// "Ensinar ao agente": a correção vira regra e volta o arquivo novo, para o
/// diff. Quem grava é `plugin_write`, depois do "Aprovar".
#[tauri::command]
async fn teach_preview(agent: String, correction: String, rule: Option<String>) -> Result<Value, String> {
    let dir = plugin_dir()?;
    tauri::async_runtime::spawn_blocking(move || {
        let rule = match rule.filter(|r| !r.trim().is_empty()) {
            Some(r) => r,
            None => aprender::rule_from_correction(&agent, &correction),
        };
        aprender::with_rule(&dir, &agent, &rule)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "Instalar tudo" das boas-vindas: Git (Windows) e Claude Code. O andamento
/// vai pelo evento `install-step`.
#[tauri::command]
async fn install_claude(app: tauri::AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || boas_vindas::install_all(|t| {
        let _ = app.emit("install-step", t);
    }))
    .await
    .map_err(|e| e.to_string())?
}

/// Exclui o agente (vai para a lixeira do Colmeia) e diz quais rotinas o usam.
#[tauri::command]
async fn plugin_delete_agent(app: tauri::AppHandle, name: String) -> Result<Value, String> {
    let mut out = editor_agentes::delete_agent(&plugin_dir()?, name.trim())?;
    let rotinas: Vec<String> = rotinas::list()
        .into_iter()
        .filter(|r| r.agente.rsplit(':').next() == Some(name.trim()))
        .map(|r| r.nome)
        .collect();
    out["rotinas"] = json!(rotinas);
    let _ = app.emit("agents-changed", ());
    Ok(out)
}

#[tauri::command]
async fn plugin_restore_agent(app: tauri::AppHandle, lixeira: String) -> Result<Value, String> {
    let out = editor_agentes::restore_agent(&plugin_dir()?, std::path::Path::new(&lixeira))?;
    let _ = app.emit("agents-changed", ());
    Ok(out)
}

/// `kind` é "agent" ou "skill".
#[tauri::command]
async fn plugin_create(app: tauri::AppHandle, kind: String, name: String, description: String, navegador: Option<String>) -> Result<Value, String> {
    let dir = plugin_dir()?;
    let out = match kind.as_str() {
        "agent" => editor_agentes::create_agent(&dir, name.trim(), &description, navegador.as_deref())?,
        "skill" => editor_agentes::create_skill(&dir, name.trim(), &description)?,
        _ => return Err(format!("tipo desconhecido: {kind}")),
    };
    let _ = app.emit("agents-changed", ());
    Ok(out)
}

/// A interface manda o layout a cada mudança; vira o salvamento automático.
#[tauri::command]
fn set_layout(app: State<'_, App>, layout: Value) {
    app.set_layout(layout);
}

#[derive(Debug, Serialize)]
struct SessionInfo {
    saved_at: u64,
    panes: usize,
    claude: usize,
    shells: usize,
}

#[tauri::command]
fn session_info(app: State<'_, App>) -> Option<SessionInfo> {
    if !app.restore_pending.load(Ordering::SeqCst) {
        return None;
    }
    let s = session::load()?;
    let claude = s.panes.iter().filter(|p| p.kind == Kind::Claude).count();
    Some(SessionInfo { saved_at: s.saved_at, panes: s.panes.len(), claude, shells: s.panes.len() - claude })
}

#[derive(Debug, Serialize)]
struct Restored {
    panes: Vec<PaneView>,
    layout: Option<Value>,
    skipped: Vec<String>,
}

/// Reabre os painéis da sessão salva. Claude volta com `--resume`; shell
/// volta com a tela de antes e um separador.
#[tauri::command]
async fn restore_session(app: State<'_, App>) -> Result<Restored, String> {
    let saved = session::load().ok_or("não há sessão salva")?;
    let mut map = HashMap::new();
    let mut panes = Vec::new();
    let mut skipped = Vec::new();
    for p in saved.panes {
        if !p.cwd.is_dir() {
            skipped.push(format!("{}: a pasta não existe mais", p.cwd.display()));
            continue;
        }
        let history = match (&p.kind, &p.history_file) {
            (Kind::Shell, Some(f)) => {
                let mut h = session::history(f);
                if !h.is_empty() {
                    // Sai de tela alternativa (vim, less...) e zera cores antes
                    // do shell novo, para a tela antiga não "vazar". ?1047, não
                    // ?1049: este também restaura o cursor salvo, e o separador
                    // seria escrito por cima do conteúdo antigo.
                    h.extend_from_slice("\x1b[?1047l\x1b[0m\r\n\x1b[2m── sessão anterior restaurada ──\x1b[0m\r\n".as_bytes());
                }
                h
            }
            _ => vec![],
        };
        let req = SpawnRequest {
            kind: p.kind,
            shell: p.shell.clone(),
            cwd: p.cwd.clone(),
            origin: p.origin,
            name: p.name.clone(),
            task: p.task.clone(),
            branch: p.branch.clone(),
            permission_mode: p.permission_mode.clone(),
            agent: p.agent.clone(),
            // Painéis restaurados são os do usuário no grid (agentes aninhados
            // do MCP são efêmeros e não entram na sessão salva).
            nested: false,
            resume: p.claude_session.clone(),
            history,
            extra_args: vec![],
        };
        match app.spawn(req) {
            Ok(view) => {
                map.insert(p.old_id, view.meta.id);
                panes.push(view);
            }
            Err(e) => skipped.push(format!("{}: {e}", p.cwd.display())),
        }
    }
    let layout = saved.layout.as_ref().and_then(|l| session::remap_layout(l, &map));
    app.restore_pending.store(false, Ordering::SeqCst);
    let _ = session::discard();
    app.autosave();
    Ok(Restored { panes, layout, skipped })
}

#[tauri::command]
fn discard_session(app: State<'_, App>) -> Result<(), String> {
    app.restore_pending.store(false, Ordering::SeqCst);
    session::discard().map_err(|e| e.to_string())
}

static SAVED_ON_EXIT: AtomicBool = AtomicBool::new(false);

/// Salva a sessão uma vez só, por qualquer caminho de saída.
pub(crate) fn save_session_once(handle: &AppHandle) {
    if !SAVED_ON_EXIT.swap(true, Ordering::SeqCst) {
        handle.state::<App>().save_final();
    }
}

fn save_and_exit(handle: &AppHandle) {
    save_session_once(handle);
    handle.exit(0);
}

/// A versão nova achada na última consulta, para "Atualizar agora" não
/// consultar de novo.
#[derive(Default)]
struct PendingUpdate(Mutex<Option<tauri_plugin_updater::Update>>);

/// Consulta a release mais nova. Com o aviso adiado, nem consulta.
#[tauri::command]
async fn update_check(handle: AppHandle, pending: State<'_, PendingUpdate>) -> Result<Value, String> {
    // Só no build de teste: finge uma versão nova lida de um arquivo (o E2E
    // confere o destaque da barra sem depender de uma release de verdade).
    #[cfg(debug_assertions)]
    if let Some(v) = std::env::var_os("COLMEIA_FAKE_UPDATE_FILE").and_then(|f| std::fs::read_to_string(f).ok()) {
        return Ok(json!({ "state": "available", "version": v.trim(), "current": env!("CARGO_PKG_VERSION"), "auto": false }));
    }
    let found = atualizacao::procurar(&handle).await?;
    // Adiada: o aviso não abre, mas a barra mostra a versão nova.
    let out = match (&found, atualizacao::adiada_agora()) {
        (Some(u), Some(until)) => json!({ "state": "snoozed", "until": until, "version": u.version, "current": u.current_version }),
        (None, Some(until)) => json!({ "state": "snoozed", "until": until }),
        // Atualizar sozinho só na versão instalada: a de teste (debug) só avisa,
        // senão trocaria o Colmeia instalado da máquina.
        (Some(u), None) => json!({
            "state": "available", "version": u.version, "current": u.current_version,
            "auto": !cfg!(debug_assertions) && std::env::var_os("COLMEIA_NO_AUTO_UPDATE").is_none(),
        }),
        (None, None) => json!({ "state": "none" }),
    };
    *pending.0.lock().unwrap() = found;
    Ok(out)
}

/// "Atualizar depois": o aviso volta em 3 horas.
#[tauri::command]
fn update_later(pending: State<'_, PendingUpdate>) -> Result<u64, String> {
    *pending.0.lock().unwrap() = None;
    atualizacao::adiar()
}

/// "Atualizar agora": baixa, confere a assinatura e roda o instalador, que
/// fecha o Colmeia e o abre de novo na versão nova. Com agentes trabalhando
/// ou esperando, só segue com `force`.
#[tauri::command]
async fn update_now(handle: AppHandle, pending: State<'_, PendingUpdate>, force: bool) -> Result<Value, String> {
    let (working, waiting) = handle.state::<App>().busy_counts();
    if !force && working + waiting > 0 {
        return Ok(json!({ "busy": { "working": working, "waiting": waiting } }));
    }
    let cached = pending.0.lock().unwrap().take();
    let update = match cached {
        Some(u) => u,
        None => atualizacao::procurar(&handle).await?.ok_or("já está na versão mais nova")?,
    };
    // Só para testes: baixa e confere a assinatura sem instalar (instalar
    // fecharia o Colmeia de verdade da máquina).
    if std::env::var_os("COLMEIA_UPDATE_NO_INSTALL").is_some() {
        let bytes = update.download(|_, _| {}, || {}).await.map_err(|e| format!("download: {e}"))?;
        return Ok(json!({ "downloaded": bytes.len(), "version": update.version }));
    }
    atualizacao::marcar_inicio(&update.current_version, &update.version);
    // Sem prefixo: o aviso já mostra "Não foi possível atualizar: <erro>".
    update.download_and_install(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
    // No Windows o instalador fecha o app e o abre de novo. No Linux o
    // `dpkg -i` troca os arquivos com o app aberto e nada o reabre: a saída
    // normal (RunEvent::Exit salva a sessão e apaga o socket) e o reinício
    // ficam com o Tauri.
    #[cfg(not(windows))]
    handle.request_restart();
    Ok(json!({ "installed": update.version }))
}

/// Uso do plano (sessão de 5 h e semana). `refresh` pergunta ao Claude Code agora.
#[tauri::command]
async fn plan_usage(refresh: bool) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || if refresh { uso_plano::refresh() } else { Ok(uso_plano::load()) })
        .await
        .map_err(|e| e.to_string())?
}

/// Depois de atualizar: de qual versão veio e quanto tempo levou.
#[tauri::command]
fn update_finished() -> Option<Value> {
    atualizacao::terminada(env!("CARGO_PKG_VERSION"))
}

/// O usuário confirmou fechar com agentes trabalhando.
#[tauri::command]
fn confirm_quit(handle: AppHandle) {
    save_and_exit(&handle);
}

/// Argumentos padrão que o wry dá ao WebView2 quando o app não passa nenhum.
const WEBVIEW_DEFAULT_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

/// Argumentos do WebView2 com os de `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`
/// somados (ex.: a porta de depuração que o msedgedriver pede nos testes).
/// Sem isto, numa versão do WebView2 os argumentos do app substituem os da
/// variável e a porta nunca abre (visto no runner do GitHub, WebView2 154;
/// no 155 local os dois se somavam). None: os padrões do wry, como antes.
/// Todas as janelas recebem o mesmo valor: o WebView2 recusa criar janelas
/// com argumentos diferentes na mesma pasta de dados.
fn webview_args(env: Option<String>) -> Option<String> {
    env.map(|e| e.trim().to_string()).filter(|e| !e.is_empty()).map(|e| format!("{WEBVIEW_DEFAULT_ARGS} {e}"))
}

fn popout_label(id: u64) -> String {
    format!("pane-{id}")
}

/// Destaca o painel numa janela própria. O processo continua o mesmo: a
/// janela nova faz attach e recebe o histórico.
#[tauri::command]
async fn popout_pane(handle: AppHandle, id: u64) -> Result<(), String> {
    let app = handle.state::<App>();
    let view = app.view(id).ok_or_else(|| format!("painel {id} não existe"))?;
    let label = popout_label(id);
    if let Some(w) = handle.get_webview_window(&label) {
        return w.set_focus().map_err(|e| e.to_string());
    }
    let builder = WebviewWindowBuilder::new(&handle, &label, WebviewUrl::App(format!("index.html?pane={id}").into()))
        // Sem isso o Windows intercepta arrastar-e-soltar (para arquivos) e
        // o arrastar de abas do HTML para de funcionar.
        .disable_drag_drop_handler()
        .title(format!("{} — Colmeia", view.meta.title))
        .inner_size(900.0, 560.0)
        .min_inner_size(360.0, 220.0);
    let builder = match webview_args(std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok()) {
        Some(args) => builder.additional_browser_args(&args),
        None => builder,
    };
    builder.build().map_err(|e| format!("não foi possível abrir a janela: {e}"))?;
    let _ = handle.emit("pane-popped", id);
    Ok(())
}

/// Devolve o painel ao grid fechando a janela dele (o evento de janela
/// destruída avisa a principal).
#[tauri::command]
fn dock_pane(handle: AppHandle, id: u64) -> Result<(), String> {
    match handle.get_webview_window(&popout_label(id)) {
        Some(w) => w.destroy().map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// Comandos do painel do navegador (assumir, devolver, pausar, parar) à
/// espera de cada navegador vir buscar.
#[derive(Default)]
struct Navegadores(Mutex<HashMap<String, Vec<Value>>>);

#[tauri::command]
fn navegador_comando(nav: State<'_, Navegadores>, id: String, comando: String) -> Result<(), String> {
    if !["assumir", "devolver", "pausar", "parar", "janela"].contains(&comando.as_str()) {
        return Err(format!("comando desconhecido: {comando}"));
    }
    nav.0.lock().expect("navegadores").entry(id).or_default().push(json!(comando));
    Ok(())
}

/// Mouse e teclado do usuário na janelinha. Não é gravado em lugar nenhum
/// (pode ser uma senha): espera na memória o navegador vir buscar.
#[tauri::command]
fn navegador_entrada(nav: State<'_, Navegadores>, id: String, entrada: Value) -> Result<(), String> {
    let mut g = nav.0.lock().expect("navegadores");
    let fila = g.entry(id).or_default();
    if !entrada.is_object() || fila.len() >= 500 {
        return Err("o navegador não está respondendo".into());
    }
    fila.push(entrada);
    Ok(())
}

/// Atende o socket de controle: hooks dos painéis e ferramentas do MCP.
fn control_handler(handle: AppHandle) -> control::Handler {
    Arc::new(move |req: Value| {
        let app = handle.state::<App>();
        match req["op"].as_str() {
            Some("hook") => {
                let id = req["pane"].as_u64().ok_or("pane ausente")?;
                if let Some(sid) = req["event"]["session_id"].as_str() {
                    app.set_claude_session(id, sid);
                }
                if matches!(req["event"]["hook_event_name"].as_str(), Some("UserPromptSubmit" | "Stop")) {
                    app.touch_history(id, req["event"]["transcript_path"].as_str());
                }
                let Some(ev) = HookEvent::from_hook_json(&req["event"]) else { return Ok(json!({ "ignored": true })) };
                let status = app.mgr.apply_hook(id.into(), &ev).map_err(|e| e.to_string())?;
                Ok(json!({ "status": status }))
            }
            Some("tool") => {
                let name = req["name"].as_str().ok_or("name ausente")?;
                let cwd = req["cwd"].as_str().unwrap_or("/");
                let in_agent = req["in_agent"].as_bool().unwrap_or(false);
                agents::handle(&app, name, req["args"].clone(), cwd, in_agent)
            }
            Some("focus") => {
                if let Some(w) = handle.get_webview_window("main") {
                    let _ = w.unminimize();
                    let _ = w.set_focus();
                }
                Ok(json!({}))
            }
            // O navegador de um agente: a tela vai para o painel e os cliques
            // do usuário nele voltam na resposta.
            Some("navegador") => {
                let id = req["id"].as_str().ok_or("id ausente")?.to_string();
                let comandos = handle.state::<Navegadores>().0.lock().expect("navegadores").remove(&id).unwrap_or_default();
                let _ = handle.emit("navegador", &req);
                Ok(json!({ "comandos": comandos }))
            }
            Some("ping") => Ok(json!({ "app": "colmeia", "version": env!("CARGO_PKG_VERSION") })),
            // Uma rotina terminou (o executor roda fora do app): a tela
            // atualiza e avisa.
            Some("routine") => {
                let _ = handle.emit("routine-finished", req["run"].clone());
                Ok(json!({}))
            }
            other => Err(format!("operação desconhecida: {other:?}")),
        }
    })
}

pub(crate) fn write_private(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    opts.mode(0o600);
    opts.open(path)?.write_all(contents)
}

/// Contexto do app, com os argumentos do WebView2 da janela principal
/// (`webview_args`).
fn context() -> tauri::Context<tauri::Wry> {
    let mut ctx = tauri::generate_context!();
    if let Some(args) = webview_args(std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok()) {
        for w in ctx.config_mut().app.windows.iter_mut() {
            w.additional_browser_args = Some(args.clone());
        }
    }
    ctx
}

pub fn run() {
    // Git instalado fora do PATH: o Claude Code aberto daqui precisa dele.
    boas_vindas::ensure_git_on_path();
    let base = control::endpoint().expect("canal de controle do Colmeia");
    // Cada janela do Colmeia é um processo com o seu canal (1, 2, ...).
    let (listener, socket, window_no) = match control::bind_first_free(&base) {
        Ok(found) => found,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            // Todas as janelas ocupadas: traz a primeira para frente.
            let _ = control::request(&base, &json!({ "op": "focus" }), Duration::from_secs(2));
            eprintln!("Colmeia: {e}; janela 1 trazida para frente.");
            return;
        }
        Err(e) => panic!("não foi possível abrir o canal de controle {base}: {e}"),
    };
    let hooks = paths::hooks_settings_path().expect("pasta de execução do Colmeia");
    let settings = serde_json::to_vec_pretty(&hook_cli::settings_json(&exe_path())).expect("json");
    write_private(&hooks, &settings).expect("arquivo de hooks");

    #[cfg(unix)]
    let socket_cleanup = socket.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(PendingUpdate::default())
        .manage(chat::Chats::default())
        .setup(move |tauri_app| {
            let handle = tauri_app.handle().clone();
            let emitter = handle.clone();
            // O ouvinte roda sob a trava do painel: só pode repassar, sem
            // esperar nada. `emit` não bloqueia; APIs de janela podem
            // esperar a thread principal, então vão para outra thread.
            let mgr = Arc::new(PaneManager::with_status_listener(Arc::new(move |id, status: &Status| {
                let _ = emitter.emit("pane-status", StatusEvent { id: id.0, status: status.clone() });
                if matches!(status, Status::NeedsYou { .. }) {
                    let handle = emitter.clone();
                    std::thread::spawn(move || {
                        if let Some(w) = handle.get_webview_window("main") {
                            let _ = w.request_user_attention(Some(UserAttentionType::Informational));
                        }
                    });
                }
            })));
            // Agente novo na pasta aparece na barra sozinho.
            let watcher = handle.clone();
            meus_agentes::watch(move || {
                let _ = watcher.emit("agents-changed", ());
            });
            tauri_app.manage(Navegadores::default());
            tauri_app.manage(App::new(mgr, handle.clone(), socket.clone(), window_no));
            // Reaplica o modo de janela salvo (sobrevive à atualização).
            if let Some(w) = handle.get_webview_window("main") {
                janela::apply(&w, &janela::read_mode());
            }
            control::serve(listener, control_handler(handle));
            // As tarefas do Agendador apontam para o executável que as criou.
            std::thread::spawn(rotinas::sync_schedule);
            Ok(())
        })
        .on_window_event(|window, event| {
            let label = window.label();
            match event {
                // Fechar a janela principal fecha o app inteiro (e as janelas
                // destacadas), salvando a sessão. Com agentes trabalhando ou
                // esperando, pergunta antes.
                WindowEvent::CloseRequested { api, .. } if label == "main" => {
                    api.prevent_close();
                    let handle = window.app_handle();
                    let (working, waiting) = handle.state::<App>().busy_counts();
                    if working + waiting == 0 {
                        save_and_exit(handle);
                    } else {
                        let _ = handle.emit("confirm-close", json!({ "working": working, "waiting": waiting }));
                    }
                }
                WindowEvent::Destroyed => {
                    if let Some(id) = label.strip_prefix("pane-").and_then(|s| s.parse::<u64>().ok()) {
                        if window.app_handle().state::<App>().view(id).is_some() {
                            let _ = window.app_handle().emit("pane-docked", id);
                        }
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            default_cwd,
            list_shells,
            spawn_pane,
            attach_pane,
            write_pane,
            send_line,
            resize_pane,
            close_pane,
            pane_view,
            list_panes,
            mcp_status,
            mcp_connect,
            mcp_auto_allowed,
            mcp_disconnect,
            app_info,
            popout_pane,
            dock_pane,
            set_layout,
            session_info,
            restore_session,
            discard_session,
            confirm_quit,
            agent_history,
            resume_history,
            forget_history,
            rename_history,
            pin_history,
            cost_summary,
            routines_list,
            routine_save,
            routine_delete,
            routines_cancel_agent,
            routine_run,
            routine_state,
            routine_state_reset,
            memory_add,
            voice_typing,
            teach_preview,
            setup_status,
            create_agents_dir,
            notify,
            plugin_files,
            plugin_read,
            plugin_write,
            plugin_create,
            plugin_delete_agent,
            install_claude,
            plugin_restore_agent,
            my_agents,
            scan_agents_dir,
            prepare_agents_dir,
            set_agents_dir,
            window_mode,
            set_window_mode,
            backup_status,
            backup_setup_github,
            backup_now,
            backup_set_enabled,
            backup_change_password,
            backup_disconnect,
            backup_restore,
            update_check,
            update_later,
            update_now,
            update_finished,
            plan_usage,
            chat_start,
            chat_transcript,
            chat_resume,
            chat_set,
            chat_export,
            chat_commands,
            chat_send,
            save_image,
            save_attachment,
            chat_permission,
            chat_interrupt,
            chat_close,
            pane_to_chat,
            dirs_exist,
            navegador_comando,
            navegador_entrada,
            open_url
        ])
        .build(context())
        .expect("falha ao iniciar o Colmeia")
        .run(move |handle, event| {
            #[cfg(unix)]
            let socket_for_exit = socket_cleanup.clone();
            if let tauri::RunEvent::Exit = event {
                // Saída por outro caminho (ex.: fim da sessão do desktop).
                save_session_once(handle);
                // Os Claudes do chat são processos filhos: não ficam órfãos.
                handle.state::<chat::Chats>().close_all();
                // Socket Unix é um arquivo; o pipe do Windows some sozinho.
                #[cfg(unix)]
                let _ = fs::remove_file(&socket_for_exit);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argumentos_do_webview2_somam_a_variavel_aos_padroes() {
        assert_eq!(webview_args(None), None, "sem variável: os padrões do wry, como antes");
        assert_eq!(webview_args(Some("   ".into())), None);
        let a = webview_args(Some(" --remote-debugging-port=0 ".into())).unwrap();
        assert!(a.starts_with(WEBVIEW_DEFAULT_ARGS), "mantém os padrões (menu mini, SmartScreen): {a}");
        assert!(a.ends_with(" --remote-debugging-port=0"), "{a}");
    }

    #[test]
    fn link_do_chat_so_http_sem_caracteres_de_shell() {
        assert!(valid_url("https://docs.claude.com/pt/x?a=1&b=2#c"));
        assert!(valid_url("http://localhost:3000/"));
        for bad in ["file:///C:/Windows", "javascript:alert(1)", "https://x.com/a b", "https://x.com/\"&calc", "https://x.com/|x", "ftp://x"] {
            assert!(!valid_url(bad), "{bad}");
        }
    }

    #[test]
    fn mensagem_da_tela_inicial_vira_primeira_instrucao_so_do_claude() {
        let (task, args) = initial_prompt(Kind::Claude, Some("  -rf /tmp e mais  ".into()));
        assert_eq!(task.as_deref(), Some("-rf /tmp e mais"));
        // `--` antes: texto que começa com "-" não vira opção do claude.
        assert_eq!(args, vec!["--".to_string(), "-rf /tmp e mais".to_string()]);
        assert_eq!(initial_prompt(Kind::Claude, Some("   ".into())), (None, vec![]));
        assert_eq!(initial_prompt(Kind::Claude, None), (None, vec![]));
        assert_eq!(initial_prompt(Kind::Shell, Some("ls".into())), (None, vec![]));
    }
}
