use std::sync::RwLock;

use whelk_core::approvals::ApprovalRung;
use whelk_core::managed_policy::{
    verify_managed_policy, ManagedPolicy, ManagedPolicyStatus, TrustedRoot,
};
use whelk_core::policy::{policy_allows_connector, policy_caps_rung, TeamPolicy};

use crate::lock::RwLockRecover;
use crate::upstream::{Exposure, UpstreamRegistry};

static HELD: RwLock<Option<ManagedPolicy>> = RwLock::new(None);

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

pub fn trusted_roots(roots: &[(String, String)]) -> Vec<TrustedRoot> {
    roots
        .iter()
        .map(|(kid, key)| TrustedRoot {
            kid: kid.clone(),
            public_key_hex: key.clone(),
        })
        .collect()
}

pub fn adopt(signed: &str, org: &str, now: i64, roots: Vec<TrustedRoot>) -> Result<(), String> {
    let managed = match verify_managed_policy(signed.to_string(), now, roots) {
        ManagedPolicyStatus::Valid { managed } => managed,
        ManagedPolicyStatus::Invalid { problem } => {
            return Err(format!(
                "the policy from the Enterprise module did not verify ({problem:?}), so the server keeps its last good policy. Sign the policy with the sub-key of the stored license."
            ))
        }
    };
    if managed.org != org {
        return Err(format!(
            "the policy names the organization `{}`, and the stored license names `{org}`, so the server keeps its last good policy. Sign the policy for `{org}`.",
            managed.org
        ));
    }
    let mut held = HELD.write_recover();
    if held.as_ref().is_some_and(|it| managed.iat < it.iat) {
        return Err(
            "the policy is older than the one the server holds, so the server keeps the newer one."
                .to_string(),
        );
    }
    *held = Some(managed);
    Ok(())
}

pub fn clear() {
    *HELD.write_recover() = None;
}

pub fn in_force_at(now: i64) -> Option<TeamPolicy> {
    HELD.read_recover()
        .as_ref()
        .filter(|managed| now <= managed.exp)
        .map(|managed| managed.policy.clone())
}

pub fn in_force() -> Option<TeamPolicy> {
    in_force_at(now())
}

fn org(policy: &TeamPolicy) -> &str {
    policy.set_by.as_deref().unwrap_or("your organization")
}

pub fn cloud_refusal(
    policy: Option<&TeamPolicy>,
    exposure: Exposure,
    host: &str,
) -> Option<String> {
    let policy = policy.filter(|policy| !policy.allow_cloud)?;
    (exposure == Exposure::Cloud).then(|| {
        format!(
            "{} turned off cloud models, so Whelk Server sent nothing to {host}. Pick a model on your own network.",
            org(policy)
        )
    })
}

pub fn connector_refusal(policy: Option<&TeamPolicy>, connector: &str) -> Option<String> {
    let policy = policy?;
    (!policy_allows_connector(policy.clone(), connector.to_string())).then(|| {
        format!(
            "{} does not allow the `{connector}` connector, so the call did not run. Ask the organization to add it to the connector allowlist.",
            org(policy)
        )
    })
}

pub fn capped(policy: Option<&TeamPolicy>, rung: ApprovalRung) -> ApprovalRung {
    match policy {
        Some(policy) => policy_caps_rung(policy.clone(), rung),
        None => rung,
    }
}

fn host_of(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or(url)
}

pub fn endpoint_exposure(url: &str) -> Exposure {
    let registry = UpstreamRegistry::from_env();
    registry
        .name_for_endpoint(url)
        .and_then(|name| registry.by_name(name))
        .map(|upstream| upstream.exposure)
        .unwrap_or_else(|| crate::upstream::default_exposure(url))
}

pub fn refuses_endpoint(url: &str) -> Option<String> {
    let policy = in_force()?;
    cloud_refusal(Some(&policy), endpoint_exposure(url), host_of(url))
}

pub fn refuses_upstream(exposure: Exposure, base_url: &str) -> Option<String> {
    cloud_refusal(in_force().as_ref(), exposure, host_of(base_url))
}

pub fn refuses_tool(prefixed_name: &str) -> Option<String> {
    let (connector, _) = prefixed_name.split_once('.')?;
    connector_refusal(in_force().as_ref(), connector)
}

pub fn allows_connector(connector: &str) -> bool {
    connector_refusal(in_force().as_ref(), connector).is_none()
}

pub fn gated_rung(rung: ApprovalRung) -> ApprovalRung {
    capped(in_force().as_ref(), rung)
}

pub fn retention_days() -> Option<u32> {
    in_force()?.retention_days
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> TeamPolicy {
        TeamPolicy {
            set_by: Some("Acme".into()),
            allow_cloud: false,
            connector_allowlist: Some(vec!["github".into()]),
            autonomy_ceiling: Some(ApprovalRung::Writes),
            retention_days: Some(30),
            ..TeamPolicy::default()
        }
    }

    #[test]
    fn the_kill_switch_refuses_a_cloud_endpoint_and_keeps_a_local_one() {
        let refusal = cloud_refusal(Some(&policy()), Exposure::Cloud, "api.openai.com");
        assert!(refusal.unwrap().contains("Acme turned off cloud models"));
        assert_eq!(
            cloud_refusal(Some(&policy()), Exposure::Local, "studio"),
            None
        );
        assert_eq!(cloud_refusal(None, Exposure::Cloud, "api.openai.com"), None);
        assert_eq!(
            cloud_refusal(
                Some(&TeamPolicy::default()),
                Exposure::Cloud,
                "api.openai.com"
            ),
            None
        );
    }

    #[test]
    fn the_allowlist_refuses_a_connector_outside_it() {
        assert!(connector_refusal(Some(&policy()), "notion")
            .unwrap()
            .contains("`notion`"));
        assert_eq!(connector_refusal(Some(&policy()), "github"), None);
        assert_eq!(connector_refusal(None, "notion"), None);
    }

    #[test]
    fn the_ceiling_caps_the_rung_the_gate_reads() {
        assert_eq!(
            capped(Some(&policy()), ApprovalRung::NetworkOnly),
            ApprovalRung::Writes
        );
        assert_eq!(
            capped(Some(&policy()), ApprovalRung::EveryAction),
            ApprovalRung::EveryAction
        );
        assert_eq!(
            capped(None, ApprovalRung::NetworkOnly),
            ApprovalRung::NetworkOnly
        );
    }

    #[test]
    fn the_host_is_read_from_the_endpoint() {
        assert_eq!(host_of("https://api.openai.com/v1"), "api.openai.com");
        assert_eq!(host_of("http://127.0.0.1:1234/v1"), "127.0.0.1:1234");
    }
}
