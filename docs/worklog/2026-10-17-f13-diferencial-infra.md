# F13: fechar as lacunas do diferencial de infraestrutura

- **Data:** 2026-10-17 (começou na noite de 2026-10-16)
- **Status:** concluído no código e testado no cluster local. **Pendente:** rodada real no Azure (login vencido) e no HML (fora da rede), que dependem do usuário
- **Arquivos tocados:** `src-tauri/src/{k8s,report,cli,mcp,agents,app,lib,kube,playbooks,main}.rs`, `src-tauri/src/bin/colmeia-cli.rs`, **novos** `src-tauri/src/azure.rs` e `src-tauri/src/avisos.rs`, `docs/k8s/colmeia-leitura.yaml`, `docs/{DEVOPS,ROADMAP-DEVOPS,MERCADO}.md`, `docs/worklog/2026-10-16-pendencias.md`

## Objetivo
Pedido do usuário: "implemente tudo que falta para tornar diferencial". A
avaliação anterior (conversa de 2026-10-16) apontou 7 lacunas na camada de
infraestrutura, que é o que distingue o Colmeia do mercado:

1. pontos cegos no HML (Forbidden em Traefik, ServiceMonitor, KEDA, RBAC, PVs);
2. achado sem identidade estável ("resolvido + novo" ao mudar o título);
3. agendamento sem aviso;
4. só Kubernetes (metade dos usos do APP é Azure);
5. pouca validação real;
6. teto de agentes só no prompt;
7. pesquisa de mercado desatualizada.

## Plano executado
1. **Regra estável** (`Finding.regra`, `<verificação>.<problema>`): `finding()` recebe a regra e tira a verificação do prefixo. Troca das 44 chamadas por script (conferido: só substituiu `C` ou o nome da verificação). `key()` = regra + recurso. Relatório antigo sem `regra` → `diff` usa a identidade antiga dos dois lados. Mesma regra para variações do mesmo problema: `disponibilidade.replicas` (0 de 2 e 1 de 2), `certificados.validade` (vencendo e vencido); a comparação passa a dizer "melhorou/piorou".
2. **Pontos cegos:** verificações novas `trafego` (IngressRoute v2 e v3), `monitoracao` (ServiceMonitor/PodMonitor sem alvo ou com porta errada), `rbac` (cluster-admin, papel curinga, SA `default`); `escala` ganhou KEDA (alvo inexistente, não pronto, pausado, conflito com HPA); `armazenamento` ganhou PVs (Released, Failed, Available > 7 dias). Recursos **opcionais** (`OPTIONAL`): sem CRD → nota "não se aplica"; sem permissão → só as verificações que dependem deles saem como `parciais`, fora da comparação, e a rodada continua válida (antes, qualquer Forbidden invalidava a rodada inteira). `docs/k8s/colmeia-leitura.yaml` ganhou a leitura desses tipos.
3. **Teto de agentes no código:** `Playbook::max_agents()` (4, 4, 3, 1) vira `SpawnRequest.agent_budget`; o app registra id → (teto, usados) e põe `COLMEIA_ORQUESTRADOR_ID` no orquestrador; o `colmeia mcp` repassa só o id; `agents::spawn` reserva depois de validar tudo. O prompt usa o mesmo número (`{n}`), conferido por teste. Orquestrador retomado de sessão: teto 0.
4. **Avisos** (`avisos.rs`): `--avisar teams,email`, `--avisar-quando problemas|sempre`. "problemas" = P0/P1 novo ou que piorou, ou auditoria incompleta (primeira rodada: qualquer P0/P1). Teams: Adaptive Card para o gatilho de webhook do Workflows. E-mail: RFC 5322, assunto e corpo em base64 UTF-8. Envio pelo `curl` com `--config -` (URL do webhook e senha pela entrada padrão, nunca na linha de comando). Configuração por variáveis de ambiente, conferida **antes** da auditoria. Aviso que falha → código 3.
5. **Azure** (`azure.rs`): `colmeia auditar-azure` e ferramenta MCP `azure_audit`. Verificações `discos`, `ips`, `nsg`, `postgres` (com regras de firewall), `storage`. `Report.alvo` (Kubernetes/Azure) muda título, rodapé e prefixo do arquivo (`azure-<assinatura>`).
6. **Mercado:** pesquisa na web, seção "Atualização 2026-10-17" no `MERCADO.md`.
7. Documentação (`DEVOPS.md`, `ROADMAP-DEVOPS.md`), build do instalador.

