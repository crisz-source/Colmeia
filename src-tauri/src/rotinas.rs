//! Rotinas: um agente que roda sozinho em horários fixos.
//!
//! - **Cadastro** em `rotinas/rotinas.json` (pasta de dados do Colmeia).
//! - **Agenda** no Agendador de Tarefas do Windows: uma tarefa por rotina, em
//!   `\Colmeia\<id>`, que chama `colmeia.exe rotina <id>`. Roda com o app
//!   fechado; o app só cadastra e mostra.
//! - **Executor** ([`run_main`]): abre o agente sem janela (`claude -p`,
//!   stream-json), sem ninguém para responder a pedidos de permissão: vale só
//!   o que as permissões do agente já liberam, e o que foi negado deixa a
//!   execução marcada como `permissao`.
//! - **Estado** em `rotinas/estado/<id>.md`: o agente devolve o que já fez
//!   num bloco `<estado>…</estado>` no fim da resposta, e o Colmeia o entrega
//!   na rodada seguinte. Assim o agente não precisa de permissão para gravar
//!   fora da pasta dele.
//! - **Nada repetido** quando uma rodada cai no meio: a regra do pedido manda
//!   conferir no destino antes de qualquer ação com efeito fora dali.
//! - **Trava**: a mesma rotina nunca roda duas vezes ao mesmo tempo; a
//!   segunda vira uma execução `pulada`.
//! - **Trava de recursos**: cada rotina pode declarar o que usa (`recursos`:
//!   "gmail-pbh", "planilha-vagas", "~/radar-ia"...). Antes de rodar, ela pega
//!   a trava de cada um, em ordem; se outra rotina estiver usando, espera até
//!   [`RESOURCE_WAIT`] e, passado isso, vira uma execução `adiada` dizendo
//!   quem estava usando. Trava de processo que morreu (PC desligou, travou)
//!   não bloqueia.
//! - **Execuções** em `rotinas/execucoes.jsonl`: uma linha por rodada, com
//!   status, horário, custo, resumo e a sessão (que abre no Histórico).

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::app::{claude_agent_args, claude_program, no_console, path_with_dir_of, CLAUDE_SESSION_VARS};
use crate::session;

