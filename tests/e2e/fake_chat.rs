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

/// Transcript como o do Claude Code, só com CLAUDE_CONFIG_DIR definido (o
/// teste aponta para a pasta dele; nunca grava no ~/.claude de quem roda):
/// `<CLAUDE_CONFIG_DIR>/projects/<pasta com o que não é letra ou número
/// virando ->/<sessão>.jsonl`.
fn transcript(session: &str, cwd: &str, kind: &str, text: &str) {
    // Como o Claude Code: com --no-session-persistence não grava nada.
    if std::env::args().any(|a| a == "--no-session-persistence") {
        return;
    }
    let Some(base) = std::env::var_os("CLAUDE_CONFIG_DIR") else { return };
    let slug: String = cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let dir = std::path::Path::new(&base).join("projects").join(slug);
    let _ = std::fs::create_dir_all(&dir);
    let line = format!(r#"{{"type":"{kind}","message":{{"role":"{kind}","content":[{{"type":"text","text":"{}"}}]}}}}"#, esc(text));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(format!("{session}.jsonl"))) {
        let _ = writeln!(f, "{line}");
    }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let resumed = arg(&args, "--resume");
    let session = resumed.unwrap_or_else(|| format!("00000000-0000-4000-8000-{:012}", std::process::id()));
    // Modelo e modo: dos argumentos, trocados por set_model/set_permission_mode.
    let mut model = arg(&args, "--model").unwrap_or_else(|| "padrao-falso".to_string());
    let mut mode = arg(&args, "--permission-mode").unwrap_or_else(|| "default".to_string());
    let cwd = std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default();
    // Custo acumulado do processo, como o total_cost_usd do claude real.
    let mut total_cost = 0.0f64;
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
        if line.contains("\"subtype\":\"set_model\"") {
            let rid = field(&line, "request_id").unwrap_or_default();
            model = field(&line, "model").unwrap_or_else(|| "padrao-falso".to_string());
            emit(format!(r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"{rid}","response":{{"model":"{}"}}}}}}"#, esc(&model)));
            continue;
        }
        if line.contains("\"subtype\":\"set_permission_mode\"") {
            let rid = field(&line, "request_id").unwrap_or_default();
            mode = field(&line, "mode").unwrap_or_default();
            emit(format!(r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"{rid}","response":{{"mode":"{}"}}}}}}"#, esc(&mode)));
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
        emit(format!(
            r#"{{"type":"system","subtype":"init","session_id":"{session}","cwd":"{}","model":"{}","permissionMode":"{}"}}"#,
            esc(&cwd),
            esc(&model),
            esc(&mode)
        ));
        if text.contains("demora") {
            std::thread::sleep(std::time::Duration::from_millis(2500));
        }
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
        } else if text.contains("subagente") {
            // Delegação a um subagente: eventos com parent_tool_use_id e o
            // andamento em system/task_* (como o claude 2.1 manda).
            let a = "toolu_ag";

            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"{a}","name":"Agent","input":{{"description":"Contar arquivos","prompt":"Conte os arquivos da pasta.","subagent_type":"Explore"}}}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"system","subtype":"task_started","task_id":"t1","tool_use_id":"{a}","description":"Contar arquivos","session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"text","text":"Conte os arquivos da pasta."}}]}},"parent_tool_use_id":"{a}","session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"toolu_s1","name":"Glob","input":{{"pattern":"*"}}}}]}},"parent_tool_use_id":"{a}","session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"system","subtype":"task_progress","task_id":"t1","tool_use_id":"{a}","description":"Procurando arquivos","session_id":"{session}"}}"#));
            std::thread::sleep(std::time::Duration::from_millis(1800));
            emit(format!(r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"toolu_s1","content":"a.txt\nb.md"}}]}},"parent_tool_use_id":"{a}","session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"toolu_s2","name":"Read","input":{{"file_path":"C:\\x\\a.txt"}}}}]}},"parent_tool_use_id":"{a}","session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"toolu_s2","content":"x"}}]}},"parent_tool_use_id":"{a}","session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"São 2 arquivos."}}]}},"parent_tool_use_id":"{a}","session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"system","subtype":"task_notification","task_id":"t1","tool_use_id":"{a}","status":"completed","session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"{a}","content":[{{"type":"text","text":"São 2 arquivos."}}]}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"O subagente contou 2 arquivos."}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
        } else if text.contains("lembra") {
            let full = "Anotado: vou buscar só remotas.\n\nMEMORIA: Prefere vagas remotas";
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"{}"}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#, esc(full)));
            transcript(&session, &cwd, "user", &text);
            transcript(&session, &cwd, "assistant", full);
        } else if text.contains("codigo") {
            let full = "Exemplo:\n\n```python\ndef soma(a, b):\n    return a + b  # comentário\n```\n\nPronto.";
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"{}"}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#, esc(full)));
        } else if text.contains("edita") {
            let input = r#"{"file_path":"C:\\proj\\app.py","old_string":"a = 1\nb = 2\nc = 3","new_string":"a = 1\nb = 20\nc = 3\nd = 4"}"#;
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"toolu_e","name":"Edit","input":{input}}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"control_request","request_id":"perm-e","request":{{"subtype":"can_use_tool","tool_name":"Edit","input":{input},"tool_use_id":"toolu_e"}}}}"#));
            while let Some(Ok(l)) = lines.next() {
                if l.contains("\"control_response\"") && l.contains("perm-e") {
                    break;
                }
            }
            emit(format!(r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"toolu_e","content":"ok"}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"Editado."}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#));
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
            // "pasta" e "modelo" na mensagem: a resposta diz onde e como roda.
            let mut extra = String::new();
            if text.contains("pasta") {
                extra.push_str(&format!("\n\npasta={cwd}"));
            }
            if text.contains("privado") {
                let p = std::env::args().any(|a| a == "--no-session-persistence");
                extra.push_str(if p { "\n\npersist=nao" } else { "\n\npersist=sim" });
            }
            if text.contains("modelo") {
                extra.push_str(&format!("\n\nmodelo={model} modo={mode}"));
            }
            let tail = format!("**\n\n- item um\n- item dois{extra}");
            let full = format!("Olá! Recebi: **{}{}", text, tail);
            emit(r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}"#.to_string());
            for chunk in ["Olá! ", "Recebi: **", &text, &tail] {
                std::thread::sleep(std::time::Duration::from_millis(120));
                emit(format!(r#"{{"type":"stream_event","event":{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":"{}"}}}}}}"#, esc(chunk)));
            }
            emit(format!(r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"{}"}}]}},"parent_tool_use_id":null,"session_id":"{session}"}}"#, esc(&full)));
            transcript(&session, &cwd, "user", &text);
            transcript(&session, &cwd, "assistant", &full);
        }
        // Rotinas: o texto final vai no result; "rotina-estado" devolve o
        // bloco <estado> (e diz se recebeu o da rodada anterior);
        // "rotina-negada" simula uma ferramenta bloqueada pelas permissões.
        let mut result = "ok".to_string();
        let mut denials = "[]".to_string();
        if text.contains("rotina-estado") {
            let lembrou = if text.contains("item-A feito") { "sim" } else { "nao" };
            result = format!("**Resumo:** Rodada feita. ja-sabia={lembrou}\n\n## Detalhes\n- **item-A** em [link](https://x.y)\n\n<estado>\n- item-A feito\n</estado>");
        }
        if text.contains("rotina-negada") {
            result = "Não consegui rodar o comando.".to_string();
            denials = r#"[{"tool_name":"Bash","tool_use_id":"t1","tool_input":{"command":"echo oi > saida.txt"}}]"#.to_string();
        }
        // Uso fixo por resposta; custo acumulado no processo (0,0125 cada).
        total_cost += 0.0125;
        emit(format!(
            r#"{{"type":"result","subtype":"success","is_error":false,"result":"{}","permission_denials":{denials},"session_id":"{session}","duration_ms":1530,"total_cost_usd":{total_cost},"usage":{{"input_tokens":10,"cache_read_input_tokens":1000,"cache_creation_input_tokens":200,"output_tokens":40}}}}"#,
            esc(&result)
        ));
    }
}
