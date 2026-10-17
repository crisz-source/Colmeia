//! Relatório da auditoria: Markdown para ler, PDF para enviar ou arquivar,
//! JSON para a próxima rodada comparar ("o que mudou desde a auditoria
//! passada").
//!
//! Gravado em `<pasta>/colmeia-relatorios/<k8s|azure>-<contexto>.{md,pdf}`, e o
//! JSON de cada rodada em `historico/`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::k8s::{Alvo, Comparison, Finding, Report};

pub const DIR_NAME: &str = "colmeia-relatorios";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Change {
    pub recurso: String,
    pub titulo: String,
    pub antes: String,
    pub agora: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RoundDiff {
    /// Data da rodada anterior e o arquivo dela.
    pub anterior: String,
    pub arquivo_anterior: String,
    pub novos: Vec<Finding>,
    pub resolvidos: Vec<Finding>,
    pub pioraram: Vec<Change>,
    pub melhoraram: Vec<Change>,
}

pub fn diff(prev: &Report, prev_file: &str, cur: &Report) -> RoundDiff {
    // Rodada gravada antes da `regra`: os dois lados usam a identidade
    // antiga, senão tudo sairia como "resolvido + novo" uma vez.
    let legacy = prev.achados.iter().any(|f| f.regra.is_empty());
    let key = |f: &Finding| if legacy { f.legacy_key() } else { f.key() };
    // Verificação que não foi lida inteira numa das rodadas (ex.: sem
    // permissão para IngressRoute) fica fora: o que não foi lido sairia como
    // "resolvido".
    let skipped: Vec<&String> = prev.parciais.iter().chain(&cur.parciais).collect();
    let compared = |f: &&Finding| !skipped.contains(&&f.verificacao);
    let p: BTreeMap<String, &Finding> = prev.achados.iter().filter(compared).map(|f| (key(f), f)).collect();
    let c: BTreeMap<String, &Finding> = cur.achados.iter().filter(compared).map(|f| (key(f), f)).collect();
    let mut d = RoundDiff {
        anterior: prev.gerado_em.clone(),
        arquivo_anterior: prev_file.into(),
        novos: c.iter().filter(|(k, _)| !p.contains_key(*k)).map(|(_, f)| (*f).clone()).collect(),
        resolvidos: p.iter().filter(|(k, _)| !c.contains_key(*k)).map(|(_, f)| (*f).clone()).collect(),
        pioraram: vec![],
        melhoraram: vec![],
    };
    for (k, now) in &c {
        let Some(before) = p.get(k) else { continue };
        let ch = Change {
            recurso: now.recurso.clone(),
            titulo: now.titulo.clone(),
            antes: format!("{:?}", before.severidade),
            agora: format!("{:?}", now.severidade),
        };
        // P0 < P1 < P2: severidade "menor" é pior.
        if now.severidade < before.severidade {
            d.pioraram.push(ch);
        } else if now.severidade > before.severidade {
            d.melhoraram.push(ch);
        }
    }
    d
}

pub fn slug(s: &str) -> String {
    let out: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' }).collect();
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "contexto".into() } else { out }
}

fn stamp(iso: &str) -> String {
    // 2026-10-16T13:05:09Z → 20261016-130509
    iso.chars().filter(|c| c.is_ascii_digit()).collect::<String>().get(..14).map(|d| format!("{}-{}", &d[..8], &d[8..])).unwrap_or_else(|| "sem-data".into())
}

/// Subpasta com o JSON de cada rodada: só serve para a comparação "desde a
/// rodada anterior". O que a pessoa lê é um `.md`/`.pdf` por cluster.
pub const HIST_DIR: &str = "historico";

/// `<prefixo><AAAAMMDD-HHMMSS>.<ext>`: o resto do nome tem de ser
/// exatamente o carimbo, para o contexto "aks-hml" não pegar os arquivos do
/// "aks-hml-2".
fn is_round_file(name: &str, prefix: &str, ext: &str) -> bool {
    name.strip_prefix(prefix).is_some_and(|rest| {
        let b = rest.as_bytes();
        rest.len() == 16 + ext.len()
            && rest.ends_with(&format!(".{ext}"))
            && b[8] == b'-'
            && b[..8].iter().chain(&b[9..15]).all(u8::is_ascii_digit)
    })
}

fn names_in(dir: &Path) -> Vec<String> {
    fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str().map(String::from)).collect()
}

/// Nome do relatório de um alvo: `k8s-<contexto>` ou `azure-<assinatura>`.
pub fn report_name(alvo: Alvo, context: &str) -> String {
    format!("{}-{}", alvo.prefix(), slug(context))
}

/// Rodada anterior do mesmo alvo e contexto (o JSON mais recente em
/// `historico/`; também acha os da organização antiga, soltos na pasta).
pub fn previous(dir: &Path, alvo: Alvo, context: &str) -> Option<(PathBuf, Report)> {
    let prefix = format!("{}-", report_name(alvo, context));
    let hist = dir.join(HIST_DIR);
    let mut files: Vec<(String, PathBuf)> = [&hist, &dir.to_path_buf()]
        .iter()
        .flat_map(|d| names_in(d).into_iter().filter(|n| is_round_file(n, &prefix, "json")).map(move |n| (n.clone(), d.join(n))))
        .collect();
    files.sort();
    let (_, last) = files.pop()?;
    let r: Report = serde_json::from_slice(&fs::read(&last).ok()?).ok()?;
    Some((last, r))
}

/// Organização antiga (um `.md`/`.pdf`/`.json` com data por rodada, soltos
/// na pasta): o JSON vai para `historico/` e o `.md`/`.pdf` datado sai, porque
/// o relatório atual do cluster o substitui.
fn migrate_rounds(dir: &Path, prefix: &str) {
    let hist = dir.join(HIST_DIR);
    for name in names_in(dir) {
        if is_round_file(&name, prefix, "json") {
            let _ = fs::create_dir_all(&hist);
            let _ = fs::rename(dir.join(&name), hist.join(&name));
        } else if is_round_file(&name, prefix, "md") || is_round_file(&name, prefix, "pdf") {
            let _ = fs::remove_file(dir.join(&name));
        }
    }
}

/// Arquivos gravados. O PDF é melhor esforço: sem navegador para
/// imprimir, o relatório segue em `.md`/`.json` e `aviso_pdf` diz por quê.
#[derive(Debug)]
pub struct Saved {
    pub md: PathBuf,
    pub pdf: Option<PathBuf>,
    pub aviso_pdf: Option<String>,
}

fn with_pdf(md: PathBuf, html: &str) -> Saved {
    let pdf = md.with_extension("pdf");
    match crate::pdf::html_to_pdf(html, &pdf) {
        Ok(()) => Saved { md, pdf: Some(pdf), aviso_pdf: None },
        Err(e) => Saved { md, pdf: None, aviso_pdf: Some(format!("PDF não gerado: {e}")) },
    }
}

