//! `colmeia auditar` e `colmeia comparar`: a auditoria de Kubernetes pela
//! linha de comando, sem abrir janela, para agendar (Agendador de Tarefas,
//! cron) ou rodar num pipeline.
//!
//! Código de saída pela gravidade, para quem agenda decidir se avisa:
//! 0 = nada P0/P1 (ou sem diferenças), 1 = há P1 (ou diferenças),
//! 2 = há P0, 3 = erro (argumento inválido, kubectl, contexto inexistente,
//! ou alguma leitura falhou: auditoria incompleta não pode dizer "tudo bem").

use std::path::PathBuf;

use crate::k8s::{self, Report, Severity};
use crate::{policy, report};

pub const ERROR: i32 = 3;

const HELP: &str = "\
Colmeia: auditoria de Kubernetes somente leitura

  colmeia auditar --contexto <ctx> [--pasta <dir>] [--verificacoes a,b] [--incluir-sistema] [--sem-salvar]
  colmeia comparar <ctx-a> <ctx-b> [--pasta <dir>] [--namespaces a,b] [--sem-salvar]

  --pasta        onde criar colmeia-relatorios/ (padrão: pasta atual)
  --verificacoes pods, recursos, seguranca, rede, disponibilidade, certificados,
                 eventos, armazenamento, escala, jobs (padrão: todas)

Código de saída: 0 sem P0/P1 · 1 há P1 · 2 há P0 · 3 erro ou leitura que
falhou (ex.: token vencido) · (comparar: 0 iguais · 1 há diferenças · 3 erro)

No Windows, use `colmeia-cli` (instalado ao lado do colmeia.exe): o
colmeia.exe é um app de janela, e o terminal não espera por ele.";

#[derive(Debug, PartialEq)]
pub enum Command {
    Audit { context: String, dir: PathBuf, checks: Vec<String>, include_system: bool, save: bool },
    Compare { a: String, b: String, dir: PathBuf, namespaces: Vec<String>, save: bool },
    Help,
}

fn list(v: &str) -> Vec<String> {
    v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// Lê os argumentos depois do nome do subcomando.
pub fn parse(sub: &str, args: &[String], cwd: PathBuf) -> Result<Command, String> {
    let mut positional = Vec::new();
    let (mut context, mut dir, mut checks, mut namespaces) = (None, cwd, None, Vec::new());
    let (mut include_system, mut save) = (false, true);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} precisa de um valor"));
        match a.as_str() {
            "-h" | "--help" | "--ajuda" => return Ok(Command::Help),
            "--contexto" | "--context" => context = Some(value(a)?),
            "--pasta" => dir = PathBuf::from(value(a)?),
            "--verificacoes" => checks = Some(list(&value(a)?)),
            "--namespaces" => namespaces = list(&value(a)?),
            "--incluir-sistema" => include_system = true,
            "--sem-salvar" => save = false,
            o if o.starts_with('-') => return Err(format!("opção desconhecida: {o}")),
            p => positional.push(p.to_string()),
        }
    }
    match sub {
        "auditar" => {
            let context = context.or_else(|| positional.first().cloned()).ok_or("informe o contexto: --contexto <nome>")?;
            let checks = match checks {
                Some(c) => k8s::parse_checks(&serde_json::json!(c))?,
                None => k8s::parse_checks(&serde_json::Value::Null)?,
            };
            Ok(Command::Audit { context, dir, checks, include_system, save })
        }
        "comparar" => match positional.as_slice() {
            [a, b] => Ok(Command::Compare { a: a.clone(), b: b.clone(), dir, namespaces, save }),
            _ => Err("informe os dois contextos: colmeia comparar <ctx-a> <ctx-b>".into()),
        },
        other => Err(format!("subcomando desconhecido: {other}")),
    }
}

