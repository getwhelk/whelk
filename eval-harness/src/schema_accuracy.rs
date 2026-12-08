use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use whelk_core::tool_schema::validate_arguments;

use crate::runner::{endpoint_complete, CompleteFn};
use crate::types::{ChatMessage, ToolDef};
use crate::util::{now_iso, write_text};

pub const LIVE_NEEDS_BASE: &str = "The live run needs an endpoint. A Whelk model eval runs on the hub GPU (ADR-0112), not in CI. Give --base <url>, --model <id> and --samples <file>, or score a recorded run offline with --recorded <file>.";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Configuration {
    pub model: String,
    pub engine: String,
    pub version: String,
    #[serde(default)]
    pub flags: Vec<String>,
}

impl Configuration {
    pub fn key(&self) -> String {
        let mut flags = self.flags.clone();
        flags.sort();
        format!(
            "{}|{}|{}|{}",
            self.model,
            self.engine,
            self.version,
            flags.join(",")
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolCallSample {
    pub id: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolDef>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RecordedCall {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub returned_name: Option<String>,
    #[serde(default)]
    pub arguments: String,
    #[serde(default)]
    pub schema: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Failure {
    pub id: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Scorecard {
    pub model: String,
    pub engine: String,
    pub version: String,
    #[serde(default)]
    pub flags: Vec<String>,
    pub samples: usize,
    pub passed: usize,
    pub accuracy: f64,
    pub generated: String,
    #[serde(default)]
    pub failures: Vec<Failure>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Pass,
    Fail(String),
}

pub fn score_call(call: &RecordedCall) -> Verdict {
    let Some(name) = &call.returned_name else {
        return Verdict::Fail("the model returned no tool call".to_string());
    };
    let args: Value = match serde_json::from_str(&call.arguments) {
        Ok(value) => value,
        Err(error) => {
            return Verdict::Fail(format!("the arguments are not valid JSON: {error}"));
        }
    };
    if call.schema.is_null() {
        return Verdict::Fail(format!(
            "the model named the tool `{name}`, which the request did not offer"
        ));
    }
    match validate_arguments(&args, &call.schema) {
        Ok(()) => Verdict::Pass,
        Err(reason) => Verdict::Fail(reason),
    }
}

pub fn score(
    config: &Configuration,
    calls: &[RecordedCall],
    now: &dyn Fn() -> String,
) -> Scorecard {
    let mut passed = 0usize;
    let mut failures = Vec::new();
    for call in calls {
        match score_call(call) {
            Verdict::Pass => passed += 1,
            Verdict::Fail(reason) => failures.push(Failure {
                id: call.id.clone(),
                reason,
            }),
        }
    }
    let samples = calls.len();
    let accuracy = if samples == 0 {
        0.0
    } else {
        passed as f64 / samples as f64
    };
    Scorecard {
        model: config.model.clone(),
        engine: config.engine.clone(),
        version: config.version.clone(),
        flags: config.flags.clone(),
        samples,
        passed,
        accuracy,
        generated: now(),
        failures,
    }
}

pub fn drive_sample(sample: &ToolCallSample, complete: &CompleteFn) -> RecordedCall {
    let schemas: BTreeMap<String, Value> = sample
        .tools
        .iter()
        .map(|tool| (tool.name.clone(), tool.parameters.clone()))
        .collect();
    let empty = RecordedCall {
        id: sample.id.clone(),
        returned_name: None,
        arguments: String::new(),
        schema: Value::Null,
    };
    let Ok(out) = complete(&sample.messages, Some(&sample.tools)) else {
        return empty;
    };
    let Some(call) = out.tool_calls.and_then(|calls| calls.into_iter().next()) else {
        return empty;
    };
    let name = call.function.name;
    let schema = schemas.get(&name).cloned().unwrap_or(Value::Null);
    RecordedCall {
        id: sample.id.clone(),
        returned_name: Some(name),
        arguments: call.function.arguments,
        schema,
    }
}

pub fn run_live(
    config: &Configuration,
    samples: &[ToolCallSample],
    complete: &CompleteFn,
    now: &dyn Fn() -> String,
) -> (Vec<RecordedCall>, Scorecard) {
    let recorded: Vec<RecordedCall> = samples
        .iter()
        .map(|sample| drive_sample(sample, complete))
        .collect();
    let card = score(config, &recorded, now);
    (recorded, card)
}

pub fn read_samples(text: &str) -> Result<Vec<ToolCallSample>, String> {
    let mut out = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let sample: ToolCallSample = serde_json::from_str(line)
            .map_err(|error| format!("sample line {}: {error}", index + 1))?;
        out.push(sample);
    }
    Ok(out)
}

pub fn read_recorded(text: &str) -> Result<Vec<RecordedCall>, String> {
    let mut out = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let call: RecordedCall = serde_json::from_str(line)
            .map_err(|error| format!("recorded line {}: {error}", index + 1))?;
        out.push(call);
    }
    Ok(out)
}

pub fn write_scorecard(path: &Path, card: &Scorecard) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(card).unwrap_or_default();
    write_text(path, &format!("{json}\n"))
}

pub fn write_recorded(path: &Path, recorded: &[RecordedCall]) -> std::io::Result<()> {
    let mut buffer = String::new();
    for call in recorded {
        buffer.push_str(&serde_json::to_string(call).unwrap_or_default());
        buffer.push('\n');
    }
    write_text(path, &buffer)
}

fn safe(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

pub fn default_out(engine: &str) -> PathBuf {
    PathBuf::from(format!("eval-harness/{}-tool-accuracy.json", safe(engine)))
}

struct CliArgs {
    config: Configuration,
    out: PathBuf,
    recorded: Option<String>,
    base: Option<String>,
    key: Option<String>,
    samples: Option<String>,
    timeout_ms: Option<u64>,
}

fn get_all(argv: &[String], flag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < argv.len() {
        if argv[index] == flag {
            if let Some(value) = argv.get(index + 1) {
                out.push(value.clone());
            }
            index += 2;
        } else {
            index += 1;
        }
    }
    out
}

fn parse_args(argv: &[String]) -> Option<CliArgs> {
    let get = |flag: &str| {
        argv.iter()
            .position(|a| a == flag)
            .and_then(|i| argv.get(i + 1))
            .cloned()
    };
    let engine = get("--engine")?;
    let config = Configuration {
        model: get("--model")?,
        version: get("--engine-version")?,
        flags: get_all(argv, "--flag"),
        engine: engine.clone(),
    };
    Some(CliArgs {
        out: get("--out")
            .map(PathBuf::from)
            .unwrap_or_else(|| default_out(&engine)),
        recorded: get("--recorded"),
        base: get("--base"),
        key: get("--key"),
        samples: get("--samples"),
        timeout_ms: get("--timeout")
            .and_then(|s| s.parse::<u64>().ok())
            .map(|s| s * 1000),
        config,
    })
}

fn read_file(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("could not read {path}: {error}"))
}

fn finish(args: &CliArgs, recorded: &[RecordedCall], card: &Scorecard) -> i32 {
    if let Err(error) = write_scorecard(&args.out, card) {
        eprintln!("could not write the scorecard: {error}");
        return 1;
    }
    if args.recorded.is_none() {
        let path = args.out.with_extension("samples.jsonl");
        if let Err(error) = write_recorded(&path, recorded) {
            eprintln!("could not write the recorded calls: {error}");
            return 1;
        }
        println!(
            "Wrote {} recorded call(s) to {}.",
            recorded.len(),
            path.display()
        );
    }
    println!(
        "{} on {} {} scored {}/{} ({:.1}%). Scorecard: {}.",
        card.model,
        card.engine,
        card.version,
        card.passed,
        card.samples,
        card.accuracy * 100.0,
        args.out.display()
    );
    0
}

pub fn cli() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(args) = parse_args(&argv) else {
        eprintln!(
            "usage: eval-schema-accuracy --engine <name> --engine-version <ver> --model <id> [--flag <f>]... (--recorded <file> | --base <url> --samples <file> [--key <k>] [--timeout <s>]) [--out <path>]"
        );
        return 2;
    };
    if let Some(path) = &args.recorded {
        let text = match read_file(path) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("{error}");
                return 2;
            }
        };
        let calls = match read_recorded(&text) {
            Ok(calls) => calls,
            Err(error) => {
                eprintln!("{error}");
                return 2;
            }
        };
        let card = score(&args.config, &calls, &now_iso);
        return finish(&args, &calls, &card);
    }
    let (Some(base), Some(samples_path)) = (&args.base, &args.samples) else {
        eprintln!("{LIVE_NEEDS_BASE}");
        return 78;
    };
    let text = match read_file(samples_path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    let samples = match read_samples(&text) {
        Ok(samples) => samples,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    let complete: CompleteFn = endpoint_complete(
        base,
        &args.config.model,
        args.key.as_deref(),
        args.timeout_ms,
    );
    let (recorded, card) = run_live(&args.config, &samples, &complete, &now_iso);
    finish(&args, &recorded, &card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::CompleteOut;
    use crate::types::{ToolCall, ToolFunction};
    use serde_json::json;

    fn weather_schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "latitude": { "type": "number" },
                "scale": { "type": "string", "enum": ["c", "f"] }
            },
            "required": ["latitude"]
        })
    }

    fn call(id: &str, name: Option<&str>, arguments: &str, schema: Value) -> RecordedCall {
        RecordedCall {
            id: id.to_string(),
            returned_name: name.map(str::to_string),
            arguments: arguments.to_string(),
            schema,
        }
    }

    fn fixed_now() -> String {
        "2026-01-01T00:00:00.000Z".to_string()
    }

    #[test]
    fn a_well_formed_call_passes() {
        let verdict = score_call(&call(
            "a",
            Some("weather"),
            "{\"latitude\": 51.5, \"scale\": \"f\"}",
            weather_schema(),
        ));
        assert_eq!(verdict, Verdict::Pass);
    }

    #[test]
    fn a_missing_required_property_fails_with_the_oracle_reason() {
        let verdict = score_call(&call(
            "a",
            Some("weather"),
            "{\"scale\": \"f\"}",
            weather_schema(),
        ));
        match verdict {
            Verdict::Fail(reason) => assert!(reason.contains("latitude"), "{reason}"),
            Verdict::Pass => panic!("a missing required property must fail"),
        }
    }

    #[test]
    fn a_wrong_type_fails() {
        let verdict = score_call(&call(
            "a",
            Some("weather"),
            "{\"latitude\": \"warm\"}",
            weather_schema(),
        ));
        assert!(matches!(verdict, Verdict::Fail(_)));
    }

    #[test]
    fn arguments_that_are_not_json_fail() {
        let verdict = score_call(&call("a", Some("weather"), "{not json", weather_schema()));
        match verdict {
            Verdict::Fail(reason) => assert!(reason.contains("valid JSON"), "{reason}"),
            Verdict::Pass => panic!("malformed arguments must fail"),
        }
    }

    #[test]
    fn no_tool_call_fails() {
        let verdict = score_call(&call("a", None, "", Value::Null));
        assert!(matches!(verdict, Verdict::Fail(_)));
    }

    #[test]
    fn an_unknown_tool_fails() {
        let verdict = score_call(&call("a", Some("ghost"), "{}", Value::Null));
        match verdict {
            Verdict::Fail(reason) => assert!(reason.contains("ghost"), "{reason}"),
            Verdict::Pass => panic!("an unoffered tool must fail"),
        }
    }

    #[test]
    fn accuracy_counts_the_passing_share() {
        let config = Configuration {
            model: "m".to_string(),
            engine: "vllm".to_string(),
            version: "0.11.0".to_string(),
            flags: vec![],
        };
        let calls = vec![
            call(
                "1",
                Some("weather"),
                "{\"latitude\": 1.0}",
                weather_schema(),
            ),
            call("2", Some("weather"), "{\"scale\": \"f\"}", weather_schema()),
            call("3", None, "", Value::Null),
            call(
                "4",
                Some("weather"),
                "{\"latitude\": 2.0, \"scale\": \"c\"}",
                weather_schema(),
            ),
        ];
        let card = score(&config, &calls, &fixed_now);
        assert_eq!(card.samples, 4);
        assert_eq!(card.passed, 2);
        assert!((card.accuracy - 0.5).abs() < 1e-9);
        assert_eq!(card.failures.len(), 2);
        assert_eq!(card.engine, "vllm");
        assert_eq!(card.version, "0.11.0");
        assert_eq!(card.generated, "2026-01-01T00:00:00.000Z");
    }

    #[test]
    fn the_configuration_key_covers_more_than_the_model() {
        let defaults = Configuration {
            model: "kimi-k2.6".to_string(),
            engine: "vllm".to_string(),
            version: "0.11.0".to_string(),
            flags: vec![],
        };
        let constrained = Configuration {
            flags: vec!["--guided-decoding-backend=xgrammar".to_string()],
            ..defaults.clone()
        };
        assert_ne!(defaults.key(), constrained.key());
        assert!(defaults.key().contains("kimi-k2.6"));
    }

    #[test]
    fn the_configuration_key_sorts_flags() {
        let one = Configuration {
            model: "m".to_string(),
            engine: "vllm".to_string(),
            version: "1".to_string(),
            flags: vec!["b".to_string(), "a".to_string()],
        };
        let two = Configuration {
            flags: vec!["a".to_string(), "b".to_string()],
            ..one.clone()
        };
        assert_eq!(one.key(), two.key());
    }

    #[test]
    fn samples_round_trip_through_jsonl() {
        let sample = ToolCallSample {
            id: "s1".to_string(),
            messages: vec![ChatMessage::text("user", "weather in Paris in Fahrenheit")],
            tools: vec![ToolDef {
                name: "weather".to_string(),
                description: "get the weather".to_string(),
                parameters: weather_schema(),
            }],
        };
        let line = serde_json::to_string(&sample).unwrap();
        let parsed = read_samples(&format!("\n{line}\n")).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(serde_json::to_string(&parsed[0]).unwrap(), line);
    }

    #[test]
    fn recorded_calls_round_trip_through_jsonl() {
        let recorded = vec![
            call(
                "1",
                Some("weather"),
                "{\"latitude\": 1.0}",
                weather_schema(),
            ),
            call("2", None, "", Value::Null),
        ];
        let mut text = String::new();
        for recorded_call in &recorded {
            text.push_str(&serde_json::to_string(recorded_call).unwrap());
            text.push('\n');
        }
        assert_eq!(read_recorded(&text).unwrap(), recorded);
    }

    #[test]
    fn drive_sample_records_the_returned_call_and_its_schema() {
        let sample = ToolCallSample {
            id: "s1".to_string(),
            messages: vec![ChatMessage::text("user", "weather in Paris")],
            tools: vec![ToolDef {
                name: "weather".to_string(),
                description: String::new(),
                parameters: weather_schema(),
            }],
        };
        let complete: CompleteFn = Box::new(|_, _| {
            Ok(CompleteOut {
                content: None,
                tool_calls: Some(vec![ToolCall {
                    id: "c1".to_string(),
                    kind: "function".to_string(),
                    function: ToolFunction {
                        name: "weather".to_string(),
                        arguments: "{\"latitude\": 48.8}".to_string(),
                    },
                }]),
            })
        });
        let recorded = drive_sample(&sample, &complete);
        assert_eq!(recorded.returned_name.as_deref(), Some("weather"));
        assert_eq!(score_call(&recorded), Verdict::Pass);
    }

    #[test]
    fn drive_sample_records_a_silent_turn_as_no_call() {
        let sample = ToolCallSample {
            id: "s1".to_string(),
            messages: vec![ChatMessage::text("user", "hello")],
            tools: vec![ToolDef {
                name: "weather".to_string(),
                description: String::new(),
                parameters: weather_schema(),
            }],
        };
        let complete: CompleteFn = Box::new(|_, _| {
            Ok(CompleteOut {
                content: Some("hi".to_string()),
                tool_calls: None,
            })
        });
        let recorded = drive_sample(&sample, &complete);
        assert_eq!(recorded.returned_name, None);
        assert!(matches!(score_call(&recorded), Verdict::Fail(_)));
    }

    #[test]
    fn a_live_run_scores_each_sample() {
        let config = Configuration {
            model: "m".to_string(),
            engine: "vllm".to_string(),
            version: "0.11.0".to_string(),
            flags: vec![],
        };
        let samples = vec![ToolCallSample {
            id: "s1".to_string(),
            messages: vec![ChatMessage::text("user", "weather in Paris")],
            tools: vec![ToolDef {
                name: "weather".to_string(),
                description: String::new(),
                parameters: weather_schema(),
            }],
        }];
        let complete: CompleteFn = Box::new(|_, _| {
            Ok(CompleteOut {
                content: None,
                tool_calls: Some(vec![ToolCall {
                    id: "c1".to_string(),
                    kind: "function".to_string(),
                    function: ToolFunction {
                        name: "weather".to_string(),
                        arguments: "{\"latitude\": 48.8}".to_string(),
                    },
                }]),
            })
        });
        let (recorded, card) = run_live(&config, &samples, &complete, &fixed_now);
        assert_eq!(recorded.len(), 1);
        assert_eq!(card.passed, 1);
        assert!((card.accuracy - 1.0).abs() < 1e-9);
    }

    #[test]
    fn parse_args_reads_the_offline_path() {
        let argv: Vec<String> = [
            "--engine",
            "vllm",
            "--engine-version",
            "0.11.0",
            "--model",
            "kimi",
            "--flag",
            "--guided-decoding-backend=xgrammar",
            "--recorded",
            "run.jsonl",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let args = parse_args(&argv).expect("args");
        assert_eq!(args.config.engine, "vllm");
        assert_eq!(
            args.config.flags,
            vec!["--guided-decoding-backend=xgrammar"]
        );
        assert_eq!(args.recorded.as_deref(), Some("run.jsonl"));
        assert_eq!(
            args.out,
            PathBuf::from("eval-harness/vllm-tool-accuracy.json")
        );
    }

    #[test]
    fn parse_args_needs_the_core_configuration() {
        let argv: Vec<String> = ["--engine", "vllm", "--model", "kimi"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(parse_args(&argv).is_none());
    }
}
