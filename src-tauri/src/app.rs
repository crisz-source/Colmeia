//! Estado do app: o gerenciador de PTYs do core mais o que a interface e o
//! MCP precisam saber de cada painel (título, origem, tarefa...).

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use colmeia_core::{parse_shells, resolve_program, PaneManager, SpawnSpec, Status};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

pub const MAX_PANES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Shell,
    Claude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// Aberto pelo usuário na interface.
    User,
    /// Aberto pelo MCP (spawn_agents).
    Agent,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaneMeta {
    pub id: u64,
    pub kind: Kind,
    pub origin: Origin,
    pub title: String,
    pub cwd: PathBuf,
    pub name: Option<String>,
    pub task: Option<String>,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaneView {
    #[serde(flatten)]
    pub meta: PaneMeta,
    pub status: Status,
}

pub struct SpawnRequest {
    pub kind: Kind,
    /// Shell escolhido na interface (validado contra /etc/shells).
    pub shell: Option<String>,
    pub cwd: PathBuf,
    pub origin: Origin,
    pub name: Option<String>,
    pub task: Option<String>,
    pub branch: Option<String>,
    pub extra_args: Vec<String>,
}

pub struct App {
    pub mgr: Arc<PaneManager>,
    panes: Mutex<HashMap<u64, PaneMeta>>,
    pub handle: AppHandle,
    pub socket: PathBuf,
    pub hooks_settings: PathBuf,
    // Serializa a reserva de vagas: dois spawn_agents simultâneos não
    // podem passar juntos do limite de 16.
    spawn_lock: Mutex<()>,
}

impl App {
    pub fn new(mgr: Arc<PaneManager>, handle: AppHandle, socket: PathBuf, hooks_settings: PathBuf) -> Self {
        Self { mgr, panes: Mutex::new(HashMap::new()), handle, socket, hooks_settings, spawn_lock: Mutex::new(()) }
    }

    pub fn free_slots(&self) -> usize {
        MAX_PANES.saturating_sub(self.panes.lock().expect("painéis").len())
    }

    pub fn spawn(&self, req: SpawnRequest) -> Result<PaneView, String> {
        let _guard = self.spawn_lock.lock().expect("spawn_lock");
        if self.free_slots() == 0 {
            return Err(format!("limite de {MAX_PANES} painéis atingido"));
        }
        let (program, mut args) = match req.kind {
            Kind::Shell => (validate_shell(req.shell.as_deref().unwrap_or_default())?, vec![]),
            Kind::Claude => (claude_program()?, vec!["--settings".to_string(), self.hooks_settings.display().to_string()]),
        };
        args.extend(req.extra_args);
        let spec = SpawnSpec {
            env: vec![
                ("COLMEIA_SOCKET".into(), self.socket.display().to_string()),
                ("PATH".into(), path_with_dir_of(&program)),
            ],
            program,
            args,
            cwd: req.cwd.clone(),
            rows: 24,
            cols: 80,
        };
        // A saída fica no histórico até a interface fazer attach.
        let id = self.mgr.spawn(spec, Arc::new(|_| {})).map_err(|e| e.to_string())?.0;
        let place = basename(&req.cwd);
        let what = match (&req.name, req.kind) {
            (Some(n), _) => n.clone(),
            (None, Kind::Claude) => "Claude".into(),
            (None, Kind::Shell) => req.shell.as_deref().map(|s| basename(Path::new(s))).unwrap_or_else(|| "shell".into()),
        };
        let meta = PaneMeta {
            id,
            kind: req.kind,
            origin: req.origin,
            title: format!("{what} · {place}"),
            cwd: req.cwd,
            name: req.name,
            task: req.task,
            branch: req.branch,
        };
        self.panes.lock().expect("painéis").insert(id, meta.clone());
        Ok(PaneView { meta, status: Status::Starting })
    }

    pub fn view(&self, id: u64) -> Option<PaneView> {
        let meta = self.panes.lock().expect("painéis").get(&id).cloned()?;
        let status = self.mgr.status(id.into()).ok()?;
        Some(PaneView { meta, status })
    }

    pub fn views(&self, origin: Option<Origin>) -> Vec<PaneView> {
        let mut ids: Vec<u64> = self
            .panes
            .lock()
            .expect("painéis")
            .values()
            .filter(|m| origin.is_none_or(|o| m.origin == o))
            .map(|m| m.id)
            .collect();
        ids.sort();
        ids.into_iter().filter_map(|id| self.view(id)).collect()
    }

    /// `announce`: avisa as janelas (fechamento pedido pelo MCP; quando é a
    /// interface que fecha, ela já sabe).
    pub fn close(&self, id: u64, announce: bool) -> Result<(), String> {
        self.panes.lock().expect("painéis").remove(&id);
        self.mgr.close(id.into()).map_err(|e| e.to_string())?;
        if announce {
            let _ = self.handle.emit("pane-closed", id);
        }
        Ok(())
    }

    /// Digita uma linha e aperta Enter. A pausa antes do Enter impede que a
    /// TUI do Claude trate texto + Enter como uma colagem só (que não envia).
    pub fn send_line(&self, id: u64, text: &str) -> Result<(), String> {
        self.mgr.write(id.into(), text.as_bytes()).map_err(|e| e.to_string())?;
        let mgr = Arc::clone(&self.mgr);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            let _ = mgr.write(id.into(), b"\r");
        });
        Ok(())
    }

    pub fn announce_created(&self, view: &PaneView) {
        let _ = self.handle.emit("pane-created", view);
    }
}

