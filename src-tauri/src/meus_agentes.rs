//! Os agentes do usuário: um plugin do Claude Code numa pasta dele, fora do
//! código do Colmeia (`.claude-plugin/plugin.json`, `agents/*.md`,
//! `skills/`, `permissoes.json`). O MCP só abre agentes daqui.
//!
//! As permissões de cada agente ficam em `permissoes/<agente>.json` (plugin
//! 0.4.0+) ou, em plugin antigo, no `permissoes.json` da raiz, e vão junto
//! com os hooks num só arquivo de `--settings`: o Claude Code ignora
//! `permissions` dentro de um plugin e, com dois `--settings`, vale só o
//! último (testado no 2.1.312). Agente sem nenhum dos dois não abre.
//!
//! As regras de caminho dos arquivos por agente são geradas com o caminho de
//! `permissoes/fonte.json` (`raiz_plugin`). Com o plugin noutra pasta, elas
//! não casariam com o caminho real e o isolamento entre skills sumiria; o
//! Colmeia troca o caminho na memória (os `.json` gerados não são editados:
//! os testes do plugin comparam com `fonte.json`) e avisa em `avisos`.
//!
//! As skills do agente (`skills:` no frontmatter) também vão por aqui: o
//! Claude Code só as pré-carrega quando o agente roda como subagente
//! (ferramenta Agent), não com `--agent`, que é como o Colmeia abre o painel
//! (testado no 2.1.312). O Colmeia junta o conteúdo delas num arquivo de
//! `--append-system-prompt-file`.
//!
//! O `CLAUDE.md` da pasta (regras de quem delega: qual agente para cada
//! área) não é carregado pelo Claude Code num plugin; o Colmeia o entrega
//! em `available_agents`, para o Claude que escolhe os agentes, e não no
//! prompt dos agentes.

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
    #[serde(skip)]
    pub skills: Vec<String>,
    /// Sites do navegador do agente (`navegador:`); `None` = sem navegador.
    pub navegador: Option<Vec<String>>,
}

/// Padrão visual dos relatórios: todo agente do usuário recebe, para os
/// relatórios de todos saírem iguais (o relatório completo junta vários).
const PADRAO_RELATORIO: &str = "# Padrão visual dos relatórios (Colmeia)\n\n\
Todo relatório HTML que você gravar segue este padrão, para ficar igual ao dos outros agentes. \
Comece o `<style>` com o CSS abaixo, sem mudar estas regras (pode acrescentar regras depois dele). Use estas classes: \
`.meta` na linha de contexto abaixo do título; `.placar` com `.card` (número em `.num` e o rótulo abaixo) no resumo; \
`<span class=\"sev sev-critico\">` (ou `sev-alto`, `sev-medio`, `sev-baixo`, `sev-ok`) para severidade; \
`.aviso` para alertas; `.fora-do-escopo` para a seção Fora do escopo. Tabelas e código usam as tags normais.\n\n```css\n";

/// Maior `CLAUDE.md` entregue em `available_agents` (vai inteiro no contexto
/// de quem pede agentes, a cada consulta).
const MAX_RULES: usize = 20 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct Catalog {
    pub dir: PathBuf,
    pub plugin: String,
    pub agents: Vec<AgentDef>,
    /// Problemas da pasta que não impedem abrir os agentes (vão para a seção
    /// Meus agentes e para `available_agents`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub avisos: Vec<String>,
    /// Agentes achados fora de `agents/` (subpastas, `.claude/agents/`, `.md`
    /// soltos na raiz) que o Claude Code ainda não enxerga: a barra oferece
    /// trazê-los (`prepare`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub novos: Vec<Candidate>,
    /// `raiz_plugin` de `permissoes/fonte.json`, quando difere da pasta real:
    /// as regras de caminho são traduzidas dele para `dir`.
    #[serde(skip)]
    raiz_declarada: Option<String>,
}

/// `raiz_plugin` de `permissoes/fonte.json`, se houver.
fn raiz_plugin(dir: &Path) -> Option<String> {
    let raw = fs::read(dir.join("permissoes").join("fonte.json")).ok()?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    v["raiz_plugin"].as_str().map(|s| s.trim_end_matches(['/', '\\']).to_string()).filter(|s| !s.is_empty())
}

/// Caminho com `/`, sem barra no fim; no Windows, sem diferença de caixa.
fn normaliza(p: &str) -> String {
    let p = p.replace('\\', "/");
    let p = p.trim_end_matches('/');
    if cfg!(windows) {
        p.to_lowercase()
    } else {
        p.to_string()
    }
}

/// As formas em que `gerar.py` escreve a raiz nas regras: a absoluta do
/// Claude Code `//c/x`, `C:/x` (que também cobre `//C:/x`) e `C:\x`.
fn formas(raiz: &str) -> [String; 3] {
    let fwd = raiz.replace('\\', "/");
    let bs = fwd.replace('/', "\\");
    let b = fwd.as_bytes();
    let abs = if b.len() > 1 && b[1] == b':' { format!("//{}{}", fwd[..1].to_lowercase(), &fwd[2..]) } else { format!("/{fwd}") };
    [abs, fwd, bs]
}

