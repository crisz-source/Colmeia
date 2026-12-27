<div align="center">

# ⬢ Colmeia

### A sua equipe de agentes do Claude Code, numa janela só.

Converse, delegue e acompanhe cada agente trabalhando ao vivo,
sem perder nenhum de vista.

![Tela inicial do Colmeia](docs/img/inicio.png)

**Windows 10/11** · gratuito e de código aberto (MIT) · tudo roda na sua máquina, com a sua conta do Claude

</div>

---

## Por que o Colmeia existe

O Claude Code é poderoso, mas vive no terminal. Quando você passa a ter
**vários agentes** (um que pesquisa, um que revisa, um que organiza a sua
semana), começam os problemas: janelas soltas, nenhuma ideia de qual
terminou, qual travou e qual está parada esperando a sua resposta.

O Colmeia junta tudo isso numa mesa de trabalho:

| Sem o Colmeia | Com o Colmeia |
|---|---|
| Um terminal por agente, espalhados | Um chat por agente, e um grid de até 16 terminais quando precisar |
| Descobrir no olho quem terminou | Status ao vivo: *trabalhando*, *pronto*, *precisa de você* |
| Pedido de permissão perdido numa janela de fundo | Notificação do Windows que leva direto ao agente que espera você |
| Agentes escondidos dentro de outra conversa | Cada agente aparece no mapa da colmeia, com as delegações em tempo real |
| Não saber quanto gastou | Painel de custos por dia, por agente e por modelo |

---

## O que dá para fazer

### 💬 Conversar como num chat de verdade

Respostas em markdown ao vivo, código com cores e botão de copiar, diffs
coloridos, ferramentas em linhas que abrem, pedidos de permissão acima da
caixa. Escolha a pasta, o modelo (Opus, Sonnet, Haiku) e o modo de permissão
na própria caixa de mensagem.

![Conversa com um agente](docs/img/conversa.png)

### ⬢ Ver a colmeia trabalhando

Cada agente é um favo que acende enquanto trabalha e fica âmbar quando
precisa de você. Quando um Claude delega tarefas para os seus agentes, as
linhas aparecem ao vivo no mapa.

![Mapa da colmeia ao vivo](docs/img/colmeia-ao-vivo.png)

### ✍️ Criar e ensinar os seus agentes

Os agentes são **seus**: ficam numa pasta sua, cada um com o próprio roteiro
e as próprias regras. Crie e edite pelo app, com backup automático. Depois de
uma conversa, **Ensinar** transforma a sua correção numa regra nova do agente,
e **Lembrar** guarda o que ele aprendeu sobre você. Você aprova cada mudança
vendo o diff.

![Editor de agentes](docs/img/editor.png)

### ⏰ Rotinas: agentes que trabalham sozinhos

Escolha um agente, o pedido e os horários (ex.: "vagas novas de DevOps", toda
manhã às 8h). O Colmeia agenda no **Agendador do Windows**, então a rotina
roda **mesmo com o app fechado**. Cada rodada aparece num painel: quando
rodou, quanto tempo levou, quanto custou e o que trouxe, com a conversa
completa a um clique.

- **Não repete trabalho:** no fim de cada rodada o agente devolve um registro
  do que já fez, e a próxima começa por ele.
- **Confere antes de refazer:** se uma rodada cair no meio, a seguinte checa
  no destino se o item já saiu antes de fazer de novo.
- **Sem surpresa:** sem ninguém olhando, a rotina só usa o que as permissões
  do agente liberam. O que precisar de mais fica marcado para você ver.
- **Uma por vez:** se o horário chegar com a rodada anterior ainda rodando, a
  nova é pulada e registrada.

### 💰 Saber quanto custou

Custo, tokens e tempo de cada resposta, e um painel com o gasto por dia, por
agente e por modelo.

![Painel de custos](docs/img/custos.png)

### 🐝 Começar sem manual

Na primeira vez, as boas-vindas conferem tudo em três passos (Claude Code
instalado, conectado e com uma pasta de agentes) e resolvem o que faltar com
um clique. Depois, um tour de um minuto com uma abelha mostra cada parte
**funcionando**. Ainda não tem agentes? O tour mostra agentes de exemplo e,
no fim, ajuda a criar o seu.

![Tour guiado](docs/img/tour.png)

### 🍯 E mais

