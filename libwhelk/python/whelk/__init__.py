"""Whelk's core, for Python: the event fold, pairing codes and slash commands.

**A `ctypes` binding over the C ABI, and that is the whole design.** `libwhelk`
already exports a stable C interface with a committed header, and `ctypes` is
in the standard library, so this package adds **no dependency at all**. The
alternatives (PyO3, cffi, maturin) each add a build toolchain and a compiled
wheel per platform to reach the same six symbols. The dependency policy asks
for the smallest thing that fully meets the requirement, and this is it.

**This is a client of the core, never a second implementation.** Everything
here marshals bytes across the boundary and hands back what Rust decided. No
fold, no decoder and no command table is written in Python, because tenet 5
says one implementation of shared behavior and a Python copy would be a fourth.

**What it does not do.** It does not open the record: the encrypted event log is
SQLCipher keyed from a platform secret store, and a binding that opened it would
be a second answer to where a person's data lives. Feed it events you already
read.

Usage:

    import whelk

    whelk.version()                      # the core this library wraps
    whelk.fold_event_log(entries)        # entries: list of (timestamp_ms, event)
    whelk.decode_pairing_code(raw)
    whelk.parse_command("/loop 20")
"""

from __future__ import annotations

import ctypes
import ctypes.util
import json
import os
import platform
from pathlib import Path

__all__ = [
    "ABI_VERSION",
    "Run",
    "Server",
    "ServerError",
    "Work",
    "WhelkError",
    "abi_version",
    "decode_pairing_code",
    "fold_event_log",
    "parse_command",
    "version",
]

ABI_VERSION = 4


class WhelkError(RuntimeError):
    """The library could not answer, or could not be loaded."""


class ServerError(WhelkError):
    """Whelk Server refused a call or could not be reached."""

    def __init__(self, error: dict):
        super().__init__(error.get("sentence") or "Whelk Server refused the call.")
        self.reason = error.get("reason")
        self.underlying = error.get("underlying")


def _library_name() -> str:
    system = platform.system()
    if system == "Darwin":
        return "libwhelk.dylib"
    if system == "Windows":
        return "whelk.dll"
    return "libwhelk.so"


def _candidates() -> list[Path]:
    """Where to look, nearest first.

    Beside this file first, which is where a packaged copy sits, then the
    workspace build so a checkout works with nothing installed.
    `ctypes.util.find_library` is last, in `_load`.

    **`WHELK_LIBRARY` is not on this list**, and that is the point: it is
    handled before the list is consulted, because a named library that is
    absent has to fail rather than fall through. See `_load`.
    """
    found = []
    here = Path(__file__).resolve().parent
    found.append(here / _library_name())
    for profile in ("release", "debug"):
        found.append(here.parent.parent.parent / "target" / profile / _library_name())
    return found


_library: ctypes.CDLL | None = None


def _load() -> ctypes.CDLL:
    """Load the library once, and check the ABI before anything calls it.

    **The caching is here and the choosing is in `_find`**, so every path that
    returns a library is cached. Returning from inside the search, as an
    earlier version did, meant the named-library path reopened the file on
    every call.
    """
    global _library
    if _library is None:
        _library = _find()
    return _library


def _find() -> ctypes.CDLL:
    """Choose which library to open, nearest first."""
    named = os.environ.get("WHELK_LIBRARY")
    if named:
        path = Path(named)
        if not path.exists():
            raise WhelkError(
                f"WHELK_LIBRARY points at {named}, which does not exist. "
                "Build the library, or unset the variable to use the packaged one."
            )
        return _open(path)

    looked = []
    for candidate in _candidates():
        looked.append(str(candidate))
        if candidate.exists():
            return _open(candidate)
    system_wide = ctypes.util.find_library("whelk")
    if system_wide is None:
        raise WhelkError(
            "libwhelk was not found. Build it with "
            "`cargo build --manifest-path libwhelk/Cargo.toml`, or set "
            "WHELK_LIBRARY to the library file. Looked in: " + ", ".join(looked)
        )
    return _open(Path(system_wide))


