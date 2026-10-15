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

const DEFAULT_WAIT: u64 = 50;
const MAX_WAIT: u64 = 60;

#[derive(Deserialize)]
struct AgentSpec {
    task: String,
    name: Option<String>,
    cwd: Option<String>,
}

#[derive(Deserialize)]
struct SpawnArgs {
    agents: Vec<AgentSpec>,
    cwd: Option<String>,
    #[serde(default)]
    worktree: bool,
    permission_mode: Option<String>,
}

pub fn handle(app: &App, name: &str, args: Value, caller_cwd: &str) -> Result<Value, String> {
    match name {
        "spawn_agents" => spawn(app, serde_json::from_value(args).map_err(|e| format!("argumentos inválidos: {e}"))?, caller_cwd),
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

fn spawn(app: &App, args: SpawnArgs, caller_cwd: &str) -> Result<Value, String> {
    if args.agents.is_empty() {
        return Err("informe ao menos um agente".into());
    }
    if let Some(m) = &args.permission_mode {
        if !["default", "acceptEdits", "plan"].contains(&m.as_str()) {
            return Err(format!("permission_mode '{m}' não permitido; use default, acceptEdits ou plan"));
        }
    }
    let free = app.free_slots();
    if args.agents.len() > free {
        return Err(format!("o grid tem {free} lugar(es) livre(s) de 16; peça no máximo {free} agente(s) ou feche painéis"));
    }
    let base = args.cwd.as_deref().unwrap_or(caller_cwd);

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
        plan.push((name, cwd, a.task.clone()));
    }
    let mut worktrees = vec![None; plan.len()];
    if args.worktree {
        for (i, (name, cwd, _)) in plan.iter().enumerate() {
            worktrees[i] = Some(create_worktree(cwd, name)?);
        }
    }

    let mut out = Vec::new();
    for ((name, cwd, task), wt) in plan.into_iter().zip(worktrees) {
        let (cwd, branch) = match wt {
            Some((path, branch)) => (path, Some(branch)),
            None => (cwd, None),
        };
        let mut extra = Vec::new();
        if let Some(m) = &args.permission_mode {
            extra.extend(["--permission-mode".to_string(), m.clone()]);
        }
        // "--" encerra as opções: uma tarefa começando com "-" não vira flag.
        extra.extend(["--".to_string(), task.clone()]);
        let view = app.spawn(SpawnRequest {
            kind: Kind::Claude,
            shell: None,
            cwd: cwd.clone(),
            origin: Origin::Agent,
            name: Some(name.clone()),
            task: Some(task),
            branch: branch.clone(),
            extra_args: extra,
        })?;
        app.announce_created(&view);
        out.push(json!({ "id": view.meta.id, "name": name, "cwd": cwd, "branch": branch }));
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
            return Ok(json!({ "settled": settled, "agents": views, "needs_you": needs_you }));
        }
        thread::sleep(Duration::from_millis(250));
    }
}

/// Cria `<repo>.colmeia-worktrees/<nome>` ao lado do repositório, num branch
/// novo `colmeia/<nome>`. Nunca apaga nada: o trabalho do agente fica lá.
fn create_worktree(cwd: &Path, name: &str) -> Result<(PathBuf, String), String> {
    let git = |args: &[&str], dir: &Path| -> Result<String, String> {
        let out = Command::new("git")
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
    fn worktree_fora_de_repositorio_explica_o_erro() {
        let d = std::env::temp_dir().join(format!("colmeia-sem-git-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let err = create_worktree(&d, "x").unwrap_err();
        assert!(err.contains("não está num repositório git"), "{err}");
    }
}
