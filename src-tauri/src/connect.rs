//! "Conectar ao Claude Code": registra `colmeia mcp` como servidor MCP no
//! escopo do usuário, pelo comando oficial `claude mcp add`. É a única
//! alteração que o Colmeia faz na configuração do Claude, e o botão
//! "Desconectar" a desfaz com `claude mcp remove`.

use std::env;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::app::home;

const NAME: &str = "colmeia";
const CLI_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Serialize)]
pub struct McpStatus {
    pub connected: bool,
    /// O registro aponta para este executável? (Depois de mover ou
    /// reinstalar o app, é preciso reconectar.)
    pub points_here: bool,
    pub command: Option<String>,
}

/// `~/.claude.json`, ou `$CLAUDE_CONFIG_DIR/.claude.json`.
fn claude_json() -> Option<PathBuf> {
    match env::var_os("CLAUDE_CONFIG_DIR") {
        Some(d) => Some(PathBuf::from(d).join(".claude.json")),
        None => home().map(|h| h.join(".claude.json")),
    }
}

pub fn status(exe: &str) -> McpStatus {
    let entry = claude_json()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("mcpServers")?.get(NAME).cloned());
    let command = entry.as_ref().and_then(|e| e["command"].as_str().map(str::to_owned));
    let args_ok = entry.as_ref().is_some_and(|e| e["args"] == serde_json::json!(["mcp"]));
    McpStatus {
        connected: entry.is_some(),
        points_here: command.as_deref() == Some(exe) && args_ok,
        command,
    }
}

pub fn connect(exe: &str) -> Result<McpStatus, String> {
    if status(exe).connected {
        // Registro antigo (outro caminho): troca pelo atual.
        let _ = claude(&["mcp", "remove", "--scope", "user", NAME]);
    }
    claude(&["mcp", "add", "--transport", "stdio", "--scope", "user", NAME, "--", exe, "mcp"])?;
    let st = status(exe);
    if !st.points_here {
        return Err(format!("o Claude Code aceitou o comando, mas o registro não apareceu em {:?}", claude_json()));
    }
    Ok(st)
}

pub fn disconnect(exe: &str) -> Result<McpStatus, String> {
    claude(&["mcp", "remove", "--scope", "user", NAME])?;
    Ok(status(exe))
}

fn claude(args: &[&str]) -> Result<String, String> {
    // Sempre o Claude real (ignora COLMEIA_CLAUDE_BIN): o simulado dos
    // testes não tem o subcomando `mcp`.
    let path = env::var("PATH").ok();
    let bin = colmeia_core::resolve_program("claude", path.as_deref(), home().as_deref()).map_err(|e| e.to_string())?;
    let mut child = Command::new(&bin)
        .args(args)
        .env("PATH", crate::app::path_with_dir_of(&bin))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("não foi possível executar {}: {e}", bin.display()))?;
    let deadline = Instant::now() + CLI_TIMEOUT;
    loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return if st.success() { Ok(text) } else { Err(format!("claude {} falhou: {}", args.join(" "), text.trim())) };
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            return Err(format!("claude {} não respondeu em {}s", args.join(" "), CLI_TIMEOUT.as_secs()));
        }
        thread::sleep(Duration::from_millis(100));
    }
}
