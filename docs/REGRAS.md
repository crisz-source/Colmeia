# Regras do Colmeia

Todas as regras que o Colmeia aplica, o que cada uma faz e **onde está no
código**. Caminhos relativos a `src-tauri/src/`; procure pelo nome da função
ou da constante.

Uso no dia a dia: [MANUAL.md](MANUAL.md).

> Até a 0.5.0 havia também Cluster (painel preso a um contexto do kubeconfig,
> perfis, guarda de comandos), Operação (playbooks e auditorias de Kubernetes
> e Azure), registro de auditoria e alerta de credenciais. Foram removidos em
> 2026-10-28; o histórico está no git e em `docs/worklog/`.

## 1. Agentes abertos pelo MCP

| Regra | Onde |
|---|---|
| O MCP **só abre agentes do usuário**: cada item de `spawn_agents` exige `agent`, um dos agentes do plugin configurado em **Meus agentes**. Sem pasta configurada, sem `agent` ou com um nome que não está lá, o pedido é recusado antes de abrir qualquer painel | `AgentSpec` (`agents.rs`), `Catalog::resolve` (`meus_agentes.rs`) |
| Painel de agente abre com `--plugin-dir`, `--agent <plugin>:<nome>` e `--no-chrome` (o navegador dos agentes é outro: seção 5); o `--settings` dele junta os hooks e o `permissions` de `permissoes.json` (um arquivo só: com dois `--settings`, vale o último). `permissoes.json` com outra chave além de `permissions` é recusado | `App::spawn` (`app.rs`), `Catalog::settings_json` |
| As ferramentas de agentes só enxergam e controlam painéis **abertos por elas**. Terminais que você abriu à mão ficam de fora | `agents.rs` (cabeçalho), `agent_id`, `Origin::Agent` |
| `permission_mode` aceito: `default`, `acceptEdits` e `plan`; sem pedido, `default` (o agente pergunta a você). **`bypassPermissions`, `auto` e `dontAsk` são recusados** | `agent_mode` (`agents.rs`) |
| No máximo **16 painéis**. Pedir mais agentes que os lugares livres dá erro | `MAX_PANES` (`app.rs`), `agents::spawn` |
| Tudo é validado antes de abrir qualquer painel, para que um erro no 4º agente não deixe 3 abertos pela metade | `agents::spawn` |
| `task` vazia ou pasta inexistente são recusadas | `agents::spawn` |
| `worktree: true` cria `<repo>.colmeia-worktrees/<nome>` num branch novo `colmeia/<nome>` e nunca apaga nada | `create_worktree` (`agents.rs`) |
| `wait_for_agents` espera no máximo 60 s por chamada (padrão 50) | `DEFAULT_WAIT`, `MAX_WAIT` (`agents.rs`) |
| Todo agente recebe no system prompt o aviso de sub-agente: faz só a tarefa e devolve a resposta, sem carregar skills de processo | `SUBAGENT_PROMPT` (`agents.rs`), `App::spawn` (`app.rs`) |

## 2. Painéis

| Regra | Onde |
|---|---|
| Os painéis não herdam as variáveis de sessão de um Claude que abriu o Colmeia. Sem isso, o `--resume` quebraria e os painéis ficariam ligados à sessão de quem abriu o app | `CLAUDE_SESSION_VARS` (`app.rs`) |
| Shell só entre os instalados (`/etc/shells` no Linux, lista conhecida no Windows): a interface não manda o backend executar um caminho qualquer | `validate_shell` (`app.rs`) |
| No Windows, o Claude é o `claude.exe` do pacote, nunca o `claude.cmd`: um `.cmd` exigiria `cmd /c`, e uma tarefa com `&` ou `|` viraria comando | `find_real_claude` (`app.rs`) |
| A tela salva de um shell só é lida por nomes que o próprio Colmeia gravou (`pane-<id>.bin`), nunca por um caminho vindo do arquivo de sessão | `session::history` |

## 3. Hooks

| Regra | Onde |
|---|---|
| **O hook nunca atrapalha o Claude:** sai sempre com 0 e rápido | `hook_cli.rs` (cabeçalho) |
| Só os campos que o app usa saem do hook (sem `tool_input` nem `prompt`); a resposta final é cortada em 256 KB | `KEEP`, `MAX_RESULT_CHARS` (`hook_cli.rs`) |
| Os hooks vão pelo `--settings` de cada Claude aberto pelo Colmeia; o `~/.claude/settings.json` do usuário não é alterado | `hook_cli::settings_json`, `paths::hooks_settings_path` |

## 4. Atualização

