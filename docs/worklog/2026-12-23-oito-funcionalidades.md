# Oito funcionalidades do chat, dos painéis e do MCP

- **Data:** 2026-12-23
- **Status:** feito e testado, sem commit; versão de teste aberta, aguardando
  a aprovação do usuário para publicar

## Objetivo
Pedido do usuário, a partir da análise do Colmeia 0.9.1:

1. Escolher a pasta do chat e do painel, com lista de pastas recentes.
2. Botão para encerrar a conversa (e parar de deixar processos `claude` abertos).
3. Escolher modelo e modo de permissão na caixa de mensagem.
4. Mostrar custo, tokens e duração por conversa.
5. Notificar quando uma conversa termina em segundo plano.
6. Abrir uma conversa do chat no terminal, e o caminho inverso.
7. Exportar a conversa em Markdown.
8. O MCP abre o Colmeia sozinho quando ele está fechado.

## Antes (causa de cada item)
- `state.home` vinha de `default_cwd` (pasta do usuário) e nada o trocava:
  todo chat e painel abria em `C:\Users\<usuário>`.
- `chat_close` existia no backend e o front nunca o chamava. Cada "Novo chat"
  deixava o `claude` anterior vivo até fechar o app, e clicar numa conversa do
  Histórico abria um `claude --resume` só para mostrar as mensagens antigas.
- Modelo e modo: o `claude` sempre abria com os padrões do usuário.
- O evento `result` (custo, uso, duração) chegava e era ignorado.
- O chat só notificava em "precisa de você".
- `resume_history` (abrir sessão no terminal) existia no backend sem uso na
  interface; não havia caminho do terminal para o chat.
- O MCP respondia "O Colmeia não está aberto" e parava.

## Protocolo conferido no `claude` real (2.1.345)
- `total_cost_usd` do `result` é **acumulado no processo** (0,0531 → 0,0846 na
  2ª resposta); `usage` é da resposta. Custo da resposta = diferença entre dois
  `result` seguidos; ao reabrir o processo a conta recomeça.
- `control_request` `set_model` (`model` ausente = padrão) e
  `set_permission_mode` funcionam no meio da conversa; o `system/init` da
  resposta seguinte traz `model` e `permissionMode` novos.
- Modos aceitos: `default`, `plan`, `acceptEdits`, `auto`, `dontAsk`,
  `bypassPermissions` (modo inválido volta `error_code: invalid_mode`).

