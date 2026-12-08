use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::collections::BTreeMap;

macro_rules! string_id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl<S: Into<String>> From<S> for $name {
            fn from(s: S) -> Self {
                $name(s.into())
            }
        }
    };
}

string_id!(MessageId);
string_id!(ToolCallId);
string_id!(PermissionRequestId);
string_id!(QueueId);
string_id!(PermissionOptionId);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
    System,
    Tool,
    #[serde(other)]
    Unknown,
}

impl Role {
    pub fn wire(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::System => "system",
            Role::Tool => "tool",
            Role::Unknown => "unknown",
        }
    }

    pub fn from_wire(wire: &str) -> Option<Role> {
        match wire {
            "user" => Some(Role::User),
            "assistant" => Some(Role::Assistant),
            "system" => Some(Role::System),
            "tool" => Some(Role::Tool),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Text,
    Reasoning,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Natural,
    Length,
    ToolUse,
    Cancelled,
    Error,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallStatus {
    Completed,
    Failed,
    Cancelled,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionOptionKind {
    Allow,
    AllowAlways,
    Deny,
    #[serde(other)]
    Unknown,
}

/// How hard the action is to undo (ADR-0079). The server classifies each
/// parked action into one class by cost-to-undo, not by model confidence, and
/// every client renders the class the same way. A reader that does not know a
/// class decodes it to `unknown`, so a newer class never loses the event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionReversibility {
    /// Rung 0: read, search, summarize, draft. Free.
    Read,
    /// Rung 1: reversible and contained, like a local write or a draft.
    ReversibleContained,
    /// Rung 2: reversible but wide, like a message sent or a post.
    ReversibleWide,
    /// Rung 3: hard to reverse, like a payment or a deletion.
    HardToReverse,
    /// Not the agent's to take: credentials, financial trades, the prohibited
    /// list.
    Never,
    #[serde(other)]
    Unknown,
}

impl ActionReversibility {
    /// A short label for a badge on the Rust clients, in plain English. Apple
    /// and Android render the class from their own localized strings.
    pub fn label(self) -> Option<&'static str> {
        match self {
            ActionReversibility::Read => Some("Reads"),
            ActionReversibility::ReversibleContained => Some("Reversible"),
            ActionReversibility::ReversibleWide => Some("Wide effect"),
            ActionReversibility::HardToReverse => Some("Hard to undo"),
            ActionReversibility::Never => Some("Not allowed"),
            ActionReversibility::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Network,
    Auth,
    Server,
    Decode,
    Cancelled,
    RateLimited,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completion_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_tokens: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageStart {
    pub message_id: MessageId,
    pub role: Role,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<MessageId>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::access::lenient"
    )]
    pub access: Option<crate::access::AccessLabel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageDelta {
    pub message_id: MessageId,
    pub channel: Channel,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageEnd {
    pub message_id: MessageId,
    pub stop_reason: StopReason,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
}

/// One endpoint in a council (WHK-608): the server it answers on, the model it
/// runs, and its exposure class, local or cloud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CouncilSeat {
    pub server: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure: Option<String>,
}

/// One endpoint's ranking of the council's answers, with identities stripped at
/// prompt time (WHK-608). `ranked` lists the servers, best first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CouncilRanking {
    pub ranker: String,
    pub ranked: Vec<String>,
}

/// The server opens a council: it fans the prompt to each seat, and names the
/// chairman that composes the synthesis (WHK-608).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CouncilStart {
    pub council_id: String,
    pub seats: Vec<CouncilSeat>,
    #[serde(default)]
    pub review: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chairman: Option<String>,
}

/// The anonymized cross-review of a council (WHK-608): each ranker's order over
/// the seats' answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CouncilReview {
    pub council_id: String,
    pub rankings: Vec<CouncilRanking>,
}

