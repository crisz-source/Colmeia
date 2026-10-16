use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};

use crate::process::{ProcessHandle, GRACE};
use crate::status::{self, HookEvent, Status, TrustDetector};
use crate::{Error, Result, Scrollback};

/// Histórico guardado por painel. 2 MiB cobre milhares de linhas de uma
/// sessão do Claude e, com 16 painéis, fica em 32 MiB no pior caso.
const SCROLLBACK_BYTES: usize = 2 * 1024 * 1024;
const READ_CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PaneId(pub u64);

impl From<u64> for PaneId {
    fn from(id: u64) -> Self {
        PaneId(id)
    }
}

impl fmt::Display for PaneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    /// Variáveis herdadas que o processo não deve receber.
    pub env_remove: Vec<String>,
    pub rows: u16,
    pub cols: u16,
    /// Histórico que o painel já nasce tendo (tela de uma sessão anterior).
    /// Entra no histórico antes de qualquer saída do processo novo.
    pub history: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneEvent {
    Output(Vec<u8>),
    /// O processo terminou. Sempre é o último evento de um painel.
    Exited { code: u32, signal: Option<String> },
}

pub type Sink = Arc<dyn Fn(PaneEvent) + Send + Sync>;
/// Avisado a cada mudança de status de qualquer painel.
///
/// Roda sob a trava do painel, para os avisos de um painel saírem na mesma
/// ordem das mudanças. Por isso não pode chamar o `PaneManager` de volta
/// (travaria); deve só repassar o aviso (ex.: emitir um evento).
pub type StatusListener = Arc<dyn Fn(PaneId, &Status) + Send + Sync>;

/// Tudo que precisa mudar junto. Histórico e destino da saída ficam sob a
/// mesma trava: assim `attach` troca o destino sem perder nem duplicar
/// nenhum byte entre o histórico devolvido e a saída ao vivo.
struct PaneState {
    /// Windows: o ConPTY ainda não fez a pergunta inicial da posição do
    /// cursor (ver `take_conpty_handshake`).
    handshake_pending: bool,
    scrollback: Scrollback,
    sink: Sink,
    status: Status,
    trust: TrustDetector,
    last_result: Option<String>,
}

/// Lado mestre do PTY. `None` depois de fechado: no Windows, fechar o
/// pseudoconsole é o que faz a leitura da saída terminar (ver `spawn`).
type Master = Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>;

struct Pane {
    // MasterPty e o writer são Send mas não Sync; o Mutex permite usá-los
    // a partir de qualquer thread de comando.
    master: Master,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    process: Arc<ProcessHandle>,
    state: Arc<Mutex<PaneState>>,
}

impl Drop for Pane {
    fn drop(&mut self) {
        // Fechar o PTY primeiro: no Linux dá hangup (SIGHUP) no terminal; no
        // Windows manda CTRL_CLOSE ao processo. É a saída educada. Tudo numa
        // thread própria: no Windows fechar o pseudoconsole pode bloquear, e a
        // espera até a saída forçada leva até GRACE; quem fechou (a interface)
        // não pode travar.
        let master = self.master.lock().ok().and_then(|mut m| m.take());
        let process = Arc::clone(&self.process);
        let _ = thread::Builder::new().name("colmeia-terminate".into()).spawn(move || {
            drop(master);
            process.terminate(GRACE);
        });
    }
}

/// Dono de todos os painéis. Cada painel tem a sua própria thread de
/// leitura, então um processo travado ou ocupado não atrasa os outros.
#[derive(Default)]
pub struct PaneManager {
    panes: Mutex<HashMap<PaneId, Arc<Pane>>>,
    next_id: AtomicU64,
    listener: Option<StatusListener>,
}

