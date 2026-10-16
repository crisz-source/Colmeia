use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

/// Pasta privada do Colmeia para o socket e o arquivo de hooks.
///
/// Linux: `$XDG_RUNTIME_DIR/colmeia` (já exclusivo do usuário) ou
/// `/tmp/colmeia-<uid>`; em qualquer caso precisa ser nossa e 0700, porque
/// quem fala com o socket consegue abrir terminais.
#[cfg(unix)]
pub fn runtime_dir() -> io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    // SAFETY: getuid não falha e não tem efeitos colaterais.
    let uid = unsafe { libc::getuid() };
    let dir = match env::var_os("XDG_RUNTIME_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d).join("colmeia"),
        _ => env::temp_dir().join(format!("colmeia-{uid}")),
    };
    match fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = fs::symlink_metadata(&dir)?;
    if !meta.is_dir() || meta.uid() != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} não é uma pasta do usuário {uid}", dir.display()),
        ));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

/// Windows: `%LOCALAPPDATA%\Colmeia\run` (o perfil do usuário já é
/// privado a ele). O canal de controle é um named pipe, não um arquivo.
/// Com `COLMEIA_INSTANCE` (testes), `run-<instância>`: um Colmeia de teste
/// não regrava os arquivos do que o usuário tem aberto.
#[cfg(windows)]
pub fn runtime_dir() -> io::Result<PathBuf> {
    let base = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA não definido"))?;
    let run = match instance() {
        Some(i) => format!("run-{i}"),
        None => "run".into(),
    };
    let dir = base.join("Colmeia").join(run);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Nome de uma instância separada do Colmeia, para testes (só letras,
/// números, `-` e `_`). Usado no Windows; no Linux o isolamento vem do
/// `XDG_RUNTIME_DIR`.
#[cfg_attr(unix, allow(dead_code))]
pub fn instance() -> Option<String> {
    env::var("COLMEIA_INSTANCE")
        .ok()
        .filter(|i| !i.is_empty() && i.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

/// Settings e configuração MCP do orquestrador de playbook.
pub fn orchestrator_settings_path() -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join("hooks-settings-orquestrador.json"))
}

pub fn mcp_config_path() -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join("mcp-colmeia.json"))
}

/// Arquivo passado ao Claude com `--settings`: um sem perfil (só os hooks)
/// e um por perfil de cluster (hooks + regras de permissão).
pub fn hooks_settings_path(profile: Option<crate::policy::Profile>) -> io::Result<PathBuf> {
    let name = match profile {
        None => "hooks-settings.json".to_string(),
        Some(p) => format!("hooks-settings-{}.json", p.as_str()),
    };
    Ok(runtime_dir()?.join(name))
}
