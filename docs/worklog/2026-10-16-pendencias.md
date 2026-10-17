# Pendências do projeto (consolidado)

- **Data:** 2026-10-16
- **Status:** aberto (lista viva: marcar `[x]` e anotar a data ao fechar cada item)
- **Origem:** caixas `- [ ]` abertas nos worklogs de `docs/worklog/` e em `docs/ROADMAP-DEVOPS.md`, revisadas depois da release `v0.1.0`

## Objetivo
Ter num lugar só o que falta para o Colmeia ficar completo, por prioridade. Cada item
cita o worklog de onde veio, que tem o contexto.

## 1. Publicação
- [ ] Workflow do GitHub Actions para gerar os instaladores do Windows (`npm run tauri build`) e publicá-los na release a cada tag. Hoje a release depende da máquina do usuário. (`2026-10-16-release-github.md`)
- [ ] Assinatura do instalador (opcional): sem ela, o Windows mostra o aviso do SmartScreen. (`2026-10-16-release-github.md`)
- [ ] Decidir se remove `icons/` do Git: a imagem original da abelha foi commitada em `d8c0d5d` e duplica `assets/colmeia-original.png`. (`2026-10-16-release-github.md`)
- [ ] Commitar os worklogs `2026-10-16-release-github.md` e este.

## 2. Segurança (usuário, fora do código)
- [ ] Trocar as credenciais expostas no HML: senha do admin do OpenSearch no CronJob `opensearch-monthly-cleanup`; `MERCURE_PUBLISHER_JWT_KEY` e `MERCURE_SUBSCRIBER_JWT_KEY` do `mercure-php`. Passar a lê-las de Secret, pelo Git (`app-deploy-cicd`). (`2026-10-16-f11-teste-real-hml.md`)
- [ ] Tirar `OneDrive/Documentos/app-manager-prod-key.pem` da pasta pessoal (apontado pelo playbook). (`2026-10-16-f10-foco-infra-kubernetes.md`)
- [ ] Ler as Applications do PROD para confirmar ou descartar o risco HML→PROD do Argo CD. (`2026-10-16-f11-teste-real-hml.md`)
- [ ] Decidir a remoção das sobras no HML (OpenSearch pelo Git; RabbitMQ à mão, com as confirmações listadas pelo agente). (`2026-10-16-f11-teste-real-hml.md`)
- [ ] Aplicar no HML o `docs/k8s/colmeia-leitura.yaml` novo (Traefik, ServiceMonitor/PodMonitor, KEDA, PVs, RBAC). O YAML e as verificações foram feitos na F13 (2026-10-17) e testados no `rancher-desktop`; sem a permissão, essas verificações saem como parciais. É escrita no HML: decisão do usuário. (`2026-10-17-f13-diferencial-infra.md`)

## 3. Testes
- [ ] Linux: `cargo test --workspace` e `scripts/e2e-webdriver.sh`, sem rodar desde a F9. (`f9`, `f10`, `f11`)
- [ ] PDF do relatório no Linux (Chromium). (`2026-10-16-f12-relatorio-pdf.md`)
- [ ] e2e automatizado no Windows (tauri-driver + msedgedriver), de preferência em CI. (`f8`, `f9`)
- [ ] Testes manuais A1–C4 do plano no `docs/MANUAL.md` que o usuário escolher. (`2026-10-16-manual-e-plano-de-testes.md`)
- [ ] Usuário: conferir `colmeia --help` com o instalador novo. (`2026-10-16-colmeia-cli-instalador-e-help.md`)
- [ ] Usuário: rodar o playbook Auditar uma vez com o instalador da F13 (o teto agora é imposto pelo app). (`2026-10-16-playbook-auditar-regras.md`)
- [ ] Playbooks Comparar e Certificados com dois contextos reais. (`2026-10-16-f10-foco-infra-kubernetes.md`)
- [ ] Baixar e instalar a partir da página da release `v0.1.0`. (`2026-10-16-release-github.md`)
- [ ] Validar à mão (ou automatizar) o seletor de pasta. (`2026-10-15-f1-grid-e-barra-lateral.md`)