impl PaneManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_status_listener(listener: StatusListener) -> Self {
        Self { listener: Some(listener), ..Self::default() }
    }

    pub fn spawn(&self, spec: SpawnSpec, sink: Sink) -> Result<PaneId> {
        if !spec.cwd.is_dir() {
            return Err(Error::InvalidCwd(spec.cwd.display().to_string()));
        }
        let id = PaneId(self.next_id.fetch_add(1, Ordering::Relaxed) + 1);
        let spawn_err = |reason: String| Error::Spawn {
            program: spec.program.display().to_string(),
            cwd: spec.cwd.display().to_string(),
            reason,
        };

        let pair = native_pty_system()
            .openpty(size(spec.rows, spec.cols))
            .map_err(|e| spawn_err(e.to_string()))?;

        let mut cmd = CommandBuilder::new(&spec.program);
        cmd.args(&spec.args);
        cmd.cwd(&spec.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("COLMEIA_PANE_ID", id.to_string());
        for k in &spec.env_remove {
            cmd.env_remove(k);
        }
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }

        let mut child = pair.slave.spawn_command(cmd).map_err(|e| spawn_err(e.to_string()))?;
        // Sem soltar o lado escravo, o leitor nunca recebe EOF quando o
        // processo termina.
        drop(pair.slave);

        let reader = pair.master.try_clone_reader().map_err(|e| spawn_err(e.to_string()))?;
        let writer = pair.master.take_writer().map_err(|e| spawn_err(e.to_string()))?;
        let pid = child.process_id().ok_or_else(|| spawn_err("processo sem PID".into()))?;
        let process = Arc::new(ProcessHandle::open(pid).map_err(|e| spawn_err(format!("pidfd_open({pid}): {e}")))?);
        let mut scrollback = Scrollback::new(SCROLLBACK_BYTES);
        scrollback.push(&spec.history);
        let state = Arc::new(Mutex::new(PaneState {
            handshake_pending: cfg!(windows),
            scrollback,
            sink,
            status: Status::Starting,
            trust: TrustDetector::default(),
            last_result: None,
        }));

        let writer = Arc::new(Mutex::new(writer));
        let master: Master = Arc::new(Mutex::new(Some(pair.master)));
        let pane = Arc::new(Pane {
            master: Arc::clone(&master),
            writer: Arc::clone(&writer),
            process,
            state: Arc::clone(&state),
        });

        // Espera o processo numa thread própria. No Linux a leitura da saída
        // termina sozinha quando ele sai; no ConPTY não: o canal de saída fica
        // aberto enquanto o pseudoconsole existir. Por isso, no Windows, quem
        // espera fecha o pseudoconsole ao fim do processo; a leitura recebe o
        // resto da saída e termina, e `Exited` continua sendo o último evento.
        let (exit_tx, exit_rx) = mpsc::channel();
        thread::Builder::new()
            .name(format!("colmeia-wait-{id}"))
            .spawn(move || {
                let info = match child.wait() {
                    Ok(st) => (st.exit_code(), st.signal().map(str::to_owned)),
                    Err(_) => (u32::MAX, None),
                };
                if cfg!(windows) {
                    master.lock().expect("master envenenado").take();
                }
                let _ = exit_tx.send(info);
            })
            .map_err(|e| spawn_err(e.to_string()))?;

        let listener = self.listener.clone();
        thread::Builder::new()
            .name(format!("colmeia-pane-{id}"))
            .spawn(move || {
                pump_output(id, reader, &state, &writer, listener.as_ref());
                let (code, signal) = exit_rx.recv().unwrap_or((u32::MAX, None));
                let exited = Status::Exited { code, signal: signal.clone() };
                let mut st = state.lock().expect("estado envenenado");
                st.status = exited.clone();
                (st.sink)(PaneEvent::Exited { code, signal });
                notify(listener.as_ref(), id, &exited);
            })
            .map_err(|e| spawn_err(e.to_string()))?;

        self.panes.lock().expect("mapa de painéis envenenado").insert(id, pane);
        Ok(id)
    }

    pub fn write(&self, id: PaneId, data: &[u8]) -> Result<()> {
        let pane = self.get(id)?;
        {
            let mut w = pane.writer.lock().expect("writer envenenado");
            w.write_all(data)
                .and_then(|_| w.flush())
                .map_err(|e| Error::Pty { pane: id, reason: format!("escrita falhou: {e}") })?;
        }
        self.update_status(id, &pane, |s| status::on_user_input(s, data));
        Ok(())
    }

    /// Troca o destino da saída do painel e devolve o histórico até aqui.
    /// Tudo que sair depois vai para `sink`; nada se perde nem se repete.
    /// Se o processo já saiu, `sink` recebe `Exited` logo em seguida.
    pub fn attach(&self, id: PaneId, sink: Sink) -> Result<Vec<u8>> {
        let pane = self.get(id)?;
        let mut st = pane.state.lock().expect("estado envenenado");
        let snapshot = st.scrollback.snapshot();
        st.sink = Arc::clone(&sink);
        if let Status::Exited { code, signal } = &st.status {
            sink(PaneEvent::Exited { code: *code, signal: signal.clone() });
        }
        Ok(snapshot)
    }

    /// Aplica um evento de hook do Claude Code ao status do painel.
    pub fn apply_hook(&self, id: PaneId, ev: &HookEvent) -> Result<Status> {
        let pane = self.get(id)?;
        if let HookEvent::Stop { last_message: Some(m) } = ev {
            pane.state.lock().expect("estado envenenado").last_result = Some(m.clone());
        }
        Ok(self.update_status(id, &pane, |s| status::on_hook(s, ev)))
    }

    pub fn status(&self, id: PaneId) -> Result<Status> {
        Ok(self.get(id)?.state.lock().expect("estado envenenado").status.clone())
    }

    /// Texto da última resposta do agente (do hook Stop), se houver.
    pub fn last_result(&self, id: PaneId) -> Result<Option<String>> {
        Ok(self.get(id)?.state.lock().expect("estado envenenado").last_result.clone())
    }

    fn update_status(&self, id: PaneId, pane: &Pane, f: impl FnOnce(&Status) -> Status) -> Status {
        let mut st = pane.state.lock().expect("estado envenenado");
        let next = f(&st.status);
        if next != st.status {
            st.status = next.clone();
            // Ainda sob a trava: avisos do mesmo painel não se invertem.
            notify(self.listener.as_ref(), id, &next);
        }
        next
    }

    pub fn resize(&self, id: PaneId, rows: u16, cols: u16) -> Result<()> {
        let pane = self.get(id)?;
        let master = pane.master.lock().expect("master envenenado");
        master
            .as_ref()
            .ok_or_else(|| Error::Pty { pane: id, reason: "terminal já fechado".into() })?
            .resize(size(rows, cols))
            .map_err(|e| Error::Pty { pane: id, reason: format!("resize {rows}x{cols} falhou: {e}") })
    }

    /// Encerra o processo e esquece o painel.
    pub fn close(&self, id: PaneId) -> Result<()> {
        // Encerrar acontece no Drop do Pane, quando a última referência cai.
        self.panes
            .lock()
            .expect("mapa de painéis envenenado")
            .remove(&id)
            .map(drop)
            .ok_or(Error::PaneNotFound(id))
    }

    pub fn scrollback(&self, id: PaneId) -> Result<Vec<u8>> {
        Ok(self.get(id)?.state.lock().expect("estado envenenado").scrollback.snapshot())
    }

    pub fn ids(&self) -> Vec<PaneId> {
        let mut v: Vec<_> = self.panes.lock().expect("mapa de painéis envenenado").keys().copied().collect();
        v.sort();
        v
    }

    fn get(&self, id: PaneId) -> Result<Arc<Pane>> {
        self.panes
            .lock()
            .expect("mapa de painéis envenenado")
            .get(&id)
            .cloned()
            .ok_or(Error::PaneNotFound(id))
    }
}

