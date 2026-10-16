# Manual do Colmeia

Guia de uso, do zero até a auditoria agendada. Detalhes técnicos de cada
parte: [REGRAS.md](REGRAS.md) (todas as regras e onde estão no código),
[DEVOPS.md](DEVOPS.md) (segurança, auditoria, MCP),
[WINDOWS.md](WINDOWS.md) (compilar e testar no Windows),
[ARQUITETURA.md](ARQUITETURA.md) (como funciona por dentro).

## 1. O que é

Um app desktop que abre um grid de terminais reais (shell ou Claude Code) e
deixa você operar clusters Kubernetes com agentes Claude:

- cada painel pode ficar **preso a um cluster** (KUBECONFIG próprio, etiqueta
  PROD/HML/DEV, regras de permissão);
- **playbooks** abrem um Claude orquestrador que distribui o trabalho entre
  agentes de leitura;
- a **auditoria** roda sem IA e sem janela (`colmeia-cli`), gera relatório em
  Markdown e PDF e pode ser agendada.

## 2. Instalar (Windows)

1. Pré-requisitos: Claude Code instalado e logado (`claude --version`),
   `kubectl` no PATH, Edge (já vem no Windows; usado para gerar o PDF).
2. Rode `Colmeia_0.1.0_x64-setup.exe` (em `target\release\bundle\nsis\`). O
   SmartScreen avisa "Editor desconhecido": **Mais informações → Executar
   assim mesmo**. Feche o Colmeia antes de instalar uma versão nova.
3. Fica instalado em `%LOCALAPPDATA%\Colmeia\`: `colmeia.exe` (app) e
   `colmeia-cli.exe` (linha de comando).

Conferir a instalação (deve imprimir a ajuda e `0`):

```powershell
& "$env:LOCALAPPDATA\Colmeia\colmeia-cli.exe" --help; $LASTEXITCODE
```

Linux: `npm install && npm run tauri build` gera o `.deb`; lá o próprio
`colmeia` faz o papel do `colmeia-cli`.

## 3. Preparar o acesso ao cluster (uma vez por cluster)

Use um **usuário somente leitura**. É a única proteção que o cluster garante
sozinho: mesmo que um agente tente escrever, o API Server recusa.

```powershell
# 1. Com um usuário administrador, cria a ServiceAccount de leitura:
kubectl --context aks-app-hml-admin apply -f docs/k8s/colmeia-leitura.yaml

# 2. Token de 8 h e um contexto de leitura no seu kubeconfig:
$TOKEN = kubectl --context aks-app-hml-admin -n colmeia create token colmeia-leitura --duration=8h
kubectl config set-credentials colmeia-leitura-hml --token="$TOKEN"
kubectl config set-context aks-app-hml-leitura --cluster=aks-app-hml --user=colmeia-leitura-hml

# 3. Conferir (os dois devem responder "no"):
kubectl --context aks-app-hml-leitura auth can-i delete pods -A
kubectl --context aks-app-hml-leitura auth can-i get secrets -A
```

O token vence em 8 h. Quando a auditoria der erro de autenticação, repita o
passo 2 (só o `create token` e o `set-credentials`).

**Ambiente pelo nome do contexto:** `prod`/`prd` → PROD; `hml`, `homolog`,
`stg`, `qa` → HML; `dev`, `local`, `kind`, `rancher-desktop` → DEV. Nome
que não se encaixa conta como **PROD**. Dá para reclassificar na interface
(Cluster → Ambiente).

## 4. A tela

Barra lateral, de cima para baixo:

| Seção | Para que serve |
|---|---|
| **Cluster** | Escolhe o contexto. Todo terminal novo nasce preso a ele. Embaixo: **Ambiente** e **Perfil**. Ícone ao lado: abre a pasta do registro de auditoria. "Nenhum (sem cluster)" volta ao uso comum |
| **Operação** | Os playbooks: Auditar cluster, Investigar incidente, Comparar ambientes, Certificados |
| **Projetos** | **+** escolhe a pasta de trabalho (os agentes rodam nela e os relatórios saem nela). Mostra a árvore de arquivos |
| **Shell / Claude** | Abre um terminal (pwsh, PowerShell, cmd, Git Bash) ou um Claude Code |
| **Layout** | 1 terminal, grades 2×2, 3×3, 4×4 (até 16 painéis) |
| **Central** | "Enviar a todos os painéis…": manda o mesmo texto para todos os terminais |
| **Agentes** | Status de cada Claude: *trabalhando*, *concluído*, *precisa de você* (com **Ir**, que leva ao painel) |
| Rodapé | **Conectar ao Claude Code** (registra o MCP do Colmeia) e **Sobre** |

No grid: arraste a aba para dividir ou empilhar; ⧉ destaca o painel numa
janela própria, sem reiniciar o processo. Ao fechar e abrir de novo, a
**Sessão anterior** oferece **Restaurar** (mesmo layout, Claude retoma a
conversa, painéis continuam presos ao mesmo cluster) ou **Começar do zero**.

## 5. Perfis de segurança

| Perfil | O que o agente pode fazer | Onde |
|---|---|---|
| **leitura** | Só ler (`kubectl get/describe/logs/top`, `helm list/status/get`, ler arquivos). Qualquer outra coisa, inclusive `kubectl exec` e edição de arquivos, é negada sem perguntar | **Obrigatório em PROD**; padrão nos playbooks |
| **aprovação** | Lê à vontade; o que altera **pede você** (o painel fica "precisa de você") | Padrão em HML |
| **livre** | Sem restrição de comando, mas continua preso ao cluster | Padrão em DEV |

Em qualquer perfil fica bloqueado: trocar de cluster (`--context` de outro,
`--kubeconfig`, `--server`, `--token`, `--as`, `config use-context`), mudar
`KUBECONFIG` e ler `~/.kube`.

Se a pasta do projeto tiver arquivos com cara de credencial (`*.pem`,
`*.key`, `.env`, `kubeconfig`...), aparece um aviso amarelo. **Não rode
agentes numa pasta com chaves**: use uma pasta limpa, por exemplo
`C:\Users\<você>\colmeia-auditorias`.

## 6. Usos do dia a dia

### 6.1 Auditar um cluster (com agentes)
1. **Projetos → +** → uma pasta limpa.
2. **Cluster** → `aks-app-hml-leitura`.
3. **Operação → Auditar cluster.**

O orquestrador roda a auditoria, agrupa os achados P0/P1 que têm a mesma
causa e abre até 4 agentes de leitura (um por grupo; primeiro o que derruba o
serviço, depois segurança) para achar a causa. Termina com um resumo
priorizado, cada causa marcada como **confirmada** ou **hipótese**. Sem P0 nem
P1, não abre agentes. Você acompanha os agentes no grid. O relatório fica em
`<pasta>\colmeia-relatorios\k8s-<contexto>.md` e `.pdf`.

Regras de todos os playbooks: se a leitura falhar (token vencido,
`Forbidden`), o orquestrador para e pede para renovar o acesso, em vez de
dizer que o cluster está bem; nunca passa de 4 agentes; só recomenda o
comando de correção; e, em recurso gerenciado pelo Argo CD ou Flux, recomenda
a mudança no Git (alterar direto no cluster é desfeito na sincronização).

### 6.2 Investigar um incidente
**Operação → Investigar incidente** → descreva o sintoma ("O que está
acontecendo?", ex.: *"php-worker reiniciando desde 14h e fila crescendo"*).
São abertos até 4 agentes, uma hipótese cada (pods/eventos, rede,
recursos/nós, mudanças recentes). O resultado traz a causa provável, as
evidências, as hipóteses descartadas e os comandos **sugeridos** (nada é
aplicado).

### 6.3 Comparar PROD × HML
**Operação → Comparar ambientes** → escolha o 2º contexto. Sai uma tabela
diferença / risco / recomendação e o arquivo
`comparacao-<a>-x-<b>.md`/`.pdf`. Para comparar com a PROD, a PROD também
precisa de um contexto de leitura (seção 3).

### 6.4 Certificados
**Operação → Certificados**: vencimento dos `Certificate` do cert-manager
(< 14 dias P0, < 30 P1, < 60 P2) e Ingress com TLS fora do cert-manager.

### 6.5 Pedir ao Claude com suas palavras (MCP)
1. Rodapé → **Conectar ao Claude Code** (uma vez).
2. Numa sessão **nova** do Claude (dentro ou fora do Colmeia), peça, por exemplo:

```
Usando o Colmeia, rode k8s_audit no contexto aks-app-hml-leitura. Depois abra
um agente por achado P0/P1 (kube_context aks-app-hml-leitura, profile leitura)
para investigar a causa, e junte tudo num resumo priorizado.
```

Ferramentas disponíveis: `spawn_agents`, `wait_for_agents`,
`read_agent_result`, `send_to_agent`, `list_agents`, `close_agent`,
`k8s_contexts`, `k8s_audit`, `k8s_compare`.

### 6.6 Terminal comum
Escolha o cluster (ou "Nenhum") e clique em **Shell**. Um shell preso ao HML
tem o próprio KUBECONFIG: `kubectl get pods -A` já cai no HML, e um
`use-context` não afeta os outros painéis.

## 7. Auditoria pela linha de comando

Sem janela e sem IA, em ~5 s:

```powershell
$cli = "$env:LOCALAPPDATA\Colmeia\colmeia-cli.exe"
& $cli auditar --contexto aks-app-hml-leitura --pasta C:\Users\<você>\colmeia-auditorias
& $cli auditar --contexto aks-app-hml-leitura --verificacoes pods,eventos --sem-salvar
& $cli comparar aks-app-prod-leitura aks-app-hml-leitura --namespaces default,rabbitmq
```

| Opção | Efeito |
|---|---|
| `--pasta <dir>` | onde criar `colmeia-relatorios\` (padrão: pasta atual) |
| `--verificacoes a,b` | só algumas: `pods`, `recursos`, `seguranca`, `rede`, `disponibilidade`, `certificados`, `eventos`, `armazenamento`, `escala`, `jobs` |
| `--incluir-sistema` | inclui `kube-*`/`cattle-*` nas verificações de boas práticas |
| `--sem-salvar` | só imprime, não grava relatório |

**Código de saída:** `0` sem P0/P1 · `1` há P1 · `2` há P0 · `3` erro,
inclusive leitura que falhou (token vencido, `Forbidden`). Nesse caso o
resumo e o relatório dizem **AUDITORIA INCOMPLETA** e a rodada não entra
no histórico.
Comparar: `0` iguais · `1` há diferenças · `3` erro.

### Agendar (toda segunda às 7h)
```powershell
schtasks /Create /TN "Colmeia auditoria HML" /SC WEEKLY /D MON /ST 07:00 `
  /TR "\"$env:LOCALAPPDATA\Colmeia\colmeia-cli.exe\" auditar --contexto aks-app-hml-leitura --pasta C:\auditorias"
```
Atenção: com o token de 8 h da seção 3, a tarefa agendada sai com código 3
(auditoria incompleta) se o token tiver vencido. Para agendar, é preciso um token de duração maior
ou renová-lo antes da execução.

## 8. Ler o relatório

- **Um arquivo por cluster**, sempre o atual: `k8s-<contexto>.md` e `.pdf`.
  O JSON de cada rodada fica em `historico\` e serve só para a comparação.
- **Severidade:** P0 = fora do ar ou prestes a cair; P1 = risco real, tratar
  logo; P2 = boa prática.
- **"Desde a rodada anterior"** (a partir da 2ª auditoria): novos,
  resolvidos, pioraram, melhoraram.
- **Origem GitOps:** se o recurso vem do Argo CD, o achado diz o app, o
  repositório, o caminho e se o `selfHeal` está ligado. Nesse caso a correção
  vai para o Git; mudar à mão no cluster é desfeito.
- **Credenciais:** o relatório diz onde há senha em texto puro, nunca o valor.
  Secrets nunca são lidos.

## 9. Registro de auditoria

Cada comando de cada agente vai para
`%APPDATA%\Colmeia\auditoria\AAAA-MM-DD.jsonl`, com painel, contexto,
perfil, comando e decisão da guarda (`aprovado`, `perguntar`, `negado`).
Para ver o que foi negado hoje:

```powershell
Get-Content "$env:APPDATA\Colmeia\auditoria\$(Get-Date -Format yyyy-MM-dd).jsonl" |
  ConvertFrom-Json | Where-Object { $_.guarda.decisao -eq 'negado' } |
  Select-Object hora, contexto, entrada
```

## 10. Problemas comuns

| Sintoma | O que fazer |
|---|---|
| Auditoria com erro de autenticação / `Unauthorized` | Token vencido: renovar (seção 3, passo 2) |
| Agente "precisa de você" | Clique em **Ir**: ele espera permissão, uma pergunta ou "Do you trust this folder?" (só você responde) |
| Status do Claude não muda | Hooks não chegam: ver "Pontos incertos" em [WINDOWS.md](WINDOWS.md) |
| `colmeia-cli` não existe na pasta de instalação | Instalador antigo: reinstalar com o atual |
| Saiu `.md` mas não `.pdf` | Edge/Chromium não encontrado; indicar em `COLMEIA_PDF_BROWSER` |
| Agente de leitura não consegue ver X (`Forbidden`) | O `colmeia-leitura` não lê aquele tipo (ex.: IngressRoute, ServiceMonitor). Ampliar o YAML exige aprovação |
| `kubectl exec` negado | Esperado no perfil leitura. Use aprovação, em HML, se for necessário |

## 11. O que ainda não existe

Aviso por Teams/e-mail da auditoria agendada, Azure (custos, NSG) e teste no
Linux da versão atual. Ver [ROADMAP-DEVOPS.md](ROADMAP-DEVOPS.md).
