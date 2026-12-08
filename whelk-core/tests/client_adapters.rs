use serde_json::Value;
use whelk_core::chat_mapper::Outcome;
use whelk_core::document_ingest::*;
use whelk_core::event::SessionEvent;
use whelk_core::image_generation::*;
use whelk_core::opencode::{OpenCodeMapper, PermissionLabels};
use whelk_core::pi::{pi_entries, pi_file_diff, PiLabels, PiMapper};

fn fixture(path: &str) -> String {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../WhelkKit/Tests/WhelkKitTests/Fixtures")
        .join(path);
    std::fs::read_to_string(root).unwrap()
}

fn frames(sse: &str) -> Vec<String> {
    sse.lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .map(str::to_string)
        .collect()
}

fn labels() -> PermissionLabels {
    PermissionLabels {
        title_template: "Allow {permission}?".into(),
        allow_once: "Allow once".into(),
        allow_always: "Always allow".into(),
        deny: "Don't allow".into(),
    }
}

fn opencode(file: &str, session: &str) -> (Vec<SessionEvent>, OpenCodeMapper) {
    let mut mapper = OpenCodeMapper::new(session, labels());
    let mut events = Vec::new();
    for frame in frames(&fixture(&format!("OpenCode/{file}"))) {
        events.extend(mapper.map(&frame));
    }
    events.extend(mapper.finish(Outcome::Completed));
    (events, mapper)
}

#[test]
fn an_opencode_tool_turn_announces_the_tool_and_ends_once() {
    let (events, _) = opencode("opencode_tool_turn.sse", "ses_07d026dd7ffeOu3mmff2WGXkpx");
    let starts = events
        .iter()
        .filter(|it| matches!(it, SessionEvent::ToolCallStart(_)))
        .count();
    let ends = events
        .iter()
        .filter(|it| matches!(it, SessionEvent::ToolCallEnd(_)))
        .count();
    assert!(starts > 0);
    assert_eq!(starts, ends);
    assert!(matches!(events.last(), Some(SessionEvent::Done)));
    assert_eq!(
        events
            .iter()
            .filter(|it| matches!(it, SessionEvent::Done))
            .count(),
        1
    );
}

#[test]
fn an_opencode_permission_ask_uses_the_labels_the_client_gave() {
    let (events, _) = opencode(
        "opencode_permission_ask.sse",
        "ses_07d00aef6ffe1CIwerReb0bUS7",
    );
    let request = events
        .iter()
        .find_map(|it| match it {
            SessionEvent::PermissionRequest(request) => Some(request),
            _ => None,
        })
        .unwrap();
    assert!(request.title.starts_with("Allow "));
    assert_eq!(request.options.len(), 3);
    assert_eq!(request.options[2].label, "Don't allow");
}

#[test]
fn an_opencode_frame_for_another_session_maps_to_nothing() {
    let (events, mapper) = opencode("opencode_tool_turn.sse", "ses_someone_else");
    assert_eq!(mapper.mapped_events(), 0);
    assert!(matches!(events.as_slice(), [SessionEvent::Done]));
}

fn pi_labels() -> PiLabels {
    PiLabels {
        allow: "Allow".into(),
        deny: "Don't allow".into(),
        untitled: "The agent needs a decision".into(),
    }
}

#[test]
fn a_pi_tool_turn_settles_with_one_done() {
    let mut mapper = PiMapper::new(Some("a-1".into()), pi_labels());
    let mut events = Vec::new();
    for line in fixture("Pi/tool_turn.jsonl").lines() {
        events.extend(mapper.map(line));
    }
    assert!(mapper.saw_settled());
    match events.first() {
        Some(SessionEvent::MessageStart(start)) => assert_eq!(start.message_id.0, "a-1"),
        other => panic!("first event {other:?}"),
    }
    assert!(matches!(events.last(), Some(SessionEvent::Done)));
}