/// Compara com a rodada anterior e grava o relatório do cluster
/// (`k8s-<contexto>.md` e `.pdf`, sempre a versão atual e completa) e o JSON
/// da rodada em `historico/`.
pub fn save(base: &Path, report: &mut Report) -> Result<Saved, String> {
    let dir = base.join(DIR_NAME);
    let hist = dir.join(HIST_DIR);
    fs::create_dir_all(&hist).map_err(|e| format!("não foi possível criar {}: {e}", hist.display()))?;
    let name = report_name(report.alvo, &report.contexto);
    migrate_rounds(&dir, &format!("{name}-"));
    // Rodada incompleta (leitura que falhou) não entra no histórico nem é
    // comparada: o que não foi lido apareceria como "resolvido" agora e como
    // "novo" na rodada seguinte.
    if report.erros.is_empty() {
        if let Some((file, prev)) = previous(&dir, report.alvo, &report.contexto) {
            let shown = format!("{HIST_DIR}/{}", file.file_name().and_then(|n| n.to_str()).unwrap_or_default());
            report.comparacao = Some(diff(&prev, &shown, report));
        }
        let json = serde_json::to_vec_pretty(report).map_err(|e| e.to_string())?;
        fs::write(hist.join(format!("{name}-{}.json", stamp(&report.gerado_em))), json).map_err(|e| e.to_string())?;
    }
    let md_path = dir.join(format!("{name}.md"));
    fs::write(&md_path, markdown(report)).map_err(|e| e.to_string())?;
    Ok(with_pdf(md_path, &html(report)))
}

fn esc(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

pub fn markdown(r: &Report) -> String {
    let mut m = String::new();
    m += &format!("# Auditoria {}: {} ({})\n\n", r.alvo.label(), r.contexto, r.ambiente);
    m += &format!("- **Gerado em:** {} (UTC), pelo Colmeia, somente leitura\n", r.gerado_em);
    m += &format!("- **Verificações:** {}\n", r.verificacoes.join(", "));
    m += &format!(
        "- **Achados:** {} P0 · {} P1 · {} P2\n\n",
        r.resumo.get("P0").unwrap_or(&0),
        r.resumo.get("P1").unwrap_or(&0),
        r.resumo.get("P2").unwrap_or(&0)
    );
    if !r.erros.is_empty() {
        m += &format!(
            "> **Auditoria incompleta:** {} leitura(s) falharam (ver \"Leituras que falharam\"). Os números acima não são a situação do cluster, e esta rodada não entra na comparação.\n\n",
            r.erros.len()
        );
    }
    if !r.parciais.is_empty() {
        m += &format!(
            "> **Verificações parciais:** {} (recurso sem permissão de leitura, ver \"Limites desta rodada\"). Ficam fora da comparação com a rodada anterior.\n\n",
            r.parciais.join(", ")
        );
    }
    m += "| Severidade | O quê |\n|---|---|\n| P0 | fora do ar ou prestes a sair |\n| P1 | risco real de incidente |\n| P2 | boa prática / custo |\n\n";

    if let Some(d) = &r.comparacao {
        m += &format!("## Desde a rodada anterior ({})\n\n", d.anterior);
        m += &format!(
            "{} novo(s) · {} resolvido(s) · {} piorou(aram) · {} melhorou(aram). Arquivo anterior: `{}`\n\n",
            d.novos.len(),
            d.resolvidos.len(),
            d.pioraram.len(),
            d.melhoraram.len(),
            d.arquivo_anterior
        );
        let list = |title: &str, items: Vec<String>| -> String {
            if items.is_empty() {
                String::new()
            } else {
                format!("**{title}**\n\n{}\n\n", items.iter().map(|i| format!("- {i}")).collect::<Vec<_>>().join("\n"))
            }
        };
        m += &list("Novos", d.novos.iter().map(|f| format!("{:?} · {} · {}", f.severidade, f.titulo, f.recurso)).collect());
        m += &list("Resolvidos", d.resolvidos.iter().map(|f| format!("{:?} · {} · {}", f.severidade, f.titulo, f.recurso)).collect());
        m += &list("Pioraram", d.pioraram.iter().map(|c| format!("{} · {}: {} → {}", c.titulo, c.recurso, c.antes, c.agora)).collect());
        m += &list("Melhoraram", d.melhoraram.iter().map(|c| format!("{} · {}: {} → {}", c.titulo, c.recurso, c.antes, c.agora)).collect());
    }

    m += "## Achados\n\n";
    if r.achados.is_empty() {
        m += "Nenhum achado nas verificações pedidas.\n\n";
    } else {
        m += "| Sev. | Verificação | Problema | Recurso | Evidência | Recomendação |\n|---|---|---|---|---|---|\n";
        for f in &r.achados {
            // Com origem GitOps, a recomendação diz quem gerencia o recurso.
            let rec = match &f.origem {
                Some(o) => format!("{} **Origem:** {o}", f.recomendacao),
                None => f.recomendacao.clone(),
            };
            m += &format!(
                "| {:?} | {} | {} | `{}` | {} | {} |\n",
                f.severidade,
                f.verificacao,
                esc(&f.titulo),
                esc(&f.recurso),
                esc(&f.evidencia),
                esc(&rec)
            );
        }
        m += "\n";
    }
    if !r.observacoes.is_empty() {
        m += "## Limites desta rodada\n\n";
        m += &r.observacoes.iter().map(|o| format!("- {o}\n")).collect::<String>();
        m += "\n";
    }
    if !r.erros.is_empty() {
        m += "## Leituras que falharam\n\n";
        m += &r.erros.iter().map(|o| format!("- {}\n", esc(o))).collect::<String>();
        m += "\n";
    }
    m
}

pub fn compare_markdown(c: &Comparison, at: &str) -> String {
    let mut m = format!("# Comparação: {} × {}\n\n- **Gerado em:** {at} (UTC), somente leitura\n", c.contexto_a, c.contexto_b);
    m += &format!(
        "- **Resumo:** {} só em {}, {} só em {}, {} diferença(s)\n\n",
        c.so_em_a.len(),
        c.contexto_a,
        c.so_em_b.len(),
        c.contexto_b,
        c.diferencas.len()
    );
    m += "Valores de ConfigMap aparecem como hash: dá para ver que diferem sem expor o conteúdo.\n\n";
    for (title, items) in [(format!("Só em {}", c.contexto_a), &c.so_em_a), (format!("Só em {}", c.contexto_b), &c.so_em_b)] {
        if !items.is_empty() {
            m += &format!("## {title}\n\n{}\n\n", items.iter().map(|i| format!("- `{i}`")).collect::<Vec<_>>().join("\n"));
        }
    }
    if !c.diferencas.is_empty() {
        m += &format!("## Diferenças\n\n| Recurso | Campo | {} | {} |\n|---|---|---|---|\n", c.contexto_a, c.contexto_b);
        for d in &c.diferencas {
            m += &format!("| `{}` | {} | {} | {} |\n", esc(&d.recurso), esc(&d.campo), esc(&d.a), esc(&d.b));
        }
        m += "\n";
    }
    if !c.erros.is_empty() {
        m += &format!("## Leituras que falharam\n\n{}\n", c.erros.iter().map(|e| format!("- {}", esc(e))).collect::<Vec<_>>().join("\n"));
    }
    m
}

pub fn save_compare(base: &Path, c: &Comparison, at: &str) -> Result<Saved, String> {
    let dir = base.join(DIR_NAME);
    fs::create_dir_all(&dir).map_err(|e| format!("não foi possível criar {}: {e}", dir.display()))?;
    // Um relatório por par de contextos, sempre o atual (os datados da
    // organização antiga saem).
    let name = format!("comparacao-{}-x-{}", slug(&c.contexto_a), slug(&c.contexto_b));
    for old in names_in(&dir) {
        if is_round_file(&old, &format!("{name}-"), "md") || is_round_file(&old, &format!("{name}-"), "pdf") {
            let _ = fs::remove_file(dir.join(old));
        }
    }
    let path = dir.join(format!("{name}.md"));
    fs::write(&path, compare_markdown(c, at)).map_err(|e| e.to_string())?;
    Ok(with_pdf(path, &compare_html(c, at)))
}

// --- Investigação de playbook ----------------------------------------------------

/// Limites do que o orquestrador manda (o texto vem de um modelo).
const MAX_INVESTIGATED: usize = 60;
const MAX_EVIDENCE: usize = 40;
const MAX_TEXT: usize = 20_000;

/// Um problema investigado pelos agentes de um playbook.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Investigated {
    pub severidade: String,
    pub titulo: String,
    pub recurso: String,
    /// `confirmada`, `hipótese` ou `descartada`.
    pub status: String,
    pub causa: String,
    /// Comando e o trecho da saída que prova (um item por comando).
    #[serde(default)]
    pub evidencias: Vec<String>,
    /// O que depende do recurso (VMs atrás do NSG, quem usa o banco...).
    #[serde(default)]
    pub o_que_usa: String,
    /// Quem mudou e quando (activity log, histórico do Git...).
    #[serde(default)]
    pub historico: String,
    /// O que pode quebrar ao aplicar a correção.
    #[serde(default)]
    pub risco_da_correcao: String,
    /// Comandos ou mudança no código de infraestrutura; nada foi aplicado.
    pub correcao: String,
    /// Agente que investigou.
    #[serde(default)]
    pub agente: String,
}

