//! `colmeia auditar`, `auditar-azure` e `comparar`: as auditorias pela
//! linha de comando, sem abrir janela, para agendar (Agendador de Tarefas,
//! cron) ou rodar num pipeline, com aviso opcional por Teams ou e-mail.
//!
//! Código de saída pela gravidade, para quem agenda decidir se avisa:
//! 0 = nada P0/P1 (ou sem diferenças), 1 = há P1 (ou diferenças),
//! 2 = há P0, 3 = erro (argumento inválido, kubectl/az, contexto inexistente,
//! alguma leitura falhou: auditoria incompleta não pode dizer "tudo bem";
//! ou o aviso pedido não saiu: alerta que falha calado é o pior caso).

use std::path::PathBuf;

use crate::avisos::{self, Canal, Quando};
use crate::k8s::{self, Report, Severity};
use crate::{azure, policy, report};

pub const ERROR: i32 = 3;

const HELP: &str = "\
Colmeia: auditoria somente leitura de Kubernetes e Azure

  colmeia auditar --contexto <ctx> [--pasta <dir>] [--verificacoes a,b] [--incluir-sistema] [--sem-salvar] [aviso]
  colmeia auditar-azure [--assinatura <id|nome>] [--pasta <dir>] [--verificacoes a,b] [--sem-salvar] [aviso]
  colmeia comparar <ctx-a> <ctx-b> [--pasta <dir>] [--namespaces a,b] [--sem-salvar]
  colmeia azure-leitura [status | login [-- <opções do az login>] | sair]
                 login do Azure só leitura, separado do seu: a auditoria e os
                 agentes do Azure passam a usá-lo, e o status confere os papéis

  --pasta        onde criar colmeia-relatorios/ (padrão: pasta atual)
  --verificacoes Kubernetes: pods, recursos, seguranca, rede, trafego, monitoracao,
                 disponibilidade, certificados, eventos, armazenamento, escala, jobs, rbac,
                 gitops
                 Azure: discos, ips, nsg, postgres, storage, keyvault, custos (padrão: todas)
  --assinatura   assinatura do Azure (padrão: a do `az account show`)

  aviso: --avisar teams|email|teams,email [--avisar-quando problemas|sempre]
         problemas (padrão): P0/P1 novo ou que piorou desde a rodada anterior,
         ou auditoria incompleta. Configuração por variáveis de ambiente:
{ENV}

Código de saída: 0 sem P0/P1 · 1 há P1 · 2 há P0 · 3 erro, leitura que
falhou (ex.: token vencido) ou aviso que não saiu
(comparar: 0 iguais · 1 há diferenças · 3 erro)

No Windows, use `colmeia-cli` (instalado ao lado do colmeia.exe): o
colmeia.exe é um app de janela, e o terminal não espera por ele.";

fn help() -> String {
    HELP.replace("{ENV}", avisos::ENV_HELP)
}

/// Aviso pedido na linha de comando.
#[derive(Debug, PartialEq, Default)]
pub struct Aviso {
    pub canais: Vec<Canal>,
    pub quando: Quando,
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Audit { context: String, dir: PathBuf, checks: Vec<String>, include_system: bool, save: bool, aviso: Aviso },
    AuditAzure { subscription: Option<String>, dir: PathBuf, checks: Vec<String>, save: bool, aviso: Aviso },
    Compare { a: String, b: String, dir: PathBuf, namespaces: Vec<String>, save: bool },
    /// `azure-leitura status|login|sair`: o login só leitura do Azure.
    AzureReader(ReaderAction),
    Help,
}

#[derive(Debug, PartialEq)]
pub enum ReaderAction {
    Status,
    /// Opções repassadas ao `az login` (depois de `--`).
    Login(Vec<String>),
    Logout,
}

fn parse_reader(args: &[String]) -> Result<Command, String> {
    let (action, rest) = match args.split_first() {
        None => ("status", &[][..]),
        Some((a, rest)) => (a.as_str(), rest),
    };
    match (action, rest) {
        ("-h" | "--help" | "--ajuda", _) => Ok(Command::Help),
        ("status", []) => Ok(Command::AzureReader(ReaderAction::Status)),
        ("sair", []) => Ok(Command::AzureReader(ReaderAction::Logout)),
        ("login", []) => Ok(Command::AzureReader(ReaderAction::Login(vec![]))),
        ("login", [sep, extra @ ..]) if sep == "--" => Ok(Command::AzureReader(ReaderAction::Login(extra.to_vec()))),
        ("login", _) => Err("as opções do az login vão depois de --: colmeia azure-leitura login -- --service-principal ...".into()),
        (a, _) => Err(format!("ação desconhecida de azure-leitura: {a} (use status, login ou sair)")),
    }
}

