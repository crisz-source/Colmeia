//! Atualização pelas releases do GitHub. O repositório é público: o
//! `latest.json` vem do endereço fixo da última release
//! (`releases/latest/download/latest.json`), sem token nem `gh`, e aponta o
//! instalador como asset da API, baixado com `Accept: application/octet-stream`
//! (o GitHub redireciona para o arquivo). A assinatura do instalador é
//! conferida pelo plugin do Tauri com a chave pública do `tauri.conf.json`:
//! sem ela, nada é instalado.

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::session;

const REPO: &str = "crisz-source/Colmeia";
const MANIFESTO: &str = "latest.json";
/// "Atualizar depois" esconde o aviso por 3 horas.
pub const ADIAR_SEGUNDOS: u64 = 3 * 60 * 60;

#[derive(Default, Serialize, Deserialize)]
struct Estado {
    adiada_ate: Option<u64>,
}

fn arquivo() -> io::Result<PathBuf> {
    Ok(session::dir()?.join("atualizacao.json"))
}

fn ler() -> Estado {
    arquivo().ok().and_then(|f| fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Até quando o aviso fica escondido, se ainda estiver adiado.
pub fn adiada(agora: u64, ate: Option<u64>) -> Option<u64> {
    ate.filter(|&ate| agora < ate)
}

pub fn adiada_agora() -> Option<u64> {
    adiada(session::now(), ler().adiada_ate)
}

/// Grava o adiamento (vale também depois de fechar e abrir o app).
pub fn adiar() -> Result<u64, String> {
    let ate = session::now() + ADIAR_SEGUNDOS;
    let json = serde_json::to_vec_pretty(&Estado { adiada_ate: Some(ate) }).map_err(|e| e.to_string())?;
    let file = arquivo().map_err(|e| e.to_string())?;
    session::write_atomic(&file, &json).map_err(|e| format!("não foi possível gravar {}: {e}", file.display()))?;
    Ok(ate)
}

/// Marca o começo de uma atualização (de/para e a hora), para a versão nova
/// dizer quanto tempo levou e mostrar as novidades.
pub fn marcar_inicio(de: &str, para: &str) {
    if let Ok(dir) = session::dir() {
        let json = serde_json::json!({ "de": de, "para": para, "t": session::now() });
        let _ = session::write_atomic(&dir.join("atualizacao-em-curso.json"), json.to_string().as_bytes());
    }
}

/// Na versão nova: de onde veio e quantos segundos levou, se a marca é para
/// esta versão. Apaga a marca.
pub fn terminada(versao_atual: &str) -> Option<serde_json::Value> {
    let file = session::dir().ok()?.join("atualizacao-em-curso.json");
    let v: serde_json::Value = serde_json::from_slice(&fs::read(&file).ok()?).ok()?;
    let _ = fs::remove_file(&file);
    (v["para"].as_str() == Some(versao_atual)).then(|| {
        let secs = session::now().saturating_sub(v["t"].as_u64().unwrap_or(0));
        serde_json::json!({ "de": v["de"], "para": versao_atual, "segundos": secs })
    })
}

/// Endereço público do `latest.json` da última release.
fn manifesto_url() -> String {
    format!("https://github.com/{REPO}/releases/latest/download/{MANIFESTO}")
}

/// Procura versão nova. `None`: já está na última.
pub async fn procurar(handle: &AppHandle) -> Result<Option<Update>, String> {
    let url = manifesto_url();
    let save = handle.clone();
    let updater = handle
        .updater_builder()
        .endpoints(vec![url.parse().map_err(|e| format!("{url}: {e}"))?])
        .and_then(|b| b.header("Accept", "application/octet-stream"))
        .map_err(|e| e.to_string())?
        // No Windows o instalador fecha o app com `exit(0)`: os eventos de
        // saída não rodam, então a sessão é salva aqui.
        .on_before_exit(move || crate::save_session_once(&save))
        .build()
        .map_err(|e| e.to_string())?;
    updater.check().await.map_err(|e| format!("não foi possível consultar a release: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adiamento_vale_ate_o_horario_gravado() {
        assert_eq!(adiada(100, None), None);
        assert_eq!(adiada(100, Some(100 + ADIAR_SEGUNDOS)), Some(100 + ADIAR_SEGUNDOS));
        assert_eq!(adiada(100 + ADIAR_SEGUNDOS, Some(100 + ADIAR_SEGUNDOS)), None, "no horário, volta a aparecer");
        assert_eq!(ADIAR_SEGUNDOS, 10_800);
    }

    #[test]
    fn manifesto_vem_do_endereco_publico_da_ultima_release() {
        assert_eq!(manifesto_url(), "https://github.com/crisz-source/Colmeia/releases/latest/download/latest.json");
    }
}