**Desvio do plano:** `az disk list` (az 2.89.1) passou a exigir `--resource-group`. Em vez de um comando do `az` por tipo, a coleta usa `az rest --method get` na API do Resource Manager com versão fixa e `nextLink` (só host `management.azure.com`): um formato estável e um único método HTTP no código.

## Problemas encontrados

### Pod de Job de CronJob mudava de identidade a cada execução (bug anterior, achado no teste real)
- **Sintoma:** duas auditorias seguidas do `rancher-desktop` (02:45:16 e 02:46:24 UTC) mostraram "1 novo, 1 resolvido": `pods.failed` em `Job colmeia-teste/backup-29870085` e depois em `Job colmeia-teste/backup-29870086`.
- **Causa raiz:** `pod_owner_label` parava no Job dono do pod; o Job de um CronJob tem o minuto agendado no nome. Os eventos já subiam até o CronJob (`job_label`), a verificação de pods não.
- **Como cheguei nela:** comparação dos JSON do `historico/` (regra e recurso dos novos e resolvidos); teste `pod_de_job_de_cronjob_tem_o_cronjob_como_recurso` falhou com `left: "Job app/backup-29870085"`, `right: "CronJob app/backup"`.
- **Solução:** `pod_owner_label(pod, jobs)` usa `job_label` para dono Job (o mesmo do `event_object`, que passou a chamar `pod_owner_label`); `pods` também lê `jobs`.
- **Prevenção:** o teste acima; nas rodadas reais seguintes o recurso é sempre `CronJob colmeia-teste/backup`.

### Login do Azure vencido virava 5 erros iguais
- **Sintoma:** `auditar-azure` com o token vencido (`AADSTS70043`, acesso condicional da cliente de 2 h) listava 5 "leitura falhou" idênticas.
- **Causa raiz:** `az account list` responde do cache local mesmo com o token vencido; só as chamadas à API falham.
- **Solução:** se todas as leituras falham por login, um erro só: "login do Azure vencido ou ausente: rode `az login`" (código 3, nada gravado).
- **Prevenção:** teste `login_vencido_vira_uma_mensagem_que_diz_o_que_fazer`.

### Ajuda da CLI sem recuo na primeira linha das variáveis
- `"\` no início de `ENV_HELP` (continuação de string do Rust) comia também o recuo da linha seguinte. Corrigido abrindo a string direto no texto.

### Testes do e-mail: "curl (67) Login denied"
- Defeito do **servidor SMTP falso** do teste, não do Colmeia: ele respondia `235` direto ao `AUTH PLAIN` sem credencial, quando o protocolo é `334` (desafio) e depois as credenciais. Corrigido no mock; o curl autenticou e a senha com `"` e `\` chegou intacta.

