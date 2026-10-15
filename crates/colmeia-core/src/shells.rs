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

/// Lê o conteúdo de um `/etc/shells` e devolve os shells interativos que
/// existem, sem duplicatas (`/bin/bash` e `/usr/bin/bash` costumam ser o
/// mesmo arquivo), na ordem do arquivo.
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

#[cfg(test)]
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
