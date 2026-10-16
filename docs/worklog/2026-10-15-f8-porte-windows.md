# F8: porte para Windows

- **Data:** 2026-10-15
- **Status:** concluído. **Testado e funcionando no Windows pelo usuário em 2026-10-16** (ver "Confirmação do usuário" no fim)
- **Arquivos tocados:** `crates/colmeia-core/{Cargo.toml,src/process.rs,src/process_unix.rs (renomeado),src/process_windows.rs,src/program.rs,src/shells.rs,src/lib.rs,tests/pty.rs,tests/pty_windows.rs}`, `src-tauri/{Cargo.toml,tauri.windows.conf.json,src/control.rs,src/paths.rs,src/hook_cli.rs,src/mcp.rs,src/app.rs,src/session.rs,src/explorer.rs,src/connect.rs,src/agents.rs,src/lib.rs}`, `src/{projects.ts,pane.ts,styles.css}`, `scripts/check-windows.sh`, `docs/WINDOWS.md`

## Objetivo
Pedido do usuário: fazer a versão Windows aqui; ele testa depois num Windows.

## Como foi verificado daqui
- `scripts/check-windows.sh`: `cargo check --workspace --target x86_64-pc-windows-msvc --tests`. Só checagem de tipos, sem executável. O build do Tauri para Windows compila o ícone com `llvm-rc` (ausente, exigiria sudo); num check não há link, então o script põe um `llvm-rc` falso que só cria o arquivo de saída. **Prova de que o arquivo de teste do Windows é checado:** um erro de tipo proposital em `pty_windows.rs` foi pego; sem ele, passa.
- Linux revalidado inteiro (nada pode quebrar aqui).

## Decisões
| Decisão | Motivo |
|---|---|
| Named pipe no Windows (crate `interprocess` **=2.4.4**, só no Windows); socket Unix inalterado no Linux | Não mexer no transporte testado do Linux; 2.4.5 tinha 5 dias, 2.4.4 tem 6 semanas. Pipe: por padrão só o dono escreve |
| Protocolo do canal comum; só o transporte por plataforma (`control.rs` com `mod imp`) | Uma lógica de requisição/resposta, testada no Linux, vale para os dois |
| Encerrar no Windows: esperar 1 s pelo CTRL_CLOSE do ConPTY (que o painel solta ao ser derrubado), depois `TerminateProcess` | Equivalente ao SIGHUP→SIGKILL; handle aberto evita reaproveitamento de PID |
| `claude.cmd` do npm não é executado; usa-se `node_modules/@anthropic-ai/claude-code/bin/claude.exe` | `.cmd` exige `cmd /c`; uma tarefa do MCP com `&`/`|` viraria injeção de comando |
| Editor no Windows: `Code.exe` direto; senão `explorer.exe` | Mesma razão: `code.cmd` passaria o caminho do arquivo pelo cmd |
| Comando do hook no Windows: `"C:/.../colmeia.exe" hook` | Aspas duplas e `/` são aceitas pelo Git Bash e pelo cmd; **não verificado** |
| Comandos auxiliares (git, claude mcp, editor) com `CREATE_NO_WINDOW` | Sem janelas de console piscando |
| Sessão em `%APPDATA%\Colmeia`, temporários em `%LOCALAPPDATA%\Colmeia\run` | Locais padrão; o perfil já é privado ao usuário |
| PATH com `env::split_paths/join_paths` | Separador `:` vs `;` |
| Instalador NSIS por usuário (sem admin) + MSI; WebView2 por bootstrapper | `tauri.windows.conf.json`, aplicado só no Windows; validado contra o schema rodando o build com `--config` |
| Testes de ConPTY próprios do Windows (`tests/pty_windows.rs`) | Os de `pty.rs` usam `/bin/sh` e sinais; os novos dão ao usuário um teste do núcleo antes de abrir o app |

## Problemas encontrados
- **`llvm-rc` ausente no check cruzado:** resolvido com o `llvm-rc` falso no script de check (só para checagem; documentado no próprio script).
- **`by_ref` ambíguo** ao unificar o canal (Read e Write têm `by_ref`): `Read::by_ref(conn)`.

