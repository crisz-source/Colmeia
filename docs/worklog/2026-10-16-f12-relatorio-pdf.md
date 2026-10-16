# F12: relatórios de auditoria também em PDF

- **Data:** 2026-10-16
- **Status:** concluído
- **Arquivos tocados:** `src-tauri/src/pdf.rs` (novo), `src-tauri/src/{report,mcp,cli,lib}.rs`, `docs/DEVOPS.md`, `README.md` (+ organização de um relatório por cluster, mesmo dia)

## Objetivo
Pedido do usuário: "o resultado das auditorias, quero que seja em pdf também
a partir de agora". Vale para auditoria e comparação, pela linha de comando,
pelo MCP e pelos playbooks (todos salvam por `report::save`/`save_compare`).

## Decisão
| Abordagem | Decisão | Motivo |
|---|---|---|
| HTML do relatório impresso por navegador headless (Edge no Windows, Chromium/Chrome no Linux) | ✅ | Tabelas, cores e acentos sem esforço; **não aumenta o binário**; Edge vem com o Windows 10/11 |
| Crate de PDF em Rust (printpdf) | ❌ | Layout de tabela à mão e fonte embutida para acentos (+0,5–1 MB no binário, meta ~5 MB) |
| Converter o Markdown com ferramenta externa (pandoc, wkhtmltopdf) | ❌ | Dependência que não vem instalada |

Sem navegador, o relatório sai em `.md`/`.json` e o motivo é avisado; a
auditoria não falha e o código de saída continua sendo o da gravidade.

## Problemas encontrados

### 1. `msedge.exe` devolve o controle antes de o PDF existir
- **Sintoma:** na prova de conceito, `head` logo depois do `msedge --print-to-pdf` não achou o arquivo; um `pdftotext` instantes depois achou.
- **Causa raiz:** o `msedge.exe` delega para outro processo e sai; esperar o processo não basta.
- **Solução:** `pdf::print` espera o arquivo existir, começar com `%PDF` e o tamanho ficar estável entre duas leituras (até 60 s).
- **Prevenção:** teste `imprime_html_em_pdf_com_acentos` (gera PDF real quando há navegador) e o teste do `save` exige o PDF quando há navegador.

### 2. Não interferir no navegador do usuário
- Perfil temporário próprio (`--user-data-dir` em `%TEMP%\colmeia-pdf-*`), apagado depois; conferido: nenhum `msedge.exe` do Colmeia vivo e nenhum perfil temporário restante após a suíte.

## Testes feitos
| # | O que testa | Como | Resultado |
|---|---|---|---|
| 1 | Suíte completa | `cargo test --workspace` | ✅ **93** (backend 69, core 17, `pty_windows` 5, `trust_fixture` 2) |
| 2 | PDF real com acentos | teste unitário + prova com `pypdf` (`ação`, `região`, `Contêiner`) | ✅ |
| 3 | HTML escapa o conteúdo do cluster | teste (`<script>` vira texto) | ✅ |
| 4 | **Auditoria real do HML em PDF** | `colmeia-cli auditar --contexto aks-app-hml-leitura` | ✅ 11 páginas, 288 KB; texto conferido com `pypdf` (título, HML, credencial do CronJob na pág. 2, origem Argo CD, "Desde a rodada anterior"); **nenhum valor secreto** (`admin:`, `JWT_KEY=`) no PDF; página 1 renderizada e conferida |
| 5 | MCP (playbooks) | `k8s_audit` e `k8s_compare` pelo `colmeia mcp` | ✅ `relatorio_pdf` no resultado; `.pdf` dos dois |
| 6 | Sem navegador | `COLMEIA_PDF_BROWSER=C:/nao/existe.exe` | ✅ `.md`/`.json` gerados, aviso "PDF não gerado: ...", código de saída 1 (pela gravidade) |
| 7 | Release | `tauri build --no-bundle` + `colmeia-cli.exe` de release | ✅ PDF gerado; `colmeia.exe` 4,20 MB (antes 4,15), `colmeia-cli.exe` 0,73 MB |
| 8 | Nada sobra | processos `msedge.exe` com `colmeia-pdf-` e pastas temporárias | ✅ 0 e 0 |

**Não coberto:** Linux com Chromium (sem máquina Linux aqui); o código de busca do navegador no Linux é o mesmo padrão de `resolve_program`.

## Estado final
Toda auditoria gera `k8s-<contexto>.md` e `.pdf` (sempre o atual) em
`<pasta>/colmeia-relatorios/`, e o JSON da rodada em `historico/` (ver a
seção abaixo). Exemplo real:
`C:\Users\usuario\colmeia-auditorias\colmeia-relatorios\k8s-aks-app-hml-leitura.pdf`.

## 2026-10-16: um relatório por cluster
Pedido do usuário: "por que gera vários md, quero que gere apenas um completo".
Decisão dele (entre 3 opções): **um por cluster, sempre o atual**.
- **Causa dos vários arquivos:** cada rodada gravava `k8s-<contexto>-<data>.md/.pdf/.json`.
- **Agora:** `k8s-<contexto>.md` e `.pdf` sobrescritos a cada auditoria (completos, com "desde a rodada anterior"); o JSON de cada rodada vai para `colmeia-relatorios/historico/` (só para a comparação). Comparação: `comparacao-<a>-x-<b>.md/.pdf`, sempre a atual.
- **Migração automática** da organização antiga ao salvar: JSON datado → `historico/`; `.md`/`.pdf` datados **do mesmo contexto** apagados. Arquivos de outro contexto e do usuário ficam intactos.
- **Testes:** `grava_e_a_rodada_seguinte_acha_a_anterior_do_mesmo_contexto` (um `.md` por cluster; 3 JSONs no histórico), `organizacao_antiga_e_migrada_e_a_comparacao_continua`; suíte 94/94. Real: a pasta do HML foi migrada na auditoria seguinte → `k8s-aks-app-hml-leitura.md`, `.pdf` e `historico/` com as 4 rodadas; comparação com a rodada anterior: 0 novos, 0 resolvidos.

## Pendências
- [ ] Testar o PDF no Linux (Chromium).
