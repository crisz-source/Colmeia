# 2026-12-27 — Modo de janela, Histórico "Recentes" e sem limites (0.12.7)

## Pedidos do Cristhian
- Opção em Configurações para o modo de janela (janela, maximizada, tela
  cheia, sem borda), salva e reaplicada ao abrir, inclusive após atualizar.
- Tirar as pastas por data do Histórico e deixar lista corrida "Recentes"
  como no Claude Code, com as favoritas no topo.
- Mostrar todo o histórico, sem os limites de quantidade ("não leve em
  consideração só eu e meu limite; outras pessoas querem ver tudo").

## O que foi feito
- `src-tauri/src/janela.rs` (novo): lê/grava o modo num arquivo próprio
  (`%APPDATA%\Colmeia\janela.json`, separado do `config.json` dos agentes,
  que é reescrito ao trocar a pasta). `is_valid` valida na leitura e na
  gravação (modo inválido é recusado). `apply` define o estado inteiro em
  cada modo, sem herdar do anterior; "cheia" zera decoração e maximizado
  antes de `set_fullscreen`; "sem-borda" maximiza (consistência + área de
  arrastar). Aplicado no `setup()` a partir do modo salvo.
- `index.html` + `app.ts`: seletor em Configurações → Aparência.
- `app.ts paintHistory`: favoritas no topo (sem cabeçalho) + seção
  "Recentes" recolhível; saíram as pastas por data e a `historyGroup`.
- `historico.rs`: removidos os cortes `MAX_ENTRIES` (lista) e `MAX_MESSAGES`
  (mensagens ao reabrir). Mantidos o teto de imagens e o corte de saída de
  ferramenta. Testes de corte trocados por testes que confirmam que nada é
  descartado.
- Textos: CHANGELOG, `novidades.ts` (0.12.7; e a parada de "pastas" saiu da
  0.12.6), `docs/GUIA.md`, `README.md`.

## QA (skill chamar-qa)
- Rodada 1: REPROVADO (Sem borda não voltava igual; modo inválido gravado;
  guia desatualizado; teste não exercitava o código). Corrigido.
- Rodada 2: REPROVADO (Sem borda → Tela cheia deixava faixa de ~60 px;
  textos). Corrigido: ramo "cheia" zera decoração/maximizado antes do
  fullscreen; textos do guia, novidades e README.
- Rodada 3: APROVADO COM RESSALVAS. Bloqueio resolvido (cheia preenche
  1920x1200). Ressalva (corrigida depois): a parada da 0.12.6 no tour citava
  as pastas — removida.

## Testes
- Rust 85/85; tsc exit 0; E2E Windows 74/74 (inclui modo de janela com
  recusa de modo inválido e a medição de que Sem borda → Tela cheia preenche
  a tela).
