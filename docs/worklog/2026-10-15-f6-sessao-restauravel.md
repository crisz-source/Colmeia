# F6: restaurar a sessão ao abrir e confirmar antes de fechar

- **Data:** 2026-10-15
- **Status:** concluído
- **Arquivos tocados:** `crates/colmeia-core/src/pane.rs`, `crates/colmeia-core/tests/pty.rs`, `src-tauri/src/{session.rs,app.rs,lib.rs,hook_cli.rs,agents.rs}`, `src-tauri/capabilities/default.json`, `src/{app.ts,workspace.ts,pane.ts,styles.css}`, `index.html`, `tests/e2e/{colmeia.mjs,fake-claude.py}`, `scripts/e2e-webdriver.sh`

## Objetivo
Fechar pelo X perdia todos os painéis e conversas. Agora: a sessão é salva;
ao abrir, o Colmeia oferece restaurá-la (Claude com a conversa inteira via
`claude --resume`, shells com a tela de antes, mesmo layout); fechar com
agentes trabalhando pede confirmação.

## Decisões
| Decisão | Motivo |
|---|---|
| Sessão em `$XDG_DATA_HOME/colmeia` (`~/.local/share/colmeia`), pasta 0700, arquivos 0600, gravação atômica (tmp + rename) | Queda no meio não deixa JSON pela metade; histórico de terminal pode ter dado sensível |
| Id da sessão do Claude vem de `session_id` dos hooks (todo evento), atualizado no `/clear` | Já recebíamos os hooks; `session_id` foi acrescentado aos campos que o `colmeia hook` repassa |
| Conversa do Claude não é salva pelo Colmeia: `--resume` | O transcript é do Claude Code; guardar tela do Claude seria redundante e quebrado (TUI) |
| Tela dos shells salva só ao fechar; salvamento automático leve (layout + painéis) a cada mudança | Até 16 × 2 MiB a cada mudança seria pesado; numa queda, os painéis voltam sem a tela |
| Histórico inicial no core (`SpawnSpec.history`) | Entra no histórico antes da primeira saída do processo novo: a tela antiga e a nova ficam em ordem |
| Separador com `ESC[?1047l` (não `?1049l`) + reset de cor | Sai de tela alternativa (vim/less) sem restaurar o cursor salvo (problema 3) |
| Oferta de restaurar na barra lateral, até decidir; enquanto isso nada é salvo por cima | Não bloqueia o grid; abrir terminais sem decidir não apaga a sessão anterior |
| "Começar do zero" renomeia para `session.prev.json` | Não pergunta de novo, mas dá para recuperar à mão |
| Confirmação só com Claude trabalhando ou esperando você; senão fecha direto | Não incomodar quando não há nada a perder |
| `core:window:allow-close` na capability da janela principal | Fecha a janela pelo mesmo caminho do X (usado no e2e); não abre nada que o X já não faça |
| Remover do ambiente dos painéis as variáveis de sessão de um Claude em execução | Problema 4 |

## Problemas encontrados

### 1. Testes: corridas (não eram defeitos do app)
- Fechar logo após "enviar a todos" pegava os Claudes trabalhando → a confirmação apareceu (correto). O Enter chega aos Claudes 150 ms depois do texto, então a espera "nenhum trabalhando" passava antes de eles começarem. Diagnóstico registrando backend e interface no instante do fechamento: os dois diziam `working`, sem divergência. O teste agora espera cada Claude responder àquela linha.
- `tauri-driver` aceita uma sessão por vez: o teste encerra a anterior depois que o app sai.

### 2. Tela vazia espremida num canto ao abrir (regressão da F1b)
- **Sintoma:** "Nenhum terminal aberto" num quadrado de ~100 px no canto superior esquerdo, em todos os screenshots de abertura desde a F1b; nenhum teste olhava o tamanho.
- **Causa raiz:** o dockview só mede o contêiner depois de criado; no primeiro instante o grid tem o tamanho padrão. Medido 3 s depois, tudo está em 964×800.
- **Solução:** `component.layout(largura, altura)` no primeiro quadro e a cada mudança de tamanho do contêiner (ResizeObserver).

