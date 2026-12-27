# 2026-12-27 — Backup cifrado no GitHub (0.12.8)

## O pedido

O usuário quer poder salvar todo o histórico e o estado do Colmeia para não
perder nada ao trocar de PC ou ficar muito tempo sem usar. Depois de descartar
nuvem corporativa (AWS/Azure), escolheu **GitHub** (e, numa próxima versão,
Drive). Decisões fechadas por perguntas:

- **Quem faz:** trabalho interno do Colmeia (não um agente de IA) — roda sozinho,
  não gasta tokens, resultado sempre igual.
- **Segurança:** conteúdo **cifrado com senha do usuário** (as conversas têm
  senhas, chaves e e-mails da PBH em texto puro).
- **O que salva:** completo — a pasta de dados do Colmeia + as conversas do
  Claude Code (`~/.claude/projects`).
- **Chave no PC:** a senha e o token ficam no cofre do sistema (Credential
  Manager do Windows), protegidos pelo login, para o backup das 23h59 rodar
  sozinho. O usuário também guarda a senha para restaurar em outro PC.
- **Fluxo:** Configurações → Backup → um passo (nome do repositório, token,
  senha → cria repositório privado, guarda segredos, primeiro envio). Backup
  diário às 23h59 (opcional) + botão "Fazer backup agora" + "Restaurar neste PC".

## O que foi feito

### Backend — `src-tauri/src/backup.rs`

- **Núcleo de cifra:** `seal` (gzip via `flate2` → cifra age/scrypt) e `open`
  (o inverso); `hash` (sha256 do texto claro) para detectar o que mudou.
- **Coleta:** `coletar()` varre as origens (`colmeia/` = pasta de dados do app;
  `claude/` = `~/.claude/projects`) e pula o efêmero (`run*`, `*.tmp`) e o
  próprio `backup-repo` (evita recursão).
- **Incremental:** um `manifesto.json` guarda relpath → sha256; só recifra o
  que é novo/mudou e remove do backup o que sumiu da origem.
- **GitHub:** `reqwest` (blocking) cria o repositório privado
  (`POST /user/repos`, aceita 422 "already exists") e descobre o login
  (`GET /user`); o `git` do sistema comita e dá push com o token só na URL do
  push (não fica salvo no remote, e é mascarado em mensagens de erro).
- **Segredos:** `keyring` guarda `github-token` e `senha` no serviço
  `Colmeia-Backup`.
- **Agendamento:** `schtasks /SC DAILY /ST 23:59` chamando `colmeia backup`
  (novo subcomando em `main.rs` → `backup_main()`).
- **Restaurar:** baixa o repositório (fetch/reset ou clone), decifra pelo
  manifesto e grava de volta via `destino_de()`; `junta()` descarta `..`/`.`
  para ninguém escrever fora da base.
- Comandos Tauri: `backup_status`, `backup_setup_github`, `backup_now`,
  `backup_set_enabled`, `backup_disconnect`, `backup_restore` (os que fazem
  rede/IO pesado rodam em `spawn_blocking`).

### Frontend — `src/backup.ts`, `index.html`, `src/styles.css`

- Seção **Backup** em Configurações com o estado atual e o botão **Backup…**.
- Diálogo `#backup` que se desenha conforme o estado: formulário de
  configuração (nome do repositório, link para criar o token, senha + repetir,
  aviso de guardar a senha), ou o painel de gestão (repositório, último backup,
  liga/desliga diário, "Fazer backup agora", "Restaurar neste PC", "Desconectar").

## Testes

- `cargo test -p colmeia backup::` — 6/6 (cifra ida e volta, senha errada
  falha, hash muda com o conteúdo, pula efêmero/repo próprio, `junta` não
  escapa da base, destino rejeita prefixo desconhecido).
- `npx tsc --noEmit` — limpo.
- E2E: a tela de Backup abre mostrando o formulário de configuração e o estado
  "não configurado" (sem tocar no GitHub de verdade).

## QA — rodada 1 (reprovada) e correções

O `qa` reproduziu o ciclo completo de backup/restauração (remoto git local, cofre
de teste, pastas falsas) e achou 11 problemas. Correções (causa raiz):

1. **[Crítico] Trocar a senha inutilizava o backup.** A cifra era scrypt por
   arquivo com a senha; recifrar só o que mudava deixava o resto com a senha
   antiga. **Redesenho:** agora há uma **chave de backup** (age x25519). Os dados
   são cifrados para a chave pública (rápido, sem scrypt por arquivo); a chave
   secreta vive em `chave.age`, cifrada com a senha (scrypt, uma vez). Trocar a
   senha recifra só a `chave.age` — teste `senha_protege_a_chave_e_pode_ser_trocada`.
   Isso também resolve o item 5 (lentidão): some o scrypt por arquivo.
