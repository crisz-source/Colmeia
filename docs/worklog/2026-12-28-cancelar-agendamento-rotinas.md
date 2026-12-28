# 2026-12-28 — Cancelar agendamento de um agente (Rotinas)

## Pedido
No diálogo de uma rotina, ter a opção **"Cancelar agendamento"**: ao clicar,
**todas as rotinas daquele agente** param de rodar sozinhas.

## Decisão
Parar ≠ apagar. "Cancelar agendamento" marca cada rotina do agente como inativa
(desmarca "Rodar nos horários") e tira a tarefa do Agendador do Windows, mas
mantém a rotina, o histórico e as configurações. Reversível: basta remarcar
"Rodar nos horários" (ou salvar a rotina ativa de novo).

## Implementação
- **`src-tauri/src/rotinas.rs`**: `cancel_agent(agente) -> Result<usize>` —
  percorre a lista, marca `ativa = false` nas rotinas daquele agente que estavam
  ativas, salva e chama `unschedule(id)` em cada uma. Devolve quantas pararam
  (0 se o agente não tinha nenhuma agendada).
- **`src-tauri/src/lib.rs`**: comando `routines_cancel_agent(agente)`.
- **`index.html` / `src/rotinas.ts`**: botão `#rt-cancel-agent` no rodapé do
  diálogo, só visível quando o agente da rotina em edição tem ≥1 rotina ativa.
  Confirmação em dois cliques (`armed`, "Confirmar: parar N do agente X"). Após
  cancelar, recarrega a lista e reabre a rotina (o checkbox reflete o novo
  estado) e mostra o resumo.

## Testes
- `tsc` limpo; `cargo test -p colmeia --lib rotinas`: 11 passed.
- e2e Windows (`tests/e2e/ui-windows.mjs`): novo caso "rotinas: Cancelar
  agendamento para tudo do agente, sem apagar nada" — cria 2 rotinas do mesmo
  agente, cancela, confere que as 2 ficaram inativas e nenhuma foi apagada, e que
  o botão some quando não há mais rotina ativa do agente.

## Versão
É a **0.12.11** sozinha. O backup no Google Drive foi separado para a **0.12.12**
(a pedido do usuário, 2026-12-28), porque depende do acesso dele ao GitHub para
criar o secret `DRIVE_CLIENT_SECRET`. O trabalho do Drive está preservado na
branch local `drive-0.12.12` (commit b30c993), para retomar depois.
