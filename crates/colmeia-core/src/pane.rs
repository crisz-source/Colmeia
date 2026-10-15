use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};

use crate::process::{ProcessHandle, GRACE};
use crate::{Error, Result, Scrollback};

/// Histórico guardado por painel. 2 MiB cobre milhares de linhas de uma
/// sessão do Claude e, com 16 painéis, fica em 32 MiB no pior caso.
const SCROLLBACK_BYTES: usize = 2 * 1024 * 1024;
const READ_CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PaneId(pub u64);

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
    pub rows: u16,
    pub cols: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneEvent {
    Output(Vec<u8>),
    /// O processo terminou. Sempre é o último evento de um painel.
    Exited { code: u32, signal: Option<String> },
}

pub type Sink = Arc<dyn Fn(PaneEvent) + Send + Sync>;

struct Pane {
    // MasterPty e o writer são Send mas não Sync; o Mutex permite usá-los
    // a partir de qualquer thread de comando.
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    process: Arc<ProcessHandle>,
    scrollback: Arc<Mutex<Scrollback>>,
}

impl Drop for Pane {
    fn drop(&mut self) {
        // Fechar um painel não pode deixar processo órfão para trás. A
        // espera do SIGHUP até o SIGKILL roda fora de quem fechou, para não
        // travar a interface por até GRACE.
        let process = Arc::clone(&self.process);
        let _ = thread::Builder::new()
            .name("colmeia-terminate".into())
            .spawn(move || process.terminate(GRACE));
    }
}

/// Dono de todos os painéis. Cada painel tem a sua própria thread de
/// leitura, então um processo travado ou ocupado não atrasa os outros.
#[derive(Default)]
pub struct PaneManager {
    panes: Mutex<HashMap<PaneId, Arc<Pane>>>,
    next_id: AtomicU64,
}

impl PaneManager {
    pub fn new() -> Self {
        Self::default()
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
        let scrollback = Arc::new(Mutex::new(Scrollback::new(SCROLLBACK_BYTES)));

        let pane = Arc::new(Pane {
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            process,
            scrollback: Arc::clone(&scrollback),
        });

        thread::Builder::new()
            .name(format!("colmeia-pane-{id}"))
            .spawn(move || {
                pump_output(reader, &scrollback, &sink);
                let (code, signal) = match child.wait() {
                    Ok(st) => (st.exit_code(), st.signal().map(str::to_owned)),
                    Err(_) => (u32::MAX, None),
                };
                sink(PaneEvent::Exited { code, signal });
            })
            .map_err(|e| spawn_err(e.to_string()))?;

        self.panes.lock().expect("mapa de painéis envenenado").insert(id, pane);
        Ok(id)
    }

    pub fn write(&self, id: PaneId, data: &[u8]) -> Result<()> {
        let pane = self.get(id)?;
        let mut w = pane.writer.lock().expect("writer envenenado");
        w.write_all(data)
            .and_then(|_| w.flush())
            .map_err(|e| Error::Pty { pane: id, reason: format!("escrita falhou: {e}") })
    }

    pub fn resize(&self, id: PaneId, rows: u16, cols: u16) -> Result<()> {
        let pane = self.get(id)?;
        let master = pane.master.lock().expect("master envenenado");
        master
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
        Ok(self.get(id)?.scrollback.lock().expect("scrollback envenenado").snapshot())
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

fn pump_output(mut reader: Box<dyn Read + Send>, scrollback: &Mutex<Scrollback>, sink: &Sink) {
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        match reader.read(&mut buf) {
            // No Linux, ler o master depois que o processo saiu dá EIO em vez
            // de Ok(0); os dois significam fim da saída.
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let chunk = &buf[..n];
                scrollback.lock().expect("scrollback envenenado").push(chunk);
                sink(PaneEvent::Output(chunk.to_vec()));
            }
        }
    }
}

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize { rows: rows.max(1), cols: cols.max(1), pixel_width: 0, pixel_height: 0 }
}

