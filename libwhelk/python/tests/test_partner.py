"""What the partner SDK must hold, run against a stub Whelk Server.

The partner client is HTTP only, so these cases stand up a small server in a
thread and prove the client discovers, carries the grant, calls `/v1/*` and
turns a refusal into an actionable error. The one case that needs no server is
the hard "no runtime" error: with no address there is nothing to reach.

Run: `python3 libwhelk/python/tests/test_partner.py` (needs no pytest), or
`python3 -m pytest libwhelk/python/tests/test_partner.py`.
"""

from __future__ import annotations

import json
import sys
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from whelk.partner import Partner, PartnerError, WhelkServerUnavailable  # noqa: E402


class _Stub(HTTPServer):
    seen: list[tuple[str, str, str | None]]


def _serve(handler_cls) -> _Stub:
    server = _Stub(("127.0.0.1", 0), handler_cls)
    server.seen = []
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server


def _url(server: _Stub) -> str:
    host, port = server.server_address
    return f"http://{host}:{port}"


def _handler(routes: dict[str, tuple[int, dict]], content_type: str = "application/json"):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):  # noqa: D401
            pass

        def _answer(self, method: str) -> None:
            auth = self.headers.get("Authorization")
            self.server.seen.append((method, self.path, auth))
            status, body = routes.get(self.path, (404, {"error": "no such route"}))
            payload = json.dumps(body).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def do_GET(self):  # noqa: N802
            self._answer("GET")

        def do_POST(self):  # noqa: N802
            length = int(self.headers.get("Content-Length", "0"))
            self.rfile.read(length)
            self._answer("POST")

    return Handler


def test_no_server_is_the_hard_no_runtime_error():
    for absent in ("", "   ", None):
        try:
            Partner(absent, "a-grant")
        except WhelkServerUnavailable:
            continue
        raise AssertionError(f"an absent server ({absent!r}) must refuse, never fall back")


def test_a_missing_grant_is_refused():
    try:
        Partner("http://127.0.0.1:1", "")
    except PartnerError:
        return
    raise AssertionError("a client with no grant must refuse to be built")


def test_discovery_carries_no_bearer():
    server = _serve(_handler({"/.well-known/whelk": (200, {"whelk": "server", "discovery": 1})}))
    try:
        partner = Partner(_url(server), "secret-grant")
        record = partner.capabilities()
        assert record["whelk"] == "server", record
        method, path, auth = server.seen[-1]
        assert (method, path) == ("GET", "/.well-known/whelk"), server.seen
        assert auth is None, "discovery is unauthenticated and must not leak the grant"
    finally:
        server.shutdown()


def test_calls_carry_the_grant_as_a_bearer():
    routes = {
        "/v1/models": (200, {"data": [{"id": "local/m"}]}),
        "/v1/chat/completions": (200, {"id": "c1"}),
    }
    server = _serve(_handler(routes))
    try:
        partner = Partner(_url(server), "secret-grant")
        assert partner.models() == [{"id": "local/m"}]
        partner.chat("local/m", [{"role": "user", "content": "hi"}])
        for method, path, auth in server.seen:
            assert auth == "Bearer secret-grant", (path, auth)
        assert ("POST", "/v1/chat/completions") in [(m, p) for m, p, _ in server.seen]
    finally:
        server.shutdown()


def test_a_refusal_keeps_the_status_and_the_server_sentence():
    routes = {
        "/v1/chat/completions": (
            403,
            {"error": {"message": "This partner credential may call local/a, not local/b."}},
        )
    }
    server = _serve(_handler(routes))
    try:
        partner = Partner(_url(server), "secret-grant")
        try:
            partner.chat("local/b", [])
        except PartnerError as refusal:
            assert refusal.status == 403, refusal.status
            assert "local/a" in str(refusal), str(refusal)
            return
        raise AssertionError("an out-of-scope model must raise, never return an empty answer")
    finally:
        server.shutdown()


def test_stream_is_refused_before_the_request():
    routes = {"/v1/chat/completions": (200, {"ignored": True})}
    server = _serve(_handler(routes))
    try:
        partner = Partner(_url(server), "secret-grant")
        try:
            partner.chat("local/m", [], stream=True)
        except PartnerError as refusal:
            assert "stream" in str(refusal).lower(), str(refusal)
            assert server.seen == [], "the request must not reach the server: it wastes a whole turn"
            return
        raise AssertionError("stream=True must be refused before the request")
    finally:
        server.shutdown()


def test_a_non_json_answer_raises_a_partner_error_as_a_backstop():
    routes = {"/v1/models": (200, {"data": []})}
    server = _serve(_handler(routes, content_type="text/event-stream"))
    try:
        partner = Partner(_url(server), "secret-grant")
        try:
            partner.models()
        except PartnerError as refusal:
            assert "json" in str(refusal).lower(), str(refusal)
            return
        raise AssertionError("a server that streams unasked must raise PartnerError, not ValueError")
    finally:
        server.shutdown()


def test_a_scheme_less_or_file_address_is_refused():
    for bad in ("my-server.local", "192.168.1.10:8080", "file:///tmp"):
        try:
            Partner(bad, "a-grant")
        except PartnerError:
            continue
        raise AssertionError(f"{bad!r} must be refused with PartnerError, not a stdlib error")


def test_a_redirect_does_not_carry_the_grant_onward():
    leak = _serve(_handler({"/v1/models": (200, {"data": []})}))
    leak_url = _url(leak)

    class Redirector(BaseHTTPRequestHandler):
        def log_message(self, *_args):  # noqa: D401
            pass

        def do_GET(self):  # noqa: N802
            self.send_response(302)
            self.send_header("Location", f"{leak_url}/v1/models")
            self.end_headers()

    origin = _Stub(("127.0.0.1", 0), Redirector)
    origin.seen = []
    threading.Thread(target=origin.serve_forever, daemon=True).start()
    try:
        partner = Partner(_url(origin), "secret-grant")
        try:
            partner.models()
        except PartnerError as refusal:
            assert "redirect" in str(refusal).lower(), str(refusal)
            assert leak.seen == [], "the grant must not follow a redirect to another host"
            return
        raise AssertionError("a redirect must raise, never be followed")
    finally:
        origin.shutdown()
        leak.shutdown()


def test_an_unreachable_server_never_falls_back():
    partner = Partner("http://127.0.0.1:9", "secret-grant")
    try:
        partner.models()
    except PartnerError as refusal:
        assert "reach" in str(refusal).lower(), str(refusal)
        return
    raise AssertionError("an unreachable server must raise, never route elsewhere")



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
    print("\nlibwhelk python partner sdk: every case passes.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
