# Build do Colmeia no Linux, em rodadas por log no Git

- **Data:** 2026-10-29
- **Status:** concluído (falta só a primeira atualização real, na próxima tag)
- **Arquivos tocados:** `scripts/linux-build.sh`, `docs/linux-build/log.txt` (gerado no Linux)

## Objetivo
Voltar a compilar o Colmeia para Linux (binário + `.deb`). O job `linux` do CI
está desligado desde 2026-10-18 (só roda por `workflow_dispatch`); o último
verde foi em `db9e4a0`, e desde então entraram 32 commits (26 arquivos de
código Rust alterados). Sem máquina Linux deste lado, o ciclo é: eu publico →
o usuário faz `git pull` no Linux e roda o script → o log volta por push →
analiso aqui.

## Plano executado
1. Check cruzado do que dá para checar do Windows:
   `cargo check -p colmeia-core --target x86_64-unknown-linux-gnu --tests` → passou.
   O `src-tauri` não dá: depende de GTK/WebKit via pkg-config, que só existe no Linux.
2. `scripts/linux-build.sh`: ambiente (distro, toolchain, pkg-config das libs
   do Tauri) → `npm ci` → `npm run build` → `cargo test --workspace` →
   `npx tauri build` (o `tauri.conf.json` base já tem `targets: ["deb"]`).
   Cada passo grava rc e duração e não interrompe os seguintes. O filtro tira as
   linhas `Compiling`/`Checking`, e `NO_COLOR`/`CARGO_TERM_COLOR=never` tiram as cores ANSI.
3. O log fica em `docs/linux-build/log.txt`: `docs/**` está no `paths-ignore`
   do CI, então o push do log não dispara nem cancela o build do Windows.
4. `--deps` instala a lista apt do job linux do CI; `--push` faz commit e push do log.

## Problemas encontrados

### Ensaio local rodou as ferramentas reais em vez dos stubs
- **Sintoma:** o ensaio com `cargo`/`npm`/`npx` falsos estourou o timeout; o log mostrava `npm ci` real.
- **Causa raiz:** pus o diretório dos stubs no PATH como `C:/Users/...`; o `:` é
  o separador do PATH, então o diretório virou `C` e `/Users/...` e nunca foi achado.
- **Como cheguei nela:** a saída real do npm (`added 25 packages`) no log.
- **Solução:** usar o caminho POSIX `/c/Users/...` no ensaio. Efeito colateral:
  um `npm ci` real (reinstala do lockfile, inócuo) e um `cargo test` interrompido.
- **Prevenção:** no Git Bash, caminho em PATH sempre no formato `/c/...`.

### Cores ANSI no log
- **Sintoma:** `[36mvite v8.3.4 [32m...` no log do ensaio.
- **Causa raiz:** o vite colore a saída mesmo com a saída indo para pipe.
- **Solução:** `export NO_COLOR=1 CARGO_TERM_COLOR=never FORCE_COLOR=0` no script.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Sintaxe | `bash -n scripts/linux-build.sh` | ✅ |
| 2 | Núcleo compila para Linux | `cargo check -p colmeia-core --target x86_64-unknown-linux-gnu --tests` | ✅ |
| 3 | Passo falhando: rc registrado, filtro, segue adiante, saída 1 | stubs no PATH, `cargo` com exit 101 | ✅ |
| 4 | Argumento inválido | `scripts/linux-build.sh --xyz` | ✅ rc=2 |

```
=== PASSO: testes Rust
$ cargo test --workspace
error[E0432]: unresolved import x
=== FIM: testes Rust | rc=101 | 0 s
...
RESULTADO: FALHOU em: testes Rust (rc=101)
```

**Não coberto:** o build real no Linux (é a próxima rodada); `--deps` e
`--push` não foram exercitados aqui.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Script + log pelo Git | ✅ adotada | pedido do usuário; máquina Linux real, com o ambiente gráfico dele |
| Religar o job linux do CI | ❌ por ora | gasta cota do Actions e não testa a máquina do usuário; dá para religar depois do verde |
| Cross-compile do Windows para Linux | ❌ | o webkit2gtk/gtk exigem sysroot Linux; só o núcleo dá para checar |
| Log em `log.txt` na raiz | ❌ | o push dispararia o CI do Windows e cancelaria a rodada em andamento |

