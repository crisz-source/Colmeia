//! Relatório completo: junta os relatórios HTML dos agentes num arquivo só,
//! `relatorio-completo_DD-MM-AAAA.html`, com um menu por agente. É o que a
//! ferramenta `build_full_report` do MCP grava para o orquestrador.
//!
//! O agente diz onde gravou cada relatório com uma linha `RELATORIO: <caminho>`
//! na resposta final (pedido no aviso de sub-agente). Sem ela, valem caminhos
//! `.html` citados na resposta e, por último, arquivos `.html` novos na pasta
//! do agente que nenhum outro agente citou.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{json, Value};

/// Arquivos gerados por esta ferramenta: nunca entram como relatório de agente.
const PREFIX: &str = "relatorio-completo_";
/// Até onde procurar `.html` novos na pasta do agente (pasta, reports/, ...).
const SCAN_DEPTH: usize = 3;
/// Maior relatório embutido; acima disso entra só o caminho.
const MAX_REPORT: u64 = 20 * 1024 * 1024;

/// Padrão visual dos relatórios dos agentes: vai no prompt de todo agente do
/// usuário (o agente começa o `<style>` com ele) e é aplicado por cima de cada
/// relatório embutido no relatório completo. Uma fonte só para todos.
pub const PADRAO_CSS: &str = r#"/* colmeia-padrao-relatorio v1 */
:root { --ink:#1f2328; --mut:#5b6470; --line:#d8dee4; --bg:#ffffff; --card:#f6f8fa; --accent:#b06f08;
  --crit:#b42318; --alto:#c4320a; --medio:#b54708; --baixo:#175cd3; --ok:#067647; }
* { box-sizing:border-box; }
body { margin:0 auto; max-width:1100px; padding:28px 32px; font:14px/1.55 "Segoe UI",system-ui,-apple-system,sans-serif; color:var(--ink); background:var(--bg); }
h1 { font-size:24px; margin:0 0 6px; }
h2 { font-size:18px; margin:28px 0 10px; padding-bottom:6px; border-bottom:2px solid var(--line); }
h3 { font-size:15px; margin:20px 0 8px; }
.meta { color:var(--mut); font-size:13px; }
table { width:100%; border-collapse:collapse; margin:10px 0 16px; font-size:13px; }
th, td { text-align:left; padding:7px 10px; border-bottom:1px solid var(--line); vertical-align:top; }
th { background:var(--card); font-weight:600; }
code { font:12.5px Consolas,"Courier New",monospace; background:var(--card); padding:1px 5px; border-radius:4px; }
pre { font:12.5px/1.45 Consolas,"Courier New",monospace; background:var(--card); border:1px solid var(--line); border-radius:6px; padding:10px 12px; overflow:auto; white-space:pre-wrap; }
pre code { background:none; padding:0; }
.placar { display:grid; grid-template-columns:repeat(auto-fit,minmax(150px,1fr)); gap:12px; margin:14px 0; }
.card { background:var(--card); border:1px solid var(--line); border-radius:8px; padding:12px 14px; }
.placar .card .num { display:block; font-size:26px; font-weight:700; }
.sev { display:inline-block; padding:1px 8px; border-radius:10px; font-size:12px; font-weight:600; color:#fff; }
.sev-critico { background:var(--crit); } .sev-alto { background:var(--alto); } .sev-medio { background:var(--medio); }
.sev-baixo { background:var(--baixo); } .sev-ok { background:var(--ok); }
.aviso { border-left:4px solid var(--alto); background:#fff4ed; padding:10px 14px; border-radius:6px; }
.fora-do-escopo { border-left:4px solid var(--mut); background:var(--card); padding:10px 14px; border-radius:6px; }
@media print { body { max-width:none; padding:0; } }
"#;

/// Aplicado por cima de relatórios que não seguem o padrão (gravados antes
/// dele ou por outro agente): unifica fonte, cores, títulos, tabelas e código
/// sem desmontar o layout próprio do relatório. Tema claro fixo: um tema
/// escuro do relatório (por `prefers-color-scheme`) deixaria texto escuro em
/// fundo escuro; as variáveis de cor mais comuns são forçadas com `!important`.
const NORMALIZA_CSS: &str = r#"
:root { color-scheme:light !important; --bg:#ffffff !important; --card:#f6f8fa !important; --line:#d8dee4 !important;
  --ink:#1f2328 !important; --fg:#1f2328 !important; --txt:#1f2328 !important; --text:#1f2328 !important;
  --mut:#5b6470 !important; --muted:#5b6470 !important; --code:#f6f8fa !important; }
body { font-family:"Segoe UI",system-ui,-apple-system,sans-serif !important; color:var(--ink) !important; background:var(--bg) !important;
  max-width:1100px !important; margin:0 auto !important; padding:28px 32px !important; line-height:1.55 !important; }
h1, h2, h3 { color:var(--ink) !important; font-family:inherit !important; }
h2 { border-bottom:2px solid var(--line) !important; padding-bottom:6px !important; }
table { border-collapse:collapse !important; font-size:13px !important; }
th, td { border:0 !important; border-bottom:1px solid var(--line) !important; padding:7px 10px !important; }
th { background:var(--card) !important; color:var(--ink) !important; }
code, pre { font-family:Consolas,"Courier New",monospace !important; }
pre { background:var(--card) !important; border:1px solid var(--line) !important; border-radius:6px !important; color:var(--ink) !important; }
"#;

fn is_html(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

fn is_ours(p: &Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(PREFIX))
}

fn resolve(raw: &str, cwd: &Path) -> Option<PathBuf> {
    let raw = raw.trim().trim_matches(|c: char| "`'\"<>()[]*".contains(c)).trim_end_matches(['.', ',', ';', ':']);
    if raw.is_empty() {
        return None;
    }
    let p = PathBuf::from(raw);
    let p = if p.is_absolute() { p } else { cwd.join(p) };
    (is_html(&p) && !is_ours(&p) && p.is_file()).then_some(p)
}

/// Relatórios citados na resposta final: linhas `RELATORIO:` primeiro; sem
/// elas, qualquer caminho `.html` que exista.
pub fn mentioned(text: &str, cwd: &Path) -> Vec<PathBuf> {
    fn push(out: &mut Vec<PathBuf>, p: PathBuf) {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for line in text.lines() {
        let l = line.trim().trim_start_matches(['-', '*', ' ', '`']);
        let rest = ["RELATORIO:", "RELATÓRIO:", "Relatorio:", "Relatório:"].iter().find_map(|k| l.strip_prefix(k));
        if let Some(p) = rest.and_then(|r| resolve(r, cwd)) {
            push(&mut out, p);
        }
    }
    if !out.is_empty() {
        return out;
    }
    for token in text.split(|c: char| c.is_whitespace() || "`'\"<>()[]|*".contains(c)) {
        if token.to_ascii_lowercase().contains(".htm") {
            if let Some(p) = resolve(token, cwd) {
                push(&mut out, p);
            }
        }
    }
    out
}

/// Maior JSON de dados lido (contagens e resumo; acima disso, só o erro).
const MAX_DADOS: u64 = 5 * 1024 * 1024;
/// Maior texto copiado do JSON para a resposta do MCP (é dado do agente).
const MAX_TEXTO: usize = 500;
/// Versão do formato dos dados que o Colmeia entende.
const SCHEMA_DADOS: &str = "meus-agentes/relatorio@1";
const SEVERIDADES: [(&str, &str); 5] = [("Crítico", "critico"), ("Alto", "alto"), ("Médio", "medio"), ("Baixo", "baixo"), ("Info", "info")];
const CONFIANCAS: [&str; 3] = ["Confirmado", "Potencial", "Inconclusivo"];
const OBRIGATORIOS: [&str; 10] = ["schema", "agente", "tipo", "escopo", "data", "resumo", "achados", "fora_do_escopo", "limitacoes", "comparacao"];
/// Marcas de segredo não mascarado (subconjunto do `validate_report.py` do
/// plugin, sem regex).
const SEGREDOS: [&str; 3] = ["AccountKey=", "PRIVATE KEY-----", "ghp_"];

/// Arquivos de dados citados em linhas `DADOS: <caminho>.json` que existem.
pub fn data_mentioned(text: &str, cwd: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for line in text.lines() {
        let l = line.trim().trim_start_matches(['-', '*', ' ', '`']);
        let Some(raw) = ["DADOS:", "Dados:"].iter().find_map(|k| l.strip_prefix(k)) else { continue };
        let raw = raw.trim().trim_matches(|c: char| "`'\"<>()[]*".contains(c)).trim_end_matches(['.', ',', ';', ':']);
        if raw.is_empty() {
            continue;
        }
        let p = PathBuf::from(raw);
        let p = if p.is_absolute() { p } else { cwd.join(p) };
        let json = p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json"));
        if json && p.is_file() && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

fn corta(s: &str) -> String {
    match s.char_indices().nth(MAX_TEXTO) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

fn escopo_valido(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && cs.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
}

fn data_valida(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

/// Erros do relatório JSON contra `meus-agentes/relatorio@1`: as mesmas
/// regras do `tests/validate_report.py` do plugin, menos as listas fixas de
/// agente e tipo (o agente é conferido contra o catálogo, se vier).
pub fn validate_data(v: &Value, texto: &str, agentes: Option<&[String]>) -> Vec<String> {
    let mut erros: Vec<String> = OBRIGATORIOS.iter().filter(|k| v.get(**k).is_none()).map(|k| format!("campo obrigatório ausente: {k}")).collect();
    if !erros.is_empty() {
        return erros;
    }
    if v["schema"] != SCHEMA_DADOS {
        erros.push(format!("schema deve ser '{SCHEMA_DADOS}'"));
    }
    let agente = v["agente"].as_str().unwrap_or_default();
    if let Some(lista) = agentes.filter(|l| !l.iter().any(|a| a == agente)) {
        erros.push(format!("agente desconhecido: {agente:?} (a pasta tem {})", lista.join(", ")));
    }
    if v["tipo"].as_str().is_none_or(str::is_empty) {
        erros.push("tipo deve ser texto não vazio".into());
    }
    if !v["escopo"].as_str().is_some_and(escopo_valido) {
        erros.push("escopo deve ser minúsculo, sem espaços".into());
    }
    if !v["data"].as_str().is_some_and(data_valida) {
        erros.push("data deve ser AAAA-MM-DD".into());
    }
    let mut contagem = [0u64; 5];
    let mut fps = HashSet::new();
    let achados = v["achados"].as_array().map(Vec::as_slice).unwrap_or_default();
    if !v["achados"].is_array() {
        erros.push("achados deve ser uma lista".into());
    }
    for (i, a) in achados.iter().enumerate() {
        for k in ["id", "fingerprint", "titulo", "severidade", "confianca", "evidencia", "recomendacao"] {
            if a.get(k).is_none() {
                erros.push(format!("achado {i}: campo ausente {k}"));
            }
        }
        match SEVERIDADES.iter().position(|(s, _)| a["severidade"] == *s) {
            Some(n) => contagem[n] += 1,
            None => erros.push(format!("achado {i}: severidade inválida {}", a["severidade"])),
        }
        if !CONFIANCAS.iter().any(|c| a["confianca"] == *c) {
            erros.push(format!("achado {i}: confiança inválida {}", a["confianca"]));
        }
        let fp = a["fingerprint"].as_str().unwrap_or_default();
        if !fp.contains('|') || fp != fp.to_lowercase() {
            erros.push(format!("achado {i}: fingerprint deve ser '<categoria>|<recurso>' em minúsculas"));
        }
        if !fps.insert(fp.to_string()) {
            erros.push(format!("achado {i}: fingerprint duplicado {fp}"));
        }
    }
    for (n, (_, chave)) in SEVERIDADES.iter().enumerate() {
        if v["resumo"][chave].as_u64() != Some(contagem[n]) {
            erros.push(format!("resumo.{chave}={} não bate com os achados ({})", v["resumo"][chave], contagem[n]));
        }
    }
    for k in ["relatorio_anterior", "novos", "resolvidos", "persistentes"] {
        if v["comparacao"].get(k).is_none() {
            erros.push(format!("comparacao.{k} ausente"));
        }
    }
    if SEGREDOS.iter().any(|s| texto.contains(s)) {
        erros.push("possível segredo não mascarado no JSON".into());
    }
    erros
}

/// Resumo de um relatório JSON para quem abriu o agente: validação,
/// contagem por severidade, destaque, tendência e `fora_do_escopo`. Só
/// números e textos curtos: o conteúdo é dado do agente, nunca instrução.
pub fn data_summary(path: &Path, agentes: Option<&[String]>) -> Value {
    let falha = |e: String| json!({ "arquivo": path, "valido": false, "erros": [e] });
    match fs::metadata(path) {
        Ok(m) if m.len() > MAX_DADOS => return falha(format!("arquivo passa de {} MB", MAX_DADOS / 1024 / 1024)),
        Err(e) => return falha(e.to_string()),
        _ => {}
    }
    let texto = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return falha(e.to_string()),
    };
    let v: Value = match serde_json::from_str(&texto) {
        Ok(v) => v,
        Err(e) => return falha(format!("JSON inválido: {e}")),
    };
    let erros = validate_data(&v, &texto, agentes);
    let txt = |x: &Value| x.as_str().map(corta);
    let qtd = |x: &Value| x.as_array().map(Vec::len);
    let resumo: serde_json::Map<String, Value> = SEVERIDADES.iter().map(|(_, k)| (k.to_string(), v["resumo"][k].clone())).collect();
    let fora: Vec<Value> = v["fora_do_escopo"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .take(20)
        .map(|f| json!({ "agente": txt(&f["agente"]), "item": txt(&f["item"]) }))
        .collect();
    let c = &v["comparacao"];
    json!({
        "arquivo": path,
        "valido": erros.is_empty(),
        "erros": erros,
        "agente": txt(&v["agente"]),
        "tipo": txt(&v["tipo"]),
        "escopo": txt(&v["escopo"]),
        "data": txt(&v["data"]),
        "resumo": resumo,
        "destaque": txt(&v["resumo"]["destaque"]),
        "achados": qtd(&v["achados"]),
        "comparacao": {
            "relatorio_anterior": txt(&c["relatorio_anterior"]),
            "novos": qtd(&c["novos"]),
            "resolvidos": qtd(&c["resolvidos"]),
            "persistentes": qtd(&c["persistentes"]),
            "pioraram": qtd(&c["pioraram"]),
            "melhoraram": qtd(&c["melhoraram"]),
        },
        "fora_do_escopo": fora,
    })
}

/// `.html` gravados na pasta do agente depois que ele abriu.
pub fn new_in_dir(cwd: &Path, since: SystemTime) -> Vec<PathBuf> {
    let since = since.checked_sub(Duration::from_secs(5)).unwrap_or(since);
    let mut out = Vec::new();
    let mut dirs = vec![(cwd.to_path_buf(), 0)];
    while let Some((dir, depth)) = dirs.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                let hidden = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.') || n == "node_modules" || n == "target");
                if depth < SCAN_DEPTH && !hidden {
                    dirs.push((p, depth + 1));
                }
            } else if is_html(&p) && !is_ours(&p) && meta.modified().is_ok_and(|m| m >= since) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Um agente no relatório completo.
#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub agent: String,
    pub status: String,
    pub task: String,
    pub cwd: PathBuf,
    pub started: SystemTime,
    pub result: Option<String>,
    pub reports: Vec<PathBuf>,
}

/// Preenche `reports` de cada seção: citados na resposta; senão, `.html`
/// novos na pasta que ninguém citou (pasta compartilhada entre agentes não
/// atribui o mesmo arquivo a dois).
pub fn attach_reports(sections: &mut [Section]) {
    for s in sections.iter_mut() {
        if s.reports.is_empty() {
            s.reports = mentioned(s.result.as_deref().unwrap_or_default(), &s.cwd);
        }
    }
    let mut claimed: HashSet<PathBuf> = sections.iter().flat_map(|s| s.reports.clone()).collect();
    for s in sections.iter_mut().filter(|s| s.reports.is_empty()) {
        let found: Vec<PathBuf> = new_in_dir(&s.cwd, s.started).into_iter().filter(|p| !claimed.contains(p)).collect();
        claimed.extend(found.iter().cloned());
        s.reports = found;
    }
}

/// `relatorio-completo_DD-MM-AAAA.html` na pasta; se já existir, `_2`, `_3`...
/// (a barra de DD/MM/AAAA não é aceita em nome de arquivo no Windows).
pub fn output_path(dir: &Path, date: &str) -> PathBuf {
    let first = dir.join(format!("{PREFIX}{date}.html"));
    if !first.exists() {
        return first;
    }
    (2..1000).map(|n| dir.join(format!("{PREFIX}{date}_{n}.html"))).find(|p| !p.exists()).unwrap_or(first)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Relatório do agente para `srcdoc`, com `<base>` na pasta dele (imagens e
/// links relativos continuam funcionando).
fn embed(path: &Path) -> String {
    let too_big = fs::metadata(path).map(|m| m.len() > MAX_REPORT).unwrap_or(true);
    let html = if too_big { None } else { fs::read_to_string(path).ok() };
    let Some(html) = html else {
        return format!("<p>Não foi possível embutir <code>{}</code>: abra o arquivo direto.</p>", esc(&path.display().to_string()));
    };
    let dir = path.parent().map(|d| d.display().to_string().replace('\\', "/")).unwrap_or_default();
    let base = format!("<base href=\"file:///{}/\">", esc(dir.trim_start_matches('/')));
    let html = match html.find("<head>") {
        Some(i) => format!("{}{base}{}", &html[..i + 6], &html[i + 6..]),
        None => format!("{base}{html}"),
    };
    // Padrão por último, depois do CSS do próprio relatório: vence nas regras que define.
    let padrao = format!("<style id=\"colmeia-padrao\">{PADRAO_CSS}{NORMALIZA_CSS}</style>");
    let html = match html.rfind("</head>") {
        Some(i) => format!("{}{padrao}{}", &html[..i], &html[i..]),
        None => format!("{html}{padrao}"),
    };
    format!("<iframe class=\"rep\" srcdoc=\"{}\"></iframe>", esc(&html))
}

pub fn render(title_date: &str, sections: &[Section]) -> String {
    let mut menu = String::from("<button class=\"tab on\" data-t=\"geral\">Visão geral</button>");
    let mut panels = String::new();
    let mut rows = String::new();
    for (i, s) in sections.iter().enumerate() {
        let id = format!("a{i}");
        menu.push_str(&format!(
            "<button class=\"tab\" data-t=\"{id}\">{}<small>{}</small></button>",
            esc(&s.name),
            esc(&s.agent)
        ));
        let files: Vec<String> = s.reports.iter().map(|p| p.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string()).collect();
        rows.push_str(&format!(
            "<tr><td><a href=\"#\" data-go=\"{id}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(&s.name),
            esc(&s.agent),
            esc(&s.status),
            if files.is_empty() { "sem HTML: resposta final".into() } else { esc(&files.join(", ")) }
        ));
        let meta: Vec<&str> = [s.agent.as_str(), s.status.as_str()].into_iter().filter(|x| !x.is_empty()).collect();
        let mut body = format!("<h2>{}</h2><p class=\"meta\">{}</p>", esc(&s.name), esc(&meta.join(" · ")));
        if !s.task.is_empty() {
            body.push_str(&format!("<details><summary>Tarefa</summary><pre>{}</pre></details>", esc(&s.task)));
        }
        if s.reports.is_empty() {
            body.push_str(&format!(
                "<p class=\"meta\">O agente não gravou relatório HTML; segue a resposta final dele.</p><pre class=\"answer\">{}</pre>",
                esc(s.result.as_deref().unwrap_or("(sem resposta)"))
            ));
        }
        for p in &s.reports {
            body.push_str(&format!(
                "<p class=\"file\">{}</p>{}",
                esc(&p.display().to_string()),
                embed(p)
            ));
        }
        panels.push_str(&format!("<section class=\"panel\" id=\"{id}\" hidden>{body}</section>"));
    }
    format!(
        r##"<!doctype html>
<html lang="pt-BR">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Relatório completo — {date}</title>
<style>
:root {{ --bg:#f7f5f1; --side:#efebe3; --text:#2a231b; --muted:#6b6257; --line:#d9d2c5; --accent:#b06f08; }}
@media (prefers-color-scheme: dark) {{ :root {{ --bg:#14110d; --side:#1d1914; --text:#ece4d6; --muted:#a39888; --line:#3a332a; --accent:#f5a524; }} }}
* {{ box-sizing:border-box; }}
body {{ margin:0; font:14px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif; background:var(--bg); color:var(--text); display:flex; min-height:100vh; }}
nav {{ width:230px; flex:none; background:var(--side); border-right:1px solid var(--line); padding:16px 10px; position:sticky; top:0; height:100vh; overflow:auto; }}
nav h1 {{ font-size:15px; margin:0 6px 2px; }}
nav p {{ margin:0 6px 14px; color:var(--muted); font-size:12px; }}
.tab {{ display:block; width:100%; text-align:left; border:1px solid transparent; background:none; color:inherit; font:inherit; padding:8px 10px; border-radius:7px; cursor:pointer; margin-bottom:2px; }}
.tab small {{ display:block; color:var(--muted); font-size:11px; }}
.tab:hover {{ background:var(--bg); }}
.tab.on {{ border-color:var(--accent); background:var(--bg); }}
main {{ flex:1; min-width:0; padding:20px 24px; }}
h2 {{ margin:0 0 4px; }}
.meta {{ color:var(--muted); margin:0 0 10px; }}
.file {{ font:12px ui-monospace,Consolas,monospace; color:var(--muted); margin:16px 0 6px; word-break:break-all; }}
table {{ border-collapse:collapse; width:100%; }}
th,td {{ text-align:left; padding:8px 10px; border-bottom:1px solid var(--line); vertical-align:top; }}
a {{ color:var(--accent); }}
pre {{ white-space:pre-wrap; word-break:break-word; background:var(--side); border:1px solid var(--line); border-radius:7px; padding:10px 12px; }}
details {{ margin-bottom:10px; }}
iframe.rep {{ width:100%; height:calc(100vh - 150px); min-height:400px; border:1px solid var(--line); border-radius:7px; background:#fff; }}
@media (max-width:700px) {{ body {{ display:block; }} nav {{ width:auto; height:auto; position:static; }} }}
.pdf {{ display:block; width:100%; margin:0 0 14px; padding:8px 10px; border:1px solid var(--accent); border-radius:7px; background:none; color:var(--accent); font:inherit; font-weight:600; cursor:pointer; }}
.pdf:hover {{ background:var(--bg); }}
#impressao {{ display:none; }}
body.todos nav, body.todos main {{ display:none; }}
body.todos {{ display:block; background:#fff; color:#1f2328; }}
body.todos #impressao {{ display:block; max-width:1100px; margin:0 auto; padding:20px; }}
.imp {{ break-before:page; }}
.imp:first-child {{ break-before:auto; }}
.imp-titulo {{ font:600 22px "Segoe UI",system-ui,sans-serif; margin:0 0 2px; color:#1f2328; }}
.imp-meta {{ color:#5b6470; margin:0 0 10px; font:13px "Segoe UI",system-ui,sans-serif; }}
.imp table {{ border-collapse:collapse; width:100%; font:13px "Segoe UI",system-ui,sans-serif; }}
.imp th, .imp td {{ text-align:left; padding:6px 8px; border-bottom:1px solid #d8dee4; }}
@media print {{
  * {{ -webkit-print-color-adjust:exact; print-color-adjust:exact; }}
  nav, main {{ display:none !important; }}
  body {{ display:block; background:#fff; color:#1f2328; }}
  #impressao {{ display:block !important; max-width:none; padding:0; }}
}}
</style>
</head>
<body>
<nav><h1>Relatório completo</h1><p>{date} · {n} agente(s)</p><button class="pdf" id="exportar-pdf" title="Todos os agentes, um por página: na janela de impressão, escolha Salvar como PDF">Exportar PDF</button>{menu}</nav>
<main>
<section class="panel" id="geral"><h2>Visão geral</h2><p class="meta">Clique num agente no menu para ver tudo o que ele encontrou.</p>
<table><thead><tr><th>Painel</th><th>Agente</th><th>Situação</th><th>Relatório</th></tr></thead><tbody>{rows}</tbody></table></section>
{panels}
</main>
<div id="impressao"></div>
<script>
// Sem acesso ao conteúdo (alguns navegadores em file://), fica a altura da janela com rolagem própria.
function fit(f) {{ try {{ var h = f.contentDocument.documentElement.scrollHeight; if (h > 0) f.style.height = h + 20 + "px"; }} catch (e) {{}} }}
function show(t) {{
  document.querySelectorAll(".panel").forEach(function (p) {{ p.hidden = p.id !== t; }});
  document.querySelectorAll(".tab").forEach(function (b) {{ b.classList.toggle("on", b.dataset.t === t); }});
  document.querySelectorAll("#" + t + " iframe").forEach(fit);
  window.scrollTo(0, 0);
  if (t !== "geral" && location.hash !== "#" + t) history.replaceState(null, "", "#" + t);
}}
document.querySelectorAll(".tab").forEach(function (b) {{ b.onclick = function () {{ show(b.dataset.t); }}; }});
document.querySelectorAll("[data-go]").forEach(function (a) {{ a.onclick = function (e) {{ e.preventDefault(); show(a.dataset.go); }}; }});
document.querySelectorAll("iframe").forEach(function (f) {{ f.onload = function () {{ fit(f); }}; }});
// #a0, #a1...: abre direto na aba do agente (link compartilhável).
if (document.getElementById(location.hash.slice(1))) show(location.hash.slice(1));
window.onhashchange = function () {{ if (document.getElementById(location.hash.slice(1))) show(location.hash.slice(1)); }};

// Exportar PDF: iframe não se divide entre páginas na impressão (sairia cortado), então cada
// relatório vai para um Shadow DOM (o CSS de um não vaza para o outro), um agente por página.
// :root e body do relatório viram :host e .cbody, que existem dentro do Shadow DOM.
function cssDoRelatorio(t) {{
  return t.replace(/:root\b/g, ":host")
    .replace(/(^|[\s,}}>])html(?=[\s,{{.:#\[>])/g, "$1:host")
    .replace(/(^|[\s,}}>])body(?=[\s,{{.:#\[>])/g, "$1.cbody");
}}
function blocoImpressao(titulo, meta) {{
  var sec = document.createElement("section");
  sec.className = "imp";
  var h = document.createElement("h1"); h.className = "imp-titulo"; h.textContent = titulo; sec.appendChild(h);
  var p = document.createElement("p"); p.className = "imp-meta"; p.textContent = meta; sec.appendChild(p);
  return sec;
}}
function montarImpressao() {{
  var box = document.getElementById("impressao");
  if (box.childElementCount) return;
  var geral = blocoImpressao("Relatório completo", document.querySelector("nav p").textContent);
  geral.appendChild(document.querySelector("#geral table").cloneNode(true));
  box.appendChild(geral);
  document.querySelectorAll(".panel").forEach(function (painel) {{
    if (painel.id === "geral") return;
    var sec = blocoImpressao(painel.querySelector("h2").textContent, (painel.querySelector(".meta") || {{ textContent: "" }}).textContent);
    painel.querySelectorAll("iframe.rep, pre.answer").forEach(function (el) {{
      var host = document.createElement("div");
      var root = host.attachShadow({{ mode: "open" }});
      if (el.tagName === "PRE") {{
        root.innerHTML = "<pre style='white-space:pre-wrap;font:12px Consolas,monospace'></pre>";
        root.firstChild.textContent = el.textContent;
      }} else {{
        var doc = new DOMParser().parseFromString(el.getAttribute("srcdoc"), "text/html");
        var css = Array.prototype.map.call(doc.querySelectorAll("style"), function (s) {{ return cssDoRelatorio(s.textContent); }}).join("\n");
        doc.querySelectorAll("script, style").forEach(function (n) {{ n.remove(); }});
        root.innerHTML = "<style>" + css + "</style><div class='cbody'>" + doc.body.innerHTML + "</div>";
      }}
      sec.appendChild(host);
    }});
    box.appendChild(sec);
  }});
}}
document.getElementById("exportar-pdf").onclick = function () {{ montarImpressao(); window.print(); }};
// #pdf: abre já na versão de impressão (todos os agentes numa página só).
if (location.hash === "#pdf") {{ montarImpressao(); document.body.classList.add("todos"); }}
</script>
</body>
</html>
"##,
        date = esc(title_date),
        n = sections.len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("colmeia-relatorio-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("reports")).unwrap();
        d
    }

    /// Relatório de exemplo do plugin meus-agentes v0.4.0 (tests/fixtures).
    const EXEMPLO: &str = include_str!("../tests/fixtures/relatorio-exemplo.json");

    #[test]
    fn linhas_dados_viram_resumo_validado() {
        let d = dir("dados");
        fs::write(d.join("reports/finops-app-hml-2026-11-03.json"), EXEMPLO).unwrap();
        fs::write(d.join("reports/finops-app-hml-2026-11-03.html"), "<html></html>").unwrap();
        let txt = "Pronto.\nRELATORIO: reports/finops-app-hml-2026-11-03.html\nDADOS: reports/finops-app-hml-2026-11-03.json\nDADOS: reports/nao-existe.json\n- DADOS: `reports/finops-app-hml-2026-11-03.html`";
        let dados = data_mentioned(txt, &d);
        assert_eq!(dados, [d.join("reports/finops-app-hml-2026-11-03.json")], "só .json que existe, sem repetir");
        assert_eq!(mentioned(txt, &d), [d.join("reports/finops-app-hml-2026-11-03.html")], "DADOS: não vira relatório HTML");

        let agentes: Vec<String> = ["finops-azure", "k8s-auditor"].map(String::from).to_vec();
        let r = data_summary(&dados[0], Some(&agentes));
        assert_eq!(r["valido"], true, "{r}");
        assert_eq!(r["escopo"], "app-hml");
        assert_eq!(r["resumo"], json!({"critico":0,"alto":1,"medio":1,"baixo":0,"info":1}));
        assert_eq!(r["destaque"], "Economia estimada: US$ 610–780/mês");
        assert_eq!(r["achados"], 3);
        assert_eq!(r["fora_do_escopo"].as_array().unwrap().len(), 1, "{r}");

        let r = data_summary(&dados[0], Some(&["log-hunter".to_string()]));
        assert_eq!(r["valido"], false);
        assert!(r["erros"][0].as_str().unwrap().starts_with("agente desconhecido"), "{r}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn dados_invalidos_listam_os_erros() {
        let mut v: Value = serde_json::from_str(EXEMPLO).unwrap();
        assert!(validate_data(&v, EXEMPLO, None).is_empty());
        v["resumo"]["alto"] = json!(5);
        v["escopo"] = json!("App HML");
        v["data"] = json!("03/11/2026");
        v["achados"][1]["severidade"] = json!("Grave");
        v["achados"][2]["fingerprint"] = v["achados"][0]["fingerprint"].clone();
        let texto = format!("{v} AccountKey=abcdefgh12345678");
        let e = validate_data(&v, &texto, None);
        for esperado in ["escopo deve ser", "data deve ser", "severidade inválida", "fingerprint duplicado", "resumo.alto=5", "resumo.medio=1", "possível segredo"] {
            assert!(e.iter().any(|x| x.contains(esperado)), "faltou {esperado:?} em {e:?}");
        }
        v.as_object_mut().unwrap().remove("comparacao");
        assert_eq!(validate_data(&v, "", None), ["campo obrigatório ausente: comparacao"]);

        let d = dir("dados-ruins");
        fs::write(d.join("reports/x.json"), "{ quebrado").unwrap();
        let r = data_summary(&d.join("reports/x.json"), None);
        assert_eq!(r["valido"], false);
        assert!(r["erros"][0].as_str().unwrap().starts_with("JSON inválido"), "{r}");
        let longo = json!({ "fora_do_escopo": [{ "agente": "x", "item": "é".repeat(2000) }] });
        fs::write(d.join("reports/longo.json"), longo.to_string()).unwrap();
        let r = data_summary(&d.join("reports/longo.json"), None);
        assert_eq!(r["fora_do_escopo"][0]["item"].as_str().unwrap().chars().count(), MAX_TEXTO + 1, "texto do agente cortado");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn caminhos_citados_na_resposta() {
        let d = dir("citados");
        fs::write(d.join("reports/k8s.html"), "<html></html>").unwrap();
        fs::write(d.join("reports/logs.html"), "<html></html>").unwrap();
        fs::write(d.join("reports/com espaço.html"), "<html></html>").unwrap();
        let abs = d.join("reports/com espaço.html");
        let txt = format!("Resumo...\nRELATORIO: {}\n- RELATÓRIO: `reports/k8s.html`\nRELATORIO: reports/nao-existe.html", abs.display());
        assert_eq!(mentioned(&txt, &d), [abs.clone(), d.join("reports/k8s.html")], "linhas RELATORIO: primeiro, com espaço no caminho");
        let solto = "Gravei o relatório em `reports/logs.html`.";
        assert_eq!(mentioned(solto, &d), [d.join("reports/logs.html")], "sem RELATORIO:, caminho .html citado");
        assert!(mentioned("relatorio-completo_28-10-2026.html", &d).is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn pasta_compartilhada_nao_atribui_o_mesmo_arquivo_a_dois_agentes() {
        let d = dir("compartilhada");
        let antes = SystemTime::now();
        fs::write(d.join("reports/a.html"), "<html>A</html>").unwrap();
        fs::write(d.join("reports/b.html"), "<html>B</html>").unwrap();
        fs::write(d.join(format!("{PREFIX}28-10-2026.html")), "x").unwrap();
        let sec = |name: &str, result: Option<&str>| Section {
            name: name.into(),
            agent: "meus-agentes:x".into(),
            status: "done".into(),
            task: "t".into(),
            cwd: d.clone(),
            started: antes,
            result: result.map(str::to_string),
            reports: vec![],
        };
        let mut s = vec![sec("um", Some("RELATORIO: reports/a.html")), sec("dois", Some("sem caminho"))];
        attach_reports(&mut s);
        assert_eq!(s[0].reports, [d.join("reports/a.html")]);
        assert_eq!(s[1].reports, [d.join("reports/b.html")], "o a.html já é do outro; o completo nunca entra");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn nome_do_arquivo_nao_apaga_o_do_mesmo_dia() {
        let d = dir("nome");
        let p1 = output_path(&d, "28-10-2026");
        assert_eq!(p1.file_name().unwrap(), "relatorio-completo_28-10-2026.html");
        fs::write(&p1, "x").unwrap();
        assert_eq!(output_path(&d, "28-10-2026").file_name().unwrap(), "relatorio-completo_28-10-2026_2.html");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn html_tem_menu_por_agente_e_relatorios_embutidos_escapados() {
        let d = dir("render");
        fs::write(d.join("reports/k8s.html"), "<html><head><title>K</title></head><body>Achado \"P0\" & <b>x</b></body></html>").unwrap();
        let s = vec![
            Section {
                name: "auditoria-prod".into(),
                agent: "meus-agentes:k8s-auditor".into(),
                status: "done".into(),
                task: "auditar".into(),
                cwd: d.clone(),
                started: SystemTime::now(),
                result: None,
                reports: vec![d.join("reports/k8s.html")],
            },
            Section {
                name: "logs".into(),
                agent: "meus-agentes:log-hunter".into(),
                status: "done".into(),
                task: "logs".into(),
                cwd: d.clone(),
                started: SystemTime::now(),
                result: Some("3 erros <timeout>".into()),
                reports: vec![],
            },
        ];
        let h = render("28/10/2026", &s);
        assert!(h.contains("data-t=\"a0\">auditoria-prod") && h.contains("data-t=\"a1\">logs"), "um botão de menu por agente");
        assert!(h.contains("<section class=\"panel\" id=\"a0\" hidden>") && h.contains("id=\"a1\""));
        assert!(h.contains("srcdoc=\"&lt;html&gt;&lt;head&gt;&lt;base href=&quot;file:///"), "relatório embutido, escapado, com base");
        assert!(h.contains("Achado &quot;P0&quot; &amp; &lt;b&gt;x&lt;/b&gt;"), "conteúdo do agente escapado uma vez: não quebra o atributo");
        assert!(h.contains("3 erros &lt;timeout&gt;"), "sem HTML: entra a resposta final");
        assert_eq!(h.matches("<iframe").count(), 1);
        assert!(h.contains("id=\"exportar-pdf\"") && h.contains("function montarImpressao()") && h.contains("@media print"), "botão Exportar PDF");
        assert!(h.contains("&lt;style id=&quot;colmeia-padrao&quot;&gt;/* colmeia-padrao-relatorio v1 */"), "padrão aplicado ao relatório embutido");
        let i_padrao = h.find("colmeia-padrao&quot;").unwrap();
        assert!(i_padrao < h.find("&lt;/head&gt;").unwrap() && i_padrao > h.find("&lt;title&gt;").unwrap(), "depois do CSS próprio, dentro do head");
        let _ = fs::remove_dir_all(&d);
    }
}