## Testes feitos
| # | O que testa | Como | Resultado |
|---|---|---|---|
| 1 | Workspace inteiro compila para Windows, inclusive testes | `scripts/check-windows.sh` | ✅ sem avisos |
| 2 | Arquivo de testes do Windows é de fato checado | erro proposital → pego | ✅ |
| 3 | Configuração do instalador Windows válida | `tauri build --config src-tauri/tauri.windows.conf.json` | ✅ |
| 4 | Linux sem regressão: core e backend | `cargo test --workspace` | ✅ |
| 5 | Linux sem regressão: e2e | `scripts/e2e-webdriver.sh` | ✅ 27/27 |

**Não coberto (precisa de Windows):** tudo em execução: ConPTY, named pipe, shells detectados, `claude.exe`, hooks no Claude do Windows, instalador, SmartScreen. Roteiro de 16 itens em `docs/WINDOWS.md`.

## 2026-10-16: primeiro teste do usuário no Windows

### Testes de ConPTY presos: só `"\x1b[6n"` na saída
- **Sintoma (Windows, `cargo test -p colmeia-core`):** 3 de 5 testes de `pty_windows` falharam; a saída capturada era só `"\u{1b}[6n"` (e `"tela-anterior\r\n\u{1b}[6n"` no do histórico). Passaram os 2 que não dependem da saída (fechar processo; detectar shells).
- **Causa raiz:** o portable-pty cria o ConPTY com `PSEUDOCONSOLE_INHERIT_CURSOR` (`portable-pty-0.9.0/src/win/psuedocon.rs:87`, fixo no crate). Com ele o Windows pergunta a posição do cursor (DSR, `ESC[6n`) ao abrir e **segura toda a saída do programa até receber resposta**. No app o xterm.js responde; nos testes ninguém respondia.
- **Consequências no app, além dos testes:** (1) agente aberto pelo MCP sem tela ligada ficaria parado no Windows; (2) nas duas plataformas, redesenhar o histórico (janela destacada, devolver ao grid, recarregar) fazia o xterm responder de novo a perguntas antigas do histórico, e essas respostas iam ao programa como texto digitado.
- **Solução:** (core, Windows) o painel responde a primeira pergunta (`ESC[1;1R`) e a tira da saída, para nenhuma tela responder de novo; (tela, ambas) respostas automáticas do xterm são descartadas enquanto o histórico é processado (callback do `write`).
- **Prevenção:** teste unitário `tira_a_pergunta_inicial_do_conpty`; os 5 testes de `pty_windows` devem passar no Windows (a confirmar pelo usuário).
- **Limite conhecido:** a resposta "linha 1, coluna 1" faz o ConPTY desenhar a partir do topo; num shell restaurado com histórico, o começo pode sobrepor a tela antiga visível (a confirmar no teste 14).

### "Processo encerrado" nunca chegava no Windows
- **Sintoma (2º teste do usuário):** com a saída já chegando, 2 testes falharam: `saida_e_codigo_de_saida_pelo_conpty` (código de saída `None` em vez de `Some(7)`) e `historico_..._status_vira_exited` (status nunca `Exited`). O processo (`cmd /c ... & exit 7`) tinha terminado.
- **Causa raiz:** o core só emitia `Exited` depois do fim da leitura da saída (EOF). No Linux o EOF vem quando o processo sai; **no ConPTY o canal de saída fica aberto enquanto o pseudoconsole existir**, e o painel o mantinha aberto. A leitura nunca terminava. No app, um Claude que saísse sozinho nunca apareceria como encerrado no Windows.
- **Solução:** uma thread espera o processo; no Windows, ao fim dele, fecha o pseudoconsole; a leitura recebe o resto e termina; `Exited` segue sendo o último evento. Fechar um painel agora fecha o PTY antes de esperar (hangup no Linux, CTRL_CLOSE no Windows), restaurando a saída educada antes do `TerminateProcess`.
- **Prevenção:** os 5 testes de `pty_windows` (a confirmar no Windows); suíte Linux 3× sem falha; e2e 27/27.

