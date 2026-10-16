# Colmeia para DevOps: agentes em clusters, com proteção

Implementado em 2026-10-16 (etapas 1 a 3 do [roteiro](ROADMAP-DEVOPS.md),
exceto playbooks). Detalhes, testes e problemas: [worklog F9](worklog/2026-10-16-f9-devops-seguranca-e-auditoria.md).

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
como PROD). Validado no cluster local: com esse usuário, `scale` e listar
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

## No MCP (para o Claude orquestrador)

| Ferramenta | O que faz |
|---|---|
| `spawn_agents` com `kube_context` e `profile` | Abre os agentes presos ao contexto (geral ou por agente). PROD com perfil diferente de leitura: erro. Aviso de credenciais no resultado. |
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
| `seguranca` | privileged, capabilities perigosas, hostNetwork/PID/IPC, root, allowPrivilegeEscalation, hostPath, imagem `:latest` | P1 / P2 |
| `rede` | Service sem endpoints prontos, Ingress para Service inexistente, namespaces sem NetworkPolicy | P1 / P2 |
| `disponibilidade` | nenhuma réplica disponível, réplicas indisponíveis, réplica única, sem PDB, réplicas concentradas num nó, nó em cordon, cluster de um nó | P0 a P2 |
| `certificados` | `Certificate` do cert-manager: vencido ou vencendo (< 14 dias P0, < 30 P1, < 60 P2), não pronto | P0 a P2 |

Regras: lista fixa de `kubectl get -o json` e `kubectl top`; `--context`
obrigatório e conferido contra o kubeconfig; **Secrets nunca são lidos**
(nem listados), então certificados só via cert-manager; 45 s e 128 MB por
chamada. Namespaces de sistema (`kube-*`, `cattle-*`) ficam fora das
verificações de boas práticas (`include_system: true` inclui); problemas de
pods e nós entram sempre. Achados de pods aparecem pelo **workload dono**
(`Deployment ns/web`), não pelo nome do pod, que muda a cada rollout.

**Relatório:** `<pasta>/colmeia-relatorios/k8s-<contexto>-<AAAAMMDD-HHMMSS>.md`
(e `.json`). A partir da 2ª rodada no mesmo contexto, abre com **"Desde a
rodada anterior"**: novos, resolvidos, pioraram e melhoraram.

**Comparação:** `comparacao-<a>-x-<b>-<data>.md` com o que só existe de um
lado e as diferenças de réplicas, imagens, requests/limits, HPA e chaves de
ConfigMap (valores comparados por hash, nunca mostrados).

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

Playbooks na barra lateral, linha de comando para agendar a auditoria,
aviso por Teams/e-mail e Azure. Ver [roteiro](ROADMAP-DEVOPS.md).
