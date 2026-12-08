use serde::{Deserialize, Serialize};

use crate::corpus::cache::GenCache;
use crate::corpus::graders::endpoint_judge;
use crate::corpus::hosts::{dns_resolve, refuse_cloud, Endpoint};
use crate::corpus::judge_check::{collect_verdicts, judge_agreement, NamedJudge, Verdict};
use crate::corpus::run::strip_thinking;
use crate::corpus::scorecard::report_name;
use crate::corpus::store::{corpus_root_default, dirs, read_json_dir, write_json};
use crate::corpus::types::{ChatItem, CorpusItem};
use crate::judge::JudgeConfig;
use crate::runner::endpoint_complete;
use crate::types::ChatMessage;
use crate::util::{js_round, now_iso, write_text};

pub const HUMAN: &str = "human";

/// One human verdict on one criterion for one item: the gold label that the
/// judges are measured against (WHK-1552). The gold set lives outside any git
/// tree, like the rest of the corpus, because it is dg's private data.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GoldLabel {
    #[serde(rename = "itemId")]
    pub item_id: String,
    pub criterion: String,
    pub label: bool,
}

pub fn load_gold(path: &std::path::Path) -> Result<Vec<GoldLabel>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        format!(
            "could not read the gold set at {}: {e}. Write it as a JSON array of {{itemId, criterion, label}}.",
            path.display()
        )
    })?;
    serde_json::from_str(&text).map_err(|e| {
        format!(
            "the gold set at {} is not valid: {e}. It must be a JSON array of {{itemId, criterion, label}}.",
            path.display()
        )
    })
}

/// Turn the human labels into verdicts from a reference judge named "human", so
/// the existing pairwise agreement measures each judge against the labels.
pub fn gold_verdicts(labels: &[GoldLabel]) -> Vec<Verdict> {
    labels
        .iter()
        .map(|g| Verdict {
            item_id: g.item_id.clone(),
            kind: String::new(),
            criterion: g.criterion.clone(),
            judge: HUMAN.to_string(),
            passed: Some(g.label),
            rationale: "human label".to_string(),
        })
        .collect()
}

#[derive(Clone, Serialize)]
pub struct JudgeGrade {
    pub judge: String,
    pub n: usize,
    pub accuracy: f64,
    pub kappa: Option<f64>,
    #[serde(rename = "byCriterion")]
    pub by_criterion: Vec<CriterionGrade>,
}

#[derive(Clone, Serialize)]
pub struct CriterionGrade {
    pub criterion: String,
    pub n: usize,
    pub accuracy: f64,
    pub kappa: Option<f64>,
}

#[derive(Clone, Serialize)]
pub struct GoldReport {
    pub model: String,
    pub when: String,
    pub items: usize,
    pub judges: Vec<JudgeGrade>,
}

/// Grade every judge against the human labels. For each judge it runs the
/// existing pairwise agreement with "human" as the reference, so accuracy is
/// the agreement rate and kappa is Cohen's kappa against the labels.
pub fn grade_against_gold(
    verdicts: &[Verdict],
    judge_names: &[String],
    model: &str,
    when: &str,
    items: usize,
) -> GoldReport {
    let judges = judge_names
        .iter()
        .map(|name| {
            let report = judge_agreement(verdicts, name, HUMAN);
            JudgeGrade {
                judge: name.clone(),
                n: report.overall.n,
                accuracy: report.overall.agreement_rate,
                kappa: report.overall.kappa,
                by_criterion: report
                    .by_criterion
                    .iter()
                    .map(|a| CriterionGrade {
                        criterion: a.criterion.clone(),
                        n: a.n,
                        accuracy: a.agreement_rate,
                        kappa: a.kappa,
                    })
                    .collect(),
            }
        })
        .collect();
    GoldReport {
        model: model.to_string(),
        when: when.to_string(),
        items,
        judges,
    }
}

fn pct(n: f64) -> String {
    format!("{}%", js_round(n * 100.0) as i64)
}

fn k(kappa: Option<f64>) -> String {
    match kappa {
        None => "n/a".to_string(),
        Some(k) => format!("{k:.2}"),
    }
}

