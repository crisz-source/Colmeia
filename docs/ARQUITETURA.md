# Como o Colmeia funciona por dentro

## As peças

O Colmeia é **um único executável** com três papéis:

| Papel | Comando | Quem inicia | O que faz |
|---|---|---|---|
| **App** | `colmeia` | o usuário | janela, grid, terminais, status, barra lateral |
| **Servidor MCP** | `colmeia mcp` | o Claude Code (depois do "Conectar") | oferece ao Claude as 8 ferramentas de agentes e as repassa ao app |
| **Receptor de hooks** | `colmeia hook` | o Claude Code de **cada agente**, a cada evento | avisa o app "comecei", "terminei", "preciso de permissão" |

Eles conversam por um **canal local, só do usuário**: named pipe
`\\.\pipe\colmeia-<usuário>` no Windows, socket Unix numa pasta 0700 no
Linux. Formato: uma mensagem JSON por linha.

```
 Claude (orquestrador)
        │  MCP: JSON-RPC por stdin/stdout
        ▼
  colmeia mcp ────── canal local ──────► APP COLMEIA ──► abre terminais (ConPTY / PTY)
                                            ▲                 │
  colmeia hook ───── canal local ───────────┘                 ▼
        ▲                                         claude.exe (agente 1)   claude.exe (agente 2)
        └──── hooks do Claude Code de cada agente ────┘
```

### Ferramentas e bibliotecas

| Camada | Tecnologia |
|---|---|
| App desktop | **Tauri 2** (Rust) + WebView2 (Windows) / WebKitGTK (Linux) |
| Terminais | **portable-pty** (ConPTY no Windows, PTY no Linux) + **xterm.js** na tela |
| Layout (arrastar, dividir, abas) | **dockview** |
| Protocolo com o Claude | **MCP** (Model Context Protocol), JSON-RPC escrito à mão em `src-tauri/src/mcp.rs` |
| Status | **hooks do Claude Code**, injetados com `--settings` |
| Canal local | named pipe (crate `interprocess`) no Windows; socket Unix no Linux |
| Restauração de sessão | `claude --resume <session_id>` (id vindo dos hooks) |

### Onde está cada coisa no código

