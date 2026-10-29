# Atualização automática pelas releases (0.7.0)

- **Data:** 2026-10-28
- **Status:** concluído
- **Arquivos tocados:** `src-tauri/src/atualizacao.rs` (novo), `src-tauri/src/lib.rs`, `src-tauri/Cargo.toml`,
  `src-tauri/tauri.conf.json`, `src-tauri/tauri.windows.conf.json`, `.github/workflows/build.yml`, `index.html`,
  `src/app.ts`, `src/styles.css`, `Cargo.toml`/`package.json` (0.7.0), `docs/{MANUAL,REGRAS,ARQUITETURA,WINDOWS}.md`,
  `excalidraw/{24-atualizacao,25-colmeia-e-agentes}.excalidraw` + geradores.
  Fora do repositório: chave de assinatura em `%USERPROFILE%\.tauri\colmeia-updater.{key,key.pub,senha}`;
  secrets `TAURI_SIGNING_PRIVATE_KEY` e `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (gravados pelo usuário).

## Objetivo

Publicar a release e, daí em diante, o Colmeia se atualizar sozinho: ao sair versão nova, um aviso no app com o
número da versão e dois botões, "Atualizar agora" e "Atualizar depois"; "depois" faz o aviso voltar 3 horas após
o clique.

## Plano executado

1. Repositório privado: sem login, o app não baixa asset de release. Pergunta ao usuário; escolhido **login do `gh`
   da máquina** (o token vem de `gh auth token` a cada consulta, nunca é gravado).
2. `tauri-plugin-updater` 2.14.1 (lido o código: com `Accept` próprio, o plugin não troca o cabeçalho na consulta
   nem no download; no Windows roda o NSIS com `/P /UPDATE /R` e sai com `exit(0)`; `on_before_exit` roda antes).
3. Chave minisign gerada com senha aleatória (`tauri signer generate --ci`). Pública em `plugins.updater.pubkey`;
   `requireSignedVersion: true` (a assinatura do CLI traz `version:`; conferido no `.sig` local).
4. `atualizacao.rs`: `gh api repos/.../releases/latest` → URL da API do asset `latest.json` → updater com
   `Authorization: Bearer` + `Accept: application/octet-stream`. Adiamento em `<dados>/atualizacao.json`.
5. Comandos `update_check` (respeita o adiamento), `update_later` (+3 h), `update_now` (pede confirmação com agentes
   ocupados; salva a sessão em `on_before_exit`). `COLMEIA_UPDATE_NO_INSTALL` só para teste: baixa e confere sem instalar.
6. Interface: cartão no alto da barra esquerda; consulta 5 s após abrir e a cada 30 min; adiado, agenda para o fim
   do adiamento. Erro da consulta aparece em **Sobre**.
7. CI (job `release`): build com os secrets; sobe `.exe`, `.msi`, `.sig`; monta `latest.json` com a URL da API do
   instalador e sobe por último.
8. **Desvio:** gravar os secrets foi bloqueado pela permissão; o usuário rodou os dois `gh secret set`.

## Problemas encontrados

Um na publicação (notas da release, abaixo dos testes). Achado à parte nos agentes: seção "Agentes do usuário".

## Testes feitos

| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Unitários (adiamento, achar `latest.json`) | `cargo test` em `src-tauri` | ✅ 22 passaram (2 novos) |
| 2 | Lint | `cargo clippy --all-targets` | ✅ sem aviso |
| 3 | Assinatura local | `npx tauri build` com a chave | ✅ `.sig` gerado; `trusted comment: ... version:0.7.0` |
| 4 | Interface no Windows | `node tests/e2e/ui-windows.mjs` | ✅ 13 de 13 |
| 5 | CI da tag | run 40744733288 | ✅ windows + release; release com `.exe`, `.msi`, `.exe.sig`, `latest.json` |
| 6 | Atualização contra a release real (app 0.6.9 isolado, `COLMEIA_UPDATE_NO_INSTALL`) | `node scratchpad/update_e2e.mjs ...` | ✅ 5 de 5 (saída abaixo) |

**Saída do teste 6:**
```
✅ aviso: {"hidden":false,"now":"Atualizar agora","sub":"Você está na 0.6.9. O Colmeia fecha e abre de novo; a sessão pode ser restaurada.","title":"Nova versão: 0.7.0"}
✅ "depois": aviso escondido, adiado por 10799 s (3 h = 10800)
✅ consulta durante o adiamento: {"state":"snoozed","until":1793223815}
✅ adiamento vencido: aviso volta (Nova versão: 0.7.0)
✅ "agora" (sem instalar): baixou 2404439 bytes e a assinatura conferiu — {"downloaded":2404439,"version":"0.7.0"}
tudo passou
```
Isso cobre o caminho do repositório privado: token do `gh`, API → `latest.json`, redirecionamento do GitHub para o
arquivo, download do instalador e conferência da assinatura com a chave pública.

**Não coberto:** o passo final (rodar o NSIS com `/P /UPDATE /R`, fechar e reabrir) não foi executado, porque
fecharia o Colmeia em uso. Acontece de verdade na primeira atualização 0.7.0 → 0.7.1. Recusa de instalador
adulterado não foi testada aqui (é o `verify` do plugin).

### Notas da release vieram do commit
- **Sintoma:** a release v0.7.0 e o `notes` do `latest.json` traziam a mensagem do commit, não a da tag anotada.
- **Causa raiz:** `actions/checkout` traz só o commit; sem o objeto da tag, o `gh release create --notes-from-tag`
  cai na mensagem do commit (a 0.6.0 não mostrou porque a mensagem da tag e a do commit eram parecidas).
- **Solução:** `git fetch --force origin refs/tags/$TAG:refs/tags/$TAG` antes de criar a release; notas da v0.7.0
  corrigidas com `gh release edit --notes-file` (texto da tag). O `latest.json` da 0.7.0 ficou com as notas do
  commit; o app não exibe esse campo.
- **Prevenção:** verificar as notas na próxima tag (0.7.1).

## Abordagens consideradas

| Abordagem | Decisão | Motivo |
|---|---|---|
| Token do `gh` da máquina, repositório privado | ✅ adotada | escolha do usuário; nenhum segredo no app |
| Tornar o repositório público | ❌ | escolha do usuário |
| Repositório público só de releases | ❌ | escolha do usuário |
| Token fixo dentro do app | ❌ | segredo distribuído no executável |
| Usar o token `ghp_` colado pelo usuário | ❌ | desnecessário (o `gh` já estava logado com escopo `repo`); não foi gravado |
| Atualizador próprio (baixar e rodar o `.exe`) | ❌ | o plugin já confere assinatura e versão |
| Adiamento só em memória | ❌ | o pedido é "3 horas a partir do clique", mesmo reabrindo o app |
| Instalar de verdade no teste | ❌ | o instalador fecharia o Colmeia em uso; teste baixa e confere sem instalar |

## Estado final

- Versão 0.7.0 com atualização automática. Instalar a 0.7.0 à mão **uma vez**; as próximas chegam pelo aviso.
- Publicar: trocar a versão em `Cargo.toml`, `package.json`, `src-tauri/tauri.conf.json` (+ `npm install
  --package-lock-only`), commit, `git tag -a vX.Y.Z -m "..."`, `git push origin main vX.Y.Z`.
- Guardar backup de `%USERPROFILE%\.tauri\colmeia-updater.key` e `.senha`: sem eles nenhuma instalação aceita versão nova.

## Agentes do usuário (pacote novo, mesmo dia)

- `C:\meus-agentes\agents` e `skills` substituídos pelo pacote `Downloads\meu-projeto-agents_novo` (iguais byte a
  byte, conferido com `cmp`); `permissoes.json` igual ao `settings.json` novo; `CLAUDE.md` copiado como referência
  (plugin não carrega `CLAUDE.md`). Cópia anterior no scratchpad da sessão.
- Teste com o Claude real: `disallowedTools: Skill, Agent` funciona (o agente lista só Bash, Read, Write, Glob,
  Grep), mas o agente ainda poderia **ler** o `SKILL.md` de outro agente com `Read`.
- ~~Aberto~~ resolvido (abaixo, "Skill do agente não carregava"). Registro original: o agente respondeu `SEM-SKILL` (conteúdo da skill não está no contexto) em 4 variantes, com e sem
  `disallowedTools`. Logo a causa não é o bloqueio novo. O teste de 0.6.0 ("sigo a skill k8s-cluster-audit")
  mostrava só o nome, não o conteúdo. Investigação interrompida a pedido do usuário; próximo passo: repetir o
  plugin mínimo que passou antes (`skills: sk-teste`, `model: haiku`) e cortar as diferenças (modelo,
  `allowed-tools`, tamanho da skill).

## Pendências

- [ ] Primeira instalação real pelo aviso só acontece na 0.7.1 (o teste baixa e confere, não instala).
- [x] Skill do agente não pré-carregada: corrigido (seção abaixo).
- [x] Restos de testes em `/tmp`: 194 pastas apagadas (todas vazias ou de fixtures); testes Rust e e2e agora apagam as suas.

## Skill do agente não carregava (continuação, mesmo dia)

- **Sintoma:** o `k8s-auditor` aberto pelo Colmeia não tinha o conteúdo da `k8s-cluster-audit` (`SEM-SKILL`; "só
  tenho o nome dela, citado no system prompt"). Com o pacote novo (`disallowedTools: Skill`), ele também não podia
  carregá-la sozinho: ficava sem roteiro nenhum.
- **Causa raiz:** no Claude Code 2.1.312 o campo `skills:` do agente só pré-carrega a skill quando o agente roda como
  **subagente** (chamado pela ferramenta Agent). O Colmeia abre o painel com `--agent`, em que o agente é a conversa
  principal, e aí o campo não tem efeito.
- **Como cheguei nela** (plugin mínimo `plug2`: skill com "A palavra secreta é ABACAXI-42", agente com
  `disallowedTools: Skill, Agent, Read, Bash, Glob, Grep`, `model: haiku`):

  | Teste | Resultado |
  |---|---|
  | `--agent teste:agente-teste -p "Qual é a palavra secreta?"` (3 vezes, com e sem `Skill` liberado) | `NAO-SEI` |
  | Claude principal com `--disallowedTools "Skill,Read,Bash,Glob,Grep,Write,Edit"` chamando o subagente (2 vezes) | `ABACAXI-42` |
  | `k8s-auditor` real, 4 variantes de `disallowedTools` (nenhum, só Agent, só Skill, ambos) com `--agent` | `SEM-SKILL` nas 4 |

  O teste de 0.6.0 que parecia provar o pré-carregamento era fraco: a resposta "a skill carregou sem mostrar a
  palavra, então não a confirmei por ela" mostra que o agente tinha a ferramenta `Skill`/`Read` e buscou sozinho.
  Primeira tentativa de controle falhou por erro meu (`tools: Write` com `Write` bloqueado no principal: "would be
  spawned with zero tools"); refeito sem `tools:`.
- **Solução** (camada do Colmeia, que é quem escolhe `--agent`): `meus_agentes.rs` lê `skills:` do agente (linha,
  colchetes ou lista), junta o SKILL.md de cada uma sem o frontmatter, troca `${CLAUDE_SKILL_DIR}` pela pasta da
  skill, e grava `run/agent-prompt-<agente>-<mcp|user>.md`; `App::spawn` passa `--append-system-prompt-file`. O aviso
  de sub-agente (MCP) entra no mesmo arquivo. Só as skills do próprio agente entram: o isolamento do pacote continua.
- **Prevenção:** testes `skills_do_frontmatter_em_linha_colchetes_ou_lista` e
  `prompt_traz_o_conteudo_da_skill_do_agente_e_so_dela`; comentário no cabeçalho de `meus_agentes.rs`.

| # | O que testa | Resultado |
|---|---|---|
| 1 | `cargo test` (src-tauri) | ✅ 24 passaram (2 novos); nenhuma pasta sobra em `/tmp` |
| 2 | `cargo clippy --all-targets` | ✅ sem aviso |
| 3 | App real + `colmeia mcp` + Claude real, `k8s-auditor` de `C:\meus-agentes` | ✅ ver abaixo |
| 4 | Interface no Windows | ✅ 13 de 13; pasta `colmeia-ui-*` apagada ao fim |

```
linha de comando do claude: ...\claude.exe --settings ...\run-agtest\agents-settings.json --plugin-dir C:\meus-agentes
  --agent meus-agentes:k8s-auditor --no-chrome --append-system-prompt-file ...\run-agtest\agent-prompt-k8s-auditor-mcp.md ...
  wait: {"agents": [{"id": 1, "name": "k8s-auditor", "status": {"state": "done"}}], ...}
