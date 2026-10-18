//! Auditoria de Kubernetes, somente leitura, rodada pelo próprio
//! `colmeia mcp` (funciona com o app fechado).
//!
//! Regras:
//! - Só `kubectl get ... -o json` e `kubectl top`, numa lista fixa de
//!   recursos montada aqui; nada vindo de fora vira argumento além do nome
//!   do contexto, que é conferido contra o kubeconfig.
//! - Secrets nunca são consultados (nem a lista): certificados só via
//!   cert-manager.
//! - Cada chamada tem tempo e tamanho limitados (`kube::run`).
//! - As verificações são funções puras sobre o JSON: testáveis sem cluster.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::thread;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kube;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Severity {
    /// Fora do ar ou prestes a sair.
    P0,
    /// Risco real de incidente.
    P1,
    /// Boa prática / custo.
    P2,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub severidade: Severity,
    pub verificacao: String,
    /// Identidade estável do problema (`pods.oomkilled`,
    /// `disponibilidade.replicas`): mudar o texto do título não pode fazer
    /// o mesmo achado sair como "resolvido + novo" na rodada seguinte.
    /// Vazio nos relatórios gravados antes de existir.
    #[serde(default)]
    pub regra: String,
    pub titulo: String,
    /// `Kind ns/nome` (ou `Node nome`).
    pub recurso: String,
    pub evidencia: String,
    pub recomendacao: String,
    /// Quem gerencia o recurso (ex.: "Argo CD app X: repo, caminho"): a
    /// correção vai para o Git, não para o cluster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origem: Option<String>,
}

impl Finding {
    /// Identidade entre rodadas: mesma regra, mesmo recurso.
    pub fn key(&self) -> String {
        if self.regra.is_empty() {
            self.legacy_key()
        } else {
            format!("{}|{}", self.regra, self.recurso)
        }
    }

    /// Identidade de antes da `regra` (verificação, título, recurso): usada
    /// para comparar com uma rodada gravada sem ela.
    pub fn legacy_key(&self) -> String {
        format!("{}|{}|{}", self.verificacao, self.titulo, self.recurso)
    }
}

pub const CHECKS: &[&str] = &[
    "pods", "recursos", "seguranca", "rede", "trafego", "monitoracao", "disponibilidade", "certificados", "eventos", "armazenamento", "escala", "jobs",
    "rbac", "gitops",
];

/// IngressRoute do Traefik: `traefik.io` (v3) e `traefik.containo.us` (v2).
const TRAEFIK_ROUTES: [&str; 2] = ["ingressroutes.traefik.io", "ingressroutes.traefik.containo.us"];
const SERVICE_MONITORS: &str = "servicemonitors.monitoring.coreos.com";
const POD_MONITORS: &str = "podmonitors.monitoring.coreos.com";
const SCALED_OBJECTS: &str = "scaledobjects.keda.sh";

/// Recursos lidos por verificação. Nunca `secrets`.
fn resources_for(check: &str) -> &'static [&'static str] {
    match check {
        // jobs: o dono de um pod de Job é o CronJob (`pod_owner_label`).
        "pods" => &["pods", "nodes", "jobs"],
        "recursos" => &["deployments", "statefulsets", "daemonsets", "pods", "nodes", "top"],
        "seguranca" => &["deployments", "statefulsets", "daemonsets", "pods", "cronjobs"],
        "rede" => &["services", "endpointslices", "ingresses", "networkpolicies", "namespaces", "pods"],
        "trafego" => &["ingressroutes.traefik.io", "ingressroutes.traefik.containo.us", "services", "endpointslices", "pods"],
        "monitoracao" => &["servicemonitors.monitoring.coreos.com", "podmonitors.monitoring.coreos.com", "services", "pods"],
        "disponibilidade" => &["deployments", "statefulsets", "daemonsets", "pods", "poddisruptionbudgets", "nodes"],
        "certificados" => &["certificates.cert-manager.io"],
        "eventos" => &["events", "pods", "jobs"],
        "armazenamento" => &["persistentvolumeclaims", "persistentvolumes"],
        "escala" => &["horizontalpodautoscalers", "scaledobjects.keda.sh", "deployments", "statefulsets"],
        "jobs" => &["jobs", "cronjobs"],
        "rbac" => &["roles", "clusterroles", "rolebindings", "clusterrolebindings"],
        "gitops" => &[
            ARGO_APPS,
            "kustomizations.kustomize.toolkit.fluxcd.io",
            "helmreleases.helm.toolkit.fluxcd.io",
            "gitrepositories.source.toolkit.fluxcd.io",
            "helmrepositories.source.toolkit.fluxcd.io",
        ],
        _ => &[],
    }
}

/// Recursos que o papel `view` do Kubernetes não lê (RBAC e PVs) ou que
/// vêm de CRDs que nem todo cluster tem. Se faltar permissão, só as
/// verificações que dependem deles ficam parciais; a rodada continua
/// válida. A permissão está em `docs/k8s/colmeia-leitura.yaml`.
const OPTIONAL: &[&str] = &[
    "ingressroutes.traefik.io",
    "ingressroutes.traefik.containo.us",
    SERVICE_MONITORS,
    POD_MONITORS,
    SCALED_OBJECTS,
    "certificates.cert-manager.io",
    "roles",
    "clusterroles",
    "rolebindings",
    "clusterrolebindings",
    "persistentvolumes",
    ARGO_APPS,
    "kustomizations.kustomize.toolkit.fluxcd.io",
    "helmreleases.helm.toolkit.fluxcd.io",
    "gitrepositories.source.toolkit.fluxcd.io",
    "helmrepositories.source.toolkit.fluxcd.io",
];

/// O que foi lido do cluster: `items` de cada `get -A -o json`, e o `top`.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub items: HashMap<String, Vec<Value>>,
    /// (namespace, pod) → (CPU em milicores, memória em bytes).
    pub usage: Option<HashMap<(String, String), (f64, f64)>>,
    /// Recursos opcionais que existem mas não puderam ser lidos (motivo).
    pub unread: BTreeMap<String, String>,
    /// CRDs opcionais que o cluster não tem.
    pub absent: BTreeSet<String>,
}

impl Snapshot {
    fn list(&self, r: &str) -> &[Value] {
        self.items.get(r).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

/// O que foi auditado: muda o título, o nome do arquivo e o rodapé do
/// relatório. Relatórios gravados antes do Azure não têm o campo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Alvo {
    #[default]
    Kubernetes,
    Azure,
}

impl Alvo {
    /// Início do nome do arquivo do relatório.
    pub fn prefix(self) -> &'static str {
        match self {
            Alvo::Kubernetes => "k8s",
            Alvo::Azure => "azure",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Alvo::Kubernetes => "Kubernetes",
            Alvo::Azure => "Azure",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    #[serde(default)]
    pub alvo: Alvo,
    /// Contexto do kubeconfig, ou a assinatura do Azure.
    pub contexto: String,
    pub ambiente: String,
    pub gerado_em: String,
    pub verificacoes: Vec<String>,
    pub resumo: BTreeMap<String, usize>,
    pub achados: Vec<Finding>,
    /// Limites do que foi verificado (ex.: sem metrics-server, sem cert-manager).
    pub observacoes: Vec<String>,
    /// Leituras que falharam (ex.: Forbidden).
    pub erros: Vec<String>,
    /// Verificações que não puderam ler tudo (recurso opcional sem
    /// permissão): ficam fora da comparação entre rodadas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parciais: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparacao: Option<crate::report::RoundDiff>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Inclui kube-system e afins nas verificações de boas práticas.
    pub include_system: bool,
    /// Agora (Unix), para idade de pods e validade de certificados.
    pub now: u64,
}

pub fn is_system_ns(ns: &str) -> bool {
    ns.starts_with("kube-") || ns.starts_with("cattle-") || matches!(ns, "calico-system" | "tigera-operator" | "gatekeeper-system")
}

// --- Coleta ----------------------------------------------------------------

/// Lê do cluster o necessário para as verificações pedidas, em paralelo.
pub fn collect(program: &Path, context: &str, checks: &[String]) -> (Snapshot, Vec<String>, Vec<String>) {
    let mut wanted: BTreeSet<&str> = checks.iter().flat_map(|c| resources_for(c).iter().copied()).collect();
    // Origem GitOps dos achados (Argo CD). Se não existir ou não houver
    // permissão, a auditoria segue sem ela.
    wanted.insert(ARGO_APPS);
    let mut snap = Snapshot::default();
    let mut errors = Vec::new();
    let mut notes = Vec::new();
    let handles: Vec<_> = wanted
        .into_iter()
        .map(|r| {
            let program = program.to_path_buf();
            let context = context.to_string();
            let r = r.to_string();
            thread::spawn(move || {
                let out = if r == "top" {
                    kube::run(&program, &["--context", &context, "top", "pods", "-A", "--no-headers"], kube::TIMEOUT)
                } else {
                    kube::run(&program, &["--context", &context, "get", &r, "-A", "-o", "json", "--request-timeout=40s"], kube::TIMEOUT)
                };
                (r, out)
            })
        })
        .collect();
    for h in handles {
        let Ok((r, out)) = h.join() else { continue };
        match (r.as_str(), out) {
            ("top", Ok(bytes)) => snap.usage = Some(parse_top(&String::from_utf8_lossy(&bytes))),
            ("top", Err(e)) => notes.push(format!("uso real (kubectl top) indisponível, comparação requests × uso não feita: {e}")),
            (_, Ok(bytes)) => match serde_json::from_slice::<Value>(&bytes) {
                Ok(v) => {
                    snap.items.insert(r, v["items"].as_array().cloned().unwrap_or_default());
                }
                Err(e) => errors.push(format!("{r}: resposta inválida do kubectl: {e}")),
            },
            // Lido sempre (origem dos achados); só deixa `gitops` parcial se
            // ela foi pedida (`partial_checks`).
            (ARGO_APPS, Err(e)) => {
                if is_absent(&e) {
                    snap.absent.insert(r);
                } else {
                    // Com `gitops` pedida, a nota de verificação parcial já explica.
                    if !checks.iter().any(|c| c == "gitops") {
                        notes.push(format!("Applications do Argo CD não lidas ({e}): a origem GitOps dos achados não é indicada"));
                    }
                    snap.unread.insert(r, e);
                }
            }
            (r, Err(e)) if OPTIONAL.contains(&r) => {
                if is_absent(&e) {
                    snap.absent.insert(r.to_string());
                } else {
                    snap.unread.insert(r.to_string(), e);
                }
            }
            (_, Err(e)) => errors.push(e),
        }
    }
    (snap, errors, notes)
}

/// O kubectl diz isto quando o CRD não está instalado no cluster.
fn is_absent(err: &str) -> bool {
    err.contains("the server doesn't have a resource type")
}

/// Ferramenta que cada verificação opcional pressupõe, para a nota "não se
/// aplica" quando o cluster não a tem.
fn absent_notes(checks: &[String], snap: &Snapshot) -> Vec<String> {
    let all_absent = |rs: &[&str]| rs.iter().all(|r| snap.absent.contains(*r));
    let mut out = Vec::new();
    for c in checks {
        let note = match c.as_str() {
            "certificados" if all_absent(&["certificates.cert-manager.io"]) => {
                "cert-manager não encontrado: validade de certificados não verificada (o conteúdo de Secrets nunca é lido pelo Colmeia)"
            }
            "trafego" if all_absent(&TRAEFIK_ROUTES) => "Traefik (IngressRoute) não encontrado: a verificação trafego não se aplica",
            "monitoracao" if all_absent(&[SERVICE_MONITORS, POD_MONITORS]) => {
                "Prometheus Operator (ServiceMonitor/PodMonitor) não encontrado: a verificação monitoracao não se aplica"
            }
            "escala" if all_absent(&[SCALED_OBJECTS]) => "KEDA não encontrado: só os HPAs foram verificados",
            "gitops" if all_absent(resources_for("gitops")) => "Argo CD e Flux não encontrados: a verificação gitops não se aplica",
            _ => continue,
        };
        out.push(note.to_string());
    }
    out
}

/// Verificações pedidas que dependem de um recurso opcional não lido.
fn partial_checks(checks: &[String], snap: &Snapshot) -> Vec<String> {
    checks.iter().filter(|c| resources_for(c).iter().any(|r| snap.unread.contains_key(*r))).cloned().collect()
}

/// Roda a auditoria completa num contexto.
pub fn audit(context: &str, env: &str, checks: &[String], opts: Options) -> Result<Report, String> {
    let program = kube::kubectl()?;
    kube::require_context(&program, context)?;
    let (snap, erros, observacoes) = collect(&program, context, checks);
    Ok(build_report(context, env, checks, &snap, opts, erros, observacoes))
}

pub fn build_report(context: &str, env: &str, checks: &[String], snap: &Snapshot, opts: Options, erros: Vec<String>, mut observacoes: Vec<String>) -> Report {
    let mut achados = Vec::new();
    for c in checks {
        match c.as_str() {
            "pods" => achados.extend(check_pods(snap, opts)),
            "recursos" => {
                achados.extend(check_resources(snap, opts));
                achados.extend(check_node_slack(snap));
            }
            "seguranca" => achados.extend(check_security(snap, opts)),
            "rede" => achados.extend(check_network(snap, opts)),
            "disponibilidade" => achados.extend(check_availability(snap, opts)),
            "certificados" => achados.extend(check_certificates(snap, opts)),
            "eventos" => achados.extend(check_events(snap, opts)),
            "armazenamento" => achados.extend(check_storage(snap, opts)),
            "escala" => achados.extend(check_scaling(snap, opts)),
            "jobs" => achados.extend(check_jobs(snap, opts)),
            "trafego" => achados.extend(check_traffic(snap, opts)),
            "monitoracao" => achados.extend(check_monitoring(snap, opts)),
            "rbac" => achados.extend(check_rbac(snap, opts)),
            "gitops" => achados.extend(check_gitops(snap, opts)),
            _ => {}
        }
    }
    annotate_gitops(&mut achados, snap);
    achados.sort_by(|a, b| (a.severidade, &a.verificacao, &a.recurso).cmp(&(b.severidade, &b.verificacao, &b.recurso)));
    if !opts.include_system {
        observacoes.push("namespaces de sistema (kube-*, cattle-*) ficam fora das verificações de boas práticas; problemas de pods e nós entram sempre".into());
    }
    observacoes.extend(absent_notes(checks, snap));
    let parciais = partial_checks(checks, snap);
    for (r, e) in &snap.unread {
        let afetadas: Vec<&str> = parciais.iter().filter(|c| resources_for(c).contains(&r.as_str())).map(String::as_str).collect();
        if !afetadas.is_empty() {
            observacoes.push(format!(
                "{r} não lido ({e}): a verificação {} ficou parcial e fora da comparação entre rodadas; a permissão de leitura está em docs/k8s/colmeia-leitura.yaml",
                afetadas.join(", ")
            ));
        }
    }
    let mut resumo = BTreeMap::from([("P0".to_string(), 0), ("P1".to_string(), 0), ("P2".to_string(), 0)]);
    for f in &achados {
        *resumo.entry(format!("{:?}", f.severidade)).or_default() += 1;
    }
    Report {
        alvo: Alvo::Kubernetes,
        contexto: context.to_string(),
        ambiente: env.to_string(),
        gerado_em: crate::auditlog::iso(opts.now),
        verificacoes: checks.to_vec(),
        resumo,
        achados,
        observacoes,
        erros,
        parciais,
        comparacao: None,
    }
}

// --- Utilidades ------------------------------------------------------------

fn s<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    let mut cur = v;
    for p in path {
        cur = &cur[*p];
    }
    cur.as_str().unwrap_or_default()
}

fn ns_name(v: &Value) -> (String, String) {
    (s(v, &["metadata", "namespace"]).to_string(), s(v, &["metadata", "name"]).to_string())
}

fn res(kind: &str, v: &Value) -> String {
    let (ns, name) = ns_name(v);
    if ns.is_empty() {
        format!("{kind} {name}")
    } else {
        format!("{kind} {ns}/{name}")
    }
}

/// `regra` é `<verificação>.<problema>`; a verificação sai do prefixo.
pub(crate) fn finding(sev: Severity, regra: &str, titulo: &str, recurso: String, evidencia: String, recomendacao: &str) -> Finding {
    let check = regra.split('.').next().unwrap_or(regra);
    Finding {
        severidade: sev,
        verificacao: check.into(),
        regra: regra.into(),
        titulo: titulo.into(),
        recurso,
        evidencia,
        recomendacao: recomendacao.into(),
        origem: None,
    }
}

/// CPU em milicores ("250m", "0.5", "2", "1500000n").
pub fn cpu_milli(q: &str) -> Option<f64> {
    let q = q.trim();
    if let Some(n) = q.strip_suffix('n') {
        return n.parse::<f64>().ok().map(|v| v / 1e6);
    }
    if let Some(u) = q.strip_suffix('u') {
        return u.parse::<f64>().ok().map(|v| v / 1e3);
    }
    if let Some(m) = q.strip_suffix('m') {
        return m.parse::<f64>().ok();
    }
    q.parse::<f64>().ok().map(|v| v * 1000.0)
}

/// Memória em bytes ("128Mi", "1G", "512k", "1e9", "1048576").
pub fn mem_bytes(q: &str) -> Option<f64> {
    let q = q.trim();
    const BIN: &[(&str, f64)] = &[("Ki", 1024.0), ("Mi", 1048576.0), ("Gi", 1073741824.0), ("Ti", 1099511627776.0), ("Pi", 1125899906842624.0)];
    const DEC: &[(&str, f64)] = &[("k", 1e3), ("K", 1e3), ("M", 1e6), ("G", 1e9), ("T", 1e12), ("P", 1e15)];
    for (suf, mul) in BIN.iter().chain(DEC) {
        if let Some(n) = q.strip_suffix(suf) {
            return n.parse::<f64>().ok().map(|v| v * mul);
        }
    }
    if let Some(m) = q.strip_suffix('m') {
        return m.parse::<f64>().ok().map(|v| v / 1000.0);
    }
    q.parse::<f64>().ok()
}

fn mib(b: f64) -> String {
    format!("{:.0}Mi", b / 1048576.0)
}

fn parse_top(text: &str) -> HashMap<(String, String), (f64, f64)> {
    text.lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            match c.as_slice() {
                [ns, pod, cpu, mem, ..] => Some(((ns.to_string(), pod.to_string()), (cpu_milli(cpu)?, mem_bytes(mem)?))),
                _ => None,
            }
        })
        .collect()
}

