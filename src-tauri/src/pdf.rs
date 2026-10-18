//! PDF dos relatórios: o HTML do relatório impresso por um navegador em
//! modo headless (Edge no Windows, que vem com o sistema; Chromium/Chrome no
//! Linux). Não aumenta o binário nem precisa de fonte embutida.
//!
//! Cuidados:
//! - perfil temporário próprio (`--user-data-dir`): não toca no navegador
//!   que o usuário tem aberto;
//! - o `msedge.exe` devolve o controle antes de o PDF existir (delega para
//!   outro processo; visto no teste): espera o arquivo aparecer, começar com
//!   `%PDF` e parar de crescer;
//! - sem navegador, o relatório segue em `.md`/`.json` e o motivo é avisado.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(60);

/// Navegador para imprimir: `COLMEIA_PDF_BROWSER`, senão os locais padrão.
pub fn browser() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("COLMEIA_PDF_BROWSER") {
        return Some(PathBuf::from(p)).filter(|p| p.is_file());
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
                candidates.push(base.join("Microsoft/Edge/Application/msedge.exe"));
                candidates.push(base.join("Google/Chrome/Application/chrome.exe"));
            }
        }
    } else {
        let path = std::env::var("PATH").ok();
        for name in ["chromium", "chromium-browser", "google-chrome", "google-chrome-stable", "microsoft-edge"] {
            if let Ok(p) = colmeia_core::resolve_program(name, path.as_deref(), None) {
                candidates.push(p);
            }
        }
        candidates.push(PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

static NEXT: AtomicU64 = AtomicU64::new(1);

/// Imprime `html` em `out` (PDF A4).
pub fn html_to_pdf(html: &str, out: &Path) -> Result<(), String> {
    let program = browser().ok_or("nenhum navegador para gerar o PDF (Edge, Chrome ou Chromium); defina COLMEIA_PDF_BROWSER")?;
    let work = std::env::temp_dir().join(format!("colmeia-pdf-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
    fs::create_dir_all(work.join("perfil")).map_err(|e| e.to_string())?;
    let page = work.join("relatorio.html");
    fs::write(&page, html).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(out);
    let result = print(&program, &page, &work.join("perfil"), out);
    // O navegador pode demorar a soltar o perfil; a limpeza é melhor esforço.
    for _ in 0..10 {
        if fs::remove_dir_all(&work).is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(300));
    }
    result
}

/// Depois que o navegador sai, quanto ainda esperar o PDF (o Edge delega a
/// impressão a outro processo e sai antes de o arquivo existir).
const AFTER_EXIT: Duration = Duration::from_secs(10);

fn print(program: &Path, page: &Path, profile: &Path, out: &Path) -> Result<(), String> {
    let url = format!("file:///{}", page.display().to_string().replace('\\', "/").trim_start_matches('/'));
    let mut child = crate::app::no_console(&mut Command::new(program))
        .args(["--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--no-pdf-header-footer"])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--print-to-pdf={}", out.display()))
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("não foi possível executar {}: {e}", program.display()))?;
    // O stderr diz por que não saiu PDF (sandbox negado, arquivo inacessível):
    // sem ele, a falha era só "não gerou em 60 s".
    let mut stderr = child.stderr.take().expect("stderr");
    let errors = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut std::io::Read::take(&mut stderr, 64 * 1024), &mut buf);
        buf
    });
    let tail = |errors: thread::JoinHandle<Vec<u8>>| -> String {
        let text = String::from_utf8_lossy(&errors.join().unwrap_or_default()).to_string();
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        // A linha FATAL/ERROR do Chromium diz o motivo; quando ele trava, o fim
        // do stderr é só o rodapé do despejo de pilha ("[end of stack trace]").
        let cause = lines.iter().find(|l| l.contains("FATAL")).or_else(|| lines.iter().find(|l| l.contains("ERROR")));
        match cause {
            Some(l) => format!(": {}", l.chars().take(300).collect::<String>()),
            None if lines.is_empty() => String::new(),
            None => format!(": {}", lines[lines.len().saturating_sub(2)..].join(" | ")),
        }
    };
    let deadline = Instant::now() + TIMEOUT;
    let mut exited_at: Option<Instant> = None;
    // O processo pode sair antes do PDF existir: o que vale é o arquivo.
    let mut last_size = None;
    loop {
        if exited_at.is_none() && matches!(child.try_wait(), Ok(Some(_))) {
            exited_at = Some(Instant::now());
        }
        if let Ok(meta) = fs::metadata(out) {
            let size = meta.len();
            let header_ok = fs::read(out).map(|b| b.starts_with(b"%PDF")).unwrap_or(false);
            if header_ok && size > 0 && last_size == Some(size) {
                let _ = child.wait();
                return Ok(());
            }
            last_size = Some(size);
        }
        if exited_at.is_some_and(|t| t.elapsed() >= AFTER_EXIT) && last_size.is_none() {
            return Err(format!("o navegador ({}) terminou sem gerar o PDF{}", program.display(), tail(errors)));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("o navegador não gerou o PDF em {} s{}", TIMEOUT.as_secs(), tail(errors)));
        }
        thread::sleep(Duration::from_millis(300));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gera um PDF de verdade quando há navegador (no Windows, sempre há o
    /// Edge); sem navegador, confere a mensagem de erro.
    #[test]
    fn imprime_html_em_pdf_com_acentos() {
        let d = std::env::temp_dir().join(format!("colmeia-pdf-teste-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let out = d.join("t.pdf");
        let r = html_to_pdf("<!doctype html><meta charset=utf-8><h1>Auditoria — ação, Contêiner</h1>", &out);
        match browser() {
            Some(_) => {
                r.unwrap();
                let bytes = fs::read(&out).unwrap();
                assert!(bytes.starts_with(b"%PDF"), "não é PDF");
                assert!(bytes.len() > 1000);
            }
            None => assert!(r.unwrap_err().contains("nenhum navegador")),
        }
        let _ = fs::remove_dir_all(&d);
    }
}
