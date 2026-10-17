# 2026-10-17: F14, playbook "Auditar Azure" com agentes de `az` só leitura

Pedido do usuário: colocar o `auditar-azure` nos playbooks. Escolha dele
(entre só o orquestrador, orquestrador + agentes, ou em fases):
**orquestrador + agentes com `az`**.

## Objetivo
Botão **Auditar Azure** em Operação, sem precisar de cluster: um orquestrador
roda `azure_audit` e, havendo P0/P1, abre até 3 agentes que investigam com
`az` **somente leitura**, presos à assinatura auditada. Imposto pelo app, não
pelo prompt.

## O que existia e o que faltava
- A guarda (`policy.rs`) só conhecia `kubectl` e `helm`. Um agente leitura
  que rodasse `az ... show` ficava sem decisão da guarda e o `dontAsk` negava.
- Todo agente de orquestrador tinha de ter `kube_context`.
- `run_playbook` exigia um contexto.
- O orquestrador nem podia chamar `azure_audit`: a ferramenta não estava em
  `ORCHESTRATOR_TOOLS`.

## Plano executado
1. **`policy.rs`**:
   - `AzureBinding`.
   - `Guard` com `context: Option` e `subscription: Option`.
   - `Tool::Az` e `parse_az`, mais as listas `AZ_READ_VERBS`, `AZ_SECRET_*`, `AZ_FORBIDDEN_FLAGS` e `AZ_WRITE`.
   - `Guard::az_violation` (assinatura fixa, `rest` dentro dela) e `arm_url_in`.
   - `only_reads` virou método.
   - `azure_system_prompt`; reforço `deny` do `az` nas regras do perfil leitura.
2. **`app.rs`**:
   - `SpawnRequest.azure` e `PaneMeta.azure`; o painel é sempre leitura (`dontAsk`).
   - Prompt de sistema do Azure; env `COLMEIA_AZ_SUBSCRIPTION`, `COLMEIA_PROFILE=leitura`, `COLMEIA_ENV=AZURE`.
   - KUBECONFIG vazio (`kube::empty_kubeconfig`).
   - Cluster **e** assinatura no mesmo painel são recusados.
   - `POLICY_VARS` inclui a variável nova.
3. **`agents.rs`**:
   - `azure_subscription` no agente e no topo; conferida com `azure::subscription`.
   - Só perfil leitura.
   - O orquestrador aceita contexto **ou** assinatura.
4. **`mcp.rs`**: `azure_subscription` no esquema do `spawn_agents` e nas instruções.
5. **`playbooks.rs`**: `Playbook::Azure`, teto 3, prompt e `AZURE_RULES` (parar se `azure_audit` vier com erros; IaC → recomendar no código).
6. **`lib.rs`**:
   - `run_playbook` resolve a assinatura padrão do `az` (login vencido aparece no clique) e não pede contexto;
   - a restauração de sessão leva `azure`.
7. **`hook_cli.rs`**: `azure_audit` em `ORCHESTRATOR_TOOLS`; registro de auditoria com `assinatura`.
8. **`session.rs`**: `SavedPane.azure` (`serde(default)`: sessões antigas continuam abrindo).
9. **Interface**:
   - botão "Auditar Azure" (`data-sem-cluster`, habilitado sem cluster) e ícone `cloud`;
   - `runPlaybook` sem cluster para o Azure;
   - etiqueta **AZURE** na aba (`status.ts`).
10. **Docs**:
    - `REGRAS.md`: seção 3b nova, seção 6 com o playbook, e números de linha refeitos;
    - `MANUAL.md` (3.2, 4, 6, 14) e `MANUAL.pdf`;
    - `README.md`;
    - roteiro de teste, bloco 8.

## Decisões
- **Só `list` e `show`, verbo inteiro.** Prefixos como `list-*`/`show-*`/`get-*` trariam `list-keys`, `show-connection-string`, `get-access-token`.
- **Segredo pelo nome do comando**, não pela saída: `keys`, `key`, `secret`, `appsettings`, `sas`, `token` como palavra; `credential`, `password`, `connection-string`, `-key` como parte.
- **`storage` só `storage account ...`.** Os comandos de dados (blob, fila, tabela) buscam a chave da conta sozinhos, sem a palavra "keys" no comando.
- **`keyvault` só `list`/`show` do cofre.**
- **`--subscription` obrigatório**, igual ao do painel. Sem ele, o `az` usa a assinatura padrão do usuário, que pode mudar no meio do trabalho. A cobrança só vale para comando que seria aprovado: escrita e segredo recebem a mensagem própria (ver problema 2).
- **Painel de cluster não muda.** Nele o `az` continua sem opinião da guarda (`Guard::program`), como antes, e um teste prende isso. O painel do Azure nega `kubectl`/`helm` e tem KUBECONFIG vazio.
- **Painel do Azure é sempre leitura**, em qualquer chamador (MCP direto ou orquestrador).

