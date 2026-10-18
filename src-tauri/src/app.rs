//! Estado do app: o gerenciador de PTYs do core mais o que a interface e o
//! MCP precisam saber de cada painel (título, origem, tarefa...).

use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use colmeia_core::{resolve_program, PaneManager, SpawnSpec, Status};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::policy::{self, AzureBinding, KubeBinding, Profile};
use crate::{credscan, kube, paths, session};

pub const MAX_PANES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Shell,
    Claude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// Aberto pelo usuário na interface.
    User,
    /// Aberto pelo MCP (spawn_agents).
    Agent,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaneMeta {
    pub id: u64,
    pub kind: Kind,
    pub origin: Origin,
    pub title: String,
    pub cwd: PathBuf,
    pub name: Option<String>,
    pub task: Option<String>,
    pub branch: Option<String>,
    pub shell: Option<String>,
    /// Id da sessão do Claude Code (dos hooks); permite `claude --resume`.
    pub claude_session: Option<String>,
    pub permission_mode: Option<String>,
    /// Cluster ao qual o painel está preso (contexto, ambiente, perfil).
    pub kube: Option<KubeBinding>,
    /// Assinatura do Azure à qual o painel está preso (sempre leitura).
    #[serde(default)]
    pub azure: Option<AzureBinding>,
    /// Arquivos com cara de credencial na pasta (só Claude).
    pub credentials: Vec<String>,
    /// Orquestrador de playbook (sem acesso direto ao cluster).
    pub orchestrator: bool,
    /// KUBECONFIG próprio do painel; apagado ao fechar.
    #[serde(skip)]
    pub kubeconfig: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaneView {
    #[serde(flatten)]
    pub meta: PaneMeta,
    pub status: Status,
}

pub struct SpawnRequest {
    pub kind: Kind,
    /// Shell escolhido na interface (validado contra /etc/shells).
    pub shell: Option<String>,
    pub cwd: PathBuf,
    pub origin: Origin,
    pub name: Option<String>,
    pub task: Option<String>,
    pub branch: Option<String>,
    pub permission_mode: Option<String>,
    /// Retoma esta sessão do Claude (`claude --resume <id>`).
    pub resume: Option<String>,
    /// Tela de uma sessão anterior (shells restaurados).
    pub history: Vec<u8>,
    pub extra_args: Vec<String>,
    /// Prende o painel a um contexto do kubeconfig (já resolvido).
    pub kube: Option<KubeBinding>,
    /// Prende o painel a uma assinatura do Azure (já resolvida); exclui `kube`.
    pub azure: Option<AzureBinding>,
    /// Orquestrador de playbook: settings sem shell/edição/web, modo
    /// `dontAsk`, só o MCP do Colmeia (ver `playbooks.rs`).
    pub orchestrator: bool,
    /// Quantos agentes o orquestrador pode abrir no total (0 nos demais
    /// painéis e no orquestrador restaurado de uma sessão anterior).
    pub agent_budget: usize,
}

/// Quanto tempo vale a varredura de credenciais de uma pasta (abrir 16
/// agentes na mesma pasta varre uma vez).
const CRED_CACHE: Duration = Duration::from_secs(60);

pub struct App {
    pub mgr: Arc<PaneManager>,
    panes: Mutex<HashMap<u64, PaneMeta>>,
    pub handle: AppHandle,
    /// Canal de controle (caminho do socket ou nome do pipe), passado aos
    /// painéis em COLMEIA_SOCKET para os hooks.
    pub socket: String,
    // Serializa a reserva de vagas: dois spawn_agents simultâneos não
    // podem passar juntos do limite de 16.
    spawn_lock: Mutex<()>,
    /// Último layout que a interface mandou (dockview `toJSON`).
    layout: Mutex<Option<serde_json::Value>>,
    /// Há sessão salva esperando a decisão do usuário (restaurar ou não):
    /// até lá, nada é salvo por cima dela.
    pub restore_pending: AtomicBool,
    cred_cache: Mutex<HashMap<PathBuf, (Instant, Vec<String>)>>,
    /// Orquestradores de playbook: id → (teto, agentes já abertos).
    budgets: Mutex<HashMap<String, (usize, usize)>>,
}

/// Id de cada orquestrador aberto nesta execução do app.
static NEXT_ORCHESTRATOR: AtomicU64 = AtomicU64::new(1);

/// Reserva `n` agentes no teto do orquestrador `id`, ou explica por que não.
/// O teto vem do playbook e fica no app: o `colmeia mcp` só informa o id
/// (do ambiente que o app pôs no orquestrador), nunca o número.
pub fn reserve_agents(budgets: &mut HashMap<String, (usize, usize)>, id: &str, n: usize) -> Result<(), String> {
    let Some((max, used)) = budgets.get_mut(id) else {
        return Err("este orquestrador não pode abrir agentes (retomado de uma sessão anterior ou desconhecido): rode o playbook de novo".into());
    };
    if *used + n > *max {
        return Err(format!(
            "o playbook permite no máximo {max} agente(s) no total; já foram abertos {used} e foram pedidos mais {n}. Junte as tarefas em menos agentes"
        ));
    }
    *used += n;
    Ok(())
}

impl App {
    pub fn new(mgr: Arc<PaneManager>, handle: AppHandle, socket: String) -> Self {
        Self {
            mgr,
            panes: Mutex::new(HashMap::new()),
            handle,
            socket,
            spawn_lock: Mutex::new(()),
            layout: Mutex::new(None),
            restore_pending: AtomicBool::new(session::load().is_some_and(|s| !s.panes.is_empty())),
            cred_cache: Mutex::new(HashMap::new()),
            budgets: Mutex::new(HashMap::new()),
        }
    }

    /// Arquivos com cara de credencial em `cwd` (cache curto).
    pub fn credentials_in(&self, cwd: &Path) -> Vec<String> {
        let mut cache = self.cred_cache.lock().expect("cred_cache");
        if let Some((at, hits)) = cache.get(cwd) {
            if at.elapsed() < CRED_CACHE {
                return hits.clone();
            }
        }
        let hits = credscan::scan(cwd);
        cache.insert(cwd.to_path_buf(), (Instant::now(), hits.clone()));
        hits
    }

    pub fn reserve_agents(&self, orchestrator_id: &str, n: usize) -> Result<(), String> {
        reserve_agents(&mut self.budgets.lock().expect("budgets"), orchestrator_id, n)
    }

    pub fn free_slots(&self) -> usize {
        MAX_PANES.saturating_sub(self.panes.lock().expect("painéis").len())
    }

    pub fn spawn(&self, req: SpawnRequest) -> Result<PaneView, String> {
        let _guard = self.spawn_lock.lock().expect("spawn_lock");
        if self.free_slots() == 0 {
            return Err(format!("limite de {MAX_PANES} painéis atingido"));
        }
        if req.kube.is_some() && req.azure.is_some() {
            return Err("um painel fica preso a um cluster ou a uma assinatura do Azure, não aos dois".into());
        }
        // Painel do Azure é sempre leitura (`AzureBinding`).
        let profile = req.kube.as_ref().map(|k| k.profile).or(req.azure.as_ref().map(|_| Profile::Leitura));
        // Painel preso a um cluster nunca fica sem modo explícito: o padrão
        // das sessões interativas do Claude Code é `auto`.
        let permission_mode = match (req.orchestrator, profile) {
            (true, _) => Some("dontAsk".to_string()),
            (false, Some(p)) => Some(policy::permission_mode(p, req.permission_mode.as_deref())),
            (false, None) => req.permission_mode.clone(),
        };
        let (program, mut args) = match req.kind {
            Kind::Shell => (validate_shell(req.shell.as_deref().unwrap_or_default())?, vec![]),
            Kind::Claude => {
                let settings = if req.orchestrator { paths::orchestrator_settings_path() } else { paths::hooks_settings_path(profile) }
                    .map_err(|e| e.to_string())?;
                let mut a = vec!["--settings".to_string(), settings.display().to_string()];
                if req.orchestrator {
                    let mcp = paths::mcp_config_path().map_err(|e| e.to_string())?;
                    a.extend(["--mcp-config".to_string(), mcp.display().to_string(), "--strict-mcp-config".to_string()]);
                }
                if let Some(sid) = &req.resume {
                    a.extend(["--resume".to_string(), sid.clone()]);
                }
                if let Some(m) = &permission_mode {
                    a.extend(["--permission-mode".to_string(), m.clone()]);
                }
                if let Some(p) = appended_prompt(req.origin, req.kube.as_ref(), req.azure.as_ref()) {
                    a.extend(["--append-system-prompt".to_string(), p]);
                }
                (claude_program()?, a)
            }
        };
        args.extend(req.extra_args);
        let mut env = vec![
            ("COLMEIA_SOCKET".to_string(), self.socket.clone()),
            ("PATH".to_string(), path_with_dir_of(&program)),
        ];
        let mut env_remove: Vec<String> = CLAUDE_SESSION_VARS.iter().map(|v| v.to_string()).collect();
        // Herdadas de quem abriu o app, valeriam como política deste painel.
        env_remove.extend(POLICY_VARS.iter().map(|v| v.to_string()));
        if let Some(n) = &req.name {
            env.push(("COLMEIA_AGENT_NAME".into(), n.clone()));
        }
        if req.orchestrator {
            // Vai para o `colmeia mcp` do orquestrador: os agentes que ele
            // abrir são forçados a perfil leitura e contados contra o teto
            // do playbook (`agents::spawn`).
            let id = format!("{}-{}", std::process::id(), NEXT_ORCHESTRATOR.fetch_add(1, Ordering::SeqCst));
            if req.agent_budget > 0 {
                self.budgets.lock().expect("budgets").insert(id.clone(), (req.agent_budget, 0));
            }
            env.push(("COLMEIA_ORQUESTRADOR".into(), "1".into()));
            env.push(("COLMEIA_ORQUESTRADOR_ID".into(), id));
        }
        let kubeconfig = match &req.kube {
            Some(k) => {
                let file = kube::pinned_kubeconfig(&k.context)?;
                env.extend([
                    ("KUBECONFIG".to_string(), file.display().to_string()),
                    ("COLMEIA_KUBE_CONTEXT".to_string(), k.context.clone()),
                    ("COLMEIA_PROFILE".to_string(), k.profile.as_str().to_string()),
                    ("COLMEIA_ENV".to_string(), k.env.label().to_string()),
                ]);
                Some(file)
            }
            None => match &req.azure {
                Some(az) => {
                    let file = kube::empty_kubeconfig()?;
                    env.extend([
                        ("KUBECONFIG".to_string(), file.display().to_string()),
                        ("COLMEIA_AZ_SUBSCRIPTION".to_string(), az.subscription.clone()),
                        ("COLMEIA_PROFILE".to_string(), Profile::Leitura.as_str().to_string()),
                        ("COLMEIA_ENV".to_string(), "AZURE".to_string()),
                    ]);
                    // Login só leitura do Colmeia, se configurado: o agente
                    // não usa o `az login` do usuário (que pode escrever).
                    if let Some(dir) = crate::azure::reader_login() {
                        env.push(("AZURE_CONFIG_DIR".to_string(), dir.display().to_string()));
                    }
                    Some(file)
                }
                None => None,
            },
        };
        let credentials = if req.kind == Kind::Claude { self.credentials_in(&req.cwd) } else { vec![] };
        let spec = SpawnSpec {
            env,
            env_remove,
            program,
            args,
            cwd: req.cwd.clone(),
            rows: 24,
            cols: 80,
            history: req.history,
        };
        // A saída fica no histórico até a interface fazer attach.
        let id = match self.mgr.spawn(spec, Arc::new(|_| {})) {
            Ok(id) => id.0,
            Err(e) => {
                if let Some(f) = &kubeconfig {
                    let _ = std::fs::remove_file(f);
                }
                return Err(e.to_string());
            }
        };
        let place = basename(&req.cwd);
        let what = match (&req.name, req.kind) {
            (Some(n), _) => n.clone(),
            (None, Kind::Claude) => "Claude".into(),
            (None, Kind::Shell) => req.shell.as_deref().map(|s| basename(Path::new(s))).unwrap_or_else(|| "shell".into()),
        };
        let meta = PaneMeta {
            id,
            kind: req.kind,
            origin: req.origin,
            title: format!("{what} · {place}"),
            cwd: req.cwd,
            name: req.name,
            task: req.task,
            branch: req.branch,
            shell: req.shell,
            claude_session: req.resume,
            permission_mode,
            kube: req.kube,
            azure: req.azure,
            credentials,
            orchestrator: req.orchestrator,
            kubeconfig,
        };
        self.panes.lock().expect("painéis").insert(id, meta.clone());
        Ok(PaneView { meta, status: Status::Starting })
    }

    pub fn view(&self, id: u64) -> Option<PaneView> {
        let meta = self.panes.lock().expect("painéis").get(&id).cloned()?;
        let status = self.mgr.status(id.into()).ok()?;
        Some(PaneView { meta, status })
    }

    pub fn views(&self, origin: Option<Origin>) -> Vec<PaneView> {
        let mut ids: Vec<u64> = self
            .panes
            .lock()
            .expect("painéis")
            .values()
            .filter(|m| origin.is_none_or(|o| m.origin == o))
            .map(|m| m.id)
            .collect();
        ids.sort();
        ids.into_iter().filter_map(|id| self.view(id)).collect()
    }

    /// `announce`: avisa as janelas (fechamento pedido pelo MCP; quando é a
    /// interface que fecha, ela já sabe).
    pub fn close(&self, id: u64, announce: bool) -> Result<(), String> {
        let meta = self.panes.lock().expect("painéis").remove(&id);
        if let Some(f) = meta.and_then(|m| m.kubeconfig) {
            let _ = std::fs::remove_file(f);
        }
        self.mgr.close(id.into()).map_err(|e| e.to_string())?;
        if announce {
            let _ = self.handle.emit("pane-closed", id);
        }
        Ok(())
    }

    /// Digita uma linha e aperta Enter. A pausa antes do Enter impede que a
    /// TUI do Claude trate texto + Enter como uma colagem só (que não envia).
    pub fn send_line(&self, id: u64, text: &str) -> Result<(), String> {
        self.mgr.write(id.into(), text.as_bytes()).map_err(|e| e.to_string())?;
        let mgr = Arc::clone(&self.mgr);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            let _ = mgr.write(id.into(), b"\r");
        });
        Ok(())
    }

    pub fn announce_created(&self, view: &PaneView) {
        let _ = self.handle.emit("pane-created", view);
    }

    /// Guarda o id de sessão do Claude que veio num hook. Muda com /clear.
    pub fn set_claude_session(&self, id: u64, session: &str) {
        let changed = {
            let mut panes = self.panes.lock().expect("painéis");
            match panes.get_mut(&id) {
                Some(m) if m.kind == Kind::Claude && m.claude_session.as_deref() != Some(session) => {
                    m.claude_session = Some(session.to_string());
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.autosave();
        }
    }

    pub fn set_layout(&self, layout: serde_json::Value) {
        *self.layout.lock().expect("layout") = Some(layout);
        self.autosave();
    }

    /// Agentes do Claude por estado, para a confirmação ao fechar.
    pub fn busy_counts(&self) -> (usize, usize) {
        let views = self.views(None);
        let claude = views.iter().filter(|v| v.meta.kind == Kind::Claude);
        let working = claude.clone().filter(|v| v.status == Status::Working).count();
        let waiting = claude.filter(|v| matches!(v.status, Status::NeedsYou { .. })).count();
        (working, waiting)
    }

    fn snapshot(&self) -> session::SavedSession {
        let panes = self
            .views(None)
            .into_iter()
            .map(|v| session::SavedPane {
                old_id: v.meta.id,
                kind: v.meta.kind,
                origin: v.meta.origin,
                shell: v.meta.shell,
                cwd: v.meta.cwd,
                name: v.meta.name,
                task: v.meta.task,
                branch: v.meta.branch,
                claude_session: v.meta.claude_session,
                permission_mode: v.meta.permission_mode,
                kube: v.meta.kube,
                azure: v.meta.azure,
                orchestrator: v.meta.orchestrator,
                history_file: None,
            })
            .collect();
        session::SavedSession { version: 0, saved_at: session::now(), layout: self.layout.lock().expect("layout").clone(), panes }
    }

    /// Salvamento leve (layout e painéis, sem telas), a cada mudança.
    pub fn autosave(&self) {
        if self.restore_pending.load(Ordering::SeqCst) {
            return;
        }
        if let Err(e) = session::save(self.snapshot(), vec![]) {
            eprintln!("colmeia: não foi possível salvar a sessão: {e}");
        }
    }

    /// Salvamento completo ao fechar: inclui a tela de cada shell. A tela do
    /// Claude não é guardada: `--resume` redesenha a conversa.
    pub fn save_final(&self) {
        if self.restore_pending.load(Ordering::SeqCst) {
            return; // o usuário nem decidiu; a sessão anterior continua salva
        }
        let snap = self.snapshot();
        let histories = snap
            .panes
            .iter()
            .filter(|p| p.kind == Kind::Shell)
            .filter_map(|p| self.mgr.scrollback(p.old_id.into()).ok().map(|h| (p.old_id, h)))
            .collect();
        if let Err(e) = session::save(snap, histories) {
            eprintln!("colmeia: não foi possível salvar a sessão: {e}");
        }
    }
}

/// Variáveis que um Claude Code em execução põe no ambiente dos filhos para
/// identificar a sessão dele. Se o Colmeia foi aberto de dentro de uma
/// sessão do Claude, os painéis as herdariam: com CLAUDE_CODE_CHILD_SESSION
/// o Claude não grava o histórico (e `--resume` não acha nada), e as de
/// mensagens ligariam os painéis à sessão de quem abriu o app.
/// Variáveis de configuração do usuário (ANTHROPIC_API_KEY,
/// CLAUDE_CONFIG_DIR, CLAUDE_CODE_USE_BEDROCK...) passam normalmente.
const CLAUDE_SESSION_VARS: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_PID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_EMIT_STARTUP_TIMING",
    "CLAUDE_CODE_QUESTION_PREVIEW_FORMAT",
    "CLAUDE_AGENT_SDK_VERSION",
];

