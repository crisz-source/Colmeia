//! Editor de agentes: ler e gravar os arquivos do plugin do usuário pela
//! interface. Só caminhos conhecidos do formato do plugin:
//! `agents/<nome>.md`, `skills/<nome>/SKILL.md`, `permissoes/<nome>.json`,
//! `permissoes.json`, `CLAUDE.md` e `memoria/<nome>.md`. Nada fora da pasta configurada.
//!
//! Ao gravar: confere o arquivo (erro impede gravar; aviso só informa),
//! guarda a versão anterior em `<dados>/backups/agentes/<data-hora>/` e grava
//! de forma atômica. A pasta é relida depois, para os avisos dela voltarem
//! junto (agente sem permissões, raiz_plugin diferente...).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::meus_agentes::{self, parse_agent, valid_name};
use crate::session;

/// Maior arquivo aceito no editor.
const MAX_FILE: usize = 1024 * 1024;

/// O que um caminho relativo é, se for um dos aceitos.
#[derive(Debug, PartialEq)]
enum Item {
    Agent(String),
    Skill(String),
    Permissions(Option<String>),
    Rules,
    Memory(String),
}

fn parse_rel(rel: &str) -> Option<Item> {
    let parts: Vec<&str> = rel.split(['/', '\\']).collect();
    match parts.as_slice() {
        ["agents", f] => f.strip_suffix(".md").filter(|n| valid_name(n)).map(|n| Item::Agent(n.into())),
        ["skills", n, "SKILL.md"] if valid_name(n) => Some(Item::Skill((*n).into())),
        ["permissoes", f] => f.strip_suffix(".json").filter(|n| valid_name(n)).map(|n| Item::Permissions(Some(n.into()))),
        ["permissoes.json"] => Some(Item::Permissions(None)),
        ["CLAUDE.md"] => Some(Item::Rules),
        ["memoria", f] => f.strip_suffix(".md").filter(|n| valid_name(n)).map(|n| Item::Memory(n.into())),
        _ => None,
    }
}

fn path_of(dir: &Path, rel: &str) -> Result<PathBuf, String> {
    parse_rel(rel).ok_or_else(|| format!("arquivo fora do formato do plugin: {rel}"))?;
    Ok(rel.split(['/', '\\']).fold(dir.to_path_buf(), |p, part| p.join(part)))
}

/// Cabeçalho `---` do Markdown: as linhas `chave: valor`, se houver.
fn has_frontmatter(text: &str) -> bool {
    let mut lines = text.lines();
    lines.next().map(str::trim) == Some("---") && lines.any(|l| l.trim() == "---")
}

/// Confere o texto antes de gravar. Err = não grava; Ok traz avisos.
fn check(dir: &Path, item: &Item, text: &str) -> Result<Vec<String>, String> {
    if text.len() > MAX_FILE {
        return Err(format!("arquivo grande demais ({} KB; o limite é {} KB)", text.len() / 1024, MAX_FILE / 1024));
    }
    let mut avisos = Vec::new();
    match item {
        Item::Agent(name) => {
            if !has_frontmatter(text) {
                return Err("falta o cabeçalho entre linhas --- (name, description) no começo do arquivo".into());
            }
            let def = parse_agent(text, name);
            if &def.name != name {
                return Err(format!("o name do cabeçalho ({}) tem de ser igual ao nome do arquivo ({name})", def.name));
            }
            if def.description.trim().is_empty() {
                avisos.push("sem description: o Claude que delega não sabe quando usar este agente".to_string());
            }
            for s in &def.skills {
                if !dir.join("skills").join(s).join("SKILL.md").is_file() {
                    avisos.push(format!("a skill {s} não existe em skills/{s}/SKILL.md: o agente não abre até ela existir"));
                }
            }
        }
        Item::Skill(name) => {
            if !has_frontmatter(text) {
                avisos.push("sem cabeçalho --- (name, description): o Claude Code usa a description para saber quando aplicar a skill".into());
            } else {
                let def = parse_agent(text, name);
                if &def.name != name {
                    avisos.push(format!("o name do cabeçalho ({}) difere da pasta ({name})", def.name));
                }
                if def.description.trim().is_empty() {
                    avisos.push("sem description".into());
                }
            }
        }
        Item::Permissions(_) => {
            let v: Value = serde_json::from_str(text).map_err(|e| format!("JSON inválido: {e}"))?;
            let obj = v.as_object().ok_or("esperado um objeto JSON")?;
            if let Some(k) = obj.keys().find(|k| *k != "permissions") {
                return Err(format!("só a chave \"permissions\" é aceita (veio \"{k}\")"));
            }
            if !obj.get("permissions").is_some_and(Value::is_object) {
                return Err("falta o objeto \"permissions\"".into());
            }
        }
        Item::Rules => {}
        Item::Memory(name) => {
            if !dir.join("agents").join(format!("{name}.md")).is_file() {
                return Err(format!("não existe o agente {name} para esta memória"));
            }
        }
    }
    Ok(avisos)
}

