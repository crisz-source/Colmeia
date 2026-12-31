# Guia completo do Colmeia

Tudo sobre o Colmeia em detalhe: como funciona por dentro, como usar cada
parte, como criar agentes e como compilar. Para a apresentação curta, veja o
[README](../README.md).

## Sumário

1. [O que é o Colmeia](#o-que-é-o-colmeia)
2. [Que problema resolve](#que-problema-resolve)
3. [Como funciona por dentro](#como-funciona-por-dentro)
4. [Instalar](#instalar)
5. [Usar o Colmeia](#usar-o-colmeia)
6. [Agentes e skills](#agentes-e-skills)
7. [Criar os seus agentes](#criar-os-seus-agentes)
8. [Ferramentas MCP do Colmeia](#ferramentas-mcp-do-colmeia)
9. [Relatório completo](#relatório-completo)
10. [Atualização](#atualização)
11. [Documentação](#documentação)
12. [Para desenvolvedores](#para-desenvolvedores)

---

## O que é o Colmeia

O Colmeia é um **aplicativo desktop para Windows** (também compila para
Linux) que funciona como mesa de trabalho para o Claude Code. Ele não é um
modelo de IA nem substitui o Claude Code: ele **abre, organiza e acompanha**
sessões do Claude Code que rodam na sua máquina, com a sua conta.

Na mesma janela você tem:

- **Terminais reais** com Claude Code, PowerShell, cmd ou Git Bash, num grid
  de até 16 painéis;
- **o status de cada Claude** ao vivo: *trabalhando*, *concluído*, *precisa
  de você*;
- **os seus agentes**, que ficam numa pasta sua e abrem num painel com um
  clique ou a pedido de outro Claude;
- **um relatório completo**, que junta os relatórios de todos os agentes num
  HTML só.

Além disso:

- **Sessão salva:** layout e painéis são salvos sozinhos. Ao reabrir, o
  Claude retoma a conversa (`--resume`) e o shell volta com a tela de antes.
- **Várias janelas:** abra o Colmeia de novo para ter "Colmeia 2", "Colmeia 3".
- **Aviso de versão nova:** o item da versão (acima de Custos) fica amarelo
  com "Nova versão disponível". Clique nele para escolher **Atualizar agora**
  (instalador assinado; o Colmeia fecha, instala e abre de novo) ou
  **Atualizar depois**. Nada atualiza sozinho.
- **Tudo local:** os terminais, os agentes e os relatórios ficam na sua
  máquina. O Colmeia em si só fala com o GitHub, para procurar atualização
  (o Claude Code de cada painel fala com a Anthropic, como sempre).

---

## Que problema resolve

Quem trabalha com o Claude Code em mais de uma frente ao mesmo tempo
(revisar um cluster, investigar logs, corrigir testes) acaba com várias
janelas de terminal soltas e sem saber qual delas terminou, qual travou e
qual está parada esperando uma resposta. Quando o trabalho é dividido entre
agentes, eles ficam escondidos dentro de uma conversa, sem que dê para ver
o que cada um está fazendo.

| Problema | O que o Colmeia faz |
|---|---|
| Vários terminais espalhados | **Grid** com até 16 terminais reais, em abas e divisões que você arrasta |
| Não saber o estado de cada Claude | **Status ao vivo** em cada aba, com notificação do Windows quando um deles espera resposta |
| Agentes rodando sem ninguém ver | Cada agente abre **num painel do grid**: você acompanha, responde e intervém |
| Um agente que chama outro tomando a tela | Agentes abertos **por outro agente** vão para a **mini-colmeia**, um painel flutuante dentro da janela (arrasta, redimensiona, recolhe), com uma aba por agente; ele se destaca quando um precisa de você |
| Agentes genéricos, sem padrão | Só abre **os seus agentes**, definidos numa pasta sua, cada um com o próprio roteiro (skill) e as próprias regras |
| Um relatório por agente, espalhados | **Relatório completo**: um HTML só, com um menu por agente e tudo o que cada um encontrou |
| Perder o trabalho ao fechar | **Sessão salva**: ao abrir de novo, os painéis voltam e o Claude retoma a conversa |
| Precisar de mais espaço | **Várias janelas** do Colmeia ao mesmo tempo |

---

## Como funciona por dentro

O Colmeia é formado por quatro partes:

| Parte | O que é | O que faz |
|---|---|---|
| **A janela** | o app que você abre | barra esquerda (Novo chat, seus agentes, Histórico), no meio o chat com o agente ou o grid de terminais |
| **Os painéis** | terminais reais (PTY no Linux, ConPTY no Windows) | cada um roda um processo independente: um Claude Code, um agente seu ou um shell |
| **Os hooks** | avisos que cada Claude aberto pelo Colmeia manda ao app | é por eles que a aba mostra *trabalhando*, *concluído* ou *precisa de você*. Vão por `--settings` em cada painel: o seu `~/.claude/settings.json` não é alterado |
| **O servidor MCP** | a ponte entre um Claude e o app | dá a um Claude as ferramentas para abrir os seus agentes no grid, esperar, ler os resultados e montar o relatório completo |

### O Colmeia também é um servidor MCP

O mesmo executável funciona de dois jeitos:

| Modo | Como roda | Quem inicia |
|---|---|---|
| **App** (a janela) | `colmeia.exe` | você, pelo menu Iniciar |
| **Servidor MCP** | `colmeia.exe mcp`, conversando pela entrada e saída padrão (stdio) | o Claude Code, ao abrir uma sessão |

Ao abrir, se o Claude Code estiver instalado e ainda não tiver o Colmeia, ele
se conecta sozinho e avisa (dá para desligar em **Configurações**). Também dá
para fazer à mão: **Conectar ao Claude Code**, em **Configurações**, no rodapé
esquerdo, e no passo 1 das boas-vindas. O registro usa o comando oficial:

```
claude mcp add --transport stdio --scope user colmeia -- <caminho do colmeia.exe> mcp
```

**Desconectar** desfaz com `claude mcp remove`. Daí em diante, toda sessão
nova do Claude Code inicia o `colmeia.exe mcp` sozinha.

O servidor MCP não faz o trabalho: ele só repassa cada chamada para o app
aberto, por um canal local (`\\.\pipe\colmeia-<usuário>` no Windows). Quem
abre os painéis, acompanha o status e monta o relatório é o app. Por isso as
ferramentas exigem o Colmeia aberto. Sem ele, a resposta é "O Colmeia não
está aberto".

```
Claude Code ──(MCP, stdio)──> colmeia.exe mcp ──(canal local)──> Colmeia aberto ──> painéis no grid
```

**As ferramentas são próprias do Colmeia.** As 8 ferramentas foram escritas
para ele, em Rust, e não vêm do Claude Code nem de outro servidor:

| Onde | O quê |
|---|---|
| `src-tauri/src/mcp.rs` | definição: nome, descrição e parâmetros que o Claude vê |
| `src-tauri/src/agents.rs` | execução, dentro do app |
| `src-tauri/src/meus_agentes.rs` | os seus agentes, skills e regras |
| `src-tauri/src/relatorio.rs` | o relatório completo |

No Claude Code elas aparecem com o prefixo do servidor, por exemplo
`mcp__colmeia__spawn_agents`. O servidor implementa só a parte de
ferramentas do protocolo MCP (`initialize`, `tools/list`, `tools/call`); não
oferece recursos nem prompts.

### Por que consome pouco

O Colmeia só repassa a saída dos terminais e espera avisos; quem pesa são os
Claudes que ele abre. Medido no Windows com `scripts/monitor-uso.ps1`: a
janela fica em ~60 MB e 0,2% de CPU, cada agente `claude` em 340 a 500 MB.

- **Tauri, não Electron:** a interface usa o WebView2 que já vem no Windows,
  sem embutir um Chromium; o núcleo é Rust nativo.
- **Executável de ~5 MB:** compilado para tamanho (`opt-level = "s"`, LTO,
  `strip`).
- **Nada fica perguntando:** cada painel tem uma thread que dorme até chegar
  saída, repassa e volta a dormir; o status vem dos hooks, sem ler a tela.
- **Memória com teto:** histórico de 2 MB por painel, até 16 painéis (32 MB no
  pior caso).
- **Tela sem desperdício:** a saída vai em binário até o terminal, e
  redimensionar faz no máximo um ajuste por quadro.

---

## Instalar

1. Instale o [Claude Code](https://docs.claude.com/en/docs/claude-code) e
   faça login (`claude --version` deve responder).
2. Baixe o `Colmeia_<versão>_x64-setup.exe` em
   [Releases](https://github.com/crisz-source/Colmeia/releases) e rode. O
   Windows avisa "Editor desconhecido": **Mais informações → Executar assim
   mesmo**.
3. A procura de versão nova funciona sozinha, sem login no GitHub; você
   escolhe quando atualizar.

---

## Usar o Colmeia

**Primeira vez:** o Colmeia abre as **boas-vindas** em três passos, cada um
com ✓ ou com o que falta e um botão para resolver: (1) o Claude Code
instalado e com a conta conectada, (2) a pasta dos seus agentes (**Criar
minha colmeia** monta uma pasta nova com um primeiro agente explicado linha a
linha) e (3) a primeira mensagem. No fim, um **tour** de um minuto: uma
abelha passa pelos pontos da tela e mostra cada um funcionando (digita um
pedido na caixa e a conversa acontece no balão, abre os menus, acende os
agentes, mostra o mapa e os custos com dados de exemplo e troca o tema por
um instante). Nada é enviado nem gravado, e a tela volta como estava. Setas
do teclado navegam; Esc sai. As duas
coisas voltam por Configurações → Ajuda. As boas-vindas reaparecem sozinhas
se faltar algo essencial (Claude Code sumiu, saiu da conta, pasta inválida).

1. **Tela inicial:** acima da caixa, a **sua colmeia** ganha favos conforme
   você cria agentes, conversa e favorita (passe o mouse para ver a conta).
2. **Novo chat** ou um agente em **Agentes** (barra esquerda) → escreva na
   caixa e dê Enter. A conversa é um chat, como no Claude Code desktop: a
   resposta chega ao vivo em markdown, as ferramentas aparecem em linhas que
   abrem, e os pedidos de permissão ficam acima da caixa (**Negar**,
   **Permitir sempre nesta sessão**, **Permitir**).
   - Blocos de código têm a linguagem, cores de sintaxe e **Copiar**.
   - Edições de arquivo (Edit, MultiEdit, Write) aparecem como diff
     colorido, no pedido de permissão e na linha da ferramenta.
   - Quando o Claude delega a um subagente, a linha dele mostra o passo
     atual ao vivo, quantas ferramentas usou e cada uma delas.
3. **"/"** no começo da caixa lista as skills e os comandos do agente;
   "/les" filtra os que começam assim. ↑/↓ escolhem, Enter ou Tab completam.
4. **Na linha de baixo da caixa:**
   - **pasta** (📁): onde as conversas e os painéis novos abrem, com as
     pastas recentes e "Escolher pasta…". Numa conversa aberta mostra a
     pasta dela;
   - **modelo** (Padrão, Opus, Sonnet, Haiku) e **permissões** (Pede
     permissão, Plano, Aceitar edições, Automático). Trocar no meio da
     conversa vale a partir da próxima resposta. Painéis novos do Claude
     também abrem com essa escolha;
   - **Privado**: a próxima conversa não entra no Histórico nem nos Custos,
     e o Claude Code não grava o conteúdo (`--no-session-persistence`).
     Some ao fechar e não dá para retomar; vale só para aquela conversa;
   - **microfone** (Windows): abre a digitação por voz do Windows (Win+H) na
     caixa. Na primeira vez o Windows pode pedir para ligar o
     reconhecimento de voz online.
   - Antes de enviar, o Colmeia procura **dados sensíveis** na mensagem (CPF
     válido, `senha: ...`, chaves e tokens da Anthropic, OpenAI, GitHub,
     AWS, Google, Slack, JWT e chaves privadas). Achando, mostra o que
     encontrou mascarado e pergunta: **Ocultar e enviar** (troca por
     `[CPF oculto]`...), **Enviar assim mesmo** ou **Voltar e editar**. A
     checagem roda só no computador.
5. **Custo:** depois de cada resposta, uma linha com a duração, os tokens e o
   custo estimado; ao lado da pílula, o total da conversa. É o preço da API:
   na assinatura Pro/Max não é cobrado à parte. **Custos** (rodapé da barra
   esquerda) soma as respostas do chat por dia, agente e modelo (7, 30, 90
   dias ou tudo), com gráfico e tabela. Painéis de terminal não entram (o
   Claude Code não informa custo neles).
6. **Botões da conversa** (ao lado da pílula): **Exportar** em Markdown,
   **Continuar no terminal** (`claude --resume` num painel) e **Encerrar**
   (fecha o Claude da conversa; ela fica no Histórico). Na aba de um painel
   do Claude, o botão de balão leva a conversa de volta ao chat.
7. **Histórico** (embaixo dos agentes): cada conversa fica guardada. Clique
   para ler de novo; o Claude só é aberto (`claude --resume`) quando você
   manda a próxima mensagem. Conversa parada há 10 minutos fora da tela tem
   o Claude fechado e volta sozinha no próximo envio. Passando o mouse:
   **★ favoritar** (sobe para o topo, acima da lista), **✎ renomear** (vazio
   volta ao título automático) e **×** tirar. É uma lista corrida, como no
   Claude Code: as favoritas no topo e, abaixo, a seção **Recentes** que
   recolhe com um clique. Sem limite de quantidade: a lista guarda todas as
   conversas e, ao reabrir uma, ela vem desde a primeira mensagem (saídas de
   ferramenta muito longas e imagens acima do teto de memória continuam
   resumidas). Com 6 conversas ou mais, há uma busca por título, agente ou
   pasta.
8. **O agente aprende com você** (as duas coisas só gravam com a sua
    aprovação):
    - **Memória:** quando você revela uma preferência duradoura ("prefiro
      vagas remotas"), o agente propõe guardar e o chat mostra **Lembrar
      isto nas próximas conversas?**. Aceitando, o fato vai para
      `memoria/<agente>.md` na pasta dos agentes e entra no prompt do agente
      nas próximas conversas. Para ver, editar ou apagar: **Editar agentes**
      → *memória*, embaixo do agente.
    - **Ensinar ao agente** (botão do cérebro ao lado da pílula, em conversas
      com agente): escreva a correção ("não, eu quis dizer só Curitiba"); um
      Claude rápido (Haiku, sem ferramentas) a reescreve como regra, você
      ajusta se quiser, vê o diff do arquivo do agente e **Aprova**. A regra
      entra na seção `## Regras aprendidas` do `agents/<agente>.md` (com
      backup da versão anterior).
9. **Colmeia ao vivo** (barra esquerda): um favo por agente, com o estado
    em palavras (trabalhando, precisa de você, pronto, dormindo) e um "!"
    quando ele espera você. Quando um Claude delega pelo MCP, linhas animadas
    ligam o Claude do centro aos agentes que ele abriu. Clique num favo para
    ir ao agente. O número ao lado do botão conta quem precisa de você.
10. **Avisos:** quando uma resposta termina numa conversa que não está na
   tela, aparece um aviso no rodapé; com a janela sem foco, notificação do
   Windows. Clicar na notificação traz o Colmeia e abre o agente que espera
   você (ou a conversa que terminou).
11. Terminais: a pílula no alto (agente ▾) também abre shells; os layouts
   (1×1 a 4×4) aparecem com o grid. Os agentes que um Claude abre pelo MCP
   ficam em terminais. Quando algo *precisa de você*, clique em **Ir** no
   alerta da barra esquerda.
12. **Configurações** por assunto: *Conectar ao Claude Code*, *Onde ficam
    meus agentes*, *Aparência* (seguir o sistema, claro, escuro, **mel** e
    **noite na colmeia**; o botão do sol/lua no alto alterna entre os pares; e
    o **modo de janela**: janela, maximizada, tela cheia ou sem borda, que
    fica salvo e volta ao abrir, inclusive depois de atualizar),
    *Notificações* (ligar ou não cada aviso), *Bem-estar* (lembrete de pausa
    depois de 30, 50 ou 90 minutos de uso ativo; cinco minutos parado contam
    como pausa), *Backup* (ver abaixo) e *Ajuda* (boas-vindas e tour).
13. **Rotinas** (barra esquerda, Windows): **Nova rotina** → nome, agente,
    o pedido de cada rodada, a pasta, os horários, os dias (nenhum marcado =
    todo dia) e o modelo (Haiku sai mais barato). Ao salvar, o Colmeia cria
    a tarefa `Colmeia\<rotina>` no Agendador do Windows, que roda
    `colmeia.exe rotina <id>` sem janela: funciona com o app fechado (o PC
    precisa estar ligado; se estava desligado no horário, roda assim que
    puder). Desmarcar **Rodar nos horários** pausa esta rotina; **Apagar**
    (dois cliques) tira do Agendador. **Cancelar agendamento** (dois cliques)
    desliga de uma vez **todas as rotinas daquele agente**, sem apagar nada —
    é só remarcar **Rodar nos horários** depois para religar.
    - **Execuções:** cada rodada mostra quando rodou, a duração, o custo, o
      resumo e **Abrir a conversa**. As conversas das rotinas ficam fora do
      Histórico da barra (para não empurrar as suas para fora do limite de
      200); continuar uma delas no chat a leva para o Histórico. O custo
      entra no painel Custos, no agente da rotina. Ao terminar, chega uma
      notificação. **Rodar agora** testa na hora.
    - **Estados:** concluída; *parou: faltou permissão* (a rotina não pode
      perguntar nada; ela usa só o que o `permissoes.json` do agente libera e
      lista o que foi bloqueado, para você liberar em Editar agentes, se
      quiser); *falhou*; *pulada* (a rodada anterior ainda estava rodando);
      *adiada* (um recurso dela estava em uso por outra rotina).
    - **Recursos que usa:** nomes livres separados por vírgula (ex.:
      `gmail-pbh, planilha-vagas, ~/radar-ia`). Duas rotinas com um recurso
      em comum nunca rodam juntas: a segunda espera até 15 min pela primeira
      e, se ela não terminar, fica *adiada* com o aviso de quem estava
      usando. Maiúsculas e `\` ou `/` no fim não importam. Trava de rodada
      cujo processo morreu (PC desligou) não bloqueia.
    - **O que ela já fez:** no fim de cada rodada o agente devolve um
      registro (bloco `<estado>`), guardado pelo Colmeia e entregue na
      rodada seguinte, para não repetir itens. A rotina também é instruída a
      conferir no destino, antes de refazer um item pendente, se ele já
      saiu (uma rodada pode cair depois de agir e antes de registrar).
      **Esquecer e começar do zero** apaga o registro.
    - **Sem novidade, sem aviso:** se a rodada não trouxe nada novo, o agente
      escreve `<nada-novo/>`; a rodada fica no painel, mas sem notificação.
    - **Comandos longos:** dentro de uma rodada, um comando pode levar até
      1 hora (ex.: uma coleta de dados demorada).
    - Limite de 2 horas por rodada. No Linux, só **Rodar agora** (sem
      agendamento) por enquanto.
14. Quer outra janela? Abra o Colmeia de novo pelo menu Iniciar: ela abre
   como "Colmeia 2". Um Claude dentro de uma janela abre agentes nela mesma.
15. **MCP com o app fechado:** se um Claude chamar uma ferramenta do Colmeia
    com ele fechado, o Colmeia abre sozinho e a ferramenta segue.

---

## Agentes e skills

### Agentes

Um agente é um Claude Code com um papel definido: quem ele é, o que pode
fazer, quais ferramentas usa e qual roteiro segue. Exemplos: um auditor de
Kubernetes, um analista de custos da Azure, um investigador de logs.

**No Colmeia, os agentes são seus.** Ficam numa pasta que você escolhe, e o
Colmeia não traz nenhum agente pronto nem abre um Claude genérico no lugar
deles. Trocar ou criar um agente é editar essa pasta, sem mexer no Colmeia.

Há duas formas de abrir um agente:

1. **Você clica** no agente em **Agentes** (barra esquerda) e conversa com
   ele no chat.
2. **Um Claude pede ao Colmeia** (pelo MCP). Você diz a um Claude conectado
   ao Colmeia, por exemplo: *"Usando o Colmeia, abra o k8s-auditor no
   cluster de homologação e o log-hunter nos pods da API, e junte os achados
   num resumo"*. O Claude:
   1. consulta quais agentes existem (`available_agents`);
   2. abre cada um num painel com a tarefa dele (`spawn_agents`);
   3. espera todos (`wait_for_agents`) e lê as respostas (`read_agent_result`);
   4. junta os relatórios num só (`build_full_report`).

   Se o nome pedido não estiver na sua pasta, o Colmeia recusa e lista os
   que existem.

Cada agente começa com **contexto próprio**: não vê a conversa de quem o
abriu nem o trabalho dos outros agentes. Ele recebe só a tarefa, o próprio
papel e o próprio roteiro.

### Skills: o roteiro de cada agente

Uma skill é um arquivo `SKILL.md` com o passo a passo de um trabalho:
quais comandos rodar, o que verificar e como montar o relatório. O agente
diz qual skill usa no campo `skills:`.

**A skill vai junto com o agente.** Quando o Colmeia abre um agente, ele
coloca o conteúdo das skills desse agente, e só delas, nas instruções
iniciais dele. O agente já começa sabendo o roteiro, sem precisar carregar
nada. Se o agente bloqueia a ferramenta `Skill` (`disallowedTools: Skill`),
ele não consegue carregar a skill de outro agente: cada um fica no próprio
roteiro.

| | Agente | Skill |
|---|---|---|
| O que é | quem faz: papel, regras, ferramentas | como fazer: passo a passo do trabalho |
| Arquivo | `agents/<nome>.md` | `skills/<nome>/SKILL.md` |
| Ligação | lista as skills no campo `skills:` | é lida pelo Colmeia e entregue ao agente que a lista |

### O que cada um recebe

| Quem | Recebe do Colmeia |
|---|---|
| **O agente** | a tarefa, o papel dele, o conteúdo das skills dele, o padrão visual de relatório, as permissões dele (`permissoes/<agente>.json`, ou o `permissoes.json` da raiz) e acesso de leitura à pasta de agentes (para os `references/` e `scripts/` da skill) |
| **O Claude que pede os agentes** | a lista de agentes (nome e descrição) e o `CLAUDE.md` da pasta, com as suas regras de delegação |

O `CLAUDE.md` da pasta nunca vai para os agentes, e as skills nunca vão para
quem pede.

### Preciso entender de plugin do Claude Code?

Não. A pasta segue o formato de plugin do Claude Code porque é o que o
Claude Code entende, mas você só precisa criar os arquivos no formato da
próxima seção. O Colmeia cuida do resto: aponta o Claude para a pasta, abre
o agente certo, entrega as skills e aplica as permissões.

---

## Criar os seus agentes

Pelo app: **Editar agentes** (embaixo da lista de Agentes, ou em
Configurações) abre os arquivos da pasta configurada: agentes, skills,
permissões e `CLAUDE.md`. **+ Agente** e **+ Skill** criam o arquivo com um
modelo (e, sem `permissoes.json` na raiz, um `permissoes/<agente>.json` vazio,
em que tudo pede permissão). Ao salvar (botão ou Ctrl+S), o Colmeia confere o
arquivo (o `name` do cabeçalho igual ao nome do arquivo, JSON de permissões
só com `permissions`) e avisa de skill que não existe; a versão anterior fica
em `%APPDATA%\Colmeia\backups\agentes\<data-hora>\`.

**Excluir agente** (com o agente aberto no editor) pede confirmação e move o
arquivo dele, as permissões próprias e a memória para
`%APPDATA%\Colmeia\backups\agentes\<data-hora>_excluido_<nome>\`.
**Desfazer a exclusão** devolve tudo; as skills ficam onde estão.

**Agente com navegador.** Em **+ Agente**, marque *Este agente pode usar um
navegador* e escreva os sites (ex.: `olx.com.br, enjoei.com.br`). Num agente
que já existe, acrescente ao cabeçalho a linha `navegador: olx.com.br`. Vale na
próxima conversa.

- Abre um Chrome (ou Edge) **só dele**, com perfil separado: não vê as suas
  contas. O login que você fizer nele fica guardado para as próximas vezes.
- A **janelinha** mostra a tela ao vivo. **Assumir controle** a
  amplia e você clica e digita ali mesmo (login, CAPTCHA); **Abrir janela**
  mostra o navegador de verdade, para escolher arquivos ou logins que abrem
  outra janela. Com **Devolver ao agente** ele continua. **Pausar** segura e **Parar** fecha.
- Só os sites da lista abrem. `navegador: qualquer` libera os sites públicos,
  e aí ele pergunta antes de abrir, clicar e digitar.
- Enviar, comprar, publicar ou apagar pede a sua aprovação. O Colmeia reconhece
  esses botões pelo tipo e pelo texto; um botão com nome incomum pode escapar.
  Não dê a um agente um site em que um clique errado custe caro.
- **Arquivos:** o que ele baixa só sai do navegador com a sua aprovação, para
  `Downloads\Colmeia\<agente>`. Anexar um arquivo seu também pergunta.
- **Planilha, mapa e outras telas desenhadas:** ele trabalha pela imagem, o que é
  mais lento e erra mais; botões desenhados ali não são reconhecidos.
- O que o agente lê na página vai para o Claude. Em sistema da empresa,
  confira antes se você tem autorização.
- Numa **rotina** não há quem aprove: ele pesquisa e lê, mas não envia nem compra.
- Um agente usa um navegador por vez: com duas conversas, a segunda avisa que
  está em uso. Alguns sites recusam automação; o Colmeia não contorna isso.

**Já tem agentes numa pasta qualquer?** Clique em **Escolher pasta dos
agentes** (seção Agentes da barra). O Colmeia procura agentes também fora de
`agents/` (em subpastas `*/agents/`, em `.claude/agents/` e em `.md` soltos
com cabeçalho `name`/`description`) e prepara a pasta sozinho: cria o
`plugin.json`, copia os agentes para `agents/` e cria um `permissoes.json`
só de leitura, sem apagar nem sobrescrever nada. Depois disso, a pasta fica
vigiada: um agente criado, apagado ou editado aparece na barra em até 2 s.

Na mão, a estrutura é esta:

1. Crie uma pasta (por exemplo `C:\meus-agentes`) com esta estrutura:

   ```
   C:\meus-agentes\
     .claude-plugin\
       plugin.json                        obrigatório: o nome da pasta de agentes
     agents\
       revisor-terraform.md               um arquivo por agente (pelo menos 1)
     skills\
       revisao-terraform\
         SKILL.md                         o roteiro de cada skill
         scripts\  references\            arquivos de apoio da skill (opcional)
     CLAUDE.md                            opcional: regras de quem escolhe e delega
     permissoes\<agente>.json            o que cada agente pode rodar (ou permissoes.json)
     permissoes.json                      o que todos podem rodar (se faltar o do agente)
   ```

2. `.claude-plugin\plugin.json`: o nome da pasta de agentes (só letras,
   números, `-` e `_`):

   ```json
   { "name": "meus-agentes" }
   ```

3. `agents\revisor-terraform.md`: um arquivo por agente:

   ```markdown
   ---
   name: revisor-terraform
   description: Revisa código Terraform e aponta riscos. Somente leitura.
   skills: revisao-terraform
   tools: Bash, Read, Glob, Grep
   disallowedTools: Skill, Agent
   model: inherit
   ---

   Você é um engenheiro de plataforma sênior. Revise o Terraform da pasta
   atual seguindo a sua skill e entregue um relatório por severidade.
   Não altere arquivos.
   ```

   - `name`: como o agente aparece e como é pedido. Sem espaços nem acentos.
   - `description`: o que ele faz. É o que o Claude lê para escolher o agente.
   - `skills`: as skills dele (uma ou mais, separadas por vírgula).
   - `tools` / `disallowedTools`: ferramentas liberadas e bloqueadas.
   - O texto depois do `---` é o papel e as regras do agente. A seção
     `## Regras aprendidas` é onde o **Ensinar ao agente** acrescenta regras.
   - `memoria/<agente>.md` (opcional): o que o agente sabe sobre você, uma
     linha por fato. Entra no prompt do agente; o chat acrescenta fatos
     quando você aprova.

4. `skills\revisao-terraform\SKILL.md`: o roteiro. O nome da pasta é o que
   vai em `skills:`.

   ```markdown
   ---
   name: revisao-terraform
   description: Checklist de revisão de Terraform.
   ---
   # Revisão de Terraform
   1. Rode `terraform validate` e `terraform plan` (nunca `apply`).
   2. Verifique: estado remoto, versões fixadas, segredos no código, tags.
   3. Monte o relatório com o modelo em ${CLAUDE_SKILL_DIR}/references/modelo.md
   ```

   `${CLAUDE_SKILL_DIR}` vira o caminho da pasta da skill, para ela usar
   arquivos de apoio (`scripts/`, `references/`).

5. Permissões: `permissoes/<agente>.json` (o `name` do agente) vale só
   para ele; sem esse arquivo, vale o `permissoes.json` da raiz, para todos.
   **Agente sem nenhum dos dois não abre.** Formato:

   ```json
   {
     "permissions": {
       "allow": ["Bash(terraform validate*)", "Bash(terraform plan*)"],
       "deny":  ["Bash(terraform apply*)", "Bash(terraform destroy*)"]
     }
   }
   ```

   As regras `deny` barram o comando escrito do jeito previsto. Para
   garantir somente leitura, use também uma credencial de leitura.

6. `CLAUDE.md` (opcional): as regras para o Claude que **escolhe e delega**
   os agentes. Normalmente traz uma tabela de qual agente cuida de qual
   área e como delegar:

   ```markdown
   # Regras dos meus agentes

   | Agente | Skill | Escopo |
   | :--- | :--- | :--- |
   | `revisor-terraform` | `revisao-terraform` | Código Terraform |
   | `k8s-auditor` | `k8s-cluster-audit` | Clusters Kubernetes |

   1. Sempre delegue ao agente dono da área; não rode as skills você mesmo.
   2. Um pedido que cobre duas áreas vira um agente por área, cada um com a sua parte.
   3. Itens na seção "Fora do escopo" de um relatório: mostre ao usuário e pergunte
      antes de acionar outro agente.
   ```

   O Colmeia envia esse arquivo na resposta de `available_agents` (campo
   `rules`), a ferramenta que o Claude consulta antes de abrir agentes. Mudou
   o arquivo, vale no próximo pedido. O Claude Code não carrega sozinho um
   `CLAUDE.md` de dentro de uma pasta de plugin; por isso o Colmeia faz essa
   entrega. Limite: 20 KB.

7. No Colmeia: **Configurações** → **Escolher pasta…** → escolha a pasta. Os
   agentes aparecem na lista. Agente novo ou editado vale ao voltar para a
   janela, sem reiniciar.

8. Para um Claude pedir os agentes: em **Configurações** (rodapé esquerdo), **Conectar ao
   Claude Code** (uma vez). Numa sessão nova do Claude, peça pelo nome:
   *"Usando o Colmeia, abra o revisor-terraform na pasta infra/"*.

Se algo estiver fora do formato, o Colmeia diz o quê: pasta sem
`plugin.json`, nome inválido, skill listada sem `SKILL.md`, ou
arquivo de permissões com chave diferente de `permissions` ou agente sem
nenhum arquivo de permissões.

Se `permissoes/fonte.json` declarar `raiz_plugin` diferente da pasta
escolhida, as regras de caminho geradas para aquela pasta não casariam com
a real (e um agente leria a skill do outro, porque o Colmeia libera leitura
da pasta de agentes). O Colmeia troca o caminho nas regras ao abrir cada
agente, sem editar os arquivos, e mostra o aviso embaixo de **Agentes** (passe
o mouse sobre a linha da pasta).

---

## Ferramentas MCP do Colmeia

Depois de **Conectar ao Claude Code** (uma vez), toda sessão nova do Claude
Code ganha estas 8 ferramentas. Você não as chama diretamente: pede em
linguagem normal ("Usando o Colmeia, ...") e o Claude usa as ferramentas.
Elas precisam do Colmeia aberto. Como elas chegam ao Claude está em
[O Colmeia também é um servidor MCP](#o-colmeia-também-é-um-servidor-mcp).

| Ferramenta | Para que serve | O que recebe | O que devolve |
|---|---|---|---|
| `available_agents` | ver quais agentes você tem. O Claude chama esta primeiro | nada | nome e descrição de cada agente e, se existir, o `CLAUDE.md` da pasta (`rules`) |
| `spawn_agents` | abrir agentes no grid, cada um com a sua tarefa | lista de `{ agent, task }` (e opcionais: `name`, `cwd`, `worktree`, `permission_mode`) | o id de cada agente aberto. Recusa nome que não esteja na sua pasta |
| `wait_for_agents` | esperar os agentes terminarem ou precisarem de você | ids (opcional) e tempo máximo (até 60 s por chamada) | situação de cada um e, dos concluídos, o caminho dos relatórios (`reports`) |
| `read_agent_result` | ler a resposta final de um agente | id | o texto da resposta e os relatórios citados |
| `build_full_report` | juntar os relatórios de todos num só | ids, pasta e relatórios avulsos (todos opcionais) | o caminho do `relatorio-completo_DD-MM-AAAA.html` |
| `send_to_agent` | mandar mais uma mensagem a um agente aberto | id e texto | confirmação |
| `list_agents` | ver os agentes abertos e a situação de cada um | nada | lista com tarefa, pasta e situação |
| `close_agent` | fechar um agente | id | confirmação (o agente continua entrando no relatório completo) |

Regras que valem para todas:

- **Só os seus agentes:** nenhuma ferramenta abre um Claude genérico.
- **Só os agentes que ela abriu:** terminais que você abriu à mão ficam fora
  do alcance do MCP.
- **Você no controle:** agentes abrem no modo de permissão manual. Pedido de
  permissão ou pergunta aparece no painel e só você responde.
  `bypassPermissions`, `auto` e `dontAsk` nunca são aceitos pelo MCP.

---

## Relatório completo

Quando os agentes terminam, o Claude que os pediu chama `build_full_report` e
o Colmeia grava `relatorio-completo_DD-MM-AAAA.html` na pasta dos agentes:

- **Menu à esquerda:** *Visão geral* e um item por agente. Clicando num
  agente, aparece tudo o que ele encontrou.
- **Como o Colmeia acha cada relatório:** o agente termina a resposta com
  `RELATORIO: <caminho>` para cada arquivo que gravou. Sem essa linha, vale um
  `.html` novo na pasta dele.
- **Dados do relatório:** uma linha `DADOS: <caminho>.json` aponta o JSON
  do relatório (`meus-agentes/relatorio@1`). `read_agent_result` devolve em
  `data` o resumo validado: contagem por severidade, destaque, tendência
  (novos/resolvidos) e `fora_do_escopo`, que o Claude mostra ao usuário como
  sugestão, sem acionar outro agente sozinho.
- **Agente sem relatório HTML:** entra com a resposta final, para nenhum
  achado ficar de fora.
- **Exportar PDF:** botão no topo do menu. Monta todos os agentes em sequência,
  um por página, e abre a janela de impressão: escolha **Salvar como PDF**.
- **Agentes já fechados** também entram.
- **Mesmo visual:** todo agente recebe o mesmo padrão de CSS para os
  relatórios, e o relatório completo aplica esse padrão também aos
  relatórios antigos.
- **Nome do arquivo:** usa hífens (`28-10-2026`) porque o Windows não aceita
  barra em nome de arquivo. Gerado de novo no mesmo dia, vira `_2`, `_3`, sem
  sobrescrever.

---

## Backup

Em **Configurações → Backup**, o Colmeia guarda uma cópia de tudo num
repositório **privado** seu no GitHub: a pasta de dados do app (agentes,
rotinas, custos, anexos) e as conversas do Claude Code
(`~/.claude/projects`). Cada arquivo é comprimido e **cifrado** (formato age)
antes de sair do seu PC, com uma chave de backup que fica guardada cifrada
pela **sua senha**; sem a senha, o conteúdo dos arquivos não pode ser lido. O repositório é privado.

Configurar (uma vez): informe o **nome do repositório**, um **token do
GitHub** (com o escopo `repo`) e a **senha de cifra**. O Colmeia cria o
repositório privado (e recusa se não for privado), guarda token e senha no
cofre do sistema (Credential Manager do Windows, protegido pelo seu login) e
faz o primeiro envio.

Depois:

- **Backup diário às 23h59**: roda sozinho (dá para desligar no mesmo lugar) e
  também quando o PC voltar, se perdeu o horário. Só os arquivos que mudaram
  são enviados.
- **Fazer backup agora**: envia na hora.
- **Trocar a senha de cifra**: recifra só a chave (não os dados), então é
  rápido e não perde o backup que já existe.
- **Restaurar neste PC**: em outro computador, informe o repositório, o token
  e a senha; o Colmeia baixa tudo, decifra e grava os arquivos de volta.

> Guarde bem a senha de cifra: ela não fica no GitHub e, sem ela, o backup
> não pode ser restaurado.

---

## Atualização

O Colmeia consulta as releases ao abrir e a cada 30 minutos. Quando sai
uma versão nova, aparece um aviso no canto superior esquerdo:

- **Atualizar agora**: salva a sessão, baixa a versão, confere a assinatura,
  instala e abre de novo. Feche as outras janelas do Colmeia antes.
- **Atualizar depois**: o aviso volta em 3 horas.

O instalador de cada versão é assinado com a chave do projeto, e o Colmeia
só instala o que tiver essa assinatura.

---

## Documentação

- [Manual de uso](MANUAL.md): tela, atalhos, problemas comuns
- [Arquitetura](ARQUITETURA.md): como funciona por dentro
- [Regras](REGRAS.md): cada regra e onde está no código
- [Windows](WINDOWS.md): compilar e testar no Windows
- [Worklogs](worklog/): decisões, problemas com causa raiz e testes
- [Diagramas](../excalidraw/): visões em Excalidraw, como
  [Colmeia e agentes](../excalidraw/25-colmeia-e-agentes.excalidraw) e
  [Relatório completo](../excalidraw/26-relatorio-completo.excalidraw)

---

## Para desenvolvedores

App em Tauri 2 (Rust + TypeScript; WebView2 no Windows, WebKitGTK no Linux).

| Caminho | O que é |
|---|---|
| `crates/colmeia-core` | Núcleo sem interface: terminais (PTY), histórico, status e detector do diálogo de confiança |
| `src-tauri` | App Tauri; também os subcomandos `colmeia hook` e `colmeia mcp` |
| `src` | Interface (TypeScript, xterm.js, dockview) |
| `tests/e2e` | Testes de ponta a ponta (WebDriver) e o Claude simulado |

```bash
npm install
npm run tauri dev          # desenvolvimento
npm run tauri build        # Windows: .exe e .msi em target\release\bundle\ (precisa da chave de assinatura, ver docs/WINDOWS.md)
cargo test --workspace     # testes
```

**Publicar uma versão:** troque a versão em `Cargo.toml`, `package.json` e
`src-tauri/tauri.conf.json` (e rode `npm install --package-lock-only`),
faça o commit e crie a tag: `git tag -a vX.Y.Z -m "o que mudou"` e
`git push origin main vX.Y.Z`. A CI testa, gera e assina os instaladores e
publica a release; os Colmeias instalados recebem o aviso.

Linux (Ubuntu 22.04+), dependências do sistema:

```bash
sudo apt-get install -y build-essential pkg-config libssl-dev file \
  libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev \
  libayatana-appindicator3-dev librsvg2-dev
```

Testes de interface: `node tests/e2e/ui-windows.mjs` (Windows) e
`scripts/e2e-webdriver.sh` (Linux), ambos com o Claude simulado.
