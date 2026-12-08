use whelk_core::approvals::ApprovalRung;
use whelk_core::policy::TeamPolicy;

pub const ROUTE: &str = "enterprise/policy";

pub fn answer(base_url: &str, token: Option<&str>, member: Option<&str>) -> Option<String> {
    crate::retry_credentials(token, member, |bearer| {
        crate::get(&crate::probe_agent(), base_url, bearer, ROUTE)
    })
    .ok()
    .filter(|body| !body.trim().is_empty())
}

pub fn owner(policy: &TeamPolicy) -> String {
    policy
        .set_by
        .as_deref()
        .map(str::trim)
        .filter(|who| !who.is_empty())
        .unwrap_or("Your organization")
        .to_string()
}

pub fn servers_locked(org: &str) -> String {
    format!("{org} manages the server list, so it can't be changed here.")
}

pub fn cloud_off(org: &str) -> String {
    format!("{org} turned off cloud models, so cloud servers can't be used here.")
}

pub fn cloud_send_refused(org: &str, server: &str) -> String {
    format!(
        "{org} turned off cloud models, so this chat can't be sent to {server}. Pick a server on \
         your own network."
    )
}

pub fn connectors_limited(org: &str) -> String {
    format!("{org} allows only some connectors. The others stay off.")
}

pub fn autonomy_limited(org: &str) -> String {
    format!(
        "{org} limits what the agent can do without asking, so looser approval settings are off."
    )
}

pub fn retention(org: &str, days: u32) -> String {
    let span = match days {
        1 => "1 day".to_string(),
        days => format!("{days} days"),
    };
    format!(
        "{org} keeps conversations for {span}. Older conversations are deleted from this device."
    )
}

pub fn allows_kind(policy: &TeamPolicy, kind: &str) -> bool {
    whelk_core::policy::policy_allows_server_kind(policy.clone(), kind.to_string())
}

pub fn allows_server(policy: &TeamPolicy, kind: &str, base_url: &str) -> bool {
    whelk_core::policy::policy_allows_endpoint(
        policy.clone(),
        kind.to_string(),
        base_url.to_string(),
    )
}

pub fn add_refusal(policy: &TeamPolicy, kind: &str, base_url: &str) -> Option<String> {
    (!allows_server(policy, kind, base_url)).then(|| cloud_off(&owner(policy)))
}

pub fn cloud_notice(policy: &TeamPolicy) -> Option<String> {
    (!policy.allow_cloud).then(|| cloud_off(&owner(policy)))
}

pub fn cloud_refusal(
    policy: &TeamPolicy,
    kind: &str,
    base_url: &str,
    server_name: &str,
) -> Option<String> {
    (!allows_server(policy, kind, base_url))
        .then(|| cloud_send_refused(&owner(policy), server_name))
}

pub fn connectors_notice(policy: &TeamPolicy) -> Option<String> {
    policy
        .connector_allowlist
        .is_some()
        .then(|| connectors_limited(&owner(policy)))
}

pub fn autonomy_notice(policy: &TeamPolicy) -> Option<String> {
    policy
        .autonomy_ceiling
        .is_some()
        .then(|| autonomy_limited(&owner(policy)))
}

pub fn retention_notice(policy: &TeamPolicy) -> Option<String> {
    policy
        .retention_days
        .map(|days| retention(&owner(policy), days))
}

pub fn allows_connector(policy: &TeamPolicy, id: &str) -> bool {
    whelk_core::policy::policy_allows_connector(policy.clone(), id.to_string())
}

pub fn allowed_connectors(policy: &TeamPolicy, ids: Vec<String>) -> Vec<String> {
    ids.into_iter()
        .filter(|id| allows_connector(policy, id))
        .collect()
}

pub fn rung_allowed(policy: &TeamPolicy, rung: &str) -> bool {
    ApprovalRung::from_wire(rung)
        .is_some_and(|rung| whelk_core::policy::policy_allows_rung(policy.clone(), rung))
}

