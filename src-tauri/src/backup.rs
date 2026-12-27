//! Backup cifrado do histórico do Colmeia.
//!
//! O que entra no backup: a pasta de dados do Colmeia (lista, rotinas,
//! custos, anexos) e os transcripts do Claude Code (`~/.claude/projects`).
//!
//! Como: na configuração geramos uma **chave de backup** (par age x25519). Cada
//! arquivo é comprimido (gzip) e cifrado para essa chave — rápido, sem derivar
//! senha por arquivo. A chave secreta vive cifrada com a **senha do usuário**
//! (age/scrypt, uma vez só) num arquivo `chave.age` dentro do repositório. Só o
//! que mudou desde o último backup é recifrado.
//!
//! Vantagens: trocar a senha só recifra a `chave.age` (nada dos dados); o
//! primeiro backup de milhares de arquivos não paga scrypt em cada um.
//!
//! A senha e o token ficam no cofre do sistema para o backup das 23h59 rodar
//! sozinho; o usuário também guarda a senha para restaurar em outro PC.

use age::secrecy::ExposeSecret;
use std::io::{Read, Write};

// --- Cifra ---------------------------------------------------------------------

fn gzip(plain: &[u8]) -> Result<Vec<u8>, String> {
    use flate2::{write::GzEncoder, Compression};
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(plain).map_err(|e| format!("compressão: {e}"))?;
    gz.finish().map_err(|e| format!("compressão: {e}"))
}

fn gunzip(comprimido: &[u8]) -> Result<Vec<u8>, String> {
    use flate2::read::GzDecoder;
    let mut gz = GzDecoder::new(comprimido);
    let mut plain = Vec::new();
    gz.read_to_end(&mut plain).map_err(|e| format!("descompressão: {e}"))?;
    Ok(plain)
}

/// Gera uma chave de backup. Devolve (chave_secreta, destinatário), ambas em
/// texto bech32 (`AGE-SECRET-KEY-...` e `age1...`).
pub fn gerar_chave() -> (String, String) {
    let id = age::x25519::Identity::generate();
    (id.to_string().expose_secret().to_owned(), id.to_public().to_string())
}

/// Comprime e cifra `plain` para o destinatário (`age1...`). Rápido: não deriva
/// senha. Usado em cada arquivo de dados.
pub fn seal_dest(destinatario: &str, plain: &[u8]) -> Result<Vec<u8>, String> {
    let recipient: age::x25519::Recipient = destinatario.parse().map_err(|e: &str| format!("destinatário inválido: {e}"))?;
    let comprimido = gzip(plain)?;
    let enc = age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
        .map_err(|e| format!("cifra: {e}"))?;
    let mut out = Vec::new();
    let mut w = enc.wrap_output(&mut out).map_err(|e| format!("cifra: {e}"))?;
    w.write_all(&comprimido).map_err(|e| format!("cifra: {e}"))?;
    w.finish().map_err(|e| format!("cifra: {e}"))?;
    Ok(out)
}

/// Decifra o que `seal_dest` gerou, com a chave secreta (`AGE-SECRET-KEY-...`).
pub fn open_chave(chave: &str, sealed: &[u8]) -> Result<Vec<u8>, String> {
    let id: age::x25519::Identity = chave.parse().map_err(|e: &str| format!("chave inválida: {e}"))?;
    let dec = age::Decryptor::new(sealed).map_err(|e| format!("arquivo de backup inválido: {e}"))?;
    let mut r = dec
        .decrypt(std::iter::once(&id as &dyn age::Identity))
        .map_err(|_| "não consegui decifrar (chave errada ou arquivo corrompido)".to_string())?;
    let mut comprimido = Vec::new();
    r.read_to_end(&mut comprimido).map_err(|e| format!("decifra: {e}"))?;
    gunzip(&comprimido)
}

/// Cifra `plain` com a `senha` (age/scrypt). Usado só na `chave.age`, uma vez.
pub fn seal_senha(plain: &[u8], senha: &str) -> Result<Vec<u8>, String> {
    let enc = age::Encryptor::with_user_passphrase(age::secrecy::SecretString::from(senha.to_string()));
    let mut out = Vec::new();
    let mut w = enc.wrap_output(&mut out).map_err(|e| format!("cifra: {e}"))?;
    w.write_all(plain).map_err(|e| format!("cifra: {e}"))?;
    w.finish().map_err(|e| format!("cifra: {e}"))?;
    Ok(out)
}

/// Decifra o que `seal_senha` gerou. Senha errada vira erro.
pub fn open_senha(sealed: &[u8], senha: &str) -> Result<Vec<u8>, String> {
    let dec = age::Decryptor::new(sealed).map_err(|e| format!("arquivo inválido: {e}"))?;
    let id = age::scrypt::Identity::new(age::secrecy::SecretString::from(senha.to_string()));
    let mut r = dec
        .decrypt(std::iter::once(&id as &dyn age::Identity))
        .map_err(|_| "senha incorreta".to_string())?;
    let mut plain = Vec::new();
    r.read_to_end(&mut plain).map_err(|e| format!("decifra: {e}"))?;
    Ok(plain)
}

