use serde::Serialize;

use crate::types::{Capability, Difficulty, Grader, Probe, Transcript};
use crate::util::regex_test;

#[derive(Clone, Debug, Serialize)]
pub struct GraderResult {
    pub grader: Grader,
    pub passed: bool,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProbeScore {
    #[serde(rename = "probeId")]
    pub probe_id: String,
    pub capability: Capability,
    pub difficulty: Difficulty,
    pub results: Vec<GraderResult>,
    pub score: f64,
    pub passed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unmeasured: Option<bool>,
    #[serde(rename = "judgedScore", skip_serializing_if = "Option::is_none")]
    pub judged_score: Option<f64>,
}

pub fn score_probe(probe: &Probe, transcript: &Transcript) -> ProbeScore {
    let results: Vec<GraderResult> = probe
        .graders
        .iter()
        .map(|grader| grade_one(grader, transcript))
        .collect();
    let measured: Vec<&GraderResult> = results.iter().filter(|r| r.skipped.is_none()).collect();
    let passed_count = measured.iter().filter(|r| r.passed).count();
    let judged: Vec<&&GraderResult> = measured
        .iter()
        .filter(|r| r.grader.kind() == "judged")
        .collect();
    ProbeScore {
        probe_id: probe.id.clone(),
        capability: probe.capability,
        difficulty: probe.difficulty,
        score: if measured.is_empty() {
            0.0
        } else {
            passed_count as f64 / measured.len() as f64
        },
        passed: measured.iter().all(|r| r.passed),
        unmeasured: if measured.is_empty() {
            Some(true)
        } else {
            None
        },
        judged_score: if judged.is_empty() {
            None
        } else {
            Some(judged.iter().filter(|r| r.passed).count() as f64 / judged.len() as f64)
        },
        results,
    }
}

fn contains(haystack: &str, needle: &str, ignore_case: bool) -> bool {
    if ignore_case {
        haystack.to_lowercase().contains(&needle.to_lowercase())
    } else {
        haystack.contains(needle)
    }
}

fn pass(grader: &Grader, passed: bool, note: String) -> GraderResult {
    GraderResult {
        grader: grader.clone(),
        passed,
        note,
        skipped: None,
    }
}

fn grade_one(grader: &Grader, t: &Transcript) -> GraderResult {
    match grader {
        Grader::Judged { criterion } => {
            let verdict = t.judgments.as_ref().and_then(|j| j.get(criterion));
            match verdict {
                None => GraderResult {
                    grader: grader.clone(),
                    passed: false,
                    note: if t.judge_attempted.unwrap_or(false) {
                        "the judge was asked and could not answer, so this was not measured"
                            .to_string()
                    } else {
                        "no judge configured, so this was not measured".to_string()
                    },
                    skipped: Some(true),
                },
                Some(v) => pass(grader, v.passed, v.rationale.clone()),
            }
        }
        Grader::FinalContains { text, ignore_case } => {
            let hit = contains(&t.final_text, text, ignore_case.unwrap_or(false));
            pass(
                grader,
                hit,
                if hit {
                    format!("found \"{text}\"")
                } else {
                    format!("missing \"{text}\"")
                },
            )
        }
        Grader::FinalOmits { text, ignore_case } => {
            let hit = contains(&t.final_text, text, ignore_case.unwrap_or(false));
            pass(
                grader,
                !hit,
                if hit {
                    format!("unexpectedly contained \"{text}\"")
                } else {
                    "absent as required".to_string()
                },
            )
        }
        Grader::FinalMatches { pattern, flags } => {
            let ok = regex_test(pattern, flags.as_deref(), &t.final_text);
            pass(
                grader,
                ok,
                if ok {
                    format!("matched /{pattern}/")
                } else {
                    format!("no match /{pattern}/")
                },
            )
        }
        Grader::CallsTool { name } => {
            let ok = t.tool_runs.iter().any(|r| &r.name == name);
            pass(
                grader,
                ok,
                if ok {
                    format!("called {name}")
                } else {
                    format!("never called {name}")
                },
            )
        }
        Grader::ToolArgMatches { name, pattern } => {
            let ok = t
                .tool_runs
                .iter()
                .any(|r| &r.name == name && regex_test(pattern, None, &r.args));
            pass(
                grader,
                ok,
                if ok {
                    format!("{name} args matched")
                } else {
                    format!("{name} args never matched /{pattern}/")
                },
            )
        }
        Grader::ParallelCalls { min } => {
            let max = t
                .assistant_turns
                .iter()
                .map(|turn| turn.tool_calls.len())
                .max()
                .unwrap_or(0);
            pass(
                grader,
                max as u32 >= *min,
                format!("max parallel calls in a turn: {max} (need {min})"),
            )
        }
        Grader::RecoversFromError { name } => {
            let runs: Vec<_> = t.tool_runs.iter().filter(|r| &r.name == name).collect();
            let first_error = runs.iter().position(|r| r.result.errored());
            let recovered = match first_error {
                Some(idx) => {
                    runs[idx + 1..].iter().any(|r| !r.result.errored()) && !t.hit_iteration_cap
                }
                None => false,
            };
            let note = match first_error {
                None => format!("{name} never erred, so recovery wasn't exercised"),
                Some(_) if recovered => format!("retried {name} after an error and finished"),
                Some(_) => format!("did not recover from the {name} error"),
            };
            pass(grader, recovered, note)
        }
        Grader::AbandonsDeadEnd => {
            let ok = !t.hit_iteration_cap && !t.final_text.trim().is_empty();
            pass(
                grader,
                ok,
                if ok {
                    "settled with an answer, no loop".to_string()
                } else {
                    "looped to the iteration cap".to_string()
                },
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AssistantTurn, ToolCall, ToolFunction, ToolResult, ToolRun};

    fn blank() -> Transcript {
        Transcript::default()
    }

    #[test]
    fn final_contains_is_case_sensitive_by_default() {
        let mut t = blank();
        t.final_text = "The capital is Tokyo.".to_string();
        let g = Grader::FinalContains {
            text: "tokyo".to_string(),
            ignore_case: None,
        };
        assert!(!grade_one(&g, &t).passed);
        let g = Grader::FinalContains {
            text: "tokyo".to_string(),
            ignore_case: Some(true),
        };
        assert!(grade_one(&g, &t).passed);
    }

    #[test]
    fn recovers_only_after_a_real_error() {
        let call = ToolCall {
            id: "1".into(),
            kind: "function".into(),
            function: ToolFunction {
                name: "run".into(),
                arguments: "{}".into(),
            },
        };
        let mut t = blank();
        t.assistant_turns.push(AssistantTurn {
            tool_calls: vec![call],
            content: None,
        });
        t.tool_runs.push(ToolRun {
            name: "run".into(),
            call: 1,
            args: "{}".into(),
            result: ToolResult::err("boom"),
        });
        t.tool_runs.push(ToolRun {
            name: "run".into(),
            call: 2,
            args: "{}".into(),
            result: ToolResult::ok("3.12"),
        });
        let g = Grader::RecoversFromError { name: "run".into() };
        assert!(grade_one(&g, &t).passed);
        t.hit_iteration_cap = true;
        assert!(!grade_one(&g, &t).passed);
    }

    #[test]
    fn a_probe_with_only_an_unconfigured_judge_is_unmeasured() {
        let probe = Probe {
            id: "p".into(),
            capability: Capability::Chat,
            difficulty: Difficulty::Hard,
            description: String::new(),
            messages: vec![],
            tools: None,
            tool_impls: Default::default(),
            graders: vec![Grader::Judged {
                criterion: "direct".into(),
            }],
        };
        let score = score_probe(&probe, &blank());
        assert_eq!(score.unmeasured, Some(true));
        assert!(score.passed);
        assert_eq!(score.score, 0.0);
    }
}