/// Workload dono do pod: ReplicaSet `web-5d9f8` → Deployment `web`.
fn owner(pod: &Value) -> (String, String) {
    let (ns, name) = ns_name(pod);
    let o = &pod["metadata"]["ownerReferences"][0];
    let (kind, oname) = (o["kind"].as_str().unwrap_or("Pod"), o["name"].as_str().unwrap_or(&name));
    match kind {
        "ReplicaSet" => match oname.rsplit_once('-') {
            Some((base, _)) => ("Deployment".into(), format!("{ns}/{base}")),
            None => ("ReplicaSet".into(), format!("{ns}/{oname}")),
        },
        k => (k.to_string(), format!("{ns}/{oname}")),
    }
}

/// Deployments, StatefulSets e DaemonSets, com o template do pod.
struct Workload<'a> {
    kind: &'static str,
    obj: &'a Value,
    ns: String,
    name: String,
}

impl<'a> Workload<'a> {
    fn id(&self) -> String {
        format!("{} {}/{}", self.kind, self.ns, self.name)
    }
    fn spec(&self) -> &'a Value {
        &self.obj["spec"]["template"]["spec"]
    }
    fn labels(&self) -> &'a Value {
        &self.obj["spec"]["template"]["metadata"]["labels"]
    }
    fn replicas(&self) -> Option<i64> {
        match self.kind {
            "DaemonSet" => None,
            _ => Some(self.obj["spec"]["replicas"].as_i64().unwrap_or(1)),
        }
    }
}

fn workloads(snap: &Snapshot) -> Vec<Workload<'_>> {
    let mut out = Vec::new();
    for (r, kind) in [("deployments", "Deployment"), ("statefulsets", "StatefulSet"), ("daemonsets", "DaemonSet")] {
        for obj in snap.list(r) {
            let (ns, name) = ns_name(obj);
            out.push(Workload { kind, obj, ns, name });
        }
    }
    out
}

/// Pods sem dono (criados à mão): também têm spec própria a verificar.
fn bare_pods(snap: &Snapshot) -> impl Iterator<Item = &Value> {
    snap.list("pods").iter().filter(|p| p["metadata"]["ownerReferences"].as_array().is_none_or(|o| o.is_empty()))
}

fn containers(spec: &Value) -> impl Iterator<Item = &Value> {
    spec["containers"].as_array().into_iter().flatten().chain(spec["initContainers"].as_array().into_iter().flatten())
}

// --- Verificações ------------------------------------------------------------

const ARGO_APPS: &str = "applications.argoproj.io";

/// Service sem endpoint pronto. Separa duas situações bem diferentes:
/// o seletor não casa com nenhum pod (Service órfão ou rótulo trocado — no
/// HML, o operador do OpenSearch passou de `opster.io/*` para
/// `opensearch.org/*` e os Services antigos ficaram vazios) e pods que
/// existem mas não estão prontos (o serviço está fora).
fn service_without_endpoints(snap: &Snapshot, svc: &Value, ns: &str) -> Finding {
    let selector: Vec<(&String, &str)> = svc["spec"]["selector"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k, v.as_str().unwrap_or_default()))
        .collect();
    let pods: Vec<&Value> = snap.list("pods").iter().filter(|p| s(p, &["metadata", "namespace"]) == ns).collect();
    let matching = pods
        .iter()
        .filter(|p| selector.iter().all(|(k, v)| p["metadata"]["labels"][k.as_str()].as_str() == Some(*v)))
        .count();
    let sel_text = selector.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ");
    if matching > 0 {
        return finding(
            Severity::P1,
            "rede.service-pods-nao-prontos",
            "Service com pods não prontos",
            res("Service", svc),
            format!("{matching} pod(s) casam com o seletor ({sel_text}), nenhum pronto"),
            "o serviço está fora: ver readiness probe e eventos dos pods",
        );
    }
    // Rótulo com o mesmo nome e valor, outro prefixo: `opster.io/x=v` × `opensearch.org/x=v`.
    let renamed: Vec<String> = selector
        .iter()
        .filter_map(|(k, v)| {
            let short = k.rsplit('/').next().unwrap_or(k);
            pods.iter().find_map(|p| {
                p["metadata"]["labels"].as_object()?.iter().find_map(|(pk, pv)| {
                    (pk != *k && pk.rsplit('/').next() == Some(short) && pv.as_str() == Some(*v)).then(|| format!("{pk}={v} (o seletor usa {k})"))
                })
            })
        })
        .collect();
    let (evidencia, recomendacao) = if renamed.is_empty() {
        (
            format!("nenhum pod do namespace casa com o seletor ({sel_text})"),
            "Service órfão: se nada o usa, apagar; se é usado, corrigir o seletor para os rótulos atuais dos pods",
        )
    } else {
        (
            format!("nenhum pod casa com o seletor ({sel_text}); há pod com rótulo de mesmo nome e outro prefixo: {}", renamed.join("; ")),
            "o rótulo dos pods mudou de prefixo (ex.: atualização do operador): corrigir o seletor do Service; quem conecta por este nome está sem resposta",
        )
    };
    finding(Severity::P1, "rede.service-sem-pods", "Service sem pods (seletor não casa)", res("Service", svc), evidencia, recomendacao)
}

/// Indica, em cada achado cujo recurso é gerenciado pelo Argo CD, o app, o
/// repositório e o caminho: com `selfHeal`, mudar no cluster é desfeito em
/// minutos, e a correção tem de ir para o Git.
fn annotate_gitops(achados: &mut [Finding], snap: &Snapshot) {
    let apps: HashMap<&str, &Value> = snap.list(ARGO_APPS).iter().map(|a| (s(a, &["metadata", "name"]), a)).collect();
    if apps.is_empty() {
        return;
    }
    // "Kind ns/nome" → app, pela anotação de rastreio do Argo CD
    // (`<app>:<grupo>/<Kind>:<ns>/<nome>`) ou pelo rótulo de instância.
    let mut owner: HashMap<String, String> = HashMap::new();
    for (r, items) in &snap.items {
        if r == ARGO_APPS {
            continue;
        }
        for o in items {
            let tracking = s(o, &["metadata", "annotations", "argocd.argoproj.io/tracking-id"]);
            let app = tracking
                .split(':')
                .next()
                .filter(|a| !a.is_empty())
                .or_else(|| Some(s(o, &["metadata", "labels", "app.kubernetes.io/instance"])).filter(|a| apps.contains_key(a)));
            if let (Some(app), Some(kind)) = (app, o["kind"].as_str().or_else(|| kind_of(r))) {
                owner.insert(res(kind, o), app.to_string());
            }
        }
    }
    for f in achados.iter_mut() {
        let Some(app) = owner.get(&f.recurso) else { continue };
        let Some(a) = apps.get(app.as_str()) else {
            // Marca de um app que não existe mais: o app foi apagado sem
            // apagar os recursos (sobra). Nada no Git o recria nem o corrige.
            f.origem = Some(format!("marcado pelo app do Argo CD `{app}`, que não existe mais: provável sobra de um app apagado; nada no Git o gerencia"));
            continue;
        };
        let heal = if a["spec"]["syncPolicy"]["automated"]["selfHeal"] == true { "selfHeal ligado: mudança manual é desfeita" } else { "sem selfHeal" };
        f.origem = Some(format!(
            "Argo CD `{app}`: {} `{}` ({heal})",
            s(a, &["spec", "source", "repoURL"]),
            s(a, &["spec", "source", "path"])
        ));
    }
}

/// Kind dos itens de um `kubectl get <recurso> -o json` (o `kind` vem em
/// cada item; isto cobre listas antigas que não o trazem).
fn kind_of(resource: &str) -> Option<&'static str> {
    Some(match resource {
        "deployments" => "Deployment",
        "statefulsets" => "StatefulSet",
        "daemonsets" => "DaemonSet",
        "services" => "Service",
        "ingresses" => "Ingress",
        "cronjobs" => "CronJob",
        "horizontalpodautoscalers" => "HorizontalPodAutoscaler",
        "persistentvolumeclaims" => "PersistentVolumeClaim",
        "pods" => "Pod",
        _ => return None,
    })
}

/// Nomes de chave que costumam guardar segredo.
const CREDENTIAL_WORDS: &[&str] = &["password", "passwd", "senha", "secret", "token", "apikey", "api_key", "api-key", "jwt", "private_key", "credential"];

/// Onde um pod tem credencial escrita no próprio spec (não referenciada de
/// um Secret). Devolve só nomes e lugares; o valor nunca sai daqui.
fn plaintext_credentials(spec: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for c in containers(spec) {
        let name = c["name"].as_str().unwrap_or("?");
        for e in c["env"].as_array().into_iter().flatten() {
            let var = e["name"].as_str().unwrap_or_default();
            let literal = e["value"].as_str().is_some_and(|v| !v.starts_with("$(") && could_be_secret(v));
            if literal && CREDENTIAL_WORDS.iter().any(|w| var.to_ascii_lowercase().contains(w)) {
                out.push(format!("{name}: env {var}"));
            }
        }
        let script: String = ["command", "args"]
            .iter()
            .flat_map(|k| c[*k].as_array().into_iter().flatten().filter_map(|v| v.as_str()))
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(what) = literal_secret_in_script(&script) {
            out.push(format!("{name}: {what} no command/args"));
        }
    }
    out
}

/// Um valor que pode ser segredo: não vazio e não um liga/desliga ou número
/// (`RABBITMQ_SECURE_PASSWORD=yes` da Bitnami e `*_MIN_TOKENS=4000` não são
/// segredos; falsos positivos vistos no HML).
fn could_be_secret(v: &str) -> bool {
    let t = v.trim().trim_matches(['"', '\'']);
    !t.is_empty()
        && !matches!(t.to_ascii_lowercase().as_str(), "yes" | "no" | "true" | "false" | "on" | "off" | "none" | "null")
        && !t.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// `NOME="valor"` no script com nome de credencial e valor literal
/// (`OPENSEARCH_AUTH="admin:..."`, usado depois em `curl -u "$OPENSEARCH_AUTH"`).
fn secret_assignment(script: &str) -> bool {
    const NAME_WORDS: &[&str] = &["auth", "pass", "pwd", "senha", "token", "secret", "apikey", "api_key", "credential"];
    script.lines().any(|line| {
        let line = line.trim_start().trim_start_matches("export ").trim_start();
        let Some((name, value)) = line.split_once('=') else { return false };
        let is_ident = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let value = value.trim().trim_matches(['"', '\'']);
        is_ident
            && NAME_WORDS.iter().any(|w| name.to_ascii_lowercase().contains(w))
            && !value.starts_with('$')
            && could_be_secret(value)
    })
}

/// Senha escrita no script: `password=abc`, `--password abc`, `-u admin:abc`
/// (curl). Referência a variável (`$PASS`, `${PASS}`, `$(PASS)`) não conta.
fn literal_secret_in_script(script: &str) -> Option<&'static str> {
    if secret_assignment(script) {
        return Some("variável de senha/token com valor");
    }
    let lower = script.to_ascii_lowercase();
    let literal_after = |rest: &str| {
        let v = rest.trim_start_matches(['"', '\'', ' ', '=', ':']);
        !v.is_empty() && !v.starts_with('$') && !v.starts_with('{')
    };
    for w in ["password", "passwd", "senha", "token", "apikey", "api_key"] {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(w) {
            let after = &lower[from + pos + w.len()..];
            from += pos + w.len();
            // Só conta com separador de atribuição logo depois da palavra.
            if after.starts_with(['=', ':']) || after.starts_with(" ") && lower[..from - w.len()].ends_with("--") {
                if literal_after(after) {
                    return Some("senha/token");
                }
            }
        }
    }
    for flag in ["-u ", "--user "] {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(flag) {
            let start = from + pos + flag.len();
            from = start;
            let arg: String = lower[start..].trim_start_matches(['"', '\'']).chars().take_while(|c| !c.is_whitespace() && *c != '"' && *c != '\'').collect();
            if let Some((user, pass)) = arg.split_once(':') {
                if !user.is_empty() && !pass.is_empty() && !pass.starts_with('$') && !user.starts_with('$') {
                    return Some("usuário:senha (curl -u)");
                }
            }
        }
    }
    None
}

/// Recurso estável de um pod para os achados: o workload dono
/// (`Deployment ns/web`; o CronJob, se o dono for um Job dele), ou o
/// próprio pod se não tiver dono. O nome do pod muda a cada rollout ou
/// reinício, e o do Job de um CronJob a cada execução; com eles, a
/// comparação entre rodadas mostraria "resolvido + novo" para o mesmo problema.
fn pod_owner_label(pod: &Value, jobs: &[Value]) -> String {
    match owner(pod) {
        (kind, _) if kind == "Pod" => res("Pod", pod),
        (kind, id) if kind == "Job" => job_label(&id, jobs),
        (kind, id) => format!("{kind} {id}"),
    }
}

/// Junta achados do mesmo problema no mesmo recurso (ex.: 3 réplicas em
/// CrashLoopBackOff viram um achado, com os pods na evidência).
fn merge(findings: Vec<Finding>) -> Vec<Finding> {
    const SHOWN: usize = 5;
    let mut groups: BTreeMap<String, (Finding, Vec<String>)> = BTreeMap::new();
    for f in findings {
        let e = groups.entry(f.key()).or_insert_with(|| (f.clone(), Vec::new()));
        e.1.push(f.evidencia);
    }
    groups
        .into_values()
        .map(|(mut f, ev)| {
            let extra = ev.len().saturating_sub(SHOWN);
            f.evidencia = ev.into_iter().take(SHOWN).collect::<Vec<_>>().join("; ");
            if extra > 0 {
                f.evidencia += &format!("; e mais {extra}");
            }
            f
        })
        .collect()
}

