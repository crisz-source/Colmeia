//! Imagens para os agentes.
//!
//! - Chat: a interface manda cada imagem em base64 e ela segue como bloco
//!   `image` na mensagem (stream-json).
//! - Terminais e MCP: a imagem fica num arquivo em `<dados>/imagens` e o
//!   agente recebe o caminho. Todo Claude abre com `--add-dir` nessa pasta,
//!   para ler sem pedir permissão.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::Deserialize;
use serde_json::{json, Value};

/// Maior imagem em base64 que a API aceita.
const MAX_BASE64: usize = 5 * 1024 * 1024;
const MAX_FILE: u64 = 20 * 1024 * 1024;
pub const MAX_IMAGES: usize = 10;
/// Uma requisição da API tem no máximo 32 MB; sobra para o texto.
const MAX_TOTAL_BASE64: usize = 28 * 1024 * 1024;
/// Imagens salvas mais antigas que isto são apagadas.
const KEEP: Duration = Duration::from_secs(30 * 24 * 3600);

/// Imagem vinda da interface.
#[derive(Debug, Clone, Deserialize)]
pub struct Image {
    pub media_type: String,
    /// Base64, sem o prefixo `data:`.
    pub data: String,
}

pub fn validate(images: &[Image]) -> Result<(), String> {
    if images.len() > MAX_IMAGES {
        return Err(format!("no máximo {MAX_IMAGES} imagens por mensagem"));
    }
    for i in images {
        if !matches!(i.media_type.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp") {
            return Err(format!("formato de imagem não aceito: {}", i.media_type));
        }
        if i.data.is_empty() || i.data.len() > MAX_BASE64 {
            return Err("imagem vazia ou maior que 5 MB".into());
        }
    }
    if images.iter().map(|i| i.data.len()).sum::<usize>() > MAX_TOTAL_BASE64 {
        return Err("as imagens juntas passam do limite de uma mensagem; envie em partes".into());
    }
    Ok(())
}

/// `content` da mensagem: só texto continua sendo uma string. Com imagens,
/// elas vêm antes e o texto por último (o "/comando" é lido do último bloco).
pub fn content(text: &str, images: &[Image]) -> Value {
    if images.is_empty() {
        return json!(text);
    }
    let mut blocks: Vec<Value> = images
        .iter()
        .map(|i| json!({ "type": "image", "source": { "type": "base64", "media_type": i.media_type, "data": i.data } }))
        .collect();
    if !text.is_empty() {
        blocks.push(json!({ "type": "text", "text": text }));
    }
    Value::Array(blocks)
}

/// Extensão pelo conteúdo do arquivo, não pelo nome.
fn sniff(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some("gif")
    } else if b.len() > 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// Pasta das imagens, criada se preciso.
pub fn dir() -> Result<PathBuf, String> {
    let d = crate::session::dir().map_err(|e| e.to_string())?.join("imagens");
    fs::create_dir_all(&d).map_err(|e| format!("não foi possível criar {}: {e}", d.display()))?;
    Ok(d)
}

fn save_in(dir: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let ext = sniff(bytes).ok_or("não é uma imagem PNG, JPEG, GIF ou WebP")?;
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("img-{ms}-{}-{n}.{ext}", std::process::id()));
    crate::write_private(&path, bytes).map_err(|e| format!("não foi possível gravar a imagem: {e}"))?;
    Ok(path)
}

/// Apaga só o que este módulo criou (`img-*`) e já passou do prazo.
fn clean(dir: &Path) {
    for f in fs::read_dir(dir).into_iter().flatten().flatten() {
        let ours = f.file_name().to_string_lossy().starts_with("img-");
        let old = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e > KEEP);
        if ours && old {
            let _ = fs::remove_file(f.path());
        }
    }
}

/// Grava uma imagem colada num terminal e devolve o caminho.
pub fn save(image: &Image) -> Result<PathBuf, String> {
    validate(std::slice::from_ref(image))?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(&image.data).map_err(|_| "imagem inválida")?;
    let d = dir()?;
    clean(&d);
    save_in(&d, &bytes)
}

