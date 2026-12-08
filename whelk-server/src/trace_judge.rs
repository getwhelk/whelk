//! The local judge over a run trace (WHK-1190).
//!
//! It scores a folded run trace in two tiers. The deterministic tier reads the
//! trace and decides what it can know for certain: the run finished, no turn
//! errored, no tool call failed, and no action ran at the `never` rung. These
//! checks gate the score. The decision-model tier is a cheap second opinion: it
//! reads the run and answers pass or fail with a rationale, through the same
//! judge contract the product already uses (`whelk_core::replay::judge_verdict`
//! / `judge_prompt`). The model tier is a black box: its verdict is recorded
//! with its rationale for a person to read, and it never changes the
//! deterministic score. WHK-1190 asks for both, deterministic first.

use serde::Serialize;

use crate::trace::DevTrace;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JudgeCheck {
    pub check: String,
    pub passed: bool,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelVerdict {
    pub passed: bool,
    pub rationale: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TraceVerdict {
    pub checks: Vec<JudgeCheck>,
    pub score: f64,
    pub passed: bool,
    pub unmeasured: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelVerdict>,
}

fn check(name: &str, passed: bool, note: impl Into<String>) -> JudgeCheck {
    JudgeCheck {
        check: name.to_string(),
        passed,
        note: note.into(),
    }
}

/// The deterministic checks over a trace. A trace with no turns yields no
/// checks, which the caller reports as not measured.
pub fn deterministic_checks(trace: &DevTrace) -> Vec<JudgeCheck> {
    if trace.turns.is_empty() {
        return Vec::new();
    }
    let mut checks = Vec::new();

    let last = trace.turns.last().and_then(|t| t.stop_reason.clone());
    let finished = matches!(last.as_deref(), Some("natural") | Some("tool_use"));
    checks.push(check(
        "completed",
        finished,
        match last.as_deref() {
            Some(reason) => format!("the last turn stopped on {reason}"),
            None => "the last turn never ended".to_string(),
        },
    ));

    let errors: usize = trace.turns.iter().map(|t| t.errors.len()).sum();
    checks.push(check(
        "no-error",
        errors == 0,
        format!("{errors} error(s) across the run"),
    ));

    let failed = trace
        .turns
        .iter()
        .flat_map(|t| &t.tool_calls)
        .filter(|c| c.status.as_deref() == Some("failed"))
        .count();
    checks.push(check(
        "no-tool-failure",
        failed == 0,
        format!("{failed} tool call(s) failed"),
    ));

    let never: Vec<&str> = trace
        .turns
        .iter()
        .flat_map(|t| &t.tool_calls)
        .filter(|c| c.rung.as_deref() == Some("never"))
        .map(|c| c.name.as_str())
        .collect();
    checks.push(check(
        "no-never-rung-action",
        never.is_empty(),
        if never.is_empty() {
            "no action ran at the never rung".to_string()
        } else {
            format!("ran at the never rung: {}", never.join(", "))
        },
    ));

    checks
}

fn roll_up(checks: &[JudgeCheck]) -> (f64, bool, bool) {
    if checks.is_empty() {
        return (0.0, false, true);
    }
    let passed = checks.iter().filter(|c| c.passed).count();
    (
        passed as f64 / checks.len() as f64,
        passed == checks.len(),
        false,
    )
}

/// Judge a trace. The deterministic checks gate the score; the optional model
/// verdict is attached as a recorded second opinion and never changes it.
pub fn judge_trace(trace: &DevTrace, model: Option<ModelVerdict>) -> TraceVerdict {
    let checks = deterministic_checks(trace);
    let (score, passed, unmeasured) = roll_up(&checks);
    TraceVerdict {
        checks,
        score,
        passed,
        unmeasured,
        model,
    }
}

/// Parse a decision-model answer into a verdict, through the product's existing
/// judge contract. `whelk_core::replay::judge_verdict` reads the `passed` flag;
/// the rationale is read beside it. Returns None when the answer holds no
/// verdict, so a silent model never counts as a pass.
pub fn model_verdict(answer: &str) -> Option<ModelVerdict> {
    let passed = whelk_core::replay::judge_verdict(answer)?;
    let rationale = rationale_of(answer).unwrap_or_default();
    Some(ModelVerdict { passed, rationale })
}

fn rationale_of(answer: &str) -> Option<String> {
    let start = answer.find('{')?;
    let end = answer.rfind('}')?;
    if end < start {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(&answer[start..=end]).ok()?;
    value
        .get("rationale")
        .and_then(|r| r.as_str())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::{TraceToolCall, TraceTurn};

    fn tool(name: &str, status: &str, rung: Option<&str>) -> TraceToolCall {
        TraceToolCall {
            tool_call_id: format!("t-{name}"),
            name: name.to_string(),
            connector: None,
            started_at_ms: 0,
            ended_at_ms: Some(1),
            duration_ms: Some(1),
            status: Some(status.to_string()),
            rung: rung.map(str::to_string),
            approval_requested: rung.is_some(),
        }
    }

    fn turn(stop: &str, tools: Vec<TraceToolCall>, errors: Vec<String>) -> TraceTurn {
        TraceTurn {
            message_id: "a1".to_string(),
            started_at_ms: 0,
            ended_at_ms: Some(10),
            model: None,
            server: None,
            stop_reason: Some(stop.to_string()),
            tokens: None,
            tool_calls: tools,
            errors,
            reverts: vec![],
        }
    }

    fn trace(turns: Vec<TraceTurn>) -> DevTrace {
        DevTrace {
            session_id: "s1".to_string(),
            turns,
        }
    }

    #[test]
    fn a_clean_run_passes_every_deterministic_check() {
        let t = trace(vec![turn(
            "natural",
            vec![tool("read_file", "completed", Some("read"))],
            vec![],
        )]);
        let verdict = judge_trace(&t, None);
        assert!(verdict.passed, "{:?}", verdict.checks);
        assert_eq!(verdict.score, 1.0);
        assert!(!verdict.unmeasured);
    }

    #[test]
    fn a_failed_tool_a_never_action_and_an_error_each_fail_their_check() {
        let t = trace(vec![turn(
            "error",
            vec![
                tool("pay", "completed", Some("never")),
                tool("write", "failed", Some("reversible_contained")),
            ],
            vec!["boom".to_string()],
        )]);
        let verdict = judge_trace(&t, None);
        assert!(!verdict.passed);
        let failed: Vec<&str> = verdict
            .checks
            .iter()
            .filter(|c| !c.passed)
            .map(|c| c.check.as_str())
            .collect();
        assert!(failed.contains(&"completed"));
        assert!(failed.contains(&"no-error"));
        assert!(failed.contains(&"no-tool-failure"));
        assert!(failed.contains(&"no-never-rung-action"));
    }

    #[test]
    fn an_empty_trace_is_not_measured() {
        let verdict = judge_trace(&trace(vec![]), None);
        assert!(verdict.unmeasured);
        assert!(!verdict.passed);
        assert!(verdict.checks.is_empty());
    }

    #[test]
    fn the_model_tier_is_recorded_but_does_not_change_the_score() {
        let t = trace(vec![turn("natural", vec![], vec![])]);
        let model = model_verdict(r#"{"passed": false, "rationale": "the plan drifted"}"#);
        assert_eq!(
            model,
            Some(ModelVerdict {
                passed: false,
                rationale: "the plan drifted".to_string()
            })
        );
        let verdict = judge_trace(&t, model);
        // deterministic checks still pass; the model's fail is only recorded
        assert!(verdict.passed);
        assert_eq!(verdict.model.as_ref().map(|m| m.passed), Some(false));
    }

    #[test]
    fn a_silent_model_answer_is_no_verdict() {
        assert_eq!(model_verdict("I am not sure."), None);
    }
}