/// Variáveis da política de cluster de um painel (lidas pelo `colmeia hook`).
const POLICY_VARS: &[&str] = &["COLMEIA_KUBE_CONTEXT", "COLMEIA_AZ_SUBSCRIPTION", "COLMEIA_PROFILE", "COLMEIA_ENV", "COLMEIA_AGENT_NAME", "COLMEIA_ORQUESTRADOR", "COLMEIA_ORQUESTRADOR_ID"];

/// Pasta do usuário: `HOME`, ou `USERPROFILE` no Windows (onde `HOME`
/// normalmente não existe).
pub fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| if cfg!(windows) { env::var_os("USERPROFILE") } else { None })
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

pub fn basename(p: &Path) -> String {
    if home().as_deref() == Some(p) {
        return "~".into();
    }
    p.file_name().and_then(|n| n.to_str()).map(str::to_owned).unwrap_or_else(|| p.display().to_string())
}

pub fn installed_shells() -> Vec<colmeia_core::Shell> {
    colmeia_core::installed_shells()
}

/// Só aceita shells instalados (/etc/shells no Unix, lista conhecida no
/// Windows): a interface não pode mandar o backend executar um caminho
/// qualquer como "shell".
fn validate_shell(path: &str) -> Result<PathBuf, String> {
    installed_shells()
        .into_iter()
        .find(|s| s.path == Path::new(path))
        .map(|s| s.path)
        .ok_or_else(|| format!("shell '{path}' não está entre os shells instalados (/etc/shells)"))
}

