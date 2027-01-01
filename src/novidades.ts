// Novidades: depois de atualizar, uma janela mostra o que mudou e a abelha
// do tour voa até cada coisa nova na tela. A lista fica aqui, por versão;
// versão sem entrada não abre nada.
import { invoke } from "@tauri-apps/api/core";
import { icons } from "./icons";
import { prefs } from "./prefs";
import { type Stop, startTourWith } from "./tour";

interface Novidade {
  items: string[];
  stops: Stop[];
}

const NEWS: Record<string, Novidade> = {
  "0.12.14": {
    items: ["Agora é mais simples dar navegador a um agente: ao criar, basta marcar \u201cEste agente pode abrir o Chrome\u201d \u2014 sem precisar listar sites. Ele pode abrir qualquer site, num Chrome (ou Edge) só dele, separado do seu e sem as suas contas.", "Ele clica, digita e navega sozinho, como o Claude. Só pede a sua aprovação para enviar, comprar, publicar, apagar ou entrar (login), e nunca preenche senha nem cartão. Quem quiser limitar a sites específicos ainda pode editar a linha navegador: no cabeçalho do agente (ex.: navegador: olx.com.br)."],
    stops: [{ target: ["#mine-edit"], title: "Agente pode abrir o Chrome", text: "Em Editar agentes, + Agente tem o interruptor \u201cEste agente pode abrir o Chrome\u201d. Marcou, ele abre qualquer site numa janelinha só dele." }],
  },
  "0.12.13": {
    items: ["Agentes com navegador: ao criar um agente, marque \u201cEste agente pode usar um navegador\u201d e diga em quais sites. Ele ganha um Chrome (ou Edge) só dele, separado do seu e sem as suas contas.", "Uma janelinha ao lado mostra ao vivo o que ele está fazendo. Assuma o controle para clicar e digitar ali mesmo (um login, por exemplo), ou use Pausar e Parar.", "Serve para sistemas de trabalho: ele lê telas dentro de quadros, baixa relatórios e anexa arquivos, sempre com a sua aprovação.", "Antes de enviar, comprar, publicar ou apagar, ele deve pedir a sua aprovação. Senhas e cartões ele não preenche: quem digita é você."],
    stops: [{ target: ["#mine-edit"], title: "Agente com navegador", text: "Em Editar agentes, + Agente tem a opção do navegador. Num agente que já existe, acrescente no cabeçalho a linha navegador: com os sites, por exemplo navegador: olx.com.br." }],
  },
  "0.12.12": {
    items: ["Rotinas que rodam muito tempo agora param com jeito: perto do limite da rodada, o agente para de começar tarefas novas, fecha o que está em andamento e anota o que ficou pendente — e a próxima rodada continua de onde parou, em vez de refazer. Antes, uma rodada longa era cortada no meio e a seguinte recomeçava do zero."],
    stops: [],
  },
  "0.12.11": {
    items: ["Nas Rotinas, o botão \u201cCancelar agendamento\u201d desliga de uma vez todas as rotinas daquele agente (desmarca \u201cRodar nos horários\u201d e tira as tarefas do Agendador). Nada é apagado: é só remarcar \u201cRodar nos horários\u201d para religar."],
    stops: [],
  },
  "0.12.9": {
    items: ["Mini-colmeia: quando um agente abre outro (o QA chamado numa conversa, o e-mail que chama o redator...), esse agente agora aparece num painel flutuante dentro da janela, sem tomar o grid principal. Você arrasta, redimensiona e recolhe o painel, com uma aba por agente.", "Quando um desses agentes precisa de você, o painel se destaca e vem para a frente (a notificação do Windows continua vindo), para você não deixá-lo parado esperando."],
    stops: [{ target: ["#map-btn"], title: "Agentes num painel à parte", text: "Agentes abertos por outro agente agora abrem numa mini-colmeia flutuante, não no grid. Ela aparece quando há algum rodando; você a move, redimensiona e recolhe." }],
  },
  "0.12.8": {
    items: ["Backup cifrado no GitHub: em Configurações › Backup, um repositório privado seu guarda tudo — agentes, rotinas, custos e as conversas. Cada arquivo vai comprimido e cifrado; a chave fica guardada com a sua senha, e sem ela ninguém abre.", "Um clique para configurar: você dá o nome do repositório e um token, escolhe a senha, e o Colmeia cria o repositório privado e faz o primeiro envio.", "Backup sozinho todo dia às 23h59 (dá para desligar) e o botão \u201cFazer backup agora\u201d quando quiser. Só o que mudou é reenviado.", "Dá para trocar a senha quando quiser (recifra só a chave, rápido) e, ao trocar de PC, \u201cRestaurar neste PC\u201d traz tudo de volta com a sua senha."],
    stops: [{ target: ["#backup-open", "#settings"], title: "Backup cifrado", text: "Aqui você liga o backup no GitHub: um repositório privado seu, cifrado com a sua senha. Roda sozinho às 23h59 e volta inteiro quando você trocar de PC." }],
  },
  "0.12.7": {
    items: ["Modo de janela nas Configurações: Janela, Maximizada, Tela cheia ou Sem borda. A escolha fica salva e volta ao abrir, até depois de atualizar.", "Histórico como no Claude Code: as favoritas no topo e uma lista Recentes que recolhe, no lugar das pastas por data.", "Sem os limites de quantidade: some o corte de 400 mensagens por conversa e o de 200 conversas na lista (saídas de ferramenta muito longas e imagens acima do teto de memória seguem resumidas)."],
    stops: [{ target: ["#window-mode-select", "#settings"], title: "Modo de janela", text: "Escolha aqui como o Colmeia abre: janela, maximizada, tela cheia ou sem borda. Ele lembra a sua escolha, inclusive depois de atualizar." }],
  },
  "0.12.6": {
    items: ["Rotinas com trava de recursos: diga o que cada rotina usa (conta de e-mail, planilha, pasta) e duas rotinas nunca mexem na mesma coisa ao mesmo tempo; a segunda espera ou fica adiada dizendo quem estava usando.", "Colmeia ao vivo: quando um Claude chama um agente (como o QA), a linha entre os dois passa por cima dos favos, com uma abelhinha indo e voltando enquanto ele trabalha."],
    stops: [],
  },
  "0.12.5": {
    items: ["Histórico com o nome do agente de cada conversa (ou o nome que você deu ao renomear); o começo da conversa aparece ao passar o mouse.", "Você decide quando atualizar: versão nova só deixa o item da versão amarelo com \"Nova versão disponível\". Clique nele para escolher Atualizar agora ou Atualizar depois; nada atualiza sozinho."],
    stops: [{ target: ["#version-btn"], title: "Você decide quando atualizar", text: "Quando sair uma versão nova, este item fica amarelo com \"Nova versão disponível\". Clique nele e escolha Atualizar agora ou Atualizar depois." }],
  },
  "0.12.4": {
    items: [
      "Anexe qualquer arquivo no chat: PDF, planilha, .zip, código... pelo clipe, arrastando ou com Ctrl+V. O agente recebe o arquivo e abre antes de responder.",
      "Custos › Uso do plano em tempo real: os números se atualizam sozinhos, sem clicar em Atualizar agora.",
      "Modelo por agente: escolha Haiku, Sonnet ou Opus com o agente selecionado e ele fica guardado nesse agente até você trocar.",
      "Barra lateral mais larga ou mais estreita: arraste a borda dela, como no Claude. Duplo clique volta ao padrão.",
    ],
    stops: [{ target: ["#attach"], title: "Anexe qualquer arquivo", text: "PDF, planilha, .zip, código, até 50 MB cada. Clique aqui, arraste para a conversa ou cole com Ctrl+V; o agente abre o arquivo antes de responder." }, { target: ["#side-resize"], title: "Do tamanho que você quiser", text: "Arraste esta borda para alargar ou estreitar a barra. Duplo clique volta ao padrão." }, { target: ["#model-chip"], title: "Modelo por agente", text: "Com um agente escolhido, o modelo que você marcar aqui fica guardado nele: o e-mail pode ficar no Haiku e o editor de vídeo no Opus, até você trocar." }],
  },
  "0.12.3": {
    items: [
      "Custos › Uso do plano: quanto da sessão de 5 horas e da semana você já usou, como em claude.ai › Configurações › Uso.",
      "Versão nova em destaque: assim que sai, \"Colmeia\" fica amarelo na barra, com o selo \"Nova versão disponível\". O Colmeia confere de 5 em 5 minutos, sem precisar clicar.",
    ],
    stops: [
      { target: ["#costs-btn"], title: "Uso do plano", text: "Em Custos, a aba Uso do plano mostra quanto da sessão de 5 horas e da semana você já usou, com a hora em que cada uma reinicia." },
      { target: ["#version-btn"], title: "Sempre atualizado", text: "Esta é a versão que você usa. Quando sair uma nova, ela fica amarela aqui com \"Nova versão disponível\" (o Colmeia confere de 5 em 5 minutos). Clique para atualizar agora ou depois." },
    ],
  },
  "0.12.2": {
    items: [
      "A versão do Colmeia aparece na barra, acima de Custos, e avisa quando sai uma nova.",
      "Escolher pasta dos agentes fica logo abaixo de Colmeia ao vivo; a versão do Colmeia fica acima de Custos.",
      "Barra lateral em tela de notebook: rola numa só, sem listas espremidas.",
      "Sem Claude Code no computador? Um botão instala o Claude Code e o Git; depois é só entrar na conta.",
      "Escolher a pasta dos agentes: o Colmeia arruma o formato sozinho, e agente novo aparece em até 2 segundos.",
      "Excluir agente em Editar agentes, com Desfazer.",
    ],
    stops: [
      { target: ["#version-btn"], title: "Sempre atualizado", text: "Esta é a versão que você usa. Quando sair uma nova, aparece aqui; clique para atualizar." },
      { target: ["#mine-pick"], title: "Escolher pasta dos agentes", text: "Escolha a pasta onde estão os seus agentes. O Colmeia arruma o formato sozinho, sem apagar nada, e eles aparecem na hora." },
      { target: ["#mine-group"], title: "Agente novo aparece sozinho", text: "Criou, editou ou apagou um agente na pasta? A lista atualiza em até 2 segundos, sem reiniciar." },
      { target: ["#mine-edit"], title: "Excluir agente", text: "Em Editar agentes, abra o agente e use Excluir agente. Ele vai para a lixeira do Colmeia e dá para desfazer." },
    ],
  },
};

