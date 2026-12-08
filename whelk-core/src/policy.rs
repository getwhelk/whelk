use crate::approvals::ApprovalRung;
use crate::exposure::endpoint_is_cloud;
use crate::server_kind::{KIND_ANTHROPIC, KIND_OPENAI_COMPAT};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct TeamPolicy {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub set_by: Option<String>,
    #[serde(default)]
    pub lock_servers: bool,
    #[serde(default = "yes")]
    pub allow_cloud: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub connector_allowlist: Option<Vec<String>>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        default,
        with = "ceiling_wire"
    )]
    #[uniffi(default = None)]
    pub autonomy_ceiling: Option<ApprovalRung>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    #[uniffi(default = None)]
    pub retention_days: Option<u32>,
}

fn yes() -> bool {
    true
}

mod ceiling_wire {
    use crate::approvals::ApprovalRung;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        ceiling: &Option<ApprovalRung>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match ceiling {
            Some(rung) => serializer.serialize_str(rung.wire()),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<ApprovalRung>, D::Error> {
        let wire = Option::<serde_json::Value>::deserialize(deserializer)?;
        Ok(match wire {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(text)) => {
                Some(ApprovalRung::from_wire(&text).unwrap_or(ApprovalRung::EveryAction))
            }
            Some(_) => Some(ApprovalRung::EveryAction),
        })
    }
}

impl Default for TeamPolicy {
    fn default() -> Self {
        TeamPolicy {
            set_by: None,
            lock_servers: false,
            allow_cloud: true,
            connector_allowlist: None,
            autonomy_ceiling: None,
            retention_days: None,
        }
    }
}

#[uniffi::export]
pub fn unmanaged_policy() -> TeamPolicy {
    TeamPolicy::default()
}

#[uniffi::export]
pub fn policy_is_restrictive(policy: TeamPolicy) -> bool {
    policy.lock_servers
        || !policy.allow_cloud
        || policy.connector_allowlist.is_some()
        || policy.autonomy_ceiling.is_some()
        || policy.retention_days.is_some()
}

fn rung_position(rung: ApprovalRung) -> usize {
    ApprovalRung::LADDER
        .iter()
        .position(|it| *it == rung)
        .unwrap_or(0)
}

fn stricter_rung(a: ApprovalRung, b: ApprovalRung) -> ApprovalRung {
    match rung_position(a) <= rung_position(b) {
        true => a,
        false => b,
    }
}

#[uniffi::export]
pub fn policy_caps_rung(policy: TeamPolicy, rung: ApprovalRung) -> ApprovalRung {
    match policy.autonomy_ceiling {
        Some(ceiling) => stricter_rung(rung, ceiling),
        None => rung,
    }
}

#[uniffi::export]
pub fn policy_allows_rung(policy: TeamPolicy, rung: ApprovalRung) -> bool {
    policy_caps_rung(policy, rung) == rung
}

#[uniffi::export]
pub fn policy_retention_cutoff_ms(policy: TeamPolicy, now_ms: i64) -> Option<i64> {
    let days = i64::from(policy.retention_days?);
    Some(now_ms.saturating_sub(days.saturating_mul(86_400_000)))
}

fn stricter_option<T>(a: Option<T>, b: Option<T>, pick: impl Fn(T, T) -> T) -> Option<T> {
    match (a, b) {
        (Some(a), Some(b)) => Some(pick(a, b)),
        (a, b) => a.or(b),
    }
}

#[uniffi::export]
pub fn strictest_policy(first: TeamPolicy, second: TeamPolicy) -> TeamPolicy {
    let connector_allowlist = stricter_option(
        first.connector_allowlist,
        second.connector_allowlist,
        |a, b| a.into_iter().filter(|id| b.contains(id)).collect(),
    );
    TeamPolicy {
        set_by: second.set_by.or(first.set_by),
        lock_servers: first.lock_servers || second.lock_servers,
        allow_cloud: first.allow_cloud && second.allow_cloud,
        connector_allowlist,
        autonomy_ceiling: stricter_option(
            first.autonomy_ceiling,
            second.autonomy_ceiling,
            stricter_rung,
        ),
        retention_days: stricter_option(first.retention_days, second.retention_days, u32::min),
    }
}

#[uniffi::export]
pub fn policy_allows_connector(policy: TeamPolicy, connector_id: String) -> bool {
    match &policy.connector_allowlist {
        None => true,
        Some(allowed) => allowed.iter().any(|id| id == &connector_id),
    }
}

