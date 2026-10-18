# Interface nova: duas barras, barra de ferramentas, "+" nas abas, tema claro e notificação

- **Data:** 2026-10-18
- **Status:** concluído (e2e do Linux não rodado: ver "Não coberto")
- **Arquivos tocados:** `index.html`, `src/app.ts`, `src/workspace.ts`, `src/pane.ts`,
  `src/main.ts`, `src/icons.ts`, `src/styles.css`, `src/theme.ts` (novo),
  `src/notify.ts` (novo), `src-tauri/Cargo.toml`, `src-tauri/src/lib.rs`,
  `src-tauri/capabilities/default.json`, `package.json`, `package-lock.json`,
  `Cargo.lock`, `THIRD_PARTY_NOTICES.txt`, `scripts/third-party.mjs`,
  `tests/e2e/colmeia.mjs`, `docs/MANUAL.md`, `docs/MANUAL.pdf`, `docs/WINDOWS.md`,
  `README.md`, `excalidraw/17-interface-nova.excalidraw`,
  `excalidraw/gerar_17_interface_nova.py`, `excalidraw/README.md`

## Objetivo

Pedido do usuário, depois de uma rodada de sugestões de interface:

1. Projetos (escolher a pasta e a árvore) na **direita**.
2. Remover a seção **Central** ("Enviar a todos os painéis").
3. "Novo grid de 1×1": o botão 1 já era 1×1. Entendido como o que faltava,
   **1×2 (dois lado a lado)**; o 1×1 ganhou nome e ícone iguais aos outros.
   Suposição declarada ao usuário.
4. **Tema claro.**
5. **Notificação** quando um agente precisa de você.
6. Sugestão 4 aceita: barra lateral menos longa (juntar Shell + Abrir,
   Layout para fora da barra, seções recolhíveis).
7. **Esconder as barras laterais.**
8. **"+" depois das abas**, como no navegador.

## Plano executado

1. `index.html` em três colunas: barra esquerda (Cluster, Operação, Novo
   terminal, Agentes, rodapé), `.main` (barra de ferramentas + grid), barra
   direita (Projetos + árvore).
2. Shell + Abrir viraram **Novo terminal** (`#launch`): Claude e cada shell,
   gerados em `renderLaunch()`. O marcado é o que os layouts e o "+" abrem.
3. Barra de ferramentas: esconder barra esquerda/direita (`aria-pressed`,
   salvo em `prefs`), layouts `data-layout="LxC"` (1×1, 1×2, 2×2, 3×3, 4×4;
   `icons.grid(linhas, colunas)`), botão de tema.
4. Seções da esquerda recolhem pelo título (`.h-title`, `data-fold`, lista
   salva em `prefs` como `folded`).
5. "+" das abas: `createLeftHeaderActionComponent` do dockview (o contêiner
   fica logo depois das abas). `onNewTab(group)` → `openPanes(1, group)` →
   `workspace.add(view, group)` → `addPanel` com `position: { referenceGroup }`
   (aba no mesmo grupo). Não há disputa com o evento `pane-created`: só os
   agentes do MCP o emitem (`agents.rs:220`), não o `spawn_pane`.
6. Central removida: HTML, `wireBroadcast`, `Workspace.broadcast`. O
   `send_line` do backend fica (o MCP usa, `agents.rs:67`).
7. Tema: `src/theme.ts`. Cores fixas do CSS viraram tokens; `:root[data-theme="light"]`
   redefine. Preferência em `localStorage` (`colmeia.theme`); sem ela, segue
   `prefers-color-scheme`. Aplica no xterm (`terminalTheme()`, com paleta ANSI
   própria no claro, porque amarelo e branco padrão somem no fundo claro), no
   dockview (as variáveis `--dv-*` já apontavam para os tokens), na barra de
   título nativa (`setTheme`) e nas janelas destacadas (evento Tauri
   `colmeia-theme`). `initTheme()` roda em `main.ts` antes de montar a tela.
8. Notificação: `src/notify.ts` (`Notifier`). Na transição de um Claude para
   `needs_you`: título da janela com o contador (sempre) e, com a janela sem
   foco, `requestUserAttention(Critical)` + notificação do sistema. Avisos
   num intervalo de 1,2 s viram uma notificação só (vários diálogos de
   confiança ao restaurar). Plugin `tauri-plugin-notification` **2.5.1**
   (Rust e npm), a última 2.x com mais de duas semanas (a 2.7.0 é de
   14/10). Permissões novas: `core:window:allow-set-title`,
   `allow-set-theme`, `allow-request-user-attention`, `notification:default`.
9. e2e do Linux ajustado, manual/README/WINDOWS atualizados, PDF do manual e
   THIRD_PARTY_NOTICES regenerados.

## Problemas encontrados

