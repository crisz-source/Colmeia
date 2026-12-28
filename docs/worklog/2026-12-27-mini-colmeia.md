# 2026-12-27 — Mini-colmeia: painel flutuante dos agentes aninhados (0.12.9)

## Pedido

Quando um agente abre outro (o QA chamado numa conversa, o e-mail que chama o
redator), esse agente aninhado tomava o grid principal de terminais. O usuário
pediu: abrir "uma janelinha de uma mini colmeia só pra agentes que um chama o
outro". Decisão dele (AskUserQuestion): **painel flutuante dentro da janela do
Colmeia** (não uma janela separada do Windows). Para os outros dois pontos
adotei os padrões recomendados: todo agente aberto por outro vai ao painel;
quando um pede atenção (`needs_you`), a notificação do Windows continua e o
painel se destaca e vem à frente.

## O que mudou

- **`src/mini_colmeia.ts` (novo).** Classe `MiniColmeia`: um `<section>`
  flutuante (`position: absolute`) dentro de `.main`, com cabeçalho
  (arrastável), uma aba por agente, uma área de terminal e um canto para
  redimensionar. Guarda os próprios registros (view + host + aba + `TerminalPane`),
  separados do `Workspace`. API: `add`, `setStatus`, `forget`, `focus`,
  `views`, `view`, `has`, `count`. Posição/tamanho salvos em `prefs` (`miniRect`),
  padrão no canto inferior direito. Recolhível. `needs_you` → `data-alert` +
  vem à frente + abre a aba.
- **`src/app.ts`.** Roteamento: no evento `pane-created` e na carga inicial
  (`list_panes`), painel com `origin === "agent"` vai para `mini.add`, não para
  o grid. `pane-status` e `pane-closed` despacham para a mini quando o id é
  dela. Helper `allPaneViews()` (grid + mini) usado em `hiveData`, `renderAgents`,
  `renderConnect`, contagens do `notifier` e `hivePick`; `focusPane(id)` e o
  `goToPane` acham o painel nos dois lugares. Assim a Colmeia ao vivo, o alerta
  "precisa de você" e o título da janela continuam contando os agentes aninhados.
- **`src/workspace.ts`** não mudou: o grid segue só com os painéis que o
  usuário abre. Menos acoplamento, menos risco.
- **`src/icons.ts`.** Novo ícone `chevronUp` (recolher/expandir).
- **`src/styles.css`.** Estilos `.mini-colmeia` e filhos (cabeçalho, abas,
  badge por estado reaproveitando `.badge`, corpo, canto de resize, estado
  recolhido e o destaque âmbar de `data-alert`).
- **`src/novidades.ts`, `CHANGELOG.md`, `docs/GUIA.md`.** Entrada 0.12.9 e uma
  parada do tour apontando o conceito.

## Por que a mini é separada do Workspace

O `Workspace` é muito acoplado ao dockview (addPanel, arrange, detach, dock,
onDidRemovePanel). Enfiar um terceiro tipo de posicionamento ("mini") ali
mexeria em todos esses caminhos. Mantê-la como um gerenciador próprio de
terminais, e somar as duas listas onde a contagem de agentes importa, isola o
grid e reduz o risco de regressão.

## Teste

- `npx tsc --noEmit -p .` limpo.
- E2E (`tests/e2e/ui-windows.mjs`): novo caso "mini-colmeia: agente aberto por
  outro vai ao painel flutuante, não ao grid; needs_you destaca" — emite
  `pane-created` (origin agent) pela ponte de eventos da webview, confere que o
  cartão aparece em `#mini-colmeia` (aba "qa", contador 1) e **não** no grid,
  depois `pane-status` needs_you → `data-alert`, e `pane-closed` → o painel some.

## Correção 0.12.10 — só os aninhados vão para a mini

A 0.12.9 roteava para a mini **todo** painel `origin == "agent"`. Mas os agentes
de topo (o `spawn_agents` do Claude que o usuário coordena) também são
`origin == agent` — e eles são a função central do grid. O E2E de Linux
(`tests/e2e/colmeia.mjs`, que faz `spawn_agents` de verdade pelo MCP) pegou isso:
os 3 agentes iam para a mini, as asserções de grid quebravam e o resto virava
cascata de "Maximum number of active sessions". O E2E de Windows não pegou
porque não abre agente real pelo MCP.

Correção — distinguir **aninhado** (agente aberto por outro agente) de topo:

- `app.rs`: `PaneMeta`/`SpawnRequest` ganham `nested: bool`. Todo painel de agente
  recebe o env `COLMEIA_IN_AGENT=1`; o Claude dele herda, e o `colmeia mcp` que
  ele lança também.
- `mcp.rs`: `call_tool` lê `COLMEIA_IN_AGENT` e manda `in_agent` no pedido de controle.
- `lib.rs`: o handler de controle repassa `in_agent` a `agents::handle`.
- `agents.rs`: `handle`/`spawn` recebem `caller_is_agent` e marcam `nested` só quando
  quem chamou é um agente.
- Frontend: roteia para a mini por `view.nested`, não mais por `origin == "agent"`.
  Assim os agentes de topo voltam ao grid e só os aninhados vão para a mini.
- Teste E2E de Windows: o `pane-created` falso agora manda `nested: true`.
