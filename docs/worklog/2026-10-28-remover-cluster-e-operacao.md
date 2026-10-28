# Remover Cluster e Operação

- **Data:** 2026-10-28
- **Status:** concluído
- **Arquivos tocados:** `index.html`, `src/{app,pane,status,workspace,popout,icons}.ts`, `src/styles.css`,
  `src-tauri/src/{lib,main,app,agents,mcp,hook_cli,session,paths,explorer}.rs`, `src-tauri/Cargo.toml`,
  `src-tauri/tauri.conf.json`, `tests/e2e/ui-windows.mjs`, `.gitignore`, `README.md`,
  `docs/{ARQUITETURA,REGRAS,MANUAL}.md`, `docs/MANUAL.pdf`, `excalidraw/22-sem-cluster.excalidraw`.
  Apagados: `src-tauri/src/{k8s,azure,kube,policy,playbooks,report,pdf,avisos,auditlog,credscan,cli}.rs`,
  `src-tauri/src/bin/colmeia-cli.rs`, `docs/DEVOPS.md`, `docs/ROADMAP-DEVOPS.md`,
  `docs/testar_oque_foi_feito_em_17-10-2026.md`, `docs/k8s/colmeia-leitura.yaml`.

## Objetivo

O usuário pediu: "Remover as seguintes funcionalidades do colmeia: Cluster; tudo que tiver de operação".
Perguntado sobre o escopo (só interface, interface + MCP/CLI mantendo guarda, ou tudo), escolheu
**tudo**: a interface e todo código que só existia para as duas seções. O Colmeia passa a ser o grid
de terminais e agentes Claude Code, com projetos e MCP de agentes.

## Plano executado

1. Backend: `git rm` dos módulos exclusivos de Cluster/Operação (≈ 9 mil linhas) e do binário
   `colmeia-cli` (que só existia para a auditoria agendada).
2. Cortes nos módulos que ficam:
   - `lib.rs`: comandos Tauri `kube_contexts`, `set_context_env`, `open_audit_dir`, `run_playbook`,
     `azure_login`; `spawn_pane` sem `kube`; settings por perfil e do orquestrador; `kube::clean`.
   - `app.rs`: `PaneMeta`/`SpawnRequest` sem `kube`, `azure`, `credentials`, `orchestrator`,
     `kubeconfig`, `agent_budget`; sem teto de agentes, cache de credenciais, `POLICY_VARS`,
     `COLMEIA_AGENT_NAME` (só o registro de auditoria a lia). O aviso de sub-agente continua.
   - `agents.rs`: `spawn_agents` sem `kube_context`, `azure_subscription`, `profile`, orquestrador.
   - `mcp.rs`: só as 6 ferramentas de agentes; instruções do servidor sem Kubernetes.
   - `hook_cli.rs`: só repassa o status (sem guarda nem registro de auditoria).
   - `session.rs`, `paths.rs`, `main.rs`, `explorer.rs` (`open_folder`, só usado pelo registro).
3. Interface: seções Cluster e Operação, alerta de credenciais, etiqueta PROD/HML/DEV/AZURE nas abas,
   lista de agentes e janela destacada; tela vazia neutra; CSS e ícones órfãos.
4. Docs: README, ARQUITETURA, REGRAS (reescrito só com o que ficou, por nome de função em vez de
   número de linha), MANUAL (reescrito) e PDF regenerado.
5. **Desvio:** ao testar a borda "Claude que ainda pede `kube_context`", apareceu o problema abaixo;
   corrigido com `deny_unknown_fields`.

## Problemas encontrados

### Campo de cluster ignorado em silêncio no `spawn_agents`
- **Sintoma:** depois da remoção, `spawn_agents` com `"kube_context": "aks-prod"` seria aceito e o
  agente abriria sem KUBECONFIG próprio, no contexto padrão do usuário, sem erro.
- **Causa raiz:** `SpawnArgs`/`AgentSpec` derivam `Deserialize` sem `deny_unknown_fields`; o serde
  ignora campo desconhecido. Antes isso não importava porque o campo existia.
- **Como cheguei nela:** a própria sessão que fez a mudança ainda recebe as instruções antigas do MCP
  ("passe kube_context em spawn_agents"): um Claude com sessão aberta antes da atualização pediria
  exatamente isso.
- **Solução:** `#[serde(deny_unknown_fields)]` nas duas structs: o pedido vira erro
  "unknown field `kube_context`" e quem pediu fica sabendo.
- **Prevenção:** teste `campos_de_cluster_e_azure_sao_recusados_em_vez_de_ignorados`.

