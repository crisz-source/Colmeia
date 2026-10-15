# F3: orquestração via MCP ("abra 5 agentes…")

- **Data:** 2026-10-15
- **Status:** concluído
- **Arquivos tocados:** `src-tauri/src/{mcp.rs,agents.rs,connect.rs,control.rs,app.rs,lib.rs,main.rs}`, `src/app.ts`, `tests/e2e/colmeia.mjs`

## Objetivo
Pedir ao Claude "abra N agentes e dê uma tarefa para cada" e o Colmeia abrir
um grid de terminais reais, um agente por painel; o agente principal espera
todos e lê os resultados; o usuário assiste. Conexão com o Claude Code em um
clique.

## Arquitetura
```
Claude Code (orquestrador) ──stdio JSON-RPC──▶ colmeia mcp ──socket Unix──▶ app Colmeia
                                                                              │ spawn
Claude Code (agente, num PTY) ──hook──▶ colmeia hook ──socket Unix──────────▶│ status
```
- O mesmo executável é app, servidor MCP (`colmeia mcp`) e handler de hooks (`colmeia hook`).
- Socket em `$XDG_RUNTIME_DIR/colmeia/colmeia.sock` (pasta 0700 conferida: dona = usuário). Uma requisição JSON por linha; uma thread por conexão (um `wait_for_agents` de 50 s não segura hooks).
- Instância única: abrir de novo manda `focus` ao app aberto e sai (45–56 ms).

## Ferramentas MCP
| Ferramenta | O que faz |
|---|---|
| `spawn_agents` | Abre até 16 agentes (`claude --settings <hooks> [--permission-mode] -- <tarefa>`), opcional `worktree` e `permission_mode` (default/acceptEdits/plan; nunca bypass) |
| `list_agents` | Status dos agentes abertos pelo MCP |
| `wait_for_agents` | Espera até todos assentarem (concluído, precisa de você, encerrado) ou 1–60 s; o orquestrador repete enquanto `settled=false` |
| `read_agent_result` | `last_assistant_message` do último Stop |
| `send_to_agent` | Digita uma linha e Enter (pausa de 150 ms antes do Enter, para a TUI não tratar como colagem) |
| `close_agent` | Fecha o painel; o worktree fica |

**Regra de segurança:** as ferramentas só controlam painéis com origem `agent`. Terminais abertos pelo usuário ficam fora do alcance (teste e2e confere `read_agent_result`/`send_to_agent` recusados).

## Decisões
| Decisão | Motivo |
|---|---|
| MCP escrito à mão (JSON-RPC por linha), sem `rmcp` | Protocolo pequeno (initialize, tools/list, tools/call, ping); evita tokio/schemars no binário de ~5 MB |
| Versão do protocolo: a do cliente se suportada (2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05), senão 2025-06-18 | A versão que o Claude Code envia não está documentada |
| "Conectar" = `claude mcp add --transport stdio --scope user colmeia -- <exe> mcp` | Comando oficial; status lido de `~/.claude.json` (`mcpServers`, documentado), sem rodar o servidor. "Desconectar" = `claude mcp remove` |
| Hooks via `--settings` só nos Claudes do Colmeia | Não toca o `~/.claude/settings.json` do usuário |
| `--` antes da tarefa | Tarefa que começa com "-" não vira flag |
| Worktree em `<repo>.colmeia-worktrees/<nome>`, branch `colmeia/<nome>` | Ao lado do repositório (não suja o `git status`); nomes únicos; nada é apagado |
| Tudo validado antes de abrir o 1º agente | Erro no 4º agente não deixa 3 abertos pela metade |
| `COLMEIA_CLAUDE_BIN` troca o Claude real por outro programa | Testes determinísticos com Claude simulado, sem gastar cota |

## Problemas encontrados

### 1. Agente aberto antes de a interface carregar nunca aparecia
- **Sintoma:** com o Claude real, `spawn_agents` logo depois de abrir o app: o MCP via o agente (`needs_you`), mas a janela ficou em branco e o painel nunca entrou no grid.
- **Causa raiz:** a interface só reagia a eventos (`pane-created`); o evento saiu antes de a página registrar os ouvintes e se perdeu. Não havia leitura do estado atual.
- **Solução:** comando `list_panes` (com `floating`), chamado pela interface ao abrir, **depois** de registrar os ouvintes; `add` ignora duplicatas. Eventos cobrem só deltas.
- **Prevenção:** teste e2e "recarregar a interface reconstrói o grid a partir do backend" (agente criado, página recarregada, grid volta com histórico); repetido com o Claude real (screenshot com o diálogo de confiança no painel).

