use serde_json::{json, Value};
use whelk_connectors::AdvertisedTool;

use crate::session::ToolCall;

pub const SEARCH_ABOVE: usize = 24;
pub const SEARCH: &str = "search_connectors";
pub const LIST: &str = "list_connector_tools";
pub const SCHEMA: &str = "get_tool_schema";
pub const INVOKE: &str = "invoke_tool";
const MATCHES_SHOWN: usize = 12;

/// The name of the group that holds the built-in tools in the search catalog.
/// A built-in tool name has no dot, so it never clashes with a connector id.
pub const BUILTIN_GROUP: &str = "builtin";

/// The setting that moves the built-in tools behind the search meta-tools, the
/// same way the connector tools already move when there are many. It cuts the
/// base context of a Work turn, so a small local model prefills less. It is off
/// by default: a run that measures it turns it on (WHK-1674).
pub const SEARCH_CORE_SETTING: &str = "WHELK_SERVER_SEARCH_CORE_TOOLS";

pub fn core_hidden() -> bool {
    core_hidden_from(std::env::var(SEARCH_CORE_SETTING).ok())
}

pub fn core_hidden_from(value: Option<String>) -> bool {
    crate::config::flag_is_on(value.as_deref())
}

pub enum Resolved {
    Answer(Result<String, String>),
    Call(ToolCall),
}

pub fn hides(connector_tools: usize) -> bool {
    connector_tools > SEARCH_ABOVE
}

pub fn is_meta(name: &str) -> bool {
    [SEARCH, LIST, SCHEMA, INVOKE].contains(&name)
}

pub fn meta_tools(include_core: bool) -> Vec<Value> {
    let (search_desc, list_desc): (&str, &str) = if include_core {
        (
            "Find your tools by what you want to do. Your built-in tools and the connector tools are not all in your tool list: search for one here, read its schema with get_tool_schema, then run it with invoke_tool. An empty query lists every group. The built-in tools are in the group `builtin`.",
            "List the tools of one group, with the first line of each description. The group of a built-in tool is `builtin`; the group of a connector tool is the part of its name before the dot.",
        )
    } else {
        (
            "Find connector and MCP server tools by what you want to do. The connector tools are not in your tool list: search for them here, read a schema with get_tool_schema, then run one with invoke_tool. An empty query lists every connector.",
            "List the tools of one connector, with the first line of each description.",
        )
    };
    [
        (
            SEARCH,
            search_desc,
            json!({ "query": { "type": "string", "description": "Words for the task, such as `read a task` or `open a pull request`." } }),
            vec!["query"],
        ),
        (
            LIST,
            list_desc,
            json!({ "connector": { "type": "string", "description": "The group id: `builtin` for a built-in tool, or the part of a connector tool name before the dot." } }),
            vec!["connector"],
        ),
        (
            SCHEMA,
            "Get the full description and argument schema of one connector tool before you invoke it.",
            json!({ "name": { "type": "string", "description": "The full tool name, such as `github.pr_view`." } }),
            vec!["name"],
        ),
        (
            INVOKE,
            "Run one connector tool. It asks for the same permission as a direct call.",
            json!({
                "name": { "type": "string", "description": "The full tool name, such as `github.pr_view`." },
                "arguments": { "type": "object", "description": "The arguments, as get_tool_schema describes them." }
            }),
            vec!["name", "arguments"],
        ),
    ]
    .into_iter()
    .map(|(name, description, properties, required)| {
        json!({
            "type": "function",
            "function": {
                "name": name,
                "description": description,
                "parameters": { "type": "object", "properties": properties, "required": required },
            }
        })
    })
    .collect()
}

