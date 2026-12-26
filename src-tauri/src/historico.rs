//! Histórico das sessões dos agentes do usuário: cada conversa de um agente
//! de Meus agentes fica guardada (id da sessão do Claude, agente, pasta) para
//! reabrir depois com `claude --resume`. Fica em `historico.json`, na mesma
//! pasta da sessão salva.
//!
//! O título é a primeira mensagem do usuário, lida do transcript local do
//! Claude Code; o texto do prompt nunca passa pelo hook.

use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::session;

/// Sessões guardadas; as mais antigas saem primeiro.
const MAX_ENTRIES: usize = 200;
const TITLE_CHARS: usize = 90;
/// Quanto do transcript ler atrás da primeira mensagem.
const MAX_TRANSCRIPT_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    /// Id da sessão do Claude Code.
    pub session: String,
    /// Agente completo (`plugin:nome`).
    pub agent: String,
    pub cwd: PathBuf,
    /// Tarefa dada pelo MCP (spawn_agents); vira o título.
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default)]
    pub transcript: Option<PathBuf>,
    /// Primeira mensagem do usuário, já cortada.
    #[serde(default)]
    pub title: Option<String>,
    /// Nome dado pelo usuário no Histórico; vence a tarefa e o título.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_title: Option<String>,
    /// Fixada no topo do Histórico; não sai pelo limite de MAX_ENTRIES.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    pub started_at: u64,
    pub updated_at: u64,
}

fn file() -> io::Result<PathBuf> {
    Ok(session::dir()?.join("historico.json"))
}

/// Conversas das rotinas: guardadas à parte, para abrir pelo painel da
/// rotina, sem aparecer na barra nem tirar as conversas do usuário pelo
/// limite. Se o usuário continuar uma delas no chat, ela entra no Histórico.
fn routine_file() -> io::Result<PathBuf> {
    let dir = session::dir()?.join("rotinas");
    fs::create_dir_all(&dir)?;
    Ok(dir.join("historico.json"))
}

fn load_from(path: &Path) -> Vec<Entry> {
    fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_to(path: &PathBuf, list: &[Entry]) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(list).map_err(io::Error::other)?;
    session::write_atomic(path, &json)
}

pub fn load() -> Vec<Entry> {
    file().map(|f| load_from(&f)).unwrap_or_default()
}

/// Lê, muda e grava. Erros só vão para o log: o histórico nunca atrapalha
/// o painel.
fn update(f: impl FnOnce(&mut Vec<Entry>) -> bool) {
    update_in(file(), f)
}

fn update_in(path: io::Result<PathBuf>, f: impl FnOnce(&mut Vec<Entry>) -> bool) {
    let res = path.and_then(|path| {
        let mut list = load_from(&path);
        if f(&mut list) {
            save_to(&path, &list)?;
        }
        Ok(())
    });
    if let Err(e) = res {
        eprintln!("colmeia: não foi possível gravar o histórico: {e}");
    }
}

/// Sessão nova (ou a mesma, retomada) de um agente.
pub fn record(session: &str, agent: &str, cwd: &Path, task: Option<&str>) {
    let now = session::now();
    update(|list| {
        upsert(list, session, agent, cwd, task, now);
        true
    });
}

/// Rodada de uma rotina (fora do Histórico da barra; ver `routine_file`).
pub fn record_routine(session: &str, agent: &str, cwd: &Path, task: &str) {
    let now = session::now();
    update_in(routine_file(), |list| {
        upsert(list, session, agent, cwd, Some(task), now);
        true
    });
}

fn upsert(list: &mut Vec<Entry>, session: &str, agent: &str, cwd: &Path, task: Option<&str>, now: u64) {
    match list.iter_mut().find(|e| e.session == session) {
        Some(e) => e.updated_at = now,
        None => list.push(Entry {
            session: session.to_string(),
            agent: agent.to_string(),
            cwd: cwd.to_path_buf(),
            task: task.map(str::to_owned),
            transcript: None,
            title: None,
            custom_title: None,
            pinned: false,
            started_at: now,
            updated_at: now,
        }),
    }
    if list.len() > MAX_ENTRIES {
        // Fixadas primeiro: o corte tira as mais antigas das outras.
        list.sort_by_key(|e| (std::cmp::Reverse(e.pinned), std::cmp::Reverse(e.updated_at)));
        list.truncate(MAX_ENTRIES.max(list.iter().filter(|e| e.pinned).count()));
    }
}