pub fn exit_code(r: &Report) -> i32 {
    // Leitura que falhou (token vencido, Forbidden) some dos achados: sem isto,
    // um cluster que não foi lido sairia como 0, "nada a avisar".
    if !r.erros.is_empty() {
        return ERROR;
    }
    let worst = r.achados.iter().map(|f| f.severidade).min();
    match worst {
        Some(Severity::P0) => 2,
        Some(Severity::P1) => 1,
        _ => 0,
    }
}

/// Resumo curto para o terminal ou o log do agendador.
pub fn summary(r: &Report, saved: Option<&report::Saved>) -> String {
    let n = |k: &str| r.resumo.get(k).copied().unwrap_or(0);
    let mut out = format!("Auditoria de {} ({}) em {}: {} P0 · {} P1 · {} P2\n", r.contexto, r.ambiente, r.gerado_em, n("P0"), n("P1"), n("P2"));
    if !r.erros.is_empty() {
        out += &format!("AUDITORIA INCOMPLETA: {} leitura(s) falharam (abaixo); os números acima não são a situação do cluster\n", r.erros.len());
    }
    for f in r.achados.iter().filter(|f| f.severidade != Severity::P2) {
        out += &format!("  {:?}  {} · {}\n", f.severidade, f.titulo, f.recurso);
        if let Some(o) = &f.origem {
            out += &format!("       origem: {o}\n");
        }
    }
    if let Some(d) = &r.comparacao {
        out += &format!(
            "Desde {}: {} novo(s), {} resolvido(s), {} piorou(aram)\n",
            d.anterior,
            d.novos.len(),
            d.resolvidos.len(),
            d.pioraram.len()
        );
    }
    for e in &r.erros {
        out += &format!("  leitura falhou: {e}\n");
    }
    if let Some(s) = saved {
        out += &format!("Relatório: {}\n", s.md.display());
        match (&s.pdf, &s.aviso_pdf) {
            (Some(p), _) => out += &format!("PDF: {}\n", p.display()),
            (None, Some(a)) => out += &format!("{a}\n"),
            _ => {}
        }
    }
    out
}

pub fn run(sub: &str, args: &[String]) -> i32 {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cmd = match parse(sub, args, cwd) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("colmeia {sub}: {e}\n\n{HELP}");
            return ERROR;
        }
    };
    match execute(cmd) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("colmeia {sub}: {e}");
            ERROR
        }
    }
}

