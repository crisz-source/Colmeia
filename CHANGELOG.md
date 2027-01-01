# Changelog

O que muda em cada versão do Colmeia. Formato baseado em
[Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/); versões seguem
[SemVer](https://semver.org/lang/pt-BR/). O detalhe de cada mudança (decisões,
causa raiz e testes) fica em `docs/worklog/`.

## [0.12.14] — 2027-01-01

### Mudado
- **Navegador do agente: um único interruptor.** Ao criar um agente, a opção
  agora é só **"Este agente pode abrir o Chrome"** — sem precisar listar sites.
  Marcando, o agente pode abrir **qualquer site** (grava `navegador: qualquer`
  no cabeçalho). Quem quiser restringir a domínios específicos ainda pode editar
  a linha `navegador:` do cabeçalho na mão (ex.: `navegador: olx.com.br`).
- **O agente clica e digita sozinho, como o Claude.** Mesmo em "qualquer site",
  abrir, clicar, rolar e digitar ficam livres; só **enviar, comprar, publicar,
  apagar ou entrar (login)** pedem a sua aprovação, e senha/cartão ele nunca
  preenche. (Antes, com "qualquer", ele parava para pedir licença a cada clique
  e digitação.)

## [0.12.13] — 2026-12-30

### Adicionado
- **Agentes com navegador próprio.** Ao criar um agente, a opção "Este agente
  pode usar um navegador" e a lista de sites dão a ele um Chrome (ou Edge) só
  dele, com perfil separado e sem as contas do usuário. Em agente que já
  existe, é a linha `navegador: site.com.br` no cabeçalho.
- **Janelinha ao vivo** ao lado, com o endereço, o que o agente está fazendo e
  os botões **Assumir controle**, **Pausar** e **Parar**. Ela se destaca quando
  o agente precisa de você (login, CAPTCHA).
- **Usar a página dentro da janelinha:** ao assumir o controle ela amplia, e
  você clica, rola e digita ali (login, por exemplo). **Abrir janela** traz o
  navegador de verdade.
- **Sistemas de trabalho:** lê e clica dentro de iframes; em telas desenhadas
  (planilha, mapa) usa a imagem, cliques por posição e teclado.
- **Arquivos:** baixa para `Downloads\Colmeia\<agente>` e anexa arquivos do
  computador, sempre com aprovação. Programas não são guardados; chaves e
  senhas não são anexadas.
- **Limites:** só abre os sites da lista; ação com efeito (enviar, comprar,
  publicar, apagar) pede aprovação, com detecção pelo tipo e texto do botão;
  não preenche senha, código nem cartão.

## [0.12.12] — 2026-12-30

### Melhorado
- **Rotinas: parada graciosa perto do limite de tempo.** Cada rodada agora
  avisa o agente de quanto tempo ele tem (o limite da rodada menos uma margem;
  ~110 min no padrão de 2 h). Ao se aproximar desse tempo, o agente para de
  começar tarefas novas, fecha o que está em andamento e grava o registro
  `<estado>` com o que ficou pendente — assim a próxima rodada **continua de
  onde parou** em vez de refazer. O encerramento no limite segue como rede de
  segurança, e a mensagem de erro passa a mostrar o limite real (antes dizia
  "2 horas" fixo mesmo quando o limite era outro).

## [0.12.11] — 2026-12-28

### Adicionado
- **Cancelar agendamento de um agente nas Rotinas.** Dentro de uma rotina, o
  botão "Cancelar agendamento" desliga de uma vez **todas as rotinas daquele
  agente** (desmarca "Rodar nos horários" e tira as tarefas do Agendador do
  Windows). Nada é apagado — o histórico e as configurações ficam, e é só
  remarcar "Rodar nos horários" para religar.

## [0.12.10] — 2026-12-28

### Corrigido
- **Mini-colmeia só para agentes aninhados.** Na 0.12.9, *todos* os agentes
  abertos pelo MCP (inclusive os de topo, do `spawn_agents` do seu Claude) iam
  para a mini-colmeia, tirando-os do grid principal — a função central de
  acompanhar os agentes no grid. Agora só os **aninhados** (um agente que abre
  outro) vão para a mini; os agentes de topo seguem no grid, como sempre. O
  backend marca o aninhamento (um agente que abre outros herda `COLMEIA_IN_AGENT`,
  e o MCP dele repassa isso), então a distinção é confiável.

