//! kubectl: achar o programa, rodar com tempo e tamanho limitados, listar
//! contextos e gerar o KUBECONFIG de um contexto só.
//!
//! Sempre `Command` com argumentos separados, nunca shell: um nome de
//! contexto vindo do MCP não vira comando.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use colmeia_core::resolve_program;

/// Tempo máximo de uma chamada ao kubectl.
pub const TIMEOUT: Duration = Duration::from_secs(45);
/// Maior saída aceita (um `get pods -A -o json` de um cluster grande tem
/// dezenas de MB).
pub const MAX_OUTPUT: u64 = 128 * 1024 * 1024;

pub fn kubectl() -> Result<PathBuf, String> {
    let path = std::env::var("PATH").ok();
    resolve_program("kubectl", path.as_deref(), crate::app::home().as_deref())
        .map_err(|_| "kubectl não encontrado no PATH; instale o kubectl para usar contextos de cluster".to_string())
}

/// Roda `program args` e devolve o stdout. Erro traz o stderr do programa
/// (ex.: "Forbidden", "connection refused"). Serve ao kubectl e ao `az`.
pub fn run(program: &Path, args: &[&str], timeout: Duration) -> Result<Vec<u8>, String> {
    run_env(program, args, &[], timeout)
}

/// `run` com variáveis de ambiente a mais (ex.: o `AZURE_CONFIG_DIR` do
/// login só leitura do Colmeia).
pub fn run_env(program: &Path, args: &[&str], env: &[(String, String)], timeout: Duration) -> Result<Vec<u8>, String> {
    let tool = program.file_stem().and_then(|s| s.to_str()).unwrap_or("programa");
    let mut child = crate::app::no_console(&mut Command::new(program))
        .args(args)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("não foi possível executar {}: {e}", program.display()))?;
    let mut stdout = child.stdout.take().expect("stdout");
    let mut stderr = child.stderr.take().expect("stderr");
    // Lidos em threads: um pipe cheio travaria o processo antes de sair.
    let out = thread::spawn(move || {
        let mut buf = Vec::new();
        let r = (&mut stdout).take(MAX_OUTPUT + 1).read_to_end(&mut buf);
        r.map(|_| buf)
    });
    let err = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stderr).take(64 * 1024).read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{tool} {} passou de {} s e foi interrompido", args.join(" "), timeout.as_secs()));
            }
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let stdout = out.join().map_err(|_| "leitura da saída falhou")?.map_err(|e| e.to_string())?;
    let stderr = String::from_utf8_lossy(&err.join().unwrap_or_default()).trim().to_string();
    if stdout.len() as u64 > MAX_OUTPUT {
        return Err(format!("{tool} {}: saída maior que {} MB", args.join(" "), MAX_OUTPUT / 1024 / 1024));
    }
    if !status.success() {
        let first = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("sem mensagem");
        return Err(format!("{tool} {}: {first}", args.join(" ")));
    }
    Ok(stdout)
}

/// Contextos do kubeconfig do usuário.
pub fn contexts(program: &Path) -> Result<Vec<String>, String> {
    let out = run(program, &["config", "get-contexts", "-o", "name"], Duration::from_secs(10))?;
    Ok(String::from_utf8_lossy(&out).lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
}

/// Confere que o contexto existe. Nome fora da lista não chega ao kubectl.
pub fn require_context(program: &Path, context: &str) -> Result<(), String> {
    let all = contexts(program)?;
    if all.iter().any(|c| c == context) {
        Ok(())
    } else {
        Err(format!("contexto '{context}' não existe no kubeconfig; disponíveis: {}", all.join(", ")))
    }
}

static NEXT: AtomicU64 = AtomicU64::new(1);

/// KUBECONFIG de um contexto só (`config view --minify --flatten`), num
/// arquivo privado. O painel recebe esse arquivo em KUBECONFIG: um
/// `use-context` ou o padrão do kubectl não alcançam outro cluster.
///
/// `--flatten` embute certificados e tokens desse contexto; o arquivo fica
/// na pasta de execução do Colmeia (privada) e é apagado quando o painel
/// fecha.
pub fn pinned_kubeconfig(context: &str) -> Result<PathBuf, String> {
    let program = kubectl()?;
    require_context(&program, context)?;
    let out = run(&program, &["config", "view", "--minify", "--flatten", "--context", context], Duration::from_secs(10))?;
    let dir = crate::paths::runtime_dir().map_err(|e| e.to_string())?.join("kube");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("painel-{}-{}.yaml", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
    crate::write_private(&file, &out).map_err(|e| format!("não foi possível gravar o KUBECONFIG do painel: {e}"))?;
    Ok(file)
}

/// KUBECONFIG sem nenhum cluster, para o painel do Azure: um kubectl que
/// escape da guarda não acha o `~/.kube/config` do usuário. Mesmo nome e
/// limpeza dos KUBECONFIGs de painel.
pub fn empty_kubeconfig() -> Result<PathBuf, String> {
    let dir = crate::paths::runtime_dir().map_err(|e| e.to_string())?.join("kube");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("painel-{}-{}.yaml", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
    let empty = b"apiVersion: v1\nkind: Config\nclusters: []\ncontexts: []\nusers: []\ncurrent-context: \"\"\n";
    crate::write_private(&file, empty).map_err(|e| format!("não foi possível gravar o KUBECONFIG do painel: {e}"))?;
    Ok(file)
}

/// Apaga KUBECONFIGs de painéis: os de execuções anteriores (`Stale`, ao
/// abrir: app que caiu) ou os desta (`Mine`, ao sair: fechar o app encerra
/// os painéis sem passar por `App::close`, e o token ficaria em disco).
pub enum Clean {
    Stale,
    Mine,
}

pub fn clean(which: Clean) {
    let Ok(dir) = crate::paths::runtime_dir().map(|d| d.join("kube")) else { return };
    let mine = format!("painel-{}-", std::process::id());
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let is_mine = e.file_name().to_string_lossy().starts_with(&mine);
        if is_mine == matches!(which, Clean::Mine) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}