pub fn check_pods(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    for pod in snap.list("pods") {
        let phase = s(pod, &["status", "phase"]);
        let r = pod_owner_label(pod, snap.list("jobs"));
        let pod_name = s(pod, &["metadata", "name"]);
        let mut waiting = BTreeSet::new();
        let mut oom = Vec::new();
        let mut restarts = 0;
        for cs in pod["status"]["containerStatuses"].as_array().into_iter().flatten() {
            restarts += cs["restartCount"].as_i64().unwrap_or(0);
            let reason = s(cs, &["state", "waiting", "reason"]);
            if matches!(reason, "CrashLoopBackOff" | "ImagePullBackOff" | "ErrImagePull" | "CreateContainerConfigError" | "CreateContainerError" | "InvalidImageName") {
                waiting.insert(reason.to_string());
            }
            if s(cs, &["lastState", "terminated", "reason"]) == "OOMKilled" {
                oom.push(cs["name"].as_str().unwrap_or("?").to_string());
            }
        }
        for reason in &waiting {
            out.push(finding(
                Severity::P1,
                &format!("pods.{}", reason.to_ascii_lowercase()),
                reason,
                r.clone(),
                format!("{pod_name}: {restarts} reinício(s)"),
                match reason.as_str() {
                    "CrashLoopBackOff" => "kubectl logs --previous no contêiner e describe do pod para ver o motivo da saída",
                    "CreateContainerConfigError" => "conferir ConfigMap/Secret referenciados pelo pod (describe mostra qual falta)",
                    _ => "conferir nome/tag da imagem e credenciais do registry (imagePullSecrets)",
                },
            ));
        }
        if !oom.is_empty() {
            out.push(finding(
                Severity::P1,
                "pods.oomkilled",
                "OOMKilled",
                r.clone(),
                format!("{pod_name}: último término por falta de memória em {}", oom.join(", ")),
                "aumentar o limit de memória ou investigar consumo (vazamento, cache sem limite)",
            ));
        } else if waiting.is_empty() && restarts > 10 {
            out.push(finding(Severity::P2, "pods.muitos-reinicios", "Muitos reinícios", r.clone(), format!("{pod_name}: {restarts} reinícios"), "ver kubectl logs --previous e eventos do pod"));
        }
        let age = crate::auditlog::parse_iso(s(pod, &["metadata", "creationTimestamp"])).map(|t| opts.now.saturating_sub(t)).unwrap_or(0);
        match phase {
            "Pending" if age > 300 => {
                let why = pod["status"]["conditions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|c| c["type"] == "PodScheduled" && c["status"] == "False")
                    .map(|c| s(c, &["message"]).to_string())
                    .unwrap_or_else(|| "sem condição de agendamento".into());
                out.push(finding(Severity::P1, "pods.pending", "Pending", r.clone(), format!("{pod_name}: Pending há {} min: {why}", age / 60), "falta de recurso no nó, taint/affinity ou PVC sem volume: ver describe do pod"));
            }
            "Failed" => out.push(finding(Severity::P2, "pods.failed", "Failed", r.clone(), format!("{pod_name}: {}", s(pod, &["status", "reason"])), "remover pods falhos antigos ou investigar o Job dono")),
            "Unknown" => out.push(finding(Severity::P1, "pods.unknown", "Unknown", r.clone(), format!("{pod_name}: estado desconhecido (nó sem contato?)"), "conferir o nó do pod")),
            _ => {}
        }
    }
    let mut out = merge(out);
    out.extend(check_nodes(snap));
    out
}

fn check_nodes(snap: &Snapshot) -> Vec<Finding> {
    let mut out = Vec::new();
    for node in snap.list("nodes") {
        let r = res("Node", node);
        for c in node["status"]["conditions"].as_array().into_iter().flatten() {
            let (t, st) = (s(c, &["type"]), s(c, &["status"]));
            if t == "Ready" && st != "True" {
                out.push(finding(Severity::P0, "pods.no-nao-pronto", "Nó não pronto", r.clone(), format!("Ready={st}: {}", s(c, &["message"])), "ver kubelet e recursos do nó; pods dele serão despejados"));
            }
            if matches!(t, "MemoryPressure" | "DiskPressure" | "PIDPressure") && st == "True" {
                out.push(finding(Severity::P1, &format!("pods.no-{}", t.to_ascii_lowercase()), t, r.clone(), s(c, &["message"]).to_string(), "liberar recurso no nó ou redistribuir pods"));
            }
        }
    }
    out
}

pub fn check_resources(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    for w in workloads(snap).into_iter().filter(|w| opts.include_system || !is_system_ns(&w.ns)) {
        let mut missing = Vec::new();
        for c in w.spec()["containers"].as_array().into_iter().flatten() {
            let name = c["name"].as_str().unwrap_or("?");
            let req = &c["resources"]["requests"];
            let lim = &c["resources"]["limits"];
            let mut m = Vec::new();
            if req["cpu"].is_null() {
                m.push("request de CPU");
            }
            if req["memory"].is_null() {
                m.push("request de memória");
            }
            if lim["memory"].is_null() {
                m.push("limit de memória");
            }
            if !m.is_empty() {
                missing.push(format!("{name}: sem {}", m.join(", ")));
            }
        }
        if !missing.is_empty() {
            out.push(finding(
                Severity::P2,
                "recursos.sem-requests-limits",
                "Sem requests/limits",
                w.id(),
                missing.join("; "),
                "definir requests (o agendador usa para encaixar o pod) e limit de memória (evita derrubar o nó)",
            ));
        }
    }
    // Requests contra uso real, por workload (maior uso entre as réplicas).
    let Some(usage) = &snap.usage else { return out };
    let mut by_owner: BTreeMap<String, (f64, f64, f64, f64, String)> = BTreeMap::new(); // req cpu, req mem, max cpu, max mem, kind
    for pod in snap.list("pods") {
        let (ns, name) = ns_name(pod);
        if !opts.include_system && is_system_ns(&ns) {
            continue;
        }
        let Some(&(cpu, mem)) = usage.get(&(ns.clone(), name.clone())) else { continue };
        let (mut rc, mut rm) = (0.0, 0.0);
        for c in pod["spec"]["containers"].as_array().into_iter().flatten() {
            rc += c["resources"]["requests"]["cpu"].as_str().and_then(cpu_milli).unwrap_or(0.0);
            rm += c["resources"]["requests"]["memory"].as_str().and_then(mem_bytes).unwrap_or(0.0);
        }
        let (kind, id) = owner(pod);
        let e = by_owner.entry(format!("{kind} {id}")).or_insert((rc, rm, 0.0, 0.0, kind));
        e.2 = e.2.max(cpu);
        e.3 = e.3.max(mem);
    }
    for (id, (rc, rm, uc, um, _)) in by_owner {
        if rm > 0.0 && um > rm {
            out.push(finding(
                Severity::P1,
                "recursos.memoria-acima-do-request",
                "Memória acima do request",
                id.clone(),
                format!("uso {} > request {}", mib(um), mib(rm)),
                "subir o request de memória: o pod é o primeiro despejado quando o nó aperta",
            ));
        } else if rm >= 256.0 * 1048576.0 && um > 0.0 && rm > 4.0 * um {
            out.push(finding(
                Severity::P2,
                "recursos.memoria-superdimensionada",
                "Request de memória superdimensionado",
                id.clone(),
                format!("request {} para uso de {}", mib(rm), mib(um)),
                "reduzir o request libera espaço de agendamento (custo)",
            ));
        }
        if rc >= 500.0 && uc < rc * 0.1 {
            out.push(finding(
                Severity::P2,
                "recursos.cpu-superdimensionada",
                "Request de CPU superdimensionado",
                id,
                format!("request {rc:.0}m para uso de {uc:.0}m"),
                "reduzir o request de CPU (medir em horário de pico antes)",
            ));
        }
    }
    out
}

pub fn check_security(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut targets: Vec<(String, &Value)> = workloads(snap)
        .into_iter()
        .filter(|w| opts.include_system || !is_system_ns(&w.ns))
        .map(|w| (w.id(), w.spec()))
        .collect();
    targets.extend(bare_pods(snap).filter(|p| opts.include_system || !is_system_ns(&ns_name(p).0)).map(|p| (res("Pod", p), &p["spec"])));
    // CronJobs: o pod fica dois níveis abaixo. No HML, a senha do OpenSearch
    // estava no script de um CronJob (F11).
    targets.extend(
        snap.list("cronjobs")
            .iter()
            .filter(|c| opts.include_system || !is_system_ns(&ns_name(c).0))
            .map(|c| (res("CronJob", c), &c["spec"]["jobTemplate"]["spec"]["template"]["spec"])),
    );
    let mut out = Vec::new();
    for (id, spec) in targets {
        let creds = plaintext_credentials(spec);
        if !creds.is_empty() {
            out.push(finding(
                Severity::P1,
                "seguranca.credencial-texto-puro",
                "Credencial em texto puro",
                id.clone(),
                format!("{} (os valores não são mostrados)", creds.join("; ")),
                "mover para um Secret (env valueFrom.secretKeyRef) e TROCAR a credencial: quem lê o cluster (papel view, agentes, last-applied-configuration) já pôde vê-la",
            ));
        }
        let mut host = Vec::new();
        for f in ["hostNetwork", "hostPID", "hostIPC"] {
            if spec[f] == true {
                host.push(f.to_string());
            }
        }
        let mut privileged = Vec::new();
        let mut weak = Vec::new();
        let mut floating = Vec::new();
        let pod_nonroot = spec["securityContext"]["runAsNonRoot"] == true || spec["securityContext"]["runAsUser"].as_i64().is_some_and(|u| u > 0);
        for c in containers(spec) {
            let name = c["name"].as_str().unwrap_or("?");
            let sc = &c["securityContext"];
            if sc["privileged"] == true {
                privileged.push(format!("{name}: privileged"));
            }
            for cap in sc["capabilities"]["add"].as_array().into_iter().flatten().filter_map(|v| v.as_str()) {
                if matches!(cap.to_ascii_uppercase().trim_start_matches("CAP_"), "SYS_ADMIN" | "NET_ADMIN" | "ALL" | "SYS_PTRACE" | "SYS_MODULE") {
                    privileged.push(format!("{name}: capability {cap}"));
                }
            }
            let nonroot = pod_nonroot || sc["runAsNonRoot"] == true || sc["runAsUser"].as_i64().is_some_and(|u| u > 0);
            if !nonroot {
                weak.push(format!("{name}: pode rodar como root"));
            }
            if sc["allowPrivilegeEscalation"] != false {
                weak.push(format!("{name}: allowPrivilegeEscalation não é false"));
            }
            let image = c["image"].as_str().unwrap_or_default();
            let last = image.rsplit('/').next().unwrap_or(image);
            if !image.contains('@') && (!last.contains(':') || last.ends_with(":latest")) {
                floating.push(format!("{name}: {image}"));
            }
        }
        for v in spec["volumes"].as_array().into_iter().flatten() {
            if !v["hostPath"].is_null() {
                weak.push(format!("volume {} monta {} do nó", s(v, &["name"]), s(v, &["hostPath", "path"])));
            }
        }
        if !privileged.is_empty() {
            out.push(finding(Severity::P1, "seguranca.privilegiado", "Contêiner privilegiado", id.clone(), privileged.join("; "), "remover privileged/capabilities; quem invade o contêiner controla o nó"));
        }
        if !host.is_empty() {
            out.push(finding(Severity::P1, "seguranca.acesso-ao-host", "Acesso ao host", id.clone(), host.join(", "), "evitar hostNetwork/hostPID/hostIPC fora de componentes de sistema"));
        }
        if !weak.is_empty() {
            out.push(finding(
                Severity::P2,
                "seguranca.contexto-incompleto",
                "Contexto de segurança incompleto",
                id.clone(),
                weak.join("; "),
                "runAsNonRoot: true, allowPrivilegeEscalation: false e evitar hostPath",
            ));
        }
        if !floating.is_empty() {
            out.push(finding(Severity::P2, "seguranca.imagem-sem-versao", "Imagem sem versão fixa", id, floating.join("; "), "usar tag de versão (ou digest): ':latest' muda sem aviso e quebra o rollback"));
        }
    }
    out
}

/// (namespace, Service) → endpoints prontos, pelas EndpointSlices.
fn ready_endpoints(snap: &Snapshot) -> HashMap<(String, String), usize> {
    let mut ready: HashMap<(String, String), usize> = HashMap::new();
    for es in snap.list("endpointslices") {
        let ns = s(es, &["metadata", "namespace"]).to_string();
        let svc = s(es, &["metadata", "labels", "kubernetes.io/service-name"]).to_string();
        let n = es["endpoints"].as_array().into_iter().flatten().filter(|e| e["conditions"]["ready"] != false).count();
        *ready.entry((ns, svc)).or_default() += n;
    }
    ready
}

pub fn check_network(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    let ready = ready_endpoints(snap);
    let mut services = BTreeSet::new();
    for svc in snap.list("services") {
        let (ns, name) = ns_name(svc);
        services.insert((ns.clone(), name.clone()));
        let has_selector = svc["spec"]["selector"].as_object().is_some_and(|o| !o.is_empty());
        if !has_selector || s(svc, &["spec", "type"]) == "ExternalName" || (!opts.include_system && is_system_ns(&ns)) {
            continue;
        }
        if ready.get(&(ns.clone(), name.clone())).copied().unwrap_or(0) == 0 {
            out.push(service_without_endpoints(snap, svc, &ns));
        }
    }
    for ing in snap.list("ingresses") {
        let ns = s(ing, &["metadata", "namespace"]).to_string();
        let mut backends: BTreeSet<String> = BTreeSet::new();
        if let Some(n) = ing["spec"]["defaultBackend"]["service"]["name"].as_str() {
            backends.insert(n.into());
        }
        for rule in ing["spec"]["rules"].as_array().into_iter().flatten() {
            for p in rule["http"]["paths"].as_array().into_iter().flatten() {
                if let Some(n) = p["backend"]["service"]["name"].as_str() {
                    backends.insert(n.into());
                }
            }
        }
        let missing: Vec<_> = backends.into_iter().filter(|b| !services.contains(&(ns.clone(), b.clone()))).collect();
        if !missing.is_empty() {
            out.push(finding(Severity::P1, "rede.ingress-service-inexistente", "Ingress aponta para Service inexistente", res("Ingress", ing), format!("backends sem Service: {}", missing.join(", ")), "corrigir o nome do backend ou criar o Service"));
        }
    }
    let with_policy: BTreeSet<&str> = snap.list("networkpolicies").iter().map(|p| s(p, &["metadata", "namespace"])).collect();
    let without: Vec<&str> = snap
        .list("namespaces")
        .iter()
        .map(|n| s(n, &["metadata", "name"]))
        .filter(|n| !is_system_ns(n) && *n != "default" && !with_policy.contains(n))
        .collect();
    if !without.is_empty() {
        out.push(finding(
            Severity::P2,
            "rede.namespaces-sem-networkpolicy",
            "Namespaces sem NetworkPolicy",
            "Cluster".into(),
            without.join(", "),
            "sem NetworkPolicy todo pod fala com todo pod; só tem efeito se o cluster tiver engine de policy (Calico, Cilium, Azure NPM)",
        ));
    }
    out
}

fn selector_matches(sel: &Value, labels: &Value) -> bool {
    let ml_ok = sel["matchLabels"].as_object().into_iter().flatten().all(|(k, v)| labels[k] == *v);
    let me_ok = sel["matchExpressions"].as_array().into_iter().flatten().all(|e| {
        let val = labels[s(e, &["key"])].as_str();
        let values: Vec<&str> = e["values"].as_array().into_iter().flatten().filter_map(|v| v.as_str()).collect();
        match s(e, &["operator"]) {
            "In" => val.is_some_and(|v| values.contains(&v)),
            "NotIn" => !val.is_some_and(|v| values.contains(&v)),
            "Exists" => val.is_some(),
            "DoesNotExist" => val.is_none(),
            _ => false,
        }
    });
    let empty = sel["matchLabels"].as_object().is_none_or(|o| o.is_empty()) && sel["matchExpressions"].as_array().is_none_or(|a| a.is_empty());
    !empty && ml_ok && me_ok
}

pub fn check_availability(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    // Nós de cada workload (pods prontos).
    let mut nodes_of: HashMap<String, BTreeSet<String>> = HashMap::new();
    for pod in snap.list("pods") {
        let ready = pod["status"]["conditions"].as_array().into_iter().flatten().any(|c| c["type"] == "Ready" && c["status"] == "True");
        if ready {
            let (kind, id) = owner(pod);
            nodes_of.entry(format!("{kind} {id}")).or_default().insert(s(pod, &["spec", "nodeName"]).to_string());
        }
    }
    let node_count = snap.list("nodes").len();
    for w in workloads(snap) {
        let system = is_system_ns(&w.ns);
        let st = &w.obj["status"];
        match w.kind {
            "DaemonSet" => {
                let bad = st["numberUnavailable"].as_i64().unwrap_or(0);
                if bad > 0 {
                    out.push(finding(Severity::P1, "disponibilidade.replicas", "Réplicas indisponíveis", w.id(), format!("{bad} pod(s) indisponível(is) de {}", st["desiredNumberScheduled"]), "ver pods do DaemonSet nos nós afetados"));
                }
                continue;
            }
            _ => {}
        }
        let want = w.replicas().unwrap_or(1);
        let have = if w.kind == "Deployment" { st["availableReplicas"].as_i64() } else { st["readyReplicas"].as_i64() }.unwrap_or(0);
        if want > 0 && have == 0 {
            out.push(finding(Severity::P0, "disponibilidade.replicas", "Nenhuma réplica disponível", w.id(), format!("0 de {want} disponível"), "o serviço está fora: ver pods e eventos do workload"));
        } else if have < want {
            out.push(finding(Severity::P1, "disponibilidade.replicas", "Réplicas indisponíveis", w.id(), format!("{have} de {want} disponível(is)"), "ver pods com problema do workload"));
        }
        if system && !opts.include_system {
            continue;
        }
        if want == 1 {
            out.push(finding(Severity::P2, "disponibilidade.replica-unica", "Réplica única", w.id(), "replicas: 1".into(), "com uma réplica, um restart ou a manutenção do nó derruba o serviço; usar 2+ onde importa"));
        }
        if want >= 2 {
            let covered = snap
                .list("poddisruptionbudgets")
                .iter()
                .any(|p| s(p, &["metadata", "namespace"]) == w.ns && selector_matches(&p["spec"]["selector"], w.labels()));
            if !covered {
                out.push(finding(Severity::P2, "disponibilidade.sem-pdb", "Sem PodDisruptionBudget", w.id(), format!("{want} réplicas sem PDB"), "um PDB (minAvailable/maxUnavailable) impede que um upgrade de nós derrube todas as réplicas juntas"));
            }
            let nodes = nodes_of.get(&w.id()).cloned().unwrap_or_default();
            if node_count > 1 && nodes.len() == 1 && have >= 2 {
                out.push(finding(
                    Severity::P1,
                    "disponibilidade.replicas-num-no",
                    "Réplicas concentradas num nó",
                    w.id(),
                    format!("{have} réplicas prontas, todas no nó {}", nodes.iter().next().cloned().unwrap_or_default()),
                    "topologySpreadConstraints ou podAntiAffinity para espalhar entre nós",
                ));
            }
        }
    }
    for node in snap.list("nodes") {
        if node["spec"]["unschedulable"] == true {
            out.push(finding(Severity::P2, "disponibilidade.no-cordon", "Nó isolado (cordon)", res("Node", node), "spec.unschedulable: true".into(), "devolver ao agendamento (uncordon) se a manutenção acabou"));
        }
    }
    if node_count == 1 {
        out.push(finding(Severity::P2, "disponibilidade.cluster-um-no", "Cluster com um único nó", "Cluster".into(), "1 nó".into(), "qualquer falha do nó derruba tudo; aceitável só em desenvolvimento"));
    }
    out
}

pub fn check_certificates(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    for cert in snap.list("certificates.cert-manager.io") {
        let r = res("Certificate", cert);
        let ready = cert["status"]["conditions"].as_array().into_iter().flatten().find(|c| c["type"] == "Ready");
        if ready.is_some_and(|c| c["status"] != "True") {
            out.push(finding(Severity::P1, "certificados.nao-pronto", "Certificado não pronto", r.clone(), s(ready.unwrap(), &["message"]).to_string(), "ver CertificateRequest/Order do cert-manager (desafio ACME, issuer)"));
        }
        let Some(after) = crate::auditlog::parse_iso(s(cert, &["status", "notAfter"])) else { continue };
        let days = (after as i64 - opts.now as i64) / 86_400;
        let sev = match days {
            d if d < 14 => Some(Severity::P0),
            d if d < 30 => Some(Severity::P1),
            d if d < 60 => Some(Severity::P2),
            _ => None,
        };
        if let Some(sev) = sev {
            let hosts: Vec<&str> = cert["spec"]["dnsNames"].as_array().into_iter().flatten().filter_map(|v| v.as_str()).collect();
            out.push(finding(
                sev,
                "certificados.validade",
                if days < 0 { "Certificado vencido" } else { "Certificado perto de vencer" },
                r,
                format!("notAfter {} ({days} dias); {}", s(cert, &["status", "notAfter"]), hosts.join(", ")),
                "conferir a renovação automática do cert-manager (renewBefore, issuer válido)",
            ));
        }
    }
    out
}

/// Nós com quase toda a capacidade já reservada por requests: o próximo pod
/// (ou o de um rollout) fica Pending. Soma os requests dos pods vivos de
/// cada nó contra o `allocatable` dele.
pub fn check_node_slack(snap: &Snapshot) -> Vec<Finding> {
    let mut used: HashMap<String, (f64, f64)> = HashMap::new();
    for pod in snap.list("pods") {
        let node = s(pod, &["spec", "nodeName"]);
        if node.is_empty() || matches!(s(pod, &["status", "phase"]), "Succeeded" | "Failed") {
            continue;
        }
        let e = used.entry(node.to_string()).or_default();
        for c in pod["spec"]["containers"].as_array().into_iter().flatten() {
            e.0 += c["resources"]["requests"]["cpu"].as_str().and_then(cpu_milli).unwrap_or(0.0);
            e.1 += c["resources"]["requests"]["memory"].as_str().and_then(mem_bytes).unwrap_or(0.0);
        }
    }
    let mut out = Vec::new();
    for node in snap.list("nodes") {
        let name = s(node, &["metadata", "name"]);
        let cap_cpu = node["status"]["allocatable"]["cpu"].as_str().and_then(cpu_milli).unwrap_or(0.0);
        let cap_mem = node["status"]["allocatable"]["memory"].as_str().and_then(mem_bytes).unwrap_or(0.0);
        let (uc, um) = used.get(name).copied().unwrap_or_default();
        let pc = if cap_cpu > 0.0 { uc / cap_cpu } else { 0.0 };
        let pm = if cap_mem > 0.0 { um / cap_mem } else { 0.0 };
        let worst = pc.max(pm);
        let sev = if worst >= 0.9 {
            Severity::P1
        } else if worst >= 0.8 {
            Severity::P2
        } else {
            continue;
        };
        out.push(finding(
            sev,
            "recursos.no-sem-folga",
            "Nó sem folga para agendar",
            format!("Node {name}"),
            format!("requests reservam {:.0}% da CPU e {:.0}% da memória alocável", pc * 100.0, pm * 100.0),
            "novos pods e rollouts podem ficar Pending: reduzir requests superdimensionados ou aumentar o node pool",
        ));
    }
    out
}

/// Recurso estável de um evento: o workload dono, quando o evento é de um
/// pod que ainda existe (o nome do pod muda a cada rollout).
fn event_object(ev: &Value, pods: &HashMap<(String, String), &Value>, jobs: &[Value]) -> String {
    let o = &ev["involvedObject"];
    let (kind, ns, name) = (s(o, &["kind"]), s(o, &["namespace"]), s(o, &["name"]));
    if kind == "Pod" {
        if let Some(p) = pods.get(&(ns.to_string(), name.to_string())) {
            return pod_owner_label(p, jobs);
        }
    }
    if kind == "Job" {
        return job_label(&format!("{ns}/{name}"), jobs);
    }
    // Pod que já não existe (rollout): o nome `<deploy>-<hash do RS>-<5>`
    // ainda diz o dono. Visto no HML: Unhealthy de php-worker-cd4c599fb-fpd5n.
    if kind == "Pod" {
        if let Some((owner_kind, owner)) = owner_of_pod_name(name) {
            return format!("{owner_kind} {ns}/{owner}");
        }
    }
    if ns.is_empty() {
        format!("{kind} {name}")
    } else {
        format!("{kind} {ns}/{name}")
    }
}

/// Dono de um pod pelo nome, quando o pod já não existe:
/// `<deploy>-<hash do ReplicaSet>-<5>` → Deployment (o hash mistura letras
/// e dígitos); `<cronjob>-<minuto agendado>-<5>` → CronJob (o "hash" é só
/// número, 8 dígitos ou mais).
fn owner_of_pod_name(name: &str) -> Option<(&'static str, &str)> {
    let (rest, suffix) = name.rsplit_once('-')?;
    let (base, hash) = rest.rsplit_once('-')?;
    let alnum = |s: &str| s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if base.is_empty() || suffix.len() != 5 || !alnum(suffix) {
        return None;
    }
    if hash.len() >= 8 && hash.chars().all(|c| c.is_ascii_digit()) {
        return Some(("CronJob", base));
    }
    ((6..=10).contains(&hash.len()) && alnum(hash) && hash.chars().any(|c| c.is_ascii_lowercase())).then_some(("Deployment", base))
}

/// Recurso estável de um Job: o CronJob dono, se houver. Cada execução de
/// um CronJob cria um Job de nome novo (`backup-29869544`); pelo nome do Job,
/// cada minuto viraria um achado diferente. Se o Job já foi apagado (limite
/// de histórico), o nome `<cronjob>-<minuto>` ainda identifica o dono.
fn job_label(ns_name: &str, jobs: &[Value]) -> String {
    let (ns, name) = ns_name.split_once('/').unwrap_or(("", ns_name));
    let job = jobs.iter().find(|j| s(j, &["metadata", "namespace"]) == ns && s(j, &["metadata", "name"]) == name);
    let cron = job
        .and_then(|j| j["metadata"]["ownerReferences"].as_array())
        .and_then(|o| o.iter().find(|r| r["kind"] == "CronJob"))
        .and_then(|r| r["name"].as_str().map(String::from))
        .or_else(|| match name.rsplit_once('-') {
            Some((base, tail)) if job.is_none() && tail.len() >= 8 && tail.chars().all(|c| c.is_ascii_digit()) => Some(base.to_string()),
            _ => None,
        });
    match cron {
        Some(c) => format!("CronJob {ns}/{c}"),
        None => format!("Job {ns}/{name}"),
    }
}

/// Eventos Warning da última hora, agrupados por objeto e motivo.
pub fn check_events(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    const WINDOW: u64 = 3600;
    let pods: HashMap<(String, String), &Value> = snap.list("pods").iter().map(|p| (ns_name(p), p)).collect();
    // (objeto, motivo) → (ocorrências, última mensagem, último instante)
    let mut groups: BTreeMap<(String, String), (i64, String, u64)> = BTreeMap::new();
    for ev in snap.list("events") {
        if s(ev, &["type"]) != "Warning" {
            continue;
        }
        let when = ["lastTimestamp", "eventTime"]
            .iter()
            .find_map(|k| crate::auditlog::parse_iso(s(ev, &[k])))
            .or_else(|| crate::auditlog::parse_iso(s(ev, &["series", "lastObservedTime"])))
            .or_else(|| crate::auditlog::parse_iso(s(ev, &["metadata", "creationTimestamp"])))
            .unwrap_or(0);
        if opts.now.saturating_sub(when) > WINDOW {
            continue;
        }
        let count = ev["count"].as_i64().or_else(|| ev["series"]["count"].as_i64()).unwrap_or(1);
        let key = (event_object(ev, &pods, snap.list("jobs")), s(ev, &["reason"]).to_string());
        let g = groups.entry(key).or_insert((0, String::new(), 0));
        g.0 += count;
        if when >= g.2 {
            g.1 = s(ev, &["message"]).to_string();
            g.2 = when;
        }
    }
    groups
        .into_iter()
        .map(|((obj, reason), (count, msg, _))| {
            let serious = matches!(
                reason.as_str(),
                "FailedScheduling" | "FailedMount" | "FailedAttachVolume" | "Evicted" | "FailedCreate" | "NodeNotReady" | "OOMKilling" | "FailedCreatePodSandBox" | "NetworkNotReady"
            );
            let msg: String = msg.chars().take(200).collect();
            finding(
                if serious { Severity::P1 } else { Severity::P2 },
                &format!("eventos.{}", reason.to_ascii_lowercase()),
                &format!("Evento {reason}"),
                obj,
                format!("{count}× na última hora: {msg}"),
                "kubectl describe no objeto mostra a sequência de eventos; a mensagem diz o que faltou",
            )
        })
        .collect()
}

pub fn check_storage(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    for pvc in snap.list("persistentvolumeclaims") {
        let r = res("PersistentVolumeClaim", pvc);
        let age = crate::auditlog::parse_iso(s(pvc, &["metadata", "creationTimestamp"])).map(|t| opts.now.saturating_sub(t)).unwrap_or(0);
        match s(pvc, &["status", "phase"]) {
            "Lost" => out.push(finding(Severity::P0, "armazenamento.volume-perdido", "Volume perdido", r, "PVC em Lost: o PersistentVolume dele sumiu".into(), "o dado pode ter sido perdido: verificar o disco no provedor antes de qualquer outra ação")),
            "Pending" if age > 300 => out.push(finding(
                Severity::P1,
                "armazenamento.volume-pendente",
                "Volume pendente",
                r,
                format!("Pending há {} min, StorageClass '{}'", age / 60, s(pvc, &["spec", "storageClassName"])),
                "ver eventos do PVC (describe): StorageClass inexistente, cota do provedor ou zona sem disco",
            )),
            _ => {}
        }
    }
    // PVs (cluster): disco que ficou para trás quando o PVC foi apagado
    // continua existindo e sendo cobrado no provedor.
    for pv in snap.list("persistentvolumes") {
        let r = res("PersistentVolume", pv);
        let size = s(pv, &["spec", "capacity", "storage"]);
        let claim = format!("{}/{}", s(pv, &["spec", "claimRef", "namespace"]), s(pv, &["spec", "claimRef", "name"]));
        let age = crate::auditlog::parse_iso(s(pv, &["metadata", "creationTimestamp"])).map(|t| opts.now.saturating_sub(t)).unwrap_or(0);
        match s(pv, &["status", "phase"]) {
            "Released" => out.push(finding(
                Severity::P2,
                "armazenamento.pv-liberado",
                "Volume liberado sem uso",
                r,
                format!("Released ({size}, reclaimPolicy {}); era do PVC {claim}", s(pv, &["spec", "persistentVolumeReclaimPolicy"])),
                "o PVC foi apagado e o disco continua no provedor (custo): fazer backup se precisar do dado e apagar o PV e o disco",
            )),
            "Failed" => out.push(finding(
                Severity::P1,
                "armazenamento.pv-falhou",
                "Volume com falha",
                r,
                format!("Failed ({size}): {}", s(pv, &["status", "message"])),
                "ver o motivo no describe do PV; a recuperação automática do disco falhou",
            )),
            "Available" if age > 7 * 86_400 => out.push(finding(
                Severity::P2,
                "armazenamento.pv-sem-uso",
                "Volume disponível sem uso",
                r,
                format!("Available há {} dias ({size}), nenhum PVC o usa", age / 86_400),
                "volume criado à mão e nunca usado (custo): apagar se não for reservado para algo",
            )),
            _ => {}
        }
    }
    out
}

pub fn check_scaling(snap: &Snapshot, _opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    for hpa in snap.list("horizontalpodautoscalers") {
        let r = res("HorizontalPodAutoscaler", hpa);
        let max = hpa["spec"]["maxReplicas"].as_i64().unwrap_or(0);
        let cur = hpa["status"]["currentReplicas"].as_i64().unwrap_or(0);
        if max > 0 && cur >= max {
            out.push(finding(
                Severity::P1,
                "escala.hpa-no-maximo",
                "HPA no máximo",
                r.clone(),
                format!("{cur} de no máximo {max} réplicas"),
                "a carga pede mais réplicas do que o limite permite: subir maxReplicas ou investigar o consumo",
            ));
        }
        for c in hpa["status"]["conditions"].as_array().into_iter().flatten() {
            if matches!(s(c, &["type"]), "ScalingActive" | "AbleToScale") && c["status"] == "False" {
                out.push(finding(
                    Severity::P1,
                    "escala.hpa-nao-escala",
                    "HPA não consegue escalar",
                    r.clone(),
                    format!("{}: {}", s(c, &["reason"]), s(c, &["message"])),
                    "normalmente falta métrica (metrics-server) ou request de CPU/memória no Deployment alvo",
                ));
            }
        }
    }
    out.extend(check_keda(snap));
    out
}

/// ScaledObjects do KEDA: alvo inexistente, não pronto, pausado, ou um HPA
/// próprio disputando o mesmo workload (o KEDA cria o dele, `keda-hpa-*`).
fn check_keda(snap: &Snapshot) -> Vec<Finding> {
    let workloads: BTreeSet<String> = workloads(snap).iter().map(|w| w.id()).collect();
    let target_of = |ns: &str, kind: &str, name: &str| format!("{} {ns}/{name}", if kind.is_empty() { "Deployment" } else { kind });
    let mut out = Vec::new();
    for so in snap.list(SCALED_OBJECTS) {
        let (ns, _) = ns_name(so);
        let r = res("ScaledObject", so);
        let t = &so["spec"]["scaleTargetRef"];
        let target = target_of(&ns, s(t, &["kind"]), s(t, &["name"]));
        let known_kind = matches!(s(t, &["kind"]), "" | "Deployment" | "StatefulSet");
        if known_kind && !workloads.contains(&target) {
            out.push(finding(
                Severity::P1,
                "escala.keda-alvo-inexistente",
                "ScaledObject aponta para workload inexistente",
                r.clone(),
                format!("scaleTargetRef: {target}"),
                "corrigir o nome do alvo ou apagar o ScaledObject: nada está sendo escalado",
            ));
        }
        if let Some(c) = so["status"]["conditions"].as_array().into_iter().flatten().find(|c| c["type"] == "Ready" && c["status"] == "False") {
            out.push(finding(
                Severity::P1,
                "escala.keda-nao-pronto",
                "ScaledObject não pronto",
                r.clone(),
                format!("{}: {}", s(c, &["reason"]), s(c, &["message"])),
                "ver os logs do keda-operator: normalmente o scaler não alcança a fonte (fila, métrica) ou falta credencial do TriggerAuthentication",
            ));
        }
        let ann = &so["metadata"]["annotations"];
        if ann["autoscaling.keda.sh/paused"] == "true" || ann["autoscaling.keda.sh/paused-replicas"].is_string() {
            out.push(finding(
                Severity::P2,
                "escala.keda-pausado",
                "ScaledObject pausado",
                r.clone(),
                "anotação autoscaling.keda.sh/paused(-replicas)".into(),
                "confirmar se a pausa ainda é intencional: com ela, a carga não ajusta as réplicas",
            ));
        }
        let rivals: Vec<String> = snap
            .list("horizontalpodautoscalers")
            .iter()
            .filter(|h| s(h, &["metadata", "namespace"]) == ns)
            .filter(|h| !h["metadata"]["ownerReferences"].as_array().into_iter().flatten().any(|o| o["kind"] == "ScaledObject"))
            .filter(|h| target_of(&ns, s(h, &["spec", "scaleTargetRef", "kind"]), s(h, &["spec", "scaleTargetRef", "name"])) == target)
            .map(|h| s(h, &["metadata", "name"]).to_string())
            .collect();
        if !rivals.is_empty() {
            out.push(finding(
                Severity::P1,
                "escala.keda-conflito-hpa",
                "KEDA e HPA no mesmo workload",
                r,
                format!("{target} também é alvo do HPA {}", rivals.join(", ")),
                "dois controladores mudando as réplicas brigam entre si: manter só o ScaledObject (ele já cria o HPA dele)",
            ));
        }
    }
    out
}

/// IngressRoutes do Traefik (v2 e v3) apontando para Service inexistente ou
/// sem pod pronto: o Ingress padrão já é coberto em `rede`.
pub fn check_traffic(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let services: BTreeSet<(String, String)> = snap.list("services").iter().map(ns_name).collect();
    let ready = ready_endpoints(snap);
    let mut out = Vec::new();
    for route in TRAEFIK_ROUTES.iter().flat_map(|r| snap.list(r)) {
        let (ns, _) = ns_name(route);
        if !opts.include_system && is_system_ns(&ns) {
            continue;
        }
        let (mut missing, mut empty) = (BTreeSet::new(), BTreeSet::new());
        for svc in route["spec"]["routes"].as_array().into_iter().flatten().flat_map(|r| r["services"].as_array().into_iter().flatten()) {
            // TraefikService (balanceamento) não é um Service do Kubernetes.
            if !matches!(s(svc, &["kind"]), "" | "Service") {
                continue;
            }
            let target_ns = Some(s(svc, &["namespace"])).filter(|n| !n.is_empty()).unwrap_or(&ns).to_string();
            let key = (target_ns.clone(), s(svc, &["name"]).to_string());
            let shown = if target_ns == ns { key.1.clone() } else { format!("{}/{}", key.0, key.1) };
            if !services.contains(&key) {
                missing.insert(shown);
            } else if ready.get(&key).copied().unwrap_or(0) == 0 {
                empty.insert(shown);
            }
        }
        let hosts = route["spec"]["routes"].as_array().into_iter().flatten().filter_map(|r| r["match"].as_str()).collect::<Vec<_>>().join("; ");
        if !missing.is_empty() {
            out.push(finding(
                Severity::P1,
                "trafego.ingressroute-service-inexistente",
                "IngressRoute aponta para Service inexistente",
                res("IngressRoute", route),
                format!("Services ausentes: {} ({hosts})", missing.into_iter().collect::<Vec<_>>().join(", ")),
                "o Traefik responde erro para essas rotas: corrigir o nome do Service na IngressRoute ou criar o Service",
            ));
        }
        if !empty.is_empty() {
            out.push(finding(
                Severity::P1,
                "trafego.ingressroute-service-sem-pods",
                "IngressRoute aponta para Service sem pod pronto",
                res("IngressRoute", route),
                format!("sem endpoint pronto: {} ({hosts})", empty.into_iter().collect::<Vec<_>>().join(", ")),
                "a rota está fora do ar: ver os pods do Service (seletor, readiness) e o achado de rede do mesmo Service",
            ));
        }
    }
    out
}

/// Namespaces onde um ServiceMonitor/PodMonitor procura alvos.
fn monitor_namespaces(m: &Value) -> Option<Vec<String>> {
    let sel = &m["spec"]["namespaceSelector"];
    if sel["any"] == true {
        return None; // todos
    }
    let names: Vec<String> = sel["matchNames"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
    Some(if names.is_empty() { vec![ns_name(m).0] } else { names })
}

/// ServiceMonitor/PodMonitor que não casa com nada: a métrica que se espera
/// ver no Prometheus não está sendo coletada (e o alerta dela não dispara).
pub fn check_monitoring(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    for (resource, kind, targets) in [(SERVICE_MONITORS, "ServiceMonitor", "services"), (POD_MONITORS, "PodMonitor", "pods")] {
        for m in snap.list(resource) {
            let (ns, _) = ns_name(m);
            if !opts.include_system && is_system_ns(&ns) {
                continue;
            }
            let scope = monitor_namespaces(m);
            let matched: Vec<&Value> = snap
                .list(targets)
                .iter()
                .filter(|t| scope.as_ref().is_none_or(|nss| nss.iter().any(|n| n == s(t, &["metadata", "namespace"]))))
                .filter(|t| selector_matches(&m["spec"]["selector"], &t["metadata"]["labels"]))
                .collect();
            let sel = m["spec"]["selector"]["matchLabels"].to_string();
            if matched.is_empty() {
                out.push(finding(
                    Severity::P2,
                    if kind == "ServiceMonitor" { "monitoracao.servicemonitor-sem-alvo" } else { "monitoracao.podmonitor-sem-alvo" },
                    &format!("{kind} sem alvo"),
                    res(kind, m),
                    format!("nenhum {} casa com o seletor {sel}", if kind == "ServiceMonitor" { "Service" } else { "pod" }),
                    "as métricas desse alvo não são coletadas e os alertas delas não disparam: corrigir o seletor para os rótulos atuais",
                ));
                continue;
            }
            if kind != "ServiceMonitor" {
                continue;
            }
            // Porta por nome: o Prometheus ignora o endpoint cuja porta não existe no Service.
            let ports: BTreeSet<&str> = matched.iter().flat_map(|svc| svc["spec"]["ports"].as_array().into_iter().flatten().filter_map(|p| p["name"].as_str())).collect();
            let wrong: Vec<&str> = m["spec"]["endpoints"].as_array().into_iter().flatten().filter_map(|e| e["port"].as_str()).filter(|p| !ports.contains(p)).collect();
            if !wrong.is_empty() {
                out.push(finding(
                    Severity::P2,
                    "monitoracao.servicemonitor-porta-inexistente",
                    "ServiceMonitor com porta inexistente",
                    res(kind, m),
                    format!("porta(s) {} não existem nos Services casados (portas: {})", wrong.join(", "), ports.into_iter().collect::<Vec<_>>().join(", ")),
                    "o endpoint é ignorado pelo Prometheus: usar o nome de uma porta do Service",
                ));
            }
        }
    }
    out
}

/// Sujeito de binding que pertence ao próprio Kubernetes ou a componente
/// de sistema (não é decisão de quem opera as aplicações).
fn system_subject(sub: &Value) -> bool {
    let name = s(sub, &["name"]);
    name.starts_with("system:") || is_system_ns(s(sub, &["namespace"]))
}

/// Papéis que vêm com o Kubernetes ou com o provedor.
fn builtin_role(name: &str) -> bool {
    name.starts_with("system:") || matches!(name, "cluster-admin" | "admin" | "edit" | "view") || name.starts_with("aks-") || name.starts_with("eks:")
}

/// RBAC: quem é cluster-admin, papéis curinga em uso e permissões dadas à
/// ServiceAccount `default` (que todo pod sem SA própria usa).
pub fn check_rbac(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    let subject = |sub: &Value| {
        let ns = s(sub, &["namespace"]);
        if ns.is_empty() { format!("{} {}", s(sub, &["kind"]), s(sub, &["name"])) } else { format!("{} {ns}/{}", s(sub, &["kind"]), s(sub, &["name"])) }
    };
    // Papéis curinga (todos os verbos em todos os recursos), por nome.
    let wildcard = |role: &Value| {
        role["rules"].as_array().into_iter().flatten().any(|r| {
            let has = |k: &str| r[k].as_array().into_iter().flatten().any(|v| v == "*");
            has("verbs") && has("resources")
        })
    };
    let wild_cluster: BTreeSet<&str> = snap.list("clusterroles").iter().filter(|r| !builtin_role(s(r, &["metadata", "name"])) && wildcard(r)).map(|r| s(r, &["metadata", "name"])).collect();
    let wild_ns: BTreeSet<(String, String)> = snap.list("roles").iter().filter(|r| wildcard(r)).map(ns_name).collect();
    let bindings = snap.list("clusterrolebindings").iter().map(|b| ("ClusterRoleBinding", b)).chain(snap.list("rolebindings").iter().map(|b| ("RoleBinding", b)));
    for (kind, b) in bindings {
        let (ns, _) = ns_name(b);
        if !opts.include_system && (is_system_ns(&ns) || s(b, &["metadata", "name"]).starts_with("system:")) {
            continue;
        }
        let role = s(b, &["roleRef", "name"]);
        let role_kind = s(b, &["roleRef", "kind"]);
        let subs: Vec<&Value> = b["subjects"].as_array().into_iter().flatten().filter(|x| opts.include_system || !system_subject(x)).collect();
        if subs.is_empty() {
            continue;
        }
        let names = subs.iter().map(|x| subject(x)).collect::<Vec<_>>().join(", ");
        let r = res(kind, b);
        if role_kind == "ClusterRole" && role == "cluster-admin" {
            out.push(finding(
                Severity::P1,
                "rbac.cluster-admin",
                if kind == "ClusterRoleBinding" { "cluster-admin no cluster inteiro" } else { "cluster-admin num namespace" },
                r.clone(),
                format!("{names} recebe(m) cluster-admin"),
                "dar só os verbos e recursos necessários: cluster-admin pode ler todos os Secrets e apagar qualquer coisa",
            ));
        } else if (role_kind == "ClusterRole" && wild_cluster.contains(role)) || (role_kind == "Role" && wild_ns.contains(&(ns.clone(), role.to_string()))) {
            out.push(finding(
                Severity::P1,
                "rbac.papel-curinga",
                "Papel curinga em uso",
                r.clone(),
                format!("{role_kind} {role} (verbs * em resources *) para {names}"),
                "equivale a admin no escopo do binding: listar os verbos e recursos de que a aplicação precisa",
            ));
        }
        let defaults: Vec<String> = subs.iter().filter(|x| x["kind"] == "ServiceAccount" && x["name"] == "default").map(|x| subject(x)).collect();
        if !defaults.is_empty() {
            out.push(finding(
                Severity::P2,
                "rbac.service-account-default",
                "Permissão dada à ServiceAccount default",
                r,
                format!("{role_kind} {role} para {}", defaults.join(", ")),
                "todo pod do namespace sem serviceAccountName herda essa permissão: criar uma ServiceAccount própria para quem precisa",
            ));
        }
    }
    out
}

pub fn check_jobs(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let failed = |job: &Value| job["status"]["conditions"].as_array().into_iter().flatten().any(|c| c["type"] == "Failed" && c["status"] == "True");
    let created = |v: &Value| crate::auditlog::parse_iso(s(v, &["metadata", "creationTimestamp"])).unwrap_or(0);
    let mut out = Vec::new();
    for cj in snap.list("cronjobs") {
        let (ns, name) = ns_name(cj);
        if !opts.include_system && is_system_ns(&ns) {
            continue;
        }
        let r = res("CronJob", cj);
        if cj["spec"]["suspend"] == true {
            out.push(finding(Severity::P2, "jobs.cronjob-suspenso", "CronJob suspenso", r.clone(), "spec.suspend: true".into(), "confirmar se a suspensão ainda é intencional"));
        }
        let last = snap
            .list("jobs")
            .iter()
            .filter(|j| s(j, &["metadata", "namespace"]) == ns && j["metadata"]["ownerReferences"].as_array().into_iter().flatten().any(|o| o["kind"] == "CronJob" && o["name"] == name.as_str()))
            .max_by_key(|j| created(j));
        if let Some(j) = last.filter(|j| failed(j)) {
            out.push(finding(
                Severity::P1,
                "jobs.ultima-execucao-falhou",
                "Última execução falhou",
                r,
                format!("Job {} falhou", s(j, &["metadata", "name"])),
                "kubectl logs job/<nome> e describe do Job; a próxima execução pode falhar igual",
            ));
        }
    }
    for j in snap.list("jobs") {
        let owned = j["metadata"]["ownerReferences"].as_array().is_some_and(|o| !o.is_empty());
        if !owned && failed(j) && (opts.include_system || !is_system_ns(&ns_name(j).0)) {
            out.push(finding(Severity::P2, "jobs.job-falhou", "Job falhou", res("Job", j), j["status"]["conditions"][0]["message"].as_str().unwrap_or_default().to_string(), "ver logs do Job; apagar Jobs falhos antigos"));
        }
    }
    out
}

/// Recursos do Flux lidos pela verificação `gitops` (o RBAC de leitura já
/// libera os grupos `*.toolkit.fluxcd.io`).
const FLUX: [(&str, &str); 4] = [
    ("kustomizations.kustomize.toolkit.fluxcd.io", "Kustomization"),
    ("helmreleases.helm.toolkit.fluxcd.io", "HelmRelease"),
    ("gitrepositories.source.toolkit.fluxcd.io", "GitRepository"),
    ("helmrepositories.source.toolkit.fluxcd.io", "HelmRepository"),
];

/// Mesma revisão do Git sincronizada de novo, por dia, a partir da qual é
/// sinal de alguém mudando à mão e o selfHeal desfazendo.
const REVERTS_PER_DAY: usize = 3;

/// O cluster está igual ao Git? Applications do Argo CD (sincronia, saúde,
/// erros de comparação e de sync, deriva desfeita repetidamente) e objetos
/// do Flux (não prontos, suspensos).
pub fn check_gitops(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    let mut out = Vec::new();
    for app in snap.list(ARGO_APPS) {
        let r = res("Application", app);
        let st = &app["status"];
        let automated = app["spec"]["syncPolicy"]["automated"].is_object();
        let health = s(st, &["health", "status"]);
        if matches!(health, "Degraded" | "Missing") {
            let msg = s(st, &["health", "message"]);
            out.push(finding(
                Severity::P1,
                "gitops.argo-degradado",
                if health == "Missing" { "App do Argo CD com recursos faltando" } else { "App do Argo CD degradado" },
                r.clone(),
                if msg.is_empty() { format!("health: {health}") } else { format!("health: {health}: {msg}") },
                "ver no Argo CD qual recurso está fora (pods, PVC, Ingress): o que o Git descreve não está funcionando no cluster",
            ));
        }
        for c in st["conditions"].as_array().into_iter().flatten() {
            let kind = s(c, &["type"]);
            if kind.ends_with("Error") {
                out.push(finding(
                    Severity::P1,
                    "gitops.argo-erro",
                    "App do Argo CD com erro",
                    r.clone(),
                    format!("{kind}: {}", s(c, &["message"])),
                    "ComparisonError: o Argo não consegue gerar os manifestos (Helm/Kustomize quebrado, caminho errado, CRD faltando); SyncError: a aplicação falhou. Nada do Git chega ao cluster enquanto isso",
                ));
            }
        }
        let phase = s(st, &["operationState", "phase"]);
        if matches!(phase, "Failed" | "Error") {
            out.push(finding(
                Severity::P1,
                "gitops.argo-sync-falhou",
                "Última sincronização do Argo CD falhou",
                r.clone(),
                format!("{phase}: {}", s(st, &["operationState", "message"])),
                "ver o resultado por recurso (operationState.syncResult): um recurso recusado pelo cluster trava o resto da sincronização",
            ));
        }
        if s(st, &["sync", "status"]) == "OutOfSync" {
            let (sev, recomendacao) = if automated {
                (Severity::P1, "com sync automático ligado, ficar fora de sincronia quer dizer que a aplicação está falhando ou que há recurso ignorado: ver os erros do app")
            } else {
                (Severity::P2, "sem sync automático: há mudança no Git ainda não aplicada, ou alguém mudou o cluster à mão. Ver a diferença no Argo CD antes de sincronizar")
            };
            out.push(finding(sev, "gitops.argo-fora-de-sincronia", "App do Argo CD fora de sincronia", r.clone(), format!("revisão {}", short_rev(s(st, &["sync", "revision"]))), recomendacao));
        }
        if let Some((rev, n)) = repeated_syncs(st, opts.now) {
            out.push(finding(
                Severity::P2,
                "gitops.argo-deriva-desfeita",
                "Mesma revisão sincronizada várias vezes",
                r,
                format!("{n} sincronizações da revisão {} nas últimas 24 h", short_rev(rev)),
                "sinal de mudança manual no cluster sendo desfeita pelo selfHeal: achar quem muda (kubectl, operador, HPA sem ignoreDifferences) e levar a mudança para o Git",
            ));
        }
    }
    for (resource, kind) in FLUX {
        for o in snap.list(resource) {
            let r = res(kind, o);
            if o["spec"]["suspend"] == true {
                out.push(finding(Severity::P2, "gitops.flux-suspenso", "Objeto do Flux suspenso", r.clone(), "spec.suspend: true".into(), "suspenso, o Flux não aplica mais o Git: confirmar se a pausa ainda é intencional (flux resume)"));
                continue;
            }
            let ready = o["status"]["conditions"].as_array().into_iter().flatten().find(|c| c["type"] == "Ready");
            if let Some(c) = ready.filter(|c| c["status"] == "False") {
                out.push(finding(
                    Severity::P1,
                    "gitops.flux-nao-pronto",
                    "Objeto do Flux não pronto",
                    r,
                    format!("{}: {}", s(c, &["reason"]), s(c, &["message"])),
                    "ver flux get/describe do objeto; com a fonte (GitRepository/HelmRepository) falhando, nada que depende dela é atualizado",
                ));
            }
        }
    }
    out
}

/// Revisão do Git sincronizada `REVERTS_PER_DAY` vezes ou mais nas últimas
/// 24 h (pelo histórico do app), com o número de vezes.
fn repeated_syncs(status: &Value, now: u64) -> Option<(&str, usize)> {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for h in status["history"].as_array().into_iter().flatten() {
        let at = crate::auditlog::parse_iso(s(h, &["deployedAt"])).unwrap_or(0);
        if now.saturating_sub(at) <= 86_400 {
            *count.entry(s(h, &["revision"])).or_default() += 1;
        }
    }
    count.into_iter().filter(|(rev, n)| !rev.is_empty() && *n >= REVERTS_PER_DAY).max_by_key(|(_, n)| *n)
}

fn short_rev(rev: &str) -> &str {
    rev.get(..8).unwrap_or(rev)
}

// --- Comparação entre contextos ----------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Difference {
    pub recurso: String,
    pub campo: String,
    pub a: String,
    pub b: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Comparison {
    pub contexto_a: String,
    pub contexto_b: String,
    pub so_em_a: Vec<String>,
    pub so_em_b: Vec<String>,
    pub diferencas: Vec<Difference>,
    pub erros: Vec<String>,
}

/// Campos comparáveis de um recurso, como texto: `réplicas`,
/// `imagem[app]`, `requests[app]`, `hpa` e as chaves de ConfigMaps (o
/// valor entra como hash: dá para saber que difere sem expor o conteúdo).
fn fingerprint(kind: &str, obj: &Value) -> BTreeMap<String, String> {
    let mut f = BTreeMap::new();
    match kind {
        "ConfigMap" => {
            for (k, v) in obj["data"].as_object().into_iter().flatten() {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                v.as_str().unwrap_or_default().hash(&mut h);
                f.insert(format!("chave {k}"), format!("hash {:016x}", h.finish()));
            }
        }
        "HorizontalPodAutoscaler" => {
            f.insert("min/max".into(), format!("{}..{}", obj["spec"]["minReplicas"], obj["spec"]["maxReplicas"]));
            f.insert("métricas".into(), obj["spec"]["metrics"].to_string());
        }
        _ => {
            if kind != "DaemonSet" {
                f.insert("réplicas".into(), obj["spec"]["replicas"].to_string());
            }
            for c in obj["spec"]["template"]["spec"]["containers"].as_array().into_iter().flatten() {
                let n = c["name"].as_str().unwrap_or("?");
                f.insert(format!("imagem[{n}]"), s(c, &["image"]).to_string());
                f.insert(format!("requests[{n}]"), c["resources"]["requests"].to_string());
                f.insert(format!("limits[{n}]"), c["resources"]["limits"].to_string());
            }
        }
    }
    f
}

pub const COMPARE_RESOURCES: &[(&str, &str)] = &[
    ("deployments", "Deployment"),
    ("statefulsets", "StatefulSet"),
    ("daemonsets", "DaemonSet"),
    ("horizontalpodautoscalers", "HorizontalPodAutoscaler"),
    ("configmaps", "ConfigMap"),
];

/// Índice `Kind ns/nome` → campos, de um snapshot.
fn index(snap: &Snapshot, namespaces: &[String]) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut idx = BTreeMap::new();
    for (r, kind) in COMPARE_RESOURCES {
        for obj in snap.list(r) {
            let (ns, name) = ns_name(obj);
            let wanted = if namespaces.is_empty() { !is_system_ns(&ns) } else { namespaces.contains(&ns) };
            // kube-root-ca.crt existe em todo namespace e difere por cluster.
            if !wanted || (*kind == "ConfigMap" && name == "kube-root-ca.crt") {
                continue;
            }
            idx.insert(format!("{kind} {ns}/{name}"), fingerprint(kind, obj));
        }
    }
    idx
}

pub fn compare_snapshots(ctx_a: &str, a: &Snapshot, ctx_b: &str, b: &Snapshot, namespaces: &[String], erros: Vec<String>) -> Comparison {
    let (ia, ib) = (index(a, namespaces), index(b, namespaces));
    let so_em_a = ia.keys().filter(|k| !ib.contains_key(*k)).cloned().collect();
    let so_em_b = ib.keys().filter(|k| !ia.contains_key(*k)).cloned().collect();
    let mut diferencas = Vec::new();
    for (k, fa) in &ia {
        let Some(fb) = ib.get(k) else { continue };
        let fields: BTreeSet<&String> = fa.keys().chain(fb.keys()).collect();
        for field in fields {
            let (va, vb) = (fa.get(field).cloned().unwrap_or_else(|| "(ausente)".into()), fb.get(field).cloned().unwrap_or_else(|| "(ausente)".into()));
            if va != vb {
                diferencas.push(Difference { recurso: k.clone(), campo: field.clone(), a: va, b: vb });
            }
        }
    }
    Comparison { contexto_a: ctx_a.into(), contexto_b: ctx_b.into(), so_em_a, so_em_b, diferencas, erros }
}

pub fn compare(ctx_a: &str, ctx_b: &str, namespaces: &[String]) -> Result<Comparison, String> {
    let program = kube::kubectl()?;
    kube::require_context(&program, ctx_a)?;
    kube::require_context(&program, ctx_b)?;
    let fetch = |ctx: String| {
        let program = program.clone();
        thread::spawn(move || {
            let mut snap = Snapshot::default();
            let mut errs = Vec::new();
            for (r, _) in COMPARE_RESOURCES {
                match kube::run(&program, &["--context", &ctx, "get", r, "-A", "-o", "json", "--request-timeout=40s"], kube::TIMEOUT)
                    .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()))
                {
                    Ok(v) => {
                        snap.items.insert(r.to_string(), v["items"].as_array().cloned().unwrap_or_default());
                    }
                    Err(e) => errs.push(format!("{ctx}: {e}")),
                }
            }
            (snap, errs)
        })
    };
    let (ha, hb) = (fetch(ctx_a.to_string()), fetch(ctx_b.to_string()));
    let (sa, mut ea) = ha.join().map_err(|_| "leitura do contexto A falhou")?;
    let (sb, eb) = hb.join().map_err(|_| "leitura do contexto B falhou")?;
    ea.extend(eb);
    Ok(compare_snapshots(ctx_a, &sa, ctx_b, &sb, namespaces, ea))
}

