use serde::Serialize;

use crate::corpus::scorecard::{good_enough, Scorecard};
use crate::corpus::store::{corpus_root_default, dirs, read_json_dir};
use crate::corpus::types::Track;
use crate::util::{js_round, safe_model};

pub const DEFAULT_THRESHOLD: f64 = 0.05;

#[derive(Clone, Serialize)]
pub struct TrendPoint {
    pub when: String,
    pub mean: f64,
    pub measured: usize,
}

#[derive(Clone, Serialize)]
pub struct CapabilityTrend {
    pub track: Track,
    pub kind: String,
    pub bar: f64,
    pub points: Vec<TrendPoint>,
    #[serde(rename = "belowBar")]
    pub below_bar: bool,
    pub regressed: bool,
}

impl CapabilityTrend {
    pub fn status(&self) -> &'static str {
        match (self.below_bar, self.regressed) {
            (true, true) => "below bar, regressed",
            (true, false) => "below bar",
            (false, true) => "regressed",
            (false, false) => "ok",
        }
    }
    pub fn latest(&self) -> Option<&TrendPoint> {
        self.points.last()
    }
}

/// Build the per-capability trend from a model's scorecards. Each capability is
/// one track and kind. The points are its measured mean score over time, in the
/// order the cards ran. A capability is below bar when its latest score is under
/// the good-enough floor, and regressed when it dropped more than the threshold
/// between two runs (WHK-1551).
pub fn capability_trends(cards: &[Scorecard], threshold: f64) -> Vec<CapabilityTrend> {
    let mut sorted: Vec<&Scorecard> = cards.iter().collect();
    sorted.sort_by(|a, b| a.when.cmp(&b.when));

    let mut order: Vec<(Track, String)> = Vec::new();
    let mut series: std::collections::HashMap<(Track, String), Vec<TrendPoint>> =
        std::collections::HashMap::new();
    for card in &sorted {
        for s in &card.summary {
            if s.measured == 0 {
                continue;
            }
            let key = (s.track, s.kind.clone());
            series.entry(key.clone()).or_insert_with(|| {
                order.push(key.clone());
                Vec::new()
            });
            series.get_mut(&key).unwrap().push(TrendPoint {
                when: card.when.clone(),
                mean: s.mean_score,
                measured: s.measured,
            });
        }
    }

    let mut out: Vec<CapabilityTrend> = order
        .into_iter()
        .map(|(track, kind)| {
            let points = series.remove(&(track, kind.clone())).unwrap_or_default();
            let bar = good_enough(track);
            let below_bar = points.last().map(|p| p.mean < bar).unwrap_or(false);
            let regressed = points.len() >= 2
                && points[points.len() - 2].mean - points[points.len() - 1].mean > threshold;
            CapabilityTrend {
                track,
                kind,
                bar,
                points,
                below_bar,
                regressed,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        (a.track as usize)
            .cmp(&(b.track as usize))
            .then(a.kind.cmp(&b.kind))
    });
    out
}

fn pct(n: f64) -> String {
    format!("{}%", js_round(n * 100.0) as i64)
}

pub fn trend_report(model: &str, trends: &[CapabilityTrend]) -> String {
    let mut lines = vec![
        format!("Capability trend for {model}"),
        String::new(),
        format!(
            "{:<18} {:>5} {:>8} {:>8} {:>6}  status",
            "capability", "runs", "first", "latest", "bar"
        ),
    ];
    for t in trends {
        let first = t.points.first().map(|p| pct(p.mean)).unwrap_or_default();
        let latest = t.latest().map(|p| pct(p.mean)).unwrap_or_default();
        lines.push(format!(
            "{:<18} {:>5} {:>8} {:>8} {:>6}  {}",
            format!("{}/{}", t.track.as_str(), t.kind),
            t.points.len(),
            first,
            latest,
            pct(t.bar),
            t.status()
        ));
    }
    let flagged: Vec<&CapabilityTrend> = trends
        .iter()
        .filter(|t| t.below_bar || t.regressed)
        .collect();
    lines.push(String::new());
    if flagged.is_empty() {
        lines.push("No regression: every capability is at or above its bar and none dropped beyond the threshold.".to_string());
    } else {
        lines.push("Flagged:".to_string());
        for t in flagged {
            lines.push(format!("- {}/{}: {}", t.track.as_str(), t.kind, t.status()));
        }
        lines.push(String::new());
        lines.push(
            "A capability that crosses its bar is the signal to change a router default toward local (eval/README.md)."
                .to_string(),
        );
    }
    lines.join("\n")
}

fn arg(argv: &[String], name: &str) -> Option<String> {
    argv.iter()
        .position(|a| a == name)
        .and_then(|i| argv.get(i + 1))
        .cloned()
}

const USAGE: &str = "usage: corpus-trend --model <id> [--threshold <0..1>] [--reports <dir>]";

pub fn cli() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(model) = arg(&argv, "--model") else {
        eprintln!("{USAGE}");
        return 2;
    };
    let threshold: f64 = arg(&argv, "--threshold")
        .map(|v| v.parse().unwrap_or(f64::NAN))
        .unwrap_or(DEFAULT_THRESHOLD);
    if !threshold.is_finite() || !(0.0..=1.0).contains(&threshold) {
        eprintln!("{USAGE}");
        return 2;
    }
    let reports = match arg(&argv, "--reports") {
        Some(dir) => std::path::PathBuf::from(dir),
        None => match corpus_root_default() {
            Ok(root) => dirs(&root).reports,
            Err(message) => {
                eprintln!("{message}");
                return 78;
            }
        },
    };
    let cards: Vec<Scorecard> = read_json_dir::<Scorecard>(&reports)
        .into_iter()
        .filter(|c| c.model == model || safe_model(&c.model) == safe_model(&model))
        .collect();
    if cards.is_empty() {
        eprintln!(
            "No scorecard for {model} in {}. Run corpus-run first.",
            reports.display()
        );
        return 1;
    }
    let trends = capability_trends(&cards, threshold);
    println!("{}", trend_report(&model, &trends));
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::scorecard::KindSummary;

    fn kind(track: Track, kind: &str, mean: f64) -> KindSummary {
        KindSummary {
            track,
            kind: kind.to_string(),
            items: 1,
            measured: 1,
            passed: if mean >= 0.5 { 1 } else { 0 },
            timed_out: 0,
            no_verdict: 0,
            mean_score: mean,
            pass_rate: mean,
            pass_low: 0.0,
            pass_high: 1.0,
            median_gen_ms: None,
            good_enough: mean >= good_enough(track),
        }
    }

    fn card(when: &str, summary: Vec<KindSummary>) -> Scorecard {
        Scorecard {
            model: "m1".into(),
            base: "http://x".into(),
            when: when.to_string(),
            config: None,
            summary,
            criteria: None,
            scores: vec![],
        }
    }

    #[test]
    fn points_come_in_run_order_even_when_cards_are_unsorted() {
        let cards = vec![
            card(
                "2026-10-03T00:00:00Z",
                vec![kind(Track::Chat, "fact", 0.95)],
            ),
            card(
                "2026-10-01T00:00:00Z",
                vec![kind(Track::Chat, "fact", 0.80)],
            ),
        ];
        let trends = capability_trends(&cards, DEFAULT_THRESHOLD);
        assert_eq!(trends.len(), 1);
        let points: Vec<f64> = trends[0].points.iter().map(|p| p.mean).collect();
        assert_eq!(points, vec![0.80, 0.95]);
    }

    #[test]
    fn a_latest_below_the_bar_is_flagged() {
        let cards = vec![card(
            "2026-10-01T00:00:00Z",
            vec![kind(Track::Chat, "fact", 0.85)],
        )];
        let trends = capability_trends(&cards, DEFAULT_THRESHOLD);
        assert!(trends[0].below_bar, "chat bar is 0.9, 0.85 is below");
        assert_eq!(trends[0].status(), "below bar");
    }

    #[test]
    fn a_drop_beyond_the_threshold_is_a_regression() {
        let cards = vec![
            card(
                "2026-10-01T00:00:00Z",
                vec![kind(Track::Coding, "fix", 0.95)],
            ),
            card(
                "2026-10-02T00:00:00Z",
                vec![kind(Track::Coding, "fix", 0.85)],
            ),
        ];
        let trends = capability_trends(&cards, DEFAULT_THRESHOLD);
        assert!(trends[0].regressed, "0.95 to 0.85 is a 10-point drop");
        assert!(!trends[0].below_bar, "coding bar is 0.8, 0.85 is above");
        assert_eq!(trends[0].status(), "regressed");
    }

    #[test]
    fn a_small_dip_above_the_bar_is_not_flagged() {
        let cards = vec![
            card(
                "2026-10-01T00:00:00Z",
                vec![kind(Track::Coding, "fix", 0.90)],
            ),
            card(
                "2026-10-02T00:00:00Z",
                vec![kind(Track::Coding, "fix", 0.88)],
            ),
        ];
        let trends = capability_trends(&cards, DEFAULT_THRESHOLD);
        assert_eq!(trends[0].status(), "ok");
    }
}
