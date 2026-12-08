use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::util::{iso_date, js_round, now_iso, pct, write_text};

const BAR_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../eval/bar.json"));

#[derive(Clone, Deserialize)]
pub struct Source {
    pub eval: String,
    pub part: String,
}

#[derive(Clone, Deserialize)]
pub struct SpeedBar {
    pub metric: String,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[allow(dead_code)]
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Deserialize)]
pub struct JobBar {
    pub job: String,
    pub floor: f64,
    pub margin: f64,
    pub sources: Vec<Source>,
    pub speed: Vec<SpeedBar>,
    #[allow(dead_code)]
    #[serde(default)]
    pub reason: Value,
}

#[derive(Deserialize)]
struct BarFile {
    jobs: Vec<JobBar>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Tier {
    pub memory: String,
    pub gb: serde_json::Number,
}

pub struct CatalogEntry {
    pub tier: Tier,
    pub repo: String,
    pub served_as: String,
    pub meets: Vec<String>,
}

pub struct Catalog {
    pub entries: Vec<CatalogEntry>,
    pub tiers: Vec<Tier>,
}

#[derive(Clone)]
pub struct ResultRow {
    pub eval: String,
    pub part: String,
    pub model: String,
    pub when: String,
    pub score: Option<f64>,
}

pub struct Speed {
    pub model: String,
    pub when: String,
    pub metrics: HashMap<String, Option<f64>>,
}

#[derive(Default)]
pub struct Reports {
    pub results: Vec<ResultRow>,
    pub speeds: Vec<Speed>,
    pub skipped: Vec<String>,
}

#[derive(Serialize)]
pub struct Row {
    pub job: String,
    pub tier: Tier,
    pub model: String,
    pub score: Option<f64>,
    pub source: Option<String>,
    pub bar: f64,
    pub cloud: Option<f64>,
    pub gap: Option<f64>,
    pub speed: String,
    pub met: bool,
    pub routed: bool,
    pub note: String,
}

fn number_f64(n: &serde_json::Number) -> f64 {
    n.as_f64().unwrap_or(0.0)
}

pub fn parse_catalog(json: &Value) -> Result<Catalog, String> {
    let report = if json
        .get("certified")
        .and_then(|c| c.get("catalog"))
        .is_some()
    {
        json.get("certified").unwrap()
    } else {
        json
    };
    let catalog = report.get("catalog").and_then(Value::as_array).ok_or_else(|| {
        "the catalog file has no catalog. Save the answer of GET /admin/models from Whelk Server, or its certified field, and pass that file.".to_string()
    })?;
    let entries: Vec<CatalogEntry> = catalog
        .iter()
        .map(|entry| CatalogEntry {
            tier: serde_json::from_value(entry.get("tier").cloned().unwrap_or(Value::Null))
                .unwrap_or(Tier {
                    memory: String::new(),
                    gb: serde_json::Number::from(0),
                }),
            repo: entry
                .get("repo")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            served_as: entry
                .get("eval")
                .and_then(|e| e.get("served_as"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            meets: entry
                .get("meets")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|m| m.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect();
    let tiers: Vec<Tier> = report
        .get("tiers")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|t| serde_json::from_value(t.clone()).ok())
                .collect()
        })
        .unwrap_or_else(|| entries.iter().map(|e| e.tier.clone()).collect());
    Ok(Catalog { entries, tiers })
}

fn mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        None
    } else {
        Some(values.iter().sum::<f64>() / values.len() as f64)
    }
}

