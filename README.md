# Colmeia

**Agentes Claude para auditar e operar Kubernetes e Azure com segurança.** Escolha o cluster,
clique em "Auditar cluster" ou "Investigar incidente", e o Colmeia abre um
grid de agentes que investigam em paralelo, cada um preso àquele cluster e,
em PROD, só em leitura. Você assiste a tudo ao vivo, aprova o que altera
algo, e cada comando fica registrado.

- **Seguro por padrão:** PROD só aceita leitura (contexto desconhecido conta
  como PROD); KUBECONFIG próprio por painel; guarda que lê o comando inteiro;
  registro de auditoria; RBAC somente leitura pronto para aplicar.
- **Playbooks:** auditoria, incidente, comparação PROD × HML, certificados, Azure.
- **Auditoria agendável:** `colmeia-cli auditar --contexto <ctx>` (Kubernetes)
  e `colmeia-cli auditar-azure` (Azure) saem com código pela gravidade
  (0/1/2), comparam com a rodada anterior, geram o relatório em Markdown e
  **PDF** e avisam por **Teams ou e-mail** quando aparece algo grave novo.

> **Instalar no Windows:** baixe o `Colmeia_<versão>_x64-setup.exe` em
> [Releases](https://github.com/crisz-source/Colmeia/releases) (o repositório é
> privado: precisa de acesso). Passo a passo no [manual](docs/MANUAL.md).

Por baixo, é um grid de terminais reais (PTY) para shells e Claude Code, que
também serve para qualquer trabalho com vários agentes. App desktop em Tauri 2
(Rust + WebKitGTK no Linux, WebView2 no Windows). Guia: [docs/DEVOPS.md](docs/DEVOPS.md).

> **Windows:** testado e funcionando (2026-10-16). Como compilar e o
> roteiro de teste: [docs/WINDOWS.md](docs/WINDOWS.md).

**Como usar: [docs/MANUAL.md](docs/MANUAL.md).** Regras de segurança e onde estão no código: [docs/REGRAS.md](docs/REGRAS.md).

Documentação: [arquitetura](docs/ARQUITETURA.md) (como funciona por
dentro, MCP, padrões de uso de agentes) · [DevOps: agentes em clusters e auditoria](docs/DEVOPS.md)
· [roteiro DevOps/infra](docs/ROADMAP-DEVOPS.md)
· [mercado e origem das funcionalidades](docs/MERCADO.md) · [worklogs](docs/worklog/).

## O que faz

- **Terminais reais** (PTY) com shell ou Claude Code; cada um roda
  independente: um processo travado não afeta os outros.
- **Grid flexível:** arraste abas para dividir, redimensione, empilhe;
  layouts 1×1, 1×2, 2×2, 3×3 e 4×4 com um clique (até 16 painéis); o **+**
  depois das abas abre mais uma, como no navegador.
- **Duas barras laterais**, que dá para esconder: operação à esquerda,
  projetos à direita. Tema claro e escuro (segue o Windows por padrão).
- **Projetos:** escolha a pasta antes de abrir os terminais.
- **Janela própria:** destaque um painel (botão ⧉ ou arrastando a aba para
  fora) e devolva ao grid, sem reiniciar o processo.
- **Status dos agentes:** cada aba do Claude mostra *trabalhando*,
  *concluído* ou *precisa de você*; a barra lateral mostra o progresso e
  leva você ao agente que espera resposta; com a janela sem foco, avisa
  por notificação do Windows. O diálogo "Do you trust this folder?" só você
  responde.
- **Orquestração:** clique em **Conectar ao Claude Code** e, numa sessão nova
  do Claude, peça por exemplo: *"Usando o Colmeia, abra 5 agentes e dê a cada
  um um arquivo de teste diferente para corrigir"*. O Colmeia abre os
  agentes no grid; o Claude espera todos e lê os resultados.

## Como funciona a integração com o Claude Code

- **Status:** os Claudes abertos pelo Colmeia recebem hooks via
  `claude --settings <arquivo temporário>`. O seu `~/.claude/settings.json`
  não é alterado.
- **Conectar:** registra o servidor MCP com o comando oficial
  `claude mcp add --transport stdio --scope user colmeia -- <colmeia> mcp`.
  **Desconectar** desfaz com `claude mcp remove`.
