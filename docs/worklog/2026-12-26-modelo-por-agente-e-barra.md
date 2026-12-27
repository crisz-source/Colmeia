# 2026-12-26 — Modelo por agente, barra ajustável e atualização na hora (0.12.4)

## Pedidos
- "Em Padrão, quero que seja diferente por agente": e-mail no Haiku, editor
  de vídeo no Opus, até trocar de novo.
- Histórico só com o nome da conversa; barra lateral com largura ajustável
  arrastando a borda, como no Claude.
- "Assim que aparecer, já atualiza direto."

## O que mudou
- `modelKey(agente)` guarda o modelo em `model.agent.<nome>` (o Claude sem
  agente segue em `model`). `selectAgent` carrega o do agente; `choose` grava
  no agente da conversa ativa ou no escolhido na pílula.
- `.hist-agent` e `.hist-when` escondidos; o nome ocupa o item. O agente, a
  pasta e a data continuam no `title`.
- `#side-resize`, logo depois da barra (fora dela, para não rolar junto):
  arrastar de 200 a 520 px, guardado em `sidebar.width`; duplo clique volta.
- `UPDATE_COUNTDOWN_S = 0`: atualiza na hora; ainda espera conversa ou agente
  trabalhando.
- CI: a release da tag nasce como rascunho, e o job `manifest` publica depois
  de subir o `latest.json` (`gh release edit --draft=false --latest`). Antes,
  durante o build, `releases/latest/download/latest.json` dava Not Found.

## Testes
- E2E Windows 70/70. Checagens novas:
  - modelo por agente: Padrão → Padrão → Haiku → Opus → Padrão;
  - largura: 250 → 370 px (guardado) → duplo clique 250 px; histórico só
    com o nome.
- Não testado aqui: a publicação em rascunho (só roda no CI) e a atualização
  na hora num Colmeia instalado.

## Anexar qualquer arquivo (entrou depois, antes de publicar)

- Pedido: "permita que o colmeia envie qualquer tipo de documento, arquivos,
  .zip e etc". O build da v0.12.4 foi cancelado antes de publicar para
  incluir isto (nenhuma release saiu; a tag foi recriada no commit novo).
- Causa: o chat só aceitava imagem (`accept="image/*"`, `imagesOf` filtrava o
  resto e o soltar avisava "Só imagens podem ser anexadas").
- `src-tauri/src/anexos.rs`: `save(name, base64)` grava em
  `<dados>/anexos/a-<ms>-<pid>-<n>/<nome>`; `safe_name` tira pastas
  (`..\..\x.zip` → `x.zip`), caracteres proibidos e nomes reservados do
  Windows; limite de 50 MB; limpa pastas `a-*` com mais de 30 dias.
  `--add-dir` da pasta em todo Claude (chat, painéis, rotinas).
- Interface: `Attachments` guarda imagens e arquivos; arquivo vira cartão.
  `withFiles` põe os caminhos no fim do texto com a instrução de abrir cada
  um (zip: extrair numa pasta temporária); `splitFiles` tira isso do balão e
  mostra os cartões, inclusive ao reabrir pelo Histórico.
- PNG/JPEG/GIF/WebP quebrado continua avisando; TIFF/HEIC e outros formatos
  que o navegador não abre vão como arquivo.
- Testes: `anexos::tests` (nome seguro; pasta por anexo; limite) e E2E
  "anexo: .txt e .zip viram cartões..." (solta `notas.txt` e `../../fora.zip`,
  confere os cartões, o caminho na mensagem, o arquivo no disco com o mesmo
  conteúdo e o nome limpo).

## 0.12.5 (2026-12-27)

- Pedido: "não quero que atualize de forma automática; só a letra amarela
  com 'Nova versão disponível', e no clique a opção de atualizar agora ou
  depois". Tirados `startCountdown` e a abertura do aviso pela procura; a
  procura de 5 em 5 min só chama `paintVersion`. O aviso abre em
  `versionClick`. Teste E2E: recarrega com versão falsa 9.9.9, confere o
  selo, que o aviso não abriu sozinho em 2,5 s, que o clique abre com os
  dois botões e nada dispara em 2 s, e que depois de adiar o selo continua.
- Histórico: pedido "aqui é para aparecer o nome do agente, e não o
  conteúdo da conversa". `.hist-agent` visível, `.hist-title` só em
  conversa renomeada (`.hist.renamed`). Primeira tentativa escondia a
  renomeada: a regra `display: none !important` do título vencia; corrigido
  com `!important` na regra da renomeada (E2E pegou).
- Uso do plano com a cara do Colmeia: barra laranja (degradê de mel), trilho
  cor de mel e a abelha do tour (`BEE`, exportada de tour.ts) na ponta do
  uso, 34 px. Conferido no print 43-uso-do-plano.
- Notas da release: tag anotada com a seção do CHANGELOG (o workflow usa
  `--notes-from-tag`; tag leve trazia a mensagem do último commit).
- Testes: Rust 82/82, E2E Windows 71/71.

## 0.12.6 (2026-12-27)

- Histórico em pastas (Favoritas, Hoje, Ontem, Últimos 7 dias, Mais antigas),
  com contagem; Favoritas e Hoje abertas por padrão; estado em
  `prefs history.folder.<nome>`; favoritar abre Favoritas; a busca abre todas.
- Trava de recursos nas rotinas (sugestão de um comentário no LinkedIn):
  campo "Recursos que usa"; nomes normalizados (minúsculas, `\`→`/`, sem `/`
  final); travas em `rotinas/travas/<hash>.lock`, pegas em ordem alfabética
  (sem impasse); espera até 15 min e marca a rodada como "adiada: X estava
  usando Y". Trava de processo morto (OpenProcess/kill 0) não bloqueia, o
  que vale também para a trava da própria rotina (antes esperava 2h10).
- Bug relatado: conversas antigas do Histórico abriam todas no modelo do
  agente da pílula (Haiku). Causa: `openHistory` passava `state.choices`.
  Correção: `modelFor(agent)` no ChatManager; vale também para conversa já
  em memória (troca via `setChoices` se o processo estiver vivo). O E2E
  pegou o segundo caso (abria "Padrão").
- Marcador "Agora" das barras de uso virou uma colmeia (SVG) com um traço
  fino até o ponto exato; rótulo movido para baixo (top 44 px).
- Testes: Rust 84/84; E2E Windows 73/73 (rodada com a colmeia). Rodadas
  seguintes, com o PC em uso, tiveram falhas intermitentes em testes que
  dependem do foco da janela ou de cliques de ponteiro na barra.
- QA-agent (rodada 1): APROVADO COM RESSALVAS, 0 falhas. Ressalva corrigida:
  `#rt-resources` tinha `maxlength=600` contra 20×80 aceitos no backend
  (cortava sem aviso); agora 1700. Ressalvas aceitas: corrida de
  milissegundos ao trocar trava vencida e PID reaproveitado (já existiam).
- CI da primeira tag v0.12.6 falhou no E2E "rotinas: criar, rodar agora…":
  a pílula ainda dizia "Claude" logo depois de fechar o diálogo (servidor
  mais lento). O teste agora espera a pílula virar o agente. Nenhuma
  release saiu (rascunho não chegou a ser criado); tag recriada.
- Colmeia ao vivo (pedido "quero que tenha uma visibilidade melhor" ao ver o
  QA chamado): o SVG ganhou camadas (formas → linhas → nomes). A linha de
  delegação vai de centro a centro por cima dos favos, com contorno escuro,
  pontos nas pontas e abelha em `animateMotion` (sem animação com
  "reduzir movimento"). Conferido numa prévia renderizada no Edge headless.
