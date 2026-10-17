//! `colmeia hook`: chamado pelo Claude Code a cada evento de hook dos
//! Claudes abertos pelo Colmeia (configurado via `--settings`).
//!
//! Regra de ouro: nunca atrapalhar o Claude. Sai sempre com 0 e rápido;
//! código 2 bloquearia a ação do Claude, e qualquer outro apareceria como
//! erro no transcript. A única exceção é intencional: num painel ligado a um
//! cluster, a guarda (`policy::Guard`) nega ou pede aprovação pelo JSON
//! documentado do PreToolUse, ainda com código 0.

use std::env;
use std::io::Read;
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::control;
use crate::policy::{Decision, Guard, Profile};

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
    let guard = Guard::from_env();
    let name = event["hook_event_name"].as_str().unwrap_or_default();

    // A guarda decide antes de qualquer outra coisa, sem depender do app.
    let decision = match (&guard, name) {
        (Some(g), "PreToolUse") => g.check(event["tool_name"].as_str().unwrap_or_default(), &event["tool_input"]),
        _ => None,
    };
    if matches!(name, "PreToolUse" | "PostToolUse" | "PostToolUseFailure") {
        let entry = audit_entry(pane, guard.as_ref(), &event, decision.as_ref());
        if let Err(e) = crate::auditlog::dir().and_then(|d| crate::auditlog::append_to(&d, crate::session::now(), &entry)) {
            eprintln!("colmeia: registro de auditoria falhou: {e}");
        }
    }
    if let Some(d) = &decision {
        println!("{}", decision_json(d));
    }
    if let Ok(socket) = env::var("COLMEIA_SOCKET") {
        let req = json!({ "op": "hook", "pane": pane, "event": reduce(&event) });
        let _ = control::request(&socket, &req, Duration::from_secs(2));
    }
    0
}

/// Saída documentada do PreToolUse para negar, perguntar ou aprovar.
fn decision_json(d: &Decision) -> Value {
    let (kind, reason) = match d {
        Decision::Allow(r) => ("allow", r),
        Decision::Ask(r) => ("ask", r),
        Decision::Deny(r) => ("deny", r),
    };
    json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": kind,
        "permissionDecisionReason": format!("Colmeia: {reason}")
    }})
}

