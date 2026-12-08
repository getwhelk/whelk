use std::ffi::{c_char, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::server::{
    Chat, ChatRequest, Follow, Run, RunResult, Server, ServerError, TurnAnswer, Work, WorkRequest,
};
use crate::{answer, borrow};

pub struct WhelkWork {
    work: Work,
    follow: Option<Follow>,
}

pub struct WhelkRun {
    run: Run,
    follow: Option<Follow>,
}

fn run_result_json(result: &RunResult) -> Value {
    json!({
        "diff": result.diff,
        "stop_reason": result.stop_reason,
        "metering": {
            "prompt_tokens": result.prompt_tokens,
            "completion_tokens": result.completion_tokens,
            "iterations": result.iterations,
        },
    })
}

pub struct WhelkChat {
    chat: Chat,
}

#[derive(Deserialize)]
struct ServerSpec {
    base_url: String,
    #[serde(default)]
    token: Option<String>,
}

#[derive(Deserialize)]
struct WorkSpec {
    workspace: String,
    model: String,
    prompt: String,
    #[serde(default)]
    system_prompt: Option<String>,
    #[serde(default)]
    policy: Option<String>,
}

#[derive(Deserialize)]
struct ChatSpec {
    model: String,
    #[serde(default)]
    system: Option<String>,
    #[serde(default)]
    messages: Vec<ChatMessage>,
    #[serde(default)]
    images: Vec<String>,
    #[serde(default)]
    conversation: Option<String>,
}

#[derive(Deserialize)]
struct ChatMessage {
    role: String,
    content: String,
}

fn server_of(text: Option<String>) -> Option<Server> {
    let spec: ServerSpec = serde_json::from_str(&text?).ok()?;
    Some(Server::new(spec.base_url, spec.token))
}

fn error_json(end: &ServerError) -> Value {
    json!({
        "error": {
            "reason": end.reason().map(|reason| serde_json::to_value(reason).unwrap_or(Value::Null)),
            "sentence": end.said().unwrap_or_else(|| whelk_server_client::sentence_for_end(end)),
            "underlying": end.underlying(),
        }
    })
}

fn done_json(outcome: Result<(), ServerError>) -> Option<String> {
    Some(match outcome {
        Ok(()) => "{}".to_string(),
        Err(end) => error_json(&end).to_string(),
    })
}

fn answer_json(answer: Option<&TurnAnswer>) -> Value {
    answer.map_or(
        Value::Null,
        |answer| json!({ "upstream": answer.upstream, "cloud": answer.cloud }),
    )
}

fn boxed<T>(make: impl FnOnce() -> Option<T>) -> *mut T {
    match catch_unwind(AssertUnwindSafe(make)).ok().flatten() {
        Some(value) => Box::into_raw(Box::new(value)),
        None => std::ptr::null_mut(),
    }
}

/// # Safety
///
/// `server_json` must be a valid, NUL-terminated C string.
#[no_mangle]
pub unsafe extern "C" fn whelk_models(server_json: *const c_char) -> *mut c_char {
    let server = borrow(server_json);
    answer(|| {
        let server = server_of(server)?;
        Some(match server.models() {
            Ok(models) => json!({
                "models": models
                    .iter()
                    .map(|model| json!({ "id": model.id, "cloud": model.cloud }))
                    .collect::<Vec<_>>()
            })
            .to_string(),
            Err(end) => error_json(&end).to_string(),
        })
    })
}

/// # Safety
///
/// `server_json` and `request_json` must be valid, NUL-terminated C strings,
/// and `error_json_out` must be null or point to writable storage for one
/// pointer, which receives a string to free with `whelk_string_free`.
#[no_mangle]
pub unsafe extern "C" fn whelk_work_start(
    server_json: *const c_char,
    request_json: *const c_char,
    error_json_out: *mut *mut c_char,
) -> *mut WhelkWork {
    let server = borrow(server_json);
    let request = borrow(request_json);
    let mut refusal: Option<String> = None;
    let work = boxed(|| {
        let server = server_of(server)?;
        let spec: WorkSpec = serde_json::from_str(&request?).ok()?;
        let mut request = WorkRequest::new(spec.workspace, spec.model, spec.prompt);
        if let Some(prompt) = spec.system_prompt {
            request = request.system_prompt(prompt);
        }
        if let Some(policy) = spec.policy {
            request = request.policy(policy);
        }
        match server.start_work(&request) {
            Ok(work) => Some(WhelkWork { work, follow: None }),
            Err(end) => {
                refusal = Some(error_json(&end).to_string());
                None
            }
        }
    });
    if !error_json_out.is_null() {
        *error_json_out = match refusal.map(CString::new) {
            Some(Ok(text)) => text.into_raw(),
            _ => std::ptr::null_mut(),
        };
    }
    work
}

/// # Safety
///
/// `server_json` and `session_id` must be valid, NUL-terminated C strings.
#[no_mangle]
pub unsafe extern "C" fn whelk_work_resume(
    server_json: *const c_char,
    session_id: *const c_char,
    cursor: i64,
) -> *mut WhelkWork {
    let server = borrow(server_json);
    let id = borrow(session_id);
    boxed(|| {
        Some(WhelkWork {
            work: server_of(server)?.resume(id?, cursor),
            follow: None,
        })
    })
}

/// # Safety
///
/// `work` must be a handle `whelk_work_start` or `whelk_work_resume` returned
/// and `whelk_work_free` has not freed.
#[no_mangle]
pub unsafe extern "C" fn whelk_work_id(work: *const WhelkWork) -> *mut c_char {
    let Some(work) = work.as_ref() else {
        return std::ptr::null_mut();
    };
    answer(|| Some(work.work.id().to_string()))
}

/// # Safety
///
/// `work` must be a live handle, as for `whelk_work_id`.
#[no_mangle]
pub unsafe extern "C" fn whelk_work_cursor(work: *const WhelkWork) -> i64 {
    work.as_ref()
        .map_or(crate::server::FROM_START, |work| work.work.cursor())
}

/// # Safety
///
/// `work` must be a live handle, as for `whelk_work_id`, used by one thread
/// at a time.
#[no_mangle]
pub unsafe extern "C" fn whelk_work_next_event(work: *mut WhelkWork) -> *mut c_char {
    let Some(work) = work.as_mut() else {
        return std::ptr::null_mut();
    };
    answer(|| {
        let follow = work.follow.get_or_insert_with(|| work.work.follow());
        Some(
            match follow.next() {
                Some(Ok(event)) => json!({ "event": event }),
                Some(Err(end)) => error_json(&end),
                None => json!({ "end": true }),
            }
            .to_string(),
        )
    })
}

/// # Safety
///
/// `work` must be a live handle, as for `whelk_work_id`, and `text` a valid,
/// NUL-terminated C string.
#[no_mangle]
pub unsafe extern "C" fn whelk_work_send(work: *mut WhelkWork, text: *const c_char) -> *mut c_char {
    let Some(work) = work.as_mut() else {
        return std::ptr::null_mut();
    };
    let text = borrow(text);
    answer(|| {
        let text = text?;
        work.follow = None;
        done_json(work.work.send(&text))
    })
}

/// # Safety
///
/// `work` must be a live handle, as for `whelk_work_id`, and `request_id` and
/// `option_id` valid, NUL-terminated C strings.
#[no_mangle]
pub unsafe extern "C" fn whelk_work_answer(
    work: *const WhelkWork,
    request_id: *const c_char,
    option_id: *const c_char,
) -> *mut c_char {
    let Some(work) = work.as_ref() else {
        return std::ptr::null_mut();
    };
    let request_id = borrow(request_id);
    let option_id = borrow(option_id);
    answer(|| done_json(work.work.answer(&request_id?, &option_id?)))
}

/// # Safety
///
/// `work` must be a live handle, as for `whelk_work_id`, and `model` a valid,
/// NUL-terminated C string.
#[no_mangle]
pub unsafe extern "C" fn whelk_work_set_model(
    work: *const WhelkWork,
    model: *const c_char,
) -> *mut c_char {
    let Some(work) = work.as_ref() else {
        return std::ptr::null_mut();
    };
    let model = borrow(model);
    answer(|| done_json(work.work.set_model(&model?)))
}

/// # Safety
///
/// `work` must be a live handle, as for `whelk_work_id`.
#[no_mangle]
pub unsafe extern "C" fn whelk_work_cancel(work: *const WhelkWork) -> *mut c_char {
    let Some(work) = work.as_ref() else {
        return std::ptr::null_mut();
    };
    answer(|| done_json(work.work.cancel()))
}

/// # Safety
///
/// `work` must be a live handle, as for `whelk_work_id`.
#[no_mangle]
pub unsafe extern "C" fn whelk_work_end(work: *const WhelkWork) -> *mut c_char {
    let Some(work) = work.as_ref() else {
        return std::ptr::null_mut();
    };
    answer(|| done_json(work.work.end()))
}

/// # Safety
///
/// `work` must be null or a handle this library returned that has not been
/// freed already.
#[no_mangle]
pub unsafe extern "C" fn whelk_work_free(work: *mut WhelkWork) {
    if work.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(work))));
}