/// SHA-256 do conteúdo em texto claro, em hex. Serve para só recifrar o que
/// mudou desde o último backup.
pub fn hash(plain: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(plain);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

// --- Configuração e segredos ---------------------------------------------------

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Serviço no cofre do sistema (Credential Manager no Windows). Guardamos o
/// token do GitHub e a senha de cifra ali para o backup das 23h59 rodar
/// sozinho, protegidos pelo login do usuário.
const COFRE: &str = "Colmeia-Backup";
/// Arquivo da chave de backup dentro do repositório.
const CHAVE_ARQ: &str = "chave.age";

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct BackupCfg {
    /// Backup diário (23h59) ligado.
    #[serde(default)]
    pub ativo: bool,
    /// Por enquanto só "github".
    #[serde(default)]
    pub destino: String,
    /// "login/repo" no GitHub.
    #[serde(default)]
    pub repo: String,
    /// Destinatário público da chave de backup (`age1...`). Cifrar não exige a
    /// senha; por isso o backup diário roda sem desbloquear nada.
    #[serde(default)]
    pub destinatario: String,
    /// Último backup bem-sucedido (unix, segundos). 0 = nunca.
    #[serde(default)]
    pub ultimo_em: i64,
    /// Resumo do último resultado, para mostrar na tela.
    #[serde(default)]
    pub ultimo_status: String,
    /// Já passou pela configuração inicial (repo criado, chave gravada).
    #[serde(default)]
    pub configurado: bool,
}

fn cfg_file() -> Result<PathBuf, String> {
    crate::session::dir().map(|d| d.join("backup.json")).map_err(|e| e.to_string())
}

pub fn ler_cfg() -> BackupCfg {
    cfg_file()
        .ok()
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn gravar_cfg(c: &BackupCfg) -> Result<(), String> {
    let f = cfg_file()?;
    let json = serde_json::to_vec_pretty(c).map_err(|e| e.to_string())?;
    crate::session::write_atomic(&f, &json).map_err(|e| e.to_string())
}

fn guardar_segredo(chave: &str, valor: &str) -> Result<(), String> {
    keyring::Entry::new(COFRE, chave)
        .and_then(|e| e.set_password(valor))
        .map_err(|e| format!("não consegui guardar no cofre do sistema: {e}"))
}

fn ler_segredo(chave: &str) -> Result<String, String> {
    keyring::Entry::new(COFRE, chave)
        .and_then(|e| e.get_password())
        .map_err(|e| format!("segredo '{chave}' não está no cofre: {e}"))
}

fn apagar_segredo(chave: &str) {
    if let Ok(e) = keyring::Entry::new(COFRE, chave) {
        let _ = e.delete_credential();
    }
}

// --- O que entra no backup -----------------------------------------------------

/// Caminho do repositório git do backup (sem criar a pasta).
fn repo_path() -> Result<PathBuf, String> {
    crate::session::dir().map(|d| d.join("backup-repo")).map_err(|e| e.to_string())
}

/// Pasta local onde fica o repositório git do backup (cópia de trabalho).
fn repo_dir() -> Result<PathBuf, String> {
    let d = repo_path()?;
    crate::session::private_dir(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

/// Pasta temporária de trabalho (configurar/restaurar), irmã do backup-repo.
/// Começa sempre limpa; fica de fora do backup (ver `pular`).
fn tmp_dir(sufixo: &str) -> Result<PathBuf, String> {
    let d = crate::session::dir().map_err(|e| e.to_string())?.join(format!("backup-tmp-{sufixo}"));
    let _ = std::fs::remove_dir_all(&d);
    crate::session::private_dir(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

/// Promove a pasta temporária a `backup-repo`. Troca por rename (não por
/// apagar-depois-renomear): move a atual para o lado, põe a nova no lugar e só
/// então apaga a antiga — se o segundo passo falhar, volta a antiga. Assim um
/// arquivo preso (antivírus) não deixa o backup local pela metade.
fn promover(tmp: &Path) -> Result<(), String> {
    let destino = repo_path()?;
    let erro = |e: std::io::Error| format!("não consegui finalizar o backup local: {e}");
    if destino.exists() {
        // Nome `backup-tmp-*`: fica fora do backup (ver `pular`).
        let old = crate::session::dir().map_err(|e| e.to_string())?.join("backup-tmp-old");
        let _ = std::fs::remove_dir_all(&old);
        std::fs::rename(&destino, &old).map_err(erro)?;
        if let Err(e) = std::fs::rename(tmp, &destino) {
            let _ = std::fs::rename(&old, &destino); // desfaz
            return Err(erro(e));
        }
        let _ = std::fs::remove_dir_all(&old);
        Ok(())
    } else {
        std::fs::rename(tmp, &destino).map_err(erro)
    }
}

/// Uma origem do backup: (rótulo, pasta-raiz).
type Origem = (&'static str, PathBuf);

/// Lista (rótulo-de-origem, pasta-raiz) do que entra no backup. Só inclui
/// `claude` se a pasta de conversas existir (na coleta, só entra o que há).
fn origens() -> Result<Vec<Origem>, String> {
    let mut v = Vec::new();
    v.push(("colmeia", crate::session::dir().map_err(|e| e.to_string())?));
    if let Some(h) = crate::app::home() {
        let proj = h.join(".claude").join("projects");
        if proj.is_dir() {
            v.push(("claude", proj));
        }
    }
    Ok(v)
}

/// Origens de DESTINO na restauração: sempre inclui `colmeia` e `claude`, mesmo
/// que `~/.claude/projects` ainda não exista (PC novo onde o Claude Code nunca
/// rodou). A pasta é criada na hora de gravar.
fn origens_destino() -> Result<Vec<Origem>, String> {
    let mut v = vec![("colmeia", crate::session::dir().map_err(|e| e.to_string())?)];
    if let Some(h) = crate::app::home() {
        v.push(("claude", h.join(".claude").join("projects")));
    }
    Ok(v)
}

/// Caminho real de um relpath "rótulo/sub", pela lista de origens. `None` se o
/// rótulo não existe (prefixo desconhecido). Nunca escapa da raiz (`junta`).
fn destino_em(origens: &[Origem], rel: &str) -> Option<PathBuf> {
    let (rotulo, sub) = rel.split_once('/')?;
    let (_, raiz) = origens.iter().find(|(r, _)| *r == rotulo)?;
    Some(junta(raiz, sub))
}

/// `true` se este caminho não deve entrar no backup: coisas efêmeras, o próprio
/// repositório do backup (recursão), ou o `backup.json` (muda a cada rodada e
/// faria o backup nunca parecer "sem novidade").
fn pular(raiz_rotulo: &str, rel: &str) -> bool {
    if raiz_rotulo == "colmeia" {
        let primeiro = rel.split('/').next().unwrap_or("");
        // backup-repo (recursão), backup-tmp-* (pastas de trabalho de
        // configurar/restaurar) e run* (efêmeros).
        if primeiro == "backup-repo" || primeiro.starts_with("backup-tmp") || primeiro.starts_with("run") {
            return true;
        }
        if rel == "backup.json" {
            return true;
        }
    }
    rel.ends_with(".tmp")
}

/// Caminho relativo com "/" a partir de uma raiz.
fn rel_slash(raiz: &Path, arq: &Path) -> Option<String> {
    arq.strip_prefix(raiz).ok().map(|p| {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    })
}

fn listar_recursivo(raiz: &Path, atual: &Path, out: &mut Vec<PathBuf>) {
    let rd = match std::fs::read_dir(atual) {
        Ok(rd) => rd,
        Err(_) => return,
    };
    for e in rd.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => listar_recursivo(raiz, &p, out),
            Ok(t) if t.is_file() => out.push(p),
            _ => {}
        }
    }
}

/// O que a coleta encontrou: conteúdos lidos e os caminhos que existem mas não
/// deram para ler agora (travados por outro programa) — esses não devem ser
/// tratados como apagados.
#[derive(Default)]
struct Coleta {
    conteudos: BTreeMap<String, Vec<u8>>,
    ilegiveis: std::collections::BTreeSet<String>,
}

fn coletar_de(origens: &[Origem]) -> Result<Coleta, String> {
    let mut c = Coleta::default();
    for (rotulo, raiz) in origens {
        let mut arquivos = Vec::new();
        listar_recursivo(raiz, raiz, &mut arquivos);
        for arq in arquivos {
            let Some(rel) = rel_slash(raiz, &arq) else { continue };
            if pular(rotulo, &rel) {
                continue;
            }
            let chave = format!("{rotulo}/{rel}");
            match std::fs::read(&arq) {
                Ok(bytes) => {
                    c.conteudos.insert(chave, bytes);
                }
                Err(_) => {
                    c.ilegiveis.insert(chave);
                }
            }
        }
    }
    Ok(c)
}

/// `true` se o arquivo de origem de um relpath ainda existe numa das origens.
fn fonte_existe(origens: &[Origem], rel: &str) -> bool {
    destino_em(origens, rel).map(|p| p.exists()).unwrap_or(false)
}

// --- Manifesto (o que já foi cifrado, para não recifrar tudo) ------------------

#[derive(Serialize, Deserialize, Default)]
struct Manifesto {
    /// Destinatário (chave pública) com que os `.age` foram cifrados. Se mudar,
    /// tudo precisa ser recifrado (os arquivos antigos estão com a chave velha).
    #[serde(default)]
    destinatario: String,
    /// relpath → sha256 do texto claro guardado no último backup.
    #[serde(default)]
    arquivos: BTreeMap<String, String>,
}

/// Lê o estado de incremento local. Fica em `manifesto.json`, que NÃO vai para
/// o GitHub (está no `.gitignore`): o backup diário só tem a chave pública e
/// precisa ler esse estado em texto claro. Para restaurar há o `manifesto.age`,
/// cifrado.
fn ler_manifesto(dir: &Path) -> Manifesto {
    std::fs::read(dir.join("manifesto.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

// --- Backup de fato ------------------------------------------------------------

/// Resultado de um backup, para mostrar na tela e guardar no `ultimo_status`.
#[derive(Serialize)]
pub struct Resultado {
    pub mudaram: usize,
    pub total: usize,
    pub resumo: String,
}

/// O que a cifragem produziu, sem mexer em git nem em config.
struct Empacote {
    mudaram: usize,
    total: usize,
    ilegiveis: usize,
}

/// Cifra, dentro de `dir`, o que mudou nas origens reais. Não envia nada.
fn empacotar(dir: &Path, destinatario: &str) -> Result<Empacote, String> {
    empacotar_com(dir, destinatario, &origens()?)
}

/// Como `empacotar`, mas com a lista de origens explícita (para testar o ciclo
/// em disco, sem depender das pastas reais). Não envia nada.
fn empacotar_com(dir: &Path, destinatario: &str, origens: &[Origem]) -> Result<Empacote, String> {
    let dados = dir.join("dados");
    let coleta = coletar_de(origens)?;
    let mut manifesto = ler_manifesto(dir);
    // A chave de backup mudou (reconfiguração)? Os `.age` antigos estão com a
    // chave velha e seriam impossíveis de restaurar: recifra tudo do zero.
    if manifesto.destinatario != destinatario {
        let _ = std::fs::remove_dir_all(&dados);
        manifesto.arquivos.clear();
        manifesto.destinatario = destinatario.to_string();
    }
    crate::session::private_dir(&dados).map_err(|e| e.to_string())?;
    let mut mudaram = 0usize;

    // Cifra só o que é novo ou mudou.
    for (rel, bytes) in &coleta.conteudos {
        let h = hash(bytes);
        if manifesto.arquivos.get(rel) == Some(&h) {
            continue;
        }
        let selado = seal_dest(destinatario, bytes)?;
        let destino = dados.join(format!("{rel}.age"));
        if let Some(pai) = destino.parent() {
            std::fs::create_dir_all(pai).map_err(|e| e.to_string())?;
        }
        std::fs::write(&destino, selado).map_err(|e| e.to_string())?;
        manifesto.arquivos.insert(rel.clone(), h);
        mudaram += 1;
    }

    // Tira do backup só o que REALMENTE sumiu da origem (um arquivo travado,
    // ilegível agora, continua no backup com a versão anterior).
    let sumiram: Vec<String> = manifesto
        .arquivos
        .keys()
        .filter(|k| !coleta.conteudos.contains_key(*k) && !coleta.ilegiveis.contains(*k) && !fonte_existe(origens, k))
        .cloned()
        .collect();
    for rel in sumiram {
        let _ = std::fs::remove_file(dados.join(format!("{rel}.age")));
        manifesto.arquivos.remove(&rel);
        mudaram += 1;
    }

    let total = manifesto.arquivos.len();
    // Só reescreve o índice/README quando algo mudou (o manifesto.age muda a
    // cada cifragem; reescrever sempre geraria commit/push à toa).
    if mudaram > 0 {
        let mj = serde_json::to_vec_pretty(&manifesto).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("manifesto.json"), &mj).map_err(|e| e.to_string())?;
        let m_cifrado = seal_dest(destinatario, &mj)?;
        std::fs::write(dir.join("manifesto.age"), m_cifrado).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("LEIA-ME.txt"), leia_me()).map_err(|e| e.to_string())?;
    }
    Ok(Empacote { mudaram, total, ilegiveis: coleta.ilegiveis.len() })
}

/// Empacota em `dir` e envia a `repo`. Não mexe em config nem em segredos — o
/// chamador decide quando promover a cópia local.
fn rodar_em(dir: &Path, repo: &str, destinatario: &str, token: &str) -> Result<Resultado, String> {
    let e = empacotar(dir, destinatario)?;
    let mut resumo = if e.mudaram == 0 {
        "nada mudou desde o último backup".to_string()
    } else {
        format!("{} arquivo(s) atualizados de {}", e.mudaram, e.total)
    };
    if e.ilegiveis > 0 {
        resumo.push_str(&format!("; {} arquivo(s) em uso ficaram com a versão anterior", e.ilegiveis));
    }
    // Sempre chama o envio: ele comita só se houver mudança (nada de commit
    // vazio) e sempre dá push — assim um commit que ficou sem enviar (push que
    // falhou antes) sobe no backup seguinte, mesmo que agora "nada mudou".
    enviar_github(dir, repo, token, e.mudaram)?;
    Ok(Resultado { mudaram: e.mudaram, total: e.total, resumo })
}

/// Roda o backup diário/agora: usa a cópia local já existente. Recusa se o
/// estado local estiver inconsistente (sem a chave), para não publicar lixo.
pub fn rodar(destinatario: &str, token: &str) -> Result<Resultado, String> {
    let c = ler_cfg();
    if c.repo.is_empty() {
        return Err("backup ainda não configurado".into());
    }
    if destinatario.is_empty() {
        return Err("sem a chave de backup; configure de novo".into());
    }
    let dir = repo_dir()?;
    // Guarda: a cópia local tem de ter a chave do backup; se não tem, algo
    // ficou pela metade — melhor configurar/restaurar de novo do que publicar.
    if !dir.join(CHAVE_ARQ).exists() {
        return Err("o backup local está inconsistente; use \"Restaurar neste PC\" ou configure de novo".into());
    }
    let r = rodar_em(&dir, &c.repo, destinatario, token)?;
    let mut c = ler_cfg();
    c.ultimo_em = agora();
    c.ultimo_status = r.resumo.clone();
    gravar_cfg(&c)?;
    Ok(r)
}

fn leia_me() -> &'static str {
    "Backup do Colmeia. O conteúdo dos arquivos (dados/*.age) e o índice\n\
     (manifesto.age) vão comprimidos e cifrados com uma chave de backup; a\n\
     chave fica em chave.age, protegida pela sua senha. Sem a senha, o conteúdo\n\
     não pode ser lido. Para restaurar, use o Colmeia: Configurações > Backup >\n\
     Restaurar neste PC.\n"
}

fn agora() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// --- GitHub --------------------------------------------------------------------

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = std::process::Command::new("git");
    cmd.current_dir(dir).args(args);
    crate::app::no_console(&mut cmd);
    let out = cmd.output().map_err(|e| format!("git não encontrado (instale o Git): {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { format!("git {args:?} falhou") } else { err })
    }
}

/// URL de push/fetch com o token embutido. Nunca é gravada num remote: só é
/// passada direto para `git push`/`git fetch`, para o token não ficar no
/// `.git/config`.
fn url_token(repo: &str, token: &str) -> String {
    format!("https://x-access-token:{token}@github.com/{repo}.git")
}

/// Garante o repo local em `main`, sem nenhum remote salvo.
fn preparar_repo(dir: &Path) -> Result<(), String> {
    if !dir.join(".git").is_dir() {
        git(dir, &["init", "-q"])?;
    }
    // Sempre no branch main; sem remote (o token entra só na URL do push/fetch).
    let _ = git(dir, &["checkout", "-q", "-B", "main"]);
    let _ = git(dir, &["config", "user.name", "Colmeia Backup"]);
    let _ = git(dir, &["config", "user.email", "backup@colmeia.local"]);
    // Nada de conversão de fim de linha: os .age são binários e o Git do Windows
    // com core.autocrlf=true trocava LF por CRLF em arquivos pequenos, deixando
    // o backup impossível de restaurar.
    let _ = git(dir, &["config", "core.autocrlf", "false"]);
    let _ = std::fs::write(dir.join(".gitattributes"), "* -text\n");
    // O estado de incremento (manifesto.json, texto puro) fica só local.
    let _ = std::fs::write(dir.join(".gitignore"), "manifesto.json\n");
    Ok(())
}

/// Comita tudo e empurra para o GitHub.
fn enviar_github(dir: &Path, repo: &str, token: &str, mudaram: usize) -> Result<(), String> {
    preparar_repo(dir)?;
    git(dir, &["add", "-A"])?;
    let limpo = git(dir, &["status", "--porcelain"]).map(|s| s.is_empty()).unwrap_or(false);
    if !limpo {
        let msg = format!("Backup {} ({mudaram} alteração(ões))", chrono::Local::now().format("%d/%m/%Y %H:%M"));
        git(dir, &["commit", "-q", "-m", &msg])?;
    }
    git(dir, &["push", "-q", &url_token(repo, token), "HEAD:main"]).map_err(|e| mascara(&e, token))?;
    Ok(())
}

fn mascara(msg: &str, token: &str) -> String {
    let m = if token.is_empty() { msg.to_string() } else { msg.replace(token, "***") };
    // O git recusa o push quando o remoto está à frente — quase sempre é outro
    // PC usando o mesmo backup. Troca a mensagem crua por uma orientação.
    if m.contains("fetch first") || m.contains("non-fast-forward") || m.contains("[rejected]") {
        return "outro computador já está usando este backup. Deixe só um PC com o backup ligado (desconecte nos outros em Configurações → Backup) ou use \"Restaurar neste PC\" aqui.".to_string();
    }
    m
}

fn api() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent("Colmeia")
        .build()
        .unwrap_or_default()
}

/// Login do dono do token (para montar "login/repo").
fn github_login(token: &str) -> Result<String, String> {
    let resp = api()
        .get("https://api.github.com/user")
        .bearer_auth(token)
        .send()
        .map_err(|e| format!("não consegui falar com o GitHub: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("o GitHub recusou o token ({})", resp.status()));
    }
    let v: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
    v.get("login")
        .and_then(|l| l.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "o GitHub não devolveu o usuário".into())
}

/// Confere que o repositório é privado (`GET /repos/{repo}`).
fn exige_privado(token: &str, repo: &str) -> Result<(), String> {
    let resp = api()
        .get(format!("https://api.github.com/repos/{repo}"))
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| format!("não consegui falar com o GitHub: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("não consegui conferir o repositório ({})", resp.status()));
    }
    let v: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
    if v.get("private").and_then(|p| p.as_bool()) == Some(true) {
        Ok(())
    } else {
        Err("esse repositório é público; o backup só vai para repositório privado".into())
    }
}

/// Cria o repositório privado no GitHub. Se já existir, confere que é privado.
fn criar_repo(token: &str, repo: &str, nome: &str) -> Result<(), String> {
    let resp = api()
        .post("https://api.github.com/user/repos")
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
        .json(&serde_json::json!({
            "name": nome,
            "private": true,
            "auto_init": false,
            "description": "Backup cifrado do Colmeia"
        }))
        .send()
        .map_err(|e| format!("não consegui falar com o GitHub: {e}"))?;
    let status = resp.status();
    if status.is_success() {
        return Ok(());
    }
    let corpo = resp.text().unwrap_or_default();
    // Já existe: só seguimos se for privado.
    if status.as_u16() == 422 && corpo.contains("already exists") {
        return exige_privado(token, repo);
    }
    Err(format!("o GitHub recusou criar o repositório ({status}): {corpo}"))
}

/// Traz o conteúdo do repo remoto para `dir` sem salvar remote (token só na
/// URL do fetch). Devolve `false` se o remoto ainda está vazio.
fn puxar(dir: &Path, repo: &str, token: &str) -> Result<bool, String> {
    preparar_repo(dir)?;
    let refs = git(dir, &["ls-remote", &url_token(repo, token), "main"]).map_err(|e| mascara(&e, token))?;
    if refs.trim().is_empty() {
        return Ok(false); // repositório recém-criado, sem nada ainda.
    }
    git(dir, &["fetch", "-q", &url_token(repo, token), "main"]).map_err(|e| mascara(&e, token))?;
    git(dir, &["reset", "-q", "--hard", "FETCH_HEAD"]).map_err(|e| mascara(&e, token))?;
    Ok(true)
}

// --- Fluxos chamados pela interface --------------------------------------------

/// Configuração inicial: cria o repo privado, gera a chave de backup (cifrada
/// com a senha), guarda os segredos, faz o primeiro backup e agenda o diário.
pub fn configurar_github(repo_nome: &str, token: &str, senha: &str) -> Result<Resultado, String> {
    let repo_nome = repo_nome.trim();
    let token = token.trim();
    if repo_nome.is_empty() {
        return Err("dê um nome ao repositório".into());
    }
    if token.is_empty() {
        return Err("cole o token do GitHub".into());
    }
    if senha.len() < 8 {
        return Err("a senha precisa de pelo menos 8 caracteres".into());
    }
    let login = github_login(token)?;
    let repo = format!("{login}/{repo_nome}");
    criar_repo(token, &repo, repo_nome)?;

    // Trabalha numa pasta temporária: o `backup-repo` atual (se houver um backup
    // que funciona) só é tocado no fim, quando tudo já deu certo.
    let tmp = tmp_dir("setup")?;
    let resultado = configurar_em(&tmp, &repo, token, senha);
    if resultado.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    let (r, destinatario) = resultado?;

    // Deu certo: promove a cópia local, grava segredos e config, e agenda.
    promover(&tmp)?;
    guardar_segredo("github-token", token)?;
    guardar_segredo("senha", senha)?;
    let mut c = ler_cfg();
    c.destino = "github".into();
    c.repo = repo;
    c.destinatario = destinatario;
    c.configurado = true;
    c.ultimo_em = agora();
    c.ultimo_status = r.resumo.clone();
    c.ativo = true;
    if let Err(e) = agendar(true) {
        c.ativo = false;
        c.ultimo_status = format!("backup feito, mas não consegui agendar o diário: {e}");
    }
    gravar_cfg(&c)?;
    Ok(r)
}

/// Monta o backup inicial dentro de `tmp` (chave nova + primeiro envio). Só
/// lê/grava em `tmp`; não mexe em config, segredos nem no `backup-repo`.
fn configurar_em(tmp: &Path, repo: &str, token: &str, senha: &str) -> Result<(Resultado, String), String> {
    // Se o repo remoto já tem um backup, não dá para criar outra chave por cima:
    // os dados antigos ficariam ilegíveis. Mande restaurar.
    if puxar(tmp, repo, token)? && tmp.join(CHAVE_ARQ).exists() {
        return Err("esse repositório já tem um backup. Use \"Restaurar neste PC\" com a senha dele.".into());
    }
    // Chave de backup nova, guardada cifrada com a senha.
    let (secreta, destinatario) = gerar_chave();
    let chave_cifrada = seal_senha(secreta.as_bytes(), senha)?;
    std::fs::write(tmp.join(CHAVE_ARQ), chave_cifrada).map_err(|e| e.to_string())?;
    let r = rodar_em(tmp, repo, &destinatario, token)?;
    Ok((r, destinatario))
}

/// "Backup agora": usa a chave pública da config e o token do cofre. Não pede
/// a senha (cifrar não precisa dela).
pub fn backup_agora() -> Result<Resultado, String> {
    let c = ler_cfg();
    if !c.configurado {
        return Err("configure o backup primeiro".into());
    }
    let token = ler_segredo("github-token")?;
    rodar(&c.destinatario, &token)
}

/// Liga/desliga o backup diário das 23h59.
pub fn definir_ativo(ativo: bool) -> Result<(), String> {
    let mut c = ler_cfg();
    if ativo && !c.configurado {
        return Err("configure o backup primeiro".into());
    }
    c.ativo = ativo;
    gravar_cfg(&c)?;
    agendar(ativo)
}

/// Troca a senha de cifra: recifra só a `chave.age` (os dados não mudam) e
/// envia. Rápido.
pub fn trocar_senha(antiga: &str, nova: &str) -> Result<(), String> {
    if nova.len() < 8 {
        return Err("a senha nova precisa de pelo menos 8 caracteres".into());
    }
    let c = ler_cfg();
    if !c.configurado {
        return Err("configure o backup primeiro".into());
    }
    let token = ler_segredo("github-token")?;
    let dir = repo_dir()?;
    let caminho = dir.join(CHAVE_ARQ);
    let antes = std::fs::read(&caminho).map_err(|_| "não achei a chave do backup aqui".to_string())?;
    let secreta = open_senha(&antes, antiga).map_err(|_| "a senha atual não confere".to_string())?;
    let recifrada = seal_senha(&secreta, nova)?;

    // Troca atômica: se o envio falhar, volta a chave e o commit ao estado
    // anterior, para a senha antiga continuar valendo (nada fica pela metade).
    preparar_repo(&dir)?;
    std::fs::write(&caminho, &recifrada).map_err(|e| e.to_string())?;
    git(&dir, &["add", "-A"])?;
    git(&dir, &["commit", "-q", "-m", "Troca da senha de cifra"])?;
    if let Err(e) = git(&dir, &["push", "-q", &url_token(&c.repo, &token), "HEAD:main"]).map_err(|e| mascara(&e, &token)) {
        let _ = git(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
        let _ = std::fs::write(&caminho, &antes);
        return Err(e);
    }
    guardar_segredo("senha", nova)?;
    Ok(())
}

/// Desfaz a configuração: apaga segredos, a cópia local e desliga o
/// agendamento. Não apaga o que já foi enviado ao GitHub.
pub fn desconectar() -> Result<(), String> {
    apagar_segredo("github-token");
    apagar_segredo("senha");
    let _ = agendar(false);
    if let Ok(d) = repo_dir() {
        let _ = std::fs::remove_dir_all(&d);
    }
    gravar_cfg(&BackupCfg::default())
}

/// Restaura o backup num PC: baixa o repo, abre a chave com a senha, decifra e
/// grava os arquivos de volta em seus lugares. Devolve quantos arquivos voltaram.
pub fn restaurar(repo: &str, token: &str, senha: &str) -> Result<usize, String> {
    let repo = repo.trim();
    let token = token.trim();
    if repo.is_empty() || !repo.contains('/') {
        return Err("informe o repositório como login/nome".into());
    }
    // Trabalha numa pasta temporária: se qualquer passo falhar (nome errado,
    // repo público, senha errada, sem internet), o `backup-repo` atual — que
    // pode ser um backup que funciona — fica intacto.
    let tmp = tmp_dir("restore")?;
    let resultado = restaurar_em(&tmp, repo, token, senha);
    if resultado.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    let (voltaram, destinatario) = resultado?;

    // Deu certo: promove a cópia local, grava segredos e config, e religa o
    // diário (este PC passa a ser o que faz o backup).
    promover(&tmp)?;
    guardar_segredo("github-token", token)?;
    guardar_segredo("senha", senha)?;
    let mut c = ler_cfg();
    c.destino = "github".into();
    c.repo = repo.into();
    c.destinatario = destinatario;
    c.configurado = true;
    c.ativo = true;
    if let Err(e) = agendar(true) {
        c.ativo = false;
        c.ultimo_status = format!("restaurado, mas não consegui agendar o diário: {e}");
    }
    gravar_cfg(&c)?;
    Ok(voltaram)
}

/// Baixa o backup em `tmp`, confere que é privado, abre a chave e o índice e
/// grava os arquivos de volta. Só grava nos destinos reais depois de abrir a
/// chave e o manifesto (senha errada falha antes de mexer em qualquer arquivo).
/// Não mexe em config, segredos nem no `backup-repo`.
fn restaurar_em(tmp: &Path, repo: &str, token: &str, senha: &str) -> Result<(usize, String), String> {
    exige_privado(token, repo)?;
    if !puxar(tmp, repo, token)? {
        return Err("esse repositório está vazio: não há backup para restaurar".into());
    }

    // Abre a chave de backup com a senha.
    let cifrada = std::fs::read(tmp.join(CHAVE_ARQ)).map_err(|_| "esse repositório não tem a chave do backup".to_string())?;
    let secreta_bytes = open_senha(&cifrada, senha)?;
    let secreta = String::from_utf8(secreta_bytes).map_err(|_| "chave de backup corrompida".to_string())?;
    let destinatario = secreta
        .parse::<age::x25519::Identity>()
        .map(|id| id.to_public().to_string())
        .map_err(|e: &str| format!("chave de backup inválida: {e}"))?;

    let voltaram = desempacotar_com(tmp, &secreta, &origens_destino()?)?;
    Ok((voltaram, destinatario))
}

/// Abre o índice cifrado de `dir`, decifra cada arquivo com a chave `secreta` e
/// grava de volta nas origens. Reconstrói o `manifesto.json` local. É a parte do
/// restaurar sem rede — dá para testar o ciclo em disco.
fn desempacotar_com(dir: &Path, secreta: &str, origens: &[Origem]) -> Result<usize, String> {
    let m_cifrado = std::fs::read(dir.join("manifesto.age")).map_err(|_| "esse repositório não tem o índice do backup".to_string())?;
    let m_bytes = open_chave(secreta, &m_cifrado)?;
    let manifesto: Manifesto = serde_json::from_slice(&m_bytes).map_err(|e| format!("índice do backup inválido: {e}"))?;

    let dados = dir.join("dados");
    let mut voltaram = 0usize;
    for rel in manifesto.arquivos.keys() {
        let destino = destino_em(origens, rel).ok_or_else(|| format!("caminho de backup desconhecido: {rel}"))?;
        let selado = std::fs::read(dados.join(format!("{rel}.age"))).map_err(|e| format!("{rel}: {e}"))?;
        let plano = open_chave(secreta, &selado)?;
        if let Some(pai) = destino.parent() {
            std::fs::create_dir_all(pai).map_err(|e| e.to_string())?;
        }
        std::fs::write(&destino, plano).map_err(|e| e.to_string())?;
        voltaram += 1;
    }

    // Reconstrói o estado local de incremento (não veio no repositório), para o
    // próximo backup não recifrar tudo.
    std::fs::write(dir.join("manifesto.json"), &m_bytes).map_err(|e| e.to_string())?;
    Ok(voltaram)
}

/// Junta `base` com um relpath de "/" sem deixar escapar da base (sem "..").
fn junta(base: &Path, rel: &str) -> PathBuf {
    let mut p = base.to_path_buf();
    for seg in rel.split('/').filter(|s| !s.is_empty() && *s != "." && *s != "..") {
        p.push(seg);
    }
    p
}

// --- Agendamento (23h59) -------------------------------------------------------

fn task_name() -> String {
    match crate::paths::instance() {
        Some(i) => format!("Colmeia-{i}\\backup-diario"),
        None => "Colmeia\\backup-diario".into(),
    }
}

/// XML da tarefa diária: 23h59 todo dia, roda quando o PC voltar se perdeu o
/// horário e também na bateria (senão o backup do dia se perde com o PC
/// desligado às 23h59).
#[cfg(windows)]
fn task_xml(exe: &Path) -> String {
    let cmd = exe.display().to_string().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Backup diário do Colmeia. Edite pelo Colmeia.</Description></RegistrationInfo>
  <Triggers><CalendarTrigger><StartBoundary>{today}T23:59:00</StartBoundary><Enabled>true</Enabled><ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay></CalendarTrigger></Triggers>
  <Principals><Principal id="Author"><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><StartWhenAvailable>true</StartWhenAvailable><ExecutionTimeLimit>PT3H</ExecutionTimeLimit><Enabled>true</Enabled></Settings>
  <Actions Context="Author"><Exec><Command>{cmd}</Command><Arguments>backup</Arguments></Exec></Actions>
</Task>
"#,
    )
}

/// Cria (ativo=true) ou tira (ativo=false) a tarefa diária das 23h59.
pub fn agendar(ativo: bool) -> Result<(), String> {
    if std::env::var_os("COLMEIA_SEM_AGENDADOR").is_some() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        if !ativo {
            let mut cmd = std::process::Command::new("schtasks");
            cmd.args(["/Delete", "/TN", &task_name(), "/F"]);
            crate::app::no_console(&mut cmd);
            let _ = cmd.output();
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let xml = task_xml(&exe);
        let file = crate::paths::runtime_dir().map_err(|e| e.to_string())?.join("backup-diario.xml");
        // O schtasks lê o XML em UTF-16 com BOM.
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(xml.encode_utf16().flat_map(|u| u.to_le_bytes()));
        std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
        let mut cmd = std::process::Command::new("schtasks");
        cmd.args(["/Create", "/TN", &task_name(), "/XML", &file.display().to_string(), "/F"]);
        crate::app::no_console(&mut cmd);
        let out = cmd.output().map_err(|e| format!("schtasks: {e}"))?;
        let _ = std::fs::remove_file(&file);
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = ativo;
        Ok(())
    }
}

/// Subcomando `colmeia backup`: o backup diário chamado pelo Agendador.
pub fn backup_main() -> i32 {
    match backup_agora() {
        Ok(r) => {
            eprintln!("colmeia backup: {}", r.resumo);
            0
        }
        Err(e) => {
            eprintln!("colmeia backup falhou: {e}");
            let mut c = ler_cfg();
            c.ultimo_status = format!("falhou: {e}");
            let _ = gravar_cfg(&c);
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cifra_com_a_chave_e_decifra_de_volta() {
        let (secreta, dest) = gerar_chave();
        let conteudo = b"conversa secreta com a senha do gmail e e-mail da PBH";
        let sealed = seal_dest(&dest, conteudo).unwrap();
        // O texto claro não aparece no arquivo cifrado.
        assert!(!sealed.windows(6).any(|w| w == b"senha "));
        let aberto = open_chave(&secreta, &sealed).unwrap();
        assert_eq!(aberto, conteudo);
    }

    #[test]
    fn chave_errada_nao_decifra() {
        let (_s1, dest) = gerar_chave();
        let (s2, _d2) = gerar_chave();
        let sealed = seal_dest(&dest, b"dados").unwrap();
        assert!(open_chave(&s2, &sealed).is_err());
    }

    #[test]
    fn senha_protege_a_chave_e_pode_ser_trocada() {
        let (secreta, _dest) = gerar_chave();
        let cofre = seal_senha(secreta.as_bytes(), "senha-antiga").unwrap();
        // Senha errada não abre.
        assert!(open_senha(&cofre, "errada").is_err());
        // Senha certa devolve a mesma chave.
        assert_eq!(open_senha(&cofre, "senha-antiga").unwrap(), secreta.as_bytes());
        // Trocar a senha: recifra a mesma chave; a antiga não abre mais, a nova sim.
        let recofre = seal_senha(&open_senha(&cofre, "senha-antiga").unwrap(), "senha-nova").unwrap();
        assert!(open_senha(&recofre, "senha-antiga").is_err());
        assert_eq!(open_senha(&recofre, "senha-nova").unwrap(), secreta.as_bytes());
    }

    #[test]
    fn hash_muda_com_o_conteudo() {
        assert_eq!(hash(b"a"), hash(b"a"));
        assert_ne!(hash(b"a"), hash(b"b"));
    }

    #[test]
    fn manifesto_vai_cifrado_e_volta() {
        let (secreta, dest) = gerar_chave();
        let m = Manifesto {
            destinatario: dest.clone(),
            arquivos: [("colmeia/historico.json".to_string(), "abc123".to_string())].into_iter().collect(),
        };
        let bytes = serde_json::to_vec(&m).unwrap();
        let cifrado = seal_dest(&dest, &bytes).unwrap();
        // Nomes de arquivo e hashes não aparecem em claro no manifesto cifrado.
        assert!(!cifrado.windows(9).any(|w| w == b"historico"));
        let aberto = open_chave(&secreta, &cifrado).unwrap();
        let m2: Manifesto = serde_json::from_slice(&aberto).unwrap();
        assert_eq!(m2.destinatario, dest);
        assert_eq!(m2.arquivos.get("colmeia/historico.json").map(String::as_str), Some("abc123"));
    }

    #[test]
    fn pula_o_efemero_o_proprio_repo_e_o_backup_json() {
        assert!(pular("colmeia", "backup-repo/dados/x.age"));
        assert!(pular("colmeia", "run/socket"));
        assert!(pular("colmeia", "run-teste/pipe"));
        assert!(pular("colmeia", "historico.json.tmp"));
        assert!(pular("colmeia", "backup.json"));
        assert!(!pular("colmeia", "historico.json"));
        assert!(!pular("colmeia", "rotinas/rotinas.json"));
        // Em claude/, nada é efêmero por pasta; só o .tmp sai, e backup.json fica.
        assert!(!pular("claude", "run/x.jsonl"));
        assert!(!pular("claude", "backup.json"));
        assert!(pular("claude", "a/b.tmp"));
    }

    #[test]
    fn junta_nao_escapa_da_base() {
        let base = Path::new("/base");
        assert_eq!(junta(base, "a/b/c"), Path::new("/base/a/b/c"));
        // ".." e "." são descartados: ninguém grava fora da base.
        assert_eq!(junta(base, "../../etc/passwd"), Path::new("/base/etc/passwd"));
        assert_eq!(junta(base, "a/./b"), Path::new("/base/a/b"));
    }

    #[test]
    fn destino_rejeita_prefixo_desconhecido() {
        let origens: Vec<Origem> = vec![("colmeia", PathBuf::from("/base"))];
        // Prefixo conhecido resolve; desconhecido vira None.
        assert_eq!(destino_em(&origens, "colmeia/a/b"), Some(PathBuf::from("/base/a/b")));
        assert!(destino_em(&origens, "outro/x").is_none());
        // Não escapa da base nem pelo relpath.
        assert_eq!(destino_em(&origens, "colmeia/../../x"), Some(PathBuf::from("/base/x")));
    }

    // --- Ciclo completo em disco (sem rede): empacotar → desempacotar ----------

    fn arq(raiz: &Path, rel: &str, conteudo: &[u8]) {
        let p = raiz.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, conteudo).unwrap();
    }

    /// Pasta temporária única para o teste (sem depender de APPDATA/HOME).
    fn pasta_teste(nome: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("colmeia-bktest-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn ciclo_incremental_e_restauracao() {
        let base = pasta_teste("ciclo");
        let fonte = base.join("fonte"); // faz as vezes de %APPDATA%\Colmeia
        let repo = base.join("repo");
        std::fs::create_dir_all(&fonte).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        let origens: Vec<Origem> = vec![("colmeia", fonte.clone())];

        arq(&fonte, "historico.json", b"conversa 1");
        arq(&fonte, "rotinas/rotinas.json", b"rotina A");
        arq(&fonte, "backup.json", b"nao entra"); // pulado de propósito

        let (secreta, dest) = gerar_chave();

        // 1º empacote: dois arquivos novos (backup.json fica de fora).
        let e1 = empacotar_com(&repo, &dest, &origens).unwrap();
        assert_eq!((e1.mudaram, e1.total), (2, 2));
        assert!(repo.join("dados/colmeia/historico.json.age").exists());
        assert!(repo.join("manifesto.age").exists());
        assert!(!repo.join("dados/colmeia/backup.json.age").exists());

        // Sem mudança: nada a fazer.
        assert_eq!(empacotar_com(&repo, &dest, &origens).unwrap().mudaram, 0);

        // Muda um arquivo: só ele.
        arq(&fonte, "historico.json", b"conversa 1 e 2");
        assert_eq!(empacotar_com(&repo, &dest, &origens).unwrap().mudaram, 1);

        // Apaga um arquivo: sai do backup.
        std::fs::remove_file(fonte.join("rotinas/rotinas.json")).unwrap();
        let e4 = empacotar_com(&repo, &dest, &origens).unwrap();
        assert_eq!((e4.mudaram, e4.total), (1, 1));
        assert!(!repo.join("dados/colmeia/rotinas/rotinas.json.age").exists());

        // Restaura noutra "máquina" (origens apontando para outra pasta vazia).
        let outra = base.join("outra");
        std::fs::create_dir_all(&outra).unwrap();
        let destinos: Vec<Origem> = vec![("colmeia", outra.clone())];
        let voltaram = desempacotar_com(&repo, &secreta, &destinos).unwrap();
        assert_eq!(voltaram, 1);
        assert_eq!(std::fs::read(outra.join("historico.json")).unwrap(), b"conversa 1 e 2");
        assert!(!outra.join("rotinas/rotinas.json").exists()); // foi apagado antes do backup

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn restaura_criando_pasta_que_nao_existe() {
        // PC novo: a pasta de destino (ex.: ~/.claude/projects) ainda não existe.
        let base = pasta_teste("novapasta");
        let fonte = base.join("fonte");
        let repo = base.join("repo");
        std::fs::create_dir_all(&fonte).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        let origens: Vec<Origem> = vec![("claude", fonte.clone())];
        arq(&fonte, "p1/c0.jsonl", b"conversa");
        let (secreta, dest) = gerar_chave();
        empacotar_com(&repo, &dest, &origens).unwrap();

        // Destino aponta para uma pasta que NÃO existe ainda.
        let novo = base.join("pc-novo").join(".claude").join("projects");
        assert!(!novo.exists());
        let destinos: Vec<Origem> = vec![("claude", novo.clone())];
        let n = desempacotar_com(&repo, &secreta, &destinos).unwrap();
        assert_eq!(n, 1);
        assert_eq!(std::fs::read(novo.join("p1/c0.jsonl")).unwrap(), b"conversa");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn mascara_esconde_token_e_traduz_push_rejeitado() {
        // O token some das mensagens.
        assert!(!mascara("erro com ghp_SEGREDO aqui", "ghp_SEGREDO").contains("ghp_SEGREDO"));
        // Push rejeitado vira orientação amigável (outro PC no mesmo backup).
        let amigavel = mascara("! [rejected] main -> main (fetch first)", "tok");
        assert!(amigavel.contains("outro computador"));
        assert!(!amigavel.contains("fetch first"));
    }

    #[test]
    fn destino_da_restauracao_inclui_claude_sempre() {
        // Mesmo sem ~/.claude/projects, a restauração tem de saber onde pôr
        // os arquivos "claude/...".
        let origens = origens_destino().unwrap();
        assert!(origens.iter().any(|(r, _)| *r == "claude"), "faltou a origem claude: {origens:?}");
        assert!(origens.iter().any(|(r, _)| *r == "colmeia"));
    }

    #[test]
    fn trocar_a_chave_recifra_tudo() {
        let base = pasta_teste("rechave");
        let fonte = base.join("fonte");
        let repo = base.join("repo");
        std::fs::create_dir_all(&fonte).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        let origens: Vec<Origem> = vec![("colmeia", fonte.clone())];
        arq(&fonte, "a.txt", b"um");
        arq(&fonte, "b.txt", b"dois");

        let (_s1, d1) = gerar_chave();
        empacotar_com(&repo, &d1, &origens).unwrap();

        // Nova chave: recifra TUDO (não ficam .age da chave antiga).
        let (s2, d2) = gerar_chave();
        let e = empacotar_com(&repo, &d2, &origens).unwrap();
        assert_eq!(e.mudaram, 2);

        // E a chave nova restaura tudo; a antiga não abriria mais nada.
        let outra = base.join("outra");
        std::fs::create_dir_all(&outra).unwrap();
        let destinos: Vec<Origem> = vec![("colmeia", outra.clone())];
        assert_eq!(desempacotar_com(&repo, &s2, &destinos).unwrap(), 2);
        assert_eq!(std::fs::read(outra.join("a.txt")).unwrap(), b"um");

        let _ = std::fs::remove_dir_all(&base);
    }
}
