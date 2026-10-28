//! Atualização pelas releases do GitHub. O repositório é privado: o token vem
//! do `gh` logado nesta máquina (`gh auth token`) e nunca fica no app. O
//! `latest.json` e o instalador são assets da release, baixados pela API com
//! `Accept: application/octet-stream` (o GitHub redireciona para o arquivo e
//! o reqwest não repassa o token para outro host). A assinatura do
//! instalador é conferida pelo plugin do Tauri com a chave pública do
//! `tauri.conf.json`.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::AppHandle;
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::{app, session};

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

/// Saída de um comando do `gh`. Em erro devolve só o stderr: o stdout de
/// `gh auth token` é o token.
fn gh(args: &[&str]) -> Result<String, String> {
    let out = app::no_console(Command::new("gh").args(args))
        .output()
        .map_err(|e| format!("`gh` não encontrado ({e}): instale o GitHub CLI e rode `gh auth login`"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("`gh {}` falhou: {err}", args[0]));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// URL da API do `latest.json` na release (o id do asset muda a cada release).
fn manifesto_url(release: &Value) -> Result<String, String> {
    let tag = release["tag_name"].as_str().unwrap_or("?");
    release["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"] == MANIFESTO))
        .and_then(|x| x["url"].as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("a release {tag} não tem {MANIFESTO} (publicada antes da atualização automática)"))
}

/// Procura versão nova. `None`: já está na última.
pub async fn procurar(handle: &AppHandle) -> Result<Option<Update>, String> {
    let (token, url) = tauri::async_runtime::spawn_blocking(|| -> Result<_, String> {
        let token = gh(&["auth", "token"])?;
        let raw = gh(&["api", &format!("repos/{REPO}/releases/latest")])?;
        let release: Value = serde_json::from_str(&raw).map_err(|e| format!("resposta do GitHub inválida: {e}"))?;
        Ok((token, manifesto_url(&release)?))
    })
    .await
    .map_err(|e| e.to_string())??;
    let save = handle.clone();
    let updater = handle
        .updater_builder()
        .endpoints(vec![url.parse().map_err(|e| format!("{url}: {e}"))?])
        .and_then(|b| b.header("Authorization", format!("Bearer {token}")))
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
    use serde_json::json;

    #[test]
    fn adiamento_vale_ate_o_horario_gravado() {
        assert_eq!(adiada(100, None), None);
        assert_eq!(adiada(100, Some(100 + ADIAR_SEGUNDOS)), Some(100 + ADIAR_SEGUNDOS));
        assert_eq!(adiada(100 + ADIAR_SEGUNDOS, Some(100 + ADIAR_SEGUNDOS)), None, "no horário, volta a aparecer");
        assert_eq!(ADIAR_SEGUNDOS, 10_800);
    }

    #[test]
    fn acha_o_manifesto_entre_os_assets() {
        let r = json!({ "tag_name": "v0.7.0", "assets": [
            { "name": "Colmeia_0.7.0_x64-setup.exe", "url": "https://api.github.com/repos/o/r/releases/assets/1" },
            { "name": "latest.json", "url": "https://api.github.com/repos/o/r/releases/assets/2" },
        ]});
        assert_eq!(manifesto_url(&r).unwrap(), "https://api.github.com/repos/o/r/releases/assets/2");
        let antiga = json!({ "tag_name": "v0.6.0", "assets": [{ "name": "Colmeia_0.6.0_x64-setup.exe", "url": "x" }] });
        let e = manifesto_url(&antiga).unwrap_err();
        assert!(e.contains("v0.6.0") && e.contains("latest.json"), "{e}");
    }
}
