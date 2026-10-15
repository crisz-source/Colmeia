//! Estado de cada painel visto de fora: o agente está trabalhando, terminou,
//! ou precisa de você?
//!
//! As transições são funções puras sobre eventos de hook do Claude Code
//! (https://code.claude.com/docs/en/hooks) e sobre o texto do terminal (o
//! diálogo de confiança da pasta aparece antes de qualquer hook útil).

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NeedsYouReason {
    /// "Do you trust this folder?": só o usuário pode responder.
    Trust,
    /// Pedido de permissão para usar uma ferramenta.
    Permission,
    /// O agente fez uma pergunta ou espera entrada.
    Input,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Starting,
    Idle,
    Working,
    Done,
    NeedsYou { reason: NeedsYouReason, message: Option<String> },
    Exited { code: u32, signal: Option<String> },
}

impl Status {
    /// Estados em que o agente não vai avançar sozinho: terminou, saiu ou
    /// espera o usuário. É o critério de "pronto" para quem orquestra.
    pub fn is_settled(&self) -> bool {
        matches!(self, Status::Done | Status::NeedsYou { .. } | Status::Exited { .. })
    }
}

/// Evento de hook já reduzido ao que importa para o status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookEvent {
    SessionStart,
    UserPromptSubmit,
    ToolUse,
    Stop { last_message: Option<String> },
    Notification { kind: Option<String>, message: Option<String> },
    SessionEnd,
}

impl HookEvent {
    /// Interpreta o `hook_event_name` e campos do JSON que o Claude Code
    /// manda no stdin do hook. Eventos desconhecidos viram `None`.
    pub fn from_hook_json(v: &serde_json::Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_owned);
        Some(match v.get("hook_event_name")?.as_str()? {
            "SessionStart" => Self::SessionStart,
            "UserPromptSubmit" => Self::UserPromptSubmit,
            "PreToolUse" | "PostToolUse" => Self::ToolUse,
            // Stop disparado enquanto outro hook de Stop força continuar não
            // é o fim de verdade.
            "Stop" if v.get("stop_hook_active").and_then(|x| x.as_bool()) == Some(true) => Self::ToolUse,
            "Stop" => Self::Stop { last_message: s("last_assistant_message") },
            "Notification" => Self::Notification { kind: s("notification_type"), message: s("message") },
            "SessionEnd" => Self::SessionEnd,
            _ => return None,
        })
    }
}

/// Próximo estado depois de um evento de hook.
pub fn on_hook(current: &Status, ev: &HookEvent) -> Status {
    use Status::*;
    if matches!(current, Exited { .. }) {
        return current.clone();
    }
    match ev {
        HookEvent::SessionStart => Idle,
        HookEvent::UserPromptSubmit | HookEvent::ToolUse => Working,
        HookEvent::Stop { .. } => Done,
        HookEvent::SessionEnd => current.clone(),
        HookEvent::Notification { kind, message } => {
            let needs = |reason| NeedsYou { reason, message: message.clone() };
            match kind.as_deref() {
                Some("permission_prompt") => needs(NeedsYouReason::Permission),
                Some("elicitation_dialog" | "elicitation_url_dialog" | "agent_needs_input") => needs(NeedsYouReason::Input),
                // "Claude is waiting for your input": depois de terminar é o
                // normal, não um pedido.
                Some("idle_prompt") => match current {
                    Working => needs(NeedsYouReason::Input),
                    _ => current.clone(),
                },
                Some(_) => current.clone(),
                // Versões antigas sem notification_type: decide pelo texto.
                None => match message.as_deref().map(str::to_lowercase) {
                    Some(m) if m.contains("permission") => needs(NeedsYouReason::Permission),
                    _ => current.clone(),
                },
            }
        }
    }
}

/// Próximo estado quando o diálogo de confiança aparece na tela.
pub fn on_trust_prompt(current: &Status) -> Status {
    match current {
        Status::Starting | Status::Idle => Status::NeedsYou { reason: NeedsYouReason::Trust, message: None },
        other => other.clone(),
    }
}

/// Próximo estado quando o usuário digita no painel. Só o diálogo de
/// confiança é resolvido assim: depois dele nenhum hook garante avisar.
pub fn on_user_input(current: &Status, data: &[u8]) -> Status {
    match current {
        Status::NeedsYou { reason: NeedsYouReason::Trust, .. } if data.contains(&b'\r') => Status::Starting,
        other => other.clone(),
    }
}

