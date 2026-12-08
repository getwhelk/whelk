use std::path::PathBuf;
use std::sync::Mutex;

use crate::lock::LockRecover;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use whelk_core::seat::{
    mint_seat_lease, verify_org_license, verify_org_license_against, OrgLicense, SeatLease,
    SeatProblem,
};

pub const LEASE_TTL_SECONDS: i64 = 30 * 24 * 60 * 60;
const ROSTER_ORG: &str = "self";
pub const MAX_PARTNER_GRANT_SECONDS: i64 = 30 * 24 * 60 * 60;

#[derive(Debug)]
pub enum LicensingError {
    License(SeatProblem),
    UnknownInvite,
    SubjectTaken,
    NotOnRoster,
    SeatLapsed,
    DeviceKey(String),
    Storage(String),
}

impl std::fmt::Display for LicensingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::License(problem) => write!(
                f,
                "the license is not valid: {}",
                license_problem_sentence(problem)
            ),
            Self::UnknownInvite => write!(f, "that invite is not open on this server."),
            Self::SubjectTaken => write!(
                f,
                "that subject already holds a seat on this server. A seat is one subject: renew \
                 the seat it has, or have the operator remove it first."
            ),
            Self::NotOnRoster => write!(f, "that seat is no longer on the roster."),
            Self::SeatLapsed => write!(
                f,
                "that seat's lease has lapsed in full, so it cannot be renewed. The operator removes \
                 the seat from the roster, then sends a fresh invite."
            ),
            Self::DeviceKey(why) => write!(
                f,
                "the device signing key could not be read or written ({why}). \
                 The server signs a roster lease and a device-local partner grant with this key, \
                 so neither can be minted until the key file can be reached."
            ),
            Self::Storage(why) => write!(f, "the roster could not be saved: {why}"),
        }
    }
}

impl std::error::Error for LicensingError {}

pub(crate) fn license_problem_sentence(problem: &SeatProblem) -> String {
    match problem {
        SeatProblem::Malformed => "the text is not a license token. Check that you pasted the whole license.".to_string(),
        SeatProblem::NoRootKeyInBuild => {
            "this build pins no license root key, so it cannot check a license. Install a release build of Whelk Server.".to_string()
        }
        SeatProblem::UnknownRootKey { kid } => {
            format!("the license names the root key {kid:?}, which this build does not pin. Update Whelk Server.")
        }
        SeatProblem::LicenseSignatureRejected => {
            "the signature of the license does not match its root key. Check that you pasted the whole license.".to_string()
        }
        SeatProblem::LeaseSignatureRejected => {
            "the signature of the seat lease does not match the license. Accept a new invite.".to_string()
        }
        SeatProblem::LicenseExpired { at } => {
            format!("the license expired at {at} seconds since 1970. Activate a current license.")
        }
        SeatProblem::LicenseNotYetValid { at } => {
            format!("the license is valid only from {at} seconds since 1970. Check the clock of this machine.")
        }
        SeatProblem::LeaseExpired { at } => {
            format!("the seat lease expired at {at} seconds since 1970. Renew the seat.")
        }
        SeatProblem::LeaseNotYetValid { at } => {
            format!("the seat lease is valid only from {at} seconds since 1970. Check the clock of this machine.")
        }
        SeatProblem::LeaseFromAnotherOrg {
            license_org,
            lease_org,
        } => format!(
            "the seat lease names the org {lease_org:?}, but the license names {license_org:?}. Accept an invite from this server."
        ),
        SeatProblem::ClockWentBackwards { highest_seen } => format!(
            "the clock of this machine is earlier than {highest_seen} seconds since 1970, a time this server already saw. Set the clock of this machine to the correct time."
        ),
    }
}

#[derive(Debug)]
pub enum PartnerRefusal {
    Expired { at: i64 },
    Revoked,
    Superseded,
    NotRenewable,
    Unknown,
    Storage(String),
}

impl PartnerRefusal {
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Expired { .. } => "expired",
            Self::Revoked => "revoked",
            Self::Superseded => "superseded",
            Self::NotRenewable => "not_renewable",
            Self::Unknown => "unknown",
            Self::Storage(_) => "storage",
        }
    }
}

impl std::fmt::Display for PartnerRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Expired { at } => write!(
                f,
                "this partner grant expired at {at} (unix seconds). A grant renews only before it \
                 expires, so ask the operator for a new one."
            ),
            Self::Revoked => write!(
                f,
                "the operator revoked this partner grant. Ask the operator for a new one."
            ),
            Self::Superseded => write!(
                f,
                "this partner grant was already renewed, so it no longer works. Use the grant \
                 the last renewal returned."
            ),
            Self::NotRenewable => write!(
                f,
                "this partner grant was not issued as renewable. Ask the operator for a \
                 renewable grant, or for a new grant before this one expires."
            ),
            Self::Unknown => write!(
                f,
                "this server did not issue this partner grant. Check that the grant and the \
                 server address belong together."
            ),
            Self::Storage(why) => write!(
                f,
                "the renewal could not be saved ({why}), so the old grant still works. Try again."
            ),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartnerChain {
    pub id: String,
    pub partner: String,
    pub allowed_models: Vec<String>,
    pub lifetime_seconds: i64,
    pub generation: u64,
    pub exp: i64,
    #[serde(default)]
    pub revoked_at: Option<i64>,
}