### 1. Teste dizia que o terminal não mudava de tema
- **Sintoma:** `tema claro e escuro` falhou: `term: "rgb(0, 0, 0)"` nos dois temas.
- **Causa raiz:** o teste lia o fundo de `.xterm-viewport`, que no xterm 6 não
  carrega a cor do tema. O terminal mudava, sim.
- **Como cheguei nela:** o print do momento da falha mostrava o terminal claro.
- **Solução:** o teste lê a cor do texto (`.xterm-rows`) e o primeiro fundo
  pintado dentro do `.xterm`: escuro `rgb(20, 17, 13)` / texto `rgb(236, 228, 214)`
  → claro `rgb(255, 253, 249)` / texto `rgb(42, 35, 27)`.
- **Prevenção:** o teste agora mede o que o xterm pinta de fato.

### 2. A notificação "não aparecia" (eram dois problemas do teste)
- **Sintoma:** o print da área de trabalho não mostrava notificação nenhuma; o
  título "Colmeia — 1 precisa de você" estava certo.
- **Hipóteses, em ordem:** (a) script do plugin não injetado; (b) permissão
  negada, e o meu `if (!granted) return` desistia calado; (c) o Windows
  descartando a notificação; (d) a captura não pegava a notificação.
- **Como cheguei:** a sonda (`probe-notify.mjs`, no scratchpad) chamou o plugin
  direto: `Notification.permission = "granted"`, `window.Notification`
  sobrescrito pelo plugin, `is_permission_granted = true`, `notify` sem erro.
  (a), (b) e (c) caíram. O print tinha **1536×960**, mas a tela é
  **1920×1200** (escala 125%): o PowerShell sem DPI-awareness capturava só o
  pedaço de cima à esquerda, e a notificação fica no canto de baixo à
  direita. Com `SetProcessDPIAware()` a sonda mostrou "Colmeia (sonda)".
- **Segundo problema:** com a captura certa, a notificação do fluxo real
  ainda não apareceu. O clique do WebDriver em "Claude" devolvia o foco à
  janela principal, e com foco o `Notifier` corretamente não notifica (a
  badge e a lista de Agentes já avisam). Com `.click()` de DOM, que não mexe
  no foco, apareceu **"Um agente precisa de você · Claude · ~: confiar na
  pasta?"**. O teste agora **falha se a janela estiver com foco** nesse ponto,
  para não passar sem exercitar a notificação.
