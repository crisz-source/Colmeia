#!/usr/bin/env bash
# Abre o Colmeia numa tela virtual, digita um comando no painel e tira
# screenshot. Para máquinas sem desktop (CI, servidor).
#
# Roda dentro de um D-Bus de sessão isolado: no barramento do sistema, o
# xdg-desktop-portal é iniciado pelo systemd sem DISPLAY, falha com
# "cannot open display", e o app fica ~30 s esperando o timeout do D-Bus.
# Ver docs/worklog/2026-10-15-f0-terminal-unico.md, problema 5.
set -euo pipefail

BIN=${1:-${CARGO_TARGET_DIR:-target}/debug/colmeia}
OUT=${2:-e2e-out}
DISP=${DISP:-:99}
mkdir -p "$OUT"
[[ -x $BIN ]] || { echo "binário não encontrado: $BIN (rode: npx tauri build --debug --no-bundle)" >&2; exit 2; }

Xvfb "$DISP" -screen 0 1280x860x24 >"$OUT/xvfb.log" 2>&1 &
XVFB=$!
trap 'kill $XVFB 2>/dev/null || true' EXIT
export DISPLAY=$DISP
sleep 0.5

# Sem exec: o trap acima precisa sobreviver para derrubar o Xvfb.
dbus-run-session -- bash -s "$BIN" "$OUT" 2>"$OUT/dbus.log" <<'INNER'
set -euo pipefail
BIN=$1 OUT=$2
t0=$(date +%s%N)
"$BIN" >"$OUT/app.log" 2>&1 &
APP=$!
trap 'kill $APP 2>/dev/null || true' EXIT

win=""
for _ in $(seq 1 150); do
  for w in $(xdotool search --name '^Colmeia$' 2>/dev/null); do
    xwininfo -id "$w" | grep -q IsViewable && win=$w
  done
  [[ -n $win ]] && break
  sleep 0.2
done
[[ -n $win ]] || { echo "FALHA: janela não apareceu em 30 s"; tail "$OUT/app.log"; exit 1; }
echo "janela visível em $(( ($(date +%s%N) - t0) / 1000000 )) ms"

sleep 1.5   # primeiro prompt do shell
xdotool windowfocus --sync "$win"
xdotool mousemove 600 400 click 1
xdotool type --delay 20 'echo colmeia=$((6*7)) pane=$COLMEIA_PANE_ID; stty size'
xdotool key Return
sleep 1.5
import -window root "$OUT/shell.png"
echo "screenshot: $OUT/shell.png"
INNER
