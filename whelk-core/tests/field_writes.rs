use whelk_core::field_sync::*;

const FIXTURE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/field-writes.jsonl"
));

fn lines() -> Vec<&'static str> {
    FIXTURE.lines().filter(|line| !line.is_empty()).collect()
}

#[test]
fn every_field_write_round_trips_byte_for_byte() {
    for (index, line) in lines().into_iter().enumerate() {
        let write = decode_field_write(
            line.as_bytes().to_vec(),
            "device-a".into(),
            index as u64 + 1,
        )
        .unwrap_or_else(|| panic!("line {} decodes", index + 1));
        assert_eq!(
            encode_field_write(write),
            line.as_bytes(),
            "line {}",
            index + 1
        );
    }
}

#[test]
fn the_fixture_holds_twelve_writes() {
    assert_eq!(lines().len(), 12);
}

#[test]
fn the_fixture_names_the_synced_settings_and_the_preset_fields() {
    let writes: Vec<FieldWrite> = lines()
        .into_iter()
        .map(|line| decode_field_write(line.as_bytes().to_vec(), "device-a".into(), 1).unwrap())
        .collect();
    assert_eq!(writes[0].scope, SETTING_SCOPE);
    assert_eq!(writes[0].id, "appearance");
    assert_eq!(writes[0].value, "dark");
    assert_eq!(writes[0].t, 1_759_500_000_000);
    assert_eq!(writes[0].device, "device-a");
    assert_eq!(
        writes[1].value,
        "Answer in short clauses.\nCite the record."
    );
    let settings: Vec<&str> = writes
        .iter()
        .filter(|write| write.scope == SETTING_SCOPE)
        .map(|write| write.id.as_str())
        .collect();
    assert_eq!(settings, synced_setting_keys());
    let fields: Vec<&str> = writes
        .iter()
        .filter(|write| write.scope == PRESET_SCOPE)
        .map(|write| write.field.as_str())
        .collect();
    assert_eq!(
        fields,
        [
            "name",
            "system_prompt",
            "model_id",
            "connector_ids",
            "author",
            "created_at",
            "provenance",
            "removed"
        ]
    );
    assert_eq!(sync_fields_conversation(), "whelk.fields");
}

#[test]
fn the_fixture_writes_fold_into_one_preset_and_four_settings() {
    let writes: Vec<FieldWrite> = lines()
        .into_iter()
        .filter(|line| !line.contains("\"removed\""))
        .map(|line| decode_field_write(line.as_bytes().to_vec(), "device-a".into(), 1).unwrap())
        .collect();
    let state = sync_fields_state(sync_fields_merge(String::new(), writes).unwrap());
    assert_eq!(state.settings.len(), 4);
    let preset = &state.presets[0];
    assert_eq!(preset.model_id.as_deref(), Some("qwen3.8-27b-mlx"));
    assert_eq!(preset.connector_ids, vec!["github", "fetch"]);
    assert_eq!(preset.author, None);
    assert_eq!(preset.created_at, 1_759_400_000_000);
    assert_eq!(preset.origin.as_deref(), Some("hand_made"));
    assert_eq!(preset.exported_at, Some(1_759_400_000));
}
