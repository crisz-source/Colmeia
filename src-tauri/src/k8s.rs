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
    pub titulo: String,
    /// `Kind ns/nome` (ou `Node nome`).
    pub recurso: String,
    pub evidencia: String,
    pub recomendacao: String,
}

impl Finding {
    /// Identidade entre rodadas: mesma verificação, mesmo problema, mesmo recurso.
    pub fn key(&self) -> String {
        format!("{}|{}|{}", self.verificacao, self.titulo, self.recurso)
    }
}

pub const CHECKS: &[&str] = &["pods", "recursos", "seguranca", "rede", "disponibilidade", "certificados"];

/// Recursos lidos por verificação. Nunca `secrets`.
fn resources_for(check: &str) -> &'static [&'static str] {
    match check {
        "pods" => &["pods", "nodes"],
        "recursos" => &["deployments", "statefulsets", "daemonsets", "pods", "top"],
        "seguranca" => &["deployments", "statefulsets", "daemonsets", "pods"],
        "rede" => &["services", "endpointslices", "ingresses", "networkpolicies", "namespaces"],
        "disponibilidade" => &["deployments", "statefulsets", "daemonsets", "pods", "poddisruptionbudgets", "nodes"],
        "certificados" => &["certificates.cert-manager.io"],
        _ => &[],
    }
}

/// O que foi lido do cluster: `items` de cada `get -A -o json`, e o `top`.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub items: HashMap<String, Vec<Value>>,
    /// (namespace, pod) → (CPU em milicores, memória em bytes).
    pub usage: Option<HashMap<(String, String), (f64, f64)>>,
}

impl Snapshot {
    fn list(&self, r: &str) -> &[Value] {
        self.items.get(r).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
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
    let wanted: BTreeSet<&str> = checks.iter().flat_map(|c| resources_for(c).iter().copied()).collect();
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
            ("certificates.cert-manager.io", Err(e)) if e.contains("the server doesn't have a resource type") => notes.push(
                "cert-manager não encontrado: validade de certificados não verificada (o conteúdo de Secrets nunca é lido pelo Colmeia)".into(),
            ),
            (_, Err(e)) => errors.push(e),
        }
    }
    (snap, errors, notes)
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
            "recursos" => achados.extend(check_resources(snap, opts)),
            "seguranca" => achados.extend(check_security(snap, opts)),
            "rede" => achados.extend(check_network(snap, opts)),
            "disponibilidade" => achados.extend(check_availability(snap, opts)),
            "certificados" => achados.extend(check_certificates(snap, opts)),
            _ => {}
        }
    }
    achados.sort_by(|a, b| (a.severidade, &a.verificacao, &a.recurso).cmp(&(b.severidade, &b.verificacao, &b.recurso)));
    if !opts.include_system {
        observacoes.push("namespaces de sistema (kube-*, cattle-*) ficam fora das verificações de boas práticas; problemas de pods e nós entram sempre".into());
    }
    let mut resumo = BTreeMap::from([("P0".to_string(), 0), ("P1".to_string(), 0), ("P2".to_string(), 0)]);
    for f in &achados {
        *resumo.entry(format!("{:?}", f.severidade)).or_default() += 1;
    }
    Report {
        contexto: context.to_string(),
        ambiente: env.to_string(),
        gerado_em: crate::auditlog::iso(opts.now),
        verificacoes: checks.to_vec(),
        resumo,
        achados,
        observacoes,
        erros,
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

fn finding(sev: Severity, check: &str, titulo: &str, recurso: String, evidencia: String, recomendacao: &str) -> Finding {
    Finding { severidade: sev, verificacao: check.into(), titulo: titulo.into(), recurso, evidencia, recomendacao: recomendacao.into() }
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

/// Recurso estável de um pod para os achados: o workload dono
/// (`Deployment ns/web`), ou o próprio pod se não tiver dono. O nome do pod
/// muda a cada rollout ou reinício; com ele, a comparação entre rodadas
/// mostraria "resolvido + novo" para o mesmo problema.
fn pod_owner_label(pod: &Value) -> String {
    match owner(pod) {
        (kind, _) if kind == "Pod" => res("Pod", pod),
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
    const C: &str = "pods";
    let mut out = Vec::new();
    for pod in snap.list("pods") {
        let phase = s(pod, &["status", "phase"]);
        let r = pod_owner_label(pod);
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
                C,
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
                C,
                "OOMKilled",
                r.clone(),
                format!("{pod_name}: último término por falta de memória em {}", oom.join(", ")),
                "aumentar o limit de memória ou investigar consumo (vazamento, cache sem limite)",
            ));
        } else if waiting.is_empty() && restarts > 10 {
            out.push(finding(Severity::P2, C, "Muitos reinícios", r.clone(), format!("{pod_name}: {restarts} reinícios"), "ver kubectl logs --previous e eventos do pod"));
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
                out.push(finding(Severity::P1, C, "Pending", r.clone(), format!("{pod_name}: Pending há {} min: {why}", age / 60), "falta de recurso no nó, taint/affinity ou PVC sem volume: ver describe do pod"));
            }
            "Failed" => out.push(finding(Severity::P2, C, "Failed", r.clone(), format!("{pod_name}: {}", s(pod, &["status", "reason"])), "remover pods falhos antigos ou investigar o Job dono")),
            "Unknown" => out.push(finding(Severity::P1, C, "Unknown", r.clone(), format!("{pod_name}: estado desconhecido (nó sem contato?)"), "conferir o nó do pod")),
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
                out.push(finding(Severity::P0, "pods", "Nó não pronto", r.clone(), format!("Ready={st}: {}", s(c, &["message"])), "ver kubelet e recursos do nó; pods dele serão despejados"));
            }
            if matches!(t, "MemoryPressure" | "DiskPressure" | "PIDPressure") && st == "True" {
                out.push(finding(Severity::P1, "pods", t, r.clone(), s(c, &["message"]).to_string(), "liberar recurso no nó ou redistribuir pods"));
            }
        }
    }
    out
}