fn backup_root() -> Result<PathBuf, String> {
    session::dir().map(|d| d.join("backups").join("agentes")).map_err(|e| e.to_string())
}

/// Copia o arquivo atual para o backup, mantendo o caminho relativo.
fn backup(path: &Path, rel: &str, root: &Path, stamp: &str) -> Result<Option<PathBuf>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let dest = rel.split(['/', '\\']).fold(root.join(stamp), |p, part| p.join(part));
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("backup: {e}"))?;
    }
    fs::copy(path, &dest).map_err(|e| format!("backup de {}: {e}", path.display()))?;
    Ok(Some(dest))
}

/// Avisos da pasta inteira depois de mexer (ou o erro que a impede de abrir).
fn folder_state(dir: &Path) -> Value {
    match meus_agentes::load(dir) {
        Ok(c) => {
            let mut avisos = c.avisos;
            if !c.novos.is_empty() {
                let lista: Vec<String> = c.novos.iter().map(|n| format!("{} ({})", n.name, n.rel)).collect();
                avisos.push(format!(
                    "Agentes fora de agents/, que ainda não aparecem: {}. Use \"+ agentes novos\" na barra (seção Agentes) para trazer.",
                    lista.join(", ")
                ));
            }
            json!({ "avisos_pasta": avisos, "erro_pasta": null })
        }
        Err(e) => json!({ "avisos_pasta": [], "erro_pasta": e }),
    }
}

/// O que o editor lista: agentes (com skills e arquivo de permissões),
/// skills e os arquivos gerais.
pub fn files(dir: &Path) -> Value {
    let mut agents = Vec::new();
    if let Ok(entries) = fs::read_dir(dir.join("agents")) {
        for e in entries.flatten() {
            let p = e.path();
            let Some(name) = p.file_stem().and_then(|s| s.to_str()).filter(|_| p.extension().is_some_and(|x| x == "md")) else { continue };
            if !valid_name(name) {
                continue;
            }
            let def = parse_agent(&fs::read_to_string(&p).unwrap_or_default(), name);
            let perm = dir.join("permissoes").join(format!("{name}.json"));
            agents.push(json!({
                "name": name,
                "description": def.description,
                "skills": def.skills,
                "file": format!("agents/{name}.md"),
                "permissions": perm.is_file().then(|| format!("permissoes/{name}.json")),
                "memory": format!("memoria/{name}.md"),
            }));
        }
    }
    agents.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let mut skills = Vec::new();
    if let Ok(entries) = fs::read_dir(dir.join("skills")) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if valid_name(&name) && e.path().join("SKILL.md").is_file() {
                let def = parse_agent(&fs::read_to_string(e.path().join("SKILL.md")).unwrap_or_default(), &name);
                skills.push(json!({ "name": name, "description": def.description, "file": format!("skills/{name}/SKILL.md") }));
            }
        }
    }
    skills.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let mut out = json!({
        "dir": dir,
        "agents": agents,
        "skills": skills,
        "rules": dir.join("CLAUDE.md").is_file(),
        "permissions_root": dir.join("permissoes.json").is_file(),
    });
    if let (Some(o), Value::Object(st)) = (out.as_object_mut(), folder_state(dir)) {
        o.extend(st);
    }
    out
}

