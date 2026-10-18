# Regras do Colmeia

Todas as regras que o Colmeia aplica, o que cada uma faz e **onde está no
código**. Caminhos relativos a `src-tauri/src/`. Os números de linha são de
2026-10-17; se mudarem, procure pelo nome da função ou da constante.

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
| **PROD só aceita o perfil leitura.** Pedir outro é **recusado com erro**, não rebaixado em silêncio, para quem pediu ficar sabendo | `Env::allows` (`policy.rs:51`), `policy::resolve` (`policy.rs:152`) |
| Modo de permissão do Claude Code: leitura → `dontAsk` (o que não está liberado é negado sem perguntar); aprovação → `default`; livre → o pedido, ou `default`. Nunca fica sem modo explícito | `policy::permission_mode` (`policy.rs:168`) |
| Leitura e aprovação travam `bypassPermissions` e o modo `auto` (`disableBypassPermissionsMode`, `disableAutoMode`) | `policy::settings_permissions` (`policy.rs:762`) |

## 3. Comandos (guarda do `PreToolUse`)

Valem para `Bash` e `PowerShell` num painel preso a um cluster.

| Regra | Onde |
|---|---|
| **Comandos de leitura do kubectl:** `get`, `describe`, `logs`, `top`, `explain`, `api-resources`, `api-versions`, `version`, `cluster-info`, `events`, `wait`; `auth can-i/whoami`; `rollout status/history`; `config current-context/get-contexts/get-clusters` | `KUBECTL_READ`, `KUBECTL_READ_SUB` (`policy.rs:180-188`) |
| **Comandos de leitura do helm:** `list`, `status`, `get`, `history`, `show`, `template`, `lint`... | `HELM_READ` (`policy.rs:197`) |
| **Tudo o que não é leitura conta como "altera":** no perfil leitura é negado, no aprovação **pede você**, no livre a guarda não opina | `Guard::check_command` (`policy.rs:301`) |
| `exec`, `cp`, `port-forward`, `proxy`, `attach`, `run`, `debug` contam como escrita, porque abrem acesso a contêiner | `KUBECTL_WRITE` (`policy.rs:192`) |
| Comando **disfarçado** continua sendo visto: `sh -c '...'`, `bash -c`, caminho completo (`/usr/local/bin/kubectl`), `xargs kubectl delete` | `words`, `code_segments` (`policy.rs:661`, `685`) |
| Com um **interpretador** no comando (`sh`, `bash`, `pwsh`, `iex`, `xargs`, `python`, `eval`...), a guarda volta ao modo desconfiado e lê toda palavra como possível comando | `INTERPRETERS` (`policy.rs:671`) |
| A guarda só **aprova** um comando quando ele é inteiro de leitura, no máximo filtrado por `grep`, `jq`, `Select-String`... Com `$`, crase, `>` ou `<`, aspa aberta ou mais de 4000 caracteres, ela não aprova e quem decide são as regras do Claude Code | `Guard::only_reads`, `SAFE_FILTERS` (`policy.rs:436`, `220`) |
| Num painel de cluster, o `az` **não** é lido pela guarda (segue as regras do Claude Code, como antes da F14) | `Guard::program` (`policy.rs:363`) |

## 3b. Painel do Azure (guarda do `az`, desde 2026-10-17)

Painel aberto com `azure_subscription` (pelo playbook **Auditar Azure** ou pelo `spawn_agents`). Vale para `Bash` e `PowerShell`.