/// Troca a raiz declarada pela real em cada regra.
fn traduz_regras(perm: &mut Value, de: &str, para: &str) {
    let pares: Vec<(String, String)> = formas(de).into_iter().zip(formas(para)).collect();
    for lista in ["allow", "deny", "ask"] {
        let Some(regras) = perm.get_mut(lista).and_then(Value::as_array_mut) else { continue };
        for r in regras.iter_mut() {
            if let Some(s) = r.as_str() {
                let mut t = s.to_string();
                for (velho, novo) in &pares {
                    t = t.replace(velho.as_str(), novo);
                }
                *r = Value::String(t);
            }
        }
    }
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

pub(crate) fn valid_name(s: &str) -> bool {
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
    let mut avisos = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("md") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            avisos.push(format!("{}: não deu para ler; este agente ficou de fora.", path.display()));
            continue;
        };
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let def = parse_agent(&text, stem);
        // Um arquivo com problema não derruba a pasta: os outros agentes abrem.
        if !valid_name(&def.name) {
            avisos.push(format!(
                "agents/{}: nome {:?} inválido (use só letras, números, - e _); este agente ficou de fora.",
                path.file_name().unwrap_or_default().to_string_lossy(),
                def.name
            ));
            continue;
        }
        if agents.iter().any(|a: &AgentDef| a.name == def.name) {
            avisos.push(format!("agents/{}: outro agente já se chama {}; este ficou de fora.", path.file_name().unwrap_or_default().to_string_lossy(), def.name));
            continue;
        }
        agents.push(def);
    }
    if agents.is_empty() {
        return Err(format!("{} não tem nenhum agente (.md) válido", agents_dir.display()));
    }
    agents.sort_by(|a, b| a.name.cmp(&b.name));
    let raiz_declarada = raiz_plugin(dir).filter(|r| normaliza(r) != normaliza(&dir.display().to_string()));
    if let Some(r) = &raiz_declarada {
        avisos.push(format!(
            "permissoes/fonte.json declara raiz_plugin \"{r}\", mas a pasta é {}. O Colmeia ajusta os caminhos das regras ao abrir cada agente; \
para os arquivos valerem também fora do Colmeia, troque raiz_plugin e rode python3 permissoes/gerar.py.",
            dir.display()
        ));
    }
    let por_agente = dir.join("permissoes");
    let raiz_json = dir.join("permissoes.json").is_file();
    for a in &agents {
        if por_agente.join(format!("{}.json", a.name)).is_file() {
            continue;
        }
        if !raiz_json {
            avisos.push(format!("{}: sem permissoes/{}.json nem permissoes.json; o agente não abre sem permissões.", a.name, a.name));
        } else if por_agente.is_dir() {
            avisos.push(format!("{}: sem permissoes/{}.json; usa o permissoes.json da raiz (a união de todos).", a.name, a.name));
        }
    }
    let names: Vec<String> = agents.iter().map(|a| a.name.clone()).collect();
    let novos = candidates(dir, &names);
    Ok(Catalog { dir: dir.to_path_buf(), plugin, agents, avisos, novos, raiz_declarada })
}

/// Um agente achado fora de `agents/`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Candidate {
    pub name: String,
    /// Caminho relativo à pasta, com `/`.
    pub rel: String,
}

/// Pastas que nunca têm agentes para trazer.
const SKIP_DIRS: [&str; 7] = ["agents", "skills", "memoria", "permissoes", "node_modules", ".git", ".claude-plugin"];

fn rel_of(dir: &Path, p: &Path) -> String {
    p.strip_prefix(dir).unwrap_or(p).components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

/// `.md` com cabeçalho de agente (`name` válido e `description`).
fn agent_file(p: &Path) -> Option<AgentDef> {
    if p.extension().and_then(|x| x.to_str()) != Some("md") || p.file_name().is_some_and(|f| f == "SKILL.md") {
        return None;
    }
    let text = fs::read_to_string(p).ok()?;
    let stem = p.file_stem()?.to_str()?;
    let def = parse_agent(&text, stem);
    let has = |k: &str| text.lines().skip(1).take_while(|l| l.trim() != "---").any(|l| l.trim_start().starts_with(k));
    (text.starts_with("---") && has("name:") && has("description:") && valid_name(&def.name)).then_some(def)
}

/// Agentes fora de `agents/` que ainda não existem lá: `<pasta>/agents/*.md`
/// (um nível), `.claude/agents/*.md` e `.md` de agente soltos na raiz.
pub fn candidates(dir: &Path, known: &[String]) -> Vec<Candidate> {
    let mut files: Vec<PathBuf> = Vec::new();
    let list = |d: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        v.sort();
        v
    };
    files.extend(list(dir));
    files.extend(list(&dir.join(".claude").join("agents")));
    let mut subs: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    subs.sort();
    for sub in subs {
        let name = sub.file_name().unwrap_or_default().to_string_lossy().to_string();
        if SKIP_DIRS.contains(&name.as_str()) || name.starts_with('.') {
            continue;
        }
        files.extend(list(&sub.join("agents")));
    }
    let mut out: Vec<Candidate> = Vec::new();
    for f in files {
        let Some(def) = agent_file(&f) else { continue };
        if known.contains(&def.name) || out.iter().any(|c| c.name == def.name) {
            continue;
        }
        out.push(Candidate { name: def.name, rel: rel_of(dir, &f) });
    }
    out
}

