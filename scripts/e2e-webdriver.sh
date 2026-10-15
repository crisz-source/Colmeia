#!/usr/bin/env bash
# Testes ponta a ponta via WebDriver: Xvfb + D-Bus isolado + tauri-driver.
# Pré-requisitos: webkit2gtk-driver (apt), tauri-driver (cargo install
# tauri-driver --locked), xvfb, python3, git, o Claude Code (só para o
# teste de conectar) e o app compilado.
#
# Isolamento: XDG_RUNTIME_DIR e CLAUDE_CONFIG_DIR temporários (o socket do
# Colmeia e o registro MCP não encostam numa instância real nem na
# configuração do Claude da máquina), e o Claude simulado
# (tests/e2e/fake-claude.py) no lugar do real, sem gastar cota.
#
# D-Bus isolado: no barramento da máquina, sem sessão gráfica, o
# xdg-desktop-portal é iniciado pelo systemd sem DISPLAY, falha com
# "cannot open display", e o app fica ~30 s esperando o timeout do D-Bus.
# Ver docs/worklog/2026-10-15-f0-terminal-unico.md, problema 5.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
export COLMEIA_BIN=$(realpath "${1:-${CARGO_TARGET_DIR:-$ROOT/target}/debug/colmeia}")
export E2E_OUT=${2:-$ROOT/e2e-out}
DISP=${DISP:-:98}
mkdir -p "$E2E_OUT"
[[ -x $COLMEIA_BIN ]] || { echo "binário não encontrado: $COLMEIA_BIN" >&2; exit 2; }
command -v tauri-driver >/dev/null || { echo "tauri-driver ausente: cargo install tauri-driver --locked" >&2; exit 2; }
command -v WebKitWebDriver >/dev/null || { echo "WebKitWebDriver ausente: sudo apt install webkit2gtk-driver" >&2; exit 2; }

export E2E_TMP=$(mktemp -d -t colmeia-e2e-XXXXXX)
mkdir -m 700 "$E2E_TMP/run" "$E2E_TMP/claude-config"
export XDG_RUNTIME_DIR=$E2E_TMP/run
export CLAUDE_CONFIG_DIR=$E2E_TMP/claude-config
export COLMEIA_DATA_DIR=$E2E_TMP/data
# "Editor" que só registra o que pediram para abrir.
printf '#!/bin/sh\necho "$@" >> "%s/editor.log"\n' "$E2E_TMP" > "$E2E_TMP/editor.sh"
chmod +x "$E2E_TMP/editor.sh"
export COLMEIA_EDITOR=$E2E_TMP/editor.sh
export COLMEIA_CLAUDE_BIN=$ROOT/tests/e2e/fake-claude.py
export FAKE_CLAUDE_DELAY=${FAKE_CLAUDE_DELAY:-1.0}

Xvfb "$DISP" -screen 0 1440x900x24 >"$E2E_OUT/xvfb.log" 2>&1 &
XVFB=$!
cleanup() {
  kill $XVFB 2>/dev/null || true
  # O xdg-document-portal monta um FUSE em $XDG_RUNTIME_DIR/doc e pode sair
  # depois deste script: desmonta antes de apagar.
  fusermount3 -uz "$E2E_TMP/run/doc" 2>/dev/null || true
  for _ in 1 2 3 4 5; do rm -rf "$E2E_TMP" 2>/dev/null && break; sleep 1; done
}
trap cleanup EXIT
export DISPLAY=$DISP
sleep 0.5

dbus-run-session -- bash -c '
  set -euo pipefail
  tauri-driver >"$E2E_OUT/driver.log" 2>&1 &
  DRV=$!
  trap "kill $DRV 2>/dev/null || true" EXIT
  for _ in $(seq 1 50); do curl -sf http://127.0.0.1:4444/status >/dev/null && break; sleep 0.1; done
  node "'"$ROOT"'/tests/e2e/colmeia.mjs"
' 2>"$E2E_OUT/dbus.log"