| Regra | Onde |
|---|---|
| O agente do usuário recebe no system prompt o conteúdo das skills do `skills:` dele (e só delas), por `--append-system-prompt-file`; skill que não abre impede o painel de abrir, com o motivo | `Catalog::prompt` (`meus_agentes.rs`), `App::spawn` (`app.rs`) |
| Até 9 janelas, uma por processo, cada uma com o seu canal (`colmeia-<usuário>`, `-2`, `-3`...); só a janela 1 salva e restaura a sessão; o MCP usa a janela do `COLMEIA_SOCKET` (Claude dentro de um painel) ou a primeira que responder | `bind_first_free`, `find_open` (`control.rs`), `App::autosave` (`app.rs`) |
| O `CLAUDE.md` da pasta de agentes vai só na resposta de `available_agents` (campo `rules`, até 20 KB), para quem escolhe os agentes; nunca no prompt dos agentes | `Catalog::rules` (`meus_agentes.rs`), `available_agents` (`agents.rs`) |
| Todo agente do usuário recebe o padrão visual de relatório (`PADRAO_CSS` e as classes) no prompt; no relatório completo o padrão vai por cima do CSS de cada relatório, com tema claro fixo | `PADRAO_CSS`, `NORMALIZA_CSS` (`relatorio.rs`), `Catalog::prompt` (`meus_agentes.rs`) |
| Agente do usuário abre com `--add-dir <pasta de agentes>`: lê `references/` e roda `scripts/` da skill sem pedir permissão; o `CLAUDE.md` da pasta não entra no agente (testado) | `App::spawn` (`app.rs`) |
| Exportar PDF do relatório completo não usa o `iframe` (não se divide entre páginas): cada relatório vai para um Shadow DOM, `:root`/`body` viram `:host`/`.cbody`, um agente por página | `montarImpressao` (`relatorio.rs`) |
| O relatório completo nunca sobrescreve um do mesmo dia (`_2`, `_3`...), nunca inclui outro `relatorio-completo_*` e não atribui o mesmo `.html` a dois agentes; relatório acima de 20 MB entra só como caminho | `output_path`, `attach_reports`, `MAX_REPORT` (`relatorio.rs`) |
| O token do GitHub vem do `gh` da máquina a cada consulta e nunca é gravado; em erro, só o stderr do `gh` aparece (o stdout é o token) | `gh`, `procurar` (`atualizacao.rs`) |
| Só instala instalador assinado com a chave do projeto e cuja assinatura traz a mesma versão anunciada (sem rebaixar para uma versão antiga) | `plugins.updater` (`tauri.conf.json`) |
| "Atualizar depois" esconde o aviso por 3 horas, gravado em `atualizacao.json` (vale depois de reabrir) | `ADIAR_SEGUNDOS`, `adiar` (`atualizacao.rs`) |
| Com agentes trabalhando ou esperando, "Atualizar agora" pede confirmação | `update_now` (`lib.rs`) |
| A sessão é salva antes do instalador fechar o app | `on_before_exit` (`atualizacao.rs`) |

## 5. Navegador dos agentes

| Regra | Onde |
|---|---|
| Só o agente com `navegador: <sites>` no cabeçalho recebe navegador, pelo `--mcp-config` dele. O `--no-chrome` continua em todos: o Chrome do usuário nunca é usado | `Catalog::write_mcp` (`meus_agentes.rs`), `claude_agent_args` (`app.rs`) |
| O navegador é o Chrome (ou Edge) do PC com perfil próprio por agente, fora da pasta de dados que o backup copia; um perfil, uma conversa por vez | `pasta_perfis`, `garante_aberto` (`navegador.rs`) |
| O quadro principal só abre `http(s)` nos sites da lista (e subdomínios), também por link, redirecionamento, script e janela nova. `qualquer` não inclui a máquina nem a rede local. Com o usuário no controle a lista não vale (login por outro site), mas o agente não lê página de fora dela | `permitido`, `evento`, `confere_site` (`navegador.rs`) |
| `clicar` recusa botão que envia formulário ou cujo texto indica efeito (comprar, enviar, aceitar, entrar...). `confirmar` está em `ask` e confere se o botão e o site que o usuário leu são os da página. É detecção por texto: ajuda, não garante | `motivo` (`navegador.js`), `permissoes`, `ferramenta` (`navegador.rs`) |
| Com `qualquer`, abrir, clicar e digitar também pedem permissão | `permissoes` (`navegador.rs`) |
| Senha, código e cartão: o agente não preenche | `secreto`, `foca`, `foco` (`navegador.js`) |
| Download fica retido até `guardar_arquivo` (em `ask`); tipo que executa programa não sai. `anexar` (em `ask`) recusa chaves e senhas | `guardar`, `anexar`, `EXECUTAVEIS`, `arquivo_secreto` (`navegador.rs`) |
| Iframe só é lido e clicado se for de site da lista | `quadros` (`navegador.rs`) |
| Enter que pode enviar é recusado no `teclado`; `confirmar_enter` pergunta. Copiar e colar não existem para o agente (usariam a área de transferência do usuário) | `foco` (`navegador.js`), `atalho` (`navegador.rs`) |
| Mouse e teclado da janelinha só valem com o usuário no controle e não são gravados | `entrada` (`navegador.rs`), `navegador_entrada` (`lib.rs`) |
| Bloqueio ou CAPTCHA de um site não é contornado: o agente pede ajuda | `INSTRUCTIONS` (`navegador.rs`) |
| **Parar** fecha o navegador; o agente só volta com `reabrir`, que pergunta | `comando`, `vez_do_agente` (`navegador.rs`) |
| O navegador fecha com a conversa, mesmo se o processo for morto | `job` (Windows), `PR_SET_PDEATHSIG` (Linux) |

