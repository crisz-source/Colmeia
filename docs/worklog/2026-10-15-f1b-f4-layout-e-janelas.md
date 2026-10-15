# F1b e F4: arrastar/dividir/abas e janelas destacadas

- **Data:** 2026-10-15
- **Status:** concluído
- **Arquivos tocados:** `src/{workspace.ts,pane.ts,popout.ts,app.ts,main.ts,icons.ts,styles.css,dockview-umd.d.ts}`, `index.html`, `vite.config.ts`, `package.json`, `src-tauri/src/lib.rs`, `src-tauri/capabilities/default.json`

## Objetivo
F1b: mover, dividir, redimensionar e empilhar painéis em abas; presets que
organizam em grid igual. F4: destacar um painel numa janela própria (botão
ou arrastando a aba para fora) e devolvê-lo ao grid, sem reiniciar o processo.

## Decisões
| Decisão | Motivo |
|---|---|
| dockview-core **8.3.1** fixado (não 8.5.1) | 8.5.1 tinha 5 dias; 8.3.1 tem 1 mês e todas as APIs usadas. MIT |
| Build UMD do dockview em runtime, tipos do pacote | O ESM não traz CSS; o UMD injeta o próprio (CSP já permite `style-src 'unsafe-inline'`) |
| Abas próprias (badge de status, destacar, fechar) | Status da F2 na aba; botões não iniciam arrasto (`pointerdown` parado) |
| Preset = `fromJSON` com tamanhos explícitos e `reuseExistingPanels` | Dividir painel a painel daria 1/2, 1/4, 1/8…; reaproveitar não mata terminais |
| Painel novo divide o grupo ativo no sentido mais largo | Mantém o arranjo do usuário; preset reorganiza quando ele quiser |
| Janela destacada = `WebviewWindow` própria + `attach` | Independe de `window.open` no WebKitGTK; o PTY fica no Rust e só troca o destino da saída |
| Fechar a janela destacada = devolver ao grid | Fechar não pode matar o trabalho de um agente |
| Fechar a janela principal fecha o app | Evita janelas destacadas órfãs |
| Arrastar aba para fora: `dragend` fora da janela com `dropEffect` none | Melhor esforço; no Wayland as coordenadas podem não vir (botão "destacar" sempre funciona) |

## Problemas encontrados
- **Bundle > 500 kB:** é o próprio dockview (~530 kB minificado, ~120 kB gzip), embutido no binário; limite do aviso ajustado com comentário.
- **Tipo do evento `onDidActivePanelChange`:** recebe `{ panel }`, não o painel; corrigido.

## Testes feitos
| # | O que testa | Como | Resultado |
|---|---|---|---|
| 1 | Preset 2×2 em grid de tamanhos iguais | e2e: geometria dos grupos | ✅ `[[236,0,482,400],[718,0,482,400],[236,400,482,400],[718,400,482,400]]` |
| 2 | Fechar pela aba encerra o processo | e2e | ✅ |
| 3 | Destacar: 2 janelas, sai do grid, histórico na janela nova; "Devolver ao grid": 1 janela, volta com histórico, mesmo processo | e2e (WebDriver com troca de janela) | ✅ |
| 4 | Preset menor nunca fecha painel | e2e | ✅ |
| 5 | `attach` sem perder/repetir bytes (base da F4) | `cargo test -p colmeia-core` (20 mil linhas) | ✅ |

**Não coberto:** arrastar a aba para fora da janela (HTML5 drag-and-drop entre janelas não é simulável no WebDriver); arrastar aba entre grupos e redimensionar divisórias à mão (recursos nativos do dockview, não exercitados no e2e); comportamento no Wayland.
