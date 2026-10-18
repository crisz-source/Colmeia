# Como o Colmeia funciona por dentro

## As peças

O Colmeia é **um único executável** com três papéis:

| Papel | Comando | Quem inicia | O que faz |
|---|---|---|---|
| **App** | `colmeia` | o usuário | janela, grid, terminais, status, barra lateral |
| **Servidor MCP** | `colmeia mcp` | o Claude Code (depois do "Conectar") | oferece ao Claude as 9 ferramentas: as 6 de agentes são repassadas ao app; as 3 de Kubernetes (`k8s_*`) rodam nele mesmo |
| **Receptor de hooks** | `colmeia hook` | o Claude Code de **cada agente**, a cada evento | avisa o app "comecei", "terminei", "preciso de permissão"; num painel preso a um cluster, aplica a guarda (nega/pergunta) e grava o registro de auditoria |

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
| `src-tauri/src/hook_cli.rs` | `colmeia hook` e o arquivo de hooks passado com `--settings` |
| `src-tauri/src/control.rs` | canal local (socket Unix / named pipe) |
| `src-tauri/src/connect.rs` | "Conectar ao Claude Code" (`claude mcp add/remove`) |
| `src-tauri/src/policy.rs` | ambientes (PROD/HML/DEV), perfis, regras de permissão por perfil e a guarda que lê o comando |
| `src-tauri/src/kube.rs` | kubectl sem shell, com tempo e tamanho limitados; KUBECONFIG de um contexto só por painel |
| `src-tauri/src/k8s.rs` | auditoria de Kubernetes (verificações puras sobre o JSON, regra estável por achado, recursos opcionais e verificações parciais) e comparação entre contextos |
| `src-tauri/src/azure.rs` | auditoria do Azure pelo `az` logado (`az rest --method get`, só leitura), no mesmo formato de achado e relatório |
| `src-tauri/src/avisos.rs` | aviso do resultado por Teams (webhook) e e-mail (SMTP) pelo `curl`, com o segredo pela entrada padrão |
| `src-tauri/src/report.rs` | relatório Markdown/PDF/JSON (Kubernetes ou Azure) e comparação com a rodada anterior |
| `src-tauri/src/auditlog.rs` | registro de auditoria (JSONL diário) e máscara de segredos |
| `src-tauri/src/credscan.rs` | alerta de arquivos com cara de credencial na pasta |
| `src-tauri/src/playbooks.rs` | playbooks (prompt de cada um) e as regras do orquestrador de playbook |
| `src-tauri/src/cli.rs` | `colmeia auditar` / `auditar-azure` / `comparar` para agendar, com aviso opcional e código de saída pela gravidade |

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
colmeia mcp → {"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"colmeia","version":"0.4.0"}}
```

"Quais ferramentas você tem?" (`tools/list`). **Isto é "oferecer as
ferramentas"**: nome, descrição e parâmetros de cada uma. O Claude Code põe
a lista no contexto do modelo, que passa a enxergar
`mcp__colmeia__spawn_agents` e as demais:
```
Claude Code → {"method":"tools/list"}
colmeia mcp → { "tools": [ {
     "name": "spawn_agents",
     "description": "Open Claude Code agents in the Colmeia terminal grid, one per pane, each starting with its own task. The user watches them live. Returns the agent ids. Then call wait_for_agents and read_agent_result.",
     "inputSchema": { "properties": ["agents","cwd","permission_mode","worktree"], "required": ["agents"] }
   }, ... mais 5 ] }
```
As 6 ferramentas: `spawn_agents`, `list_agents`, `wait_for_agents`,
`read_agent_result`, `send_to_agent`, `close_agent`.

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
aberto pelo usuário). Com o app fechado, a ferramenta responde "O Colmeia
não está aberto".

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
| **Dividir e juntar** | cada agente olha uma parte; no fim, um relatório | auditoria do cluster por área |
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
