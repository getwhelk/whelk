use serde_json::{json, Value};
use whelk_core::change_set::*;

fn fixture() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/change-set.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("json")
}

fn row_json(row: &ChangeRow) -> Value {
    json!({
        "path": row.path,
        "name": row.name,
        "depth": row.depth,
        "folder": row.folder,
        "status": row.status,
        "stage": row.stage.wire(),
    })
}

#[test]
fn the_porcelain_parses_to_the_change_set_files() {
    let fixture = fixture();
    let files = parse_porcelain(fixture["porcelain"].as_str().unwrap());
    assert_eq!(
        serde_json::to_value(&files).unwrap(),
        fixture["change_set"]["files"]
    );
}

#[test]
fn the_change_set_folds_to_the_tree_rows() {
    let fixture = fixture();
    let set = decode_change_set(fixture["change_set"].to_string()).expect("decodes");
    assert_eq!(set.branch.as_deref(), Some("feature/changes"));
    assert_eq!(set.repo.as_deref(), Some("owner/name"));
    let rows: Vec<Value> = change_rows(set.files).iter().map(row_json).collect();
    assert_eq!(rows.len(), 10);
    assert_eq!(Value::Array(rows), fixture["rows"]);
}

#[test]
fn the_patch_splits_into_the_fixture_hunks() {
    let fixture = fixture();
    let hunks =
        whelk_core::diff::split_hunks(fixture["hunks"]["patch"].as_str().unwrap().to_string());
    let split = fixture["hunks"]["split"].as_array().unwrap();
    assert_eq!(hunks.len(), split.len());
    for (hunk, want) in hunks.iter().zip(split) {
        assert_eq!(hunk.index as u64, want["index"].as_u64().unwrap());
        assert_eq!(hunk.header, want["header"].as_str().unwrap());
        assert_eq!(hunk.additions as u64, want["additions"].as_u64().unwrap());
        assert_eq!(hunk.deletions as u64, want["deletions"].as_u64().unwrap());
        assert!(hunk.patch.starts_with("diff --git a/src/a.rs"));
        assert!(hunk.patch.contains(hunk.header.as_str()));
    }
}

#[test]
fn the_refs_listing_decodes_and_filters() {
    let fixture = fixture();
    let refs = decode_refs(fixture["refs"]["listing"].to_string()).expect("decodes");
    assert_eq!(
        serde_json::to_value(&refs).unwrap(),
        fixture["refs"]["decoded"]
    );
    let current = refs.iter().find(|r| r.current).expect("one is current");
    assert_eq!(current.name, "feature/changes");

    for key in ["filter", "filter_path"] {
        let query = fixture["refs"][key]["query"].as_str().unwrap().to_string();
        let got: Vec<String> = filter_refs(refs.clone(), query)
            .into_iter()
            .map(|r| r.name)
            .collect();
        let want: Vec<String> = fixture["refs"][key]["names"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert_eq!(got, want, "filter {key}");
    }
    assert_eq!(
        filter_refs(refs.clone(), "   ".to_string()).len(),
        refs.len()
    );
}

#[test]
fn a_body_that_is_not_a_change_set_decodes_to_none() {
    assert_eq!(decode_change_set("not json".to_string()), None);
    assert_eq!(
        decode_change_set(r#"{"files":[],"reason":"not a repository"}"#.to_string())
            .and_then(|set| set.reason),
        Some("not a repository".to_string())
    );
}