## 2026-10-16: primeiro uso do app no Windows (relato do usuário)

### 1. Comunicação app ↔ MCP/hooks falhando: "named pipes do not support I/O timeouts"
- **Sintoma:** o orquestrador recebeu esse erro em `spawn_agents`; o status dos painéis ficou em "iniciando" e "precisa de você" nunca apareceu.
- **Causa raiz:** `set_recv_timeout`/`set_send_timeout` no `Stream` do interprocess não são suportados em named pipes; o erro derrubava toda requisição, inclusive os hooks.
- **Solução:** no Windows, sem tempo limite no pipe; o cliente roda a requisição numa thread e limita a espera (`recv_timeout`).

### 2. "Conectar" respondendo "...não apareceu em None"; Claude abrindo em "/"
- **Causa raiz:** `home()` lia só `HOME`, que não existe no Windows (`USERPROFILE`). Afetava também a pasta inicial dos terminais (viraram "/") e a busca do `claude.exe` em `~\.local\bin`.
- **Solução:** `HOME` ou, no Windows, `USERPROFILE`.

### 3. Não dá para arrastar painéis (e provavelmente o X das abas)
- **Causa raiz (conhecida no Tauri/WebView2):** com `dragDropEnabled` ligado (padrão), o Tauri intercepta arrastar-e-soltar para receber arquivos e o arrastar do HTML (usado pelo dockview) deixa de funcionar no Windows.
- **Solução:** `dragDropEnabled: false` na janela principal e `disable_drag_drop_handler()` nas destacadas (o Colmeia não recebe arquivos soltos).
- **Risco adicional corrigido:** fechar o pseudoconsole pode bloquear no Windows e acontecia na thread da interface (`close_pane` síncrono + `Drop`). Agora o PTY é fechado na thread de encerramento e `close_pane` é async.

### 4. Shells "não abrem"
- **Causa provável (UX):** os botões powershell/cmd/git bash da seção SHELL só escolhiam o tipo; abrir era em ABRIR → Shell. Agora clicar no shell já abre um terminal dele. WSL removido a pedido.
- **A confirmar:** se ABRIR → Shell também falhava, a mensagem no rodapé dirá o motivo.

## Confirmação do usuário (2026-10-16)
Depois dos commits `ba3944e` (fim do processo no ConPTY) e `90833ab` (pipe, pasta do usuário, arrastar, fechar, shells), o usuário testou no Windows o instalador `Colmeia_0.1.0_x64-setup.exe` e respondeu: **"testes do commit ba3944e..90833ab — shells ok — agora sim funcionando perfeitamente"**.

Evidência no print enviado:
- orquestrador ("usando o colmeia, crie dois agentes, um chamado kuririn e o outro goku...") chamou o Colmeia 4 vezes e montou a tabela kuririn=UM (id 6), goku=DOIS (id 7);
- os dois agentes abertos no grid com `claude.exe` (Claude Code 2.1.301), status "concluído" e barra lateral "3 de 3 concluídos";
- shells powershell, cmd e git bash listados; projeto aberto com árvore de arquivos;
- grid com painéis divididos (arrastar funcionando).

| Item do roteiro (`docs/WINDOWS.md`) | Resultado |
|---|---|
| `cargo test -p colmeia-core` (inclui `pty_windows`) | ✅ após `ba3944e` |
| Shells (powershell, cmd, git bash) | ✅ "shells - ok" |
| Claude no painel; status trabalhando → concluído (hooks no Windows) | ✅ |
| Orquestração via MCP (2 agentes, resultados lidos) | ✅ |
| Projeto com árvore de arquivos | ✅ (visível no print) |
| Arrastar painéis / X das abas | ✅ ("funcionando perfeitamente") |
| Ícone novo e imagens do instalador (`a3de86a`) | ✅ confirmado pelo usuário: "deu tudo certo com ícones e imagem" |

