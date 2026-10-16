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
kubectl --context aks-app-prod-admin apply -f docs/k8s/colmeia-leitura.yaml

# 2. Token curto (8 h) e um contexto só de leitura no seu kubeconfig:
TOKEN=$(kubectl --context aks-app-prod-admin -n colmeia create token colmeia-leitura --duration=8h)
kubectl config set-credentials colmeia-leitura-prod --token="$TOKEN"
kubectl config set-context aks-app-prod-leitura --cluster=<nome do cluster no kubeconfig> --user=colmeia-leitura-prod

# 3. Conferir:
kubectl --context aks-app-prod-leitura auth can-i delete pods -A   # no
kubectl --context aks-app-prod-leitura auth can-i get secrets -A   # no
```

No Colmeia, escolha `aks-app-prod-leitura` (o nome tem "prod": já entra
como PROD). O YAML também dá leitura nos objetos do Argo CD e do Flux (para a
origem GitOps dos achados). Validado no cluster local e no HML do APP: com esse usuário, `scale` e listar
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
com erro → para e pede para renovar o acesso; no máximo 4 agentes; causa
marcada como confirmada ou hipótese; correção só recomendada; recurso do Argo
CD/Flux → correção no Git.

**Segurança do orquestrador (imposta pelo app, não pelo prompt):**
- ele **não acessa o cluster direto**: Bash, PowerShell, edição de arquivos e
  web são negados nas regras dele (modo `dontAsk`); só lê arquivos e usa o
  MCP do Colmeia (passado com `--mcp-config --strict-mcp-config`, sem
  depender do "Conectar");
- todo agente que ele abrir é **obrigatoriamente perfil leitura e preso a um
  contexto**: o `colmeia mcp` dele leva a marca `COLMEIA_ORQUESTRADOR`, e o
  app recusa outro perfil ou agente sem `kube_context`;
- ele roda na pasta do projeto ativo (ou na pasta pessoal): é lá que ficam
  os relatórios (`colmeia-relatorios/`) e é essa pasta que o alerta de
  credenciais varre.

Os agentes dos playbooks são de leitura: o resultado é diagnóstico e
comandos **sugeridos**; aplicar a correção é com você.

## No MCP (para o Claude orquestrador)

| Ferramenta | O que faz |
|---|---|
| `spawn_agents` com `kube_context` e `profile` | Abre os agentes presos ao contexto (geral ou por agente). PROD com perfil diferente de leitura: erro. Aviso de credenciais no resultado. Sem `permission_mode`, o agente nasce em `default` (manual), nunca em `auto`. |
| `k8s_contexts` | Contextos, ambiente e perfis permitidos. |
| `k8s_audit` | Auditoria **somente leitura** de um contexto (detalhes abaixo). Salva o relatório e compara com a rodada anterior. |
| `k8s_compare` | Compara dois contextos (ex.: PROD × HML). |

`k8s_audit` e `k8s_compare` rodam dentro do próprio `colmeia mcp`: funcionam
com o app fechado.

Exemplo de pedido:

```
Usando o Colmeia, rode k8s_audit no contexto aks-app-hml-admin. Depois abra um
agente por achado P0/P1 (kube_context aks-app-hml-admin, profile leitura) para
investigar a causa, e junte tudo num resumo priorizado.
```

## A auditoria

| Verificação | O que olha | Severidade típica |
|---|---|---|
| `pods` | CrashLoopBackOff, ImagePull, OOMKilled, Pending > 5 min, muitos reinícios; nós NotReady e com pressão | P0 nó fora; P1 pods |
| `recursos` | contêineres sem requests/limit de memória; **uso real (kubectl top) × request**: memória acima do request, request superdimensionado | P1 / P2 |
| `seguranca` | **credencial em texto puro** (env com nome de senha/token/chave e valor literal; senha em script de `command`/`args`, inclusive em variável do shell; o valor nunca é mostrado), privileged, capabilities perigosas, hostNetwork/PID/IPC, root, allowPrivilegeEscalation, hostPath, imagem `:latest`. Inclui CronJobs | P1 / P2 |
| `rede` | Service **sem pods** (o seletor não casa com nenhum pod; aponta quando há rótulo de mesmo nome com outro prefixo, ex.: `opster.io/*` → `opensearch.org/*`) ou **com pods não prontos**; Ingress para Service inexistente; namespaces sem NetworkPolicy | P1 / P2 |
| `disponibilidade` | nenhuma réplica disponível, réplicas indisponíveis, réplica única, sem PDB, réplicas concentradas num nó, nó em cordon, cluster de um nó | P0 a P2 |
| `certificados` | `Certificate` do cert-manager: vencido ou vencendo (< 14 dias P0, < 30 P1, < 60 P2), não pronto | P0 a P2 |
| `eventos` | eventos Warning da última hora, agrupados por workload e motivo (FailedScheduling, FailedMount, Evicted... são P1) | P1 / P2 |
| `armazenamento` | PVC perdido (`Lost`) ou pendente há mais de 5 min | P0 / P1 |
| `escala` | HPA no máximo de réplicas; HPA que não consegue escalar (sem métrica) | P1 |
| `jobs` | CronJob cuja última execução falhou, CronJob suspenso, Job avulso falho | P1 / P2 |

`recursos` também aponta **nó sem folga para agendar**: requests já
reservam ≥ 90% (P1) ou ≥ 80% (P2) da CPU ou memória alocável.

Regras: lista fixa de `kubectl get -o json` e `kubectl top`; `--context`
obrigatório e conferido contra o kubeconfig; **Secrets nunca são lidos**
(nem listados), então certificados só via cert-manager; 45 s e 128 MB por
chamada. Namespaces de sistema (`kube-*`, `cattle-*`) ficam fora das
verificações de boas práticas (`include_system: true` inclui); problemas de
pods e nós entram sempre. Achados de pods aparecem pelo **workload dono**
(`Deployment ns/web`), não pelo nome do pod, que muda a cada rollout.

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

## Linha de comando e agendamento

A auditoria roda sem abrir janela. **No Windows use `colmeia-cli.exe`**
(instalado ao lado do `colmeia.exe`, em `%LOCALAPPDATA%\Colmeia`): o
`colmeia.exe` é um app de janela, e o cmd/PowerShell não esperam por ele nem
recebem o código de saída. No Linux, o próprio `colmeia` serve.

```
colmeia-cli auditar --contexto <ctx> [--pasta <dir>] [--verificacoes pods,eventos] [--incluir-sistema] [--sem-salvar]
colmeia-cli comparar <ctx-a> <ctx-b> [--pasta <dir>] [--namespaces a,b] [--sem-salvar]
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
  /TR "\"$env:LOCALAPPDATA\Colmeia\colmeia-cli.exe\" auditar --contexto aks-app-hml-leitura --pasta C:\auditorias"
```

```bash
# Linux (crontab -e)
0 7 * * 1  colmeia auditar --contexto aks-app-hml-leitura --pasta ~/auditorias >> ~/auditorias/cron.log 2>&1
```

Use um contexto com o usuário somente leitura (seção acima): a tarefa
agendada roda sem ninguém olhando.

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

Aviso por Teams/e-mail da auditoria agendada e Azure. Ver
[roteiro](ROADMAP-DEVOPS.md).
