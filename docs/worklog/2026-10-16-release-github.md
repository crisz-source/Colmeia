# Primeira release no GitHub (v0.1.0, Windows)

- **Data:** 2026-10-16
- **Status:** concluído
- **Arquivos tocados:** nenhum do projeto; tag `v0.1.0` e release no GitHub

## Objetivo
Publicar no GitHub o que foi feito, com os instaladores do Windows numa release.

## Plano executado
1. Código: já estava no GitHub (`d8c0d5d` e `6ba5179`, enviados pelo usuário às 18:56–18:57; `main` = `origin/main` depois do `git fetch`).
2. Segredos: `git grep` por chave privada, `password=`, `JWT_KEY=`, `ghp_`, `sk-ant-` só achou valores falsos de teste (`auditlog.rs`, `k8s.rs`). O worklog F11 cita os nomes das credenciais do HML, não os valores.
3. Instalador igual ao código: nenhum arquivo de `src`, `src-tauri/src`, configs, `icons`, `installer` é mais novo que o `-setup.exe` (18:39).
4. `gh` 2.102.0 instalado por `winget --scope user`; login do usuário (`gh auth login --web`).
5. `git tag -a v0.1.0 6ba5179` + push; `gh release create v0.1.0 --verify-tag` com o `.exe` e o `.msi`.

## Problemas encontrados
Nenhum.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Release publicada (não rascunho) | `gh release view v0.1.0 --json tagName,isDraft,assets` | ✅ `v0.1.0`, `isDraft=false` |
| 2 | Arquivos idênticos aos locais | sha256 do GitHub vs `sha256sum` local | ✅ setup `1bd4013d…b2f7`, msi `a8848f17…06f7` |

**Não coberto:** baixar e instalar a partir da página da release.

## Estado final
https://github.com/crisz-source/Colmeia/releases/tag/v0.1.0. O repositório é **privado**: só quem tem acesso baixa.

## Pendências
- [ ] Workflow do GitHub Actions para gerar e publicar os instaladores a cada tag.
- [ ] `icons/` (imagem original da abelha) foi commitada em `d8c0d5d`; duplica `assets/colmeia-original.png`. Usuário decide se remove.

---

## 2026-10-17: v0.2.0 (F13)

Pedido: publicar os instaladores com a F13 (a v0.1.0 é de antes dela).

1. Versão 0.1.0 → 0.2.0 em `Cargo.toml` (workspace), `src-tauri/tauri.conf.json`, `package.json`, `package-lock.json`; `Cargo.lock` atualizado pelo build. As versões do MCP, do `--version` e do `ping` vêm de `CARGO_PKG_VERSION` e acompanham sozinhas.
2. Docs com o nome do instalador: `WINDOWS.md`, `ARQUITETURA.md` (exemplo do `serverInfo`), roteiro `testar_oque_foi_feito_em_17-10-2026.md`.
3. `cargo test --workspace`: 121 passaram, 0 falharam. `npx tauri build`: `Colmeia_0.2.0_x64-setup.exe` (1.90 MiB) e `Colmeia_0.2.0_x64_en-US.msi` (3.27 MiB); `colmeia.exe --version` → `colmeia 0.2.0`; ajuda do `colmeia-cli.exe` cita `auditar-azure` e `COLMEIA_TEAMS_WEBHOOK`.
4. Commit, `git tag -a v0.2.0`, push, `gh release create v0.2.0 --verify-tag` com os dois arquivos.

**Problema (ambiente, não do projeto):** `gh: command not found` no Bash e no PowerShell desta sessão. Causa: o `gh` foi instalado pelo winget depois que a sessão abriu, e o PATH dela é o da abertura. Solução: chamar pelo caminho completo (`%LOCALAPPDATA%\Microsoft\WinGet\Packages\GitHub.cli_*\bin\gh.exe`). Num terminal novo, `gh` funciona direto.

| # | O que testa | Resultado |
|---|---|---|
| 1 | Release publicada | `isDraft=false`, marcada como Latest; https://github.com/crisz-source/Colmeia/releases/tag/v0.2.0 |
| 2 | sha256 do GitHub = local | ✅ setup `a8dede51…2214`, msi `36380072…56a1` |

**Não coberto:** instalar a partir do download (roteiro, bloco 1, instala a partir do arquivo local, que é o mesmo).

---

## 2026-10-17: v0.2.1 (correção do Azure)

Correção de `docs/worklog/2026-10-17-azure-real-utf8.md` (tag com acento quebrava IPs e NSGs). Versão 0.2.0 → 0.2.1 nos mesmos arquivos da v0.2.0. `cargo test --workspace`: 121 passaram. `target/release/colmeia-cli.exe auditar-azure` contra o Azure real: `0 P0 · 2 P1 · 4 P2`, sem leitura falhando. sha256: setup `912e14fc…22ae`, msi `655a12a8…82d4`.

---

## 2026-10-17: v0.3.0 (F14, playbook Auditar Azure)

Versão 0.2.1 → 0.3.0 (mesmos arquivos). `cargo test --workspace`: 127 passaram. `colmeia.exe --version` → `colmeia 0.3.0`; `dist/index.html` com o botão "Auditar Azure". sha256: setup `506bf926…ffa4`, msi `729c3aca…4882`. Detalhes da fase: `docs/worklog/2026-10-17-f14-playbook-azure.md`.
