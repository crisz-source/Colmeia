use std::env;
use std::path::PathBuf;
use std::sync::Arc;

use colmeia_core::{resolve_program, PaneEvent, PaneId, PaneManager, SpawnSpec};
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::State;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Agent {
    Shell,
    Claude,
}

#[derive(Debug, Clone, Serialize)]
struct ExitInfo {
    code: u32,
    signal: Option<String>,
}

fn home() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

fn program_for(agent: &Agent) -> Result<PathBuf, String> {
    let path = env::var("PATH").ok();
    let name = match agent {
        Agent::Shell => env::var("SHELL").unwrap_or_else(|_| "/bin/bash".into()),
        Agent::Claude => "claude".into(),
    };
    resolve_program(&name, path.as_deref(), home().as_deref()).map_err(|e| e.to_string())
}

#[tauri::command]
fn default_cwd() -> String {
    home().unwrap_or_else(|| "/".into()).display().to_string()
}

#[tauri::command]
fn spawn_pane(
    mgr: State<'_, PaneManager>,
    agent: Agent,
    cwd: String,
    rows: u16,
    cols: u16,
    on_output: Channel<InvokeResponseBody>,
    on_exit: Channel<ExitInfo>,
) -> Result<u64, String> {
    let spec = SpawnSpec {
        program: program_for(&agent)?,
        args: vec![],
        cwd: cwd.into(),
        env: vec![],
        rows,
        cols,
    };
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
        .manage(PaneManager::new())
        .invoke_handler(tauri::generate_handler![default_cwd, spawn_pane, write_pane, resize_pane, close_pane])
        .run(tauri::generate_context!())
        .expect("falha ao iniciar o Colmeia");
}
