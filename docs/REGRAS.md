# Regras do Colmeia

Todas as regras que o Colmeia aplica, o que cada uma faz e **onde está no
código**. Caminhos relativos a `src-tauri/src/`. Os números de linha são de
2026-10-16; se mudarem, procure pelo nome da função ou da constante.

Uso no dia a dia: [MANUAL.md](MANUAL.md). Detalhes de segurança e auditoria:
[DEVOPS.md](DEVOPS.md).

## Como as regras se somam

Do mais fraco ao mais forte (`policy.rs:1-14`):

| # | Camada | Quem aplica | Onde |
|---|---|---|---|
| 1 | **Prompt**: o agente é avisado do que pode fazer | o próprio modelo (pode errar) | `policy::system_prompt`, `playbooks::RULES` |
| 2 | **Regras de permissão do Claude Code** (`allow`/`ask`/`deny` + modo) | o Claude Code | `policy::settings_permissions`, `hook_cli::orchestrator_settings_json` |
| 3 | **Guarda do Colmeia** no hook `PreToolUse`: lê o comando inteiro, inclusive `sh -c '...'` e caminho completo do programa | o `colmeia hook` | `policy::Guard` |
| 4 | **KUBECONFIG próprio** por painel, com um contexto só | o app | `kube::pinned_kubeconfig` (`kube.rs:101`) |
| 5 | **Usuário só leitura no cluster (RBAC)**, a única garantia contra um agente decidido | o Kubernetes | `docs/k8s/colmeia-leitura.yaml` |

As regras de prompt (1) só orientam o modelo. As camadas 2 a 5 são impostas
pelo app ou pelo cluster, e o modelo não consegue desligá-las.

---

## 1. Ambiente (PROD / HML / DEV)

| Regra | Onde |
|---|---|
| O ambiente sai do nome do contexto: `prod`/`prd` → PROD; `hml`, `homolog`, `stag`, `stg`, `qa`, `uat` → HML; `dev`, `local`, `kind`, `minikube`, `rancher-desktop`, `docker-desktop`, `k3d`, `sandbox` → DEV | `policy::classify_name` (`policy.rs:93`) |
| **Nome desconhecido conta como PROD.** Errar para o lado seguro só custa um perfil mais restrito | `policy.rs:102-103` |
| Se o nome tiver as duas coisas (ex.: `prod-dev-mirror`), PROD vence | `policy.rs:96` |
| A classificação feita pelo usuário (Cluster → Ambiente) vence a do nome. Ela fica em `ambientes.json` | `policy::env_of` (`policy.rs:135`) |
| **Só a interface grava `ambientes.json`.** O MCP não tem ferramenta para isso, então um agente não consegue rebaixar a PROD | `policy.rs:107-109` |

## 2. Perfis de segurança

| Regra | Onde |
|---|---|
| Perfil padrão por ambiente: PROD → **leitura**, HML → **aprovação**, DEV → **livre** | `Env::default_profile` (`policy.rs:42`) |
| **PROD só aceita o perfil leitura.** Pedir outro é **recusado com erro**, não rebaixado em silêncio, para quem pediu ficar sabendo | `Env::allows` (`policy.rs:51`), `policy::resolve` (`policy.rs:141`) |
| Modo de permissão do Claude Code: leitura → `dontAsk` (o que não está liberado é negado sem perguntar); aprovação → `default`; livre → o pedido, ou `default`. Nunca fica sem modo explícito | `policy::permission_mode` (`policy.rs:157`) |
| Leitura e aprovação travam `bypassPermissions` e o modo `auto` (`disableBypassPermissionsMode`, `disableAutoMode`) | `policy::settings_permissions` (`policy.rs:576`) |

## 3. Comandos (guarda do `PreToolUse`)

Valem para `Bash` e `PowerShell` num painel preso a um cluster.

