#[uniffi::export]
pub fn spend_label(micros: u64) -> String {
    let units = micros as f64 / 1_000_000.0;
    if micros == 0 {
        "0.00".to_string()
    } else if units < 0.01 {
        format!("{units:.6}")
    } else {
        format!("{units:.2}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SpendRow {
    pub spent: String,
    pub loop_cap: Option<String>,
    pub loop_used: Option<String>,
}

#[uniffi::export]
pub fn hub_spend_row(
    spent_micros: Option<u64>,
    loop_active: bool,
    spend_cap_micros: Option<u64>,
    loop_spent_micros: Option<u64>,
) -> Option<SpendRow> {
    let spent = spend_label(spent_micros?);
    let (loop_cap, loop_used) = match (loop_active, spend_cap_micros) {
        (true, Some(cap)) => (
            Some(spend_label(cap)),
            Some(spend_label(loop_spent_micros.unwrap_or(0))),
        ),
        _ => (None, None),
    };
    Some(SpendRow {
        spent,
        loop_cap,
        loop_used,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spend_label_reads_as_the_number_somebody_typed() {
        assert_eq!(spend_label(0), "0.00");
        assert_eq!(spend_label(2_500_000), "2.50");
        assert_eq!(spend_label(1_000_000), "1.00");
        assert_eq!(spend_label(2_500), "0.002500");
        assert_eq!(spend_label(1), "0.000001");
        assert!(!spend_label(2_500_000).contains('$'));
    }

    #[test]
    fn a_hub_that_did_not_say_gets_no_row() {
        assert_eq!(hub_spend_row(None, false, None, None), None);
        let row = hub_spend_row(Some(0), false, None, None).expect("zero is a total");
        assert_eq!(row.spent, "0.00");
        assert_eq!(row.loop_cap, None);
    }

    #[test]
    fn an_armed_loop_carries_its_ceiling_and_its_use() {
        let row =
            hub_spend_row(Some(3_000_000), true, Some(5_000_000), Some(1_500_000)).expect("a row");
        assert_eq!(row.spent, "3.00");
        assert_eq!(row.loop_cap.as_deref(), Some("5.00"));
        assert_eq!(row.loop_used.as_deref(), Some("1.50"));
    }

    #[test]
    fn a_cap_of_zero_is_still_a_cap() {
        let row = hub_spend_row(Some(0), true, Some(0), None).expect("a row");
        assert_eq!(row.loop_cap.as_deref(), Some("0.00"));
        assert_eq!(row.loop_used.as_deref(), Some("0.00"));
    }

    #[test]
    fn an_active_loop_with_no_cap_reports_no_ceiling() {
        let row = hub_spend_row(Some(2_000_000), true, None, None).expect("a row");
        assert_eq!(row.spent, "2.00");
        assert_eq!(row.loop_cap, None);
        assert_eq!(row.loop_used, None);
    }

    #[test]
    fn a_stopped_loop_reports_only_the_session_total() {
        let row = hub_spend_row(Some(4_000_000), false, Some(9_000_000), Some(1)).expect("a row");
        assert_eq!(row.spent, "4.00");
        assert_eq!(row.loop_cap, None);
        assert_eq!(row.loop_used, None);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PricedConnector {
    pub id: String,
    pub display_name: String,
    pub cost_micros: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArmExposure {
    pub paid_connectors: u32,
    pub worst_call_micros: u64,
    pub capped_to_nothing: bool,
}

pub fn arm_exposure(
    connectors: Vec<PricedConnector>,
    enabled: Vec<String>,
    cap_micros: u64,
) -> ArmExposure {
    let priced: Vec<u64> = connectors
        .into_iter()
        .filter(|connector| enabled.contains(&connector.id))
        .filter_map(|connector| connector.cost_micros)
        .filter(|cost| *cost > 0)
        .collect();
    ArmExposure {
        paid_connectors: priced.len() as u32,
        worst_call_micros: priced.iter().copied().max().unwrap_or(0),
        capped_to_nothing: cap_micros == 0,
    }
}

#[uniffi::export(name = "arm_exposure")]
pub fn arm_exposure_ffi(
    connectors: Vec<PricedConnector>,
    enabled: Vec<String>,
    cap_micros: u64,
) -> ArmExposure {
    arm_exposure(connectors, enabled, cap_micros)
}

/// The cost a council runs up before it runs (WHK-608). A council answers the
/// prompt on every seat, so it spends and sends a multiple of one turn. The
/// client shows this before the person starts the council, never after.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CouncilCost {
    /// The number of seats the prompt fans to.
    pub seats: u32,
    /// How many of those seats are cloud, so the prompt leaves the perimeter
    /// that many times.
    pub cloud_seats: u32,
    /// Model calls the council makes against one plain turn. Stage 1 is one per
    /// seat; review adds one per seat; the chairman adds one.
    pub call_multiplier: u32,
}

/// Roll up a council's spend and egress multiple. `cloud_seats` is clamped to
/// the seat count, so a bad caller cannot report more cloud hops than seats.
pub fn council_cost(seats: u32, cloud_seats: u32, review: bool, chairman: bool) -> CouncilCost {
    let review_calls = if review { seats } else { 0 };
    let chairman_calls = u32::from(chairman);
    CouncilCost {
        seats,
        cloud_seats: cloud_seats.min(seats),
        call_multiplier: seats
            .saturating_add(review_calls)
            .saturating_add(chairman_calls),
    }
}

#[uniffi::export(name = "council_cost")]
pub fn council_cost_ffi(seats: u32, cloud_seats: u32, review: bool, chairman: bool) -> CouncilCost {
    council_cost(seats, cloud_seats, review, chairman)
}

#[cfg(test)]
mod arm_exposure_tests {
    use super::*;

    fn connector(id: &str, cost: Option<u64>) -> PricedConnector {
        PricedConnector {
            id: id.to_string(),
            display_name: id.to_string(),
            cost_micros: cost,
        }
    }

    #[test]
    fn a_connector_that_declares_no_price_is_not_paid() {
        let exposure = arm_exposure(
            vec![connector("local_files", None)],
            vec!["local_files".to_string()],
            0,
        );

        assert_eq!(exposure.paid_connectors, 0);
        assert_eq!(exposure.worst_call_micros, 0);
    }

    #[test]
    fn a_declared_price_of_free_is_not_paid_either() {
        let exposure = arm_exposure(
            vec![connector("free_thing", Some(0))],
            vec!["free_thing".to_string()],
            0,
        );

        assert_eq!(exposure.paid_connectors, 0);
    }

    #[test]
    fn a_connector_that_is_off_cannot_bill_whatever_it_declares() {
        let exposure = arm_exposure(vec![connector("metered", Some(5_000))], Vec::new(), 0);

        assert_eq!(exposure.paid_connectors, 0);
    }

    #[test]
    fn the_worst_single_call_is_reported_rather_than_a_total() {
        let exposure = arm_exposure(
            vec![
                connector("cheap", Some(100)),
                connector("dear", Some(9_000)),
                connector("free", None),
            ],
            vec!["cheap".to_string(), "dear".to_string(), "free".to_string()],
            1_000_000,
        );

        assert_eq!(exposure.paid_connectors, 2);
        assert_eq!(exposure.worst_call_micros, 9_000);
        assert!(!exposure.capped_to_nothing);
    }

    #[test]
    fn the_default_cap_forbids_every_paid_call_and_says_so() {
        let exposure = arm_exposure(
            vec![connector("metered", Some(5_000))],
            vec!["metered".to_string()],
            0,
        );

        assert_eq!(exposure.paid_connectors, 1);
        assert!(
            exposure.capped_to_nothing,
            "a disclosure that warned without saying the cap is zero would read as a bill coming"
        );
    }

    #[test]
    fn a_bare_council_spends_once_per_seat() {
        let cost = council_cost(3, 1, false, false);
        assert_eq!(cost.seats, 3);
        assert_eq!(cost.cloud_seats, 1);
        assert_eq!(cost.call_multiplier, 3);
    }

    #[test]
    fn review_and_a_chairman_each_add_calls() {
        // Three seats, review on (3 more), a chairman (1 more): 7 calls.
        let cost = council_cost(3, 0, true, true);
        assert_eq!(cost.call_multiplier, 7);
    }

    #[test]
    fn the_cloud_count_cannot_exceed_the_seats() {
        let cost = council_cost(2, 9, false, false);
        assert_eq!(cost.cloud_seats, 2);
    }
}