/// # Safety
///
/// `server_json` and `request_json` must be valid, NUL-terminated C strings,
/// and `error_json_out` must be null or point to writable storage for one
/// pointer, which receives a string to free with `whelk_string_free`.
#[no_mangle]
pub unsafe extern "C" fn whelk_run_start(
    server_json: *const c_char,
    request_json: *const c_char,
    error_json_out: *mut *mut c_char,
) -> *mut WhelkRun {
    let server = borrow(server_json);
    let request = borrow(request_json);
    let mut refusal: Option<String> = None;
    let run = boxed(|| {
        let server = server_of(server)?;
        let config: Value = serde_json::from_str(&request?).ok()?;
        match server.start_run(&config) {
            Ok(run) => Some(WhelkRun { run, follow: None }),
            Err(end) => {
                refusal = Some(error_json(&end).to_string());
                None
            }
        }
    });
    if !error_json_out.is_null() {
        *error_json_out = match refusal.map(CString::new) {
            Some(Ok(text)) => text.into_raw(),
            _ => std::ptr::null_mut(),
        };
    }
    run
}

/// # Safety
///
/// `run` must be a handle `whelk_run_start` returned and `whelk_run_free` has
/// not freed.
#[no_mangle]
pub unsafe extern "C" fn whelk_run_id(run: *const WhelkRun) -> *mut c_char {
    let Some(run) = run.as_ref() else {
        return std::ptr::null_mut();
    };
    answer(|| Some(run.run.id().to_string()))
}