## Testes feitos
| # | O que testa | Comando / como | Resultado |
|---|---|---|---|
| 1 | Linha de base | `cargo test --workspace` antes de mexer | ✅ 97 testes |
| 2 | Suíte inteira depois | `cargo test --workspace` | ✅ 121 (97 + 17 + 5 + 2) |
| 3 | Testes novos (26) | regra estável, opcionais/parciais, trafego, monitoracao, KEDA, rbac, PVs, diff com título novo, diff com JSON antigo, parcial fora do diff, teto de agentes (app e prompt), Azure (6), avisos (5), CLI | ✅ |
| 4 | Testes pegam regressão | desligar a compatibilidade com JSON antigo em `diff` | ✅ o teste falhou; código restaurado |
| 5 | Verificações novas num cluster real | cenário em `colmeia-teste-f13` no `rancher-desktop` (IngressRoute quebrada, cluster-admin, papel curinga na SA default, PV Released) + `colmeia-cli auditar` (admin) | ✅ os 6 problemas plantados apareceram, com regra; notas "não se aplica" para Prometheus Operator, cert-manager e KEDA |
| 6 | Sem permissão → parcial, não incompleta | ServiceAccount `colmeia-leitura` com o papel antigo (token de 1 h) | ✅ `parciais: trafego, armazenamento, rbac`, cada Forbidden explicado, sem "INCOMPLETA", rodada no histórico |
| 7 | Permissão nova | `kubectl apply -f docs/k8s/colmeia-leitura.yaml` no `rancher-desktop` + mesma auditoria | ✅ sem parciais, mesmos números do admin (2 P0 · 12 P1 · 18 P2); `can-i delete` e `can-i get secrets` = no |
| 8 | Parcial não vira "novo" depois | comparação da rodada 7 com a 6 | ✅ "0 novo(s), 0 resolvido(s)" |
| 9 | Identidade do CronJob | 4 rodadas reais depois da correção; entre a 3ª e a 4ª o Job trocou de `backup-29870088` para `backup-29870093` | ✅ sempre `CronJob colmeia-teste/backup`; "0 novo(s), 0 resolvido(s)" |
| 10 | Aviso "problemas" sem nada novo | `--avisar teams,email` | ✅ "Sem aviso: nada novo de P0/P1" |
| 11 | Aviso Teams e e-mail | servidores falsos HTTP e SMTP em 127.0.0.1, `--avisar-quando sempre` | ✅ Adaptive Card recebido; e-mail com 2 destinatários, UTF-8 certo, AUTH com a senha intacta |
| 12 | Segredo fora das saídas | grep da URL do webhook na saída; arquivos temporários | ✅ 0 ocorrências; nenhum arquivo sobrando |
| 13 | Configuração faltando | `--avisar teams` sem `COLMEIA_TEAMS_WEBHOOK` | ✅ para antes de auditar, diz a variável, código 3 |
| 14 | MCP por stdio | `initialize`, `tools/list`, `k8s_audit` (trafego, rbac, monitoracao), `azure_audit` com verificação inválida | ✅ `azure_audit` listada; achados com regra; inválida recusada |
| 15 | Azure com login vencido | `colmeia-cli auditar-azure` | ✅ um erro "rode `az login`", código 3, nada gravado |
| 16 | Clippy | `cargo clippy --workspace --all-targets` | ⚠️ 3 avisos, todos em código anterior (`literal_secret_in_script`, `check_availability`, `pane.rs`); não mexidos |
| 17 | Build do instalador | `npm run tauri build` | ✅ `nsis\Colmeia_0.1.0_x64-setup.exe` (1,90 MiB) e `msi\Colmeia_0.1.0_x64_en-US.msi`, 23:54 |
| 18 | Binário de release | `target\release\colmeia-cli.exe auditar ... --verificacoes trafego,rbac,armazenamento` e `auditar-azure` | ✅ código 1 (há P1); Azure: "rode `az login`" |

**Não coberto (precisa do usuário):**
- **Azure real:** o login venceu (`AADSTS70043`). Rodar `az login` e `colmeia-cli auditar-azure`. As verificações foram testadas com JSON no formato do Resource Manager, não com a resposta real da Cliente.
- **HML:** sem rede (`aks-app-hml-dns-...azmk8s.io: no such host`, provavelmente fora da VPN). A permissão nova do `colmeia-leitura.yaml` **não foi aplicada no HML** (é escrita no cluster: decisão do usuário).
- **Teto de agentes de ponta a ponta:** só por testes; precisa do app novo instalado e de um playbook rodando.
- **Teams/SMTP reais:** testados com servidores falsos; falta um webhook e um SMTP de verdade.
- **Linux:** nada rodou no Linux nesta fase.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Regra explícita em cada `finding()` | ✅ | identidade decidida por quem escreve a verificação; o título fica livre |
| Regra derivada do título | ❌ | mudar o texto mudaria a regra: o problema que se queria resolver |
| Forbidden em recurso opcional → verificação parcial | ✅ | o resto da rodada continua valendo; sem isso o HML atual sairia sempre "incompleto" |
| Forbidden → rodada incompleta (como antes) | ❌ | um tipo sem permissão apagava o histórico inteiro |
| `az rest` no Resource Manager | ✅ | formato estável; uma chamada por tipo; só GET |
| `az disk list`, `az network ...` | ❌ | muda entre versões (`disk list` exigiu `-g` no 2.89) |
| `az graph query` | ❌ | exige extensão instalada |
| Teto por id registrado no app | ✅ | o número não vem do processo chamador |
| Teto passado em variável de ambiente para o MCP | ❌ | o app teria de confiar no que o MCP diz |
| Envio por `curl` com `--config -` | ✅ | sem dependência nova; segredo fora da linha de comando |
| Crate HTTP/SMTP (reqwest, lettre) | ❌ | dependências grandes para duas requisições; binário pequeno é requisito |
| Avisar só o novo/piorado | ✅ | a auditoria semanal não repete o mesmo P1 toda semana |

