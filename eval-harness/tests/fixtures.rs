use eval_harness::corpus::claude_ai::parse_conversations;
use eval_harness::corpus::claude_code::parse_session;
use eval_harness::replacement::{
    load_reports, markdown, parse_catalog, read_report, same_model, scorecard, uncovered, JobBar,
    Reports, Row,
};

fn eval_path(rel: &str) -> String {
    format!("{}/../eval/{rel}", env!("CARGO_MANIFEST_DIR"))
}

fn bars() -> Vec<JobBar> {
    let text = std::fs::read_to_string(eval_path("bar.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    serde_json::from_value(value.get("jobs").unwrap().clone()).unwrap()
}

fn row<'a>(rows: &'a [Row], job: &str, model: &str) -> &'a Row {
    rows.iter()
        .find(|r| r.job == job && r.model == model)
        .expect("row")
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn replacement_reads_the_real_fixtures_and_scores() {
    let catalog_text =
        std::fs::read_to_string(eval_path("fixtures/replacement/catalog.json")).unwrap();
    let catalog = parse_catalog(&serde_json::from_str(&catalog_text).unwrap()).unwrap();
    let reports = load_reports(&[eval_path("fixtures/replacement/results")]);
    let bars = bars();

    assert_eq!(
        bars.iter().map(|b| b.job.clone()).collect::<Vec<_>>(),
        ["chat", "coding", "tool_use", "tool_schema", "review"]
    );

    let mut evals: Vec<&str> = reports.results.iter().map(|r| r.eval.as_str()).collect();
    evals.sort();
    evals.dedup();
    assert_eq!(evals, ["corpus", "replay", "tracker"]);
    assert_eq!(reports.speeds.len(), 1);

    let mut local = Reports::default();
    read_report(
        &serde_json::json!({ "taskId": "add-a-test", "harness": "whelk" }),
        "run.json",
        &mut local,
    );
    assert_eq!(local.skipped, vec!["run.json".to_string()]);

    let chat = reports
        .results
        .iter()
        .find(|r| r.eval == "corpus" && r.part == "chat")
        .unwrap();
    assert!(close(chat.score.unwrap(), 0.9));
    let coding = reports
        .results
        .iter()
        .find(|r| r.eval == "corpus" && r.part == "coding")
        .unwrap();
    assert!(coding.score.is_none());

    let big = &catalog.entries[0];
    assert!(same_model("builtin/example/Big-GGUF", big));
    assert!(same_model("llama/example/big-gguf", big));
    assert!(!same_model("example/Big", big));

    let rows = scorecard(&bars, &catalog, &reports, &[]);
    assert_eq!(rows.len(), bars.len() * catalog.entries.len());

    let coding_big = row(&rows, "coding", "example/Big-GGUF");
    assert!(close(coding_big.score.unwrap(), 0.7));
    assert_eq!(coding_big.source.as_deref(), Some("replay:coding"));
    assert!(close(coding_big.bar, 0.8));
    assert!(close(coding_big.gap.unwrap(), -0.1));
    assert!(coding_big.routed);
    assert!(coding_big.note.contains("does not show the bar met"));
    assert!(coding_big
        .speed
        .contains("chatTokensPerSecond 16.4 (>= 15, met)"));

    let chat_big = row(&rows, "chat", "example/Big-GGUF");
    assert!(close(chat_big.score.unwrap(), 0.9));
    assert!(close(chat_big.gap.unwrap(), 0.0));
    assert!(chat_big.met);
    assert!(chat_big.note.contains("add chat to meets"));

    let chat_small = row(&rows, "chat", "example/Small-GGUF");
    assert!(close(chat_small.gap.unwrap(), 0.05));
    assert!(!chat_small.met);
    assert_eq!(chat_small.note, "");
    assert_eq!(chat_small.speed, "not measured");

    let review_small = row(&rows, "review", "example/Small-GGUF");
    assert!(review_small.score.is_none());
    assert!(review_small.gap.is_none());
    assert_eq!(review_small.speed, "no bar");
    assert!(close(
        row(&rows, "tool_use", "example/Small-GGUF").gap.unwrap(),
        -0.1
    ));
    assert!(row(&rows, "tool_use", "example/Big-GGUF")
        .speed
        .contains("loopLaterTtftMs 2600 (<= 2000, short)"));

    let with_cloud = scorecard(&bars, &catalog, &reports, &["cloud/frontier".to_string()]);
    let coding_cloud = row(&with_cloud, "coding", "example/Big-GGUF");
    assert!(close(coding_cloud.cloud.unwrap(), 0.95));
    assert!(close(coding_cloud.bar, 0.9));
    assert!(close(coding_cloud.gap.unwrap(), -0.2));
    assert!(close(row(&with_cloud, "chat", "example/Big-GGUF").bar, 0.9));

    let missing = uncovered(&catalog);
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].memory, "unified");

    let md = markdown(&rows, &catalog, "2026-10-04T12:00:00.000Z");
    assert!(md.contains("| coding | 128 GB unified | `example/Big-GGUF` | 70% (replay:coding) | 80% (floor) | -10 points |"));
    assert!(md.contains("No certified model, so every job is short: 64 GB unified."));

    assert!(parse_catalog(&serde_json::json!({ "models": [] })).is_err());
}

#[test]
fn claude_code_and_claude_ai_fixtures_parse() {
    let session = std::fs::read_to_string(eval_path("fixtures/claude-code/sess-a.jsonl")).unwrap();
    let (candidates, counts) = parse_session(&session, "sess-a");
    assert!(counts.lines > 0);
    assert!(candidates
        .iter()
        .all(|c| c.kind == "coding" || c.kind == "flow"));

    let export =
        std::fs::read_to_string(eval_path("fixtures/claude-ai/conversations.json")).unwrap();
    let (chats, chat_counts) = parse_conversations(&serde_json::from_str(&export).unwrap());
    assert!(chat_counts.conversations > 0);
    assert!(chats.iter().all(|c| c.id.starts_with("ai-")));
}
