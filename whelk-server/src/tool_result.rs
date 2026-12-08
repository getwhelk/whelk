use serde_json::{Map, Value};
use std::path::Path;
use whelk_core::event::ModelView;

pub const FIELDS: &str = "fields";
pub const SPILL_ABOVE_BYTES: usize = 16 * 1024;
const HEAD_BYTES: usize = 2 * 1024;
const RESULTS_DIR: &str = ".whelk/results";

pub struct ForModel {
    pub text: String,
    pub view: Option<ModelView>,
}

pub fn with_fields(schema: Value) -> Value {
    let mut schema = schema;
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        properties.entry(FIELDS).or_insert_with(|| {
            serde_json::json!({
                "type": "array",
                "items": { "type": "string" },
                "description": "Optional. The result fields to keep, as dot paths such as `items.title`. A path walks through each array element. Omit it to get the whole result."
            })
        });
    }
    schema
}

pub fn declares_fields(schema: &Value) -> bool {
    schema
        .get("properties")
        .and_then(|properties| properties.get(FIELDS))
        .is_some()
}

pub fn take_fields(args: &mut Value) -> Vec<String> {
    let Some(asked) = args.as_object_mut().and_then(|map| map.remove(FIELDS)) else {
        return Vec::new();
    };
    asked
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|path| path.trim().trim_start_matches("$.").to_string())
        .filter(|path| !path.is_empty())
        .collect()
}

pub fn for_model(text: &str, fields: &[String], workspace: &Path, file_name: &str) -> ForModel {
    let mut view = ModelView::default();
    let mut sent = text.to_string();
    if !fields.is_empty() {
        sent = match serde_json::from_str::<Value>(text) {
            Ok(whole) => {
                view.fields = fields.to_vec();
                projected_text(&whole, fields)
            }
            Err(_) => format!(
                "The result is not JSON, so `fields` did not apply. The whole result follows.\n\n{text}"
            ),
        };
    }
    if sent.len() > SPILL_ABOVE_BYTES {
        if let Some(path) = spill(workspace, file_name, &sent) {
            sent = spilled_text(&path, &sent);
            view.file = Some(path);
        }
    }
    let saw_less = !view.fields.is_empty() || view.file.is_some();
    ForModel {
        text: sent,
        view: saw_less.then_some(view),
    }
}

fn projected_text(whole: &Value, fields: &[String]) -> String {
    let mut kept = Value::Null;
    for field in fields {
        let path: Vec<&str> = field.split('.').collect();
        if let Some(found) = pick(whole, &path) {
            merge(&mut kept, found);
        }
    }
    if is_empty(&kept) {
        return format!(
            "None of the fields {} are in the result. Its keys are: {}.",
            fields.join(", "),
            keys_of(whole)
        );
    }
    kept.to_string()
}

fn pick(value: &Value, path: &[&str]) -> Option<Value> {
    let Some((head, rest)) = path.split_first() else {
        return Some(value.clone());
    };
    match value {
        Value::Array(items) => Some(Value::Array(
            items
                .iter()
                .map(|item| pick(item, path).unwrap_or(Value::Object(Map::new())))
                .collect(),
        )),
        Value::Object(map) => {
            let inner = pick(map.get(*head)?, rest)?;
            Some(Value::Object(Map::from_iter([(head.to_string(), inner)])))
        }
        _ => None,
    }
}

fn merge(into: &mut Value, from: Value) {
    match (into, from) {
        (Value::Object(left), Value::Object(right)) => {
            for (key, value) in right {
                merge(left.entry(key).or_insert(Value::Null), value);
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            for (at, value) in right.into_iter().enumerate() {
                match left.get_mut(at) {
                    Some(slot) => merge(slot, value),
                    None => left.push(value),
                }
            }
        }
        (slot, value) => *slot = value,
    }
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Object(map) => map.is_empty(),
        Value::Array(items) => items.iter().all(is_empty),
        _ => false,
    }
}

fn keys_of(value: &Value) -> String {
    let first = match value {
        Value::Array(items) => items.first().unwrap_or(&Value::Null),
        other => other,
    };
    match first.as_object() {
        Some(map) if !map.is_empty() => map.keys().cloned().collect::<Vec<_>>().join(", "),
        _ => "none, because it is not a JSON object".to_string(),
    }
}

fn spill(workspace: &Path, file_name: &str, text: &str) -> Option<String> {
    let safe: String = file_name
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' => c,
            _ => '_',
        })
        .collect();
    let dir = workspace.join(RESULTS_DIR);
    let written = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join(".gitignore"), "*\n"))
        .and_then(|()| write_new(&dir, &safe, text));
    match written {
        Ok(name) => Some(format!("{RESULTS_DIR}/{name}")),
        Err(why) => {
            crate::log_warn!(
                "a tool result of {} bytes was not written to {RESULTS_DIR}/{safe}.txt ({why}), so the model reads it whole. Check that the workspace is writable.",
                text.len()
            );
            None
        }
    }
}