pub fn read_report(json: &Value, name: &str, reports: &mut Reports) {
    let when = json
        .get("when")
        .and_then(Value::as_str)
        .unwrap_or(name)
        .to_string();
    if let Some(combos) = json.get("combos").and_then(Value::as_array) {
        for combo in combos {
            let scores: Vec<f64> = combo
                .get("scores")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.get("score").and_then(Value::as_f64))
                        .collect()
                })
                .unwrap_or_default();
            reports.results.push(ResultRow {
                eval: "replay".to_string(),
                part: "coding".to_string(),
                model: combo
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                when: when.clone(),
                score: mean(&scores),
            });
        }
        return;
    }
    let summary = json.get("summary");
    let has_model = json.get("model").and_then(Value::as_str).is_some();
    let summary_is_array = summary.map(Value::is_array).unwrap_or(false);
    if summary.is_some() && !summary_is_array && has_model {
        let metrics = summary
            .and_then(Value::as_object)
            .map(|obj| {
                obj.iter()
                    .map(|(k, v)| (k.clone(), v.as_f64()))
                    .collect::<HashMap<String, Option<f64>>>()
            })
            .unwrap_or_default();
        reports.speeds.push(Speed {
            model: json
                .get("model")
                .and_then(Value::as_str)
                .unwrap()
                .to_string(),
            when,
            metrics,
        });
        return;
    }
    if !summary_is_array || !has_model {
        reports.skipped.push(name.to_string());
        return;
    }
    let model = json
        .get("model")
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    let summary = summary.and_then(Value::as_array).unwrap();
    if summary.iter().any(|s| s.get("capability").is_some()) {
        for s in summary {
            let probes = s.get("probes").and_then(Value::as_i64).unwrap_or(0);
            reports.results.push(ResultRow {
                eval: "tracker".to_string(),
                part: s
                    .get("capability")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                model: model.clone(),
                when: when.clone(),
                score: if probes > 0 {
                    s.get("meanScore").and_then(Value::as_f64)
                } else {
                    None
                },
            });
        }
        return;
    }
    let mut tracks: Vec<(String, f64, f64)> = Vec::new();
    for s in summary {
        let track = s
            .get("track")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mean_score = s.get("meanScore").and_then(Value::as_f64).unwrap_or(0.0);
        let measured = s.get("measured").and_then(Value::as_f64).unwrap_or(0.0);
        match tracks.iter_mut().find(|(t, _, _)| *t == track) {
            Some(slot) => {
                slot.1 += mean_score * measured;
                slot.2 += measured;
            }
            None => tracks.push((track, mean_score * measured, measured)),
        }
    }
    for (part, sum, measured) in tracks {
        reports.results.push(ResultRow {
            eval: "corpus".to_string(),
            part,
            model: model.clone(),
            when: when.clone(),
            score: if measured != 0.0 {
                Some(sum / measured)
            } else {
                None
            },
        });
    }
}

fn json_files(path: &Path) -> Vec<std::path::PathBuf> {
    if path.is_file() {
        return vec![path.to_path_buf()];
    }
    let mut names: Vec<std::path::PathBuf> = match std::fs::read_dir(path) {
        Ok(entries) => entries.filter_map(|e| e.ok()).map(|e| e.path()).collect(),
        Err(_) => return vec![],
    };
    names.sort();
    let mut out = Vec::new();
    for child in names {
        if child.is_dir() {
            out.extend(json_files(&child));
        } else if child.extension().and_then(|e| e.to_str()) == Some("json") {
            out.push(child);
        }
    }
    out
}

pub fn load_reports(paths: &[String]) -> Reports {
    let mut reports = Reports::default();
    let files: Vec<std::path::PathBuf> = paths
        .iter()
        .flat_map(|p| json_files(Path::new(p)))
        .collect();
    for file in files {
        let name = file.to_string_lossy().to_string();
        match std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        {
            Some(json) => read_report(&json, &name, &mut reports),
            None => reports.skipped.push(name),
        }
    }
    reports
}

pub fn same_model(id: &str, entry: &CatalogEntry) -> bool {
    let lower = id.to_lowercase();
    let repo = entry.repo.to_lowercase();
    lower == entry.served_as.to_lowercase() || lower == repo || lower.ends_with(&format!("/{repo}"))
}

fn newest<'a>(items: &[&'a ResultRow]) -> Option<&'a ResultRow> {
    items.iter().max_by(|a, b| a.when.cmp(&b.when)).copied()
}

fn newest_speed<'a>(items: &[&'a Speed]) -> Option<&'a Speed> {
    items.iter().max_by(|a, b| a.when.cmp(&b.when)).copied()
}

