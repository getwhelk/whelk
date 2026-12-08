#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UnitSystem {
    System,
    Metric,
    Imperial,
}

pub const UNIT_SYSTEM_KEY: &str = "unit_system";

#[uniffi::export]
pub fn unit_system_wire(system: UnitSystem) -> String {
    match system {
        UnitSystem::System => "system",
        UnitSystem::Metric => "metric",
        UnitSystem::Imperial => "imperial",
    }
    .to_string()
}

#[uniffi::export]
pub fn unit_system_from_wire(stored: Option<String>) -> UnitSystem {
    match stored.as_deref().map(str::trim) {
        Some("metric") => UnitSystem::Metric,
        Some("imperial") => UnitSystem::Imperial,
        _ => UnitSystem::System,
    }
}

/// Resolve a stored choice to a concrete system, so the value that reaches the
/// server and the connectors is never `System`. A client reads the device
/// measurement system and passes `device_imperial`, then sends the result.
#[uniffi::export]
pub fn resolve_unit_system(choice: UnitSystem, device_imperial: bool) -> UnitSystem {
    match choice {
        UnitSystem::System => {
            if device_imperial {
                UnitSystem::Imperial
            } else {
                UnitSystem::Metric
            }
        }
        concrete => concrete,
    }
}

impl UnitSystem {
    pub fn is_imperial(self) -> bool {
        matches!(self, UnitSystem::Imperial)
    }

    /// The word a person reads for this system, for a system-prompt line.
    pub fn label(self) -> &'static str {
        match self {
            UnitSystem::Imperial => "imperial",
            _ => "metric",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spellings_are_stable() {
        assert_eq!(unit_system_wire(UnitSystem::System), "system");
        assert_eq!(unit_system_wire(UnitSystem::Metric), "metric");
        assert_eq!(unit_system_wire(UnitSystem::Imperial), "imperial");
    }

    #[test]
    fn an_unknown_value_follows_the_device() {
        assert_eq!(unit_system_from_wire(None), UnitSystem::System);
        assert_eq!(
            unit_system_from_wire(Some(String::new())),
            UnitSystem::System
        );
        assert_eq!(
            unit_system_from_wire(Some("furlongs".to_string())),
            UnitSystem::System
        );
        assert_eq!(
            unit_system_from_wire(Some("IMPERIAL".to_string())),
            UnitSystem::System
        );
    }

    #[test]
    fn every_choice_round_trips() {
        for choice in [UnitSystem::System, UnitSystem::Metric, UnitSystem::Imperial] {
            assert_eq!(
                unit_system_from_wire(Some(unit_system_wire(choice))),
                choice
            );
        }
    }

    #[test]
    fn resolve_uses_the_device_only_for_system() {
        assert_eq!(
            resolve_unit_system(UnitSystem::System, true),
            UnitSystem::Imperial
        );
        assert_eq!(
            resolve_unit_system(UnitSystem::System, false),
            UnitSystem::Metric
        );
        assert_eq!(
            resolve_unit_system(UnitSystem::Metric, true),
            UnitSystem::Metric
        );
        assert_eq!(
            resolve_unit_system(UnitSystem::Imperial, false),
            UnitSystem::Imperial
        );
    }

    #[test]
    fn only_imperial_is_imperial() {
        assert!(UnitSystem::Imperial.is_imperial());
        assert!(!UnitSystem::Metric.is_imperial());
        assert!(!UnitSystem::System.is_imperial());
    }
}
