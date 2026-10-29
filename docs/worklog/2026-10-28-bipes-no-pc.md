# Bipes ("pipipi") no PC: é o Colmeia?

- **Data:** 2026-10-28
- **Status:** concluído (o Colmeia foi descartado; a fonte real ficou em aberto)
- **Arquivos tocados:** nenhum arquivo do projeto. Teste temporário
  `crates/colmeia-core/tests/zz_bel_tmp.rs` criado e apagado.

## Objetivo
O usuário ouve às vezes vários bipes seguidos ("pipipi") e quer saber se o
Colmeia é a origem.

## Hipóteses e como cada uma caiu
O Colmeia só teria três caminhos para fazer barulho:

| # | Caminho | Evidência | Resultado |
|---|---|---|---|
| 1 | Código que toca som (BEL, `Audio`, `beep`) | grep em `src/` e `crates/`: nenhum | ❌ não existe |
| 2 | Toast do Windows (`src/notify.ts`, agente em `needs_you` com janela sem foco) | histórico de notificações do Windows (`wpndatabase.db`, cópia): todos os toasts de `dev.colmeia.app` têm `<audio silent="true"/>` | ❌ silenciosos |
| 3 | BEL do Claude Code dentro do painel: o conhost do ConPTY tocar o bipe do sistema | teste real pelo `PaneManager` + medidor de pico da saída de áudio | ❌ sem som |
| 4 | BEL chegar no xterm.js e ele tocar | `@xterm/xterm` 6.0.0 não tem `bellSound`/`Audio`, só o evento `onBell`, que o Colmeia não usa | ❌ sem som |

## Testes feitos
| # | O que testa | Resultado |
|---|---|---|
| 1 | Controle negativo: medidor 4 s sem nada | nenhum pico |
| 2 | 5 BEL pelo ConPTY do Colmeia (PowerShell dentro do `PaneManager`) | 6 BEL chegaram ao painel; **nenhum pico** de áudio |
| 3 | Controle positivo: `SystemSounds.Beep` e o wav de notificação | pico 0,19 → 0,35: o medidor detecta som |

```
23:34:39.940 BEL recebido no painel ... (x6)
test bel_pelo_conpty ... ok
fim                      <- medidor: nenhum pico > 0,01 durante o teste
---
23:34:57.560 tocando SystemSounds.Beep
23:34:57.850 pico=0,346
```

Medidor: `IAudioMeterInformation` do endpoint de saída padrão, amostra a cada
50 ms, limiar 0,01.

**Não coberto:** o BEL emitido pelo próprio Claude Code em sessão real não foi
capturado; o teste usou BEL sintético pelo mesmo caminho (ConPTY → painel), o
que cobre o mecanismo.

## Suspeitos fora do Colmeia
- Toasts do BlueStacks (20:19, 20:46, 22:11, 22:16) **sem** `silent`: tocam o
  som padrão de notificação.
- Discord (6 processos), Chrome (43), Steam abertos: todos tocam sons curtos.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Medir o pico de áudio durante o BEL | ✅ adotada | dá prova objetiva, não depende de ouvir |
| Ler o histórico de notificações do Windows | ✅ adotada | mostra o atributo de áudio de cada toast |
| Desligar notificações do Colmeia "por garantia" | ❌ descartada | já são silenciosas; seria remendo sem causa |

## Diagrama
`excalidraw/27-bipes-no-pc.excalidraw` (gerador `excalidraw/gerar_27_bipes.py`).

## Pendências
- [ ] Identificar a fonte real: rodar um monitor que, ao detectar pico, registra
  quais sessões de áudio (processos) estão ativas naquele instante.
