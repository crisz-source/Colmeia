//! `colmeia mcp`: servidor MCP por stdio (JSON-RPC, uma mensagem por linha).
//! Registrado no Claude Code pelo botão "Conectar". As ferramentas de
//! agentes são repassadas ao app aberto pelo socket de controle; as de
//! Kubernetes (`k8s_*`) rodam aqui mesmo, somente leitura, e funcionam com o
//! app fechado.
//!
//! stdout é exclusivo do protocolo; qualquer log vai para stderr.

use std::env;
use std::io::{self, BufRead, Write};
use std::time::Duration;

use serde_json::{json, Value};

use std::path::{Path, PathBuf};

use crate::{azure, control, k8s, kube, policy, report};

const SUPPORTED_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// wait_for_agents espera no máximo 60 s; o resto é folga.
const TOOL_TIMEOUT: Duration = Duration::from_secs(90);

const INSTRUCTIONS: &str = "Colmeia abre agentes Claude Code reais num grid de terminais que o usuário acompanha ao vivo. \
Para dividir um trabalho: spawn_agents com uma tarefa por agente; depois wait_for_agents (repita até settled=true) \
e read_agent_result para cada um. Agentes em needs_you esperam o usuário (permissão, pergunta ou confiança na pasta): \
avise o usuário, não tente responder por ele. \
Para Kubernetes: k8s_contexts lista os contextos e o ambiente de cada um (PROD/HML/DEV); k8s_audit faz uma auditoria somente leitura \
de um contexto e salva o relatório (comparando com a rodada anterior); k8s_compare compara dois contextos; azure_audit audita a assinatura do Azure \
logada no az (somente leitura). Para abrir agentes num \
cluster, passe kube_context em spawn_agents: cada agente fica preso a esse contexto, e em PROD só o perfil leitura é aceito. \
Para abrir agentes no Azure, passe azure_subscription: cada agente fica preso a essa assinatura, sempre no perfil leitura (az list/show/rest GET).";

pub fn run() -> i32 {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&msg),
            Err(e) => Some(error(Value::Null, -32700, &format!("JSON inválido: {e}"))),
        };
        if let Some(reply) = reply {
            let mut out = serde_json::to_vec(&reply).expect("json");
            out.push(b'\n');
            if stdout.write_all(&out).and_then(|_| stdout.flush()).is_err() {
                break;
            }
        }
    }
    0
}

/// Responde uma mensagem. Notificações (sem `id`) não têm resposta.
pub fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg["method"].as_str().unwrap_or_default();
    Some(match method {
        "initialize" => {
            let asked = msg["params"]["protocolVersion"].as_str().unwrap_or_default();
            let version = SUPPORTED_VERSIONS.iter().find(|v| **v == asked).copied().unwrap_or(SUPPORTED_VERSIONS[1]);
            ok(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "colmeia", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": INSTRUCTIONS,
                }),
            )
        }
        "ping" => ok(id, json!({})),
        "tools/list" => ok(id, json!({ "tools": tools() })),
        "tools/call" => {
            let name = msg["params"]["name"].as_str().unwrap_or_default();
            if !tools().iter().any(|t| t["name"] == name) {
                return Some(error(id, -32602, &format!("ferramenta desconhecida: {name}")));
            }
            let args = msg["params"].get("arguments").cloned().unwrap_or_else(|| json!({}));
            ok(id, call_tool(name, args))
        }
        _ => error(id, -32601, &format!("método não suportado: {method}")),
    })
}

