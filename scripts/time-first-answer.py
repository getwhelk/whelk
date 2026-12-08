#!/usr/bin/env python3
"""Time the path from nothing to a working private agent, and fail over five minutes.

WHK-1240. The path is: install the engine, get Whelk Server and the CLI,
install the service, pull and verify the model, serve it, pair a phone, send
the first message, and arm a session.

This script runs the part that Whelk owns with the real binaries. A fake
Hugging Face endpoint serves a small model repo, and a fake engine serves it.
The script then:

1. writes server.env as `whelk server install --model --host --workspace` writes it,
2. starts whelk-server from that file, as the service does,
3. waits until `whelk server status` (with no WHELK_SERVER) says the model is ready,
4. makes the pairing code with `whelk server pair` and reads it as a phone does,
5. sends the first message through the server, as a client does,
6. arms a session in the workspace that the code carries, and runs one turn.

A step that fails ends the check. The steps that CI cannot run (a real
download, a real engine, a phone) come from REFERENCE, which holds the
figures measured on 2026-10-03 and recorded on WHK-1240. The check adds the
measured time to REFERENCE and fails when the sum is over BUDGET_SECS.

Usage: time-first-answer.py --server <whelk-server> --whelk <whelk>
       time-first-answer.py --self-test
"""

import argparse
import base64
import hashlib
import http.server
import json
import os
import pathlib
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request

BUDGET_SECS = 300
STEP_TIMEOUT_SECS = 60
REPO = "whelk-check/tiny-chat"
COMMIT = "c0ffee00" * 5
PHONE_ADDRESS = "192.0.2.10"

REFERENCE = [
    ("Install the engine (mlx-lm, cold cache)", 10, "measured 9.8 s"),
    ("Download the server and the CLI, check the digest", 4, "measured 3.3 s"),
    ("Install the service", 10, "estimate: the installer writes two files and starts the service"),
    ("Download and verify the reference model (2.3 GB)", 103, "measured 102.3 s at 22 MB/s"),
    ("Load the model in the engine", 5, "measured 4.5 s"),
    ("Install the app on the phone", 45, "estimate: one store download"),
    ("Scan the pairing code, finish the setup flow", 60, "estimate: one scan, three screens"),
    ("First answer from the reference model", 12, "measured 11.2 s"),
    ("Armed turn on the reference model", 13, "measured 12.8 s"),
]

ENGINE = r'''
import http.server, json, os, sys

class Engine(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path.rstrip("/") != "/v1/models":
            self.send_error(404)
            return
        body = json.dumps({"object": "list", "data": [{"id": "tiny-chat", "object": "model"}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        request = json.loads(self.rfile.read(length) or b"{}")
        if self.path.rstrip("/") != "/v1/chat/completions":
            self.send_error(404)
            return
        model = request.get("model", "tiny-chat")
        words = ["The ", "check ", "answers."]
        if not request.get("stream"):
            body = json.dumps({"id": "c", "object": "chat.completion", "model": model, "choices": [{"index": 0, "message": {"role": "assistant", "content": "".join(words)}, "finish_reason": "stop"}]}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        chunks = [{"role": "assistant", "content": word} for word in words]
        for index, delta in enumerate(chunks):
            frame = {"id": "c", "object": "chat.completion.chunk", "model": model, "choices": [{"index": 0, "delta": delta, "finish_reason": None}]}
            self.wfile.write(b"data: " + json.dumps(frame).encode() + b"\n\n")
        last = {"id": "c", "object": "chat.completion.chunk", "model": model, "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 3, "completion_tokens": 3, "total_tokens": 6}}
        self.wfile.write(b"data: " + json.dumps(last).encode() + b"\n\ndata: [DONE]\n\n")
        self.wfile.flush()

model = os.environ.get("WHELK_MODEL_PATH", "")
if not os.path.isfile(os.path.join(model, "model.safetensors")):
    sys.exit("the fake engine got no pulled model in WHELK_MODEL_PATH")
http.server.ThreadingHTTPServer(("127.0.0.1", int(os.environ["WHELK_MODEL_HOST_PORT"])), Engine).serve_forever()
'''


