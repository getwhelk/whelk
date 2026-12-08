use serde::{Deserialize, Serialize};

pub const CURRENT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SharedPreset {
    pub version: u32,
    pub name: String,
    #[serde(alias = "systemPrompt")]
    pub system_prompt: String,
    #[serde(skip_serializing_if = "Option::is_none", default, alias = "modelID")]
    pub model_id: Option<String>,
    #[serde(default, alias = "connectorIDs")]
    pub connector_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub author: Option<String>,
    #[serde(
        alias = "exportedAt",
        default,
        deserialize_with = "seconds_or_timestamp"
    )]
    pub exported_at: i64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub fingerprint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default, alias = "signedBy")]
    pub signed_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum PresetOrigin {
    Team,
    Url,
    HandMade,
}

impl PresetOrigin {
    pub fn wire(self) -> &'static str {
        match self {
            PresetOrigin::Team => "team",
            PresetOrigin::Url => "url",
            PresetOrigin::HandMade => "hand_made",
        }
    }
}

#[uniffi::export]
pub fn preset_origin_wire(origin: PresetOrigin) -> String {
    origin.wire().to_string()
}

pub use crate::provenance::ProvenanceStatus;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PresetProblem {
    Malformed,
    UnsupportedVersion { version: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PresetImport {
    pub preset: Option<SharedPreset>,
    pub problem: Option<PresetProblem>,
}

fn seconds_or_timestamp<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Written {
        Seconds(i64),
        Text(String),
    }

    Ok(match Written::deserialize(deserializer)? {
        Written::Seconds(seconds) => seconds,
        Written::Text(text) => rfc3339_seconds(&text).unwrap_or(0),
    })
}

fn rfc3339_seconds(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 19 || bytes[10] != b'T' {
        return None;
    }
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

#[uniffi::export]
pub fn encode_preset(preset: SharedPreset) -> String {
    serde_json::to_string_pretty(&preset).unwrap_or_else(|_| String::from("{}"))
}

#[uniffi::export]
pub fn decode_preset(text: String) -> PresetImport {
    #[derive(Deserialize)]
    struct VersionPeek {
        version: u32,
    }

    if let Ok(peek) = serde_json::from_str::<VersionPeek>(&text) {
        if peek.version > CURRENT_VERSION {
            return refused(PresetProblem::UnsupportedVersion {
                version: peek.version,
            });
        }
    }
    match serde_json::from_str::<SharedPreset>(&text) {
        Ok(preset) => PresetImport {
            preset: Some(preset),
            problem: None,
        },
        Err(_) => refused(PresetProblem::Malformed),
    }
}

fn refused(problem: PresetProblem) -> PresetImport {
    PresetImport {
        preset: None,
        problem: Some(problem),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_legacy_apple_file_with_a_string_date_still_reads() {
        let file = r#"{
            "version": 1,
            "name": "Reviewer",
            "systemPrompt": "Be terse.",
            "modelID": "qwen3",
            "connectorIDs": ["github"],
            "exportedAt": "2024-01-01T00:00:00Z"
        }"#;
        let read = decode_preset(file.to_string());
        let preset = read.preset.expect("a legacy file is still a preset");
        assert_eq!(preset.system_prompt, "Be terse.");
        assert_eq!(preset.connector_ids, vec!["github".to_string()]);
        assert_eq!(preset.exported_at, 1_704_067_200);
    }

    #[test]
    fn a_file_with_no_prompt_is_not_a_preset() {
        let file = r#"{"version":1,"name":"N","exported_at":0}"#;
        let read = decode_preset(file.to_string());
        assert!(
            read.preset.is_none(),
            "a promptless file decoded as a preset"
        );
        assert_eq!(read.problem, Some(PresetProblem::Malformed));
    }

    #[test]
    fn the_legacy_spelling_satisfies_the_prompt_requirement() {
        let file = r#"{"version":1,"name":"N","systemPrompt":"Be terse."}"#;
        let preset = decode_preset(file.to_string())
            .preset
            .expect("a camelCase prompt must still count as a prompt");
        assert_eq!(preset.system_prompt, "Be terse.");
    }

    #[test]
    fn a_date_this_cannot_read_costs_the_date_and_not_the_preset() {
        let file = r#"{"version":1,"name":"N","system_prompt":"P","exportedAt":"whenever"}"#;
        let preset = decode_preset(file.to_string())
            .preset
            .expect("an unreadable date must not cost the prompt");
        assert_eq!(preset.exported_at, 0);
    }

    fn sample() -> SharedPreset {
        SharedPreset {
            version: CURRENT_VERSION,
            name: "Reviewer".into(),
            system_prompt: "Be terse.".into(),
            model_id: Some("qwen3-30b".into()),
            connector_ids: vec!["github".into(), "notion".into()],
            author: Some("Duncan".into()),
            exported_at: 1_700_000_000,
            origin: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
        }
    }

    #[test]
    fn a_preset_round_trips_through_the_file() {
        let encoded = encode_preset(sample());
        assert_eq!(decode_preset(encoded).preset.unwrap(), sample());
    }

    #[test]
    fn the_connector_list_survives_verbatim_and_in_order() {
        let decoded = decode_preset(encode_preset(sample())).preset.unwrap();
        assert_eq!(decoded.connector_ids, vec!["github", "notion"]);
    }

    #[test]
    fn a_newer_file_asks_for_an_update_even_when_unparseable() {
        let future = r#"{"version":99,"renamed_everything":true}"#;
        assert_eq!(
            decode_preset(future.into()).problem,
            Some(PresetProblem::UnsupportedVersion { version: 99 })
        );
    }

    #[test]
    fn junk_is_malformed_rather_than_a_panic() {
        for text in ["", "{", "[]", "null", r#"{"version":1}"#] {
            assert!(
                decode_preset(text.into()).preset.is_none(),
                "{text:?} decoded as a preset"
            );
        }
    }

    #[test]
    fn the_optional_fields_may_be_absent() {
        let minimal = r#"{"version":1,"name":"N","system_prompt":"","exported_at":0}"#;
        let decoded = decode_preset(minimal.into()).preset.unwrap();
        assert_eq!(decoded.model_id, None);
        assert_eq!(decoded.author, None);
        assert!(decoded.connector_ids.is_empty());
    }

    #[test]
    fn the_file_is_readable_by_a_person() {
        let encoded = encode_preset(sample());
        assert!(encoded.contains('\n'), "a one-line file does not diff");
        assert!(encoded.contains("  \"name\""), "indented");
    }
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;

    #[test]
    fn a_camel_case_file_from_apple_still_reads() {
        let apple = r#"{
            "version": 1,
            "name": "Reviewer",
            "systemPrompt": "Be terse.",
            "modelID": "qwen3-30b",
            "connectorIDs": ["github", "notion"],
            "author": "Duncan",
            "exportedAt": 1700000000
        }"#;
        let preset = decode_preset(apple.into())
            .preset
            .expect("an Apple file reads");
        assert_eq!(preset.system_prompt, "Be terse.");
        assert_eq!(preset.model_id.as_deref(), Some("qwen3-30b"));
        assert_eq!(preset.connector_ids, vec!["github", "notion"]);
        assert_eq!(preset.exported_at, 1_700_000_000);
    }

    #[test]
    fn a_file_with_no_export_time_reads_as_zero() {
        let bare = r#"{
            "version": 1,
            "name": "Reviewer",
            "system_prompt": "Be terse."
        }"#;
        let preset = decode_preset(bare.into())
            .preset
            .expect("a preset with no export time still reads");
        assert_eq!(preset.exported_at, 0);
    }

    #[test]
    fn this_side_writes_only_snake_case() {
        let text = encode_preset(SharedPreset {
            version: CURRENT_VERSION,
            name: "Reviewer".into(),
            system_prompt: "Be terse.".into(),
            model_id: Some("m".into()),
            connector_ids: vec!["github".into()],
            author: None,
            exported_at: 0,
            origin: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
        });
        assert!(text.contains("\"system_prompt\""));
        assert!(text.contains("\"connector_ids\""));
        assert!(!text.contains("systemPrompt"));
        assert!(!text.contains("connectorIDs"));
    }
}

