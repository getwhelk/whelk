use std::time::Duration;

use whelk_core::seat::{check_roster_seat, seat_high_water_after};
pub use whelk_core::seat_report::{
    parse_lease, SeatError, SeatReport, LEGACY_ORG_LICENSE_KEY, ORG_LICENSE_KEY, SEAT_CLOCK_KEY,
    SEAT_DEVICE_KEY, SEAT_HOLDER_KEY, SEAT_LEASE_KEY, SEAT_SERVER_KEY,
};

const PATIENCE: Duration = Duration::from_secs(6);

pub fn bump(current: i64, seen: i64) -> i64 {
    seat_high_water_after(seen, current)
}

pub fn roster_report(
    lease: Option<&str>,
    device_key: Option<&str>,
    now: i64,
    highest_seen: i64,
) -> SeatReport {
    let (Some(lease), Some(device_key)) = (
        lease.map(str::trim).filter(|it| !it.is_empty()),
        device_key.map(str::trim).filter(|it| !it.is_empty()),
    ) else {
        return whelk_core::seat_report::absent_report();
    };
    let status = check_roster_seat(lease.to_string(), device_key.to_string(), now, highest_seen);
    whelk_core::seat_report::roster_report(&status, now, day)
}

pub fn fetch_device_key(base_url: &str, token: Option<&str>) -> Option<String> {
    let body = get(base_url, "/app", token).ok()?;
    let handshake = whelk_core::hub_wire::hub_handshake(200, body);
    handshake
        .device_public_key
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
}

fn day(seconds: i64) -> String {
    gtk4::glib::DateTime::from_unix_local(seconds)
        .ok()
        .and_then(|when| when.format("%x").ok())
        .map(|formatted| formatted.to_string())
        .unwrap_or_else(|| seconds.to_string())
}

pub fn accept_seat(
    base_url: &str,
    token: Option<&str>,
    code: &str,
    sub: &str,
) -> Result<String, SeatError> {
    let body = post_json(
        base_url,
        "/seat/accept",
        token,
        &serde_json::json!({ "code": code, "sub": sub }),
    )?;
    parse_lease(&body)
}

pub fn renew_seat(base_url: &str, token: Option<&str>, sub: &str) -> Result<String, SeatError> {
    let body = post_json(
        base_url,
        "/seat/renew",
        token,
        &serde_json::json!({ "sub": sub }),
    )?;
    parse_lease(&body)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(PATIENCE))
        .timeout_global(Some(PATIENCE))
        .http_status_as_error(false)
        .build()
        .into()
}

fn url(base_url: &str, path: &str) -> String {
    format!("{}{path}", base_url.trim_end_matches('/'))
}

fn read(
    answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<String, SeatError> {
    let mut response = answer.map_err(|error| SeatError::Unreachable(error.to_string()))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|error| SeatError::Unreadable(error.to_string()))?;
    if !(200..300).contains(&status) {
        return Err(SeatError::Refused { status, body });
    }
    Ok(body)
}