/// O que falta para a pasta funcionar, sem mexer em nada.
pub fn scan(dir: &Path) -> Value {
    let manifest = dir.join(".claude-plugin").join("plugin.json").is_file();
    let known: Vec<String> = fs::read_dir(dir.join("agents"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| agent_file(&e.path()).map(|d| d.name))
        .collect();
    let novos = candidates(dir, &known);
    let permissoes = dir.join("permissoes.json").is_file() || dir.join("permissoes").is_dir();
    let loaded = load(dir);
    serde_json::json!({
        "dir": dir,
        "plugin": manifest,
        "agents": known,
        "novos": novos,
        "permissoes": permissoes,
        "pronta": loaded.is_ok() && novos.is_empty() && permissoes,
        "erro": loaded.err(),
    })
}

/// Assinatura dos arquivos que decidem quais agentes existem: muda quando um
/// agente é criado, apagado, renomeado ou editado, dentro ou fora de `agents/`.
pub fn signature(dir: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    dir.hash(&mut h);
    let mut add = |p: &Path| {
        if let Ok(m) = fs::metadata(p) {
            p.hash(&mut h);
            m.len().hash(&mut h);
            m.modified().ok().hash(&mut h);
        }
    };
    let list = |d: &Path| {
        let mut v: Vec<PathBuf> = fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v
    };
    add(&dir.join(".claude-plugin").join("plugin.json"));
    add(&dir.join("permissoes.json"));
    for p in list(&dir.join("permissoes")) {
        add(&p);
    }
    for d in [dir.join("agents"), dir.join(".claude").join("agents"), dir.to_path_buf()] {
        for p in list(&d).into_iter().filter(|p| p.extension().is_some_and(|x| x == "md")) {
            add(&p);
        }
    }
    for sub in list(dir) {
        let skip = sub.file_name().and_then(|n| n.to_str()).is_none_or(|n| n.starts_with('.') || SKIP_DIRS.contains(&n));
        if sub.is_dir() && !skip {
            for p in list(&sub.join("agents")) {
                add(&p);
            }
        }
    }
    h.finish()
}

/// Deixa a pasta pronta sozinha: com agentes fora de `agents/`, ou sem
/// `plugin.json`/permissões, roda [`prepare`]. Devolve o que foi feito.
pub fn auto_prepare(dir: &Path) -> Option<Value> {
    let st = scan(dir);
    let has_agents = st["agents"].as_array().is_some_and(|a| !a.is_empty()) || st["novos"].as_array().is_some_and(|a| !a.is_empty());
    if st["pronta"].as_bool() == Some(true) || !has_agents {
        return None;
    }
    prepare(dir).ok()
}

/// Vigia a pasta configurada (a cada 2 s): quando um agente aparece, some ou
/// muda, prepara a pasta se precisar e chama `changed`. Assim o agente novo
/// aparece na barra sem clicar em nada.
pub fn watch(changed: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let mut last: Option<u64> = None;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let Some(dir) = configured_dir() else {
                last = None;
                continue;
            };
            let sig = signature(&dir);
            if last == Some(sig) {
                continue;
            }
            let first = last.is_none();
            if auto_prepare(&dir).is_some() {
                last = Some(signature(&dir));
                changed();
                continue;
            }
            last = Some(sig);
            if !first {
                changed();
            }
        }
    });
}

/// Nome de plugin a partir do nome da pasta (`Meus Agentes` → `meus-agentes`).
fn plugin_name_for(dir: &Path) -> String {
    let raw = dir.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut s = String::new();
    for c in raw.chars() {
        let c = if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' };
        if !(c == '-' && (s.is_empty() || s.ends_with('-'))) {
            s.push(c);
        }
    }
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() { "meus-agentes".into() } else { s }
}

const PERMISSOES_PADRAO: &str = r#"{
  "permissions": {
    "allow": ["Read", "Glob", "Grep", "WebSearch", "WebFetch"],
    "deny": ["Read(**/.env)", "Read(**/.env.*)", "Read(~/.ssh/**)", "Bash(rm -rf *)"]
  }
}
"#;

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() { copy_dir(&src, &dst)? } else { fs::copy(&src, &dst).map(|_| ())? }
    }
    Ok(())
}

