# Meus agentes: o Colmeia só abre os agentes do usuário

- **Data:** 2026-10-28
- **Status:** concluído
- **Arquivos tocados:** `src-tauri/src/meus_agentes.rs` (novo), `src-tauri/src/{agents,app,lib,mcp,session}.rs`,
  `index.html`, `src/{app,pane}.ts`, `src/styles.css`, `tests/e2e/ui-windows.mjs`,
  `docs/{ARQUITETURA,REGRAS,MANUAL}.md`, `docs/MANUAL.pdf`, `excalidraw/{gerar_23_meus_agentes.py,23-meus-agentes.excalidraw,README.md}`.
  Fora do repositório: `C:\meus-agentes\` (plugin criado a partir de `Downloads\meu-projeto-agents`).

## Objetivo

O usuário tinha 4 agentes (`k8s-auditor`, `finops-azure`, `azure-architect`, `log-hunter`), 4 skills e um
`settings.json` de permissões em `Downloads\meu-projeto-agents\.claude`. Pediu:
1. deixar agentes e skills **isolados**, fora do Colmeia, e usá-los nele (escolheu "plugin numa pasta");
2. "não quero que o colmeia crie agents por conta própria, quero que ele use somente meus agents".

## Plano executado

1. Testes de viabilidade com o Claude Code 2.1.312 (plugin mínimo no scratchpad), antes de escrever código.
2. `C:\meus-agentes`: `.claude-plugin/plugin.json` (`meus-agentes`), `agents/`, `skills/` copiados sem mudança;
   o `settings.json` virou `permissoes.json`; `README.md` explicando a pasta.
3. `meus_agentes.rs`: pasta configurada em `<dados>/config.json`; lê o plugin (nome + `agents/*.md`), resolve o
   nome curto ou `plugin:nome`, grava `agents-settings.json` (hooks do Colmeia + `permissions`).
4. `App::spawn`: com `agent`, abre `claude --settings agents-settings.json --plugin-dir <pasta> --agent <plugin>:<nome> --no-chrome`.
   Claude comum sem agente continua igual.
5. MCP: `agent` **obrigatório** em `spawn_agents`; ferramenta nova `available_agents`; instruções reescritas.
6. Sessão salva guarda `agent` (`#[serde(default)]`: sessões antigas carregam).
7. Interface: seção **Meus agentes** (ícone de pasta escolhe a pasta; clique abre o agente no projeto ativo).
8. **Desvio:** o teste de ponta a ponta travou (abaixo); entrou `--no-chrome`.

## Testes de viabilidade (antes do código)

| Pergunta | Resultado |
|---|---|
| `--agent` acha agente de plugin? | Sim, por `agente-teste` e por `meus-agentes:agente-teste`; nome inexistente: `--agent 'nao-existe' not found. Available agents: ..., meus-agentes:agente-teste, ...` |
| A skill do campo `skills:` do agente carrega? | Sim (o agente respondeu a palavra secreta que só estava na skill) |
| Dois `--settings` se somam? | **Não**: com `deny` no primeiro e hooks no segundo, o comando rodou; invertendo, foi negado. Vale só o último |
| `permissions` no `settings.json` do plugin vale? | **Não**: ignorado |

Primeira rodada do teste de permissão foi inválida: sem regra nenhuma o `echo` já rodava (as configurações globais
do usuário liberam). Refeito com `deny`, que separa os casos.

## Problemas encontrados

### Agente aberto pelo Colmeia ficava em "starting" para sempre
- **Sintoma:** `spawn_agents` abriu o `k8s-auditor` com a linha de comando certa, mas `wait_for_agents` devolveu
  `{"state": "starting"}` por 8 minutos; nenhum hook chegou.
- **Causa raiz:** o Claude Code 2.1.312 abre com uma pergunta interativa sobre as ferramentas de navegador
  ("Yes, use my browser / No, keep browser tools off · Enter to confirm"). Ela aparece antes do `SessionStart`,
  então nenhum hook dispara e o Colmeia não tem como saber que o painel espera alguém.
- **Como cheguei nela:** controle com Claude **sem** `--agent` também ficou sem hooks (não era a mudança nova);
  rodei o `claude` pelo próprio `colmeia-core` (exemplo temporário, apagado) e li a tela: era a pergunta do
  navegador. Com `--no-chrome`: `OK-PROBE` na tela e 3 hooks disparados, com e sem `--agent`.
- **Solução:** `--no-chrome` em todo painel aberto com um agente do usuário. Os agentes de auditoria não devem
  usar o navegador do usuário, e a pergunta travaria um agente do MCP sem ninguém ver.
- **Prevenção:** comentário no `App::spawn`; teste de ponta a ponta abaixo (status chega a `done`).
- **Fica aberto:** o Claude comum aberto à mão ainda mostra essa pergunta (visível no painel; o usuário responde
  uma vez). E o Colmeia continua sem sinal para "tela parada antes do primeiro hook".

## Testes feitos

| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Unitários | `cargo test --workspace` | ✅ 44 passaram (20 + 17 + 5 + 2); novos: leitura do plugin e resolução do nome, pasta inválida, junção hooks + permissões (e recusa de `hooks` no `permissoes.json`), pedido sem `agent` |
| 2 | Lint | `cargo clippy --workspace --all-targets` | ✅ só o aviso antigo de `colmeia-core/pane.rs:377` |
| 3 | Frontend | `npm run build` | ✅ |
| 4 | Plugin real | `claude --plugin-dir C:\meus-agentes --agent meus-agentes:k8s-auditor -p ...` | ✅ "Sou um SRE/Platform Engineer sênior... Sigo a skill `k8s-cluster-audit`." |
| 5 | `deny` do `permissoes.json` | `docker rm colmeia-teste-inexistente-123` com o settings junto | ✅ `NEGADO` |
| 6 | Ponta a ponta: app real (instância `agtest`) + `colmeia mcp` + Claude real | `scratchpad/mcp_e2e.py` | ✅ ver saída |
| 7 | Interface no Windows (WebDriver) | `node tests/e2e/ui-windows.mjs` | ✅ 13 de 13 (2 novos: lista do plugin; clique abre aba `k8s-auditor`) |

**Saída do teste 6:**
```
tools: ['spawn_agents', 'available_agents', 'list_agents', 'wait_for_agents', 'read_agent_result', 'send_to_agent', 'close_agent']
[ERRO] available_agents sem pasta: nenhuma pasta de agentes configurada no Colmeia; o usuário escolhe em Meus agentes, na barra esquerda
[ERRO] spawn sem campo agent (Claude genérico): argumentos inválidos: missing field `agent`
[ERRO] spawn agente que não é meu: agente 1: agente 'general-purpose' não existe em C:\meus-agentes; disponíveis: azure-architect, finops-azure, k8s-auditor, log-hunter
[ok  ] spawn k8s-auditor: {"agents": [{"agent": "meus-agentes:k8s-auditor", "cwd": "C:\\Colmeia", "id": 1, "name": "k8s-auditor"}], ...}
linha de comando do claude: claude.exe --settings ...\run-agtest\agents-settings.json --plugin-dir C:\meus-agentes --agent meus-agentes:k8s-auditor --no-chrome --permission-mode default --append-system-prompt "..."
  wait: {"agents": [{"id": 1, "name": "k8s-auditor", "status": {"state": "done"}}], "settled": true}
[ok  ] read_agent_result: {"id": 1, "result": "OK-COLMEIA Auditor SRE de clusters AKS", "status": {"state": "done"}}
```

**Não coberto:**
- e2e do Linux (CI só Windows por enquanto).
- Restaurar sessão com painel de agente: o campo é salvo e repassado (`restore_session` → `App::spawn`), sem teste
  automático da reabertura com `--resume` + `--agent`.
- Os agentes em trabalho real (cluster/Azure): as skills apontam para `scripts/*.sh` e `references/*.md` que
  **não existem** no pacote (as pastas vieram vazias também no `.claude.zip`).

## Abordagens consideradas

| Abordagem | Decisão | Motivo |
|---|---|---|
| Plugin numa pasta do usuário + `--plugin-dir` só nos painéis de agente | ✅ adotada | escolha do usuário; não mexe no `~/.claude` nem nos projetos |
| Pasta de projeto com `.claude/` | ❌ | agentes só existiriam naquela pasta |
| Copiar para `~/.claude` | ❌ | não é isolado; vale em todo Claude |
| Permissões dentro do plugin | ❌ | testado: o Claude ignora |
| Segundo `--settings` só com as permissões | ❌ | testado: vale só o último; os hooks (status) sumiriam |
| `spawn_agents` aceitar agente opcional | ❌ | o usuário quer que o Colmeia nunca abra Claude genérico |
| Plugin também no Claude aberto à mão | ❌ | mantém o isolamento; agente se abre por **Meus agentes** |
| Responder a pergunta do navegador pelo usuário | ❌ | decisão dele sobre o próprio navegador; `--no-chrome` só nos agentes |

## Estado final

- Pasta dos agentes: `C:\meus-agentes` (escolher em **Meus agentes** → ícone de pasta; fica em `%APPDATA%\Colmeia\config.json`).
- MCP: 7 ferramentas; `spawn_agents` exige `agent`; `available_agents` lista os agentes.
- Ainda não instalado: precisa de versão nova (instalador) para valer no Colmeia do dia a dia.

## Pendências

- [ ] Escrever (ou trazer) `scripts/` e `references/` das 4 skills.
- [ ] Ajustes no pacote: `kubectl version --short` não existe no kubectl ≥ 1.28; `python3`/`sh` no Windows;
      `argument-hint` do `azure-cost-finops` tem um ID de assinatura real; `disable-model-invocation: true` nessa skill
      ainda não foi testado com o pré-carregamento pelo agente `finops-azure`.
- [ ] `deny` por padrão de texto não cobre variações (`kubectl get secret x --output=yaml`,
      `az keyvault secret download`): a garantia de leitura é a credencial.
- [ ] Gerar versão nova e instalar.