/// Tempo máximo de uma rodada; passou disso, o agente é encerrado.
const MAX_RUN: Duration = Duration::from_secs(2 * 60 * 60);
/// Margem antes do encerramento seco: o agente é avisado de um orçamento de
/// tempo menor que o limite para fechar e gravar o `<estado>` antes do kill.
const SOFT_MARGIN: Duration = Duration::from_secs(10 * 60);
/// Orçamento mínimo informado ao agente, mesmo com limite curto (ex.: em teste).
const MIN_BUDGET: Duration = Duration::from_secs(5 * 60);
/// Teto de um comando do Bash numa rodada (1 h), abaixo do limite da rodada.
const BASH_MAX_MS: &str = "3600000";
/// Trava mais velha que isto é de uma rodada que caiu sem apagá-la.
const STALE_LOCK_SECS: u64 = MAX_RUN.as_secs() + 10 * 60;
/// Quanto uma rodada espera por um recurso em uso por outra rotina.
const RESOURCE_WAIT: Duration = Duration::from_secs(15 * 60);
/// De quanto em quanto tempo ela confere se o recurso foi liberado.
const RESOURCE_POLL: Duration = Duration::from_secs(5);
/// Limites dos recursos de uma rotina.
const MAX_RESOURCES: usize = 20;
const MAX_RESOURCE_LEN: usize = 80;
/// Maior estado guardado e entregue ao agente.
const MAX_STATE: usize = 16 * 1024;
/// Quantas execuções o arquivo guarda (as mais antigas saem).
const MAX_RUNS: usize = 500;
/// Tamanho do resumo da execução.
const SUMMARY_CHARS: usize = 280;
const STATE_OPEN: &str = "<estado>";
const STATE_CLOSE: &str = "</estado>";
/// Marca que o agente põe na resposta quando a rodada não trouxe nada novo:
/// a execução fica registrada, mas sem aviso.
const QUIET_MARK: &str = "<nada-novo/>";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rotina {
    /// Nome curto, só letras minúsculas, números e `-` (vira o nome da tarefa).
    pub id: String,
    pub nome: String,
    /// Agente que roda (nome curto ou `plugin:nome`).
    pub agente: String,
    /// O pedido de cada rodada.
    pub pedido: String,
    /// Pasta de trabalho.
    pub pasta: PathBuf,
    /// Horários "HH:MM".
    pub horarios: Vec<String>,
    /// Dias da semana, 1 = segunda … 7 = domingo; vazio = todo dia.
    #[serde(default)]
    pub dias: Vec<u8>,
    #[serde(default)]
    pub modelo: Option<String>,
    /// O que a rotina usa e outra não pode usar ao mesmo tempo (conta de
    /// e-mail, planilha, pasta...). Nomes livres; iguais = mesmo recurso.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recursos: Vec<String>,
    pub ativa: bool,
    #[serde(default)]
    pub criada_em: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Execucao {
    pub rotina: String,
    pub inicio: u64,
    pub fim: u64,
    /// `ok`, `permissao`, `falhou`, `pulada` ou `adiada` (recurso em uso).
    pub status: String,
    #[serde(default)]
    pub sessao: Option<String>,
    #[serde(default)]
    pub custo: f64,
    #[serde(default)]
    pub tokens: u64,
    #[serde(default)]
    pub resumo: String,
    /// Ferramentas que a rodada quis usar e as permissões não liberam.
    #[serde(default)]
    pub negadas: Vec<String>,
    #[serde(default)]
    pub erro: Option<String>,
    /// Rodada sem novidade (o agente pôs [`QUIET_MARK`]): fica no painel, sem
    /// notificação.
    #[serde(default)]
    pub quieta: bool,
}

// --- arquivos -----------------------------------------------------------------

fn dir() -> io::Result<PathBuf> {
    let d = session::dir()?.join("rotinas");
    fs::create_dir_all(&d)?;
    Ok(d)
}

fn list_file(d: &Path) -> PathBuf {
    d.join("rotinas.json")
}
fn runs_file(d: &Path) -> PathBuf {
    d.join("execucoes.jsonl")
}
fn state_file(d: &Path, id: &str) -> PathBuf {
    d.join("estado").join(format!("{id}.md"))
}
fn lock_file(d: &Path, id: &str) -> PathBuf {
    d.join(format!("{id}.lock"))
}

fn load_in(d: &Path) -> Vec<Rotina> {
    fs::read(list_file(d)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_in(d: &Path, list: &[Rotina]) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(list).map_err(io::Error::other)?;
    session::write_atomic(&list_file(d), &json)
}

pub fn list() -> Vec<Rotina> {
    dir().map(|d| load_in(&d)).unwrap_or_default()
}

pub fn find(id: &str) -> Option<Rotina> {
    list().into_iter().find(|r| r.id == id)
}

fn runs_in(d: &Path) -> Vec<Execucao> {
    let Ok(text) = fs::read_to_string(runs_file(d)) else { return vec![] };
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn append_run_in(d: &Path, run: &Execucao) -> io::Result<()> {
    let path = runs_file(d);
    let mut runs = runs_in(d);
    runs.push(run.clone());
    if runs.len() > MAX_RUNS {
        // Reescreve só quando passa do limite; no resto, acrescenta uma linha.
        let keep = &runs[runs.len() - MAX_RUNS..];
        let text: String = keep.iter().filter_map(|r| serde_json::to_string(r).ok()).map(|l| l + "\n").collect();
        return session::write_atomic(&path, text.as_bytes());
    }
    let mut f = fs::OpenOptions::new().create(true).append(true).open(&path)?;
    writeln!(f, "{}", serde_json::to_string(run).map_err(io::Error::other)?)
}

/// Execuções, das mais novas para as mais velhas.
pub fn runs(rotina: Option<&str>, limit: usize) -> Vec<Execucao> {
    let Ok(d) = dir() else { return vec![] };
    let mut all: Vec<Execucao> = runs_in(&d).into_iter().filter(|r| rotina.is_none_or(|id| r.rotina == id)).collect();
    all.reverse();
    all.truncate(limit);
    all
}

/// Rotinas rodando agora (com trava viva).
pub fn running() -> Vec<String> {
    let Ok(d) = dir() else { return vec![] };
    list().into_iter().filter(|r| lock_alive(&lock_file(&d, &r.id), session::now())).map(|r| r.id).collect()
}

pub fn state(id: &str) -> String {
    dir().ok().and_then(|d| fs::read_to_string(state_file(&d, id)).ok()).unwrap_or_default()
}

/// Esquece o que a rotina já fez: a próxima rodada começa do zero.
pub fn reset_state(id: &str) -> Result<(), String> {
    let d = dir().map_err(|e| e.to_string())?;
    match fs::remove_file(state_file(&d, id)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

// --- validação ----------------------------------------------------------------

fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !s.starts_with('-')
}

/// Id a partir do nome: minúsculas sem acento, espaços viram `-`.
pub fn slug(nome: &str) -> String {
    let mut out = String::new();
    for c in nome.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(40).collect::<String>().trim_end_matches('-').to_string()
}

fn parse_hhmm(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h < 24 && m < 60 && s.trim().len() == 5).then_some((h, m))
}

/// Confere e normaliza a rotina (horários em ordem, sem repetidos).
pub fn validate(mut r: Rotina) -> Result<Rotina, String> {
    r.nome = r.nome.trim().to_string();
    r.pedido = r.pedido.trim().to_string();
    if r.nome.is_empty() {
        return Err("dê um nome à rotina".into());
    }
    if r.id.is_empty() {
        r.id = slug(&r.nome);
    }
    if !valid_id(&r.id) {
        return Err(format!("nome inválido para a rotina: use letras e números (veio {:?})", r.nome));
    }
    if r.agente.trim().is_empty() {
        return Err("escolha o agente da rotina".into());
    }
    if r.pedido.is_empty() {
        return Err("escreva o pedido que o agente faz em cada rodada".into());
    }
    if !r.pasta.is_dir() {
        return Err(format!("a pasta {} não existe", r.pasta.display()));
    }
    if r.horarios.is_empty() {
        return Err("escolha pelo menos um horário".into());
    }
    let mut hs = Vec::new();
    for h in &r.horarios {
        let (hh, mm) = parse_hhmm(h).ok_or_else(|| format!("horário inválido: {h:?} (use HH:MM)"))?;
        let norm = format!("{hh:02}:{mm:02}");
        if !hs.contains(&norm) {
            hs.push(norm);
        }
    }
    hs.sort();
    r.horarios = hs;
    if let Some(d) = r.dias.iter().find(|d| !(1..=7).contains(*d)) {
        return Err(format!("dia da semana inválido: {d}"));
    }
    r.dias.sort();
    r.dias.dedup();
    if r.dias.len() == 7 {
        r.dias.clear();
    }
    let mut rs: Vec<String> = Vec::new();
    for x in &r.recursos {
        let n = normalize_resource(x);
        if n.is_empty() {
            continue;
        }
        if n.chars().count() > MAX_RESOURCE_LEN {
            return Err(format!("recurso com nome longo demais: {x:?} (até {MAX_RESOURCE_LEN} caracteres)"));
        }
        if !rs.contains(&n) {
            rs.push(n);
        }
    }
    if rs.len() > MAX_RESOURCES {
        return Err(format!("no máximo {MAX_RESOURCES} recursos por rotina"));
    }
    rs.sort();
    r.recursos = rs;
    if let Some(m) = r.modelo.as_deref().filter(|m| !m.is_empty()) {
        if !crate::chat::valid_model(m) {
            return Err(format!("modelo não aceito: {m}"));
        }
    } else {
        r.modelo = None;
    }
    Ok(r)
}

/// Grava a rotina (nova ou editada) e acerta a tarefa no Agendador. Volta a
/// rotina gravada e um aviso, se o Agendador recusar.
pub fn save(r: Rotina, previous_id: Option<&str>) -> Result<(Rotina, Option<String>), String> {
    let mut r = validate(r)?;
    crate::meus_agentes::current()?.resolve(&r.agente)?;
    let d = dir().map_err(|e| e.to_string())?;
    let mut all = load_in(&d);
    let previous = previous_id.filter(|p| !p.is_empty());
    if all.iter().any(|x| x.id == r.id && Some(x.id.as_str()) != previous) {
        return Err(format!("já existe uma rotina chamada {}", r.id));
    }
    if let Some(old) = previous.and_then(|p| all.iter().find(|x| x.id == p)) {
        r.criada_em = old.criada_em;
    }
    if r.criada_em == 0 {
        r.criada_em = session::now();
    }
    all.retain(|x| Some(x.id.as_str()) != previous && x.id != r.id);
    all.push(r.clone());
    all.sort_by_key(|a| a.nome.to_lowercase());
    save_in(&d, &all).map_err(|e| e.to_string())?;
    // Renomeada: a tarefa e o estado do nome velho vão junto.
    if let Some(p) = previous.filter(|p| *p != r.id) {
        let _ = unschedule(p);
        let _ = fs::rename(state_file(&d, p), state_file(&d, &r.id));
    }
    let aviso = if r.ativa { schedule(&r).err() } else { unschedule(&r.id).err() };
    Ok((r, aviso))
}

pub fn delete(id: &str) -> Result<(), String> {
    let d = dir().map_err(|e| e.to_string())?;
    let mut all = load_in(&d);
    all.retain(|r| r.id != id);
    save_in(&d, &all).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(state_file(&d, id));
    unschedule(id)
}

/// Cancela o agendamento de TODAS as rotinas de um agente: marca cada uma como
/// inativa (desmarca "Rodar nos horários") e tira a tarefa do Agendador. Não
/// apaga nada nem o histórico; dá para religar depois. Devolve quantas pararam.
pub fn cancel_agent(agente: &str) -> Result<usize, String> {
    let d = dir().map_err(|e| e.to_string())?;
    let mut all = load_in(&d);
    let mut parou = Vec::new();
    for r in all.iter_mut() {
        if r.agente == agente && r.ativa {
            r.ativa = false;
            parou.push(r.id.clone());
        }
    }
    if parou.is_empty() {
        return Ok(0);
    }
    save_in(&d, &all).map_err(|e| e.to_string())?;
    for id in &parou {
        let _ = unschedule(id);
    }
    Ok(parou.len())
}

// --- pedido e resposta --------------------------------------------------------

/// Limite efetivo de uma rodada: `COLMEIA_ROTINA_LIMITE_S` (segundos) ou `MAX_RUN`.
fn run_limit() -> Duration {
    std::env::var("COLMEIA_ROTINA_LIMITE_S")
        .ok()
        .and_then(|s| s.parse().ok())
        .map(Duration::from_secs)
        .unwrap_or(MAX_RUN)
}

/// Minutos de orçamento a partir de um limite: limite menos a margem, com piso.
fn budget_from(limit: Duration) -> u64 {
    limit.saturating_sub(SOFT_MARGIN).max(MIN_BUDGET).as_secs() / 60
}

/// Minutos que o agente tem para trabalhar antes de começar a fechar a rodada.
/// É o orçamento informado no prompt.
fn budget_minutes() -> u64 {
    budget_from(run_limit())
}

/// O texto mandado ao agente em cada rodada: as regras de rotina, o estado da
/// rodada anterior e o pedido.
pub fn build_prompt(r: &Rotina, state: &str, now: &str, budget_min: u64) -> String {
    let state = state.trim();
    let state_part = if state.is_empty() {
        "Primeira rodada: ainda não há registro do que já foi feito.".to_string()
    } else {
        format!("O que as rodadas anteriores já fizeram:\n{STATE_OPEN}\n{state}\n{STATE_CLOSE}")
    };
    format!(
        "Esta é uma execução automática da rotina \"{nome}\", sem ninguém acompanhando. Agora: {now}.\n\n\
         Regras desta rotina:\n\
         1. Ninguém vai responder perguntas. Decida sozinho dentro do pedido; se algo não der para fazer sem o usuário, diga no fim o que faltou.\n\
         2. Antes de qualquer ação com efeito fora daqui (publicar, enviar, gravar num arquivo ou numa planilha, criar algo), confira no destino se ela já foi feita. Se já foi, não faça de novo: uma rodada anterior pode ter caído depois de fazer e antes de registrar.\n\
         3. Use o registro abaixo para não repetir o que já foi feito nem mostrar de novo o que já foi mostrado.\n\
         4. Comece a resposta com uma linha \"Resumo: \" e uma frase curta, de até 25 palavras, do que esta rodada trouxe ou fez.\n\
         5. No fim da resposta, escreva o registro atualizado entre {STATE_OPEN} e {STATE_CLOSE}: o que já foi feito (com identificadores, como o link de cada item) e o que ficou pendente. No máximo 100 linhas; tire o que for antigo e não fizer mais falta.\n\
         6. Se esta rodada não trouxe nada novo para o usuário ver, escreva {QUIET_MARK} numa linha própria (fora do registro): a rodada fica registrada, mas sem aviso.\n\
         7. Você tem cerca de {budget_min} minutos nesta rodada. Ao se aproximar desse tempo, pare de começar itens novos, termine o que já abriu e garanta que o registro do item 5 está escrito e atualizado, com o que ficou pendente. Assim a próxima rodada continua daqui e você nunca é cortado no meio de uma tarefa.\n\n\
         {state_part}\n\n\
         Pedido:\n{pedido}",
        nome = r.nome,
        pedido = r.pedido,
    )
}

/// Último bloco `<estado>` da resposta, se houver.
pub fn extract_state(text: &str) -> Option<String> {
    let start = text.rfind(STATE_OPEN)? + STATE_OPEN.len();
    let end = text[start..].find(STATE_CLOSE)? + start;
    let s = text[start..end].trim();
    if s.is_empty() {
        return None;
    }
    let mut s = s.to_string();
    if s.len() > MAX_STATE {
        let cut = (0..=MAX_STATE).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0);
        s.truncate(cut);
    }
    Some(s)
}

/// Resumo da rodada para o painel: a linha "Resumo:" que a rotina pede ao
/// agente ou, sem ela, o começo da resposta; sem markdown e sem os blocos de
/// estado, cortado.
pub fn summary(text: &str) -> String {
    let body = without_state(text).replace(QUIET_MARK, "");
    let line = body.lines().map(plain).find_map(|l| {
        let low = l.to_lowercase();
        low.starts_with("resumo:").then(|| l["resumo:".len()..].trim().to_string())
    });
    let one = line.filter(|l| !l.is_empty()).unwrap_or_else(|| body.lines().map(plain).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" "));
    let one = one.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= SUMMARY_CHARS {
        return one;
    }
    let cut: String = one.chars().take(SUMMARY_CHARS).collect();
    format!("{}…", cut.trim_end())
}

/// Uma linha de markdown como texto: sem marcadores de título e de lista,
/// ênfase, crase, e com [texto](link) virando só o texto.
fn plain(line: &str) -> String {
    let t = line.trim().trim_start_matches('#').trim_start();
    let t = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("> ")).unwrap_or(t);
    let t = t.replace("**", "").replace("__", "").replace('`', "");
    let mut out = String::new();
    let mut rest = t.as_str();
    while let Some(i) = rest.find('[') {
        let Some(j) = rest[i..].find("](") else { break };
        let Some(k) = rest[i + j..].find(')') else { break };
        out.push_str(&rest[..i]);
        out.push_str(&rest[i + 1..i + j]);
        rest = &rest[i + j + k + 1..];
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// A resposta diz que não houve novidade (a marca fora do `<estado>`).
pub fn is_quiet(text: &str) -> bool {
    without_state(text).contains(QUIET_MARK)
}

/// A resposta sem os blocos `<estado>`.
fn without_state(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(STATE_OPEN) {
        out.push_str(&rest[..i]);
        match rest[i..].find(STATE_CLOSE) {
            Some(j) => rest = &rest[i + j + STATE_CLOSE.len()..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// O que a rodada colheu da saída do agente.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Outcome {
    pub session: Option<String>,
    pub model: String,
    pub result: Option<String>,
    pub is_error: bool,
    pub denied: Vec<String>,
    pub cost: f64,
    pub tokens: u64,
}

impl Outcome {
    /// Lê um evento da saída stream-json. Volta o `Turn` de custo, quando o
    /// evento é um `result`.
    pub fn feed(&mut self, ev: &Value, agent: &str, now: u64) -> Option<crate::custos::Turn> {
        crate::uso_plano::record(ev);
        match ev["type"].as_str() {
            Some("system") if ev["subtype"] == "init" => {
                if let Some(s) = ev["session_id"].as_str() {
                    self.session = Some(s.to_string());
                }
                if let Some(m) = ev["model"].as_str() {
                    self.model = m.to_string();
                }
                None
            }
            Some("result") => {
                let session = self.session.clone().or_else(|| ev["session_id"].as_str().map(str::to_owned)).unwrap_or_default();
                let (turn, total) = crate::custos::from_result(ev, self.cost, now, &session, agent, &self.model);
                self.cost = total;
                self.tokens += turn.tokens();
                self.is_error = ev["is_error"].as_bool().unwrap_or(false) || ev["subtype"].as_str().is_some_and(|s| s != "success");
                self.result = ev["result"].as_str().map(str::to_owned).or(self.result.take());
                for d in ev["permission_denials"].as_array().into_iter().flatten() {
                    let name = d["tool_name"].as_str().unwrap_or("?");
                    let what = d["tool_input"]["command"].as_str().or(d["tool_input"]["file_path"].as_str()).or(d["tool_input"]["url"].as_str());
                    let item = match what {
                        Some(w) => format!("{name}: {}", w.chars().take(120).collect::<String>()),
                        None => name.to_string(),
                    };
                    if !self.denied.contains(&item) {
                        self.denied.push(item);
                    }
                }
                Some(turn)
            }
            _ => None,
        }
    }

    /// Status final da rodada.
    pub fn status(&self, timed_out: bool) -> &'static str {
        if timed_out || self.result.is_none() || self.is_error {
            "falhou"
        } else if !self.denied.is_empty() {
            "permissao"
        } else {
            "ok"
        }
    }
}

// --- trava ----------------------------------------------------------------------

/// Conteúdo de uma trava: `<pid> <início> [<rotina>]`. Viva se não passou do
/// prazo e o processo que a pegou ainda existe.
fn lock_alive(path: &Path, now: u64) -> bool {
    let Ok(text) = fs::read_to_string(path) else { return false };
    let mut w = text.split_whitespace();
    let pid = w.next().and_then(|s| s.parse::<u32>().ok());
    let started = w.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    now.saturating_sub(started) < STALE_LOCK_SECS && pid.is_none_or(pid_alive)
}

/// Rotina dona de uma trava de recurso (terceiro campo), se houver.
fn lock_owner(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()?.split_whitespace().nth(2).map(str::to_string)
}

/// O processo `pid` ainda existe? Na dúvida (sem permissão para olhar),
/// considera vivo: a trava ainda vence pelo prazo.
#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    if pid == std::process::id() {
        return true;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        !ok || code == STILL_ACTIVE as u32
    }
}

#[cfg(not(windows))]
fn pid_alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Trava da rotina; solta ao sair do escopo.
struct Lock(PathBuf);

impl Lock {
    fn take(path: PathBuf, now: u64) -> Option<Lock> {
        Self::take_as(path, now, None)
    }

    fn take_as(path: PathBuf, now: u64, owner: Option<&str>) -> Option<Lock> {
        if path.exists() && !lock_alive(&path, now) {
            let _ = fs::remove_file(&path);
        }
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&path).ok()?;
        let _ = write!(f, "{} {now}", std::process::id());
        if let Some(o) = owner {
            let _ = write!(f, " {o}");
        }
        Some(Lock(path))
    }
}

/// Nome de recurso comparável: sem espaços nas pontas, minúsculo, `\` vira
/// `/` e sem `/` no fim ("~/Radar-IA/" e "~\radar-ia" são o mesmo).
pub fn normalize_resource(name: &str) -> String {
    let n = name.trim().to_lowercase().replace('\\', "/");
    n.trim_end_matches('/').to_string()
}

/// Arquivo da trava de um recurso: nome pelo hash, que qualquer texto vira
/// um nome de arquivo válido.
fn resource_lock_file(d: &Path, recurso: &str) -> PathBuf {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in normalize_resource(recurso).bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    d.join("travas").join(format!("{h:016x}.lock"))
}

/// Pega a trava de todos os recursos, em ordem (duas rotinas com os mesmos
/// recursos nunca ficam esperando uma pela outra). Se algum continuar em
/// uso depois de `wait`, solta os que pegou e diz quem estava usando.
fn take_resources(d: &Path, r: &Rotina, wait: Duration, poll: Duration) -> Result<Vec<Lock>, String> {
    if r.recursos.is_empty() {
        return Ok(vec![]);
    }
    let _ = fs::create_dir_all(d.join("travas"));
    let mut names: Vec<String> = r.recursos.iter().map(|x| normalize_resource(x)).filter(|x| !x.is_empty()).collect();
    names.sort();
    names.dedup();
    let deadline = Instant::now() + wait;
    let mut held = Vec::new();
    for name in &names {
        let path = resource_lock_file(d, name);
        loop {
            if let Some(l) = Lock::take_as(path.clone(), session::now(), Some(&r.id)) {
                held.push(l);
                break;
            }
            if Instant::now() >= deadline {
                let who = lock_owner(&path).and_then(|id| find(&id).map(|o| o.nome).or(Some(id))).unwrap_or_else(|| "outra rotina".into());
                return Err(format!("{who} estava usando {name}"));
            }
            std::thread::sleep(poll);
        }
    }
    Ok(held)
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

// --- executor ------------------------------------------------------------------

/// Argumentos do executor para a rotina `id`, com a pasta de dados e a
/// instância deste app (a tarefa do Agendador não herda variáveis).
pub fn runner_args(id: &str) -> Vec<String> {
    let mut a = vec!["rotina".to_string(), id.to_string()];
    if let Some(d) = std::env::var_os("COLMEIA_DATA_DIR") {
        a.extend(["--dados".to_string(), PathBuf::from(d).display().to_string()]);
    }
    if let Some(i) = crate::paths::instance() {
        a.extend(["--instancia".to_string(), i]);
    }
    a
}

/// "Rodar agora": o executor num processo à parte, que segue mesmo se o app
/// fechar.
pub fn run_now(id: &str) -> Result<(), String> {
    find(id).ok_or_else(|| format!("rotina {id} não existe"))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.args(runner_args(id)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    no_console(&mut cmd);
    cmd.spawn().map(|_| ()).map_err(|e| format!("não foi possível iniciar a rotina: {e}"))
}

fn now_text() -> String {
    chrono::Local::now().format("%d/%m/%Y %H:%M").to_string()
}

/// `colmeia rotina <id> [--dados <pasta>] [--instancia <nome>]`.
pub fn run_main(args: &[String]) -> i32 {
    crate::boas_vindas::ensure_git_on_path();
    let mut id = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            // Antes de qualquer outra thread: só aqui as variáveis mudam.
            "--dados" => {
                if let Some(v) = it.next() {
                    unsafe { std::env::set_var("COLMEIA_DATA_DIR", v) };
                }
            }
            "--instancia" => {
                if let Some(v) = it.next() {
                    unsafe { std::env::set_var("COLMEIA_INSTANCE", v) };
                }
            }
            other if id.is_none() => id = Some(other.to_string()),
            _ => {}
        }
    }
    let Some(id) = id else {
        eprintln!("uso: colmeia rotina <id>");
        return 2;
    };
    let Some(r) = find(&id) else {
        eprintln!("colmeia: rotina {id} não existe");
        return 2;
    };
    let run = execute(&r);
    if let Ok(d) = dir() {
        if let Err(e) = append_run_in(&d, &run) {
            eprintln!("colmeia: não foi possível gravar a execução: {e}");
        }
    }
    notify(&r, &run);
    0
}

fn execute(r: &Rotina) -> Execucao {
    let inicio = session::now();
    let mut run = Execucao {
        rotina: r.id.clone(),
        inicio,
        fim: inicio,
        status: "falhou".into(),
        sessao: None,
        custo: 0.0,
        tokens: 0,
        resumo: String::new(),
        negadas: vec![],
        erro: None,
        quieta: false,
    };
    let d = match dir() {
        Ok(d) => d,
        Err(e) => {
            run.erro = Some(e.to_string());
            return run;
        }
    };
    let Some(_lock) = Lock::take(lock_file(&d, &r.id), inicio) else {
        run.status = "pulada".into();
        run.erro = Some("a rodada anterior ainda estava em andamento".into());
        return run;
    };
    let wait = std::env::var("COLMEIA_RESOURCE_WAIT_S").ok().and_then(|v| v.parse().ok()).map(Duration::from_secs).unwrap_or(RESOURCE_WAIT);
    let _resources = match take_resources(&d, r, wait, RESOURCE_POLL.min(wait.max(Duration::from_millis(200)))) {
        Ok(l) => l,
        Err(e) => {
            run.status = "adiada".into();
            run.erro = Some(e);
            run.fim = session::now();
            return run;
        }
    };
    match spawn_and_read(r, &d) {
        Ok((out, timed_out, stderr)) => {
            run.sessao = out.session.clone();
            run.custo = out.cost;
            run.tokens = out.tokens;
            run.negadas = out.denied.clone();
            run.status = out.status(timed_out).into();
            let text = out.result.clone().unwrap_or_default();
            run.resumo = summary(&text);
            // Só rodada que deu certo fica quieta: falha e falta de permissão sempre avisam.
            run.quieta = run.status == "ok" && is_quiet(&text);
            if let Some(s) = extract_state(&text) {
                let path = state_file(&d, &r.id);
                let _ = fs::create_dir_all(path.parent().unwrap_or(&d));
                if let Err(e) = session::write_atomic(&path, s.as_bytes()) {
                    eprintln!("colmeia: estado da rotina: {e}");
                }
            }
            if timed_out {
                run.erro = Some(format!("passou do tempo-limite da rodada ({} min) e foi encerrada", run_limit().as_secs() / 60));
            } else if out.result.is_none() {
                let tail = stderr.trim();
                run.erro = Some(if tail.is_empty() { "o agente terminou sem resposta".into() } else { tail.chars().rev().take(400).collect::<Vec<_>>().into_iter().rev().collect() });
            } else if out.is_error {
                run.erro = Some("o agente terminou com erro".into());
            }
        }
        Err(e) => run.erro = Some(e),
    }
    run.fim = session::now();
    run
}

/// Abre o agente, manda o pedido e lê a saída até o fim (ou até o limite).
fn spawn_and_read(r: &Rotina, d: &Path) -> Result<(Outcome, bool, String), String> {
    if !r.pasta.is_dir() {
        return Err(format!("a pasta {} não existe mais", r.pasta.display()));
    }
    let (mut args, agent) = claude_agent_args(Some(&r.agente), None)?;
    let agent = agent.unwrap_or_default();
    args.extend(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"].map(String::from));
    args.extend(crate::chat::choice_args(r.modelo.as_deref(), None));
    // Nos testes, o Claude simulado do chat (fala o mesmo stream-json).
    let program = match std::env::var_os("COLMEIA_CHAT_BIN") {
        Some(p) => PathBuf::from(p),
        None => claude_program()?,
    };
    let mut cmd = Command::new(&program);
    cmd.args(&args)
        .current_dir(&r.pasta)
        .env("PATH", path_with_dir_of(&program))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Sem ninguém olhando, um comando longo (ex.: a coleta do radar de vagas, ~15 min) pode
    // passar dos 10 min que o Bash do Claude aceita por padrão; a rodada inteira já tem limite.
    if std::env::var_os("BASH_MAX_TIMEOUT_MS").is_none() {
        cmd.env("BASH_MAX_TIMEOUT_MS", BASH_MAX_MS);
    }
    for v in CLAUDE_SESSION_VARS {
        cmd.env_remove(v);
    }
    no_console(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("não foi possível abrir {}: {e}", program.display()))?;

    let prompt = build_prompt(r, &fs::read_to_string(state_file(d, &r.id)).unwrap_or_default(), &now_text(), budget_minutes());
    let line = json!({ "type": "user", "message": { "role": "user", "content": prompt } }).to_string();
    if let Some(mut stdin) = child.stdin.take() {
        // Sem mais mensagens: fechar a entrada faz o `-p` terminar depois da resposta.
        let _ = writeln!(stdin, "{line}");
    }
    let stdout = child.stdout.take().ok_or("sem stdout")?;
    let mut stderr = child.stderr.take().ok_or("sem stderr")?;
    let tail = Arc::new(Mutex::new(String::new()));
    {
        let tail = tail.clone();
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = stderr.read_to_string(&mut s);
            *tail.lock().expect("stderr") = s;
        });
    }
    let child = Arc::new(Mutex::new(child));
    let deadline = Instant::now() + run_limit();
    let timed_out = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (child, timed_out) = (child.clone(), timed_out.clone());
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(500));
            let mut c = child.lock().expect("child");
            if matches!(c.try_wait(), Ok(Some(_))) {
                return;
            }
            if Instant::now() >= deadline {
                timed_out.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = c.kill();
                return;
            }
        });
    }
    let mut out = Outcome::default();
    let mut recorded = false;
    let title = format!("Rotina: {}", r.nome);
    for line in BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        let Ok(ev) = serde_json::from_str::<Value>(&line) else { continue };
        let turn = out.feed(&ev, &agent, session::now());
        if !recorded {
            if let Some(s) = &out.session {
                crate::historico::record_routine(s, &agent, &r.pasta, &title);
                recorded = true;
            }
        }
        if let Some(t) = turn {
            crate::custos::record(&t);
        }
    }
    let _ = child.lock().expect("child").wait();
    std::thread::sleep(Duration::from_millis(100));
    let stderr = tail.lock().expect("stderr").clone();
    Ok((out, timed_out.load(std::sync::atomic::Ordering::SeqCst), stderr))
}

