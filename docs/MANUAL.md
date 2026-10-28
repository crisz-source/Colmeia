# Manual do Colmeia

Guia de uso. Versão de 2026-10-28. Detalhes técnicos:
[REGRAS.md](REGRAS.md) (todas as regras e onde estão no código),
[WINDOWS.md](WINDOWS.md) (compilar e testar no Windows),
[ARQUITETURA.md](ARQUITETURA.md) (como funciona por dentro).

## 1. O que é

Um app desktop com um **grid de terminais reais** (shell ou Claude Code):

- Vários Claudes e shells lado a lado, cada um num processo independente.
- **Status de cada Claude** ao vivo: *trabalhando*, *concluído*, *precisa
  de você*.
- **Agentes pelo MCP:** um Claude conectado ao Colmeia divide um trabalho,
  abre um agente por parte no grid, espera todos e lê os resultados. Você
  assiste a tudo e responde quando um deles precisa de você.

## 2. Instalar (Windows)

Pré-requisito: o Claude Code instalado e logado (`claude --version`), para
os painéis do Claude e os agentes. Sem ele, o Colmeia funciona só com
shells.

Instalação:

1. Baixe o `Colmeia_<versão>_x64-setup.exe` em
   [Releases](https://github.com/crisz-source/Colmeia/releases) (o repositório
   é privado: precisa de acesso), ou gere com `npm run tauri build` (fica em
   `target\release\bundle\nsis\`).
2. **Feche o Colmeia** antes de instalar uma versão nova.
3. Rode o instalador. O SmartScreen avisa "Editor desconhecido" (o
   instalador não é assinado): **Mais informações → Executar assim mesmo**.
4. Fica em `%LOCALAPPDATA%\Colmeia\colmeia.exe`.

Se o atalho continuar com o ícone antigo depois de atualizar, é o cache de
ícones do Windows: rode `ie4uinit.exe -show`.

Linux: `npm install && npm run tauri build` gera o `.deb`.

## 3. A tela

Três colunas: a barra da **esquerda** (terminais e agentes), o **grid** no
meio e a barra da **direita** (projetos).

Barra da esquerda, de cima para baixo. Clicar no título de uma seção a
recolhe ou abre; o app lembra disso.

| Seção | Para que serve |
|---|---|
| **Novo terminal** | Claude e cada shell instalado (pwsh, PowerShell, cmd, Git Bash). Um clique abre; o marcado é o que os layouts e o **+** das abas abrem |
| **Agentes** | Status de cada Claude: *trabalhando*, *concluído*, *precisa de você* (com **Ir**, que leva ao painel) |
| Rodapé | **Conectar ao Claude Code** (registra o MCP do Colmeia) e **Sobre** |

Barra da direita: **Projetos**. O **+** escolhe a pasta de trabalho (os
terminais e agentes abrem nela) e embaixo aparece a árvore de arquivos.

Barra de ferramentas, acima do grid:

| Botão | O que faz |
|---|---|
| Barra (nas pontas) | O primeiro e o último botão escondem ou mostram a barra lateral daquele lado |
| Layouts | 1×1, 1×2 (dois lado a lado), 2×2, 3×3, 4×4 (até 16 painéis). Completa até o número do layout e reorganiza; nunca fecha painel |
| ☀ / ☾ | Tema claro ou escuro. Sem escolha, segue o tema do Windows |

No grid: o **+** depois das abas abre um terminal novo como aba daquele
grupo, como no navegador. Arraste a aba para dividir ou empilhar; ⧉ destaca
o painel numa janela própria, sem reiniciar o processo. Ao abrir de novo, a
**Sessão anterior** oferece **Restaurar** (mesmo layout, o Claude retoma a
conversa, o shell volta com a tela de antes) ou **Começar do zero**.

**Quando um agente precisa de você** (permissão, pergunta ou confiança na
pasta), o título da janela mostra quantos estão esperando
("Colmeia — 2 precisam de você"). Com a janela sem foco, vem também uma
notificação do Windows e o ícone pisca na barra de tarefas. Clicar na
notificação não leva ao painel: use **Ir** na seção Agentes.

## 4. Pedir ao Claude com suas palavras (MCP)

1. Rodapé → **Conectar ao Claude Code** (uma vez).
2. Numa sessão **nova** do Claude (dentro ou fora do Colmeia), peça.

Exemplo:

```
Usando o Colmeia, abra 3 agentes: um revisa src/app.ts, outro src/pane.ts e
outro src/workspace.ts, cada um procurando bugs. Junte os achados num resumo.
```

Ferramentas: `spawn_agents`, `wait_for_agents`, `read_agent_result`,
`send_to_agent`, `list_agents`, `close_agent`. Elas precisam do app aberto.

Com `worktree: true`, cada agente trabalha num worktree e branch próprios
(`<repo>.colmeia-worktrees/<nome>`, branch `colmeia/<nome>`), para não
editarem a mesma cópia. O Colmeia nunca apaga esses worktrees.

## 5. Problemas comuns

| Sintoma | O que fazer |
|---|---|
| Agente "precisa de você" | Clique em **Ir**: ele espera permissão, uma pergunta ou "Do you trust this folder?" (só você responde) |
| Status do Claude não muda | Hooks não chegam: ver "Pontos incertos" em [WINDOWS.md](WINDOWS.md) |
| "canal do Colmeia inacessível" no Claude | O app está fechado: abra o Colmeia e peça de novo |
| `permission_mode '...' não permitido` | O MCP só aceita `default`, `acceptEdits` e `plan` (ver [REGRAS.md](REGRAS.md)) |
| Atalho com ícone antigo | `ie4uinit.exe -show` |
