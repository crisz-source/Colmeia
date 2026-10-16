# Playbook Auditar: limite de 6 agentes e regras novas

- **Data:** 2026-10-16
- **Status:** concluído (falta o usuário instalar o build novo)
- **Arquivos tocados:** `src-tauri/src/playbooks.rs`, `docs/MANUAL.md`, `docs/DEVOPS.md`, `excalidraw/gerar_10_auditar_regras.py`, `excalidraw/10-auditar-regras.excalidraw`, `excalidraw/README.md`

## Objetivo
O usuário pediu uma revisão do prompt do playbook **Auditar cluster**. Depois, pediu
para subir o limite para 6 agentes e aplicar as melhorias sugeridas:
1. parar quando a leitura do cluster falha (token vencido, `Forbidden`);
2. sem P0/P1, não abrir agentes;
3. agrupar achados pela causa, não um agente por achado;
4. critério de prioridade em vez de "P1 mais graves";
5. GitOps (o HML tem Argo CD com `selfHeal`): correção no Git;
6. marcar cada causa como confirmada ou hipótese;
7. tirar a contradição "propor a correção" × "nunca proponha executar".

## Plano executado
1. Conferir se há limite de agentes no código: não há (só `MAX_PANES = 16`,
   `app.rs:19`). O limite vale pelo prompt.
2. Conferir o que o `k8s_audit` do MCP devolve quando a leitura falha: o relatório
   serializado com a lista `erros` (`k8s.rs:100`, `mcp.rs:132-147`). O texto
   "AUDITORIA INCOMPLETA" só existe no `colmeia-cli`, por isso a regra cita o campo `erros`.
3. `MAX_AGENTS = 6` em `playbooks.rs`; regras 1, 5, 6, 7 e o teto em `RULES`
   (valem para os quatro playbooks); regras 2, 3 e 4 no prompt do Auditar.
4. Teste novo, suíte inteira, clippy, build de release e conferência do texto no executável.
5. MANUAL 6.1 e tabela do DEVOPS atualizados.

Decisão: o teto de 6 vai para `RULES` (todos os playbooks), mas Incidente (4) e
Comparar (3) continuam com seus limites próprios, que já ficam abaixo de 6. O
pedido foi sobre a mensagem do Auditar.

## Problemas encontrados
Nenhum.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | regras novas, teto igual à constante, "propor" removido, Auditar com 6 e agrupamento | `cargo test -p colmeia playbooks` | ✅ 3 passed (1 novo) |
| 2 | suíte inteira | `cargo test -p colmeia` | ✅ 73 passed |
| 3 | lint | `cargo clippy -p colmeia --all-targets` | ✅ 2 avisos, os dois em `k8s.rs:543` e `:955`, que já existiam |
| 4 | build de release | `npm run tauri build` | ✅ exit 0, `.msi` e `-setup.exe` |
| 5 | texto novo dentro do executável | busca no `target\release\colmeia.exe` | ✅ "Nunca abra mais de 6 agentes", "Agrupe os achados" e "repositório Git" presentes; "no máximo 4 agentes" ausente |
| 6 | diagrama | `python gerar_10_auditar_regras.py` | ✅ 37 elementos, 1470×852 |

**Não coberto:** rodar o playbook com um Claude real depois da mudança. Não dá
para fazer sem fechar o Colmeia em uso, e esta sessão roda dentro dele. Para
testar: instalar o `-setup.exe`, clicar em **Auditar cluster** no
`aks-app-hml-leitura` e conferir (a) agentes ≤ 6, (b) achados repetidos
agrupados, (c) "confirmada/hipótese" no resumo. Para o caso de parada:
repetir com o token vencido. O resultado esperado é parar sem abrir agentes.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Teto em `RULES` + constante usada no prompt e checada no teste | ✅ adotada | um número só; o teste trava `RULES` e a constante juntos |
| Limitar `spawn_agents` no código para orquestradores de playbook | ❌ por ora | mudança maior (MCP + marca `COLMEIA_ORQUESTRADOR`); o pedido foi no prompt. Fica como pendência se o modelo passar do limite |
| Mudar Incidente e Comparar para 6 | ❌ | fora do pedido; os limites deles já ficam abaixo do teto |
| Regra de parada procurar o texto "AUDITORIA INCOMPLETA" | ❌ | o MCP não devolve esse texto, só o campo `erros` |

## Estado final
Prompt novo do Auditar em `src-tauri/src/playbooks.rs`; instalador em
`target\release\bundle\nsis\Colmeia_0.1.0_x64-setup.exe`.

## 2026-10-16 (mais tarde): limite de volta para 4
O usuário achou 6 agentes demais e pediu para voltar a 4. Só mudou o número:
`MAX_AGENTS = 4` e "Nunca abra mais de 4 agentes" em `RULES`, MANUAL 6.1,
DEVOPS e o diagrama 10. As outras regras continuam.

| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | suíte (o teste trava `RULES` e a constante juntos) | `cargo test -p colmeia` | ✅ 73 passed |
| 2 | nenhum "6 agentes" sobrando | busca em `playbooks.rs`, MANUAL, DEVOPS, gerador do diagrama | ✅ 0 ocorrências |
| 3 | build e texto no executável | `npm run tauri build` + busca | ✅ exit 0; "mais de 4 agentes" True, "mais de 6 agentes" False |

## Pendências
- [ ] Usuário: instalar o `-setup.exe` novo (18:28) e rodar o Auditar uma vez (roteiro em "Não coberto"; o teto agora é 4).
- [ ] Se o orquestrador desrespeitar o teto, impor o limite no `spawn_agents` (código), não só no prompt.