pub fn gold_markdown(report: &GoldReport) -> String {
    let mut lines = vec![
        format!("# Judge validation against human labels: `{}`", report.model),
        String::new(),
        format!(
            "Run {}. Each judge is measured against dg's gold labels over {} item(s). A reference judge that disagrees with the person is not a reference (WHK-1552).",
            report.when, report.items
        ),
        String::new(),
        "| Judge | Labels | Accuracy | Kappa vs human |".to_string(),
        "| --- | --- | --- | --- |".to_string(),
    ];
    for j in &report.judges {
        lines.push(format!(
            "| `{}` | {} | {} | {} |",
            j.judge,
            j.n,
            pct(j.accuracy),
            k(j.kappa)
        ));
    }
    for j in &report.judges {
        lines.push(String::new());
        lines.push(format!("## `{}` by criterion", j.judge));
        lines.push(String::new());
        lines.push("| Criterion | Labels | Accuracy | Kappa |".to_string());
        lines.push("| --- | --- | --- | --- |".to_string());
        for c in &j.by_criterion {
            lines.push(format!(
                "| {} | {} | {} | {} |",
                c.criterion,
                c.n,
                pct(c.accuracy),
                k(c.kappa)
            ));
        }
    }
    lines.join("\n")
}

struct GoldArgs {
    base: String,
    model: String,
    key: Option<String>,
    judges: Vec<JudgeConfig>,
    gold: Option<String>,
    timeout_secs: f64,
    allow_cloud: bool,
    no_cache: bool,
}

fn parse_args(argv: &[String]) -> Option<GoldArgs> {
    let get = |flag: &str| {
        argv.iter()
            .position(|a| a == flag)
            .and_then(|i| argv.get(i + 1))
            .cloned()
    };
    let base = get("--base")?;
    let model = get("--model")?;
    let mut judges = vec![JudgeConfig {
        base_url: get("--judge-base")?,
        model: get("--judge-model")?,
        api_key: get("--judge-key").or_else(|| std::env::var("WHELK_EVAL_JUDGE_KEY").ok()),
    }];
    if let (Some(base_url), Some(model)) = (get("--mid-base"), get("--mid-model")) {
        judges.push(JudgeConfig {
            base_url,
            model,
            api_key: get("--mid-key"),
        });
    }
    if let (Some(base_url), Some(model)) = (get("--ref-base"), get("--ref-model")) {
        judges.push(JudgeConfig {
            base_url,
            model,
            api_key: get("--ref-key"),
        });
    }
    let timeout_secs: f64 = get("--timeout")
        .map(|v| v.parse().unwrap_or(f64::NAN))
        .unwrap_or(300.0);
    if !timeout_secs.is_finite() || timeout_secs <= 0.0 {
        return None;
    }
    Some(GoldArgs {
        base,
        model,
        key: get("--key"),
        judges,
        gold: get("--gold"),
        timeout_secs,
        allow_cloud: argv.iter().any(|a| a == "--allow-cloud"),
        no_cache: argv.iter().any(|a| a == "--no-cache"),
    })
}

const USAGE: &str = "usage: eval-corpus-gold-check --base <url> --model <id> [--key <key>] --judge-base <url> --judge-model <id> [--judge-key <key>] [--mid-base <url> --mid-model <id>] [--ref-base <url> --ref-model <id> [--ref-key <key>]] [--gold <path>] [--timeout <seconds>] [--no-cache] [--allow-cloud]";

