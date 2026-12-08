use serde::Serialize;

use crate::corpus::cache::GenCache;
use crate::corpus::graders::{
    endpoint_judge, kept_answer, replay_messages, ChatJudge, JudgeRequest, COMPARE_CRITERION,
};
use crate::corpus::hosts::{dns_resolve, refuse_cloud, Endpoint};
use crate::corpus::run::{stratified_sample, strip_thinking};
use crate::corpus::scorecard::report_name;
use crate::corpus::store::{corpus_root_default, dirs, read_json_dir, write_json};
use crate::corpus::types::{ChatItem, CorpusItem};
use crate::judge::JudgeConfig;
use crate::runner::endpoint_complete;
use crate::types::ChatMessage;
use crate::util::{js_round, now_iso, write_text};

type Pair = (Option<bool>, Option<bool>);

pub struct NamedJudge<'a> {
    pub name: String,
    pub judge: ChatJudge<'a>,
}

#[derive(Clone)]
pub struct Verdict {
    pub item_id: String,
    pub kind: String,
    pub criterion: String,
    pub judge: String,
    pub passed: Option<bool>,
    pub rationale: String,
}

fn criteria(item: &ChatItem) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    for grader in &item.graders {
        match grader {
            crate::corpus::types::ChatGrader::Judged { criterion } => {
                out.push((criterion.clone(), None));
            }
            crate::corpus::types::ChatGrader::CompareKept => {
                if let Some(kept) = kept_answer(item) {
                    out.push((COMPARE_CRITERION.to_string(), Some(kept)));
                }
            }
            _ => {}
        }
    }
    out
}

pub fn collect_verdicts(item: &ChatItem, reply: &str, judges: &[NamedJudge]) -> Vec<Verdict> {
    let context = replay_messages(item);
    let mut out = Vec::new();
    for (criterion, kept) in criteria(item) {
        for named in judges {
            let request = JudgeRequest {
                context: context.clone(),
                reply: reply.to_string(),
                criterion: if kept.is_none() {
                    Some(criterion.clone())
                } else {
                    None
                },
                kept: kept.clone(),
            };
            let judgment = (named.judge)(&request);
            out.push(Verdict {
                item_id: item.id.clone(),
                kind: item.kind.clone(),
                criterion: criterion.clone(),
                judge: named.name.clone(),
                passed: judgment.as_ref().map(|j| j.passed),
                rationale: judgment
                    .map(|j| j.rationale)
                    .unwrap_or_else(|| "the judge could not answer".to_string()),
            });
        }
    }
    out
}

#[derive(Clone, Serialize)]
pub struct Agreement {
    pub criterion: String,
    pub n: usize,
    pub agree: usize,
    #[serde(rename = "agreementRate")]
    pub agreement_rate: f64,
    pub kappa: Option<f64>,
    #[serde(rename = "bothPass")]
    pub both_pass: usize,
    #[serde(rename = "bothFail")]
    pub both_fail: usize,
    #[serde(rename = "testOnly")]
    pub test_only: usize,
    #[serde(rename = "refOnly")]
    pub ref_only: usize,
}

pub fn cohen_kappa(
    both_pass: usize,
    both_fail: usize,
    test_only: usize,
    ref_only: usize,
) -> Option<f64> {
    let n = (both_pass + both_fail + test_only + ref_only) as f64;
    if n == 0.0 {
        return None;
    }
    let po = (both_pass + both_fail) as f64 / n;
    let test_yes = (both_pass + test_only) as f64 / n;
    let ref_yes = (both_pass + ref_only) as f64 / n;
    let pe = test_yes * ref_yes + (1.0 - test_yes) * (1.0 - ref_yes);
    if pe == 1.0 {
        return Some(if po == 1.0 { 1.0 } else { 0.0 });
    }
    Some((po - pe) / (1.0 - pe))
}