- **Histórico** como no Claude Code: favoritas no topo e uma lista Recentes, com busca e renomear
- **Conversa privada**, que não fica no Histórico nem nos custos
- **Aviso de dados sensíveis** (CPF, senhas, chaves de API) antes de enviar
- **Ditado por voz**, com a digitação por voz do Windows
- **Temas** claro, escuro, *mel* e *noite na colmeia*
- **Terminais reais** (Claude Code, PowerShell, cmd, Git Bash) em abas e divisões
- **Sessão salva:** ao reabrir, os painéis voltam e o Claude retoma a conversa
- **Exportar** a conversa em Markdown, ou continuar no terminal
- **Lembrete de pausa** depois de muito tempo seguido
- **Aviso de versão nova** na barra; você escolhe quando atualizar, com instalador assinado
- **Backup cifrado no GitHub:** um repositório privado seu guarda tudo (agentes, rotinas, custos e as conversas), cifrado com a sua senha; roda sozinho às 23h59 e volta inteiro em outro PC

![Tema mel](docs/img/tema-mel.png)

---

## Como funciona

O Colmeia **não é um modelo de IA** e não substitui o Claude Code. Ele abre e
acompanha o Claude Code que já está instalado no seu computador, com a sua
conta. Nada passa por servidores do Colmeia.

```
Você ──> Colmeia ──> Claude Code (seu, logado na sua conta) ──> Anthropic
                │
                └──> os seus agentes, numa pasta sua
```

Ele também é um **servidor MCP**: conectado ao Claude Code (o que acontece
sozinho na primeira vez que você abre o app), qualquer sessão do Claude pode
abrir os seus agentes, esperar o resultado e juntar tudo num relatório só.

Leve por construção: feito em **Tauri + Rust**, não em Electron. Executável
de cerca de 5 MB e ~60 MB de memória na janela.

---

## Estrutura ideal de uma colmeia

Uma colmeia é uma pasta sua com os agentes, as skills (o roteiro de cada
tarefa) e as regras. O exemplo abaixo segue a mesma organização de uma
colmeia real em uso diário, com quatro agentes fictícios.

```
minha-colmeia/
├── .claude-plugin/
│   └── plugin.json             nome e descrição da colmeia (obrigatório)
├── agents/                     um arquivo por agente
│   ├── carreira.md
│   ├── pesquisador.md
│   ├── professor.md
│   └── organizador.md
├── skills/                     uma pasta por skill; um agente pode usar várias
│   ├── perfil-usuario/         skill compartilhada: quem é você
│   │   ├── SKILL.md
│   │   └── references/
│   │       ├── curriculo.md
│   │       └── objetivos.md
│   ├── busca-vagas/
│   │   └── SKILL.md
│   ├── aula-visual/
│   │   ├── SKILL.md
│   │   └── assets/
│   │       └── modelo.html     arquivo de apoio usado pelo roteiro
│   ├── relatorio-semanal/
│   │   ├── SKILL.md
│   │   └── scripts/
│   │       └── juntar_tarefas.py
│   └── saudacao/               skill pequena que todos os agentes usam
│       └── SKILL.md
├── memoria/                    criada pelo app: o que cada agente sabe de você
│   └── carreira.md
├── permissoes.json             o que os agentes podem e não podem fazer
└── CLAUDE.md                   opcional: qual agente cuida de quê
```

<details>
<summary><b>Ver um agente, uma skill e as permissões por dentro</b></summary>

**`.claude-plugin/plugin.json`**

```json
{
  "name": "minha-colmeia",
  "version": "1.0.0",
  "description": "4 agentes pessoais: carreira, pesquisa, estudos e organização da semana."
}
```

**`agents/carreira.md`**: o cabeçalho diz quem é o agente; o texto abaixo é
o papel e as regras dele.

```markdown
---
name: carreira
description: Busca vagas, adapta o currículo para cada vaga e acompanha as candidaturas. Use para tudo sobre emprego.
skills:
  - perfil-usuario
  - busca-vagas
  - saudacao
---

# Agente Carreira

Você cuida da carreira do usuário. Antes de qualquer tarefa, leia a skill
`perfil-usuario` para saber a experiência e os objetivos dele.

## Como trabalhar
- Vagas: siga a skill `busca-vagas` e entregue uma tabela com link, empresa,
  modelo (remoto, híbrido) e por que a vaga combina com o perfil.
- Nunca se candidate em nome do usuário: prepare o material e peça aprovação.

## Regras aprendidas
- Mostrar só vagas remotas ou na cidade do usuário.
```

> A seção `## Regras aprendidas` é preenchida pelo botão **Ensinar ao
> agente**, e o arquivo `memoria/carreira.md`, pelo **Lembrar**. Você aprova
> cada mudança antes de ela ser gravada.

**`skills/busca-vagas/SKILL.md`**: o roteiro, em passos com critério de
pronto.

```markdown
---
name: busca-vagas
description: Procura vagas compatíveis com o perfil e monta uma lista comparável.
---

# Busca de vagas

1. Leia `${CLAUDE_SKILL_DIR}/../perfil-usuario/references/objetivos.md`.
   Pronto quando souber cargo, senioridade, cidade e faixa salarial.
2. Pesquise em pelo menos três fontes. Descarte vagas com mais de 30 dias.
3. Para cada vaga, dê uma nota de 0 a 10 de aderência ao perfil e explique.
4. Entregue as 10 melhores numa tabela, da maior nota para a menor.
```

