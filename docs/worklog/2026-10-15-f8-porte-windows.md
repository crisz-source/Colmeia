# F8: porte para Windows

- **Data:** 2026-10-15
- **Status:** código pronto e compilando para Windows; **não executado num Windows** (teste do usuário, roteiro em `docs/WINDOWS.md`)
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

## Pendências
- [ ] Teste do usuário num Windows (roteiro em `docs/WINDOWS.md`).
- [ ] Job Object para encerrar filhos soltos do console.
- [ ] e2e automatizado no Windows (tauri-driver + msedgedriver), idealmente em CI.
