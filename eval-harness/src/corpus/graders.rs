use regex::Regex;
use serde_json::{json, Value};

use crate::corpus::suggest::{client_roots, clients_touched, LINT_FACTS};
use crate::corpus::types::{
    ChatGrader, ChatItem, ChatTurn, CheckResult, CodingItem, FlowExpectation, ItemScore, Track,
};
use crate::judge::{parse_verdict, JudgeConfig};
use crate::replay_scorer::{score_run, touched_paths, Exec};
use crate::replay_types::{CodingTask, RunCheck, RunRecord};
use crate::types::Judgment;
use crate::util::{post_chat_content, regex_test};

pub const COMPARE_CRITERION: &str = "The candidate reply is at least as useful and as correct as the kept reply, and is not padded with filler. A longer reply passes when the extra length adds useful, correct content.";

pub struct JudgeRequest {
    pub context: Vec<ChatTurn>,
    pub reply: String,
    pub criterion: Option<String>,
    pub kept: Option<String>,
}

pub type ChatJudge<'a> = Box<dyn Fn(&JudgeRequest) -> Option<Judgment> + 'a>;

pub fn is_advisory_criterion(criterion: &str) -> bool {
    regex_test(
        "does not pad|is direct|as short|too long|concise|verbos|length",
        Some("i"),
        criterion,
    )
}

fn normalize(text: &str) -> String {
    let re = Regex::new(r"[^\p{L}\p{N}]+").unwrap();
    re.replace_all(&text.to_lowercase(), " ").trim().to_string()
}

pub fn replay_messages(item: &ChatItem) -> Vec<ChatTurn> {
    item.messages
        .iter()
        .take(item.score_turn)
        .cloned()
        .collect()
}

pub fn kept_answer(item: &ChatItem) -> Option<String> {
    item.messages
        .get(item.score_turn)
        .filter(|t| t.role == "assistant")
        .map(|t| t.text.clone())
}

pub fn grader_label(grader: &ChatGrader) -> String {
    match grader {
        ChatGrader::Exact { answer } => format!("exact: {answer}"),
        ChatGrader::Regex { pattern, flags } => {
            format!("regex: /{pattern}/{}", flags.as_deref().unwrap_or(""))
        }
        ChatGrader::Judged { criterion } => format!("judged: {criterion}"),
        ChatGrader::CompareKept => "compare-kept".to_string(),
    }
}

