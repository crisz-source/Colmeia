# 2026-12-26 — Uso do plano e selo de versão nova (0.12.3)

## Pedidos
- "Em Custos, uma aba nova mostrando o consumo igual ao do Claude" (Seu uso:
  sessão atual e esta semana).
- Quando houver versão nova, "Colmeia v…" amarelo com o selo "Nova versão
  disponível", sem clicar; procura de 5 em 5 minutos.

## De onde vêm os números do uso
- Rodando `claude -p … --output-format stream-json --verbose`, o Claude Code
  2.1.345 emite `rate_limit_event` com
  `rate_limit_info.unifiedWindows.five_hour` e `.seven_day`
  (`utilization` 0–1, `resetsAt`). Na hora do teste: 0,18 e 0,44, os mesmos
  19% e 44% de claude.ai › Configurações › Uso.
- Não usa credenciais nem endpoint interno: o Colmeia só lê a saída que já
  recebe. `uso_plano::record` guarda o último evento de qualquer conversa do
  chat ou rotina; "Atualizar agora" (e abrir a aba com dados de mais de
  30 min) faz `claude -p "Responda só: ok" --model haiku`.
- O plano (Pro/Max) vem de `claude auth status --json` (`subscriptionType`).
- Não reproduzido: o selo "2x" e o "Uso de fim de ano" do claude.ai, que não
  aparecem no evento.

## Selo de versão
- `update_check` agora roda de 5 em 5 min; com versão nova, o item fica com a
  cor do acento e o selo. Com o selo, o nome encurta para "v0.12.3": numa
  barra de 250 px com a rolagem da tela de notebook, "Colmeia v0.12.3" e o
  selo inteiro não cabiam juntos (print mostrou "Co…" e depois "Nova vers…").
- Para testar sem release de verdade: `COLMEIA_FAKE_UPDATE_FILE` (só no build
  de teste) faz `update_check` responder a versão escrita no arquivo.

## Testes
- `cargo test` 80/80 (`uso_plano::le_as_duas_janelas_do_evento`).
- E2E Windows 68/68:
  - selo "Nova versão disponível" visível, na cor do acento e sem corte;
  - Uso do plano: "Dentro do previsto…", 19% e 44%, "Agora: 1 h 37 min de
    5 h" e "Agora: dia 4 de 7";
  - novidades de quem pula de 0.12.1 para 0.12.3: 8 itens, tour sem parada
    repetida.
- Prints: `42-versao-nova.png`, `43-uso-do-plano.png`.