## Rodadas
<!-- uma subseção por log analisado -->

### Rodada 1 (log em `2e5f9b9`, branch `master`)
Ubuntu 24.04.5, Wayland, rustc 1.99.0, Node 20.20.0, webkit2gtk-4.1 2.52.6.

| Passo | rc | Tempo |
|---|---|---|
| `npm ci` | 0 | 2 s |
| frontend (tsc + vite) | 0 | 0 s |
| `cargo test --workspace` | 0 | 53 s: 37 + 24 + 21 (PTY) + 2 testes, 0 falhas |
| `npx tauri build` | 0 | 126 s: `Colmeia_0.7.8_amd64.deb` (3,4 MiB), binário 6,7 MiB |

Os 32 commits desde o último verde (`db9e4a0`) não quebraram o Linux.

#### Problema: o log chegou num branch novo `master`, com 189 arquivos virando executáveis
- **Sintoma:** `git pull` na main não trouxe o log; `git ls-remote` mostrou
  `refs/heads/master` (criado por esse push) com o commit `2e5f9b9` "execucao feita",
  que além do log traz `mode change 100644 => 100755` em 189 arquivos.
- **Causa raiz:** do lado Linux, o checkout local estava num branch `master`
  (padrão do `git init`/clone sem branch), não `main`; o push enviou para
  `origin/master`. Os bits de execução vêm de os arquivos estarem com `+x` na
  cópia do Linux (padrão de pasta copiada de NTFS/zip) e de um `git add` de tudo,
  não só do log (o `--push` do script só adiciona o log).
  *Inferido do commit; a origem exata da cópia não foi confirmada.*
- **Solução:** na main entrou só o `docs/linux-build/log.txt` (`git checkout origin/master -- <log>`);
  as mudanças de modo ficaram de fora. O `--push` agora recusa branch diferente de
  `main` antes do build e envia com `git push origin main`.
- **Prevenção:** a proteção no script (testada: branch `teste-tmp` → rc=2 com a instrução).

#### Observação
- O binário Linux tem 6,7 MiB, contra 5,7 MiB no Windows; o requisito do produto
  fala em ~5 MB. Fica como pendência, não bloqueia.
- Aviso do Tauri sobre identificador terminado em `.app`: afeta só macOS.

#### Mudança para a rodada 2: `--run`
Abre `target/release/colmeia` por `RUN_SECS` (padrão 30) e grava o stderr
(avisos de GTK/WebKit/Wayland só aparecem com o app aberto). rc=124
(ainda aberto no fim do tempo) conta como sucesso. Testado com binário falso
que fica aberto (rc=124 → OK) e um que cai com `Error 71` (rc=1 → FALHOU).

### Branch `master` apagado do GitHub
`git push origin --delete master`, com autorização do usuário. No remoto ficou só a `main`.

## Paridade Windows × Linux e atualização nas duas plataformas

Pedido: confirmar se toda funcionalidade do Windows existe no Linux, e fazer
a atualização automática valer para as duas plataformas.

### Paridade de funcionalidades (levantamento no código)
Todo `#[cfg(windows)]` em `crates/` e `src-tauri/src/` tem par `#[cfg(unix)]`
(processo, PTY, shells, socket de controle, hooks, editor, caminhos, sessão).
O que só existe no Windows é porque não faz sentido no Linux:
`no_console` (não há janela de console piscando), argumentos do WebView2 e a
troca do `claude.cmd` pelo `claude.exe`. O inverso, só no Linux: a permissão
0600 nos arquivos privados e a remoção do arquivo do socket na saída.
Os 84 testes passaram no Linux (rodada 1).

### Lacuna 1: no Linux, o app não reabria depois de atualizar
- **Causa:** `update_now` chamava `download_and_install` e devolvia `installed`.
  No Windows quem fecha e reabre o app é o instalador NSIS (`installMode: passive`).
  No Linux o plugin roda `pkexec dpkg -i` (código lido em
  `tauri-plugin-updater-2.14.1/src/updater.rs`, `install_deb`) e volta: o app
  seguia aberto na versão velha, com o botão travado em "Baixando…".
