//! Boas-vindas: o que falta para usar o Colmeia (Claude Code instalado e
//! logado, pasta dos agentes válida, MCP conectado) e a criação de uma pasta
//! de agentes nova, já com um primeiro agente explicado.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::{editor_agentes, meus_agentes, session};

/// Tempo máximo de `claude --version` e `claude auth status`.
const CLI_TIMEOUT: Duration = Duration::from_secs(20);

/// Permissões de uma pasta nova: leitura e web livres; o que apaga, força
/// envio ou lê segredos fica negado. O resto pede permissão.
const PERMISSOES_PADRAO: &str = r#"{
  "permissions": {
    "allow": ["Read", "Glob", "Grep", "WebSearch", "WebFetch"],
    "deny": [
      "Bash(rm -rf:*)",
      "Bash(git push --force:*)",
      "Read(**/.env)",
      "Read(**/*.pem)",
      "Read(**/id_rsa*)"
    ]
  }
}
"#;

const CLAUDE_MD: &str = "# Regras da minha colmeia\n\n\
<!-- Este arquivo é lido por quem escolhe e delega tarefas aos agentes (um Claude conectado ao Colmeia).\n\
     Escreva aqui como você quer que ele escolha: qual agente para qual assunto, o que nunca delegar. -->\n\n\
- Para dúvidas gerais e tarefas do dia a dia, use o agente `assistente`.\n";

/// Roda o `claude` com argumentos curtos e devolve a saída (stdout), ou o erro.
pub(crate) fn run(bin: &Path, args: &[&str]) -> Result<String, String> {
    let mut child = crate::app::no_console(&mut Command::new(bin))
        .args(args)
        .env("PATH", crate::app::path_with_dir_of(bin))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("não foi possível executar {}: {e}", bin.display()))?;
    let deadline = Instant::now() + CLI_TIMEOUT;
    loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            let mut out = String::new();
            if let Some(mut o) = child.stdout.take() {
                let _ = o.read_to_string(&mut out);
            }
            return if st.success() { Ok(out) } else { Err(out.trim().to_string()) };
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            return Err(format!("claude {} não respondeu em {} s", args.join(" "), CLI_TIMEOUT.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `loggedIn` da saída de `claude auth status` (JSON); None se não der para ler.
fn logged_in(out: &str) -> Option<bool> {
    let start = out.find('{')?;
    let v: Value = serde_json::from_str(out[start..].trim()).ok()?;
    v["loggedIn"].as_bool()
}

/// O que falta para usar o Colmeia, passo a passo.
pub fn status(exe: &str) -> Value {
    let claude = match crate::app::claude_program() {
        Err(e) => json!({ "found": false, "error": e }),
        Ok(bin) => {
            let version = run(&bin, &["--version"]).ok().map(|v| v.lines().next().unwrap_or("").trim().to_string());
            let logged = run(&bin, &["auth", "status", "--json"]).ok().and_then(|o| logged_in(&o));
            json!({ "found": true, "path": bin, "version": version, "logged_in": logged })
        }
    };
    let agents = match meus_agentes::configured_dir() {
        None => json!({ "dir": null, "ok": false }),
        Some(dir) => match meus_agentes::load(&dir) {
            Ok(c) => json!({ "dir": dir, "ok": true, "count": c.agents.len() }),
            Err(e) => json!({ "dir": dir, "ok": false, "error": e }),
        },
    };
    let mcp = crate::connect::status(exe);
    // No Windows o Claude Code precisa do Git (Git Bash).
    let git = json!({ "found": find_git().is_some(), "needed": cfg!(windows) });
    json!({ "claude": claude, "git": git, "agents": agents, "mcp": mcp })
}

/// Pastas onde o Git for Windows costuma ficar (instalação para todos ou só
/// para o usuário, pelo winget).
#[cfg(windows)]
fn git_roots() -> Vec<PathBuf> {
    let mut v = Vec::new();
    for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        if let Some(p) = std::env::var_os(var) {
            v.push(PathBuf::from(p).join("Git"));
        }
    }
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        v.push(PathBuf::from(l).join("Programs").join("Git"));
    }
    v
}

