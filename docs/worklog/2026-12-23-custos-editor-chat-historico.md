# Painel de custos, editor de agentes, código, diff, subagentes e Histórico

- **Data:** 2026-12-23
- **Status:** feito, testado, aprovado pelo usuário e publicado como 0.10.0
- **Base:** em cima das 8 funcionalidades do mesmo dia
  (`2026-12-23-oito-funcionalidades.md`), ainda sem commit.

## Objetivo
Pedido do usuário, da lista de ideias:

1. Painel de custos (por dia, agente e modelo).
2. Editor de agentes no app.
3. Blocos de código com copiar e realce de sintaxe.
4. Diff colorido nas edições.
5. Subagentes visíveis no chat.
6. Histórico com busca, renomear, fixar e grupos por data.

Pedidos durante o trabalho:

7. Favoritar conversas no Histórico (virou o "fixar" do item 6, com estrela e grupo Favoritas).
8. Clicar na notificação de "agente esperando" levar direto a ele.

## Antes
- O custo de cada resposta só aparecia na tela; nada era guardado.
- Agentes só podiam ser editados fora do app. Já houve edição na subpasta
  errada (ver memória do projeto).
- Código no chat: `<pre>` simples, sem copiar nem cores.
- Permissão de Edit mostrava `- antigo` / `+ novo` em texto puro.
- Eventos do subagente (`parent_tool_use_id`) eram descartados.
- Histórico: lista plana, sem busca, sem renomear, sem fixar.

## Protocolo do subagente conferido no `claude` real (2.1.345)
Chamada `Agent` com um subagente que usa Glob:
- `assistant`/`user` com `parent_tool_use_id` = id da chamada `Agent`: o
  pedido do subagente (texto), as ferramentas dele e os resultados;
- `system` `task_started` / `task_progress` (`description`, ex. "Finding *")
  / `task_updated` / `task_notification` (`status: completed`), todos com
  `tool_use_id`;
- nenhum `stream_event` do subagente (0 de 50).

## Plano
1. **Custos:** `custos.rs` grava uma linha por resposta do chat em
   `custos.jsonl` (hora, sessão, agente, modelo, custo da resposta, tokens,
   duração), a partir do `result` (custo = diferença do acumulado do
   processo) e do modelo do último `init`. `cost_summary(dias)` soma por
   dia (fuso local), agente e modelo. Janela "Custos" na barra esquerda:
   período, números do topo, colunas de custo por dia (skill dataviz: uma
   série, sem legenda, colunas ≤ 24 px, dica por coluna) e tabelas. Painéis
   de terminal ficam de fora (o Claude Code não informa custo por hook).
2. **Editor:** comandos `plugin_files`, `plugin_read`, `plugin_write`,
   `plugin_create_agent`, `plugin_create_skill`. Só caminhos conhecidos
   (`agents/<n>.md`, `skills/<n>/SKILL.md`, `permissoes/<n>.json`,
   `permissoes.json`, `CLAUDE.md`). Ao salvar: valida (nome do
   frontmatter = arquivo, skills existentes, JSON só com `permissions`),
   guarda a versão anterior em `<dados>/backups/agentes/` e grava atômico.
   Agente novo ganha `permissoes/<n>.json` vazio quando não há
   `permissoes.json` na raiz (sem permissões o agente não abre).
3. **Código:** cabeçalho com a linguagem e "Copiar"; realce com
   highlight.js (linguagens comuns) só depois da resposta pronta.
4. **Diff:** diff por linhas (LCS) no cartão de permissão e na linha da
   ferramenta de Edit/MultiEdit/Write.
5. **Subagentes:** dentro da linha da chamada `Agent`: passo atual ao vivo,
   contagem de ferramentas, o pedido e cada ferramenta do subagente.
6. **Histórico:** busca, renomear (título próprio), fixar (não sai pelo
   limite de 200), grupos Fixadas / Hoje / Ontem / 7 dias / Mais antigas.


