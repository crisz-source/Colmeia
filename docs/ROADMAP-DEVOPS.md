# Roteiro: Colmeia focado em DevOps e infraestrutura

> Registrado em 2026-10-16. **Situação (2026-10-16, F9 e F10):** etapas 1 a 3
> **implementadas** (segurança, auditoria de Kubernetes, playbooks, relatório
> com comparação entre rodadas) e a linha de comando para agendar
> (`colmeia auditar`): ver [DEVOPS.md](DEVOPS.md). Aviso por Teams/e-mail e
> Azure entraram na F13 (abaixo).
>
> Mudança em relação ao texto abaixo, pela documentação oficial do Claude
> Code: o modo `plan` **não** é um perfil de leitura (comandos que não são
> da lista interna pedem aprovação ou vão ao classificador); o perfil
> leitura usa o modo `dontAsk`. A seção "Cuidados no APP" continua valendo
> até o usuário somente leitura existir em cada cluster.

> **Situação (2026-10-17, F13):** fechadas as lacunas que tiravam o
> diferencial: regra estável nos achados, verificações de Traefik,
> ServiceMonitor/PodMonitor, KEDA, PVs e RBAC (com verificação parcial em vez
> de rodada inválida quando falta permissão), teto de agentes imposto pelo
> app, aviso por Teams/e-mail e auditoria do Azure. Ver
> [DEVOPS.md](DEVOPS.md) e `docs/worklog/2026-10-17-f13-diferencial-infra.md`.
> Faltam: custos do Azure, validação no HML com a permissão nova e os
> playbooks na PROD (o acesso só leitura da PROD existe desde 2026-10-17).

O texto abaixo é o plano original (2026-10-16). Na época, o Colmeia era
genérico: abria agentes e mostrava o trabalho deles. Para virar uma
ferramenta de **DevOps e infraestrutura**, faltavam três coisas, em ordem de
importância: **segurança para apontar agentes a clusters reais**,
**ferramentas de infra prontas** e **resultados que viram relatório e
histórico**. As três foram feitas.

## 1. Segurança: o que torna seguro apontar agentes à PROD

Hoje a única proteção é o texto do prompt ("só leitura, use --context").
Para infraestrutura isso não basta.

| Item | O que é | Por quê |
|---|---|---|
| ✅ Contexto fixo por agente | cada agente recebe um KUBECONFIG próprio, com um único contexto (ex.: só o HML) | um agente não consegue trocar de cluster nem atingir a PROD por engano, e um use-context dele não afeta os outros |
| ✅ Perfis de permissão | "Somente leitura", "HML com aprovação", "PROD: só leitura" → o Colmeia passa --allowedTools/--disallowedTools ao Claude (ex.: bloqueia kubectl delete/apply/edit/scale) | a garantia sai do texto do prompt e passa a ser imposta pelo próprio Claude Code |
| ✅ Usuário somente leitura no cluster (recomendação; YAML em `docs/k8s/colmeia-leitura.yaml`) | ServiceAccount com RBAC só de leitura, usada no kubeconfig dos agentes | a proteção mais forte: mesmo que tudo falhe, o cluster recusa a escrita |
| ✅ Ambiente visível | aba e cabeçalho do painel vermelhos com "PROD" e verdes com "HML" | evita confundir ambientes no grid |
| ✅ Registro de auditoria dos agentes | log de cada comando que cada agente executou (o hook PreToolUse já traz isso) | rastreabilidade: quem fez o quê, quando e onde. Importante no setor público |
| ✅ Alerta de credenciais na pasta | antes de abrir agentes, avisa se a pasta tem chaves (\*key\*, \*.pem, id_rsa, .env) | o caso do app-manager-prod-key em chave_azure |

## 2. Ferramentas de infraestrutura

| Item | O que é |
|---|---|
| ✅ Auditoria de Kubernetes no MCP | verificações prontas e somente leitura: pods com problema, requests contra uso real, segurança dos pods, certificados, rede, disponibilidade (PDB, réplica única, concentração num nó), comparação entre contextos |
| ✅ Playbooks prontos | botões na barra lateral que montam a orquestração inteira: "Auditar cluster", "Investigar incidente", "Comparar PROD × HML", "Certificados que vencem". Você escolhe o contexto e o Colmeia abre os agentes certos |
| ✅ Azure (2026-10-17; `colmeia auditar-azure` e `azure_audit`; custos e reservas ainda não) | discos órfãos, IPs sem uso, NSGs abertos, Postgres e storage expostos |
| ✅ Playbook "Auditar Azure" (2026-10-17, F14) | botão sem cluster; até 3 agentes de `az` só leitura presos à assinatura (guarda: `list`/`show`/`rest` GET com `--subscription`; sem escrita, chaves, segredos nem `kubectl`) |

