# Colmeia para DevOps: agentes em clusters, com proteção

Implementado em 2026-10-16: segurança e auditoria na
[F9](worklog/2026-10-16-f9-devops-seguranca-e-auditoria.md); playbooks, linha
de comando para agendar e verificações novas na
[F10](worklog/2026-10-16-f10-foco-infra-kubernetes.md).

## Em uma frase

Cada painel (shell ou Claude) pode ficar **preso a um contexto do
Kubernetes**: recebe um KUBECONFIG só com aquele contexto, uma etiqueta
PROD/HML/DEV na aba e, se for Claude, regras que bloqueiam ou pedem
aprovação para o que altera o cluster. Tudo o que os agentes fazem fica num
registro de auditoria.

## Ambientes e perfis

| Ambiente | Cor | Perfil padrão | Perfis permitidos |
|---|---|---|---|
| **PROD** | vermelho | leitura | **só leitura** (pedir outro é recusado com mensagem) |
| **HML** | verde | aprovação | leitura, aprovação, livre |
| **DEV** | azul | livre | leitura, aprovação, livre |

O ambiente vem do nome do contexto (`prod`/`prd` → PROD; `hml`, `homolog`,
`stg`, `qa` → HML; `dev`, `local`, `kind`, `rancher-desktop` → DEV). **Nome
desconhecido conta como PROD.** Você pode reclassificar na barra lateral
(Cluster → Ambiente); a escolha fica em `%APPDATA%\Colmeia\ambientes.json`
(Linux: `~/.local/share/colmeia/ambientes.json`). O MCP não tem ferramenta
para reclassificar: um agente não consegue rebaixar a PROD.

| Perfil | Modo do Claude Code | O que acontece |
|---|---|---|
| **leitura** | `dontAsk` | Roda só leitura (`kubectl get/describe/logs/top/...`, `helm list/status/get`, leitura de arquivos). Qualquer outra coisa é **negada sem perguntar**; o agente nunca fica parado esperando. |
| **aprovação** | `default` (manual) | Leitura livre; o que altera o cluster **pede a sua aprovação** (o painel fica "precisa de você"). |
| **livre** | o pedido, ou `default` | Sem restrição de comandos; continua preso ao contexto. |

Em todos os perfis, ficam bloqueados: `--context` de outro cluster,
`--kubeconfig`, `--server`, `--token`, `--as`, `kubectl config use-context`
(e afins), mudar `KUBECONFIG` e ler a pasta `~/.kube`.

Painel preso a um cluster **nunca** abre sem modo de permissão explícito:
desde a v2.1.283 o padrão de sessões interativas do Claude Code é `auto`, em
que um classificador decide no seu lugar.

## As três camadas (e o que cada uma não garante)

1. **Regras do Claude Code** (`permissions.allow/ask/deny` no arquivo passado
   com `--settings`). Pegam `a && kubectl delete`, `$(...)`, subshell; não
   pegam `sh -c '...'` nem o caminho completo do programa.
2. **Guarda do Colmeia** (`colmeia hook`, no PreToolUse). Lê o texto inteiro
   do comando, inclusive `sh -c`, `/usr/bin/kubectl`, `xargs kubectl`, Bash e
   PowerShell. Não pega um script que chame a API do Kubernetes direto
   (Python, curl com token).
3. **Usuário somente leitura no cluster** (RBAC). É a única garantia contra
   um agente decidido: o API Server recusa a escrita, venha de onde vier.
   **Para a PROD, use esta camada.** Ver abaixo.

O KUBECONFIG próprio de cada painel (`kubectl config view --minify --flatten`)
evita acidentes como um `use-context` que mudaria o cluster de todos. Ele
embute o token do contexto e fica na pasta de execução do Colmeia (privada);
é apagado quando o painel fecha e quando o app fecha.

## Usuário somente leitura (recomendado para PROD)

```bash
# 1. Uma vez por cluster, com um usuário administrador:
kubectl --context aks-prod-admin apply -f docs/k8s/colmeia-leitura.yaml

# 2. Token curto (8 h) e um contexto só de leitura no seu kubeconfig:
TOKEN=$(kubectl --context aks-prod-admin -n colmeia create token colmeia-leitura --duration=8h)
kubectl config set-credentials colmeia-leitura-prod --token="$TOKEN"
kubectl config set-context aks-prod-leitura --cluster=<nome do cluster no kubeconfig> --user=colmeia-leitura-prod

# 3. Conferir:
kubectl --context aks-prod-leitura auth can-i delete pods -A   # no
kubectl --context aks-prod-leitura auth can-i get secrets -A   # no
```