pub fn capped_rung(policy: &TeamPolicy, picked: Option<&'static str>) -> Option<&'static str> {
    if policy.autonomy_ceiling.is_none() {
        return picked;
    }
    let wanted = picked
        .and_then(ApprovalRung::from_wire)
        .or_else(|| ApprovalRung::from_wire(crate::DEFAULT_APPROVAL_RUNG))
        .unwrap_or(ApprovalRung::EveryAction);
    Some(whelk_core::policy::policy_caps_rung(policy.clone(), wanted).wire())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Answer, FakeHub};

    fn fixture() -> serde_json::Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/managed-policy.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("shared fixture unreadable at {}", path.display()));
        serde_json::from_str(&text).expect("the fixture is JSON")
    }

    fn ceiling(rung: ApprovalRung) -> TeamPolicy {
        TeamPolicy {
            set_by: Some("Acme".to_string()),
            autonomy_ceiling: Some(rung),
            ..TeamPolicy::default()
        }
    }

    #[test]
    fn a_200_answer_is_the_signed_body_with_the_server_bearer() {
        let signed: serde_json::Value =
            serde_json::from_str(fixture()["signed"].as_str().unwrap()).unwrap();
        let hub = FakeHub::start(move |seen| match seen.route() {
            "/enterprise/policy" => Answer::ok(signed.clone()),
            _ => Answer::Json(404, serde_json::json!({})),
        });
        let body = answer(hub.base_url(), Some("lease"), None).expect("a body");
        assert!(body.contains("\"license\""));
        let asked = hub
            .seen()
            .into_iter()
            .find(|seen| seen.route() == "/enterprise/policy")
            .expect("GET /enterprise/policy");
        assert_eq!(asked.method, "GET");
        assert_eq!(asked.bearer.as_deref(), Some("lease"));
    }

    #[test]
    fn a_404_or_no_server_is_no_answer() {
        let hub = FakeHub::start(|_| Answer::Json(404, serde_json::json!({"error": "no"})));
        assert_eq!(answer(hub.base_url(), None, None), None);
        assert_eq!(answer("http://127.0.0.1:9", None, None), None);
    }

    #[test]
    fn the_ceiling_caps_the_rung_that_is_sent() {
        let policy = ceiling(ApprovalRung::Writes);
        assert_eq!(capped_rung(&policy, Some("network_only")), Some("writes"));
        assert_eq!(
            capped_rung(&policy, Some("every_action")),
            Some("every_action")
        );
        assert_eq!(
            capped_rung(&policy, None),
            Some("writes"),
            "the server default is looser than the ceiling, so the ceiling is sent"
        );
        assert_eq!(capped_rung(&TeamPolicy::default(), None), None);
        assert_eq!(
            capped_rung(&TeamPolicy::default(), Some("network_only")),
            Some("network_only")
        );
        assert!(rung_allowed(&policy, "writes"));
        assert!(!rung_allowed(&policy, "leaves_workspace"));
    }

    #[test]
    fn the_cloud_switch_refuses_cloud_kinds_and_cloud_hosts() {
        let policy = TeamPolicy {
            set_by: Some("Acme".to_string()),
            allow_cloud: false,
            ..TeamPolicy::default()
        };
        let lan = "http://192.168.1.50:1234/v1";
        assert_eq!(
            cloud_refusal(&policy, "anthropic", lan, "Claude").as_deref(),
            Some(
                "Acme turned off cloud models, so this chat can't be sent to Claude. Pick a \
                 server on your own network."
            )
        );
        assert!(cloud_refusal(&policy, "openai", lan, "GPT").is_some());
        assert_eq!(cloud_refusal(&policy, "openai_compat", lan, "Studio"), None);
        assert!(cloud_refusal(
            &policy,
            "openai_compat",
            "https://api.openai.com/v1",
            "OpenAI"
        )
        .is_some());
        assert!(add_refusal(&policy, "openai_compat", "https://api.openai.com/v1").is_some());
        assert_eq!(add_refusal(&policy, "openai_compat", lan), None);
        assert_eq!(
            cloud_refusal(&TeamPolicy::default(), "anthropic", lan, "Claude"),
            None
        );
    }

    #[test]
    fn the_retention_sentence_has_a_singular_and_a_plural_form() {
        assert_eq!(
            retention("Acme", 1),
            "Acme keeps conversations for 1 day. Older conversations are deleted from this device."
        );
        assert_eq!(
            retention("Acme", 30),
            "Acme keeps conversations for 30 days. Older conversations are deleted from this \
             device."
        );
    }

    #[test]
    fn the_allowlist_keeps_only_listed_connectors() {
        let policy = TeamPolicy {
            connector_allowlist: Some(vec!["github".to_string()]),
            ..TeamPolicy::default()
        };
        assert_eq!(
            allowed_connectors(&policy, vec!["github".into(), "memory".into()]),
            vec!["github".to_string()]
        );
    }
}
