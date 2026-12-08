//! Deterministic approval anchors (ADR-0079, WHK-1179). A parked action that
//! sends, pays, books or drives a browser gets a preview of its exact effect,
//! built from the tool call, so the person approves the real thing and not a
//! claim. The strings are the payload, like the request title and detail.

use serde_json::Value;
use whelk_core::{AnchorField, AnchorKind, ApprovalAnchor};

/// The anchor for one call, or none when the action previews nothing special.
pub fn anchor_for(name: &str, args: &Value) -> Option<ApprovalAnchor> {
    let leaf = name.rsplit('.').next().unwrap_or(name).to_ascii_lowercase();
    if is_browser(&leaf) {
        return Some(browser_action(args));
    }
    if is_calendar(&leaf) {
        return Some(calendar_hold(args));
    }
    if is_send_or_pay(&leaf) {
        return Some(send_or_pay(args));
    }
    None
}

fn is_browser(leaf: &str) -> bool {
    ["click", "submit", "fill", "navigate", "type", "press"]
        .iter()
        .any(|verb| leaf.contains(verb))
}

fn is_calendar(leaf: &str) -> bool {
    leaf.contains("calendar") || leaf.contains("event") || leaf.contains("meeting")
}

fn is_send_or_pay(leaf: &str) -> bool {
    [
        "send", "email", "message", "post", "reply", "pay", "payment", "transfer", "charge",
    ]
    .iter()
    .any(|verb| leaf.contains(verb))
}

fn text(args: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        args.get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    })
}

fn field(label: &str, value: Option<String>) -> Option<AnchorField> {
    value.map(|value| AnchorField {
        label: label.to_string(),
        value,
    })
}

fn browser_action(args: &Value) -> ApprovalAnchor {
    let url = text(args, &["url", "href", "address"]);
    let action = text(args, &["action", "selector", "element", "button", "label"]);
    let summary = match (&action, &url) {
        (Some(action), Some(url)) => format!("In the browser: {action} on {url}"),
        (Some(action), None) => format!("In the browser: {action}"),
        (None, Some(url)) => format!("In the browser, open {url}"),
        (None, None) => "A browser action".to_string(),
    };
    ApprovalAnchor {
        kind: AnchorKind::BrowserAction,
        summary,
        fields: [field("URL", url), field("Action", action)]
            .into_iter()
            .flatten()
            .collect(),
        body: text(args, &["value", "text"]),
        tentative: false,
    }
}

fn calendar_hold(args: &Value) -> ApprovalAnchor {
    let title = text(args, &["title", "summary", "name"]).unwrap_or_else(|| "an event".to_string());
    ApprovalAnchor {
        kind: AnchorKind::CalendarHold,
        summary: format!("Hold \"{title}\" on your calendar as tentative"),
        fields: [
            field(
                "Starts",
                text(args, &["start", "start_time", "begins", "when"]),
            ),
            field("Ends", text(args, &["end", "end_time", "finishes"])),
            field("With", text(args, &["attendees", "with", "guests"])),
        ]
        .into_iter()
        .flatten()
        .collect(),
        body: None,
        tentative: true,
    }
}

fn send_or_pay(args: &Value) -> ApprovalAnchor {
    let recipient = text(args, &["to", "recipient", "email", "address", "payee"]);
    let amount = text(args, &["amount", "total", "price", "value"]);
    let subject = text(args, &["subject", "title"]);
    let summary = match (&amount, &recipient) {
        (Some(amount), Some(who)) => format!("Pay {amount} to {who}"),
        (Some(amount), None) => format!("Pay {amount}"),
        (None, Some(who)) => format!("Send to {who}"),
        (None, None) => "Send a message".to_string(),
    };
    ApprovalAnchor {
        kind: AnchorKind::SendOrPay,
        summary,
        fields: [
            field("To", recipient),
            field("Amount", amount),
            field("Subject", subject),
        ]
        .into_iter()
        .flatten()
        .collect(),
        body: text(args, &["body", "text", "message", "content"]),
        tentative: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_send_previews_the_exact_outbound() {
        let anchor = anchor_for(
            "google_workspace.gmail_send",
            &json!({"to": "a@b.com", "subject": "Hi", "body": "Hello there"}),
        )
        .expect("a send has an anchor");
        assert_eq!(anchor.kind, AnchorKind::SendOrPay);
        assert_eq!(anchor.summary, "Send to a@b.com");
        assert_eq!(anchor.body.as_deref(), Some("Hello there"));
        assert!(anchor
            .fields
            .iter()
            .any(|f| f.label == "To" && f.value == "a@b.com"));
    }

    #[test]
    fn a_payment_reads_the_amount_and_the_payee() {
        let anchor = anchor_for(
            "stripe.charge",
            &json!({"amount": "$40.00", "payee": "Acme"}),
        )
        .expect("a payment has an anchor");
        assert_eq!(anchor.summary, "Pay $40.00 to Acme");
    }

    #[test]
    fn a_calendar_action_lands_tentative() {
        let anchor = anchor_for(
            "google_workspace.calendar_create_event",
            &json!({"summary": "Sync", "start": "2pm"}),
        )
        .expect("a calendar action has an anchor");
        assert_eq!(anchor.kind, AnchorKind::CalendarHold);
        assert!(anchor.tentative);
        assert!(anchor.summary.contains("Sync"));
    }

    #[test]
    fn a_browser_action_previews_the_click() {
        let anchor = anchor_for(
            "browser.click",
            &json!({"url": "https://example.com", "button": "Buy"}),
        )
        .expect("a browser action has an anchor");
        assert_eq!(anchor.kind, AnchorKind::BrowserAction);
        assert!(anchor.summary.contains("Buy"));
    }

    #[test]
    fn a_plain_tool_has_no_anchor() {
        assert!(anchor_for("read_file", &json!({"path": "src/main.rs"})).is_none());
        assert!(anchor_for("run_build", &json!({})).is_none());
    }
}
