//! Arquivos anexados no chat (PDF, planilha, .zip, código, qualquer tipo).
//!
//! Imagem vai como bloco `image` (imagens.rs). O resto fica gravado em
//! `<dados>/anexos/<pasta própria>/<nome original>` e o agente recebe o
//! caminho no texto da mensagem. Todo Claude abre com `--add-dir` nessa
//! pasta, para ler sem pedir permissão.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;

/// Maior arquivo aceito (depois de decodificado).
pub const MAX_FILE: usize = 50 * 1024 * 1024;
/// Anexos mais antigos que isto são apagados.
const KEEP: Duration = Duration::from_secs(30 * 24 * 3600);

/// Pasta dos anexos, criada se preciso.
pub fn dir() -> Result<PathBuf, String> {
    let d = crate::session::dir().map_err(|e| e.to_string())?.join("anexos");
    fs::create_dir_all(&d).map_err(|e| format!("não foi possível criar {}: {e}", d.display()))?;
    Ok(d)
}

/// Nome seguro para gravar: sem pastas, sem caracteres proibidos no
/// Windows, sem nomes reservados, até 120 caracteres.
fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut s: String = base
        .chars()
        .map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_string();
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
    if s.is_empty() || s == "." || s == ".." || reserved {
        s = format!("arquivo{}", if s.is_empty() || s.starts_with('.') { String::new() } else { format!("-{s}") });
    }
    if s.chars().count() > 120 {
        // Corta o nome e mantém a extensão.
        let ext = s.rsplit_once('.').map(|(_, e)| e).filter(|e| e.len() <= 10).map(|e| format!(".{e}")).unwrap_or_default();
        let keep: String = s.chars().take(120 - ext.chars().count()).collect();
        s = format!("{keep}{ext}");
    }
    s
}

/// Apaga só as pastas que este módulo criou (`a-*`) e já passaram do prazo.
fn clean(dir: &Path) {
    for f in fs::read_dir(dir).into_iter().flatten().flatten() {
        let ours = f.file_name().to_string_lossy().starts_with("a-");
        let old = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e > KEEP);
        if ours && old {
            let _ = fs::remove_dir_all(f.path());
        }
    }
}

fn save_in(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if bytes.len() > MAX_FILE {
        return Err(format!("'{name}' passa de {} MB", MAX_FILE / 1024 / 1024));
    }
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    // Uma pasta por anexo: dois "relatorio.pdf" não se sobrescrevem e o
    // agente vê o nome original.
    let sub = dir.join(format!("a-{ms}-{}-{n}", std::process::id()));
    fs::create_dir_all(&sub).map_err(|e| format!("não foi possível criar {}: {e}", sub.display()))?;
    let path = sub.join(safe_name(name));
    crate::write_private(&path, bytes).map_err(|e| format!("não foi possível gravar '{name}': {e}"))?;
    Ok(path)
}

/// Grava um anexo vindo da interface (base64) e devolve o caminho.
pub fn save(name: &str, data: &str) -> Result<PathBuf, String> {
    if data.len() > MAX_FILE / 3 * 4 + 8 {
        return Err(format!("'{name}' passa de {} MB", MAX_FILE / 1024 / 1024));
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| format!("'{name}': conteúdo inválido"))?;
    let d = dir()?;
    clean(&d);
    save_in(&d, name, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nome_seguro_tira_pastas_e_caracteres_proibidos() {
        assert_eq!(safe_name("relatório final.pdf"), "relatório final.pdf");
        assert_eq!(safe_name("..\\..\\Windows\\evil.zip"), "evil.zip");
        assert_eq!(safe_name("a/b/c.txt"), "c.txt");
        assert_eq!(safe_name("x<y>:z?.csv"), "x_y__z_.csv");
        assert_eq!(safe_name(".."), "arquivo");
        assert_eq!(safe_name("CON.txt"), "arquivo-CON.txt");
        assert_eq!(safe_name("com1"), "arquivo-com1");
        assert_eq!(safe_name("nome. "), "nome");
        let long = format!("{}.xlsx", "a".repeat(300));
        let s = safe_name(&long);
        assert_eq!(s.chars().count(), 120);
        assert!(s.ends_with(".xlsx"));
    }

    #[test]
    fn grava_cada_anexo_numa_pasta_com_o_nome_original() {
        let tmp = std::env::temp_dir().join(format!("colmeia-anexos-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let a = save_in(&tmp, "dados.zip", b"PK\x03\x04resto").unwrap();
        let b = save_in(&tmp, "dados.zip", b"outro").unwrap();
        assert_ne!(a, b);
        assert_eq!(a.file_name().unwrap(), "dados.zip");
        assert_eq!(fs::read(&a).unwrap(), b"PK\x03\x04resto");
        assert!(a.starts_with(&tmp) && b.starts_with(&tmp));
        let big = vec![0u8; MAX_FILE + 1];
        assert!(save_in(&tmp, "grande.bin", &big).is_err());
        let _ = fs::remove_dir_all(&tmp);
    }
}
