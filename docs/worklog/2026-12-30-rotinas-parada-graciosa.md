# 2026-12-30 — Rotinas: parada graciosa perto do limite (0.12.12)

## Contexto
Dica do Markus (LinkedIn, mesma pessoa da trava de recursos → 0.12.6): dar um
tempo máximo por rodada; perto do limite, a rodada para de começar coisa nova,
anota o que faltou, e a próxima começa por ali — para que uma tarefa travada não
segure o resto do dia.

## Diagnóstico
Investigando `src-tauri/src/rotinas.rs`, a maior parte já existia:
- Teto por rodada: `MAX_RUN = 2h`, ajustável por `COLMEIA_ROTINA_LIMITE_S`.
- Carry-over: o agente grava `<estado>…</estado>` no fim; `build_prompt` entrega
  o estado da rodada anterior; `extract_state` salva em `rotinas/estado/<id>.md`.
- Trava (0.12.6) + `STALE_LOCK_SECS` impedem que uma rodada travada bloqueie as
  seguintes.

**Gap:** o teto era um **kill seco** e o agente **não sabia seu orçamento de
tempo**. Se a rodada se estendia, era cortada antes de escrever o `<estado>` (só
salvo se aparecer no texto final), e a próxima **refazia** o trabalho.

## Mudança
Tudo em `src-tauri/src/rotinas.rs`:
- Novos `const SOFT_MARGIN` (10 min) e `MIN_BUDGET` (5 min).
- Helpers `run_limit()` (limite efetivo), `budget_from(limit)` (limite − margem,
  com piso) e `budget_minutes()`.
- `build_prompt` recebe `budget_min` e ganha a **regra 7**: avisa o orçamento e
  manda, perto do limite, parar de começar itens novos, fechar o que está aberto
  e gravar o `<estado>` com o pendente.
- Call site passa `budget_minutes()`; o deadline do kill usa `run_limit()`.
- Mensagem de timeout mostra o limite real (antes "2 horas" fixo).

O kill no limite segue como rede de segurança.

## Teste (evidência)
`cargo test -p colmeia --lib rotinas` → 12 passed, 0 failed. Inclui:
- `orcamento_desconta_margem_com_piso`: `budget_from(MAX_RUN)=110`,
  `budget_from(120s)=5` (piso), `budget_from(SOFT_MARGIN)=5`,
  `budget_from(1h)=50`.
- `pedido_traz_regras_estado_e_pedido`: o prompt contém "cerca de 110 minutos".

## Pendente
- Opcional (fase 2): teto de tempo configurável **por rotina** (campo no struct
  `Rotina` + UI), caso o usuário queira limites diferentes por rotina.
