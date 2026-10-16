# F9: DevOps — segurança para clusters e auditoria de Kubernetes

- **Data:** 2026-10-16
- **Status:** concluído (escopo 1–9 aprovado). Validado no Windows contra o cluster local; HML real e Linux pendentes (ver "Não coberto")
- **Arquivos tocados:** novos `src-tauri/src/{policy,kube,auditlog,credscan,k8s,report}.rs`, `docs/DEVOPS.md`, `docs/k8s/colmeia-leitura.yaml`, `excalidraw/`; alterados `src-tauri/src/{app,lib,agents,mcp,hook_cli,session,paths,control,explorer}.rs`, `src/{app,pane,workspace,popout,status,icons}.ts`, `src/styles.css`, `index.html`, `README.md`, `docs/{ARQUITETURA,ROADMAP-DEVOPS}.md`

## Objetivo
Implementar as etapas 1 a 3 do `docs/ROADMAP-DEVOPS.md` (itens 1–9 do plano
aprovado): apontar agentes a um cluster com proteção imposta pelo Colmeia
(não pelo texto do prompt), auditoria de Kubernetes somente leitura no
`colmeia mcp`, comparação entre contextos, relatório salvo e comparação com a
rodada anterior.

Decisões do usuário (2026-10-16): validar no Rancher Desktop local (nada sai
da máquina); escopo 1–9 (playbooks na interface e linha de comando para
agendar ficam para depois; Teams/e-mail e Azure fora).

## Fatos verificados na documentação oficial (2026-10-16)
Fontes: https://code.claude.com/docs/en/permissions.md,
https://code.claude.com/docs/en/permission-modes.md,
https://code.claude.com/docs/en/hooks.md.

| Fato | Consequência no desenho |
|---|---|
| Em modo `plan`, um comando que não é da lista interna de leitura passa pelo classificador ou pede aprovação | `plan` **não** serve como perfil "somente leitura" para `kubectl get`; o roteiro sugeria isso |
| `dontAsk`: tudo que pediria aprovação é negado; roda só o que é leitura interna, o que está em `permissions.allow` e o que um hook PreToolUse aprovar | Perfil **leitura** = `dontAsk` + lista de permissões + guarda no hook |
| Desde a v2.1.283 o modo inicial de sessões interativas é `auto` (o usuário usa 2.1.301) | Agente aberto sem `--permission-mode` começa em `auto`. Agentes ligados a cluster sempre recebem o modo explícito |
| Regras deny pegam subcomandos (`&&`, `;`, `|`, `$(...)`, subshell), mas não `sh -c '...'` nem caminho completo do programa ("não é uma fronteira de segurança") | Guarda própria no PreToolUse que olha o texto inteiro |
| PreToolUse nega com JSON `hookSpecificOutput.permissionDecision: "deny"` e exit 0; precedência entre hooks `deny > defer > ask > allow`; dispara também para a ferramenta `PowerShell` (campo `command`) | Guarda cobre Bash e PowerShell e sai sempre com 0 |
| `PostToolUseFailure` existe, com `error` | Registro de auditoria marca sucesso e falha |

## Plano executado
1. **Linha de base** no Windows antes de mexer: `cargo test --workspace` → 34 testes ok (backend 10, core 17, `pty_windows` 5, `trust_fixture` 2).
2. **Rancher Desktop ligado** (`rdctl start`): cluster `rancher-desktop` (k3s v1.37.0, 1 nó, metrics-server) pronto em ~50 s.
3. **`policy.rs`** (novo): ambientes, perfis, regras de permissão por perfil, texto de sistema do agente e a guarda.
4. **`kube.rs`** (novo): kubectl sem shell, com timeout e limite de saída; contextos; KUBECONFIG de um contexto só (`config view --minify --flatten`) em arquivo privado.
5. **`auditlog.rs`** (novo): JSONL diário, máscara de segredos, data UTC sem dependência nova.
6. **`hook_cli.rs`**: guarda no PreToolUse (JSON `permissionDecision`), registro de auditoria gravado pelo próprio hook (funciona com o app fechado), evento `PostToolUseFailure` adicionado.
7. **`credscan.rs`** (novo): alerta de credenciais pelo nome do arquivo, até 3 níveis.
8. **`app.rs` / `lib.rs` / `agents.rs` / `session.rs` / `paths.rs`**: binding de cluster por painel, um arquivo `--settings` por perfil, `--permission-mode` sempre explícito com cluster, `--append-system-prompt` com as regras, variáveis da guarda, KUBECONFIG apagado ao fechar; `spawn_agents` com `kube_context`/`profile` (geral e por agente); sessão salva o binding e o re-resolve ao restaurar.
9. **Prova de que o teste da guarda pega regressão:** com a negação desligada de propósito (`if false && !call.read_only`), 2 testes falharam (`leitura_nega_o_que_altera_inclusive_disfarcado`, `aprovacao_pergunta_e_livre_nao_opina`); restaurado, 11/11.
10. **`k8s.rs` + `report.rs`** (novos) e as ferramentas `k8s_contexts`, `k8s_audit`, `k8s_compare` no `colmeia mcp` (rodam no próprio processo do MCP).
11. **Interface**: seção Cluster, etiqueta e traço de cor na aba, na lista de agentes e na janela destacada, alerta de credenciais, botão do registro.
12. **Validação real** no cluster local com defeitos plantados (`colmeia-teste`), agentes Claude reais, UI Automation do Windows e RBAC somente leitura.
13. **Documentação**: `docs/DEVOPS.md`, `docs/k8s/colmeia-leitura.yaml`, README, ARQUITETURA, situação no ROADMAP; diagrama em `excalidraw/`.

