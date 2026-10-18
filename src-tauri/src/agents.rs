//! Ferramentas do MCP, executadas dentro do app.
//!
//! Regra: as ferramentas só enxergam e controlam painéis abertos por elas
//! (`Origin::Agent`). Terminais que o usuário abriu à mão ficam de fora.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::{App, Kind, Origin, PaneView, SpawnRequest};
use crate::policy::{self, AzureBinding, KubeBinding, Profile};

const DEFAULT_WAIT: u64 = 50;
const MAX_WAIT: u64 = 60;

/// Vai no system prompt de todo agente aberto por spawn_agents. Sem ele, o
/// CLAUDE.md do usuário faz cada agente carregar a skill de processo
/// (plano, worklog, diagrama), que ocupa o contexto em toda chamada.
pub const SUBAGENT_PROMPT: &str = "Você é um sub-agente aberto pelo Colmeia: outro Claude dividiu um trabalho e vai ler só a sua resposta final. \
Faça apenas a tarefa recebida e termine com a resposta no formato que ela pedir. \
Não carregue a skill fluxo-rigoroso nem outra de processo, e não escreva plano, worklog, diagrama Excalidraw nem resumo de processo: isso fica com quem abriu você. \
Se a tarefa alterar código, rode os testes do que mudou e cite a saída na resposta.";

#[derive(Deserialize)]
struct AgentSpec {
    task: String,
    name: Option<String>,
    cwd: Option<String>,
    kube_context: Option<String>,
    azure_subscription: Option<String>,
    profile: Option<String>,
}

#[derive(Deserialize)]
struct SpawnArgs {
    agents: Vec<AgentSpec>,
    cwd: Option<String>,
    #[serde(default)]
    worktree: bool,
    permission_mode: Option<String>,
    /// Contexto do kubeconfig para todos os agentes (cada um pode trocar).
    kube_context: Option<String>,
    /// Assinatura do Azure (id ou nome) para todos os agentes.
    azure_subscription: Option<String>,
    profile: Option<String>,
}

fn parse_profile(s: Option<&str>) -> Result<Option<Profile>, String> {
    s.map(|p| Profile::parse(p).ok_or_else(|| format!("profile '{p}' não existe; use leitura, aprovacao ou livre"))).transpose()
}

/// `caller`: quem chamou, segundo o `colmeia mcp` (que lê o ambiente do
/// Claude que o iniciou). `{"orquestrador": true}` vem de um orquestrador
/// de playbook.
pub fn handle(app: &App, name: &str, args: Value, caller_cwd: &str, caller: &Value) -> Result<Value, String> {
    match name {
        "spawn_agents" => {
            let orchestrator = (caller["orquestrador"] == true).then(|| caller["orquestrador_id"].as_str().unwrap_or_default());
            spawn(app, serde_json::from_value(args).map_err(|e| format!("argumentos inválidos: {e}"))?, caller_cwd, orchestrator)
        }
        "list_agents" => Ok(json!({ "agents": app.views(Some(Origin::Agent)) })),
        "wait_for_agents" => wait(app, &args),
        "read_agent_result" => {
            let id = agent_id(app, &args["id"])?;
            let v = app.view(id).ok_or("agente não encontrado")?;
            Ok(json!({ "id": id, "status": v.status, "result": app.mgr.last_result(id.into()).ok().flatten() }))
        }
        "send_to_agent" => {
            let id = agent_id(app, &args["id"])?;
            let text = args["text"].as_str().ok_or("text é obrigatório")?;
            app.send_line(id, text)?;
            Ok(json!({ "id": id, "sent": true }))
        }
        "close_agent" => {
            let id = agent_id(app, &args["id"])?;
            app.close(id, true)?;
            Ok(json!({ "id": id, "closed": true }))
        }
        other => Err(format!("ferramenta desconhecida: {other}")),
    }
}

fn agent_id(app: &App, v: &Value) -> Result<u64, String> {
    let id = v.as_u64().ok_or("id deve ser um número")?;
    match app.view(id) {
        Some(PaneView { meta, .. }) if meta.origin == Origin::Agent => Ok(id),
        Some(_) => Err(format!("o painel {id} não foi aberto pelo MCP; só agentes abertos por spawn_agents podem ser controlados")),
        None => Err(format!("agente {id} não existe (já foi fechado?)")),
    }
}

/// Modo de permissão de um agente aberto pelo MCP. Sem pedido explícito é
/// `default` (manual): o padrão das sessões interativas do Claude Code
/// (v2.1.283+) é `auto`, em que um classificador aprova no lugar do
/// usuário, e um agente aberto por outro modelo não deve herdar isso.
/// `bypassPermissions`, `auto` e `dontAsk` nunca são aceitos daqui.
fn agent_mode(requested: Option<&str>) -> Result<String, String> {
    match requested.unwrap_or("default") {
        m @ ("default" | "acceptEdits" | "plan") => Ok(m.to_string()),
        m => Err(format!("permission_mode '{m}' não permitido; use default, acceptEdits ou plan")),
    }
}