fn audit_entry(pane: u64, guard: Option<&Guard>, event: &Value, decision: Option<&Decision>) -> Value {
    let tool = event["tool_name"].as_str().unwrap_or_default();
    let mut e = json!({
        "hora": crate::auditlog::iso(crate::session::now()),
        "evento": event["hook_event_name"],
        "painel": pane,
        "agente": env::var("COLMEIA_AGENT_NAME").ok(),
        "contexto": guard.and_then(|g| g.context.clone()),
        "assinatura": guard.and_then(|g| g.subscription.clone()),
        "ambiente": env::var("COLMEIA_ENV").ok(),
        "perfil": guard.map(|g| g.profile.as_str()),
        "ferramenta": tool,
        "entrada": crate::auditlog::summarize_input(tool, &event["tool_input"]),
        "id": event["tool_use_id"],
        "sessao": event["session_id"],
        "pasta": event["cwd"],
    });
    if event["hook_event_name"] == "PreToolUse" {
        e["guarda"] = match decision {
            Some(Decision::Allow(_)) => json!({ "decisao": "aprovado" }),
            Some(Decision::Ask(r)) => json!({ "decisao": "perguntar", "motivo": r }),
            Some(Decision::Deny(r)) => json!({ "decisao": "negado", "motivo": r }),
            None => json!({ "decisao": "regras do Claude Code" }),
        };
    } else {
        e["resultado"] = crate::auditlog::summarize_result(event);
    }
    e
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

/// Conteúdo do arquivo passado ao Claude com `--settings`. Com perfil
/// (painel ligado a um cluster), leva também as regras de permissão dele.
pub fn settings_json(exe: &str, profile: Option<Profile>) -> Value {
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
    let mut s = json!({ "hooks": events.iter().map(|e| ((*e).to_string(), hook.clone())).collect::<Map<_, _>>() });
    if let Some(p) = profile {
        if let Some(extra) = crate::policy::settings_permissions(p).as_object() {
            for (k, v) in extra {
                s[k] = v.clone();
            }
        }
    }
    s
}

/// Ferramentas do MCP do Colmeia liberadas para o orquestrador de playbook.
pub const ORCHESTRATOR_TOOLS: &[&str] = &[
    "mcp__colmeia__k8s_contexts",
    "mcp__colmeia__k8s_audit",
    "mcp__colmeia__k8s_compare",
    "mcp__colmeia__azure_audit",
    "mcp__colmeia__save_investigation",
    "mcp__colmeia__spawn_agents",
    "mcp__colmeia__list_agents",
    "mcp__colmeia__wait_for_agents",
    "mcp__colmeia__read_agent_result",
    "mcp__colmeia__send_to_agent",
    "mcp__colmeia__close_agent",
];

/// Settings do orquestrador de playbook: os hooks de sempre, as ferramentas
/// do Colmeia liberadas e **sem acesso direto** a shell, edição e web
/// (negar a ferramenta inteira a tira do alcance do modelo; nenhuma regra
/// "allow" dos settings do usuário a devolve).
pub fn orchestrator_settings_json(exe: &str) -> Value {
    let mut s = settings_json(exe, None);
    s["permissions"] = json!({
        "allow": ORCHESTRATOR_TOOLS,
        "deny": ["Bash", "PowerShell", "Edit", "Write", "NotebookEdit", "WebFetch", "WebSearch"],
        "disableBypassPermissionsMode": "disable",
        "disableAutoMode": "disable"
    });
    s
}

/// Configuração MCP passada ao orquestrador (`--mcp-config`): só o Colmeia.
pub fn mcp_config_json(exe: &str) -> Value {
    json!({ "mcpServers": { "colmeia": { "type": "stdio", "command": exe, "args": ["mcp"] } } })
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
        let s = settings_json("/opt/meu app/col'meia", None);
        let hooks = s["hooks"].as_object().unwrap();
        assert_eq!(hooks.len(), 8);
        let cmd = hooks["Stop"][0]["hooks"][0]["command"].as_str().unwrap();
        assert_eq!(cmd, r"'/opt/meu app/col'\''meia' hook");
    }

    #[cfg(windows)]
    #[test]
    fn settings_no_windows_usa_aspas_duplas_e_barras() {
        let s = settings_json(r"C:\Program Files\Colmeia\colmeia.exe", None);
        let cmd = s["hooks"]["PreToolUse"][0]["hooks"][0]["command"].as_str().unwrap();
        assert_eq!(cmd, "\"C:/Program Files/Colmeia/colmeia.exe\" hook");
    }

    #[test]
    fn settings_com_perfil_leva_as_permissoes_e_sem_perfil_nao() {
        assert!(settings_json("colmeia", None).get("permissions").is_none());
        let s = settings_json("colmeia", Some(Profile::Leitura));
        assert!(s["permissions"]["deny"].as_array().unwrap().contains(&json!("Bash(kubectl delete *)")));
        assert_eq!(s["hooks"].as_object().unwrap().len(), 8);
    }

    #[test]
    fn orquestrador_so_tem_as_ferramentas_do_colmeia() {
        let s = orchestrator_settings_json("colmeia");
        let deny = s["permissions"]["deny"].as_array().unwrap();
        for t in ["Bash", "PowerShell", "Edit", "Write", "WebFetch"] {
            assert!(deny.contains(&json!(t)), "{t}");
        }
        assert!(s["permissions"]["allow"].as_array().unwrap().contains(&json!("mcp__colmeia__spawn_agents")));
        assert_eq!(s["hooks"].as_object().unwrap().len(), 8, "status e auditoria continuam");
        assert_eq!(mcp_config_json("C:/c.exe")["mcpServers"]["colmeia"]["args"], json!(["mcp"]));
    }

    #[test]
    fn decisao_vira_o_json_documentado_do_pretooluse() {
        let j = decision_json(&Decision::Deny("x".into()));
        assert_eq!(j["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        assert_eq!(j["hookSpecificOutput"]["permissionDecision"], "deny");
        assert_eq!(j["hookSpecificOutput"]["permissionDecisionReason"], "Colmeia: x");
    }

    #[test]
    fn entrada_de_auditoria_registra_decisao_e_mascara_segredo() {
        let g = Guard { profile: Profile::Leitura, context: Some("aks-hml".into()), subscription: None };
        let ev = json!({
            "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_use_id": "t1",
            "tool_input": { "command": "kubectl create secret generic a --from-literal=senha=123" }
        });
        let d = g.check("Bash", &ev["tool_input"]);
        let e = audit_entry(7, Some(&g), &ev, d.as_ref());
        assert_eq!(e["guarda"]["decisao"], "negado");
        assert_eq!(e["contexto"], "aks-hml");
        assert_eq!(e["perfil"], "leitura");
        assert!(e["entrada"].as_str().unwrap().ends_with("--from-literal=senha=***"), "{}", e["entrada"]);
        let post = json!({ "hook_event_name": "PostToolUseFailure", "tool_name": "Bash", "tool_input": {}, "error": "boom" });
        assert_eq!(audit_entry(7, None, &post, None)["resultado"]["ok"], false);
    }
}