| Regra | Onde |
|---|---|
| **Comandos de leitura do kubectl:** `get`, `describe`, `logs`, `top`, `explain`, `api-resources`, `api-versions`, `version`, `cluster-info`, `events`, `wait`; `auth can-i/whoami`; `rollout status/history`; `config current-context/get-contexts/get-clusters` | `KUBECTL_READ`, `KUBECTL_READ_SUB` (`policy.rs:169-177`) |
| **Comandos de leitura do helm:** `list`, `status`, `get`, `history`, `show`, `template`, `lint`... | `HELM_READ` (`policy.rs:186`) |
| **Tudo o que não é leitura conta como "altera":** no perfil leitura é negado, no aprovação **pede você**, no livre a guarda não opina | `Guard::check_command` (`policy.rs:276-286`) |
| `exec`, `cp`, `port-forward`, `proxy`, `attach`, `run`, `debug` contam como escrita, porque abrem acesso a contêiner | `KUBECTL_WRITE` (`policy.rs:181`) |
| Comando **disfarçado** continua sendo visto: `sh -c '...'`, `bash -c`, caminho completo (`/usr/local/bin/kubectl`), `xargs kubectl delete` | `words`, `code_segments` (`policy.rs:443`, `499`) |
| Com um **interpretador** no comando (`sh`, `bash`, `pwsh`, `iex`, `xargs`, `python`, `eval`...), a guarda volta ao modo desconfiado e lê toda palavra como possível comando | `INTERPRETERS` (`policy.rs:485`) |
| A guarda só **aprova** um comando quando ele é inteiro de leitura, no máximo filtrado por `grep`, `jq`, `Select-String`... Com `$`, crase, `>` ou `<`, aspa aberta ou mais de 4000 caracteres, ela não aprova e quem decide são as regras do Claude Code | `only_reads`, `SAFE_FILTERS` (`policy.rs:458`, `209`) |

## 4. Cluster fixo e credenciais (vale em **todos** os perfis, inclusive livre)

| Regra | Onde |
|---|---|
| `--context` diferente do contexto do painel é **bloqueado** | `Guard::target_violation` (`policy.rs:304-311`) |
| Opções que trocam cluster ou identidade são bloqueadas: `--kubeconfig`, `--server`, `--token`, `--as`, `--user`, `--client-key`... | `TARGET_FLAGS` (`policy.rs:202`) |
| `kubectl config use-context/set-*/delete-*/rename-context/view` é bloqueado | `CONFIG_WRITE` (`policy.rs:190`) |
| Trocar o `KUBECONFIG` (`KUBECONFIG=...`, `export`, `$env:KUBECONFIG`) é bloqueado | `sets_kubeconfig` (`policy.rs:333`) |
| A pasta **`.kube`** não pode ser lida nem escrita (nem por `Read`/`Edit`), porque tem as credenciais de todos os clusters | `touches_kube_dir` (`policy.rs:328`) |
| **O conteúdo de Secrets não é lido:** `get secret -o yaml/json/jsonpath` e `--raw .../secrets` são negados no leitura e pedem aprovação no aprovação. Listar nomes e `describe` são permitidos | `parse_call` (`policy.rs:427-437`) |
| A auditoria (`k8s_audit`) nunca lê `secrets` | `k8s::resources_for` (`k8s.rs:58`) |
| As variáveis da política (`COLMEIA_PROFILE`, `COLMEIA_KUBE_CONTEXT`...) vêm do processo do Claude. Um `export` do agente só vale no subshell dele | `Guard::from_env` (`policy.rs:223-237`), `POLICY_VARS` (`app.rs:411`) |

## 5. Agentes abertos pelo MCP

| Regra | Onde |
|---|---|
| As ferramentas de agentes só enxergam e controlam painéis **abertos por elas**. Terminais que você abriu à mão ficam de fora | `agents.rs:3-4`, `Origin::Agent` (`agents.rs:51`, `76`) |
| `permission_mode` aceito: `default`, `acceptEdits` e `plan`. **`bypassPermissions`, `auto` e `dontAsk` são recusados** | `agent_mode` (`agents.rs:87`) |
| No máximo **16 painéis**. Pedir mais agentes que os lugares livres dá erro | `MAX_PANES` (`app.rs:19`), `agents.rs:111-114` |
| Tudo é validado antes de abrir qualquer painel, para que um erro no 4º agente não deixe 3 abertos pela metade | `agents.rs:120-121` |
| `task` vazia ou pasta inexistente são recusadas | `agents.rs:124-130` |
| `wait_for_agents` espera no máximo 60 s por chamada (padrão 50) | `DEFAULT_WAIT`, `MAX_WAIT` (`agents.rs:17-18`) |
| Os painéis não herdam as variáveis de sessão de um Claude que abriu o Colmeia. Sem isso, o `--resume` quebraria e os painéis ficariam ligados à sessão de quem abriu o app | `CLAUDE_SESSION_VARS` (`app.rs:395`) |

