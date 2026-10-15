# Colmeia

Grid de terminais reais para rodar vários agentes Claude lado a lado.
App desktop em Tauri 2 (Rust + WebKitGTK), Linux.

> Em desenvolvimento. Fase atual: **F0**, um terminal por vez (shell ou `claude`).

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
```
