//! Custos do chat: uma linha por resposta em `custos.jsonl` (pasta da sessão
//! salva), para o painel de custos somar por dia, agente e modelo.
//!
//! O custo vem do `result` do Claude Code: `total_cost_usd` é acumulado no
//! processo (conferido no 2.1.345), então o da resposta é a diferença para o
//! `result` anterior do mesmo processo. É o preço de API: na assinatura
//! Pro/Max não é cobrado à parte. Painéis de terminal ficam de fora: o Claude
//! Code não informa custo pelos hooks.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::session;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// Quando a resposta terminou (segundos desde 1970).
    pub at: u64,
    pub session: String,
    /// Agente completo (`plugin:nome`); vazio = Claude sem agente.
    pub agent: String,
    pub model: String,
    pub cost: f64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub duration_ms: u64,
}

impl Turn {
    pub fn tokens(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }
}

fn file() -> io::Result<PathBuf> {
    Ok(session::dir()?.join("custos.jsonl"))
}

/// Uma resposta a partir do `result`. `last_total` é o acumulado do
/// processo até a resposta anterior; volta o novo acumulado.
pub fn from_result(ev: &Value, last_total: f64, at: u64, session: &str, agent: &str, model: &str) -> (Turn, f64) {
    let total = ev["total_cost_usd"].as_f64();
    let cost = total.map(|t| (t - last_total).max(0.0)).unwrap_or(0.0);
    let n = |k: &str| ev["usage"][k].as_u64().unwrap_or(0);
    let turn = Turn {
        at,
        session: session.to_string(),
        agent: agent.to_string(),
        model: model.to_string(),
        cost,
        input: n("input_tokens"),
        output: n("output_tokens"),
        cache_read: n("cache_read_input_tokens"),
        cache_write: n("cache_creation_input_tokens"),
        duration_ms: ev["duration_ms"].as_u64().unwrap_or(0),
    };
    (turn, total.unwrap_or(last_total))
}

fn append_to(path: &Path, t: &Turn) -> io::Result<()> {
    let mut f = fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(f, "{}", serde_json::to_string(t).map_err(io::Error::other)?)
}

/// Guarda a resposta. Erro só vai para o log: o custo nunca atrapalha o chat.
pub fn record(t: &Turn) {
    if let Err(e) = file().and_then(|p| append_to(&p, t)) {
        eprintln!("colmeia: não foi possível gravar o custo: {e}");
    }
}

fn load_from(path: &Path) -> Vec<Turn> {
    let Ok(f) = fs::File::open(path) else { return vec![] };
    BufReader::new(f).lines().map_while(Result::ok).filter_map(|l| serde_json::from_str(&l).ok()).collect()
}

