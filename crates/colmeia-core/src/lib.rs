//! Núcleo do Colmeia: cada painel é um processo real rodando num PTY.
//!
//! Este crate não sabe nada de interface. Quem o usa (o app Tauri, ou um
//! futuro servidor web) recebe a saída de cada painel por um `Sink` e
//! decide como entregá-la à tela.

mod pane;
mod process;
mod program;
mod scrollback;
mod shells;
mod status;

pub use pane::{PaneEvent, PaneId, PaneManager, Sink, SpawnSpec, StatusListener};
pub use program::resolve_program;
pub use scrollback::Scrollback;
pub use shells::{installed_shells, parse_shells, Shell};
pub use status::{HookEvent, NeedsYouReason, Status, TrustDetector};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("painel {0} não existe (já foi encerrado?)")]
    PaneNotFound(PaneId),
    #[error("não foi possível iniciar '{program}' em '{cwd}': {reason}")]
    Spawn {
        program: String,
        cwd: String,
        reason: String,
    },
    #[error("diretório de trabalho '{0}' não existe ou não é uma pasta")]
    InvalidCwd(String),
    #[error("programa '{0}' não encontrado no PATH nem nos locais de instalação conhecidos")]
    ProgramNotFound(String),
    #[error("falha de PTY no painel {pane}: {reason}")]
    Pty { pane: PaneId, reason: String },
}

pub type Result<T> = std::result::Result<T, Error>;