pub fn read(dir: &Path, rel: &str) -> Result<String, String> {
    let path = path_of(dir, rel)?;
    if !path.is_file() {
        // CLAUDE.md e permissoes.json podem ainda não existir: abre vazio.
        return match parse_rel(rel) {
            Some(Item::Rules | Item::Memory(_)) => Ok(String::new()),
            _ => Err(format!("{} não existe", path.display())),
        };
    }
    let meta = fs::metadata(&path).map_err(|e| e.to_string())?;
    if meta.len() as usize > MAX_FILE {
        return Err(format!("{} é grande demais para o editor", path.display()));
    }
    fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Grava o arquivo depois de conferir; devolve os avisos e o backup.
pub fn write(dir: &Path, rel: &str, text: &str) -> Result<Value, String> {
    write_with(dir, rel, text, &backup_root()?)
}

/// [`write`] com a pasta dos backups escolhida (os testes usam uma temporária).
pub(crate) fn write_with(dir: &Path, rel: &str, text: &str, backups: &Path) -> Result<Value, String> {
    let item = parse_rel(rel).ok_or_else(|| format!("arquivo fora do formato do plugin: {rel}"))?;
    let path = path_of(dir, rel)?;
    // Arquivos de skill e permissões novos só nascem pelos botões de criar.
    if matches!(item, Item::Skill(_)) && !path.parent().is_some_and(Path::is_dir) {
        return Err(format!("a skill não existe: crie pelo botão + Skill ({})", path.display()));
    }
    let text = text.replace("\r\n", "\n");
    let avisos = check(dir, &item, &text)?;
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string();
    let saved = backup(&path, rel, backups, &stamp)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    session::write_atomic(&path, text.as_bytes()).map_err(|e| format!("não foi possível gravar {}: {e}", path.display()))?;
    let mut out = json!({ "avisos": avisos, "backup": saved });
    if let (Some(o), Value::Object(st)) = (out.as_object_mut(), folder_state(dir)) {
        o.extend(st);
    }
    Ok(out)
}

/// Valor de `description` no cabeçalho: uma linha, entre aspas.
fn yaml_line(s: &str) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("\"{}\"", one.replace('"', "'"))
}

/// Modelo de agente explicado linha a linha: comentários `#` no cabeçalho
/// (o YAML ignora) e `<!-- -->` no corpo.
pub fn agent_template(name: &str, description: &str, navegador: Option<&str>) -> String {
    let navegador = match navegador {
        Some(sites) => format!("navegador: {sites}"),
        None => "# navegador: site.com.br, outro.com".to_string(),
    };
    format!(
        "---\n\
# Cabeçalho: o Claude Code lê estas linhas para saber quem é o agente.\n\
# name: o nome do agente. Tem de ser igual ao nome do arquivo (sem o .md).\n\
name: {name}\n\
# description: QUANDO usar este agente. Quem delega tarefas lê isto para escolher.\n\
description: {desc}\n\
# skills: roteiros passo a passo que o agente segue (pastas em skills/). Tire o # para usar.\n\
# skills: nome-da-skill\n\
# navegador: deixe o agente abrir o Chrome. Escreva 'qualquer' para todos os sites (ou liste domínios). Tire o # para usar.\n\
{navegador}\n\
---\n\
\n\
<!-- Daqui para baixo é o jeito de ser do agente: ele segue este texto em toda conversa.\n\
     Escreva como se explicasse o trabalho a uma pessoa. Estes comentários podem ser apagados. -->\n\
\n\
# Quem você é\n\
Você é o agente {name}. {quem}\n\
\n\
<!-- O que ele faz: a tarefa principal, em poucas linhas. -->\n\
## O que você faz\n\
- Descreva aqui a tarefa principal.\n\
\n\
<!-- Como ele faz: passos, fontes que pode usar e o formato da resposta. -->\n\
## Como você faz\n\
1. Entenda o pedido; se faltar algo importante, pergunte antes de começar.\n\
2. Responda em português, direto ao ponto, com listas quando ajudar a ler.\n\
\n\
<!-- Limites: o que ele nunca faz. Evita surpresas. -->\n\
## O que você nunca faz\n\
- Nunca apaga nem altera arquivos sem perguntar antes.\n\
- Nunca inventa informação: se não souber, diga que não sabe.\n",
        desc = yaml_line(description),
        quem = if description.trim().is_empty() { "Descreva aqui o seu papel.".to_string() } else { description.split_whitespace().collect::<Vec<_>>().join(" ") },
    )
}