fn write_new(dir: &Path, stem: &str, text: &str) -> std::io::Result<String> {
    use std::io::Write;
    for copy in 1.. {
        let name = match copy {
            1 => format!("{stem}.txt"),
            n => format!("{stem}-{n}.txt"),
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join(&name))
        {
            Ok(mut file) => return file.write_all(text.as_bytes()).map(|()| name),
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(why) => return Err(why),
        }
    }
    unreachable!()
}

fn spilled_text(path: &str, text: &str) -> String {
    let mut cut = HEAD_BYTES.min(text.len());
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!(
        "The result is {} bytes, so Whelk wrote it to the workspace file {path}. Read the parts you need with read_file or grep on that path. Its first {cut} bytes:\n\n{}",
        text.len(),
        &text[..cut]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn workspace(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("whelk-result-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn fields_keep_only_the_named_paths_through_each_array() {
        let whole = json!({
            "total": 2,
            "items": [
                { "id": "WHK-1", "title": "a", "body": "long text" },
                { "id": "WHK-2", "title": "b", "body": "more text" }
            ]
        });
        let fields = vec!["items.id".to_string(), "total".to_string()];
        let sent = for_model(&whole.to_string(), &fields, &workspace("fields"), "c1");

        assert_eq!(
            serde_json::from_str::<Value>(&sent.text).unwrap(),
            json!({ "total": 2, "items": [{ "id": "WHK-1" }, { "id": "WHK-2" }] })
        );
        assert_eq!(sent.view.unwrap().fields, fields);
    }

    #[test]
    fn a_field_that_matches_nothing_names_the_keys_there_are() {
        let sent = for_model(
            r#"{"id":1,"title":"a"}"#,
            &["name".to_string()],
            &workspace("none"),
            "c1",
        );
        assert!(
            sent.text.contains("Its keys are: id, title."),
            "{}",
            sent.text
        );
    }

    #[test]
    fn fields_on_a_text_result_send_the_whole_text_and_say_so() {
        let sent = for_model("plain words", &["a".to_string()], &workspace("text"), "c1");
        assert!(sent.text.ends_with("plain words"));
        assert!(sent.view.is_none());
    }

    #[test]
    fn a_large_result_goes_to_a_workspace_file_and_the_model_gets_its_path() {
        let root = workspace("spill");
        let whole = "line of output\n".repeat(4_000);
        let sent = for_model(&whole, &[], &root, "ses 1/call:2");

        let view = sent.view.expect("the card marks the file");
        let path = view.file.expect("a path");
        assert_eq!(path, ".whelk/results/ses_1_call_2.txt");
        assert_eq!(std::fs::read_to_string(root.join(&path)).unwrap(), whole);
        assert!(sent.text.contains(&path));
        assert!(sent.text.contains(&format!("{} bytes", whole.len())));
        assert!(sent.text.len() < SPILL_ABOVE_BYTES / 4);
        let found = whelk_tools::execute(
            "grep",
            &json!({ "query": "line of output", "path": path, "max_results": 1 }),
            &root,
        )
        .unwrap();
        assert!(
            found.starts_with(&format!("{path}:1: line of output")),
            "{found}"
        );
    }

    #[test]
    fn two_results_with_the_same_call_id_keep_their_own_files() {
        let root = workspace("reused-id");
        let first = "first result\n".repeat(2_000);
        let second = "second result\n".repeat(2_000);
        let one = for_model(&first, &[], &root, "ses-call_0");
        let two = for_model(&second, &[], &root, "ses-call_0");

        let one = one.view.and_then(|view| view.file).expect("a first path");
        let two = two.view.and_then(|view| view.file).expect("a second path");
        assert_ne!(one, two);
        assert!(one.ends_with("ses-call_0.txt"), "{one}");
        assert!(two.ends_with("ses-call_0-2.txt"), "{two}");
        assert_eq!(std::fs::read_to_string(root.join(&one)).unwrap(), first);
        assert_eq!(std::fs::read_to_string(root.join(&two)).unwrap(), second);
    }

    #[test]
    fn a_small_result_reaches_the_model_whole() {
        let sent = for_model("short", &[], &workspace("small"), "c1");
        assert_eq!(sent.text, "short");
        assert!(sent.view.is_none());
    }

    #[test]
    fn a_tool_that_names_its_own_fields_argument_keeps_it() {
        let own = json!({ "type": "object", "properties": { "fields": { "type": "string" } } });
        assert_eq!(with_fields(own.clone()), own);
        assert!(declares_fields(&own));
        let plain = with_fields(json!({ "type": "object", "properties": {} }));
        assert_eq!(plain["properties"]["fields"]["type"], "array");
    }
}
