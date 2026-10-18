//! Auditoria do Azure, somente leitura, pelo `az` do usuário (já logado).
//!
//! Regras (as mesmas da de Kubernetes):
//! - Só `az account show/list` e `az rest --method get` em URLs montadas
//!   aqui, com versão de API fixa. Nada vindo de fora vira argumento além
//!   da assinatura, conferida contra `az account list`. Chaves de storage,
//!   senhas e connection strings nunca são pedidas (nenhum `listKeys`).
//! - `az rest` em vez de `az disk list` etc.: um formato de JSON (o do
//!   Resource Manager) que não muda com a versão do `az` (no 2.89, `disk
//!   list` passou a exigir grupo de recursos).
//! - As verificações são funções puras sobre o JSON: testáveis sem Azure.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::k8s::{finding, Alvo, Finding, Report, Severity};
use crate::kube;

pub const CHECKS: &[&str] = &["discos", "ips", "nsg", "postgres", "storage", "keyvault", "custos"];

/// Tempo máximo de uma chamada ao `az` (ele mesmo demora ~2 s para subir).
const TIMEOUT: Duration = Duration::from_secs(90);
/// Páginas seguidas por `nextLink` em cada lista.
const MAX_PAGES: usize = 20;

/// Lista do Resource Manager lida por cada verificação: (chave, caminho
/// depois de `/subscriptions/<id>`, versão da API). `custos` não tem lista:
/// usa a consulta do Cost Management (`collect_costs`).
fn source_for(check: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match check {
        "discos" => ("disks", "/providers/Microsoft.Compute/disks", "2023-10-02"),
        "ips" => ("publicips", "/providers/Microsoft.Network/publicIPAddresses", "2023-09-01"),
        "nsg" => ("nsgs", "/providers/Microsoft.Network/networkSecurityGroups", "2023-09-01"),
        "postgres" => ("postgres", "/providers/Microsoft.DBforPostgreSQL/flexibleServers", POSTGRES_API),
        "storage" => ("storage", "/providers/Microsoft.Storage/storageAccounts", "2023-01-01"),
        "keyvault" => ("vaults", "/providers/Microsoft.KeyVault/vaults", KEYVAULT_API),
        "custos" => return None,
        other => unreachable!("verificação do Azure desconhecida: {other}"),
    })
}

const POSTGRES_API: &str = "2022-12-01";
const KEYVAULT_API: &str = "2023-07-01";
const COST_API: &str = "2023-11-01";
const RESERVATIONS_API: &str = "2022-11-01";

/// O que foi lido: a lista de cada fonte, as regras de firewall de cada
/// Postgres com acesso público (id do servidor → regras), os segredos e as
/// chaves de cada cofre (id do cofre → itens, **sem valor**: o plano de
/// gerenciamento só devolve nome e atributos) e os custos.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub items: HashMap<String, Vec<Value>>,
    pub firewall: HashMap<String, Vec<Value>>,
    pub vault_items: HashMap<String, Vec<Value>>,
    pub costs: Option<Costs>,
    /// Limites do que foi lido que não deixam a verificação parcial (ex.:
    /// reservas sem permissão de leitura).
    pub notes: Vec<String>,
}

/// Custos da assinatura, do Cost Management (custo real, na moeda da conta).
#[derive(Debug, Default, Clone)]
pub struct Costs {
    pub currency: String,
    /// Grupo de recursos → custo do mês passado inteiro.
    pub last_month: BTreeMap<String, f64>,
    /// Grupo de recursos → custo deste mês até hoje.
    pub month_to_date: BTreeMap<String, f64>,
    /// Grupo → parte de `month_to_date` que não é consumo (`ChargeType`
    /// diferente de Usage: compra, reembolso, ajuste). Cobrada de uma vez, não
    /// entra na projeção proporcional aos dias.
    pub one_off: BTreeMap<String, f64>,
    /// Id do recurso (minúsculo) → custo dos últimos 30 dias; só dos
    /// recursos sem uso achados por `discos` e `ips`.
    pub idle: HashMap<String, f64>,
    /// Reservas que valem para esta assinatura (ou compartilhadas).
    pub reservations: Vec<Value>,
}

impl Snapshot {
    fn list(&self, k: &str) -> &[Value] {
        self.items.get(k).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Agora (Unix), para a idade dos discos.
    pub now: u64,
}

fn az_program() -> Result<PathBuf, String> {
    let path = std::env::var("PATH").ok();
    colmeia_core::resolve_program("az", path.as_deref(), crate::app::home().as_deref())
        .map_err(|_| "az (Azure CLI) não encontrado no PATH; instale o Azure CLI e rode az login".to_string())
}

/// O `az` e a pasta de login que ele usa: a do Colmeia, de uma identidade
/// só leitura, quando configurada (`colmeia-cli azure-leitura login`); senão,
/// o `az login` do próprio usuário.
#[derive(Debug, Clone)]
pub struct Az {
    pub program: PathBuf,
    /// `AZURE_CONFIG_DIR` do login só leitura; None = login do usuário.
    pub config_dir: Option<PathBuf>,
}

impl Az {
    pub fn find() -> Result<Az, String> {
        Ok(Az { program: az_program()?, config_dir: reader_login() })
    }

    /// Variáveis para o `az` (e para os painéis do Azure) usarem o login certo.
    pub fn env(&self) -> Vec<(String, String)> {
        self.config_dir.iter().map(|d| ("AZURE_CONFIG_DIR".to_string(), d.display().to_string())).collect()
    }

    fn run(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        kube::run_env(&self.program, args, &self.env(), TIMEOUT)
    }

    /// De quem é o login usado, para o relatório.
    pub fn login_note(&self) -> String {
        match &self.config_dir {
            Some(_) => "login do Azure: a identidade só leitura do Colmeia (colmeia-cli azure-leitura status)".into(),
            None => "login do Azure: o seu `az login`; se a sua conta pode escrever, só a guarda do Colmeia segura os agentes (configure um login só leitura: colmeia-cli azure-leitura login)".into(),
        }
    }
}

/// Pasta do login só leitura do Colmeia (`AZURE_CONFIG_DIR`), na pasta de
/// dados do app.
pub fn reader_dir() -> std::io::Result<PathBuf> {
    Ok(crate::session::dir()?.join("azure-leitura"))
}

/// A pasta do login só leitura, se houver um login nela (o `az` grava as
/// assinaturas em `azureProfile.json`, com BOM).
pub fn reader_login() -> Option<PathBuf> {
    let dir = reader_dir().ok()?;
    let raw = std::fs::read(dir.join("azureProfile.json")).ok()?;
    let text = String::from_utf8_lossy(&raw);
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    v["subscriptions"].as_array().is_some_and(|s| !s.is_empty()).then_some(dir)
}

/// Assinatura a auditar: a pedida (id ou nome, conferida contra as que o
/// login enxerga) ou a padrão do `az`. Devolve (id, nome).
/// Erro de login vencido ou ausente (um acesso condicional do Entra ID pode
/// derrubar o token a cada 2 h: `AADSTS70043`).
fn login_expired(e: &str) -> bool {
    e.contains("az login") || e.contains("AADSTS") || e.contains("refresh token has expired")
}

fn login_hint(e: String) -> String {
    if login_expired(&e) {
        let short: String = e.chars().take(160).collect();
        format!("login do Azure vencido ou ausente: rode `az login` e tente de novo ({short}...)")
    } else {
        e
    }
}

pub fn subscription(az: &Az, wanted: Option<&str>) -> Result<(String, String), String> {
    let out = az.run(&["account", "list", "-o", "json", "--only-show-errors"]).map_err(login_hint)?;
    // Sem `--output-file` aqui: um nome com acento chega em cp1252 no
    // Windows (ver `get_all`). O id é ASCII; o nome só é exibido.
    let all: Vec<Value> = serde_json::from_str(&String::from_utf8_lossy(&out)).map_err(|e| format!("resposta inválida do az account list: {e}"))?;
    if all.is_empty() {
        return Err("nenhuma assinatura no login do az: rode `az login`".into());
    }
    let pick = |a: &&Value| match wanted {
        Some(w) => a["id"] == w || a["name"] == w,
        None => a["isDefault"] == true,
    };
    let Some(sub) = all.iter().find(pick) else {
        let names: Vec<String> = all.iter().map(|a| format!("{} ({})", a["name"].as_str().unwrap_or("?"), a["id"].as_str().unwrap_or("?"))).collect();
        return Err(format!("assinatura '{}' não encontrada; disponíveis: {}", wanted.unwrap_or("padrão"), names.join(", ")));
    };
    let id = sub["id"].as_str().unwrap_or_default();
    // O id vai na URL: só um GUID passa.
    if id.len() != 36 || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err(format!("id de assinatura inesperado: {id}"));
    }
    Ok((id.to_string(), sub["name"].as_str().unwrap_or(id).to_string()))
}

/// GET numa URL do Resource Manager, seguindo `nextLink`. Só aceita o
/// caminho relativo montado aqui ou um `nextLink` do próprio ARM.
fn get_all(az: &Az, first: &str) -> Result<Vec<Value>, String> {
    let mut url = first.to_string();
    let mut out = Vec::new();
    for _ in 0..MAX_PAGES {
        // No Windows o az escreve o stdout na página de código do sistema
        // (cp1252), e o `az.cmd` roda o Python com `-I`, que ignora
        // PYTHONUTF8/PYTHONIOENCODING: uma tag "PRODUÇÃO" vira JSON inválido.
        // `--output-file` grava os bytes da resposta do ARM, em UTF-8.
        let file = crate::avisos::TempBody::new("az-rest", b"")?;
        let target = file.0.to_string_lossy().into_owned();
        az.run(&["rest", "--method", "get", "--url", &url, "--output-file", &target, "--only-show-errors"])?;
        let bytes = std::fs::read(&file.0).map_err(|e| format!("não foi possível ler a resposta do az rest: {e}"))?;
        let v: Value = serde_json::from_slice(&bytes).map_err(|e| format!("resposta inválida do az rest: {e}"))?;
        out.extend(v["value"].as_array().cloned().unwrap_or_default());
        match v["nextLink"].as_str() {
            Some(next) if next.starts_with("https://management.azure.com/") => url = next.to_string(),
            Some(next) => return Err(format!("nextLink fora do Resource Manager recusado: {next}")),
            None => return Ok(out),
        }
    }
    Err(format!("mais de {MAX_PAGES} páginas em {first}: lista cortada"))
}

/// Nome de servidor e grupo vindos do próprio Azure, antes de virarem URL.
fn safe_segment(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '(' | ')'))
}

