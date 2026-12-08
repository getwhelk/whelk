#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AppearanceChoice {
    Dark,
    Paper,
    System,
}

pub const APPEARANCE_KEY: &str = "appearance";

#[uniffi::export]
pub fn appearance_wire(appearance: AppearanceChoice) -> String {
    match appearance {
        AppearanceChoice::Dark => "dark",
        AppearanceChoice::Paper => "paper",
        AppearanceChoice::System => "system",
    }
    .to_string()
}

#[uniffi::export]
pub fn appearance_from_wire(stored: Option<String>) -> AppearanceChoice {
    match stored.as_deref().map(str::trim) {
        Some("dark") => AppearanceChoice::Dark,
        Some("paper") => AppearanceChoice::Paper,
        _ => AppearanceChoice::System,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spellings_are_apples() {
        assert_eq!(appearance_wire(AppearanceChoice::Dark), "dark");
        assert_eq!(appearance_wire(AppearanceChoice::Paper), "paper");
        assert_eq!(appearance_wire(AppearanceChoice::System), "system");
    }

    #[test]
    fn an_unknown_value_follows_the_desktop() {
        assert_eq!(appearance_from_wire(None), AppearanceChoice::System);
        assert_eq!(
            appearance_from_wire(Some(String::new())),
            AppearanceChoice::System
        );
        assert_eq!(
            appearance_from_wire(Some("chartreuse".to_string())),
            AppearanceChoice::System
        );
        assert_eq!(
            appearance_from_wire(Some("DARK".to_string())),
            AppearanceChoice::System
        );
    }

    #[test]
    fn every_choice_round_trips() {
        for choice in [
            AppearanceChoice::Dark,
            AppearanceChoice::Paper,
            AppearanceChoice::System,
        ] {
            assert_eq!(appearance_from_wire(Some(appearance_wire(choice))), choice);
        }
    }
}