No Colmeia, escolha `aks-prod-leitura` (o nome tem "prod": já entra
como PROD). O YAML também dá leitura nos objetos do Argo CD e do Flux (para a
origem GitOps dos achados). Validado num cluster local e num HML real: com esse usuário, `scale` e listar
Secrets dão `Forbidden`, e a auditoria completa roda sem erro de permissão.

## Na interface

- **Cluster** (barra lateral): escolha o contexto; os terminais novos (Shell
  e Claude) nascem presos a ele. Ambiente e perfil aparecem embaixo.
  "Nenhum" volta ao comportamento antigo.
- **Aba e lista de agentes:** etiqueta PROD/HML/DEV e um traço da cor do
  ambiente.
- **Ícone de registro** (ao lado de "Cluster"): abre a pasta do registro de
  auditoria.
- **Alerta de credenciais:** se a pasta de um Claude tiver arquivos com cara
  de chave ou senha (`*.pem`, `*.key`, `id_rsa`, `.env`, `kubeconfig`,
  `*-key`, `client_secret.json`...), aparece um aviso amarelo. Só o nome é
  olhado, nunca o conteúdo, até 3 níveis de pasta.
- **Tela inicial:** com o grid vazio, mostra o cluster escolhido e atalhos
  para "Auditar cluster", "Investigar incidente" e "Novo terminal".

## Playbooks (seção "Operação")

Um clique abre um Claude **orquestrador** com o trabalho inteiro descrito,
sobre o cluster escolhido em "Cluster":

| Playbook | O que o orquestrador faz |
|---|---|
| **Auditar cluster** | `k8s_audit` (salva o relatório e compara com a rodada anterior) → agrupa os P0/P1 por causa e abre até 4 agentes, um por grupo (sem P0/P1, nenhum) → resumo priorizado, causa confirmada ou hipótese |
| **Investigar incidente** | pede o sintoma; quadro geral com `k8s_audit` → até 4 agentes, uma hipótese por agente (pods/eventos, rede, recursos/nós, mudanças recentes) → causa provável, evidências, hipóteses descartadas |
| **Comparar ambientes** | pede o 2º contexto; `k8s_compare` + `k8s_audit` nos dois → agentes para as diferenças relevantes → tabela diferença/risco/recomendação |
| **Certificados** | `k8s_audit` de certificados e rede → 1 agente lista os Ingress com TLS fora do cert-manager |

Regras comuns no prompt (`playbooks::RULES`): leitura com `erros` ou ferramenta
com erro → para e pede para renovar o acesso; causa marcada como confirmada ou
hipótese; correção só recomendada; recurso do Argo CD/Flux → correção no Git.

**Teto de agentes, imposto pelo app** (desde 2026-10-17; antes valia só pelo
prompt): Auditar 4, Investigar incidente 4, Comparar 3, Certificados 1, no
total da execução. Cada orquestrador recebe um id
(`COLMEIA_ORQUESTRADOR_ID`); o teto fica guardado no app e o `spawn_agents`
recusa o que passar dele, antes de abrir qualquer painel. Um orquestrador
retomado de uma sessão anterior não abre agentes (rode o playbook de novo).

**Segurança do orquestrador (imposta pelo app, não pelo prompt):**
- ele **não acessa o cluster direto**: Bash, PowerShell, edição de arquivos e
  web são negados nas regras dele (modo `dontAsk`); só lê arquivos e usa o
  MCP do Colmeia (passado com `--mcp-config --strict-mcp-config`, sem
  depender do "Conectar");
- todo agente que ele abrir é **obrigatoriamente perfil leitura e preso a um
  contexto ou a uma assinatura do Azure**: o `colmeia mcp` dele leva a marca
  `COLMEIA_ORQUESTRADOR`, e o app recusa outro perfil ou agente sem
  `kube_context`/`azure_subscription`;
- ele roda na pasta do projeto ativo (ou na pasta pessoal): é lá que ficam
  os relatórios (`colmeia-relatorios/`) e é essa pasta que o alerta de
  credenciais varre.

Os agentes dos playbooks são de leitura: o resultado é diagnóstico e
comandos **sugeridos**; aplicar a correção é com você.