/// `COLMEIA_CLAUDE_BIN` troca o Claude real por outro programa: usado nos
/// testes com um Claude simulado, que não gasta cota.
pub fn claude_program() -> Result<PathBuf, String> {
    if let Some(p) = env::var_os("COLMEIA_CLAUDE_BIN") {
        return Ok(PathBuf::from(p));
    }
    // O atualizador automático do Claude Code reinstala o pacote renomeando
    // a pasta: por um instante o link `claude` aponta para o vazio. Novas
    // tentativas cobrem essa janela (visto em teste: problema 4 da F3).
    let mut last = None;
    for _ in 0..CLAUDE_LOOKUP_ATTEMPTS {
        match find_real_claude() {
            Ok(p) => return Ok(p),
            Err(e) => last = Some(e),
        }
        thread::sleep(Duration::from_millis(300));
    }
    Err(format!(
        "{} (se o Claude Code estiver se atualizando, tente de novo em instantes)",
        last.unwrap_or_default()
    ))
}

/// O executável do Claude Code (ignora COLMEIA_CLAUDE_BIN).
///
/// No Windows, o npm instala um `claude.cmd`. Ele não é usado: rodar um
/// .cmd exige `cmd /c`, e uma tarefa vinda do MCP com `&` ou `|` viraria
/// comando. Usa-se o `claude.exe` que o próprio pacote traz.
pub fn find_real_claude() -> Result<PathBuf, String> {
    let path = env::var("PATH").ok();
    let found = resolve_program("claude", path.as_deref(), home().as_deref()).map_err(|e| e.to_string())?;
    let is_script = found
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    if !is_script {
        return Ok(found);
    }
    let dir = found.parent().unwrap_or(Path::new("."));
    let native = dir.join("node_modules/@anthropic-ai/claude-code/bin/claude.exe");
    if native.is_file() {
        return Ok(native);
    }
    Err(format!(
        "achei {} mas não o claude.exe do pacote; instale o Claude Code pelo instalador nativo",
        found.display()
    ))
}