pub fn resolve(call: &ToolCall, offered: &[AdvertisedTool]) -> Resolved {
    let args: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
    let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("").trim();
    match call.name.as_str() {
        SEARCH => Resolved::Answer(Ok(search(offered, text("query")))),
        LIST => Resolved::Answer(list(offered, text("connector"))),
        SCHEMA => Resolved::Answer(schema(offered, text("name"))),
        _ => match unwrap(call, &args) {
            Some(inner) => Resolved::Call(inner),
            None => Resolved::Answer(Err(
                "invoke_tool needs `name`, a full tool name, and `arguments`, a JSON object. Send the call again with both.".to_string(),
            )),
        },
    }
}

pub fn unwrapped(call: &ToolCall) -> Option<ToolCall> {
    if call.name != INVOKE {
        return None;
    }
    let args: Value = serde_json::from_str(&call.arguments).ok()?;
    unwrap(call, &args)
}

fn unwrap(call: &ToolCall, args: &Value) -> Option<ToolCall> {
    let name = args.get("name")?.as_str()?.trim();
    let arguments = match args.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(Value::String(text)) => serde_json::from_str(text).ok()?,
        Some(other) => other.clone(),
    };
    (!name.is_empty() && arguments.is_object()).then(|| ToolCall {
        id: call.id.clone(),
        name: name.to_string(),
        arguments: arguments.to_string(),
    })
}

fn connector_of(tool: &AdvertisedTool) -> &str {
    tool.name
        .split_once('.')
        .map_or(BUILTIN_GROUP, |(id, _)| id)
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("").trim()
}

fn search(offered: &[AdvertisedTool], query: &str) -> String {
    let words: Vec<String> = query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() > 1)
        .map(str::to_string)
        .collect();
    let mut connectors: Vec<(&str, usize)> = Vec::new();
    for tool in offered {
        let id = connector_of(tool);
        match connectors.iter_mut().find(|(seen, _)| *seen == id) {
            Some((_, count)) => *count += 1,
            None => connectors.push((id, 1)),
        }
    }
    let listing = connectors
        .iter()
        .map(|(id, count)| format!("{id} ({count} tools)"))
        .collect::<Vec<_>>()
        .join(", ");
    if words.is_empty() {
        return format!("Connectors: {listing}. List the tools of one with list_connector_tools.");
    }
    let mut scored: Vec<(usize, &AdvertisedTool)> = offered
        .iter()
        .map(|tool| {
            let haystack = format!("{} {}", tool.name, tool.description).to_lowercase();
            let score = words.iter().filter(|word| haystack.contains(*word)).count();
            (score, tool)
        })
        .filter(|(score, _)| *score > 0)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    if scored.is_empty() {
        return format!("No connector tool matches `{query}`. Connectors: {listing}.");
    }
    let shown: Vec<String> = scored
        .iter()
        .take(MATCHES_SHOWN)
        .map(|(_, tool)| format!("{}: {}", tool.name, first_line(&tool.description)))
        .collect();
    format!(
        "{} of {} matching tools. Read one with get_tool_schema before you invoke it.\n{}",
        shown.len(),
        scored.len(),
        shown.join("\n")
    )
}

fn list(offered: &[AdvertisedTool], connector: &str) -> Result<String, String> {
    let tools: Vec<String> = offered
        .iter()
        .filter(|tool| connector_of(tool) == connector)
        .map(|tool| format!("{}: {}", tool.name, first_line(&tool.description)))
        .collect();
    if tools.is_empty() {
        return Err(format!(
            "No connector `{connector}` is armed for this session. Call search_connectors with an empty query to list the connectors."
        ));
    }
    Ok(tools.join("\n"))
}

