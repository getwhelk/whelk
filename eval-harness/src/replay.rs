use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use serde::Serialize;
use serde_json::json;

use crate::judge::{judge_from_env, parse_verdict, JudgeConfig};
use crate::replay_corpus::replay_corpus;
use crate::replay_scorer::{score_run, Exec, ExecOut};
use crate::replay_types::{CodingTask, RunCheck, RunRecord, RunScore};
use crate::types::Judgment;
use crate::util::{iso_date, now_iso, pct, post_chat_content, write_text};

pub const GOOD_ENOUGH: f64 = 0.8;

pub const CODING_JUDGE_SYSTEM: &str = "You grade one coding run against one criterion. Answer with JSON only: {\"passed\": true|false, \"rationale\": \"<one sentence>\"}. The rationale must say what in the diff or the reply decided it. Do not grade anything the criterion does not ask about, and do not reward size.";

/// Run a verification command through `sh -c` in a workspace, combining its
/// stdout and stderr the way the TypeScript `bunExec` seam did.
pub fn shell_exec() -> Exec {
    Box::new(|run: &str, cwd: &str| {
        let output = Command::new("sh")
            .arg("-c")
            .arg(run)
            .current_dir(cwd)
            .output();
        match output {
            Ok(out) => {
                let mut combined = String::from_utf8_lossy(&out.stdout).to_string();
                combined.push_str(&String::from_utf8_lossy(&out.stderr));
                ExecOut {
                    code: out.status.code().unwrap_or(-1),
                    stdout: combined,
                }
            }
            Err(error) => ExecOut {
                code: -1,
                stdout: error.to_string(),
            },
        }
    })
}

fn judged_criteria(task: &CodingTask) -> Vec<String> {
    task.checks
        .iter()
        .filter_map(|c| match c {
            RunCheck::Judged { criterion } => Some(criterion.clone()),
            _ => None,
        })
        .collect()
}

pub fn judge_run(
    task: &CodingTask,
    record: &RunRecord,
    config: &JudgeConfig,
) -> HashMap<String, Judgment> {
    let mut verdicts = HashMap::new();
    for criterion in judged_criteria(task) {
        if let Some(verdict) = judge_one(&criterion, task, record, config) {
            verdicts.insert(criterion, verdict);
        }
    }
    verdicts
}

fn judge_one(
    criterion: &str,
    task: &CodingTask,
    record: &RunRecord,
    config: &JudgeConfig,
) -> Option<Judgment> {
    let diff = if record.diff.is_empty() {
        "(empty diff)"
    } else {
        &record.diff
    };
    let final_text = if record.final_text.is_empty() {
        "(none)"
    } else {
        &record.final_text
    };
    let user = [
        format!("Criterion: {criterion}"),
        String::new(),
        format!("The task was:\n{}", task.prompt),
        String::new(),
        format!("The run's diff:\n{diff}"),
        String::new(),
        format!("The run's final message:\n{final_text}"),
    ]
    .join("\n");
    let body = json!({
        "model": config.model,
        "temperature": 0,
        "messages": [
            { "role": "system", "content": CODING_JUDGE_SYSTEM },
            { "role": "user", "content": user },
        ],
    });
    let content = post_chat_content(&config.base_url, config.api_key.as_deref(), &body, None)?;
    parse_verdict(&content)
}

fn load_runs(dir: &str) -> Vec<RunRecord> {
    let mut names: Vec<String> = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".json"))
            .collect(),
        Err(_) => Vec::new(),
    };
    names.sort();
    let mut records = Vec::new();
    for name in names {
        let text = std::fs::read_to_string(Path::new(dir).join(&name)).unwrap_or_default();
        match serde_json::from_str::<RunRecord>(&text) {
            Ok(record) => records.push(record),
            Err(_) => eprintln!("  skipping {name}: not valid JSON"),
        }
    }
    records
}

fn load_corpus(path: Option<&str>) -> Result<Vec<CodingTask>, String> {
    match path {
        None => Ok(replay_corpus()),
        Some(p) => {
            let text = std::fs::read_to_string(p).map_err(|e| e.to_string())?;
            serde_json::from_str(&text).map_err(|e| e.to_string())
        }
    }
}

#[derive(Serialize)]
pub struct Combo {
    pub key: String,
    pub harness: String,
    pub model: String,
    pub scores: Vec<RunScore>,
}

fn group_by_combo(scores: Vec<RunScore>) -> Vec<Combo> {
    let mut order: Vec<String> = Vec::new();
    let mut combos: HashMap<String, Combo> = HashMap::new();
    for score in scores {
        let key = format!("{} / {}", score.harness, score.model);
        let combo = combos.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            Combo {
                key: key.clone(),
                harness: score.harness.clone(),
                model: score.model.clone(),
                scores: Vec::new(),
            }
        });
        combo.scores.push(score);
    }
    order
        .into_iter()
        .map(|k| combos.remove(&k).unwrap())
        .collect()
}

fn combo_mean(combo: &Combo) -> (usize, f64) {
    let measured: Vec<&RunScore> = combo
        .scores
        .iter()
        .filter(|s| s.unmeasured.is_none())
        .collect();
    let mean = if measured.is_empty() {
        0.0
    } else {
        measured.iter().map(|s| s.score).sum::<f64>() / measured.len() as f64
    };
    (measured.len(), mean)
}

/// The mean base-context tokens over the runs that reported them. This is the
/// cost side of WHK-1674: a cut must lower this number without lowering the
/// pass rate in the same table.
fn combo_base_context(combo: &Combo) -> Option<i64> {
    let values: Vec<i64> = combo
        .scores
        .iter()
        .filter_map(|s| s.base_context_tokens)
        .collect();
    if values.is_empty() {
        None
    } else {
        Some(values.iter().sum::<i64>() / values.len() as i64)
    }
}