pub fn preset_fingerprint(preset: &SharedPreset) -> String {
    fn field(body: &mut String, name: &str, value: &str) {
        body.push_str(&format!("{name}={}:{value}\n", value.len()));
    }

    let mut body = String::new();
    body.push_str(&format!("v={}\n", preset.version));
    field(&mut body, "name", &preset.name);
    field(&mut body, "system_prompt", &preset.system_prompt);
    field(
        &mut body,
        "model_id",
        preset.model_id.as_deref().unwrap_or(""),
    );
    field(&mut body, "author", preset.author.as_deref().unwrap_or(""));
    body.push_str(&format!("connectors={}\n", preset.connector_ids.len()));
    for id in &preset.connector_ids {
        field(&mut body, "connector", id);
    }
    body.push_str(&format!("exported_at={}\n", preset.exported_at));
    crate::sha256::hex_digest(body.as_bytes())
}

#[uniffi::export(name = "preset_fingerprint")]
pub fn preset_fingerprint_of(preset: SharedPreset) -> String {
    preset_fingerprint(&preset)
}

pub fn signing_statement(fingerprint: &str, signed_by: &str) -> Vec<u8> {
    format!(
        "whelk-preset-v1\nfingerprint={}:{fingerprint}\nsigned_by={}:{signed_by}\n",
        fingerprint.len(),
        signed_by.len()
    )
    .into_bytes()
}

