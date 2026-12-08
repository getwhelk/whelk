use crate::event::{ErrorCode, ErrorReason, SessionError};
use crate::openai_chat::{failure_error, failure_session_error, ChatFailure};
use crate::sse::MAX_FRAME_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UnreachableCause {
    Refused,
    UnknownHost,
    TimedOut,
    NoNetwork,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ClientFailure {
    Chat {
        failure: ChatFailure,
    },
    NotSpeakingSse,
    FrameTooLarge,
    ServerAnswerUnreadable,
    CleartextToPublicHost,
    AmbiguousHostLiteral,
    AgentUnreachable {
        address: String,
        seconds: u32,
        cause: UnreachableCause,
    },
    AgentAnsweredWithoutSession,
    ProtocolMismatch {
        address: String,
        hub: Option<u32>,
        client: u32,
    },
    ServerRefused {
        said: String,
    },
    RateLimited {
        resets_at: Option<i64>,
    },
}

pub fn client_failure_error(failure: &ClientFailure, message_id: Option<String>) -> SessionError {
    let mut error = match failure {
        ClientFailure::Chat { failure } => {
            return failure_error(
                failure,
                message_id,
                1,
                ErrorReason::ServerFailedUnclassified,
            )
        }
        ClientFailure::NotSpeakingSse => failure_session_error(
            ErrorReason::NotAChatStream,
            ErrorCode::Decode,
            "stream ended with zero decodable chat-completion chunks".into(),
            &[],
        ),
        ClientFailure::FrameTooLarge => failure_session_error(
            ErrorReason::FrameTooLarge,
            ErrorCode::Decode,
            format!("SSE frame exceeded {MAX_FRAME_BYTES} bytes with no terminating newline"),
            &[("megabytes", (MAX_FRAME_BYTES / (1024 * 1024)).to_string())],
        ),
        ClientFailure::ServerAnswerUnreadable => failure_session_error(
            ErrorReason::ServerAnswerUnreadable,
            ErrorCode::Server,
            "the server's answer could not be read".into(),
            &[],
        ),
        ClientFailure::CleartextToPublicHost => failure_session_error(
            ErrorReason::CleartextToPublicHost,
            ErrorCode::Network,
            "refused plain HTTP to a routable public host".into(),
            &[],
        ),
        ClientFailure::AmbiguousHostLiteral => failure_session_error(
            ErrorReason::AmbiguousHostLiteral,
            ErrorCode::Network,
            "refused plain HTTP to a numeric host literal".into(),
            &[],
        ),
        ClientFailure::AgentUnreachable {
            address,
            seconds,
            cause,
        } => unreachable(address, *seconds, *cause),
        ClientFailure::AgentAnsweredWithoutSession => failure_session_error(
            ErrorReason::AgentAnsweredWithoutSession,
            ErrorCode::Server,
            "session mint answered 2xx with no session in the body".into(),
            &[],
        ),
        ClientFailure::ProtocolMismatch {
            address,
            hub,
            client,
        } => mismatch(address, *hub, *client),
        ClientFailure::ServerRefused { said } => failure_session_error(
            ErrorReason::SeatRequired,
            ErrorCode::Auth,
            format!("server refused: {said}"),
            &[],
        ),
        ClientFailure::RateLimited { resets_at } => rate_limited(*resets_at),
    };
    error.message_id = message_id.map(Into::into);
    error
}

fn unreachable(address: &str, seconds: u32, cause: UnreachableCause) -> SessionError {
    let (reason, label) = match cause {
        UnreachableCause::Refused => (ErrorReason::AgentRefused, "refused"),
        UnreachableCause::UnknownHost => (ErrorReason::AgentUnknownHost, "unknown host"),
        UnreachableCause::TimedOut => (ErrorReason::AgentTimedOut, "timed out"),
        UnreachableCause::NoNetwork => (ErrorReason::AgentNoNetwork, "no network"),
    };
    let mut args = vec![("address", address.to_string())];
    if cause == UnreachableCause::TimedOut {
        args.push(("seconds", seconds.to_string()));
    }
    failure_session_error(
        reason,
        ErrorCode::Network,
        format!("agent at {address} unreachable ({label}) within {seconds}s"),
        &args,
    )
}

fn mismatch(address: &str, hub: Option<u32>, client: u32) -> SessionError {
    let underlying = format!(
        "hub at {address} speaks protocol {}, client speaks {client}",
        hub.map_or_else(|| "none".to_string(), |it| it.to_string())
    );
    let Some(hub) = hub else {
        return failure_session_error(
            ErrorReason::ProtocolHubUnknownVersion,
            ErrorCode::Network,
            underlying,
            &[("address", address.to_string())],
        );
    };
    let reason = if hub < client {
        ErrorReason::ProtocolHubBehind
    } else {
        ErrorReason::ProtocolClientBehind
    };
    failure_session_error(
        reason,
        ErrorCode::Network,
        underlying,
        &[
            ("address", address.to_string()),
            ("hub", hub.to_string()),
            ("client", client.to_string()),
        ],
    )
}

fn rate_limited(resets_at: Option<i64>) -> SessionError {
    match resets_at {
        Some(at) => SessionError {
            retry_after: Some(at),
            ..failure_session_error(
                ErrorReason::RateLimitedUntil,
                ErrorCode::RateLimited,
                format!("HTTP 429, resets {at}"),
                &[("resets_at", at.to_string())],
            )
        },
        None => failure_session_error(
            ErrorReason::RateLimited,
            ErrorCode::RateLimited,
            "HTTP 429, resets unstated".into(),
            &[],
        ),
    }
}

#[uniffi::export]
pub fn client_failure_error_json(failure: ClientFailure, message_id: Option<String>) -> String {
    serde_json::to_string(&client_failure_error(&failure, message_id)).unwrap_or_default()
}

#[uniffi::export]
pub fn server_sentence_in(body: Option<String>) -> Option<String> {
    crate::openai_chat::server_sentence(body.as_deref()?)
}