## Pendências
- [x] Teste do usuário num Windows: **funcionando** (2026-10-16).
- [x] Ícone novo e imagens do instalador no Windows (`a3de86a`): confirmados (2026-10-16).
- [ ] Job Object para encerrar filhos soltos do console.
- [ ] e2e automatizado no Windows (tauri-driver + msedgedriver), idealmente em CI.

## 2026-10-16: ícone novo e imagens do instalador
- Imagem do usuário (`assets/colmeia-original.png`, 1254×1254, fundo preto) virou o ícone: fundo **externo** removido por preenchimento a partir dos 4 cantos (fuzz 7%), para as telas pretas dos terminais, dentro do hexágono, continuarem opacas (filtro "remover preto" as furaria). Recorte, quadrado com 6% de margem, 1024×1024 → `assets/icone-colmeia.png` → `tauri icon` (Linux e Windows; `.ico` com 16–256 px). Conferido sobre fundo claro e escuro e em 32 px.
- Instalador Windows (`src-tauri/installer/`, BMP 24 bits): NSIS barra lateral 164×314 e cabeçalho 150×57; WiX diálogo 493×312 (faixa escura de 164 px à esquerda; o texto do WiX vai na parte branca) e banner 493×58. Configurados em `tauri.windows.conf.json` (validado com `tauri build --config`).
- A pasta `icons/` criada pelo usuário foi substituída por `assets/colmeia-original.png` (mesmo arquivo, nome sem espaços).

## 2026-10-16 (noite): segundo ícone — abelha no hexágono
- **Arquivos tocados:** `assets/colmeia-original.png`, `assets/icone-colmeia.png`, `src-tauri/icons/{32x32,64x64,128x128,128x128@2x,icon}.png`, `icon.ico`, `icon.icns`, `src-tauri/installer/*.bmp`, `src-tauri/build.rs`, `excalidraw/12-icone-novo.excalidraw`.
- Imagem nova do usuário: `icons/Emblema Hexagonal com Abelha Dourada.png` (1254×1254, fundo preto com brilho laranja). Copiada para `assets/colmeia-original.png` (a anterior continua no git, `a3de86a`). A pasta `icons/` do usuário foi **mantida**.
- **Fundo:** mesmo princípio do primeiro ícone (preenchimento a partir dos 4 cantos, para o preto de dentro do hexágono da abelha continuar opaco), mas com alfa suave em vez de corte: na região externa (pixels ligados aos cantos com canal máximo ≤ 120), alfa = (máx − 16) / (120 − 16) e a cor é desfeita do preto (rgb·255/máx). Assim o brilho laranja vira halo translúcido. **Descartado:** alfa sem piso de ruído; o preto da imagem tem ruído até (8,8,8), que virava um contorno acinzentado visível em fundo branco. O anel preto em volta do hexágono central está ligado ao fundo pelas frestas e fica transparente (aceitável: em fundo claro vira um anel claro).
- Recorte pelo alfa > 8, quadrado com 6% de margem, 1024×1024 → `assets/icone-colmeia.png` → `npx tauri icon -o <pasta temporária>`; copiados só os 7 arquivos que o projeto usa (os de Android/iOS/Square* não). `.ico` com 16, 24, 32, 48, 64 e 256 px.
- **Instalador:** as 4 BMPs têm fundo uniforme por linha (conferido). Caixa do ícone antigo medida pela diferença para o fundo da linha (barra NSIS 27,49–137,174; diálogo WiX 28,55–135,176; cabeçalho NSIS 98,5–140,51; banner WiX 438,6–479,51); a caixa (+3 px) foi repintada com a cor de fundo da linha e o ícone novo foi colado centralizado, sem distorcer. Textos ("Colmeia", "agentes Claude em grid") intocados. Salvas como BMP 24 bits.