pub fn job_score(
    bar: &JobBar,
    results: &[ResultRow],
    matches: &dyn Fn(&str) -> bool,
) -> (Option<f64>, Option<String>) {
    let mut low: Option<(f64, String)> = None;
    for source in &bar.sources {
        let candidates: Vec<&ResultRow> = results
            .iter()
            .filter(|r| r.eval == source.eval && r.part == source.part && matches(&r.model))
            .collect();
        let Some(latest) = newest(&candidates) else {
            continue;
        };
        let Some(score) = latest.score else {
            continue;
        };
        if low.as_ref().map(|(s, _)| score < *s).unwrap_or(true) {
            low = Some((score, format!("{}:{}", source.eval, source.part)));
        }
    }
    match low {
        Some((score, source)) => (Some(score), Some(source)),
        None => (None, None),
    }
}

fn round_tenth(value: f64) -> String {
    format!("{}", js_round(value * 10.0) / 10.0)
}

fn number_str(n: f64) -> String {
    format!("{n}")
}

pub fn speed_verdict(bar: &JobBar, speed: Option<&Speed>) -> (String, bool) {
    if bar.speed.is_empty() {
        return ("no bar".to_string(), true);
    }
    let Some(speed) = speed else {
        return ("not measured".to_string(), false);
    };
    let mut met = true;
    let text = bar
        .speed
        .iter()
        .map(|s| {
            let value = speed.metrics.get(&s.metric).and_then(|v| *v);
            let Some(value) = value else {
                met = false;
                return format!("{} not measured", s.metric);
            };
            let ok = s.min.map(|m| value >= m).unwrap_or(true)
                && s.max.map(|m| value <= m).unwrap_or(true);
            met = met && ok;
            let limit = match s.min {
                Some(m) => format!(">= {}", number_str(m)),
                None => format!("<= {}", number_str(s.max.unwrap_or(0.0))),
            };
            format!(
                "{} {} ({limit}, {})",
                s.metric,
                round_tenth(value),
                if ok { "met" } else { "short" }
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    (text, met)
}

fn note(routed: bool, met: bool, job: &str) -> String {
    if routed && !met {
        format!(
            "the catalog routes {job} to this model, and the scorecard does not show the bar met"
        )
    } else if !routed && met {
        format!("meets the bar: add {job} to meets in whelk-server/src/certified.rs")
    } else {
        String::new()
    }
}

pub fn scorecard(
    bars: &[JobBar],
    catalog: &Catalog,
    reports: &Reports,
    cloud: &[String],
) -> Vec<Row> {
    let is_cloud = |model: &str| {
        cloud
            .iter()
            .any(|id| id.to_lowercase() == model.to_lowercase())
    };
    let mut rows = Vec::new();
    for bar in bars {
        let cloud_score = if cloud.is_empty() {
            None
        } else {
            job_score(bar, &reports.results, &is_cloud).0
        };
        let target = match cloud_score {
            None => bar.floor,
            Some(c) => bar.floor.max(c - bar.margin),
        };
        for entry in &catalog.entries {
            let matches = |model: &str| !is_cloud(model) && same_model(model, entry);
            let (score, source) = job_score(bar, &reports.results, &matches);
            let routed = entry.meets.iter().any(|m| m == &bar.job);
            let matching_speeds: Vec<&Speed> = reports
                .speeds
                .iter()
                .filter(|s| matches(&s.model))
                .collect();
            let (speed_text, speed_met) = speed_verdict(bar, newest_speed(&matching_speeds));
            let met = score.map(|s| s >= target).unwrap_or(false) && speed_met;
            rows.push(Row {
                job: bar.job.clone(),
                tier: entry.tier.clone(),
                model: entry.repo.clone(),
                score,
                source,
                bar: target,
                cloud: cloud_score,
                gap: score.map(|s| s - target),
                speed: speed_text,
                met,
                routed,
                note: note(routed, met, &bar.job),
            });
        }
    }
    rows
}

fn tier_text(tier: &Tier) -> String {
    format!(
        "{} GB {}",
        tier.gb,
        if tier.memory == "vram" {
            "VRAM"
        } else {
            "unified"
        }
    )
}

pub fn uncovered(catalog: &Catalog) -> Vec<Tier> {
    catalog
        .tiers
        .iter()
        .filter(|tier| {
            !catalog.entries.iter().any(|entry| {
                entry.tier.memory == tier.memory
                    && number_f64(&entry.tier.gb) == number_f64(&tier.gb)
            })
        })
        .cloned()
        .collect()
}

pub fn markdown(rows: &[Row], catalog: &Catalog, when: &str) -> String {
    let mut lines: Vec<String> = vec![
        "# Local replacement scorecard".to_string(),
        String::new(),
        format!("Made {when} from eval/bar.json and the reports given."),
        String::new(),
        "| Job | Tier | Certified model | Score | Bar | Gap | Speed | Met | Routed | Note |"
            .to_string(),
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |".to_string(),
    ];
    for row in rows {
        let score = match (row.score, &row.source) {
            (Some(s), source) => format!("{} ({})", pct(s), source.as_deref().unwrap_or("")),
            (None, _) => "not measured".to_string(),
        };
        let bar = match row.cloud {
            None => format!("{} (floor)", pct(row.bar)),
            Some(c) => format!("{} (cloud {})", pct(row.bar), pct(c)),
        };
        let gap = match row.gap {
            None => "unknown".to_string(),
            Some(g) => {
                let sign = if g >= 0.0 { "+" } else { "" };
                format!("{sign}{} points", js_round(g * 100.0) as i64)
            }
        };
        lines.push(format!(
            "| {} | {} | `{}` | {score} | {bar} | {gap} | {} | {} | {} | {} |",
            row.job,
            tier_text(&row.tier),
            row.model,
            row.speed,
            if row.met { "yes" } else { "no" },
            if row.routed { "yes" } else { "no" },
            row.note
        ));
    }
    let missing = uncovered(catalog);
    if !missing.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "No certified model, so every job is short: {}.",
            missing.iter().map(tier_text).collect::<Vec<_>>().join(", ")
        ));
    }
    lines.join("\n")
}