/// Lê, em paralelo, as listas das verificações pedidas; depois as regras de
/// firewall dos Postgres com acesso público. Devolve (snapshot, erros,
/// parciais): firewall não lido deixa só `postgres` parcial.
pub fn collect(az: &Az, sub: &str, checks: &[String], now: u64) -> (Snapshot, Vec<String>, BTreeMap<String, String>) {
    let mut snap = Snapshot::default();
    let mut errors = Vec::new();
    let mut partial = BTreeMap::new();
    let handles: Vec<_> = checks
        .iter()
        .filter_map(|c| source_for(c))
        .map(|(key, path, api)| {
            let url = format!("/subscriptions/{sub}{path}?api-version={api}");
            let az = az.clone();
            thread::spawn(move || (key, get_all(&az, &url)))
        })
        .collect();
    for h in handles {
        let Ok((key, res)) = h.join() else { continue };
        match res {
            Ok(items) => {
                snap.items.insert(key.to_string(), items);
            }
            Err(e) => errors.push(format!("{key}: {e}")),
        }
    }
    let public: Vec<Value> = snap.list("postgres").iter().filter(|s| s["properties"]["network"]["publicNetworkAccess"] == "Enabled").cloned().collect();
    for server in &public {
        let (Some(rg), Some(name)) = (resource_group(server), server["name"].as_str()) else { continue };
        if !safe_segment(&rg) || !safe_segment(name) {
            partial.insert("postgres".into(), format!("nome inesperado de servidor: {rg}/{name}"));
            continue;
        }
        let url = format!("/subscriptions/{sub}/resourceGroups/{rg}/providers/Microsoft.DBforPostgreSQL/flexibleServers/{name}/firewallRules?api-version={POSTGRES_API}");
        match get_all(az, &url) {
            Ok(rules) => {
                snap.firewall.insert(server["id"].as_str().unwrap_or_default().to_string(), rules);
            }
            Err(e) => {
                partial.insert("postgres".into(), format!("regras de firewall de {name} não lidas: {e}"));
            }
        }
    }
    collect_vault_items(az, sub, &mut snap, &mut partial);
    if checks.iter().any(|c| c == "custos") {
        match collect_costs(az, sub, &snap, now) {
            Ok((costs, notes)) => {
                snap.costs = Some(costs);
                snap.notes.extend(notes);
            }
            // Login vencido conta como erro (vira a dica de `az login`).
            Err(e) if login_expired(&e) => errors.push(format!("custos: {e}")),
            Err(e) => {
                partial.insert("custos".into(), format!("Cost Management não respondeu: {e}"));
            }
        }
    }
    (snap, errors, partial)
}

/// Segredos e chaves de cada cofre, pelo plano de gerenciamento (ARM): ele
/// devolve nome e atributos (validade, ativo), nunca o valor.
fn collect_vault_items(az: &Az, sub: &str, snap: &mut Snapshot, partial: &mut BTreeMap<String, String>) {
    let vaults: Vec<Value> = snap.list("vaults").to_vec();
    for vault in &vaults {
        let (Some(rg), Some(name)) = (resource_group(vault), vault["name"].as_str()) else { continue };
        if !safe_segment(&rg) || !safe_segment(name) {
            partial.insert("keyvault".into(), format!("nome inesperado de cofre: {rg}/{name}"));
            continue;
        }
        let base = format!("/subscriptions/{sub}/resourceGroups/{rg}/providers/Microsoft.KeyVault/vaults/{name}");
        let mut items = Vec::new();
        for (path, tipo) in [("secrets", "segredo"), ("keys", "chave")] {
            match get_all(az, &format!("{base}/{path}?api-version={KEYVAULT_API}")) {
                Ok(list) => items.extend(list.into_iter().map(|mut v| {
                    v["_tipo"] = tipo.into();
                    v
                })),
                Err(e) => {
                    partial.insert("keyvault".into(), format!("{path} do cofre {name} não lidos: {e}"));
                }
            }
        }
        snap.vault_items.insert(vault["id"].as_str().unwrap_or_default().to_string(), items);
    }
}

/// Consulta do Cost Management. É o único POST da auditoria: a API de
/// consulta de custo só existe assim, mas só lê. A URL é montada aqui (com a
/// assinatura conferida) e o corpo também; os agentes continuam sem POST
/// (guarda do `az`, `REGRAS.md` 3b). Devolve (colunas, linhas).
fn cost_query(az: &Az, sub: &str, body: &Value) -> Result<(Vec<String>, Vec<Value>), String> {
    let file = crate::avisos::TempBody::new("az-cost", body.to_string().as_bytes())?;
    let mut url = format!("/subscriptions/{sub}/providers/Microsoft.CostManagement/query?api-version={COST_API}");
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    for _ in 0..MAX_PAGES {
        let out = crate::avisos::TempBody::new("az-rest", b"")?;
        let target = out.0.to_string_lossy().into_owned();
        let body_arg = format!("@{}", file.0.display());
        az.run(&["rest", "--method", "post", "--url", &url, "--body", &body_arg, "--output-file", &target, "--only-show-errors"])
            .map_err(login_hint)?;
        let bytes = std::fs::read(&out.0).map_err(|e| format!("não foi possível ler a resposta do az rest: {e}"))?;
        let v: Value = serde_json::from_slice(&bytes).map_err(|e| format!("resposta inválida do Cost Management: {e}"))?;
        let p = &v["properties"];
        if columns.is_empty() {
            columns = p["columns"].as_array().into_iter().flatten().map(|c| s(c, &["name"]).to_string()).collect();
        }
        rows.extend(p["rows"].as_array().cloned().unwrap_or_default());
        match p["nextLink"].as_str().filter(|n| !n.is_empty()) {
            Some(next) if next.starts_with("https://management.azure.com/") => url = next.to_string(),
            Some(next) => return Err(format!("nextLink fora do Resource Manager recusado: {next}")),
            None => return Ok((columns, rows)),
        }
    }
    Err(format!("mais de {MAX_PAGES} páginas na consulta de custo: resultado cortado"))
}

/// Soma o custo das linhas por `key` (nome de coluna). Devolve (moeda, mapa).
fn sum_by(columns: &[String], rows: &[Value], key: &str) -> (String, BTreeMap<String, f64>) {
    let col = |names: &[&str]| columns.iter().position(|c| names.iter().any(|n| c.eq_ignore_ascii_case(n)));
    let (Some(cost), Some(k)) = (col(&["Cost", "PreTaxCost", "CostUSD", "totalCost"]), col(&[key])) else {
        return (String::new(), BTreeMap::new());
    };
    let currency = col(&["Currency"]);
    let mut out: BTreeMap<String, f64> = BTreeMap::new();
    let mut cur = String::new();
    for r in rows {
        let name = r[k].as_str().unwrap_or_default();
        *out.entry(if name.is_empty() { "(sem grupo)".to_string() } else { name.to_string() }).or_default() += r[cost].as_f64().unwrap_or(0.0);
        if let Some(c) = currency.and_then(|i| r[i].as_str()) {
            cur = c.to_string();
        }
    }
    (cur, out)
}

/// Por grupo, o que não é consumo (`ChargeType` diferente de Usage). Uma
/// compra de R$ 5 mil lançada no dia 1 projetada pelos dias do mês virava
/// "+72%" num grupo que não mudou nada (visto numa assinatura real).
fn one_off_by_group(columns: &[String], rows: &[Value]) -> BTreeMap<String, f64> {
    let col = |n: &str| columns.iter().position(|c| c.eq_ignore_ascii_case(n));
    let (Some(cost), Some(rg), Some(kind)) = (col("Cost").or_else(|| col("PreTaxCost")), col("ResourceGroupName"), col("ChargeType")) else {
        return BTreeMap::new();
    };
    let mut out: BTreeMap<String, f64> = BTreeMap::new();
    for r in rows.iter().filter(|r| !r[kind].as_str().unwrap_or_default().eq_ignore_ascii_case("Usage")) {
        let name = r[rg].as_str().unwrap_or_default();
        *out.entry(if name.is_empty() { "(sem grupo)".to_string() } else { name.to_string() }).or_default() += r[cost].as_f64().unwrap_or(0.0);
    }
    out
}

/// Projeção do mês: o consumo segue o ritmo dos dias; compras e ajustes
/// entram pelo valor.
fn projection(mtd: f64, one_off: f64, day: u32, days: u32) -> f64 {
    if day == 0 {
        return mtd;
    }
    (mtd - one_off) / f64::from(day) * f64::from(days) + one_off
}

fn cost_body(timeframe: &str, period: Option<(u64, u64)>, groups: &[&str], filter_ids: Option<&[String]>) -> Value {
    let mut body = serde_json::json!({
        "type": "ActualCost",
        "timeframe": timeframe,
        "dataset": {
            "granularity": "None",
            "aggregation": { "totalCost": { "name": "Cost", "function": "Sum" } },
            "grouping": groups.iter().map(|g| serde_json::json!({ "type": "Dimension", "name": g })).collect::<Vec<_>>(),
        },
    });
    if let Some((from, to)) = period {
        body["timePeriod"] = serde_json::json!({ "from": crate::auditlog::iso(from), "to": crate::auditlog::iso(to) });
    }
    if let Some(ids) = filter_ids {
        body["dataset"]["filter"] = serde_json::json!({ "dimensions": { "name": "ResourceId", "operator": "In", "values": ids } });
    }
    body
}

/// Custo deste mês e do anterior por grupo, custo dos recursos sem uso nos
/// últimos 30 dias e reservas. Reservas sem permissão só viram nota.
fn collect_costs(az: &Az, sub: &str, snap: &Snapshot, now: u64) -> Result<(Costs, Vec<String>), String> {
    let mut costs = Costs::default();
    let mut notes = Vec::new();
    let (cols, rows) = cost_query(az, sub, &cost_body("MonthToDate", None, &["ResourceGroupName", "ChargeType"], None))?;
    let (cur, mtd) = sum_by(&cols, &rows, "ResourceGroupName");
    costs.currency = cur;
    costs.month_to_date = mtd;
    costs.one_off = one_off_by_group(&cols, &rows);
    // Período explícito: a consulta recusa o `TheLastMonth` ("timeframe
    // TheLastMonth is currently not supported", visto numa assinatura real).
    let (cols, rows) = cost_query(az, sub, &cost_body("Custom", Some(previous_month(now)), &["ResourceGroupName"], None))?;
    let (cur, last) = sum_by(&cols, &rows, "ResourceGroupName");
    if costs.currency.is_empty() {
        costs.currency = cur;
    }
    costs.last_month = last;
    let idle = idle_ids(snap);
    if !idle.is_empty() {
        let body = cost_body("Custom", Some((now.saturating_sub(30 * 86_400), now)), &["ResourceId"], Some(&idle));
        match cost_query(az, sub, &body) {
            Ok((cols, rows)) => costs.idle = sum_by(&cols, &rows, "ResourceId").1.into_iter().map(|(k, v)| (k.to_ascii_lowercase(), v)).collect(),
            Err(e) => notes.push(format!("custo dos recursos sem uso não lido: {e}")),
        }
    }
    match get_all(az, &format!("/providers/Microsoft.Capacity/reservations?api-version={RESERVATIONS_API}")) {
        Ok(list) => costs.reservations = list.into_iter().filter(|r| applies_to(r, sub)).collect(),
        Err(e) => notes.push(format!("reservas não lidas (pedem leitura de reservas no tenant): {}", e.chars().take(160).collect::<String>())),
    }
    Ok((costs, notes))
}