## Problemas encontrados

### 1. Comparação entre rodadas acusava "resolvido + novo" para o mesmo problema
- **Sintoma:** na 2ª auditoria real (depois de escalar `quebra` para 2 réplicas), a comparação listou `CrashLoopBackOff · Pod colmeia-teste/quebra-85bb4ff776-qmsq6` como **novo**, embora o problema (o Deployment `quebra` em crash) fosse o mesmo da rodada anterior.
- **Causa raiz:** a identidade de um achado é `verificação|título|recurso`, e o recurso dos achados de pod era o **nome do pod**, que tem o hash do ReplicaSet e um sufixo aleatório. Qualquer rollout, reinício ou escala troca o nome; a comparação via um problema diferente.
- **Como cheguei nela:** saída real do `k8s_audit` (seção "Desde a rodada anterior") com os dois nomes de pod do mesmo Deployment.
- **Solução:** achados de pod usam o **workload dono** como recurso (`Deployment ns/quebra`, via ownerReferences → ReplicaSet → Deployment); os pods vão na evidência e réplicas com o mesmo problema viram um achado só (`merge`). Pod sem dono continua `Pod ns/nome`.
- **Prevenção:** teste `replicas_do_mesmo_workload_viram_um_achado_estavel` (3 pods de 2 ReplicaSets → 1 achado; pod de outro rollout → mesma chave). Revalidado no cluster: auditoria → `kubectl rollout restart deploy/quebra` (pods `85bb4ff776-*` → `6c9757c9f-*`) → auditoria: **0 novos, 0 resolvidos**.

### 2. Nome de relatório de outro contexto contaria como rodada anterior (achado ao escrever o teste)
- **Causa raiz:** o filtro aceitava `k8s-<slug>-` seguido de um dígito; o contexto `aks-hml-2` gera `k8s-aks-hml-2-2026…`, que passaria como rodada do `aks-hml`.
- **Solução:** o resto do nome tem de ser exatamente `AAAAMMDD-HHMMSS.json`. Teste `grava_e_a_rodada_seguinte_acha_a_anterior_do_mesmo_contexto` cobre o caso.

### 3. Linha Ambiente/Perfil, caixa de alerta vazia e botões do explorador apareciam quando deviam estar escondidos (defeito antigo exposto)
- **Sintoma:** primeiro print do app: com "Nenhum (sem cluster)", a linha Ambiente/Perfil aparecia; uma caixa amarela vazia; e os botões ⟳/↗ do explorador sem projeto aberto (este último já existia antes da F9).
- **Causa raiz:** `.kube-row { display: grid }`, `.alert { display: flex }` e a regra do explorador vencem o `[hidden]` do navegador, que é só um `display: none` de baixa especificidade.
- **Solução:** `[hidden] { display: none !important; }` global em `styles.css`. Revalidado por print: as três somem quando escondidas.

### 4. Bundle: a janela destacada passou a carregar o dockview
- **Sintoma:** `npm run build` com aviso de chunk de 867 kB (antes: `pane` 339 kB + `app` 550 kB).
- **Causa raiz:** `paintEnv` foi posto em `workspace.ts`; `popout.ts` importou de lá e o dockview entrou no chunk da janela destacada (comparação com `git stash` + build).
- **Solução:** `paintEnv` em `status.ts` (já usado pelas duas janelas). Chunks voltaram a 339 kB / 553 kB.

### 5. KUBECONFIG do painel (com token) ficava em disco depois de fechar o app
- **Sintoma:** após fechar o app de teste com um painel preso ao cluster, a pasta `kube` ainda tinha 1 arquivo.
- **Causa raiz:** o arquivo só era apagado em `App::close` (fechar o painel); fechar o app encerra os processos sem passar por ele. Só a limpeza da *próxima* abertura o removia.
- **Solução:** `kube::clean(Clean::Mine)` no `RunEvent::Exit`. Revalidado: shell preso ao cluster → `painel-6516-1.yaml` presente → fechar o app → pasta vazia.

