use serde::{Deserialize, Serialize};

use crate::policy::{strictest_policy, TeamPolicy};
use crate::seat::{
    expand_seed, root_public_keys, sign_v4_public, verified_claims, verify_org_license_against,
    SeatProblem,
};

pub const MANAGED_POLICY_TYP: &str = "whelk-managed-policy";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedPolicyClaims {
    #[serde(default)]
    pub typ: String,
    pub org: String,
    #[serde(default)]
    pub policy: TeamPolicy,
    pub iat: i64,
    #[serde(default)]
    pub nbf: i64,
    pub exp: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedPolicy {
    pub license: String,
    pub policy: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrustedRoot {
    pub kid: String,
    pub public_key_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ManagedPolicy {
    pub org: String,
    pub policy: TeamPolicy,
    pub iat: i64,
    pub exp: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ManagedPolicyStatus {
    Valid { managed: ManagedPolicy },
    Invalid { problem: SeatProblem },
}

pub fn mint_managed_policy(sub_key_seed_hex: &str, claims: &ManagedPolicyClaims) -> Option<String> {
    sign_v4_public(claims, &expand_seed(sub_key_seed_hex)?)
}

pub fn encode_signed_policy(license: &str, policy: &str) -> String {
    serde_json::json!({ "license": license, "policy": policy }).to_string()
}

#[uniffi::export]
pub fn managed_policy_roots() -> Vec<TrustedRoot> {
    root_public_keys()
        .iter()
        .map(|(kid, key)| TrustedRoot {
            kid: kid.to_string(),
            public_key_hex: key.to_string(),
        })
        .collect()
}

fn invalid(problem: SeatProblem) -> ManagedPolicyStatus {
    ManagedPolicyStatus::Invalid { problem }
}

#[uniffi::export]
pub fn verify_managed_policy(
    envelope: String,
    now: i64,
    roots: Vec<TrustedRoot>,
) -> ManagedPolicyStatus {
    if roots.is_empty() {
        return invalid(SeatProblem::NoRootKeyInBuild);
    }
    let Ok(envelope) = serde_json::from_str::<SignedPolicy>(envelope.trim()) else {
        return invalid(SeatProblem::Malformed);
    };
    let pinned: Vec<(&str, &str)> = roots
        .iter()
        .map(|root| (root.kid.as_str(), root.public_key_hex.as_str()))
        .collect();
    let license = match verify_org_license_against(&envelope.license, now, &pinned) {
        Ok(license) => license,
        Err(problem) => return invalid(problem),
    };
    let Some(claims) =
        verified_claims::<ManagedPolicyClaims>(envelope.policy.trim(), &license.sub_key)
    else {
        return invalid(SeatProblem::LeaseSignatureRejected);
    };
    if claims.typ != MANAGED_POLICY_TYP {
        return invalid(SeatProblem::LeaseSignatureRejected);
    }
    if claims.org != license.org {
        return invalid(SeatProblem::LeaseFromAnotherOrg {
            license_org: license.org,
            lease_org: claims.org,
        });
    }
    if claims.nbf != 0 && now < claims.nbf {
        return invalid(SeatProblem::LeaseNotYetValid { at: claims.nbf });
    }
    if now > claims.exp {
        return invalid(SeatProblem::LeaseExpired { at: claims.exp });
    }
    let mut policy = claims.policy;
    policy.set_by = Some(claims.org.clone());
    ManagedPolicyStatus::Valid {
        managed: ManagedPolicy {
            org: claims.org,
            policy,
            iat: claims.iat,
            exp: claims.exp,
        },
    }
}

fn verified(signed: &str, now: i64, roots: &[TrustedRoot]) -> Option<ManagedPolicy> {
    match verify_managed_policy(signed.to_string(), now, roots.to_vec()) {
        ManagedPolicyStatus::Valid { managed } => Some(managed),
        ManagedPolicyStatus::Invalid { .. } => None,
    }
}

#[uniffi::export]
pub fn managed_policy_in_force(
    stored: Option<String>,
    now: i64,
    roots: Vec<TrustedRoot>,
) -> Option<ManagedPolicy> {
    verified(stored.as_deref()?, now, &roots)
}

#[uniffi::export]
pub fn managed_policy_after(
    stored: Option<String>,
    answer: Option<String>,
    now: i64,
    roots: Vec<TrustedRoot>,
) -> Option<String> {
    let held = stored
        .as_deref()
        .and_then(|signed| verified(signed, now, &roots));
    let fresh = answer
        .as_deref()
        .and_then(|signed| verified(signed, now, &roots));
    match (held, fresh) {
        (Some(held), Some(fresh)) if fresh.iat < held.iat => stored,
        (_, Some(_)) => answer,
        (Some(_), None) => stored,
        (None, None) => None,
    }
}

#[uniffi::export]
pub fn effective_team_policy(
    roster: Option<TeamPolicy>,
    managed: Option<ManagedPolicy>,
    now: i64,
) -> TeamPolicy {
    let roster = roster
        .map(|policy| TeamPolicy {
            allow_cloud: true,
            autonomy_ceiling: None,
            retention_days: None,
            ..policy
        })
        .unwrap_or_default();
    match managed.filter(|managed| now <= managed.exp) {
        Some(managed) => strictest_policy(roster, managed.policy),
        None => roster,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approvals::ApprovalRung;
    use crate::seat::{mint_org_license, public_key_hex_for_seed, OrgLicense};

    fn seed_hex(seed: u8) -> String {
        crate::seal::hex(&[seed; 32])
    }

    fn roots() -> Vec<TrustedRoot> {
        vec![TrustedRoot {
            kid: String::new(),
            public_key_hex: public_key_hex_for_seed(&seed_hex(1)).unwrap(),
        }]
    }

    fn license(org: &str) -> String {
        mint_org_license(
            &seed_hex(1),
            &OrgLicense {
                org: org.into(),
                tier: "enterprise".into(),
                seats: 5,
                features: vec!["enterprise".into()],
                sub_key: public_key_hex_for_seed(&seed_hex(2)).unwrap(),
                iat: 100,
                nbf: 0,
                exp: 4_000_000_000,
                kid: String::new(),
            },
        )
        .unwrap()
    }

    fn strict() -> TeamPolicy {
        TeamPolicy {
            set_by: None,
            lock_servers: true,
            allow_cloud: false,
            connector_allowlist: Some(vec!["github".into()]),
            autonomy_ceiling: Some(ApprovalRung::Writes),
            retention_days: Some(30),
        }
    }

    fn claims(iat: i64, exp: i64) -> ManagedPolicyClaims {
        ManagedPolicyClaims {
            typ: MANAGED_POLICY_TYP.into(),
            org: "acme".into(),
            policy: strict(),
            iat,
            nbf: 0,
            exp,
        }
    }

    fn signed_by(seed: u8, claims: &ManagedPolicyClaims) -> String {
        encode_signed_policy(
            &license("acme"),
            &mint_managed_policy(&seed_hex(seed), claims).unwrap(),
        )
    }

    struct Fixture {
        now: i64,
        signed: String,
        older: String,
        tampered: String,
        wrong_key: String,
        expired: String,
        another_org: String,
        not_a_policy: String,
        policy: TeamPolicy,
        iat: i64,
        exp: i64,
    }

    fn fixture() -> Fixture {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/managed-policy.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("shared fixture unreadable at {}", path.display()));
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let text_at = |key: &str| value[key].as_str().unwrap().to_string();
        Fixture {
            now: value["now"].as_i64().unwrap(),
            signed: text_at("signed"),
            older: text_at("older"),
            tampered: text_at("tampered"),
            wrong_key: text_at("wrong_key"),
            expired: text_at("expired"),
            another_org: text_at("another_org"),
            not_a_policy: text_at("not_a_policy"),
            policy: serde_json::from_value(value["policy"].clone()).unwrap(),
            iat: value["iat"].as_i64().unwrap(),
            exp: value["exp"].as_i64().unwrap(),
        }
    }

    fn fixture_roots() -> Vec<TrustedRoot> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/managed-policy.json");
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        value["roots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|root| TrustedRoot {
                kid: root["kid"].as_str().unwrap().into(),
                public_key_hex: root["public_key_hex"].as_str().unwrap().into(),
            })
            .collect()
    }

    #[test]
    fn the_shared_fixture_is_the_one_this_core_signs() {
        let fixture = fixture();
        assert_eq!(fixture_roots(), roots());
        assert_eq!(
            fixture.signed,
            signed_by(2, &claims(fixture.iat, fixture.exp))
        );
        assert_eq!(
            fixture.older,
            signed_by(2, &claims(fixture.iat - 1_000, fixture.exp))
        );
        assert_eq!(fixture.policy, strict());
    }

    #[test]
    fn a_signed_policy_verifies_and_names_the_org() {
        let fixture = fixture();
        match verify_managed_policy(fixture.signed, fixture.now, roots()) {
            ManagedPolicyStatus::Valid { managed } => {
                assert_eq!(managed.org, "acme");
                assert_eq!(managed.iat, fixture.iat);
                assert_eq!(managed.exp, fixture.exp);
                assert_eq!(
                    managed.policy,
                    TeamPolicy {
                        set_by: Some("acme".into()),
                        ..strict()
                    }
                );
            }
            other => panic!("the fixture must verify, got {other:?}"),
        }
    }

    #[test]
    fn each_bad_form_is_refused() {
        let fixture = fixture();
        let refused = |signed: &str| {
            matches!(
                verify_managed_policy(signed.into(), fixture.now, roots()),
                ManagedPolicyStatus::Invalid { .. }
            )
        };
        assert!(refused(&fixture.tampered), "a changed payload");
        assert!(
            refused(&fixture.wrong_key),
            "a key the license does not name"
        );
        assert!(refused(&fixture.expired), "a policy past its exp");
        assert!(refused(&fixture.another_org), "a policy for another org");
        assert!(
            refused(&fixture.not_a_policy),
            "a seat lease is not a policy"
        );
        assert!(refused("not json"), "a body that is not the envelope");
        assert!(refused(r#"{"error":"not found"}"#), "a 404 body");
        assert_eq!(
            verify_managed_policy(fixture.signed, fixture.now, vec![]),
            invalid(SeatProblem::NoRootKeyInBuild)
        );
    }

    #[test]
    fn the_pinned_roots_refuse_a_policy_from_a_test_root() {
        let fixture = fixture();
        assert!(matches!(
            verify_managed_policy(fixture.signed, fixture.now, managed_policy_roots()),
            ManagedPolicyStatus::Invalid { .. }
        ));
    }

    #[test]
    fn a_refused_answer_keeps_the_last_good_policy() {
        let fixture = fixture();
        let held = Some(fixture.signed.clone());
        for bad in [
            &fixture.tampered,
            &fixture.wrong_key,
            &fixture.expired,
            &fixture.another_org,
            &fixture.older,
        ] {
            assert_eq!(
                managed_policy_after(held.clone(), Some(bad.clone()), fixture.now, roots()),
                held,
                "{bad}"
            );
        }
        assert_eq!(
            managed_policy_after(held.clone(), None, fixture.now, roots()),
            held,
            "no answer keeps the policy"
        );
        assert_eq!(
            managed_policy_after(
                Some(fixture.older.clone()),
                Some(fixture.signed.clone()),
                fixture.now,
                roots()
            ),
            held,
            "a newer policy replaces an older one"
        );
        assert_eq!(
            managed_policy_after(None, Some(fixture.tampered), fixture.now, roots()),
            None
        );
    }

    #[test]
    fn a_policy_lapses_at_its_exp() {
        let fixture = fixture();
        let held = Some(fixture.signed.clone());
        assert!(managed_policy_in_force(held.clone(), fixture.now, roots()).is_some());
        assert!(managed_policy_in_force(held.clone(), fixture.exp + 1, roots()).is_none());
        assert_eq!(
            managed_policy_after(held, None, fixture.exp + 1, roots()),
            None
        );
    }

    #[test]
    fn the_effective_policy_takes_the_strict_managed_controls() {
        let fixture = fixture();
        let managed = managed_policy_in_force(Some(fixture.signed), fixture.now, roots());
        let effective = effective_team_policy(None, managed.clone(), fixture.now);
        assert!(effective.lock_servers);
        assert!(!effective.allow_cloud);
        assert_eq!(effective.connector_allowlist, Some(vec!["github".into()]));
        assert_eq!(effective.autonomy_ceiling, Some(ApprovalRung::Writes));
        assert_eq!(effective.retention_days, Some(30));
        assert_eq!(effective.set_by.as_deref(), Some("acme"));
        assert_eq!(
            effective_team_policy(None, managed, fixture.exp + 1),
            TeamPolicy::default()
        );
    }

    #[test]
    fn a_roster_code_alone_cannot_turn_off_cloud_or_cap_autonomy() {
        let roster = TeamPolicy {
            lock_servers: true,
            allow_cloud: false,
            autonomy_ceiling: Some(ApprovalRung::EveryAction),
            retention_days: Some(1),
            ..TeamPolicy::default()
        };
        let effective = effective_team_policy(Some(roster), None, 0);
        assert!(effective.lock_servers);
        assert!(effective.allow_cloud);
        assert_eq!(effective.autonomy_ceiling, None);
        assert_eq!(effective.retention_days, None);
    }

    #[test]
    #[ignore]
    fn print_the_shared_fixture() {
        let now = 1_000_000;
        let iat = 999_000;
        let exp = 2_000_000_000;
        let signed = signed_by(2, &claims(iat, exp));
        let envelope: SignedPolicy = serde_json::from_str(&signed).unwrap();
        let mut token: Vec<char> = envelope.policy.chars().collect();
        let middle = token.len() / 2;
        token[middle] = if token[middle] == 'A' { 'B' } else { 'A' };
        let tampered =
            encode_signed_policy(&envelope.license, &token.into_iter().collect::<String>());
        let another = ManagedPolicyClaims {
            org: "globex".into(),
            ..claims(iat, exp)
        };
        let lease = crate::seat::mint_seat_lease(
            &seed_hex(2),
            &crate::seat::SeatLease {
                org: "acme".into(),
                seat_id: "seat-1".into(),
                sub: "alice".into(),
                features: vec![],
                iat,
                nbf: 0,
                exp,
            },
        )
        .unwrap();
        let fixture = serde_json::json!({
            "_comment": "The signed managed policy (WHK-130). `signed` is the body that GET /enterprise/policy answers: an org license from a test root and a policy token that the license's sub-key signed. Every suite verifies it against `roots` at `now`, and refuses each other form. A client keeps its last good policy when an answer is refused, and a policy with a lower iat never replaces a newer one.",
            "roots": [{ "kid": "", "public_key_hex": public_key_hex_for_seed(&seed_hex(1)).unwrap() }],
            "now": now,
            "iat": iat,
            "exp": exp,
            "org": "acme",
            "policy": strict(),
            "signed": signed,
            "older": signed_by(2, &claims(iat - 1_000, exp)),
            "tampered": tampered,
            "wrong_key": signed_by(3, &claims(iat, exp)),
            "expired": signed_by(2, &claims(iat - 2_000, now - 1)),
            "another_org": signed_by(2, &another),
            "not_a_policy": encode_signed_policy(&license("acme"), &lease),
        });
        println!("{}", serde_json::to_string_pretty(&fixture).unwrap());
    }
}