#[uniffi::export]
pub fn stamp_preset(preset: SharedPreset, origin: PresetOrigin) -> SharedPreset {
    let fingerprint = preset_fingerprint(&preset);
    SharedPreset {
        origin: Some(origin.wire().to_string()),
        fingerprint: Some(fingerprint),
        ..preset
    }
}

#[uniffi::export]
pub fn repair_preset_stamp(preset: SharedPreset) -> Option<SharedPreset> {
    let recorded = preset.fingerprint.clone()?;
    if preset_fingerprint(&preset) == recorded {
        return None;
    }

    let candidate = SharedPreset {
        exported_at: preset.exported_at.saturating_sub(1),
        ..preset
    };
    (preset_fingerprint(&candidate) == recorded).then_some(candidate)
}

#[uniffi::export]
pub fn check_preset_provenance(
    preset: SharedPreset,
    public_key: Vec<u8>,
    verifier: std::sync::Arc<dyn crate::signature::SignatureVerifier>,
) -> ProvenanceStatus {
    crate::provenance::check(
        &preset_fingerprint(&preset),
        preset.fingerprint.as_deref(),
        preset.signed_by.as_deref(),
        preset.signature.as_deref(),
        &public_key,
        signing_statement,
        verifier.as_ref(),
    )
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PresetConnectorCandidate {
    pub id: String,
    pub badged: bool,
    pub enabled: bool,
}

#[uniffi::export]
pub fn preset_connectors_to_enable(
    wanted: Vec<String>,
    catalog: Vec<PresetConnectorCandidate>,
) -> Vec<String> {
    if wanted.is_empty() {
        return Vec::new();
    }
    catalog
        .into_iter()
        .filter(|candidate| {
            !candidate.badged && !candidate.enabled && wanted.contains(&candidate.id)
        })
        .map(|candidate| candidate.id)
        .collect()
}

#[uniffi::export]
pub fn preset_connectors_left_off(
    wanted: Vec<String>,
    catalog: Vec<PresetConnectorCandidate>,
) -> Vec<String> {
    if wanted.is_empty() {
        return Vec::new();
    }
    catalog
        .into_iter()
        .filter(|candidate| !candidate.enabled && wanted.contains(&candidate.id))
        .map(|candidate| candidate.id)
        .collect()
}

#[uniffi::export]
pub fn preset_connectors_not_offered(
    wanted: Vec<String>,
    catalog: Vec<PresetConnectorCandidate>,
) -> Vec<String> {
    let offered: std::collections::HashSet<String> =
        catalog.into_iter().map(|candidate| candidate.id).collect();
    let mut seen = std::collections::HashSet::new();
    wanted
        .into_iter()
        .filter(|id| !offered.contains(id) && seen.insert(id.clone()))
        .collect()
}

#[cfg(test)]
mod preset_connector_tests {
    use super::*;

    fn candidate(id: &str, badged: bool, enabled: bool) -> PresetConnectorCandidate {
        PresetConnectorCandidate {
            id: id.to_string(),
            badged,
            enabled,
        }
    }

    #[test]
    fn an_unbadged_connector_the_preset_asked_for_is_turned_on() {
        assert_eq!(
            preset_connectors_to_enable(
                vec!["local_files".to_string()],
                vec![candidate("local_files", false, false)],
            ),
            vec!["local_files".to_string()],
        );
    }

    #[test]
    fn a_badged_connector_is_never_turned_on_by_a_file() {
        assert!(preset_connectors_to_enable(
            vec!["fetch".to_string()],
            vec![candidate("fetch", true, false)],
        )
        .is_empty());
    }

    #[test]
    fn a_connector_the_preset_did_not_ask_for_is_left_alone() {
        assert!(preset_connectors_to_enable(
            vec!["local_files".to_string()],
            vec![candidate("shell", false, false)],
        )
        .is_empty());
    }

    #[test]
    fn an_id_this_hub_does_not_offer_is_dropped_rather_than_failing() {
        assert!(preset_connectors_to_enable(
            vec!["written-elsewhere".to_string()],
            vec![candidate("local_files", false, false)],
        )
        .is_empty());
    }

    #[test]
    fn one_already_on_is_not_written_again() {
        assert!(preset_connectors_to_enable(
            vec!["local_files".to_string()],
            vec![candidate("local_files", false, true)],
        )
        .is_empty());
    }

    #[test]
    fn a_conversation_started_from_no_preset_asks_for_nothing() {
        assert!(preset_connectors_to_enable(
            Vec::new(),
            vec![candidate("local_files", false, false)]
        )
        .is_empty());
    }

    #[test]
    fn a_mixed_catalog_answers_with_only_the_unbadged_half() {
        assert_eq!(
            preset_connectors_to_enable(
                vec![
                    "local_files".to_string(),
                    "fetch".to_string(),
                    "browse".to_string(),
                    "shell".to_string(),
                ],
                vec![
                    candidate("local_files", false, false),
                    candidate("fetch", true, false),
                    candidate("browse", true, false),
                    candidate("shell", false, true),
                ],
            ),
            vec!["local_files".to_string()],
        );
    }
}

#[cfg(test)]
mod preset_connector_report_tests {
    use super::*;

    fn candidate(id: &str, badged: bool, enabled: bool) -> PresetConnectorCandidate {
        PresetConnectorCandidate {
            id: id.to_string(),
            badged,
            enabled,
        }
    }

    #[test]
    fn a_badged_connector_the_preset_asked_for_is_reported_rather_than_dropped() {
        assert_eq!(
            preset_connectors_left_off(
                vec!["github".to_string()],
                vec![candidate("github", true, false)],
            ),
            vec!["github".to_string()],
        );
    }

    #[test]
    fn an_unbadged_one_still_off_is_reported_too() {
        assert_eq!(
            preset_connectors_left_off(
                vec!["local_files".to_string()],
                vec![candidate("local_files", false, false)],
            ),
            vec!["local_files".to_string()],
        );
    }

    #[test]
    fn one_that_is_on_is_not_reported_whichever_way_it_got_there() {
        for badged in [true, false] {
            assert!(preset_connectors_left_off(
                vec!["local_files".to_string()],
                vec![candidate("local_files", badged, true)],
            )
            .is_empty());
        }
    }

    #[test]
    fn a_badged_one_already_on_is_not_reported_because_nothing_was_withheld() {
        assert!(preset_connectors_left_off(
            vec!["github".to_string()],
            vec![candidate("github", true, true)],
        )
        .is_empty());
    }

    #[test]
    fn an_id_this_hub_does_not_offer_is_its_own_answer() {
        let wanted = vec!["written_elsewhere".to_string()];
        let catalog = vec![candidate("github", true, false)];
        assert!(preset_connectors_left_off(wanted.clone(), catalog.clone()).is_empty());
        assert_eq!(
            preset_connectors_not_offered(wanted, catalog),
            vec!["written_elsewhere".to_string()],
        );
    }

    #[test]
    fn an_id_the_hub_has_is_not_reported_as_missing() {
        assert!(preset_connectors_not_offered(
            vec!["github".to_string()],
            vec![candidate("github", true, false)],
        )
        .is_empty());
    }

    #[test]
    fn the_preset_is_answered_in_its_own_order_and_once_per_id() {
        assert_eq!(
            preset_connectors_not_offered(
                vec![
                    "zulip".to_string(),
                    "asana".to_string(),
                    "zulip".to_string(),
                ],
                Vec::new(),
            ),
            vec!["zulip".to_string(), "asana".to_string()],
        );
    }

    #[test]
    fn every_id_a_preset_names_lands_in_exactly_one_answer() {
        let wanted = vec![
            "local_files".to_string(),
            "github".to_string(),
            "zulip".to_string(),
            "web_search".to_string(),
        ];
        let catalog = vec![
            candidate("local_files", false, false),
            candidate("github", true, false),
            candidate("web_search", false, true),
        ];
        let applied = preset_connectors_to_enable(wanted.clone(), catalog.clone());
        let left_off = preset_connectors_left_off(wanted.clone(), catalog.clone());
        let missing = preset_connectors_not_offered(wanted.clone(), catalog);

        assert_eq!(applied, vec!["local_files".to_string()]);
        assert_eq!(
            left_off,
            vec!["local_files".to_string(), "github".to_string()]
        );
        assert_eq!(missing, vec!["zulip".to_string()]);
        assert!(!applied.contains(&"web_search".to_string()));
        assert!(!left_off.contains(&"web_search".to_string()));
        assert!(!missing.contains(&"web_search".to_string()));
    }
}