## [0.12.9] — 2026-12-27

### Adicionado
- **Mini-colmeia: painel flutuante dos agentes aninhados.** Quando um agente
  abre outro (o QA chamado numa conversa, o e-mail que chama o redator...),
  esse agente passa a aparecer num **painel flutuante dentro da janela do
  Colmeia**, em vez de tomar o grid principal. O painel tem uma aba por agente;
  você o arrasta pela barra de cima, redimensiona pela ponta superior-esquerda
  e recolhe. A posição e o tamanho ficam guardados.
- **Destaque quando precisam de você.** Se um agente do painel pede permissão
  ou faz uma pergunta, o painel se destaca (borda âmbar) e vem para a frente,
  abrindo a aba dele; a notificação do Windows continua vindo pelo caminho de
  sempre.

### Mudado
- Agentes abertos por outro agente (ou por um Claude pelo MCP) não entram mais
  no grid de terminais; vão para a mini-colmeia. Os terminais que **você** abre
  seguem no grid como antes.

## [0.12.8] — 2026-12-27

### Adicionado
- **Backup cifrado no GitHub.** Em Configurações → Backup, o Colmeia guarda
  uma cópia de tudo — a pasta de dados do app (agentes, rotinas, custos,
  anexos) e as conversas do Claude Code (`~/.claude/projects`) — num
  repositório **privado** seu no GitHub. Cada arquivo vai **comprimido e
  cifrado** com uma chave de backup (age); a chave fica guardada cifrada com a
  **sua senha**. Sem a senha, o conteúdo dos arquivos não pode ser lido (o repositório é privado).
- **Configuração em um passo.** Você informa o nome do repositório, um token
  do GitHub e a senha de cifra; o Colmeia cria o repositório privado (e recusa
  se não for privado), guarda token e senha no cofre do sistema (Credential
  Manager, protegido pelo seu login do Windows) e faz o primeiro envio.
- **Automático e manual.** Um backup roda sozinho todo dia às **23h59** (dá
  para desligar; roda também quando o PC voltar, se perdeu o horário) e há o
  botão **Fazer backup agora**. Só os arquivos que mudaram são reenviados.
- **Trocar a senha** recifra só a chave, não os dados — rápido e sem perder o
  que já está no backup.
- **Restaurar em outro PC.** **Restaurar neste PC** baixa o repositório e,
  com a sua senha, decifra e grava os arquivos de volta em seus lugares (sem
  deixar o token salvo no disco).

## [0.12.7] — 2026-12-27

### Adicionado e mudado
- **Modo de janela.** Em Configurações → Aparência, escolha como o Colmeia
  abre: Janela, Maximizada, Tela cheia ou Sem borda. A escolha fica salva e
  é reaplicada sempre que o Colmeia abre, **inclusive depois de uma
  atualização** (antes ele voltava para o modo janela).
- **Histórico como no Claude Code.** Saíram as pastas por data (Hoje, Ontem,
  Últimos 7 dias...). Agora é uma lista corrida: as favoritas no topo e, logo
  abaixo, a seção **Recentes**, que recolhe com um clique e lembra se você a
  deixou aberta ou fechada.
- **Histórico sem os limites de quantidade.** Ao reabrir uma conversa do
  Histórico ela vem inteira (antes só as últimas 400 mensagens), e a lista
  guarda todas as conversas (antes no máximo 200). Seguem valendo um teto de
  memória para imagens e o corte de saídas de ferramenta muito longas; e
  conversas já descartadas pelo limite antigo não voltam.

## [0.12.6] — 2026-12-27

