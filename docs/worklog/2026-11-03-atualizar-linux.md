# "Atualizar agora" não faz nada no Linux

- **Data:** 2026-11-03
- **Status:** corrigido no código; falta publicar uma release nova (v0.7.10) e repetir o teste nela
- **Arquivos tocados:** `.github/workflows/build.yml`, `scripts/latest-json.sh`, `src-tauri/src/lib.rs`

## Objetivo
No Linux (Ubuntu 24.04, Wayland, Colmeia 0.7.8 instalado por .deb do build
local `a3809ce`), o aviso "Nova versão do Colmeia: 0.7.9" aparece, mas o
clique em "Atualizar agora" não faz nada: o botão nem muda para "Baixando…"
(relato do usuário). A atualização 0.7.8 → 0.7.9 precisa funcionar.

## Diagnóstico

### Conferido e descartado
| Peça | Como | Resultado |
|---|---|---|
| `latest.json` da v0.7.9 | `gh release download v0.7.9` | tem `windows-x86_64` e `linux-x86_64-deb` → asset 688607308 |
| .deb da release | cabeçalho do arquivo | `!<arch>` (pacote Debian válido, passa no `infer::archive::is_deb`) |
| Assinatura do .deb | script Python (Ed25519 + BLAKE2b, formato minisign) contra a `pubkey` do `tauri.conf.json` | `assinatura OK, alg ED, key id ok` |
| Código instalado × v0.7.9 | `git show a3809ce:src-tauri/src/lib.rs` | `update_now`, `request_restart` e `tauri-plugin-updater` 2.14.1 iguais |
| Consulta (`gh`, token, manifesto) | o aviso aparece | se falhasse, o aviso não abriria (erro só fica em `updateError`) |

Conclusão parcial (errada, ver abaixo): consulta, download e assinatura pareciam
certos. A verificação em Python conferiu só a assinatura do arquivo; o
atualizador também confere a versão gravada no comentário confiável.

### Reprodução
Ubuntu do WSL (WebKitGTK 2.52.6, a mesma da máquina do usuário), .deb do
código atual com a versão trocada para 0.7.8, instalado e aberto contra a
release v0.7.9 real.

Script em `scratchpad/click.sh`: Xvfb `:97`, D-Bus isolado, `XDG_RUNTIME_DIR` e
`COLMEIA_DATA_DIR` temporários, `GH_TOKEN` do `gh` do Windows. Clique com
`xdotool` em "Atualizar agora" e captura com `import`.

- 0,7 s depois do clique: botão em "Baixando…" (o clique chega ao botão).
- 10 s depois: "Não foi possível atualizar: não foi possível atualizar: The
  update signature does not specify the version it was signed for, which
  `requireSignedVersion` requires. Re-sign and re-publish this release, or
  disable `requireSignedVersion`." Pacote continua 0.7.8; nenhum `pkexec`.

O relato "nada acontece" não bate com isso (o texto do aviso muda). O mais
provável é que o erro tenha passado despercebido no aviso pequeno; a falha é a mesma.

## Problemas encontrados

### Assinatura do .deb sem a versão
- **Sintoma:** erro acima ao clicar em "Atualizar agora" no Linux.
- **Causa raiz:** o app tem `requireSignedVersion: true` (`tauri.conf.json`),
  que exige `version:<x>` no comentário confiável da assinatura. O
  `tauri build` grava isso (Windows); o job `release-linux` assina o .deb à
  mão com `npx tauri signer sign "$deb"`, sem `--app-version`, e o
  comentário sai sem versão.
- **Como cheguei nela:** comentários confiáveis da release v0.7.9:
  ```
  Colmeia_0.7.9_amd64.deb.sig      timestamp:1793279409	file:Colmeia_0.7.9_amd64.deb
  Colmeia_0.7.9_x64-setup.exe.sig  timestamp:1793279861	file:Colmeia_0.7.9_x64-setup.exe	version:0.7.9
  ```
  e `verify_signed_version` em `tauri-plugin-updater-2.14.1/src/updater.rs:1925`
  devolve `MissingSignedVersion` quando falta o campo e `require_signed_version` é true.
- **Solução:** `build.yml`, passo do .deb: `tauri signer sign --app-version
  "$(jq -r .version src-tauri/tauri.conf.json)"` (mesma fonte de versão do
  `tauri build`). Desligar `requireSignedVersion` foi descartado.
- **Prevenção:** `latest-json.sh` lê a versão de cada assinatura e sai com
  erro se não for a da tag. Com isso o job `manifest` falha antes de publicar
  um `latest.json` que o app recusaria.

