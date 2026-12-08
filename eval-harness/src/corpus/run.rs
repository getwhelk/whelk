use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::coding_run::produce_runs;
use crate::corpus::cache::GenCache;
use crate::corpus::graders::{
    coding_task, endpoint_judge, flow_record, grade_flow, judge_messages, score_chat, score_coding,
    score_from, ChatJudge, JudgeRequest,
};
use crate::corpus::hosts::{dns_resolve, refuse_cloud, Endpoint};
use crate::corpus::scorecard::{
    criteria_summary, report_name, scorecard_markdown, summarize, RunConfig, Scorecard,
};
use crate::corpus::scriptorium::{scriptorium_observer, FlowObserver};
use crate::corpus::store::{corpus_root_default, dirs, read_json_dir, write_json};
use crate::corpus::types::{ChatItem, CodingItem, CorpusItem, FlowItem, ItemScore, Track};
use crate::judge::{judge_from_env, JudgeConfig};
use crate::live_driver::{
    live_config_from_env, make_live_driver, SessionDriver, UreqDeps, LIVE_NEEDS_SERVER,
};
use crate::replay::{judge_run, shell_exec};
use crate::replay_types::{CodingTask, RunRecord};
use crate::runner::{endpoint_complete, CompleteFn};
use crate::types::ChatMessage;
use crate::util::{now_iso, write_text};

pub fn strip_thinking(text: &str) -> String {
    let think = Regex::new(r"(?is)<think>.*?</think>").unwrap();
    let thinking = Regex::new(r"(?is)<thinking>.*?</thinking>").unwrap();
    thinking
        .replace_all(&think.replace_all(text, ""), "")
        .trim()
        .to_string()
}

fn unmeasured(item: &CorpusItem, why: &str) -> ItemScore {
    score_from(
        item.id(),
        item.track(),
        item.kind(),
        vec![crate::corpus::types::CheckResult {
            check: "run".to_string(),
            passed: false,
            note: why.to_string(),
            skipped: Some(true),
            advisory: None,
        }],
        Some(why.to_string()),
    )
}

pub fn run_chat(
    item: &ChatItem,
    complete: &CompleteFn,
    judge: Option<&ChatJudge>,
    cache: Option<&GenCache>,
) -> ItemScore {
    let started = Instant::now();
    let messages: Vec<ChatMessage> = item
        .messages
        .iter()
        .take(item.score_turn)
        .map(|m| ChatMessage::text(&m.role, &m.text))
        .collect();
    let generated = match cache {
        Some(cache) => cache.complete_cached(&item.id, &messages, || complete(&messages, None)),
        None => complete(&messages, None),
    };
    match generated {
        Ok(turn) => {
            let gen_ms = started.elapsed().as_millis() as f64;
            let reply = strip_thinking(turn.content.as_deref().unwrap_or(""));
            if reply.is_empty() {
                let mut score = unmeasured(
                    &CorpusItem::Chat(item.clone()),
                    "the model returned no answer outside its reasoning",
                );
                score.gen_ms = Some(gen_ms);
                return score;
            }
            let mut score = score_chat(item, Some(&reply), judge, None);
            score.gen_ms = Some(gen_ms);
            score
        }
        Err(why) => unmeasured(&CorpusItem::Chat(item.clone()), &why),
    }
}

pub fn checkout_at(repo: &str, sha: &str, label: &str) -> Result<String, String> {
    let dir = tempfile::Builder::new()
        .prefix(&format!("whelk-corpus-{label}-"))
        .tempdir()
        .map_err(|e| e.to_string())?
        .keep();
    let clone = Command::new("git")
        .args(["clone", "--quiet", "--local", "--no-hardlinks", repo])
        .arg(&dir)
        .output()
        .map_err(|e| e.to_string())?;
    let checkout = if clone.status.success() {
        Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["checkout", "--quiet", "--detach", sha])
            .output()
            .map_err(|e| e.to_string())?
    } else {
        clone
    };
    if !checkout.status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!(
            "couldn't check out {sha} from {repo}: {}. Fetch that commit into {repo}, or fix the item's sha.",
            String::from_utf8_lossy(&checkout.stderr).trim()
        ));
    }
    Ok(dir.to_string_lossy().to_string())
}