### 2. `claude` "não encontrado" segundos depois de ter sido encontrado
- **Sintoma:** `spawn_agents` falhou com "programa 'claude' não encontrado" logo após o orquestrador real terminar; o mesmo app tinha aberto 2 agentes instantes antes.
- **Causa raiz:** o atualizador automático do Claude Code. Ao terminar, o `claude -p` disparou a atualização; o npm reinstala o pacote renomeando a pasta, e por um instante o link `bin/claude` aponta para o vazio.
- **Como cheguei nela:** binário com data de 14/09 (não trocado), mas `@anthropic-ai/` modificada às **14:51:03**, o mesmo segundo do spawn que falhou; o screenshot dos agentes reais mostra "Auto-updating…" no rodapé do Claude.
- **Solução:** `claude_program()` tenta de novo por até ~3 s (10 × 300 ms) antes de falhar, com mensagem que cita a atualização; `spawn_pane` virou `async` para a espera nunca travar a interface. A causa está fora do Colmeia; a nova tentativa mira exatamente a janela transitória.
- **Prevenção:** nenhuma automatizada (depende do atualizador externo).

### 3. Claude do nvm não rodaria com o app aberto pelo menu do desktop (latente, achado em revisão)
- **Causa raiz:** o `claude` do nvm é `#!/usr/bin/env node` (ou link para um executável que precisa do Node no PATH em versões antigas); app aberto pelo menu não tem a pasta do nvm no PATH.
- **Solução:** a pasta do programa encontrado vai na frente do PATH do processo filho (`path_with_dir_of`), também nos comandos `claude mcp`. Teste unitário.

### 4. Testes: corridas e expectativas erradas (defeitos do teste, não do app)
- `wait_for_agents` chamado logo após o Enter do usuário voltava na hora, porque "precisa de você" conta como assentado → o teste espera o indicador sair desse estado.
- Rodapé conectado mostra progresso dos agentes quando há agentes (como projetado), não "aguardando instruções" → o teste confere o título "Claude conectado".
- `location.reload()` volta antes de recarregar → marca na página antiga.
- `every` com função `async` sempre verdadeiro → corrigido.
- FUSE do `xdg-document-portal` em `$XDG_RUNTIME_DIR/doc` (agora temporário) impedia apagar a pasta → `fusermount3 -uz` + novas tentativas.

## Testes feitos
| # | O que testa | Como | Resultado |
|---|---|---|---|
| 1 | initialize (versão negociada), notificação sem resposta, método desconhecido, 6 ferramentas com schema, ferramenta desconhecida recusada | `cargo test -p colmeia` | ✅ |
| 2 | `colmeia mcp` com o app fechado | execução direta | ✅ "O Colmeia não está aberto…" com `isError` |
| 3 | Worktree: nomes únicos, branch próprio, fora de repositório explica o erro | `cargo test -p colmeia` | ✅ |
| 4 | spawn de 3 agentes, wait (2 concluídos + 1 precisa de você), "Ir", resposta do usuário, read, send, close, recusa de painel do usuário, worktree, confiança, recarregar | `scripts/e2e-webdriver.sh` | ✅ |
| 5 | Conectar/desconectar com `CLAUDE_CONFIG_DIR` temporário: registro `colmeia → <exe> mcp` aparece e some | idem | ✅ |
| 6 | Segunda instância só foca a primeira | idem | ✅ 45–56 ms |
| 7 | **Orquestração real**: `claude -p` (Claude Code 2.1.270, Opus) com `--mcp-config` do Colmeia abriu 2 agentes reais em modo plano, esperou e leu | `claude -p ... --mcp-config` em pasta já confiável | ✅ `um=UM; dois=DOIS; estados=done, done`, 30 s; `~/.claude.json` do usuário intacto |

**Saída do orquestrador real:**
```
um=UM; dois=DOIS; estados=done, done
- spawn_agents (permission_mode plan) → ids 1 (um) e 2 (dois)
- wait_for_agents([1,2]) → settled: true, needs_you: [], ambos done (uma única chamada bastou)
- read_agent_result → {"id":1,"result":"UM"} e {"id":2,"result":"DOIS"}
```

**Não coberto:** botão "Conectar" contra o `~/.claude.json` real do usuário (testado só com config temporária, para não alterar a desta VM); orquestração real com `worktree=true` e com agentes que pedem permissão.

## Pendências
- [ ] Se o app não estiver aberto, o MCP poderia abri-lo sozinho (hoje responde pedindo para abrir).