**Auditar Azure** (desde 2026-10-17, F14) funciona sem cluster: usa a
assinatura padrão do `az login`, roda `azure_audit` e abre até 3 agentes
presos a ela. Nesses painéis a guarda só aprova `az <grupo> list/show`,
`az account show`, `az version` e `az rest` GET, sempre com `--subscription`
da assinatura; escrita, `invoke`/`run-command`, chaves, segredos, dados do
storage, outra assinatura, `--debug`/`--output-file` e `kubectl` são negados
(regras em [REGRAS.md](REGRAS.md), seção 3b). Os agentes usam o seu
`az login`: se a conta pode escrever, a guarda é a trava principal.
O resultado é um **relatório completo** em
`colmeia-relatorios/investigacao-azure-<assinatura>.md` e `.pdf`: cada
problema com causa, evidências (comando e saída), o que usa o recurso, quem
mudou, o risco da correção e a correção sugerida, mais a auditoria inteira
em anexo. O orquestrador grava pela ferramenta `save_investigation`.

## No MCP (para o Claude orquestrador)

| Ferramenta | O que faz |
|---|---|
| `spawn_agents` com `kube_context` e `profile` | Abre os agentes presos ao contexto (geral ou por agente). PROD com perfil diferente de leitura: erro. Aviso de credenciais no resultado. Sem `permission_mode`, o agente nasce em `default` (manual), nunca em `auto`. |
| `spawn_agents` com `azure_subscription` | Abre os agentes presos à assinatura (id ou nome, conferida no `az login`), sempre perfil leitura, sem cluster. Não junto com `kube_context`. |
| `k8s_contexts` | Contextos, ambiente e perfis permitidos. |
| `k8s_audit` | Auditoria **somente leitura** de um contexto (detalhes abaixo). Salva o relatório e compara com a rodada anterior. |
| `k8s_compare` | Compara dois contextos (ex.: PROD × HML). |
| `azure_audit` | Auditoria **somente leitura** da assinatura do Azure logada no `az` (ver "Auditoria do Azure"). |
| `save_investigation` | Grava o relatório completo de uma investigação (`investigacao-<alvo>-<contexto>.md`/`.pdf`), com a auditoria de base anexada a partir do histórico. Nome e pasta fixos. |

`k8s_audit`, `k8s_compare` e `azure_audit` rodam dentro do próprio
`colmeia mcp`: funcionam com o app fechado.

Exemplo de pedido:

```
Usando o Colmeia, rode k8s_audit no contexto aks-hml-admin. Depois abra um
agente por achado P0/P1 (kube_context aks-hml-admin, profile leitura) para
investigar a causa, e junte tudo num resumo priorizado.
```

## A auditoria

| Verificação | O que olha | Severidade típica |
|---|---|---|
| `pods` | CrashLoopBackOff, ImagePull, OOMKilled, Pending > 5 min, muitos reinícios; nós NotReady e com pressão | P0 nó fora; P1 pods |
| `recursos` | contêineres sem requests/limit de memória; **uso real (kubectl top) × request**: memória acima do request, request superdimensionado | P1 / P2 |
| `seguranca` | **credencial em texto puro** (env com nome de senha/token/chave e valor literal; senha em script de `command`/`args`, inclusive em variável do shell; o valor nunca é mostrado), privileged, capabilities perigosas, hostNetwork/PID/IPC, root, allowPrivilegeEscalation, hostPath, imagem `:latest`. Inclui CronJobs | P1 / P2 |
| `rede` | Service **sem pods** (o seletor não casa com nenhum pod; aponta quando há rótulo de mesmo nome com outro prefixo, ex.: `opster.io/*` → `opensearch.org/*`) ou **com pods não prontos**; Ingress para Service inexistente; namespaces sem NetworkPolicy | P1 / P2 |
| `trafego` | IngressRoute do **Traefik** (v2 e v3) apontando para Service inexistente ou sem pod pronto | P1 |
| `monitoracao` | ServiceMonitor/PodMonitor (Prometheus Operator) **sem alvo** (o seletor não casa com nada: a métrica e o alerta param) ou com porta que não existe no Service | P2 |
| `disponibilidade` | nenhuma réplica disponível, réplicas indisponíveis, réplica única, sem PDB, réplicas concentradas num nó, nó em cordon, cluster de um nó | P0 a P2 |
| `certificados` | `Certificate` do cert-manager: vencido ou vencendo (< 14 dias P0, < 30 P1, < 60 P2), não pronto | P0 a P2 |
| `eventos` | eventos Warning da última hora, agrupados por workload e motivo (FailedScheduling, FailedMount, Evicted... são P1) | P1 / P2 |
| `armazenamento` | PVC perdido (`Lost`) ou pendente há mais de 5 min; **PV** liberado (`Released`, disco ainda cobrado), com falha, ou disponível sem uso há mais de 7 dias | P0 a P2 |
| `escala` | HPA no máximo de réplicas; HPA que não consegue escalar (sem métrica); **KEDA**: ScaledObject com alvo inexistente, não pronto, pausado, ou disputando o workload com outro HPA | P1 / P2 |
| `jobs` | CronJob cuja última execução falhou, CronJob suspenso, Job avulso falho | P1 / P2 |
| `rbac` | **cluster-admin** dado a quem não é do sistema; papel curinga (`*` em `*`) em uso; permissão dada à ServiceAccount `default` | P1 / P2 |
| `gitops` | Argo CD: app degradado ou com recursos faltando, erro de comparação/sync, última sincronização falha (P1); fora de sincronia (P1 com sync automático, P2 sem); mesma revisão sincronizada 3+ vezes em 24 h, sinal de mudança manual desfeita pelo selfHeal (P2). Flux: Kustomization, HelmRelease, GitRepository ou HelmRepository não pronto (P1) ou suspenso (P2). Sem Argo CD nem Flux, "não se aplica"; sem permissão de leitura, parcial | P1 / P2 |

