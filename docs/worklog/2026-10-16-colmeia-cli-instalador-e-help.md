# colmeia-cli: ausente na instalação e `--help` com código de erro

- **Data:** 2026-10-16
- **Status:** concluído (falta o usuário reinstalar com o instalador novo)
- **Arquivos tocados:** `src-tauri/src/bin/colmeia-cli.rs`, `src-tauri/src/lib.rs`

## Objetivo
O `colmeia-cli.exe` (auditoria pela linha de comando, para agendar) precisa vir
no instalador, e `colmeia-cli --help` não pode sair com código de erro: um
agendador ou pipeline leria 3 como falha.

## Plano executado
1. Corrigir o código de saída do `--help` no `colmeia-cli.rs`.
2. Testar a hipótese de que o instalador só estava desatualizado: gerar de novo
   e procurar o `colmeia-cli.exe` dentro do `.msi` e do NSIS.
3. Só mudar a configuração do bundle se o CLI não viesse (não foi preciso).

Desvio: `npm run tauri build` falhou com `failed to remove file
target\release\colmeia.exe ... Acesso negado (os error 5)`, porque o Colmeia em
uso roda desse arquivo (PID 8692). Em vez de fechá-lo, o build rodou com
`CARGO_TARGET_DIR` numa pasta temporária; os instaladores foram copiados depois
para `target\release\bundle\`.

## Problemas encontrados

### colmeia-cli.exe não está em %LOCALAPPDATA%\Colmeia
- **Sintoma:** a pasta de instalação só tinha `colmeia.exe`, `uninstall.exe` e
  `run/`; o `docs/DEVOPS.md` e a ajuda do CLI dizem "instalado ao lado do
  colmeia.exe".
- **Causa raiz:** o instalador instalado foi gerado às 10:22 (data do
  `.msi` em `target\release\bundle\msi`), antes de `src-tauri/src/bin/colmeia-cli.rs`
  existir (o arquivo ainda nem está no git, `?? src-tauri/src/bin/`). Não havia
  configuração faltando: o bundler do Tauri 2 já empacota todos os binários do
  crate.
- **Como cheguei nela:** gerei o instalador de novo, sem mudar nenhuma
  configuração, e procurei o CLI nos scripts do bundler. Saída do grep:
  `main.wxs:122 <File Id="Bin_colmeia_cli" Source="...\release\colmeia-cli.exe"/>`,
  `installer.nsi:659 File /a "/oname=colmeia-cli.exe" ...` e
  `installer.nsi:778 Delete "$INSTDIR\colmeia-cli.exe"` (também sai na desinstalação).
- **Solução:** nenhuma mudança de configuração; gerar e instalar o instalador novo.
- **Prevenção:** nenhuma automática. Ao adicionar um binário, gerar o instalador
  de novo antes de documentar que ele é instalado.

### `colmeia-cli --help` saía com código 3
- **Sintoma:** `colmeia-cli.exe --help` mostrava a ajuda e saía com 3 (erro).
- **Causa raiz:** em `colmeia-cli.rs`, tudo o que não era `auditar`/`comparar`
  caía no mesmo ramo, que fazia `.max(i32::from(!args.is_empty()) * 3)`:
  com qualquer argumento, inclusive `--help`, o código virava 3.
- **Como cheguei nela:** execução (`saida=3`) e leitura do ramo `_` do `match`.
- **Solução:** ramos separados: `None | -h | --help | --ajuda` mostra a ajuda e
  sai com 0; subcomando desconhecido avisa no stderr, mostra a ajuda e sai com
  `CLI_ERROR` (3, reexportado de `cli::ERROR` em `lib.rs`).
- **Prevenção:** nenhuma automática (o dispatch está no `main` do binário, sem
  teste unitário); a tabela abaixo é o teste manual.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | ajuda e códigos de saída (debug) | `colmeia-cli.exe <arg>` para `--help`, vazio, `-h`, `--ajuda`, `xyz`, `auditar --help`, `auditar` | ✅ 0, 0, 0, 0, 3, 0, 3 |
| 2 | suite do backend | `cargo test -p colmeia` | ✅ 70 passed |
| 3 | instaladores gerados | `CARGO_TARGET_DIR=<tmp> npm run tauri build` | ✅ `.msi` e `-setup.exe` |
| 4 | CLI dentro do `.msi` | `msiexec /a <msi> /qn TARGETDIR=<dir>` e procurar `colmeia-cli.exe` | ✅ `PFiles\Colmeia\colmeia-cli.exe` |
| 5 | CLI empacotado, ajuda e erro | `colmeia-cli.exe --help` / `xyz` | ✅ 0 / 3 |
| 6 | CLI empacotado, auditoria real | `colmeia-cli.exe auditar --contexto rancher-desktop --verificacoes pods --sem-salvar` | ✅ 2 P1, código 1 |

**Saída relevante:**
```
Auditoria de rancher-desktop (DEV) em 2026-10-16T20:08:37Z: 0 P0 · 2 P1 · 1 P2
  P1  Pending · Deployment colmeia-teste/gigante
  P1  CrashLoopBackOff · Deployment colmeia-teste/quebra
auditar -> 1
```

**Não coberto:** a instalação de verdade pelo `-setup.exe` (não instalei para
não mexer no Colmeia em uso). Para conferir depois de instalar:
`& "$env:LOCALAPPDATA\Colmeia\colmeia-cli.exe" --help; $LASTEXITCODE` (esperado 0).

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Só gerar o instalador de novo | ✅ adotada | o bundler já inclui o CLI; o instalador antigo era anterior a ele |
| `bundle.externalBin` (sidecar) ou `bundle.resources` | ❌ descartada | desnecessária e duplicaria o arquivo |
| Fechar o Colmeia aberto para liberar `target\release\colmeia.exe` | ❌ descartada | é o app em uso pelo usuário |
| Build em `CARGO_TARGET_DIR` separado | ✅ adotada | não toca no executável em uso |

## Estado final
Instaladores novos em `target\release\bundle\nsis\Colmeia_0.1.0_x64-setup.exe`
e `target\release\bundle\msi\Colmeia_0.1.0_x64_en-US.msi`, com o
`colmeia-cli.exe`. Depois de instalar, ele fica em `%LOCALAPPDATA%\Colmeia\`.

## Pendências
- [ ] Usuário: fechar o Colmeia, instalar o `-setup.exe` novo e conferir o `--help` (comando acima).
- [ ] Commitar `src-tauri/src/bin/` e `src-tauri/src/cli.rs` (ainda fora do git).