### Adicionado e mudado
- **Trava de recursos nas rotinas.** No formulário da rotina, o campo
  "Recursos que usa" (ex.: `gmail-pbh, planilha-vagas, ~/radar-ia`) diz o
  que ela não pode dividir com outra rotina ao mesmo tempo. Antes de rodar,
  a rotina pega a trava de cada recurso; se outra estiver usando, espera até
  15 min e, passado isso, a rodada fica **adiada**, com o aviso de quem
  estava usando ("Radar IA estava usando gmail-pbh"). Os nomes não ligam
  para maiúsculas nem para `\` ou `/` no fim. Trava de uma rodada cujo
  processo morreu (PC desligou, travou) não bloqueia mais: vale para esta
  trava e para a que impede a mesma rotina de rodar duas vezes.
- **Corrigido: conversa antiga abria no modelo errado.** Ao reabrir uma
  conversa do Histórico, valia o modelo do agente escolhido na pílula
  naquele momento (ex.: e-mail no Haiku deixava todas em Haiku). Agora vale
  o modelo guardado para o agente da própria conversa.
- **"Agora" com uma colmeia.** Nas barras de Custos › Uso do plano, o
  traço que marca quanto do período já passou virou uma colmeia apoiada na
  barra, com um traço fino até o ponto exato.
- **Colmeia ao vivo: dá para ver quem chamou quem.** A linha entre o Claude
  e o agente que ele chamou (ex.: o QA) passava por baixo dos favos e sumia.
  Agora ela vai por cima, mais grossa e com contorno, com um ponto em cada
  ponta e uma abelhinha indo e voltando enquanto o agente trabalha. Os nomes
  continuam por cima da linha.
- **Histórico em pastas.** Favoritas, Hoje, Ontem, Últimos 7 dias e Mais
  antigas viram pastas que abrem e fecham com um clique, cada uma com a
  quantidade de conversas. Favoritas e Hoje começam abertas e as outras
  fechadas; o que você abrir ou fechar fica guardado. Ao favoritar, a pasta
  Favoritas abre. Com busca, todas abrem para mostrar o que foi achado.

## [0.12.5] — 2026-12-27

### Mudado
- **Nada atualiza sozinho.** Quando sai versão nova, o item da versão na
  barra só fica amarelo com o selo "Nova versão disponível". O aviso com
  **Atualizar agora** e **Atualizar depois** abre quando você clica nele.
  "Atualizar depois" fecha o aviso e o selo continua amarelo. A procura
  segue de 5 em 5 minutos.
- **Histórico mostra o nome do agente** (ou "Claude", sem agente), no lugar
  do começo da conversa. Conversa renomeada mostra o nome que você deu. O
  começo da conversa, a pasta e a data aparecem ao passar o mouse.
- **Uso do plano com a cara do Colmeia:** barra laranja e uma abelha voando
  na ponta do que já foi usado.
- **Notas da atualização** vêm do changelog da versão, não da mensagem do
  último commit.

## [0.12.4] — 2026-12-26

### Adicionado
- **Anexar qualquer arquivo no chat**: PDF, planilha, .zip, código, até 50 MB
  e 10 arquivos por mensagem, pelo clipe, arrastando ou com Ctrl+V. Imagem
  continua indo como imagem; o resto é gravado em `anexos/` na pasta de
  dados do Colmeia (cada um numa pasta, com o nome original, limpo de
  caminhos) e o agente recebe o caminho, com a pasta liberada para leitura
  sem pedir permissão. Na conversa, o anexo aparece como um cartão com nome,
  tipo e tamanho. Anexos com mais de 30 dias são apagados.

- **Modelo por agente.** O modelo escolhido na caixa (Padrão, Opus, Sonnet ou
  Haiku) fica guardado no agente e volta sempre que ele for escolhido, até
  você trocar de novo. Ex.: e-mail no Haiku e editor-de-video no Opus. O
  Claude sem agente tem o seu próprio.

- **Largura da barra lateral ajustável**, como no Claude: arraste a borda
  direita da barra (de 200 a 520 px); a largura fica guardada. Duplo clique
  na borda volta ao padrão.

### Mudado
- **Uso do plano em tempo real.** Com a aba aberta, os números se atualizam
  sozinhos a cada 10 s com o uso que chega em cada resposta do chat e das
  rotinas, e o marcador "Agora" anda. Se não houver resposta há 5 min, o
  Colmeia faz sozinho a pergunta mínima ao Haiku (antes eram 30 min). O
  botão Atualizar agora continua, mas não é mais preciso.
- **Histórico só com o nome da conversa**, como no Claude. O agente, a pasta e
  a data continuam na dica ao passar o mouse.
- **A atualização começa na hora.** Ao achar versão nova, o Colmeia já
  atualiza, sem a contagem de 10 segundos. Com conversa ou agente
  trabalhando, ele espera terminar.

### Corrigido
- **Procura de atualização dando "Not Found" durante o build.** A release da
  tag era criada pelo primeiro job que terminava e virava "a mais nova" antes
  de ter o `latest.json`. Agora ela nasce como rascunho e só é publicada pelo
  último job, já com o `latest.json`.

## [0.12.3] — 2026-12-26

### Adicionado
- **Custos › Uso do plano.** Uma aba nova no painel de Custos com o mesmo
  desenho de claude.ai › Configurações › Uso: sessão atual (janela de 5 h) e
  esta semana, com a porcentagem usada, a hora em que reinicia, o marcador
  "Agora" e uma frase sobre o ritmo ("Dentro do previsto…"). Os números vêm
  do próprio Claude Code: cada resposta do chat ou de rotina traz um evento
  `rate_limit_event`, e o Colmeia guarda o último. **Atualizar agora** (e a
  abertura com dados de mais de 30 min) faz uma pergunta mínima ao Haiku.
- **Versão nova em destaque.** Assim que a procura acha versão nova,
  "Colmeia v…" fica amarelo na barra, com o selo **Nova versão disponível**,
  sem precisar clicar. A procura passa a ser de 5 em 5 minutos.

### Corrigido
- As novidades de quem pula versões (ex.: 0.12.1 → 0.12.3) mostram tudo o que
  mudou desde a versão anterior, e o tour não repete a mesma parada.

## [0.12.2] — 2026-12-26

### Adicionado
- **Atualização sozinha.** O Colmeia procura versão nova de 2 em 2 minutos
  (antes, 30; na 0.12.3, de 5 em 5). Ao achar, mostra o aviso e começa a atualizar sozinho em
  10 segundos, com **Atualizar depois** para adiar. Com conversa ou agente
  trabalhando, espera terminar. Só a versão instalada atualiza sozinha; a de
  teste só avisa.
- **Novidades depois de atualizar.** Na primeira abertura da versão nova, uma
  janela mostra o que mudou e quanto tempo a atualização levou. **Mostrar na
  tela** chama a abelha do tour, que voa até cada coisa nova.
- **Instalar tudo.** Sem o Claude Code (ou, no Windows, sem o Git), as
  boas-vindas explicam que o Colmeia usa o Claude Code, não o app Claude de
  conversar, e um botão instala o Git (pelo winget) e o Claude Code (pelo
  instalador oficial). Em seguida já abre o login, o único passo que sobra.
  **Passo a passo** mostra como fazer à mão. O Git instalado fora do PATH é
  achado nas pastas padrão.
- **Escolher pasta dos agentes** subiu para logo abaixo de Colmeia ao vivo, e
  o tour ganhou uma parada nele.

### Corrigido
- **Barra lateral em tela de notebook.** Com a janela baixa (até 1050 px de
  altura), as listas de Agentes, Rotinas e Histórico rolavam cada uma por
  dentro, e o Histórico ficava com espaço para um item só. Agora a barra
  inteira rola numa só, com itens mais compactos, e o rodapé (versão, Custos e
  Configurações) fica preso embaixo. Em janela estreita (até 1000 px), a barra
  fica mais fina.

## [0.12.1] — 2026-12-26

### Adicionado
- **Agente novo aparece sozinho.** O Colmeia vigia a pasta dos agentes (a
  cada 2 s): criou, apagou ou editou um agente, a barra atualiza sem clicar
  em nada nem reiniciar. Um agente posto fora de `agents/` (em `*/agents/`,
  em `.claude/agents/` ou um `.md` solto com cabeçalho `name`/`description`)
  é copiado para `agents/` na hora.
- **Escolher a pasta dos agentes e já usar.** Link "Escolher pasta dos
  agentes" na seção Agentes. Se a pasta não está no formato de plugin, o
  Colmeia prepara sozinho: cria o `.claude-plugin/plugin.json`, copia os
  agentes (e as skills da mesma subpasta) para `agents/` e cria um
  `permissoes.json` só de leitura. Nada é apagado nem sobrescrito.
- **Excluir agente** em Editar agentes. O arquivo do agente, as permissões
  próprias e a memória vão para a lixeira do Colmeia
  (`backups/agentes/<data>_excluido_<nome>/`); **Desfazer a exclusão** traz
  tudo de volta. As skills ficam. Se alguma rotina usa o agente, o aviso diz
  qual.
- **Versão do Colmeia na barra**, acima de Custos ("Colmeia v0.12.1").
  Com versão nova disponível, aparece o botão **Atualizar**: um clique abre o
  aviso de atualização, que baixa, instala e abre o Colmeia de novo. Sem
  versão nova, o clique procura atualização na hora. O botão continua
  aparecendo mesmo depois de "Atualizar depois".
- **Só o app Claude (desktop) instalado:** o Colmeia usa o Claude Code que o
  app baixa (`%APPDATA%\Claude\claude-code\<versão>`, também na versão da
  Microsoft Store). Sem nenhum dos dois, as boas-vindas têm o botão
  **Instalar o Claude Code**, que roda o instalador oficial.

### Corrigido
- **Um agente com nome inválido** (ex.: `Meu Agente.md`) recusava a pasta
  inteira. Agora só ele fica de fora, com um aviso.
- **Teste de custo instável no CI:** lia a tela antes da 3ª resposta chegar.

## [0.12.0] — 2026-12-26

### Adicionado
- **Rotinas: agentes que rodam sozinhos em horários fixos.** Cada rotina tem
  agente, pedido, pasta, horários, dias da semana e modelo. Ela roda pelo
  Agendador do Windows (`Colmeia\<id>`) sem precisar do app aberto, e não
  pede permissão no meio: o que o `permissoes.json` não libera é negado e
  aparece na rodada.
  - Painel com cada rodada: status, duração, custo e resumo. Dá para abrir a
    conversa, continuar no chat e exportar.
  - **Registro entre rodadas** (`<estado>`), para não repetir o que já foi
    feito. Antes de agir fora, a rodada confere no destino se a ação já foi
    feita.
  - **Trava contra rodadas sobrepostas:** a que chega com outra rodando fica
    como "pulada".
  - **Aviso no fim:** no rodapé e na notificação com o app aberto; toast do
    Windows com ele fechado.
  - **Rodada quieta:** sem novidade, a rodada fica registrada, mas sem
    notificação (`<nada-novo/>`).
  - **Comandos longos:** dentro de uma rodada, o Bash aceita até 1 h
    (`BASH_MAX_TIMEOUT_MS`), dentro do limite de 2 h da rodada.
- **Botão "ir para o fim" no chat.** Ele aparece quando você sobe na conversa.
  Fica em destaque quando chega resposta nova enquanto você está lendo mais
  acima.

### Corrigido
- **Conversa aberta pelo Histórico ou pelos favoritos começava no topo.**
  - **Causa:** a rolagem era feita enquanto o chat ainda estava escondido
    (altura 0).
  - **Solução:** o chat agora acompanha o tamanho da conversa e abre na última
    mensagem. Enquanto você está no fim, segue as respostas novas; quando você
    sobe para ler, não puxa mais para baixo.
- **O registro interno das Rotinas aparecia no chat.** Ao abrir a conversa de
  uma rodada, o bloco `<estado>…</estado>` e a marca `<nada-novo/>` saíam no
  texto. Agora ficam escondidos na exibição; o arquivo da conversa não muda.

### Testes
- Testes unitários das Rotinas: agenda, estado, trava, rodada quieta.
- **E2E Windows:**
  - painel de Rotinas;
  - conversa longa do Histórico abre no fim;
  - o botão aparece ao subir e volta ao fim.

## [0.11.2] — 2026-12-25
- Conectar sozinho na primeira abertura.
- Tour para quem ainda não tem agentes.
- README novo.
- Atualização sem precisar do `gh`.

## [0.11.1] — 2026-12-24
- O tour mostra cada parte funcionando.
- Saíram os cartões da tela inicial.

## [0.11.0] — 2026-12-24
- Boas-vindas, tour, colmeia ao vivo, memória e privacidade.

## [0.10.0] — 2026-12-23
- Custos, editor de agentes, código, diff, subagentes, Histórico e notificação
  clicável.

[0.12.0]: https://github.com/crisz-source/Colmeia/compare/v0.11.2...v0.12.0
[0.11.2]: https://github.com/crisz-source/Colmeia/compare/v0.11.1...v0.11.2
[0.11.1]: https://github.com/crisz-source/Colmeia/compare/v0.11.0...v0.11.1
[0.11.0]: https://github.com/crisz-source/Colmeia/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/crisz-source/Colmeia/compare/v0.9.1...v0.10.0
