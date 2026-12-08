//! libwhelk: the stable C ABI over `whelk-core` (RD-158).
//!
//! **What this is for.** `whelk-core` is reached three ways today: Swift and
//! Kotlin through UniFFI, and Rust directly by the Linux client. A CLI, a TUI,
//! and any binding that is not Swift or Kotlin need a fourth: a plain C
//! interface that anything with an FFI can call. This is that interface. The
//! one Rust-only module is `server`, which runs a Work session on a Whelk Server
//! for a Rust caller that pins this crate (ADR-0138). `ARCHITECTURE.md` decision 43 carries the
//! reasoning, and §8 counts the four ways the core is reached.
//!
//! **It ships as a binary and never as source.** Tenet 8 is absolute and this
//! crate does not weaken it: `publish = false`, no crates.io, and what a
//! consumer receives is a signed library and the committed header beside it.
//! Duncan's answer, in session, when the row's own body called this "the
//! open-core candidate": the tenet wins, and the row's wording is superseded.
//!
//! ## The shape, and why it is this shape
//!
//! **JSON across the boundary, never a C struct.** The event model has dozens
//! of types and grows; mirroring them in a header would make every core change
//! a second edit in a language with no compiler help, which is the drift tenet
//! 5 exists to stop. A caller passes JSON in and reads JSON out, and the schema
//! is the one the wire fixtures already pin.
//!
//! **Every returned string is owned by the caller and freed by
//! `whelk_string_free`.** Rust allocated it, so Rust frees it: a `free()` from
//! the caller's allocator on a Rust `CString` is undefined behavior, and it is
//! the single most likely way to misuse this.
//!
//! **Nothing here can panic across the boundary.** A panic unwinding into C is
//! undefined behavior, so every entry point catches. A failure returns null or
//! an empty answer, which is the contract each function states.
//!
//! **No global state and no init call.** The pure functions translate their
//! arguments, so two threads need no lock. The Whelk Server calls in
//! `abi_server` hold a `WhelkWork` or `WhelkChat` handle, which one thread uses
//! at a time and frees once, as `libwhelk.h` says too.

mod abi_server;
pub mod server;

use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// The version of the core this library wraps, as a C string.
///
/// Freed with [`whelk_string_free`], like everything else this returns.
#[no_mangle]
pub extern "C" fn whelk_version() -> *mut c_char {
    answer(|| Some(whelk_core::whelk_core_version()))
}

/// The ABI version of this library.
///
/// **Separate from the core's version, deliberately.** The core moves whenever
/// the event model does; this number moves only when a signature here changes,
/// which is what a consumer compiled against the header actually cares about.
/// It is checked by `libwhelk.h`'s own constant, so a header and a library that
/// disagree are caught at build time rather than at the first call.
#[no_mangle]
pub extern "C" fn whelk_abi_version() -> u32 {
    ABI_VERSION
}

/// The one number a header and a library must agree on.
pub const ABI_VERSION: u32 = 4;

/// Free a string this library returned.
///
/// **The caller must not use `free`.** Rust allocated it and Rust has to
/// release it: mixing allocators is undefined behavior, and it is the mistake
/// this ABI is most likely to meet.
///
/// Null is accepted and does nothing, so a caller need not guard.
///
/// # Safety
///
/// The pointer must be one this library returned and must not have been freed
/// already.
#[no_mangle]
pub unsafe extern "C" fn whelk_string_free(text: *mut c_char) {
    if text.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| drop(CString::from_raw(text))));
}