- **Solução:** `#[cfg(not(windows))] handle.request_restart()`. `request_restart`
  passa pelo `RunEvent::Exit` (salva a sessão, apaga o socket) e reabre. O
  caminho do binário fica guardado na partida (`STARTING_BINARY`, tauri-utils
  2.10.2): o `/usr/bin/colmeia` trocado pelo dpkg é o que reabre.
- `restart()` foi descartado: chamado da thread principal, ele pula os eventos
  de saída, e a sessão e o socket ficariam sem tratamento.

### Lacuna 2: a release só publicava o Windows
- `build.yml`: o job `linux` passa a rodar também na tag (é o teste que libera
  o .deb). O `release` vira `release-windows`, e entram `release-linux` (.deb +
  `tauri signer sign`) e `manifest` (latest.json por último, com
  `windows-x86_64` e `linux-x86_64-deb`).
- Se o Linux falhar, o `manifest` publica só o Windows, com aviso: um Linux
  quebrado não segura a atualização do Windows.
- A assinatura do .deb sai do `tauri signer sign`, e não do `createUpdaterArtifacts`:
  assim o build local do .deb, sem a chave, continua funcionando.
- A corrida para criar a release (os dois jobs em paralelo) é tolerada: quem
  perde tem o `create` falhando e o `view` confirmando que a release existe.
- `scripts/latest-json.sh`: a montagem do manifesto saiu do PowerShell inline
  para um script testável.

### Pré-requisito no Linux
O app consulta a release com `gh auth token` (repositório privado), igual ao
Windows: precisa do `gh` instalado e logado. O `linux-build.sh` agora confere
isso e roda o `latest-json.sh` contra a última release, só em leitura.

### Testes
| # | O que testa | Resultado |
|---|---|---|
| 1 | `cargo check -p colmeia` (Windows) | ✅ |
| 2 | `bash -n` nos dois scripts | ✅ |
| 3 | `latest-json.sh` contra a v0.7.8 real | ⛔ não rodou: sem `jq` no Windows, e o download do jq foi negado pela permissão. Vai rodar no Linux (rodada 2) |
| 4 | `request_restart` compilando no Linux e o job linux do CI | via `workflow_dispatch` depois do push |

**Não coberto:** a release de verdade com as três etapas só roda numa tag
`v*`; a atualização ponta a ponta no Linux (pkexec → dpkg → reabrir) só dá
para ver na primeira versão publicada depois desta.

## CI Linux (`workflow_dispatch` 40870567242): Windows ✅, Linux ❌ no e2e

Build, `cargo test` e `tauri build --debug` passaram no runner Ubuntu, então
o `request_restart` compila no Linux. Falharam 12 checagens do e2e.

### e2e Linux desatualizado em relação ao produto
- **Sintoma:** `spawn_agents falhou: argumentos inválidos: missing field \`agent\``
  (7 checagens), mais as falhas em cascata que dependiam daqueles agentes
  (`Cannot read properties of undefined (reading 'b')`, alerta não aparece,
  `no such element`), e `segunda instância ... spawnSync ... ETIMEDOUT`.
- **Causa raiz:** o `tests/e2e/colmeia.mjs` teve a última mudança na 0.4.0
  (`4cc0ffe`). Depois disso o produto mudou duas vezes sem que o teste Linux
  acompanhasse, porque o job ficou desligado desde 2026-10-18:
  - desde a v0.7.0 (`9f9d9e6`) o `spawn_agents` só abre os agentes de um
    plugin do usuário, com o campo `agent` obrigatório;
  - desde a 0.7.4 (`d5d80f8`) uma segunda instância abre a própria janela
    (canal 2) em vez de só trazer a primeira para frente e sair.
  O `ui-windows.mjs`, mantido, já cria o plugin de teste.
- **Solução:** o `colmeia.mjs` passa a criar o mesmo plugin de teste (agente
  `auditor`, com `config.json` `agents_dir`), põe `agent: "auditor"` nos 7
  `spawn_agents`, e a checagem da segunda instância passa a esperar o
  comportamento atual: ela segue aberta depois de 3 s e a primeira não cai.
  Só a janela 1 salva a sessão, então a segunda não interfere nos testes de
  sessão que vêm depois.