/// Imagens passadas por caminho (MCP): confere e copia todas para a pasta
/// que os agentes leem. Caminho relativo vale a partir de `base`.
pub fn import(paths: &[String], base: &Path) -> Result<Vec<PathBuf>, String> {
    if paths.is_empty() {
        return Ok(vec![]);
    }
    if paths.len() > MAX_IMAGES {
        return Err(format!("no máximo {MAX_IMAGES} imagens por mensagem"));
    }
    let d = dir()?;
    clean(&d);
    import_in(&d, paths, base)
}

fn import_in(dir: &Path, paths: &[String], base: &Path) -> Result<Vec<PathBuf>, String> {
    // Lê e confere todas antes de gravar a primeira.
    let mut all = Vec::new();
    for p in paths {
        let full = base.join(p);
        let meta = fs::metadata(&full).map_err(|e| format!("imagem '{p}': {e}"))?;
        if !meta.is_file() || meta.len() > MAX_FILE {
            return Err(format!("imagem '{p}': não é um arquivo de até 20 MB"));
        }
        let bytes = fs::read(&full).map_err(|e| format!("imagem '{p}': {e}"))?;
        sniff(&bytes).ok_or_else(|| format!("imagem '{p}': não é PNG, JPEG, GIF ou WebP"))?;
        all.push(bytes);
    }
    all.iter().map(|b| save_in(dir, b)).collect()
}

/// Texto da tarefa com os caminhos das imagens no fim, sem quebra de linha
/// a mais: no terminal, o texto é digitado.
pub fn with_paths(text: &str, images: &[PathBuf]) -> String {
    if images.is_empty() {
        return text.to_string();
    }
    let list: Vec<String> = images.iter().map(|p| format!("\"{}\"", p.display())).collect();
    format!("{text} [Imagens anexadas, abra cada uma com a ferramenta Read antes de responder: {}]", list.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nresto";

    fn img(media: &str, len: usize) -> Image {
        Image { media_type: media.into(), data: "A".repeat(len) }
    }

    #[test]
    fn conteudo_da_mensagem_com_e_sem_imagem() {
        assert_eq!(content("oi", &[]), json!("oi"));
        let c = content("/lesson x", &[img("image/png", 4)]);
        assert_eq!(c[0], json!({ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAAA" } }));
        assert_eq!(c[1], json!({ "type": "text", "text": "/lesson x" }));
        assert_eq!(content("", &[img("image/png", 4)]).as_array().unwrap().len(), 1, "sem bloco de texto vazio");
    }

    #[test]
    fn recusa_formato_tamanho_e_quantidade() {
        assert!(validate(&[img("image/png", 8)]).is_ok());
        assert!(validate(&[img("image/svg+xml", 8)]).is_err());
        assert!(validate(&[img("image/png", 0)]).is_err());
        assert!(validate(&[img("image/png", MAX_BASE64 + 1)]).is_err());
        assert!(validate(&vec![img("image/png", 8); MAX_IMAGES + 1]).is_err());
        assert!(validate(&vec![img("image/png", 4 * 1024 * 1024); 8]).is_err(), "total acima do limite da API");
    }

    #[test]
    fn importa_so_imagem_de_verdade_e_tudo_ou_nada() {
        let d = std::env::temp_dir().join(format!("colmeia-img-{}", std::process::id()));
        let out = d.join("out");
        fs::create_dir_all(&out).unwrap();
        fs::write(d.join("a.txt"), PNG).unwrap();
        fs::write(d.join("falsa.png"), b"senha=123").unwrap();
        assert!(import_in(&out, &["a.txt".into(), "falsa.png".into()], &d).unwrap_err().contains("falsa.png"));
        assert!(import_in(&out, &["nada.png".into()], &d).is_err());
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0, "erro em uma não grava nenhuma");
        let ok = import_in(&out, &["a.txt".into(), "a.txt".into()], &d).unwrap();
        assert!(ok[0] != ok[1] && ok[0].extension().unwrap() == "png");
        assert_eq!(fs::read(&ok[0]).unwrap(), PNG);
        let t = with_paths("veja", &ok);
        assert!(t.starts_with("veja [") && !t.contains('\n') && t.contains(&ok[1].display().to_string()));
        assert_eq!(with_paths("veja", &[]), "veja");
        let _ = fs::remove_dir_all(&d);
    }
}