pub fn cli() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(args) = parse_args(&argv) else {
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
    let gold_path = match &args.gold {
        Some(path) => std::path::PathBuf::from(path),
        None => root.join("gold.json"),
    };
    let gold = match load_gold(&gold_path) {
        Ok(gold) => gold,
        Err(message) => {
            eprintln!("{message}");
            return 1;
        }
    };
    if gold.is_empty() {
        eprintln!("the gold set at {} has no labels.", gold_path.display());
        return 1;
    }

    let resolve = dns_resolve();
    let mut endpoints = vec![
        Endpoint {
            flag: "--base",
            url: Some(args.base.clone()),
        },
        Endpoint {
            flag: "--judge-base",
            url: args.judges.first().map(|j| j.base_url.clone()),
        },
    ];
    for (flag, judge) in [("--mid-base", 1usize), ("--ref-base", 2usize)] {
        endpoints.push(Endpoint {
            flag,
            url: args.judges.get(judge).map(|j| j.base_url.clone()),
        });
    }
    if let Some(refusal) = refuse_cloud(&endpoints, args.allow_cloud, &resolve) {
        eprintln!("{refusal}");
        return 77;
    }

    let approved: Vec<CorpusItem> = read_json_dir(&dirs(&root).approved);
    let labeled: std::collections::HashSet<&str> =
        gold.iter().map(|g| g.item_id.as_str()).collect();
    let items: Vec<ChatItem> = approved
        .into_iter()
        .filter_map(|i| match i {
            CorpusItem::Chat(c) if labeled.contains(c.id.as_str()) => Some(c),
            _ => None,
        })
        .collect();
    if items.is_empty() {
        eprintln!(
            "no approved chat item matches an itemId in the gold set. The gold set names {} item(s).",
            labeled.len()
        );
        return 1;
    }

    let timeout_ms = (args.timeout_secs * 1000.0) as u64;
    let complete = endpoint_complete(
        &args.base,
        &args.model,
        args.key.as_deref(),
        Some(timeout_ms),
    );
    let cache: Option<GenCache> = if args.no_cache {
        None
    } else {
        Some(GenCache::new(dirs(&root).cache, &args.model))
    };
    let judge_names: Vec<String> = args.judges.iter().map(|j| j.model.clone()).collect();
    let judges: Vec<NamedJudge> = args
        .judges
        .iter()
        .map(|j| NamedJudge {
            name: j.model.clone(),
            judge: endpoint_judge(j.clone(), Some(timeout_ms)),
        })
        .collect();

    eprintln!(
        "Grading {} judge(s) against {} human label(s) over {} item(s) with the replies of {}.",
        judge_names.len(),
        gold.len(),
        items.len(),
        args.model
    );
    let mut verdicts: Vec<Verdict> = gold_verdicts(&gold);
    for (index, item) in items.iter().enumerate() {
        let messages: Vec<ChatMessage> = item
            .messages
            .iter()
            .take(item.score_turn)
            .map(|m| ChatMessage::text(&m.role, &m.text))
            .collect();
        let generated = match &cache {
            Some(cache) => cache.complete_cached(&item.id, &messages, || complete(&messages, None)),
            None => complete(&messages, None),
        };
        match generated {
            Ok(turn) => {
                let reply = strip_thinking(turn.content.as_deref().unwrap_or(""));
                verdicts.extend(collect_verdicts(item, &reply, &judges));
                eprintln!("[{}/{}] {}: judged", index + 1, items.len(), item.id);
            }
            Err(error) => eprintln!(
                "[{}/{}] {}: no reply ({error})",
                index + 1,
                items.len(),
                item.id
            ),
        }
    }

    let when = now_iso();
    let report = grade_against_gold(&verdicts, &judge_names, &args.model, &when, items.len());
    let reports = dirs(&root).reports;
    let _ = std::fs::create_dir_all(&reports);
    let name = format!("{}-gold", report_name(&when, &args.model));
    if let Ok(value) = serde_json::to_value(&report) {
        let _ = write_json(&reports, &name, &value);
    }
    let _ = write_text(&reports.join(format!("{name}.md")), &gold_markdown(&report));
    for j in &report.judges {
        eprintln!(
            "  {:<28} accuracy {} kappa {} over {} label(s)",
            j.judge,
            pct(j.accuracy),
            k(j.kappa),
            j.n
        );
    }
    eprintln!("Report: {}.md", reports.join(&name).display());
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(item: &str, criterion: &str, judge: &str, passed: bool) -> Verdict {
        Verdict {
            item_id: item.into(),
            kind: "fact".into(),
            criterion: criterion.into(),
            judge: judge.into(),
            passed: Some(passed),
            rationale: String::new(),
        }
    }

    #[test]
    fn gold_labels_become_verdicts_from_the_human_judge() {
        let labels = vec![GoldLabel {
            item_id: "1".into(),
            criterion: "concise".into(),
            label: true,
        }];
        let v = gold_verdicts(&labels);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].judge, HUMAN);
        assert_eq!(v[0].passed, Some(true));
    }

    #[test]
    fn a_judge_that_matches_the_human_scores_full_accuracy() {
        let gold = vec![
            GoldLabel {
                item_id: "1".into(),
                criterion: "c".into(),
                label: true,
            },
            GoldLabel {
                item_id: "2".into(),
                criterion: "c".into(),
                label: false,
            },
        ];
        let mut verdicts = gold_verdicts(&gold);
        // "good" agrees with every label; "bad" disagrees with every label.
        verdicts.push(verdict("1", "c", "good", true));
        verdicts.push(verdict("2", "c", "good", false));
        verdicts.push(verdict("1", "c", "bad", false));
        verdicts.push(verdict("2", "c", "bad", true));
        let report = grade_against_gold(
            &verdicts,
            &["good".to_string(), "bad".to_string()],
            "m",
            "2026-10-24T00:00:00Z",
            2,
        );
        let good = report.judges.iter().find(|j| j.judge == "good").unwrap();
        let bad = report.judges.iter().find(|j| j.judge == "bad").unwrap();
        assert_eq!(good.n, 2);
        assert_eq!(good.accuracy, 1.0);
        assert_eq!(bad.accuracy, 0.0);
    }

    #[test]
    fn gold_load_refuses_a_malformed_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gold.json");
        std::fs::write(&path, "not json").unwrap();
        assert!(load_gold(&path).is_err());
    }
}
