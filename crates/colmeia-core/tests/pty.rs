//! Testes com processos reais em PTYs reais (Unix: usam /bin/sh e sinais).
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use colmeia_core::{Error, HookEvent, NeedsYouReason, PaneEvent, PaneId, PaneManager, SpawnSpec, Status};
use std::sync::Mutex;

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
        env_remove: vec![],
        rows: 24,
        cols: 80,
        history: vec![],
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
        env_remove: vec![],
        rows: 24,
        cols: 80,
        history: vec![],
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

#[test]
fn attach_no_meio_da_saida_nao_perde_nem_repete_bytes() {
    let mgr = PaneManager::new();
    // Escreve linhas numeradas; o attach acontece no meio. O `read` segura a
    // segunda metade até o teste liberar: sem ele, numa máquina ociosa o shell
    // terminava tudo (FIM incluído) antes do attach, e o FIM ficava só no
    // snapshot (falha intermitente vista no Linux em 2026-10-29).
    let (id, _p) = sh(
        &mgr,
        "i=0; while [ $i -lt 10000 ]; do echo L$i; i=$((i+1)); done; read go; \
         while [ $i -lt 20000 ]; do echo L$i; i=$((i+1)); done; echo FIM; sleep 1000",
    );
    std::thread::sleep(Duration::from_millis(50));
    let live = Arc::new(Mutex::new(Vec::<u8>::new()));
    let l2 = Arc::clone(&live);
    mgr.write(id, b"\n").unwrap();
    let snapshot = mgr
        .attach(id, Arc::new(move |ev| {
            if let PaneEvent::Output(b) = ev {
                l2.lock().unwrap().extend(b);
            }
        }))
        .unwrap();
    let deadline = Instant::now() + TIMEOUT;
    let all = loop {
        let all = [snapshot.clone(), live.lock().unwrap().clone()].concat();
        if String::from_utf8_lossy(&all).contains("FIM") {
            break all;
        }
        assert!(Instant::now() < deadline, "FIM não chegou (snapshot {} bytes, depois do attach {})", snapshot.len(), all.len() - snapshot.len());
        std::thread::sleep(Duration::from_millis(20));
    };
    let text = String::from_utf8_lossy(&all);
    let nums: Vec<u32> = text.lines().filter_map(|l| l.trim().strip_prefix('L')?.parse().ok()).collect();
    assert_eq!(nums.len(), 20000, "linhas perdidas ou repetidas (snapshot tinha {} bytes)", snapshot.len());
    assert!(nums.windows(2).all(|w| w[1] == w[0] + 1), "fora de ordem");
    assert!(!snapshot.is_empty(), "o attach deveria ter acontecido no meio da saída");
    mgr.close(id).unwrap();
}

#[test]
fn attach_depois_do_fim_entrega_historico_e_exited() {
    let mgr = PaneManager::new();
    let (id, mut p) = sh(&mgr, "echo ultima-linha; exit 4");
    p.wait_exit();
    let (tx, rx) = channel();
    let snap = mgr.attach(id, Arc::new(move |ev| { let _ = tx.send(ev); })).unwrap();
    assert!(String::from_utf8_lossy(&snap).contains("ultima-linha"));
    assert_eq!(rx.recv_timeout(TIMEOUT).unwrap(), PaneEvent::Exited { code: 4, signal: None });
}

fn listening_manager() -> (PaneManager, Arc<Mutex<Vec<(PaneId, Status)>>>) {
    let seen = Arc::new(Mutex::new(vec![]));
    let s2 = Arc::clone(&seen);
    let mgr = PaneManager::with_status_listener(Arc::new(move |id, st: &Status| s2.lock().unwrap().push((id, st.clone()))));
    (mgr, seen)
}

#[test]
fn hooks_mudam_status_avisam_ouvinte_e_guardam_resultado() {
    let (mgr, seen) = listening_manager();
    let (id, _p) = sh(&mgr, "sleep 1000");
    assert_eq!(mgr.status(id).unwrap(), Status::Starting);
    mgr.apply_hook(id, &HookEvent::UserPromptSubmit).unwrap();
    mgr.apply_hook(id, &HookEvent::ToolUse).unwrap(); // sem mudança: não avisa de novo
    mgr.apply_hook(id, &HookEvent::Stop { last_message: Some("tudo certo".into()) }).unwrap();
    assert_eq!(mgr.status(id).unwrap(), Status::Done);
    assert_eq!(mgr.last_result(id).unwrap().as_deref(), Some("tudo certo"));
    assert_eq!(*seen.lock().unwrap(), vec![(id, Status::Working), (id, Status::Done)]);
    mgr.close(id).unwrap();
}

