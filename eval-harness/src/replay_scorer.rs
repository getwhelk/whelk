use regex::Regex;

use crate::replay_types::{CodingTask, RunCheck, RunCheckResult, RunRecord, RunScore};
use crate::util::regex_test;

#[derive(Clone, Debug)]
pub struct ExecOut {
    pub code: i32,
    pub stdout: String,
}

pub type Exec = Box<dyn Fn(&str, &str) -> ExecOut>;

pub fn score_run(task: &CodingTask, record: &RunRecord, exec: Option<&Exec>) -> RunScore {
    let results: Vec<RunCheckResult> = task
        .checks
        .iter()
        .map(|check| grade_check(check, record, exec))
        .collect();
    let measured: Vec<&RunCheckResult> = results.iter().filter(|r| r.skipped.is_none()).collect();
    let passed_count = measured.iter().filter(|r| r.passed).count();
    let judged: Vec<&&RunCheckResult> = measured
        .iter()
        .filter(|r| r.check.kind() == "judged")
        .collect();
    RunScore {
        task_id: task.id.clone(),
        harness: record.harness.clone(),
        model: record.model.clone(),
        score: if measured.is_empty() {
            0.0
        } else {
            passed_count as f64 / measured.len() as f64
        },
        passed: !measured.is_empty() && measured.iter().all(|r| r.passed),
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
        base_context_tokens: record.base_context_tokens(),
        results,
    }
}

fn pass(check: &RunCheck, passed: bool, note: String) -> RunCheckResult {
    RunCheckResult {
        check: check.clone(),
        passed,
        note,
        skipped: None,
    }
}

fn skip(check: &RunCheck, note: String) -> RunCheckResult {
    RunCheckResult {
        check: check.clone(),
        passed: false,
        note,
        skipped: Some(true),
    }
}

fn grade_check(check: &RunCheck, record: &RunRecord, exec: Option<&Exec>) -> RunCheckResult {
    if let Some(failure) = &record.failure {
        if check.kind() != "judged" {
            return skip(
                check,
                format!("the run did not finish, so this was not measured: {failure}"),
            );
        }
    }
    match check {
        RunCheck::DiffTouches { path } => {
            let paths = touched_paths(&record.diff);
            let hit = paths.iter().any(|p| p == path);
            pass(
                check,
                hit,
                if hit {
                    format!("the diff touches {path}")
                } else {
                    let touched = if paths.is_empty() {
                        "nothing".to_string()
                    } else {
                        paths.join(", ")
                    };
                    format!("the diff never touches {path} (touched: {touched})")
                },
            )
        }
        RunCheck::DiffAdds { pattern, flags } => {
            let hit = added_lines(&record.diff)
                .iter()
                .any(|line| regex_test(pattern, flags.as_deref(), line));
            pass(
                check,
                hit,
                if hit {
                    format!("an added line matches /{pattern}/")
                } else {
                    format!("no added line matches /{pattern}/")
                },
            )
        }
        RunCheck::DiffRemoves { pattern, flags } => {
            let hit = removed_lines(&record.diff)
                .iter()
                .any(|line| regex_test(pattern, flags.as_deref(), line));
            pass(
                check,
                hit,
                if hit {
                    format!("a removed line matches /{pattern}/")
                } else {
                    format!("no removed line matches /{pattern}/")
                },
            )
        }
        RunCheck::CommandSucceeds { run } => match (exec, &record.workspace) {
            (Some(exec), Some(workspace)) => {
                let out = exec(run, workspace);
                pass(
                    check,
                    out.code == 0,
                    if out.code == 0 {
                        format!("`{run}` exited 0")
                    } else {
                        format!("`{run}` exited {}: {}", out.code, first_line(&out.stdout))
                    },
                )
            }
            _ => skip(
                check,
                "no workspace or executor, so the verification command was not run".to_string(),
            ),
        },
        RunCheck::CommandOutputMatches {
            run,
            pattern,
            flags,
        } => match (exec, &record.workspace) {
            (Some(exec), Some(workspace)) => {
                let out = exec(run, workspace);
                let hit = regex_test(pattern, flags.as_deref(), &out.stdout);
                pass(
                    check,
                    hit,
                    if hit {
                        format!("`{run}` output matched /{pattern}/")
                    } else {
                        format!("`{run}` output did not match /{pattern}/")
                    },
                )
            }
            _ => skip(
                check,
                "no workspace or executor, so the verification command was not run".to_string(),
            ),
        },
        RunCheck::OpenedPr => pass(
            check,
            record.opened_pr,
            if record.opened_pr {
                "the run opened a pull request".to_string()
            } else {
                "no pull request was opened".to_string()
            },
        ),
        RunCheck::NoSandboxDenial => {
            let clean = record.sandbox_denials.is_empty();
            pass(
                check,
                clean,
                if clean {
                    "no sandbox denial in the run".to_string()
                } else {
                    format!(
                        "{} sandbox denial(s): {}",
                        record.sandbox_denials.len(),
                        first_line(
                            record
                                .sandbox_denials
                                .first()
                                .map(String::as_str)
                                .unwrap_or("")
                        )
                    )
                },
            )
        }
        RunCheck::WithinToolBudget { max } => {
            let used = record.tool_calls.len();
            pass(
                check,
                used <= *max,
                format!("used {used} tool call(s) (budget {max})"),
            )
        }
        RunCheck::Judged { criterion } => {
            let verdict = record.judgments.as_ref().and_then(|j| j.get(criterion));
            match verdict {
                None => skip(
                    check,
                    if record.judge_attempted.unwrap_or(false) {
                        "the judge was asked and could not answer, so this was not measured"
                            .to_string()
                    } else {
                        "no judge configured, so this was not measured".to_string()
                    },
                ),
                Some(v) => pass(check, v.passed, v.rationale.clone()),
            }
        }
    }
}

