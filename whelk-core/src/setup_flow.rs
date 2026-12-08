use crate::server_kind::{KIND_ANTHROPIC, KIND_OPENAI_COMPAT, KIND_WHELK_HUB};

pub const LOCAL_HUB_PORT: u16 = 41235;
const THIS_MACHINE_ADDRESS: &str = "http://127.0.0.1:41235";
const ANTHROPIC_ADDRESS: &str = "https://api.anthropic.com";

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SetupStep {
    Welcome,
    Answer,
    Review,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SetupHub {
    OnDevice,
    ProviderDirect,
    ThisMachine,
    Discovered,
    Manual,
    CloudKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SetupHubSummary {
    OnDevice,
    Cloud,
    Direct,
    ThisMachine,
    Address,
}

const STEP_ORDER: [SetupStep; 3] = [SetupStep::Welcome, SetupStep::Answer, SetupStep::Review];

fn step_index(step: SetupStep) -> usize {
    STEP_ORDER.iter().position(|&s| s == step).unwrap_or(0)
}

#[uniffi::export]
pub fn setup_step_count() -> u32 {
    STEP_ORDER.len() as u32
}

#[uniffi::export]
pub fn setup_step_number(step: SetupStep) -> u32 {
    step_index(step) as u32 + 1
}

#[uniffi::export]
pub fn setup_step_is_first(step: SetupStep) -> bool {
    step == SetupStep::Welcome
}

#[uniffi::export]
pub fn setup_step_is_last(step: SetupStep) -> bool {
    step == SetupStep::Review
}

#[uniffi::export]
pub fn setup_step_advance(step: SetupStep) -> SetupStep {
    let next = step_index(step) + 1;
    STEP_ORDER[next.min(STEP_ORDER.len() - 1)]
}

#[uniffi::export]
pub fn setup_step_retreat(step: SetupStep) -> SetupStep {
    let here = step_index(step);
    STEP_ORDER[here.saturating_sub(1)]
}

#[uniffi::export]
pub fn setup_step_from_number(number: u32) -> SetupStep {
    let index = (number.max(1) as usize - 1).min(STEP_ORDER.len() - 1);
    STEP_ORDER[index]
}

#[uniffi::export]
pub fn setup_hub_needs_address(hub: SetupHub) -> bool {
    matches!(
        hub,
        SetupHub::ProviderDirect | SetupHub::Discovered | SetupHub::Manual
    )
}

#[uniffi::export]
pub fn setup_hub_server_kind(hub: SetupHub) -> Option<String> {
    match hub {
        SetupHub::OnDevice => None,
        SetupHub::ProviderDirect => Some(KIND_OPENAI_COMPAT.to_string()),
        SetupHub::CloudKey => Some(KIND_ANTHROPIC.to_string()),
        SetupHub::ThisMachine | SetupHub::Discovered | SetupHub::Manual => {
            Some(KIND_WHELK_HUB.to_string())
        }
    }
}

#[uniffi::export]
pub fn setup_hub_takes_credential(hub: SetupHub) -> bool {
    setup_hub_server_kind(hub).is_some()
}

#[uniffi::export]
pub fn setup_hub_fixed_address(hub: SetupHub) -> Option<String> {
    match hub {
        SetupHub::ThisMachine => Some(THIS_MACHINE_ADDRESS.to_string()),
        SetupHub::CloudKey => Some(ANTHROPIC_ADDRESS.to_string()),
        _ => None,
    }
}

#[uniffi::export]
pub fn setup_hub_summary(hub: SetupHub) -> SetupHubSummary {
    match hub {
        SetupHub::OnDevice => SetupHubSummary::OnDevice,
        SetupHub::CloudKey => SetupHubSummary::Cloud,
        SetupHub::ProviderDirect => SetupHubSummary::Direct,
        SetupHub::ThisMachine => SetupHubSummary::ThisMachine,
        SetupHub::Discovered | SetupHub::Manual => SetupHubSummary::Address,
    }
}

#[uniffi::export]
pub fn setup_hub_fallbacks(on_device_available: bool) -> Vec<SetupHub> {
    if on_device_available {
        vec![
            SetupHub::ProviderDirect,
            SetupHub::OnDevice,
            SetupHub::CloudKey,
        ]
    } else {
        vec![SetupHub::ProviderDirect, SetupHub::CloudKey]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_run_welcome_answer_review() {
        assert_eq!(setup_step_count(), 3);
        assert_eq!(setup_step_number(SetupStep::Welcome), 1);
        assert_eq!(setup_step_number(SetupStep::Answer), 2);
        assert_eq!(setup_step_number(SetupStep::Review), 3);
    }

    #[test]
    fn the_first_step_is_welcome_and_the_last_is_review() {
        assert!(setup_step_is_first(SetupStep::Welcome));
        assert!(!setup_step_is_first(SetupStep::Answer));
        assert!(setup_step_is_last(SetupStep::Review));
        assert!(!setup_step_is_last(SetupStep::Answer));
    }

    #[test]
    fn advance_stops_at_review_and_retreat_stops_at_welcome() {
        assert_eq!(setup_step_advance(SetupStep::Welcome), SetupStep::Answer);
        assert_eq!(setup_step_advance(SetupStep::Answer), SetupStep::Review);
        assert_eq!(setup_step_advance(SetupStep::Review), SetupStep::Review);
        assert_eq!(setup_step_retreat(SetupStep::Review), SetupStep::Answer);
        assert_eq!(setup_step_retreat(SetupStep::Answer), SetupStep::Welcome);
        assert_eq!(setup_step_retreat(SetupStep::Welcome), SetupStep::Welcome);
    }

    #[test]
    fn a_step_number_clamps_into_the_order() {
        assert_eq!(setup_step_from_number(0), SetupStep::Welcome);
        assert_eq!(setup_step_from_number(1), SetupStep::Welcome);
        assert_eq!(setup_step_from_number(2), SetupStep::Answer);
        assert_eq!(setup_step_from_number(3), SetupStep::Review);
        assert_eq!(setup_step_from_number(9), SetupStep::Review);
    }

    #[test]
    fn only_a_typed_address_hub_needs_an_address() {
        assert!(setup_hub_needs_address(SetupHub::ProviderDirect));
        assert!(setup_hub_needs_address(SetupHub::Discovered));
        assert!(setup_hub_needs_address(SetupHub::Manual));
        assert!(!setup_hub_needs_address(SetupHub::OnDevice));
        assert!(!setup_hub_needs_address(SetupHub::ThisMachine));
        assert!(!setup_hub_needs_address(SetupHub::CloudKey));
    }

    #[test]
    fn the_hub_names_the_server_kind_it_writes() {
        assert_eq!(setup_hub_server_kind(SetupHub::OnDevice), None);
        assert_eq!(
            setup_hub_server_kind(SetupHub::ProviderDirect).as_deref(),
            Some("openai_compat")
        );
        assert_eq!(
            setup_hub_server_kind(SetupHub::CloudKey).as_deref(),
            Some("anthropic")
        );
        for hub in [
            SetupHub::ThisMachine,
            SetupHub::Discovered,
            SetupHub::Manual,
        ] {
            assert_eq!(setup_hub_server_kind(hub).as_deref(), Some("whelk_daemon"));
        }
    }

    #[test]
    fn only_the_on_device_hub_takes_no_credential() {
        assert!(!setup_hub_takes_credential(SetupHub::OnDevice));
        for hub in [
            SetupHub::ProviderDirect,
            SetupHub::ThisMachine,
            SetupHub::Discovered,
            SetupHub::Manual,
            SetupHub::CloudKey,
        ] {
            assert!(setup_hub_takes_credential(hub));
        }
    }

    #[test]
    fn the_fixed_address_hubs_name_their_own_address() {
        assert_eq!(
            setup_hub_fixed_address(SetupHub::ThisMachine).as_deref(),
            Some("http://127.0.0.1:41235")
        );
        assert_eq!(
            setup_hub_fixed_address(SetupHub::CloudKey).as_deref(),
            Some("https://api.anthropic.com")
        );
        for hub in [
            SetupHub::OnDevice,
            SetupHub::ProviderDirect,
            SetupHub::Discovered,
            SetupHub::Manual,
        ] {
            assert_eq!(setup_hub_fixed_address(hub), None);
        }
    }

    #[test]
    fn the_summary_names_one_case_for_each_hub() {
        assert_eq!(
            setup_hub_summary(SetupHub::OnDevice),
            SetupHubSummary::OnDevice
        );
        assert_eq!(
            setup_hub_summary(SetupHub::CloudKey),
            SetupHubSummary::Cloud
        );
        assert_eq!(
            setup_hub_summary(SetupHub::ProviderDirect),
            SetupHubSummary::Direct
        );
        assert_eq!(
            setup_hub_summary(SetupHub::ThisMachine),
            SetupHubSummary::ThisMachine
        );
        assert_eq!(
            setup_hub_summary(SetupHub::Discovered),
            SetupHubSummary::Address
        );
        assert_eq!(
            setup_hub_summary(SetupHub::Manual),
            SetupHubSummary::Address
        );
    }

    #[test]
    fn the_fallbacks_offer_on_device_only_when_it_is_ready() {
        assert_eq!(
            setup_hub_fallbacks(true),
            vec![
                SetupHub::ProviderDirect,
                SetupHub::OnDevice,
                SetupHub::CloudKey
            ]
        );
        assert_eq!(
            setup_hub_fallbacks(false),
            vec![SetupHub::ProviderDirect, SetupHub::CloudKey]
        );
    }
}