fn call_tool(name: &str, args: Value) -> Value {
    let cwd = env::current_dir().map(|p| p.display().to_string()).unwrap_or_default();
    let result = if name.starts_with("k8s_") || name == "azure_audit" || name == "save_investigation" {
        k8s_tool(name, &args, &cwd)
    } else {
        // Marca do orquestrador de playbook (posta pelo app no ambiente do
        // Claude que iniciou este processo; o modelo não a altera).
        let orchestrator = env::var("COLMEIA_ORQUESTRADOR").is_ok_and(|v| v == "1");
        let orchestrator_id = env::var("COLMEIA_ORQUESTRADOR_ID").unwrap_or_default();
        let req = json!({
            "op": "tool", "name": name, "args": args, "cwd": cwd,
            "caller": { "orquestrador": orchestrator, "orquestrador_id": orchestrator_id }
        });
        control::endpoint()
            .map_err(|e| format!("canal do Colmeia inacessível: {e}"))
            .and_then(|ep| control::request(&ep, &req, TOOL_TIMEOUT))
    };
    match result {
        Ok(v) => json!({
            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }],
            "structuredContent": v,
            "isError": false
        }),
        Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
    }
}

/// Achados devolvidos ao modelo; o relatório salvo tem todos.
const MAX_FINDINGS_RETURNED: usize = 150;