fn list(v: &str) -> Vec<String> {
    v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// Lê os argumentos depois do nome do subcomando.
pub fn parse(sub: &str, args: &[String], cwd: PathBuf) -> Result<Command, String> {
    if sub == "azure-leitura" {
        return parse_reader(args);
    }
    let mut positional = Vec::new();
    let (mut context, mut dir, mut checks, mut namespaces) = (None, cwd, None, Vec::new());
    let (mut include_system, mut save) = (false, true);
    let (mut subscription, mut aviso, mut quando) = (None, Aviso::default(), None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} precisa de um valor"));
        match a.as_str() {
            "-h" | "--help" | "--ajuda" => return Ok(Command::Help),
            "--contexto" | "--context" => context = Some(value(a)?),
            "--assinatura" => subscription = Some(value(a)?),
            "--pasta" => dir = PathBuf::from(value(a)?),
            "--verificacoes" => checks = Some(list(&value(a)?)),
            "--namespaces" => namespaces = list(&value(a)?),
            "--incluir-sistema" => include_system = true,
            "--sem-salvar" => save = false,
            "--avisar" => aviso.canais = Canal::parse_list(&value(a)?)?,
            "--avisar-quando" => quando = Some(Quando::parse(&value(a)?)?),
            o if o.starts_with('-') => return Err(format!("opção desconhecida: {o}")),
            p => positional.push(p.to_string()),
        }
    }
    if let Some(q) = quando {
        if aviso.canais.is_empty() {
            return Err("--avisar-quando só vale com --avisar".into());
        }
        aviso.quando = q;
    }
    let as_json = |c: Option<Vec<String>>| c.map(|c| serde_json::json!(c)).unwrap_or(serde_json::Value::Null);
    match sub {
        "auditar" => {
            let context = context.or_else(|| positional.first().cloned()).ok_or("informe o contexto: --contexto <nome>")?;
            let checks = k8s::parse_checks(&as_json(checks))?;
            Ok(Command::Audit { context, dir, checks, include_system, save, aviso })
        }
        "auditar-azure" => {
            if context.is_some() || include_system {
                return Err("--contexto e --incluir-sistema são do Kubernetes; no Azure use --assinatura".into());
            }
            let checks = azure::parse_checks(&as_json(checks))?;
            Ok(Command::AuditAzure { subscription: subscription.or_else(|| positional.first().cloned()), dir, checks, save, aviso })
        }
        "comparar" => match positional.as_slice() {
            [a, b] => Ok(Command::Compare { a: a.clone(), b: b.clone(), dir, namespaces, save }),
            _ => Err("informe os dois contextos: colmeia comparar <ctx-a> <ctx-b>".into()),
        },
        other => Err(format!("subcomando desconhecido: {other}")),
    }
}

