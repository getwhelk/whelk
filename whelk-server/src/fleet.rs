//! Fan-out, verify, synthesize (WHK-1174). The orchestrator runs a task as a
//! fleet: it fans the work into parallel units, verifies each one on a fresh
//! context that is separate from the one that produced it, and synthesizes the
//! verified units into one result. It returns only the units that failed, not
//! the whole batch, and it caps corrections at three (ADR-0079).
//!
//! It is a layer over `children`, not a second runtime. Each producer and each
//! verifier is an ordinary child session: fresh context, the parent's tool
//! subset, and every tool call through the same blast-radius gate. The
//! orchestrator adds no autonomy and no new rung; the person's approval policy
//! reaches every unit through `limit_as_child`. WHK-872's earned promotion
//! ladder is a separate, later piece and is out of scope here.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::Value;
use whelk_core::event::ToolCallStatus;

use crate::children::{self, ChildSpec, Running};
use crate::session::Session;

pub const TOOL: &str = "fleet";

/// The most correction rounds after the first attempt.
pub const MAX_CORRECTIONS: usize = 3;

const VERDICT_TAG: &str = "VERDICT:";

pub fn tool_json() -> Value {
    serde_json::json!({
        "type": "function",
        "function": {
            "name": TOOL,
            "description": format!(
                "Run a task as a fleet: fan it into up to {max} parallel units, check each unit's result on a fresh, independent context, and return the synthesized result. \
                 A unit that fails its check is retried up to {MAX_CORRECTIONS} times with the reason it failed. \
                 Each unit and each check is a child session: give it a complete prompt and only tools you have. \
                 Use it when a wrong result is costly and an independent check is worth the extra work.",
                max = children::MAX_CHILDREN
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "units": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": children::MAX_CHILDREN,
                        "items": {
                            "type": "object",
                            "properties": {
                                "prompt": { "type": "string", "description": "The whole task for the unit." },
                                "tools": { "type": "array", "items": { "type": "string" }, "description": "The tool names the unit may use. An empty list gives it no tools." },
                                "max_rounds": { "type": "integer", "minimum": 1, "description": "The most model rounds the unit may take." },
                                "max_tokens": { "type": "integer", "minimum": 1, "description": "The most tokens the unit may use." }
                            },
                            "required": ["prompt", "tools"]
                        }
                    },
                    "verify": {
                        "type": "object",
                        "description": "How to check each unit's result. It runs on a fresh context that never saw the unit's work.",
                        "properties": {
                            "prompt": { "type": "string", "description": "How to check a result. The unit's task and its result are added for you. The check must end its reply with a line `VERDICT: PASS` or `VERDICT: FAIL: <reason>`." },
                            "tools": { "type": "array", "items": { "type": "string" }, "description": "The tools the check may use, for example to run a test. An empty list gives it no tools." },
                            "max_rounds": { "type": "integer", "minimum": 1 },
                            "max_tokens": { "type": "integer", "minimum": 1 }
                        },
                        "required": ["prompt", "tools"]
                    }
                },
                "required": ["units", "verify"]
            }
        }
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FleetSpec {
    pub units: Vec<ChildSpec>,
    pub verify: ChildSpec,
}

pub fn parse(
    args: &Value,
    offered: &HashSet<String>,
    parent_rounds: usize,
) -> Result<FleetSpec, String> {
    let Some(rows) = args.get("units").and_then(Value::as_array) else {
        return Err(format!(
            "{TOOL} needs a `units` array. Send one object for each unit, with a `prompt` and a `tools` list."
        ));
    };
    if rows.is_empty() || rows.len() > children::MAX_CHILDREN {
        return Err(format!(
            "{TOOL} takes 1 to {max} units, and this call named {}. Split the work into at most {max} parts.",
            rows.len(),
            max = children::MAX_CHILDREN
        ));
    }
    let units = rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            children::child_spec(&format!("unit {}", index + 1), row, offered, parent_rounds)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let Some(verify_row) = args.get("verify") else {
        return Err(format!(
            "{TOOL} needs a `verify` object with a `prompt` and a `tools` list. It checks each unit on a fresh context."
        ));
    };
    let verify = children::child_spec("the verify step", verify_row, offered, parent_rounds)?;
    Ok(FleetSpec { units, verify })
}

/// A verifier reads one unit's result and returns PASS, or FAIL with a reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail(String),
}