- **Prevenção:** o job linux agora roda em toda tag e libera o .deb; um e2e
  desatualizado volta a aparecer antes da release.
- **Verificação:** `node --check` ✅; o resultado do e2e vem de um novo `workflow_dispatch`.

## Repositório ficou público por um tempo (2026-10-29)
O usuário tornou o repositório público e o devolveu a privado logo depois
(`gh repo view` → `PRIVATE`; 0 forks). Neste intervalo ficaram visíveis
(conteúdo atual e histórico): achados de auditoria da Cliente ainda sem
correção, IPs públicos (VM builder com NSG aberto, ingress do AKS PROD),
nomes de Key Vaults, storages, resource groups e clusters, e as pendências de
credencial em texto puro (os valores das credenciais nunca foram gravados no repo).
Não houve rodada pública de releases nem de Actions. Para publicar algo no futuro: um repositório
novo, só com o código, sem `docs/worklog` e `excalidraw` dos clientes e com
histórico novo.
- **Resultado (`workflow_dispatch` 40871552994):** windows ✅, linux ✅. As 30
  checagens do e2e Linux passaram, inclusive as 12 que falhavam.

### Rodada 2 (log em `f543833`)
O log rodou sobre `465e0f9`, sem as mudanças `b385e15` e `63487d2` (o merge
na máquina Linux veio depois). Por isso usou o script antigo: sem a checagem
do `gh` e sem o `--run`. O build e o .deb passaram. Falhou 1 teste.

#### Teste intermitente: `attach_no_meio_da_saida_nao_perde_nem_repete_bytes`
- **Sintoma:** `panicked at crates/colmeia-core/tests/pty.rs:228:9: FIM não chegou`;
  a suíte levou 5,08 s (o `TIMEOUT` é de 5 s). Passou na rodada 1 e no CI.
- **Causa raiz (hipótese apoiada na evidência):** corrida no teste, não no
  produto. O `attach` é atômico: snapshot do histórico e troca do sink
  acontecem sob o mesmo lock (`pane.rs:236`). O teste dormia 50 ms e
  procurava o `FIM` só no que chegava depois do attach. Se o shell
  terminasse as 20000 linhas e o `FIM` antes do attach, o `FIM` ficava no
  snapshot e o loop esperava até o timeout.
- **Evidência:** na rodada 1 o `cargo test` compilou por 50 s antes (máquina
  ocupada) e o teste passou; na rodada 2 não compilou nada (`0.75s`), a
  máquina estava ociosa e o shell foi mais rápido. O tempo de 5,08 s é o do timeout.
- **Solução:** um `read` segura a segunda metade da saída; o teste escreve o
  `\n` que a libera e faz o attach logo em seguida, então o `FIM` não sai
  antes do attach. O `FIM` passa a ser procurado no snapshot mais o que veio
  depois do attach, e a mensagem de falha mostra os dois tamanhos (se houver
  perda real, ela aparece ali).
- **Prevenção:** `linux-build.sh --repeat=N` roda a suíte de PTY N vezes e
  conta as falhas (testado com `cargo` falso falhando na 2ª de 3 rodadas → `1/3`;
  `--repeat=abc` → rc=2).
- **Verificação:** `cargo check --target x86_64-unknown-linux-gnu --tests` ✅;
  a execução vem da rodada 3 (`--repeat=30`) e do CI.
- **CI (`workflow_dispatch` 40873124700):** windows ✅, linux ✅, `attach_no_meio_da_saida_nao_perde_nem_repete_bytes ... ok` no runner Ubuntu. Falta a repetição (`--repeat=30`) na máquina do usuário.

### Rodada 3 (log em `d539227`, código `4b6a265`)
- `--deps`: jq 1.7.1 e gh 2.45.0 já estavam instalados; nada novo.
- `cargo test --workspace` ✅ e **PTY repetido: 0 falha(s) em 30 rodadas**, o
  que confirma a correção do teste de attach na máquina onde ele falhava.
