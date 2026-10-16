//! Segurança para agentes apontados a um cluster Kubernetes.
//!
//! Três camadas, da mais fraca à mais forte:
//! 1. Regras de permissão do próprio Claude Code (`permissions` no arquivo
//!    passado com `--settings`) e o modo de permissão do perfil.
//! 2. A guarda deste módulo, rodada pelo `colmeia hook` no PreToolUse: lê o
//!    texto inteiro do comando, inclusive `sh -c '...'` e caminho completo do
//!    programa, que as regras do Claude Code não pegam.
//! 3. Fora do Colmeia: um usuário somente leitura no cluster (RBAC). É a
//!    única garantia contra um agente decidido (ex.: um script que chama a
//!    API direto); ver `docs/k8s/colmeia-leitura.yaml`.
//!
//! Além disso, cada painel ligado a um cluster recebe um KUBECONFIG próprio
//! com um único contexto (ver `kube.rs`).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Env {
    Prod,
    Hml,
    Dev,
}

impl Env {
    pub fn label(self) -> &'static str {
        match self {
            Env::Prod => "PROD",
            Env::Hml => "HML",
            Env::Dev => "DEV",
        }
    }

    /// Perfil quando ninguém pede outro.
    pub fn default_profile(self) -> Profile {
        match self {
            Env::Prod => Profile::Leitura,
            Env::Hml => Profile::Aprovacao,
            Env::Dev => Profile::Livre,
        }
    }

    /// Perfis permitidos. PROD só aceita leitura.
    pub fn allows(self, p: Profile) -> bool {
        self != Env::Prod || p == Profile::Leitura
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    /// Só comandos de leitura; o resto é negado sem perguntar (`dontAsk`).
    Leitura,
    /// Leitura liberada; o que altera o cluster pede aprovação ao usuário.
    Aprovacao,
    /// Sem restrição além do contexto fixo.
    Livre,
}

impl Profile {
    pub const ALL: [Profile; 3] = [Profile::Leitura, Profile::Aprovacao, Profile::Livre];

    pub fn as_str(self) -> &'static str {
        match self {
            Profile::Leitura => "leitura",
            Profile::Aprovacao => "aprovacao",
            Profile::Livre => "livre",
        }
    }

    pub fn parse(s: &str) -> Option<Profile> {
        Profile::ALL.into_iter().find(|p| p.as_str() == s)
    }
}

/// Um painel ligado a um cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KubeBinding {
    pub context: String,
    pub env: Env,
    pub profile: Profile,
}

/// Ambiente pelo nome do contexto. **Desconhecido conta como PROD**: errar
/// para o lado seguro custa só um perfil mais restrito.
pub fn classify_name(context: &str) -> Env {
    let n = context.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["prod", "prd"]) {
        Env::Prod
    } else if has(&["hml", "homolog", "stag", "stg", "qa", "uat"]) {
        Env::Hml
    } else if has(&["dev", "local", "kind", "minikube", "rancher-desktop", "docker-desktop", "k3d", "sandbox"]) {
        Env::Dev
    } else {
        Env::Prod
    }
}

/// Classificação escolhida pelo usuário, que vence a do nome. Fica em
/// `ambientes.json` na pasta de dados; só a interface grava nele (o MCP não
/// tem ferramenta para isso: um agente não pode rebaixar a PROD).
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Environments {
    #[serde(default)]
    pub contextos: BTreeMap<String, Env>,
}

fn environments_file() -> io::Result<PathBuf> {
    Ok(crate::session::dir()?.join("ambientes.json"))
}