/// Procura o diálogo de confiança da pasta na saída do terminal.
///
/// A TUI do Claude posiciona cada palavra com sequências de controle em vez
/// de espaços (`Quick\x1b[8Gsafety`), e a leitura do PTY pode partir uma
/// sequência ou um caractere UTF-8 entre dois blocos. Por isso o texto passa
/// por um normalizador com estado (sequência vira espaço, espaços colapsam,
/// minúsculas) e a busca é feita numa janela deslizante.
#[derive(Debug, Default)]
pub struct TrustDetector {
    window: String,
    esc: EscState,
    utf8: Vec<u8>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum EscState {
    #[default]
    Ground,
    Esc,
    Csi,
    Osc,
    OscEsc,
}

const TRUST_WINDOW: usize = 4096;
/// Uma frase por versão do diálogo: frases que aparecem juntas no mesmo
/// diálogo fariam uma aparição contar duas vezes.
const TRUST_PHRASES: &[&str] = &[
    "yes, i trust this folder", // 2.x: "Quick safety check: ... Yes, I trust this folder"
    "do you trust the files",   // 1.x: "Do you trust the files in this folder?"
];

impl TrustDetector {
    /// Devolve `true` uma vez por aparição do diálogo.
    pub fn feed(&mut self, chunk: &[u8]) -> bool {
        for &b in chunk {
            self.byte(b);
        }
        if self.window.len() > TRUST_WINDOW {
            let mut cut = self.window.len() - TRUST_WINDOW;
            while !self.window.is_char_boundary(cut) {
                cut += 1;
            }
            self.window.drain(..cut);
        }
        if TRUST_PHRASES.iter().any(|p| self.window.contains(p)) {
            self.window.clear();
            return true;
        }
        false
    }

    fn byte(&mut self, b: u8) {
        use EscState::*;
        self.esc = match (self.esc, b) {
            (Ground, 0x1b) => {
                self.space();
                Esc
            }
            (Ground, b) if b <= b' ' || b == 0x7f => {
                self.space();
                Ground
            }
            (Ground, b) => {
                self.text(b);
                Ground
            }
            (Esc, b'[') => Csi,
            (Esc, b']') => Osc,
            (Esc, _) => Ground,
            (Csi, 0x40..=0x7e) => Ground,
            (Csi, _) => Csi,
            (Osc, 0x07) => Ground,
            (Osc, 0x1b) => OscEsc,
            (Osc, _) => Osc,
            (OscEsc, b'\\') => Ground,
            (OscEsc, _) => Osc,
        };
    }

    fn text(&mut self, b: u8) {
        self.utf8.push(b);
        match std::str::from_utf8(&self.utf8) {
            Ok(s) => {
                let s = s.to_owned();
                self.utf8.clear();
                for c in s.chars() {
                    if c.is_whitespace() {
                        self.space();
                    } else {
                        self.window.extend(c.to_lowercase());
                    }
                }
            }
            // Caractere ainda incompleto: espera o resto no próximo byte.
            Err(e) if e.error_len().is_none() && self.utf8.len() < 4 => {}
            Err(_) => {
                self.utf8.clear();
                self.space();
            }
        }
    }