def _open(path: Path) -> ctypes.CDLL:
    """Load one library, declare its signatures, and check the ABI.

    **A load that fails is a `WhelkError`.** `ctypes.CDLL` raises `OSError` for
    a wrong architecture or a path that is a directory, and this package
    documents `WhelkError` as "could not be loaded": letting the raw `OSError`
    escape is the one path that did not honor that.
    """
    try:
        library = ctypes.CDLL(str(path))
    except OSError as problem:
        raise WhelkError(
            f"libwhelk at {path} could not be loaded ({problem}). "
            "It may be built for a different architecture."
        ) from problem

    library.whelk_abi_version.restype = ctypes.c_uint32
    library.whelk_abi_version.argtypes = []
    library.whelk_string_free.restype = None
    library.whelk_string_free.argtypes = [ctypes.c_void_p]
    for name in ("whelk_version",):
        getattr(library, name).restype = ctypes.c_void_p
        getattr(library, name).argtypes = []
    for name in (
        "whelk_fold_event_log",
        "whelk_decode_pairing_code",
        "whelk_parse_command",
        "whelk_replay_script",
    ):
        getattr(library, name).restype = ctypes.c_void_p
        getattr(library, name).argtypes = [ctypes.c_char_p]
    library.whelk_score.restype = ctypes.c_void_p
    library.whelk_score.argtypes = [ctypes.c_char_p, ctypes.c_char_p]
    handle = ctypes.c_void_p
    text = ctypes.c_char_p
    for name, args, result in (
        ("whelk_models", [text], handle),
        ("whelk_work_start", [text, text, ctypes.POINTER(handle)], handle),
        ("whelk_work_resume", [text, text, ctypes.c_int64], handle),
        ("whelk_work_id", [handle], handle),
        ("whelk_work_cursor", [handle], ctypes.c_int64),
        ("whelk_work_next_event", [handle], handle),
        ("whelk_work_send", [handle, text], handle),
        ("whelk_work_answer", [handle, text, text], handle),
        ("whelk_work_set_model", [handle, text], handle),
        ("whelk_work_cancel", [handle], handle),
        ("whelk_work_end", [handle], handle),
        ("whelk_work_free", [handle], None),
        ("whelk_run_start", [text, text, ctypes.POINTER(handle)], handle),
        ("whelk_run_id", [handle], handle),
        ("whelk_run_next_event", [handle], handle),
        ("whelk_run_result", [handle], handle),
        ("whelk_run_cancel", [handle], handle),
        ("whelk_run_free", [handle], None),
        ("whelk_chat_start", [text, text], handle),
        ("whelk_chat_next_event", [handle], handle),
        ("whelk_chat_free", [handle], None),
    ):
        getattr(library, name).argtypes = args
        getattr(library, name).restype = result

    found = library.whelk_abi_version()
    if found != ABI_VERSION:
        raise WhelkError(
            f"libwhelk implements ABI {found} and this package is written "
            f"against ABI {ABI_VERSION}. Install the matching pair."
        )
    return library


def _take(pointer: int | None, what: str) -> str:
    """Copy a returned string out, then free it with the library's own free.

    **Rust allocated it, so Rust releases it.** `ctypes` would happily hand the
    pointer to `libc.free`, and mixing allocators is undefined behavior. The
    return type is `c_void_p` rather than `c_char_p` for this reason: `c_char_p`
    converts to `bytes` and throws the pointer away, so there is nothing left
    to free and every call leaks.
    """
    if not pointer:
        raise WhelkError(
            f"the core could not read this {what}. It may be newer than this library."
        )
    try:
        return ctypes.cast(pointer, ctypes.c_char_p).value.decode("utf-8")
    finally:
        _load().whelk_string_free(ctypes.c_void_p(pointer))


def abi_version() -> int:
    """The ABI the loaded library implements."""
    return _load().whelk_abi_version()


def version() -> str:
    """The version of `whelk-core` this library wraps."""
    return _take(_load().whelk_version(), "version")