#[test]
fn dialogo_de_confianca_na_tela_vira_precisa_de_voce_e_enter_resolve() {
    let (mgr, seen) = listening_manager();
    let (id, mut p) = spawn_in(&mgr, std::env::temp_dir(), "/bin/sh", &[]);
    // Simula a TUI: frase com sequências de controle e partida.
    mgr.write(id, b"printf 'Yes, I \\033[1mtrust\\033[0m th'; printf 'is folder\\n'\n").unwrap();
    p.wait_output("frase", |s| s.contains("is folder"));
    let deadline = Instant::now() + TIMEOUT;
    while !matches!(mgr.status(id).unwrap(), Status::NeedsYou { reason: NeedsYouReason::Trust, .. }) {
        assert!(Instant::now() < deadline, "status: {:?}", mgr.status(id).unwrap());
        std::thread::sleep(Duration::from_millis(20));
    }
    mgr.write(id, b"\r").unwrap();
    assert_eq!(mgr.status(id).unwrap(), Status::Starting);
    let kinds: Vec<_> = seen.lock().unwrap().iter().map(|(_, s)| s.clone()).collect();
    assert!(matches!(kinds[0], Status::NeedsYou { .. }) && kinds[1] == Status::Starting, "{kinds:?}");
    mgr.close(id).unwrap();
}

#[test]
fn saida_do_processo_vira_status_exited() {
    let (mgr, seen) = listening_manager();
    let (id, mut p) = sh(&mgr, "exit 9");
    p.wait_exit();
    let deadline = Instant::now() + TIMEOUT;
    while !matches!(mgr.status(id).unwrap(), Status::Exited { code: 9, .. }) {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(seen.lock().unwrap().iter().any(|(i, s)| *i == id && matches!(s, Status::Exited { code: 9, .. })));
}

#[test]
fn processo_do_painel_nao_herda_sinais_ignorados_do_app() {
    // O runtime do Rust (e o GTK) ignoram SIGPIPE; ignorado sobrevive ao
    // exec. Num shell com SIGPIPE ignorado, `yes | head -1` imprime
    // "Broken pipe" em vez de terminar em silêncio.
    // Reproduz o processo do app (GTK/WebKit ignoram SIGINT e SIGQUIT).
    // SAFETY: só troca a disposição de sinais deste processo de teste.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        libc::signal(libc::SIGQUIT, libc::SIG_IGN);
    }
    let mgr = PaneManager::new();
    let (_, mut p) = sh(&mgr, "grep SigIgn /proc/self/status; yes | head -1 >/dev/null; echo fim");
    p.wait_output("fim", |s| s.contains("fim"));
    let out = String::from_utf8_lossy(&p.out).to_string();
    let mask = out.split_whitespace().skip_while(|w| *w != "SigIgn:").nth(1).unwrap_or("?").to_string();
    let bits = u64::from_str_radix(&mask, 16).unwrap_or(u64::MAX);
    for (sig, name) in [(libc::SIGPIPE, "SIGPIPE"), (libc::SIGINT, "SIGINT"), (libc::SIGQUIT, "SIGQUIT")] {
        assert_eq!(bits & (1 << (sig - 1)), 0, "{name} ignorado no filho (SigIgn {mask})");
    }
    assert!(!out.contains("Broken pipe"), "{out}");
}

#[test]
fn painel_nasce_com_historico_antes_da_saida_nova() {
    let mgr = PaneManager::new();
    let (tx, rx) = channel();
    let spec = SpawnSpec {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), "echo saida-nova; sleep 1000".into()],
        cwd: std::env::temp_dir(),
        env: vec![],
        env_remove: vec![],
        rows: 24,
        cols: 80,
        history: b"tela-da-sessao-anterior\r\n".to_vec(),
    };
    let id = mgr.spawn(spec, Arc::new(move |ev| { let _ = tx.send(ev); })).unwrap();
    let mut p = Probe { rx, out: vec![], exit: None };
    p.wait_output("saída nova", |s| s.contains("saida-nova"));
    let hist = String::from_utf8(mgr.scrollback(id).unwrap()).unwrap();
    let (a, b) = (hist.find("tela-da-sessao-anterior").unwrap(), hist.find("saida-nova").unwrap());
    assert!(a < b, "histórico antigo deve vir antes: {hist:?}");
    mgr.close(id).unwrap();
}

#[test]
fn variaveis_removidas_nao_chegam_ao_processo() {
    // SAFETY: variável exclusiva deste teste.
    unsafe { std::env::set_var("COLMEIA_TESTE_HERDADA", "vazou") };
    let mgr = PaneManager::new();
    let (tx, rx) = channel();
    let spec = SpawnSpec {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), "echo herdada=[$COLMEIA_TESTE_HERDADA] home=[${HOME:+ok}]".into()],
        cwd: std::env::temp_dir(),
        env: vec![],
        env_remove: vec!["COLMEIA_TESTE_HERDADA".into()],
        rows: 24,
        cols: 80,
        history: vec![],
    };
    mgr.spawn(spec, Arc::new(move |ev| { let _ = tx.send(ev); })).unwrap();
    let mut p = Probe { rx, out: vec![], exit: None };
    p.wait_output("saída", |s| s.contains("home=["));
    let out = String::from_utf8_lossy(&p.out);
    assert!(out.contains("herdada=[]") && out.contains("home=[ok]"), "{out}");
}