| Arquivo | Responsabilidade |
|---|---|
| `crates/colmeia-core/src/pane.rs` | painéis: PTY, leitura da saída, histórico, `attach` atômico, encerramento |
| `crates/colmeia-core/src/status.rs` | máquina de status (hooks → estado) e detector do diálogo de confiança |
| `src-tauri/src/mcp.rs` | servidor MCP: `initialize`, `tools/list`, `tools/call`; lista e descrição das ferramentas |
| `src-tauri/src/agents.rs` | execução das ferramentas dentro do app (abrir agentes, esperar, ler, enviar, fechar, worktree) |
| `src-tauri/src/meus_agentes.rs` | os agentes do usuário: plugin do Claude Code numa pasta dele (lista, resolve o nome, junta hooks e `permissoes.json` no `--settings`; põe as skills do agente no `--append-system-prompt-file`) |
| `src-tauri/src/hook_cli.rs` | `colmeia hook` e o arquivo de hooks passado com `--settings` |
| `src-tauri/src/control.rs` | canal local (socket Unix / named pipe) |
| `src-tauri/src/atualizacao.rs` | atualização: baixa o `latest.json` da última release do repositório público (sem `gh` nem token), confere a assinatura e roda o instalador; adiamento de 3 h |
| `src-tauri/src/relatorio.rs` | relatório completo: acha o HTML de cada agente (linha `RELATORIO:` na resposta, ou `.html` novo na pasta dele) e monta `relatorio-completo_DD-MM-AAAA.html` com um menu por agente |
| `src-tauri/src/connect.rs` | "Conectar ao Claude Code" (`claude mcp add/remove`) |
| `src-tauri/src/custos.rs` | custo de cada resposta do chat (do `result`: diferença do acumulado do processo) em `custos.jsonl`; soma por dia, agente e modelo para o painel Custos |
| `src-tauri/src/editor_agentes.rs` | editor de agentes: só os caminhos do formato do plugin; confere antes de gravar, backup em `backups/agentes/`, gravação atômica; cria agente e skill a partir de modelo |
| `src-tauri/src/notificacao.rs` | notificação do sistema; no Windows o toast sai direto (`tauri-winrt-notification`) para o clique trazer a janela e mandar `notification-click` com o destino |
| `src/render.ts` | blocos de código (linguagem, Copiar, highlight.js) e diff por linhas (LCS) das edições |
| `src/custos.ts`, `src/editor.ts` | janelas Custos (gráfico SVG de colunas e tabelas) e Editar agentes |
| `src-tauri/src/boas_vindas.rs`, `src/boas_vindas.ts`, `src/tour.ts` | boas-vindas: `claude --version` e `claude auth status` (JSON `loggedIn`), pasta dos agentes e MCP num só `setup_status`; `create_agents_dir` monta uma pasta nova com o primeiro agente; o tour com a abelha |
| `src-tauri/src/aprender.rs`, `src/ensinar.ts` | memória (`memoria/<agente>.md`, linha `MEMORIA:` proposta pelo agente, gravada só com aprovação; entra no prompt pelo `Catalog::prompt`) e "Ensinar ao agente" (correção → regra por `claude -p --model haiku --tools ""`, diff, `plugin_write`) |
| `src/colmeia_viva.ts` | mapa da colmeia (SVG de favos: estado de cada agente pelos painéis e conversas, linhas para os abertos pelo MCP) e a colmeia da tela inicial que cresce com o uso |
| `src/sensiveis.ts` | detector de dados sensíveis antes do envio (CPF com dígitos conferidos, chaves e tokens conhecidos, `senha:`); ocultar troca por `[tipo oculto]` |
| `src-tauri/src/rotinas.rs`, `src/rotinas.ts` | rotinas: `rotinas/rotinas.json`, `execucoes.jsonl` e `estado/<id>.md` nos dados do app; tarefa `Colmeia\<id>` no Agendador do Windows (XML por `schtasks /Create /XML`) que roda `colmeia rotina <id>`: trava `<id>.lock` (rodada simultânea = pulada), `claude -p` em stream-json com o agente, o registro anterior e as regras (não perguntar, conferir no destino antes de refazer, devolver `<estado>`), custos como o chat, conversa em `rotinas/historico.json` (fora da barra; `historico::find` também procura lá), `permission_denials` → status "permissao", aviso pelo canal local ou toast |
| `src/theme.ts` | tema: base clara/escura (`data-theme`) e as peles mel e noite (`data-skin`), com a paleta do terminal de cada uma |

Conversa privada: `chat_start` com `private: true` passa
`--no-session-persistence` ao `claude` (nenhum transcript em
`~/.claude/projects`) e o leitor do chat não grava Histórico nem
`custos.jsonl`. Ditado: o comando `voice_typing` manda Win+H com
`SendInput` (só Windows) depois que a interface põe o foco na caixa.

## O que é "oferecer ferramentas e repassar chamadas"

O modelo do Claude **nunca executa nada sozinho**: ele só escreve "quero
chamar a ferramenta X com estes argumentos". Quem executa é o programa ao
redor. O MCP é o protocolo pelo qual o Claude Code fala com programas
externos que oferecem ferramentas.

**1. O Claude Code inicia o servidor.** Ao abrir uma sessão, ele lê em
`~/.claude.json` o registro feito pelo botão **Conectar**:
```json
"mcpServers": { "colmeia": { "type": "stdio", "command": "C:/.../colmeia.exe", "args": ["mcp"] } }
```
e inicia `colmeia.exe mcp` como processo filho, conversando por stdin/stdout.

**2. Conversa real** (capturada do próprio `colmeia mcp` em 2026-10-16):

Apresentação (`initialize`):
```
Claude Code → {"method":"initialize","params":{"protocolVersion":"2025-06-18", ...}}
colmeia mcp → {"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"colmeia","version":"0.12.13"}}
```

"Quais ferramentas você tem?" (`tools/list`). **Isto é "oferecer as
ferramentas"**: nome, descrição e parâmetros de cada uma. O Claude Code põe
a lista no contexto do modelo, que passa a enxergar
`mcp__colmeia__spawn_agents` e as demais:
```
Claude Code → {"method":"tools/list"}
colmeia mcp → { "tools": [ {
     "name": "spawn_agents",
     "description": "Open the user's own agents (see available_agents) in the Colmeia terminal grid, ...",
     "inputSchema": { "properties": ["agents","cwd","permission_mode","worktree"], "required": ["agents"] }
   }, ... mais 6 ] }
```
As 8 ferramentas: `spawn_agents`, `available_agents`, `list_agents`,
`wait_for_agents`, `read_agent_result`, `build_full_report`, `send_to_agent`,
`close_agent`.

