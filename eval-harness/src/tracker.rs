use std::path::Path;

use serde::Serialize;

use crate::judge::{judge, judge_from_env, judged_criteria};
use crate::probes::corpus;
use crate::runner::{endpoint_complete, run_probe, DEFAULT_MAX_ITERATIONS};
use crate::scorer::{score_probe, ProbeScore};
use crate::types::{Capability, Transcript};
use crate::util::{agent, iso_date, now_iso, pct, safe_model, write_text};

fn good_enough(capability: Capability) -> f64 {
    match capability {
        Capability::Chat => 0.9,
        Capability::ToolLoop => 0.8,
    }
}

#[derive(Clone, Serialize)]
pub struct CapabilitySummary {
    pub capability: Capability,
    #[serde(rename = "meanScore")]
    pub mean_score: f64,
    pub probes: usize,
    #[serde(rename = "goodEnough")]
    pub good_enough: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unmeasured: Option<usize>,
}

#[derive(Serialize)]
struct TrackerReport<'a> {
    model: &'a str,
    when: &'a str,
    summary: &'a [CapabilitySummary],
    scores: &'a [ProbeScore],
}

pub fn list_models(base: &str, key: Option<&str>) -> Result<Vec<String>, String> {
    let url = format!("{}/models", base.trim_end_matches('/'));
    let client = agent(None);
    let mut request = client.get(&url);
    if let Some(key) = key {
        request = request.header("authorization", &format!("Bearer {key}"));
    }
    let mut response = request.call().map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let reason = response.status().canonical_reason().unwrap_or("");
        return Err(format!("GET /models: {status} {reason}"));
    }
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(json
        .get("data")
        .and_then(|d| d.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default())
}

pub fn summarize(scores: &[ProbeScore]) -> Vec<CapabilitySummary> {
    let mut caps: Vec<Capability> = Vec::new();
    for s in scores {
        if !caps.contains(&s.capability) {
            caps.push(s.capability);
        }
    }
    caps.into_iter()
        .map(|capability| {
            let for_cap: Vec<&ProbeScore> = scores
                .iter()
                .filter(|s| s.capability == capability)
                .collect();
            let measured: Vec<&&ProbeScore> =
                for_cap.iter().filter(|s| s.unmeasured.is_none()).collect();
            let mean_score = if measured.is_empty() {
                0.0
            } else {
                measured.iter().map(|s| s.score).sum::<f64>() / measured.len() as f64
            };
            let unmeasured = for_cap.len() - measured.len();
            CapabilitySummary {
                capability,
                mean_score,
                probes: measured.len(),
                good_enough: !measured.is_empty() && mean_score >= good_enough(capability),
                unmeasured: if unmeasured == 0 {
                    None
                } else {
                    Some(unmeasured)
                },
            }
        })
        .collect()
}

fn capability_str(c: Capability) -> &'static str {
    match c {
        Capability::Chat => "chat",
        Capability::ToolLoop => "tool-loop",
    }
}

fn scorecard_markdown(
    model: &str,
    when: &str,
    scores: &[ProbeScore],
    summary: &[CapabilitySummary],
) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("# Good-enough scorecard — `{model}`"));
    lines.push(String::new());
    lines.push(format!("_Run {when}_"));
    lines.push(String::new());
    lines.push(
        "| Capability | Mean score | Probes | Good enough? | Router recommendation |".to_string(),
    );
    lines.push("| --- | --- | --- | --- | --- |".to_string());
    for c in summary {
        let cap = capability_str(c.capability);
        let nothing_measured = c.probes == 0;
        let rec = if nothing_measured {
            format!(
                "— nothing measured ({} probe(s) need a judge)",
                c.unmeasured.unwrap_or(0)
            )
        } else if c.good_enough {
            format!("✅ eligible to default `{cap}` to local")
        } else {
            "⛔ keep current default / cloud escape hatch".to_string()
        };
        let score = if nothing_measured {
            "—".to_string()
        } else {
            pct(c.mean_score)
        };
        let verdict = if nothing_measured {
            "unknown"
        } else if c.good_enough {
            "yes"
        } else {
            "no"
        };
        let probes = match c.unmeasured {
            Some(n) => format!("{} (+{n} unmeasured)", c.probes),
            None => c.probes.to_string(),
        };
        lines.push(format!(
            "| {cap} | {score} | {probes} | {verdict} | {rec} |"
        ));
    }
    lines.push(String::new());
    lines.push("## Probe detail".to_string());
    lines.push(String::new());
    for s in scores {
        let heading = if s.unmeasured.is_some() {
            format!("### {} — not measured", s.probe_id)
        } else {
            format!(
                "### {} — {} ({})",
                s.probe_id,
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
            lines.push(format!("- {mark} `{}` — {}", r.grader.kind(), r.note));
        }
        if let Some(js) = s.judged_score {
            lines.push(format!("- judged criteria: {}", pct(js)));
        }
        lines.push(String::new());
    }
    lines.join("\n")
}

