use serde_json::Value;
use whelk_core::brain::*;

fn fixture() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/brain-answers.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("json")
}

fn calls(value: &Value) -> Vec<BrainCall> {
    value
        .as_array()
        .expect("calls")
        .iter()
        .map(|call| BrainCall {
            name: call["name"].as_str().unwrap().into(),
            result: call["result"].as_str().unwrap().into(),
        })
        .collect()
}

#[test]
fn every_answer_case_reads_as_the_fixture_says() {
    let cases = fixture()["answers"].as_array().unwrap().clone();
    assert_eq!(cases.len(), 8);
    for case in cases {
        let got = brain_answer(
            case["tool"].as_str().unwrap().into(),
            case["result"].as_str().unwrap().into(),
        );
        let want: Option<BrainAnswer> = serde_json::from_value(case["expect"].clone()).unwrap();
        assert_eq!(got, want, "{}", case["name"]);
    }
}

#[test]
fn every_citation_case_maps_markers_to_facts() {
    let cases = fixture()["citations"].as_array().unwrap().clone();
    assert_eq!(cases.len(), 4);
    for case in cases {
        let got: Vec<String> =
            brain_citations(case["text"].as_str().unwrap().into(), calls(&case["calls"]))
                .into_iter()
                .map(|fact| fact.id)
                .collect();
        let want: Vec<String> = serde_json::from_value(case["expect"].clone()).unwrap();
        assert_eq!(got, want, "{}", case["name"]);
    }
}

#[test]
fn every_source_line_case_reads_as_the_fixture_says() {
    let cases = fixture()["source_lines"].as_array().unwrap().clone();
    assert_eq!(cases.len(), 3);
    for case in cases {
        let source: BrainSource = serde_json::from_value(case["source"].clone()).unwrap();
        assert_eq!(
            brain_source_line(source),
            case["expect"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn every_validity_case_reads_as_the_fixture_says() {
    let cases = fixture()["validity"].as_array().unwrap().clone();
    assert_eq!(cases.len(), 4);
    for case in cases {
        let got = fact_validity(
            case["valid_at"].as_str().map(str::to_string),
            case["invalid_at"].as_str().map(str::to_string),
        );
        assert_eq!(
            got.current,
            case["expect"]["current"].as_bool().unwrap(),
            "{}",
            case["name"]
        );
        assert_eq!(
            got.label,
            case["expect"]["label"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn every_abstain_case_reads_as_the_fixture_says() {
    let cases = fixture()["abstain"].as_array().unwrap().clone();
    assert_eq!(cases.len(), 2);
    for case in cases {
        assert_eq!(
            brain_abstain_line(case["reason"].as_str().map(str::to_string)),
            case["expect"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn a_written_answer_reads_back_unchanged() {
    let answer = BrainAnswer {
        facts: vec![BrainFact {
            id: fact_id("3F2A9C1D-0000-4000-8000-000000000000"),
            text: "The train cuts on the 1st.".into(),
            label: "open".into(),
            valid_at: None,
            invalid_at: None,
            confidence: None,
            sources: vec![BrainSource {
                source: "workspace".into(),
                ..BrainSource::default()
            }],
        }],
        entities: vec![],
        ..BrainAnswer::default()
    };
    assert_eq!(answer.facts[0].id, "3f2a9c1d");
    assert_eq!(
        brain_answer(RECALL.into(), brain_result(&answer)),
        Some(answer.clone())
    );
    assert_eq!(brain_marker("3f2a9c1d".into()), "[b:3f2a9c1d]");
}

#[test]
fn a_time_is_written_in_utc() {
    assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(rfc3339_utc(1_790_000_000), "2026-09-21T14:13:20Z");
    assert_eq!(rfc3339_utc(951_782_400), "2000-02-29T00:00:00Z");
}

#[test]
fn a_folded_answer_cites_the_recall_that_came_before_it() {
    let recall = brain_result(&BrainAnswer {
        facts: vec![BrainFact {
            id: "3f2a9c1d".into(),
            text: "The train cuts on the 1st.".into(),
            label: "open".into(),
            valid_at: None,
            invalid_at: None,
            confidence: None,
            sources: Vec::new(),
        }],
        entities: Vec::new(),
        ..BrainAnswer::default()
    });
    let lines = [
        serde_json::json!({"type":"message_start","message_id":"m1","role":"assistant"}),
        serde_json::json!({"type":"tool_call_start","tool_call_id":"t1","message_id":"m1","name":RECALL,"source":{"connector_id":SOURCE,"badged":false}}),
        serde_json::json!({"type":"tool_call_end","tool_call_id":"t1","status":"completed","result":recall}),
        serde_json::json!({"type":"message_end","message_id":"m1","stop_reason":"tool_use"}),
        serde_json::json!({"type":"message_start","message_id":"m2","role":"assistant"}),
        serde_json::json!({"type":"message_delta","message_id":"m2","channel":"text","text":"It cuts on the 1st [b:3f2a9c1d]."}),
        serde_json::json!({"type":"message_end","message_id":"m2","stop_reason":"natural"}),
    ];
    let events = lines
        .iter()
        .map(|line| whelk_core::projection::TimedEvent {
            timestamp_ms: Some(1_700_000_000_000),
            event_json: line.to_string(),
        })
        .collect();
    let folded = whelk_core::projection::fold_event_log(events);
    let state: whelk_core::projection::TranscriptState =
        serde_json::from_str(&folded).expect("a transcript");
    let calls = calls_in(&state.messages);
    assert_eq!(calls.len(), 1);
    let cited = brain_citations("It cuts on the 1st [b:3f2a9c1d].".into(), calls);
    assert_eq!(cited[0].text, "The train cuts on the 1st.");
}

#[test]
fn the_cite_instruction_holds_no_marker_a_model_could_copy() {
    let result = whelk_core::brain::brain_result(&whelk_core::brain::BrainAnswer::default());
    let calls = vec![whelk_core::brain::BrainCall {
        name: whelk_core::brain::RECALL.to_string(),
        result: result.clone(),
    }];
    assert!(whelk_core::brain::brain_citations(result, calls).is_empty());
}

#[test]
fn a_cited_entity_resolves_like_a_fact() {
    let answer = whelk_core::brain::BrainAnswer {
        facts: Vec::new(),
        entities: vec![whelk_core::brain::BrainEntity {
            id: "9f3c2a10".to_string(),
            name: "HELIOTROPE-7".to_string(),
            label: "open".to_string(),
            summary: Some("HELIOTROPE-7 is the end-to-end code word".to_string()),
        }],
        ..Default::default()
    };
    let calls = vec![whelk_core::brain::BrainCall {
        name: whelk_core::brain::RECALL.to_string(),
        result: whelk_core::brain::brain_result(&answer),
    }];
    let cited = whelk_core::brain::brain_citations(
        "The word is HELIOTROPE-7 [b:9f3c2a10].".to_string(),
        calls,
    );
    assert_eq!(cited.len(), 1);
    assert_eq!(cited[0].text, "HELIOTROPE-7 is the end-to-end code word");
    assert_eq!(cited[0].label, "open");
}

#[test]
fn an_entity_from_an_older_result_without_an_id_still_decodes() {
    let old =
        r#"{"org_brain":true,"cite":"x","facts":[],"entities":[{"name":"N","label":"open"}]}"#;
    let answer =
        whelk_core::brain::brain_answer(whelk_core::brain::RECALL.to_string(), old.to_string())
            .unwrap();
    assert_eq!(answer.entities[0].id, "");
}
