# F2: status dos agentes

- **Data:** 2026-10-15
- **Status:** concluído
- **Arquivos tocados:** `crates/colmeia-core/src/{status.rs,pane.rs,lib.rs}`, `crates/colmeia-core/tests/{pty.rs,trust_fixture.rs,fixtures/}`, `src-tauri/src/{hook_cli.rs,control.rs,paths.rs,app.rs,lib.rs,main.rs}`, `src/{status.ts,workspace.ts,app.ts}`, `tests/e2e/{fake-claude.py,colmeia.mjs}`

## Objetivo
Cada painel do Claude mostra **trabalhando / concluído / precisa de você**; a
barra lateral mostra o progresso; quando um agente precisa de você, o app
avisa e leva até ele; o diálogo "trust this folder" só o usuário responde.

## Fontes
Documentação oficial do Claude Code (hooks, CLI, settings), consultada em
2026-10-15: https://code.claude.com/docs/en/hooks.md,
https://code.claude.com/docs/en/cli-reference.md. Pontos usados:
- `Stop` traz `last_assistant_message` (o transcript é formato interno e
  instável; não é lido).
- `Notification` traz `notification_type` (`permission_prompt`,
  `idle_prompt`, `elicitation_dialog`, `agent_needs_input`, ...).
- Hook com código ≠ 0 ou que estoura o tempo não bloqueia o Claude
  (exceto código 2, que bloqueia). O handler do Colmeia sempre sai com 0.
- `claude --settings <arquivo>` acrescenta configurações só àquela sessão.
  Assim os hooks do Colmeia valem só nos Claudes que ele abre; o
  `~/.claude/settings.json` do usuário não é tocado.

## Decisões
| Decisão | Motivo |
|---|---|
| Transições de status como funções puras (`status.rs`) | Testáveis sem processo; o `PaneManager` só aplica |
| Histórico, destino da saída e status sob uma trava (`PaneState`) | `attach` troca o destino de forma atômica: nenhum byte perdido nem repetido (teste com 20 mil linhas numeradas durante a saída) |
| `attach(id, sink)` devolve o histórico | Serve a três casos com um mecanismo: painel aberto pelo MCP (nasce no backend antes da tela), janela destacada (F4), devolver ao grid |
| `idle_prompt` depois de concluído não vira "precisa de você" | É o Claude ocioso esperando a próxima instrução, não um pedido |
| `Stop` com `stop_hook_active: true` conta como "trabalhando" | Outro hook mandou continuar; não é o fim |
| Diálogo de confiança detectado pelo texto da tela | Verificado: nenhum hook dispara antes de aceitar (problema 1) |
| Diálogo resolvido quando o usuário aperta Enter no painel | Depois de aceitar, nenhum hook garante avisar (sem prompt inicial, nada dispara) |

## Problemas encontrados

### 1. Hooks rodam antes do diálogo de confiança? (não documentado → testado)
- **Pergunta:** a documentação não diz se hooks de `--settings` rodam numa sessão interativa antes de o usuário aceitar a confiança da pasta.
- **Teste:** `claude --settings <hooks que gravam em arquivo>` num PTY, numa pasta nova, por 12 s, sem responder ao diálogo (Claude Code 2.1.270).
- **Resultado:** `hooks.log` vazio. **Nenhum hook (nem SessionStart) dispara antes da aceitação.** O diálogo só pode ser detectado pela tela.

### 2. Detector de confiança falhava com a tela chegando em pedaços
- **Sintoma:** com os bytes reais do diálogo (fixture) entregues em pedaços: 1 e 3 bytes → **0** detecções; 7 e 64 bytes → **2** detecções.
- **Causa raiz (dois defeitos):**
  - (A) O normalizador não guardava estado entre pedaços. Um `ESC` no fim de um pedaço deixava o `[8G` do pedaço seguinte ser lido como texto (`[8g`), quebrando a frase. Também partia caracteres UTF-8 (via `from_utf8_lossy` por pedaço).
  - (B) Eu procurava frases que aparecem juntas no mesmo diálogo ("one you trust" e "trust this folder"): uma aparição contava duas vezes.
- **Como cheguei nela:** contagem de detecções por tamanho de pedaço (acima). Captura real mostrou que a TUI posiciona cada palavra com CSI `G` (`Quick\x1b[8Gsafety\x1b[15Gcheck:`), sem espaços.
- **Solução:** normalizador byte a byte com máquina de estados (Ground/Esc/Csi/Osc/OscEsc) e buffer de UTF-8 incompleto; uma frase por versão do diálogo (`yes, i trust this folder`; `do you trust the files` para 1.x).
- **Prevenção:** `tests/trust_fixture.rs` com os bytes reais do Claude Code 2.1.270 (`tests/fixtures/trust-dialog-claude-2.1.270.bin`), em pedaços de 1/3/7/64 bytes, exigindo exatamente 1 detecção; teste unitário com sequência e UTF-8 partidos byte a byte.

