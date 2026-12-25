# Colmeia no Windows: compilar e testar

**Situação: testado e funcionando no Windows** (usuário, 2026-10-16, após os
commits `ba3944e` e `90833ab`): shells, Claude nos painéis, status pelos
hooks, orquestração via MCP, projeto com árvore de arquivos, arrastar e
fechar painéis, ícone novo e imagens do instalador (`a3de86a`). O roteiro
abaixo continua valendo para novas versões.

## 1. Pré-requisitos (Windows 10/11 x64)

1. **Rust** (MSVC): https://rustup.rs → `rustup-init.exe`, opção padrão.
   Ele pede as **Build Tools do Visual Studio** ("Desenvolvimento para desktop com C++"); instale.
2. **Node.js 20+**: https://nodejs.org (LTS).
3. **WebView2**: já vem no Windows 11. No Windows 10, se faltar, o instalador do Colmeia baixa.
4. **Git for Windows**: https://git-scm.com (o Claude Code no Windows usa o Git Bash).
5. **Claude Code**, de preferência pelo **instalador nativo** (gera `claude.exe`).
   Pelo npm também funciona: o Colmeia usa o `claude.exe` que vem dentro do pacote, não o `claude.cmd`.

## 2. Compilar

No PowerShell:
```powershell
git clone https://github.com/crisz-source/Colmeia.git
cd Colmeia
npm install
cargo test -p colmeia-core          # inclui os testes de ConPTY (tests/pty_windows.rs)
cargo test -p colmeia               # backend
npm run tauri build                 # gera os instaladores
```
Instaladores em `target\release\bundle\nsis\Colmeia_0.11.2_x64-setup.exe` e
`target\release\bundle\msi\Colmeia_0.11.2_x64_en-US.msi`.

O `tauri build` assina o instalador para a atualização automática e pede a
chave privada nas variáveis `TAURI_SIGNING_PRIVATE_KEY` (conteúdo de
`%USERPROFILE%\.tauri\colmeia-updater.key`) e
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (`colmeia-updater.senha`, na mesma
pasta). Na CI elas vêm dos secrets do repositório. Sem a chave, quem já tem
o Colmeia instalado não aceita a versão nova.

O Windows vai avisar "Editor desconhecido" (SmartScreen), porque o
instalador não é assinado: **Mais informações → Executar assim mesmo**.

## 3. Roteiro de teste

Anote o resultado de cada item (✅ / ❌ e, se falhar, um print ou a mensagem).

| # | Teste | Esperado |
|---|---|---|
| 1 | `cargo test -p colmeia-core` | Todos passam, inclusive os 5 de `pty_windows` |
| 2 | Abrir o app | Barra da esquerda (Novo chat, Agentes, Histórico, Configurações) e a tela inicial com a pílula e a caixa de mensagem; o menu da pílula lista Claude, os agentes e `pwsh`/`powershell`/`cmd`/`git bash`/`wsl` (os instalados) |
| 3 | Abrir um terminal de cada shell | Prompt aparece; digitar funciona; cores; redimensionar a janela ajusta o terminal |
| 4 | Clicar em **Claude** | O Claude Code abre no painel. Se der "não encontrado", anote como o Claude foi instalado |
| 5 | Layout 2×2 e 1×2; **+** depois das abas; esconder as barras; tema ☀/☾ | 4 painéis do mesmo tamanho; 1×2 lado a lado; o **+** abre aba no mesmo grupo; o grid ocupa a largura; tema muda também nos terminais |
| 6 | Fechar um painel pelo × | Processo some (Gerenciador de Tarefas) |
| 7 | **Status:** no painel do Claude, mande uma tarefa curta | Aba e barra lateral: trabalhando → concluído. **Se o status não mudar, os hooks não estão chegando** (ponto mais incerto do porte: ver item "Hooks" abaixo) |
| 8 | Pedir algo que exija permissão (com a janela sem foco) | Alerta "precisa de você" + **Ir**; título "Colmeia — 1 precisa de você"; notificação do Windows |
| 9 | Abrir o Claude numa pasta nova (nunca confiada) | Alerta "confiar na pasta?"; só você responde |
| 10 | **Conectar ao Claude Code** | Rodapé: "Claude conectado". Em `%USERPROFILE%\.claude.json`, `mcpServers.colmeia` aponta para o `colmeia.exe` |
| 11 | Numa sessão **nova** do Claude: *"Usando o Colmeia, abra 2 agentes: um responde UM, outro responde DOIS"* | 2 painéis abrem; o Claude lê "UM" e "DOIS" |
| 12 | Destacar um painel (⧉) e "Devolver ao grid" | Janela própria com o histórico; volta ao grid sem reiniciar |
| 13 | Fechar o app com um agente trabalhando | Pergunta "Há 1 agente trabalhando. Fechar mesmo?" |
| 14 | Fechar e abrir de novo → **Restaurar** | Mesmo layout; Claude com a conversa (`--resume`); shells com a tela de antes |
| 15 | Clicar num agente em Agentes e mandar uma mensagem; depois Novo chat | A conversa aparece no **Histórico** com a mensagem como título; clicar reabre o chat com as mensagens |
| 16 | Abrir o Colmeia uma segunda vez | Não abre outra janela; traz a existente para frente |

