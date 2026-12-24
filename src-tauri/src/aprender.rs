//! O que o agente aprende com o usuário, sempre com a aprovação dele:
//!
//! - **Memória** (`memoria/<agente>.md`): fatos sobre o usuário ("prefere
//!   vagas remotas"). O agente propõe numa linha `MEMORIA: ...`, o chat
//!   pergunta e só então [`memory_add`] grava. Entra no prompt do agente
//!   por [`memory_prompt`].
//! - **Regras aprendidas** (`## Regras aprendidas` no `agents/<agente>.md`):
//!   uma correção do usuário vira regra ([`rule_from_correction`], uma
//!   chamada curta ao Claude) e [`with_rule`] mostra o arquivo novo para o
//!   diff; quem grava é o editor, depois do "Aprovar".

use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use crate::{editor_agentes, meus_agentes::valid_name};

/// Maior fato aceito na memória.
const MAX_FACT: usize = 300;
/// Maior memória que vai inteira para o prompt.
const MAX_MEMORY: usize = 8 * 1024;
const MEMORY_HEADER: &str = "# O que este agente sabe sobre você\n\n<!-- Uma linha por fato. Pode editar ou apagar à vontade. -->\n\n";
const RULES_HEADER: &str = "## Regras aprendidas";

fn check_name(name: &str) -> Result<(), String> {
    if valid_name(name) {
        Ok(())
    } else {
        Err(format!("nome de agente inválido: {name}"))
    }
}

/// Uma linha só, sem marcador de lista nem espaços nas pontas.
fn clean_line(s: &str) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    one.trim_start_matches(['-', '*', '•']).trim().trim_matches('"').trim().to_string()
}

/// Acrescenta `fact` à memória do agente. `added: false` se já estava lá.
pub fn memory_add(dir: &Path, name: &str, fact: &str) -> Result<Value, String> {
    let backups = crate::session::dir().map_err(|e| e.to_string())?.join("backups").join("agentes");
    memory_add_with(dir, name, fact, &backups)
}

fn memory_add_with(dir: &Path, name: &str, fact: &str, backups: &Path) -> Result<Value, String> {
    check_name(name)?;
    let fact = clean_line(fact);
    if fact.is_empty() {
        return Err("fato vazio".into());
    }
    if fact.chars().count() > MAX_FACT {
        return Err(format!("fato longo demais (máximo {MAX_FACT} caracteres)"));
    }
    let rel = format!("memoria/{name}.md");
    let old = editor_agentes::read(dir, &rel)?;
    let key = fact.to_lowercase();
    if old.lines().any(|l| clean_line(l).to_lowercase() == key) {
        return Ok(json!({ "added": false, "file": rel }));
    }
    let mut text = if old.trim().is_empty() { MEMORY_HEADER.to_string() } else { old };
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("- {fact}\n"));
    editor_agentes::write_with(dir, &rel, &text, backups)?;
    Ok(json!({ "added": true, "file": rel }))
}

/// Trecho do system prompt: a memória aprovada e como propor novos fatos.
pub fn memory_prompt(dir: &Path, name: &str) -> String {
    let text = fs::read_to_string(dir.join("memoria").join(format!("{name}.md"))).unwrap_or_default();
    let facts: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("<!--"))
        .collect();
    let mut out = String::new();
    if !facts.is_empty() {
        let mut body = facts.join("\n");
        if body.len() > MAX_MEMORY {
            let cut = (0..=MAX_MEMORY).rev().find(|&i| body.is_char_boundary(i)).unwrap_or(0);
            body.truncate(cut);
        }
        out.push_str("# O que você já sabe sobre o usuário (ele aprovou cada item)\n\n");
        out.push_str(&body);
        out.push_str("\n\nUse isso sem pedir de novo. Se ele disser o contrário agora, vale o que ele disse agora.\n\n");
    }
    out.push_str(
        "# Memória\n\nQuando o usuário revelar uma preferência duradoura (algo que valha nas próximas conversas, \
         não só nesta), escreva no fim da resposta uma linha própria assim:\n\nMEMORIA: <o fato, curto, em terceira pessoa>\n\n\
         O Colmeia pergunta se ele quer guardar; não comente a linha. No máximo duas por resposta, e nada de senhas, \
         documentos ou dados de terceiros.\n\n",
    );
    out
}

