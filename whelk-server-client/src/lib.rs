pub mod agents;
pub mod changes;
pub mod chat;
pub mod connector_setup;
pub mod devices;
pub use whelk_core::exposure;
pub mod health;
pub mod managed_policy;
pub mod move_offer;
pub mod overlay;
pub mod session;
pub mod skills;
pub mod sync;
pub mod tools;
pub mod traces;

/// A Whelk Server in a thread, for tests here and in the crates that link
/// this one with the `fake` feature on.
#[cfg(any(test, feature = "fake"))]
pub mod fake;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use whelk_core::event::ErrorReason;
use whelk_core::sse::SseParser;

pub enum HubUpdate {
    Opened,
    Events(Vec<(String, Option<i64>)>),
    Ended(HubStreamEnd),
}

#[derive(Debug, PartialEq, Eq)]
pub enum HubStreamEnd {
    Closed,
    Unreachable {
        detail: String,
    },
    Refused {
        said: String,
    },
    TokenRefused {
        said: Option<String>,
    },
    SeatRequired {
        said: Option<String>,
    },
    ProtocolSkew {
        address: String,
        hub: Option<u32>,
        client: u32,
    },
    SessionGone {
        said: Option<String>,
    },
    NotAnEventStream,
    ServerErrorStatus {
        status: u16,
    },
    ServerAnswerUnreadable,
    AgentAnsweredWithoutSession,
    LoopAlreadyRunning {
        said: Option<String>,
    },
    FrameTooLarge,
}

impl HubStreamEnd {
    pub fn reason(&self) -> Option<ErrorReason> {
        match self {
            HubStreamEnd::Closed => None,
            HubStreamEnd::Unreachable { .. } => Some(ErrorReason::ServerUnreachable),
            HubStreamEnd::Refused { .. } => Some(ErrorReason::AgentRefused),
            HubStreamEnd::TokenRefused { .. } => Some(ErrorReason::ApiKeyRejected),
            HubStreamEnd::SeatRequired { .. } => Some(ErrorReason::SeatRequired),
            HubStreamEnd::ProtocolSkew { hub, client, .. } => Some(match hub {
                None => ErrorReason::ProtocolHubUnknownVersion,
                Some(hub) if hub < client => ErrorReason::ProtocolHubBehind,
                Some(_) => ErrorReason::ProtocolClientBehind,
            }),
            HubStreamEnd::SessionGone { .. } => Some(ErrorReason::AgentRefused),
            HubStreamEnd::LoopAlreadyRunning { .. } => Some(ErrorReason::AgentRefused),
            HubStreamEnd::NotAnEventStream => Some(ErrorReason::NotAChatStream),
            HubStreamEnd::ServerErrorStatus { .. } => Some(ErrorReason::ServerErrorStatus),
            HubStreamEnd::ServerAnswerUnreadable => Some(ErrorReason::ServerAnswerUnreadable),
            HubStreamEnd::AgentAnsweredWithoutSession => {
                Some(ErrorReason::AgentAnsweredWithoutSession)
            }
            HubStreamEnd::FrameTooLarge => Some(ErrorReason::FrameTooLarge),
        }
    }

    pub fn underlying(&self) -> Option<String> {
        match self {
            HubStreamEnd::Unreachable { detail } => Some(detail.clone()),
            HubStreamEnd::Refused { said } => Some(said.clone()),
            HubStreamEnd::TokenRefused { said: Some(said) } => Some(said.clone()),
            HubStreamEnd::SeatRequired { said: Some(said) } => Some(said.clone()),
            HubStreamEnd::SessionGone { said: Some(said) } => Some(said.clone()),
            HubStreamEnd::LoopAlreadyRunning { said: Some(said) } => Some(said.clone()),
            HubStreamEnd::ServerErrorStatus { status } => Some(format!("HTTP {status}")),
            _ => None,
        }
    }

    /// What the server said, for every end that captured a sentence. A 401 or
    /// 403 whose body is one word ("unauthorized") is the status restated, and
    /// the curated rejected-key copy says more; a sentence with a space in it
    /// is the server's own words, and those win.
    pub fn said(&self) -> Option<String> {
        match self {
            HubStreamEnd::Refused { said } => Some(said.clone()),
            HubStreamEnd::SessionGone { said }
            | HubStreamEnd::SeatRequired { said }
            | HubStreamEnd::LoopAlreadyRunning { said } => said.clone(),
            HubStreamEnd::TokenRefused { said } => said.clone().filter(|s| s.contains(' ')),
            _ => None,
        }
    }

    pub fn likely_applied(&self) -> bool {
        matches!(
            self,
            HubStreamEnd::Unreachable { .. } | HubStreamEnd::ServerAnswerUnreadable
        )
    }
}

pub fn subscribe(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    since: Option<i64>,
    updates: Sender<HubUpdate>,
) {
    subscribe_until(
        base_url,
        token,
        member,
        session_id,
        since,
        updates,
        &AtomicBool::new(false),
    );
}

pub fn subscribe_until(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    since: Option<i64>,
    updates: Sender<HubUpdate>,
    stop: &AtomicBool,
) {
    let url = events_url(base_url, session_id, since);
    follow(&url, base_url, token, member, updates, stop);
}

pub fn watch_until(
    base_url: &str,
    token: Option<&str>,
    share: &str,
    since: Option<i64>,
    updates: Sender<HubUpdate>,
    stop: &AtomicBool,
) {
    let url = watch_url(base_url, share, since);
    follow(&url, base_url, token, None, updates, stop);
}

fn follow(
    url: &str,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    updates: Sender<HubUpdate>,
    stop: &AtomicBool,
) {
    let connect = |bearer: Option<&str>| {
        let agent = status_agent();
        let mut request = agent.get(url).header("Accept", "text/event-stream");
        if let Some(bearer) = bearer.filter(|t| !t.trim().is_empty()) {
            request = request.header("Authorization", &format!("Bearer {bearer}"));
        }
        with_local_timezone(request).call()
    };

    let mut outcome = connect(token);
    let refused = matches!(
        &outcome,
        Ok(response) if whelk_core::seat_report::seat_is_refusal(response.status().as_u16())
    );
    if refused && has_other_credential(token, member) {
        outcome = connect(member);
    }

    let mut response = match outcome {
        Ok(response) => response,
        Err(error) => {
            let _ = updates.send(HubUpdate::Ended(HubStreamEnd::Unreachable {
                detail: error.to_string(),
            }));
            return;
        }
    };

    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let body = response.body_mut().read_to_string().unwrap_or_default();
        let end = refusal_from_response(status, &serde_json::from_str(&body).unwrap_or_default());
        let _ = updates.send(HubUpdate::Ended(name_skew_if_any(
            end,
            base_url,
            member.or(token),
        )));
        return;
    }

    if updates.send(HubUpdate::Opened).is_err() {
        return;
    }
    let mut parser = SseParser::new();
    let mut cursor: Option<i64> = None;
    let mut carried_data = false;
    let chunks = watch_body(response.into_body().into_reader());
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let chunk = match chunks.recv_timeout(SILENCE_IS_A_DROP) {
            Ok(Ok(chunk)) if chunk.is_empty() => break,
            Ok(Ok(chunk)) => chunk,
            Ok(Err(error)) => {
                let _ = send_events(&updates, parser.finish(), &mut cursor, &mut carried_data);
                let _ = updates.send(HubUpdate::Ended(HubStreamEnd::Unreachable {
                    detail: error.to_string(),
                }));
                return;
            }
            Err(_) => {
                let _ = send_events(&updates, parser.finish(), &mut cursor, &mut carried_data);
                let _ = updates.send(HubUpdate::Ended(HubStreamEnd::Unreachable {
                    detail: format!(
                        "the server sent nothing for {}s, not even a keepalive",
                        SILENCE_IS_A_DROP.as_secs()
                    ),
                }));
                return;
            }
        };
        let read = chunk.len();
        let frames = parser.feed(&chunk[..read]);
        if send_events(&updates, frames, &mut cursor, &mut carried_data).is_err() {
            return;
        }
        if parser.overflowed() {
            let _ = updates.send(HubUpdate::Ended(HubStreamEnd::FrameTooLarge));
            return;
        }
    }

    let _ = send_events(&updates, parser.finish(), &mut cursor, &mut carried_data);
    let _ = updates.send(HubUpdate::Ended(if carried_data {
        HubStreamEnd::Closed
    } else {
        HubStreamEnd::NotAnEventStream
    }));
}

fn send_events(
    updates: &Sender<HubUpdate>,
    frames: Vec<whelk_core::sse::ServerSentEvent>,
    cursor: &mut Option<i64>,
    carried_data: &mut bool,
) -> Result<(), ()> {
    let events = collect(frames, cursor);
    if events.is_empty() {
        return Ok(());
    }
    *carried_data = true;
    updates.send(HubUpdate::Events(events)).map_err(|_| ())
}

fn collect(
    frames: Vec<whelk_core::sse::ServerSentEvent>,
    cursor: &mut Option<i64>,
) -> Vec<(String, Option<i64>)> {
    let mut events = Vec::new();
    for frame in frames {
        if let Some(seq) = frame
            .last_event_id
            .as_deref()
            .and_then(|id| id.parse().ok())
        {
            *cursor = Some(seq);
        }
        if frame.data.trim().is_empty() {
            continue;
        }
        events.push((frame.data, *cursor));
    }
    events
}

#[allow(clippy::too_many_arguments)]
pub fn create_session(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    workspace: &str,
    model: &str,
    model_endpoint: Option<&str>,
    system_prompt: Option<&str>,
    session_path: &str,
) -> Result<String, HubStreamEnd> {
    create_session_with_policy(
        base_url,
        token,
        member,
        workspace,
        model,
        model_endpoint,
        system_prompt,
        None,
        session_path,
    )
}

/// `create_session` with the person's approval ladder (RD-914): one of
/// `APPROVAL_RUNGS`, or `None` for the server's default, which is
/// `DEFAULT_APPROVAL_RUNG`. The server refuses any other word with `400`, and
/// that refusal is read for its sentence.
#[allow(clippy::too_many_arguments)]
pub fn create_session_with_policy(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    workspace: &str,
    model: &str,
    model_endpoint: Option<&str>,
    system_prompt: Option<&str>,
    policy: Option<&str>,
    session_path: &str,
) -> Result<String, HubStreamEnd> {
    create_session_naming(
        base_url,
        token,
        member,
        &SessionAsk {
            workspace,
            model,
            model_endpoint,
            system_prompt,
            policy,
            mcp_servers: &[],
            skills: &[],
            git: None,
        },
        session_path,
    )
}

pub const APPROVAL_RUNGS: [&str; 4] =
    ["every_action", "writes", "leaves_workspace", "network_only"];

pub const DEFAULT_APPROVAL_RUNG: &str = "leaves_workspace";

pub fn approval_rung(wire: &str) -> Option<&'static str> {
    APPROVAL_RUNGS.into_iter().find(|rung| *rung == wire.trim())
}

pub fn approval_rung_title(rung: &str) -> &'static str {
    match rung {
        "every_action" => "Every action",
        "writes" => "Every change",
        "leaves_workspace" => "Leaving the workspace",
        _ => "Reaching the network",
    }
}

pub fn approval_rung_meaning(rung: &str) -> &'static str {
    match rung {
        "every_action" => "Every tool call asks first, reads included.",
        "writes" => "Reads run. Each edit, command and network call asks first.",
        "leaves_workspace" => {
            "Reads, edits, builds and tests in the workspace run. A command, a path outside it, \
             or the network asks first."
        }
        _ => "Everything on this server runs. Only a call that reaches the network asks first.",
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SessionAsk<'a> {
    pub workspace: &'a str,
    pub model: &'a str,
    pub model_endpoint: Option<&'a str>,
    pub system_prompt: Option<&'a str>,
    pub policy: Option<&'a str>,
    pub mcp_servers: &'a [String],
    pub skills: &'a [String],
    pub git: Option<GitAsk<'a>>,
}

/// A repo for the server to clone at mint, in place of a workspace path.
#[derive(Debug, Clone, Copy)]
pub struct GitAsk<'a> {
    pub remote: &'a str,
    pub base: &'a str,
    pub branch: &'a str,
}