// --- aviso no fim ---------------------------------------------------------------

/// Título e texto do aviso de uma execução.
pub fn notice(r: &Rotina, run: &Execucao) -> (String, String) {
    let title = format!("Rotina {}", r.nome);
    let body = match run.status.as_str() {
        "ok" => if run.resumo.is_empty() { "Terminou.".to_string() } else { run.resumo.chars().take(160).collect() },
        "permissao" => format!("Parou: faltou permissão para {}", run.negadas.first().map(String::as_str).unwrap_or("uma ação")),
        "pulada" => "Pulada: a rodada anterior ainda estava em andamento.".to_string(),
        "adiada" => format!("Adiada: {}.", run.erro.as_deref().unwrap_or("um recurso estava em uso")),
        _ => format!("Falhou: {}", run.erro.as_deref().unwrap_or("veja a execução no Colmeia")),
    };
    (title, body)
}

/// Avisa o app aberto (que atualiza a tela e notifica); com o app fechado,
/// mostra a notificação do Windows daqui mesmo.
fn notify(r: &Rotina, run: &Execucao) {
    let msg = json!({ "op": "routine", "run": run });
    let told = crate::control::endpoint()
        .ok()
        .and_then(|base| crate::control::find_open(&base, None))
        .is_some_and(|ep| crate::control::request(&ep, &msg, Duration::from_secs(3)).is_ok());
    // Com o app aberto, ele atualiza o painel e decide o aviso (`quieta` vai junto).
    if told || run.quieta {
        return;
    }
    #[cfg(windows)]
    {
        let (title, body) = notice(r, run);
        let exe = std::env::current_exe().ok();
        let dev = exe.as_ref().and_then(|e| e.parent()).is_some_and(|p| p.ends_with("target/debug") || p.ends_with("target\\debug") || p.ends_with("target\\release"));
        let app_id = if dev { tauri_winrt_notification::Toast::POWERSHELL_APP_ID } else { "dev.colmeia.app" };
        let _ = tauri_winrt_notification::Toast::new(app_id).title(&title).text1(&body).show();
        // O toast é COM: dá tempo de aparecer antes de o processo sair.
        std::thread::sleep(Duration::from_millis(500));
    }
    #[cfg(not(windows))]
    let _ = r;
}