/// # Safety
///
/// `run` must be a live handle, as for `whelk_run_id`, used by one thread at a
/// time. It returns `{"event": ...}` per event, `{"end": true}` at the end of
/// the stream, or `{"error": ...}`.
#[no_mangle]
pub unsafe extern "C" fn whelk_run_next_event(run: *mut WhelkRun) -> *mut c_char {
    let Some(run) = run.as_mut() else {
        return std::ptr::null_mut();
    };
    answer(|| {
        let follow = run.follow.get_or_insert_with(|| run.run.follow());
        Some(
            match follow.next() {
                Some(Ok(event)) => json!({ "event": event }),
                Some(Err(end)) => error_json(&end),
                None => json!({ "end": true }),
            }
            .to_string(),
        )
    })
}

/// # Safety
///
/// `run` must be a live handle, as for `whelk_run_id`. It blocks until the
/// run's loop finishes, then returns `{"diff", "stop_reason", "metering"}` or
/// `{"error": ...}`. The session stays open until `whelk_run_free`.
#[no_mangle]
pub unsafe extern "C" fn whelk_run_result(run: *const WhelkRun) -> *mut c_char {
    let Some(run) = run.as_ref() else {
        return std::ptr::null_mut();
    };
    answer(|| {
        Some(match run.run.wait_result() {
            Ok(result) => run_result_json(&result).to_string(),
            Err(end) => error_json(&end).to_string(),
        })
    })
}