/// Agente aberto por um orquestrador de playbook: sempre perfil leitura e
/// sempre preso a um contexto ou a uma assinatura do Azure. Imposto aqui,
/// não no prompt dele.
fn orchestrator_profile(requested: Option<Profile>, has_target: bool) -> Result<Profile, String> {
    if !has_target {
        return Err("o orquestrador de playbook só abre agentes presos a um contexto ou a uma assinatura: informe kube_context ou azure_subscription".into());
    }
    match requested {
        None | Some(Profile::Leitura) => Ok(Profile::Leitura),
        Some(p) => Err(format!("o orquestrador de playbook só abre agentes no perfil leitura (pedido: '{}')", p.as_str())),
    }
}

/// `orchestrator`: id do orquestrador de playbook que pediu, se for um.
fn spawn(app: &App, args: SpawnArgs, caller_cwd: &str, orchestrator: Option<&str>) -> Result<Value, String> {
    let from_orchestrator = orchestrator.is_some();
    if args.agents.is_empty() {
        return Err("informe ao menos um agente".into());
    }
    let permission_mode = agent_mode(args.permission_mode.as_deref())?;
    let free = app.free_slots();
    if args.agents.len() > free {
        return Err(format!("o grid tem {free} lugar(es) livre(s) de 16; peça no máximo {free} agente(s) ou feche painéis"));
    }
    let base = args.cwd.as_deref().unwrap_or(caller_cwd);
    let envs = policy::load_environments();
    let default_profile = parse_profile(args.profile.as_deref())?;
    let mut known_contexts: Option<Vec<String>> = None;
    let mut az: Option<crate::azure::Az> = None;

    // Resolve tudo antes de abrir qualquer painel: um erro no 4º agente não
    // pode deixar 3 abertos pela metade.
    let mut plan = Vec::new();
    for (i, a) in args.agents.iter().enumerate() {
        if a.task.trim().is_empty() {
            return Err(format!("agente {}: task vazia", i + 1));
        }
        let cwd = PathBuf::from(a.cwd.as_deref().unwrap_or(base));
        if !cwd.is_dir() {
            return Err(format!("agente {}: pasta '{}' não existe", i + 1, cwd.display()));
        }
        let name = a.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("agente-{}", i + 1));
        let ctx = a.kube_context.as_deref().or(args.kube_context.as_deref());
        let sub = a.azure_subscription.as_deref().or(args.azure_subscription.as_deref());
        if ctx.is_some() && sub.is_some() {
            return Err(format!("agente {}: informe kube_context ou azure_subscription, não os dois", i + 1));
        }
        let requested = parse_profile(a.profile.as_deref())?.or(default_profile);
        let requested = if from_orchestrator {
            Some(orchestrator_profile(requested, ctx.is_some() || sub.is_some()).map_err(|e| format!("agente {}: {e}", i + 1))?)
        } else {
            requested
        };
        let azure = match sub {
            Some(sub) => {
                if requested.is_some_and(|p| p != Profile::Leitura) {
                    return Err(format!("agente {}: agentes do Azure só existem no perfil leitura", i + 1));
                }
                if az.is_none() {
                    az = Some(crate::azure::Az::find()?);
                }
                let (id, name) = crate::azure::subscription(az.as_ref().expect("az acabou de ser lido"), Some(sub))
                    .map_err(|e| format!("agente {}: {e}", i + 1))?;
                Some(AzureBinding { subscription: id, name })
            }
            None => None,
        };
        let kube = match ctx {
            Some(ctx) => {
                if known_contexts.is_none() {
                    known_contexts = Some(crate::kube::kubectl().and_then(|k| crate::kube::contexts(&k))?);
                }
                if !known_contexts.as_ref().is_some_and(|all| all.iter().any(|c| c == ctx)) {
                    return Err(format!("agente {}: contexto '{ctx}' não existe no kubeconfig", i + 1));
                }
                Some(policy::resolve(ctx, requested, &envs).map_err(|e| format!("agente {}: {e}", i + 1))?)
            }
            None if azure.is_none() && (a.profile.is_some() || args.profile.is_some()) => {
                return Err(format!("agente {}: profile só vale com kube_context ou azure_subscription", i + 1));
            }
            None => None,
        };
        plan.push((name, cwd, a.task.clone(), kube, azure));
    }
    // Só depois de validar tudo: um pedido recusado não gasta o teto.
    if let Some(id) = orchestrator {
        app.reserve_agents(id, plan.len())?;
    }
    let mut worktrees = vec![None; plan.len()];
    if args.worktree {
        for (i, (name, cwd, ..)) in plan.iter().enumerate() {
            worktrees[i] = Some(create_worktree(cwd, name)?);
        }
    }

    let mut out = Vec::new();
    for ((name, cwd, task, kube, azure), wt) in plan.into_iter().zip(worktrees) {
        let (cwd, branch) = match wt {
            Some((path, branch)) => (path, Some(branch)),
            None => (cwd, None),
        };
        // "--" encerra as opções: uma tarefa começando com "-" não vira flag.
        let extra = vec!["--".to_string(), task.clone()];
        let view = app.spawn(SpawnRequest {
            kind: Kind::Claude,
            shell: None,
            cwd: cwd.clone(),
            origin: Origin::Agent,
            name: Some(name.clone()),
            task: Some(task),
            branch: branch.clone(),
            permission_mode: Some(permission_mode.clone()),
            resume: None,
            history: vec![],
            extra_args: extra,
            kube: kube.clone(),
            azure: azure.clone(),
            orchestrator: false,
            agent_budget: 0,
        })?;
        app.announce_created(&view);
        let mut item = json!({ "id": view.meta.id, "name": name, "cwd": cwd, "branch": branch });
        if let Some(KubeBinding { context, env, profile }) = &kube {
            item["kube"] = json!({ "context": context, "env": env.label(), "profile": profile.as_str(), "permission_mode": view.meta.permission_mode });
        }
        if let Some(AzureBinding { subscription, name }) = &azure {
            item["azure"] = json!({ "subscription": subscription, "name": name, "profile": "leitura", "permission_mode": view.meta.permission_mode });
        }
        if !view.meta.credentials.is_empty() {
            item["warning"] = json!(format!(
                "a pasta tem arquivos com cara de credencial, que o agente pode ler: {}. Tire-os da pasta antes de apontar agentes a ambientes reais.",
                view.meta.credentials.join(", ")
            ));
        }
        out.push(item);
    }
    Ok(json!({
        "agents": out,
        "next": "Call wait_for_agents with these ids, then read_agent_result for each. Tell the user about any warning."
    }))
}