/// Ids (minúsculos) dos discos e IPs sem uso: os mesmos que `discos` e
/// `ips` apontam.
fn idle_ids(snap: &Snapshot) -> Vec<String> {
    let disks = snap.list("disks").iter().filter(|d| idle_disk(d));
    let ips = snap.list("publicips").iter().filter(|ip| idle_ip(ip));
    disks.chain(ips).filter_map(|v| v["id"].as_str()).map(|id| id.to_ascii_lowercase()).collect()
}

fn idle_disk(d: &Value) -> bool {
    d["managedBy"].is_null() && s(&d["properties"], &["diskState"]) == "Unattached"
}

fn idle_ip(ip: &Value) -> bool {
    ip["properties"]["ipConfiguration"].is_null() && ip["properties"]["natGateway"].is_null()
}

/// Reserva que vale para a assinatura: escopo compartilhado ou com ela
/// entre os escopos aplicados.
fn applies_to(r: &Value, sub: &str) -> bool {
    let p = &r["properties"];
    let mine = format!("/subscriptions/{}", sub.to_ascii_lowercase());
    s(p, &["appliedScopeType"]) == "Shared"
        || p["appliedScopes"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|a| a.to_ascii_lowercase().starts_with(&mine))
        || s(p, &["appliedScopeProperties", "subscriptionId"]).eq_ignore_ascii_case(&mine)
}

pub fn audit(wanted: Option<&str>, checks: &[String], opts: Options) -> Result<Report, String> {
    let az = Az::find()?;
    let (id, name) = subscription(&az, wanted)?;
    let (snap, erros, partial) = collect(&az, &id, checks, opts.now);
    // `az account list` responde do cache mesmo com o token vencido; aí
    // toda leitura falha igual. Um erro só, que diz o que fazer.
    if !erros.is_empty() && erros.len() == checks.len() && erros.iter().all(|e| login_expired(e)) {
        return Err(login_hint(erros[0].clone()));
    }
    let mut r = build_report(&name, checks, &snap, opts, erros, partial);
    r.observacoes.insert(0, az.login_note());
    Ok(r)
}

pub fn build_report(sub_name: &str, checks: &[String], snap: &Snapshot, opts: Options, erros: Vec<String>, partial: BTreeMap<String, String>) -> Report {
    let mut achados = Vec::new();
    for c in checks {
        match c.as_str() {
            "discos" => achados.extend(check_disks(snap, opts)),
            "ips" => achados.extend(check_public_ips(snap)),
            "nsg" => achados.extend(check_nsgs(snap)),
            "postgres" => achados.extend(check_postgres(snap)),
            "storage" => achados.extend(check_storage(snap)),
            "keyvault" => achados.extend(check_keyvault(snap, opts)),
            "custos" => achados.extend(check_costs(snap, opts)),
            _ => {}
        }
    }
    if let Some(costs) = &snap.costs {
        annotate_idle_cost(&mut achados, snap, costs);
    }
    achados.sort_by(|a, b| (a.severidade, &a.verificacao, &a.recurso).cmp(&(b.severidade, &b.verificacao, &b.recurso)));
    let mut resumo = BTreeMap::from([("P0".to_string(), 0), ("P1".to_string(), 0), ("P2".to_string(), 0)]);
    for f in &achados {
        *resumo.entry(format!("{:?}", f.severidade)).or_default() += 1;
    }
    let mut observacoes = Vec::new();
    match &snap.costs {
        Some(c) => observacoes.push(cost_summary(c, opts.now)),
        None if !checks.iter().any(|c| c == "custos") => {
            observacoes.push("custos (Cost Management) e reservas não verificados: só a configuração dos recursos (verificação custos)".to_string())
        }
        None => {}
    }
    observacoes.push("o \"P0\" aqui fica para recurso fora do ar; exposição à Internet sai como P1".to_string());
    observacoes.extend(snap.notes.iter().cloned());
    observacoes.extend(partial.iter().map(|(c, why)| format!("verificação {c} parcial e fora da comparação entre rodadas: {why}")));
    Report {
        alvo: Alvo::Azure,
        contexto: sub_name.to_string(),
        ambiente: "Azure".into(),
        gerado_em: crate::auditlog::iso(opts.now),
        verificacoes: checks.to_vec(),
        resumo,
        achados,
        observacoes,
        erros,
        parciais: partial.into_keys().collect(),
        comparacao: None,
    }
}

pub fn parse_checks(v: &Value) -> Result<Vec<String>, String> {
    match v.as_array() {
        None => Ok(CHECKS.iter().map(|c| c.to_string()).collect()),
        Some(list) => {
            let mut out = Vec::new();
            for c in list {
                let c = c.as_str().ok_or("checks deve ser uma lista de nomes")?;
                if !CHECKS.contains(&c) {
                    return Err(format!("verificação '{c}' não existe no Azure; use: {}", CHECKS.join(", ")));
                }
                out.push(c.to_string());
            }
            Ok(out)
        }
    }
}

// --- Verificações --------------------------------------------------------------

fn s<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    let mut cur = v;
    for p in path {
        cur = &cur[*p];
    }
    cur.as_str().unwrap_or_default()
}

/// `/subscriptions/x/resourceGroups/<RG>/providers/...` → RG.
fn resource_group(v: &Value) -> Option<String> {
    let id = v["id"].as_str()?;
    let mut parts = id.split('/');
    parts.by_ref().find(|p| p.eq_ignore_ascii_case("resourceGroups"))?;
    parts.next().map(String::from)
}

/// `Tipo grupo/nome`, estável entre rodadas.
fn res(kind: &str, v: &Value) -> String {
    format!("{kind} {}/{}", resource_group(v).unwrap_or_else(|| "?".into()), s(v, &["name"]))
}

pub fn check_disks(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    for d in snap.list("disks").iter().filter(|d| idle_disk(d)) {
        let p = &d["properties"];
        let days = crate::auditlog::parse_iso(s(p, &["timeCreated"])).map(|t| opts.now.saturating_sub(t) / 86_400);
        out.push(finding(
            Severity::P2,
            "discos.nao-anexado",
            "Disco não anexado",
            res("Disk", d),
            format!(
                "{} GB {}, sem VM{}",
                p["diskSizeGB"],
                s(d, &["sku", "name"]),
                days.map(|n| format!(", criado há {n} dias")).unwrap_or_default()
            ),
            "disco órfão é cobrado todo mês: fazer snapshot se o dado importar e apagar o disco",
        ));
    }
    out
}

pub fn check_public_ips(snap: &Snapshot) -> Vec<Finding> {
    let mut out = Vec::new();
    for ip in snap.list("publicips").iter().filter(|ip| idle_ip(ip)) {
        let p = &ip["properties"];
        out.push(finding(
            Severity::P2,
            "ips.sem-uso",
            "IP público sem uso",
            res("PublicIP", ip),
            format!("{} ({}), não associado a nada", Some(s(p, &["ipAddress"])).filter(|a| !a.is_empty()).unwrap_or("sem endereço"), s(ip, &["sku", "name"])),
            "IP Standard parado é cobrado: apagar se não estiver reservado para um DNS ou firewall externo",
        ));
    }
    out
}

/// Portas que não deveriam aceitar a Internet inteira.
const SENSITIVE_PORTS: &[(u16, &str)] = &[
    (22, "SSH"),
    (3389, "RDP"),
    (5432, "Postgres"),
    (3306, "MySQL"),
    (1433, "SQL Server"),
    (6379, "Redis"),
    (5672, "RabbitMQ"),
    (15672, "RabbitMQ admin"),
    (9200, "OpenSearch/Elasticsearch"),
    (27017, "MongoDB"),
    (2375, "Docker"),
    (10250, "kubelet"),
];

/// Origem que significa "qualquer um na Internet".
fn from_internet(src: &str) -> bool {
    matches!(src.trim(), "*" | "Internet" | "0.0.0.0/0" | "Any" | "any" | "::/0")
}

/// "22", "1000-2000" ou "*" contém a porta?
fn range_has(range: &str, port: u16) -> bool {
    match range.trim().split_once('-') {
        _ if range.trim() == "*" => true,
        Some((a, b)) => a.trim().parse::<u16>().is_ok_and(|a| a <= port) && b.trim().parse::<u16>().is_ok_and(|b| port <= b),
        None => range.trim().parse::<u16>() == Ok(port),
    }
}

fn strings<'a>(p: &'a Value, single: &str, many: &str) -> Vec<&'a str> {
    let mut v: Vec<&str> = p[many].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
    if let Some(x) = p[single].as_str().filter(|x| !x.is_empty()) {
        v.push(x);
    }
    v
}

pub fn check_nsgs(snap: &Snapshot) -> Vec<Finding> {
    let mut out = Vec::new();
    for nsg in snap.list("nsgs") {
        let (mut all_ports, mut sensitive) = (Vec::new(), Vec::new());
        for rule in nsg["properties"]["securityRules"].as_array().into_iter().flatten() {
            let p = &rule["properties"];
            if s(p, &["direction"]) != "Inbound" || s(p, &["access"]) != "Allow" {
                continue;
            }
            let sources = strings(p, "sourceAddressPrefix", "sourceAddressPrefixes");
            if !sources.iter().any(|x| from_internet(x)) {
                continue;
            }
            let ranges = strings(p, "destinationPortRange", "destinationPortRanges");
            let name = format!("{} (prioridade {})", s(rule, &["name"]), p["priority"]);
            if ranges.iter().any(|r| r.trim() == "*") {
                all_ports.push(name);
                continue;
            }
            let hit: BTreeSet<String> = SENSITIVE_PORTS
                .iter()
                .filter(|(port, _)| ranges.iter().any(|r| range_has(r, *port)))
                .map(|(port, what)| format!("{port} {what}"))
                .collect();
            if !hit.is_empty() {
                sensitive.push(format!("{name}: {}", hit.into_iter().collect::<Vec<_>>().join(", ")));
            }
        }
        if !all_ports.is_empty() {
            out.push(finding(
                Severity::P1,
                "nsg.todas-portas-abertas",
                "Todas as portas abertas para a Internet",
                res("NSG", nsg),
                format!("regras de entrada com origem Internet e porta *: {}", all_ports.join("; ")),
                "restringir a origem (IP do escritório, VPN, Front Door) e a porta; regra Allow de * para * anula o NSG",
            ));
        }
        if !sensitive.is_empty() {
            out.push(finding(
                Severity::P1,
                "nsg.porta-sensivel-aberta",
                "Porta de administração ou banco aberta para a Internet",
                res("NSG", nsg),
                sensitive.join("; "),
                "trocar a origem * por IPs conhecidos ou acessar por VPN/Bastion/Private Endpoint; essas portas sofrem varredura o tempo todo",
            ));
        }
    }
    out
}

