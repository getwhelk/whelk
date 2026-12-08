use std::collections::HashMap;

use crate::corpus::scorecard::Scorecard;
use crate::corpus::types::ItemScore;
use crate::util::pct;

pub struct KindCompare {
    pub kind: String,
    pub n: usize,
    pub a_mean: f64,
    pub b_mean: f64,
    pub a_pass: usize,
    pub b_pass: usize,
}

pub struct CriterionCompare {
    pub criterion: String,
    pub advisory: bool,
    pub n: usize,
    pub a_pass: usize,
    pub b_pass: usize,
}

pub struct CompareReport {
    pub a: String,
    pub b: String,
    pub judge_a: Option<String>,
    pub judge_b: Option<String>,
    pub judge_match: bool,
    pub corpus_match: bool,
    pub prompts_match: bool,
    pub both_measured: usize,
    pub only_a: usize,
    pub only_b: usize,
    pub overall: (usize, f64, f64),
    pub per_kind: Vec<KindCompare>,
    pub per_criterion: Vec<CriterionCompare>,
}

fn measured(card: &Scorecard) -> (Vec<String>, HashMap<String, &ItemScore>) {
    let mut order = Vec::new();
    let mut map = HashMap::new();
    for s in &card.scores {
        if s.unmeasured.is_none() {
            order.push(s.id.clone());
            map.insert(s.id.clone(), s);
        }
    }
    (order, map)
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

pub fn compare_cards(a: &Scorecard, b: &Scorecard) -> CompareReport {
    let (a_order, am) = measured(a);
    let (_b_order, bm) = measured(b);
    let both: Vec<String> = a_order
        .iter()
        .filter(|id| bm.contains_key(*id))
        .cloned()
        .collect();
    let both_set: std::collections::HashSet<&String> = both.iter().collect();

    let mut kind_order: Vec<String> = Vec::new();
    let mut by_kind: HashMap<String, (Vec<&ItemScore>, Vec<&ItemScore>)> = HashMap::new();
    for id in &both {
        let ai = am[id];
        by_kind.entry(ai.kind.clone()).or_insert_with(|| {
            kind_order.push(ai.kind.clone());
            (Vec::new(), Vec::new())
        });
        let slot = by_kind.get_mut(&ai.kind).unwrap();
        slot.0.push(ai);
        slot.1.push(bm[id]);
    }
    let mut per_kind: Vec<KindCompare> = kind_order
        .iter()
        .map(|kind| {
            let (ga, gb) = &by_kind[kind];
            KindCompare {
                kind: kind.clone(),
                n: ga.len(),
                a_mean: mean(&ga.iter().map(|s| s.score).collect::<Vec<_>>()),
                b_mean: mean(&gb.iter().map(|s| s.score).collect::<Vec<_>>()),
                a_pass: ga.iter().filter(|s| s.passed).count(),
                b_pass: gb.iter().filter(|s| s.passed).count(),
            }
        })
        .collect();
    per_kind.sort_by(|x, y| x.kind.cmp(&y.kind));

    let mut crit_order: Vec<String> = Vec::new();
    let mut crit: HashMap<String, (bool, usize, usize, usize)> = HashMap::new();
    let tally = |item: &ItemScore,
                 side: char,
                 crit: &mut HashMap<String, (bool, usize, usize, usize)>,
                 order: &mut Vec<String>| {
        for r in &item.results {
            if r.skipped.is_some() {
                continue;
            }
            let slot = crit.entry(r.check.clone()).or_insert_with(|| {
                order.push(r.check.clone());
                (false, 0, 0, 0)
            });
            slot.0 = slot.0 || r.advisory.unwrap_or(false);
            if side == 'a' && r.passed {
                slot.2 += 1;
            }
            if side == 'b' && r.passed {
                slot.3 += 1;
            }
        }
    };
    for id in &both {
        tally(am[id], 'a', &mut crit, &mut crit_order);
        tally(bm[id], 'b', &mut crit, &mut crit_order);
    }
    for id in &both {
        for r in &am[id].results {
            if r.skipped.is_some() {
                continue;
            }
            if let Some(slot) = crit.get_mut(&r.check) {
                slot.1 += 1;
            }
        }
    }
    let mut per_criterion: Vec<CriterionCompare> = crit_order
        .iter()
        .map(|criterion| {
            let (advisory, n, a_pass, b_pass) = crit[criterion];
            CriterionCompare {
                criterion: criterion.clone(),
                advisory,
                n,
                a_pass,
                b_pass,
            }
        })
        .collect();
    per_criterion.sort_by(|x, y| {
        (x.advisory as i32)
            .cmp(&(y.advisory as i32))
            .then(x.criterion.cmp(&y.criterion))
    });

    let a_scores: Vec<f64> = both.iter().map(|id| am[id].score).collect();
    let b_scores: Vec<f64> = both.iter().map(|id| bm[id].score).collect();
    let judge_a = a.config.as_ref().and_then(|c| c.judge_model.clone());
    let judge_b = b.config.as_ref().and_then(|c| c.judge_model.clone());
    let corpus_a = a.config.as_ref().map(|c| c.corpus.clone());
    let corpus_b = b.config.as_ref().map(|c| c.corpus.clone());
    let prompts_a = a.config.as_ref().map(|c| c.prompts.clone());
    let prompts_b = b.config.as_ref().map(|c| c.prompts.clone());

    CompareReport {
        a: a.model.clone(),
        b: b.model.clone(),
        judge_match: judge_a == judge_b,
        corpus_match: corpus_a == corpus_b,
        prompts_match: prompts_a == prompts_b,
        judge_a,
        judge_b,
        both_measured: both.len(),
        only_a: am.keys().filter(|id| !both_set.contains(*id)).count(),
        only_b: bm.keys().filter(|id| !both_set.contains(*id)).count(),
        overall: (both.len(), mean(&a_scores), mean(&b_scores)),
        per_kind,
        per_criterion,
    }
}

pub fn compare_markdown(r: &CompareReport) -> String {
    let mut lines: Vec<String> = vec![
        format!("# Backend comparison: `{}` vs `{}`", r.a, r.b),
        String::new(),
        format!(
            "Scored on the {} items both backends measured. {} also measured {} that {} did not; {} measured {} that {} did not. Those are excluded, because an absolute mean over different item sets is not a comparison.",
            r.both_measured, r.a, r.only_a, r.b, r.b, r.only_b, r.a
        ),
        String::new(),
    ];
    if !r.corpus_match {
        lines.push(
            "WARNING: the two runs used different corpus fingerprints. They are not comparable. Re-run both on the same corpus.".to_string(),
        );
        lines.push(String::new());
    }
    if !r.prompts_match {
        lines.push(
            "WARNING: the two runs used different judge-prompt fingerprints. The ruler changed between them.".to_string(),
        );
        lines.push(String::new());
    }
    if !r.judge_match {
        lines.push(format!(
            "WARNING: the two runs were judged by different models (`{}` vs `{}`). The judge is the ruler, so the quality numbers below are not directly comparable. Re-judge both runs with the same model.",
            r.judge_a.as_deref().unwrap_or("none"),
            r.judge_b.as_deref().unwrap_or("none")
        ));
        lines.push(String::new());
    }
    lines.push(format!(
        "Overall mean score on the shared set (gating criteria): {} {}, {} {}.",
        r.a,
        pct(r.overall.1),
        r.b,
        pct(r.overall.2)
    ));
    lines.push(String::new());
    lines.push(format!(
        "| Kind | Shared items | {} mean | {} mean | {} passed | {} passed |",
        r.a, r.b, r.a, r.b
    ));
    lines.push("| --- | --- | --- | --- | --- | --- |".to_string());
    for k in &r.per_kind {
        lines.push(format!(
            "| {} | {} | {} | {} | {} | {} |",
            k.kind,
            k.n,
            pct(k.a_mean),
            pct(k.b_mean),
            k.a_pass,
            k.b_pass
        ));
    }
    lines.push(String::new());
    lines.push("## Per criterion (shared items)".to_string());
    lines.push(String::new());
    lines.push(format!(
        "| Criterion | Role | Items | {} pass | {} pass |",
        r.a, r.b
    ));
    lines.push("| --- | --- | --- | --- | --- |".to_string());
    for c in &r.per_criterion {
        lines.push(format!(
            "| {} | {} | {} | {} | {} |",
            c.criterion,
            if c.advisory { "advisory" } else { "gating" },
            c.n,
            c.a_pass,
            c.b_pass
        ));
    }
    lines.join("\n")
}

pub fn cli() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let (Some(a_path), Some(b_path)) = (argv.first(), argv.get(1)) else {
        eprintln!("usage: eval-corpus-compare <scorecard-a.json> <scorecard-b.json>");
        return 2;
    };
    let read = |path: &str| -> Result<Scorecard, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    };
    let a = match read(a_path) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let b = match read(b_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    println!("{}", compare_markdown(&compare_cards(&a, &b)));
    0
}