| Regra | Onde |
|---|---|
| **Sempre perfil leitura** (modo `dontAsk`); pedir outro perfil é recusado. Preso a **uma** assinatura, conferida contra `az account list`; um painel não fica preso a um cluster e a uma assinatura ao mesmo tempo | `AzureBinding` (`policy.rs:96`), `agents.rs:153-166`, `App::spawn` (`app.rs:183`) |
| **O que a guarda aprova:** `az <grupo...> list` ou `show` (o verbo é comparado inteiro: `list-keys`, `show-connection-string`, `get-access-token` ficam de fora), `az account list/show`, `az version`, ajuda (`--help`), e `az rest` com método GET (ou sem `--method`) | `AZ_READ_VERBS` (`policy.rs:229`), `parse_az` (`policy.rs:611`) |
| **Assinatura fixa:** todo comando de recurso leva `--subscription <id>` igual à do painel; outra assinatura é bloqueada, e faltar a opção é bloqueado (sem ela o `az` usaria a assinatura padrão do usuário). `az rest` só em `/subscriptions/<id>/...` (relativa ou em `management.azure.com`), sem `..` | `Guard::az_violation` (`policy.rs:394`), `arm_url_in` (`policy.rs:463`) |
| **Chaves e segredos não são lidos:** palavra do comando como `keys`, `key`, `secret`, `appsettings`, `sas`, `token`, ou que contém `credential`, `password`, `connection-string`, `-key`. Ex.: `storage account keys list`, `keyvault secret show`, `webapp config appsettings list`, `acr credential show` | `AZ_SECRET_WORDS`, `AZ_SECRET_PARTS` (`policy.rs:233-234`) |
| `az storage` só no plano de gerenciamento (`storage account ...`): os comandos de blob, fila e tabela buscam a chave da conta sozinhos. `az keyvault` só `list`/`show` do cofre | `parse_az` |
| Opções bloqueadas: `--debug`, `--output-file`, `--resource`, `--skip-authorization-header`, `--body` | `AZ_FORBIDDEN_FLAGS` (`policy.rs:237`) |
| **Login fixo:** ler a pasta `.azure` do usuário (tokens do `az login` dele) ou trocar o `AZURE_CONFIG_DIR` (`VAR=...`, `export`, `$env:VAR = ...` com ou sem espaços) é negado no painel do Azure, pelo comando e pelas ferramentas de arquivo | `azure_login_violation`, `sets_var` (`policy.rs`) |
| **Sem cluster:** KUBECONFIG vazio, e `kubectl`/`helm` são negados | `kube::empty_kubeconfig` (`kube.rs:116`), `Guard::target_violation` (`policy.rs:367`) |
| Reforço nas regras do Claude Code do perfil leitura: `az login`, `account set`, `get-access-token`, `rest --method post/put/patch/delete`... em `deny` | `AZ_WRITE` (`policy.rs:242`) |
| Registro de auditoria leva a assinatura (`assinatura`) e o ambiente `AZURE` | `hook_cli::audit_entry` |

**Limite que só o Azure resolve:** sem o login só leitura configurado, o agente usa o **seu** `az login`, e se a sua conta pode escrever, a guarda e as regras do Claude Code são as únicas travas. Com `colmeia-cli azure-leitura login` (uma conta ou service principal só com **Reader**), o próprio Azure recusa a escrita, como o RBAC de leitura no cluster (seção 7b).

## 4. Cluster fixo e credenciais (vale em **todos** os perfis, inclusive livre)

| Regra | Onde |
|---|---|
| `--context` diferente do contexto do painel é **bloqueado** | `Guard::target_violation` (`policy.rs:367`) |
| Opções que trocam cluster ou identidade são bloqueadas: `--kubeconfig`, `--server`, `--token`, `--as`, `--user`, `--client-key`... | `TARGET_FLAGS` (`policy.rs:213`) |
| `kubectl config use-context/set-*/delete-*/rename-context/view` é bloqueado | `CONFIG_WRITE` (`policy.rs:201`) |
| Trocar o `KUBECONFIG` (`KUBECONFIG=...`, `export`, `$env:KUBECONFIG`) é bloqueado | `sets_kubeconfig` (`policy.rs:483`) |
| A pasta **`.kube`** não pode ser lida nem escrita (nem por `Read`/`Edit`), porque tem as credenciais de todos os clusters | `touches_kube_dir` (`policy.rs:478`) |
| **O conteúdo de Secrets não é lido:** `get secret -o yaml/json/jsonpath` e `--raw .../secrets` são negados no leitura e pedem aprovação no aprovação. Listar nomes e `describe` são permitidos | `parse_call` (`policy.rs:593`) |
| A auditoria (`k8s_audit`) nunca lê `secrets` (há teste que confere a lista) | `k8s::resources_for` (`k8s.rs:82`) |
| As variáveis da política (`COLMEIA_PROFILE`, `COLMEIA_KUBE_CONTEXT`, `COLMEIA_AZ_SUBSCRIPTION`...) vêm do processo do Claude. Um `export` do agente só vale no subshell dele | `Guard::from_env` (`policy.rs:272`), `POLICY_VARS` (`app.rs:472`) |

