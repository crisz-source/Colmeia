# Changelog

O que muda em cada versão do Colmeia. Formato baseado em
[Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/); versões seguem
[SemVer](https://semver.org/lang/pt-BR/). O detalhe de cada mudança (decisões,
causa raiz e testes) fica em `docs/worklog/`.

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