**Regra estável:** cada achado tem um `regra` (`pods.oomkilled`,
`disponibilidade.replicas`, `trafego.ingressroute-service-inexistente`...). A
comparação entre rodadas usa regra + recurso: reescrever o título não faz o
mesmo problema sair como "resolvido + novo", e 0 de 2 réplicas (P0) virando
1 de 2 (P1) sai como "melhorou". Relatórios gravados antes da regra são
comparados pela identidade antiga (verificação + título + recurso).

**Recurso sem permissão não invalida a rodada:** Traefik, ServiceMonitor,
KEDA, PVs e RBAC não fazem parte do papel `view`. Se o usuário de leitura não
puder lê-los, só as verificações que dependem deles saem como **parciais**
(no topo do relatório e em `parciais` no JSON), ficam fora da comparação e a
rodada continua valendo. A permissão está no `docs/k8s/colmeia-leitura.yaml`
(reaplicar no cluster). CRD que o cluster não tem (sem KEDA, por exemplo)
vira só uma nota "não se aplica".

`recursos` também aponta **nó sem folga para agendar**: requests já
reservam ≥ 90% (P1) ou ≥ 80% (P2) da CPU ou memória alocável.

Regras: lista fixa de `kubectl get -o json` e `kubectl top`; `--context`
obrigatório e conferido contra o kubeconfig; **Secrets nunca são lidos**
(nem listados), então certificados só via cert-manager; 45 s e 128 MB por
chamada. Namespaces de sistema (`kube-*`, `cattle-*`) ficam fora das
verificações de boas práticas (`include_system: true` inclui); problemas de
pods e nós entram sempre. Achados de pods aparecem pelo **workload dono**
(`Deployment ns/web`), não pelo nome do pod, que muda a cada rollout; pod de
um Job de CronJob aparece pelo **CronJob** (o nome do Job muda a cada
execução).

**Relatório:** um por cluster, sempre o atual e completo:
`<pasta>/colmeia-relatorios/k8s-<contexto>.md` e **`.pdf`** (A4, para enviar ou
arquivar), sobrescritos a cada auditoria. O JSON de cada rodada fica em
`colmeia-relatorios/historico/` e serve só para a comparação. O PDF
é impresso pelo Edge (Windows) ou Chromium/Chrome (Linux) em modo headless,
com perfil temporário próprio; outro navegador pode ser indicado em
`COLMEIA_PDF_BROWSER`. Sem navegador, saem o `.md` e o `.json` e o motivo é
avisado (a auditoria não falha por isso). Vale para a linha de comando, para
o MCP (`relatorio_pdf` no resultado) e para os playbooks. A partir da 2ª rodada no mesmo contexto, abre com **"Desde a
rodada anterior"**: novos, resolvidos, pioraram e melhoraram.

**Origem GitOps:** se o usuário de leitura puder ler as Applications do
Argo CD, cada achado de um recurso gerenciado por ele diz o app, o
repositório, o caminho e se o `selfHeal` está ligado (a correção vai para o
Git). Recurso marcado por um app que não existe mais aparece como
"provável sobra de um app apagado".

**Comparação:** `comparacao-<a>-x-<b>.md` (e `.pdf`), sempre a atual, com o que só existe de um
lado e as diferenças de réplicas, imagens, requests/limits, HPA e chaves de
ConfigMap (valores comparados por hash, nunca mostrados).

