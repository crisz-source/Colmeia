# Documentação: arquitetura, padrões de agentes, mercado e roteiro DevOps

- **Data:** 2026-10-16
- **Status:** concluído
- **Arquivos tocados:** `docs/ARQUITETURA.md` (novo), `docs/MERCADO.md` (novo), `docs/ROADMAP-DEVOPS.md` (novo), `docs/WINDOWS.md`, `docs/worklog/2026-10-15-f8-porte-windows.md`, `README.md`

## Objetivo
O usuário pediu para registrar no repositório o que até então só existia nas
conversas: como o Colmeia funciona por dentro, padrões de uso de agentes,
mercado e relação com o ShellGrid, roteiro para DevOps/infra (com as
sugestões **exatamente** como foram enviadas), e a confirmação de que o
Windows funciona.

## O que foi registrado e onde
| Assunto | Onde |
|---|---|
| Arquitetura (app, `colmeia mcp`, `colmeia hook`, canal local), ferramentas usadas, mapa do código | `docs/ARQUITETURA.md` |
| "Oferecer e repassar ferramentas": conversa MCP real (`initialize`, `tools/list`, `tools/call`) e a ponte até o app | `docs/ARQUITETURA.md` |
| Passo a passo do pedido real kuririn/goku (Windows) | `docs/ARQUITETURA.md` |
| Padrões: dividir e juntar, sequência, revisão, competição, ida e volta; quando vale | `docs/ARQUITETURA.md` |
| Ferramentas parecidas, comparação com subagentes, diferenciais, relação com o ShellGrid | `docs/MERCADO.md` |
| Roteiro DevOps/infra (segurança, ferramentas, relatórios) com as tabelas do usuário sem alteração, ordem recomendada, usos no APP, cuidados, prompt de exemplo | `docs/ROADMAP-DEVOPS.md` |
| Windows: de "não testado" para **funcionando** (confirmação do usuário após `90833ab`), tabela de problemas corrigidos | `docs/worklog/2026-10-15-f8-porte-windows.md`, `docs/WINDOWS.md`, `README.md` |

## Observações
- O panorama de mercado é do conhecimento até meados de 2026, sem pesquisa atualizada (anotado no próprio documento).
- A conversa MCP em `ARQUITETURA.md` foi capturada do `colmeia mcp` real (release), não reconstruída de memória.
- Ícone novo e imagens do instalador no Windows (`a3de86a`): confirmados pelo usuário depois deste registro.

## Testes feitos
Nenhum código alterado. Conferência: links do README apontam para arquivos existentes; os commits citados existem (`git log`).
