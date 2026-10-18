mod agents;
mod app;
mod auditlog;
mod avisos;
mod azure;
mod cli;
mod connect;
mod control;
mod credscan;
mod explorer;
mod hook_cli;
mod k8s;
mod kube;
mod mcp;
mod paths;
mod pdf;
mod playbooks;
mod policy;
mod report;
mod session;

use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use colmeia_core::{HookEvent, PaneEvent, PaneManager, Status};
use serde::Serialize;
use serde_json::{json, Value};
use tauri::ipc::{Channel, InvokeResponseBody, Response};
use tauri::{AppHandle, Emitter, Manager, State, UserAttentionType, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use app::{installed_shells, App, Kind, Origin, PaneView, SpawnRequest};
use policy::{Env, KubeBinding, Profile};

pub use cli::{run as cli_main, ERROR as CLI_ERROR};
pub use hook_cli::run as hook_main;
pub use mcp::run as mcp_main;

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

/// Cluster pedido pela interface: o ambiente vem da classificação, nunca
/// de quem pede.
#[derive(Debug, serde::Deserialize)]
struct KubeRequest {
    context: String,
    profile: Option<Profile>,
}

fn bind_kube(req: Option<KubeRequest>) -> Result<Option<KubeBinding>, String> {
    req.map(|k| policy::resolve(&k.context, k.profile, &policy::load_environments())).transpose()
}

// async: achar o `claude` pode esperar o atualizador dele por até ~3 s.
#[tauri::command]
async fn spawn_pane(
    app: State<'_, App>,
    kind: Kind,
    shell: Option<String>,
    cwd: String,
    kube: Option<KubeRequest>,
) -> Result<PaneView, String> {
    let kube = bind_kube(kube)?;
    app.spawn(SpawnRequest {
        kind,
        shell,
        cwd: PathBuf::from(cwd),
        origin: Origin::User,
        name: None,
        task: None,
        branch: None,
        permission_mode: None,
        resume: None,
        history: vec![],
        extra_args: vec![],
        kube,
        azure: None,
        orchestrator: false,
        agent_budget: 0,
    })
}

/// Abre um playbook: um Claude orquestrador com o trabalho descrito, sem
/// acesso direto ao cluster (ver `playbooks.rs`).
#[tauri::command]
async fn run_playbook(app: State<'_, App>, playbook: playbooks::Playbook, context: String, cwd: String) -> Result<PaneView, String> {
    // Azure: a assinatura padrão do `az`, conferida agora (login vencido
    // aparece aqui, antes de abrir o orquestrador). Sem cluster.
    let (target, label, env, other) = if playbook == playbooks::Playbook::Azure {
        let (id, name) = azure::subscription(&azure::Az::find()?, None)?;
        (id, name, Env::Prod, None)
    } else {
        let program = kube::kubectl()?;
        for c in playbook.contexts(&context) {
            kube::require_context(&program, c)?;
        }
        let envs = policy::load_environments();
        let other = match &playbook {
            playbooks::Playbook::Comparar { outro } if outro == &context => return Err("escolha dois contextos diferentes para comparar".into()),
            playbooks::Playbook::Comparar { outro } => Some(policy::env_of(outro, &envs)),
            _ => None,
        };
        let env = policy::env_of(&context, &envs);
        (context.clone(), context, env, other)
    };
    let prompt = playbooks::prompt(&playbook, &target, env, other);
    let view = app.spawn(SpawnRequest {
        kind: Kind::Claude,
        shell: None,
        cwd: PathBuf::from(cwd),
        origin: Origin::User,
        name: Some(format!("{} · {label}", playbook.name())),
        task: Some(prompt.clone()),
        branch: None,
        permission_mode: None,
        resume: None,
        history: vec![],
        extra_args: vec!["--".into(), prompt],
        kube: None,
        azure: None,
        orchestrator: true,
        agent_budget: playbook.max_agents(),
    })?;
    Ok(view)
}

#[derive(Debug, Serialize)]
struct ContextInfo {
    name: String,
    env: Env,
    /// O usuário escolheu o ambiente (senão veio do nome).
    chosen: bool,
    default_profile: Profile,
    profiles: Vec<Profile>,
}

#[derive(Debug, Serialize)]
struct Contexts {
    contexts: Vec<ContextInfo>,
    /// Por que não há lista (kubectl ausente, kubeconfig inválido...).
    error: Option<String>,
}

/// Contextos do kubeconfig com o ambiente de cada um.
#[tauri::command]
async fn kube_contexts() -> Contexts {
    let envs = policy::load_environments();
    match kube::kubectl().and_then(|k| kube::contexts(&k)) {
        Ok(names) => Contexts {
            contexts: names
                .into_iter()
                .map(|name| {
                    let env = policy::env_of(&name, &envs);
                    ContextInfo {
                        chosen: envs.contextos.contains_key(&name),
                        default_profile: env.default_profile(),
                        profiles: Profile::ALL.into_iter().filter(|p| env.allows(*p)).collect(),
                        name,
                        env,
                    }
                })
                .collect(),
            error: None,
        },
        Err(e) => Contexts { contexts: vec![], error: Some(e) },
    }
}

/// O usuário reclassifica um contexto (ex.: um nome sem "prod" que é PROD).
#[tauri::command]
fn set_context_env(context: String, env: Env) -> Result<(), String> {
    policy::save_environment(&context, env).map_err(|e| e.to_string())
}

/// Pasta do registro de auditoria (a interface abre no gerenciador de
/// arquivos).
#[tauri::command]
fn open_audit_dir() -> Result<String, String> {
    let dir = auditlog::dir().map_err(|e| e.to_string())?;
    explorer::open_folder(&dir)?;
    Ok(dir.display().to_string())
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

#[tauri::command]
async fn mcp_connect() -> Result<connect::McpStatus, String> {
    connect::connect(&exe_path())
}

#[tauri::command]
async fn mcp_disconnect() -> Result<connect::McpStatus, String> {
    connect::disconnect(&exe_path())
}

/// Login que a auditoria e os agentes do Azure usam: o só leitura do
/// Colmeia, se configurado. Só olha a pasta (não chama o `az`).
#[tauri::command]
fn azure_login() -> Value {
    json!({ "dedicado": azure::reader_login().is_some() })
}

#[tauri::command]
fn app_info() -> Value {
    json!({ "version": env!("CARGO_PKG_VERSION"), "exe": exe_path() })
}

#[tauri::command]
async fn list_dir(root: String, path: String) -> Result<explorer::Listing, String> {
    explorer::list(&root, &path)
}

/// Abre o arquivo no editor externo; devolve o nome do editor usado.
#[tauri::command]
async fn open_in_editor(root: String, path: String) -> Result<String, String> {
    explorer::open_in_editor(&root, &path)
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
        // O binding é resolvido de novo: se o contexto foi reclassificado
        // como PROD desde então, o perfil antigo não vale mais.
        let kube = match &p.kube {
            Some(k) => match policy::resolve(&k.context, Some(k.profile), &policy::load_environments())
                .or_else(|_| policy::resolve(&k.context, None, &policy::load_environments()))
            {
                Ok(b) => Some(b),
                Err(e) => {
                    skipped.push(format!("{}: {e}", p.cwd.display()));
                    continue;
                }
            },
            None => None,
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
            resume: p.claude_session.clone(),
            history,
            extra_args: vec![],
            kube,
            // Assinatura gravada; o painel volta sempre em leitura.
            azure: p.azure.clone(),
            orchestrator: p.orchestrator,
            // Um orquestrador retomado já abriu os agentes dele.
            agent_budget: 0,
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

fn save_and_exit(handle: &AppHandle) {
    if !SAVED_ON_EXIT.swap(true, Ordering::SeqCst) {
        handle.state::<App>().save_final();
    }
    handle.exit(0);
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
                let Some(ev) = HookEvent::from_hook_json(&req["event"]) else { return Ok(json!({ "ignored": true })) };
                let status = app.mgr.apply_hook(id.into(), &ev).map_err(|e| e.to_string())?;
                Ok(json!({ "status": status }))
            }
            Some("tool") => {
                let name = req["name"].as_str().ok_or("name ausente")?;
                let cwd = req["cwd"].as_str().unwrap_or("/");
                agents::handle(&app, name, req["args"].clone(), cwd, &req["caller"])
            }
            Some("focus") => {
                if let Some(w) = handle.get_webview_window("main") {
                    let _ = w.unminimize();
                    let _ = w.set_focus();
                }
                Ok(json!({}))
            }
            Some("ping") => Ok(json!({ "app": "colmeia", "version": env!("CARGO_PKG_VERSION") })),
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
    let socket = control::endpoint().expect("canal de controle do Colmeia");
    let listener = match control::bind(&socket) {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            // Já existe um Colmeia aberto: traz a janela dele para frente.
            let _ = control::request(&socket, &json!({ "op": "focus" }), Duration::from_secs(2));
            eprintln!("Colmeia já está aberto; janela existente trazida para frente.");
            return;
        }
        Err(e) => panic!("não foi possível abrir o canal de controle {socket}: {e}"),
    };
    // Um arquivo de settings sem perfil e um por perfil de cluster.
    for profile in std::iter::once(None).chain(Profile::ALL.into_iter().map(Some)) {
        let path = paths::hooks_settings_path(profile).expect("pasta de execução do Colmeia");
        let settings = serde_json::to_vec_pretty(&hook_cli::settings_json(&exe_path(), profile)).expect("json");
        write_private(&path, &settings).expect("arquivo de hooks");
    }
    // Orquestrador de playbook: settings sem shell/edição e MCP só do Colmeia.
    let orchestrator = [
        (paths::orchestrator_settings_path(), hook_cli::orchestrator_settings_json(&exe_path())),
        (paths::mcp_config_path(), hook_cli::mcp_config_json(&exe_path())),
    ];
    for (path, json) in orchestrator {
        let path = path.expect("pasta de execução do Colmeia");
        write_private(&path, &serde_json::to_vec_pretty(&json).expect("json")).expect("arquivo do orquestrador");
    }
    kube::clean(kube::Clean::Stale);

    #[cfg(unix)]
    let socket_cleanup = socket.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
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
            tauri_app.manage(App::new(mgr, handle.clone(), socket.clone()));
            control::serve(listener, control_handler(handle));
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
            mcp_disconnect,
            app_info,
            azure_login,
            popout_pane,
            dock_pane,
            set_layout,
            session_info,
            restore_session,
            discard_session,
            confirm_quit,
            list_dir,
            open_in_editor,
            kube_contexts,
            set_context_env,
            open_audit_dir,
            run_playbook
        ])
        .build(context())
        .expect("falha ao iniciar o Colmeia")
        .run(move |handle, event| {
            #[cfg(unix)]
            let socket_for_exit = socket_cleanup.clone();
            if let tauri::RunEvent::Exit = event {
                // Saída por outro caminho (ex.: fim da sessão do desktop).
                if !SAVED_ON_EXIT.swap(true, Ordering::SeqCst) {
                    handle.state::<App>().save_final();
                }
                kube::clean(kube::Clean::Mine);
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
}
