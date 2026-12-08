use crate::event::{ErrorReason, Role, SessionError};
use crate::retry;
use crate::routing::{automatic_server, automatic_server_order, route_tier, RosterRow, RouteTier};

const MESSAGE_CLIP: usize = 1_200;
const RECAP_BUDGET: usize = 6_000;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RouteOffers {
    pub retry_at: Option<i64>,
    pub continue_on: Option<String>,
    pub continue_is_cloud: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ModelGap {
    pub notice: String,
}

#[uniffi::export]
pub fn model_gap_from_app(app_json: &str) -> Option<ModelGap> {
    let value: serde_json::Value = serde_json::from_str(app_json).ok()?;
    let notice = value.get("model_gap")?.as_str()?.trim().to_string();
    (!notice.is_empty()).then_some(ModelGap { notice })
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RecapTurn {
    pub role: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RouteContinuation {
    pub system_prompt: String,
    pub prompt_index: u32,
    pub supersedes: Option<u32>,
}

pub fn route_cannot_answer(reason: ErrorReason) -> bool {
    matches!(
        reason,
        ErrorReason::ServerUnreachable
            | ErrorReason::ConnectionDropped
            | ErrorReason::ModelSlowToRespond
            | ErrorReason::NoNetworkPath
            | ErrorReason::ServerErrorStatus
            | ErrorReason::ServerSaid
            | ErrorReason::RateLimited
            | ErrorReason::RateLimitedUntil
            | ErrorReason::UpstreamRetrying
            | ErrorReason::TurnNeverStarted
            | ErrorReason::OnDeviceUnavailable
            | ErrorReason::OnDeviceInterrupted
            | ErrorReason::OnDeviceNotDownloaded
            | ErrorReason::OnDeviceTooLong
            | ErrorReason::NoServer
            | ErrorReason::ServerFailedUnclassified
            | ErrorReason::CloudFailedUnclassified
            | ErrorReason::CloudModelReportedError
    )
}

#[uniffi::export]
pub fn route_offers(
    reason: Option<String>,
    retry_after: Option<i64>,
    now_seconds: i64,
    rows: Vec<RosterRow>,
    failed: Option<String>,
) -> Option<RouteOffers> {
    offers(
        serde_json::from_value(serde_json::Value::String(reason?)).ok()?,
        retry_after,
        now_seconds,
        rows,
        failed,
    )
}

pub fn offers_for(
    error: &SessionError,
    now_seconds: i64,
    rows: Vec<RosterRow>,
    failed: Option<String>,
) -> Option<RouteOffers> {
    offers(
        error.message_key?,
        error.retry_after,
        now_seconds,
        rows,
        failed,
    )
}

fn offers(
    reason: ErrorReason,
    retry_after: Option<i64>,
    now_seconds: i64,
    rows: Vec<RosterRow>,
    failed: Option<String>,
) -> Option<RouteOffers> {
    if !route_cannot_answer(reason) {
        return None;
    }
    let failed = failed.or_else(|| automatic_server(rows.clone()));
    let continue_on = automatic_server_order(rows.clone())
        .into_iter()
        .find(|id| Some(id) != failed.as_ref());
    let continue_is_cloud = continue_on.as_ref().is_some_and(|id| {
        rows.iter()
            .find(|row| row.id == *id)
            .and_then(|row| route_tier(row.kind.clone()))
            == Some(RouteTier::Cloud)
    });
    Some(RouteOffers {
        retry_at: retry_after.filter(|at| *at > now_seconds),
        continue_on,
        continue_is_cloud,
    })
}

#[uniffi::export]
pub fn route_continuation(
    messages: Vec<RecapTurn>,
    from_route: String,
    system_prompt: Option<String>,
) -> Option<RouteContinuation> {
    let roles: Vec<Role> = messages
        .iter()
        .map(|turn| Role::from_wire(&turn.role).unwrap_or(Role::Unknown))
        .collect();
    let plan = retry::plan(&roles)?;
    let prompt_index = plan.keep - 1;
    let earlier: Vec<(Role, &str)> = roles[..prompt_index as usize]
        .iter()
        .zip(&messages)
        .filter(|(role, turn)| {
            matches!(role, Role::User | Role::Assistant) && !turn.text.trim().is_empty()
        })
        .map(|(role, turn)| (*role, turn.text.trim()))
        .collect();
    let recap = recap(&earlier, &from_route);
    let system_prompt = [system_prompt.unwrap_or_default(), recap]
        .into_iter()
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    Some(RouteContinuation {
        system_prompt,
        prompt_index,
        supersedes: plan.supersedes,
    })
}

fn recap(earlier: &[(Role, &str)], from_route: &str) -> String {
    if earlier.is_empty() {
        return String::new();
    }
    let mut kept: Vec<String> = Vec::new();
    let mut used = 0;
    for (role, text) in earlier.iter().rev() {
        let speaker = if *role == Role::User {
            "Person"
        } else {
            "Assistant"
        };
        let line = format!("{speaker}: {}", clip(text));
        if used + line.len() > RECAP_BUDGET && !kept.is_empty() {
            break;
        }
        used += line.len();
        kept.push(line);
    }
    kept.reverse();
    let left_out = earlier.len() - kept.len();
    let mut recap = format!(
        "This conversation moved here from {from_route}, which could not answer. \
         The recap below comes from the record. Answer the person's last message."
    );
    if left_out > 0 {
        recap.push_str(&format!(
            "\n\n({left_out} earlier messages are left out of the recap.)"
        ));
    }
    recap.push_str("\n\n");
    recap.push_str(&kept.join("\n\n"));
    recap
}

fn clip(text: &str) -> String {
    if text.chars().count() <= MESSAGE_CLIP {
        return text.to_string();
    }
    let head: String = text.chars().take(MESSAGE_CLIP).collect();
    format!("{}…", head.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, kind: &str) -> RosterRow {
        let (id, kind) = (id.into(), kind.into());
        RosterRow { id, kind }
    }

    fn turn(role: &str, text: &str) -> RecapTurn {
        let (role, text) = (role.into(), text.into());
        RecapTurn { role, text }
    }

    fn roster() -> Vec<RosterRow> {
        vec![
            row("cloud", "anthropic"),
            row("runtime", "openai_compat"),
            row("hub", "whelk_daemon"),
        ]
    }

    #[test]
    fn a_route_failure_offers_the_next_route_in_local_first_order() {
        let offers = route_offers(
            Some("server_unreachable".into()),
            None,
            100,
            roster(),
            Some("hub".into()),
        )
        .unwrap();
        assert_eq!(offers.continue_on.as_deref(), Some("runtime"));
        assert!(!offers.continue_is_cloud);
        assert_eq!(offers.retry_at, None);
        let unpinned = route_offers(Some("server_unreachable".into()), None, 0, roster(), None);
        assert_eq!(unpinned.unwrap().continue_on.as_deref(), Some("runtime"));
    }

    #[test]
    fn the_cloud_is_offered_only_when_the_person_added_it_and_says_so() {
        let offers = route_offers(
            Some("rate_limited".into()),
            None,
            0,
            vec![row("runtime", "openai_compat"), row("cloud", "anthropic")],
            Some("runtime".into()),
        )
        .unwrap();
        assert_eq!(offers.continue_on.as_deref(), Some("cloud"));
        assert!(offers.continue_is_cloud);

        let alone = route_offers(
            Some("rate_limited".into()),
            None,
            0,
            vec![row("runtime", "openai_compat")],
            Some("runtime".into()),
        )
        .unwrap();
        assert_eq!(alone.continue_on, None);
    }

    #[test]
    fn retry_later_carries_only_a_time_the_route_reported_in_the_future() {
        let ahead = route_offers(
            Some("rate_limited_until".into()),
            Some(500),
            100,
            roster(),
            None,
        );
        assert_eq!(ahead.unwrap().retry_at, Some(500));
        let past = route_offers(
            Some("rate_limited_until".into()),
            Some(50),
            100,
            roster(),
            None,
        );
        assert_eq!(past.unwrap().retry_at, None);
    }

    #[test]
    fn a_failure_the_route_cannot_fix_offers_nothing() {
        for reason in [
            "api_key_rejected",
            "invalid_base_url",
            "agent_refused",
            "bogus",
        ] {
            assert_eq!(
                route_offers(Some(reason.into()), None, 0, roster(), None),
                None,
                "{reason}"
            );
        }
        assert_eq!(route_offers(None, None, 0, roster(), None), None);
    }

    #[test]
    fn continuing_resends_the_last_prompt_with_a_recap_and_no_new_user_turn() {
        let messages = vec![
            turn("user", "Plan a trip to Lisbon."),
            turn("assistant", "Three days: Alfama, Belém, Sintra."),
            turn("user", "Add a day in Porto."),
            turn("assistant", ""),
        ];
        let next = route_continuation(messages, "Studio".into(), Some("Be brief.".into())).unwrap();
        assert_eq!(next.prompt_index, 2);
        assert_eq!(next.supersedes, Some(3));
        assert!(next.system_prompt.starts_with("Be brief.\n\n"));
        assert!(next.system_prompt.contains("moved here from Studio"));
        assert!(next
            .system_prompt
            .contains("Person: Plan a trip to Lisbon."));
        assert!(next.system_prompt.contains("Assistant: Three days"));
        assert!(!next.system_prompt.contains("Add a day in Porto."));
    }

    #[test]
    fn a_first_turn_has_no_recap() {
        let next = route_continuation(vec![turn("user", "Hi")], "Studio".into(), None).unwrap();
        assert_eq!(next.system_prompt, "");
        assert_eq!(next.prompt_index, 0);
        assert_eq!(next.supersedes, None);
    }

    #[test]
    fn a_long_record_keeps_the_newest_messages_and_counts_the_rest() {
        let long = "x".repeat(5_000);
        let mut messages: Vec<RecapTurn> = (0..10)
            .flat_map(|_| [turn("user", &long), turn("assistant", &long)])
            .collect();
        messages.push(turn("user", "Last."));
        let next = route_continuation(messages, "Studio".into(), None).unwrap();
        assert!(next.system_prompt.len() < RECAP_BUDGET + 600);
        assert!(next.system_prompt.contains("earlier messages are left out"));
        assert!(next.system_prompt.contains('…'));
    }

    #[test]
    fn a_model_gap_in_the_app_handshake_becomes_a_notice() {
        let body = r#"{"name":"whelk-hub","protocol":1,"model_gap":"no model is certified for this tier. Name a model in WHELK_MODEL_HOST_MODEL."}"#;
        let gap = model_gap_from_app(body).expect("a model gap");
        assert!(gap.notice.contains("no model is certified"));
        assert_eq!(model_gap_from_app(r#"{"protocol":1}"#), None);
        assert_eq!(model_gap_from_app(r#"{"model_gap":""}"#), None);
        assert_eq!(model_gap_from_app("not json"), None);
    }
}