pub fn check_postgres(snap: &Snapshot) -> Vec<Finding> {
    let mut out = Vec::new();
    for srv in snap.list("postgres") {
        let p = &srv["properties"];
        let r = res("PostgreSQL", srv);
        let state = s(p, &["state"]);
        if !state.is_empty() && !matches!(state, "Ready" | "Stopped") {
            out.push(finding(Severity::P0, "postgres.nao-pronto", "Postgres fora do estado pronto", r.clone(), format!("state: {state}"), "ver Resource Health e o log de atividade do servidor"));
        }
        let rules = snap.firewall.get(s(srv, &["id"])).map(|v| v.as_slice()).unwrap_or(&[]);
        let range = |f: &Value| (s(f, &["properties", "startIpAddress"]).to_string(), s(f, &["properties", "endIpAddress"]).to_string());
        let open: Vec<&str> = rules.iter().filter(|f| range(f) == ("0.0.0.0".into(), "255.255.255.255".into())).map(|f| s(f, &["name"])).collect();
        let azure: Vec<&str> = rules.iter().filter(|f| range(f) == ("0.0.0.0".into(), "0.0.0.0".into())).map(|f| s(f, &["name"])).collect();
        if !open.is_empty() {
            out.push(finding(
                Severity::P1,
                "postgres.aberto-internet",
                "Postgres aberto para a Internet inteira",
                r.clone(),
                format!("regra(s) 0.0.0.0–255.255.255.255: {}", open.join(", ")),
                "apagar a regra e liberar só os IPs que precisam (ou usar acesso privado por VNet/Private Endpoint)",
            ));
        }
        if !azure.is_empty() {
            out.push(finding(
                Severity::P2,
                "postgres.qualquer-servico-azure",
                "Postgres aceita qualquer serviço do Azure",
                r.clone(),
                format!("regra 0.0.0.0 (\"Allow Azure services\"): {}", azure.join(", ")),
                "a opção vale para IPs do Azure de qualquer cliente, não só os seus: preferir as faixas de saída dos seus recursos ou acesso privado",
            ));
        }
        let days = p["backup"]["backupRetentionDays"].as_i64();
        if days.is_some_and(|d| d < 7) {
            out.push(finding(
                Severity::P2,
                "postgres.backup-curto",
                "Retenção de backup curta",
                r.clone(),
                format!("backupRetentionDays: {}", days.unwrap_or_default()),
                "com menos de 7 dias, um erro notado na semana seguinte não tem volta: subir a retenção (até 35 dias)",
            ));
        }
        if s(p, &["highAvailability", "mode"]) == "Disabled" && s(srv, &["sku", "tier"]) != "Burstable" {
            out.push(finding(
                Severity::P2,
                "postgres.sem-alta-disponibilidade",
                "Postgres sem alta disponibilidade",
                r,
                format!("highAvailability: Disabled, tier {}", s(srv, &["sku", "tier"])),
                "uma falha da zona derruba o banco até o Azure recuperar: avaliar HA (zone-redundant) onde o serviço é crítico",
            ));
        }
    }
    out
}

pub fn check_storage(snap: &Snapshot) -> Vec<Finding> {
    let mut out = Vec::new();
    for st in snap.list("storage") {
        let p = &st["properties"];
        let r = res("StorageAccount", st);
        if p["supportsHttpsTrafficOnly"] == false {
            out.push(finding(Severity::P1, "storage.http-permitido", "Storage aceita HTTP sem TLS", r.clone(), "supportsHttpsTrafficOnly: false".into(), "ligar \"secure transfer required\": dados e tokens SAS trafegam em texto puro"));
        }
        if p["allowBlobPublicAccess"] == true {
            out.push(finding(
                Severity::P2,
                "storage.blob-publico-permitido",
                "Storage permite contêiner público",
                r.clone(),
                "allowBlobPublicAccess: true".into(),
                "desligar no nível da conta impede que um contêiner vire público por engano (vazamento clássico)",
            ));
        }
        if matches!(s(p, &["minimumTlsVersion"]), "TLS1_0" | "TLS1_1") {
            out.push(finding(Severity::P2, "storage.tls-antigo", "Storage aceita TLS antigo", r.clone(), format!("minimumTlsVersion: {}", s(p, &["minimumTlsVersion"])), "exigir TLS1_2"));
        }
        if s(p, &["networkAcls", "defaultAction"]) == "Allow" && s(p, &["publicNetworkAccess"]) != "Disabled" {
            out.push(finding(
                Severity::P2,
                "storage.todas-as-redes",
                "Storage aceita conexão de qualquer rede",
                r,
                "networkAcls.defaultAction: Allow".into(),
                "restringir a VNets/IPs ou usar Private Endpoint; a chave ou um SAS vazado vale de qualquer lugar",
            ));
        }
    }
    out
}

// --- Login só leitura ----------------------------------------------------------

const AUTHZ_API: &str = "2022-04-01";

/// Um papel atribuído à identidade: (nome, escopo, ações, ações de dados).
pub type Role = (String, String, Vec<String>, Vec<String>);

/// O que um papel permite além de ler: ações que não terminam em `/read`
/// (`*`, `*/write`, `listKeys/action`...) e qualquer ação de dados que não
/// seja leitura (ex.: ler o valor de um segredo). Vazio = só leitura.
pub fn beyond_read(actions: &[String], data_actions: &[String]) -> Vec<String> {
    // `readMetadata/action` (Key Vault) lê só nome e atributos, como um GET.
    let is_read = |a: &String| {
        let a = a.to_ascii_lowercase();
        a.ends_with("/read") || a.ends_with("/readmetadata/action")
    };
    actions.iter().chain(data_actions).filter(|a| !is_read(a)).cloned().collect()
}

/// Veredito sobre os papéis: (só lê?, linhas para mostrar).
pub fn assess_roles(roles: &[Role]) -> (bool, Vec<String>) {
    let mut only_read = !roles.is_empty();
    let mut lines = Vec::new();
    for (name, scope, actions, data) in roles {
        let extra = beyond_read(actions, data);
        if extra.is_empty() {
            lines.push(format!("  ok   {name} em {scope}: só leitura"));
        } else {
            only_read = false;
            let shown: Vec<&str> = extra.iter().take(4).map(String::as_str).collect();
            lines.push(format!("  NÃO  {name} em {scope}: permite {}{}", shown.join(", "), if extra.len() > 4 { ", ..." } else { "" }));
        }
    }
    if roles.is_empty() {
        lines.push("  nenhum papel encontrado nesta assinatura para a identidade".into());
    }
    (only_read, lines)
}

/// Decodifica o trecho do meio de um JWT (base64url, sem preenchimento).
fn jwt_claims(token: &str) -> Option<Value> {
    let payload = token.trim().split('.').nth(1)?;
    let mut bits: u32 = 0;
    let mut n = 0;
    let mut out = Vec::new();
    for c in payload.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(v);
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
            bits &= (1 << n) - 1;
        }
    }
    serde_json::from_slice(&out).ok()
}

/// Papéis da identidade do login na assinatura, com o que cada um permite.
/// O token só é lido aqui para saber o id (`oid`) da identidade: nunca é
/// mostrado nem gravado.
fn roles_of_login(az: &Az, sub: &str) -> Result<(String, Vec<Role>), String> {
    let token = az.run(&["account", "get-access-token", "--query", "accessToken", "-o", "tsv", "--only-show-errors"]).map_err(login_hint)?;
    let claims = jwt_claims(&String::from_utf8_lossy(&token)).ok_or("token do login em formato inesperado")?;
    let oid = s(&claims, &["oid"]).to_string();
    if oid.len() != 36 || !oid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err("o token do login não traz o id da identidade (oid)".into());
    }
    let who = [&["upn"][..], &["unique_name"], &["appid"]].iter().map(|p| s(&claims, p)).find(|v| !v.is_empty()).unwrap_or(&oid).to_string();
    let assignments = get_all(az, &format!("/subscriptions/{sub}/providers/Microsoft.Authorization/roleAssignments?api-version={AUTHZ_API}&$filter=assignedTo('{oid}')"))?;
    let mut roles = Vec::new();
    for a in &assignments {
        let def = s(a, &["properties", "roleDefinitionId"]);
        // O id vem do próprio ARM; só um caminho de definição de papel vira URL.
        if !def.to_ascii_lowercase().contains("/providers/microsoft.authorization/roledefinitions/") || def.contains("..") {
            continue;
        }
        let url = format!("{def}?api-version={AUTHZ_API}");
        let out = az.run(&["rest", "--method", "get", "--url", &url, "--only-show-errors"])?;
        let d: Value = serde_json::from_slice(&out).map_err(|e| format!("definição de papel inválida: {e}"))?;
        let list = |key: &str| -> Vec<String> {
            d["properties"]["permissions"].as_array().into_iter().flatten().flat_map(|p| p[key].as_array().cloned().unwrap_or_default()).filter_map(|v| v.as_str().map(String::from)).collect()
        };
        roles.push((s(&d, &["properties", "roleName"]).to_string(), s(a, &["properties", "scope"]).to_string(), list("actions"), list("dataActions")));
    }
    Ok((who, roles))
}

/// `colmeia-cli azure-leitura status`: há login só leitura? De quem? Os
/// papéis dele só leem? Devolve (texto, tudo certo).
pub fn reader_status() -> Result<(String, bool), String> {
    let dir = reader_dir().map_err(|e| e.to_string())?;
    let Some(config_dir) = reader_login() else {
        return Ok((
            format!(
                "Login só leitura do Colmeia: não configurado ({}).\nA auditoria e os agentes do Azure usam o seu `az login`.\nPara configurar: colmeia-cli azure-leitura login (entre com uma conta ou service principal que só tenha o papel Reader)\n",
                dir.display()
            ),
            false,
        ));
    };
    let az = Az { program: az_program()?, config_dir: Some(config_dir) };
    let (id, name) = subscription(&az, None)?;
    let (who, roles) = roles_of_login(&az, &id)?;
    let (ok, lines) = assess_roles(&roles);
    let verdict = if ok {
        "Só leitura: a auditoria e os agentes do Azure usam este login."
    } else {
        "ATENÇÃO: esta identidade pode fazer mais do que ler. Troque por uma só com o papel Reader (colmeia-cli azure-leitura sair e login de novo)."
    };
    Ok((
        format!(
            "Login só leitura do Colmeia: {who}\nAssinatura: {name} ({id})\nPapéis na assinatura (atribuição direta ou por grupo):\n{}\n{verdict}\n",
            lines.join("\n")
        ),
        ok,
    ))
}