/// Comandos auxiliares (git, claude mcp, editor) sem janela de console
/// piscando no Windows.
pub fn no_console(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

const CLAUDE_LOOKUP_ATTEMPTS: u32 = 10;

/// Texto do `--append-system-prompt`, num argumento só: a política do
/// cluster ou do Azure e, em agente do MCP, o aviso de sub-agente.
fn appended_prompt(origin: Origin, kube: Option<&KubeBinding>, azure: Option<&AzureBinding>) -> Option<String> {
    let parts: Vec<String> = [
        kube.map(policy::system_prompt),
        azure.map(policy::azure_system_prompt),
        (origin == Origin::Agent).then(|| crate::agents::SUBAGENT_PROMPT.to_string()),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// PATH atual com a pasta de `program` na frente. O `claude` do nvm é um
/// script `#!/usr/bin/env node`, e o `node` mora na mesma pasta; um app
/// aberto pelo menu do desktop não tem essa pasta no PATH.
pub fn path_with_dir_of(program: &Path) -> String {
    let current = env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = env::split_paths(&current).collect();
    if let Some(dir) = program.parent().filter(|d| !d.as_os_str().is_empty()) {
        if !dirs.iter().any(|d| d == dir) {
            dirs.insert(0, dir.to_path_buf());
        }
    }
    env::join_paths(dirs).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| current.to_string_lossy().into_owned())
}

/// Fora de `tests` (só unix, por causa do PTY): lógica pura, roda em todo SO.
#[cfg(test)]
mod prompt_tests {
    use super::*;

    #[test]
    fn agente_do_mcp_recebe_o_aviso_de_sub_agente_junto_com_a_politica() {
        assert_eq!(appended_prompt(Origin::User, None, None), None);
        let p = appended_prompt(Origin::Agent, None, None).unwrap();
        assert!(p.contains("sub-agente aberto pelo Colmeia") && p.contains("fluxo-rigoroso"), "{p}");
        let az = AzureBinding { subscription: "id-1".into(), name: "assinatura".into() };
        let p = appended_prompt(Origin::Agent, None, Some(&az)).unwrap();
        assert!(p.starts_with(&policy::azure_system_prompt(&az)) && p.ends_with(crate::agents::SUBAGENT_PROMPT), "{p}");
        assert_eq!(appended_prompt(Origin::User, None, Some(&az)).unwrap(), policy::azure_system_prompt(&az));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn teto_do_orquestrador_conta_o_total_e_recusa_id_desconhecido() {
        let mut b = HashMap::from([("1-1".to_string(), (4, 0))]);
        reserve_agents(&mut b, "1-1", 3).unwrap();
        let e = reserve_agents(&mut b, "1-1", 2).unwrap_err();
        assert!(e.contains("no máximo 4") && e.contains("já foram abertos 3"), "{e}");
        assert_eq!(b["1-1"], (4, 3), "pedido recusado não consome o teto");
        reserve_agents(&mut b, "1-1", 1).unwrap();
        assert!(reserve_agents(&mut b, "1-1", 1).is_err(), "4 de 4: acabou");
        // Orquestrador retomado (sem teto registrado) ou id forjado.
        assert!(reserve_agents(&mut b, "", 1).unwrap_err().contains("rode o playbook de novo"));
        assert!(reserve_agents(&mut b, "9-9", 1).is_err());
    }

    #[test]
    fn path_ganha_a_pasta_do_programa_uma_vez_so() {
        let p = path_with_dir_of(Path::new("/opt/nvm/v22/bin/claude"));
        assert!(p.starts_with("/opt/nvm/v22/bin:"), "{p}");
        assert_eq!(path_with_dir_of(Path::new("/usr/bin/bash")), env::var("PATH").unwrap_or_default());
    }
}
