#!/usr/bin/env bash
# Compila o Colmeia numa máquina Linux e grava tudo em docs/linux-build/log.txt,
# para o log voltar pelo Git e ser analisado do Windows. Cada passo registra
# código de saída e duração; um passo que falha não interrompe os seguintes,
# para uma rodada trazer o máximo de diagnóstico.
#
# O log fica em docs/ de propósito: docs/** está no paths-ignore do CI, então
# o push do log não dispara (nem cancela) o build do Windows.
#
# Uso: scripts/linux-build.sh            só compila e grava o log
#      scripts/linux-build.sh --push     também faz commit e push do log
#      scripts/linux-build.sh --deps     instala antes as dependências (apt)
#      scripts/linux-build.sh --run      depois do build, abre o app por
#                                        RUN_SECS (padrão 30) e grava o stderr
#      scripts/linux-build.sh --repeat=N roda a suíte de PTY N vezes e conta
#                                        as falhas (pega teste intermitente)
set -uo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
LOG=$ROOT/docs/linux-build/log.txt
PUSH=0 DEPS=0 RUN=0 REPEAT=0
RUN_SECS=${RUN_SECS:-30}
for a in "$@"; do
  case "$a" in
    --push) PUSH=1 ;;
    --deps) DEPS=1 ;;
    --run) RUN=1 ;;
    --repeat=*) REPEAT=${a#*=} ;;
    *) echo "argumento desconhecido: $a (use --push, --deps, --run, --repeat=N)" >&2; exit 2 ;;
  esac
done
[[ $REPEAT =~ ^[0-9]+$ ]] || { echo "--repeat precisa de um número, veio: $REPEAT" >&2; exit 2; }

# O log precisa chegar na main: num branch local com outro nome (ex.: master
# de um `git init`), o push cria um branch novo no GitHub. Checa antes de
# gastar o build inteiro.
BRANCH=$(git -C "$ROOT" rev-parse --abbrev-ref HEAD)
if [[ $PUSH -eq 1 && $BRANCH != main ]]; then
  echo "--push só no branch main; o atual é '$BRANCH'. Rode: git fetch origin && git checkout -B main origin/main" >&2
  exit 2
fi

# Mesma lista do job linux do .github/workflows/build.yml (sem os do e2e).
APT_PKGS="jq gh build-essential curl file pkg-config libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev"

# Sem cores ANSI: o log é lido como texto, não num terminal.
export NO_COLOR=1 CARGO_TERM_COLOR=never FORCE_COLOR=0

mkdir -p "$(dirname "$LOG")"
: > "$LOG"
cd "$ROOT"

say() { echo "$*" | tee -a "$LOG"; }

# Roda um passo com a saída no terminal e no log (sem as linhas de progresso
# do cargo, que são centenas e não dizem nada sobre a falha).
FAILED=()
step() {
  local name=$1; shift
  say ""
  say "=== PASSO: $name"
  say "\$ $*"
  local t0=$SECONDS
  "$@" 2>&1 | grep --line-buffered -vE '^\s+(Compiling|Checking|Downloaded|Downloading|Fresh) ' | tee -a "$LOG"
  local rc=${PIPESTATUS[0]}
  LAST_RC=$rc
  say "=== FIM: $name | rc=$rc | $((SECONDS - t0)) s"
  [[ $rc -eq 0 ]] || FAILED+=("$name (rc=$rc)")
}

say "# Colmeia: build no Linux"
say "data: $(date -Iseconds)"
say "commit: $(git rev-parse --short HEAD) ($(git log -1 --format=%s))"

say ""
say "=== AMBIENTE"
{
  grep -E '^(PRETTY_NAME|VERSION_ID)=' /etc/os-release 2>/dev/null
  echo "kernel: $(uname -srm)"
  echo "sessão: XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-?} DISPLAY=${DISPLAY:-} WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-}"
  for c in rustc cargo node npm git; do
    printf '%s: ' "$c"; command -v "$c" >/dev/null && "$c" --version 2>&1 | head -1 || echo "AUSENTE"
  done
  for p in webkit2gtk-4.1 javascriptcoregtk-4.1 libsoup-3.0 gtk+-3.0 ayatana-appindicator3-0.1 librsvg-2.0 openssl; do
    printf 'pkg-config %s: ' "$p"; pkg-config --modversion "$p" 2>/dev/null || echo "AUSENTE"
  done
} 2>&1 | tee -a "$LOG"

