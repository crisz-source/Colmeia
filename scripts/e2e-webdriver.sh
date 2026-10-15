#!/usr/bin/env bash
# Testes ponta a ponta via WebDriver: Xvfb + D-Bus isolado + tauri-driver.
# Pré-requisitos: webkit2gtk-driver (apt), tauri-driver (cargo install
# tauri-driver --locked), xvfb, e o app compilado.
#
# Roda dentro de um D-Bus de sessão isolado: no barramento da máquina, sem
# sessão gráfica, o xdg-desktop-portal é iniciado pelo systemd sem DISPLAY,
# falha com "cannot open display", e o app fica ~30 s esperando o timeout
# do D-Bus. Ver docs/worklog/2026-10-15-f0-terminal-unico.md, problema 5.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
export COLMEIA_BIN=$(realpath "${1:-${CARGO_TARGET_DIR:-$ROOT/target}/debug/colmeia}")
export E2E_OUT=${2:-$ROOT/e2e-out}
DISP=${DISP:-:98}
mkdir -p "$E2E_OUT"
[[ -x $COLMEIA_BIN ]] || { echo "binário não encontrado: $COLMEIA_BIN" >&2; exit 2; }
command -v tauri-driver >/dev/null || { echo "tauri-driver ausente: cargo install tauri-driver --locked" >&2; exit 2; }
command -v WebKitWebDriver >/dev/null || { echo "WebKitWebDriver ausente: sudo apt install webkit2gtk-driver" >&2; exit 2; }

Xvfb "$DISP" -screen 0 1440x900x24 >"$E2E_OUT/xvfb.log" 2>&1 &
XVFB=$!
trap 'kill $XVFB 2>/dev/null || true' EXIT
export DISPLAY=$DISP
sleep 0.5

dbus-run-session -- bash -c '
  set -euo pipefail
  tauri-driver >"$E2E_OUT/driver.log" 2>&1 &
  DRV=$!
  trap "kill $DRV 2>/dev/null || true" EXIT
  for _ in $(seq 1 50); do curl -sf http://127.0.0.1:4444/status >/dev/null && break; sleep 0.1; done
  node "'"$ROOT"'/tests/e2e/grid.mjs"
' 2>"$E2E_OUT/dbus.log"
