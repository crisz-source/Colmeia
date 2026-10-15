# Colmeia

Grid de terminais reais para rodar vários agentes Claude lado a lado.
App desktop em Tauri 2 (Rust + WebKitGTK), Linux.

> Em desenvolvimento. Fase atual: **F1**, grid de até 16 terminais (shell, Claude ou comando livre), presets 2×2/3×3/4×4, projetos e envio a todos os painéis.

## Estrutura

| Caminho | O que é |
|---|---|
| `crates/colmeia-core` | Núcleo sem interface: PTYs, painéis, histórico, encerramento de processos |
| `src-tauri` | App Tauri: expõe o core como comandos para a interface |
| `src` | Interface (TypeScript + xterm.js) |
| `docs/worklog` | Registro de decisões, problemas e testes de cada fase |

## Pré-requisitos (Ubuntu 22.04+)

```bash
sudo apt-get install -y build-essential pkg-config libssl-dev file \
  libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev \
  libayatana-appindicator3-dev librsvg2-dev
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh   # Rust estável
```
Node.js 20+ e, para os painéis Claude, o [Claude Code](https://docs.claude.com/en/docs/claude-code) instalado.

## Rodar

```bash
npm install
npm run tauri dev          # desenvolvimento
npm run tauri build        # gera o .deb em target/release/bundle/deb/
cargo test -p colmeia-core # testes do núcleo
scripts/e2e-webdriver.sh   # app real via WebDriver (requer xvfb, webkit2gtk-driver, tauri-driver)
```