/// The council is finished (WHK-608): the synthesis is in, or the council
/// stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CouncilEnd {
    pub council_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ToolSource {
    pub connector_id: String,
    pub badged: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub tier: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallStart {
    pub tool_call_id: ToolCallId,
    pub message_id: MessageId,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub source: Option<ToolSource>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::access::lenient"
    )]
    pub access: Option<crate::access::AccessLabel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallUpdate {
    pub tool_call_id: ToolCallId,
    pub arguments_fragment: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallOutput {
    pub tool_call_id: ToolCallId,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallEnd {
    pub tool_call_id: ToolCallId,
    pub status: ToolCallStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub parts: Option<Vec<ToolResultPart>>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub model_view: Option<ModelView>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelView {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redacted: Vec<Redacted>,
}

impl ModelView {
    pub fn redaction_summary(&self) -> String {
        self.redacted
            .iter()
            .map(|r| format!("{}: {}", r.rule, r.count))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Redacted {
    pub rule: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildSessionStart {
    pub tool_call_id: ToolCallId,
    pub session_id: String,
    pub prompt: String,
    #[serde(default)]
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildSessionEnd {
    pub session_id: String,
    pub status: ToolCallStatus,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub answer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildSessionWaiting {
    pub session_id: String,
    pub waiting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ToolResultPart {
    Text {
        text: String,
    },
    Diff {
        path: String,
        diff: String,
    },
    Terminal {
        #[serde(skip_serializing_if = "Option::is_none", default)]
        command: Option<String>,
        output: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        exit_code: Option<i32>,
    },
    Image {
        media_type: String,
        data: String,
    },
}

impl<'de> Deserialize<'de> for ToolResultPart {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            kind: String,
            #[serde(default)]
            text: Option<String>,
            #[serde(default)]
            path: Option<String>,
            #[serde(default)]
            diff: Option<String>,
            #[serde(default)]
            command: Option<String>,
            #[serde(default)]
            output: Option<String>,
            #[serde(default)]
            exit_code: Option<i32>,
            #[serde(default)]
            media_type: Option<String>,
            #[serde(default)]
            data: Option<String>,
        }

        let raw = Raw::deserialize(deserializer)?;
        Ok(match raw.kind.as_str() {
            "diff" => ToolResultPart::Diff {
                path: raw
                    .path
                    .ok_or_else(|| serde::de::Error::missing_field("path"))?,
                diff: raw
                    .diff
                    .ok_or_else(|| serde::de::Error::missing_field("diff"))?,
            },
            "terminal" => ToolResultPart::Terminal {
                command: raw.command,
                output: raw
                    .output
                    .ok_or_else(|| serde::de::Error::missing_field("output"))?,
                exit_code: raw.exit_code,
            },
            "image" => ToolResultPart::Image {
                media_type: raw
                    .media_type
                    .ok_or_else(|| serde::de::Error::missing_field("media_type"))?,
                data: raw
                    .data
                    .ok_or_else(|| serde::de::Error::missing_field("data"))?,
            },
            _ => ToolResultPart::Text {
                text: raw.text.unwrap_or_default(),
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionOption {
    pub id: PermissionOptionId,
    pub label: String,
    pub kind: PermissionOptionKind,
}

/// Which kind of effect an approval anchor previews (ADR-0079, WHK-1179). The
/// person approves the rendered anchor, not a claim that the agent is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorKind {
    /// A click or a form the agent is about to submit in a browser.
    BrowserAction,
    /// An outbound message or a payment, previewed before it is sent.
    SendOrPay,
    /// A calendar event, which lands tentative until the person confirms.
    CalendarHold,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorField {
    pub label: String,
    pub value: String,
}

/// A deterministic preview of the exact effect a parked action will have, built
/// server-side from the tool call. The strings are the real payload, like the
/// request title and detail, so the client renders them as given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalAnchor {
    pub kind: AnchorKind,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<AnchorField>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub tentative: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRequest {
    pub request_id: PermissionRequestId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<ToolCallId>,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub options: Vec<PermissionOption>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patterns: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub always_scope: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working_directory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reversibility: Option<ActionReversibility>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<ApprovalAnchor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionResolved {
    pub request_id: PermissionRequestId,
    pub resolution: PermissionResolution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionResolution {
    Withdrawn,
    AnsweredElsewhere,
    TurnEnded,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionError {
    #[serde(default)]
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underlying: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<MessageId>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub retry_after: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub message_key: Option<ErrorReason>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub message_args: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorReason {
    InvalidBaseUrl,
    ApiKeyRejected,
    NoChatEndpoint,
    ServerErrorStatus,
    ModelSlowToRespond,
    ConnectionDropped,
    TransportSecurityBlocked,
    ServerUnreachable,
    NotAChatStream,
    FrameTooLarge,
    NoNetworkPath,
    CleartextToPublicHost,
    AmbiguousHostLiteral,
    AgentRefused,
    AgentUnknownHost,
    AgentTimedOut,
    AgentNoNetwork,
    ProtocolHubBehind,
    ProtocolHubUnknownVersion,
    ProtocolClientBehind,
    RateLimited,
    RateLimitedUntil,
    TurnCutOff,
    TurnNeverStarted,
    StreamUnreadable,
    OnDeviceInterrupted,
    OnDeviceUnavailable,
    NoServer,
    OnDeviceNotDownloaded,
    OnDeviceTooLong,
    AgentReportedError,
    AgentServerReportedError,
    CloudModelReportedError,
    AgentAnsweredWithoutSession,
    ServerFailedUnclassified,
    CloudFailedUnclassified,
    AgentFailedUnclassified,
    ServerSaid,
    SeatRequired,
    ServerAnswerUnreadable,
    ArmedTailStopped,
    AnswerGone,
    UpstreamRetrying,
    AgentSendFailed,
    AgentAnswerFailed,
    AgentMissingBackend,
    RecordWriteRefused,
    SshUnreachable,
    SshKeyRejected,
    SshHostKeyChanged,
    PiLaunchFailed,
    SshConnectionDropped,
    NoModelKnown,
    ConnectorOff,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueReason {
    RateLimit,
    ContextLimit,
    FollowUp,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueOutcome {
    Sent,
    Cancelled,
    Failed,
    Delivered,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptQueued {
    pub queue_id: QueueId,
    pub text: String,
    pub reason: QueueReason,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub not_before: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptDequeued {
    pub queue_id: QueueId,
    pub outcome: QueueOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnAccepted {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentBoundary {
    pub armed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub seeded_from_transcript: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotFile {
    pub path: String,
    pub bytes: u64,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotLimit {
    #[default]
    None,
    Bytes,
    Files,
    Binary,
    Excluded,
    #[serde(other)]
    Unknown,
}

impl SnapshotLimit {
    pub fn is_none(&self) -> bool {
        matches!(self, SnapshotLimit::None)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextSnapshot {
    pub message_id: MessageId,
    pub mention: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    pub text: String,
    pub files: Vec<SnapshotFile>,
    #[serde(default, skip_serializing_if = "SnapshotLimit::is_none")]
    pub limit: SnapshotLimit,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::access::lenient"
    )]
    pub access: Option<crate::access::AccessLabel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub message_id: MessageId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    pub verdict: VerdictKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approver: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardEdit {
    pub card_id: String,
    pub item: u32,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HunkReverted {
    pub path: String,
    pub header: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerdictKind {
    Accept,
    Reject,
    Corrected,
}

impl VerdictKind {
    pub fn parse(wire: &str) -> Option<Self> {
        match wire.trim() {
            "accept" => Some(VerdictKind::Accept),
            "reject" => Some(VerdictKind::Reject),
            "corrected" => Some(VerdictKind::Corrected),
            _ => None,
        }
    }

    pub fn wire(self) -> &'static str {
        match self {
            VerdictKind::Accept => "accept",
            VerdictKind::Reject => "reject",
            VerdictKind::Corrected => "corrected",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnrecognizedEvent {
    pub type_tag: String,
    pub raw: Value,
}

impl UnrecognizedEvent {
    pub fn tagged(type_tag: impl Into<String>) -> Self {
        let type_tag = type_tag.into();
        let mut raw = serde_json::Map::new();
        raw.insert("type".to_string(), Value::String(type_tag.clone()));
        UnrecognizedEvent {
            type_tag,
            raw: Value::Object(raw),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    MessageStart(MessageStart),
    MessageDelta(MessageDelta),
    MessageEnd(MessageEnd),
    ToolCallStart(ToolCallStart),
    ToolCallUpdate(ToolCallUpdate),
    ToolCallOutput(ToolCallOutput),
    ToolCallEnd(ToolCallEnd),
    ChildSessionStart(ChildSessionStart),
    ChildSessionEnd(ChildSessionEnd),
    ChildSessionWaiting(ChildSessionWaiting),
    PermissionRequest(PermissionRequest),
    PermissionResolved(PermissionResolved),
    Error(SessionError),
    Done,
    AgentBoundary(AgentBoundary),
    PromptQueued(PromptQueued),
    PromptDequeued(PromptDequeued),
    TurnAccepted(TurnAccepted),
    ContextSnapshot(ContextSnapshot),
    Verdict(Verdict),
    CardEdit(CardEdit),
    HunkReverted(HunkReverted),
    CouncilStart(CouncilStart),
    CouncilReview(CouncilReview),
    CouncilEnd(CouncilEnd),
    Unrecognized(UnrecognizedEvent),
}

impl SessionEvent {
    pub fn type_tag(&self) -> &str {
        match self {
            SessionEvent::MessageStart(_) => "message_start",
            SessionEvent::MessageDelta(_) => "message_delta",
            SessionEvent::MessageEnd(_) => "message_end",
            SessionEvent::ToolCallStart(_) => "tool_call_start",
            SessionEvent::ToolCallUpdate(_) => "tool_call_update",
            SessionEvent::ToolCallOutput(_) => "tool_call_output",
            SessionEvent::ToolCallEnd(_) => "tool_call_end",
            SessionEvent::ChildSessionStart(_) => "child_session_start",
            SessionEvent::ChildSessionEnd(_) => "child_session_end",
            SessionEvent::ChildSessionWaiting(_) => "child_session_waiting",
            SessionEvent::PermissionRequest(_) => "permission_request",
            SessionEvent::PermissionResolved(_) => "permission_resolved",
            SessionEvent::Error(_) => "error",
            SessionEvent::Done => "done",
            SessionEvent::AgentBoundary(_) => "agent_boundary",
            SessionEvent::PromptQueued(_) => "prompt_queued",
            SessionEvent::PromptDequeued(_) => "prompt_dequeued",
            SessionEvent::TurnAccepted(_) => "turn_accepted",
            SessionEvent::ContextSnapshot(_) => "context_snapshot",
            SessionEvent::Verdict(_) => "verdict",
            SessionEvent::CardEdit(_) => "card_edit",
            SessionEvent::HunkReverted(_) => "hunk_reverted",
            SessionEvent::CouncilStart(_) => "council_start",
            SessionEvent::CouncilReview(_) => "council_review",
            SessionEvent::CouncilEnd(_) => "council_end",
            SessionEvent::Unrecognized(u) => &u.type_tag,
        }
    }
}

pub const STREAMED_TYPES: [&str; 3] = ["message_delta", "tool_call_update", "tool_call_output"];

#[uniffi::export]
pub fn streamed_event_types() -> Vec<String> {
    STREAMED_TYPES.iter().map(|tag| tag.to_string()).collect()
}

pub fn touches_conversation<'a>(mut type_tags: impl Iterator<Item = &'a str>) -> bool {
    type_tags.any(|tag| !STREAMED_TYPES.contains(&tag))
}

impl Serialize for SessionEvent {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut value = match self {
            SessionEvent::MessageStart(p) => serde_json::to_value(p),
            SessionEvent::MessageDelta(p) => serde_json::to_value(p),
            SessionEvent::MessageEnd(p) => serde_json::to_value(p),
            SessionEvent::ToolCallStart(p) => serde_json::to_value(p),
            SessionEvent::ToolCallUpdate(p) => serde_json::to_value(p),
            SessionEvent::ToolCallOutput(p) => serde_json::to_value(p),
            SessionEvent::ToolCallEnd(p) => serde_json::to_value(p),
            SessionEvent::ChildSessionStart(p) => serde_json::to_value(p),
            SessionEvent::ChildSessionEnd(p) => serde_json::to_value(p),
            SessionEvent::ChildSessionWaiting(p) => serde_json::to_value(p),
            SessionEvent::PermissionRequest(p) => serde_json::to_value(p),
            SessionEvent::PermissionResolved(p) => serde_json::to_value(p),
            SessionEvent::Error(p) => serde_json::to_value(p),
            SessionEvent::AgentBoundary(p) => serde_json::to_value(p),
            SessionEvent::PromptQueued(p) => serde_json::to_value(p),
            SessionEvent::PromptDequeued(p) => serde_json::to_value(p),
            SessionEvent::TurnAccepted(a) => serde_json::to_value(a),
            SessionEvent::ContextSnapshot(p) => serde_json::to_value(p),
            SessionEvent::Verdict(p) => serde_json::to_value(p),
            SessionEvent::CardEdit(p) => serde_json::to_value(p),
            SessionEvent::HunkReverted(p) => serde_json::to_value(p),
            SessionEvent::CouncilStart(p) => serde_json::to_value(p),
            SessionEvent::CouncilReview(p) => serde_json::to_value(p),
            SessionEvent::CouncilEnd(p) => serde_json::to_value(p),
            SessionEvent::Unrecognized(u) => return u.raw.serialize(serializer),
            SessionEvent::Done => Ok(Value::Object(Default::default())),
        }
        .map_err(S::Error::custom)?;

        match &mut value {
            Value::Object(map) => {
                map.insert(
                    "type".to_string(),
                    Value::String(self.type_tag().to_string()),
                );
            }
            _ => {
                return Err(S::Error::custom(
                    "event payload did not serialize to an object",
                ))
            }
        }
        value.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SessionEvent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let type_tag = value
            .as_object()
            .and_then(|m| m.get("type"))
            .and_then(Value::as_str)
            .ok_or_else(|| D::Error::custom("event object is missing a string `type`"))?
            .to_string();

        fn payload<T: serde::de::DeserializeOwned, E: serde::de::Error>(v: &Value) -> Result<T, E> {
            serde_json::from_value(v.clone()).map_err(E::custom)
        }

        Ok(match type_tag.as_str() {
            "message_start" => SessionEvent::MessageStart(payload(&value)?),
            "message_delta" => SessionEvent::MessageDelta(payload(&value)?),
            "message_end" => SessionEvent::MessageEnd(payload(&value)?),
            "tool_call_start" => SessionEvent::ToolCallStart(payload(&value)?),
            "tool_call_update" => SessionEvent::ToolCallUpdate(payload(&value)?),
            "tool_call_output" => SessionEvent::ToolCallOutput(payload(&value)?),
            "tool_call_end" => SessionEvent::ToolCallEnd(payload(&value)?),
            "child_session_start" => SessionEvent::ChildSessionStart(payload(&value)?),
            "child_session_end" => SessionEvent::ChildSessionEnd(payload(&value)?),
            "child_session_waiting" => SessionEvent::ChildSessionWaiting(payload(&value)?),
            "permission_request" => SessionEvent::PermissionRequest(payload(&value)?),
            "permission_resolved" => SessionEvent::PermissionResolved(payload(&value)?),
            "error" => SessionEvent::Error(payload(&value)?),
            "done" => SessionEvent::Done,
            "agent_boundary" => SessionEvent::AgentBoundary(payload(&value)?),
            "prompt_queued" => SessionEvent::PromptQueued(payload(&value)?),
            "prompt_dequeued" => SessionEvent::PromptDequeued(payload(&value)?),
            "turn_accepted" => SessionEvent::TurnAccepted(payload(&value)?),
            "context_snapshot" => SessionEvent::ContextSnapshot(payload(&value)?),
            "verdict" => SessionEvent::Verdict(payload(&value)?),
            "card_edit" => SessionEvent::CardEdit(payload(&value)?),
            "hunk_reverted" => SessionEvent::HunkReverted(payload(&value)?),
            "council_start" => SessionEvent::CouncilStart(payload(&value)?),
            "council_review" => SessionEvent::CouncilReview(payload(&value)?),
            "council_end" => SessionEvent::CouncilEnd(payload(&value)?),
            _ => SessionEvent::Unrecognized(UnrecognizedEvent {
                type_tag,
                raw: value,
            }),
        })
    }
}

pub fn sentence_for(reason: ErrorReason) -> Option<&'static str> {
    Some(match reason {
        ErrorReason::ServerUnreachable => {
            "Can't reach your server. Is it running, and is your VPN connected?"
        }
        ErrorReason::ConnectionDropped => {
            "The connection dropped mid-response. Your partial reply is saved."
        }
        ErrorReason::AnswerGone => {
            "The server no longer holds the rest of this answer. What arrived is saved. Send the prompt again for a new answer."
        }
        ErrorReason::NotAChatStream => {
            "The server answered but not with a chat stream. Double-check the address points at an OpenAI-compatible endpoint."
        }
        ErrorReason::ApiKeyRejected => {
            "The server rejected your API key. Check it in server settings."
        }
        ErrorReason::NoChatEndpoint => {
            "No chat endpoint at this address. Is it an OpenAI-compatible server, and is the path just the host and port?"
        }
        ErrorReason::ModelSlowToRespond => "The server took too long to respond. Is a model loaded?",
        ErrorReason::SeatRequired => {
            "You need a seat for this. Join with an invite, then try again."
        }
        ErrorReason::ServerAnswerUnreadable => {
            "The server's answer could not be read. Check the server's logs."
        }
        ErrorReason::AgentAnsweredWithoutSession => {
            "Couldn't start a session on that server. It answered, but not with a session. Check the workspace path and try again."
        }
        _ => return None,
    })
}

pub fn sentence_with_args(reason: ErrorReason, args: &BTreeMap<String, String>) -> Option<String> {
    match reason {
        ErrorReason::ProtocolHubUnknownVersion => Some(format!(
            "The server at {} is older than this app, and doesn't say which version of the connection it speaks. Update the server, then try again.",
            args.get("address")?
        )),
        ErrorReason::ProtocolHubBehind => Some(format!(
            "The server at {} speaks version {} of the connection, and this app speaks {}. Update the server, then try again.",
            args.get("address")?, args.get("hub")?, args.get("client")?
        )),
        ErrorReason::ProtocolClientBehind => Some(format!(
            "The server at {} speaks version {} of the connection, and this app speaks {}. Update the app, then try again.",
            args.get("address")?, args.get("hub")?, args.get("client")?
        )),
        ErrorReason::ServerErrorStatus => Some(format!(
            "The server returned an error (HTTP {}). Check the server's logs.",
            args.get("status")?
        )),
        ErrorReason::ArmedTailStopped => {
            let reason = crate::session_tail::TailStopReason::from_wire(args.get("reason")?)?;
            Some(reason.sentence().to_string())
        }
        ErrorReason::UpstreamRetrying => Some(format!(
            "The model server did not answer. Trying again in {} s (attempt {} of {}).",
            args.get("seconds")?,
            args.get("attempt")?,
            args.get("attempts")?
        )),
        ErrorReason::NoModelKnown => Some(format!(
            "{} has no model yet. Choose a model to start.",
            args.get("server")?
        )),
        ErrorReason::ConnectorOff => Some(format!(
            "The agent needed the {} connector, which is off. Turn it on to answer this, or ask something else.",
            args.get("name")?
        )),
        _ => None,
    }
}

pub fn error_event(
    reason: ErrorReason,
    code: ErrorCode,
    fallback: String,
    underlying: Option<String>,
    message_id: Option<String>,
) -> SessionEvent {
    SessionEvent::Error(SessionError {
        code,
        message: fallback,
        underlying,
        message_id: message_id.map(MessageId::from),
        retry_after: None,
        message_key: Some(reason),
        message_args: None,
    })
}

impl SessionError {
    pub fn display_message(&self) -> String {
        if let (Some(reason), Some(args)) = (self.message_key, self.message_args.as_ref()) {
            if let Some(sentence) = sentence_with_args(reason, args) {
                return sentence;
            }
        }
        self.message_key
            .and_then(sentence_for)
            .map(str::to_string)
            .unwrap_or_else(|| self.message.clone())
    }
}

#[cfg(test)]
mod sentence_parity_tests {
    use super::*;

    #[test]
    fn every_sentence_matches_apples() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Sources/WhelkKit/Events/SessionErrorCopy.swift");
        let swift = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("Apple's copy file unreadable at {}", path.display()));
        let reasons = [
            ErrorReason::ServerUnreachable,
            ErrorReason::ConnectionDropped,
            ErrorReason::NotAChatStream,
            ErrorReason::ApiKeyRejected,
            ErrorReason::NoChatEndpoint,
            ErrorReason::ModelSlowToRespond,
            ErrorReason::SeatRequired,
            ErrorReason::ServerAnswerUnreadable,
            ErrorReason::AgentAnsweredWithoutSession,
        ];
        for reason in reasons {
            let ours = sentence_for(reason).expect("this build knows this reason");
            assert!(
                swift.contains(ours),
                "{reason:?}: this sentence is not in Apple's copy file, so the two \
                 implementations disagree.\n  ours: {ours}"
            );
        }

        let mut swift_args = BTreeMap::new();
        swift_args.insert("address".to_string(), "\\(address)".to_string());
        swift_args.insert("hub".to_string(), "\\(hub)".to_string());
        swift_args.insert("client".to_string(), "\\(client)".to_string());
        swift_args.insert("status".to_string(), "\\(status)".to_string());
        swift_args.insert("seconds".to_string(), "\\(seconds)".to_string());
        swift_args.insert("attempt".to_string(), "\\(attempt)".to_string());
        swift_args.insert("attempts".to_string(), "\\(attempts)".to_string());
        swift_args.insert("server".to_string(), "\\(server)".to_string());
        let arg_reasons = [
            ErrorReason::ProtocolHubUnknownVersion,
            ErrorReason::ProtocolHubBehind,
            ErrorReason::ProtocolClientBehind,
            ErrorReason::ServerErrorStatus,
            ErrorReason::UpstreamRetrying,
            ErrorReason::NoModelKnown,
        ];
        for reason in arg_reasons {
            let ours =
                sentence_with_args(reason, &swift_args).expect("this build knows this reason");
            assert!(
                swift.contains(&ours),
                "{reason:?}: this interpolated sentence is not in Apple's copy file, so the two \
                 implementations disagree.\n  ours: {ours}"
            );
        }
    }

    #[test]
    fn a_no_model_error_names_the_server_and_keeps_its_sentence() {
        let mut args = BTreeMap::new();
        args.insert("server".to_string(), "mac-studio".to_string());
        let error = SessionError {
            code: ErrorCode::Unknown,
            message: "the fallback text a reader shows when it does not know the reason"
                .to_string(),
            underlying: None,
            message_id: None,
            retry_after: None,
            message_key: Some(ErrorReason::NoModelKnown),
            message_args: Some(args),
        };
        let shown = error.display_message();
        assert!(
            shown.contains("mac-studio"),
            "the server name is filled in: {shown}"
        );
        assert!(
            shown.contains("Choose a model"),
            "the sentence tells the reader what to do: {shown}"
        );
        assert_ne!(
            shown, error.message,
            "the reason wins over the stored fallback text"
        );
        assert!(
            !crate::route_continuity::route_cannot_answer(ErrorReason::NoModelKnown),
            "a no-model turn must not fail over to another route"
        );
    }

    #[test]
    fn a_skew_message_interpolates_its_arguments() {
        let mut args = BTreeMap::new();
        args.insert("address".to_string(), "10.0.0.2:8080".to_string());
        args.insert("hub".to_string(), "1".to_string());
        args.insert("client".to_string(), "2".to_string());
        let shown = sentence_with_args(ErrorReason::ProtocolClientBehind, &args).unwrap();
        assert!(
            shown.contains("10.0.0.2:8080"),
            "the address is interpolated: {shown}"
        );
        assert!(
            shown.contains("Update the app"),
            "the client-behind direction: {shown}"
        );
        assert!(
            !shown.contains('{'),
            "no unfilled placeholder is left: {shown}"
        );
        assert!(
            sentence_with_args(ErrorReason::ProtocolClientBehind, &BTreeMap::new()).is_none(),
            "a missing argument yields None, never a half-rendered sentence"
        );
    }

    #[test]
    fn display_message_renders_a_stored_skew_through_its_arguments() {
        let mut args = BTreeMap::new();
        args.insert("address".to_string(), "10.0.0.2:8080".to_string());
        args.insert("hub".to_string(), "1".to_string());
        args.insert("client".to_string(), "2".to_string());
        let error = SessionError {
            code: ErrorCode::Network,
            message: "the fallback text a reader shows when it does not know the reason"
                .to_string(),
            underlying: None,
            message_id: None,
            retry_after: None,
            message_key: Some(ErrorReason::ProtocolClientBehind),
            message_args: Some(args),
        };
        let shown = error.display_message();
        assert!(
            shown.contains("10.0.0.2:8080"),
            "the address is filled in: {shown}"
        );
        assert!(
            shown.contains("Update the app"),
            "the direction is named: {shown}"
        );
        assert_ne!(
            shown, error.message,
            "the reason wins over the stored fallback text"
        );
    }
}

#[cfg(test)]
mod role_wire_tests {
    use super::*;

    #[test]
    fn every_role_spells_itself_the_way_it_is_stored() {
        for role in [Role::User, Role::Assistant, Role::System, Role::Tool] {
            let stored = serde_json::to_string(&role).expect("a role encodes");
            assert_eq!(
                format!("\"{}\"", role.wire()),
                stored,
                "Role::wire and the stored spelling disagree"
            );
            assert_eq!(
                Role::from_wire(role.wire()),
                Some(role),
                "a role does not survive the round trip"
            );
        }
    }

    #[test]
    fn a_spelling_no_role_has_is_not_guessed_at() {
        assert_eq!(Role::from_wire("moderator"), None);
    }
}

#[cfg(test)]
mod tool_source_wire_tests {
    use super::*;

    fn tier_of(json: &str) -> Option<String> {
        let event: SessionEvent = serde_json::from_str(json).expect("a tool_call_start decodes");
        let SessionEvent::ToolCallStart(start) = event else {
            panic!("expected a tool_call_start");
        };
        start.source.and_then(|source| source.tier)
    }

    #[test]
    fn a_known_tier_decodes() {
        let json = r#"{"type":"tool_call_start","tool_call_id":"t1","message_id":"m1","name":"acmenotes.search","source":{"connector_id":"acmenotes","badged":true,"tier":"verified"}}"#;
        assert_eq!(tier_of(json).as_deref(), Some("verified"));
    }

    #[test]
    fn an_unknown_tier_decodes_rather_than_failing_the_event() {
        let json = r#"{"type":"tool_call_start","tool_call_id":"t1","message_id":"m1","name":"acmenotes.search","source":{"connector_id":"acmenotes","badged":true,"tier":"platinum"}}"#;
        assert_eq!(tier_of(json).as_deref(), Some("platinum"));
    }
}