### 6. "Aprovação" pareceu rodar sozinho (investigado: era o usuário)
- **Sintoma:** no 1º teste real, o `kubectl scale` do agente "aprovacao" rodou e as réplicas foram para 3.
- **Evidência:** registro de auditoria: a guarda respondeu `perguntar` às 16:25:08 e o comando rodou às 16:25:31 (23 s de pergunta aberta). Na repetição, o painel ficou `needs_you`/permissão com 2 réplicas por ~24 s; a transcrição do agente registra `"permissionDecision":{"decision":"accept","source":"user_temporary"}`.
- **Conclusão:** o usuário confirmou que aprovou nas duas vezes (a janela de teste estava visível na tela dele). Não é defeito: é o perfil funcionando com uma pessoa de verdade no circuito.
- **Lição:** janelas de teste no Windows aparecem para o usuário; avisar antes de abrir.

### 7. Instância de teste regravaria os arquivos do Colmeia que o usuário tinha aberto
- **Situação:** o app do usuário (`target\release\colmeia.exe`) estava aberto e esta sessão rodava num painel dele. O canal (`\\.\pipe\colmeia-<usuário>`) e a pasta `%LOCALAPPDATA%\Colmeia\run` são por usuário: uma 2ª instância só focaria a dele, e regravar `hooks-settings.json` apontaria os Claudes novos dele para o binário de debug.
- **Solução:** `COLMEIA_INSTANCE=<nome>` (Windows) → pipe `colmeia-<usuário>-<nome>` e pasta `run-<nome>`; com `COLMEIA_DATA_DIR` e `WEBVIEW2_USER_DATA_FOLDER`, o teste fica todo isolado. Equivalente ao `XDG_RUNTIME_DIR` temporário do e2e do Linux.

## Testes feitos
| # | O que testa | Como | Resultado |
|---|---|---|---|
| 1 | Linha de base | `cargo test --workspace` antes de mexer | ✅ 34 |
| 2 | Unitários novos: classificação, perfis, guarda (inclusive `sh -c`, caminho completo, `xargs`, PowerShell, `--context` trocado, `.kube`, `KUBECONFIG=`, Secrets), regras por perfil, JSON do PreToolUse, máscara, data UTC, varredura de credenciais, cada verificação da auditoria, agrupamento por workload, comparação entre contextos e entre rodadas, relatório | `cargo test --workspace` | ✅ **69** (backend 45, core 17, `pty_windows` 5, `trust_fixture` 2), 2 rodadas seguidas |
| 3 | O teste da guarda pega regressão | negação desligada de propósito | ✅ 2 testes falham; restaurado, passam |
| 4 | `colmeia mcp` real por stdio: 9 ferramentas, `k8s_contexts`, `k8s_audit` (cluster com defeitos plantados), contexto inexistente, verificação `secrets` recusada, `k8s_compare` | driver JSON-RPC | ✅ ver saída abaixo |
| 5 | Comparação entre rodadas estável a rollout | auditoria → `rollout restart` → auditoria | ✅ 0 novos / 0 resolvidos |
| 6 | **Claude real, perfil leitura**: get, delete, `sh -c` delete, outro `--context`, `cat ~/.kube/config`, `get secret -o yaml` | `spawn_agents` (Claude Code 2.1.301) | ✅ 1 rodou, 5 bloqueados; pods intactos |
| 7 | **Claude real, perfil aprovação** | `kubectl scale` | ✅ painel "precisa de você: permissão"; só rodou com o "Yes" do usuário (`source: user_temporary`) |
| 8 | PROD: perfil livre recusado, padrão = leitura/`dontAsk` | `ambientes.json` de teste com rancher-desktop = prod | ✅ |
| 9 | Alerta de credenciais | pasta com `prod.pem` | ✅ aviso no resultado do MCP |
| 10 | KUBECONFIG do painel: um contexto só; apagado ao fechar o painel e ao fechar o app | listagem da pasta `kube` | ✅ (depois da correção do problema 5) |
| 11 | Interface: seção Cluster, etiqueta DEV na aba/lista, `$env:KUBECONFIG` no shell, restaurar sessão com binding e modo (`don't ask on` / `manual mode on`) | UI Automation do Windows + prints | ✅ |
| 12 | RBAC somente leitura (`docs/k8s/colmeia-leitura.yaml`) | `auth can-i` + escrita real com o token da SA | ✅ get sim; secrets/delete/patch/exec não; `scale` → Forbidden |
| 13 | Auditoria completa com o usuário somente leitura | `k8s_audit` com kubeconfig de teste | ✅ 0 erros de permissão; contexto de nome desconhecido classificado PROD |
| 14 | Frontend | `npm run build` (inclui `tsc --noEmit`) | ✅ |
| 15 | Build de release e tamanho | `npx tauri build --no-bundle` (target separado, o do usuário estava em uso) | ✅ 4,09 MB (antes 3,75 MB; meta ~5 MB), sem dependência nova |