- **Correção no produto que a investigação expôs:** permissão negada agora
  avisa no rodapé ("Notificações do Colmeia bloqueadas: libere em
  Configurações do Windows > Sistema > Notificações") em vez de sair calada.

### 3. `scripts/third-party.mjs` falhava no Windows com `spawnSync cargo ENOENT`
- **Sintoma:** `Error: spawnSync cargo ENOENT`, mas o `cargo` está no PATH.
- **Causa raiz:** `new URL("..", import.meta.url).pathname` dá `/C:/Colmeia/`
  no Windows. Esse `cwd` não existe, e o Node reporta o `cwd` inválido como
  ENOENT do executável. O script só tinha rodado no Linux.
- **Solução:** `fileURLToPath(new URL("..", import.meta.url))`, que dá o
  caminho certo nos dois sistemas. Regenerado: 287 → 333 crates (o
  `notify-rust` e o que ele traz, todos MIT/Apache), 5 → 6 pacotes npm.
- **Prevenção:** comentário no script explicando por que não usar `.pathname`.

### 4. `JSON.parse` das seções recolhidas podia derrubar a inicialização
- **Sintoma (achado na revisão, antes de acontecer):** um valor estragado em
  `colmeia.folded` lançaria exceção no `runMain` e a tela não montaria.
- **Causa raiz:** leitura de preferência sem proteção, contra a regra do
  próprio `prefs` ("perder isso não quebra nada").
- **Solução:** `try/catch` + aceitar só array de strings; estragado = tudo aberto.
- **Prevenção:** teste "preferência de seções corrompida não quebra a abertura".

## Testes feitos

Ambiente: Windows 11, WebView2 155.0.4283.62, binário de debug + Vite.
Instância **isolada** (`COLMEIA_INSTANCE=uitest`, `COLMEIA_DATA_DIR` e
`WEBVIEW2_USER_DATA_FOLDER` temporários): não tocou no Colmeia instalado
que estava aberto (PIDs 4584, 22076, 30264, os mesmos antes e depois) nem
nas preferências dele. WebDriver: `tauri-driver` 2.1.0 + `msedgedriver`
155.0.4283.62, os dois instalados só no scratchpad. Claude falso
(`fake_trust.exe`, 15 linhas de Rust) mostra o diálogo de confiança, e o
Colmeia marca o painel como "precisa de você".

| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Tipos | `npx tsc --noEmit` | ✅ sem erro |
| 2 | Build de produção | `npm run build` | ✅ `built in 156ms` |
| 3 | Backend com o plugin | `cargo build -p colmeia` | ✅ `Finished dev profile` |
| 4 | Clippy | `cargo clippy -p colmeia --all-targets` | ⚠️ 2 avisos em `k8s.rs:688` e `:1103`, que **já existiam** (mesma contagem com as mudanças no stash) |
| 5 | e2e do Linux (sintaxe) | `node --check tests/e2e/colmeia.mjs` | ✅ (execução: ver "Não coberto") |
| 6 | Interface, 11 verificações | `node ui-test.mjs <scratchpad> target/debug/colmeia.exe` | ✅ 11/11 |

**Saída relevante (última rodada):**
```
✅ três colunas: operação à esquerda, projetos à direita, sem Central — esq 236px | centro 712px | dir 252px
✅ Novo terminal junta Claude e os shells — claude:Claude, shell:powershell, shell:cmd, shell:git bash
✅ layouts: 1×1, 1×2, 2×2, 3×3, 4×4 — 1x1/1 1x2/2 2x2/4 3x3/9 4x4/16
✅ 1×2 abre dois terminais lado a lado — grupos [esq, topo, larg, abas] [[236,36,356,1],[592,36,356,1]]
✅ "+" ao lado das abas abre uma aba nova no mesmo grupo — dica "Nova aba: powershell"; grupos [[236,36,356,2],[592,36,356,1]]
✅ esconder e mostrar as barras laterais — grid 712px → 1200px sem as barras
✅ seção recolhe pelo título e lembra depois de recarregar
✅ tema claro e escuro: página, abas e terminal — dark … → light …; lembrado após recarregar
✅ preferência de seções corrompida não quebra a abertura — app abriu, todas as seções abertas
✅ estado vazio no tema claro
✅ precisa de você: título da janela e notificação com a janela sem foco — janela principal com foco=false; título "Colmeia — 1 precisa de você"
tudo passou
```
Prints conferidos: escuro com 1×2 e aba nova, sem barras, claro com
terminais, claro vazio, e o recorte da área de trabalho com a notificação
"Um agente precisa de você / Claude · ~: confiar na pasta?".

**Não coberto:**
- **e2e do Linux** (`scripts/e2e-webdriver.sh`): precisa de Xvfb/WebKitWebDriver;
  só a sintaxe foi checada. Os testes de "Enviar a todos" viraram
  `sendLineToAll` (chama `send_line` direto) e os seletores mudaram
  (`#launch [data-kind=shell]`, `#layouts [data-layout="2x2"]`). Rodar no
  Linux: `scripts/e2e-webdriver.sh`.
- **Notificação no app instalado:** testado no binário de debug, onde o
  Windows mostra a origem como "Windows PowerShell" (o plugin só usa o
  identificador `dev.colmeia.app` fora de `target\debug|release`). Conferir
  o nome "Colmeia" depois de `npm run tauri build` e instalar.
- **Ícone piscando na barra de tarefas:** a chamada roda sem erro, mas não
  há verificação automática do pisca-pisca; no recorte o ícone aparece
  destacado.

## Abordagens consideradas

| Abordagem | Decisão | Motivo |
|---|---|---|
| `tauri-plugin-notification` 2.5.1 | ✅ adotada | Plugin oficial, permissão por capability, funciona com a janela minimizada |
| Notification API do WebView2 sem plugin | ❌ | Permissão própria do WebView2 e comportamento incerto no Tauri; o plugin já sobrescreve `window.Notification` |
| Notificar do backend (Rust, onde o status muda) | ❌ | O front já recebe cada `pane-status` e sabe se a janela tem foco; no Rust seria duplicar o estado de foco |
| Notificar também com a janela em foco | ❌ | Barulho: a badge e a lista de Agentes já avisam quem está olhando |
| Clicar na notificação leva ao painel | ❌ (não existe) | O plugin não tem ação de clique no desktop; documentado no manual ("use **Ir**") |
| Tema só por `@media (prefers-color-scheme)` em CSS | ❌ | O botão precisa fixar um tema contra o do sistema; o atributo `data-theme` resolvido em JS cobre os dois casos e o xterm |
| Trocar `themeDark` → `themeLight` do dockview | ❌ | Desnecessário: as variáveis `--dv-*` já apontam para os tokens, que mudam com o tema |
| "+" abre sempre um Claude | ❌ | Abre o último tipo escolhido, como os layouts; a dica mostra qual ("Nova aba: powershell") |
| Novo terminal como botão com menu (▾) | ❌ | Lista com um clique por item é mais rápida e manteve os seletores `data-kind` |
| Tirar também o `send_line` do backend | ❌ | O MCP usa (`send_to_agent`); só a interface "Enviar a todos" saiu |
| `msedgedriver` + `tauri-driver` no PATH do usuário | ❌ | Instalados só no scratchpad (`cargo install --root`), sem mexer no ambiente |

## Estado final

- Tela em três colunas; barras escondíveis pelos botões das pontas da barra
  de ferramentas; seções da esquerda recolhíveis; tudo lembrado entre aberturas.
- Layouts 1×1, 1×2, 2×2, 3×3, 4×4; "+" depois das abas de cada grupo.
- Tema claro/escuro (☀/☾), seguindo o Windows até ser escolhido.
- "Precisa de você": contador no título e, sem foco, notificação + ícone piscando.
- Diagrama: `excalidraw/17-interface-nova.excalidraw`
  (`python -I excalidraw/gerar_17_interface_nova.py excalidraw/17-interface-nova.excalidraw`).

## Release v0.4.0 (mesmo dia)

Pedido: "coloque como produção, quero usar". Mesmo processo da v0.2.0–v0.3.1
(`2026-10-16-release-github.md`):

1. Versão 0.3.1 → 0.4.0 em `Cargo.toml` (workspace), `src-tauri/tauri.conf.json`,
   `package.json`, `package-lock.json`, `docs/ARQUITETURA.md` (exemplo do
   `serverInfo`), `docs/WINDOWS.md` (nome do instalador). O roteiro
   `testar_oque_foi_feito_em_17-10-2026.md` fica com 0.3.1: é registro datado.
2. `cargo test --workspace`: **129 passaram, 0 falharam**.
3. `npx tauri build`: `Colmeia_0.4.0_x64-setup.exe` (1.97 MiB) e
   `Colmeia_0.4.0_x64_en-US.msi` (3.36 MiB); `target\release\colmeia.exe --version`
   → `colmeia 0.4.0`.
4. Roteiro de interface contra o **binário de release** (frontend embutido,
   sem Vite): **11/11**.
5. Commit, tag `v0.4.0`, push e release no GitHub com os dois instaladores.

Release: https://github.com/crisz-source/Colmeia/releases/tag/v0.4.0
(`isDraft=false`). sha256: setup `93cd045d…2060`, msi `4d33c1c0…4076`.

### Instalação

A sessão do Claude que fez esta tarefa roda dentro do Colmeia (pai
`colmeia.exe` 4584), e outra sessão do Claude, fora dele, tem um
`colmeia.exe mcp` aberto. Script `instalar-0.4.0.ps1` (scratchpad da
sessão), disparado por `Win32_Process.Create` (pai `WmiPrvSE.exe`, fora da
árvore do Colmeia). Ele confere o sha256 do instalador, **espera o usuário
fechar o Colmeia** (só a janela, não os `mcp`), abre o instalador com
janela, confere a versão e reabre o Colmeia. Log: `instalar-0.4.0.log` ao
lado do script. O instalado era **0.3.0** (a 0.3.1 não chegou a ser instalada).

**Problema evitado no teste do script:** `$v = & colmeia.exe --version` no
PowerShell volta **vazio** (testado com o 0.3.0 instalado). O `colmeia.exe`
de release é app de janela e o PowerShell não recebe a saída dele, então o
script daria erro depois de instalar e não reabriria o app. A versão passou a
ser lida por `(Get-Item colmeia.exe).VersionInfo.ProductVersion` (testado:
instalado `0.3.0`, release novo `0.4.0`).

**Resultado:** instalado `0.4.0` (VersionInfo), Colmeia aberto às 03:59:34
pelo próprio instalador.

**Defeito do script (sem dano):** o log parou em "abrindo o instalador" e o
script continuou vivo. Causa: no PowerShell 5.1, `Start-Process -Wait`
espera também os descendentes do processo, e o instalador abre o Colmeia no
fim. O script ficaria esperando até o usuário fechar o Colmeia e então o
reabriria. Encerrado à mão (PID 30504, conferido pela linha de comando).
Para o próximo script de instalação: `$p = Start-Process -PassThru` +
`$p.WaitForExit()`, que espera só o instalador, e não reabrir o app se ele
já estiver aberto.

## Pendências

- [ ] Rodar o e2e no Linux (`scripts/e2e-webdriver.sh`).
- [ ] Conferir no app **instalado** que a notificação sai com o nome Colmeia.
- [ ] Claude Code tem tema próprio: no tema claro do Colmeia, `/theme` → light
      dentro do Claude deixa as cores dele coerentes com o terminal claro.
- [ ] (Opcional) Levar o roteiro `ui-test.mjs` para `tests/e2e/` como e2e do
      Windows; hoje ele está só no scratchpad desta sessão.