### Problema: `colmeia.exe` continuava com o ícone antigo
- **Sintoma:** após `npm run tauri build`, o `Colmeia_0.1.0_x64-setup.exe` mostrava o ícone novo, mas o ícone extraído de `target\release\colmeia.exe` (`[System.Drawing.Icon]::ExtractAssociatedIcon`) era o antigo.
- **Causa raiz:** o ícone do `.exe` é embutido pelo `build.rs` (`tauri_build::build()` gera `out/resource.rc` com `32512 ICON "...\icons\icon.ico"` e compila `resource.lib`). O `tauri-build` só declara `rerun-if-changed` para `tauri.conf.json`, `tauri.windows.conf.json` e `capabilities`; trocar `icons/icon.ico` não fazia o cargo rodar o build script de novo, e o `resource.lib` das 17:54 (ícone antigo) foi reaproveitado.
- **Como cheguei nela:** `target/release/build/colmeia-*/output` só listava esses três `rerun-if-changed`; `resource.lib` com data 17:54, anterior à troca do ícone.
- **Solução:** `src-tauri/build.rs` passa a emitir `cargo:rerun-if-changed=icons`. Depois do build, `output` lista `rerun-if-changed=icons`, `resource.lib` é das 18:34 e o ícone extraído do `colmeia.exe` é o novo.
- **Prevenção:** a própria linha no `build.rs`; serve para qualquer troca de ícone futura.
- (Hipótese, não verificada: o primeiro ícone, em `a3de86a`, não teve esse problema porque o mesmo commit mudou o `tauri.windows.conf.json`, que faz o build script rodar de novo.)

### Outro tropeço: "arquivo já está sendo usado por outro processo"
- O primeiro `npm run tauri build` falhou no empacotamento (`os error 32`). O cargo mostrou `Blocking waiting for file lock on build directory`: havia outro build rodando ao mesmo tempo nessa pasta, e os dois disputaram o mesmo arquivo do bundle. Depois que esse outro terminou, o build seguinte passou. Nenhum processo foi encerrado.

### Testes
| # | O que testa | Como | Resultado |
|---|---|---|---|
| 1 | Fundo transparente limpo | composição sobre branco e sobre cinza-escuro | ✅ sem contorno |
| 2 | Legível pequeno | 32 px sobre branco, cinza-claro, cinza-escuro, preto e azul | ✅ |
| 3 | Tamanhos gerados | leitura do `.ico` e dos PNGs | ✅ ico 16–256; PNG 32/64/128/256/512 RGBA |
| 4 | Telas do instalador | visualização das 4 BMPs (antes e depois) | ✅ ícone novo, texto intacto, 24 bits |
| 5 | Build | `npm run tauri build` | ✅ `nsis\Colmeia_0.1.0_x64-setup.exe` e `msi\Colmeia_0.1.0_x64_en-US.msi` |
| 6 | Ícone embutido | `ExtractAssociatedIcon` no `colmeia.exe` e no setup | ✅ os dois com o ícone novo (depois da correção do `build.rs`) |

**Não coberto:** a instalação em si e a aparência na barra de tarefas/atalho. O Windows guarda ícones em cache; se o atalho continuar com o ícone antigo depois de instalar, isso é o cache do Explorer, não o arquivo.

### Depois de instalar: atalho com o ícone antigo
- **Sintoma:** o atalho criado pelo instalador (Área de Trabalho e Menu Iniciar) aparecia com o ícone antigo.
- **Causa raiz:** cache de ícones do Explorer. O atalho aponta para `%LOCALAPPDATA%\Colmeia\colmeia.exe` com `IconLocation=",0"` (ícone de dentro do exe), e esse exe (18:39:32, do build corrigido) tem o ícone novo.
- **Como cheguei nela:** `ExtractAssociatedIcon` no `colmeia.exe` instalado e no `.lnk` da Área de Trabalho: os dois devolvem o ícone novo. (O hash do exe instalado é diferente do de `target\release\colmeia.exe` porque o bundler do Tauri altera o exe de `target` depois de empacotar, às 18:39:36; o tamanho é o mesmo.)
- **Solução:** `ie4uinit.exe -show`, que faz o Explorer recarregar os ícones. Nada no projeto precisa mudar.