pub fn session_body(ask: &SessionAsk) -> serde_json::Value {
    whelk_core::hub_wire::hub_session_body(&whelk_core::hub_wire::HubSessionAsk {
        workspace: ask.workspace.to_string(),
        model: ask.model.to_string(),
        model_endpoint: ask.model_endpoint.map(str::to_string),
        system_prompt: ask.system_prompt.map(str::to_string),
        policy: ask.policy.map(str::to_string),
        mcp_servers: ask.mcp_servers.to_vec(),
        skills: ask.skills.to_vec(),
        git: ask.git.map(|git| whelk_core::hub_wire::HubGitSource {
            remote: git.remote.to_string(),
            base: git.base.to_string(),
            branch: git.branch.to_string(),
        }),
    })
}

pub fn create_session_naming(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    ask: &SessionAsk,
    session_path: &str,
) -> Result<String, HubStreamEnd> {
    if let Some(blocked) = mint_precheck(base_url, member.or(token)) {
        return Err(blocked);
    }
    let body = session_body(ask);
    let value = retry_credentials(token, member, |bearer| {
        post_reading_refusals(base_url, bearer, session_path, &body)
    })?;
    value
        .get("session_id")
        .and_then(|id| id.as_str())
        .map(str::to_string)
        .ok_or(HubStreamEnd::AgentAnsweredWithoutSession)
}

/// Create a session from a caller-built body, for a remote coding run that
/// carries a git source, a clone grant, an egress allowlist and an MCP grant.
/// The body is the POST /session request, and the server validates it.
pub fn create_run(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    body: &serde_json::Value,
    session_path: &str,
) -> Result<String, HubStreamEnd> {
    if let Some(blocked) = mint_precheck(base_url, member.or(token)) {
        return Err(blocked);
    }
    let value = retry_credentials(token, member, |bearer| {
        post_reading_refusals(base_url, bearer, session_path, body)
    })?;
    value
        .get("session_id")
        .and_then(|id| id.as_str())
        .map(str::to_string)
        .ok_or(HubStreamEnd::AgentAnsweredWithoutSession)
}

pub use whelk_core::hub_wire::{HubSessionGroup, HubSessionSummary};

