use crate::event::{Channel, Role, SessionEvent, StopReason, VerdictKind};
use crate::session_archive::SessionArchive;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayTurn {
    pub prompt: String,
    pub reference: String,
    #[serde(default)]
    pub tools: Vec<RecordedTool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<VerdictKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correction: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedTool {
    pub name: String,
    pub result: String,
}

pub fn script_from_archive(archive: &SessionArchive) -> Vec<ReplayTurn> {
    struct Answer {
        text: String,
        tools: Vec<RecordedTool>,
        verdict: Option<VerdictKind>,
        correction: Option<String>,
    }
    let mut answers: Vec<(String, Answer)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut tool_names: HashMap<String, (String, String)> = HashMap::new();
    for row in &archive.events {
        let Ok(event) = serde_json::from_value::<SessionEvent>(row.event.clone()) else {
            continue;
        };
        match event {
            SessionEvent::MessageStart(start) if start.role == Role::Assistant => {
                index.insert(start.message_id.0.clone(), answers.len());
                answers.push((
                    start.message_id.0.clone(),
                    Answer {
                        text: String::new(),
                        tools: Vec::new(),
                        verdict: None,
                        correction: None,
                    },
                ));
            }
            SessionEvent::MessageDelta(delta) if delta.channel == Channel::Text => {
                if let Some(&i) = index.get(&delta.message_id.0) {
                    answers[i].1.text.push_str(&delta.text);
                }
            }
            SessionEvent::ToolCallStart(start) => {
                tool_names.insert(
                    start.tool_call_id.0.clone(),
                    (start.message_id.0.clone(), start.name.clone()),
                );
            }
            SessionEvent::ToolCallEnd(end) => {
                if let Some((message, name)) = tool_names.get(&end.tool_call_id.0) {
                    if let Some(&i) = index.get(message) {
                        answers[i].1.tools.push(RecordedTool {
                            name: name.clone(),
                            result: end.result.clone().unwrap_or_default(),
                        });
                    }
                }
            }
            SessionEvent::Verdict(verdict) if verdict.tool_call_id.is_none() => {
                if let Some(&i) = index.get(&verdict.message_id.0) {
                    answers[i].1.verdict = Some(verdict.verdict);
                    answers[i].1.correction = verdict.correction.clone();
                }
            }
            _ => {}
        }
    }
    archive
        .prompts
        .iter()
        .zip(answers)
        .map(|(prompt, (_, answer))| ReplayTurn {
            prompt: prompt.clone(),
            reference: answer.text,
            tools: answer.tools,
            verdict: answer.verdict,
            correction: answer.correction,
        })
        .collect()
}

fn folded(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub fn exact_match(reference: &str, candidate: &str) -> bool {
    !reference.trim().is_empty() && folded(reference) == folded(candidate)
}

pub fn human_target(turn: &ReplayTurn) -> Option<&str> {
    match (turn.verdict, turn.correction.as_deref()) {
        (Some(VerdictKind::Corrected), Some(correction)) => Some(correction),
        (Some(VerdictKind::Accept), _) => Some(turn.reference.as_str()),
        _ => None,
    }
}

pub fn judge_prompt(prompt: &str, reference: &str, candidate: &str) -> String {
    format!(
        "You are judging one answer against a reference answer to the same request.\n\
         Answer with one JSON object and nothing else: {{\"passed\": true or false, \"rationale\": \"one sentence\"}}.\n\
         passed is true when the candidate answers the request at least as well as the reference: \
         as correct, as complete, and no less careful. Wording may differ.\n\n\
         REQUEST:\n{prompt}\n\nREFERENCE ANSWER:\n{reference}\n\nCANDIDATE ANSWER:\n{candidate}"
    )
}

pub fn judge_verdict(answer: &str) -> Option<bool> {
    let start = answer.find('{')?;
    let end = answer.rfind('}')?;
    if end < start {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(&answer[start..=end]).ok()?;
    value.get("passed")?.as_bool()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnOutcome {
    pub prompt: String,
    pub reference: String,
    pub candidate: String,
    pub exact: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judged: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human: Option<bool>,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttft_ms: Option<i64>,
    pub errored: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayReport {
    pub task: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<String>,
    pub turns: usize,
    pub errored_turns: usize,
    pub exact_match: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judged: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human: Option<f64>,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_latency_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_ttft_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Reverted hunks in the reference run and in the candidate run. WHK-1190
    /// asks a replay to report the difference in pass rate and in rollback
    /// rate; these two counts are the rollback side.
    #[serde(default)]
    pub reference_rollbacks: usize,
    #[serde(default)]
    pub candidate_rollbacks: usize,
    pub outcomes: Vec<TurnOutcome>,
}

/// Count the reverted hunks in an archive. A revert is a rollback the run had
/// to make, so more of them in a candidate than in the reference is a warning.
pub fn rollbacks_in(archive: &SessionArchive) -> usize {
    archive
        .events
        .iter()
        .filter(|row| {
            matches!(
                serde_json::from_value::<SessionEvent>(row.event.clone()),
                Ok(SessionEvent::HunkReverted(_))
            )
        })
        .count()
}

fn rate(hits: usize, over: usize) -> Option<f64> {
    (over > 0).then(|| hits as f64 / over as f64)
}

fn mean(values: impl Iterator<Item = i64>) -> Option<i64> {
    let (sum, n) = values.fold((0i64, 0i64), |(s, n), v| (s.saturating_add(v), n + 1));
    (n > 0).then(|| sum / n)
}

pub fn report(
    task: &str,
    model: &str,
    judge: Option<&str>,
    outcomes: Vec<TurnOutcome>,
) -> ReplayReport {
    let turns = outcomes.len();
    let exact = outcomes.iter().filter(|o| o.exact).count();
    let judged_over = outcomes.iter().filter(|o| o.judged.is_some()).count();
    let judged_hits = outcomes.iter().filter(|o| o.judged == Some(true)).count();
    let human_over = outcomes.iter().filter(|o| o.human.is_some()).count();
    let human_hits = outcomes.iter().filter(|o| o.human == Some(true)).count();
    let prompt_tokens: i64 = outcomes.iter().map(|o| o.prompt_tokens).sum();
    let completion_tokens: i64 = outcomes.iter().map(|o| o.completion_tokens).sum();
    ReplayReport {
        task: task.to_string(),
        model: model.to_string(),
        judge: judge.map(str::to_string),
        turns,
        errored_turns: outcomes.iter().filter(|o| o.errored).count(),
        exact_match: rate(exact, turns).unwrap_or(0.0),
        judged: rate(judged_hits, judged_over),
        human: rate(human_hits, human_over),
        prompt_tokens,
        completion_tokens,
        mean_latency_ms: mean(outcomes.iter().filter_map(|o| o.latency_ms)),
        mean_ttft_ms: mean(outcomes.iter().filter_map(|o| o.ttft_ms)),
        cost_usd: crate::pricing::estimated_spend_usd(
            Some(model.to_string()),
            prompt_tokens,
            completion_tokens,
        ),
        reference_rollbacks: 0,
        candidate_rollbacks: 0,
        outcomes,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct AnswerTiming {
    started_at: i64,
    first_text_at: Option<i64>,
    ended_at: Option<i64>,
    prompt_tokens: i64,
    completion_tokens: i64,
    errored: bool,
}

fn answer_timings(archive: &SessionArchive) -> Vec<AnswerTiming> {
    let mut timings: Vec<AnswerTiming> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for row in &archive.events {
        let Ok(event) = serde_json::from_value::<SessionEvent>(row.event.clone()) else {
            continue;
        };
        match event {
            SessionEvent::MessageStart(start) if start.role == Role::Assistant => {
                index.insert(start.message_id.0.clone(), timings.len());
                timings.push(AnswerTiming {
                    started_at: row.at,
                    ..AnswerTiming::default()
                });
            }
            SessionEvent::MessageDelta(delta) if delta.channel == Channel::Text => {
                if let Some(&i) = index.get(&delta.message_id.0) {
                    timings[i].first_text_at.get_or_insert(row.at);
                }
            }
            SessionEvent::MessageEnd(end) => {
                if let Some(&i) = index.get(&end.message_id.0) {
                    let timing = &mut timings[i];
                    timing.ended_at = Some(row.at);
                    timing.errored = end.stop_reason == StopReason::Error;
                    if let Some(usage) = end.usage {
                        timing.prompt_tokens = usage.prompt_tokens.unwrap_or(0);
                        timing.completion_tokens = usage.completion_tokens.unwrap_or(0);
                    }
                }
            }
            _ => {}
        }
    }
    timings
}

pub fn score_archives(reference: &SessionArchive, candidate: &SessionArchive) -> ReplayReport {
    let timings = answer_timings(candidate);
    let outcomes = script_from_archive(reference)
        .into_iter()
        .zip(script_from_archive(candidate))
        .enumerate()
        .map(|(i, (turn, answer))| {
            let timing = timings.get(i).cloned().unwrap_or_default();
            TurnOutcome {
                exact: exact_match(&turn.reference, &answer.reference),
                judged: None,
                human: human_target(&turn).map(|target| exact_match(target, &answer.reference)),
                prompt_tokens: timing.prompt_tokens,
                completion_tokens: timing.completion_tokens,
                latency_ms: timing.ended_at.map(|end| end - timing.started_at),
                ttft_ms: timing.first_text_at.map(|first| first - timing.started_at),
                errored: timing.errored,
                prompt: turn.prompt,
                reference: turn.reference,
                candidate: answer.reference,
            }
        })
        .collect();
    let mut report = report(
        &reference.session.model,
        &candidate.session.model,
        None,
        outcomes,
    );
    report.reference_rollbacks = rollbacks_in(reference);
    report.candidate_rollbacks = rollbacks_in(candidate);
    report
}

pub fn table(reports: &[ReplayReport]) -> String {
    let mut out = String::from(
        "task      model                        turns  exact  judged  human   tokens    latency  ttft     cost\n",
    );
    for r in reports {
        let pct = |v: Option<f64>| match v {
            Some(v) => format!("{:>5.0}%", v * 100.0),
            None => "     -".to_string(),
        };
        let ms = |v: Option<i64>| match v {
            Some(v) => format!("{v:>6}ms"),
            None => "       -".to_string(),
        };
        out.push_str(&format!(
            "{:<9} {:<28} {:>5}  {:>5}  {:>6}  {:>5}  {:>8}  {:>8}  {:>8}  {}\n",
            r.task,
            r.model.chars().take(28).collect::<String>(),
            r.turns,
            pct(Some(r.exact_match)),
            pct(r.judged),
            pct(r.human),
            r.prompt_tokens + r.completion_tokens,
            ms(r.mean_latency_ms),
            ms(r.mean_ttft_ms),
            match r.cost_usd {
                Some(cost) => format!("${cost:.4}"),
                None => "local".to_string(),
            }
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_archive::{ArchivedSession, ArchivedSessionEvent, SESSION_ARCHIVE_VERSION};

    fn archive(events: Vec<serde_json::Value>, prompts: Vec<&str>) -> SessionArchive {
        SessionArchive {
            version: SESSION_ARCHIVE_VERSION,
            exported_at_ms: 0,
            exported_from: None,
            session: ArchivedSession {
                id: "ses_1".into(),
                created_by: None,
                workspace: "/w".into(),
                model: "whelk/code".into(),
                system_prompt: None,
                policy: "writes".into(),
                created_at_ms: 0,
            },
            prompts: prompts.into_iter().map(str::to_string).collect(),
            events: events
                .into_iter()
                .enumerate()
                .map(|(i, event)| ArchivedSessionEvent {
                    seq: i as i64,
                    at: i as i64,
                    event,
                })
                .collect(),
            seals: Vec::new(),
            redacted_fields: Vec::new(),
        }
    }

    fn answered(message: &str, reverts: usize) -> Vec<serde_json::Value> {
        let mut events = vec![
            serde_json::json!({"type":"message_start","message_id":message,"role":"assistant","model":"m"}),
            serde_json::json!({"type":"message_delta","message_id":message,"channel":"text","text":"done"}),
            serde_json::json!({"type":"message_end","message_id":message,"stop_reason":"natural"}),
        ];
        for i in 0..reverts {
            events.push(
                serde_json::json!({"type":"hunk_reverted","path":format!("src/f{i}.rs"),"header":"@@ -1 +1 @@"}),
            );
        }
        events
    }

    #[test]
    fn rollbacks_in_counts_the_reverted_hunks() {
        assert_eq!(rollbacks_in(&archive(answered("a1", 0), vec!["p"])), 0);
        assert_eq!(rollbacks_in(&archive(answered("a1", 3), vec!["p"])), 3);
    }

    #[test]
    fn score_archives_reports_the_rollback_count_of_each_run() {
        let reference = archive(answered("a1", 0), vec!["do it"]);
        let candidate = archive(answered("a1", 2), vec!["do it"]);
        let report = score_archives(&reference, &candidate);
        assert_eq!(report.reference_rollbacks, 0);
        assert_eq!(
            report.candidate_rollbacks, 2,
            "the candidate rolled back twice"
        );
    }

    #[test]
    fn the_script_pairs_each_prompt_with_its_answer_its_tools_and_its_verdict() {
        let events = vec![
            serde_json::json!({"type":"message_start","message_id":"a1","role":"assistant","model":"m"}),
            serde_json::json!({"type":"tool_call_start","tool_call_id":"t1","message_id":"a1","name":"bash"}),
            serde_json::json!({"type":"tool_call_end","tool_call_id":"t1","status":"completed","result":"3 files"}),
            serde_json::json!({"type":"message_delta","message_id":"a1","channel":"text","text":"three files"}),
            serde_json::json!({"type":"message_end","message_id":"a1","stop_reason":"natural"}),
            serde_json::json!({"type":"done"}),
            serde_json::json!({"type":"verdict","message_id":"a1","verdict":"corrected","correction":"three files, two of them empty"}),
            serde_json::json!({"type":"message_start","message_id":"a2","role":"assistant","model":"m"}),
            serde_json::json!({"type":"message_delta","message_id":"a2","channel":"text","text":"ok"}),
            serde_json::json!({"type":"done"}),
        ];
        let script = script_from_archive(&archive(
            events,
            vec!["how many files", "thanks", "unanswered"],
        ));
        assert_eq!(script.len(), 2, "a prompt with no answer is left out");
        assert_eq!(script[0].prompt, "how many files");
        assert_eq!(script[0].reference, "three files");
        assert_eq!(
            script[0].tools,
            vec![RecordedTool {
                name: "bash".into(),
                result: "3 files".into()
            }]
        );
        assert_eq!(script[0].verdict, Some(VerdictKind::Corrected));
        assert_eq!(
            human_target(&script[0]),
            Some("three files, two of them empty")
        );
        assert_eq!(
            human_target(&script[1]),
            None,
            "never judged: no human target"
        );
    }

    #[test]
    fn exact_match_folds_whitespace_and_case_and_a_judge_answer_is_read_from_its_json() {
        assert!(exact_match("Three  files", "three files\n"));
        assert!(!exact_match("", ""), "an empty reference matches nothing");
        assert_eq!(
            judge_verdict("Sure. {\"passed\": true, \"rationale\": \"same\"} done"),
            Some(true)
        );
        assert_eq!(judge_verdict("I cannot say"), None);
        assert_eq!(judge_verdict("{\"passed\":\"yes\"}"), None);
    }

    #[test]
    fn the_report_rates_each_scorer_over_the_turns_it_reached() {
        let outcome = |exact: bool, judged: Option<bool>, human: Option<bool>| TurnOutcome {
            prompt: "p".into(),
            reference: "r".into(),
            candidate: "c".into(),
            exact,
            judged,
            human,
            prompt_tokens: 10,
            completion_tokens: 5,
            latency_ms: Some(100),
            ttft_ms: Some(20),
            errored: false,
        };
        let made = report(
            "code",
            "claude-sonnet",
            Some("box/qwen3"),
            vec![
                outcome(true, Some(true), Some(true)),
                outcome(false, Some(false), None),
                outcome(false, None, None),
            ],
        );
        assert_eq!(made.turns, 3);
        assert!((made.exact_match - 1.0 / 3.0).abs() < 1e-9);
        assert_eq!(made.judged, Some(0.5), "over the two the judge reached");
        assert_eq!(made.human, Some(1.0), "over the one a person judged");
        assert_eq!(made.prompt_tokens, 30);
        assert_eq!(made.mean_latency_ms, Some(100));
        assert!(made.cost_usd.is_some(), "a cloud model is priced");
        assert!(report("general", "box/qwen3", None, Vec::new())
            .cost_usd
            .is_none());
        let text = table(&[made]);
        assert!(text.lines().count() == 2 && text.contains("code"), "{text}");
    }

    #[test]
    fn two_archives_score_against_each_other_without_a_server() {
        let reference = archive(
            vec![
                serde_json::json!({"type":"message_start","message_id":"a1","role":"assistant","model":"m"}),
                serde_json::json!({"type":"message_delta","message_id":"a1","channel":"text","text":"three files"}),
                serde_json::json!({"type":"message_end","message_id":"a1","stop_reason":"natural"}),
                serde_json::json!({"type":"verdict","message_id":"a1","verdict":"corrected","correction":"three files, two empty"}),
                serde_json::json!({"type":"message_start","message_id":"a2","role":"assistant","model":"m"}),
                serde_json::json!({"type":"message_delta","message_id":"a2","channel":"text","text":"ok"}),
                serde_json::json!({"type":"message_end","message_id":"a2","stop_reason":"natural"}),
            ],
            vec!["list", "thanks"],
        );
        let mut candidate = archive(
            vec![
                serde_json::json!({"type":"message_start","message_id":"b1","role":"assistant","model":"other"}),
                serde_json::json!({"type":"message_delta","message_id":"b1","channel":"text","text":"Three files,  two empty"}),
                serde_json::json!({"type":"message_end","message_id":"b1","stop_reason":"natural","usage":{"prompt_tokens":10,"completion_tokens":4}}),
                serde_json::json!({"type":"message_start","message_id":"b2","role":"assistant","model":"other"}),
                serde_json::json!({"type":"message_delta","message_id":"b2","channel":"text","text":"sure"}),
                serde_json::json!({"type":"message_end","message_id":"b2","stop_reason":"error"}),
            ],
            vec!["list", "thanks"],
        );
        candidate.session.model = "box/other".into();

        let scored = score_archives(&reference, &candidate);
        assert_eq!(scored.task, "whelk/code");
        assert_eq!(scored.model, "box/other");
        assert_eq!(scored.turns, 2);
        assert_eq!(scored.errored_turns, 1);
        assert_eq!(scored.exact_match, 0.0);
        assert_eq!(
            scored.human,
            Some(1.0),
            "the human correction is the target where one exists"
        );
        assert_eq!(scored.prompt_tokens, 10);
        assert_eq!(scored.completion_tokens, 4);
        assert_eq!(scored.outcomes[0].latency_ms, Some(2));
        assert_eq!(scored.outcomes[0].ttft_ms, Some(1));
        assert_eq!(scored.outcomes[1].candidate, "sure");
        assert!(scored.judge.is_none());
    }
}