/// Dia local (`AAAA-MM-DD`) de um instante.
fn day_of(at: u64) -> String {
    Local.timestamp_opt(at as i64, 0).single().map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

fn short_agent(a: &str) -> String {
    if a.is_empty() {
        "Claude".to_string()
    } else {
        a.rsplit(':').next().unwrap_or(a).to_string()
    }
}

#[derive(Default)]
struct Sum {
    cost: f64,
    tokens: u64,
    turns: u64,
    sessions: std::collections::HashSet<String>,
}

impl Sum {
    fn add(&mut self, t: &Turn) {
        self.cost += t.cost;
        self.tokens += t.tokens();
        self.turns += 1;
        self.sessions.insert(t.session.clone());
    }
    fn json(&self, key: &str, name: &str) -> Value {
        json!({ key: name, "cost": self.cost, "tokens": self.tokens, "turns": self.turns, "sessions": self.sessions.len() })
    }
}

/// Soma dos últimos `days` dias (contando hoje), ou de tudo com None.
/// `by_day` traz todos os dias do período, inclusive os sem gasto.
pub fn summarize(turns: &[Turn], days: Option<u32>, now: u64) -> Value {
    let today = Local.timestamp_opt(now as i64, 0).single().map(|d| d.date_naive()).unwrap_or_default();
    let first = match days {
        Some(d) => today - chrono::Duration::days(i64::from(d.max(1)) - 1),
        None => turns
            .iter()
            .filter_map(|t| Local.timestamp_opt(t.at as i64, 0).single().map(|d| d.date_naive()))
            .min()
            .unwrap_or(today),
    };
    let first_s = first.format("%Y-%m-%d").to_string();
    let mut total = Sum::default();
    let mut by_day: BTreeMap<String, Sum> = BTreeMap::new();
    let mut d = first;
    while d <= today {
        by_day.insert(d.format("%Y-%m-%d").to_string(), Sum::default());
        d += chrono::Duration::days(1);
    }
    let mut by_agent: BTreeMap<String, Sum> = BTreeMap::new();
    let mut by_model: BTreeMap<String, Sum> = BTreeMap::new();
    for t in turns {
        let day = day_of(t.at);
        if day < first_s {
            continue;
        }
        total.add(t);
        by_day.entry(day).or_default().add(t);
        by_agent.entry(short_agent(&t.agent)).or_default().add(t);
        by_model.entry(if t.model.is_empty() { "?".to_string() } else { t.model.clone() }).or_default().add(t);
    }
    // Agentes e modelos do mais caro para o mais barato.
    let ranked = |m: BTreeMap<String, Sum>, key: &str| {
        let mut v: Vec<(String, Sum)> = m.into_iter().collect();
        v.sort_by(|a, b| b.1.cost.total_cmp(&a.1.cost).then_with(|| a.0.cmp(&b.0)));
        v.iter().map(|(n, s)| s.json(key, n)).collect::<Vec<_>>()
    };
    json!({
        "from": first_s,
        "to": today.format("%Y-%m-%d").to_string(),
        "total": total.json("name", "total"),
        "by_day": by_day.iter().map(|(d, s)| s.json("day", d)).collect::<Vec<_>>(),
        "by_agent": ranked(by_agent, "agent"),
        "by_model": ranked(by_model, "model"),
    })
}

/// Resumo para o painel de custos.
pub fn summary(days: Option<u32>) -> Value {
    let turns = file().map(|p| load_from(&p)).unwrap_or_default();
    summarize(&turns, days, session::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(at: u64, agent: &str, model: &str, cost: f64, session: &str) -> Turn {
        Turn { at, session: session.into(), agent: agent.into(), model: model.into(), cost, input: 10, output: 5, cache_read: 100, cache_write: 0, duration_ms: 1000 }
    }

    #[test]
    fn custo_da_resposta_e_a_diferenca_do_acumulado() {
        let ev = json!({ "type": "result", "total_cost_usd": 0.0846, "duration_ms": 1091,
            "usage": { "input_tokens": 2, "output_tokens": 4, "cache_read_input_tokens": 29753, "cache_creation_input_tokens": 7110 } });
        let (t, total) = from_result(&ev, 0.0531, 99, "s", "p:a", "claude-sonnet-5-5");
        assert!((t.cost - 0.0315).abs() < 1e-9, "{}", t.cost);
        assert_eq!(total, 0.0846);
        assert_eq!((t.input, t.output, t.cache_read, t.cache_write, t.duration_ms), (2, 4, 29753, 7110, 1091));
        assert_eq!(t.tokens(), 36869);
        // Sem total (erro antes de chamar o modelo): custo zero, acumulado igual.
        let (z, keep) = from_result(&json!({ "type": "result" }), 0.5, 1, "s", "", "");
        assert_eq!((z.cost, keep), (0.0, 0.5));
    }

    #[test]
    fn soma_por_dia_agente_e_modelo_com_dias_vazios() {
        let now = Local.with_ymd_and_hms(2026, 12, 23, 15, 0, 0).unwrap().timestamp() as u64;
        let day = 86_400;
        let turns = vec![
            turn(now - 10 * day, "p:velho", "haiku", 9.0, "s0"),
            turn(now - 2 * day, "p:portfolio", "claude-sonnet-5-5", 0.10, "s1"),
            turn(now - 2 * day + 60, "p:portfolio", "claude-sonnet-5-5", 0.05, "s1"),
            turn(now, "", "claude-haiku-5-5", 0.01, "s2"),
            turn(now, "p:portfolio", "claude-haiku-5-5", 0.20, "s3"),
        ];
        let s = summarize(&turns, Some(7), now);
        assert_eq!(s["from"], "2026-12-17");
        assert_eq!(s["to"], "2026-12-23");
        assert!((s["total"]["cost"].as_f64().unwrap() - 0.36).abs() < 1e-9, "o de 10 dias atrás fica fora");
        assert_eq!(s["total"]["turns"], 4);
        assert_eq!(s["total"]["sessions"], 3);
        let days = s["by_day"].as_array().unwrap();
        assert_eq!(days.len(), 7, "todos os dias, mesmo sem gasto");
        assert_eq!(days[4]["day"], "2026-12-21");
        assert!((days[4]["cost"].as_f64().unwrap() - 0.15).abs() < 1e-9);
        assert_eq!(days[0]["cost"], 0.0);
        let agents: Vec<&str> = s["by_agent"].as_array().unwrap().iter().map(|a| a["agent"].as_str().unwrap()).collect();
        assert_eq!(agents, ["portfolio", "Claude"], "mais caro primeiro; sem agente = Claude");
        assert_eq!(s["by_model"][0]["model"], "claude-haiku-5-5");
        // Tudo: começa no dia mais antigo.
        let all = summarize(&turns, None, now);
        assert_eq!(all["from"], "2026-12-13");
        assert_eq!(all["by_day"].as_array().unwrap().len(), 11);
        assert_eq!(summarize(&[], None, now)["by_day"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn grava_e_le_linha_por_linha_ignorando_lixo() {
        let d = std::env::temp_dir().join(format!("colmeia-custos-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = d.join("custos.jsonl");
        let _ = fs::remove_file(&p);
        append_to(&p, &turn(1, "", "m", 0.1, "a")).unwrap();
        fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"{quebrado\n").unwrap();
        append_to(&p, &turn(2, "", "m", 0.2, "b")).unwrap();
        let l = load_from(&p);
        assert_eq!(l.len(), 2);
        assert_eq!(l[1].session, "b");
        let _ = fs::remove_dir_all(&d);
    }
}
