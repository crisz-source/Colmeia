# Layout "Novo chat" e conversa como chat (estilo Claude desktop)

- **Data:** 2026-11-30
- **Status:** versão de teste aprovada pelo usuário? (aguardando)
- **Arquivos tocados:** `index.html`, `src/app.ts`, `src/chat.ts` (novo),
  `src/styles.css`, `src/icons.ts`, `src/theme.ts`, `src-tauri/src/chat.rs`
  (novo), `src-tauri/src/app.rs`, `src-tauri/src/historico.rs`,
  `src-tauri/src/lib.rs`, `tests/e2e/ui-windows.mjs`,
  `tests/e2e/fake_chat.rs` (novo), `.github/workflows/build.yml`,
  `package.json` (marked, dompurify).

## Objetivo
O usuário mandou um print de referência (um app de chat: barra lateral com
logo, New Chat, New Projects, Search, Models, Settings; no centro, uma pílula
com o modelo, "How can I help you today?" e a caixa de mensagem) e pediu o
Colmeia "assim". Também disse para tirar Models, Search e o resto, manter o
**Novo chat** e pôr os **agentes** onde ficava Models.

## O que mudou
1. **Barra lateral:** logo (quadrado claro com a colmeia), **Novo chat**
   (Ctrl+N fora dos terminais), **Agentes** (itens de navegação, sem caixa em
   volta), **Histórico** e, no rodapé, **Configurações**. A seção de conexão e
   a linha de versão saíram da barra.
2. **Tela inicial** (`#home`), por cima do grid e abaixo da barra de cima:
   - Pílula: agente escolhido ▾ (menu com Claude, os agentes e os shells),
     engrenagem (abre Configurações) e ponto verde quando o Claude Code está
     conectado ao Colmeia pelo MCP.
   - "Como posso ajudar hoje?" e a caixa de mensagem. Enter envia,
     Shift+Enter quebra a linha.
   - Aparece com o grid vazio ou pelo Novo chat. Some quando algo abre. Esc ou
     "Voltar aos painéis (N)" volta ao grid sem abrir nada.
   - O grid fica com `visibility: hidden` (não `display: none`): o dockview e
     os terminais continuam medindo e rodando atrás.
3. **Clicar num agente na barra** escolhe o agente e abre a tela inicial com o
   foco na caixa, em vez de abrir o terminal direto. Assim a primeira mensagem
   já vai junto.
4. **Mensagem inicial:** `spawn_pane` ganhou `prompt`. Para Claude, o texto
   (aparado) vira `-- <texto>` no fim dos argumentos, o mesmo caminho da tarefa
   de um agente do MCP. Também vai para `task`, que é o título no Histórico.
   O `--` evita que um texto que começa com "-" vire opção do `claude`. Shell
   e texto vazio não levam nada (envio vazio abre o agente sem mensagem). A
   restauração de sessão usa `--resume` e não reenvia a tarefa.
5. **Barra de cima:** só o botão da barra lateral, os layouts (escondidos na
   tela inicial) e o tema. Os botões Claude/shells foram para o menu da
   pílula.
6. **Configurações** (diálogo): conexão com o Claude Code (o mesmo card e os
   mesmos botões), pasta dos agentes, versão, aviso de atualização indisponível
   e o botão Licenças (o diálogo Sobre de antes).
7. **Paleta:** cinzas neutros como no print (#1e1e1e / #181818 no escuro,
   branco no claro). O âmbar fica só de destaque. As cores do terminal
   acompanham.

## Problemas encontrados
- **Pontinhos no canto superior direito na tela inicial.** Sintoma: marcas
  quase invisíveis onde ficam os botões de layout. `elementsFromPoint` só
  achava a barra de cima. Causa: os botões eram pintados na primeira pintura
  (visíveis no HTML) e o JS os escondia logo depois. O WebView2 não repintava
  aquela área, que tinha a mesma cor de fundo. Solução: `#layouts` já sai
  `hidden` do HTML, e `paintHome` mostra os botões quando há grid. Conferido:
  0 pixels fora do fundo na região.
- Heredoc com Python no Git Bash quebrou ("unexpected EOF"). As edições
  grandes foram feitas por scripts em arquivo.