fn tally(pairs: &[Pair]) -> Agreement {
    let (mut both_pass, mut both_fail, mut test_only, mut ref_only) = (0, 0, 0, 0);
    for (test, refv) in pairs {
        let (Some(test), Some(refv)) = (test, refv) else {
            continue;
        };
        match (*test, *refv) {
            (true, true) => both_pass += 1,
            (false, false) => both_fail += 1,
            (true, false) => test_only += 1,
            (false, true) => ref_only += 1,
        }
    }
    let n = both_pass + both_fail + test_only + ref_only;
    Agreement {
        criterion: String::new(),
        n,
        agree: both_pass + both_fail,
        agreement_rate: if n > 0 {
            (both_pass + both_fail) as f64 / n as f64
        } else {
            0.0
        },
        kappa: cohen_kappa(both_pass, both_fail, test_only, ref_only),
        both_pass,
        both_fail,
        test_only,
        ref_only,
    }
}

#[derive(Clone, Serialize)]
pub struct Disagreement {
    #[serde(rename = "itemId")]
    pub item_id: String,
    pub criterion: String,
    pub test: bool,
    #[serde(rename = "ref")]
    pub ref_: bool,
    #[serde(rename = "testRationale")]
    pub test_rationale: String,
    #[serde(rename = "refRationale")]
    pub ref_rationale: String,
}

#[derive(Clone, Serialize)]
pub struct JudgeReport {
    #[serde(rename = "testJudge")]
    pub test_judge: String,
    #[serde(rename = "refJudge")]
    pub ref_judge: String,
    pub overall: Agreement,
    #[serde(rename = "byCriterion")]
    pub by_criterion: Vec<Agreement>,
    pub disagreements: Vec<Disagreement>,
}

pub fn judge_agreement(verdicts: &[Verdict], test_judge: &str, ref_judge: &str) -> JudgeReport {
    use std::collections::HashMap;
    let mut order: Vec<String> = Vec::new();
    let mut by_pair: HashMap<String, (Option<Verdict>, Option<Verdict>)> = HashMap::new();
    for v in verdicts {
        if v.judge != test_judge && v.judge != ref_judge {
            continue;
        }
        let key = format!("{}\u{0}{}", v.item_id, v.criterion);
        let slot = by_pair.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            (None, None)
        });
        if v.judge == test_judge {
            slot.0 = Some(v.clone());
        } else {
            slot.1 = Some(v.clone());
        }
    }
    let mut per_criterion_order: Vec<String> = Vec::new();
    let mut per_criterion: HashMap<String, Vec<Pair>> = HashMap::new();
    let mut all: Vec<Pair> = Vec::new();
    let mut disagreements: Vec<Disagreement> = Vec::new();
    for key in &order {
        let (test, refv) = &by_pair[key];
        let (Some(test), Some(refv)) = (test, refv) else {
            continue;
        };
        let pair = (test.passed, refv.passed);
        all.push(pair);
        per_criterion
            .entry(test.criterion.clone())
            .or_insert_with(|| {
                per_criterion_order.push(test.criterion.clone());
                Vec::new()
            })
            .push(pair);
        if let (Some(tp), Some(rp)) = (test.passed, refv.passed) {
            if tp != rp {
                disagreements.push(Disagreement {
                    item_id: test.item_id.clone(),
                    criterion: test.criterion.clone(),
                    test: tp,
                    ref_: rp,
                    test_rationale: test.rationale.clone(),
                    ref_rationale: refv.rationale.clone(),
                });
            }
        }
    }
    let mut by_criterion: Vec<Agreement> = per_criterion_order
        .iter()
        .map(|criterion| {
            let mut a = tally(&per_criterion[criterion]);
            a.criterion = criterion.clone();
            a
        })
        .collect();
    by_criterion.sort_by(|a, b| a.criterion.cmp(&b.criterion));
    let mut overall = tally(&all);
    overall.criterion = "<overall>".to_string();
    JudgeReport {
        test_judge: test_judge.to_string(),
        ref_judge: ref_judge.to_string(),
        overall,
        by_criterion,
        disagreements,
    }
}

fn kappa_label(kappa: Option<f64>) -> &'static str {
    match kappa {
        None => "no data",
        Some(k) if k < 0.0 => "worse than chance",
        Some(k) if k < 0.2 => "slight",
        Some(k) if k < 0.4 => "fair",
        Some(k) if k < 0.6 => "moderate",
        Some(k) if k < 0.8 => "substantial",
        Some(_) => "almost perfect",
    }
}

