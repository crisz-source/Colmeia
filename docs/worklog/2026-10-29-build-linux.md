# Build do Colmeia no Linux, em rodadas por log no Git

- **Data:** 2026-10-29
- **Status:** parcial (build e testes verdes no Linux; falta abrir o app)
- **Arquivos tocados:** `scripts/linux-build.sh`, `docs/linux-build/log.txt` (gerado no Linux)

## Objetivo
Voltar a compilar o Colmeia para Linux (binário + `.deb`). O job `linux` do CI
está desligado desde 2026-10-18 (só roda por `workflow_dispatch`); o último
verde foi em `db9e4a0`, e desde então entraram 32 commits (26 arquivos de
código Rust alterados). Sem máquina Linux deste lado, o ciclo é: eu publico →
o usuário faz `git pull` no Linux e roda o script → o log volta por push →
analiso aqui.

## Plano executado
1. Check cruzado do que dá para checar do Windows:
   `cargo check -p colmeia-core --target x86_64-unknown-linux-gnu --tests` → passou.
   O `src-tauri` não dá: depende de GTK/WebKit via pkg-config, que só existe no Linux.
2. `scripts/linux-build.sh`: ambiente (distro, toolchain, pkg-config das libs
   do Tauri) → `npm ci` → `npm run build` → `cargo test --workspace` →
   `npx tauri build` (o `tauri.conf.json` base já tem `targets: ["deb"]`).
   Cada passo grava rc e duração e não interrompe os seguintes. O filtro tira as
   linhas `Compiling`/`Checking`, e `NO_COLOR`/`CARGO_TERM_COLOR=never` tiram as cores ANSI.
3. O log fica em `docs/linux-build/log.txt`: `docs/**` está no `paths-ignore`
   do CI, então o push do log não dispara nem cancela o build do Windows.
4. `--deps` instala a lista apt do job linux do CI; `--push` faz commit e push do log.

## Problemas encontrados

### Ensaio local rodou as ferramentas reais em vez dos stubs
- **Sintoma:** o ensaio com `cargo`/`npm`/`npx` falsos estourou o timeout; o log mostrava `npm ci` real.
- **Causa raiz:** pus o diretório dos stubs no PATH como `C:/Users/...`; o `:` é
  o separador do PATH, então o diretório virou `C` e `/Users/...` e nunca foi achado.
- **Como cheguei nela:** a saída real do npm (`added 25 packages`) no log.
- **Solução:** usar o caminho POSIX `/c/Users/...` no ensaio. Efeito colateral:
  um `npm ci` real (reinstala do lockfile, inócuo) e um `cargo test` interrompido.
- **Prevenção:** no Git Bash, caminho em PATH sempre no formato `/c/...`.

### Cores ANSI no log
- **Sintoma:** `[36mvite v8.3.4 [32m...` no log do ensaio.
- **Causa raiz:** o vite colore a saída mesmo com a saída indo para pipe.
- **Solução:** `export NO_COLOR=1 CARGO_TERM_COLOR=never FORCE_COLOR=0` no script.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Sintaxe | `bash -n scripts/linux-build.sh` | ✅ |
| 2 | Núcleo compila para Linux | `cargo check -p colmeia-core --target x86_64-unknown-linux-gnu --tests` | ✅ |
| 3 | Passo falhando: rc registrado, filtro, segue adiante, saída 1 | stubs no PATH, `cargo` com exit 101 | ✅ |
| 4 | Argumento inválido | `scripts/linux-build.sh --xyz` | ✅ rc=2 |

```
=== PASSO: testes Rust
$ cargo test --workspace
error[E0432]: unresolved import x
=== FIM: testes Rust | rc=101 | 0 s
...
RESULTADO: FALHOU em: testes Rust (rc=101)
```

**Não coberto:** o build real no Linux (é a próxima rodada); `--deps` e
`--push` não foram exercitados aqui.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Script + log pelo Git | ✅ adotada | pedido do usuário; máquina Linux real, com o ambiente gráfico dele |
| Religar o job linux do CI | ❌ por ora | gasta cota do Actions e não testa a máquina do usuário; dá para religar depois do verde |
| Cross-compile do Windows para Linux | ❌ | o webkit2gtk/gtk exigem sysroot Linux; só o núcleo dá para checar |
| Log em `log.txt` na raiz | ❌ | o push dispararia o CI do Windows e cancelaria a rodada em andamento |

## Rodadas
<!-- uma subseção por log analisado -->

### Rodada 1 (log em `2e5f9b9`, branch `master`)
Ubuntu 24.04.5, Wayland, rustc 1.99.0, Node 20.20.0, webkit2gtk-4.1 2.52.6.

| Passo | rc | Tempo |
|---|---|---|
| `npm ci` | 0 | 2 s |
| frontend (tsc + vite) | 0 | 0 s |
| `cargo test --workspace` | 0 | 53 s: 37 + 24 + 21 (PTY) + 2 testes, 0 falhas |
| `npx tauri build` | 0 | 126 s: `Colmeia_0.7.8_amd64.deb` (3,4 MiB), binário 6,7 MiB |

Os 32 commits desde o último verde (`db9e4a0`) não quebraram o Linux.

#### Problema: o log chegou num branch novo `master`, com 189 arquivos virando executáveis
- **Sintoma:** `git pull` na main não trouxe o log; `git ls-remote` mostrou
  `refs/heads/master` (criado por esse push) com o commit `2e5f9b9` "execucao feita",
  que além do log traz `mode change 100644 => 100755` em 189 arquivos.
- **Causa raiz:** do lado Linux, o checkout local estava num branch `master`
  (padrão do `git init`/clone sem branch), não `main`; o push enviou para
  `origin/master`. Os bits de execução vêm de os arquivos estarem com `+x` na
  cópia do Linux (padrão de pasta copiada de NTFS/zip) e de um `git add` de tudo,
  não só do log (o `--push` do script só adiciona o log).
  *Inferido do commit; a origem exata da cópia não foi confirmada.*
- **Solução:** na main entrou só o `docs/linux-build/log.txt` (`git checkout origin/master -- <log>`);
  as mudanças de modo ficaram de fora. O `--push` agora recusa branch diferente de
  `main` antes do build e envia com `git push origin main`.
- **Prevenção:** a proteção no script (testada: branch `teste-tmp` → rc=2 com a instrução).

#### Observação
- O binário Linux tem 6,7 MiB, contra 5,7 MiB no Windows; o requisito do produto
  fala em ~5 MB. Fica como pendência, não bloqueia.
- Aviso do Tauri sobre identificador terminado em `.app`: afeta só macOS.

#### Mudança para a rodada 2: `--run`
Abre `target/release/colmeia` por `RUN_SECS` (padrão 30) e grava o stderr
(avisos de GTK/WebKit/Wayland só aparecem com o app aberto). rc=124
(ainda aberto no fim do tempo) conta como sucesso. Testado com binário falso
que fica aberto (rc=124 → OK) e um que cai com `Error 71` (rc=1 → FALHOU).
