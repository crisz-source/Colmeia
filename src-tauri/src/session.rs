//! Sessão salva: layout e painéis abertos, para reabrir o Colmeia como
//! estava. Fica em `$XDG_DATA_HOME/colmeia` (padrão `~/.local/share`).
//!
//! O Claude volta com `claude --resume <id>` (a conversa é do próprio
//! Claude Code); os shells voltam com o conteúdo da tela salvo.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::app::{Kind, Origin};

const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedPane {
    pub old_id: u64,
    pub kind: Kind,
    pub origin: Origin,
    pub shell: Option<String>,
    pub cwd: PathBuf,
    pub name: Option<String>,
    pub task: Option<String>,
    pub branch: Option<String>,
    pub claude_session: Option<String>,
    pub permission_mode: Option<String>,
    /// Agente do usuário (`plugin:nome`); sessões antigas não têm.
    #[serde(default)]
    pub agent: Option<String>,
    /// Arquivo com a tela do shell (só no salvamento ao fechar).
    pub history_file: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedSession {
    pub version: u32,
    /// Segundos desde 1970 (UTC).
    pub saved_at: u64,
    /// Layout do dockview (`toJSON`), com painéis `p<old_id>`.
    pub layout: Option<Value>,
    pub panes: Vec<SavedPane>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Pasta da sessão. `COLMEIA_DATA_DIR` existe para os testes.
pub fn dir() -> io::Result<PathBuf> {
    let base = match env::var_os("COLMEIA_DATA_DIR") {
        Some(d) => PathBuf::from(d),
        None => default_dir()?,
    };
    private_dir(&base)?;
    Ok(base)
}

#[cfg(unix)]
fn default_dir() -> io::Result<PathBuf> {
    match (env::var_os("XDG_DATA_HOME"), env::var_os("HOME")) {
        (Some(x), _) if !x.is_empty() => Ok(PathBuf::from(x).join("colmeia")),
        (_, Some(h)) => Ok(PathBuf::from(h).join(".local/share/colmeia")),
        _ => Err(io::Error::new(io::ErrorKind::NotFound, "sem HOME nem XDG_DATA_HOME")),
    }
}

/// Windows: `%APPDATA%\Colmeia`.
#[cfg(windows)]
fn default_dir() -> io::Result<PathBuf> {
    env::var_os("APPDATA")
        .map(|a| PathBuf::from(a).join("Colmeia"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA não definido"))
}

/// Cria a pasta só para o dono (0700 no Unix; no Windows o perfil do usuário
/// já é privado).
pub(crate) fn private_dir(d: &PathBuf) -> io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(d)
}

fn session_file() -> io::Result<PathBuf> {
    Ok(dir()?.join("session.json"))
}

fn history_dir() -> io::Result<PathBuf> {
    let d = dir()?.join("history");
    private_dir(&d)?;
    Ok(d)
}

/// Grava de forma atômica (arquivo temporário + rename): uma queda no meio
/// nunca deixa um session.json pela metade.
pub fn write_atomic(path: &PathBuf, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(&tmp, path)
}

/// Salva a sessão. `histories` (old_id → tela) só vem no salvamento ao
/// fechar; os salvamentos automáticos guardam só layout e painéis.
pub fn save(mut session: SavedSession, histories: Vec<(u64, Vec<u8>)>) -> io::Result<()> {
    if !histories.is_empty() {
        let hdir = history_dir()?;
        // Telas de sessões antigas não servem mais.
        for e in fs::read_dir(&hdir)?.flatten() {
            let _ = fs::remove_file(e.path());
        }
        for (id, bytes) in histories {
            let name = format!("pane-{id}.bin");
            write_atomic(&hdir.join(&name), &bytes)?;
            if let Some(p) = session.panes.iter_mut().find(|p| p.old_id == id) {
                p.history_file = Some(name);
            }
        }
    }
    session.version = VERSION;
    let json = serde_json::to_vec_pretty(&session).map_err(io::Error::other)?;
    write_atomic(&session_file()?, &json)
}

pub fn load() -> Option<SavedSession> {
    let s: SavedSession = serde_json::from_slice(&fs::read(session_file().ok()?).ok()?).ok()?;
    (s.version == VERSION).then_some(s)
}

pub fn history(name: &str) -> Vec<u8> {
    // Só nomes que nós mesmos gravamos: nada de caminho vindo do arquivo.
    if !name.starts_with("pane-") || name.contains('/') {
        return vec![];
    }
    history_dir().ok().and_then(|d| fs::read(d.join(name)).ok()).unwrap_or_default()
}

/// Tira a sessão do caminho (vira session.prev.json): não será oferecida
/// de novo, mas fica para recuperação manual.
pub fn discard() -> io::Result<()> {
    let f = session_file()?;
    if f.exists() {
        fs::rename(&f, f.with_file_name("session.prev.json"))?;
    }
    Ok(())
}

/// Troca os ids dos painéis no layout salvo (`p<antigo>` → `p<novo>`).
/// Devolve `None` se algum painel do layout não tem correspondente (layout
/// incompleto; a interface então arruma os painéis sozinha).
pub fn remap_layout(layout: &Value, map: &HashMap<u64, u64>) -> Option<Value> {
    let swap = |s: &str| -> Option<String> {
        let old: u64 = s.strip_prefix('p')?.parse().ok()?;
        map.get(&old).map(|new| format!("p{new}"))
    };
    let mut out = layout.clone();
    let mut ok = true;
    // Painéis: chaves e campo id.
    let panels = out.get_mut("panels")?.as_object_mut()?;
    let mut fixed = serde_json::Map::new();
    for (k, mut v) in std::mem::take(panels) {
        let Some(nk) = swap(&k) else {
            ok = false;
            continue;
        };
        v["id"] = Value::String(nk.clone());
        fixed.insert(nk, v);
    }
    *panels = fixed;
    // Grupos (folhas do grid): views e activeView.
    fn walk(node: &mut Value, swap: &dyn Fn(&str) -> Option<String>, ok: &mut bool) {
        match node.get("type").and_then(|t| t.as_str()) {
            Some("leaf") => {
                let data = &mut node["data"];
                if let Some(views) = data.get_mut("views").and_then(|v| v.as_array_mut()) {
                    for v in views.iter_mut() {
                        match v.as_str().and_then(swap) {
                            Some(n) => *v = Value::String(n),
                            None => *ok = false,
                        }
                    }
                }
                if let Some(a) = data.get("activeView").and_then(|a| a.as_str()).map(str::to_owned) {
                    match swap(&a) {
                        Some(n) => data["activeView"] = Value::String(n),
                        None => *ok = false,
                    }
                }
            }
            Some("branch") => {
                if let Some(children) = node.get_mut("data").and_then(|d| d.as_array_mut()) {
                    for c in children {
                        walk(c, swap, ok);
                    }
                }
            }
            _ => *ok = false,
        }
    }
    walk(&mut out["grid"]["root"], &swap, &mut ok);
    // Janelas destacadas e grupos flutuantes não são restaurados como tais.
    if let Some(o) = out.as_object_mut() {
        o.remove("popoutGroups");
        o.remove("floatingGroups");
    }
    ok.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn layout() -> Value {
        json!({
            "grid": { "root": { "type": "branch", "data": [
                { "type": "leaf", "data": { "id": "g1", "views": ["p3", "p4"], "activeView": "p4" }, "size": 300 },
                { "type": "leaf", "data": { "id": "g2", "views": ["p7"], "activeView": "p7" }, "size": 300 }
            ], "size": 600 }, "width": 600, "height": 400, "orientation": "HORIZONTAL" },
            "panels": { "p3": {"id": "p3", "contentComponent": "terminal", "title": "a"},
                        "p4": {"id": "p4", "contentComponent": "terminal", "title": "b"},
                        "p7": {"id": "p7", "contentComponent": "terminal", "title": "c"} },
            "popoutGroups": []
        })
    }

    #[test]
    fn remapeia_ids_em_paineis_e_grupos() {
        let map = HashMap::from([(3, 1), (4, 2), (7, 3)]);
        let out = remap_layout(&layout(), &map).unwrap();
        let leaf0 = &out["grid"]["root"]["data"][0]["data"];
        assert_eq!(leaf0["views"], json!(["p1", "p2"]));
        assert_eq!(leaf0["activeView"], "p2");
        assert_eq!(out["panels"]["p3"]["id"], "p3"); // era p7
        assert!(out["panels"].get("p4").is_none());
        assert!(out.get("popoutGroups").is_none());
    }

    #[test]
    fn layout_com_painel_que_nao_voltou_e_descartado() {
        let map = HashMap::from([(3, 1), (4, 2)]); // p7 não voltou
        assert!(remap_layout(&layout(), &map).is_none());
    }

    #[test]
    fn sessao_de_versao_com_cluster_ainda_carrega() {
        // Até a 0.5.0 cada painel gravava kube, azure e orchestrator.
        let old = json!({
            "old_id": 2, "kind": "claude", "origin": "user", "shell": null, "cwd": "/tmp",
            "name": null, "task": null, "branch": null, "claude_session": "s1", "permission_mode": "plan",
            "kube": { "context": "aks-hml", "env": "hml", "profile": "aprovacao" },
            "azure": null, "orchestrator": false, "history_file": null
        });
        let p: SavedPane = serde_json::from_value(old).unwrap();
        assert_eq!(p.claude_session.as_deref(), Some("s1"));
        assert_eq!(p.permission_mode.as_deref(), Some("plan"));
    }

    #[test]
    fn salva_e_carrega_com_historico_e_descarta() {
        let d = std::env::temp_dir().join(format!("colmeia-sess-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        // SAFETY: teste de processo único para esta variável.
        unsafe { env::set_var("COLMEIA_DATA_DIR", &d) };
        let pane = SavedPane {
            old_id: 5,
            kind: Kind::Shell,
            origin: Origin::User,
            shell: Some("/bin/bash".into()),
            cwd: "/tmp".into(),
            name: None,
            task: None,
            branch: None,
            claude_session: None,
            permission_mode: None,
            agent: None,
            history_file: None,
        };
        let s = SavedSession { version: 0, saved_at: 42, layout: Some(layout()), panes: vec![pane] };
        save(s, vec![(5, b"tela".to_vec())]).unwrap();
        let back = load().unwrap();
        assert_eq!(back.panes[0].history_file.as_deref(), Some("pane-5.bin"));
        assert_eq!(history("pane-5.bin"), b"tela");
        assert!(history("../../etc/passwd").is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(d.join("session.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        discard().unwrap();
        assert!(load().is_none());
        assert!(d.join("session.prev.json").exists());
        let _ = fs::remove_dir_all(&d);
    }
}
