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
> leitura usa o modo `dontAsk`.

> **Situação (2026-10-17, F13):** fechadas as lacunas que tiravam o
> diferencial: regra estável nos achados, verificações de Traefik,
> ServiceMonitor/PodMonitor, KEDA, PVs e RBAC (com verificação parcial em vez
> de rodada inválida quando falta permissão), teto de agentes imposto pelo
> app, aviso por Teams/e-mail e auditoria do Azure. Ver
> [DEVOPS.md](DEVOPS.md) e `docs/worklog/2026-10-17-f13-diferencial-infra.md`.
> Faltam: custos do Azure, validação no HML com a permissão nova e os
> playbooks na PROD (o acesso só leitura da PROD existe desde 2026-10-17).

> **Situação (2026-10-18, v0.5.0):** verificação `gitops` (Argo CD e Flux)
> no Kubernetes; `keyvault` (validades, sem ler valores) e `custos` (Cost
> Management e reservas) no Azure; login do Azure só leitura e separado do
> usuário (`colmeia-cli azure-leitura`), com conferência dos papéis; build e
> testes automáticos no GitHub Actions. Ver `docs/worklog/2026-10-18-v0.5.0.md`.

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
| ✅ Alerta de credenciais na pasta | antes de abrir agentes, avisa se a pasta tem chaves (\*key\*, \*.pem, id_rsa, .env) | ex.: uma chave privada de produção esquecida na pasta de trabalho |

## 2. Ferramentas de infraestrutura

| Item | O que é |
|---|---|
| ✅ Auditoria de Kubernetes no MCP | verificações prontas e somente leitura: pods com problema, requests contra uso real, segurança dos pods, certificados, rede, disponibilidade (PDB, réplica única, concentração num nó), comparação entre contextos |
| ✅ Playbooks prontos | botões na barra lateral que montam a orquestração inteira: "Auditar cluster", "Investigar incidente", "Comparar PROD × HML", "Certificados que vencem". Você escolhe o contexto e o Colmeia abre os agentes certos |
| ✅ Azure (2026-10-17; `colmeia auditar-azure` e `azure_audit`; Key Vault, custos e reservas em 2026-10-18) | discos órfãos, IPs sem uso, NSGs abertos, Postgres e storage expostos, segredos e chaves vencendo, custo subindo, reservas subutilizadas ou vencendo |
| ✅ Playbook "Auditar Azure" (2026-10-17, F14) | botão sem cluster; até 3 agentes de `az` só leitura presos à assinatura (guarda: `list`/`show`/`rest` GET com `--subscription`; sem escrita, chaves, segredos nem `kubectl`) |

Decisões já tomadas para a auditoria de Kubernetes:
- Escopo: **só Kubernetes**.
- Fica **dentro do `colmeia mcp`** (mesmo executável, mesmo "Conectar"), ao lado das ferramentas de orquestração; as de auditoria rodam no próprio `colmeia mcp` (funcionam com o app fechado).
- Somente leitura (lista fixa de `get/describe/top`), `--context` obrigatório, conteúdo de Secrets nunca lido, timeout e limite de tamanho, achados estruturados (severidade, recurso, evidência, recomendação).
- Validação: decidida em 2026-10-16 pelo cluster local do Rancher Desktop (Windows). Depois rodada contra clusters reais com o usuário somente leitura.

## 3. Resultados que viram relatório e histórico

| Item | O que é |
|---|---|
| ✅ Relatório salvo | cada rodada gera um relatório (Markdown ou HTML) com achados, evidências e severidade, salvo no projeto |
| ✅ Comparação entre rodadas | "o que mudou desde a auditoria da semana passada": novos problemas, resolvidos, que pioraram |
| ✅ Agendamento e aviso (`colmeia auditar --avisar teams,email`, 2026-10-17) | rodar a auditoria toda semana, sozinha, e avisar (Teams ou e-mail) |
| ⏳ Relatório reproduzível (pendente, anotado em 2026-10-18) | o relatório já tem horário, ambiente, verificações, evidências, limites e sai em Markdown/PDF/JSON com histórico por alvo. Falta: (1) **identidade usada** no `Report` (usuário do kubeconfig no K8s; conta do `az account show` no Azure, que `azure.rs` já descobre mas não grava); (2) **versão do Colmeia** que gerou a rodada; (3) **evidência** dos itens novos/resolvidos na seção "Desde a rodada anterior" de `report::markdown()`; (4) relatório de rodada antiga legível: hoje só o JSON fica em `historico/` e o `.md`/`.pdf` do alvo é sobrescrito (guardar o `.md` datado ou gerar `.md`/`.pdf` a partir do JSON) |

## Ordem recomendada

1. **Segurança primeiro:** contexto fixo por agente, perfis de permissão, ambiente visível e registro de auditoria. Sem isso não é seguro apontar agentes à PROD; é também o que diferencia de uma ferramenta genérica.
2. **Auditoria de Kubernetes no MCP**, validada contra o HML em modo somente leitura.
3. **Playbooks e relatório salvo:** "um clique para auditar o cluster".
4. Comparação entre rodadas, agendamento e Azure.

Cada etapa é do tamanho das fases já feitas (F2, F3...), com testes e worklog.

## Exemplos de uso

| Uso | Como |
|---|---|
| **Auditorias periódicas** | `colmeia auditar` agendado toda semana, com aviso no Teams só do que é novo ou piorou; no Azure, `auditar-azure` com custos e validades |
| **Incidentes: várias hipóteses ao mesmo tempo** | o playbook Investigar incidente abre um agente por hipótese (logs, fila, banco, pods e nós, deploys recentes), todos só leitura. Tempo até a causa = a frente mais lenta, não a soma |
| **PROD × HML** | o playbook Comparar ambientes: um agente por componente (workloads, ConfigMaps, imagens, HPA, NetworkPolicy) explica as diferenças que importam |
| **Integrações externas** | um agente por integração confere cron, fila, consumer e as últimas mensagens |
| **Mudanças em vários charts (HML, com worktree)** | requests/limits, PDB e anti-affinity: um agente por chart, cada um num branch, e a correção vai para o Git |
| **Documentação da infraestrutura** | um agente por seção, coletando ao vivo e só lendo |

### Prompt de exemplo (pelo MCP, só leitura)
```
Usando o Colmeia, rode k8s_audit no contexto aks-hml-leitura. Depois abra um
agente por grupo de achados P0/P1 (kube_context aks-hml-leitura, profile leitura),
no máximo 4, para confirmar a causa com evidência. Cada um termina com:
problema | evidência | correção sugerida (no Git, se o recurso é do Argo CD).
Junte num relatório priorizado.
```