### Descartadas
- **Liberar `az` por regras `allow` do Claude Code** (`Bash(az * list *)`): não conferem a assinatura nem pegam `sh -c`. Quem aprova é a guarda, e as regras ficam só como reforço `deny`.
- **Isolar o login do `az` por painel** (`AZURE_CONFIG_DIR` com cópia do cache de token): copiaria tokens para outra pasta, e não reduz o poder da conta.
- **Liberar `az graph query`**: sem `--subscriptions` ele consulta todas as assinaturas visíveis. Fica fora até haver necessidade.

## Problemas encontrados

### 1. Heredoc do Bash trocou `\\n` por quebra de linha real
- **Sintoma:** a edição do `playbooks.rs` por script Python em heredoc falhou: o texto a substituir não foi achado.
- **Causa raiz:** o Bash desta ferramenta converte `\\` antes de entregar o heredoc. Os `\n` literais do código viraram quebras de linha reais. É a mesma armadilha já registrada antes.
- **Evidência:** o `repr` do texto procurado mostrava `\n` (quebra), e o arquivo tem `\n` literal. Nada foi gravado, porque o script para no primeiro erro. Os arquivos editados antes do mesmo jeito foram conferidos: UTF-8 válido, sem `Ã`.
- **Solução:** edição com a ferramenta Edit; o roteiro de teste da guarda foi escrito em arquivo.
- **Prevenção:** já registrada. Texto com barra invertida nunca vai por heredoc.

### 2. Mensagens da guarda (achado no teste real)
- **Sintomas:**
  - "perfil leitura **no assinatura**";
  - `az account get-access-token` negado com "inclua --subscription", que levaria o agente a tentar de novo com a opção.
- **Causa raiz:** `target()` sem a preposição certa, e a cobrança de `--subscription` vinha antes de saber se o comando era leitura.
- **Solução:** `target()` devolve "no contexto"/"na assinatura"; a cobrança só vale para comando de leitura sem segredo. Depois disso, `get-access-token` diz "não é um comando de leitura".

### 3. `scripts/manual-pdf.py` dizia "ok" sem gravar o PDF
- **Sintoma:** o `MANUAL.pdf` continuou com o conteúdo das 00:37, e o script imprimiu `ok ... 264099` (o tamanho do arquivo velho).
- **Causa raiz:** no Windows, o `msedge.exe` sai com código 0 **antes** de o processo headless gravar o PDF. O script lia o tamanho logo depois, achava o arquivo antigo e dizia "ok".
- **Evidência:** com caminho absoluto, o script corrigido para apagar o antigo e conferir acusou "o Edge não gravou". Um `msedge --print-to-pdf` direto saiu 0 sem arquivo, e o `teste.pdf` apareceu segundos depois.
- **Solução:**
  - caminhos absolutos;
  - apagar o PDF antigo antes;
  - esperar o arquivo existir e o tamanho estabilizar (até 60 s), senão sair com erro.
- **Prevenção:** o script não confia mais no retorno do Edge; confere o arquivo novo.
- **Hipótese descartada:** o caminho relativo sozinho. Ele foi corrigido também, mas não bastou.

## Testes feitos

| # | O que testa | Resultado |
|---|---|---|
| 1 | Unitários da guarda do Azure | ✅ 5 testes novos em `policy.rs`: 14 comandos aprovados, 22 negados (escrita, `invoke`, `get-credentials`, `rest` POST/DELETE/`--body`, outra assinatura, sem `--subscription`, `--debug`, `--output-file`, `account set`, `get-access-token`, `login`, `sh -c`, `xargs`, `kubectl` junto), 16 de segredo/dados negados, ajuda permitida, painel de cluster ignorando o `az` nos 3 perfis, reforço `deny` e prompt |
| 2 | Playbook | ✅ `azure_audita_a_assinatura_e_so_abre_agentes_de_leitura_dela`; teto 3 no teste do teto |
| 3 | Orquestrador | ✅ `orchestrator_profile` exige contexto **ou** assinatura |
| 4 | Suíte inteira | ✅ `cargo test --workspace`: 127 passaram, 0 falharam (eram 121) |
| 5 | Interface | ✅ `npx tsc --noEmit`: 0 erros |
| 6 | Clippy | ✅ nenhum aviso nos arquivos alterados (os 2 de `k8s.rs` já existiam) |
| 7 | `colmeia hook` real (PreToolUse) com 16 comandos, nomes reais de RG/NSG/Postgres e a assinatura real, ambiente isolado (`COLMEIA_DATA_DIR` temporário, sem `COLMEIA_SOCKET`) | ✅ 16/16: 6 `allow`, 10 `deny` com o motivo certo; 16 linhas no registro com `assinatura` |
| 8 | Os comandos aprovados rodam no Azure real | ✅ `nsg rule list` (24 linhas), `nsg show` com NICs/sub-redes, `az rest` GET de grupos, `activity-log list`. `firewall-rule list --name` saiu 2 por erro **meu** no caso de teste (o `az` pede `--server-name`); a guarda não confere sintaxe |
| 9 | `MANUAL.pdf` | ✅ 8 páginas; páginas 3 e 4 conferidas visualmente (Operação, linha Auditar Azure, parágrafo dos agentes) |