fn wait(app: &App, args: &Value) -> Result<Value, String> {
    let ids: Vec<u64> = match args.get("ids").and_then(|v| v.as_array()) {
        Some(list) => list.iter().map(|v| agent_id(app, v)).collect::<Result<_, _>>()?,
        None => app.views(Some(Origin::Agent)).iter().map(|v| v.meta.id).collect(),
    };
    if ids.is_empty() {
        return Ok(json!({ "settled": true, "agents": [], "note": "nenhum agente aberto" }));
    }
    let timeout = Duration::from_secs(args["timeout_seconds"].as_u64().unwrap_or(DEFAULT_WAIT).clamp(1, MAX_WAIT));
    let deadline = Instant::now() + timeout;
    loop {
        // Agente fechado no meio da espera conta como resolvido.
        let views: Vec<PaneView> = ids.iter().filter_map(|id| app.view(*id)).collect();
        let settled = views.iter().all(|v| v.status.is_settled());
        if settled || Instant::now() >= deadline {
            let needs_you: Vec<u64> = views
                .iter()
                .filter(|v| matches!(v.status, colmeia_core::Status::NeedsYou { .. }))
                .map(|v| v.meta.id)
                .collect();
            let agents: Vec<Value> = views.iter().map(brief).collect();
            return Ok(json!({ "settled": settled, "agents": agents, "needs_you": needs_you }));
        }
        thread::sleep(Duration::from_millis(250));
    }
}

/// O que wait_for_agents devolve de cada agente. Quem espera já tem a
/// tarefa e a pasta (deu no spawn_agents); repetir isso a cada espera só
/// gasta contexto. list_agents continua com tudo.
fn brief(v: &PaneView) -> Value {
    json!({ "id": v.meta.id, "name": v.meta.name, "status": v.status })
}