/// Read the verdict from the last `VERDICT:` line of the verifier's answer. An
/// answer with no verdict line fails closed: an unchecked unit is not a passed
/// unit.
pub fn parse_verdict(answer: &str) -> Verdict {
    for line in answer.lines().rev() {
        let trimmed = line.trim();
        if trimmed
            .get(..VERDICT_TAG.len())
            .is_none_or(|head| !head.eq_ignore_ascii_case(VERDICT_TAG))
        {
            continue;
        }
        let rest = trimmed[VERDICT_TAG.len()..].trim();
        if rest.eq_ignore_ascii_case("pass") {
            return Verdict::Pass;
        }
        let reason = rest
            .get(..4)
            .filter(|head| head.eq_ignore_ascii_case("fail"))
            .map(|_| rest[4..].trim_start_matches([':', ' ']).trim())
            .unwrap_or(rest)
            .trim();
        let reason = if reason.is_empty() {
            "the check reported a failure with no reason".to_string()
        } else {
            reason.to_string()
        };
        return Verdict::Fail(reason);
    }
    Verdict::Fail("the check returned no verdict line".to_string())
}

/// The indices of the units whose latest verdict is a failure.
pub fn select_failed(verdicts: &[Option<Verdict>]) -> Vec<usize> {
    verdicts
        .iter()
        .enumerate()
        .filter_map(|(i, v)| matches!(v, Some(Verdict::Fail(_))).then_some(i))
        .collect()
}

/// Whether to run another correction round: only while units still fail and
/// the cap is not reached.
pub fn should_continue(corrections_done: usize, any_failed: bool) -> bool {
    any_failed && corrections_done < MAX_CORRECTIONS
}

/// The prompt for a producer unit. A correction carries the reason the prior
/// attempt failed its check.
fn producer_prompt(base: &str, feedback: Option<&str>) -> String {
    match feedback {
        Some(reason) => format!(
            "{base}\n\nA previous attempt did not pass an independent check. The check said:\n{reason}\n\nFix that and do the task again."
        ),
        None => base.to_string(),
    }
}

/// The prompt for a verifier, built from the check instruction, the unit's
/// task, and the unit's result. The verifier never sees the unit's context.
fn verifier_prompt(check: &str, task: &str, result: &str) -> String {
    format!(
        "{check}\n\nThe task a worker was given:\n---\n{task}\n---\n\nThe result the worker returned:\n---\n{result}\n---\n\nCheck the result independently. Do not trust the worker's own report; check against a real signal, such as the test or the build. End your reply with one line that is exactly `VERDICT: PASS` or `VERDICT: FAIL: <short reason>`."
    )
}

/// The verdict for one unit: a producer that returned nothing fails without a
/// verifier; otherwise read the verifier's answer.
fn verdict_of(check: &Option<children::Outcome>, produced: bool) -> Verdict {
    if !produced {
        return Verdict::Fail("the unit returned no result".to_string());
    }
    match check {
        Some(o) if o.status == ToolCallStatus::Completed => {
            parse_verdict(o.answer.as_deref().unwrap_or(""))
        }
        Some(o) => Verdict::Fail(
            o.reason
                .clone()
                .unwrap_or_else(|| "the check did not finish".to_string()),
        ),
        None => Verdict::Fail("the check did not report".to_string()),
    }
}

fn synthesize(
    bases: &[ChildSpec],
    answers: &[Option<String>],
    verdicts: &[Option<Verdict>],
) -> String {
    let passed = verdicts
        .iter()
        .filter(|v| matches!(v, Some(Verdict::Pass)))
        .count();
    let failed = bases.len() - passed;
    let mut out = format!(
        "Fleet run: {} units, {passed} verified, {failed} failed.\n",
        bases.len()
    );
    if passed > 0 {
        out.push_str("\n# Verified\n");
        for (i, verdict) in verdicts.iter().enumerate() {
            if matches!(verdict, Some(Verdict::Pass)) {
                out.push_str(&format!(
                    "\n## Unit {}\n\n{}\n",
                    i + 1,
                    answers[i].as_deref().unwrap_or("").trim()
                ));
            }
        }
    }
    if failed > 0 {
        out.push_str("\n# Failed\n");
        for (i, verdict) in verdicts.iter().enumerate() {
            if let Some(Verdict::Fail(reason)) = verdict {
                out.push_str(&format!(
                    "\n## Unit {}\n\nTask: {}\n\nThe check did not pass: {}\n",
                    i + 1,
                    bases[i].prompt.trim(),
                    reason.trim()
                ));
            }
        }
    }
    out
}

