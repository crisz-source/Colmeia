//! Aviso do resultado de uma auditoria agendada: Teams (webhook de um fluxo
//! do Workflows/Power Automate) e e-mail (SMTP), pelo `curl` do sistema (vem
//! no Windows 10+ e em toda distribuição Linux).
//!
//! Segredos (URL do webhook, que já é a credencial, e a senha do SMTP) vêm
//! de variáveis de ambiente e chegam ao curl pela entrada padrão
//! (`--config -`), nunca pela linha de comando, que outros processos do
//! usuário enxergam.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::k8s::{Report, Severity};

/// Máximo de achados listados na mensagem; o resto está no relatório.
const LISTED: usize = 10;
const CURL_TIMEOUT: Duration = Duration::from_secs(40);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Canal {
    Teams,
    Email,
}

impl Canal {
    pub fn parse_list(v: &str) -> Result<Vec<Canal>, String> {
        let mut out = Vec::new();
        for c in v.split(',').map(str::trim).filter(|c| !c.is_empty()) {
            let canal = match c {
                "teams" => Canal::Teams,
                "email" | "e-mail" => Canal::Email,
                o => return Err(format!("canal de aviso '{o}' não existe; use teams, email ou teams,email")),
            };
            if !out.contains(&canal) {
                out.push(canal);
            }
        }
        if out.is_empty() {
            return Err("--avisar precisa de teams, email ou teams,email".into());
        }
        Ok(out)
    }

    fn label(self) -> &'static str {
        match self {
            Canal::Teams => "Teams",
            Canal::Email => "e-mail",
        }
    }
}

/// Quando avisar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quando {
    /// P0/P1 novo ou que piorou desde a rodada anterior, ou auditoria
    /// incompleta (sem rodada anterior: qualquer P0/P1). Quem agenda toda
    /// semana não recebe o mesmo problema toda semana.
    #[default]
    Problemas,
    Sempre,
}

