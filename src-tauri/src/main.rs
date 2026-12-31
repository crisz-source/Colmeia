// Sem janela de console extra no Windows em release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // O mesmo executável é o app, o handler dos hooks do Claude Code e o
    // servidor MCP. Os subcomandos rodam sem abrir janela.
    match std::env::args().nth(1).as_deref() {
        Some("hook") => std::process::exit(colmeia_lib::hook_main()),
        Some("mcp") => std::process::exit(colmeia_lib::mcp_main()),
        // O navegador de um agente (servidor MCP aberto pelo Claude Code).
        Some("navegador") => std::process::exit(colmeia_lib::navegador_main(&std::env::args().skip(2).collect::<Vec<_>>())),
        // Uma rotina rodando sozinha (chamada pelo Agendador ou por "Rodar agora").
        Some("rotina") => std::process::exit(colmeia_lib::rotina_main(&std::env::args().skip(2).collect::<Vec<_>>())),
        // Backup diário das 23h59 (chamado pelo Agendador do Windows).
        Some("backup") => std::process::exit(colmeia_lib::backup_main()),
        Some("--version") => println!("colmeia {}", env!("CARGO_PKG_VERSION")),
        _ => colmeia_lib::run(),
    }
}
