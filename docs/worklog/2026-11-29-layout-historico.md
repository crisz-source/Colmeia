# Layout novo: Meus agentes e Histórico à esquerda, sem a barra da direita

- **Data:** 2026-11-29
- **Status:** concluído
- **Arquivos tocados:** `index.html`, `src/app.ts`, `src/styles.css`,
  `src-tauri/src/historico.rs` (novo), `src-tauri/src/app.rs`,
  `src-tauri/src/lib.rs`, `src-tauri/src/hook_cli.rs`, `tests/e2e/ui-windows.mjs`,
  `tests/e2e/colmeia.mjs`, `scripts/e2e-webdriver.sh`, `README.md`,
  `docs/MANUAL.md`, `docs/WINDOWS.md`. Removidos: `src/projects.ts`,
  `src/explorer.ts`, `src-tauri/src/explorer.rs`.

## Objetivo
Pedido do usuário, com um print de referência: tirar a barra da direita
(projetos e árvore de arquivos) e deixar na esquerda os agentes em cima e,
embaixo, um histórico das sessões de cada agente usado.

## O que mudou
1. **Barra da direita removida** com o código que só servia a ela: `Projects`,
   `Explorer`, os comandos `list_dir` e `open_in_editor` e o botão que a
   escondia. Sem projeto ativo, terminais e agentes abrem na pasta pessoal;
   uma sessão retomada pelo Histórico abre na pasta onde aconteceu.
2. **Barra da esquerda:** alerta *precisa de você*, **Meus agentes** (até 40%
   da altura, rola por dentro) e **Histórico** (o resto da barra, rola por
   dentro). A seção **Agentes** saiu: o resumo ("0 de 3 concluídos · 1 precisa
   de você") fica embaixo do título do Histórico e o estado de cada sessão
   aberta é o ponto de status na linha dela.
3. **Novo terminal** foi para a barra de cima, como botões (Claude e cada
   shell), com o mesmo `#launch` e a mesma regra do marcado.
4. **Histórico** (`historico.rs`, arquivo `historico.json` na pasta de dados):
   - Entra só sessão de agente de Meus agentes. O registro acontece quando o
     hook traz um `session_id` novo para o painel, ou quando um agente abre
     com `--resume`.
   - `UserPromptSubmit` e `Stop` atualizam o horário, e o caminho do
     transcript vem do hook (`transcript_path` entrou na lista de campos
     repassados).
   - O título é a primeira mensagem do usuário, lida do transcript local. Pula
     metadados, comandos `<...>` e respostas de ferramenta, e é guardado depois
     de achado. Para agentes do MCP, a tarefa é o título.
   - O texto do prompt continua sem passar pelo hook.
   - Guarda as 200 mais recentes.
   - Comandos: `agent_history`, `resume_history` (foca o painel se a sessão
     está aberta; senão abre com `--resume` na pasta original) e
     `forget_history`. Evento `history-changed` para a interface reler.

## Testes
- `cargo test`: 40 passaram, 3 deles novos em `historico.rs`.
- `npm run build` sem erros.
- `tests/e2e/ui-windows.mjs` local (WebView2 158, msedgedriver da mesma
  versão): tudo passou.
  - Novos: duas colunas sem barra da direita, Histórico com o título vindo do
    transcript semeado ("Audite os namespaces de HML · 3h") e clique que
    retoma o agente.
  - O teste de "precisa de você" falhou uma vez porque a janela recuperou o
    foco com a máquina em uso, e passou na repetição.
- `tests/e2e/colmeia.mjs` (Linux): seletores ajustados; o teste do
  explorador saiu. Não rodado aqui; roda no CI.
