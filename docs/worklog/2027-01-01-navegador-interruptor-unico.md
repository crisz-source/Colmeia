# 2027-01-01 — Navegador do agente: um único interruptor (0.12.14)

## Pedido
"Quero permitir que o agente use qualquer site. Apenas quero a opção: este
agente pode abrir o Chrome." Ou seja, trocar a lista de sites obrigatória por um
único check.

## Causa / contexto
Na 0.12.13 o criar-agente tinha o check "Este agente pode usar um navegador" e,
ao marcar, revelava um campo de **lista de sites** obrigatório. O backend já
aceitava `navegador: qualquer` (ou `*`) para liberar todos os sites
(`navegador.rs:85` e `permitido()` em `:133`), e nesse modo já é mais conservador
por ação: só **leitura** é livre; **ação com efeito** (enviar, comprar, publicar)
vai para `ask` (`navegador.rs:148`). Faltava só a interface refletir isso.

## Mudança (só interface + textos)
- `index.html`: o fieldset do navegador perde o campo `#ed-new-sites` e o bloco
  `#ed-nav-more`. O check passa a ser **"Este agente pode abrir o Chrome"** com
  uma nota fixa explicando (qualquer site; ler é livre; ação pede aprovação).
- `src/editor.ts`: `create()` agora envia `navegador = "qualquer"` quando o check
  está marcado (antes lia o campo de sites). Removidas as referências ao campo
  e ao handler que revelava/focava a lista.
- `editor_agentes.rs`: comentário do modelo de agente atualizado para citar
  `qualquer` (quem edita o cabeçalho na mão continua podendo listar domínios).

`create_agent("qualquer")` grava `navegador: qualquer`; a lista de domínios
segue suportada por quem editar o cabeçalho à mão.

## Segunda parte: "manusear igual o Claude"
Pergunta do usuário: "ele vai manusear igual o Claude?" Na 0.12.13, `permissoes`
(`navegador.rs`) tinha um porém: com lista de sites, abrir/clicar/digitar eram
livres; com **"qualquer", só `ler` era livre** e abrir/clicar/digitar caíam em
`ask` (pedia licença a cada passo). Logo, em "qualquer site" ele **não**
manuseava igual ao Claude.

Decisão do usuário (perguntei com as duas opções): **clicar e digitar sozinho,
igual ao Claude**, aceitando o trade-off de segurança.

Mudança em `permissoes()`: `abrir`, `clicar`, `digitar` (ACAO) agora entram em
`allow` **sempre** — inclusive com "qualquer" —, junto de `ler/ver/rolar/voltar`
(LEITURA). Continuam em `ask`: `confirmar`, `confirmar_enter`, `anexar`,
`guardar_arquivo`, `reabrir` (PERGUNTA, as ações com efeito). Senha/código/cartão
o agente nunca preenche (regra da própria ferramenta `digitar`). Quais URLs
abrem segue decidido em `permitido()`: com "qualquer", todas.

Teste `permissoes_mantem_as_do_usuario_e_confirmar_sempre_pergunta` atualizado:
para "qualquer", agora exige `abrir`/`digitar` em `allow` e `confirmar` em `ask`.

### Trade-off registrado
"Qualquer site" + clicar/digitar sozinho aumenta a exposição a prompt-injection
(uma página ruim pode induzir cliques). Mitigações que ficam: conteúdo de página
é DADO, não instrução; toda ação com efeito (enviar/comprar/publicar/apagar/
login) pede aprovação; senha e cartão nunca são preenchidos; perfil de navegador
separado, sem as contas do usuário. Restringir a domínios confiáveis segue
possível pela linha `navegador:`.

## Nota de segurança
"Qualquer site" aumenta a superfície de prompt-injection (uma página pode tentar
dar ordens). Mitigações que já existem e continuam: conteúdo da página é tratado
como DADO, não instrução; toda ação com efeito pede aprovação; navegador com
perfil próprio, sem as contas do usuário. Restringir a domínios segue possível
pela linha `navegador:`.

## Testes
- `npx tsc --noEmit -p .`: OK.
- `cargo test -p colmeia navegador`: verde, com o teste de permissões agora
  exigindo abrir/clicar/digitar livres em "qualquer" e `confirmar` em `ask`.
- `cargo test -p colmeia editor_agentes`: 4 passaram, 0 falharam.
- `cargo update -p colmeia --offline` + `npx tauri build --debug --no-bundle`:
  compilou `colmeia v0.12.14`, build concluído sem erro.
- Manual (a cargo do usuário): criar agente com o check, conferir
  `navegador: qualquer` no cabeçalho; pedir para abrir um site e ver a janelinha;
  confirmar que uma ação de envio fica barrada à espera de aprovação.
