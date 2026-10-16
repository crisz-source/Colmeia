//! Alerta de credenciais: antes de abrir um Claude numa pasta, procura
//! arquivos com cara de chave ou senha. Um agente lê o que está na pasta
//! dele; uma chave da PROD esquecida ali vira contexto do modelo.
//!
//! Só avisa (não bloqueia) e olha só o nome dos arquivos, nunca o conteúdo.

use std::fs;
use std::path::Path;

const MAX_DEPTH: usize = 3;
const MAX_ENTRIES: usize = 20_000;
const MAX_HITS: usize = 20;
const SKIP_DIRS: &[&str] = &[
    ".git", "node_modules", "target", ".venv", "venv", "dist", "build", ".next", "vendor", "__pycache__", ".terraform",
    ".colmeia-worktrees",
];

/// Nome de arquivo com cara de credencial.
pub fn looks_sensitive(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let ext = Path::new(&n).extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext == "pub" {
        return false; // chave pública
    }
    const EXACT: &[&str] = &[
        ".env", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", "kubeconfig", "credentials", "credentials.json",
        ".git-credentials", ".netrc", ".pgpass", ".dockercfg",
    ];
    const EXT: &[&str] = &["pem", "key", "pfx", "p12", "jks", "keystore", "ppk", "kdbx", "ovpn"];
    if EXACT.contains(&n.as_str()) || EXT.contains(&ext) {
        return true;
    }
    if let Some(rest) = n.strip_prefix(".env.") {
        return !matches!(rest, "example" | "sample" | "template" | "dist" | "defaults");
    }
    // "app-manager-prod-key", "api_key.txt", "client_secret.json": nome
    // com key/secret em arquivo sem extensão ou de dado/texto (não código).
    let data_ext = matches!(ext, "" | "json" | "txt" | "yaml" | "yml" | "env" | "conf" | "cfg" | "ini");
    let stem = n.strip_suffix(&format!(".{ext}")).unwrap_or(&n);
    data_ext && (has_word(stem, "key") || has_word(stem, "secret") || stem.contains("senha") || stem.contains("password"))
}

/// `key` como palavra (separada por -, _, . ou começo/fim): "prod-key",
/// "api_key", "keys", mas não "keyboard" nem "monkey".
fn has_word(stem: &str, word: &str) -> bool {
    stem.split(['-', '_', '.', ' '])
        .any(|part| part == word || part == format!("{word}s") || (part.ends_with(word) && part.len() <= word.len() + 4 && part.starts_with("api")))
}

/// Caminhos relativos dos arquivos suspeitos, até 3 níveis de profundidade.
pub fn scan(root: &Path) -> Vec<String> {
    let mut hits = Vec::new();
    let mut seen = 0usize;
    walk(root, root, 0, &mut hits, &mut seen);
    hits.sort();
    hits
}

fn walk(root: &Path, dir: &Path, depth: usize, hits: &mut Vec<String>, seen: &mut usize) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        *seen += 1;
        if *seen > MAX_ENTRIES || hits.len() >= MAX_HITS {
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth + 1 < MAX_DEPTH && !SKIP_DIRS.contains(&name.as_str()) {
                walk(root, &e.path(), depth + 1, hits, seen);
            }
        } else if looks_sensitive(&name) {
            let rel = e.path().strip_prefix(root).map(|p| p.display().to_string()).unwrap_or(name);
            hits.push(rel.replace('\\', "/"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconhece_nomes_de_credencial() {
        for n in [
            ".env", ".env.local", "id_rsa", "server.pem", "tls.key", "cert.pfx", "kubeconfig", "app-manager-prod-key",
            "api_key.txt", "client_secret.json", "keys.json", "senha-banco.txt",
        ] {
            assert!(looks_sensitive(n), "{n}");
        }
        for n in [".env.example", "id_rsa.pub", "keyboard.ts", "monkey.rs", "keys.rs", "secret_scanner.py", "README.md", "package.json"] {
            assert!(!looks_sensitive(n), "{n}");
        }
    }

    #[test]
    fn varre_ate_tres_niveis_e_pula_pastas_de_dependencia() {
        let d = std::env::temp_dir().join(format!("colmeia-cred-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for p in ["a/b", "a/b/c/d", "node_modules/x"] {
            fs::create_dir_all(d.join(p)).unwrap();
        }
        for f in ["prod.pem", "a/.env", "a/b/id_rsa", "a/b/c/d/fundo.pem", "node_modules/x/k.pem", "a/ok.txt"] {
            fs::write(d.join(f), "").unwrap();
        }
        assert_eq!(scan(&d), ["a/.env", "a/b/id_rsa", "prod.pem"]);
        let _ = fs::remove_dir_all(&d);
    }
}
