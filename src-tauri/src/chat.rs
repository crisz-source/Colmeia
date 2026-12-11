//! Chat: o Claude Code em modo `--print` com entrada e saída stream-json,
//! para a interface mostrar a conversa como chat (mensagens, ferramentas,
//! pedidos de permissão) em vez de terminal.
//!
//! Protocolo (o mesmo do Agent SDK):
//! - entrada (stdin): `{"type":"user","message":{...}}` por mensagem, e
//!   `control_request` (initialize, interrupt) / `control_response` (resposta
//!   a um `can_use_tool`);
//! - saída (stdout): uma linha JSON por evento (`system`, `stream_event`,
//!   `assistant`, `user`, `result`, `control_request`...). Os que a
//!   interface usa vão no evento Tauri `chat-event`.
//!
//! Os hooks do Colmeia não fazem nada aqui: sem `COLMEIA_PANE_ID`, o
//! `colmeia hook` sai na hora. O histórico é gravado a partir do evento
//! `system/init`, que traz o id da sessão.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::imagens::{self, Image};
use crate::app::{claude_agent_args, claude_program, no_console, path_with_dir_of, CLAUDE_SESSION_VARS};

/// Quanto do stderr guardar para explicar uma saída com erro.
const STDERR_TAIL: usize = 4096;
/// Tipos de evento repassados à interface; o resto (lista de comandos,
/// limites de uso...) fica no backend.
const FORWARD: &[&str] = &["system", "stream_event", "assistant", "user", "result", "control_request", "control_cancel_request"];

struct Chat {
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    child: Arc<Mutex<Child>>,
}

#[derive(Default)]
pub struct Chats {
    map: Mutex<HashMap<u64, Chat>>,
    next: AtomicU64,
    /// Comandos e skills por agente ("" = Claude sem agente), da resposta
    /// do `initialize`, com a hora em que chegaram.
    commands: Mutex<HashMap<String, (Instant, Value)>>,
}

/// Quanto tempo a lista de comandos vale: skill nova na pasta aparece depois disso.
const COMMANDS_TTL: Duration = Duration::from_secs(120);
/// Quanto esperar o `initialize` responder (o normal é ~1 s).
const COMMANDS_TIMEOUT: Duration = Duration::from_secs(25);

