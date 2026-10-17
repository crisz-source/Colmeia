import type { PaneView, Status } from "./pane";

export function statusLabel(s: Status): string {
  switch (s.state) {
    case "starting":
      return "iniciando";
    case "idle":
      return "ocioso";
    case "working":
      return "trabalhando";
    case "done":
      return "concluído";
    case "needs_you":
      return s.reason === "trust" ? "precisa de você: confiar na pasta?" : s.reason === "permission" ? "precisa de você: permissão" : "precisa de você";
    case "exited":
      return s.signal ? `encerrado (${s.signal})` : `encerrado (código ${s.code})`;
  }
}

export interface Progress {
  total: number;
  done: number;
  working: number;
  needsYou: number;
}

/** Progresso dos painéis do Claude (shells não contam). */
export function progress(views: PaneView[]): Progress {
  const agents = views.filter((v) => v.kind === "claude");
  const count = (f: (s: Status) => boolean) => agents.filter((v) => f(v.status)).length;
  return {
    total: agents.length,
    done: count((s) => s.state === "done" || s.state === "exited"),
    working: count((s) => s.state === "working" || s.state === "starting"),
    needsYou: count((s) => s.state === "needs_you"),
  };
}

/** Etiqueta PROD/HML/DEV do painel preso a um cluster, ou AZURE (com a cor
 * de PROD: a assinatura tem recursos de produção) do preso a uma assinatura. */
export function paintEnv(tag: HTMLElement, holder: HTMLElement, view: PaneView): void {
  const k = view.kube;
  const az = view.azure;
  tag.textContent = k ? k.env.toUpperCase() : az ? "AZURE" : "";
  tag.title = k ? `${k.context} · perfil ${k.profile}` : az ? `${az.name} (${az.subscription}) · perfil leitura` : "";
  const env = k ? k.env : az ? "prod" : null;
  if (env) {
    tag.dataset.env = env;
    holder.dataset.env = env;
  } else {
    delete tag.dataset.env;
    delete holder.dataset.env;
  }
}
