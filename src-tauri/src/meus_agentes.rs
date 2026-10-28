//! Os agentes do usuário: um plugin do Claude Code numa pasta dele, fora do
//! código do Colmeia (`.claude-plugin/plugin.json`, `agents/*.md`,
//! `skills/`, `permissoes.json`). O MCP só abre agentes daqui.
//!
//! As permissões ficam em `permissoes.json` e vão junto com os hooks num só
//! arquivo de `--settings`: o Claude Code ignora `permissions` dentro de um
//! plugin e, com dois `--settings`, vale só o último (testado no 2.1.312).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{hook_cli, paths, session};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AgentDef {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Catalog {
    pub dir: PathBuf,
    pub plugin: String,
    pub agents: Vec<AgentDef>,
}

#[derive(Default, Serialize, Deserialize)]
struct Config {
    agents_dir: Option<PathBuf>,
}

fn config_file() -> io::Result<PathBuf> {
    Ok(session::dir()?.join("config.json"))
}

fn read_config() -> Config {
    config_file().ok().and_then(|f| fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Pasta escolhida pelo usuário, se houver.
pub fn configured_dir() -> Option<PathBuf> {
    read_config().agents_dir
}

/// Troca a pasta (ou esquece com `None`). A pasta nova só é gravada se for
/// um plugin válido.
pub fn set_dir(dir: Option<PathBuf>) -> Result<Option<Catalog>, String> {
    let catalog = dir.as_deref().map(load).transpose()?;
    let json = serde_json::to_vec_pretty(&Config { agents_dir: dir }).map_err(|e| e.to_string())?;
    let file = config_file().map_err(|e| e.to_string())?;
    session::write_atomic(&file, &json).map_err(|e| format!("não foi possível gravar {}: {e}", file.display()))?;
    Ok(catalog)
}

/// O catálogo da pasta configurada.
pub fn current() -> Result<Catalog, String> {
    let dir = configured_dir()
        .ok_or("nenhuma pasta de agentes configurada no Colmeia; o usuário escolhe em Meus agentes, na barra esquerda")?;
    load(&dir)
}

fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Lê o plugin: o nome em `.claude-plugin/plugin.json` e um agente por
/// `agents/*.md`.
pub fn load(dir: &Path) -> Result<Catalog, String> {
    let manifest = dir.join(".claude-plugin").join("plugin.json");
    let raw = fs::read(&manifest).map_err(|e| format!("{} não é um plugin do Claude Code: falta {} ({e})", dir.display(), manifest.display()))?;
    let v: Value = serde_json::from_slice(&raw).map_err(|e| format!("{}: JSON inválido: {e}", manifest.display()))?;
    let plugin = v["name"].as_str().unwrap_or_default().to_string();
    if !valid_name(&plugin) {
        return Err(format!("{}: \"name\" deve ter só letras, números, - e _ (veio {:?})", manifest.display(), v["name"]));
    }
    let agents_dir = dir.join("agents");
    let entries = fs::read_dir(&agents_dir).map_err(|e| format!("{}: {e}", agents_dir.display()))?;
    let mut agents = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("md") {
            continue;
        }
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let def = parse_agent(&text, stem);
        if !valid_name(&def.name) {
            return Err(format!("{}: nome de agente inválido {:?}", path.display(), def.name));
        }
        agents.push(def);
    }
    if agents.is_empty() {
        return Err(format!("{} não tem nenhum agente (.md)", agents_dir.display()));
    }
    agents.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Catalog { dir: dir.to_path_buf(), plugin, agents })
}

/// `name` e `description` do frontmatter; sem `name`, o nome do arquivo.
fn parse_agent(text: &str, stem: &str) -> AgentDef {
    let mut def = AgentDef { name: stem.to_string(), description: String::new() };
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return def;
    }
    for line in lines.take_while(|l| l.trim() != "---") {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim().trim_matches('"').to_string();
        match k.trim() {
            "name" if !v.is_empty() => def.name = v,
            "description" => def.description = v,
            _ => {}
        }
    }
    def
}

impl Catalog {
    /// Nome completo (`plugin:agente`), aceitando também o nome curto.
    pub fn resolve(&self, asked: &str) -> Result<String, String> {
        let short = asked.strip_prefix(&format!("{}:", self.plugin)).unwrap_or(asked);
        if self.agents.iter().any(|a| a.name == short) {
            return Ok(format!("{}:{short}", self.plugin));
        }
        let names: Vec<&str> = self.agents.iter().map(|a| a.name.as_str()).collect();
        Err(format!("agente '{asked}' não existe em {}; disponíveis: {}", self.dir.display(), names.join(", ")))
    }