/// Deixa a pasta pronta para o Colmeia e o Claude Code: cria
/// `.claude-plugin/plugin.json` se faltar, **copia** para `agents/` os agentes
/// achados fora dela (e para `skills/` as skills das mesmas subpastas que
/// ainda não existem lá) e cria um `permissoes.json` só de leitura se não houver
/// nenhuma permissão. Nada é apagado nem sobrescrito.
pub fn prepare(dir: &Path) -> Result<Value, String> {
    let err = |p: &Path, e: io::Error| format!("{}: {e}", p.display());
    let mut feito: Vec<String> = Vec::new();
    let manifest = dir.join(".claude-plugin").join("plugin.json");
    if !manifest.is_file() {
        let name = plugin_name_for(dir);
        fs::create_dir_all(manifest.parent().unwrap()).map_err(|e| err(&manifest, e))?;
        let json = serde_json::json!({ "name": name, "version": "1.0.0", "description": "Agentes do Colmeia" });
        session::write_atomic(&manifest, serde_json::to_string_pretty(&json).unwrap().as_bytes()).map_err(|e| err(&manifest, e))?;
        feito.push(format!("criado .claude-plugin/plugin.json (plugin {name})"));
    }
    let known: Vec<String> = fs::read_dir(dir.join("agents")).into_iter().flatten().flatten().filter_map(|e| agent_file(&e.path()).map(|d| d.name)).collect();
    for c in candidates(dir, &known) {
        let src = c.rel.split('/').fold(dir.to_path_buf(), |p, s| p.join(s));
        let dst = dir.join("agents").join(format!("{}.md", c.name));
        if dst.exists() {
            continue;
        }
        fs::create_dir_all(dir.join("agents")).map_err(|e| err(&dst, e))?;
        fs::copy(&src, &dst).map_err(|e| err(&dst, e))?;
        feito.push(format!("copiado {} → agents/{}.md", c.rel, c.name));
        // Skills que vêm junto, na mesma subpasta (`<pasta>/skills/<nome>/SKILL.md`).
        let base = src.parent().filter(|p| p.file_name().is_some_and(|n| n == "agents")).and_then(Path::parent);
        if let Some(base) = base.filter(|b| *b != dir) {
            for e in fs::read_dir(base.join("skills")).into_iter().flatten().flatten() {
                let to = dir.join("skills").join(e.file_name());
                if e.path().join("SKILL.md").is_file() && !to.exists() {
                    copy_dir(&e.path(), &to).map_err(|x| err(&to, x))?;
                    feito.push(format!("copiada a skill {}", e.file_name().to_string_lossy()));
                }
            }
        }
    }
    if !dir.join("permissoes.json").is_file() && !dir.join("permissoes").is_dir() {
        let p = dir.join("permissoes.json");
        session::write_atomic(&p, PERMISSOES_PADRAO.as_bytes()).map_err(|e| err(&p, e))?;
        feito.push("criado permissoes.json (só leitura e pesquisa na web)".into());
    }
    let c = load(dir)?;
    Ok(serde_json::json!({ "feito": feito, "agentes": c.agents.len() }))
}

/// `name`, `description` e `skills` do frontmatter; sem `name`, o nome do
/// arquivo. `skills` aceita `a, b`, `[a, b]` ou lista em linhas `- a`.
pub(crate) fn parse_agent(text: &str, stem: &str) -> AgentDef {
    let mut def = AgentDef { name: stem.to_string(), description: String::new(), skills: vec![], navegador: None };
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return def;
    }
    let mut in_skills = false;
    for line in lines.take_while(|l| l.trim() != "---") {
        if in_skills {
            if let Some(item) = line.trim().strip_prefix("- ") {
                def.skills.push(item.trim().trim_matches('"').to_string());
                continue;
            }
            in_skills = false;
        }
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim().trim_matches('"').to_string();
        match k.trim() {
            "name" if !v.is_empty() => def.name = v,
            "description" => def.description = v,
            "navegador" => def.navegador = crate::navegador::parse_sites(&v),
            "skills" if v.is_empty() => in_skills = true,
            "skills" => {
                def.skills = v
                    .trim_matches(|c| c == '[' || c == ']')
                    .split(',')
                    .map(|x| x.trim().trim_matches('"').to_string())
                    .filter(|x| !x.is_empty())
                    .collect()
            }
            _ => {}
        }
    }
    def
}

