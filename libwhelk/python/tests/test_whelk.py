"""What the Python binding must hold, run against the real library.

**Every case here loads `libwhelk` and calls it.** A test that mocked `ctypes`
would prove the Python is self-consistent and nothing about the boundary, and
the boundary is the whole of what this package is: signatures, ownership of
returned memory, and the ABI check.

Run: `cargo build --manifest-path libwhelk/Cargo.toml && python3 -m pytest libwhelk/python/tests`
(or `python3 libwhelk/python/tests/test_whelk.py`, which needs no pytest).
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

import whelk  # noqa: E402

ROOT = Path(__file__).resolve().parents[3]
FIXTURES = ROOT / "WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl"


def test_the_abi_matches_what_this_package_was_written_against():
    """**The one failure a `ctypes` caller cannot be compiled out of.**

    A header and a library that disagree would otherwise show up as a garbled
    return value from whichever signature moved.
    """
    assert whelk.abi_version() == whelk.ABI_VERSION


def test_the_version_is_a_version():
    found = whelk.version()
    assert found.count(".") == 2, found


def test_a_command_is_read_by_the_core_and_not_by_python():
    """A slash command's rules live in `whelk-core::composer`, once."""
    answer = whelk.parse_command("/loop 20")
    assert "Loop" in answer, answer
    assert answer["Loop"]["command"]["prompt"] == "20"


def test_an_ordinary_line_is_not_a_command():
    answer = whelk.parse_command("what is a whelk")
    assert "Loop" not in answer, answer


def test_a_malformed_pairing_code_reports_its_problem():
    """**A problem, not an exception.** The core answering "this code is
    malformed" is an answer; a caller renders it. `WhelkError` is reserved for
    the library being unable to answer at all."""
    answer = whelk.decode_pairing_code("whelk://pair?nonsense")
    assert answer["code"] is None
    assert answer["problem"] == "Malformed"


def test_the_shared_fixtures_fold():
    """**The same file the Swift, Rust and Kotlin suites load.**

    Folding every shared fixture proves the binding carries the real wire
    format across the boundary rather than a shape invented for a test.
    """
    lines = [
        line for line in FIXTURES.read_text().splitlines() if line.strip()
    ]
    assert len(lines) == 51, (
        f"the shared fixture has {len(lines)} events, not 51. Every suite pins "
        "this count so a new event fails them all at once."
    )
    entries = [(1_700_000_000_000 + index, line) for index, line in enumerate(lines)]
    folded = whelk.fold_event_log(entries)
    assert folded["messages"], (
        "every shared fixture folded to an empty transcript. An unknown type tag "
        "decodes to the opaque case rather than failing, so this is what a wire "
        f"rename looks like from Python: {folded}"
    )


def test_an_empty_log_folds_to_an_empty_transcript():
    """**Empty is an answer and unreadable is not**, which is the distinction
    the header spells out: a caller rendering them the same shows somebody a
    blank conversation for a log that is merely newer than the build."""
    folded = whelk.fold_event_log([])
    assert folded["messages"] == [], folded


def test_an_unreadable_log_raises_rather_than_folding_to_nothing():
    problem = None
    try:
        whelk.fold_event_log([(0, "{not json at all")])
    except whelk.WhelkError as caught:
        problem = str(caught)
    assert problem is not None, "an unreadable log folded to something"
    assert "newer" in problem, problem


def test_an_event_may_be_given_already_parsed():
    """A caller reading its own record has objects, not strings."""
    event = json.loads('{"type":"message_start","message_id":"m1","role":"user"}')
    folded = whelk.fold_event_log([(1, event)])
    assert len(folded["messages"]) == 1, folded


def test_a_missing_timestamp_is_allowed():
    """The header calls the timestamp nullable so a caller with no clock says
    so rather than substituting its own."""
    folded = whelk.fold_event_log(
        [(None, '{"type":"message_start","message_id":"m1","role":"user"}')]
    )
    assert len(folded["messages"]) == 1, folded


def test_many_calls_do_not_leak_the_strings_they_return():
    """**Not a leak detector, a use-after-free detector.**

    `_take` copies out and then calls `whelk_string_free`. If it freed with the
    wrong allocator, or freed twice, this loop is where it would crash rather
    than in whichever caller happened to be unlucky.
    """
    for _ in range(2000):
        whelk.parse_command("/spend")
    assert whelk.version()


def test_a_named_library_that_is_absent_is_an_error():
    """**A typo in `WHELK_LIBRARY` must not load a different library.**

    Falling through to the packaged copy means somebody testing a rebuilt ABI
    gets answers from the copy they were trying to bypass, and nothing says so.
    """
    import os

    was = os.environ.get("WHELK_LIBRARY")
    cached = whelk._library
    try:
        os.environ["WHELK_LIBRARY"] = "/nonexistent/libwhelk.so"
        whelk._library = None
        problem = None
        try:
            whelk.version()
        except whelk.WhelkError as caught:
            problem = str(caught)
        assert problem is not None, "an absent named library loaded something else"
        assert "/nonexistent/libwhelk.so" in problem, problem
    finally:
        if was is None:
            os.environ.pop("WHELK_LIBRARY", None)
        else:
            os.environ["WHELK_LIBRARY"] = was
        whelk._library = cached