fn k(kappa: Option<f64>) -> String {
    match kappa {
        None => "n/a".to_string(),
        Some(k) => format!("{k:.2}"),
    }
}

fn pct(n: f64) -> String {
    format!("{}%", js_round(n * 100.0) as i64)
}

pub fn judge_report_markdown(report: &JudgeReport) -> String {
    let mut lines = vec![
        format!("# Judge agreement: `{}` against `{}`", report.test_judge, report.ref_judge),
        String::new(),
        format!(
            "Reference judge: `{}`. A low kappa on a criterion means the two judges read that criterion differently, so the criterion is the suspect, not the model under test.",
            report.ref_judge
        ),
        String::new(),
        "| Criterion | Pairs | Agreement | Kappa | Reading |".to_string(),
        "| --- | --- | --- | --- | --- |".to_string(),
        format!(
            "| <overall> | {} | {} | {} | {} |",
            report.overall.n,
            pct(report.overall.agreement_rate),
            k(report.overall.kappa),
            kappa_label(report.overall.kappa)
        ),
    ];
    for a in &report.by_criterion {
        lines.push(format!(
            "| {} | {} | {} | {} | {} |",
            a.criterion,
            a.n,
            pct(a.agreement_rate),
            k(a.kappa),
            kappa_label(a.kappa)
        ));
    }
    lines.push(String::new());
    lines.push("## Disagreements".to_string());
    lines.push(String::new());
    if report.disagreements.is_empty() {
        lines.push("None.".to_string());
    }
    for d in &report.disagreements {
        lines.push(format!("### {} — {}", d.item_id, d.criterion));
        lines.push(format!(
            "- {} said {}: {}",
            report.test_judge,
            if d.test { "pass" } else { "fail" },
            d.test_rationale
        ));
        lines.push(format!(
            "- {} said {}: {}",
            report.ref_judge,
            if d.ref_ { "pass" } else { "fail" },
            d.ref_rationale
        ));
        lines.push(String::new());
    }
    lines.join("\n")
}

#[derive(Clone, Serialize)]
pub struct CriterionThreeWay {
    pub criterion: String,
    pub n: usize,
    #[serde(rename = "allAgree")]
    pub all_agree: usize,
    #[serde(rename = "agreeRate")]
    pub agree_rate: f64,
}

#[derive(Clone, Serialize)]
pub struct ThreeWayReport {
    pub judges: Vec<String>,
    pub pairs: Vec<JudgeReport>,
    #[serde(rename = "byCriterion")]
    pub by_criterion: Vec<CriterionThreeWay>,
    #[serde(rename = "agreedCriteria")]
    pub agreed_criteria: Vec<String>,
}

