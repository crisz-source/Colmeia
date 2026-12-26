# 2026-12-26 — Chat abre no fim, botão "ir para o fim" e Radars como Rotinas

- **Status:** feito e testado, sem commit. Vai na 0.12.0, junto com as
  Rotinas.
- **Pedido:**
  1. Conversa aberta pelo Histórico ou pelos favoritos deve começar na última
     mensagem, com um botão para voltar ao fim.
  2. Limpar o que sobrou dos testes.
  3. Trocar os scripts Radar IA e Radar Vagas por Rotinas do Colmeia.
  4. Escrever um CHANGELOG.

## 1. Chat no fim

**Causa raiz.** O fluxo `openHistory` → `chat.open()` → `activate()` rolava
o `#chat-log` para o fim. Só que, nesse momento, o log ainda estava com
`display:none`: ele só aparece com `.home.chatting`, aplicado por
`showHome(true)` depois que o `open` resolve. Com altura 0, `scrollTop =
scrollHeight` não tinha efeito, e a conversa abria no topo.

**Correção** (`src/chat.ts`):
- Um `ResizeObserver` vigia o log e a conversa ativa.
- Enquanto o usuário está "grudado" no fim (a menos de 80 px), toda mudança de
  tamanho rola para o fim. Isso cobre o log aparecer depois, o Markdown
  terminar de renderizar e as respostas que chegam.
- Quando o usuário sobe para ler, nada o puxa de volta. Se a conversa crescer
  enquanto ele lê, o botão fica em destaque (`has-new`).
- O botão `#chat-to-bottom` (ícone `arrowDown`) aparece a mais de 240 px do
  fim e rola suave, ou na hora se o sistema pede "reduzir movimento".

**Teste e2e novo:** uma conversa de 40 trocas, de 5 dias atrás, no Histórico.
O teste confere que ela abre a 0 px do fim (conteúdo de 5206 px numa janela
de 539 px). Depois sobe ao topo, onde o botão aparece (print
`08b-ir-para-o-fim`), e clica nele, voltando a 0 px.

**Dois erros do próprio teste, corrigidos:**
- `agent: null` no `historico.json` derrubava a leitura da lista inteira (o
  campo é `String`), o que levou junto outros 2 testes do Histórico. Agora é
  `""`, como nas conversas reais com o Claude.
- O `until` tratava a distância `0` como "ainda não". Agora devolve um objeto.

**Resultado:** e2e Windows com 62 ✅ e "tudo passou". `tsc` ok e `cargo test
rotinas` com 9/9.

## 2. Limpeza
- As instâncias de teste `teste-rotinas` e `teste-email` foram fechadas.
- A tarefa `\Colmeia-teste-rotinas\teste-noticias` saiu do Agendador.
- A senha de app do Gmail saiu de `radar_ia.py`. Ela ficava no modelo do
  `config.env` e agora o campo vem vazio. Conferido com grep na pasta de
  agentes: "nenhuma senha no código" e `py_compile` ok. Como a senha aparece
  em conversas antigas, o recomendado é gerar uma senha de app nova.

## 3. Radars como Rotinas

**Desenho.** A rotina roda o agente, e o script faz o que não é trabalho de
IA:
- `radar_ia.py --preparar` imprime o pedido da rodada: a pergunta, onde
  salvar o blog e a resposta, e o comando de entrega.
- `radar_vagas.py --preparar` faz a coleta (SEEK + LinkedIn, de 10 a 30 min)
  e imprime o mesmo pedido de antes, com a cobertura.
- `--entregar <arquivo>`:
  - manda o e-mail pelo `config.env` de sempre;
  - no Vagas, também conta as vagas novas (`vistas.json`);
  - grava `enviado-HHMM.ok` e, se esse arquivo já existe, não envia de novo
    (regra 2 das rotinas);
  - só aceita `blog-ia-*` ou `vagas-*` dentro de `~/radar-ia` ou
    `~/radar-vagas`.

**Permissões** (`permissoes.json`, comum a todos os agentes):
- os 4 comandos exatos (`--preparar` e `--entregar *` de cada script);
- `Edit(~/radar-ia/**)` e `Edit(~/radar-vagas/**)`.

Nada além disso foi liberado.

**Colmeia** (`rotinas.rs`):
- **Problema:** a coleta passa dos 10 min que o Bash do Claude aceita por
  padrão.
- **Correção:** a rodada passa `BASH_MAX_TIMEOUT_MS=3600000` (1 h), abaixo do
  limite de 2 h da rodada, a menos que a variável já exista.

**Teste real, Radar IA** (instância isolada `teste-radar`, debug exe):
- O blog `blog-ia-2026-12-26_0330.html` foi gerado, o e-mail chegou
  ("E-mail enviado" no `radar.log`) e o `enviado-0330.ok` foi gravado.
- Custo: US$ 2,23, contra US$ 1,49 do script na rodada de 25/12 às 17h.
- Status **permissao**: o agente tentou um `grep` pelo Bash para conferir as
  notícias e foi negado. O pedido da rotina agora diz para usar o Bash só nos
  dois comandos do script e Read, Grep e Glob para o resto.

**Teste real, Radar Vagas** (mesma instância, rodou com o pedido antigo):
- A coleta levou 25 min (03:31 a 03:56) numa única chamada do Bash, o que
  confirma que o limite de 1 h funciona.
- O SEEK recusou as 13 buscas com 403 e o LinkedIn deu vários 429; as 200
  vagas vieram do LinkedIn.
- A página `vagas-2026-12-26_0331.html` foi gerada com 161 vagas, 35 delas
  novas. O e-mail saiu uma vez e o `enviado-0331.ok` foi gravado.
- Custo: US$ 3,87, contra US$ 3,56 a 4,27 do script.
- Status **permissao**: o agente tentou 3 scripts auxiliares pelo Bash, foi
  negado e montou a página com Write. A mesma correção de pedido do Radar IA
  vale aqui. Ela não foi testada numa rodada nova (cada uma custa de US$ 2 a
  4).

**Ainda não migrado de verdade.** As rotinas existem só na instância de teste.
A troca acontece depois da 0.12.0 publicada:
1. Criar as rotinas no Colmeia instalado.
2. **Desativar** (sem apagar, para poder voltar) as 6 tarefas
   "Radar IA/Vagas 08h00/12h00/17h00".