impl Quando {
    pub fn parse(v: &str) -> Result<Quando, String> {
        match v {
            "problemas" => Ok(Quando::Problemas),
            "sempre" => Ok(Quando::Sempre),
            o => Err(format!("--avisar-quando '{o}' não existe; use problemas ou sempre")),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Smtp {
    pub url: String,
    pub usuario: Option<String>,
    pub senha: Option<String>,
    pub de: String,
    pub para: Vec<String>,
}

/// Configuração vinda do ambiente (`COLMEIA_TEAMS_WEBHOOK`, `COLMEIA_SMTP_*`,
/// `COLMEIA_EMAIL_*`). `get` é `std::env::var` fora dos testes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    pub teams_webhook: Option<String>,
    pub smtp: Option<Smtp>,
}

// Sem `\` de continuação na abertura: ela comeria o recuo da primeira linha.
pub const ENV_HELP: &str = "  Teams:  COLMEIA_TEAMS_WEBHOOK  URL do gatilho \"quando uma solicitação de webhook do Teams é recebida\" (Workflows)
  E-mail: COLMEIA_SMTP_URL (ex.: smtp://smtp.office365.com:587), COLMEIA_SMTP_USUARIO, COLMEIA_SMTP_SENHA,
          COLMEIA_EMAIL_DE, COLMEIA_EMAIL_PARA (separados por vírgula)";

impl Config {
    pub fn from_env(get: impl Fn(&str) -> Option<String>) -> Config {
        let v = |k: &str| get(k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let smtp = match (v("COLMEIA_SMTP_URL"), v("COLMEIA_EMAIL_DE"), v("COLMEIA_EMAIL_PARA")) {
            (Some(url), Some(de), Some(para)) => Some(Smtp {
                url,
                usuario: v("COLMEIA_SMTP_USUARIO"),
                senha: get("COLMEIA_SMTP_SENHA").filter(|s| !s.is_empty()),
                de,
                para: para.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect(),
            }),
            _ => None,
        };
        Config { teams_webhook: v("COLMEIA_TEAMS_WEBHOOK"), smtp }
    }

    /// Confere, antes de rodar a auditoria, que cada canal pedido tem o que
    /// precisa. Erro diz qual variável falta.
    pub fn check(&self, canais: &[Canal]) -> Result<(), String> {
        for c in canais {
            match c {
                Canal::Teams => {
                    let url = self.teams_webhook.as_deref().ok_or(format!("aviso por Teams pedido, mas COLMEIA_TEAMS_WEBHOOK não está definida\n{ENV_HELP}"))?;
                    if !(url.starts_with("https://") || is_local(url)) {
                        return Err("COLMEIA_TEAMS_WEBHOOK precisa ser https://".into());
                    }
                }
                Canal::Email => {
                    let s = self.smtp.as_ref().ok_or(format!("aviso por e-mail pedido, mas falta COLMEIA_SMTP_URL, COLMEIA_EMAIL_DE ou COLMEIA_EMAIL_PARA\n{ENV_HELP}"))?;
                    if !(s.url.starts_with("smtp://") || s.url.starts_with("smtps://")) {
                        return Err(format!("COLMEIA_SMTP_URL deve começar com smtp:// ou smtps:// (veio {})", s.url));
                    }
                    if s.para.is_empty() {
                        return Err("COLMEIA_EMAIL_PARA sem destinatário".into());
                    }
                    for a in s.para.iter().chain([&s.de]) {
                        if !a.contains('@') || a.contains(['\r', '\n', '<', '>', ' ']) {
                            return Err(format!("endereço de e-mail inválido: {a:?}"));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// Só endereços locais dispensam TLS (usado nos testes).
fn is_local(url: &str) -> bool {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host = rest.split(['/', ':']).next().unwrap_or_default();
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// Por que avisar, ou `None` se não há o que avisar.
pub fn reason(r: &Report, quando: Quando) -> Option<String> {
    if quando == Quando::Sempre {
        return Some("aviso de toda rodada (--avisar-quando sempre)".into());
    }
    if !r.erros.is_empty() {
        return Some(format!("auditoria INCOMPLETA: {} leitura(s) falharam", r.erros.len()));
    }
    let serious = |s: Severity| s <= Severity::P1;
    match &r.comparacao {
        Some(d) => {
            let new = d.novos.iter().filter(|f| serious(f.severidade)).count();
            let worse = d.pioraram.iter().filter(|c| c.agora != "P2").count();
            (new + worse > 0).then(|| format!("{new} achado(s) P0/P1 novo(s) e {worse} que piorou(aram) desde {}", d.anterior))
        }
        None => {
            let n = r.achados.iter().filter(|f| serious(f.severidade)).count();
            (n > 0).then(|| format!("{n} achado(s) P0/P1 (primeira rodada comparável)"))
        }
    }
}

/// Texto do aviso: título e linhas, sem evidências (estão no relatório).
pub struct Mensagem {
    pub titulo: String,
    pub linhas: Vec<String>,
}

pub fn message(r: &Report, why: &str, report_path: Option<&str>) -> Mensagem {
    let n = |k: &str| r.resumo.get(k).copied().unwrap_or(0);
    let mut linhas = vec![why.to_string(), format!("Achados: {} P0 · {} P1 · {} P2", n("P0"), n("P1"), n("P2"))];
    let listed: Vec<String> = match &r.comparacao {
        Some(d) => d.novos.iter().filter(|f| f.severidade <= Severity::P1).map(|f| format!("Novo {:?} · {} · {}", f.severidade, f.titulo, f.recurso)).chain(
            d.pioraram.iter().filter(|c| c.agora != "P2").map(|c| format!("Piorou {} → {} · {} · {}", c.antes, c.agora, c.titulo, c.recurso)),
        ).collect(),
        None => r.achados.iter().filter(|f| f.severidade <= Severity::P1).map(|f| format!("{:?} · {} · {}", f.severidade, f.titulo, f.recurso)).collect(),
    };
    let extra = listed.len().saturating_sub(LISTED);
    linhas.extend(listed.into_iter().take(LISTED));
    if extra > 0 {
        linhas.push(format!("e mais {extra} (ver o relatório)"));
    }
    for e in r.erros.iter().take(3) {
        linhas.push(format!("Leitura que falhou: {e}"));
    }
    if let Some(p) = report_path {
        linhas.push(format!("Relatório: {p}"));
    }
    Mensagem { titulo: format!("Colmeia · auditoria {} {} ({})", r.alvo.label(), r.contexto, r.ambiente), linhas }
}

/// Corpo para o gatilho de webhook do Teams (Workflows): mensagem com um
/// Adaptive Card.
pub fn teams_payload(m: &Mensagem) -> Value {
    let mut body = vec![json!({ "type": "TextBlock", "text": m.titulo, "weight": "Bolder", "size": "Medium", "wrap": true })];
    body.extend(m.linhas.iter().map(|l| json!({ "type": "TextBlock", "text": l, "wrap": true, "spacing": "Small" })));
    json!({
        "type": "message",
        "attachments": [{
            "contentType": "application/vnd.microsoft.card.adaptive",
            "contentUrl": null,
            "content": { "$schema": "http://adaptivecards.io/schemas/adaptive-card.json", "type": "AdaptiveCard", "version": "1.4", "body": body }
        }]
    })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Mensagem RFC 5322 em UTF-8: assunto em `=?UTF-8?B?...?=` e corpo em
/// base64 (passa por qualquer servidor, com acento e sem linha longa).
pub fn email(m: &Mensagem, de: &str, para: &[String]) -> String {
    let body = format!("{}\r\n\r\n{}\r\n\r\n-- \r\nColmeia, somente leitura.\r\n", m.titulo, m.linhas.join("\r\n"));
    let encoded: Vec<String> = base64(body.as_bytes()).as_bytes().chunks(76).map(|c| String::from_utf8_lossy(c).into_owned()).collect();
    format!(
        "From: {de}\r\nTo: {}\r\nSubject: =?UTF-8?B?{}?=\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
        para.join(", "),
        base64(m.titulo.as_bytes()),
        encoded.join("\r\n")
    )
}

/// Linha `chave = "valor"` do arquivo de configuração do curl. Valores com
/// quebra de linha são recusados (injetariam outra opção).
fn curl_line(key: &str, value: &str) -> Result<String, String> {
    if value.contains(['\r', '\n']) {
        return Err(format!("valor de {key} com quebra de linha recusado"));
    }
    Ok(format!("{key} = \"{}\"\n", value.replace('\\', "\\\\").replace('"', "\\\"")))
}

static NEXT_FILE: AtomicU64 = AtomicU64::new(1);

/// Arquivo temporário privado (o corpo que o curl lê com `@arquivo`, a
/// resposta que o `az rest` grava); apagado ao sair do escopo.
pub(crate) struct TempBody(pub(crate) PathBuf);

impl TempBody {
    pub(crate) fn new(prefix: &str, contents: &[u8]) -> Result<TempBody, String> {
        let dir = crate::paths::runtime_dir().unwrap_or_else(|_| std::env::temp_dir());
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{prefix}-{}-{}.tmp", std::process::id(), NEXT_FILE.fetch_add(1, Ordering::SeqCst)));
        crate::write_private(&path, contents).map_err(|e| format!("não foi possível gravar {}: {e}", path.display()))?;
        Ok(TempBody(path))
    }
}

impl Drop for TempBody {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn curl() -> Result<PathBuf, String> {
    let path = std::env::var("PATH").ok();
    colmeia_core::resolve_program("curl", path.as_deref(), None).map_err(|_| "curl não encontrado no PATH (vem no Windows 10+; no Linux, instale o pacote curl)".to_string())
}

/// Roda o curl com a configuração pela entrada padrão.
fn run_curl(config: &str) -> Result<String, String> {
    let mut child = crate::app::no_console(&mut Command::new(curl()?))
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("não foi possível executar o curl: {e}"))?;
    child.stdin.take().expect("stdin").write_all(config.as_bytes()).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + CURL_TIMEOUT;
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("curl passou de {} s", CURL_TIMEOUT.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut out = String::new();
    let mut err = String::new();
    let _ = child.stdout.take().expect("stdout").take(64 * 1024).read_to_string(&mut out);
    let _ = child.stderr.take().expect("stderr").take(64 * 1024).read_to_string(&mut err);
    if status.success() {
        Ok(out)
    } else {
        let detail: String = format!("{} {}", err.trim(), out.trim()).trim().chars().take(400).collect();
        Err(format!("curl saiu com {status}: {detail}"))
    }
}

fn send_teams(url: &str, m: &Mensagem) -> Result<(), String> {
    let body = TempBody::new("aviso", teams_payload(m).to_string().as_bytes())?;
    let mut cfg = curl_line("url", url)?;
    cfg += &curl_line("header", "Content-Type: application/json")?;
    cfg += &curl_line("data-binary", &format!("@{}", body.0.display()))?;
    cfg += "silent\nshow-error\nfail\nmax-time = 30\n";
    run_curl(&cfg).map(|_| ())
}

fn send_email(s: &Smtp, m: &Mensagem) -> Result<(), String> {
    let body = TempBody::new("aviso", email(m, &s.de, &s.para).as_bytes())?;
    let mut cfg = curl_line("url", &s.url)?;
    if !is_local(&s.url) {
        cfg += "ssl-reqd\n";
    }
    cfg += &curl_line("mail-from", &s.de)?;
    for to in &s.para {
        cfg += &curl_line("mail-rcpt", to)?;
    }
    if let Some(u) = &s.usuario {
        cfg += &curl_line("user", &format!("{u}:{}", s.senha.as_deref().unwrap_or_default()))?;
    }
    cfg += &curl_line("upload-file", &body.0.display().to_string())?;
    cfg += "silent\nshow-error\nmax-time = 30\n";
    run_curl(&cfg).map(|_| ())
}

/// Envia por cada canal; devolve uma linha de resultado por canal e se
/// algum falhou.
pub fn send(cfg: &Config, canais: &[Canal], m: &Mensagem) -> (Vec<String>, bool) {
    let mut lines = Vec::new();
    let mut failed = false;
    for c in canais {
        let res = match c {
            Canal::Teams => cfg.teams_webhook.as_deref().ok_or("COLMEIA_TEAMS_WEBHOOK não definida".to_string()).and_then(|u| send_teams(u, m)),
            Canal::Email => cfg.smtp.as_ref().ok_or("SMTP não configurado".to_string()).and_then(|s| send_email(s, m)),
        };
        match res {
            Ok(()) => lines.push(format!("Aviso enviado por {}", c.label())),
            Err(e) => {
                failed = true;
                lines.push(format!("AVISO POR {} FALHOU: {e}", c.label().to_uppercase()));
            }
        }
    }
    (lines, failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k8s::{Alvo, Finding};
    use crate::report::{Change, RoundDiff};
    use std::collections::BTreeMap;

    fn f(sev: Severity, t: &str) -> Finding {
        Finding {
            severidade: sev,
            verificacao: "pods".into(),
            regra: format!("pods.{t}"),
            titulo: t.into(),
            recurso: format!("Deployment app/{t}"),
            evidencia: "segredo nunca vai no aviso".into(),
            recomendacao: "r".into(),
            origem: None,
        }
    }

    fn report(achados: Vec<Finding>) -> Report {
        let mut resumo = BTreeMap::new();
        for a in &achados {
            *resumo.entry(format!("{:?}", a.severidade)).or_insert(0) += 1;
        }
        Report {
            alvo: Alvo::Kubernetes,
            contexto: "aks-app-hml-leitura".into(),
            ambiente: "HML".into(),
            gerado_em: "2026-10-17T03:00:00Z".into(),
            verificacoes: vec![],
            resumo,
            achados,
            observacoes: vec![],
            erros: vec![],
            parciais: vec![],
            comparacao: None,
        }
    }

    fn diff(novos: Vec<Finding>, pioraram: Vec<Change>) -> RoundDiff {
        RoundDiff { anterior: "2026-10-10T03:00:00Z".into(), arquivo_anterior: "h.json".into(), novos, resolvidos: vec![], pioraram, melhoraram: vec![] }
    }

    #[test]
    fn avisa_so_o_que_e_novo_ou_piorou_ou_leitura_incompleta() {
        // Primeira rodada: qualquer P0/P1.
        assert!(reason(&report(vec![f(Severity::P2, "a")]), Quando::Problemas).is_none());
        assert!(reason(&report(vec![f(Severity::P1, "a")]), Quando::Problemas).unwrap().contains("1 achado(s) P0/P1"));
        // Com rodada anterior: o P1 que já existia não avisa de novo.
        let mut r = report(vec![f(Severity::P1, "velho"), f(Severity::P2, "novo-p2")]);
        r.comparacao = Some(diff(vec![f(Severity::P2, "novo-p2")], vec![]));
        assert!(reason(&r, Quando::Problemas).is_none());
        assert!(reason(&r, Quando::Sempre).is_some());
        r.comparacao = Some(diff(vec![], vec![Change { recurso: "x".into(), titulo: "t".into(), antes: "P2".into(), agora: "P1".into() }]));
        assert!(reason(&r, Quando::Problemas).unwrap().contains("1 que piorou"));
        r.comparacao = None;
        r.erros = vec!["pods: Forbidden".into()];
        assert!(reason(&r, Quando::Problemas).unwrap().contains("INCOMPLETA"));
    }

    #[test]
    fn mensagem_lista_os_graves_sem_evidencia_e_corta_em_dez() {
        let achados: Vec<Finding> = (0..13).map(|i| f(Severity::P1, &format!("p{i}"))).chain([f(Severity::P2, "baixo")]).collect();
        let m = message(&report(achados), "motivo", Some("C:/rel/k8s-x.md"));
        assert_eq!(m.titulo, "Colmeia · auditoria Kubernetes aks-app-hml-leitura (HML)");
        let text = m.linhas.join("\n");
        assert!(text.contains("Achados: 0 P0 · 13 P1 · 1 P2") && text.contains("e mais 3") && text.ends_with("Relatório: C:/rel/k8s-x.md"), "{text}");
        assert!(!text.contains("segredo") && !text.contains("baixo"), "{text}");
        let card = teams_payload(&m);
        assert_eq!(card["attachments"][0]["contentType"], "application/vnd.microsoft.card.adaptive");
        assert_eq!(card["attachments"][0]["content"]["body"][0]["text"], m.titulo);
    }

    #[test]
    fn email_com_acento_em_base64_e_cabecalhos_certos() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64("ação".as_bytes()), "YcOnw6Nv");
        let m = Mensagem { titulo: "Colmeia · auditoria".into(), linhas: vec!["Achados: 1 P1".into()] };
        let mail = email(&m, "conta@empresa.com.br", &["conta@empresa.com.br".into(), "conta@empresa.com.br".into()]);
        assert!(mail.starts_with("From: conta@empresa.com.br\r\nTo: conta@empresa.com.br, conta@empresa.com.br\r\nSubject: =?UTF-8?B?"), "{mail}");
        assert!(mail.contains("Content-Transfer-Encoding: base64") && mail.lines().all(|l| l.len() <= 998));
    }

    #[test]
    fn configuracao_do_ambiente_e_validacao() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        let c = Config::from_env(env(&[]));
        assert!(c.check(&[Canal::Teams]).unwrap_err().contains("COLMEIA_TEAMS_WEBHOOK"));
        assert!(c.check(&[Canal::Email]).unwrap_err().contains("COLMEIA_SMTP_URL"));
        assert!(c.check(&[]).is_ok());
        let c = Config::from_env(env(&[("COLMEIA_TEAMS_WEBHOOK", "http://exemplo.com/x")]));
        assert!(c.check(&[Canal::Teams]).unwrap_err().contains("https"));
        let c = Config::from_env(env(&[
            ("COLMEIA_TEAMS_WEBHOOK", "https://prod-00.westus.logic.azure.com/workflows/x"),
            ("COLMEIA_SMTP_URL", "smtp://smtp.office365.com:587"),
            ("COLMEIA_EMAIL_DE", "conta@empresa.com.br"),
            ("COLMEIA_EMAIL_PARA", "conta@empresa.com.br, conta@empresa.com.br"),
            ("COLMEIA_SMTP_USUARIO", "conta@empresa.com.br"),
        ]));
        assert!(c.check(&[Canal::Teams, Canal::Email]).is_ok(), "{:?}", c.check(&[Canal::Teams, Canal::Email]));
        assert_eq!(c.smtp.as_ref().unwrap().para.len(), 2);
        let bad = Config::from_env(env(&[("COLMEIA_SMTP_URL", "smtp://h"), ("COLMEIA_EMAIL_DE", "x@y"), ("COLMEIA_EMAIL_PARA", "z@w\r\nBcc: todos@y")]));
        assert!(bad.check(&[Canal::Email]).unwrap_err().contains("inválido"));
        assert_eq!(Canal::parse_list("teams, email,teams").unwrap(), [Canal::Teams, Canal::Email]);
        assert!(Canal::parse_list("slack").is_err());
        assert!(is_local("http://127.0.0.1:8080/x") && is_local("smtp://localhost:2525") && !is_local("https://127.0.0.1.evil.com/"));
    }

    #[test]
    fn linha_do_curl_escapa_aspas_e_recusa_quebra_de_linha() {
        assert_eq!(curl_line("user", r#"a:se"nh\a"#).unwrap(), "user = \"a:se\\\"nh\\\\a\"\n");
        assert!(curl_line("url", "https://x\nupload-file = \"/etc/passwd\"").is_err());
    }
}