## Auditoria do Azure

Lê a assinatura pelo `az` já logado (padrão: a do `az account show`; outra
com `--assinatura <id|nome>`, conferida contra `az account list`). Só
`az account` e `az rest --method get` em URLs montadas pelo Colmeia, com
versão de API fixa; **nenhuma chave, senha ou connection string é pedida**
(nenhum `listKeys`). `az rest` em vez de `az disk list` etc. porque o formato
do Resource Manager não muda com a versão do `az` (no 2.89, `disk list`
passou a exigir grupo de recursos).

| Verificação | O que olha | Severidade |
|---|---|---|
| `discos` | disco gerenciado não anexado a nenhuma VM (custo mensal) | P2 |
| `ips` | IP público sem associação (nem NIC, nem LB, nem NAT Gateway) | P2 |
| `nsg` | regra de entrada `Allow` com origem Internet/`*` em porta de administração ou banco (22, 3389, 5432, 3306, 1433, 6379, 5672, 15672, 9200, 27017, 2375, 10250) ou em todas as portas | P1 |
| `postgres` | Flexible Server com regra 0.0.0.0–255.255.255.255 (P1), "Allow Azure services" (P2), retenção de backup < 7 dias (P2), sem HA fora do tier Burstable (P2), estado diferente de pronto (P0) | P0 a P2 |
| `storage` | HTTP sem TLS permitido (P1), contêiner público permitido, TLS < 1.2, aceita conexão de qualquer rede (P2) | P1 / P2 |
| `keyvault` | segredo, chave ou certificado vencido (P1) ou vencendo (< 14 dias P1, < 30 dias P2), lidos pelo plano de gerenciamento, que devolve só nome e atributos; cofre sem proteção contra exclusão definitiva (P2) | P1 / P2 |
| `custos` | resumo do custo (mês passado, este mês, projeção, maiores grupos); grupo com projeção ≥ 30% acima do mês passado (P2); reserva com uso < 80% em 30 dias (P2) ou vencendo sem renovação (P2; < 7 dias P1); custo dos últimos 30 dias nos discos e IPs sem uso | P1 / P2 |

Relatório `colmeia-relatorios/azure-<assinatura>.md`/`.pdf`, com histórico e
comparação entre rodadas como no Kubernetes. A consulta de custo é o único
POST da auditoria (a API do Cost Management só existe assim, mas só lê); URL e
corpo são montados pelo Colmeia, e os agentes continuam sem POST. **Login vencido** (acesso condicional pode derrubar
o token a cada 2 h) dá um erro só: "rode `az login`".

**Login só leitura.** `colmeia-cli azure-leitura login` guarda um login
separado (pasta própria, `AZURE_CONFIG_DIR`), de uma conta ou *service
principal* só com **Reader**. A auditoria e os painéis do Azure passam a usá-lo;
o relatório diz qual login foi usado. `azure-leitura status` lê os papéis da
identidade na assinatura e sai com 1 se algum permite mais que ler. No painel do
Azure, a guarda nega ler a pasta `.azure` do usuário e trocar o
`AZURE_CONFIG_DIR`.

## Linha de comando e agendamento

A auditoria roda sem abrir janela. **No Windows use `colmeia-cli.exe`**
(instalado ao lado do `colmeia.exe`, em `%LOCALAPPDATA%\Colmeia`): o
`colmeia.exe` é um app de janela, e o cmd/PowerShell não esperam por ele nem
recebem o código de saída. No Linux, o próprio `colmeia` serve.

```
colmeia-cli auditar --contexto <ctx> [--pasta <dir>] [--verificacoes pods,eventos] [--incluir-sistema] [--sem-salvar] [aviso]
colmeia-cli auditar-azure [--assinatura <id|nome>] [--pasta <dir>] [--verificacoes nsg,discos] [--sem-salvar] [aviso]
colmeia-cli comparar <ctx-a> <ctx-b> [--pasta <dir>] [--namespaces a,b] [--sem-salvar]

aviso: --avisar teams|email|teams,email [--avisar-quando problemas|sempre]
```

Imprime o resumo (P0/P1, o que mudou desde a rodada anterior, caminho do
relatório) e sai com **código pela gravidade**: `0` sem P0/P1, `1` há P1,
`2` há P0, `3` erro (comparar: `0` iguais, `1` há diferenças, `3` erro).
**Leitura que falhou** (token vencido, `Forbidden`) também dá `3`: a auditoria
sai marcada como incompleta e não entra no histórico, para não parecer que
os achados foram resolvidos.