if [[ $DEPS -eq 1 ]]; then
  step "dependências apt" sudo sh -c "apt-get update && apt-get install -y $APT_PKGS"
fi

if ! command -v cargo >/dev/null || ! command -v npm >/dev/null; then
  say ""
  say "ERRO: falta cargo ou npm. Rust: https://rustup.rs | Node 22: https://nodejs.org"
  FAILED+=("toolchain ausente")
else
  step "npm ci" npm ci
  step "frontend (tsc + vite)" npm run build
  step "testes Rust" cargo test --workspace
  if [[ $REPEAT -gt 0 ]]; then
    falhas=0
    for ((n = 1; n <= REPEAT; n++)); do
      cargo test -q -p colmeia-core --test pty >"$ROOT/target/pty-rodada.txt" 2>&1 || { falhas=$((falhas + 1)); say "--- rodada $n falhou:"; grep -E "panicked|FAILED|---- " "$ROOT/target/pty-rodada.txt" | tee -a "$LOG"; }
    done
    say ""
    say "=== PTY repetido: $falhas falha(s) em $REPEAT rodadas"
    [[ $falhas -eq 0 ]] || FAILED+=("PTY repetido ($falhas/$REPEAT)")
  fi
  step "app + .deb (tauri build)" npx tauri build
  say ""
  say "=== ARTEFATOS"
  ls -la target/release/colmeia target/release/bundle/deb/*.deb 2>&1 | tee -a "$LOG"
fi

# Atualização automática: o app consulta a release com o token do `gh`
# (repositório privado), então o gh logado é pré-requisito. O latest-json.sh
# é o mesmo do job manifest do CI, rodado aqui só em leitura contra a última
# release.
say ""
say "=== ATUALIZAÇÃO (gh)"
if ! command -v gh >/dev/null; then
  say "gh AUSENTE: sem ele o Colmeia não acha atualizações. sudo apt install gh && gh auth login"
  FAILED+=("gh ausente")
elif ! gh auth status >/dev/null 2>&1; then
  say "gh sem login: rode gh auth login"
  FAILED+=("gh sem login")
else
  say "gh: $(gh --version | head -1), logado"
  if command -v jq >/dev/null; then
    TAG=$(gh release list --limit 1 --json tagName --jq '.[0].tagName')
    step "latest.json da $TAG (só leitura)" scripts/latest-json.sh "$TAG"
  else
    say "jq ausente: teste do latest-json.sh pulado (sudo apt install jq)"
  fi
fi

# Abre o app de verdade: avisos do GTK/WebKit (Wayland, GPU, portal) só
# aparecem aqui. rc 124 = ainda estava aberto quando o tempo acabou (bom);
# outro rc = fechou ou caiu antes.
if [[ $RUN -eq 1 && -x target/release/colmeia ]]; then
  say ""
  say "(abrindo o Colmeia por $RUN_SECS s: confira se a janela aparece e não fica em branco)"
  step "app aberto por $RUN_SECS s" timeout "$RUN_SECS" target/release/colmeia
  if [[ $LAST_RC -eq 124 ]]; then
    unset "FAILED[$(( ${#FAILED[@]} - 1 ))]"
    say "(rc=124: o app seguia aberto ao fim do tempo, como esperado)"
  fi
fi

say ""
if [[ ${#FAILED[@]} -eq 0 ]]; then
  say "RESULTADO: OK, todos os passos passaram"
else
  say "RESULTADO: FALHOU em: ${FAILED[*]}"
fi

if [[ $PUSH -eq 1 ]]; then
  git add "$LOG" && git commit -m "Log do build no Linux ($(git rev-parse --short HEAD))" -- "$LOG" && git push origin main
fi

[[ ${#FAILED[@]} -eq 0 ]]
