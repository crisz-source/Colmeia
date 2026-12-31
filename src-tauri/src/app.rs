//! Estado do app: o gerenciador de PTYs do core mais o que a interface e o
//! MCP precisam saber de cada painel (título, origem, tarefa...).

use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use colmeia_core::{resolve_program, PaneManager, SpawnSpec, Status};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::{paths, session};

pub const MAX_PANES: usize = 16;

/// Canal desta janela, para os Claudes do chat (os painéis recebem o seu em
/// `spawn`): é por ele que o navegador do agente acha o Colmeia certo.
pub static SOCKET: std::sync::OnceLock<String> = std::sync::OnceLock::new();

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
    /// Agente do usuário (`plugin:nome`), de `meus_agentes`.
    pub agent: Option<String>,
    /// Agente aninhado: aberto por outro agente (não pelo Claude que o usuário
    /// coordena). Vai para a mini-colmeia, não para o grid principal.
    #[serde(default)]
    pub nested: bool,
    /// Quando o painel abriu (segundos desde 1970): arquivos de relatório
    /// mais antigos que isso não são deste agente.
    pub started_at: u64,
}

/// Agente do MCP já fechado: guardado para o relatório completo
/// (`build_full_report`) depois que o painel some.
#[derive(Debug, Clone)]
pub struct ClosedAgent {
    pub view: PaneView,
    pub result: Option<String>,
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
    /// Um dos agentes do usuário (nome curto ou `plugin:nome`): abre com
    /// `--plugin-dir`, `--agent` e as permissões do plugin.
    pub agent: Option<String>,
    /// Agente aninhado (aberto por outro agente): vai para a mini-colmeia.
    pub nested: bool,
    /// Retoma esta sessão do Claude (`claude --resume <id>`).
    pub resume: Option<String>,
    /// Tela de uma sessão anterior (shells restaurados).
    pub history: Vec<u8>,
    pub extra_args: Vec<String>,
}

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
    /// Número desta janela do Colmeia (1, 2, ...). Só a 1 salva e restaura a
    /// sessão: várias gravando o mesmo arquivo se sobrescreveriam.
    pub window_no: u32,
    /// Agentes do MCP fechados nesta execução (para o relatório completo).
    pub closed: Mutex<Vec<ClosedAgent>>,
}

impl App {
    pub fn new(mgr: Arc<PaneManager>, handle: AppHandle, socket: String, window_no: u32) -> Self {
        let _ = SOCKET.set(socket.clone());
        Self {
            mgr,
            panes: Mutex::new(HashMap::new()),
            handle,
            socket,
            spawn_lock: Mutex::new(()),
            layout: Mutex::new(None),
            restore_pending: AtomicBool::new(window_no == 1 && session::load().is_some_and(|s| !s.panes.is_empty())),
            window_no,
            closed: Mutex::new(Vec::new()),
        }
    }

    pub fn free_slots(&self) -> usize {
        MAX_PANES.saturating_sub(self.panes.lock().expect("painéis").len())
    }