/// Depois da auditoria: grava, imprime o resumo, avisa se for o caso e
/// devolve o código de saída.
fn finish(mut r: Report, dir: &std::path::Path, save: bool, aviso: &Aviso, cfg: &avisos::Config) -> Result<i32, String> {
    let saved = if save { Some(report::save(dir, &mut r)?) } else { None };
    print!("{}", summary(&r, saved.as_ref()));
    let mut code = exit_code(&r);
    if !aviso.canais.is_empty() {
        match avisos::reason(&r, aviso.quando) {
            None => println!("Sem aviso: nada novo de P0/P1 desde a rodada anterior"),
            Some(why) => {
                let path = saved.as_ref().map(|s| s.pdf.clone().unwrap_or_else(|| s.md.clone()).display().to_string());
                let (lines, failed) = avisos::send(cfg, &aviso.canais, &avisos::message(&r, &why, path.as_deref()));
                for l in lines {
                    if failed && l.starts_with("AVISO") {
                        eprintln!("{l}");
                    } else {
                        println!("{l}");
                    }
                }
                if failed {
                    code = ERROR;
                }
            }
        }
    }
    Ok(code)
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
    let mut out = format!("Auditoria {} de {} ({}) em {}: {} P0 · {} P1 · {} P2\n", r.alvo.label(), r.contexto, r.ambiente, r.gerado_em, n("P0"), n("P1"), n("P2"));
    if !r.erros.is_empty() {
        out += &format!("AUDITORIA INCOMPLETA: {} leitura(s) falharam (abaixo); os números acima não são a situação real\n", r.erros.len());
    }
    if !r.parciais.is_empty() {
        out += &format!("Verificações parciais (sem permissão de leitura, fora da comparação): {}\n", r.parciais.join(", "));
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
            eprintln!("colmeia {sub}: {e}\n\n{}", help());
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
            println!("{}", help());
            Ok(0)
        }
        Command::Audit { context, dir, checks, include_system, save, aviso } => {
            // Configuração do aviso conferida antes: uma auditoria de minutos
            // não pode terminar em "faltou a variável".
            let cfg = avisos::Config::from_env(|k| std::env::var(k).ok());
            cfg.check(&aviso.canais)?;
            let env = policy::env_of(&context, &policy::load_environments());
            let opts = k8s::Options { include_system, now: crate::session::now() };
            let r = k8s::audit(&context, env.label(), &checks, opts)?;
            finish(r, &dir, save, &aviso, &cfg)
        }
        Command::AuditAzure { subscription, dir, checks, save, aviso } => {
            let cfg = avisos::Config::from_env(|k| std::env::var(k).ok());
            cfg.check(&aviso.canais)?;
            let r = azure::audit(subscription.as_deref(), &checks, azure::Options { now: crate::session::now() })?;
            finish(r, &dir, save, &aviso, &cfg)
        }
        Command::AzureReader(action) => match action {
            ReaderAction::Status => {
                let (text, ok) = azure::reader_status()?;
                print!("{text}");
                // 0 = login só leitura confirmado; 1 = sem login dedicado ou com papel que escreve.
                Ok(if ok { 0 } else { 1 })
            }
            ReaderAction::Login(extra) => {
                azure::reader_login_interactive(&extra)?;
                let (text, ok) = azure::reader_status()?;
                print!("{text}");
                Ok(if ok { 0 } else { 1 })
            }
            ReaderAction::Logout => {
                println!("{}", azure::reader_logout()?);
                Ok(0)
            }
        },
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
            Command::Audit {
                context: "aks-hml".into(),
                dir: "rel".into(),
                checks: vec!["pods".into(), "rede".into()],
                include_system: false,
                save: false,
                aviso: Aviso::default()
            }
        );
        let Command::Audit { aviso, .. } = parse("auditar", &args(&["c", "--avisar", "teams,email", "--avisar-quando", "sempre"]), "/x".into()).unwrap() else { panic!() };
        assert_eq!(aviso, Aviso { canais: vec![Canal::Teams, Canal::Email], quando: Quando::Sempre });
        let c = parse("auditar-azure", &args(&["--assinatura", "Assinatura-Prod", "--verificacoes", "nsg,discos", "--avisar", "email"]), "/x".into()).unwrap();
        assert_eq!(
            c,
            Command::AuditAzure {
                subscription: Some("Assinatura-Prod".into()),
                dir: "/x".into(),
                checks: vec!["nsg".into(), "discos".into()],
                save: true,
                aviso: Aviso { canais: vec![Canal::Email], quando: Quando::Problemas }
            }
        );
        let Command::AuditAzure { checks, subscription, .. } = parse("auditar-azure", &[], "/x".into()).unwrap() else { panic!() };
        assert_eq!((checks.len(), subscription), (azure::CHECKS.len(), None));
        let Command::Audit { checks, dir, .. } = parse("auditar", &args(&["aks-hml"]), "/x".into()).unwrap() else { panic!() };
        assert_eq!((checks.len(), dir), (k8s::CHECKS.len(), PathBuf::from("/x")));
        let c = parse("comparar", &args(&["prod", "hml", "--namespaces", "app,db"]), "/x".into()).unwrap();
        assert_eq!(c, Command::Compare { a: "prod".into(), b: "hml".into(), dir: "/x".into(), namespaces: vec!["app".into(), "db".into()], save: true });
        assert_eq!(parse("auditar", &args(&["--help"]), "/x".into()).unwrap(), Command::Help);
    }

    #[test]
    fn le_as_acoes_do_login_so_leitura() {
        let p = |a: &[&str]| parse("azure-leitura", &args(a), "/x".into());
        assert_eq!(p(&[]).unwrap(), Command::AzureReader(ReaderAction::Status));
        assert_eq!(p(&["status"]).unwrap(), Command::AzureReader(ReaderAction::Status));
        assert_eq!(p(&["sair"]).unwrap(), Command::AzureReader(ReaderAction::Logout));
        assert_eq!(p(&["login"]).unwrap(), Command::AzureReader(ReaderAction::Login(vec![])));
        assert_eq!(
            p(&["login", "--", "--service-principal", "-u", "app", "--tenant", "t"]).unwrap(),
            Command::AzureReader(ReaderAction::Login(args(&["--service-principal", "-u", "app", "--tenant", "t"])))
        );
        assert!(p(&["login", "--service-principal"]).unwrap_err().contains("depois de --"));
        assert!(p(&["apagar"]).unwrap_err().contains("status, login ou sair"));
        assert_eq!(p(&["--help"]).unwrap(), Command::Help);
    }

    #[test]
    fn argumentos_errados_explicam_o_problema() {
        assert!(parse("auditar", &[], "/x".into()).unwrap_err().contains("--contexto"));
        assert!(parse("auditar", &args(&["--contexto"]), "/x".into()).unwrap_err().contains("precisa de um valor"));
        assert!(parse("auditar", &args(&["c", "--verificacoes", "secrets"]), "/x".into()).unwrap_err().contains("não existe"));
        assert!(parse("auditar", &args(&["c", "--apagar"]), "/x".into()).unwrap_err().contains("opção desconhecida"));
        assert!(parse("comparar", &args(&["so-um"]), "/x".into()).unwrap_err().contains("dois contextos"));
        assert!(parse("auditar", &args(&["c", "--avisar", "slack"]), "/x".into()).unwrap_err().contains("não existe"));
        assert!(parse("auditar", &args(&["c", "--avisar-quando", "sempre"]), "/x".into()).unwrap_err().contains("só vale com --avisar"));
        assert!(parse("auditar-azure", &args(&["--verificacoes", "pods"]), "/x".into()).unwrap_err().contains("não existe no Azure"));
        assert!(parse("auditar-azure", &args(&["--contexto", "aks"]), "/x".into()).unwrap_err().contains("--assinatura"));
        assert!(help().contains("COLMEIA_TEAMS_WEBHOOK") && help().contains("trafego") && help().contains("auditar-azure"));
    }

    #[test]
    fn codigo_de_saida_pela_pior_severidade() {
        let f = |s| Finding { severidade: s, verificacao: "pods".into(), regra: "pods.t".into(), titulo: "t".into(), recurso: "r".into(), evidencia: "e".into(), recomendacao: "x".into(), origem: None };
        let r = |achados: Vec<Finding>| Report {
            alvo: crate::k8s::Alvo::Kubernetes,
            contexto: "c".into(),
            ambiente: "DEV".into(),
            gerado_em: "2026-10-16T00:00:00Z".into(),
            verificacoes: vec![],
            resumo: BTreeMap::new(),
            achados,
            observacoes: vec![],
            erros: vec![],
            parciais: vec![],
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
            alvo: crate::k8s::Alvo::Kubernetes,
            contexto: "c".into(),
            ambiente: "HML".into(),
            gerado_em: "2026-10-16T00:00:00Z".into(),
            verificacoes: vec![],
            resumo: BTreeMap::new(),
            achados: vec![],
            observacoes: vec![],
            erros: vec!["kubectl get pods: the server has asked for the client to provide credentials".into()],
            parciais: vec![],
            comparacao: None,
        };
        assert_eq!(exit_code(&r), ERROR);
        assert!(summary(&r, None).contains("AUDITORIA INCOMPLETA: 1 leitura(s)"));
        r.erros.clear();
        assert_eq!(exit_code(&r), 0);
        assert!(!summary(&r, None).contains("INCOMPLETA"));
    }
}
