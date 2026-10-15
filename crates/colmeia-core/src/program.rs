use std::env;
use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// Encontra o executável de `name`.
///
/// Um app aberto pelo menu do desktop não herda o PATH do shell do usuário,
/// então quem instalou o `claude` via nvm ou no `~/.local/bin` não seria
/// encontrado só pelo PATH. Por isso, além do PATH, olhamos os locais de
/// instalação conhecidos dentro de `home`.
pub fn resolve_program(name: &str, path_var: Option<&str>, home: Option<&Path>) -> Result<PathBuf> {
    if name.contains('/') || name.contains('\\') {
        let p = PathBuf::from(name);
        return if is_executable(&p) { Ok(p) } else { Err(Error::ProgramNotFound(name.into())) };
    }

    let from_path = path_var
        .into_iter()
        .flat_map(env::split_paths)
        .map(|dir| dir.join(name));

    let from_home = home.into_iter().flat_map(|h| {
        let mut c = vec![
            h.join(".local/bin").join(name),
            h.join(".claude/local").join(name),
            h.join(".npm-global/bin").join(name),
            h.join(".bun/bin").join(name),
        ];
        // Windows: npm global fica em %APPDATA%\npm.
        if cfg!(windows) {
            c.push(h.join("AppData/Roaming/npm").join(name));
        }
        // nvm: a versão mais nova primeiro.
        if let Ok(rd) = h.join(".nvm/versions/node").read_dir() {
            let mut versions: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            versions.sort_by(|a, b| b.cmp(a));
            c.extend(versions.into_iter().map(|v| v.join("bin").join(name)));
        }
        c
    });

    from_path
        .chain(from_home)
        .flat_map(with_extensions)
        .find(|p| is_executable(p))
        .ok_or_else(|| Error::ProgramNotFound(name.into()))
}

/// No Windows, `claude` também pode ser `claude.exe`, `claude.cmd`... na
/// ordem do PATHEXT. No Unix, só o próprio nome.
fn with_extensions(p: PathBuf) -> Vec<PathBuf> {
    if cfg!(windows) && p.extension().is_none() {
        let exts = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        return exts
            .split(';')
            .filter(|e| !e.is_empty())
            .map(|e| p.with_extension(e.trim_start_matches('.').to_ascii_lowercase()))
            .collect();
    }
    vec![p]
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// No Windows, executável é questão de extensão (já filtrada pelo PATHEXT).
#[cfg(windows)]
fn is_executable(p: &Path) -> bool {
    p.is_file()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn fake_exe(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "#!/bin/sh\n").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = env::temp_dir().join(format!("colmeia-prog-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn acha_pelo_path() {
        let d = tmp("path");
        fake_exe(&d.join("bin/agente"));
        let path = d.join("bin").display().to_string();
        assert_eq!(resolve_program("agente", Some(&path), None).unwrap(), d.join("bin/agente"));
    }

    #[test]
    fn acha_no_nvm_mais_novo_quando_fora_do_path() {
        let home = tmp("nvm");
        fake_exe(&home.join(".nvm/versions/node/v20.1.0/bin/agente"));
        fake_exe(&home.join(".nvm/versions/node/v22.17.0/bin/agente"));
        let got = resolve_program("agente", Some("/nao/existe"), Some(&home)).unwrap();
        assert_eq!(got, home.join(".nvm/versions/node/v22.17.0/bin/agente"));
    }

    #[test]
    fn ignora_arquivo_sem_permissao_de_execucao() {
        let d = tmp("noexec");
        fs::create_dir_all(d.join("bin")).unwrap();
        fs::write(d.join("bin/agente"), "x").unwrap();
        let path = d.join("bin").display().to_string();
        assert!(matches!(
            resolve_program("agente", Some(&path), None),
            Err(Error::ProgramNotFound(_))
        ));
    }

    #[test]
    fn caminho_absoluto_e_usado_direto() {
        assert_eq!(resolve_program("/bin/sh", None, None).unwrap(), PathBuf::from("/bin/sh"));
    }
}