## Feito

### Backend
- `custos.rs` (novo): `from_result` calcula o custo da resposta pela
  diferença do `total_cost_usd` acumulado do processo; `record` acrescenta
  uma linha em `custos.jsonl`; `summarize` soma por dia (todos os dias do
  período, inclusive vazios), agente e modelo. O leitor do chat (`chat.rs`)
  grava a cada `result`, com o modelo do último `init`.
- `editor_agentes.rs` (novo): `files`, `read`, `write`, `create_agent`,
  `create_skill`. Caminho fora do formato do plugin é recusado (`../`,
  caminho absoluto, subpastas, `plugin.json`). Erros que impedem gravar:
  agente sem cabeçalho ou com `name` diferente do arquivo, JSON inválido,
  chave fora de `permissions`, arquivo acima de 1 MB. Avisos: skill
  inexistente, sem description. Backup da versão anterior antes de gravar.
- `historico.rs`: `custom_title`, `pinned`, `rename`, `pin`,
  `display_title`; o corte em 200 conversas mantém as fixadas.
- `notificacao.rs` (novo): no Windows o toast é montado com
  `tauri-winrt-notification` (o mesmo que o plugin usa por baixo; o plugin
  não expõe o clique no desktop). `on_activated` restaura e foca a janela
  que avisou e manda `notification-click` com o token. AppUserModelID igual
  ao do plugin (o do app instalado; o do PowerShell rodando de `target`).
  Toast montado numa thread própria (o objeto COM não é `Send`).
- Comandos novos: `cost_summary`, `plugin_files`, `plugin_read`,
  `plugin_write`, `plugin_create`, `rename_history`, `pin_history`,
  `notify`; `agent_history` devolve o título de exibição, `renamed` e
  `pinned`. Eventos `agents-changed` e `history-changed`.

### Interface
- `render.ts` (novo): `decorateCode` (cabeçalho, Copiar por delegação,
  highlight.js `lib/common`; com linguagem declarada colore, sem linguagem
  só adivinha em blocos ≤ 4 mil caracteres e com relevância ≥ 5; resposta
  ao vivo ganha o cabeçalho mas não a cor). `diffLines` (LCS com as pontas
  iguais aparadas; acima de 400 mil células vira "tudo saiu, tudo entrou");
  `editDiff` para Edit, MultiEdit e Write, com trechos iguais longos
  dobrados (3 linhas de contexto) e limite de 400 linhas desenhadas.
- `chat.ts`: markdown passa por `paintMd` (decora o código); eventos com
  `parent_tool_use_id` vão para a linha do `Agent`/`Task` (`.sub-log`:
  ferramentas com estado e textos curtos); `system/task_progress` escreve o
  passo atual ao lado do nome; `task_notification` e o `tool_result` da
  chamada limpam. O pedido do subagente aparece como texto ("Tarefa").
- `custos.ts` (novo): janela Custos. Seguindo a skill dataviz: forma =
  colunas por dia (uma série, sem legenda), filtros numa linha acima,
  números do topo em blocos (label + valor), colunas ≤ 24 px com topo
  arredondado e base reta, grade discreta com topo "redondo" (1/2/2,5/5),
  dica por coluna (área de toque da coluna inteira, também por teclado),
  texto sempre nas cores de texto, tabela alternativa ("Ver tabela").
  Mais de 120 dias viram colunas por semana.
- `editor.ts` (novo): janela Editar agentes (lista Agentes/Skills/Geral,
  área de texto, Salvar e Ctrl+S, aviso de alteração não salva ao trocar de
  arquivo ou fechar, formulário + Agente / + Skill).
- Histórico (`app.ts`): grupos Favoritas / Hoje / Ontem / Últimos 7 dias /
  Mais antigas, estrela, lápis (título editado no lugar; Enter ou sair
  salva, Esc desiste), busca sem acento (aparece com 6 conversas ou mais).