Decisões já tomadas para a auditoria de Kubernetes:
- Escopo: **só Kubernetes**.
- Fica **dentro do `colmeia mcp`** (mesmo executável, mesmo "Conectar"), ao lado das ferramentas de orquestração; as de auditoria rodam no próprio `colmeia mcp` (funcionam com o app fechado).
- Somente leitura (lista fixa de `get/describe/top`), `--context` obrigatório, conteúdo de Secrets nunca lido, timeout e limite de tamanho, achados estruturados (severidade, recurso, evidência, recomendação).
- Validação: decidida em 2026-10-16 pelo cluster local do Rancher Desktop (Windows). Falta rodar contra o HML somente leitura (`aks-app-hml-admin`).

## 3. Resultados que viram relatório e histórico

| Item | O que é |
|---|---|
| ✅ Relatório salvo | cada rodada gera um relatório (Markdown ou HTML) com achados, evidências e severidade, salvo no projeto |
| ✅ Comparação entre rodadas | "o que mudou desde a auditoria da semana passada": novos problemas, resolvidos, que pioraram |
| ✅ Agendamento e aviso (`colmeia auditar --avisar teams,email`, 2026-10-17) | rodar a auditoria toda semana, sozinha, e avisar (Teams ou e-mail) |

## Ordem recomendada

1. **Segurança primeiro:** contexto fixo por agente, perfis de permissão, ambiente visível e registro de auditoria. Sem isso não é seguro apontar agentes à PROD; é também o que diferencia de uma ferramenta genérica.
2. **Auditoria de Kubernetes no MCP**, validada contra o HML em modo somente leitura.
3. **Playbooks e relatório salvo:** "um clique para auditar o cluster".
4. Comparação entre rodadas, agendamento e Azure.

Cada etapa é do tamanho das fases já feitas (F2, F3...), com testes e worklog.

## Onde ajudaria no APP

| Uso | Como |
|---|---|
| **Auditorias periódicas em paralelo** | um agente por área, em modo somente leitura: `aks` (versões, upgrade travado pelo lock no MC RG, nós, requests × uso), `opensearch` (co-locação, discos P20 sobrando, certificados que vencem juntos em 09/2027, audit flood), `rabbitmq` (1.027 filas, consumers sem tráfego, polling dos 183 tribunais, filas mortas), `postgres` (firewall exposto, storage P15, reserva, backups), `custos` (Cost API, discos órfãos, IPs ociosos, reservas), `seguranca` (TLS `*.exemplo.org` vence em 22/04/2027, segredos, PAT em `.git/config`, Alertmanager sem receiver). O orquestrador junta num relatório P0/P1/P2 |
| **Incidentes: várias hipóteses ao mesmo tempo** | um agente nos logs (OpenSearch/Logstash), um na fila (RabbitMQ, consumers do SIATU), um no banco (conexões, Resource Health), um nos pods/nós, um nos deploys recentes. Tempo até a causa = a frente mais lenta, não a soma |
| **PROD × HML** | um agente por componente (php-workers, filas, ConfigMaps, imagens, HPA, NetworkPolicy) compara os dois clusters |
| **Integrações com tribunais** | um agente por tribunal/integração (eproc, PJe TJMG) confere cron, fila, consumer e últimas mensagens |
| **Mudanças em vários charts (HML, com worktree)** | requests/limits nos 42 pods sem request, anti-affinity/PDB no OpenSearch, ajuste do `messenger.yaml` (polling dos 183 tribunais); um agente por chart, cada um num branch |
| **Documentação** | atualizar `DOCUMENTACAO_INFRA_AZURE.md` / `DOCUMENTACAO_INFRA_APP.md`, um agente por seção, coletando ao vivo |

### Cuidados no APP (até a etapa 1 existir)
- PROD sempre em modo `plan` (somente leitura), com `kubectl --context <nome>` explícito e proibição de `use-context` (o kubeconfig é compartilhado entre os agentes).
- Nenhuma credencial na pasta onde os agentes rodam.
- Desligar o "auto mode" (Shift+Tab) quando os agentes puderem tocar em algo da PROD.
- Cota: 6 agentes consomem bem mais que uma sessão; no plano Pro, 3–4 por rodada.

### Prompt de exemplo (HML, somente leitura)
```
Usando o Colmeia, abra 4 agentes em permission_mode "plan" para auditar o cluster
de HML (contexto aks-app-hml-admin). Regras para todos: sempre
"kubectl --context aks-app-hml-admin", nunca "config use-context", e só leitura.
1. "workloads": pods com problema, restarts, OOM, pods sem requests.
2. "opensearch": distribuição dos pods por nó, PDB/anti-affinity, uso de disco, certificados.
3. "rabbitmq": filas sem consumer, consumers sem tráfego, filas com mensagens paradas.
4. "rede": Services sem endpoints, Ingress, NetworkPolicies (lembre que o HML não tem engine de policy).
Cada um termina com: problema | evidência | sugestão. Depois junte num relatório priorizado.
```
