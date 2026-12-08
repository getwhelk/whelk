
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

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
} from "./whelk.js";

const HERE = dirname(fileURLToPath(import.meta.url));
const FIXTURES = join(
  HERE,
  "..",
  "..",
  "WhelkKit",
  "Tests",
  "WhelkKitTests",
  "Fixtures",
  "wire",
  "samples.jsonl",
);

test("the ABI matches what this package was written against", () => {
  assert.equal(abiVersion(), ABI_VERSION);
});

test("the version is a version", () => {
  assert.equal(version().split(".").length, 3);
});

test("a command is read by the core and not by JavaScript", () => {
  const answer = parseCommand("/loop 20");
  assert.ok(answer.Loop);
  assert.equal(answer.Loop.command.prompt, "20");
});

test("an ordinary line is not a command", () => {
  assert.equal(parseCommand("what is a whelk").Loop, undefined);
});

test("a malformed pairing code reports its problem", () => {
  const answer = decodePairingCode("whelk://pair?nonsense");
  assert.equal(answer.code, null);
  assert.equal(answer.problem, "Malformed");
});

test("the shared fixtures fold", () => {
  const lines = readFileSync(FIXTURES, "utf8")
    .split("\n")
    .filter((line) => line.trim());
  assert.equal(lines.length, 51);

  const folded = foldEventLog(
    lines.map((event, index) => ({
      timestampMs: 1_700_000_000_000 + index,
      event,
    })),
  );

  assert.ok(folded.messages.length > 0);
});

test("an empty log folds to an empty transcript", () => {
  assert.deepEqual(foldEventLog([]).messages, []);
});

test("an unreadable log throws rather than folding to nothing", () => {
  assert.throws(
    () => foldEventLog([{ timestampMs: 0, event: "{not json at all" }]),
    WhelkError,
  );
});

test("an event may be given already parsed", () => {
  const folded = foldEventLog([
    {
      timestampMs: 1,
      event: { type: "message_start", message_id: "m1", role: "user" },
    },
  ]);
  assert.equal(folded.messages.length, 1);
});

test("a missing timestamp is allowed", () => {
  const folded = foldEventLog([
    {
      timestampMs: null,
      event: '{"type":"message_start","message_id":"m1","role":"user"}',
    },
  ]);
  assert.equal(folded.messages.length, 1);
});

test("many calls do not corrupt the heap", () => {
  for (let i = 0; i < 2000; i++) parseCommand("/spend");
  assert.ok(version());
});

test("the C string is freed, not merely copied out", () => {
  const child = spawnSync(
    process.execPath,
    [
      "--expose-gc",
      "-e",
      `import('./whelk.js').then(m => {
         for (let i = 0; i < 20000; i++) m.parseCommand('/loop 20');
         global.gc();
         const before = process.memoryUsage().rss;
         for (let i = 0; i < 200000; i++) m.parseCommand('/loop 20');
         global.gc();
         console.log((process.memoryUsage().rss - before) / 1048576);
       })`,
    ],
    { cwd: HERE, encoding: "utf8", env: { ...process.env, FORCE_COLOR: "0", NO_COLOR: "1" } },
  );
  assert.equal(child.status, 0, child.stderr);
  const grewMb = Number(child.stdout.trim());
  assert.ok(
    Number.isFinite(grewMb),
    `the child printed ${JSON.stringify(child.stdout)} rather than a number of megabytes`,
  );
  assert.ok(
    grewMb < 5,
    `200k calls grew RSS by ${grewMb.toFixed(1)} MB, so the C strings are not being freed`,
  );
});

test("a library that is present but will not load says so", () => {
  const child = spawnSync(process.execPath, ["-e", "import('./whelk.js').then(m => m.version())"], {
    cwd: HERE,
    env: { ...process.env, WHELK_LIBRARY: HERE },
    encoding: "utf8",
  });
  assert.notEqual(child.status, 0, "loading a directory must fail");
  assert.match(child.stderr, /could not be loaded/);
});

const ARCHIVES = join(HERE, "..", "fixtures", "archive");

test("an exported session becomes a replay script", () => {
  const script = replayScript(readFileSync(join(ARCHIVES, "reference.json"), "utf8"));
  assert.deepEqual(
    script.map((turn) => turn.prompt),
    ["list", "thanks"],
  );
  assert.equal(script[0].correction, "three files, two empty");
});

test("two exported sessions score without a server", () => {
  const report = score(
    JSON.parse(readFileSync(join(ARCHIVES, "reference.json"), "utf8")),
    readFileSync(join(ARCHIVES, "candidate.json"), "utf8"),
  );
  assert.equal(report.model, "box/other");
  assert.equal(report.turns, 2);
  assert.equal(report.human, 1);
  assert.equal(report.prompt_tokens, 10);
});

test("something that is not an archive throws rather than scoring", () => {
  assert.throws(() => replayScript("{}"), WhelkError);
  assert.throws(() => score("{}", "{}"), WhelkError);
});

function fakeServer() {
  const child = spawn(process.execPath, [join(HERE, "..", "fixtures", "fake-server.mjs")]);
  return new Promise((resolve) => {
    child.stdout.once("data", (data) => {
      resolve({ base: `http://127.0.0.1:${String(data).trim()}`, stop: () => child.kill() });
    });
  });
}

test("a Work session runs to the end of its turn", async () => {
  const { base, stop } = await fakeServer();
  try {
    const work = await new Server(base, "token").startWork({
      workspace: "/w",
      model: "whelk/code",
      prompt: "list the files",
    });
    assert.equal(work.id, "ses_1");
    const types = [];
    for await (const event of work.events()) types.push(event.type);
    assert.deepEqual(types, ["message_start", "message_delta", "message_end", "done"]);
    await work.end();
    work.close();
  } finally {
    stop();
  }
});

test("a chat streams its answer", async () => {
  const { base, stop } = await fakeServer();
  try {
    let text = "";
    for await (const event of new Server(base).chat({
      model: "whelk/code",
      messages: [{ role: "user", content: "hi" }],
    })) {
      if (event.type === "message_delta") text += event.text;
    }
    assert.equal(text, "Hi.");
  } finally {
    stop();
  }
});

test("the models list the routes", async () => {
  const { base, stop } = await fakeServer();
  try {
    assert.deepEqual(await new Server(base).models(), [{ id: "whelk/code", cloud: false }]);
  } finally {
    stop();
  }
});

test("an unreachable server throws with a reason", async () => {
  await assert.rejects(
    new Server("http://127.0.0.1:9").startWork({ workspace: "/w", model: "m", prompt: "go" }),
    (problem) => problem instanceof ServerError && problem.reason === "server_unreachable",
  );
});
