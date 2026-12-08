use std::path::Path;

use crate::live_driver::{
    live_config_from_env, make_live_driver, SessionDriver, UreqDeps, LIVE_NEEDS_SERVER,
};
use crate::replay_corpus::replay_corpus;
use crate::replay_types::{CodingTask, RunRecord};
use crate::util::now_iso;

pub const HARNESSES: [&str; 2] = ["whelk", "dsh"];
pub const DSH_MODEL: &str = "dsh-configured";

/// Drive every task for one harness x model and return a RunRecord each. A
/// driver that returns an error does not abort the run: it becomes a failed
/// RunRecord, because a harness that crashes on one task is itself a result.
pub fn produce_runs(
    corpus: &[CodingTask],
    harness: &str,
    model: &str,
    workspace: &str,
    drive: &SessionDriver,
    now: &dyn Fn() -> String,
) -> Vec<RunRecord> {
    let mut records = Vec::new();
    for task in corpus {
        let outcome = drive(task, harness, model, workspace);
        let record = match outcome {
            Ok(outcome) => RunRecord {
                task_id: task.id.clone(),
                harness: harness.to_string(),
                model: model.to_string(),
                when: Some(now()),
                diff: outcome.diff,
                tool_calls: outcome.tool_calls,
                turn_tokens: outcome.turn_tokens,
                sandbox_denials: outcome.sandbox_denials,
                opened_pr: outcome.opened_pr,
                workspace: if outcome.workspace.is_empty() {
                    None
                } else {
                    Some(outcome.workspace)
                },
                final_text: outcome.final_text,
                failure: outcome.failure,
                judgments: None,
                judge_attempted: None,
            },
            Err(error) => RunRecord {
                task_id: task.id.clone(),
                harness: harness.to_string(),
                model: model.to_string(),
                when: Some(now()),
                diff: String::new(),
                tool_calls: vec![],
                turn_tokens: vec![],
                sandbox_denials: vec![],
                opened_pr: false,
                workspace: None,
                final_text: String::new(),
                failure: Some(error),
                judgments: None,
                judge_attempted: None,
            },
        };
        records.push(record);
    }
    records
}

fn safe(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

pub fn write_runs(records: &[RunRecord], dir: &str) -> std::io::Result<Vec<String>> {
    std::fs::create_dir_all(dir)?;
    let mut written = Vec::new();
    for record in records {
        let name = safe(&format!(
            "{}_{}_{}",
            record.harness, record.model, record.task_id
        ));
        let path = Path::new(dir).join(format!("{name}.json"));
        let json = serde_json::to_string_pretty(record).unwrap_or_default();
        std::fs::write(&path, format!("{json}\n"))?;
        written.push(path.to_string_lossy().to_string());
    }
    Ok(written)
}

struct CliArgs {
    harness: String,
    model: String,
    workspace: String,
    out: String,
    task: Option<String>,
    tool_scope: Option<Vec<String>>,
}

fn parse_tool_scope(csv: &str) -> Vec<String> {
    csv.split(',')
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

fn parse_args(argv: &[String]) -> Option<CliArgs> {
    let get = |flag: &str| {
        argv.iter()
            .position(|a| a == flag)
            .and_then(|i| argv.get(i + 1))
            .cloned()
    };
    let harness = get("--harness")?;
    let given = get("--model");
    if harness == "dsh" && given.is_some() {
        eprintln!(
            "dsh runs the model its own command names, so --model would label the runs wrongly. Drop --model for dsh."
        );
        return None;
    }
    let model = if harness == "dsh" {
        DSH_MODEL.to_string()
    } else {
        given?
    };
    Some(CliArgs {
        harness,
        model,
        workspace: get("--workspace").unwrap_or_else(|| {
            std::env::current_dir()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default()
        }),
        out: get("--out").unwrap_or_else(|| "eval/reports/runs".to_string()),
        task: get("--task"),
        tool_scope: get("--tool-scope").map(|csv| parse_tool_scope(&csv)),
    })
}

pub fn cli() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(args) = parse_args(&argv) else {
        eprintln!(
            "usage: coding-run --harness whelk --model <id> | --harness dsh [--workspace <path>] [--out <dir>] [--task <id>] [--tool-scope <tool,tool>]"
        );
        return 2;
    };
    let Some(config) = live_config_from_env() else {
        eprintln!("{LIVE_NEEDS_SERVER}");
        return 78;
    };
    let all = replay_corpus();
    let mut corpus: Vec<CodingTask> = match &args.task {
        Some(id) => all.iter().filter(|t| &t.id == id).cloned().collect(),
        None => all.clone(),
    };
    if let Some(scope) = &args.tool_scope {
        for task in &mut corpus {
            task.tool_scope = Some(scope.clone());
        }
    }
    if corpus.is_empty() {
        let ids: Vec<String> = all.iter().map(|t| t.id.clone()).collect();
        eprintln!(
            "no task has the id {}. The ids are {}.",
            args.task.as_deref().unwrap_or(""),
            ids.join(", ")
        );
        return 2;
    }
    let drive = make_live_driver(config.clone(), UreqDeps::from_config(&config));
    let records = produce_runs(
        &corpus,
        &args.harness,
        &args.model,
        &args.workspace,
        &drive,
        &now_iso,
    );
    match write_runs(&records, &args.out) {
        Ok(written) => {
            println!("Wrote {} run record(s) to {}.", written.len(), args.out);
            println!("Grade them: eval-replay --runs {}", args.out);
            println!(
                "Each run kept its workspace clone so the checks run in it. eval-replay removes the clones after grading; pass --keep-workspaces to keep them."
            );
            0
        }
        Err(error) => {
            eprintln!("could not write runs: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn tool_scope_splits_a_comma_list_and_drops_blanks() {
        assert_eq!(
            parse_tool_scope(" read_file , bash ,, edit_file "),
            vec![
                "read_file".to_string(),
                "bash".to_string(),
                "edit_file".to_string()
            ]
        );
    }

    #[test]
    fn a_tool_scope_flag_parses_into_the_args() {
        let args = parse_args(&argv(&[
            "--harness",
            "whelk",
            "--model",
            "m",
            "--tool-scope",
            "read_file,bash",
        ]))
        .expect("args");
        assert_eq!(
            args.tool_scope,
            Some(vec!["read_file".to_string(), "bash".to_string()])
        );
    }

    #[test]
    fn no_tool_scope_flag_leaves_the_scope_unset() {
        let args = parse_args(&argv(&["--harness", "whelk", "--model", "m"])).expect("args");
        assert_eq!(args.tool_scope, None);
    }
}