/// Título que a interface mostra: o nome dado pelo usuário, a tarefa do MCP
/// ou a primeira mensagem.
pub fn display_title(e: &Entry) -> Option<String> {
    e.custom_title.clone().or_else(|| e.task.clone()).or_else(|| e.title.clone())
}

/// Renomeia a conversa; vazio volta ao título automático.
pub fn rename(session: &str, title: &str) -> Result<(), String> {
    let t = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = (!t.is_empty()).then(|| cut(&t));
    let mut found = false;
    update(|list| {
        let Some(e) = list.iter_mut().find(|e| e.session == session) else { return false };
        e.custom_title = t;
        found = true;
        true
    });
    found.then_some(()).ok_or_else(|| "sessão não está no histórico".to_string())
}

/// Fixa ou solta a conversa no topo do Histórico.
pub fn pin(session: &str, pinned: bool) -> Result<(), String> {
    let mut found = false;
    update(|list| {
        let Some(e) = list.iter_mut().find(|e| e.session == session) else { return false };
        e.pinned = pinned;
        found = true;
        true
    });
    found.then_some(()).ok_or_else(|| "sessão não está no histórico".to_string())
}

/// Atividade na sessão (prompt enviado, resposta terminada). Guarda também o
/// caminho do transcript, que vem nos hooks.
pub fn touch(session: &str, transcript: Option<&str>) {
    let now = session::now();
    let transcript = transcript.filter(|t| t.ends_with(".jsonl")).map(PathBuf::from);
    update(|list| {
        let Some(e) = list.iter_mut().find(|e| e.session == session) else { return false };
        e.updated_at = now;
        if e.transcript.is_none() && transcript.is_some() {
            e.transcript = transcript;
        }
        true
    });
}

pub fn forget(session: &str) {
    update(|list| {
        let before = list.len();
        list.retain(|e| e.session != session);
        list.len() != before
    });
}

/// No Histórico ou, se não estiver lá, entre as conversas das rotinas.
pub fn find(session: &str) -> Option<Entry> {
    load()
        .into_iter()
        .find(|e| e.session == session)
        .or_else(|| routine_file().ok().map(|f| load_from(&f)).unwrap_or_default().into_iter().find(|e| e.session == session))
}

/// Lista para a interface, mais recente primeiro. Acha os títulos que
/// faltam no transcript e os guarda, para não ler de novo.
pub fn list() -> Vec<Entry> {
    let mut list = load();
    let mut found = false;
    for e in list.iter_mut().filter(|e| e.title.is_none() && e.task.is_none()) {
        let path = e.transcript.clone().or_else(|| default_transcript(&e.cwd, &e.session));
        if let Some(t) = path.as_deref().and_then(first_prompt) {
            e.title = Some(t);
            found = true;
        }
    }
    if found {
        let titles: Vec<(String, String)> =
            list.iter().filter_map(|e| Some((e.session.clone(), e.title.clone()?))).collect();
        update(|saved| {
            for e in saved.iter_mut().filter(|e| e.title.is_none()) {
                e.title = titles.iter().find(|(s, _)| *s == e.session).map(|(_, t)| t.clone());
            }
            true
        });
    }
    list.sort_by_key(|e| std::cmp::Reverse(e.updated_at));
    list
}

/// Mensagens que o chat mostra ao reabrir uma conversa.
const MAX_MESSAGES: usize = 400;
/// Saída de ferramenta muito longa é cortada: o chat só mostra o começo.
const MAX_TOOL_OUTPUT: usize = 8000;

/// Caminho do transcript de uma sessão guardada.
pub fn transcript_of(e: &Entry) -> Option<PathBuf> {
    e.transcript.clone().filter(|p| p.is_file()).or_else(|| default_transcript(&e.cwd, &e.session))
}

/// As mensagens de usuário e do Claude do transcript, no formato dos eventos
/// `user`/`assistant` do stream-json (o chat desenha os dois do mesmo jeito).
/// Pula metadados e conversas de subagentes; corta saídas longas.
pub fn messages(path: &Path) -> Vec<Value> {
    let Ok(f) = fs::File::open(path) else { return vec![] };
    let mut out = Vec::new();
    for line in BufReader::new(f).lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let kind = v["type"].as_str().unwrap_or_default();
        if !matches!(kind, "user" | "assistant") || v["isMeta"] == true || v["isSidechain"] == true {
            continue;
        }
        let mut message = v["message"].clone();
        if let Some(parts) = message["content"].as_array_mut() {
            for p in parts.iter_mut().filter(|p| p["type"] == "tool_result") {
                shorten_tool_output(&mut p["content"]);
            }
        }
        out.push(serde_json::json!({ "type": kind, "message": message }));
    }
    if out.len() > MAX_MESSAGES {
        out.drain(..out.len() - MAX_MESSAGES);
    }
    limit_images(&mut out, MAX_IMAGE_BYTES);
    out
}

