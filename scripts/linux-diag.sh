#!/usr/bin/env bash
# Diagnóstico de "o Colmeia roda mas a janela não aparece" no Linux. Abre o
# binário já compilado algumas vezes, cada uma com uma variante de ambiente,
# e grava em docs/linux-build/diag.txt:
#   - se o canal de controle responde (só responde depois do setup do Tauri,
#     que roda depois de criar as janelas da configuração);
#   - se os processos do WebKit (WebKitWebProcess/NetworkProcess) nasceram;
#   - em que chamada do kernel cada thread está parada (wchan);
#   - o stderr da execução;
#   - se a janela apareceu, perguntado a quem está na frente da tela.
#
# Uso: scripts/linux-diag.sh [--push]    (precisa do target/release/colmeia)
set -uo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
LOG=$ROOT/docs/linux-build/diag.txt
BIN=$ROOT/target/release/colmeia
SECS=${DIAG_SECS:-12}
PUSH=0
for a in "$@"; do
  case "$a" in
    --push) PUSH=1 ;;
    *) echo "argumento desconhecido: $a (use --push)" >&2; exit 2 ;;
  esac
done
[[ -x $BIN ]] || { echo "binário não encontrado: $BIN (rode antes scripts/linux-build.sh)" >&2; exit 2; }
BRANCH=$(git -C "$ROOT" rev-parse --abbrev-ref HEAD)
if [[ $PUSH -eq 1 && $BRANCH != main ]]; then
  echo "--push só no branch main; o atual é '$BRANCH'. Rode: git fetch origin && git checkout -B main origin/main" >&2
  exit 2
fi

export NO_COLOR=1
mkdir -p "$(dirname "$LOG")"
: > "$LOG"
say() { echo "$*" | tee -a "$LOG"; }
SOCK_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}

say "# Colmeia: diagnóstico da janela no Linux"
say "data: $(date -Iseconds)"
say "commit: $(git -C "$ROOT" rev-parse --short HEAD)"
say "binário: $(ls -la "$BIN")"
say ""
say "=== AMBIENTE GRÁFICO"
{
  echo "XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-} XDG_CURRENT_DESKTOP=${XDG_CURRENT_DESKTOP:-} DESKTOP_SESSION=${DESKTOP_SESSION:-}"
  echo "DISPLAY=${DISPLAY:-} WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-} XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-}"
  echo "SSH_CONNECTION=${SSH_CONNECTION:-} TERM_PROGRAM=${TERM_PROGRAM:-} VSCODE_IPC_HOOK_CLI=${VSCODE_IPC_HOOK_CLI:+definido}"
  echo "variáveis GDK/WEBKIT/GTK já definidas: $(env | grep -E '^(GDK|WEBKIT|GTK|LIBGL|__GL|__NV)' | tr '\n' ' ')"
  # Terminal de app snap (ex.: VS Code do snap) herda variáveis que apontam
  # para as bibliotecas do snap e quebram apps GTK abertos dali.
  echo "variáveis de snap: $(env | grep -E '^(SNAP|GIO_MODULE_DIR|GSETTINGS_SCHEMA_DIR|LOCPATH|GTK_EXE_PREFIX|GTK_IM_MODULE_FILE)' | cut -c1-120 | tr '\n' ' ')"
  echo "XDG_DATA_DIRS=${XDG_DATA_DIRS:-}"
  echo "pai deste terminal: $(ps -o comm= -p "$(ps -o ppid= -p $PPID | tr -d ' ')" 2>/dev/null) / $(ps -o comm= -p $PPID 2>/dev/null)"
  echo "GPU: $(lspci 2>/dev/null | grep -iE 'vga|3d|display' | tr '\n' ';')"
  echo "driver nvidia: $(cat /proc/driver/nvidia/version 2>/dev/null | head -1)"
  echo "socket wayland: $(ls -la "$SOCK_DIR/${WAYLAND_DISPLAY:-wayland-0}" 2>&1)"
  echo "colmeia já rodando antes do teste: $(pgrep -a colmeia | tr '\n' ';')"
  echo "sockets do colmeia: $(ls -la "$SOCK_DIR"/colmeia/ 2>&1 | tr '\n' ';')"
} 2>&1 | tee -a "$LOG"

# Ping no canal de controle, com o mesmo protocolo do app (uma linha JSON).
ping_app() {
  python3 - "$1" <<'PY' 2>&1
import json, socket, sys
s = socket.socket(socket.AF_UNIX)
s.settimeout(3)
try:
    s.connect(sys.argv[1])
    s.sendall(b'{"op":"ping"}\n')
    print(s.recv(4096).decode().strip() or "(resposta vazia)")
except Exception as e:
    print(f"sem resposta: {e!r}")
PY
}

variant() {
  local name=$1; shift
  say ""
  say "=== VARIANTE: $name"
  say "env: ${*:-(nenhuma)}"
  local err; err=$(mktemp)
  env "$@" "$BIN" >"$err" 2>&1 &
  local pid=$!
  echo ">>> Olhe a tela: o Colmeia ($name) abre agora por $SECS s."
  sleep "$SECS"
  if kill -0 "$pid" 2>/dev/null; then
    say "processo: vivo (pid $pid)"
    say "filhos: $(ps --ppid "$pid" -o pid=,comm= 2>/dev/null | tr '\n' ';')"
    say "WebKit: $(pgrep -a -f 'WebKit(Web|Network)Process' | awk '{print $2}' | sort | uniq -c | tr '\n' ' ')"
    say "threads (comm: wchan): $(for t in /proc/$pid/task/*; do printf '%s: %s; ' "$(cat "$t/comm")" "$(cat "$t/wchan" 2>/dev/null)"; done)"
    local sock; sock=$(ls "$SOCK_DIR"/colmeia/colmeia*.sock "$SOCK_DIR"/colmeia*.sock 2>/dev/null | head -1)
    say "socket: ${sock:-nenhum em $SOCK_DIR}"
    [[ -n $sock ]] && say "ping: $(ping_app "$sock")"
  else
    wait "$pid"; say "processo: SAIU antes de $SECS s, rc=$?"
  fi
  local ans=""
  read -r -p ">>> A janela do Colmeia apareceu? [s/n/branca] " ans </dev/tty || ans="(sem resposta)"
  say "janela apareceu (resposta do usuário): $ans"
  kill "$pid" 2>/dev/null; sleep 1; kill -9 "$pid" 2>/dev/null
  say "stderr ($(wc -l <"$err") linhas, até 40):"
  head -40 "$err" | tee -a "$LOG"
  rm -f "$err"
}

variant "padrão"
variant "sem DMA-BUF" WEBKIT_DISABLE_DMABUF_RENDERER=1
variant "sem compositing" WEBKIT_DISABLE_COMPOSITING_MODE=1
variant "X11 (XWayland)" GDK_BACKEND=x11
variant "padrão com debug do GLib" G_MESSAGES_DEBUG=all

say ""
say "=== FIM"
if [[ $PUSH -eq 1 ]]; then
  git -C "$ROOT" add "$LOG" && git -C "$ROOT" commit -m "Diagnóstico da janela no Linux" -- "$LOG" && git -C "$ROOT" push origin main
fi
