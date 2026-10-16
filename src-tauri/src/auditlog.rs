//! Registro de auditoria dos agentes: cada ferramenta que um Claude do
//! Colmeia pede (PreToolUse, com a decisão da guarda) e o fim dela
//! (PostToolUse / PostToolUseFailure). Um arquivo JSONL por dia (UTC) em
//! `<pasta de dados>/auditoria/`.
//!
//! Quem grava é o próprio `colmeia hook`: o registro funciona com o app
//! fechado e não depende do canal de controle.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// Entrada de uma ferramenta guardada no registro (o resto é cortado).
const MAX_INPUT: usize = 2000;
const MAX_RESULT: usize = 500;

pub fn dir() -> io::Result<PathBuf> {
    let d = crate::session::dir()?.join("auditoria");
    fs::create_dir_all(&d)?;
    Ok(d)
}

/// Acrescenta uma linha. Uma única escrita por linha: com vários agentes
/// gravando ao mesmo tempo, as linhas não se misturam (append).
pub fn append_to(dir: &Path, secs: u64, entry: &Value) -> io::Result<()> {
    let (y, m, d, ..) = utc(secs);
    let file = dir.join(format!("{y:04}-{m:02}-{d:02}.jsonl"));
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut line = serde_json::to_vec(entry).map_err(io::Error::other)?;
    line.push(b'\n');
    opts.open(file)?.write_all(&line)
}

/// O que a ferramenta recebeu, em uma linha legível e sem segredos óbvios.
pub fn summarize_input(tool: &str, input: &Value) -> String {
    let s = match tool {
        "Bash" | "PowerShell" => input["command"].as_str().map(str::to_string),
        "Read" | "Write" | "Edit" | "NotebookEdit" => ["file_path", "notebook_path"].iter().find_map(|k| input[*k].as_str()).map(str::to_string),
        "Grep" | "Glob" => Some(format!(
            "{} {}",
            input["pattern"].as_str().unwrap_or_default(),
            input["path"].as_str().unwrap_or_default()
        )),
        "WebFetch" => input["url"].as_str().map(str::to_string),
        _ => None,
    };
    let s = s.unwrap_or_else(|| serde_json::to_string(input).unwrap_or_default());
    cut(&mask(&s), MAX_INPUT)
}

/// Resultado curto: só para saber se rodou e o começo da saída.
pub fn summarize_result(event: &Value) -> Value {
    if let Some(err) = event["error"].as_str() {
        return json!({ "ok": false, "erro": cut(&mask(err), MAX_RESULT) });
    }
    let resp = &event["tool_response"];
    let text = match resp {
        Value::String(s) => s.clone(),
        Value::Object(o) => ["stdout", "output", "content"]
            .iter()
            .find_map(|k| o.get(*k).and_then(|v| v.as_str()).map(str::to_string))
            .unwrap_or_default(),
        _ => String::new(),
    };
    let failed = resp["is_error"] == true || resp["interrupted"] == true;
    json!({ "ok": !failed, "saida": cut(&mask(&text), MAX_RESULT) })
}

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}

/// Esconde valores depois de chaves típicas de segredo
/// (`password=...`, `--token x`, `Authorization: Bearer ...`,
/// `--from-literal=k=v`). Melhor esforço: o registro é privado, mas não
/// deve virar um cofre de senhas.
pub fn mask(s: &str) -> String {
    const KEYS: &[&str] = &[
        "password", "passwd", "senha", "secret", "token", "apikey", "api-key", "api_key", "bearer ", "--from-literal=",
        "client-key", "private-key",
    ];
    let lower = s.to_ascii_lowercase();
    let bytes = s.as_bytes();
    let mut hide = vec![false; bytes.len()];
    for key in KEYS {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(key) {
            let at = from + pos;
            let mut i = at + key.len();
            from = i;
            if *key == "--from-literal=" {
                // --from-literal=chave=valor: esconde só o valor.
                while i < bytes.len() && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
            } else if *key != "bearer " {
                // Pula o resto do nome (password_hash, token-file...).
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-') {
                    i += 1;
                }
            }
            // Separador: "=" ou ":" (com espaços depois), ou só espaço se a
            // chave for uma opção ("--token x"). "create secret generic" não
            // tem valor a esconder.
            let is_flag = at > 0 && bytes[at - 1] == b'-';
            match bytes.get(i) {
                _ if *key == "bearer " => {}
                Some(b'=' | b':') => i += 1,
                Some(b' ') if is_flag => {}
                _ => continue,
            }
            while i < bytes.len() && matches!(bytes[i], b' ' | b'"' | b'\'') {
                i += 1;
            }
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'"' | b'\'' | b'&' | b';') {
                i += 1;
            }
            if i > start {
                hide[start..i].iter_mut().for_each(|h| *h = true);
            }
        }
    }
    let mut out = String::with_capacity(s.len());
    let mut hiding = false;
    for (i, ch) in s.char_indices() {
        if hide[i] {
            if !hiding {
                out.push_str("***");
                hiding = true;
            }
        } else {
            hiding = false;
            out.push(ch);
        }
    }
    out
}

