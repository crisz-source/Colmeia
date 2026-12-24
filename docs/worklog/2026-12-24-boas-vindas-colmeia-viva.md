# Boas-vindas, colmeia viva, agentes que aprendem e privacidade

- **Data:** 2026-12-24
- **Status:** publicado na 0.11.0 (aprovado pelo usuário na versão de teste)
- **Entrega:** uma versão só no fim (pedido do usuário), depois de aprovada a
  versão de teste.

## Pedido (escolhido pelo usuário da lista de ideias)
1. Ditado por voz.
2. Boas-vindas em 3 passos (claude instalado e logado → pasta dos agentes →
   primeira mensagem), cada passo com ✓ ou o que falta e um botão para
   resolver; mais um mini tutorial animado, divertido e curto.
3. "Criar meu primeiro agente" com modelo explicado linha a linha.
4. Tela inicial com cartões de pedidos sugeridos.
5. Configurações em linguagem de uso.
6. Mapa da colmeia ao vivo (hexágonos por agente; linhas animadas quando um
   Claude delega pelo MCP).
7. Temas "mel" e "noite na colmeia".
8. Memória do agente (ver e editar numa aba).
9. "Ensinar isso ao agente": correção vira regra no arquivo, com diff.
10. Modo privado.
11. Esconder dados sensíveis antes de enviar.
12. Lembrete de pausa.
13. Colmeia que cresce com o uso.

Decisões sem resposta explícita, seguindo a opção recomendada:
memória = o agente sugere e o usuário aprova; dados sensíveis = avisa e
oferece ocultar.

## Fatos conferidos antes
- `claude auth status` (2.1.345) devolve JSON com `loggedIn` e
  `authMethod`: serve para o passo 1 das boas-vindas.
- Tema hoje: `light`/`dark` em `data-theme`, seguindo o sistema se não
  houver escolha (`src/theme.ts`).

## Plano
- **Fase 1:** comando `setup_status` (claude encontrado, versão, logado,
  pasta dos agentes válida, quantos agentes, MCP conectado); `create_agents_dir`
  cria o esqueleto do plugin numa pasta nova. Janela de boas-vindas na
  primeira abertura (e sempre que faltar algo essencial). Tutorial com
  balões e uma abelha que voa entre os pontos da tela real (pula, roda uma
  vez, revê em Configurações, respeita "reduzir movimento"). Modelo de
  agente comentado. Cartões de sugestão (campo opcional `sugestoes:` no
  agente; sem ele, usa a descrição e os agentes mais usados).
  Configurações reorganizadas por assunto, com notificações ligáveis.
- **Fase 2:** temas como "pele" sobre a base clara/escura
  (`data-skin`), com terminal próprio; mapa da colmeia (SVG, estado de cada
  agente pelos painéis e conversas, linhas de delegação do MCP); colmeia da
  tela inicial que ganha favos com o uso.
- **Fase 3:** `memoria/<agente>.md` lido em toda conversa do agente; o
  agente marca sugestões com uma linha `MEMORIA:` e o chat mostra
  "Lembrar isto?"; aba Memória no editor. "Ensinar ao agente": a correção
  vira uma regra curta (Claude rápido), mostrada como diff do arquivo do
  agente antes de gravar.
- **Fase 4:** modo privado (fora do Histórico e dos custos; transcript
  apagado ao fechar); detector de CPF, senhas, tokens e chaves antes do
  envio; lembrete de pausa configurável; microfone que aciona a digitação
  por voz do Windows.

## O que ficou pronto
| Pedido | Como ficou |
|---|---|
| Boas-vindas em 3 passos | `setup_status` (versão e `loggedIn` do `claude`, pasta, MCP); janela na 1ª abertura e sempre que faltar algo; "Criar minha colmeia" monta a pasta com o agente `assistente` |
| Mini tutorial | 8 paradas na tela real, abelha voando entre elas, setas/Esc, confete de favos no fim; respeita "reduzir movimento" |
| Agente de exemplo | `agent_template`: cabeçalho com `#` explicando cada campo e corpo com `<!-- -->`; usado também pelo "+ Agente" do editor |
| Cartões na tela inicial | campo opcional `sugestoes:` (separado por `\|`, até 6); agentes mais usados primeiro; sem agentes, "Criar meu primeiro agente" |
| Configurações em linguagem de uso | Conectar ao Claude Code · Onde ficam meus agentes · Aparência · Notificações · Bem-estar · Ajuda · Sobre |
| Colmeia ao vivo | SVG de favos; estado em palavras; "!" em quem precisa de você; linhas animadas para os abertos por um Claude (MCP); clique leva ao agente; contador no botão |
| Temas mel e noite | `data-skin` sobre a base clara/escura, com paleta de terminal e de sintaxe própria |
| Memória | `memoria/<agente>.md`; o agente propõe com `MEMORIA:`; cartão "Lembrar isto?"; entra no prompt; editável no editor |
| Ensinar ao agente | correção → regra (`claude -p --model haiku --tools "" --no-session-persistence --strict-mcp-config`; sem resposta, usa a própria correção) → diff → "Aprovar e gravar" em `## Regras aprendidas` |
| Modo privado | `--no-session-persistence` + nada no Histórico, nos custos nem nas pastas recentes; sem fechar por inatividade (não daria para retomar) |
| Dados sensíveis | CPF (dígitos conferidos), `senha:`/`password=`/`api_key=`, chaves Anthropic/OpenAI/GitHub/AWS/Google/Slack, JWT, chave privada; mostra mascarado |
| Lembrete de pausa | minutos de uso ativo; 5 min parado zera; "Mais tarde" adia 15 min; 30/50/90 min ou desligado |
| Ditado | botão do microfone → foco na caixa → `voice_typing` (Win+H via `SendInput`); some fora do Windows |
| Colmeia crescendo | 19 favos por nível: 2 por agente, 1 a cada 5 conversas, até 3 por favoritas; os novos aparecem com animação |

