# F7: abrir projeto com árvore de arquivos

- **Data:** 2026-10-15
- **Status:** concluído
- **Arquivos tocados:** `src-tauri/src/{explorer.rs,lib.rs}`, `src/{explorer.ts,app.ts,icons.ts,styles.css}`, `index.html`, `tests/e2e/colmeia.mjs`, `scripts/e2e-webdriver.sh`

## Objetivo
Pedido do usuário: "abrir o projeto e ter todos os arquivos, igual ao VS
Code". Decisão dele: clicar num arquivo **abre no editor externo** (não há
editor nem visualizador dentro do Colmeia).

## Feito
- **Abrir projeto** (o "+" de Projetos, ou o botão quando a lista está vazia): a pasta vira o projeto ativo; os terminais novos abrem nela; a árvore aparece embaixo.
- **Árvore:** pastas primeiro, ordem alfabética sem diferenciar maiúsculas; `.git`, `.svn`, `.hg`, `CVS`, `.DS_Store` escondidos (padrão do VS Code); cada pasta só é lida ao expandir; até 2000 itens por pasta com aviso "… mais N itens"; botão atualizar; botão abrir o projeto inteiro no editor.
- **Editor:** `COLMEIA_EDITOR` se definido; senão `code` (VS Code), `/snap/bin/code`, `codium`; senão `xdg-open`. Aberto sem esperar (processo solto, sem stdio).
- **Segurança:** o backend resolve raiz + caminho com `canonicalize` e recusa qualquer coisa fora da raiz (`..`, link simbólico para fora). Link para dentro do projeto é aceito.

## Problemas encontrados

### 1. Árvore vazando por cima do rodapé
- **Sintoma:** com a barra lateral cheia, o "README.md" da árvore aparecia sob o rodapé ("Claude não conectado").
- **Causa raiz:** a seção de projetos tinha altura mínima menor que o conteúdo e `overflow` visível: podia encolher, mas o conteúdo transbordava.
- **Solução:** a seção ocupa o espaço que sobra (`flex: 1 0 260px`) e corta o excesso; a árvore rola dentro dela; se nem o mínimo couber, a barra lateral inteira rola. Regra `.group-grow` duplicada removida.

## Testes feitos
| # | O que testa | Como | Resultado |
|---|---|---|---|
| 1 | Ordenação (pastas primeiro, alfabética), `.git` escondido, caminhos relativos certos | `cargo test -p colmeia` | ✅ |
| 2 | `../`, `src/../../`, link para `/etc` recusados (listar e abrir) | idem | ✅ |
| 3 | Link para dentro do projeto aceito | idem | ✅ |
| 4 | Pasta com 2005 itens: 2000 + "faltam 5" | idem | ✅ |
| 5 | e2e: projeto ativo → árvore `docs, src, README.md` (sem `.git`); expandir `src`; clicar `main.go` chama o editor com o caminho absoluto certo; recolher | `scripts/e2e-webdriver.sh` (editor falso via `COLMEIA_EDITOR`) | ✅ |
| 6 | Suíte e2e completa | idem | ✅ 27/27 |

**Não coberto:** o seletor nativo de pasta (o e2e injeta o projeto pelo mesmo armazenamento que o seletor usa); abrir de verdade no VS Code (o VS Code não está nesta VM; o caminho do `code` é o mesmo do editor falso); atualização automática da árvore quando arquivos mudam (é manual, pelo botão).

## Pendências
- [ ] Atualizar a árvore sozinha quando arquivos mudam (watcher).
- [ ] Barra lateral apertada em telas baixas: seções recolhíveis ou abas (Painéis | Arquivos).