## Plano
1. **Pasta:** chip de pasta na caixa de mensagem (recentes + "Escolher
   pasta…"), guardada nas preferências; recentes que não existem mais somem
   (`dirs_exist`). Vale para o chat novo, os layouts e o "+" das abas. Numa
   conversa aberta mostra a pasta dela, sem trocar.
2. **Encerrar e vazamento:** botão Encerrar (fecha o processo sem aviso de
   erro). Conversa do Histórico abre lendo só o transcript (`chat_transcript`),
   e o `claude --resume` só abre no primeiro envio. Conversa parada há 10 min
   fora da tela tem o processo fechado (volta sozinha no próximo envio).
   `close` passa a esperar o processo sair.
3. **Modelo e modo:** chips Modelo (Padrão, Opus, Sonnet, Haiku) e Modo
   (Padrão, Plano, Aceitar edições, Automático). Conversa nova: `--model` e
   `--permission-mode`; conversa aberta: `set_model`/`set_permission_mode`. O
   `system/init` atualiza os chips (ex.: aprovar o plano sai do modo plano).
   Backend valida os valores. Painéis novos também recebem os dois.
4. **Custo:** linha discreta depois de cada resposta (duração, tokens,
   custo estimado) e total da conversa ao lado da pílula.
5. **Notificação:** resposta terminada numa conversa fora da tela ou com a
   janela sem foco: notificação do sistema (sem foco) ou aviso no rodapé.
6. **Chat ↔ terminal:** botão "Abrir no terminal" na conversa (fecha o chat e
   usa `resume_history`); botão na aba do Claude "Abrir como chat"
   (`pane_to_chat`: grava no Histórico, fecha o painel, abre o chat).
7. **Exportar:** botão Exportar → "Salvar como" → Markdown gerado do
   transcript no backend (`chat_export`).
8. **MCP:** sem Colmeia aberto, o `colmeia mcp` abre o próprio executável
   destacado e espera o canal responder (até 30 s).

## O que mudou (arquivos)
- `src-tauri/src/chat.rs`: `model`/`permission_mode` no `StartRequest`,
  `check_choices` (modelo sem `-` inicial e só `[A-Za-z0-9.-_[]]`; modos
  `default|plan|acceptEdits|auto`), `choice_args`, `set_choices`
  (`set_model`/`set_permission_mode`), `close` espera o processo sair.
- `src-tauri/src/lib.rs`: comandos `chat_transcript`, `chat_set`,
  `chat_export`, `pane_to_chat`, `dirs_exist`; `chat_resume` só abre o
  processo (sem mensagens); `chat_start`/`spawn_pane` recebem modelo e modo;
  `spawn_pane` recusa pasta que não existe; `chat_close` assíncrono.
- `src-tauri/src/historico.rs`: `markdown()` (exportação).
- `src-tauri/src/mcp.rs`: `launch_app` + `open_endpoint`.
- `src-tauri/capabilities/default.json`: `dialog:allow-save`.
- `src/chat.ts`: conversa sem processo (id 0, estado `exited`, reabre no
  envio), `close`/`drop`/`setChoices`/varredura de 10 min, linha de custo,
  `init` atualiza modelo e modo, encerramento pedido sem aviso de erro.
- `src/app.ts`: chips (pasta, modelo, modo) com menu acima da caixa,
  ferramentas da conversa na pílula, aviso de resposta terminada, aba → chat.
- `src/workspace.ts` (botão de balão na aba do Claude), `src/notify.ts`
  (`done`), `src/icons.ts`, `src/styles.css`, `index.html` (dica da caixa
  desceu para baixo dela; a linha da caixa ficou com os chips).
- Testes: `tests/e2e/fake_chat.rs` (modelo/modo, custo acumulado, pasta,
  transcript em `CLAUDE_CONFIG_DIR`, resposta demorada),
  `tests/e2e/ui-windows.mjs` (9 testes novos).
- Docs: `README.md` (Usar o Colmeia), `docs/ARQUITETURA.md` (MCP).

## Decisões
- `bypassPermissions` e `dontAsk` ficam fora do chip de modo: um clique não
  deve desligar todas as permissões. O backend recusa os dois.
- Modelo e modo escolhidos valem para as conversas novas (ficam salvos); o
  modo que o Claude Code informa no `init` vale só para a conversa dele.
- Conversa encerrada continua no Histórico; "Encerrar" volta ao Novo chat.
- O custo é o `total_cost_usd` do Claude Code (preço de API). O texto avisa
  que na assinatura Pro/Max não é cobrado à parte.
- Painel → chat só com a sessão já conhecida (o hook já mandou o id);
  painel trabalhando não vai para o chat.
- Restaurar a sessão não guarda o modelo dos painéis (só o modo, que já era
  salvo).

## Testes
- `cargo test --workspace`: 53 + 17 + 5 + 2 passaram (5 novos: escolhas e
  argumentos, linhas de controle, Markdown). `cargo clippy`: só o aviso
  antigo do `colmeia-core`. `tsc --noEmit`: sem erros.
- e2e `ui-windows.mjs` (WebView2 159.0.4402.78, msedgedriver 159.0.4402.78):
  **tudo passou**, com os novos:
  - pasta: recentes que sumiram saem; o Claude respondeu de `…\projeto-x`;
  - modelo/modo: nova sonnet/plan → no meio haiku/acceptEdits → padrão;
  - custo: `1,5 s · 1,3 mil tokens · US$ 0,013` ×3; total `US$ 0,038 · 3,8 mil tokens`;
  - encerrar: processos 6 → 5; abrir do Histórico continua 5 (3 balões);
    enviar volta a 6;
  - aviso: "Claude terminou: qual modelo?" com a conversa fora da tela;
  - exportar: Markdown com as 5 trocas;
  - chat → terminal (`--resume <sessão>` na linha de comando do painel) →
    chat de novo com 5 balões;
  - painel com `--model sonnet --permission-mode plan`; recusados
    `--dangerously-skip-permissions`, `bypassPermissions` e pasta inexistente.
  - 1ª rodada: 3 falhas do próprio teste (a pílula tinha ficado no agente
    k8s-auditor do teste anterior, e o resto caiu em cascata). Corrigido o
    teste; o app estava certo.
- Real, `claude` 2.1.345, instância de teste:
  - chat Haiku: `1,2 s · 29 mil tokens · US$ 0,006`, em uso
    `claude-haiku-5-5`; trocado para Sonnet + Plano no meio: em uso
    `claude-sonnet-5-5`, modo Plano; total `US$ 0,092 · 67 mil tokens`;
    Markdown exportado certo; Encerrar: `claude.exe` 10 → 9;
  - MCP com o app fechado: `colmeia mcp` abriu o app e respondeu
    `available_agents` em 1,0 s; o app ficou aberto depois do MCP sair;
  - `claude -p` com o MCP de teste e o app fechado: "Vieram 11 agentes", e
    o app continuou aberto depois que o `claude` saiu.

## Pendente
- Aprovação do usuário na versão de teste; depois, versão 0.10.0 e release.
- Não testado: notificação do Windows com a janela sem foco (o caminho do
  aviso no rodapé foi testado; o envio usa a mesma função das notificações
  de "precisa de você") e o Linux (CI cobre a compilação e o e2e de lá).
