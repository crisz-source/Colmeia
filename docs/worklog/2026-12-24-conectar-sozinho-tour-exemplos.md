# 2026-12-24 — Conectar sozinho, tour para quem não tem agentes e README novo

- **Status:** feito e testado, sem commit (vai na 0.11.2).
- **Pedido:** quem baixa o Colmeia não tem agentes nem o MCP registrado. O app
  deve se conectar sozinho ao Claude Code, o tour deve funcionar sem agentes
  (mostrando agentes de exemplo) e o README deve apresentar o Colmeia com prints.

## Conectar sozinho ao Claude Code

- Ao abrir, depois de `refreshMcp()`, `autoConnect()` chama `mcp_connect` só
  quando **não existe** nenhuma entrada `colmeia` no `.claude.json`, a
  preferência `autoConnect` está ligada e a variável `COLMEIA_NO_AUTOCONNECT`
  não está definida. Avisa: "Conectei o Colmeia ao seu Claude Code…".
- **Nunca troca uma entrada que aponta para outro executável.** Motivo: uma
  instância de teste ou uma cópia em outra pasta não pode tomar o registro da
  instalação de verdade. Nesse caso continua o botão manual.
- **Desconectar à mão desliga a preferência**, para o app não reconectar na
  próxima abertura contra a vontade do usuário. Conectar à mão liga de novo.
- Configurações ganhou a caixa "Conectar sozinho ao abrir…".
- Os testes (`ui-windows.mjs`, `e2e-webdriver.sh`) definem
  `COLMEIA_NO_AUTOCONNECT=1`, porque testam o botão manual.

## Boas-vindas

O passo 1 agora só fica ✓ com o Claude Code instalado, logado **e** ligado a
este Colmeia (`points_here`). Se faltar a ligação, aparece "Conectar ao
Colmeia". Depois da conexão automática, `recheckWelcome()` atualiza o passo.

## Tour sem agentes

- Se a lista não tem nenhum agente, o tour usa 4 agentes de exemplo
  (pesquisador, revisor, professor, organizador), com a etiqueta "exemplo", no
  menu da pílula e na lista. Nada é gravado; ao sair da parada, somem.
- Parada nova "Ligado ao Claude Code" (no ponto da pílula): um terminal de
  exemplo mostra um Claude pedindo e o Colmeia abrindo dois agentes. O texto
  muda se o app ainda não está conectado.
- Sem agentes, o tour termina em "Agora, a sua colmeia" e abre as boas-vindas
  no passo da pasta, para criar o primeiro agente.
- O mapa de exemplo usa nomes genéricos em vez dos agentes do autor.

## README

- O README virou vitrine: o que é, problema e solução, recursos com 7 prints,
  como funciona, instalar, perguntas comuns.
- O conteúdo detalhado antigo foi para `docs/GUIA.md`, com os links corrigidos
  e a conexão automática documentada.
- Os prints são gerados por `scripts/readme-prints.mjs`: instância isolada,
  pasta de agentes fictícia, histórico, conversa e custos de exemplo. O
  caminho da pasta no editor é mascarado; nenhum dado pessoal aparece.

## Testes

- `tsc` sem erros; `cargo test --workspace` 65 + 17 + 5 + 2; clippy só com o
  aviso antigo do `colmeia-core`.
- e2e Windows: 58/58. e2e Linux (WSL Ubuntu 26.04, código sincronizado):
  27/27. A primeira rodada no WSL deu 18 falhas com código 127: o sync a
  partir do checkout do Windows trouxe CRLF no shebang do `fake-claude.py`
  (`python3\r`). O runner local agora converte para LF; o CI não tem isso,
  porque faz checkout no Linux.
- Conexão automática à mão: instância isolada com `CLAUDE_CONFIG_DIR` vazio e
  o `claude` real. Em 25 s apareceu `mcpServers.colmeia` apontando para o
  executável de teste; o `~/.claude.json` de verdade não mudou (continua no
  Colmeia instalado).
- Teste novo "tour sem agentes": confere os 4 exemplos no menu e na lista, a
  parada final, as boas-vindas abertas no fim e que nada sobrou na tela.
- Teste das boas-vindas: clica "Conectar ao Colmeia" com o `claude` real num
  `CLAUDE_CONFIG_DIR` temporário e confere o `.claude.json`.

## README: estrutura ideal de uma colmeia

- Pedido do usuário depois de testar a versão: mostrar no README uma estrutura
  ideal de agentes e skills, copiada da colmeia real dele, como demonstração.
- Seção nova com a árvore (plugin.json, `agents/`, `skills/` com
  `references/`, `assets/` e `scripts/`, skill compartilhada, `memoria/`,
  `permissoes.json`, `CLAUDE.md`), exemplos dos arquivos num bloco recolhível
  e boas práticas. Agentes e conteúdo são fictícios; nada da colmeia real
  (perfil, memória, regras) foi copiado, só a organização.
- **Validação:** a pasta do exemplo foi montada a partir dos blocos do README
  e passada por `meus_agentes::load` (4 agentes, skills certas, nenhum aviso)
  e por `editor_agentes::write_with` (agente, skill, permissões e CLAUDE.md
  aceitos; o `plugin.json` é recusado pelo editor de propósito, porque não é
  editável pelo app). O teste foi temporário e removido.
- `docs/GUIA.md`: corrigidos caminhos que vinham quebrados do README antigo
  (`permissoes\<agente>.json` sem a barra e um caractere de controle
  `\f` no lugar de `/f` em `permissoes/fonte.json`).
