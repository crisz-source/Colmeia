#!/usr/bin/env bash
# Verifica, a partir do Linux, que o código compila para Windows
# (`cargo check --target x86_64-pc-windows-msvc`). Só checagem de tipos:
# NÃO gera executável. O .exe/.msi de verdade se gera no Windows com
# `npm run tauri build`.
#
# O build do Tauri para Windows compila o ícone com o llvm-rc. Num check não
# há link, então um llvm-rc falso, que só cria o arquivo de saída pedido,
# basta para o build script passar.
# Pré-requisito: rustup target add x86_64-pc-windows-msvc
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SHIM=$(mktemp -d)
trap 'rm -rf "$SHIM"' EXIT
cat > "$SHIM/llvm-rc" <<'SH'
#!/bin/sh
# llvm-rc falso: cria o .res vazio pedido em /fo <arquivo> ou /fo<arquivo>.
out=""
while [ $# -gt 0 ]; do
  case "$1" in
    /fo|-fo|/FO) shift; out="$1" ;;
    /fo*|-fo*) out="${1#?fo}" ;;
  esac
  shift
done
[ -n "$out" ] && : > "$out"
exit 0
SH
chmod +x "$SHIM/llvm-rc"
cd "$ROOT"
PATH="$SHIM:$PATH" cargo check --workspace --target x86_64-pc-windows-msvc --tests "$@"
