# 2026-12-26 — Pasta dos agentes, excluir agente e Claude desktop (0.12.1)

## Pedido
- "Na hora de editar agentes, tem que reconhecer os agentes adicionados
  recentemente." Um usuário novo baixou o Colmeia e não conseguiu colocar
  agentes. Quer escolher a pasta e já usar.
- "Adicione a opção de deletar agentes."

## Causa raiz
- O Colmeia só aceitava o layout exato de plugin: `.claude-plugin/plugin.json`,
  agentes em `agents/` e um arquivo de permissões. Agentes em outra subpasta
  ou `.md` soltos não apareciam, sem explicação.
- Um único agente com nome inválido (ex.: `Meu Agente.md`) fazia `load()`
  recusar a pasta inteira.
- Testado no Claude Code: o campo `agents` do `plugin.json` aceita arquivos,
  não pastas, e substitui o `agents/` padrão. Por isso a solução copia os
  agentes para `agents/` em vez de apontar para eles.

## O que mudou
- `meus_agentes.rs`: `load()` tolerante (agente ruim fica de fora com aviso);
  `candidates()`, `scan()` e `prepare()` (cria plugin.json, copia agentes e
  skills da mesma subpasta, cria `permissoes.json` só de leitura; nunca
  sobrescreve).
- Interface: link "Escolher pasta dos agentes", diálogo "Preparar a pasta dos
  agentes", link "+ N agentes novos" na barra e aviso no editor.
- `editor_agentes.rs`: `delete_agent()` move `agents/<n>.md`,
  `permissoes/<n>.json` e `memoria/<n>.md` para
  `backups/agentes/<data>_excluido_<n>/`; `restore_agent()` devolve, só de
  dentro da pasta de backups e sem sobrescrever. O comando avisa as rotinas
  que usam o agente.
- Editor: botão "Excluir agente", confirmação e "Desfazer a exclusão".

## Testes
- `cargo test`: `meus_agentes` 11/11 (inclui pasta crua preparada e nome
  ruim), `editor_agentes` 4/4 (inclui excluir/restaurar, lixeira inválida e
  nome ocupado).
- E2E Windows: 63/63. Checagens novas: agente fora de `agents/` aparece como
  "+ 1 agente novo" e entra com "Preparar e usar"; excluir `radar-teste` tira
  da barra e do editor, o arquivo vai para a lixeira, e "Desfazer" devolve.
- Prints conferidos: `06c-preparar-pasta.png`, `24b-editor-excluido.png`.

## Segunda rodada (mesmo dia)
Pedidos: "quando adicionado o agente, o Colmeia precisa reconhecer de cara" e
"meu irmão baixou o Claude normal, o Colmeia só reconhece Claude Code".

- **Causa 1:** a barra só relia a pasta ao voltar o foco para a janela, e o
  agente fora de `agents/` esperava um clique. Agora `meus_agentes::watch`
  confere a assinatura da pasta (nomes, tamanhos e datas dos arquivos que
  definem agentes) a cada 2 s; mudou, roda `auto_prepare` (copia agentes
  novos para `agents/`) e emite `agents-changed`. Escolher a pasta também
  prepara direto, sem a caixa de confirmação.
- **Causa 2:** o Colmeia só procurava o `claude` do Claude Code (PATH,
  `~/.local/bin`, npm). O app Claude desktop guarda o Claude Code que ele
  baixa em `%APPDATA%\Claude\claude-code\<versão>\claude.exe` (na versão
  MSIX, em `Packages\Claude_*\LocalCache\Roaming\...`), segundo relatos em
  issues do GitHub; não há documentação oficial do caminho. Agora é a última
  opção da busca, pegando a versão mais nova. Se nada existir, o botão
  **Instalar o Claude Code** roda o instalador oficial
  (`irm https://claude.ai/install.ps1 | iex`).
- **Não testado de verdade:** o instalador (rodaria na máquina do usuário,
  que já tem o Claude Code) e o caminho do app desktop (aqui ele não baixou o
  Claude Code). A busca da versão mais nova tem teste unitário.

Testes: `cargo test` 79/79 (inclui `assinatura_muda_com_agente_novo_e_auto_prepara`
e `claude_do_app_desktop_pega_a_versao_mais_nova`); E2E Windows 63/63, com
"agente novo aparece sozinho" em 2,0 s e o agente de subpasta copiado sem
clique.

## Terceira rodada: versão na barra e CI
- Pedido: "uma configuração nova em cima de Custos, com a versão atual e,
  quando tiver atualização, algo para clicar e atualizar".
- Item `#version-btn` acima de Custos: "Colmeia v<versão>" e o selo
  **Atualizar** quando `update_check` acha versão nova. `update_check` agora
  procura mesmo com o aviso adiado e devolve a versão, para o selo continuar
  visível.
- O CI da primeira tag v0.12.1 falhou no teste "custo: cada resposta…": ele
  lia as respostas sem esperar, e no CI só 2 de 3 tinham chegado. Agora usa
  `until`. A release não chegou a ser criada; a tag foi refeita no commit novo.
- E2E Windows 64/64, com "versão do Colmeia acima de Custos" →
  "Colmeia v0.12.1; Você está na versão mais nova". O selo com versão nova
  não foi visto de verdade: só aparece quando sair uma versão depois desta.