pub fn load_environments() -> Environments {
    environments_file()
        .ok()
        .and_then(|f| fs::read(f).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_environment(context: &str, env: Env) -> io::Result<()> {
    let mut all = load_environments();
    all.contextos.insert(context.to_string(), env);
    let bytes = serde_json::to_vec_pretty(&all).map_err(io::Error::other)?;
    crate::session::write_atomic(&environments_file()?, &bytes)
}

pub fn env_of(context: &str, envs: &Environments) -> Env {
    envs.contextos.get(context).copied().unwrap_or_else(|| classify_name(context))
}

/// Ambiente e perfil de um painel. Pedir em PROD um perfil que não seja
/// leitura é recusado (não rebaixado em silêncio: quem pediu precisa saber).
pub fn resolve(context: &str, requested: Option<Profile>, envs: &Environments) -> Result<KubeBinding, String> {
    let env = env_of(context, envs);
    let profile = requested.unwrap_or(env.default_profile());
    if !env.allows(profile) {
        return Err(format!(
            "o contexto '{context}' é {}: só o perfil 'leitura' é permitido (pedido: '{}')",
            env.label(),
            profile.as_str()
        ));
    }
    Ok(KubeBinding { context: context.to_string(), env, profile })
}

/// Modo de permissão do Claude Code para o perfil. Nunca fica sem modo
/// explícito: o padrão das sessões interativas é `auto` (classificador
/// decidindo no lugar do usuário).
pub fn permission_mode(profile: Profile, requested: Option<&str>) -> String {
    match profile {
        Profile::Leitura => "dontAsk".into(),
        Profile::Aprovacao => "default".into(),
        Profile::Livre => requested.unwrap_or("default").into(),
    }
}

// --- Comandos ------------------------------------------------------------

/// Verbos do kubectl que só leem. `auth`, `rollout` e `config` dependem do
/// subcomando.
const KUBECTL_READ: &[&str] = &[
    "get", "describe", "logs", "top", "explain", "api-resources", "api-versions", "version", "cluster-info", "events",
    "wait", "help", "completion",
];
const KUBECTL_READ_SUB: &[(&str, &[&str])] = &[
    ("auth", &["can-i", "whoami"]),
    ("rollout", &["status", "history"]),
    ("config", &["current-context", "get-contexts", "get-clusters"]),
];
/// Verbos que alteram o cluster ou abrem acesso a contêineres. Usados nas
/// regras `deny`/`ask` do Claude Code; a guarda trata como "altera" tudo o
/// que não é leitura.
const KUBECTL_WRITE: &[&str] = &[
    "delete", "apply", "create", "replace", "patch", "edit", "scale", "autoscale", "label", "annotate", "set",
    "rollout restart", "rollout undo", "rollout pause", "rollout resume", "drain", "cordon", "uncordon", "taint",
    "exec", "cp", "port-forward", "proxy", "attach", "run", "expose", "debug", "certificate",
];
const HELM_READ: &[&str] = &["list", "ls", "status", "get", "history", "show", "search", "version", "template", "lint", "env", "help"];
const HELM_READ_SUB: &[(&str, &[&str])] = &[("repo", &["list", "ls"]), ("plugin", &["list", "ls"])];
const HELM_WRITE: &[&str] = &["install", "upgrade", "uninstall", "delete", "rollback", "repo add", "repo update", "plugin install"];
/// Mudam o alvo do comando: proibidos quando o contexto é fixo.
const CONFIG_WRITE: &[&str] = &["use-context", "use", "set-context", "set-cluster", "set-credentials", "set", "unset", "delete-context", "delete-cluster", "delete-user", "rename-context", "view"];

/// Opções globais que levam valor no argumento seguinte (sem `=`).
const VALUE_FLAGS: &[&str] = &[
    "--context", "--kube-context", "--namespace", "-n", "--kubeconfig", "--cluster", "--user", "--server", "-s",
    "--token", "--as", "--as-group", "--as-uid", "--request-timeout", "--output", "-o", "--selector", "-l",
    "--container", "-c", "--filename", "-f", "--field-selector", "--sort-by", "--template", "--cache-dir",
    "--certificate-authority", "--client-certificate", "--client-key", "--tls-server-name", "--kube-token",
    "--kube-apiserver", "--kube-as-user", "--kube-as-group", "--kube-ca-file", "--registry-config",
    "--repository-config", "--repository-cache", "--chunk-size", "--since", "--tail", "--revision", "--version",
];
/// Opções que trocam o cluster ou a identidade.
const TARGET_FLAGS: &[&str] = &[
    "--kubeconfig", "--cluster", "--server", "-s", "--user", "--token", "--as", "--as-group", "--as-uid",
    "--kube-token", "--kube-apiserver", "--kube-as-user", "--kube-as-group", "--certificate-authority",
    "--client-certificate", "--client-key",
];
/// Programas que a guarda pode aprovar junto de um kubectl de leitura num
/// pipeline (nenhum deles executa comando nem grava arquivo).
const SAFE_FILTERS: &[&str] = &[
    "grep", "head", "tail", "sort", "uniq", "wc", "jq", "cut", "column", "findstr", "select-string", "measure-object",
    "select-object", "sort-object", "format-table", "format-list", "out-string", "convertfrom-json",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// A guarda verificou que é só leitura no contexto certo.
    Allow(String),
    /// Pede aprovação ao usuário (perfil aprovação).
    Ask(String),
    Deny(String),
}

/// Política do painel, lida do ambiente do processo (`COLMEIA_PROFILE`,
/// `COLMEIA_KUBE_CONTEXT`). O agente não muda o ambiente do Claude que roda
/// os hooks: um `export` no Bash só vale naquele subshell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guard {
    pub profile: Profile,
    pub context: String,
}

impl Guard {
    pub fn from_env() -> Option<Guard> {
        let profile = Profile::parse(&std::env::var("COLMEIA_PROFILE").ok()?)?;
        let context = std::env::var("COLMEIA_KUBE_CONTEXT").ok().filter(|c| !c.is_empty())?;
        Some(Guard { profile, context })
    }

    /// Decide sobre uma chamada de ferramenta. `None`: a guarda não opina e
    /// valem as regras e o modo de permissão do Claude Code.
    pub fn check(&self, tool: &str, input: &Value) -> Option<Decision> {
        match tool {
            "Bash" | "PowerShell" => self.check_command(input["command"].as_str().unwrap_or_default()),
            "Read" | "Grep" | "Glob" | "Edit" | "Write" | "NotebookEdit" => {
                let path = ["file_path", "path", "notebook_path"].iter().find_map(|k| input[*k].as_str()).unwrap_or_default();
                touches_kube_dir(path).then(|| Decision::Deny(kube_dir_reason()))
            }
            _ => None,
        }
    }

    fn check_command(&self, cmd: &str) -> Option<Decision> {
        let words = words(cmd);
        if words.iter().any(|w| touches_kube_dir(w)) {
            return Some(Decision::Deny(kube_dir_reason()));
        }
        if let Some(r) = sets_kubeconfig(&words) {
            return Some(Decision::Deny(r));
        }
        let mut writes = Vec::new();
        let mut secrets = false;
        for seg in code_segments(cmd) {
            let w = self::words(&seg);
            for (i, word) in w.iter().enumerate() {
                let Some(tool) = program(word) else { continue };
                let call = parse_call(tool, &w[i + 1..]);
                if let Some(r) = self.target_violation(tool, &call) {
                    return Some(Decision::Deny(r));
                }
                if !call.read_only {
                    writes.push(call.describe(tool));
                }
                secrets |= call.reads_secret;
            }
        }
        if !writes.is_empty() {
            let what = writes.join(", ");
            return match self.profile {
                Profile::Leitura => Some(Decision::Deny(format!(
                    "perfil leitura no contexto '{}': '{what}' altera o cluster ou não é um comando de leitura conhecido; o Colmeia bloqueou",
                    self.context
                ))),
                Profile::Aprovacao => Some(Decision::Ask(format!("'{what}' altera o cluster '{}': precisa da aprovação do usuário", self.context))),
                Profile::Livre => None,
            };
        }
        if secrets {
            return match self.profile {
                Profile::Leitura => Some(Decision::Deny("o conteúdo de Secrets não é lido nos perfis de leitura (use describe, que não mostra os valores)".into())),
                Profile::Aprovacao => Some(Decision::Ask("o comando mostra o conteúdo de um Secret: precisa da aprovação do usuário".into())),
                Profile::Livre => None,
            };
        }
        if self.profile != Profile::Livre && only_reads(cmd) {
            return Some(Decision::Allow(format!("leitura no contexto fixo '{}', verificada pelo Colmeia", self.context)));
        }
        None
    }

    fn target_violation(&self, tool: Tool, call: &Call) -> Option<String> {
        if let Some(f) = call.flags.iter().find(|(f, _)| TARGET_FLAGS.contains(&f.as_str())) {
            return Some(format!("'{}' troca o cluster ou a identidade; este painel está fixo no contexto '{}'", f.0, self.context));
        }
        for (f, v) in &call.flags {
            if (f == "--context" || f == "--kube-context") && v.as_deref() != Some(self.context.as_str()) {
                return Some(format!(
                    "este painel está fixo no contexto '{}'; {f} {} foi bloqueado (não é preciso passar --context)",
                    self.context,
                    v.as_deref().unwrap_or("(vazio)")
                ));
            }
        }
        if tool == Tool::Kubectl && call.verb.as_deref() == Some("config") && call.sub.as_deref().is_some_and(|s| CONFIG_WRITE.contains(&s)) {
            return Some(format!("'kubectl config {}' bloqueado: o contexto deste painel é fixo ('{}')", call.sub.as_deref().unwrap_or_default(), self.context));
        }
        None
    }
}

fn kube_dir_reason() -> String {
    "a pasta .kube tem as credenciais de todos os clusters; este painel usa só o próprio KUBECONFIG".into()
}

/// Algum segmento do caminho é exatamente `.kube` (`~/.kube/config`,
/// `C:\Users\u\.kube\config`). Compara o segmento inteiro, não um pedaço do
/// texto: `deployment\.kubernetes\.io/revision` (anotação com ponto
/// escapado, num custom-columns) não é a pasta `.kube`.
fn touches_kube_dir(s: &str) -> bool {
    s.split(['/', '\\']).any(|seg| seg.eq_ignore_ascii_case(".kube"))
}

/// `KUBECONFIG=...`, `export KUBECONFIG=...`, `$env:KUBECONFIG = '...'`.
fn sets_kubeconfig(words: &[String]) -> Option<String> {
    for (i, w) in words.iter().enumerate() {
        let up = w.to_ascii_uppercase();
        let next_is_assign = words.get(i + 1).is_some_and(|n| n.starts_with('='));
        if up.starts_with("KUBECONFIG=") || ((up == "ENV:KUBECONFIG" || up == "KUBECONFIG") && next_is_assign) {
            return Some("trocar o KUBECONFIG foi bloqueado: este painel usa um KUBECONFIG próprio com um só contexto".into());
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Kubectl,
    Helm,
}

fn program(word: &str) -> Option<Tool> {
    let base = word.rsplit(['/', '\\']).next().unwrap_or(word).to_ascii_lowercase();
    match base.strip_suffix(".exe").unwrap_or(&base) {
        "kubectl" => Some(Tool::Kubectl),
        "helm" => Some(Tool::Helm),
        _ => None,
    }
}

#[derive(Debug, Default)]
struct Call {
    verb: Option<String>,
    sub: Option<String>,
    flags: Vec<(String, Option<String>)>,
    read_only: bool,
    reads_secret: bool,
}

impl Call {
    fn describe(&self, tool: Tool) -> String {
        let name = if tool == Tool::Kubectl { "kubectl" } else { "helm" };
        match (&self.verb, &self.sub) {
            (Some(v), Some(s)) => format!("{name} {v} {s}"),
            (Some(v), None) => format!("{name} {v}"),
            _ => name.into(),
        }
    }
}

/// Lê um kubectl/helm a partir das palavras seguintes. As opções valem até o
/// fim do texto (ou o próximo kubectl/helm): `kubectl get pods --context x`.
fn parse_call(tool: Tool, rest: &[String]) -> Call {
    let mut call = Call::default();
    let mut positional = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let w = &rest[i];
        if program(w).is_some() {
            break;
        }
        if w.starts_with('-') && w.len() > 1 {
            let (name, value) = match w.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None if VALUE_FLAGS.contains(&w.as_str()) => {
                    i += 1;
                    (w.clone(), rest.get(i).cloned())
                }
                // `-ojson`, `-nkube-system`: opção curta colada no valor.
                None if w.len() > 2 && !w.starts_with("--") && VALUE_FLAGS.contains(&&w[..2]) => (w[..2].to_string(), Some(w[2..].to_string())),
                None => (w.clone(), None),
            };
            call.flags.push((name, value));
        } else if w != "=" {
            positional.push(w.to_ascii_lowercase());
        }
        i += 1;
    }
    call.verb = positional.first().cloned();
    let (read, read_sub) = match tool {
        Tool::Kubectl => (KUBECTL_READ, KUBECTL_READ_SUB),
        Tool::Helm => (HELM_READ, HELM_READ_SUB),
    };
    call.read_only = match call.verb.as_deref() {
        None => true, // só opções: --help, --version
        Some(v) => match read_sub.iter().find(|(verb, _)| *verb == v) {
            Some((_, subs)) => {
                call.sub = positional.get(1).cloned();
                call.sub.as_deref().is_some_and(|s| subs.contains(&s))
            }
            None => {
                if matches!(v, "config" | "auth" | "rollout" | "repo" | "plugin") {
                    call.sub = positional.get(1).cloned();
                }
                read.contains(&v)
            }
        },
    };
    if tool == Tool::Kubectl {
        let names_secret = positional.iter().skip(1).any(|p| p.split(',').any(|r| r.starts_with("secret")));
        let shows_values = call.flags.iter().any(|(f, v)| {
            (f == "-o" || f == "--output") && !matches!(v.as_deref(), Some("name") | Some("wide"))
        });
        let raw = call.flags.iter().any(|(f, _)| f == "--raw");
        call.reads_secret = match call.verb.as_deref() {
            Some("get") => (names_secret && shows_values) || (raw && positional.iter().any(|p| p.contains("secret"))),
            _ => false,
        } || (raw && call.flags.iter().any(|(_, v)| v.as_deref().is_some_and(|v| v.contains("secret"))));
    }
    call
}

/// Palavras do comando, sem aspas nem operadores: `sh -c 'kubectl delete x'`
/// vira `sh -c kubectl delete x`, e o kubectl de dentro é visto.
fn words(cmd: &str) -> Vec<String> {
    cmd.split(|c: char| c.is_whitespace() || ";&|()`'\"{}<>$".contains(c))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// O comando inteiro é só kubectl/helm de leitura, talvez filtrado por
/// `grep`, `jq`... Sem substituição, redirecionamento nem script: nesses
/// casos a guarda não aprova e decidem as regras do Claude Code.
///
/// Os separadores (`;`, `|`, `&`, nova linha) só contam fora de aspas: em
/// `Select-String -Pattern "a|b"` o `|` é texto. Uma linha que é só texto
/// (`"=====YAML"` no PowerShell) ou `echo` de texto também é inofensiva:
/// agentes usam isso para separar a saída de vários comandos.
fn only_reads(cmd: &str) -> bool {
    if cmd.contains(['$', '`', '>', '<']) || cmd.len() > 4000 {
        return false;
    }
    let Some(segments) = split_unquoted(cmd) else { return false };
    let mut saw_kube = false;
    for seg in &segments {
        if is_text_literal(seg) {
            continue;
        }
        let w = words(seg);
        let Some(first) = w.first() else { continue };
        if let Some(tool) = program(first) {
            if !parse_call(tool, &w[1..]).read_only {
                return false;
            }
            saw_kube = true;
        } else if !SAFE_FILTERS.contains(&first.to_ascii_lowercase().as_str()) {
            return false;
        }
    }
    saw_kube
}

/// Programas que executam texto como código (ou outro programa). Com um
/// deles no comando, um texto "inofensivo" de outro trecho pode virar
/// comando (`... | grep "kubectl delete" | sh`).
const INTERPRETERS: &[&str] = &[
    "sh", "bash", "zsh", "dash", "ksh", "fish", "pwsh", "powershell", "cmd", "iex", "invoke-expression", "xargs", "eval",
    "source", ".", "python", "python3", "node", "perl", "ruby", "env", "sudo", "nohup", "timeout", "watch", "exec",
    "start-process", "call",
];

/// Trechos do comando que podem executar algo, para a guarda procurar
/// kubectl/helm. Cada trecho (entre `;`, `|`, `&` fora de aspas) é lido à
/// parte, para as opções de um kubectl não "vazarem" para o trecho seguinte,
/// e o argumento de um filtro (`Select-String -Pattern "a|helm"`, `grep`,
/// `jq`) é dado, não comando — falsos positivos vistos no HML (F11).
///
/// Se houver um interpretador no comando, ou aspas abertas, volta ao modo
/// desconfiado: o comando inteiro é um trecho só e toda palavra conta.
fn code_segments(cmd: &str) -> Vec<String> {
    let first = |seg: &str| -> String {
        let w = self::words(seg);
        let f = w.first().map(|f| f.rsplit(['/', '\\']).next().unwrap_or(f).to_ascii_lowercase()).unwrap_or_default();
        f.strip_suffix(".exe").map(str::to_string).unwrap_or(f)
    };
    let Some(segments) = split_unquoted(cmd) else { return vec![cmd.to_string()] };
    if segments.iter().any(|s| INTERPRETERS.contains(&first(s).as_str())) {
        return vec![cmd.to_string()];
    }
    segments.into_iter().filter(|s| !SAFE_FILTERS.contains(&first(s).as_str())).collect()
}

/// Divide nos separadores de comando que estão fora de aspas simples ou
/// duplas. `None` se alguma aspa ficar aberta (não dá para saber o que o
/// shell faria; a guarda não aprova).
fn split_unquoted(cmd: &str) -> Option<Vec<String>> {
    let mut out = vec![String::new()];
    let mut quote: Option<char> = None;
    for c in cmd.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => {
                quote = None;
                out.last_mut()?.push(c);
            }
            (Some(_), c) => out.last_mut()?.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                out.last_mut()?.push(c);
            }
            (None, '\n' | ';' | '|' | '&') => out.push(String::new()),
            (None, c) => out.last_mut()?.push(c),
        }
    }
    quote.is_none().then_some(out)
}