fn scorecard_markdown(when: &str, combos: &[Combo]) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push("# Replay-eval scorecard".to_string());
    lines.push(String::new());
    lines.push(format!("_Run {when}_"));
    lines.push(String::new());
    lines.push(
        "| Harness / model | Tasks | Mean score | Passed | Base context | Good enough? |"
            .to_string(),
    );
    lines.push("| --- | --- | --- | --- | --- | --- |".to_string());
    for combo in combos {
        let (measured, mean) = combo_mean(combo);
        let passed = combo.scores.iter().filter(|s| s.passed).count();
        let good_enough = measured > 0 && mean >= GOOD_ENOUGH;
        lines.push(format!(
            "| {} | {} | {} | {}/{} | {} | {} |",
            combo.key,
            combo.scores.len(),
            if measured > 0 {
                pct(mean)
            } else {
                "—".to_string()
            },
            passed,
            combo.scores.len(),
            match combo_base_context(combo) {
                Some(tokens) => format!("{tokens} tok"),
                None => "—".to_string(),
            },
            if good_enough { "yes" } else { "no" }
        ));
    }
    for combo in combos {
        lines.push(String::new());
        lines.push(format!("## {}", combo.key));
        lines.push(String::new());
        for s in &combo.scores {
            let heading = if s.unmeasured.is_some() {
                format!("### {} — not measured", s.task_id)
            } else {
                format!(
                    "### {} — {} ({})",
                    s.task_id,
                    pct(s.score),
                    if s.passed { "pass" } else { "fail" }
                )
            };
            lines.push(heading);
            for r in &s.results {
                let mark = if r.skipped.is_some() {
                    "◦"
                } else if r.passed {
                    "✅"
                } else {
                    "❌"
                };
                lines.push(format!("- {mark} `{}` — {}", r.check.kind(), r.note));
            }
            if let Some(js) = s.judged_score {
                lines.push(format!("- judged criteria: {}", pct(js)));
            }
            lines.push(String::new());
        }
    }
    lines.join("\n")
}

/// Remove a kept clone after grading. The coding run keeps each clone so the
/// command checks run in the agent's own tree, and names it with the
/// `whelk-eval-` prefix. This refuses any path that does not carry that prefix,
/// so a source workspace is never removed.
fn remove_eval_clone(workspace: &str) {
    let is_clone = Path::new(workspace)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.starts_with("whelk-eval-"))
        .unwrap_or(false);
    if is_clone {
        let _ = std::fs::remove_dir_all(workspace);
    }
}

fn arg(argv: &[String], name: &str) -> Option<String> {
    argv.iter()
        .position(|a| a == name)
        .and_then(|i| argv.get(i + 1))
        .cloned()
}

pub fn cli() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let runs = arg(&argv, "--runs");
    let corpus_path = arg(&argv, "--corpus");
    let out = arg(&argv, "--out").unwrap_or_else(|| "eval/reports".to_string());
    let dry_run = argv.iter().any(|a| a == "--dry-run");

    let corpus = match load_corpus(corpus_path.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("replay eval failed: {e}");
            return 1;
        }
    };

    if dry_run || runs.is_none() {
        println!("Replay corpus: {} task(s)", corpus.len());
        for t in &corpus {
            println!("  {} — {} ({} checks)", t.id, t.description, t.checks.len());
        }
        if runs.is_none() && !dry_run {
            println!(
                "\nNo --runs directory given; nothing was graded. Pass --runs <dir> of RunRecord JSON files."
            );
        }
        return 0;
    }

    let runs = runs.unwrap();
    let by_id: HashMap<String, &CodingTask> = corpus.iter().map(|t| (t.id.clone(), t)).collect();
    let records = load_runs(&runs);
    if records.is_empty() {
        eprintln!("No RunRecord JSON files found in {runs}.");
        return 1;
    }

    let keep_workspaces = argv.iter().any(|a| a == "--keep-workspaces");
    let judge_config = judge_from_env();
    let exec = shell_exec();
    let mut scores: Vec<RunScore> = Vec::new();
    let mut workspaces: Vec<String> = Vec::new();
    for record in records {
        let Some(task) = by_id.get(&record.task_id) else {
            eprintln!("  skipping a run for unknown task \"{}\"", record.task_id);
            continue;
        };
        let mut graded = record;
        if let Some(config) = &judge_config {
            if graded.failure.is_none() && !judged_criteria(task).is_empty() {
                graded.judgments = Some(judge_run(task, &graded, config));
                graded.judge_attempted = Some(true);
            }
        }
        if let Some(ws) = &graded.workspace {
            workspaces.push(ws.clone());
        }
        scores.push(score_run(task, &graded, Some(&exec)));
    }

    if !keep_workspaces {
        for ws in &workspaces {
            remove_eval_clone(ws);
        }
    }

    let combos = group_by_combo(scores);
    let when = now_iso();
    let date = iso_date(&when);
    let md = scorecard_markdown(&when, &combos);
    let json = serde_json::to_string_pretty(&json!({ "when": when, "combos": combos }))
        .unwrap_or_default();
    let _ = write_text(Path::new(&format!("{out}/replay-{date}.md")), &md);
    let _ = write_text(Path::new(&format!("{out}/replay-{date}.json")), &json);

    for combo in &combos {
        let (measured, mean) = combo_mean(combo);
        println!(
            "  {:<28} {:>4}  {}/{} passed",
            combo.key,
            if measured > 0 {
                pct(mean)
            } else {
                "—".to_string()
            },
            combo.scores.iter().filter(|s| s.passed).count(),
            combo.scores.len()
        );
    }
    println!("\nScorecards written to {out}/");
    0
}
