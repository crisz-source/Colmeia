//! Playbooks: um clique na barra lateral abre um Claude orquestrador com o
//! trabalho inteiro já descrito (auditar, investigar incidente, comparar
//! ambientes, certificados, Azure).
//!
//! Segurança do orquestrador de playbook (imposta pelo app, não pelo prompt):
//! - não toca o cluster direto: Bash, PowerShell, edição e web negados nas
//!   regras dele (`hook_cli::orchestrator_settings_json`), modo `dontAsk`;
//! - só tem o MCP do Colmeia (`--mcp-config` + `--strict-mcp-config`), cuja
//!   parte de Kubernetes é somente leitura;
//! - o MCP dele leva a marca `COLMEIA_ORQUESTRADOR` e um id, e todo agente
//!   que ele abrir é obrigatoriamente perfil leitura, preso a um contexto
//!   (ou, no playbook do Azure, à assinatura) e contado contra o teto do
//!   playbook (`agents::spawn`, `Playbook::max_agents`).

use serde::Deserialize;

use crate::policy::Env;

/// Sintoma descrito pelo usuário (vai para o prompt; o resto é cortado).
const MAX_SYMPTOM: usize = 2000;

/// Maior teto de agentes entre os playbooks, escrito por extenso em `RULES`.
/// O teto de cada um (`Playbook::max_agents`) é imposto pelo app.
const MAX_AGENTS: usize = 4;

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Playbook {
    Auditar,
    Incidente { sintoma: String },
    Comparar { outro: String },
    Certificados,
    /// Assinatura do Azure (a padrão do `az`); não usa cluster.
    Azure,
}

impl Playbook {
    /// Nome curto do painel.
    pub fn name(&self) -> &'static str {
        match self {
            Playbook::Auditar => "auditoria",
            Playbook::Incidente { .. } => "incidente",
            Playbook::Comparar { .. } => "comparação",
            Playbook::Certificados => "certificados",
            Playbook::Azure => "auditoria Azure",
        }
    }

    /// Quantos agentes o orquestrador pode abrir no total; o mesmo número
    /// que o prompt dele diz.
    pub fn max_agents(&self) -> usize {
        match self {
            Playbook::Auditar | Playbook::Incidente { .. } => MAX_AGENTS,
            Playbook::Comparar { .. } | Playbook::Azure => 3,
            Playbook::Certificados => 1,
        }
    }

    /// Contextos que o playbook lê (o principal e, na comparação, o outro;
    /// nenhum no do Azure).
    pub fn contexts<'a>(&'a self, main: &'a str) -> Vec<&'a str> {
        match self {
            Playbook::Comparar { outro } => vec![main, outro.as_str()],
            Playbook::Azure => vec![],
            _ => vec![main],
        }
    }
}

const RULES: &str = "Regras: tudo é somente leitura; você não tem acesso direto ao cluster, só às ferramentas do Colmeia. \
Se k8s_audit ou k8s_compare der erro ou voltar com a lista \"erros\" preenchida (token vencido, Forbidden), a leitura está incompleta: \
pare, não abra agentes, mostre os erros e diga ao usuário para renovar o acesso; falta de achados numa leitura incompleta não significa cluster saudável. \
Nunca abra mais de 4 agentes no total. \
Todo agente que você abrir com spawn_agents precisa de kube_context e profile \"leitura\" (o Colmeia recusa outra coisa). \
Depois de spawn_agents, chame wait_for_agents até settled=true e leia cada um com read_agent_result. \
Se um agente ficar em needs_you, avise o usuário e não responda por ele. \
Cada causa vai marcada como confirmada (com a evidência de um comando) ou hipótese. \
Recomende o comando de correção sem executá-lo. Se o recurso for gerenciado por GitOps (labels ou anotações do Argo CD ou do Flux), \
recomende a mudança no repositório Git: alterar direto no cluster é desfeito na próxima sincronização.";

