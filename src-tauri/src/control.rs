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

/// Quantas janelas do Colmeia podem estar abertas ao mesmo tempo.
pub const MAX_WINDOWS: u32 = 9;

/// Canal da janela `n`: a 1 usa o nome de sempre (o MCP de fora e as
/// versões antigas acham por ele); as outras ganham `-<n>`.
pub fn numbered(base: &str, n: u32) -> String {
    if n <= 1 {
        return base.to_string();
    }
    match base.strip_suffix(".sock") {
        Some(stem) => format!("{stem}-{n}.sock"),
        None => format!("{base}-{n}"),
    }
}

/// Liga o primeiro canal livre (janela 1, 2, ...). Devolve o canal e o
/// número da janela.
pub fn bind_first_free(base: &str) -> io::Result<(Listener, String, u32)> {
    for n in 1..=MAX_WINDOWS {
        let ep = numbered(base, n);
        match bind(&ep) {
            Ok(l) => return Ok((l, ep, n)),
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AddrInUse, format!("já há {MAX_WINDOWS} janelas do Colmeia abertas")))
}

/// Canal de um Colmeia aberto para o MCP: o da janela onde este processo
/// roda (`COLMEIA_SOCKET`, herdado do painel), senão a primeira janela que
/// responder.
pub fn find_open(base: &str, own: Option<String>) -> Option<String> {
    let ping = json!({ "op": "ping" });
    own.into_iter()
        .chain((1..=MAX_WINDOWS).map(|n| numbered(base, n)))
        .find(|ep| request(ep, &ping, Duration::from_secs(2)).is_ok())
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canal_de_cada_janela() {
        assert_eq!(numbered(r"\.\pipe\colmeia-ana", 1), r"\.\pipe\colmeia-ana");
        assert_eq!(numbered(r"\.\pipe\colmeia-ana", 3), r"\.\pipe\colmeia-ana-3");
        assert_eq!(numbered("/run/user/1000/colmeia/colmeia.sock", 2), "/run/user/1000/colmeia/colmeia-2.sock");
    }

    fn base_de_teste(tag: &str) -> String {
        match endpoint().unwrap() {
            e if e.ends_with(".sock") => e.replace("colmeia.sock", &format!("teste-{tag}-{}.sock", std::process::id())),
            e => format!("{e}-teste-{tag}-{}", std::process::id()),
        }
    }

    // Cada canal é atendido logo depois de criado, como no app: no Windows,
    // uma conexão a um pipe que ninguém aceita ocupa a vaga e a seguinte
    // espera para sempre.
    #[test]
    fn segunda_e_terceira_janelas_pegam_canais_proprios() {
        let base = base_de_teste("seq");
        let mut got = vec![];
        for n in 1..=3 {
            let (l, ep, no) = bind_first_free(&base).unwrap();
            let h: Handler = Arc::new(move |_| Ok(json!({ "janela": n })));
            serve(l, h);
            got.push((ep, no));
        }
        let want: Vec<(String, u32)> = (1..=3).map(|n| (numbered(&base, n), n)).collect();
        assert_eq!(got, want);
        // O MCP de dentro da janela 3 fala com a 3, não com a primeira.
        assert_eq!(find_open(&base, Some(numbered(&base, 3))), Some(numbered(&base, 3)));
        assert_eq!(find_open(&base, None), Some(base.clone()));
    }

    #[test]
    fn mcp_de_fora_cai_na_primeira_janela_aberta() {
        let base = base_de_teste("fora");
        let ep2 = numbered(&base, 2);
        serve(bind(&ep2).unwrap(), Arc::new(|_| Ok(json!({}))));
        assert_eq!(find_open(&base, None), Some(ep2), "janela 1 fechada: usa a 2");
        assert_eq!(find_open(&base_de_teste("nenhuma"), None), None);
    }
}