/// Agente novo com um modelo de arquivo. Sem `permissoes.json` na raiz, cria
/// `permissoes/<nome>.json` vazio (tudo pede permissão): sem arquivo de
/// permissões o agente não abre.
pub fn create_agent(dir: &Path, name: &str, description: &str, navegador: Option<&str>) -> Result<Value, String> {
    if !valid_name(name) {
        return Err("nome inválido: use letras, números, - e _ (ex.: radar-vagas)".into());
    }
    // Normaliza antes de gravar: o arquivo mostra o que vai valer.
    let sites = match navegador.map(str::trim) {
        None => None,
        Some(s) => Some(match crate::navegador::parse_sites(s) {
            Some(l) if l[0] == crate::navegador::QUALQUER => "qualquer".to_string(),
            Some(l) => l.join(", "),
            None => return Err("diga pelo menos um site para o navegador (ex.: olx.com.br) ou escreva qualquer".into()),
        }),
    };
    let path = dir.join("agents").join(format!("{name}.md"));
    if path.exists() {
        return Err(format!("já existe um agente {name}"));
    }
    let text = agent_template(name, description, sites.as_deref());
    fs::create_dir_all(dir.join("agents")).map_err(|e| e.to_string())?;
    session::write_atomic(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut perm = None;
    if !dir.join("permissoes.json").is_file() {
        let p = dir.join("permissoes").join(format!("{name}.json"));
        if !p.exists() {
            fs::create_dir_all(dir.join("permissoes")).map_err(|e| e.to_string())?;
            session::write_atomic(&p, b"{\n  \"permissions\": {\n    \"allow\": [],\n    \"deny\": []\n  }\n}\n").map_err(|e| format!("{}: {e}", p.display()))?;
            perm = Some(format!("permissoes/{name}.json"));
        }
    }
    Ok(json!({ "file": format!("agents/{name}.md"), "permissions": perm }))
}

pub fn create_skill(dir: &Path, name: &str, description: &str) -> Result<Value, String> {
    if !valid_name(name) {
        return Err("nome inválido: use letras, números, - e _ (ex.: resumo-de-vagas)".into());
    }
    let folder = dir.join("skills").join(name);
    if folder.exists() {
        return Err(format!("já existe uma skill {name}"));
    }
    fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let text = format!("---\nname: {name}\ndescription: {}\n---\n\n# {name}\n\nPasso a passo que o agente segue com esta skill.\n", yaml_line(description));
    session::write_atomic(&folder.join("SKILL.md"), text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(json!({ "file": format!("skills/{name}/SKILL.md") }))
}

/// Move `path` para `dest` (rename; entre discos, copia e apaga).
fn move_file(path: &Path, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    if fs::rename(path, dest).is_ok() {
        return Ok(());
    }
    fs::copy(path, dest).map_err(|e| format!("{}: {e}", path.display()))?;
    fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Arquivos do agente: o `.md` e, se existirem, permissões e memória próprias.
fn agent_files(dir: &Path, name: &str) -> Vec<String> {
    [format!("agents/{name}.md"), format!("permissoes/{name}.json"), format!("memoria/{name}.md")]
        .into_iter()
        .filter(|rel| dir.join(rel).is_file())
        .collect()
}

/// Exclui o agente: os arquivos dele vão para a lixeira do Colmeia
/// (`backups/agentes/<data>_excluido_<nome>/`), de onde [`restore_agent`]
/// devolve. Skills ficam: podem ser de outros agentes.
pub fn delete_agent(dir: &Path, name: &str) -> Result<Value, String> {
    delete_agent_with(dir, name, &backup_root()?)
}

pub(crate) fn delete_agent_with(dir: &Path, name: &str, backups: &Path) -> Result<Value, String> {
    if !valid_name(name) || !dir.join("agents").join(format!("{name}.md")).is_file() {
        return Err(format!("não existe o agente {name}"));
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string();
    let trash = backups.join(format!("{stamp}_excluido_{name}"));
    let moved = agent_files(dir, name);
    for rel in &moved {
        move_file(&dir.join(rel), &rel.split('/').fold(trash.clone(), |p, part| p.join(part)))?;
    }
    let mut out = json!({ "lixeira": trash, "arquivos": moved });
    if let (Some(o), Value::Object(st)) = (out.as_object_mut(), folder_state(dir)) {
        o.extend(st);
    }
    Ok(out)
}

/// Devolve da lixeira os arquivos de um agente excluído. Não sobrescreve:
/// se já existe um agente com o mesmo nome, recusa.
pub fn restore_agent(dir: &Path, trash: &Path) -> Result<Value, String> {
    restore_agent_with(dir, trash, &backup_root()?)
}

pub(crate) fn restore_agent_with(dir: &Path, trash: &Path, backups: &Path) -> Result<Value, String> {
    let ok = trash.parent().is_some_and(|p| p == backups)
        && trash.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains("_excluido_"));
    if !ok || !trash.is_dir() {
        return Err(format!("lixeira inválida: {}", trash.display()));
    }
    let mut rels = Vec::new();
    for sub in ["agents", "permissoes", "memoria"] {
        if let Ok(entries) = fs::read_dir(trash.join(sub)) {
            for e in entries.flatten() {
                rels.push(format!("{sub}/{}", e.file_name().to_string_lossy()));
            }
        }
    }
    if let Some(taken) = rels.iter().find(|r| dir.join(r).exists()) {
        return Err(format!("já existe {taken}: renomeie ou exclua antes de restaurar"));
    }
    for rel in &rels {
        move_file(&rel.split('/').fold(trash.to_path_buf(), |p, part| p.join(part)), &dir.join(rel))?;
    }
    let _ = fs::remove_dir_all(trash);
    let mut out = json!({ "arquivos": rels });
    if let (Some(o), Value::Object(st)) = (out.as_object_mut(), folder_state(dir)) {
        o.extend(st);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excluir_vai_para_a_lixeira_e_restaura() {
        let d = plugin("excluir");
        let bk = d.with_extension("bk");
        let _ = fs::remove_dir_all(&bk);
        fs::create_dir_all(&bk).unwrap();
        create_agent(&d, "extra", "Agente que vai embora", None).unwrap();
        fs::create_dir_all(d.join("memoria")).unwrap();
        fs::write(d.join("memoria").join("extra.md"), "fato").unwrap();
        assert!(delete_agent_with(&d, "nao-existe", &bk).is_err());
        assert!(delete_agent_with(&d, "../x", &bk).is_err());
        let out = delete_agent_with(&d, "extra", &bk).unwrap();
        assert!(!d.join("agents").join("extra.md").exists());
        assert!(!d.join("memoria").join("extra.md").exists());
        let trash = PathBuf::from(out["lixeira"].as_str().unwrap());
        assert_eq!(fs::read_to_string(trash.join("memoria").join("extra.md")).unwrap(), "fato");
        assert!(out["arquivos"].as_array().unwrap().iter().any(|f| f == "agents/extra.md"));
        // Lixeira fora da pasta de backups: recusa.
        assert!(restore_agent_with(&d, &d, &bk).is_err());
        // Nome ocupado de novo: recusa sem sobrescrever.
        create_agent(&d, "extra", "Outro", None).unwrap();
        assert!(restore_agent_with(&d, &trash, &bk).is_err());
        fs::remove_file(d.join("agents").join("extra.md")).unwrap();
        restore_agent_with(&d, &trash, &bk).unwrap();
        assert!(fs::read_to_string(d.join("agents").join("extra.md")).unwrap().contains("Agente que vai embora"));
        assert_eq!(fs::read_to_string(d.join("memoria").join("extra.md")).unwrap(), "fato");
        assert!(!trash.exists());
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&bk);
    }

    fn plugin(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("colmeia-editor-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join(".claude-plugin")).unwrap();
        fs::create_dir_all(d.join("agents")).unwrap();
        fs::create_dir_all(d.join("skills/resumo")).unwrap();
        fs::write(d.join(".claude-plugin/plugin.json"), r#"{"name":"meus"}"#).unwrap();
        fs::write(d.join("agents/vagas.md"), "---\nname: vagas\ndescription: Acha vagas\nskills: resumo\n---\nVocê...").unwrap();
        fs::write(d.join("skills/resumo/SKILL.md"), "---\nname: resumo\ndescription: Resume\n---\n# R").unwrap();
        fs::write(d.join("permissoes.json"), r#"{"permissions":{}}"#).unwrap();
        d
    }

    #[test]
    fn so_caminhos_do_formato_do_plugin() {
        assert_eq!(parse_rel("agents/vagas.md"), Some(Item::Agent("vagas".into())));
        assert_eq!(parse_rel("skills\\resumo\\SKILL.md"), Some(Item::Skill("resumo".into())));
        assert_eq!(parse_rel("permissoes/vagas.json"), Some(Item::Permissions(Some("vagas".into()))));
        assert_eq!(parse_rel("permissoes.json"), Some(Item::Permissions(None)));
        assert_eq!(parse_rel("CLAUDE.md"), Some(Item::Rules));
        for bad in ["../x.md", "agents/../../x.md", "agents/a b.md", "agents/x.txt", "skills/x/outro.md", "C:/Windows/x.md", "/etc/passwd", "agents/sub/x.md", ".claude-plugin/plugin.json", "permissoes/fonte.json/x"] {
            assert!(parse_rel(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn lista_le_e_grava_com_backup_e_conferencia() {
        let d = plugin("grava");
        let f = files(&d);
        assert_eq!(f["agents"][0]["name"], "vagas");
        assert_eq!(f["agents"][0]["skills"][0], "resumo");
        assert_eq!(f["skills"][0]["file"], "skills/resumo/SKILL.md");
        assert_eq!((f["rules"].as_bool(), f["permissions_root"].as_bool()), (Some(false), Some(true)));
        assert_eq!(read(&d, "CLAUDE.md").unwrap(), "", "CLAUDE.md que não existe abre vazio");
        assert!(read(&d, "agents/nao.md").is_err());
        assert!(read(&d, "../fora.md").is_err());

        let root = std::env::temp_dir().join(format!("colmeia-editor-bk-{}", std::process::id()));
        let antigo = fs::read_to_string(d.join("agents/vagas.md")).unwrap();
        let b = backup(&d.join("agents/vagas.md"), "agents/vagas.md", &root, "t1").unwrap().unwrap();
        assert_eq!(fs::read_to_string(&b).unwrap(), antigo);
        assert!(b.ends_with("t1/agents/vagas.md") || b.ends_with("t1\\agents\\vagas.md"), "{b:?}");

        // Erros impedem gravar.
        let item = Item::Agent("vagas".into());
        assert!(check(&d, &item, "sem cabeçalho").unwrap_err().contains("cabeçalho"));
        assert!(check(&d, &item, "---\nname: outro\n---\n").unwrap_err().contains("igual ao nome do arquivo"));
        assert!(check(&d, &Item::Permissions(None), "{nao json").unwrap_err().contains("JSON inválido"));
        assert!(check(&d, &Item::Permissions(None), r#"{"permissions":{},"hooks":{}}"#).unwrap_err().contains("\"hooks\""));
        assert!(check(&d, &Item::Permissions(None), r#"{"permissions":[]}"#).unwrap_err().contains("objeto"));
        assert!(check(&d, &Item::Rules, &"x".repeat(MAX_FILE + 1)).unwrap_err().contains("grande"));
        // Avisos não impedem.
        let av = check(&d, &item, "---\nname: vagas\nskills: resumo, falta\n---\n").unwrap();
        assert_eq!(av.len(), 2, "{av:?}");
        assert!(av[1].contains("skills/falta/SKILL.md"), "{av:?}");
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn criar_agente_e_skill() {
        let d = plugin("cria");
        let r = create_agent(&d, "radar-ia", "Notícias de IA: \"diárias\"", None).unwrap();
        assert_eq!(r["file"], "agents/radar-ia.md");
        assert!(r["permissions"].is_null(), "com permissoes.json na raiz não cria o do agente");
        let text = fs::read_to_string(d.join("agents/radar-ia.md")).unwrap();
        assert!(check(&d, &Item::Agent("radar-ia".into()), &text).unwrap().is_empty(), "o modelo já passa na conferência");
        assert_eq!(parse_agent(&text, "x").description, "Notícias de IA: 'diárias'");
        assert!(create_agent(&d, "radar-ia", "", None).unwrap_err().contains("já existe"));
        assert!(create_agent(&d, "../x", "", None).is_err());
        // Com navegador: os sites entram limpos no cabeçalho; sem site, não cria.
        create_agent(&d, "garimpo", "x", Some("https://www.olx.com.br/games, enjoei.com.br")).unwrap();
        let t = fs::read_to_string(d.join("agents/garimpo.md")).unwrap();
        assert!(t.contains("\nnavegador: olx.com.br, enjoei.com.br\n"), "{t}");
        assert_eq!(crate::meus_agentes::parse_agent(&t, "garimpo").navegador.unwrap(), ["olx.com.br", "enjoei.com.br"]);
        assert!(create_agent(&d, "sem-site", "x", Some(" ")).is_err() && !d.join("agents/sem-site.md").exists());
        // Sem permissoes.json na raiz: cria permissoes/<nome>.json e o agente abre.
        fs::remove_file(d.join("permissoes.json")).unwrap();
        let r = create_agent(&d, "outro", "x", None).unwrap();
        assert_eq!(r["permissions"], "permissoes/outro.json");
        let c = meus_agentes::load(&d).unwrap();
        assert!(c.permissions_file("outro").is_ok());
        let s = create_skill(&d, "nova", "Faz algo").unwrap();
        assert_eq!(s["file"], "skills/nova/SKILL.md");
        assert!(check(&d, &Item::Skill("nova".into()), &read(&d, "skills/nova/SKILL.md").unwrap()).unwrap().is_empty());
        assert!(create_skill(&d, "nova", "").unwrap_err().contains("já existe"));
        let _ = fs::remove_dir_all(&d);
    }
}
