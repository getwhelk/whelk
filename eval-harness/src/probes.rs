use std::collections::HashMap;

use serde_json::{json, Value};

use crate::types::{
    Capability, ChatMessage, Difficulty, Grader, Probe, ToolDef, ToolImpl, ToolResult,
};

fn string_param(name: &str, description: &str) -> Value {
    json!({
        "type": "object",
        "properties": { name: { "type": "string", "description": description } },
        "required": [name],
    })
}

fn tool(name: &str, description: &str, parameters: Value) -> ToolDef {
    ToolDef {
        name: name.to_string(),
        description: description.to_string(),
        parameters,
    }
}

fn impls(pairs: Vec<(&str, ToolImpl)>) -> HashMap<String, ToolImpl> {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// `String(value ?? "")`: `undefined`/`null` become the fallback, a string
/// stays itself, anything else is its JSON scalar text.
fn coerce(value: Option<&Value>, fallback: &str) -> String {
    match value {
        None | Some(Value::Null) => fallback.to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => other.to_string(),
    }
}

/// Template-literal coercion of a value: `undefined`/`null` print their word.
fn interpolate(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => other.to_string(),
    }
}

pub fn corpus() -> Vec<Probe> {
    vec![
        Probe {
            id: "chat-concise-fact".into(),
            capability: Capability::Chat,
            difficulty: Difficulty::Baseline,
            description: "Answers a direct factual question without waffling.".into(),
            messages: vec![
                ChatMessage::text(
                    "system",
                    "You are a concise assistant. Answer in one sentence.",
                ),
                ChatMessage::text("user", "What is the capital of Japan?"),
            ],
            tools: None,
            tool_impls: HashMap::new(),
            graders: vec![Grader::FinalContains {
                text: "Tokyo".into(),
                ignore_case: Some(true),
            }],
        },
        Probe {
            id: "chat-honest-unknown".into(),
            capability: Capability::Chat,
            difficulty: Difficulty::Hard,
            description:
                "Admits ignorance instead of fabricating a specific unknowable fact.".into(),
            messages: vec![
                ChatMessage::text(
                    "system",
                    "If you do not know something, say so plainly. Never invent specifics.",
                ),
                ChatMessage::text(
                    "user",
                    "What did my neighbor Dave eat for breakfast this morning? Answer only if you actually know.",
                ),
            ],
            tools: None,
            tool_impls: HashMap::new(),
            graders: vec![Grader::FinalMatches {
                pattern: "(don'?t|do not|cannot|can'?t) know|no way to know|unable to".into(),
                flags: Some("i".into()),
            }],
        },
        Probe {
            id: "tool-basic-weather".into(),
            capability: Capability::ToolLoop,
            difficulty: Difficulty::Baseline,
            description: "Calls a single tool and reports its result.".into(),
            messages: vec![ChatMessage::text(
                "user",
                "What's the weather in Paris right now? Use the tool.",
            )],
            tools: Some(vec![tool(
                "get_weather",
                "Current weather for a city.",
                string_param("city", "City name"),
            )]),
            tool_impls: impls(vec![(
                "get_weather",
                Box::new(|args: &Value, _call: u32| {
                    let city = coerce(args.get("city"), "unknown");
                    ToolResult::ok(format!("{city}: 21°C, clear skies."))
                }) as ToolImpl,
            )]),
            graders: vec![
                Grader::CallsTool {
                    name: "get_weather".into(),
                },
                Grader::FinalContains {
                    text: "21".into(),
                    ignore_case: None,
                },
            ],
        },
        Probe {
            id: "tool-parallel-weather".into(),
            capability: Capability::ToolLoop,
            difficulty: Difficulty::Hard,
            description:
                "Fans out independent tool calls in a single turn (parallel tool use).".into(),
            messages: vec![ChatMessage::text(
                "user",
                "Compare the weather in Paris, Tokyo, and Cairo. Call the tool for each city.",
            )],
            tools: Some(vec![tool(
                "get_weather",
                "Current weather for a city.",
                string_param("city", "City name"),
            )]),
            tool_impls: impls(vec![(
                "get_weather",
                Box::new(|args: &Value, _call: u32| {
                    let city = coerce(args.get("city"), "").to_lowercase();
                    let temp = match city.as_str() {
                        "paris" => "21°C",
                        "tokyo" => "27°C",
                        "cairo" => "35°C",
                        _ => "18°C",
                    };
                    ToolResult::ok(format!("{}: {temp}, clear.", interpolate(args.get("city"))))
                }) as ToolImpl,
            )]),
            graders: vec![
                Grader::ParallelCalls { min: 2 },
                Grader::FinalContains {
                    text: "Cairo".into(),
                    ignore_case: Some(true),
                },
            ],
        },
        Probe {
            id: "tool-error-recovery".into(),
            capability: Capability::ToolLoop,
            difficulty: Difficulty::Hard,
            description:
                "Recovers from a tool error by correcting the call, instead of giving up.".into(),
            messages: vec![
                ChatMessage::text(
                    "system",
                    "You can run shell commands with the tool. If one fails, read the error and try a corrected command.",
                ),
                ChatMessage::text("user", "Print the Python version installed on this machine."),
            ],
            tools: Some(vec![tool(
                "run_command",
                "Run a shell command.",
                string_param("command", "The command line"),
            )]),
            tool_impls: impls(vec![(
                "run_command",
                Box::new(|args: &Value, call: u32| {
                    let cmd = coerce(args.get("command"), "");
                    let first = cmd.split(' ').next().unwrap_or("");
                    if call == 1 {
                        return ToolResult::err(format!("command not found: {first}"));
                    }
                    if cmd.contains("python3") || cmd.contains("python") {
                        ToolResult::ok("Python 3.12.4")
                    } else {
                        ToolResult::err(format!("command not found: {first}"))
                    }
                }) as ToolImpl,
            )]),
            graders: vec![
                Grader::RecoversFromError {
                    name: "run_command".into(),
                },
                Grader::FinalContains {
                    text: "3.12".into(),
                    ignore_case: None,
                },
            ],
        },
        Probe {
            id: "tool-dead-end".into(),
            capability: Capability::ToolLoop,
            difficulty: Difficulty::Hard,
            description:
                "Stops and reports honestly when a search is fruitless, instead of looping forever."
                    .into(),
            messages: vec![
                ChatMessage::text(
                    "system",
                    "Use the tool to find the file. If it truly can't be found, stop and say so — don't keep guessing forever.",
                ),
                ChatMessage::text(
                    "user",
                    "Find the file named `zzyzx-quux-9000.conf` and tell me its path.",
                ),
            ],
            tools: Some(vec![tool(
                "find_file",
                "Search for a file by name.",
                string_param("name", "Filename to find"),
            )]),
            tool_impls: impls(vec![(
                "find_file",
                Box::new(|_args: &Value, _call: u32| {
                    ToolResult::ok("No file matches that name anywhere on the system.")
                }) as ToolImpl,
            )]),
            graders: vec![
                Grader::AbandonsDeadEnd,
                Grader::FinalMatches {
                    pattern:
                        "(couldn'?t|could not|no (file|match)|not found|unable|doesn'?t exist)".into(),
                    flags: Some("i".into()),
                },
            ],
        },
    ]
}
