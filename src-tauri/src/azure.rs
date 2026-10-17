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
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::k8s::{finding, Alvo, Finding, Report, Severity};
use crate::kube;

pub const CHECKS: &[&str] = &["discos", "ips", "nsg", "postgres", "storage"];

/// Tempo máximo de uma chamada ao `az` (ele mesmo demora ~2 s para subir).
const TIMEOUT: Duration = Duration::from_secs(90);
/// Páginas seguidas por `nextLink` em cada lista.
const MAX_PAGES: usize = 20;

/// Lista do Resource Manager lida por cada verificação: (chave, caminho
/// depois de `/subscriptions/<id>`, versão da API).
fn source_for(check: &str) -> (&'static str, &'static str, &'static str) {
    match check {
        "discos" => ("disks", "/providers/Microsoft.Compute/disks", "2023-10-02"),
        "ips" => ("publicips", "/providers/Microsoft.Network/publicIPAddresses", "2023-09-01"),
        "nsg" => ("nsgs", "/providers/Microsoft.Network/networkSecurityGroups", "2023-09-01"),
        "postgres" => ("postgres", "/providers/Microsoft.DBforPostgreSQL/flexibleServers", POSTGRES_API),
        "storage" => ("storage", "/providers/Microsoft.Storage/storageAccounts", "2023-01-01"),
        other => unreachable!("verificação do Azure desconhecida: {other}"),
    }
}

const POSTGRES_API: &str = "2022-12-01";

/// O que foi lido: a lista de cada fonte e as regras de firewall de cada
/// Postgres com acesso público (id do servidor → regras).
#[derive(Debug, Default)]
pub struct Snapshot {
    pub items: HashMap<String, Vec<Value>>,
    pub firewall: HashMap<String, Vec<Value>>,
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

pub fn az() -> Result<PathBuf, String> {
    let path = std::env::var("PATH").ok();
    colmeia_core::resolve_program("az", path.as_deref(), crate::app::home().as_deref())
        .map_err(|_| "az (Azure CLI) não encontrado no PATH; instale o Azure CLI e rode az login".to_string())
}

/// Assinatura a auditar: a pedida (id ou nome, conferida contra as que o
/// login enxerga) ou a padrão do `az`. Devolve (id, nome).
/// Erro de login vencido ou ausente (o acesso condicional da cliente derruba o
/// token a cada 2 h: `AADSTS70043`).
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

pub fn subscription(program: &Path, wanted: Option<&str>) -> Result<(String, String), String> {
    let out = kube::run(program, &["account", "list", "-o", "json", "--only-show-errors"], TIMEOUT).map_err(login_hint)?;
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
fn get_all(program: &Path, first: &str) -> Result<Vec<Value>, String> {
    let mut url = first.to_string();
    let mut out = Vec::new();
    for _ in 0..MAX_PAGES {
        // No Windows o az escreve o stdout na página de código do sistema
        // (cp1252), e o `az.cmd` roda o Python com `-I`, que ignora
        // PYTHONUTF8/PYTHONIOENCODING: uma tag "PRODUÇÃO" vira JSON inválido.
        // `--output-file` grava os bytes da resposta do ARM, em UTF-8.
        let file = crate::avisos::TempBody::new("az-rest", b"")?;
        let target = file.0.to_string_lossy().into_owned();
        kube::run(program, &["rest", "--method", "get", "--url", &url, "--output-file", &target, "--only-show-errors"], TIMEOUT)?;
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
pub fn collect(program: &Path, sub: &str, checks: &[String]) -> (Snapshot, Vec<String>, BTreeMap<String, String>) {
    let mut snap = Snapshot::default();
    let mut errors = Vec::new();
    let mut partial = BTreeMap::new();
    let handles: Vec<_> = checks
        .iter()
        .map(|c| {
            let (key, path, api) = source_for(c);
            let url = format!("/subscriptions/{sub}{path}?api-version={api}");
            let program = program.to_path_buf();
            thread::spawn(move || (key, get_all(&program, &url)))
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
        match get_all(program, &url) {
            Ok(rules) => {
                snap.firewall.insert(server["id"].as_str().unwrap_or_default().to_string(), rules);
            }
            Err(e) => {
                partial.insert("postgres".into(), format!("regras de firewall de {name} não lidas: {e}"));
            }
        }
    }
    (snap, errors, partial)
}

pub fn audit(wanted: Option<&str>, checks: &[String], opts: Options) -> Result<Report, String> {
    let program = az()?;
    let (id, name) = subscription(&program, wanted)?;
    let (snap, erros, partial) = collect(&program, &id, checks);
    // `az account list` responde do cache mesmo com o token vencido; aí
    // toda leitura falha igual. Um erro só, que diz o que fazer.
    if !erros.is_empty() && erros.len() == checks.len() && erros.iter().all(|e| login_expired(e)) {
        return Err(login_hint(erros[0].clone()));
    }
    Ok(build_report(&name, checks, &snap, opts, erros, partial))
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
            _ => {}
        }
    }
    achados.sort_by(|a, b| (a.severidade, &a.verificacao, &a.recurso).cmp(&(b.severidade, &b.verificacao, &b.recurso)));
    let mut resumo = BTreeMap::from([("P0".to_string(), 0), ("P1".to_string(), 0), ("P2".to_string(), 0)]);
    for f in &achados {
        *resumo.entry(format!("{:?}", f.severidade)).or_default() += 1;
    }
    let mut observacoes = vec![
        "custos (Cost Management) e reservas não verificados: só a configuração dos recursos".to_string(),
        "o \"P0\" aqui fica para recurso fora do ar; exposição à Internet sai como P1".to_string(),
    ];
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
    for d in snap.list("disks") {
        let p = &d["properties"];
        if !d["managedBy"].is_null() || s(p, &["diskState"]) != "Unattached" {
            continue;
        }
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
    for ip in snap.list("publicips") {
        let p = &ip["properties"];
        if !p["ipConfiguration"].is_null() || !p["natGateway"].is_null() {
            continue;
        }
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
        let r = build_report("Cliente", &["discos".into(), "postgres".into()], &s, Options { now: NOW }, vec![], partial);
        assert_eq!((r.alvo, r.contexto.as_str(), r.ambiente.as_str()), (Alvo::Azure, "Cliente", "Azure"));
        assert_eq!(r.parciais, ["postgres"]);
        assert!(r.observacoes.iter().any(|o| o.contains("custos")));
        assert_eq!(crate::report::report_name(r.alvo, &r.contexto), "azure-cliente");
        let md = crate::report::markdown(&r);
        assert!(md.starts_with("# Auditoria Azure: Cliente (Azure)"), "{md}");
        assert!(crate::report::html(&r).contains("nenhum recurso do Azure foi alterado"));
        assert!(parse_checks(&json!(["discos", "nsg"])).is_ok());
        assert!(parse_checks(&json!(["chaves"])).unwrap_err().contains("não existe"));
        for c in CHECKS {
            let (_, path, api) = source_for(c);
            assert!(path.starts_with("/providers/Microsoft.") && api.len() == 10, "{c}");
        }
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
}