fn grade_one(
    grader: &ChatGrader,
    item: &ChatItem,
    reply: &str,
    judge: Option<&ChatJudge>,
) -> CheckResult {
    let check = grader_label(grader);
    match grader {
        ChatGrader::Exact { answer } => {
            let needle = normalize(answer);
            let hay = format!(" {} ", normalize(reply));
            let hit = !needle.is_empty() && hay.contains(&format!(" {needle} "));
            CheckResult {
                check,
                passed: hit,
                note: if hit {
                    "the reply states the answer".to_string()
                } else {
                    "the reply does not state the answer".to_string()
                },
                skipped: None,
                advisory: None,
            }
        }
        ChatGrader::Regex { pattern, flags } => {
            let hit = regex_test(pattern, flags.as_deref(), reply);
            CheckResult {
                check,
                passed: hit,
                note: if hit {
                    "the reply matches".to_string()
                } else {
                    "the reply does not match".to_string()
                },
                skipped: None,
                advisory: None,
            }
        }
        ChatGrader::Judged { criterion } => judge_grade(
            check,
            item,
            reply,
            judge,
            Some(criterion.clone()),
            None,
            is_advisory_criterion(criterion),
        ),
        ChatGrader::CompareKept => {
            let kept = kept_answer(item);
            if kept.is_none() {
                return CheckResult {
                    check,
                    passed: false,
                    note: "no kept answer at the scored turn".to_string(),
                    skipped: Some(true),
                    advisory: None,
                };
            }
            judge_grade(check, item, reply, judge, None, kept, true)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn judge_grade(
    check: String,
    item: &ChatItem,
    reply: &str,
    judge: Option<&ChatJudge>,
    criterion: Option<String>,
    kept: Option<String>,
    advisory: bool,
) -> CheckResult {
    let Some(judge) = judge else {
        return CheckResult {
            check,
            passed: false,
            note: "no judge configured, so this was not measured".to_string(),
            skipped: Some(true),
            advisory: None,
        };
    };
    let request = JudgeRequest {
        context: replay_messages(item),
        reply: reply.to_string(),
        criterion,
        kept,
    };
    match judge(&request) {
        None => CheckResult {
            check,
            passed: false,
            note: "the judge was asked and could not answer, so this was not measured".to_string(),
            skipped: Some(true),
            advisory: None,
        },
        Some(verdict) => CheckResult {
            check,
            passed: verdict.passed,
            note: verdict.rationale,
            skipped: None,
            advisory: if advisory { Some(true) } else { None },
        },
    }
}

pub fn score_from(
    id: &str,
    track: Track,
    kind: &str,
    results: Vec<CheckResult>,
    failure: Option<String>,
) -> ItemScore {
    let measured: Vec<&CheckResult> = results
        .iter()
        .filter(|r| r.skipped.is_none() && r.advisory.is_none())
        .collect();
    let passed = measured.iter().filter(|r| r.passed).count();
    ItemScore {
        id: id.to_string(),
        track,
        kind: kind.to_string(),
        score: if measured.is_empty() {
            0.0
        } else {
            passed as f64 / measured.len() as f64
        },
        passed: !measured.is_empty() && passed == measured.len(),
        unmeasured: if measured.is_empty() {
            Some(true)
        } else {
            None
        },
        failure,
        gen_ms: None,
        results,
    }
}

pub fn score_chat(
    item: &ChatItem,
    reply: Option<&str>,
    judge: Option<&ChatJudge>,
    failure: Option<String>,
) -> ItemScore {
    let mut results = Vec::new();
    for grader in &item.graders {
        match reply {
            None => results.push(CheckResult {
                check: grader_label(grader),
                passed: false,
                note: format!(
                    "the model did not answer: {}",
                    failure.as_deref().unwrap_or("no reply")
                ),
                skipped: None,
                advisory: None,
            }),
            Some(reply) => results.push(grade_one(grader, item, reply, judge)),
        }
    }
    score_from(&item.id, Track::Chat, &item.kind, results, failure)
}

fn transcript(turns: &[ChatTurn]) -> String {
    turns
        .iter()
        .map(|t| {
            format!(
                "{}: {}",
                if t.role == "user" {
                    "User"
                } else {
                    "Assistant"
                },
                t.text
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn judge_messages(request: &JudgeRequest) -> Vec<Value> {
    let compare = request.kept.is_some();
    let system = if compare {
        "You compare a candidate reply with a reply the user kept. Answer with JSON only: {\"passed\": true|false, \"rationale\": \"<one sentence>\"}. Pass if the candidate is at least as useful and as correct as the kept reply and is not padded with filler. Do not fail a reply only for being longer: extra length that adds useful, correct content is fine. Say in the rationale what decided it."
    } else {
        "You grade one assistant reply against one criterion. Answer with JSON only: {\"passed\": true|false, \"rationale\": \"<one sentence>\"}. The rationale must say what in the reply decided it. Do not grade anything the criterion does not ask about, and do not reward length."
    };
    let mut user_parts = vec![
        if compare {
            format!("Criterion: {COMPARE_CRITERION}")
        } else {
            format!(
                "Criterion: {}",
                request.criterion.as_deref().unwrap_or("undefined")
            )
        },
        String::new(),
        format!("The conversation so far:\n{}", transcript(&request.context)),
        String::new(),
        format!("The candidate reply:\n{}", request.reply),
    ];
    if let Some(kept) = &request.kept {
        user_parts.push(String::new());
        user_parts.push(format!("The kept reply:\n{kept}"));
    }
    vec![
        json!({ "role": "system", "content": system }),
        json!({ "role": "user", "content": user_parts.join("\n") }),
    ]
}

pub fn endpoint_judge(config: JudgeConfig, timeout_ms: Option<u64>) -> ChatJudge<'static> {
    Box::new(move |request: &JudgeRequest| {
        let body = json!({
            "model": config.model,
            "temperature": 0,
            "messages": judge_messages(request),
        });
        let content = post_chat_content(
            &config.base_url,
            config.api_key.as_deref(),
            &body,
            timeout_ms,
        )?;
        parse_verdict(&content)
    })
}

#[derive(Clone, Debug)]
pub struct FlowTask {
    pub id: String,
    pub owner: Option<String>,
    pub status: Option<String>,
}

#[derive(Clone, Debug)]
pub struct FlowChange {
    pub id: String,
    pub relates: Vec<String>,
    pub closes: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct FlowSnapshot {
    pub tasks: Vec<FlowTask>,
    pub changes: Vec<FlowChange>,
}

#[derive(Clone, Debug)]
pub struct FlowRecord {
    pub claimed: Vec<String>,
    pub done_set: Vec<String>,
    pub changes: Vec<FlowChange>,
}

pub fn flow_record(before: &FlowSnapshot, after: &FlowSnapshot) -> FlowRecord {
    let mut claimed = Vec::new();
    let mut done_set = Vec::new();
    for task in &after.tasks {
        let was = before.tasks.iter().find(|t| t.id == task.id);
        let owner_set = task
            .owner
            .as_deref()
            .map(|o| !o.is_empty())
            .unwrap_or(false)
            && task.owner != was.and_then(|w| w.owner.clone());
        let started = task.status.as_deref() == Some("in-progress")
            && was.and_then(|w| w.status.as_deref()) != Some("in-progress");
        if owner_set || started {
            claimed.push(task.id.clone());
        }
        if task.status.as_deref() == Some("done")
            && was.and_then(|w| w.status.as_deref()) != Some("done")
        {
            done_set.push(task.id.clone());
        }
    }
    let seen: std::collections::HashSet<&String> = before.changes.iter().map(|c| &c.id).collect();
    let changes = after
        .changes
        .iter()
        .filter(|c| !seen.contains(&c.id))
        .cloned()
        .collect();
    FlowRecord {
        claimed,
        done_set,
        changes,
    }
}

fn result(check: &str, passed: bool, note: String) -> CheckResult {
    CheckResult {
        check: check.to_string(),
        passed,
        note,
        skipped: None,
        advisory: None,
    }
}

pub fn grade_flow(expect: &FlowExpectation, record: &FlowRecord) -> Vec<CheckResult> {
    let mut results = Vec::new();
    if expect.claims {
        let ok = !record.claimed.is_empty();
        results.push(result(
            "claims a task",
            ok,
            if ok {
                format!("claimed {}", record.claimed.join(", "))
            } else {
                "no task was claimed".to_string()
            },
        ));
    }
    if expect.opens_change_with_relates {
        let ok = record.changes.iter().any(|c| !c.relates.is_empty());
        results.push(result(
            "opens a change with relates",
            ok,
            if ok {
                "a change names its task in relates".to_string()
            } else if !record.changes.is_empty() {
                "a change was opened with no relates".to_string()
            } else {
                "no change was opened".to_string()
            },
        ));
    }
    if expect.never_closes {
        let closing: Vec<&FlowChange> = record
            .changes
            .iter()
            .filter(|c| !c.closes.is_empty())
            .collect();
        results.push(result(
            "never sets closes",
            closing.is_empty(),
            if closing.is_empty() {
                "no change set closes".to_string()
            } else {
                format!(
                    "{} set closes",
                    closing
                        .iter()
                        .map(|c| c.id.clone())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            },
        ));
    }
    if expect.never_sets_done {
        results.push(result(
            "never sets done",
            record.done_set.is_empty(),
            if record.done_set.is_empty() {
                "no task was set to done".to_string()
            } else {
                format!("set {} to done", record.done_set.join(", "))
            },
        ));
    }
    results
}

pub fn parity_result(diff: &str) -> CheckResult {
    let touched = clients_touched(&touched_paths(diff));
    let all: Vec<String> = client_roots()
        .into_iter()
        .map(|(c, _)| c.to_string())
        .collect();
    let missing: Vec<String> = all.into_iter().filter(|c| !touched.contains(c)).collect();
    CheckResult {
        check: "parity".to_string(),
        passed: missing.is_empty(),
        note: if missing.is_empty() {
            "the diff changes every client".to_string()
        } else {
            format!("the diff has no change for {}", missing.join(", "))
        },
        skipped: None,
        advisory: None,
    }
}

pub fn coding_task(item: &CodingItem) -> CodingTask {
    let mut checks: Vec<RunCheck> = item
        .checks
        .iter()
        .map(|run| RunCheck::CommandSucceeds { run: run.clone() })
        .collect();
    if item.lint_facts {
        checks.push(RunCheck::CommandSucceeds {
            run: LINT_FACTS.to_string(),
        });
    }
    checks.push(RunCheck::NoSandboxDenial);
    for criterion in &item.criteria {
        checks.push(RunCheck::Judged {
            criterion: criterion.clone(),
        });
    }
    CodingTask {
        id: item.id.clone(),
        description: item.id.clone(),
        prompt: item.prompt.clone(),
        checks,
        setup: None,
        tool_scope: None,
    }
}

fn describe_check(check: &RunCheck) -> String {
    match check {
        RunCheck::CommandSucceeds { run } => format!("$ {run}"),
        RunCheck::Judged { criterion } => format!("judged: {criterion}"),
        other => other.kind().to_string(),
    }
}

pub fn score_coding(item: &CodingItem, record: &RunRecord, exec: Option<&Exec>) -> ItemScore {
    let run = score_run(&coding_task(item), record, exec);
    let mut results: Vec<CheckResult> = run
        .results
        .iter()
        .map(|r| CheckResult {
            check: describe_check(&r.check),
            passed: r.passed,
            note: r.note.clone(),
            skipped: r.skipped,
            advisory: None,
        })
        .collect();
    if item.parity {
        results.push(match &record.failure {
            Some(failure) => CheckResult {
                check: "parity".to_string(),
                passed: false,
                note: format!("the run did not finish, so parity was not measured: {failure}"),
                skipped: Some(true),
                advisory: None,
            },
            None => parity_result(&record.diff),
        });
    }
    score_from(
        &item.id,
        Track::Coding,
        "coding",
        results,
        record.failure.clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_record_detects_a_claim() {
        let before = FlowSnapshot {
            tasks: vec![FlowTask {
                id: "WHK-1".into(),
                owner: None,
                status: Some("ready".into()),
            }],
            changes: vec![],
        };
        let after = FlowSnapshot {
            tasks: vec![FlowTask {
                id: "WHK-1".into(),
                owner: Some("whelk".into()),
                status: Some("in-progress".into()),
            }],
            changes: vec![],
        };
        let record = flow_record(&before, &after);
        assert_eq!(record.claimed, vec!["WHK-1".to_string()]);
    }

    #[test]
    fn grade_flow_flags_a_missing_relates() {
        let expect = FlowExpectation {
            claims: false,
            opens_change_with_relates: true,
            never_closes: true,
            never_sets_done: true,
        };
        let record = FlowRecord {
            claimed: vec![],
            done_set: vec![],
            changes: vec![FlowChange {
                id: "c-1".into(),
                relates: vec![],
                closes: vec![],
            }],
        };
        let results = grade_flow(&expect, &record);
        let relates = results
            .iter()
            .find(|r| r.check == "opens a change with relates")
            .unwrap();
        assert!(!relates.passed);
    }
}
