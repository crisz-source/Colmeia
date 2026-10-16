# Mercado e origem das funcionalidades

> Panorama com base no conhecimento até meados de 2026, sem verificação
> atualizada de cada ferramenta (registrado em 2026-10-16). O mercado muda
> rápido; para decisões, fazer uma pesquisa atualizada.

## A ideia é inovadora?

Não como conceito. Várias ferramentas rodam vários agentes de IA em
paralelo. O diferencial possível do Colmeia está no **foco** (operação de
infraestrutura/DevOps) e em detalhes de execução.

## Ferramentas parecidas

| Ferramenta | Tipo | O que faz | Diferença em relação ao Colmeia |
|---|---|---|---|
| **ShellGrid** | app desktop | grid de terminais com agentes, orquestração por MCP, status | é a referência das funcionalidades (ver abaixo); parece focado em Windows |
| **Claude Squad** | terminal (TUI, tmux) | várias sessões do Claude Code (e outros agentes), cada uma num git worktree | só terminal, sem interface gráfica nem orquestração por MCP |
| **Conductor** | app desktop (macOS) | vários Claude Code em paralelo, cada um num worktree, com revisão do que mudou | macOS |
| **Crystal** | app desktop (Electron) | sessões paralelas do Claude Code com worktrees, diff e histórico | mais pesado; voltado a código; sem orquestração pelo próprio Claude |
| **Vibe Kanban** | interface web local | quadro kanban em que cada cartão é uma tarefa executada por um agente (Claude Code, Codex...) | foco em fluxo de desenvolvimento |
| **Sculptor** (Imbue) | app desktop | agentes de código em paralelo, cada um num container | foco em código |
| **ccmanager** e similares | terminal | gerenciadores leves de várias sessões do Claude Code | sem interface gráfica nem status |
| **Subagentes do Claude Code** | embutido no Claude Code | o próprio Claude divide o trabalho em subagentes internos | invisíveis: o usuário só vê o resultado |
| **Agentes em nuvem** (Cursor Background Agents, Codex na nuvem, Claude Code na web) | serviço remoto | agentes em servidores | não rodam na máquina nem nos terminais do usuário |

Quase todas focam em **desenvolvimento de software** (código, worktrees,
diffs). Nenhuma das conhecidas foca em operação de infraestrutura.

## Colmeia × subagentes do Claude Code

| | Subagentes internos do Claude Code | Agentes do Colmeia |
|---|---|---|
| Vê o trabalho? | Não; só um resumo no fim | Sim; cada agente num terminal real |
| Pode intervir? | Não durante a execução | Sim; clicar no painel e digitar |
| Permissões | Herdam as da sessão principal | Cada um pede as suas; alerta "precisa de você" |
| Independência | Vivem dentro da sessão principal | Sessões separadas, continuam abertas e aceitam novas instruções |
| Isolamento de arquivos | Mesma pasta | Opção de worktree por agente |
| Persistência | Nenhuma | Sessão restaurável (`--resume`) |
| Uso manual | Não existe | Grid de terminais comum, com status em cada aba |

Em uma frase: o Colmeia não torna o Claude mais inteligente; torna o
trabalho com vários Claudes **visível, controlável e organizado**.

## Onde o Colmeia pode se diferenciar

1. **Infraestrutura e DevOps**, não só código (auditoria de Kubernetes no MCP, PROD em modo plano, contexto fixo, comparação PROD × HML). Ver `ROADMAP-DEVOPS.md`.
2. **Linux e Windows nativos e leves** (~4 MB, Tauri, sem Electron).
3. **Usuário no controle:** status por hooks, "precisa de você" com atalho, diálogo de confiança nunca respondido por ele.
4. **Sessão restaurável** com a conversa de cada agente.
5. **Em português**, para o contexto do APP e do setor público.

Conclusão: como produto genérico ("grid de agentes Claude") o mercado já
está ocupado; como ferramenta para a operação do APP (auditoria,
incidentes, comparação de ambientes), resolve um problema que as
alternativas não priorizam. Se um dia for distribuído, o posicionamento mais
promissor é **"agentes para operação de infraestrutura e Kubernetes"**.

## Relação com o ShellGrid

- **Funcionalidades: sim.** A lista de recursos veio do ShellGrid: o usuário colou o texto de apresentação dele (grid, presets, janelas destacadas, orquestração via MCP, status, "precisa de você") e pediu essas funcionalidades no Colmeia. Depois mandou um print da tela dele como referência de organização da barra lateral.
- **Código e identidade: não.** Por decisão do usuário ("não quero usar nada do ShellGrid, só as funcionalidades"), o código e o binário dele **nunca foram abertos**. Tudo foi escrito do zero, com base na documentação oficial (Tauri, Claude Code, MCP) e em testes. Nome, ícone, cores, textos e interface são do Colmeia; do print, só a ideia de organizar a barra lateral em seções.
- **Registro:** os worklogs em `docs/worklog/` registram as decisões e fontes de cada fase (histórico de desenvolvimento independente).
- Em geral, funcionalidade não é protegida por direito autoral; código, textos, nome e arte são, e o Colmeia não usa nenhum desses do ShellGrid. **Não é parecer jurídico**: se o Colmeia virar produto comercial, consultar um advogado de propriedade intelectual.
