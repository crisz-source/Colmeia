//! Notificação do sistema que sabe para onde ir quando clicada.
//!
//! O plugin de notificação do Tauri não avisa o clique no Windows. Aqui o
//! toast é montado direto (o mesmo `tauri-winrt-notification` que o plugin
//! usa por baixo) com um tratador de ativação: o clique traz a janela que
//! avisou para a frente e manda a ela `notification-click` com o `token`, que
//! a interface usa para abrir o agente que espera. Nos outros sistemas a
//! notificação sai pelo plugin, sem o clique.

use tauri::{AppHandle, WebviewWindow};

/// Evento mandado à janela quando a notificação dela é clicada.
pub const CLICK_EVENT: &str = "notification-click";

#[cfg(windows)]
pub fn show(app: &AppHandle, window: &WebviewWindow, title: &str, body: &str, token: &str) -> Result<(), String> {
    use tauri::{Emitter, Manager};
    use tauri_winrt_notification::Toast;

    // Como o plugin: o AppUserModelID do app só existe instalado; rodando de
    // target\debug ou target\release, o Windows só mostra com o do PowerShell.
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().map(|p| p.display().to_string()).unwrap_or_default();
    let sep = std::path::MAIN_SEPARATOR;
    let dev = dir.ends_with(&format!("{sep}target{sep}debug")) || dir.ends_with(&format!("{sep}target{sep}release"));
    let identifier = app.config().identifier.clone();
    let app_id = if dev { Toast::POWERSHELL_APP_ID.to_string() } else { identifier };

    let handle = app.clone();
    let label = window.label().to_string();
    let (title, body, token) = (title.to_string(), body.to_string(), token.to_string());
    // O toast (objeto COM) não passa entre threads: é montado e mostrado
    // fora da thread da interface (`show` espera um pouco depois de mostrar).
    std::thread::spawn(move || {
        let toast = Toast::new(&app_id).title(&title).text1(&body).on_activated(move |_action| {
            if let Some(w) = handle.get_webview_window(&label) {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
            let _ = handle.emit_to(label.as_str(), CLICK_EVENT, token.clone());
            Ok(())
        });
        if let Err(e) = toast.show() {
            eprintln!("colmeia: notificação: {e:?}");
        }
    });
    Ok(())
}

#[cfg(not(windows))]
pub fn show(app: &AppHandle, _window: &WebviewWindow, title: &str, body: &str, _token: &str) -> Result<(), String> {
    use tauri_plugin_notification::NotificationExt;
    app.notification().builder().title(title).body(body).show().map_err(|e| e.to_string())
}
