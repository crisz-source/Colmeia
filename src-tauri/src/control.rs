//! Socket de controle: por onde `colmeia hook` e `colmeia mcp` falam com o
//! app aberto. Uma requisição JSON por linha, uma resposta JSON por linha.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

/// Maior requisição aceita. A maior é um hook Stop com a resposta final do
/// agente (já cortada pelo cliente em 256 KiB).
const MAX_REQUEST: u64 = 1024 * 1024;

pub type Handler = Arc<dyn Fn(Value) -> Result<Value, String> + Send + Sync>;

/// Liga o socket. Falha se outro Colmeia já estiver respondendo nele; um
/// socket velho (app que caiu) é removido.
pub fn bind(path: &Path) -> io::Result<UnixListener> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(io::ErrorKind::AddrInUse, "outro Colmeia já está aberto"));
        }
        std::fs::remove_file(path)?;
    }
    UnixListener::bind(path)
}

pub fn serve(listener: UnixListener, handler: Handler) {
    thread::Builder::new()
        .name("colmeia-control".into())
        .spawn(move || {
            for conn in listener.incoming().flatten() {
                let handler = Arc::clone(&handler);
                // Uma thread por conexão: um wait_for_agents de 50 s não pode
                // segurar os hooks dos outros painéis.
                let _ = thread::Builder::new().name("colmeia-control-conn".into()).spawn(move || {
                    let _ = handle(conn, &handler);
                });
            }
        })
        .expect("thread do socket de controle");
}

fn handle(conn: UnixStream, handler: &Handler) -> io::Result<()> {
    conn.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut line = String::new();
    BufReader::new((&conn).take(MAX_REQUEST)).read_line(&mut line)?;
    let reply = match serde_json::from_str::<Value>(&line) {
        Ok(req) => match handler(req) {
            Ok(result) => json!({ "ok": true, "result": result }),
            Err(error) => json!({ "ok": false, "error": error }),
        },
        Err(e) => json!({ "ok": false, "error": format!("requisição inválida: {e}") }),
    };
    let mut out = serde_json::to_vec(&reply)?;
    out.push(b'\n');
    (&conn).write_all(&out)
}

/// Faz uma requisição ao app. `timeout` cobre a espera pela resposta.
pub fn request(path: &Path, req: &Value, timeout: Duration) -> Result<Value, String> {
    let conn = UnixStream::connect(path).map_err(|_| "O Colmeia não está aberto. Abra o app e tente de novo.".to_string())?;
    conn.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
    conn.set_write_timeout(Some(Duration::from_secs(5))).map_err(|e| e.to_string())?;
    let mut body = serde_json::to_vec(req).map_err(|e| e.to_string())?;
    body.push(b'\n');
    (&conn).write_all(&body).map_err(|e| format!("falha ao falar com o Colmeia: {e}"))?;
    let mut line = String::new();
    BufReader::new(&conn)
        .read_line(&mut line)
        .map_err(|e| format!("o Colmeia não respondeu: {e}"))?;
    let reply: Value = serde_json::from_str(&line).map_err(|e| format!("resposta inválida do Colmeia: {e}"))?;
    if reply["ok"] == true {
        Ok(reply["result"].clone())
    } else {
        Err(reply["error"].as_str().unwrap_or("erro desconhecido").to_string())
    }
}