## 6. Orquestrador de playbook (botões da seção Operação)

**Impostas pelo app:**

| Regra | Onde |
|---|---|
| **Sem acesso direto:** `Bash`, `PowerShell`, `Edit`, `Write`, `NotebookEdit`, `WebFetch` e `WebSearch` negados; modo `dontAsk` | `hook_cli::orchestrator_settings_json` (`hook_cli.rs:170`) |
| Só as ferramentas do Colmeia ficam liberadas: `k8s_*` e as de agentes | `ORCHESTRATOR_TOOLS` (`hook_cli.rs:154`) |
| Só o MCP do Colmeia (`--mcp-config` + `--strict-mcp-config`) | `hook_cli::mcp_config_json` (`hook_cli.rs:182`) |
| O MCP dele leva a marca `COLMEIA_ORQUESTRADOR=1` | `app.rs:193`, `mcp.rs:93` |
| **Todo agente que ele abre** usa obrigatoriamente o perfil **leitura** e fica preso a um `kube_context`, senão é recusado | `orchestrator_profile` (`agents.rs:96`) |
| Antes de abrir, o contexto (e o 2º, na comparação) precisa existir no kubeconfig; comparar um contexto com ele mesmo é recusado | `run_playbook` (`lib.rs:131-141`) |
| O sintoma do incidente é cortado em 2000 caracteres | `MAX_SYMPTOM` (`playbooks.rs:19`) |

**Escritas no prompt** (`playbooks::RULES`, `playbooks.rs:54`). Valem para os 4 playbooks:

| Regra |
|---|
| Tudo é somente leitura. O orquestrador só usa as ferramentas do Colmeia |
| Se `k8s_audit`/`k8s_compare` der erro ou voltar com a lista `erros` preenchida (token vencido, `Forbidden`): **parar**, não abrir agentes, mostrar os erros e pedir para renovar o acesso. Falta de achados numa leitura incompleta não significa cluster saudável |
| **No máximo 4 agentes** no total (`MAX_AGENTS`, `playbooks.rs:23`; o teste confere que o número do texto é o da constante) |
| Todo agente com `kube_context` e `profile "leitura"` |
| Depois de abrir os agentes: `wait_for_agents` até `settled=true`, depois `read_agent_result` de cada um |
| Agente em `needs_you`: avisar o usuário e não responder por ele |
| Cada causa marcada como **confirmada** (com evidência de comando) ou **hipótese** |
| Recomendar o comando de correção **sem executar** |
| Recurso gerenciado por **Argo CD ou Flux**: recomendar a mudança no **Git**, porque alterar direto no cluster é desfeito na sincronização |

**Por playbook:**

| Playbook | Regras próprias | Onde |
|---|---|---|
| **Auditar** | sem P0 nem P1, nenhum agente; agrupar achados pela causa; até 4 agentes, um por grupo; prioridade: o que derruba o serviço → segurança → resto | `playbooks.rs:69` |
| **Incidente** | até 4 agentes, uma hipótese cada (pods/eventos, rede, recursos/nós, mudanças recentes); auditoria rápida sem salvar | `playbooks.rs:81` |
| **Comparar** | `k8s_compare` + auditoria nos dois lados; até 3 agentes para explicar o impacto das diferenças | `playbooks.rs:94` |
| **Certificados** | 1 agente lista os Ingress com TLS; o conteúdo de Secrets não pode ser lido | `playbooks.rs:106` |

## 7. Auditoria (`k8s_audit` e `colmeia-cli`)

