# Manual do Colmeia

Guia de uso, do zero até a auditoria agendada com aviso no Teams. Versão de
2026-10-18. Detalhes técnicos: [REGRAS.md](REGRAS.md) (todas as regras e onde
estão no código), [DEVOPS.md](DEVOPS.md) (segurança, auditoria, MCP),
[WINDOWS.md](WINDOWS.md) (compilar e testar no Windows),
[ARQUITETURA.md](ARQUITETURA.md) (como funciona por dentro).

## 1. O que é

Um app desktop para auditar e operar **Kubernetes e Azure** com agentes
Claude, sem risco de alterar o que não deve:

- **Auditoria somente leitura** de clusters Kubernetes e de assinaturas do
  Azure, com relatório em Markdown e PDF, comparação com a rodada anterior e
  **aviso por Teams ou e-mail** quando aparece algo grave novo. Roda sem IA e
  sem janela (`colmeia-cli`), por isso pode ser agendada.
- **Playbooks:** um clique abre um Claude orquestrador que distribui a
  investigação entre agentes de leitura, cada um num terminal que você vê,
  no cluster ou no Azure (**Auditar Azure**).
- **Grid de terminais reais** (shell ou Claude Code). Cada painel pode ficar
  **preso a um cluster**, com etiqueta PROD/HML/DEV, ou, nos agentes do
  Azure, **preso a uma assinatura** (etiqueta AZURE), com regras de permissão.

O Colmeia não deixa um agente "ficar mais esperto": ele deixa o trabalho dos
agentes **visível, limitado e registrado**.

## 2. Instalar (Windows)

Pré-requisitos:

| Programa | Para quê | Obrigatório? |
|---|---|---|
| Claude Code, logado (`claude --version`) | painéis do Claude e playbooks | sim, para agentes |
| `kubectl` no PATH | tudo de Kubernetes | sim, para Kubernetes |
| Azure CLI (`az`), logado | auditoria do Azure | só para Azure |
| Edge (já vem no Windows) | gerar o PDF dos relatórios | recomendado |
| `curl` (já vem no Windows 10+) | aviso por Teams/e-mail | só para avisos |

Instalação:

1. Baixe o `Colmeia_<versão>_x64-setup.exe` em
   [Releases](https://github.com/crisz-source/Colmeia/releases) (o repositório
   é privado: precisa de acesso), ou gere com `npm run tauri build` (fica em
   `target\release\bundle\nsis\`).
2. **Feche o Colmeia** antes de instalar uma versão nova.
3. Rode o instalador. O SmartScreen avisa "Editor desconhecido" (o
   instalador não é assinado): **Mais informações → Executar assim mesmo**.
4. Fica em `%LOCALAPPDATA%\Colmeia\`: `colmeia.exe` (o app) e
   `colmeia-cli.exe` (linha de comando).

Conferir a instalação (deve imprimir a ajuda e `0`):

```powershell
& "$env:LOCALAPPDATA\Colmeia\colmeia-cli.exe" --help; $LASTEXITCODE
```

Se o atalho continuar com o ícone antigo depois de atualizar, é o cache de
ícones do Windows: rode `ie4uinit.exe -show`.

Linux: `npm install && npm run tauri build` gera o `.deb`; lá o próprio
`colmeia` faz o papel do `colmeia-cli`.

## 3. Preparar o acesso

### 3.1 Cluster Kubernetes (uma vez por cluster)

Use um **usuário somente leitura**. É a única proteção que o próprio cluster
garante: mesmo que um agente tente escrever, o API Server recusa.

```powershell
# 1. Com um usuário administrador, cria (ou atualiza) a ServiceAccount de leitura:
kubectl --context aks-hml apply -f docs/k8s/colmeia-leitura.yaml

# 2. Token de 8 h e um contexto de leitura no seu kubeconfig:
$TOKEN = kubectl --context aks-hml -n colmeia create token colmeia-leitura --duration=8h
kubectl config set-credentials colmeia-leitura-hml --token="$TOKEN"
kubectl config set-context aks-hml-leitura --cluster=aks-hml --user=colmeia-leitura-hml

# 3. Conferir (os dois devem responder "no"):
kubectl --context aks-hml-leitura auth can-i delete pods -A
kubectl --context aks-hml-leitura auth can-i get secrets -A
```

O YAML dá o papel `view` do Kubernetes (lê quase tudo, **nunca Secrets**) e
mais a leitura de nós, métricas, Argo CD, Flux, **Traefik, ServiceMonitor,
KEDA, PVs e RBAC**. Se o cluster estiver com a versão antiga do YAML, a
auditoria funciona, mas as verificações `trafego`, `monitoracao`, `escala`,
`armazenamento` e `rbac` saem como **parciais** (seção 11). Reaplicar o YAML
resolve; isso é uma escrita no cluster, feita uma vez por um administrador.

O token vence em 8 h. Quando a auditoria der erro de autenticação, repita o
passo 2.

**Sem o contexto de administrador no computador (recomendado):** depois de
criar o contexto de leitura, apague o de administrador, que é o que o
`az aks get-credentials` traz quando o cluster não usa Entra ID:

```powershell
kubectl config delete-context aks-prod
kubectl config delete-user clusterUser_rg-aks-prod_aks-prod
```

Para renovar o token depois, traga o administrador só por um momento, use o
passo 2 e apague de novo. O `get-credentials` também troca o contexto atual
para o de administrador: volte para um seguro em seguida.

```powershell
az aks get-credentials -g rg-aks-prod -n aks-prod
kubectl config use-context rancher-desktop
# passo 2 (token e set-credentials), depois os dois delete acima
```

Cluster AKS **parado** (`Stopped`) dá `no such host`: ligue o cluster antes.

**Ambiente pelo nome do contexto:** `prod`/`prd` → PROD; `hml`, `homolog`,
`stg`, `qa` → HML; `dev`, `local`, `kind`, `rancher-desktop` → DEV. Nome que
não se encaixa conta como **PROD**. Dá para reclassificar na interface
(Cluster → Ambiente).

### 3.2 Azure

```powershell
az login
az account show --query "{assinatura:name, id:id}" -o table
```

Basta o papel **Reader** na assinatura. O Colmeia só faz leituras (GET) e
nunca pede chaves, senhas ou connection strings. Se a sua organização usa
acesso condicional com login curto (por exemplo, a cada **2 horas**), quando
a auditoria disser "login do Azure vencido", rode `az login` de novo.

Sem mais nada, a auditoria e os agentes do playbook **Auditar Azure** usam
esse mesmo login. O Colmeia só deixa passar leitura (seção 6), mas, se a sua
conta pode alterar recursos, a guarda do Colmeia é a única trava.

**Login só leitura (recomendado).** Um login separado do seu, de uma conta ou
*service principal* que só tenha o papel **Reader**. Com ele configurado, a
auditoria e os agentes do Azure passam a usá-lo, e o seu `az login` não é
tocado. É a mesma ideia da ServiceAccount de leitura do cluster: se tudo o
mais falhar, o Azure recusa a escrita.

```powershell
$cli = "$env:LOCALAPPDATA\Colmeia\colmeia-cli.exe"
& $cli azure-leitura login        # abre o login do Azure (entre com a conta só Reader)
# service principal: & $cli azure-leitura login -- --service-principal -u <appId> --certificate <arquivo.pem> --tenant <tenant>
& $cli azure-leitura status       # quem é, e se os papéis dele só leem
& $cli azure-leitura sair         # volta a usar o seu az login
```

O `status` confere os papéis da identidade na assinatura e avisa (código 1)
se algum permite mais que ler, como Contributor ou ler o valor de segredos.
A dica da seção **Operação** mostra qual login está em uso. Criar a conta ou
a *service principal* com Reader é com quem administra o Azure; o Colmeia não
cria nada.

## 4. A tela

Três colunas: a barra da **esquerda** (operar), o **grid** no meio e a barra
da **direita** (projetos).

Barra da esquerda, de cima para baixo. Clicar no título de uma seção a
recolhe ou abre; o app lembra disso.

| Seção | Para que serve |
|---|---|
| **Cluster** | Escolhe o contexto. Todo terminal novo nasce preso a ele. Embaixo: **Ambiente** e **Perfil**. O ícone ao lado abre a pasta do registro de auditoria. "Nenhum (sem cluster)" volta ao uso comum |
| **Operação** | Os playbooks: Auditar cluster, Investigar incidente, Comparar ambientes, Certificados (pedem um cluster) e **Auditar Azure** (funciona sem cluster) |
| **Novo terminal** | Claude e cada shell instalado (pwsh, PowerShell, cmd, Git Bash). Um clique abre; o marcado é o que os layouts e o **+** das abas abrem |
| **Agentes** | Status de cada Claude: *trabalhando*, *concluído*, *precisa de você* (com **Ir**, que leva ao painel) |
| Rodapé | **Conectar ao Claude Code** (registra o MCP do Colmeia) e **Sobre** |

Barra da direita: **Projetos**. O **+** escolhe a pasta de trabalho (os
agentes rodam nela e os relatórios saem nela) e embaixo aparece a árvore de
arquivos.

Barra de ferramentas, acima do grid:

| Botão | O que faz |
|---|---|
| Barra (nas pontas) | O primeiro e o último botão escondem ou mostram a barra lateral daquele lado |
| Layouts | 1×1, 1×2 (dois lado a lado), 2×2, 3×3, 4×4 (até 16 painéis). Completa até o número do layout e reorganiza; nunca fecha painel |
| ☀ / ☾ | Tema claro ou escuro. Sem escolha, segue o tema do Windows |

No grid: o **+** depois das abas abre um terminal novo como aba daquele
grupo, como no navegador. Arraste a aba para dividir ou empilhar; ⧉ destaca
o painel numa janela própria, sem reiniciar o processo. Ao abrir de novo, a
**Sessão anterior** oferece **Restaurar** (mesmo layout, o Claude retoma a
conversa, os painéis continuam presos ao mesmo cluster) ou **Começar do
zero**.

**Quando um agente precisa de você** (permissão, pergunta ou confiança na
pasta), o título da janela mostra quantos estão esperando
("Colmeia — 2 precisam de você"). Com a janela sem foco, vem também uma
notificação do Windows e o ícone pisca na barra de tarefas. Clicar na
notificação não leva ao painel: use **Ir** na seção Agentes.

## 5. Perfis de segurança

| Perfil | O que o agente pode fazer | Onde |
|---|---|---|
| **leitura** | Só ler (`kubectl get/describe/logs/top`, `helm list/status/get`, ler arquivos). Qualquer outra coisa, inclusive `kubectl exec` e edição de arquivos, é negada sem perguntar | **Obrigatório em PROD**; sempre nos playbooks |
| **aprovação** | Lê à vontade; o que altera **pede você** (o painel fica "precisa de você") | Padrão em HML |
| **livre** | Sem restrição de comando, mas continua preso ao cluster | Padrão em DEV |

Em qualquer perfil fica bloqueado: trocar de cluster (`--context` de outro,
`--kubeconfig`, `--server`, `--token`, `--as`, `config use-context`), mudar
`KUBECONFIG`, ler `~/.kube` e ler o conteúdo de Secrets.

Se a pasta do projeto tiver arquivos com cara de credencial (`*.pem`,
`*.key`, `.env`, `kubeconfig`...), aparece um aviso amarelo. **Não rode
agentes numa pasta com chaves**: use uma pasta limpa, por exemplo
`C:\Users\<você>\colmeia-auditorias`.

## 6. Playbooks (seção Operação)

Antes de qualquer playbook: **Projetos → +** (uma pasta limpa) e **Cluster**
(de preferência o contexto de leitura). O **Auditar Azure** não pede cluster:
pede só o `az login` em dia.

| Playbook | O que faz | Agentes (no máximo) |
|---|---|---|
| **Auditar cluster** | roda a auditoria, agrupa os P0/P1 que têm a mesma causa e abre um agente por grupo para achar a causa (primeiro o que derruba o serviço, depois segurança). Sem P0 nem P1, não abre agentes | 4 |
| **Investigar incidente** | pede o sintoma (ex.: *"php-worker reiniciando desde 14h e fila crescendo"*) e abre um agente por hipótese: pods/eventos, rede, recursos/nós, mudanças recentes | 4 |
| **Comparar ambientes** | pede o 2º contexto; compara os dois e abre agentes para explicar o impacto das diferenças relevantes | 3 |
| **Certificados** | vencimento dos `Certificate` do cert-manager e Ingress com TLS fora dele | 1 |
| **Auditar Azure** | roda o `azure_audit` na assinatura padrão do `az`, agrupa os P0/P1 e abre um agente por grupo (exposição à Internet primeiro). Cada agente confirma o achado com `az ... show/list`, descobre o que usa o recurso (VMs e sub-redes atrás do NSG, IPs que o banco já libera), quem mudou e quando (activity log) e o que pode quebrar ao corrigir. Sem P0 nem P1, não abre agentes. No fim grava o **relatório completo** (abaixo) | 3 |

**Agentes do Azure** ficam presos à assinatura auditada e sempre no perfil
leitura. O Colmeia só aprova `az <grupo> list` e `show`, `az account show`,
`az version` e `az rest` GET, todos com `--subscription` da assinatura. Fica
bloqueado: criar, alterar, apagar ou executar (`create`, `update`, `delete`,
`run-command`, `invoke`), trocar a assinatura (`account set`, `login`), ler
chaves, segredos, tokens, connection strings e appsettings, os comandos de
dados do storage (blob, fila, tabela), `--debug` e `--output-file`. Esse
painel não tem cluster: `kubectl` e `helm` são negados. A aba mostra a
etiqueta **AZURE**.

**O resultado do Auditar Azure é um relatório completo**, não um resumo, em
`colmeia-relatorios\investigacao-azure-<assinatura>.md` e `.pdf` (na pasta do
projeto; uma cópia datada do `.md` fica em `historico\`):

1. **Visão geral:** o que foi achado e o que é mais urgente.
2. **Problemas investigados:** para cada P0/P1, a causa (confirmada,
   hipótese ou descartada), as **evidências** (cada comando `az` com o trecho
   da saída que prova), o que usa o recurso, quem mudou e quando, o que pode
   quebrar ao corrigir e a correção recomendada (não aplicada).
3. **O que não foi possível verificar.**
4. **Anexo:** a auditoria inteira (todos os P0, P1 e P2, a comparação com a
   rodada anterior e os limites), tirada do histórico que o próprio Colmeia
   salvou, não copiada pelo Claude.

O orquestrador grava o relatório pela ferramenta `save_investigation` do
Colmeia (ele continua sem poder escrever arquivos): o nome e a pasta são
fixos. O painel dele também mostra o conteúdo completo e os caminhos.

O teto de agentes é **imposto pelo app**: se o orquestrador pedir mais, o
pedido é recusado antes de abrir qualquer painel. O orquestrador não tem
acesso direto ao cluster (sem shell, sem edição), e todo agente que ele abre
é de **leitura**. Nos playbooks de cluster o resultado é um resumo priorizado
(no Auditar Azure, o relatório completo acima), com cada causa marcada
como **confirmada** (com evidência) ou **hipótese**, e os comandos de
correção **sugeridos**: nada é aplicado. Em recurso gerenciado pelo Argo CD
ou Flux, a recomendação é mudar no Git (mudança direta no cluster é desfeita
na sincronização).

Se a leitura falhar (token vencido, `Forbidden` geral), o orquestrador para e
pede para renovar o acesso, em vez de dizer que o cluster está bem.

## 7. Pedir ao Claude com suas palavras (MCP)

1. Rodapé → **Conectar ao Claude Code** (uma vez).
2. Numa sessão **nova** do Claude (dentro ou fora do Colmeia), peça.

Exemplos:

```
Usando o Colmeia, rode k8s_audit no contexto aks-hml-leitura. Depois abra
um agente por achado P0/P1 (kube_context aks-hml-leitura, profile leitura)
para investigar a causa, e junte tudo num resumo priorizado.
```

```
Usando o Colmeia, rode azure_audit e me diga quais discos e IPs parados
estão custando dinheiro e quais NSGs estão abertos para a Internet.
```

Ferramentas: `spawn_agents`, `wait_for_agents`, `read_agent_result`,
`send_to_agent`, `list_agents`, `close_agent`, `k8s_contexts`, `k8s_audit`,
`k8s_compare`, `azure_audit`, `save_investigation` (grava o relatório
completo de uma investigação, com a auditoria anexada). As de auditoria e o
`save_investigation` funcionam com o app fechado.

**Terminal comum:** escolha o cluster (ou "Nenhum") e clique em **Shell**. Um
shell preso ao HML tem o próprio KUBECONFIG: `kubectl get pods -A` já cai no
HML, e um `use-context` não afeta os outros painéis.

## 8. Auditoria pela linha de comando

Sem janela e sem IA, em poucos segundos:

```powershell
$cli = "$env:LOCALAPPDATA\Colmeia\colmeia-cli.exe"
$pasta = "C:\Users\<você>\colmeia-auditorias"

& $cli auditar --contexto aks-hml-leitura --pasta $pasta
& $cli auditar --contexto aks-hml-leitura --verificacoes pods,eventos --sem-salvar
& $cli auditar-azure --pasta $pasta
& $cli auditar-azure --assinatura Minha-Assinatura --verificacoes nsg,postgres
& $cli comparar aks-prod-leitura aks-hml-leitura --namespaces default,rabbitmq
```

| Opção | Efeito |
|---|---|
| `--pasta <dir>` | onde criar `colmeia-relatorios\` (padrão: pasta atual) |
| `--verificacoes a,b` | só algumas (tabelas abaixo) |
| `--incluir-sistema` | Kubernetes: inclui `kube-*`/`cattle-*` nas verificações de boas práticas |
| `--assinatura <id ou nome>` | Azure: outra assinatura (padrão: a do `az account show`) |
| `--sem-salvar` | só imprime, não grava relatório |
| `--avisar teams,email` | avisa o resultado (seção 9) |
| `--avisar-quando <problemas ou sempre>` | quando avisar (padrão: `problemas`) |

**Verificações de Kubernetes:**

| Verificação | O que olha |
|---|---|
| `pods` | CrashLoopBackOff, ImagePull, OOMKilled, Pending > 5 min, muitos reinícios; nós fora ou sob pressão |
| `recursos` | sem requests/limits; uso real × request; nó sem folga para agendar |
| `seguranca` | credencial em texto puro (o valor nunca aparece), privilegiado, acesso ao host, root, imagem `:latest` |
| `rede` | Service sem pods ou com pods não prontos; Ingress para Service inexistente; namespaces sem NetworkPolicy |
| `trafego` | IngressRoute do Traefik apontando para Service inexistente ou sem pod pronto |
| `monitoracao` | ServiceMonitor/PodMonitor que não casa com nada (a métrica e o alerta param) ou com porta errada |
| `disponibilidade` | nenhuma réplica, réplica única, sem PDB, réplicas num nó só, nó em cordon |
| `certificados` | cert-manager: vencido ou vencendo, não pronto |
| `eventos` | Warnings da última hora (FailedScheduling, FailedMount, Evicted...) |
| `armazenamento` | PVC perdido ou pendente; PV liberado (disco ainda cobrado), com falha ou parado |
| `escala` | HPA no máximo ou sem métrica; KEDA com alvo inexistente, não pronto, pausado ou disputando com outro HPA |
| `jobs` | CronJob com última execução falha, suspenso; Job avulso falho |
| `rbac` | cluster-admin dado a quem não é do sistema; papel curinga em uso; permissão na ServiceAccount `default` |
| `gitops` | Argo CD: app degradado ou com recursos faltando, erro de comparação/sync, última sincronização falha, fora de sincronia (P1 com sync automático, P2 sem), mesma revisão sincronizada 3+ vezes em 24 h (mudança manual sendo desfeita). Flux: Kustomization, HelmRelease ou fonte não pronta; objeto suspenso |

**Verificações do Azure:**

| Verificação | O que olha |
|---|---|
| `discos` | disco não anexado a nenhuma VM (custo todo mês) |
| `ips` | IP público sem uso |
| `nsg` | regra de entrada aberta para a Internet em porta de administração ou banco (22, 3389, 5432, 3306, 1433, 6379, 5672, 9200...) ou em todas as portas |
| `postgres` | aberto para a Internet inteira, "Allow Azure services", backup < 7 dias, sem alta disponibilidade, fora do estado pronto |
| `storage` | HTTP sem TLS, contêiner público permitido, TLS antigo, aceita qualquer rede |
| `keyvault` | segredo, chave ou certificado vencido (P1) ou vencendo em 14 dias (P1) ou 30 dias (P2); cofre sem proteção contra exclusão definitiva. Só a data é lida, nunca o valor |
| `custos` | resumo do custo (mês passado, este mês, projeção, maiores grupos); grupo com projeção 30% acima do mês passado; reserva com uso abaixo de 80% ou vencendo sem renovação; e o custo dos últimos 30 dias nos discos e IPs sem uso. Reservas pedem leitura de reservas no tenant: sem ela, viram só uma nota |

**Código de saída:** `0` sem P0/P1 · `1` há P1 · `2` há P0 · `3` erro:
leitura que falhou (token vencido, login do Azure vencido), configuração de
aviso faltando ou aviso que não saiu. Leitura que falhou deixa o resumo e o
relatório marcados como **AUDITORIA INCOMPLETA**, e a rodada não entra no
histórico. Comparar: `0` iguais · `1` há diferenças · `3` erro.

## 9. Aviso por Teams ou e-mail

Por padrão o Colmeia só avisa quando há **P0/P1 novo ou que piorou desde a
rodada anterior**, ou quando a auditoria ficou **incompleta** (na primeira
rodada, qualquer P0/P1). A auditoria semanal não manda o mesmo problema toda
semana. `--avisar-quando sempre` avisa toda rodada (bom para testar).

A mensagem traz o resumo, os P0/P1 novos (até 10) e o caminho do relatório.
As evidências ficam só no relatório.

**Teams:**

1. No canal do Teams: **⋯ → Workflows**, modelo **"Postar em um canal quando
   uma solicitação de webhook for recebida"** (em inglês: *Post to a channel
   when a webhook request is received*).
2. Dê um nome, escolha a equipe e o canal e copie a **URL** gerada.
3. Guarde a URL numa variável de ambiente do seu usuário (a URL já é a
   senha: não a coloque em script nem em e-mail).

```powershell
setx COLMEIA_TEAMS_WEBHOOK "https://...a URL copiada..."
```

**E-mail (SMTP):**

```powershell
setx COLMEIA_SMTP_URL "smtp://smtp.office365.com:587"
setx COLMEIA_SMTP_USUARIO "conta@empresa.com.br"
setx COLMEIA_SMTP_SENHA "a senha ou senha de app"
setx COLMEIA_EMAIL_DE "conta@empresa.com.br"
setx COLMEIA_EMAIL_PARA "voce@empresa.com.br, equipe@empresa.com.br"
```

O `setx` vale para terminais abertos **depois** dele. Testar:

```powershell
& $cli auditar --contexto aks-hml-leitura --pasta $pasta --avisar teams,email --avisar-quando sempre
```

Deve imprimir `Aviso enviado por Teams` e `Aviso enviado por e-mail`. Se
faltar variável, o comando para **antes** de auditar e diz qual falta. Se o
envio falhar, sai `AVISO POR ... FALHOU` com o motivo e código `3`. O
Colmeia entrega a URL e a senha ao `curl` pela entrada padrão, nunca pela
linha de comando.

## 10. Agendar (toda segunda às 7h)

```powershell
schtasks /Create /TN "Colmeia auditoria HML" /SC WEEKLY /D MON /ST 07:00 `
  /TR "\"$env:LOCALAPPDATA\Colmeia\colmeia-cli.exe\" auditar --contexto aks-hml-leitura --pasta C:\colmeia-auditorias --avisar teams"
```

Cuidados:

- **Token do cluster:** o de 8 h (seção 3.1) estará vencido na segunda de
  manhã, e a tarefa sairá com código 3 e aviso de "auditoria INCOMPLETA".
  Para agendar, use um token de duração maior (combine com quem administra o
  cluster) ou renove antes.
- **Azure:** com acesso condicional de login curto, a auditoria do Azure não
  roda sozinha com o seu login. Para agendar, é preciso uma identidade que não dependa de você
  logar (por exemplo, uma *service principal* com papel Reader), a combinar
  com quem administra o Azure.
- As variáveis do aviso precisam existir para o usuário que roda a tarefa.

## 11. Ler o relatório

- **Um arquivo por alvo, sempre o atual:** `k8s-<contexto>.md`/`.pdf` e
  `azure-<assinatura>.md`/`.pdf`, em `<pasta>\colmeia-relatorios\`. O JSON
  de cada rodada fica em `historico\` e serve só para a comparação.
- **Investigação do playbook Auditar Azure:** `investigacao-azure-<assinatura>.md`/`.pdf`,
  com o que os agentes acharam e, no anexo, a auditoria inteira (seção 6).
- **Severidade:** P0 = fora do ar ou prestes a cair; P1 = risco real, tratar
  logo; P2 = boa prática ou custo.
- **"Desde a rodada anterior"** (a partir da 2ª auditoria): novos,
  resolvidos, pioraram, melhoraram. Cada problema tem um nome fixo (`regra`),
  então reescrever o texto de uma verificação não faz o problema reaparecer
  como "novo".
- **Verificações parciais:** quando o usuário de leitura não pode ler um tipo
  (ex.: IngressRoute), o topo do relatório diz quais verificações ficaram
  parciais e por quê. Elas ficam fora da comparação; o resto vale normalmente.
- **"Não se aplica":** o cluster não tem a ferramenta (ex.: sem KEDA).
- **Origem GitOps:** se o recurso vem do Argo CD, o achado diz o app, o
  repositório, o caminho e se o `selfHeal` está ligado. A correção vai para o
  Git.
- **Credenciais:** o relatório diz onde há senha em texto puro, nunca o valor.

## 12. Registro de auditoria

Cada comando de cada agente vai para
`%APPDATA%\Colmeia\auditoria\AAAA-MM-DD.jsonl`, com painel, contexto, perfil,
comando e decisão da guarda (`aprovado`, `perguntar`, `negado`). Senhas na
linha de comando são mascaradas. Para ver o que foi negado hoje:

```powershell
Get-Content "$env:APPDATA\Colmeia\auditoria\$(Get-Date -Format yyyy-MM-dd).jsonl" |
  ConvertFrom-Json | Where-Object { $_.guarda.decisao -eq 'negado' } |
  Select-Object hora, contexto, entrada
```

## 13. Problemas comuns

| Sintoma | O que fazer |
|---|---|
| Auditoria com `Unauthorized` / "AUDITORIA INCOMPLETA" | Token do cluster vencido: renovar (seção 3.1, passo 2) |
| "login do Azure vencido ou ausente" | `az login` |
| "Verificações parciais: trafego, rbac..." | O cluster tem o YAML antigo: um administrador reaplica `docs/k8s/colmeia-leitura.yaml` |
| "aviso por Teams pedido, mas COLMEIA_TEAMS_WEBHOOK não está definida" | `setx` (seção 9) e abrir um terminal novo |
| `AVISO POR E-MAIL FALHOU: ... (67) Login denied` | usuário/senha do SMTP errados, ou a conta não permite SMTP autenticado |
| Orquestrador diz que o playbook "permite no máximo N agentes" | Esperado: ele tentou passar do teto; os agentes já abertos seguem |
| Agente "precisa de você" | Clique em **Ir**: ele espera permissão, uma pergunta ou "Do you trust this folder?" (só você responde) |
| Status do Claude não muda | Hooks não chegam: ver "Pontos incertos" em [WINDOWS.md](WINDOWS.md) |
| `colmeia-cli` não existe na pasta de instalação | Instalador antigo: reinstalar |
| Saiu `.md` mas não `.pdf` | Edge/Chromium não encontrado; indicar em `COLMEIA_PDF_BROWSER` |
| `kubectl exec` negado | Esperado no perfil leitura. Use aprovação, em HML, se for necessário |
| Atalho com ícone antigo | `ie4uinit.exe -show` |

## 14. O que ainda não existe

- Agendar e configurar avisos pela interface (hoje: linha de comando).
- Validades de segredos das *app registrations* do Entra ID (pedem permissão
  de leitura do diretório, que o papel Reader não dá).
- Auditoria de nuvem fora do Azure (AWS, Google Cloud). A parte de
  Kubernetes funciona em qualquer cluster, inclusive EKS e GKE.

Ver [ROADMAP-DEVOPS.md](ROADMAP-DEVOPS.md) e
[testar_oque_foi_feito_em_17-10-2026.md](testar_oque_foi_feito_em_17-10-2026.md).