**Não coberto (declarado):**
- **Ponta a ponta no app**: clicar no botão, o Claude real abrir agentes, o `dontAsk` + aprovação da guarda no Claude Code real. Precisa instalar o build novo, o que fecha esta sessão (ela roda dentro do Colmeia), e não dá para abrir um segundo Colmeia ao lado. Está no roteiro: `docs/testar_oque_foi_feito_em_17-10-2026.md`, bloco 8. A aprovação pela guarda no `dontAsk` é o mesmo caminho já validado com `kubectl` no HML (F10/F11).
- Restaurar sessão com painel do Azure aberto: coberto só pela compilação e pelo `serde(default)`.
- Linux.

## Limite de segurança (em voz alta)
O agente usa o `az login` **do usuário**. No cluster há uma terceira trava
fora do Colmeia (a ServiceAccount de leitura); no Azure não. Se a conta pode
escrever, sobram a guarda e as regras do Claude Code. Pendência: um login só
com **Reader** para os agentes.

## Pendências
- [ ] Teste ponta a ponta no app (roteiro, bloco 8).
- [ ] Login Reader dedicado para os agentes do Azure.
- [ ] Novo build/release com o botão (o 0.2.1 publicado não tem).

## Diagrama
`excalidraw/16-playbook-azure.excalidraw` (gerador `gerar_16_playbook_azure.py`).
O `15-auditar-azure` da mesma pasta não é desta sessão; ficou fora do commit.

---

## Parte 2 (mesmo dia): relatório completo em vez de resumo

Pedido do usuário: "no auditar azure, não quero um resumo, quero algo completo e que tenha o relatório do que foi encontrado".

### Problema
O orquestrador não grava arquivos (de propósito: sem Edit/Write/Bash). O resultado era só a resposta final dele, e o prompt pedia "resumo priorizado".

### Solução
- **Ferramenta MCP `save_investigation`**, liberada ao orquestrador. Ele manda dados estruturados: visão geral; por problema, severidade, título, recurso, status (confirmada/hipótese/descartada), causa, evidências (comando + saída), o que usa o recurso, quem mudou e quando, o risco da correção, a correção e o agente; e os limites.
- **O Colmeia monta o relatório** (`report::save_investigation`): `colmeia-relatorios/investigacao-<alvo>-<contexto>.md` e `.pdf`, mais uma cópia datada do `.md` em `historico/`. Ele **anexa a auditoria inteira** (todos os P0/P1/P2, a comparação e os limites), lida do histórico que ele mesmo salvou: nada depende de o modelo copiar a tabela.
- **Segurança:**
  - nome pelo `slug` do alvo e do contexto, nunca um caminho do modelo, e sem opção `dir` (teste com `../../etc`);
  - severidade, status e alvo conferidos;
  - limites de 60 problemas, 40 evidências e 20 000 caracteres por texto, com recusa explícita em vez de corte silencioso;
  - HTML escapado (teste com `<script>`);
  - crase tripla no texto não fecha o bloco de código.
- **Prompt do playbook Azure:**
  - passos 4 e 5: "o usuário quer o relatório COMPLETO, não um resumo";
  - `save_investigation` com tudo o que os agentes trouxeram, evidências copiadas sem resumir;
  - a resposta repete o conteúdo completo com os caminhos.
- **Refatoração:** `report::html` separado em `audit_body` + página, para o anexo reaproveitar o corpo.

### Descartada
Deixar o orquestrador gravar arquivo (Write numa pasta). Abriria escrita em disco a um modelo; a ferramenta grava só um nome fixo, numa pasta fixa.

### Testes

| # | O que testa | Resultado |
|---|---|---|
| 1 | `investigacao_completa_anexa_a_auditoria_inteira_do_historico` | ✅ seções, anexo com P1 e P2 da auditoria salva, cópia datada, HTML escapado, PDF `%PDF` |
| 2 | `investigacao_sem_auditoria_salva_avisa_e_campos_invalidos_sao_recusados` | ✅ sem auditoria avisa; P9, status inválido, alvo `gcp`, contexto vazio, texto gigante recusados; `../../etc` fica dentro de `colmeia-relatorios` |
| 3 | `colmeia mcp` real (stdio JSON-RPC, como o orquestrador), sobre uma **cópia** da pasta de relatórios com a auditoria Azure real de hoje | ✅ `tools/list` com `save_investigation`; gravou `investigacao-azure-cliente.md`/`.pdf`; alvo `gcp` → erro |
| 4 | PDF gerado (4 páginas) conferido visualmente | ✅ visão geral, 2 P1 com evidências e correção, anexo com os 6 achados, a comparação e os limites |
| 5 | Suíte | ✅ 129 passaram, 0 falharam; clippy sem aviso novo |

**Não coberto:** o Claude real preenchendo o relatório com o que os agentes acharam (roteiro, bloco 8; precisa instalar a 0.3.1).