    pub fn spawn(&self, req: SpawnRequest) -> Result<PaneView, String> {
        let _guard = self.spawn_lock.lock().expect("spawn_lock");
        if self.free_slots() == 0 {
            return Err(format!("limite de {MAX_PANES} painéis atingido"));
        }
        // Agente do MCP: o aviso de sub-agente vai no system prompt.
        let subagent = (req.origin == Origin::Agent).then_some(crate::agents::SUBAGENT_PROMPT);
        let mut agent = None;
        let (program, mut args) = match req.kind {
            Kind::Shell => (validate_shell(req.shell.as_deref().unwrap_or_default())?, vec![]),
            Kind::Claude => {
                let (mut a, full) = claude_agent_args(req.agent.as_deref(), subagent)?;
                agent = full;
                if let Some(sid) = &req.resume {
                    a.extend(["--resume".to_string(), sid.clone()]);
                }
                if let Some(m) = &req.permission_mode {
                    a.extend(["--permission-mode".to_string(), m.clone()]);
                }
                // Com agente do usuário o aviso já foi no arquivo de prompt.
                if let (Some(s), None) = (subagent, &agent) {
                    a.extend(["--append-system-prompt".to_string(), s.to_string()]);
                }
                (claude_program()?, a)
            }
        };
        args.extend(req.extra_args);
        let mut env = vec![
            ("COLMEIA_SOCKET".to_string(), self.socket.clone()),
            ("PATH".to_string(), path_with_dir_of(&program)),
        ];
        // Dentro de um agente: o MCP deste painel herda a marca e, se este
        // agente abrir outros, eles nascem aninhados (vão para a mini-colmeia).
        if req.origin == Origin::Agent {
            env.push(("COLMEIA_IN_AGENT".to_string(), "1".to_string()));
        }
        let env_remove: Vec<String> = CLAUDE_SESSION_VARS.iter().map(|v| v.to_string()).collect();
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
        let id = self.mgr.spawn(spec, Arc::new(|_| {})).map_err(|e| e.to_string())?.0;
        let place = basename(&req.cwd);
        let what = match (&req.name, req.kind) {
            (Some(n), _) => n.clone(),
            (None, Kind::Claude) if agent.is_some() => agent.as_deref().and_then(|a| a.split(':').next_back()).unwrap_or_default().to_string(),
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
            permission_mode: req.permission_mode,
            agent,
            nested: req.nested,
            started_at: session::now(),
        };
        self.panes.lock().expect("painéis").insert(id, meta.clone());
        // Agente retomado: a sessão já existe e o hook não a anuncia como nova.
        if let (Some(s), Some(a)) = (&meta.claude_session, &meta.agent) {
            crate::historico::record(s, a, &meta.cwd, meta.task.as_deref());
        }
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
        if let Some(view) = self.view(id).filter(|v| v.meta.origin == Origin::Agent) {
            let result = self.mgr.last_result(id.into()).ok().flatten();
            self.closed.lock().expect("fechados").push(ClosedAgent { view, result });
        }
        self.panes.lock().expect("painéis").remove(&id);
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
                    Some(m.clone())
                }
                _ => None,
            }
        };
        if let Some(m) = changed {
            // Só os agentes de Meus agentes entram no histórico.
            if let Some(agent) = &m.agent {
                crate::historico::record(session, agent, &m.cwd, m.task.as_deref());
                let _ = self.handle.emit("history-changed", ());
            }
            self.autosave();
        }
    }

    /// Prompt enviado ou resposta terminada num agente: sobe no histórico.
    pub fn touch_history(&self, id: u64, transcript: Option<&str>) {
        let session = {
            let panes = self.panes.lock().expect("painéis");
            panes.get(&id).filter(|m| m.agent.is_some()).and_then(|m| m.claude_session.clone())
        };
        if let Some(s) = session {
            crate::historico::touch(&s, transcript);
            let _ = self.handle.emit("history-changed", ());
        }
    }

    /// Painel aberto com esta sessão do Claude, se houver.
    pub fn pane_with_session(&self, session: &str) -> Option<u64> {
        self.panes.lock().expect("painéis").values().find(|m| m.claude_session.as_deref() == Some(session)).map(|m| m.id)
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
                agent: v.meta.agent,
                history_file: None,
            })
            .collect();
        session::SavedSession { version: 0, saved_at: session::now(), layout: self.layout.lock().expect("layout").clone(), panes }
    }

    /// Salvamento leve (layout e painéis, sem telas), a cada mudança.
    pub fn autosave(&self) {
        if self.window_no != 1 || self.restore_pending.load(Ordering::SeqCst) {
            return;
        }
        if let Err(e) = session::save(self.snapshot(), vec![]) {
            eprintln!("colmeia: não foi possível salvar a sessão: {e}");
        }
    }

    /// Salvamento completo ao fechar: inclui a tela de cada shell. A tela do
    /// Claude não é guardada: `--resume` redesenha a conversa.
    pub fn save_final(&self) {
        if self.window_no != 1 || self.restore_pending.load(Ordering::SeqCst) {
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
pub const CLAUDE_SESSION_VARS: &[&str] = &[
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

/// Argumentos do `claude` para o Claude sem agente (só os hooks do Colmeia)
/// ou para um agente de Meus agentes. Devolve também o nome completo do
/// agente (`plugin:nome`). Usado pelos painéis e pelo chat.
pub fn claude_agent_args(asked: Option<&str>, subagent: Option<&str>) -> Result<(Vec<String>, Option<String>), String> {
    let Some(asked) = asked else {
        let settings = paths::hooks_settings_path().map_err(|e| e.to_string())?;
        let mut a = add_images_dir();
        a.extend(["--settings".to_string(), settings.display().to_string()]);
        return Ok((a, None));
    };
    let catalog = crate::meus_agentes::current()?;
    let full = catalog.resolve(asked)?;
    let settings = catalog.write_settings(&full)?;
    let prompt = catalog.write_prompt(&full, subagent)?;
    // --no-chrome: sem ele, o Claude Code 2.1.312 abre perguntando se usa o
    // navegador do usuário, antes de qualquer hook; o agente fica em
    // "starting" para sempre e wait_for_agents nunca termina.
    // O navegador do agente (`navegador:` no cabeçalho) é outro: um Chrome
    // com perfil próprio, pelo MCP `colmeia navegador`.
    let mut a = add_images_dir();
    if let Some(cfg) = catalog.write_mcp(&full)? {
        a.extend(["--mcp-config".to_string(), cfg.display().to_string()]);
    }
    a.extend([
        "--settings".to_string(),
        settings.display().to_string(),
        "--plugin-dir".to_string(),
        catalog.dir.display().to_string(),
        "--agent".to_string(),
        full.clone(),
        "--no-chrome".to_string(),
        // A skill manda ler references/ e rodar scripts/ da pasta de
        // agentes, que fica fora da pasta de trabalho: sem isto, cada
        // leitura pede permissão.
        "--add-dir".to_string(),
        catalog.dir.display().to_string(),
        "--append-system-prompt-file".to_string(),
        prompt.display().to_string(),
    ]);
    Ok((a, Some(full)))
}

/// `--add-dir` da pasta das imagens coladas, para o Claude ler sem pedir
/// permissão. Sem a pasta, o agente abre do mesmo jeito.
fn add_images_dir() -> Vec<String> {
    let mut a = Vec::new();
    // Imagens coladas e arquivos anexados no chat.
    for d in [crate::imagens::dir(), crate::anexos::dir()].into_iter().flatten() {
        a.extend(["--add-dir".to_string(), d.display().to_string()]);
    }
    a
}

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
    let found = match resolve_program("claude", path.as_deref(), home().as_deref()) {
        Ok(p) => p,
        // Só o app Claude (desktop) instalado: ele baixa o Claude Code para
        // a pasta dele. Serve até o usuário instalar o Claude Code de vez.
        Err(e) => return desktop_claude().ok_or_else(|| e.to_string()),
    };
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

/// Pastas onde o app Claude (desktop) guarda o Claude Code que ele baixa:
/// `claude-code/<versão>/claude(.exe)`. No Windows da loja (MSIX), a pasta
/// fica virtualizada em `Packages\Claude_*\LocalCache\Roaming\Claude`.
fn desktop_claude_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if cfg!(windows) {
        if let Some(a) = env::var_os("APPDATA") {
            roots.push(PathBuf::from(a).join("Claude").join("claude-code"));
        }
        if let Some(l) = env::var_os("LOCALAPPDATA") {
            let pk = PathBuf::from(l).join("Packages");
            for e in pk.read_dir().into_iter().flatten().flatten() {
                if e.file_name().to_string_lossy().starts_with("Claude_") {
                    roots.push(e.path().join("LocalCache").join("Roaming").join("Claude").join("claude-code"));
                }
            }
        }
    } else if let Some(h) = home() {
        roots.push(h.join("Library/Application Support/Claude/claude-code"));
        roots.push(h.join(".config/Claude/claude-code"));
    }
    roots
}

/// Versão "2.1.260" → [2, 1, 260], para ordenar de verdade (não como texto).
fn version_key(name: &str) -> Vec<u64> {
    name.split(['.', '-']).map(|p| p.parse().unwrap_or(0)).collect()
}

/// O Claude Code mais novo baixado pelo app Claude (desktop), se houver.
pub fn desktop_claude() -> Option<PathBuf> {
    desktop_claude_in(&desktop_claude_roots())
}

fn desktop_claude_in(roots: &[PathBuf]) -> Option<PathBuf> {
    let exe = if cfg!(windows) { "claude.exe" } else { "claude" };
    let mut found: Vec<(Vec<u64>, PathBuf)> = roots
        .iter()
        .flat_map(|r| r.read_dir().into_iter().flatten().flatten())
        .map(|e| (version_key(&e.file_name().to_string_lossy()), e.path().join(exe)))
        .filter(|(_, p)| p.is_file())
        .collect();
    found.sort();
    found.pop().map(|(_, p)| p)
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn path_ganha_a_pasta_do_programa_uma_vez_so() {
        let p = path_with_dir_of(Path::new("/opt/nvm/v22/bin/claude"));
        assert!(p.starts_with("/opt/nvm/v22/bin:"), "{p}");
        assert_eq!(path_with_dir_of(Path::new("/usr/bin/bash")), env::var("PATH").unwrap_or_default());
    }
}

#[cfg(test)]
mod desktop_tests {
    use super::*;
    use std::fs;

    #[test]
    fn claude_do_app_desktop_pega_a_versao_mais_nova() {
        let r = env::temp_dir().join(format!("colmeia-desk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&r);
        let exe = if cfg!(windows) { "claude.exe" } else { "claude" };
        for v in ["2.1.9", "2.1.260", "2.1.42"] {
            fs::create_dir_all(r.join(v)).unwrap();
            fs::write(r.join(v).join(exe), b"x").unwrap();
        }
        fs::create_dir_all(r.join("2.9.0")).unwrap(); // sem o executável
        assert_eq!(desktop_claude_in(&[r.clone()]), Some(r.join("2.1.260").join(exe)));
        assert_eq!(desktop_claude_in(&[r.join("nada")]), None);
        let _ = fs::remove_dir_all(&r);
    }
}