## O que é diferente no Windows (e por quê)

| Parte | Linux | Windows |
|---|---|---|
| Canal app ↔ hooks/MCP | socket Unix numa pasta 0700 | named pipe `\\.\pipe\colmeia-<usuário>` |
| Encerrar processo | SIGHUP → 1 s → SIGKILL (pidfd) | fechar o ConPTY (CTRL_CLOSE) → 1 s → TerminateProcess |
| Shells | `/etc/shells` | pwsh, Windows PowerShell, cmd, Git Bash, WSL |
| `claude` do npm | link no nvm | `claude.cmd` **não** é usado (exigiria `cmd /c`; uma tarefa com `&` viraria comando): usa o `claude.exe` do pacote |
| Editor | `code` / `xdg-open` | `Code.exe` direto (não o `code.cmd`, pelo mesmo motivo) / Explorer |
| Sessão salva | `~/.local/share/colmeia` | `%APPDATA%\Colmeia` |
| Arquivos temporários | `$XDG_RUNTIME_DIR/colmeia` | `%LOCALAPPDATA%\Colmeia\run` |
| Instalador | `.deb` | `.exe` (NSIS, por usuário) e `.msi` |

## Problemas já encontrados e corrigidos no Windows

| Sintoma | Causa | Correção (commit) |
|---|---|---|
| Testes de ConPTY só viam `\x1b[6n` | ConPTY com `INHERIT_CURSOR` segura a saída até responderem a posição do cursor | painel responde a primeira pergunta (`7d4fc8e`) |
| Processo encerrado nunca avisado | ConPTY não fecha a saída enquanto o pseudoconsole existe | thread de espera fecha o pseudoconsole (`ba3944e`) |
| "named pipes do not support I/O timeouts" (MCP e hooks falhando) | tempo limite de E/S não suportado em named pipe | limite controlado por fora do pipe (`90833ab`) |
| "Conectar" com "None"; terminais em "/" | `HOME` não existe no Windows | `USERPROFILE` (`90833ab`) |
| Arrastar painéis não funcionava | handler de arquivos soltos do Tauri desliga o drag-and-drop do HTML | `dragDropEnabled: false` (`90833ab`) |
| Botões de shell "não abriam" | só escolhiam o tipo | clicar abre o terminal; WSL removido (`90833ab`) |

## Pontos incertos (o que ainda pode falhar)

- **Hooks em outras versões do Claude Code:** o comando do hook vai como `"C:/.../colmeia.exe" hook` (aspas duplas e `/`); funcionou no Claude Code 2.1.301. Se o status parar de mudar, rode no PowerShell, com o Colmeia aberto e um painel Claude aberto:
  `Get-Content "$env:LOCALAPPDATA\Colmeia\run\hooks-settings.json"` e envie a saída e a versão do Claude (`claude --version`).
- **Arrastar aba para fora da janela:** depende das coordenadas que o WebView2 informa; o botão ⧉ sempre funciona.
- **Fechamento dos processos filhos:** fechar o ConPTY encerra o processo do painel; filhos que ele tenha soltado do console podem sobreviver (não há Job Object ainda).