/// Agreement across more than two judges. It reports each pair with the same
/// two-judge measure, then, per criterion, how often every judge gave the same
/// verdict on the same item. A criterion where all judges always agree is one
/// the judges read the same way; a low rate marks a criterion the judges read
/// differently (WHK-1549).
pub fn three_way_agreement(verdicts: &[Verdict], judges: &[String]) -> ThreeWayReport {
    use std::collections::HashMap;
    let mut pairs = Vec::new();
    for i in 0..judges.len() {
        for j in (i + 1)..judges.len() {
            pairs.push(judge_agreement(verdicts, &judges[i], &judges[j]));
        }
    }
    let mut order: Vec<String> = Vec::new();
    let mut by_key: HashMap<String, (String, HashMap<String, Option<bool>>)> = HashMap::new();
    for v in verdicts {
        if !judges.iter().any(|j| j == &v.judge) {
            continue;
        }
        let key = format!("{}\u{0}{}", v.item_id, v.criterion);
        let slot = by_key.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            (v.criterion.clone(), HashMap::new())
        });
        slot.1.insert(v.judge.clone(), v.passed);
    }
    let mut crit_order: Vec<String> = Vec::new();
    let mut per: HashMap<String, (usize, usize)> = HashMap::new();
    for key in &order {
        let (criterion, judge_map) = &by_key[key];
        let present: Vec<bool> = judges
            .iter()
            .filter_map(|j| judge_map.get(j).copied().flatten())
            .collect();
        if present.len() != judges.len() {
            continue;
        }
        let slot = per.entry(criterion.clone()).or_insert_with(|| {
            crit_order.push(criterion.clone());
            (0, 0)
        });
        slot.0 += 1;
        if present.iter().all(|&v| v == present[0]) {
            slot.1 += 1;
        }
    }
    let mut by_criterion: Vec<CriterionThreeWay> = crit_order
        .iter()
        .map(|c| {
            let (n, all_agree) = per[c];
            CriterionThreeWay {
                criterion: c.clone(),
                n,
                all_agree,
                agree_rate: if n > 0 {
                    all_agree as f64 / n as f64
                } else {
                    0.0
                },
            }
        })
        .collect();
    by_criterion.sort_by(|a, b| a.criterion.cmp(&b.criterion));
    let agreed_criteria: Vec<String> = by_criterion
        .iter()
        .filter(|c| c.n > 0 && c.all_agree == c.n)
        .map(|c| c.criterion.clone())
        .collect();
    ThreeWayReport {
        judges: judges.to_vec(),
        pairs,
        by_criterion,
        agreed_criteria,
    }
}

