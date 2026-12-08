"""The partner SDK for Python: discover a Whelk Server, carry a grant, call it.

A third-party app embeds Whelk by running inference on the Whelk Server its user
runs. The operator mints a scoped grant with `whelk partner grant` and hands it
to the app as a bearer token. This module is the thin client that carries it:
it discovers the server's capabilities, calls `/v1/*` with the grant, and hands
back what the server answered.

**It never routes inference anywhere but the server the user runs.** There is no
cloud fallback in this code. With no server configured it raises
`WhelkServerUnavailable` rather than reaching a provider of its own, because the
whole premise of the grant is the operator's own hardware.

**A client of the wire, not a second core.** The endpoints and JSON shapes match
`whelk-server-client`; nothing here re-decodes an event or a stream. It speaks the
same routes so one server answers every client the same way.

Usage:

    from whelk.partner import Partner

    partner = Partner("http://192.168.1.10:8080", grant)
    partner.capabilities()                       # the server's discovery record
    partner.models()                             # the models the grant may call
    partner.chat("local/qwen2.5-coder", messages)
"""

from __future__ import annotations

import json
import urllib.error
import urllib.parse
import urllib.request
from typing import Any

DISCOVERY_PATH = "/.well-known/whelk"


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_args: Any) -> None:
        return None


_OPENER = urllib.request.build_opener(_NoRedirect)


class WhelkServerUnavailable(RuntimeError):
    """No Whelk Server is configured, so there is nowhere to run inference.

    Whelk runs inference on a server the user runs, and this SDK never routes to a
    cloud provider of its own. This is the hard "no runtime" error: raised when no
    server address is given, never a silent fallback.
    """


class PartnerError(RuntimeError):
    """The server refused a call or could not be reached.

    Carries the HTTP status when the server answered and the server's own message
    where it gave one, so a caller sees the mechanism and not a bare failure.
    """

    def __init__(self, message: str, *, status: int | None = None) -> None:
        super().__init__(message)
        self.status = status


class Partner:
    """A scoped client for one Whelk Server, holding one partner grant."""

    def __init__(self, server_url: str, grant: str, *, timeout: float = 300.0) -> None:
        server_url = (server_url or "").strip()
        if not server_url:
            raise WhelkServerUnavailable(
                "No Whelk Server is configured. Whelk runs inference on a server you "
                "run, and this SDK never routes to a cloud provider. Set the server "
                "address a partner grant was minted for."
            )
        if not grant or not grant.strip():
            raise PartnerError(
                "No partner grant. Mint one on the server with `whelk partner grant` "
                "and pass it here as the bearer token."
            )
        if urllib.parse.urlsplit(server_url).scheme not in ("http", "https"):
            raise PartnerError(
                f"A Whelk Server address must start with http:// or https://. Got "
                f"{server_url!r}."
            )
        self.server_url = server_url.rstrip("/")
        self.grant = grant.strip()
        self.timeout = timeout

    def capabilities(self) -> dict[str, Any]:
        """The server's discovery record: that it is a Whelk Server, and its auth scheme."""
        return self._get(DISCOVERY_PATH, auth=False)

    def models(self) -> list[dict[str, Any]]:
        """The models this grant may call, as the server reports them."""
        return self._get("/v1/models", auth=True).get("data", [])

    def chat(
        self, model: str, messages: list[dict[str, Any]], **params: Any
    ) -> dict[str, Any]:
        """One chat completion against a model the grant allows."""
        _refuse_stream(params)
        body = {"model": model, "messages": messages, **params}
        return self._post("/v1/chat/completions", body)

    def embeddings(self, model: str, text: Any) -> dict[str, Any]:
        """Embeddings for a model the grant allows."""
        return self._post("/v1/embeddings", {"model": model, "input": text})

    def replay(
        self,
        archive: dict[str, Any],
        model: str,
        *,
        endpoint: str | None = None,
        judge: str | None = None,
        judge_endpoint: str | None = None,
    ) -> dict[str, Any]:
        """Replay an exported session archive against `model` on the server and
        return its report. The server runs the model; this process holds no
        runtime. `judge` names a second model that scores each answer against
        the recorded one."""
        body: dict[str, Any] = {"archive": archive, "model": model}
        if endpoint:
            body["model_endpoint"] = endpoint
        if judge:
            body["judge"] = _endpoint_body(judge, judge_endpoint)
        return self._post("/replay", body)

    def _get(self, path: str, *, auth: bool) -> dict[str, Any]:
        return self._request("GET", path, None, auth)

    def _post(self, path: str, body: dict[str, Any]) -> dict[str, Any]:
        return self._request("POST", path, body, True)

    def _request(
        self, method: str, path: str, body: dict[str, Any] | None, auth: bool
    ) -> dict[str, Any]:
        url = f"{self.server_url}{path}"
        data = None if body is None else json.dumps(body).encode("utf-8")
        request = urllib.request.Request(url, data=data, method=method)
        if auth:
            request.add_header("Authorization", f"Bearer {self.grant}")
        if data is not None:
            request.add_header("Content-Type", "application/json")
        try:
            with _OPENER.open(request, timeout=self.timeout) as response:
                content_type = response.headers.get_content_type()
                payload = response.read().decode("utf-8")
                if "json" not in content_type:
                    raise PartnerError(
                        f"The server answered {content_type}, not JSON. This client reads one "
                        f"whole answer; call without stream=True, which returns an event stream."
                    )
                return json.loads(payload)
        except urllib.error.HTTPError as error:
            if 300 <= error.code < 400:
                raise PartnerError(
                    f"The address at {self.server_url} answered a redirect ({error.code}). "
                    f"A partner grant is bound to one server, so this client does not follow "
                    f"redirects. Point it at the server the grant was minted for.",
                    status=error.code,
                ) from error
            raise PartnerError(
                _server_message(error) or f"the server refused this call ({error.code}).",
                status=error.code,
            ) from error
        except TimeoutError as error:
            raise PartnerError(self._timed_out()) from error
        except urllib.error.URLError as error:
            if isinstance(error.reason, TimeoutError):
                raise PartnerError(self._timed_out()) from error
            raise PartnerError(
                f"Can't reach your Whelk Server at {self.server_url}. Is it running "
                f"and reachable from here? ({error.reason})"
            ) from error

    def _timed_out(self) -> str:
        return (
            f"Your Whelk Server at {self.server_url} did not answer within "
            f"{self.timeout:.0f}s. A local model may still be generating a long answer; "
            f"raise the timeout or try again."
        )


def _endpoint_body(model: str, endpoint: str | None) -> dict[str, Any]:
    body: dict[str, Any] = {"model": model}
    if endpoint:
        body["model_endpoint"] = endpoint
    return body


def _refuse_stream(params: dict[str, Any]) -> None:
    if params.get("stream"):
        raise PartnerError(
            "This client reads one whole answer, so it does not support stream=True. "
            "A streamed call would run a whole generation on the server and then be "
            "discarded here. Call without stream, or read the SSE stream yourself."
        )


def _server_message(error: urllib.error.HTTPError) -> str | None:
    try:
        payload = json.loads(error.read().decode("utf-8"))
    except (ValueError, OSError):
        return None
    reported = payload.get("error")
    if isinstance(reported, dict):
        reported = reported.get("message")
    return reported if isinstance(reported, str) else None