/// Só texto: `"=====YAML"`, `''`, `echo =====YAML`, `Write-Output "x"`.
/// Sem `$` nem crase (já recusados antes), não executa nada.
fn is_text_literal(seg: &str) -> bool {
    let t = seg.trim();
    let quoted = |q: char| t.len() >= 2 && t.starts_with(q) && t.ends_with(q) && !t[1..t.len() - 1].contains(q);
    if quoted('"') || quoted('\'') {
        return true;
    }
    let mut w = t.split_whitespace();
    matches!(w.next().map(str::to_ascii_lowercase).as_deref(), Some("echo" | "write-output" | "write-host"))
        && w.all(|a| !a.starts_with('-') || a == "-n")
}

// --- Configuração passada ao Claude Code ----------------------------------

fn rule(tool: &str, cmd: &str) -> [String; 2] {
    [format!("{tool}({cmd})"), format!("{tool}({cmd} *)")]
}

fn rules(cmds: &[String]) -> Vec<String> {
    cmds.iter().flat_map(|c| ["Bash", "PowerShell"].into_iter().flat_map(move |t| rule(t, c))).collect()
}

fn read_commands() -> Vec<String> {
    let mut v: Vec<String> = KUBECTL_READ.iter().map(|c| format!("kubectl {c}")).collect();
    for (verb, subs) in KUBECTL_READ_SUB {
        v.extend(subs.iter().map(|s| format!("kubectl {verb} {s}")));
    }
    v.extend(HELM_READ.iter().map(|c| format!("helm {c}")));
    v
}