### Prefixo repetido na mensagem de erro
- **Sintoma:** "Não foi possível atualizar: não foi possível atualizar: …".
- **Causa raiz:** `update_now` (`lib.rs`) e o aviso (`app.ts`) punham o mesmo prefixo.
- **Solução:** o comando devolve só o erro; o prefixo fica no aviso.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Reprodução 0.7.8 → v0.7.9 no Ubuntu (WSL, WebKitGTK 2.52.6) | `scratchpad/click.sh` | ✅ reproduz o erro acima |
| 2 | Guarda recusa a v0.7.9 real | `scripts/latest-json.sh v0.7.9` | ✅ `Colmeia_0.7.9_amd64.deb.sig assinada para a versão 'nenhuma', não 0.7.9`, rc=1 |
| 3 | Guarda aceita release boa (só Windows) | `scripts/latest-json.sh v0.7.8` | ✅ `{"version":"0.7.8","p":["windows-x86_64"]}` |
| 4 | `--app-version` grava a versão | `tauri signer sign -f <chave descartável> --app-version 0.7.9` | ✅ `version:0.7.9` no comentário |
| 5 | Leitura da versão: assinatura nova, .deb da v0.7.9, setup.exe da v0.7.9 | `scratchpad/t-sigver.sh` | ✅ `0.7.9`, vazio, `0.7.9` |
| 6 | Rust | `cargo check --workspace`; `cargo test --workspace --lib` | ✅ 32 + 17 passaram |

**Não coberto:** a atualização de ponta a ponta com a correção. A chave
privada só existe no CI, então o teste só fecha numa release nova (v0.7.10):
repetir o `click.sh` no WSL (o 0.7.8 continua instalado lá) e na máquina do usuário.
Depois do `dpkg -i`, o `pkexec` e o `request_restart` também ainda não rodaram
de verdade em lugar nenhum.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| `--app-version` no `tauri signer sign` do CI | ✅ adotada | corrige na origem, igual ao que o `tauri build` faz no Windows |
| Guarda no `latest-json.sh` | ✅ adotada | barra o manifesto antes de chegar aos apps |
| Desligar `requireSignedVersion` | ❌ descartada | abre a troca de versão por manifesto adulterado |
| `createUpdaterArtifacts` no Linux | ❌ descartada | o build local do .deb sem a chave quebraria (motivo já registrado no `build.yml`) |
| Reassinar o .deb da v0.7.9 | ❌ descartada | a chave privada só está no CI; rodar o workflow de novo usa o `build.yml` da tag antiga |

## Pendências
- [ ] Publicar a v0.7.10 com a correção.
- [ ] Repetir o `click.sh` no WSL contra a v0.7.10 e conferir `dpkg -l colmeia` = 0.7.10 e reabertura.
- [ ] Usuário atualizar 0.7.9 → 0.7.10 pelo botão na máquina dele (pede senha pelo `pkexec`).

## 2026-11-03: contorno na máquina do usuário
O usuário instalou a 0.7.9 à mão (`gh release download v0.7.9 ... -p
'Colmeia_0.7.9_amd64.deb'` + `sudo apt install ./Colmeia_0.7.9_amd64.deb`); o
`dpkg` não confere a assinatura do atualizador. Confirmado por ele: o app
mostra 0.7.9. Antes disso, um `git pull` no repositório não mudava o app
instalado (só o código-fonte), o que pareceu "continua 0.7.8".

## 2026-11-03: "precisa de você" sem notificação no Linux (não é defeito)
- **Relato:** com um agente precisando do usuário, nenhuma notificação aparecia.
- **Reprodução no WSL** (`scratchpad/notif.sh` em Xvfb/X11 e `notif-wl.sh` no
  Wayland do WSLg): Claude simulado com `PERMISSAO`, foco em outra janela,
  `dbus-monitor` no barramento. Nos dois backends o app chamou
  `org.freedesktop.Notifications.Notify` com "Um agente precisa de você" /
  "pede: pede permissão". O envio funciona.
  (Primeira tentativa inválida: o `fake-claude.py` do checkout do Windows tem
  CRLF, `env: 'python3\r'`; usei a cópia do clone no WSL.)
- **Causa:** o usuário estava com a janela do Colmeia em foco. Por desenho
  (`src/notify.ts`, `flush`: `document.hasFocus()`), com foco não há
  notificação do sistema; avisam o título, o selo e a lista de Agentes.
  Perguntado, o usuário quer manter assim. Nada mudou no código.
- **Pendente na máquina dele:** `notify-send` (descarta o "Não perturbe") e o
  teste com a janela atrás de outra.
