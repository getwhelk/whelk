pub const APP_LICENSE: &str =
    "Whelk is open core, and the source is public on GitHub as getwhelk/whelk. The Whelk apps \
     are source-available under the Business Source License 1.1. They are free for personal use \
     and for internal use that is not commercial use. Commercial use needs a Whelk commercial \
     license, which comes with each Enterprise seat. Each release becomes Apache-2.0 four years \
     after it ships.";

pub const PLATFORM_LICENSE: &str =
    "Whelk Server, whelk-core and libwhelk are open source under the Apache License 2.0.";

pub const COPYRIGHT: &str =
    "Copyright 2026 Grazier Ventures LLC. Whelk and Private by Whelk are its trademarks.";

pub const NOTICES: &str = include_str!(concat!(env!("OUT_DIR"), "/third_party_notices.txt"));

#[uniffi::export]
pub fn licensing_app_license() -> String {
    APP_LICENSE.to_string()
}

#[uniffi::export]
pub fn licensing_platform_license() -> String {
    PLATFORM_LICENSE.to_string()
}

#[uniffi::export]
pub fn licensing_copyright() -> String {
    COPYRIGHT.to_string()
}

#[uniffi::export]
pub fn third_party_notices() -> String {
    NOTICES.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notices_carry_the_attributions_and_every_license_text() {
        assert!(NOTICES.starts_with("# Third-party software notices"));
        for name in ["Apache-2.0", "MIT", "MPL-2.0", "OFL-1.1", "ISC-ring"] {
            assert!(
                NOTICES.contains(&format!("## {name}\n")),
                "{name} is missing"
            );
        }
    }

    #[test]
    fn the_app_license_states_the_grant_and_the_commercial_path() {
        assert!(APP_LICENSE.contains("Business Source License 1.1"));
        assert!(APP_LICENSE.contains("personal use"));
        assert!(APP_LICENSE.contains("commercial license"));
        assert!(PLATFORM_LICENSE.contains("Apache License 2.0"));
        assert!(COPYRIGHT.contains("Grazier Ventures LLC"));
    }

    #[test]
    fn the_license_text_says_the_source_is_public() {
        for text in [APP_LICENSE, PLATFORM_LICENSE] {
            assert!(!text.contains("opens at launch"), "{text}");
            assert!(!text.contains("will be"), "{text}");
            assert!(!text.contains("https://"), "{text}");
        }
        assert!(APP_LICENSE.contains("the source is public on GitHub as getwhelk/whelk"));
        assert!(PLATFORM_LICENSE.contains(" are open source"));
    }
}
