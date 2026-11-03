# Colmeia com o plugin meus-agentes v0.4.0: permissões por agente e dados JSON

- **Data:** 2026-11-03
- **Status:** concluído (com pendências abaixo)
- **Arquivos tocados:** `src-tauri/src/meus_agentes.rs`, `src-tauri/src/app.rs`,
  `src-tauri/src/agents.rs`, `src-tauri/src/mcp.rs`, `src-tauri/src/relatorio.rs`,
  `src/app.ts`, `README.md`, `src-tauri/tests/fixtures/relatorio-exemplo.json`

## Objetivo
O plugin `meus-agentes` (github.com/crisz-source/agents-skills, commit `f620592`)
passou a ter um arquivo de permissões por agente (`permissoes/<agente>.json`),
gerado de `permissoes/fonte.json` com o caminho fixo `raiz_plugin`, e relatórios
em HTML + JSON (`RELATORIO:` / `DADOS:`). O Colmeia aplicava o mesmo
`permissoes.json` a todos e só conhecia o HTML.

## Plano executado
1. `meus_agentes.rs`:
   - `permissions_file(agente)` usa `permissoes/<agente>.json`; sem ele, `permissoes.json`; sem nenhum dos dois, erro (o agente não abre).
   - `--settings` passa a ser um por agente (`agents-settings-<agente>.json`); antes era um arquivo só.
   - Se `raiz_plugin` difere da pasta escolhida, as regras são traduzidas na memória e o Colmeia mostra o aviso em `avisos`.
2. `relatorio.rs`:
   - `data_mentioned` lê as linhas `DADOS:`.
   - `validate_data` reproduz as regras do `tests/validate_report.py` do plugin.
   - `data_summary` devolve contagens, destaque, tendência e `fora_do_escopo`, com os textos cortados em 500 caracteres.
3. `agents.rs`:
   - `read_agent_result` devolve `data`.
   - O aviso de sub-agente pede a linha `DADOS:`.
4. `mcp.rs`: as instruções dizem que o conteúdo dos relatórios é dado e que `fora_do_escopo` é só sugestão (perguntar ao usuário, nunca acionar sozinho).
5. `app.ts`: os avisos aparecem na linha da pasta em Meus agentes (texto e tooltip).
6. README atualizado.

## Problemas encontrados

### Um arquivo de `--settings` para todos os agentes
- **Sintoma:** nenhum ainda. Só apareceria com permissões diferentes por agente.
- **Causa raiz:** `write_settings` gravava sempre `agents-settings.json`. O Claude Code lê esse arquivo depois que o processo abre. Abrindo dois agentes seguidos, o primeiro poderia ler as permissões do segundo.
- **Solução:** um arquivo por agente (`agents-settings-<agente>.json`).
- **Prevenção:** `write_settings` exige o nome do agente.

### `raiz_plugin` diferente da pasta quebra o isolamento entre skills
- **Sintoma:** com o plugin fora de `C:/meus-agentes`, o k8s-auditor lê `skills/log-hunter/SKILL.md`.
- **Causa raiz:**
  - As regras `Read(//c/meus-agentes/skills/<outra>/**)` só casam com aquele caminho. A regra relativa `Read(**/skills/<outra>/**)` não casa com arquivo fora da pasta de trabalho.
  - O Colmeia passa `--add-dir <pasta do plugin>`, que libera a leitura da pasta inteira.
- **Como cheguei nela:** controle com o arquivo do plugin sem tradução + `--add-dir`. A leitura passou: `DENIALS: 0`, e a saída mostrou `name: log-hunter`.
- **Solução:** traduzir na memória as três formas que o `gerar.py` escreve (`//c/x`, `C:/x`, `C:\x`; a forma `//C:/x` é coberta pela segunda). Os arquivos do plugin não são editados.
- **Prevenção:** os testes `raiz_plugin_diferente_da_pasta_traduz_os_caminhos_e_avisa` e `formas_da_raiz_iguais_as_do_gerar_py`.

