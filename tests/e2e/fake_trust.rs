// Claude falso para o teste de UI no Windows: mostra o diálogo de confiança
// (o Colmeia marca o painel como "precisa de você") e espera até fechar.
use std::io::{Read, Write};
use std::{thread, time::Duration};

fn main() {
    let delay = std::env::var("FAKE_TRUST_DELAY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(1500);
    thread::sleep(Duration::from_millis(delay));
    print!("Quick safety check\r\n\r\n> 1. Yes, I trust this folder\r\n  2. No, exit\r\n");
    std::io::stdout().flush().unwrap();
    let mut buf = [0u8; 64];
    loop {
        match std::io::stdin().read(&mut buf) {
            Ok(0) | Err(_) => thread::sleep(Duration::from_secs(3600)),
            Ok(_) => {}
        }
    }
}
