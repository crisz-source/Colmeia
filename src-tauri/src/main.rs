// Sem janela de console extra no Windows em release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // O mesmo executável é o app, o handler dos hooks do Claude Code e o
    // servidor MCP. Os subcomandos rodam sem abrir janela.
    match std::env::args().nth(1).as_deref() {
        Some("hook") => std::process::exit(colmeia_lib::hook_main()),
        Some("mcp") => std::process::exit(colmeia_lib::mcp_main()),
        Some("--version") => println!("colmeia {}", env!("CARGO_PKG_VERSION")),
        _ => colmeia_lib::run(),
    }
}