/// Regras do playbook do Azure (o equivalente de `RULES`, com o `az` no
/// lugar do kubectl).
const AZURE_RULES: &str = "Regras: tudo é somente leitura; você não tem acesso direto ao Azure, só às ferramentas do Colmeia. \
Se azure_audit der erro ou voltar com a lista \"erros\" preenchida (login vencido, Forbidden), a leitura está incompleta: \
pare, não abra agentes, mostre os erros e diga ao usuário para rodar az login; falta de achados numa leitura incompleta não significa ambiente seguro. \
Todo agente que você abrir com spawn_agents precisa de azure_subscription e profile \"leitura\" (o Colmeia recusa outra coisa); \
eles usam o az só com list, show e az rest GET, sempre com --subscription. \
Depois de spawn_agents, chame wait_for_agents até settled=true e leia cada um com read_agent_result. \
Se um agente ficar em needs_you, avise o usuário e não responda por ele. \
Cada causa vai marcada como confirmada (com a evidência de um comando) ou hipótese. \
Recomende o comando de correção sem executá-lo. Se o recurso tiver tags ou sinais de Terraform, Bicep ou outro IaC, \
recomende a mudança no código de infraestrutura: alterar direto no portal é desfeito no próximo apply.";

/// `context`: o contexto do cluster ou, no playbook do Azure, o id da
/// assinatura (`env` não se aplica e é ignorado).
pub fn prompt(pb: &Playbook, context: &str, env: Env, other_env: Option<Env>) -> String {
    let c = context;
    let n = pb.max_agents();
    let e = env.label();
    match pb {
        Playbook::Auditar => format!(
            "Você é o orquestrador de uma auditoria somente leitura do cluster '{c}' ({e}).\n\
             1. Rode k8s_audit com context \"{c}\" (ele salva o relatório e compara com a rodada anterior).\n\
             2. Se não houver P0 nem P1, não abra agentes: vá direto ao passo 4.\n\
             3. Agrupe os achados P0 e P1 que têm a mesma causa provável (ex.: vários workloads sem limits são um problema só) \
             e abra até {MAX_AGENTS} agentes com spawn_agents (kube_context \"{c}\", profile \"leitura\"), um por grupo, nesta ordem: \
             primeiro o que derruba ou impede o serviço (CrashLoopBackOff, Pending, sem réplica disponível, nó sob pressão), \
             depois segurança, depois o resto. A tarefa de cada agente: achar a causa com kubectl get/describe/logs/events e recomendar \
             o comando de correção sem executar, terminando com: problema | causa | confirmada ou hipótese | evidência | correção recomendada.\n\
             4. Responda com um resumo priorizado (P0, P1, P2): problema, causa provável (confirmada ou hipótese), evidência, \
             correção recomendada, o que mudou desde a rodada anterior e o caminho do relatório.\n\n{RULES}"
        ),
        Playbook::Incidente { sintoma } => {
            let sintoma: String = sintoma.trim().chars().take(MAX_SYMPTOM).collect();
            format!(
                "Incidente no cluster '{c}' ({e}). Sintoma relatado pelo usuário: \"{sintoma}\".\n\
                 Investigue em paralelo, somente leitura:\n\
                 1. Rode k8s_audit com context \"{c}\", checks [\"pods\", \"eventos\", \"disponibilidade\", \"rede\", \"recursos\", \"armazenamento\", \"escala\"] e save false, para ter o quadro geral.\n\
                 2. Abra até {n} agentes com spawn_agents (kube_context \"{c}\", profile \"leitura\"), uma hipótese por agente, escolhidas a partir do sintoma e do quadro geral. \
                 Hipóteses típicas: (a) pods e eventos dos workloads ligados ao sintoma; (b) rede: Services, endpoints, Ingress; \
                 (c) recursos e nós: pressão, OOM, Pending, HPA no máximo; (d) mudanças recentes: rollout history, imagens, ConfigMaps. \
                 Cada agente termina com: hipótese | evidência | confirmada ou descartada.\n\
                 3. Responda: causa mais provável, evidências, o que fazer agora (comando sugerido, sem executar), hipóteses descartadas e por quê.\n\n{RULES}"
            )
        }
        Playbook::Comparar { outro } => {
            let o = outro;
            let oe = other_env.map(|x| x.label()).unwrap_or("?");
            format!(
                "Compare os clusters '{c}' ({e}) e '{o}' ({oe}), somente leitura.\n\
                 1. Rode k8s_compare com context_a \"{c}\" e context_b \"{o}\" (ele salva o relatório).\n\
                 2. Rode k8s_audit nos dois contextos com checks [\"disponibilidade\", \"recursos\", \"escala\", \"seguranca\"] e save false.\n\
                 3. Para as diferenças que podem fazer um ambiente se comportar diferente do outro (imagens, réplicas, requests/limits, HPA, ConfigMaps), \
                 abra até {n} agentes com spawn_agents (profile \"leitura\", kube_context do lado que precisa ser detalhado) para explicar o impacto.\n\
                 4. Responda com uma tabela: diferença | {c} | {o} | risco | recomendação, e o caminho do relatório.\n\n{RULES}"
            )
        }
        Playbook::Certificados => format!(
            "Verifique os certificados do cluster '{c}' ({e}), somente leitura.\n\
             1. Rode k8s_audit com context \"{c}\" e checks [\"certificados\", \"rede\"].\n\
             2. Abra {n} agente com spawn_agents (kube_context \"{c}\", profile \"leitura\") para listar os Ingress com TLS \
             (hosts e secretName, com kubectl get ingress -A -o wide e describe) e apontar quais hosts não são gerenciados pelo cert-manager. \
             O conteúdo de Secrets não pode ser lido.\n\
             3. Responda: certificados que vencem em 60 dias (data e hosts), os não prontos, e os hosts cuja validade precisa ser conferida à mão.\n\n{RULES}"
        ),
        Playbook::Azure => format!(
            "Você é o orquestrador de uma auditoria somente leitura da assinatura do Azure '{c}'.\n\
             1. Rode azure_audit com subscription \"{c}\" (ele salva o relatório e compara com a rodada anterior).\n\
             2. Se não houver P0 nem P1, não abra agentes: vá direto ao passo 4.\n\
             3. Agrupe os achados P0 e P1 que têm a mesma causa provável (ex.: várias regras abertas no mesmo NSG são um problema só) \
             e abra até {n} agentes com spawn_agents (azure_subscription \"{c}\", profile \"leitura\"), um por grupo, exposição à Internet primeiro. \
             A tarefa de cada agente: confirmar o achado com az ... show/list --subscription {c}; descobrir o que usa o recurso \
             (ex.: quais VMs, NICs ou sub-redes estão atrás do NSG; quais IPs de cliente o banco já libera); quem e quando mudou \
             (az monitor activity-log list --subscription {c} --resource-id <id> --offset 90d); e recomendar a correção sem executar, \
             terminando, para cada problema, com: causa | confirmada, hipótese ou descartada | cada comando rodado com o trecho da saída que prova | \
             o que usa o recurso | quem mudou e quando | o que pode quebrar ao corrigir | correção recomendada.\n\
             4. O usuário quer o relatório COMPLETO, não um resumo. Chame save_investigation com alvo \"azure\", contexto igual ao \"contexto\" que o azure_audit devolveu, \
             uma visão geral, e um item por problema investigado com tudo o que os agentes trouxeram: causa, status, evidências (comando e saída, copiados sem resumir), \
             o que usa o recurso, quem mudou e quando, o que pode quebrar ao corrigir, correção recomendada e o nome do agente; em limites, o que não deu para verificar. \
             Sem P0 nem P1, chame save_investigation com achados vazio. O Colmeia anexa ao relatório a auditoria inteira (todos os P0, P1 e P2).\n\
             5. Responda com o mesmo conteúdo, completo (não resuma), e os caminhos do .md e do .pdf que save_investigation devolveu.\n\n{AZURE_RULES}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todo_prompt_tem_contexto_perfil_leitura_e_as_regras() {
        let all = [
            Playbook::Auditar,
            Playbook::Incidente { sintoma: "site lento".into() },
            Playbook::Comparar { outro: "aks-hml".into() },
            Playbook::Certificados,
        ];
        for pb in &all {
            let p = prompt(pb, "aks-prod", Env::Prod, Some(Env::Hml));
            assert!(p.contains("'aks-prod' (PROD)"), "{p}");
            assert!(p.contains("profile \"leitura\""), "{p}");
            assert!(p.contains(RULES), "{}", pb.name());
        }
        let p = prompt(&all[2], "aks-prod", Env::Prod, Some(Env::Hml));
        assert!(p.contains("context_b \"aks-hml\"") && p.contains("'aks-hml' (HML)"), "{p}");
        assert!(prompt(&all[0], "c", Env::Dev, None).contains("k8s_audit com context \"c\""));
    }

    #[test]
    fn azure_audita_a_assinatura_e_so_abre_agentes_de_leitura_dela() {
        let id = "8a3e5c1f-0b2d-4e6a-9c7b-1d2e3f4a5b6c";
        let pb: Playbook = serde_json::from_value(serde_json::json!({ "kind": "azure" })).unwrap();
        assert_eq!(pb, Playbook::Azure);
        assert!(pb.contexts("x").is_empty(), "não lê cluster");
        let p = prompt(&pb, id, Env::Prod, None);
        assert!(p.contains(&format!("azure_audit com subscription \"{id}\"")), "{p}");
        assert!(p.contains(&format!("azure_subscription \"{id}\", profile \"leitura\"")), "{p}");
        assert!(p.contains("até 3 agentes") && p.contains(AZURE_RULES), "{p}");
        assert!(!p.contains("k8s_audit") && !p.contains("kube_context"), "{p}");
        assert!(p.contains("save_investigation com alvo \"azure\"") && p.contains("COMPLETO, não um resumo"), "{p}");
        for trecho in ["\"erros\" preenchida", "não abra agentes", "az login", "confirmada", "hipótese", "sem executá-lo", "Terraform"] {
            assert!(AZURE_RULES.contains(trecho), "falta nas regras do Azure: {trecho}");
        }
    }

    #[test]
    fn regras_de_parada_limite_gitops_e_auditoria_agrupada() {
        // O teto escrito por extenso nas regras precisa bater com a constante.
        assert!(RULES.contains(&format!("mais de {MAX_AGENTS} agentes")));
        for trecho in ["\"erros\" preenchida", "não abra agentes", "confirmada", "hipótese", "Argo CD", "repositório Git", "sem executá-lo"] {
            assert!(RULES.contains(trecho), "falta nas regras: {trecho}");
        }
        assert!(!RULES.contains("propor"), "\"propor\" contradiz \"sem executar\"");
        let p = prompt(&Playbook::Auditar, "c", Env::Hml, None);
        assert!(p.contains(&format!("até {MAX_AGENTS} agentes")), "{p}");
        assert!(p.contains("Se não houver P0 nem P1, não abra agentes"), "{p}");
        assert!(p.contains("Agrupe os achados"), "{p}");
        assert!(!p.contains("no máximo 4"), "{p}");
    }

    /// O número no prompt é o mesmo que o app impõe (`agents::spawn`).
    #[test]
    fn prompt_diz_o_mesmo_teto_que_o_app_impoe() {
        for (pb, n) in [
            (Playbook::Auditar, 4),
            (Playbook::Incidente { sintoma: "lento".into() }, 4),
            (Playbook::Comparar { outro: "hml".into() }, 3),
            (Playbook::Certificados, 1),
            (Playbook::Azure, 3),
        ] {
            assert_eq!(pb.max_agents(), n, "{}", pb.name());
            assert!(pb.max_agents() <= MAX_AGENTS, "RULES diz no máximo {MAX_AGENTS}");
            let p = prompt(&pb, "c", Env::Hml, Some(Env::Prod));
            let said = if n == 1 { "Abra 1 agente".to_string() } else { format!("até {n} agentes") };
            assert!(p.contains(&said), "{}: {p}", pb.name());
        }
    }

    #[test]
    fn sintoma_e_cortado_e_vem_do_json_da_interface() {
        let pb: Playbook = serde_json::from_value(serde_json::json!({ "kind": "incidente", "sintoma": "§".repeat(5000) })).unwrap();
        let p = prompt(&pb, "c", Env::Dev, None);
        assert_eq!(p.matches("§").count(), MAX_SYMPTOM, "o sintoma vai cortado");
        let pb: Playbook = serde_json::from_value(serde_json::json!({ "kind": "comparar", "outro": "hml" })).unwrap();
        assert_eq!(pb.contexts("prod"), ["prod", "hml"]);
        assert!(serde_json::from_value::<Playbook>(serde_json::json!({ "kind": "apagar" })).is_err());
    }
}
