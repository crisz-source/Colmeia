# F0: ambiente e terminal único

- **Data:** 2026-10-15
- **Status:** concluído
- **Arquivos tocados:** `Cargo.toml`, `crates/colmeia-core/**`, `src-tauri/**`, `src/**`, `index.html`, `package.json`, `vite.config.ts`, `tsconfig.json`, `assets/icon.png`, `scripts/e2e-xvfb.sh`, `README.md`

## Objetivo
Primeira fatia vertical do Colmeia: um app Tauri 2 no Linux com **um** painel
de terminal real (xterm.js ligado a um PTY no backend Rust), capaz de abrir
um shell ou o `claude`. Serve de base para o grid (F1), status por hooks (F2),
orquestração via MCP (F3) e janelas destacáveis (F4).

Desenvolvimento independente: as funcionalidades foram inspiradas num produto
existente, mas nenhum código, binário, texto ou elemento visual dele foi
consultado ou usado. As decisões abaixo vêm da documentação oficial do Tauri,
do portable-pty (código-fonte lido no `~/.cargo/registry`) e das man pages do
Linux.

## Decisões de arquitetura
| Decisão | Motivo |
|---|---|
| Núcleo em `crates/colmeia-core`, sem dependência de UI | Permite uma versão web (axum + Docker) depois sem reescrever; testável sem janela |
| Uma thread de leitura por painel | Processo travado ou ocupado não atrasa os outros (teste `painel_travado_ou_ocupado_nao_afeta_os_outros`) |
| Saída por `ipc::Channel` com `InvokeResponseBody::Raw` | Bytes crus viram `ArrayBuffer` no JS; JSON de números seria ~4x maior. O xterm.js remonta UTF-8 partido entre blocos |
| Histórico (2 MiB) por painel no Rust | A F4 precisa redesenhar um painel numa janela nova sem reiniciar o processo |
| `COLMEIA_PANE_ID` no ambiente de cada processo | Os hooks da F2 identificam de qual painel vieram |
| `resolve_program` procura além do PATH (nvm, `~/.local/bin`, `~/.claude/local`) | App aberto pelo menu do desktop não herda o PATH do shell; o `claude` desta máquina está no nvm |
| Encerramento por pidfd: SIGHUP+SIGCONT, 1 s de graça, SIGKILL | Ver problema 4 |
| Tauri 2.x estável, não 3.0 | 3.0 está em alpha (3.0.0-alpha.5 em 2026-10-15) |
| Build em `/mnt/colmeia-target` (`CARGO_TARGET_DIR`) | `/` com 84% de uso; `/mnt` é disco temporário do Azure (70 GB), adequado para artefato recompilável |

## Problemas encontrados

### 1. `apt-get update` impossível: lock preso por processo de 32 dias
- **Sintoma:** `E: Could not get lock /var/lib/apt/lists/lock. It is held by process 1762816 (apt-get)`.
- **Causa raiz:** um `sudo apt-get -q update` iniciado em 2026-09-12 22:29:26 por um `sh -c` (automação, não terminal) travou com os 7 workers parados (`wchan 0`). O pai morreu e ele ficou órfão sob o PID 1 segurando o lock. Toda execução do `apt-daily` desde então falhou: a VM ficou 5 semanas sem atualizar o índice de pacotes.
- **Como cheguei nela:** `ps -o pid,ppid,etime,lstart,args -p 1762816` → `ELAPSED 32-14:41:08`, pai `sh -c sudo apt-get -q update` morto, workers `_apt` (https/http/gpgv/store) sem progresso.
- **Solução:** `sudo kill 1762816` (seguro: `update` só mexe em `/var/lib/apt/lists`, nunca no dpkg). Não apagar o arquivo de lock.
- **Prevenção:** pendente, fora do escopo do Colmeia: `timeout` em automações que rodam apt e alerta para lock do apt preso por mais de 1 h.

### 2. `apt-get install` com 26 × `404 Not Found`
- **Sintoma:** todos os pacotes de `jammy-updates/main` (libssl3, libpng, glib, gstreamer…) com 404; `universe` baixou normalmente.
- **Causa raiz:** consequência do problema 1. O índice local era de 2026-09-09 e pedia versões que o espelho já tinha removido (o Ubuntu apaga o `.deb` substituído por atualização de segurança).
- **Como cheguei nela:** `InRelease` local `2026-09-09 00:17` vs. `Last-Modified: Thu, 15 Oct 2026 12:22` no espelho. O índice local pedia `libssl3 1.29`; o espelho tinha `1.30`, e o `.deb` da 1.29 respondia 404.
- **Solução:** `apt-get update` depois de liberar o lock, e repetir o install.
- **Efeito colateral:** `libssl3` 1.26 → 1.30 (e libpng, glib, freetype) na VM de administração da PROD. São correções de segurança do próprio 22.04.

