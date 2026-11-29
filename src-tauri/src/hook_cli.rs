//! `colmeia hook`: chamado pelo Claude Code a cada evento de hook dos
//! Claudes abertos pelo Colmeia (configurado via `--settings`).
//!
//! Regra de ouro: nunca atrapalhar o Claude. Sai sempre com 0 e rápido;
//! código 2 bloquearia a ação do Claude, e qualquer outro apareceria como
//! erro no transcript.

use std::env;
use std::io::Read;
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::control;

const MAX_STDIN: u64 = 4 * 1024 * 1024;
/// A resposta final de um agente pode ser longa; o suficiente para o
/// orquestrador ler, sem estourar o socket.
const MAX_RESULT_CHARS: usize = 256 * 1024;

/// Campos que o app usa; o resto (tool_input, prompt...) não sai daqui.
const KEEP: &[&str] = &[
    "hook_event_name",
    "session_id",
    "notification_type",
    "message",
    "stop_hook_active",
    "last_assistant_message",
    "source",
    "reason",
    // Só o caminho: o Colmeia lê dele a primeira mensagem para o histórico.
    "transcript_path",
];

pub fn run() -> i32 {
    let Some(pane) = env::var("COLMEIA_PANE_ID").ok().and_then(|p| p.parse::<u64>().ok()) else {
        return 0; // Claude fora do Colmeia: nada a fazer.
    };
    let mut input = String::new();
    if std::io::stdin().take(MAX_STDIN).read_to_string(&mut input).is_err() {
        return 0;
    }
    let Ok(event) = serde_json::from_str::<Value>(&input) else { return 0 };
    if let Ok(socket) = env::var("COLMEIA_SOCKET") {
        let req = json!({ "op": "hook", "pane": pane, "event": reduce(&event) });
        let _ = control::request(&socket, &req, Duration::from_secs(2));
    }
    0
}

fn reduce(event: &Value) -> Value {
    let mut out = Map::new();
    for k in KEEP {
        if let Some(v) = event.get(*k) {
            out.insert((*k).into(), v.clone());
        }
    }
    if let Some(Value::String(s)) = out.get_mut("last_assistant_message") {
        if s.chars().count() > MAX_RESULT_CHARS {
            *s = s.chars().take(MAX_RESULT_CHARS).collect::<String>() + "\n[… cortado pelo Colmeia]";
        }
    }
    Value::Object(out)
}

/// Conteúdo do arquivo passado ao Claude com `--settings`.
pub fn settings_json(exe: &str) -> Value {
    let command = hook_command(exe);
    let hook = json!([{ "hooks": [{ "type": "command", "command": command, "timeout": 10 }] }]);
    let events = [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "Stop",
        "Notification",
        "SessionEnd",
    ];
    json!({ "hooks": events.iter().map(|e| ((*e).to_string(), hook.clone())).collect::<Map<_, _>>() })
}

/// O comando roda num shell. Unix: caminho entre aspas simples.
#[cfg(unix)]
fn hook_command(exe: &str) -> String {
    format!("'{}' hook", exe.replace('\'', r"'\''"))
}

/// Windows: o Claude Code roda hooks pelo Git Bash (ou cmd). Caminho entre
/// aspas duplas e com `/`, forma que os dois aceitam (barra invertida seria
/// escape no bash). Não verificado num Windows real.
#[cfg(windows)]
fn hook_command(exe: &str) -> String {
    format!("\"{}\" hook", exe.replace('\\', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduz_aos_campos_usados_e_corta_resultado_gigante() {
        let big = "x".repeat(MAX_RESULT_CHARS + 10);
        let v = reduce(&json!({
            "hook_event_name": "Stop", "last_assistant_message": big,
            "tool_input": {"command": "rm -rf /"}, "prompt": "segredo", "session_id": "s"
        }));
        let o = v.as_object().unwrap();
        assert_eq!(o.len(), 3, "{o:?}");
        assert!(o["last_assistant_message"].as_str().unwrap().ends_with("[… cortado pelo Colmeia]"));
    }

    #[cfg(unix)]
    #[test]
    fn settings_tem_todos_os_eventos_e_caminho_com_aspas_escapado() {
        let s = settings_json("/opt/meu app/col'meia");
        let hooks = s["hooks"].as_object().unwrap();
        assert_eq!(hooks.len(), 8);
        let cmd = hooks["Stop"][0]["hooks"][0]["command"].as_str().unwrap();
        assert_eq!(cmd, r"'/opt/meu app/col'\''meia' hook");
    }

    #[cfg(windows)]
    #[test]
    fn settings_no_windows_usa_aspas_duplas_e_barras() {
        let s = settings_json(r"C:\Program Files\Colmeia\colmeia.exe");
        let cmd = s["hooks"]["PreToolUse"][0]["hooks"][0]["command"].as_str().unwrap();
        assert_eq!(cmd, "\"C:/Program Files/Colmeia/colmeia.exe\" hook");
    }
}
