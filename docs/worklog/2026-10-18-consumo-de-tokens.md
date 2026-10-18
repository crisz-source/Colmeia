# Consumo de tokens do Colmeia

- **Data:** 2026-10-18
- **Status:** concluído no código (itens 2, 4 e 5); falta gerar e instalar uma versão nova
- **Arquivos tocados:** `src-tauri/src/app.rs`, `src-tauri/src/agents.rs`, `src-tauri/src/mcp.rs`,
  `~/.claude/CLAUDE.md` (exceção para sub-agente), `excalidraw/20-tokens.excalidraw`,
  `excalidraw/gerar_20_tokens.py`, `excalidraw/README.md`

## Objetivo
O usuário percebeu que o Colmeia gasta muito token. Descobrir onde, com medição, e
propor cortes que não tirem a segurança nem a qualidade da investigação.

## Plano executado
1. Ler `mcp.rs`, `agents.rs`, `playbooks.rs` e a montagem da linha de comando em `app.rs`.
2. Medir o tamanho real dos resultados das ferramentas do Colmeia nas transcrições
   em `~/.claude/projects/*/*.jsonl`.
3. Medir o uso de tokens (campo `usage`) de duas sessões reais de agente.
4. Medir o JSON de uma auditoria real de PROD por campo e por severidade.

## Medições

### Resultados das ferramentas (todas as transcrições)
```
read_agent_result      chamadas=  24  total=    95.8 KB  media=   4.0 KB
k8s_audit              chamadas=  10  total=    75.9 KB  media=   7.6 KB
wait_for_agents        chamadas=  20  total=    71.5 KB  media=   3.6 KB
spawn_agents           chamadas=  11  total=     7.9 KB  media=   0.7 KB
```

### Sessões de agente (abertas por spawn_agents)
```
d710682b: modelo claude-opus-5-5, 11 chamadas à API, 1ª chamada ~43 mil tokens de entrada
          soma de entrada 584.310 tokens, saída 7.532; ferramentas: Skill(fluxo-rigoroso) + 5 PowerShell
b3355727: 6 chamadas, entrada 303.766, saída 4.615; ferramentas: Skill(fluxo-rigoroso) + 2 PowerShell
skill fluxo-rigoroso carregada: 22.840 bytes, reenviada em toda chamada seguinte
```

### Auditoria real de PROD (`k8s-aks-app-prod-leitura-20261017-230637.json`)
```
106 achados: 16 P1, 90 P2
P0/P1: 6.758 bytes   P2: 40.449 bytes (81% do resultado)
JSON indentado 49.909 bytes, compacto 42.539
```

## Problemas encontrados

### 1. Agente custa ~40 mil tokens por chamada à API antes de fazer qualquer coisa
- **Sintoma:** agente que rodou 5 comandos consumiu 584 mil tokens de entrada.
- **Causa raiz:** o agente é uma sessão Claude Code completa: modelo padrão (Opus),
  todos os MCPs do usuário (inclusive o próprio Colmeia), e o `CLAUDE.md` global, que
  manda carregar `fluxo-rigoroso` em toda tarefa técnica. Uma investigação de 5 comandos
  vira processo completo (skill de 22 KB no contexto em todas as chamadas seguintes).
  `app.rs` não passa `--model` nem `--strict-mcp-config` para agentes, só para o orquestrador.
- **Como cheguei nela:** campo `usage` e chamadas `Skill` nas transcrições acima.

### 2. `wait_for_agents` repete a tarefa inteira de cada agente a cada espera
- **Sintoma:** 3,6 KB por chamada, chamada em laço até `settled=true`.
- **Causa raiz:** `agents::wait` serializa o `PaneView` completo (task, credentials,
  cwd, claude_session, kube...). O orquestrador só precisa de id, nome e status.
- **Como cheguei nela:** maior resultado real (6 KB) mostra `task` e `credentials` de cada agente.

### 3. `k8s_audit` devolve todos os P2 ao modelo
- **Sintoma:** 81% do resultado é P2.
- **Causa raiz:** `MAX_FINDINGS_RETURNED` corta só acima de 150; os playbooks só agem em
  P0/P1, e o relatório salvo já contém tudo.
- **Como cheguei nela:** quebra por severidade acima.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Medir antes de cortar | ✅ adotada | evita cortar onde não pesa |
| Encurtar `INSTRUCTIONS`/descrições das ferramentas | ❌ descartada | ~2 KB, uma vez por sessão; ganho pequeno frente aos três itens acima |
| Reduzir `read_agent_result` | ❌ descartada | é a resposta do agente, o conteúdo útil |

