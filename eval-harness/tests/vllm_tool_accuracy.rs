use std::path::PathBuf;

use serde_json::Value;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace root is the parent of eval-harness")
        .to_path_buf()
}

fn read(path: &str) -> String {
    let full = root().join(path);
    std::fs::read_to_string(&full).unwrap_or_else(|why| panic!("read {}: {why}", full.display()))
}

fn pinned_version() -> String {
    read("whelk-server/vllm.pin")
        .lines()
        .find_map(|line| line.strip_prefix("VLLM_VERSION=").map(str::trim))
        .expect("whelk-server/vllm.pin sets VLLM_VERSION")
        .to_string()
}

fn measured_accuracy(samples: &[Value]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let matched = samples
        .iter()
        .filter(|sample| {
            let arguments = &sample["arguments"];
            let schema = &sample["schema"];
            whelk_core::tool_schema::validate_arguments(arguments, schema).is_ok()
        })
        .count();
    matched as f64 / samples.len() as f64
}

#[test]
fn the_recorded_accuracy_is_above_the_bar_for_the_pinned_version() {
    let record: Value = serde_json::from_str(&read("eval-harness/vllm-tool-accuracy.json"))
        .expect("the record is JSON");
    let bar = record["bar"].as_f64().expect("the record sets a bar");
    let claimed = record["measured"]
        .as_f64()
        .expect("the record sets measured");
    let version = record["vllm_version"]
        .as_str()
        .expect("the record names a version");
    let samples = record["samples"]
        .as_array()
        .expect("the record has samples");

    assert_eq!(
        version,
        pinned_version(),
        "the record is for a different vLLM version than whelk-server/vllm.pin, so rerun the \
         schema-accuracy runner for the pinned version and write a new record"
    );

    let computed = measured_accuracy(samples);
    assert!(
        (computed - claimed).abs() < 1e-9,
        "the samples score {computed}, but the record claims {claimed}; the record is stale"
    );
    assert!(
        claimed >= bar,
        "tool-call accuracy {claimed} dropped below the good-enough bar {bar} on vLLM {version}; \
         turn constrained decoding on, or hold the pin at the last good version"
    );
}

#[test]
fn the_operator_page_names_the_pinned_version() {
    let page = read("docs/vllm.md");
    let version = pinned_version();
    assert!(
        page.contains(&version),
        "docs/vllm.md must name the pinned vLLM version {version}"
    );
}
