# F10: Colmeia focado em infra e Kubernetes

- **Data:** 2026-10-16
- **Status:** concluído (escopo 1–5 aprovado). Validado no Windows contra o cluster local; HML real e Linux pendentes
- **Arquivos tocados:** novos `src-tauri/src/{playbooks,cli}.rs`, `src-tauri/src/bin/colmeia-cli.rs`, `excalidraw/{gerar_03_playbooks.py,03-playbooks.excalidraw}`; alterados `src-tauri/src/{agents,app,hook_cli,k8s,lib,mcp,paths,policy,session}.rs`, `src-tauri/src/main.rs`, `src-tauri/{tauri.conf.json,Cargo.toml}` (`default-run`), `index.html`, `src/{app,workspace,icons}.ts`, `src/styles.css`, `README.md`, `docs/{DEVOPS,ROADMAP-DEVOPS,ARQUITETURA}.md`

## Objetivo
Pedido do usuário: "implemente para ser focado em infra e kubernetes". Abrir
o app e operar um cluster (auditar, investigar, comparar) com um clique e
seguro por padrão.

Escopo aprovado (2026-10-16): 1) identidade e tela inicial voltadas a
Kubernetes; 2) playbooks (Auditar cluster, Investigar incidente, Comparar
ambientes, Certificados); 3) agente do MCP sem modo explícito nasce em
`default`, não em `auto`; 4) `colmeia auditar` / `colmeia comparar` para
agendar, com código de saída pela gravidade; 5) verificações novas (eventos
Warning, PVC pendente, HPA no máximo, Jobs/CronJobs falhando, nó sem folga).
Fora: Teams/e-mail e Azure (decisão do usuário).

## Plano executado
1. **Seguro por padrão (item 3):** `agents::agent_mode`: sem `permission_mode` → `default`; `auto`, `bypassPermissions` e `dontAsk` recusados vindos do MCP.
2. **Verificações novas (item 5)** em `k8s.rs`: `eventos`, `armazenamento`, `escala`, `jobs` e "nó sem folga" dentro de `recursos`. Defeitos plantados no cluster local (`defeitos2.yaml`: PVC com StorageClass inexistente, HPA com máximo 1, CronJob que sempre falha, Deployment pedindo 100Gi).
3. **Linha de comando (item 4):** `cli.rs` (`auditar`, `comparar`, ajuda, código de saída) e `main.rs`; no Windows, o executável de console `colmeia-cli.exe` (problema 7).
4. **Playbooks (item 2):** `playbooks.rs` (prompt de cada um), comando `run_playbook`, seção "Operação" na barra lateral, formulários de sintoma e de 2º contexto.
5. **Desenho mudado no meio:** o plano previa o orquestrador preso ao contexto. Ao escrever, ficou claro que (a) o KUBECONFIG fixo impediria o "Comparar" de ler o 2º cluster e (b) se ele pudesse rodar `kubectl`, regras amplas dos settings do usuário valeriam para ele. Novo desenho: o orquestrador **não acessa o cluster direto** (Bash, PowerShell, edição e web negados; `dontAsk`; `--mcp-config` + `--strict-mcp-config` só com o Colmeia) e os agentes que ele abre são **forçados** a perfil leitura e a ter contexto (marca `COLMEIA_ORQUESTRADOR` no ambiente do `colmeia mcp` dele → `caller` na requisição → `agents::orchestrator_profile`).
6. **Identidade (item 1):** descrição no `tauri.conf.json`/`Cargo.toml`, "Sobre", README, Cluster no topo da barra lateral, tela inicial com o cluster e os playbooks.
7. **Validação real** com Claude real (playbooks Auditar e Incidente), CLI, UI Automation, build de release.

## Problemas encontrados

### 1. Perfil leitura negava comandos de leitura legítimos (achado no 1º playbook real)
- **Sintoma:** no playbook "Auditar cluster", agentes relataram "o kubectl describe filtrado por Select-String foi bloqueado" e um deles "não conseguiu rodar nenhum kubectl". O registro de auditoria mostrou 6 comandos só de leitura com decisão "regras do Claude Code" e **não executados** (o `dontAsk` nega o que a guarda não aprova). Exemplos reais:
  - `kubectl ... describe cronjob/backup; "=====YAML"; kubectl ... get cronjob backup -o yaml`
  - `kubectl describe pod g | Select-String -Pattern "Limits|Requests|memory"`
- **Causa raiz:** `only_reads` (o caminho de **aprovação** da guarda) (a) dividia o comando em `;`/`|` **sem respeitar aspas** — o `|` dentro do padrão do Select-String virava um "comando" `Requests` desconhecido; (b) não reconhecia linhas que são só texto (`"=====YAML"` no PowerShell, `echo =====YAML`), que os agentes usam para separar saídas.
- **Como cheguei nela:** registro de auditoria (`entrada` completa + `guarda.decisao` + ausência de PostToolUse) para cada comando negado.
- **Solução:** `split_unquoted` (separadores só fora de aspas; aspa aberta → não aprova) e `is_text_literal` (string pura, `echo`/`Write-Output` de texto); filtros do PowerShell inofensivos (`Select-Object`, `ConvertFrom-Json`...). O caminho de **negação** continua sem respeitar aspas, de propósito (lá a desconfiança é o certo).
- **Prevenção:** teste `leitura_aprova_comandos_reais_com_aspas_e_separadores` com os comandos reais; `aspas_nao_escondem_escrita_nem_comando_desconhecido` garante que separador de texto não esconde `kubectl delete`. Revalidado no 2º playbook real: **25 aprovados e executados**, 4 não executados (3 com laço/variável, de propósito; 1 do problema 2).