/// Relatório de um playbook: a investigação dos agentes mais a auditoria
/// inteira em que ela se baseou (lida do histórico, não copiada pelo modelo).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Investigation {
    /// `azure` ou `kubernetes`.
    pub alvo: String,
    /// O `contexto` que a auditoria devolveu (assinatura ou contexto).
    pub contexto: String,
    /// Visão geral para quem não vai ler tudo.
    pub resumo: String,
    #[serde(default)]
    pub achados: Vec<Investigated>,
    /// O que não foi possível verificar e por quê.
    #[serde(default)]
    pub limites: Vec<String>,
}

impl Investigation {
    fn target(&self) -> Result<Alvo, String> {
        match self.alvo.to_ascii_lowercase().as_str() {
            "azure" => Ok(Alvo::Azure),
            "kubernetes" | "k8s" => Ok(Alvo::Kubernetes),
            a => Err(format!("alvo '{a}' não existe; use azure ou kubernetes")),
        }
    }

    /// Recusa o que não cabe num relatório (em vez de cortar em silêncio).
    fn check(&self) -> Result<Alvo, String> {
        let alvo = self.target()?;
        if self.contexto.trim().is_empty() {
            return Err("contexto é obrigatório (o que a auditoria devolveu em \"contexto\")".into());
        }
        if self.achados.len() > MAX_INVESTIGATED {
            return Err(format!("no máximo {MAX_INVESTIGATED} achados investigados"));
        }
        let mut texts = vec![&self.resumo];
        texts.extend(self.limites.iter());
        for (i, a) in self.achados.iter().enumerate() {
            let n = i + 1;
            if !matches!(a.severidade.as_str(), "P0" | "P1" | "P2") {
                return Err(format!("achado {n}: severidade '{}' não existe; use P0, P1 ou P2", a.severidade));
            }
            if !matches!(a.status.as_str(), "confirmada" | "hipótese" | "hipotese" | "descartada") {
                return Err(format!("achado {n}: status '{}' não existe; use confirmada, hipótese ou descartada", a.status));
            }
            if a.evidencias.len() > MAX_EVIDENCE {
                return Err(format!("achado {n}: no máximo {MAX_EVIDENCE} evidências"));
            }
            texts.extend([&a.titulo, &a.recurso, &a.causa, &a.o_que_usa, &a.historico, &a.risco_da_correcao, &a.correcao, &a.agente]);
            texts.extend(a.evidencias.iter());
        }
        if let Some(t) = texts.iter().find(|t| t.chars().count() > MAX_TEXT) {
            return Err(format!("texto acima de {MAX_TEXT} caracteres: \"{}...\"", t.chars().take(60).collect::<String>()));
        }
        Ok(alvo)
    }
}

/// Bloco de código Markdown que não é fechado por uma crase tripla do texto.
fn fence(s: &str) -> String {
    format!("```text\n{}\n```\n\n", s.replace("```", "'''"))
}

