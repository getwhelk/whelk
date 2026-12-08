use serde_json::{json, Map, Value};

use crate::codec::{base64_decode, base64_encode, Alphabet};
use crate::hub_wire::{HubCall, HubQuery};

pub const SERVER_REQUEST_SECONDS: u32 = 10;
pub const SYNC_PAGE_LIMIT: u32 = 500;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct LicenseInfo {
    pub license: String,
    pub org: String,
    pub seats: i64,
    pub assigned: i64,
    pub exp: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ServedModel {
    pub id: String,
    pub exposure: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct RenewableGrant {
    pub id: String,
    pub partner: String,
    pub allowed_models: Vec<String>,
    pub expires_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct StoredSegment {
    pub cursor: u64,
    pub conversation_tag: String,
    pub device_tag: String,
    pub seq: u64,
    pub sealed: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SegmentPage {
    pub segments: Vec<StoredSegment>,
    pub next: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
pub enum SlotAnswer {
    Unreadable,
    Empty,
    Filled { data: Vec<u8> },
}

fn call(method: &str, path: String, body: Option<Value>) -> HubCall {
    HubCall {
        method: method.into(),
        path,
        query: Vec::new(),
        body: body.map(|it| it.to_string()),
        timeout_seconds: SERVER_REQUEST_SECONDS,
        event_stream: false,
    }
}

fn segment(raw: &str) -> String {
    raw.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[uniffi::export]
pub fn seat_accept_call(code: String, sub: String) -> HubCall {
    call(
        "POST",
        "seat/accept".into(),
        Some(json!({ "code": code, "sub": sub })),
    )
}

#[uniffi::export]
pub fn seat_renew_call(sub: String) -> HubCall {
    call("POST", "seat/renew".into(), Some(json!({ "sub": sub })))
}

#[uniffi::export]
pub fn license_call() -> HubCall {
    call("GET", "enterprise/license".into(), None)
}

#[uniffi::export]
pub fn partner_grant_call(
    partner: String,
    allowed_models: Vec<String>,
    rate_per_min: i64,
    expires_seconds: i64,
    renewable: bool,
) -> HubCall {
    call(
        "POST",
        "partner/grant".into(),
        Some(json!({
            "partner": partner,
            "allowed_models": allowed_models,
            "rate_per_min": rate_per_min,
            "expires_seconds": expires_seconds,
            "renewable": renewable,
        })),
    )
}

#[uniffi::export]
pub fn served_models_call() -> HubCall {
    call("GET", "v1/models".into(), None)
}

#[uniffi::export]
pub fn partner_grants_call() -> HubCall {
    call("GET", "partner/grants".into(), None)
}

#[uniffi::export]
pub fn revoke_partner_grant_call(id: String) -> HubCall {
    call("DELETE", format!("partner/grants/{}", segment(&id)), None)
}

#[uniffi::export]
pub fn roster_invite_call() -> HubCall {
    call("POST", "roster/invite".into(), Some(json!({})))
}

#[uniffi::export]
pub fn roster_invite_code(body: String) -> Option<String> {
    filled(&object(&body)?, "code")
}

#[uniffi::export]
pub fn sync_segment_call(
    space: String,
    conversation_tag: String,
    device_tag: String,
    seq: u64,
    sealed: Vec<u8>,
) -> HubCall {
    call(
        "POST",
        format!("sync/{}/segments", segment(&space)),
        Some(json!({
            "conversation": conversation_tag,
            "device": device_tag,
            "seq": seq,
            "sealed": base64_encode(&sealed, Alphabet::Standard),
        })),
    )
}

#[uniffi::export]
pub fn sync_batch_call(space: String, body: String) -> HubCall {
    HubCall {
        body: Some(body),
        ..call(
            "POST",
            format!("sync/{}/segments/batch", segment(&space)),
            None,
        )
    }
}

#[uniffi::export]
pub fn sync_list_call(space: String, since: u64, limit: u32) -> HubCall {
    HubCall {
        query: vec![
            HubQuery {
                name: "since".into(),
                value: since.to_string(),
            },
            HubQuery {
                name: "limit".into(),
                value: limit.to_string(),
            },
        ],
        ..call("GET", format!("sync/{}/segments", segment(&space)), None)
    }
}

#[uniffi::export]
pub fn sync_create_link_call() -> HubCall {
    call("POST", "sync/links".into(), Some(json!({})))
}

#[uniffi::export]
pub fn sync_put_slot_call(link: String, slot: String, data: Vec<u8>) -> HubCall {
    call(
        "PUT",
        format!("sync/links/{}/{}", segment(&link), segment(&slot)),
        Some(json!({ "data": base64_encode(&data, Alphabet::Standard) })),
    )
}

#[uniffi::export]
pub fn sync_get_slot_call(link: String, slot: String) -> HubCall {
    call(
        "GET",
        format!("sync/links/{}/{}", segment(&link), segment(&slot)),
        None,
    )
}

#[uniffi::export]
pub fn sync_close_link_call(link: String) -> HubCall {
    call("DELETE", format!("sync/links/{}", segment(&link)), None)
}

#[uniffi::export]
pub fn sync_activity_call() -> HubCall {
    call("GET", "sync/activity".into(), None)
}

fn object(body: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(body) {
        Ok(Value::Object(object)) => Some(object),
        _ => None,
    }
}

fn filled(object: &Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .filter(|it| !it.is_empty())
        .map(str::to_string)
}

#[uniffi::export]
pub fn seat_lease(body: String) -> Option<String> {
    filled(&object(&body)?, "lease")
}

#[uniffi::export]
pub fn sync_activity(body: String) -> Option<bool> {
    object(&body)?.get("active").and_then(Value::as_bool)
}

#[uniffi::export]
pub fn partner_grant(body: String) -> Option<String> {
    filled(&object(&body)?, "grant")
}

#[uniffi::export]
pub fn license_info(body: String) -> Option<LicenseInfo> {
    let object = object(&body)?;
    if object.get("active").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let number = |key: &str| object.get(key).and_then(Value::as_i64).unwrap_or(0);
    Some(LicenseInfo {
        license: filled(&object, "license")?,
        org: object
            .get("org")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        seats: number("seats"),
        assigned: number("assigned"),
        exp: number("exp"),
    })
}

#[uniffi::export]
pub fn served_models(body: String) -> Vec<ServedModel> {
    let Some(rows) = object(&body)
        .and_then(|it| it.get("data").cloned())
        .and_then(|it| it.as_array().cloned())
    else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(Value::as_object)
        .filter_map(|row| {
            let id = row.get("id")?.as_str()?;
            (!id.starts_with("whelk/")).then(|| ServedModel {
                id: id.to_string(),
                exposure: row
                    .get("whelk_exposure")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            })
        })
        .collect()
}

#[uniffi::export]
pub fn renewable_grants(body: String) -> Vec<RenewableGrant> {
    let grants = object(&body)
        .and_then(|it| it.get("grants").cloned())
        .and_then(|it| it.as_array().cloned())
        .unwrap_or_default();
    grants
        .iter()
        .filter_map(|row| {
            let row = row.as_object()?;
            Some(RenewableGrant {
                id: row.get("id")?.as_str()?.to_string(),
                partner: row
                    .get("partner")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                allowed_models: row
                    .get("allowed_models")
                    .and_then(Value::as_array)
                    .map(|models| {
                        models
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                expires_at: row.get("expires_at").and_then(Value::as_i64).unwrap_or(0),
            })
        })
        .collect()
}

#[uniffi::export]
pub fn sync_cursor(body: String) -> Option<u64> {
    object(&body)?.get("cursor")?.as_u64()
}

#[uniffi::export]
pub fn sync_link(body: String) -> Option<String> {
    filled(&object(&body)?, "link")
}

#[uniffi::export]
pub fn sync_slot(body: String) -> SlotAnswer {
    let Some(object) = object(&body) else {
        return SlotAnswer::Unreadable;
    };
    match object.get("data") {
        None => SlotAnswer::Unreadable,
        Some(Value::String(text)) => match base64_decode(text, Alphabet::Standard) {
            Some(data) => SlotAnswer::Filled { data },
            None => SlotAnswer::Unreadable,
        },
        Some(_) => SlotAnswer::Empty,
    }
}

#[uniffi::export]
pub fn sync_segments(body: String) -> Option<SegmentPage> {
    let object = object(&body)?;
    let next = object.get("next")?.as_u64()?;
    let segments = object
        .get("segments")?
        .as_array()?
        .iter()
        .map(|row| {
            let row = row.as_object()?;
            Some(StoredSegment {
                cursor: row.get("cursor")?.as_u64()?,
                conversation_tag: row.get("conversation")?.as_str()?.to_string(),
                device_tag: row.get("device")?.as_str()?.to_string(),
                seq: row.get("seq")?.as_u64()?,
                sealed: base64_decode(row.get("sealed")?.as_str()?, Alphabet::Standard)?,
            })
        })
        .collect::<Option<_>>()?;
    Some(SegmentPage { segments, next })
}

#[uniffi::export]
pub fn seat_warning_days(exp: i64, now: i64) -> Option<i64> {
    crate::seat_report::final_week_days(exp, now)
}

#[uniffi::export]
pub fn server_request_seconds() -> u32 {
    SERVER_REQUEST_SECONDS
}

#[uniffi::export]
pub fn sync_page_limit() -> u32 {
    SYNC_PAGE_LIMIT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roster_invite_call_posts_an_empty_body_to_roster_invite() {
        let built = roster_invite_call();
        assert_eq!(built.method, "POST");
        assert_eq!(built.path, "roster/invite");
        assert_eq!(built.body.as_deref(), Some("{}"));
        assert!(built.query.is_empty());
    }

    #[test]
    fn the_sync_activity_call_gets_sync_activity_with_no_body() {
        let built = sync_activity_call();
        assert_eq!(built.method, "GET");
        assert_eq!(built.path, "sync/activity");
        assert_eq!(built.body, None);
        assert!(built.query.is_empty());
    }

    #[test]
    fn sync_activity_reads_the_active_flag() {
        assert_eq!(sync_activity(r#"{"active":true}"#.into()), Some(true));
        assert_eq!(sync_activity(r#"{"active":false}"#.into()), Some(false));
        assert_eq!(sync_activity("{}".into()), None);
        assert_eq!(sync_activity("not json".into()), None);
    }

    #[test]
    fn the_roster_invite_code_reads_a_non_empty_code() {
        assert_eq!(
            roster_invite_code(r#"{"code":"invite-123"}"#.into()),
            Some("invite-123".into())
        );
    }

    #[test]
    fn a_roster_answer_with_no_code_is_refused() {
        assert_eq!(roster_invite_code(r#"{"code":""}"#.into()), None);
        assert_eq!(roster_invite_code("{}".into()), None);
        assert_eq!(roster_invite_code("not json".into()), None);
    }
}
