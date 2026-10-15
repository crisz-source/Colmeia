use std::io;
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

/// Handle do processo filho, aberto logo após o spawn. Um handle aberto
/// impede que o PID seja reaproveitado por outro processo.
pub struct ProcessHandle {
    handle: HANDLE,
}

// SAFETY: um HANDLE de processo pode ser usado de qualquer thread.
unsafe impl Send for ProcessHandle {}
unsafe impl Sync for ProcessHandle {}

impl ProcessHandle {
    pub fn open(pid: u32) -> io::Result<Self> {
        // SAFETY: chamada simples; o retorno nulo é tratado.
        let handle = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { handle })
    }

    /// Fechar o pseudoconsole (o painel solta o ConPTY ao ser derrubado)
    /// manda CTRL_CLOSE ao processo; ele tem `grace` para sair sozinho, e
    /// depois é encerrado com TerminateProcess.
    pub fn terminate(&self, grace: Duration) {
        let ms = grace.as_millis().min(u32::MAX as u128) as u32;
        // SAFETY: handle válido enquanto self existe.
        unsafe {
            if WaitForSingleObject(self.handle, ms) != WAIT_OBJECT_0 {
                TerminateProcess(self.handle, 1);
            }
        }
    }
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: handle aberto por nós e fechado só aqui.
        unsafe { CloseHandle(self.handle) };
    }
}