## 4. Melhorias no app
- [x] Impor o teto de agentes do playbook no código (`spawn_agents`). Feito em 2026-10-17 (F13): Auditar 4, Incidente 4, Comparar 3, Certificados 1. (`2026-10-17-f13-diferencial-infra.md`)
- [x] Identificador estável por regra nos achados. Feito em 2026-10-17 (F13), com compatibilidade para os relatórios antigos; o teste real achou e corrigiu também o pod de Job de CronJob que mudava de identidade. (`2026-10-17-f13-diferencial-infra.md`)
- [x] Aviso por Teams/e-mail e auditoria do Azure. Feitos em 2026-10-17 (F13), pela CLI e pelo MCP. (`2026-10-17-f13-diferencial-infra.md`)
- [x] Usuário: `az login` e uma rodada real de `colmeia-cli auditar-azure`. Feito em 2026-10-17: achou um bug (tag com acento), corrigido na v0.2.1; 2 P1 e 4 P2 conferidos no Azure. (`2026-10-17-azure-real-utf8.md`)
- [ ] Usuário: webhook do Teams (Workflows) e/ou dados do SMTP, e um teste de `--avisar` real (na F13, só com servidores falsos).
- [x] Azure pela interface: botão "Auditar Azure" com agentes de `az` só leitura (F14, v0.3.0). (`2026-10-17-f14-playbook-azure.md`)
- [ ] Testar o playbook Auditar Azure no app (roteiro de 17/10, bloco 8).
- [ ] Login do Azure só com Reader para os agentes (hoje usam o `az login` do usuário).
- [ ] Custos e reservas do Azure (Cost Management); avisos pela interface.
- [ ] Windows: Job Object para encerrar filhos soltos do console. (`2026-10-15-f8-porte-windows.md`)
- [ ] Explorador: atualizar a árvore sozinha quando arquivos mudam (watcher). (`2026-10-15-f7-explorador-de-arquivos.md`)
- [ ] Barra lateral apertada em telas baixas: seções recolhíveis ou abas (Painéis | Arquivos). (`2026-10-15-f7-explorador-de-arquivos.md`)
- [ ] MCP: abrir o app sozinho quando ele estiver fechado (hoje responde pedindo para abrir). (`2026-10-15-f3-orquestracao-mcp.md`)

## 5. Desempenho (medir antes de mexer)
- [ ] `Exited` só sai depois do EOF do PTY: um neto segurando o terminal atrasa o evento. (`2026-10-15-f0-terminal-unico.md`)
- [ ] Throughput com 16 painéis; decidir sobre agrupar a saída a cada ~16 ms. (`2026-10-15-f0-terminal-unico.md`)
- [ ] Deriva de ~3–6 MiB por ciclo no WebKit: confirmar se são callbacks de `Channel` retidos. (`2026-10-15-f1-grid-e-barra-lateral.md`)
- [ ] Histórico de 5 mil linhas no xterm, se o pico de ~1,1 GB pesar no PC do usuário. (`2026-10-15-f1-grid-e-barra-lateral.md`)

## 6. Arrumação depois da mudança para `C:\Colmeia`
- [ ] No app, **Projetos** e **Sessão anterior** ainda apontam para a pasta do OneDrive: "Começar do zero" e adicionar `C:\Colmeia` em Projetos → +. (`2026-10-16-mudanca-onedrive-para-c.md`)
- [ ] Conferir `C:\Users\usuario\colmeia-mudanca.log` (`existe no OneDrive: False`). (`2026-10-16-mudanca-onedrive-para-c.md`)

## Já feito, com a caixa ainda aberta no worklog de origem
Conferido no código em 2026-10-16. Falta só marcar `[x]` nos worklogs de origem.
| Item | Worklog | Evidência |
|---|---|---|
| F1b: arrastar, dividir e redimensionar painéis (dockview) | `f1` | `dockview` no `package.json`; worklog `2026-10-15-f1b-f4-layout-e-janelas.md` |
| Playbooks na barra lateral | `f9` | `src/app.ts`, seção "Operação (playbooks)", `runPlaybook` |
| `colmeia auditar` para agendar | `f9` | `src-tauri/src/cli.rs` (`auditar`, `comparar`) |
| Gerar o instalador novo e reinstalar | `manual-e-plano-de-testes` | release `v0.1.0`, instalado às 18:48 |
| Commitar F10–F12 e a CLI (`src/bin/`, `cli.rs`) | `manual-e-plano-de-testes`, `colmeia-cli` | commits `d8c0d5d`, `6ba5179` |
| Ícone novo | `f8` | release `v0.1.0`; atalho resolvido com `ie4uinit.exe -show` |

Fora do Colmeia, e por isso não listado acima: prevenção do apt travado na VM Linux (`f0`).
