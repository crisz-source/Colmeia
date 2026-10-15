use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::Duration;

/// Tempo que um processo tem para sair sozinho depois do SIGHUP antes de
/// levar SIGKILL. O Claude usa esse tempo para gravar o estado da sessão.
pub const GRACE: Duration = Duration::from_secs(1);

/// Referência estável a um processo filho, via pidfd.
///
/// O killer do portable-pty manda só SIGHUP, que não derruba um processo
/// parado (SIGSTOP) nem um que ignora SIGHUP. E sinalizar pelo PID cru tem
/// o risco de atingir outro processo que reaproveitou o número depois que
/// o nosso morreu; o pidfd elimina isso.
pub struct ProcessHandle {
    pidfd: OwnedFd,
}

impl ProcessHandle {
    pub fn open(pid: u32) -> io::Result<Self> {
        // SAFETY: syscall sem ponteiros; o retorno é checado abaixo.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd acabou de ser criado pelo kernel e é exclusivo nosso.
        Ok(Self { pidfd: unsafe { OwnedFd::from_raw_fd(fd as i32) } })
    }

    fn signal(&self, sig: libc::c_int) -> io::Result<()> {
        // SAFETY: siginfo nulo é permitido pelo pidfd_send_signal(2).
        let r = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                self.pidfd.as_raw_fd(),
                sig,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
        match r {
            0 => Ok(()),
            _ => match io::Error::last_os_error() {
                // Já saiu: é o resultado que queríamos.
                e if e.raw_os_error() == Some(libc::ESRCH) => Ok(()),
                e => Err(e),
            },
        }
    }

    /// O pidfd fica legível quando o processo termina.
    fn wait_exit(&self, timeout: Duration) -> bool {
        let mut pfd = libc::pollfd { fd: self.pidfd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        // SAFETY: um único pollfd válido.
        unsafe { libc::poll(&mut pfd, 1, ms) > 0 }
    }

    /// SIGHUP (+SIGCONT, para um processo parado conseguir tratá-lo),
    /// espera até `grace`, e SIGKILL se ainda estiver vivo. Bloqueia por
    /// até `grace`; quem não pode bloquear chama isto numa thread.
    pub fn terminate(&self, grace: Duration) {
        let _ = self.signal(libc::SIGHUP);
        let _ = self.signal(libc::SIGCONT);
        if !self.wait_exit(grace) {
            let _ = self.signal(libc::SIGKILL);
        }
    }
}