## 6. Backup

| Regra | Onde |
|---|---|
| Os dados e o índice (`manifesto.age`) vão cifrados para uma chave de backup (age x25519); a chave secreta fica só em `chave.age`, cifrada com a senha (scrypt). Trocar a senha recifra só a `chave.age`, nunca os dados | `seal_dest`, `seal_senha`, `trocar_senha` (`backup.rs`) |
| Cifrar (backup diário/agora) usa só a chave pública da config: não precisa da senha. A senha só abre a chave na restauração e na troca de senha | `rodar`, `backup_agora`, `restaurar` (`backup.rs`) |
| Se a chave de backup muda (reconfiguração), tudo é recifrado do zero; a configuração começa com o `backup-repo` local limpo, para não misturar dados de chaves diferentes | `rodar` (comparação `destinatario`), `configurar_github`, `restaurar` (`backup.rs`) |
| O repositório é sempre privado: ao criar, `private:true`; se já existir, recusa se não for privado — inclusive ao restaurar. Configurar sobre um repo que já tem `chave.age` é recusado (mande restaurar) | `criar_repo`, `exige_privado`, `configurar_github`, `restaurar` (`backup.rs`) |
| O token do GitHub nunca é gravado num remote nem no `.git/config`: entra só na URL passada a `git push`/`fetch`/`ls-remote`, e é mascarado nas mensagens de erro | `url_token`, `puxar`, `enviar_github`, `mascara` (`backup.rs`) |
| Os `.age` são binários: `core.autocrlf=false` e `.gitattributes` `* -text` no repo local, para o Git do Windows não trocar LF por CRLF e corromper arquivos pequenos | `preparar_repo` (`backup.rs`) |
| O `manifesto.json` (estado de incremento, em texto puro) fica só local (no `.gitignore`); o que vai ao GitHub é o `manifesto.age`, cifrado | `preparar_repo`, `rodar`, `restaurar` (`backup.rs`) |
| Só sai do backup o arquivo que realmente sumiu da origem; um arquivo em uso (ilegível agora) fica com a versão anterior | `coletar`, `fonte_existe`, `rodar` (`backup.rs`) |
| O diário só fica "ligado" com a tarefa de verdade criada: `configurar_github` agenda depois do primeiro envio dar certo; `restaurar` liga o diário neste PC (e, se o agendamento falhar, grava `ativo=false` com o aviso) | `configurar_github`, `restaurar`, `agendar` (`backup.rs`) |
| Trocar a senha é atômico: se o push falhar, a `chave.age` e o commit voltam ao estado anterior, e a senha antiga continua valendo | `trocar_senha` (`backup.rs`) |
| A tarefa das 23h59 roda quando o PC voltar se perdeu o horário (`StartWhenAvailable`) e também na bateria | `task_xml`, `agendar` (`backup.rs`) |
| A restauração nunca grava fora da base (`..`/`.` descartados); o `backup.json`, `run*`, `backup-repo` e `.tmp` ficam de fora do backup | `junta`, `pular` (`backup.rs`) |

---

## Como mudar uma regra

1. Edite o arquivo da tabela. A maior parte das regras tem teste no `mod tests`
   do mesmo arquivo.
2. `cargo test -p colmeia`.
3. `npm run tauri build` e reinstale. As regras ficam dentro do executável,
   então nenhuma mudança vale antes de reinstalar.
4. Atualize este arquivo.
