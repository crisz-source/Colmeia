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
