# Projeto sai do OneDrive para C:\Colmeia + instalador novo

- **Data:** 2026-10-16
- **Status:** concluído nesta sessão até o build; o passo final (fechar o Colmeia e apagar a pasta do OneDrive) roda num script destacado, com log próprio
- **Arquivos tocados:** cópia inteira do repositório para `C:\Colmeia`; `excalidraw/gerar_09_mudanca_para_c.py`, `excalidraw/09-mudanca-para-c.excalidraw`, `excalidraw/README.md`; este worklog

## Objetivo
O usuário não achava a seção **Operação** (playbooks) e pediu: tirar o projeto do
OneDrive, deixá-lo em `C:\Colmeia`, gerar o instalador (passo 1) e fechar o
Colmeia (passo 2) para ele instalar a versão nova.

## Plano executado
1. Levantamento: pasta pai `OneDrive\Documentos\colmeia` só contém `Colmeia`;
   9,7 GB, dos quais 9,6 GB são `target\`; nenhum arquivo só-na-nuvem; nenhum
   caminho do OneDrive gravado no código (só duas menções em worklogs).
2. `robocopy` para `C:\Colmeia` sem `target\` (o cargo recompila tudo quando o
   caminho muda, então copiar o build não economizaria nada).
3. Conferência por SHA-256 de cada arquivo, `git status` e `git fsck`.
4. `npm run tauri build` em `C:\Colmeia`.
5. Memória do Claude copiada para a chave do caminho novo
   (`~/.claude/projects/C--Colmeia/memory`).
6. Script `finalizar-mudanca.ps1` (scratchpad da sessão), disparado destacado no fim.

**Desvio:** esta sessão do Claude roda **dentro** do Colmeia
(`colmeia.exe 31644 → claude.exe → cmd → powershell`). Fechar o Colmeia
encerra a sessão, e o Windows não apaga uma pasta que é diretório de trabalho
de um processo vivo. Por isso fechar e apagar ficou num script separado que
roda depois que a sessão termina, grava log em `C:\Users\usuario\colmeia-mudanca.log`
e só apaga se `C:\Colmeia\.git` e `src-tauri\src\playbooks.rs` existirem.

## Problemas encontrados

### Seção "Operação" não aparece no Colmeia
- **Sintoma:** o usuário não encontrava a seção Operação na barra lateral.
- **Causa raiz:** o app instalado (`%LOCALAPPDATA%\Colmeia\colmeia.exe`, 10:14)
  é anterior aos playbooks (código de 14:24–14:27). O instalador das 17:08
  já tinha sido gerado com o código atual, mas nunca foi instalado: isso estava
  como pendência em `2026-10-16-colmeia-cli-instalador-e-help.md`.
- **Como cheguei nela:** procurei o texto do prompt do playbook
  (`orquestrador de uma auditoria`) dentro dos executáveis: `False` no instalado
  e no `target\release\colmeia.exe` velho (10:22); `colmeia-cli.exe` ausente da
  pasta instalada; `git show HEAD:index.html` tem `kube-group` mas não `ops-group`.
- **Correção de um erro meu no meio do caminho:** eu disse ao usuário que o
  instalador das 17:08 "provavelmente" não tinha os playbooks, por causa da data
  do `target\release\colmeia.exe`. O worklog anterior mostra que aquele build
  usou um `CARGO_TARGET_DIR` temporário, então a data do arquivo em `target\`
  não dizia nada sobre o instalador.
- **Solução:** instalador novo gerado e conferido (abaixo); falta o usuário instalar.
- **Prevenção:** nenhuma automática. Depois de gerar um instalador, instalar e
  conferir na hora, ou deixar a pendência explícita no resumo.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | cópia completa | `robocopy ... /E /XD target src-tauri\target` | ✅ 1532 arquivos, 0 falhas (código 1 = copiou) |
| 2 | conteúdo idêntico | SHA-256 de cada arquivo, origem × destino | ✅ 1532 × 1532, 0 diferenças |
| 3 | repositório íntegro | `git status --porcelain` (comparado) e `git fsck` | ✅ iguais (50 linhas); fsck 0 (só um commit solto que já existia) |
| 4 | build de release | `npm run tauri build` em `C:\Colmeia` | ✅ exit 0; `.msi` 3,20 MiB e `-setup.exe` 1,87 MiB |
| 5 | app novo tem playbooks | busca do texto do prompt no `colmeia.exe` | ✅ True |
| 6 | instalador empacota o app novo | `msiexec /a` do `.msi` + busca no `colmeia.exe` extraído | ✅ True |
| 7 | CLI | `colmeia-cli.exe --help` | ✅ ajuda, código 0 |
| 8 | script final sem erro de sintaxe | `Parser::ParseFile` | ✅ 0 erros |
| 9 | diagrama | `python gerar_09_mudanca_para_c.py` | ✅ 39 elementos, 1470×842 |

**Saída relevante:**
```
origem: 1532  destino: 1532
diferenças: 0
    Finished 2 bundles at:
        C:\Colmeia\target\release\bundle\nsis\Colmeia_0.1.0_x64-setup.exe (1.87 MiB)
        C:\Colmeia\target\release\bundle\msi\Colmeia_0.1.0_x64_en-US.msi (3.20 MiB)
colmeia.exe novo tem playbooks: True
```

**Não coberto:** a execução do script final (não dá para rodá-lo de dentro do
Colmeia e continuar a sessão). O resultado fica em `C:\Users\usuario\colmeia-mudanca.log`;
a última linha antes de `fim` deve ser `existe no OneDrive: False`. A instalação
do `-setup.exe` também fica com o usuário.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Copiar, conferir por hash e só depois apagar | ✅ adotada | se algo falhar no meio, a origem ainda existe |
| `Move-Item` direto | ❌ descartada | entre volumes (OneDrive → C:) é copiar+apagar sem conferência; e a pasta está em uso por esta sessão |
| Copiar `target\` (9,6 GB) | ❌ descartada | o cargo recompila tudo com caminho novo; seria cópia inútil |
| Fechar o Colmeia de dentro desta sessão | ❌ descartada | mata a sessão antes do relatório |
| Script destacado com trava e log | ✅ adotada | roda depois da sessão, não apaga se a cópia não estiver lá, e deixa evidência |

## Estado final
- Projeto em `C:\Colmeia` (git íntegro, mesmas mudanças não commitadas).
- Instaladores: `C:\Colmeia\target\release\bundle\nsis\Colmeia_0.1.0_x64-setup.exe`
  e `...\msi\Colmeia_0.1.0_x64_en-US.msi`.
- A pasta `OneDrive\Documentos\colmeia` é apagada pelo script final. O OneDrive
  guarda o que foi apagado na lixeira dele por 30 dias.

## Pendências
- [ ] Usuário: rodar `Colmeia_0.1.0_x64-setup.exe`, abrir o Colmeia, escolher o cluster e conferir a seção Operação.
- [ ] Usuário: conferir `C:\Users\usuario\colmeia-mudanca.log` (`existe no OneDrive: False`).
- [ ] No Colmeia, **Projetos** e a **Sessão anterior** ainda apontam para a pasta antiga: usar "Começar do zero" e adicionar `C:\Colmeia` em Projetos → +.
- [ ] Abrir o Claude Code em `C:\Colmeia` daqui para frente (a memória já foi copiada para lá).