## Testes
- `cargo test`: 41 passaram (1 novo:
  `mensagem_da_tela_inicial_vira_primeira_instrucao_so_do_claude`).
- `npm run build` sem erros.
- `tests/e2e/ui-windows.mjs` local (WebView2 158.0.4370.45, msedgedriver da
  mesma versão): 18/18. Testes novos ou reescritos:
  - barra lateral na ordem Novo chat → Agentes → Histórico → Configurações,
    tela inicial visível com a pílula em "Claude";
  - Configurações mostra a versão, a pasta e a conexão;
  - menu da pílula: Claude, o agente e os shells; escolher troca a pílula;
  - agente na barra: tela inicial com ele escolhido e foco na caixa; digitar
    e dar Enter abre o painel com `task` = a mensagem e limpa a caixa;
  - Novo chat com painéis abertos esconde o grid (visibility) e os layouts;
    Esc volta.
- Versão de teste aberta para o usuário numa instância isolada
  (`COLMEIA_INSTANCE=teste`, dados copiados de `%APPDATA%\Colmeia`), sem mexer
  no Colmeia instalado.

## Abordagens consideradas
- **Chat de verdade (mensagens renderizadas em HTML)** em vez de terminal:
  descartado. O Colmeia é um grid de Claude Code em terminal, e reescrever a
  conversa perderia permissões, ferramentas e `--resume`. A tela inicial só
  troca o jeito de começar.
- **Clicar no agente abre direto** (como antes): trocado por escolher + tela
  inicial, para seguir o fluxo do print (escolher o modelo e escrever). Envio
  vazio abre direto, então o atalho continua a um Enter.
- **Botões "+" e microfone** do print: não entraram. Não há anexo nem voz no
  Colmeia, e botão sem função confunde.

---

# Parte 2: conversa como chat (no lugar do terminal)

Pedido do usuário depois de ver a versão de teste: "a parte de resposta da
LLM, quero que seja na mesma pegada do Claude Code desktop... quero tipo um
chat mesmo".

## Como funciona
- **Backend (`src-tauri/src/chat.rs`):** abre o `claude` com `-p
  --input-format stream-json --output-format stream-json --verbose
  --include-partial-messages --permission-prompt-tool stdio`. Os argumentos
  do agente (plugin, permissões, prompt, `--no-chrome`, `--add-dir`) são os
  mesmos do terminal: foram extraídos para `app::claude_agent_args`, que os
  dois usam.
  - stdin: `control_request initialize`, mensagens do usuário,
    `control_response` (Permitir/Negar, com `updatedPermissions` no
    "permitir sempre") e `control_request interrupt` (parar).
  - stdout: cada linha vira o evento Tauri `chat-event`. Só os tipos que a
    interface usa saem do backend: `system`, `stream_event`, `assistant`,
    `user`, `result`, `control_request`, `control_cancel_request`.
  - `system/init` grava a sessão no Histórico (título = primeira mensagem) e
    `result` atualiza o horário. A saída do processo vira `chat-exit`, com o
    fim do stderr.
  - Os hooks não fazem nada no chat: sem `COLMEIA_PANE_ID`, o
    `colmeia hook` sai na hora. Ao fechar o app, `close_all` mata os
    processos (não ficam órfãos).
  - Comandos: `chat_start`, `chat_resume` (mensagens do transcript +
    `--resume`), `chat_send`, `chat_permission`, `chat_interrupt`,
    `chat_close` e `open_url`.
- **Histórico (`historico.rs`):** `transcript_of` + `messages` leem o
  transcript em formato de evento. Pulam metadados e subagentes, cortam
  saída de ferramenta acima de 8000 caracteres e guardam até 400 mensagens.
  Conversa do Claude sem agente fica com agente vazio e aparece como
  "Claude".
- **Interface (`src/chat.ts`):**
  - balão do usuário à direita;
  - resposta em markdown (`marked` + `DOMPurify`), escrita ao vivo pelos
    `text_delta`;
  - ferramentas em linhas recolhíveis (girando → ✓/✕, entrada e saída
    dentro) e pensamento recolhido;
  - cartão de permissão (Negar / Permitir sempre nesta sessão / Permitir),
    `AskUserQuestion` com opções e "outra resposta", e `ExitPlanMode` com o
    plano em markdown;
  - três pontinhos enquanto o Claude pensa e botão de parar;
  - links abrem no navegador do sistema (`open_url`: só http(s), sem espaço,
    aspas nem `|^<>`).