/// A lista que a interface usa, a partir da resposta do `initialize`:
/// skills e comandos do usuário primeiro, depois os embutidos, cada grupo
/// em ordem alfabética.
fn commands_from_init(response: &Value) -> Value {
    let mut list: Vec<Value> = response["commands"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    let name = c["name"].as_str()?.trim();
                    (!name.is_empty()).then(|| {
                        json!({
                            "name": name,
                            "description": c["description"].as_str().unwrap_or_default(),
                            "argumentHint": c["argumentHint"].as_str().unwrap_or_default(),
                            "builtin": c["builtin"].as_bool().unwrap_or(false),
                        })
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    list.sort_by(|a, b| {
        (a["builtin"].as_bool(), a["name"].as_str().map(str::to_lowercase)).cmp(&(b["builtin"].as_bool(), b["name"].as_str().map(str::to_lowercase)))
    });
    Value::Array(list)
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatInfo {
    pub id: u64,
    /// Agente completo (`plugin:nome`), ou None para o Claude sem agente.
    pub agent: Option<String>,
    pub name: String,
    pub cwd: PathBuf,
}

pub struct StartRequest {
    pub agent: Option<String>,
    pub cwd: PathBuf,
    pub prompt: Option<String>,
    pub images: Vec<Image>,
    pub resume: Option<String>,
}

/// Argumentos do modo chat, depois dos do agente.
fn chat_args(resume: Option<&str>) -> Vec<String> {
    let mut a: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        // Pedidos de permissão chegam como control_request e a interface
        // responde (cartão Permitir/Negar).
        "--permission-prompt-tool",
        "stdio",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if let Some(sid) = resume {
        a.extend(["--resume".to_string(), sid.to_string()]);
    }
    a
}

/// Mensagem do usuário no formato da entrada stream-json.
fn user_line(text: &str, images: &[Image]) -> String {
    json!({ "type": "user", "message": { "role": "user", "content": imagens::content(text, images) } }).to_string()
}

/// Resposta a um `can_use_tool`. `allow` leva a entrada (talvez editada,
/// como as respostas do AskUserQuestion) e, opcionalmente, as regras
/// "permitir sempre" sugeridas pelo próprio Claude.
fn permission_line(request_id: &str, allow: bool, input: &Value, updated_permissions: Option<&Value>, message: Option<&str>) -> String {
    let response = if allow {
        let mut r = json!({ "behavior": "allow", "updatedInput": input });
        if let Some(p) = updated_permissions.filter(|p| p.as_array().is_some_and(|a| !a.is_empty())) {
            r["updatedPermissions"] = p.clone();
        }
        r
    } else {
        json!({ "behavior": "deny", "message": message.unwrap_or("O usuário negou esta ação.") })
    };
    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request_id, "response": response } })
        .to_string()
}

fn control_line(request_id: &str, subtype: &str) -> String {
    json!({ "type": "control_request", "request_id": request_id, "request": { "subtype": subtype } }).to_string()
}

/// O `claude` do modo chat, pronto para abrir, e o agente resolvido.
fn chat_process(agent: Option<&str>, cwd: &std::path::Path, resume: Option<&str>) -> Result<(Command, PathBuf, Option<String>), String> {
    let (mut args, agent) = claude_agent_args(agent, None)?;
    args.extend(chat_args(resume));
    // Nos testes, um Claude simulado que fala stream-json.
    let program = match std::env::var_os("COLMEIA_CHAT_BIN") {
        Some(p) => PathBuf::from(p),
        None => claude_program()?,
    };
    let mut cmd = Command::new(&program);
    cmd.args(&args)
        .current_dir(cwd)
        .env("PATH", path_with_dir_of(&program))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for v in CLAUDE_SESSION_VARS {
        cmd.env_remove(v);
    }
    no_console(&mut cmd);
    Ok((cmd, program, agent))
}

impl Chats {
    /// Comandos e skills disponíveis para o agente (o que o "/" da caixa
    /// mostra). Abre um `claude` só para o `initialize`, que não chama o
    /// modelo, e fecha; o resultado fica em cache por COMMANDS_TTL.
    pub fn commands(&self, agent: Option<String>, cwd: PathBuf) -> Result<Value, String> {
        let key = agent.clone().unwrap_or_default();
        if let Some((at, list)) = self.commands.lock().expect("commands").get(&key) {
            if at.elapsed() < COMMANDS_TTL {
                return Ok(list.clone());
            }
        }
        let (mut cmd, program, full) = chat_process(agent.as_deref(), &cwd, None)?;
        cmd.stderr(Stdio::null());
        let mut child = cmd.spawn().map_err(|e| format!("não foi possível abrir {}: {e}", program.display()))?;
        let stdin = Mutex::new(child.stdin.take());
        let stdout = child.stdout.take().ok_or("sem stdout")?;
        write_line(&stdin, &control_line("commands", "initialize"))?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(ev) = serde_json::from_str::<Value>(&line) else { continue };
                if ev["type"] == "control_response" && ev["response"]["request_id"] == "commands" {
                    let _ = tx.send(ev["response"]["response"].clone());
                    return;
                }
            }
        });
        let res = rx.recv_timeout(COMMANDS_TIMEOUT);
        stdin.lock().expect("stdin").take();
        let _ = child.kill();
        let _ = child.wait();
        let response = res.map_err(|_| "o Claude Code não respondeu com a lista de comandos".to_string())?;
        let list = commands_from_init(&response);
        let key = full.unwrap_or(key);
        self.commands.lock().expect("commands").insert(key, (Instant::now(), list.clone()));
        if let Some(asked) = agent.filter(|a| !a.contains(':')) {
            // Pedido pelo nome curto: guarda também assim.
            self.commands.lock().expect("commands").insert(asked, (Instant::now(), list.clone()));
        }
        Ok(list)
    }

    pub fn start(&self, handle: &AppHandle, req: StartRequest) -> Result<ChatInfo, String> {
        if !req.cwd.is_dir() {
            return Err(format!("a pasta {} não existe", req.cwd.display()));
        }
        imagens::validate(&req.images)?;
        let (mut cmd, program, agent) = chat_process(req.agent.as_deref(), &req.cwd, req.resume.as_deref())?;
        let mut child = cmd.spawn().map_err(|e| format!("não foi possível abrir {}: {e}", program.display()))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or("sem stdout")?;
        let stderr = child.stderr.take().ok_or("sem stderr")?;

        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let name = agent.as_deref().and_then(|a| a.rsplit(':').next()).unwrap_or("Claude").to_string();
        let info = ChatInfo { id, agent: agent.clone(), name, cwd: req.cwd.clone() };
        let chat = Chat { stdin: Arc::new(Mutex::new(stdin)), child: Arc::new(Mutex::new(child)) };

        let text = req.prompt.map(|p| p.trim().to_string()).unwrap_or_default();
        let images = req.images;
        let has_message = !text.is_empty() || !images.is_empty();
        // Título no Histórico: o texto, ou "Imagem" se veio só imagem.
        let task = has_message.then(|| if text.is_empty() { "Imagem".to_string() } else { text.clone() });

        let tail = Arc::new(Mutex::new(String::new()));
        {
            let tail = tail.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 1024];
                let mut r = stderr;
                while let Ok(n) = r.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut t = tail.lock().expect("stderr");
                    t.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if t.len() > STDERR_TAIL {
                        let cut = t.len() - STDERR_TAIL;
                        let cut = (cut..t.len()).find(|i| t.is_char_boundary(*i)).unwrap_or(t.len());
                        t.drain(..cut);
                    }
                }
            });
        }
        {
            let handle = handle.clone();
            let child = chat.child.clone();
            let agent = agent.unwrap_or_default();
            let cwd = req.cwd.clone();
            std::thread::spawn(move || {
                let mut recorded = req.resume.clone();
                if let Some(s) = &recorded {
                    crate::historico::record(s, &agent, &cwd, None);
                }
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    let Ok(ev) = serde_json::from_str::<Value>(&line) else { continue };
                    let kind = ev["type"].as_str().unwrap_or_default();
                    if kind == "system" && ev["subtype"] == "init" {
                        if let Some(s) = ev["session_id"].as_str().filter(|s| recorded.as_deref() != Some(*s)) {
                            crate::historico::record(s, &agent, &cwd, task.as_deref());
                            recorded = Some(s.to_string());
                            let _ = handle.emit("history-changed", ());
                        }
                    }
                    if kind == "result" {
                        if let Some(s) = &recorded {
                            crate::historico::touch(s, None);
                            let _ = handle.emit("history-changed", ());
                        }
                    }
                    if FORWARD.contains(&kind) {
                        let _ = handle.emit("chat-event", json!({ "id": id, "ev": ev }));
                    }
                }
                let code = child.lock().expect("child").wait().ok().and_then(|s| s.code());
                // Dá tempo ao leitor do stderr de terminar.
                std::thread::sleep(std::time::Duration::from_millis(100));
                let stderr = tail.lock().expect("stderr").clone();
                let _ = handle.emit("chat-exit", json!({ "id": id, "code": code, "stderr": stderr }));
            });
        }
        // Inicialização do protocolo de controle e a primeira mensagem. Só
        // depois de ligar os leitores: com imagens a mensagem tem megabytes,
        // e o Claude preso na saída cheia não leria a entrada.
        let mut first = write_line(&chat.stdin, &control_line(&format!("init-{id}"), "initialize"));
        if first.is_ok() && has_message {
            first = write_line(&chat.stdin, &user_line(&text, &images));
        }
        if let Err(e) = first {
            stop(&chat);
            return Err(e);
        }
        self.map.lock().expect("chats").insert(id, chat);
        Ok(info)
    }

    fn with<T>(&self, id: u64, f: impl FnOnce(&Chat) -> Result<T, String>) -> Result<T, String> {
        let map = self.map.lock().expect("chats");
        let chat = map.get(&id).ok_or("conversa não está aberta")?;
        f(chat)
    }

    pub fn send(&self, id: u64, text: &str, images: &[Image]) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() && images.is_empty() {
            return Err("mensagem vazia".into());
        }
        imagens::validate(images)?;
        // Escreve sem segurar a lista: um envio grande não trava as outras.
        let stdin = self.with(id, |c| Ok(c.stdin.clone()))?;
        write_line(&stdin, &user_line(text, images))
    }

    pub fn permission(&self, id: u64, request_id: &str, allow: bool, input: &Value, updated: Option<&Value>, message: Option<&str>) -> Result<(), String> {
        self.with(id, |c| write_line(&c.stdin, &permission_line(request_id, allow, input, updated, message)))
    }

    pub fn interrupt(&self, id: u64) -> Result<(), String> {
        let rid = format!("int-{id}-{}", crate::session::now());
        self.with(id, |c| write_line(&c.stdin, &control_line(&rid, "interrupt")))
    }

    pub fn close(&self, id: u64) {
        if let Some(chat) = self.map.lock().expect("chats").remove(&id) {
            stop(&chat);
        }
    }

    /// Fecha todas (saída do app): processo filho não fica órfão.
    pub fn close_all(&self) {
        for (_, chat) in self.map.lock().expect("chats").drain() {
            stop(&chat);
        }
    }
}