pub fn home() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

pub fn basename(p: &Path) -> String {
    if home().as_deref() == Some(p) {
        return "~".into();
    }
    p.file_name().and_then(|n| n.to_str()).map(str::to_owned).unwrap_or_else(|| p.display().to_string())
}

pub fn installed_shells() -> Vec<colmeia_core::Shell> {
    parse_shells(&fs::read_to_string("/etc/shells").unwrap_or_default())
}

/// Só aceita shells listados em /etc/shells: a interface não pode mandar o
/// backend executar um caminho qualquer como "shell".
fn validate_shell(path: &str) -> Result<PathBuf, String> {
    installed_shells()
        .into_iter()
        .find(|s| s.path == Path::new(path))
        .map(|s| s.path)
        .ok_or_else(|| format!("shell '{path}' não está entre os shells instalados (/etc/shells)"))
}

/// `COLMEIA_CLAUDE_BIN` troca o Claude real por outro programa: usado nos
/// testes com um Claude simulado, que não gasta cota.
pub fn claude_program() -> Result<PathBuf, String> {
    if let Some(p) = env::var_os("COLMEIA_CLAUDE_BIN") {
        return Ok(PathBuf::from(p));
    }
    let path = env::var("PATH").ok();
    // O atualizador automático do Claude Code reinstala o pacote renomeando
    // a pasta: por um instante o link `claude` aponta para o vazio. Novas
    // tentativas cobrem essa janela (visto em teste: problema 4 da F3).
    let mut last = None;
    for _ in 0..CLAUDE_LOOKUP_ATTEMPTS {
        match resolve_program("claude", path.as_deref(), home().as_deref()) {
            Ok(p) => return Ok(p),
            Err(e) => last = Some(e),
        }
        thread::sleep(Duration::from_millis(300));
    }
    Err(format!(
        "{} (se o Claude Code estiver se atualizando, tente de novo em instantes)",
        last.map(|e| e.to_string()).unwrap_or_default()
    ))
}

const CLAUDE_LOOKUP_ATTEMPTS: u32 = 10;

/// PATH atual com a pasta de `program` na frente. O `claude` do nvm é um
/// script `#!/usr/bin/env node`, e o `node` mora na mesma pasta; um app
/// aberto pelo menu do desktop não tem essa pasta no PATH.
pub fn path_with_dir_of(program: &Path) -> String {
    let current = env::var("PATH").unwrap_or_default();
    match program.parent().and_then(|d| d.to_str()) {
        Some(dir) if !current.split(':').any(|p| p == dir) => {
            if current.is_empty() { dir.to_string() } else { format!("{dir}:{current}") }
        }
        _ => current,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_ganha_a_pasta_do_programa_uma_vez_so() {
        let p = path_with_dir_of(Path::new("/opt/nvm/v22/bin/claude"));
        assert!(p.starts_with("/opt/nvm/v22/bin:"), "{p}");
        assert_eq!(path_with_dir_of(Path::new("/usr/bin/bash")), env::var("PATH").unwrap_or_default());
    }
}
