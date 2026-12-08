use std::sync::OnceLock;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bound {
    pub suffix: &'static str,
    pub default_secs: u64,
    pub min_secs: u64,
    pub max_secs: u64,
}

pub const CONNECT: Bound = Bound {
    suffix: "MODEL_CONNECT_TIMEOUT_SECS",
    default_secs: 10,
    min_secs: 1,
    max_secs: 120,
};

pub const RESPONSE: Bound = Bound {
    suffix: "MODEL_RESPONSE_TIMEOUT_SECS",
    default_secs: 600,
    min_secs: 10,
    max_secs: 7_200,
};

pub const IDLE: Bound = Bound {
    suffix: "MODEL_IDLE_TIMEOUT_SECS",
    default_secs: 600,
    min_secs: 10,
    max_secs: 7_200,
};

pub const BOUNDS: [Bound; 3] = [CONNECT, RESPONSE, IDLE];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelTimeouts {
    pub connect: Duration,
    pub response: Duration,
    pub idle: Duration,
}

impl Default for ModelTimeouts {
    fn default() -> Self {
        ModelTimeouts {
            connect: Duration::from_secs(CONNECT.default_secs),
            response: Duration::from_secs(RESPONSE.default_secs),
            idle: Duration::from_secs(IDLE.default_secs),
        }
    }
}

impl ModelTimeouts {
    pub fn from_env() -> Result<Self, String> {
        Self::read(crate::config::setting)
    }

    pub fn read(setting: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        Ok(ModelTimeouts {
            connect: CONNECT.seconds(setting(CONNECT.suffix).as_deref())?,
            response: RESPONSE.seconds(setting(RESPONSE.suffix).as_deref())?,
            idle: IDLE.seconds(setting(IDLE.suffix).as_deref())?,
        })
    }
}

impl Bound {
    pub fn name(&self) -> String {
        format!("WHELK_SERVER_{}", self.suffix)
    }

    pub fn seconds(&self, raw: Option<&str>) -> Result<Duration, String> {
        let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
            return Ok(Duration::from_secs(self.default_secs));
        };
        match raw.parse::<u64>() {
            Ok(secs) if (self.min_secs..=self.max_secs).contains(&secs) => {
                Ok(Duration::from_secs(secs))
            }
            _ => Err(format!(
                "{} is {raw:?}, and it must be a whole number of seconds from {} to {}. Fix it in server.env, or remove it to use the default of {} s.",
                self.name(),
                self.min_secs,
                self.max_secs,
                self.default_secs
            )),
        }
    }
}

pub fn bound_named(name: &str) -> Option<Bound> {
    BOUNDS.into_iter().find(|bound| bound.name() == name)
}

static INSTALLED: OnceLock<ModelTimeouts> = OnceLock::new();

pub fn install(timeouts: ModelTimeouts) {
    let _ = INSTALLED.set(timeouts);
}

pub fn current() -> ModelTimeouts {
    INSTALLED.get().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(pairs: &[(&str, &str)]) -> Result<ModelTimeouts, String> {
        ModelTimeouts::read(|suffix| {
            pairs
                .iter()
                .find(|(name, _)| *name == suffix)
                .map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn unset_settings_take_the_defaults() {
        assert_eq!(read(&[]), Ok(ModelTimeouts::default()));
        assert_eq!(
            read(&[("MODEL_RESPONSE_TIMEOUT_SECS", "  ")]),
            Ok(ModelTimeouts::default()),
            "a blank value is the same as no value"
        );
        let defaults = ModelTimeouts::default();
        assert_eq!(defaults.connect, Duration::from_secs(10));
        assert_eq!(defaults.response, Duration::from_secs(600));
        assert_eq!(defaults.idle, Duration::from_secs(600));
    }

    #[test]
    fn a_value_inside_its_bounds_is_taken() {
        let timeouts = read(&[
            ("MODEL_CONNECT_TIMEOUT_SECS", "1"),
            ("MODEL_RESPONSE_TIMEOUT_SECS", "7200"),
            ("MODEL_IDLE_TIMEOUT_SECS", " 900 "),
        ])
        .expect("each value is inside its bounds");
        assert_eq!(timeouts.connect, Duration::from_secs(1));
        assert_eq!(timeouts.response, Duration::from_secs(7_200));
        assert_eq!(timeouts.idle, Duration::from_secs(900));
    }

    #[test]
    fn a_value_outside_its_bounds_is_refused_with_the_name_and_the_range() {
        for (suffix, value) in [
            ("MODEL_CONNECT_TIMEOUT_SECS", "0"),
            ("MODEL_CONNECT_TIMEOUT_SECS", "121"),
            ("MODEL_RESPONSE_TIMEOUT_SECS", "9"),
            ("MODEL_RESPONSE_TIMEOUT_SECS", "7201"),
            ("MODEL_IDLE_TIMEOUT_SECS", "-5"),
            ("MODEL_IDLE_TIMEOUT_SECS", "ten"),
            ("MODEL_IDLE_TIMEOUT_SECS", "1.5"),
        ] {
            let why = read(&[(suffix, value)]).expect_err("out of range");
            assert!(why.contains(&format!("WHELK_SERVER_{suffix}")), "{why}");
            assert!(why.contains(value), "{why}");
            assert!(why.contains("whole number of seconds from"), "{why}");
        }
    }

    #[test]
    fn each_setting_is_found_by_its_full_name() {
        assert_eq!(
            bound_named("WHELK_SERVER_MODEL_IDLE_TIMEOUT_SECS"),
            Some(IDLE)
        );
        assert_eq!(bound_named("WHELK_SERVER_MODEL_TIMEOUT"), None);
    }
}
