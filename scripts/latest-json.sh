#!/usr/bin/env bash
# Monta o latest.json do atualizador a partir dos assets da release da tag e
# o escreve na saída padrão. Uso: scripts/latest-json.sh v0.7.9
#
# Plataformas (o atualizador do Tauri procura `{os}-{arch}-{instalador}` e
# depois `{os}-{arch}`):
#   windows-x86_64     o *-setup.exe (NSIS) e o seu .sig; obrigatório
#   linux-x86_64-deb   o .deb e o seu .sig; fica de fora, com aviso, se faltar
# A URL é a da API: o app baixa com `Accept: application/octet-stream`, sem token.
set -euo pipefail

TAG=${1:?uso: $0 <tag>}
release=$(gh release view "$TAG" --json assets,body)

asset() { jq -r --arg re "$1" 'first(.assets[].name | select(test($re))) // empty' <<<"$release"; }
api_url() { jq -r --arg n "$1" '.assets[] | select(.name == $n) | .apiUrl' <<<"$release"; }
has() { jq -e --arg n "$1" 'any(.assets[]; .name == $n)' <<<"$release" >/dev/null; }
signature() { gh release download "$TAG" --pattern "$1" --output - | tr -d '\r\n'; }

# A versão gravada na assinatura (`version:` do comentário confiável). O app
# tem `requireSignedVersion`: sem ela, ou com outra, ele recusa a atualização.
signed_version() { base64 -d <<<"$1" | sed -n 's/^trusted comment: .*\tversion:\([^\t]*\).*$/\1/p'; }

platforms='{}'
add() {
  local sig
  sig=$(signature "$2.sig")
  local got
  got=$(signed_version "$sig")
  if [[ $got != "${TAG#v}" ]]; then
    echo "$2.sig assinada para a versão '${got:-nenhuma}', não ${TAG#v}: assine com \`tauri signer sign --app-version ${TAG#v}\`" >&2
    exit 1
  fi
  platforms=$(jq --arg k "$1" --arg s "$sig" --arg u "$(api_url "$2")" \
    '. + {($k): {signature: $s, url: $u}}' <<<"$platforms")
}

setup=$(asset '-setup\.exe$')
if [[ -z $setup ]] || ! has "$setup.sig"; then
  echo "release $TAG sem o instalador do Windows assinado (*-setup.exe e .sig)" >&2
  exit 1
fi
add windows-x86_64 "$setup"

deb=$(asset '\.deb$')
if [[ -n $deb ]] && has "$deb.sig"; then
  add linux-x86_64-deb "$deb"
else
  echo "::warning::release $TAG sem o .deb assinado: o latest.json sai só com o Windows" >&2
fi

jq -n --arg v "${TAG#v}" --arg notes "$(jq -r .body <<<"$release")" \
  --arg d "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --argjson p "$platforms" \
  '{version: $v, notes: $notes, pub_date: $d, platforms: $p}'
