use serde::{Deserialize, Serialize};

pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SealedRow {
    pub seq: u64,
    pub timestamp: i64,
    pub type_tag: String,
    pub payload: String,
    pub chain: String,
    pub device: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SealState {
    Intact,
    Broken { at_seq: u64, reason: SealBreak },
    Unsealed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SealBreak {
    Rewritten,
    Removed,
    Reordered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct Seal {
    pub seq: u64,
    pub chain: String,
    pub device: String,
    pub signature: String,
}

#[uniffi::export]
pub fn canonical_event(seq: u64, timestamp: i64, type_tag: String, payload: String) -> String {
    format!("{seq}\n{timestamp}\n{type_tag}\n{payload}")
}

#[uniffi::export]
pub fn chain_step(previous: Option<String>, canonical: String) -> String {
    step(previous.as_deref(), &[canonical.as_bytes()])
}

fn step(previous: Option<&str>, canonical: &[&[u8]]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(previous.unwrap_or(GENESIS));
    hasher.update(b"\n");
    for part in canonical {
        hasher.update(part);
    }
    crate::codec::hex_encode(&hasher.finalize())
}

#[uniffi::export]
pub fn chain_for(rows: Vec<SealedRow>) -> Vec<String> {
    chain_over(&rows)
}

pub fn chain_over(rows: &[SealedRow]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(link(out.last().map(String::as_str), row));
    }
    out
}

fn link(previous: Option<&str>, row: &SealedRow) -> String {
    let head = format!("{}\n{}\n{}\n", row.seq, row.timestamp, row.type_tag);
    step(previous, &[head.as_bytes(), row.payload.as_bytes()])
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SealReport {
    pub state: SealState,
    pub signature: SignatureState,
}

#[uniffi::export]
pub fn verify_record(rows: Vec<SealedRow>, seal: Option<Seal>) -> SealReport {
    let state = chain_state(&rows);
    let signature = match seal {
        None => SignatureState::Unsigned,
        Some(seal) if state == SealState::Intact => {
            let head = signed_head(&rows, &seal.device, seal.seq);
            verify_head(seal.device, head, seal.signature)
        }
        Some(seal) => verify_seal(rows, seal),
    };
    SealReport { state, signature }
}

pub fn broken_sentence(report: &SealReport) -> Option<String> {
    match (&report.state, report.signature) {
        (SealState::Broken { reason, .. }, _) => Some(seal_reason_sentence(*reason)),
        (SealState::Intact, SignatureState::Forged) => Some(seal_forged_sentence()),
        _ => None,
    }
}

fn signed_head(rows: &[SealedRow], device: &str, upto: u64) -> String {
    let last = |wanted: &str| {
        rows.iter()
            .rev()
            .find(|row| row.device == wanted && row.seq <= upto)
    };
    last(device)
        .or_else(|| last(""))
        .map(|row| row.chain.clone())
        .unwrap_or_default()
}

#[uniffi::export]
pub fn verify_chain(rows: Vec<SealedRow>) -> SealState {
    chain_state(&rows)
}

fn chain_state(rows: &[SealedRow]) -> SealState {
    if rows.is_empty() {
        return SealState::Intact;
    }
    if rows.iter().any(|row| row.chain.is_empty()) {
        return SealState::Unsealed;
    }

    let mut by_device: std::collections::BTreeMap<&str, Vec<&SealedRow>> =
        std::collections::BTreeMap::new();
    for row in rows {
        by_device.entry(row.device.as_str()).or_default().push(row);
    }

    for group in by_device.values() {
        let mut previous: Option<u64> = None;
        for row in group {
            if let Some(last) = previous {
                if row.seq <= last {
                    return SealState::Broken {
                        at_seq: row.seq,
                        reason: SealBreak::Reordered,
                    };
                }
            }
            previous = Some(row.seq);
        }

        let mut head: Option<&str> = None;
        for row in group {
            if row.chain != link(head, row) {
                return SealState::Broken {
                    at_seq: row.seq,
                    reason: SealBreak::Rewritten,
                };
            }
            head = Some(&row.chain);
        }
    }
    SealState::Intact
}

fn signed_by(rows: &[SealedRow], device: &str, upto: u64) -> Vec<SealedRow> {
    let covered = |wanted: &str| -> Vec<SealedRow> {
        rows.iter()
            .filter(|row| row.device == wanted && row.seq <= upto)
            .cloned()
            .collect()
    };
    let own = covered(device);
    if own.is_empty() {
        covered("")
    } else {
        own
    }
}

#[uniffi::export]
pub fn seal_head_for(rows: Vec<SealedRow>, device: String) -> Option<String> {
    chain_over(&signed_by(&rows, &device, u64::MAX)).pop()
}

#[uniffi::export]
pub fn seal_rows(rows: Vec<SealedRow>, secret_key: Vec<u8>) -> Option<Seal> {
    let device = device_public_key(secret_key.clone())?;
    let own = signed_by(&rows, &device, u64::MAX);
    let seq = own.last()?.seq;
    let chain = chain_over(&own).pop()?;
    let signature = sign_head(secret_key, chain.clone())?;
    Some(Seal {
        seq,
        chain,
        device,
        signature,
    })
}

#[uniffi::export]
pub fn verify_seal(rows: Vec<SealedRow>, seal: Seal) -> SignatureState {
    let head = chain_over(&signed_by(&rows, &seal.device, seal.seq))
        .pop()
        .unwrap_or_default();
    verify_head(seal.device, head, seal.signature)
}

#[uniffi::export]
pub fn seals_at_rest(type_tag: String) -> bool {
    crate::log_repair::RESTING_TAILS.contains(&type_tag.as_str())
}

#[uniffi::export]
pub fn seal_reason_key(reason: SealBreak) -> String {
    match reason {
        SealBreak::Rewritten => "seal_rewritten",
        SealBreak::Removed => "seal_removed",
        SealBreak::Reordered => "seal_reordered",
    }
    .to_string()
}

#[uniffi::export]
pub fn seal_reason_sentence(reason: SealBreak) -> String {
    match reason {
        SealBreak::Rewritten => {
            "Seal broken: an entry in this conversation was changed after it was written."
        }
        SealBreak::Removed => "Seal broken: an entry is missing from this conversation.",
        SealBreak::Reordered => "Seal broken: this conversation's entries are out of order.",
    }
    .to_string()
}

#[uniffi::export]
pub fn seal_forged_sentence() -> String {
    "Seal broken: this conversation was signed by a device, and the signature no longer matches."
        .to_string()
}

#[uniffi::export]
pub fn seal_meaning_sentence() -> String {
    "A seal shows that this device wrote each entry and that nothing changed it since. It does \
     not show that a reply is correct. An edit to the record breaks it, and so can a restore \
     from an old backup or a fault in Whelk."
        .to_string()
}

#[uniffi::export]
pub fn seal_recovery_cut(event_json: Vec<String>) -> Option<String> {
    let mut cut = None;
    for line in &event_json {
        let event: crate::event::SessionEvent = serde_json::from_str(line).ok()?;
        if let crate::event::SessionEvent::MessageEnd(end) = event {
            cut = Some(end.message_id.0);
        }
    }
    cut
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SignatureState {
    Signed,
    Forged,
    Unsigned,
}

#[uniffi::export]
pub fn sign_head(secret_key: Vec<u8>, head: String) -> Option<String> {
    let bytes: [u8; 32] = secret_key.try_into().ok()?;
    use ed25519_dalek::Signer;
    let signing = ed25519_dalek::SigningKey::from_bytes(&bytes);
    Some(hex(&signing.sign(head.as_bytes()).to_bytes()))
}

#[uniffi::export]
pub fn device_public_key(secret_key: Vec<u8>) -> Option<String> {
    let bytes: [u8; 32] = secret_key.try_into().ok()?;
    let signing = ed25519_dalek::SigningKey::from_bytes(&bytes);
    Some(hex(signing.verifying_key().as_bytes()))
}

#[uniffi::export]
pub fn verify_head(public_key: String, head: String, signature: String) -> SignatureState {
    let (Some(key), Some(sig)) = (unhex(&public_key), unhex(&signature)) else {
        return SignatureState::Unsigned;
    };
    let (Ok(key), Ok(sig)): (Result<[u8; 32], _>, Result<[u8; 64], _>) =
        (key.try_into(), sig.try_into())
    else {
        return SignatureState::Unsigned;
    };
    let Ok(verifying) = ed25519_dalek::VerifyingKey::from_bytes(&key) else {
        return SignatureState::Unsigned;
    };
    let signature = ed25519_dalek::Signature::from_bytes(&sig);
    // Strict, like `Ed25519Verifier`: a malleable signature is a forgery.
    match verifying.verify_strict(head.as_bytes(), &signature) {
        Ok(()) => SignatureState::Signed,
        Err(_) => SignatureState::Forged,
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    crate::codec::hex_encode(bytes)
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    crate::codec::hex_decode(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(seq: u64, payload: &str) -> SealedRow {
        on_device("device-a", seq, payload)
    }

    fn on_device(device: &str, seq: u64, payload: &str) -> SealedRow {
        SealedRow {
            seq,
            timestamp: 1_700_000_000 + seq as i64,
            type_tag: "message_delta".to_string(),
            payload: payload.to_string(),
            chain: String::new(),
            device: device.to_string(),
        }
    }

    fn sealed(rows: &[SealedRow]) -> Vec<SealedRow> {
        let chain = chain_for(rows.to_vec());
        rows.iter()
            .zip(chain)
            .map(|(row, step)| SealedRow {
                chain: step,
                ..row.clone()
            })
            .collect()
    }

    #[test]
    fn a_link_hashes_the_same_bytes_as_a_chain_step() {
        let first = row(7, "payload é");
        let second = row(8, "next");
        let head = chain_step(
            None,
            canonical_event(
                7,
                first.timestamp,
                first.type_tag.clone(),
                first.payload.clone(),
            ),
        );
        assert_eq!(link(None, &first), head);
        assert_eq!(
            link(Some(&head), &second),
            chain_step(
                Some(head.clone()),
                canonical_event(
                    8,
                    second.timestamp,
                    second.type_tag.clone(),
                    second.payload.clone()
                )
            )
        );
    }

    #[test]
    fn one_pass_answers_what_the_two_checks_answer() {
        let key = vec![9u8; 32];
        let device = device_public_key(key.clone()).expect("key");
        let mine: Vec<SealedRow> =
            sealed(&[on_device(&device, 1, "a"), on_device(&device, 2, "b")]);
        let legacy = sealed(&[on_device("", 1, "a"), on_device("", 2, "b")]);
        let seal_of = |rows: &[SealedRow]| seal_rows(rows.to_vec(), key.clone()).expect("seals");
        let mut edited = mine.clone();
        edited[0].payload = "edited".to_string();
        let mut forged = seal_of(&mine);
        forged.signature = sign_head(key.clone(), "another head".to_string()).expect("signs");
        let legacy_seal = Seal {
            device: device.clone(),
            ..seal_of(&legacy)
        };
        let cases = [
            (mine.clone(), Some(seal_of(&mine))),
            (edited.clone(), Some(seal_of(&mine))),
            (mine.clone(), Some(forged)),
            (legacy.clone(), Some(legacy_seal)),
            (mine.clone(), None),
            (Vec::new(), None),
        ];
        for (rows, seal) in cases {
            let signature = seal.clone().map_or(SignatureState::Unsigned, |seal| {
                verify_seal(rows.clone(), seal)
            });
            assert_eq!(
                verify_record(rows.clone(), seal),
                SealReport {
                    state: verify_chain(rows),
                    signature
                }
            );
        }
    }

    #[test]
    fn a_log_nobody_touched_is_intact() {
        let rows = sealed(&[row(1, "a"), row(2, "b"), row(3, "c")]);
        assert_eq!(verify_chain(rows), SealState::Intact);
    }

    #[test]
    fn an_empty_log_is_intact_rather_than_broken() {
        assert_eq!(verify_chain(Vec::new()), SealState::Intact);
    }

    #[test]
    fn rewriting_a_payload_breaks_the_chain_at_that_row() {
        let mut rows = sealed(&[row(1, "a"), row(2, "b"), row(3, "c")]);
        rows[1].payload = "edited".to_string();
        assert_eq!(
            verify_chain(rows),
            SealState::Broken {
                at_seq: 2,
                reason: SealBreak::Rewritten,
            }
        );
    }

    #[test]
    fn rewriting_the_first_row_is_caught_too() {
        let mut rows = sealed(&[row(1, "a"), row(2, "b")]);
        rows[0].payload = "edited".to_string();
        assert!(matches!(
            verify_chain(rows),
            SealState::Broken { at_seq: 1, .. }
        ));
    }

    #[test]
    fn removing_a_middle_row_breaks_the_devices_hash_chain() {
        let rows = sealed(&[row(1, "a"), row(2, "b"), row(3, "c")]);
        let kept = vec![rows[0].clone(), rows[2].clone()];
        assert_eq!(
            verify_chain(kept),
            SealState::Broken {
                at_seq: 3,
                reason: SealBreak::Rewritten,
            },
            "under a shared seq a device's own seqs may skip, so a gap is no longer a Removed \
             finding; a removed middle row is caught because the next row's chain no longer \
             matches (ADR-0056)"
        );
    }

    #[test]
    fn two_devices_interleaved_each_verify_their_own_chain() {
        let a = sealed(&[on_device("a", 1, "a1"), on_device("a", 3, "a3")]);
        let b = sealed(&[on_device("b", 2, "b1"), on_device("b", 4, "b2")]);
        let interleaved = vec![a[0].clone(), b[0].clone(), a[1].clone(), b[1].clone()];
        assert_eq!(
            verify_chain(interleaved),
            SealState::Intact,
            "each device chains only its own rows, so a foreign seq between a device's rows \
             is not a break"
        );
    }

    #[test]
    fn a_rewrite_on_one_device_is_caught_though_the_other_is_clean() {
        let a = sealed(&[on_device("a", 1, "a1"), on_device("a", 3, "a3")]);
        let mut b = sealed(&[on_device("b", 2, "b1"), on_device("b", 4, "b2")]);
        b[1].payload = "edited".to_string();
        let interleaved = vec![a[0].clone(), b[0].clone(), a[1].clone(), b[1].clone()];
        assert_eq!(
            verify_chain(interleaved),
            SealState::Broken {
                at_seq: 4,
                reason: SealBreak::Rewritten,
            }
        );
    }

    #[test]
    fn removing_the_last_row_is_not_a_gap_and_is_not_a_finding() {
        let rows = sealed(&[row(1, "a"), row(2, "b"), row(3, "c")]);
        let kept = vec![rows[0].clone(), rows[1].clone()];
        assert_eq!(
            verify_chain(kept),
            SealState::Intact,
            "a truncated log is indistinguishable from one still being written, \
             and a seal covers it"
        );
    }

    #[test]
    fn a_reordered_log_is_caught_before_the_hashes_are_compared() {
        let rows = sealed(&[row(1, "a"), row(2, "b")]);
        let swapped = vec![rows[1].clone(), rows[0].clone()];
        assert_eq!(
            verify_chain(swapped),
            SealState::Broken {
                at_seq: 1,
                reason: SealBreak::Reordered,
            }
        );
    }

    #[test]
    fn a_log_written_before_the_chain_existed_is_unsealed_rather_than_broken() {
        let rows = vec![row(1, "a"), row(2, "b")];
        assert_eq!(verify_chain(rows), SealState::Unsealed);
    }

    #[test]
    fn one_unsealed_row_among_sealed_ones_is_unsealed_rather_than_a_false_alarm() {
        let mut rows = sealed(&[row(1, "a"), row(2, "b")]);
        rows[1].chain = String::new();
        assert_eq!(verify_chain(rows), SealState::Unsealed);
    }

    #[test]
    fn the_chain_depends_on_everything_the_row_says() {
        let base = chain_for(vec![row(1, "a")]);
        let mut other = row(1, "a");
        other.timestamp += 1;
        assert_ne!(chain_for(vec![other]), base);
        let mut other = row(1, "a");
        other.type_tag = "message_end".to_string();
        assert_ne!(chain_for(vec![other]), base);
        let mut other = row(1, "a");
        other.seq = 2;
        assert_ne!(chain_for(vec![other]), base);
    }

    #[test]
    fn the_head_is_the_last_step_and_nothing_is_no_head() {
        let rows = vec![row(1, "a"), row(2, "b")];
        assert_eq!(
            seal_head_for(rows.clone(), "device-a".to_string()),
            chain_for(rows).pop()
        );
        assert_eq!(seal_head_for(Vec::new(), "device-a".to_string()), None);
    }

    const KEY: [u8; 32] = [7u8; 32];

    fn head_of(rows: Vec<SealedRow>) -> Option<String> {
        seal_head_for(rows, "device-a".to_string())
    }

    fn signer(secret: &[u8; 32]) -> String {
        device_public_key(secret.to_vec()).expect("public key")
    }

    #[test]
    fn a_seal_covers_only_the_rows_its_device_wrote() {
        let a = signer(&KEY);
        let b = signer(&[9u8; 32]);
        let mine = sealed(&[on_device(&a, 1, "a1"), on_device(&a, 3, "a3")]);
        let theirs = sealed(&[on_device(&b, 2, "b2"), on_device(&b, 3, "b3")]);
        let merged = vec![
            mine[0].clone(),
            theirs[0].clone(),
            mine[1].clone(),
            theirs[1].clone(),
        ];
        let seal = seal_rows(merged.clone(), KEY.to_vec()).expect("seal");
        assert_eq!(seal.seq, 3);
        assert_eq!(seal.device, a);
        assert_eq!(
            seal.chain, mine[1].chain,
            "the head is this device's own chain"
        );
        assert_ne!(
            seal.chain,
            chain_for(merged.clone()).pop().expect("whole head")
        );
        assert_eq!(verify_seal(merged.clone(), seal), SignatureState::Signed);
        let other = seal_rows(merged.clone(), [9u8; 32].to_vec()).expect("seal");
        assert_eq!(other.chain, theirs[1].chain);
        assert_eq!(verify_seal(merged, other), SignatureState::Signed);
    }

    #[test]
    fn a_row_another_device_wrote_later_does_not_move_this_devices_seal() {
        let a = signer(&KEY);
        let mine = sealed(&[on_device(&a, 1, "a1"), on_device(&a, 2, "a2")]);
        let seal = seal_rows(mine.clone(), KEY.to_vec()).expect("seal");
        let mut merged = mine;
        merged.push(on_device("b", 2, "b2"));
        merged.push(on_device("b", 3, "b3"));
        assert_eq!(verify_seal(merged, seal), SignatureState::Signed);
    }

    #[test]
    fn an_edit_to_this_devices_row_under_a_seal_is_forged() {
        let a = signer(&KEY);
        let mut rows = sealed(&[on_device(&a, 1, "a1"), on_device(&a, 2, "a2")]);
        rows.push(on_device("b", 2, "b2"));
        let seal = seal_rows(rows.clone(), KEY.to_vec()).expect("seal");
        rows[0].payload = "edited".to_string();
        assert_eq!(verify_seal(rows, seal), SignatureState::Forged);
    }

    #[test]
    fn a_seal_whose_rows_are_all_gone_is_forged_rather_than_unsigned() {
        let a = signer(&KEY);
        let rows = sealed(&[on_device(&a, 1, "a1"), on_device(&a, 2, "a2")]);
        let seal = seal_rows(rows, KEY.to_vec()).expect("seal");
        assert_eq!(
            verify_seal(vec![on_device("b", 3, "b3")], seal),
            SignatureState::Forged
        );
    }

    #[test]
    fn a_seal_signed_before_rows_carried_a_device_covers_the_unattributed_rows() {
        let legacy = sealed(&[on_device("", 1, "a1"), on_device("", 2, "a2")]);
        let seal = Seal {
            seq: 2,
            chain: legacy[1].chain.clone(),
            device: signer(&KEY),
            signature: sign_head(KEY.to_vec(), legacy[1].chain.clone()).expect("signature"),
        };
        let mut rows = legacy;
        rows.push(on_device("b", 2, "b2"));
        assert_eq!(
            verify_seal(rows.clone(), seal.clone()),
            SignatureState::Signed
        );
        assert_eq!(seal_rows(rows, KEY.to_vec()), Some(seal));
    }

    #[test]
    fn a_seal_with_a_key_this_build_cannot_read_is_unsigned() {
        let rows = sealed(&[row(1, "a")]);
        let seal = Seal {
            seq: 1,
            chain: rows[0].chain.clone(),
            device: "nothex".to_string(),
            signature: String::new(),
        };
        assert_eq!(verify_seal(rows, seal), SignatureState::Unsigned);
    }

    #[test]
    fn sealing_nothing_seals_nothing() {
        assert_eq!(seal_rows(Vec::new(), KEY.to_vec()), None);
        assert_eq!(seal_rows(vec![row(1, "a")], vec![1, 2, 3]), None);
    }

    #[test]
    fn a_head_this_device_signed_verifies_against_its_public_key() {
        let head = head_of(vec![row(1, "a"), row(2, "b")]).expect("head");
        let signature = sign_head(KEY.to_vec(), head.clone()).expect("signature");
        let public = device_public_key(KEY.to_vec()).expect("public key");
        assert_eq!(verify_head(public, head, signature), SignatureState::Signed);
    }

    #[test]
    fn a_head_that_moved_after_signing_is_forged_rather_than_signed() {
        let head = head_of(vec![row(1, "a")]).expect("head");
        let signature = sign_head(KEY.to_vec(), head).expect("signature");
        let edited = head_of(vec![row(1, "edited")]).expect("head");
        let public = device_public_key(KEY.to_vec()).expect("public key");
        assert_eq!(
            verify_head(public, edited, signature),
            SignatureState::Forged
        );
    }

    #[test]
    fn another_devices_key_does_not_verify_this_devices_seal() {
        let head = head_of(vec![row(1, "a")]).expect("head");
        let signature = sign_head(KEY.to_vec(), head.clone()).expect("signature");
        let other = device_public_key([9u8; 32].to_vec()).expect("public key");
        assert_eq!(verify_head(other, head, signature), SignatureState::Forged);
    }

    #[test]
    fn a_key_or_a_signature_this_build_cannot_read_is_unsigned_rather_than_forged() {
        let head = head_of(vec![row(1, "a")]).expect("head");
        let signature = sign_head(KEY.to_vec(), head.clone()).expect("signature");
        let public = device_public_key(KEY.to_vec()).expect("public key");
        for (key, sig) in [
            (String::new(), signature.clone()),
            ("nothex".to_string(), signature.clone()),
            (public.clone(), String::new()),
            (public.clone(), "abc".to_string()),
            (public[..10].to_string(), signature.clone()),
        ] {
            assert_eq!(
                verify_head(key, head.clone(), sig),
                SignatureState::Unsigned,
                "a value this build cannot read must not read as forged"
            );
        }
    }

    #[test]
    fn a_secret_key_of_the_wrong_length_signs_nothing() {
        assert_eq!(sign_head(vec![1, 2, 3], "head".to_string()), None);
        assert_eq!(device_public_key(vec![1, 2, 3]), None);
    }

    #[test]
    fn hex_round_trips_and_refuses_what_is_not_hex() {
        assert_eq!(
            unhex(&hex(&[0x00, 0x0f, 0xff])),
            Some(vec![0x00, 0x0f, 0xff])
        );
        assert_eq!(unhex("abc"), None);
        assert_eq!(unhex(""), None);
        assert_eq!(unhex("zz"), None);
    }

    #[test]
    fn a_log_is_sealed_where_it_comes_to_rest_and_nowhere_else() {
        for tag in crate::log_repair::resting_tail_types() {
            assert!(seals_at_rest(tag.clone()), "{tag} leaves the log at rest");
        }
        for tag in ["message_delta", "message_start", "tool_call", "error"] {
            assert!(
                !seals_at_rest(tag.to_string()),
                "{tag} is mid-turn, and signing there would cost a signature per delta"
            );
        }
    }

    #[test]
    fn one_sentence_per_break_lives_here_and_every_client_reads_it() {
        let mut seen = std::collections::BTreeSet::new();
        for reason in [
            SealBreak::Rewritten,
            SealBreak::Removed,
            SealBreak::Reordered,
        ] {
            let sentence = seal_reason_sentence(reason);
            assert!(sentence.starts_with("Seal broken: "));
            assert!(
                !sentence.contains('\u{2014}'),
                "no em dash in a sentence a user reads"
            );
            assert!(seen.insert(sentence), "each break says something different");
        }
        assert!(seal_forged_sentence().starts_with("Seal broken: "));
        assert!(!seal_forged_sentence().contains('\u{2014}'));
    }

    #[test]
    fn a_removed_first_row_reads_as_rewritten_because_nothing_here_knows_the_base() {
        let rows = sealed(&[row(1, "a"), row(2, "b"), row(3, "c")]);
        let kept = vec![rows[1].clone(), rows[2].clone()];
        assert_eq!(
            verify_chain(kept),
            SealState::Broken {
                at_seq: 2,
                reason: SealBreak::Rewritten,
            },
            "a removed prefix leaves no gap, and the first seq a client uses differs by \
             client: Apple starts at 1 and Android and whelk-record start at 0, so nothing \
             here can tell a removed first row from a rewritten second one. It is caught, \
             and the reason it gives is the wrong one. ARCHITECTURE decision 45 records it."
        );
    }

    fn dropped_turn_rows(device: &str, from: u64) -> Vec<SealedRow> {
        let tail = [
            ("message_start", "u2"),
            ("message_delta", "u2"),
            ("message_end", "u2"),
            ("message_start", "a2"),
            ("message_delta", "a2"),
            ("error", "connection_dropped"),
            ("message_end", "a2"),
            ("done", ""),
        ];
        tail.iter()
            .enumerate()
            .map(|(offset, (tag, payload))| SealedRow {
                type_tag: tag.to_string(),
                ..on_device(device, from + offset as u64, payload)
            })
            .collect()
    }

    #[test]
    fn a_dropped_turn_after_rows_from_before_the_device_column_keeps_its_seal() {
        let a = signer(&KEY);
        let legacy = sealed(&[on_device("", 1, "u1"), on_device("", 2, "a1")]);
        let turn = sealed(&dropped_turn_rows(&a, 3));
        let mut rows = legacy;
        rows.extend(turn.clone());
        let head = turn.last().expect("done").chain.clone();
        let seal = Seal {
            seq: 10,
            chain: head.clone(),
            device: a,
            signature: sign_head(KEY.to_vec(), head.clone()).expect("signature"),
        };
        assert_eq!(verify_chain(rows.clone()), SealState::Intact);
        assert_eq!(verify_seal(rows.clone(), seal), SignatureState::Signed);
        assert_ne!(
            chain_for(rows).pop().expect("whole head"),
            head,
            "a head over every row is not the head this device signed; reading it that way \
             was the broken seal after a dropped turn (WHK-1290)"
        );
    }

    fn line(json: &str) -> String {
        json.to_string()
    }

    #[test]
    fn a_recovery_copies_through_the_last_message_that_ended() {
        let events = vec![
            line(r#"{"type":"message_start","message_id":"u1","role":"user"}"#),
            line(r#"{"type":"message_end","message_id":"u1","stop_reason":"natural"}"#),
            line(r#"{"type":"message_start","message_id":"a1","role":"assistant"}"#),
            line(r#"{"type":"message_end","message_id":"a1","stop_reason":"error"}"#),
            line(r#"{"type":"done"}"#),
            line(r#"{"type":"message_start","message_id":"u2","role":"user"}"#),
        ];
        assert_eq!(seal_recovery_cut(events), Some("a1".to_string()));
    }

    #[test]
    fn a_recovery_has_no_cut_when_nothing_ended_or_a_line_is_unreadable() {
        assert_eq!(seal_recovery_cut(Vec::new()), None);
        assert_eq!(
            seal_recovery_cut(vec![line(
                r#"{"type":"message_start","message_id":"u1","role":"user"}"#
            )]),
            None
        );
        assert_eq!(
            seal_recovery_cut(vec![
                line(r#"{"type":"message_end","message_id":"u1","stop_reason":"natural"}"#),
                line("not json"),
            ]),
            None,
            "a log a fork would refuse has no cut either"
        );
    }

    #[test]
    fn the_meaning_says_what_a_seal_proves_and_what_it_does_not() {
        let sentence = seal_meaning_sentence();
        assert!(sentence.contains("does not show"));
        assert!(!sentence.contains('\u{2014}'));
    }

    #[test]
    fn every_break_has_a_key_a_client_can_render() {
        for reason in [
            SealBreak::Rewritten,
            SealBreak::Removed,
            SealBreak::Reordered,
        ] {
            assert!(seal_reason_key(reason).starts_with("seal_"));
        }
    }
}
