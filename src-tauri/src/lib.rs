use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use colmeia_core::{parse_shells, resolve_program, PaneEvent, PaneId, PaneManager, Shell, SpawnSpec};
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::State;

/// O que roda dentro do painel.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Launch {
    Shell,
    Claude,
    /// Comando livre, rodado pelo shell escolhido como shell de login
    /// interativo, para carregar o PATH do usuário (nvm etc.).
    Custom { command: String },
}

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

fn home() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

fn installed_shells() -> Vec<Shell> {
    parse_shells(&fs::read_to_string("/etc/shells").unwrap_or_default())
}

/// Só aceita shells listados em /etc/shells: o frontend não pode mandar o
/// backend executar um caminho qualquer como "shell".
fn validate_shell(path: &str) -> Result<PathBuf, String> {
    installed_shells()
        .into_iter()
        .find(|s| s.path == Path::new(path))
        .map(|s| s.path)
        .ok_or_else(|| format!("shell '{path}' não está entre os shells instalados (/etc/shells)"))
}

fn command_for(launch: Launch, shell: PathBuf) -> Result<(PathBuf, Vec<String>), String> {
    Ok(match launch {
        Launch::Shell => (shell, vec![]),
        Launch::Claude => {
            let path = env::var("PATH").ok();
            let claude = resolve_program("claude", path.as_deref(), home().as_deref()).map_err(|e| e.to_string())?;
            (claude, vec![])
        }
        Launch::Custom { command } => {
            let command = command.trim();
            if command.is_empty() {
                return Err("comando personalizado vazio".into());
            }
            (shell, ["-l", "-i", "-c", command].map(String::from).to_vec())
        }
    })
}

#[tauri::command]
fn default_cwd() -> String {
    home().unwrap_or_else(|| "/".into()).display().to_string()
}

#[tauri::command]
fn list_shells() -> Shells {
    let shells = installed_shells();
    let user = env::var("SHELL").ok();
    let default = user
        .filter(|u| shells.iter().any(|s| s.path == Path::new(u)))
        .or_else(|| shells.first().map(|s| s.path.display().to_string()));
    Shells {
        shells: shells.into_iter().map(|s| ShellInfo { name: s.name, path: s.path.display().to_string() }).collect(),
        default,
    }
}

#[tauri::command]
fn spawn_pane(
    mgr: State<'_, PaneManager>,
    launch: Launch,
    shell: String,
    cwd: String,
    rows: u16,
    cols: u16,
    on_output: Channel<InvokeResponseBody>,
    on_exit: Channel<ExitInfo>,
) -> Result<u64, String> {
    let (program, args) = command_for(launch, validate_shell(&shell)?)?;
    let spec = SpawnSpec { program, args, cwd: cwd.into(), env: vec![], rows, cols };
    // A saída vai como bytes crus (ArrayBuffer no JS): o xterm.js remonta
    // UTF-8 partido entre blocos, e JSON de números seria 4x maior.
    let sink = Arc::new(move |ev| match ev {
        PaneEvent::Output(bytes) => {
            let _ = on_output.send(InvokeResponseBody::Raw(bytes));
        }
        PaneEvent::Exited { code, signal } => {
            let _ = on_exit.send(ExitInfo { code, signal });
        }
    });
    mgr.spawn(spec, sink).map(|id| id.0).map_err(|e| e.to_string())
}

#[tauri::command]
fn write_pane(mgr: State<'_, PaneManager>, id: u64, data: String) -> Result<(), String> {
    mgr.write(PaneId(id), data.as_bytes()).map_err(|e| e.to_string())
}

#[tauri::command]
fn resize_pane(mgr: State<'_, PaneManager>, id: u64, rows: u16, cols: u16) -> Result<(), String> {
    mgr.resize(PaneId(id), rows, cols).map_err(|e| e.to_string())
}

#[tauri::command]
fn close_pane(mgr: State<'_, PaneManager>, id: u64) -> Result<(), String> {
    mgr.close(PaneId(id)).map_err(|e| e.to_string())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(PaneManager::new())
        .invoke_handler(tauri::generate_handler![
            default_cwd,
            list_shells,
            spawn_pane,
            write_pane,
            resize_pane,
            close_pane
        ])
        .run(tauri::generate_context!())
        .expect("falha ao iniciar o Colmeia");
}