fn write_commands() -> Vec<String> {
    let mut v: Vec<String> = KUBECTL_WRITE.iter().map(|c| format!("kubectl {c}")).collect();
    v.extend(CONFIG_WRITE.iter().map(|c| format!("kubectl config {c}")));
    v.extend(HELM_WRITE.iter().map(|c| format!("helm {c}")));
    v
}

/// Bloco `permissions` (e travas de modo) do arquivo de settings do perfil.
pub fn settings_permissions(profile: Profile) -> Value {
    let mut allow = rules(&read_commands());
    allow.extend(["mcp__colmeia__k8s_contexts", "mcp__colmeia__k8s_audit", "mcp__colmeia__k8s_compare"].map(String::from));
    match profile {
        // dontAsk nega o que não está liberado; o deny cobre regras "allow"
        // amplas que o usuário tenha nos settings dele (deny vence allow).
        Profile::Leitura => json!({
            "permissions": {
                "allow": allow,
                "deny": rules(&write_commands()),
                "disableBypassPermissionsMode": "disable",
                "disableAutoMode": "disable"
            }
        }),
        Profile::Aprovacao => json!({
            "permissions": {
                "allow": allow,
                "ask": rules(&write_commands()),
                "deny": rules(&CONFIG_WRITE.iter().map(|c| format!("kubectl config {c}")).collect::<Vec<_>>()),
                "disableBypassPermissionsMode": "disable",
                "disableAutoMode": "disable"
            }
        }),
        Profile::Livre => json!({
            "permissions": {
                "deny": rules(&CONFIG_WRITE.iter().map(|c| format!("kubectl config {c}")).collect::<Vec<_>>())
            }
        }),
    }
}

