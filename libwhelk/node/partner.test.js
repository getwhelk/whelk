import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { Partner, PartnerError, WhelkServerUnavailable } from "./partner.js";

const HERE = dirname(fileURLToPath(import.meta.url));

function stub(routes, contentType = "application/json") {
  const seen = [];
  const server = createServer((req, res) => {
    seen.push({
      method: req.method,
      path: req.url,
      auth: req.headers.authorization ?? null,
    });
    req.on("data", () => {});
    req.on("end", () => {
      const [status, body] = routes[req.url] ?? [
        404,
        { error: "no such route" },
      ];
      const payload = JSON.stringify(body);
      res.writeHead(status, { "content-type": contentType });
      res.end(payload);
    });
  });
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      resolve({
        url: `http://127.0.0.1:${port}`,
        seen,
        stop: () => new Promise((done) => server.close(done)),
      });
    });
  });
}

test("no server is the hard no-runtime error", () => {
  for (const absent of ["", "   ", undefined]) {
    assert.throws(() => new Partner(absent, "a-grant"), WhelkServerUnavailable);
  }
});

test("a missing grant is refused", () => {
  assert.throws(() => new Partner("http://127.0.0.1:1", ""), PartnerError);
});

test("discovery carries no bearer", async () => {
  const server = await stub({
    "/.well-known/whelk": [200, { whelk: "server", discovery: 1 }],
  });
  try {
    const partner = new Partner(server.url, "secret-grant");
    const record = await partner.capabilities();
    assert.equal(record.whelk, "server");
    const last = server.seen.at(-1);
    assert.deepEqual([last.method, last.path], ["GET", "/.well-known/whelk"]);
    assert.equal(last.auth, null);
  } finally {
    await server.stop();
  }
});

test("calls carry the grant as a bearer", async () => {
  const server = await stub({
    "/v1/models": [200, { data: [{ id: "local/m" }] }],
    "/v1/chat/completions": [200, { id: "c1" }],
  });
  try {
    const partner = new Partner(server.url, "secret-grant");
    assert.deepEqual(await partner.models(), [{ id: "local/m" }]);
    await partner.chat("local/m", [{ role: "user", content: "hi" }]);
    for (const call of server.seen)
      assert.equal(call.auth, "Bearer secret-grant");
    assert.ok(
      server.seen.some(
        (c) => c.method === "POST" && c.path === "/v1/chat/completions",
      ),
    );
  } finally {
    await server.stop();
  }
});

test("a refusal keeps the status and the server sentence", async () => {
  const server = await stub({
    "/v1/chat/completions": [
      403,
      {
        error: {
          message: "This partner credential may call local/a, not local/b.",
        },
      },
    ],
  });
  try {
    const partner = new Partner(server.url, "secret-grant");
    await assert.rejects(
      () => partner.chat("local/b", []),
      (error) => {
        assert.ok(error instanceof PartnerError);
        assert.equal(error.status, 403);
        assert.match(error.message, /local\/a/);
        return true;
      },
    );
  } finally {
    await server.stop();
  }
});

test("stream is refused before the request", async () => {
  const server = await stub({ "/v1/chat/completions": [200, { ignored: true }] });
  try {
    const partner = new Partner(server.url, "secret-grant");
    await assert.rejects(
      () => partner.chat("local/m", [], { stream: true }),
      (error) => {
        assert.ok(error instanceof PartnerError);
        assert.match(error.message.toLowerCase(), /stream/);
        return true;
      },
    );
    assert.equal(server.seen.length, 0, "the request must not reach the server");
  } finally {
    await server.stop();
  }
});

test("a non-JSON answer raises a PartnerError as a backstop", async () => {
  const server = await stub({ "/v1/models": [200, { data: [] }] }, "text/event-stream");
  try {
    const partner = new Partner(server.url, "secret-grant");
    await assert.rejects(
      () => partner.models(),
      (error) => {
        assert.ok(error instanceof PartnerError);
        assert.match(error.message.toLowerCase(), /json/);
        return true;
      },
    );
  } finally {
    await server.stop();
  }
});

test("partner.js and partner.ts share their behavior, so a fix reaches both", () => {
  const ts = readFileSync(join(HERE, "..", "js", "partner.ts"), "utf8");
  const js = readFileSync(join(HERE, "partner.js"), "utf8");
  const invariants = [
    "/.well-known/whelk",
    "/v1/chat/completions",
    "/v1/embeddings",
    "/v1/models",
    "AbortSignal.timeout",
    "No Whelk Server is configured",
    "No partner grant",
    "not JSON. This client reads",
    "Can't reach your Whelk Server",
    "did not answer within",
    "does not support stream",
    "does not follow redirects",
    "must start with http",
    "export class Partner",
    "export class PartnerError",
    "export class WhelkServerUnavailable",
  ];
  for (const needle of invariants) {
    assert.ok(
      ts.includes(needle) && js.includes(needle),
      `partner.js and partner.ts must both carry "${needle}"; a fix to one and not the other is the tenet-5 drift these two files invite`,
    );
  }
});

test("a scheme-less address is refused", () => {
  for (const bad of ["my-server.local", "192.168.1.10:8080", "file:///tmp"]) {
    assert.throws(() => new Partner(bad, "a-grant"), PartnerError);
  }
});

test("a redirect is refused, not followed", async () => {
  const server = await stub({ "/v1/models": [302, {}] });
  try {
    const partner = new Partner(server.url, "secret-grant");
    await assert.rejects(
      () => partner.models(),
      (error) => {
        assert.ok(error instanceof PartnerError);
        assert.match(error.message.toLowerCase(), /redirect/);
        return true;
      },
    );
  } finally {
    await server.stop();
  }
});

test("an unreachable server never falls back", async () => {
  const partner = new Partner("http://127.0.0.1:9", "secret-grant");
  await assert.rejects(
    () => partner.models(),
    (error) => {
      assert.ok(error instanceof PartnerError);
      assert.match(error.message.toLowerCase(), /reach/);
      return true;
    },
  );
});

test("a replay is posted to the server and its report returned", async () => {
  const server = await stub({
    "/replay": [200, { task: "whelk/code", model: "box/m", turns: 1 }],
  });
  try {
    const partner = new Partner(server.url, "secret-grant");
    const report = await partner.replay({ version: 1 }, "box/m", { judge: "box/judge" });
    assert.equal(report.turns, 1);
    assert.deepEqual(server.seen, [
      { method: "POST", path: "/replay", auth: "Bearer secret-grant" },
    ]);
  } finally {
    await server.stop();
  }
});
