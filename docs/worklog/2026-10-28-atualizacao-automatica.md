# Atualização automática pelas releases (0.7.0)

- **Data:** 2026-10-28
- **Status:** concluído
- **Arquivos tocados:** `src-tauri/src/atualizacao.rs` (novo), `src-tauri/src/lib.rs`, `src-tauri/Cargo.toml`,
  `src-tauri/tauri.conf.json`, `src-tauri/tauri.windows.conf.json`, `.github/workflows/build.yml`, `index.html`,
  `src/app.ts`, `src/styles.css`, `Cargo.toml`/`package.json` (0.7.0), `docs/{MANUAL,REGRAS,ARQUITETURA,WINDOWS}.md`,
  `excalidraw/{24-atualizacao,25-colmeia-e-agentes}.excalidraw` + geradores.
  Fora do repositório: chave de assinatura em `%USERPROFILE%\.tauri\colmeia-updater.{key,key.pub,senha}`;
  secrets `TAURI_SIGNING_PRIVATE_KEY` e `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (gravados pelo usuário).

## Objetivo

Publicar a release e, daí em diante, o Colmeia se atualizar sozinho: ao sair versão nova, um aviso no app com o
número da versão e dois botões, "Atualizar agora" e "Atualizar depois"; "depois" faz o aviso voltar 3 horas após
o clique.

## Plano executado

1. Repositório privado: sem login, o app não baixa asset de release. Pergunta ao usuário; escolhido **login do `gh`
   da máquina** (o token vem de `gh auth token` a cada consulta, nunca é gravado).
2. `tauri-plugin-updater` 2.14.1 (lido o código: com `Accept` próprio, o plugin não troca o cabeçalho na consulta
   nem no download; no Windows roda o NSIS com `/P /UPDATE /R` e sai com `exit(0)`; `on_before_exit` roda antes).
3. Chave minisign gerada com senha aleatória (`tauri signer generate --ci`). Pública em `plugins.updater.pubkey`;
   `requireSignedVersion: true` (a assinatura do CLI traz `version:`; conferido no `.sig` local).
4. `atualizacao.rs`: `gh api repos/.../releases/latest` → URL da API do asset `latest.json` → updater com
   `Authorization: Bearer` + `Accept: application/octet-stream`. Adiamento em `<dados>/atualizacao.json`.
5. Comandos `update_check` (respeita o adiamento), `update_later` (+3 h), `update_now` (pede confirmação com agentes
   ocupados; salva a sessão em `on_before_exit`). `COLMEIA_UPDATE_NO_INSTALL` só para teste: baixa e confere sem instalar.
6. Interface: cartão no alto da barra esquerda; consulta 5 s após abrir e a cada 30 min; adiado, agenda para o fim
   do adiamento. Erro da consulta aparece em **Sobre**.
7. CI (job `release`): build com os secrets; sobe `.exe`, `.msi`, `.sig`; monta `latest.json` com a URL da API do
   instalador e sobe por último.
8. **Desvio:** gravar os secrets foi bloqueado pela permissão; o usuário rodou os dois `gh secret set`.

## Problemas encontrados

Um na publicação (notas da release, abaixo dos testes). Achado à parte nos agentes: seção "Agentes do usuário".

## Testes feitos

| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Unitários (adiamento, achar `latest.json`) | `cargo test` em `src-tauri` | ✅ 22 passaram (2 novos) |
| 2 | Lint | `cargo clippy --all-targets` | ✅ sem aviso |
| 3 | Assinatura local | `npx tauri build` com a chave | ✅ `.sig` gerado; `trusted comment: ... version:0.7.0` |
| 4 | Interface no Windows | `node tests/e2e/ui-windows.mjs` | ✅ 13 de 13 |
| 5 | CI da tag | run 40744733288 | ✅ windows + release; release com `.exe`, `.msi`, `.exe.sig`, `latest.json` |
| 6 | Atualização contra a release real (app 0.6.9 isolado, `COLMEIA_UPDATE_NO_INSTALL`) | `node scratchpad/update_e2e.mjs ...` | ✅ 5 de 5 (saída abaixo) |

**Saída do teste 6:**
```
✅ aviso: {"hidden":false,"now":"Atualizar agora","sub":"Você está na 0.6.9. O Colmeia fecha e abre de novo; a sessão pode ser restaurada.","title":"Nova versão: 0.7.0"}
✅ "depois": aviso escondido, adiado por 10799 s (3 h = 10800)
✅ consulta durante o adiamento: {"state":"snoozed","until":1793223815}
✅ adiamento vencido: aviso volta (Nova versão: 0.7.0)
✅ "agora" (sem instalar): baixou 2404439 bytes e a assinatura conferiu — {"downloaded":2404439,"version":"0.7.0"}
tudo passou
```
Isso cobre o caminho do repositório privado: token do `gh`, API → `latest.json`, redirecionamento do GitHub para o
arquivo, download do instalador e conferência da assinatura com a chave pública.

**Não coberto:** o passo final (rodar o NSIS com `/P /UPDATE /R`, fechar e reabrir) não foi executado, porque
fecharia o Colmeia em uso. Acontece de verdade na primeira atualização 0.7.0 → 0.7.1. Recusa de instalador
adulterado não foi testada aqui (é o `verify` do plugin).

### Notas da release vieram do commit
- **Sintoma:** a release v0.7.0 e o `notes` do `latest.json` traziam a mensagem do commit, não a da tag anotada.
- **Causa raiz:** `actions/checkout` traz só o commit; sem o objeto da tag, o `gh release create --notes-from-tag`
  cai na mensagem do commit (a 0.6.0 não mostrou porque a mensagem da tag e a do commit eram parecidas).
- **Solução:** `git fetch --force origin refs/tags/$TAG:refs/tags/$TAG` antes de criar a release; notas da v0.7.0
  corrigidas com `gh release edit --notes-file` (texto da tag). O `latest.json` da 0.7.0 ficou com as notas do
  commit; o app não exibe esse campo.
- **Prevenção:** verificar as notas na próxima tag (0.7.1).

## Abordagens consideradas

| Abordagem | Decisão | Motivo |
|---|---|---|
| Token do `gh` da máquina, repositório privado | ✅ adotada | escolha do usuário; nenhum segredo no app |
| Tornar o repositório público | ❌ | escolha do usuário |
| Repositório público só de releases | ❌ | escolha do usuário |
| Token fixo dentro do app | ❌ | segredo distribuído no executável |
| Usar o token `ghp_` colado pelo usuário | ❌ | desnecessário (o `gh` já estava logado com escopo `repo`); não foi gravado |
| Atualizador próprio (baixar e rodar o `.exe`) | ❌ | o plugin já confere assinatura e versão |
| Adiamento só em memória | ❌ | o pedido é "3 horas a partir do clique", mesmo reabrindo o app |
| Instalar de verdade no teste | ❌ | o instalador fecharia o Colmeia em uso; teste baixa e confere sem instalar |

## Estado final

- Versão 0.7.0 com atualização automática. Instalar a 0.7.0 à mão **uma vez**; as próximas chegam pelo aviso.
- Publicar: trocar a versão em `Cargo.toml`, `package.json`, `src-tauri/tauri.conf.json` (+ `npm install
  --package-lock-only`), commit, `git tag -a vX.Y.Z -m "..."`, `git push origin main vX.Y.Z`.
- Guardar backup de `%USERPROFILE%\.tauri\colmeia-updater.key` e `.senha`: sem eles nenhuma instalação aceita versão nova.

## Agentes do usuário (pacote novo, mesmo dia)

- `C:\meus-agentes\agents` e `skills` substituídos pelo pacote `Downloads\meu-projeto-agents_novo` (iguais byte a
  byte, conferido com `cmp`); `permissoes.json` igual ao `settings.json` novo; `CLAUDE.md` copiado como referência
  (plugin não carrega `CLAUDE.md`). Cópia anterior no scratchpad da sessão.
- Teste com o Claude real: `disallowedTools: Skill, Agent` funciona (o agente lista só Bash, Read, Write, Glob,
  Grep), mas o agente ainda poderia **ler** o `SKILL.md` de outro agente com `Read`.
- **Aberto:** o agente respondeu `SEM-SKILL` (conteúdo da skill não está no contexto) em 4 variantes, com e sem
  `disallowedTools`. Logo a causa não é o bloqueio novo. O teste de 0.6.0 ("sigo a skill k8s-cluster-audit")
  mostrava só o nome, não o conteúdo. Investigação interrompida a pedido do usuário; próximo passo: repetir o
  plugin mínimo que passou antes (`skills: sk-teste`, `model: haiku`) e cortar as diferenças (modelo,
  `allowed-tools`, tamanho da skill).

## Pendências

- [ ] Primeira instalação real pelo aviso só acontece na 0.7.1 (o teste baixa e confere, não instala).
- [ ] Skill do agente não pré-carregada (acima).
- [ ] Restos de testes em `/tmp` (`colmeia-plugin-*`, `colmeia-ui-*`): os testes não apagam as pastas temporárias.