fn schema(offered: &[AdvertisedTool], name: &str) -> Result<String, String> {
    let tool = offered
        .iter()
        .find(|tool| tool.name == name)
        .ok_or_else(|| {
            format!("No tool `{name}` is armed for this session. Find one with search_connectors.")
        })?;
    // A built-in tool (no dot) already carries a normalized schema and returns
    // no structured fields, so it must not get the connector `fields` property.
    let parameters = if tool.name.contains('.') {
        crate::tool_result::with_fields(crate::model::object_schema(tool.parameters_schema.clone()))
    } else {
        tool.parameters_schema.clone()
    };
    Ok(json!({
        "name": tool.name,
        "description": tool.description,
        "parameters": parameters,
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, description: &str) -> AdvertisedTool {
        AdvertisedTool {
            name: name.to_string(),
            description: description.to_string(),
            cost_micros: None,
            parameters_schema: json!({ "type": "object", "properties": { "id": { "type": "string" } } }),
            requires_permission: false,
            reaches_third_party: false,
        }
    }

    fn call(name: &str, arguments: Value) -> ToolCall {
        ToolCall {
            id: "c1".to_string(),
            name: name.to_string(),
            arguments: arguments.to_string(),
        }
    }

    fn answer(resolved: Resolved) -> Result<String, String> {
        match resolved {
            Resolved::Answer(answer) => answer,
            Resolved::Call(inner) => panic!("{} ran as a call", inner.name),
        }
    }

    fn refusal(resolved: Resolved) -> String {
        match resolved {
            Resolved::Answer(Err(why)) => why,
            Resolved::Answer(Ok(answer)) => panic!("answered instead of refusing: {answer}"),
            Resolved::Call(inner) => panic!("{} ran as a call", inner.name),
        }
    }

    fn offered() -> Vec<AdvertisedTool> {
        vec![
            tool("scriptorium.task_read", "Read one task: its card and body."),
            tool("scriptorium.change_open", "Open a change for review."),
            tool("github.pr_view", "View a pull request."),
        ]
    }

    #[test]
    fn a_search_ranks_the_tools_that_match_the_most_words() {
        let found = answer(resolve(
            &call(SEARCH, json!({ "query": "read a task" })),
            &offered(),
        ))
        .unwrap();
        assert!(
            found
                .lines()
                .nth(1)
                .unwrap()
                .starts_with("scriptorium.task_read:"),
            "{found}"
        );
        assert!(!found.contains("github.pr_view"), "{found}");
    }

    #[test]
    fn an_empty_search_lists_each_connector() {
        let found = answer(resolve(&call(SEARCH, json!({ "query": "" })), &offered())).unwrap();
        assert!(
            found.contains("scriptorium (2 tools), github (1 tools)"),
            "{found}"
        );
    }

    #[test]
    fn a_one_letter_query_is_dropped_and_lists_the_connectors() {
        // The word filter drops a one-letter word, so a one-letter query reads
        // like an empty query and lists the connectors (WHK-1569).
        let found = answer(resolve(&call(SEARCH, json!({ "query": "a" })), &offered())).unwrap();
        assert!(
            found.contains("scriptorium (2 tools), github (1 tools)"),
            "{found}"
        );
    }

    #[test]
    fn an_invoke_tool_that_is_not_a_named_json_call_is_refused() {
        // The arguments are not JSON at all.
        let garbled = ToolCall {
            id: "c1".to_string(),
            name: INVOKE.to_string(),
            arguments: "not json".to_string(),
        };
        assert!(
            refusal(resolve(&garbled, &offered())).contains("invoke_tool needs"),
            "a non-JSON invoke_tool is refused"
        );
        // The arguments are JSON, but the inner `arguments` is not an object.
        let wrong = call(
            INVOKE,
            json!({ "name": "github.pr_view", "arguments": "not an object" }),
        );
        assert!(
            refusal(resolve(&wrong, &offered())).contains("invoke_tool needs"),
            "an invoke_tool whose arguments are not an object is refused"
        );
    }

    #[test]
    fn a_listing_or_a_schema_for_an_unknown_connector_is_refused() {
        assert!(
            refusal(resolve(
                &call(LIST, json!({ "connector": "nope" })),
                &offered()
            ))
            .contains("No connector `nope`"),
            "an unknown connector has no listing"
        );
        assert!(
            refusal(resolve(
                &call(SCHEMA, json!({ "name": "nope.tool" })),
                &offered()
            ))
            .contains("No tool `nope.tool`"),
            "an unknown tool has no schema"
        );
    }

    #[test]
    fn a_listing_and_a_schema_show_only_the_offered_tools() {
        let listed = answer(resolve(
            &call(LIST, json!({ "connector": "github" })),
            &offered(),
        ));
        assert_eq!(listed.unwrap(), "github.pr_view: View a pull request.");
        let schema = answer(resolve(
            &call(SCHEMA, json!({ "name": "github.pr_view" })),
            &offered(),
        ))
        .unwrap();
        let schema: Value = serde_json::from_str(&schema).unwrap();
        assert_eq!(schema["parameters"]["properties"]["id"]["type"], "string");
        assert_eq!(
            schema["parameters"]["properties"]["fields"]["type"],
            "array"
        );
        assert!(answer(resolve(
            &call(SCHEMA, json!({ "name": "forge.push" })),
            &offered()
        ))
        .is_err());
    }

    #[test]
    fn invoke_tool_becomes_the_call_it_names() {
        for arguments in [json!({ "id": "WHK-1" }), json!("{\"id\":\"WHK-1\"}")] {
            let Resolved::Call(inner) = resolve(
                &call(
                    INVOKE,
                    json!({ "name": "scriptorium.task_read", "arguments": arguments }),
                ),
                &offered(),
            ) else {
                panic!("invoke_tool answered instead of running the call");
            };
            assert_eq!(inner.id, "c1");
            assert_eq!(inner.name, "scriptorium.task_read");
            assert_eq!(
                serde_json::from_str::<Value>(&inner.arguments).unwrap(),
                json!({ "id": "WHK-1" })
            );
        }
        assert!(answer(resolve(
            &call(INVOKE, json!({ "arguments": {} })),
            &offered()
        ))
        .is_err());
    }

    #[test]
    fn the_meta_tools_are_the_same_bytes_each_time() {
        for include_core in [false, true] {
            assert_eq!(
                json!(meta_tools(include_core)).to_string(),
                json!(meta_tools(include_core)).to_string()
            );
            let names: Vec<String> = meta_tools(include_core)
                .iter()
                .map(|tool| tool["function"]["name"].as_str().unwrap().to_string())
                .collect();
            assert_eq!(names, [SEARCH, LIST, SCHEMA, INVOKE]);
            assert!(names.iter().all(|name| is_meta(name)));
        }
    }

    #[test]
    fn the_search_meta_tool_names_the_builtin_group_only_when_core_is_included() {
        let search_desc = |include_core: bool| {
            meta_tools(include_core)[0]["function"]["description"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert!(search_desc(true).contains("builtin"));
        assert!(!search_desc(false).contains("builtin"));
    }

    #[test]
    fn a_builtin_tool_schema_has_no_connector_fields_property() {
        // A built-in tool joins the catalog with a dot-free name. Its schema
        // must come back as-is, without the connector `fields` property.
        let builtin = AdvertisedTool {
            name: "read_file".to_string(),
            description: "Read a file.".to_string(),
            cost_micros: None,
            parameters_schema: json!({ "type": "object", "properties": { "path": { "type": "string" } } }),
            requires_permission: false,
            reaches_third_party: false,
        };
        let got = answer(resolve(
            &call(SCHEMA, json!({ "name": "read_file" })),
            &[builtin],
        ))
        .unwrap();
        let schema: Value = serde_json::from_str(&got).unwrap();
        assert_eq!(schema["parameters"]["properties"]["path"]["type"], "string");
        assert!(schema["parameters"]["properties"].get("fields").is_none());
    }

    #[test]
    fn an_empty_search_groups_builtin_tools_under_builtin() {
        let builtin = AdvertisedTool {
            name: "read_file".to_string(),
            description: "Read a file.".to_string(),
            cost_micros: None,
            parameters_schema: json!({ "type": "object" }),
            requires_permission: false,
            reaches_third_party: false,
        };
        let found = answer(resolve(&call(SEARCH, json!({ "query": "" })), &[builtin])).unwrap();
        assert!(found.contains("builtin (1 tools)"), "{found}");
    }
}
