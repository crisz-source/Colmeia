# F1: grid de terminais e barra lateral

- **Data:** 2026-10-15
- **Status:** concluído (arrastar/dividir painéis fica para a F1b)
- **Arquivos tocados:** `crates/colmeia-core/src/{shells.rs,lib.rs}`, `src-tauri/{Cargo.toml,capabilities/default.json,src/lib.rs}`, `index.html`, `src/{main,pane,workspace,projects,icons}.ts`, `src/styles.css`, `tests/e2e/grid.mjs`, `scripts/e2e-webdriver.sh` (novo), `scripts/e2e-xvfb.sh` (removido), `README.md`

## Objetivo
Sair de um terminal único para um grid de até 16, com barra lateral: escolha
de shell, abrir Shell/Claude/comando livre, presets 2×2/3×3/4×4, central de
comandos (limpar todos, enviar a todos), projetos (pasta onde os terminais
abrem) e rodapé de status.

O usuário mandou um print de outro produto como referência. Foi aproveitada
só a organização funcional da tela (seções da barra lateral, estado vazio);
cores, ícones, textos e marca são próprios do Colmeia. Nenhum logo ou mascote
de terceiros (Anthropic, OpenAI).

## Decisões
| Decisão | Motivo |
|---|---|
| Clicar em Shell/Claude/Personalizado abre um terminal na hora | Sem isso não havia como abrir "só mais um" com o grid já preenchido (o botão "Novo terminal" só existe no estado vazio) |
| Preset só **completa** o grid; nunca fecha painel | Fechar painel mata o processo (e o trabalho de um agente). Preset menor que o atual mostra mensagem |
| Limite de 16 painéis | 4×4 é o maior preset; acima disso o pico de memória e a legibilidade pioram (ver medições) |
| Grid calculado pela quantidade (`ceil(sqrt(n))` colunas) | 4 → 2×2, 9 → 3×3, 16 → 4×4 sem estado de "preset atual" para dessincronizar |
| Shells: filtro por lista de interativos + dedupe por `canonicalize` | `/etc/shells` traz `rbash`, `tmux`, `screen`, `sh`/`dash` e `/bin/bash` + `/usr/bin/bash` (mesmo arquivo) |
| Backend só executa shell que está em `/etc/shells` | O frontend não pode fazer o backend rodar um caminho qualquer como "shell" |
| Comando personalizado roda como `<shell> -l -i -c "<cmd>"` | Login + interativo carrega o PATH do usuário (nvm etc.), mesmo com o app aberto pelo menu |
| "Limpar todos" envia Ctrl+L | Limpa no shell e redesenha no Claude sem apagar o que estiver digitado |
| Projetos e preferências em `localStorage`, com try/catch | Conveniência por usuário; sem armazenamento o app segue com a pasta pessoal |
| Seletor de pasta: `tauri-plugin-dialog` (permissão só `dialog:allow-open`) | Diálogo nativo; menor permissão necessária |
| Testes de ponta a ponta via WebDriver (`tauri-driver` + `WebKitWebDriver`) | Clique por seletor e asserção no DOM, em vez de coordenadas de `xdotool` + inspeção visual |

## Problemas encontrados

### 1. Cliente WebDriver recebia `undefined` como id de elemento
- **Sintoma:** 9 de 11 testes com `POST /session/…/element/undefined/click → 404: Node identifier 'undefined' is invalid`.
- **Causa raiz:** a constante da chave W3C de elemento estava errada no teste (`element-6066-11e4-a6c7-4abb0f2d1d3d`, escrita de memória). O correto é `element-6066-11e4-a52e-4f735466cecf`.
- **Como cheguei nela:** requisição crua ao driver: `{"value":{"element-6066-11e4-a52e-4f735466cecf":"node-…"}}`.
- **Solução:** constante corrigida, com comentário. Defeito do teste, não do app.

### 2. Teste de "shell inválido" passava sem testar nada
- **Sintoma:** a primeira versão mandava `null` nos canais. A chamada falhava na desserialização, antes da validação do shell, e o teste aceitava esse erro.
- **Causa raiz:** asserção frouxa (aceitava a mensagem de erro de argumento).
- **Solução:** o teste cria canais válidos (`__CHANNEL__:<id>` via `transformCallback`) e exige a mensagem da validação, além de conferir que nenhum `python3` foi executado.

### 3. Memória: 521 → 1.084 MiB com 16 painéis gerando saída (investigado, não é vazamento)
- **Sintoma:** depois de `seq 1 200000` em 16 painéis, o processo Rust somado ao WebKit dobrou, e fechar todos os painéis devolveu quase nada.
- **Hipóteses:** (a) vazamento (painéis fechados presos por referência); (b) retenção normal do alocador (glibc) e do GC do JavaScriptCore.
- **Como decidi:** ciclos repetidos de abrir 16, gerar saída e fechar os 16. Com vazamento, cada ciclo somaria ~300 MiB (16 × 10 mil linhas de histórico do xterm):
  ```
                     Rust     WebKitWebProcess
  ciclo 1            206 MiB  561 MiB
  ciclo 2            215 MiB  608 MiB
  ciclo 3            214 MiB  611 MiB
  ciclo 4            215 MiB  617 MiB
  ```
  A memória se estabiliza: é marca d'água de pico, não vazamento. Resta uma deriva de ~3–6 MiB/ciclo no WebKit (suspeita: callbacks de `Channel` que o Tauri mantém registrados depois do fechamento), a acompanhar.