/// O Git: no PATH ou numa das pastas de instalação conhecidas. No Windows o
/// Claude Code precisa do Git Bash (`bin\bash.exe`) que vem com ele.
pub fn find_git() -> Option<PathBuf> {
    let path = std::env::var("PATH").ok();
    if let Ok(p) = colmeia_core::resolve_program("git", path.as_deref(), crate::app::home().as_deref()) {
        return Some(p);
    }
    #[cfg(windows)]
    {
        git_roots().into_iter().map(|r| r.join("cmd").join("git.exe")).find(|p| p.is_file())
    }
    #[cfg(not(windows))]
    None
}

/// Git instalado depois que o app abriu (ou fora do PATH): põe a pasta dele
/// no PATH deste processo, para o Claude Code aberto pelo Colmeia achar o
/// Git Bash. Chamado ao abrir e depois de instalar.
pub fn ensure_git_on_path() {
    let Some(git) = find_git() else { return };
    let Some(cmd_dir) = git.parent() else { return };
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&current).collect();
    if dirs.iter().any(|d| d == cmd_dir) {
        return;
    }
    dirs.push(cmd_dir.to_path_buf());
    if let Ok(joined) = std::env::join_paths(dirs) {
        std::env::set_var("PATH", joined);
    }
}

/// Roda um comando escondido e devolve (sucesso, últimas linhas da saída).
fn run_quiet(program: &str, args: &[&str]) -> Result<(bool, String), String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    crate::app::no_console(&mut cmd);
    let out = cmd.stdin(Stdio::null()).output().map_err(|e| format!("{program}: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(4)..].join(" / ");
    Ok((out.status.success(), tail))
}

/// Instala o Git pelo winget (Windows). Tenta só para o usuário (sem pedir
/// administrador); se não der, para todos (o Windows pede confirmação).
#[cfg(windows)]
fn install_git() -> Result<(), String> {
    let base = ["install", "--id", "Git.Git", "-e", "--source", "winget", "--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"];
    let mut last = String::new();
    for scope in [Some("user"), None] {
        let mut args: Vec<&str> = base.to_vec();
        if let Some(sc) = scope {
            args.extend(["--scope", sc]);
        }
        match run_quiet("winget", &args) {
            Ok((_, tail)) if find_git().is_some() => {
                let _ = tail;
                return Ok(());
            }
            Ok((_, tail)) => last = tail,
            Err(e) => return Err(format!("o winget (instalador de programas do Windows) não está disponível ({e}); instale o Git por git-scm.com")),
        }
    }
    Err(format!("o Git não instalou: {last}"))
}

/// Instala o Claude Code pelo instalador oficial (o mesmo da documentação):
/// no Windows `irm https://claude.ai/install.ps1 | iex`, no Linux/macOS
/// `curl -fsSL https://claude.ai/install.sh | bash`. Ele vai para
/// `~/.local/bin`, onde o Colmeia procura.
fn install_claude_code() -> Result<(), String> {
    let (ok, tail) = if cfg!(windows) {
        run_quiet("powershell", &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", "irm https://claude.ai/install.ps1 | iex"])?
    } else {
        run_quiet("bash", &["-c", "curl -fsSL https://claude.ai/install.sh | bash"])?
    };
    if crate::app::find_real_claude().is_ok() {
        return Ok(());
    }
    Err(if ok { format!("o instalador terminou, mas o Claude Code não apareceu: {tail}") } else { format!("o instalador do Claude Code deu erro: {tail}") })
}

/// "Instalar tudo": o Git (no Windows) e o Claude Code, o que faltar.
/// `step` recebe o andamento, para a tela mostrar. Depois só falta o login.
pub fn install_all(step: impl Fn(&str)) -> Result<Value, String> {
    let mut feito = Vec::new();
    #[cfg(windows)]
    if find_git().is_none() {
        step("Instalando o Git (1 a 3 minutos; se o Windows pedir permissão, clique em Sim)…");
        install_git()?;
        feito.push("Git");
    }
    ensure_git_on_path();
    if crate::app::find_real_claude().is_err() {
        step("Instalando o Claude Code (até 2 minutos)…");
        install_claude_code()?;
        feito.push("Claude Code");
    }
    step("Pronto. Falta só entrar na sua conta.");
    Ok(json!({ "instalado": feito }))
}

/// Nome de pasta livre dentro de `parent`: `meus-agentes`, `meus-agentes-2`...
fn free_dir(parent: &Path) -> PathBuf {
    let base = parent.join("meus-agentes");
    if !base.exists() {
        return base;
    }
    (2..1000).map(|n| parent.join(format!("meus-agentes-{n}"))).find(|p| !p.exists()).unwrap_or(base)
}

/// Cria `<parent>/meus-agentes` no formato de plugin, com o agente
/// `assistente` (modelo explicado), permissões conservadoras e um CLAUDE.md;
/// passa a usar essa pasta. Devolve a pasta e o arquivo do agente.
pub fn create_agents_dir(parent: &Path) -> Result<Value, String> {
    if !parent.is_dir() {
        return Err(format!("{} não é uma pasta", parent.display()));
    }
    let dir = free_dir(parent);
    let write = |rel: &str, text: &str| -> Result<(), String> {
        let path = rel.split('/').fold(dir.clone(), |p, part| p.join(part));
        if let Some(d) = path.parent() {
            fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        session::write_atomic(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
    };
    let plugin = dir.file_name().and_then(|n| n.to_str()).unwrap_or("meus-agentes").to_string();
    write(".claude-plugin/plugin.json", &format!("{{\n  \"name\": \"{plugin}\",\n  \"description\": \"Meus agentes do Colmeia\"\n}}\n"))?;
    write(
        "agents/assistente.md",
        &editor_agentes::agent_template(
            "assistente",
            "Assistente geral: responde dúvidas e ajuda nas tarefas do dia a dia.",
            None,
        ),
    )?;
    write("permissoes.json", PERMISSOES_PADRAO)?;
    write("CLAUDE.md", CLAUDE_MD)?;
    fs::create_dir_all(dir.join("skills")).map_err(|e| e.to_string())?;
    meus_agentes::set_dir(Some(dir.clone()))?;
    Ok(json!({ "dir": dir, "file": "agents/assistente.md" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_o_login_da_saida_do_claude() {
        assert_eq!(logged_in("{\n  \"loggedIn\": true,\n  \"authMethod\": \"claude.ai\"\n}"), Some(true));
        assert_eq!(logged_in("aviso qualquer\n{\"loggedIn\": false}"), Some(false));
        assert_eq!(logged_in("Login method: Claude Pro"), None);
    }

    #[test]
    fn pasta_nova_ja_abre_com_o_primeiro_agente() {
        let parent = std::env::temp_dir().join(format!("colmeia-bv-{}", std::process::id()));
        let _ = fs::remove_dir_all(&parent);
        fs::create_dir_all(parent.join("meus-agentes")).unwrap();
        // `set_dir` grava no config.json: aqui só a montagem da pasta.
        let dir = free_dir(&parent);
        assert!(dir.ends_with("meus-agentes-2"), "{dir:?}");
        fs::create_dir_all(dir.join(".claude-plugin")).unwrap();
        fs::write(dir.join(".claude-plugin/plugin.json"), "{\"name\":\"meus-agentes-2\"}").unwrap();
        fs::create_dir_all(dir.join("agents")).unwrap();
        let text = editor_agentes::agent_template("assistente", "Assistente geral", None);
        fs::write(dir.join("agents/assistente.md"), &text).unwrap();
        fs::write(dir.join("permissoes.json"), PERMISSOES_PADRAO).unwrap();
        let c = meus_agentes::load(&dir).unwrap();
        assert_eq!(c.agents[0].name, "assistente");
        assert_eq!(c.agents[0].description, "Assistente geral");
        assert!(c.avisos.is_empty(), "{:?}", c.avisos);
        assert!(c.permissions_file("assistente").is_ok());
        let v: Value = serde_json::from_str(PERMISSOES_PADRAO).unwrap();
        assert!(v["permissions"]["deny"].as_array().unwrap().len() >= 3);
        let _ = fs::remove_dir_all(&parent);
    }
}