def fold_event_log(entries) -> dict:
    """Fold an event log into a transcript.

    `entries` is a sequence of `(timestamp_ms, event)` pairs in log order, which
    is the shape the record stores. `timestamp_ms` may be `None`: a caller with
    no clock says so rather than substituting its own, and a message folded
    from one of those carries no start time. `event` is the stored JSON, either
    as a string or as an already-parsed object.

    Raises `WhelkError` when the log cannot be read, which is deliberately not
    an empty transcript: an empty log folds to an empty transcript, and a log
    this build cannot read is a different fact. Rendering the two the same shows
    somebody a blank conversation for a log that is merely newer.
    """
    payload = [
        {
            "timestamp_ms": timestamp,
            "event_json": event if isinstance(event, str) else json.dumps(event),
        }
        for timestamp, event in entries
    ]
    answer = _take(
        _load().whelk_fold_event_log(json.dumps(payload).encode("utf-8")),
        "event log",
    )
    return json.loads(answer)


def decode_pairing_code(raw: str) -> dict:
    """Read a pairing code, answering either the code or the problem with it."""
    answer = _take(
        _load().whelk_decode_pairing_code(raw.encode("utf-8")), "pairing code"
    )
    return json.loads(answer)


def parse_command(line: str) -> dict:
    """Read a slash command from a composer line."""
    answer = _take(_load().whelk_parse_command(line.encode("utf-8")), "command")
    return json.loads(answer)


def _archive_text(archive: str | dict) -> bytes:
    text = archive if isinstance(archive, str) else json.dumps(archive)
    return text.encode("utf-8")


def replay_script(archive: str | dict) -> list[dict]:
    """The replay script an exported session archive holds: one turn per
    prompt, with the recorded answer, its tool results and any verdict.
    Raises `WhelkError` when the text is not an archive this library reads."""
    answer = _take(
        _load().whelk_replay_script(_archive_text(archive)), "session archive"
    )
    return json.loads(answer)


def score(reference: str | dict, candidate: str | dict) -> dict:
    """A replay report scoring `candidate` against `reference`, two session
    archives over the same prompts. No model runs and nothing leaves the
    process: exact match, the human correction where one was recorded, and
    the candidate's own tokens, latency and time to first token."""
    answer = _take(
        _load().whelk_score(_archive_text(reference), _archive_text(candidate)),
        "session archive",
    )
    return json.loads(answer)


def _answered(pointer, what: str) -> dict:
    answer = json.loads(_take(pointer, what))
    if isinstance(answer, dict) and "error" in answer:
        raise ServerError(answer["error"])
    return answer


class Server:
    """A Whelk Server, by address and bearer token."""

    def __init__(self, base_url: str, token: str | None = None):
        self._json = json.dumps({"base_url": base_url, "token": token}).encode("utf-8")

    def models(self) -> list[dict]:
        """What the server serves, routes included: `[{"id", "cloud"}]`."""
        return _answered(_load().whelk_models(self._json), "server")["models"]

    def start_work(
        self,
        workspace: str,
        model: str,
        prompt: str,
        system_prompt: str | None = None,
        policy: str | None = None,
    ) -> "Work":
        """Start a Work session and send its first prompt."""
        request = {"workspace": workspace, "model": model, "prompt": prompt}
        if system_prompt is not None:
            request["system_prompt"] = system_prompt
        if policy is not None:
            request["policy"] = policy
        error = ctypes.c_void_p()
        handle = _load().whelk_work_start(
            self._json, json.dumps(request).encode("utf-8"), ctypes.byref(error)
        )
        if not handle:
            if error.value:
                _answered(error.value, "server")
            raise WhelkError("the Work session request could not be read.")
        return Work(handle)

    def start_run(self, config: dict) -> "Run":
        """Start a remote coding run. The server clones a repo, runs its own
        agent on its own hosted model in an ephemeral sandbox, and returns the
        edited tree as a diff. The server never pushes. `config` is
        `{"git", "clone"?, "mcp"?, "egress_allowlist"?, "model"?, "agent"?,
        "task", "budget"}`."""
        error = ctypes.c_void_p()
        handle = _load().whelk_run_start(
            self._json, json.dumps(config).encode("utf-8"), ctypes.byref(error)
        )
        if not handle:
            if error.value:
                _answered(error.value, "server")
            raise WhelkError("the run request could not be read.")
        return Run(handle)

    def resume(self, session_id: str, cursor: int = -1) -> "Work":
        """A handle on a session that already exists, read from `cursor`."""
        handle = _load().whelk_work_resume(
            self._json, session_id.encode("utf-8"), cursor
        )
        if not handle:
            raise WhelkError("the session id could not be read.")
        return Work(handle)

    def chat(
        self,
        model: str,
        messages: list[dict],
        system: str | None = None,
        images: list[str] | None = None,
        conversation: str | None = None,
    ):
        """Stream one chat completion, yielding its events."""
        request = {"model": model, "messages": messages, "images": images or []}
        if system is not None:
            request["system"] = system
        if conversation is not None:
            request["conversation"] = conversation
        library = _load()
        handle = library.whelk_chat_start(self._json, json.dumps(request).encode("utf-8"))
        if not handle:
            raise WhelkError("the chat request could not be read.")
        try:
            while True:
                step = _answered(library.whelk_chat_next_event(handle), "chat")
                if step.get("end"):
                    return
                yield step["event"]
        finally:
            library.whelk_chat_free(handle)