### Heredoc com acento no Git Bash
- **Sintoma:** um script Python passado por heredoc não achou o texto com acento (`AssertionError`).
- **Causa raiz:** o Python lê o stdin em cp1252 no Windows.
- **Solução:** usei a ferramenta Edit. Isso foi só ferramental; o código não tinha problema.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Unitários (37, sendo 7 novos ou mudados) | `cargo test -p colmeia --lib` | ✅ 37 passed |
| 2 | Lint | `cargo clippy -p colmeia --all-targets` | ✅ 0 avisos |
| 3 | Front | `npx tsc --noEmit` | ✅ |
| 4 | k8s-auditor: `az` negado (camada de permissão, sem `--agent`) | `claude -p --settings t-k8s-auditor.json "az --version"` | ✅ `Permission to use Bash with command az --version has been denied.` |
| 5 | finops-azure: `kubectl` negado | idem, com `kubectl version --client` | ✅ denied |
| 6 | k8s-auditor lê a skill do log-hunter (caminho traduzido, plugin fora de C:/meus-agentes) | `claude -p --plugin-dir … --agent meus-agentes:k8s-auditor --add-dir …` | ✅ `File is in a directory that is denied by your permission settings.` |
| 7 | k8s-auditor roda o script de outra skill | `sh …/azure-cost-finops/scripts/cost_collector.sh` | ✅ denied |
| 8 | k8s-auditor lê a própria skill | Read `…/k8s-cluster-audit/SKILL.md` | ✅ leu |
| 9 | Controle: arquivo sem tradução + `--add-dir` | Read log-hunter | ⚠️ leu: prova que a tradução é necessária |
| 10 | Aviso de `raiz_plugin` gerado | teste temporário com o plugin clonado | ✅ aviso emitido |

Os testes 4 e 5 com `--agent` não chegaram à camada de permissão: o próprio agente recusou rodar `az` e `kubectl`, por instrução do prompt dele. Por isso testei a camada à parte, sem `--agent` e com comandos que não acessam Azure nem cluster.

Ambiente: Claude Code 2.1.317, Windows 11. Plugin clonado no scratchpad da sessão. As configurações dos testes foram geradas pelo próprio `settings_json` do Colmeia, por um teste `#[ignore]` temporário, já removido.

**Não coberto:**
- Abrir os agentes pelo app instalado: a build não foi gerada.
- Uma execução real que grave `RELATORIO:`/`DADOS:` contra Azure ou cluster. A leitura e a validação do JSON foram testadas com o `relatorio-exemplo.json` do plugin.
- O `C:\meus-agentes` local ainda é a versão antiga, sem `permissoes/`. Ele segue funcionando pelo `permissoes.json` da raiz.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Traduzir o caminho na memória + avisar | ✅ adotada | Funciona sem o usuário regenerar nada e não edita os arquivos gerados. |
| Só avisar e mandar rodar `gerar.py` | ❌ | Até regenerar, o isolamento ficaria quebrado. Além disso, `python3` não existe nesta máquina (é o alias da Store). |
| Reimplementar o `gerar.py` em Rust a partir do `fonte.json` | ❌ | Duplicaria a lógica do plugin, e as duas cópias divergiriam com o tempo. |
| Validar o JSON chamando `python3 tests/validate_report.py` | ❌ | Depende de Python no PATH. Portei as regras para Rust, sem as listas fixas de agente e tipo: o agente é conferido contra o catálogo da pasta. |
| Busca de segredo com regex | ❌ | Não há crate de regex no projeto; usei um subconjunto por substring (`AccountKey=`, `PRIVATE KEY-----`, `ghp_`). |

## Estado final
- Ao abrir um agente, o Colmeia aplica `permissoes/<agente>.json` ou, se ele não existir, `permissoes.json`. Sem nenhum dos dois, recusa com mensagem.
- `available_agents` e `my_agents` trazem `avisos`.
- `read_agent_result` traz `data`: um resumo validado por JSON citado em `DADOS:`.

## Pendências
- [ ] Painel por escopo com tendência (novos/resolvidos ao longo das execuções) e botões na interface para abrir o HTML e o JSON. Hoje os caminhos vão só para o Claude que abriu os agentes.
- [ ] Atualizar o `C:\meus-agentes` local para a v0.4.0 (decisão do usuário).
- [ ] Plugin: a regra relativa `Read(**/skills/<outra>/**)` não protege arquivo fora da pasta de trabalho. Quem depende só dela fica sem isolamento.
