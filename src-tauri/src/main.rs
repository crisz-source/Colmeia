// Sem janela de console extra no Windows em release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // O mesmo executável é o app, o handler dos hooks do Claude Code, o
    // servidor MCP e a auditoria de Kubernetes pela linha de comando (no
    // Windows, pelo terminal, use `colmeia-cli`: este é um app de janela e o
    // shell não espera por ele). Os subcomandos rodam sem abrir janela.
    match std::env::args().nth(1).as_deref() {
        Some("hook") => std::process::exit(colmeia_lib::hook_main()),
        Some("mcp") => std::process::exit(colmeia_lib::mcp_main()),
        Some(sub @ ("auditar" | "auditar-azure" | "comparar" | "azure-leitura")) => {
            let rest: Vec<String> = std::env::args().skip(2).collect();
            std::process::exit(colmeia_lib::cli_main(sub, &rest))
        }
        Some("--version") => println!("colmeia {}", env!("CARGO_PKG_VERSION")),
        _ => colmeia_lib::run(),
    }
}