read_agent_result: "...O primeiro título do conteúdo da skill em si vem logo depois:
  # Skill: Auditoria e Otimização de Cluster Kubernetes
  **Não tenho a ferramenta Skill.** Só tenho Bash, Read, Write, Glob e ..."
```

**Limite que continua:** o agente ainda pode **ler** o `SKILL.md` de outro agente com `Read` (a pasta é a mesma). O
bloqueio do pacote é por ferramenta, não por arquivo. As `allowed-tools` do frontmatter da skill não valem (o
Claude Code só as aplica quando ele carrega a skill); o que vale é o `permissoes.json`.

| Abordagem | Decisão | Motivo |
|---|---|---|
| Colmeia injeta as skills no `--append-system-prompt-file` | ✅ adotada | determinística; funciona com `Skill` bloqueado; só as skills do agente |
| Abrir um Claude principal que chama o agente como subagente | ❌ | o painel mostraria o principal, não o agente; status e conversa ficariam com o intermediário |
| Liberar `Skill` e mandar o agente carregar a dele | ❌ | desfaz o bloqueio que o usuário pôs; depende do modelo obedecer |
| Texto da skill direto em `--append-system-prompt` | ❌ | aspas e quebras de linha na linha de comando do Windows; arquivo evita |

## v0.7.1 publicada

- CI 40750017579: windows + release ✅; release com `Colmeia_0.7.1_x64-setup.exe`, `.exe.sig`, `.msi`, `latest.json`.
- Notas da release vieram da **tag** (correção do `git fetch` da tag confirmada).
- Primeira atualização real (0.7.0 → 0.7.1, com instalação e reabertura) fica com o usuário: aviso no Colmeia
  instalado, em até 30 min ou ao reabrir.

## v0.7.3: aviso no canto superior esquerdo (a v0.7.2 foi cancelada)

- **Sintoma (relato do usuário na 0.7.1):** o cartão de atualização no alto da barra esquerda ficava mal
  dimensionado; o botão "Atualizar depois" passava por cima da seção abaixo.
- **Causa:** o cartão reaproveitava o estilo do "Sessão anterior" (`.restore`), pensado para um botão de destaque e
  um link; com dois botões e texto mais longo, a barra de 236 px não comporta.
- **Solução (pedido do usuário):** primeiro um popup modal centralizado (tag v0.7.2). O usuário pediu, durante a CI,
  que ficasse **no canto superior esquerdo**, dentro do Colmeia: a CI da v0.7.2 foi cancelada antes de virar release
  (apagar a tag foi bloqueado pela permissão; a tag `v0.7.2` ficou sem release) e saiu a v0.7.3 com
  `<dialog class="update-pop">` aberto com `show()` (não modal: o resto do app segue clicável), fixo em 12 px do
  canto, 340 px. Não reabre por cima de si mesmo.
- **Problema no meio:** no primeiro teste do canto, "Atualizar depois" saía pela esquerda do aviso. Causa: o
  `.btn-accent` global tem `width: 100%`; o "Atualizar agora" tomava a linha toda. Correção: `flex: 1 1 0; width:
  auto` nos botões do aviso. Pego pelo teste (`botoesDentro: false`) e pela captura da janela de teste. Junto: **Meus agentes** relê a pasta
  quando a janela ganha foco (agente novo aparece sem reiniciar).

| # | O que testa | Resultado |
|---|---|---|
| 1 | App 0.6.9 isolado contra a release v0.7.1 real | ✅ 5 de 5: aviso não modal em (12, 12), 340×128 numa janela 1200×800, botões dentro, resto da tela livre; "depois" 10799 s; adiado → `snoozed`; vencido → volta; "agora" baixou 2.407.095 bytes e conferiu a assinatura |
| 2 | Interface no Windows | ✅ 14 de 14 (novo: agente novo na pasta aparece ao focar a janela) |

**Primeira atualização real** 0.7.0 → 0.7.1: o aviso apareceu no Colmeia instalado do usuário (relato dele).

## v0.7.4: várias janelas, clique perdido em Meus agentes, README

### Falha na CI da v0.7.3 ("clicar num agente abre o painel dele")
- **Sintoma:** timeout esperando a aba do agente; a captura da CI mostrava "2 painel(is)" e uma aba só (o segundo
  era o shell destacado do teste anterior). O mesmo commit passou na CI do main e 3 vezes aqui.
- **Causa raiz:** a lista Meus agentes era refeita a cada foco da janela (novo na 0.7.3). O teste anterior deixa a
  janela principal sem foco; o clique do WebDriver devolve o foco, e a lista era trocada entre apertar e soltar o
  mouse: o soltar cai num botão novo e o navegador não gera o `click` no botão. Dá timeout (não "stale element"),
  como na CI. Intermitente porque depende do tempo de leitura da pasta.
- **Solução:** `renderMine` só refaz os botões se o conteúdo mudou (`mineKey`).
- **Desvio de diagnóstico:** depois da correção, 3 rodadas locais falharam em outro teste ("a janela principal
  voltou a ter foco"); com o código anterior passou 1. Rodadas alternadas depois: novo 14/14, antigo 14/14, novo
  14/14, antigo 14/14. A trava de foco depende da atividade na área de trabalho (o usuário estava digitando), não
  do código.

### Várias janelas (pedido do usuário)
- **Antes:** o segundo Colmeia achava o canal ocupado, trazia o primeiro para frente e saía.
- **Agora:** `control::bind_first_free` liga o primeiro canal livre (`colmeia-<usuário>`, `-2` ... `-9`). Hooks já
  iam pelo `COLMEIA_SOCKET` de cada painel. O MCP (`find_open`) usa o `COLMEIA_SOCKET` do processo (Claude dentro
  de um painel → mesma janela) ou a primeira janela que responde a `ping`. Só a janela 1 salva/restaura a sessão.
  Título "Colmeia 2", "Colmeia 3"...
- **Problema no teste:** a primeira versão do teste travou (> 10 min). Causa: no Windows, um pipe criado e não
  atendido aceita uma conexão (a sondagem do `bind` seguinte) e a próxima fica esperando para sempre. No app
  cada janela atende o canal logo ao abrir; o teste passou a fazer o mesmo.

| # | O que testa | Resultado |
|---|---|---|
| 1 | `cargo test` | ✅ 27 (3 novos: nome do canal, 3 janelas em sequência com o MCP de dentro da 3, MCP de fora cai na 2) |
| 2 | Duas janelas reais (instância isolada `multitest`) | ✅ dois processos vivos; títulos "Colmeia" e "Colmeia 2"; MCP de fora e de dentro respondem; janela 1 fechada → MCP de fora usa a 2; nova janela reocupa o canal 1 |
| 3 | Interface no Windows | ✅ 14 de 14 |

**Não coberto:** "Atualizar agora" com outra janela aberta (o instalador troca o executável em uso); o manual pede
para fechar as outras antes.

### README
Reescrito para o GitHub: o que é e que problema resolve, agentes, skills (vão junto com o agente, entregues pelo
Colmeia), "preciso entender de plugin?" (não), passo a passo de uso e de criação de agentes, atualização.

## v0.7.5: o CLAUDE.md da pasta de agentes vai no available_agents

- **Por quê:** o `C:\meus-agentes\CLAUDE.md` (tabela agente → skill → escopo e regras de delegação) não era lido
  por ninguém. Teste: `k8s-auditor` aberto como no Colmeia, numa pasta vazia, com leitura bloqueada, respondeu que
  não tinha a tabela nem a regra "Um pedido, um agente"; tinha o papel, a skill, o CLAUDE.md global e as
  instruções do MCP. O Claude Code só carrega `CLAUDE.md` da pasta onde a conversa abre.
- **Solução:** `Catalog::rules` lê o `CLAUDE.md` da pasta (até 20 KB, corta com aviso) e `available_agents` devolve
  em `rules`; instruções do MCP mandam seguir. Não vai para o prompt dos agentes (teste unitário).
- **Descartado:** copiar para o CLAUDE.md global (os próprios agentes receberiam "sempre delegue"; valeria em toda
  sessão; dois lugares para manter).

### Teste A/B com o Claude real (agentes reais, Azure em leitura)
Mesmo pedido ("quanto estou gastando na subscription e se as tags dos RGs estão padronizadas"), duas instâncias
isoladas; A sem `CLAUDE.md`, B com. `scratchpad/ab_rules.py`.

| | A | B |
|---|---|---|
| `rules` na resposta de `available_agents` | não | sim (`# Regras do projeto...`) |
| Agentes abertos | `finops-azure` (custo) + `azure-architect` (tags) | igual |
| Tarefas delimitadas, "somente leitura" | sim | sim |
| Claude principal rodou `az` | não | não |
| Fim | os 2 agentes em `needs_you` (permissão) | igual |