/// Quanto de imagem (base64) mandar à interface ao reabrir uma conversa.
const MAX_IMAGE_BYTES: usize = 24 * 1024 * 1024;

/// As imagens mais recentes ficam; as que passam do limite viram "[imagem]".
fn limit_images(messages: &mut [Value], mut budget: usize) {
    for m in messages.iter_mut().rev() {
        let Some(parts) = m["message"]["content"].as_array_mut() else { continue };
        for p in parts.iter_mut().rev().filter(|p| p["type"] == "image") {
            let len = p["source"]["data"].as_str().map_or(0, str::len);
            if len > 0 && len <= budget {
                budget -= len;
            } else {
                budget = 0;
                *p = serde_json::json!({ "type": "text", "text": "[imagem]" });
            }
        }
    }
}

fn shorten_tool_output(content: &mut Value) {
    match content {
        Value::String(s) if s.chars().count() > MAX_TOOL_OUTPUT => {
            *s = s.chars().take(MAX_TOOL_OUTPUT).collect::<String>() + "\n[… cortado]";
        }
        Value::Array(items) => {
            for it in items.iter_mut() {
                if it["type"] == "text" {
                    shorten_tool_output(&mut it["text"]);
                } else if it["type"] == "image" {
                    *it = serde_json::json!({ "type": "text", "text": "[imagem]" });
                }
            }
        }
        _ => {}
    }
}

/// Onde o Claude Code guarda o transcript quando o hook não disse:
/// `~/.claude/projects/<pasta com tudo que não é letra ou número virando ->/<id>.jsonl`.
fn default_transcript(cwd: &Path, session: &str) -> Option<PathBuf> {
    if !session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let base = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(d) => PathBuf::from(d),
        None => crate::app::home()?.join(".claude"),
    };
    let slug: String = cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Some(base.join("projects").join(slug).join(format!("{session}.jsonl")))
}

/// Primeira mensagem que o usuário digitou: pula metadados, comandos
/// (`<command-name>`...) e respostas de ferramenta.
fn first_prompt(path: &Path) -> Option<String> {
    let f = fs::File::open(path).ok()?;
    for line in BufReader::new(f.take(MAX_TRANSCRIPT_BYTES)).lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["type"] != "user" || v["isMeta"] == true {
            continue;
        }
        let content = &v["message"]["content"];
        let text = match content {
            Value::String(s) => Some(s.as_str()),
            Value::Array(parts) => parts.iter().find(|p| p["type"] == "text").and_then(|p| p["text"].as_str()),
            _ => None,
        };
        let Some(text) = text.map(str::trim).filter(|t| !t.is_empty() && !t.starts_with('<')) else { continue };
        let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        return Some(cut(&one_line));
    }
    None
}

fn cut(s: &str) -> String {
    if s.chars().count() <= TITLE_CHARS {
        return s.to_string();
    }
    s.chars().take(TITLE_CHARS - 1).collect::<String>() + "…"
}

/// Resumo de uma chamada de ferramenta numa linha: o nome e o primeiro
/// campo que diz o que ela fez (comando, arquivo, busca, URL...).
fn tool_line(name: &str, input: &Value) -> String {
    let detail = ["command", "file_path", "notebook_path", "pattern", "url", "query", "description", "skill", "prompt"]
        .iter()
        .find_map(|k| input[*k].as_str())
        .or_else(|| input.as_object().and_then(|o| o.values().find_map(Value::as_str)))
        .map(|s| s.lines().next().unwrap_or_default().trim().to_string())
        .unwrap_or_default();
    let detail: String = if detail.chars().count() > 160 { detail.chars().take(159).collect::<String>() + "…" } else { detail };
    // Crase dentro do detalhe quebraria o `código` do Markdown.
    let detail = detail.replace('`', "'");
    if detail.is_empty() {
        format!("> Ferramenta: {name}")
    } else {
        format!("> Ferramenta: {name} — `{detail}`")
    }
}