fn pump_output(
    id: PaneId,
    mut reader: Box<dyn Read + Send>,
    state: &Mutex<PaneState>,
    writer: &Mutex<Box<dyn Write + Send>>,
    listener: Option<&StatusListener>,
) {
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        match reader.read(&mut buf) {
            // No Linux, ler o master depois que o processo saiu dá EIO em vez
            // de Ok(0); os dois significam fim da saída.
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let pending = std::mem::take(&mut state.lock().expect("estado envenenado").handshake_pending);
                let owned;
                let mut chunk = &buf[..n];
                if pending {
                    if let Some(rest) = take_conpty_handshake(chunk) {
                        let mut w = writer.lock().expect("writer envenenado");
                        let _ = w.write_all(CONPTY_HANDSHAKE_REPLY).and_then(|_| w.flush());
                        owned = rest;
                        chunk = &owned;
                    }
                }
                if chunk.is_empty() {
                    continue;
                }
                let mut st = state.lock().expect("estado envenenado");
                st.scrollback.push(chunk);
                (st.sink)(PaneEvent::Output(chunk.to_vec()));
                if st.trust.feed(chunk) {
                    let next = status::on_trust_prompt(&st.status);
                    if next != st.status {
                        st.status = next.clone();
                        notify(listener, id, &next);
                    }
                }
            }
        }
    }
}

/// Pergunta da posição do cursor (DSR) e a resposta "linha 1, coluna 1".
const CONPTY_DSR: &[u8] = b"\x1b[6n";
const CONPTY_HANDSHAKE_REPLY: &[u8] = b"\x1b[1;1R";

/// O portable-pty cria o ConPTY com PSEUDOCONSOLE_INHERIT_CURSOR: ao abrir,
/// o Windows pergunta a posição do cursor e **segura toda a saída do
/// programa até receber resposta**. Sem tela ligada (agente aberto pelo
/// MCP, testes) o processo ficaria parado; e uma tela que redesenhasse essa
/// pergunta do histórico responderia de novo, mandando lixo ao programa.
/// Por isso o painel responde a primeira pergunta ele mesmo e a tira da
/// saída. Devolve o bloco sem a pergunta, se ela estava nele.
fn take_conpty_handshake(chunk: &[u8]) -> Option<Vec<u8>> {
    let at = chunk.windows(CONPTY_DSR.len()).position(|w| w == CONPTY_DSR)?;
    Some([&chunk[..at], &chunk[at + CONPTY_DSR.len()..]].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tira_a_pergunta_inicial_do_conpty() {
        assert_eq!(take_conpty_handshake(b"\x1b[6n").unwrap(), b"");
        assert_eq!(take_conpty_handshake(b"\x1b[?25l\x1b[6nC:\\>").unwrap(), b"\x1b[?25lC:\\>");
        assert!(take_conpty_handshake(b"saida comum").is_none());
    }
}

fn notify(listener: Option<&StatusListener>, id: PaneId, status: &Status) {
    if let Some(l) = listener {
        l(id, status);
    }
}

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize { rows: rows.max(1), cols: cols.max(1), pixel_width: 0, pixel_height: 0 }
}