pub fn parse_checks(v: &Value) -> Result<Vec<String>, String> {
    match v.as_array() {
        None => Ok(CHECKS.iter().map(|c| c.to_string()).collect()),
        Some(list) => {
            let mut out = Vec::new();
            for c in list {
                let c = c.as_str().ok_or("checks deve ser uma lista de nomes")?;
                if !CHECKS.contains(&c) {
                    return Err(format!("verificação '{c}' não existe; use: {}", CHECKS.join(", ")));
                }
                out.push(c.to_string());
            }
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: u64 = 1_792_108_800; // 2026-10-16T00:00:00Z

    fn opts() -> Options {
        Options { include_system: false, now: NOW }
    }

    fn snap(items: &[(&str, Value)]) -> Snapshot {
        let mut s = Snapshot::default();
        for (r, v) in items {
            s.items.insert(r.to_string(), v.as_array().unwrap().clone());
        }
        s
    }

    fn titles(f: &[Finding]) -> Vec<(Severity, &str, &str)> {
        f.iter().map(|f| (f.severidade, f.titulo.as_str(), f.recurso.as_str())).collect()
    }

    fn deploy(ns: &str, name: &str, replicas: i64, available: i64, container: Value) -> Value {
        json!({
            "metadata": { "namespace": ns, "name": name },
            "spec": { "replicas": replicas, "template": { "metadata": { "labels": { "app": name } }, "spec": { "containers": [container] } } },
            "status": { "availableReplicas": available }
        })
    }

    fn good_container() -> Value {
        json!({ "name": "app", "image": "reg/app:1.2.3",
                "resources": { "requests": { "cpu": "100m", "memory": "128Mi" }, "limits": { "memory": "256Mi" } },
                "securityContext": { "runAsNonRoot": true, "allowPrivilegeEscalation": false } })
    }

    fn pod(ns: &str, name: &str, owner_rs: Option<&str>, node: &str, status: Value) -> Value {
        let mut p = json!({
            "metadata": { "namespace": ns, "name": name, "creationTimestamp": "2026-10-15T00:00:00Z" },
            "spec": { "nodeName": node, "containers": [good_container()] },
            "status": status
        });
        if let Some(rs) = owner_rs {
            p["metadata"]["ownerReferences"] = json!([{ "kind": "ReplicaSet", "name": rs }]);
        }
        p
    }

    #[test]
    fn quantidades_de_cpu_e_memoria() {
        assert_eq!(cpu_milli("250m"), Some(250.0));
        assert_eq!(cpu_milli("0.5"), Some(500.0));
        assert_eq!(cpu_milli("2"), Some(2000.0));
        assert_eq!(cpu_milli("1500000n"), Some(1.5));
        assert_eq!(mem_bytes("128Mi"), Some(134_217_728.0));
        assert_eq!(mem_bytes("1G"), Some(1e9));
        assert_eq!(mem_bytes("1e3"), Some(1000.0));
        assert_eq!(mem_bytes("abc"), None);
        let top = parse_top("app web-1 3m 45Mi\nkube-system coredns-x 2m 12Mi\nlixo\n");
        assert_eq!(top[&("app".into(), "web-1".into())], (3.0, 45.0 * 1048576.0));
        assert_eq!(top.len(), 2);
    }

    #[test]
    fn pods_com_problema_e_nos() {
        let s = snap(&[
            ("pods", json!([
                pod("app", "web-1", Some("web-5d9f"), "n1", json!({ "phase": "Running", "containerStatuses": [
                    { "name": "app", "restartCount": 7, "state": { "waiting": { "reason": "CrashLoopBackOff" } } }] })),
                pod("app", "api-1", None, "n1", json!({ "phase": "Running", "containerStatuses": [
                    { "name": "app", "restartCount": 1, "state": { "running": {} }, "lastState": { "terminated": { "reason": "OOMKilled" } } }] })),
                pod("app", "job-1", None, "", json!({ "phase": "Pending", "conditions": [
                    { "type": "PodScheduled", "status": "False", "message": "0/1 nodes: Insufficient memory" }] })),
                pod("app", "ok-1", None, "n1", json!({ "phase": "Running", "containerStatuses": [{ "name": "app", "restartCount": 0, "state": { "running": {} } }] })),
            ])),
            ("nodes", json!([
                { "metadata": { "name": "n1" }, "status": { "conditions": [{ "type": "Ready", "status": "True" }, { "type": "DiskPressure", "status": "True", "message": "disco 92%" }] } },
                { "metadata": { "name": "n2" }, "status": { "conditions": [{ "type": "Ready", "status": "Unknown", "message": "kubelet parou" }] } },
            ])),
        ]);
        let f = check_pods(&s, opts());
        let t = titles(&f);
        assert!(t.contains(&(Severity::P1, "CrashLoopBackOff", "Deployment app/web")), "{t:?}");
        assert!(t.contains(&(Severity::P1, "OOMKilled", "Pod app/api-1")), "{t:?}");
        assert!(t.contains(&(Severity::P1, "Pending", "Pod app/job-1")), "{t:?}");
        assert!(t.contains(&(Severity::P0, "Nó não pronto", "Node n2")), "{t:?}");
        assert!(t.contains(&(Severity::P1, "DiskPressure", "Node n1")), "{t:?}");
        assert!(!t.iter().any(|x| x.2 == "Pod app/ok-1"), "{t:?}");
        assert!(f.iter().find(|x| x.titulo == "Pending").unwrap().evidencia.contains("Insufficient memory"));
        assert!(f.iter().find(|x| x.titulo == "CrashLoopBackOff").unwrap().evidencia.starts_with("web-1: 7 reinício"));
    }

    #[test]
    fn replicas_do_mesmo_workload_viram_um_achado_estavel() {
        let crash = || json!({ "phase": "Running", "containerStatuses": [{ "name": "app", "restartCount": 3, "state": { "waiting": { "reason": "CrashLoopBackOff" } } }] });
        let s = snap(&[("pods", json!([
            pod("app", "web-5d9f-a", Some("web-5d9f"), "n1", crash()),
            pod("app", "web-5d9f-b", Some("web-5d9f"), "n1", crash()),
            pod("app", "web-77aa-c", Some("web-77aa"), "n1", crash()),
        ]))]);
        let f = check_pods(&s, opts());
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].recurso, "Deployment app/web");
        assert_eq!(f[0].evidencia.matches("reinício").count(), 3, "{}", f[0].evidencia);
        // Pods novos (outro rollout) mantêm a mesma identidade entre rodadas.
        let s2 = snap(&[("pods", json!([pod("app", "web-9c1-z", Some("web-9c1"), "n1", crash())]))]);
        assert_eq!(check_pods(&s2, opts())[0].key(), f[0].key());
    }

    #[test]
    fn requests_ausentes_e_uso_real() {
        let bare = json!({ "name": "app", "image": "reg/app:1" });
        let mut s = snap(&[
            ("deployments", json!([deploy("app", "sem-req", 1, 1, bare), deploy("app", "web", 2, 2, good_container())])),
            ("pods", json!([pod("app", "web-5d9f-a", Some("web-5d9f"), "n1", json!({})), pod("app", "web-5d9f-b", Some("web-5d9f"), "n1", json!({}))])),
        ]);
        s.usage = Some(HashMap::from([
            (("app".into(), "web-5d9f-a".into()), (20.0, 100.0 * 1048576.0)),
            (("app".into(), "web-5d9f-b".into()), (30.0, 200.0 * 1048576.0)),
        ]));
        let f = check_resources(&s, opts());
        let t = titles(&f);
        assert!(t.contains(&(Severity::P2, "Sem requests/limits", "Deployment app/sem-req")), "{t:?}");
        // 200Mi em uso contra request de 128Mi: maior uso entre as réplicas.
        let over = f.iter().find(|x| x.titulo == "Memória acima do request").expect("memória");
        assert_eq!(over.recurso, "Deployment app/web");
        assert!(over.evidencia.contains("200Mi"), "{}", over.evidencia);
    }

    #[test]
    fn seguranca_dos_pods_e_sistema_fora_por_padrao() {
        let bad = json!({ "name": "app", "image": "nginx", "securityContext": { "privileged": true, "capabilities": { "add": ["NET_ADMIN"] } } });
        let mut d = deploy("app", "ruim", 1, 1, bad.clone());
        d["spec"]["template"]["spec"]["hostNetwork"] = json!(true);
        d["spec"]["template"]["spec"]["volumes"] = json!([{ "name": "docker", "hostPath": { "path": "/var/run/docker.sock" } }]);
        let s = snap(&[("deployments", json!([d, deploy("app", "bom", 2, 2, good_container()), deploy("kube-system", "sistema", 1, 1, bad)]))]);
        let f = check_security(&s, opts());
        let t = titles(&f);
        assert!(t.contains(&(Severity::P1, "Contêiner privilegiado", "Deployment app/ruim")), "{t:?}");
        assert!(t.contains(&(Severity::P1, "Acesso ao host", "Deployment app/ruim")), "{t:?}");
        assert!(t.contains(&(Severity::P2, "Imagem sem versão fixa", "Deployment app/ruim")), "{t:?}");
        let weak = f.iter().find(|x| x.titulo == "Contexto de segurança incompleto").unwrap();
        assert!(weak.evidencia.contains("root") && weak.evidencia.contains("docker.sock"), "{}", weak.evidencia);
        assert!(!t.iter().any(|x| x.2.contains("app/bom") || x.2.contains("kube-system")), "{t:?}");
        let all = check_security(&s, Options { include_system: true, now: NOW });
        assert!(all.iter().any(|x| x.recurso == "Deployment kube-system/sistema"));
    }

    #[test]
    fn rede_service_sem_endpoint_ingress_quebrado_e_namespace_sem_policy() {
        let s = snap(&[
            ("services", json!([
                { "metadata": { "namespace": "app", "name": "web" }, "spec": { "selector": { "app": "web" } } },
                { "metadata": { "namespace": "app", "name": "fantasma" }, "spec": { "selector": { "app": "nada" } } },
                { "metadata": { "namespace": "app", "name": "externo" }, "spec": { "type": "ExternalName" } },
            ])),
            ("endpointslices", json!([
                { "metadata": { "namespace": "app", "labels": { "kubernetes.io/service-name": "web" } }, "endpoints": [{ "conditions": { "ready": true } }] },
                { "metadata": { "namespace": "app", "labels": { "kubernetes.io/service-name": "fantasma" } }, "endpoints": [{ "conditions": { "ready": false } }] },
            ])),
            ("ingresses", json!([{ "metadata": { "namespace": "app", "name": "site" }, "spec": { "rules": [{ "http": { "paths": [
                { "backend": { "service": { "name": "web" } } }, { "backend": { "service": { "name": "sumiu" } } }] } }] } }])),
            ("networkpolicies", json!([{ "metadata": { "namespace": "seguro", "name": "deny" } }])),
            ("namespaces", json!([{ "metadata": { "name": "app" } }, { "metadata": { "name": "seguro" } }, { "metadata": { "name": "kube-system" } }, { "metadata": { "name": "default" } }])),
        ]);
        let f = check_network(&s, opts());
        let t = titles(&f);
        assert_eq!(t.iter().filter(|x| x.1.starts_with("Service")).count(), 1, "{t:?}");
        assert!(t.contains(&(Severity::P1, "Service sem pods (seletor não casa)", "Service app/fantasma")), "{t:?}");
        let ing = f.iter().find(|x| x.titulo.starts_with("Ingress")).unwrap();
        assert!(ing.evidencia.contains("sumiu") && !ing.evidencia.contains("web"), "{}", ing.evidencia);
        assert_eq!(f.iter().find(|x| x.titulo == "Namespaces sem NetworkPolicy").unwrap().evidencia, "app");
    }

    #[test]
    fn disponibilidade_replicas_pdb_e_concentracao() {
        let s = snap(&[
            ("deployments", json!([
                deploy("app", "unica", 1, 1, good_container()),
                deploy("app", "fora", 2, 0, good_container()),
                deploy("app", "junto", 2, 2, good_container()),
                deploy("app", "protegido", 3, 3, good_container()),
            ])),
            ("poddisruptionbudgets", json!([{ "metadata": { "namespace": "app" }, "spec": { "selector": { "matchLabels": { "app": "protegido" } } } }])),
            ("pods", json!([
                pod("app", "junto-5d-a", Some("junto-5d"), "n1", json!({ "conditions": [{ "type": "Ready", "status": "True" }] })),
                pod("app", "junto-5d-b", Some("junto-5d"), "n1", json!({ "conditions": [{ "type": "Ready", "status": "True" }] })),
            ])),
            ("nodes", json!([{ "metadata": { "name": "n1" } }, { "metadata": { "name": "n2" }, "spec": { "unschedulable": true } }])),
        ]);
        let t = titles(&check_availability(&s, opts()))
            .into_iter()
            .map(|(a, b, c)| (a, b.to_string(), c.to_string()))
            .collect::<Vec<_>>();
        let has = |sev, ti: &str, r: &str| t.contains(&(sev, ti.to_string(), r.to_string()));
        assert!(has(Severity::P2, "Réplica única", "Deployment app/unica"), "{t:?}");
        assert!(has(Severity::P0, "Nenhuma réplica disponível", "Deployment app/fora"), "{t:?}");
        assert!(has(Severity::P1, "Réplicas concentradas num nó", "Deployment app/junto"), "{t:?}");
        assert!(has(Severity::P2, "Sem PodDisruptionBudget", "Deployment app/junto"), "{t:?}");
        assert!(!has(Severity::P2, "Sem PodDisruptionBudget", "Deployment app/protegido"), "{t:?}");
        assert!(has(Severity::P2, "Nó isolado (cordon)", "Node n2"), "{t:?}");
    }

    #[test]
    fn certificados_por_prazo() {
        let cert = |name: &str, after: &str| json!({ "metadata": { "namespace": "app", "name": name }, "spec": { "dnsNames": ["x.empresa.com.br"] }, "status": { "notAfter": after, "conditions": [{ "type": "Ready", "status": "True" }] } });
        let s = snap(&[("certificates.cert-manager.io", json!([
            cert("vencido", "2026-10-01T00:00:00Z"),
            cert("dez-dias", "2026-10-26T00:00:00Z"),
            cert("vinte", "2026-11-05T00:00:00Z"),
            cert("quarenta", "2026-11-25T00:00:00Z"),
            cert("longe", "2027-04-22T00:00:00Z"),
        ]))]);
        let f = check_certificates(&s, opts());
        let t = titles(&f);
        assert!(t.contains(&(Severity::P0, "Certificado vencido", "Certificate app/vencido")), "{t:?}");
        assert!(t.contains(&(Severity::P0, "Certificado perto de vencer", "Certificate app/dez-dias")), "{t:?}");
        assert!(t.contains(&(Severity::P1, "Certificado perto de vencer", "Certificate app/vinte")), "{t:?}");
        assert!(t.contains(&(Severity::P2, "Certificado perto de vencer", "Certificate app/quarenta")), "{t:?}");
        assert_eq!(t.len(), 4);
    }

    #[test]
    fn comparacao_entre_contextos() {
        let mut web_b = deploy("app", "web", 3, 3, good_container());
        web_b["spec"]["template"]["spec"]["containers"][0]["image"] = json!("reg/app:1.2.4");
        let cm = |v: &str| json!({ "metadata": { "namespace": "app", "name": "cfg" }, "data": { "URL": v, "MODO": "x" } });
        let a = snap(&[
            ("deployments", json!([deploy("app", "web", 2, 2, good_container()), deploy("app", "so-prod", 1, 1, good_container())])),
            ("configmaps", json!([cm("https://prod"), { "metadata": { "namespace": "app", "name": "kube-root-ca.crt" }, "data": { "ca.crt": "A" } }])),
        ]);
        let b = snap(&[
            ("deployments", json!([web_b])),
            ("configmaps", json!([cm("https://hml"), { "metadata": { "namespace": "app", "name": "kube-root-ca.crt" }, "data": { "ca.crt": "B" } }])),
        ]);
        let c = compare_snapshots("prod", &a, "hml", &b, &[], vec![]);
        assert_eq!(c.so_em_a, ["Deployment app/so-prod"]);
        assert!(c.so_em_b.is_empty());
        let campos: Vec<(&str, &str)> = c.diferencas.iter().map(|d| (d.recurso.as_str(), d.campo.as_str())).collect();
        assert!(campos.contains(&("Deployment app/web", "réplicas")), "{campos:?}");
        assert!(campos.contains(&("Deployment app/web", "imagem[app]")), "{campos:?}");
        assert!(campos.contains(&("ConfigMap app/cfg", "chave URL")), "{campos:?}");
        assert!(!campos.iter().any(|(r, _)| r.contains("kube-root-ca")), "{campos:?}");
        // O valor do ConfigMap não aparece, só o hash.
        assert!(!c.diferencas.iter().any(|d| d.a.contains("https://")));
    }

    #[test]
    fn verificacoes_pedidas_sao_validadas() {
        assert_eq!(parse_checks(&Value::Null).unwrap().len(), CHECKS.len());
        assert_eq!(parse_checks(&json!(["pods", "rede"])).unwrap(), ["pods", "rede"]);
        assert!(parse_checks(&json!(["secrets"])).unwrap_err().contains("não existe"));
        // Nenhuma verificação lê Secrets.
        assert!(CHECKS.iter().all(|c| !resources_for(c).iter().any(|r| r.contains("secret"))));
    }

    #[test]
    fn relatorio_ordena_por_severidade_e_resume() {
        let s = snap(&[("deployments", json!([deploy("app", "fora", 2, 0, good_container()), deploy("app", "unica", 1, 1, good_container())]))]);
        let r = build_report("ctx", "DEV", &["disponibilidade".into()], &s, opts(), vec![], vec![]);
        assert_eq!(r.achados[0].severidade, Severity::P0);
        assert_eq!(r.resumo["P0"], 1);
        assert_eq!(r.gerado_em, "2026-10-16T00:00:00Z");
    }

    #[test]
    fn no_sem_folga_por_requests() {
        let p = |name: &str, node: &str, cpu: &str, mem: &str| {
            json!({ "metadata": { "namespace": "app", "name": name }, "status": { "phase": "Running" },
                    "spec": { "nodeName": node, "containers": [{ "name": "a", "resources": { "requests": { "cpu": cpu, "memory": mem } } }] } })
        };
        let s = snap(&[
            ("nodes", json!([
                { "metadata": { "name": "cheio" }, "status": { "allocatable": { "cpu": "2", "memory": "4Gi" } } },
                { "metadata": { "name": "quase" }, "status": { "allocatable": { "cpu": "2", "memory": "4Gi" } } },
                { "metadata": { "name": "livre" }, "status": { "allocatable": { "cpu": "2", "memory": "4Gi" } } },
            ])),
            ("pods", json!([
                p("a", "cheio", "1900m", "1Gi"),
                p("b", "quase", "100m", "3400Mi"),
                p("c", "livre", "100m", "100Mi"),
                { "metadata": { "namespace": "app", "name": "fim" }, "status": { "phase": "Succeeded" },
                  "spec": { "nodeName": "livre", "containers": [{ "name": "a", "resources": { "requests": { "cpu": "2" } } }] } },
            ])),
        ]);
        let f = check_node_slack(&s);
        let t = titles(&f);
        assert_eq!(t, [(Severity::P1, "Nó sem folga para agendar", "Node cheio"), (Severity::P2, "Nó sem folga para agendar", "Node quase")]);
    }

    #[test]
    fn eventos_warning_recentes_agrupados_pelo_workload() {
        let ev = |reason: &str, obj: Value, when: &str, count: i64| {
            json!({ "type": "Warning", "reason": reason, "message": format!("msg {reason}"), "involvedObject": obj, "lastTimestamp": when, "count": count })
        };
        let pod_obj = |n: &str| json!({ "kind": "Pod", "namespace": "app", "name": n });
        let s = snap(&[
            ("pods", json!([pod("app", "web-5d-a", Some("web-5d"), "n1", json!({})), pod("app", "web-5d-b", Some("web-5d"), "n1", json!({}))])),
            ("events", json!([
                ev("FailedScheduling", pod_obj("web-5d-a"), "2026-10-15T23:50:00Z", 3),
                ev("FailedScheduling", pod_obj("web-5d-b"), "2026-10-15T23:55:00Z", 2),
                ev("Unhealthy", pod_obj("web-5d-a"), "2026-10-15T23:58:00Z", 1),
                ev("FailedMount", pod_obj("web-5d-a"), "2026-10-15T20:00:00Z", 9),
                { "type": "Normal", "reason": "Pulled", "involvedObject": pod_obj("web-5d-a"), "lastTimestamp": "2026-10-15T23:59:00Z" },
            ])),
        ]);
        let f = check_events(&s, opts());
        let t = titles(&f);
        assert_eq!(t, [(Severity::P1, "Evento FailedScheduling", "Deployment app/web"), (Severity::P2, "Evento Unhealthy", "Deployment app/web")]);
        assert!(f[0].evidencia.starts_with("5× na última hora: msg FailedScheduling"), "{}", f[0].evidencia);
    }

    #[test]
    fn evento_de_pod_que_ja_sumiu_vai_para_o_deployment_pelo_nome() {
        assert_eq!(owner_of_pod_name("php-worker-cd4c599fb-fpd5n"), Some(("Deployment", "php-worker")));
        assert_eq!(owner_of_pod_name("opensearch-dashboards-55c6749977-dvpm5"), Some(("Deployment", "opensearch-dashboards")));
        assert_eq!(owner_of_pod_name("backup-29869544-hlwnv"), Some(("CronJob", "backup")), "execução de CronJob");
        assert_eq!(owner_of_pod_name("app-rabbitmq-0"), None, "StatefulSet: nome estável, fica como está");
        assert_eq!(owner_of_pod_name("web"), None);
        let ev = json!({ "type": "Warning", "reason": "Unhealthy", "message": "m", "lastTimestamp": "2026-10-15T23:50:00Z",
            "involvedObject": { "kind": "Pod", "namespace": "php-worker", "name": "php-worker-cd4c599fb-fpd5n" } });
        let s = snap(&[("events", json!([ev])), ("pods", json!([]))]);
        assert_eq!(check_events(&s, opts())[0].recurso, "Deployment php-worker/php-worker");
    }

    #[test]
    fn eventos_de_execucoes_de_cronjob_viram_um_achado_do_cronjob() {
        let ev = |kind: &str, name: &str| json!({ "type": "Warning", "reason": "BackoffLimitExceeded", "message": "m",
            "involvedObject": { "kind": kind, "namespace": "app", "name": name }, "lastTimestamp": "2026-10-15T23:50:00Z", "count": 1 });
        let s = snap(&[
            ("jobs", json!([{ "metadata": { "namespace": "app", "name": "backup-29869544", "ownerReferences": [{ "kind": "CronJob", "name": "backup" }] } }])),
            ("pods", json!([{ "metadata": { "namespace": "app", "name": "backup-29869544-x", "ownerReferences": [{ "kind": "Job", "name": "backup-29869544" }] } }])),
            ("events", json!([
                ev("Job", "backup-29869544"),
                ev("Job", "backup-29869543"),       // Job já apagado: pelo padrão do nome
                ev("Pod", "backup-29869544-x"),
                ev("Job", "manual-1"),              // Job avulso continua pelo nome
            ])),
        ]);
        let f = check_events(&s, opts());
        let t = titles(&f);
        assert_eq!(t, [(Severity::P2, "Evento BackoffLimitExceeded", "CronJob app/backup"), (Severity::P2, "Evento BackoffLimitExceeded", "Job app/manual-1")]);
        assert!(f[0].evidencia.starts_with("3×"), "{}", f[0].evidencia);
    }

    /// Formato real do HML (2026-10-16, nomes reais de componentes públicos):
    /// o operador do OpenSearch trocou `opster.io/*` por `opensearch.org/*`.
    #[test]
    fn service_com_rotulo_trocado_de_prefixo_e_apontado() {
        let svc = |name: &str, sel: Value| json!({ "metadata": { "namespace": "opensearch", "name": name }, "spec": { "selector": sel } });
        let s = snap(&[
            ("services", json!([
                svc("opensearch-client", json!({ "opster.io/opensearch-cluster": "opensearch", "opster.io/opensearch-nodepool": "data" })),
                svc("sobra", json!({ "app.kubernetes.io/instance": "release-antigo" })),
                svc("fora", json!({ "app": "busca" })),
            ])),
            ("endpointslices", json!([])),
            ("pods", json!([
                { "metadata": { "namespace": "opensearch", "name": "opensearch-data-0",
                    "labels": { "opensearch.org/opensearch-cluster": "opensearch", "opensearch.org/opensearch-nodepool": "data" } } },
                { "metadata": { "namespace": "opensearch", "name": "busca-1", "labels": { "app": "busca" } } },
            ])),
        ]);
        let f = check_network(&s, opts());
        let get = |r: &str| f.iter().find(|x| x.recurso == r).unwrap_or_else(|| panic!("{r}: {f:?}"));
        let client = get("Service opensearch/opensearch-client");
        assert_eq!(client.titulo, "Service sem pods (seletor não casa)");
        assert!(client.evidencia.contains("opensearch.org/opensearch-cluster=opensearch (o seletor usa opster.io/opensearch-cluster)"), "{}", client.evidencia);
        assert!(client.recomendacao.contains("mudou de prefixo"));
        assert!(get("Service opensearch/sobra").recomendacao.starts_with("Service órfão"));
        assert_eq!(get("Service opensearch/fora").titulo, "Service com pods não prontos");
    }

    #[test]
    fn achado_de_recurso_do_argo_cd_diz_onde_corrigir() {
        let s = snap(&[
            ("applications.argoproj.io", json!([{ "metadata": { "name": "opensearch-hml" },
                "spec": { "source": { "repoURL": "https://github.com/org/deploy", "path": "kubernetes/helm/opensearch" },
                          "syncPolicy": { "automated": { "selfHeal": true, "prune": true } } } }])),
            ("services", json!([
                { "kind": "Service", "metadata": { "namespace": "opensearch", "name": "opensearch-client",
                    "annotations": { "argocd.argoproj.io/tracking-id": "opensearch-hml:/Service:opensearch/opensearch-client" } } },
                { "kind": "Service", "metadata": { "namespace": "opensearch", "name": "manual" } },
                { "kind": "Service", "metadata": { "namespace": "rabbitmq", "name": "rabbitmq-hml",
                    "annotations": { "argocd.argoproj.io/tracking-id": "rabbitmq-hml:/Service:rabbitmq/rabbitmq-hml" } } },
            ])),
        ]);
        let mut f = vec![
            finding(Severity::P1, "rede.t", "t", "Service opensearch/opensearch-client".into(), "e".into(), "r"),
            finding(Severity::P1, "rede.t", "t", "Service opensearch/manual".into(), "e".into(), "r"),
            finding(Severity::P1, "rede.t", "t", "Service rabbitmq/rabbitmq-hml".into(), "e".into(), "r"),
        ];
        annotate_gitops(&mut f, &s);
        let o = f[0].origem.as_deref().unwrap();
        assert!(o.contains("`opensearch-hml`") && o.contains("kubernetes/helm/opensearch") && o.contains("selfHeal ligado"), "{o}");
        assert_eq!(f[1].origem, None);
        // Formato real do HML: marca de um app do Argo CD que foi apagado.
        assert!(f[2].origem.as_deref().unwrap().contains("`rabbitmq-hml`, que não existe mais"), "{:?}", f[2].origem);
    }

    /// Formatos reais do HML (F11), com valores trocados: senha num script
    /// de CronJob e chave JWT no env de um Deployment.
    #[test]
    fn credencial_em_texto_puro_e_apontada_sem_mostrar_o_valor() {
        let cj = json!({ "metadata": { "namespace": "opensearch", "name": "limpeza" }, "spec": { "jobTemplate": { "spec": { "template": { "spec": {
            "containers": [{ "name": "curl", "image": "curl:8.10.1", "command": ["sh", "-c"],
                             "args": ["curl -k -u admin:SENHA-FALSA-123 -X DELETE https://opensearch:9200/logs-velhos"] }] } } } } } });
        let mut dep = deploy("notificacoes", "notificacoes", 1, 1, good_container());
        dep["spec"]["template"]["spec"]["containers"][0]["env"] = json!([
            { "name": "PUBLISHER_JWT_KEY", "value": "chave-falsa" },
            { "name": "DB_PASSWORD", "valueFrom": { "secretKeyRef": { "name": "db", "key": "senha" } } },
            { "name": "LOG_LEVEL", "value": "info" },
            { "name": "API_TOKEN", "value": "$(TOKEN_DO_SECRET)" },
        ]);
        // Formato real do CronJob do HML: a senha numa variável do script.
        let cj_var = json!({ "metadata": { "namespace": "opensearch", "name": "mensal" }, "spec": { "jobTemplate": { "spec": { "template": { "spec": {
            "containers": [{ "name": "c", "image": "i:1", "command": ["/bin/sh"],
                             "args": ["-c", "echo inicio
OPENSEARCH_URL=\"https://opensearch:9200\"
OPENSEARCH_AUTH=\"admin:SENHA-FALSA-9\"
curl -s -k -u \"$OPENSEARCH_AUTH\" \"$OPENSEARCH_URL/_cat/indices\""] }] } } } } } });
        // Falsos positivos reais do HML: liga/desliga e contagens.
        let mut flags = deploy("rabbitmq", "app-rabbitmq", 1, 1, good_container());
        flags["spec"]["template"]["spec"]["containers"][0]["env"] = json!([
            { "name": "RABBITMQ_SECURE_PASSWORD", "value": "yes" },
            { "name": "PRECOMPRESS_DEFAULT_MIN_TOKENS", "value": "4000" },
        ]);
        let ok = json!({ "metadata": { "namespace": "x", "name": "ok" }, "spec": { "jobTemplate": { "spec": { "template": { "spec": {
            "containers": [{ "name": "c", "image": "i:1", "command": ["sh", "-c", "curl -u \"$USER:$PASS\" https://x; echo password=$SENHA"] }] } } } } } });
        let s = snap(&[("cronjobs", json!([cj, ok, cj_var])), ("deployments", json!([dep, flags]))]);
        let f = check_security(&s, opts());
        let creds: Vec<&Finding> = f.iter().filter(|x| x.titulo == "Credencial em texto puro").collect();
        assert_eq!(creds.len(), 3, "{creds:?}");
        assert!(creds.iter().any(|x| x.recurso == "CronJob opensearch/mensal"), "senha em variável do script");
        assert!(!creds.iter().any(|x| x.recurso.contains("app-rabbitmq")), "yes/4000 não são segredos");
        let by = |r: &str| creds.iter().find(|x| x.recurso == r).unwrap_or_else(|| panic!("{r}"));
        assert!(by("CronJob opensearch/limpeza").evidencia.contains("curl -u"), "{:?}", by("CronJob opensearch/limpeza"));
        let m = by("Deployment notificacoes/notificacoes");
        assert!(m.evidencia.contains("env PUBLISHER_JWT_KEY") && !m.evidencia.contains("DB_PASSWORD") && !m.evidencia.contains("API_TOKEN"), "{}", m.evidencia);
        // O valor nunca aparece no achado.
        for x in &creds {
            assert!(!x.evidencia.contains("SENHA-FALSA") && !x.evidencia.contains("chave-falsa") && !x.evidencia.contains("SENHA-FALSA-9"), "{}", x.evidencia);
        }
    }

    #[test]
    fn pvc_perdido_ou_pendente() {
        let pvc = |name: &str, phase: &str| json!({ "metadata": { "namespace": "db", "name": name, "creationTimestamp": "2026-10-15T00:00:00Z" },
                                                  "spec": { "storageClassName": "managed-premium" }, "status": { "phase": phase } });
        let s = snap(&[("persistentvolumeclaims", json!([pvc("a", "Lost"), pvc("b", "Pending"), pvc("c", "Bound")]))]);
        let f = check_storage(&s, opts());
        let t = titles(&f);
        assert_eq!(t, [(Severity::P0, "Volume perdido", "PersistentVolumeClaim db/a"), (Severity::P1, "Volume pendente", "PersistentVolumeClaim db/b")]);
    }

    #[test]
    fn hpa_no_maximo_e_sem_metrica() {
        let s = snap(&[("horizontalpodautoscalers", json!([
            { "metadata": { "namespace": "app", "name": "web" }, "spec": { "maxReplicas": 10 }, "status": { "currentReplicas": 10 } },
            { "metadata": { "namespace": "app", "name": "api" }, "spec": { "maxReplicas": 10 }, "status": { "currentReplicas": 2,
              "conditions": [{ "type": "ScalingActive", "status": "False", "reason": "FailedGetResourceMetric", "message": "sem métrica" }] } },
            { "metadata": { "namespace": "app", "name": "ok" }, "spec": { "maxReplicas": 10 }, "status": { "currentReplicas": 3 } },
        ]))]);
        let f = check_scaling(&s, opts());
        let t = titles(&f);
        assert_eq!(t, [(Severity::P1, "HPA no máximo", "HorizontalPodAutoscaler app/web"), (Severity::P1, "HPA não consegue escalar", "HorizontalPodAutoscaler app/api")]);
    }

    #[test]
    fn cronjob_com_ultima_execucao_falha_e_suspenso() {
        let job = |name: &str, cj: Option<&str>, when: &str, failed: bool| {
            let mut j = json!({ "metadata": { "namespace": "app", "name": name, "creationTimestamp": when }, "status": {} });
            if let Some(c) = cj {
                j["metadata"]["ownerReferences"] = json!([{ "kind": "CronJob", "name": c }]);
            }
            if failed {
                j["status"]["conditions"] = json!([{ "type": "Failed", "status": "True", "message": "BackoffLimitExceeded" }]);
            }
            j
        };
        let s = snap(&[
            ("cronjobs", json!([
                { "metadata": { "namespace": "app", "name": "backup" }, "spec": {} },
                { "metadata": { "namespace": "app", "name": "limpeza" }, "spec": { "suspend": true } },
                { "metadata": { "namespace": "app", "name": "recuperou" }, "spec": {} },
            ])),
            ("jobs", json!([
                job("backup-1", Some("backup"), "2026-10-15T01:00:00Z", false),
                job("backup-2", Some("backup"), "2026-10-15T02:00:00Z", true),
                job("recuperou-1", Some("recuperou"), "2026-10-15T01:00:00Z", true),
                job("recuperou-2", Some("recuperou"), "2026-10-15T02:00:00Z", false),
                job("manual", None, "2026-10-15T02:00:00Z", true),
            ])),
        ]);
        let f = check_jobs(&s, opts());
        let t = titles(&f);
        assert!(t.contains(&(Severity::P1, "Última execução falhou", "CronJob app/backup")), "{t:?}");
        assert!(t.contains(&(Severity::P2, "CronJob suspenso", "CronJob app/limpeza")), "{t:?}");
        assert!(t.contains(&(Severity::P2, "Job falhou", "Job app/manual")), "{t:?}");
        assert!(!t.iter().any(|x| x.2 == "CronJob app/recuperou"), "{t:?}");
    }
    // --- Regra estável, recursos opcionais e verificações novas (2026-10-17) ---

    fn svc(ns: &str, name: &str, app: &str, port: &str) -> Value {
        json!({ "metadata": { "namespace": ns, "name": name, "labels": { "app": app } }, "spec": { "selector": { "app": app }, "ports": [{ "name": port, "port": 80 }] } })
    }

    fn slice(ns: &str, svc: &str, ready: bool) -> Value {
        json!({ "metadata": { "namespace": ns, "labels": { "kubernetes.io/service-name": svc } }, "endpoints": [{ "conditions": { "ready": ready } }] })
    }

    #[test]
    fn todo_achado_tem_regra_com_o_prefixo_da_verificacao() {
        let s = snap(&[
            ("deployments", json!([deploy("app", "web", 2, 0, json!({ "name": "app", "image": "x:latest" }))])),
            ("pods", json!([pod("app", "web-abc123-x1y2z", Some("web-abc123"), "n1", json!({ "phase": "Running", "containerStatuses": [{ "name": "app", "restartCount": 30, "state": { "waiting": { "reason": "CrashLoopBackOff" } } }] }))])),
            ("nodes", json!([{ "metadata": { "name": "n1" }, "status": { "conditions": [{ "type": "MemoryPressure", "status": "True" }] } }])),
        ]);
        let checks: Vec<String> = CHECKS.iter().map(|c| c.to_string()).collect();
        let r = build_report("ctx", "DEV", &checks, &s, opts(), vec![], vec![]);
        assert!(r.achados.len() >= 5, "{:?}", titles(&r.achados));
        for f in &r.achados {
            assert!(f.regra.starts_with(&format!("{}.", f.verificacao)), "regra {} × verificação {}", f.regra, f.verificacao);
            assert!(!f.regra.contains(' '), "regra sem espaço: {}", f.regra);
        }
        let regras: Vec<&str> = r.achados.iter().map(|f| f.regra.as_str()).collect();
        assert!(regras.contains(&"pods.crashloopbackoff") && regras.contains(&"pods.no-memorypressure"), "{regras:?}");
        // 0 de 2 (P0) e depois 1 de 2 (P1) são a mesma regra: a comparação diz "melhorou".
        let p0 = check_availability(&s, opts()).into_iter().find(|f| f.severidade == Severity::P0).unwrap();
        let s1 = snap(&[("deployments", json!([deploy("app", "web", 2, 1, good_container())]))]);
        let p1 = check_availability(&s1, opts()).into_iter().find(|f| f.recurso == "Deployment app/web" && f.severidade == Severity::P1).unwrap();
        assert_eq!((p0.key(), p0.regra.as_str()), (p1.key(), "disponibilidade.replicas"));
    }

    #[test]
    fn recurso_opcional_sem_permissao_deixa_so_a_verificacao_parcial() {
        let mut s = snap(&[("pods", json!([])), ("nodes", json!([]))]);
        s.unread.insert("rolebindings".into(), "kubectl get rolebindings: Error from server (Forbidden)".into());
        s.absent.insert("ingressroutes.traefik.io".into());
        s.absent.insert("ingressroutes.traefik.containo.us".into());
        s.absent.insert(SCALED_OBJECTS.into());
        let checks: Vec<String> = ["pods", "rbac", "trafego", "escala"].iter().map(|c| c.to_string()).collect();
        let r = build_report("ctx", "HML", &checks, &s, opts(), vec![], vec![]);
        assert!(r.erros.is_empty(), "opcional não vira erro: {:?}", r.erros);
        assert_eq!(r.parciais, ["rbac"]);
        let obs = r.observacoes.join("\n");
        assert!(obs.contains("rolebindings não lido") && obs.contains("verificação rbac ficou parcial") && obs.contains("colmeia-leitura.yaml"), "{obs}");
        assert!(obs.contains("Traefik (IngressRoute) não encontrado") && obs.contains("KEDA não encontrado"), "{obs}");
        // Só um dos dois grupos do Traefik ausente: não há nota.
        s.absent.remove("ingressroutes.traefik.io");
        let r = build_report("ctx", "HML", &checks, &s, opts(), vec![], vec![]);
        assert!(!r.observacoes.join("\n").contains("Traefik"), "{:?}", r.observacoes);
        assert!(OPTIONAL.iter().all(|o| CHECKS.iter().any(|c| resources_for(c).contains(o))), "todo opcional pertence a uma verificação");
        assert!(!CHECKS.iter().any(|c| resources_for(c).iter().any(|r| r.contains("secret"))), "Secrets nunca");
    }

    #[test]
    fn ingressroute_do_traefik_sem_service_ou_sem_pod_pronto() {
        let route = |name: &str, services: Value| json!({ "metadata": { "namespace": "app", "name": name }, "spec": { "routes": [{ "match": "Host(`app.empresa.com.br`)", "services": services }] } });
        let s = snap(&[
            ("services", json!([svc("app", "web", "web", "http"), svc("app", "api", "api", "http"), svc("outro", "docs", "docs", "http")])),
            ("endpointslices", json!([slice("app", "web", true), slice("app", "api", false), slice("outro", "docs", true)])),
            ("ingressroutes.traefik.io", json!([
                route("ok", json!([{ "name": "web", "port": 80 }, { "name": "docs", "namespace": "outro", "port": 80 }, { "name": "lb", "kind": "TraefikService" }])),
                route("quebrada", json!([{ "name": "sumiu", "port": 80 }, { "name": "api", "port": 80 }])),
            ])),
            ("ingressroutes.traefik.containo.us", json!([route("v2", json!([{ "name": "docs", "port": 80 }]))])),
        ]);
        let f = check_traffic(&s, opts());
        let t = titles(&f);
        assert_eq!(f.len(), 3, "{t:?}");
        assert!(t.contains(&(Severity::P1, "IngressRoute aponta para Service inexistente", "IngressRoute app/quebrada")), "{t:?}");
        assert!(t.contains(&(Severity::P1, "IngressRoute aponta para Service sem pod pronto", "IngressRoute app/quebrada")), "{t:?}");
        // v2 (containo.us) também é lida; `docs` sem namespace procura em app.
        assert!(f.iter().any(|x| x.recurso == "IngressRoute app/v2" && x.evidencia.contains("docs")), "{t:?}");
        assert!(f.iter().find(|x| x.regra == "trafego.ingressroute-service-inexistente").unwrap().evidencia.contains("Host(`app.empresa.com.br`)"));
    }

    #[test]
    fn servicemonitor_sem_alvo_ou_com_porta_errada() {
        let mon = |name: &str, sel: &str, port: &str, nss: Value| {
            json!({
                "metadata": { "namespace": "monitoring", "name": name },
                "spec": { "selector": { "matchLabels": { "app": sel } }, "namespaceSelector": nss, "endpoints": [{ "port": port }] }
            })
        };
        let s = snap(&[
            ("services", json!([svc("app", "web", "web", "metrics"), svc("db", "pg", "pg", "metrics")])),
            ("pods", json!([])),
            (SERVICE_MONITORS, json!([
                mon("web", "web", "metrics", json!({ "matchNames": ["app"] })),
                mon("antigo", "web-v1", "metrics", json!({ "any": true })),
                mon("porta", "pg", "http-metrics", json!({ "matchNames": ["db"] })),
                mon("outro-ns", "web", "metrics", json!({})),
            ])),
            (POD_MONITORS, json!([{ "metadata": { "namespace": "app", "name": "pm" }, "spec": { "selector": { "matchLabels": { "app": "x" } } } }])),
        ]);
        let f = check_monitoring(&s, opts());
        let t = titles(&f);
        assert!(t.contains(&(Severity::P2, "ServiceMonitor sem alvo", "ServiceMonitor monitoring/antigo")), "{t:?}");
        assert!(t.contains(&(Severity::P2, "ServiceMonitor com porta inexistente", "ServiceMonitor monitoring/porta")), "{t:?}");
        // Sem namespaceSelector, procura só no próprio namespace (monitoring).
        assert!(t.contains(&(Severity::P2, "ServiceMonitor sem alvo", "ServiceMonitor monitoring/outro-ns")), "{t:?}");
        assert!(t.contains(&(Severity::P2, "PodMonitor sem alvo", "PodMonitor app/pm")), "{t:?}");
        assert!(!t.iter().any(|x| x.2 == "ServiceMonitor monitoring/web"), "{t:?}");
    }

    #[test]
    fn keda_alvo_inexistente_pausado_nao_pronto_e_conflito_com_hpa() {
        let so = |name: &str, target: &str| json!({ "metadata": { "namespace": "app", "name": name }, "spec": { "scaleTargetRef": { "name": target } } });
        let mut fila = so("fila", "fila");
        fila["status"] = json!({ "conditions": [{ "type": "Ready", "status": "False", "reason": "ScaledObjectCheckFailed", "message": "rabbitmq: connection refused" }] });
        let mut pausa = so("pausa", "worker");
        pausa["metadata"]["annotations"] = json!({ "autoscaling.keda.sh/paused": "true" });
        let s = snap(&[
            ("deployments", json!([deploy("app", "worker", 1, 1, good_container()), deploy("app", "fila", 1, 1, good_container())])),
            ("horizontalpodautoscalers", json!([
                { "metadata": { "namespace": "app", "name": "keda-hpa-worker", "ownerReferences": [{ "kind": "ScaledObject", "name": "worker" }] }, "spec": { "scaleTargetRef": { "kind": "Deployment", "name": "worker" }, "maxReplicas": 10 }, "status": { "currentReplicas": 1 } },
                { "metadata": { "namespace": "app", "name": "manual" }, "spec": { "scaleTargetRef": { "kind": "Deployment", "name": "fila" }, "maxReplicas": 10 }, "status": { "currentReplicas": 1 } },
            ])),
            (SCALED_OBJECTS, json!([so("worker", "worker"), fila, so("velho", "removido"), pausa])),
        ]);
        let f = check_scaling(&s, opts());
        let t = titles(&f);
        assert!(t.contains(&(Severity::P1, "ScaledObject aponta para workload inexistente", "ScaledObject app/velho")), "{t:?}");
        assert!(t.contains(&(Severity::P1, "ScaledObject não pronto", "ScaledObject app/fila")), "{t:?}");
        assert!(t.contains(&(Severity::P1, "KEDA e HPA no mesmo workload", "ScaledObject app/fila")), "{t:?}");
        assert!(t.contains(&(Severity::P2, "ScaledObject pausado", "ScaledObject app/pausa")), "{t:?}");
        assert!(!t.iter().any(|x| x.2 == "ScaledObject app/worker"), "o HPA do próprio KEDA não é conflito: {t:?}");
    }

    #[test]
    fn rbac_cluster_admin_papel_curinga_e_service_account_default() {
        let binding = |kind: &str, ns: Option<&str>, name: &str, role_kind: &str, role: &str, subjects: Value| {
            let mut b = json!({ "kind": kind, "metadata": { "name": name }, "roleRef": { "kind": role_kind, "name": role }, "subjects": subjects });
            if let Some(n) = ns {
                b["metadata"]["namespace"] = json!(n);
            }
            b
        };
        let s = snap(&[
            ("clusterroles", json!([
                { "metadata": { "name": "tudo" }, "rules": [{ "apiGroups": ["*"], "resources": ["*"], "verbs": ["*"] }] },
                { "metadata": { "name": "cluster-admin" }, "rules": [{ "apiGroups": ["*"], "resources": ["*"], "verbs": ["*"] }] },
            ])),
            ("roles", json!([])),
            ("clusterrolebindings", json!([
                binding("ClusterRoleBinding", None, "deploy-admin", "ClusterRole", "cluster-admin", json!([{ "kind": "ServiceAccount", "name": "deployer", "namespace": "ci" }])),
                binding("ClusterRoleBinding", None, "system:kube-controller", "ClusterRole", "cluster-admin", json!([{ "kind": "User", "name": "system:kube-controller-manager" }])),
                binding("ClusterRoleBinding", None, "aks-admin", "ClusterRole", "cluster-admin", json!([{ "kind": "ServiceAccount", "name": "x", "namespace": "kube-system" }])),
            ])),
            ("rolebindings", json!([
                binding("RoleBinding", Some("app"), "curinga", "ClusterRole", "tudo", json!([{ "kind": "ServiceAccount", "name": "default", "namespace": "app" }])),
            ])),
        ]);
        let f = check_rbac(&s, opts());
        let t = titles(&f);
        assert!(t.contains(&(Severity::P1, "cluster-admin no cluster inteiro", "ClusterRoleBinding deploy-admin")), "{t:?}");
        assert!(t.contains(&(Severity::P1, "Papel curinga em uso", "RoleBinding app/curinga")), "{t:?}");
        assert!(t.contains(&(Severity::P2, "Permissão dada à ServiceAccount default", "RoleBinding app/curinga")), "{t:?}");
        assert_eq!(t.len(), 3, "bindings de sistema ficam fora: {t:?}");
    }

    #[test]
    fn volumes_liberados_com_falha_ou_sem_uso() {
        let pv = |name: &str, phase: &str, created: &str| {
            json!({
                "metadata": { "name": name, "creationTimestamp": created },
                "spec": { "capacity": { "storage": "128Gi" }, "persistentVolumeReclaimPolicy": "Retain", "claimRef": { "namespace": "opensearch", "name": "data-0" } },
                "status": { "phase": phase }
            })
        };
        let s = snap(&[
            ("persistentvolumeclaims", json!([])),
            ("persistentvolumes", json!([
                pv("pv-velho", "Released", "2026-01-01T00:00:00Z"),
                pv("pv-falhou", "Failed", "2026-10-01T00:00:00Z"),
                pv("pv-parado", "Available", "2026-09-01T00:00:00Z"),
                pv("pv-novo", "Available", "2026-10-15T00:00:00Z"),
                pv("pv-uso", "Bound", "2026-01-01T00:00:00Z"),
            ])),
        ]);
        let f = check_storage(&s, opts());
        let t = titles(&f);
        assert_eq!(
            t,
            [
                (Severity::P2, "Volume liberado sem uso", "PersistentVolume pv-velho"),
                (Severity::P1, "Volume com falha", "PersistentVolume pv-falhou"),
                (Severity::P2, "Volume disponível sem uso", "PersistentVolume pv-parado"),
            ]
        );
    }

    /// Achado em 2026-10-17 no rancher-desktop: pod falho de um Job de
    /// CronJob saía com o nome do Job (`backup-29870085`), que muda a cada
    /// minuto agendado, e toda rodada mostrava "1 novo + 1 resolvido".
    #[test]
    fn pod_de_job_de_cronjob_tem_o_cronjob_como_recurso() {
        let job_pod = |job: &str| {
            let mut p = pod("app", &format!("{job}-l2sv4"), None, "n1", json!({ "phase": "Failed", "reason": "BackoffLimitExceeded" }));
            p["metadata"]["ownerReferences"] = json!([{ "kind": "Job", "name": job }]);
            p
        };
        let a = check_pods(&snap(&[("pods", json!([job_pod("backup-29870085")]))]), opts());
        let b = check_pods(&snap(&[("pods", json!([job_pod("backup-29870086")]))]), opts());
        assert_eq!(titles(&a), [(Severity::P2, "Failed", "CronJob app/backup")]);
        assert_eq!(a[0].key(), b[0].key(), "mesma identidade entre execuções do CronJob");
        // Job avulso (sem CronJob) continua sendo o próprio Job.
        let c = check_pods(&snap(&[("pods", json!([job_pod("migracao-manual")]))]), opts());
        assert_eq!(c[0].recurso, "Job app/migracao-manual");
    }

    fn argo_app(name: &str, automated: bool, status: Value) -> Value {
        let policy = if automated { json!({ "automated": { "selfHeal": true } }) } else { json!({}) };
        json!({ "metadata": { "namespace": "argocd", "name": name }, "spec": { "syncPolicy": policy }, "status": status })
    }

    #[test]
    fn gitops_argo_degradado_erro_sync_falho_e_fora_de_sincronia() {
        let ok = json!({ "sync": { "status": "Synced", "revision": "aaaa1111bbbb" }, "health": { "status": "Healthy" } });
        let apps = json!([
            argo_app("saudavel", true, ok),
            argo_app("degradado", true, json!({ "sync": { "status": "Synced" }, "health": { "status": "Degraded", "message": "Deployment api: 0/2" } })),
            argo_app("faltando", true, json!({ "sync": { "status": "Synced" }, "health": { "status": "Missing" } })),
            argo_app("quebrado", true, json!({ "sync": { "status": "Unknown" }, "health": { "status": "Healthy" },
                "conditions": [{ "type": "ComparisonError", "message": "helm template: values.yaml: line 3" }] })),
            argo_app("sync-falhou", true, json!({ "sync": { "status": "Synced" }, "health": { "status": "Healthy" },
                "operationState": { "phase": "Failed", "message": "one or more objects failed to apply" } })),
            argo_app("auto-fora", true, json!({ "sync": { "status": "OutOfSync", "revision": "1234567890abcdef" }, "health": { "status": "Healthy" } })),
            argo_app("manual-fora", false, json!({ "sync": { "status": "OutOfSync", "revision": "fedcba98" }, "health": { "status": "Healthy" } })),
        ]);
        let f = check_gitops(&snap(&[(ARGO_APPS, apps)]), opts());
        let got: Vec<(Severity, &str, &str)> = f.iter().map(|x| (x.severidade, x.regra.as_str(), x.recurso.as_str())).collect();
        assert_eq!(
            got,
            [
                (Severity::P1, "gitops.argo-degradado", "Application argocd/degradado"),
                (Severity::P1, "gitops.argo-degradado", "Application argocd/faltando"),
                (Severity::P1, "gitops.argo-erro", "Application argocd/quebrado"),
                (Severity::P1, "gitops.argo-sync-falhou", "Application argocd/sync-falhou"),
                (Severity::P1, "gitops.argo-fora-de-sincronia", "Application argocd/auto-fora"),
                (Severity::P2, "gitops.argo-fora-de-sincronia", "Application argocd/manual-fora"),
            ]
        );
        assert_eq!(f[0].evidencia, "health: Degraded: Deployment api: 0/2");
        assert_eq!(f[1].titulo, "App do Argo CD com recursos faltando");
        assert_eq!(f[2].evidencia, "ComparisonError: helm template: values.yaml: line 3");
        assert_eq!(f[4].evidencia, "revisão 12345678", "revisão encurtada");
    }

    #[test]
    fn gitops_mesma_revisao_sincronizada_varias_vezes_no_dia() {
        let at = |h: u64| crate::auditlog::iso(NOW - h * 3600);
        let hist = |entries: &[(&str, u64)]| -> Value { entries.iter().map(|(rev, h)| json!({ "revision": rev, "deployedAt": at(*h) })).collect() };
        let ok = |history: Value| json!({ "sync": { "status": "Synced" }, "health": { "status": "Healthy" }, "history": history });
        let apps = json!([
            argo_app("revertendo", true, ok(hist(&[("aaa", 1), ("aaa", 5), ("aaa", 20), ("bbb", 2)]))),
            argo_app("deploys-normais", true, ok(hist(&[("r1", 1), ("r2", 3), ("r3", 5)]))),
            argo_app("antigo", true, ok(hist(&[("ccc", 30), ("ccc", 40), ("ccc", 50)]))),
        ]);
        let f = check_gitops(&snap(&[(ARGO_APPS, apps)]), opts());
        assert_eq!(titles(&f), [(Severity::P2, "Mesma revisão sincronizada várias vezes", "Application argocd/revertendo")]);
        assert_eq!(f[0].evidencia, "3 sincronizações da revisão aaa nas últimas 24 h");
    }

    #[test]
    fn gitops_flux_nao_pronto_e_suspenso() {
        let ready = |status: &str, reason: &str| json!({ "conditions": [{ "type": "Ready", "status": status, "reason": reason, "message": "m" }] });
        let s = snap(&[
            ("kustomizations.kustomize.toolkit.fluxcd.io", json!([
                { "metadata": { "namespace": "flux-system", "name": "apps" }, "spec": {}, "status": ready("False", "BuildFailed") },
                { "metadata": { "namespace": "flux-system", "name": "infra" }, "spec": {}, "status": ready("True", "ReconciliationSucceeded") },
                { "metadata": { "namespace": "flux-system", "name": "pausado" }, "spec": { "suspend": true }, "status": ready("False", "x") },
            ])),
            ("helmreleases.helm.toolkit.fluxcd.io", json!([{ "metadata": { "namespace": "web", "name": "site" }, "spec": {}, "status": ready("False", "InstallFailed") }])),
            ("gitrepositories.source.toolkit.fluxcd.io", json!([{ "metadata": { "namespace": "flux-system", "name": "repo" }, "spec": {}, "status": ready("False", "GitOperationFailed") }])),
        ]);
        let f = check_gitops(&s, opts());
        assert_eq!(
            titles(&f),
            [
                (Severity::P1, "Objeto do Flux não pronto", "Kustomization flux-system/apps"),
                (Severity::P2, "Objeto do Flux suspenso", "Kustomization flux-system/pausado"),
                (Severity::P1, "Objeto do Flux não pronto", "HelmRelease web/site"),
                (Severity::P1, "Objeto do Flux não pronto", "GitRepository flux-system/repo"),
            ],
            "suspenso não é cobrado também como não pronto"
        );
        assert_eq!(f[0].evidencia, "BuildFailed: m");
    }

    #[test]
    fn gitops_sem_argo_nem_flux_nao_se_aplica_e_argo_sem_permissao_deixa_parcial() {
        let checks = vec!["gitops".to_string()];
        let mut s = Snapshot::default();
        s.absent.extend(resources_for("gitops").iter().map(|r| r.to_string()));
        let r = build_report("ctx", "DEV", &checks, &s, opts(), vec![], vec![]);
        assert!(r.observacoes.iter().any(|o| o.contains("Argo CD e Flux não encontrados")), "{:?}", r.observacoes);
        assert!(r.parciais.is_empty());

        let mut s = Snapshot::default();
        s.unread.insert(ARGO_APPS.into(), "Forbidden".into());
        let r = build_report("ctx", "DEV", &checks, &s, opts(), vec![], vec![]);
        assert_eq!(r.parciais, ["gitops"]);
        // Sem pedir gitops, o Argo sem permissão não deixa nada parcial.
        let r = build_report("ctx", "DEV", &["pods".to_string()], &s, opts(), vec![], vec![]);
        assert!(r.parciais.is_empty());
    }
}