class CheckFailed(Exception):
    pass


class HostStopped(Exception):
    pass


def git_blob_sha1(data):
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


def model_files():
    return {
        "config.json": json.dumps({"model_type": "tiny"}).encode(),
        "model.safetensors": secrets.token_bytes(64 * 1024),
    }


def revision_listing(files):
    siblings = []
    for name, data in files.items():
        sibling = {"rfilename": name, "size": len(data), "blobId": git_blob_sha1(data)}
        if name.endswith(".safetensors"):
            sibling["lfs"] = {"sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}
        siblings.append(sibling)
    return {"sha": COMMIT, "cardData": {"license": "apache-2.0"}, "siblings": siblings}


def hugging_face(files):
    listing = json.dumps(revision_listing(files)).encode()
    prefix = f"/{REPO}/resolve/{COMMIT}/"

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            path = self.path.split("?")[0]
            if path == f"/api/models/{REPO}/revision/main":
                body = listing
            elif path.startswith(prefix) and path[len(prefix):] in files:
                body = files[path[len(prefix):]]
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def quoted(value):
    return "'" + value.replace("'", "'\\''") + "'"


def hub_env(settings):
    return "".join(f"{key}={quoted(value)}\n" for key, value in settings.items())


def pairing_entry(code):
    blob = code.strip().split("blob=", 1)[1].split("&", 1)[0]
    decoded = json.loads(base64.urlsafe_b64decode(blob + "=" * (-len(blob) % 4)))
    servers = decoded.get("servers") or [decoded]
    if len(servers) != 1:
        raise CheckFailed(f"the pairing code carries {len(servers)} servers, not one")
    return servers[0]


def total(measured):
    return sum(seconds for _, seconds, _ in REFERENCE) + sum(seconds for _, seconds in measured)


def report(measured):
    rows = [(step, seconds, source) for step, seconds, source in REFERENCE]
    rows += [(step, round(seconds, 1), "measured by this check") for step, seconds in measured]
    width = max(len(step) for step, _, _ in rows)
    lines = [f"{step.ljust(width)}  {seconds:>6}  {source}" for step, seconds, source in rows]
    lines.append(f"{'Total'.ljust(width)}  {round(total(measured), 1):>6}  budget {BUDGET_SECS} s")
    return "\n".join(lines)


class Check:
    def __init__(self, hub, whelk, root):
        self.hub = hub
        self.whelk = whelk
        self.root = root
        self.home = root / "home"
        self.env_file = self.home / ".config" / "whelk" / "server.env"
        self.workspace = root / "workspace"
        self.token = secrets.token_hex(32)
        self.port = free_port()
        self.base = f"http://127.0.0.1:{self.port}"
        self.measured = []
        self.server = None

    def step(self, name, action):
        started = time.monotonic()
        result = action()
        self.measured.append((name, time.monotonic() - started))
        return result

    def child_env(self, home):
        env = {
            key: value
            for key, value in os.environ.items()
            if not key.startswith("WHELK_") and key not in ("XDG_CONFIG_HOME", "XDG_DATA_HOME")
        }
        env["HOME"] = str(home)
        stubs = self.root / "stubs"
        env["PATH"] = f"{stubs}{os.pathsep}{env.get('PATH', '')}"
        return env

    def whelk_cli(self, *args, home=None):
        done = subprocess.run(
            [self.whelk, *args],
            env=self.child_env(home or self.home),
            capture_output=True,
            text=True,
            timeout=STEP_TIMEOUT_SECS,
        )
        if done.returncode != 0:
            raise CheckFailed(f"`whelk {' '.join(args)}` exited {done.returncode}: {done.stderr.strip()}")
        return done.stdout

    def call(self, path, body=None, stream=False):
        request = urllib.request.Request(
            self.base + path,
            data=None if body is None else json.dumps(body).encode(),
            headers={"Authorization": f"Bearer {self.token}", "Content-Type": "application/json"},
        )
        try:
            answer = urllib.request.urlopen(request, timeout=STEP_TIMEOUT_SECS)
        except urllib.error.HTTPError as error:
            raise CheckFailed(f"{path} answered {error.code}: {error.read()[:300]!r}") from error
        return answer if stream else json.load(answer)

    def prepare(self, hugging_face_url):
        stubs = self.root / "stubs"
        stubs.mkdir()
        systemctl = stubs / "systemctl"
        systemctl.write_text("#!/bin/sh\nexit 1\n")
        systemctl.chmod(0o755)
        engine = self.root / "engine.py"
        engine.write_text(ENGINE)
        self.env_file.parent.mkdir(parents=True)
        self.workspace.mkdir()
        (self.workspace / "README.md").write_text("A workspace for the check.\n")
        settings = {
            "WHELK_SERVER_TOKEN": self.token,
            "WHELK_SERVER_HOST": "127.0.0.1",
            "WHELK_SERVER_PORT": str(self.port),
            "WHELK_SERVER_WORKSPACE": str(self.workspace),
            "WHELK_MODEL_HOST_MODEL": REPO,
            "WHELK_MODEL_HOST_COMMAND": f"{sys.executable} {engine}",
            "WHELK_MODEL_HOST_PORT": str(free_port()),
            "WHELK_MODEL_DIR": str(self.root / "models"),
            "WHELK_HF_ENDPOINT": hugging_face_url,
            "WHELK_SERVER_SESSIONS_DIR": str(self.root / "sessions"),
        }
        self.env_file.write_text(hub_env(settings))
        self.env_file.chmod(0o600)
        return settings

    def start_server(self, settings):
        env = self.child_env(self.home)
        env.update(settings)
        self.server = subprocess.Popen(
            [self.hub],
            env=env,
            stdout=open(self.root / "hub.log", "w"),
            stderr=subprocess.STDOUT,
        )
        self.wait("the server to answer /app", lambda: self.call("/app"))

    def wait(self, what, probe):
        deadline = time.monotonic() + STEP_TIMEOUT_SECS
        last = None
        while time.monotonic() < deadline:
            if self.server and self.server.poll() is not None:
                raise CheckFailed(f"whelk-server exited {self.server.returncode} while waiting for {what}")
            try:
                found = probe()
                if found:
                    return found
            except (CheckFailed, OSError, ValueError) as error:
                last = error
            time.sleep(0.2)
        raise CheckFailed(f"timed out after {STEP_TIMEOUT_SECS} s waiting for {what}: {last}")

    def model_ready(self):
        status = json.loads(self.whelk_cli("server", "status", "--json"))
        host = status.get("model_host") or {}
        if host.get("state") in ("refused", "exited"):
            raise HostStopped(f"the model host is {host.get('state')}: {host.get('reason')}")
        return host.get("state") == "ready"

    def pair(self):
        phone_home = self.root / "pair-home"
        phone_env = phone_home / ".config" / "whelk" / "server.env"
        phone_env.parent.mkdir(parents=True)
        text = self.env_file.read_text().replace("WHELK_SERVER_HOST='127.0.0.1'", f"WHELK_SERVER_HOST='{PHONE_ADDRESS}'")
        phone_env.write_text(text)
        code = self.whelk_cli("server", "pair", home=phone_home).splitlines()[0]
        entry = pairing_entry(code)
        if entry.get("urls") != [f"http://{PHONE_ADDRESS}:{self.port}"]:
            raise CheckFailed(f"the pairing code names {entry.get('urls')}, not the address a phone reaches")
        if entry.get("token") != self.token:
            raise CheckFailed("the pairing code does not carry the server's token")
        if entry.get("workspace") != str(self.workspace):
            raise CheckFailed(f"the pairing code carries workspace {entry.get('workspace')!r}, so arming would ask for a path")
        return entry

    def model_id(self):
        models = [m["id"] for m in self.call("/v1/models")["data"]]
        served = [m for m in models if m.startswith("builtin/")]
        if not served:
            raise CheckFailed(f"the server lists no model from its model host: {models}")
        return served[0]

    def first_message(self, model):
        body = {"model": model, "stream": True, "messages": [{"role": "user", "content": "Say hello."}]}
        text = ""
        for line in self.call("/v1/chat/completions", body, stream=True):
            line = line.decode().strip()
            if line.startswith("data:") and "[DONE]" not in line:
                choices = json.loads(line[5:]).get("choices") or [{}]
                text += choices[0].get("delta", {}).get("content") or ""
        if not text:
            raise CheckFailed("the first message got no answer")
        return text

    def armed_turn(self, model, workspace):
        session = self.call("/session", {"workspace": workspace, "model": model})["session_id"]
        self.call(f"/session/{session}/message", {"text": "What is in this workspace?"})
        kinds = []
        for line in self.call(f"/events?session={session}&since=0", stream=True):
            line = line.decode().strip()
            if not line.startswith("data:"):
                continue
            event = json.loads(line[5:])
            kind = event.get("type") or event.get("kind")
            kinds.append(kind)
            if kind == "permission_request":
                raise CheckFailed("the armed turn asked for an approval, which the five-minute path has no time for")
            if kind in ("done", "error"):
                break
        if "done" not in kinds or "message_end" not in kinds:
            raise CheckFailed(f"the armed turn did not finish with an answer: {kinds}")

    def run(self):
        hf = hugging_face(model_files())
        try:
            settings = self.prepare(f"http://127.0.0.1:{hf.server_address[1]}")
            self.step("Start Whelk Server", lambda: self.start_server(settings))
            self.step("Pull, verify and serve the model", lambda: self.wait("`whelk server status` to say the model is ready", self.model_ready))
            entry = self.step("Make and read the pairing code", self.pair)
            model = self.model_id()
            self.step("Send the first message", lambda: self.first_message(model))
            self.step("Arm a session and run one turn", lambda: self.armed_turn(model, entry["workspace"]))
        finally:
            hf.shutdown()
            if self.server:
                self.server.terminate()
                try:
                    self.server.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    self.server.kill()
        return self.measured


def self_test():
    files = model_files()
    listing = revision_listing(files)
    weights = next(s for s in listing["siblings"] if s["rfilename"] == "model.safetensors")
    assert weights["lfs"]["sha256"] == hashlib.sha256(files["model.safetensors"]).hexdigest()
    assert git_blob_sha1(b"") == "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
    blob = base64.urlsafe_b64encode(json.dumps({"version": 2, "servers": [{"urls": ["http://h:1"], "workspace": "/w"}]}).encode()).decode().rstrip("=")
    assert pairing_entry(f"whelk://pair?blob={blob}")["workspace"] == "/w"
    assert hub_env({"A": "it's"}) == "A='it'\\''s'\n"
    fixed = sum(seconds for _, seconds, _ in REFERENCE)
    assert fixed < BUDGET_SECS, "the reference path alone is over the budget"
    assert total([("x", BUDGET_SECS - fixed + 1)]) > BUDGET_SECS
    assert "Total" in report([("x", 1.0)])
    print("time-first-answer: self-test passed.")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--server")
    parser.add_argument("--whelk")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.server or not args.whelk:
        parser.error("--server and --whelk name the two binaries to time")
    root = pathlib.Path(tempfile.mkdtemp(prefix="whelk-first-answer-"))
    check = Check(os.path.abspath(args.server), os.path.abspath(args.whelk), root)
    try:
        measured = check.run()
    except (CheckFailed, HostStopped) as failure:
        log = root / "hub.log"
        if log.exists():
            print(log.read_text()[-4000:], file=sys.stderr)
        print(f"time-first-answer: FAIL: {failure}", file=sys.stderr)
        return 1
    finally:
        shutil.rmtree(root, ignore_errors=True)
    print(report(measured))
    if total(measured) > BUDGET_SECS:
        print(f"time-first-answer: FAIL: the path takes {round(total(measured))} s, over the {BUDGET_SECS} s budget.", file=sys.stderr)
        return 1
    print(f"time-first-answer: the path takes {round(total(measured))} s, inside the {BUDGET_SECS} s budget.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