// --- Agendador de Tarefas do Windows -------------------------------------------

fn scheduler_off() -> bool {
    std::env::var_os("COLMEIA_SEM_AGENDADOR").is_some()
}

/// Nome da tarefa no Agendador (uma pasta por instância do app).
pub fn task_name(id: &str) -> String {
    match crate::paths::instance() {
        Some(i) => format!("Colmeia-{i}\\{id}"),
        None => format!("Colmeia\\{id}"),
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Argumento com aspas quando tem espaço (linha de comando do Windows).
fn quote(a: &str) -> String {
    if a.is_empty() || a.contains([' ', '\t', '"']) {
        format!("\"{}\"", a.replace('"', "\\\""))
    } else {
        a.to_string()
    }
}

const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// XML da tarefa: um gatilho por horário, todo dia ou nos dias escolhidos.
pub fn task_xml(r: &Rotina, exe: &Path, args: &[String], today: &str) -> String {
    let mut triggers = String::new();
    for h in &r.horarios {
        let schedule = if r.dias.is_empty() {
            "<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>".to_string()
        } else {
            let days: String = r.dias.iter().map(|d| format!("<{} />", WEEKDAYS[(*d as usize) - 1])).collect();
            format!("<ScheduleByWeek><DaysOfWeek>{days}</DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek>")
        };
        triggers.push_str(&format!("<CalendarTrigger><StartBoundary>{today}T{h}:00</StartBoundary><Enabled>true</Enabled>{schedule}</CalendarTrigger>"));
    }
    let arguments = args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ");
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>{desc}</Description></RegistrationInfo>
  <Triggers>{triggers}</Triggers>
  <Principals><Principal id="Author"><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><StartWhenAvailable>true</StartWhenAvailable><ExecutionTimeLimit>PT3H</ExecutionTimeLimit><Enabled>true</Enabled></Settings>
  <Actions Context="Author"><Exec><Command>{cmd}</Command><Arguments>{args}</Arguments></Exec></Actions>
</Task>
"#,
        desc = xml_escape(&format!("Rotina \"{}\" do Colmeia (agente {}). Edite pelo Colmeia.", r.nome, r.agente)),
        cmd = xml_escape(&exe.display().to_string()),
        args = xml_escape(&arguments),
    )
}

#[cfg(windows)]
fn schtasks(args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new("schtasks");
    cmd.args(args).stdin(Stdio::null());
    no_console(&mut cmd);
    let out = cmd.output().map_err(|e| format!("schtasks: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { format!("schtasks terminou com {}", out.status) } else { err })
    }
}

/// Cria (ou troca) a tarefa da rotina no Agendador.
pub fn schedule(r: &Rotina) -> Result<(), String> {
    if scheduler_off() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let xml = task_xml(r, &exe, &runner_args(&r.id), &today);
        let file = crate::paths::runtime_dir().map_err(|e| e.to_string())?.join(format!("rotina-{}.xml", r.id));
        // O schtasks lê o XML em UTF-16 com BOM.
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(xml.encode_utf16().flat_map(|u| u.to_le_bytes()));
        fs::write(&file, bytes).map_err(|e| e.to_string())?;
        let res = schtasks(&["/Create", "/TN", &task_name(&r.id), "/XML", &file.display().to_string(), "/F"]);
        let _ = fs::remove_file(&file);
        res.map_err(|e| format!("o Agendador do Windows recusou a rotina: {e}"))
    }
    #[cfg(not(windows))]
    {
        let _ = r;
        Err("o agendamento automático por enquanto é só no Windows; use Rodar agora".into())
    }
}

/// Tira a tarefa da rotina do Agendador (sem erro se ela não existir).
pub fn unschedule(id: &str) -> Result<(), String> {
    if scheduler_off() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        match schtasks(&["/Delete", "/TN", &task_name(id), "/F"]) {
            Ok(()) => Ok(()),
            // Não existia: nada a tirar.
            Err(_) if schtasks(&["/Query", "/TN", &task_name(id)]).is_err() => Ok(()),
            Err(e) => Err(e),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = id;
        Ok(())
    }
}

/// Ao abrir o app: recria as tarefas das rotinas ativas, para apontarem para
/// o executável atual (ele muda de lugar entre versões de teste e instalada).
pub fn sync_schedule() {
    if scheduler_off() || !cfg!(windows) {
        return;
    }
    for r in list().into_iter().filter(|r| r.ativa) {
        if let Err(e) = schedule(&r) {
            eprintln!("colmeia: rotina {}: {e}", r.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rotina(dir: &Path) -> Rotina {
        Rotina {
            id: String::new(),
            nome: "Radar de Vagas às 8h".into(),
            agente: "vagas".into(),
            pedido: "  Busque vagas novas.  ".into(),
            pasta: dir.to_path_buf(),
            horarios: vec!["17:30".into(), "8:00".into(), "08:00".into()],
            dias: vec![5, 1, 1],
            modelo: Some(String::new()),
            recursos: vec![" Gmail-PBH ".into(), "gmail-pbh".into(), "".into(), "~\\Radar-IA\\".into()],
            ativa: true,
            criada_em: 0,
        }
    }

    #[test]
    fn slug_tira_acento_e_espaco() {
        assert_eq!(slug("Radar de Vagas às 8h"), "radar-de-vagas-as-8h");
        assert_eq!(slug("  Notícias / IA!! "), "noticias-ia");
        assert_eq!(slug("ção"), "cao");
    }

    #[test]
    fn validacao_normaliza_e_recusa() {
        let d = std::env::temp_dir();
        let err = validate(rotina(&d)).unwrap_err();
        assert!(err.contains("8:00"), "8:00 sem zero à esquerda não é HH:MM: {err}");
        let mut r = rotina(&d);
        r.horarios = vec!["17:30".into(), "08:00".into(), "08:00".into()];
        let r = validate(r).unwrap();
        assert_eq!(r.id, "radar-de-vagas-as-8h");
        assert_eq!(r.pedido, "Busque vagas novas.");
        assert_eq!(r.horarios, vec!["08:00", "17:30"]);
        assert_eq!(r.dias, vec![1, 5]);
        assert_eq!(r.modelo, None);
        assert_eq!(r.recursos, vec!["gmail-pbh", "~/radar-ia"], "recursos normalizados, sem vazio nem repetido");
        let mut todos = r.clone();
        todos.dias = (1..=7).collect();
        assert!(validate(todos).unwrap().dias.is_empty(), "os 7 dias = todo dia");
        for (campo, mut bad) in [("pasta", r.clone()), ("hora", r.clone()), ("dia", r.clone()), ("pedido", r.clone()), ("modelo", r.clone())] {
            match campo {
                "pasta" => bad.pasta = d.join("nao-existe-colmeia"),
                "hora" => bad.horarios = vec!["24:00".into()],
                "dia" => bad.dias = vec![8],
                "pedido" => bad.pedido = "  ".into(),
                _ => bad.modelo = Some("--dangerously-skip-permissions".into()),
            }
            assert!(validate(bad).is_err(), "{campo} inválido deveria ser recusado");
        }
    }

    #[test]
    fn orcamento_desconta_margem_com_piso() {
        // Limite padrão de 2 h: orçamento = 120 − 10 = 110 min.
        assert_eq!(budget_from(MAX_RUN), 110);
        // Limite curto (teste): o piso de 5 min vale.
        assert_eq!(budget_from(Duration::from_secs(120)), 5);
        // Limite igual à margem: cai no piso.
        assert_eq!(budget_from(SOFT_MARGIN), 5);
        // Limite de 1 h: 60 − 10 = 50 min.
        assert_eq!(budget_from(Duration::from_secs(60 * 60)), 50);
    }

    #[test]
    fn pedido_traz_regras_estado_e_pedido() {
        let d = std::env::temp_dir();
        let mut r = rotina(&d);
        r.horarios = vec!["08:00".into()];
        let r = validate(r).unwrap();
        let first = build_prompt(&r, "", "25/12/2026 08:00", 110);
        assert!(first.contains("Primeira rodada"));
        assert!(first.contains("confira no destino"));
        assert!(first.contains("cerca de 110 minutos"));
        assert!(first.ends_with("Pedido:\nBusque vagas novas."));
        let next = build_prompt(&r, "feito: vaga 1\n", "x", 110);
        assert!(next.contains("<estado>\nfeito: vaga 1\n</estado>"));
        // O Claude simulado dos testes reage a estas palavras; o texto fixo
        // do pedido não pode tê-las.
        for w in ["demora", "cancela", "subagente", "lembra", "codigo", "edita", "permissão"] {
            assert!(!first.to_lowercase().contains(w), "o texto fixo tem {w:?}");
        }
    }

    #[test]
    fn estado_e_resumo_da_resposta() {
        let text = "Achei 2 vagas.\n\n<estado>\nvelho\n</estado>\nmeio\n<estado>\n- vaga A (link)\n- vaga B\n</estado>\n";
        assert_eq!(extract_state(text).unwrap(), "- vaga A (link)\n- vaga B");
        assert_eq!(summary(text), "Achei 2 vagas. meio");
        assert_eq!(extract_state("sem bloco"), None);
        assert_eq!(extract_state("<estado> </estado>"), None);
        assert_eq!(summary("abre <estado> sem fechar"), "abre");
        let long = "a".repeat(SUMMARY_CHARS + 50);
        assert!(summary(&long).ends_with('…'));
        // A linha "Resumo:" ganha do resto, e o markdown sai.
        let r = "**Resumo:** 3 novidades, nenhuma repetida.\n\n## 1. [OpenAI](https://x.y) pausa o **EIM1**\n<estado>\nx\n</estado>";
        assert_eq!(summary(r), "3 novidades, nenhuma repetida.");
        assert_eq!(summary("## Título\n- item **forte** e `cod`"), "Título item forte e cod");
    }

    #[test]
    fn rodada_sem_novidade_fica_quieta() {
        let quiet = "Resumo: nenhum e-mail novo.\n<nada-novo/>\n<estado>\nvisto: m1\n</estado>";
        assert!(is_quiet(quiet));
        assert_eq!(summary(quiet), "nenhum e-mail novo.", "a marca não aparece no resumo");
        // A marca dentro do registro não conta: só a resposta decide.
        assert!(!is_quiet("Resumo: 1 e-mail novo.\n<estado>\nregra: <nada-novo/> quando vazio\n</estado>"));
        assert!(!is_quiet("Resumo: 2 e-mails novos."));
        assert!(build_prompt(&validate(Rotina { horarios: vec!["08:00".into()], ..rotina(&std::env::temp_dir()) }).unwrap(), "", "x", 110).contains(QUIET_MARK));
        // Execução antiga, gravada antes do campo, lê como não quieta.
        let old: Execucao = serde_json::from_str(r#"{"rotina":"r","inicio":1,"fim":2,"status":"ok"}"#).unwrap();
        assert!(!old.quieta);
    }

    #[test]
    fn saida_do_agente_vira_status_custo_e_negadas() {
        let mut o = Outcome::default();
        assert_eq!(o.feed(&json!({"type":"system","subtype":"init","session_id":"s1","model":"haiku"}), "p:vagas", 1), None);
        let turn = o
            .feed(
                &json!({"type":"result","subtype":"success","is_error":false,"result":"feito","total_cost_usd":0.02,"usage":{"input_tokens":10,"output_tokens":5},
                    "permission_denials":[{"tool_name":"Bash","tool_input":{"command":"echo oi > x.txt"}},{"tool_name":"WebFetch","tool_input":{"url":"https://x"}}]}),
                "p:vagas",
                2,
            )
            .unwrap();
        assert_eq!((turn.session.as_str(), turn.model.as_str(), turn.agent.as_str()), ("s1", "haiku", "p:vagas"));
        assert_eq!(o.tokens, 15);
        assert_eq!(o.denied, vec!["Bash: echo oi > x.txt", "WebFetch: https://x"]);
        assert_eq!(o.status(false), "permissao");
        assert_eq!(o.status(true), "falhou", "passou do tempo");
        let mut ok = Outcome { result: Some("x".into()), ..Default::default() };
        assert_eq!(ok.status(false), "ok");
        ok.is_error = true;
        assert_eq!(ok.status(false), "falhou");
        assert_eq!(Outcome::default().status(false), "falhou", "sem resposta");
    }

    #[test]
    fn recursos_sao_normalizados_e_validados() {
        assert_eq!(normalize_resource("  ~\\Radar-IA\\ "), "~/radar-ia");
        assert_eq!(normalize_resource("Gmail-PBH"), "gmail-pbh");
        assert_eq!(resource_lock_file(Path::new("d"), "~/Radar-IA/"), resource_lock_file(Path::new("d"), "~\\radar-ia"));
        assert_ne!(resource_lock_file(Path::new("d"), "a"), resource_lock_file(Path::new("d"), "b"));
    }

    #[test]
    fn trava_de_recurso_espera_e_adia_dizendo_quem_usa() {
        let d = std::env::temp_dir().join(format!("colmeia-recurso-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let mk = |id: &str, rs: &[&str]| Rotina { id: id.into(), nome: id.into(), agente: "a".into(), pedido: "p".into(), pasta: d.clone(), horarios: vec!["08:00".into()], dias: vec![], modelo: None, recursos: rs.iter().map(|s| s.to_string()).collect(), ativa: true, criada_em: 0 };
        let a = mk("radar-a", &["gmail-pbh", "planilha"]);
        let b = mk("radar-b", &["Planilha"]);
        let c = mk("radar-c", &["outra-coisa"]);
        let held = take_resources(&d, &a, Duration::ZERO, Duration::from_millis(10)).expect("a pega");
        assert_eq!(held.len(), 2);
        let t = Instant::now();
        let err = take_resources(&d, &b, Duration::from_millis(300), Duration::from_millis(50)).err().expect("b espera e desiste");
        assert!(t.elapsed() >= Duration::from_millis(300), "esperou antes de desistir");
        assert!(err.contains("radar-a") && err.contains("planilha"), "{err}");
        assert_eq!(take_resources(&d, &c, Duration::ZERO, Duration::from_millis(10)).expect("recurso diferente não trava").len(), 1);
        drop(held);
        assert_eq!(take_resources(&d, &b, Duration::ZERO, Duration::from_millis(10)).expect("liberado, b pega").len(), 1);
        // Trava de um processo que não existe mais não bloqueia.
        let p = resource_lock_file(&d, "planilha");
        fs::write(&p, format!("4000000000 {} radar-a", session::now())).unwrap();
        assert_eq!(take_resources(&d, &b, Duration::ZERO, Duration::from_millis(10)).expect("trava de processo morto vence").len(), 1);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn trava_impede_duas_rodadas_e_vence_quando_velha() {
        let d = std::env::temp_dir().join(format!("colmeia-trava-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = lock_file(&d, "r1");
        let a = Lock::take(p.clone(), 1000).expect("primeira pega");
        assert!(Lock::take(p.clone(), 1001).is_none(), "segunda não pega");
        assert!(lock_alive(&p, 1001));
        drop(a);
        assert!(!p.exists(), "solta ao sair");
        fs::write(&p, "999 10").unwrap();
        assert!(Lock::take(p.clone(), 10 + STALE_LOCK_SECS + 1).is_some(), "trava velha de rodada que caiu não bloqueia");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn execucoes_guardam_as_mais_novas() {
        let d = std::env::temp_dir().join(format!("colmeia-exec-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let run = |i: u64| Execucao { rotina: "r".into(), inicio: i, fim: i, status: "ok".into(), sessao: None, custo: 0.0, tokens: 0, resumo: String::new(), negadas: vec![], erro: None, quieta: false };
        for i in 0..(MAX_RUNS as u64 + 3) {
            append_run_in(&d, &run(i)).unwrap();
        }
        let all = runs_in(&d);
        assert_eq!(all.len(), MAX_RUNS);
        assert_eq!(all.first().unwrap().inicio, 3);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn tarefa_do_agendador() {
        let d = std::env::temp_dir();
        let mut r = rotina(&d);
        r.horarios = vec!["08:00".into(), "17:30".into()];
        let r = validate(r).unwrap();
        let x = task_xml(&r, Path::new(r"C:\Program Files\Colmeia & Cia\colmeia.exe"), &["rotina".into(), r.id.clone(), "--dados".into(), r"C:\a b".into()], "2026-12-25");
        assert_eq!(x.matches("<CalendarTrigger>").count(), 2);
        assert!(x.contains("<StartBoundary>2026-12-25T08:00:00</StartBoundary>"));
        assert!(x.contains("<StartBoundary>2026-12-25T17:30:00</StartBoundary>"));
        assert!(x.contains("<DaysOfWeek><Monday /><Friday /></DaysOfWeek>"));
        assert!(x.contains(r"<Command>C:\Program Files\Colmeia &amp; Cia\colmeia.exe</Command>"));
        assert!(x.contains(r#"<Arguments>rotina radar-de-vagas-as-8h --dados &quot;C:\a b&quot;</Arguments>"#));
        assert!(x.contains("<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>"));
        let mut todo_dia = r.clone();
        todo_dia.dias.clear();
        assert!(task_xml(&todo_dia, Path::new("c"), &[], "2026-12-25").contains("<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>"));
        assert_eq!(task_name("x"), "Colmeia\\x");
    }
}
