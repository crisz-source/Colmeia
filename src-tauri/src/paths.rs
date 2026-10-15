use std::env;
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::PathBuf;

/// Pasta privada do Colmeia para o socket e o arquivo de hooks.
///
/// `$XDG_RUNTIME_DIR` já é exclusivo do usuário; sem ele, cai para
/// `/tmp/colmeia-<uid>`. Em qualquer caso a pasta precisa ser nossa e 0700:
/// quem fala com o socket consegue abrir terminais.
pub fn runtime_dir() -> io::Result<PathBuf> {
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

pub fn socket_path() -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join("colmeia.sock"))
}

pub fn hooks_settings_path() -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join("hooks-settings.json"))
}
