use serde_json::Value;

use crate::server_kind::{is_chat_backend, KIND_ON_DEVICE, KIND_WHELK_HUB};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ServerHealth {
    pub version: String,
    pub channel: String,
    pub model_ready: bool,
    pub model: Option<String>,
    pub model_gap: Option<String>,
}

fn non_empty(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

/// Parse the body of `GET /app`. Returns `None` when the body is not a Whelk
/// Server health document, which is the case for any other host. A Whelk Server
/// health document always carries the `protocol` field.
pub fn parse_server_health(body: &str) -> Option<ServerHealth> {
    let value: Value = serde_json::from_str(body).ok()?;
    let object = value.as_object()?;
    object.get("protocol")?;
    Some(ServerHealth {
        version: non_empty(object.get("version")).unwrap_or_default(),
        channel: non_empty(object.get("channel")).unwrap_or_default(),
        model_ready: object
            .get("model_ready")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        model: non_empty(object.get("model")),
        model_gap: non_empty(object.get("model_gap")),
    })
}

#[uniffi::export]
pub fn server_health_from_body(body: String) -> Option<ServerHealth> {
    parse_server_health(&body)
}

/// What a client observed when it probed a server. The client runs the HTTP; the
/// core turns the observation into one verdict, so every client agrees on what
/// "usable" means.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReadinessProbe {
    /// The server kind, from `server_kind` (for example `whelk_daemon`).
    pub kind: String,
    /// Whether the client holds a credential for this server: an API key, a
    /// bearer token, or a valid seat lease.
    pub has_credential: bool,
    /// The status of the primary probe: `GET /app` for a Whelk Server, or
    /// `GET /v1/models` for another chat endpoint. `0` means no response.
    pub status: u16,
    /// The body of the primary probe.
    pub body: String,
    /// The number of models that `GET /v1/models` returned. A Whelk Server
    /// ignores this and reads its own health body instead.
    pub model_count: u32,
    /// Whether an unauthenticated `GET /healthz` answered. It separates a server
    /// that is reachable but cannot be read from one that is down.
    pub reached_fallback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
pub enum ReadinessState {
    /// Reachable, authenticated, and serving a model.
    Usable,
    /// Reachable, but the credential is missing or refused.
    Unauthenticated,
    /// Reachable and authenticated, but no model is ready.
    NoModel,
    /// Reachable, but the answer could not be read.
    Unreadable,
    /// No answer at all.
    Unreachable,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ServerReadiness {
    pub state: ReadinessState,
    /// True only when the server is reachable, authenticated, and has a model.
    /// A client must route a turn to a server only when this is true.
    pub usable: bool,
    pub reachable: bool,
    pub authenticated: bool,
    pub model_ready: bool,
    pub model: Option<String>,
    pub health: Option<ServerHealth>,
}

fn readiness(
    state: ReadinessState,
    reachable: bool,
    authenticated: bool,
    model_ready: bool,
    model: Option<String>,
    health: Option<ServerHealth>,
) -> ServerReadiness {
    ServerReadiness {
        usable: state == ReadinessState::Usable,
        state,
        reachable,
        authenticated,
        model_ready,
        model,
        health,
    }
}

/// Classify a probe into one verdict. This is the single definition of "usable"
/// that every client shares (tenet 5). A server is usable only when it is
/// reachable, authenticated, and serving a model.
#[uniffi::export]
pub fn evaluate_server(probe: ReadinessProbe) -> ServerReadiness {
    if probe.kind == KIND_ON_DEVICE {
        return readiness(ReadinessState::Usable, true, true, true, None, None);
    }
    if !is_chat_backend(&probe.kind) {
        return readiness(ReadinessState::Unreachable, false, false, false, None, None);
    }

    let reachable = probe.status != 0 || probe.reached_fallback;
    if !reachable {
        return readiness(ReadinessState::Unreachable, false, false, false, None, None);
    }
    if probe.status == 401 || probe.status == 403 || !probe.has_credential {
        return readiness(
            ReadinessState::Unauthenticated,
            true,
            false,
            false,
            None,
            None,
        );
    }

    if probe.kind == KIND_WHELK_HUB {
        match parse_server_health(&probe.body) {
            Some(health) => {
                let has_model = health.model_ready || health.model.is_some();
                let model = health.model.clone();
                let model_ready = health.model_ready;
                let state = if probe.status == 200 && has_model {
                    ReadinessState::Usable
                } else if probe.status == 200 {
                    ReadinessState::NoModel
                } else {
                    ReadinessState::Unreadable
                };
                readiness(
                    state,
                    true,
                    probe.status == 200,
                    model_ready,
                    model,
                    Some(health),
                )
            }
            None => readiness(
                ReadinessState::Unreadable,
                true,
                probe.status == 200,
                false,
                None,
                None,
            ),
        }
    } else {
        // An OpenAI-compatible or Anthropic endpoint proves a model by listing one.
        let has_model = probe.status == 200 && probe.model_count > 0;
        let state = if has_model {
            ReadinessState::Usable
        } else if probe.status == 200 {
            ReadinessState::NoModel
        } else {
            ReadinessState::Unreadable
        };
        readiness(state, true, probe.status == 200, has_model, None, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server_kind::{KIND_ANTHROPIC, KIND_OPENAI_COMPAT};

    fn hub_probe(status: u16, body: &str, has_credential: bool) -> ReadinessProbe {
        ReadinessProbe {
            kind: KIND_WHELK_HUB.into(),
            has_credential,
            status,
            body: body.into(),
            model_count: 0,
            reached_fallback: false,
        }
    }

    const READY_BODY: &str = r#"{"protocol":1,"version":"2026.10.0","channel":"nightly","model_ready":true,"model":"llama/x"}"#;

    #[test]
    fn a_reachable_authenticated_hub_with_a_model_is_usable() {
        let r = evaluate_server(hub_probe(200, READY_BODY, true));
        assert_eq!(r.state, ReadinessState::Usable);
        assert!(r.usable);
        assert_eq!(r.model.as_deref(), Some("llama/x"));
    }

    #[test]
    fn a_tokenless_hub_is_never_usable() {
        let r = evaluate_server(hub_probe(200, READY_BODY, false));
        assert_eq!(r.state, ReadinessState::Unauthenticated);
        assert!(!r.usable);
    }

    #[test]
    fn a_hub_that_answers_401_is_unauthenticated_not_usable() {
        let r = evaluate_server(hub_probe(401, "", true));
        assert_eq!(r.state, ReadinessState::Unauthenticated);
        assert!(!r.usable);
    }

    #[test]
    fn a_hub_with_no_model_is_not_usable() {
        let body = r#"{"protocol":1,"model_ready":false}"#;
        let r = evaluate_server(hub_probe(200, body, true));
        assert_eq!(r.state, ReadinessState::NoModel);
        assert!(!r.usable);
    }

    #[test]
    fn an_unreachable_server_is_not_usable() {
        let r = evaluate_server(hub_probe(0, "", true));
        assert_eq!(r.state, ReadinessState::Unreachable);
        assert!(!r.usable);
        assert!(!r.reachable);
    }

    #[test]
    fn a_reachable_but_unreadable_hub_is_flagged() {
        let mut probe = hub_probe(0, "", true);
        probe.reached_fallback = true;
        let r = evaluate_server(probe);
        assert!(r.reachable);
        assert!(!r.usable);
    }

    #[test]
    fn an_openai_endpoint_is_usable_once_it_lists_a_model() {
        let probe = ReadinessProbe {
            kind: KIND_OPENAI_COMPAT.into(),
            has_credential: true,
            status: 200,
            body: String::new(),
            model_count: 3,
            reached_fallback: false,
        };
        let r = evaluate_server(probe);
        assert_eq!(r.state, ReadinessState::Usable);
        assert!(r.usable);
    }

    #[test]
    fn an_anthropic_endpoint_with_no_listed_model_is_not_usable() {
        let probe = ReadinessProbe {
            kind: KIND_ANTHROPIC.into(),
            has_credential: true,
            status: 200,
            body: String::new(),
            model_count: 0,
            reached_fallback: false,
        };
        let r = evaluate_server(probe);
        assert_eq!(r.state, ReadinessState::NoModel);
        assert!(!r.usable);
    }

    #[test]
    fn an_on_device_model_is_always_usable() {
        let probe = ReadinessProbe {
            kind: KIND_ON_DEVICE.into(),
            has_credential: false,
            status: 0,
            body: String::new(),
            model_count: 0,
            reached_fallback: false,
        };
        let r = evaluate_server(probe);
        assert!(r.usable);
    }

    #[test]
    fn a_non_chat_kind_is_not_usable_as_a_chat_server() {
        let probe = ReadinessProbe {
            kind: crate::server_kind::KIND_OPENCODE.into(),
            has_credential: true,
            status: 200,
            body: String::new(),
            model_count: 5,
            reached_fallback: false,
        };
        let r = evaluate_server(probe);
        assert!(!r.usable);
    }

    #[test]
    fn a_body_without_protocol_is_not_a_health_document() {
        assert!(parse_server_health(r#"{"version":"x"}"#).is_none());
    }
}