## Estado final
- `colmeia-cli auditar --contexto <ctx> --avisar teams,email`, `colmeia-cli auditar-azure [--assinatura X]`, MCP `azure_audit`; detalhes em `docs/DEVOPS.md`.
- `rancher-desktop`: o `colmeia-leitura-nos` ficou com a permissão nova (cluster local de testes). O cenário `colmeia-teste-f13` (namespace, ClusterRoleBinding, ClusterRole, PV) e o kubeconfig temporário com o token foram apagados no fim.
- Instalador: `target\release\bundle\nsis\Colmeia_0.1.0_x64-setup.exe` (a versão continua 0.1.0; nada foi commitado nem publicado).
- Diagrama: `excalidraw/13-diferencial-infra.excalidraw` (39 elementos, gerador `gerar_13_diferencial_infra.py`).

## Pendências
- [ ] Usuário: `az login` e uma rodada real `colmeia-cli auditar-azure`.
- [ ] Usuário: no HML (com VPN), decidir aplicar o `docs/k8s/colmeia-leitura.yaml` novo (escrita) e rodar a auditoria com o contexto de leitura.
- [ ] Usuário: criar o fluxo de webhook do Teams (Workflows) e/ou dados do SMTP, e testar `--avisar`.
- [ ] Usuário: instalar o instalador novo e rodar um playbook para ver o teto de agentes.
- [ ] Custos e reservas do Azure (Cost Management).
- [ ] Azure e avisos pela interface (hoje: CLI e MCP).
- [ ] Rodar a suíte no Linux.

## 2026-10-17: documentação, manual novo e roteiro de testes
Pedido do usuário: roteiro dos próximos testes num `.md`, documentação
atualizada, manual novo, commit e push.
- `docs/testar_oque_foi_feito_em_17-10-2026.md`: 7 blocos (instalar, Azure,
  HML antes/depois da permissão, Teams, e-mail, teto de agentes,
  agendamento), cada um com comando e resultado esperado, e uma tabela para o
  usuário anotar o retorno.
- `docs/MANUAL.md` reescrito (14 seções: Azure, avisos, verificações novas,
  parciais, teto de agentes, agendamento com os limites de token de 8 h e de
  login de 2 h) e `docs/MANUAL.pdf` (8 páginas) regenerado.
- `scripts/manual-pdf.py`: o gerador do PDF (2ª vez que foi preciso; o
  worklog do manual anterior pedia um script se virasse rotina).
- `docs/REGRAS.md`: seções 7b (Azure) e 7c (avisos), teto de agentes imposto
  pelo app, regra estável, verificações parciais; números de linha
  refeitos para 2026-10-17.
- `README.md` e `docs/ARQUITETURA.md`: Azure, avisos, módulos `azure.rs` e
  `avisos.rs`, download pela página de Releases.
- **Problema no PDF:** `problemas\|sempre` dentro de código numa tabela saía
  com a barra invertida (o Python-Markdown não trata `\|` dentro de código).
  Troquei por `<problemas ou sempre>`. Também corrigi uma referência de seção
  (parciais → seção 11).
- **Conferido:** as 8 páginas renderizadas e lidas; acentos, tabelas e
  blocos de código corretos; referências cruzadas do roteiro de testes batem
  com as seções do manual.
- Sem diagrama novo: só documentação, sem fluxo novo (o fluxo está no
  `13-diferencial-infra.excalidraw`).