pub fn investigation_markdown(inv: &Investigation, audit: Option<&Report>, at: &str) -> String {
    let alvo = inv.target().unwrap_or_default();
    let mut m = format!("# Investigação {}: {}\n\n", alvo.label(), inv.contexto);
    m += &format!("- **Gerado em:** {at} (UTC), pelo playbook do Colmeia, somente leitura: nada foi alterado\n");
    m += &match audit {
        Some(r) => format!("- **Auditoria de base:** rodada de {} (anexada inteira no fim)\n", r.gerado_em),
        None => "- **Auditoria de base:** nenhuma rodada completa salva para este alvo\n".to_string(),
    };
    m += &format!("- **Problemas investigados:** {}\n\n", inv.achados.len());
    m += &format!("## Visão geral\n\n{}\n\n", inv.resumo.trim());
    m += "## Problemas investigados\n\n";
    if inv.achados.is_empty() {
        m += "Nenhum problema precisou de investigação (sem P0 nem P1).\n\n";
    }
    for (i, a) in inv.achados.iter().enumerate() {
        m += &format!("### {}. [{}] {}\n\n", i + 1, a.severidade, a.titulo);
        m += &format!("- **Recurso:** `{}`\n- **Status da causa:** {}\n", a.recurso, a.status);
        if !a.agente.is_empty() {
            m += &format!("- **Investigado por:** {}\n", a.agente);
        }
        m += &format!("\n**Causa:** {}\n\n", a.causa.trim());
        for (title, text) in [("O que usa o recurso", &a.o_que_usa), ("Quem mudou e quando", &a.historico), ("O que pode quebrar ao corrigir", &a.risco_da_correcao)] {
            if !text.trim().is_empty() {
                m += &format!("**{title}:** {}\n\n", text.trim());
            }
        }
        if !a.evidencias.is_empty() {
            m += "**Evidências:**\n\n";
            for e in &a.evidencias {
                m += &fence(e.trim());
            }
        }
        m += "**Correção recomendada (não aplicada):**\n\n";
        m += &fence(a.correcao.trim());
    }
    if !inv.limites.is_empty() {
        m += "## O que não foi possível verificar\n\n";
        m += &inv.limites.iter().map(|l| format!("- {}\n", l.trim())).collect::<String>();
        m += "\n";
    }
    m += "---\n\n# Anexo: relatório completo da auditoria\n\n";
    m += &match audit {
        // Um nível abaixo: o título da auditoria vira seção do anexo.
        Some(r) => markdown(r).lines().map(|l| if l.starts_with('#') { format!("#{l}\n") } else { format!("{l}\n") }).collect::<String>(),
        None => "Nenhuma rodada completa da auditoria salva para este alvo (a última falhou ou não foi salva). Rode a auditoria de novo.\n".to_string(),
    };
    m
}

pub fn investigation_html(inv: &Investigation, audit: Option<&Report>, at: &str) -> String {
    let alvo = inv.target().unwrap_or_default();
    let env = if alvo == Alvo::Azure { "Azure" } else { audit.map(|r| r.ambiente.as_str()).unwrap_or("") };
    let mut b = format!(
        "<header><h1>Investigação {}: {} <span class=\"env env-{e}\">{e}</span></h1>\
         <div class=\"meta\">Gerado em {} (UTC) pelo playbook do Colmeia, somente leitura · {}</div></header>",
        alvo.label(),
        h(&inv.contexto),
        h(at),
        match audit {
            Some(r) => format!("auditoria de base: {} (anexada no fim)", h(&r.gerado_em)),
            None => "sem auditoria completa salva".into(),
        },
        e = h(env)
    );
    b += &format!("<h2>Visão geral</h2><p class=\"texto\">{}</p>", h(inv.resumo.trim()));
    b += &format!("<h2>Problemas investigados ({})</h2>", inv.achados.len());
    if inv.achados.is_empty() {
        b += "<p>Nenhum problema precisou de investigação (sem P0 nem P1).</p>";
    }
    for (i, a) in inv.achados.iter().enumerate() {
        let status_class = if a.status == "confirmada" { "st-ok" } else if a.status == "descartada" { "st-no" } else { "st-hip" };
        b += &format!(
            "<div class=\"inv\"><h3>{}. <span class=\"sev s-{sev}\">{sev}</span> {}</h3>\
             <div class=\"meta\"><code>{}</code> · causa <span class=\"{status_class}\">{}</span>{}</div>\
             <p class=\"texto\"><b>Causa:</b> {}</p>",
            i + 1,
            h(&a.titulo),
            h(&a.recurso),
            h(&a.status),
            if a.agente.is_empty() { String::new() } else { format!(" · {}", h(&a.agente)) },
            h(a.causa.trim()),
            sev = h(&a.severidade),
        );
        for (title, text) in [("O que usa o recurso", &a.o_que_usa), ("Quem mudou e quando", &a.historico), ("O que pode quebrar ao corrigir", &a.risco_da_correcao)] {
            if !text.trim().is_empty() {
                b += &format!("<p class=\"texto\"><b>{title}:</b> {}</p>", h(text.trim()));
            }
        }
        if !a.evidencias.is_empty() {
            b += "<p><b>Evidências:</b></p>";
            b += &a.evidencias.iter().map(|e| format!("<pre>{}</pre>", h(e.trim()))).collect::<String>();
        }
        b += &format!("<p><b>Correção recomendada (não aplicada):</b></p><pre class=\"rec\">{}</pre></div>", h(a.correcao.trim()));
    }
    if !inv.limites.is_empty() {
        b += &format!("<h2>O que não foi possível verificar</h2><ul>{}</ul>", inv.limites.iter().map(|l| format!("<li>{}</li>", h(l.trim()))).collect::<String>());
    }
    b += "<div class=\"anexo\"><h2>Anexo: relatório completo da auditoria</h2>";
    b += &match audit {
        Some(r) => audit_body(r),
        None => "<p>Nenhuma rodada completa da auditoria salva para este alvo. Rode a auditoria de novo.</p>".into(),
    };
    b += "</div>";
    page(&format!("Investigação {}", inv.contexto), &b, alvo)
}

/// Grava `investigacao-<alvo>-<contexto>.{md,pdf}` (sempre a última) e uma
/// cópia datada do `.md` em `historico/`. O nome vem do alvo e do contexto
/// (`slug`), nunca de um caminho mandado pelo modelo.
pub fn save_investigation(base: &Path, inv: &Investigation, at: &str) -> Result<Saved, String> {
    let alvo = inv.check()?;
    let dir = base.join(DIR_NAME);
    let hist = dir.join(HIST_DIR);
    fs::create_dir_all(&hist).map_err(|e| format!("não foi possível criar {}: {e}", hist.display()))?;
    let audit = previous(&dir, alvo, &inv.contexto).map(|(_, r)| r);
    let name = format!("investigacao-{}", report_name(alvo, &inv.contexto));
    let md = investigation_markdown(inv, audit.as_ref(), at);
    fs::write(hist.join(format!("{name}-{}.md", stamp(at))), &md).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{name}.md"));
    fs::write(&path, md).map_err(|e| e.to_string())?;
    Ok(with_pdf(path, &investigation_html(inv, audit.as_ref(), at)))
}

// --- HTML (base do PDF) -------------------------------------------------------

