//! Relatório da auditoria: Markdown para ler, JSON para a próxima rodada
//! comparar ("o que mudou desde a auditoria passada").
//!
//! Gravado em `<pasta>/colmeia-relatorios/k8s-<contexto>-<AAAAMMDD-HHMMSS>.{md,json}`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::k8s::{Comparison, Finding, Report};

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
    let p: BTreeMap<String, &Finding> = prev.achados.iter().map(|f| (f.key(), f)).collect();
    let c: BTreeMap<String, &Finding> = cur.achados.iter().map(|f| (f.key(), f)).collect();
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

/// Relatório JSON mais recente do mesmo contexto, se houver.
pub fn previous(dir: &Path, context: &str) -> Option<(PathBuf, Report)> {
    let prefix = format!("k8s-{}-", slug(context));
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            // O resto tem de ser exatamente o carimbo `AAAAMMDD-HHMMSS.json`:
            // o contexto "aks-hml" não pode pegar os relatórios do "aks-hml-2".
            n.strip_prefix(&prefix).is_some_and(|rest| {
                let b = rest.as_bytes();
                rest.len() == 20
                    && rest.ends_with(".json")
                    && b[8] == b'-'
                    && b[..8].iter().chain(&b[9..15]).all(u8::is_ascii_digit)
            })
        })
        .collect();
    files.sort();
    let last = files.pop()?;
    let r: Report = serde_json::from_slice(&fs::read(&last).ok()?).ok()?;
    Some((last, r))
}

/// Compara com a rodada anterior e grava `.md` e `.json`. Devolve o
/// caminho do `.md`.
pub fn save(base: &Path, report: &mut Report) -> Result<PathBuf, String> {
    let dir = base.join(DIR_NAME);
    fs::create_dir_all(&dir).map_err(|e| format!("não foi possível criar {}: {e}", dir.display()))?;
    if let Some((file, prev)) = previous(&dir, &report.contexto) {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        report.comparacao = Some(diff(&prev, &name, report));
    }
    let name = format!("k8s-{}-{}", slug(&report.contexto), stamp(&report.gerado_em));
    let json = serde_json::to_vec_pretty(report).map_err(|e| e.to_string())?;
    let md_path = dir.join(format!("{name}.md"));
    fs::write(dir.join(format!("{name}.json")), json).map_err(|e| e.to_string())?;
    fs::write(&md_path, markdown(report)).map_err(|e| e.to_string())?;
    Ok(md_path)
}

fn esc(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

pub fn markdown(r: &Report) -> String {
    let mut m = String::new();
    m += &format!("# Auditoria Kubernetes: {} ({})\n\n", r.contexto, r.ambiente);
    m += &format!("- **Gerado em:** {} (UTC), pelo Colmeia, somente leitura\n", r.gerado_em);
    m += &format!("- **Verificações:** {}\n", r.verificacoes.join(", "));
    m += &format!(
        "- **Achados:** {} P0 · {} P1 · {} P2\n\n",
        r.resumo.get("P0").unwrap_or(&0),
        r.resumo.get("P1").unwrap_or(&0),
        r.resumo.get("P2").unwrap_or(&0)
    );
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
            m += &format!(
                "| {:?} | {} | {} | `{}` | {} | {} |\n",
                f.severidade,
                f.verificacao,
                esc(&f.titulo),
                esc(&f.recurso),
                esc(&f.evidencia),
                esc(&f.recomendacao)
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

pub fn save_compare(base: &Path, c: &Comparison, at: &str) -> Result<PathBuf, String> {
    let dir = base.join(DIR_NAME);
    fs::create_dir_all(&dir).map_err(|e| format!("não foi possível criar {}: {e}", dir.display()))?;
    let path = dir.join(format!("comparacao-{}-x-{}-{}.md", slug(&c.contexto_a), slug(&c.contexto_b), stamp(at)));
    fs::write(&path, compare_markdown(c, at)).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k8s::Severity;

    fn f(sev: Severity, titulo: &str, recurso: &str) -> Finding {
        Finding {
            severidade: sev,
            verificacao: "pods".into(),
            titulo: titulo.into(),
            recurso: recurso.into(),
            evidencia: "e | com barra".into(),
            recomendacao: "r".into(),
        }
    }

    fn report(at: &str, achados: Vec<Finding>) -> Report {
        Report {
            contexto: "aks-hml".into(),
            ambiente: "HML".into(),
            gerado_em: at.into(),
            verificacoes: vec!["pods".into()],
            resumo: BTreeMap::new(),
            achados,
            observacoes: vec![],
            erros: vec![],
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
        let md1 = save(&base, &mut r1).unwrap();
        assert!(md1.ends_with("colmeia-relatorios/k8s-aks-hml-20261009-100000.md") || md1.ends_with("colmeia-relatorios\\k8s-aks-hml-20261009-100000.md"), "{md1:?}");
        assert!(r1.comparacao.is_none());
        // Outro contexto com prefixo parecido não conta como rodada anterior.
        let mut other = report("2026-10-12T10:00:00Z", vec![]);
        other.contexto = "aks-hml-2".into();
        save(&base, &mut other).unwrap();
        let mut r2 = report("2026-10-16T10:00:00Z", vec![]);
        let md2 = save(&base, &mut r2).unwrap();
        let d = r2.comparacao.as_ref().unwrap();
        assert_eq!(d.arquivo_anterior, "k8s-aks-hml-20261009-100000.json");
        assert_eq!(d.resolvidos.len(), 1);
        let text = fs::read_to_string(md2).unwrap();
        assert!(text.contains("## Desde a rodada anterior (2026-10-09T10:00:00Z)"), "{text}");
        assert!(text.contains("Nenhum achado"), "{text}");
        let text1 = fs::read_to_string(md1).unwrap();
        assert!(text1.contains("e \\| com barra"), "barra escapada na tabela: {text1}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn slug_e_carimbo() {
        assert_eq!(slug("arn:aws:eks:us-east-1:123:cluster/Prod"), "arn-aws-eks-us-east-1-123-cluster-prod");
        assert_eq!(stamp("2026-10-16T13:05:09Z"), "20261016-130509");
    }
}