fn get(base_url: &str, path: &str, token: Option<&str>) -> Result<String, SeatError> {
    let mut request = agent().get(&url(base_url, path));
    if let Some(token) = token.filter(|token| !token.is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    read(request.call())
}

fn post_json(
    base_url: &str,
    path: &str,
    token: Option<&str>,
    body: &serde_json::Value,
) -> Result<String, SeatError> {
    let mut request = agent().post(&url(base_url, path));
    if let Some(token) = token.filter(|token| !token.is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    read(request.send_json(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_only_ever_moves_forward() {
        assert_eq!(bump(100, 50), 100);
        assert_eq!(bump(100, 150), 150);
    }

    fn seat_store(name: &str) -> crate::store::Store {
        let directory =
            std::env::temp_dir().join(format!("whelk-linux-seat-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("seat-{name}.sqlite"));
        let _ = std::fs::remove_file(&path);
        crate::store::Store::open(&path, "test-key").expect("opens")
    }

    // The seat-pair golden path on Linux, headless: a client paired to a Whelk
    // Server by seat opens a new chat and a message round-trips to a reply. The
    // GUI arm and submit wrap these same shared calls, so this drives the seam
    // without a GTK window. The lease -> bearer step is the exact decision the
    // GUI `seat_aware` makes.
    #[test]
    fn a_seat_paired_client_opens_a_new_chat_and_round_trips_a_reply() {
        let reply = vec![
            serde_json::json!({ "type": "message_start", "message_id": "a1", "role": "assistant" }),
            serde_json::json!({
                "type": "message_delta",
                "message_id": "a1",
                "channel": "text",
                "text": "Whelk keeps your chat on hardware you own."
            }),
            serde_json::json!({ "type": "message_end", "message_id": "a1", "stop_reason": "natural" }),
        ];
        let hub = whelk_server_client::fake::FakeHub::whelk_server(&["qwen3"], reply);

        // Pair to the Whelk Server by seat: a tokenless hub row and a stored
        // seat lease for it.
        let store = seat_store("golden-path");
        let server = crate::store::Server {
            id: "hub".to_string(),
            name: "Your server".to_string(),
            base_url: hub.base_url().to_string(),
            kind: crate::store::KIND_WHELK_HUB.to_string(),
            dialect: "generic".to_string(),
            default_model: Some("qwen3".to_string()),
            has_api_key: false,
            workspace: Some("/srv/work".to_string()),
            cached_models_json: None,
            shared_from: None,
            created_at: 1,
        };
        store.upsert_server(&server).expect("writes the hub row");
        store
            .set_setting(SEAT_SERVER_KEY, &server.id)
            .expect("records the seat server");
        store
            .set_setting(SEAT_LEASE_KEY, "test-seat-lease")
            .expect("records the seat lease");

        // The seat lease is the paired hub's chat credential, so the seat-paired
        // hub is a usable chat backend. A tokenless hub with no lease is a dead
        // end.
        let bearer = whelk_core::seat_report::bearer_for_server(
            server.id.clone(),
            None,
            store.setting(SEAT_SERVER_KEY).expect("reads"),
            store.setting(SEAT_LEASE_KEY).expect("reads"),
        );
        assert_eq!(
            bearer.as_deref(),
            Some("test-seat-lease"),
            "the seat lease is the bearer for the hub it is on"
        );
        assert!(
            whelk_core::server_kind::is_chat_backend(&server.kind) && bearer.is_some(),
            "a seat-leased hub is a usable chat backend"
        );

        // New Chat opens a conversation on the seat-paired hub.
        store
            .create_conversation(&crate::store::Conversation {
                id: "c1".to_string(),
                title: "Work".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: Some(server.id.clone()),
                model_id: Some("qwen3".to_string()),
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("writes the conversation");
        assert_eq!(
            store.conversations().expect("reads").len(),
            1,
            "New Chat opens a conversation"
        );

        // The chat mints a session on the hub with the seat lease as the bearer.
        let session = whelk_server_client::create_session_naming(
            hub.base_url(),
            bearer.as_deref(),
            None,
            &whelk_server_client::SessionAsk {
                workspace: "/srv/work",
                model: "qwen3",
                ..Default::default()
            },
            "session",
        )
        .expect("the hub mints a session");
        assert_eq!(session, "ses_1");
        let minted = hub
            .seen()
            .into_iter()
            .find(|seen| seen.route() == "/session")
            .expect("POST /session");
        assert_eq!(
            minted.bearer.as_deref(),
            Some("test-seat-lease"),
            "the session is minted with the seat lease as the bearer"
        );

        // A message goes to the hub with the seat lease as the bearer.
        whelk_server_client::send_turn(
            hub.base_url(),
            bearer.as_deref(),
            None,
            &session,
            "Tell me about Whelk",
            &[],
            None,
        )
        .expect("the turn reaches the hub");
        let sent = hub
            .wait_for(Duration::from_secs(5), |seen| {
                seen.route().ends_with("/message")
            })
            .expect("the turn reached the hub");
        assert_eq!(
            sent.bearer.as_deref(),
            Some("test-seat-lease"),
            "the turn carries the seat lease as the bearer"
        );

        // The reply round-trips from the hub over the session stream.
        let (sender, receiver) = std::sync::mpsc::channel();
        let base = hub.base_url().to_string();
        let lease = bearer.clone();
        std::thread::spawn(move || {
            whelk_server_client::subscribe(
                &base,
                lease.as_deref(),
                None,
                &session,
                Some(-1),
                sender,
            );
        });
        let mut reply_text = String::new();
        while let Ok(update) = receiver.recv_timeout(Duration::from_secs(5)) {
            if let whelk_server_client::HubUpdate::Events(events) = update {
                for (json, _seq) in events {
                    reply_text.push_str(&json);
                }
                if reply_text.contains("hardware you own") {
                    break;
                }
            }
        }
        assert!(
            reply_text.contains("hardware you own"),
            "a message sent on the seat-paired hub round-trips to a reply"
        );
    }
}
