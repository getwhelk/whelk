use whelk_core::metrics::ModelMetrics;
use whelk_core::projection::TimedEvent;

use crate::store::{Store, StoreError};

pub struct Usage {
    pub rows: Vec<ModelMetrics>,
    pub estimated_usd: Option<f64>,
    pub prices_checked: Vec<u32>,
}

impl Usage {
    pub fn total_tokens(&self) -> i64 {
        self.rows
            .iter()
            .fold(0i64, |sum, row| sum.saturating_add(row.total_tokens))
    }

    pub fn turns(&self) -> u32 {
        self.rows
            .iter()
            .fold(0u32, |sum, row| sum.saturating_add(row.turns))
    }
}

pub fn summarize(store: &Store) -> Result<Option<Usage>, StoreError> {
    let mut events: Vec<TimedEvent> = Vec::new();
    for conversation in store.conversations()? {
        for event in store.events(&conversation.id)? {
            events.push(TimedEvent {
                timestamp_ms: Some(event.timestamp),
                event_json: event.payload,
            });
        }
    }
    let Some(rows) = whelk_core::metrics::fold_metrics(events) else {
        return Ok(None);
    };
    Ok(Some(Usage {
        estimated_usd: estimate(&rows),
        prices_checked: whelk_core::pricing::prices_last_checked(),
        rows,
    }))
}

fn estimate(rows: &[ModelMetrics]) -> Option<f64> {
    let mut total = 0.0;
    let mut priced = false;
    for row in rows {
        if let Some(usd) = whelk_core::pricing::estimated_spend_usd(
            row.model.clone(),
            row.prompt_tokens,
            row.completion_tokens,
        ) {
            total += usd;
            priced = true;
        }
    }
    priced.then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(model: &str, prompt: i64, completion: i64) -> ModelMetrics {
        ModelMetrics {
            server: None,
            model: Some(model.to_string()),
            turns: 1,
            errored_turns: 0,
            prompt_tokens: prompt,
            completion_tokens: completion,
            total_tokens: prompt + completion,
            latency_sample_count: 0,
            total_latency_ms: 0,
            ttft_sample_count: 0,
            total_ttft_ms: 0,
        }
    }

    #[test]
    fn a_record_with_no_priced_model_has_no_estimate() {
        assert_eq!(estimate(&[row("qwen3-coder", 1000, 500)]), None);
        assert_eq!(estimate(&[]), None);
    }

    #[test]
    fn priced_rows_are_summed() {
        let one = estimate(&[row("claude-sonnet-4", 1_000_000, 0)]).expect("priced");
        assert!(one > 0.0, "{one}");
        let two = estimate(&[
            row("claude-sonnet-4", 1_000_000, 0),
            row("claude-sonnet-4", 1_000_000, 0),
        ])
        .expect("priced");
        assert!((two - one * 2.0).abs() < 1e-9, "{two} vs {one}");
    }

    #[test]
    fn an_unpriced_row_does_not_erase_the_estimate() {
        let mixed = estimate(&[
            row("qwen3-coder", 5_000_000, 5_000_000),
            row("claude-sonnet-4", 1_000_000, 0),
        ])
        .expect("one row is priced");
        let alone = estimate(&[row("claude-sonnet-4", 1_000_000, 0)]).expect("priced");
        assert!((mixed - alone).abs() < 1e-9, "{mixed} vs {alone}");
    }

    #[test]
    fn the_totals_add_across_rows() {
        let usage = Usage {
            rows: vec![row("a", 10, 5), row("b", 1, 1)],
            estimated_usd: None,
            prices_checked: vec![2026, 8],
        };
        assert_eq!(usage.total_tokens(), 17);
        assert_eq!(usage.turns(), 2);

        let saturating = Usage {
            rows: vec![row("a", i64::MAX, 0), row("b", i64::MAX, 0)],
            estimated_usd: None,
            prices_checked: vec![2026, 8],
        };
        assert_eq!(saturating.total_tokens(), i64::MAX);
    }
}
