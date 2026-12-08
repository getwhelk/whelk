use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const FIELDS_CONVERSATION: &str = "whelk.fields";
pub const SETTING_SCOPE: &str = "setting";
pub const PRESET_SCOPE: &str = "preset";
pub const CONVERSATION_SCOPE: &str = "conversation";
pub const SYNCED_SETTING_KEYS: [&str; 4] = [
    crate::appearance::APPEARANCE_KEY,
    "defaultSystemPrompt",
    crate::diff_palette::DIFF_PALETTE_KEY,
    crate::unit_system::UNIT_SYSTEM_KEY,
];

const SETTING_FIELD: &str = "value";
const NAME: &str = "name";
const SYSTEM_PROMPT: &str = "system_prompt";
const MODEL_ID: &str = "model_id";
const CONNECTOR_IDS: &str = "connector_ids";
const AUTHOR: &str = "author";
const CREATED_AT: &str = "created_at";
const PROVENANCE: &str = "provenance";
const REMOVED: &str = "removed";
const REMOVED_VALUE: &str = "1";
const TITLE: &str = "title";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FieldWrite {
    pub scope: String,
    pub id: String,
    pub field: String,
    pub value: String,
    pub t: i64,
    pub device: String,
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncedSetting {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct SyncedPreset {
    pub id: String,
    pub name: String,
    pub system_prompt: String,
    pub model_id: Option<String>,
    pub connector_ids: Vec<String>,
    pub author: Option<String>,
    pub created_at: i64,
    pub origin: Option<String>,
    pub fingerprint: Option<String>,
    pub signed_by: Option<String>,
    pub signature: Option<String>,
    pub exported_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncedTitle {
    pub conversation_id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct SyncedState {
    pub settings: Vec<SyncedSetting>,
    pub presets: Vec<SyncedPreset>,
    pub removed_presets: Vec<String>,
    pub titles: Vec<SyncedTitle>,
}

#[derive(Serialize, Deserialize)]
struct WireWrite {
    scope: String,
    id: String,
    field: String,
    value: String,
    t: i64,
}

#[derive(Serialize, Deserialize, Default, PartialEq)]
struct Provenance {
    origin: Option<String>,
    fingerprint: Option<String>,
    signed_by: Option<String>,
    signature: Option<String>,
    exported_at: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Entry {
    scope: String,
    id: String,
    field: String,
    value: String,
    t: i64,
    device: String,
    seq: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct Ledger {
    next_seq: u64,
    entries: Vec<Entry>,
}

impl Ledger {
    fn read(text: &str) -> Ledger {
        serde_json::from_str(text).unwrap_or_default()
    }

    fn write(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    fn find(&self, scope: &str, id: &str, field: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.scope == scope && e.id == id && e.field == field)
    }

    fn find_mut(&mut self, scope: &str, id: &str, field: &str) -> Option<&mut Entry> {
        self.entries
            .iter_mut()
            .find(|e| e.scope == scope && e.id == id && e.field == field)
    }

    fn note(
        &mut self,
        scope: &str,
        id: &str,
        field: &str,
        value: String,
        t: i64,
        device: &str,
    ) -> bool {
        if self
            .find(scope, id, field)
            .is_some_and(|e| e.value == value)
        {
            return false;
        }
        self.next_seq += 1;
        let seq = self.next_seq;
        match self.find_mut(scope, id, field) {
            Some(entry) => {
                entry.value = value;
                entry.t = t;
                entry.device = device.to_string();
                entry.seq = seq;
            }
            None => self.entries.push(Entry {
                scope: scope.to_string(),
                id: id.to_string(),
                field: field.to_string(),
                value,
                t,
                device: device.to_string(),
                seq,
            }),
        }
        true
    }

    fn value(&self, scope: &str, id: &str, field: &str) -> Option<&str> {
        self.find(scope, id, field).map(|e| e.value.as_str())
    }

    fn complete(&self, id: &str) -> bool {
        [NAME, SYSTEM_PROMPT, CREATED_AT]
            .iter()
            .all(|field| self.find(PRESET_SCOPE, id, field).is_some())
    }

    fn preset_ids(&self) -> BTreeSet<String> {
        self.entries
            .iter()
            .filter(|e| e.scope == PRESET_SCOPE)
            .map(|e| e.id.clone())
            .collect()
    }

    fn conversation_ids(&self) -> BTreeSet<String> {
        self.entries
            .iter()
            .filter(|e| e.scope == CONVERSATION_SCOPE)
            .map(|e| e.id.clone())
            .collect()
    }
}

#[uniffi::export]
pub fn sync_fields_conversation() -> String {
    FIELDS_CONVERSATION.to_string()
}

#[uniffi::export]
pub fn synced_setting_keys() -> Vec<String> {
    SYNCED_SETTING_KEYS
        .iter()
        .map(|key| key.to_string())
        .collect()
}

#[uniffi::export]
pub fn field_write_wins(
    incoming_t: i64,
    incoming_device: String,
    held_t: i64,
    held_device: String,
) -> bool {
    (incoming_t, incoming_device) > (held_t, held_device)
}

fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn preset_fields(preset: &SyncedPreset) -> Vec<(&'static str, String)> {
    vec![
        (NAME, preset.name.clone()),
        (SYSTEM_PROMPT, preset.system_prompt.clone()),
        (MODEL_ID, json(&preset.model_id)),
        (CONNECTOR_IDS, json(&preset.connector_ids)),
        (AUTHOR, json(&preset.author)),
        (CREATED_AT, preset.created_at.to_string()),
        (
            PROVENANCE,
            json(&Provenance {
                origin: preset.origin.clone(),
                fingerprint: preset.fingerprint.clone(),
                signed_by: preset.signed_by.clone(),
                signature: preset.signature.clone(),
                exported_at: preset.exported_at,
            }),
        ),
    ]
}

#[uniffi::export]
pub fn sync_fields_note(
    ledger: String,
    state: SyncedState,
    now: i64,
    device: String,
) -> Option<String> {
    let mut held = Ledger::read(&ledger);
    let started = held.next_seq > 0;
    let now = if started { now } else { 0 };
    let mut changed = !started;
    for setting in &state.settings {
        if SYNCED_SETTING_KEYS.contains(&setting.key.as_str()) {
            changed |= held.note(
                SETTING_SCOPE,
                &setting.key,
                SETTING_FIELD,
                setting.value.clone(),
                now,
                &device,
            );
        }
    }
    let present: BTreeSet<&str> = state.presets.iter().map(|p| p.id.as_str()).collect();
    for preset in &state.presets {
        for (field, value) in preset_fields(preset) {
            changed |= held.note(PRESET_SCOPE, &preset.id, field, value, now, &device);
        }
    }
    for id in held.preset_ids() {
        let removed = held.value(PRESET_SCOPE, &id, REMOVED) == Some(REMOVED_VALUE);
        if !present.contains(id.as_str()) && !removed && held.complete(&id) {
            changed |= held.note(
                PRESET_SCOPE,
                &id,
                REMOVED,
                REMOVED_VALUE.to_string(),
                now,
                &device,
            );
        }
    }
    for title in &state.titles {
        changed |= held.note(
            CONVERSATION_SCOPE,
            &title.conversation_id,
            TITLE,
            title.title.clone(),
            now,
            &device,
        );
    }
    held.next_seq = held.next_seq.max(1);
    changed.then(|| held.write())
}

#[uniffi::export]
pub fn sync_fields_unpushed(ledger: String, device: String, after: u64) -> Vec<FieldWrite> {
    let held = Ledger::read(&ledger);
    let mut writes: Vec<FieldWrite> = held
        .entries
        .into_iter()
        .filter(|e| e.device == device && e.seq > after)
        .map(|e| FieldWrite {
            scope: e.scope,
            id: e.id,
            field: e.field,
            value: e.value,
            t: e.t,
            device: e.device,
            seq: e.seq,
        })
        .collect();
    writes.sort_by_key(|w| w.seq);
    writes
}

#[uniffi::export]
pub fn sync_fields_merge(ledger: String, incoming: Vec<FieldWrite>) -> Option<String> {
    let mut held = Ledger::read(&ledger);
    let mut changed = false;
    for write in incoming {
        match held.find_mut(&write.scope, &write.id, &write.field) {
            Some(entry) => {
                if field_write_wins(write.t, write.device.clone(), entry.t, entry.device.clone()) {
                    entry.value = write.value;
                    entry.t = write.t;
                    entry.device = write.device;
                    entry.seq = 0;
                    changed = true;
                }
            }
            None => {
                held.entries.push(Entry {
                    scope: write.scope,
                    id: write.id,
                    field: write.field,
                    value: write.value,
                    t: write.t,
                    device: write.device,
                    seq: 0,
                });
                changed = true;
            }
        }
    }
    changed.then(|| held.write())
}

fn parsed<T: for<'de> Deserialize<'de> + Default>(value: Option<&str>) -> T {
    value
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default()
}

#[uniffi::export]
pub fn sync_fields_state(ledger: String) -> SyncedState {
    let held = Ledger::read(&ledger);
    let mut state = SyncedState::default();
    for key in SYNCED_SETTING_KEYS {
        if let Some(value) = held.value(SETTING_SCOPE, key, SETTING_FIELD) {
            state.settings.push(SyncedSetting {
                key: key.to_string(),
                value: value.to_string(),
            });
        }
    }
    for id in held.preset_ids() {
        let field = |name: &str| held.value(PRESET_SCOPE, &id, name);
        if field(REMOVED) == Some(REMOVED_VALUE) {
            state.removed_presets.push(id.clone());
            continue;
        }
        if !held.complete(&id) {
            continue;
        }
        let (Some(name), Some(prompt), Some(created)) =
            (field(NAME), field(SYSTEM_PROMPT), field(CREATED_AT))
        else {
            continue;
        };
        let provenance: Provenance = parsed(field(PROVENANCE));
        state.presets.push(SyncedPreset {
            id: id.clone(),
            name: name.to_string(),
            system_prompt: prompt.to_string(),
            model_id: parsed(field(MODEL_ID)),
            connector_ids: parsed(field(CONNECTOR_IDS)),
            author: parsed(field(AUTHOR)),
            created_at: created.parse().unwrap_or_default(),
            origin: provenance.origin,
            fingerprint: provenance.fingerprint,
            signed_by: provenance.signed_by,
            signature: provenance.signature,
            exported_at: provenance.exported_at,
        });
    }
    for id in held.conversation_ids() {
        if let Some(title) = held.value(CONVERSATION_SCOPE, &id, TITLE) {
            state.titles.push(SyncedTitle {
                conversation_id: id.clone(),
                title: title.to_string(),
            });
        }
    }
    state
}

#[uniffi::export]
pub fn encode_field_write(write: FieldWrite) -> Vec<u8> {
    serde_json::to_vec(&WireWrite {
        scope: write.scope,
        id: write.id,
        field: write.field,
        value: write.value,
        t: write.t,
    })
    .unwrap_or_default()
}

#[uniffi::export]
pub fn decode_field_write(plaintext: Vec<u8>, device: String, seq: u64) -> Option<FieldWrite> {
    let wire: WireWrite = serde_json::from_slice(&plaintext).ok()?;
    Some(FieldWrite {
        scope: wire.scope,
        id: wire.id,
        field: wire.field,
        value: wire.value,
        t: wire.t,
        device,
        seq,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(id: &str, name: &str) -> SyncedPreset {
        SyncedPreset {
            id: id.into(),
            name: name.into(),
            system_prompt: "Be brief.".into(),
            model_id: Some("qwen".into()),
            connector_ids: vec!["github".into()],
            created_at: 1_700,
            ..SyncedPreset::default()
        }
    }

    fn setting(key: &str, value: &str) -> SyncedSetting {
        SyncedSetting {
            key: key.into(),
            value: value.into(),
        }
    }

    fn state(settings: Vec<SyncedSetting>, presets: Vec<SyncedPreset>) -> SyncedState {
        SyncedState {
            settings,
            presets,
            removed_presets: Vec::new(),
            titles: Vec::new(),
        }
    }

    #[test]
    fn a_conversation_title_round_trips_through_the_ledger() {
        let state = SyncedState {
            titles: vec![SyncedTitle {
                conversation_id: "c1".to_string(),
                title: "Tides".to_string(),
            }],
            ..SyncedState::default()
        };
        let ledger =
            sync_fields_note(String::new(), state, 100, "device-a".to_string()).expect("a ledger");
        let folded = sync_fields_state(ledger);
        assert_eq!(folded.titles.len(), 1);
        assert_eq!(folded.titles[0].conversation_id, "c1");
        assert_eq!(folded.titles[0].title, "Tides");
    }

    #[test]
    fn a_newer_title_write_wins_across_devices() {
        let held = sync_fields_note(
            String::new(),
            SyncedState {
                titles: vec![SyncedTitle {
                    conversation_id: "c1".to_string(),
                    title: "old name".to_string(),
                }],
                ..SyncedState::default()
            },
            100,
            "device-a".to_string(),
        )
        .expect("a ledger");
        let incoming = vec![FieldWrite {
            scope: CONVERSATION_SCOPE.to_string(),
            id: "c1".to_string(),
            field: TITLE.to_string(),
            value: "new name".to_string(),
            t: 200,
            device: "device-b".to_string(),
            seq: 1,
        }];
        let merged = sync_fields_merge(held, incoming).expect("a merge");
        let folded = sync_fields_state(merged);
        assert_eq!(folded.titles[0].title, "new name");
    }

    fn noted(ledger: &str, state: SyncedState, now: i64, device: &str) -> String {
        sync_fields_note(ledger.into(), state, now, device.into()).unwrap_or_else(|| ledger.into())
    }

    fn carried(ledger: &str, device: &str) -> Vec<FieldWrite> {
        sync_fields_unpushed(ledger.into(), device.into(), 0)
            .into_iter()
            .map(|write| {
                let seq = write.seq;
                decode_field_write(encode_field_write(write), device.into(), seq).expect("decodes")
            })
            .collect()
    }

    #[test]
    fn the_newer_write_wins_and_a_tie_breaks_by_device() {
        assert!(field_write_wins(2, "a".into(), 1, "b".into()));
        assert!(!field_write_wins(1, "z".into(), 2, "a".into()));
        assert!(field_write_wins(5, "b".into(), 5, "a".into()));
        assert!(!field_write_wins(5, "a".into(), 5, "b".into()));
        assert!(!field_write_wins(5, "a".into(), 5, "a".into()));
    }

    #[test]
    fn values_held_before_the_ledger_started_carry_time_zero() {
        let first = noted(
            "",
            state(vec![setting("appearance", "dark")], vec![]),
            900,
            "a",
        );
        let writes = sync_fields_unpushed(first.clone(), "a".into(), 0);
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].t, 0);

        let edited = noted(
            &first,
            state(vec![setting("appearance", "paper")], vec![]),
            950,
            "a",
        );
        let writes = sync_fields_unpushed(edited.clone(), "a".into(), writes[0].seq);
        assert_eq!(writes.len(), 1);
        assert_eq!((writes[0].value.as_str(), writes[0].t), ("paper", 950));
        assert_eq!(
            sync_fields_note(
                edited,
                state(vec![setting("appearance", "paper")], vec![]),
                990,
                "a".into()
            ),
            None,
            "an unchanged value writes nothing"
        );
    }

    #[test]
    fn a_device_local_setting_never_enters_the_ledger() {
        let ledger = noted(
            "",
            state(
                vec![
                    setting("lastUsedServerID", "s1"),
                    setting("syncEnabled", "1"),
                ],
                vec![],
            ),
            1,
            "a",
        );
        assert!(sync_fields_unpushed(ledger, "a".into(), 0).is_empty());
    }

    #[test]
    fn settings_and_presets_written_on_one_device_arrive_on_another() {
        let a = noted("", state(vec![], vec![]), 1, "a");
        let a = noted(
            &a,
            state(
                vec![
                    setting("appearance", "dark"),
                    setting("defaultSystemPrompt", "Terse."),
                ],
                vec![preset("p1", "Reviewer")],
            ),
            10,
            "a",
        );
        let b = noted("", state(vec![], vec![]), 1, "b");
        let b = sync_fields_merge(b, carried(&a, "a")).expect("b changes");

        let arrived = sync_fields_state(b.clone());
        assert_eq!(
            arrived.settings,
            vec![
                setting("appearance", "dark"),
                setting("defaultSystemPrompt", "Terse.")
            ]
        );
        assert_eq!(arrived.presets, vec![preset("p1", "Reviewer")]);
        assert!(
            sync_fields_unpushed(b.clone(), "b".into(), 0).is_empty(),
            "b does not push what it received"
        );
        assert_eq!(
            sync_fields_note(b, arrived, 20, "b".into()),
            None,
            "applying the state notes nothing new"
        );
    }

    #[test]
    fn two_devices_editing_different_fields_of_one_preset_keep_both_edits() {
        let base = noted("", state(vec![], vec![preset("p1", "Reviewer")]), 1, "a");
        let b = sync_fields_merge(
            noted("", state(vec![], vec![]), 1, "b"),
            carried(&base, "a"),
        )
        .unwrap();

        let mut renamed = preset("p1", "Critic");
        let a = noted(&base, state(vec![], vec![renamed.clone()]), 30, "a");
        let mut prompted = preset("p1", "Reviewer");
        prompted.system_prompt = "Be thorough.".into();
        let b = noted(&b, state(vec![], vec![prompted]), 40, "b");

        let a = sync_fields_merge(a, carried(&b, "b")).unwrap();
        let b = sync_fields_merge(b, carried(&a, "a")).unwrap();
        renamed.system_prompt = "Be thorough.".into();
        assert_eq!(sync_fields_state(a).presets, vec![renamed.clone()]);
        assert_eq!(sync_fields_state(b).presets, vec![renamed]);
    }

    #[test]
    fn the_same_field_edited_on_two_devices_keeps_the_newest_write() {
        let start = state(vec![setting("appearance", "system")], vec![]);
        let a = noted(
            &noted("", start.clone(), 1, "a"),
            state(vec![setting("appearance", "dark")], vec![]),
            50,
            "a",
        );
        let b = noted(
            &noted("", start, 1, "b"),
            state(vec![setting("appearance", "paper")], vec![]),
            40,
            "b",
        );

        let a_after = sync_fields_merge(a.clone(), carried(&b, "b"));
        assert_eq!(a_after, None, "the older write from b loses on a");
        let b_after =
            sync_fields_merge(b, carried(&a, "a")).expect("the newer write from a wins on b");
        assert_eq!(
            sync_fields_state(b_after).settings,
            vec![setting("appearance", "dark")]
        );
    }

    #[test]
    fn a_removed_preset_is_removed_on_every_device() {
        let a = noted(
            &noted("", state(vec![], vec![]), 1, "a"),
            state(vec![], vec![preset("p1", "Reviewer")]),
            5,
            "a",
        );
        let b =
            sync_fields_merge(noted("", state(vec![], vec![]), 1, "b"), carried(&a, "a")).unwrap();

        let a = noted(&a, state(vec![], vec![]), 60, "a");
        let b = sync_fields_merge(b, carried(&a, "a")).unwrap();
        let arrived = sync_fields_state(b);
        assert!(arrived.presets.is_empty());
        assert_eq!(arrived.removed_presets, vec!["p1".to_string()]);
    }

    #[test]
    fn a_preset_known_only_in_part_is_neither_shown_nor_removed() {
        let partial = FieldWrite {
            scope: PRESET_SCOPE.into(),
            id: "p9".into(),
            field: NAME.into(),
            value: "Half".into(),
            t: 5,
            device: "a".into(),
            seq: 1,
        };
        let b = sync_fields_merge(noted("", state(vec![], vec![]), 1, "b"), vec![partial]).unwrap();
        assert!(sync_fields_state(b.clone()).presets.is_empty());
        assert_eq!(
            sync_fields_note(b, state(vec![], vec![]), 9, "b".into()),
            None
        );
    }
}
