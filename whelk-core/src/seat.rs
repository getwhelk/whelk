use ed25519_dalek::SigningKey;
use rusty_paseto::core::{
    Key, Paseto, PasetoAsymmetricPrivateKey, PasetoAsymmetricPublicKey, Payload, Public, V4,
};
use serde::{Deserialize, Serialize};

const ROOT_PUBLIC_KEYS: &[(&str, &str)] = &[(
    "2026-09",
    "25077b718e1c4c7902cc684c95b0e1cd661217f0ac793fdcea445654a8fcfb61",
)];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct OrgLicense {
    pub org: String,
    pub tier: String,
    pub seats: u32,
    #[serde(default)]
    pub features: Vec<String>,
    pub sub_key: String,
    pub iat: i64,
    #[serde(default)]
    pub nbf: i64,
    pub exp: i64,
    #[serde(default)]
    pub kid: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SeatLease {
    pub org: String,
    pub seat_id: String,
    #[serde(default)]
    pub sub: String,
    #[serde(default)]
    pub features: Vec<String>,
    pub iat: i64,
    #[serde(default)]
    pub nbf: i64,
    pub exp: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SeatProblem {
    Malformed,
    NoRootKeyInBuild,
    UnknownRootKey {
        kid: String,
    },
    LicenseSignatureRejected,
    LeaseSignatureRejected,
    LicenseExpired {
        at: i64,
    },
    LicenseNotYetValid {
        at: i64,
    },
    LeaseExpired {
        at: i64,
    },
    LeaseNotYetValid {
        at: i64,
    },
    LeaseFromAnotherOrg {
        license_org: String,
        lease_org: String,
    },
    ClockWentBackwards {
        highest_seen: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HeldSeat {
    pub license: OrgLicense,
    pub lease: SeatLease,
    pub features: Vec<String>,
    pub within_grace: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SeatStatus {
    Valid { seat: Box<HeldSeat> },
    Invalid { problem: SeatProblem },
}

pub const LEASE_GRACE_SECONDS: i64 = 14 * 24 * 60 * 60;

pub const SEAT_CLOCK_TOLERANCE_SECONDS: i64 = 24 * 60 * 60;

pub const SEAT_CLOCK_MAX_FORWARD_LEAP_SECONDS: i64 = 366 * 24 * 60 * 60;

const ED25519_SIGNATURE_LEN: usize = 64;

#[uniffi::export]
pub fn seat_root_key_is_configured() -> bool {
    !ROOT_PUBLIC_KEYS.is_empty()
}

#[uniffi::export]
pub fn seat_lease_grace_seconds() -> i64 {
    LEASE_GRACE_SECONDS
}

#[uniffi::export]
pub fn seat_high_water_after(now: i64, highest_seen: i64) -> i64 {
    if highest_seen <= 0 {
        return now.max(0);
    }
    let ceiling = highest_seen.saturating_add(SEAT_CLOCK_MAX_FORWARD_LEAP_SECONDS);
    highest_seen.max(now.min(ceiling))
}

fn root_key_in<'a>(kid: &str, roots: &[(&'a str, &'a str)]) -> Option<&'a str> {
    if kid.is_empty() {
        return roots.first().map(|(_, key)| *key);
    }
    roots
        .iter()
        .find(|(named, _)| *named == kid)
        .map(|(_, key)| *key)
}

fn key_from_hex(hex: &str) -> Option<Key<32>> {
    let bytes = crate::seal::unhex(hex)?;
    Key::<32>::try_from(bytes.as_slice()).ok()
}

pub(crate) fn expand_seed(seed_hex: &str) -> Option<[u8; 64]> {
    let seed: [u8; 32] = crate::seal::unhex(seed_hex)?.try_into().ok()?;
    let signing = SigningKey::from_bytes(&seed);
    let mut secret = [0u8; 64];
    secret[..32].copy_from_slice(&signing.to_bytes());
    secret[32..].copy_from_slice(&signing.verifying_key().to_bytes());
    Some(secret)
}

pub(crate) fn sign_v4_public<T: Serialize>(claims: &T, secret: &[u8; 64]) -> Option<String> {
    let key = PasetoAsymmetricPrivateKey::<V4, Public>::try_from(&secret[..]).ok()?;
    let payload = serde_json::to_string(claims).ok()?;
    Paseto::<V4, Public>::builder()
        .set_payload(Payload::from(payload.as_str()))
        .try_sign(&key)
        .ok()
}

pub fn public_key_hex_for_seed(seed_hex: &str) -> Option<String> {
    let seed: [u8; 32] = crate::seal::unhex(seed_hex)?.try_into().ok()?;
    Some(crate::seal::hex(
        &SigningKey::from_bytes(&seed).verifying_key().to_bytes(),
    ))
}

pub fn mint_org_license(root_seed_hex: &str, license: &OrgLicense) -> Option<String> {
    sign_v4_public(license, &expand_seed(root_seed_hex)?)
}

pub fn mint_seat_lease(sub_key_seed_hex: &str, lease: &SeatLease) -> Option<String> {
    sign_v4_public(lease, &expand_seed(sub_key_seed_hex)?)
}

pub(crate) fn verified_claims<T: for<'de> Deserialize<'de>>(
    token: &str,
    public_key_hex: &str,
) -> Option<T> {
    let key = key_from_hex(public_key_hex)?;
    let public = PasetoAsymmetricPublicKey::<V4, Public>::from(&key);
    let payload =
        rusty_paseto::core::Paseto::<V4, Public>::try_verify(token, &public, None, None).ok()?;
    serde_json::from_str(&payload).ok()
}

fn kid_in(token: &str) -> String {
    token
        .split('.')
        .nth(2)
        .and_then(crate::signature::decode_base64_url)
        .and_then(|raw| {
            let message = raw.get(..raw.len().checked_sub(ED25519_SIGNATURE_LEN)?)?;
            let text = std::str::from_utf8(message).ok()?;
            serde_json::from_str::<serde_json::Value>(text).ok()
        })
        .and_then(|value| value.get("kid")?.as_str().map(str::to_string))
        .unwrap_or_default()
}

pub fn root_public_keys() -> &'static [(&'static str, &'static str)] {
    ROOT_PUBLIC_KEYS
}

const MODULE_PUBLIC_KEYS: &[(&str, &str)] = &[(
    "module-8051c44017e5d81e",
    "2e5da9aa53fb805208ab1b41a3b4f120f6faa1f98b5864ceab2c14ba3d432da9",
)];

pub fn module_public_keys() -> &'static [(&'static str, &'static str)] {
    MODULE_PUBLIC_KEYS
}

pub fn verify_org_license(token: &str, now: i64) -> Result<OrgLicense, SeatProblem> {
    if ROOT_PUBLIC_KEYS.is_empty() {
        return Err(SeatProblem::NoRootKeyInBuild);
    }
    verify_org_license_against(token, now, ROOT_PUBLIC_KEYS)
}

pub fn verify_org_license_against(
    token: &str,
    now: i64,
    roots: &[(&str, &str)],
) -> Result<OrgLicense, SeatProblem> {
    let token = token.trim();
    let kid = kid_in(token);
    let Some(root) = root_key_in(&kid, roots) else {
        return Err(SeatProblem::UnknownRootKey { kid });
    };
    let Some(license) = verified_claims::<OrgLicense>(token, root) else {
        return Err(SeatProblem::LicenseSignatureRejected);
    };
    if license.nbf != 0 && now < license.nbf {
        return Err(SeatProblem::LicenseNotYetValid { at: license.nbf });
    }
    if now > license.exp {
        return Err(SeatProblem::LicenseExpired { at: license.exp });
    }
    Ok(license)
}

#[uniffi::export]
pub fn check_seat(
    license_token: String,
    lease_token: String,
    now: i64,
    highest_seen: i64,
) -> SeatStatus {
    check_seat_against(
        &license_token,
        &lease_token,
        now,
        highest_seen,
        ROOT_PUBLIC_KEYS,
    )
}

pub fn check_seat_against(
    license_token: &str,
    lease_token: &str,
    now: i64,
    highest_seen: i64,
    roots: &[(&str, &str)],
) -> SeatStatus {
    if roots.is_empty() {
        return invalid(SeatProblem::NoRootKeyInBuild);
    }
    if now < highest_seen - SEAT_CLOCK_TOLERANCE_SECONDS {
        return invalid(SeatProblem::ClockWentBackwards { highest_seen });
    }

    let lease_token = lease_token.trim();

    let license = match verify_org_license_against(license_token, now, roots) {
        Ok(license) => license,
        Err(problem) => return invalid(problem),
    };

    let Some(lease) = verified_claims::<SeatLease>(lease_token, &license.sub_key) else {
        return invalid(SeatProblem::LeaseSignatureRejected);
    };
    if lease.org != license.org {
        return invalid(SeatProblem::LeaseFromAnotherOrg {
            license_org: license.org,
            lease_org: lease.org,
        });
    }
    if lease.nbf != 0 && now < lease.nbf {
        return invalid(SeatProblem::LeaseNotYetValid { at: lease.nbf });
    }
    if now > lease.exp + LEASE_GRACE_SECONDS {
        return invalid(SeatProblem::LeaseExpired { at: lease.exp });
    }

    let features = match lease.features.is_empty() {
        true => license.features.clone(),
        false => lease
            .features
            .iter()
            .filter(|it| license.features.contains(it))
            .cloned()
            .collect(),
    };
    SeatStatus::Valid {
        seat: Box::new(HeldSeat {
            within_grace: now > lease.exp,
            license,
            lease,
            features,
        }),
    }
}

fn invalid(problem: SeatProblem) -> SeatStatus {
    SeatStatus::Invalid { problem }
}

/// A seat on the free roster: a lease the operator's own server signed with its
/// device key, for a device the operator admits to its server. There is no org
/// license and no seat cap. The paid org seat (an organization, a seat count,
/// true-up) is the Enterprise module's, and it is a separate status.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RosterSeat {
    pub lease: SeatLease,
    pub within_grace: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RosterStatus {
    Valid { seat: RosterSeat },
    Invalid { problem: SeatProblem },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SeatStage {
    Absent,
    Valid,
    PreLapse { days: i64 },
    Grace,
    Lapsed,
}

/// Verify a roster lease against the paired server's own device key. The client
/// learned that key when it paired with the server, so a lease the server
/// signed is a credential the client can check offline. The server mints it
/// with `mint_seat_lease` using its device seed; no org license is in the path.
#[uniffi::export]
pub fn check_roster_seat(
    lease_token: String,
    server_device_public_key_hex: String,
    now: i64,
    highest_seen: i64,
) -> RosterStatus {
    if now < highest_seen - SEAT_CLOCK_TOLERANCE_SECONDS {
        return RosterStatus::Invalid {
            problem: SeatProblem::ClockWentBackwards { highest_seen },
        };
    }
    let Some(lease) =
        verified_claims::<SeatLease>(lease_token.trim(), &server_device_public_key_hex)
    else {
        return RosterStatus::Invalid {
            problem: SeatProblem::LeaseSignatureRejected,
        };
    };
    if lease.nbf != 0 && now < lease.nbf {
        return RosterStatus::Invalid {
            problem: SeatProblem::LeaseNotYetValid { at: lease.nbf },
        };
    }
    if now > lease.exp + LEASE_GRACE_SECONDS {
        return RosterStatus::Invalid {
            problem: SeatProblem::LeaseExpired { at: lease.exp },
        };
    }
    RosterStatus::Valid {
        seat: RosterSeat {
            within_grace: now > lease.exp,
            lease,
        },
    }
}

pub const PARTNER_GRACE_SECONDS: i64 = 120;

pub const PARTNER_GRANT_TYP: &str = "whelk-partner-grant";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartnerGrant {
    #[serde(default)]
    pub typ: String,
    pub org: String,
    pub partner: String,
    #[serde(default)]
    pub allowed_models: Vec<String>,
    #[serde(default)]
    pub rate_per_min: u32,
    pub iat: i64,
    #[serde(default)]
    pub nbf: i64,
    pub exp: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renewal: Option<GrantRenewal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantRenewal {
    pub chain: String,
    pub generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartnerScope {
    pub partner: String,
    pub allowed_models: Vec<String>,
    pub rate_per_min: u32,
    pub iat: i64,
    pub renewal: Option<GrantRenewal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartnerStatus {
    Valid { scope: PartnerScope },
    Invalid { problem: SeatProblem },
}

pub fn mint_partner_grant(sub_key_seed_hex: &str, grant: &PartnerGrant) -> Option<String> {
    sign_v4_public(grant, &expand_seed(sub_key_seed_hex)?)
}

pub fn check_partner_grant(grant_token: String, license_token: String, now: i64) -> PartnerStatus {
    check_partner_grant_against(&grant_token, &license_token, now, ROOT_PUBLIC_KEYS)
}

pub fn check_partner_grant_against(
    grant_token: &str,
    license_token: &str,
    now: i64,
    roots: &[(&str, &str)],
) -> PartnerStatus {
    if roots.is_empty() {
        return PartnerStatus::Invalid {
            problem: SeatProblem::NoRootKeyInBuild,
        };
    }
    let license = match verify_org_license_against(license_token, now, roots) {
        Ok(license) => license,
        Err(problem) => return PartnerStatus::Invalid { problem },
    };
    let Some(grant) = verified_claims::<PartnerGrant>(grant_token.trim(), &license.sub_key) else {
        return PartnerStatus::Invalid {
            problem: SeatProblem::LeaseSignatureRejected,
        };
    };
    if grant.typ != PARTNER_GRANT_TYP {
        return PartnerStatus::Invalid {
            problem: SeatProblem::LeaseSignatureRejected,
        };
    }
    if grant.org != license.org {
        return PartnerStatus::Invalid {
            problem: SeatProblem::LeaseFromAnotherOrg {
                license_org: license.org,
                lease_org: grant.org,
            },
        };
    }
    if grant.nbf != 0 && now < grant.nbf {
        return PartnerStatus::Invalid {
            problem: SeatProblem::LeaseNotYetValid { at: grant.nbf },
        };
    }
    if now > grant.exp + PARTNER_GRACE_SECONDS {
        return PartnerStatus::Invalid {
            problem: SeatProblem::LeaseExpired { at: grant.exp },
        };
    }
    PartnerStatus::Valid {
        scope: PartnerScope {
            partner: grant.partner,
            allowed_models: grant.allowed_models,
            rate_per_min: grant.rate_per_min,
            iat: grant.iat,
            renewal: grant.renewal,
        },
    }
}

pub fn check_partner_grant_by_key(
    grant_token: &str,
    device_public_key_hex: &str,
    now: i64,
) -> PartnerStatus {
    let Some(grant) = verified_claims::<PartnerGrant>(grant_token.trim(), device_public_key_hex)
    else {
        return PartnerStatus::Invalid {
            problem: SeatProblem::LeaseSignatureRejected,
        };
    };
    if grant.typ != PARTNER_GRANT_TYP {
        return PartnerStatus::Invalid {
            problem: SeatProblem::LeaseSignatureRejected,
        };
    }
    if grant.nbf != 0 && now < grant.nbf {
        return PartnerStatus::Invalid {
            problem: SeatProblem::LeaseNotYetValid { at: grant.nbf },
        };
    }
    if now > grant.exp + PARTNER_GRACE_SECONDS {
        return PartnerStatus::Invalid {
            problem: SeatProblem::LeaseExpired { at: grant.exp },
        };
    }
    PartnerStatus::Valid {
        scope: PartnerScope {
            partner: grant.partner,
            allowed_models: grant.allowed_models,
            rate_per_min: grant.rate_per_min,
            iat: grant.iat,
            renewal: grant.renewal,
        },
    }
}

#[cfg(test)]
const TEST_ROOTS: &[(&str, &str)] = &[(
    "",
    "8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c",
)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_with_no_root_key_refuses_rather_than_accepting() {
        assert_eq!(
            check_seat_against("x", "y", 0, 0, &[]),
            invalid(SeatProblem::NoRootKeyInBuild),
            "a build with no root key must never read a signature as valid"
        );
    }

    #[test]
    fn hex_that_is_not_hex_is_no_key() {
        assert_eq!(crate::seal::unhex("zz"), None);
        assert_eq!(crate::seal::unhex("abc"), None);
        assert_eq!(crate::seal::unhex("00ff"), Some(vec![0, 255]));
    }

    #[test]
    fn the_kid_is_read_from_a_real_token_without_verifying_it() {
        let sub_public = public_key_hex_for_seed(&seed_hex(2)).expect("sub public");
        let mut claims = acme_license(sub_public);
        claims.kid = "2026-08".into();
        let token = mint_org_license(&seed_hex(1), &claims).expect("license");
        assert_eq!(kid_in(&token), "2026-08");
        assert_eq!(kid_in("not a token"), "");
        assert_eq!(kid_in("v4.public."), "");
    }

    #[test]
    fn the_grace_a_client_allows_is_the_one_the_row_states() {
        assert_eq!(seat_lease_grace_seconds(), 14 * 24 * 60 * 60);
    }

    #[test]
    fn the_test_root_is_the_public_key_of_seed_one() {
        assert_eq!(
            TEST_ROOTS[0].1,
            public_key_hex_for_seed(&seed_hex(1)).expect("root public"),
            "TEST_ROOTS pins the public key of seed_hex(1); if the seed convention moves, \
             update this constant here rather than reading LicenseSignatureRejected elsewhere"
        );
    }

    fn signed<T: Serialize>(claims: &T, secret: &[u8; 64]) -> String {
        sign_v4_public(claims, secret).expect("signed")
    }

    fn seed_hex(seed: u8) -> String {
        crate::seal::hex(&[seed; 32])
    }

    fn keypair(seed: u8) -> ([u8; 64], String) {
        let hex = seed_hex(seed);
        (
            expand_seed(&hex).expect("a seed expands to a key"),
            public_key_hex_for_seed(&hex).expect("a seed has a public key"),
        )
    }

    fn acme_license(sub_public: String) -> OrgLicense {
        OrgLicense {
            org: "acme".into(),
            tier: "teams".into(),
            seats: 5,
            features: vec!["teams".into()],
            sub_key: sub_public,
            iat: 100,
            nbf: 0,
            exp: 2_000_000_000,
            kid: String::new(),
        }
    }

    fn acme_lease() -> SeatLease {
        SeatLease {
            org: "acme".into(),
            seat_id: "seat-1".into(),
            sub: "duncan".into(),
            features: vec![],
            iat: 100,
            nbf: 0,
            exp: 5_000,
        }
    }

    #[test]
    fn a_signed_chain_verifies_and_a_forged_lease_does_not() {
        let (root_secret, root_public) = keypair(1);
        let (sub_secret, sub_public) = keypair(2);
        let (other_secret, _) = keypair(3);

        let license = OrgLicense {
            org: "acme".into(),
            tier: "teams".into(),
            seats: 5,
            features: vec!["teams".into()],
            sub_key: sub_public,
            iat: 100,
            nbf: 0,
            exp: 10_000,
            kid: String::new(),
        };
        let lease = SeatLease {
            org: "acme".into(),
            seat_id: "seat-1".into(),
            sub: "duncan".into(),
            features: vec![],
            iat: 100,
            nbf: 0,
            exp: 5_000,
        };

        let license_token = signed(&license, &root_secret);
        let lease_token = signed(&lease, &sub_secret);

        let public = key_from_hex(&root_public).expect("root key");
        let verified = PasetoAsymmetricPublicKey::<V4, Public>::from(&public);
        assert!(
            rusty_paseto::core::Paseto::<V4, Public>::try_verify(
                &license_token,
                &verified,
                None,
                None
            )
            .is_ok(),
            "the root signs the license and the client checks it offline"
        );

        let forged = signed(&lease, &other_secret);
        assert!(
            verified_claims::<SeatLease>(&forged, &license.sub_key).is_none(),
            "a lease signed by a key the license does not delegate to must be refused"
        );
        assert!(
            verified_claims::<SeatLease>(&lease_token, &license.sub_key).is_some(),
            "a lease signed by the delegated sub-key is the one that verifies"
        );
    }

    #[test]
    fn the_minted_chain_verifies_against_the_root_that_signed_it() {
        let root = seed_hex(1);
        let sub = seed_hex(2);
        let root_public = public_key_hex_for_seed(&root).expect("root public");
        let sub_public = public_key_hex_for_seed(&sub).expect("sub public");
        let license = mint_org_license(&root, &acme_license(sub_public)).expect("license");
        let lease = mint_seat_lease(&sub, &acme_lease()).expect("lease");
        let roots = [("", root_public.as_str())];

        match check_seat_against(&license, &lease, 1_000, 0, &roots) {
            SeatStatus::Valid { seat } => {
                assert_eq!(seat.license.seats, 5);
                assert_eq!(seat.features, vec!["teams".to_string()]);
                assert!(!seat.within_grace, "inside the lease is not within grace");
            }
            other => panic!("a freshly minted chain must verify, got {other:?}"),
        }
    }

    #[test]
    fn a_lease_past_exp_but_inside_grace_reports_within_grace() {
        let root = seed_hex(1);
        let sub = seed_hex(2);
        let root_public = public_key_hex_for_seed(&root).expect("root public");
        let sub_public = public_key_hex_for_seed(&sub).expect("sub public");
        let license = mint_org_license(&root, &acme_license(sub_public)).expect("license");
        let lease = mint_seat_lease(&sub, &acme_lease()).expect("lease");
        let roots = [("", root_public.as_str())];

        let inside_grace = 5_000 + LEASE_GRACE_SECONDS - 1;
        match check_seat_against(&license, &lease, inside_grace, 0, &roots) {
            SeatStatus::Valid { seat } => assert!(
                seat.within_grace,
                "a lease past exp but inside grace warns rather than lapses"
            ),
            other => panic!("inside grace still holds the seat, got {other:?}"),
        }
    }

    #[test]
    fn a_lease_past_grace_lapses() {
        let root = seed_hex(1);
        let sub = seed_hex(2);
        let root_public = public_key_hex_for_seed(&root).expect("root public");
        let sub_public = public_key_hex_for_seed(&sub).expect("sub public");
        let license = mint_org_license(&root, &acme_license(sub_public)).expect("license");
        let lease = mint_seat_lease(&sub, &acme_lease()).expect("lease");
        let roots = [("", root_public.as_str())];

        let past_grace = 5_000 + LEASE_GRACE_SECONDS + 1;
        assert_eq!(
            check_seat_against(&license, &lease, past_grace, 0, &roots),
            invalid(SeatProblem::LeaseExpired { at: 5_000 }),
        );
    }

    #[test]
    fn an_expired_org_license_is_refused_before_the_lease_is_read() {
        let root = seed_hex(1);
        let sub = seed_hex(2);
        let root_public = public_key_hex_for_seed(&root).expect("root public");
        let sub_public = public_key_hex_for_seed(&sub).expect("sub public");
        let mut claims = acme_license(sub_public);
        claims.exp = 10_000;
        let license = mint_org_license(&root, &claims).expect("license");
        let lease = mint_seat_lease(&sub, &acme_lease()).expect("lease");
        let roots = [("", root_public.as_str())];

        assert_eq!(
            check_seat_against(&license, &lease, 10_001, 0, &roots),
            invalid(SeatProblem::LicenseExpired { at: 10_000 }),
        );
    }

    #[test]
    fn a_lease_for_another_org_is_refused_even_when_signed() {
        let root = seed_hex(1);
        let sub = seed_hex(2);
        let root_public = public_key_hex_for_seed(&root).expect("root public");
        let sub_public = public_key_hex_for_seed(&sub).expect("sub public");
        let license = mint_org_license(&root, &acme_license(sub_public)).expect("license");
        let mut wandered = acme_lease();
        wandered.org = "globex".into();
        let lease = mint_seat_lease(&sub, &wandered).expect("lease");
        let roots = [("", root_public.as_str())];

        assert_eq!(
            check_seat_against(&license, &lease, 1_000, 0, &roots),
            invalid(SeatProblem::LeaseFromAnotherOrg {
                license_org: "acme".into(),
                lease_org: "globex".into(),
            }),
        );
    }

    #[test]
    fn a_lease_signed_by_the_root_rather_than_the_sub_key_is_refused() {
        let root = seed_hex(1);
        let sub = seed_hex(2);
        let root_public = public_key_hex_for_seed(&root).expect("root public");
        let sub_public = public_key_hex_for_seed(&sub).expect("sub public");
        let license = mint_org_license(&root, &acme_license(sub_public)).expect("license");
        let forged = mint_seat_lease(&root, &acme_lease()).expect("lease");
        let roots = [("", root_public.as_str())];

        assert_eq!(
            check_seat_against(&license, &forged, 1_000, 0, &roots),
            invalid(SeatProblem::LeaseSignatureRejected),
        );
    }

    #[test]
    fn a_kid_naming_no_known_root_is_refused() {
        let root = seed_hex(1);
        let sub = seed_hex(2);
        let root_public = public_key_hex_for_seed(&root).expect("root public");
        let sub_public = public_key_hex_for_seed(&sub).expect("sub public");
        let mut claims = acme_license(sub_public);
        claims.kid = "2027-01".into();
        let license = mint_org_license(&root, &claims).expect("license");
        let lease = mint_seat_lease(&sub, &acme_lease()).expect("lease");
        let roots = [("2026-08", root_public.as_str())];

        assert_eq!(
            check_seat_against(&license, &lease, 1_000, 0, &roots),
            invalid(SeatProblem::UnknownRootKey {
                kid: "2027-01".into()
            }),
        );
    }

    #[test]
    fn a_clock_behind_the_high_water_mark_is_refused_before_any_signature() {
        let roots = [("", "00")];
        let mark = 10 + SEAT_CLOCK_TOLERANCE_SECONDS + 10;
        assert_eq!(
            check_seat_against("x", "y", 10, mark, &roots),
            invalid(SeatProblem::ClockWentBackwards { highest_seen: mark }),
        );
    }

    #[test]
    fn a_clock_that_slips_within_tolerance_is_not_a_rollback() {
        let root = seed_hex(1);
        let sub = seed_hex(2);
        let root_public = public_key_hex_for_seed(&root).expect("root public");
        let sub_public = public_key_hex_for_seed(&sub).expect("sub public");
        let license = mint_org_license(&root, &acme_license(sub_public)).expect("license");
        let lease = mint_seat_lease(&sub, &acme_lease()).expect("lease");
        let roots = [("", root_public.as_str())];

        let mark = 1_000;
        let slipped = mark - SEAT_CLOCK_TOLERANCE_SECONDS + 1;
        assert!(
            matches!(
                check_seat_against(&license, &lease, slipped, mark, &roots),
                SeatStatus::Valid { .. }
            ),
            "ordinary sync noise within the tolerance must not refuse a paid seat"
        );
    }

    #[test]
    fn the_high_water_mark_never_goes_backward_and_clamps_an_absurd_leap() {
        assert_eq!(seat_high_water_after(50, 100), 100, "never below the mark");
        assert_eq!(seat_high_water_after(150, 100), 150, "a real step forward");
        assert_eq!(
            seat_high_water_after(1_700_000_000, 0),
            1_700_000_000,
            "the first mark is trusted"
        );
        let mark = 1_700_000_000;
        let absurd = mark + 10 * SEAT_CLOCK_MAX_FORWARD_LEAP_SECONDS;
        assert_eq!(
            seat_high_water_after(absurd, mark),
            mark + SEAT_CLOCK_MAX_FORWARD_LEAP_SECONDS,
            "a dead-clock reading cannot poison the mark past one leap"
        );
    }

    #[test]
    fn a_lease_can_narrow_the_license_features_but_never_widen_them() {
        let root = seed_hex(1);
        let sub = seed_hex(2);
        let root_public = public_key_hex_for_seed(&root).expect("root public");
        let sub_public = public_key_hex_for_seed(&sub).expect("sub public");
        let mut license_claims = acme_license(sub_public);
        license_claims.features = vec!["teams".into()];
        let license = mint_org_license(&root, &license_claims).expect("license");
        let mut lease_claims = acme_lease();
        lease_claims.features = vec!["teams".into(), "enterprise-governance".into()];
        let lease = mint_seat_lease(&sub, &lease_claims).expect("lease");
        let roots = [("", root_public.as_str())];

        match check_seat_against(&license, &lease, 1_000, 0, &roots) {
            SeatStatus::Valid { seat } => assert_eq!(
                seat.features,
                vec!["teams".to_string()],
                "the operator's lease cannot grant a feature the org license never bought"
            ),
            other => panic!("a signed chain must verify, got {other:?}"),
        }
    }

    #[test]
    fn an_org_license_minted_by_the_account_signer_verifies_here() {
        let token = "v4.public.eyJvcmciOiJhY21lIiwidGllciI6InRlYW1zIiwic2VhdHMiOjUsImZlYXR1cmVzIjpbInRlYW1zIl0sInN1Yl9rZXkiOiJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiIiwiaWF0IjoxMDAsIm5iZiI6MCwiZXhwIjoyMDAwMDAwMDAwLCJraWQiOiIifa3CSAyGL4E3zdZ5vZiTQ2JgemK3_disfebADw6mQZDPP_jJung1Jroyz1jifHW7IkrfiAWuCMb5gv-lde8xOQk";
        let root_public = public_key_hex_for_seed(&seed_hex(1)).expect("root public");
        let license: OrgLicense = verified_claims(token, &root_public)
            .expect("the account signer and rusty_paseto must agree on the wire format");
        assert_eq!(license.org, "acme");
        assert_eq!(license.seats, 5);
        assert_eq!(license.sub_key, "ab".repeat(32));
    }

    fn test_license_and_sub_seed() -> (String, String) {
        let root = seed_hex(1);
        let sub = seed_hex(2);
        let sub_public = public_key_hex_for_seed(&sub).expect("sub public");
        let license = mint_org_license(&root, &acme_license(sub_public)).expect("license");
        (license, sub)
    }

    #[test]
    fn a_partner_grant_verifies_under_the_license_sub_key() {
        let (license_token, sub_seed) = test_license_and_sub_seed();
        let now = 1_000_000;
        let grant = PartnerGrant {
            typ: PARTNER_GRANT_TYP.into(),
            org: "acme".into(),
            partner: "Klik".into(),
            allowed_models: vec!["qwen".into()],
            rate_per_min: 60,
            iat: now,
            nbf: 0,
            exp: now + 3600,
            renewal: None,
        };
        let token = mint_partner_grant(&sub_seed, &grant).expect("mints");
        match check_partner_grant_against(&token, &license_token, now, TEST_ROOTS) {
            PartnerStatus::Valid { scope } => {
                assert_eq!(scope.partner, "Klik");
                assert_eq!(scope.allowed_models, vec!["qwen".to_string()]);
                assert_eq!(scope.rate_per_min, 60);
            }
            PartnerStatus::Invalid { problem } => panic!("expected valid, got {problem:?}"),
        }
    }

    #[test]
    fn a_partner_grant_from_another_org_is_refused() {
        let (license_token, sub_seed) = test_license_and_sub_seed();
        let now = 1_000_000;
        let grant = PartnerGrant {
            typ: PARTNER_GRANT_TYP.into(),
            org: "evil".into(),
            partner: "X".into(),
            allowed_models: vec![],
            rate_per_min: 0,
            iat: now,
            nbf: 0,
            exp: now + 3600,
            renewal: None,
        };
        let token = mint_partner_grant(&sub_seed, &grant).expect("mints");
        assert!(matches!(
            check_partner_grant_against(&token, &license_token, now, TEST_ROOTS),
            PartnerStatus::Invalid { .. }
        ));
    }

    #[test]
    fn an_expired_partner_grant_is_refused_past_grace() {
        let (license_token, sub_seed) = test_license_and_sub_seed();
        let now = 1_000_000;
        let grant = PartnerGrant {
            typ: PARTNER_GRANT_TYP.into(),
            org: "acme".into(),
            partner: "X".into(),
            allowed_models: vec![],
            rate_per_min: 0,
            iat: now - 7200,
            nbf: 0,
            exp: now - 3600,
            renewal: None,
        };
        let token = mint_partner_grant(&sub_seed, &grant).expect("mints");
        assert!(matches!(
            check_partner_grant_against(&token, &license_token, now, TEST_ROOTS),
            PartnerStatus::Invalid {
                problem: SeatProblem::LeaseExpired { .. }
            }
        ));
    }

    #[test]
    fn a_device_signed_grant_verifies_against_its_own_key_and_no_other() {
        let device_seed = "0303030303030303030303030303030303030303030303030303030303030303";
        let other_seed = "0404040404040404040404040404040404040404040404040404040404040404";
        let device_pub = public_key_hex_for_seed(device_seed).expect("device pubkey");
        let other_pub = public_key_hex_for_seed(other_seed).expect("other pubkey");
        let now = 1_000_000;
        let grant = PartnerGrant {
            typ: PARTNER_GRANT_TYP.into(),
            org: "self".into(),
            partner: "Klik".into(),
            allowed_models: vec!["m".into()],
            rate_per_min: 30,
            iat: now,
            nbf: 0,
            exp: now + 3600,
            renewal: None,
        };
        let token = mint_partner_grant(device_seed, &grant).expect("mints");

        match check_partner_grant_by_key(&token, &device_pub, now) {
            PartnerStatus::Valid { scope } => {
                assert_eq!(scope.partner, "Klik");
                assert_eq!(scope.rate_per_min, 30);
            }
            PartnerStatus::Invalid { problem } => panic!("expected valid, got {problem:?}"),
        }
        assert!(
            matches!(
                check_partner_grant_by_key(&token, &other_pub, now),
                PartnerStatus::Invalid { .. }
            ),
            "a grant does not verify against a different device key"
        );

        let expired = PartnerGrant {
            iat: now - 7200,
            exp: now - PARTNER_GRACE_SECONDS - 1,
            ..grant
        };
        let expired_token = mint_partner_grant(device_seed, &expired).expect("mints");
        assert!(matches!(
            check_partner_grant_by_key(&expired_token, &device_pub, now),
            PartnerStatus::Invalid {
                problem: SeatProblem::LeaseExpired { .. }
            }
        ));
    }

    #[test]
    fn an_unknown_future_claim_field_still_decodes() {
        let (license_token, sub_seed) = test_license_and_sub_seed();
        let now = 1_000_000;
        let secret = expand_seed(&sub_seed).unwrap();
        let json = format!(
            r#"{{"typ":"whelk-partner-grant","org":"acme","partner":"X","allowed_models":[],"rate_per_min":0,"iat":{now},"nbf":0,"exp":{},"future_field":"ignored"}}"#,
            now + 3600
        );
        let token = sign_v4_public(
            &serde_json::from_str::<serde_json::Value>(&json).unwrap(),
            &secret,
        )
        .unwrap();
        assert!(matches!(
            check_partner_grant_against(&token, &license_token, now, TEST_ROOTS),
            PartnerStatus::Valid { .. }
        ));
    }

    #[test]
    fn a_partner_grant_without_the_typ_claim_is_refused() {
        let (license_token, sub_seed) = test_license_and_sub_seed();
        let now = 1_000_000;
        let secret = expand_seed(&sub_seed).unwrap();
        let json = format!(
            r#"{{"org":"acme","partner":"X","allowed_models":[],"rate_per_min":0,"iat":{now},"nbf":0,"exp":{}}}"#,
            now + 3600
        );
        let token = sign_v4_public(
            &serde_json::from_str::<serde_json::Value>(&json).unwrap(),
            &secret,
        )
        .unwrap();
        assert!(
            matches!(
                check_partner_grant_against(&token, &license_token, now, TEST_ROOTS),
                PartnerStatus::Invalid { .. }
            ),
            "a token that lacks the partner-grant typ claim must not verify as a partner grant"
        );
    }

    #[test]
    fn a_renewable_grant_carries_its_chain_into_the_scope() {
        let device_seed = "0303030303030303030303030303030303030303030303030303030303030303";
        let device_pub = public_key_hex_for_seed(device_seed).expect("device pubkey");
        let now = 1_000_000;
        let renewal = GrantRenewal {
            chain: "c1".into(),
            generation: 3,
        };
        let grant = PartnerGrant {
            typ: PARTNER_GRANT_TYP.into(),
            org: "self".into(),
            partner: "Klik".into(),
            allowed_models: vec![],
            rate_per_min: 0,
            iat: now,
            nbf: 0,
            exp: now + 3600,
            renewal: Some(renewal.clone()),
        };
        let token = mint_partner_grant(device_seed, &grant).expect("mints");
        match check_partner_grant_by_key(&token, &device_pub, now) {
            PartnerStatus::Valid { scope } => assert_eq!(scope.renewal, Some(renewal)),
            PartnerStatus::Invalid { problem } => panic!("expected valid, got {problem:?}"),
        }
        let plain = serde_json::to_value(PartnerGrant {
            renewal: None,
            ..grant
        })
        .expect("serializes");
        assert!(plain.get("renewal").is_none(), "{plain}");
    }

    #[test]
    fn a_seat_lease_is_not_a_partner_grant() {
        let (license_token, sub_seed) = test_license_and_sub_seed();
        let now = 1_000_000;
        let lease = SeatLease {
            org: "acme".into(),
            seat_id: "seat-1".into(),
            sub: "someone".into(),
            features: vec![],
            iat: now,
            nbf: 0,
            exp: now + 3600,
        };
        let token = mint_seat_lease(&sub_seed, &lease).expect("mints");
        assert!(
            matches!(
                check_partner_grant_against(&token, &license_token, now, TEST_ROOTS),
                PartnerStatus::Invalid { .. }
            ),
            "a seat lease, signed by the same sub-key, must not verify as a partner grant"
        );
    }

    #[test]
    fn a_partner_grant_is_not_a_seat_lease() {
        let (license_token, sub_seed) = test_license_and_sub_seed();
        let now = 1_000_000;
        let grant = PartnerGrant {
            typ: PARTNER_GRANT_TYP.into(),
            org: "acme".into(),
            partner: "Klik".into(),
            allowed_models: vec!["local/qwen".into()],
            rate_per_min: 0,
            iat: now,
            nbf: 0,
            exp: now + 3600,
            renewal: None,
        };
        let token = mint_partner_grant(&sub_seed, &grant).expect("mints");
        assert!(
            matches!(
                check_seat_against(&license_token, &token, now, 0, TEST_ROOTS),
                SeatStatus::Invalid { .. }
            ),
            "a partner grant, signed by the same sub-key, must not verify as a seat lease"
        );
    }

    fn roster_lease(exp: i64) -> SeatLease {
        SeatLease {
            org: "my-server".into(),
            seat_id: "device-1".into(),
            sub: "duncan".into(),
            features: vec![],
            iat: 100,
            nbf: 0,
            exp,
        }
    }

    #[test]
    fn a_roster_lease_verifies_against_the_server_device_key_with_no_license() {
        let device_seed = seed_hex(7);
        let device_pub = public_key_hex_for_seed(&device_seed).expect("device pubkey");
        let token = mint_seat_lease(&device_seed, &roster_lease(5_000)).expect("mints");
        match check_roster_seat(token, device_pub, 1_000, 0) {
            RosterStatus::Valid { seat } => {
                assert_eq!(seat.lease.sub, "duncan");
                assert!(!seat.within_grace);
            }
            other => panic!("expected a valid roster seat, got {other:?}"),
        }
    }

    #[test]
    fn a_roster_lease_from_another_server_is_rejected() {
        let device_seed = seed_hex(7);
        let other_pub = public_key_hex_for_seed(&seed_hex(8)).expect("other pubkey");
        let token = mint_seat_lease(&device_seed, &roster_lease(5_000)).expect("mints");
        assert!(matches!(
            check_roster_seat(token, other_pub, 1_000, 0),
            RosterStatus::Invalid {
                problem: SeatProblem::LeaseSignatureRejected
            }
        ));
    }

    #[test]
    fn a_roster_lease_is_valid_within_grace_and_invalid_past_it() {
        let device_seed = seed_hex(7);
        let device_pub = public_key_hex_for_seed(&device_seed).expect("device pubkey");
        let token = mint_seat_lease(&device_seed, &roster_lease(5_000)).expect("mints");
        match check_roster_seat(token.clone(), device_pub.clone(), 5_000 + 1, 0) {
            RosterStatus::Valid { seat } => assert!(seat.within_grace),
            other => panic!("within grace should be valid, got {other:?}"),
        }
        assert!(matches!(
            check_roster_seat(token, device_pub, 5_000 + LEASE_GRACE_SECONDS + 1, 0),
            RosterStatus::Invalid {
                problem: SeatProblem::LeaseExpired { .. }
            }
        ));
    }

    #[test]
    fn a_roster_check_refuses_a_clock_that_went_backwards() {
        let device_seed = seed_hex(7);
        let device_pub = public_key_hex_for_seed(&device_seed).expect("device pubkey");
        let token = mint_seat_lease(&device_seed, &roster_lease(5_000)).expect("mints");
        assert!(matches!(
            check_roster_seat(
                token,
                device_pub,
                1_000,
                1_000 + 2 * SEAT_CLOCK_TOLERANCE_SECONDS
            ),
            RosterStatus::Invalid {
                problem: SeatProblem::ClockWentBackwards { .. }
            }
        ));
    }
}