/// A conversa inteira do transcript em Markdown, para exportar: mensagens do
/// usuário e do Claude, uma linha por ferramenta usada. Pula metadados,
/// comandos internos (`<command-name>`...), pensamento, saídas de
/// ferramenta e conversas de subagentes.
pub fn markdown(path: &Path, title: &str, agent: &str, cwd: &Path, exported_at: &str) -> io::Result<String> {
    let f = fs::File::open(path)?;
    let who = if agent.is_empty() { "Claude".to_string() } else { agent.rsplit(':').next().unwrap_or(agent).to_string() };
    let mut out = format!(
        "# {}\n\n- **Agente:** {who}\n- **Pasta:** `{}`\n- **Exportado em:** {exported_at}\n",
        title.trim(),
        cwd.display()
    );
    // Quem falou por último: o transcript grava cada bloco da resposta numa
    // linha, e o título "## Claude" sai uma vez só por resposta.
    let mut last = "";
    for line in BufReader::new(f).lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let kind = v["type"].as_str().unwrap_or_default();
        if !matches!(kind, "user" | "assistant") || v["isMeta"] == true || v["isSidechain"] == true {
            continue;
        }
        let content = &v["message"]["content"];
        let parts: Vec<Value> = match content {
            Value::String(s) => vec![serde_json::json!({ "type": "text", "text": s })],
            Value::Array(a) => a.clone(),
            _ => continue,
        };
        let mut body: Vec<String> = Vec::new();
        for p in &parts {
            match p["type"].as_str().unwrap_or_default() {
                "text" => {
                    let t = p["text"].as_str().unwrap_or_default().trim();
                    if !t.is_empty() && !(kind == "user" && t.starts_with('<')) {
                        body.push(t.to_string());
                    }
                }
                "image" => body.push("_[imagem]_".to_string()),
                "tool_use" | "server_tool_use" if kind == "assistant" => {
                    body.push(tool_line(p["name"].as_str().unwrap_or("?"), &p["input"]));
                }
                _ => {}
            }
        }
        if body.is_empty() {
            continue;
        }
        if kind != last {
            out.push_str(if kind == "user" { "\n---\n\n## Você\n\n" } else { "\n## Claude\n\n" });
            last = if kind == "user" { "user" } else { "assistant" };
        } else {
            out.push('\n');
        }
        out.push_str(&body.join("\n\n"));
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_atualiza_a_mesma_sessao_e_limita_o_tamanho() {
        let mut list = vec![];
        upsert(&mut list, "s1", "p:a", Path::new("/tmp"), None, 10);
        upsert(&mut list, "s1", "p:a", Path::new("/tmp"), None, 20);
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].started_at, list[0].updated_at), (10, 20));
        for i in 0..MAX_ENTRIES + 5 {
            upsert(&mut list, &format!("x{i}"), "p:a", Path::new("/tmp"), None, 100 + i as u64);
        }
        assert_eq!(list.len(), MAX_ENTRIES);
        assert!(!list.iter().any(|e| e.session == "s1"), "a mais antiga sai");
    }

    #[test]
    fn fixada_nao_sai_pelo_limite_e_titulo_proprio_vence() {
        let mut list = vec![];
        upsert(&mut list, "velha", "p:a", Path::new("/tmp"), Some("tarefa"), 1);
        list[0].pinned = true;
        for i in 0..MAX_ENTRIES + 5 {
            upsert(&mut list, &format!("x{i}"), "p:a", Path::new("/tmp"), None, 100 + i as u64);
        }
        assert_eq!(list.len(), MAX_ENTRIES);
        assert!(list.iter().any(|e| e.session == "velha"), "fixada fica mesmo sendo a mais antiga");
        let e = list.iter_mut().find(|e| e.session == "velha").unwrap();
        assert_eq!(display_title(e).as_deref(), Some("tarefa"));
        e.custom_title = Some("Meu nome".into());
        assert_eq!(display_title(e).as_deref(), Some("Meu nome"));
        // Campos novos não aparecem no JSON quando vazios (arquivo antigo igual).
        let j = serde_json::to_value(&list[list.len() - 1]).unwrap();
        assert!(j.get("pinned").is_none() && j.get("custom_title").is_none(), "{j}");
    }

    #[test]
    fn primeira_mensagem_pula_metadados_comandos_e_ferramentas() {
        let d = std::env::temp_dir().join(format!("colmeia-hist-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = d.join("s.jsonl");
        let lines = [
            r#"{"type":"summary"}"#,
            r#"{"type":"user","isMeta":true,"message":{"content":"Caveat"}}"#,
            r#"{"type":"user","message":{"content":"<command-name>/clear</command-name>"}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"x"}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"text","text":"  Audite o\n cluster de HML  "}]}}"#,
            r#"{"type":"user","message":{"content":"segunda"}}"#,
        ];
        fs::write(&p, lines.join("\n")).unwrap();
        assert_eq!(first_prompt(&p).as_deref(), Some("Audite o cluster de HML"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn titulo_longo_e_cortado_e_caminho_padrao_do_transcript() {
        let t = cut(&"a".repeat(200));
        assert_eq!(t.chars().count(), TITLE_CHARS);
        assert!(t.ends_with('…'));
        assert!(default_transcript(Path::new("/tmp"), "../x").is_none());
        let p = default_transcript(Path::new("/home/eu/meu proj"), "abc-1");
        if let Some(p) = p {
            assert!(p.ends_with("projects/-home-eu-meu-proj/abc-1.jsonl"), "{p:?}");
        }
    }

    #[test]
    fn imagens_antigas_saem_quando_passam_do_limite() {
        let msg = |d: &str| serde_json::json!({ "type": "user", "message": { "content": [{ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": d } }] } });
        let mut m = vec![msg("aaaa"), msg("bbbb"), msg("cccc")];
        limit_images(&mut m, 8);
        let kinds: Vec<_> = m.iter().map(|x| x["message"]["content"][0]["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["text", "image", "image"], "as mais recentes ficam");
    }

    #[test]
    fn conversa_exportada_em_markdown() {
        let d = std::env::temp_dir().join(format!("colmeia-md-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = d.join("s.jsonl");
        let lines = [
            r#"{"type":"summary"}"#,
            r#"{"type":"user","isMeta":true,"message":{"content":"Caveat"}}"#,
            r#"{"type":"user","message":{"content":"<command-name>/model</command-name>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"image","source":{"type":"base64","data":"AAAA"}},{"type":"text","text":"Liste os arquivos"}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"pensando"}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Vou listar."}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls `pwd`\nsegunda linha","description":"Lista"}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"a.txt"}]}}"#,
            r#"{"type":"assistant","isSidechain":true,"message":{"content":[{"type":"text","text":"subagente"}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Achei **a.txt**."}]}}"#,
            r#"{"type":"user","message":{"content":"Obrigado"}}"#,
        ];
        fs::write(&p, lines.join("\n")).unwrap();
        let md = markdown(&p, " Listar ", "meus:portfolio", Path::new("C:/proj"), "23/12/2026 10:00").unwrap();
        let want = "# Listar\n\n- **Agente:** portfolio\n- **Pasta:** `C:/proj`\n- **Exportado em:** 23/12/2026 10:00\n\
\n---\n\n## Você\n\n_[imagem]_\n\nListe os arquivos\n\
\n## Claude\n\nVou listar.\n\n> Ferramenta: Bash — `ls 'pwd'`\n\nAchei **a.txt**.\n\
\n---\n\n## Você\n\nObrigado\n";
        assert_eq!(md, want);
        assert!(markdown(&d.join("nao-existe.jsonl"), "x", "", Path::new("."), "").is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn mensagens_do_transcript_para_o_chat() {
        let d = std::env::temp_dir().join(format!("colmeia-msgs-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = d.join("s.jsonl");
        let longa = "x".repeat(MAX_TOOL_OUTPUT + 50);
        let lines = [
            r#"{"type":"summary"}"#.to_string(),
            r#"{"type":"user","isMeta":true,"message":{"content":"Caveat"}}"#.to_string(),
            r#"{"type":"user","message":{"role":"user","content":"oi"}}"#.to_string(),
            r#"{"type":"assistant","isSidechain":true,"message":{"content":[{"type":"text","text":"sub"}]}}"#.to_string(),
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{}}]}}"#.to_string(),
            format!(r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"t1","content":"{longa}"}}]}}}}"#),
        ];
        fs::write(&p, lines.join("\n")).unwrap();
        let m = messages(&p);
        assert_eq!(m.len(), 3, "{m:?}");
        assert_eq!(m[0]["message"]["content"], "oi");
        assert_eq!(m[1]["type"], "assistant");
        let out = m[2]["message"]["content"][0]["content"].as_str().unwrap();
        assert!(out.ends_with("[… cortado]") && out.chars().count() < MAX_TOOL_OUTPUT + 20);
        let _ = fs::remove_dir_all(&d);
    }
}
