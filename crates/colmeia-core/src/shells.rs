use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

/// Shells interativos que fazem sentido oferecer num terminal. O
/// `/etc/shells` também lista `rbash`, `tmux`, `screen` e `sh`/`dash`, que
/// não são escolhas úteis para o dia a dia.
const INTERACTIVE: &[&str] = &["bash", "zsh", "fish", "nu", "elvish", "xonsh", "pwsh"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    pub name: String,
    pub path: PathBuf,
}

/// Shells interativos instalados nesta máquina.
#[cfg(unix)]
pub fn installed_shells() -> Vec<Shell> {
    parse_shells(&fs::read_to_string("/etc/shells").unwrap_or_default())
}

/// Windows: PowerShell 7, Windows PowerShell, cmd, Git Bash e WSL, nesta
/// ordem, os que existirem.
#[cfg(windows)]
pub fn installed_shells() -> Vec<Shell> {
    use std::env;
    let var = |k: &str| env::var_os(k).map(PathBuf::from);
    let sys = var("SystemRoot").unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join("System32");
    let pf = var("ProgramFiles").unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let path = env::var("PATH").ok();
    let on_path = |n: &str| crate::resolve_program(n, path.as_deref(), None).ok();
    let candidates: Vec<(&str, Option<PathBuf>)> = vec![
        ("pwsh", on_path("pwsh").or_else(|| Some(pf.join(r"PowerShell\7\pwsh.exe")))),
        ("powershell", Some(sys.join(r"WindowsPowerShell\v1.0\powershell.exe"))),
        ("cmd", var("ComSpec").or_else(|| Some(sys.join("cmd.exe")))),
        ("git bash", Some(pf.join(r"Git\bin\bash.exe"))),
        ("wsl", Some(sys.join("wsl.exe"))),
    ];
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter_map(|(name, p)| {
            let p = p?;
            let real = fs::canonicalize(&p).ok()?;
            (p.is_file() && seen.insert(real)).then(|| Shell { name: name.into(), path: p })
        })
        .collect()
}

/// Lê o conteúdo de um `/etc/shells` e devolve os shells interativos que
/// existem, sem duplicatas (`/bin/bash` e `/usr/bin/bash` costumam ser o
/// mesmo arquivo), na ordem do arquivo.
#[cfg_attr(windows, allow(dead_code))]
pub fn parse_shells(etc_shells: &str) -> Vec<Shell> {
    let mut seen = HashSet::new();
    etc_shells
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with('/'))
        .filter_map(|l| {
            let path = PathBuf::from(l);
            let name = path.file_name()?.to_str()?.to_owned();
            if !INTERACTIVE.contains(&name.as_str()) {
                return None;
            }
            let real = fs::canonicalize(&path).ok()?;
            seen.insert(real).then_some(Shell { name, path })
        })
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn filtra_nao_interativos_e_duplicatas() {
        // Na máquina de teste /bin é link para /usr/bin (Ubuntu 22.04).
        let etc = "# comentário\n/bin/sh\n/bin/bash\n/usr/bin/bash\n/bin/rbash\n/usr/bin/tmux\n/usr/bin/screen\n";
        let got = parse_shells(etc);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].name, "bash");
        assert_eq!(got[0].path, PathBuf::from("/bin/bash"));
    }

    #[test]
    fn ignora_shell_listado_mas_nao_instalado() {
        assert!(parse_shells("/usr/bin/zsh-que-nao-existe\n/opt/nada/fish\n").is_empty());
    }

    #[test]
    fn arquivo_vazio_ou_so_comentarios() {
        assert!(parse_shells("").is_empty());
        assert!(parse_shells("# nada\n\n").is_empty());
    }
}