fn k8s_tool(name: &str, args: &Value, cwd: &str) -> Result<Value, String> {
    let envs = policy::load_environments();
    let dir = |args: &Value| PathBuf::from(args["dir"].as_str().unwrap_or(cwd));
    match name {
        "k8s_contexts" => {
            let program = kube::kubectl()?;
            let list: Vec<Value> = kube::contexts(&program)?
                .into_iter()
                .map(|c| {
                    let env = policy::env_of(&c, &envs);
                    json!({
                        "context": c,
                        "env": env.label(),
                        "default_profile": env.default_profile().as_str(),
                        "allowed_profiles": policy::Profile::ALL.iter().filter(|p| env.allows(**p)).map(|p| p.as_str()).collect::<Vec<_>>()
                    })
                })
                .collect();
            Ok(json!({ "contexts": list, "note": "Contexto sem classificação do usuário conta como PROD." }))
        }
        "k8s_audit" => {
            let context = args["context"].as_str().ok_or("context é obrigatório")?;
            let checks = k8s::parse_checks(&args["checks"])?;
            let opts = k8s::Options { include_system: args["include_system"] == true, now: crate::session::now() };
            let env = policy::env_of(context, &envs);
            let mut report = k8s::audit(context, env.label(), &checks, opts)?;
            let saved = if args["save"] != false { Some(report::save(&dir(args), &mut report)?) } else { None };
            let mut out = serde_json::to_value(&report).map_err(|e| e.to_string())?;
            count_p2(&mut out, saved.is_some());
            saved_fields(&mut out, saved.as_ref());
            Ok(out)
        }
        "azure_audit" => {
            let checks = azure::parse_checks(&args["checks"])?;
            let mut report = azure::audit(args["subscription"].as_str(), &checks, azure::Options { now: crate::session::now() })?;
            let saved = if args["save"] != false { Some(report::save(&dir(args), &mut report)?) } else { None };
            let mut out = serde_json::to_value(&report).map_err(|e| e.to_string())?;
            saved_fields(&mut out, saved.as_ref());
            Ok(out)
        }
        "k8s_compare" => {
            let a = args["context_a"].as_str().ok_or("context_a é obrigatório")?;
            let b = args["context_b"].as_str().ok_or("context_b é obrigatório")?;
            let namespaces: Vec<String> = args["namespaces"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
            let c = k8s::compare(a, b, &namespaces)?;
            let at = crate::auditlog::iso(crate::session::now());
            let saved = if args["save"] != false { Some(report::save_compare(&dir(args), &c, &at)?) } else { None };
            let mut out = serde_json::to_value(&c).map_err(|e| e.to_string())?;
            saved_fields(&mut out, saved.as_ref());
            Ok(out)
        }
        "save_investigation" => {
            // Sempre na pasta atual: a auditoria de base foi salva nela.
            let inv: report::Investigation = serde_json::from_value(args.clone()).map_err(|e| format!("argumentos inválidos: {e}"))?;
            let at = crate::auditlog::iso(crate::session::now());
            let saved = report::save_investigation(Path::new(cwd), &inv, &at)?;
            let mut out = json!({ "salvo": true });
            saved_fields(&mut out, Some(&saved));
            Ok(out)
        }
        other => Err(format!("ferramenta desconhecida: {other}")),
    }
}

/// Resultado do k8s_audit para o modelo: P0 e P1 inteiros, P2 só contados
/// por regra (também em `comparacao`). Os playbooks investigam P0/P1, e os
/// P2 (a maior parte do relatório num cluster real) ficam no relatório salvo.
fn count_p2(out: &mut Value, saved: bool) {
    let p2_by_rule = |list: &mut Value| -> serde_json::Map<String, Value> {
        let mut counts = serde_json::Map::new();
        if let Some(items) = list.as_array_mut() {
            items.retain(|f| {
                if f["severidade"] != "P2" {
                    return true;
                }
                let rule = f["regra"].as_str().filter(|r| !r.is_empty()).or(f["titulo"].as_str()).unwrap_or("?");
                let n = counts.entry(rule.to_string()).or_insert(json!(0));
                *n = json!(n.as_u64().unwrap_or(0) + 1);
                false
            });
        }
        counts
    };
    let p2 = p2_by_rule(&mut out["achados"]);
    if let Some(items) = out["achados"].as_array_mut() {
        if items.len() > MAX_FINDINGS_RETURNED {
            let omitted = items.len() - MAX_FINDINGS_RETURNED;
            items.truncate(MAX_FINDINGS_RETURNED);
            out["achados_omitidos"] = json!(omitted);
        }
    }
    if let Some(cmp) = out.get_mut("comparacao").filter(|c| c.is_object()) {
        for key in ["novos", "resolvidos"] {
            let counts = p2_by_rule(&mut cmp[key]);
            if !counts.is_empty() {
                cmp[format!("{key}_p2_por_regra")] = Value::Object(counts);
            }
        }
    }
    if !p2.is_empty() {
        out["p2_por_regra"] = Value::Object(p2);
        out["p2_nota"] = json!(if saved {
            "P2 só contados aqui; o relatório salvo tem cada um com evidência e recomendação."
        } else {
            "P2 só contados aqui; rode de novo com save true para ter cada um no relatório."
        });
    }
}

/// Caminhos do relatório salvo (Markdown e PDF) no resultado da ferramenta.
fn saved_fields(out: &mut Value, saved: Option<&report::Saved>) {
    out["relatorio"] = json!(saved.map(|s| s.md.display().to_string()));
    out["relatorio_pdf"] = json!(saved.and_then(|s| s.pdf.as_ref()).map(|p| p.display().to_string()));
    if let Some(aviso) = saved.and_then(|s| s.aviso_pdf.clone()) {
        out["aviso_pdf"] = json!(aviso);
    }
}

fn ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tools() -> Vec<Value> {
    let ids = json!({ "type": "array", "items": { "type": "integer" }, "description": "Agent ids returned by spawn_agents. Omit for all agents." });
    vec![
        json!({
            "name": "spawn_agents",
            "title": "Abrir agentes no Colmeia",
            "description": "Open Claude Code agents in the Colmeia terminal grid, one per pane, each starting with its own task. The user watches them live. Returns the agent ids. Then call wait_for_agents and read_agent_result.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agents": {
                        "type": "array", "minItems": 1, "maxItems": 16,
                        "items": {
                            "type": "object",
                            "properties": {
                                "task": { "type": "string", "description": "Complete, self-contained instructions for this agent." },
                                "name": { "type": "string", "description": "Short label shown on the pane, e.g. 'tests-auth'." },
                                "cwd": { "type": "string", "description": "Working directory for this agent. Defaults to the top-level cwd." },
                                "kube_context": { "type": "string", "description": "Kubernetes context for this agent (overrides the top-level one)." },
                                "azure_subscription": { "type": "string", "description": "Azure subscription (id or name) for this agent (overrides the top-level one). Not together with kube_context." },
                                "profile": { "type": "string", "enum": ["leitura", "aprovacao", "livre"], "description": "Security profile for this agent's cluster access." }
                            },
                            "required": ["task"]
                        }
                    },
                    "cwd": { "type": "string", "description": "Default working directory. Defaults to your current directory." },
                    "worktree": { "type": "boolean", "description": "Give each agent its own git worktree and branch so they don't edit the same checkout. Default false." },
                    "permission_mode": { "type": "string", "enum": ["default", "acceptEdits", "plan"], "description": "Claude Code permission mode for the agents. Default: default (they ask the user). Ignored for agents with a kube_context and profile leitura/aprovacao: the profile sets the mode." },
                    "kube_context": { "type": "string", "description": "Pin every agent to this kubeconfig context: each gets its own KUBECONFIG with only this context, and Colmeia blocks switching contexts. See k8s_contexts." },
                    "azure_subscription": { "type": "string", "description": "Pin every agent to this Azure subscription (id or name, checked against az login), always profile leitura: Colmeia only approves az list/show/version and az rest GET inside it, each with --subscription; writes, keys, secrets and switching subscription are denied, and the agent has no cluster. Not together with kube_context." },
                    "profile": { "type": "string", "enum": ["leitura", "aprovacao", "livre"], "description": "leitura: read-only commands only, everything else denied; aprovacao: changes to the cluster ask the user; livre: no command restriction. Default by environment: PROD leitura (the only one allowed), HML aprovacao, DEV livre." }
                },
                "required": ["agents"]
            }
        }),
        json!({
            "name": "list_agents",
            "title": "Listar agentes",
            "description": "Status of the agents opened with spawn_agents: starting, idle, working, done, needs_you (waiting for the user) or exited.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "wait_for_agents",
            "title": "Esperar agentes",
            "description": "Wait until every given agent is settled (done, needs_you or exited) or the timeout passes. Returns all statuses and settled=true/false. Call again while settled is false.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ids": ids,
                    "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 60, "description": "Default 50." }
                }
            }
        }),
        json!({
            "name": "read_agent_result",
            "title": "Ler resultado",
            "description": "The agent's last final answer (text of its last completed turn) and its status.",
            "inputSchema": { "type": "object", "properties": { "id": { "type": "integer" } }, "required": ["id"] }
        }),
        json!({
            "name": "send_to_agent",
            "title": "Enviar mensagem a um agente",
            "description": "Type a follow-up message into an agent's session and press Enter, as if the user typed it.",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "integer" }, "text": { "type": "string" } },
                "required": ["id", "text"]
            }
        }),
        json!({
            "name": "close_agent",
            "title": "Fechar agente",
            "description": "Close an agent's pane and end its session. Its git worktree, if any, is kept.",
            "inputSchema": { "type": "object", "properties": { "id": { "type": "integer" } }, "required": ["id"] }
        }),
        json!({
            "name": "k8s_contexts",
            "title": "Contextos Kubernetes",
            "description": "List the kubeconfig contexts with their environment (PROD/HML/DEV) and allowed security profiles.",
            "annotations": { "readOnlyHint": true },
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "k8s_audit",
            "title": "Auditar cluster Kubernetes",
            "description": "Read-only audit of one Kubernetes context: problem pods and nodes, requests vs real usage, pod security, network (services without endpoints, broken ingresses, NetworkPolicy), Traefik IngressRoutes, ServiceMonitor/PodMonitor without targets, availability (single replica, PDB, replicas on one node), cert-manager certificates, PVCs and orphan PVs, HPA and KEDA, jobs and RBAC (cluster-admin, wildcard roles). Never reads Secrets. Returns findings with severity P0/P1/P2, a stable rule id, evidence and recommendation, saves a Markdown+PDF report in <dir>/colmeia-relatorios and compares with the previous run of the same context. 'parciais' lists checks that lacked read permission (left out of the comparison).",
            "annotations": { "readOnlyHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "context": { "type": "string", "description": "kubeconfig context name (see k8s_contexts)." },
                    "checks": { "type": "array", "items": { "type": "string", "enum": k8s::CHECKS }, "description": "Subset of checks. Default: all." },
                    "include_system": { "type": "boolean", "description": "Include kube-* namespaces in best-practice checks. Default false." },
                    "save": { "type": "boolean", "description": "Save the report. Default true." },
                    "dir": { "type": "string", "description": "Folder where colmeia-relatorios/ is created. Default: your current directory." }
                },
                "required": ["context"]
            }
        }),
        json!({
            "name": "azure_audit",
            "title": "Auditar assinatura do Azure",
            "description": "Read-only audit of an Azure subscription through the user's logged-in az CLI (GET requests only, never keys or secrets): unattached disks, unused public IPs, NSG rules open to the Internet on admin/database ports, PostgreSQL flexible servers open to the Internet or with short backup/no HA, and storage accounts allowing HTTP, public blobs, old TLS or all networks. Saves the report like k8s_audit and compares with the previous run. If az login expired, tell the user to run az login.",
            "annotations": { "readOnlyHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "subscription": { "type": "string", "description": "Subscription id or name. Default: the az default subscription." },
                    "checks": { "type": "array", "items": { "type": "string", "enum": azure::CHECKS }, "description": "Subset of checks. Default: all." },
                    "save": { "type": "boolean", "description": "Save the report. Default true." },
                    "dir": { "type": "string", "description": "Folder where colmeia-relatorios/ is created. Default: your current directory." }
                }
            }
        }),
        json!({
            "name": "k8s_compare",
            "title": "Comparar dois contextos",
            "description": "Read-only comparison of two Kubernetes contexts (e.g. PROD x HML): workloads only in one side, replicas, images, requests/limits, HPA and ConfigMap keys (values compared by hash, never shown).",
            "annotations": { "readOnlyHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "context_a": { "type": "string" },
                    "context_b": { "type": "string" },
                    "namespaces": { "type": "array", "items": { "type": "string" }, "description": "Only these namespaces. Default: all non-system." },
                    "save": { "type": "boolean", "description": "Save a Markdown report. Default true." },
                    "dir": { "type": "string", "description": "Folder where colmeia-relatorios/ is created. Default: your current directory." }
                },
                "required": ["context_a", "context_b"]
            }
        }),
        json!({
            "name": "save_investigation",
            "title": "Salvar o relatório da investigação",
            "description": "Save the full report of a playbook investigation as Markdown and PDF in colmeia-relatorios/ of your current directory (investigacao-<alvo>-<contexto>.md/.pdf, plus a dated copy in historico/). Colmeia appends the complete audit (all P0/P1/P2 findings, comparison with the previous run, limits) from its own saved history, so send only what the agents found. Write in Portuguese, complete, not summarized: copy the agents' evidence (command and the relevant output) as given. Returns the file paths.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alvo": { "type": "string", "enum": ["azure", "kubernetes"] },
                    "contexto": { "type": "string", "description": "The \"contexto\" returned by azure_audit or k8s_audit (subscription name or kube context)." },
                    "resumo": { "type": "string", "description": "Overview: what was found, what is most urgent and why." },
                    "achados": {
                        "type": "array", "maxItems": 60,
                        "items": {
                            "type": "object",
                            "properties": {
                                "severidade": { "type": "string", "enum": ["P0", "P1", "P2"] },
                                "titulo": { "type": "string" },
                                "recurso": { "type": "string" },
                                "status": { "type": "string", "enum": ["confirmada", "hipótese", "descartada"], "description": "Status of the cause." },
                                "causa": { "type": "string" },
                                "evidencias": { "type": "array", "items": { "type": "string" }, "description": "One item per command: the command and the relevant part of its output." },
                                "o_que_usa": { "type": "string", "description": "What depends on the resource." },
                                "historico": { "type": "string", "description": "Who changed it and when (activity log, Git history)." },
                                "risco_da_correcao": { "type": "string", "description": "What may break when the fix is applied." },
                                "correcao": { "type": "string", "description": "Recommended fix (commands or IaC change). Not applied." },
                                "agente": { "type": "string", "description": "Agent that investigated it." }
                            },
                            "required": ["severidade", "titulo", "recurso", "status", "causa", "correcao"]
                        }
                    },
                    "limites": { "type": "array", "items": { "type": "string" }, "description": "What could not be verified and why." }
                },
                "required": ["alvo", "contexto", "resumo", "achados"]
            }
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_aceita_a_versao_do_cliente_ou_oferece_a_estavel() {
        let r = handle(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}})).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(r["result"]["capabilities"]["tools"], json!({}));
        let r = handle(&json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}})).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    }

    #[test]
    fn notificacao_nao_tem_resposta_e_metodo_desconhecido_da_erro() {
        assert!(handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
        let r = handle(&json!({"jsonrpc":"2.0","id":3,"method":"resources/list"})).unwrap();
        assert_eq!(r["error"]["code"], -32601);
    }

    #[test]
    fn lista_as_ferramentas_com_schema() {
        let r = handle(&json!({"jsonrpc":"2.0","id":4,"method":"tools/list"})).unwrap();
        let names: Vec<_> = r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            ["spawn_agents", "list_agents", "wait_for_agents", "read_agent_result", "send_to_agent", "close_agent", "k8s_contexts", "k8s_audit", "azure_audit", "k8s_compare", "save_investigation"]
        );
        for t in r["result"]["tools"].as_array().unwrap() {
            assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
        }
    }

    #[test]
    fn auditoria_devolve_p0_p1_inteiros_e_p2_contados_por_regra() {
        let f = |sev: &str, regra: &str| json!({ "severidade": sev, "regra": regra, "titulo": "t", "recurso": "r", "evidencia": "e", "recomendacao": "x" });
        let mut out = json!({
            "resumo": { "P1": 1, "P2": 3 },
            "achados": [f("P1", "pods.crash"), f("P2", "recursos.sem-limits"), f("P2", "recursos.sem-limits"), f("P2", "")],
            "comparacao": { "novos": [f("P2", "seguranca.root"), f("P0", "pods.pending")], "resolvidos": [] }
        });
        count_p2(&mut out, true);
        assert_eq!(out["achados"].as_array().unwrap().len(), 1);
        assert_eq!(out["achados"][0]["regra"], "pods.crash");
        assert_eq!(out["p2_por_regra"], json!({ "recursos.sem-limits": 2, "t": 1 }), "regra vazia cai no título");
        assert!(out["p2_nota"].as_str().unwrap().contains("relatório salvo"));
        assert_eq!(out["resumo"]["P2"], 3, "o resumo continua contando tudo");
        assert_eq!(out["comparacao"]["novos"].as_array().unwrap().len(), 1);
        assert_eq!(out["comparacao"]["novos_p2_por_regra"], json!({ "seguranca.root": 1 }));
        assert!(out["comparacao"].get("resolvidos_p2_por_regra").is_none());

        let mut sem_p2 = json!({ "achados": [f("P0", "a")] });
        count_p2(&mut sem_p2, false);
        assert!(sem_p2.get("p2_por_regra").is_none() && sem_p2.get("p2_nota").is_none(), "{sem_p2}");

        let mut muitos = json!({ "achados": vec![f("P1", "a"); MAX_FINDINGS_RETURNED + 5] });
        count_p2(&mut muitos, false);
        assert_eq!(muitos["achados"].as_array().unwrap().len(), MAX_FINDINGS_RETURNED);
        assert_eq!(muitos["achados_omitidos"], 5);
    }

    #[test]
    fn ferramenta_desconhecida_e_recusada_sem_tocar_no_socket() {
        let r = handle(&json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"rm_rf","arguments":{}}})).unwrap();
        assert_eq!(r["error"]["code"], -32602);
    }
}