/// `colmeia-cli azure-leitura login [-- <opções do az login>]`: roda o
/// `az login` interativo com a pasta do Colmeia.
pub fn reader_login_interactive(extra: &[String]) -> Result<(), String> {
    let dir = reader_dir().map_err(|e| e.to_string())?;
    crate::session::private_dir(&dir).map_err(|e| format!("não foi possível criar {}: {e}", dir.display()))?;
    let status = std::process::Command::new(az_program()?)
        .arg("login")
        .args(extra)
        .env("AZURE_CONFIG_DIR", &dir)
        .status()
        .map_err(|e| format!("não foi possível executar o az login: {e}"))?;
    if !status.success() {
        return Err(format!("az login terminou com {status}"));
    }
    Ok(())
}

/// `colmeia-cli azure-leitura sair`: desfaz o login e apaga a pasta dele.
pub fn reader_logout() -> Result<String, String> {
    let dir = reader_dir().map_err(|e| e.to_string())?;
    if !dir.exists() {
        return Ok("Não há login só leitura configurado.".into());
    }
    // Só apaga a pasta que é dele (nome fixo dentro da pasta de dados).
    if dir.file_name().and_then(|n| n.to_str()) != Some("azure-leitura") {
        return Err(format!("pasta inesperada: {}", dir.display()));
    }
    if let Ok(program) = az_program() {
        let _ = kube::run_env(&program, &["logout", "--only-show-errors"], &[("AZURE_CONFIG_DIR".into(), dir.display().to_string())], TIMEOUT);
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("não foi possível apagar {}: {e}", dir.display()))?;
    Ok("Login só leitura removido: a auditoria e os agentes do Azure voltam a usar o seu `az login`.".into())
}

/// Validade de um item do Key Vault: o ARM devolve `exp` em segundos Unix
/// (às vezes como texto ISO). None: sem validade.
fn expiry(attrs: &Value) -> Option<u64> {
    attrs["exp"].as_u64().or_else(|| attrs["exp"].as_str().and_then(crate::auditlog::parse_iso))
}

/// Cofres sem proteção contra exclusão definitiva e segredos, chaves e
/// certificados vencidos ou vencendo. Só a data é lida, nunca o valor.
pub fn check_keyvault(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    for vault in snap.list("vaults") {
        let vname = s(vault, &["name"]);
        let rg = resource_group(vault).unwrap_or_else(|| "?".into());
        if vault["properties"]["enablePurgeProtection"] != true {
            out.push(finding(
                Severity::P2,
                "keyvault.sem-protecao-purga",
                "Key Vault sem proteção contra exclusão definitiva",
                res("KeyVault", vault),
                "enablePurgeProtection: desligado".into(),
                "ligar a proteção (não dá para desligar depois): sem ela, um segredo apagado por engano ou por um invasor pode ser purgado antes de ser recuperado",
            ));
        }
        let items = snap.vault_items.get(s(vault, &["id"])).map(Vec::as_slice).unwrap_or(&[]);
        // Certificado cria um segredo e uma chave com o mesmo nome: conta uma vez só.
        let certs: BTreeSet<&str> = items.iter().filter(|i| is_cert(i)).map(item_name).collect();
        for item in items {
            let attrs = &item["properties"]["attributes"];
            let name = item_name(item);
            if attrs["enabled"] == false || (item["_tipo"] == "chave" && certs.contains(name)) {
                continue;
            }
            let Some(exp) = expiry(attrs) else { continue };
            let (kind, label, vencido) = match (item["_tipo"].as_str(), is_cert(item)) {
                (_, true) => ("KeyVaultCertificate", "Certificado", "vencido"),
                (Some("chave"), _) => ("KeyVaultKey", "Chave", "vencida"),
                _ => ("KeyVaultSecret", "Segredo", "vencido"),
            };
            let recurso = format!("{kind} {rg}/{vname}/{name}");
            let quando = crate::auditlog::iso(exp);
            // Segredo de um pedido de certificado do App Service (tags
            // `CertificateId` e `CertificateState`): pedido que falhou ou foi
            // substituído deixa sobra, não risco de queda.
            let order = s(item, &["tags", "CertificateState"]);
            let order_note = if order.is_empty() { String::new() } else { format!("; segredo de pedido de certificado do App Service (estado do pedido: {order})") };
            if exp <= opts.now {
                let leftover = !order.is_empty() && order != "Ready";
                out.push(finding(
                    if leftover { Severity::P2 } else { Severity::P1 },
                    "keyvault.vencido",
                    &format!("{label} do Key Vault {vencido}"),
                    recurso,
                    format!("venceu em {}{order_note}", &quando[..10]),
                    if leftover {
                        "sobra de um pedido do App Service que não está pronto (falhou ou foi substituído): conferir que nenhum app usa e apagar o segredo"
                    } else {
                        "se ainda é usado, o sistema que depende dele já falha ou vai falhar ao renovar a sessão: renovar; se não é usado, desativar"
                    },
                ));
                continue;
            }
            let days = (exp - opts.now) / 86_400;
            let sev = match days {
                d if d < 14 => Severity::P1,
                d if d < 30 => Severity::P2,
                _ => continue,
            };
            out.push(finding(
                sev,
                "keyvault.vencendo",
                &format!("{label} do Key Vault vence em {days} dias"),
                recurso,
                format!("vence em {}{order_note}", &quando[..10]),
                "renovar antes do vencimento e conferir quem o usa (app registration, conexão, TLS): o vencimento derruba o serviço sem aviso",
            ));
        }
    }
    out
}

fn is_cert(item: &Value) -> bool {
    item["_tipo"] == "segredo" && matches!(s(item, &["properties", "contentType"]), "application/x-pkcs12" | "application/x-pem-file")
}

/// Nome do item: último trecho do id (o `name` do ARM pode vir como `cofre/item`).
fn item_name(item: &Value) -> &str {
    s(item, &["id"]).rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or_else(|| s(item, &["name"]))
}

/// Mês passado inteiro, em UTC: do dia 1 às 00:00:00 ao último dia às 23:59:59.
fn previous_month(now: u64) -> (u64, u64) {
    let (y, m, ..) = crate::auditlog::utc(now);
    let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    let first = |y: i64, m: u32| crate::auditlog::parse_iso(&format!("{y:04}-{m:02}-01T00:00:00Z")).unwrap_or(0);
    (first(py, pm), first(y, m).saturating_sub(1))
}

/// Dias decorridos no mês (contando hoje) e dias do mês, em UTC.
fn month_progress(now: u64) -> (u32, u32) {
    let (y, m, d, ..) = crate::auditlog::utc(now);
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    let first = |y: i64, m: u32| crate::auditlog::parse_iso(&format!("{y:04}-{m:02}-01T00:00:00Z")).unwrap_or(0);
    (d, ((first(ny, nm) - first(y, m)) / 86_400) as u32)
}

/// A partir de quantos dias do mês a projeção do custo vale alguma coisa.
const MIN_DAYS_FOR_PROJECTION: u32 = 5;
/// Aumento projetado (sobre o mês passado) que vira achado.
const COST_GROWTH: f64 = 1.3;
/// Custo mensal abaixo do qual o aumento de um grupo não interessa.
const MIN_GROUP_COST: f64 = 50.0;
/// Uso de reserva (30 dias, %) abaixo do qual se paga por capacidade parada.
const MIN_RESERVATION_USE: f64 = 80.0;

/// Grupos com custo projetado bem acima do mês passado e reservas
/// subutilizadas ou vencendo sem renovação.
pub fn check_costs(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let Some(c) = &snap.costs else { return vec![] };
    let mut out = Vec::new();
    let (day, days) = month_progress(opts.now);
    if day >= MIN_DAYS_FOR_PROJECTION {
        for (rg, mtd) in &c.month_to_date {
            let last = c.last_month.get(rg).copied().unwrap_or(0.0);
            let one_off = c.one_off.get(rg).copied().unwrap_or(0.0);
            let projected = projection(*mtd, one_off, day, days);
            if last >= MIN_GROUP_COST && projected >= last * COST_GROWTH {
                out.push(finding(
                    Severity::P2,
                    "custos.aumento",
                    "Custo do grupo subindo",
                    format!("ResourceGroup {rg}"),
                    format!(
                        "mês passado {}; este mês até o dia {day}: {}, projeção {} (+{:.0}%){}",
                        money(last, &c.currency),
                        money(*mtd, &c.currency),
                        money(projected, &c.currency),
                        (projected / last - 1.0) * 100.0,
                        if one_off > 0.0 { format!("; compras e ajustes do mês, fora do ritmo diário: {}", money(one_off, &c.currency)) } else { String::new() }
                    ),
                    "ver no Cost Management (análise de custo por recurso) o que entrou ou cresceu neste mês",
                ));
            }
        }
    }
    for r in &c.reservations {
        let p = &r["properties"];
        let name = Some(s(p, &["displayName"])).filter(|n| !n.is_empty()).unwrap_or_else(|| s(r, &["name"]));
        let recurso = format!("Reservation {name}");
        if s(p, &["provisioningState"]).eq_ignore_ascii_case("Expired") {
            continue;
        }
        let use30 = p["utilization"]["aggregates"].as_array().into_iter().flatten().find(|a| a["grain"].as_f64() == Some(30.0)).and_then(|a| a["value"].as_f64());
        if let Some(u) = use30.filter(|u| *u < MIN_RESERVATION_USE) {
            out.push(finding(
                Severity::P2,
                "custos.reserva-subutilizada",
                "Reserva subutilizada",
                recurso.clone(),
                format!("uso de {u:.0}% nos últimos 30 dias ({})", s(p, &["reservedResourceType"])),
                "a reserva é paga cheia: trocar o escopo, o tamanho (exchange) ou deixar de renovar",
            ));
        }
        let expiry = crate::auditlog::parse_iso(s(p, &["expiryDateTime"]))
            .or_else(|| crate::auditlog::parse_iso(&format!("{}T00:00:00Z", s(p, &["expiryDate"]))));
        if let Some(exp) = expiry.filter(|e| *e > opts.now) {
            let days = (exp - opts.now) / 86_400;
            if days < 30 && p["renew"] != true {
                out.push(finding(
                    if days < 7 { Severity::P1 } else { Severity::P2 },
                    "custos.reserva-vencendo",
                    &format!("Reserva vence em {days} dias sem renovação"),
                    recurso,
                    format!("vence em {}, renovação automática desligada", &crate::auditlog::iso(exp)[..10]),
                    "ao vencer, o recurso passa a ser cobrado pelo preço cheio: renovar ou ligar a renovação automática, se ainda for usado",
                ));
            }
        }
    }
    out
}