2. **[Alto] Diário "ligado" sem tarefa.** `configurar_github` marcava `ativo=true`
   antes do primeiro envio; `restaurar` trazia `ativo=true` e não agendava.
   Agora agenda só após o envio dar certo, e `restaurar` religa se estava ativo.
3. **[Alto] Token em texto puro após restaurar.** `clone`/`remote set-url`
   gravavam o token no `.git/config`. Agora tudo é `fetch`/`ls-remote` com a URL
   do token passada direta (`url_token`), sem remote salvo.
4. **[Alto] Repo existente podia ser público.** O 422 "already exists" era aceito
   sem conferir. Agora `exige_privado` consulta `GET /repos/{repo}` e recusa se
   não for privado.
5. **[Alto] Primeiro backup ~32 min.** Resolvido junto com o item 1 (sem scrypt
   por arquivo).
6. **[Alto] Link do token não abria.** `target="_blank"` é descartado pelo wry.
   Agora o link usa `invoke("open_url")`.
7. **[Médio] Arquivo em uso saía do backup.** `coletar` separa ilegíveis de
   ausentes; só sai o que `!fonte_existe`. O resumo avisa quantos ficaram com a
   versão anterior.
8. **[Médio] Enter fechava o formulário.** Os campos interceptam Enter e
   disparam a ação principal, sem submeter o `<form method="dialog">`.
9. **[Médio] Configurar sobre repo com backup falhava.** Agora detecta a
   `chave.age` no remoto e manda restaurar.
10. **[Médio] Agendamento frágil.** A tarefa passou a usar XML com
    `StartWhenAvailable` e execução na bateria (como as rotinas).
11. **[Baixo] Acabamento.** Campos usam `--border-strong`/`--bg` (existiam);
    `backup.json` saiu do backup (mudava a cada rodada e nunca dava "nada mudou").

## QA — rodada 2 (reprovada) e correções

A rodada 1 saiu toda corrigida; o `qa` reproduziu de novo e achou 6 casos de borda
em `configurar`/`restaurar`. Correções (causa raiz):

1. **[Crítico] Chave nova sobre dados da chave antiga.** Reconfigurar gerava
   outra chave, mas o `backup-repo` local ficava com `manifesto.json`/`dados/`
   da chave velha; os hashes batiam e nada era recifrado → backup ilegível.
   **Correção dupla:** `configurar_github` e `restaurar` começam com o
   `backup-repo` **limpo**; e o manifesto guarda o `destinatario` — se a chave
   mudar, `rodar` apaga `dados/` e recifra tudo.
2. **[Alto] Git corrompia `.age` pequenos.** `core.autocrlf=true` trocava LF por
   CRLF. Agora `preparar_repo` força `core.autocrlf=false` e grava
   `.gitattributes` `* -text`.
3. **[Médio] Diário não religava após restaurar.** Como `backup.json` saiu do
   backup, `c.ativo` vinha sempre `false`. Agora `restaurar` **liga** o diário
   neste PC e, se o `agendar` falhar, grava `ativo=false` com o aviso (não
   ignora o erro).
4. **[Médio] Troca de senha não atômica.** Se o push falhasse, a senha antiga
   deixava de valer. Agora `trocar_senha` desfaz o commit e volta a `chave.age`
   anterior quando o push falha.
5. **[Médio] Restaurar não conferia privado.** `restaurar` chama `exige_privado`
   antes de seguir.
6. **[Baixo] Manifesto em texto puro.** O índice agora vai cifrado
   (`manifesto.age`, cifrado para a chave); o `manifesto.json` em claro fica só
   local, no `.gitignore`, e é reconstruído na restauração.

Testes: `cargo test -p colmeia` 93 (8 de backup, incl. `manifesto_vai_cifrado_e_volta`).

**Confirmação pendente ao Cristhian:** ele falou "privado ou público"; a entrega
só oferece privado (decisão de segurança — nomes de arquivo ficariam visíveis na
árvore de um repo público).

## QA — rodada 3 (reprovada), decisão do Cristhian e correção (opção A)

