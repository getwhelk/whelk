use crate::event::{MessageId, Role, SessionEvent};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RetryPlan {
    pub keep: u32,
    pub supersedes: Option<u32>,
}

pub fn plan(roles: &[Role]) -> Option<RetryPlan> {
    let last_user = roles.iter().rposition(|role| *role == Role::User)?;
    let supersedes = roles[last_user + 1..]
        .iter()
        .rposition(|role| *role == Role::Assistant)
        .map(|offset| (last_user + 1 + offset) as u32);
    Some(RetryPlan {
        keep: (last_user + 1) as u32,
        supersedes,
    })
}

#[uniffi::export]
pub fn retry_plan(roles: Vec<String>) -> Option<RetryPlan> {
    let roles: Vec<Role> = roles
        .iter()
        .map(|wire| Role::from_wire(wire).unwrap_or(Role::Unknown))
        .collect();
    plan(&roles)
}

pub fn stamp_supersedes(event_json: String, replaced: &str) -> String {
    let Ok(SessionEvent::MessageStart(mut start)) = serde_json::from_str(&event_json) else {
        return event_json;
    };
    if start.role != Role::Assistant {
        return event_json;
    }
    start.supersedes = Some(MessageId::from(replaced));
    serde_json::to_string(&SessionEvent::MessageStart(start)).unwrap_or(event_json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_reply_start_names_the_message_it_replaces() {
        let start = r#"{"type":"message_start","message_id":"a2","role":"assistant"}"#;
        let stamped = stamp_supersedes(start.to_string(), "a1");
        assert!(stamped.contains(r#""supersedes":"a1""#), "{stamped}");

        let user = r#"{"type":"message_start","message_id":"u2","role":"user"}"#;
        assert_eq!(stamp_supersedes(user.to_string(), "a1"), user);

        let delta = r#"{"type":"message_delta","message_id":"a2","channel":"text","text":"hi"}"#;
        assert_eq!(stamp_supersedes(delta.to_string(), "a1"), delta);
    }
}
