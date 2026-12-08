use serde_json::Value;
use whelk_core::hub_wire::{
    hub_describe_tool_call, hub_reviewed_tool, hub_rollback_tool_call, hub_set_tool_call,
    hub_tool_review, HubCall,
};

use crate::{get_session, post, HubStreamEnd};

pub const MCP_KIND: &str = "mcp";
pub const OPENAPI_KIND: &str = "openapi";
pub const ADDED: &str = "add";
pub const REMOVED: &str = "remove";

pub use whelk_core::hub_wire::{ApiToolSource as ApiSource, ReviewedTool, ToolReview, ToolVersion};

pub fn replace(review: &mut ToolReview, tool: ReviewedTool) {
    if let Some(slot) = review.tools.iter_mut().find(|t| t.name == tool.name) {
        *slot = tool;
    }
}

pub fn tool_review(base_url: &str, token: Option<&str>) -> Result<ToolReview, HubStreamEnd> {
    let body = get_session(base_url, token, None, "tools")?;
    hub_tool_review(body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub fn set_tool(
    base_url: &str,
    token: Option<&str>,
    name: &str,
    enabled: bool,
) -> Result<ReviewedTool, HubStreamEnd> {
    change(
        base_url,
        token,
        hub_set_tool_call(name.to_string(), enabled),
    )
}

pub fn describe_tool(
    base_url: &str,
    token: Option<&str>,
    name: &str,
    text: &str,
) -> Result<ReviewedTool, HubStreamEnd> {
    change(
        base_url,
        token,
        hub_describe_tool_call(name.to_string(), text.to_string()),
    )
}

pub fn rollback_tool(
    base_url: &str,
    token: Option<&str>,
    name: &str,
    version: i64,
) -> Result<ReviewedTool, HubStreamEnd> {
    change(
        base_url,
        token,
        hub_rollback_tool_call(name.to_string(), version),
    )
}

fn change(
    base_url: &str,
    token: Option<&str>,
    call: HubCall,
) -> Result<ReviewedTool, HubStreamEnd> {
    let body: Value = call
        .body
        .as_deref()
        .and_then(|it| serde_json::from_str(it).ok())
        .unwrap_or(Value::Null);
    let answer = post(base_url, token, &call.path, &body)?;
    hub_reviewed_tool(answer.to_string()).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub fn review_from(value: &Value) -> Option<ToolReview> {
    hub_tool_review(value.to_string())
}

pub fn origin_label(tool: &ReviewedTool) -> String {
    let source = if tool.kind == OPENAPI_KIND {
        "OpenAPI"
    } else {
        "MCP server"
    };
    match tool.reads {
        Some(true) => format!("{source}, reads"),
        Some(false) => format!("{source}, changes data"),
        None => source.to_string(),
    }
}

pub fn version_heading(version: &ToolVersion) -> String {
    let when = utc_minute(version.at);
    match version.kind.as_str() {
        "origin" => format!("Version {}, from the source, {when}", version.version),
        "draft" => format!("Version {}, drafted by your model, {when}", version.version),
        "rollback" => format!(
            "Version {}, back to version {}, {when}",
            version.version,
            version.from.unwrap_or(0)
        ),
        _ => format!("Version {}, edited, {when}", version.version),
    }
}

pub fn diff_marker(op: &str) -> &'static str {
    match op {
        ADDED => "+",
        REMOVED => "-",
        _ => " ",
    }
}

pub const RULE: &str = "A tool on an MCP server that your server already had at the upgrade stays on. A new tool, a tool on a server added later, and each tool from an OpenAPI source start off. Add an OpenAPI source on your server's admin page. Its credential stays on the server.";

pub const LADDER_NOTE: &str = "Each call still goes through your approval ladder and the decision audit. Turning a tool off removes it from every session at the next turn.";

fn utc_minute(at: i64) -> String {
    let days = at.div_euclid(86_400);
    let seconds = at.rem_euclid(86_400);
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        seconds / 3600,
        seconds % 3600 / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/tools.json");
        serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("JSON")
    }

    #[test]
    fn the_listing_reads_from_the_shared_fixture() {
        let review = review_from(&fixture()).expect("readable");
        let names: Vec<&str> = review.tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["home.get_states", "scr.read"]);
        assert_eq!(origin_label(&review.tools[0]), "OpenAPI, reads");
        assert_eq!(origin_label(&review.tools[1]), "MCP server");
        let edit = &review.tools[1].versions[1];
        assert_eq!(edit.diff[0].op, REMOVED);
        assert_eq!(
            version_heading(edit),
            "Version 2, edited, 2025-10-09 08:53 UTC"
        );
        assert_eq!(review.sources[0].base_url, "http://10.0.0.2");
        assert!(review.sources[0].credential && !review.sources[0].drafting);
    }

    #[test]
    fn a_changed_row_replaces_its_own_tool() {
        let mut review = review_from(&fixture()).unwrap();
        let mut changed = review.tools[1].clone();
        changed.enabled = false;
        replace(&mut review, changed.clone());
        assert_eq!(review.tools[1], changed);
        assert!(!review.tools[0].enabled);
    }

    #[test]
    fn the_rule_and_the_ladder_note_match_the_apple_and_android_clients() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let apple = std::fs::read_to_string(root.join("Whelk/Views/ToolReviewView.swift"))
            .expect("Apple's tool review");
        let android =
            std::fs::read_to_string(root.join("android/app/src/main/res/values/strings.xml"))
                .expect("Android's strings")
                .replace("\\'", "'");
        for sentence in [RULE, LADDER_NOTE] {
            assert!(apple.contains(sentence), "Apple lacks: {sentence}");
            assert!(android.contains(sentence), "Android lacks: {sentence}");
        }
    }

    #[test]
    fn a_row_without_its_name_is_unreadable() {
        assert!(review_from(&json!({ "tools": [{ "enabled": true }] })).is_none());
    }
}