pub fn run<'a>(
    parent: &'a Arc<Session>,
    tool_call_id: &'a str,
    args: &'a Value,
    offered: HashSet<String>,
    connectors: Option<HashSet<String>>,
) -> Running<'a> {
    Box::pin(start(parent, tool_call_id, args, offered, connectors))
}

async fn start(
    parent: &Arc<Session>,
    tool_call_id: &str,
    args: &Value,
    offered: HashSet<String>,
    connectors: Option<HashSet<String>>,
) -> Result<String, String> {
    let spec = parse(args, &offered, parent.tool_rounds())?;
    let bases = spec.units;
    let count = bases.len();
    let mut answers: Vec<Option<String>> = vec![None; count];
    let mut verdicts: Vec<Option<Verdict>> = vec![None; count];
    let mut todo: Vec<usize> = (0..count).collect();
    let mut corrections = 0usize;

    loop {
        let producer_specs: Vec<ChildSpec> = todo
            .iter()
            .map(|&i| {
                let feedback = match &verdicts[i] {
                    Some(Verdict::Fail(reason)) => Some(reason.as_str()),
                    _ => None,
                };
                ChildSpec {
                    prompt: producer_prompt(&bases[i].prompt, feedback),
                    tools: bases[i].tools.clone(),
                    rounds: bases[i].rounds,
                    tokens: bases[i].tokens,
                }
            })
            .collect();
        let produced =
            children::fan_out(parent, tool_call_id, &producer_specs, connectors.clone()).await?;
        for (slot, &i) in todo.iter().enumerate() {
            answers[i] = produced.outcomes[slot]
                .as_ref()
                .and_then(|o| o.answer.clone());
        }

        let verifier_specs: Vec<ChildSpec> = todo
            .iter()
            .map(|&i| {
                let result = answers[i]
                    .as_deref()
                    .unwrap_or("The unit returned no result.");
                ChildSpec {
                    prompt: verifier_prompt(&spec.verify.prompt, &bases[i].prompt, result),
                    tools: spec.verify.tools.clone(),
                    rounds: spec.verify.rounds,
                    tokens: spec.verify.tokens,
                }
            })
            .collect();
        let checked =
            children::fan_out(parent, tool_call_id, &verifier_specs, connectors.clone()).await?;
        for (slot, &i) in todo.iter().enumerate() {
            verdicts[i] = Some(verdict_of(&checked.outcomes[slot], answers[i].is_some()));
        }

        todo = select_failed(&verdicts);
        if !should_continue(corrections, !todo.is_empty()) {
            break;
        }
        corrections += 1;
    }

    Ok(synthesize(&bases, &answers, &verdicts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered() -> HashSet<String> {
        ["read_file", "grep", "run_tests"]
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn a_spec_parses_its_units_and_its_verify_step() {
        let args = serde_json::json!({
            "units": [
                { "prompt": " port the mapper ", "tools": ["read_file", "grep"], "max_rounds": 4 },
                { "prompt": "write the test", "tools": [] }
            ],
            "verify": { "prompt": "run the test and judge", "tools": ["run_tests"], "max_rounds": 2 }
        });
        let spec = parse(&args, &offered(), 8).unwrap();
        assert_eq!(spec.units.len(), 2);
        assert_eq!(spec.units[0].prompt, "port the mapper");
        assert_eq!(spec.units[0].rounds, 4);
        assert_eq!(spec.verify.tools, vec!["run_tests".to_string()]);
    }

    #[test]
    fn a_missing_verify_step_is_refused() {
        let args = serde_json::json!({ "units": [{ "prompt": "p", "tools": [] }] });
        let why = parse(&args, &offered(), 8).unwrap_err();
        assert!(why.contains("verify"), "{why}");
    }

    #[test]
    fn a_unit_tool_the_session_lacks_is_named() {
        let args = serde_json::json!({
            "units": [{ "prompt": "p", "tools": ["bash"] }],
            "verify": { "prompt": "c", "tools": [] }
        });
        let why = parse(&args, &offered(), 8).unwrap_err();
        assert!(why.contains("unit 1") && why.contains("`bash`"), "{why}");
    }

    #[test]
    fn too_many_or_no_units_are_refused() {
        let many: Vec<Value> = (0..=children::MAX_CHILDREN)
            .map(|_| serde_json::json!({ "prompt": "p", "tools": [] }))
            .collect();
        let verify = serde_json::json!({ "prompt": "c", "tools": [] });
        assert!(parse(
            &serde_json::json!({ "units": many, "verify": verify.clone() }),
            &offered(),
            8
        )
        .is_err());
        assert!(parse(
            &serde_json::json!({ "units": [], "verify": verify }),
            &offered(),
            8
        )
        .is_err());
    }

    #[test]
    fn a_pass_verdict_is_read_from_the_last_line() {
        assert_eq!(
            parse_verdict("I checked the build.\nVERDICT: PASS"),
            Verdict::Pass
        );
        assert_eq!(parse_verdict("  verdict:   pass  "), Verdict::Pass);
    }

    #[test]
    fn a_fail_verdict_keeps_its_reason() {
        assert_eq!(
            parse_verdict("ran it\nVERDICT: FAIL: the test panicked"),
            Verdict::Fail("the test panicked".to_string())
        );
        assert_eq!(
            parse_verdict("VERDICT: fail"),
            Verdict::Fail("the check reported a failure with no reason".to_string())
        );
    }

    #[test]
    fn no_verdict_line_fails_closed() {
        match parse_verdict("looks fine to me") {
            Verdict::Fail(reason) => assert!(reason.contains("no verdict")),
            Verdict::Pass => panic!("an answer with no verdict line must not pass"),
        }
    }

    #[test]
    fn the_last_verdict_line_wins() {
        assert_eq!(
            parse_verdict("VERDICT: FAIL: early\nmore work\nVERDICT: PASS"),
            Verdict::Pass
        );
    }

    #[test]
    fn select_failed_picks_only_the_failing_units() {
        let verdicts = vec![
            Some(Verdict::Pass),
            Some(Verdict::Fail("x".to_string())),
            None,
            Some(Verdict::Fail("y".to_string())),
        ];
        assert_eq!(select_failed(&verdicts), vec![1, 3]);
    }

    #[test]
    fn corrections_are_capped_at_three() {
        assert!(should_continue(0, true));
        assert!(should_continue(2, true));
        assert!(!should_continue(3, true), "the fourth round is refused");
        assert!(
            !should_continue(0, false),
            "no failures means no correction"
        );
    }

    #[test]
    fn a_producer_prompt_carries_the_check_reason_on_a_correction() {
        assert_eq!(producer_prompt("do it", None), "do it");
        let corrected = producer_prompt("do it", Some("the test failed"));
        assert!(corrected.contains("do it") && corrected.contains("the test failed"));
    }

    #[test]
    fn a_verifier_prompt_carries_the_task_the_result_and_the_verdict_rule() {
        let p = verifier_prompt("judge it", "the task", "the result");
        assert!(p.contains("the task") && p.contains("the result"));
        assert!(p.contains("VERDICT: PASS") && p.contains("VERDICT: FAIL"));
    }

    #[test]
    fn synthesis_returns_verified_answers_and_only_the_failed_units() {
        let bases = vec![
            ChildSpec {
                prompt: "first".to_string(),
                tools: vec![],
                rounds: 1,
                tokens: None,
            },
            ChildSpec {
                prompt: "second".to_string(),
                tools: vec![],
                rounds: 1,
                tokens: None,
            },
        ];
        let answers = vec![Some("the good answer".to_string()), Some("bad".to_string())];
        let verdicts = vec![
            Some(Verdict::Pass),
            Some(Verdict::Fail("it did not compile".to_string())),
        ];
        let out = synthesize(&bases, &answers, &verdicts);
        assert!(out.contains("1 units") || out.contains("2 units"));
        assert!(out.contains("the good answer"), "{out}");
        assert!(out.contains("it did not compile"), "{out}");
        assert!(
            !out.contains("## Unit 2\n\nbad"),
            "a failed unit returns its task and reason, not its unchecked answer: {out}"
        );
    }
}
