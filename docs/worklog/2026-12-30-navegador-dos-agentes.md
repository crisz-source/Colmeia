# 2026-12-30 — Navegador próprio dos agentes (0.12.13)

## Pedido
Ao criar um agente, poder dar a ele acesso ao Chrome, com uma janelinha ao lado
(ideia de um usuário: "um cowork no Colmeia").

## Decisões
| Opção | Escolha | Motivo |
|---|---|---|
| Chrome do usuário (extensão Claude in Chrome) | ❌ | exporia todas as contas; painel não caberia no app; não documentado no modo `-p` do chat e das rotinas |
| Playwright MCP | ❌ | exige Node, que o "Instalar tudo" não instala; sem lista de sites, aprovação e Parar do nosso jeito |
| `colmeia navegador`: MCP próprio + CDP | ✅ | nada a instalar além do Chrome/Edge; regras e janelinha no mesmo lugar |
| Sem janela (headless) | ❌ | a OLX respondeu 403 (Cloudflare); com janela, 200. Não disfarçamos a automação |

Fluxo: `navegador: olx.com.br` no cabeçalho → `--mcp-config` → `colmeia.exe
navegador <agente> <sites>` → Chrome com perfil próprio. A tela vai ao app pelo
canal (`op: navegador`) e a resposta traz os cliques da janelinha.

## Problemas e causa raiz
1. **Janelinha congelava depois de "Devolver ao agente".** Causa: minimizado, o
   Chrome às vezes não desenha e `Page.captureScreenshot` não responde
   (reproduzido isolado). Solução: a janela fica fora da área visível, não
   minimizada (36 capturas, nenhuma travada). A captura tem limite de 2 s para
   os botões responderem se o usuário minimizar à mão.
2. **Anúncio da OLX em branco.** Causa: `window.open` cria a janela no mesmo
   processo da página; ela nascia parada (para passar pela lista de sites) e
   fechá-la parada congelava as duas. Reproduzido no teste antes de corrigir.
   Solução: bloquear a rede dela, soltar e só então fechar.

## Testes
- `cargo test --workspace`: 131 passaram.
- `tests/e2e/navegador.mjs` (Chrome real, páginas locais): 19 de 19. Entrou na CI
  do Windows.
- `tests/e2e/ui-windows.mjs`: 78 de 78. Com outros testes ao mesmo tempo, "modo
  de janela" falhou uma vez (1041/1080); sozinho, passou.
- App real + navegador real: tela na janelinha, assumir, devolver e parar.
- Claude real na OLX: buscou, abriu um anúncio e leu; `confirmar` no "Chat" foi
  barrado à espera de aprovação.

## Limites conhecidos
- A detecção de "ação com efeito" é por tipo e texto do botão; pode errar.
- Uma página pode tentar dar ordens ao agente: a lista de sites e as aprovações
  reduzem o risco, não o eliminam.
- **Linux não testado** (o código compila por `cfg`, mas só o CI vai dizer).
- Iframe de site fora da lista não é lido.
- Em telas desenhadas, um botão não é reconhecido como "ação com efeito".
- Login real (Google, Microsoft, sistema de empresa) não testado.

## Segunda parte: uso no trabalho
Pedido: "igual ao Cowork". Entraram iframes, download e anexo com aprovação,
clique por posição, teclado e uso da página dentro da janelinha. Fora do escopo:
máquina isolada e controle de outros programas do computador.

Não feito: o fluxo inteiro no app com o Claude real e os cartões aprovados. O
roteiro clicaria em "Permitir" no lugar do usuário e foi barrado pelo modo
automático, com razão: essa parte é para o usuário testar.
