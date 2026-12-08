
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";

import {
  ABI_VERSION,
  Server,
  ServerError,
  WhelkError,
  abiVersion,
  decodePairingCode,
  foldEventLog,
  parseCommand,
  replayScript,
  score,
  version,
} from "./whelk.ts";

const FIXTURES = new URL(
  "../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl",
  import.meta.url,
).pathname;

test("the ABI matches what this package was written against", () => {
  expect(abiVersion()).toBe(ABI_VERSION);
});

test("the version is a version", () => {
  expect(version().split(".").length).toBe(3);
});

test("a command is read by the core and not by JavaScript", () => {
  const answer = parseCommand("/loop 20") as Record<string, any>;
  expect(answer.Loop).toBeDefined();
  expect(answer.Loop.command.prompt).toBe("20");
});

test("an ordinary line is not a command", () => {
  expect((parseCommand("what is a whelk") as Record<string, any>).Loop).toBeUndefined();
});

test("a malformed pairing code reports its problem", () => {
  const answer = decodePairingCode("whelk://pair?nonsense") as Record<string, any>;
  expect(answer.code).toBeNull();
  expect(answer.problem).toBe("Malformed");
});

test("the shared fixtures fold", () => {
  const lines = readFileSync(FIXTURES, "utf8").split("\n").filter((line) => line.trim());
  expect(lines.length).toBe(51);

  const folded = foldEventLog(
    lines.map((event, index) => ({ timestampMs: 1_700_000_000_000 + index, event })),
  ) as Record<string, any>;

  expect(folded.messages.length).toBeGreaterThan(0);
});

test("an empty log folds to an empty transcript", () => {
  expect((foldEventLog([]) as Record<string, any>).messages).toEqual([]);
});

test("an unreadable log throws rather than folding to nothing", () => {
  expect(() => foldEventLog([{ timestampMs: 0, event: "{not json at all" }])).toThrow(
    WhelkError,
  );
});

test("an event may be given already parsed", () => {
  const folded = foldEventLog([
    { timestampMs: 1, event: { type: "message_start", message_id: "m1", role: "user" } },
  ]) as Record<string, any>;
  expect(folded.messages.length).toBe(1);
});

test("a missing timestamp is allowed", () => {
  const folded = foldEventLog([
    { timestampMs: null, event: '{"type":"message_start","message_id":"m1","role":"user"}' },
  ]) as Record<string, any>;
  expect(folded.messages.length).toBe(1);
});

test("many calls do not corrupt the heap", () => {
  for (let i = 0; i < 2000; i++) parseCommand("/spend");
  expect(version()).toBeTruthy();
});

test("a library that is present but will not load says so", async () => {
  const was = process.env.WHELK_LIBRARY;
  process.env.WHELK_LIBRARY = new URL(".", import.meta.url).pathname;
  try {
    const fresh = await import(`./whelk.ts?broken=${Math.random()}`);
    expect(() => fresh.version()).toThrow("could not be loaded");
  } finally {
    if (was === undefined) delete process.env.WHELK_LIBRARY;
    else process.env.WHELK_LIBRARY = was;
  }
});

test("a named library that is absent is an error", async () => {
  const was = process.env.WHELK_LIBRARY;
  process.env.WHELK_LIBRARY = "/nonexistent/libwhelk.so";
  try {
    const fresh = await import(`./whelk.ts?absent=${Math.random()}`);
    expect(() => fresh.version()).toThrow("/nonexistent/libwhelk.so");
  } finally {
    if (was === undefined) delete process.env.WHELK_LIBRARY;
    else process.env.WHELK_LIBRARY = was;
  }
});

const ARCHIVES = new URL("../fixtures/archive/", import.meta.url).pathname;

test("an exported session becomes a replay script", () => {
  const script = replayScript(readFileSync(`${ARCHIVES}reference.json`, "utf8"));
  expect(script.map((turn) => turn.prompt)).toEqual(["list", "thanks"]);
  expect(script[0].correction).toBe("three files, two empty");
});

test("two exported sessions score without a server", () => {
  const report = score(
    JSON.parse(readFileSync(`${ARCHIVES}reference.json`, "utf8")),
    readFileSync(`${ARCHIVES}candidate.json`, "utf8"),
  );
  expect(report.model).toBe("box/other");
  expect(report.turns).toBe(2);
  expect(report.human).toBe(1);
  expect(report.prompt_tokens).toBe(10);
});

test("something that is not an archive throws rather than scoring", () => {
  expect(() => replayScript("{}")).toThrow(WhelkError);
  expect(() => score("{}", "{}")).toThrow(WhelkError);
});

async function fakeServer(): Promise<{ base: string; stop: () => void }> {
  const script = new URL("../fixtures/fake-server.mjs", import.meta.url).pathname;
  const child = Bun.spawn(["bun", script], { stdout: "pipe" });
  const reader = child.stdout.getReader();
  let text = "";
  while (!text.includes("\n")) {
    const { value, done } = await reader.read();
    if (done) break;
    text += new TextDecoder().decode(value);
  }
  return { base: `http://127.0.0.1:${text.trim()}`, stop: () => child.kill() };
}

test("a Work session runs to the end of its turn", async () => {
  const { base, stop } = await fakeServer();
  try {
    const work = new Server(base, "token").startWork({
      workspace: "/w",
      model: "whelk/code",
      prompt: "list the files",
    });
    expect(work.id).toBe("ses_1");
    const types = [...work.events()].map((event) => event.type);
    expect(types).toEqual(["message_start", "message_delta", "message_end", "done"]);
    work.end();
    work.close();
  } finally {
    stop();
  }
});

test("a chat streams its answer", async () => {
  const { base, stop } = await fakeServer();
  try {
    const events = [
      ...new Server(base).chat({ model: "whelk/code", messages: [{ role: "user", content: "hi" }] }),
    ];
    const text = events
      .filter((event) => event.type === "message_delta")
      .map((event) => event.text)
      .join("");
    expect(text).toBe("Hi.");
  } finally {
    stop();
  }
});

test("the models list the routes", async () => {
  const { base, stop } = await fakeServer();
  try {
    expect(new Server(base).models()).toEqual([{ id: "whelk/code", cloud: false }]);
  } finally {
    stop();
  }
});

test("an unreachable server throws with a reason", () => {
  let thrown: unknown;
  try {
    new Server("http://127.0.0.1:9").startWork({ workspace: "/w", model: "m", prompt: "go" });
  } catch (problem) {
    thrown = problem;
  }
  expect(thrown).toBeInstanceOf(ServerError);
  expect((thrown as ServerError).reason).toBe("server_unreachable");
});