pub fn apply_diff(dir: &str, diff: &str) -> Option<String> {
    if diff.trim().is_empty() {
        return None;
    }
    use std::io::Write;
    let mut child = match Command::new("git")
        .args(["-C", dir, "apply", "--whitespace=nowarn", "-"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => return Some(e.to_string()),
    };
    if let Some(stdin) = child.stdin.as_mut() {
        let _ = stdin.write_all(diff.as_bytes());
    }
    match child.wait_with_output() {
        Ok(out) if out.status.success() => None,
        Ok(out) => Some(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        Err(e) => Some(e.to_string()),
    }
}

fn drive_one(
    repo: &str,
    sha: &str,
    id: &str,
    prompt: &str,
    model: &str,
    drive: &SessionDriver,
) -> Result<RunRecord, String> {
    let workspace = checkout_at(repo, sha, "work")?;
    let corpus = vec![CodingTask {
        id: id.to_string(),
        description: id.to_string(),
        prompt: prompt.to_string(),
        checks: vec![],
        setup: None,
        tool_scope: None,
    }];
    let records = produce_runs(&corpus, "whelk", model, &workspace, drive, &now_iso);
    let _ = std::fs::remove_dir_all(&workspace);
    let mut record = records
        .into_iter()
        .next()
        .ok_or_else(|| "no run produced".to_string())?;
    if let Some(clone) = record.workspace.take() {
        let _ = std::fs::remove_dir_all(&clone);
    }
    Ok(record)
}

pub fn flow_prompt(prompt: &str, project: &str) -> String {
    format!("{prompt}\n\nUse the Scriptorium project {project} for every board call.")
}

fn unfinished_flow(item: &FlowItem, failure: &str) -> ItemScore {
    score_from(
        &item.id,
        Track::Flow,
        "flow",
        vec![crate::corpus::types::CheckResult {
            check: "run".to_string(),
            passed: false,
            note: failure.to_string(),
            skipped: Some(true),
            advisory: None,
        }],
        Some(failure.to_string()),
    )
}

fn live_coding(
    item: &CodingItem,
    model: &str,
    drive: &SessionDriver,
    judge_config: Option<&JudgeConfig>,
) -> ItemScore {
    let mut record = match drive_one(&item.repo, &item.sha, &item.id, &item.prompt, model, drive) {
        Ok(record) => record,
        Err(error) => {
            return unmeasured(&CorpusItem::Coding(item.clone()), &error);
        }
    };
    let verify = match checkout_at(&item.repo, &item.sha, "verify") {
        Ok(v) => v,
        Err(error) => return unmeasured(&CorpusItem::Coding(item.clone()), &error),
    };
    let refused = if record.failure.is_some() {
        None
    } else {
        apply_diff(&verify, &record.diff)
    };
    if let Some(reason) = refused {
        record.failure = Some(format!(
            "the run's diff does not apply at {}: {reason}",
            item.sha
        ));
    } else {
        record.workspace = Some(verify.clone());
    }
    let task = coding_task(item);
    if let Some(config) = judge_config {
        if record.failure.is_none() && !item.criteria.is_empty() {
            record.judgments = Some(judge_run(&task, &record, config));
            record.judge_attempted = Some(true);
        }
    }
    let exec = shell_exec();
    let score = score_coding(item, &record, Some(&exec));
    let _ = std::fs::remove_dir_all(&verify);
    score
}

fn live_flow(
    item: &FlowItem,
    model: &str,
    drive: &SessionDriver,
    observe: &FlowObserver,
    project: &str,
) -> ItemScore {
    let before = match observe(project) {
        Ok(b) => b,
        Err(error) => return unfinished_flow(item, &error),
    };
    let record = match drive_one(
        &item.repo,
        &item.sha,
        &item.id,
        &flow_prompt(&item.prompt, project),
        model,
        drive,
    ) {
        Ok(record) => record,
        Err(error) => return unfinished_flow(item, &error),
    };
    if let Some(failure) = &record.failure {
        return unfinished_flow(item, failure);
    }
    let after = match observe(project) {
        Ok(a) => a,
        Err(error) => return unfinished_flow(item, &error),
    };
    score_from(
        &item.id,
        Track::Flow,
        "flow",
        grade_flow(&item.expect, &flow_record(&before, &after)),
        None,
    )
}

struct RunArgs {
    base: String,
    model: String,
    key: Option<String>,
    judge: Option<JudgeConfig>,
    allow_cloud: bool,
    track: Option<String>,
    item: Option<String>,
    timeout_secs: f64,
    scratch_project: Option<String>,
    concurrency: usize,
    sample: Option<usize>,
    no_cache: bool,
}

fn parse_run_args(argv: &[String]) -> Option<RunArgs> {
    let get = |flag: &str| {
        argv.iter()
            .position(|a| a == flag)
            .and_then(|i| argv.get(i + 1))
            .cloned()
    };
    let base = get("--base")?;
    let model = get("--model")?;
    let timeout_secs: f64 = get("--timeout")
        .map(|v| v.parse().unwrap_or(f64::NAN))
        .unwrap_or(300.0);
    if !timeout_secs.is_finite() || timeout_secs <= 0.0 {
        return None;
    }
    let concurrency_raw: f64 = get("--concurrency")
        .map(|v| v.parse().unwrap_or(f64::NAN))
        .unwrap_or(1.0);
    if !concurrency_raw.is_finite() || concurrency_raw < 1.0 {
        return None;
    }
    let concurrency = concurrency_raw.floor() as usize;
    let sample = match get("--sample") {
        None => None,
        Some(raw) => {
            let n: f64 = raw.parse().unwrap_or(f64::NAN);
            if !n.is_finite() || n < 1.0 {
                return None;
            }
            Some(n.floor() as usize)
        }
    };
    let judge = match (get("--judge-base"), get("--judge-model")) {
        (Some(base_url), Some(model)) => Some(JudgeConfig {
            base_url,
            model,
            api_key: get("--judge-key").or_else(|| std::env::var("WHELK_EVAL_JUDGE_KEY").ok()),
        }),
        _ => judge_from_env(),
    };
    Some(RunArgs {
        base,
        model,
        key: get("--key"),
        judge,
        allow_cloud: argv.iter().any(|a| a == "--allow-cloud"),
        track: get("--track"),
        item: get("--item"),
        timeout_secs,
        scratch_project: get("--scratch-project").or_else(|| {
            std::env::var("WHELK_EVAL_SCRATCH_PROJECT")
                .ok()
                .map(|v| v.trim().to_string())
        }),
        concurrency,
        sample,
        no_cache: argv.iter().any(|a| a == "--no-cache"),
    })
}

pub fn stratified_sample(items: Vec<CorpusItem>, per_kind: usize) -> Vec<CorpusItem> {
    let mut by_kind: std::collections::BTreeMap<String, Vec<CorpusItem>> =
        std::collections::BTreeMap::new();
    for item in &items {
        by_kind
            .entry(format!("{}/{}", item.track().as_str(), item.kind()))
            .or_default()
            .push(item.clone());
    }
    let mut chosen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for group in by_kind.values() {
        let mut sorted = group.clone();
        sorted.sort_by(|a, b| a.id().cmp(b.id()));
        for item in sorted.into_iter().take(per_kind) {
            chosen.insert(item.id().to_string());
        }
    }
    items
        .into_iter()
        .filter(|item| chosen.contains(item.id()))
        .collect()
}

pub fn count_by_kind(items: &[CorpusItem]) -> String {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for item in items {
        *counts
            .entry(format!("{}/{}", item.track().as_str(), item.kind()))
            .or_insert(0) += 1;
    }
    counts
        .into_iter()
        .map(|(key, n)| format!("{n} {key}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn clock(ms: f64) -> String {
    let s = (ms / 1000.0).round() as i64;
    let h = s / 3600;
    let m = (s % 3600) / 60;
    if h > 0 {
        format!("{h}h{:02}m", m)
    } else if m > 0 {
        format!("{m}m{:02}s", s % 60)
    } else {
        format!("{s}s")
    }
}

pub fn progress_line(
    score: &ItemScore,
    done: usize,
    total: usize,
    item_ms: f64,
    elapsed_ms: f64,
) -> String {
    let verdict = if score.unmeasured.is_some() {
        "not measured"
    } else if score.passed {
        "passed"
    } else {
        "failed"
    };
    let eta = if done < total {
        format!(
            ", about {} left",
            clock((elapsed_ms / done as f64) * (total - done) as f64)
        )
    } else {
        String::new()
    };
    let base = format!(
        "[{done}/{total}] {:<18} {verdict} {}% in {} ({} so far{eta})",
        format!("{}/{}", score.track.as_str(), score.kind),
        (score.score * 100.0).round() as i64,
        clock(item_ms),
        clock(elapsed_ms)
    );
    match &score.failure {
        Some(failure) => format!("{base}: {failure}"),
        None => base,
    }
}

const USAGE: &str = "usage: corpus-run --base <url> --model <id> [--key <key>] [--judge-base <url> --judge-model <id> [--judge-key <key>]] [--track coding|flow|chat] [--item <id>] [--sample <n per kind>] [--scratch-project <slug>] [--timeout <seconds>] [--concurrency <n>] [--no-cache] [--allow-cloud]";

fn sha16(text: &str, len: usize) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    hex.chars().take(len).collect()
}

pub fn cli() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(args) = parse_run_args(&argv) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let root = match corpus_root_default() {
        Ok(root) => root,
        Err(message) => {
            eprintln!("{message}");
            return 78;
        }
    };
    let approved: Vec<CorpusItem> = read_json_dir(&dirs(&root).approved);
    let matched: Vec<CorpusItem> = approved
        .into_iter()
        .filter(|i| {
            args.track
                .as_ref()
                .map(|t| i.track().as_str() == t)
                .unwrap_or(true)
                && args.item.as_ref().map(|id| i.id() == id).unwrap_or(true)
        })
        .collect();
    let items = match args.sample {
        None => matched,
        Some(n) => stratified_sample(matched, n),
    };
    if items.is_empty() {
        eprintln!(
            "No approved item matches in {}. Run extract.ts and review.ts first.",
            dirs(&root).approved.display()
        );
        return 1;
    }

    let has_flow = items.iter().any(|i| matches!(i, CorpusItem::Flow(_)));
    let concurrency = if has_flow { 1 } else { args.concurrency };
    if has_flow && args.concurrency > 1 {
        eprintln!("Flow items share one scratch project, so this run uses concurrency 1.");
    }

    let hub = live_config_from_env();
    let needs_work = items.iter().any(|i| !matches!(i, CorpusItem::Chat(_)));
    let resolve = dns_resolve();
    let refusal = refuse_cloud(
        &[
            Endpoint {
                flag: "--base",
                url: Some(args.base.clone()),
            },
            Endpoint {
                flag: "the judge",
                url: args.judge.as_ref().map(|j| j.base_url.clone()),
            },
            Endpoint {
                flag: "WHELK_SERVER_URL",
                url: if needs_work {
                    hub.as_ref().map(|h| h.base.clone())
                } else {
                    None
                },
            },
        ],
        args.allow_cloud,
        &resolve,
    );
    if let Some(refusal) = refusal {
        eprintln!("{refusal}");
        return 77;
    }

    let drive: Option<SessionDriver> = hub
        .as_ref()
        .map(|h| make_live_driver(h.clone(), UreqDeps::from_config(h)));
    let s_url = std::env::var("WHELK_SCRIPTORIUM_URL")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let s_token = std::env::var("WHELK_SCRIPTORIUM_TOKEN")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let observe: Option<FlowObserver> = match (&s_url, &s_token) {
        (Some(url), Some(token)) => Some(scriptorium_observer(url, token)),
        _ => None,
    };
    let flow_needs = if args.scratch_project.is_none() {
        "No scratch project. Pass --scratch-project <slug> or set WHELK_EVAL_SCRATCH_PROJECT."
    } else {
        "The flow track reads the scratch project. Set WHELK_SCRIPTORIUM_URL and WHELK_SCRIPTORIUM_TOKEN."
    };

    let timeout_ms = (args.timeout_secs * 1000.0) as u64;
    let started_at = now_iso();
    let name = report_name(&started_at, &args.model);
    let reports_dir = dirs(&root).reports;
    let _ = std::fs::create_dir_all(&reports_dir);
    let progress_file = reports_dir.join(format!("{name}.progress.json"));
    let run_start = Instant::now();
    eprintln!(
        "Running {} item(s) ({}) against {}, {concurrency} at a time, {} s limit per request. Progress: {}",
        items.len(),
        count_by_kind(&items),
        args.model,
        args.timeout_secs,
        progress_file.display()
    );

    let complete: CompleteFn = endpoint_complete(
        &args.base,
        &args.model,
        args.key.as_deref(),
        Some(timeout_ms),
    );
    let judge: Option<ChatJudge> = args
        .judge
        .as_ref()
        .map(|j| endpoint_judge(j.clone(), Some(timeout_ms)));
    let cache: Option<GenCache> = if args.no_cache {
        None
    } else {
        Some(GenCache::new(dirs(&root).cache, &args.model))
    };
    if cache.is_some() {
        eprintln!(
            "Chat generations are cached under {}. A re-run that changes only a grader or a criterion reuses them. Pass --no-cache to regenerate.",
            dirs(&root).cache.display()
        );
    }
    let total = items.len();
    let mut scores: Vec<ItemScore> = Vec::with_capacity(total);
    let mut partial: Vec<ItemScore> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let item_start = Instant::now();
        let score = match item {
            CorpusItem::Chat(c) => run_chat(c, &complete, judge.as_ref(), cache.as_ref()),
            CorpusItem::Coding(c) => match &drive {
                Some(drive) => live_coding(c, &args.model, drive, args.judge.as_ref()),
                None => unmeasured(item, LIVE_NEEDS_SERVER),
            },
            CorpusItem::Flow(f) => match (&drive, &observe, &args.scratch_project) {
                (Some(drive), Some(observe), Some(project)) => {
                    live_flow(f, &args.model, drive, observe, project)
                }
                (Some(_), _, _) => unmeasured(item, flow_needs),
                _ => unmeasured(item, LIVE_NEEDS_SERVER),
            },
        };
        let done = index + 1;
        let item_ms = item_start.elapsed().as_millis() as f64;
        eprintln!(
            "{}",
            progress_line(
                &score,
                done,
                total,
                item_ms,
                run_start.elapsed().as_millis() as f64
            )
        );
        partial.push(score.clone());
        let progress = json!({
            "model": args.model,
            "base": args.base,
            "startedAt": started_at,
            "done": done,
            "total": total,
            "scores": partial,
        });
        let _ = std::fs::write(
            &progress_file,
            serde_json::to_string(&progress).unwrap_or_default(),
        );
        scores.push(score);
    }

    let mut sorted_items = items.clone();
    sorted_items.sort_by(|a, b| a.id().cmp(b.id()));
    let corpus_hash = sha16(
        &serde_json::to_string(&sorted_items).unwrap_or_default(),
        16,
    );
    let prompt_sample = json!([
        judge_messages(&JudgeRequest {
            context: vec![crate::corpus::types::ChatTurn {
                role: "user".into(),
                text: "x".into()
            }],
            reply: "y".into(),
            criterion: Some("z".into()),
            kept: None,
        }),
        judge_messages(&JudgeRequest {
            context: vec![crate::corpus::types::ChatTurn {
                role: "user".into(),
                text: "x".into()
            }],
            reply: "y".into(),
            criterion: None,
            kept: Some("k".into()),
        }),
    ]);
    let prompts_hash = sha16(
        &serde_json::to_string(&prompt_sample).unwrap_or_default(),
        16,
    );
    let mut kinds: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for i in &items {
        *kinds.entry(i.kind().to_string()).or_insert(0) += 1;
    }
    let mut config_body = Map::new();
    config_body.insert("model".into(), json!(args.model));
    config_body.insert("base".into(), json!(args.base));
    if let Some(j) = &args.judge {
        config_body.insert("judgeModel".into(), json!(j.model));
    }
    config_body.insert("temperature".into(), json!(0));
    config_body.insert("timeoutSecs".into(), json!(args.timeout_secs));
    if let Some(n) = args.sample {
        config_body.insert("sample".into(), json!(n));
    }
    config_body.insert("concurrency".into(), json!(concurrency));
    config_body.insert("corpus".into(), json!(corpus_hash));
    config_body.insert("prompts".into(), json!(prompts_hash));
    let config_hash = sha16(
        &serde_json::to_string(&Value::Object(config_body)).unwrap_or_default(),
        12,
    );

    let config = RunConfig {
        model: args.model.clone(),
        base: args.base.clone(),
        judge_model: args.judge.as_ref().map(|j| j.model.clone()),
        temperature: 0.0,
        timeout_secs: args.timeout_secs,
        concurrency,
        sample: args.sample,
        items: items.len(),
        kinds,
        corpus: corpus_hash,
        prompts: prompts_hash,
        hash: config_hash,
    };
    let summary = summarize(&scores);
    let criteria = criteria_summary(&scores);
    let card = Scorecard {
        model: args.model.clone(),
        base: args.base.clone(),
        when: started_at.clone(),
        config: Some(config),
        summary: summary.clone(),
        criteria: Some(criteria),
        scores: scores.clone(),
    };
    if let Ok(value) = serde_json::to_value(&card) {
        let _ = write_json_report(&reports_dir, &name, &value);
    }
    let _ = write_text(
        &reports_dir.join(format!("{name}.md")),
        &scorecard_markdown(&card),
    );

    for s in &summary {
        let mean = if s.measured > 0 {
            format!("{}%", (s.mean_score * 100.0).round() as i64)
        } else {
            "not measured".to_string()
        };
        println!(
            "  {:<18} {:>12}  {}/{} passed, {} timed out",
            format!("{}/{}", s.track.as_str(), s.kind),
            mean,
            s.passed,
            s.items,
            s.timed_out
        );
    }
    let timed_out = scores
        .iter()
        .filter(|s| s.unmeasured.is_some() && s.failure.is_some())
        .count();
    println!(
        "\nTimed out: {timed_out} of {} ({}%).",
        scores.len(),
        ((timed_out as f64 / scores.len().max(1) as f64) * 100.0).round() as i64
    );
    println!(
        "Scorecard written to {}.{{md,json}}",
        reports_dir.join(&name).display()
    );
    0
}

fn write_json_report(dir: &Path, name: &str, value: &Value) -> std::io::Result<()> {
    write_json(dir, name, value).map(|_| ())
}
