# Diagrama draw.io da arquitetura com os agentes de hoje

- **Data:** 2026-10-28
- **Status:** concluído
- **Arquivos tocados:** `drawio/colmeia-arquitetura.drawio`

## Objetivo
Um diagrama em draw.io da arquitetura do Colmeia, com ícones de agentes
buscados na internet e os 4 agentes atuais do plugin `meus-agentes`
(`finops-azure`, `azure-architect`, `k8s-auditor`, `log-hunter`).

## Plano executado
1. Arquitetura lida de `docs/ARQUITETURA.md` e do README; agentes e regras
   lidos com `available_agents` (pasta `C:\meus-agentes`).
2. Ícones:
   - Tabler Icons 3.19.0 (MIT), pelo jsDelivr: `robot` (um por agente, na cor
     dele), `user-circle`, `terminal-2`, `plug-connected`, `hexagons`, `coin`,
     `building-skyscraper`, `topology-star-3`, `file-search`, `folder-cog`,
     `report-analytics`.
   - Azure Architecture Icons da biblioteca do próprio draw.io
     (`jgraph/drawio`, `img/lib/azure2/...`): Cost Management, Policy,
     Kubernetes Services, Log Analytics.
3. Gerador Python (descartável, no scratchpad) que embute cada SVG como
   `data:image/svg+xml,<base64>`: o arquivo abre sem internet e fora do draw.io
   oficial (extensão do VS Code, app desktop, app.diagrams.net).

## Problemas encontrados
Nenhum bug. Ajuste de layout: a seta "resultado" (relatório → orquestrador)
cruzaria a legenda no traçado ortogonal; foi retirada, o passo 5 da legenda
cobre o retorno.

## Testes feitos
| # | O que testa | Resultado |
|---|---|---|
| 1 | XML bem formado (`ElementTree`) | ✅ 46 células |
| 2 | Toda seta aponta para células existentes | ✅ 9 setas, 0 quebradas |
| 3 | Os 18 ícones embutidos decodificam como base64 | ✅ |
| 4 | Prévia do layout (mesmas coordenadas em HTML, print com Edge headless) | ✅ sem sobreposição |

**Não coberto:** não há draw.io instalado nesta máquina, então a abertura no
próprio draw.io não foi feita aqui. Abrir `drawio/colmeia-arquitetura.drawio`
na extensão "Draw.io Integration" do VS Code ou em app.diagrams.net.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| SVG embutido em data URI | ✅ adotada | arquivo autossuficiente, abre offline |
| Referenciar `img/lib/azure2/...` sem embutir | ❌ | só funciona dentro do draw.io |
| Stencil `mxgraph.kubernetes` | ❌ | nome do stencil não confirmado; AKS (Azure) atende e foi verificado |
| Lucide `bot` como ícone de agente | ❌ | Tabler `robot` tem o mesmo traço dos demais ícones Tabler usados |

## Versão 2: as 8 ferramentas do MCP (`drawio/colmeia-arquitetura-2.drawio`)
Pedido: incluir as 8 ferramentas que o `colmeia mcp` entrega. O arquivo 1 ficou
intacto. Bloco novo acima da coluna da esquerda, ligado ao `colmeia mcp`, na
ordem de uso: `available_agents`, `spawn_agents`, `list_agents`,
`wait_for_agents`, `read_agent_result`, `send_to_agent`, `close_agent`,
`build_full_report`.

| # | O que testa | Resultado |
|---|---|---|
| 1 | Nomes iguais aos de `src-tauri/src/mcp.rs` (`grep '"name"'`) | ✅ os 8 conferem |
| 2 | XML e referências das setas | ✅ 58 células, 10 setas, 0 quebradas |
| 3 | 19 ícones embutidos decodificam | ✅ |
| 4 | Prévia do layout | ✅ depois de encurtar 2 descrições que quebravam linha |

Observação: a primeira releitura da prévia mostrou a imagem antiga (cache da
leitura pelo mesmo nome de arquivo); o `.drawio` e o HTML já estavam novos
(conferido com `grep` e horário). Ler com outro nome resolveu.

## Versão 3: mais organizada (`drawio/colmeia-arquitetura-3.drawio`)
Pedido: o mesmo conteúdo da versão 2, mais organizado. As versões 1 e 2 ficaram
intactas.

- 4 colunas com título, lidas da esquerda para a direita: QUEM PEDE → PONTE
  MCP → APP COLMEIA → O QUE É LIDO.
- Grade fixa: as 4 linhas de agente (y = 130, 268, 406, 544; altura 120)
  alinham os cards com os alvos, e a primeira linha liga Você → Claude Code →
  colmeia mcp → app em linha reta.
- As 8 ferramentas ficam na coluna do MCP, uma embaixo da outra, com o nome e a
  função.
- As setas são numeradas de 1 a 5, e a legenda "Como um pedido anda" segue os
  mesmos números.
- A pasta `C:\meus-agentes` (entrada) e o relatório completo (saída) ficam
  embaixo do app, com setas verticais (`exitX`/`entryX` calculados).

| # | O que testa | Resultado |
|---|---|---|
| 1 | XML e referências das setas | ✅ 61 células, 10 setas, 0 quebradas |
| 2 | 19 ícones embutidos decodificam | ✅ |
| 3 | As 8 ferramentas estão no arquivo | ✅ 8 de 8 |
| 4 | Prévia do layout | ✅ depois de 3 ajustes de texto (relatório, subtítulo do mcp, altura da legenda) |

Problema de ferramenta: um heredoc do Bash com aspas misturadas no texto falhou
(`unexpected EOF while looking for matching '"'`). O corpo do gerador foi
escrito com a ferramenta de escrita de arquivo e concatenado.
