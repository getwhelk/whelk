use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::corpus::types::{ItemScore, Track};
use crate::util::{iso_date, js_round, safe_model};

pub fn good_enough(track: Track) -> f64 {
    match track {
        Track::Coding | Track::Flow => 0.8,
        Track::Chat => 0.9,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KindSummary {
    pub track: Track,
    pub kind: String,
    pub items: usize,
    pub measured: usize,
    pub passed: usize,
    #[serde(rename = "timedOut")]
    pub timed_out: usize,
    #[serde(rename = "noVerdict")]
    pub no_verdict: usize,
    #[serde(rename = "meanScore")]
    pub mean_score: f64,
    #[serde(rename = "passRate")]
    pub pass_rate: f64,
    #[serde(rename = "passLow")]
    pub pass_low: f64,
    #[serde(rename = "passHigh")]
    pub pass_high: f64,
    #[serde(
        rename = "medianGenMs",
        skip_serializing_if = "Option::is_none",
        default
    )]
    pub median_gen_ms: Option<f64>,
    #[serde(rename = "goodEnough")]
    pub good_enough: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CriterionSummary {
    pub criterion: String,
    pub advisory: bool,
    pub pass: usize,
    pub fail: usize,
}

pub fn criteria_summary(scores: &[ItemScore]) -> Vec<CriterionSummary> {
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, (bool, usize, usize)> = HashMap::new();
    for s in scores {
        for r in &s.results {
            if r.skipped.is_some() {
                continue;
            }
            let slot = map.entry(r.check.clone()).or_insert_with(|| {
                order.push(r.check.clone());
                (false, 0, 0)
            });
            slot.0 = slot.0 || r.advisory.unwrap_or(false);
            if r.passed {
                slot.1 += 1;
            } else {
                slot.2 += 1;
            }
        }
    }
    let mut out: Vec<CriterionSummary> = order
        .into_iter()
        .map(|criterion| {
            let (advisory, pass, fail) = map[&criterion];
            CriterionSummary {
                criterion,
                advisory,
                pass,
                fail,
            }
        })
        .collect();
    let fail_rate = |pass: usize, fail: usize| {
        if pass + fail > 0 {
            fail as f64 / (pass + fail) as f64
        } else {
            0.0
        }
    };
    out.sort_by(|a, b| {
        (a.advisory as i32).cmp(&(b.advisory as i32)).then(
            fail_rate(b.pass, b.fail)
                .partial_cmp(&fail_rate(a.pass, a.fail))
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    out
}

pub fn wilson(passed: usize, n: usize, z: f64) -> (f64, f64) {
    if n == 0 {
        return (0.0, 0.0);
    }
    let n = n as f64;
    let p = passed as f64 / n;
    let z2 = z * z;
    let denom = 1.0 + z2 / n;
    let center = p + z2 / (2.0 * n);
    let margin = z * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt();
    (
        0.0_f64.max((center - margin) / denom),
        1.0_f64.min((center + margin) / denom),
    )
}

pub fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = sorted.len() / 2;
    Some(if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunConfig {
    pub model: String,
    pub base: String,
    #[serde(
        rename = "judgeModel",
        skip_serializing_if = "Option::is_none",
        default
    )]
    pub judge_model: Option<String>,
    pub temperature: f64,
    #[serde(rename = "timeoutSecs")]
    pub timeout_secs: f64,
    pub concurrency: usize,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub sample: Option<usize>,
    pub items: usize,
    pub kinds: HashMap<String, usize>,
    pub corpus: String,
    pub prompts: String,
    pub hash: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scorecard {
    pub model: String,
    pub base: String,
    pub when: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub config: Option<RunConfig>,
    pub summary: Vec<KindSummary>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub criteria: Option<Vec<CriterionSummary>>,
    pub scores: Vec<ItemScore>,
}

fn track_order(track: Track) -> usize {
    match track {
        Track::Coding => 0,
        Track::Flow => 1,
        Track::Chat => 2,
    }
}

pub fn summarize(scores: &[ItemScore]) -> Vec<KindSummary> {
    let mut order: Vec<(Track, String)> = Vec::new();
    let mut groups: HashMap<(Track, String), Vec<&ItemScore>> = HashMap::new();
    for score in scores {
        let key = (score.track, score.kind.clone());
        groups.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            Vec::new()
        });
        groups
            .get_mut(&(score.track, score.kind.clone()))
            .unwrap()
            .push(score);
    }
    let mut out: Vec<KindSummary> = order
        .into_iter()
        .map(|key| {
            let group = &groups[&key];
            let (track, kind) = key;
            let measured: Vec<&&ItemScore> =
                group.iter().filter(|s| s.unmeasured.is_none()).collect();
            let mean_score = if measured.is_empty() {
                0.0
            } else {
                measured.iter().map(|s| s.score).sum::<f64>() / measured.len() as f64
            };
            let passed = measured.iter().filter(|s| s.passed).count();
            let (low, high) = wilson(passed, measured.len(), 1.96);
            let gen_times: Vec<f64> = measured.iter().filter_map(|s| s.gen_ms).collect();
            KindSummary {
                track,
                kind,
                items: group.len(),
                measured: measured.len(),
                passed,
                timed_out: group
                    .iter()
                    .filter(|s| s.unmeasured.is_some() && s.failure.is_some())
                    .count(),
                no_verdict: group
                    .iter()
                    .filter(|s| s.unmeasured.is_some() && s.failure.is_none())
                    .count(),
                mean_score,
                pass_rate: if measured.is_empty() {
                    0.0
                } else {
                    passed as f64 / measured.len() as f64
                },
                pass_low: low,
                pass_high: high,
                median_gen_ms: median(&gen_times),
                good_enough: !measured.is_empty() && mean_score >= good_enough(track),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        track_order(a.track)
            .cmp(&track_order(b.track))
            .then(a.kind.cmp(&b.kind))
    });
    out
}

fn pct(n: f64) -> String {
    format!("{}%", js_round(n * 100.0) as i64)
}

pub fn scorecard_markdown(card: &Scorecard) -> String {
    let mut lines: Vec<String> = vec![
        format!("# Real-work scorecard: `{}`", card.model),
        String::new(),
        format!("Run {} against {}.", card.when, card.base),
        String::new(),
    ];
    if let Some(c) = &card.config {
        lines.push(format!(
            "Config `{}`: judge `{}`, temperature {}, timeout {}s, concurrency {}, {}, {} items.",
            c.hash,
            c.judge_model.as_deref().unwrap_or("none"),
            number(c.temperature),
            number(c.timeout_secs),
            c.concurrency,
            match c.sample {
                None => "full corpus".to_string(),
                Some(n) => format!("sample {n} per kind"),
            },
            c.items
        ));
        lines.push(String::new());
    }
    let total = card.scores.len();
    let timed_out = card
        .scores
        .iter()
        .filter(|s| s.unmeasured.is_some() && s.failure.is_some())
        .count();
    if total > 0 {
        lines.push(format!(
            "Timed out: {timed_out} of {total} ({}). A timeout is not measured, so it is out of the scores below.",
            pct(timed_out as f64 / total as f64)
        ));
        lines.push(String::new());
    }
    lines.push(
        "The pass rate and mean score below count gating criteria only. Advisory criteria (style, length, frontier compare) are in the Criteria table and never gate a score.".to_string(),
    );
    lines.push(String::new());
    lines.push(
        "| Track | Kind | Items | Measured | Passed | Pass rate (95% CI) | Mean score | Timed out | No verdict | Median gen | Good enough? |".to_string(),
    );
    lines.push("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |".to_string());
    for s in &card.summary {
        let mean = if s.measured > 0 {
            pct(s.mean_score)
        } else {
            "not measured".to_string()
        };
        let verdict = if s.measured > 0 {
            if s.good_enough {
                "yes"
            } else {
                "no"
            }
        } else {
            "unknown"
        };
        let rate = if s.measured > 0 {
            format!(
                "{} [{}–{}]",
                pct(s.pass_rate),
                pct(s.pass_low),
                pct(s.pass_high)
            )
        } else {
            "n/a".to_string()
        };
        let gen = match s.median_gen_ms {
            None => "-".to_string(),
            Some(ms) => format!("{:.1}s", ms / 1000.0),
        };
        lines.push(format!(
            "| {} | {} | {} | {} | {} | {rate} | {mean} | {} | {} | {gen} | {verdict} |",
            s.track.as_str(),
            s.kind,
            s.items,
            s.measured,
            s.passed,
            s.timed_out,
            s.no_verdict
        ));
    }

    let criteria = card
        .criteria
        .clone()
        .unwrap_or_else(|| criteria_summary(&card.scores));
    if !criteria.is_empty() {
        lines.push(String::new());
        lines.push("## Criteria".to_string());
        lines.push(String::new());
        lines.push(
            "Each criterion's pass rate across measured items. Advisory criteria do not gate."
                .to_string(),
        );
        lines.push(String::new());
        lines.push("| Criterion | Role | Pass | Fail | Pass rate |".to_string());
        lines.push("| --- | --- | --- | --- | --- |".to_string());
        for c in &criteria {
            let n = c.pass + c.fail;
            lines.push(format!(
                "| {} | {} | {} | {} | {} |",
                c.criterion,
                if c.advisory { "advisory" } else { "gating" },
                c.pass,
                c.fail,
                if n > 0 {
                    pct(c.pass as f64 / n as f64)
                } else {
                    "n/a".to_string()
                }
            ));
        }
    }

    lines.push(String::new());
    lines.push("## Item detail".to_string());
    lines.push(String::new());
    for s in &card.scores {
        lines.push(if s.unmeasured.is_some() {
            format!(
                "### {} ({}/{}): not measured",
                s.id,
                s.track.as_str(),
                s.kind
            )
        } else {
            format!(
                "### {} ({}/{}): {}, {}",
                s.id,
                s.track.as_str(),
                s.kind,
                pct(s.score),
                if s.passed { "pass" } else { "fail" }
            )
        });
        if let Some(failure) = &s.failure {
            lines.push(format!("- failure: {failure}"));
        }
        for r in &s.results {
            let mark = if r.skipped.is_some() {
                "skipped".to_string()
            } else {
                format!(
                    "{}{}",
                    if r.passed { "pass" } else { "fail" },
                    if r.advisory.unwrap_or(false) {
                        " (advisory)"
                    } else {
                        ""
                    }
                )
            };
            lines.push(format!("- {mark}: {}: {}", r.check, r.note));
        }
        lines.push(String::new());
    }
    lines.join("\n")
}

fn number(n: f64) -> String {
    format!("{n}")
}

pub fn report_name(when: &str, model: &str) -> String {
    format!("{}-{}", iso_date(when), safe_model(model))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wilson_at_the_edges() {
        assert_eq!(wilson(0, 0, 1.96), (0.0, 0.0));
        let (low, high) = wilson(5, 5, 1.96);
        assert!(low > 0.0 && high <= 1.0);
    }

    #[test]
    fn median_of_even_and_odd() {
        assert_eq!(median(&[1.0, 3.0, 2.0]), Some(2.0));
        assert_eq!(median(&[1.0, 2.0, 3.0, 4.0]), Some(2.5));
        assert_eq!(median(&[]), None);
    }
}