### 3. TypeScript 7 rejeita `import "./styles.css"`
- **Sintoma:** `error TS2882: Cannot find module or type declarations for side-effect import of './styles.css'`.
- **Causa raiz:** o TS 6+ ativa `noUncheckedSideEffectImports` por padrão, e o projeto não declarava os tipos do Vite para assets.
- **Solução:** `src/vite-env.d.ts` com `/// <reference types="vite/client" />`, a convenção oficial do Vite. Desligar a checagem foi descartado.

### 4. Fechar painel deixava processo vivo (parado ou ignorando SIGHUP)
- **Sintoma:** teste `close_encerra_processo_parado_por_sigstop` falhava: `timeout esperando o processo sair; saída: "parando\r\n\r\n"`.
- **Causa raiz:** o killer que o portable-pty 0.9.0 devolve em `clone_killer()` (`ProcessSignaller`, `lib.rs:325`) envia **só SIGHUP** e nunca escala. Um processo parado mantém o SIGHUP pendente, e um processo com `trap '' HUP` o ignora. Nos dois casos, fechar o painel deixaria um órfão. (O `Child::kill` do mesmo crate escala para SIGKILL; o killer clonado, não.)
- **Como cheguei nela:** leitura de `~/.cargo/registry/src/*/portable-pty-0.9.0/src/lib.rs:296-375`.
- **Solução:** `crates/colmeia-core/src/process.rs`: `ProcessHandle` com **pidfd** (`pidfd_open`/`pidfd_send_signal`). Fechar = SIGHUP + SIGCONT → `poll` no pidfd por até 1 s → SIGKILL. O pidfd evita sinalizar um processo alheio que reaproveitou o PID. A espera roda numa thread própria para não travar a interface.
- **Prevenção:** testes `close_encerra_processo_parado_por_sigstop` e `close_encerra_processo_que_ignora_sighup` (este também confere que o SIGKILL só vem depois do prazo de graça).

### 5. App levava 30 s para abrir na VM headless
- **Sintoma:** a janela só ficava visível depois de 30,03 s / 30,37 s, sempre o mesmo valor. O primeiro screenshot (aos 8 s) saiu todo preto.
- **Causa raiz:** do **ambiente de teste**, não do app. Na inicialização, o GTK pede `org.freedesktop.portal.Desktop` no D-Bus de sessão. O systemd do usuário inicia o `xdg-desktop-portal`, que tenta o backend `xdg-desktop-portal-gtk`, e este morre com `cannot open display:` porque o ambiente do `systemd --user` não tem `DISPLAY` (VM sem sessão gráfica; o Xvfb `:99` existe só para o teste). A chamada do app espera até o timeout do D-Bus. Os portais vieram hoje como dependência do WebKitGTK.
- **Como cheguei nela:** valor redondo e repetível indicava timeout, não lentidão. Bisseção por variável de ambiente:
  ```
  padrão                        30.23s
  NO_AT_BRIDGE=1 (sem at-spi)   30.25s   → não é acessibilidade
  GTK_USE_PORTAL=0               8.19s   → é portal (resta outra chamada)
  sem D-Bus de sessão            0.25s
  ```
  `journalctl --user`: `xdg-desktop-portal-gtk.service: Main process exited, status=1/FAILURE`, com a mensagem `cannot open display:`; `systemctl --user show-environment` sem `DISPLAY`.
- **Solução:** testes headless rodam num D-Bus de sessão isolado (`dbus-run-session`), que herda o `DISPLAY` do Xvfb. O portal sobe e a janela aparece em **~450 ms**. Ficou em `scripts/e2e-xvfb.sh`.
- **Descartado:** desligar portais no app (remendo na camada errada: num desktop real os portais funcionam e servem para seletor de arquivos e tema); `systemctl --user import-environment DISPLAY` (altera o ambiente global do usuário na VM de administração da PROD).
- **Prevenção:** o comentário no topo do script explica o porquê; o script falha com mensagem clara se a janela não aparecer em 30 s.