pub fn list_sessions(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<Vec<HubSessionSummary>, HubStreamEnd> {
    let body = get_session(base_url, token, member, "sessions")?;
    whelk_core::hub_wire::hub_sessions(body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub use whelk_core::hub_wire::{HubAway, HubAwayItem};

/// The while-you-were-away summary since this device's last visit (WHK-1913).
pub fn while_away(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    since: Option<i64>,
) -> Result<HubAway, HubStreamEnd> {
    let path = match since {
        Some(ms) => format!("away?since={ms}"),
        None => "away".to_string(),
    };
    let body = get_session(base_url, token, member, &path)?;
    whelk_core::hub_wire::hub_away(body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

/// The sessions as nested groups: each top-level session with its subagents,
/// sorted by status with the ones that wait for you first (WHK-1862).
pub fn list_session_groups(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<Vec<HubSessionGroup>, HubStreamEnd> {
    let body = get_session(base_url, token, member, "sessions")?;
    whelk_core::hub_wire::hub_session_groups(body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub fn send_turn(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    text: &str,
    images: &[String],
    queue_id: Option<&str>,
) -> Result<TurnSent, HubStreamEnd> {
    let body = turn_body(session_id, text, images, queue_id);
    let path = format!("session/{}/message", encode(session_id));
    with_member_retry(base_url, token, member, |bearer| {
        post(base_url, bearer, &path, &body)
    })
    .map(|answer| TurnSent {
        images_withheld: whelk_core::hub_wire::hub_images_withheld(answer.to_string()),
    })
}

fn turn_body(
    session_id: &str,
    text: &str,
    images: &[String],
    queue_id: Option<&str>,
) -> serde_json::Value {
    core_body(whelk_core::hub_wire::hub_message_call(
        session_id.to_string(),
        text.to_string(),
        queue_id.map(str::to_string),
        Some(queue_id.map_or_else(prompt_id, str::to_string)),
        images.to_vec(),
        0,
    ))
}

pub fn prompt_id() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|it| it.as_nanos())
        .unwrap_or(0);
    format!("u{now:x}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TurnSent {
    pub images_withheld: bool,
}

pub use whelk_core::hub_wire::{CouncilSeatOption, HubCouncilSeat};

/// The seats a council could fan to on this session (WHK-608).
pub fn council_seats(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<Vec<CouncilSeatOption>, HubStreamEnd> {
    let path = format!("session/{}/council/seats", encode(session_id));
    let body = get_session(base_url, token, member, &path)?;
    Ok(whelk_core::hub_wire::parse_council_seats(body))
}

/// Start a council on this session (WHK-608): fan the prompt to the picked
/// seats, review, and synthesize. The server emits the stages into the tail.
#[allow(clippy::too_many_arguments)]
pub fn start_council(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    text: &str,
    seats: Vec<HubCouncilSeat>,
    review: bool,
    chairman: Option<String>,
) -> Result<(), HubStreamEnd> {
    let body = core_body(whelk_core::hub_wire::hub_council_call(
        session_id.to_string(),
        text.to_string(),
        seats,
        review,
        chairman,
    ));
    let path = format!("session/{}/council", encode(session_id));
    with_member_retry(base_url, token, member, |bearer| {
        post(base_url, bearer, &path, &body)
    })
    .map(|_| ())
}

pub fn set_session_model(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    model: &str,
) -> Result<(), HubStreamEnd> {
    let path = format!("session/{}/model", encode(session_id));
    with_member_retry(base_url, token, member, |bearer| {
        post(
            base_url,
            bearer,
            &path,
            &serde_json::json!({ "model": model }),
        )
    })
    .map(|_| ())
}

pub fn answer_permission(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    request_id: &str,
    option_id: &str,
) -> Result<(), HubStreamEnd> {
    let body = serde_json::json!({ "option_id": option_id });
    let path = format!(
        "session/{}/permissions/{}",
        encode(session_id),
        encode(request_id)
    );
    with_member_retry(base_url, token, member, |bearer| {
        post(base_url, bearer, &path, &body).map(|_| ())
    })
}

static LOCAL_TIMEZONE: std::sync::Mutex<Option<(String, i64)>> = std::sync::Mutex::new(None);

pub fn set_local_timezone(zone: String, offset_minutes: i64) {
    if zone.trim().is_empty() {
        return;
    }
    if let Ok(mut slot) = LOCAL_TIMEZONE.lock() {
        *slot = Some((zone, offset_minutes));
    }
}

pub fn local_timezone() -> Option<(String, i64)> {
    LOCAL_TIMEZONE.lock().ok().and_then(|slot| slot.clone())
}

static LOCAL_UNITS: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The resolved unit system ("metric" or "imperial"), set by the client from
/// its device measurement system and any override (WHK-1806). It rides every
/// request as `x-whelk-units`, the same path the timezone takes.
pub fn set_local_units(wire: String) {
    let wire = wire.trim();
    if wire.is_empty() || wire == "system" {
        return;
    }
    if let Ok(mut slot) = LOCAL_UNITS.lock() {
        *slot = Some(wire.to_string());
    }
}

pub fn local_units() -> Option<String> {
    LOCAL_UNITS.lock().ok().and_then(|slot| slot.clone())
}

/// Whether the POSIX locale environment asks for US (imperial) measurements.
/// glibc marks the US measurement locale, but from the environment a client
/// sees only the locale name, and the US is the imperial-default locale that
/// matters here (WHK-1806).
pub fn device_imperial_from_env() -> bool {
    for key in ["LC_MEASUREMENT", "LC_ALL", "LANG"] {
        match std::env::var(key) {
            Ok(value) if !value.trim().is_empty() => {
                let value = value.trim();
                return value.starts_with("en_US") || value.contains("_US");
            }
            _ => {}
        }
    }
    false
}

/// Resolve a stored unit choice against the device locale and send it on every
/// request. A Rust client (Linux, Terminal) calls this at startup, and again
/// when the person changes the setting. `None` means no override, so the
/// device locale decides.
pub fn apply_unit_system(stored_choice: Option<String>) {
    let choice = whelk_core::unit_system::unit_system_from_wire(stored_choice);
    let resolved = whelk_core::unit_system::resolve_unit_system(choice, device_imperial_from_env());
    set_local_units(whelk_core::unit_system::unit_system_wire(resolved));
}

fn with_local_timezone<B>(request: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
    let request = match local_timezone() {
        Some((zone, offset)) => request
            .header("x-whelk-timezone", &zone)
            .header("x-whelk-tz-offset-min", &offset.to_string()),
        None => request,
    };
    match local_units() {
        Some(units) => request.header("x-whelk-units", &units),
        None => request,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn arm_loop(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    prompt: &str,
    max_iterations: u32,
    done_marker: Option<&str>,
    max_spend_micros: Option<u64>,
) -> Result<(), HubStreamEnd> {
    let mut body = serde_json::json!({
        "prompt": prompt,
        "max_iterations": max_iterations,
    });
    if let Some(marker) = done_marker.filter(|marker| !marker.trim().is_empty()) {
        body["done_marker"] = serde_json::Value::String(marker.to_string());
    }
    if let Some(cap) = max_spend_micros {
        body["max_spend_micros"] = serde_json::Value::from(cap);
    }
    let path = format!("session/{}/loop", encode(session_id));
    with_member_retry(base_url, token, member, |bearer| {
        post(base_url, bearer, &path, &body)
    })
    .map(|_| ())
}

/// Arm an unattended loop for a remote coding run, with the run's budget of
/// iterations, spend and tokens.
#[allow(clippy::too_many_arguments)]
pub fn arm_run_loop(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    prompt: &str,
    max_iterations: u32,
    max_spend_micros: Option<u64>,
    max_tokens: Option<u64>,
) -> Result<(), HubStreamEnd> {
    let mut body = serde_json::json!({
        "prompt": prompt,
        "max_iterations": max_iterations,
    });
    if let Some(cap) = max_spend_micros {
        body["max_spend_micros"] = serde_json::Value::from(cap);
    }
    if let Some(tokens) = max_tokens {
        body["max_tokens"] = serde_json::Value::from(tokens);
    }
    let path = format!("session/{}/loop", encode(session_id));
    with_member_retry(base_url, token, member, |bearer| {
        post(base_url, bearer, &path, &body)
    })
    .map(|_| ())
}

pub fn stop_loop(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<bool, HubStreamEnd> {
    let path = format!("session/{}/loop/stop", encode(session_id));
    let answer = with_member_retry(base_url, token, member, |bearer| {
        post(base_url, bearer, &path, &serde_json::json!({}))
    })?;
    Ok(whelk_core::hub_wire::hub_loop_stopped(answer.to_string()))
}

/// Stops the turn in flight, and rejects any permission it was parked on.
pub fn abort_turn(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<(), HubStreamEnd> {
    let path = format!("session/{}/abort", encode(session_id));
    with_member_retry(base_url, token, member, |bearer| {
        post(base_url, bearer, &path, &serde_json::json!({}))
    })
    .map(|_| ())
}

pub use whelk_core::hub_wire::HubCheckpoint as Checkpoint;

pub fn list_checkpoints(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<Vec<Checkpoint>, HubStreamEnd> {
    let body = get_session(
        base_url,
        token,
        member,
        &format!("session/{}/checkpoints", encode(session_id)),
    )?;
    whelk_core::hub_wire::hub_checkpoints(body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub fn rewind(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    index: usize,
) -> Result<(), HubStreamEnd> {
    let path = format!("session/{}/rewind", encode(session_id));
    with_member_retry(base_url, token, member, |bearer| {
        post(
            base_url,
            bearer,
            &path,
            &serde_json::json!({ "index": index }),
        )
    })
    .map(|_| ())
}

/// Ends the session on the server. `Ok(false)` is a session the server no
/// longer held, which is the same outcome by another road.
pub use whelk_core::watch_link::{decode_watch_link, encode_watch_link, watch_servers, WatchLink};

pub fn share_session(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<String, HubStreamEnd> {
    let path = format!("session/{}/share", encode(session_id));
    let answer = with_member_retry(base_url, token, member, |bearer| {
        post_reading_refusals(base_url, bearer, &path, &serde_json::json!({}))
    })?;
    whelk_core::hub_wire::parse_hub_share(answer.to_string())
        .ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub fn unshare_session(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<bool, HubStreamEnd> {
    let path = format!("session/{}/share", encode(session_id));
    let answer = with_member_retry(base_url, token, member, |bearer| {
        delete_reading_refusals(base_url, bearer, &path)
    })?;
    Ok(answer["revoked"].as_bool().unwrap_or(false))
}

pub fn watch_summary(
    base_url: &str,
    token: Option<&str>,
    share: &str,
) -> Result<HubSessionSummary, HubStreamEnd> {
    let body = get(
        &status_agent(),
        base_url,
        token,
        &format!("watch/{}", encode(share)),
    )?;
    whelk_core::hub_wire::parse_hub_watch(body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub fn end_session(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<bool, HubStreamEnd> {
    let path = format!("session/{}", encode(session_id));
    let answer = with_member_retry(base_url, token, member, |bearer| {
        delete_reading_refusals(base_url, bearer, &path)
    })?;
    Ok(answer["torn_down"].as_bool().unwrap_or(false))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleStatus {
    pub active: bool,
    pub interval_secs: Option<u64>,
    pub max_iterations: Option<u32>,
}

pub fn schedule_status(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<ScheduleStatus, HubStreamEnd> {
    let body = get_session(
        base_url,
        token,
        member,
        &format!("session/{}/schedule", encode(session_id)),
    )?;
    let value: serde_json::Value =
        serde_json::from_str(&body).map_err(|_| HubStreamEnd::ServerAnswerUnreadable)?;
    Ok(ScheduleStatus {
        active: value["active"].as_bool().unwrap_or(false),
        interval_secs: value["interval_secs"].as_u64(),
        max_iterations: value["max_iterations"].as_u64().map(|n| n as u32),
    })
}

/// Arms a schedule: `prompt` every `interval_secs`, `max_iterations` turns per
/// run (the server's default is one). The server answers 409 when one is
/// already set, which arrives as its own sentence.
pub fn set_schedule(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    interval_secs: u64,
    prompt: &str,
    max_iterations: Option<u32>,
) -> Result<(), HubStreamEnd> {
    let path = format!("session/{}/schedule", encode(session_id));
    let mut body = serde_json::json!({ "interval_secs": interval_secs, "prompt": prompt });
    if let Some(max) = max_iterations {
        body["max_iterations"] = serde_json::json!(max);
    }
    with_member_retry(base_url, token, member, |bearer| {
        post(base_url, bearer, &path, &body)
    })
    .map(|_| ())
}

/// Cancels the schedule. `Ok(false)` when none was set.
pub fn clear_schedule(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<bool, HubStreamEnd> {
    let path = format!("session/{}/schedule", encode(session_id));
    let answer = with_member_retry(base_url, token, member, |bearer| {
        delete_reading_refusals(base_url, bearer, &path)
    })?;
    Ok(answer["cancelled"].as_bool().unwrap_or(false))
}

pub use whelk_core::hub_wire::HubLoopStatus as LoopStatus;

pub fn loop_status(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<LoopStatus, HubStreamEnd> {
    let body = get_session(
        base_url,
        token,
        member,
        &format!("session/{}/loop", encode(session_id)),
    )?;
    whelk_core::hub_wire::hub_loop_status(body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

/// The loop status as the server's raw JSON, for a remote coding run to read
/// its metering and stop reason without the typed projection.
pub fn loop_status_raw(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<serde_json::Value, HubStreamEnd> {
    let body = get_session(
        base_url,
        token,
        member,
        &format!("session/{}/loop", encode(session_id)),
    )?;
    serde_json::from_str(&body).map_err(|_| HubStreamEnd::ServerAnswerUnreadable)
}

pub use whelk_core::hub_wire::HubMcpServer as NamedMcpServer;

pub fn mcp_servers(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<Vec<NamedMcpServer>, HubStreamEnd> {
    let body = get_session(base_url, token, member, "mcp/servers")?;
    whelk_core::hub_wire::hub_mcp_servers(body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub fn picked_mcp_servers(servers: &[NamedMcpServer], picked: &[String]) -> Vec<String> {
    whelk_core::hub_wire::hub_picked_mcp_servers(servers.to_vec(), picked.to_vec())
}

pub use whelk_core::hub_wire::HubWorkspace as KnownWorkspace;

pub fn workspaces(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<Vec<KnownWorkspace>, HubStreamEnd> {
    let body = get_session(base_url, token, member, "workspaces")?;
    whelk_core::hub_wire::hub_workspaces(body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

#[derive(Debug, Clone)]
pub struct Connector {
    pub id: String,
    pub display_name: String,
    pub badged: bool,
    pub egress: whelk_core::connector_egress::ConnectorEgress,
    pub enabled: bool,
    pub auth: String,
    pub cost_micros: Option<u64>,
    pub access: Option<String>,
}

pub fn set_access(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    connector_id: &str,
    access: &str,
) -> Result<(), HubStreamEnd> {
    let path = format!("connectors/{}/access", encode(connector_id));
    with_member_retry(base_url, token, member, |bearer| {
        post(
            base_url,
            bearer,
            &path,
            &serde_json::json!({ "access": access }),
        )
    })
    .map(|_| ())
}

pub struct ConnectorCatalog {
    pub connectors: Vec<Connector>,
    pub unreadable: usize,
}

pub fn auth_url(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    connector_id: &str,
) -> Result<String, HubStreamEnd> {
    let body = get_session(
        base_url,
        token,
        member,
        &format!("connectors/{}/auth/where", encode(connector_id)),
    )?;
    whelk_core::hub_wire::hub_auth_url(body, base_url.to_string())
        .ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub fn connectors(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<ConnectorCatalog, HubStreamEnd> {
    let body = get_session(
        base_url,
        token,
        member,
        &format!("session/{}/connectors", encode(session_id)),
    )?;
    catalog_from(&body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enrollment {
    pub address: String,
    pub prefix: String,
    pub server_public_key: String,
    pub server_endpoint: String,
    pub reach: String,
    pub config: String,
}

pub fn enroll_on_overlay(
    base_url: &str,
    token: Option<&str>,
    device_id: &str,
    public_key: &str,
) -> Result<Enrollment, HubStreamEnd> {
    let value = post_reading_refusals(
        base_url,
        token,
        "net/peers",
        &serde_json::json!({ "device_id": device_id, "public_key": public_key }),
    )?;
    enrollment_from(&value).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub fn open_overlay_port(base_url: &str, token: Option<&str>) -> Result<String, HubStreamEnd> {
    let value = post(
        base_url,
        token,
        "net/peers/reachability",
        &serde_json::json!({}),
    )?;
    if value["opened"].as_bool().unwrap_or(false) {
        let port = value["port"].as_str().unwrap_or("the port");
        let how = value["how"].as_str().unwrap_or("the router");
        return Ok(format!(
            "{how} opened {port}, so this server can be reached from outside."
        ));
    }
    Ok(value["error"]
        .as_str()
        .unwrap_or("the router was asked and said nothing this understands.")
        .to_string())
}

pub fn leave_overlay(
    base_url: &str,
    token: Option<&str>,
    device_id: &str,
) -> Result<(), HubStreamEnd> {
    delete(base_url, token, &format!("net/peers/{}", encode(device_id)))
}

pub(crate) fn enrollment_from(value: &serde_json::Value) -> Option<Enrollment> {
    let text = |key: &str| value[key].as_str().map(str::to_string);
    let enrollment = Enrollment {
        address: text("address")?,
        prefix: text("prefix")?,
        server_public_key: text("server_public_key")?,
        server_endpoint: text("server_endpoint")?,
        reach: text("reach").unwrap_or_else(|| "solo".to_string()),
        config: text("config")?,
    };
    enrollment_is_wellformed(&enrollment).then_some(enrollment)
}

pub fn enrollment_is_wellformed(enrollment: &Enrollment) -> bool {
    whelk_core::overlay_address_is_wellformed(enrollment.address.clone())
        && whelk_core::overlay_public_key_is_wellformed(enrollment.server_public_key.clone())
        && whelk_core::overlay_endpoint_is_wellformed(enrollment.server_endpoint.clone())
        && matches!(enrollment.reach.as_str(), "solo" | "family" | "team")
}

pub fn auth_sentence(auth: &str) -> String {
    match auth {
        "not_required" => "Ready. It signs in to nothing.".to_string(),
        "connected" => "Connected.".to_string(),
        "needs_auth" => "Sign in to it on the server before using it.".to_string(),
        "needs_setup" => {
            "The server has no client id for it yet, so whoever runs the server has to register it."
                .to_string()
        }
        "error" => "The server could not read its credentials. Sign in to it again on the server."
            .to_string(),
        other => {
            format!("The server reports its state as \"{other}\", which this build does not know.")
        }
    }
}

pub fn allowed_by(
    catalog: ConnectorCatalog,
    policy: &whelk_core::policy::TeamPolicy,
) -> ConnectorCatalog {
    ConnectorCatalog {
        connectors: catalog
            .connectors
            .into_iter()
            .filter(|connector| {
                whelk_core::policy::policy_allows_connector(policy.clone(), connector.id.clone())
            })
            .collect(),
        unreadable: catalog.unreadable,
    }
}

fn catalog_from(body: &str) -> Option<ConnectorCatalog> {
    let parsed = whelk_core::hub_wire::hub_connectors(body.to_string())?;
    let rows = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| value["connectors"].as_array().map(Vec::len))
        .unwrap_or(0);
    Some(ConnectorCatalog {
        unreadable: rows - parsed.len(),
        connectors: parsed
            .into_iter()
            .map(|row| Connector {
                egress: row.egress.map_or(
                    whelk_core::connector_egress::ConnectorEgress::Unknown,
                    |egress| {
                        whelk_core::connector_egress::connector_egress_from_wire(
                            egress.policy,
                            egress.hosts,
                        )
                    },
                ),
                id: row.id,
                display_name: row.display_name,
                badged: row.badged,
                enabled: row.enabled,
                auth: row.auth,
                cost_micros: row.cost_micros,
                access: row.access,
            })
            .collect(),
    })
}

fn core_body(call: whelk_core::hub_wire::HubCall) -> serde_json::Value {
    call.body
        .and_then(|body| serde_json::from_str(&body).ok())
        .unwrap_or(serde_json::Value::Null)
}

pub fn set_connector(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    connector_id: &str,
    enabled: bool,
) -> Result<(), HubStreamEnd> {
    let path = format!(
        "session/{}/connectors/{}",
        encode(session_id),
        encode(connector_id)
    );
    with_member_retry(base_url, token, member, |bearer| {
        post(
            base_url,
            bearer,
            &path,
            &serde_json::json!({ "enabled": enabled }),
        )
    })
    .map(|_| ())
}

#[allow(clippy::too_many_arguments)]
pub fn verdict(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    message_id: &str,
    verdict: &str,
    correction: Option<&str>,
    prompt: Option<&str>,
) -> Result<(), HubStreamEnd> {
    let path = format!("session/{}/verdict", encode(session_id));
    let mut body = serde_json::json!({ "message_id": message_id, "verdict": verdict });
    if let Some(correction) = correction {
        body["correction"] = serde_json::Value::String(correction.to_string());
    }
    if let Some(prompt) = prompt {
        body["prompt"] = serde_json::Value::String(prompt.to_string());
    }
    with_member_retry(base_url, token, member, |bearer| {
        post(base_url, bearer, &path, &body)
    })
    .map(|_| ())
}

pub fn ack_session(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    seq: i64,
) -> Result<(), HubStreamEnd> {
    let path = format!("session/{}/ack", encode(session_id));
    with_member_retry(base_url, token, member, |bearer| {
        post(base_url, bearer, &path, &serde_json::json!({ "seq": seq }))
    })
    .map(|_| ())
}

pub fn diff(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<String, HubStreamEnd> {
    diff_with_reason(base_url, token, member, session_id).map(|(diff, _)| diff)
}

/// The workspace's uncommitted diff, and, when it is empty for a reason other
/// than nothing having changed (no git, not a repository), the server's
/// sentence for that reason.
pub fn diff_with_reason(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) -> Result<(String, Option<String>), HubStreamEnd> {
    let body = get_session(
        base_url,
        token,
        member,
        &format!("session/{}/diff", encode(session_id)),
    )?;
    Ok(parse_diff_body(&body))
}

fn parse_diff_body(body: &str) -> (String, Option<String>) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return (
            String::new(),
            Some("the server's answer was not a diff envelope".to_string()),
        );
    };
    let diff = value["diff"].as_str().unwrap_or_default().to_string();
    let reason = value["reason"].as_str().map(str::to_string);
    (diff, reason)
}

#[cfg(test)]
mod diff_tests {
    use super::parse_diff_body;

    #[test]
    fn the_envelope_is_unwrapped_and_a_reason_survives() {
        assert_eq!(
            parse_diff_body(r#"{"diff":"--- a\n+++ b\n"}"#),
            ("--- a\n+++ b\n".to_string(), None)
        );
        assert_eq!(
            parse_diff_body(r#"{"diff":"","reason":"no git"}"#),
            (String::new(), Some("no git".to_string()))
        );
        assert_eq!(parse_diff_body("not json").0, "");
    }
}

pub fn hub_catalog(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<Vec<Connector>, HubStreamEnd> {
    let body = get_session(base_url, token, member, "connectors")?;
    catalog_from(&body)
        .map(|catalog| catalog.connectors)
        .ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedModel {
    pub id: String,
    pub cloud: bool,
}

pub fn served_models(
    base_url: &str,
    token: Option<&str>,
) -> Result<Vec<ServedModel>, HubStreamEnd> {
    served_models_on(&status_agent(), base_url, token)
}

pub fn served_models_probe(
    base_url: &str,
    token: Option<&str>,
) -> Result<Vec<ServedModel>, HubStreamEnd> {
    served_models_on(&probe_agent(), base_url, token)
}

fn served_models_on(
    agent: &ureq::Agent,
    base_url: &str,
    token: Option<&str>,
) -> Result<Vec<ServedModel>, HubStreamEnd> {
    let body = get(agent, base_url, token, "v1/models")?;
    let value: serde_json::Value =
        serde_json::from_str(&body).map_err(|_| HubStreamEnd::ServerAnswerUnreadable)?;
    Ok(served_models_from(&value))
}

/// The chat list, with the `whelk/<task>` routes kept: on a Whelk Server a
/// route is a model to pick, and the server does the routing (RD-895). The
/// partner picker keeps `served_models`, which drops them, because a grant
/// names a concrete model.
pub fn served_routes_probe(
    base_url: &str,
    token: Option<&str>,
) -> Result<Vec<ServedModel>, HubStreamEnd> {
    let body = get(&probe_agent(), base_url, token, "v1/models")?;
    let value: serde_json::Value =
        serde_json::from_str(&body).map_err(|_| HubStreamEnd::ServerAnswerUnreadable)?;
    Ok(served_models_from_with(&value, true))
}

fn served_models_from(value: &serde_json::Value) -> Vec<ServedModel> {
    served_models_from_with(value, false)
}

fn served_models_from_with(value: &serde_json::Value, keep_routes: bool) -> Vec<ServedModel> {
    value["data"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let id = entry["id"].as_str()?;
                    if id.starts_with("whelk/") && !keep_routes {
                        return None;
                    }
                    let cloud = entry["whelk_exposure"].as_str() == Some("cloud");
                    Some(ServedModel {
                        id: id.to_string(),
                        cloud,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn mint_partner_grant(
    base_url: &str,
    token: Option<&str>,
    partner: &str,
    allowed_models: &[String],
    rate_per_min: u32,
    expires_seconds: i64,
    renewable: bool,
) -> Result<String, HubStreamEnd> {
    let body = partner_grant_body(
        partner,
        allowed_models,
        rate_per_min,
        expires_seconds,
        renewable,
    );
    let answer = post_reading_refusals(base_url, token, "partner/grant", &body)?;
    answer["grant"]
        .as_str()
        .map(str::to_string)
        .ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatInviteMade {
    pub code: String,
    pub link: String,
}

pub fn make_seat_invite(
    base_url: &str,
    token: Option<&str>,
) -> Result<SeatInviteMade, HubStreamEnd> {
    let answer = post_reading_refusals(base_url, token, "roster/invite", &serde_json::json!({}))?;
    let code = answer["code"]
        .as_str()
        .filter(|code| !code.is_empty())
        .ok_or(HubStreamEnd::ServerAnswerUnreadable)?
        .to_string();
    let link = whelk_core::seat_invite::encode_seat_invite(whelk_core::seat_invite::SeatInvite {
        url: base_url.trim_end_matches('/').to_string(),
        code: code.clone(),
        label: None,
    });
    Ok(SeatInviteMade { code, link })
}

pub fn join_failure_sentence(error: &whelk_core::seat_report::SeatError) -> String {
    match error {
        whelk_core::seat_report::SeatError::Refused { status, .. }
            if (400..500).contains(status)
                && !whelk_core::seat_report::seat_is_refusal(*status) =>
        {
            "That invite is refused or has expired. Ask whoever runs the server for a new invite."
                .to_string()
        }
        other => other.sentence(),
    }
}

fn partner_grant_body(
    partner: &str,
    allowed_models: &[String],
    rate_per_min: u32,
    expires_seconds: i64,
    renewable: bool,
) -> serde_json::Value {
    serde_json::json!({
        "partner": partner,
        "allowed_models": allowed_models,
        "rate_per_min": rate_per_min,
        "expires_seconds": expires_seconds,
        "renewable": renewable,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenewableGrant {
    pub id: String,
    pub partner: String,
    pub allowed_models: Vec<String>,
    pub expires_at: i64,
}

pub fn renewable_partner_grants(
    base_url: &str,
    token: Option<&str>,
) -> Result<Vec<RenewableGrant>, HubStreamEnd> {
    let body = get(&status_agent(), base_url, token, "partner/grants")?;
    let value: serde_json::Value =
        serde_json::from_str(&body).map_err(|_| HubStreamEnd::ServerAnswerUnreadable)?;
    Ok(renewable_grants_from(&value))
}

fn renewable_grants_from(value: &serde_json::Value) -> Vec<RenewableGrant> {
    value["grants"]
        .as_array()
        .map(|grants| {
            grants
                .iter()
                .filter_map(|grant| {
                    Some(RenewableGrant {
                        id: grant["id"].as_str()?.to_string(),
                        partner: grant["partner"].as_str().unwrap_or_default().to_string(),
                        allowed_models: grant["allowed_models"]
                            .as_array()
                            .map(|models| {
                                models
                                    .iter()
                                    .filter_map(|model| model.as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        expires_at: grant["expires_at"].as_i64().unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn revoke_partner_grant(
    base_url: &str,
    token: Option<&str>,
    id: &str,
) -> Result<(), HubStreamEnd> {
    delete(base_url, token, &format!("partner/grants/{id}"))
}

fn post(
    base_url: &str,
    token: Option<&str>,
    path: &str,
    body: &serde_json::Value,
) -> Result<serde_json::Value, HubStreamEnd> {
    post_reading_refusals(base_url, token, path, body)
}

fn delete(base_url: &str, token: Option<&str>, path: &str) -> Result<(), HubStreamEnd> {
    delete_reading_refusals(base_url, token, path).map(|_| ())
}

pub const PROTOCOL: u32 = 1;

fn check_compatible(base_url: &str, token: Option<&str>) -> Option<HubStreamEnd> {
    let (status, body) = fetch_app(base_url, token).ok()?;
    interpret_app(base_url, status, &body)
}

pub fn is_whelk_server(base_url: &str, token: Option<&str>) -> bool {
    match fetch_app(base_url, token) {
        Ok((status, body)) => app_declares_protocol(status, &body),
        Err(_) => false,
    }
}

fn app_declares_protocol(status: u16, body: &str) -> bool {
    (200..300).contains(&status)
        && serde_json::from_str::<serde_json::Value>(body)
            .ok()
            .and_then(|value| value["protocol"].as_u64())
            .is_some()
}

fn mint_precheck(base_url: &str, token: Option<&str>) -> Option<HubStreamEnd> {
    match fetch_app(base_url, token) {
        Ok((status, body)) => interpret_mint_app(base_url, status, &body),
        Err(error) => Some(refusal(error)),
    }
}

fn interpret_mint_app(base_url: &str, status: u16, body: &str) -> Option<HubStreamEnd> {
    if whelk_core::seat_report::seat_is_refusal(status) {
        return None;
    }
    interpret_app(base_url, status, body).or_else(|| {
        (!(200..300).contains(&status))
            .then(|| refusal_from_response(status, &serde_json::from_str(body).unwrap_or_default()))
    })
}

fn interpret_app(base_url: &str, status: u16, body: &str) -> Option<HubStreamEnd> {
    let skew = |hub| {
        Some(HubStreamEnd::ProtocolSkew {
            address: base_url.to_string(),
            hub,
            client: PROTOCOL,
        })
    };
    if status == 404 {
        return skew(None);
    }
    if !(200..300).contains(&status) {
        return None;
    }
    let hub = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| value["protocol"].as_u64())
        .map(|version| version as u32);
    match hub {
        Some(hub) if hub == PROTOCOL => None,
        _ => skew(hub),
    }
}

fn is_token_403(end: &HubStreamEnd) -> bool {
    matches!(
        end,
        HubStreamEnd::TokenRefused { .. } | HubStreamEnd::SeatRequired { .. }
    )
}

fn name_skew_if_any(end: HubStreamEnd, base_url: &str, probe: Option<&str>) -> HubStreamEnd {
    if is_token_403(&end) {
        if let Some(skew) = check_compatible(base_url, probe) {
            return skew;
        }
    }
    end
}

fn retry_credentials<T>(
    lease: Option<&str>,
    member: Option<&str>,
    call: impl Fn(Option<&str>) -> Result<T, HubStreamEnd>,
) -> Result<T, HubStreamEnd> {
    match call(lease) {
        Ok(value) => Ok(value),
        Err(end) if is_token_403(&end) && has_other_credential(lease, member) => call(member),
        Err(end) => Err(end),
    }
}

pub(crate) fn with_member_retry<T>(
    base_url: &str,
    lease: Option<&str>,
    member: Option<&str>,
    call: impl Fn(Option<&str>) -> Result<T, HubStreamEnd>,
) -> Result<T, HubStreamEnd> {
    retry_credentials(lease, member, &call)
        .map_err(|end| name_skew_if_any(end, base_url, member.or(lease)))
}

fn has_other_credential(lease: Option<&str>, member: Option<&str>) -> bool {
    whelk_core::seat_report::seat_has_other_credential(lease, member)
}

/// The server writes a keepalive comment every 15 s; three of those with no
/// bytes at all is a half-open connection, and the tail reconnects from its
/// cursor rather than waiting for a TCP timeout that may never come.
const SILENCE_IS_A_DROP: std::time::Duration = std::time::Duration::from_secs(45);

/// Reads the body on its own thread so the stream loop can wait with a
/// deadline. A blocking read has no deadline of its own; when the connection is
/// half-open the thread stays parked until the socket dies, and the loop moves
/// on without it.
fn watch_body(
    mut body: impl std::io::Read + Send + 'static,
) -> std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match body.read(&mut chunk) {
                Ok(0) => {
                    let _ = tx.send(Ok(Vec::new()));
                    return;
                }
                Ok(read) => {
                    if tx.send(Ok(chunk[..read].to_vec())).is_err() {
                        return;
                    }
                }
                Err(error) => {
                    let _ = tx.send(Err(error));
                    return;
                }
            }
        }
    });
    rx
}

pub(crate) fn status_agent() -> ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT
        .get_or_init(|| {
            ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into()
        })
        .clone()
}

fn probe_agent() -> ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT
        .get_or_init(|| {
            ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_global(Some(std::time::Duration::from_secs(5)))
                .build()
                .into()
        })
        .clone()
}

pub fn model_gap(base_url: &str, token: Option<&str>) -> Option<String> {
    let (status, body) = fetch_app(base_url, token).ok()?;
    if !(200..300).contains(&status) {
        return None;
    }
    whelk_core::route_continuity::model_gap_from_app(&body).map(|gap| gap.notice)
}

fn fetch_app(base_url: &str, token: Option<&str>) -> Result<(u16, String), ureq::Error> {
    let url = format!("{}/app", base_url.trim_end_matches('/'));
    let agent = probe_agent();
    let mut request = agent.get(&url);
    if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = with_local_timezone(request).call()?;
    let status = response.status().as_u16();
    let body = response.body_mut().read_to_string().unwrap_or_default();
    Ok((status, body))
}

pub(crate) fn get(
    agent: &ureq::Agent,
    base_url: &str,
    token: Option<&str>,
    path: &str,
) -> Result<String, HubStreamEnd> {
    let url = format!("{}/{path}", base_url.trim_end_matches('/'));
    let mut request = agent.get(&url);
    if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = with_local_timezone(request).call().map_err(refusal)?;
    let status = response.status().as_u16();
    let body = match response.body_mut().read_to_string() {
        Ok(body) => body,
        Err(error) => {
            if (200..300).contains(&status) {
                return Err(HubStreamEnd::Unreachable {
                    detail: error.to_string(),
                });
            }
            String::new()
        }
    };
    if (200..300).contains(&status) {
        return Ok(body);
    }
    Err(refusal_for_route(
        path,
        status,
        &serde_json::from_str(&body).unwrap_or(serde_json::Value::Null),
    ))
}

fn get_session(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    path: &str,
) -> Result<String, HubStreamEnd> {
    with_member_retry(base_url, token, member, |bearer| {
        get(&status_agent(), base_url, bearer, path)
    })
}

pub(crate) fn post_reading_refusals(
    base_url: &str,
    token: Option<&str>,
    path: &str,
    body: &serde_json::Value,
) -> Result<serde_json::Value, HubStreamEnd> {
    let url = format!("{}/{path}", base_url.trim_end_matches('/'));
    let agent = status_agent();
    let mut request = agent.post(&url).header("Content-Type", "application/json");
    if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = with_local_timezone(request)
        .send_json(body)
        .map_err(refusal)?;
    let status = response.status().as_u16();
    let value = response
        .body_mut()
        .read_json::<serde_json::Value>()
        .unwrap_or(serde_json::Value::Null);
    if (200..300).contains(&status) {
        return Ok(value);
    }
    Err(refusal_for_route(path, status, &value))
}

/// A PUT with a JSON body that reads the server's sentence on a refusal, the
/// way a POST does. The sync link relay writes its slots this way.
pub(crate) fn put_reading_refusals(
    base_url: &str,
    token: Option<&str>,
    path: &str,
    body: &serde_json::Value,
) -> Result<serde_json::Value, HubStreamEnd> {
    let url = format!("{}/{path}", base_url.trim_end_matches('/'));
    let agent = status_agent();
    let mut request = agent.put(&url).header("Content-Type", "application/json");
    if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = with_local_timezone(request)
        .send_json(body)
        .map_err(refusal)?;
    let status = response.status().as_u16();
    let value = response
        .body_mut()
        .read_json::<serde_json::Value>()
        .unwrap_or(serde_json::Value::Null);
    if (200..300).contains(&status) {
        return Ok(value);
    }
    Err(refusal_for_route(path, status, &value))
}

/// A DELETE that reads the server's sentence on a refusal, the way a POST does.
pub(crate) fn delete_reading_refusals(
    base_url: &str,
    token: Option<&str>,
    path: &str,
) -> Result<serde_json::Value, HubStreamEnd> {
    let url = format!("{}/{path}", base_url.trim_end_matches('/'));
    let agent = status_agent();
    let mut request = agent.delete(&url);
    if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = with_local_timezone(request).call().map_err(refusal)?;
    let status = response.status().as_u16();
    let value = response
        .body_mut()
        .read_json::<serde_json::Value>()
        .unwrap_or(serde_json::Value::Null);
    if (200..300).contains(&status) {
        return Ok(value);
    }
    Err(refusal_for_route(path, status, &value))
}

fn capped_sentence(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() > SERVER_SENTENCE_LIMIT {
        Some(
            trimmed
                .chars()
                .take(SERVER_SENTENCE_LIMIT)
                .collect::<String>()
                + "…",
        )
    } else {
        Some(trimmed.to_string())
    }
}

const SERVER_SENTENCE_LIMIT: usize = 200;

/// The refusal a status means on a given route. A 404 is a session that is
/// gone only on a session route; elsewhere it is the server's own sentence,
/// or a status. A 409 is a loop already running only on the loop route.
fn refusal_for_route(path: &str, status: u16, value: &serde_json::Value) -> HubStreamEnd {
    let route = path.trim_start_matches('/');
    let on_session = route.starts_with("session/") || route.starts_with("events");
    let on_loop = on_session && route.contains("/loop");
    match status {
        404 if !on_session => {
            let said = value["error"].as_str().and_then(capped_sentence);
            match said {
                Some(said) => HubStreamEnd::Refused { said },
                None => HubStreamEnd::ServerErrorStatus { status },
            }
        }
        409 if !on_loop => {
            let said = value["error"].as_str().and_then(capped_sentence);
            match said {
                Some(said) => HubStreamEnd::Refused { said },
                None => HubStreamEnd::ServerErrorStatus { status },
            }
        }
        _ => refusal_from_response(status, value),
    }
}

fn refusal_from_response(status: u16, value: &serde_json::Value) -> HubStreamEnd {
    let said = value["error"].as_str().and_then(capped_sentence);
    match status {
        401 => HubStreamEnd::TokenRefused { said },
        // A 403 is a seat refusal only when the server says so. Any other 403
        // — a policy, a workspace, a model the roster does not allow — is the
        // server's own sentence and renders as one.
        403 => match said {
            Some(said) if said.to_ascii_lowercase().contains("seat") => {
                HubStreamEnd::SeatRequired { said: Some(said) }
            }
            Some(said) => HubStreamEnd::Refused { said },
            None => HubStreamEnd::TokenRefused { said: None },
        },
        404 => HubStreamEnd::SessionGone { said },
        409 => HubStreamEnd::LoopAlreadyRunning { said },
        _ => match said {
            Some(said) => HubStreamEnd::Refused { said },
            None => HubStreamEnd::ServerErrorStatus { status },
        },
    }
}

fn refusal(error: ureq::Error) -> HubStreamEnd {
    match error {
        ureq::Error::StatusCode(401) | ureq::Error::StatusCode(403) => {
            HubStreamEnd::TokenRefused { said: None }
        }
        ureq::Error::StatusCode(404) => HubStreamEnd::SessionGone { said: None },
        ureq::Error::StatusCode(409) => HubStreamEnd::LoopAlreadyRunning { said: None },
        ureq::Error::StatusCode(status) => HubStreamEnd::ServerErrorStatus { status },
        other => HubStreamEnd::Unreachable {
            detail: other.to_string(),
        },
    }
}

pub fn watch_url(base_url: &str, share: &str, since: Option<i64>) -> String {
    let base = base_url.trim_end_matches('/');
    let mut url = format!("{base}/watch/{}/events", encode(share));
    if let Some(since) = since {
        url.push_str(&format!("?since={since}"));
    }
    url
}

pub fn events_url(base_url: &str, session_id: &str, since: Option<i64>) -> String {
    let base = base_url.trim_end_matches('/');
    let mut url = format!("{base}/events?session={}", encode(session_id));
    if let Some(since) = since {
        url.push_str(&format!("&since={since}"));
    }
    url
}

pub(crate) fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub fn sentence_for_tail_stop(reason: whelk_core::session_tail::TailStopReason) -> &'static str {
    reason.sentence()
}

pub fn sentence_for_end(end: &HubStreamEnd) -> String {
    // The curated stop guidance names /stop, which the server's 409 body does
    // not, so it wins there. Everywhere else the server wrote a sentence for
    // exactly this moment, and that sentence is what the person reads.
    if matches!(end, HubStreamEnd::LoopAlreadyRunning { .. }) {
        return "A loop is already running on this conversation. Stop it with /stop before arming \
                another."
            .to_string();
    }
    if let Some(said) = end.said() {
        return said;
    }
    if let HubStreamEnd::ProtocolSkew {
        address,
        hub,
        client,
    } = end
    {
        let mut args = std::collections::BTreeMap::new();
        args.insert("address".to_string(), address.clone());
        if let Some(hub) = hub {
            args.insert("hub".to_string(), hub.to_string());
        }
        args.insert("client".to_string(), client.to_string());
        if let Some(reason) = end.reason() {
            if let Some(sentence) = whelk_core::event::sentence_with_args(reason, &args) {
                return sentence;
            }
        }
    }
    if let HubStreamEnd::ServerErrorStatus { status } = end {
        let mut args = std::collections::BTreeMap::new();
        args.insert("status".to_string(), status.to_string());
        if let Some(reason) = end.reason() {
            if let Some(sentence) = whelk_core::event::sentence_with_args(reason, &args) {
                return sentence;
            }
        }
    }
    match end.reason() {
        Some(reason) => whelk_core::event::sentence_for(reason)
            .unwrap_or("Something went wrong talking to the server.")
            .to_string(),
        None => "The server closed the connection.".to_string(),
    }
}

pub fn mention_candidates(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    prefix: &str,
) -> Result<(Vec<String>, u32), HubStreamEnd> {
    let path = format!(
        "session/{}/mentions?prefix={}",
        encode(session_id),
        encode(prefix)
    );
    let body = retry_credentials(token, member, |bearer| {
        get(&status_agent(), base_url, bearer, &path)
    })?;
    let value: serde_json::Value =
        serde_json::from_str(&body).map_err(|_| HubStreamEnd::ServerAnswerUnreadable)?;
    let candidates: Vec<String> = value
        .get("candidates")
        .and_then(|it| it.as_array())
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let total = value
        .get("total")
        .and_then(|it| it.as_u64())
        .map(|it| it as u32)
        .unwrap_or(candidates.len() as u32);
    Ok((candidates, total))
}

pub fn resolve_mention(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    message_id: &str,
    mention: &str,
) -> Result<whelk_core::event::ContextSnapshot, HubStreamEnd> {
    let path = format!("session/{}/mentions", encode(session_id));
    let body = serde_json::json!({ "mention": mention, "message_id": message_id });
    let value = retry_credentials(token, member, |bearer| post(base_url, bearer, &path, &body))?;
    serde_json::from_value(value).map_err(|_| HubStreamEnd::ServerAnswerUnreadable)
}

#[cfg(test)]
mod skew_tests {
    use super::*;

    #[test]
    fn the_named_mcp_servers_contract_matches_the_shared_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/mcp-servers.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("shared fixture unreadable at {}", path.display()));
        let fixture: serde_json::Value = serde_json::from_str(&text).expect("the fixture is JSON");
        let parsed = whelk_core::hub_wire::hub_mcp_servers(fixture["listing"].to_string())
            .expect("the listing parses");
        let expected: Vec<NamedMcpServer> = fixture["parsed"]
            .as_array()
            .expect("parsed is a list")
            .iter()
            .map(|row| NamedMcpServer {
                name: row["name"].as_str().unwrap().to_string(),
                healthy: row["healthy"].as_bool().unwrap(),
                problem: row["problem"].as_str().map(str::to_string),
            })
            .collect();
        assert_eq!(parsed, expected);
        let picked: Vec<String> = serde_json::from_value(fixture["picked"].clone()).unwrap();
        let sent = picked_mcp_servers(&parsed, &picked);
        assert_eq!(serde_json::json!(sent), fixture["mcp_servers"]);
        let body = session_body(&SessionAsk {
            workspace: "/w",
            model: "m",
            mcp_servers: &sent,
            ..Default::default()
        });
        assert_eq!(body["mcp_servers"], fixture["mcp_servers"]);
    }

    #[test]
    fn the_approval_ladder_matches_the_shared_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/approval-rungs.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("shared fixture unreadable at {}", path.display()));
        let fixture: serde_json::Value = serde_json::from_str(&text).expect("the fixture is JSON");
        assert_eq!(serde_json::json!(APPROVAL_RUNGS), fixture["rungs"]);
        assert_eq!(fixture["default"], DEFAULT_APPROVAL_RUNG);
        assert_eq!(
            approval_rung(fixture["unknown"].as_str().unwrap()),
            None,
            "an unknown word decodes to no rung"
        );
        for rung in APPROVAL_RUNGS {
            assert_eq!(approval_rung(rung), Some(rung));
            let body = session_body(&SessionAsk {
                workspace: "/w",
                model: "m",
                policy: Some(rung),
                ..Default::default()
            });
            assert_eq!(body["policy"], rung);
        }
    }

    #[test]
    fn the_protocol_number_matches_the_shared_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/protocol.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("shared protocol fixture unreadable at {}", path.display()));
        let value: serde_json::Value = serde_json::from_str(&text).expect("the fixture is JSON");
        let pinned = value["protocol"]
            .as_u64()
            .expect("the fixture pins a number") as u32;
        assert_eq!(
            PROTOCOL, pinned,
            "whelk-server-client's PROTOCOL disagrees with the shared protocol fixture"
        );
    }

    #[test]
    fn a_server_sentence_is_trimmed_and_bounded() {
        assert_eq!(capped_sentence("  hi  "), Some("hi".to_string()));
        assert_eq!(capped_sentence("   "), None);
        let long = "x".repeat(500);
        let capped = capped_sentence(&long).unwrap();
        assert_eq!(capped.chars().count(), SERVER_SENTENCE_LIMIT + 1);
        assert!(capped.ends_with('…'));
    }

    #[test]
    fn a_whitespace_member_is_not_a_second_credential() {
        assert!(
            !has_other_credential(Some("lease"), Some("   ")),
            "a whitespace-only member is no second credential, so no Bearer of spaces is sent"
        );
        assert!(!has_other_credential(Some("same"), Some("same")));
        assert!(!has_other_credential(Some("lease"), None));
        assert!(has_other_credential(Some("lease"), Some("member")));
    }

    fn capture_one_request(response: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let mut request = Vec::new();
            let mut scratch = [0u8; 512];
            loop {
                let read = socket.read(&mut scratch).unwrap_or(0);
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&scratch[..read]);
                if String::from_utf8_lossy(&request).contains("\r\n\r\n") {
                    break;
                }
            }
            let _ = sender.send(String::from_utf8_lossy(&request).to_string());
            let _ = socket.write_all(response.as_bytes());
        });
        (base, receiver)
    }

    #[test]
    fn a_turn_names_its_prompt_so_the_server_logs_it_once() {
        let queued = turn_body("ses_1", "fix it", &[], Some("q-1"));
        assert_eq!(
            queued["message_id"], "q-1",
            "a follow-up uses its queue id, the id the outbox already writes"
        );
        let fresh = turn_body("ses_1", "fix it", &[], None);
        let id = fresh["message_id"].as_str().expect("a fresh id");
        assert!(id.starts_with('u') && id.len() > 1, "{id}");
        assert_ne!(
            turn_body("ses_1", "again", &[], None)["message_id"],
            fresh["message_id"],
            "two turns get two ids"
        );
    }

    #[test]
    fn a_non_chat_get_carries_the_timezone_headers() {
        set_local_timezone("Asia/Tokyo".to_string(), 9 * 60);
        let (base, requests) = capture_one_request(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
        );
        let _ = get(&status_agent(), &base, None, "v1/models");
        let request = requests
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the fake hub saw a request");
        assert!(
            request
                .lines()
                .any(|line| line.eq_ignore_ascii_case("x-whelk-timezone: Asia/Tokyo")),
            "the zone header is on a non-chat GET: {request}"
        );
        assert!(
            request
                .lines()
                .any(|line| line.eq_ignore_ascii_case("x-whelk-tz-offset-min: 540")),
            "the offset header is on a non-chat GET: {request}"
        );
    }

    #[test]
    fn the_retry_tries_the_lease_then_the_member() {
        let tried = std::cell::RefCell::new(Vec::new());
        let result = with_member_retry(
            "http://127.0.0.1:1",
            Some("lease"),
            Some("member"),
            |bearer| {
                tried.borrow_mut().push(bearer.map(str::to_string));
                if bearer == Some("member") {
                    Ok(())
                } else {
                    Err(HubStreamEnd::SeatRequired { said: None })
                }
            },
        );
        assert!(result.is_ok(), "the member attempt succeeds");
        assert_eq!(
            tried.into_inner(),
            vec![Some("lease".to_string()), Some("member".to_string())],
            "the lease is tried first, then the member"
        );
    }

    #[test]
    fn one_credential_is_never_resent() {
        let calls = std::cell::RefCell::new(0);
        let _ = retry_credentials(Some("only"), Some("only"), |_bearer| {
            *calls.borrow_mut() += 1;
            Err::<(), _>(HubStreamEnd::TokenRefused { said: None })
        });
        assert_eq!(
            calls.into_inner(),
            1,
            "with no distinct member the credential is tried once, never duplicated"
        );
    }

    #[test]
    fn a_protocol_skew_names_the_direction_and_renders_the_message() {
        let ahead = HubStreamEnd::ProtocolSkew {
            address: "10.0.0.2:8080".to_string(),
            hub: Some(PROTOCOL - 1),
            client: PROTOCOL,
        };
        assert_eq!(ahead.reason(), Some(ErrorReason::ProtocolHubBehind));
        let shown = sentence_for_end(&ahead);
        assert!(
            shown.contains("10.0.0.2:8080"),
            "the address is named: {shown}"
        );
        assert!(
            shown.contains("Update the server"),
            "the server is behind: {shown}"
        );

        let behind = HubStreamEnd::ProtocolSkew {
            address: "10.0.0.2:8080".to_string(),
            hub: Some(PROTOCOL + 1),
            client: PROTOCOL,
        };
        assert_eq!(behind.reason(), Some(ErrorReason::ProtocolClientBehind));
        assert!(
            sentence_for_end(&behind).contains("Update the app"),
            "the app is behind"
        );

        let unknown = HubStreamEnd::ProtocolSkew {
            address: "10.0.0.2:8080".to_string(),
            hub: None,
            client: PROTOCOL,
        };
        assert_eq!(
            unknown.reason(),
            Some(ErrorReason::ProtocolHubUnknownVersion)
        );
        assert!(
            sentence_for_end(&unknown).contains("older than this app"),
            "the server predates the field"
        );
    }

    #[test]
    fn only_a_real_auth_refusal_triggers_the_retry_and_probe() {
        assert!(is_token_403(&HubStreamEnd::TokenRefused { said: None }));
        assert!(is_token_403(&HubStreamEnd::TokenRefused {
            said: Some("needs a team seat".to_string())
        }));
        assert!(
            !is_token_403(&HubStreamEnd::Refused {
                said: "workspace is not a directory".to_string()
            }),
            "a server-written error body is not an auth refusal, so it must not retry or skew-probe"
        );
        assert!(!is_token_403(&HubStreamEnd::SessionGone { said: None }));
        assert!(!is_token_403(&HubStreamEnd::ServerErrorStatus {
            status: 500
        }));
        assert!(!is_token_403(&HubStreamEnd::Unreachable {
            detail: "connection refused".to_string()
        }));
    }

    #[test]
    fn a_server_without_the_app_route_is_named_older_than_this_app() {
        let end = interpret_app("hub.local:8080", 404, r#"{"error":"not found"}"#);
        assert_eq!(
            end,
            Some(HubStreamEnd::ProtocolSkew {
                address: "hub.local:8080".to_string(),
                hub: None,
                client: PROTOCOL,
            }),
            "a 404 with a body still names the server as predating /app"
        );
        assert_eq!(
            interpret_app(
                "hub.local:8080",
                200,
                &format!(r#"{{"protocol":{}}}"#, PROTOCOL)
            ),
            None,
            "a matching protocol is compatible"
        );
        assert!(
            matches!(
                interpret_app("hub.local:8080", 200, r#"{"protocol":99}"#),
                Some(HubStreamEnd::ProtocolSkew { hub: Some(99), .. })
            ),
            "a different protocol is a skew"
        );
        assert_eq!(
            interpret_app("hub.local:8080", 403, r#"{"error":"seat"}"#),
            None,
            "an auth failure on /app cannot tell, so it names nothing"
        );
    }

    #[test]
    fn a_gone_session_and_a_running_loop_keep_their_status_over_a_body() {
        assert_eq!(
            refusal_from_response(404, &serde_json::json!({ "error": "no such session" })),
            HubStreamEnd::SessionGone {
                said: Some("no such session".to_string())
            },
            "a 404 stays SessionGone whatever the body, so the gone-session behavior still fires"
        );
        assert_eq!(
            refusal_from_response(409, &serde_json::json!({ "error": "loop already running" })),
            HubStreamEnd::LoopAlreadyRunning {
                said: Some("loop already running".to_string())
            },
            "a 409 stays LoopAlreadyRunning, so the curated stop copy still renders"
        );
        assert!(
            sentence_for_end(&HubStreamEnd::LoopAlreadyRunning {
                said: Some("loop already running".to_string())
            })
            .contains("/stop"),
            "the curated stop guidance wins over the raw 409 body"
        );
        assert_eq!(
            HubStreamEnd::SessionGone {
                said: Some("no such session".to_string())
            }
            .said(),
            Some("no such session".to_string()),
            "the arm path keeps the server's own words for a gone session, so /spend on a removed session says so"
        );
    }

    #[test]
    fn a_seat_refusal_carries_the_seat_reason_and_a_bad_token_the_rejected_key() {
        let seat = HubStreamEnd::SeatRequired {
            said: Some(
                "reaching a session needs a team seat. Accept a seat and present its lease.".into(),
            ),
        };
        assert_eq!(
            seat.reason(),
            Some(ErrorReason::SeatRequired),
            "a 403 seat lockout persists the seat reason, not a rejected key"
        );
        assert_eq!(
            seat.said().as_deref(),
            Some("reaching a session needs a team seat. Accept a seat and present its lease."),
            "the server's own seat sentence is shown; it says which server and what to do"
        );
        assert_eq!(
            sentence_for_end(&seat),
            "reaching a session needs a team seat. Accept a seat and present its lease.",
            "sentence_for_end takes the server's words over the curated copy"
        );
        assert_eq!(
            seat.underlying().as_deref(),
            Some("reaching a session needs a team seat. Accept a seat and present its lease."),
            "the server's sentence stays in underlying for debugging"
        );
        let bad_token = HubStreamEnd::TokenRefused {
            said: Some("unauthorized".into()),
        };
        assert_eq!(
            bad_token.reason(),
            Some(ErrorReason::ApiKeyRejected),
            "a 401 bad token stays the rejected-key reason whatever the body"
        );
        assert!(
            sentence_for_end(&bad_token).contains("API key"),
            "a bad token shows the curated rejected-key sentence, not the server's word"
        );
    }

    #[test]
    fn a_refusal_the_server_explained_is_shown_in_its_own_words() {
        let policy = refusal_from_response(
            403,
            &serde_json::json!({ "error": "workspace /tmp is outside this roster's policy. Name a directory under /srv." }),
        );
        assert_eq!(
            policy,
            HubStreamEnd::Refused {
                said:
                    "workspace /tmp is outside this roster's policy. Name a directory under /srv."
                        .to_string()
            },
            "a 403 that is not about a seat is not a seat refusal"
        );
        assert_eq!(
            sentence_for_end(&policy),
            "workspace /tmp is outside this roster's policy. Name a directory under /srv."
        );

        let token = HubStreamEnd::TokenRefused {
            said: Some("this token may not reach /session. Use the server's own bearer.".into()),
        };
        assert_eq!(
            sentence_for_end(&token),
            "this token may not reach /session. Use the server's own bearer.",
            "a 401 with a real sentence shows it"
        );
        assert!(
            sentence_for_end(&HubStreamEnd::TokenRefused {
                said: Some("forbidden".into())
            })
            .contains("API key"),
            "a one-word 401/403 body is the status restated; the curated copy says more"
        );
        assert_eq!(
            sentence_for_end(&HubStreamEnd::SessionGone {
                said: Some("no such session. It may have been torn down.".into())
            }),
            "no such session. It may have been torn down.",
            "a gone session reads the server's sentence, not 'something went wrong'"
        );
    }

    #[test]
    fn a_403_is_a_seat_refusal_and_a_401_is_a_bad_token() {
        assert_eq!(
            refusal_from_response(403, &serde_json::json!({ "error": "seat lease invalid" })),
            HubStreamEnd::SeatRequired {
                said: Some("seat lease invalid".to_string())
            },
            "the hub answers a session route with 403 when the seat lease is missing"
        );
        assert!(
            is_token_403(&HubStreamEnd::SeatRequired { said: None }),
            "a 403 still runs the member retry and the skew probe"
        );
        assert_eq!(
            refusal_from_response(401, &serde_json::json!({ "error": "unauthorized" })),
            HubStreamEnd::TokenRefused {
                said: Some("unauthorized".to_string())
            },
            "the hub answers a bad token with 401, which stays a rejected key"
        );
        assert_eq!(
            refusal_from_response(401, &serde_json::json!({})),
            HubStreamEnd::TokenRefused { said: None }
        );
        assert_eq!(
            refusal_from_response(
                400,
                &serde_json::json!({ "error": "workspace \"/x\" is not a directory" })
            ),
            HubStreamEnd::Refused {
                said: "workspace \"/x\" is not a directory".to_string()
            },
            "a non-auth status keeps surfacing the server's actionable sentence"
        );
    }
}

#[cfg(test)]
mod route_tests {
    use super::{refusal_for_route, HubStreamEnd};

    #[test]
    fn a_404_is_a_gone_session_only_on_a_session_route() {
        assert!(matches!(
            refusal_for_route(
                "session/abc/loop",
                404,
                &serde_json::json!({ "error": "no such session" })
            ),
            HubStreamEnd::SessionGone { .. }
        ));
        assert!(matches!(
            refusal_for_route("connectors/gh/auth", 404, &serde_json::json!({ "error": "no such connector" })),
            HubStreamEnd::Refused { said } if said == "no such connector"
        ));
        assert!(matches!(
            refusal_for_route("admin", 404, &serde_json::Value::Null),
            HubStreamEnd::ServerErrorStatus { status: 404 }
        ));
    }

    #[test]
    fn a_409_is_a_running_loop_only_on_the_loop_route() {
        assert!(matches!(
            refusal_for_route(
                "session/abc/loop",
                409,
                &serde_json::json!({ "error": "loop already running" })
            ),
            HubStreamEnd::LoopAlreadyRunning { .. }
        ));
        assert!(matches!(
            refusal_for_route("session/abc/schedule", 409, &serde_json::json!({ "error": "a schedule is already active" })),
            HubStreamEnd::Refused { said } if said == "a schedule is already active"
        ));
    }
}

#[cfg(test)]
mod tests {
    use whelk_core::policy::{decode_policy, unmanaged_policy};

    #[test]
    fn an_invite_shows_the_code_the_server_made_and_a_link_that_carries_it() {
        use crate::fake::{Answer, FakeHub};
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("POST", "/roster/invite") => {
                Answer::ok(serde_json::json!({ "code": "abc-123", "sub": null }))
            }
            _ => Answer::ok(serde_json::json!({})),
        });
        let made = super::make_seat_invite(hub.base_url(), Some("admin")).expect("an invite");
        assert_eq!(made.code, "abc-123");
        let decoded = whelk_core::seat_invite::decode_seat_invite(made.link).expect("a link");
        assert_eq!(decoded.code, "abc-123");
        assert_eq!(decoded.url, hub.base_url());
        let sent = hub.seen();
        assert_eq!(sent[0].bearer.as_deref(), Some("admin"));
    }

    #[test]
    fn a_refused_invite_names_the_fix() {
        use whelk_core::seat_report::SeatError;
        let refused = SeatError::Refused {
            status: 400,
            body: r#"{"error":"that invite is not open on this server."}"#.to_string(),
        };
        let sentence = super::join_failure_sentence(&refused);
        assert!(sentence.contains("refused or has expired"));
        assert!(sentence.contains("new invite"));
        let unreachable = SeatError::Unreachable("down".to_string());
        assert_eq!(
            super::join_failure_sentence(&unreachable),
            unreachable.sentence()
        );
    }

    #[test]
    fn an_invite_without_a_code_is_unreadable() {
        use crate::fake::{Answer, FakeHub};
        let hub = FakeHub::start(|_| Answer::ok(serde_json::json!({ "sub": null })));
        assert!(matches!(
            super::make_seat_invite(hub.base_url(), None),
            Err(super::HubStreamEnd::ServerAnswerUnreadable)
        ));
    }

    #[test]
    fn a_partner_grant_body_carries_the_renewable_choice() {
        let models = vec!["local/qwen".to_string()];
        let body = super::partner_grant_body("Klik", &models, 0, 3600, true);
        assert_eq!(body["renewable"], true);
        let body = super::partner_grant_body("Klik", &models, 0, 3600, false);
        assert_eq!(body["renewable"], false);
    }

    #[test]
    fn the_renewable_grant_list_reads_each_entry() {
        let value = serde_json::json!({
            "grants": [
                {"id": "c1", "partner": "Klik", "allowed_models": ["local/qwen"], "expires_at": 9},
                {"partner": "no id"}
            ]
        });
        assert_eq!(
            super::renewable_grants_from(&value),
            vec![super::RenewableGrant {
                id: "c1".into(),
                partner: "Klik".into(),
                allowed_models: vec!["local/qwen".into()],
                expires_at: 9,
            }]
        );
    }

    #[test]
    fn the_chat_list_keeps_the_routes_when_asked() {
        let value = serde_json::json!({
            "data": [
                {"id": "whelk/code", "owned_by": "whelk", "whelk_exposure": "cloud"},
                {"id": "local/qwen", "owned_by": "lmstudio", "whelk_exposure": "local"}
            ]
        });
        let models = super::served_models_from_with(&value, true);
        assert_eq!(
            models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            vec!["whelk/code", "local/qwen"],
            "a route is a model to pick on a Whelk Server: the server routes it (RD-895)"
        );
        assert!(
            models[0].cloud,
            "a route's exposure is the chain's worst case, which is what the list can say"
        );
    }

    #[test]
    fn served_models_drops_virtual_routes_and_flags_cloud() {
        let value = serde_json::json!({
            "object": "list",
            "data": [
                {"id": "whelk/coding", "owned_by": "whelk", "whelk_exposure": "local"},
                {"id": "local/qwen", "owned_by": "lmstudio", "whelk_exposure": "local"},
                {"id": "anthropic/claude", "owned_by": "anthropic", "whelk_exposure": "cloud"},
                {"id": "mystery/model", "owned_by": "x"}
            ]
        });
        let models = super::served_models_from(&value);
        assert_eq!(
            models,
            vec![
                super::ServedModel {
                    id: "local/qwen".into(),
                    cloud: false
                },
                super::ServedModel {
                    id: "anthropic/claude".into(),
                    cloud: true
                },
                super::ServedModel {
                    id: "mystery/model".into(),
                    cloud: false
                },
            ],
            "a virtual whelk/ route drops out, whelk_exposure=cloud flags the escape hatch, and a missing field reads local"
        );
    }

    fn catalog(ids: &[&str]) -> ConnectorCatalog {
        ConnectorCatalog {
            connectors: ids
                .iter()
                .map(|id| Connector {
                    id: (*id).to_string(),
                    display_name: (*id).to_string(),
                    badged: false,
                    egress: whelk_core::connector_egress::ConnectorEgress::Unknown,
                    enabled: false,
                    auth: "not_required".to_string(),
                    cost_micros: None,
                    access: None,
                })
                .collect(),
            unreadable: 1,
        }
    }

    fn ids(catalog: &ConnectorCatalog) -> Vec<String> {
        catalog.connectors.iter().map(|c| c.id.clone()).collect()
    }

    #[test]
    fn a_session_list_decodes_the_hub_shape() {
        let body = serde_json::json!({
            "sessions": [
                {"session_id":"ses_2","workspace":"~/proj","model":"qwen","looping":false,
                 "loop_remaining":0,"loop_total":0,"scheduled":false,"awaiting_you":true,"turns":3},
                {"session_id":"ses_1","workspace":"~","model":"llama","looping":true,
                 "loop_remaining":2,"loop_total":5,"scheduled":true,"interval_secs":3600,
                 "awaiting_you":false,"turns":7}
            ]
        });
        let sessions = whelk_core::hub_wire::hub_sessions(body.to_string()).expect("decodes");
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].session_id, "ses_2");
        assert!(sessions[0].awaiting_you, "the hub sorts awaiting-you first");
        assert_eq!(
            sessions[0].interval_secs, None,
            "an absent interval is None"
        );
        assert_eq!(sessions[1].interval_secs, Some(3600));
        assert_eq!(sessions[1].loop_total, 5);
    }

    #[test]
    fn a_response_without_a_sessions_key_is_refused() {
        assert!(whelk_core::hub_wire::hub_sessions("{}".into()).is_none());
    }

    #[test]
    fn a_refusal_surfaces_the_server_sentence_over_the_status_mapping() {
        let end = super::refusal_from_response(
            400,
            &serde_json::json!({ "error": "workspace \"/x\" is not a directory on this machine." }),
        );
        assert_eq!(
            end.underlying().as_deref(),
            Some("workspace \"/x\" is not a directory on this machine."),
            "a 400 with an error body must carry that body, so the arm path can show it"
        );
        let overlay = super::refusal_from_response(
            404,
            &serde_json::json!({ "error": "this server does not run a private network. Set WHELK_OVERLAY_ENDPOINT." }),
        );
        assert!(
            matches!(overlay, HubStreamEnd::SessionGone { .. }),
            "a 404 is a gone session, so the status wins and the variant stays reachable"
        );
        assert_eq!(
            overlay.underlying().as_deref(),
            Some("this server does not run a private network. Set WHELK_OVERLAY_ENDPOINT."),
            "SessionGone still carries the server's sentence, so the overlay guidance survives"
        );
        assert_eq!(
            end.said().as_deref(),
            Some("workspace \"/x\" is not a directory on this machine."),
            "a server-written body is a Refused, so said() answers it and the arm path shows it"
        );
        assert_eq!(
            HubStreamEnd::Unreachable {
                detail: "io: Connection refused".to_string()
            }
            .said(),
            None,
            "a transport failure is not a server sentence, so said() stays None and the arm path keeps its human copy"
        );
    }

    #[test]
    fn a_refusal_with_no_body_falls_back_to_the_status_mapping() {
        assert_eq!(
            super::refusal_from_response(401, &serde_json::Value::Null),
            HubStreamEnd::TokenRefused { said: None }
        );
        assert_eq!(
            super::refusal_from_response(404, &serde_json::json!({})),
            HubStreamEnd::SessionGone { said: None }
        );
        assert_eq!(
            super::refusal_from_response(409, &serde_json::Value::Null),
            HubStreamEnd::LoopAlreadyRunning { said: None }
        );
    }

    #[test]
    fn an_allowlist_narrows_the_catalog() {
        let policy =
            decode_policy(r#"{"connector_allowlist":["github","local_files"]}"#.to_string());
        let kept = allowed_by(catalog(&["github", "fetch", "local_files"]), &policy);
        assert_eq!(
            ids(&kept),
            vec!["github".to_string(), "local_files".to_string()]
        );
    }

    #[test]
    fn no_allowlist_keeps_everything() {
        let kept = allowed_by(catalog(&["github", "fetch"]), &unmanaged_policy());
        assert_eq!(ids(&kept), vec!["github".to_string(), "fetch".to_string()]);
    }

    #[test]
    fn an_empty_allowlist_keeps_nothing() {
        let policy = decode_policy(r#"{"connector_allowlist":[]}"#.to_string());
        let kept = allowed_by(catalog(&["github", "fetch"]), &policy);
        assert!(kept.connectors.is_empty(), "{:?}", ids(&kept));
    }

    #[test]
    fn the_unreadable_count_survives_the_filter() {
        let policy = decode_policy(r#"{"connector_allowlist":[]}"#.to_string());
        assert_eq!(allowed_by(catalog(&["github"]), &policy).unreadable, 1);
    }

    use super::*;
    use whelk_core::session_tail::REPLAY_FROM_START;

    fn framed(bytes: &str) -> Vec<whelk_core::sse::ServerSentEvent> {
        let mut parser = SseParser::new();
        let mut frames = parser.feed(bytes.as_bytes());
        frames.extend(parser.finish());
        frames
    }

    #[test]
    fn the_url_carries_the_session_and_the_cursor() {
        assert_eq!(
            events_url("http://hub.local:41235", "ses_1", None),
            "http://hub.local:41235/events?session=ses_1"
        );
        assert_eq!(
            events_url("http://hub.local:41235/", "ses_1", Some(42)),
            "http://hub.local:41235/events?session=ses_1&since=42"
        );
        assert_eq!(
            events_url("http://hub", "ses_1", Some(REPLAY_FROM_START)),
            "http://hub/events?session=ses_1&since=-1"
        );
    }

    #[test]
    fn a_query_value_cannot_smuggle_a_parameter() {
        let url = events_url("http://hub", "a&since=9", None);
        assert_eq!(url, "http://hub/events?session=a%26since%3D9");
        assert_eq!(url.matches("since").count(), 1, "{url}");
    }

    #[test]
    fn the_cursor_follows_the_last_frame_that_carried_one() {
        let mut cursor = None;
        let events = collect(
            framed("id: 1\ndata: {\"type\":\"message_start\"}\n\nid: 2\ndata: {\"type\":\"message_delta\"}\n\n"),
            &mut cursor,
        );
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].1, Some(1));
        assert_eq!(events[1].1, Some(2));
        assert_eq!(cursor, Some(2));
    }

    #[test]
    fn a_comment_heartbeat_is_never_an_event() {
        let mut cursor = None;
        let events = collect(
            framed(": connected\n\nid: 8\ndata: {\"type\":\"done\"}\n\n"),
            &mut cursor,
        );
        assert_eq!(events, vec![(r#"{"type":"done"}"#.to_string(), Some(8))]);
        assert_eq!(cursor, Some(8));
    }

    #[test]
    fn a_frame_with_no_data_is_not_an_event() {
        let mut cursor = None;
        let events = collect(framed("id: 7\ndata:\n\n"), &mut cursor);
        assert!(events.is_empty(), "{events:?}");
        assert_eq!(cursor, Some(7));
    }

    #[test]
    fn an_unparsable_id_leaves_the_cursor_alone() {
        let mut cursor = Some(5);
        collect(
            framed("id: abc\ndata: {\"type\":\"done\"}\n\n"),
            &mut cursor,
        );
        assert_eq!(cursor, Some(5));
    }

    #[test]
    fn every_failure_carries_a_reason_and_keeps_its_detail_separate() {
        let unreachable = HubStreamEnd::Unreachable {
            detail: "io: Connection refused".to_string(),
        };
        assert_eq!(unreachable.reason(), Some(ErrorReason::ServerUnreachable));
        assert_eq!(
            unreachable.underlying().as_deref(),
            Some("io: Connection refused")
        );

        assert_eq!(
            HubStreamEnd::TokenRefused { said: None }.reason(),
            Some(ErrorReason::ApiKeyRejected)
        );
        assert_eq!(
            HubStreamEnd::SessionGone { said: None }.reason(),
            Some(ErrorReason::AgentRefused)
        );
        assert_eq!(
            HubStreamEnd::NotAnEventStream.reason(),
            Some(ErrorReason::NotAChatStream)
        );
        assert_eq!(
            HubStreamEnd::ServerErrorStatus { status: 500 }.reason(),
            Some(ErrorReason::ServerErrorStatus)
        );
        assert_eq!(
            sentence_for_end(&HubStreamEnd::ServerErrorStatus { status: 500 }),
            "The server returned an error (HTTP 500). Check the server's logs.",
            "a plain server-error status names the status, not an OpenAI-compatible endpoint"
        );
        assert_eq!(
            HubStreamEnd::ServerAnswerUnreadable.reason(),
            Some(ErrorReason::ServerAnswerUnreadable),
            "an unreadable 200 body names itself the same way on the Rust clients as on Apple and Android"
        );
        assert_eq!(
            HubStreamEnd::AgentAnsweredWithoutSession.reason(),
            Some(ErrorReason::AgentAnsweredWithoutSession),
            "a mint that answers 2xx with no session names the mint failure, not a gone session"
        );
        assert_eq!(
            HubStreamEnd::FrameTooLarge.reason(),
            Some(ErrorReason::FrameTooLarge)
        );

        assert_eq!(HubStreamEnd::Closed.reason(), None);
        assert_eq!(HubStreamEnd::Closed.underlying(), None);
    }

    #[test]
    fn a_permission_answer_that_may_have_landed_is_not_a_hard_failure() {
        assert!(HubStreamEnd::Unreachable {
            detail: "io: timed out".to_string(),
        }
        .likely_applied());
        assert!(HubStreamEnd::ServerAnswerUnreadable.likely_applied());

        assert!(!HubStreamEnd::ServerErrorStatus { status: 500 }.likely_applied());
        assert!(!HubStreamEnd::Refused {
            said: "no".to_string(),
        }
        .likely_applied());
        assert!(!HubStreamEnd::SessionGone { said: None }.likely_applied());
    }

    #[test]
    fn a_connector_row_is_never_lost_in_silence() {
        let body = serde_json::json!({
            "connectors": [
                { "id": "repo", "display_name": "Repository", "badged": false,
                  "enabled": true, "auth": "not_required" },
                { "id": "fetch", "badged": true, "enabled": false, "auth": "needs_auth",
                  "access": "read" },
                { "display_name": "Nameless", "enabled": false },
            ]
        });

        let catalog = catalog_from(&body.to_string()).expect("readable");
        assert_eq!(catalog.connectors.len(), 2);
        assert_eq!(catalog.connectors[0].access, None);
        assert_eq!(catalog.connectors[1].access.as_deref(), Some("read"));
        assert_eq!(
            whelk_core::connector_egress::access_label("read"),
            "Read only"
        );
        assert_eq!(
            catalog.unreadable, 1,
            "the row nothing can act on is counted"
        );
        assert_eq!(
            catalog.connectors[1].display_name, "fetch",
            "a missing name falls back to the id rather than taking the row away"
        );
        assert!(catalog.connectors[1].badged);
        assert_eq!(catalog.connectors[1].auth, "needs_auth");
        assert_eq!(catalog.connectors[0].auth, "not_required");
    }

    #[test]
    fn a_sessionless_catalog_body_decodes() {
        let body = serde_json::json!({
            "connectors": [
                { "id": "fetch", "display_name": "Fetch", "badged": true, "cost_micros": 9000 },
            ]
        });

        let catalog = catalog_from(&body.to_string()).expect("readable");

        assert_eq!(catalog.connectors.len(), 1);
        assert_eq!(catalog.connectors[0].id, "fetch");
        assert!(
            !catalog.connectors[0].enabled,
            "no session means nothing is on"
        );
        assert_eq!(catalog.connectors[0].auth, "not_required");
        assert_eq!(catalog.connectors[0].cost_micros, Some(9_000));
    }

    #[test]
    fn a_connector_row_carries_what_it_may_reach() {
        use whelk_core::connector_egress::ConnectorEgress;
        let body = serde_json::json!({
            "connectors": [
                { "id": "markets", "badged": true,
                  "egress": { "policy": "declared", "hosts": ["api.frankfurter.dev"] } },
                { "id": "web_fetch", "badged": true, "egress": { "policy": "caller_named" } },
                { "id": "next", "badged": false, "egress": { "policy": "mesh" } },
                { "id": "old", "badged": false },
            ]
        });

        let catalog = catalog_from(&body.to_string()).expect("readable");

        assert_eq!(
            catalog.connectors[0].egress,
            ConnectorEgress::Declared {
                hosts: vec!["api.frankfurter.dev".to_string()]
            }
        );
        assert_eq!(catalog.connectors[1].egress, ConnectorEgress::CallerNamed);
        assert_eq!(
            catalog.connectors[2].egress,
            ConnectorEgress::Unknown,
            "a policy this build does not know claims nothing"
        );
        assert_eq!(
            catalog.connectors[3].egress,
            ConnectorEgress::Unknown,
            "a server that predates the field claims nothing"
        );
    }

    #[test]
    fn a_quoted_price_refuses_the_catalog_as_every_client_does() {
        let body = serde_json::json!({
            "connectors": [
                { "id": "fetch", "display_name": "Fetch", "badged": true, "cost_micros": "9000" },
            ]
        });

        assert!(catalog_from(&body.to_string()).is_none());
    }
}

#[cfg(test)]
mod enrollment_tests {
    use super::*;

    fn answer() -> serde_json::Value {
        serde_json::json!({
            "address": "100.64.0.2",
            "prefix": "100.64.0.0/10",
            "server_public_key": "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=",
            "server_endpoint": "server.example:51820",
            "config": "[Interface]\nAddress = 100.64.0.2/10\n"
        })
    }

    #[test]
    fn a_full_answer_reads_back() {
        let enrollment = enrollment_from(&answer()).expect("read");
        assert_eq!(enrollment.address, "100.64.0.2");
        assert_eq!(enrollment.server_endpoint, "server.example:51820");
        assert!(enrollment.config.starts_with("[Interface]"));
    }

    #[test]
    fn an_answer_missing_the_address_is_not_an_enrollment() {
        let mut value = answer();
        value["address"] = serde_json::Value::Null;
        assert_eq!(enrollment_from(&value), None);
    }

    #[test]
    fn an_answer_missing_the_config_is_not_an_enrollment() {
        let mut value = answer();
        value["config"] = serde_json::Value::Null;
        assert_eq!(
            enrollment_from(&value),
            None,
            "a client that took a partial answer would write a tunnel it cannot bring up"
        );
    }

    #[test]
    fn an_error_body_is_not_read_as_an_enrollment() {
        let value = serde_json::json!({ "error": "that is not a WireGuard public key" });
        assert_eq!(enrollment_from(&value), None);
    }

    #[test]
    fn only_an_app_with_a_protocol_number_is_a_whelk_server() {
        assert!(app_declares_protocol(200, r#"{"protocol":1}"#));
        assert!(app_declares_protocol(
            200,
            r#"{"name":"whelk-hub","protocol":9}"#
        ));
        assert!(
            !app_declares_protocol(200, r#"{"data":[]}"#),
            "an OpenAI /models-style body is not a Whelk Server"
        );
        assert!(
            !app_declares_protocol(404, r#"{"protocol":1}"#),
            "a 404 is a reachable address that is not a Whelk Server here"
        );
        assert!(!app_declares_protocol(200, "<html>not json</html>"));
    }

    #[test]
    fn the_mint_preflight_falls_through_only_on_a_refusal() {
        let base = "http://d.local:41235";
        let compatible = format!(r#"{{"protocol":{PROTOCOL}}}"#);
        assert_eq!(
            interpret_mint_app(base, 200, &compatible),
            None,
            "a compatible server mints"
        );
        assert_eq!(
            interpret_mint_app(base, 401, ""),
            None,
            "a 401 falls through so the mint speaks"
        );
        assert_eq!(
            interpret_mint_app(base, 403, ""),
            None,
            "a 403 falls through so the mint speaks"
        );
        assert!(
            interpret_mint_app(base, 500, "").is_some(),
            "a 500 on /app fails the mint the way Apple and Android do, rather than arming"
        );
        assert!(
            matches!(
                interpret_mint_app(base, 404, ""),
                Some(HubStreamEnd::ProtocolSkew { .. })
            ),
            "a 404 is a skew"
        );
    }
}
