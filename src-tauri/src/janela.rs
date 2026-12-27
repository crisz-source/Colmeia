//! Modo de janela escolhido pelo usuário, guardado num arquivo próprio
//! (`janela.json`) para a troca da pasta de agentes (que reescreve o
//! `config.json`) não apagá-lo. Lido e aplicado ao abrir, inclusive depois
//! de uma atualização, porque o arquivo fica em `%APPDATA%\Colmeia`.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Default)]
struct JanelaCfg {
    #[serde(default)]
    mode: String,
}

fn file() -> Option<PathBuf> {
    crate::session::dir().ok().map(|d| d.join("janela.json"))
}

/// Os únicos modos aceitos. A mesma validação vale para ler e para gravar.
fn is_valid(mode: &str) -> bool {
    matches!(mode, "janela" | "maximizada" | "cheia" | "sem-borda")
}

/// Modo salvo, já validado. Padrão: "janela".
pub fn read_mode() -> String {
    let m = file()
        .and_then(|f| fs::read(f).ok())
        .and_then(|b| serde_json::from_slice::<JanelaCfg>(&b).ok())
        .map(|c| c.mode)
        .unwrap_or_default();
    if is_valid(&m) {
        m
    } else {
        "janela".to_string()
    }
}

pub fn write_mode(mode: &str) -> Result<(), String> {
    if !is_valid(mode) {
        return Err(format!("modo de janela inválido: {mode}"));
    }
    let f = file().ok_or("sem pasta de dados do Colmeia")?;
    let json = serde_json::to_vec_pretty(&JanelaCfg { mode: mode.to_string() }).map_err(|e| e.to_string())?;
    fs::write(f, json).map_err(|e| e.to_string())
}

/// Aplica o modo à janela. Guloso: ignora erros de cada passo para não
/// deixar a janela num estado quebrado se um deles falhar.
#[cfg(desktop)]
pub fn apply(window: &tauri::WebviewWindow, mode: &str) {
    match mode {
        "cheia" => {
            // Cada modo define o estado inteiro, sem herdar do anterior: vindo
            // de "sem-borda" (sem decoração + maximizado), só chamar
            // set_fullscreen deixava uma faixa de ~60 px. Zera antes.
            let _ = window.set_decorations(true);
            let _ = window.unmaximize();
            let _ = window.set_fullscreen(true);
        }
        "maximizada" => {
            let _ = window.set_fullscreen(false);
            let _ = window.set_decorations(true);
            let _ = window.maximize();
        }
        "sem-borda" => {
            // Sem borda ocupa a tela: fica consistente ao reabrir (não herda
            // o tamanho anterior) e o usuário não perde a área de arrastar e
            // os botões, que somem junto com a borda.
            let _ = window.set_fullscreen(false);
            let _ = window.set_decorations(false);
            let _ = window.maximize();
        }
        _ => {
            let _ = window.set_fullscreen(false);
            let _ = window.set_decorations(true);
            let _ = window.unmaximize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_aceita_os_quatro_modos() {
        for m in ["janela", "maximizada", "cheia", "sem-borda"] {
            assert!(is_valid(m), "{m} deveria valer");
        }
        for m in ["", "abc", "fullscreen", "Janela", "maximized"] {
            assert!(!is_valid(m), "{m} não deveria valer");
        }
    }
}
