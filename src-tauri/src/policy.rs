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

/// Um painel ligado a uma assinatura do Azure: sempre perfil leitura, sem
/// cluster (KUBECONFIG vazio). Usa o login do `az` do usuário, então a
/// guarda e as regras do Claude Code são as únicas travas (não há o
/// equivalente ao RBAC de leitura do cluster).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AzureBinding {
    /// Id (GUID) da assinatura.
    pub subscription: String,
    pub name: String,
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

/// Azure CLI: só `az <grupo...> list|show` lê (além de `account list|show`,
/// `version`, ajuda e `az rest` GET, tratados em `parse_az`). Verbos como
/// `list-keys`, `show-connection-string` e `get-access-token` ficam de fora
/// de propósito: o verbo é comparado inteiro.
const AZ_READ_VERBS: &[&str] = &["list", "show"];
/// Palavras do comando que levam a chaves, segredos ou credenciais
/// (`storage account keys list`, `keyvault secret show`, `webapp config
/// appsettings list`, `acr credential show`).
const AZ_SECRET_WORDS: &[&str] = &["key", "keys", "secret", "secrets", "appsettings", "sas", "token", "tokens"];
const AZ_SECRET_PARTS: &[&str] = &["secret", "credential", "password", "connection-string", "-key", "-keys", "token"];
/// Opções que gravam arquivo, mostram a autenticação ou trocam o recurso
/// do token.
const AZ_FORBIDDEN_FLAGS: &[&str] = &["--output-file", "--debug", "--resource", "--skip-authorization-header", "--body", "-b"];
/// Opções sem valor (o resto leva o valor na palavra seguinte).
const AZ_BOOL_FLAGS: &[&str] = &["--only-show-errors", "--verbose", "--debug", "--help", "-h", "--all", "--yes", "-y", "--no-wait"];
/// Regras `deny` do Claude Code para o Azure (reforço; quem decide é a
/// guarda, que lê o comando inteiro).
const AZ_WRITE: &[&str] = &[
    "az login", "az logout", "az account set", "az account clear", "az account get-access-token", "az config set",
    "az extension add", "az extension remove", "az rest --method post", "az rest --method put", "az rest --method patch",
    "az rest --method delete", "az group delete", "az resource delete",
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
/// `COLMEIA_KUBE_CONTEXT`, `COLMEIA_AZ_SUBSCRIPTION`). O agente não muda o
/// ambiente do Claude que roda os hooks: um `export` no Bash só vale
/// naquele subshell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guard {
    pub profile: Profile,
    /// Contexto do cluster; `None` num painel do Azure (kubectl negado).
    pub context: Option<String>,
    /// Assinatura do Azure (id); `None` num painel de cluster (o `az` segue
    /// as regras do Claude Code, como antes).
    pub subscription: Option<String>,
}

impl Guard {
    pub fn from_env() -> Option<Guard> {
        let profile = Profile::parse(&std::env::var("COLMEIA_PROFILE").ok()?)?;
        let var = |k: &str| std::env::var(k).ok().filter(|c| !c.is_empty());
        let (context, subscription) = (var("COLMEIA_KUBE_CONTEXT"), var("COLMEIA_AZ_SUBSCRIPTION"));
        (context.is_some() || subscription.is_some()).then_some(Guard { profile, context, subscription })
    }

    /// Onde o painel está preso, com a preposição: "no contexto 'x'".
    fn target(&self) -> String {
        match (&self.context, &self.subscription) {
            (Some(c), _) => format!("no contexto '{c}'"),
            (None, Some(s)) => format!("na assinatura '{s}'"),
            (None, None) => "neste painel".into(),
        }
    }