**Leitura:** num pedido claro, as `description` dos agentes já bastam; as regras não mudaram nada. O ganho
esperado está nas regras 3, 4 e 5 (não repassar relatório, "Fora do escopo" → perguntar, na dúvida perguntar),
**não exercitadas**: os agentes pararam antes do relatório.

**Por que pararam** (azure-architect rodado headless com o mesmo `--settings`; `permission_denials`):
`mkdir -p reports`, `Write reports/arch-...html` e `az resource list ... > /tmp/res.json; python -I -c ...`. O
`permissoes.json` do pacote não libera gravar relatório nem comando composto. Problema do pacote, não do Colmeia;
no grid, o agente espera aprovação no painel. (Fora do grid ele concluiu em texto: 9 RGs, nenhum no padrão.)

**Pendências:** liberar `reports/` no `permissoes.json` (decisão do usuário) e repetir o A/B para medir as regras 3–5.

### Aviso não apareceu no Colmeia instalado (relato do usuário)
Instalado: 0.7.0. `%APPDATA%\Colmeia\atualizacao.json` = `adiada_ate` 19:29 (clique em "Atualizar depois" às 16:29,
no cartão da 0.7.0). Comportamento esperado do adiamento de 3 h; não é defeito.

## v0.7.6: relatório completo (`build_full_report`)