- **Integração (`app.ts`):**
  - Novo chat e os agentes da barra começam conversas novas.
  - O Histórico reabre a conversa como chat, ou vai ao painel se ela estiver
    aberta num terminal.
  - Conversas pedindo permissão entram no alerta "precisa de você", no título
    da janela e na notificação do sistema.
  - Terminais continuam para shells e para os agentes que o MCP abre
    (`wait_for_agents` depende dos hooks dos painéis).

## Problemas encontrados (causa raiz)
1. **Claude simulado ignorava as mensagens.** Sintoma: o chat ficava nos três
   pontinhos no e2e. Causa: o `serde_json` grava as chaves em ordem
   alfabética (`{"message":…,"type":"user"}`) e o fake só reconhecia linhas
   começando com `"type"`. O Claude real não depende da ordem. Solução: o
   fake procura `"type":"user"` em qualquer posição.
2. **Enter com o Claude respondendo interrompia em vez de enviar.** Sintoma: o
   texto ficava na caixa e grudava na mensagem seguinte. Causa: o envio do
   formulário seguia o modo do botão (parar). Solução: Enter sempre envia (o
   Claude enfileira) e só o clique no quadrado para (`sendOrStop`).
3. **Corrida no envio.** Sintoma: com resposta rápida, o título não mostrava
   "precisa de você" e o balão aparecia depois do cartão. Causa: `send()`
   esperava o `chat_send` voltar para desenhar o balão e marcar
   "respondendo". O pedido de permissão chegava antes e era sobrescrito.
   Solução: balão e estado antes do envio. Eventos de conversa ainda não
   registrada (antes de `chat_start` voltar) ficam guardados e são
   reaplicados em `register`.
4. **Corrida no Permitir.** Sintoma: o cartão virava "Cancelado". Causa: ele
   só era resolvido depois do `chat_permission`, e o `result` do Claude
   chegava antes e cancelava os cartões pendentes. Solução: a decisão vai
   para a tela antes do envio.
5. **DOMPurify 3.2.6 com falhas conhecidas** (`npm audit`: XSS corrigidos
   até a 3.4.16). Trocado pela 3.4.18 (de 14/11/2026). `npm audit --omit=dev`
   mostra 0.
6. "Permitir" quebrava para uma linha inteira: `.btn-accent` tem
   `width: 100%`. Corrigido com `width: auto` nos botões do cartão.

7. **"Precisa de você" sem nada para aceitar** (relatado pelo usuário na
   versão de teste, conversa com o info-ia). Evidência: no transcript, o
   PowerShell `$c = Get-Content "$env:APPDATA\Colmeia\config.json"...`
   terminou com `Tool permission request failed: AbortError: Stream closed`.
   Havia um pedido pendente, que morreu quando a janela fechou. Causa: o
   cartão entrava no meio do log, e a tela só rola sozinha quando já está no
   fim. Com o agente despejando dezenas de linhas de ferramenta, o cartão
   ficava fora da área visível enquanto a notificação avisava. Solução, como
   no Claude desktop: pedidos pendentes ficam numa **doca presa acima da
   caixa de mensagem** (`#chat-dock`). Depois da decisão, viram a linha
   "✓ Permitido…" no log. Junto: `control_cancel_request` (o Claude Code
   desistindo do pedido) tira o cartão da doca e, sem outro pendente, sai de
   "precisa de você". Hipótese descartada com teste no protocolo: o Claude
   Code cancelar sozinho um pedido de Write fora da pasta (esperou os 8 s).
   Testes novos: cartão na doca, acima da caixa e visível com o log rolado
   para o topo; pedido cancelado some e tira o "precisa" do título.

## Testes
- `cargo test`: 45 passaram (novos: linhas do protocolo, argumentos do modo
  chat, mensagens do transcript e validação de link).
- `tests/e2e/fake_chat.rs`: Claude simulado em stream-json (resposta em
  pedaços com markdown, pedido de permissão Bash e respeito a
  allow/deny). Entrou no CI (`build.yml`: `rustc` + `FAKE_CHAT`).