/// Texto acrescentado ao prompt de sistema do agente: ele sabe onde está e o
/// que vai ser bloqueado, e não perde tempo tentando.
pub fn system_prompt(b: &KubeBinding) -> String {
    let rules = match b.profile {
        Profile::Leitura => "Perfil LEITURA: só comandos de leitura (kubectl get/describe/logs/top, helm list/status/get). Qualquer comando que altere o cluster, abra shell em contêiner (exec) ou edite arquivos será bloqueado pelo Colmeia. \
             Escreva os comandos kubectl por extenso: pode encadeá-los com ; e filtrar com | grep, Select-String ou jq, mas laços (for, foreach), variáveis ($x) e redirecionamento (>) não são aprovados e serão negados. \
             Nesta sessão não é possível criar nem editar arquivos (worklog, diagrama, relatório): entregue tudo na resposta final, sem tentar gravar.",
        Profile::Aprovacao => "Perfil APROVAÇÃO: leitura livre; qualquer comando que altere o cluster vai pedir aprovação ao usuário antes de rodar. Explique antes o que vai mudar e por quê.",
        Profile::Livre => "Perfil LIVRE: sem restrição de comandos além do contexto fixo.",
    };
    format!(
        "Você está trabalhando no cluster Kubernetes do contexto '{}' (ambiente {}). O KUBECONFIG desta sessão já aponta só para esse contexto: \
         use kubectl sem --context; não use --kubeconfig, 'kubectl config use-context' nem a pasta ~/.kube (serão bloqueados). {} \
         Nunca leia o conteúdo de Secrets (describe é suficiente).",
        b.context,
        b.env.label(),
        rules
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(p: Profile) -> Guard {
        Guard { profile: p, context: "aks-hml".into() }
    }

    fn bash(g: &Guard, cmd: &str) -> Option<Decision> {
        g.check("Bash", &json!({ "command": cmd }))
    }

    fn denied(d: Option<Decision>) -> bool {
        matches!(d, Some(Decision::Deny(_)))
    }

    #[test]
    fn classifica_pelo_nome_e_desconhecido_vira_prod() {
        assert_eq!(classify_name("aks-app-prod-admin"), Env::Prod);
        assert_eq!(classify_name("aks-app-hml-admin"), Env::Hml);
        assert_eq!(classify_name("rancher-desktop"), Env::Dev);
        assert_eq!(classify_name("kind-teste"), Env::Dev);
        assert_eq!(classify_name("cluster-xyz"), Env::Prod);
        // "prod" vence: um nome com as duas coisas é tratado como PROD.
        assert_eq!(classify_name("prod-dev-mirror"), Env::Prod);
    }

    #[test]
    fn escolha_do_usuario_vence_o_nome() {
        let mut e = Environments::default();
        e.contextos.insert("cluster-xyz".into(), Env::Dev);
        assert_eq!(env_of("cluster-xyz", &e), Env::Dev);
    }

    #[test]
    fn prod_so_aceita_leitura_e_o_padrao_segue_o_ambiente() {
        let e = Environments::default();
        assert_eq!(resolve("aks-prod", None, &e).unwrap().profile, Profile::Leitura);
        assert_eq!(resolve("aks-hml", None, &e).unwrap().profile, Profile::Aprovacao);
        assert_eq!(resolve("rancher-desktop", None, &e).unwrap().profile, Profile::Livre);
        let err = resolve("aks-prod", Some(Profile::Livre), &e).unwrap_err();
        assert!(err.contains("só o perfil 'leitura'"), "{err}");
        assert!(resolve("aks-hml", Some(Profile::Livre), &e).is_ok());
    }

    #[test]
    fn modo_de_permissao_e_sempre_explicito() {
        assert_eq!(permission_mode(Profile::Leitura, Some("acceptEdits")), "dontAsk");
        assert_eq!(permission_mode(Profile::Aprovacao, None), "default");
        assert_eq!(permission_mode(Profile::Livre, None), "default");
        assert_eq!(permission_mode(Profile::Livre, Some("plan")), "plan");
    }

    #[test]
    fn leitura_aprova_comandos_de_leitura_verificados() {
        let g = guard(Profile::Leitura);
        for cmd in [
            "kubectl get pods -A",
            "kubectl -n kube-system get pods -o wide",
            "kubectl get pods --context aks-hml",
            "kubectl get pods --context=aks-hml | grep -v Running",
            "kubectl describe node x && kubectl top pods -A",
            "kubectl rollout status deploy/web -n app",
            "kubectl get deploy -o json | jq '.items[].metadata.name'",
            "helm list -A",
            "C:\\tools\\kubectl.exe get ns",
        ] {
            assert!(matches!(bash(&g, cmd), Some(Decision::Allow(_))), "{cmd}: {:?}", bash(&g, cmd));
        }
    }

    #[test]
    fn leitura_nega_o_que_altera_inclusive_disfarcado() {
        let g = guard(Profile::Leitura);
        for cmd in [
            "kubectl delete pod x",
            "kubectl -n app scale deploy web --replicas=0",
            "kubectl --context aks-hml delete ns app",
            "sh -c 'kubectl delete pod x'",
            "bash -c \"kubectl apply -f x.yaml\"",
            "/usr/local/bin/kubectl delete pod x",
            "kubectl get pods | xargs kubectl delete pod",
            "echo ok; kubectl rollout restart deploy/web",
            "kubectl exec -it web -- sh",
            "helm upgrade web ./chart",
            "kubectl label node x a=b",
            "kubectl foo",
        ] {
            assert!(denied(bash(&g, cmd)), "{cmd}: {:?}", bash(&g, cmd));
        }
        // PowerShell também.
        assert!(denied(g.check("PowerShell", &json!({ "command": "& kubectl.exe delete pod x" }))));
    }

    #[test]
    fn contexto_fixo_vale_em_todos_os_perfis() {
        for p in Profile::ALL {
            let g = guard(p);
            for cmd in [
                "kubectl get pods --context aks-prod",
                "kubectl --context=aks-prod get pods",
                "kubectl config use-context aks-prod",
                "kubectl get pods --kubeconfig /home/u/.kube/config",
                "kubectl get pods --server https://1.2.3.4",
                "kubectl get pods --as system:admin",
                "KUBECONFIG=/tmp/x kubectl get pods",
                "export KUBECONFIG=/tmp/x",
                "$env:KUBECONFIG = 'C:\\x'",
                "cat ~/.kube/config",
                "type C:\\Users\\u\\.kube\\config",
                "helm list --kube-context aks-prod",
                "kubectl config view --raw",
            ] {
                assert!(denied(bash(&g, cmd)), "{p:?} {cmd}: {:?}", bash(&g, cmd));
            }
            assert!(denied(g.check("Read", &json!({ "file_path": "C:\\Users\\u\\.kube\\config" }))), "{p:?}");
        }
    }

    #[test]
    fn aprovacao_pergunta_e_livre_nao_opina() {
        assert!(matches!(bash(&guard(Profile::Aprovacao), "kubectl delete pod x"), Some(Decision::Ask(_))));
        assert_eq!(bash(&guard(Profile::Livre), "kubectl delete pod x"), None);
        assert_eq!(bash(&guard(Profile::Livre), "kubectl get pods"), None);
    }

    #[test]
    fn conteudo_de_secret_nao_e_lido() {
        let g = guard(Profile::Leitura);
        assert!(denied(bash(&g, "kubectl get secret db -o yaml")));
        assert!(denied(bash(&g, "kubectl get secrets -A -ojson")));
        assert!(denied(bash(&g, "kubectl get secret/db -o jsonpath={.data.password}")));
        assert!(denied(bash(&g, "kubectl get --raw /api/v1/namespaces/a/secrets/b")));
        // Listar nomes e describe não mostram valores.
        assert!(matches!(bash(&g, "kubectl get secrets -A"), Some(Decision::Allow(_))));
        assert!(matches!(bash(&g, "kubectl describe secret db"), Some(Decision::Allow(_))));
        assert!(matches!(bash(&guard(Profile::Aprovacao), "kubectl get secret db -o yaml"), Some(Decision::Ask(_))));
    }

    /// Comandos reais de agentes no perfil leitura (F10) que eram negados:
    /// a guarda partia o comando em `|` dentro de aspas e não reconhecia
    /// linhas de separador. Todos só leem.
    #[test]
    fn leitura_aprova_comandos_reais_com_aspas_e_separadores() {
        let g = guard(Profile::Leitura);
        for cmd in [
            r#"kubectl -n colmeia-teste describe cronjob/backup; "=====YAML"; kubectl -n colmeia-teste get cronjob backup -o yaml"#,
            r#"kubectl -n colmeia-teste get jobs,pods,pvc,cm,secret -o wide; echo =====EVENTS; kubectl -n colmeia-teste get events --sort-by=.lastTimestamp"#,
            r#"kubectl get pod g -n t -o jsonpath="{.spec.containers[*].resources}"; ""; kubectl describe pod g -n t | Select-String -Pattern "Limits|Requests|memory|cpu|QoS|Node:|Status:" "#,
            r#"kubectl get pod p -n t -o jsonpath='{.spec.serviceAccountName}{"\n"}{.spec.hostNetwork}'; kubectl get rolebinding,clusterrolebinding -A -o wide | Select-String -Pattern 'colmeia-teste|system:serviceaccounts|NAME'"#,
            r#"kubectl get deploy quebra -n t -o yaml; "=====RS 6c9757c9f"; kubectl get rs quebra-6c9757c9f -n t -o jsonpath='{.metadata.annotations}{"\n"}'"#,
            "kubectl get pods -A -o json | ConvertFrom-Json | Select-Object -ExpandProperty items",
        ] {
            assert!(matches!(bash(&g, cmd), Some(Decision::Allow(_))), "{cmd}: {:?}", bash(&g, cmd));
        }
    }

    #[test]
    fn anotacao_com_kubernetes_io_nao_e_a_pasta_kube() {
        let g = guard(Profile::Leitura);
        let cmd = r"kubectl get rs -n t -o custom-columns=NAME:.metadata.name,REV:.metadata.annotations.deployment\.kubernetes\.io/revision";
        assert!(matches!(bash(&g, cmd), Some(Decision::Allow(_))), "{:?}", bash(&g, cmd));
        assert!(denied(bash(&g, "cat ~/.kube/config")));
        assert!(denied(bash(&g, r"type C:\Users\u\.KUBE\config")));
        assert!(denied(bash(&g, "ls ~/.kube")));
    }

    /// Comandos reais do teste no HML (F11) negados por engano: a palavra
    /// "helm" no padrão do Select-String virava o programa helm, e o
    /// "secretRef" do padrão era lido como argumento do kubectl anterior.
    #[test]
    fn texto_de_filtro_nao_e_comando_mas_interpretador_volta_a_desconfiar() {
        let g = guard(Profile::Leitura);
        for cmd in [
            r#"kubectl get svc a b -n opensearch -o yaml | Select-String -Pattern "argocd|tracking-id|managed-by|helm|creationTimestamp" ; kubectl get applications.argoproj.io app -n argocd -o yaml"#,
            r#"kubectl get events -A --sort-by=.lastTimestamp | Select-String -Pattern "opensearch" | Select-Object -Last 20; kubectl get deploy,sts -n php-nginx -o yaml | Select-String -Pattern "envFrom|configMapRef|secretRef" -Context 2"#,
            r#"kubectl get events -A | grep "kubectl delete""#,
        ] {
            assert!(matches!(bash(&g, cmd), Some(Decision::Allow(_))), "{cmd}: {:?}", bash(&g, cmd));
        }
        // Com interpretador, o texto pode virar código: continua negado.
        assert!(denied(bash(&g, r#"cat cmds | grep "kubectl delete pod x" | sh"#)));
        assert!(denied(bash(&g, r#"Get-Content x | Select-String "kubectl delete" | iex"#)));
        assert!(denied(bash(&g, r#"kubectl get pods | xargs kubectl delete pod"#)));
        // Ler Secret pela própria linha do kubectl continua negado.
        assert!(denied(bash(&g, "kubectl get secret db -n x -o yaml | Select-String password")));
    }

    #[test]
    fn aspas_nao_escondem_escrita_nem_comando_desconhecido() {
        let g = guard(Profile::Leitura);
        // Escrita continua negada, com ou sem separador de texto.
        assert!(denied(bash(&g, r#"kubectl get pods; "=====X"; kubectl delete pod y"#)));
        assert!(denied(bash(&g, r#"echo "kubectl delete pod y""#)), "o texto que contém kubectl delete é tratado como escrita");
        // Fora da lista de leitura ou com variável: a guarda não aprova.
        assert_eq!(bash(&g, r#"kubectl get pods | Select-String 'a'; rm -rf x"#), None);
        assert_eq!(bash(&g, r#"foreach ($p in 'a','b') { kubectl logs $p }"#), None);
        assert_eq!(bash(&g, r#"kubectl get pods -l 'a=b"#), None, "aspa aberta");
        assert_eq!(bash(&g, "echo x > arquivo"), None);
    }

    #[test]
    fn guarda_nao_aprova_o_que_nao_consegue_verificar() {
        let g = guard(Profile::Leitura);
        // Leitura, mas com substituição/redirecionamento ou outro programa:
        // a guarda não aprova (decidem as regras do Claude Code).
        assert_eq!(bash(&g, "kubectl get pods > pods.txt"), None);
        assert_eq!(bash(&g, "kubectl get pods $(cat x)"), None);
        assert_eq!(bash(&g, "ls -la"), None);
        assert_eq!(bash(&g, "python3 script.py"), None);
        assert_eq!(g.check("WebFetch", &json!({ "url": "https://x" })), None);
    }

    #[test]
    fn regras_do_claude_code_por_perfil() {
        let l = settings_permissions(Profile::Leitura);
        let allow = l["permissions"]["allow"].as_array().unwrap();
        assert!(allow.contains(&json!("Bash(kubectl get *)")));
        assert!(allow.contains(&json!("PowerShell(kubectl get *)")));
        assert!(!allow.iter().any(|r| r.as_str().unwrap().contains("delete")));
        assert!(l["permissions"]["deny"].as_array().unwrap().contains(&json!("Bash(kubectl delete *)")));
        assert_eq!(l["permissions"]["disableAutoMode"], "disable");
        let a = settings_permissions(Profile::Aprovacao);
        assert!(a["permissions"]["ask"].as_array().unwrap().contains(&json!("Bash(helm upgrade *)")));
        assert!(a["permissions"]["deny"].as_array().unwrap().contains(&json!("Bash(kubectl config use-context *)")));
    }
}