- **Pedido:** ao terminar, cada agente entrega o relatório HTML ao orquestrador; o orquestrador monta
  `relatorio-completo_DD/MM/YYYY.html` com um menu por agente (clicando, mostra tudo o que ele encontrou).
- **Desvio do pedido:** `/` não é aceito em nome de arquivo no Windows → `relatorio-completo_DD-MM-AAAA.html`;
  mesmo dia de novo → `_2`, `_3` (não sobrescreve).
- **Como:**
  - aviso de sub-agente pede `RELATORIO: <caminho>` por arquivo gravado (`SUBAGENT_PROMPT`);
  - `relatorio.rs`: acha os relatórios (linhas `RELATORIO:` → caminhos `.html` citados → `.html` novos na pasta
    do agente que ninguém citou), monta o HTML (menu lateral, visão geral, cada relatório embutido em `iframe
    srcdoc` com `<base>` na pasta dele; sem HTML, entra a resposta final; `#a1` abre direto a aba);
  - `wait_for_agents` e `read_agent_result` devolvem `reports` dos concluídos;
  - `App::close` guarda os agentes fechados (`closed`): entram no relatório mesmo depois de fechados (na
    auditoria de hoje os painéis foram fechados e os resultados se perderam);
  - `build_full_report` (8ª ferramenta): `ids`, `dir`, `files` (relatórios avulsos); `chrono` (clock) para a data local.