/// `agents/<name>.md` com `rule` acrescentada em `## Regras aprendidas`
/// (a seção nasce no fim, se não existir). Não grava.
pub fn with_rule(dir: &Path, name: &str, rule: &str) -> Result<Value, String> {
    check_name(name)?;
    let rule = clean_line(rule);
    if rule.is_empty() {
        return Err("regra vazia".into());
    }
    let rel = format!("agents/{name}.md");
    let old = editor_agentes::read(dir, &rel)?;
    let line = format!("- {rule}");
    let new = match old.find(RULES_HEADER) {
        Some(at) => {
            // Fim da seção: o próximo título de mesmo nível ou maior, ou o fim.
            let body_start = at + RULES_HEADER.len();
            let end = old[body_start..]
                .match_indices("\n#")
                .find(|(i, _)| !old[body_start + i + 1..].starts_with("###"))
                .map(|(i, _)| body_start + i)
                .unwrap_or(old.len());
            let head = old[..end].trim_end();
            format!("{head}\n{line}\n{}", &old[end..])
        }
        None => format!("{}\n\n{RULES_HEADER}\n\n<!-- Correções suas que viraram regra. -->\n{line}\n", old.trim_end()),
    };
    Ok(json!({ "file": rel, "old": old, "new": new, "rule": rule }))
}

/// A correção do usuário reescrita como regra curta, por um Claude rápido
/// (Haiku, sem ferramentas, sem sessão gravada). Sem resposta útil, a
/// própria correção serve.
pub fn rule_from_correction(agent: &str, correction: &str) -> String {
    let fallback = clean_line(correction);
    let prompt = format!(
        "Reescreva a correção abaixo como UMA regra curta, no imperativo, em português do Brasil, para o agente \
         \"{agent}\" seguir nas próximas conversas. Responda só com a regra, numa linha, sem aspas nem explicação.\n\n\
         Correção do usuário: {fallback}"
    );
    let Ok(bin) = crate::app::claude_program() else { return fallback };
    let args = ["-p", prompt.as_str(), "--model", "haiku", "--tools", "", "--no-session-persistence", "--strict-mcp-config"];
    match crate::boas_vindas::run(&bin, &args) {
        Ok(out) => {
            let line = out.lines().map(clean_line).find(|l| !l.is_empty()).unwrap_or_default();
            if line.is_empty() || line.chars().count() > MAX_FACT {
                fallback
            } else {
                line
            }
        }
        Err(_) => fallback,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(std::path::PathBuf);
    impl Folder {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn folder(tag: &str) -> Folder {
        let d = std::env::temp_dir().join(format!("colmeia-aprender-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("agents")).unwrap();
        fs::write(d.join("agents/vagas.md"), "---\nname: vagas\ndescription: \"Vagas\"\n---\n\n# Quem você é\n\nBusca vagas.\n").unwrap();
        Folder(d)
    }

    fn add(d: &Folder, name: &str, fact: &str) -> Result<Value, String> {
        memory_add_with(d.path(), name, fact, &d.path().join("_backups"))
    }

    #[test]
    fn memoria_acrescenta_sem_repetir_e_vai_para_o_prompt() {
        let d = folder("mem");
        assert_eq!(add(&d, "vagas", "  - Prefere vagas remotas ").unwrap()["added"], true);
        assert_eq!(add(&d, "vagas", "prefere VAGAS remotas").unwrap()["added"], false);
        add(&d, "vagas", "Mora em Curitiba").unwrap();
        let text = fs::read_to_string(d.path().join("memoria/vagas.md")).unwrap();
        assert_eq!(text.lines().filter(|l| l.starts_with("- ")).count(), 2, "{text}");
        let p = memory_prompt(d.path(), "vagas");
        assert!(p.contains("- Prefere vagas remotas\n- Mora em Curitiba"), "{p}");
        assert!(p.contains("MEMORIA:"));
        assert!(add(&d, "naoexiste", "x").is_err());
        assert!(add(&d, "../x", "x").is_err());
        assert!(add(&d, "vagas", &"a".repeat(301)).is_err());
    }

    #[test]
    fn sem_memoria_o_prompt_so_ensina_a_propor() {
        let d = folder("vazia");
        let p = memory_prompt(d.path(), "vagas");
        assert!(!p.contains("já sabe"), "{p}");
        assert!(p.contains("MEMORIA:"));
    }

    #[test]
    fn regra_nasce_na_secao_e_depois_entra_nela() {
        let d = folder("regra");
        let v = with_rule(d.path(), "vagas", "Busque só em Curitiba").unwrap();
        let new = v["new"].as_str().unwrap();
        assert!(new.ends_with("## Regras aprendidas\n\n<!-- Correções suas que viraram regra. -->\n- Busque só em Curitiba\n"), "{new}");
        fs::write(d.path().join("agents/vagas.md"), format!("{new}\n## Depois\n\nfim\n")).unwrap();
        let v = with_rule(d.path(), "vagas", "Mostre o salário").unwrap();
        let new = v["new"].as_str().unwrap();
        let rules = new.find("- Busque só em Curitiba").unwrap();
        let second = new.find("- Mostre o salário").unwrap();
        let after = new.find("## Depois").unwrap();
        assert!(rules < second && second < after, "{new}");
        assert!(with_rule(d.path(), "vagas", "  ").is_err());
    }
}
