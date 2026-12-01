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

Depois de instalado, o Colmeia **se atualiza sozinho** (a partir da 0.7.0).
Ele consulta as releases ao abrir e a cada 30 minutos. Quando sai versão
nova, aparece no canto superior esquerdo o aviso **Nova versão do Colmeia:
X.Y.Z** (sem travar o resto do app) com dois botões:

- **Atualizar agora**: baixa, confere a assinatura, fecha o Colmeia, instala
  e abre de novo. A sessão é salva antes, e você pode restaurá-la. Com
  agentes trabalhando, ele pergunta antes.
- **Atualizar depois**: o aviso volta em 3 horas (mesmo fechando o app).

O repositório é privado: a atualização usa o login do GitHub CLI desta
máquina (`gh auth login`, com uma conta que acesse o repositório). Sem ele,
o aviso não aparece e **Sobre** mostra o motivo.

Se o atalho continuar com o ícone antigo depois de atualizar, é o cache de
ícones do Windows: rode `ie4uinit.exe -show`.

Linux: `npm install && npm run tauri build` gera o `.deb`.

## 3. A tela

Duas colunas: a barra da **esquerda** e, no meio, o **chat** (tela inicial
e conversas) ou o **grid** de terminais.

Barra da esquerda, de cima para baixo. Clicar no título de uma seção a
recolhe ou abre; o app lembra disso.

| Seção | Para que serve |
|---|---|
| **Novo chat** | Tela inicial: "Como posso ajudar hoje?" e a caixa de mensagem (Ctrl+N fora dos terminais) |
| Alerta | Aparece quando um Claude *precisa de você*; **Ir** leva à conversa ou ao painel |
| **Agentes** | Os seus agentes (plugin numa pasta sua, seção 4). Um clique escolhe o agente e abre uma conversa nova com ele. Agente novo na pasta aparece ao voltar para a janela do Colmeia |
| **Histórico** | Cada conversa: agente, primeira mensagem e há quanto tempo. Conversa aberta tem o ponto de status (*trabalhando*, *precisa de você*). O clique reabre a conversa no chat, com as mensagens anteriores (`claude --resume` na pasta original), ou leva ao painel se ela estiver num terminal. O **×** tira da lista (a conversa continua no Claude Code). Guarda as 200 mais recentes |
| **Configurações** | Conexão com o Claude Code (MCP do Colmeia), pasta dos agentes, versão e licenças |

**O chat.** No alto, a pílula mostra com quem você conversa: ▾ troca (Claude,
cada agente, ou um shell, que abre num terminal), a engrenagem abre as
Configurações e o ponto fica verde com o Claude Code conectado. Na conversa:

- sua mensagem num balão; a resposta chega ao vivo em markdown (links abrem
  no navegador);
- cada ferramenta numa linha (girando, ✓ ou ✕); clique para ver a entrada e a
  saída. O pensamento fica recolhido;
- **pedidos de permissão** ficam presos acima da caixa até você decidir:
  **Negar**, **Permitir sempre nesta sessão** (regra sugerida pelo próprio
  Claude) ou **Permitir**. Perguntas de múltipla escolha e aprovação de
  plano aparecem do mesmo jeito;
- **Enter** envia (com o Claude respondendo, a mensagem entra na fila dele),
  **Shift+Enter** quebra a linha e o **quadrado** para a resposta;
- **"/"** no começo da caixa lista as skills (marca SKILL) e os comandos do
  agente; digitar filtra pelo começo do nome ("/les" → `/lesson`,
  `/plugin:lesson`). ↑/↓ escolhem, Enter ou Tab completam, Esc fecha.

As conversas do chat não voltam sozinhas ao reabrir o app: ficam no
Histórico. Os agentes que um Claude abre pelo MCP continuam em terminais
(o `wait_for_agents` depende dos hooks dos painéis).

**Várias janelas:** abra o Colmeia de novo pelo menu Iniciar para ter outra
janela ("Colmeia 2", "Colmeia 3"..., até 9). Cada uma tem os seus painéis. Só a
primeira salva e restaura a sessão. Um Claude dentro de uma janela abre
agentes nela mesma; um Claude de fora usa a primeira janela aberta.
Antes de **Atualizar agora**, feche as outras janelas: o instalador troca o
programa que elas estão usando.