pub fn check_resources(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    const C: &str = "recursos";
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
                C,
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
                C,
                "Memória acima do request",
                id.clone(),
                format!("uso {} > request {}", mib(um), mib(rm)),
                "subir o request de memória: o pod é o primeiro despejado quando o nó aperta",
            ));
        } else if rm >= 256.0 * 1048576.0 && um > 0.0 && rm > 4.0 * um {
            out.push(finding(
                Severity::P2,
                C,
                "Request de memória superdimensionado",
                id.clone(),
                format!("request {} para uso de {}", mib(rm), mib(um)),
                "reduzir o request libera espaço de agendamento (custo)",
            ));
        }
        if rc >= 500.0 && uc < rc * 0.1 {
            out.push(finding(
                Severity::P2,
                C,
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
    const C: &str = "seguranca";
    let mut targets: Vec<(String, &Value)> = workloads(snap)
        .into_iter()
        .filter(|w| opts.include_system || !is_system_ns(&w.ns))
        .map(|w| (w.id(), w.spec()))
        .collect();
    targets.extend(bare_pods(snap).filter(|p| opts.include_system || !is_system_ns(&ns_name(p).0)).map(|p| (res("Pod", p), &p["spec"])));
    let mut out = Vec::new();
    for (id, spec) in targets {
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
            out.push(finding(Severity::P1, C, "Contêiner privilegiado", id.clone(), privileged.join("; "), "remover privileged/capabilities; quem invade o contêiner controla o nó"));
        }
        if !host.is_empty() {
            out.push(finding(Severity::P1, C, "Acesso ao host", id.clone(), host.join(", "), "evitar hostNetwork/hostPID/hostIPC fora de componentes de sistema"));
        }
        if !weak.is_empty() {
            out.push(finding(
                Severity::P2,
                C,
                "Contexto de segurança incompleto",
                id.clone(),
                weak.join("; "),
                "runAsNonRoot: true, allowPrivilegeEscalation: false e evitar hostPath",
            ));
        }
        if !floating.is_empty() {
            out.push(finding(Severity::P2, C, "Imagem sem versão fixa", id, floating.join("; "), "usar tag de versão (ou digest): ':latest' muda sem aviso e quebra o rollback"));
        }
    }
    out
}

pub fn check_network(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    const C: &str = "rede";
    let mut out = Vec::new();
    let mut ready: HashMap<(String, String), usize> = HashMap::new();
    for es in snap.list("endpointslices") {
        let ns = s(es, &["metadata", "namespace"]).to_string();
        let svc = s(es, &["metadata", "labels", "kubernetes.io/service-name"]).to_string();
        let n = es["endpoints"].as_array().into_iter().flatten().filter(|e| e["conditions"]["ready"] != false).count();
        *ready.entry((ns, svc)).or_default() += n;
    }
    let mut services = BTreeSet::new();
    for svc in snap.list("services") {
        let (ns, name) = ns_name(svc);
        services.insert((ns.clone(), name.clone()));
        let has_selector = svc["spec"]["selector"].as_object().is_some_and(|o| !o.is_empty());
        if !has_selector || s(svc, &["spec", "type"]) == "ExternalName" || (!opts.include_system && is_system_ns(&ns)) {
            continue;
        }
        if ready.get(&(ns.clone(), name.clone())).copied().unwrap_or(0) == 0 {
            out.push(finding(
                Severity::P1,
                C,
                "Service sem endpoints prontos",
                res("Service", svc),
                format!("seletor {} não tem pod pronto", svc["spec"]["selector"]),
                "conferir se os labels do seletor batem com os pods e se eles passam no readiness",
            ));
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
            out.push(finding(Severity::P1, C, "Ingress aponta para Service inexistente", res("Ingress", ing), format!("backends sem Service: {}", missing.join(", ")), "corrigir o nome do backend ou criar o Service"));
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
            C,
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
    const C: &str = "disponibilidade";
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
                    out.push(finding(Severity::P1, C, "Réplicas indisponíveis", w.id(), format!("{bad} pod(s) indisponível(is) de {}", st["desiredNumberScheduled"]), "ver pods do DaemonSet nos nós afetados"));
                }
                continue;
            }
            _ => {}
        }
        let want = w.replicas().unwrap_or(1);
        let have = if w.kind == "Deployment" { st["availableReplicas"].as_i64() } else { st["readyReplicas"].as_i64() }.unwrap_or(0);
        if want > 0 && have == 0 {
            out.push(finding(Severity::P0, C, "Nenhuma réplica disponível", w.id(), format!("0 de {want} disponível"), "o serviço está fora: ver pods e eventos do workload"));
        } else if have < want {
            out.push(finding(Severity::P1, C, "Réplicas indisponíveis", w.id(), format!("{have} de {want} disponível(is)"), "ver pods com problema do workload"));
        }
        if system && !opts.include_system {
            continue;
        }
        if want == 1 {
            out.push(finding(Severity::P2, C, "Réplica única", w.id(), "replicas: 1".into(), "com uma réplica, um restart ou a manutenção do nó derruba o serviço; usar 2+ onde importa"));
        }
        if want >= 2 {
            let covered = snap
                .list("poddisruptionbudgets")
                .iter()
                .any(|p| s(p, &["metadata", "namespace"]) == w.ns && selector_matches(&p["spec"]["selector"], w.labels()));
            if !covered {
                out.push(finding(Severity::P2, C, "Sem PodDisruptionBudget", w.id(), format!("{want} réplicas sem PDB"), "um PDB (minAvailable/maxUnavailable) impede que um upgrade de nós derrube todas as réplicas juntas"));
            }
            let nodes = nodes_of.get(&w.id()).cloned().unwrap_or_default();
            if node_count > 1 && nodes.len() == 1 && have >= 2 {
                out.push(finding(
                    Severity::P1,
                    C,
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
            out.push(finding(Severity::P2, C, "Nó isolado (cordon)", res("Node", node), "spec.unschedulable: true".into(), "devolver ao agendamento (uncordon) se a manutenção acabou"));
        }
    }
    if node_count == 1 {
        out.push(finding(Severity::P2, C, "Cluster com um único nó", "Cluster".into(), "1 nó".into(), "qualquer falha do nó derruba tudo; aceitável só em desenvolvimento"));
    }
    out
}

pub fn check_certificates(snap: &Snapshot, opts: Options) -> Vec<Finding> {
    const C: &str = "certificados";
    let mut out = Vec::new();
    for cert in snap.list("certificates.cert-manager.io") {
        let r = res("Certificate", cert);
        let ready = cert["status"]["conditions"].as_array().into_iter().flatten().find(|c| c["type"] == "Ready");
        if ready.is_some_and(|c| c["status"] != "True") {
            out.push(finding(Severity::P1, C, "Certificado não pronto", r.clone(), s(ready.unwrap(), &["message"]).to_string(), "ver CertificateRequest/Order do cert-manager (desafio ACME, issuer)"));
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
                C,
                if days < 0 { "Certificado vencido" } else { "Certificado perto de vencer" },
                r,
                format!("notAfter {} ({days} dias); {}", s(cert, &["status", "notAfter"]), hosts.join(", ")),
                "conferir a renovação automática do cert-manager (renewBefore, issuer válido)",
            ));
        }
    }
    out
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
        assert_eq!(t.iter().filter(|x| x.1 == "Service sem endpoints prontos").count(), 1, "{t:?}");
        assert!(t.contains(&(Severity::P1, "Service sem endpoints prontos", "Service app/fantasma")));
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
        let cert = |name: &str, after: &str| json!({ "metadata": { "namespace": "app", "name": name }, "spec": { "dnsNames": ["x.exemplo.org"] }, "status": { "notAfter": after, "conditions": [{ "type": "Ready", "status": "True" }] } });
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
}