### 2. Falso positivo: anotação `deployment\.kubernetes\.io` tratada como a pasta `.kube`
- **Sintoma:** `kubectl get rs -o custom-columns=...annotations.deployment\.kubernetes\.io/revision` negado com "a pasta .kube tem as credenciais...".
- **Causa raiz:** a guarda trocava `\` por `/` e procurava `/.kube` como **substring**; `deployment/.kubernetes` contém `/.kube`.
- **Solução:** comparar o **segmento** do caminho inteiro com `.kube` (`split(['/', '\\'])`). Teste `anotacao_com_kubernetes_io_nao_e_a_pasta_kube` (e os casos de `~/.kube/config`, `C:\Users\u\.KUBE\config` continuam negados).

### 3. Laços e variáveis continuam negados no perfil leitura (decisão, não defeito)
- `foreach ($d in ...) { kubectl rollout history deploy/$d }` e `for d in ...; do ...; done`: a guarda não aprova comando com `$` (uma variável pode esconder qualquer coisa). Em vez de afrouxar, o texto de sistema do perfil leitura agora diz ao agente para escrever os comandos por extenso; os agentes se adaptaram e refizeram um por um.

### 4. "claude.exe órfãos" depois de fechar o app (investigado: não ocorre)
- Logo após fechar a instância de teste, 4 `claude.exe` dela ainda existiam; 5 s depois, zero. O app sai antes de os processos dos painéis terminarem (1 s de graça + `TerminateProcess`, desenho da F8). Medido de novo no 2º fechamento: 0 restantes.

### 5. No Windows, `colmeia auditar` no terminal não mostrava nada nem devolvia o código de saída
- **Sintoma:** com o executável de **release**, `& colmeia.exe auditar ...` no PowerShell voltou em **17 ms** (a auditoria leva ~1 s), sem resumo e com `$LASTEXITCODE` vazio; no cmd, `errorlevel=0`. No debug funcionava.
- **Causa raiz:** o release é compilado como app de janela (`windows_subsystem = "windows"`, para não abrir console ao clicar no ícone). cmd e PowerShell não esperam apps de janela nem recebem o código de saída deles. O `AttachConsole` que eu tinha posto não resolve: o shell já seguiu.
- **Como cheguei nela:** `Start-Process -Wait -PassThru -RedirectStandardOutput` no mesmo executável: `ExitCode=1` e o resumo certo no arquivo; ou seja, o processo funciona e só o shell não espera. O debug é de console, por isso funcionava.
- **Solução:** segundo executável **de console**, `colmeia-cli.exe` (`src-tauri/src/bin/colmeia-cli.rs`, mesmo código da CLI, 714 KB), o padrão do Windows para isso (como o `devenv.com`). `default-run = "colmeia"` no Cargo. O `tauri build` gera os dois e o instalador NSIS instala os dois (`File /oname=colmeia-cli.exe` no `installer.nsi`, removido na desinstalação). O `AttachConsole` saiu (só embaralharia a saída depois do prompt). Ajuda e `docs/DEVOPS.md` apontam o `colmeia-cli` no Windows; no Linux o `colmeia` é de console e serve.
- **Prevenção:** testes da CLI no executável de release (tabela abaixo, item 10).

### 6. Um achado novo por minuto: eventos das execuções de CronJob
- **Sintoma:** `colmeia auditar --verificacoes eventos` com 25 P2, 15 deles `Evento BackoffLimitExceeded · Job colmeia-teste/backup-29869531`, `-532`, ... `-544`.
- **Causa raiz:** o agrupamento de eventos só mapeava **Pod → workload**; eventos de **Job** ficavam pelo nome do Job, e cada execução de um CronJob cria um Job de nome novo. Mesma classe do problema 1 da F9 (identidade instável), agora para Jobs: além do ruído, a comparação entre rodadas acusaria tudo como novo/resolvido.
- **Solução:** `job_label`: Job (e Pod de Job) → CronJob dono pelo `ownerReferences`; se o Job já foi apagado pelo limite de histórico, pelo nome `<cronjob>-<minuto>` (sufixo de 8+ dígitos). Job avulso continua pelo nome.
- **Prevenção:** teste `eventos_de_execucoes_de_cronjob_viram_um_achado_do_cronjob`. Revalidado no cluster: 22 → **4** achados de eventos, todos com dono estável (`CronJob colmeia-teste/backup`, `Deployment .../gigante`, `.../quebra`, `PersistentVolumeClaim .../dados`).

### 7. Print da tela pegou outra janela
- Com `-NoFocus`, o print copia a área da janela de teste na tela; uma janela do usuário estava na frente. O resultado do orquestrador foi lido da transcrição da sessão dele (pasta de projeto `C--Users-crist`, porque ele roda na pasta pessoal), não do print.

## Testes feitos
| # | O que testa | Como | Resultado |
|---|---|---|---|
| 1 | Unitários novos: modo padrão dos agentes; regra do orquestrador; eventos, PVC, HPA, CronJob/Job, nó sem folga; argumentos e código de saída da CLI; prompts dos playbooks (contexto, perfil leitura, regras, corte do sintoma); settings do orquestrador; comandos reais com aspas; `.kubernetes.io` | `cargo test --workspace` | ✅ **85** (backend 61, core 17, `pty_windows` 5, `trust_fixture` 2) |
| 2 | Verificações novas no cluster real | `colmeia auditar` | ✅ HPA no máximo, FailedScheduling (`gigante`), última execução do CronJob falhou; PVC pendente depois de 5 min |
| 3 | CLI: códigos de saída | debug, cluster real | ✅ 2 com P0; 3 sem contexto (com ajuda); 3 contexto inexistente; comparar igual → 0 |
| 4 | **Playbook Auditar, Claude real** | UI Automation (clique) + `list_agents` | ✅ orquestrador rodou `k8s_audit`, abriu 4 agentes **leitura/dontAsk** (2 P0, 2 P1), todos concluíram em 140 s; relatório em `colmeia-relatorios/` |
| 5 | **Playbook Incidente, Claude real** ("backup parou e o gigante não sobe") | UI Automation | ✅ 4 agentes de hipótese, leitura; diagnóstico correto das duas causas, hipóteses descartadas com evidência, comandos sugeridos sem executar |
| 6 | Correção do problema 1 | registro de auditoria antes/depois | ✅ de 6 leituras negadas para 0 negadas por aspas/separadores |
| 7 | Tela inicial e seção Operação | print | ✅ |
| 8 | Fechar o app com agentes: nenhum processo sobra | contagem de `claude.exe` da instância | ✅ 0 |
| 9 | Frontend | `npm run build` | ✅ chunks 340 kB / 556 kB |
| 10 | Release: CLI no Windows | `colmeia-cli.exe` de release no PowerShell (direto e capturado) e no cmd | ✅ resumo + código 1; capturado; `errorlevel=3` para contexto inexistente; ajuda sem argumentos (0); subcomando errado (3) |
| 11 | Instalador inclui o `colmeia-cli.exe` | `tauri build --bundles nsis` + `installer.nsi` | ✅ instala e desinstala; instalador 1,84 MiB |
| 12 | Tamanho de release | `tauri build --no-bundle` | ✅ `colmeia.exe` 4,15 MB (F9: 4,09 MB; meta ~5 MB) + `colmeia-cli.exe` 0,68 MB |

**Não coberto:** Linux (nada compilado aqui); e2e WebDriver; HML real; playbooks "Comparar ambientes" e "Certificados" com Claude real (há um só contexto e nenhum cert-manager no cluster local; os prompts têm teste unitário e usam as mesmas ferramentas já validadas).

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Orquestrador preso ao contexto, com `--allowedTools` para o MCP | ❌ | KUBECONFIG fixo quebra o "Comparar"; e com `kubectl` liberado, regras amplas dos settings do usuário valeriam para ele |
| Orquestrador sem acesso direto, só MCP, agentes forçados a leitura | ✅ | Menor privilégio; a regra vale no app, não no prompt |
| Liberar `spawn_agents` no allow do perfil leitura para todos | ❌ | Um agente de leitura poderia abrir outros agentes em outros perfis |
| Guarda aprovar comandos com variável/laço | ❌ | Variável pode esconder qualquer comando; o agente é orientado a escrever por extenso |
| Respeitar aspas também no caminho de negação | ❌ | Lá a desconfiança é o certo: `echo "kubectl delete x"` continua negado |
| Aviso por Teams no agendamento | ⏸ | Fora do escopo aprovado |

## Estado final
Ver `docs/DEVOPS.md` (playbooks, linha de comando e agendamento, verificações).
Diagrama: `excalidraw/03-playbooks.excalidraw`.
No cluster local foram acrescentados (`defeitos2.yaml`): PVC `dados`, HPA `correto`, CronJob `backup`, Deployment `gigante`. Somem com `kubectl --context rancher-desktop delete ns colmeia-teste`.

## Pendências
- [ ] Linux: `cargo test --workspace` e `scripts/e2e-webdriver.sh`.
- [ ] HML real com usuário somente leitura; playbooks Comparar e Certificados com dois contextos reais.
- [ ] Aviso por Teams/e-mail da auditoria agendada; Azure.
- [ ] Atenção do usuário: o playbook apontou `OneDrive/Documentos/app-manager-prod-key.pem` na pasta pessoal (alerta de credenciais).
