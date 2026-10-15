//! Testes com processos reais em PTYs reais.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use colmeia_core::{Error, PaneEvent, PaneId, PaneManager, SpawnSpec};

const TIMEOUT: Duration = Duration::from_secs(5);

struct Probe {
    rx: Receiver<PaneEvent>,
    out: Vec<u8>,
    exit: Option<(u32, Option<String>)>,
}

impl Probe {
    /// Espera até `pred` valer para a saída acumulada; falha com a saída
    /// inteira na mensagem, para o diagnóstico não depender de rodar de novo.
    fn wait_output(&mut self, what: &str, pred: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + TIMEOUT;
        while !pred(&String::from_utf8_lossy(&self.out)) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(PaneEvent::Output(b)) => self.out.extend(b),
                Ok(PaneEvent::Exited { code, signal }) => self.exit = Some((code, signal)),
                Err(_) => panic!("timeout esperando {what}; saída até aqui: {:?}", String::from_utf8_lossy(&self.out)),
            }
        }
    }

    fn wait_exit(&mut self) -> (u32, Option<String>) {
        let deadline = Instant::now() + TIMEOUT;
        while self.exit.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(PaneEvent::Output(b)) => self.out.extend(b),
                Ok(PaneEvent::Exited { code, signal }) => self.exit = Some((code, signal)),
                Err(_) => panic!("timeout esperando o processo sair; saída: {:?}", String::from_utf8_lossy(&self.out)),
            }
        }
        self.exit.clone().unwrap()
    }
}

fn sh(mgr: &PaneManager, script: &str) -> (PaneId, Probe) {
    spawn_in(mgr, std::env::temp_dir(), "/bin/sh", &["-c", script])
}

fn spawn_in(mgr: &PaneManager, cwd: PathBuf, program: &str, args: &[&str]) -> (PaneId, Probe) {
    let (tx, rx) = channel();
    let spec = SpawnSpec {
        program: program.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        cwd,
        env: vec![],
        rows: 24,
        cols: 80,
    };
    let id = mgr
        .spawn(spec, Arc::new(move |ev| {
            let _ = tx.send(ev);
        }))
        .expect("spawn");
    (id, Probe { rx, out: vec![], exit: None })
}

#[test]
fn saida_do_processo_chega_e_codigo_de_saida_e_reportado() {
    let mgr = PaneManager::new();
    let (_, mut p) = sh(&mgr, "echo colmeia-ok; exit 7");
    p.wait_output("eco", |s| s.contains("colmeia-ok"));
    assert_eq!(p.wait_exit().0, 7);
}

#[test]
fn shell_interativo_recebe_o_que_e_digitado() {
    let mgr = PaneManager::new();
    let (id, mut p) = spawn_in(&mgr, std::env::temp_dir(), "/bin/sh", &[]);
    mgr.write(id, b"echo resultado=$((6*7))\n").unwrap();
    p.wait_output("conta", |s| s.contains("resultado=42"));
    mgr.write(id, b"exit 3\n").unwrap();
    assert_eq!(p.wait_exit().0, 3);
}

#[test]
fn resize_chega_ao_processo() {
    let mgr = PaneManager::new();
    let (id, mut p) = spawn_in(&mgr, std::env::temp_dir(), "/bin/sh", &[]);
    mgr.resize(id, 40, 132).unwrap();
    mgr.write(id, b"stty size\n").unwrap();
    p.wait_output("stty size", |s| s.contains("40 132"));
}

#[test]
fn close_encerra_processo_que_nao_sairia_sozinho() {
    let mgr = PaneManager::new();
    let (id, mut p) = sh(&mgr, "sleep 1000");
    mgr.close(id).unwrap();
    p.wait_exit();
    assert!(mgr.ids().is_empty());
}

#[test]
fn close_encerra_processo_parado_por_sigstop() {
    let mgr = PaneManager::new();
    let (id, mut p) = sh(&mgr, "echo parando; kill -STOP $$; echo nunca");
    p.wait_output("parando", |s| s.contains("parando"));
    mgr.close(id).unwrap();
    p.wait_exit();
}