## Solução (o usuário escolheu os itens 2, 4 e 5)
Os itens 1 (Sonnet nos agentes), 3 (`--strict-mcp-config` nos agentes) e 6 (JSON compacto)
ficaram de fora por escolha do usuário.

- **Item 2, agente enxuto:** `agents::SUBAGENT_PROMPT` vai no `--append-system-prompt` de
  todo painel `Origin::Agent`. `app::appended_prompt` junta política de cluster/Azure e
  esse aviso num argumento só, para não depender de o Claude Code aceitar a flag repetida.
  O `CLAUDE.md` global ganhou a exceção correspondente. Sem ela, o `CLAUDE.md`, que se
  declara prioritário, continuaria mandando carregar a skill (foi o que fez o agente
  carregá-la mesmo com a política já dizendo "não grave arquivos").
  O orquestrador de playbook (`Origin::User`) não recebe o aviso.
- **Item 4, `wait_for_agents`:** `agents::brief` devolve só `id`, `name`, `status` (o status
  do `needs_you` traz motivo e mensagem). `list_agents` continua com o painel completo.
- **Item 5, `k8s_audit`:** `mcp::count_p2` tira os P2 de `achados` e de
  `comparacao.novos/resolvidos` e põe `p2_por_regra` / `<lista>_p2_por_regra`, mais
  `p2_nota` (diferente com `save false`, quando os P2 não ficam em lugar nenhum).
  `resumo` continua contando todos. O teto de 150 passa a valer para P0/P1.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Suite inteira | `cargo test -p colmeia` | ✅ 124 passaram |
| 2 | Aviso de sub-agente só em agente, junto com a política do Azure | `app::prompt_tests::agente_do_mcp_...` | ✅ |
| 3 | Espera devolve 3 campos, sem tarefa/credenciais, com a mensagem do needs_you | `agents::tests::espera_devolve_...` | ✅ |
| 4 | P2 contados por regra (regra vazia cai no título), comparação, teto de 150, sem P2 sem nota | `mcp::tests::auditoria_devolve_...` | ✅ |
| 5 | Ganho nos payloads reais (simulação em Python das mesmas regras) | ver abaixo | ✅ |
| 6 | clippy | `cargo clippy -p colmeia --all-targets` | ⚠️ 2 avisos, ambos em `k8s.rs:710` e `k8s.rs:1125`, já existiam |

```
test app::prompt_tests::agente_do_mcp_recebe_o_aviso_de_sub_agente_junto_com_a_politica ... ok
test agents::tests::espera_devolve_so_id_nome_e_status_sem_repetir_a_tarefa ... ok
test mcp::tests::auditoria_devolve_p0_p1_inteiros_e_p2_contados_por_regra ... ok
test result: ok. 124 passed; 0 failed
k8s_audit PROD: 49909 -> 8265 bytes
wait_for_agents (maior real, 4 agentes): 6980 -> 527 bytes
```

### Problema no caminho: teste novo que não rodava
- **Sintoma:** o teste novo do `app.rs` não aparecia na saída do `cargo test`.
- **Causa raiz:** o módulo `tests` do `app.rs` é `#[cfg(all(test, unix))]` (precisa de PTY),
  então no Windows nem compila.
- **Solução:** módulo próprio `prompt_tests` com `#[cfg(test)]`, porque a lógica é pura.
- **Observação:** `teto_do_orquestrador_...` também está nesse módulo só-unix e não roda no
  Windows; não mexi, já que é fora do escopo.

**Não coberto:** sessão real de agente com a versão nova. O app instalado é o 0.4.0, e o
`colmeia mcp` que o Claude Code usa é o executável instalado: o ganho só aparece depois
de gerar e instalar uma versão nova. Para confirmar, abrir um playbook e conferir que os
agentes não chamam `Skill(fluxo-rigoroso)` e que a 1ª chamada à API fica abaixo dos ~43 mil tokens.

## Pendências
- [ ] Gerar e instalar uma versão com esta mudança, e conferir numa sessão real de agente.
- [ ] `docs/REGRAS.md` não descreve o formato de saída de `wait_for_agents`/`k8s_audit`;
  não editei porque o arquivo tem mudanças não commitadas de outra sessão.
- [ ] Nada foi commitado (não foi pedido). Há trabalho de outra sessão no diretório
  (`azure.rs`, `README.md`, v0.5.0): commitar só os três `.rs` deste trabalho.

## Diagrama
`excalidraw/20-tokens.excalidraw` (42 elementos, 1670x922, validado pelo gerador).