/// # Safety
///
/// `run` must be a live handle, as for `whelk_run_id`.
#[no_mangle]
pub unsafe extern "C" fn whelk_run_cancel(run: *const WhelkRun) -> *mut c_char {
    let Some(run) = run.as_ref() else {
        return std::ptr::null_mut();
    };
    answer(|| done_json(run.run.cancel()))
}

/// # Safety
///
/// `run` must be null or a handle this library returned that has not been freed
/// already. Freeing ends the session, which tears the sandbox down and drops
/// the run's grants.
#[no_mangle]
pub unsafe extern "C" fn whelk_run_free(run: *mut WhelkRun) {
    if run.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let run = Box::from_raw(run);
        let _ = run.run.end();
    }));
}

/// # Safety
///
/// `server_json` and `request_json` must be valid, NUL-terminated C strings.
#[no_mangle]
pub unsafe extern "C" fn whelk_chat_start(
    server_json: *const c_char,
    request_json: *const c_char,
) -> *mut WhelkChat {
    let server = borrow(server_json);
    let request = borrow(request_json);
    boxed(|| {
        let server = server_of(server)?;
        let spec: ChatSpec = serde_json::from_str(&request?).ok()?;
        let mut request = ChatRequest::new(spec.model);
        if let Some(system) = spec.system {
            request = request.system(system);
        }
        for message in spec.messages {
            request = match message.role.as_str() {
                "user" => request.user(message.content),
                "assistant" => request.assistant(message.content),
                _ => return None,
            };
        }
        for image in spec.images {
            request = request.image(image);
        }
        if let Some(conversation) = spec.conversation {
            request = request.conversation(conversation);
        }
        Some(WhelkChat {
            chat: server.chat(&request),
        })
    })
}

/// # Safety
///
/// `chat` must be a handle `whelk_chat_start` returned and `whelk_chat_free`
/// has not freed, used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn whelk_chat_next_event(chat: *mut WhelkChat) -> *mut c_char {
    let Some(chat) = chat.as_mut() else {
        return std::ptr::null_mut();
    };
    answer(|| {
        Some(
            match chat.chat.next() {
                Some(event) => json!({ "event": event }),
                None => json!({ "end": true, "answered_by": answer_json(chat.chat.answered_by()) }),
            }
            .to_string(),
        )
    })
}

