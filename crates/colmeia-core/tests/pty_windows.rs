//! Testes com processos reais no ConPTY (Windows). No Linux os
//! equivalentes estão em pty.rs. Rodar no Windows: cargo test -p colmeia-core
#![cfg(windows)]

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use colmeia_core::{installed_shells, resolve_program, PaneEvent, PaneId, PaneManager, SpawnSpec, Status};

const TIMEOUT: Duration = Duration::from_secs(10);

fn cmd() -> PathBuf {
    std::env::var_os("ComSpec").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows\System32\cmd.exe".into())
}

fn spawn(mgr: &PaneManager, args: &[&str], env_remove: Vec<String>, history: Vec<u8>) -> (PaneId, Receiver<PaneEvent>) {
    let (tx, rx) = channel();
    let spec = SpawnSpec {
        program: cmd(),
        args: args.iter().map(|s| s.to_string()).collect(),
        cwd: std::env::temp_dir(),
        env: vec![],
        env_remove,
        rows: 24,
        cols: 80,
        history,
    };
    let id = mgr.spawn(spec, Arc::new(move |ev| { let _ = tx.send(ev); })).expect("spawn no ConPTY");
    (id, rx)
}

/// Junta a saída até `pred` valer ou o processo sair.
fn collect(rx: &Receiver<PaneEvent>, pred: impl Fn(&str) -> bool) -> (String, Option<u32>) {
    let deadline = Instant::now() + TIMEOUT;
    let mut out = Vec::new();
    let mut code = None;
    while Instant::now() < deadline && !pred(&String::from_utf8_lossy(&out)) && code.is_none() {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(PaneEvent::Output(b)) => out.extend(b),
            Ok(PaneEvent::Exited { code: c, .. }) => code = Some(c),
            Err(_) => {}
        }
    }
    (String::from_utf8_lossy(&out).into_owned(), code)
}

#[test]
fn saida_e_codigo_de_saida_pelo_conpty() {
    let mgr = PaneManager::new();
    let (_, rx) = spawn(&mgr, &["/c", "echo colmeia-ok & exit 7"], vec![], vec![]);
    let (out, _) = collect(&rx, |s| s.contains("colmeia-ok"));
    assert!(out.contains("colmeia-ok"), "{out:?}");
    let (_, code) = collect(&rx, |_| false);
    assert_eq!(code, Some(7));
}

#[test]
fn close_encerra_processo_que_nao_sairia_sozinho() {
    let mgr = PaneManager::new();
    let (id, rx) = spawn(&mgr, &["/c", "ping -n 1000 127.0.0.1 > nul"], vec![], vec![]);
    std::thread::sleep(Duration::from_millis(500));
    mgr.close(id).unwrap();
    let (_, code) = collect(&rx, |_| false);
    assert!(code.is_some(), "processo não saiu depois do close");
}

#[test]
fn cada_painel_recebe_colmeia_pane_id_e_variavel_removida_nao_chega() {
    std::env::set_var("COLMEIA_TESTE_HERDADA", "vazou");
    let mgr = PaneManager::new();
    let (id, rx) = spawn(
        &mgr,
        &["/c", "echo id=%COLMEIA_PANE_ID% herdada=[%COLMEIA_TESTE_HERDADA%]"],
        vec!["COLMEIA_TESTE_HERDADA".into()],
        vec![],
    );
    let (out, _) = collect(&rx, |s| s.contains("herdada="));
    assert!(out.contains(&format!("id={id}")), "{out:?}");
    // cmd mostra a variável não definida literalmente.
    assert!(out.contains("herdada=[%COLMEIA_TESTE_HERDADA%]"), "{out:?}");
}

#[test]
fn historico_inicial_vem_antes_da_saida_nova_e_status_vira_exited() {
    let mgr = PaneManager::new();
    let (id, rx) = spawn(&mgr, &["/c", "echo saida-nova"], vec![], b"tela-anterior\r\n".to_vec());
    let _ = collect(&rx, |_| false);
    let hist = String::from_utf8_lossy(&mgr.scrollback(id).unwrap()).into_owned();
    assert!(hist.find("tela-anterior") < hist.find("saida-nova"), "{hist:?}");
    assert!(matches!(mgr.status(id).unwrap(), Status::Exited { .. }));
}

#[test]
fn acha_shells_e_programas_do_windows() {
    let shells = installed_shells();
    assert!(shells.iter().any(|s| s.name == "cmd"), "{shells:?}");
    let path = std::env::var("PATH").ok();
    let found = resolve_program("cmd", path.as_deref(), None).expect("cmd pelo PATH + PATHEXT");
    assert!(found.to_string_lossy().to_lowercase().ends_with("cmd.exe"), "{found:?}");
}
