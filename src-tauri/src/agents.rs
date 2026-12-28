//! Ferramentas do MCP, executadas dentro do app.
//!
//! Regras: as ferramentas só enxergam e controlam painéis abertos por elas
//! (`Origin::Agent`); terminais que o usuário abriu à mão ficam de fora. E
//! só abrem agentes do usuário (`meus_agentes`): nunca um Claude genérico.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::{App, Kind, Origin, PaneView, SpawnRequest};

const DEFAULT_WAIT: u64 = 50;
const MAX_WAIT: u64 = 60;

/// Vai no system prompt de todo agente aberto por spawn_agents. Sem ele, o
/// CLAUDE.md do usuário faz cada agente carregar a skill de processo
/// (plano, worklog, diagrama), que ocupa o contexto em toda chamada.
pub const SUBAGENT_PROMPT: &str = "Você é um sub-agente aberto pelo Colmeia: outro Claude dividiu um trabalho e vai ler só a sua resposta final. \
Faça apenas a tarefa recebida e termine com a resposta no formato que ela pedir. \
Não carregue a skill fluxo-rigoroso nem outra de processo, e não escreva plano, worklog, diagrama Excalidraw nem resumo de processo: isso fica com quem abriu você. \
Se a tarefa alterar código, rode os testes do que mudou e cite a saída na resposta. \
Se gravar relatório em arquivo (HTML, por exemplo), termine a resposta com uma linha `RELATORIO: <caminho completo do arquivo>` para cada um, \
e uma linha `DADOS: <caminho completo>` para cada JSON de dados do relatório: é assim que eles chegam a quem abriu você.";

// Campo desconhecido é erro: um `kube_context` de quem lembra da 0.5.0
// abriria um agente sem cluster preso, sem ninguém saber.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentSpec {
    agent: String,
    task: String,
    name: Option<String>,
    cwd: Option<String>,
    /// Caminhos de imagens para o agente ver.
    #[serde(default)]
    images: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnArgs {
    agents: Vec<AgentSpec>,
    cwd: Option<String>,
    #[serde(default)]
    worktree: bool,
    permission_mode: Option<String>,
}