| Regra | Onde |
|---|---|
| Verificações: `pods`, `recursos`, `seguranca`, `rede`, `disponibilidade`, `certificados`, `eventos`, `armazenamento`, `escala`, `jobs` | `k8s::CHECKS` (`k8s.rs:54`) |
| Namespaces de sistema (`kube-*`, `cattle-*`, `calico-system`, `tigera-operator`, `gatekeeper-system`) ficam fora das verificações de boas práticas, a não ser com `--incluir-sistema` | `k8s::is_system_ns` (`k8s.rs:113`) |
| **Exemplos de P0:** nó não pronto, nenhuma réplica disponível, volume perdido, certificado vencido ou vencendo em menos de 14 dias | `k8s.rs:674`, `968`, `1210`, `1022` |
| Certificados: < 14 dias → P0, < 30 → P1, < 60 → P2 | `k8s.rs:1022-1024` |
| Credencial escrita no próprio spec do pod vira achado: variável de ambiente com nome de credencial (`password`, `token`, `secret`, `jwt`...) e valor literal, ou senha no `command`/`args`. O valor nunca sai no relatório, só o nome e o lugar | `plaintext_credentials`, `CREDENTIAL_WORDS` (`k8s.rs:473-496`) |
| **Código de saída do CLI:** 0 sem P0/P1 · 1 há P1 · 2 há P0 · 3 erro, **inclusive leitura que falhou** | `cli::exit_code` (`cli.rs:81`), `ERROR` (`cli.rs:15`) |
| **Rodada incompleta** (leitura que falhou) é marcada como tal no terminal, no `.md` e no PDF, e não entra no histórico nem na comparação | `report.rs:153`, `186`, `354` |
| O kubectl roda sempre como programa com argumentos separados, **nunca por shell**, para que um nome de contexto vindo do MCP não vire comando | `kube.rs:4-5` |
| Limites do kubectl: 45 s por chamada e no máximo 128 MB de saída | `TIMEOUT`, `MAX_OUTPUT` (`kube.rs:17-20`) |
| O MCP devolve no máximo 150 achados ao modelo; o relatório salvo tem todos | `MAX_FINDINGS_RETURNED` (`mcp.rs:110`) |

## 8. Registro de auditoria dos agentes

| Regra | Onde |
|---|---|
| Cada ferramenta que um Claude do Colmeia pede é registrada com a decisão da guarda, assim como o fim dela. É um JSONL por dia em `<pasta de dados>/auditoria/`, gravado pelo `colmeia hook` e por isso funciona com o app fechado | `auditlog.rs:1-7` |
| **Senhas são mascaradas** no registro (`password=`, `--token x`, `Bearer ...`, `--from-literal=k=v` → `***`) | `auditlog::mask` (`auditlog.rs:86`) |
| A entrada é cortada em 2000 caracteres e o resultado em 500 | `MAX_INPUT`, `MAX_RESULT` (`auditlog.rs:16-17`) |
| **O hook nunca atrapalha o Claude:** sai sempre com 0 e rápido. Negar ou pedir aprovação vai pelo JSON do `PreToolUse` | `hook_cli.rs:1-8` |

## 9. Pasta de trabalho

| Regra | Onde |
|---|---|
| Antes de abrir um Claude numa pasta, o Colmeia procura arquivos **com cara de credencial** (`.env`, `*.pem`, `*.key`, `*.pfx`, `id_rsa`, `kubeconfig`, `credentials.json`, nomes com `key`/`secret`/`senha`/`password`...) e mostra o aviso amarelo | `credscan::looks_sensitive` (`credscan.rs:19`) |
| Só avisa, não bloqueia, e olha **só o nome** dos arquivos, nunca o conteúdo. `*.pub` e `.env.example` não contam | `credscan.rs:1-5`, `22-23`, `33-34` |
| Busca até 3 níveis de pasta, ignorando `.git`, `node_modules`, `target`, `.venv`, `.terraform`... | `MAX_DEPTH`, `SKIP_DIRS` (`credscan.rs:10-16`) |

---

## Como mudar uma regra

1. Edite o arquivo da tabela. A maior parte das regras tem teste no `mod tests`
   do mesmo arquivo (ex.: `policy.rs` tem testes para cada grupo da seção 3 e 4).
2. `cargo test -p colmeia`.
3. `npm run tauri build` e reinstale. As regras ficam dentro do executável,
   então nenhuma mudança vale antes de reinstalar.
4. Atualize este arquivo.