fn chain_is_live(chain: &PartnerChain, now: i64) -> bool {
    now <= chain.exp + whelk_core::seat::PARTNER_GRACE_SECONDS
}

#[derive(Debug, Clone)]
pub struct MintedGrant {
    pub grant: String,
    pub expires_at: i64,
    pub renewable_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Member {
    pub seat_id: String,
    pub sub: String,
    pub added_at: i64,
    #[serde(default)]
    pub lease_exp: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Invite {
    pub code: String,
    pub created_at: i64,
    pub redeemed_by: Option<String>,
    /// The one subject this invite may be redeemed as, when the operator
    /// named one (RD-845). Absent on an open invite, and on every invite
    /// minted before the field existed.
    #[serde(default)]
    pub for_sub: Option<String>,
}

pub const INVITE_TTL_SECONDS: i64 = 7 * 24 * 60 * 60;

fn invite_is_live(invite: &Invite, now: i64) -> bool {
    invite.redeemed_by.is_some() || now - invite.created_at < INVITE_TTL_SECONDS
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct LicenseState {
    #[serde(default)]
    license: Option<String>,
    #[serde(default)]
    roster: Vec<Member>,
    #[serde(default)]
    invites: Vec<Invite>,
    #[serde(default)]
    pull_token: Option<String>,
    #[serde(default)]
    partner_chains: Vec<PartnerChain>,
}

pub struct Licensing {
    path: PathBuf,
    device_key_path: PathBuf,
    roots: Option<Vec<(String, String)>>,
    state: Mutex<LicenseState>,
    device_seed: Mutex<Option<String>>,
}

fn device_key_path_for(path: &std::path::Path) -> PathBuf {
    path.with_extension("device-key")
}

impl Licensing {
    pub fn open(path: PathBuf) -> Self {
        let state = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
                panic!(
                    "licensing state at {} exists but could not be parsed ({error}). \
                     Refusing to start so the roster is not overwritten. \
                     Fix the file or move it aside.",
                    path.display()
                )
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => LicenseState::default(),
            Err(error) => panic!(
                "licensing state at {} could not be read ({error}). \
                 Refusing to start so the roster is not overwritten.",
                path.display()
            ),
        };
        let device_key_path = device_key_path_for(&path);
        Self {
            path,
            device_key_path,
            roots: None,
            state: Mutex::new(state),
            device_seed: Mutex::new(None),
        }
    }

    #[cfg(feature = "test-roots")]
    pub fn open_with_roots(path: PathBuf, roots: Vec<(String, String)>) -> Self {
        Self {
            roots: Some(roots),
            ..Self::open(path)
        }
    }

    fn verify(&self, token: &str, now: i64) -> Result<OrgLicense, SeatProblem> {
        match &self.roots {
            None => verify_org_license(token, now),
            Some(roots) => {
                let borrowed: Vec<(&str, &str)> = roots
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                verify_org_license_against(token, now, &borrowed)
            }
        }
    }

    pub fn store_license(
        &self,
        license_token: &str,
        pull_token: Option<String>,
        now: i64,
    ) -> Result<(), LicensingError> {
        self.verify(license_token, now)
            .map_err(LicensingError::License)?;
        let mut state = self.state.lock_recover();
        state.license = Some(license_token.trim().to_string());
        if let Some(pull_token) = pull_token {
            let pull_token = pull_token.trim().to_string();
            state.pull_token = (!pull_token.is_empty()).then_some(pull_token);
        }
        self.persist(&state)?;
        Ok(())
    }

    pub fn create_invite(&self, now: i64) -> Result<String, LicensingError> {
        self.create_invite_for(now, None)
    }

    /// An invite, open to whoever holds the code, or bound to one subject
    /// when `for_sub` names it (RD-845).
    pub fn create_invite_for(
        &self,
        now: i64,
        for_sub: Option<&str>,
    ) -> Result<String, LicensingError> {
        self.device_signing_seed()?;
        let mut state = self.state.lock_recover();
        state.invites.retain(|invite| invite_is_live(invite, now));
        let code = random_hex(16).map_err(LicensingError::Storage)?;
        state.invites.push(Invite {
            code: code.clone(),
            created_at: now,
            redeemed_by: None,
            for_sub: for_sub.map(str::to_string),
        });
        self.persist(&state)?;
        Ok(code)
    }

    pub fn accept_invite(&self, code: &str, sub: &str, now: i64) -> Result<String, LicensingError> {
        let seed = self.device_signing_seed()?;
        let mut state = self.state.lock_recover();
        let Some(index) = state.invites.iter().position(|invite| {
            invite.redeemed_by.is_none()
                && now - invite.created_at < INVITE_TTL_SECONDS
                && crate::http::constant_time_eq(invite.code.as_bytes(), code.as_bytes())
        }) else {
            return Err(LicensingError::UnknownInvite);
        };
        // The subject is bound two ways (RD-845): an invite minted for one
        // subject is that subject's alone, and a subject on the roster holds
        // its seat, so a second holder of an open code cannot mint a lease
        // that reaches the first one's sessions.
        if state.invites[index]
            .for_sub
            .as_deref()
            .is_some_and(|expected| expected != sub)
        {
            return Err(LicensingError::UnknownInvite);
        }
        if state.roster.iter().any(|member| member.sub == sub) {
            return Err(LicensingError::SubjectTaken);
        }
        let seat_id = random_hex(8).map_err(LicensingError::Storage)?;
        let lease = mint_lease(&seed, ROSTER_ORG, &seat_id, sub, now)?;
        state.invites[index].redeemed_by = Some(sub.to_string());
        state.roster.push(Member {
            seat_id,
            sub: sub.to_string(),
            added_at: now,
            lease_exp: now + LEASE_TTL_SECONDS,
        });
        self.persist(&state)?;
        Ok(lease)
    }

    pub fn renew(&self, sub: &str, now: i64) -> Result<String, LicensingError> {
        let seed = self.device_signing_seed()?;
        let mut state = self.state.lock_recover();
        let member = state
            .roster
            .iter_mut()
            .find(|member| member.sub == sub)
            .ok_or(LicensingError::NotOnRoster)?;
        if member.lease_exp > 0 && now > member.lease_exp + whelk_core::seat::LEASE_GRACE_SECONDS {
            return Err(LicensingError::SeatLapsed);
        }
        let seat_id = member.seat_id.clone();
        let lease = mint_lease(&seed, ROSTER_ORG, &seat_id, sub, now)?;
        member.lease_exp = now + LEASE_TTL_SECONDS;
        self.persist(&state)?;
        Ok(lease)
    }

    pub fn mint_partner_grant(
        &self,
        partner: &str,
        allowed_models: Vec<String>,
        rate_per_min: u32,
        expires_seconds: i64,
        renewable: bool,
        now: i64,
    ) -> Result<MintedGrant, LicensingError> {
        let expires_seconds = expires_seconds.min(MAX_PARTNER_GRANT_SECONDS);
        let (seed, org) = self.partner_signing_key()?;
        let exp = now.saturating_add(expires_seconds);
        let renewal = if renewable {
            Some(whelk_core::seat::GrantRenewal {
                chain: random_hex(16).map_err(LicensingError::Storage)?,
                generation: 0,
            })
        } else {
            None
        };
        let grant = sign_partner_grant(
            &seed,
            whelk_core::seat::PartnerGrant {
                typ: whelk_core::seat::PARTNER_GRANT_TYP.to_string(),
                org,
                partner: partner.to_string(),
                allowed_models: allowed_models.clone(),
                rate_per_min,
                iat: now,
                nbf: 0,
                exp,
                renewal: renewal.clone(),
            },
        )?;
        if let Some(renewal) = &renewal {
            let mut state = self.state.lock_recover();
            state
                .partner_chains
                .retain(|chain| chain_is_live(chain, now));
            state.partner_chains.push(PartnerChain {
                id: renewal.chain.clone(),
                partner: partner.to_string(),
                allowed_models,
                lifetime_seconds: expires_seconds,
                generation: 0,
                exp,
                revoked_at: None,
            });
            self.persist(&state)?;
        }
        Ok(MintedGrant {
            grant,
            expires_at: exp,
            renewable_id: renewal.map(|renewal| renewal.chain),
        })
    }

    pub fn renew_partner_grant(
        &self,
        grant_token: &str,
        now: i64,
    ) -> Result<MintedGrant, PartnerRefusal> {
        let scope = self.verified_partner_scope(grant_token, now)?;
        let renewal = scope.renewal.ok_or(PartnerRefusal::NotRenewable)?;
        let (seed, org) = self
            .partner_signing_key()
            .map_err(|error| PartnerRefusal::Storage(error.to_string()))?;
        let mut state = self.state.lock_recover();
        let index = state
            .partner_chains
            .iter()
            .position(|chain| chain.id == renewal.chain)
            .ok_or(PartnerRefusal::Unknown)?;
        let chain = state.partner_chains[index].clone();
        if let Some(refusal) = chain_refusal(&chain, &renewal) {
            return Err(refusal);
        }
        let next = whelk_core::seat::GrantRenewal {
            chain: chain.id.clone(),
            generation: chain.generation + 1,
        };
        let exp = now.saturating_add(chain.lifetime_seconds.min(MAX_PARTNER_GRANT_SECONDS));
        let grant = sign_partner_grant(
            &seed,
            whelk_core::seat::PartnerGrant {
                typ: whelk_core::seat::PARTNER_GRANT_TYP.to_string(),
                org,
                partner: scope.partner,
                allowed_models: scope.allowed_models,
                rate_per_min: scope.rate_per_min,
                iat: now,
                nbf: 0,
                exp,
                renewal: Some(next.clone()),
            },
        )
        .map_err(|error| PartnerRefusal::Storage(error.to_string()))?;
        state.partner_chains[index].generation = next.generation;
        state.partner_chains[index].exp = exp;
        if let Err(error) = self.persist(&state) {
            state.partner_chains[index] = chain;
            return Err(PartnerRefusal::Storage(error.to_string()));
        }
        Ok(MintedGrant {
            grant,
            expires_at: exp,
            renewable_id: Some(next.chain),
        })
    }

    pub fn renewable_partner_grants(&self, now: i64) -> Vec<PartnerChain> {
        self.state
            .lock_recover()
            .partner_chains
            .iter()
            .filter(|chain| chain.revoked_at.is_none() && chain_is_live(chain, now))
            .cloned()
            .collect()
    }

    pub fn revoke_partner_grant(&self, id: &str, now: i64) -> Result<bool, LicensingError> {
        let mut state = self.state.lock_recover();
        let Some(chain) = state
            .partner_chains
            .iter_mut()
            .find(|chain| chain.id == id && chain.revoked_at.is_none())
        else {
            return Ok(false);
        };
        chain.revoked_at = Some(now);
        self.persist(&state)?;
        Ok(true)
    }

    fn partner_signing_key(&self) -> Result<(String, String), LicensingError> {
        Ok((self.device_signing_seed()?, "self".to_string()))
    }

    fn device_signing_seed(&self) -> Result<String, LicensingError> {
        let mut cache = self.device_seed.lock_recover();
        if let Some(seed) = cache.as_ref() {
            return Ok(seed.clone());
        }
        match std::fs::read_to_string(&self.device_key_path) {
            Ok(seed) => {
                let seed = seed.trim().to_string();
                *cache = Some(seed.clone());
                Ok(seed)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let seed = random_hex(32).map_err(LicensingError::Storage)?;
                write_private(&self.device_key_path, &seed)
                    .map_err(|why| LicensingError::DeviceKey(why.to_string()))?;
                *cache = Some(seed.clone());
                Ok(seed)
            }
            Err(error) => Err(LicensingError::DeviceKey(error.to_string())),
        }
    }

    pub fn ensure_device_public_key(&self) -> Option<String> {
        let seed = self.device_signing_seed().ok()?;
        whelk_core::seat::public_key_hex_for_seed(&seed)
    }

    pub fn device_public_key(&self) -> Option<String> {
        let mut cache = self.device_seed.lock_recover();
        if let Some(seed) = cache.as_ref() {
            return whelk_core::seat::public_key_hex_for_seed(seed);
        }
        let seed = std::fs::read_to_string(&self.device_key_path)
            .ok()
            .map(|raw| raw.trim().to_string())?;
        *cache = Some(seed.clone());
        whelk_core::seat::public_key_hex_for_seed(&seed)
    }

    pub fn check_partner_grant(
        &self,
        grant_token: &str,
        now: i64,
    ) -> Result<whelk_core::seat::PartnerScope, PartnerRefusal> {
        let scope = self.verified_partner_scope(grant_token, now)?;
        if let Some(renewal) = &scope.renewal {
            let state = self.state.lock_recover();
            let chain = state
                .partner_chains
                .iter()
                .find(|chain| chain.id == renewal.chain)
                .ok_or(PartnerRefusal::Unknown)?;
            if let Some(refusal) = chain_refusal(chain, renewal) {
                return Err(refusal);
            }
        }
        Ok(scope)
    }

    fn verified_partner_scope(
        &self,
        grant_token: &str,
        now: i64,
    ) -> Result<whelk_core::seat::PartnerScope, PartnerRefusal> {
        let mut org_result = None;
        if let Some(license_token) = self.license_token() {
            let status = match &self.roots {
                None => whelk_core::seat::check_partner_grant(
                    grant_token.to_string(),
                    license_token,
                    now,
                ),
                Some(roots) => {
                    let borrowed: Vec<(&str, &str)> = roots
                        .iter()
                        .map(|(k, v)| (k.as_str(), v.as_str()))
                        .collect();
                    whelk_core::seat::check_partner_grant_against(
                        grant_token,
                        &license_token,
                        now,
                        &borrowed,
                    )
                }
            };
            if let whelk_core::seat::PartnerStatus::Valid { scope } = status {
                return Ok(scope);
            }
            org_result = Some(status);
        }
        let device_status = self.device_public_key().map(|device_public_key| {
            whelk_core::seat::check_partner_grant_by_key(grant_token, &device_public_key, now)
        });
        if let Some(whelk_core::seat::PartnerStatus::Valid { scope }) = device_status {
            return Ok(scope);
        }
        let expired = [org_result, device_status]
            .into_iter()
            .flatten()
            .find_map(|status| match status {
                whelk_core::seat::PartnerStatus::Invalid {
                    problem: SeatProblem::LeaseExpired { at },
                } => Some(at),
                _ => None,
            });
        Err(expired.map_or(PartnerRefusal::Unknown, |at| PartnerRefusal::Expired { at }))
    }

    pub fn seat_subject(&self, lease_token: &str, now: i64) -> Option<String> {
        let device_public_key = self.device_public_key()?;
        match whelk_core::seat::check_roster_seat(
            lease_token.to_string(),
            device_public_key,
            now,
            0,
        ) {
            whelk_core::seat::RosterStatus::Valid { seat } => Some(seat.lease.sub),
            whelk_core::seat::RosterStatus::Invalid { .. } => None,
        }
    }

    pub fn remove(&self, sub: &str) -> Result<bool, LicensingError> {
        let mut state = self.state.lock_recover();
        let before = state.roster.len();
        state.roster.retain(|member| member.sub != sub);
        let removed = state.roster.len() != before;
        if removed {
            self.persist(&state)?;
        }
        Ok(removed)
    }

    pub fn roster(&self) -> Vec<Member> {
        self.state.lock_recover().roster.clone()
    }

    pub fn license_token(&self) -> Option<String> {
        self.state.lock_recover().license.clone()
    }

    pub fn pull_token(&self) -> Option<String> {
        self.state.lock_recover().pull_token.clone()
    }

    fn persist(&self, state: &LicenseState) -> Result<(), LicensingError> {
        let text = serde_json::to_string_pretty(state)
            .map_err(|e| LicensingError::Storage(e.to_string()))?;
        write_private(&self.path, &text).map_err(|e| LicensingError::Storage(e.to_string()))
    }

    #[cfg(test)]
    pub(crate) fn for_test(roots: Vec<(String, String)>) -> (Self, PathBuf) {
        let dir = std::env::temp_dir();
        let name = format!("whelk-server-licensing-{}.json", random_hex(8).unwrap());
        let path = dir.join(name);
        let _ = std::fs::remove_file(&path);
        let device_key_path = device_key_path_for(&path);
        let _ = std::fs::remove_file(&device_key_path);
        let licensing = Self {
            path: path.clone(),
            device_key_path,
            roots: Some(roots),
            state: Mutex::new(LicenseState::default()),
            device_seed: Mutex::new(None),
        };
        (licensing, path)
    }
}

pub fn newer_license<F>(current: Option<&str>, fetched: &str, now: i64, verify: F) -> Option<String>
where
    F: Fn(&str, i64) -> bool,
{
    let fetched = fetched.trim();
    if fetched.is_empty() {
        return None;
    }
    if current.map(str::trim) == Some(fetched) {
        return None;
    }
    if !verify(fetched, now) {
        return None;
    }
    Some(fetched.to_string())
}

fn chain_refusal(
    chain: &PartnerChain,
    renewal: &whelk_core::seat::GrantRenewal,
) -> Option<PartnerRefusal> {
    if chain.revoked_at.is_some() {
        Some(PartnerRefusal::Revoked)
    } else if chain.generation != renewal.generation {
        Some(PartnerRefusal::Superseded)
    } else {
        None
    }
}

fn sign_partner_grant(
    seed: &str,
    grant: whelk_core::seat::PartnerGrant,
) -> Result<String, LicensingError> {
    whelk_core::seat::mint_partner_grant(seed, &grant).ok_or_else(|| {
        LicensingError::Storage("the signing key could not sign a partner grant".to_string())
    })
}

fn mint_lease(
    seed: &str,
    org: &str,
    seat_id: &str,
    sub: &str,
    now: i64,
) -> Result<String, LicensingError> {
    let lease = SeatLease {
        org: org.to_string(),
        seat_id: seat_id.to_string(),
        sub: sub.to_string(),
        features: vec![],
        iat: now,
        nbf: 0,
        exp: now + LEASE_TTL_SECONDS,
    };
    mint_seat_lease(seed, &lease).ok_or_else(|| {
        LicensingError::Storage("the device key could not sign a roster lease".to_string())
    })
}

fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buffer = vec![0u8; bytes];
    SystemRandom::new()
        .fill(&mut buffer)
        .map_err(|_| "the system random source failed".to_string())?;
    Ok(buffer.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn state_path() -> PathBuf {
    if let Ok(explicit) = std::env::var("WHELK_LICENSING_PATH") {
        return PathBuf::from(explicit);
    }
    std::env::var("HOME")
        .map(|home| PathBuf::from(home).join(".config/whelk/licensing.json"))
        .unwrap_or_else(|_| PathBuf::from("licensing.json"))
}

pub(crate) fn write_private(path: &PathBuf, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("tmp");
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(text.as_bytes())?;
    }
    #[cfg(not(unix))]
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::seat::{mint_org_license, public_key_hex_for_seed, LEASE_GRACE_SECONDS};

    fn seed_hex(seed: u8) -> String {
        (0..32).map(|_| format!("{seed:02x}")).collect()
    }

    fn a_license(seats: u32, exp: i64) -> (String, String) {
        let root = seed_hex(1);
        let root_public = public_key_hex_for_seed(&root).unwrap();
        let sub_public = public_key_hex_for_seed(&seed_hex(2)).unwrap();
        let token = mint_org_license(
            &root,
            &OrgLicense {
                org: "t_acme".into(),
                tier: "enterprise".into(),
                seats,
                features: vec!["enterprise".into()],
                sub_key: sub_public,
                iat: 100,
                nbf: 0,
                exp,
                kid: String::new(),
            },
        )
        .unwrap();
        (token, root_public)
    }

    #[test]
    fn a_refused_license_reads_as_a_sentence_with_an_action() {
        let text =
            LicensingError::License(SeatProblem::LicenseExpired { at: 1_700_000_000 }).to_string();
        assert_eq!(
            text,
            "the license is not valid: the license expired at 1700000000 seconds since 1970. Activate a current license."
        );
        let malformed = LicensingError::License(SeatProblem::Malformed).to_string();
        assert!(!malformed.contains("Malformed"), "{malformed}");
        assert!(malformed.ends_with("Check that you pasted the whole license."));
    }

    #[test]
    fn no_licensing_sentence_names_a_team_tier() {
        let errors = [
            LicensingError::License(SeatProblem::Malformed),
            LicensingError::UnknownInvite,
            LicensingError::SubjectTaken,
            LicensingError::NotOnRoster,
            LicensingError::SeatLapsed,
            LicensingError::DeviceKey("denied".into()),
        ];
        for error in errors {
            let text = error.to_string();
            assert!(!text.to_lowercase().contains("team"), "{text}");
        }
    }

    #[test]
    fn renewal_lives_to_the_grace_edge_and_is_refused_one_second_past_it() {
        let (lic, path) = Licensing::for_test(vec![]);
        let edge = lic.create_invite(1_000).unwrap();
        lic.accept_invite(&edge, "duncan", 1_000).unwrap();
        let lease_exp = 1_000 + LEASE_TTL_SECONDS;

        match lic.renew("duncan", lease_exp + LEASE_GRACE_SECONDS + 1) {
            Err(LicensingError::SeatLapsed) => {}
            other => panic!("a seat one second past its grace edge renewed: {other:?}"),
        }
        assert!(
            lic.renew("duncan", lease_exp + LEASE_GRACE_SECONDS).is_ok(),
            "a seat at the last instant of its grace window still renews"
        );

        let extend = lic.create_invite(1_000).unwrap();
        lic.accept_invite(&extend, "ana", 1_000).unwrap();
        assert!(
            lic.renew("ana", lease_exp + 1).is_ok(),
            "a renewal inside grace extends the lease"
        );
        assert!(
            lic.renew("ana", lease_exp + LEASE_GRACE_SECONDS + 5)
                .is_ok(),
            "the extension carried the lease past the original grace window"
        );
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn store_license_keeps_the_free_roster_and_reads_the_pull_token_back() {
        let (token, root_public) = a_license(2, 2_000_000_000);
        let (lic, path) = Licensing::for_test(vec![(String::new(), root_public)]);
        let code = lic.create_invite(1_000).unwrap();
        lic.accept_invite(&code, "duncan", 1_000).unwrap();
        assert!(lic.pull_token().is_none());
        lic.store_license(&token, Some("pull-abc".into()), 1_000)
            .expect("a valid signed license blob stores for the module-load gate");
        assert_eq!(lic.license_token().as_deref(), Some(token.as_str()));
        assert_eq!(lic.pull_token().as_deref(), Some("pull-abc"));
        assert_eq!(
            lic.roster().len(),
            1,
            "storing the license blob does not touch the free roster"
        );
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_free_roster_seat_mints_a_lease_that_verifies_against_the_server_device_key() {
        let (lic, path) = Licensing::for_test(vec![]);
        let code = lic.create_invite(1_000).unwrap();
        let lease = lic.accept_invite(&code, "duncan", 1_000).unwrap();

        let device_public = lic
            .device_public_key()
            .expect("the server minted its device key on the first invite");
        match whelk_core::seat::check_roster_seat(lease, device_public, 1_100, 0) {
            whelk_core::seat::RosterStatus::Valid { seat } => {
                assert_eq!(seat.lease.sub, "duncan");
                assert!(!seat.within_grace);
            }
            other => panic!("the free roster seat must verify, got {other:?}"),
        }
        assert!(
            lic.seat_subject(
                &lic.accept_invite(&lic.create_invite(1_000).unwrap(), "ana", 1_000)
                    .unwrap(),
                1_100
            )
            .as_deref()
                == Some("ana"),
            "the server resolves a roster lease it signed, with no license"
        );
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_subject_is_one_seat_and_a_named_invite_is_that_subjects() {
        let (lic, path) = Licensing::for_test(vec![]);
        let open = lic.create_invite(1_000).unwrap();
        lic.accept_invite(&open, "alice", 1_000).unwrap();

        let second = lic.create_invite(1_000).unwrap();
        assert!(
            matches!(
                lic.accept_invite(&second, "alice", 1_000),
                Err(LicensingError::SubjectTaken)
            ),
            "an open invite cannot claim a subject already on the roster (RD-845)"
        );
        lic.accept_invite(&second, "bob", 1_000)
            .expect("the same invite is still open to another subject");

        let named = lic.create_invite_for(1_000, Some("carol")).unwrap();
        assert!(
            matches!(
                lic.accept_invite(&named, "dave", 1_000),
                Err(LicensingError::UnknownInvite)
            ),
            "an invite minted for carol refuses dave, with the one sentence every refusal gets"
        );
        lic.accept_invite(&named, "carol", 1_000)
            .expect("carol's invite is carol's");
        assert_eq!(lic.roster().len(), 3);
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn the_free_roster_has_no_seat_cap() {
        let (lic, path) = Licensing::for_test(vec![]);
        for who in ["a", "b", "c", "d", "e"] {
            let code = lic
                .create_invite(1_000)
                .expect("the free roster always invites");
            lic.accept_invite(&code, who, 1_000)
                .expect("every device joins");
        }
        assert_eq!(lic.roster().len(), 5);
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn an_invite_past_its_ttl_cannot_be_redeemed() {
        let (lic, path) = Licensing::for_test(vec![]);
        let code = lic.create_invite(1_000).unwrap();
        let expired = 1_000 + INVITE_TTL_SECONDS + 1;
        assert!(
            matches!(
                lic.accept_invite(&code, "duncan", expired),
                Err(LicensingError::UnknownInvite)
            ),
            "an invite older than its TTL must not redeem"
        );
        let fresh = lic.create_invite(expired).unwrap();
        lic.accept_invite(&fresh, "duncan", expired).unwrap();
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn removal_from_the_roster_stops_renewal() {
        let (lic, path) = Licensing::for_test(vec![]);
        let code = lic.create_invite(1_000).unwrap();
        lic.accept_invite(&code, "duncan", 1_000).unwrap();
        assert!(lic.renew("duncan", 2_000).is_ok());
        assert!(lic.remove("duncan").unwrap());
        assert!(matches!(
            lic.renew("duncan", 3_000),
            Err(LicensingError::NotOnRoster)
        ));
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_fetched_license_that_verifies_and_differs_is_the_one_to_take() {
        let taken = newer_license(Some("old"), "fresh", 1_000, |_, _| true);
        assert_eq!(taken.as_deref(), Some("fresh"));
    }

    #[test]
    fn a_fetched_license_that_does_not_verify_is_refused() {
        assert_eq!(
            newer_license(Some("old"), "fresh", 1_000, |_, _| false),
            None
        );
    }

    #[test]
    fn a_fetched_license_that_is_the_current_one_is_not_taken() {
        assert_eq!(
            newer_license(Some("same"), " same ", 1_000, |_, _| true),
            None
        );
        assert_eq!(newer_license(None, "", 1_000, |_, _| true), None);
    }

    #[test]
    fn a_self_run_server_signs_a_partner_grant_with_a_device_key() {
        let (lic, path) = Licensing::for_test(vec![]);
        let now = 1_000_000;
        let grant = lic
            .mint_partner_grant("Klik", vec!["m".into()], 0, 3600, false, now)
            .expect("a server with no org license issues a device-local partner grant")
            .grant;
        assert!(
            lic.device_public_key().is_some(),
            "the device key was minted on first grant"
        );
        let scope = lic
            .check_partner_grant(&grant, now)
            .expect("the device grant verifies on the server that minted it");
        assert_eq!(scope.partner, "Klik");
        assert_eq!(scope.allowed_models, vec!["m".to_string()]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_device_grant_does_not_verify_on_another_server() {
        let (a, path_a) = Licensing::for_test(vec![]);
        let (b, path_b) = Licensing::for_test(vec![]);
        let now = 1_000_000;
        let grant = a
            .mint_partner_grant("Klik", vec![], 0, 3600, false, now)
            .expect("a mints")
            .grant;
        assert!(
            matches!(
                b.check_partner_grant(&grant, now),
                Err(PartnerRefusal::Unknown)
            ),
            "a server that never minted a grant holds no device key and cannot validate one"
        );
        let _ = b
            .mint_partner_grant("Other", vec![], 0, 3600, false, now)
            .expect("b mints its own");
        assert!(
            matches!(
                b.check_partner_grant(&grant, now),
                Err(PartnerRefusal::Unknown)
            ),
            "a grant signed by another server's device key must be rejected"
        );
        let _ = std::fs::remove_file(path_a);
        let _ = std::fs::remove_file(path_b);
    }

    #[test]
    fn a_device_grant_still_verifies_after_the_server_stores_a_license() {
        let (token, _root) = a_license(5, 2_000_000_000);
        let (lic, path) = Licensing::for_test(vec![(String::new(), {
            let root = seed_hex(1);
            public_key_hex_for_seed(&root).unwrap()
        })]);
        let now = 1_000_000;
        let device_grant = lic
            .mint_partner_grant("Klik", vec![], 0, 3600, false, now)
            .expect("a self-run server issues a device grant")
            .grant;

        lic.store_license(&token, None, now)
            .expect("stores the blob");

        assert!(
            lic.check_partner_grant(&device_grant, now).is_ok(),
            "a device-local grant keeps verifying after the license blob lands for the gate"
        );
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    fn renewable(lic: &Licensing, now: i64) -> MintedGrant {
        lic.mint_partner_grant("Klik", vec!["local/qwen".into()], 30, 3600, true, now)
            .expect("mints a renewable grant")
    }

    #[test]
    fn a_renewal_keeps_the_scope_and_refuses_the_old_grant() {
        let (lic, path) = Licensing::for_test(vec![]);
        let first = renewable(&lic, 1_000);
        assert!(first.renewable_id.is_some());
        let renewed = lic
            .renew_partner_grant(&first.grant, 2_000)
            .expect("a live renewable grant renews");
        assert_eq!(renewed.expires_at, 2_000 + 3600);
        let scope = lic
            .check_partner_grant(&renewed.grant, 2_000)
            .expect("the new grant works");
        assert_eq!(scope.partner, "Klik");
        assert_eq!(scope.allowed_models, vec!["local/qwen".to_string()]);
        assert_eq!(scope.rate_per_min, 30);
        assert!(matches!(
            lic.check_partner_grant(&first.grant, 2_000),
            Err(PartnerRefusal::Superseded)
        ));
        assert!(matches!(
            lic.renew_partner_grant(&first.grant, 2_000),
            Err(PartnerRefusal::Superseded)
        ));
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_grant_issued_without_the_flag_does_not_renew() {
        let (lic, path) = Licensing::for_test(vec![]);
        let plain = lic
            .mint_partner_grant("Klik", vec![], 0, 3600, false, 1_000)
            .expect("mints");
        assert!(plain.renewable_id.is_none());
        assert!(matches!(
            lic.renew_partner_grant(&plain.grant, 2_000),
            Err(PartnerRefusal::NotRenewable)
        ));
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn an_expired_renewable_grant_does_not_renew() {
        let (lic, path) = Licensing::for_test(vec![]);
        let first = renewable(&lic, 1_000);
        let late = 1_000 + 3600 + whelk_core::seat::PARTNER_GRACE_SECONDS + 1;
        assert!(matches!(
            lic.renew_partner_grant(&first.grant, late),
            Err(PartnerRefusal::Expired { at: 4_600 })
        ));
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn revocation_ends_the_chain() {
        let (lic, path) = Licensing::for_test(vec![]);
        let first = renewable(&lic, 1_000);
        let id = first.renewable_id.clone().expect("an id");
        assert_eq!(lic.renewable_partner_grants(1_000).len(), 1);
        assert!(lic.revoke_partner_grant(&id, 1_500).expect("revokes"));
        assert!(!lic.revoke_partner_grant(&id, 1_500).expect("answers"));
        assert!(lic.renewable_partner_grants(1_500).is_empty());
        assert!(matches!(
            lic.check_partner_grant(&first.grant, 1_500),
            Err(PartnerRefusal::Revoked)
        ));
        assert!(matches!(
            lic.renew_partner_grant(&first.grant, 1_500),
            Err(PartnerRefusal::Revoked)
        ));
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_renewal_lasts_thirty_days_at_most() {
        let (lic, path) = Licensing::for_test(vec![]);
        let long = lic
            .mint_partner_grant("Klik", vec![], 0, 90 * 24 * 60 * 60, true, 1_000)
            .expect("mints");
        assert_eq!(long.expires_at, 1_000 + MAX_PARTNER_GRANT_SECONDS);
        let renewed = lic.renew_partner_grant(&long.grant, 2_000).expect("renews");
        assert_eq!(renewed.expires_at, 2_000 + MAX_PARTNER_GRANT_SECONDS);
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_restart_keeps_the_chain() {
        let (lic, path) = Licensing::for_test(vec![]);
        let first = renewable(&lic, 1_000);
        let renewed = lic
            .renew_partner_grant(&first.grant, 2_000)
            .expect("renews");
        drop(lic);
        let reopened = Licensing::open(path.clone());
        assert!(matches!(
            reopened.check_partner_grant(&first.grant, 2_000),
            Err(PartnerRefusal::Superseded)
        ));
        let again = reopened
            .renew_partner_grant(&renewed.grant, 3_000)
            .expect("the renewed grant renews after a restart");
        let id = again.renewable_id.expect("an id");
        assert!(reopened.revoke_partner_grant(&id, 3_000).expect("revokes"));
        drop(reopened);
        let reopened = Licensing::open(path.clone());
        assert!(matches!(
            reopened.check_partner_grant(&again.grant, 3_000),
            Err(PartnerRefusal::Revoked)
        ));
        let _ = std::fs::remove_file(device_key_path_for(&path));
        let _ = std::fs::remove_file(path);
    }
}