const $ = <T extends HTMLElement = HTMLElement>(s: string) => document.querySelector<T>(s)!;

/** "0.12.10" > "0.12.9". */
function cmp(a: string, b: string): number {
  const pa = a.split(".").map(Number);
  const pb = b.split(".").map(Number);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const d = (pa[i] ?? 0) - (pb[i] ?? 0);
    if (d) return d;
  }
  return 0;
}

/** Novidades entre a última versão vista (exclusive) e a atual. */
/** Sem versão vista (quem veio de uma versão anterior às novidades): mostra
 * todas as entradas até a atual. */
function since(last: string | null, current: string): [string, Novidade][] {
  return Object.entries(NEWS)
    .filter(([v]) => cmp(v, current) <= 0 && (last === null || cmp(v, last) > 0))
    .sort(([a], [b]) => cmp(a, b));
}

/** Paradas do tour sem repetir o mesmo alvo (a versão mais nova vence). */
function stopsOf(versions: string[]): Stop[] {
  const byTarget = new Map<string, Stop>();
  for (const v of versions) for (const st of NEWS[v]?.stops ?? []) byTarget.set(st.target.join(","), st);
  return [...byTarget.values()];
}

/** Ao abrir: se a versão mudou, mostra as novidades. Devolve true se abriu.
 * Quem acabou de instalar (sem boas-vindas ainda) não vê novidades. */