- **Implicação:** o pico relevante para dimensionar a máquina é **~1,1 GB com 16 painéis despejando saída ao mesmo tempo**. Reduções possíveis, se necessário: histórico do xterm de 10 mil → 5 mil linhas; agrupar a saída no backend.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Unitários do core (inclui `parse_shells`: filtro, dedupe, não instalado, vazio) | `cargo test -p colmeia-core` | ✅ 11/11 |
| 2 | Integração PTY (F0) | idem | ✅ 13/13 |
| 3 | Estado vazio e lista de shells | `scripts/e2e-webdriver.sh` | ✅ shells: bash |
| 4 | Clicar em Shell abre 1 painel com processo real | idem | ✅ |
| 5 | Preset 2×2 completa até 4, grid de 2 colunas | idem | ✅ |
| 6 | Enviar a todos chega em cada painel com o próprio `COLMEIA_PANE_ID` | idem | ✅ ids 1,2,3,4 |
| 7 | Preset 4×4 completa até 16, grid de 4 colunas | idem | ✅ 16 processos em 300 ms |
| 8 | Preset menor nunca fecha painel | idem | ✅ mensagem "Já há 16 painéis…" |
| 9 | Limite de 16 | idem | ✅ mensagem "Limite de 16 painéis: nenhum aberto." |
| 10 | Fechar painel encerra o processo | idem | ✅ 15 processos |
| 11 | 16 painéis com saída simultânea (16 × ~1,3 MB) | idem | ✅ 16,4 s (Xvfb, software, 2 vCPU); UI responde em 6 ms depois |
| 12 | Personalizado: campo vazio não abre; Enter abre e roda | idem | ✅ `custom-42`; título com o comando |
| 13 | Backend recusa shell fora de `/etc/shells` | idem (invoke direto) | ✅ "shell '/usr/bin/python3' não está entre os shells instalados" |
| 14 | Memória em ciclos repetidos | script ad hoc (`mem.mjs`) | ✅ estabiliza (ver problema 3) |
| 15 | Script não deixa processo para trás | `pgrep` após o teste | ✅ Xvfb, driver e app encerrados |

**Não coberto:**
- **Seletor de pasta (Projetos → +):** o diálogo nativo não foi exercitado no teste automatizado. Validar à mão: adicionar uma pasta, abrir um terminal e conferir o `pwd`.
- Persistência das preferências entre reinícios do app (localStorage): não testada.
- Shells além do bash (zsh, fish): a VM só tem bash. O filtro tem testes unitários.
- Build de release com o plugin novo: não refeita nesta fase (a de debug passou em todos os testes).
- Desktop real: só Xvfb.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Copiar o visual do print de referência | ❌ | Identidade de outro produto e marcas de terceiros; ficou só a organização funcional |
| Preset que fecha painéis excedentes | ❌ | Mata processos (trabalho de agentes) sem pedido explícito |
| `window.prompt` para o comando personalizado | ❌ | Suporte incerto no WebKitGTK/Tauri; campo inline é mais previsível |
| Mostrar todo o `/etc/shells` | ❌ | Lista com rbash/tmux/screen e duplicatas |
| `xdotool` + screenshot para o grid | ❌ | Coordenadas frágeis e sem asserção; substituído por WebDriver |
| dockview (arrastar/dividir) já nesta fase | ⏸ F1b | Grid por quantidade entrega presets e projetos agora; dockview muda o modelo de layout e merece fase própria |

## Ajuste pedido pelo usuário (mesmo dia)
Removidos **Personalizado** (comando livre) e **Limpar todos**, da interface, do backend (`Launch::Custom`) e dos testes. Os testes 12 (Personalizado) e o comportamento de Ctrl+L deixam de existir. e2e revalidado: 10/10.

## Estado final
```bash
cd ~/colmeia
export CARGO_TARGET_DIR=/mnt/colmeia-target PATH=$HOME/.cargo/bin:$PATH
cargo test -p colmeia-core
npx tauri build --debug --no-bundle && scripts/e2e-webdriver.sh
```

## Pendências
- [ ] F1b: arrastar, dividir e redimensionar painéis (dockview).
- [ ] Validar o seletor de pasta à mão (ou automatizar).
- [ ] Deriva de ~3–6 MiB/ciclo no WebKit: confirmar se são callbacks de `Channel` retidos.
- [ ] Avaliar histórico de 5 mil linhas no xterm se o pico de ~1,1 GB for problema no PC do usuário.
