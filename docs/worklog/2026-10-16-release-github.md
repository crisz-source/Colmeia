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
