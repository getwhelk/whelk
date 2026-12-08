pub const PRICES_LAST_CHECKED: (u32, u32) = (2026, 7);

const TABLE: &[(&str, f64, f64)] = &[
    ("claude-opus", 15.0, 75.0),
    ("claude-sonnet", 3.0, 15.0),
    ("claude-haiku", 0.80, 4.0),
    ("gpt-4o-mini", 0.15, 0.60),
    ("gpt-4o", 2.50, 10.0),
    ("gpt-4.1-mini", 0.40, 1.60),
    ("gpt-4.1", 2.0, 8.0),
    ("o3", 2.0, 8.0),
    ("gemini-2.5-pro", 1.25, 10.0),
    ("gemini-2.5-flash", 0.30, 2.50),
];

#[uniffi::export]
pub fn estimated_spend_usd(
    model: Option<String>,
    prompt_tokens: i64,
    completion_tokens: i64,
) -> Option<f64> {
    let model = model?.to_lowercase();
    let (_, input, output) = TABLE.iter().find(|(name, _, _)| model.contains(name))?;
    let prompt = prompt_tokens.max(0) as f64;
    let completion = completion_tokens.max(0) as f64;
    Some(prompt / 1_000_000.0 * input + completion / 1_000_000.0 * output)
}

#[uniffi::export]
pub fn prices_last_checked() -> Vec<u32> {
    vec![PRICES_LAST_CHECKED.0, PRICES_LAST_CHECKED.1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_with_no_price_reads_as_none() {
        assert_eq!(estimated_spend_usd(None, 1000, 1000), None);
        assert_eq!(
            estimated_spend_usd(Some("qwen3-coder".into()), 1000, 1000),
            None
        );
    }

    #[test]
    fn tokens_are_priced_per_million() {
        let spend =
            estimated_spend_usd(Some("claude-opus-4".into()), 1_000_000, 1_000_000).unwrap();
        assert!((spend - 90.0).abs() < 1e-9, "{spend}");
    }

    #[test]
    fn the_match_is_case_insensitive_and_by_substring() {
        let upper = estimated_spend_usd(Some("Claude-Sonnet-4-5".into()), 1_000_000, 0).unwrap();
        assert!((upper - 3.0).abs() < 1e-9, "{upper}");
    }

    #[test]
    fn pricing_order_is_load_bearing() {
        let mini = estimated_spend_usd(Some("gpt-4o-mini".into()), 1_000_000, 0).unwrap();
        let large = estimated_spend_usd(Some("gpt-4o".into()), 1_000_000, 0).unwrap();
        assert!((mini - 0.15).abs() < 1e-9, "{mini}");
        assert!((large - 2.50).abs() < 1e-9, "{large}");
        assert!(mini < large);

        let mini41 = estimated_spend_usd(Some("gpt-4.1-mini".into()), 1_000_000, 0).unwrap();
        let large41 = estimated_spend_usd(Some("gpt-4.1".into()), 1_000_000, 0).unwrap();
        assert!(mini41 < large41);
    }

    #[test]
    fn a_known_model_with_no_tokens_costs_nothing() {
        assert_eq!(estimated_spend_usd(Some("gpt-4o".into()), 0, 0), Some(0.0));
    }

    #[test]
    fn a_count_beyond_u32_is_still_priced() {
        let huge = 9_999_999_999_i64;
        let spend = estimated_spend_usd(Some("gpt-4o".into()), huge, 0).unwrap();
        assert!((spend - 24_999.9999975).abs() < 1e-6, "{spend}");
    }

    #[test]
    fn a_negative_count_contributes_nothing() {
        assert_eq!(estimated_spend_usd(Some("gpt-4o".into()), -5, 0), Some(0.0));
    }

    #[test]
    fn the_checked_date_is_when_the_table_was_written() {
        assert_eq!(prices_last_checked(), vec![2026, 7]);
    }
}