- `tauri build` ✅ (.deb 3,38 MiB).
- `--run`: o app ficou aberto os 30 s (rc=124) **sem nenhuma mensagem no
  stderr**: nenhum aviso de GTK, WebKit ou Wayland. Falta o usuário confirmar
  que a janela não ficou em branco (o log não mostra isso).
- `gh sem login`: o teste do `latest-json.sh` não rodou. O usuário precisa rodar `gh auth login`.

### Rodada 4 (log em `88a3d6b`, código `a3809ce`): tudo verde
- `gh` 2.45.0 logado.
- `scripts/latest-json.sh v0.7.8` contra a release real (só leitura), rc=0. Saiu `windows-x86_64` e o aviso
  `release v0.7.8 sem o .deb assinado: o latest.json sai só com o Windows`,
  como esperado: a v0.7.8 é anterior ao job `release-linux`.
- Comparado com o `latest.json` publicado na v0.7.8: `signature`, `url` e
  `version` iguais. O script reproduz o manifesto que o PowerShell gerava.
- `RESULTADO: OK, todos os passos passaram`.

## Estado final
- O Linux compila, testa e gera o `.deb` na máquina do usuário e no CI (e2e incluído).
- Na próxima tag `v*`: `release-windows` + `release-linux` (.deb assinado) e
  `manifest`, com `windows-x86_64` e `linux-x86_64-deb`. O app no Linux
  atualiza com `pkexec dpkg -i` e reabre (`request_restart`).

## Pendências
- [ ] Primeira atualização real no Linux: só na versão seguinte à que tiver o
      `request_restart` instalado (instalar o .deb atual, publicar a próxima tag, testar).
- [ ] Usuário confirmar que a janela não fica em branco no Wayland (o `--run` não mostrou nenhum aviso).
- [ ] Binário Linux com 6,7 MiB, contra a meta de ~5 MB.

## Janela não aparece no Linux (aberto)
- **Sintoma:** com `--run` (rodada 3) o app ficou 30 s aberto (rc=124), sem
  nenhuma linha no stderr, e o usuário confirma que a janela não apareceu em momento nenhum.
- **Descartado pelo código:** a janela da configuração é visível (sem
  `visible: false`, nenhum `hide()`), o `setup` só registra estado e abre o canal, e um
  socket velho é removido pelo `bind`, então não impede a abertura.
- **Hipóteses, em ordem:**
  1. O terminal do VS Code do snap herda `GTK_PATH`/`GIO_MODULE_DIR`/`SNAP*`
     e quebra o GTK do app. O usuário roda os scripts pelo terminal do VS Code.
  2. O WebKit não desenha no Wayland ou na GPU (DMA-BUF/compositing, comum com NVIDIA).
  3. O processo trava antes de criar a janela.
- **Instrumento:** `scripts/linux-diag.sh` testa 5 variantes (padrão, sem
  DMA-BUF, sem compositing, X11, debug do GLib). Para cada uma grava se o
  canal responde ao ping (só responde depois do setup), se os processos do
  WebKit nasceram, o wchan das threads, o stderr, e pergunta ao usuário se a
  janela apareceu. Também registra as variáveis de snap e o processo pai do terminal.
- **Atualização:** pelo mesmo terminal do VS Code, a janela abriu depois da
  instalação do .deb. Isso enfraquece a hipótese 1 (snap). Hipótese nova: a
  abertura demora (o e2e já registrou cerca de 30 s esperando o
  xdg-desktop-portal pelo D-Bus), e o `--run` matava o app em exatos 30 s.
  Falta medir o tempo até a janela aparecer.

## Release v0.7.9 (run 40877926706): primeira com Linux
Jobs: windows ✅, linux ✅, release-windows ✅, release-linux ✅, manifest ✅.
Assets: `Colmeia_0.7.9_amd64.deb` + `.sig`, `Colmeia_0.7.9_x64-setup.exe` + `.sig`, `.msi`, `latest.json`.
O `latest.json` tem `windows-x86_64` → asset `Colmeia_0.7.9_x64-setup.exe` e
`linux-x86_64-deb` → asset `Colmeia_0.7.9_amd64.deb`, as duas com assinatura
(conferido pelo id dos assets na API).
Falta: o usuário atualizar de verdade, 0.7.8 → 0.7.9, no Linux e no Windows.