/// Fold an event log into the transcript a client renders.
///
/// `events_json` is a JSON array of `{ "timestamp_ms": i64|null, "event_json":
/// string }`
/// in log order, which is the shape the record stores. The answer is the
/// projection as JSON, or null when the log cannot be read.
///
/// **Null means "this build refused the log", never "the log is empty".** An
/// empty log folds to an empty transcript, which is a JSON object rather than
/// null. A client that renders null as an empty transcript would show a person
/// a blank conversation for a log that is merely newer than the build, which is
/// the failure the Android client's visible decode error exists to prevent.
///
/// # Safety
///
/// `events_json` must be a valid, NUL-terminated C string.
#[no_mangle]
pub unsafe extern "C" fn whelk_fold_event_log(events_json: *const c_char) -> *mut c_char {
    let Some(input) = borrow(events_json) else {
        return std::ptr::null_mut();
    };
    answer(|| {
        #[derive(serde::Deserialize)]
        struct Row {
            /// **Optional, so a caller with no time can say so** rather than
            /// substitute its own clock. The core's own field is optional for
            /// the same reason, and a message folded from one of these carries
            /// no start time, which is the truth rather than a guess.
            #[serde(default)]
            timestamp_ms: Option<i64>,
            event_json: String,
        }
        let rows: Vec<Row> = serde_json::from_str(&input).ok()?;
        let events = rows
            .into_iter()
            .map(|row| whelk_core::projection::TimedEvent {
                timestamp_ms: row.timestamp_ms,
                event_json: row.event_json,
            })
            .collect();
        let folded = whelk_core::projection::fold_event_log(events);
        // The core answers with an empty string when it refuses, and this ABI
        // answers with null, so the two failures stay distinguishable.
        (!folded.is_empty()).then_some(folded)
    })
}

/// Read a pairing code, as JSON.
///
/// The answer carries the decoded code or the problem, which is the same shape
/// `decode_pairing_code` returns to every other client.
///
/// # Safety
///
/// `raw` must be a valid, NUL-terminated C string.
#[no_mangle]
pub unsafe extern "C" fn whelk_decode_pairing_code(raw: *const c_char) -> *mut c_char {
    let Some(raw) = borrow(raw) else {
        return std::ptr::null_mut();
    };
    answer(|| {
        let decoded = whelk_core::pairing::decode_pairing_code(raw);
        // **Through serde, not `Debug`.** The problem is an enum carrying data:
        // `UnsupportedVersion { version }` and `UnsupportedKind { kind }` both
        // hold something a caller acts on, and a `{:?}` rendering flattens them
        // into one string that has to be parsed back out with a regex over
        // Rust's own syntax. Tagged by the core's spelling, so the shape is
        // pinned where the enum is rather than by a derive nobody reads as a
        // contract.
        serde_json::to_string(&serde_json::json!({
            "code": decoded.code,
            "problem": decoded.problem,
        }))
        .ok()
    })
}

/// Parse a slash command from a composer line, as JSON.
///
/// # Safety
///
/// `line` must be a valid, NUL-terminated C string.
#[no_mangle]
pub unsafe extern "C" fn whelk_parse_command(line: *const c_char) -> *mut c_char {
    let Some(line) = borrow(line) else {
        return std::ptr::null_mut();
    };
    answer(|| {
        // **Structured, not `Debug`.** `Invalid` carries a refusal key and its
        // arguments precisely so a reader interpolates a sentence from its own
        // string table, and that design is unreachable through a rendering
        // like `Invalid { refusal: UnknownCommand, args: ["lop"] }`.
        serde_json::to_string(&whelk_core::composer::parse_command(&line)).ok()
    })
}

// MARK: - The plumbing, which is three functions and no cleverness

/// # Safety
///
/// `archive_json` must be a NUL-terminated string, or null, for the length of the call.
#[no_mangle]
pub unsafe extern "C" fn whelk_replay_script(archive_json: *const c_char) -> *mut c_char {
    let text = borrow(archive_json);
    answer(move || {
        let archive = whelk_core::session_archive::decode_session_archive(&text?).ok()?;
        serde_json::to_string(&whelk_core::replay::script_from_archive(&archive)).ok()
    })
}