### 3. "Fake-claude órfão" depois de fechar o app (alarme falso)
- **Sintoma:** depois da suíte e2e, `pgrep -f fake-claude.py` ainda achava um processo, em `do_wait`, por vários segundos.
- **Causa raiz:** o `pgrep -f` casava com a linha de comando do **próprio shell de verificação** (que continha `COLMEIA_CLAUDE_BIN=.../fake-claude.py`), não com um painel.
- **Como cheguei nela:** a árvore do processo "sobrante" era Xvfb + dbus-run-session (o shell do teste). Contando só processos `python3` cuja cmdline é o fake-claude: **SIGTERM e SIGKILL no app encerram todos os painéis em 27–31 ms**, inclusive um parado no pedido de permissão.
- **Lição:** verificar processos por PID/cmdline exata; mesmo erro de casar consigo mesmo do `pkill` da F0.

### 4. Sinais ignorados herdados pelos terminais? (investigado, não ocorre)
- **Suspeita:** o processo do app ignora SIGINT, SIGQUIT e SIGPIPE (`SigIgn` do app); disposição "ignorado" sobrevive ao `exec`. Um shell com SIGINT ignorado quebraria o Ctrl+C.
- **Teste:** `processo_do_painel_nao_herda_sinais_ignorados_do_app` ignora SIGINT/SIGQUIT no processo de teste (o Rust já ignora SIGPIPE) e confere o `SigIgn` do filho e `yes | head -1` sem "Broken pipe".
- **Resultado:** o portable-pty restaura as disposições no filho. O teste fica como guarda.

### 5. Avisos de status podiam chegar fora de ordem (achado por teste intermitente)
- **Sintoma:** `saida_do_processo_vira_status_exited` falhou uma vez em várias rodadas: o status já era `Exited`, mas o ouvinte ainda não tinha sido avisado.
- **Causa raiz:** o status era gravado sob a trava do painel e o ouvinte avisado **depois** de soltá-la. Além da janela vista no teste, dois avisos do mesmo painel podiam se inverter (ex.: `PostToolUse` → "trabalhando" concorrendo com a saída do processo → "encerrado"), deixando a tela em "trabalhando" para um processo morto.
- **Solução:** o ouvinte é avisado ainda sob a trava (ordem dos avisos = ordem das mudanças). Restrição documentada no tipo `StatusListener`: não pode chamar o `PaneManager` de volta. No app, sob a trava só fica o `emit` (não bloqueia); `request_user_attention` foi para outra thread, porque APIs de janela podem esperar a thread principal, que pode estar esperando a mesma trava.
- **Prevenção:** suíte do core repetida 8× seguidas sem falha; e2e completo na release.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Transições: ciclo normal, permissão, ocioso, notificações informativas, sem `notification_type`, encerrado é final, confiança + Enter, parsing do JSON de hook | `cargo test -p colmeia-core` | ✅ |
| 2 | `attach` no meio de uma saída contínua: 20 000 linhas, nenhuma perdida/repetida/fora de ordem | idem (5× seguidas) | ✅ |
| 3 | `attach` depois do fim entrega histórico + `Exited` | idem | ✅ |
| 4 | Hooks mudam status, avisam o ouvinte só quando muda, guardam o resultado | idem | ✅ |
| 5 | Diálogo de confiança num PTY real (com sequências e partido) → precisa de você; Enter resolve | idem | ✅ |
| 6 | Bytes reais do diálogo do Claude 2.1.270, em pedaços | `--test trust_fixture` | ✅ 1 detecção em cada tamanho |
| 7 | Filho não herda SIGINT/SIGQUIT/SIGPIPE ignorados | `cargo test -p colmeia-core` | ✅ |
| 8 | `colmeia hook`: sem env, app fechado, stdin inválido → sempre exit 0; ~30 ms por execução (debug) | execução direta | ✅ |
| 9 | Hook reduz o JSON aos campos usados e corta resposta gigante; settings com aspas no caminho | `cargo test -p colmeia` | ✅ |
| 10 | Interface: badge iniciando→ocioso (SessionStart), concluído, precisa de você; resumo e alerta na barra lateral; "Ir" ativa a aba; Enter do usuário resolve | `scripts/e2e-webdriver.sh` (Claude simulado) | ✅ |
| 11 | Claude **real** 2.1.270: hooks via `--settings` disparam, status chega a concluído | orquestração real (ver F3) | ✅ |
| 12 | Claude **real**: diálogo de confiança detectado (`needs_you`/`trust`) e **não respondido**; pasta segue não confiável | spawn real numa pasta nova | ✅ |

**Não coberto:** hooks com o Claude real em sessão longa (dezenas de ferramentas); notificação `idle_prompt` real (dispara após ~60 s ocioso).