- **Problemas no caminho:** string literal do HTML fechava em `"#` (→ `r##"…"##`); `cargo add` não gravou no
  manifesto (dependência posta à mão); expectativa errada no teste de escape (o conteúdo é escapado uma vez).

| # | O que testa | Resultado |
|---|---|---|
| 1 | `cargo test` | ✅ 32 (4 novos: caminhos citados, pasta compartilhada, nome sem sobrescrever, HTML com menu e escape) |
| 2 | App real isolado + MCP + Claude real, `k8s-auditor` e `log-hunter` gravando HTML de teste (`acceptEdits`) | ✅ 9/9: os agentes terminaram com `RELATORIO:`; `wait_for_agents` já trouxe `reports`; `auditoria-teste` fechado antes e mesmo assim incluído; `relatorio-completo_28-10-2026.html` com os dois achados e 2 itens de menu; segunda geração → `_2` |
| 3 | Render no Edge headless (só o arquivo) | ✅ visão geral e aba do agente (`#a1`) |
| 4 | Relatório real da PROD de hoje via `files` | ✅ `colmeia-relatorios/2026-10-28-prod/relatorio-completo_28-10-2026.html` (k8s 0/4/11/8 + logs) |
| 5 | Interface no Windows | ✅ 14 de 14 |

**Não coberto:** PDF do relatório completo (abas não viram páginas; os PDFs por agente continuam); relatório
de agente com scripts que dependem de origem própria pode não rodar dentro do `srcdoc`.