    /// Hooks do Colmeia mais o `permissions` de `permissoes.json`.
    pub fn settings_json(&self, exe: &str) -> Result<Value, String> {
        let mut settings = hook_cli::settings_json(exe);
        let file = self.dir.join("permissoes.json");
        let raw = match fs::read(&file) {
            Ok(r) => r,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(settings),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        let v: Value = serde_json::from_slice(&raw).map_err(|e| format!("{}: JSON inválido: {e}", file.display()))?;
        // Só `permissions`: um `hooks` aqui substituiria os do Colmeia e o
        // status dos agentes pararia sem aviso.
        let obj = v.as_object().ok_or_else(|| format!("{}: esperado um objeto JSON", file.display()))?;
        if let Some(k) = obj.keys().find(|k| *k != "permissions") {
            return Err(format!("{}: só a chave \"permissions\" é aceita (veio \"{k}\")", file.display()));
        }
        if let Some(p) = obj.get("permissions") {
            settings["permissions"] = p.clone();
        }
        Ok(settings)
    }

    /// Grava o `--settings` dos agentes. Regravado a cada painel aberto:
    /// mudar `permissoes.json` vale no próximo agente, sem reiniciar o app.
    pub fn write_settings(&self) -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "colmeia".into());
        let json = serde_json::to_vec_pretty(&self.settings_json(&exe)?).map_err(|e| e.to_string())?;
        let path = paths::runtime_dir().map_err(|e| e.to_string())?.join("agents-settings.json");
        session::write_atomic(&path, &json).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plugin(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("colmeia-plugin-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join(".claude-plugin")).unwrap();
        fs::create_dir_all(d.join("agents")).unwrap();
        fs::write(d.join(".claude-plugin/plugin.json"), r#"{"name":"meus-agentes"}"#).unwrap();
        fs::write(
            d.join("agents/k8s-auditor.md"),
            "---\nname: k8s-auditor\ndescription: Auditor de clusters. Somente leitura.\nskills: k8s-cluster-audit\n---\nVocê é...",
        )
        .unwrap();
        fs::write(d.join("agents/log-hunter.md"), "sem frontmatter").unwrap();
        fs::write(d.join("agents/notas.txt"), "ignorado").unwrap();
        d
    }

    #[test]
    fn le_os_agentes_do_plugin_e_resolve_nome_curto_ou_completo() {
        let d = plugin("ok");
        let c = load(&d).unwrap();
        assert_eq!(c.plugin, "meus-agentes");
        assert_eq!(
            c.agents,
            [
                AgentDef { name: "k8s-auditor".into(), description: "Auditor de clusters. Somente leitura.".into() },
                AgentDef { name: "log-hunter".into(), description: String::new() },
            ]
        );
        assert_eq!(c.resolve("k8s-auditor").unwrap(), "meus-agentes:k8s-auditor");
        assert_eq!(c.resolve("meus-agentes:log-hunter").unwrap(), "meus-agentes:log-hunter");
        let e = c.resolve("general-purpose").unwrap_err();
        assert!(e.contains("não existe") && e.contains("k8s-auditor, log-hunter"), "{e}");
        assert!(c.resolve("outro-plugin:k8s-auditor").is_err());
    }

    #[test]
    fn pasta_que_nao_e_plugin_e_recusada_com_motivo() {
        let d = std::env::temp_dir().join(format!("colmeia-nao-plugin-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        assert!(load(&d).unwrap_err().contains("não é um plugin"));
        let d = plugin("nome");
        fs::write(d.join(".claude-plugin/plugin.json"), r#"{"name":"../fora"}"#).unwrap();
        assert!(load(&d).unwrap_err().contains("\"name\""));
    }

    #[test]
    fn settings_junta_hooks_e_permissoes_e_recusa_outras_chaves() {
        let d = plugin("perm");
        let c = load(&d).unwrap();
        let s = c.settings_json("colmeia").unwrap();
        assert!(s.get("permissions").is_none());
        assert_eq!(s["hooks"].as_object().unwrap().len(), 8);

        fs::write(d.join("permissoes.json"), r#"{"permissions":{"deny":["Bash(kubectl delete *)"]}}"#).unwrap();
        let s = c.settings_json("colmeia").unwrap();
        assert_eq!(s["permissions"], json!({"deny":["Bash(kubectl delete *)"]}));
        assert_eq!(s["hooks"].as_object().unwrap().len(), 8);

        fs::write(d.join("permissoes.json"), r#"{"permissions":{},"hooks":{}}"#).unwrap();
        assert!(c.settings_json("colmeia").unwrap_err().contains("\"hooks\""));
    }
}