Desde 2026-10-28 cada item de `agents` exige `agent`, o nome de um dos
agentes do usuário (`available_agents`): o painel abre com
`claude --settings <hooks + permissoes.json> --plugin-dir <pasta> --agent <plugin>:<nome> --no-chrome`.
O agente com `navegador:` no cabeçalho recebe também `--mcp-config` com
`colmeia.exe navegador <agente> <sites>`: um segundo servidor MCP, que abre e
controla um Chrome próprio pelo CDP e manda a tela ao app pelo canal
(`{"op":"navegador",...}`); a resposta traz os cliques da janelinha.
Não existe mais agente genérico; o exemplo abaixo (kuririn e goku) é de
antes disso.

O modelo decide usar uma (`tools/call`):
```
Claude Code → {"method":"tools/call","params":{"name":"spawn_agents","arguments":{"agents":[{"name":"kuririn","task":"Responda apenas com a palavra: UM..."}, ...]}}}
```

**3. "Repassar":** o `colmeia mcp` **não abre terminal nenhum**; é uma
ponte. Ao receber o `tools/call`:
1. conecta no canal local do **app aberto**;
2. envia `{"op":"tool","name":"spawn_agents","args":{...},"cwd":"<pasta do orquestrador>"}`;
3. espera a resposta.

O **app** (`agents.rs`) executa, abre os terminais e responde pelo canal:
```json
{"ok":true,"result":{"agents":[{"id":6,"name":"kuririn"},{"id":7,"name":"goku"}]}}
```
O `colmeia mcp` embrulha isso no formato MCP e devolve ao Claude Code:
```
colmeia mcp → {"result":{"content":[{"type":"text","text":"{ \"agents\": [ {\"id\":6,...} ] }"}],"isError":false}}
```
O modelo lê esse texto como resultado da ferramenta e decide o próximo passo.

Por que a ponte: quem inicia o `colmeia mcp` é o Claude Code (um processo
por sessão, sem janela nem terminais); quem tem os terminais é o app (um só,
aberto pelo usuário). Com o app fechado, o `colmeia mcp` abre o próprio
executável solto do Claude Code (Windows: `DETACHED_PROCESS` e, se o job
deixar, `CREATE_BREAKAWAY_FROM_JOB`; Linux: grupo de processos próprio) e
espera o canal responder por até 30 s antes de repassar a ferramenta.

```
modelo ──(decide chamar)──► Claude Code ──stdin/stdout──► colmeia mcp ──canal local──► app Colmeia ──► terminais
   ▲                                                                                        │
   └──────────── resultado (texto) ◄──────────── ◄──────────── resposta JSON ◄───────────────┘
```

## Passo a passo de um pedido real (kuririn e goku, Windows, 2026-10-16)

Pedido no painel do orquestrador: *"usando o colmeia, crie dois agentes, um
chamado kuririn e o outro goku, o kuririn vai responder UM e o outro DOIS"*.
O painel mostrou *"Called colmeia 4 times"*: `spawn_agents`,
`wait_for_agents`, `read_agent_result` × 2.

1. **Pedido.** O painel do orquestrador é um Claude Code comum. Como o
   usuário clicou em "Conectar", ele iniciou o `colmeia mcp` e recebeu as 6
   ferramentas. O modelo decidiu usá-las.
2. **`spawn_agents`.** Argumentos:
   ```json
   {"agents": [
     {"name": "kuririn", "task": "Responda apenas com a palavra: UM. Não faça mais nada, não use ferramentas."},
     {"name": "goku",    "task": "Responda apenas com a palavra: DOIS. ..."}
   ]}
   ```
   O `colmeia mcp` repassou ao app pelo canal.
