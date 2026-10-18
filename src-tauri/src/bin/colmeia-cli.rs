//! `colmeia-cli`: a mesma auditoria de `colmeia auditar/auditar-azure/comparar`, num
//! executável de console.
//!
//! Por que existe: no Windows, o `colmeia.exe` de release é um app de janela
//! (sem console preto ao abrir pelo ícone). O cmd e o PowerShell não esperam
//! apps de janela nem recebem o código de saída deles, então
//! `colmeia auditar` no terminal voltaria na hora, sem resumo. Um executável
//! não pode ser de janela e de console ao mesmo tempo; o padrão é um segundo
//! executável de console (como o `devenv.com` do Visual Studio).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some(sub @ ("auditar" | "auditar-azure" | "comparar" | "azure-leitura")) => colmeia_lib::cli_main(sub, &args[1..]),
        // Ajuda pedida (ou sem subcomando) não é erro: um agendador leria 3 como falha.
        None | Some("-h" | "--help" | "--ajuda") => colmeia_lib::cli_main("auditar", &["--help".to_string()]),
        Some(other) => {
            eprintln!("colmeia-cli: subcomando desconhecido: {other}\n");
            colmeia_lib::cli_main("auditar", &["--help".to_string()]);
            colmeia_lib::CLI_ERROR
        }
    };
    std::process::exit(code)
}