#[uniffi::export]
pub fn policy_allows_server_kind(policy: TeamPolicy, kind: String) -> bool {
    if policy.allow_cloud {
        return true;
    }
    !matches!(kind.as_str(), KIND_ANTHROPIC | "openai")
}

#[uniffi::export]
pub fn policy_allows_endpoint(policy: TeamPolicy, kind: String, base_url: String) -> bool {
    if policy.allow_cloud {
        return true;
    }
    let sends_to_url = kind == KIND_OPENAI_COMPAT;
    policy_allows_server_kind(policy, kind) && !(sends_to_url && endpoint_is_cloud(base_url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_absent_policy_restricts_nothing() {
        let policy = unmanaged_policy();
        assert!(!policy_is_restrictive(policy.clone()));
        assert!(policy_allows_connector(policy.clone(), "github".into()));
        assert!(policy_allows_server_kind(
            policy.clone(),
            "anthropic".into()
        ));
        assert!(!policy.lock_servers);
        assert!(policy.allow_cloud);
    }

    #[test]
    fn a_newer_policy_decodes_and_does_not_over_restrict() {
        let json = r#"{"set_by":"Acme","lock_servers":true,"some_future_control":"strict"}"#;
        let policy: TeamPolicy = serde_json::from_str(json).expect("decodes");
        assert!(policy.lock_servers);
        assert!(policy.allow_cloud);
        assert!(policy_allows_connector(policy, "anything".into()));
    }

    #[test]
    fn no_allowlist_means_all_and_an_empty_one_means_none() {
        let none_set = TeamPolicy::default();
        assert!(policy_allows_connector(none_set, "github".into()));

        let empty = TeamPolicy {
            connector_allowlist: Some(vec![]),
            ..TeamPolicy::default()
        };
        assert!(!policy_allows_connector(empty.clone(), "github".into()));
        assert!(policy_is_restrictive(empty));

        let named = TeamPolicy {
            connector_allowlist: Some(vec!["github".into()]),
            ..TeamPolicy::default()
        };
        assert!(policy_allows_connector(named.clone(), "github".into()));
        assert!(!policy_allows_connector(named, "notion".into()));
    }

    #[test]
    fn the_kill_switch_stops_cloud_kinds_and_nothing_else() {
        let off = TeamPolicy {
            allow_cloud: false,
            ..TeamPolicy::default()
        };
        assert!(!policy_allows_server_kind(off.clone(), "anthropic".into()));
        assert!(!policy_allows_server_kind(off.clone(), "openai".into()));
        for kind in [
            "openai_compat",
            "whelk_daemon",
            "opencode",
            "on_device",
            "pi",
        ] {
            assert!(
                policy_allows_server_kind(off.clone(), kind.into()),
                "{kind} was blocked by the cloud kill switch"
            );
        }
    }

    #[test]
    fn the_ceiling_caps_a_looser_rung_and_keeps_a_stricter_one() {
        let capped = TeamPolicy {
            autonomy_ceiling: Some(ApprovalRung::Writes),
            ..TeamPolicy::default()
        };
        assert_eq!(
            policy_caps_rung(capped.clone(), ApprovalRung::NetworkOnly),
            ApprovalRung::Writes
        );
        assert_eq!(
            policy_caps_rung(capped.clone(), ApprovalRung::LeavesWorkspace),
            ApprovalRung::Writes
        );
        assert_eq!(
            policy_caps_rung(capped.clone(), ApprovalRung::EveryAction),
            ApprovalRung::EveryAction
        );
        assert!(!policy_allows_rung(
            capped.clone(),
            ApprovalRung::NetworkOnly
        ));
        assert!(policy_allows_rung(capped, ApprovalRung::Writes));
        assert_eq!(
            policy_caps_rung(TeamPolicy::default(), ApprovalRung::NetworkOnly),
            ApprovalRung::NetworkOnly
        );
    }

    #[test]
    fn an_unknown_ceiling_reads_as_the_strictest_rung() {
        let policy: TeamPolicy =
            serde_json::from_str(r#"{"autonomy_ceiling":"a_future_rung"}"#).unwrap();
        assert_eq!(policy.autonomy_ceiling, Some(ApprovalRung::EveryAction));
        let policy: TeamPolicy = serde_json::from_str(r#"{"autonomy_ceiling":7}"#).unwrap();
        assert_eq!(policy.autonomy_ceiling, Some(ApprovalRung::EveryAction));
        let policy: TeamPolicy = serde_json::from_str(r#"{"autonomy_ceiling":null}"#).unwrap();
        assert_eq!(policy.autonomy_ceiling, None);
    }

    #[test]
    fn retention_names_a_cutoff_only_when_set() {
        let day = 86_400_000;
        assert_eq!(
            policy_retention_cutoff_ms(TeamPolicy::default(), 100 * day),
            None
        );
        let kept = TeamPolicy {
            retention_days: Some(30),
            ..TeamPolicy::default()
        };
        assert_eq!(policy_retention_cutoff_ms(kept, 100 * day), Some(70 * day));
    }

    #[test]
    fn the_strictest_of_two_policies_takes_each_strict_control() {
        let roster = TeamPolicy {
            set_by: Some("Field Ops".into()),
            lock_servers: true,
            connector_allowlist: Some(vec!["github".into(), "notion".into()]),
            retention_days: Some(90),
            ..TeamPolicy::default()
        };
        let managed = TeamPolicy {
            set_by: Some("Acme".into()),
            allow_cloud: false,
            connector_allowlist: Some(vec!["github".into(), "slack".into()]),
            autonomy_ceiling: Some(ApprovalRung::Writes),
            retention_days: Some(30),
            ..TeamPolicy::default()
        };
        let both = strictest_policy(roster, managed);
        assert_eq!(both.set_by.as_deref(), Some("Acme"));
        assert!(both.lock_servers);
        assert!(!both.allow_cloud);
        assert_eq!(both.connector_allowlist, Some(vec!["github".to_string()]));
        assert_eq!(both.autonomy_ceiling, Some(ApprovalRung::Writes));
        assert_eq!(both.retention_days, Some(30));
        assert_eq!(
            strictest_policy(TeamPolicy::default(), TeamPolicy::default()),
            TeamPolicy::default()
        );
    }

    #[test]
    fn the_kill_switch_stops_an_openai_compat_row_at_a_cloud_host() {
        let off = TeamPolicy {
            allow_cloud: false,
            ..TeamPolicy::default()
        };
        let allows =
            |kind: &str, url: &str| policy_allows_endpoint(off.clone(), kind.into(), url.into());
        assert!(!allows("openai_compat", "https://api.openai.com/v1"));
        assert!(!allows("anthropic", "http://127.0.0.1:4000"));
        assert!(allows("openai_compat", "http://192.168.1.50:1234/v1"));
        assert!(allows("openai_compat", "http://localhost:1234/v1"));
        assert!(allows("openai_compat", "https://studio.tail1234.ts.net/v1"));
        assert!(allows("whelk_daemon", "https://whelk.acme.example"));
        assert!(policy_allows_endpoint(
            TeamPolicy::default(),
            "openai_compat".into(),
            "https://api.openai.com/v1".into()
        ));
    }

    #[test]
    fn an_unknown_kind_is_allowed_even_with_cloud_off() {
        let off = TeamPolicy {
            allow_cloud: false,
            ..TeamPolicy::default()
        };
        assert!(policy_allows_server_kind(off, "tomorrows_thing".into()));
    }

    #[test]
    fn a_policy_round_trips() {
        let policy = TeamPolicy {
            set_by: Some("Acme".into()),
            lock_servers: true,
            allow_cloud: false,
            connector_allowlist: Some(vec!["github".into()]),
            autonomy_ceiling: Some(ApprovalRung::Writes),
            retention_days: Some(30),
        };
        let json = serde_json::to_string(&policy).unwrap();
        assert_eq!(serde_json::from_str::<TeamPolicy>(&json).unwrap(), policy);
    }
}

#[uniffi::export]
pub fn encode_policy(policy: TeamPolicy) -> String {
    serde_json::to_string(&policy).unwrap_or_else(|_| String::from("{}"))
}

#[uniffi::export]
pub fn decode_policy(json: String) -> TeamPolicy {
    serde_json::from_str(&json).unwrap_or_default()
}

#[cfg(test)]
mod json_tests {
    use super::*;

    #[test]
    fn a_policy_round_trips_through_its_json() {
        let policy = TeamPolicy {
            set_by: Some("Acme".into()),
            lock_servers: true,
            allow_cloud: false,
            connector_allowlist: Some(vec!["github".into()]),
            autonomy_ceiling: Some(ApprovalRung::LeavesWorkspace),
            retention_days: Some(7),
        };
        assert_eq!(decode_policy(encode_policy(policy.clone())), policy);
    }

    #[test]
    fn unreadable_json_fails_open() {
        for text in ["", "{", "null", "not json at all", "[]"] {
            let policy = decode_policy(text.into());
            assert!(
                !policy_is_restrictive(policy),
                "{text:?} decoded to a restrictive policy"
            );
        }
    }
}
