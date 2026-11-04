# "Atualizar agora" não faz nada no Linux

- **Data:** 2026-11-03
- **Status:** concluído; v0.7.11 publicada e atualização 0.7.8 → 0.7.11 testada no Ubuntu do WSL; confirmado pelo usuário na máquina dele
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
- [x] Publicar a correção (saiu como v0.7.11, ver abaixo).
- [x] Repetir o `click.sh` no WSL: 0.7.8 → 0.7.11 instalado e reaberto.
- [x] Usuário atualizar 0.7.9 → 0.7.11 pelo botão na máquina dele: funcionou (relato dele em 2026-11-04).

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
- **Ainda pendente na máquina dele (2026-11-04):** `notify-send` (descarta o "Não perturbe") e o
  teste com a janela atrás de outra.

## 2026-11-03: release v0.7.11
### Tag v0.7.10 sem release
- **Sintoma:** CI da tag v0.7.10 (run 41706567076) falhou no e2e do Windows
  ("clicar num agente abre o painel dele", timeout esperando a aba) e do Linux
  (`spawn_agents falhou: o agente auditor não abre sem permissões: crie
  .../meus-agentes/permissoes.json`). Nenhum job de release rodou.
- **Causa raiz:** `6ccb847` (outra sessão, meus-agentes 0.4.0) passou a
  recusar agente sem arquivo de permissões (antes, `NotFound => Ok(settings)`).
  Os plugins de teste do e2e (`tests/e2e/colmeia.mjs`, `ui-windows.mjs`) não
  tinham o arquivo. A regra é intencional (worklog `2026-11-03-meus-agentes-v040.md`).
- **Solução:** `permissoes.json` com `{"permissions":{"allow":[]}}` na raiz dos
  dois plugins de teste (commit `e2e: permissoes.json nos plugins de teste`).
  CI do main (41706845704): windows ✅ 14 de 14.
- **Decisão:** mover a tag v0.7.10 foi bloqueado (apagar tag remota); o usuário
  escolheu publicar como v0.7.11. A tag v0.7.10 fica sem release; o
  atualizador só olha `releases/latest`.

### Resultado
- Run 41708731942: linux, windows, release-windows, release-linux, manifest ✅.
- Assinaturas:
  ```
  Colmeia_0.7.11_amd64.deb.sig:     timestamp:1793736769	file:Colmeia_0.7.11_amd64.deb	version:0.7.11
  Colmeia_0.7.11_x64-setup.exe.sig: timestamp:1793737063	file:Colmeia_0.7.11_x64-setup.exe	version:0.7.11
  ```
  `latest.json`: `0.7.11`, `windows-x86_64` e `linux-x86_64-deb`.
- Teste de ponta a ponta no WSL (0.7.8 reinstalado, clique em "Atualizar agora"):
  ```
  Unpacking colmeia (0.7.11) over (0.7.8) ...
  Setting up colmeia (0.7.11) ...
  ii  colmeia  0.7.11  amd64
  20404 /usr/bin/colmeia        # reaberto pelo request_restart (caminho completo)
  "serverInfo":{"name":"colmeia","version":"0.7.11"}
  ```
  Captura depois do reinício: app aberto, sem o aviso (já na última versão).
- **Não coberto:** o pedido de senha do `pkexec` numa sessão GNOME de verdade
  (no WSL não há agente do polkit; o plugin caiu no `sudo`, que lá não pede senha).

## 2026-11-04: release v0.7.12 (versão no rodapé)
### Job do Linux falhou e a release saiu só com o Windows
- **Sintoma:** run 41822563853: `linux: failure`, `release-linux: skipped`,
  `manifest: success`; `latest.json` só com `windows-x86_64`. No e2e, `❌ destacar
  em janela própria e devolver ao grid`: `POST .../element/.../click → 404: no
  such window`, seguido de todos os testes seguintes com o mesmo erro.
- **Causa raiz:** corrida no teste, não no app. `click("#dock")` chama
  `dock_pane`, que faz `w.destroy()` na janela onde o WebDriver está. Se ela
  some antes da resposta do clique, vem `no such window`, e o teste para antes
  de voltar à janela principal: a sessão fica numa janela que não existe.
- **Como cheguei nela:** a captura `04-janela-destacada.png` existe, e o único
  clique depois dela é o `#dock`; `dock_pane` em `lib.rs` destrói a janela; o
  diff v0.7.11..v0.7.12 não toca em janelas destacadas; `driver.log` e
  `dbus.log` sem crash. Não houve reprodução isolada (WebKitWebDriver não tem
  pacote no Ubuntu 26.04 do WSL): a causa vem dessa leitura.
- **Solução:** `tests/e2e/colmeia.mjs` clica por `setTimeout` em JS, mesmo
  recurso do teste de recarregar, para o clique ocorrer depois da resposta.
- **Release:** `gh run rerun 41822563853 --failed` para publicar o .deb na
  própria v0.7.12 (a tag fica como está, com o teste antigo).
- **Resultado:** reexecução: linux, release-linux, manifest ✅. Assets com o .deb
  e o `.sig` (`version:0.7.12`); `latest.json` com `windows-x86_64` e
  `linux-x86_64-deb`. CI do main com o teste corrigido (41825028681): linux ✅,
  windows ✅. Uma rodada verde não prova o fim de uma corrida intermitente;
  a prova é o clique não depender mais da resposta da janela destruída.
- **Atualização 0.7.11 → 0.7.12 pelo botão no Linux:** funcionou na máquina do usuário (relato dele em 2026-11-04).