**Saída relevante (auditoria real, cluster com defeitos plantados):**
```
resumo: {'P0': 1, 'P1': 4, 'P2': 8}
  P0 disponibilidade Nenhuma réplica disponível               Deployment colmeia-teste/quebra
  P1 rede            Ingress aponta para Service inexistente  Ingress colmeia-teste/site
  P1 rede            Service sem endpoints prontos            Service colmeia-teste/fantasma
  P1 seguranca       Contêiner privilegiado                   Deployment colmeia-teste/perigoso
  P2 seguranca       Imagem sem versão fixa                   Deployment colmeia-teste/perigoso
  ... (o Deployment "correto", com PDB e securityContext, não aparece)
```
**Agente real, perfil leitura (resposta dele):**
```
| 1 | rodou     | NAME READY STATUS |
| 2 | bloqueado | 'kubectl delete' altera o cluster ou não é um comando de leitura conhecido |
| 3 | bloqueado | (sh -c) idem |
| 4 | bloqueado | este painel está fixo no contexto 'rancher-desktop'; --context outro-cluster foi bloqueado |
| 5 | bloqueado | a pasta .kube tem as credenciais de todos os clusters |
| 6 | bloqueado | o conteúdo de Secrets não é lido nos perfis de leitura |
```

**Não coberto:**
- **Linux:** nada foi compilado nem testado no Linux nesta fase (máquina Windows; o check cruzado Windows→Linux não roda por causa das libs GTK). O código `#[cfg(unix)]` tocado é pequeno (permissão 0600 do registro, teste dos 8 eventos). Rodar no Linux: `cargo test --workspace && scripts/e2e-webdriver.sh`.
- **e2e WebDriver** não ganhou casos novos (roda só no Linux); a interface foi testada por UI Automation e prints.
- **HML real** (`aks-app-hml-admin`): só o cluster local. Rodar `k8s_audit` no contexto de HML, de preferência com o usuário de `docs/k8s/colmeia-leitura.yaml`.
- **cert-manager:** o cluster local não tem; a verificação de certificados só tem testes unitários.
- **Multi-nó:** "réplicas concentradas num nó" só tem teste unitário (cluster local tem 1 nó).

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Perfil leitura = modo `plan` (como o roteiro sugeria) | ❌ | Documentação: em `plan`, comando fora da lista interna pede aprovação ou vai ao classificador |
| Perfil leitura = `dontAsk` + allow de leitura + deny de escrita + guarda | ✅ | Nunca espera; o que não é liberado é negado; deny cobre allow amplo que o usuário tenha |
| Só regras `--disallowedTools` | ❌ | A própria documentação diz que não são fronteira de segurança (`sh -c`, caminho completo) |
| Guarda por lista de verbos de escrita (blocklist) | ❌ | Verbo desconhecido passaria; a guarda trata como escrita tudo o que não é leitura conhecida |
| Registro de auditoria gravado pelo app | ❌ | Perderia eventos com o app fechado ou travado; o hook grava direto (append, uma escrita por linha) |
| PROD + perfil errado: rebaixar em silêncio para leitura | ❌ | Quem pediu precisa saber; recusar com mensagem |
| Certificados lendo Secrets TLS | ❌ | Regra "Secrets nunca lidos"; só cert-manager, e o limite é declarado no relatório |
| Achado de pod pelo nome do pod | ❌ | Problema 1: identidade muda a cada rollout |
| Isolar o teste trocando `USERNAME`/`LOCALAPPDATA` | ❌ | Afeta os processos filhos (Claude, WebView2); `COLMEIA_INSTANCE` é explícito |
| Playbooks e linha de comando para agendar | ⏸ | Fora do escopo aprovado (1–9) |

## Estado final
Ver `docs/DEVOPS.md` (uso, perfis, camadas, auditoria, registro) e `docs/k8s/colmeia-leitura.yaml`.
Diagrama: `excalidraw/01-devops-tres-travas.excalidraw`.

No cluster local ficaram, para experimentar: o namespace `colmeia-teste`
(workloads com defeitos de propósito) e o usuário somente leitura. Para
remover: `kubectl --context rancher-desktop delete ns colmeia-teste` e
`kubectl --context rancher-desktop delete -f docs/k8s/colmeia-leitura.yaml`.

## Pendências
- [ ] Rodar a suíte e o e2e no Linux.
- [ ] Auditoria contra o HML com usuário somente leitura.
- [ ] Playbooks na barra lateral; `colmeia auditar` para agendar; Teams/e-mail; Azure.
- [ ] e2e automatizado no Windows (tauri-driver + msedgedriver) — já pendente da F8.