- `notify.ts`: cada notificação leva um "ir para" (painel do agente,
  conversa do chat); o clique chega por `notification-click`. Vários
  agentes juntos numa notificação: o clique vai ao primeiro.

## Decisões
- **Favoritar = fixar.** Um conceito só (estrela, grupo no topo, não sai
  pelo limite), em vez de "fixar" e "favoritar" separados.
- **Custo só do chat.** Painéis de terminal não informam custo pelos hooks;
  ler o transcript do terminal daria só tokens, sem o preço. Fica dito na
  própria janela.
- **highlight.js `lib/common`** (≈ 35 linguagens, BSD-3) em vez de
  Shiki/Prism: síncrono, sem WASM, funciona no HTML já limpo pelo
  DOMPurify (só troca o texto de `code` por spans gerados por ele).
- **Toast próprio no Windows** em vez do plugin: o plugin descarta o clique
  no desktop. No Linux continua o plugin (sem clique).

## Testes e evidências
- `cargo test -p colmeia`: 60 passaram (novos: custos ×3, editor ×3,
  histórico fixada/título). `cargo clippy`: sem aviso novo. `tsc`: ok.
- e2e `tests/e2e/ui-windows.mjs` (Claude falso estendido com subagente,
  bloco de código e Edit): **tudo passou**, 7 testes novos:
  - código: `python`, palavras-chave `def,return` coloridas; Copiar →
    "Copiado" e a área de transferência do Windows com `def soma(a, b):`;
  - subagente: ao vivo "Procurando arquivos" com 1 ferramenta rodando; no
    fim "2 ferramentas: Procurar arquivos *, Ler a.txt", texto do
    subagente, status limpo;
  - diff: `+2 −1`, linhas ` a = 1 / -b = 2 / +b = 20 /  c = 3 / +d = 4`, no
    cartão e na linha da edição;
  - custos: US$ 0,25 · 25 mil · 20 respostas · 7 conversas, igual à soma
    do `custos.jsonl`; 30 colunas, 1 barra; dica; 7 dias; tabela;
  - editor: nome trocado → "Não salvou: o name do cabeçalho (outro) tem de
    ser igual…" e o arquivo intacto; Ctrl+S salva e o backup tem a versão
    antiga; alteração não salva pergunta ao trocar; `radar-teste` criado e
    na barra de Agentes;
  - Histórico: estrela → grupo Favoritas; renomear → "Conversa importante"
    em `historico.json` (`pinned`, `custom_title`); busca acha 1, busca sem
    resultado avisa;
  - notificação: com a janela "sem foco", pedido de permissão numa
    conversa fora da tela → notificação n1 → clique → volta à conversa com
    o cartão "Permitir Comando: echo oi?".
- Toast real (instância isolada): `notify` ok, app vivo; **o usuário
  clicou na notificação e o Colmeia recebeu `token-clique`** e veio para a
  frente. A busca do toast por UI Automation não o achou (não importa: o
  clique real confirmou).
- Telas conferidas nas capturas (custos, editor, subagente, diff,
  histórico). Corrigido depois de ver: botão Salvar esticado e ligaduras da
  fonte (`<!--` virava seta) no editor e no diff.
- Primeira rodada do e2e: 3 falhas do teste, não do app (área de
  transferência lida pelo WebView sem foco; `invoke` do Tauri não pode ser
  interceptado; formato "0,25" e não "0,250") e 1 do app: no diff o `+`
  vinha antes do `−` no empate do LCS; corrigido (remoção primeiro, como
  no git).

## Não testado
- Clique no toast com a janela **minimizada** (o backend chama
  `unminimize`; numa tentativa com WebDriver a sessão do driver caiu ao
  minimizar, o que é do driver, mas não confirmei o clique nesse caso).
- Clique em notificação antiga pela Central de Notificações (o Windows
  pode não chamar o tratador depois que o toast sai da tela).
- Linux.