fn h(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Página A4 para impressão: sem dependência externa (fonte do sistema).
const CSS: &str = "
@page { size: A4; margin: 14mm 12mm 16mm; }
* { box-sizing: border-box; }
body { font: 10pt/1.45 'Segoe UI', 'DejaVu Sans', Arial, sans-serif; color: #1d1d1f; margin: 0; }
header { border-bottom: 3px solid #f5a524; padding-bottom: 8px; margin-bottom: 12px; }
h1 { font-size: 17pt; margin: 0 0 4px; }
h2 { font-size: 12.5pt; margin: 18px 0 6px; border-bottom: 1px solid #ddd; padding-bottom: 3px; }
.meta { color: #555; font-size: 9pt; }
.env { display: inline-block; padding: 1px 7px; border-radius: 3px; color: #fff; font-weight: 700; font-size: 8.5pt; }
.env-PROD { background: #c92a2a; } .env-HML { background: #2f9e44; } .env-DEV { background: #1971c2; } .env-Azure { background: #0b5cad; }
.warn { background: #fff4e6; border-left: 5px solid #e8590c; padding: 7px 10px; margin: 10px 0; }
.cards { display: flex; gap: 8px; margin: 10px 0 4px; }
.card { flex: 1; border: 1px solid #ddd; border-radius: 6px; padding: 7px 10px; }
.card b { font-size: 18pt; display: block; line-height: 1.1; }
.card span { color: #555; font-size: 8.5pt; }
.c-P0 { border-left: 5px solid #c92a2a; } .c-P1 { border-left: 5px solid #e8590c; } .c-P2 { border-left: 5px solid #868e96; }
table { width: 100%; border-collapse: collapse; font-size: 8.8pt; }
th { background: #f1f3f5; text-align: left; padding: 5px 6px; }
td { border-top: 1px solid #e9ecef; padding: 5px 6px; vertical-align: top; }
tr { page-break-inside: avoid; }
.sev { font-weight: 700; color: #fff; padding: 1px 6px; border-radius: 3px; }
.s-P0 { background: #c92a2a; } .s-P1 { background: #e8590c; } .s-P2 { background: #868e96; }
.rec { color: #1864ab; }
.origem { margin-top: 3px; color: #5f3dc4; font-size: 8.3pt; }
code { font: 8.3pt Consolas, 'DejaVu Sans Mono', monospace; background: #f8f9fa; padding: 0 2px; }
ul { margin: 4px 0 4px 18px; padding: 0; }
h3 { font-size: 11pt; margin: 4px 0 4px; }
.inv { border: 1px solid #dee2e6; border-radius: 6px; padding: 8px 12px; margin: 10px 0; }
.texto { white-space: pre-wrap; margin: 6px 0; }
pre { font: 8.2pt Consolas, 'DejaVu Sans Mono', monospace; background: #f8f9fa; border: 1px solid #e9ecef; padding: 6px 8px; white-space: pre-wrap; word-break: break-word; margin: 4px 0 8px; }
.st-ok { color: #2f9e44; font-weight: 700; } .st-hip { color: #e67700; font-weight: 700; } .st-no { color: #868e96; font-weight: 700; }
.anexo { page-break-before: always; }
.muted { color: #666; }
footer { margin-top: 18px; color: #888; font-size: 8pt; border-top: 1px solid #eee; padding-top: 6px; }
";

fn page(title: &str, body: &str, alvo: Alvo) -> String {
    let footer = match alvo {
        Alvo::Kubernetes => "Gerado pelo Colmeia, somente leitura: nenhum recurso do cluster foi alterado e o conteúdo de Secrets nunca é lido.",
        Alvo::Azure => "Gerado pelo Colmeia, somente leitura: só comandos list/show do az; nenhum recurso do Azure foi alterado e nenhuma chave ou senha é lida.",
    };
    format!(
        "<!doctype html><html lang=\"pt-BR\"><head><meta charset=\"utf-8\"><title>{}</title><style>{CSS}</style></head><body>{body}\
         <footer>{footer}</footer></body></html>",
        h(title)
    )
}

pub fn html(r: &Report) -> String {
    page(&format!("Auditoria {}", r.contexto), &audit_body(r), r.alvo)
}

/// Corpo da auditoria (sem a página), também anexado à investigação.
fn audit_body(r: &Report) -> String {
    let n = |k: &str| r.resumo.get(k).copied().unwrap_or(0);
    let mut b = format!(
        "<header><h1>Auditoria {}: {} <span class=\"env env-{}\">{}</span></h1>\
         <div class=\"meta\">Gerado em {} (UTC) · verificações: {}</div></header>",
        r.alvo.label(),
        h(&r.contexto),
        h(&r.ambiente),
        h(&r.ambiente),
        h(&r.gerado_em),
        h(&r.verificacoes.join(", "))
    );
    if !r.erros.is_empty() {
        b += &format!(
            "<p class=\"warn\"><b>Auditoria incompleta:</b> {} leitura(s) falharam (ver \"Leituras que falharam\"). Os números abaixo não são a situação do cluster, e esta rodada não entra na comparação.</p>",
            r.erros.len()
        );
    }
    if !r.parciais.is_empty() {
        b += &format!(
            "<p class=\"warn\"><b>Verificações parciais:</b> {} (recurso sem permissão de leitura, ver \"Limites desta rodada\"). Ficam fora da comparação com a rodada anterior.</p>",
            h(&r.parciais.join(", "))
        );
    }
    b += "<div class=\"cards\">";
    for (k, what) in [("P0", "fora do ar ou prestes a sair"), ("P1", "risco real de incidente"), ("P2", "boa prática / custo")] {
        b += &format!("<div class=\"card c-{k}\"><b>{}</b><span>{k} · {what}</span></div>", n(k));
    }
    b += "</div>";
    if let Some(d) = &r.comparacao {
        b += &format!(
            "<h2>Desde a rodada anterior ({})</h2><p>{} novo(s) · {} resolvido(s) · {} piorou(aram) · {} melhorou(aram)</p>",
            h(&d.anterior),
            d.novos.len(),
            d.resolvidos.len(),
            d.pioraram.len(),
            d.melhoraram.len()
        );
        let list = |title: &str, items: Vec<String>| -> String {
            if items.is_empty() {
                String::new()
            } else {
                format!("<p><b>{title}</b></p><ul>{}</ul>", items.iter().map(|i| format!("<li>{}</li>", h(i))).collect::<String>())
            }
        };
        b += &list("Novos", d.novos.iter().map(|f| format!("{:?} · {} · {}", f.severidade, f.titulo, f.recurso)).collect());
        b += &list("Resolvidos", d.resolvidos.iter().map(|f| format!("{:?} · {} · {}", f.severidade, f.titulo, f.recurso)).collect());
        b += &list("Pioraram", d.pioraram.iter().map(|c| format!("{} · {}: {} → {}", c.titulo, c.recurso, c.antes, c.agora)).collect());
        b += &list("Melhoraram", d.melhoraram.iter().map(|c| format!("{} · {}: {} → {}", c.titulo, c.recurso, c.antes, c.agora)).collect());
    }
    b += "<h2>Achados</h2>";
    if r.achados.is_empty() {
        b += "<p>Nenhum achado nas verificações pedidas.</p>";
    } else {
        b += "<table><tr><th>Sev.</th><th>Problema e recurso</th><th>Evidência</th><th>Recomendação</th></tr>";
        for f in &r.achados {
            let origem = f.origem.as_deref().map(|o| format!("<div class=\"origem\">Origem: {}</div>", h(o))).unwrap_or_default();
            b += &format!(
                "<tr><td><span class=\"sev s-{sev:?}\">{sev:?}</span></td><td><b>{}</b><br><code>{}</code><br><span class=\"muted\">{}</span></td><td>{}</td><td class=\"rec\">{}{origem}</td></tr>",
                h(&f.titulo),
                h(&f.recurso),
                h(&f.verificacao),
                h(&f.evidencia),
                h(&f.recomendacao),
                sev = f.severidade,
            );
        }
        b += "</table>";
    }
    if !r.observacoes.is_empty() {
        b += &format!("<h2>Limites desta rodada</h2><ul>{}</ul>", r.observacoes.iter().map(|o| format!("<li>{}</li>", h(o))).collect::<String>());
    }
    if !r.erros.is_empty() {
        b += &format!("<h2>Leituras que falharam</h2><ul>{}</ul>", r.erros.iter().map(|o| format!("<li>{}</li>", h(o))).collect::<String>());
    }
    b
}

pub fn compare_html(c: &Comparison, at: &str) -> String {
    let mut b = format!(
        "<header><h1>Comparação: {} × {}</h1><div class=\"meta\">Gerado em {} (UTC) · {} só em {} · {} só em {} · {} diferença(s)</div></header>\
         <p class=\"muted\">Valores de ConfigMap aparecem como hash: dá para ver que diferem sem expor o conteúdo.</p>",
        h(&c.contexto_a),
        h(&c.contexto_b),
        h(at),
        c.so_em_a.len(),
        h(&c.contexto_a),
        c.so_em_b.len(),
        h(&c.contexto_b),
        c.diferencas.len()
    );
    for (title, items) in [(format!("Só em {}", c.contexto_a), &c.so_em_a), (format!("Só em {}", c.contexto_b), &c.so_em_b)] {
        if !items.is_empty() {
            b += &format!("<h2>{}</h2><ul>{}</ul>", h(&title), items.iter().map(|i| format!("<li><code>{}</code></li>", h(i))).collect::<String>());
        }
    }
    if !c.diferencas.is_empty() {
        b += &format!("<h2>Diferenças</h2><table><tr><th>Recurso</th><th>Campo</th><th>{}</th><th>{}</th></tr>", h(&c.contexto_a), h(&c.contexto_b));
        for d in &c.diferencas {
            b += &format!("<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td></tr>", h(&d.recurso), h(&d.campo), h(&d.a), h(&d.b));
        }
        b += "</table>";
    }
    if !c.erros.is_empty() {
        b += &format!("<h2>Leituras que falharam</h2><ul>{}</ul>", c.erros.iter().map(|e| format!("<li>{}</li>", h(e))).collect::<String>());
    }
    page(&format!("Comparação {} x {}", c.contexto_a, c.contexto_b), &b, Alvo::Kubernetes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k8s::Severity;

    fn f(sev: Severity, titulo: &str, recurso: &str) -> Finding {
        Finding {
            severidade: sev,
            verificacao: "pods".into(),
            regra: format!("pods.{}", titulo.to_lowercase()),
            titulo: titulo.into(),
            recurso: recurso.into(),
            evidencia: "e | com barra".into(),
            recomendacao: "r".into(),
            origem: None,
        }
    }

    fn report(at: &str, achados: Vec<Finding>) -> Report {
        Report {
            alvo: Alvo::Kubernetes,
            contexto: "aks-hml".into(),
            ambiente: "HML".into(),
            gerado_em: at.into(),
            verificacoes: vec!["pods".into()],
            resumo: BTreeMap::new(),
            achados,
            observacoes: vec![],
            erros: vec![],
            parciais: vec![],
            comparacao: None,
        }
    }

    #[test]
    fn compara_rodadas_novos_resolvidos_pioraram() {
        let prev = report("2026-10-09T00:00:00Z", vec![f(Severity::P2, "A", "Pod x/a"), f(Severity::P2, "B", "Pod x/b"), f(Severity::P1, "C", "Pod x/c")]);
        let cur = report("2026-10-16T00:00:00Z", vec![f(Severity::P0, "A", "Pod x/a"), f(Severity::P2, "C", "Pod x/c"), f(Severity::P1, "D", "Pod x/d")]);
        let d = diff(&prev, "ant.json", &cur);
        assert_eq!(d.novos.iter().map(|f| f.titulo.as_str()).collect::<Vec<_>>(), ["D"]);
        assert_eq!(d.resolvidos.iter().map(|f| f.titulo.as_str()).collect::<Vec<_>>(), ["B"]);
        assert_eq!(d.pioraram, [Change { recurso: "Pod x/a".into(), titulo: "A".into(), antes: "P2".into(), agora: "P0".into() }]);
        assert_eq!(d.melhoraram.len(), 1);
    }

    #[test]
    fn grava_e_a_rodada_seguinte_acha_a_anterior_do_mesmo_contexto() {
        let base = std::env::temp_dir().join(format!("colmeia-rel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let mut r1 = report("2026-10-09T10:00:00Z", vec![f(Severity::P1, "A", "Pod x/a")]);
        let saved1 = save(&base, &mut r1).unwrap();
        let md1 = saved1.md.clone();
        assert_eq!(md1, base.join("colmeia-relatorios").join("k8s-aks-hml.md"));
        assert!(r1.comparacao.is_none());
        let text1 = fs::read_to_string(&md1).unwrap();
        assert!(text1.contains("e \\| com barra"), "barra escapada na tabela: {text1}");
        // Outro contexto com prefixo parecido não conta como rodada anterior.
        let mut other = report("2026-10-12T10:00:00Z", vec![]);
        other.contexto = "aks-hml-2".into();
        save(&base, &mut other).unwrap();
        let mut r2 = report("2026-10-16T10:00:00Z", vec![]);
        let md2 = save(&base, &mut r2).unwrap().md;
        let d = r2.comparacao.as_ref().unwrap();
        assert_eq!(d.arquivo_anterior, "historico/k8s-aks-hml-20261009-100000.json");
        assert_eq!(d.resolvidos.len(), 1);
        // Mesmo arquivo, sobrescrito com a rodada atual.
        assert_eq!(md2, md1);
        let text = fs::read_to_string(md2).unwrap();
        assert!(text.contains("## Desde a rodada anterior (2026-10-09T10:00:00Z)"), "{text}");
        assert!(text.contains("Nenhum achado"), "{text}");
        // Na pasta: um .md (e .pdf) por cluster; as rodadas só no histórico.
        let dir = base.join("colmeia-relatorios");
        let mut top: Vec<String> = names_in(&dir).into_iter().filter(|n| n.ends_with(".md")).collect();
        top.sort();
        assert_eq!(top, ["k8s-aks-hml-2.md", "k8s-aks-hml.md"]);
        assert_eq!(names_in(&dir.join(HIST_DIR)).len(), 3);
        // PDF ao lado do .md (ou o motivo de não ter).
        match (&saved1.pdf, crate::pdf::browser()) {
            (Some(p), _) => assert!(fs::read(p).unwrap().starts_with(b"%PDF")),
            (None, None) => assert!(saved1.aviso_pdf.as_deref().unwrap().contains("PDF não gerado")),
            (None, Some(b)) => panic!("havia navegador ({b:?}) e o PDF não saiu: {:?}", saved1.aviso_pdf),
        }
        let _ = fs::remove_dir_all(&base);
    }

    fn investigated(sev: &str, status: &str) -> Investigated {
        Investigated {
            severidade: sev.into(),
            titulo: "NSG aberto".into(),
            recurso: "NSG rg/nsg".into(),
            status: status.into(),
            causa: "regra Allow com origem *".into(),
            evidencias: vec!["az network nsg rule list ...\nAllow-X 5432 *".into(), "saída com ``` e <script>".into()],
            o_que_usa: "vm-a, vm-b".into(),
            historico: "criada em 2025-10-10 por alguém".into(),
            risco_da_correcao: "quem acessa por fora perde acesso".into(),
            correcao: "az network nsg rule update ... --source-address-prefixes 10.0.0.0/8".into(),
            agente: "agente-1".into(),
        }
    }

    fn investigation(achados: Vec<Investigated>) -> Investigation {
        Investigation { alvo: "kubernetes".into(), contexto: "aks-hml".into(), resumo: "dois problemas".into(), achados, limites: vec!["sem log".into()] }
    }

    #[test]
    fn investigacao_completa_anexa_a_auditoria_inteira_do_historico() {
        let base = std::env::temp_dir().join(format!("colmeia-rel-inv-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        // Auditoria de base salva, com um P1 e um P2: os dois vão no anexo.
        let mut r = report("2026-10-17T10:00:00Z", vec![f(Severity::P1, "A", "Pod x/a"), f(Severity::P2, "B", "Pod x/b")]);
        save(&base, &mut r).unwrap();
        let inv = investigation(vec![investigated("P1", "confirmada")]);
        let saved = save_investigation(&base, &inv, "2026-10-17T11:00:00Z").unwrap();
        assert_eq!(saved.md, base.join("colmeia-relatorios").join("investigacao-k8s-aks-hml.md"));
        let md = fs::read_to_string(&saved.md).unwrap();
        for trecho in [
            "# Investigação Kubernetes: aks-hml",
            "rodada de 2026-10-17T10:00:00Z",
            "### 1. [P1] NSG aberto",
            "**Status da causa:** confirmada",
            "**O que usa o recurso:** vm-a, vm-b",
            "**Quem mudou e quando:**",
            "**O que pode quebrar ao corrigir:**",
            "Allow-X 5432 *",
            "**Correção recomendada (não aplicada):**",
            "## O que não foi possível verificar",
            "# Anexo: relatório completo da auditoria",
            "## Auditoria Kubernetes: aks-hml (HML)",
            "| P2 | pods | B |",
        ] {
            assert!(md.contains(trecho), "falta {trecho:?} em:\n{md}");
        }
        // Crase tripla do texto não fecha o bloco de código.
        assert!(md.contains("saída com ''' e <script>"), "{md}");
        // Cópia datada no histórico.
        assert!(base.join("colmeia-relatorios/historico/investigacao-k8s-aks-hml-20261017-110000.md").is_file());
        let html = investigation_html(&inv, Some(&r), "x");
        assert!(html.contains("&lt;script&gt;") && !html.contains("<script>"), "HTML escapado");
        assert!(html.contains("Anexo: relatório completo da auditoria") && html.contains("st-ok"));
        if let Some(p) = &saved.pdf {
            assert!(fs::read(p).unwrap().starts_with(b"%PDF"));
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn investigacao_sem_auditoria_salva_avisa_e_campos_invalidos_sao_recusados() {
        let md = investigation_markdown(&investigation(vec![]), None, "x");
        assert!(md.contains("Nenhum problema precisou de investigação") && md.contains("Nenhuma rodada completa da auditoria salva"), "{md}");
        let erro = |inv: Investigation| inv.check().unwrap_err();
        assert!(erro(investigation(vec![investigated("P9", "confirmada")])).contains("severidade 'P9'"));
        assert!(erro(investigation(vec![investigated("P1", "talvez")])).contains("status 'talvez'"));
        let mut i = investigation(vec![]);
        i.alvo = "gcp".into();
        assert!(erro(i).contains("alvo 'gcp'"));
        let mut i = investigation(vec![]);
        i.contexto = " ".into();
        assert!(erro(i).contains("contexto é obrigatório"));
        let mut i = investigation(vec![investigated("P1", "hipótese")]);
        i.achados[0].causa = "x".repeat(MAX_TEXT + 1);
        assert!(erro(i).contains("acima de"));
        assert!(investigation(vec![investigated("P0", "descartada")]).check().is_ok());
        // Nome do arquivo vem do slug, nunca de um caminho.
        let mut i = investigation(vec![]);
        i.contexto = "../../etc".into();
        let base = std::env::temp_dir().join(format!("colmeia-rel-inv2-{}", std::process::id()));
        let saved = save_investigation(&base, &i, "2026-10-17T11:00:00Z").unwrap();
        assert!(saved.md.starts_with(base.join("colmeia-relatorios")), "{:?}", saved.md);
        let _ = fs::remove_dir_all(&base);
    }

    /// Token vencido (caso real, 2026-10-16): nada foi lido. A rodada não pode
    /// virar a "anterior", senão tudo sairia como resolvido e depois como novo.
    #[test]
    fn rodada_com_leitura_que_falhou_nao_entra_no_historico() {
        let base = std::env::temp_dir().join(format!("colmeia-rel-inc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let mut r1 = report("2026-10-09T10:00:00Z", vec![f(Severity::P1, "A", "Pod x/a")]);
        save(&base, &mut r1).unwrap();
        let mut falha = report("2026-10-12T10:00:00Z", vec![]);
        falha.erros = vec!["pods: the server has asked for the client to provide credentials".into()];
        let md = save(&base, &mut falha).unwrap().md;
        assert!(falha.comparacao.is_none(), "rodada incompleta não é comparada");
        let text = fs::read_to_string(&md).unwrap();
        assert!(text.contains("**Auditoria incompleta:** 1 leitura(s)"), "{text}");
        assert!(html(&falha).contains("Auditoria incompleta:"));
        assert_eq!(names_in(&base.join("colmeia-relatorios").join(HIST_DIR)).len(), 1);
        // A rodada completa seguinte compara com a de 09/10, não com a vazia.
        let mut r3 = report("2026-10-16T10:00:00Z", vec![f(Severity::P1, "A", "Pod x/a")]);
        save(&base, &mut r3).unwrap();
        let d = r3.comparacao.as_ref().unwrap();
        assert_eq!(d.arquivo_anterior, "historico/k8s-aks-hml-20261009-100000.json");
        assert!(d.novos.is_empty() && d.resolvidos.is_empty());
        let _ = fs::remove_dir_all(&base);
    }

    /// Pasta na organização antiga (um .md/.pdf/.json datado por rodada,
    /// como a do HML em 2026-10-16): a próxima rodada deixa um relatório só.
    #[test]
    fn organizacao_antiga_e_migrada_e_a_comparacao_continua() {
        let base = std::env::temp_dir().join(format!("colmeia-rel-mig-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dir = base.join("colmeia-relatorios");
        fs::create_dir_all(&dir).unwrap();
        let old = report("2026-10-16T18:56:02Z", vec![f(Severity::P1, "A", "Pod x/a")]);
        for (name, body) in [
            ("k8s-aks-hml-20261016-185602.json", serde_json::to_vec(&old).unwrap()),
            ("k8s-aks-hml-20261016-185602.md", b"velho".to_vec()),
            ("k8s-aks-hml-20261016-185602.pdf", b"%PDF velho".to_vec()),
            ("k8s-aks-hml-2-20261016-185602.md", b"outro contexto".to_vec()),
            ("anotacoes.md", b"do usuario".to_vec()),
        ] {
            fs::write(dir.join(name), body).unwrap();
        }
        let mut r = report("2026-10-16T19:44:06Z", vec![]);
        save(&base, &mut r).unwrap();
        assert_eq!(r.comparacao.as_ref().unwrap().arquivo_anterior, "historico/k8s-aks-hml-20261016-185602.json");
        let mut top = names_in(&dir);
        top.sort();
        assert!(top.contains(&"k8s-aks-hml.md".to_string()), "{top:?}");
        assert!(!top.iter().any(|n| n.starts_with("k8s-aks-hml-2026")), "datados do contexto saíram: {top:?}");
        assert!(top.contains(&"k8s-aks-hml-2-20261016-185602.md".to_string()), "outro contexto intocado");
        assert!(top.contains(&"anotacoes.md".to_string()), "arquivo do usuário intocado");
        assert!(dir.join(HIST_DIR).join("k8s-aks-hml-20261016-185602.json").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn html_escapa_conteudo_do_cluster_e_mostra_origem() {
        let mut f1 = f(Severity::P1, "Credencial <script>", "Pod x/<a>");
        f1.origem = Some("Argo CD `app`: repo".into());
        let page = html(&report("2026-10-16T00:00:00Z", vec![f1]));
        assert!(page.contains("Credencial &lt;script&gt;") && !page.contains("<script>"), "texto do cluster não vira HTML");
        assert!(page.contains("Origem: Argo CD `app`: repo"));
        assert!(page.contains("class=\"env env-HML\""));
        assert!(page.contains("@page { size: A4"));
    }

    /// Pendência do F11: mudar o texto do título virava "resolvido + novo".
    #[test]
    fn titulo_reescrito_com_a_mesma_regra_nao_vira_resolvido_mais_novo() {
        let prev = report("2026-10-09T00:00:00Z", vec![f(Severity::P1, "A", "Pod x/a")]);
        let mut renamed = f(Severity::P0, "A com texto novo", "Pod x/a");
        renamed.regra = prev.achados[0].regra.clone();
        let d = diff(&prev, "ant.json", &report("2026-10-16T00:00:00Z", vec![renamed]));
        assert!(d.novos.is_empty() && d.resolvidos.is_empty(), "{d:?}");
        assert_eq!(d.pioraram.len(), 1, "a mudança de severidade continua aparecendo");
    }

    /// Rodada gravada antes da `regra` (JSON sem o campo): compara pela
    /// identidade antiga, sem "resolvido + novo" em massa na transição.
    #[test]
    fn rodada_antiga_sem_regra_compara_pela_identidade_antiga() {
        let mut old = f(Severity::P1, "A", "Pod x/a");
        old.regra.clear();
        let json = serde_json::to_string(&report("2026-10-09T00:00:00Z", vec![old])).unwrap().replace(",\"regra\":\"\"", "");
        assert!(!json.contains("regra"), "{json}");
        let prev: Report = serde_json::from_str(&json).unwrap();
        let d = diff(&prev, "ant.json", &report("2026-10-16T00:00:00Z", vec![f(Severity::P1, "A", "Pod x/a"), f(Severity::P2, "B", "Pod x/b")]));
        assert_eq!(d.novos.iter().map(|f| f.titulo.as_str()).collect::<Vec<_>>(), ["B"]);
        assert!(d.resolvidos.is_empty(), "{d:?}");
    }

    #[test]
    fn verificacao_parcial_fica_fora_da_comparacao() {
        let mut rb = f(Severity::P1, "cluster-admin", "ClusterRoleBinding x");
        rb.verificacao = "rbac".into();
        rb.regra = "rbac.cluster-admin".into();
        let prev = report("2026-10-09T00:00:00Z", vec![rb, f(Severity::P1, "A", "Pod x/a")]);
        let mut cur = report("2026-10-16T00:00:00Z", vec![]);
        cur.parciais = vec!["rbac".into()];
        let d = diff(&prev, "ant.json", &cur);
        assert_eq!(d.resolvidos.iter().map(|f| f.titulo.as_str()).collect::<Vec<_>>(), ["A"], "rbac não lido não é resolvido");
        let md = markdown(&cur);
        assert!(md.contains("**Verificações parciais:** rbac"), "{md}");
        assert!(html(&cur).contains("Verificações parciais:</b> rbac"));
    }

    #[test]
    fn slug_e_carimbo() {
        assert_eq!(slug("arn:aws:eks:us-east-1:123:cluster/Prod"), "arn-aws-eks-us-east-1-123-cluster-prod");
        assert_eq!(stamp("2026-10-16T13:05:09Z"), "20261016-130509");
    }
}