fn stop(chat: &Chat) {
    // Mata antes de pegar o stdin: um envio preso o estaria segurando.
    let _ = chat.child.lock().expect("child").kill();
    chat.stdin.lock().expect("stdin").take();
}

fn write_line(stdin: &Mutex<Option<ChildStdin>>, line: &str) -> Result<(), String> {
    let mut guard = stdin.lock().expect("stdin");
    let w = guard.as_mut().ok_or("a conversa terminou")?;
    w.write_all(line.as_bytes())
        .and_then(|_| w.write_all(b"\n"))
        .and_then(|_| w.flush())
        .map_err(|e| format!("a conversa terminou: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linhas_do_protocolo() {
        let u: Value = serde_json::from_str(&user_line("oi \"x\"", &[])).unwrap();
        assert_eq!(u, json!({ "type": "user", "message": { "role": "user", "content": "oi \"x\"" } }));

        let input = json!({ "command": "ls" });
        let a: Value = serde_json::from_str(&permission_line("r1", true, &input, None, None)).unwrap();
        assert_eq!(a["response"]["request_id"], "r1");
        assert_eq!(a["response"]["response"], json!({ "behavior": "allow", "updatedInput": { "command": "ls" } }));

        let sug = json!([{ "type": "setMode", "mode": "acceptEdits", "destination": "session" }]);
        let s: Value = serde_json::from_str(&permission_line("r2", true, &input, Some(&sug), None)).unwrap();
        assert_eq!(s["response"]["response"]["updatedPermissions"], sug);
        // Lista vazia não vira regra.
        let e: Value = serde_json::from_str(&permission_line("r3", true, &input, Some(&json!([])), None)).unwrap();
        assert!(e["response"]["response"].get("updatedPermissions").is_none());

        let d: Value = serde_json::from_str(&permission_line("r4", false, &input, None, None)).unwrap();
        assert_eq!(d["response"]["response"]["behavior"], "deny");
        assert!(d["response"]["response"]["message"].as_str().unwrap().contains("negou"));

        let c: Value = serde_json::from_str(&control_line("i1", "interrupt")).unwrap();
        assert_eq!(c, json!({ "type": "control_request", "request_id": "i1", "request": { "subtype": "interrupt" } }));
    }

    #[test]
    fn lista_de_comandos_do_initialize() {
        let r = json!({ "commands": [
            { "name": "review", "description": "Revisa", "builtin": true },
            { "name": "lesson", "description": "Aula (user)", "argumentHint": "<conceito>" },
            { "name": "Agentes:auditar", "description": "Do plugin" },
            { "name": "  " },
            { "description": "sem nome" },
            { "name": "cost", "builtin": true },
        ]});
        let l = commands_from_init(&r);
        let names: Vec<&str> = l.as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Agentes:auditar", "lesson", "cost", "review"], "skills antes dos embutidos, em ordem alfabética");
        assert_eq!(l[1], json!({ "name": "lesson", "description": "Aula (user)", "argumentHint": "<conceito>", "builtin": false }));
        assert_eq!(commands_from_init(&json!({})), json!([]));
    }

    #[test]
    fn argumentos_do_modo_chat() {
        let a = chat_args(None);
        assert!(a.windows(2).any(|w| w == ["--input-format", "stream-json"]));
        assert!(a.windows(2).any(|w| w == ["--permission-prompt-tool", "stdio"]));
        assert!(!a.contains(&"--resume".to_string()));
        let r = chat_args(Some("abc"));
        assert!(r.ends_with(&["--resume".to_string(), "abc".to_string()]));
    }
}