#[test]
fn a_pi_edit_becomes_a_file_diff_and_another_tool_does_not() {
    let edit = pi_file_diff(
        "edit".into(),
        Some(r#"{"filePath":"a.txt","oldText":"one","newText":"two\nthree"}"#.into()),
    )
    .unwrap();
    assert_eq!((edit.additions, edit.deletions), (2, 1));
    assert_eq!(edit.status, "modified");
    assert!(edit.patch.contains("@@ -1,1 +1,2 @@"));
    assert!(pi_file_diff("read".into(), Some(r#"{"filePath":"a.txt"}"#.into())).is_none());
}

#[test]
fn pi_entries_replay_only_the_turn_after_the_last_person_message() {
    let response = r#"{"command":"get_entries","success":true,"data":{"entries":[
        {"type":"message","id":"e1","message":{"role":"user","content":"first"}},
        {"type":"message","id":"e2","message":{"role":"assistant","content":[{"type":"text","text":"old"}]}},
        {"type":"message","id":"e3","message":{"role":"user","content":"second"}},
        {"type":"message","id":"e4","message":{"role":"assistant","content":[{"type":"text","text":"new"}],"usage":{"input":3,"output":4}}}
    ]}}"#;
    let answer = pi_entries(response.into(), vec!["a-9".into()]).unwrap();
    let events: Vec<Value> = answer
        .events
        .iter()
        .map(|it| serde_json::from_str(it).unwrap())
        .collect();
    assert_eq!(events[0]["message_id"], "e4");
    assert_eq!(events[0]["supersedes"], "a-9");
    assert_eq!(events[1]["text"], "new");
    assert_eq!(events.last().unwrap()["type"], "done");
}

#[test]
fn an_image_request_has_the_dialect_shape() {
    let ask = ImageAsk {
        prompt: "a crab".into(),
        model: Some("flux".into()),
        width: 512,
        height: 768,
    };
    let openai = image_request(
        "http://mini.local:7860/".into(),
        ImageWireDialect::OpenaiCompatible,
        Some("key".into()),
        ask.clone(),
    );
    assert_eq!(openai.url, "http://mini.local:7860/v1/images/generations");
    let body: Value = serde_json::from_str(openai.body.as_deref().unwrap()).unwrap();
    assert_eq!(body["size"], "512x768");
    assert_eq!(body["model"], "flux");
    assert!(openai.headers.iter().any(|it| it.value == "Bearer key"));
    let a1111 = image_request(
        "http://mini.local:7860".into(),
        ImageWireDialect::Automatic1111,
        None,
        ask,
    );
    assert_eq!(a1111.url, "http://mini.local:7860/sdapi/v1/txt2img");
    let body: Value = serde_json::from_str(a1111.body.as_deref().unwrap()).unwrap();
    assert_eq!(body["batch_size"], 1);
    assert!(body.get("model").is_none());
}

#[test]
fn an_image_answer_decodes_with_or_without_a_data_url_prefix() {
    let png = vec![0x89, 0x50, 0x4E, 0x47];
    let openai = r#"{"data":[{"b64_json":"iVBORw=="}]}"#;
    assert_eq!(
        image_decode(ImageWireDialect::OpenaiCompatible, openai.into()),
        Some(png.clone())
    );
    let a1111 = r#"{"images":["data:image/png;base64,iVBORw=="]}"#;
    assert_eq!(
        image_decode(ImageWireDialect::Automatic1111, a1111.into()),
        Some(png.clone())
    );
    assert_eq!(
        image_decode(ImageWireDialect::Automatic1111, "{}".into()),
        None
    );
    assert_eq!(image_mime_type(png), "image/png");
    assert_eq!(image_mime_type(vec![0xFF, 0xD8, 0xFF, 0]), "image/jpeg");
}

#[test]
fn a_document_is_ingested_by_its_type_and_inlined_in_the_prompt() {
    let rule = |mime: Option<&str>, bytes: &[u8]| {
        ingest_rule(mime.map(str::to_string), bytes.to_vec()).map(|it| (it.kind, it.mime_type))
    };
    assert_eq!(
        rule(Some("Application/JSON; charset=utf-8"), b"{}"),
        Some((IngestKind::Text, "application/json".into()))
    );
    assert_eq!(
        rule(Some("image/heic"), b"x"),
        Some((IngestKind::Image, "image/heic".into()))
    );
    assert_eq!(
        rule(None, b"plain words"),
        Some((IngestKind::Text, "text/plain".into()))
    );
    assert_eq!(rule(None, &[0xFF, 0xFE]), None);
    assert_eq!(rule(Some("application/zip"), b"PK"), None);
    let prompt = prompt_with_documents(
        "Summarize.".into(),
        vec![
            PromptDocument {
                name: Some("notes.md".into()),
                text: Some("one".into()),
            },
            PromptDocument {
                name: None,
                text: None,
            },
        ],
    );
    assert_eq!(
        prompt,
        "Summarize.\n\nAttached file \"notes.md\":\none\n\nAttached file \"attachment\" (no extractable text)."
    );
}
