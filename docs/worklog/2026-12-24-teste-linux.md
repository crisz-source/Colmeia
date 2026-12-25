# 2026-12-24 — Teste do Linux de volta (e o login das boas-vindas)

- **Status:** feito e testado no WSL, sem commit.
- **Pedido:** atualizar o teste do Linux para o pacote Linux voltar a sair
  nas releases (ele falha desde a 0.9.1 e o job `release-linux` é pulado).

## Causa raiz

`tests/e2e/colmeia.mjs` ainda supunha a interface antiga, com a grade de
terminais como tela principal:

1. **Boas-vindas (0.11.0):** abrem como diálogo modal no primeiro uso e
   bloqueiam todos os cliques. Isso explica os "element not interactable".
2. **Tela inicial do chat (0.9):** o `.empty-state` com botões sumiu. O menu
   de Shell e Claude fica dentro da pílula, escondido até clicar em `#pill-pick`.
3. **Claude na pílula:** escolhe com quem o chat conversa e não abre painel.
4. **Conectar:** o botão foi para Configurações.

As outras falhas eram efeito cascata: `userShell` indefinido, a sessão do
WebDriver que não fechava, e assim por diante.

## Bug do app encontrado no caminho

O `spawn_pane` não emite `pane-created`: só os painéis do MCP chegam à
interface por evento. O "Entrar na conta" das boas-vindas (`openLogin`)
chamava `spawn_pane` sem `workspace.add`, então o Claude do login rodava
**fora da grade**, sem a pessoa ver. Além disso, as boas-vindas modais
continuavam abertas por cima e não deixavam digitar no terminal.

**Correção:**
- `src/app.ts`: o `openLogin` agora chama `workspace.add(view)`.
- `src/boas_vindas.ts`: "Entrar na conta" fecha as boas-vindas e avisa como
  voltar a elas (Configurações, Ajuda, Boas-vindas). Se o login não for
  concluído, o `maybeWelcome` reabre as boas-vindas na próxima abertura do app.

## Mudanças no teste

- **`colmeia.mjs`:**
  - fecha as boas-vindas no início;
  - `openShell()` abre shells pela pílula, usando o "Novo chat" se a grade
    estiver à mostra;
  - `openClaude()` escolhe Claude na pílula, volta à grade com Esc e clica
    no "+" das abas;
  - Conectar passa a abrir Configurações antes.
- **Teste novo:** "boas-vindas sem conta: 'Entrar na conta' abre o terminal
  do login na grade e libera a tela".
- **`fake-claude.py`:** responde `--version` (9.9.9) e `auth status`, com
  `loggedIn=false` enquanto existir `$E2E_TMP/sem-conta`.

## Verificação

Rodei no WSL (Ubuntu 26.04) com o mesmo script do CI
(`scripts/e2e-webdriver.sh`: Xvfb, D-Bus isolado, tauri-driver e
WebKitWebDriver). No 26.04 o pacote do driver se chama `webkitgtk-webdriver`;
no runner (24.04) continua `webkit2gtk-driver`.

| Rodada | Resultado |
|---|---|
| CI da v0.11.1, antes | 15 falhas |
| Só o teste atualizado, com `spawn_pane` direto | 4 falhas, todas do painel do Claude fora da grade, o que revelou o bug |
| Teste com o Claude pelo "+" e o `openLogin` corrigido | 26/26 |
| Com o teste novo do login | **27/27** |

Também passou o `tsc --noEmit`. O teste do Windows não cobre o
"Entrar na conta" e não foi rodado de novo; o CI da tag roda os dois.
