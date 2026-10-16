# Documento das regras do Colmeia

- **Data:** 2026-10-16
- **Status:** concluído
- **Arquivos tocados:** `docs/REGRAS.md` (novo), `docs/MANUAL.md` e `README.md` (link), `excalidraw/gerar_11_camadas_de_regras.py`, `excalidraw/11-camadas-de-regras.excalidraw`, `excalidraw/README.md`

## Objetivo
O usuário pediu um documento com todas as regras do Colmeia e onde cada uma
está, dentro de `docs/`.

## Plano executado
1. Levantar as regras no código, não nos documentos: `policy.rs` (inteiro),
   `agents.rs`, `hook_cli.rs`, `playbooks.rs`, `credscan.rs`, `auditlog.rs`,
   `app.rs`, `kube.rs`, `mcp.rs`, `k8s.rs`, `cli.rs`, `report.rs`.
2. Organizar em 9 grupos (ambiente, perfis, comandos, cluster fixo e
   credenciais, agentes, orquestrador, auditoria, registro, pasta de trabalho),
   cada regra com `arquivo:linha` e o nome da função ou constante.
3. Separar o que é **imposto pelo app** do que é **só prompt**.
4. Conferir as referências e as afirmações duvidosas no código.

## Problemas encontrados

### Afirmação errada no rascunho (credenciais em ConfigMap)
- **Sintoma:** o rascunho dizia que a auditoria acha credencial "em variável de ambiente ou ConfigMap".
- **Causa raiz:** escrevi a partir do nome `CREDENTIAL_WORDS`, sem ler quem usa a constante.
- **Como cheguei nela:** `k8s.rs:477-496` (`plaintext_credentials`) só olha `env` com valor literal e `command`/`args` do pod.
- **Solução:** texto corrigido antes de entregar.
- **Prevenção:** toda afirmação do documento conferida no código (abaixo).

## Testes feitos
| # | O que testa | Comando | Resultado |
|---|---|---|---|
| 1 | toda referência `arquivo:linha` existe | script que extrai as 69 referências e confere arquivo e número de linhas | ✅ 69, 0 com problema |
| 2 | a linha citada é a regra citada | leitura de 12 referências por amostra | ✅ 12/12 |
| 3 | afirmações duvidosas | grep de `--strict-mcp-config`, limite de 60 dias, uso de `CREDENTIAL_WORDS` | ✅ após a correção acima |
| 4 | diagrama | `python gerar_11_camadas_de_regras.py` | ✅ validado pelo gerador |

**Não coberto:** os números de linha vão mudar com o tempo. O documento manda
procurar pelo nome da função ou da constante quando isso acontecer.

## Abordagens consideradas
| Abordagem | Decisão | Motivo |
|---|---|---|
| Tabelas regra → onde, por assunto | ✅ | dá para achar a regra e o lugar dela em uma linha |
| Gerar o documento a partir do código (doc comments) | ❌ | as regras estão espalhadas em constantes, funções e prompts; o ganho não paga a ferramenta |
| Citar só arquivo, sem linha | ❌ | o usuário pediu "onde tem"; a linha mais o nome da função resolve |

## Pendências
- Nenhuma.