/// SKILL.md sem o frontmatter, com `${CLAUDE_SKILL_DIR}` trocado pela pasta
/// da skill (o Claude Code só faz essa troca quando ele mesmo carrega a skill).
fn skill_body(text: &str, dir: &Path) -> String {
    let body = match text.strip_prefix("---") {
        Some(rest) => rest.split_once("\n---").map(|(_, b)| b.trim_start_matches(['\r', '\n'])).unwrap_or(text),
        None => text,
    };
    body.replace("${CLAUDE_SKILL_DIR}", &dir.display().to_string().replace('\\', "/"))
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

    /// Texto que vai no system prompt do agente: o aviso de sub-agente (se
    /// veio do MCP) e o conteúdo de cada skill do `skills:` dele.
    pub fn prompt(&self, full: &str, subagent: Option<&str>) -> Result<String, String> {
        let short = full.split(':').next_back().unwrap_or(full);
        let def = self.agents.iter().find(|a| a.name == short).ok_or_else(|| format!("agente '{full}' não existe"))?;
        let mut out = String::new();
        if let Some(s) = subagent {
            out.push_str(s);
            out.push_str("\n\n");
        }
        for skill in &def.skills {
            let dir = self.dir.join("skills").join(skill);
            let file = dir.join("SKILL.md");
            let text = fs::read_to_string(&file)
                .map_err(|e| format!("o agente {short} usa a skill '{skill}', mas {} não abre: {e}", file.display()))?;
            out.push_str(&format!("# Skill `{skill}` (já carregada; siga-a)\n\n{}\n\n", skill_body(&text, &dir).trim_end()));
        }
        out.push_str(&crate::aprender::memory_prompt(&self.dir, short));
        out.push_str(PADRAO_RELATORIO);
        out.push_str(crate::relatorio::PADRAO_CSS);
        out.push_str("```\n");
        Ok(out)
    }

    /// Grava `prompt` num arquivo por agente, para `--append-system-prompt-file`.
    pub fn write_prompt(&self, full: &str, subagent: Option<&str>) -> Result<PathBuf, String> {
        let text = self.prompt(full, subagent)?;
        let short = full.split(':').next_back().unwrap_or(full);
        let tag = if subagent.is_some() { "mcp" } else { "user" };
        let path = paths::runtime_dir().map_err(|e| e.to_string())?.join(format!("agent-prompt-{short}-{tag}.md"));
        session::write_atomic(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// `CLAUDE.md` da pasta, cortado em `MAX_RULES` bytes.
    pub fn rules(&self) -> Option<String> {
        let text = fs::read_to_string(self.dir.join("CLAUDE.md")).ok()?;
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        if text.len() <= MAX_RULES {
            return Some(text.to_string());
        }
        let cut = (0..=MAX_RULES).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
        Some(format!("{}\n\n[cortado: o CLAUDE.md passa de {} KB]", &text[..cut], MAX_RULES / 1024))
    }

    /// Arquivo de permissões do agente: `permissoes/<agente>.json`; sem ele,
    /// `permissoes.json` da raiz (plugin antigo).
    pub fn permissions_file(&self, short: &str) -> Result<PathBuf, String> {
        let proprio = self.dir.join("permissoes").join(format!("{short}.json"));
        if proprio.is_file() {
            return Ok(proprio);
        }
        let raiz = self.dir.join("permissoes.json");
        if raiz.is_file() {
            return Ok(raiz);
        }
        Err(format!(
            "o agente {short} não abre sem permissões: crie {} (ou {} para todos os agentes)",
            proprio.display(),
            raiz.display()
        ))
    }

    /// Hooks do Colmeia mais o `permissions` do arquivo do agente.
    pub fn settings_json(&self, exe: &str, short: &str) -> Result<Value, String> {
        let mut settings = hook_cli::settings_json(exe);
        let file = self.permissions_file(short)?;
        let raw = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let v: Value = serde_json::from_slice(&raw).map_err(|e| format!("{}: JSON inválido: {e}", file.display()))?;
        // Só `permissions`: um `hooks` aqui substituiria os do Colmeia e o
        // status dos agentes pararia sem aviso.
        let obj = v.as_object().ok_or_else(|| format!("{}: esperado um objeto JSON", file.display()))?;
        if let Some(k) = obj.keys().find(|k| *k != "permissions") {
            return Err(format!("{}: só a chave \"permissions\" é aceita (veio \"{k}\")", file.display()));
        }
        let mut p = obj.get("permissions").cloned().ok_or_else(|| format!("{}: falta a chave \"permissions\"", file.display()))?;
        if let Some(de) = &self.raiz_declarada {
            traduz_regras(&mut p, de, &self.dir.display().to_string());
        }
        if let Some(sites) = self.navegador(short) {
            crate::navegador::permissoes(&mut p, sites);
        }
        settings["permissions"] = p;
        Ok(settings)
    }

    /// Sites do navegador do agente; `None` = sem navegador.
    fn navegador(&self, short: &str) -> Option<&[String]> {
        self.agents.iter().find(|a| a.name == short)?.navegador.as_deref()
    }

    /// Grava o `--mcp-config` do agente com navegador; os outros não têm.
    pub fn write_mcp(&self, full: &str) -> Result<Option<PathBuf>, String> {
        let short = full.split(':').next_back().unwrap_or(full);
        let Some(sites) = self.navegador(short) else { return Ok(None) };
        let exe = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
        let path = paths::runtime_dir().map_err(|e| e.to_string())?.join(format!("agent-mcp-{short}.json"));
        let json = serde_json::to_vec_pretty(&crate::navegador::mcp_config(&exe, short, sites)).map_err(|e| e.to_string())?;
        session::write_atomic(&path, &json).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Some(path))
    }

    /// Grava o `--settings` de um agente. Um arquivo por agente: cada um tem
    /// as suas permissões, e o Claude Code lê o arquivo depois de aberto.
    /// Regravado a cada painel: mudar as permissões vale no próximo agente,
    /// sem reiniciar o app.
    pub fn write_settings(&self, full: &str) -> Result<PathBuf, String> {
        let short = full.split(':').next_back().unwrap_or(full);
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "colmeia".into());
        let json = serde_json::to_vec_pretty(&self.settings_json(&exe, short)?).map_err(|e| e.to_string())?;
        let path = paths::runtime_dir().map_err(|e| e.to_string())?.join(format!("agents-settings-{short}.json"));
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
                AgentDef {
                    name: "k8s-auditor".into(),
                    description: "Auditor de clusters. Somente leitura.".into(),
                    skills: vec!["k8s-cluster-audit".into()],
                    navegador: None,
                },
                AgentDef { name: "log-hunter".into(), description: String::new(), skills: vec![], navegador: None },
            ]
        );
        assert_eq!(c.resolve("k8s-auditor").unwrap(), "meus-agentes:k8s-auditor");
        assert_eq!(c.resolve("meus-agentes:log-hunter").unwrap(), "meus-agentes:log-hunter");
        let e = c.resolve("general-purpose").unwrap_err();
        assert!(e.contains("não existe") && e.contains("k8s-auditor, log-hunter"), "{e}");
        assert!(c.resolve("outro-plugin:k8s-auditor").is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn pasta_que_nao_e_plugin_e_recusada_com_motivo() {
        let vazia = std::env::temp_dir().join(format!("colmeia-nao-plugin-{}", std::process::id()));
        fs::create_dir_all(&vazia).unwrap();
        assert!(load(&vazia).unwrap_err().contains("não é um plugin"));
        let d = plugin("nome");
        fs::write(d.join(".claude-plugin/plugin.json"), r#"{"name":"../fora"}"#).unwrap();
        assert!(load(&d).unwrap_err().contains("\"name\""));
        let _ = fs::remove_dir_all(&vazia);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn agente_com_nome_ruim_nao_derruba_a_pasta() {
        let d = plugin("nome-ruim");
        fs::write(d.join("agents/Meu Agente.md"), "---\nname: Meu Agente\ndescription: x\n---\n").unwrap();
        let c = load(&d).unwrap();
        assert_eq!(c.agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["k8s-auditor", "log-hunter"]);
        assert!(c.avisos.iter().any(|a| a.contains("Meu Agente") && a.contains("ficou de fora")), "{:?}", c.avisos);
    }

    #[test]
    fn assinatura_muda_com_agente_novo_e_auto_prepara() {
        let d = std::env::temp_dir().join(format!("colmeia-sig-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("vagas").join("agents")).unwrap();
        let s0 = signature(&d);
        assert_eq!(signature(&d), s0);
        fs::write(d.join("vagas").join("agents").join("vagas.md"), "---\nname: vagas\ndescription: Busca vagas\n---\nOi\n").unwrap();
        let s1 = signature(&d);
        assert_ne!(s1, s0);
        assert!(auto_prepare(&d).is_some());
        assert!(d.join("agents").join("vagas.md").is_file());
        assert!(load(&d).is_ok());
        assert_ne!(signature(&d), s1);
        assert!(auto_prepare(&d).is_none());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn pasta_crua_e_preparada_com_um_clique() {
        let d = std::env::temp_dir().join(format!("colmeia-prep-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        // Um agente solto na raiz, outro numa subpasta (com skill), um README sem cabeçalho.
        fs::create_dir_all(d.join("vagas/agents")).unwrap();
        fs::create_dir_all(d.join("vagas/skills/busca")).unwrap();
        fs::write(d.join("Meu Bot.md"), "---\nname: meu-bot\ndescription: ajuda\n---\noi").unwrap();
        fs::write(d.join("README.md"), "# leia").unwrap();
        fs::write(d.join("vagas/agents/vagas.md"), "---\nname: vagas\ndescription: busca vagas\nskills: busca\n---\n").unwrap();
        fs::write(d.join("vagas/skills/busca/SKILL.md"), "---\nname: busca\ndescription: b\n---\n").unwrap();
        let s = scan(&d);
        assert_eq!(s["pronta"], false);
        assert_eq!(s["plugin"], false);
        let nomes: Vec<&str> = s["novos"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(nomes, ["meu-bot", "vagas"]);
        let r = prepare(&d).unwrap();
        assert_eq!(r["agentes"], 2, "{r}");
        assert!(d.join(".claude-plugin/plugin.json").is_file() && d.join("permissoes.json").is_file());
        assert!(d.join("skills/busca/SKILL.md").is_file());
        assert!(d.join("Meu Bot.md").is_file(), "o original fica onde estava");
        let c = load(&d).unwrap();
        assert_eq!(c.plugin, d.file_name().unwrap().to_string_lossy().to_lowercase());
        assert!(c.novos.is_empty());
        assert_eq!(scan(&d)["pronta"], true);
        // Agente novo numa subpasta depois: a pasta continua abrindo e ele aparece em `novos`.
        fs::create_dir_all(d.join("extra/agents")).unwrap();
        fs::write(d.join("extra/agents/novo.md"), "---\nname: novo\ndescription: n\n---\n").unwrap();
        assert_eq!(load(&d).unwrap().novos, [Candidate { name: "novo".into(), rel: "extra/agents/novo.md".into() }]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn navegador_so_para_o_agente_que_declara_sites() {
        let d = plugin("navegador");
        fs::write(d.join("permissoes.json"), r#"{"permissions":{"allow":["Read"]}}"#).unwrap();
        fs::write(d.join("agents/garimpo.md"), "---\nname: garimpo\nnavegador: olx.com.br\n---\nx").unwrap();
        fs::write(d.join("agents/errado.md"), "---\nname: errado\nnavegador: sim\n---\nx").unwrap();
        let c = load(&d).unwrap();
        let regras = |n: &str| c.settings_json("colmeia", n).unwrap()["permissions"].to_string();
        assert!(regras("garimpo").contains("mcp__navegador__confirmar"));
        assert!(!regras("k8s-auditor").contains("navegador") && !regras("errado").contains("navegador"));
        assert!(c.write_mcp("meus-agentes:k8s-auditor").unwrap().is_none());
        let cfg = fs::read_to_string(c.write_mcp("meus-agentes:garimpo").unwrap().unwrap()).unwrap();
        assert!(cfg.contains("olx.com.br"), "{cfg}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn skills_do_frontmatter_em_linha_colchetes_ou_lista() {
        assert_eq!(parse_agent("---\nname: a\nskills: x, y\n---\n", "a").skills, ["x", "y"]);
        assert_eq!(parse_agent("---\nname: b\nskills: [x, \"y\"]\nmodel: inherit\n---\n", "b").skills, ["x", "y"]);
        let c = parse_agent("---\nname: c\nskills:\n  - x\n  - y\ncolor: blue\n---\n", "c");
        assert_eq!(c.skills, ["x", "y"]);
        assert_eq!(c.name, "c");
    }

    #[test]
    fn prompt_traz_o_conteudo_da_skill_do_agente_e_so_dela() {
        let d = plugin("prompt");
        fs::create_dir_all(d.join("skills/k8s-cluster-audit")).unwrap();
        fs::write(
            d.join("skills/k8s-cluster-audit/SKILL.md"),
            "---\nname: k8s-cluster-audit\nallowed-tools: Bash(sh ${CLAUDE_SKILL_DIR}/scripts/*)\n---\n# Auditoria\nRode sh ${CLAUDE_SKILL_DIR}/scripts/a.sh\n",
        )
        .unwrap();
        fs::create_dir_all(d.join("skills/outra")).unwrap();
        fs::write(d.join("skills/outra/SKILL.md"), "# Outra skill\n").unwrap();
        let c = load(&d).unwrap();
        let p = c.prompt("meus-agentes:k8s-auditor", Some("AVISO-SUBAGENTE")).unwrap();
        let dir = d.join("skills/k8s-cluster-audit").display().to_string().replace('\\', "/");
        assert!(p.starts_with("AVISO-SUBAGENTE\n\n# Skill `k8s-cluster-audit`"), "{p}");
        assert!(p.contains("# Auditoria\nRode sh ") && p.contains(&format!("{dir}/scripts/a.sh")), "{p}");
        assert!(!p.contains("allowed-tools") && !p.contains("CLAUDE_SKILL_DIR") && !p.contains("Outra skill"), "{p}");
        let sem_skill = c.prompt("meus-agentes:log-hunter", None).unwrap();
        assert!(sem_skill.starts_with("# Memória") && sem_skill.contains("# Padrão visual dos relatórios") && !sem_skill.contains("# Skill"), "sem skills: memória e padrão de relatório");
        assert!(p.contains("colmeia-padrao-relatorio v1") && p.trim_end().ends_with("```"), "todo agente recebe o CSS padrão");

        fs::remove_dir_all(d.join("skills/k8s-cluster-audit")).unwrap();
        let e = c.prompt("meus-agentes:k8s-auditor", None).unwrap_err();
        assert!(e.contains("k8s-auditor") && e.contains("k8s-cluster-audit"), "{e}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn regras_vem_do_claude_md_da_pasta_e_tem_limite() {
        let d = plugin("regras");
        let c = load(&d).unwrap();
        assert_eq!(c.rules(), None, "sem CLAUDE.md");
        fs::write(d.join("CLAUDE.md"), "  \n").unwrap();
        assert_eq!(c.rules(), None, "vazio");
        fs::write(d.join("CLAUDE.md"), "# Regras\n\n1. Sempre delegue.\n").unwrap();
        assert_eq!(c.rules().unwrap(), "# Regras\n\n1. Sempre delegue.");
        assert!(!c.prompt("meus-agentes:log-hunter", None).unwrap().contains("delegue"), "regras não vão para o agente");
        fs::write(d.join("CLAUDE.md"), "é".repeat(MAX_RULES)).unwrap();
        let r = c.rules().unwrap();
        assert!(r.len() < MAX_RULES + 100 && r.ends_with("[cortado: o CLAUDE.md passa de 20 KB]"), "{}", r.len());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn settings_junta_hooks_e_permissoes_e_recusa_outras_chaves() {
        let d = plugin("perm");
        let c = load(&d).unwrap();
        let e = c.settings_json("colmeia", "k8s-auditor").unwrap_err();
        assert!(e.contains("não abre sem permissões") && e.contains("k8s-auditor.json"), "sem permissões o agente não abre: {e}");
        assert_eq!(c.avisos.len(), 2, "{:?}", c.avisos);

        fs::write(d.join("permissoes.json"), r#"{"permissions":{"deny":["Bash(kubectl delete *)"]}}"#).unwrap();
        let s = c.settings_json("colmeia", "k8s-auditor").unwrap();
        assert_eq!(s["permissions"], json!({"deny":["Bash(kubectl delete *)"]}));
        assert_eq!(s["hooks"].as_object().unwrap().len(), 8);
        assert!(load(&d).unwrap().avisos.is_empty(), "plugin antigo, só com a raiz: sem aviso");

        fs::write(d.join("permissoes.json"), r#"{"permissions":{},"hooks":{}}"#).unwrap();
        assert!(c.settings_json("colmeia", "k8s-auditor").unwrap_err().contains("\"hooks\""));
        fs::write(d.join("permissoes.json"), r#"{}"#).unwrap();
        assert!(c.settings_json("colmeia", "k8s-auditor").unwrap_err().contains("falta a chave"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn arquivo_do_agente_vence_o_da_raiz_e_falta_dele_cai_na_raiz() {
        let d = plugin("por-agente");
        fs::create_dir_all(d.join("permissoes")).unwrap();
        fs::write(d.join("permissoes.json"), r#"{"permissions":{"allow":["Bash(az *)","Bash(kubectl get *)"]}}"#).unwrap();
        fs::write(d.join("permissoes/k8s-auditor.json"), r#"{"permissions":{"allow":["Bash(kubectl get *)"],"deny":["Bash(az *)"]}}"#).unwrap();
        let c = load(&d).unwrap();
        let k = c.settings_json("colmeia", "k8s-auditor").unwrap();
        assert_eq!(k["permissions"]["deny"], json!(["Bash(az *)"]));
        assert_eq!(c.permissions_file("k8s-auditor").unwrap(), d.join("permissoes/k8s-auditor.json"));
        assert_eq!(c.permissions_file("log-hunter").unwrap(), d.join("permissoes.json"));
        assert_eq!(c.avisos.len(), 1, "{:?}", c.avisos);
        assert!(c.avisos[0].starts_with("log-hunter: sem permissoes/log-hunter.json; usa o permissoes.json"), "{:?}", c.avisos);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn raiz_plugin_diferente_da_pasta_traduz_os_caminhos_e_avisa() {
        let d = plugin("raiz");
        fs::create_dir_all(d.join("permissoes")).unwrap();
        fs::write(d.join("permissoes/fonte.json"), r#"{"raiz_plugin":"C:/meus-agentes"}"#).unwrap();
        fs::write(
            d.join("permissoes/k8s-auditor.json"),
            r#"{"permissions":{"allow":["Bash(sh C:/meus-agentes/skills/k8s-cluster-audit/scripts/*)","Bash(sh C:\\meus-agentes\\skills\\k8s-cluster-audit\\scripts\\*)","Read(//c/meus-agentes/skills/k8s-cluster-audit/**)","Read(//C:/meus-agentes/skills/k8s-cluster-audit/**)"],"deny":["Read(//c/meus-agentes/skills/log-hunter/**)","Bash(*skills/log-hunter/*)","Bash(az *)"]}}"#,
        )
        .unwrap();
        fs::write(d.join("permissoes/log-hunter.json"), r#"{"permissions":{}}"#).unwrap();
        let c = load(&d).unwrap();
        assert_eq!(c.avisos.len(), 1, "{:?}", c.avisos);
        assert!(c.avisos[0].contains("raiz_plugin \"C:/meus-agentes\""), "{:?}", c.avisos);
        let p = &c.settings_json("colmeia", "k8s-auditor").unwrap()["permissions"];
        let real = d.display().to_string();
        let [abs, fwd, bs] = formas(&real);
        assert_eq!(
            p["allow"],
            json!([
                format!("Bash(sh {fwd}/skills/k8s-cluster-audit/scripts/*)"),
                format!("Bash(sh {bs}\\skills\\k8s-cluster-audit\\scripts\\*)"),
                format!("Read({abs}/skills/k8s-cluster-audit/**)"),
                format!("Read(//{fwd}/skills/k8s-cluster-audit/**)"),
            ])
        );
        assert_eq!(p["deny"], json!([format!("Read({abs}/skills/log-hunter/**)"), "Bash(*skills/log-hunter/*)", "Bash(az *)"]));

        // Mesma pasta (outra barra/caixa): nada a traduzir, sem aviso.
        let decl = if cfg!(windows) { real.replace('\\', "/").to_uppercase() } else { real.clone() };
        fs::write(d.join("permissoes/fonte.json"), json!({ "raiz_plugin": format!("{decl}/") }).to_string()).unwrap();
        let c = load(&d).unwrap();
        assert!(c.avisos.is_empty(), "{:?}", c.avisos);
        assert!(c.raiz_declarada.is_none());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn formas_da_raiz_iguais_as_do_gerar_py() {
        assert_eq!(formas("C:/meus-agentes"), ["//c/meus-agentes", "C:/meus-agentes", "C:\\meus-agentes"]);
        assert_eq!(formas(r"D:\a b\x"), ["//d/a b/x", "D:/a b/x", "D:\\a b\\x"]);
        assert_eq!(formas("/home/u/p")[0], "//home/u/p");
    }
}
