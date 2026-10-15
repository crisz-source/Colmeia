//! Encerramento de processos dos painéis: SIGHUP→SIGKILL via pidfd no
//! Unix; espera→TerminateProcess no Windows.

use std::time::Duration;

/// Tempo que um processo tem para sair sozinho antes de ser derrubado. O
/// Claude usa esse tempo para gravar o estado da sessão.
pub const GRACE: Duration = Duration::from_secs(1);

#[cfg(unix)]
#[path = "process_unix.rs"]
mod imp;

#[cfg(windows)]
#[path = "process_windows.rs"]
mod imp;

pub use imp::ProcessHandle;