A rodada 2 saiu corrigida, mas a limpeza da cópia local (apagar o `backup-repo`
antes de a operação dar certo) criou um defeito novo: uma **restauração que
falha** (nome do repo errado, repo público, sem internet) apagava o
`backup-repo` que funcionava. Foi a 3ª reprovação com o mesmo sintoma, então
levei a decisão ao Cristhian (regra do QA). Ele escolheu a **opção A: consertar
antes de lançar.**

Correção (opção A):

- **Pasta temporária + troca atômica.** `configurar_github` e `restaurar` passam
  a trabalhar numa pasta `backup-tmp-*`; o `backup-repo` real (que pode ser um
  backup que funciona) só é substituído por `promover()` **depois** que tudo deu
  certo. Qualquer falha antes disso descarta só a temporária.
- **A senha errada falha antes de tocar em arquivo real:** `restaurar_em` abre a
  chave e o índice antes de gravar qualquer arquivo de volta.
- **`rodar()` recusa estado inconsistente:** se faltar a `chave.age` na cópia
  local, não publica — pede para configurar/restaurar de novo.
- **Sem commit vazio:** `rodar_em` só envia quando algo mudou (o `manifesto.age`
  muda a cada cifragem; antes gerava push à toa).
- **Refatoração para testar o ciclo em disco (sem rede):** `empacotar_com` e
  `desempacotar_com` recebem as origens por parâmetro. Novos testes
  `ciclo_incremental_e_restauracao` (novo/igual/alterado/apagado + restaurar
  noutra máquina) e `trocar_a_chave_recifra_tudo`.
- **Texto:** CHANGELOG e GUIA não dizem mais "nada no repositório pode ser
  aberto" (os nomes de arquivo aparecem na árvore); agora: "o conteúdo dos
  arquivos não pode ser lido; o repositório é privado".

Testes: `cargo test -p colmeia` 95 (10 de backup).

## QA — rodada 4 (reprovada) e correções

A rodada 3 (opção A) resolveu o estrago da operação que falha. A refatoração,
porém, trouxe 2 defeitos novos (não são a mesma reprovação — vieram da mudança):

1. **[Crítico] Restaurar falhava em PC novo** sem `~/.claude/projects`:
   `origens()` só inclui `claude` se a pasta existir, e a restauração passou a
   usar essa lista. **Correção:** `origens_destino()` (usada só na restauração)
   sempre inclui `colmeia` e `claude`; a pasta é criada ao gravar. Teste
   `restaura_criando_pasta_que_nao_existe` + `destino_da_restauracao_inclui_claude_sempre`.
2. **[Alto] Push que falhou não era refeito** e o app dizia "nada mudou":
   `rodar_em` só enviava quando `mudaram>0`. **Correção:** `rodar_em` sempre
   chama `enviar_github`, que comita só se houver mudança (sem commit vazio) e
   sempre dá push — um commit que ficou sem enviar sobe no backup seguinte.
3. **[Baixo] `promover` não era atômica** (apagar-depois-renomear): com um
   arquivo preso, a pasta antiga ficava pela metade. **Correção:** move a atual
   para `backup-tmp-old`, põe a nova no lugar e só então apaga a antiga,
   voltando atrás se falhar.

Testes: `cargo test -p colmeia` 97 (12 de backup).

## QA — rodada 5 (APROVADO COM RESSALVAS)

Os 3 achados da rodada 4 corrigidos; nenhum cenário das rodadas 1–4 voltou a
falhar. Ressalvas, nenhuma com perda de dados nem falso "Ok":

- **[Médio] Dois PCs no mesmo repositório.** Restaurar liga o diário no PC novo
  sem desligar no antigo; depois, o push do antigo é rejeitado. **Feito agora:**
  `mascara` troca a mensagem crua do git ("fetch first"/"rejected") por uma
  orientação ("outro computador já usa este backup; deixe só um PC ligado ou
  restaure aqui"). Desligar o diário no outro PC automaticamente fica para a
  0.12.9. Teste `mascara_esconde_token_e_traduz_push_rejeitado`.
- **[Baixo]** push pendente aparece como "nada mudou" (cosmético) e sobra de
  `backup-tmp-restore` se um arquivo estiver preso — deixados para a 0.12.9.

Testes: `cargo test -p colmeia` 98 (13 de backup).

**A confirmar com o Cristhian antes do commit:** repositório só privado (ele
falou "privado ou publico"). Os dois `.drawio` apagados são pré-existentes e não
entram neste commit.

## Observações

- Público do repositório: só **privado** (a opção pública foi descartada por
  segurança — o conteúdo, mesmo cifrado, é sensível).
- Drive fica para a 0.12.9.