/// # Safety
///
/// `reference_json` and `candidate_json` must each be a NUL-terminated string, or null, for the length of the call.
#[no_mangle]
pub unsafe extern "C" fn whelk_score(
    reference_json: *const c_char,
    candidate_json: *const c_char,
) -> *mut c_char {
    let reference = borrow(reference_json);
    let candidate = borrow(candidate_json);
    answer(move || {
        let reference = whelk_core::session_archive::decode_session_archive(&reference?).ok()?;
        let candidate = whelk_core::session_archive::decode_session_archive(&candidate?).ok()?;
        serde_json::to_string(&whelk_core::replay::score_archives(&reference, &candidate)).ok()
    })
}

/// Borrow a C string as a Rust `String`, or `None` when it cannot be one.
///
/// **Invalid UTF-8 is `None` rather than a lossy conversion.** A caller that
/// handed over bytes which are not text has a bug, and silently replacing them
/// with replacement characters would store that bug in an append-only log.
///
/// # Safety
///
/// The pointer must be null or a valid, NUL-terminated C string.
unsafe fn borrow(text: *const c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    CStr::from_ptr(text).to_str().ok().map(str::to_string)
}

/// Run a fallible answer and hand it back as a freshly allocated C string.
///
/// **Catches, because a panic unwinding into C is undefined behavior.** Every
/// entry point goes through this, so there is one place that promise is kept
/// rather than one per function.
///
/// A `None`, a panic, or a string containing an interior NUL all answer null.
/// The last is worth naming: a C string cannot hold a NUL, so a JSON payload
/// that somehow contained one has no representation here and must not be
/// truncated into a shorter, still-valid-looking answer.
fn answer(make: impl FnOnce() -> Option<String>) -> *mut c_char {
    let made = catch_unwind(AssertUnwindSafe(make)).ok().flatten();
    match made.map(CString::new) {
        Some(Ok(text)) => text.into_raw(),
        _ => std::ptr::null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read an answer back and free it, which is what every caller does.
    unsafe fn read(pointer: *mut c_char) -> Option<String> {
        if pointer.is_null() {
            return None;
        }
        let text = CStr::from_ptr(pointer).to_str().ok().map(str::to_string);
        whelk_string_free(pointer);
        text
    }

    fn c(text: &str) -> CString {
        CString::new(text).expect("no interior NUL in a test literal")
    }

    #[test]
    fn the_abi_version_is_the_one_the_header_declares() {
        assert_eq!(whelk_abi_version(), ABI_VERSION);
        let header = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("include/libwhelk.h"),
        )
        .expect("the header is committed beside the crate");
        assert!(
            header.contains(&format!("#define WHELK_ABI_VERSION {ABI_VERSION}")),
            "the header and the library disagree about the ABI version"
        );
    }

    #[test]
    fn the_version_is_the_cores() {
        let version = unsafe { read(whelk_version()) }.expect("a version");
        assert_eq!(version, whelk_core::whelk_core_version());
    }

    /// **Every returned pointer is freed by this library**, and freeing null is
    /// allowed so a caller need not guard.
    #[test]
    fn freeing_null_is_allowed() {
        unsafe { whelk_string_free(std::ptr::null_mut()) };
    }

    /// A null argument answers null rather than reading address zero.
    #[test]
    fn a_null_argument_answers_null() {
        unsafe {
            assert!(whelk_fold_event_log(std::ptr::null()).is_null());
            assert!(whelk_decode_pairing_code(std::ptr::null()).is_null());
            assert!(whelk_parse_command(std::ptr::null()).is_null());
        }
    }

    /// **An empty log folds to a transcript, and a refused log answers null.**
    ///
    /// The distinction is the whole reason this returns a pointer rather than a
    /// string: a client that rendered null as an empty transcript would show a
    /// blank conversation for a log it merely could not read.
    #[test]
    fn an_empty_log_and_a_refused_log_are_different_answers() {
        let empty = c("[]");
        let folded = unsafe { read(whelk_fold_event_log(empty.as_ptr())) };
        assert!(
            folded.is_some(),
            "an empty log is a transcript, not a refusal"
        );

        let nonsense = c("not json at all");
        assert!(unsafe { whelk_fold_event_log(nonsense.as_ptr()) }.is_null());
    }

    /// **A real log folds to the same transcript the other clients get.**
    ///
    /// Built from the shared wire fixture rather than from literals in this
    /// file, which is what every other parity suite loads. A hand-written event
    /// here would pin this ABI to a schema I had guessed at, and the first
    /// version of this test did exactly that and failed.
    #[test]
    fn a_log_folds_to_a_transcript() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the crate sits inside the repository")
            .join("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl");
        let text = std::fs::read_to_string(&fixture)
            .unwrap_or_else(|_| panic!("the shared fixture is at {}", fixture.display()));

        // One assistant turn, taken from the fixture's own lines so the schema
        // is the shipped one.
        let rows: Vec<serde_json::Value> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .filter(|line| line.contains("\"m1\""))
            .enumerate()
            .map(|(at, line)| {
                serde_json::json!({ "timestamp_ms": at as i64 + 1, "event_json": line })
            })
            .collect();
        assert!(!rows.is_empty(), "the fixture carries an m1 turn");

        let events = c(&serde_json::to_string(&rows).expect("json"));
        let folded = unsafe { read(whelk_fold_event_log(events.as_ptr())) }.expect("a transcript");
        assert!(
            folded.contains("messages"),
            "the projection carries its messages: {folded}"
        );
    }

    #[test]
    fn a_malformed_pairing_code_reports_its_problem() {
        let raw = c("not a code");
        let json = unsafe { read(whelk_decode_pairing_code(raw.as_ptr())) }.expect("an answer");
        assert!(json.contains("Malformed"), "{json}");
    }

    /// **The problem's fields survive the boundary**, which is the whole
    /// reason this goes through serde rather than `Debug`.
    ///
    /// A caller that wants to say "this code needs a newer Whelk" needs the
    /// number, and a `{:?}` rendering hands it a string to parse with a regex
    /// over Rust's own syntax.
    #[test]
    fn a_problem_carries_its_fields_rather_than_a_debug_string() {
        // A version this build does not read, which is the data-carrying case.
        let code = c("whelk://pair?blob=eyJ2ZXJzaW9uIjo5OX0");
        let json = unsafe { read(whelk_decode_pairing_code(code.as_ptr())) }.expect("an answer");
        let value: serde_json::Value = serde_json::from_str(&json).expect("real json");
        let problem = &value["problem"];
        assert!(
            problem.is_object() || problem.is_string(),
            "the problem is structured, not a Debug rendering: {json}"
        );
        assert!(
            !json.contains("{ version:"),
            "Rust Debug syntax reached a caller: {json}"
        );
    }

    /// **A parsed command is JSON a caller can read**, so `Invalid`'s refusal
    /// key and arguments stay reachable rather than being flattened into one
    /// string the reader would have to take apart.
    #[test]
    fn a_parsed_command_is_structured() {
        let line = c("/lop 5");
        let json = unsafe { read(whelk_parse_command(line.as_ptr())) }.expect("an answer");
        let value: serde_json::Value = serde_json::from_str(&json).expect("real json");
        assert!(
            value.is_object() || value.is_string(),
            "a command parses to JSON: {json}"
        );
        assert!(
            !json.contains("refusal:"),
            "Rust Debug syntax reached a caller: {json}"
        );
    }

    /// **Invalid UTF-8 is refused rather than replaced.** A caller that handed
    /// over bytes which are not text has a bug, and storing replacement
    /// characters in an append-only log would keep it for ever.
    #[test]
    fn bytes_that_are_not_text_are_refused() {
        // 0xFF is not valid UTF-8 in any position.
        let bytes = [0xFFu8, 0x00];
        let refused = unsafe { whelk_decode_pairing_code(bytes.as_ptr() as *const c_char) };
        assert!(refused.is_null());
    }
}