- `tests/e2e/ui-windows.mjs`: 23/23 local (24/24 com a parte 3). Novos testes do chat:
  - balão, resposta ao vivo em markdown e linha no Histórico;
  - segunda mensagem na mesma conversa;
  - HTML perigoso na resposta não executa (`onerror`, `<script>`,
    `javascript:`);
  - cartão de permissão, com "precisa de você" no título e no alerta;
    Permitir executa, a saída fica na linha da ferramenta e o balão vem
    antes do cartão;
  - Negar marca ✕ e o Claude não executa;
  - conversa nova a partir do agente da barra;
  - Novo chat, Esc e volta pela linha do Histórico;
  - sessão guardada reabre como chat com as mensagens do transcript e
    continua com `--resume`.
- **Claude real** (`claude` 2.1.333, instância isolada):
  - pergunta curta voltou em markdown (`<strong>Brasília</strong>`);
  - `echo` (liberado pelas regras do usuário) rodou sem cartão e apareceu
    como ✓;
  - Write fora da pasta abriu o cartão; Permitir criou o arquivo (apagado
    depois do teste);
  - a conversa entrou no Histórico.

## Abordagens consideradas
- **Interpretar a tela do terminal (xterm) e redesenhar como chat:** frágil
  (depende do layout do TUI). O stream-json é o protocolo oficial do Agent
  SDK.
- **Agent SDK em Node dentro do app:** exigiria um runtime Node junto com o
  app Tauri. O CLI com stream-json é o mesmo protocolo, sem dependência
  nova.
- **Chat também para os agentes do MCP:** fica para depois. O
  `wait_for_agents` e o relatório dependem dos hooks e do status dos painéis.

---

# Parte 3: "/" com comandos e skills (2026-12-01)

Pedido: ao digitar "/", mostrar todas as skills, com autocomplete ("/les"
mostra as que começam assim).

## Como funciona
- **Lista oficial:** a resposta do `initialize` do protocolo stream-json traz
  `commands` (nome, descrição, `argumentHint`, `builtin`): skills do usuário,
  do plugin do agente (`agentes-usuario:lesson`) e comandos embutidos.
  Medido: cerca de 1 s e 71 comandos, sem chamar o modelo (não gasta cota).
- **Backend:** `Chats::commands(agent, cwd)` abre o `claude` do modo chat
  (mesmo `chat_process` da conversa), manda só o `initialize`, lê a
  resposta e fecha. Timeout de 25 s, cache de 2 minutos por agente.
  `commands_from_init` normaliza a lista e põe skills antes dos embutidos,
  em ordem alfabética. Comando Tauri `chat_commands` (em `spawn_blocking`).
- **Interface (`src/slash.ts`):**
  - o menu abre acima da caixa quando o texto até o cursor é `/palavra`
    (começo da caixa, sem espaço);
  - filtra pelo começo do nome ou da parte depois de `plugin:`;
  - ↑/↓ navegam, Enter/Tab completam (`/nome `, mantendo o resto), Esc fecha
    e o clique completa;
  - sem combinação, avisa "Nenhum comando começa com /x" e o Enter segue para
    o envio;
  - skills têm a marca SKILL.
- **Execução:** o texto "/comando args" vai como mensagem normal. Testado no
  protocolo: `/cost` voltou com a saída do comando, sem passar pelo modelo.

## Problema encontrado
- **Menu fechava logo depois de abrir** (e2e). Causa: o `blur` fechava o menu
  120 ms depois sem olhar se o foco já tinha voltado. O `clear` do teste
  (e um clique rápido de volta na caixa) reabria o menu e o fechamento
  atrasado o derrubava. Solução: só fecha se a caixa continuar sem foco.

## Testes
- `cargo test`: 46 (novo: `lista_de_comandos_do_initialize`).
- e2e 24/24. Novo: "/" lista os 5 comandos do Claude simulado (skills
  primeiro), "/les" filtra 2 (inclui `meus-agentes:lesson-plan`), ↓ + Tab
  completa, "/xyz" avisa, Esc fecha, Enter com o menu completa sem enviar, e
  "oi /les" não abre o menu.
- Real (agente professor): "/" listou 38 skills (as 22 do plugin primeiro)
  + embutidos em 1,1 s; "/les" deixou `/agentes-usuario:lesson` e
  `/lesson`.

