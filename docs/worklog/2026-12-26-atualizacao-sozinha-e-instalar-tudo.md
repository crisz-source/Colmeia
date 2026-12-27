# 2026-12-26 — Atualização sozinha, novidades e Instalar tudo (0.12.2)

## Pedidos
- Barra lateral responsiva no notebook.
- "O Colmeia só reconhece Claude Code": deixar isso claro, e um botão que
  instala Claude Code e Git; o usuário só faz o login.
- Versão nova chegar logo depois do build e a atualização começar sozinha;
  a última levou uns 2 minutos.
- Depois de atualizar, uma janela com o que mudou e o tour da abelha.
- "Escolher pasta dos agentes" abaixo de Colmeia ao vivo; a versão fica acima
  de Custos.

## Causas e decisões
- **Barra:** três áreas com rolagem própria (`.mine`, Histórico) e alturas
  fixas; em tela baixa o Histórico ficava com 120 px. Com `max-height:
  1050px` a barra vira uma rolagem só e o rodapé fica `sticky`.
- **Atualização demorando:** o aviso só era procurado de 30 em 30 minutos e
  dependia de clique. Agora a procura é a cada 2 min e a instalação começa
  após 10 s de aviso. O instalador tem 2 MB; o tempo da instalação em si
  ainda não foi medido. A versão nova grava `atualizacao-em-curso.json` antes
  de instalar e mostra, nas novidades, quantos segundos levou. Assim a próxima
  atualização diz o tempo real.
- **Atualizar sozinho só no build de release** (`cfg!(debug_assertions)`):
  a versão de teste trocaria o Colmeia instalado da máquina.
- **Git:** o Claude Code no Windows precisa do Git Bash. `find_git` procura no
  PATH e em `Program Files\Git` / `LocalAppData\Programs\Git`;
  `ensure_git_on_path` põe a pasta no PATH do processo (ao abrir, nas rotinas
  e depois de instalar), para o Claude Code aberto daqui achar o Git.
  Instalação pelo winget (`Git.Git`), primeiro só para o usuário e depois para
  todos (o Windows pede confirmação).

## Testes
- `cargo test` 79/79.
- E2E Windows 66/66. Checagens novas:
  - barra em 1280×760: rolagem única e rodapé visível;
  - versão acima de Custos e Escolher pasta abaixo de Colmeia ao vivo;
  - janela "Novidades do Colmeia 0.12.2" com 6 itens; "Mostrar na tela"
    abre o tour em "Sempre atualizado".
- Prints conferidos: `06d-notebook.png`, `40-novidades.png`,
  `41-novidades-tour.png`.

## Não testado de verdade
- O "Instalar tudo" (winget e instalador do Claude Code): este PC já tem os
  dois.
- A atualização sozinha e o tempo medido: só aparecem na próxima versão
  depois desta, num Colmeia instalado.
