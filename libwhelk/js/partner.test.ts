import { expect, test } from "bun:test";

import { Partner, PartnerError, WhelkServerUnavailable } from "./partner.ts";

type Seen = { method: string; path: string; auth: string | null };

function stub(
  routes: Record<string, [number, unknown]>,
  contentType = "application/json",
) {
  const seen: Seen[] = [];
  const server = Bun.serve({
    port: 0,
    async fetch(req) {
      const url = new URL(req.url);
      seen.push({
        method: req.method,
        path: url.pathname,
        auth: req.headers.get("authorization"),
      });
      const [status, body] = routes[url.pathname] ?? [
        404,
        { error: "no such route" },
      ];
      return new Response(JSON.stringify(body), {
        status,
        headers: { "content-type": contentType },
      });
    },
  });
  return {
    url: `http://127.0.0.1:${server.port}`,
    seen,
    stop: () => server.stop(true),
  };
}

test("no server is the hard no-runtime error", () => {
  for (const absent of ["", "   ", undefined as unknown as string]) {
    expect(() => new Partner(absent, "a-grant")).toThrow(
      WhelkServerUnavailable,
    );
  }
});

test("a missing grant is refused", () => {
  expect(() => new Partner("http://127.0.0.1:1", "")).toThrow(PartnerError);
});

test("discovery carries no bearer", async () => {
  const server = stub({
    "/.well-known/whelk": [200, { whelk: "server", discovery: 1 }],
  });
  try {
    const partner = new Partner(server.url, "secret-grant");
    const record = await partner.capabilities();
    expect(record.whelk).toBe("server");
    const last = server.seen.at(-1)!;
    expect([last.method, last.path]).toEqual(["GET", "/.well-known/whelk"]);
    expect(last.auth).toBeNull();
  } finally {
    server.stop();
  }
});

test("calls carry the grant as a bearer", async () => {
  const server = stub({
    "/v1/models": [200, { data: [{ id: "local/m" }] }],
    "/v1/chat/completions": [200, { id: "c1" }],
  });
  try {
    const partner = new Partner(server.url, "secret-grant");
    expect(await partner.models()).toEqual([{ id: "local/m" }]);
    await partner.chat("local/m", [{ role: "user", content: "hi" }]);
    for (const call of server.seen)
      expect(call.auth).toBe("Bearer secret-grant");
    expect(
      server.seen.some(
        (c) => c.method === "POST" && c.path === "/v1/chat/completions",
      ),
    ).toBe(true);
  } finally {
    server.stop();
  }
});

test("a refusal keeps the status and the server sentence", async () => {
  const server = stub({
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
    await partner.chat("local/b", []);
    throw new Error("an out-of-scope model must raise");
  } catch (error) {
    expect(error).toBeInstanceOf(PartnerError);
    expect((error as PartnerError).status).toBe(403);
    expect((error as PartnerError).message).toContain("local/a");
  } finally {
    server.stop();
  }
});

test("stream is refused before the request", async () => {
  const server = stub({ "/v1/chat/completions": [200, { ignored: true }] });
  try {
    const partner = new Partner(server.url, "secret-grant");
    await partner.chat("local/m", [], { stream: true });
    throw new Error("stream: true must be refused before the request");
  } catch (error) {
    expect(error).toBeInstanceOf(PartnerError);
    expect((error as PartnerError).message.toLowerCase()).toContain("stream");
    expect(server.seen).toHaveLength(0);
  } finally {
    server.stop();
  }
});

test("a non-JSON answer raises a PartnerError as a backstop", async () => {
  const server = stub(
    { "/v1/models": [200, { data: [] }] },
    "text/event-stream",
  );
  try {
    const partner = new Partner(server.url, "secret-grant");
    await partner.models();
    throw new Error("a server that streams unasked must raise");
  } catch (error) {
    expect(error).toBeInstanceOf(PartnerError);
    expect((error as PartnerError).message.toLowerCase()).toContain("json");
  } finally {
    server.stop();
  }
});

test("a scheme-less address is refused", () => {
  for (const bad of ["my-server.local", "192.168.1.10:8080", "file:///tmp"]) {
    expect(() => new Partner(bad, "a-grant")).toThrow(PartnerError);
  }
});

test("a redirect is refused, not followed", async () => {
  const server = stub({ "/v1/models": [302, {}] });
  try {
    const partner = new Partner(server.url, "secret-grant");
    await partner.models();
    throw new Error("a redirect must raise");
  } catch (error) {
    expect(error).toBeInstanceOf(PartnerError);
    expect((error as PartnerError).message.toLowerCase()).toContain("redirect");
  } finally {
    server.stop();
  }
});

test("an unreachable server never falls back", async () => {
  const partner = new Partner("http://127.0.0.1:9", "secret-grant");
  try {
    await partner.models();
    throw new Error("an unreachable server must raise");
  } catch (error) {
    expect(error).toBeInstanceOf(PartnerError);
    expect((error as PartnerError).message.toLowerCase()).toContain("reach");
  }
});

test("a replay is posted to the server and its report returned", async () => {
  const server = stub({
    "/replay": [200, { task: "whelk/code", model: "box/m", turns: 1 }],
  });
  try {
    const partner = new Partner(server.url, "secret-grant");
    const report = await partner.replay({ version: 1 }, "box/m", { judge: "box/judge" });
    expect(report.turns).toBe(1);
    expect(server.seen).toEqual([
      { method: "POST", path: "/replay", auth: "Bearer secret-grant" },
    ]);
  } finally {
    server.stop();
  }
});