/// Cria `<repo>.colmeia-worktrees/<nome>` ao lado do repositório, num branch
/// novo `colmeia/<nome>`. Nunca apaga nada: o trabalho do agente fica lá.
fn create_worktree(cwd: &Path, name: &str) -> Result<(PathBuf, String), String> {
    let git = |args: &[&str], dir: &Path| -> Result<String, String> {
        let out = crate::app::no_console(&mut Command::new("git"))
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .map_err(|e| format!("git não pôde ser executado: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
        }
    };
    let root = PathBuf::from(git(&["rev-parse", "--show-toplevel"], cwd).map_err(|_| {
        format!("'{}' não está num repositório git; worktree=true exige um", cwd.display())
    })?);
    let repo = root.file_name().and_then(|n| n.to_str()).unwrap_or("repo");
    let parent = root.parent().ok_or("repositório na raiz do sistema")?;
    let base = parent.join(format!("{repo}.colmeia-worktrees"));
    let slug: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let slug = slug.trim_matches('-').to_string();
    let slug = if slug.is_empty() { "agente".to_string() } else { slug };
    for n in 0..100 {
        let tag = if n == 0 { slug.clone() } else { format!("{slug}-{n}") };
        let path = base.join(&tag);
        let branch = format!("colmeia/{tag}");
        let branch_exists = git(&["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")], &root).is_ok();
        if path.exists() || branch_exists {
            continue;
        }
        std::fs::create_dir_all(&base).map_err(|e| format!("não foi possível criar {}: {e}", base.display()))?;
        git(&["worktree", "add", "-b", &branch, &path.display().to_string()], &root)?;
        return Ok((path, branch));
    }
    Err(format!("não achei nome livre para o worktree de '{name}'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("colmeia-wt-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(d.with_file_name(format!("{}.colmeia-worktrees", d.file_name().unwrap().to_str().unwrap())));
        std::fs::create_dir_all(&d).unwrap();
        let run = |a: &[&str]| assert!(Command::new("git").arg("-C").arg(&d).args(a).output().unwrap().status.success(), "{a:?}");
        run(&["init", "-q"]);
        run(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]);
        d
    }

    #[test]
    fn cria_worktrees_com_nomes_unicos_e_branch_proprio() {
        let r = repo("ok");
        let (a, ba) = create_worktree(&r, "Testes Auth!").unwrap();
        let (b, bb) = create_worktree(&r, "Testes Auth!").unwrap();
        assert!(a.ends_with("testes-auth") && b.ends_with("testes-auth-1"), "{a:?} {b:?}");
        assert_eq!((ba.as_str(), bb.as_str()), ("colmeia/testes-auth", "colmeia/testes-auth-1"));
        assert!(a.join(".git").exists());
        assert!(a.parent().unwrap().file_name().unwrap().to_str().unwrap().ends_with(".colmeia-worktrees"));
    }

    #[test]
    fn espera_devolve_so_id_nome_e_status_sem_repetir_a_tarefa() {
        let v = PaneView {
            meta: crate::app::PaneMeta {
                id: 7,
                kind: Kind::Claude,
                origin: Origin::Agent,
                title: "h1".into(),
                cwd: PathBuf::from("C:/x"),
                name: Some("h1".into()),
                task: Some("tarefa longa ".repeat(100)),
                branch: None,
                shell: None,
                claude_session: Some("sessao".into()),
                permission_mode: Some("dontAsk".into()),
                kube: None,
                azure: None,
                credentials: vec!["chave.pem".into()],
                orchestrator: false,
                kubeconfig: None,
            },
            status: colmeia_core::Status::NeedsYou { reason: colmeia_core::NeedsYouReason::Permission, message: Some("aprovar kubectl?".into()) },
        };
        let b = brief(&v);
        assert_eq!(b["id"], 7);
        assert_eq!(b["name"], "h1");
        assert_eq!(b["status"]["message"], "aprovar kubectl?", "{b}");
        assert_eq!(b.as_object().unwrap().len(), 3, "{b}");
    }

    #[test]
    fn agente_sem_modo_nasce_manual_e_modos_perigosos_sao_recusados() {
        assert_eq!(agent_mode(None).unwrap(), "default");
        assert_eq!(agent_mode(Some("plan")).unwrap(), "plan");
        for m in ["auto", "bypassPermissions", "dontAsk", ""] {
            assert!(agent_mode(Some(m)).unwrap_err().contains("não permitido"), "{m}");
        }
    }

    #[test]
    fn orquestrador_de_playbook_so_abre_agentes_de_leitura_presos_a_um_contexto() {
        assert_eq!(orchestrator_profile(None, true).unwrap(), Profile::Leitura);
        assert_eq!(orchestrator_profile(Some(Profile::Leitura), true).unwrap(), Profile::Leitura);
        assert!(orchestrator_profile(Some(Profile::Livre), true).unwrap_err().contains("perfil leitura"));
        assert!(orchestrator_profile(Some(Profile::Aprovacao), true).unwrap_err().contains("perfil leitura"));
        assert!(orchestrator_profile(None, false).unwrap_err().contains("kube_context ou azure_subscription"));
    }

    #[test]
    fn worktree_fora_de_repositorio_explica_o_erro() {
        let d = std::env::temp_dir().join(format!("colmeia-sem-git-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let err = create_worktree(&d, "x").unwrap_err();
        assert!(err.contains("não está num repositório git"), "{err}");
    }
}