    /// Decide sobre uma chamada de ferramenta. `None`: a guarda não opina e
    /// valem as regras e o modo de permissão do Claude Code.
    pub fn check(&self, tool: &str, input: &Value) -> Option<Decision> {
        match tool {
            "Bash" | "PowerShell" => self.check_command(input["command"].as_str().unwrap_or_default()),
            "Read" | "Grep" | "Glob" | "Edit" | "Write" | "NotebookEdit" => {
                let path = ["file_path", "path", "notebook_path"].iter().find_map(|k| input[*k].as_str()).unwrap_or_default();
                if touches_kube_dir(path) {
                    return Some(Decision::Deny(kube_dir_reason()));
                }
                (self.subscription.is_some() && touches_dir(path, ".azure"))
                    .then(|| Decision::Deny("a pasta .azure tem os tokens do seu login do Azure; este painel não a usa".into()))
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
        if self.subscription.is_some() {
            if let Some(r) = azure_login_violation(&words) {
                return Some(Decision::Deny(r));
            }
        }
        let mut writes = Vec::new();
        let mut secrets = false;
        let mut az_secrets = false;
        for seg in code_segments(cmd) {
            let w = self::words(&seg);
            for (i, word) in w.iter().enumerate() {
                let Some(tool) = self.program(word) else { continue };
                let call = parse_call(tool, &w[i + 1..]);
                if let Some(r) = self.target_violation(tool, &call) {
                    return Some(Decision::Deny(r));
                }
                if !call.read_only {
                    writes.push(call.describe(tool));
                }
                if tool == Tool::Az {
                    az_secrets |= call.reads_secret;
                } else {
                    secrets |= call.reads_secret;
                }
            }
        }
        let target = self.target();
        if !writes.is_empty() {
            let what = writes.join(", ");
            return match self.profile {
                Profile::Leitura => Some(Decision::Deny(format!(
                    "perfil leitura {target}: '{what}' altera algo ou não é um comando de leitura conhecido; o Colmeia bloqueou"
                ))),
                Profile::Aprovacao => Some(Decision::Ask(format!("'{what}' altera o cluster {target}: precisa da aprovação do usuário"))),
                Profile::Livre => None,
            };
        }
        if az_secrets {
            // Painel do Azure é sempre leitura (`AzureBinding`).
            return Some(Decision::Deny(
                "chaves, segredos, tokens e credenciais do Azure não são lidos neste painel (list/show dos recursos mostram a configuração sem eles)".into(),
            ));
        }
        if secrets {
            return match self.profile {
                Profile::Leitura => Some(Decision::Deny("o conteúdo de Secrets não é lido nos perfis de leitura (use describe, que não mostra os valores)".into())),
                Profile::Aprovacao => Some(Decision::Ask("o comando mostra o conteúdo de um Secret: precisa da aprovação do usuário".into())),
                Profile::Livre => None,
            };
        }
        if self.profile != Profile::Livre && self.only_reads(cmd) {
            return Some(Decision::Allow(format!("leitura {target}, fixo neste painel, verificada pelo Colmeia")));
        }
        None
    }

    /// Programa que a guarda lê neste painel. O `az` só num painel do
    /// Azure: num painel de cluster ele continua com as regras do Claude
    /// Code, como antes.
    fn program(&self, word: &str) -> Option<Tool> {
        program(word).filter(|t| *t != Tool::Az || self.subscription.is_some())
    }

    fn target_violation(&self, tool: Tool, call: &Call) -> Option<String> {
        if tool == Tool::Az {
            return self.az_violation(call);
        }
        let Some(context) = self.context.as_deref() else {
            return Some(format!("este painel não está ligado a um cluster (está {}): kubectl e helm não são usados aqui", self.target()));
        };
        if let Some(f) = call.flags.iter().find(|(f, _)| TARGET_FLAGS.contains(&f.as_str())) {
            return Some(format!("'{}' troca o cluster ou a identidade; este painel está fixo no contexto '{context}'", f.0));
        }
        for (f, v) in &call.flags {
            if (f == "--context" || f == "--kube-context") && v.as_deref() != Some(context) {
                return Some(format!(
                    "este painel está fixo no contexto '{context}'; {f} {} foi bloqueado (não é preciso passar --context)",
                    v.as_deref().unwrap_or("(vazio)")
                ));
            }
        }
        if tool == Tool::Kubectl && call.verb.as_deref() == Some("config") && call.sub.as_deref().is_some_and(|s| CONFIG_WRITE.contains(&s)) {
            return Some(format!("'kubectl config {}' bloqueado: o contexto deste painel é fixo ('{context}')", call.sub.as_deref().unwrap_or_default()));
        }
        None
    }

    /// Assinatura fixa e opções proibidas do `az`. Todo comando de recurso
    /// leva `--subscription` igual à do painel: sem ela, o `az` usaria a
    /// assinatura padrão do usuário, que pode mudar no meio do trabalho.
    fn az_violation(&self, call: &Call) -> Option<String> {
        let sub = self.subscription.as_deref()?;
        if let Some((f, _)) = call.flags.iter().find(|(f, _)| AZ_FORBIDDEN_FLAGS.contains(&f.as_str())) {
            return Some(format!("'az ... {f}' bloqueado: grava arquivo, mostra a autenticação ou envia dados"));
        }
        let path = call.verb.as_deref().unwrap_or_default();
        let given = call.flags.iter().find(|(f, _)| f == "--subscription").map(|(_, v)| v.as_deref().unwrap_or_default());
        if let Some(v) = given {
            if !v.eq_ignore_ascii_case(sub) {
                return Some(format!("este painel está fixo na assinatura '{sub}'; --subscription {v} foi bloqueado"));
            }
        }
        if path == "rest" {
            let url = call.flags.iter().find(|(f, _)| matches!(f.as_str(), "--url" | "--uri" | "-u")).and_then(|(_, v)| v.as_deref());
            return match url {
                Some(u) if arm_url_in(u, sub) => None,
                Some(u) => Some(format!("az rest só lê URLs do Resource Manager dentro da assinatura '{sub}' (/subscriptions/{sub}/...); '{u}' foi bloqueado")),
                None => Some("az rest sem --url".into()),
            };
        }
        // Só cobra a assinatura de quem seria aprovado: escrita e segredo
        // recebem a mensagem deles (o agente não tenta de novo com a opção).
        let needs_sub = call.read_only
            && !call.reads_secret
            && !path.is_empty()
            && !matches!(path, "version" | "account list" | "account show")
            && !call.flags.iter().any(|(f, _)| f == "--help" || f == "-h");
        if needs_sub && given.is_none() {
            return Some(format!("inclua --subscription {sub} no comando: este painel está fixo nessa assinatura"));
        }
        None
    }

    /// O comando inteiro só lê com as ferramentas que este painel usa,
    /// talvez filtrado por `grep`, `jq`... Sem substituição,
    /// redirecionamento nem script: nesses casos a guarda não aprova e
    /// decidem as regras do Claude Code.
    ///
    /// Os separadores (`;`, `|`, `&`, nova linha) só contam fora de aspas: em
    /// `Select-String -Pattern "a|b"` o `|` é texto. Uma linha que é só texto
    /// (`"=====YAML"` no PowerShell) ou `echo` de texto também é inofensiva:
    /// agentes usam isso para separar a saída de vários comandos.
    fn only_reads(&self, cmd: &str) -> bool {
        if cmd.contains(['$', '`', '>', '<']) || cmd.len() > 4000 {
            return false;
        }
        let Some(segments) = split_unquoted(cmd) else { return false };
        let mut saw_tool = false;
        for seg in &segments {
            if is_text_literal(seg) {
                continue;
            }
            let w = words(seg);
            let Some(first) = w.first() else { continue };
            if let Some(tool) = self.program(first) {
                if !parse_call(tool, &w[1..]).read_only {
                    return false;
                }
                saw_tool = true;
            } else if !SAFE_FILTERS.contains(&first.to_ascii_lowercase().as_str()) {
                return false;
            }
        }
        saw_tool
    }
}

/// URL do `az rest` (relativa ou em management.azure.com) dentro da
/// assinatura: `/subscriptions/<id>` seguido de `/`, `?` ou fim.
fn arm_url_in(url: &str, sub: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let path = lower.strip_prefix("https://management.azure.com").unwrap_or(&lower);
    let prefix = format!("/subscriptions/{}", sub.to_ascii_lowercase());
    !path.contains("..") && path.strip_prefix(&prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?']))
}

fn kube_dir_reason() -> String {
    "a pasta .kube tem as credenciais de todos os clusters; este painel usa só o próprio KUBECONFIG".into()
}

/// Algum segmento do caminho é exatamente `.kube` (`~/.kube/config`,
/// `C:\Users\u\.kube\config`). Compara o segmento inteiro, não um pedaço do
/// texto: `deployment\.kubernetes\.io/revision` (anotação com ponto
/// escapado, num custom-columns) não é a pasta `.kube`.
fn touches_kube_dir(s: &str) -> bool {
    touches_dir(s, ".kube")
}

/// `KUBECONFIG=...`, `export KUBECONFIG=...`, `$env:KUBECONFIG = '...'`.
fn sets_kubeconfig(words: &[String]) -> Option<String> {
    sets_var(words, "KUBECONFIG").then(|| "trocar o KUBECONFIG foi bloqueado: este painel usa um KUBECONFIG próprio com um só contexto".into())
}

/// `VAR=...`, `export VAR=...`, `$env:VAR = '...'` (sem diferenciar maiúsculas).
fn sets_var(words: &[String], var: &str) -> bool {
    words.iter().enumerate().any(|(i, w)| {
        let up = w.to_ascii_uppercase();
        let next_is_assign = words.get(i + 1).is_some_and(|n| n.starts_with('='));
        let up = up.trim_start_matches('$');
        // `$env:VAR='x'` sem espaços chega como uma palavra só.
        up.starts_with(&format!("{var}=")) || up.starts_with(&format!("ENV:{var}=")) || ((up == format!("ENV:{var}") || up == var) && next_is_assign)
    })
}

/// A pasta `.azure` do usuário guarda os tokens do `az login` dele: lida ou
/// trocada (`AZURE_CONFIG_DIR`), o agente sairia do login só leitura.
fn azure_login_violation(words: &[String]) -> Option<String> {
    if words.iter().any(|w| touches_dir(w, ".azure")) {
        return Some("a pasta .azure tem os tokens do seu login do Azure; este painel não a usa".into());
    }
    sets_var(words, "AZURE_CONFIG_DIR").then(|| "trocar o AZURE_CONFIG_DIR foi bloqueado: este painel usa o login do Azure que o Colmeia escolheu".into())
}

fn touches_dir(s: &str, dir: &str) -> bool {
    s.split(['/', '\\']).any(|seg| seg.eq_ignore_ascii_case(dir))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Kubectl,
    Helm,
    Az,
}

fn program(word: &str) -> Option<Tool> {
    let base = word.rsplit(['/', '\\']).next().unwrap_or(word).to_ascii_lowercase();
    let base = base.strip_suffix(".exe").or_else(|| base.strip_suffix(".cmd")).unwrap_or(&base);
    match base {
        "kubectl" => Some(Tool::Kubectl),
        "helm" => Some(Tool::Helm),
        "az" => Some(Tool::Az),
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
        let name = match tool {
            Tool::Kubectl => "kubectl",
            Tool::Helm => "helm",
            Tool::Az => "az",
        };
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
    if tool == Tool::Az {
        return parse_az(rest);
    }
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
        _ => (HELM_READ, HELM_READ_SUB),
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

/// Lê um `az`: o caminho (`network nsg rule list`) são as palavras antes da
/// primeira opção; o caminho inteiro vai em `verb`. Só lê:
/// - `<grupo...> list|show`, sem palavra de segredo no caminho;
/// - `version`, `--version`, ajuda (`--help`/`-h`);
/// - `rest` com `--method get` (ou sem `--method`, que é GET); a URL é
///   conferida em `Guard::az_violation`.
///
/// `storage` só no plano de gerenciamento (`storage account ...`): os
/// comandos de blob, fila e tabela buscam a chave da conta sozinhos.
/// `keyvault` só o próprio cofre (`keyvault list|show`), não o que há nele.
fn parse_az(rest: &[String]) -> Call {
    let mut call = Call::default();
    let mut path = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let w = &rest[i];
        if program(w).is_some() {
            break;
        }
        if w.starts_with('-') && w.len() > 1 {
            let (name, value) = match w.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None if AZ_BOOL_FLAGS.contains(&w.as_str()) => (w.clone(), None),
                None => {
                    let next = rest.get(i + 1).filter(|n| !n.starts_with('-') && program(n).is_none()).cloned();
                    if next.is_some() {
                        i += 1;
                    }
                    (w.clone(), next)
                }
            };
            call.flags.push((name, value));
        } else if call.flags.is_empty() && w != "=" {
            path.push(w.to_ascii_lowercase());
        }
        i += 1;
    }
    let p: Vec<&str> = path.iter().map(String::as_str).collect();
    let flag = |n: &[&str]| call.flags.iter().find(|(f, _)| n.contains(&f.as_str()));
    let help = flag(&["--help", "-h"]).is_some();
    let secret = p.iter().any(|w| AZ_SECRET_WORDS.contains(w) || AZ_SECRET_PARTS.iter().any(|s| w.contains(s)));
    let data_plane = match p.first() {
        Some(&"storage") => p.get(1) != Some(&"account"),
        Some(&"keyvault") => p.len() != 2,
        _ => false,
    };
    call.read_only = match p.as_slice() {
        [] => true, // só opções: --version, --help
        _ if help => true,
        ["version"] => true,
        ["rest"] => flag(&["--method", "-m"]).is_none_or(|(_, v)| v.as_deref().is_some_and(|m| m.eq_ignore_ascii_case("get"))),
        [.., verb] => AZ_READ_VERBS.contains(verb) && !data_plane,
    };
    call.reads_secret = secret && !help;
    call.verb = (!p.is_empty()).then(|| p.join(" "));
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
        // Os comandos de leitura do `az` não entram no allow: quem aprova é
        // a guarda, que confere a assinatura; o deny do `az` é reforço.
        Profile::Leitura => json!({
            "permissions": {
                "allow": allow,
                "deny": rules(&write_commands().into_iter().chain(AZ_WRITE.iter().map(|c| c.to_string())).collect::<Vec<_>>()),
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

/// Prompt de sistema do agente preso a uma assinatura do Azure.
pub fn azure_system_prompt(b: &AzureBinding) -> String {
    format!(
        "Você está trabalhando na assinatura do Azure '{name}' (id {id}), somente leitura, com o login do az do usuário. \
         O Colmeia aprova só: az <grupo...> list e show com --subscription {id} em todo comando (ex.: az network nsg show --subscription {id} -g RG -n NOME), \
         az account show, az version e az rest --method get com --url /subscriptions/{id}/... . \
         Tudo que cria, altera, apaga, executa (invoke, run-command), troca a assinatura (account set, login) ou lê chaves, segredos, tokens, \
         connection strings e appsettings é bloqueado; az storage só no plano de gerenciamento (az storage account ...) e az keyvault só list/show do cofre. \
         Também são bloqueados --debug, --output-file e --body. Este painel não tem cluster Kubernetes: kubectl e helm são negados. \
         Escreva cada comando az por extenso: pode encadeá-los com ; e filtrar com --query, | jq, | grep ou Select-String, mas laços, variáveis ($x) e redirecionamento (>) são negados. \
         Nesta sessão não é possível criar nem editar arquivos: entregue tudo na resposta final.",
        name = b.name,
        id = b.subscription
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(p: Profile) -> Guard {
        Guard { profile: p, context: Some("aks-hml".into()), subscription: None }
    }

    const SUB: &str = "8a3e5c1f-0b2d-4e6a-9c7b-1d2e3f4a5b6c";

    fn azure() -> Guard {
        Guard { profile: Profile::Leitura, context: None, subscription: Some(SUB.into()) }
    }

    fn allowed(d: Option<Decision>) -> bool {
        matches!(d, Some(Decision::Allow(_)))
    }

    #[test]
    fn azure_aprova_list_show_e_rest_get_na_assinatura_fixa() {
        let g = azure();
        for cmd in [
            format!("az network nsg list --subscription {SUB} -o json"),
            format!("az network nsg rule list --subscription {SUB} -g RG --nsg-name app-nsg --query \"[?access=='Allow'].{{n:name,p:destinationPortRange}}\" -o table"),
            format!("az postgres flexible-server firewall-rule list --subscription {SUB} -g RG --server-name db"),
            format!("az postgres flexible-server show --subscription={SUB} -g RG -n db --query network"),
            format!("az monitor activity-log list --subscription {SUB} --resource-group RG --offset 30d"),
            format!("az storage account show --subscription {SUB} -g RG -n conta"),
            format!("az keyvault show --subscription {SUB} -n cofre"),
            format!("az rest --method get --url /subscriptions/{SUB}/providers/Microsoft.Network/publicIPAddresses?api-version=2023-09-01"),
            format!("az rest --url https://management.azure.com/subscriptions/{SUB}/resourceGroups?api-version=2021-04-01 | jq '.value[].name'"),
            format!("az vm list --subscription {SUB} -d; \"=====NICS\"; az network nic list --subscription {SUB} | Select-String -Pattern 'name|ip'"),
            format!("C:\\az\\az.cmd group list --subscription {}", SUB.to_uppercase()),
            "az account show".to_string(),
            "az version".to_string(),
            "az network nsg rule create --help".to_string(),
        ] {
            assert!(allowed(bash(&g, &cmd)), "{cmd}: {:?}", bash(&g, &cmd));
        }
    }

    #[test]
    fn azure_nega_escrita_troca_de_assinatura_e_opcoes_perigosas() {
        let g = azure();
        for cmd in [
            format!("az network nsg rule delete --subscription {SUB} -g RG --nsg-name n -n r"),
            format!("az network nsg rule update --subscription {SUB} -g RG --nsg-name n -n r --access Deny"),
            format!("az postgres flexible-server firewall-rule create --subscription {SUB} -g RG -n db --rule-name x"),
            format!("az vm run-command invoke --subscription {SUB} -g RG -n vm --command-id RunShellScript --scripts id"),
            format!("az aks command invoke --subscription {SUB} -g RG -n aks --command 'kubectl get pods'"),
            format!("az aks get-credentials --subscription {SUB} -g RG -n aks"),
            format!("az rest --method post --url /subscriptions/{SUB}/providers/x"),
            format!("az rest -m DELETE --url /subscriptions/{SUB}/resourceGroups/rg?api-version=2021-04-01"),
            format!("az rest --url /subscriptions/{SUB}/x --body '{{}}'"),
            "az rest --url /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups?api-version=2021-04-01".to_string(),
            format!("az rest --url https://vault.azure.net/secrets/x?sub={SUB}"),
            format!("az rest --url /subscriptions/{SUB}/../00000000-0000-0000-0000-000000000000"),
            "az group list --subscription 00000000-0000-0000-0000-000000000000".to_string(),
            "az group list".to_string(),
            format!("az group list --subscription {SUB} --debug"),
            format!("az group list --subscription {SUB} --output-file x.json"),
            "az account set --subscription outra".to_string(),
            "az account get-access-token".to_string(),
            "az login".to_string(),
            format!("sh -c 'az group delete --subscription {SUB} -n rg --yes'"),
            format!("az group list --subscription {SUB} | xargs az group delete --subscription {SUB} -n"),
            format!("az group list --subscription {SUB}; kubectl get pods"),
        ] {
            assert!(denied(bash(&g, &cmd)), "{cmd}: {:?}", bash(&g, &cmd));
        }
        // Variável ou redirecionamento: a guarda não aprova (dontAsk nega).
        assert_eq!(bash(&g, &format!("az group list --subscription {SUB} > grupos.json")), None);
        assert_eq!(bash(&g, &format!("az group list --subscription {SUB} --query $q")), None);
        // Variável no lugar da assinatura: não bate com a fixa, negado.
        assert!(denied(bash(&g, "az group list --subscription $s")));
    }

    #[test]
    fn azure_nao_le_chaves_segredos_nem_dados_do_storage() {
        let g = azure();
        for cmd in [
            "az storage account keys list",
            "az storage account show-connection-string",
            "az storage blob list --account-name conta -c dados",
            "az storage container list --account-name conta",
            "az keyvault secret show --vault-name cofre -n senha",
            "az keyvault secret list --vault-name cofre",
            "az keyvault key list --vault-name cofre",
            "az webapp config appsettings list -g RG -n app",
            "az webapp config connection-string list -g RG -n app",
            "az functionapp keys list -g RG -n f",
            "az acr credential show -n reg",
            "az cosmosdb keys list -g RG -n c",
            "az monitor app-insights api-key show -g RG --app a",
            "az containerapp secret list -g RG -n c",
            "az redis list-keys -g RG -n r",
            "az ad sp credential list --id x",
        ] {
            let cmd = format!("{cmd} --subscription {SUB}");
            assert!(denied(bash(&g, &cmd)), "{cmd}: {:?}", bash(&g, &cmd));
        }
        // A ajuda de um comando de segredo não mostra segredo.
        assert!(allowed(bash(&g, "az keyvault secret show --help")));
    }

    #[test]
    fn painel_de_cluster_continua_ignorando_o_az_e_o_do_azure_nao_tem_kubectl() {
        // Num painel de cluster o `az` segue as regras do Claude Code, como antes.
        for p in Profile::ALL {
            assert_eq!(bash(&guard(p), "az group list"), None, "{p:?}");
        }
        assert!(allowed(bash(&guard(Profile::Leitura), "kubectl get pods")));
        // No painel do Azure não há cluster.
        let g = azure();
        for cmd in ["kubectl get pods", "helm list -A", "kubectl.exe get ns"] {
            let d = bash(&g, cmd);
            assert!(matches!(&d, Some(Decision::Deny(r)) if r.contains("não está ligado a um cluster")), "{cmd}: {d:?}");
        }
        assert!(denied(g.check("Read", &json!({ "file_path": "C:\\Users\\u\\.kube\\config" }))));
    }

    #[test]
    fn painel_do_azure_nao_sai_do_login_que_o_colmeia_escolheu() {
        let g = azure();
        for cmd in [
            format!("AZURE_CONFIG_DIR=/home/u/.config/x az vm list --subscription {SUB}"),
            "export AZURE_CONFIG_DIR=/tmp/outro".into(),
            "$env:AZURE_CONFIG_DIR = 'C:\\Users\\u\\x'".into(),
            "$env:azure_config_dir='C:\\x'".into(),
            "cat ~/.azure/msal_token_cache.json".into(),
            "Get-Content C:\\Users\\u\\.azure\\azureProfile.json".into(),
        ] {
            let d = bash(&g, &cmd);
            assert!(matches!(&d, Some(Decision::Deny(r)) if r.contains(".azure") || r.contains("AZURE_CONFIG_DIR")), "{cmd}: {d:?}");
        }
        for tool in ["Read", "Grep", "Glob"] {
            assert!(denied(g.check(tool, &json!({ "file_path": "C:\\Users\\u\\.azure\\msal_token_cache.json", "path": "/home/u/.azure" }))), "{tool}");
        }
        // Ler a configuração de um recurso continua normal.
        assert!(allowed(bash(&g, &format!("az vm list --subscription {SUB}"))));
        // Num painel de cluster esta regra não se aplica (lá o az segue as regras do Claude Code).
        assert_eq!(bash(&guard(Profile::Leitura), "cat ~/.azure/config"), None);
    }

    #[test]
    fn regras_de_leitura_reforcam_o_bloqueio_do_az() {
        let deny = settings_permissions(Profile::Leitura)["permissions"]["deny"].as_array().unwrap().clone();
        for r in ["Bash(az login)", "PowerShell(az account set *)", "Bash(az rest --method post *)", "Bash(az account get-access-token *)"] {
            assert!(deny.contains(&json!(r)), "{r}");
        }
        let p = azure_system_prompt(&AzureBinding { subscription: SUB.into(), name: "Assinatura".into() });
        assert!(p.contains(&format!("--subscription {SUB}")) && p.contains("kubectl e helm são negados"), "{p}");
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
                "$env:KUBECONFIG='C:\\x'; kubectl get pods",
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