- O MCP só controla os agentes que ele mesmo abriu; terminais abertos por
  você ficam fora do alcance dele.

## DevOps: agentes em clusters Kubernetes

- **Cluster** na barra lateral (ou `kube_context` no MCP): cada painel fica
  preso a um contexto, com KUBECONFIG próprio e etiqueta PROD/HML/DEV.
- **Perfis:** leitura (o que altera é negado), aprovação (pede você),
  livre. **PROD só aceita leitura**; contexto de nome desconhecido conta
  como PROD.
- **Auditoria somente leitura** de Kubernetes (`k8s_audit`, `k8s_compare`)
  e do **Azure** (`azure_audit`), pelo MCP ou por `colmeia-cli auditar` /
  `auditar-azure`. Relatório em Markdown e PDF em `colmeia-relatorios/`,
  comparado à rodada anterior por uma regra fixa por problema; recurso sem
  permissão de leitura deixa só aquela verificação parcial. No cluster,
  inclusive **GitOps** (Argo CD e Flux fora de sincronia, com erro ou
  desfazendo mudança manual); no Azure, **Key Vault** (validades, sem ler
  valores) e **custos** (custo subindo, reservas paradas ou vencendo,
  quanto custam os recursos sem uso).
- **Login do Azure só leitura** (`colmeia-cli azure-leitura login`),
  separado do seu: a auditoria e os agentes do Azure passam a usá-lo, e o
  Colmeia confere se os papéis da identidade só leem.
- **Aviso por Teams ou e-mail** da auditoria agendada, só quando aparece
  P0/P1 novo ou que piorou.
- **Playbooks** (Auditar, Incidente, Comparar, Certificados, **Auditar Azure**)
  com orquestrador sem acesso direto ao cluster nem ao Azure e teto de agentes
  imposto pelo app. Os agentes do Azure só leem (`az list/show`, `rest` GET),
  presos à assinatura, sem chaves nem segredos.
- **Registro de auditoria** de cada comando dos agentes e **alerta de
  credenciais** na pasta. Detalhes e limites: [docs/DEVOPS.md](docs/DEVOPS.md).

## Estrutura

| Caminho | O que é |
|---|---|
| `crates/colmeia-core` | Núcleo sem interface: PTYs, histórico, `attach`, status e detector do diálogo de confiança |
| `src-tauri` | App Tauri; também os subcomandos `colmeia hook` e `colmeia mcp` |
| `src` | Interface (TypeScript, xterm.js, dockview) |
| `tests/e2e` | Testes ponta a ponta (WebDriver) e o Claude simulado |
| `docs/worklog` | Decisões, problemas (com causa raiz) e testes de cada fase |

## Pré-requisitos (Ubuntu 22.04+)

```bash
sudo apt-get install -y build-essential pkg-config libssl-dev file \
  libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev \
  libayatana-appindicator3-dev librsvg2-dev
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh   # Rust estável
```
Node.js 20+ e o [Claude Code](https://docs.claude.com/en/docs/claude-code) para os painéis do Claude.

## Rodar

```bash
npm install
npm run tauri dev          # desenvolvimento
npm run tauri build        # Linux: .deb em target/release/bundle/deb/; Windows: .exe e .msi em target\release\bundle\
```

## Testes

```bash
cargo test --workspace                    # núcleo e backend
npx tauri build --debug --no-bundle
scripts/e2e-webdriver.sh                  # app real via WebDriver, com Claude simulado
```
O e2e precisa de `xvfb`, `webkit2gtk-driver` e `cargo install tauri-driver --locked`.
Ele isola `XDG_RUNTIME_DIR` e `CLAUDE_CONFIG_DIR` em pastas temporárias e usa
`tests/e2e/fake-claude.py` no lugar do Claude real (não gasta cota).

Para verificar a partir do Linux que o código compila para Windows:
`rustup target add x86_64-pc-windows-msvc && scripts/check-windows.sh`.

Depois de mudar dependências: `node scripts/third-party.mjs` (atualiza
`THIRD_PARTY_NOTICES.txt`, mostrado em "Sobre").