3. **O app criou cada agente:**
   - abriu um pseudoterminal (ConPTY) na pasta do orquestrador;
   - executou `claude.exe --settings <hooks-settings.json> -- "<tarefa>"`:
     `--settings` injeta os hooks do Colmeia **só nessa sessão** (o
     `settings.json` do usuário não é alterado) e `--` faz a tarefa virar o
     primeiro prompt;
   - pôs no ambiente `COLMEIA_PANE_ID=6` (id do painel) e `COLMEIA_SOCKET`
     (endereço do canal);
   - avisou a janela, que abriu a aba "kuririn · chave_azure" e ligou o terminal.

   Cada agente é uma **sessão completa e independente do Claude Code**
   (mesmo login, ferramentas e MCPs do usuário). Eles não sabem que os
   outros existem.
4. **Status pelos hooks.** A cada evento o Claude Code roda `colmeia hook`,
   que lê `COLMEIA_PANE_ID` e avisa o app:

   | Evento do Claude Code | Status no Colmeia |
   |---|---|
   | `SessionStart` | ocioso |
   | `UserPromptSubmit`, `PreToolUse`, `PostToolUse` | **trabalhando** (âmbar) |
   | `Notification` (`permission_prompt`, pergunta) | **precisa de você** (vermelho, alerta "Ir") |
   | `Stop` | **concluído** (verde), guardando a resposta final (`last_assistant_message`) |

   O diálogo "trust this folder?" aparece **antes** de qualquer hook, então
   é detectado pelo texto do terminal.
5. **`wait_for_agents`.** Espera no app até todos estarem concluídos,
   precisando do usuário ou encerrados (até 60 s; se não der, o Claude chama
   de novo).
6. **`read_agent_result`.** Devolve a resposta final do hook `Stop`: "UM" do
   kuririn e "DOIS" do goku. O orquestrador montou a tabela agente | ID |
   resposta.

### Regras de segurança embutidas
- O MCP **só controla agentes que ele mesmo abriu**; terminais abertos pelo usuário ficam de fora.
- O diálogo de confiança da pasta **só o usuário responde**.
- O canal local só aceita o usuário dono.
- Painéis não herdam variáveis de sessão de um Claude em execução (`CLAUDE_CODE_CHILD_SESSION` etc.).
- `claude.cmd`/`code.cmd` nunca são executados no Windows (exigiriam `cmd /c`; um `&` numa tarefa viraria comando).

## Padrões de uso de agentes

O mais comum é **dividir e juntar** (fan-out / fan-in):
```
                 ┌─► agente 1: olha os pods ──────┐
você → orquestrador ─► agente 2: olha as filas ─────┼─► orquestrador junta → relatório
                 └─► agente 3: olha o banco ──────┘
```
1. O orquestrador divide a demanda em partes independentes.
2. Os agentes trabalham ao mesmo tempo, sem saber dos outros.
3. O orquestrador espera e lê o resultado de cada um.
4. O orquestrador junta tudo num relatório ou resposta final.

Outros padrões possíveis com o Colmeia:

| Padrão | Como funciona | Exemplo |
|---|---|---|
| **Dividir e juntar** | cada agente olha uma parte; no fim, um relatório | revisão de um código por módulo |
| **Em sequência** | um termina, o próximo usa o resultado | teste "criador" e "testador": um cria o arquivo, o outro testa |
| **Revisão** | um faz, outro revisa | agente A altera um chart; agente B revisa segurança e requests |
| **Competição** | vários fazem a **mesma** tarefa de jeitos diferentes; o orquestrador escolhe a melhor | três abordagens para um bug, cada uma num worktree |
| **Ida e volta** | o orquestrador lê um resultado e manda nova instrução ao mesmo agente (`send_to_agent`) | "o agente das filas achou X; agora investigue o consumer Y" |

Quem escolhe o padrão é o orquestrador, conforme o pedido: partes
independentes → todos de uma vez; dependentes → em sequência (o que ele fez
sozinho no teste criador/testador). O usuário pode pedir explicitamente,
ex.: *"abra 3 agentes em paralelo e depois um quarto para revisar o que eles
fizeram"*.

### Quando vale e quando não vale

- **Vale:** demandas que se dividem em partes independentes; investigação com várias hipóteses; quando se quer ver e intervir no trabalho de cada agente.
- **Não vale:** tarefas pequenas ou em sequência; vários agentes editando os mesmos arquivos (sem worktree); cota apertada (cada agente é uma sessão inteira e consome cota própria).

Regra prática: se dá para escrever a tarefa de cada agente sem que uma
dependa da outra, vale paralelizar.