### Âncoras dos scripts de edição
- **Sintoma:** `AssertionError`/`ValueError: substring not found` em alguns cortes por Python.
- **Causa raiz:** o corte anterior já tinha levado o comentário de doc usado como âncora seguinte; e um
  `\` + quebra de linha dentro de heredoc. Nenhum arquivo foi gravado pela metade (o script só grava
  no fim).
- **Solução:** âncoras ajustadas; `chr(92)` para a barra.

## Testes feitos

| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Núcleo e backend | `cargo test --workspace` | ✅ 40 passaram (16 + 17 + 5 + 2) |
| 2 | Sessão salva pela 0.5.0 (com `kube`, `azure`, `orchestrator`) ainda carrega | `sessao_de_versao_com_cluster_ainda_carrega` | ✅ |
| 3 | Campos antigos no `spawn_agents` são recusados | `campos_de_cluster_e_azure_sao_recusados_em_vez_de_ignorados` | ✅ |
| 4 | Lint | `cargo clippy --workspace --all-targets` | ✅ só o aviso que já existia em `colmeia-core/pane.rs:377` |
| 5 | Formatação | `cargo fmt --check` antes × depois | ✅ nenhum arquivo novo com diferença (o repo não segue rustfmt nem no `main`) |
| 6 | Frontend | `npm run build` (tsc + vite) | ✅ |
| 7 | App real no Windows (WebDriver) | `node tests/e2e/ui-windows.mjs` com `tauri-driver` + `msedgedriver` 156.0.4314.50 | ✅ 11 de 11 |
| 8 | MCP no executável real | `initialize`, `tools/list`, `tools/call k8s_audit` por stdin no `colmeia.exe mcp` | ✅ 6 ferramentas; `k8s_audit` → `-32602 ferramenta desconhecida` |
| 9 | Sobras | `git grep` por kube/cluster/playbook/azure/k8s/colmeia-cli/... | ✅ só fixture de teste, captura histórica, nota em REGRAS e "operação desconhecida" do canal de controle |

**Saída relevante:**
```
✅ três colunas: terminais e agentes à esquerda, projetos à direita, sem Central
✅ seção recolhe pelo título e lembra depois de recarregar
✅ precisa de você: título da janela e notificação com a janela sem foco — título "Colmeia — 1 precisa de você"
tudo passou

tools: ['spawn_agents', 'list_agents', 'wait_for_agents', 'read_agent_result', 'send_to_agent', 'close_agent']
spawn_agents props: ['agents', 'cwd', 'permission_mode', 'worktree'] | agente: ['cwd', 'name', 'task']
k8s_audit -> {'code': -32602, 'message': 'ferramenta desconhecida: k8s_audit'}
```

**Não coberto:**
- e2e do Linux (`scripts/e2e-webdriver.sh`) não rodou aqui (máquina Windows); o CI roda no push.
- O e2e do Windows rodou antes do `deny_unknown_fields`; essa mudança só toca a leitura dos argumentos
  do MCP e está coberta pelo teste unitário 3.
- Atualizar uma instalação 0.5.0 com o instalador novo: não testado se o NSIS apaga o
  `colmeia-cli.exe` antigo de `%LOCALAPPDATA%\Colmeia\`.

## Abordagens consideradas

| Abordagem | Decisão | Motivo |
|---|---|---|
| Remover interface e todo código exclusivo | ✅ adotada | escolha do usuário; nada de código morto |
| Só esconder as seções na interface | ❌ | backend, MCP e CLI continuariam expondo as funções |
| Manter registro de auditoria e alerta de credenciais | ❌ | o usuário escolheu "tudo"; ambos eram parte do pacote de segurança de Cluster |
| Ignorar campos antigos no MCP | ❌ | abre agente sem a trava que o pedido supunha; erro explícito é mais seguro |
| Manter `colmeia-relatorios/` no `.gitignore` | ✅ | relatórios antigos podem estar nas pastas, com dados de cluster |
| Subir a versão | ❌ (não feito) | não foi pedido; fica para a próxima release |

## Estado final

Barra esquerda: Novo terminal, Agentes, rodapé (Conectar, Sobre). MCP: 6 ferramentas de agentes.
Subcomandos do executável: `hook` e `mcp`. Diagrama: `excalidraw/22-sem-cluster.excalidraw`.

## Pendências

- [ ] Ao lançar a próxima versão: conferir se o instalador remove o `colmeia-cli.exe` antigo e se
      alguma tarefa agendada do Windows ainda chama `colmeia-cli auditar` (ela passará a falhar).
- [ ] Sessões do Claude Code abertas antes da atualização mantêm as instruções antigas do MCP até
      serem reiniciadas (os pedidos antigos agora dão erro claro).

## 2026-10-28 — release v0.6.0

Pedido: "compila, publique no github, push commit".

1. CI do `939e8d7` (push no main) verde: run 40705381650, 12m15s.
2. Versão 0.5.0 → 0.6.0 (minor: funções removidas) em `Cargo.toml`, `Cargo.lock`
   (`cargo update -w`), `package.json`, `package-lock.json`, `tauri.conf.json`,
   exemplos em `docs/ARQUITETURA.md` e `docs/WINDOWS.md`.
3. Local: `cargo test --workspace` (40 passaram) e `npx tauri build`:
   ```
   C:\Colmeia\target\release\bundle\nsis\Colmeia_0.6.0_x64-setup.exe (1.60 MiB)
   C:\Colmeia\target\release\bundle\msi\Colmeia_0.6.0_x64_en-US.msi (2.60 MiB)
   ```
   `colmeia.exe --version` → `colmeia 0.6.0`; MCP `initialize` responde.
4. Tag anotada `v0.6.0` com as notas da release; o job `release` do CI gera os
   instaladores e publica (`--notes-from-tag`), como na 0.5.0.