## Abordagens consideradas
- **Privado:** apagar o `.jsonl` ao fechar × não gravar. Escolhido
  `--no-session-persistence` (conferido com o `claude` real: respondeu e
  nenhum `.jsonl` novo). Apagar depois deixaria o arquivo no disco enquanto a
  conversa durasse e falharia se o app caísse.
- **Ditado:** Web Speech API do WebView2 × digitação por voz do Windows.
  A Web Speech do WebView2 depende de serviço online que o WebView2 não
  garante; o Win+H é do sistema, funciona em qualquer campo e respeita o
  idioma do Windows.
- **Regra do "ensinar":** gravar a correção literal × reescrever com um
  Claude. Reescrever dá regra no imperativo e curta; o usuário ainda edita
  antes de aprovar, e sem resposta a correção literal serve.
- **Memória:** o agente grava sozinho × sugere e o usuário aprova. Aprovação
  (opção recomendada; a pergunta ficou sem resposta).

## Testes
- `cargo test -p colmeia`: 66 passam (novos: memória sem repetir e no
  prompt, prompt sem memória, regra nasce na seção e entra nela, sugestões
  do cabeçalho, login lido da saída do `claude`, pasta nova com agente).
- `cargo clippy -p colmeia --all-targets`: sem avisos. `tsc --noEmit`: ok.
- Detector de dados sensíveis: 17 casos (positivos e negativos: telefone,
  CPF com dígito errado, `111.111.111-11`, datas, versões, valores).
- `claude` real: privado sem `.jsonl`; regra do "ensinar" em 2,5 s
  ("considere apenas vagas em Curitiba e vagas remotas").
- e2e `tests/e2e/ui-windows.mjs`: 13 checagens novas (boas-vindas, tour,
  configurações, temas, cartões, memória, ensinar, privado, sensíveis,
  pausa, microfone, colmeia ao vivo, crescendo) além das 44 antigas.
  Primeira rodada: 56/57 (espera do teste do privado errada; o app estava
  certo, mas a captura mostrou os **cartões aparecendo embaixo de uma
  conversa aberta**: corrigido no CSS e coberto no teste). Segunda: o tour
  falhou ao clicar enquanto o balão deslizava e, aberto, derrubou 8 testes
  seguintes; o teste passou a esperar o balão parar e a fechar o tour numa
  falha. Rodada final: 57/57.
- Capturas revisadas: favo central dizia "dormindo" (agora "à
  disposição"); "Fechar" do mapa esticado; "·4" sem explicação virou "4
  conversas"; amostras de trabalhando/pronto quase iguais no tema claro.

## Não testado / limitações
- Ditado: o Win+H não roda no e2e (mandaria a tecla para a área de
  trabalho de quem está usando o PC); testar na versão de teste.
- Linhas de delegação do mapa com um Claude real chamando o MCP (o estado
  vem do mesmo `origin: "agent"` dos painéis, já testado no MCP).
- "Colmeia crescendo" no ícone da barra de tarefas: só a tela inicial
  cresce.
- Linux: ditado indisponível; o e2e do Linux continua desatualizado (ver
  0.10.0).

## Depois da 0.11.0 (pedido do usuário, 2026-12-24)
- **Cartões da tela inicial removidos**, junto com o campo `sugestoes:`
  dos agentes (só existia para eles): `paintCards`, CSS, o parâmetro do
  `agent_template` e o teste. O e2e agora confere que não há cartões.
- **Tour mostra cada parte funcionando.** Na tela de verdade: digita um
  pedido na caixa, abre o menu da pílula e o de modelos acendendo os itens,
  acende os agentes e as conversas um a um, troca o tema do app (mel,
  noite, claro, escuro). No balão, prévias com dados de exemplo: a conversa
  acontecendo (pesquisa, resposta chegando, pergunta de memória), o mapa da
  colmeia mudando de estado com as linhas de delegação, e as colunas de
  custo subindo. Nada é enviado nem gravado; ao sair de cada parada tudo
  volta (caixa, menus, tema, destaques). Clique dentro do tour não chega ao
  documento (fecharia os menus abertos pela demonstração). Com "reduzir
  movimento", cada demonstração aparece já no estado final.
- Publicado na 0.11.1. Testes: `cargo test` 65, clippy sem avisos, tsc ok; e2e 57/57, com o
  teste do tour conferindo cada demonstração e a tela restaurada no fim.