### 6. Script de teste deixava o Xvfb vivo
- **Sintoma:** depois de `exit=0`, `pgrep -x Xvfb` ainda mostrava o processo.
- **Causa raiz:** `exec dbus-run-session ...` substituía o shell, e o `trap ... EXIT` que encerra o Xvfb nunca rodava.
- **Solução:** chamar `dbus-run-session` sem `exec`. Revalidado: Xvfb e app encerrados após o script.
- (Paralelo: o primeiro `pkill -f 'Xvfb :99'` casou com a própria linha de comando do shell que o executava e o matou, exit 144. Processos de teste passaram a ser encerrados por PID exato.)

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Unitários: histórico circular e localização de programa (PATH, nvm, sem permissão de execução) | `cargo test -p colmeia-core` | ✅ 8/8 |
| 2 | Integração com PTY real: eco, código de saída, shell interativo, resize (`stty size`), fechar (normal, SIGSTOP, ignorando SIGHUP), isolamento entre painéis, `COLMEIA_PANE_ID`, cwd com espaço/acento, cwd inexistente, painel inexistente, histórico, drop sem órfão | `cargo test -p colmeia-core` | ✅ 13/13 |
| 3 | Estabilidade | mesma suíte 3× seguidas | ✅ 3× 21/21 |
| 4 | Sem processo órfão após a suíte | `pgrep -af 'sleep 1000\|while :; do :; done\|trap .. HUP\|kill -STOP'` | ✅ nenhum |
| 5 | Frontend tipa e empacota | `npm run build` | ✅ |
| 6 | App real: janela abre, digitação chega ao PTY, saída com cores, `COLMEIA_PANE_ID`, tamanho do xterm chega ao PTY | `scripts/e2e-xvfb.sh` | ✅ screenshot: `colmeia=42 pane=1`, `50 148`; janela em 448–462 ms |
| 7 | Botão Claude: `claude` (via nvm, fora do PATH do app) abre no painel e a TUI renderiza | clique via `xdotool` + screenshot | ✅ processo `~/.nvm/.../bin/claude`; prompt de confiança da pasta exibido e **não respondido** |
| 8 | Trocar de painel encerra o processo anterior | clique Claude → Shell; `ps --ppid` | ✅ só sobra o `bash` novo |
| 9 | Fechar o app não deixa órfão | `kill -TERM` no app; `pgrep` claude / bash sob PID 1 | ✅ nenhum |
| 10 | Script de teste: caminho de erro | `scripts/e2e-xvfb.sh /nao/existe` | ✅ mensagem clara, exit 2 |
| 11 | Build de release e tamanho | `npx tauri build` | ✅ binário 3,5 MB, `.deb` 1,52 MB (meta: ~5 MB); depende só de `libwebkit2gtk-4.1-0`, `libgtk-3-0` |
| 12 | Release funciona igual ao debug | `scripts/e2e-xvfb.sh /mnt/colmeia-target/release/colmeia` | ✅ janela em 442 ms, mesma saída |

**Saída relevante:**
```
test result: ok. 8 passed; 0 failed   (unitários)
test result: ok. 13 passed; 0 failed  (pty.rs, 1.01s)
```

**Não coberto:**
- Desktop real (GNOME/KDE, X11 e Wayland): só testado em Xvfb. Para validar: instalar o `.deb` e abrir pelo menu.
- O e2e confere a tela por screenshot (inspeção visual), não por asserção automática. A F1 deve trazer WebDriver (`webkit2gtk-driver` já instalado) para checagens automáticas.
- O e2e digita após uma espera fixa; com `.bashrc` lento, o texto é ecoado antes do prompt (visto no teste 12; o comando executa certo). Aceitável para F0.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Tauri 2 desktop (spec original) | ✅ adotada | Usuário especificou; núcleo separado mantém a web viável |
| Colmeia como servidor web em Docker | ⏸ adiada | Proposta porque a VM é headless; usuário não escolheu. O core já está separado para isso |
| App de desktop dentro de Docker (X11 forwarding) | ❌ descartada | Frágil, e o Claude dentro do container só veria pastas montadas |
| Killer do portable-pty | ❌ descartado | Só SIGHUP (problema 4) |
| `kill(pid)` cru com SIGKILL | ❌ descartado | Corrida de reaproveitamento de PID; pidfd resolve sem custo |
| JSON para a saída do terminal | ❌ descartado | ~4x maior que bytes crus |

## Estado final
```bash
cd ~/colmeia
export CARGO_TARGET_DIR=/mnt/colmeia-target PATH=$HOME/.cargo/bin:$PATH
cargo test -p colmeia-core                                   # 21 testes
npx tauri build --debug --no-bundle && scripts/e2e-xvfb.sh   # app real em tela virtual
npx tauri build                                              # .deb em $CARGO_TARGET_DIR/release/bundle/deb/
```
`/mnt` é disco temporário do Azure: some ao desalocar a VM, e a próxima build recompila do zero (~3 min debug, ~4,5 min release).

## Pendências
- [ ] `Exited` só é emitido depois do EOF do PTY: se um neto do processo segurar o terminal, o evento atrasa. Avaliar na F1.
- [ ] Medir throughput com 16 painéis no WebKitGTK (F1) e decidir sobre agrupar a saída a cada ~16 ms.
- [ ] Prevenção do apt travado nesta VM (fora do Colmeia).