/// What a probe that never completed looks like to the scorer: no turns, no
/// tool runs, no final text, and the failure as the text so a scorecard says
/// why. Every grader reads it as a fail.
pub fn failed_transcript(why: String) -> Transcript {
    Transcript {
        failure: Some(why),
        judge_attempted: Some(false),
        ..Transcript::default()
    }
}

fn run_model(base: &str, model: &str, key: Option<&str>, out: &str) -> bool {
    let complete = endpoint_complete(base, model, key, None);
    let judge_config = judge_from_env();
    let mut scores: Vec<ProbeScore> = Vec::new();
    for probe in corpus() {
        let mut transcript = match run_probe(&probe, &*complete, DEFAULT_MAX_ITERATIONS) {
            Ok(t) => t,
            Err(why) => {
                eprintln!("  {}: {why}", probe.id);
                failed_transcript(why)
            }
        };
        if let Some(config) = &judge_config {
            if !judged_criteria(&probe).is_empty() {
                transcript.judgments = Some(judge(&probe, &transcript, config));
                transcript.judge_attempted = Some(true);
            }
        }
        scores.push(score_probe(&probe, &transcript));
    }
    let summary = summarize(&scores);
    let when = now_iso();
    let safe = safe_model(model);
    let md = scorecard_markdown(model, &when, &scores, &summary);
    let date = iso_date(&when);

    let report = TrackerReport {
        model,
        when: &when,
        summary: &summary,
        scores: &scores,
    };
    let json = serde_json::to_string_pretty(&report).unwrap_or_default();
    let _ = write_text(Path::new(&format!("{out}/{safe}-{date}.md")), &md);
    let _ = write_text(Path::new(&format!("{out}/{safe}-{date}.json")), &json);

    println!("\n{model}");
    for c in &summary {
        println!(
            "  {:<10} {:>4}  {}",
            capability_str(c.capability),
            pct(c.mean_score),
            if c.good_enough {
                "good enough"
            } else {
                "below bar"
            }
        );
    }
    summary.iter().all(|c| c.good_enough)
}

fn arg(argv: &[String], name: &str) -> Option<String> {
    argv.iter()
        .position(|a| a == name)
        .and_then(|i| argv.get(i + 1))
        .cloned()
}

pub fn cli() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let base = arg(&argv, "--base");
    let model = arg(&argv, "--model");
    let key = arg(&argv, "--key");
    let dry_run = argv.iter().any(|a| a == "--dry-run");
    let out = arg(&argv, "--out").unwrap_or_else(|| "eval/reports".to_string());

    let corpus = corpus();
    if dry_run || base.is_none() {
        println!("Corpus: {} probes", corpus.len());
        for p in &corpus {
            println!(
                "  [{}/{}] {} — {}",
                capability_str(p.capability),
                match p.difficulty {
                    crate::types::Difficulty::Baseline => "baseline",
                    crate::types::Difficulty::Hard => "hard",
                },
                p.id,
                p.description
            );
        }
        if base.is_none() && !dry_run {
            println!(
                "\nNo --base endpoint given; nothing was run. Pass --base http://<hub>:<port>/v1 for a live pass."
            );
        }
        return 0;
    }

    let base = base.unwrap();
    let models = match &model {
        Some(m) => vec![m.clone()],
        None => match list_models(&base, key.as_deref()) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        },
    };
    if models.is_empty() {
        eprintln!("No models to evaluate (endpoint returned none; pass --model).");
        return 1;
    }
    println!(
        "Evaluating {} model(s) against {} probes on {base}",
        models.len(),
        corpus.len()
    );
    for model in &models {
        run_model(&base, model, key.as_deref(), &out);
    }
    println!("\nScorecards written to {out}/");
    0
}
