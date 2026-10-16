//! Árvore de arquivos do projeto e "abrir no editor".
//!
//! Só lista e abre caminhos dentro da pasta do projeto (conferido depois de
//! resolver links simbólicos): a interface manda raiz + caminho, e um `..`
//! ou um link para fora é recusado.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::app::home;

/// Pastas escondidas como no VS Code (files.exclude padrão).
const HIDDEN: &[&str] = &[".git", ".svn", ".hg", "CVS", ".DS_Store"];
/// Pasta com mais itens que isso mostra os primeiros e um aviso.
pub const MAX_ENTRIES: usize = 2000;

#[derive(Debug, Serialize, PartialEq)]
pub struct Entry {
    pub name: String,
    /// Caminho relativo à raiz do projeto, com `/`.
    pub path: String,
    pub dir: bool,
}

#[derive(Debug, Serialize)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// Quantos itens ficaram de fora por causa do limite.
    pub omitted: usize,
}

/// Resolve `rel` dentro de `root` e garante que o resultado (já sem links
/// simbólicos e `..`) continua dentro da raiz.
pub fn resolve(root: &str, rel: &str) -> Result<PathBuf, String> {
    let root = fs::canonicalize(root).map_err(|e| format!("pasta do projeto '{root}' inacessível: {e}"))?;
    let rel = rel.trim_start_matches('/');
    let target = fs::canonicalize(root.join(rel)).map_err(|e| format!("'{rel}' inacessível: {e}"))?;
    if !target.starts_with(&root) {
        return Err(format!("'{rel}' fica fora da pasta do projeto"));
    }
    Ok(target)
}

pub fn list(root: &str, rel: &str) -> Result<Listing, String> {
    let dir = resolve(root, rel)?;
    let prefix = rel.trim_matches('/');
    let mut entries: Vec<Entry> = fs::read_dir(&dir)
        .map_err(|e| format!("não foi possível ler '{}': {e}", dir.display()))?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            if HIDDEN.contains(&name.as_str()) {
                return None;
            }
            // Link para pasta conta como pasta (segue o link, como o VS Code).
            let dir = e.path().is_dir();
            let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            Some(Entry { name, path, dir })
        })
        .collect();
    entries.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    let omitted = entries.len().saturating_sub(MAX_ENTRIES);
    entries.truncate(MAX_ENTRIES);
    Ok(Listing { entries, omitted })
}

/// Editor usado ao clicar num arquivo: `COLMEIA_EDITOR`, senão o VS Code,
/// senão o programa padrão do sistema (`xdg-open` / Explorer).
fn editor() -> Result<PathBuf, String> {
    let path = env::var("PATH").ok();
    let find = |name: &str| colmeia_core::resolve_program(name, path.as_deref(), home().as_deref()).ok();
    if let Some(custom) = env::var_os("COLMEIA_EDITOR").filter(|v| !v.is_empty()) {
        let custom = custom.to_string_lossy().into_owned();
        return find(&custom).ok_or_else(|| format!("COLMEIA_EDITOR='{custom}' não encontrado"));
    }
    default_editors()
        .into_iter()
        .find_map(|n| find(&n))
        .ok_or_else(|| "nenhum editor encontrado: instale o VS Code (code) ou defina COLMEIA_EDITOR".into())
}

#[cfg(unix)]
fn default_editors() -> Vec<String> {
    ["code", "/snap/bin/code", "codium", "xdg-open"].map(String::from).to_vec()
}

/// Windows: o `Code.exe` direto (o `code.cmd` exigiria `cmd /c`, onde um `&`
/// no nome do arquivo viraria comando); senão o Explorer abre com o
/// programa padrão.
#[cfg(windows)]
fn default_editors() -> Vec<String> {
    let mut v = Vec::new();
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        v.push(PathBuf::from(local).join(r"Programs\Microsoft VS Code\Code.exe").display().to_string());
    }
    if let Some(pf) = env::var_os("ProgramFiles") {
        v.push(PathBuf::from(pf).join(r"Microsoft VS Code\Code.exe").display().to_string());
    }
    v.push("explorer.exe".into());
    v
}

/// Abre o arquivo (ou pasta) no editor, sem esperar ele fechar.
pub fn open_in_editor(root: &str, rel: &str) -> Result<String, String> {
    let target = resolve(root, rel)?;
    let editor = editor()?;
    crate::app::no_console(&mut Command::new(&editor))
        .arg(&target)
        .current_dir(Path::new(root))
        .env("PATH", crate::app::path_with_dir_of(&editor))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("não foi possível abrir {} com {}: {e}", target.display(), editor.display()))?;
    Ok(editor.file_name().and_then(|n| n.to_str()).unwrap_or("editor").to_string())
}

/// Abre uma pasta do próprio Colmeia (ex.: o registro de auditoria) no
/// gerenciador de arquivos do sistema.
pub fn open_folder(dir: &Path) -> Result<(), String> {
    let program = if cfg!(windows) { "explorer.exe" } else { "xdg-open" };
    crate::app::no_console(&mut Command::new(program))
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("não foi possível abrir {}: {e}", dir.display()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn project(tag: &str) -> PathBuf {
        let d = env::temp_dir().join(format!("colmeia-exp-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for p in ["src/b", ".git/objects", "Docs"] {
            fs::create_dir_all(d.join(p)).unwrap();
        }
        for f in ["zeta.txt", "Alfa.md", ".env", "src/main.rs", "src/b/x.rs"] {
            fs::write(d.join(f), "x").unwrap();
        }
        d
    }

    #[test]
    fn pastas_primeiro_ordem_alfabetica_e_git_escondido() {
        let d = project("ordem");
        let l = list(d.to_str().unwrap(), "").unwrap();
        let names: Vec<_> = l.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Docs", "src", ".env", "Alfa.md", "zeta.txt"]);
        let sub = list(d.to_str().unwrap(), "src").unwrap();
        assert_eq!(sub.entries[0], Entry { name: "b".into(), path: "src/b".into(), dir: true });
        assert_eq!(sub.entries[1].path, "src/main.rs");
    }

    #[test]
    fn caminho_para_fora_do_projeto_e_recusado() {
        let d = project("fora");
        let root = d.to_str().unwrap();
        assert!(list(root, "../").unwrap_err().contains("fora da pasta do projeto"));
        assert!(resolve(root, "src/../../").is_err());
        symlink("/etc", d.join("link-etc")).unwrap();
        assert!(resolve(root, "link-etc/passwd").unwrap_err().contains("fora da pasta do projeto"));
        assert!(open_in_editor(root, "link-etc/passwd").is_err());
    }

    #[test]
    fn link_para_dentro_do_projeto_e_aceito() {
        let d = project("dentro");
        symlink(d.join("src"), d.join("atalho")).unwrap();
        let l = list(d.to_str().unwrap(), "").unwrap();
        assert!(l.entries.iter().any(|e| e.name == "atalho" && e.dir));
        assert!(resolve(d.to_str().unwrap(), "atalho/main.rs").is_ok());
    }

    #[test]
    fn pasta_enorme_mostra_o_limite_e_quantos_faltam() {
        let d = project("grande");
        let big = d.join("muitos");
        fs::create_dir_all(&big).unwrap();
        for i in 0..(MAX_ENTRIES + 5) {
            fs::write(big.join(format!("f{i:05}")), "").unwrap();
        }
        let l = list(d.to_str().unwrap(), "muitos").unwrap();
        assert_eq!((l.entries.len(), l.omitted), (MAX_ENTRIES, 5));
    }
}