fn all_values(argv: &[String], name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, a) in argv.iter().enumerate() {
        if a == name {
            if let Some(v) = argv.get(i + 1) {
                out.push(v.clone());
            }
        }
    }
    out
}

pub fn cli() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let catalog_path = all_values(&argv, "--catalog").into_iter().next();
    let results = all_values(&argv, "--results");
    let cloud = all_values(&argv, "--cloud");
    let bar_path = all_values(&argv, "--bar").into_iter().next();
    let out = all_values(&argv, "--out").into_iter().next();

    if catalog_path.is_none() || results.is_empty() {
        eprintln!(
            "Usage: eval-replacement --catalog <GET /admin/models answer> --results <report file or dir> [--results ...] [--cloud <model id>] [--out <dir>]"
        );
        return 64;
    }
    let bar_text = match &bar_path {
        Some(p) => match std::fs::read_to_string(p) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        },
        None => BAR_JSON.to_string(),
    };
    let bars = match serde_json::from_str::<BarFile>(&bar_text) {
        Ok(b) => b.jobs,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let catalog_text = match std::fs::read_to_string(catalog_path.as_deref().unwrap()) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let catalog = match serde_json::from_str::<Value>(&catalog_text)
        .map_err(|e| e.to_string())
        .and_then(|v| parse_catalog(&v))
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let reports = load_reports(&results);
    let rows = scorecard(&bars, &catalog, &reports, &cloud);
    let when = now_iso();
    let md = markdown(&rows, &catalog, &when);
    println!("{md}");
    if !reports.skipped.is_empty() {
        eprintln!(
            "\nSkipped {} file(s) that are not a tracker, replay, corpus or latency report. Grade coding-run records with replay.ts first.",
            reports.skipped.len()
        );
    }
    if let Some(out) = out {
        let date = iso_date(&when);
        let base = format!("{out}/replacement-{date}");
        let _ = write_text(Path::new(&format!("{base}.md")), &format!("{md}\n"));
        let json = serde_json::to_string_pretty(&json!({ "when": when, "rows": rows }))
            .unwrap_or_default();
        let _ = write_text(Path::new(&format!("{base}.json")), &json);
    }
    0
}