Agendar toda segunda às 7h:

```powershell
# Windows (Agendador de Tarefas)
schtasks /Create /TN "Colmeia auditoria HML" /SC WEEKLY /D MON /ST 07:00 `
  /TR "\"$env:LOCALAPPDATA\Colmeia\colmeia-cli.exe\" auditar --contexto aks-hml-leitura --pasta C:\auditorias"
```

```bash
# Linux (crontab -e)
0 7 * * 1  colmeia auditar --contexto aks-hml-leitura --pasta ~/auditorias >> ~/auditorias/cron.log 2>&1
```

Use um contexto com o usuário somente leitura (seção acima): a tarefa
agendada roda sem ninguém olhando.

### Aviso por Teams ou e-mail

`--avisar teams`, `--avisar email` ou `--avisar teams,email`. Por padrão
(`--avisar-quando problemas`) só avisa quando há **P0/P1 novo ou que piorou
desde a rodada anterior**, ou quando a auditoria ficou **incompleta**; na
primeira rodada, qualquer P0/P1. Assim a auditoria semanal não manda o mesmo
problema toda semana. `--avisar-quando sempre` avisa toda rodada.

A mensagem traz o resumo, os P0/P1 novos (até 10) e o caminho do relatório;
evidências ficam só no relatório. Enviada pelo `curl` do sistema.

| Canal | Variáveis de ambiente |
|---|---|
| Teams | `COLMEIA_TEAMS_WEBHOOK`: URL do gatilho "Quando uma solicitação de webhook do Teams for recebida" de um fluxo do Workflows (Power Automate) que posta no canal. Precisa ser `https://` |
| E-mail | `COLMEIA_SMTP_URL` (ex.: `smtp://smtp.office365.com:587`; STARTTLS é exigido), `COLMEIA_SMTP_USUARIO`, `COLMEIA_SMTP_SENHA`, `COLMEIA_EMAIL_DE`, `COLMEIA_EMAIL_PARA` (separados por vírgula) |

A URL do webhook já é a credencial, e a senha do SMTP também: as duas chegam
ao curl pela entrada padrão, nunca pela linha de comando (que outros
processos enxergam). Faltando variável, o comando para **antes** de auditar
e diz qual falta. Aviso que não saiu dá código `3` e `AVISO POR ... FALHOU` no
stderr: alerta que falha calado é o pior caso.

No Agendador de Tarefas, defina as variáveis para o usuário da tarefa
(`setx COLMEIA_TEAMS_WEBHOOK "https://..."`, uma vez) e acrescente
`--avisar teams` ao `/TR` acima.

## Registro de auditoria

`%APPDATA%\Colmeia\auditoria\AAAA-MM-DD.jsonl` (Linux:
`~/.local/share/colmeia/auditoria/`), um arquivo por dia (UTC), uma linha
por evento. Quem grava é o `colmeia hook`, então funciona com o app fechado.

```json
{"hora":"2026-10-16T16:25:39Z","evento":"PreToolUse","painel":1,"agente":"leitura","contexto":"rancher-desktop",
 "ambiente":"DEV","perfil":"leitura","ferramenta":"Bash","entrada":"kubectl delete pod -n colmeia-teste -l app=perigoso",
 "guarda":{"decisao":"negado","motivo":"perfil leitura no contexto 'rancher-desktop': 'kubectl delete' altera o cluster..."}}
```

`PreToolUse` traz o pedido e a decisão da guarda (`aprovado`, `perguntar`,
`negado` ou `regras do Claude Code`); `PostToolUse` e `PostToolUseFailure`
trazem se rodou e o começo da saída. Senhas e tokens óbvios na linha de
comando são mascarados (`--from-literal=senha=***`, `Bearer ***`).

## Testar sem atrapalhar o Colmeia aberto (Windows)

```powershell
$env:COLMEIA_INSTANCE = "teste"      # canal e pasta de execução próprios
$env:COLMEIA_DATA_DIR = "C:\tmp\colmeia-dados"   # sessão, ambientes, auditoria
$env:WEBVIEW2_USER_DATA_FOLDER = "C:\tmp\colmeia-wv2"
target\debug\colmeia.exe
```

## O que ainda não existe

Agendar e configurar avisos pela interface (hoje só pela linha de comando);
validades das *app registrations* do Entra ID (pedem leitura do diretório);
auditoria de nuvem fora do Azure. Ver [roteiro](ROADMAP-DEVOPS.md).