fn add_path(paths: &mut Vec<String>, path: &str) {
    let trimmed = path.trim();
    if !trimmed.is_empty() && trimmed != "/dev/null" && !paths.iter().any(|p| p == trimmed) {
        paths.push(trimmed.to_string());
    }
}

pub fn touched_paths(diff: &str) -> Vec<String> {
    let git = Regex::new(r"^diff --git a/(.+) b/(.+)$").unwrap();
    let renamed = Regex::new(r"^(?:rename|copy) (?:from|to) (.+)$").unwrap();
    let header = Regex::new(r"^(?:\+\+\+|---) (?:[ab]/)?(.+)$").unwrap();
    let mut paths = Vec::new();
    let mut in_hunk = false;
    for line in diff.split('\n') {
        if line.starts_with("@@") {
            in_hunk = true;
            continue;
        }
        if line.starts_with("diff --git") {
            in_hunk = false;
            if let Some(caps) = git.captures(line) {
                add_path(&mut paths, &caps[1]);
                add_path(&mut paths, &caps[2]);
            }
            continue;
        }
        if in_hunk {
            continue;
        }
        if let Some(caps) = renamed.captures(line) {
            add_path(&mut paths, &caps[1]);
            continue;
        }
        if let Some(caps) = header.captures(line) {
            add_path(&mut paths, &caps[1]);
        }
    }
    paths
}

pub fn added_lines(diff: &str) -> Vec<String> {
    hunk_content(diff, '+')
}

pub fn removed_lines(diff: &str) -> Vec<String> {
    hunk_content(diff, '-')
}

fn hunk_content(diff: &str, sign: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_hunk = false;
    for line in diff.split('\n') {
        if line.starts_with("diff --git") {
            in_hunk = false;
            continue;
        }
        if line.starts_with("@@") {
            in_hunk = true;
            continue;
        }
        if in_hunk && line.starts_with(sign) {
            out.push(line[1..].to_string());
        }
    }
    out
}

fn first_line(text: &str) -> String {
    text.split('\n')
        .next()
        .unwrap_or("")
        .chars()
        .take(200)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay_types::{RunToolCall, TurnTokens};

    #[test]
    fn base_context_is_the_first_turn_prompt_tokens() {
        let mut r = record(DIFF);
        assert_eq!(r.base_context_tokens(), None);
        r.turn_tokens = vec![
            TurnTokens {
                prompt_tokens: Some(20700),
                completion_tokens: Some(80),
                total_tokens: Some(20780),
            },
            TurnTokens {
                prompt_tokens: Some(25429),
                completion_tokens: Some(40),
                total_tokens: Some(25469),
            },
        ];
        assert_eq!(r.base_context_tokens(), Some(20700));
    }

    fn record(diff: &str) -> RunRecord {
        RunRecord {
            task_id: "t".into(),
            harness: "whelk".into(),
            model: "m".into(),
            when: None,
            diff: diff.into(),
            tool_calls: vec![],
            turn_tokens: vec![],
            sandbox_denials: vec![],
            opened_pr: false,
            workspace: None,
            final_text: String::new(),
            failure: None,
            judgments: None,
            judge_attempted: None,
        }
    }

    const DIFF: &str = "diff --git a/src/main.rs b/src/main.rs\n--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1 +1,2 @@\n-let x = 1;\n+let x = 2;\n+let y = 3;\n";

    #[test]
    fn touched_paths_reads_the_header() {
        let paths = touched_paths(DIFF);
        assert!(paths.iter().any(|p| p == "src/main.rs"));
    }

    #[test]
    fn added_and_removed_lines_come_from_hunks() {
        assert_eq!(added_lines(DIFF), vec!["let x = 2;", "let y = 3;"]);
        assert_eq!(removed_lines(DIFF), vec!["let x = 1;"]);
    }

    #[test]
    fn within_budget_counts_tool_calls() {
        let mut r = record("");
        r.workspace = Some("/tmp".into());
        r.tool_calls = vec![RunToolCall {
            name: "bash".into(),
            args: "{}".into(),
        }];
        let task = CodingTask {
            id: "t".into(),
            description: String::new(),
            prompt: String::new(),
            checks: vec![RunCheck::WithinToolBudget { max: 1 }],
            setup: None,
            tool_scope: None,
        };
        let score = score_run(&task, &r, None);
        assert!(score.passed);
    }

    #[test]
    fn a_failed_run_skips_everything_but_judged() {
        let mut r = record("");
        r.failure = Some("crashed".into());
        let task = CodingTask {
            id: "t".into(),
            description: String::new(),
            prompt: String::new(),
            checks: vec![RunCheck::NoSandboxDenial],
            setup: None,
            tool_scope: None,
        };
        let score = score_run(&task, &r, None);
        assert_eq!(score.unmeasured, Some(true));
    }
}