## v0.7.7: relatórios concentrados e no mesmo padrão visual

- **Pedido 1:** o relatório completo da PROD tinha só 2 agentes; faltava o finops-azure. **Causa:** o relatório do
  finops foi gravado por outra sessão em `C:\Users\usuario\colmeia-auditorias\reports\` (pasta diferente). **Feito:**
  tudo movido para `C:\Colmeia\colmeia-relatorios\Relatorios-agentes\<agente>\` e o
  `relatorio-completo_28-10-2026.html` com os 3 na raiz (via `files`). A pasta `2026-10-28-prod` ficou vazia
  ("Device or resource busy": em uso por um painel). Sobrou `C:\Users\usuario\colmeia-auditorias\reports$F.pdf`
  (arquivo da outra sessão, intocado).
- **Pedido 2:** "todos seguem o mesmo padrão de .css". **Causa:** as skills mandam seguir
  `references/report_template.md`, que não existe; cada agente inventava o CSS (finops `--ink/--blue`, k8s
  `--crit/--alto`, logs `--fg/--high` com tema escuro próprio).
  **Solução:** `PADRAO_CSS` no Colmeia: (1) vai no prompt de todo agente do usuário com as classes (`.placar .card
  .num`, `.sev .sev-critico|alto|medio|baixo|ok`, `.aviso`, `.fora-do-escopo`, `.meta`): relatórios novos saem
  iguais; (2) no relatório completo, `PADRAO_CSS` + `NORMALIZA_CSS` vão depois do CSS de cada relatório (fonte,
  cores, títulos, tabelas, código).
- **Problema:** o log-hunter ficou com texto escuro em fundo escuro. **Causa:** o tema escuro dele usa
  `:root:not([data-theme="light"])` dentro de `prefers-color-scheme: dark`, mais específico que o `:root` do
  padrão. **Solução:** `color-scheme: light` e as variáveis comuns (`--bg --fg --ink --txt --text --card --code
  --line --mut --muted`) com `!important`. Conferido no render.

| # | O que testa | Resultado |
|---|---|---|
| 1 | `cargo test` | ✅ 32 (prompt traz o padrão, até em agente sem skill; padrão injetado depois do CSS próprio) |
| 2 | Render no Edge headless das 3 abas | ✅ k8s, logs (depois da correção do tema) e finops com a mesma fonte, fundo claro, títulos e tabelas |

**Não coberto:** relatório novo de um agente real seguindo o padrão (vem na próxima rodada de agentes); os 3
arquivos avulsos de hoje continuam com o CSS original fora do relatório completo.

## v0.7.8: skills completas, gravação em reports/, Exportar PDF

**Pedido:** liberar a gravação em `reports/`; instalar `references/` e `scripts/` das skills (Google Drive); comandos
kubectl válidos na 1.37.x; botão para exportar o relatório completo em PDF.

### Pacotes das skills (fora do repositório, `C:\meus-agentes`)
- 6 arquivos baixados do Drive (5 `.zip`, 1 `.7z`), cada um numa pasta própria; conteúdo listado antes de extrair
  (só `references/` e `scripts/`, sem `..`), todos os arquivos lidos. Scripts: só leitura (`get`, `top`,
  `cluster-info`, `az ... list/show`, `grep/rg`), sem rede além de kubectl/az. Backup do plugin antes.
- Instalados: k8s-cluster-audit (5 references + `audit_collector.sh`), azure-arch-audit (4 + `azure_collector.sh`),
  log-hunter (3 + `log_collector.sh`). finops não veio com pacote.
- `audit_collector.sh` alterado: **contexto obrigatório como argumento** (`--context`) — o original rodava no contexto
  atual, hoje o admin da PROD; `endpoints` → `endpointslices`; `\t`/`\n` no jsonpath.
  - **Problema:** `jsonpath` com filtro `?(@.conditions.ready==true)` falha em EndpointSlice sem endpoints ("<nil>
    is not array or slice") — justo o caso procurado. **Solução:** `custom-columns` (mostra `<none>`) + awk.
  - Teste real (`aks-app-prod-leitura`): código 0, 0 erros/avisos; sem argumento recusa com código 2; achou 6
    Services sem endpoints prontos.
- kubectl 1.37: `kubectl version --short` (removido na 1.28) → `kubectl version` no SKILL.md; `get endpoints`
  (v1 Endpoints obsoleto desde 1.33) → `get endpointslices` no script e em `network_storage.md`. Cliente local é 1.35.7
  (não há 1.37 aqui para testar; os comandos usados existem em ambas).

### Permissões (`permissoes.json`)
Novas em `allow`: `Edit(reports/**)`, `Write(reports/**)`, `Bash(mkdir -p reports)`, `Bash(mkdir -p reports/*)`,
`Bash(mkdir reports)`, `Bash(sh C:/meus-agentes/skills/*/scripts/*)`, `Bash(echo *)`, `Bash(echo)`; e
`kubectl config current-context*` / `get-contexts*` com argumentos.

**Problema 1 — o agente não lia a própria skill sem pedir:** `Read C:\meus-agentes\...` fora da pasta de trabalho
pede permissão (headless: `permission_denials`). **Causa:** o Colmeia abria o agente sem acesso à pasta de agentes.
**Solução (Colmeia):** `--add-dir <pasta de agentes>` no `App::spawn`. Testado que o `CLAUDE.md` da pasta **não**
entra no agente com `--add-dir` (resposta `NAO` com leitura bloqueada).

**Problema 2 — continua pedindo em comando composto inventado pelo agente:** capturas da janela de teste (só ela):
`kubectl config current-context; echo; kubectl config get-contexts -o name` (resolvido com as regras acima) e depois
`... && sh coletor ... | tee "<scratchpad do agente>"`. `tee` grava em qualquer caminho: **não liberado**; o usuário
aprova no painel (modo manual). Headless, sem esses compostos, o agente rodou o coletor e gravou
`reports/coletor-teste.html` (no padrão visual) sem pedir nada.

**Desvio:** a primeira execução pelo app ficou 15 min em `working` sem relatório (o `wait` não viu `needs_you`); na
captura seguinte o painel mostrava o pedido de permissão e o badge `needs_you` aos 30 s. Não investigado a fundo:
pendência.

### Exportar PDF (relatório completo)
- Botão "Exportar PDF" no menu → `montarImpressao()` + `window.print()`. `#pdf` abre direto a versão de impressão.
- **Por quê não o iframe:** na impressão do Chromium um iframe não se divide entre páginas (sairia cortado). Cada
  relatório vai para um Shadow DOM, com o CSS dele reescrito (`:root`→`:host`, `html`/`body`→`:host`/`.cbody`);
  visão geral na 1ª página, um agente por página (`break-before: page`), `print-color-adjust: exact`.
- Teste: Edge headless `--print-to-pdf` do relatório real (3 agentes) → 25 páginas; visão geral p.1, k8s p.2–13,
  logs p.14–17, finops p.18–25 até o rodapé final; os três títulos presentes no texto do PDF.

| # | Teste | Resultado |
|---|---|---|
| 1 | `cargo test` / clippy | ✅ 32 / sem aviso |
| 2 | Coletor k8s real, com e sem contexto | ✅ 0 / 2 (recusa) |
| 3 | Agente headless com o `--settings` do Colmeia | ✅ coletor + `reports/coletor-teste.html` sem pedir |
| 4 | `--add-dir` não vaza `CLAUDE.md` | ✅ |
| 5 | PDF do relatório completo | ✅ 25 páginas, sem corte |