export async function maybeNews(current: string): Promise<boolean> {
  const last = prefs.get("lastVersion");
  prefs.set("lastVersion", current);
  if (last === current) return false;
  const finished = await invoke<{ de: string; segundos: number } | null>("update_finished").catch(() => null);
  if (last === null && !prefs.get("welcomeDone") && !finished) return false;
  const list = since(last ?? finished?.de ?? null, current);
  if (!list.length) return false;
  showNews(current, list, finished);
  return true;
}

function showNews(current: string, list: [string, Novidade][], finished: { de: string; segundos: number } | null): void {
  $("#news-mark").innerHTML = icons.hexFilled;
  $("#news-title").textContent = `Novidades do Colmeia ${current}`;
  const took = finished ? ` A atualização levou ${finished.segundos < 90 ? `${finished.segundos} s` : `${Math.round(finished.segundos / 60)} min`}.` : "";
  $("#news-sub").textContent = `${finished ? `Atualizado da ${finished.de}.` : "O que mudou."}${took}`;
  $("#news-list").replaceChildren(
    ...list.flatMap(([, n]) => n.items).map((t) => {
      const li = document.createElement("li");
      li.textContent = t;
      return li;
    }),
  );
  const stops = stopsOf(list.map(([v]) => v));
  $<HTMLButtonElement>("#news-tour").hidden = !stops.length;
  const d = $<HTMLDialogElement>("#news");
  d.dataset.stops = JSON.stringify(list.map(([v]) => v));
  d.showModal();
}

export function wireNews(): void {
  const d = $<HTMLDialogElement>("#news");
  $("#news-close").addEventListener("click", () => d.close());
  $("#news-tour").addEventListener("click", () => {
    const versions: string[] = JSON.parse(d.dataset.stops ?? "[]");
    d.close();
    startTourWith(stopsOf(versions));
  });
}