fn execute(cmd: Command) -> Result<i32, String> {
    match cmd {
        Command::Help => {
            println!("{HELP}");
            Ok(0)
        }
        Command::Audit { context, dir, checks, include_system, save } => {
            let env = policy::env_of(&context, &policy::load_environments());
            let opts = k8s::Options { include_system, now: crate::session::now() };
            let mut r = k8s::audit(&context, env.label(), &checks, opts)?;
            let saved = if save { Some(report::save(&dir, &mut r)?) } else { None };
            print!("{}", summary(&r, saved.as_ref()));
            Ok(exit_code(&r))
        }
        Command::Compare { a, b, dir, namespaces, save } => {
            let c = k8s::compare(&a, &b, &namespaces)?;
            let at = crate::auditlog::iso(crate::session::now());
            println!(
                "Comparação {a} × {b}: {} só em {a}, {} só em {b}, {} diferença(s)",
                c.so_em_a.len(),
                c.so_em_b.len(),
                c.diferencas.len()
            );
            if save {
                let s = report::save_compare(&dir, &c, &at)?;
                println!("Relatório: {}", s.md.display());
                match (&s.pdf, &s.aviso_pdf) {
                    (Some(p), _) => println!("PDF: {}", p.display()),
                    (None, Some(a)) => println!("{a}"),
                    _ => {}
                }
            }
            let differs = !(c.so_em_a.is_empty() && c.so_em_b.is_empty() && c.diferencas.is_empty());
            Ok(i32::from(differs))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k8s::Finding;
    use std::collections::BTreeMap;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn le_os_argumentos_de_auditar_e_comparar() {
        let c = parse("auditar", &args(&["--contexto", "aks-hml", "--pasta", "rel", "--verificacoes", "pods, rede", "--sem-salvar"]), "/x".into()).unwrap();
        assert_eq!(
            c,
            Command::Audit { context: "aks-hml".into(), dir: "rel".into(), checks: vec!["pods".into(), "rede".into()], include_system: false, save: false }
        );
        let Command::Audit { checks, dir, .. } = parse("auditar", &args(&["aks-hml"]), "/x".into()).unwrap() else { panic!() };
        assert_eq!((checks.len(), dir), (k8s::CHECKS.len(), PathBuf::from("/x")));
        let c = parse("comparar", &args(&["prod", "hml", "--namespaces", "app,db"]), "/x".into()).unwrap();
        assert_eq!(c, Command::Compare { a: "prod".into(), b: "hml".into(), dir: "/x".into(), namespaces: vec!["app".into(), "db".into()], save: true });
        assert_eq!(parse("auditar", &args(&["--help"]), "/x".into()).unwrap(), Command::Help);
    }

    #[test]
    fn argumentos_errados_explicam_o_problema() {
        assert!(parse("auditar", &[], "/x".into()).unwrap_err().contains("--contexto"));
        assert!(parse("auditar", &args(&["--contexto"]), "/x".into()).unwrap_err().contains("precisa de um valor"));
        assert!(parse("auditar", &args(&["c", "--verificacoes", "secrets"]), "/x".into()).unwrap_err().contains("não existe"));
        assert!(parse("auditar", &args(&["c", "--apagar"]), "/x".into()).unwrap_err().contains("opção desconhecida"));
        assert!(parse("comparar", &args(&["so-um"]), "/x".into()).unwrap_err().contains("dois contextos"));
    }

    #[test]
    fn codigo_de_saida_pela_pior_severidade() {
        let f = |s| Finding { severidade: s, verificacao: "pods".into(), titulo: "t".into(), recurso: "r".into(), evidencia: "e".into(), recomendacao: "x".into(), origem: None };
        let r = |achados: Vec<Finding>| Report {
            contexto: "c".into(),
            ambiente: "DEV".into(),
            gerado_em: "2026-10-16T00:00:00Z".into(),
            verificacoes: vec![],
            resumo: BTreeMap::new(),
            achados,
            observacoes: vec![],
            erros: vec![],
            comparacao: None,
        };
        assert_eq!(exit_code(&r(vec![])), 0);
        assert_eq!(exit_code(&r(vec![f(Severity::P2)])), 0);
        assert_eq!(exit_code(&r(vec![f(Severity::P2), f(Severity::P1)])), 1);
        assert_eq!(exit_code(&r(vec![f(Severity::P1), f(Severity::P0)])), 2);
        let text = summary(&r(vec![f(Severity::P1), f(Severity::P2)]), None);
        assert!(text.contains("P1  t · r") && !text.contains("P2  t"), "{text}");
    }

    #[test]
    fn leitura_que_falhou_sai_como_erro_mesmo_sem_achados() {
        // Caso real (2026-10-16): token vencido → nenhuma leitura → 0 achados.
        let mut r = Report {
            contexto: "c".into(),
            ambiente: "HML".into(),
            gerado_em: "2026-10-16T00:00:00Z".into(),
            verificacoes: vec![],
            resumo: BTreeMap::new(),
            achados: vec![],
            observacoes: vec![],
            erros: vec!["kubectl get pods: the server has asked for the client to provide credentials".into()],
            comparacao: None,
        };
        assert_eq!(exit_code(&r), ERROR);
        assert!(summary(&r, None).contains("AUDITORIA INCOMPLETA: 1 leitura(s)"));
        r.erros.clear();
        assert_eq!(exit_code(&r), 0);
        assert!(!summary(&r, None).contains("INCOMPLETA"));
    }
}
