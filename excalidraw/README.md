# Diagramas (Excalidraw)

Abra os `.excalidraw` na extensão Excalidraw do VS Code. Para regenerar ou
fazer um novo: edite a seção DIAGRAMA do `gerar_NN_*.py` correspondente e rode
`python gerar_NN_*.py <arquivo.excalidraw>` (valida ids, ligações e tamanho).

| Arquivo | Gerador | Assunto |
|---|---|---|
| `01-devops-tres-travas.excalidraw` | `gerar_01_devops.py` | F9: agente preso a um cluster, as três travas (regras do Claude Code, guarda do Colmeia, usuário só leitura), registro de auditoria e auditoria pronta |
| `02-segurancas-colmeia.excalidraw` | `gerar_02_segurancas.py` | Todas as proteções do Colmeia: canal só do usuário, o que o orquestrador pode, o que o agente pode, o que fica anotado |