## 5. Agentes abertos pelo MCP

| Regra | Onde |
|---|---|
| As ferramentas de agentes só enxergam e controlam painéis **abertos por elas**. Terminais que você abriu à mão ficam de fora | `agents.rs:3-4`, `Origin::Agent` (`agents.rs:54`, `79`) |
| `permission_mode` aceito: `default`, `acceptEdits` e `plan`. **`bypassPermissions`, `auto` e `dontAsk` são recusados** | `agent_mode` (`agents.rs:90`) |
| No máximo **16 painéis**. Pedir mais agentes que os lugares livres dá erro | `MAX_PANES` (`app.rs:19`), `agents.rs:117` |
| Tudo é validado antes de abrir qualquer painel, para que um erro no 4º agente não deixe 3 abertos pela metade | `agents.rs:125-126` |
| `task` vazia ou pasta inexistente são recusadas | `agents.rs:129-135` |
| `wait_for_agents` espera no máximo 60 s por chamada (padrão 50) | `DEFAULT_WAIT`, `MAX_WAIT` (`agents.rs:17-18`) |
| Os painéis não herdam as variáveis de sessão de um Claude que abriu o Colmeia. Sem isso, o `--resume` quebraria e os painéis ficariam ligados à sessão de quem abriu o app | `CLAUDE_SESSION_VARS` (`app.rs:430`) |

## 6. Orquestrador de playbook (botões da seção Operação)

**Impostas pelo app:**

| Regra | Onde |
|---|---|
| **Sem acesso direto:** `Bash`, `PowerShell`, `Edit`, `Write`, `NotebookEdit`, `WebFetch` e `WebSearch` negados; modo `dontAsk` | `hook_cli::orchestrator_settings_json` (`hook_cli.rs:170`) |
| Só as ferramentas do Colmeia ficam liberadas: `k8s_*`, `azure_audit`, `save_investigation` e as de agentes | `ORCHESTRATOR_TOOLS` (`hook_cli.rs:155`) |
| **Relatório da investigação** (`save_investigation`): o orquestrador manda os dados estruturados; o Colmeia grava `investigacao-<alvo>-<contexto>.md`/`.pdf` em `colmeia-relatorios/` da pasta atual (nome pelo `slug`, nunca um caminho do modelo; sem opção `dir`), cópia datada em `historico/`, e anexa a auditoria inteira lida do próprio histórico. Severidade, status e alvo são conferidos; no máximo 60 problemas, 40 evidências por problema e 20 000 caracteres por texto; o HTML escapa tudo | `report::save_investigation`, `Investigation::check` (`report.rs`) |
| Só o MCP do Colmeia (`--mcp-config` + `--strict-mcp-config`) | `hook_cli::mcp_config_json` (`hook_cli.rs:184`) |
| O MCP dele leva a marca `COLMEIA_ORQUESTRADOR=1` e um id próprio (`COLMEIA_ORQUESTRADOR_ID`) | `app.rs:239-240`, `mcp.rs:95-96` |
| **Todo agente que ele abre** usa obrigatoriamente o perfil **leitura** e fica preso a um `kube_context` ou a uma `azure_subscription`, senão é recusado | `orchestrator_profile` (`agents.rs:103`) |
| **Teto de agentes por playbook** (desde 2026-10-17): Auditar 4, Incidente 4, Comparar 3, Certificados 1, Azure 3, no total da execução. O teto fica no app, ligado ao id do orquestrador; o MCP só informa o id. Pedido acima do teto é recusado antes de abrir qualquer painel e não gasta o teto. Orquestrador retomado de sessão não abre agentes | `Playbook::max_agents` (`playbooks.rs:51`), `reserve_agents` (`app.rs:129`), `agents.rs:186` |
| Antes de abrir, o contexto (e o 2º, na comparação) precisa existir no kubeconfig; comparar um contexto com ele mesmo é recusado. No **Auditar Azure**, a assinatura padrão do `az` é conferida (login vencido aparece aqui) e não há cluster | `run_playbook` (`lib.rs:135`) |
| O sintoma do incidente é cortado em 2000 caracteres | `MAX_SYMPTOM` (`playbooks.rs:20`) |

