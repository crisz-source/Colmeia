//! Uso do plano (Pro/Max): quanto da sessão de 5 horas e da semana já foi
//! usado. O próprio Claude Code informa isso na saída stream-json, num evento
//! `rate_limit_event` com `unifiedWindows.five_hour` e `seven_day`
//! (`utilization` de 0 a 1 e `resetsAt` em segundos). O Colmeia guarda o
//! último valor visto em qualquer conversa do chat ou rotina; "Atualizar"
//! faz uma pergunta mínima ao Haiku só para receber o evento.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use crate::session;

fn arquivo() -> io::Result<PathBuf> {
    Ok(session::dir()?.join("uso-plano.json"))
}

/// Do evento, só o que a tela usa: utilização e hora de reinício de cada janela.
pub fn extract(ev: &Value) -> Option<Value> {
    if ev["type"] != "rate_limit_event" {
        return None;
    }
    let w = &ev["rate_limit_info"]["unifiedWindows"];
    let janela = |k: &str| -> Option<Value> {
        let u = w[k]["utilization"].as_f64()?;
        let r = w[k]["resetsAt"].as_u64()?;
        Some(json!({ "utilization": u, "resets_at": r, "status": w[k]["status"] }))
    };
    let five = janela("five_hour");
    let week = janela("seven_day");
    if five.is_none() && week.is_none() {
        return None;
    }
    Some(json!({ "five_hour": five, "seven_day": week }))
}

/// Guarda o uso, se o evento trouxer (chamado para cada linha da saída).
pub fn record(ev: &Value) {
    let Some(mut v) = extract(ev) else { return };
    v["at"] = json!(session::now());
    if let Ok(f) = arquivo() {
        let _ = session::write_atomic(&f, v.to_string().as_bytes());
    }
}

/// O último uso guardado, com o plano (`pro`, `max`...) se o Claude Code disser.
pub fn load() -> Value {
    let saved: Value = arquivo().ok().and_then(|f| fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let mut out = if saved.is_object() { saved } else { json!({}) };
    out["plan"] = plan();
    out
}

/// O plano (`pro`, `max`...) muda raramente: pergunta ao Claude Code no
/// máximo a cada 10 min. A aba de uso relê o arquivo a cada 10 s.
fn plan() -> Value {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, Value)>> = Mutex::new(None);
    if let Some((t, v)) = CACHE.lock().ok().and_then(|c| c.clone()) {
        if t.elapsed() < Duration::from_secs(600) {
            return v;
        }
    }
    let mut plan = Value::Null;
    if let Ok(bin) = crate::app::claude_program() {
        if let Ok(o) = crate::boas_vindas::run(&bin, &["auth", "status", "--json"]) {
            if let Some(start) = o.find('{') {
                if let Ok(v) = serde_json::from_str::<Value>(o[start..].trim()) {
                    plan = v["subscriptionType"].clone();
                }
            }
        }
    }
    if let Ok(mut c) = CACHE.lock() {
        *c = Some((Instant::now(), plan.clone()));
    }
    plan
}

/// Pergunta mínima ao Haiku para receber o uso atualizado. Gasta um pouco
/// do próprio limite (bem menos de 1%).
pub fn refresh() -> Result<Value, String> {
    let bin = crate::app::claude_program()?;
    let mut cmd = Command::new(&bin);
    cmd.args(["-p", "Responda só: ok", "--model", "haiku", "--output-format", "stream-json", "--verbose", "--max-turns", "1"])
        .current_dir(std::env::temp_dir())
        .env("PATH", crate::app::path_with_dir_of(&bin))
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    crate::app::no_console(&mut cmd);
    let out = cmd.output().map_err(|e| format!("não deu para rodar o Claude Code: {e}"))?;
    let mut found = false;
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Ok(ev) = serde_json::from_str::<Value>(line) {
            if extract(&ev).is_some() {
                record(&ev);
                found = true;
            }
        }
    }
    if !found {
        return Err("o Claude Code não informou o uso (só aparece com login de assinatura Pro/Max)".into());
    }
    Ok(load())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_as_duas_janelas_do_evento() {
        let ev: Value = serde_json::from_str(r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","unifiedWindows":{"five_hour":{"utilization":0.18,"resetsAt":1798345200,"status":"allowed"},"seven_day":{"utilization":0.44,"resetsAt":1798606800,"status":"allowed"}}}}"#).unwrap();
        let v = extract(&ev).unwrap();
        assert_eq!(v["five_hour"]["utilization"], 0.18);
        assert_eq!(v["seven_day"]["resets_at"], 1798606800);
        assert!(extract(&json!({ "type": "result" })).is_none());
        assert!(extract(&json!({ "type": "rate_limit_event", "rate_limit_info": {} })).is_none());
    }
}
