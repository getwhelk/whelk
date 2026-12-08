/*
 * SPDX-License-Identifier: Apache-2.0
 *
 * libwhelk: the stable C ABI over whelk-core.
 *
 * Committed rather than generated, and checked against the library by
 * `the_abi_version_is_the_one_the_header_declares`: a header and a library that
 * disagree are caught by that test rather than by a caller at runtime.
 *
 * Every function returning `char *` returns memory this library allocated. The
 * caller frees it with `whelk_string_free` and never with `free`: Rust
 * allocated it, so Rust has to release it, and mixing allocators is undefined
 * behavior. It is the one way to misuse this interface that a compiler cannot
 * catch, so it is said on every function that returns one.
 *
 * A null return means the call could not answer. It never means "empty": an
 * empty log folds to an empty transcript, which is JSON, and a log this build
 * cannot read is null. A caller that renders the two the same shows somebody a
 * blank conversation for a log that is merely newer than the build.
 *
 * Nothing here keeps global state and nothing needs an init call. The pure
 * functions need no lock between threads. A WhelkWork or WhelkChat handle is
 * used by one thread at a time, and freed once with its own free function.
 */
#ifndef LIBWHELK_H
#define LIBWHELK_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * The ABI this header describes.
 *
 * Separate from the core's version on purpose: the core moves whenever the
 * event model does, and this number moves only when a signature below changes,
 * which is what a consumer compiled against this file actually cares about.
 */
#define WHELK_ABI_VERSION 4

/* The ABI the loaded library implements. Compare with WHELK_ABI_VERSION. */
uint32_t whelk_abi_version(void);

/* The version of whelk-core this library wraps. Free with whelk_string_free. */
char *whelk_version(void);

/*
 * Free a string this library returned. Null is accepted and does nothing.
 * Never call free() on one of these.
 */
void whelk_string_free(char *text);

/*
 * Fold an event log into a transcript.
 *
 * events_json: a JSON array of { "timestamp_ms": int64|null, "event_json":
 * string } in log order, which is the shape the record stores. The timestamp is
 * nullable so a caller with no time can say so rather than substitute its own
 * clock; a message folded from one of those carries no start time.
 *
 * Returns the projection as JSON, or NULL when the log cannot be read.
 * Free with whelk_string_free.
 */
char *whelk_fold_event_log(const char *events_json);

/*
 * Read a pairing code.
 *
 * Returns JSON carrying either the decoded code or the problem, or NULL.
 * Free with whelk_string_free.
 */
char *whelk_decode_pairing_code(const char *raw);

/*
 * Parse a slash command from a composer line.
 *
 * Returns JSON, or NULL. Free with whelk_string_free.
 */
char *whelk_parse_command(const char *line);

/*
 * The replay script an exported session archive holds: one turn per prompt,
 * with the recorded answer, the tool results it read, and any verdict.
 * Returns JSON, or NULL when the text is not an archive this library reads.
 * Free with whelk_string_free.
 */
char *whelk_replay_script(const char *archive_json);

/*
 * A replay report scoring `candidate_json` against `reference_json`, both
 * session archives with the same prompts: exact match, the human correction
 * where one was recorded, tokens, latency and time to first token from the
 * candidate's own record. No model runs; nothing leaves the process.
 * Returns JSON, or NULL. Free with whelk_string_free.
 */
char *whelk_score(const char *reference_json, const char *candidate_json);

/*
 * Whelk Server. `server_json` is {"base_url": "http://host:41235", "token": "..."}.
 * Every call below that returns `char *` returns JSON: a result, or
 * {"error": {"reason", "sentence", "underlying"}}. A null return means the
 * arguments could not be read.
 *
 * The JSON these functions carry is specified in docs/libwhelk-remote-run.md
 * (ABI 4): the run config, the event payloads, the result, server_json and the
 * models response.
 */
typedef struct WhelkWork WhelkWork;
typedef struct WhelkChat WhelkChat;
typedef struct WhelkRun WhelkRun;

/* {"models": [{"id", "cloud"}]}: what the server serves, routes included. */
char *whelk_models(const char *server_json);

/*
 * Start a Work session and send its first prompt. `request_json` is
 * {"workspace", "model", "prompt", "system_prompt"?, "policy"?}. Null when it
 * did not start; then `*error_json_out`, when not null, holds the error JSON.
 */
WhelkWork *whelk_work_start(const char *server_json, const char *request_json,
                            char **error_json_out);

/* A handle on a session that already exists, read from `cursor` (-1: the start). */
WhelkWork *whelk_work_resume(const char *server_json, const char *session_id,
                             int64_t cursor);

char *whelk_work_id(const WhelkWork *work);
int64_t whelk_work_cursor(const WhelkWork *work);

/*
 * The next event of the current turn, blocking: {"event": {...}},
 * {"end": true} after the turn's `done`, or {"error": {...}}.
 */
char *whelk_work_next_event(WhelkWork *work);

/* Send the next turn. The next event read starts after the previous turn. */
char *whelk_work_send(WhelkWork *work, const char *text);
char *whelk_work_answer(const WhelkWork *work, const char *request_id,
                        const char *option_id);
char *whelk_work_set_model(const WhelkWork *work, const char *model);
char *whelk_work_cancel(const WhelkWork *work);
char *whelk_work_end(const WhelkWork *work);
void whelk_work_free(WhelkWork *work);

/*
 * Stream one chat completion. `request_json` is {"model", "system"?,
 * "messages": [{"role": "user"|"assistant", "content"}], "images"?,
 * "conversation"?}.
 */
WhelkChat *whelk_chat_start(const char *server_json, const char *request_json);

/* {"event": {...}}, then {"end": true, "answered_by": {"upstream", "cloud"} | null}. */
char *whelk_chat_next_event(WhelkChat *chat);
void whelk_chat_free(WhelkChat *chat);

/*
 * Start a remote coding run. The server clones a repo, runs its own agent on
 * its own hosted model in an ephemeral sandbox, and returns the edited tree as
 * a diff. The server never pushes. `request_json` is
 * {"git": {"remote", "base", "branch"},
 *  "clone": {"token", "expires_in_secs"?}?,
 *  "mcp": {"url", "token", "name"?, "expires_in_secs"?}?,
 *  "egress_allowlist": ["host:port", ...]?,
 *  "model"?, "agent"?, "task",
 *  "budget": {"max_iterations", "max_spend_micros"?, "max_tokens"?}}.
 * Null when it did not start; then `*error_json_out`, when not null, holds the
 * error JSON.
 */
WhelkRun *whelk_run_start(const char *server_json, const char *request_json,
                          char **error_json_out);

char *whelk_run_id(const WhelkRun *run);

/*
 * The next event of the run, blocking: {"event": {...}}, {"end": true} at the
 * end of the stream, or {"error": {...}}.
 */
char *whelk_run_next_event(WhelkRun *run);

/*
 * Block until the run's loop finishes, then
 * {"diff", "stop_reason": "done"|"budget"|"time"|"error",
 *  "metering": {"prompt_tokens", "completion_tokens", "iterations"}},
 * or {"error": {...}}.
 */
char *whelk_run_result(const WhelkRun *run);

char *whelk_run_cancel(const WhelkRun *run);

/* End the session (tears the sandbox down, drops the grants) and free. */
void whelk_run_free(WhelkRun *run);

#ifdef __cplusplus
}
#endif

#endif /* LIBWHELK_H */
