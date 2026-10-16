fn main() {
    // O tauri-build embute icons/icon.ico no .exe, mas só se re-executa quando o
    // tauri.conf.json muda; sem isto, um ícone novo deixa o .exe com o antigo.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