pub fn three_way_markdown(report: &ThreeWayReport) -> String {
    let mut lines = vec![
        format!("# Judge sensitivity across {} judges", report.judges.len()),
        String::new(),
        format!(
            "Judges: {}.",
            report
                .judges
                .iter()
                .map(|j| format!("`{j}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        String::new(),
        "A low pairwise agreement on a criterion means the judges read that criterion differently, so the criterion is the suspect, not the model under test.".to_string(),
        String::new(),
        "## Pairwise agreement".to_string(),
        String::new(),
        "| Pair | Pairs | Agreement | Kappa |".to_string(),
        "| --- | --- | --- | --- |".to_string(),
    ];
    for p in &report.pairs {
        lines.push(format!(
            "| `{}` vs `{}` | {} | {} | {} |",
            p.test_judge,
            p.ref_judge,
            p.overall.n,
            pct(p.overall.agreement_rate),
            k(p.overall.kappa)
        ));
    }
    lines.push(String::new());
    lines.push("## Three-way agreement by criterion".to_string());
    lines.push(String::new());
    lines.push("| Criterion | Items (all answered) | All agree | Rate |".to_string());
    lines.push("| --- | --- | --- | --- |".to_string());
    for c in &report.by_criterion {
        lines.push(format!(
            "| {} | {} | {} | {} |",
            c.criterion,
            c.n,
            c.all_agree,
            pct(c.agree_rate)
        ));
    }
    lines.push(String::new());
    lines.push("## Criteria the judges agree on".to_string());
    lines.push(String::new());
    if report.agreed_criteria.is_empty() {
        lines.push("None: no criterion had every judge agree on every item.".to_string());
    } else {
        for c in &report.agreed_criteria {
            lines.push(format!("- {c}"));
        }
    }
    lines.join("\n")
}

struct JudgeCheckArgs {
    base: String,
    model: String,
    key: Option<String>,
    test_judge: JudgeConfig,
    mid_judge: Option<JudgeConfig>,
    ref_judge: JudgeConfig,
    track: String,
    sample: Option<usize>,
    timeout_secs: f64,
    concurrency: usize,
    allow_cloud: bool,
    no_cache: bool,
}

fn parse_args(argv: &[String]) -> Option<JudgeCheckArgs> {
    let get = |flag: &str| {
        argv.iter()
            .position(|a| a == flag)
            .and_then(|i| argv.get(i + 1))
            .cloned()
    };
    let base = get("--base")?;
    let model = get("--model")?;
    let judge_base = get("--judge-base")?;
    let judge_model = get("--judge-model")?;
    let ref_base = get("--ref-base")?;
    let ref_model = get("--ref-model")?;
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
    Some(JudgeCheckArgs {
        base,
        model,
        key: get("--key"),
        test_judge: JudgeConfig {
            base_url: judge_base,
            model: judge_model,
            api_key: get("--judge-key").or_else(|| std::env::var("WHELK_EVAL_JUDGE_KEY").ok()),
        },
        mid_judge: match (get("--mid-base"), get("--mid-model")) {
            (Some(base_url), Some(model)) => Some(JudgeConfig {
                base_url,
                model,
                api_key: get("--mid-key"),
            }),
            _ => None,
        },
        ref_judge: JudgeConfig {
            base_url: ref_base,
            model: ref_model,
            api_key: get("--ref-key"),
        },
        track: get("--track").unwrap_or_else(|| "chat".to_string()),
        sample,
        timeout_secs,
        concurrency: concurrency_raw.floor() as usize,
        allow_cloud: argv.iter().any(|a| a == "--allow-cloud"),
        no_cache: argv.iter().any(|a| a == "--no-cache"),
    })
}

const USAGE: &str = "usage: corpus-judge-check --base <url> --model <id> [--key <key>] --judge-base <url> --judge-model <id> [--judge-key <key>] [--mid-base <url> --mid-model <id> [--mid-key <key>]] --ref-base <url> --ref-model <id> [--ref-key <key>] [--track chat] [--sample <n per kind>] [--timeout <seconds>] [--concurrency <n>] [--no-cache] [--allow-cloud]";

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
    let approved: Vec<CorpusItem> = read_json_dir(&dirs(&root).approved);
    let matched: Vec<CorpusItem> = approved
        .into_iter()
        .filter(|i| matches!(i, CorpusItem::Chat(_)) && i.track().as_str() == args.track)
        .collect();
    let sampled = match args.sample {
        None => matched,
        Some(n) => stratified_sample(matched, n),
    };
    let items: Vec<ChatItem> = sampled
        .into_iter()
        .filter_map(|i| match i {
            CorpusItem::Chat(c) => Some(c),
            _ => None,
        })
        .collect();
    if items.is_empty() {
        eprintln!(
            "No approved chat item matches in {}.",
            dirs(&root).approved.display()
        );
        return 1;
    }
    let resolve = dns_resolve();
    let refusal = refuse_cloud(
        &[
            Endpoint {
                flag: "--base",
                url: Some(args.base.clone()),
            },
            Endpoint {
                flag: "--judge-base",
                url: Some(args.test_judge.base_url.clone()),
            },
            Endpoint {
                flag: "--mid-base",
                url: args.mid_judge.as_ref().map(|j| j.base_url.clone()),
            },
            Endpoint {
                flag: "--ref-base",
                url: Some(args.ref_judge.base_url.clone()),
            },
        ],
        args.allow_cloud,
        &resolve,
    );
    if let Some(refusal) = refusal {
        eprintln!("{refusal}");
        return 77;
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
    let mut judges = vec![NamedJudge {
        name: args.test_judge.model.clone(),
        judge: endpoint_judge(args.test_judge.clone(), Some(timeout_ms)),
    }];
    if let Some(mid) = &args.mid_judge {
        judges.push(NamedJudge {
            name: mid.model.clone(),
            judge: endpoint_judge(mid.clone(), Some(timeout_ms)),
        });
    }
    judges.push(NamedJudge {
        name: args.ref_judge.model.clone(),
        judge: endpoint_judge(args.ref_judge.clone(), Some(timeout_ms)),
    });
    let judge_names: Vec<String> = judges.iter().map(|j| j.name.clone()).collect();

    eprintln!(
        "Judging {} reply(ies) from {} with {}, {} at a time.",
        items.len(),
        args.model,
        judge_names.join(", "),
        args.concurrency
    );
    let total = items.len();
    let mut verdicts: Vec<Verdict> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let done = index + 1;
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
                let got = collect_verdicts(item, &reply, &judges);
                let n = got.len();
                verdicts.extend(got);
                eprintln!("[{done}/{total}] {}: {n} verdict(s)", item.id);
            }
            Err(error) => {
                eprintln!("[{done}/{total}] {}: no reply ({error})", item.id);
            }
        }
    }

    let reports = dirs(&root).reports;
    let _ = std::fs::create_dir_all(&reports);
    let when = now_iso();
    if judge_names.len() > 2 {
        let report = three_way_agreement(&verdicts, &judge_names);
        let tags: Vec<String> = judge_names
            .iter()
            .map(|m| report_name("", m)[1..].to_string())
            .collect();
        let name = format!(
            "{}-judges-{}",
            report_name(&when, &args.model),
            tags.join("-")
        );
        if let Ok(value) = serde_json::to_value(&report) {
            let _ = write_json(&reports, &name, &value);
        }
        let _ = write_text(
            &reports.join(format!("{name}.md")),
            &three_way_markdown(&report),
        );
        eprintln!(
            "{} judges, {} pairwise comparisons. The judges agree on {} of {} criteria. Report: {}.md",
            judge_names.len(),
            report.pairs.len(),
            report.agreed_criteria.len(),
            report.by_criterion.len(),
            reports.join(&name).display()
        );
        return 0;
    }
    let report = judge_agreement(&verdicts, &args.test_judge.model, &args.ref_judge.model);
    let test_tag = report_name("", &args.test_judge.model);
    let ref_tag = report_name("", &args.ref_judge.model);
    let name = format!(
        "{}-judge-{}-vs-{}",
        report_name(&when, &args.model),
        &test_tag[1..],
        &ref_tag[1..]
    );
    if let Ok(value) = serde_json::to_value(&report) {
        let _ = write_json(&reports, &name, &value);
    }
    let _ = write_text(
        &reports.join(format!("{name}.md")),
        &judge_report_markdown(&report),
    );
    eprintln!(
        "Overall agreement {}% (kappa {}) over {} pairs. Report: {}.md",
        js_round(report.overall.agreement_rate * 100.0) as i64,
        match report.overall.kappa {
            None => "n/a".to_string(),
            Some(k) => format!("{k:.2}"),
        },
        report.overall.n,
        reports.join(&name).display()
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perfect_agreement_has_kappa_one() {
        assert_eq!(cohen_kappa(5, 5, 0, 0), Some(1.0));
    }

    #[test]
    fn tally_counts_the_four_cells() {
        let pairs = vec![
            (Some(true), Some(true)),
            (Some(false), Some(false)),
            (Some(true), Some(false)),
        ];
        let a = tally(&pairs);
        assert_eq!(a.both_pass, 1);
        assert_eq!(a.both_fail, 1);
        assert_eq!(a.test_only, 1);
        assert_eq!(a.n, 3);
    }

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
    fn three_way_lists_a_criterion_only_when_every_judge_agrees() {
        let judges = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let verdicts = vec![
            // criterion "all": every judge passes it on item 1
            verdict("1", "all", "a", true),
            verdict("1", "all", "b", true),
            verdict("1", "all", "c", true),
            // criterion "split": c disagrees on item 1
            verdict("1", "split", "a", true),
            verdict("1", "split", "b", true),
            verdict("1", "split", "c", false),
        ];
        let report = three_way_agreement(&verdicts, &judges);
        assert_eq!(report.pairs.len(), 3, "three judges give three pairs");
        assert_eq!(report.agreed_criteria, vec!["all".to_string()]);
        let split = report
            .by_criterion
            .iter()
            .find(|c| c.criterion == "split")
            .unwrap();
        assert_eq!(split.n, 1);
        assert_eq!(split.all_agree, 0);
    }

    #[test]
    fn agreement_pairs_test_and_ref_by_item_and_criterion() {
        let verdicts = vec![
            Verdict {
                item_id: "1".into(),
                kind: "fact".into(),
                criterion: "c".into(),
                judge: "t".into(),
                passed: Some(true),
                rationale: "x".into(),
            },
            Verdict {
                item_id: "1".into(),
                kind: "fact".into(),
                criterion: "c".into(),
                judge: "r".into(),
                passed: Some(false),
                rationale: "y".into(),
            },
        ];
        let report = judge_agreement(&verdicts, "t", "r");
        assert_eq!(report.overall.n, 1);
        assert_eq!(report.disagreements.len(), 1);
    }
}