/// Acrescenta, nos achados de disco e IP sem uso, quanto custaram nos
/// últimos 30 dias (mesmo recurso, mesma regra: a identidade não muda).
fn annotate_idle_cost(achados: &mut [Finding], snap: &Snapshot, costs: &Costs) {
    let by_res: HashMap<String, &str> = snap
        .list("disks")
        .iter()
        .map(|d| (res("Disk", d), d))
        .chain(snap.list("publicips").iter().map(|ip| (res("PublicIP", ip), ip)))
        .map(|(r, v)| (r, s(v, &["id"])))
        .collect();
    for f in achados.iter_mut().filter(|f| matches!(f.regra.as_str(), "discos.nao-anexado" | "ips.sem-uso")) {
        let Some(cost) = by_res.get(&f.recurso).and_then(|id| costs.idle.get(&id.to_ascii_lowercase())) else { continue };
        f.evidencia = format!("{}; custou {} nos últimos 30 dias", f.evidencia, money(*cost, &costs.currency));
    }
}

/// Resumo de custo do relatório: total do mês passado, deste mês até hoje,
/// projeção e os maiores grupos.
fn cost_summary(c: &Costs, now: u64) -> String {
    let total = |m: &BTreeMap<String, f64>| m.values().sum::<f64>();
    let (day, days) = month_progress(now);
    let mtd = total(&c.month_to_date);
    let mut top: Vec<(&String, &f64)> = c.month_to_date.iter().collect();
    top.sort_by(|a, b| b.1.total_cmp(a.1));
    let top: Vec<String> = top.iter().take(5).map(|(rg, v)| format!("{rg} {}", money(**v, &c.currency))).collect();
    format!(
        "custos: mês passado {}; este mês até o dia {day}: {} (projeção {}); maiores grupos: {}; reservas que valem para a assinatura: {}",
        money(total(&c.last_month), &c.currency),
        money(mtd, &c.currency),
        money(projection(mtd, total(&c.one_off), day, days), &c.currency),
        if top.is_empty() { "nenhum".to_string() } else { top.join(", ") },
        c.reservations.len()
    )
}

