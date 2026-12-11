// Claude falso do modo chat (stream-json), para o teste de UI no Windows sem
// gastar cota. Fala o mesmo protocolo do `claude -p --input-format
// stream-json --output-format stream-json --permission-prompt-tool stdio`:
// - control_request initialize -> control_response;
// - mensagem do usuário -> system/init, resposta em pedaços (stream_event),
//   assistant e result;
// - mensagem com "permissão" -> chama a ferramenta Bash, pede permissão
//   (control_request can_use_tool) e espera a resposta da interface.
// Sem dependências: compila com `rustc -O tests/e2e/fake_chat.rs`.
use std::io::{self, BufRead, Write};

fn esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

/// Valor de texto de `"key":"..."` (primeira ocorrência), já sem escapes simples.
fn field(line: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":\"");
    let start = line.find(&pat)? + pat.len();
    let mut out = String::new();
    let mut chars = line[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?).unwrap_or('?'));
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let resumed = args.iter().position(|a| a == "--resume").and_then(|i| args.get(i + 1).cloned());
    let session = resumed.unwrap_or_else(|| format!("00000000-0000-4000-8000-{:012}", std::process::id()));
    let stdin = io::stdin();
    let mut out = io::stdout();
    let mut emit = |s: String| {
        writeln!(out, "{s}").unwrap();
        out.flush().unwrap();
    };
    let mut lines = stdin.lock().lines();
    while let Some(Ok(line)) = lines.next() {
        if line.contains("\"subtype\":\"initialize\"") {
            let rid = field(&line, "request_id").unwrap_or_default();
            let cmds = r#"[{"name":"lesson","description":"Write one visual HTML lesson. (user)","argumentHint":"<concept>"},{"name":"meus-agentes:lesson-plan","description":"Plano de aula do plugin"},{"name":"video-lesson","description":"Narrated video. (user)"},{"name":"cost","description":"Show usage","builtin":true},{"name":"compact","description":"Compact the conversation","builtin":true}]"#;
            emit(format!(r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"{rid}","response":{{"commands":{cmds}}}}}}}"#));
            continue;
        }
        // Mensagem do usuário (a ordem das chaves não importa: o serde_json
        // do Colmeia grava em ordem alfabética).
        if !line.contains("\"type\":\"user\"") || line.contains("control_") {
            continue;
        }
        // Com imagens, content é uma lista; o eco diz quantas chegaram.
        let images = line.matches("\"type\":\"image\"").count();
        let mut text = field(&line, "content").or_else(|| field(&line, "text")).unwrap_or_default();
        if images > 0 {
            text = format!("{text} ({images} imagem)").trim().to_string();
        }
        emit(format!(r#"{{"type":"system","subtype":"init","session_id":"{session}","cwd":"."}}"#));
        if text.contains("cancela") {
            // Pede permissão e desiste sozinho (como quando o Claude Code
            // decide o pedido por conta própria).
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"toolu_9","name":"Bash","input":{{"command":"echo auto"}}}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
            emit(r#"{"type":"control_request","request_id":"perm-9","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"echo auto"},"tool_use_id":"toolu_9"}}"#.to_string());
            std::thread::sleep(std::time::Duration::from_millis(1500));
            emit(r#"{"type":"control_cancel_request","request_id":"perm-9"}"#.to_string());
            emit(format!(r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"toolu_9","content":"auto"}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
            std::thread::sleep(std::time::Duration::from_millis(1500));
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"Resolvido sem precisar de você."}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
        } else if text.contains("permissão") {
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"toolu_1","name":"Bash","input":{{"command":"echo oi","description":"Diz oi"}}}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"control_request","request_id":"perm-1","request":{{"subtype":"can_use_tool","tool_name":"Bash","display_name":"Bash","input":{{"command":"echo oi","description":"Diz oi"}},"description":"Diz oi","permission_suggestions":[{{"type":"addRules","rules":[{{"toolName":"Bash","ruleContent":"echo:*"}}],"behavior":"allow","destination":"session"}}],"tool_use_id":"toolu_1"}}}}"#));
            // Espera a resposta da interface ao pedido.
            let mut allowed = false;
            while let Some(Ok(l)) = lines.next() {
                if l.contains("\"control_response\"") && l.contains("perm-1") {
                    allowed = l.contains("\"behavior\":\"allow\"");
                    break;
                }
            }
            if allowed {
                emit(format!(r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"toolu_1","content":"oi"}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
                emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"Comando executado: saiu `oi`."}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
            } else {
                emit(format!(r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"toolu_1","content":"O usuário negou esta ação.","is_error":true}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
                emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"Tudo bem, não executei."}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
            }
        } else {
            // Resposta em pedaços, como o --include-partial-messages.
            let full = format!("Olá! Recebi: **{}**\n\n- item um\n- item dois", text);
            emit(r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}"#.to_string());
            for chunk in ["Olá! ", "Recebi: **", &text, "**\n\n- item um\n- item dois"] {
                std::thread::sleep(std::time::Duration::from_millis(120));
                emit(format!(r#"{{"type":"stream_event","event":{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":"{}"}}}}}}"#, esc(chunk)));
            }
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"{}"}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#, esc(&full)));
        }
        emit(format!(r#"{{"type":"result","subtype":"success","is_error":false,"result":"ok","session_id":"{session}"}}"#));
    }
}
