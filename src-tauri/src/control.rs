//! Canal de controle: por onde `colmeia hook` e `colmeia mcp` falam com o
//! app aberto. Uma requisição JSON por linha, uma resposta JSON por linha.
//!
//! Transporte: socket Unix numa pasta 0700 (Linux) ou named pipe
//! `\\.\pipe\colmeia-<usuário>` (Windows; por padrão só o dono escreve).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

/// Maior requisição aceita. A maior é um hook Stop com a resposta final do
/// agente (já cortada pelo cliente em 256 KiB).
const MAX_REQUEST: u64 = 1024 * 1024;

pub type Handler = Arc<dyn Fn(Value) -> Result<Value, String> + Send + Sync>;

pub use imp::{bind, endpoint, Listener};

/// Atende cada conexão numa thread: um wait_for_agents de 50 s não pode
/// segurar os hooks dos outros painéis.
pub fn serve(listener: Listener, handler: Handler) {
    thread::Builder::new()
        .name("colmeia-control".into())
        .spawn(move || {
            for conn in imp::incoming(&listener) {
                let handler = Arc::clone(&handler);
                let _ = thread::Builder::new().name("colmeia-control-conn".into()).spawn(move || {
                    let _ = handle(conn, &handler);
                });
            }
        })
        .expect("thread do canal de controle");
}

fn handle(mut conn: imp::Conn, handler: &Handler) -> io::Result<()> {
    imp::set_timeouts(&conn, Duration::from_secs(10))?;
    let line = read_line(&mut conn)?;
    let reply = match serde_json::from_str::<Value>(&line) {
        Ok(req) => match handler(req) {
            Ok(result) => json!({ "ok": true, "result": result }),
            Err(error) => json!({ "ok": false, "error": error }),
        },
        Err(e) => json!({ "ok": false, "error": format!("requisição inválida: {e}") }),
    };
    let mut out = serde_json::to_vec(&reply)?;
    out.push(b'\n');
    conn.write_all(&out)?;
    conn.flush()
}

fn read_line(conn: &mut imp::Conn) -> io::Result<String> {
    let mut line = String::new();
    BufReader::new(Read::by_ref(conn).take(MAX_REQUEST)).read_line(&mut line)?;
    Ok(line)
}

/// Faz uma requisição ao app. `timeout` cobre a espera pela resposta.
#[cfg(unix)]
pub fn request(endpoint: &str, req: &Value, timeout: Duration) -> Result<Value, String> {
    request_blocking(endpoint, req, timeout)
}

/// Windows: named pipes não aceitam tempo limite de leitura
/// (`set_recv_timeout` dá "named pipes do not support I/O timeouts"), então
/// a requisição roda numa thread e a espera é limitada aqui.
#[cfg(windows)]
pub fn request(endpoint: &str, req: &Value, timeout: Duration) -> Result<Value, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let (endpoint, req) = (endpoint.to_string(), req.clone());
    thread::spawn(move || {
        let _ = tx.send(request_blocking(&endpoint, &req, timeout));
    });
    rx.recv_timeout(timeout + Duration::from_secs(2))
        .unwrap_or_else(|_| Err(format!("o Colmeia não respondeu em {} s", timeout.as_secs())))
}

fn request_blocking(endpoint: &str, req: &Value, timeout: Duration) -> Result<Value, String> {
    let mut conn = imp::connect(endpoint).map_err(|_| "O Colmeia não está aberto. Abra o app e tente de novo.".to_string())?;
    imp::set_timeouts(&conn, timeout).map_err(|e| e.to_string())?;
    let mut body = serde_json::to_vec(req).map_err(|e| e.to_string())?;
    body.push(b'\n');
    conn.write_all(&body)
        .and_then(|_| conn.flush())
        .map_err(|e| format!("falha ao falar com o Colmeia: {e}"))?;
    let line = read_line(&mut conn).map_err(|e| format!("o Colmeia não respondeu: {e}"))?;
    let reply: Value = serde_json::from_str(&line).map_err(|e| format!("resposta inválida do Colmeia: {e}"))?;
    if reply["ok"] == true {
        Ok(reply["result"].clone())
    } else {
        Err(reply["error"].as_str().unwrap_or("erro desconhecido").to_string())
    }
}

#[cfg(unix)]
mod imp {
    use std::io;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::time::Duration;

    pub type Listener = UnixListener;
    pub type Conn = UnixStream;

    /// Caminho do socket (na pasta privada do usuário).
    pub fn endpoint() -> io::Result<String> {
        Ok(crate::paths::runtime_dir()?.join("colmeia.sock").display().to_string())
    }

    /// Liga o socket. Falha se outro Colmeia já estiver respondendo nele; um
    /// socket velho (app que caiu) é removido.
    pub fn bind(endpoint: &str) -> io::Result<Listener> {
        let path = Path::new(endpoint);
        if path.exists() {
            if UnixStream::connect(path).is_ok() {
                return Err(io::Error::new(io::ErrorKind::AddrInUse, "outro Colmeia já está aberto"));
            }
            std::fs::remove_file(path)?;
        }
        UnixListener::bind(path)
    }

    pub fn incoming(l: &Listener) -> impl Iterator<Item = Conn> + '_ {
        l.incoming().flatten()
    }

    pub fn connect(endpoint: &str) -> io::Result<Conn> {
        UnixStream::connect(endpoint)
    }

    pub fn set_timeouts(c: &Conn, read: Duration) -> io::Result<()> {
        c.set_read_timeout(Some(read))?;
        c.set_write_timeout(Some(Duration::from_secs(5)))
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::time::Duration;

    use interprocess::local_socket::{prelude::*, GenericFilePath, ListenerOptions, Stream};

    pub type Listener = interprocess::local_socket::Listener;
    pub type Conn = Stream;

    /// Nome do pipe, um por usuário.
    pub fn endpoint() -> io::Result<String> {
        let user: String = std::env::var("USERNAME")
            .unwrap_or_else(|_| "usuario".into())
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        Ok(match crate::paths::instance() {
            Some(i) => format!(r"\\.\pipe\colmeia-{user}-{i}"),
            None => format!(r"\\.\pipe\colmeia-{user}"),
        })
    }

    pub fn bind(endpoint: &str) -> io::Result<Listener> {
        if Stream::connect(endpoint.to_fs_name::<GenericFilePath>()?).is_ok() {
            return Err(io::Error::new(io::ErrorKind::AddrInUse, "outro Colmeia já está aberto"));
        }
        ListenerOptions::new().name(endpoint.to_fs_name::<GenericFilePath>()?).create_sync()
    }

    pub fn incoming(l: &Listener) -> impl Iterator<Item = Conn> + '_ {
        l.incoming().flatten()
    }

    pub fn connect(endpoint: &str) -> io::Result<Conn> {
        Stream::connect(endpoint.to_fs_name::<GenericFilePath>()?)
    }

    /// Named pipes não suportam tempo limite de E/S; o cliente limita a
    /// espera por fora (ver `request`).
    pub fn set_timeouts(_c: &Conn, _read: Duration) -> io::Result<()> {
        Ok(())
    }
}