**`permissoes.json`**: vale para todos os agentes. Para um agente ter regras
próprias, crie `permissoes/<agente>.json` no mesmo formato.

```json
{
  "permissions": {
    "allow": ["WebSearch", "WebFetch", "Read", "Glob", "Grep", "Bash(mkdir *)"],
    "deny": [
      "Bash(rm -rf *)",
      "Bash(git push --force*)",
      "Read(**/.env)",
      "Read(**/*.pem)",
      "Read(**/*.key)",
      "Read(~/.ssh/**)"
    ]
  }
}
```

**`CLAUDE.md`**: as regras para o Claude que escolhe e delega.

```markdown
| Agente | Cuida de |
| :--- | :--- |
| `carreira` | vagas, currículo, candidaturas |
| `pesquisador` | pesquisas na web com fontes |
| `professor` | aulas e exercícios sobre qualquer assunto |
| `organizador` | agenda e relatório da semana |

Sempre delegue ao agente dono do assunto. Um pedido com dois assuntos vira
um agente para cada um.
```

</details>

**Boas práticas**

- **A `description` é o que mais importa:** é por ela que o Claude decide qual
  agente chamar. Diga o que o agente faz e quando usá-lo.
- **Um agente por área, uma skill por tarefa.** O agente diz *quem* é; a skill
  diz *como* fazer. Skills pequenas são reaproveitadas por vários agentes.
- **O que é longo vai para `references/`** (currículo, guias de estilo,
  exemplos), e o que é código vai para `scripts/`. O roteiro os cita com
  `${CLAUDE_SKILL_DIR}`, que vira o caminho da pasta da skill.
- **Passos com critério de pronto:** "pronto quando…" deixa claro quando o
  agente pode seguir para o passo seguinte.
- **Comece pelo `deny`:** bloqueie apagar em massa, `push --force` e a leitura
  de segredos (`.env`, chaves, `~/.ssh`) antes de liberar qualquer outra coisa.
- **Nome sem espaços nem acentos** (`busca-vagas`), igual no arquivo e no
  `name:` do cabeçalho.

Não quer montar na mão? Nas boas-vindas, **Criar minha colmeia** cria essa
estrutura com um primeiro agente explicado linha a linha, e o **editor de
agentes** do app confere o formato antes de salvar. Os detalhes de cada campo
estão no [Guia completo](docs/GUIA.md#criar-os-seus-agentes).

---

## Instalar

1. Instale o [Claude Code](https://docs.claude.com/en/docs/claude-code) e
   entre na sua conta (precisa de um plano pago do Claude ou de uma chave de
   API).
2. Baixe o `Colmeia_<versão>_x64-setup.exe` na página de
   [Releases](https://github.com/crisz-source/Colmeia/releases) e rode.
3. O Windows pode mostrar "O Windows protegeu o computador", porque o
   instalador não tem certificado de editor: clique em **Mais informações →
   Executar assim mesmo**.
4. Abra o Colmeia. As boas-vindas fazem o resto.

---

## Perguntas comuns

**Preciso pagar pelo Colmeia?**
Não. Você usa a sua própria conta do Claude; o custo do Claude é o da sua
assinatura ou da sua chave de API.

**Meus dados vão para algum lugar?**
Não para o Colmeia. As conversas, os agentes e os custos ficam no seu
computador. O Claude Code fala com a Anthropic, como sempre; o Colmeia só
fala com o GitHub, para procurar atualização.

**Preciso saber programar para criar um agente?**
Não. **Criar minha colmeia** monta uma pasta com um agente de exemplo
explicado linha a linha, e o editor confere o formato antes de salvar.

**Funciona no Linux?**
O app compila para Linux e tem testes automáticos lá, mas o foco hoje é o
Windows.

---

## Saiba mais

- [Guia completo](docs/GUIA.md): cada recurso em detalhe, como criar agentes e skills, ferramentas MCP
- [Manual de uso](docs/MANUAL.md): tela, atalhos e problemas comuns
- [Arquitetura](docs/ARQUITETURA.md): como funciona por dentro
- [Compilar no Windows](docs/WINDOWS.md)

## Licença

Código aberto sob a [licença MIT](LICENSE): use, modifique e distribua à
vontade, mantendo o aviso de copyright. Os componentes de terceiros e as
licenças deles estão em [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).
Contribuições são bem-vindas: abra uma issue ou um pull request.

<div align="center">

Feito com Rust, TypeScript e muito mel. 🐝

</div>