/// # Safety
///
/// `chat` must be null or a handle this library returned that has not been
/// freed already.
#[no_mangle]
pub unsafe extern "C" fn whelk_chat_free(chat: *mut WhelkChat) {
    if chat.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(chat))));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;
    use std::time::Duration;
    use whelk_server_client::fake::{Answer, FakeHub};

    fn c(text: &str) -> CString {
        CString::new(text).unwrap()
    }

    unsafe fn json_of(pointer: *mut c_char) -> Value {
        assert!(!pointer.is_null(), "a null answer");
        let text = CStr::from_ptr(pointer).to_str().unwrap().to_string();
        crate::whelk_string_free(pointer);
        serde_json::from_str(&text).unwrap()
    }

    fn server(hub: &FakeHub) -> CString {
        c(&json!({ "base_url": hub.base_url(), "token": "t" }).to_string())
    }

    fn turn() -> Vec<Value> {
        vec![
            json!({"type": "message_start", "message_id": "a1", "role": "assistant"}),
            json!({"type": "message_delta", "message_id": "a1", "channel": "text", "text": "ok"}),
            json!({"type": "message_end", "message_id": "a1", "stop_reason": "natural"}),
            json!({"type": "done"}),
        ]
    }

    #[test]
    fn a_work_session_runs_through_the_c_abi_to_its_end() {
        let hub = FakeHub::whelk_server(&["whelk/code"], turn());
        let request =
            c(&json!({ "workspace": "/w", "model": "whelk/code", "prompt": "go" }).to_string());
        let mut error: *mut c_char = std::ptr::null_mut();

        unsafe {
            let work = whelk_work_start(server(&hub).as_ptr(), request.as_ptr(), &mut error);
            assert!(!work.is_null());
            assert!(error.is_null());
            let id = whelk_work_id(work);
            assert_eq!(CStr::from_ptr(id).to_str().unwrap(), "ses_1");
            crate::whelk_string_free(id);
            let mut types = Vec::new();
            loop {
                let next = json_of(whelk_work_next_event(work));
                if next["end"] == true {
                    break;
                }
                types.push(next["event"]["type"].as_str().unwrap().to_string());
            }
            assert_eq!(
                types,
                ["message_start", "message_delta", "message_end", "done"]
            );
            assert!(whelk_work_cursor(work) >= 4);
            whelk_work_free(work);
        }
    }

    #[test]
    fn a_refused_start_returns_null_and_says_why() {
        let hub = FakeHub::start(|_| Answer::Json(401, json!({ "error": "unauthorized" })));
        let request = c(&json!({ "workspace": "/w", "model": "m", "prompt": "go" }).to_string());
        let mut error: *mut c_char = std::ptr::null_mut();

        unsafe {
            let work = whelk_work_start(server(&hub).as_ptr(), request.as_ptr(), &mut error);
            assert!(work.is_null());
            let why = json_of(error);
            assert_eq!(why["error"]["reason"], "api_key_rejected");
            assert!(why["error"]["sentence"]
                .as_str()
                .is_some_and(|s| !s.is_empty()));
        }
    }

    #[test]
    fn a_chat_streams_through_the_c_abi() {
        let hub = FakeHub::start(|seen| {
            match seen.route() {
            "/v1/chat/completions" => Answer::Stream {
                frames: vec![
                    "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Hi.\"},\"finish_reason\":\"stop\"}]}\n\n".to_string(),
                    "data: [DONE]\n\n".to_string(),
                ],
                hold: Duration::from_millis(0),
            },
            _ => Answer::Json(404, json!({})),
        }
        });
        let request = c(
            &json!({ "model": "whelk/general", "messages": [{ "role": "user", "content": "hi" }] })
                .to_string(),
        );

        unsafe {
            let chat = whelk_chat_start(server(&hub).as_ptr(), request.as_ptr());
            assert!(!chat.is_null());
            let mut text = String::new();
            loop {
                let next = json_of(whelk_chat_next_event(chat));
                if next["end"] == true {
                    break;
                }
                if next["event"]["type"] == "message_delta" {
                    text.push_str(next["event"]["text"].as_str().unwrap());
                }
            }
            assert_eq!(text, "Hi.");
            whelk_chat_free(chat);
        }
    }

    #[test]
    fn the_models_come_back_as_json() {
        let hub = FakeHub::whelk_server(&["whelk/code", "lmstudio/qwen"], Vec::new());

        let models = unsafe { json_of(whelk_models(server(&hub).as_ptr())) };

        let ids: Vec<&str> = models["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["whelk/code", "lmstudio/qwen"]);
    }

    #[test]
    fn unreadable_arguments_and_null_handles_answer_null() {
        let bad = c("not json");
        unsafe {
            assert!(whelk_models(bad.as_ptr()).is_null());
            assert!(whelk_chat_start(bad.as_ptr(), bad.as_ptr()).is_null());
            assert!(whelk_work_next_event(std::ptr::null_mut()).is_null());
            assert_eq!(
                whelk_work_cursor(std::ptr::null()),
                crate::server::FROM_START
            );
            whelk_work_free(std::ptr::null_mut());
            whelk_chat_free(std::ptr::null_mut());
        }
    }
}
