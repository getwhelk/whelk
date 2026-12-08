use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub const DECLARED: &str = "declared";
pub const CONFIGURED: &str = "configured";
pub const CALLER_NAMED: &str = "caller_named";
pub const NO_HOST: &str = "none";

pub const MANIFEST_DECLARED: &str = "declared";
pub const MANIFEST_CONFIGURED: &str = "configured";
pub const MANIFEST_CALLER_NAMED: &str = "caller_named";
pub const MANIFEST_NO_HOST: &str = "no_host";
pub const MANIFEST_UNKNOWN: &str = "unknown";

#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Enum, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorEgress {
    Declared {
        hosts: Vec<String>,
    },
    Configured,
    CallerNamed,
    #[default]
    NoHost,
    Unknown,
}

impl ConnectorEgress {
    pub fn from_manifest_value(value: &Value) -> ConnectorEgress {
        match value {
            Value::String(tag) => match tag.as_str() {
                MANIFEST_CONFIGURED => ConnectorEgress::Configured,
                MANIFEST_CALLER_NAMED => ConnectorEgress::CallerNamed,
                MANIFEST_NO_HOST => ConnectorEgress::NoHost,
                _ => ConnectorEgress::Unknown,
            },
            Value::Object(map) => match map.get(MANIFEST_DECLARED) {
                Some(inner) => {
                    let hosts = inner
                        .get("hosts")
                        .and_then(Value::as_array)
                        .map(|hosts| {
                            hosts
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    ConnectorEgress::Declared { hosts }
                }
                None => ConnectorEgress::Unknown,
            },
            _ => ConnectorEgress::Unknown,
        }
    }

    pub fn declares_no_host(&self) -> bool {
        match self {
            ConnectorEgress::Declared { hosts } => hosts.iter().all(|host| host.trim().is_empty()),
            _ => false,
        }
    }
}

impl<'de> Deserialize<'de> for ConnectorEgress {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        Ok(ConnectorEgress::from_manifest_value(&value))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConnectorEgressCopy {
    pub label: String,
    pub sentence: String,
}

impl ConnectorEgress {
    pub fn wire_policy(&self) -> Option<&'static str> {
        match self {
            ConnectorEgress::Declared { .. } => Some(DECLARED),
            ConnectorEgress::Configured => Some(CONFIGURED),
            ConnectorEgress::CallerNamed => Some(CALLER_NAMED),
            ConnectorEgress::NoHost => Some(NO_HOST),
            ConnectorEgress::Unknown => None,
        }
    }

    pub fn to_wire(&self) -> Option<Value> {
        let policy = self.wire_policy()?;
        Some(match self {
            ConnectorEgress::Declared { hosts } => {
                serde_json::json!({ "policy": policy, "hosts": hosts })
            }
            _ => serde_json::json!({ "policy": policy }),
        })
    }

    pub fn from_value(value: &Value) -> ConnectorEgress {
        let policy = value.get("policy").and_then(Value::as_str);
        let hosts = value.get("hosts").and_then(Value::as_array).map(|hosts| {
            hosts
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        });
        connector_egress_from_wire(policy.map(str::to_string), hosts)
    }
}

#[uniffi::export]
pub fn connector_egress_from_wire(
    policy: Option<String>,
    hosts: Option<Vec<String>>,
) -> ConnectorEgress {
    match policy.as_deref() {
        Some(DECLARED) => {
            let hosts: Vec<String> = hosts
                .unwrap_or_default()
                .into_iter()
                .map(|host| host.trim().to_string())
                .filter(|host| !host.is_empty())
                .collect();
            if hosts.is_empty() {
                ConnectorEgress::Unknown
            } else {
                ConnectorEgress::Declared { hosts }
            }
        }
        Some(CONFIGURED) => ConnectorEgress::Configured,
        Some(CALLER_NAMED) => ConnectorEgress::CallerNamed,
        Some(NO_HOST) => ConnectorEgress::NoHost,
        _ => ConnectorEgress::Unknown,
    }
}

#[uniffi::export]
pub fn connector_egress_hosts(egress: ConnectorEgress) -> String {
    match egress {
        ConnectorEgress::Declared { hosts } => hosts.join(", "),
        _ => String::new(),
    }
}

pub const ACCESS_NOTE: &str = "With Read only, Whelk Server hides each write tool and refuses each write call. The token from the service can still write.";

pub fn access_label(access: &str) -> &'static str {
    match access {
        "read" => "Read only",
        _ => "Read and write",
    }
}

#[uniffi::export]
pub fn connector_egress_copy(egress: ConnectorEgress) -> Option<ConnectorEgressCopy> {
    let (label, sentence) = match &egress {
        ConnectorEgress::Declared { .. } => (
            format!("Reaches {}", connector_egress_hosts(egress.clone())),
            "Whelk Server refuses any other host.".to_string(),
        ),
        ConnectorEgress::Configured => (
            "Reaches the endpoint set on your server".to_string(),
            "The server's operator sets the address, and a model cannot change it.".to_string(),
        ),
        ConnectorEgress::CallerNamed => (
            "Reaches the host each call names".to_string(),
            "Each call runs inside the permission you give, and Whelk Server refuses a private address."
                .to_string(),
        ),
        ConnectorEgress::NoHost => (
            "Opens no connection itself".to_string(),
            "Whelk opens no network connection for it, and a connector that runs as its own program makes its own calls."
                .to_string(),
        ),
        ConnectorEgress::Unknown => return None,
    };
    Some(ConnectorEgressCopy { label, sentence })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(policy: &str, hosts: Option<&[&str]>) -> ConnectorEgress {
        connector_egress_from_wire(
            Some(policy.to_string()),
            hosts.map(|hosts| hosts.iter().map(|h| h.to_string()).collect()),
        )
    }

    #[test]
    fn each_wire_policy_decodes_to_its_case() {
        assert_eq!(
            wire("declared", Some(&["api.github.com", "github.com"])),
            ConnectorEgress::Declared {
                hosts: vec!["api.github.com".to_string(), "github.com".to_string()]
            }
        );
        assert_eq!(wire("configured", None), ConnectorEgress::Configured);
        assert_eq!(wire("caller_named", None), ConnectorEgress::CallerNamed);
        assert_eq!(wire("none", None), ConnectorEgress::NoHost);
    }

    #[test]
    fn an_unknown_or_missing_policy_claims_nothing() {
        assert_eq!(wire("mesh", None), ConnectorEgress::Unknown);
        assert_eq!(
            connector_egress_from_wire(None, None),
            ConnectorEgress::Unknown
        );
        assert_eq!(connector_egress_copy(ConnectorEgress::Unknown), None);
    }

    #[test]
    fn a_declared_policy_with_no_host_claims_nothing() {
        assert_eq!(wire("declared", None), ConnectorEgress::Unknown);
        assert_eq!(wire("declared", Some(&[" ", ""])), ConnectorEgress::Unknown);
    }

    #[test]
    fn the_wire_round_trips_through_json() {
        for egress in [
            ConnectorEgress::Declared {
                hosts: vec!["api.open-meteo.com".to_string()],
            },
            ConnectorEgress::Configured,
            ConnectorEgress::CallerNamed,
            ConnectorEgress::NoHost,
        ] {
            let json = egress.to_wire().expect("a known policy has a wire form");
            assert_eq!(ConnectorEgress::from_value(&json), egress);
        }
        assert_eq!(ConnectorEgress::Unknown.to_wire(), None);
        assert_eq!(
            ConnectorEgress::from_value(&serde_json::json!("declared")),
            ConnectorEgress::Unknown
        );
    }

    #[test]
    fn the_manifest_serde_form_round_trips_and_tolerates_the_unknown() {
        for egress in [
            ConnectorEgress::Declared {
                hosts: vec!["api.github.com".to_string()],
            },
            ConnectorEgress::Configured,
            ConnectorEgress::CallerNamed,
            ConnectorEgress::NoHost,
            ConnectorEgress::Unknown,
        ] {
            let json = serde_json::to_string(&egress).expect("serializes");
            let back: ConnectorEgress = serde_json::from_str(&json).expect("deserializes");
            assert_eq!(back, egress, "{json}");
        }
        let default: ConnectorEgress = Default::default();
        assert_eq!(default, ConnectorEgress::NoHost);
        let future: ConnectorEgress =
            serde_json::from_str("\"mesh\"").expect("an unknown policy decodes");
        assert_eq!(future, ConnectorEgress::Unknown);
        let future_map: ConnectorEgress =
            serde_json::from_str("{\"mesh\":{\"peers\":1}}").expect("an unknown map decodes");
        assert_eq!(future_map, ConnectorEgress::Unknown);
    }

    #[test]
    fn an_empty_declared_host_list_is_kept_for_validation_to_refuse() {
        let empty: ConnectorEgress =
            serde_json::from_str("{\"declared\":{\"hosts\":[]}}").expect("decodes");
        assert_eq!(empty, ConnectorEgress::Declared { hosts: vec![] });
        assert!(empty.declares_no_host());
        let blank: ConnectorEgress =
            serde_json::from_str("{\"declared\":{\"hosts\":[\"  \"]}}").expect("decodes");
        assert!(blank.declares_no_host());
        assert!(!ConnectorEgress::Declared {
            hosts: vec!["api.github.com".to_string()]
        }
        .declares_no_host());
    }

    #[test]
    fn the_label_names_each_declared_host() {
        let copy = connector_egress_copy(ConnectorEgress::Declared {
            hosts: vec!["api.github.com".to_string(), "github.com".to_string()],
        })
        .expect("declared has copy");
        assert_eq!(copy.label, "Reaches api.github.com, github.com");
        assert_eq!(copy.sentence, "Whelk Server refuses any other host.");
    }

    #[test]
    fn each_known_policy_has_a_label_and_one_sentence() {
        for (egress, label) in [
            (
                ConnectorEgress::Configured,
                "Reaches the endpoint set on your server",
            ),
            (
                ConnectorEgress::CallerNamed,
                "Reaches the host each call names",
            ),
            (ConnectorEgress::NoHost, "Opens no connection itself"),
        ] {
            let copy = connector_egress_copy(egress).expect("a known policy has copy");
            assert_eq!(copy.label, label);
            assert!(copy.sentence.ends_with('.'), "{}", copy.sentence);
            assert!(!copy.sentence.contains('\u{2014}'), "{}", copy.sentence);
        }
    }
}