pub fn handle(app: &App, name: &str, args: Value, caller_cwd: &str, caller_is_agent: bool) -> Result<Value, String> {
    match name {
        "spawn_agents" => spawn(app, serde_json::from_value(args).map_err(|e| format!("argumentos inválidos: {e}"))?, caller_cwd, caller_is_agent),
        "available_agents" => crate::meus_agentes::current().map(|c| {
            let mut v = json!(c);
            // Regras do usuário para quem delega: só aqui, nunca no prompt dos agentes.
            if let Some(rules) = c.rules() {
                v["rules"] = json!(rules);
            }
            v
        }),
        "list_agents" => Ok(json!({ "agents": app.views(Some(Origin::Agent)) })),
        "wait_for_agents" => wait(app, &args),
        "read_agent_result" => {
            let id = agent_id(app, &args["id"])?;
            let v = app.view(id).ok_or("agente não encontrado")?;
            let result = app.mgr.last_result(id.into()).ok().flatten();
            let text = result.as_deref().unwrap_or_default();
            let reports = crate::relatorio::mentioned(text, &v.meta.cwd);
            // Linhas DADOS: JSON validado e resumido. É dado do agente: os
            // itens de fora_do_escopo são sugestões para o usuário decidir.
            let names: Option<Vec<String>> = crate::meus_agentes::current().ok().map(|c| c.agents.into_iter().map(|a| a.name).collect());
            let data: Vec<Value> = crate::relatorio::data_mentioned(text, &v.meta.cwd)
                .iter()
                .map(|p| crate::relatorio::data_summary(p, names.as_deref()))
                .collect();
            Ok(json!({ "id": id, "status": v.status, "result": result, "reports": reports, "data": data }))
        }
        "build_full_report" => full_report(app, &args, caller_cwd),
        "send_to_agent" => {
            let id = agent_id(app, &args["id"])?;
            let text = args["text"].as_str().ok_or("text é obrigatório")?;
            let images: Vec<String> = match args.get("images").filter(|v| !v.is_null()) {
                Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("images inválido: {e}"))?,
                None => vec![],
            };
            let images = crate::imagens::import(&images, Path::new(caller_cwd))?;
            app.send_line(id, &crate::imagens::with_paths(text, &images))?;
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

fn spawn(app: &App, args: SpawnArgs, caller_cwd: &str, caller_is_agent: bool) -> Result<Value, String> {
    if args.agents.is_empty() {
        return Err("informe ao menos um agente".into());
    }
    let permission_mode = agent_mode(args.permission_mode.as_deref())?;
    let free = app.free_slots();
    if args.agents.len() > free {
        return Err(format!("o grid tem {free} lugar(es) livre(s) de 16; peça no máximo {free} agente(s) ou feche painéis"));
    }
    let base = args.cwd.as_deref().unwrap_or(caller_cwd);
    let catalog = crate::meus_agentes::current()?;

    // Resolve tudo antes de abrir qualquer painel: um erro no 4º agente não
    // pode deixar 3 abertos pela metade.
    let mut plan = Vec::new();
    for (i, a) in args.agents.iter().enumerate() {
        if a.task.trim().is_empty() {
            return Err(format!("agente {}: task vazia", i + 1));
        }
        let agent = catalog.resolve(&a.agent).map_err(|e| format!("agente {}: {e}", i + 1))?;
        let cwd = PathBuf::from(a.cwd.as_deref().unwrap_or(base));
        if !cwd.is_dir() {
            return Err(format!("agente {}: pasta '{}' não existe", i + 1, cwd.display()));
        }
        let short = agent.split(':').next_back().unwrap_or_default().to_string();
        let name = a.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or(short);
        plan.push((name, cwd, a.task.clone(), agent));
    }
    for (i, a) in args.agents.iter().enumerate() {
        let images = crate::imagens::import(&a.images, Path::new(caller_cwd)).map_err(|e| format!("agente {}: {e}", i + 1))?;
        plan[i].2 = crate::imagens::with_paths(&a.task, &images);
    }
    let mut worktrees = vec![None; plan.len()];
    if args.worktree {
        for (i, (name, cwd, ..)) in plan.iter().enumerate() {
            worktrees[i] = Some(create_worktree(cwd, name)?);
        }
    }

    let mut out = Vec::new();
    for ((name, cwd, task, agent), wt) in plan.into_iter().zip(worktrees) {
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
            agent: Some(agent.clone()),
            nested: caller_is_agent,
            resume: None,
            history: vec![],
            extra_args: extra,
        })?;
        app.announce_created(&view);
        out.push(json!({ "id": view.meta.id, "name": name, "agent": agent, "cwd": cwd, "branch": branch }));
    }
    Ok(json!({
        "agents": out,
        "next": "Call wait_for_agents with these ids, then read_agent_result for each."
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
            let agents: Vec<Value> = views.iter().map(|v| brief(app, v)).collect();
            return Ok(json!({ "settled": settled, "agents": agents, "needs_you": needs_you }));
        }
        thread::sleep(Duration::from_millis(250));
    }
}

/// O que wait_for_agents devolve de cada agente. Quem espera já tem a
/// tarefa e a pasta (deu no spawn_agents); repetir isso a cada espera só
/// gasta contexto. list_agents continua com tudo.
fn brief_fields(v: &PaneView) -> Value {
    json!({ "id": v.meta.id, "name": v.meta.name, "status": v.status })
}

fn brief(app: &App, v: &PaneView) -> Value {
    let mut b = brief_fields(v);
    // Agente concluído entrega os relatórios que citou (linhas RELATORIO:).
    if matches!(v.status, colmeia_core::Status::Done) {
        let result = app.mgr.last_result(v.meta.id.into()).ok().flatten().unwrap_or_default();
        let reports = crate::relatorio::mentioned(&result, &v.meta.cwd);
        if !reports.is_empty() {
            b["reports"] = json!(reports);
        }
    }
    b
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtraReport {
    name: String,
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FullReportArgs {
    ids: Option<Vec<u64>>,
    dir: Option<String>,
    #[serde(default)]
    files: Vec<ExtraReport>,
}

/// Junta os relatórios dos agentes (abertos e já fechados) num
/// `relatorio-completo_DD-MM-AAAA.html`, com um menu por agente.
fn full_report(app: &App, args: &Value, caller_cwd: &str) -> Result<Value, String> {
    use crate::relatorio::{attach_reports, output_path, render, Section};
    let args: FullReportArgs = serde_json::from_value(args.clone()).map_err(|e| format!("argumentos inválidos: {e}"))?;
    let mut all: Vec<(PaneView, Option<String>)> = app
        .closed
        .lock()
        .expect("fechados")
        .iter()
        .map(|c| (c.view.clone(), c.result.clone()))
        .collect();
    for v in app.views(Some(Origin::Agent)) {
        let r = app.mgr.last_result(v.meta.id.into()).ok().flatten();
        all.push((v, r));
    }
    all.sort_by_key(|(v, _)| v.meta.id);
    let chosen: Vec<(PaneView, Option<String>)> = match &args.ids {
        Some(ids) => {
            if let Some(missing) = ids.iter().find(|id| !all.iter().any(|(v, _)| v.meta.id == **id)) {
                return Err(format!("agente {missing} não existe nesta execução do Colmeia"));
            }
            all.into_iter().filter(|(v, _)| ids.contains(&v.meta.id)).collect()
        }
        None => all,
    };
    let status = |v: &PaneView| {
        let state = serde_json::to_value(&v.status).ok().and_then(|s| s["state"].as_str().map(str::to_string)).unwrap_or_default();
        match state.as_str() {
            "done" => "concluído",
            "working" => "trabalhando",
            "needs_you" => "precisava de você",
            "exited" => "encerrado",
            "idle" => "parado",
            "starting" => "iniciando",
            other => other,
        }
        .to_string()
    };
    let mut sections: Vec<Section> = chosen
        .iter()
        .map(|(v, result)| Section {
            name: v.meta.name.clone().unwrap_or_else(|| v.meta.title.clone()),
            agent: v.meta.agent.clone().unwrap_or_default(),
            status: status(v),
            task: v.meta.task.clone().unwrap_or_default(),
            cwd: v.meta.cwd.clone(),
            started: std::time::UNIX_EPOCH + Duration::from_secs(v.meta.started_at),
            result: result.clone(),
            reports: vec![],
        })
        .collect();
    attach_reports(&mut sections);
    for f in &args.files {
        let p = PathBuf::from(&f.path);
        if !p.is_file() {
            return Err(format!("files: '{}' não existe", f.path));
        }
        sections.push(Section {
            name: f.name.clone(),
            agent: String::new(),
            status: "relatório informado".into(),
            task: String::new(),
            cwd: p.parent().map(Path::to_path_buf).unwrap_or_default(),
            started: std::time::UNIX_EPOCH,
            result: None,
            reports: vec![p],
        });
    }
    if sections.is_empty() {
        return Err("nenhum agente nem relatório para juntar; abra agentes com spawn_agents ou passe files".into());
    }
    // Pasta: a pedida; senão a dos agentes, se for uma só; senão a de quem pediu.
    let dir = match &args.dir {
        Some(d) => PathBuf::from(d),
        None => {
            let first = sections[0].cwd.clone();
            if sections.iter().all(|s| s.cwd == first) { first } else { PathBuf::from(caller_cwd) }
        }
    };
    if !dir.is_dir() {
        return Err(format!("pasta '{}' não existe", dir.display()));
    }
    let now = chrono::Local::now();
    let path = output_path(&dir, &now.format("%d-%m-%Y").to_string());
    let html = render(&now.format("%d/%m/%Y").to_string(), &sections);
    std::fs::write(&path, html).map_err(|e| format!("não foi possível gravar {}: {e}", path.display()))?;
    let agents: Vec<Value> = sections
        .iter()
        .map(|s| json!({ "name": s.name, "agent": s.agent, "status": s.status, "reports": s.reports, "only_final_answer": s.reports.is_empty() }))
        .collect();
    Ok(json!({ "path": path, "agents": agents }))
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
        let _ = std::fs::remove_dir_all(a.parent().unwrap());
        let _ = std::fs::remove_dir_all(&r);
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
                agent: None,
                nested: false,
                started_at: 0,
            },
            status: colmeia_core::Status::NeedsYou { reason: colmeia_core::NeedsYouReason::Permission, message: Some("aprovar comando?".into()) },
        };
        let b = brief_fields(&v);
        assert_eq!(b["id"], 7);
        assert_eq!(b["name"], "h1");
        assert_eq!(b["status"]["message"], "aprovar comando?", "{b}");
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
    fn campos_de_cluster_e_azure_sao_recusados_em_vez_de_ignorados() {
        let ok: SpawnArgs = serde_json::from_value(json!({ "agents": [{ "agent": "k8s-auditor", "task": "x" }], "worktree": true })).unwrap();
        assert!(ok.worktree && ok.agents.len() == 1);
        for args in [
            json!({ "agents": [{ "agent": "a", "task": "x" }], "kube_context": "aks-prod" }),
            json!({ "agents": [{ "agent": "a", "task": "x", "azure_subscription": "s" }] }),
            json!({ "agents": [{ "agent": "a", "task": "x" }], "profile": "livre" }),
        ] {
            let e = serde_json::from_value::<SpawnArgs>(args.clone()).err().map(|e| e.to_string()).unwrap_or_default();
            assert!(e.contains("unknown field"), "{args} → {e}");
        }
    }

    #[test]
    fn pedido_sem_agente_do_usuario_e_recusado() {
        // Sem `agent` não existe "Claude genérico": o pedido nem é lido.
        let e = serde_json::from_value::<SpawnArgs>(json!({ "agents": [{ "task": "x" }] })).err().unwrap().to_string();
        assert!(e.contains("missing field `agent`"), "{e}");
    }

    #[test]
    fn worktree_fora_de_repositorio_explica_o_erro() {
        let d = std::env::temp_dir().join(format!("colmeia-sem-git-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let err = create_worktree(&d, "x").unwrap_err();
        assert!(err.contains("não está num repositório git"), "{err}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