/// Data e hora UTC de um instante Unix: (ano, mês, dia, hora, min, seg).
/// Algoritmo de dias civis (Howard Hinnant), sem dependência de data.
pub fn utc(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, (rem / 3600) as u32, (rem % 3600 / 60) as u32, (rem % 60) as u32)
}

pub fn iso(secs: u64) -> String {
    let (y, m, d, hh, mm, ss) = utc(secs);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

/// Instante Unix de um horário RFC 3339 em UTC, como o Kubernetes grava
/// (`2026-10-16T12:00:00Z`; frações de segundo são ignoradas).
pub fn parse_iso(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(14..16)?, num(17..19)?);
    // Inverso do algoritmo de `utc`.
    let yy = if m <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_utc_confere_com_valores_conhecidos() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso(1_792_108_800), "2026-10-16T00:00:00Z");
        assert_eq!(iso(1_792_195_199), "2026-10-16T23:59:59Z");
        for t in [0, 951_782_400, 1_792_108_800, 1_792_195_199, 4_102_444_800] {
            assert_eq!(parse_iso(&iso(t)), Some(t));
        }
        assert_eq!(parse_iso("2026-10-16T12:00:00.123456Z"), Some(1_792_108_800 + 12 * 3600));
        assert_eq!(parse_iso("ontem"), None);
    }

    #[test]
    fn mascara_valores_de_segredo() {
        assert_eq!(mask("kubectl create secret generic db --from-literal=password=S3nh@"), "kubectl create secret generic db --from-literal=password=***");
        assert_eq!(mask("curl -H 'Authorization: Bearer abc.def'"), "curl -H 'Authorization: Bearer ***'");
        assert_eq!(mask("psql postgres://u@h --password=xyz"), "psql postgres://u@h --password=***");
        assert_eq!(mask("helm install x --set db.password=p1 --set token: t2"), "helm install x --set db.password=*** --set token: ***");
        // Sem valor depois: nada a esconder.
        assert_eq!(mask("kubectl get secrets -A"), "kubectl get secrets -A");
        assert_eq!(mask("kubectl get pods"), "kubectl get pods");
        // Acentos não quebram o corte por byte.
        assert_eq!(mask("senha=çãé fim"), "senha=*** fim");
    }

    #[test]
    fn resume_entrada_e_resultado() {
        assert_eq!(summarize_input("Bash", &json!({ "command": "kubectl get pods" })), "kubectl get pods");
        assert_eq!(summarize_input("Edit", &json!({ "file_path": "/a/b.rs", "old_string": "x" })), "/a/b.rs");
        let r = summarize_result(&json!({ "tool_response": { "stdout": "NAME READY", "interrupted": false } }));
        assert_eq!(r, json!({ "ok": true, "saida": "NAME READY" }));
        let r = summarize_result(&json!({ "error": "exit 1: Forbidden" }));
        assert_eq!(r["ok"], false);
    }

    #[test]
    fn grava_uma_linha_por_entrada_no_arquivo_do_dia() {
        let d = std::env::temp_dir().join(format!("colmeia-audit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        append_to(&d, 1_792_108_800, &json!({ "a": 1 })).unwrap();
        append_to(&d, 1_792_108_801, &json!({ "a": 2 })).unwrap();
        let text = fs::read_to_string(d.join("2026-10-16.jsonl")).unwrap();
        assert_eq!(text, "{\"a\":1}\n{\"a\":2}\n");
        let _ = fs::remove_dir_all(&d);
    }
}