**Escritas no prompt** (`playbooks::RULES`, `playbooks.rs:70`). Valem para os 4 playbooks de cluster; o do Azure tem as mesmas com o `az` no lugar do kubectl (`AZURE_RULES`, `playbooks.rs:83`), parando quando `azure_audit` volta com erros (pedir `az login`) e recomendando a mudança no Terraform/Bicep quando o recurso vem de IaC:

| Regra |
|---|
| Tudo é somente leitura. O orquestrador só usa as ferramentas do Colmeia |
| Se `k8s_audit`/`k8s_compare` der erro ou voltar com a lista `erros` preenchida (token vencido, `Forbidden`): **parar**, não abrir agentes, mostrar os erros e pedir para renovar o acesso. Falta de achados numa leitura incompleta não significa cluster saudável |
| **No máximo 4 agentes** no total (`MAX_AGENTS`, `playbooks.rs:24`). O número de cada playbook no prompt é o mesmo que o app impõe (teste `prompt_diz_o_mesmo_teto_que_o_app_impoe`) |
| Todo agente com `kube_context` e `profile "leitura"` |
| Depois de abrir os agentes: `wait_for_agents` até `settled=true`, depois `read_agent_result` de cada um |
| Agente em `needs_you`: avisar o usuário e não responder por ele |
| Cada causa marcada como **confirmada** (com evidência de comando) ou **hipótese** |
| Recomendar o comando de correção **sem executar** |
| Recurso gerenciado por **Argo CD ou Flux**: recomendar a mudança no **Git**, porque alterar direto no cluster é desfeito na sincronização |

**Por playbook:**

| Playbook | Regras próprias | Onde |
|---|---|---|
| **Auditar** | sem P0 nem P1, nenhum agente; agrupar achados pela causa; até 4 agentes, um por grupo; prioridade: o que derruba o serviço → segurança → resto | `playbooks.rs:101` |
| **Incidente** | até 4 agentes, uma hipótese cada (pods/eventos, rede, recursos/nós, mudanças recentes); auditoria rápida sem salvar | `playbooks.rs:113` |
| **Comparar** | `k8s_compare` + auditoria nos dois lados; até 3 agentes para explicar o impacto das diferenças | `playbooks.rs:126` |
| **Certificados** | 1 agente lista os Ingress com TLS; o conteúdo de Secrets não pode ser lido | `playbooks.rs:138` |
| **Azure** | `azure_audit` na assinatura padrão; sem P0 nem P1, nenhum agente; até 3 agentes (exposição à Internet primeiro), cada um confirma o achado, descobre o que usa o recurso e quem mudou (activity log) e diz o que pode quebrar ao corrigir. No fim, **relatório completo, não resumo**: `save_investigation` com tudo o que os agentes trouxeram (evidências copiadas sem resumir), e a resposta repete o conteúdo completo com os caminhos | `playbooks.rs:146` |

## 7. Auditoria de Kubernetes (`k8s_audit` e `colmeia-cli auditar`)