### 3. Separador escrito por cima da tela restaurada
- **Sintoma:** "── sessão anterior restaurada ──" aparecia na 2ª linha do conteúdo antigo.
- **Causa raiz:** `ESC[?1049l` (sair da tela alternativa) também restaura o cursor salvo, levando-o ao alto. Além disso o histórico era redesenhado em 80 colunas, antes do ajuste ao painel.
- **Solução:** `ESC[?1047l` (sai sem mexer no cursor) e `fit()` antes de escrever o histórico.

### 4. `--resume` com o Claude real: "No conversation found with session ID"
- **Sintoma:** com o Claude real, o id foi salvo e passado (`--resume 424f20bd-…`), mas o Claude respondeu que a conversa não existia e encerrou.
- **Hipótese descartada:** id não salvo; estava salvo e correto.
- **Causa raiz:** o Colmeia herdou do processo que o abriu (uma sessão do Claude Code, onde os testes rodam) `CLAUDE_CODE_CHILD_SESSION=1`, e os painéis a herdaram. Com ela o Claude **não grava o transcript** (aviso "Transcript saving is off — inherited CLAUDE_CODE_CH…" visto antes), então não há o que retomar. Herdava também `CLAUDE_CODE_MESSAGING_SOCKET/TOKEN` e `CLAUDE_CODE_SESSION_ID`, que ligariam os painéis à sessão de quem abriu o app.
- **Como cheguei nela:** `env | grep ^CLAUDE` no processo que abriu o app; o aviso no rodapé do Claude em screenshot anterior.
- **Solução:** lista explícita de variáveis de sessão removidas do ambiente de todo painel (`CLAUDECODE`, `CLAUDE_PID`, `CLAUDE_CODE_CHILD_SESSION`, `CLAUDE_CODE_SESSION_ID`, `CLAUDE_CODE_MESSAGING_*`, …). Variáveis de configuração do usuário (ANTHROPIC_API_KEY, CLAUDE_CONFIG_DIR, CLAUDE_CODE_USE_BEDROCK…) passam: por isso lista explícita e não prefixo.
- **Prevenção:** teste do core `variaveis_removidas_nao_chegam_ao_processo`; verificação com o Claude real (abaixo).

## Testes feitos
| # | O que testa | Como | Resultado |
|---|---|---|---|
| 1 | Histórico inicial antes da saída nova | `cargo test -p colmeia-core` | ✅ |
| 2 | Variável removida não chega ao processo; HOME continua | idem | ✅ |
| 3 | Remapear ids do layout; layout com painel ausente é descartado | `cargo test -p colmeia` | ✅ |
| 4 | Salvar/carregar com histórico, permissão 0600, nome de histórico malicioso (`../../etc/passwd`) recusado, descartar → `.prev` | idem | ✅ |
| 5 | Fechar com agente trabalhando: "Há 1 agente trabalhando. Fechar mesmo?"; Cancelar mantém o app | e2e | ✅ |
| 6 | Fechar sem agente ativo fecha direto e salva painéis, tela dos shells e `claude_session` | e2e | ✅ |
| 7 | Reabrir: "4 Claude + 1 shell · salva hoje às 16:24"; Restaurar traz os 5 painéis, mesmo nº de colunas, tela do shell + separador, Claude com `--resume` | e2e (Claude simulado) | ✅ |
| 8 | "Começar do zero": nada restaurado, `session.json` → `session.prev.json` | e2e | ✅ |
| 9 | Suíte e2e completa | `scripts/e2e-webdriver.sh` | ✅ 26/26 |
| 10 | **Claude real**: agente em modo plano responde, app fecha, reabre, restaura → conversa inteira na tela, modo plano mantido | WebDriver + Claude 2.1.270 | ✅ "RETOMADA-DOIS" de volta |

**Não coberto:** queda do app (kill -9) restaura sem a tela dos shells (só o salvamento leve) — comportamento previsto, não testado; fim de sessão do desktop (logout) salva via `RunEvent::Exit` — não testado; SIGTERM direto no processo não salva a tela (o Tauri não trata SIGTERM).