Barra de ferramentas, acima do grid:

| Botão | O que faz |
|---|---|
| Barra | O primeiro botão esconde ou mostra a barra lateral |
| Layouts | Só com o grid à vista: 1×1, 1×2 (dois lado a lado), 2×2, 3×3, 4×4 (até 16 painéis). Completa até o número do layout com o que está escolhido na pílula e reorganiza; nunca fecha painel |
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
notificação não leva ao painel: use **Ir** no alerta da barra da esquerda.
Com o grid à vista, **Novo chat** volta à tela inicial; **Esc** devolve ao
grid.

## 4. Seus agentes e o MCP

O Colmeia **só abre os seus agentes**, nunca um Claude genérico. Eles
ficam num plugin do Claude Code numa pasta sua, fora do Colmeia:

```
C:\meus-agentes\
  .claude-plugin\plugin.json   {"name": "meus-agentes"}
  agents\k8s-auditor.md        um agente por arquivo (name, description, skills)
  skills\<nome>\SKILL.md       as skills que os agentes carregam
  permissoes.json              {"permissions": {"allow": [...], "deny": [...]}}
  CLAUDE.md                    regras de quem escolhe e delega (opcional)
```

O `CLAUDE.md` da pasta vai na resposta de `available_agents` (campo `rules`),
para o Claude que escolhe os agentes; não vai para os agentes.

1. **Configurações** → **Escolher pasta…** → escolha a pasta (uma vez).
2. **Configurações** → **Conectar ao Claude Code** (uma vez).
3. Numa sessão **nova** do Claude (dentro ou fora do Colmeia), peça.

Exemplo:

```
Usando o Colmeia, abra o k8s-auditor no contexto aks-app-hml-leitura e o
log-hunter nos pods do namespace api. Junte os achados num resumo.
```

Ferramentas: `available_agents` (quais agentes existem), `spawn_agents`,
`wait_for_agents`, `read_agent_result`, `build_full_report`, `send_to_agent`,
`list_agents`, `close_agent`. Elas precisam do app aberto.

**Relatório completo:** cada agente termina citando `RELATORIO: <caminho>` dos
relatórios que gravou, e o Claude que pediu recebe esses caminhos ao esperar
(`wait_for_agents`). Quando todos terminam, ele chama `build_full_report`, que
grava `relatorio-completo_DD-MM-AAAA.html` na pasta dos agentes: um menu à
esquerda com cada agente; clicando, aparece o relatório inteiro dele (quem não
gravou HTML entra com a resposta final). Vale também para agentes já fechados.
Gerado de novo no mesmo dia, vira `_2`, `_3`. O botão **Exportar PDF** (topo do
menu) monta todos os agentes, um por página, e abre a impressão: **Salvar como PDF**. Todos os agentes recebem o mesmo
padrão visual de relatório (CSS e classes), e o relatório completo aplica esse
padrão também aos relatórios antigos. (Barra no nome, `DD/MM/AAAA`, o
Windows não aceita.)

As skills listadas em `skills:` no agente vão inteiras no system prompt dele
quando o Colmeia o abre (o Claude Code só as pré-carrega em subagente, não
em painel aberto com `--agent`). Mudou uma skill: vale no próximo agente.

O `permissoes.json` vale para todo agente aberto pelo Colmeia. As regras
`deny` barram o comando escrito do jeito previsto, não toda variação dele:
o que garante "só leitura" é a credencial (contexto `-leitura`, papel
Reader no Azure).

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
| "nenhuma pasta de agentes configurada" | **Configurações** → **Escolher pasta…** → escolha a pasta do plugin |
| "agente '...' não existe em ..." | O nome não está em `agents/` da pasta; a mensagem lista os que existem |
| Pasta não aceita | Falta `.claude-plugin/plugin.json` ou `agents/*.md` na pasta escolhida |
| Aviso de versão nova não aparece | **Sobre** mostra o erro; confira `gh auth status` |
| Atalho com ícone antigo | `ie4uinit.exe -show` |
