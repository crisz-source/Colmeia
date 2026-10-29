# Diagramas (Excalidraw)

Abra os `.excalidraw` na extensão Excalidraw do VS Code. Para regenerar ou
fazer um novo: edite a seção DIAGRAMA do `gerar_NN_*.py` correspondente e rode
`python gerar_NN_*.py <arquivo.excalidraw>` (valida ids, ligações e tamanho).

| Arquivo | Gerador | Assunto |
|---|---|---|
| `01-devops-tres-travas.excalidraw` | `gerar_01_devops.py` | F9: agente preso a um cluster, as três travas (regras do Claude Code, guarda do Colmeia, usuário só leitura), registro de auditoria e auditoria pronta |
| `02-segurancas-colmeia.excalidraw` | `gerar_02_segurancas.py` | Todas as proteções do Colmeia: canal só do usuário, o que o orquestrador pode, o que o agente pode, o que fica anotado |
| `03-playbooks.excalidraw` | `gerar_03_playbooks.py` | F10: playbook — coordenador sem acesso ao cluster, auditoria pronta, agentes só de leitura, laudo |
| `04-rotina-diaria.excalidraw` | `gerar_04_rotina_diaria.py` | Proposta: rotina diária — coordenador, checagem de pods (código), investigadores por pod com problema, agente de custos Azure, relatório |
| `05-colmeia-cli.excalidraw` | `gerar_05_colmeia_cli.py` | colmeia-cli: quem chama, o que lê, relatório e código de saída (0/1/2/3) |
| `06-gitops-hml.excalidraw` | `gerar_06_gitops.py` | GitOps no HML: o Argo CD desfaz mudança manual nas aplicações; infraestrutura instalada só com Helm |
| `07-teste-real-hml.excalidraw` | `gerar_07_teste_hml.py` | F11: primeiro teste no HML real — usuário só leitura, achados (senhas à vista, Services vazios, nó apertado), melhorias de precisão |
| `06-correcao-colmeia-cli.excalidraw` | `gerar_06_correcao_cli.py` | Correção: colmeia-cli fora do instalador (instalador velho) e `--help` com código 3 |
| `08-auditoria-incompleta.excalidraw` | `gerar_08_auditoria_incompleta.py` | Correção: token vencido fazia a auditoria sair "0 achados, código 0"; agora é código 3, aviso de incompleta e fora do histórico |
| `09-mudanca-para-c.excalidraw` | `gerar_09_mudanca_para_c.py` | Projeto sai do OneDrive para `C:\Colmeia`: copiar, conferir, compilar, apagar a cópia antiga |
| `10-auditar-regras.excalidraw` | `gerar_10_auditar_regras.py` | Playbook Auditar: parar se a leitura falhou, agrupar por causa, até 4 agentes, confirmada/hipótese, GitOps |
| `11-camadas-de-regras.excalidraw` | `gerar_11_camadas_de_regras.py` | As camadas de regras (prompt, permissões, guarda, KUBECONFIG próprio, RBAC); detalhe em `docs/REGRAS.md` |
| `12-icone-novo.excalidraw` | `gerar_12_icone_novo.py` | Ícone novo (abelha no hexágono): fundo removido, tamanhos gerados, telas do instalador e o build que não percebia ícone novo |
| `13-diferencial-infra.excalidraw` | `gerar_13_diferencial_infra.py` | F13: o que distingue o Colmeia: lê cluster e Azure, audita só lendo (parcial quando falta permissão), histórico com nome fixo por problema, relatório e aviso só do que é novo |
| `14-azure-acento.excalidraw` | `gerar_14_azure_acento.py` | Bug na primeira auditoria Azure real: tag com acento chegava em cp1252 pelo stdout do `az`; correção com `--output-file` |
| `15-auditar-azure.excalidraw` | `gerar_15_auditar_azure.py` | O que o `auditar-azure` faz: quem chama (CLI/MCP), só leitura pelo `az`, as 5 verificações (discos, IPs, NSG, Postgres, storage) e uma rodada |
| `16-playbook-azure.excalidraw` | `gerar_16_playbook_azure.py` | F14: playbook Auditar Azure: você clica, o orquestrador audita, até 3 agentes investigam só lendo, o porteiro (guarda do az) confere cada comando, resumo com a correção sugerida |
| `17-interface-nova.excalidraw` | `gerar_17_interface_nova.py` | Tela nova: operar à esquerda, grid com barra de ferramentas (layouts, esconder barras, tema) e + nas abas no meio, projetos à direita; aviso do Windows quando um agente precisa de você |
| `18-monitor-uso.excalidraw` | `gerar_18_monitor_uso.py` | Quanto o Colmeia gasta no Windows: script segue a árvore de processos a partir da janela e soma RAM/CPU por grupo (janela, WebView2, cada agente) |
| `19-v050.excalidraw` | `gerar_19_v050.py` | v0.5.0: a auditoria passa a olhar o Git (GitOps), os cofres (Key Vault) e a conta (custos); o Azure ganha um login que só lê; o GitHub testa cada mudança e publica o instalador na tag |
| `20-tokens.excalidraw` | `gerar_20_tokens.py` | Menos token: agente aberto pelo Colmeia só faz a tarefa (sem processo completo), a espera devolve só nome e situação, a auditoria devolve P0/P1 inteiros e P2 contados; o relatório salvo continua completo |
| `21-hub-spoke.excalidraw` | `gerar_21_hub_spoke.py` | Arquitetura hub-spoke gerida por um Rancher: hub (portaria de rede), Rancher (administração), spokes 1–10 com 1 a 3 clusters cada, clientes isolados por namespace; por que dividir (limites, raio de falha, atualização por partes) |
| `22-sem-cluster.excalidraw` | `gerar_22_sem_cluster.py` | Remoção de Cluster e Operação: antes (barra com Cluster e playbooks, auditoria K8s/Azure por trás) → depois (só Novo terminal e Agentes, MCP com 6 ferramentas); a trava nova que recusa `kube_context`/`azure_subscription`/`profile` no `spawn_agents` |
| `23-meus-agentes.excalidraw` | `gerar_23_meus_agentes.py` | Meus agentes: o Colmeia só abre os agentes do plugin numa pasta do usuário (`C:\meus-agentes`); `spawn_agents` confere o nome, o painel abre com `--plugin-dir`/`--agent`/`--no-chrome` e um `--settings` com hooks e permissões |
| `24-atualizacao.excalidraw` | `gerar_24_atualizacao.py` | Atualização automática (0.7.0): a tag vira instalador assinado na CI; a release ganha `.sig` e `latest.json`; o Colmeia confere a assinatura e mostra "Atualizar agora / depois (3 h)" |
| `25-colmeia-e-agentes.excalidraw` | `gerar_25_colmeia_e_agentes.py` | Como Colmeia e agentes se ligam: você → Claude principal → `spawn_agents` → Colmeia confere na sua pasta e abre o painel → o agente devolve o resultado |
| `26-relatorio-completo.excalidraw` | `gerar_26_relatorio_completo.py` | Relatório completo (0.7.6): cada agente grava o HTML e cita `RELATORIO:`; o orquestrador chama `build_full_report`; o Colmeia junta tudo em `relatorio-completo_DD-MM-AAAA.html` com menu por agente |
| `27-bipes-no-pc.excalidraw` | `gerar_27_bipes.py` | Bipes no PC: os três caminhos de som do Colmeia (aviso do Windows mudo, BEL pelo ConPTY sem som medido, xterm.js sem áudio) e os suspeitos de fora (BlueStacks, Discord, Chrome, Steam) |
| `28-security-relatorio.excalidraw` | `gerar_28_security_relatorio.py` | Agente de segurança passa a entregar relatório: pasta da skill com nome errado e falta de `Write`/Entrega → pasta renomeada, Write só para o relatório, HTML em `reports/` que entra como aba nova no relatório completo |
| `29-consumo-baixo.excalidraw` | `gerar_29_consumo_baixo.py` | Por que o Colmeia consome pouco: WebView2 do sistema, thread por painel que dorme, histórico com teto de 2 MB, status por hooks em vez de consulta, binário de ~5 MB |
| `30-auditoria-seguranca.excalidraw` | `gerar_30_auditoria_seguranca.py` | Auditoria de segurança na Azure Cliente e nos arquivos do Colmeia: dois agentes só leram; o que está bem (Storage, SSH/RDP, soft-delete, nenhuma senha nos arquivos) e o que pede ação (excesso de Owners/Global Admins, SPs órfãos com Contributor, portas internas com origem `*`, cofres sem firewall) |