def test_a_library_that_cannot_be_loaded_is_a_whelk_error():
    """`WhelkError` is documented as "could not be loaded", so a raw `OSError`
    escaping is the one path that did not honor it. A directory is the cheapest
    thing `CDLL` refuses."""
    import os
    import tempfile

    was = os.environ.get("WHELK_LIBRARY")
    cached = whelk._library
    try:
        with tempfile.TemporaryDirectory() as directory:
            os.environ["WHELK_LIBRARY"] = directory
            whelk._library = None
            problem = None
            try:
                whelk.version()
            except whelk.WhelkError as caught:
                problem = str(caught)
            except OSError as raw:  # noqa: BLE001
                raise AssertionError(f"a raw OSError escaped: {raw!r}") from raw
            assert problem is not None, "a directory loaded as a library"
    finally:
        if was is None:
            os.environ.pop("WHELK_LIBRARY", None)
        else:
            os.environ["WHELK_LIBRARY"] = was
        whelk._library = cached


ARCHIVES = ROOT / "libwhelk/fixtures/archive"


def test_an_exported_session_becomes_a_replay_script():
    script = whelk.replay_script(json.loads((ARCHIVES / "reference.json").read_text()))
    assert [turn["prompt"] for turn in script] == ["list", "thanks"]
    assert script[0]["reference"] == "three files"
    assert script[0]["correction"] == "three files, two empty"


def test_two_exported_sessions_score_without_a_server():
    reference = (ARCHIVES / "reference.json").read_text()
    candidate = (ARCHIVES / "candidate.json").read_text()
    report = whelk.score(reference, candidate)
    assert report["task"] == "whelk/code"
    assert report["model"] == "box/other"
    assert report["turns"] == 2
    assert report["human"] == 1.0
    assert report["prompt_tokens"] == 10
    assert report["outcomes"][0]["latency_ms"] == 2
    assert "judge" not in report


def test_something_that_is_not_an_archive_raises_rather_than_scoring():
    for call in (lambda: whelk.replay_script("{}"), lambda: whelk.score("{}", "{}")):
        try:
            call()
        except whelk.WhelkError:
            continue
        raise AssertionError("a non-archive scored")



TURN = [
    {"type": "message_start", "message_id": "a1", "role": "assistant"},
    {"type": "message_delta", "message_id": "a1", "channel": "text", "text": "Two files."},
    {"type": "message_end", "message_id": "a1", "stop_reason": "natural"},
    {"type": "done"},
]


def _fake_server():
    import http.server
    import threading

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def _json(self, status, body):
            data = json.dumps(body).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def _stream(self, frames):
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            for frame in frames:
                self.wfile.write(frame.encode("utf-8"))
            self.wfile.flush()

        def do_GET(self):
            path = self.path.split("?")[0]
            if path == "/app":
                self._json(200, {"protocol": 1})
            elif path == "/v1/models":
                self._json(200, {"data": [{"id": "whelk/code", "whelk_exposure": "local"}]})
            elif path == "/events" and "since=-1" in self.path:
                self._stream(
                    f"id: {n}\ndata: {json.dumps(event)}\n\n" for n, event in enumerate(TURN, 1)
                )
            else:
                self._json(404, {"error": "no route"})

        def do_POST(self):
            length = int(self.headers.get("Content-Length") or 0)
            self.rfile.read(length)
            if self.path == "/session":
                self._json(200, {"session_id": "ses_1"})
            elif self.path == "/v1/chat/completions":
                self._stream([
                    'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Hi."},"finish_reason":"stop"}]}\n\n',
                    "data: [DONE]\n\n",
                ])
            else:
                self._json(200, {})

        def do_DELETE(self):
            self._json(200, {"torn_down": True})

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://127.0.0.1:{server.server_address[1]}"


def test_a_work_session_runs_to_the_end_of_its_turn():
    server, base = _fake_server()
    try:
        with whelk.Server(base, "token").start_work("/w", "whelk/code", "list the files") as work:
            assert work.id == "ses_1"
            types = [event["type"] for event in work.events()]
            assert types == ["message_start", "message_delta", "message_end", "done"], types
            work.end()
    finally:
        server.shutdown()


def test_a_chat_streams_its_answer():
    server, base = _fake_server()
    try:
        events = list(
            whelk.Server(base).chat("whelk/code", [{"role": "user", "content": "hi"}])
        )
        text = "".join(e["text"] for e in events if e["type"] == "message_delta")
        assert text == "Hi.", events
    finally:
        server.shutdown()


def test_the_models_list_the_routes():
    server, base = _fake_server()
    try:
        assert whelk.Server(base).models() == [{"id": "whelk/code", "cloud": False}]
    finally:
        server.shutdown()


def test_an_unreachable_server_raises_with_a_reason():
    try:
        whelk.Server("http://127.0.0.1:9").start_work("/w", "m", "go")
    except whelk.ServerError as problem:
        assert problem.reason == "server_unreachable", problem.reason
        assert str(problem)
    else:
        raise AssertionError("an unreachable server started a session")

def main() -> int:
    failures = []
    for name, case in sorted(globals().items()):
        if not name.startswith("test_") or not callable(case):
            continue
        try:
            case()
        except AssertionError as problem:
            failures.append(f"{name}: {problem}")
            print(f"  FAIL {name}: {problem}")
        except Exception as problem:  # noqa: BLE001
            failures.append(f"{name}: {problem!r}")
            print(f"  ERROR {name}: {problem!r}")
        else:
            print(f"  ok   {name}")
    if failures:
        print(f"\n{len(failures)} case(s) failed.")
        return 1
    print("\nlibwhelk python binding: every case passes.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