#[test]
fn painel_travado_ou_ocupado_nao_afeta_os_outros() {
    let mgr = PaneManager::new();
    let (_busy, _p1) = sh(&mgr, "while :; do :; done");
    let (_stopped, mut p2) = sh(&mgr, "echo parado; kill -STOP $$");
    p2.wait_output("parado", |s| s.contains("parado"));

    let t0 = Instant::now();
    let (id, mut ok) = spawn_in(&mgr, std::env::temp_dir(), "/bin/sh", &[]);
    mgr.write(id, b"echo vivo\n").unwrap();
    ok.wait_output("painel saudável", |s| s.contains("vivo"));
    assert!(t0.elapsed() < Duration::from_secs(2), "painel saudável demorou {:?}", t0.elapsed());
    assert_eq!(mgr.ids().len(), 3);
}

#[test]
fn cada_painel_recebe_o_proprio_colmeia_pane_id() {
    let mgr = PaneManager::new();
    let (a, mut pa) = sh(&mgr, "echo id=$COLMEIA_PANE_ID");
    let (b, mut pb) = sh(&mgr, "echo id=$COLMEIA_PANE_ID");
    assert_ne!(a, b);
    pa.wait_output("id a", |s| s.contains(&format!("id={a}")));
    pb.wait_output("id b", |s| s.contains(&format!("id={b}")));
}

#[test]
fn cwd_com_espaco_e_acento() {
    let dir = std::env::temp_dir().join(format!("colmeia pasta com espaço ç {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mgr = PaneManager::new();
    let (_, mut p) = spawn_in(&mgr, dir.clone(), "/bin/sh", &["-c", "pwd"]);
    let want = dir.display().to_string();
    p.wait_output("pwd", |s| s.contains(&want));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cwd_inexistente_falha_com_mensagem_clara() {
    let mgr = PaneManager::new();
    let spec = SpawnSpec {
        program: "/bin/sh".into(),
        args: vec![],
        cwd: "/nao/existe/colmeia".into(),
        env: vec![],
        rows: 24,
        cols: 80,
    };
    let err = mgr.spawn(spec, Arc::new(|_| {})).err().expect("deveria falhar");
    assert!(matches!(err, Error::InvalidCwd(_)));
    assert!(err.to_string().contains("/nao/existe/colmeia"), "{err}");
}

#[test]
fn operacao_em_painel_inexistente_diz_qual_painel() {
    let mgr = PaneManager::new();
    let err = mgr.write(PaneId(999), b"x").unwrap_err();
    assert!(matches!(err, Error::PaneNotFound(PaneId(999))));
    assert!(err.to_string().contains("999"), "{err}");
}

#[test]
fn historico_permite_redesenhar_o_painel() {
    let mgr = PaneManager::new();
    let (id, mut p) = sh(&mgr, "echo linha-um; echo linha-dois; sleep 1000");
    p.wait_output("duas linhas", |s| s.contains("linha-dois"));
    let hist = String::from_utf8(mgr.scrollback(id).unwrap()).unwrap();
    assert!(hist.contains("linha-um") && hist.contains("linha-dois"), "{hist:?}");
    mgr.close(id).unwrap();
}

#[test]
fn derrubar_o_manager_nao_deixa_processo_orfao() {
    let (_, mut p) = {
        let mgr = PaneManager::new();
        sh(&mgr, "sleep 1000")
    };
    p.wait_exit();
}

#[test]
fn close_encerra_processo_que_ignora_sighup() {
    let mgr = PaneManager::new();
    let (id, mut p) = sh(&mgr, "trap '' HUP; echo pronto; while :; do :; done");
    p.wait_output("pronto", |s| s.contains("pronto"));
    let t0 = Instant::now();
    mgr.close(id).unwrap();
    let (_, signal) = p.wait_exit();
    assert_eq!(signal.as_deref(), Some("Killed"), "deveria ter levado SIGKILL");
    assert!(t0.elapsed() >= Duration::from_millis(900), "SIGKILL antes do prazo de graça: {:?}", t0.elapsed());
}