| Regra | Onde |
|---|---|
| Verificações: `pods`, `recursos`, `seguranca`, `rede`, `trafego`, `monitoracao`, `disponibilidade`, `certificados`, `eventos`, `armazenamento`, `escala`, `jobs`, `rbac`, `gitops` | `k8s::CHECKS` (`k8s.rs:70`) |
| **Cada achado tem uma regra fixa** (`pods.oomkilled`, `disponibilidade.replicas`...). A comparação entre rodadas usa regra + recurso; mudar o título não vira "resolvido + novo". Relatório antigo sem regra é comparado pela identidade antiga | `Finding::key` (`k8s.rs:55`), `report::diff` (`report.rs:37`) |
| **Recurso estável:** pod aparece pelo workload dono; pod de Job de CronJob, pelo CronJob (o nome do Job muda a cada execução) | `pod_owner_label` (`k8s.rs:716`) |
| **Recurso opcional sem permissão** (Traefik, ServiceMonitor/PodMonitor, KEDA, cert-manager, PVs, RBAC, Argo CD, Flux): só as verificações que dependem dele saem como **parciais** e ficam fora da comparação; a rodada continua válida. CRD que o cluster não tem vira nota "não se aplica" | `OPTIONAL` (`k8s.rs:106`), `partial_checks` (`k8s.rs:283`) |
| Namespaces de sistema (`kube-*`, `cattle-*`, `calico-system`, `tigera-operator`, `gatekeeper-system`) ficam fora das verificações de boas práticas, a não ser com `--incluir-sistema` | `k8s::is_system_ns` (`k8s.rs:195`) |
| **Exemplos de P0:** nó não pronto, nenhuma réplica disponível, volume perdido, certificado vencido ou vencendo em menos de 14 dias | `k8s.rs:820`, `1116`, `1352`, `1169` |
| Certificados: < 14 dias → P0, < 30 → P1, < 60 → P2 | `k8s.rs:1169-1171` |
| **GitOps:** app do Argo CD degradado/faltando, com `*Error` nas condições ou última sincronização `Failed`/`Error` → P1; fora de sincronia → P1 com sync automático, P2 sem; mesma revisão sincronizada 3 vezes ou mais em 24 h (histórico do app) → P2, sinal de mudança manual desfeita pelo selfHeal. Flux: `Ready=False` → P1; `spec.suspend` → P2 (e não é cobrado também como não pronto) | `check_gitops`, `REVERTS_PER_DAY` (`k8s.rs`) |
| Credencial escrita no próprio spec do pod vira achado: variável de ambiente com nome de credencial (`password`, `token`, `secret`, `jwt`...) e valor literal, ou senha no `command`/`args`. O valor nunca sai no relatório, só o nome e o lugar | `plaintext_credentials`, `CREDENTIAL_WORDS` (`k8s.rs:618-641`) |
| **Código de saída do CLI:** 0 sem P0/P1 · 1 há P1 · 2 há P0 · 3 erro, **inclusive leitura que falhou e aviso que não saiu** | `cli::exit_code` (`cli.rs:147`), `ERROR` (`cli.rs:17`) |
| **Rodada incompleta** (leitura que falhou) é marcada como tal no terminal, no `.md` e no PDF, e não entra no histórico nem na comparação | `report.rs:171`, `201`, `380` |
| O kubectl (e o `az`) roda sempre como programa com argumentos separados, **nunca por shell**, para que um nome de contexto vindo do MCP não vire comando | `kube.rs:4-5` |
| Limites do kubectl: 45 s por chamada e no máximo 128 MB de saída | `TIMEOUT`, `MAX_OUTPUT` (`kube.rs:17-20`) |
| O MCP devolve no máximo 150 achados ao modelo; o relatório salvo tem todos | `MAX_FINDINGS_RETURNED` (`mcp.rs:115`) |

## 7b. Auditoria do Azure (`azure_audit` e `colmeia-cli auditar-azure`)