    fn space(&mut self) {
        self.utf8.clear();
        if !self.window.ends_with(' ') {
            self.window.push(' ');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn notif(kind: &str) -> HookEvent {
        HookEvent::Notification { kind: Some(kind.into()), message: Some("m".into()) }
    }

    #[test]
    fn ciclo_normal_de_uma_tarefa() {
        let mut s = Status::Starting;
        for (ev, want) in [
            (HookEvent::SessionStart, Status::Idle),
            (HookEvent::UserPromptSubmit, Status::Working),
            (HookEvent::ToolUse, Status::Working),
            (HookEvent::Stop { last_message: Some("ok".into()) }, Status::Done),
        ] {
            s = on_hook(&s, &ev);
            assert_eq!(s, want, "depois de {ev:?}");
        }
    }

    #[test]
    fn permissao_vira_precisa_de_voce_e_volta_a_trabalhar_ao_usar_a_ferramenta() {
        let s = on_hook(&Status::Working, &notif("permission_prompt"));
        assert!(matches!(s, Status::NeedsYou { reason: NeedsYouReason::Permission, .. }));
        assert_eq!(on_hook(&s, &HookEvent::ToolUse), Status::Working);
    }

    #[test]
    fn ocioso_depois_de_terminar_nao_e_pedido() {
        assert_eq!(on_hook(&Status::Done, &notif("idle_prompt")), Status::Done);
        assert!(matches!(on_hook(&Status::Working, &notif("idle_prompt")), Status::NeedsYou { .. }));
    }

    #[test]
    fn notificacoes_informativas_nao_mudam_o_estado() {
        for k in ["auth_success", "agent_completed", "quota_auto_resume_fired", "tipo-novo"] {
            assert_eq!(on_hook(&Status::Working, &notif(k)), Status::Working, "{k}");
        }
    }

    #[test]
    fn notificacao_sem_tipo_decide_pelo_texto() {
        let perm = HookEvent::Notification { kind: None, message: Some("Claude needs your permission to use Bash".into()) };
        assert!(matches!(on_hook(&Status::Working, &perm), Status::NeedsYou { reason: NeedsYouReason::Permission, .. }));
        let other = HookEvent::Notification { kind: None, message: Some("Claude is waiting for your input".into()) };
        assert_eq!(on_hook(&Status::Done, &other), Status::Done);
    }

    #[test]
    fn processo_encerrado_e_final() {
        let ex = Status::Exited { code: 0, signal: None };
        assert_eq!(on_hook(&ex, &HookEvent::UserPromptSubmit), ex);
    }

    #[test]
    fn confianca_so_marca_antes_de_trabalhar_e_resolve_com_enter() {
        let t = on_trust_prompt(&Status::Starting);
        assert!(matches!(t, Status::NeedsYou { reason: NeedsYouReason::Trust, .. }));
        assert_eq!(on_trust_prompt(&Status::Working), Status::Working);
        assert_eq!(on_user_input(&t, b"\x1b[B"), t, "seta não responde o diálogo");
        assert_eq!(on_user_input(&t, b"\r"), Status::Starting);
        assert_eq!(on_user_input(&Status::Working, b"\r"), Status::Working);
    }

    #[test]
    fn hook_json_do_claude_code() {
        let stop = json!({"hook_event_name": "Stop", "stop_hook_active": false, "last_assistant_message": "pronto"});
        assert_eq!(HookEvent::from_hook_json(&stop), Some(HookEvent::Stop { last_message: Some("pronto".into()) }));
        let forced = json!({"hook_event_name": "Stop", "stop_hook_active": true});
        assert_eq!(HookEvent::from_hook_json(&forced), Some(HookEvent::ToolUse));
        let n = json!({"hook_event_name": "Notification", "notification_type": "permission_prompt", "message": "x"});
        assert_eq!(
            HookEvent::from_hook_json(&n),
            Some(HookEvent::Notification { kind: Some("permission_prompt".into()), message: Some("x".into()) })
        );
        assert_eq!(HookEvent::from_hook_json(&json!({"hook_event_name": "PreCompact"})), None);
        assert_eq!(HookEvent::from_hook_json(&json!({"sem": "nome"})), None);
    }

    #[test]
    fn detector_acha_frase_com_sequencias_de_controle_no_meio() {
        let mut d = TrustDetector::default();
        assert!(d.feed(b"\x1b[1mYes,\x1b[1CI\x1b[1Ctrust\x1b[38;5;214m this\x1b[0m\r\nfolder"));
    }

    #[test]
    fn detector_aguenta_sequencia_e_utf8_partidos_entre_blocos() {
        let mut d = TrustDetector::default();
        let all = "ação \x1b[38;5;214mYes, I trust\x1b[8Gthis folder".as_bytes();
        assert_eq!(all.iter().filter(|b| d.feed(std::slice::from_ref(b))).count(), 1);
    }

    #[test]
    fn detector_acha_frase_partida_entre_blocos_e_avisa_uma_vez() {
        let mut d = TrustDetector::default();
        assert!(!d.feed(b"Yes, I tr"));
        assert!(d.feed(b"ust this folder"));
        assert!(!d.feed(b" mais texto"), "não repete a mesma aparição");
    }

    #[test]
    fn detector_ignora_texto_comum_e_osc() {
        let mut d = TrustDetector::default();
        assert!(!d.feed(b"\x1b]0;titulo trust\x07 compila\xc3\xa7\xc3\xa3o ok\n"));
        for _ in 0..200 {
            assert!(!d.feed("saída longa com acentuação ç ".as_bytes()));
        }
    }
}