class Work:
    """A Work session on Whelk Server. Close it, or use it in a `with` block."""

    def __init__(self, handle: int):
        self._handle = handle

    def __enter__(self) -> "Work":
        return self

    def __exit__(self, *_) -> None:
        self.close()

    def __del__(self) -> None:
        self.close()

    def close(self) -> None:
        if self._handle:
            _load().whelk_work_free(self._handle)
            self._handle = None

    @property
    def id(self) -> str:
        return _take(_load().whelk_work_id(self._handle), "session")

    @property
    def cursor(self) -> int:
        return _load().whelk_work_cursor(self._handle)

    def events(self):
        """The current turn's events, ending after its `done`."""
        while True:
            step = _answered(_load().whelk_work_next_event(self._handle), "session")
            if step.get("end"):
                return
            yield step["event"]

    def send(self, text: str) -> None:
        _answered(_load().whelk_work_send(self._handle, text.encode("utf-8")), "session")

    def answer(self, request_id: str, option_id: str) -> None:
        _answered(
            _load().whelk_work_answer(
                self._handle, request_id.encode("utf-8"), option_id.encode("utf-8")
            ),
            "session",
        )

    def set_model(self, model: str) -> None:
        _answered(_load().whelk_work_set_model(self._handle, model.encode("utf-8")), "session")

    def cancel(self) -> None:
        _answered(_load().whelk_work_cancel(self._handle), "session")

    def end(self) -> None:
        _answered(_load().whelk_work_end(self._handle), "session")

class Run:
    """A remote coding run on Whelk Server. Close it, or use a `with` block.
    Closing ends the session, which tears the sandbox down and drops the
    run's grants."""

    def __init__(self, handle: int):
        self._handle = handle

    def __enter__(self) -> "Run":
        return self

    def __exit__(self, *_) -> None:
        self.close()

    def __del__(self) -> None:
        self.close()

    def close(self) -> None:
        if self._handle:
            _load().whelk_run_free(self._handle)
            self._handle = None

    @property
    def id(self) -> str:
        return _take(_load().whelk_run_id(self._handle), "run")

    def events(self):
        """The run's events as they arrive, ending at the end of the stream."""
        while True:
            step = _answered(_load().whelk_run_next_event(self._handle), "run")
            if step.get("end"):
                return
            yield step["event"]

    def result(self) -> dict:
        """Block until the run finishes, then return `{"diff", "stop_reason",
        "metering"}`."""
        return _answered(_load().whelk_run_result(self._handle), "run")

    def cancel(self) -> None:
        _answered(_load().whelk_run_cancel(self._handle), "run")