| Regra | Onde |
|---|---|
| Verificações: `discos`, `ips`, `nsg`, `postgres`, `storage`, `keyvault`, `custos` | `azure::CHECKS` (`azure.rs:23`) |
| **Só leitura:** `az account list` e `az rest --method get` em URLs montadas pelo Colmeia, com versão de API fixa. Nenhum `listKeys`: chaves, senhas e connection strings nunca são pedidas | `source_for` (`azure.rs:32`), `get_all` (`azure.rs:112`) |
| A resposta do `az rest` é lida por `--output-file` (arquivo temporário privado, apagado depois), não pelo stdout: no Windows o `az` escreve o stdout em cp1252, e uma tag com acento quebrava o JSON | `get_all` (`azure.rs:112`), `avisos::TempBody` |
| A assinatura pedida é conferida contra `az account list`, e só um GUID entra na URL; `nextLink` só é seguido se for do `management.azure.com` | `azure::subscription`, `get_all` |
| Nome de servidor e grupo vindos do Azure só viram URL com caracteres seguros | `safe_segment` |
| Login vencido em todas as leituras vira um erro só ("rode `az login`") e nada é gravado | `azure::audit`, `login_expired` |
| **Key Vault:** segredos e chaves pelo plano de gerenciamento (ARM), que devolve nome e atributos, **nunca o valor**. Vencido → P1; < 14 dias → P1; < 30 → P2 (mesma regra `keyvault.vencendo`, para a identidade não mudar quando a data se aproxima). Certificado conta uma vez (o segredo e a chave dele têm o mesmo nome). Cofre sem `enablePurgeProtection` → P2 | `collect_vault_items`, `check_keyvault` |
| **Custos: o único POST da auditoria.** A consulta do Cost Management só existe como POST, mas só lê. A URL (`/subscriptions/<id>/providers/Microsoft.CostManagement/query`) e o corpo são montados pelo Colmeia; os **agentes continuam sem POST** (seção 3b) | `cost_query`, `cost_body` |
| Custos: grupo com projeção ≥ 30% acima do mês passado (a partir do dia 5 e de 50 na moeda da conta) → P2; reserva com uso < 80% em 30 dias → P2; reserva vencendo sem renovação → P2 (< 7 dias: P1); discos e IPs sem uso ganham o custo dos últimos 30 dias na evidência. Reservas sem permissão viram nota, não parcial | `check_costs`, `annotate_idle_cost`, `COST_GROWTH`, `MIN_RESERVATION_USE` |
| **Login só leitura:** com `colmeia-cli azure-leitura login`, a auditoria e os painéis do Azure usam a pasta de login do Colmeia (`AZURE_CONFIG_DIR`), não a do usuário. O `status` lê os papéis da identidade na assinatura (id tirado do token, que nunca é mostrado) e reprova qualquer ação que não termine em `/read` (ou `readMetadata/action`, que só lê atributos), inclusive ações de dados. Na prática, só o papel **Reader** passa: até o "Key Vault Reader" cria regras de alerta e chamados de suporte | `Az`, `reader_login`, `reader_status`, `beyond_read` (`azure.rs`), `App::spawn` (`app.rs`) |

## 7c. Avisos (`--avisar`)

| Regra | Onde |
|---|---|
| Por padrão só avisa **P0/P1 novo ou que piorou** desde a rodada anterior, ou auditoria incompleta (na primeira rodada, qualquer P0/P1). `--avisar-quando sempre` avisa toda rodada | `avisos::reason` (`avisos.rs:155`) |
| A configuração (`COLMEIA_TEAMS_WEBHOOK`, `COLMEIA_SMTP_*`, `COLMEIA_EMAIL_*`) é conferida **antes** da auditoria; webhook precisa de `https://`, e-mail exige TLS (fora de `localhost`) | `Config::check` |
| URL do webhook e senha do SMTP chegam ao `curl` pela entrada padrão (`--config -`), nunca pela linha de comando; valor com quebra de linha é recusado | `run_curl` (`avisos.rs:288`), `curl_line` (`avisos.rs:253`) |
| A mensagem leva resumo, até 10 P0/P1 e o caminho do relatório; evidências ficam só no relatório | `avisos::message` |
| Aviso que não saiu: `AVISO POR ... FALHOU` no stderr e código 3 | `cli::finish` |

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
