// Roda num "mundo isolado" da página: a página não vê nem altera isto.
// O Colmeia chama colmeia.<função>(...) pelo CDP.
globalThis.colmeia ??= (() => {
  const ids = new WeakMap();
  const els = new Map();
  // Cada quadro (iframe) numera a partir da sua base: o número diz o quadro.
  let next = (globalThis.colmeiaBase || 0) + 1;
  const norm = (s) => String(s || "").normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase().replace(/\s+/g, " ").trim();
  const limpo = (s, n = 300) => String(s || "").replace(/\s+/g, " ").trim().slice(0, n);
  const INTER = "a[href],button,input,select,textarea,summary,[role=button],[role=link],[role=tab],[role=menuitem],[role=checkbox],[role=radio],[role=option],[role=switch],[contenteditable=''],[contenteditable=true]";
  const PULA = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "SVG", "HEAD", "IFRAME", "CANVAS", "VIDEO", "AUDIO"]);
  // Ações com efeito fora da página: só com a aprovação do usuário.
  const SENSIVEL = /\b(comprar?|compre|pagar?|pagamento|finalizar|fechar pedido|assinar|assine|confirmar?|enviar?|publicar?|postar|anunciar|excluir|exclua|apagar|deletar|remover|cancelar|transferir|sacar|aceitar?|aceito|concordo|autorizar|permitir|salvar|cadastrar|inscrever|seguir|curtir|comentar|responder|reservar|agendar|doar|contratar|candidatar|candidatura|entrar|buy|pay|checkout|order|subscribe|confirm|submit|send|publish|post|delete|remove|cancel|transfer|withdraw|accept|agree|authorize|allow|save|sign up|sign in|log in|login|register|follow|like|comment|reply|book|reserve|donate|apply)\b/;
  const BUSCA = /\b(busca|buscar|busque|pesquisa|pesquisar|pesquise|procurar|procure|search|filtrar|filtro|filter)\b/;

  const visivel = (e) => {
    const s = getComputedStyle(e);
    if (s.display === "none" || s.visibility === "hidden" || s.visibility === "collapse") return false;
    const r = e.getBoundingClientRect();
    return (r.width > 1 && r.height > 1) || s.display === "contents";
  };
  const rotulo = (e) => {
    const deLabel = e.labels?.length ? [...e.labels].map((l) => l.innerText).join(" ") : "";
    const botao = e.tagName === "INPUT" && /^(submit|button|image|reset)$/.test(e.type);
    return limpo((botao ? e.value || e.alt : "") || e.getAttribute("aria-label") || (/^(INPUT|SELECT|TEXTAREA)$/.test(e.tagName) ? "" : e.innerText) || deLabel || e.placeholder || e.title || e.querySelector?.("img[alt]")?.alt || e.name || "");
  };
  // Tudo o que o elemento diz de si: um botão com aria-label "ok" e texto "Comprar" conta como "Comprar".
  const dizeres = (e) => norm([e.innerText, /^(submit|button|image)$/.test(e.type) ? e.value : "", e.getAttribute("aria-label"), e.title, e.alt].filter(Boolean).join(" "));
  const num = (e) => {
    if (!ids.has(e)) { ids.set(e, next); els.set(next, new WeakRef(e)); next++; }
    return ids.get(e);
  };
  const deBusca = (e) => {
    const f = e.form || e.closest("form,[role=search]");
    if (f && (f.getAttribute("method") || "get").toLowerCase() === "post") return false;
    if (e.type === "search" || e.getAttribute("role") === "searchbox" || e.closest("[role=search]")) return true;
    if (f?.querySelector("input[type=search],[role=searchbox]")) return true;
    return BUSCA.test(norm([e.name, e.id, e.placeholder, e.getAttribute("aria-label"), rotulo(e)].join(" ").replace(/[-_]/g, " ")));
  };
  const secreto = (e) => e.type === "password" || /password|one-time-code|^cc-/.test(e.autocomplete || "");
  const motivo = (e) => {
    const link = e.closest("a[href]");
    const t = dizeres(e);
    const envia = (e.tagName === "BUTTON" && e.type === "submit" && e.form) || (e.tagName === "INPUT" && /^(submit|image)$/.test(e.type));
    if (envia && !deBusca(e)) return "envia um formulário";
    // Link com texto longo é cartão de lista (título do anúncio), não botão de ação.
    if (SENSIVEL.test(t) && !(link && t.length > 60) && !(BUSCA.test(t) && deBusca(e))) return "o texto indica uma ação com efeito (comprar, enviar, aceitar, entrar...)";
    return null;
  };
  const alvo = (n) => {
    const e = els.get(n)?.deref();
    return e?.isConnected ? e : null;
  };
  const linha = (e) => {
    const n = num(e), t = e.tagName, r = rotulo(e);
    if (t === "A") return `[${n} link] ${r}`;
    if (t === "SELECT") return `[${n} lista] ${r} = "${limpo(e.selectedOptions[0]?.text, 80)}" (opções: ${[...e.options].slice(0, 30).map((o) => limpo(o.text, 40)).join(" | ")})`;
    if (t === "INPUT" && /^(checkbox|radio)$/.test(e.type)) return `[${n} ${e.type === "radio" ? "opção" : "caixa"}${e.checked ? " marcada" : ""}] ${r}`;
    if (t === "INPUT" && !/^(submit|button|image|reset)$/.test(e.type)) return secreto(e) ? `[${n} campo secreto: só o usuário preenche] ${r}` : `[${n} campo] ${r}${e.value ? ` = "${limpo(e.value, 120)}"` : ""}`;
    if (t === "TEXTAREA" || e.isContentEditable) return `[${n} campo] ${r}${e.value ? ` = "${limpo(e.value, 120)}"` : ""}`;
    return `[${n} botão${e.disabled ? " desativado" : ""}] ${r}`;
  };
  const ler = () => {
    if (innerWidth < 30 || innerHeight < 30) return { titulo: "", texto: "", login: false };
    const out = [];
    const anda = (n) => {
      if (n.nodeType === 3) { const t = n.data.replace(/\s+/g, " "); if (t.trim()) out.push(t); return; }
      if (n.nodeType !== 1 || PULA.has(n.tagName.toUpperCase()) || n.getAttribute("aria-hidden") === "true") return;
      if (n.type === "file") { out.push(`\n[${num(n)} arquivo: use anexar] ${rotulo(n)}\n`); return; }
      if (n.type === "hidden" || !visivel(n)) {
        // O campo de arquivo costuma ficar escondido atrás de um botão bonito.
        for (const f of n.querySelectorAll?.("input[type=file]") ?? []) out.push(`\n[${num(f)} arquivo: use anexar] ${rotulo(f)}\n`);
        return;
      }
      if (n.matches(INTER)) {
        out.push(`\n${linha(n)}\n`);
        // Botões dentro de um cartão clicável também contam.
        for (const f of n.querySelectorAll(INTER)) if (visivel(f)) out.push(`  ${linha(f)}\n`);
        return;
      }
      const bloco = !/^(inline|contents)/.test(getComputedStyle(n).display);
      if (bloco) out.push("\n");
      if (/^H[1-6]$/.test(n.tagName)) out.push(`${"#".repeat(+n.tagName[1])} `);
      for (const f of (n.shadowRoot || n).childNodes) anda(f);
      if (bloco) out.push("\n");
    };
    if (document.body) anda(document.body);
    const texto = out.join("").replace(/[ \t]+/g, " ").replace(/ ?\n[ \n]*/g, "\n").trim();
    return { titulo: document.title, texto: texto.slice(0, 400000), login: [...document.querySelectorAll("input[type=password]")].some(visivel) };
  };
  const prepara = (n) => {
    const e = alvo(n);
    if (!e) return { erro: "esse número não existe mais: leia a página de novo" };
    if (e.type === "file") return { erro: "é um campo de arquivo: use anexar" };
    if (e.disabled) return { erro: "o elemento está desativado" };
    e.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
    const r = e.getClientRects()[0] || e.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return { erro: "o elemento não está visível" };
    const x = r.left + r.width / 2, y = r.top + r.height / 2;
    const em = e.getRootNode().elementFromPoint?.(x, y);
    if (em && !e.contains(em) && !em.contains(e) && ![...(e.labels || [])].some((l) => l.contains(em))) return { erro: `outro elemento está por cima ("${limpo(em.innerText, 80)}"): feche o aviso da página ou role` };
    return { x, y, rotulo: rotulo(e), motivo: motivo(e) };
  };
  const foca = (n, texto) => {
    const e = alvo(n);
    if (!e) return { erro: "esse número não existe mais: leia a página de novo" };
    if (secreto(e)) return { erro: "campo secreto (senha, código ou cartão): use pedir_ajuda para o usuário preencher" };
    if (e.disabled || e.readOnly) return { erro: "o campo não aceita texto" };
    e.scrollIntoView({ block: "center", behavior: "instant" });
    if (e.tagName === "SELECT") {
      const o = [...e.options].find((o) => norm(o.text) === norm(texto)) || [...e.options].find((o) => norm(o.text).includes(norm(texto)));
      if (!o) return { erro: "não há essa opção na lista" };
      e.value = o.value;
      e.dispatchEvent(new Event("input", { bubbles: true }));
      e.dispatchEvent(new Event("change", { bubbles: true }));
      return { pronto: true, rotulo: rotulo(e) };
    }
    if (!e.isContentEditable && !(e.tagName === "TEXTAREA" || (e.tagName === "INPUT" && !/^(checkbox|radio|submit|button|image|reset|file|range|color)$/.test(e.type)))) return { erro: "isso não é um campo de texto" };
    e.focus();
    if (e.select) e.select(); else getSelection().selectAllChildren(e);
    return { rotulo: rotulo(e), busca: deBusca(e) };
  };
  const rola = (baixo) => {
    const antes = scrollY;
    scrollBy({ top: (baixo ? 1 : -1) * innerHeight * 0.85, behavior: "instant" });
    return { mudou: Math.abs(scrollY - antes) > 1, fim: scrollY + innerHeight >= document.documentElement.scrollHeight - 2 };
  };
  // Clique por posição (telas desenhadas, sem elementos para numerar).
  const noPonto = (x, y) => {
    const e = document.elementFromPoint(x, y);
    if (!e) return { erro: "posição fora da página" };
    if (e.tagName === "IFRAME") return { erro: "há um quadro nessa posição: use ler e clicar pelo número" };
    const b = e.closest(INTER);
    if (b?.type === "file") return { erro: "é um campo de arquivo: use anexar" };
    const m = b && motivo(b);
    return m ? { erro: `"${rotulo(b)}" (número ${num(b)}): ${m}; use confirmar` } : {};
  };
  // Quem recebe o teclado neste quadro.
  const foco = () => {
    let e = document.activeElement;
    while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement;
    if (!e || e === document.body || e.tagName === "IFRAME" || !document.hasFocus()) return {};
    const r = e.getBoundingClientRect();
    const escreve = (e.isContentEditable || /^(INPUT|TEXTAREA)$/.test(e.tagName)) && r.width > 8 && r.height > 8;
    return { secreto: secreto(e), envia: (escreve && !deBusca(e)) || Boolean(e.matches(INTER) && motivo(e)) };
  };
  return { ler, prepara, foca, rola, norm, alvo, noPonto, foco };
})();
