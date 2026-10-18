# Monitor de uso do Colmeia no Windows

- **Data:** 2026-10-18
- **Status:** concluído
- **Arquivos tocados:** `scripts/monitor-uso.ps1` (novo), `excalidraw/gerar_18_monitor_uso.py`, `excalidraw/18-monitor-uso.excalidraw`, `excalidraw/README.md`

## Objetivo
Saber quanto o Colmeia consome no Windows (memória e CPU), separado por parte: janela, interface (WebView2) e cada agente `claude` com o que ele abriu.

## Plano executado
1. Listar processos com `colmeia` no nome/linha de comando para achar a raiz.
2. Raiz = `C:\Users\usuario\AppData\Local\Colmeia\colmeia.exe` sem argumento `mcp` (os `colmeia.exe mcp` são servidores MCP filhos de cada agente).
3. Script percorre a árvore pai→filho a partir da raiz e agrupa: `msedgewebview2.exe` → "WebView2", `claude.exe` → "Agente claude PID n", o resto herda o grupo do ancestral.
4. CPU por diferença de `TotalProcessorTime` em intervalos de 1 s, normalizada pelo número de núcleos (% da máquina inteira); RAM = working set; "Privada" = commit privado.

## Problemas encontrados

### Acentos quebrados na saída (`nÃºcleos`)
- **Sintoma:** `12 nÃºcleos`, `CPU mÃ©dia` na primeira execução.
- **Causa raiz:** o Windows PowerShell 5.1 lê `.ps1` sem BOM como ANSI (cp1252); o arquivo foi gravado em UTF-8 sem BOM.
- **Como cheguei nela:** só as strings literais do script saíram erradas; as vindas do sistema (mensagem de erro em português) saíram certas.
- **Solução:** regravar o script em UTF-8 **com** BOM.
- **Prevenção:** `.ps1` com texto acentuado neste repositório deve ser salvo com BOM.

### Cuidado de design: PID pai reaproveitado
O Windows reaproveita PIDs; um processo antigo pode apontar como pai um PID que hoje é de outro processo. O script ignora "filhos" criados antes do pai.

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | Caminho feliz, 30 s | `powershell -File scripts\monitor-uso.ps1 -Segundos 30` | ✅ exit 0, 29 processos, 5 grupos |
| 2 | Acentos após BOM | `... -Segundos 5` | ✅ `núcleos`, `média` corretos |
| 3 | Argumento inválido | `... -Segundos abc` | ✅ erro de conversão, exit 1 |

**Saída relevante (teste 1):**
```
Grupo                   Processos CPU med % CPU pico % RAM MB Privada MB Handles Threads
Agente claude PID 24368         6       1,7        4,1    505        676    1748      69
Agente claude PID 20396        11       0,8        3,1    413        677     749      42
WebView2 (interface)            6       2,1        3,8    407        242    3092     123
Agente claude PID 27096         2       0,1        0,4    344        563     399      33
Janela (colmeia.exe)            4       0,2        0,7     60         16     700      40

TOTAL  RAM 1729 MB (5,3% de 32497 MB)   Privada 2174 MB   CPU média 4,9%
```

**Não coberto:** caminho "Colmeia fechado" (mensagem `colmeia.exe não está rodando`) — não testado porque fechar o Colmeia mata a sessão que roda nele. Para testar: fechar o Colmeia e rodar o script num PowerShell à parte.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Árvore de processos a partir da janela | ✅ adotada | pega exatamente o que o Colmeia abriu, inclusive shells e MCP |
| Filtrar por nome (`claude.exe`, `msedgewebview2.exe`) | ❌ descartada | pegaria Claude de fora do Colmeia e WebView2 de outros apps (Teams, Outlook) |
| `Get-Counter '\Process(*)\% Processor Time'` | ❌ descartada | nomes de instância localizados no Windows em português e ambíguos (`claude#1`) |
| Somar a linha `node.exe` do Vite (porta 1420) | ❌ fora | é o servidor de desenvolvimento, não o Colmeia instalado |

## Estado final
```
.\scripts\monitor-uso.ps1                 # 5 s
.\scripts\monitor-uso.ps1 -Segundos 30    # média e pico em 30 s
.\scripts\monitor-uso.ps1 -Continuo       # repete até Ctrl+C
```
Diagrama: `excalidraw/18-monitor-uso.excalidraw`.

## Pendências
- [ ] Testar a mensagem com o Colmeia fechado.
- [ ] (opcional) Mostrar esse consumo dentro da própria interface do Colmeia.