/// `BRL 1.234,56`: separador de milhar e vírgula decimal, como no Brasil.
fn money(v: f64, currency: &str) -> String {
    let cents = (v * 100.0).round() as i64;
    let (int, frac) = (cents.abs() / 100, cents.abs() % 100);
    let digits = int.to_string();
    let mut grouped = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    let sign = if cents < 0 { "-" } else { "" };
    let cur = if currency.is_empty() { "" } else { " " };
    format!("{currency}{cur}{sign}{grouped},{frac:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: u64 = 1_792_108_800; // 2026-10-16T00:00:00Z
    const SUB: &str = "/subscriptions/f01fd13a-0000-0000-0000-000000000000";

    fn snap(items: &[(&str, Value)]) -> Snapshot {
        let mut s = Snapshot::default();
        for (k, v) in items {
            s.items.insert(k.to_string(), v.as_array().unwrap().clone());
        }
        s
    }

    fn titles(f: &[Finding]) -> Vec<(Severity, &str, &str)> {
        f.iter().map(|f| (f.severidade, f.titulo.as_str(), f.recurso.as_str())).collect()
    }

    fn id(rg: &str, provider: &str, name: &str) -> String {
        format!("{SUB}/resourceGroups/{rg}/providers/{provider}/{name}")
    }

    #[test]
    fn disco_orfao_e_ip_sem_uso() {
        let disk = |name: &str, managed: Value, state: &str| {
            json!({ "name": name, "id": id("RG-APP", "Microsoft.Compute/disks", name), "managedBy": managed, "sku": { "name": "Premium_LRS" },
                    "properties": { "diskSizeGB": 512, "diskState": state, "timeCreated": "2026-07-18T00:00:00Z" } })
        };
        let s = snap(&[
            ("disks", json!([disk("orfao", Value::Null, "Unattached"), disk("em-uso", json!("/subscriptions/x/vm"), "Attached"), disk("reservado", Value::Null, "Reserved")])),
            ("publicips", json!([
                { "name": "pip-parado", "id": id("RG-NET", "Microsoft.Network/publicIPAddresses", "pip-parado"), "sku": { "name": "Standard" }, "properties": { "ipAddress": "20.1.2.3" } },
                { "name": "pip-lb", "id": id("RG-NET", "Microsoft.Network/publicIPAddresses", "pip-lb"), "sku": { "name": "Standard" }, "properties": { "ipAddress": "20.1.2.4", "ipConfiguration": { "id": "x" } } },
                { "name": "pip-nat", "id": id("RG-NET", "Microsoft.Network/publicIPAddresses", "pip-nat"), "sku": { "name": "Standard" }, "properties": { "natGateway": { "id": "x" } } },
            ])),
        ]);
        let f = check_disks(&s, Options { now: NOW });
        assert_eq!(titles(&f), [(Severity::P2, "Disco não anexado", "Disk RG-APP/orfao")]);
        assert!(f[0].evidencia.contains("512 GB Premium_LRS") && f[0].evidencia.contains("90 dias"), "{}", f[0].evidencia);
        let f = check_public_ips(&s);
        assert_eq!(titles(&f), [(Severity::P2, "IP público sem uso", "PublicIP RG-NET/pip-parado")]);
        assert!(f[0].evidencia.contains("20.1.2.3"));
    }

    #[test]
    fn nsg_com_porta_sensivel_ou_tudo_aberto_para_a_internet() {
        let rule = |name: &str, src: Value, ports: Value, access: &str| {
            let mut p = json!({ "direction": "Inbound", "access": access, "priority": 100 });
            match src {
                Value::Array(_) => p["sourceAddressPrefixes"] = src,
                _ => p["sourceAddressPrefix"] = src,
            }
            match ports {
                Value::Array(_) => p["destinationPortRanges"] = ports,
                _ => p["destinationPortRange"] = ports,
            }
            json!({ "name": name, "properties": p })
        };
        let nsg = |name: &str, rules: Value| json!({ "name": name, "id": id("RG-NET", "Microsoft.Network/networkSecurityGroups", name), "properties": { "securityRules": rules } });
        let s = snap(&[(
            "nsgs",
            json!([
                nsg("nsg-db", json!([rule("ssh", json!("*"), json!("22"), "Allow"), rule("pg", json!(["Internet"]), json!(["5000-5500", "443"]), "Allow")])),
                nsg("nsg-tudo", json!([rule("any", json!("0.0.0.0/0"), json!("*"), "Allow")])),
                nsg("nsg-ok", json!([
                    rule("https", json!("*"), json!("443"), "Allow"),
                    rule("ssh-vpn", json!("10.0.0.0/8"), json!("22"), "Allow"),
                    rule("deny-ssh", json!("*"), json!("22"), "Deny"),
                ])),
            ]),
        )]);
        let f = check_nsgs(&s);
        assert_eq!(
            titles(&f),
            [
                (Severity::P1, "Porta de administração ou banco aberta para a Internet", "NSG RG-NET/nsg-db"),
                (Severity::P1, "Todas as portas abertas para a Internet", "NSG RG-NET/nsg-tudo"),
            ]
        );
        assert!(f[0].evidencia.contains("22 SSH") && f[0].evidencia.contains("5432 Postgres"), "{}", f[0].evidencia);
        assert!(range_has("1000-2000", 1433) && !range_has("1000-2000", 22) && range_has("*", 1) && !range_has("abc", 22));
    }

    #[test]
    fn postgres_aberto_backup_curto_e_sem_ha() {
        let srv = |name: &str, tier: &str, ha: &str, days: i64, state: &str| {
            json!({ "name": name, "id": id("RG-DB", "Microsoft.DBforPostgreSQL/flexibleServers", name), "sku": { "tier": tier },
                    "properties": { "state": state, "network": { "publicNetworkAccess": "Enabled" }, "backup": { "backupRetentionDays": days }, "highAvailability": { "mode": ha } } })
        };
        let mut s = snap(&[("postgres", json!([srv("pg-prod", "GeneralPurpose", "Disabled", 5, "Ready"), srv("pg-dev", "Burstable", "Disabled", 7, "Updating")]))]);
        let fw = |name: &str, a: &str, b: &str| json!({ "name": name, "properties": { "startIpAddress": a, "endIpAddress": b } });
        s.firewall.insert(id("RG-DB", "Microsoft.DBforPostgreSQL/flexibleServers", "pg-prod"), vec![fw("AllowAll", "0.0.0.0", "255.255.255.255"), fw("AllowAllAzureServicesAndResourcesWithinAzureIps", "0.0.0.0", "0.0.0.0"), fw("escritorio", "200.1.1.1", "200.1.1.1")]);
        let t = titles(&check_postgres(&s)).into_iter().map(|(sev, t, r)| (sev, t.to_string(), r.to_string())).collect::<Vec<_>>();
        let has = |sev, title: &str, r: &str| t.contains(&(sev, title.to_string(), r.to_string()));
        assert!(has(Severity::P1, "Postgres aberto para a Internet inteira", "PostgreSQL RG-DB/pg-prod"), "{t:?}");
        assert!(has(Severity::P2, "Postgres aceita qualquer serviço do Azure", "PostgreSQL RG-DB/pg-prod"), "{t:?}");
        assert!(has(Severity::P2, "Retenção de backup curta", "PostgreSQL RG-DB/pg-prod"), "{t:?}");
        assert!(has(Severity::P2, "Postgres sem alta disponibilidade", "PostgreSQL RG-DB/pg-prod"), "{t:?}");
        assert!(has(Severity::P0, "Postgres fora do estado pronto", "PostgreSQL RG-DB/pg-dev"), "{t:?}");
        assert_eq!(t.iter().filter(|x| x.2.ends_with("pg-dev")).count(), 1, "Burstable sem HA e backup de 7 dias não contam: {t:?}");
    }

    #[test]
    fn storage_http_blob_publico_tls_e_rede() {
        let st = |name: &str, props: Value| json!({ "name": name, "id": id("RG-ST", "Microsoft.Storage/storageAccounts", name), "properties": props });
        let s = snap(&[(
            "storage",
            json!([
                st("velho", json!({ "supportsHttpsTrafficOnly": false, "allowBlobPublicAccess": true, "minimumTlsVersion": "TLS1_0", "networkAcls": { "defaultAction": "Allow" } })),
                st("bom", json!({ "supportsHttpsTrafficOnly": true, "allowBlobPublicAccess": false, "minimumTlsVersion": "TLS1_2", "networkAcls": { "defaultAction": "Deny" } })),
                st("privado", json!({ "supportsHttpsTrafficOnly": true, "minimumTlsVersion": "TLS1_2", "publicNetworkAccess": "Disabled", "networkAcls": { "defaultAction": "Allow" } })),
            ]),
        )]);
        let f = check_storage(&s);
        let regras: Vec<&str> = f.iter().map(|x| x.regra.as_str()).collect();
        assert_eq!(regras, ["storage.http-permitido", "storage.blob-publico-permitido", "storage.tls-antigo", "storage.todas-as-redes"]);
        assert!(f.iter().all(|x| x.recurso == "StorageAccount RG-ST/velho"));
    }

    #[test]
    fn relatorio_do_azure_tem_alvo_regras_e_parcial() {
        let s = snap(&[("disks", json!([])), ("postgres", json!([]))]);
        let partial = BTreeMap::from([("postgres".to_string(), "regras de firewall de pg não lidas: Forbidden".to_string())]);
        let r = build_report("Assinatura-Prod", &["discos".into(), "postgres".into()], &s, Options { now: NOW }, vec![], partial);
        assert_eq!((r.alvo, r.contexto.as_str(), r.ambiente.as_str()), (Alvo::Azure, "Assinatura-Prod", "Azure"));
        assert_eq!(r.parciais, ["postgres"]);
        assert!(r.observacoes.iter().any(|o| o.contains("custos")));
        assert_eq!(crate::report::report_name(r.alvo, &r.contexto), "azure-assinatura-prod");
        let md = crate::report::markdown(&r);
        assert!(md.starts_with("# Auditoria Azure: Assinatura-Prod (Azure)"), "{md}");
        assert!(crate::report::html(&r).contains("nenhum recurso do Azure foi alterado"));
        assert!(parse_checks(&json!(["discos", "nsg"])).is_ok());
        assert!(parse_checks(&json!(["chaves"])).unwrap_err().contains("não existe"));
        for c in CHECKS.iter().filter(|c| **c != "custos") {
            let (_, path, api) = source_for(c).unwrap();
            assert!(path.starts_with("/providers/Microsoft.") && api.len() == 10, "{c}");
        }
        assert!(source_for("custos").is_none(), "custos usa a consulta do Cost Management, não uma lista");
    }

    #[test]
    fn login_vencido_vira_uma_mensagem_que_diz_o_que_fazer() {
        let e = "disks: az rest --method get --url /x: ERROR: AADSTS70043: The refresh token has expired or is invalid due to sign-in frequency checks";
        assert!(login_expired(e));
        assert!(login_hint(e.into()).starts_with("login do Azure vencido ou ausente: rode `az login`"));
        assert!(!login_expired("nsgs: Forbidden"));
        assert_eq!(login_hint("nsgs: Forbidden".into()), "nsgs: Forbidden");
    }

    #[test]
    fn grupo_de_recursos_do_id_e_segmento_seguro() {
        assert_eq!(resource_group(&json!({ "id": id("Rg-1", "x/y", "n") })).as_deref(), Some("Rg-1"));
        assert_eq!(resource_group(&json!({ "id": "/subscriptions/x/resourcegroups/rg2/providers/a" })).as_deref(), Some("rg2"));
        assert!(safe_segment("pg-app_01.(x)"));
        assert!(!safe_segment("a/../b") && !safe_segment("a&b") && !safe_segment(""));
    }

    const DAY: u64 = 86_400;

    fn vault(rg: &str, name: &str, purge: bool) -> Value {
        json!({ "id": id(rg, "Microsoft.KeyVault/vaults", name), "name": name, "properties": { "enablePurgeProtection": purge } })
    }

    fn kv_item(vault_id: &str, tipo: &str, name: &str, exp: Option<u64>, extra: Value) -> Value {
        let path = if tipo == "chave" { "keys" } else { "secrets" };
        let mut v = json!({ "id": format!("{vault_id}/{path}/{name}"), "name": name, "_tipo": tipo,
                            "properties": { "attributes": { "enabled": true } } });
        if let Some(e) = exp {
            v["properties"]["attributes"]["exp"] = e.into();
        }
        if let Value::Object(m) = extra {
            for (k, val) in m {
                v["properties"][k] = val;
            }
        }
        v
    }

    #[test]
    fn keyvault_vencido_vencendo_certificado_e_protecao_contra_purga() {
        let cofre = vault("rg-app", "cofre-app", false);
        let protegido = vault("rg-app", "cofre-seguro", true);
        let vid = id("rg-app", "Microsoft.KeyVault/vaults", "cofre-app");
        let pkcs = json!({ "contentType": "application/x-pkcs12" });
        let mut s = snap(&[("vaults", json!([cofre, protegido]))]);
        s.vault_items.insert(
            vid.clone(),
            vec![
                kv_item(&vid, "segredo", "senha-banco", Some(NOW - DAY), json!({})),
                kv_item(&vid, "segredo", "token-api", Some(NOW + 5 * DAY), json!({})),
                kv_item(&vid, "segredo", "client-secret", Some(NOW + 20 * DAY), json!({})),
                kv_item(&vid, "segredo", "longe", Some(NOW + 200 * DAY), json!({})),
                kv_item(&vid, "segredo", "sem-validade", None, json!({})),
                kv_item(&vid, "segredo", "tls-site", Some(NOW + 10 * DAY), pkcs),
                // A chave do certificado tem o mesmo nome: não conta de novo.
                kv_item(&vid, "chave", "tls-site", Some(NOW + 10 * DAY), json!({})),
                kv_item(&vid, "chave", "assinatura", Some(NOW - 3 * DAY), json!({})),
            ],
        );
        let mut desligado = kv_item(&vid, "segredo", "desligado", Some(NOW - DAY), json!({}));
        desligado["properties"]["attributes"]["enabled"] = false.into();
        s.vault_items.get_mut(&vid).unwrap().push(desligado);
        let f = check_keyvault(&s, Options { now: NOW });
        assert_eq!(
            titles(&f),
            [
                (Severity::P2, "Key Vault sem proteção contra exclusão definitiva", "KeyVault rg-app/cofre-app"),
                (Severity::P1, "Segredo do Key Vault vencido", "KeyVaultSecret rg-app/cofre-app/senha-banco"),
                (Severity::P1, "Segredo do Key Vault vence em 5 dias", "KeyVaultSecret rg-app/cofre-app/token-api"),
                (Severity::P2, "Segredo do Key Vault vence em 20 dias", "KeyVaultSecret rg-app/cofre-app/client-secret"),
                (Severity::P1, "Certificado do Key Vault vence em 10 dias", "KeyVaultCertificate rg-app/cofre-app/tls-site"),
                (Severity::P1, "Chave do Key Vault vencida", "KeyVaultKey rg-app/cofre-app/assinatura"),
            ]
        );
        assert_eq!(f[1].evidencia, "venceu em 2026-10-15");
        assert_eq!(f[1].regra, "keyvault.vencido");
        assert_eq!(f[2].regra, f[3].regra, "P1 e P2 de validade: mesma regra, a identidade não muda quando a data se aproxima");
        assert!(f.iter().all(|x| !x.evidencia.contains("value")), "nenhum valor de segredo no relatório");
    }

    #[test]
    fn dinheiro_e_progresso_do_mes() {
        assert_eq!(money(1234.567, "BRL"), "BRL 1.234,57");
        assert_eq!(money(0.5, "USD"), "USD 0,50");
        assert_eq!(money(1_000_000.0, "BRL"), "BRL 1.000.000,00");
        assert_eq!(money(-12.3, ""), "-12,30");
        assert_eq!(month_progress(NOW), (16, 31), "16 de outubro");
        assert_eq!(month_progress(crate::auditlog::parse_iso("2028-02-29T10:00:00Z").unwrap()), (29, 29), "fevereiro bissexto");
        assert_eq!(month_progress(crate::auditlog::parse_iso("2026-12-01T00:00:00Z").unwrap()), (1, 31), "dezembro vira o ano");
        let iso = |(a, b): (u64, u64)| (crate::auditlog::iso(a), crate::auditlog::iso(b));
        assert_eq!(iso(previous_month(NOW)), ("2026-09-01T00:00:00Z".into(), "2026-09-30T23:59:59Z".into()));
        let jan = crate::auditlog::parse_iso("2027-01-10T12:00:00Z").unwrap();
        assert_eq!(iso(previous_month(jan)), ("2026-12-01T00:00:00Z".into(), "2026-12-31T23:59:59Z".into()), "janeiro: dezembro do ano anterior");
        let mar = crate::auditlog::parse_iso("2028-03-01T00:00:00Z").unwrap();
        assert_eq!(iso(previous_month(mar)).1, "2028-02-29T23:59:59Z", "fevereiro bissexto");
    }

    #[test]
    fn keyvault_segredo_de_pedido_do_app_service_que_falhou_e_sobra() {
        let vid = id("rg-app", "Microsoft.KeyVault/vaults", "cofre");
        let mut s = snap(&[("vaults", json!([vault("rg-app", "cofre", true)]))]);
        let order = |name: &str, state: &str, exp: u64| {
            let mut v = kv_item(&vid, "segredo", name, Some(exp), json!({ "contentType": "application/x-pkcs12" }));
            v["tags"] = json!({ "CertificateId": "/subscriptions/x/resourceGroups/rg-app/providers/Microsoft.CertificateRegistration/certificateOrders/c", "CertificateState": state });
            v
        };
        s.vault_items.insert(
            vid.clone(),
            vec![
                order("site-certificado1234", "CertificateOrderFailed", NOW - 30 * DAY),
                order("site-novo5678", "Ready", NOW - DAY),
                order("site-renovando", "Ready", NOW + 10 * DAY),
            ],
        );
        let f = check_keyvault(&s, Options { now: NOW });
        let got: Vec<(Severity, &str)> = f.iter().map(|x| (x.severidade, x.recurso.as_str())).collect();
        assert_eq!(
            got,
            [
                (Severity::P2, "KeyVaultCertificate rg-app/cofre/site-certificado1234"),
                (Severity::P1, "KeyVaultCertificate rg-app/cofre/site-novo5678"),
                (Severity::P1, "KeyVaultCertificate rg-app/cofre/site-renovando"),
            ],
            "pedido que falhou: sobra (P2); pedido pronto e vencido: P1"
        );
        assert!(f[0].evidencia.ends_with("estado do pedido: CertificateOrderFailed)") && f[0].recomendacao.starts_with("sobra"), "{:?}", f[0]);
        assert!(f[2].evidencia.contains("estado do pedido: Ready"));
    }

    #[test]
    fn consulta_de_custo_soma_por_coluna_e_monta_o_corpo() {
        let cols: Vec<String> = ["Cost", "ResourceGroupName", "Currency"].iter().map(|c| c.to_string()).collect();
        let rows = vec![json!([100.5, "rg-a", "BRL"]), json!([20.0, "rg-b", "BRL"]), json!([0.25, "rg-a", "BRL"]), json!([3.0, "", "BRL"])];
        let (cur, by) = sum_by(&cols, &rows, "ResourceGroupName");
        assert_eq!(cur, "BRL");
        assert_eq!(by.get("rg-a"), Some(&100.75));
        assert_eq!(by.get("(sem grupo)"), Some(&3.0));
        assert!(sum_by(&["X".to_string()], &rows, "ResourceGroupName").1.is_empty(), "sem coluna de custo: nada");
        let b = cost_body("Custom", Some((NOW - 30 * DAY, NOW)), &["ResourceId"], Some(&["/sub/x/disk".to_string()]));
        assert_eq!(b["type"], "ActualCost");
        assert_eq!(b["timePeriod"]["to"], "2026-10-16T00:00:00Z");
        assert_eq!(b["dataset"]["filter"]["dimensions"]["values"][0], "/sub/x/disk");
        assert!(cost_body("MonthToDate", None, &["ResourceGroupName"], None).get("timePeriod").is_none());
        let two = cost_body("MonthToDate", None, &["ResourceGroupName", "ChargeType"], None);
        assert_eq!(two["dataset"]["grouping"][1]["name"], "ChargeType");
    }

    #[test]
    fn custos_aumento_reservas_e_custo_dos_recursos_sem_uso() {
        let disk = json!({ "id": id("RG-X", "Microsoft.Compute/disks", "orfao"), "name": "orfao", "managedBy": null, "sku": { "name": "Premium_LRS" },
                           "properties": { "diskState": "Unattached", "diskSizeGB": 128, "timeCreated": "2026-01-01T00:00:00Z" } });
        let reserva = |name: &str, scope: Value, use30: f64, expiry: &str, renew: bool| {
            let mut r = json!({ "name": name, "properties": { "displayName": name, "reservedResourceType": "VirtualMachines", "expiryDateTime": expiry, "renew": renew,
                    "utilization": { "aggregates": [{ "grain": 7.0, "grainUnit": "days", "value": 99.0 }, { "grain": 30.0, "grainUnit": "days", "value": use30 }] } } });
            for (k, v) in scope.as_object().unwrap() {
                r["properties"][k] = v.clone();
            }
            r
        };
        let mut s = snap(&[("disks", json!([disk]))]);
        s.costs = Some(Costs {
            currency: "BRL".into(),
            last_month: BTreeMap::from([("rg-cresce".into(), 1000.0), ("rg-estavel".into(), 1000.0), ("rg-pequeno".into(), 10.0), ("(sem grupo)".into(), 5000.0)]),
            // Dia 16 de 31: 800 → projeção 1.550 (+55%); 500 → 968 (estável); 30 → 58 (pequeno demais).
            // "(sem grupo)": compra de 5.000 no dia 1, igual ao mês passado. Projetada pelos
            // dias daria 9.687 (+94%); como compra, fica 5.000 (caso real que gerou o ajuste).
            month_to_date: BTreeMap::from([("rg-cresce".into(), 800.0), ("rg-estavel".into(), 500.0), ("rg-pequeno".into(), 30.0), ("(sem grupo)".into(), 5000.0)]),
            one_off: BTreeMap::from([("(sem grupo)".into(), 5000.0)]),
            idle: HashMap::from([(id("RG-X", "Microsoft.Compute/disks", "orfao").to_ascii_lowercase(), 87.4)]),
            reservations: vec![
                reserva("vm-sobrando", json!({ "appliedScopeType": "Shared" }), 41.0, "2027-06-01T00:00:00Z", true),
                reserva("vm-vencendo", json!({ "appliedScopeType": "Shared" }), 95.0, "2026-10-20T00:00:00Z", false),
                reserva("vm-ok", json!({ "appliedScopeType": "Shared" }), 97.0, "2026-10-25T00:00:00Z", true),
            ],
        });
        let r = build_report("Assinatura", &["discos".into(), "custos".into()], &s, Options { now: NOW }, vec![], BTreeMap::new());
        let got: Vec<(Severity, &str, &str)> = r.achados.iter().map(|x| (x.severidade, x.regra.as_str(), x.recurso.as_str())).collect();
        assert_eq!(
            got,
            [
                (Severity::P1, "custos.reserva-vencendo", "Reservation vm-vencendo"),
                (Severity::P2, "custos.reserva-subutilizada", "Reservation vm-sobrando"),
                (Severity::P2, "custos.aumento", "ResourceGroup rg-cresce"),
                (Severity::P2, "discos.nao-anexado", "Disk RG-X/orfao"),
            ]
        );
        let get = |regra: &str| r.achados.iter().find(|x| x.regra == regra).unwrap();
        assert_eq!(get("custos.aumento").evidencia, "mês passado BRL 1.000,00; este mês até o dia 16: BRL 800,00, projeção BRL 1.550,00 (+55%)");
        assert!(get("discos.nao-anexado").evidencia.ends_with("; custou BRL 87,40 nos últimos 30 dias"), "{}", get("discos.nao-anexado").evidencia);
        assert_eq!(get("custos.reserva-subutilizada").evidencia, "uso de 41% nos últimos 30 dias (VirtualMachines)");
        let resumo = r.observacoes.iter().find(|o| o.starts_with("custos:")).unwrap();
        assert!(resumo.contains("mês passado BRL 7.010,00") && resumo.contains("maiores grupos: (sem grupo) BRL 5.000,00, rg-cresce BRL 800,00"), "{resumo}");
        // Projeção: 1.330 de consumo em 16 dias → 2.576,88 em 31, mais a compra de 5.000.
        assert!(resumo.contains("projeção BRL 7.576,88") && resumo.ends_with("reservas que valem para a assinatura: 3"), "{resumo}");
        assert!(!r.observacoes.iter().any(|o| o.contains("não verificados")), "com custos pedidos, não diz que não verificou");
    }

    #[test]
    fn papeis_que_so_leem_e_papeis_que_escrevem() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let reader: Role = ("Reader".into(), "/subscriptions/x".into(), v(&["*/read"]), vec![]);
        let monitoring: Role = ("Monitoring Reader".into(), "/subscriptions/x".into(), v(&["*/read", "Microsoft.Support/*/Read"]), vec![]);
        let contributor: Role = ("Contributor".into(), "/subscriptions/x".into(), v(&["*"]), vec![]);
        let kv: Role = ("Key Vault Secrets User".into(), "/subscriptions/x/resourceGroups/rg".into(), vec![], v(&["Microsoft.KeyVault/vaults/secrets/getSecret/action"]));
        let storage_keys: Role = ("Custom".into(), "/subscriptions/x".into(), v(&["Microsoft.Storage/storageAccounts/listKeys/action"]), vec![]);
        assert!(beyond_read(&reader.2, &reader.3).is_empty());
        assert!(assess_roles(&[reader.clone(), monitoring]).0, "várias leituras: só leitura");
        for bad in [contributor, kv, storage_keys] {
            let (ok, lines) = assess_roles(&[reader.clone(), bad.clone()]);
            assert!(!ok, "{} deveria reprovar", bad.0);
            assert!(lines.iter().any(|l| l.contains("NÃO") && l.contains(&bad.0)), "{lines:?}");
        }
        let (ok, lines) = assess_roles(&[]);
        assert!(!ok && lines[0].contains("nenhum papel"), "sem papel não é 'só leitura' confirmado");
        // Definição real do "Key Vault Reader" (az role definition list): o
        // readMetadata é leitura, mas o papel também cria alertas e chamados.
        let kv_reader: Role = (
            "Key Vault Reader".into(),
            "/subscriptions/x".into(),
            v(&["Microsoft.Authorization/*/read", "Microsoft.Insights/alertRules/*", "Microsoft.Resources/subscriptions/resourceGroups/read", "Microsoft.Support/*", "Microsoft.KeyVault/vaults/*/read"]),
            v(&["Microsoft.KeyVault/vaults/*/read", "Microsoft.KeyVault/vaults/secrets/readMetadata/action"]),
        );
        assert_eq!(beyond_read(&kv_reader.2, &kv_reader.3), ["Microsoft.Insights/alertRules/*", "Microsoft.Support/*"]);
    }

    #[test]
    fn id_da_identidade_vem_do_token_sem_mostrar_o_token() {
        let payload = "eyJvaWQiOiIxMTExMTExMS0yMjIyLTMzMzMtNDQ0NC01NTU1NTU1NTU1NTUiLCJ1cG4iOiJsZWl0b3JAZW1wcmVzYS5jb20iLCJuYW1lIjoiQcOnw6NvIn0";
        let c = jwt_claims(&format!("cabecalho.{payload}.assinatura\n")).unwrap();
        assert_eq!(c["oid"], "11111111-2222-3333-4444-555555555555");
        assert_eq!(c["upn"], "leitor@empresa.com");
        assert_eq!(c["name"], "Ação", "UTF-8 do token");
        assert!(jwt_claims("sem-pontos").is_none());
        assert!(jwt_claims("a.!!!.c").is_none());
    }

    #[test]
    fn login_so_leitura_entra_no_ambiente_do_az() {
        let user = Az { program: "az".into(), config_dir: None };
        assert!(user.env().is_empty());
        assert!(user.login_note().contains("o seu `az login`"));
        let reader = Az { program: "az".into(), config_dir: Some(PathBuf::from("/dados/azure-leitura")) };
        assert_eq!(reader.env(), [("AZURE_CONFIG_DIR".to_string(), PathBuf::from("/dados/azure-leitura").display().to_string())]);
        assert!(reader.login_note().contains("identidade só leitura"));
    }

    #[test]
    fn compra_e_ajuste_nao_entram_no_ritmo_diario() {
        let cols: Vec<String> = ["Cost", "ResourceGroupName", "ChargeType", "Currency"].iter().map(|c| c.to_string()).collect();
        let rows = vec![
            json!([5193.5, "", "Purchase", "BRL"]),
            json!([4272.5, "rg-prod", "Usage", "BRL"]),
            json!([100.0, "rg-prod", "purchase", "BRL"]),
            json!([-20.0, "rg-prod", "Refund", "BRL"]),
        ];
        let one = one_off_by_group(&cols, &rows);
        assert_eq!(one.get("(sem grupo)"), Some(&5193.5));
        assert_eq!(one.get("rg-prod"), Some(&80.0), "compra e reembolso, sem o consumo; ChargeType sem diferenciar maiúsculas");
        assert_eq!(projection(5193.5, 5193.5, 18, 31), 5193.5, "só compra: não cresce com os dias");
        assert_eq!(projection(310.0, 0.0, 10, 31), 961.0);
        assert_eq!(projection(310.0, 10.0, 10, 31), 940.0);
        assert!(one_off_by_group(&cols[..2], &rows).is_empty(), "sem coluna ChargeType: nada é tratado como compra");
    }

    #[test]
    fn reserva_vale_para_a_assinatura_pelo_escopo() {
        let sub = "f01fd13a-0000-0000-0000-000000000000";
        let r = |p: Value| json!({ "properties": p });
        assert!(applies_to(&r(json!({ "appliedScopeType": "Shared" })), sub));
        assert!(applies_to(&r(json!({ "appliedScopeType": "Single", "appliedScopes": [format!("/subscriptions/{}", sub.to_uppercase())] })), sub));
        assert!(applies_to(&r(json!({ "appliedScopeType": "Single", "appliedScopes": [format!("/subscriptions/{sub}/resourceGroups/rg")] })), sub));
        assert!(!applies_to(&r(json!({ "appliedScopeType": "Single", "appliedScopes": ["/subscriptions/outra"] })), sub));
    }
}
