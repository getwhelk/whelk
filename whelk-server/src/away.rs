use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};
use whelk_core::event::SessionEvent;

use crate::brain::Brain;
use crate::session::{LoggedEvent, SessionStore};

const PER_CATEGORY: usize = 25;
const FACT_SCAN: u32 = 50;

fn basename(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
        .to_string()
}

fn truncate(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max {
        return trimmed.to_string();
    }
    let kept: String = trimmed.chars().take(max.saturating_sub(1)).collect();
    format!("{kept}\u{2026}")
}

fn item(title: &str, detail: &str, link: &str, at_ms: Option<i64>) -> Value {
    json!({ "title": title, "detail": detail, "link": link, "at_ms": at_ms })
}

fn newest_first(items: &mut [Value]) {
    items.sort_by(|a, b| {
        let at = |v: &Value| v["at_ms"].as_i64().unwrap_or(0);
        at(b).cmp(&at(a))
    });
}

fn approvals_in(
    log: &[LoggedEvent],
    since_ms: i64,
    session_title: &str,
    link: &str,
    out: &mut Vec<Value>,
) {
    let mut titles: HashMap<String, String> = HashMap::new();
    let mut resolved: HashSet<String> = HashSet::new();
    for logged in log {
        if let SessionEvent::PermissionRequest(request) = &logged.event {
            titles.insert(request.request_id.0.clone(), request.title.clone());
        }
    }
    for logged in log {
        if let SessionEvent::PermissionResolved(done) = &logged.event {
            resolved.insert(done.request_id.0.clone());
            if logged.at > since_ms {
                let what = titles
                    .get(&done.request_id.0)
                    .cloned()
                    .unwrap_or_else(|| "an action".to_string());
                out.push(item(
                    &format!("Approved: {what}"),
                    session_title,
                    link,
                    Some(logged.at),
                ));
            }
        }
    }
    for logged in log {
        if let SessionEvent::PermissionRequest(request) = &logged.event {
            if !resolved.contains(&request.request_id.0) {
                out.push(item(
                    &format!("Waiting: {}", request.title),
                    session_title,
                    link,
                    Some(logged.at),
                ));
            }
        }
    }
}

fn fact_items(brain: &Brain, viewer: &[String], since_ms: i64) -> Vec<Value> {
    let floor = whelk_core::brain::rfc3339_utc(since_ms.max(0) / 1000);
    let mut items: Vec<Value> = brain
        .episodes(viewer, FACT_SCAN)
        .unwrap_or_default()
        .into_iter()
        .filter(|episode| episode.at.as_deref().is_some_and(|at| at > floor.as_str()))
        .map(|episode| {
            json!({
                "title": truncate(&episode.text, 120),
                "detail": episode.label,
                "link": whelk_core::brain::brain_marker(episode.uuid.clone()),
                "at_ms": Value::Null,
            })
        })
        .collect();
    items.truncate(PER_CATEGORY);
    items
}

/// Build the "while you were away" summary for one seat (WHK-1913): what
/// changed since `since_ms`, which this device keeps. `scope_subject` limits
/// the sessions to the caller's seat; `viewer` carries the seat's access
/// labels, so the facts stay under them.
pub fn away(
    sessions: &SessionStore,
    brain: Option<&Brain>,
    viewer: &[String],
    scope_subject: Option<&str>,
    since_ms: i64,
) -> Value {
    let mut finished: Vec<Value> = Vec::new();
    let mut waiting: Vec<Value> = Vec::new();
    let mut approvals: Vec<Value> = Vec::new();
    for session in sessions.session_handles() {
        let summary = session.summary();
        if let Some(subject) = scope_subject {
            if summary.created_by.as_deref() != Some(subject) {
                continue;
            }
        }
        let log = session.log_snapshot();
        let title = match basename(&summary.workspace) {
            name if name.is_empty() => summary.session_id.clone(),
            name => name,
        };
        let link = summary.session_id.clone();
        match summary.status.as_str() {
            "done" => {
                let at = log.last().map(|logged| logged.at).unwrap_or(0);
                if at > since_ms {
                    finished.push(item(
                        &title,
                        &format!("{} turns", summary.turns),
                        &link,
                        Some(at),
                    ));
                }
            }
            "waiting_for_you" => {
                waiting.push(item(&title, "waiting for you", &link, None));
            }
            _ => {}
        }
        approvals_in(&log, since_ms, &title, &link, &mut approvals);
    }
    newest_first(&mut finished);
    newest_first(&mut approvals);
    finished.truncate(PER_CATEGORY);
    approvals.truncate(PER_CATEGORY);
    let facts = brain
        .map(|brain| fact_items(brain, viewer, since_ms))
        .unwrap_or_default();
    json!({
        "finished": finished,
        "waiting": waiting,
        "approvals": approvals,
        "facts": facts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::event::{
        PermissionRequest, PermissionRequestId, PermissionResolution, PermissionResolved,
    };

    fn request(id: &str, title: &str) -> SessionEvent {
        SessionEvent::PermissionRequest(PermissionRequest {
            request_id: PermissionRequestId(id.to_string()),
            tool_call_id: None,
            title: title.to_string(),
            detail: None,
            options: Vec::new(),
            kind: None,
            patterns: None,
            always_scope: None,
            working_directory: None,
            agent: None,
            reversibility: None,
            anchor: None,
        })
    }

    fn resolved(id: &str) -> SessionEvent {
        SessionEvent::PermissionResolved(PermissionResolved {
            request_id: PermissionRequestId(id.to_string()),
            resolution: PermissionResolution::TurnEnded,
        })
    }

    fn logged(at: i64, event: SessionEvent) -> LoggedEvent {
        LoggedEvent { seq: at, at, event }
    }

    #[test]
    fn approvals_list_the_given_since_and_the_still_pending() {
        let log = vec![
            logged(100, request("a", "push to main")),
            logged(150, resolved("a")),
            logged(200, request("b", "send email")),
        ];
        let mut out = Vec::new();
        approvals_in(&log, 120, "repo", "c1", &mut out);
        assert!(out.iter().any(|v| v["title"] == "Approved: push to main"));
        assert!(out.iter().any(|v| v["title"] == "Waiting: send email"));
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn an_approval_resolved_before_the_visit_is_not_listed() {
        let log = vec![
            logged(100, request("a", "push to main")),
            logged(150, resolved("a")),
        ];
        let mut out = Vec::new();
        approvals_in(&log, 160, "repo", "c1", &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn a_name_is_the_last_path_part_and_text_is_bounded() {
        assert_eq!(basename("/a/b/whelk-x"), "whelk-x");
        assert_eq!(basename(""), "");
        assert_eq!(truncate("short", 10), "short");
        assert!(truncate("a very long string to cut", 8).ends_with('\u{2026}'));
    }
}
